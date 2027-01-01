//! The link between the gateway and the hub.
//!
//! The gateway is a process of its own, started and restarted by the hub.
//! Everything it asks of the hub, the six traits in [`crate::hub`], it asks
//! over one local socket: a Unix socket, readable and writable by its owner
//! alone, whose path the setup gives. Both ends are here:
//!
//! - [`GatewayLink`], the gateway's end: the six traits, answered from what
//!   the gateway has been told and holds in memory, and asked over the
//!   socket only for what it has not been told.
//! - [`HubLink`], the hub's end: a server that is given any implementation
//!   of the six and serves them.
//!
//! The hub listens and the gateway connects, and connects again whenever
//! the connection ends. Each end goes on without the other:
//!
//! - A request waits on the hub only for what the gateway has never been
//!   told: the first sight of a token, an account's credential the first
//!   time it is used. Tokens, accounts and bindings are held in the
//!   gateway's memory and kept fresh by what the hub pushes.
//! - While the link is down the gateway serves the threads and accounts it
//!   knows, holds its records and reports in a queue of a fixed length and
//!   counts what it had to drop, answers a token it has never seen with
//!   "try again", and makes no binding the hub would not hear of. When the
//!   link returns it says what it holds, sends what it queued, and takes
//!   the hub's word on every token it holds.
//! - Every wait on the link has an end, on both sides. An end that stops
//!   reading is given up on, and the other carries on.
//!
//! # Frames
//!
//! A frame is one JSON object on one line, with its kind in `t`. Frames
//! only ever gain fields: an end ignores a field it does not know, and
//! answers a frame whose kind it does not know with `not_known` and carries
//! on. What must not be lost, the gateway numbers and holds until the hub
//! says it has it (`note` and `ack`); a note sent twice across a
//! reconnection is applied once.
//!
//! A secret crosses the link only inside the answer to a question that
//! names it: a secret by its name, an account's credential by the
//! account's name. A thread's token crosses as the question "whose is
//! this". Neither end writes any of them anywhere, and in every frame they
//! sit in a type whose debug print shows nothing.

mod gateway;
mod hubside;
#[cfg(windows)]
mod windows;

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use pill_proto::{CompartmentId, Millis, ProjectId, RoleId, ThreadId, TurnId};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;

pub use gateway::{GatewayLink, LinkSettings, LinkView};
pub use hubside::{HubLink, HubLinkView};

/// Where a gateway says it listens for model requests, and the addresses
/// of its `listen_optional` it could not have, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundListeners {
    #[serde(default)]
    pub addrs: Vec<std::net::SocketAddr>,
    #[serde(default)]
    pub failed_optional: Vec<FailedListener>,
}

use crate::hub::{
    AccountView, Arriving, Binding, Credential, CredentialError, Learned, ModelState,
    RequestRecord, Seat, Secret, Whose,
};
use crate::server::FailedListener;

/// The newest version of the link this crate speaks. The gateway's hello
/// says its range (`v` the newest, `min_version`..`max_version`); the hub
/// answers with the highest both speak in its welcome's `v`, or refuses a
/// gateway whose range its own does not meet.
pub const VERSION: u32 = 1;

/// The oldest version of the link this crate still speaks.
pub const MIN_VERSION: u32 = 1;

/// What this end of the link can do beyond its version's frames.
///
/// - `arriving`: answers arriving are told to the hub as they come.
/// - `closed`: the gateway reads the hub's word `closed` on a token (a
///   thread between turns, [`Whose::Closed`]). A gateway without it is told
///   `unknown` instead, as before.
/// - `drain`: the gateway's process, sent [`DRAIN_SIGNAL`], goes on serving
///   and stops by itself once no request is under way and nothing of an
///   answer is left to hand its caller, while a hub is linked to start the
///   gateway that takes over. A gateway without it dies of that signal at
///   once, so it is sent only to one that says this.
/// - `listening`: the gateway tells the hub where it listens, and which of
///   its optional addresses it could not have (`listening`), after every
///   welcome and whenever that changes. Sent only where both ends say it,
///   so an older hub is never sent a frame it does not know.
/// - `side_grace`: the gateway reads the hub's word `side_grace` on a token
///   (a thread just after its turn ended cleanly, [`Whose::SideGrace`]),
///   serving it a side request alone. A gateway without it is told the
///   thread is closed (or `unknown`, as [`CLOSED`] says), as before.
/// - `wake`: the hub, asked `whose` with `wake`, waits a moment for a thread
///   with background work going to wake ([`crate::hub::Threads::woken`]).
///   Asked only of a hub that says it: an older one would answer the same
///   word again at once.
///
/// `drain` is said only where there is a [`DRAIN_SIGNAL`] to send: on Unix.
#[cfg(unix)]
pub const FEATURES: &[&str] = &["arriving", "closed", DRAIN, LISTENING, SIDE_GRACE, WAKE];
#[cfg(not(unix))]
pub const FEATURES: &[&str] = &["arriving", "closed", LISTENING, SIDE_GRACE, WAKE];

