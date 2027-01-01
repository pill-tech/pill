//! What a hub supplies to the gateway, and what the gateway tells it.
//!
//! The gateway keeps nothing of its own that must outlive it. Which thread a
//! token belongs to, the accounts, which account a thread is bound to, the
//! credentials: all of it comes through the traits here, so the gateway can
//! be stopped and started again and every thread is still on its account.
//!
//! Six traits:
//!
//! - [`Threads`]: which thread, role and project a token belongs to.
//! - [`Accounts`]: the accounts as they are now, which one a thread is bound
//!   to, and what the gateway learned about an account from its answers.
//! - [`Credentials`]: an account's current credential, and a new one in its
//!   place.
//! - [`Secrets`]: a secret by its name.
//! - [`Reports`]: a model's state as it changes, and an answer arriving.
//! - [`Usage`]: what each request used, in batches.
//!
//! The first three are asked while a request waits, so they are async and
//! must answer from memory. The last two are told from a thread of their
//! own, off every request's path, and may take their time.

use std::borrow::Cow;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use pill_proto::{AccountState, CompartmentId, Millis, ModelLock, ProjectId, RoleId, ThreadId, TurnId};
use serde::{Deserialize, Serialize};

use crate::error::Origin;

/// A future a trait hands back.
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// ------------------------------------------------------------------ secrets

/// A secret value. It cannot be printed, logged or written into a row: it
/// has no `Display` and no `Serialize`, and its `Debug` shows nothing.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Arc<str>);

impl Secret {
    pub fn new(value: impl AsRef<str>) -> Self {
        Self(Arc::from(value.as_ref()))
    }

    /// The value itself. Only for putting it on a request to its account.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

/// Secrets by name. The hub's store, encrypted at rest, is behind this.
pub trait Secrets: Send + Sync + 'static {
    fn get(&self, name: &str) -> Option<Secret>;
}

// ------------------------------------------------------------------ threads

/// Who is asking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seat {
    pub thread: ThreadId,
    pub role: Option<RoleId>,
    pub project: Option<ProjectId>,
    /// The harness the thread runs in, where the hub knows it. A Claude or
    /// Codex subscription serves only its own harness's requests: its
    /// provider takes its token only on requests shaped as its own client
    /// shapes them.
    pub harness: Option<String>,
    /// Its root thread: a helper's or a handoff's first parent.
    pub root: Option<ThreadId>,
    /// The compartment its work is kept under.
    pub compartment: Option<CompartmentId>,
    /// The accounts whose reach covers it, by name. None: no limit, as
    /// for a gateway run without a hub. Some: it is served by these alone,
    /// and moved and failed over among them only.
    pub eligible: Option<Vec<String>>,
    /// The accounts it is put on first, in order, where several serve its
    /// model ([`crate::pick::Ask::prefer`]). Empty: none first.
    pub prefer: Vec<String>,
    /// The turn the record has open for it, where the hub says: each
    /// request's record names it ([`RequestRecord::turn`]), so its usage is
    /// kept with the turn and with why that turn woke. None between turns,
    /// for a system job's seat, or from a hub that says nothing of it.
    pub turn: Option<TurnId>,
}

/// What a token belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Whose {
    /// A thread that may ask.
    Thread(Seat),
    /// A thread that has ended. Its token no longer works.
    Ended(ThreadId),
    /// A thread the hub knows, with no turn open and no work of its own
    /// going: its token is refused until its next turn. Never remembered
    /// as a refusal, since that turn may open a moment from now.
    Closed(ThreadId),
    /// A thread whose turn has just ended cleanly, for a short while after
    /// (the hub's post-turn grace): a harness's request beside its turn
    /// (Codex compacting its context in the background, `Route::Side`) is
    /// still served; every other request is refused as [`Whose::Closed`].
    /// Never remembered: asked again each time, so it ends when the hub
    /// says it has.
    SideGrace(Seat),
    /// Nothing the hub knows.
    Unknown,
    /// The hub cannot be asked now, and the token is not one already known.
    /// The caller is told to try again, never that its token is wrong.
    Away,
}

/// The hub cannot be told now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Away;

