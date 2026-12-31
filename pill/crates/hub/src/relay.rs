//! The hub's end of the pill.link relay (`vendor/pill-link`,
//! `docs/places.md`).
//!
//! Screens anywhere reach the hub with no open port and no tailnet: the hub
//! dials out to the relay and keeps one connection open, screens dial in to
//! the relay, and the relay joins them. Everything between a screen and the
//! hub is encrypted end to end with keys the relay never sees, and the
//! screen checks the hub's Ed25519 key, from its pairing link, itself.
//!
//! - The hub is its Ed25519 key, made once and kept sealed in `keys.db`
//!   under the hub's master key. It moves only inside `keys.db` when the
//!   hub moves, and the machine left behind lets it go.
//! - Off (`connection.relay.on`, the default), nothing here dials anything:
//!   the hub makes no connection to any relay. [`Relay::run`] follows the
//!   record and connects when the owner turns it on, to `pill.link` or the
//!   owner's own relay, and lets go when it is turned off, its address
//!   changes, or the hub is demoted by a move.
//! - Each stream a screen opens is the same line to the feed a WebSocket
//!   is: the bridge hands it to [`crate::clients::Clients::serve_channel`],
//!   so `pair`, `hello`, `get`, commands and everything after go through the
//!   one code path, one JSON frame per tunnel message. Its messages are
//!   passed on as they are, in memory: there is no WebSocket between the
//!   stream and the feed.
//! - A stream that says nothing is closed: a screen has
//!   [`UNAUTH_TUNNEL_TIMEOUT`] in all, from when its stream is taken, to
//!   finish the end-to-end handshake and send its first frame (`pair` or
//!   `hello`), which the feed checks at once. Anyone who knows the hub's
//!   id can open streams; none of them holds one of the hub's slots for
//!   longer than that. One the feed lets in (a device by its hello, a pairing
//!   screen by its link, a secret form as one of the few served at once) gives
//!   its slot back then, welcomed or not: a pairing screen that waits for the
//!   owner's yes, and a form that waits for its secret, hold none.
//! - A screen may say its first frames inside the end-to-end hello itself
//!   (`vendor/pill-link/docs/protocol.md`, "Early data"), a round trip
//!   sooner, sealed to a key the hub gave it in its last welcome and keeps in
//!   memory alone, a day at most ([`EarlyKeys`]). Whoever carries that hello
//!   can play it again, so each is read once, and only a `hello` with `pace`
//!   and `open` after it is taken there ([`may_come_early`]): nothing that
//!   acts. A key that turns, or a hub that starts again, ends no line: a
//!   screen that says its hello to one that is gone says it once more.
//! - How the connection is right now (connecting, connected, …) is kept in
//!   memory ([`Relay::status`]) and read live, never written to the
//!   record: a flaky network does not fill the event log.
//! - The hub also answers its cards (`/c/{hub_id}/{token}`) on the same
//!   connection: plain HTTP the relay passes on, answered by
//!   [`crate::cards::Cards::serve`] ([`serve_card`]). A card is not end to
//!   end encrypted: it is for whoever holds its link.
//! - And its download links (`/d/{hub_id}/{token}[/{filename}]`,
//!   `files.download_link`), on the card queue too, told apart by their
//!   path and answered by [`crate::file_downloads::serve_download`]: a
//!   file streamed to whoever holds the link, once (or as many times as
//!   it allows), never end to end encrypted either.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use pill_link_client::{Accepted, CardResponseHead, ClientError, EarlyKeys, HubConnection, HubIdentity, HubOptions, PendingStream, SecureReceiver, SecureStream};
use pill_proto::client::ClientFrame;
use pill_proto::{Millis, Workspace, WORKSPACE_KEY};
use pill_sync::{DirectLine, DirectMessage, LineEnded, ToFeed};
use serde::Serialize;
use tokio::sync::{oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinHandle;

use crate::cards::Cards;
use crate::clients::Clients;
use crate::keys::Keys;
use crate::record::Record;

/// Where an earlier build kept the hub's Ed25519 seed, beside `keys.db`.
/// It is read once into `keys.db` (sealed) and removed; nothing writes it.
pub const LEGACY_IDENTITY_FILE: &str = "relay-identity.key";

/// How long a screen has, once its stream is taken, to finish the
/// end-to-end handshake and send its first frame, a `pair` or a `hello`:
/// one deadline for both, so the first frame has only what the handshake
/// left. Past it the stream is closed. Room for a satellite link's round
/// trips (a second or more each), some of them lost.
pub const UNAUTH_TUNNEL_TIMEOUT: Duration = Duration::from_secs(30);

/// How many screens may be proving themselves at once (their end-to-end
/// handshake, then their first frame, until the feed lets them in): more
/// are turned away at once, before any handshake, so streams from anyone
/// who knows the hub's id cannot pile up tasks or memory.
pub const UNAUTH_TUNNEL_LIMIT: usize = 32;
/// The most screens still proving themselves `PILL_HUB_RELAY_UNAUTH_LIMIT`
/// may let in at once.
pub const UNAUTH_TUNNEL_LIMIT_MOST: usize = 10_000;

/// When a stream taken now must have proved itself by: `unauth` from now,
/// or 30 years from now when the clock cannot say that far (a bound set
/// absurdly large is no bound, never a panic).
pub(crate) fn deadline_after(unauth: Duration) -> tokio::time::Instant {
    let now = tokio::time::Instant::now();
    now.checked_add(unauth).unwrap_or_else(|| now + Duration::from_secs(60 * 60 * 24 * 365 * 30))
}

/// The unauthenticated tunnels let in at once: `PILL_HUB_RELAY_UNAUTH_LIMIT`
/// held to `1..=UNAUTH_TUNNEL_LIMIT_MOST`, else [`UNAUTH_TUNNEL_LIMIT`].
pub fn unauth_limit(set: Option<u64>) -> usize {
    match set {
        Some(n) => usize::try_from(n).unwrap_or(usize::MAX).clamp(1, UNAUTH_TUNNEL_LIMIT_MOST),
        None => UNAUTH_TUNNEL_LIMIT,
    }
}

/// How long a stop waits for the screens through the relay to be told the
/// hub is stopping before their streams are cut.
const SETTLE: Duration = Duration::from_secs(2);

/// How much may wait between a stream and the feed, each way: the next
/// message or two, so neither waits on the other's turn. The room a long leg
/// needs in flight is the relay's window and the stream's own, not this; and
/// what waits here is out of the feed's reach, which drops what is stale and
/// puts what is urgent first in its own queue.
pub(crate) const LINE_BYTES: usize = 128 * 1024;

/// How long what the feed said last may take to be handed to a screen's
/// stream, once the feed has let its line go: the bridge ends then. To take
/// it from there, a screen straight to the hub has the 5 s its stream's writer
/// has once closed (`CLOSE_DEADLINE` in `vendor/pill-link`): past them its
/// socket is dropped, with what it has not taken.
const LAST_WORDS: Duration = Duration::from_secs(30);
/// How long a screen the feed never welcomed has to take what the feed said
/// last, once the feed has let its line go, and as long again to leave once
/// told the close. Short, for its slot is given back by then.
const REFUSED_LEAVES: Duration = Duration::from_secs(2);
/// How many screens never welcomed may be waited for at once as they leave
/// ([`Bridging::leaving`]), each holding its place until its socket is
/// dropped: those told the close, and those the feed let go of with more on
/// the way than they take. Past them one is told only if its socket takes the
/// close at once, and dropped either way. So strangers have no more sockets
/// open than there are slots straight to the hub ([`UNAUTH_TUNNEL_LIMIT`] from
/// elsewhere and as many from this machine, [`crate::e2e`]), secret forms
/// served at once ([`pill_sync::SECRET_INTAKE_LINES`]), screens a member is
/// asked to approve (each by a pairing link of its own) and these places, but
/// for those being dropped just then. Through the relay there are as many
/// places again, for streams, which have no socket of their own and are not
/// waited for once told.
pub(crate) const LEAVING_LIMIT: usize = 16;
/// The most that is read and dropped of what a screen says once the feed has
/// let its line go, each message counted as [`DROPPED_COST`] more than it is
/// long: what it had on the way as it was told, not all it cares to send.
const DROPPED_MOST: usize = 4 << 20;
const DROPPED_COST: usize = 1024;

/// How long a card request may take to be answered, up to its head: past
/// it the request is ended and its caller is told the hub failed.
pub const CARD_ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// The most card requests one connection answers at once.
pub const CARD_TASKS_MOST: usize = 64;

/// How many card requests one connection answers at once: a quarter of the
/// streams the relay lets the hub have open (`max_streams`, from its
/// welcome), held to `1..=CARD_TASKS_MOST`, as the relay itself bounds a
/// hub's open cards. More are turned away at once.
pub fn card_tasks(max_streams: u32) -> usize {
    (usize::try_from(max_streams).unwrap_or(usize::MAX) / 4).clamp(1, CARD_TASKS_MOST)
}

/// The waits between tries to reach the relay.
const BACKOFF_FIRST: Duration = Duration::from_millis(250);
const BACKOFF_MOST: Duration = Duration::from_secs(30);
/// How often a relay still not reached is said again on the hub's log, once
/// the waits between tries grow no longer.
const UNREACHED_SAID_EVERY: Duration = Duration::from_secs(15 * 60);

/// The hub's relay key, kept sealed in `keys.db` ([`Keys::relay_identity_seed`])
/// and made the first time. A seed an earlier build left in its own file
/// beside it is taken into `keys.db` once and the file removed.
pub fn load_identity(keys: &Keys, data: &Path) -> Result<HubIdentity, String> {
    let legacy = data.join(LEGACY_IDENTITY_FILE);
    if let Ok(bytes) = std::fs::read(&legacy) {
        let bytes = zeroize::Zeroizing::new(bytes);
        if let Ok(seed) = <[u8; 32]>::try_from(bytes.as_slice()) {
            let seed = zeroize::Zeroizing::new(seed);
            keys.keep_relay_seed(&seed)?;
        }
        remove_legacy(data);
    }
    let seed = keys.relay_identity_seed()?;
    Ok(HubIdentity::from_secret_bytes(&seed))
}

/// Removes a seed file an earlier build kept, if any.
pub fn remove_legacy(data: &Path) {
    let legacy = data.join(LEGACY_IDENTITY_FILE);
    match std::fs::remove_file(&legacy) {
        Ok(()) => {
            if let Ok(dir) = std::fs::File::open(data) {
                let _ = dir.sync_all();
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => eprintln!("pill-hub: {}: {err}", legacy.display()),
    }
}

/// How the hub's connection to the relay is now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RelayState {
    /// The owner keeps it off: the hub dials no relay.
    #[default]
    Off,
    /// Dialling the relay, or proving the hub's key to it.
    Connecting,
    /// Connected: screens reach the hub through it.
    Connected,
    /// The connection dropped; the hub dials again shortly.
    Disconnected,
    /// Another process with this hub's key took the hub's place at the
    /// relay, again and again: this one stopped trying. Turn the relay off
    /// and on to try again.
    Replaced,
    /// It could not connect, or the hub cannot use a relay: `error` says
    /// why.
    Error,
}

/// What [`Relay::status`] answers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct RelayStatus {
    pub state: RelayState,
    /// The relay's origin, while on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// The hub's id at the relay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hub_id: Option<String>,
    /// When it came to be in this state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<Millis>,
    /// While connected: since when.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connected_since: Option<Millis>,
    /// The last thing that went wrong, in a few words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Screens connected through it now.
    pub tunnels: u64,
}

/// The hub's end of the relay: its key, the connection while the owner
/// keeps it on, and how that connection is.
pub struct Relay {
    identity: Option<Arc<HubIdentity>>,
    status: Mutex<RelayStatus>,
    /// The screens through it: lines open to the feed, and those welcomed.
    counts: Arc<Counts>,
    /// Slots for screens still proving themselves ([`UNAUTH_TUNNEL_LIMIT`]).
    unauth_slots: Arc<Semaphore>,
    /// Places for screens never welcomed that are still being told the last of
    /// what the feed said ([`LEAVING_LIMIT`]).
    leaving: Arc<Semaphore>,
    /// How long a stream may say nothing.
    unauth: Duration,
    /// The largest message a screen may send before the feed welcomes it,
    /// and after.
    limits: Limits,
    options: HubOptions,
    /// The owner keeps the relay on (and the hub is not demoted), as the
    /// record said last: `/pill.json` names the relay key only then.
    on: Arc<AtomicBool>,
    /// The hub's cards, which answer card requests ([`Relay::set_cards`]).
    /// Unset (as on a hub with cards off), every card request is turned away.
    cards: OnceLock<Arc<Cards>>,
    /// The hub's download links, which answer download requests
    /// ([`Relay::set_downloads`]). Unset, every one is turned away.
    downloads: OnceLock<Arc<crate::file_downloads::FileDownloads>>,
}

/// The screens connected through the relay now.
#[derive(Default)]
pub(crate) struct Counts {
    /// Streams with a line open to the feed, welcomed or not yet.
    lines: AtomicU64,
    /// Screens the feed welcomed: what `relay_status.tunnels` says.
    welcomed: AtomicU64,
}

/// How large a message from a screen may be: before its `hello` is
/// answered, as the feed takes a hello (`hello_most`), and after, as the
/// feed takes any message (`inbound_most`), so a dictation through the
/// relay is as large as one over a socket.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limits {
    pub before: usize,
    pub after: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        let feed = pill_sync::Config::default();
        Limits { before: feed.hello_most, after: feed.inbound_most }
    }
}