/// The feature that lets the hub say a token's thread is between turns.
pub(crate) const CLOSED: &str = "closed";

/// The feature that lets the hub say a token's thread is in its post-turn
/// grace, served a side request alone.
pub(crate) const SIDE_GRACE: &str = "side_grace";

/// The feature of a hub that waits for a thread's wake when asked to.
pub(crate) const WAKE: &str = "wake";

/// The feature that has the gateway say where it listens.
pub const LISTENING: &str = "listening";

/// The feature of a gateway that drains when it is sent [`DRAIN_SIGNAL`].
pub const DRAIN: &str = "drain";

/// The signal that tells a gateway that says [`DRAIN`] to stop once no
/// request is under way. Terminate and interrupt stop it at once, as ever.
#[cfg(unix)]
pub const DRAIN_SIGNAL: i32 = libc::SIGUSR2;

/// The longest frame taken. A longer one ends the connection.
pub(crate) const FRAME_MAX: usize = 16 * 1024 * 1024;

// ------------------------------------------------------------------- hidden

/// A value that must not be printed: a token, a key, a secret. It crosses
/// the link as it is, and shows nothing in a debug print of its frame.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Hidden(String);

impl Hidden {
    pub fn new(value: &str) -> Self {
        Self(value.to_owned())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Hidden {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("(hidden)")
    }
}

// ------------------------------------------------------------------- frames

/// Something the gateway tells the hub that must not be lost. Each has a
/// number, and is held until the hub says it has taken it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "note", rename_all = "snake_case")]
pub(crate) enum Note {
    /// The gateway put a thread on an account.
    Bind { binding: Binding },
    /// What an answer showed about an account.
    Learned {
        account: String,
        what: Learned,
        at: Millis,
    },
    /// What requests used.
    Usage { records: Vec<RequestRecord> },
    /// Records and reports that were dropped, and are not coming.
    Lost { count: u64 },
    /// A model's state changed.
    State { model: String, state: ModelState },
    /// A worker stopped running its loop and was replaced.
    Replaced { worker: usize, stuck_for_ms: u64 },
    /// An account's limits as last read may be out of date.
    QuotaStale { account: String },
    /// A kind of note this end does not know.
    #[serde(other)]
    Other,
}

impl Note {
    /// How much of the queue it takes: one for each record it carries.
    pub fn weight(&self) -> usize {
        match self {
            Note::Usage { records } => records.len().max(1),
            _ => 1,
        }
    }
}

/// A thread and the account it is on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Bound {
    pub thread: ThreadId,
    pub account: String,
}

/// What the gateway sends.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum ToHub {
    /// The first frame of a connection: who this is and what it holds.
    Hello {
        /// The newest version of the link the gateway speaks. A gateway from
        /// before ranges says only this.
        v: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        min_version: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max_version: Option<u32>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
        /// One life of the gateway's process. Notes are numbered within it.
        instance: String,
        /// Every token it holds a thread for.
        #[serde(default)]
        tokens: Vec<Hidden>,
        /// Every binding it holds.
        #[serde(default)]
        bindings: Vec<Bound>,
    },
    /// Whose is this token?
    Whose {
        id: u64,
        token: Hidden,
        /// The request was about to be refused as closed: a thread with
        /// background work going is waited for ([`WAKE`]). Left out when
        /// false.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        wake: bool,
    },
    /// An account's credential. With `stale`, a newer one than that version.
    Credential {
        id: u64,
        account: String,
        #[serde(default)]
        stale: Option<u64>,
        /// The address it is to be sent to, as the gateway knows the
        /// account: a hub whose account is reached at another by now gives
        /// none. A gateway from before this leaves it out, and a hub from
        /// before it passes it over.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
    },
    /// A secret, by its name.
    Secret {
        id: u64,
        name: String,
    },
    Note {
        seq: u64,
        note: Note,
    },
    /// An answer is arriving, and how much so far. Not held and not sent
    /// again: the next one says more.
    Arriving {
        so_far: Arriving,
    },
    /// Where the gateway listens for model requests now, and the optional
    /// addresses it could not have, and why. Sent after every welcome, and
    /// whenever it changes, to a hub that says [`LISTENING`].
    Listening {
        #[serde(default)]
        addrs: Vec<std::net::SocketAddr>,
        #[serde(default)]
        failed_optional: Vec<FailedListener>,
    },
    Ping {
        id: u64,
    },
    Pong {
        id: u64,
    },
    /// "You sent a frame of a kind I do not know."
    NotKnown {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        id: Option<u64>,
    },
    /// A kind of frame this end does not know.
    #[serde(other)]
    Other,
}