pub trait Threads: Send + Sync + 'static {
    /// Which thread, role and project a token belongs to, as things are now:
    /// never waits for its thread's work to begin.
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose>;

    /// Asked once more for a request about to be refused as closed on `said`
    /// ([`Whose::Closed`], or [`Whose::SideGrace`] for a model request). A
    /// harness whose background work ended wakes by itself and asks the model
    /// some 10 ms later, often before the hub hears that it woke: a thread
    /// with such work going is waited for, up to [`WAKE_WAIT`]. Every other
    /// one is answered at once. Left out: `said` stands.
    fn woken<'a>(&'a self, token: &'a str, said: Whose) -> Fut<'a, Whose> {
        let _ = token;
        Box::pin(std::future::ready(said))
    }
}

/// The longest a request waits for its thread's wake to be heard of
/// ([`Threads::woken`]).
pub const WAKE_WAIT: std::time::Duration = std::time::Duration::from_millis(1_500);

// ----------------------------------------------------------------- accounts

/// The accounts as the picker sees them, and what an answer showed about
/// one: the record's own types, shared with the hub.
pub use pill_proto::{AccountView, KeyIn, Learned, ModelState};

/// Takes what an answer showed about an account into the gateway's copy
/// of it, so the next request sees it before the hub's next copy comes.
pub fn learn(account: &mut AccountView, what: &Learned, at: Millis) {
    match what {
        Learned::Locked { model, until, .. } => {
            account
                .locks
                .retain(|lock| &lock.model != model && lock.until > at);
            account.locks.push(ModelLock {
                model: model.clone(),
                until: *until,
            });
        }
        Learned::Limited { until, cause } => {
            account.state = AccountState::Limited;
            account.until = *until;
            account.cause = Some(cause.clone());
        }
        Learned::SignIn { cause } => {
            account.state = AccountState::SignIn;
            account.until = None;
            account.cause = Some(cause.clone());
        }
    }
}

/// Why a thread was put on an account.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Why {
    /// It was already there.
    Bound,
    /// New thread: the account's usage was not known, and it had no thread.
    Explore,
    /// New thread: its unused share was the closest to being lost.
    Share,
    /// New thread: its usage is still not known, and nothing better was left.
    Learning,
    /// New thread: billed by use, and nothing else was left.
    ByUse,
    /// New thread: the account holds a saved reset that more use unlocks.
    Unlock,
    /// Moved: the account it was on is locked until then.
    Locked { until: Millis },
    /// Moved: the account it was on is limited with no end known.
    Limited,
    /// Moved: the account it was on needs signing in again.
    SignIn,
    /// Moved: the account it was on is switched off.
    Off,
    /// Moved: the account it was on is gone, or no longer serves the model.
    Gone,
    /// Moved: the address of the account it was on is not answering.
    Unreachable,
    /// Moved: the thread's requests now come in a format the account it was
    /// on does not speak, as when the thread runs in another harness.
    #[serde(alias = "program")]
    Format,
    /// Moved: it was on an API provider the workspace falls back to, and a
    /// sign-in that serves it has room again.
    Back,
}

/// A thread put on an account. With `from` set it is a move, and the hub
/// writes it into the thread.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub thread: ThreadId,
    pub account: String,
    #[serde(default)]
    pub from: Option<String>,
    pub why: Why,
    pub at: Millis,
}

pub trait Accounts: Send + Sync + 'static {
    /// The accounts as they are now. What [`Accounts::learned`] and
    /// [`Accounts::bind`] were told must show in the next copy.
    fn copy<'a>(&'a self) -> Fut<'a, Arc<[AccountView]>>;
    /// The account a thread is bound to.
    fn bound<'a>(&'a self, thread: &'a ThreadId) -> Fut<'a, Option<String>>;
    /// Put a thread on an account. Must be kept before it returns, in
    /// memory at least: the request goes out next. Refused when the hub
    /// cannot be told: no binding is made that the hub would not hear of.
    fn bind<'a>(&'a self, binding: Binding) -> Fut<'a, Result<(), Away>>;
    /// Take in what an answer showed about an account.
    fn learned<'a>(&'a self, account: &'a str, what: Learned, at: Millis) -> Fut<'a, ()>;
    /// Has `told` called with each new copy of the accounts as it is taken,
    /// one that is replaced before any request looks included: what is held
    /// for an account that went and came back in between goes with it.
    /// `told` must not wait, nor call back here. Where copies are not taken
    /// but looked at, as by default, nothing is told.
    fn on_copy(&self, _told: OnCopy) {}
}