/// One more on a count while held.
struct Held(Arc<Counts>, fn(&Counts) -> &AtomicU64);

impl Held {
    fn new(counts: &Arc<Counts>, which: fn(&Counts) -> &AtomicU64) -> Held {
        which(counts).fetch_add(1, Ordering::Relaxed);
        Held(counts.clone(), which)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        (self.1)(&self.0).fetch_sub(1, Ordering::Relaxed);
    }
}

/// Stops a relay session when dropped: when [`Relay::run`] ends or is
/// aborted, the session and its connection go with it.
struct Session {
    key: Wanted,
    stop: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl Session {
    /// Stops it, giving it a while to say goodbye to the relay first.
    async fn end(mut self) {
        let _ = self.stop.send(true);
        if let Some(task) = self.task.take() {
            let abort = task.abort_handle();
            if tokio::time::timeout(Duration::from_secs(5), task).await.is_err() {
                abort.abort();
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Relay {
    /// `identity` is None when the hub's key could not be read or made: the
    /// relay is then unavailable, and says so when turned on. At most
    /// `unauth_limit` screens may be proving themselves at once. `early` are the
    /// process's keys for what they say in their end-to-end hello.
    pub fn new(identity: Option<Arc<HubIdentity>>, early: Arc<EarlyKeys>, unauth: Duration, unauth_limit: usize) -> Arc<Relay> {
        let limits = Limits::default();
        // Before a screen is welcomed nothing larger than a hello is taken
        // from it; the bridge raises the bound once the feed welcomes it.
        // The relay is told what runs it as `releases.pill.dev` is
        // (`pill-hub/<version>`): the release alone, never a commit or
        // anything naming the hub. It dials with `?cards=1&downloads=1`:
        // card and download requests come on the same connection, answered
        // by the hub's cards and download links once they are set.
        let options = HubOptions {
            handshake_timeout: unauth,
            max_message: limits.before,
            user_agent: Some(crate::release::outbound_user_agent()),
            cards: true,
            downloads: true,
            early: Some(early),
            ..HubOptions::default()
        };
        let hub_id = identity.as_ref().map(|i| i.hub_id().to_string());
        Arc::new(Relay {
            identity,
            status: Mutex::new(RelayStatus { hub_id, since: Some(crate::now_ms()), ..RelayStatus::default() }),
            counts: Arc::new(Counts::default()),
            unauth_slots: Arc::new(Semaphore::new(unauth_limit.max(1))),
            leaving: Arc::new(Semaphore::new(LEAVING_LIMIT)),
            unauth,
            limits,
            options,
            on: Arc::new(AtomicBool::new(false)),
            cards: OnceLock::new(),
            downloads: OnceLock::new(),
        })
    }

    /// Gives the relay the hub's cards, which answer the card requests that
    /// come through it from then on. Set once; a second call is ignored.
    pub fn set_cards(&self, cards: Arc<Cards>) {
        let _ = self.cards.set(cards);
    }

    /// Gives the relay the hub's download links (`files.download_link`),
    /// which answer the download requests that come through it from then
    /// on. Set once; a second call is ignored.
    pub fn set_downloads(&self, downloads: Arc<crate::file_downloads::FileDownloads>) {
        let _ = self.downloads.set(downloads);
    }

    /// Marks it connected to `origin`, for tests of what reads its status.
    #[cfg(test)]
    pub(crate) fn connected_for_test(&self, origin: &str) {
        self.set(RelayState::Connected, Some(origin), None);
    }

    /// Whether download requests through it are answered: its links set.
    pub fn serves_downloads(&self) -> bool {
        self.downloads.get().is_some()
    }

    /// Whether the owner keeps the relay on now, kept current while
    /// [`Relay::run`] follows the record.
    pub fn on_flag(&self) -> Arc<AtomicBool> {
        self.on.clone()
    }

    /// Waits, for a stop, until every screen through the relay was told the
    /// hub is stopping and its line ended, or [`SETTLE`] passed. Call it
    /// after the feed was stopped and before the relay task is ended.
    pub async fn settle(&self) {
        let end = Instant::now() + SETTLE;
        while self.counts.lines.load(Ordering::Relaxed) > 0 && Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// How the connection is now.
    pub fn status(&self) -> RelayStatus {
        let mut status = self.lock().clone();
        status.tunnels = self.counts.welcomed.load(Ordering::Relaxed);
        status
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, RelayStatus> {
        self.status.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Moves to `state`, with what went wrong last (kept while it dials
    /// again), cleared once connected or off.
    fn set(&self, state: RelayState, relay: Option<&str>, error: Option<String>) {
        let mut status = self.lock();
        let now = crate::now_ms();
        if status.state != state {
            status.since = Some(now);
        }
        status.connected_since = match state {
            RelayState::Connected if status.state == RelayState::Connected => status.connected_since,
            RelayState::Connected => Some(now),
            _ => None,
        };
        status.state = state;
        status.relay = relay.map(str::to_owned);
        status.error = match state {
            RelayState::Connected | RelayState::Off => None,
            _ => error,
        };
    }

    /// Follows the record: connected to the relay while the owner keeps it
    /// on and the hub is not demoted, and to the relay they named; nothing
    /// otherwise. `clients` is the feed a screen's stream is handed to. A
    /// new relay address, or the relay turned off and on again (however
    /// quickly: the record counts each turn on), starts a fresh connection.
    pub fn run(self: Arc<Self>, record: Record, clients: Option<Arc<Clients>>, mut demoted: watch::Receiver<bool>) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut follow = record.follow();
            // The relay connected to now; dropped, it stops.
            let mut current: Option<Session> = None;
            // Whether anyone may still demote the hub.
            let mut demotable = true;
            loop {
                let _ = follow.borrow_and_update();
                let want = if *demoted.borrow() { None } else { wanted(&record).await };
                self.on.store(want.is_some(), Ordering::Relaxed);
                if current.as_ref().map(|c| &c.key) != want.as_ref() {
                    if let Some(session) = current.take() {
                        session.end().await;
                    }
                    match (&want, &self.identity, &clients) {
                        (None, _, _) => self.set(RelayState::Off, None, None),
                        (Some(want), None, _) => self.set(RelayState::Error, Some(&want.origin), Some("the hub's relay key could not be read or made".into())),
                        (Some(want), _, None) => self.set(RelayState::Error, Some(&want.origin), Some("this hub serves no screens (PILL_HUB_CLIENTS)".into())),
                        (Some(want), Some(identity), Some(clients)) => {
                            let (stop, stopped) = watch::channel(false);
                            let task = tokio::spawn(self.clone().session(want.origin.clone(), identity.clone(), clients.clone(), stopped));
                            current = Some(Session { key: want.clone(), stop, task: Some(task) });
                        }
                    }
                }
                tokio::select! {
                    changed = follow.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        // Changes come in runs: they are taken together.
                        // An off and on again inside one is still seen (the
                        // record counts each turn on).
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                    changed = demoted.changed(), if demotable => {
                        // Nobody will demote the hub any more: only the
                        // record is followed from here.
                        demotable = changed.is_ok();
                    }
                }
            }
            drop(current.take());
            self.on.store(false, Ordering::Relaxed);
            self.set(RelayState::Off, None, None);
        })
    }

    /// One relay, connected to and connected to again, until `stop`.
    async fn session(self: Arc<Self>, origin: String, identity: Arc<HubIdentity>, clients: Arc<Clients>, mut stop: watch::Receiver<bool>) {
        let mut backoff = BACKOFF_FIRST;
        let mut replaced = 0u32;
        let most_replaced = self.options.stop_after_replaced.max(1);
        let mut last_error: Option<String> = None;
        let mut outage: Option<Outage> = None;
        loop {
            if *stop.borrow() {
                return;
            }
            self.set(RelayState::Connecting, Some(&origin), last_error.take());
            let attempt = tokio::select! {
                attempt = HubConnection::connect_with(&origin, identity.clone(), self.options.clone()) => attempt,
                _ = stop.changed() => return,
            };
            let reached = attempt.is_ok();
            match attempt {
                Ok(mut connection) => {
                    let since = Instant::now();
                    self.set(RelayState::Connected, Some(&origin), None);
                    if let Some(over) = outage.take() {
                        eprintln!("{}", reached_again_line(over.tries, over.since.elapsed()));
                    }
                    // Card requests answered at once on this connection.
                    let card_slots = Arc::new(Semaphore::new(card_tasks(connection.welcome().limits.max_streams)));
                    // Cards (and downloads, on the same queue) are waited
                    // for only while their queue may still give one: it
                    // ends with the connection, as the streams do.
                    let mut taking_cards = self.options.cards || self.options.downloads;
                    loop {
                        tokio::select! {
                            next = connection.next_any(taking_cards) => match next {
                                Some(Accepted::Stream(pending)) => match self.unauth_slots.clone().try_acquire_owned() {
                                    Ok(slot) => {
                                        // Its one deadline starts as the
                                        // slot is taken, not when the task
                                        // first runs.
                                        let deadline = deadline_after(self.unauth);
                                        tokio::spawn(self.clone().tunnel(pending, clients.clone(), slot, deadline));
                                    }
                                    // Too many screens proving themselves
                                    // now: this one is turned away before
                                    // any handshake, and may try again.
                                    Err(_) => {
                                        let _ = tokio::time::timeout(Duration::from_secs(1), pending.reject(pill_link_protocol::close::LIMIT, "too many screens connecting: try again shortly")).await;
                                    }
                                },
                                // A download (`/d`) first: its own link store,
                                // never the cards, under the same slots.
                                Some(Accepted::Card(request)) if request.head.is_download() => match (self.downloads.get(), card_slots.clone().try_acquire_owned()) {
                                    (None, _) => request.reply.abort("this hub serves no downloads"),
                                    (Some(_), Err(_)) => request.reply.abort("too many download requests"),
                                    (Some(downloads), Ok(slot)) => {
                                        let downloads = downloads.clone();
                                        tokio::spawn(async move {
                                            crate::file_downloads::serve_download(downloads, request).await;
                                            drop(slot);
                                        });
                                    }
                                },
                                Some(Accepted::Card(card)) => match (self.cards.get(), card_slots.clone().try_acquire_owned()) {
                                    (None, _) => card.reply.abort("this hub serves no cards"),
                                    // As many as the relay keeps open for
                                    // the hub are being answered: this one
                                    // is turned away at once.
                                    (Some(_), Err(_)) => card.reply.abort("too many card requests"),
                                    (Some(cards), Ok(slot)) => {
                                        let cards = cards.clone();
                                        tokio::spawn(async move {
                                            serve_card(cards, card).await;
                                            drop(slot);
                                        });
                                    }
                                },
                                Some(Accepted::CardsDone) => taking_cards = false,
                                None => break,
                            },
                            _ = stop.changed() => {
                                connection.close().await;
                                return;
                            }
                        }
                    }
                    let why = connection.disconnect();
                    let taken = why.as_ref().is_some_and(|d| d.code == pill_link_protocol::close::REPLACED);
                    replaced = if !taken {
                        0
                    } else if since.elapsed() >= self.options.replaced_reset_after {
                        1
                    } else {
                        replaced.saturating_add(1)
                    };
                    eprintln!("{}", dropped_line(why.as_ref(), since.elapsed(), replaced));
                    if taken {
                        let said = "another process with this hub's key took its place at the relay".to_owned();
                        if replaced >= most_replaced {
                            self.set(RelayState::Replaced, Some(&origin), Some(said));
                            // Stays so until the owner turns it off (or
                            // names another relay), which stops this.
                            let _ = stop.changed().await;
                            return;
                        }
                        self.set(RelayState::Disconnected, Some(&origin), Some(said));
                        tokio::select! {
                            _ = tokio::time::sleep(self.options.replaced_backoff) => {}
                            _ = stop.changed() => return,
                        }
                        continue;
                    }
                    if since.elapsed() > Duration::from_secs(60) {
                        backoff = BACKOFF_FIRST;
                    }
                    let said = why.map(|d| if d.reason.is_empty() { format!("closed ({})", d.code) } else { format!("{} ({})", d.reason, d.code) }).unwrap_or_else(|| "the connection dropped".into());
                    self.set(RelayState::Disconnected, Some(&origin), Some(said.clone()));
                    last_error = Some(said);
                }
                Err(err) => {
                    let said = err.to_string();
                    self.set(RelayState::Error, Some(&origin), Some(said.clone()));
                    last_error = Some(said);
                }
            }
            // Somewhere between half the wait and all of it, so hubs that
            // lost the relay together do not all dial at one moment.
            let half = backoff / 2;
            let jitter = Duration::from_millis(u64::from(rand_u16()) % (half.as_millis() as u64).max(1));
            let wait = half + jitter;
            if !reached {
                let now = Instant::now();
                let outage = outage.get_or_insert_with(|| Outage::new(now));
                if outage.failed(backoff, now) {
                    eprintln!("{}", unreached_line(last_error.as_deref().unwrap_or_default(), wait, outage.tries));
                }
            }
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = stop.changed() => return,
            }
            backoff = (backoff * 2).min(BACKOFF_MOST);
        }
    }

    /// One stream a screen opened: its end-to-end handshake, then its line
    /// to the feed. `slot` is one of the slots for screens proving
    /// themselves, given back once the feed lets it in or it ends;
    /// `deadline`, set as it was taken, bounds the handshake and the first
    /// frame together.
    async fn tunnel(self: Arc<Self>, pending: PendingStream, clients: Arc<Clients>, slot: OwnedSemaphorePermit, deadline: tokio::time::Instant) {
        let (slot, held) = Proving::holding(slot);
        let bridging = Bridging { deadline, limits: self.limits, slot: Some(Box::new(slot)), over: Box::pin(std::future::pending()), counts: self.counts.clone(), leaving: self.leaving.clone(), socket: false };
        let serve = |line, asked| match asked {
            Asked::Feed => clients.serve_channel(line, None, Some(Box::new(held))),
            Asked::ScreenVnc(asked) => clients.serve_screen_vnc(line, asked),
        };
        handshake_then_bridge(pending.handshake(), serve, bridging).await;
    }
}

/// The slot of a stream through the relay, given back by whichever comes
/// first: the feed lets its screen in, or its bridge drops it.
type Slot = Arc<Mutex<Option<OwnedSemaphorePermit>>>;

/// What the feed lets go of once it knows the screen of a stream through the
/// relay, as [`crate::e2e`]'s does straight to the hub. Asked before a pairing
/// link is spent: a slot already gone is a stream that ended, and is not let
/// in.
struct Proving(Weak<Mutex<Option<OwnedSemaphorePermit>>>);

impl Proving {
    /// `slot`, as the bridge owns it, and what the feed holds of it.
    fn holding(slot: OwnedSemaphorePermit) -> (Slot, Proving) {
        let slot = Arc::new(Mutex::new(Some(slot)));
        let held = Proving(Arc::downgrade(&slot));
        (slot, held)
    }
}

impl pill_sync::Held for Proving {
    fn let_in(self: Box<Self>) -> bool {
        self.0.upgrade().is_some_and(|slot| slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take().is_some())
    }
}

/// Answers one card request with the hub's cards: the request as
/// [`Cards::serve`] takes it, then the answer's head, then its body as it is
/// read, in the relay's frames. Up to the head it has
/// [`CARD_ANSWER_TIMEOUT`]. A `HEAD`, or a 204, 205 or 304, sends the head
/// alone. A body that fails to be read is cut off, so its caller never
/// takes it for whole; a caller that went away ends it too.
#[doc(hidden)]
pub async fn serve_card(cards: Arc<Cards>, card: pill_link_client::CardRequest) {
    let pill_link_client::CardRequest { head, body, mut reply } = card;
    let bodiless = head.method.eq_ignore_ascii_case("HEAD");
    let request = crate::cards::http::CardRequest { method: head.method, token: head.token, path: head.path, query: head.query, origin: head.origin, headers: head.headers, body: body.to_vec() };
    let deadline = tokio::time::Instant::now() + CARD_ANSWER_TIMEOUT;
    let Ok(answer) = tokio::time::timeout_at(deadline, cards.serve(request)).await else {
        reply.abort("timed out");
        return;
    };
    let crate::cards::http::CardResponse { status, headers, body } = answer;
    match tokio::time::timeout_at(deadline, reply.head(status, &CardResponseHead { headers })).await {
        Ok(Ok(())) => {}
        Ok(Err(_)) => {
            reply.abort("the answer's head was not sent");
            return;
        }
        Err(_) => {
            reply.abort("timed out");
            return;
        }
    }
    if bodiless || matches!(status, 204 | 205 | 304) || body.is_empty() {
        reply.finish();
        return;
    }
    let mut chunks = body.into_chunks();
    while let Some(chunk) = chunks.recv().await {
        match chunk {
            Ok(bytes) => {
                // The relay ended the stream (the caller went away, or a
                // limit): nothing more to send.
                if reply.body(&bytes).await.is_err() {
                    reply.abort("the card's stream ended");
                    return;
                }
            }
            Err(_) => {
                reply.abort("read failed");
                return;
            }
        }
    }
    reply.finish();
}

/// The most characters of what a relay or the network said that go on the
/// hub's log.
const SAID_MOST: usize = 200;

/// What a relay or the network said, for the hub's log: quoted, on one line
/// whatever it holds, at most [`SAID_MOST`] characters of it.
fn quoted(said: &str) -> String {
    format!("{:?}", said.chars().take(SAID_MOST).collect::<String>())
}

/// What the hub's log says of a relay connection that ended by itself (one
/// the hub let go of is not said): never the relay's address, the hub's id
/// or anything of its key. `streak` is how many times running another
/// process took the hub's place.
fn dropped_line(why: Option<&pill_link_client::Disconnect>, uptime: Duration, streak: u32) -> String {
    let (code, reason) = why.map_or(("none".to_owned(), ""), |d| (d.code.to_string(), d.reason.as_str()));
    format!("pill-hub: the relay connection ended: code={code} reason={} uptime_ms={} replaced_streak={streak}", quoted(reason), uptime.as_millis())
}

/// What the hub's log says of a relay it could not connect to, `tries` times
/// running (those not said among them), tried again after `wait`.
fn unreached_line(error: &str, wait: Duration, tries: u32) -> String {
    format!("pill-hub: the relay was not reached: error={} backoff_ms={} tries={tries}", quoted(error), wait.as_millis())
}

/// What the hub's log says of a relay reached after `tries` that failed, the
/// first of them `outage` ago.
fn reached_again_line(tries: u32, outage: Duration) -> String {
    format!("pill-hub: the relay was reached again: failed_tries={tries} outage_ms={}", outage.as_millis())
}

/// Tries to reach the relay that failed, one after another, and which of them
/// go on the hub's log: the first, each whose wait has grown, then one every
/// [`UNREACHED_SAID_EVERY`], so a relay gone for days does not fill it.
struct Outage {
    /// When the first of them failed.
    since: Instant,
    tries: u32,
    /// The last one said: the backoff it was at, and when.
    said: Option<(Duration, Instant)>,
}

impl Outage {
    fn new(since: Instant) -> Outage {
        Outage { since, tries: 0, said: None }
    }

    /// One more try failed at `now`, with the waits grown to `backoff` (before
    /// its jitter): whether it is said.
    fn failed(&mut self, backoff: Duration, now: Instant) -> bool {
        self.tries = self.tries.saturating_add(1);
        let says = self.said.is_none_or(|(at, when)| at != backoff || now.saturating_duration_since(when) >= UNREACHED_SAID_EVERY);
        if says {
            self.said = Some((backoff, now));
        }
        says
    }
}

/// What the relay wants now: an origin, and which turn on of the relay
/// (a new one is a fresh connection).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wanted {
    origin: String,
    turn: u64,
}

/// The relay the owner wants the hub connected to now, if any: whenever
/// they keep it on, whether or not this hub can use one (when it cannot,
/// the status says why rather than reading off).
async fn wanted(record: &Record) -> Option<Wanted> {
    let ws = record.read(|store| store.find::<Workspace>(WORKSPACE_KEY)).await.ok().flatten()?;
    let relay = &ws.connection.relay;
    relay.on.then(|| Wanted { origin: relay.origin().to_owned(), turn: relay.turns_on })
}

/// A few random bits for the backoff's jitter.
fn rand_u16() -> u16 {
    let mut bytes = [0u8; 2];
    let _ = getrandom::fill(&mut bytes);
    u16::from_le_bytes(bytes)
}

/// When a screen still proving itself is put out for another
/// ([`Bridging::over`]).
pub(crate) type Over = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What a bridge is given beside its stream and the feed.
pub(crate) struct Bridging {
    /// When the screen must have sent its first frame by: the same
    /// deadline its handshake had, so both together take no longer than
    /// [`UNAUTH_TUNNEL_TIMEOUT`] (or the hub's own bound).
    pub deadline: tokio::time::Instant,
    pub limits: Limits,
    /// A slot for a screen proving itself: given back, by dropping it, once
    /// the feed welcomes it (or the bridge ends). The feed has let go of it by
    /// then, as it let the screen in ([`Proving`], and [`crate::e2e`]'s straight
    /// to the hub), and dropping it does nothing more. As a screen's VNC is let
    /// in by its ticket, so too.
    pub slot: Option<Box<dyn Send>>,
    /// Ends once the screen's time is up before that: what it held was given
    /// to another, and its socket goes at once. Never, for one that is known.
    pub over: Over,
    pub counts: Arc<Counts>,
    /// The places for screens never welcomed, as they leave
    /// ([`LEAVING_LIMIT`]).
    pub leaving: Arc<Semaphore>,
    /// The stream has a socket of its own, which is waited for as it leaves.
    /// Not through the relay, where a closed stream is forgotten at once.
    pub socket: bool,
}

/// What a stream's first message asks for.
pub enum Asked {
    /// The feed: a line of the screen's.
    Feed,
    /// A cloud sandbox screen's VNC, with the ticket that lets it in.
    ScreenVnc(crate::screen_vnc::LineAsked),
}

/// Reads and drops what a screen still says, `left` of it at most and no
/// message over `most`. Whether the stream is over; if not, it said too much,
/// and is to be read no more.
async fn drop_rest(from_screen: &mut SecureReceiver, most: usize, left: &mut usize) -> bool {
    from_screen.set_max_message(most);
    while *left > 0 {
        match from_screen.recv().await {
            Ok(Some(message)) => *left = left.saturating_sub(message.len().saturating_add(DROPPED_COST)),
            // Too large a message, or one tampered with.
            Err(ClientError::Crypto(_)) => *left = 0,
            Ok(None) | Err(_) => return true,
        }
    }
    false
}

/// Whether a message from the feed is its welcome: a frame whose `t` is
/// `welcome`. Only frames before the welcome are looked at, and those are
/// small.
fn is_welcome(message: &[u8], most: usize) -> bool {
    #[derive(serde::Deserialize)]
    struct Tag<'a> {
        #[serde(borrow)]
        t: std::borrow::Cow<'a, str>,
    }
    pill_sync::codec::unpack(message, most).ok().and_then(|json| serde_json::from_slice::<Tag>(&json).ok().map(|tag| tag.t == "welcome")).unwrap_or(false)
}

/// How often the hub looks whether a key for early frames is past its time.
const EARLY_KEYS_LOOKED_AT: Duration = Duration::from_secs(60);

/// Has `keys` turn when they are due, for as long as the hub runs: a hub no
/// screen comes to would otherwise keep one past its time.
pub(crate) fn turn_early_keys(keys: Arc<EarlyKeys>) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(EARLY_KEYS_LOOKED_AT).await;
            keys.turn();
        }
    })
}