/// What the hub sends.
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub(crate) enum ToGateway {
    /// The answer to `hello`: the accounts as they are, the hub's word on
    /// each token the gateway holds, in the order it named them, and the
    /// number of the last note the hub has taken from this gateway.
    Welcome {
        /// The version of the link the hub picked: the highest both speak.
        v: u32,
        /// The features both ends have.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
        #[serde(default)]
        accounts: Vec<AccountView>,
        #[serde(default)]
        tokens: Vec<Told>,
        #[serde(default)]
        acked: u64,
    },
    /// The answer to a `hello` whose range of versions the hub's does not
    /// meet: nothing else is answered on this connection.
    Refused {
        reason: String,
    },
    /// The answer to `whose`.
    Told {
        id: u64,
        told: Told,
    },
    /// The answer to `credential`: one or the other.
    Credential {
        id: u64,
        #[serde(default)]
        credential: Option<WireCredential>,
        #[serde(default)]
        error: Option<WireError>,
    },
    /// The answer to `secret`.
    Secret {
        id: u64,
        #[serde(default)]
        value: Option<Hidden>,
    },
    /// Every note up to this number has been taken.
    Ack {
        seq: u64,
    },
    /// The accounts changed: all of them, as they are now.
    Accounts {
        accounts: Vec<AccountView>,
    },
    /// A thread ended.
    Ended {
        thread: ThreadId,
    },
    /// The hub put a thread on an account.
    Bound {
        thread: ThreadId,
        account: String,
    },
    /// What the hub says of a thread's token has changed: its turn is
    /// over, or one has begun. The gateway lets go of what it was told and
    /// asks when it next sees the token.
    Again {
        thread: ThreadId,
    },
    Ping {
        id: u64,
    },
    Pong {
        id: u64,
    },
    NotKnown {
        #[serde(default)]
        kind: String,
        #[serde(default)]
        id: Option<u64>,
    },
    #[serde(other)]
    Other,
}

/// What the hub says of one token: whose it is, and the account that
/// thread is bound to. One answer, so the first sight of a token costs one
/// question.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Told {
    pub whose: Who,
    #[serde(default)]
    pub bound: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub(crate) enum Who {
    Thread {
        thread: ThreadId,
        #[serde(default)]
        role: Option<RoleId>,
        #[serde(default)]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compartment: Option<CompartmentId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eligible: Option<Vec<String>>,
        /// The turn the record has open for it ([`Seat::turn`]). Left out
        /// when none, so a gateway or hub from before it reads the rest.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn: Option<TurnId>,
        /// The accounts it is put on first ([`Seat::prefer`]). Left out when
        /// none, so a gateway or hub from before it reads the rest.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        prefer: Vec<String>,
    },
    Ended {
        thread: ThreadId,
    },
    /// A thread between turns: refused for now, never remembered as a
    /// refusal. Only said to a gateway that speaks [`CLOSED`].
    Closed {
        thread: ThreadId,
    },
    /// A thread just after its turn ended cleanly: served a side request
    /// alone, never remembered. Only said to a gateway that speaks
    /// [`SIDE_GRACE`].
    SideGrace {
        thread: ThreadId,
        #[serde(default)]
        role: Option<RoleId>,
        #[serde(default)]
        project: Option<ProjectId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        harness: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        root: Option<ThreadId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compartment: Option<CompartmentId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        eligible: Option<Vec<String>>,
        /// As [`Who::Thread`]'s.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        prefer: Vec<String>,
    },
    Unknown,
}