/// See [`Accounts::on_copy`].
pub type OnCopy = Box<dyn Fn(&[AccountView]) + Send + Sync>;

// -------------------------------------------------------------- credentials

/// What is put on a request to an account. `version` orders them: a higher
/// one is newer, and the gateway never puts an older one in a newer one's
/// place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Credential {
    pub secret: Secret,
    pub version: u64,
    /// When it stops working, where that is known.
    pub expires_at: Option<Millis>,
    /// The provider's own account the credential acts for, where a
    /// subscription's requests must name it (Codex's `chatgpt-account-id`).
    /// Not a secret.
    pub account_id: Option<String>,
    /// The Cloud Code project a Google subscription's requests name
    /// (`cloudaicompanionProject`). Not a secret.
    pub project: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CredentialError {
    /// It cannot be renewed: the account needs signing in again.
    SignIn(String),
    /// It could not be had this time. Trying later may work.
    Later(String),
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CredentialError::SignIn(why) => write!(f, "sign-in needed: {why}"),
            CredentialError::Later(why) => write!(f, "not now: {why}"),
        }
    }
}

/// Where an account's credential comes from. A key account's is its key. A
/// signed-in account's comes from its provider's plugin, through this trait:
/// the plugin knows how to renew a sign-in, the gateway knows only that one
/// renewal runs at a time (see [`crate::credentials::Keeper`]).
pub trait Credentials: Send + Sync + 'static {
    /// The credential the account has now, to be sent to the address
    /// `account` names and to no other: where the account is reached at
    /// another by now, there is none to be had for this one.
    fn current<'a>(
        &'a self,
        account: &'a AccountView,
    ) -> Fut<'a, Result<Credential, CredentialError>>;
    /// A new one in place of `stale`, which was refused or is about to
    /// lapse. The gateway calls this for one account once at a time.
    fn refresh<'a>(
        &'a self,
        account: &'a AccountView,
        stale: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>>;
}

// ------------------------------------------------------------------ reports

/// An answer on its way: which thread, and how much so far.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arriving {
    pub thread: ThreadId,
    pub account: String,
    pub model: String,
    /// Bytes of the answer passed on so far.
    pub bytes: u64,
    /// Pieces passed on so far.
    pub pieces: u64,
    /// How long since the request was accepted.
    pub for_ms: u64,
}

/// Told from a thread of their own, never from a request's path.
pub trait Reports: Send + Sync + 'static {
    /// A model's state changed.
    fn model_state(&self, model: &str, state: &ModelState);
    /// An answer is arriving, and how much so far. Told about once a second
    /// for each answer under way.
    fn arriving(&self, _so_far: &Arriving) {}
    /// A worker stopped running its loop and was replaced.
    fn worker_replaced(&self, _worker: usize, _stuck_for_ms: u64) {}
    /// An account's provider answered "try later": what the hub last read
    /// of its limits may be out of date, and is read again soon.
    fn quota_stale(&self, _account: &str) {}
}

// -------------------------------------------------------------------- usage

/// The sizes a provider reported for one request. None where it said
/// nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sizes {
    pub input: Option<u64>,
    pub output: Option<u64>,
    pub cache_read: Option<u64>,
    /// Every cache write, of either lifetime.
    pub cache_write: Option<u64>,
    pub reasoning: Option<u64>,
    /// The part of `cache_write` kept the long time (Anthropic 1 h,
    /// OpenAI 12 h), where the provider says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_write_long: Option<u64>,
    /// The whole prompt, cached parts included, as the provider counted
    /// it: what picks a long-context price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<u64>,
    /// The provider served it in its fast mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fast: Option<bool>,
    /// The provider ran it in the United States only (Anthropic's
    /// `inference_geo`), which it bills higher.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geo_us: Option<bool>,
}

impl Sizes {
    /// Take every figure `later` has.
    pub fn take(&mut self, later: Sizes) {
        self.input = later.input.or(self.input);
        self.output = later.output.or(self.output);
        self.cache_read = later.cache_read.or(self.cache_read);
        self.cache_write = later.cache_write.or(self.cache_write);
        self.reasoning = later.reasoning.or(self.reasoning);
        self.cache_write_long = later.cache_write_long.or(self.cache_write_long);
        self.prompt = later.prompt.or(self.prompt);
        self.fast = later.fast.or(self.fast);
        self.geo_us = later.geo_us.or(self.geo_us);
    }