/// Hands the feed a screen's `first` frame, and then the `rest` it said with
/// it. An error only when the feed took not even the first. One that let the
/// line go over the first (a device whose access is gone, say) takes no more:
/// why is on its way to the screen, and is the bridge's to pass on.
async fn tell_first(to_feed: &ToFeed, first: Vec<u8>, rest: impl Iterator<Item = Vec<u8>>) -> Result<(), LineEnded> {
    to_feed.send(first).await?;
    for message in rest {
        if to_feed.send(message).await.is_err() {
            break;
        }
    }
    Ok(())
}

/// Whether what a screen said in its end-to-end hello is only what may be
/// played again: a `hello`, then `pace` and `open` alone. Read as the feed
/// reads frames, so the two never take one message for different things.
fn may_come_early(messages: &[Vec<u8>], most: usize) -> bool {
    messages.iter().enumerate().all(|(at, message)| {
        let frame = pill_sync::codec::decode::<ClientFrame>(message, most);
        if at == 0 {
            matches!(frame, Ok(ClientFrame::Hello(_)))
        } else {
            matches!(frame, Ok(ClientFrame::Pace(_) | ClientFrame::Open(_)))
        }
    })
}

/// The reason the screen is given in the stream's own close: the feed's
/// close code first when it is not a plain close (`4001 …` for a device
/// whose token no longer opens the hub), so the screen acts on it as it
/// would on a socket's close code.
fn close_reason(code: u16, reason: &str) -> String {
    if code == 1000 || code == 1005 {
        reason.to_owned()
    } else if reason.is_empty() {
        code.to_string()
    } else {
        format!("{code} {reason}")
    }
}