impl Who {
    /// What the hub says of a token. `closed`: the gateway reads
    /// [`Who::Closed`]; one that does not is told [`Who::Unknown`].
    /// `side_grace`: it reads [`Who::SideGrace`]; one that does not is told
    /// the thread is closed, as it was before the grace.
    pub fn from_whose(whose: Whose, closed: bool, side_grace: bool) -> Who {
        match whose {
            Whose::SideGrace(seat) if side_grace => Who::SideGrace {
                thread: seat.thread,
                role: seat.role,
                project: seat.project,
                harness: seat.harness,
                root: seat.root,
                compartment: seat.compartment,
                eligible: seat.eligible,
                prefer: seat.prefer,
            },
            Whose::SideGrace(seat) => Who::from_whose(Whose::Closed(seat.thread), closed, false),
            Whose::Thread(seat) => Who::Thread {
                thread: seat.thread,
                role: seat.role,
                project: seat.project,
                harness: seat.harness,
                root: seat.root,
                compartment: seat.compartment,
                eligible: seat.eligible,
                turn: seat.turn,
                prefer: seat.prefer,
            },
            Whose::Ended(thread) => Who::Ended { thread },
            Whose::Closed(thread) if closed => Who::Closed { thread },
            // A hub that cannot say is not a hub that says "nobody's".
            Whose::Closed(_) | Whose::Unknown | Whose::Away => Who::Unknown,
        }
    }