    pub fn is_empty(&self) -> bool {
        *self == Sizes::default()
    }
}

/// How a request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// The whole answer was passed on.
    Done,
    /// The gateway refused it before any account was asked.
    Refused,
    /// The caller left before the end.
    CallerLeft,
    /// The caller stopped reading.
    CallerStalled,
    /// The account's address could not be reached.
    Unreachable,
    /// No first byte came in time.
    Slow,
    /// The answer went silent in the middle.
    Silent,
    /// The provider's connection was cut.
    Cut,
    /// The request's whole time ran out.
    Deadline,
    /// The gateway was stopping.
    Stopped,
}

/// One request, as the gateway records it. There is no field here that can
/// hold the text of a request or of an answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequestRecord {
    /// Its id: `req_` and a ULID, as every id in the record is a prefix and
    /// a ULID. Made by the gateway when the request arrives, and never made
    /// twice, by this gateway or by one started after it. A record may reach
    /// the hub twice, when a hub or a gateway dies between taking it and
    /// saying so: the hub keeps the first and drops the second by this.
    #[serde(default)]
    pub id: String,
    /// When its connection was accepted.
    pub at: Millis,
    pub thread: Option<ThreadId>,
    pub role: Option<RoleId>,
    pub project: Option<ProjectId>,
    /// The compartment of the thread's project, so spend adds up per
    /// client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compartment: Option<CompartmentId>,
    pub account: Option<String>,
    /// The model, by the name the caller gave.
    pub model: Option<String>,
    pub format: Option<Cow<'static, str>>,
    pub streamed: bool,
    /// What the provider said it used.
    pub sizes: Sizes,
    /// Bytes of the request's body.
    pub bytes_in: u64,
    /// Bytes of the answer passed on.
    pub bytes_out: u64,
    /// From accept until work on it began.
    pub queued_ms: u64,
    /// Spent waiting for a locked account.
    pub waited_ms: u64,
    /// From accept until the provider's first byte.
    pub first_byte_ms: Option<u64>,
    /// From accept until the end.
    pub total_ms: u64,
    /// How many times it was sent to an account.
    pub attempts: u32,
    /// The status the caller was answered with.
    pub status: u16,
    /// Where that answer came from.
    pub origin: Origin,
    pub ended: Ended,
    /// The account the thread was moved from, if this request moved it.
    pub moved_from: Option<String>,
    /// The harness the thread runs in, where the hub said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// The provider of the account that answered, as the account names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// The turn of the thread it was made in, where known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<String>,
    /// The id the provider gave its answer (Anthropic `msg_…`, OpenAI
    /// `resp_…` or `chatcmpl-…`, Gemini `responseId`): the request's key
    /// in the usage store, the same one a harness's transcript holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_msg_id: Option<String>,
    /// `fast` where the provider served it in its fast mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// What pill-router said of the answer in its `x-pill-router-*`
    /// headers, where it said anything: hashes and closed names only, each
    /// checked for its shape as it was read
    /// ([`pill_proto::usage::router_said`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router: Option<pill_proto::usage::RouterSaid>,
    /// Run in the United States only, billed higher.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub geo_us: bool,
    /// A cost the provider put on the answer itself, for audit only: the
    /// dashboard values every request at list price.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reported_usd: Option<f64>,
}

/// Told from a thread of their own, in batches, never from a request's
/// path. Writing to disk belongs here.
pub trait Usage: Send + Sync + 'static {
    /// A record may be given twice. Each has an id: keep the first.
    fn write(&self, batch: &[RequestRecord]);
    /// Records that could not be queued and are lost. Told so that a count
    /// made from the records can say it is short.
    fn lost(&self, _count: u64) {}
}

/// Everything a hub supplies.
#[derive(Clone)]
pub struct Hub {
    pub threads: Arc<dyn Threads>,
    pub accounts: Arc<dyn Accounts>,
    pub credentials: Arc<dyn Credentials>,
    pub secrets: Arc<dyn Secrets>,
    pub reports: Arc<dyn Reports>,
    pub usage: Arc<dyn Usage>,
}