/// Waits for `handshake` until `bridging.deadline`, then [`bridge`]s the
/// stream it gives, whose first frame must come by that same deadline. A
/// handshake that fails, is not done in time or is put out
/// (`bridging.over`) ends here, and the slot in `bridging` is given back with
/// it.
pub(crate) async fn handshake_then_bridge<H>(handshake: H, serve: impl FnOnce(DirectLine, Asked), mut bridging: Bridging)
where
    H: Future<Output = Result<SecureStream, pill_link_client::ClientError>>,
{
    let stream = tokio::select! {
        biased;
        () = &mut bridging.over => return,
        done = tokio::time::timeout_at(bridging.deadline, handshake) => done,
    };
    let Ok(Ok(stream)) = stream else { return };
    bridge(stream, serve, bridging).await;
}

/// Joins one end-to-end stream to the feed, as a line of its own; or, where
/// its first message asks for one, to a cloud sandbox screen's VNC
/// ([`Asked`]), over the same line in memory. That message is then no part of
/// what the line carries, and it is the ticket in it that lets the screen in,
/// as the feed's welcome does.
///
/// The screen's first message must come by `bridging.deadline`, what is
/// left of the time its handshake had; nothing reaches the feed before
/// it, and a stream whose deadline already passed is closed at once.
/// Then the feed is given one end of a line in memory ([`DirectLine`]), and
/// this side of it passes each of the feed's messages to the stream and each
/// message from the stream back, one for one and none of them copied. At most
/// [`LINE_BYTES`] wait each way: a screen that takes nothing holds the feed
/// up, which then treats it as any slow one, and a feed that is busy holds
/// the screen up. Until the feed welcomes the screen,
/// nothing larger than a hello is taken from it; once welcomed, as large
/// as the feed takes from any screen, and its slot among the screens
/// proving themselves is given back. Either end closing closes the other:
/// the feed's close code and reason go to the screen in the stream's own
/// close, handed to it within [`LAST_WORDS`], or [`REFUSED_LEAVES`] if it was
/// never welcomed. A stream closed before it was welcomed gives its slot back
/// before it is told, so a screen that sees the close finds room again at once.
///
/// A socket let go with something unread is reset, and the close could be
/// lost with it. So where the stream has one of its own
/// ([`Bridging::socket`]) and was told why it ends, what the screen still
/// says is read and dropped, [`DROPPED_MOST`] at most, until it leaves: for
/// [`LAST_WORDS`] again, or, never welcomed, for [`REFUSED_LEAVES`] and only
/// with one of the few places there are for that. A screen that has not taken
/// the close 5 s after it was sent loses its socket then, welcomed or not.
///
/// One put out for another before the feed knows it ([`Bridging::over`]) is
/// told nothing: its line ends, and its socket goes at once.
///
/// A screen never welcomed has no socket left once this ends, however it
/// ends: its slot, or its place as it leaves, counts the socket until then,
/// and with neither it is dropped at once. One the feed let in without a
/// welcome (a pairing screen, a secret form) is the feed's to count while its
/// line lasts, and as any other never welcomed from when that ends: if it has
/// not taken all it was sent by then (a form's picture is more than waits
/// anywhere on the way), it needs a place there and then. A stream through the
/// relay is counted the same way.
///
/// What the screen said in its end-to-end hello comes first, when it is what
/// may come there ([`may_come_early`]); anything else ends the stream with
/// nothing told to the feed.
pub(crate) async fn bridge(mut stream: SecureStream, serve: impl FnOnce(DirectLine, Asked), bridging: Bridging) {
    let Bridging { deadline, limits, mut slot, mut over, counts, leaving, socket } = bridging;
    // Its place among those never welcomed, as it leaves.
    let mut place: Option<OwnedSemaphorePermit> = None;
    let early = stream.take_early();
    let (mut to_screen, mut from_screen) = stream.split();
    from_screen.set_max_message(limits.before);
    if !may_come_early(&early, limits.before) {
        slot.take();
        let _ = to_screen.close_at_once("1002 only a hello and reads may come early").await;
        return from_screen.let_go().await;
    }
    let mut early = early.into_iter();
    // A frame already waiting is not taken past the deadline either.
    let first = if tokio::time::Instant::now() >= deadline {
        None
    } else {
        tokio::select! {
            biased;
            () = &mut over => return from_screen.let_go().await,
            first = async {
                match early.next() {
                    Some(first) => Some(Ok(Some(first))),
                    None => tokio::time::timeout_at(deadline, from_screen.recv()).await.ok(),
                }
            } => first,
        }
    };
    let first = match first {
        Some(Ok(Some(first))) => first,
        Some(_) => return from_screen.let_go().await,
        None => {
            slot.take();
            let _ = to_screen.close_at_once("no pair or hello came in time").await;
            return from_screen.let_go().await;
        }
    };
    let (line, to_feed, mut from_feed) = DirectLine::new(LINE_BYTES);
    let vnc = crate::screen_vnc::asked_in(&first);
    // Told as its ticket lets a screen's VNC in; the feed says so itself.
    let (mut let_in, limits, asked) = match vnc {
        Some(hello) => {
            let (told, let_in) = oneshot::channel();
            let limits = Limits { after: limits.after.min(crate::screen_vnc::FROM_PERSON_MOST), ..limits };
            (Some(let_in), limits, Asked::ScreenVnc(crate::screen_vnc::LineAsked { hello, let_in: told }))
        }
        None => (None, limits, Asked::Feed),
    };
    let feeds = let_in.is_none();
    serve(line, asked);
    let line_open = feeds.then(|| Held::new(&counts, |c| &c.lines));
    if feeds && tell_first(&to_feed, first, early).await.is_err() {
        slot.take();
        let _ = to_screen.close_at_once("the hub is not taking screens now").await;
        return from_screen.let_go().await;
    }
    // Told once the feed welcomed the screen, before the screen hears it.
    let (raise, mut raised) = oneshot::channel::<()>();
    let mut left = DROPPED_MOST;
    let known = AtomicBool::new(false);
    let up = async {
        let mut waiting = true;
        loop {
            let got = if waiting {
                tokio::select! {
                    biased;
                    welcomed = &mut raised => {
                        waiting = false;
                        if welcomed.is_ok() {
                            from_screen.set_max_message(limits.after);
                        }
                        continue;
                    }
                    got = from_screen.recv() => got,
                }
            } else {
                from_screen.recv().await
            };
            match got {
                Ok(Some(message)) => {
                    if to_feed.send(message).await.is_ok() {
                        continue;
                    }
                    // The feed let the line go: why is on its way to the
                    // screen, and ends this. What it says meanwhile is
                    // dropped, and past its bound not read.
                    if !drop_rest(&mut from_screen, limits.before, &mut left).await {
                        std::future::pending::<()>().await;
                    }
                    break;
                }
                // Closed on purpose, cut short, too large, or tampered with.
                Ok(None) | Err(_) => break,
            }
        }
    };
    let down = async {
        let mut raise = Some(raise);
        let mut welcomed: Option<Held> = None;
        let mut reason = String::new();
        loop {
            let said = tokio::select! {
                biased;
                told = async { let_in.as_mut().expect("asked while there is one").await }, if let_in.is_some() => {
                    let_in = None;
                    if told.is_ok() {
                        if let Some(raise) = raise.take() {
                            let _ = raise.send(());
                        }
                        slot.take();
                        known.store(true, Ordering::Relaxed);
                    }
                    continue;
                }
                said = from_feed.recv() => said,
            };
            match said {
                Some(DirectMessage::Binary(message)) => {
                    if feeds && raise.is_some() && is_welcome(&message, limits.before) {
                        if let Some(raise) = raise.take() {
                            let _ = raise.send(());
                        }
                        slot.take();
                        known.store(true, Ordering::Relaxed);
                        welcomed = Some(Held::new(&counts, |c| &c.welcomed));
                    }
                    let sending = to_screen.send(&message);
                    tokio::pin!(sending);
                    let sent = tokio::select! {
                        biased;
                        sent = &mut sending => sent,
                        // The feed has let go of one it never welcomed (nor a
                        // ticket let in), which nothing counts from here, and it
                        // has yet to take this: only with a place, and not for
                        // long (`overdue`).
                        () = to_feed.ended(), if !known.load(Ordering::Relaxed) && place.is_none() => {
                            place = Some(leaving.clone().try_acquire_owned().ok()?);
                            sending.await
                        }
                    };
                    if sent.is_err() {
                        return None;
                    }
                }
                Some(DirectMessage::Close(code, words)) => {
                    reason = close_reason(code, &words);
                    break;
                }
                None => break,
            }
        }
        drop(welcomed.take());
        let known = known.load(Ordering::Relaxed);
        // Whether it is waited for as it leaves.
        let waits = socket && !reason.is_empty();
        if !known && place.is_none() && (waits || !socket) {
            place = leaving.try_acquire_owned().ok();
        }
        // Refused or let go of before its welcome: still held.
        slot.take();
        let told = if known || place.is_some() {
            to_screen.close(&reason).await
        } else {
            // Nothing counts a stranger with no place from here: told only what
            // is taken without waiting.
            tokio::select! {
                biased;
                told = to_screen.close_at_once(&reason) => told,
                () = std::future::ready(()) => return None,
            }
        };
        // Not told, a stranger's place is still held until its socket goes.
        if !waits || (told.is_err() && known) {
            return None;
        }
        // How long it is waited for.
        match known {
            true => Some(LAST_WORDS),
            false => place.is_some().then_some(REFUSED_LEAVES),
        }
    };
    let overdue = async {
        to_feed.ended().await;
        tokio::time::sleep(REFUSED_LEAVES).await;
        // Looked at now, for its welcome may have been among the last words.
        if known.load(Ordering::Relaxed) {
            tokio::time::sleep(LAST_WORDS - REFUSED_LEAVES).await;
        }
    };
    let leaves = tokio::select! {
        _ = up => None,
        leaves = down => leaves,
        _ = overdue => None,
        () = over => None,
    };
    // The line ends here, for the feed too; only the screen may be left.
    drop((line_open, to_feed, from_feed));
    if let Some(within) = leaves {
        let _ = tokio::time::timeout(within, drop_rest(&mut from_screen, limits.before, &mut left)).await;
    }
    if !known.into_inner() {
        from_screen.let_go().await;
    }
    // Its place, or the slot of one that ended by itself, only now.
    drop((place, slot));
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    #[test]
    fn the_relay_is_sent_the_release_user_agent_alone() {
        let identity = Arc::new(HubIdentity::generate());
        for relay in [Relay::new(Some(identity.clone()), Arc::default(), Duration::from_secs(5), 4), Relay::new(None, Arc::default(), Duration::from_secs(5), 4)] {
            let agent = relay.options.user_agent.clone().expect("a user agent");
            assert_eq!(agent, crate::release::outbound_user_agent());
            if env!("PILL_BUILD_VERSION_SET").is_empty() {
                assert_eq!(agent, crate::release::DEV_USER_AGENT, "built from source");
            }
            assert!(agent == "pill-hub" || agent.starts_with("pill-hub/"), "{agent}");
            assert!(!agent.contains('+'), "no build metadata: {agent}");
            assert!(!agent.contains(&identity.hub_id().to_string()), "never the hub's id: {agent}");
            let commit = env!("PILL_GIT_SHA");
            if commit.len() >= 7 {
                assert!(!agent.contains(&commit[..7]), "never the commit: {agent}");
            }
        }
    }

    fn keys_in(dir: &Path) -> Keys {
        Keys::open_with_key(&dir.join("keys.db"), &dir.join("local.key"), crate::keys::Kek::random().unwrap()).unwrap()
    }

    #[test]
    fn the_hubs_key_is_made_once_kept_sealed_and_read_back() {
        let dir = std::env::temp_dir().join(format!("pill-relay-identity-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = keys_in(&dir);
        let made = load_identity(&keys, &dir).unwrap();
        let again = load_identity(&keys, &dir).unwrap();
        assert_eq!(made.hub_key(), again.hub_key());
        // No file of its own: it is in keys.db.
        assert!(!dir.join(LEGACY_IDENTITY_FILE).exists());
        // The id is the relay's form of it: 32 characters of a-z2-7; the
        // key 43 of base64url.
        assert_eq!(made.hub_id().to_string().len(), 32);
        assert_eq!(made.hub_key().to_string().len(), 43);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_seed_an_earlier_build_left_in_a_file_is_taken_in_once_and_the_file_removed() {
        let dir = std::env::temp_dir().join(format!("pill-relay-legacy-{}-{}", std::process::id(), crate::now_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        let earlier = HubIdentity::generate();
        std::fs::write(dir.join(LEGACY_IDENTITY_FILE), earlier.secret_bytes().as_ref()).unwrap();
        let keys = keys_in(&dir);
        assert_eq!(load_identity(&keys, &dir).unwrap().hub_key(), earlier.hub_key(), "the same hub key as before");
        assert!(!dir.join(LEGACY_IDENTITY_FILE).exists(), "the plain file is gone");
        assert_eq!(load_identity(&keys, &dir).unwrap().hub_key(), earlier.hub_key());
        // A file that is not a seed is removed; the key kept stays.
        std::fs::write(dir.join(LEGACY_IDENTITY_FILE), b"short").unwrap();
        assert_eq!(load_identity(&keys, &dir).unwrap().hub_key(), earlier.hub_key());
        assert!(!dir.join(LEGACY_IDENTITY_FILE).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_welcome_is_told_from_any_other_frame_plain_or_deflated() {
        use pill_proto::client::{FeedFrame, Ping};
        use pill_sync::codec::{encode, pack, Packing};
        let welcome = format!(r#"{{"t":"welcome","rev":12,"batch_ms":100,"screenful":400,"features":[],"pad":"{}"}}"#, "w".repeat(2000));
        let most = Limits::default().before;
        assert!(is_welcome(&pack(welcome.as_bytes(), Packing { deflate_over: usize::MAX, level: 1 }), most));
        assert!(is_welcome(&pack(welcome.as_bytes(), Packing { deflate_over: 1, level: 9 }), most), "deflated too");
        assert!(!is_welcome(&encode(&FeedFrame::Pong(Ping { n: 1 }), Packing::default()), most));
        // A field named like it elsewhere, or no frame at all, is not one.
        assert!(!is_welcome(&pack(br#"{"t":"pong","x":{"t":"welcome"}}"#, Packing::default()), most));
        assert!(!is_welcome(b"", most));
        assert!(!is_welcome(b"\x01\x00not json", most));
    }

    #[test]
    fn the_feeds_close_code_leads_the_reason_unless_it_is_a_plain_close() {
        assert_eq!(close_reason(4001, "the device is not paired"), "4001 the device is not paired");
        assert_eq!(close_reason(4001, ""), "4001");
        assert_eq!(close_reason(1001, "the hub is stopping"), "1001 the hub is stopping");
        assert_eq!(close_reason(1000, "paired"), "paired");
        assert_eq!(close_reason(1005, ""), "");
    }

    #[test]
    fn the_status_says_since_when_and_why_and_forgets_the_error_once_connected() {
        let relay = Relay::new(Some(Arc::new(HubIdentity::generate())), Arc::default(), UNAUTH_TUNNEL_TIMEOUT, UNAUTH_TUNNEL_LIMIT);
        assert_eq!(relay.status().state, RelayState::Off);
        assert!(relay.status().since.is_some(), "off says since when, from the start");
        assert_eq!(relay.status().hub_id.as_ref().map(String::len), Some(32));
        relay.set(RelayState::Error, Some("https://pill.link"), Some("refused".into()));
        assert_eq!(relay.status().error.as_deref(), Some("refused"));
        relay.set(RelayState::Connecting, Some("https://pill.link"), Some("refused".into()));
        assert_eq!(relay.status().error.as_deref(), Some("refused"), "the last error stays while it tries again");
        relay.set(RelayState::Connected, Some("https://pill.link"), None);
        let status = relay.status();
        assert_eq!((status.state, status.error.as_deref()), (RelayState::Connected, None));
        assert!(status.connected_since.is_some());
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["state"], "connected");
        assert_eq!(json["relay"], "https://pill.link");
        relay.set(RelayState::Off, None, None);
        assert_eq!(relay.status().connected_since, None);
        assert_eq!(UNAUTH_TUNNEL_TIMEOUT, Duration::from_secs(30));
        assert_eq!(unauth_limit(None), UNAUTH_TUNNEL_LIMIT);
        assert_eq!((unauth_limit(Some(0)), unauth_limit(Some(64)), unauth_limit(Some(u64::MAX))), (1, 64, UNAUTH_TUNNEL_LIMIT_MOST));
    }

    /// A relay's own words reach the hub's log on one line, quoted and cut.
    #[test]
    fn the_log_says_why_the_relay_went_on_one_line() {
        let gone = pill_link_client::Disconnect { code: 4013, reason: "taken\npill-hub: made up \"line\"\u{1b}[31m".into() };
        assert_eq!(
            dropped_line(Some(&gone), Duration::from_millis(1_234), 2),
            r#"pill-hub: the relay connection ended: code=4013 reason="taken\npill-hub: made up \"line\"\u{1b}[31m" uptime_ms=1234 replaced_streak=2"#
        );
        assert_eq!(dropped_line(None, Duration::ZERO, 0), r#"pill-hub: the relay connection ended: code=none reason="" uptime_ms=0 replaced_streak=0"#);
        assert_eq!(unreached_line("timed out: connecting to the relay", Duration::from_millis(250), 3), r#"pill-hub: the relay was not reached: error="timed out: connecting to the relay" backoff_ms=250 tries=3"#);
        assert_eq!(reached_again_line(12, Duration::from_millis(61_500)), "pill-hub: the relay was reached again: failed_tries=12 outage_ms=61500");
        assert_eq!(quoted(&"é".repeat(1_000)).chars().count(), SAID_MOST + 2);
    }

    /// A relay gone for a day: each longer wait is said, then four lines an
    /// hour, not one for each of thousands of tries.
    #[test]
    fn a_long_outage_is_said_as_its_waits_grow_then_only_now_and_then() {
        let start = Instant::now();
        let mut outage = Outage::new(start);
        let (mut at, mut backoff) = (start, BACKOFF_FIRST);
        let mut said = Vec::new();
        while at - start < Duration::from_secs(24 * 60 * 60) {
            if outage.failed(backoff, at) {
                said.push((outage.tries, backoff, at));
            }
            at += backoff;
            backoff = (backoff * 2).min(BACKOFF_MOST);
        }
        let growing: Vec<(u32, u128)> = said.iter().take(8).map(|(tries, backoff, _)| (*tries, backoff.as_millis())).collect();
        assert_eq!(growing, [(1, 250), (2, 500), (3, 1_000), (4, 2_000), (5, 4_000), (6, 8_000), (7, 16_000), (8, 30_000)]);
        assert!(outage.tries > 2_800, "{}", outage.tries);
        assert_eq!(said.len(), 8 + 95, "every 15 minutes after");
        assert!(said[7..].windows(2).all(|two| two[1].2 - two[0].2 == UNREACHED_SAID_EVERY));
        // The next outage starts over, its waits already long or not.
        assert!(Outage::new(at).failed(BACKOFF_MOST, at));
    }

    #[test]
    fn card_tasks_are_a_quarter_of_the_relays_streams_held_to_one_to_sixty_four() {
        // pill.link's 256 streams a hub: as many cards as the relay keeps open for it.
        assert_eq!(card_tasks(256), 64);
        assert_eq!((card_tasks(8), card_tasks(3), card_tasks(0)), (2, 1, 1));
        assert_eq!(card_tasks(u32::MAX), CARD_TASKS_MOST);
    }

    use pill_link_client::{accept_direct, connect_device_url, DeviceOptions, DirectOptions};

    /// A bridging of a direct stream, with one of `slots` taken, due by
    /// `deadline`.
    fn bridging(deadline: tokio::time::Instant, slots: &Arc<Semaphore>) -> Bridging {
        Bridging { deadline, limits: Limits::default(), slot: Some(Box::new(slots.clone().try_acquire_owned().unwrap())), over: Box::pin(std::future::pending()), counts: Arc::new(Counts::default()), leaving: Arc::new(Semaphore::new(LEAVING_LIMIT)), socket: true }
    }

    /// A local address a device can open one direct stream to.
    async fn listener() -> (tokio::net::TcpListener, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/e2e", listener.local_addr().unwrap());
        (listener, url)
    }

    /// A device that opens a stream, sends `first` if any (saying so on
    /// `sent`), and then waits for the hub to close it.
    fn device(url: String, key: pill_link_client::HubKey, first: Option<&'static [u8]>, sent: Option<oneshot::Sender<()>>) -> JoinHandle<()> {
        tokio::spawn(async move {
            let mut stream = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
            if let Some(first) = first {
                stream.send(first).await.unwrap();
            }
            if let Some(sent) = sent {
                let _ = sent.send(());
            }
            while let Ok(Some(_)) = stream.recv().await {}
        })
    }

    #[test]
    fn a_deadline_set_absurdly_far_is_no_bound_never_a_panic() {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_time().build().unwrap();
        runtime.block_on(async {
            let now = tokio::time::Instant::now();
            assert!(deadline_after(Duration::from_secs(15)) - now >= Duration::from_secs(15));
            assert!(deadline_after(Duration::from_millis(u64::MAX)) > now + Duration::from_secs(60 * 60 * 24 * 365));
            assert!(deadline_after(Duration::MAX) > now + Duration::from_secs(60 * 60 * 24 * 365));
        });
    }

    #[tokio::test(start_paused = true)]
    async fn a_handshake_that_never_ends_is_cut_at_the_one_deadline_and_its_slot_given_back() {
        let slots = Arc::new(Semaphore::new(1));
        let start = tokio::time::Instant::now();
        let mut served = false;
        let never = std::future::pending::<Result<SecureStream, ClientError>>();
        // Bounded itself, so a deadline that stopped working fails here
        // rather than hanging.
        tokio::time::timeout(2 * UNAUTH_TUNNEL_TIMEOUT, handshake_then_bridge(never, |_, _| served = true, bridging(deadline_after(UNAUTH_TUNNEL_TIMEOUT), &slots))).await.expect("cut by its own deadline");
        assert_eq!(start.elapsed(), UNAUTH_TUNNEL_TIMEOUT, "cut exactly at the deadline");
        assert!(!served, "nothing reached the feed");
        assert_eq!(slots.available_permits(), 1, "the slot is given back");
    }

    #[tokio::test]
    async fn the_first_frame_has_only_what_the_handshake_left() {
        // The handshake takes most of the bound, then the screen says
        // nothing: the stream is closed when the one bound is up, not a
        // whole bound after the handshake.
        // Real time, with room to spare on a busy machine: the old
        // behaviour (a whole bound again after the handshake) would take
        // at least stall + unauth = 4.5 s.
        let unauth = Duration::from_millis(3000);
        let stall = Duration::from_millis(1500);
        let identity = HubIdentity::generate();
        let (listener, url) = listener().await;
        let device = device(url, identity.hub_key(), None, None);
        let (tcp, _) = listener.accept().await.unwrap();
        let slots = Arc::new(Semaphore::new(1));
        let start = tokio::time::Instant::now();
        let deadline = deadline_after(unauth);
        let mut shook = false;
        let slow = async {
            tokio::time::sleep(stall).await;
            let done = accept_direct(tcp, &identity, DirectOptions { handshake_timeout: unauth, max_message: Limits::default().before }).await;
            shook = done.is_ok();
            done
        };
        let mut served = false;
        handshake_then_bridge(slow, |_, _| served = true, bridging(deadline, &slots)).await;
        let took = start.elapsed();
        // The handshake did finish, after its stall, so what ended the
        // stream was the first frame's wait, on what the handshake left.
        assert!(shook, "the handshake finished");
        assert!(took >= stall, "the handshake took its stall first: {took:?}");
        assert!(took < unauth + Duration::from_millis(800), "handshake and first frame together within the one bound, not {stall:?} more: {took:?}");
        assert!(!served, "nothing reached the feed");
        assert_eq!(slots.available_permits(), 1, "the slot is given back");
        tokio::time::timeout(Duration::from_secs(5), device).await.expect("the device's stream was closed").unwrap();
    }

    #[tokio::test]
    async fn a_first_frame_waiting_past_the_deadline_is_not_taken() {
        let identity = HubIdentity::generate();
        let (listener, url) = listener().await;
        let (sent, was_sent) = oneshot::channel();
        let device = device(url, identity.hub_key(), Some(br#"{"t":"hello","token":"x"}"#), Some(sent));
        let (tcp, _) = listener.accept().await.unwrap();
        let deadline = deadline_after(Duration::from_millis(200));
        let secure = accept_direct(tcp, &identity, DirectOptions::default()).await.unwrap();
        was_sent.await.unwrap();
        tokio::time::sleep_until(deadline + Duration::from_millis(100)).await;
        let slots = Arc::new(Semaphore::new(1));
        let mut served = false;
        let start = tokio::time::Instant::now();
        bridge(secure, |_, _| served = true, bridging(deadline, &slots)).await;
        assert!(start.elapsed() < Duration::from_secs(1), "closed at once");
        assert!(!served, "a frame that came in but was not read by the deadline does not reach the feed");
        assert_eq!(slots.available_permits(), 1);
        tokio::time::timeout(Duration::from_secs(5), device).await.expect("the device's stream was closed").unwrap();
    }

    /// A stream the hub closes before welcoming it gives its slot back
    /// before the screen is told: one that sees the close finds room again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stream_closed_unwelcomed_gives_its_slot_back_before_the_screen_hears_it() {
        let identity = HubIdentity::generate();
        // Past its deadline already; silent until it; and one whose feed lets
        // go of the line at once.
        for (wait, first) in [(0, None), (100, None), (5_000, Some(br#"{"t":"hello","token":"x"}"#.as_slice()))] {
            let (listener, url) = listener().await;
            let slots = Arc::new(Semaphore::new(1));
            let (key, seen) = (identity.hub_key(), slots.clone());
            let screen = tokio::spawn(async move {
                let mut stream = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
                if let Some(first) = first {
                    stream.send(first).await.unwrap();
                }
                let end = stream.recv().await;
                (matches!(end, Ok(None)), seen.available_permits())
            });
            let (tcp, _) = listener.accept().await.unwrap();
            let secure = accept_direct(tcp, &identity, DirectOptions::default()).await.unwrap();
            bridge(secure, |line, _| drop(line), bridging(deadline_after(Duration::from_millis(wait)), &slots)).await;
            let (closed, free) = tokio::time::timeout(Duration::from_secs(5), screen).await.expect("the stream was closed").unwrap();
            assert!(closed, "closed on purpose, after {wait} ms");
            assert_eq!(free, 1, "its slot free as the screen hears it, after {wait} ms");
        }
    }

    /// A screen the feed takes the first frame of and then refuses, its
    /// close code said and no welcome, gives its slot back before it is told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_screen_the_feed_refuses_gives_its_slot_back_before_it_hears_the_close() {
        const HELLO: &[u8] = br#"{"t":"hello","token":"x"}"#;
        let identity = HubIdentity::generate();
        let (listener, url) = listener().await;
        let slots = Arc::new(Semaphore::new(1));
        let (key, seen) = (identity.hub_key(), slots.clone());
        let screen = tokio::spawn(async move {
            let mut stream = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
            stream.send(HELLO).await.unwrap();
            let end = stream.recv().await;
            (matches!(end, Ok(None)), seen.available_permits())
        });
        let (tcp, _) = listener.accept().await.unwrap();
        let secure = accept_direct(tcp, &identity, DirectOptions::default()).await.unwrap();
        let mut feed = None;
        let serve = |mut line: DirectLine, _| {
            feed = Some(tokio::spawn(async move {
                let first = line.recv().await.unwrap();
                line.close(4001, "the device is not paired").await;
                // Holds the line until the bridge lets go of it.
                while line.recv().await.is_some() {}
                first
            }));
        };
        let bridging = bridging(deadline_after(Duration::from_secs(5)), &slots);
        let counts = bridging.counts.clone();
        tokio::time::timeout(Duration::from_secs(10), bridge(secure, serve, bridging)).await.expect("ended by the feed's close");
        let (closed, free) = tokio::time::timeout(Duration::from_secs(5), screen).await.expect("the stream was closed").unwrap();
        assert!(closed, "closed on purpose");
        assert_eq!(free, 1, "its slot free as the screen hears it");
        let first = tokio::time::timeout(Duration::from_secs(5), feed.expect("the feed was given the line")).await.expect("the line was let go of").unwrap();
        assert_eq!(first, HELLO, "the feed had read its first frame");
        assert_eq!(counts.welcomed.load(Ordering::Relaxed), 0, "never welcomed");
    }

    #[tokio::test]
    async fn a_first_frame_in_time_reaches_the_feed() {
        let identity = HubIdentity::generate();
        let (listener, url) = listener().await;
        let device = device(url, identity.hub_key(), Some(br#"{"t":"hello","token":"x"}"#), None);
        let (tcp, _) = listener.accept().await.unwrap();
        let slots = Arc::new(Semaphore::new(1));
        let handshake = accept_direct(tcp, &identity, DirectOptions::default());
        let mut served = false;
        // The feed here takes the line and lets it go at once.
        handshake_then_bridge(handshake, |_, _| served = true, bridging(deadline_after(Duration::from_secs(5)), &slots)).await;
        assert!(served, "the first frame reached the feed");
        assert_eq!(slots.available_permits(), 1);
        tokio::time::timeout(Duration::from_secs(5), device).await.expect("the device's stream was closed").unwrap();
    }

    /// A first message that asks for a screen's VNC opens that, never the
    /// feed, which is told nothing: its ticket lets it in, which gives its
    /// slot back and takes larger messages; refused, it is closed.
    #[tokio::test]
    async fn a_stream_that_asks_for_a_screens_vnc_is_given_it_and_never_the_feed() {
        let ticket = "0123456789abcdef".repeat(4);
        let hello = serde_json::json!({ "t": "session_vnc", "session_id": "ise_01JD0000000000000000000001", "ticket": ticket }).to_string();
        let identity = HubIdentity::generate();
        for lets_in in [true, false] {
            let (listener, url) = listener().await;
            let (key, hello) = (identity.hub_key(), hello.clone());
            let device = tokio::spawn(async move {
                let mut stream = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
                stream.send(hello.as_bytes()).await.unwrap();
                let mut heard = Vec::new();
                // Until it is closed on purpose, never cut short.
                while let Some(message) = stream.recv().await.unwrap() {
                    if heard.is_empty() {
                        stream.send(&vec![7u8; 100_000]).await.unwrap();
                    }
                    heard.push(message);
                }
                heard
            });
            let (tcp, _) = listener.accept().await.unwrap();
            let slots = Arc::new(Semaphore::new(1));
            let free = slots.clone();
            let serve = |mut line: DirectLine, asked| {
                let Asked::ScreenVnc(crate::screen_vnc::LineAsked { hello, let_in }) = asked else { panic!("the feed was given it") };
                assert_eq!((hello.session_id.as_str(), hello.ticket), ("ise_01JD0000000000000000000001", "0123456789abcdef".repeat(4)));
                tokio::spawn(async move {
                    assert_eq!(free.available_permits(), 0, "still proving itself");
                    if !lets_in {
                        return line.close(4403, "ask a new ticket for this screen").await;
                    }
                    let_in.send(()).unwrap();
                    line.send(b"RFB 003.008\n".to_vec()).await.unwrap();
                    // What asked for it is no part of it; larger than a hello.
                    assert_eq!(line.recv().await.unwrap(), vec![7u8; 100_000]);
                    assert_eq!(free.available_permits(), 1, "known by its ticket");
                    line.close(4410, "the screen was stopped").await;
                });
            };
            let bridging = Bridging { limits: Limits { before: 1 << 10, after: 1 << 20 }, ..bridging(deadline_after(Duration::from_secs(5)), &slots) };
            let counts = bridging.counts.clone();
            let handshake = accept_direct(tcp, &identity, DirectOptions::default());
            let (said, ()) = soon(async { tokio::join!(device, handshake_then_bridge(handshake, serve, bridging)) }).await;
            assert_eq!(said.unwrap(), if lets_in { vec![b"RFB 003.008\n".to_vec()] } else { Vec::new() });
            assert_eq!((slots.available_permits(), counts.lines.load(Ordering::Relaxed), counts.welcomed.load(Ordering::Relaxed)), (1, 0, 0), "no line of the feed's");
        }
    }

    /// A device's direct stream, a hello sent on it, and the hub's end.
    async fn streams() -> (SecureStream, SecureStream) {
        let identity = HubIdentity::generate();
        let (listener, url) = listener().await;
        let key = identity.hub_key();
        let screen = tokio::spawn(async move {
            let mut stream = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
            stream.send(br#"{"t":"hello"}"#).await.unwrap();
            stream
        });
        let (tcp, _) = listener.accept().await.unwrap();
        let secure = accept_direct(tcp, &identity, DirectOptions::default()).await.unwrap();
        (screen.await.unwrap(), secure)
    }

    /// A device and the hub's end of its stream, joined to a stand-in for the
    /// feed: the device's stream, the feed's end of the line, the bridge.
    async fn bridged(limits: Limits, slots: &Arc<Semaphore>) -> (SecureStream, DirectLine, Arc<Counts>, JoinHandle<()>) {
        bridged_as(Bridging { limits, ..bridging(deadline_after(Duration::from_secs(20)), slots) }).await
    }

    async fn bridged_as(bridging: Bridging) -> (SecureStream, DirectLine, Arc<Counts>, JoinHandle<()>) {
        let (screen, secure) = streams().await;
        let counts = bridging.counts.clone();
        let (give, given) = oneshot::channel();
        let bridge = tokio::spawn(bridge(secure, move |line, _| drop(give.send(line)), bridging));
        let mut line = given.await.unwrap();
        assert_eq!(line.recv().await.unwrap(), br#"{"t":"hello"}"#);
        (screen, line, counts, bridge)
    }

    /// The feed's welcome, as it packs one.
    fn welcome() -> Vec<u8> {
        pill_sync::codec::pack(br#"{"t":"welcome","rev":1}"#, pill_sync::codec::Packing::default()).to_vec()
    }

    #[test]
    fn only_a_hello_and_reads_may_come_early() {
        let said = |frames: &[&str]| -> Vec<Vec<u8>> { frames.iter().map(|f| pill_sync::codec::pack(f.as_bytes(), pill_sync::codec::Packing::default()).to_vec()).collect() };
        let hello = r#"{"t":"hello","token":"x"}"#;
        let open = r#"{"t":"open","thread":"thr_01JD0000000000000000000001","have":4}"#;
        let vnc = r#"{"t":"session_vnc","session_id":"ise_01JD0000000000000000000001","ticket":"x"}"#;
        for good in [&[][..], &[hello], &[hello, r#"{"t":"pace","low_bandwidth":true}"#, open, open]] {
            assert!(may_come_early(&said(good), 1 << 10), "{good:?}");
        }
        for bad in [&[open][..], &[open, hello], &[hello, hello], &[hello, r#"{"t":"ping","n":1}"#], &[hello, r#"{"t":"from_a_later_app"}"#], &[hello, "{"], &[""], &[vnc], &[hello, vnc]] {
            assert!(!may_come_early(&said(bad), 1 << 10), "{bad:?}");
        }
        // Raw bytes, no frame at all; and one past the bound.
        assert!(!may_come_early(&[b"nonsense".to_vec()], 1 << 10));
        assert!(!may_come_early(&said(&[hello]), 8));
    }

    /// The feed refuses a device whose access is gone at its hello, with more
    /// said behind it: the screen hears why, not that the hub is busy.
    #[tokio::test]
    async fn a_line_let_go_at_the_hello_is_no_hub_that_takes_no_screens() {
        let rest = || vec![vec![2; 64], vec![3; 64]].into_iter();
        // Room for one message at a time, so the second waits for the first to be read.
        let (mut line, to_feed, mut from_feed) = DirectLine::new(8);
        let feed = async {
            assert_eq!(line.recv().await.unwrap(), vec![1; 64]);
            line.close(4001, "that token is no paired device's").await;
            drop(line);
        };
        let (told, ()) = tokio::join!(soon(tell_first(&to_feed, vec![1; 64], rest())), feed);
        assert_eq!(told, Ok(()));
        assert_eq!(soon(from_feed.recv()).await, Some(DirectMessage::Close(4001, "that token is no paired device's".into())));
        // One that takes nothing at all says nothing either.
        let (line, to_feed, _from_feed) = DirectLine::new(8);
        drop(line);
        assert_eq!(soon(tell_first(&to_feed, vec![1; 64], rest())).await, Err(LineEnded));
    }

    async fn soon<T>(what: impl std::future::Future<Output = T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), what).await.expect("in time")
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn messages_go_both_ways_whole_and_a_welcome_gives_the_slot_back_and_raises_the_bound() {
        let slots = Arc::new(Semaphore::new(1));
        let limits = Limits { before: 1 << 10, after: 1 << 20 };
        let (mut screen, mut line, counts, bridge) = bridged(limits, &slots).await;
        assert_eq!((slots.available_permits(), counts.welcomed.load(Ordering::Relaxed)), (0, 0), "still proving itself");
        // Said before the welcome: it changes nothing.
        line.send(b"\x01\x00{\"t\":\"pair_waiting\"}".to_vec()).await.unwrap();
        assert!(soon(screen.recv()).await.unwrap().is_some());
        assert_eq!(slots.available_permits(), 0);
        line.send(welcome()).await.unwrap();
        assert_eq!(soon(screen.recv()).await.unwrap().unwrap(), welcome());
        assert_eq!((slots.available_permits(), counts.welcomed.load(Ordering::Relaxed)), (1, 1), "known as it hears so");
        // Larger than the bound before, and than all a line holds waiting.
        let large: Vec<u8> = (0..700_000u32).map(|n| n as u8).collect();
        screen.send(&large).await.unwrap();
        assert!(soon(line.recv()).await.unwrap() == large, "whole, as it was sent");
        line.send(large.clone()).await.unwrap();
        assert!(soon(screen.recv()).await.unwrap().unwrap() == large, "and back");
        // The screen closes: the feed's line ends with it.
        screen.close("done").await.unwrap();
        assert_eq!(soon(line.recv()).await, None);
        soon(bridge).await.unwrap();
        assert_eq!((counts.welcomed.load(Ordering::Relaxed), counts.lines.load(Ordering::Relaxed)), (0, 0));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_message_over_the_bound_before_a_welcome_never_reaches_the_feed_and_ends_the_line() {
        let slots = Arc::new(Semaphore::new(1));
        let (mut screen, mut line, counts, bridge) = bridged(Limits { before: 1 << 10, after: 1 << 20 }, &slots).await;
        // The stream may be cut while it is still sending.
        let _ = screen.send(&[7u8; 2 << 10]).await;
        assert_eq!(soon(line.recv()).await, None);
        soon(bridge).await.unwrap();
        assert_eq!((slots.available_permits(), counts.welcomed.load(Ordering::Relaxed)), (1, 0));
    }

    /// A screen that takes nothing holds the feed up at what a line holds and
    /// what the stream has in flight, however much the feed has for it; what
    /// was sent still arrives, in order, once it reads.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_screen_that_reads_nothing_holds_the_feed_up_and_misses_nothing_once_it_does() {
        const FRAMES: u32 = 4_000;
        const FRAME: usize = 16 << 10;
        let slots = Arc::new(Semaphore::new(1));
        let (mut screen, mut line, _, _bridge) = bridged(Limits::default(), &slots).await;
        line.send(welcome()).await.unwrap();
        let sent = Arc::new(AtomicU64::new(0));
        let count = sent.clone();
        let feed = tokio::spawn(async move {
            for n in 0..FRAMES {
                let mut frame = vec![0u8; FRAME];
                frame[..4].copy_from_slice(&n.to_le_bytes());
                line.send(frame).await.unwrap();
                count.fetch_add(1, Ordering::Relaxed);
            }
            line.close(1001, "the hub is stopping").await;
        });
        // Held up: nothing more goes in for a while.
        let held = soon(async {
            let mut before = 0;
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let now = sent.load(Ordering::Relaxed);
                if now == before && now > 0 {
                    return now;
                }
                before = now;
            }
        })
        .await;
        assert!(held < u64::from(FRAMES), "the feed waits for the screen: {held} frames went in");
        assert!(soon(screen.recv()).await.unwrap().is_some(), "the welcome");
        for n in 0..FRAMES {
            let frame = soon(screen.recv()).await.unwrap().unwrap();
            assert_eq!((frame.len(), &frame[..4]), (FRAME, n.to_le_bytes().as_slice()));
        }
        assert_eq!(soon(screen.recv()).await.unwrap(), None, "closed on purpose, after all of it");
        feed.await.unwrap();
    }

    /// The feed lets a line go while the screen still talks: the screen is
    /// told, never cut off for having sent something just then.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_screen_that_talks_as_the_feed_lets_go_still_hears_the_close() {
        // Known or not: a device whose token opens nothing is told so too.
        for known in [true, false].repeat(10) {
            let slots = Arc::new(Semaphore::new(1));
            let (screen, mut line, _, bridge) = bridged(Limits::default(), &slots).await;
            if known {
                line.send(welcome()).await.unwrap();
            }
            let (mut to_hub, mut from_hub) = screen.split();
            // Far more than the line holds waiting, so some is unread as it
            // ends; and less than is dropped of what a screen says then.
            let talking = tokio::spawn(async move {
                for _ in 0..1_000 {
                    if to_hub.send(b"still here").await.is_err() {
                        break;
                    }
                }
                to_hub
            });
            assert!(soon(line.recv()).await.is_some());
            line.send(b"bye".to_vec()).await.unwrap();
            line.close(4001, "signed out").await;
            drop(line);
            if known {
                assert_eq!(soon(from_hub.recv()).await.unwrap().unwrap(), welcome());
            }
            assert_eq!(soon(from_hub.recv()).await.unwrap().unwrap(), b"bye");
            assert_eq!(soon(from_hub.recv()).await.unwrap(), None, "closed on purpose, not cut short");
            drop((soon(talking).await.unwrap(), from_hub));
            soon(bridge).await.unwrap();
        }
    }

    /// A screen that was refused and never leaves is let go of all the same,
    /// and holds neither a slot nor a line while it is waited for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_refused_screen_that_never_leaves_is_let_go_and_holds_no_slot_meanwhile() {
        let slots = Arc::new(Semaphore::new(1));
        let (mut screen, mut line, counts, bridge) = bridged(Limits::default(), &slots).await;
        line.close(4001, "the device is not paired").await;
        drop(line);
        assert_eq!(soon(screen.recv()).await.unwrap(), None);
        assert_eq!(slots.available_permits(), 1, "given back before the screen hears the close");
        soon(async { while counts.lines.load(Ordering::Relaxed) > 0 { tokio::task::yield_now().await } }).await;
        // The screen's end of the socket is still open here.
        tokio::time::timeout(REFUSED_LEAVES * 4, bridge).await.expect("not held by the screen").unwrap();
        drop(screen);
    }

    /// Refused screens that never leave are waited for only while there is a
    /// place for it: one more is told, finds its slot free, and is let go of
    /// at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn refused_screens_that_never_leave_are_waited_for_a_few_at_a_time() {
        const PLACES: usize = 2;
        let slots = Arc::new(Semaphore::new(PLACES + 1));
        let leaving = Arc::new(Semaphore::new(PLACES));
        let mut lines = Vec::new();
        for _ in 0..=PLACES {
            lines.push(bridged_as(Bridging { leaving: leaving.clone(), ..bridging(deadline_after(Duration::from_secs(20)), &slots) }).await);
        }
        assert_eq!(slots.available_permits(), 0);
        let mut waited = Vec::new();
        for (at, (mut screen, mut line, _, bridge)) in lines.into_iter().enumerate() {
            line.close(4001, "the device is not paired").await;
            drop(line);
            assert_eq!(soon(screen.recv()).await.unwrap(), None, "told, waited for or not");
            assert_eq!(slots.available_permits(), at + 1, "its slot was free before it heard");
            waited.push((screen, bridge));
        }
        let (_screen, last) = waited.pop().unwrap();
        tokio::time::timeout(REFUSED_LEAVES / 2, last).await.expect("no place to be waited for in").unwrap();
        assert_eq!(leaving.available_permits(), 0, "the others hold every place");
        assert!(waited.iter().all(|(_, bridge)| !bridge.is_finished()));
        // Their screens never leave: the places come back all the same.
        for (_screen, bridge) in waited {
            tokio::time::timeout(REFUSED_LEAVES * 4, bridge).await.expect("not held by the screen").unwrap();
        }
        assert_eq!(leaving.available_permits(), PLACES);
    }

    /// Nobody is waited for who was told nothing, as one whose place was
    /// given to another, nor through the relay, which forgets a closed stream.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_line_ended_without_a_word_or_through_the_relay_is_not_waited_for() {
        for (direct, told) in [(true, false), (false, true)] {
            let slots = Arc::new(Semaphore::new(1));
            let bridging = Bridging { socket: direct, ..bridging(deadline_after(Duration::from_secs(20)), &slots) };
            let (mut screen, mut line, _, bridge) = bridged_as(bridging).await;
            // Welcomed, so it would be waited for the longest.
            line.send(welcome()).await.unwrap();
            assert!(soon(screen.recv()).await.unwrap().is_some());
            if told {
                line.close(4001, "signed out").await;
            }
            drop(line);
            assert_eq!(soon(screen.recv()).await.unwrap(), None);
            tokio::time::timeout(LAST_WORDS / 3, bridge).await.expect("let go of at once").unwrap();
        }
    }

    /// What a screen says once its line is over is read only up to a bound,
    /// however it is cut up, and never for as long as it is waited for.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_screen_that_floods_as_it_leaves_is_read_only_so_far() {
        const MOST: usize = 64 << 10;
        for len in [0, 10, MOST, MOST + 1] {
            let (screen, hub) = streams().await;
            let (mut to_hub, _from_hub) = screen.split();
            let (_to_screen, mut from_screen) = hub.split();
            let flood = tokio::spawn(async move { while to_hub.send(&vec![7u8; len]).await.is_ok() {} });
            let mut left = DROPPED_MOST;
            let over = tokio::time::timeout(LAST_WORDS / 2, drop_rest(&mut from_screen, MOST, &mut left)).await.expect("it stops reading");
            assert_eq!((over, left), (false, 0), "{len}: the stream was not over, only read enough of");
            flood.abort();
        }
    }

    /// So is one that floods and reads nothing, while what the feed said last
    /// still waits to leave for it: soon nothing more goes in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_screen_that_floods_while_its_close_waits_is_read_only_so_far() {
        const FRAME: usize = 64 << 10;
        let slots = Arc::new(Semaphore::new(1));
        let (screen, mut line, _, bridge) = bridged(Limits::default(), &slots).await;
        line.send(welcome()).await.unwrap();
        // The screen reads nothing, until no more leaves for it.
        while let Ok(sent) = tokio::time::timeout(Duration::from_millis(500), line.send(vec![1u8; FRAME])).await {
            sent.unwrap();
        }
        line.close(4001, "signed out").await;
        drop(line);
        let (mut to_hub, _from_hub) = screen.split();
        // Beside what is read, the socket's own buffers take some.
        let mut sent = 0usize;
        while let Ok(Ok(())) = tokio::time::timeout(Duration::from_secs(2), to_hub.send(&vec![7u8; FRAME])).await {
            sent += FRAME;
            assert!(sent < 128 << 20, "still read after {sent} bytes");
        }
        assert!(!bridge.is_finished(), "its close still waits to leave");
        bridge.abort();
    }

    /// The hub's end of a socket, counted in `open` until it is dropped.
    struct Counted {
        io: tokio::io::DuplexStream,
        open: Arc<AtomicU64>,
    }

    impl Counted {
        /// A socket that holds 1 KiB each way, and the peer's end of it.
        fn new(open: &Arc<AtomicU64>) -> (Counted, tokio::io::DuplexStream) {
            let (io, wire) = tokio::io::duplex(1024);
            open.fetch_add(1, Ordering::SeqCst);
            (Counted { io, open: open.clone() }, wire)
        }
    }

    impl Drop for Counted {
        fn drop(&mut self) {
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
    }

    impl tokio::io::AsyncRead for Counted {
        fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut tokio::io::ReadBuf<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_read(cx, buf)
        }
    }

    impl tokio::io::AsyncWrite for Counted {
        fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<std::io::Result<usize>> {
            Pin::new(&mut self.io).poll_write(cx, buf)
        }
        fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_flush(cx)
        }
        fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
            Pin::new(&mut self.io).poll_shutdown(cx)
        }
    }

    /// A peer's upgrade to [`crate::e2e::PATH`].
    const UPGRADE: &[u8] = b"GET /e2e HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
    /// A frame that is neither a hello nor sealed, masked with zeros.
    const NO_HELLO: &[u8] = &[0x82, 0x80 | 2, 0, 0, 0, 0, b'n', b'o'];

    /// Pings whose pongs fill a [`Counted`] socket many times over, and are
    /// never read: whatever the hub sends from here on is stuck.
    async fn jam(wire: &mut tokio::io::DuplexStream) {
        let mut ping = vec![0x89, 0x80 | 125, 0, 0, 0, 0];
        ping.resize(6 + 125, b'p');
        wire.write_all(&ping.repeat(64)).await.unwrap();
    }

    /// A real screen's stream on a [`Counted`] socket, through a wire the
    /// test takes over, jammed: the bridge, the feed's end of the line if the
    /// screen said `first`, the wire, and what keeps the screen's own end.
    async fn jammed_screen(identity: &Arc<HubIdentity>, open: &Arc<AtomicU64>, bridging: Bridging, first: bool, known: bool) -> (JoinHandle<()>, Option<DirectLine>, tokio::io::DuplexStream, SecureStream) {
        let (hub, mut wire) = Counted::new(open);
        let (listener, url) = listener().await;
        let (take_over, taken_over) = oneshot::channel::<()>();
        let carried = tokio::spawn(async move {
            let (mut tcp, _) = listener.accept().await.unwrap();
            tokio::select! {
                _ = tokio::io::copy_bidirectional(&mut tcp, &mut wire) => panic!("the wire ended"),
                _ = taken_over => {}
            }
            wire
        });
        let (give, given) = oneshot::channel();
        let key = identity.clone();
        let handled = tokio::spawn(async move {
            handshake_then_bridge(accept_direct(hub, &key, DirectOptions::default()), move |line, _| drop(give.send(line)), bridging).await;
        });
        let mut screen = connect_device_url(&url, &identity.hub_key(), DeviceOptions::default()).await.unwrap();
        let mut line = None;
        if first {
            screen.send(br#"{"t":"hello"}"#).await.unwrap();
            let mut given = given.await.unwrap();
            assert!(given.recv().await.is_some());
            if known {
                given.send(welcome()).await.unwrap();
                assert_eq!(soon(screen.recv()).await.unwrap().unwrap(), welcome());
            }
            line = Some(given);
        }
        take_over.send(()).unwrap();
        let mut wire = carried.await.unwrap();
        jam(&mut wire).await;
        (handled, line, wire, screen)
    }

    /// Strangers that are refused and read nothing hold no more sockets than
    /// there are slots and places to leave in, however many come and however
    /// their stream ends.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn refused_strangers_that_read_nothing_hold_a_bounded_number_of_sockets() {
        const SLOTS: usize = 2;
        const PLACES: usize = 2;
        /// What fills a stream's queue behind the frame its writer is stuck on.
        const QUEUED: usize = 1 + 32;
        #[derive(Clone, Copy, Debug)]
        enum Ends {
            /// Refused by the feed.
            Refused,
            /// By a frame that is none of the stream's.
            Tampered,
            /// Having said nothing in time.
            Silent,
        }
        let identity = Arc::new(HubIdentity::generate());
        let open = Arc::new(AtomicU64::new(0));
        let slots = Arc::new(Semaphore::new(SLOTS));
        let leaving = Arc::new(Semaphore::new(PLACES));
        let within = |ms: u64| Bridging { leaving: leaving.clone(), ..bridging(deadline_after(Duration::from_millis(ms)), &slots) };
        let sockets = || open.load(Ordering::SeqCst) as usize;
        // With no place to leave in, each goes at once, and none is done with
        // before its socket is.
        let taken = leaving.clone().acquire_many_owned(PLACES as u32).await.unwrap();
        for ends in [Ends::Refused, Ends::Tampered, Ends::Silent] {
            let silent = matches!(ends, Ends::Silent);
            let bridging = within(if silent { 3_000 } else { 20_000 });
            let deadline = bridging.deadline;
            let (handled, line, mut wire, _screen) = jammed_screen(&identity, &open, bridging, !silent, false).await;
            match ends {
                // With no room left for the close either.
                Ends::Refused => {
                    let mut line = line.unwrap();
                    for _ in 0..QUEUED {
                        soon(line.send(vec![1u8; 8])).await.unwrap();
                    }
                    line.close(4001, "the device is not paired").await;
                }
                Ends::Tampered => wire.write_all(NO_HELLO).await.unwrap(),
                Ends::Silent => tokio::time::sleep_until(deadline).await,
            }
            tokio::time::timeout(REFUSED_LEAVES, handled).await.unwrap_or_else(|_| panic!("{ends:?}: nothing to wait for")).unwrap();
            assert_eq!((sockets(), slots.available_permits()), (0, SLOTS), "{ends:?}");
        }
        drop(taken);
        // Now a place each, held as long as the socket.
        let mut leave = Vec::new();
        for _ in 0..PLACES {
            let (handled, line, wire, screen) = jammed_screen(&identity, &open, within(20_000), true, false).await;
            line.unwrap().close(4001, "the device is not paired").await;
            leave.push((handled, wire, screen));
        }
        // And ones whose hello is refused: they keep their slot as long, so no
        // more come in on it.
        let mut refused = Vec::new();
        for _ in 0..SLOTS {
            let slot = soon(slots.clone().acquire_owned()).await.unwrap();
            let bridging = Bridging { deadline: deadline_after(Duration::from_secs(20)), limits: Limits::default(), slot: Some(Box::new(slot)), over: Box::pin(std::future::pending()), counts: Arc::new(Counts::default()), leaving: leaving.clone(), socket: true };
            let (hub, mut wire) = Counted::new(&open);
            let key = identity.clone();
            let handled = tokio::spawn(async move { handshake_then_bridge(accept_direct(hub, &key, DirectOptions::default()), |line, _| drop(line), bridging).await });
            wire.write_all(UPGRADE).await.unwrap();
            // Answered first: anything sent along with the request spoils it.
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(soon(wire.read_u8()).await.unwrap());
            }
            assert!(head.starts_with(b"HTTP/1.1 101"), "{}", String::from_utf8_lossy(&head));
            jam(&mut wire).await;
            wire.write_all(NO_HELLO).await.unwrap();
            refused.push((handled, wire));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(slots.available_permits(), 0, "no slot is free while their sockets are open");
        assert!((SLOTS..=SLOTS + PLACES).contains(&sockets()), "{} sockets open", sockets());
        // All of them go, though none ever reads or leaves.
        for (handled, _wire, _screen) in leave {
            soon(handled).await.unwrap();
        }
        assert_eq!(leaving.available_permits(), PLACES);
        assert!(sockets() <= SLOTS, "a place given back before its socket was gone");
        for (handled, _wire) in refused {
            soon(handled).await.unwrap();
        }
        assert_eq!((sockets(), slots.available_permits()), (0, SLOTS));
    }

    /// What a form with a large picture is sent: more than waits anywhere on
    /// the way to a screen that reads nothing.
    fn picture() -> Vec<u8> {
        vec![7u8; 700 << 10]
    }

    /// The feed lets go of a stranger it had let in (a secret form that then
    /// says something wrong) while a picture is still on its way to it, and it
    /// reads nothing: with no slot or form line to count it by, it has a place
    /// to leave in, briefly, or its socket goes at once. Through the relay the
    /// stream is held no longer either.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stranger_let_go_of_with_a_picture_still_on_its_way_is_counted_or_gone() {
        const PLACES: usize = 2;
        let identity = Arc::new(HubIdentity::generate());
        for socket in [true, false] {
            let open = Arc::new(AtomicU64::new(0));
            let slots = Arc::new(Semaphore::new(1));
            let leaving = Arc::new(Semaphore::new(PLACES));
            // One with a picture stuck on its way, its slot given back.
            let stuck = || async {
                let (slot, held) = Proving::holding(slots.clone().try_acquire_owned().expect("the one before gave its slot back"));
                let bridging = Bridging { deadline: deadline_after(Duration::from_secs(20)), limits: Limits::default(), slot: Some(Box::new(slot)), over: Box::pin(std::future::pending()), counts: Arc::new(Counts::default()), leaving: leaving.clone(), socket };
                let (handled, line, wire, screen) = jammed_screen(&identity, &open, bridging, true, false).await;
                assert!(pill_sync::Held::let_in(Box::new(held)));
                let mut line = line.unwrap();
                soon(line.send(picture())).await.unwrap();
                tokio::time::sleep(Duration::from_millis(200)).await;
                assert!(!handled.is_finished(), "the feed's to count, as long as it has its line");
                (handled, line, wire, screen)
            };
            // No place to leave in: nothing waits for it.
            let taken = leaving.clone().acquire_many_owned(PLACES as u32).await.unwrap();
            let (handled, mut line, _wire, _screen) = stuck().await;
            line.close(1002, "a form sends its secret next, once").await;
            drop(line);
            tokio::time::timeout(REFUSED_LEAVES / 2, handled).await.expect("gone at once").unwrap();
            assert_eq!(open.load(Ordering::SeqCst), 0, "its socket too");
            drop(taken);
            // A place each, held as long as the socket, and not for long.
            let mut leave = Vec::new();
            for _ in 0..PLACES {
                leave.push(stuck().await);
            }
            assert_eq!(leaving.available_permits(), PLACES, "none is leaving yet");
            let mut gone = Vec::new();
            for (handled, mut line, wire, screen) in leave {
                line.close(1002, "a form sends its secret next, once").await;
                drop(line);
                gone.push((handled, wire, screen));
            }
            soon(async { while leaving.available_permits() > 0 { tokio::task::yield_now().await } }).await;
            for (handled, _wire, _screen) in gone {
                tokio::time::timeout(REFUSED_LEAVES * 4, handled).await.expect("long before its last words are given up on").unwrap();
            }
            assert_eq!((open.load(Ordering::SeqCst), leaving.available_permits(), slots.available_permits()), (0, PLACES, 1));
        }
    }

    /// One that does read has all of it, and hears why its line ended.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_stranger_that_reads_has_its_picture_and_its_close_though_the_feed_let_go() {
        let slots = Arc::new(Semaphore::new(1));
        let (mut screen, mut line, _, bridge) = bridged(Limits::default(), &slots).await;
        line.send(picture()).await.unwrap();
        line.close(1002, "a form sends its secret next, once").await;
        drop(line);
        assert!(soon(screen.recv()).await.unwrap().unwrap() == picture(), "whole");
        assert_eq!(soon(screen.recv()).await.unwrap(), None, "closed on purpose");
        drop(screen);
        soon(bridge).await.unwrap();
    }

    /// One its ticket let in is no such stranger, though the feed never
    /// welcomed it: a screen's VNC that ends with a picture still on its way
    /// needs no place to leave in, and the person has all of it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_person_let_in_by_a_ticket_has_the_picture_still_on_its_way_with_no_place_to_leave_in() {
        let hello = serde_json::json!({ "t": "session_vnc", "session_id": "ise_01JD0000000000000000000001", "ticket": "0123456789abcdef".repeat(4) }).to_string();
        let identity = HubIdentity::generate();
        for socket in [true, false] {
            let slots = Arc::new(Semaphore::new(1));
            let bridging = Bridging { leaving: Arc::new(Semaphore::new(0)), socket, ..bridging(deadline_after(Duration::from_secs(20)), &slots) };
            let (listener, url) = listener().await;
            let (hub, mut wire) = Counted::new(&Arc::new(AtomicU64::new(0)));
            let (stop, stopped) = oneshot::channel::<()>();
            let (go_on, goes_on) = oneshot::channel::<()>();
            // Nothing is carried from `stop` until `go_on`.
            let carried = tokio::spawn(async move {
                let (mut tcp, _) = listener.accept().await.unwrap();
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut tcp, &mut wire) => panic!("the wire ended"),
                    _ = stopped => {}
                }
                goes_on.await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut tcp, &mut wire).await;
            });
            let (give, given) = oneshot::channel();
            let key = identity.hub_key();
            let handshake = accept_direct(hub, &identity, DirectOptions::default());
            let person = async {
                let mut screen = connect_device_url(&url, &key, DeviceOptions::default()).await.unwrap();
                screen.send(hello.as_bytes()).await.unwrap();
                let (mut line, asked): (DirectLine, Asked) = given.await.unwrap();
                let Asked::ScreenVnc(asked) = asked else { panic!("the feed was given it") };
                asked.let_in.send(()).unwrap();
                line.send(b"RFB 003.008\n".to_vec()).await.unwrap();
                assert_eq!(soon(screen.recv()).await.unwrap().unwrap(), b"RFB 003.008\n");
                stop.send(()).unwrap();
                line.send(picture()).await.unwrap();
                line.close(4410, "the screen was stopped").await;
                drop(line);
                tokio::time::sleep(Duration::from_millis(200)).await;
                go_on.send(()).unwrap();
                assert!(soon(screen.recv()).await.unwrap().unwrap() == picture(), "whole, with a socket of its own: {socket}");
                assert_eq!(soon(screen.recv()).await.unwrap(), None, "closed on purpose");
            };
            soon(async { tokio::join!(handshake_then_bridge(handshake, move |line, asked| drop(give.send((line, asked))), bridging), person) }).await;
            carried.abort();
            assert_eq!(slots.available_permits(), 1);
        }
    }

    /// A pairing screen or a secret form through the relay is never welcomed,
    /// and may wait minutes for a person: let in, it holds no slot, and its
    /// stream goes on. One whose bridge has ended is not let in.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn one_let_in_through_the_relay_gives_its_slot_back_at_once_welcomed_or_not() {
        let slots = Arc::new(Semaphore::new(1));
        let through_the_relay = || {
            let (slot, held) = Proving::holding(slots.clone().try_acquire_owned().expect("a slot"));
            let bridging = Bridging { deadline: deadline_after(Duration::from_secs(20)), limits: Limits::default(), slot: Some(Box::new(slot)), over: Box::pin(std::future::pending()), counts: Arc::new(Counts::default()), leaving: Arc::new(Semaphore::new(LEAVING_LIMIT)), socket: false };
            (bridging, Box::new(held))
        };
        let (waiting, held) = through_the_relay();
        let (mut screen, mut line, counts, bridge) = bridged_as(waiting).await;
        assert_eq!(slots.available_permits(), 0, "still proving itself");
        assert!(pill_sync::Held::let_in(held));
        assert_eq!((slots.available_permits(), counts.welcomed.load(Ordering::Relaxed)), (1, 0), "free, and not welcomed");
        let next = slots.clone().try_acquire_owned().unwrap();
        line.send(b"waiting".to_vec()).await.unwrap();
        assert_eq!(soon(screen.recv()).await.unwrap().unwrap(), b"waiting");
        screen.send(b"a secret").await.unwrap();
        assert_eq!(soon(line.recv()).await.unwrap(), b"a secret");
        line.close(1000, "done").await;
        drop(line);
        assert!(!matches!(soon(screen.recv()).await, Ok(Some(_))));
        soon(bridge).await.unwrap();
        assert_eq!(slots.available_permits(), 0, "its end gives back nobody else's");
        drop(next);

        let (gone, held) = through_the_relay();
        let (screen, _line, _, bridge) = bridged_as(gone).await;
        drop(screen);
        soon(bridge).await.unwrap();
        assert_eq!(slots.available_permits(), 1);
        assert!(!pill_sync::Held::let_in(held), "its stream has ended");
    }

    /// A screen the feed knew that takes nothing is not waited for past the
    /// time its close has: its socket goes then, so it can come back at once.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_known_screen_that_takes_nothing_loses_its_socket_with_its_close() {
        let identity = Arc::new(HubIdentity::generate());
        let open = Arc::new(AtomicU64::new(0));
        let slots = Arc::new(Semaphore::new(1));
        let (handled, line, _wire, _screen) = jammed_screen(&identity, &open, bridging(deadline_after(Duration::from_secs(20)), &slots), true, true).await;
        line.unwrap().close(4001, "signed out").await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(open.load(Ordering::SeqCst), 1, "it has a while to take it");
        tokio::time::timeout(LAST_WORDS / 3, handled).await.expect("waited for with nothing left to send it").unwrap();
        soon(async { while open.load(Ordering::SeqCst) > 0 { tokio::task::yield_now().await } }).await;
    }
}