    pub fn seat(&self) -> Option<Seat> {
        // A side request just after the turn ended belongs to no turn open.
        let turn = match self {
            Who::Thread { turn, .. } => turn.clone(),
            _ => None,
        };
        match self {
            Who::Thread {
                thread,
                role,
                project,
                harness,
                root,
                compartment,
                eligible,
                prefer,
                ..
            }
            | Who::SideGrace {
                thread,
                role,
                project,
                harness,
                root,
                compartment,
                eligible,
                prefer,
            } => Some(Seat {
                thread: thread.clone(),
                role: role.clone(),
                project: project.clone(),
                harness: harness.clone(),
                root: root.clone(),
                compartment: compartment.clone(),
                eligible: eligible.clone(),
                turn,
                prefer: prefer.clone(),
            }),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct WireCredential {
    pub secret: Hidden,
    pub version: u64,
    #[serde(default)]
    pub expires_at: Option<Millis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

impl WireCredential {
    pub fn of(credential: &Credential) -> Self {
        Self {
            secret: Hidden::new(credential.secret.expose()),
            version: credential.version,
            expires_at: credential.expires_at,
            account_id: credential.account_id.clone(),
            project: credential.project.clone(),
        }
    }

    pub fn credential(&self) -> Credential {
        Credential {
            secret: Secret::new(self.secret.expose()),
            version: self.version,
            expires_at: self.expires_at,
            account_id: self.account_id.clone(),
            project: self.project.clone(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct WireError {
    /// The account needs signing in again. If not: trying later may work.
    #[serde(default)]
    pub sign_in: bool,
    #[serde(default)]
    pub why: String,
}

impl WireError {
    pub fn of(error: &CredentialError) -> Self {
        match error {
            CredentialError::SignIn(why) => Self {
                sign_in: true,
                why: why.clone(),
            },
            CredentialError::Later(why) => Self {
                sign_in: false,
                why: why.clone(),
            },
        }
    }

    pub fn error(&self) -> CredentialError {
        match self.sign_in {
            true => CredentialError::SignIn(self.why.clone()),
            false => CredentialError::Later(self.why.clone()),
        }
    }
}

// -------------------------------------------------------------------- lines

/// The kind and the number of a frame, read without the rest of it: what
/// is said back about a frame of a kind this end does not know.
pub(crate) fn kind_of(line: &[u8]) -> (String, Option<u64>) {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        t: String,
        #[serde(default)]
        id: Option<u64>,
    }
    match serde_json::from_slice::<Head>(line) {
        Ok(head) => (head.t.chars().take(64).collect(), head.id),
        // Not a frame at all. Nothing of it is repeated.
        Err(_) => (String::new(), None),
    }
}

/// A frame as the line it is sent as.
pub(crate) fn line_of<T: Serialize>(frame: &T) -> Vec<u8> {
    let mut line = serde_json::to_vec(frame).unwrap_or_else(|_| b"{}".to_vec());
    line.push(b'\n');
    line
}

/// Reads frames, a line each, and hands them on. Ends when the connection
/// does, when nobody takes the lines any longer, or at a line longer than a
/// frame may be.
pub(crate) async fn read_lines<R>(read: R, lines: mpsc::Sender<Vec<u8>>)
where
    R: AsyncRead + Unpin + Send + 'static,
{
    let mut reader = BufReader::with_capacity(64 * 1024, read);
    let mut line = Vec::new();
    loop {
        let (whole, used) = match reader.fill_buf().await {
            Ok(got) if !got.is_empty() => match got.iter().position(|b| *b == b'\n') {
                Some(at) => {
                    line.extend_from_slice(&got[..at]);
                    (true, at + 1)
                }
                None => {
                    line.extend_from_slice(got);
                    (false, got.len())
                }
            },
            _ => return,
        };
        reader.consume(used);
        if line.len() > FRAME_MAX {
            return;
        }
        if whole && lines.send(std::mem::take(&mut line)).await.is_err() {
            return;
        }
    }
}

/// Writes one line, within the time given. False: the other end is not
/// taking it, or is gone.
pub(crate) async fn write_line<W>(write: &mut W, line: &[u8], within: Duration) -> bool
where
    W: AsyncWrite + Unpin,
{
    matches!(
        tokio::time::timeout(within, write.write_all(line)).await,
        Ok(Ok(()))
    )
}

/// Runs to its end, on this thread, a future that answers from memory: the
/// kind the hub's traits give back.
pub(crate) fn now<T>(future: impl Future<Output = T>) -> T {
    struct Unpark(std::thread::Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(value) => return value,
            Poll::Pending => std::thread::park(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "a-value-nobody-may-see";

    /// The turn a thread's seat names crosses the link and back; a word from
    /// a hub that says no turn reads as none, and none is left off the wire.
    #[test]
    fn a_seats_turn_crosses_the_link_and_an_older_word_reads_as_none() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let turn: TurnId = pill_proto::IdGen::new().id(1_900_000_000_001);
        let seat = Seat { thread: thread.clone(), role: None, project: None, harness: None, root: None, compartment: None, eligible: None, turn: Some(turn.clone()), prefer: Vec::new() };
        let who = Who::from_whose(Whose::Thread(seat.clone()), true, true);
        let wire = serde_json::to_value(&who).unwrap();
        assert_eq!(wire["turn"], turn.to_string(), "{wire}");
        let back: Who = serde_json::from_value(wire).unwrap();
        assert_eq!(back.seat(), Some(seat.clone()));
        let older = serde_json::json!({ "is": "thread", "thread": thread });
        let read: Who = serde_json::from_value(older).unwrap();
        assert_eq!(read.seat().and_then(|seat| seat.turn), None);
        let none = Who::from_whose(Whose::Thread(Seat { turn: None, ..seat.clone() }), true, true);
        assert!(serde_json::to_value(&none).unwrap().get("turn").is_none());
        // A side request just after the turn: no turn open.
        let graced = Who::from_whose(Whose::SideGrace(seat), true, true);
        assert_eq!(graced.seat().and_then(|seat| seat.turn), None);
    }

    /// The accounts a seat is put on first cross the link and back, on a
    /// thread's seat and on its post-turn grace alike; none is left off the
    /// wire, and an older word reads as none.
    #[test]
    fn a_seats_preferred_accounts_cross_the_link() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let prefer = vec!["pill-router:openai-chat".to_owned(), "Router".to_owned()];
        let seat = Seat { thread: thread.clone(), role: None, project: None, harness: Some("opencode".into()), root: None, compartment: None, eligible: Some(vec!["Router".into()]), turn: None, prefer: prefer.clone() };
        for who in [Who::from_whose(Whose::Thread(seat.clone()), true, true), Who::from_whose(Whose::SideGrace(seat.clone()), true, true)] {
            let wire = serde_json::to_value(Told { whose: who.clone(), bound: None }).unwrap();
            assert_eq!(wire["whose"]["prefer"], serde_json::json!(prefer), "{wire}");
            let back: Told = serde_json::from_value(wire).unwrap();
            assert_eq!(back.whose.seat().map(|seat| seat.prefer), Some(prefer.clone()));
        }
        let none = Who::from_whose(Whose::Thread(Seat { prefer: Vec::new(), ..seat }), true, true);
        assert!(serde_json::to_value(&none).unwrap().get("prefer").is_none());
        let older: Who = serde_json::from_value(serde_json::json!({ "is": "thread", "thread": thread })).unwrap();
        assert!(older.seat().unwrap().prefer.is_empty());
    }

    /// The post-turn grace reaches only a gateway that says it reads it, as
    /// the thread's seat; any other is told the thread is closed (or, one
    /// that reads no `closed` either, "unknown"): fail-closed both ways.
    #[test]
    fn the_post_turn_grace_is_said_only_to_a_gateway_that_reads_it() {
        let thread: ThreadId = pill_proto::IdGen::new().id(1_900_000_000_000);
        let seat = Seat {
            thread: thread.clone(),
            role: None,
            project: None,
            harness: Some("codex".into()),
            root: None,
            compartment: None,
            eligible: Some(vec!["a".into()]),
            turn: None,
            prefer: Vec::new(),
        };
        let graced = Who::from_whose(Whose::SideGrace(seat.clone()), true, true);
        assert_eq!(graced.seat(), Some(seat.clone()));
        let wire = serde_json::to_value(Told { whose: graced.clone(), bound: Some("a".into()) }).unwrap();
        assert_eq!(wire["whose"]["is"], "side_grace", "{wire}");
        let back: Told = serde_json::from_value(wire).unwrap();
        assert_eq!(back.whose, graced);
        assert_eq!(Who::from_whose(Whose::SideGrace(seat.clone()), true, false), Who::Closed { thread: thread.clone() });
        assert_eq!(Who::from_whose(Whose::SideGrace(seat), false, false), Who::Unknown);
        assert!(FEATURES.contains(&SIDE_GRACE));
    }

    #[test]
    fn a_secret_shows_nothing_in_the_debug_print_of_any_frame() {
        let hidden = || Hidden::new(SECRET);
        let prints = [
            format!(
                "{:?}",
                ToHub::Hello {
                    v: VERSION,
                    min_version: Some(MIN_VERSION),
                    max_version: Some(VERSION),
                    features: vec![],
                    instance: "i".into(),
                    tokens: vec![hidden(), hidden()],
                    bindings: vec![],
                }
            ),
            format!(
                "{:?}",
                ToHub::Whose {
                    id: 1,
                    token: hidden(),
                    wake: false,
                }
            ),
            format!(
                "{:?}",
                ToGateway::Secret {
                    id: 2,
                    value: Some(hidden())
                }
            ),
            format!(
                "{:?}",
                ToGateway::Credential {
                    id: 3,
                    credential: Some(WireCredential {
                        secret: hidden(),
                        version: 4,
                        expires_at: None,
                        account_id: None,
                        project: None
                    }),
                    error: None,
                }
            ),
        ];
        for print in prints {
            assert!(!print.contains(SECRET), "{print}");
            assert!(print.contains("(hidden)"), "{print}");
        }
        // And it does cross the link as it is.
        let line = line_of(&ToHub::Whose {
            id: 1,
            token: hidden(),
            wake: false,
        });
        assert!(String::from_utf8(line).unwrap().contains(SECRET));
    }

    #[test]
    fn a_frame_that_cannot_be_read_gives_an_error_that_repeats_none_of_it() {
        let line = format!(r#"{{"t":"secret","id":"not a number","value":"{SECRET}"}}"#);
        let error = serde_json::from_str::<ToGateway>(&line).unwrap_err();
        assert!(!error.to_string().contains(SECRET), "{error}");
        let line = format!(r#"{{"t":"whose","id":7,"token":["{SECRET}"]}}"#);
        let error = serde_json::from_str::<ToHub>(&line).unwrap_err();
        assert!(!error.to_string().contains(SECRET), "{error}");
        // What is said back about it is its kind and its number.
        assert_eq!(kind_of(line.as_bytes()), ("whose".to_string(), Some(7)));
        assert_eq!(kind_of(SECRET.as_bytes()), (String::new(), None));
    }

    #[test]
    fn a_frame_may_gain_fields_and_a_kind_not_known_is_seen_as_such() {
        let frame: ToHub = serde_json::from_str(
            r#"{"t":"ping","id":5,"added_later":{"anything":[1,2]},"more":true}"#,
        )
        .unwrap();
        assert!(matches!(frame, ToHub::Ping { id: 5 }));
        let frame: ToHub =
            serde_json::from_str(r#"{"t":"from_a_later_version","id":9,"x":1}"#).unwrap();
        assert!(matches!(frame, ToHub::Other));
        let frame: ToGateway = serde_json::from_str(r#"{"t":"from_a_later_version"}"#).unwrap();
        assert!(matches!(frame, ToGateway::Other));
        // A field that came later is filled in when an older end leaves it
        // out.
        let frame: ToGateway = serde_json::from_str(r#"{"t":"welcome","v":1}"#).unwrap();
        assert!(matches!(
            frame,
            ToGateway::Welcome { acked: 0, ref tokens, .. } if tokens.is_empty()
        ));
        let note: ToHub =
            serde_json::from_str(r#"{"t":"note","seq":3,"note":{"note":"of_a_later_kind","n":1}}"#)
                .unwrap();
        assert!(matches!(
            note,
            ToHub::Note {
                seq: 3,
                note: Note::Other
            }
        ));
    }

    #[test]
    fn frames_go_out_and_come_back_the_same() {
        let binding = Binding {
            thread: ThreadId::parse("thr_00000000000000000000000001").unwrap(),
            account: "a".into(),
            from: None,
            why: crate::hub::Why::Explore,
            at: 5,
        };
        let sent = ToHub::Note {
            seq: 8,
            note: Note::Bind {
                binding: binding.clone(),
            },
        };
        let line = line_of(&sent);
        assert_eq!(line.last(), Some(&b'\n'));
        assert_eq!(line.iter().filter(|b| **b == b'\n').count(), 1);
        let back: ToHub = serde_json::from_slice(&line).unwrap();
        assert!(matches!(
            back,
            ToHub::Note { seq: 8, note: Note::Bind { binding: b } } if b == binding
        ));
        let state = ToHub::Note {
            seq: 9,
            note: Note::State {
                model: "small-one".into(),
                state: ModelState::Limited { until: None },
            },
        };
        let back: ToHub = serde_json::from_slice(&line_of(&state)).unwrap();
        assert!(matches!(
            back,
            ToHub::Note {
                note: Note::State {
                    state: ModelState::Limited { until: None },
                    ..
                },
                ..
            }
        ));
    }

    #[test]
    fn where_the_gateway_listens_goes_out_and_comes_back_and_a_bare_frame_is_read() {
        let sent = ToHub::Listening {
            addrs: vec!["100.64.0.1:7422".parse().unwrap()],
            failed_optional: vec![FailedListener {
                addr: "127.0.0.1:7422".parse().unwrap(),
                error: "Address already in use (os error 98)".into(),
            }],
        };
        let line = line_of(&sent);
        assert!(String::from_utf8_lossy(&line).starts_with(r#"{"t":"listening""#));
        let back: ToHub = serde_json::from_slice(&line).unwrap();
        assert!(matches!(
            back,
            ToHub::Listening { ref addrs, ref failed_optional }
                if addrs.len() == 1 && failed_optional.len() == 1
                    && failed_optional[0].addr == "127.0.0.1:7422".parse().unwrap()
        ));
        // Fields left out are empty; fields added later are passed over.
        let frame: ToHub =
            serde_json::from_str(r#"{"t":"listening","added_later":1}"#).unwrap();
        assert!(matches!(
            frame,
            ToHub::Listening { ref addrs, ref failed_optional } if addrs.is_empty() && failed_optional.is_empty()
        ));
        assert!(FEATURES.contains(&LISTENING));
    }

    #[test]
    fn a_future_that_answers_from_memory_is_run_where_it_is() {
        assert_eq!(now(async { 7 }), 7);
        let (tx, rx) = std::sync::mpsc::channel::<u32>();
        let woken = std::thread::spawn(move || {
            now(std::future::poll_fn(move |cx| match rx.try_recv() {
                Ok(value) => Poll::Ready(value),
                Err(_) => {
                    // Asked again shortly, as a waker from elsewhere would.
                    let waker = cx.waker().clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(5));
                        waker.wake();
                    });
                    Poll::Pending
                }
            }))
        });
        std::thread::sleep(Duration::from_millis(20));
        tx.send(9).unwrap();
        assert_eq!(woken.join().unwrap(), 9);
    }
}
