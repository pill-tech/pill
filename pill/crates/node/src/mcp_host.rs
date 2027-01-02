//! The hub's MCP servers this node hosts (`architecture/centralized-skills-and-mcp`,
//! Slice 3; `pill_proto::wire::HUB_MCP_PROXY_FEATURE`).
//!
//! - **What it hosts is the hub's word, in memory alone.** The hub sends
//!   every server this node hosts, whole ([`McpHostCatalog`]), secrets
//!   included: held here and nowhere else (never a file, a temporary one, a
//!   command line or a log), each secret wiped from memory as it is
//!   replaced or dropped ([`Hosted`]). A server no longer in it, or changed,
//!   has every session of it ended at once. A cloud sandbox takes none.
//! - **One session per harness session, live only once it must be.** A
//!   thread's harness session with a server (a relay, an HTTP session, a
//!   VM's, or another place's through the hub) is one session here, keyed by
//!   its thread, its server and the session id its caller made ([`Key`]). It
//!   opens only with the harness's own `initialize`, as a virtual session:
//!   what it said kept, no process. Its handshake, a `ping` and MCP's own
//!   lists ([`pill_proto::MCP_ANY_TIME_LISTS`]) are answered from what the
//!   server said once ([`DISCOVERY_CACHE_TTL`], kept by the server and its
//!   print, never an error), read when first asked by one short-lived
//!   discovery session per server at a time, warm for
//!   [`DISCOVERY_PROBE_IDLE`]. Past its time, what was said is still
//!   answered at once (up to [`DISCOVERY_STALE_MOST`], its print unchanged)
//!   while it is asked again behind it: a server slow to start again (a
//!   busy machine) never fails every harness opening it at once
//!   (`itm_01MA665FNQAXBG8JG7EJT9RWNT`); a server that refuses its
//!   `initialize` when asked again has what it said forgotten, and its
//!   refusal is what the next opening hears. Its first other message makes it live: one
//!   process of a `stdio` server, its variables and secret variables set on
//!   it alone, or one Streamable HTTP session of an `http` server through
//!   `crate::mcp_http`, its headers and secret headers sent with every
//!   request; the harness's own `initialize` and
//!   `notifications/initialized` said to it first, once. A server saying one
//!   of its lists changed forgets what was kept of them. Any message for a
//!   session not held (never opened, idle past [`MCP_HOST_SESSION_IDLE_MS`],
//!   its server changed) is answered [`MCP_SESSION_GONE`], and its caller
//!   opens it again.
//! - **Room held before a process starts.** At most [`SESSIONS_MOST`] live
//!   sessions (discovery's included) and [`VIRTUAL_SESSIONS_MOST`] virtual
//!   ones, [`SESSIONS_PER_THREAD_MOST`] of one thread with one server; a
//!   live one's room is taken before its process starts, and at most
//!   [`MAX_CONCURRENT_SPAWNS`] start (and say hello) at once. A live session
//!   that never answers its `initialize` with a result (its time up, an
//!   error, its call cancelled or dropped) ends there and then, its process
//!   and its room with it. How long each server takes to say hello is kept
//!   ([`McpHost::init_health`]), and a slow one said in the log.
//! - **Bounded.** A call is waited for at most [`MCP_PROXY_CALL_TIMEOUT_MS`],
//!   an `initialize` handshake at most [`MCP_PROXY_INIT_TIMEOUT_MS`];
//!   a line of the server's longer than [`MCP_PROXY_REPLY_MOST`] ends the
//!   session, failing what waits on it. Of what a server says on stderr
//!   only its last [`STDERR_TAIL_MOST`] bytes are kept, said (scrubbed and
//!   cut short) only when its session ends before it answers ([`ENDED`]);
//!   no error said carries its address, command or secrets ([`redact`]).
//! - **Polled for triggers** ([`McpHost::poll_tool`]). An integration's
//!   `mcp_poll` trigger calls one read-only tool of its server every so
//!   often: on a harness's live session where there is one, else on one
//!   session of the triggers' own for the server, warm for
//!   [`POLL_SESSION_IDLE`]. A server may allow one session at a time on a
//!   machine (telegram-mcp locks its account's), so the triggers' own ends
//!   as any other session of the server starts, and none is started while
//!   one does: a poll waits, an agent never does. Nor does a poll ever end
//!   a harness's session for its room: with [`SESSIONS_MOST`] live it takes
//!   another idle poll's, or waits. A harness's session is not kept for
//!   being polled: it goes idle, and is ended, as its harness leaves it.
//!   What its server asks or says for a poll in it never reaches the
//!   harness's thread ([`Session::for_poll`]).
//! - **Tried on the hub's word.** [`McpHost::test`] opens a live session of
//!   its own (nothing kept used), says `initialize` and
//!   `notifications/initialized`, lists the tools (every page), and ends it.
//! - **An Integration's server runs as the integration does** (Bridge 1:
//!   [`McpHostSpec::integration`]). Its session's process is prepared by
//!   the integrations runner (`crate::integrations::Runner::prepare_mcp`):
//!   its installed program, its profile's folder and variables, its secrets
//!   read from this machine alone (never sent by the hub), and, for one held
//!   as a call from elsewhere (`proxied`), the OS's sandbox and its egress
//!   proxy, failing closed. What it prepared (its proxy, its run's folder,
//!   its secret files) is held for the session's whole life and let go as
//!   it ends. Every answer and message its server says, and every word said
//!   of a failure, is scrubbed of every value its profile keeps, its pairing
//!   link and its output redaction before it leaves this machine, besides
//!   [`redact`]; what it says on stderr is kept as any server's is, scrubbed
//!   the same way before a word of it is said.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use pill_proto::integrations_exec::{check_polled_tool, IntegrationRunSpec, McpPollRun, REDACTED};
use pill_proto::{
    McpHostCatalog, McpHostSpec, McpServerId, McpServerStatus, McpTestResult, McpTransport, ThreadId, MCP_ANY_TIME_LISTS, MCP_HOST_SESSION_IDLE_MS, MCP_HUB_PING_ID, MCP_PROXY_CALL_TIMEOUT_MS, MCP_PROXY_INIT_TIMEOUT_MS, MCP_PROXY_REPLY_MOST,
    MCP_SESSION_GONE,
};
use pill_trigger_engine::PollRefusal;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot};

use crate::integrations::TriggerScrub;

/// A session: its thread, its server, and the id its caller made.
pub type Key = (ThreadId, McpServerId, String);

/// How long the triggers' own session with a server is kept idle: past the
/// interval of a trigger that polls often, so it is not started anew each
/// time, and short of one that polls every few minutes.
pub const POLL_SESSION_IDLE: Duration = Duration::from_secs(90);
/// How long a poll waits for another session of its server that is starting.
const POLL_YIELD_MOST: Duration = Duration::from_secs(60);
/// The most pages of tools read to check a polled one.
const POLL_TOOL_PAGES_MOST: usize = 16;
/// The most tools read to check a polled one, over every page, and the most
/// bytes of them, each counted as written: as many as the hub keeps of a
/// hosted server's (`TOOLS_KEPT_MOST`, `TOOLS_CACHE_BYTES_MOST`).
const POLL_TOOLS_MOST: usize = 4096;
const POLL_TOOLS_BYTES_MOST: usize = MCP_PROXY_REPLY_MOST;
/// What a poll says of a server that lists more: its tool is not called.
const TOO_MANY_TOOLS: &str = "this MCP server lists more tools than a trigger's poll reads, so its tool cannot be checked";
/// How long what a poll gave up on still counts as its server's to answer,
/// and how many at once in one session.
const POLL_LATE_MOST: Duration = Duration::from_secs(120);
const POLL_LATE_KEPT: usize = 8;
/// How the id of every request of a poll's begins: no harness's does.
const POLL_ID: &str = "pill-poll-";
/// What a trigger's poll is given up on for: the server asked the person.
const ASKED_THE_PERSON: &str = "its server asked for the person's answer, and a trigger's poll has nobody to give it";

/// Where the messages a server sends of its own for a session go.
pub type Notices = Arc<dyn Fn(Value) + Send + Sync>;

/// How often idle sessions (and discovery's, idle past
/// [`DISCOVERY_PROBE_IDLE`]) are looked for.
const SWEEP_EVERY: Duration = Duration::from_secs(5);
/// How long a test of a server is given, whole.
pub const TEST_WAIT: Duration = Duration::from_secs(40);
/// The most pages of tools a test reads.
const TEST_PAGES_MOST: usize = 50;
/// The protocol version a test opens with.
const TEST_VERSION: &str = "2025-06-18";
/// The thread a test's own session is kept under: no thread's.
const TEST_THREAD: &str = "thr_00000000000000000000000000";
/// The variable a `stdio` (or `stdio_mcp`) server's process is told the
/// thread whose session it serves in: set by the host alone, over any its
/// spec or profile sets; unset on a process no one thread owns (a server's
/// shared discovery session, a test). Not a secret: never scrubbed.
///
/// Kept apart from [`crate::process::THREAD`] (`PILL_THREAD`) on purpose:
/// that one marks a process a thread's turn started, which the reapers of
/// a turn's leftovers and of a crash's orphans
/// ([`crate::process::left_by_turn`], [`crate::process::reap_crash_orphans`],
/// and the orphan selection under them) end, and which the hub CLI reads
/// as its thread's own. A hosted server's process outlives its turns (its
/// session is kept across them): marked `PILL_THREAD`, it would be reaped
/// as its turn ended. Reserved for the host alone
/// ([`pill_proto::integrations_exec::HOST_SET_ENV`]): no manifest may
/// declare it.
pub const THREAD_ID_ENV: &str = "PILL_THREAD_ID";
/// Lines waiting for a server's stdin at most.
const TO_SERVER: usize = 256;

/// The most sessions one thread keeps with one server on this host, virtual
/// and live together.
pub const SESSIONS_PER_THREAD_MOST: usize = 8;
/// The most live sessions this host keeps in all (a process, or an HTTP
/// bridge): discovery's, and those starting, included.
pub const SESSIONS_MOST: usize = 64;
/// The most virtual sessions this host keeps in all: what a harness said
/// to open one, and no process.
pub const VIRTUAL_SESSIONS_MOST: usize = 1024;
/// The most live sessions starting at once (a process started, its
/// `initialize` not yet answered), over every server.
pub const MAX_CONCURRENT_SPAWNS: usize = 8;
/// The most of one server's live sessions starting at once: fewer than
/// [`MAX_CONCURRENT_SPAWNS`], so one slow server never holds every start.
pub const MAX_CONCURRENT_SPAWNS_PER_SERVER: usize = 4;
/// How long what a server said to `initialize` and its lists is fresh,
/// answered as it is; past it, it is kept (answered, and asked again behind
/// it) up to [`DISCOVERY_STALE_MOST`].
pub const DISCOVERY_CACHE_TTL: Duration = Duration::from_millis(MCP_HOST_SESSION_IDLE_MS);
/// How long what a server said is still answered past
/// [`DISCOVERY_CACHE_TTL`], its print unchanged, while it is asked again in
/// the background ([`McpHost::refresh_behind`]): a discovery that is slow or
/// fails for a passing reason (a time-out, its session ended) leaves it in
/// place; one refused forgets it. Past this, it is asked again first.
pub const DISCOVERY_STALE_MOST: Duration = Duration::from_secs(60 * 60);
/// How long a server's discovery session is kept with nothing asked of it.
pub const DISCOVERY_PROBE_IDLE: Duration = Duration::from_secs(10);
/// How long past its own wait one waiting on a discovery waits on: the
/// discovery's own handshake time runs out first, so its time-out is kept
/// ([`McpHost::note_init`]) and said to every waiter, never cut short by a
/// waiter giving up first. At most this, and never more than the wait.
pub const FLIGHT_WAIT_GRACE: Duration = Duration::from_millis(500);
/// The most lists (each method and cursor) kept of one server.
const DISCOVERY_LISTS_MOST: usize = 64;
/// An `initialize` this slow (or slower) is said in the log.
pub const SLOW_INIT_WARN: Duration = Duration::from_secs(3);
/// A server whose last `initialize`s' 95th percentile is this slow is said
/// in the log, once it has [`INIT_HEALTH_SAMPLES_LEAST`] of them.
pub const SLOW_INIT_P95_WARN: Duration = Duration::from_secs(3);
/// How long after a server's slowness is said it is not said again.
pub const SLOW_INIT_ALERT_COOLDOWN: Duration = Duration::from_secs(60);
/// How many of a server's last `initialize`s are kept.
pub const INIT_HEALTH_WINDOW: usize = 32;
/// How many a 95th percentile needs.
pub const INIT_HEALTH_SAMPLES_LEAST: usize = 3;
/// What the node says past either.
pub const TOO_MANY: &str = "too many sessions with this MCP server are open on its machine: end one first";

/// What the node says of a server it does not host now.
pub const NOT_HOSTED: &str = "this MCP server is not hosted on this machine now";
/// What the node says of a call its server did not answer in time.
pub const TOO_SLOW: &str = "this MCP server took too long to answer";
/// What the node says of a session whose server ended: with what its
/// server last said on stderr, where it said anything (`ENDED (stderr:
/// ...)`, [`StderrTail`]), always starting so.
pub const ENDED: &str = "this MCP server's session ended before it answered";
/// What the node says of a call that waited out its time while the profile
/// its server runs as was being signed out.
pub const SIGNING_OUT: &str = "this integration's profile is being signed out: try again shortly";
/// The most of what a server says on stderr a session keeps: its last
/// bytes, never more, however long it runs.
pub const STDERR_TAIL_MOST: usize = 4096;
/// The most of it said with [`ENDED`], in bytes: its end, where a crash's
/// reason is.
pub const STDERR_SAID_MOST: usize = 1024;
/// How long a session that ended waits for the last of its server's
/// stderr (its end of file) before it says what it has.
const STDERR_WAIT: Duration = Duration::from_millis(100);
/// What the node says of an answer too large to pass on.
pub const TOO_LARGE: &str = "this MCP server's answer is larger than 16 MiB";
/// What the node says of an Integration's server when it does not know its
/// own data folder (`PILL_NODE_DATA`, [`McpHost::set_data`]).
pub const NO_DATA: &str = "this machine's pill.dev folder is not known: an integration's MCP server cannot run here";

/// A server as hosted: its spec as the hub sent it, and a print of it, so
/// a session started from an older one is known. Its secrets are wiped
/// from memory as it is dropped.
pub struct Hosted {
    pub spec: McpHostSpec,
    /// [`print_of`] it, moved on each time its profile's sign-in changes
    /// ([`McpHost::sign_change`]).
    print: String,
}

/// A profile of an integration: its id and the profile's slug.
type ProfileKey = (String, String);

/// The profile a server runs as: none for one added by hand.
fn profile_of(spec: &McpHostSpec) -> Option<ProfileKey> {
    spec.integration.as_ref().map(|run| (run.integration_id.clone(), run.profile.clone()))
}

/// The profiles whose sign-in changed on this node since it started.
#[derive(Default)]
struct SignIns {
    /// How many times each one's sessions were ended for it
    /// ([`McpHost::end_profile`]): a server's print holds it.
    changes: HashMap<ProfileKey, u64>,
    /// Those being signed out now, by how many: nothing of theirs starts.
    out: HashMap<ProfileKey, usize>,
}

/// A profile's sign-in or sign-out under way ([`McpHost::sign_change`]):
/// its sessions are ended once more as it finishes ([`Self::finish`]), or as
/// it is dropped.
pub struct SignChange {
    host: Weak<McpHost>,
    profile: ProfileKey,
    holds: bool,
    finished: bool,
}

impl SignChange {
    /// The step ended, however it ended: every session started while it ran
    /// is ended, its process gone, before this returns.
    pub async fn finish(mut self) {
        self.finished = true;
        if let Some(host) = self.host.upgrade() {
            settled(host.end_profile(&self.profile)).await;
        }
    }
}

impl Drop for SignChange {
    fn drop(&mut self) {
        let Some(host) = self.host.upgrade() else { return };
        if !self.finished {
            host.end_profile(&self.profile);
        }
        if self.holds {
            {
                let mut sign_ins = host.sign_ins();
                if let Some(held) = sign_ins.out.get_mut(&self.profile) {
                    *held -= 1;
                    if *held == 0 {
                        sign_ins.out.remove(&self.profile);
                    }
                }
            }
            host.signed_out.notify_waiters();
        }
    }
}

/// How long an ended session's tasks are waited for ([`settled`]).
const SETTLE_WAIT: Duration = Duration::from_secs(2);

/// Waits for the tasks of sessions just ended to be let go of: each holds
/// its process, killed with its group as it goes.
async fn settled(tasks: Vec<tokio::task::AbortHandle>) {
    let deadline = Instant::now() + SETTLE_WAIT;
    while !tasks.iter().all(tokio::task::AbortHandle::is_finished) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        for value in self.spec.secrets.values_mut() {
            wipe(value);
        }
        wipe(&mut self.print);
    }
}

/// Overwrites a string's bytes with zeros where they lie, then empties it,
/// so a secret does not stay in freed memory.
pub fn wipe(text: &mut String) {
    // SAFETY: zeros are valid UTF-8, and each byte is written in place.
    let bytes = unsafe { text.as_bytes_mut() };
    for byte in bytes.iter_mut() {
        // SAFETY: a valid, aligned pointer into the string's own buffer.
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(Ordering::SeqCst);
    text.clear();
}

/// `text` with whatever of `spec` it must not carry put out of sight (its
/// secrets, the token after their auth scheme, its address's parts, its
/// command), in the whole of it first, then cut and with no control
/// character ([`pill_proto::mcp_redact`]).
pub fn redact(text: &str, spec: &McpHostSpec) -> String {
    pill_proto::mcp_redact(text, spec)
}

/// A print of a spec, its secrets included: in memory only. An
/// Integration's server's print holds what its program is on this machine
/// now too ([`program_identity`], under the node's data folder `data`), so
/// an install that turns its link to another version (or puts another file
/// in its place) is a server changed: its sessions end and what it said is
/// forgotten. The same link to the same file prints the same.
fn print_of(spec: &McpHostSpec, data: Option<&Path>) -> String {
    let mut text = serde_json::to_string(spec).unwrap_or_default();
    if let Some(identity) = program_identity(spec, data) {
        text.push('\0');
        text.push_str(&identity);
    }
    pill_proto::sha256_hex(text.as_bytes())
}

/// What an Integration's server's program is in the node's own installs
/// (`<data>/integrations/bin/<program>`): the file it resolves to, its
/// length and when it was last written. None for any other server, or a
/// program not installed there (found on the `PATH`, which no install of
/// Pill's changes).
fn program_identity(spec: &McpHostSpec, data: Option<&Path>) -> Option<String> {
    let run = spec.integration.as_ref()?;
    let data = data?;
    pill_proto::integrations_exec::program_check(&run.program).ok()?;
    let linked = data.join(crate::integrations::DIR).join(crate::integrations::BIN).join(&run.program);
    let resolved = std::fs::canonicalize(&linked).ok()?;
    let meta = std::fs::metadata(&resolved).ok()?;
    let modified = meta.modified().ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| since.as_nanos());
    Some(format!("{}\0{}\0{modified}", resolved.display(), meta.len()))
}

/// A server printed again ([`McpHost::refresh_integration_program`]): its
/// id, as it was hosted when read, and as it is to be hosted now.
type Reprinted = (McpServerId, Arc<Hosted>, Arc<Hosted>);

/// What [`McpHost::refresh_integration_program`] did: the servers whose
/// program changed, and the sessions (live and discovery's) it ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RefreshReport {
    pub servers: usize,
    pub ended_sessions: usize,
}

/// One session with a server: lines to it, and what waits on its answers.
struct Session {
    server: McpServerId,
    print: String,
    /// An Integration's server's own scrub ([`TriggerScrub`]): every answer
    /// and message of its server goes through it before it leaves.
    scrub: OnceLock<Arc<TriggerScrub>>,
    to_server: mpsc::Sender<String>,
    waiting: Mutex<HashMap<String, Waiter>>,
    /// When anything was last said in it, a trigger's poll too.
    last: Mutex<Instant>,
    /// When its harness last had to do with it: said something in it, or was
    /// answered. A poll that borrows it is no use of it
    /// ([`McpHost::poll_tool`]), nor is what its server says of its own, so
    /// it goes idle all the same.
    used: Mutex<Instant>,
    /// Polls under way in it ([`Polling`]), between their requests too.
    polls: AtomicUsize,
    /// The tools a trigger may poll in it, each with whether the manifest
    /// names it a read, as its server listed them in this very session
    /// ([`McpHost::check_polled`]), under the generation its server's lists
    /// were at: once they moved on ([`DiscoveryState::move_on`]), none.
    checked: Mutex<(u64, HashSet<(String, bool)>)>,
    closed: AtomicBool,
    tasks: Mutex<Vec<tokio::task::AbortHandle>>,
    /// What tears its server down once its tasks are over
    /// ([`hold_session`]): waited for as they are ([`settled`]), never
    /// aborted.
    tearing: OnceLock<tokio::task::AbortHandle>,
    /// Whether its server holds one of the few places a Windows machine has
    /// for those that reach the network ([`McpHost::end_idle_placed`]).
    #[cfg(any(windows, test))]
    placed: AtomicBool,
    /// The last of what its server said on stderr.
    stderr: Arc<StderrTail>,
    /// Its host, told when its server says a list of its changed.
    host: Weak<McpHost>,
    /// A discovery session: no harness answers its server's own requests,
    /// so they are refused at once, never left to stall it.
    discovery: bool,
}

/// Who waits on a request's answer.
struct Waiter {
    to: oneshot::Sender<Value>,
    /// A trigger's poll, not the session's harness. One given up on stays
    /// (`to` closed) until its server answers it, or for as long as one that
    /// will may take ([`let_go_late`]): it is still at it, and what it says
    /// of it is still the poll's ([`Session::for_poll`]).
    poll: bool,
    /// Its server asked the person something meanwhile, and was declined:
    /// the poll fails, whatever it is answered.
    asked: bool,
    /// When the poll gave up on it: kept so for [`POLL_LATE_MOST`] at most.
    given_up: Option<Instant>,
}

/// Lets go of what polls gave up on that no server will answer: past
/// [`POLL_LATE_MOST`], and the longest given up on past [`POLL_LATE_KEPT`].
fn let_go_late(waiting: &mut HashMap<String, Waiter>) {
    waiting.retain(|_, waiter| waiter.given_up.is_none_or(|at| at.elapsed() < POLL_LATE_MOST));
    let mut late: Vec<(Instant, String)> = waiting.iter().filter_map(|(id, waiter)| waiter.given_up.map(|at| (at, id.clone()))).collect();
    late.sort();
    for (_, id) in late.iter().take(late.len().saturating_sub(POLL_LATE_KEPT)) {
        waiting.remove(id);
    }
}

/// A poll under way in a session: what it holds is not idle, so no other
/// poll ends it for its room ([`McpHost::reserve`]).
struct Polling(Arc<Session>);

impl Polling {
    fn new(session: Arc<Session>) -> Polling {
        session.polls.fetch_add(1, Ordering::AcqRel);
        Polling(session)
    }
}

impl Drop for Polling {
    fn drop(&mut self) {
        self.0.polls.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A harness's session not yet live: what it said to open it, kept to say
/// again when it goes live ([`McpHost::materialize`]).
struct Virtual {
    print: String,
    /// The harness's own `initialize` request.
    init: Mutex<Value>,
    /// Its `notifications/initialized`, once it said it.
    initialized: Mutex<Option<Value>>,
    last: Mutex<Instant>,
    /// One going live at a time.
    going_live: tokio::sync::Mutex<()>,
    /// Where its server's own messages go (one saying a list changed), as
    /// its harness's last message said.
    notices: Mutex<Notices>,
}

impl Virtual {
    fn touch(&self) {
        *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    }

    fn idle_for(&self) -> Duration {
        self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed()
    }

    /// Being made live now: never evicted or swept under it.
    fn going_live(&self) -> bool {
        self.going_live.try_lock().is_err()
    }
}

/// A server's discovery session: live, kept by the host alone (no
/// harness's), asked only under its server's one discovery at a time.
struct Probe {
    session: Arc<Session>,
    next: AtomicU64,
    /// What it was answered to `initialize` (under the protocol version it
    /// is kept by).
    init_answer: Value,
    /// Lists being asked of it now ([`Pinned`]): never reaped or evicted
    /// under them.
    in_use: AtomicUsize,
    /// Replaced while a list was still asked of it: no longer in its
    /// table's probes, but still live (counted in `retired_probes`) until
    /// its last hold goes.
    retired: AtomicBool,
    retired_probes: Arc<AtomicUsize>,
}

impl Probe {
    fn pinned(&self) -> bool {
        self.in_use.load(Ordering::Acquire) > 0
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        if self.retired.load(Ordering::Acquire) {
            self.session.end();
            self.retired_probes.fetch_sub(1, Ordering::AcqRel);
        }
    }
}

/// A discovery session held while a list is asked of it: only ever taken
/// under its table's hold, so it is never reaped or evicted between being
/// found and being held.
struct Pinned(Arc<Probe>);

impl Pinned {
    fn new(probe: Arc<Probe>) -> Pinned {
        probe.in_use.fetch_add(1, Ordering::AcqRel);
        Pinned(probe)
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        self.0.in_use.fetch_sub(1, Ordering::AcqRel);
    }
}

/// What one discovery is of: a server's answer to `initialize` under a
/// protocol version, or one of its lists (under a version, by its method
/// and cursor).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum FlightKey {
    Init(String),
    List(String, String, Option<String>),
}

/// A discovery under way: its server, its print and what it is of.
type FlightId = (McpServerId, String, FlightKey);

/// A server's discovery session by the protocol version it was opened with.
type ProbeKey = (McpServerId, String);

/// How a discovery ended, shared by everyone waiting on it: `None` while
/// it runs.
type Outcome = Option<Result<Value, String>>;

/// Every session of this host, under one hold: so the room a live one
/// takes is counted and taken at once ([`McpHost::reserve`]).
#[derive(Default)]
struct Table {
    live: HashMap<Key, Arc<Session>>,
    virtuals: HashMap<Key, Arc<Virtual>>,
    probes: HashMap<ProbeKey, Arc<Probe>>,
    /// Discovery sessions replaced while a list was still asked of them:
    /// live until it is answered ([`Probe::retired`]).
    retired_probes: Arc<AtomicUsize>,
    /// Live sessions starting: their room taken, not yet kept.
    reserved: usize,
    /// The triggers' own session with each server ([`McpHost::poll_tool`]).
    polls: HashMap<McpServerId, Arc<PollSession>>,
    /// The triggers' own sessions still starting, ended for a harness's as
    /// one that started is.
    polls_starting: HashMap<McpServerId, Weak<Session>>,
    /// How many sessions of each server, but the triggers' own, are starting.
    starting: HashMap<McpServerId, usize>,
}

/// The triggers' own session with a server: live, no harness's.
struct PollSession {
    session: Arc<Session>,
    /// The profile's kept secrets as they were when it started
    /// ([`secrets_stamp`]): a new sign-in is never polled with the old one.
    secrets: Option<(std::time::SystemTime, u64)>,
}

/// Why a session's server was not started, or did not open it.
#[derive(Debug)]
struct Unstarted {
    why: String,
    /// It may have run, and what is said may be its own words.
    ran: bool,
}

impl From<String> for Unstarted {
    fn from(why: String) -> Unstarted {
        Unstarted { why, ran: true }
    }
}

impl From<Unstarted> for String {
    fn from(unstarted: Unstarted) -> String {
        unstarted.why
    }
}

/// Why a poll failed, its server's words told apart from this host's: only
/// what this host says whole ([`OWN_WORDS`]) is its own. Of anything else,
/// `ours` is said where the trigger may not quote its server.
fn unpolled(why: String, ours: &str) -> PollRefusal {
    if OWN_WORDS.contains(&why.as_str()) {
        PollRefusal::ours(why)
    } else if why.starts_with(ENDED) {
        // And what it last printed.
        PollRefusal::theirs(why, ENDED)
    } else {
        PollRefusal::theirs(why, ours)
    }
}

/// What a poll that failed is told in this host's words alone.
const OWN_WORDS: [&str; 8] = [ENDED, NO_DATA, NOT_HOSTED, SIGNING_OUT, TOO_LARGE, TOO_MANY, TOO_MANY_TOOLS, TOO_SLOW];

/// What a tool answered a trigger's poll.
pub struct Polled {
    /// `tools/call`'s `result`, scrubbed as every message of its server is.
    pub result: Value,
    scrub: Option<Arc<TriggerScrub>>,
}

impl Polled {
    /// `value`, read out of [`Polled::result`]'s text, scrubbed again: a
    /// secret written with JSON's escapes shows only once they are read.
    pub fn scrub(&self, value: &mut Value) {
        if let Some(scrub) = &self.scrub {
            scrub_texts(value, scrub);
        }
    }
}

/// When a profile's kept secrets last changed, as their file says.
fn secrets_stamp(data: &Path, run: &IntegrationRunSpec) -> Option<(std::time::SystemTime, u64)> {
    let file = crate::integrations::Runner::of_data(data).secrets_file(&run.integration_id, &run.profile).ok()?;
    let meta = std::fs::symlink_metadata(file).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

/// A session of a server starting, counted while it is ([`Table::starting`]).
struct StartingHere<'a> {
    host: &'a McpHost,
    server: McpServerId,
}

impl Drop for StartingHere<'_> {
    fn drop(&mut self) {
        let mut table = self.host.table();
        if let Some(n) = table.starting.get_mut(&self.server) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                table.starting.remove(&self.server);
            }
        }
    }
}

impl Table {
    /// Whether a session of `server`'s but the triggers' own is live, or
    /// starting.
    fn others_of(&self, server: &McpServerId) -> bool {
        self.starting.contains_key(server) || self.live.iter().any(|(key, session)| key.1 == *server && session.alive())
    }

    /// Live sessions running (harnesses' and discovery's, replaced ones
    /// still asked counted) and starting.
    fn live_count(&self) -> usize {
        self.running() + self.reserved
    }

    /// Live sessions running: harnesses' and discovery's, replaced ones
    /// still asked counted.
    fn running(&self) -> usize {
        self.live.len() + self.probes.len() + self.polls.len() + self.retired_probes.load(Ordering::Acquire)
    }

    /// `key`'s warm discovery session under `print`, held now.
    fn warm_probe(&self, key: &ProbeKey, print: &str) -> Option<Pinned> {
        self.probes.get(key).filter(|probe| probe.session.alive() && probe.session.print == print).cloned().map(Pinned::new)
    }

    /// `thread`'s sessions with `server`, virtual and live, but `key`'s:
    /// all of them count, one going live too.
    fn of(&self, key: &Key) -> usize {
        let mine = |k: &Key| k.0 == key.0 && k.1 == key.1 && k != key;
        self.live.keys().filter(|k| mine(k)).count() + self.virtuals.keys().filter(|k| mine(k) && !self.live.contains_key(*k)).count()
    }
}

/// What a server said once, by its print: its `initialize` result by the
/// protocol version asked, and each list by its method and cursor, each
/// with when it was said.
struct Discovered {
    print: String,
    inits: HashMap<String, (Value, Instant)>,
    lists: HashMap<ListAt, (Value, Instant)>,
}

/// What servers said, and the generation each one's lists are at (moved on,
/// from one host-wide count, whenever they are forgotten), under one hold: a
/// list asked under an earlier generation is never kept after.
#[derive(Default)]
struct DiscoveryState {
    servers: HashMap<McpServerId, Discovered>,
    /// Moved on each time a server's lists are forgotten (or it is added,
    /// or its print changes): a list asked before is not kept.
    list_gens: HashMap<McpServerId, u64>,
    /// The last generation given ([`Self::move_on`]): one host-wide count,
    /// so a server removed (its generation dropped) and added again never
    /// comes back to one a list was asked under before.
    last_gen: u64,
}

impl DiscoveryState {
    /// `server`'s lists moved on to a generation never given before.
    fn move_on(&mut self, server: &McpServerId) {
        self.last_gen += 1;
        self.list_gens.insert(server.clone(), self.last_gen);
    }
}

/// The thread that owns a session of `thread`'s: none for a test's.
fn owner_thread(thread: &ThreadId) -> Option<&ThreadId> {
    (thread.as_str() != TEST_THREAD).then_some(thread)
}

/// A list kept: the protocol version, method and cursor it was asked under.
type ListAt = (String, String, Option<String>);

/// How a live session came to start, as its health is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// A server's discovery session.
    Probe,
    /// A virtual session gone live.
    Materialize,
    /// Opened live at once (a batch, a test).
    Direct,
    /// The triggers' own session.
    Poll,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Probe => "probe",
            Phase::Materialize => "materialize",
            Phase::Direct => "direct",
            Phase::Poll => "poll",
        }
    }
}

/// How a server's `initialize`s went, as [`McpHost::init_health`] says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InitHealth {
    /// Its name, as the hub named it.
    pub server_name: String,
    /// How many of its last are kept (at most [`INIT_HEALTH_WINDOW`]):
    /// answered or timed out, never failed.
    pub samples: usize,
    pub last_ms: u64,
    /// The 95th percentile of those kept; 0 with fewer than
    /// [`INIT_HEALTH_SAMPLES_LEAST`].
    pub p95_ms: u64,
    pub timeouts: u64,
    /// Answered with an error, or ended before it answered.
    pub failures: u64,
    /// Times its slowness was said in the log.
    pub alerts: u64,
    /// Times it was slow again within [`SLOW_INIT_ALERT_COOLDOWN`].
    pub suppressed: u64,
}

/// When an `initialize` is slow enough to be said: one this slow, a 95th
/// percentile this slow, and how long before it is said again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InitHealthLimits {
    pub single: Duration,
    pub p95: Duration,
    pub cooldown: Duration,
}

impl Default for InitHealthLimits {
    fn default() -> Self {
        InitHealthLimits { single: SLOW_INIT_WARN, p95: SLOW_INIT_P95_WARN, cooldown: SLOW_INIT_ALERT_COOLDOWN }
    }
}

/// A server's last `initialize`s, kept to tell when it is slow.
#[derive(Default)]
struct InitTrack {
    said: InitHealth,
    window: VecDeque<Duration>,
    last_alert: Option<Instant>,
}

/// The 95th percentile of `window`, nearest rank.
fn percentile_95(window: &VecDeque<Duration>) -> Duration {
    let mut sorted: Vec<Duration> = window.iter().copied().collect();
    sorted.sort_unstable();
    let rank = (sorted.len() * 95).div_ceil(100).max(1);
    sorted.get(rank - 1).copied().unwrap_or_default()
}

/// How an `initialize` said to a server went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum InitEnd {
    Answered,
    TimedOut,
    Failed,
}

/// At most [`MAX_CONCURRENT_SPAWNS`] live sessions starting at once.
struct Spawns(Arc<tokio::sync::Semaphore>);

impl Default for Spawns {
    fn default() -> Self {
        Spawns(Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_SPAWNS)))
    }
}

/// Scrubs a cut of stderr (`text`, cut at its `front`, at its `back`).
type StderrSaid = dyn Fn(&str, bool, bool) -> String + Send + Sync;

/// How an Integration's server's stderr is scrubbed before a word of it is
/// said: its own scrub and this machine's folders (`front`/`back`: cut
/// there), and the longest form of a secret it scrubs, in bytes.
struct StderrScrub {
    said: Box<StderrSaid>,
    longest: usize,
}

/// The last [`STDERR_TAIL_MOST`] bytes a session's server said on stderr,
/// whether more came before them, and whether its stderr has ended.
pub(crate) struct StderrTail {
    kept: Mutex<(Vec<u8>, bool)>,
    done: tokio::sync::watch::Sender<bool>,
    scrub: OnceLock<StderrScrub>,
}

impl StderrTail {
    fn new() -> StderrTail {
        StderrTail { kept: Mutex::new((Vec::new(), false)), done: tokio::sync::watch::Sender::new(false), scrub: OnceLock::new() }
    }

    /// `bytes` kept after what was: only the last [`STDERR_TAIL_MOST`] of
    /// them all, never more held at once.
    fn keep(&self, bytes: &[u8]) {
        let mut kept = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (held, cut) = &mut *kept;
        if bytes.len() >= STDERR_TAIL_MOST {
            *cut = *cut || !held.is_empty() || bytes.len() > STDERR_TAIL_MOST;
            held.clear();
            held.extend_from_slice(&bytes[bytes.len() - STDERR_TAIL_MOST..]);
            return;
        }
        let over = (held.len() + bytes.len()).saturating_sub(STDERR_TAIL_MOST);
        if over > 0 {
            held.copy_within(over.., 0);
            held.truncate(held.len() - over);
            *cut = true;
        }
        held.extend_from_slice(bytes);
    }

    /// Its server's stderr ended (or will be read no more).
    fn finish(&self) {
        self.done.send_replace(true);
    }

    /// What it kept, as it may be said: a word cut off at either end (its
    /// front, when more came before it; its back, while its server may
    /// still be writing) dropped first, so no part of a secret is left
    /// whole enough to pass the scrub; then scrubbed (every form of its
    /// secrets, as every other way out is: URL-encoded, JSON-escaped,
    /// base64 and inside a `Basic` value; an Integration's own scrub and
    /// this machine's folders, else the person's home), held to
    /// [`redact`], its whitespace one space, and its last
    /// [`STDERR_SAID_MOST`] bytes. None when nothing is left.
    fn excerpt(&self, finished: bool, spec: &McpHostSpec) -> Option<String> {
        let (bytes, cut) = {
            let kept = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (kept.0.clone(), kept.1)
        };
        if bytes.is_empty() {
            return None;
        }
        let scrub = self.scrub.get();
        let longest = scrub.map_or(0, |scrub| scrub.longest).max(spec.secrets.values().map(|value| value.len().saturating_mul(6)).max().unwrap_or(0));
        let mut text = String::from_utf8_lossy(&bytes).into_owned();
        if cut {
            let from = match text.find('\n') {
                Some(at) => at + 1,
                None => floor_char(&text, longest.min(text.len())),
            };
            text.replace_range(..from, "");
        }
        if !finished {
            let to = match text.rfind('\n') {
                Some(at) => at,
                None => floor_char(&text, text.len().saturating_sub(longest)),
            };
            text.truncate(to);
        }
        // The one list (`scrub_forms`), not the exact value alone: the cuts
        // above already budget for its longest form.
        let secrets: Vec<String> = spec.secrets.values().cloned().collect();
        let text = pill_proto::integrations_exec::scrub(&text, &secrets);
        let scrubbed = match scrub {
            Some(scrub) => (scrub.said)(&text, cut, !finished),
            None => {
                let home = crate::harness_tools::real_home().to_string_lossy().into_owned();
                if home.len() > 1 { text.replace(&home, "~") } else { text }
            }
        };
        let said = redact(&scrubbed, spec).split_whitespace().collect::<Vec<_>>().join(" ");
        if said.is_empty() {
            return None;
        }
        if said.len() <= STDERR_SAID_MOST {
            return Some(said);
        }
        let from = ceil_char(&said, said.len() - STDERR_SAID_MOST);
        Some(format!("\u{2026}{}", &said[from..]))
    }
}

/// The last char boundary at or before `at`.
fn floor_char(text: &str, at: usize) -> usize {
    (0..=at.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0)
}

/// The first char boundary at or after `at`.
fn ceil_char(text: &str, at: usize) -> usize {
    (at..=text.len()).find(|at| text.is_char_boundary(*at)).unwrap_or(text.len())
}

/// What a call that was let go before its answer says: [`ENDED`], and,
/// where its session has ended (its server gone, its stdout or stdin
/// closed) and its server said anything on stderr, its last words (waited
/// for at most [`STDERR_WAIT`], scrubbed: [`StderrTail::excerpt`]). A
/// request let go on a live session (its caller's cancel, another request
/// under its id) waits for nothing and says nothing of its server's stderr.
async fn ended(session: &Session, spec: &McpHostSpec) -> String {
    if session.alive() {
        return ENDED.to_owned();
    }
    let mut done = session.stderr.done.subscribe();
    let _ = tokio::time::timeout(STDERR_WAIT, done.wait_for(|done| *done)).await;
    let finished = *done.borrow();
    match session.stderr.excerpt(finished, spec) {
        Some(excerpt) => format!("{ENDED} (stderr: {excerpt})"),
        None => ENDED.to_owned(),
    }
}

/// Reads a server's stderr to its end, keeping its last bytes ([`StderrTail`]).
async fn read_stderr<R: AsyncRead + Unpin>(mut from: R, tail: Arc<StderrTail>) {
    let mut chunk = [0u8; 8192];
    loop {
        match from.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(read) => tail.keep(&chunk[..read]),
        }
    }
    tail.finish();
}

impl Session {
    /// A session of `server`'s, its lines to its server sent on
    /// `to_server`; its tasks are given it once they start. The one way a
    /// session is made ([`McpHost::spawn`], and tests that start a server's
    /// tasks by hand), so a field added to it is set for both.
    fn new(server: McpServerId, print: String, to_server: mpsc::Sender<String>, host: Weak<McpHost>, discovery: bool) -> Arc<Self> {
        Arc::new(Self {
            server,
            print,
            scrub: OnceLock::new(),
            to_server,
            waiting: Mutex::default(),
            last: Mutex::new(Instant::now()),
            used: Mutex::new(Instant::now()),
            polls: AtomicUsize::new(0),
            checked: Mutex::default(),
            closed: AtomicBool::new(false),
            tasks: Mutex::default(),
            tearing: OnceLock::new(),
            #[cfg(any(windows, test))]
            placed: AtomicBool::new(false),
            stderr: Arc::new(StderrTail::new()),
            host,
            discovery,
        })
    }

    fn touch(&self) {
        *self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    }

    fn idle_for(&self) -> Duration {
        self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed()
    }

    /// Whether anyone waits on an answer in it, or polls it.
    fn busy(&self) -> bool {
        self.polls.load(Ordering::Acquire) > 0 || self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|waiter| !waiter.to.is_closed())
    }

    /// Its harness said something in it, or was answered.
    fn use_now(&self) {
        self.touch();
        *self.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Instant::now();
    }

    /// How long its harness has had nothing to do with it, whatever polls
    /// it meanwhile.
    fn unused_for(&self) -> Duration {
        self.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner).elapsed()
    }

    /// Whether its harness waits on an answer in it.
    fn in_use(&self) -> bool {
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values().any(|waiter| !waiter.poll)
    }

    /// Whether `item`, a message its server sent of its own, is for a poll
    /// in it and no word to its harness. Only what is certainly so: with a
    /// call of the harness's in flight too, what the server asks or logs may
    /// be that call's, waited for in its thread, and goes there as ever.
    ///
    /// Nor is anything a server says or asks of the session rather than of a
    /// call: a list or a resource that changed, what it cancels or says is
    /// done, a `ping`, or `roots/list` (asked once a harness has said
    /// hello), which a harness answers itself with nobody asked.
    fn for_poll(&self, item: &Value) -> bool {
        let method = item.get("method").and_then(Value::as_str).unwrap_or_default();
        if pill_proto::mcp_request_id(item).is_some() {
            return !matches!(method, "ping" | "roots/list") && self.polled_alone();
        }
        match method {
            // A poll asks for no progress: under a token it is a harness's,
            // whoever else waits, but for one that is a poll's own id.
            "notifications/progress" => match item.pointer("/params/progressToken") {
                Some(Value::String(token)) if token.starts_with(POLL_ID) => true,
                None | Some(Value::Null) => self.polled_alone(),
                Some(_) => false,
            },
            "notifications/message" => self.polled_alone(),
            _ => false,
        }
    }

    /// Whether a poll's request is in flight in it, and none of its
    /// harness's.
    fn polled_alone(&self) -> bool {
        let mut waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let_go_late(&mut waiting);
        !waiting.is_empty() && waiting.values().all(|waiter| waiter.poll)
    }

    /// The answer to `request`, a server's own under `id` for a poll
    /// ([`Self::for_poll`]): the person is never asked, and the poll that
    /// needed them fails.
    fn declined(&self, request: &Value, id: &Value) -> Value {
        if request.get("method").and_then(Value::as_str) != Some("elicitation/create") {
            return json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "no client answers a trigger's poll's requests" } });
        }
        for waiter in self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values_mut().filter(|waiter| waiter.poll) {
            waiter.asked = true;
        }
        json!({ "jsonrpc": "2.0", "id": id, "result": { "action": "decline" } })
    }

    /// Ends it: its server is stopped (its process group killed with the
    /// task that holds it), and what waits on it is let go.
    fn end(&self) {
        self.end_tasks();
    }

    /// [`Self::end`], handing back its tasks, told to stop: its process is
    /// gone once they are finished ([`settled`]).
    fn end_tasks(&self) -> Vec<tokio::task::AbortHandle> {
        self.closed.store(true, Ordering::Release);
        let mut tasks: Vec<tokio::task::AbortHandle> = self.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain(..).collect();
        for task in &tasks {
            task.abort();
        }
        tasks.extend(self.tearing.get().cloned());
        self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
        tasks
    }

    fn alive(&self) -> bool {
        !self.closed.load(Ordering::Acquire) && !self.to_server.is_closed()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end();
    }
}

/// Calls by their caller's id ([`McpHost::hold_call`]). Taken after `table`,
/// never before.
type Calls = Mutex<HashMap<String, Held>>;

/// A call that may still be stopped.
struct Held {
    /// Its number, so only its own hold lets it go.
    number: u64,
    /// The session it opens, where it holds an `initialize` request: a close
    /// of that session stops it too.
    opens: Option<Key>,
    /// Set as it is stopped: a session it opens is never kept after
    /// ([`stopped`]).
    over: Arc<AtomicBool>,
    told: oneshot::Sender<Stop>,
}

impl Held {
    fn stop(self, why: Stop) {
        self.over.store(true, Ordering::Release);
        let _ = self.told.send(why);
    }
}

/// Why a call was stopped.
#[derive(Clone, Copy)]
enum Stop {
    /// Its caller no longer waits for it ([`McpHost::cancel`]).
    Cancelled,
    /// The session it was opening was closed ([`McpHost::close`]).
    Closed,
}

/// Whether the call `over` is of was stopped. Asked under the table's hold,
/// as a session is kept: a close either finds the session there, or stopped
/// its opening before.
fn stopped(over: Option<&AtomicBool>) -> bool {
    over.is_some_and(|over| over.load(Ordering::Acquire))
}

/// The servers this node hosts, and every session with them.
#[derive(Default)]
pub struct McpHost {
    catalog: Mutex<HashMap<McpServerId, Arc<Hosted>>>,
    table: Mutex<Table>,
    /// Calls under way by their caller's id, for a cancel, and for a close
    /// of the session one opens.
    calls: Arc<Calls>,
    call_numbers: AtomicU64,
    sweeping: OnceLock<()>,
    me: OnceLock<Weak<McpHost>>,
    tests: AtomicU64,
    /// The node's data folder, where its integrations' installs, profiles
    /// and secrets are: set once ([`McpHost::set_data`]), else the node's
    /// own `PILL_NODE_DATA`.
    data: OnceLock<PathBuf>,
    /// How long an `initialize` and any other request are waited for, in
    /// milliseconds; 0: [`MCP_PROXY_INIT_TIMEOUT_MS`] and
    /// [`MCP_PROXY_CALL_TIMEOUT_MS`] (shorter in tests).
    init_wait_ms: AtomicU64,
    call_wait_ms: AtomicU64,
    /// What each server said once (fresh for [`DISCOVERY_CACHE_TTL`], kept
    /// up to [`DISCOVERY_STALE_MOST`]), and when its lists were last
    /// forgotten. Taken after `catalog`, never before.
    discovery: Mutex<DiscoveryState>,
    /// Discoveries under way, each shared by all who wait on it.
    flights: Mutex<HashMap<FlightId, Arc<tokio::sync::watch::Sender<Outcome>>>>,
    /// One discovery session of each server and protocol version made at
    /// a time.
    probing: Mutex<HashMap<ProbeKey, Arc<tokio::sync::Mutex<()>>>>,
    spawns: Spawns,
    /// Each server's starts at once ([`MAX_CONCURRENT_SPAWNS_PER_SERVER`]).
    server_spawns: Mutex<HashMap<McpServerId, Arc<tokio::sync::Semaphore>>>,
    /// The most live sessions; 0: [`SESSIONS_MOST`] (fewer in tests).
    live_most: AtomicUsize,
    /// How long a discovery session is kept idle, in milliseconds; 0:
    /// [`DISCOVERY_PROBE_IDLE`].
    probe_idle_ms: AtomicU64,
    /// How long what a server said is fresh, and answered at most, in
    /// milliseconds; 0: [`DISCOVERY_CACHE_TTL`] and [`DISCOVERY_STALE_MOST`]
    /// (shorter in tests).
    cache_ttl_ms: AtomicU64,
    stale_most_ms: AtomicU64,
    /// Each server's last `initialize`s.
    health: Mutex<HashMap<McpServerId, InitTrack>>,
    health_limits: Mutex<InitHealthLimits>,
    /// Processes (and bridges) started, and the most starting at once, and
    /// the most live at once: for tests.
    spawned: AtomicU64,
    spawning: AtomicUsize,
    spawning_peak: AtomicUsize,
    live_peak: AtomicUsize,
    /// Discoveries asked again behind a stale answer: for tests.
    refreshes: AtomicU64,
    /// Taken after `catalog`, never before.
    sign_ins: Mutex<SignIns>,
    /// Woken as a profile's sign-out is over ([`SignIns::out`]).
    signed_out: tokio::sync::Notify,
    /// The number of the last message a poll sent.
    poll_messages: AtomicU64,
}

impl McpHost {
    pub fn new() -> Arc<McpHost> {
        let host = Arc::new(McpHost::default());
        let _ = host.me.set(Arc::downgrade(&host));
        host
    }

    /// The data folder an Integration's server is prepared in: the first set
    /// stays (tests; a node that knows its own).
    pub fn set_data(&self, data: PathBuf) {
        let _ = self.data.set(data);
    }

    /// The node's data folder: as set, else `PILL_NODE_DATA`, as the node's
    /// own config reads it.
    fn data(&self) -> Option<PathBuf> {
        self.data.get().cloned().or_else(|| std::env::var_os("PILL_NODE_DATA").filter(|data| !data.is_empty()).map(PathBuf::from))
    }

    #[cfg(all(test, windows))]
    pub(crate) fn data_for_test(&self) -> PathBuf {
        self.data().expect("its data folder is set")
    }

    fn catalog(&self) -> std::sync::MutexGuard<'_, HashMap<McpServerId, Arc<Hosted>>> {
        self.catalog.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn discovery(&self) -> std::sync::MutexGuard<'_, DiscoveryState> {
        self.discovery.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The server `id` as hosted now.
    pub fn hosted(&self, id: &McpServerId) -> Option<Arc<Hosted>> {
        self.catalog().get(id).cloned()
    }

    /// How many servers this node hosts now.
    pub fn hosts(&self) -> usize {
        self.catalog().len()
    }

    /// How many harness sessions are open now, virtual and live.
    pub fn open_sessions(&self) -> usize {
        let table = self.table();
        table.live.len() + table.virtuals.keys().filter(|key| !table.live.contains_key(*key)).count()
    }

    /// How many live sessions run now (a process, or an HTTP bridge):
    /// harnesses' and discovery's.
    pub fn live_sessions(&self) -> usize {
        self.table().running()
    }

    /// How many calls may be cancelled now, and how many processes were ever
    /// started.
    #[cfg(test)]
    pub(crate) fn held_and_spawned(&self) -> (usize, u64) {
        (self.calls.lock().unwrap().len(), self.spawned.load(Ordering::Relaxed))
    }

    /// How many processes run now, those still starting (their `initialize`
    /// not yet answered) too: [`McpHost::live_sessions`] leaves those out.
    #[cfg(test)]
    pub(crate) fn processes(&self) -> usize {
        self.table().live_count()
    }

    /// How many harness sessions are virtual now: no process.
    pub fn virtual_sessions(&self) -> usize {
        self.table().virtuals.len()
    }

    /// The most live sessions now.
    fn live_most(&self) -> usize {
        match self.live_most.load(Ordering::Relaxed) {
            0 => SESSIONS_MOST,
            most => most,
        }
    }

    /// The hub's catalog, in place of the last: a server gone, or changed,
    /// has its sessions ended now, and what it said forgotten. Says how many
    /// harness sessions ended.
    pub fn set_catalog(&self, catalog: McpHostCatalog) -> usize {
        let data = self.data();
        // Printed off the hold (a program's file is read from disk), then
        // stamped under it, so a sign-in changing meanwhile is never missed.
        let printed: Vec<(McpHostSpec, String)> = catalog
            .servers
            .into_iter()
            .map(|spec| {
                let print = print_of(&spec, data.as_deref());
                (spec, print)
            })
            .collect();
        let old = {
            let mut held = self.catalog();
            let next = printed
                .into_iter()
                .map(|(spec, print)| {
                    let print = self.stamped(&spec, print);
                    (spec.id.clone(), Arc::new(Hosted { spec, print }))
                })
                .collect();
            std::mem::replace(&mut *held, next)
        };
        let (ended, count) = self.evict_stale(&old);
        drop(old);
        for session in ended {
            session.end();
        }
        self.start_sweeping();
        count
    }

    /// The servers whose Integration runs `program` printed again from what
    /// is installed now ([`print_of`]): after an install, so one that turned
    /// the program's link to another version is started again from it. A
    /// server whose program is as it was is left alone (its sessions and
    /// what it said kept); one changed has its sessions ended and what it
    /// said forgotten, as [`McpHost::set_catalog`] does a changed server.
    pub fn refresh_integration_program(&self, program: &str) -> RefreshReport {
        let changed = self.reprint(program);
        self.swap_reprinted(changed)
    }

    /// The servers whose Integration runs `program` whose print is other
    /// now, as read from what is installed: none is put in place yet.
    fn reprint(&self, program: &str) -> Vec<Reprinted> {
        let data = self.data();
        // Its servers as hosted now, then each printed again with no lock
        // held (the program's file is read from disk).
        let candidates: Vec<(McpServerId, Arc<Hosted>)> = self.catalog().iter().filter(|(_, hosted)| hosted.spec.integration.as_ref().is_some_and(|run| run.program == program)).map(|(id, hosted)| (id.clone(), hosted.clone())).collect();
        candidates
            .into_iter()
            .filter_map(|(id, was)| {
                let print = self.stamped(&was.spec, print_of(&was.spec, data.as_deref()));
                (print != was.print).then(|| {
                    let now = Arc::new(Hosted { spec: was.spec.clone(), print });
                    (id, was, now)
                })
            })
            .collect()
    }

    /// The servers [`McpHost::refresh_integration_program`] printed again
    /// put in the catalog, and what went stale under them ended. Only a
    /// server still hosted as it was read, or hosted again (a catalog set
    /// meanwhile, its `Arc` another) with the same spec under the same old
    /// print: a catalog set while the program's link turned can print it
    /// from what was linked before. One hosted since under another print
    /// (a newer refresh's, or a catalog set's from what is linked now) or
    /// with another spec is left as it is: never turned back.
    fn swap_reprinted(&self, changed: Vec<Reprinted>) -> RefreshReport {
        if changed.is_empty() {
            return RefreshReport::default();
        }
        let (old, servers) = {
            let mut held = self.catalog();
            let old = held.clone();
            let mut servers = 0;
            for (id, was, now) in changed {
                if held.get(&id).is_some_and(|there| Arc::ptr_eq(there, &was) || (there.spec == was.spec && there.print == was.print)) {
                    held.insert(id, now);
                    servers += 1;
                }
            }
            (old, servers)
        };
        if servers == 0 {
            return RefreshReport::default();
        }
        let (ended, _) = self.evict_stale(&old);
        drop(old);
        let ended_sessions = ended.len();
        for session in ended {
            session.end();
        }
        RefreshReport { servers, ended_sessions }
    }

    /// What is stale against the catalog now, `old` the one before it: a
    /// server gone, or whose print changed. Its harness sessions (live and
    /// virtual), discovery sessions and the triggers' own (started, or
    /// starting) are taken out, what it said is forgotten, and a list asked of it before is never kept. Locks are
    /// taken `catalog`, then `table`, then `discovery`, never otherwise.
    /// Gives the sessions to end (once no lock is held) and how many harness
    /// sessions went.
    fn evict_stale(&self, old: &HashMap<McpServerId, Arc<Hosted>>) -> (Vec<Arc<Session>>, usize) {
        let catalog = self.catalog();
        let stale = |server: &McpServerId, print: &str| catalog.get(server).is_none_or(|h| h.print != print);
        let mut table = self.table();
        let gone: Vec<Key> = table.live.iter().filter(|(_, s)| stale(&s.server, &s.print)).map(|(k, _)| k.clone()).collect();
        let mut ended: Vec<Arc<Session>> = gone.into_iter().filter_map(|key| table.live.remove(&key)).collect();
        let live = ended.len();
        let before = table.virtuals.len();
        table.virtuals.retain(|key, v| !stale(&key.1, &v.print));
        let virtuals = before - table.virtuals.len();
        let probes: Vec<ProbeKey> = table.probes.iter().filter(|(_, p)| stale(&p.session.server, &p.session.print)).map(|(k, _)| k.clone()).collect();
        ended.extend(probes.into_iter().filter_map(|id| table.probes.remove(&id)).map(|probe| probe.session.clone()));
        let polls: Vec<McpServerId> = table.polls.iter().filter(|(_, p)| stale(&p.session.server, &p.session.print)).map(|(id, _)| id.clone()).collect();
        ended.extend(polls.into_iter().filter_map(|id| table.polls.remove(&id)).map(|poll| poll.session.clone()));
        // The triggers' own still starting too: ended, its start fails, and
        // gives back its room itself ([`Slot`]). One not yet kept there is
        // refused as it would be ([`McpHost::poll_starts`]).
        table.polls_starting.retain(|_, starting| {
            let Some(session) = starting.upgrade() else { return false };
            let stays = !stale(&session.server, &session.print);
            if !stays {
                ended.push(session);
            }
            stays
        });
        drop(table);
        {
            // What a changed or removed server said is forgotten, and a
            // list asked under its old print is never kept: in one hold.
            // An unchanged server's lists asked now are still kept.
            let mut found = self.discovery();
            found.servers.retain(|server, said| !stale(server, &said.print));
            found.list_gens.retain(|server, _| catalog.contains_key(server));
            // Added (again, perhaps, under the same print) or changed:
            // a list asked of it before is never kept.
            for (server, now) in catalog.iter() {
                if old.get(server).is_none_or(|was| was.print != now.print) {
                    found.move_on(server);
                }
            }
        }
        self.probing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|(server, _), _| catalog.contains_key(server));
        self.server_spawns.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|server, _| catalog.contains_key(server));
        self.health.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|server, _| catalog.contains_key(server));
        (ended, live + virtuals)
    }

    fn sign_ins(&self) -> std::sync::MutexGuard<'_, SignIns> {
        self.sign_ins.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `print` as a server of `spec`'s is hosted under now: moved on by each
    /// change of its profile's sign-in, so nothing started before one is
    /// ever kept or answered after it.
    fn stamped(&self, spec: &McpHostSpec, print: String) -> String {
        match profile_of(spec).and_then(|profile| self.sign_ins().changes.get(&profile).copied()) {
            Some(changes) => format!("{print}.{changes}"),
            None => print,
        }
    }

    /// `profile` of `integration` is about to sign in or out: every session
    /// of its servers, at every level, is ended here before this returns,
    /// whoever's it is (one reached through the hub, or this machine's own
    /// threads', which never pass it), and ended again as the step finishes
    /// ([`SignChange`]). A server keeps its account in memory and writes it
    /// back to the profile as it renews it, so one left running would undo a
    /// sign-out. `signs_out`: nothing of it starts until then either; a call
    /// waits ([`McpHost::over_sign_out`]). A sign-in, which can wait minutes
    /// on its owner and takes nothing away, holds up no one.
    pub async fn sign_change(self: &Arc<Self>, integration: &str, profile: &str, signs_out: bool) -> SignChange {
        let profile = (integration.to_owned(), profile.to_owned());
        if signs_out {
            *self.sign_ins().out.entry(profile.clone()).or_default() += 1;
        }
        let change = SignChange { host: Arc::downgrade(self), profile, holds: signs_out, finished: false };
        settled(self.end_profile(&change.profile)).await;
        change
    }

    /// Every session of `profile`'s servers ended and what they said
    /// forgotten, as [`McpHost::evict_stale`] does a changed server's: each
    /// is printed again, so one starting now is never kept. Gives the
    /// ended ones' tasks ([`settled`]).
    fn end_profile(&self, profile: &ProfileKey) -> Vec<tokio::task::AbortHandle> {
        let old = {
            let mut held = self.catalog();
            let old = held.clone();
            let before = self.sign_ins().changes.get(profile).copied();
            *self.sign_ins().changes.entry(profile.clone()).or_default() += 1;
            for hosted in held.values_mut().filter(|hosted| profile_of(&hosted.spec).as_ref() == Some(profile)) {
                let print = match before {
                    Some(changes) => hosted.print.strip_suffix(&format!(".{changes}")).unwrap_or(&hosted.print),
                    None => &hosted.print,
                };
                let print = self.stamped(&hosted.spec, print.to_owned());
                *hosted = Arc::new(Hosted { spec: hosted.spec.clone(), print });
            }
            old
        };
        let (ended, _) = self.evict_stale(&old);
        drop(old);
        ended.iter().flat_map(|session| session.end_tasks()).collect()
    }

    /// Whether the profile `spec` runs as is being signed out now.
    fn signing_out(&self, spec: &McpHostSpec) -> bool {
        profile_of(spec).is_some_and(|profile| self.sign_ins().out.contains_key(&profile))
    }

    /// Waits while the profile `server` runs as is being signed out, `wait`
    /// at most: a call made then starts nothing until it is over.
    async fn over_sign_out(&self, server: &McpServerId, wait: Duration) -> Result<(), String> {
        let over = async {
            loop {
                let woken = self.signed_out.notified();
                tokio::pin!(woken);
                woken.as_mut().enable();
                if !self.hosted(server).is_some_and(|hosted| self.signing_out(&hosted.spec)) {
                    return;
                }
                woken.await;
            }
        };
        tokio::time::timeout(wait, over).await.map_err(|_| SIGNING_OUT.to_owned())
    }

    /// Idle sessions end after [`MCP_HOST_SESSION_IDLE_MS`], discovery's
    /// after [`DISCOVERY_PROBE_IDLE`].
    fn start_sweeping(&self) {
        if self.sweeping.set(()).is_err() {
            return;
        }
        let Some(weak) = self.me.get().cloned() else { return };
        let Ok(handle) = tokio::runtime::Handle::try_current() else { return };
        handle.spawn(async move {
            let mut every = tokio::time::interval(SWEEP_EVERY);
            loop {
                every.tick().await;
                let Some(host) = weak.upgrade() else { return };
                host.sweep(Duration::from_millis(MCP_HOST_SESSION_IDLE_MS));
            }
        });
    }

    /// Ends every live session its harness left idle for `idle` with nothing
    /// of its own waiting on it, polled meanwhile or not
    /// ([`Session::unused_for`]), and every one whose server ended; forgets
    /// every virtual one idle for `idle`, and what servers said past
    /// [`DISCOVERY_STALE_MOST`]; ends discovery's idle sessions
    /// ([`McpHost::reap_probes`]). Says how many harness sessions ended.
    pub fn sweep(&self, idle: Duration) -> usize {
        let (ended, count) = {
            let mut table = self.table();
            let gone: Vec<Key> = table.live.iter().filter(|(_, s)| !s.alive() || (!s.in_use() && s.unused_for() >= idle)).map(|(k, _)| k.clone()).collect();
            let ended: Vec<Arc<Session>> = gone.into_iter().filter_map(|key| table.live.remove(&key)).collect();
            let before = table.virtuals.len();
            table.virtuals.retain(|_, v| v.idle_for() < idle || v.going_live());
            let count = ended.len() + before - table.virtuals.len();
            (ended, count)
        };
        for session in ended {
            session.end();
        }
        let stale_most = self.cache_ages().1;
        self.discovery().servers.retain(|_, found| {
            found.inits.retain(|_, (_, at)| at.elapsed() < stale_most);
            found.lists.retain(|_, (_, at)| at.elapsed() < stale_most);
            !found.inits.is_empty() || !found.lists.is_empty()
        });
        let probe_idle = match self.probe_idle_ms.load(Ordering::Relaxed) {
            0 => DISCOVERY_PROBE_IDLE,
            ms => Duration::from_millis(ms),
        };
        self.reap_probes(probe_idle);
        self.reap_polls(POLL_SESSION_IDLE);
        count
    }

    /// Ends every discovery session idle for `idle` with nothing asked of
    /// it, and every one whose server ended. Says how many.
    pub fn reap_probes(&self, idle: Duration) -> usize {
        let ended: Vec<Arc<Probe>> = {
            let mut table = self.table();
            let gone: Vec<ProbeKey> = table.probes.iter().filter(|(_, p)| !p.session.alive() || (!p.pinned() && !p.session.busy() && p.session.idle_for() >= idle)).map(|(k, _)| k.clone()).collect();
            let ended: Vec<Arc<Probe>> = gone.into_iter().filter_map(|id| table.probes.remove(&id)).collect();
            // A version's making held by none, with no session of it, is
            // forgotten: one per version ever asked is not kept for ever.
            self.probing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).retain(|key, one| Arc::strong_count(one) > 1 || table.probes.contains_key(key));
            ended
        };
        for probe in &ended {
            probe.session.end();
        }
        ended.len()
    }

    /// Ends `thread`'s sessions with `server`, virtual and live: the one
    /// `session_id` names, or every one. One still opening is stopped where
    /// it waits, and never kept ([`stopped`]): the hub's close may be the
    /// very next frame after its opening. Says how many open ones ended.
    pub fn close(&self, thread: &ThreadId, server: &McpServerId, session_id: Option<&str>) -> usize {
        let (ended, count) = {
            let mut table = self.table();
            let picked = |(t, s, id): &Key| t == thread && s == server && session_id.is_none_or(|asked| asked == id);
            let gone: Vec<Key> = table.live.keys().filter(|k| picked(k)).cloned().collect();
            let ended: Vec<Arc<Session>> = gone.iter().filter_map(|key| table.live.remove(key)).collect();
            let virtuals: Vec<Key> = table.virtuals.keys().filter(|k| picked(k)).cloned().collect();
            let only_virtual = virtuals.iter().filter(|key| !gone.contains(key)).count();
            for key in &virtuals {
                table.virtuals.remove(key);
            }
            for (_, opening) in self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extract_if(|_, held| held.opens.as_ref().is_some_and(picked)) {
                opening.stop(Stop::Closed);
            }
            let count = ended.len() + only_virtual;
            (ended, count)
        };
        for session in ended {
            session.end();
        }
        count
    }

    /// A call no longer waited for: it stops where it waits, whatever it
    /// waits on (an answer, a session starting, a discovery), and what it
    /// started and was not answered ends.
    pub fn cancel(&self, call_id: &str) {
        let held = self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(call_id);
        if let Some(held) = held {
            held.stop(Stop::Cancelled);
        }
    }

    /// `message` for `key`'s session, sent under its caller's `call_id`, may
    /// be cancelled from now on ([`McpHost::cancel`]), and, where it opens
    /// the session, stopped by its close ([`McpHost::close`]), before it is
    /// run ([`McpHost::run_call`]) as well: one whose running is left to a
    /// task is held first, so a cancel or a close right behind it is never
    /// lost. None when it holds no request: nothing waits on it.
    pub fn hold_call(&self, key: &Key, call_id: &str, message: &Value) -> Option<HeldCall> {
        if request_ids(message).is_empty() {
            return None;
        }
        let number = self.call_numbers.fetch_add(1, Ordering::Relaxed);
        let (to, told) = oneshot::channel();
        let over = Arc::new(AtomicBool::new(false));
        let held = Held { number, opens: opens(message).then(|| key.clone()), over: over.clone(), told: to };
        self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(call_id.to_owned(), held);
        Some(HeldCall { calls: self.calls.clone(), call_id: call_id.to_owned(), number, over, told })
    }

    /// One message for `key`'s session: written to its server, and, when it
    /// holds requests (its own to say, never its sender's), their answers
    /// waited for (a batch's, as a batch); or answered from what its server
    /// said once, while the session is virtual. `call_id`: the caller's id
    /// for it, for a cancel. A session not held is opened only by an
    /// `initialize` request; otherwise [`MCP_SESSION_GONE`]. `notices`:
    /// where the server's own messages for a session go once it is live.
    /// Every word said of a failure is held to [`redact`].
    pub async fn call(&self, key: Key, call_id: Option<&str>, message: Value, notices: Notices) -> Result<Option<Value>, String> {
        let held = call_id.and_then(|call_id| self.hold_call(&key, call_id, &message));
        self.run_call(key, held, message, notices).await
    }

    /// [`McpHost::call`], for a message whose cancel is `held` already
    /// ([`McpHost::hold_call`]): one stopped before this runs starts nothing.
    /// An `initialize` whose session was closed is answered
    /// [`MCP_SESSION_GONE`], as any message for a closed one: a caller that
    /// still may opens it again (its server's sign-in changed). Never a
    /// batch: what else it holds may have run, and is not to run twice.
    pub async fn run_call(&self, key: Key, held: Option<HeldCall>, message: Value, notices: Notices) -> Result<Option<Value>, String> {
        let Some(mut held) = held else {
            return self.call_now(key, message, notices, None).await;
        };
        let alone = message.is_object();
        let over = held.over.clone();
        tokio::select! {
            biased;
            why = held.stopped() => Err(match why {
                Stop::Closed if alone => MCP_SESSION_GONE.to_owned(),
                Stop::Closed | Stop::Cancelled => ENDED.to_owned(),
            }),
            done = self.call_now(key, message, notices, Some(&over)) => done,
        }
    }

    /// `over`: whether it was stopped meanwhile ([`stopped`]).
    async fn call_now(&self, key: Key, message: Value, notices: Notices, over: Option<&AtomicBool>) -> Result<Option<Value>, String> {
        self.over_sign_out(&key.1, self.wait_for(&message)).await?;
        let hosted = self.hosted(&key.1).ok_or_else(|| NOT_HOSTED.to_owned())?;
        let (live, virt) = {
            let table = self.table();
            (table.live.get(&key).cloned().filter(|s| s.alive() && s.print == hosted.print), table.virtuals.get(&key).cloned().filter(|v| v.print == hosted.print))
        };
        if let Some(session) = live {
            return self.forward(&session, &hosted, message).await;
        }
        if let Some(virt) = virt {
            return self.call_virtual(&key, &hosted, virt, message, notices).await;
        }
        if !opens(&message) {
            return Err(MCP_SESSION_GONE.to_owned());
        }
        if message.is_object() {
            return self.open_virtual(&key, &hosted, message, notices, over).await;
        }
        // A batch that opens it: live at once.
        self.open_direct(&key, &hosted, message, notices, over).await
    }

    /// `message` written to a live `session`, its requests' answers waited
    /// for.
    async fn forward(&self, session: &Arc<Session>, hosted: &Hosted, message: Value) -> Result<Option<Value>, String> {
        let wait = self.wait_for(&message);
        self.forward_within(session, hosted, message, wait, false).await
    }

    /// [`Self::forward`], its answers waited for `wait` at most. `poll`: a
    /// trigger's poll, which is no use of the session by its harness.
    async fn forward_within(&self, session: &Arc<Session>, hosted: &Hosted, message: Value, wait: Duration, poll: bool) -> Result<Option<Value>, String> {
        let touch = || if poll { session.touch() } else { session.use_now() };
        touch();
        let ids: Vec<String> = request_ids(&message).iter().map(id_key).collect();
        let mut answers = Vec::new();
        {
            let mut waiting = session.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for id in &ids {
                let (to, from) = oneshot::channel();
                waiting.insert(id.clone(), Waiter { to, poll, asked: false, given_up: None });
                answers.push(from);
            }
        }
        // However this call stops being waited for (answered, its time up,
        // the caller's cancel, its task dropped), what waits on it goes.
        let mut guard = Waiters { session: session.clone(), ids, stay: false };
        let mut line = serde_json::to_string(&message).map_err(|err| err.to_string())?;
        line.push('\n');
        if session.to_server.send(line).await.is_err() {
            return Err(ended(session, &hosted.spec).await);
        }
        guard.stay = poll;
        if answers.is_empty() {
            return Ok(None);
        }
        let waited = tokio::time::timeout(wait, futures::future::join_all(answers)).await;
        touch();
        let Ok(got) = waited else { return Err(TOO_SLOW.to_owned()) };
        let mut found = Vec::new();
        for answer in got {
            match answer {
                Ok(answer) if answer.get("pill_too_large").is_some() => return Err(TOO_LARGE.to_owned()),
                Ok(answer) => found.push(redact_answer(answer, &hosted.spec)),
                Err(_) => return Err(ended(session, &hosted.spec).await),
            }
        }
        Ok(Some(if message.is_array() { Value::Array(found) } else { found.into_iter().next().unwrap_or(Value::Null) }))
    }

    /// A message for a virtual session: its handshake, a ping and MCP's
    /// own lists answered with no process of its own; anything else makes
    /// it live first. So does the hub's own ping ([`MCP_HUB_PING_ID`]): it
    /// asks whether a call would reach a server, so one that does not start
    /// fails the ping, never the call.
    async fn call_virtual(&self, key: &Key, hosted: &Arc<Hosted>, virt: Arc<Virtual>, message: Value, notices: Notices) -> Result<Option<Value>, String> {
        virt.touch();
        *virt.notices.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = notices.clone();
        let method = message.get("method").and_then(Value::as_str);
        let request = pill_proto::mcp_request_id(&message).cloned();
        match (method, request) {
            (Some("notifications/initialized"), None) => {
                *virt.initialized.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(message);
                Ok(None)
            }
            (Some("ping"), Some(id)) if !id.as_str().is_some_and(|id| id.starts_with(MCP_HUB_PING_ID)) => Ok(Some(json!({ "jsonrpc": "2.0", "id": id, "result": {} }))),
            (Some("initialize"), Some(_)) => {
                // Opened again: what it says now is what goes live.
                let answer = self.discover_init(hosted, &message).await?;
                if succeeded(&answer) {
                    *virt.init.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = message;
                    *virt.initialized.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
                }
                Ok(Some(answer))
            }
            (Some(list), Some(_)) if MCP_ANY_TIME_LISTS.contains(&list) => {
                let init = virt.init.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                self.discover_list(hosted, &init, &message).await.map(Some)
            }
            // Nothing live to hear a notice (a cancel has nothing to stop)
            // or an answer.
            (_, None) if message.is_object() => Ok(None),
            _ => {
                let session = self.materialize(key, hosted, &virt, notices).await?;
                self.forward(&session, hosted, message).await
            }
        }
    }

    /// A virtual session opened by the harness's `initialize`: answered
    /// with what its server said (asked once if not kept), the session kept
    /// only when it answered with a result, and its opening was not stopped.
    async fn open_virtual(&self, key: &Key, hosted: &Arc<Hosted>, init: Value, notices: Notices, over: Option<&AtomicBool>) -> Result<Option<Value>, String> {
        let answer = self.discover_init(hosted, &init).await?;
        if !succeeded(&answer) {
            return Ok(Some(answer));
        }
        let virt = Arc::new(Virtual {
            print: hosted.print.clone(),
            init: Mutex::new(init),
            initialized: Mutex::default(),
            last: Mutex::new(Instant::now()),
            going_live: tokio::sync::Mutex::new(()),
            notices: Mutex::new(notices),
        });
        let ended = {
            let mut table = self.table();
            if stopped(over) {
                return Err(MCP_SESSION_GONE.to_owned());
            }
            let mut ended = Self::room_for(&mut table, key)?;
            if table.virtuals.keys().filter(|k| *k != key).count() >= VIRTUAL_SESSIONS_MOST {
                let oldest = table.virtuals.iter().filter(|(k, v)| *k != key && !v.going_live()).max_by_key(|(_, v)| v.idle_for()).map(|(k, _)| k.clone());
                if let Some(oldest) = oldest {
                    table.virtuals.remove(&oldest);
                }
            }
            // One live under an older print, or one opened again: replaced.
            ended.extend(table.live.remove(key));
            table.virtuals.insert(key.clone(), virt);
            ended
        };
        for session in ended {
            session.end();
        }
        self.start_sweeping();
        Ok(Some(answer))
    }

    /// Room for one more session of `key`'s thread with its server: at most
    /// [`SESSIONS_PER_THREAD_MOST`], virtual and live together. Past it, the
    /// one of them idle longest with nothing waiting on it goes (a live one
    /// handed back, to be ended once the hold is let go); with none, a
    /// refusal and nothing changed.
    fn room_for(table: &mut Table, key: &Key) -> Result<Vec<Arc<Session>>, String> {
        if table.of(key) < SESSIONS_PER_THREAD_MOST {
            return Ok(Vec::new());
        }
        let mine = |k: &Key| k.0 == key.0 && k.1 == key.1 && k != key;
        let idle_live = table.live.iter().filter(|(k, s)| mine(k) && !s.in_use()).map(|(k, s)| (s.unused_for(), k.clone()));
        let idle_virtual = table.virtuals.iter().filter(|(k, v)| mine(k) && !table.live.contains_key(*k) && !v.going_live()).map(|(k, v)| (v.idle_for(), k.clone()));
        let Some((_, oldest)) = idle_live.chain(idle_virtual).max_by_key(|(idle, _)| *idle) else { return Err(TOO_MANY.to_owned()) };
        table.virtuals.remove(&oldest);
        Ok(table.live.remove(&oldest).into_iter().collect())
    }

    /// Room for one more live session, taken now ([`Slot`]): at most
    /// [`SESSIONS_MOST`], those starting counted. Past it, discovery's
    /// session idle longest goes first, then the triggers' own idle longest,
    /// then the live session idle longest
    /// with nothing waiting on it; with none, a refusal. For a trigger's
    /// `poll` only another of the triggers' own goes: never a harness's, nor
    /// what is kept for them.
    fn reserve(&self, poll: bool) -> Result<Slot<'_>, String> {
        let most = self.live_most();
        let ended = {
            let mut table = self.table();
            let mut ended = None;
            if table.live_count() >= most {
                let probe = table.probes.iter().filter(|(_, p)| !poll && !p.session.busy() && !p.pinned()).max_by_key(|(_, p)| p.session.idle_for()).map(|(id, _)| id.clone());
                if let Some(probe) = probe {
                    ended = table.probes.remove(&probe).map(|probe| probe.session.clone());
                } else if let Some(idle) = table.polls.iter().filter(|(_, p)| !p.session.busy()).max_by_key(|(_, p)| p.session.idle_for()).map(|(id, _)| id.clone()) {
                    ended = table.polls.remove(&idle).map(|poll| poll.session.clone());
                } else if poll {
                    return Err(TOO_MANY.to_owned());
                } else {
                    let oldest = table.live.iter().filter(|(_, s)| !s.in_use()).max_by_key(|(_, s)| s.unused_for()).map(|(k, _)| k.clone());
                    let Some(oldest) = oldest else { return Err(TOO_MANY.to_owned()) };
                    ended = table.live.remove(&oldest);
                }
            }
            table.reserved += 1;
            self.live_peak.fetch_max(table.live_count(), Ordering::Relaxed);
            ended
        };
        if let Some(session) = ended {
            session.end();
        }
        Ok(Slot { host: self, held: true })
    }

    /// Ends one idle session whose server holds a place others need
    /// ([`Session::placed`]), as [`Self::reserve`] chooses one: discovery's
    /// idle longest first, then the triggers' own, then the harness's own
    /// idle longest with nothing waiting on it; for a trigger's `poll` only
    /// another of the triggers' own. Says whether one was. Never one that is
    /// over already and still in the table: ending it again frees no place.
    #[cfg(any(windows, test))]
    fn end_idle_placed(&self, poll: bool) -> bool {
        let placed = |session: &Session| session.alive() && session.placed.load(Ordering::Acquire);
        let ended = {
            let mut table = self.table();
            let probe = table.probes.iter().filter(|(_, p)| !poll && placed(&p.session) && !p.session.busy() && !p.pinned()).max_by_key(|(_, p)| p.session.idle_for()).map(|(id, _)| id.clone());
            if let Some(probe) = probe {
                table.probes.remove(&probe).map(|probe| probe.session.clone())
            } else if let Some(idle) = table.polls.iter().filter(|(_, p)| placed(&p.session) && !p.session.busy()).max_by_key(|(_, p)| p.session.idle_for()).map(|(id, _)| id.clone()) {
                table.polls.remove(&idle).map(|poll| poll.session.clone())
            } else if poll {
                None
            } else {
                let oldest = table.live.iter().filter(|(_, s)| placed(s) && !s.in_use()).max_by_key(|(_, s)| s.unused_for()).map(|(k, _)| k.clone());
                oldest.and_then(|oldest| table.live.remove(&oldest))
            }
        };
        // Its place is free once it is torn down: waited for by who needs it.
        ended.inspect(|session| session.end()).is_some()
    }

    /// A live session started for `hosted` and said `init` (a request, or
    /// a batch holding one), all within `init`'s own time: a start of its
    /// server's ([`MAX_CONCURRENT_SPAWNS_PER_SERVER`]) and of the host's
    /// ([`MAX_CONCURRENT_SPAWNS`]) waited for first (one never had in time
    /// is [`TOO_SLOW`], kept as a time-out), then its room taken, then its
    /// process started and `init` said. Its time kept from `at`: the first
    /// wait, or earlier (a discovery's flight, from its start). Handed back
    /// with its answer, still [`Starting`]: ended unless kept. Every word
    /// of a failure held to [`redact`]. `thread`: whose session it is
    /// ([`THREAD_ID_ENV`]); a discovery session is never one thread's,
    /// whatever is said.
    async fn start_live(&self, hosted: &Hosted, phase: Phase, thread: Option<&ThreadId>, init: Value, notices: Notices, at: Instant) -> Result<(Starting<'_>, Value), Unstarted> {
        let owner = match phase {
            Phase::Probe | Phase::Poll => None,
            Phase::Materialize | Phase::Direct => thread.and_then(owner_thread),
        };
        // Any but the triggers' own: theirs gives way, now and until this
        // one has started.
        let first = (phase != Phase::Poll).then(|| self.first_before_polls(&hosted.spec.id));
        let budget = self.wait_for(&init);
        let left = || budget.saturating_sub(at.elapsed());
        let mine = self.server_spawns(&hosted.spec.id);
        let _mine = match tokio::time::timeout(left(), mine.acquire_owned()).await {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => return Err(ENDED.to_owned().into()),
            Err(_) => {
                self.note_init(hosted, phase, at.elapsed(), InitEnd::TimedOut);
                return Err(TOO_SLOW.to_owned().into());
            }
        };
        let _permit = match tokio::time::timeout(left(), self.spawns.0.clone().acquire_owned()).await {
            Ok(Ok(permit)) => permit,
            Ok(Err(_)) => return Err(ENDED.to_owned().into()),
            Err(_) => {
                self.note_init(hosted, phase, at.elapsed(), InitEnd::TimedOut);
                return Err(TOO_SLOW.to_owned().into());
            }
        };
        // A trigger's that would only be ended again is never started.
        if phase == Phase::Poll && self.others_of(&hosted.spec.id) {
            return Err(ENDED.to_owned().into());
        }
        // None of its time left (spent waiting before, a discovery's on
        // another making of its version): never started.
        if left().is_zero() {
            self.note_init(hosted, phase, at.elapsed(), InitEnd::TimedOut);
            return Err(TOO_SLOW.to_owned().into());
        }
        // Its room only once it may start: one waiting holds none.
        let slot = self.reserve(phase == Phase::Poll)?;
        let now = self.spawning.fetch_add(1, Ordering::AcqRel) + 1;
        self.spawning_peak.fetch_max(now, Ordering::Relaxed);
        let _spawning = Counted(&self.spawning);
        // Prepared within what is left of its handshake time, and never
        // longer than an Integration's server is prepared for.
        let session = match self.spawn(hosted, owner, notices, phase, left().min(PREPARE_WAIT)).await {
            Ok(session) => session,
            Err(why) => {
                self.note_init(hosted, phase, at.elapsed(), InitEnd::Failed);
                return Err(Unstarted { why: redact(&why, &hosted.spec), ran: false });
            }
        };
        self.spawned.fetch_add(1, Ordering::Relaxed);
        if phase == Phase::Poll && !self.poll_starts(&hosted.spec.id, &session) {
            session.end();
            return Err(ENDED.to_owned().into());
        }
        let starting = Starting { session: Some(session.clone()), slot, _first: first };
        let init_id = init_request_id(&init);
        let answered = self.forward_within(&session, hosted, init, left(), false).await;
        let end = match &answered {
            Ok(Some(answer)) if init_answered(answer, init_id.as_ref()) => InitEnd::Answered,
            Err(why) if why == TOO_SLOW => InitEnd::TimedOut,
            _ => InitEnd::Failed,
        };
        // One ended for a harness's, or as its server changed or its profile
        // signed in or out, says nothing of how its server starts.
        if phase != Phase::Poll || session.alive() || !(self.others_of(&hosted.spec.id) || self.moved_on(hosted)) {
            self.note_init(hosted, phase, at.elapsed(), end);
        }
        match answered {
            Ok(Some(answer)) => Ok((starting, answer)),
            Ok(None) => Err(ENDED.to_owned().into()),
            Err(why) => Err(why.into()),
        }
    }

    /// The starts of `server`'s live sessions at once.
    fn server_spawns(&self, server: &McpServerId) -> Arc<tokio::sync::Semaphore> {
        self.server_spawns.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(server.clone()).or_insert_with(|| Arc::new(tokio::sync::Semaphore::new(MAX_CONCURRENT_SPAWNS_PER_SERVER))).clone()
    }

    /// `starting` kept as `key`'s live session, in place of its virtual one
    /// (when `virt`, only while it is still that one: one closed meanwhile
    /// is not made live), nor one whose opening was stopped (`over`,
    /// [`stopped`]). Nor is one started before its server changed or
    /// its profile signed in or out: it is ended here, never kept unused
    /// with what it holds in memory.
    fn keep_live(&self, key: &Key, mut starting: Starting<'_>, virt: Option<&Arc<Virtual>>, over: Option<&AtomicBool>) -> Result<Arc<Session>, String> {
        let (session, old) = {
            // Held until it is kept: a change made meanwhile finds it there
            // ([`Self::evict_stale`], the same order).
            let catalog = self.catalog();
            if !starting.is_of(&catalog, &key.1) {
                return Err(MCP_SESSION_GONE.to_owned());
            }
            let mut table = self.table();
            if stopped(over) {
                return Err(ENDED.to_owned());
            }
            if let Some(virt) = virt
                && !table.virtuals.get(key).is_some_and(|held| Arc::ptr_eq(held, virt))
            {
                return Err(MCP_SESSION_GONE.to_owned());
            }
            let Some(session) = starting.session.take() else { return Err(ENDED.to_owned()) };
            starting.slot.held = false;
            table.reserved = table.reserved.saturating_sub(1);
            table.virtuals.remove(key);
            let old = table.live.insert(key.clone(), session.clone());
            (session, old)
        };
        if let Some(old) = old {
            old.end();
        }
        Ok(session)
    }

    /// `starting` kept as `key`'s discovery session, in place of any, and
    /// held ([`Pinned`]) before its table is let go. One a list is still
    /// asked of goes once that list is answered (its session ends as the
    /// last hold of it goes), counted live until then. None, and `starting`
    /// ended, where its server changed or its profile signed in or out
    /// since it started, as [`Self::keep_live`] has it.
    fn keep_probe(&self, key: ProbeKey, mut starting: Starting<'_>, init_answer: Value) -> Option<Pinned> {
        let (pinned, old) = {
            let catalog = self.catalog();
            if !starting.is_of(&catalog, &key.0) {
                return None;
            }
            let mut table = self.table();
            let session = starting.session.take()?;
            starting.slot.held = false;
            table.reserved = table.reserved.saturating_sub(1);
            let probe = Arc::new(Probe { session, next: AtomicU64::new(2), init_answer, in_use: AtomicUsize::new(0), retired: AtomicBool::new(false), retired_probes: table.retired_probes.clone() });
            let pinned = Pinned::new(probe.clone());
            let old = match table.probes.insert(key, probe) {
                // Pins are only taken under this hold: once this one's last
                // goes, it goes, and its session with it; counted live
                // until then.
                Some(old) if old.pinned() => {
                    old.retired_probes.fetch_add(1, Ordering::AcqRel);
                    old.retired.store(true, Ordering::Release);
                    None
                }
                old => old,
            };
            (pinned, old)
        };
        if let Some(old) = old {
            old.session.end();
        }
        self.start_sweeping();
        Some(pinned)
    }

    /// A batch that opens `key`'s session (or a test): live at once, kept
    /// only once its `initialize` is answered with a result.
    async fn open_direct(&self, key: &Key, hosted: &Arc<Hosted>, message: Value, notices: Notices, over: Option<&AtomicBool>) -> Result<Option<Value>, String> {
        let ended = {
            let mut table = self.table();
            Self::room_for(&mut table, key)?
        };
        for session in ended {
            session.end();
        }
        let init_id = init_request_id(&message);
        let (starting, answer) = self.start_live(hosted, Phase::Direct, owner_thread(&key.0), message, notices, Instant::now()).await?;
        if init_answered(&answer, init_id.as_ref()) {
            self.keep_live(key, starting, None, over)?;
            self.start_sweeping();
        }
        Ok(Some(answer))
    }

    /// `key`'s virtual session made live, once however many messages ask
    /// at once: its room taken, its process started, the harness's own
    /// `initialize` and `notifications/initialized` said to it. Never kept
    /// unless its `initialize` was answered with a result.
    async fn materialize(&self, key: &Key, hosted: &Arc<Hosted>, virt: &Arc<Virtual>, notices: Notices) -> Result<Arc<Session>, String> {
        let _one = virt.going_live.lock().await;
        {
            let table = self.table();
            if let Some(session) = table.live.get(key).filter(|s| s.alive() && s.print == hosted.print) {
                return Ok(session.clone());
            }
            if !table.virtuals.get(key).is_some_and(|held| Arc::ptr_eq(held, virt)) {
                return Err(MCP_SESSION_GONE.to_owned());
            }
        }
        let init = virt.init.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let (starting, answer) = self.start_live(hosted, Phase::Materialize, owner_thread(&key.0), init, notices, Instant::now()).await?;
        if !succeeded(&answer) {
            return Err(match answer.get("error") {
                Some(error) => redact(&format!("`initialize` failed: {}", rpc_error(error)), &hosted.spec),
                None => ENDED.to_owned(),
            });
        }
        let initialized = virt.initialized.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let (Some(initialized), Some(session)) = (initialized, starting.session.clone()) {
            self.forward(&session, hosted, initialized).await?;
        }
        self.keep_live(key, starting, Some(virt), None)
    }

    /// The one making of a server's discovery session under a protocol
    /// version at a time.
    fn probing(&self, key: &ProbeKey) -> Arc<tokio::sync::Mutex<()>> {
        self.probing.lock().unwrap_or_else(std::sync::PoisonError::into_inner).entry(key.clone()).or_default().clone()
    }

    /// How long what a server said is fresh, and answered at most
    /// ([`DISCOVERY_CACHE_TTL`], [`DISCOVERY_STALE_MOST`]).
    fn cache_ages(&self) -> (Duration, Duration) {
        let age = |set: &AtomicU64, default: Duration| match set.load(Ordering::Relaxed) {
            0 => default,
            ms => Duration::from_millis(ms),
        };
        (age(&self.cache_ttl_ms, DISCOVERY_CACHE_TTL), age(&self.stale_most_ms, DISCOVERY_STALE_MOST))
    }

    /// Tests only: how long what a server said is fresh, and answered at
    /// most, in milliseconds.
    #[cfg(test)]
    fn set_cache_ages(&self, ttl_ms: u64, stale_most_ms: u64) {
        self.cache_ttl_ms.store(ttl_ms, Ordering::Relaxed);
        self.stale_most_ms.store(stale_most_ms, Ordering::Relaxed);
    }

    /// What was said when `at`, as kept: fresh, stale (still answered,
    /// asked again behind it), or too old to answer.
    fn kept_as(&self, at: Instant, result: &Value) -> Option<Kept> {
        let (ttl, stale_most) = self.cache_ages();
        let age = at.elapsed();
        if age < ttl {
            Some(Kept::Fresh(result.clone()))
        } else if age < stale_most {
            Some(Kept::Stale(result.clone()))
        } else {
            None
        }
    }

    /// What `hosted`'s server said to `initialize` under `version`, if kept.
    fn kept_init(&self, hosted: &Hosted, version: &str) -> Option<Kept> {
        let found = self.discovery();
        let (result, at) = found.servers.get(&hosted.spec.id).filter(|found| found.print == hosted.print)?.inits.get(version)?;
        self.kept_as(*at, result)
    }

    /// What `hosted`'s server said to a list, by its version, method and
    /// cursor, if kept.
    fn kept_list(&self, hosted: &Hosted, at: &ListAt) -> Option<Kept> {
        let found = self.discovery();
        let (result, said) = found.servers.get(&hosted.spec.id).filter(|found| found.print == hosted.print)?.lists.get(at)?;
        self.kept_as(*said, result)
    }

    /// What `hosted`'s server said to `initialize` under `version`
    /// forgotten: it refused it when asked again.
    fn forget_init(&self, hosted: &Hosted, version: &str) {
        let mut found = self.discovery();
        if let Some(said) = found.servers.get_mut(&hosted.spec.id).filter(|said| said.print == hosted.print) {
            said.inits.remove(version);
        }
    }

    /// What `hosted`'s server said to `initialize` under `version`
    /// forgotten if `answer` (its discovery's, refused) is its own refusal:
    /// what it said before is no longer answered for it. A passing failure
    /// of the way to an `http` server
    /// ([`crate::mcp_http::is_transient_bridge_error`]) leaves it in place,
    /// as a time-out does.
    fn forget_refused(&self, hosted: &Hosted, version: &str, answer: &Value) {
        if !crate::mcp_http::is_transient_bridge_error(answer) {
            self.forget_init(hosted, version);
        }
    }

    /// The discovery `key` of `hosted`'s server asked again behind a stale
    /// answer: on a task of its own, joining one under way, never waited
    /// on by the harness answered. What it says is kept as any discovery's
    /// is; a time-out or an ended session leaves the stale answer in place,
    /// an `initialize` refused forgets it ([`Self::flight`]). Nothing where
    /// this host is not shared, or one is under way already.
    fn refresh_behind(&self, hosted: &Arc<Hosted>, key: FlightKey, init: &Value, ask: &Value) {
        // Made (or found under way) at once, before anything else is
        // answered: many opening it at once start one between them.
        let Some((mut outcome, started)) = self.share_flight(hosted, &key, init, ask) else { return };
        if !started {
            return;
        }
        self.refreshes.fetch_add(1, Ordering::Relaxed);
        // Waited on as one waiting on it would, so it is not stopped for
        // want of a waiter.
        let wait = flight_wait(self.wait_for(ask));
        tokio::spawn(async move {
            let _ = tokio::time::timeout(wait, async move { outcome.wait_for(Option::is_some).await.is_ok() }).await;
        });
    }

    /// Keeps what `hosted`'s server said: by `put`, into its entry (a new
    /// one where its print changed), unless `put` says no. Nothing is kept
    /// of a server no longer hosted under that print: the catalog is held
    /// throughout (`catalog`, then `discovery`, as [`Self::set_catalog`]
    /// takes them), so none of it lands after the server changed.
    fn keep_said(&self, hosted: &Hosted, put: impl FnOnce(&mut Discovered, &HashMap<McpServerId, u64>)) {
        let catalog = self.catalog();
        if catalog.get(&hosted.spec.id).is_none_or(|now| now.print != hosted.print) {
            return;
        }
        let mut found = self.discovery();
        let DiscoveryState { servers, list_gens, .. } = &mut *found;
        let entry = servers.entry(hosted.spec.id.clone()).or_insert_with(|| Discovered { print: hosted.print.clone(), inits: HashMap::new(), lists: HashMap::new() });
        if entry.print != hosted.print {
            *entry = Discovered { print: hosted.print.clone(), inits: HashMap::new(), lists: HashMap::new() };
        }
        put(entry, list_gens);
    }

    /// The generation of `server`'s lists: moved on each time they were
    /// forgotten ([`DiscoveryState::move_on`]).
    fn list_gen(&self, server: &McpServerId) -> u64 {
        self.discovery().list_gens.get(server).copied().unwrap_or_default()
    }

    /// Forgets the lists `server` said: one of them changed. A list asked
    /// before now is not kept when its answer comes (in one hold with the
    /// lists cleared).
    pub fn forget_lists(&self, server: &McpServerId) {
        let mut found = self.discovery();
        found.move_on(server);
        if let Some(said) = found.servers.get_mut(server) {
            said.lists.clear();
        }
    }

    /// `server` (under `print`) said one of its lists changed (`message`,
    /// scrubbed): what was kept of its lists forgotten, and every virtual
    /// session of it told, as one with a process of its own would be.
    fn lists_changed(&self, server: &McpServerId, print: &str, message: &Value) {
        self.forget_lists(server);
        let told: Vec<Notices> = {
            let table = self.table();
            table.virtuals.iter().filter(|(key, v)| key.1 == *server && v.print == print && !table.live.contains_key(*key)).map(|(_, v)| v.notices.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()).collect()
        };
        for notices in told {
            notices(message.clone());
        }
    }

    /// The answer to a harness's `initialize`: what its server said, kept,
    /// or asked now by one discovery shared with everyone asking the same
    /// at once ([`Self::fly`]), kept only when it is a result. Under the
    /// harness's own id.
    async fn discover_init(&self, hosted: &Arc<Hosted>, init: &Value) -> Result<Value, String> {
        let id = init.get("id").cloned().unwrap_or(Value::Null);
        let version = protocol_version(init);
        match self.kept_init(hosted, &version) {
            Some(Kept::Fresh(result)) => return Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
            Some(Kept::Stale(result)) => {
                self.refresh_behind(hosted, FlightKey::Init(version), init, init);
                return Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
            }
            None => {}
        }
        let mut answer = self.fly(hosted, FlightKey::Init(version), init, init, self.wait_for(init)).await?;
        answer["id"] = id;
        Ok(answer)
    }

    /// The answer to one of MCP's own lists for a virtual session whose
    /// harness opened it with `init`: kept (by its version, method and
    /// cursor), or asked now by one discovery shared with everyone asking
    /// the same at once, kept only when it is a result; never asked as the
    /// session opens. Under the harness's own id.
    ///
    /// A later page's cursor may be one an earlier discovery session gave
    /// (kept, its session gone since): a server whose cursors hold only
    /// within one process answers such a page with an error, never kept.
    async fn discover_list(&self, hosted: &Arc<Hosted>, init: &Value, message: &Value) -> Result<Value, String> {
        let id = message.get("id").cloned().unwrap_or(Value::Null);
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default().to_owned();
        let at: ListAt = (protocol_version(init), method, message.pointer("/params/cursor").filter(|cursor| !cursor.is_null()).map(Value::to_string));
        match self.kept_list(hosted, &at) {
            Some(Kept::Fresh(result)) => return Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
            Some(Kept::Stale(result)) => {
                let (version, method, cursor) = at;
                self.refresh_behind(hosted, FlightKey::List(version, method, cursor), init, message);
                return Ok(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
            }
            None => {}
        }
        let (version, method, cursor) = at;
        let mut answer = self.fly(hosted, FlightKey::List(version, method, cursor), init, message, self.wait_for(message)).await?;
        answer["id"] = id;
        Ok(answer)
    }

    /// The outcome of the discovery `key` of `hosted`'s server, shared:
    /// one under way is joined, else one is started on a task of its own
    /// ([`Self::flight`]). Each waiter waits `wait` and a grace
    /// ([`flight_wait`]) at most, so the discovery's own handshake time
    /// runs out first (its time-out kept and said to every waiter at once),
    /// and is let go at once by its call's cancel (its future dropped); the
    /// discovery itself stops (its session ended, its room let go) once
    /// nobody waits on it. An error reaches only those who waited on it,
    /// never kept.
    async fn fly(&self, hosted: &Arc<Hosted>, key: FlightKey, init: &Value, ask: &Value, wait: Duration) -> Result<Value, String> {
        let deadline = tokio::time::Instant::now() + flight_wait(wait);
        loop {
            let Some(mut outcome) = self.join_flight(hosted, &key, init, ask) else {
                // No task can be made (a host never made shared): asked here.
                return tokio::time::timeout_at(deadline, self.flight(hosted, &key, init.clone(), ask.clone(), Instant::now())).await.unwrap_or_else(|_| Err(TOO_SLOW.to_owned()));
            };
            // Its outcome copied out at once: nothing of the channel is held
            // across a wait.
            let seen: Result<Option<Outcome>, ()> = match tokio::time::timeout_at(deadline, outcome.wait_for(Option::is_some)).await {
                Err(_) => Err(()),
                Ok(Ok(seen)) => Ok(Some(seen.clone())),
                Ok(Err(_)) => Ok(None),
            };
            match seen {
                Err(()) => return Err(TOO_SLOW.to_owned()),
                Ok(Some(ended)) => return ended.unwrap_or_else(|| Err(ENDED.to_owned())),
                // It stopped with no outcome as this one joined: asked again.
                Ok(None) => tokio::task::yield_now().await,
            }
        }
    }

    /// A share of the discovery `key` of `hosted`'s server: the one under
    /// way, or a new one started on a task of its own, which stops once
    /// nobody waits on it and is forgotten as it ends. None where this host
    /// is not shared (no task can hold it).
    fn join_flight(&self, hosted: &Arc<Hosted>, key: &FlightKey, init: &Value, ask: &Value) -> Option<tokio::sync::watch::Receiver<Outcome>> {
        self.share_flight(hosted, key, init, ask).map(|(outcome, _)| outcome)
    }

    /// [`Self::join_flight`], and whether it was started now (else found
    /// under way).
    fn share_flight(&self, hosted: &Arc<Hosted>, key: &FlightKey, init: &Value, ask: &Value) -> Option<(tokio::sync::watch::Receiver<Outcome>, bool)> {
        let me = self.me.get().and_then(Weak::upgrade)?;
        let id: FlightId = (hosted.spec.id.clone(), hosted.print.clone(), key.clone());
        let mut flights = self.flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(under_way) = flights.get(&id) {
            return Some((under_way.subscribe(), false));
        }
        let (told, outcome) = tokio::sync::watch::channel::<Outcome>(None);
        let told = Arc::new(told);
        flights.insert(id.clone(), told.clone());
        drop(flights);
        let (hosted, key, init, ask) = (hosted.clone(), key.clone(), init.clone(), ask.clone());
        // Its time from now: a wait for its version's making included.
        let at = Instant::now();
        // Forgotten however it ends: answered, stopped, panicked, or its
        // task dropped before it ever ran (the guard moved into it).
        let guard = FlightGuard { host: me, id, told };
        tokio::spawn(async move {
            let ended = tokio::select! {
                ended = guard.host.flight(&hosted, &key, init, ask, at) => Some(ended),
                // Nobody waits on it now: it stops, and what it started ends.
                () = guard.told.closed() => None,
            };
            if let Some(ended) = ended {
                guard.told.send_replace(Some(ended));
            }
        });
        Some((outcome, true))
    }

    /// One discovery of `hosted`'s server: its answer to the harness's
    /// `init` (a warm discovery session's of the same version, else a new
    /// one's), or one list asked of its discovery session, kept when it is
    /// a result and none of its lists were forgotten meanwhile. `at`: when
    /// it started, its discovery session's handshake time counted from then
    /// ([`Self::ensure_probe`]).
    async fn flight(&self, hosted: &Arc<Hosted>, key: &FlightKey, init: Value, ask: Value, at: Instant) -> Result<Value, String> {
        match key {
            FlightKey::Init(version) => match self.ensure_probe(hosted, &init, version, at).await? {
                Probed::Ready(pinned) => {
                    let answer = pinned.0.init_answer.clone();
                    drop(pinned);
                    if let Some(result) = answer.get("result").cloned() {
                        self.keep_said(hosted, |found, _| {
                            found.inits.insert(version.clone(), (result, Instant::now()));
                        });
                    }
                    Ok(answer)
                }
                Probed::Refused(answer) => {
                    self.forget_refused(hosted, version, &answer);
                    Ok(answer)
                }
            },
            FlightKey::List(version, method, cursor) => {
                let probe = match self.ensure_probe(hosted, &init, version, at).await? {
                    Probed::Ready(pinned) => pinned,
                    Probed::Refused(answer) => {
                        self.forget_refused(hosted, version, &answer);
                        return Ok(answer);
                    }
                };
                let asked_at = self.list_gen(&hosted.spec.id);
                let mut ask = ask;
                // Its own ids, numbers as a harness's mostly are.
                ask["id"] = json!(probe.0.next.fetch_add(1, Ordering::Relaxed));
                let said = self.forward(&probe.0.session, hosted, ask).await?.unwrap_or(Value::Null);
                if let Some(result) = said.get("result").filter(|_| said.get("error").is_none()).cloned() {
                    let at: ListAt = (version.clone(), method.clone(), cursor.clone());
                    // Kept only if none of its lists were forgotten since it
                    // was asked: checked and kept in one hold.
                    self.keep_said(hosted, |found, list_gens| {
                        if list_gens.get(&hosted.spec.id).copied().unwrap_or_default() != asked_at {
                            return;
                        }
                        // Full: the oldest goes to make room.
                        if !found.lists.contains_key(&at)
                            && found.lists.len() >= DISCOVERY_LISTS_MOST
                            && let Some(oldest) = found.lists.iter().min_by_key(|(_, (_, said))| *said).map(|(at, _)| at.clone())
                        {
                            found.lists.remove(&oldest);
                        }
                        found.lists.insert(at, (result, Instant::now()));
                    });
                }
                Ok(said)
            }
        }
    }

    /// `hosted`'s discovery session opened with `version`, held: the warm
    /// one (found at once, never behind another version's making), or (one
    /// made at a time per server and version) a new one in place of any,
    /// said the harness's `init` and `notifications/initialized`, what it
    /// said to `initialize` kept; else its answer (an error), nothing kept.
    /// Only its making is one at a time: lists are asked of it at once.
    /// Its handshake time counts from `at` (its flight's start), a wait for
    /// another making of its version included, so it runs out before its
    /// waiters' own ([`flight_wait`]): one that runs out while waiting is
    /// [`TOO_SLOW`], kept as a time-out.
    async fn ensure_probe(&self, hosted: &Arc<Hosted>, init: &Value, version: &str, at: Instant) -> Result<Probed, String> {
        let key: ProbeKey = (hosted.spec.id.clone(), version.to_owned());
        if let Some(pinned) = self.table().warm_probe(&key, &hosted.print) {
            return Ok(Probed::Ready(pinned));
        }
        let mut said = init.clone();
        said["id"] = json!(1);
        let budget = self.wait_for(&said);
        let one = self.probing(&key);
        let Ok(_one) = tokio::time::timeout(budget.saturating_sub(at.elapsed()), one.lock()).await else {
            self.note_init(hosted, Phase::Probe, at.elapsed(), InitEnd::TimedOut);
            return Err(TOO_SLOW.to_owned());
        };
        if let Some(pinned) = self.table().warm_probe(&key, &hosted.print) {
            return Ok(Probed::Ready(pinned));
        }
        let quiet: Notices = Arc::new(|_| {});
        let (starting, answer) = self.start_live(hosted, Phase::Probe, None, said, quiet, at).await?;
        let Some(result) = answer.get("result").filter(|_| answer.get("error").is_none()).cloned() else { return Ok(Probed::Refused(answer)) };
        if let Some(session) = starting.session.clone() {
            self.forward(&session, hosted, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await?;
        }
        self.keep_said(hosted, |found, _| {
            found.inits.insert(version.to_owned(), (result, Instant::now()));
        });
        let pinned = self.keep_probe(key, starting, answer).ok_or_else(|| MCP_SESSION_GONE.to_owned())?;
        Ok(Probed::Ready(pinned))
    }

    /// A new live session of `hosted`'s server, its process (or bridge)
    /// started, its server's own messages to `notices`, a process told
    /// `owner`, the thread whose session it is ([`THREAD_ID_ENV`]). An
    /// Integration's server is prepared off Tokio first, waited on
    /// `prepare_wait` at most ([`prepare_integration`]); on Windows, its
    /// place in the OS's sandbox is waited for in what is left of it
    /// ([`start_held_integration`]).
    async fn spawn(&self, hosted: &Hosted, owner: Option<&ThreadId>, notices: Notices, phase: Phase, prepare_wait: Duration) -> Result<Arc<Session>, String> {
        let discovery = matches!(phase, Phase::Probe | Phase::Poll);
        #[cfg(windows)]
        let began = Instant::now();
        let (to_server, lines) = mpsc::channel::<String>(TO_SERVER);
        let session = Session::new(hosted.spec.id.clone(), hosted.print.clone(), to_server, self.me.get().cloned().unwrap_or_default(), discovery);
        let weak = Arc::downgrade(&session);
        let tasks = match (&hosted.spec.integration, &hosted.spec.transport) {
            // An Integration's server: as the integration runs, never from
            // its transport.
            (Some(run), _) => {
                let data = self.data().ok_or_else(|| NO_DATA.to_owned())?;
                // Nothing of it is prepared, no folder made, meanwhile.
                if self.signing_out(&hosted.spec) {
                    return Err(SIGNING_OUT.to_owned());
                }
                let (runner, prepared) = prepare_integration(run, &data, prepare_wait).await?;
                // Asked for before its sign-out began, or by the host itself.
                if self.signing_out(&hosted.spec) {
                    return Err(SIGNING_OUT.to_owned());
                }
                #[cfg(windows)]
                let tasks = if prepared.confined() {
                    // No place for it: an idle session gives way, as for the
                    // host's own most ([`Self::reserve`]).
                    if prepared.place_free() == Some(false) {
                        self.end_idle_placed(phase == Phase::Poll);
                    }
                    start_held_integration(run, runner, prepared, owner, lines, weak, notices, prepare_wait.saturating_sub(began.elapsed())).await?
                } else {
                    start_integration(run, runner, prepared, owner, lines, weak, notices)?
                };
                #[cfg(not(windows))]
                let tasks = start_integration(run, runner, prepared, owner, lines, weak, notices)?;
                tasks
            }
            (None, McpTransport::Stdio { command, args, cwd, env }) => start_stdio(command, args, cwd.as_deref(), env, &hosted.spec.secrets, owner, lines, weak, notices)?,
            (None, McpTransport::Http { url, headers }) => {
                // No stderr to wait for.
                session.stderr.finish();
                start_http(url, headers, &hosted.spec.secrets, lines, weak, notices)?
            }
        };
        *session.tasks.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = tasks;
        Ok(session)
    }

    /// How long `message`'s answers are waited for: an `initialize`
    /// handshake [`MCP_PROXY_INIT_TIMEOUT_MS`] (a server stuck starting is
    /// told apart fast, well inside a harness's own watchdogs), anything
    /// else [`MCP_PROXY_CALL_TIMEOUT_MS`].
    fn wait_for(&self, message: &Value) -> Duration {
        let (set, default) = if pill_proto::is_mcp_init_request(message) { (&self.init_wait_ms, MCP_PROXY_INIT_TIMEOUT_MS) } else { (&self.call_wait_ms, MCP_PROXY_CALL_TIMEOUT_MS) };
        Duration::from_millis(match set.load(Ordering::Relaxed) {
            0 => default,
            ms => ms,
        })
    }

    /// Tests only: how long an `initialize` and any other request are
    /// waited for, in milliseconds.
    #[cfg(test)]
    fn set_waits(&self, init_ms: u64, call_ms: u64) {
        self.init_wait_ms.store(init_ms, Ordering::Relaxed);
        self.call_wait_ms.store(call_ms, Ordering::Relaxed);
    }

    /// When an `initialize` is slow enough to be said in the log
    /// ([`InitHealthLimits`]; tests make them short).
    pub fn set_init_health_limits(&self, limits: InitHealthLimits) {
        *self.health_limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = limits;
    }

    /// How each server's `initialize`s went: their last times, their 95th
    /// percentile, how many timed out or failed, and how often it was said
    /// to be slow.
    pub fn init_health(&self) -> HashMap<McpServerId, InitHealth> {
        self.health.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().map(|(server, track)| (server.clone(), track.said.clone())).collect()
    }

    /// An `initialize` said to `hosted`'s server, kept: past a limit (one
    /// this slow, a 95th percentile this slow, a time-out), said in the log
    /// once a cooldown, with no secret, address or command of it.
    fn note_init(&self, hosted: &Hosted, phase: Phase, elapsed: Duration, end: InitEnd) {
        let limits = *self.health_limits.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let said = {
            let mut health = self.health.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let track = health.entry(hosted.spec.id.clone()).or_default();
            track.said.server_name.clone_from(&hosted.spec.name);
            // A failure (often at once: a command not found) is counted,
            // never taken as how long the server takes to say hello.
            if end != InitEnd::Failed {
                if track.window.len() >= INIT_HEALTH_WINDOW {
                    track.window.pop_front();
                }
                track.window.push_back(elapsed);
            }
            let p95 = if track.window.len() >= INIT_HEALTH_SAMPLES_LEAST { percentile_95(&track.window) } else { Duration::ZERO };
            track.said.samples = track.window.len();
            track.said.last_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX);
            track.said.p95_ms = u64::try_from(p95.as_millis()).unwrap_or(u64::MAX);
            let timed_out = end == InitEnd::TimedOut;
            let failed = end == InitEnd::Failed;
            track.said.timeouts += u64::from(timed_out);
            track.said.failures += u64::from(failed);
            let slow = timed_out || elapsed >= limits.single || (track.window.len() >= INIT_HEALTH_SAMPLES_LEAST && p95 >= limits.p95);
            if !slow {
                None
            } else if track.last_alert.is_some_and(|at| at.elapsed() < limits.cooldown) {
                track.said.suppressed += 1;
                None
            } else {
                track.last_alert = Some(Instant::now());
                track.said.alerts += 1;
                Some((track.said.p95_ms, track.said.samples, timed_out, failed))
            }
        };
        if let Some((p95_ms, samples, timed_out, failed)) = said {
            let (live_sessions, virtual_sessions) = {
                let table = self.table();
                (table.running(), table.virtuals.len())
            };
            tracing::warn!(
                server_id = %hosted.spec.id,
                server_name = %hosted.spec.name,
                phase = phase.name(),
                elapsed_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
                p95_ms,
                samples,
                timed_out,
                failed,
                live_sessions,
                virtual_sessions,
                "an MCP server is slow to initialize"
            );
        }
    }

    /// Tries `server` as the hub asked (`mcp_server.test`): `initialize`,
    /// then every page of `tools/list`, in a live session of its own (never
    /// what was kept of it) ended at once. Its words never carry the
    /// server's address or secrets.
    pub async fn test(&self, id: String, server: McpServerId) -> McpTestResult {
        let result = |status: McpServerStatus, tool_count: Option<u32>, error: Option<String>| McpTestResult { id: id.clone(), server: server.clone(), status, tool_count, error };
        let Some(hosted) = self.hosted(&server) else {
            return result(McpServerStatus::Error, None, Some("the hub has not sent this machine this server, or it is off".into()));
        };
        let n = self.tests.fetch_add(1, Ordering::Relaxed);
        let Ok(thread) = ThreadId::parse(TEST_THREAD) else {
            return result(McpServerStatus::Error, None, Some("the test could not be made".into()));
        };
        let key: Key = (thread, server.clone(), format!("pill-test-{n}-{}", uuid::Uuid::new_v4().simple()));
        let quiet: Notices = Arc::new(|_| {});
        let tried = tokio::time::timeout(TEST_WAIT, self.try_server(&key, &hosted, quiet)).await;
        self.close(&key.0, &key.1, Some(&key.2));
        match tried {
            Ok(Ok(tools)) => result(McpServerStatus::Ok, Some(tools), None),
            Ok(Err(why)) => result(McpServerStatus::Error, None, Some(redact(&why, &hosted.spec))),
            Err(_) => result(McpServerStatus::Error, None, Some("the server did not answer `initialize` and `tools/list` in time".into())),
        }
    }

    /// `session`, the triggers' own with `server`, begins to start: kept
    /// where it is ended from ([`Self::first_before_polls`]). False, and not
    /// kept, where another of the server's is starting or live already, or
    /// where the server changed, or its profile signed in or out, since it
    /// was asked for: one kept is ended from there then
    /// ([`Self::evict_stale`], the same order).
    fn poll_starts(&self, server: &McpServerId, session: &Arc<Session>) -> bool {
        let catalog = self.catalog();
        let mut table = self.table();
        if table.others_of(server) || catalog.get(server).is_none_or(|now| now.print != session.print) {
            return false;
        }
        table.polls_starting.insert(server.clone(), Arc::downgrade(session));
        true
    }

    /// Every session of `server`'s but the triggers' own goes first: theirs
    /// ends now, started or still starting, and none is started until what
    /// comes back is let go.
    fn first_before_polls(&self, server: &McpServerId) -> StartingHere<'_> {
        let ended = {
            let mut table = self.table();
            *table.starting.entry(server.clone()).or_default() += 1;
            let starting = table.polls_starting.remove(server).and_then(|session| session.upgrade());
            table.polls.remove(server).map(|poll| poll.session.clone()).into_iter().chain(starting).collect::<Vec<_>>()
        };
        for session in ended {
            session.end();
        }
        StartingHere { host: self, server: server.clone() }
    }

    /// Ends the triggers' own sessions idle for `idle`, or whose server
    /// ended. Says how many.
    pub fn reap_polls(&self, idle: Duration) -> usize {
        let ended: Vec<Arc<PollSession>> = {
            let mut table = self.table();
            let gone: Vec<McpServerId> = table.polls.iter().filter(|(_, p)| !p.session.alive() || (!p.session.busy() && p.session.idle_for() >= idle)).map(|(id, _)| id.clone()).collect();
            gone.into_iter().filter_map(|id| table.polls.remove(&id)).collect()
        };
        for poll in &ended {
            poll.session.end();
        }
        ended.len()
    }

    /// One call of `call`'s tool with `args`, for a trigger of the
    /// integration whose server runs as `run`: a server the hub has this
    /// machine host, as it hosts it (its profile, its secrets, its sandbox),
    /// never another. On a session a harness has live, else the triggers'
    /// own; the tool held first to what its server lists
    /// ([`check_polled_tool`]). A harness's session is only borrowed: it goes
    /// idle, is swept and gives way as if nothing polled it. A session that
    /// ends under the call because it was a harness's, because another of
    /// the server started, or because its profile signed in or out, is no
    /// failure: the call is made once more, on what there is then. Nothing
    /// is started while the profile is being signed out
    /// ([`McpHost::over_sign_out`]).
    pub async fn poll_tool(&self, run: &IntegrationRunSpec, call: &McpPollRun, args: serde_json::Map<String, Value>) -> Result<Polled, PollRefusal> {
        let hosted_now = || self.catalog().values().find(|hosted| hosted.spec.integration.as_ref() == Some(run)).cloned().ok_or_else(|| PollRefusal::ours(NOT_HOSTED));
        let mut again = true;
        // When it began to wait for a session, however often what it waits
        // for changes.
        let mut since = None;
        loop {
            // As it is hosted now, each time: its profile's sign-in, or the
            // hub's word, may have changed it meanwhile.
            self.over_sign_out(&hosted_now()?.spec.id, POLL_YIELD_MOST).await.map_err(PollRefusal::ours)?;
            let hosted = hosted_now()?;
            let mut given_way = false;
            let asked = async {
                let Some((polling, own)) = self.poll_session(&hosted, run, *since.get_or_insert_with(Instant::now)).await? else { return Ok(None) };
                let session = &polling.0;
                let asked = async {
                    self.check_polled(&hosted, session, call).await?;
                    self.ask_polled(&hosted, session, "tools/call", json!({ "name": call.tool_name, "arguments": args }), Duration::from_millis(pill_proto::TRIGGER_POLL_TIMEOUT_MS)).await
                }
                .await;
                given_way = asked.is_err() && !session.alive() && (!own || self.others_of(&hosted.spec.id));
                asked.map(|result| Some(Polled { result, scrub: session.scrub.get().cloned() }))
            }
            .await;
            match asked {
                // It changed as it waited, with nothing asked: read again.
                Ok(None) => {}
                Err(_) if again && (given_way || self.moved_on(&hosted)) => (again, since) = (false, None),
                Err(why) => return Err(why),
                Ok(Some(polled)) => return Ok(polled),
            }
        }
    }

    /// [`Table::others_of`], as it is now.
    fn others_of(&self, server: &McpServerId) -> bool {
        self.table().others_of(server)
    }

    /// Whether `hosted` is no longer its server as hosted now: the hub
    /// changed it or took it away, its program was installed anew, or its
    /// profile signed in or out.
    fn moved_on(&self, hosted: &Hosted) -> bool {
        self.hosted(&hosted.spec.id).is_none_or(|now| now.print != hosted.print)
    }

    /// The session a poll of `hosted` goes on: a harness's live one, else the
    /// triggers' own, started where there is none and nobody else's is
    /// starting. With it, whether it is the triggers' own. Waited for from
    /// `since`, [`POLL_YIELD_MOST`] at most: while another of the server's
    /// starts, or while this host has no room but a harness's. None where
    /// `hosted` moved on meanwhile ([`Self::moved_on`]): what is live now is
    /// of what it is now, and its caller reads that.
    async fn poll_session(&self, hosted: &Arc<Hosted>, run: &IntegrationRunSpec, since: Instant) -> Result<Option<(Polling, bool)>, PollRefusal> {
        let server = &hosted.spec.id;
        let one = self.probing(&(server.clone(), Phase::Poll.name().to_owned()));
        let _one = one.lock().await;
        loop {
            if self.moved_on(hosted) {
                return Ok(None);
            }
            let secrets = self.data().and_then(|data| secrets_stamp(&data, run));
            let (found, stale, waits) = {
                let mut table = self.table();
                let usable = |session: &Session| session.alive() && session.print == hosted.print;
                let live = table.live.iter().find(|(key, session)| key.1 == *server && usable(session)).map(|(_, session)| Polling::new(session.clone()));
                let kept = table.polls.get(server).filter(|poll| usable(&poll.session) && poll.secrets == secrets).map(|poll| Polling::new(poll.session.clone()));
                let stale = if kept.is_none() { table.polls.remove(server) } else { None };
                (live.map(|session| (session, false)).or(kept.map(|session| (session, true))), stale, table.starting.contains_key(server))
            };
            if let Some(stale) = stale {
                stale.session.end();
            }
            if found.is_some() {
                return Ok(found);
            }
            let mut waits_on = TOO_SLOW;
            if !waits {
                match self.start_poll_session(hosted, secrets).await {
                    Ok(Some(session)) => {
                        self.start_sweeping();
                        return Ok(Some((session, true)));
                    }
                    Ok(None) => {}
                    // Every room is a harness's: it waits for one.
                    Err(why) if why.whole() == TOO_MANY => waits_on = TOO_MANY,
                    Err(why) => return Err(why),
                }
            }
            if since.elapsed() >= POLL_YIELD_MOST {
                return Err(PollRefusal::ours(waits_on));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The triggers' own session with `hosted`, started and kept; none where
    /// another of its server's began meanwhile, which goes first.
    async fn start_poll_session(&self, hosted: &Arc<Hosted>, secrets: Option<(std::time::SystemTime, u64)>) -> Result<Option<Polling>, PollRefusal> {
        let server = &hosted.spec.id;
        let init = json!({ "jsonrpc": "2.0", "id": "pill-poll-open", "method": "initialize", "params": { "protocolVersion": TEST_VERSION, "capabilities": {}, "clientInfo": { "name": "pill-trigger", "version": "1" } } });
        let quiet: Notices = Arc::new(|_| {});
        let (mut starting, answer) = match self.start_live(hosted, Phase::Poll, None, init, quiet, Instant::now()).await {
            // Ended for another of its server's, not failed.
            Err(_) if self.others_of(server) => return Ok(None),
            // Never run, it said nothing.
            Err(Unstarted { why, ran: false }) => return Err(PollRefusal::ours(why)),
            Err(Unstarted { why, .. }) => return Err(unpolled(why, "this MCP server did not start")),
            Ok(started) => started,
        };
        if !succeeded(&answer) {
            return Err(match answer.get("error") {
                Some(error) => PollRefusal::theirs(redact(&format!("`initialize` failed: {}", rpc_error(error)), &hosted.spec), "`initialize` failed"),
                None => PollRefusal::ours(ENDED),
            });
        }
        let Some(session) = starting.session.clone() else { return Err(PollRefusal::ours(ENDED)) };
        match self.forward(&session, hosted, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).await {
            Err(_) if self.others_of(server) => return Ok(None),
            said => said.map_err(|why| unpolled(why, "this MCP server did not start"))?,
        };
        // `catalog`, then `table`, as everywhere.
        let catalog = self.catalog();
        let mut table = self.table();
        if !catalog.get(server).is_some_and(|now| now.print == hosted.print) {
            return Err(PollRefusal::ours(NOT_HOSTED));
        }
        if table.others_of(server) {
            return Ok(None);
        }
        starting.session = None;
        starting.slot.held = false;
        table.reserved = table.reserved.saturating_sub(1);
        table.polls_starting.remove(server);
        table.polls.insert(server.clone(), Arc::new(PollSession { session: session.clone(), secrets }));
        Ok(Some(Polling::new(session)))
    }

    /// The tool a trigger polls, held to what its server lists in this very
    /// session, before its first call in it and again once the server says
    /// its lists changed. A server that lists more than
    /// [`POLL_TOOL_PAGES_MOST`] pages, [`POLL_TOOLS_MOST`] tools or [`POLL_TOOLS_BYTES_MOST`] bytes of them has none polled: what
    /// is past either might list the tool again as something else.
    async fn check_polled(&self, hosted: &Hosted, session: &Arc<Session>, call: &McpPollRun) -> Result<(), PollRefusal> {
        let known = (call.tool_name.clone(), call.named_read_only);
        // Read before the list is asked for: one said to have changed since
        // is not kept as checked.
        let listed_at = self.list_gen(&hosted.spec.id);
        {
            let checked = session.checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if checked.0 == listed_at && checked.1.contains(&known) {
                return Ok(());
            }
        }
        let mut tools: Vec<Value> = Vec::new();
        let mut bytes = 0usize;
        let mut cursor: Option<Value> = None;
        for _ in 0..POLL_TOOL_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let mut listed = self.ask_polled(hosted, session, "tools/list", params, Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS)).await?;
            for tool in listed.get_mut("tools").and_then(Value::as_array_mut).map(std::mem::take).unwrap_or_default() {
                bytes = bytes.saturating_add(serde_json::to_vec(&tool).map_or(usize::MAX, |written| written.len()));
                if tools.len() >= POLL_TOOLS_MOST || bytes > POLL_TOOLS_BYTES_MOST {
                    return Err(PollRefusal::ours(TOO_MANY_TOOLS));
                }
                tools.push(tool);
            }
            // Some servers end a list with an empty one.
            cursor = listed.get("nextCursor").filter(|c| !c.is_null() && c.as_str() != Some("")).cloned();
            if cursor.is_none() {
                break;
            }
        }
        if cursor.is_some() {
            return Err(PollRefusal::ours(TOO_MANY_TOOLS));
        }
        check_polled_tool(call, &tools).map_err(PollRefusal::ours)?;
        let mut checked = session.checked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if checked.0 != listed_at {
            *checked = (listed_at, HashSet::new());
        }
        checked.1.insert(known);
        Ok(())
    }

    /// One request of a poll's, under an id no harness gives, and its result.
    async fn ask_polled(&self, hosted: &Hosted, session: &Arc<Session>, method: &str, params: Value, wait: Duration) -> Result<Value, PollRefusal> {
        let id = format!("{POLL_ID}{}", self.poll_messages.fetch_add(1, Ordering::Relaxed));
        let answer = self.forward_within(session, hosted, json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }), wait, true).await.map_err(|why| unpolled(why, &format!("`{method}` failed")))?.unwrap_or(Value::Null);
        match answer.get("error") {
            // Put there by this host, in place of its answer.
            Some(error) if error.get("message").and_then(Value::as_str) == Some(ASKED_THE_PERSON) => Err(PollRefusal::ours(ASKED_THE_PERSON)),
            Some(error) => Err(PollRefusal::theirs(redact(&format!("`{method}` failed: {}", rpc_error(error)), &hosted.spec), &format!("`{method}` failed"))),
            None => answer.get("result").cloned().ok_or_else(|| PollRefusal::ours(ENDED)),
        }
    }

    async fn try_server(&self, key: &Key, hosted: &Arc<Hosted>, quiet: Notices) -> Result<u32, String> {
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": TEST_VERSION, "capabilities": {}, "clientInfo": { "name": "pill-hub-test", "version": "1" } } });
        let said = self.open_direct(key, hosted, init, quiet.clone(), None).await?.unwrap_or(Value::Null);
        if let Some(error) = said.get("error") {
            return Err(format!("`initialize` failed: {}", rpc_error(error)));
        }
        self.call(key.clone(), None, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), quiet.clone()).await?;
        let mut count: u64 = 0;
        let mut cursor: Option<Value> = None;
        for page in 0..TEST_PAGES_MOST {
            let params = cursor.as_ref().map_or_else(|| json!({}), |cursor| json!({ "cursor": cursor }));
            let listed = self.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 2 + page, "method": "tools/list", "params": params }), quiet.clone()).await?.unwrap_or(Value::Null);
            if let Some(error) = listed.get("error") {
                return Err(format!("`tools/list` failed: {}", rpc_error(error)));
            }
            let result = listed.get("result").ok_or("`tools/list` gave no result")?;
            count += result.get("tools").and_then(Value::as_array).map_or(0, |tools| tools.len() as u64);
            cursor = result.get("nextCursor").filter(|c| !c.is_null()).cloned();
            if cursor.is_none() {
                break;
            }
        }
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }
}

/// What was kept of a server's answer, by its age ([`McpHost::kept_as`]).
enum Kept {
    /// Within [`DISCOVERY_CACHE_TTL`]: answered.
    Fresh(Value),
    /// Past it, within [`DISCOVERY_STALE_MOST`]: answered, and asked again
    /// behind it ([`McpHost::refresh_behind`]).
    Stale(Value),
}

/// What a server's discovery session came to: warm, held (its answer to
/// `initialize` on it); or a new one's answer alone (an error), nothing
/// kept.
enum Probed {
    Ready(Pinned),
    Refused(Value),
}

/// How long one waiting on a discovery whose own time is `wait` waits:
/// `wait` and a grace ([`FLIGHT_WAIT_GRACE`], never more than `wait`).
fn flight_wait(wait: Duration) -> Duration {
    wait.saturating_add(wait.min(FLIGHT_WAIT_GRACE))
}

/// A discovery under way, forgotten from its host's flights as it is
/// dropped (answered, stopped, or its task panicked): only its own, never
/// one started in its place. One its task panicked under tells its waiters
/// [`ENDED`] first, so they are answered at once rather than asking again.
struct FlightGuard {
    host: Arc<McpHost>,
    id: FlightId,
    told: Arc<tokio::sync::watch::Sender<Outcome>>,
}

impl Drop for FlightGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.told.send_replace(Some(Err(ENDED.to_owned())));
        }
        let mut flights = self.host.flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if flights.get(&self.id).is_some_and(|held| Arc::ptr_eq(held, &self.told)) {
            flights.remove(&self.id);
        }
    }
}

/// The protocol version a harness's `initialize` asks for.
fn protocol_version(init: &Value) -> String {
    init.pointer("/params/protocolVersion").and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// A live session's room, taken ([`McpHost::reserve`]): let go as it is
/// dropped, unless it was kept.
struct Slot<'a> {
    host: &'a McpHost,
    held: bool,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if self.held {
            let mut table = self.host.table();
            table.reserved = table.reserved.saturating_sub(1);
        }
    }
}

/// A live session started and not yet kept: ended, its process with it,
/// and its room let go, as it is dropped (its `initialize` timed out,
/// answered an error, its call cancelled or dropped).
struct Starting<'a> {
    session: Option<Arc<Session>>,
    slot: Slot<'a>,
    /// Held until it is kept: no trigger's own session of its server starts
    /// before ([`McpHost::first_before_polls`]).
    _first: Option<StartingHere<'a>>,
}

impl Starting<'_> {
    /// Whether its session is of `server` as `catalog` hosts it now: not
    /// one started before the server changed or its profile signed in or
    /// out ([`McpHost::stamped`]).
    fn is_of(&self, catalog: &HashMap<McpServerId, Arc<Hosted>>, server: &McpServerId) -> bool {
        self.session.as_ref().is_some_and(|session| catalog.get(server).is_some_and(|hosted| hosted.print == session.print))
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            session.end();
        }
    }
}

/// One less, as it is dropped.
struct Counted<'a>(&'a AtomicUsize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A call that may be stopped ([`McpHost::hold_call`]), its hold let go
/// as it is dropped, run or not (only its own: another call may have taken
/// its id since).
pub struct HeldCall {
    calls: Arc<Calls>,
    call_id: String,
    number: u64,
    over: Arc<AtomicBool>,
    told: oneshot::Receiver<Stop>,
}

impl HeldCall {
    /// Once it is stopped, and why.
    async fn stopped(&mut self) -> Stop {
        match (&mut self.told).await {
            Ok(why) => why,
            // Its hold was taken by another call under its id: only its
            // answer ends it.
            Err(_) => std::future::pending().await,
        }
    }
}

impl Drop for HeldCall {
    fn drop(&mut self) {
        let mut calls = self.calls.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if calls.get(&self.call_id).is_some_and(|held| held.number == self.number) {
            calls.remove(&self.call_id);
        }
    }
}

/// What a message waits on in its session, let go as it is dropped.
struct Waiters {
    session: Arc<Session>,
    ids: Vec<String>,
    /// A poll's, once sent: it stays a while, waited for by no one, for its
    /// server to answer it ([`Waiter::poll`]).
    stay: bool,
}

impl Drop for Waiters {
    fn drop(&mut self) {
        let mut waiting = self.session.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.stay {
            for id in &self.ids {
                if let Some(waiter) = waiting.get_mut(id) {
                    waiter.given_up = Some(Instant::now());
                }
            }
            let_go_late(&mut waiting);
            return;
        }
        for id in &self.ids {
            waiting.remove(id);
        }
    }
}

/// Whether an answer is a result, not an error.
fn succeeded(answer: &Value) -> bool {
    answer.get("result").is_some() && answer.get("error").is_none()
}

/// The id of the `initialize` request in a message (one, or a batch's).
fn init_request_id(message: &Value) -> Option<Value> {
    let is = |m: &&Value| m.get("method").and_then(Value::as_str) == Some("initialize");
    match message {
        Value::Array(items) => items.iter().find(is).and_then(pill_proto::mcp_request_id).cloned(),
        one => Some(one).filter(is).and_then(pill_proto::mcp_request_id).cloned(),
    }
}

/// Whether an answer (one, or a batch's) answers the `initialize` `id`
/// with a result.
fn init_answered(answer: &Value, id: Option<&Value>) -> bool {
    match answer {
        Value::Array(items) => items.iter().any(|item| item.get("id") == id && succeeded(item)),
        one => succeeded(one),
    }
}

/// An answer as it may leave the host: an error's words (the server's, or
/// the HTTP bridge's: an unreachable address, a certificate's name) and
/// every text its `error.data` holds, however deep, held to [`redact`].
fn redact_answer(mut answer: Value, spec: &McpHostSpec) -> Value {
    if let Some(message) = answer.pointer_mut("/error/message")
        && let Some(text) = message.as_str()
    {
        *message = Value::String(redact(text, spec));
    }
    if let Some(data) = answer.pointer_mut("/error/data") {
        redact_texts(data, spec);
    }
    answer
}

/// Every string in `value` (its object keys too) held to [`redact`].
fn redact_texts(value: &mut Value, spec: &McpHostSpec) {
    match value {
        Value::String(text) => *text = redact(text, spec),
        Value::Array(items) => items.iter_mut().for_each(|item| redact_texts(item, spec)),
        Value::Object(map) => {
            let held = std::mem::take(map);
            for (key, mut item) in held {
                redact_texts(&mut item, spec);
                map.insert(redact(&key, spec), item);
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// Every string in `value` (its object keys, and a number's text, too)
/// through an Integration's server's own scrub ([`TriggerScrub`]): a value
/// its profile keeps, its pairing link or what its output redaction finds
/// never leaves. A number with any of it in it goes whole.
fn scrub_texts(value: &mut Value, scrub: &TriggerScrub) {
    match value {
        Value::String(text) => {
            let scrubbed = scrub.scrub(text);
            if scrubbed != *text {
                *text = scrubbed;
            }
        }
        Value::Number(number) => {
            let text = number.to_string();
            if scrub.scrub(&text) != text {
                *value = Value::String(REDACTED.to_owned());
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| scrub_texts(item, scrub)),
        Value::Object(map) => {
            let held = std::mem::take(map);
            for (key, mut item) in held {
                scrub_texts(&mut item, scrub);
                map.insert(scrub.scrub(&key), item);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}

/// A JSON-RPC error's code and words.
fn rpc_error(error: &Value) -> String {
    let code = error.get("code").and_then(Value::as_i64).unwrap_or_default();
    let message = error.get("message").and_then(Value::as_str).unwrap_or("no reason given");
    format!("{message} ({code})")
}

/// Whether a message opens a session: an `initialize` request (an id that
/// is not null), alone or in a batch; never a notification of that name.
fn opens(message: &Value) -> bool {
    pill_proto::is_mcp_init_request(message)
}

/// The ids of the requests in a message (one, or a batch's).
fn request_ids(message: &Value) -> Vec<Value> {
    match message {
        Value::Array(items) => items.iter().filter_map(pill_proto::mcp_request_id).cloned().collect(),
        one => pill_proto::mcp_request_id(one).cloned().into_iter().collect(),
    }
}

/// An id as a key: its JSON text, so `1` and `"1"` are two.
fn id_key(id: &Value) -> String {
    id.to_string()
}

/// What a server says when one of its lists changed.
const LISTS_CHANGED: [&str; 3] = ["notifications/tools/list_changed", "notifications/resources/list_changed", "notifications/prompts/list_changed"];

/// One line of a server's: each answer to whoever waits on it, each other
/// message (a notification, a request of the server's own) to `notices`, but
/// for what is a poll's alone ([`Session::for_poll`]);
/// one saying a list changed forgets what its host kept of its lists and
/// goes to every virtual session of its server too.
fn take_line(session: &Session, line: &str, notices: &Notices) {
    let Ok(message) = serde_json::from_str::<Value>(line.trim()) else { return };
    let items = match message {
        Value::Array(items) => items,
        one => vec![one],
    };
    let scrub = session.scrub.get();
    for mut item in items {
        if let Some(scrub) = scrub {
            // A number it is known by stays as it is: it is ours or its
            // harness's, or what its own request is to be answered under.
            let id = item.get("id").filter(|id| id.is_number()).cloned();
            scrub_texts(&mut item, scrub);
            if let Some(id) = id {
                item["id"] = id;
            }
        }
        let answer = item.get("method").is_none() && item.get("id").is_some_and(|id| !id.is_null()) && (item.get("result").is_some() || item.get("error").is_some());
        if item.get("method").and_then(Value::as_str).is_some_and(|method| LISTS_CHANGED.contains(&method))
            && let Some(host) = session.host.upgrade()
        {
            // What was kept of its lists is no longer so, and every
            // virtual session of its server hears it.
            host.lists_changed(&session.server, &session.print, &item);
        }
        if answer {
            let waiter = session.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(&id_key(&item["id"]));
            if let Some(waiter) = waiter {
                let said = if waiter.asked { json!({ "jsonrpc": "2.0", "id": item["id"], "error": { "code": -32000, "message": ASKED_THE_PERSON } }) } else { item };
                let _ = waiter.to.send(said);
            }
        } else if session.discovery && let Some(id) = pill_proto::mcp_request_id(&item) {
            let refused = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "no client answers a discovery session's requests" } });
            let _ = session.to_server.try_send(format!("{refused}\n"));
        } else if session.for_poll(&item) {
            if let Some(id) = pill_proto::mcp_request_id(&item) {
                let declined = session.declined(&item, id);
                let _ = session.to_server.try_send(format!("{declined}\n"));
            }
        } else {
            notices(item);
        }
    }
}

/// Reads a server's lines, each at most [`MCP_PROXY_REPLY_MOST`] bytes,
/// until it ends; one longer fails whatever waits and ends the session.
async fn read_lines<R: AsyncBufRead + Unpin>(mut from: R, session: Weak<Session>, notices: Notices) {
    let mut lines = CappedLines::new(MCP_PROXY_REPLY_MOST);
    loop {
        let whole = match lines.next(&mut from).await {
            Ok(Some(whole)) => whole,
            Ok(None) | Err(_) => return end_session(&session),
        };
        let too_long = !whole;
        let line = lines.line().to_vec();
        let Some(held) = session.upgrade() else { return };
        if too_long {
            // Whoever waits is told the answer was too large: the server
            // cannot be read past it.
            let waiting: Vec<oneshot::Sender<Value>> = held.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).drain().map(|(_, waiter)| waiter.to).collect();
            for to in waiting {
                let _ = to.send(json!({ "pill_too_large": true }));
            }
            held.closed.store(true, Ordering::Release);
            return;
        }
        // No use of it by its harness, whose own request counts as it is
        // answered ([`McpHost::forward_within`]): a server may say something
        // after every poll's answer.
        held.touch();
        if let Ok(text) = std::str::from_utf8(&line) {
            take_line(&held, text, &notices);
        }
    }
}

/// Lines read one at a time, each at most `most` bytes: one longer is
/// read past and dropped, and said to be so. Safe to drop mid-line (in a
/// `select!`): what was read of a line is kept for the next call.
pub struct CappedLines {
    line: Vec<u8>,
    too_long: bool,
    delivered: bool,
    most: usize,
}

impl CappedLines {
    pub fn new(most: usize) -> CappedLines {
        CappedLines { line: Vec::new(), too_long: false, delivered: false, most }
    }

    /// The line [`Self::next`] last read whole, without its line break.
    pub fn line(&self) -> &[u8] {
        &self.line
    }

    /// The next line: `Some(true)` read whole ([`Self::line`]),
    /// `Some(false)` longer than allowed (dropped), `None` at the end.
    pub async fn next<R: AsyncBufRead + Unpin>(&mut self, from: &mut R) -> std::io::Result<Option<bool>> {
        if self.delivered {
            self.line.clear();
            self.too_long = false;
            self.delivered = false;
        }
        loop {
            let buffer = from.fill_buf().await?;
            if buffer.is_empty() {
                return Ok(None);
            }
            let (done, used) = match buffer.iter().position(|b| *b == b'\n') {
                Some(at) => (true, at),
                None => (false, buffer.len()),
            };
            if !self.too_long && self.line.len() + used <= self.most {
                self.line.extend_from_slice(&buffer[..used]);
            } else {
                self.too_long = true;
                self.line.clear();
            }
            from.consume(if done { used + 1 } else { used });
            if done {
                self.delivered = true;
                return Ok(Some(!self.too_long));
            }
        }
    }
}

fn end_session(session: &Weak<Session>) {
    if let Some(session) = session.upgrade() {
        session.closed.store(true, Ordering::Release);
        session.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
    }
}

/// A `stdio` server's process for one session: its variables and secret
/// variables set on it alone, never on a command line, then the thread that
/// owns it ([`THREAD_ID_ENV`], over any it set; unset when none does); the
/// last of its stderr kept ([`StderrTail`]), said only scrubbed.
#[allow(clippy::too_many_arguments)]
fn start_stdio(
    command: &str,
    args: &[String],
    cwd: Option<&str>,
    env: &BTreeMap<String, String>,
    secrets: &BTreeMap<String, String>,
    owner: Option<&ThreadId>,
    mut lines: mpsc::Receiver<String>,
    session: Weak<Session>,
    notices: Notices,
) -> Result<Vec<tokio::task::AbortHandle>, String> {
    use crate::process::{AsyncProcessTree, LaunchSpec, StdioSpec};
    // A process tree of its own: the server and all it starts end with the
    // session (dropped with the task that holds it).
    let mut run = LaunchSpec::new(command).args(args).envs(env).envs(secrets).stdin(StdioSpec::Piped).stdout(StdioSpec::Piped).stderr(StdioSpec::Piped);
    run = match owner {
        Some(thread) => run.env(THREAD_ID_ENV, thread.as_str()),
        None => run.env_remove(THREAD_ID_ENV),
    };
    if let Some(cwd) = cwd.map(str::trim).filter(|cwd| !cwd.is_empty()) {
        let home = std::env::var("HOME").unwrap_or_default();
        let cwd = match cwd.strip_prefix("~/") {
            Some(rest) if !home.is_empty() => format!("{home}/{rest}"),
            _ => cwd.to_owned(),
        };
        run = run.current_dir(cwd);
    }
    let mut child = crate::process::spawn_tree(run).map_err(|err| format!("the server's command did not start: {}", err.kind()))?;
    let mut stdin = child.take_async_stdin().ok().flatten().ok_or("the server's command has no stdin")?;
    let stdout = child.take_async_stdout().ok().flatten().ok_or("the server's command has no stdout")?;
    let stderr = child.take_async_stderr().ok().flatten().ok_or("the server's command has no stderr")?;
    let tail = session.upgrade().map(|held| held.stderr.clone()).ok_or_else(|| ENDED.to_owned())?;
    let errors = tokio::spawn(read_stderr(stderr, tail));
    let reader = tokio::spawn(read_lines(tokio::io::BufReader::new(stdout), session.clone(), notices));
    let writer = tokio::spawn(async move {
        // Held here: the process (and all it started) goes with this task.
        let _child = child;
        while let Some(line) = lines.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
        end_session(&session);
    });
    Ok(vec![reader.abort_handle(), errors.abort_handle(), writer.abort_handle()])
}

/// How long an Integration's server is prepared for before its session
/// fails ([`prepare_integration`]).
const PREPARE_WAIT: Duration = Duration::from_secs(10);

/// An Integration's server prepared for one session
/// (`crate::integrations::Runner::mcp_preparing`), off Tokio and waited on at
/// most `wait` ([`crate::fs_probe`]): its reads of the disk (its program's
/// first line, the folders it may run from) can be held by macOS behind a
/// privacy prompt, and never hold a worker of the node's. One not prepared
/// in time fails the session, saying why; what it prepares late is dropped,
/// and cleaned up with it, or, its profile removed since, never made.
async fn prepare_integration(run: &pill_proto::integrations_exec::IntegrationRunSpec, data: &Path, wait: Duration) -> Result<(crate::integrations::Runner, crate::integrations::McpRun), String> {
    let runner = crate::integrations::Runner::of_data(data);
    let preparing = runner.mcp_preparing(run).map_err(|why| runner.redact(&why))?;
    let key = std::path::PathBuf::from(format!("mcp-prepare/{}", run.integration_id));
    match crate::fs_probe::probe_bounded_async(&key, wait, preparing).await {
        Ok(Ok(prepared)) => Ok((runner, prepared)),
        Ok(Err(why)) => Err(runner.redact(&why)),
        Err(failed) => Err(format!("the integration's MCP server was not started: {}", crate::integrations::prepare_failed(&failed, wait))),
    }
}

/// An Integration's `stdio_mcp` server's process for one session
/// (Bridge 1): prepared as the integration's own runs are
/// (`crate::integrations::Runner::mcp_preparing`: its installed program, its
/// profile, its secrets from this machine, the OS's sandbox and its proxy
/// when `proxied`), started in its own process group, its proxy started
/// with it (one that cannot start stops it). What was prepared is held by
/// the task that holds the process, so it lives exactly as long as the
/// session, which its profile's removal ends, one no sign-out saw yet too; its
/// scrub is the session's before any line is read. It is told
/// `owner`, the thread whose session it is ([`THREAD_ID_ENV`]). The last
/// of its stderr is kept ([`StderrTail`]), said only through the same scrub
/// and this machine's folders. Every word of a failure is held to this
/// machine's folders and the scrub.
fn start_integration(
    run: &pill_proto::integrations_exec::IntegrationRunSpec,
    runner: crate::integrations::Runner,
    prepared: crate::integrations::McpRun,
    owner: Option<&ThreadId>,
    mut lines: mpsc::Receiver<String>,
    session: Weak<Session>,
    notices: Notices,
) -> Result<Vec<tokio::task::AbortHandle>, String> {
    let scrub = Arc::new(prepared.scrubber());
    let said = |why: &str| scrub.scrub(&runner.redact(why));
    let mut command = prepared.command(owner).map_err(|why| said(&why))?;
    let mut child = crate::process::with_spawn_lock(|| command.spawn()).map_err(|err| format!("the integration's MCP server did not start: {}", err.kind()))?;
    // Its whole group, killed as its holder is dropped (its session ended,
    // its task aborted): the runner starts it leading a group of its own
    // (Unix). A `stdio` server is a process tree ([`crate::process::Tree`]).
    let group = crate::connections::Ends::new(child.id());
    if let Err(why) = prepared.egress_started() {
        drop(group);
        return Err(said(&why));
    }
    tracing::debug!(integration = %run.integration_id, confined = prepared.confined(), "an integration's MCP server started for a session");
    let mut stdin = child.stdin.take().ok_or("the integration's MCP server has no stdin")?;
    let stdout = child.stdout.take().ok_or("the integration's MCP server has no stdout")?;
    let stderr = child.stderr.take().ok_or("the integration's MCP server has no stderr")?;
    let tail = scrubbed_by(&session, &scrub, &runner)?;
    let reader = tokio::spawn(read_lines(tokio::io::BufReader::new(stdout), session.clone(), notices));
    // Read to its end, so it never blocks; its last bytes kept.
    let errors = tokio::spawn(read_stderr(stderr, tail));
    // Held by the writer task: the process (and its group), its proxy, its
    // run's folder and secret files go with it, as the session ends. One
    // tuple, its fields dropped in order whether the task ran or was
    // aborted (or the runtime shut down) before its first poll: the group
    // is killed first, while its leader is held unreaped (its id no one
    // else's), then the leader (killed on drop, maybe reaped), and its
    // run's folder last of all.
    let held = (group, child, prepared);
    let writer = tokio::spawn(async move {
        let held = held;
        let writing = async {
            while let Some(line) = lines.recv().await {
                if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
        };
        tokio::select! {
            biased;
            () = held.2.removed() => {}
            () = writing => {}
        }
        end_session(&session);
    });
    Ok(vec![reader.abort_handle(), errors.abort_handle(), writer.abort_handle()])
}

/// Has `session` scrub what its server says by its integration's own
/// `scrub`, its stderr of this machine's folders besides, before any of it
/// is read: where its stderr is kept.
fn scrubbed_by(session: &Weak<Session>, scrub: &Arc<crate::integrations::TriggerScrub>, runner: &crate::integrations::Runner) -> Result<Arc<StderrTail>, String> {
    let held = session.upgrade().ok_or_else(|| ENDED.to_owned())?;
    let _ = held.scrub.set(scrub.clone());
    let longest = pill_proto::integrations_exec::scrub_forms(scrub.secrets()).iter().map(String::len).max().unwrap_or(0);
    let (own, folders) = (scrub.clone(), runner.clone());
    let _ = held.stderr.scrub.set(StderrScrub { said: Box::new(move |text, front, back| own.scrub_cut(&folders.redact(text), front, back)), longest });
    Ok(held.stderr.clone())
}

/// [`start_integration`] for a server held in an AppContainer (Windows,
/// `crate::integrations::McpRun::start_held`): offline, or with the node's
/// broker as its one way out, for which it holds a place of few for its
/// whole session. Started within `within`, a wait for that place included.
/// Ended any way at all, it is torn down whole ([`hold_session`]).
#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
async fn start_held_integration(
    run: &pill_proto::integrations_exec::IntegrationRunSpec,
    runner: crate::integrations::Runner,
    prepared: crate::integrations::McpRun,
    owner: Option<&ThreadId>,
    lines: mpsc::Receiver<String>,
    session: Weak<Session>,
    notices: Notices,
    within: Duration,
) -> Result<Vec<tokio::task::AbortHandle>, String> {
    let scrub = Arc::new(prepared.scrubber());
    let tail = scrubbed_by(&session, &scrub, &runner)?;
    let placed = prepared.place_free().is_some();
    let prepared = Arc::new(prepared);
    let crate::integrations::HeldServer { stdin, stdout, stderr, run: server } = prepared.clone().start_held(owner, within).await.map_err(|why| scrub.scrub(&runner.redact(&why)))?;
    tracing::debug!(integration = %run.integration_id, placed, "an integration's MCP server started for a session in an AppContainer");
    if let Some(held) = session.upgrade() {
        held.placed.store(placed, Ordering::Release);
    }
    // The server's own hold of what it was prepared with is the last to go.
    let removed = async move { prepared.removed().await };
    hold_session(stdin, stdout, stderr, lines, session, notices, tail, removed, async move { server.end().await })
}

/// How long the last of a server's stderr is waited for once it has closed
/// its stdout, before it is killed.
#[cfg(any(windows, test))]
const LAST_WORDS: Duration = Duration::from_millis(500);

/// A session's tasks over a server's streams, and the one that ends the
/// server: `end`, run to its end as the session is over whichever way that
/// comes (its tasks aborted, its server's stdout or stdin closed, its profile
/// `removed`), and never aborted with them: [`settled`] waits for it
/// ([`Session::tearing`]). Dropped unrun (the runtime shut down), `end` ends
/// the server as it goes.
#[cfg(any(windows, test))]
#[allow(clippy::too_many_arguments)]
fn hold_session(
    mut stdin: impl tokio::io::AsyncWrite + Unpin + Send + 'static,
    stdout: impl AsyncRead + Unpin + Send + 'static,
    stderr: impl AsyncRead + Unpin + Send + 'static,
    mut lines: mpsc::Receiver<String>,
    session: Weak<Session>,
    notices: Notices,
    tail: Arc<StderrTail>,
    removed: impl Future<Output = ()> + Send + 'static,
    end: impl Future<Output = ()> + Send + 'static,
) -> Result<Vec<tokio::task::AbortHandle>, String> {
    let held = session.upgrade().ok_or_else(|| ENDED.to_owned())?;
    // Each held by its task, run or not: gone once that is over.
    let (reading, read) = oneshot::channel::<()>();
    let (hearing, heard) = oneshot::channel::<()>();
    let (writing, written) = oneshot::channel::<()>();
    let of = session.clone();
    let reader = tokio::spawn(async move {
        let _reading = reading;
        read_lines(tokio::io::BufReader::new(stdout), of, notices).await;
    });
    // Read to its end, so it never blocks; its last bytes kept.
    let errors = tokio::spawn(async move {
        let _hearing = hearing;
        read_stderr(stderr, tail).await;
    });
    let writer = tokio::spawn(async move {
        let _writing = writing;
        while let Some(line) = lines.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                break;
            }
        }
    });
    let tearing = tokio::spawn(async move {
        tokio::select! {
            biased;
            () = removed => {}
            _ = written => {}
            // It said its last: a server that ended holds nothing longer.
            _ = read => {
                let _ = tokio::time::timeout(LAST_WORDS, heard).await;
            }
        }
        end_session(&session);
        // Its place goes with its server, torn down from here on.
        if let Some(session) = session.upgrade() {
            session.placed.store(false, Ordering::Release);
        }
        end.await;
    });
    let _ = held.tearing.set(tearing.abort_handle());
    Ok(vec![reader.abort_handle(), errors.abort_handle(), writer.abort_handle()])
}

/// An `http` server's Streamable HTTP session, through `crate::mcp_http`,
/// its headers and secret headers sent with every request.
fn start_http(url: &str, headers: &BTreeMap<String, String>, secrets: &BTreeMap<String, String>, mut lines: mpsc::Receiver<String>, session: Weak<Session>, notices: Notices) -> Result<Vec<tokio::task::AbortHandle>, String> {
    let url = crate::mcp_http::parse_url(url).map_err(|_| "the server's address cannot be used".to_owned())?;
    let mut extra = reqwest::header::HeaderMap::new();
    for (name, value) in headers.iter().chain(secrets) {
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes()).map_err(|_| "a header of the server's has no usable name".to_owned())?;
        let mut value = reqwest::header::HeaderValue::from_str(value).map_err(|_| format!("the server's header `{name}` has no usable value"))?;
        if secrets.keys().any(|secret| secret.eq_ignore_ascii_case(name.as_str())) {
            value.set_sensitive(true);
        }
        extra.insert(name, value);
    }
    let (to_bridge, bridge_in) = tokio::io::duplex(1 << 20);
    let (bridge_out, from_bridge) = tokio::io::duplex(1 << 20);
    let bridge = tokio::spawn(async move {
        let _ = crate::mcp_http::bridge_with(url, extra, tokio::io::BufReader::new(bridge_in), bridge_out).await;
    });
    let reader = tokio::spawn(read_lines(tokio::io::BufReader::new(from_bridge), session.clone(), notices));
    let writer = tokio::spawn(async move {
        let mut to_bridge = to_bridge;
        while let Some(line) = lines.recv().await {
            if to_bridge.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        end_session(&session);
    });
    Ok(vec![bridge.abort_handle(), reader.abort_handle(), writer.abort_handle()])
}

/// A server that keeps its sign-in as Microsoft 365's does, for tests of a
/// profile signed in or out: the account read from the profile's file as it
/// starts, kept in memory, and written back by every call.
#[cfg(all(test, unix))]
pub(crate) mod keeps_its_account {
    use super::*;
    use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, McpProbe, McpProbeTool, OwnerStep};

    const SERVER: &str = r#"#!/bin/sh
case "$1" in
  --logout) sleep 0.4; rm -f "$EX_ACCOUNTS"; echo "signed out"; exit 0 ;;
  --login) sleep 1.5; printf '%s ' "$2" >> "$EX_ACCOUNTS"; echo "signed in"; exit 0 ;;
esac
level=standard; [ "$1" = "--read-only" ] && level=read-only
held=$(cat "$EX_ACCOUNTS" 2>/dev/null)
while IFS= read -r line; do
  rest=${line#*\"id\":}; id=${rest%%[!0-9]*}
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"ex"}}}\n' "$id" ;;
    *'"name":"check"'*)
      : > "$EX_ACCOUNTS.checking"
      [ -n "$held" ] && { sleep 3; printf '%s' "$held" > "$EX_ACCOUNTS"; }
      ok=false; [ -n "$held" ] && ok=true
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"success\\":%s}"}]}}\n' "$id" "$ok" ;;
    *'"method":"tools/call"'*) [ -n "$held" ] && printf '%s' "$held" > "$EX_ACCOUNTS"; printf '{"jsonrpc":"2.0","id":%s,"result":{"as":"%s","level":"%s"}}\n' "$id" "$held" "$level" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"check","annotations":{"readOnlyHint":true}}]}}\n' "$id" ;;
  esac
done
"#;

    /// Its check of the sign-in: a tool's call that renews the account for
    /// three seconds, then writes it back.
    pub(crate) fn check() -> IntegrationOp {
        let mcp = McpProbe { tool: Some(McpProbeTool { name: "check".into(), arguments: Default::default() }) };
        IntegrationOp::Probe { run: run(), timeout_ms: 20_000, cleanup_args: Vec::new(), http: None, mcp: Some(mcp), expect_json: [("success".to_owned(), json!(true))].into() }
    }

    /// A run of it as profile `work` of `example`.
    fn run() -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: "ex-accounts".into(), profile_files: [("EX_ACCOUNTS".to_owned(), "ex/accounts".to_owned())].into(), ..Default::default() }
    }

    /// The server a level's sessions run, hosted as `id`.
    pub(crate) fn hosted(id: &str, read_only: bool) -> McpHostSpec {
        let prefix_args = if read_only { vec!["--read-only".to_owned()] } else { Vec::new() };
        McpHostSpec { id: id.parse().unwrap(), name: "example".into(), transport: McpTransport::Stdio { command: String::new(), args: Vec::new(), cwd: None, env: BTreeMap::new() }, secrets: BTreeMap::new(), integration: Some(IntegrationRunSpec { prefix_args, ..run() }) }
    }

    /// A node's data folder with it installed and `alice` signed in, a
    /// runner whose MCP servers are `host`'s, and the accounts' file.
    pub(crate) fn signed_in(host: &Arc<McpHost>) -> (crate::integrations::Runner, PathBuf) {
        let dir = std::env::temp_dir().join(format!("pill-mcp-host-accounts-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let data = std::fs::canonicalize(&dir).unwrap().join("data");
        host.set_data(data.clone());
        let runner = crate::integrations::Runner { mcp: Some(Arc::downgrade(host)), ..crate::integrations::Runner::of_data(&data) };
        std::fs::create_dir_all(runner.bin()).unwrap();
        let program = runner.bin().join("ex-accounts");
        crate::test_files::write_executable(&program, SERVER);
        let accounts = runner.profile_dir("example", "work").unwrap().join("ex/accounts");
        std::fs::create_dir_all(accounts.parent().unwrap()).unwrap();
        std::fs::write(&accounts, "alice ").unwrap();
        (runner, accounts)
    }

    pub(crate) fn step(words: &[&str], step: OwnerStep) -> IntegrationOp {
        IntegrationOp::OwnerStep { run: run().with_argv(words.iter().map(|w| (*w).to_owned()).collect()), step, code: None, timeout_ms: 20_000 }
    }

    pub(crate) fn live_login(session: &str, who: &str) -> IntegrationOp {
        IntegrationOp::OwnerStepStart { session_id: session.into(), run: run().with_argv(vec!["--login".into(), who.into()]), step: OwnerStep::Login, stdin_pipe: false, timeout_ms: 20_000 }
    }

    pub(crate) fn ran(result: &IntegrationResult) {
        assert!(matches!(result, IntegrationResult::Ran(out) if out.exit_code == Some(0)), "{result:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(transport: McpTransport, secrets: &[(&str, &str)]) -> McpHostSpec {
        McpHostSpec { id: McpServerId::parse("mcp_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap(), name: "notes".into(), transport, secrets: secrets.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect(), integration: None }
    }

    fn stdio(script: &str) -> McpTransport {
        McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), script.into()], cwd: None, env: BTreeMap::new() }
    }

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap()
    }

    /// A tiny MCP server in `sh`: answers `initialize` and `tools/list`
    /// (two tools, its secret variable in neither) and says a notice first.
    const SERVER: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info"}}\n{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"t"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"a"},{"name":"b"}]}}\n' "$id" ;;
    *'"secret"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"seen":"%s"}}\n' "$id" "$TOKEN" ;;
  esac
done"#;

    fn host_with(spec: McpHostSpec) -> Arc<McpHost> {
        let host = McpHost::new();
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        host
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_stdio_server_is_opened_by_initialize_alone_and_answers_through_its_session() {
        let spec = spec(stdio(SERVER), &[("TOKEN", "synthetic-token")]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let notices: Notices = {
            let seen = seen.clone();
            Arc::new(move |m| seen.lock().unwrap().push(m))
        };
        let key: Key = (thread(), server.clone(), "s-1".into());
        let gone = host.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }), notices.clone()).await;
        assert_eq!(gone, Err(MCP_SESSION_GONE.to_owned()), "never opened: its caller opens it with the harness's own initialize");
        let opened = host.call(key.clone(), Some("c-1"), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), notices.clone()).await.unwrap().unwrap();
        assert_eq!(opened["id"], 1);
        assert!(opened["result"]["serverInfo"].is_object());
        let listed = host.call(key.clone(), Some("c-2"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), notices.clone()).await.unwrap().unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 2);
        // Its secret variable is set on its process alone.
        let secret = host.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 3, "method": "secret" }), notices.clone()).await.unwrap().unwrap();
        assert_eq!(secret["result"]["seen"], "synthetic-token");
        assert_eq!(seen.lock().unwrap()[0]["method"], "notifications/message", "its own message went to the session's notices");
        assert_eq!(host.open_sessions(), 1);
        // A catalog without it ends its sessions at once.
        assert_eq!(host.set_catalog(McpHostCatalog::default()), 1);
        assert_eq!(host.open_sessions(), 0);
        assert_eq!(host.call(key, None, json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/list" }), notices).await, Err(NOT_HOSTED.to_owned()));
    }

    #[tokio::test]
    async fn a_test_counts_the_tools_and_never_says_the_servers_secrets() {
        let spec = spec(stdio(SERVER), &[("TOKEN", "synthetic-token")]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let found = host.test("t-1".into(), server.clone()).await;
        assert_eq!((found.status, found.tool_count, found.error.as_deref()), (McpServerStatus::Ok, Some(2), None));
        assert_eq!(host.open_sessions(), 0, "its session ends at once");

        let broken = spec_named(stdio("echo synthetic-token-leak >&2; exit 3"), "synthetic-token-leak");
        let id = broken.id.clone();
        let host = host_with(broken);
        let found = host.test("t-2".into(), id).await;
        assert_eq!(found.status, McpServerStatus::Error);
        assert!(!found.error.unwrap_or_default().contains("synthetic-token-leak"));
    }

    fn spec_named(transport: McpTransport, secret: &str) -> McpHostSpec {
        spec(transport, &[("TOKEN", secret)])
    }

    #[test]
    fn what_is_said_of_a_server_carries_none_of_its_address_command_or_secrets() {
        let http = spec(McpTransport::Http { url: "https://mcp.example.test/v1?key=abc123".into(), headers: BTreeMap::from([("X-Team".into(), "team-42".into())]) }, &[("Authorization", "Bearer synthetic")]);
        let said = redact("could not reach https://mcp.example.test/v1?key=abc123 with Bearer synthetic for team-42 at mcp.example.test", &http);
        for hidden in ["abc123", "Bearer synthetic", "team-42", "mcp.example.test"] {
            assert!(!said.contains(hidden), "{hidden} in {said}");
        }
        let mut secret = String::from("synthetic-value");
        wipe(&mut secret);
        assert!(secret.is_empty());
    }

    /// M6: an answer's error leaves the host with its words and every text
    /// in its `error.data` (nested, in arrays, as keys) held to [`redact`];
    /// its other fields as they were.
    #[test]
    fn an_answers_error_data_carries_none_of_its_address_or_secrets() {
        let http = spec(McpTransport::Http { url: "https://mcp.example.test/v1?key=abc123".into(), headers: BTreeMap::new() }, &[("Authorization", "Bearer synthetic")]);
        let answer = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 4,
            "error": {
                "code": -32000,
                "message": "failed at https://mcp.example.test/v1?key=abc123",
                "data": { "url": "https://mcp.example.test/v1?key=abc123", "tried": ["Bearer synthetic", 3, null], "nested": { "abc123": { "why": "key abc123 refused" } } }
            },
            "result": null
        });
        let left = redact_answer(answer, &http);
        let text = left.to_string();
        for hidden in ["abc123", "Bearer synthetic", "mcp.example.test"] {
            assert!(!text.contains(hidden), "{hidden} in {text}");
        }
        assert_eq!((left["id"].clone(), left["error"]["code"].clone(), left["error"]["data"]["tried"][1].clone()), (serde_json::json!(4), serde_json::json!(-32000), serde_json::json!(3)), "{text}");
    }

    /// Only an `initialize` request opens a session: a notification of that
    /// name starts nothing.
    #[tokio::test]
    async fn an_initialize_notification_opens_no_session() {
        let spec = spec(stdio(SERVER), &[]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let quiet: Notices = Arc::new(|_| {});
        let said = host.call((thread(), server, "s".into()), None, json!({ "jsonrpc": "2.0", "method": "initialize" }), quiet).await;
        assert_eq!(said, Err(MCP_SESSION_GONE.to_owned()));
        assert_eq!(host.open_sessions(), 0, "no process started");
    }

    /// At most 8 sessions of one thread with one server: a ninth ends the
    /// longest idle one.
    #[tokio::test]
    async fn a_threads_sessions_with_a_server_are_bounded() {
        let spec = spec(stdio(SERVER), &[]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let quiet: Notices = Arc::new(|_| {});
        for n in 0..=SESSIONS_PER_THREAD_MOST {
            let key: Key = (thread(), server.clone(), format!("s-{n}"));
            host.call(key, None, json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), quiet.clone()).await.unwrap();
        }
        assert_eq!(host.open_sessions(), SESSIONS_PER_THREAD_MOST);
        assert!(host.table().virtuals.keys().all(|(_, _, id)| id != "s-0"), "the longest idle went");
        assert_eq!(host.live_sessions(), 1, "one discovery session, no process of their own");
    }

    /// A tiny Streamable HTTP MCP server: what each request's headers were,
    /// `initialize` opening a session, `tools/list` one tool.
    async fn http_server() -> (String, tokio::sync::mpsc::UnboundedReceiver<Vec<(String, String)>>) {
        use http_body_util::BodyExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let tx = tx.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                        let tx = tx.clone();
                        async move {
                            let headers = request.headers().iter().map(|(n, v)| (n.as_str().to_owned(), v.to_str().unwrap_or_default().to_owned())).collect();
                            let _ = tx.send(headers);
                            let body = request.into_body().collect().await.unwrap().to_bytes();
                            let message: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                            let reply = match message["method"].as_str() {
                                Some("initialize") => Some(json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "h" } } })),
                                Some("tools/list") => Some(json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "tools": [{ "name": "only" }] } })),
                                _ => None,
                            };
                            let response = match reply {
                                Some(reply) => hyper::Response::builder().header("content-type", "application/json").header("mcp-session-id", "http-session-1").body(http_body_util::Full::new(bytes::Bytes::from(reply.to_string()))).unwrap(),
                                None => hyper::Response::builder().status(202).body(http_body_util::Full::new(bytes::Bytes::new())).unwrap(),
                            };
                            Ok::<_, std::convert::Infallible>(response)
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await;
                });
            }
        });
        (format!("http://{addr}/mcp"), rx)
    }

    /// An `http` server is hosted through the HTTP bridge, its plain and
    /// secret headers sent with every request, its session kept.
    #[tokio::test]
    async fn an_http_server_is_hosted_with_its_headers_and_secrets() {
        let (url, mut seen) = http_server().await;
        let spec = spec(McpTransport::Http { url, headers: BTreeMap::from([("X-Team".into(), "team-42".into())]) }, &[("Authorization", "Bearer synthetic-http-secret")]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let found = host.test("t-http".into(), server).await;
        assert_eq!((found.status, found.tool_count, found.error.as_deref()), (McpServerStatus::Ok, Some(1), None));
        let first = seen.recv().await.unwrap();
        let get = |headers: &[(String, String)], name: &str| headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
        assert_eq!(get(&first, "authorization").as_deref(), Some("Bearer synthetic-http-secret"));
        assert_eq!(get(&first, "x-team").as_deref(), Some("team-42"));
        let later = seen.recv().await.unwrap();
        assert_eq!(get(&later, "mcp-session-id").as_deref(), Some("http-session-1"), "the session `initialize` opened");
        assert_eq!(get(&later, "authorization").as_deref(), Some("Bearer synthetic-http-secret"), "with every request");
    }

    /// A tiny `stdio_mcp` integration server, in shell builtins alone (a
    /// confined run runs no other program): needs its secret variable,
    /// answers `initialize`, says a notice carrying its key, and echoes its
    /// key back from `tools/call` (to be scrubbed), with the folder it runs
    /// in.
    #[cfg(unix)]
    const INTEGRATION_SERVER: &str = r#"#!/bin/sh
[ -z "$EX_KEY" ] && { echo "EX_KEY is required: $EX_KEY" >&2; exit 1; }
echo "starting with $EX_KEY" >&2
while IFS= read -r line; do
  rest=${line#*\"id\":}; id=${rest%%[!0-9]*}
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","method":"notifications/message","params":{"data":"key %s"}}\n{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"ex"}}}\n' "$EX_KEY" "$id" ;;
    *'"method":"tools/call"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"401 for key %s"}],"cwd":"%s"}}\n' "$id" "$EX_KEY" "$PWD" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"t","description":"uses key %s"}]}}\n' "$id" "$EX_KEY" ;;
  esac
done
"#;

    /// A data folder whose integrations hold `program` (a script) and a
    /// profile `work` of `example` keeping `EX_KEY`.
    #[cfg(unix)]
    fn integration_data(program: &str, key: &str) -> PathBuf {
        integration_data_with(program, key, INTEGRATION_SERVER)
    }

    /// [`integration_data`], its program `script`.
    #[cfg(unix)]
    fn integration_data_with(program: &str, key: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("pill-mcp-host-int-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let data = std::fs::canonicalize(&dir).unwrap().join("data");
        let runner = crate::integrations::Runner::of_data(&data);
        std::fs::create_dir_all(runner.bin()).unwrap();
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        let secrets = runner.secrets_file("example", "work").unwrap();
        std::fs::create_dir_all(secrets.parent().unwrap()).unwrap();
        std::fs::write(&secrets, format!(r#"{{"EX_KEY":"{key}"}}"#)).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
        data
    }

    fn integration_spec(program: &str, proxied: bool) -> McpHostSpec {
        let run = pill_proto::integrations_exec::IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: program.into(), secret_envs: vec!["EX_KEY".into()], proxied, ..Default::default() };
        McpHostSpec { integration: Some(run), ..spec(McpTransport::Stdio { command: String::new(), args: Vec::new(), cwd: None, env: BTreeMap::new() }, &[]) }
    }

    /// Bridge 1: an Integration's server runs as the integration does, its
    /// secret read on this machine (none sent), and nothing it says (an
    /// answer, a notice, a failure) carries a value its profile keeps; its
    /// run's own folder goes as its session ends.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_integration_server_runs_its_profile_here_and_says_none_of_its_secrets() {
        const KEY: &str = "pplx-synthetic-key-0123456789";
        let data = integration_data("ex-mcp", KEY);
        let spec = integration_spec("ex-mcp", false);
        assert!(spec.secrets.is_empty(), "no secret travels with it");
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let seen = Arc::new(Mutex::new(Vec::new()));
        let notices: Notices = {
            let seen = seen.clone();
            Arc::new(move |m| seen.lock().unwrap().push(m))
        };
        let key: Key = (thread(), server.clone(), "s-1".into());
        let opened = host.call(key.clone(), Some("c-1"), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), notices.clone()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["name"], "ex");
        let called = host.call(key.clone(), Some("c-2"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } }), notices.clone()).await.unwrap().unwrap();
        let text = called.to_string();
        assert!(text.contains("401 for key") && !text.contains(KEY), "scrubbed: {text}");
        let notice = seen.lock().unwrap().first().cloned().expect("its notice");
        assert!(notice.to_string().contains("key") && !notice.to_string().contains(KEY), "{notice}");
        assert_eq!(host.close(&key.0, &key.1, None), 1);

        // Without its secret it cannot start: the failure says none.
        let empty = integration_data("ex-mcp", "");
        let host = McpHost::new();
        host.set_data(empty);
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![integration_spec("ex-mcp", false)] });
        let failed = host.test("t-1".into(), server.clone()).await;
        assert_eq!(failed.status, McpServerStatus::Error);

        // Held as a call from elsewhere: in the OS's sandbox and its own
        // folder, or, where this machine cannot hold one, never run.
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![integration_spec("ex-mcp", true)] });
        let key: Key = (thread(), server.clone(), "s-2".into());
        let opened = host.call(key.clone(), Some("c-3"), json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }), notices.clone()).await;
        // Said, so a run shows which branch it took.
        println!("can_confine={}", crate::integrations::can_confine());
        if crate::integrations::can_confine() {
            let opened = opened.unwrap().unwrap();
            assert_eq!(opened["result"]["serverInfo"]["name"], "ex", "{opened}");
            let called = host.call(key.clone(), Some("c-4"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } }), notices.clone()).await.unwrap().unwrap();
            let cwd = called["result"]["cwd"].as_str().unwrap_or_default().to_owned();
            assert!(cwd.contains("/integrations/runs/"), "its run's own folder: {cwd}");
            host.close(&key.0, &key.1, None);
            // Its task is dropped on the runtime, which this test's own
            // thread runs: waited for without blocking it.
            let mut gone = false;
            for _ in 0..250 {
                tokio::time::sleep(Duration::from_millis(20)).await;
                if !Path::new(&cwd).exists() {
                    gone = true;
                    break;
                }
            }
            assert!(gone, "its run's folder goes with its session");
        } else {
            let why = opened.expect_err("never run unconfined");
            assert!(!why.contains(KEY), "{why}");
        }
        assert!(!format!("{:?}", host.hosted(&server).unwrap().spec).contains(KEY));
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// An Integration's server leads a group of its own ([`Ends`]): what
    /// it starts in the background ends with its process, whichever way
    /// that ends (its group killed before its leader is let go): a live
    /// session closed, a discovery session whose server left the catalog,
    /// and one whose `initialize` was cancelled while it was not answered.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_integration_servers_background_child_ends_with_its_session() {
        let Some(sleep) = ["/bin/sleep", "/usr/bin/sleep"].into_iter().map(Path::new).find(|path| path.exists()) else { return };
        // Each process's own pid and its background child's, a line each.
        let started = |file: &Path| -> Vec<(i32, i32)> {
            std::fs::read_to_string(file)
                .unwrap_or_default()
                .lines()
                .filter_map(|line| {
                    let mut pids = line.split_whitespace().map(|pid| pid.parse::<i32>());
                    match (pids.next(), pids.next()) {
                        (Some(Ok(leader)), Some(Ok(child))) => Some((leader, child)),
                        _ => None,
                    }
                })
                .collect()
        };
        for how in ["close", "cancel"] {
            let pids = pid_file();
            // Answers unless its `initialize` is to be cancelled waiting.
            let answers = how == "close";
            let (init, call) = if answers {
                (
                    r#"printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"ex"}}}\n' "$id""#,
                    r#"printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[]}}\n' "$id""#,
                )
            } else {
                (":", ":")
            };
            let script = format!(
                r#"#!/bin/sh
[ -z "$EX_KEY" ] && exit 1
'{sleep}' 300 </dev/null >/dev/null 2>&1 &
echo "$$ $!" >> '{pids}'
while IFS= read -r line; do
  rest=${{line#*\"id\":}}; id=${{rest%%[!0-9]*}}
  case "$line" in
    *'"method":"initialize"'*) {init} ;;
    *'"method":"tools/call"'*) {call} ;;
  esac
done
"#,
                sleep = sleep.display(),
                pids = pids.display(),
            );
            let data = integration_data_with("ex-bg", "pplx-synthetic-key-0123456789", &script);
            let spec = integration_spec("ex-bg", false);
            let server = spec.id.clone();
            let host = McpHost::new();
            host.set_data(data.clone());
            host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
            let key: Key = (thread(), server.clone(), "s-1".into());
            let ended = |(leader, child): (i32, i32)| gone(leader) && gone(child);
            if answers {
                let opened = host.call(key.clone(), Some("c-1"), initialize(), quiet()).await.unwrap().unwrap();
                assert_eq!(opened["result"]["serverInfo"]["name"], "ex", "{opened}");
                // Its first call makes it live: a process of its own.
                let called = host.call(key.clone(), Some("c-2"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "x" } }), quiet()).await.unwrap().unwrap();
                assert_eq!(called["result"]["content"], json!([]), "{called}");
                // Its discovery session's process, then its live one's.
                let running = {
                    let table = host.table();
                    (table.live.len(), table.probes.len())
                };
                assert_eq!(running, (1, 1));
                assert_eq!(started(&pids).len(), 2);
                let live = *started(&pids).last().expect("its live process");
                assert!(!gone(live.1), "its background child runs while its session does");
                assert_eq!(host.close(&key.0, &key.1, None), 1);
                until("its live session's process and background child gone", || ended(live)).await;
                // Its server out of the catalog: its discovery session ends too.
                host.set_catalog(McpHostCatalog { id: "c-2".into(), servers: vec![] });
            } else {
                let waiting = {
                    let (host, key) = (host.clone(), key.clone());
                    tokio::spawn(async move { host.call(key, Some("c-1"), initialize(), quiet()).await })
                };
                until("its pids", || !started(&pids).is_empty()).await;
                assert!(!gone(started(&pids)[0].1), "its background child runs while its `initialize` waits");
                host.cancel("c-1");
                assert_eq!(waiting.await.unwrap(), Err(ENDED.to_owned()));
            }
            let all = started(&pids);
            assert!(!all.is_empty(), "{how}");
            until(&format!("{how}: every process and its background child gone"), || all.iter().all(|pids| ended(*pids))).await;
            let table = host.table();
            assert_eq!((table.reserved, table.live.len(), table.probes.len()), (0, 0, 0), "{how}");
            drop(table);
            let _ = std::fs::remove_file(&pids);
            let _ = std::fs::remove_dir_all(data.parent().unwrap());
        }
    }

    /// An Integration's server no sign-out knows of yet (its session made as
    /// its profile's removal looked for them) ends with that removal, before
    /// the profile's folder goes; and none is prepared, no folder made, while
    /// its profile is being signed out.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_integration_servers_session_ends_with_its_removed_profile() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult};
        let pids = pid_file();
        let script = format!("#!/bin/sh\ntrap '' TERM\nsleep 300 </dev/null >/dev/null 2>&1 &\necho \"$$ $!\" > '{0}.new'\nmv '{0}.new' '{0}'\nwhile IFS= read -r line; do :; done\nwait\n", pids.display());
        let data = integration_data_with("ex-removed", "pplx-synthetic-key-0123456789", &script);
        let spec = integration_spec("ex-removed", false);
        let run = spec.integration.clone().expect("an integration's server");
        let runner = crate::integrations::Runner::of_data(&data);
        let folder = runner.profile_dir("example", "work").unwrap();

        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] });
        let signing_out = host.sign_change("example", "work", true).await;
        let hosted = host.hosted(&spec.id).unwrap();
        assert_eq!(host.spawn(&hosted, None, quiet(), Phase::Direct, PREPARE_WAIT).await.err().as_deref(), Some(SIGNING_OUT));
        assert!(!folder.exists(), "a folder was made of a profile being signed out");
        signing_out.finish().await;

        let (runner_of, prepared) = prepare_integration(&run, &data, PREPARE_WAIT).await.unwrap();
        let (to_server, lines) = mpsc::channel::<String>(TO_SERVER);
        let session = Session::new(spec.id.clone(), String::new(), to_server, Weak::new(), false);
        let _tasks = start_integration(&run, runner_of, prepared, None, lines, Arc::downgrade(&session), quiet()).unwrap();
        until("its pids", || pids.exists()).await;
        let said: Vec<i32> = std::fs::read_to_string(&pids).unwrap().split_whitespace().map(|pid| pid.parse().unwrap()).collect();
        assert!(folder.is_dir() && said.iter().all(|pid| !gone(*pid)));
        let asked = Instant::now();
        // By a runner that knows no host: nothing signs it out first.
        let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
        assert!(asked.elapsed() < Duration::from_millis(2_500), "given up on after {:?}", asked.elapsed());
        assert!(!session.alive() && !folder.exists());
        until("its process and background child gone", || said.iter().all(|pid| gone(*pid))).await;
        let _ = std::fs::remove_file(&pids);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// An Integration's server whose session's tasks are aborted before
    /// any of them first runs (a session ended at once, the runtime shut
    /// down) still has its group killed with its leader: what the writer
    /// task holds goes as one, whether it ran or not. Its background child
    /// shares its group and outlives its leader's own kill, so its end is
    /// the group's kill seen; that the group goes before its leader is
    /// reaped is the held tuple's drop order (fields in order), not seen
    /// here.
    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn an_integration_servers_group_ends_with_a_session_aborted_before_it_ran() {
        let Some(sleep) = ["/bin/sleep", "/usr/bin/sleep"].into_iter().map(Path::new).find(|path| path.exists()) else { return };
        let pids = pid_file();
        let script = format!(
            r#"#!/bin/sh
[ -z "$EX_KEY" ] && exit 1
'{sleep}' 300 </dev/null >/dev/null 2>&1 &
echo "$$ $!" > '{pids}'
while IFS= read -r line; do :; done
"#,
            sleep = sleep.display(),
            pids = pids.display(),
        );
        let data = integration_data_with("ex-unpolled", "pplx-synthetic-key-0123456789", &script);
        let spec = integration_spec("ex-unpolled", false);
        let run = spec.integration.clone().expect("an integration's server");
        let (runner, prepared) = prepare_integration(&run, &data, PREPARE_WAIT).await.unwrap();
        let (to_server, lines) = mpsc::channel::<String>(TO_SERVER);
        let session = Session::new(spec.id.clone(), String::new(), to_server, Weak::new(), false);
        let tasks = start_integration(&run, runner, prepared, None, lines, Arc::downgrade(&session), quiet()).unwrap();
        // Its pids, waited for off the runtime: on this one thread no task
        // of the session's is polled meanwhile.
        let wait = Instant::now() + Duration::from_secs(10);
        let (leader, child) = loop {
            let said = std::fs::read_to_string(&pids).unwrap_or_default();
            let mut said = said.split_whitespace().map(|pid| pid.parse::<i32>());
            if let (Some(Ok(leader)), Some(Ok(child))) = (said.next(), said.next()) {
                break (leader, child);
            }
            assert!(Instant::now() < wait, "the server's pids: not in time");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert!(!gone(child), "its background child runs while its session does");
        for task in &tasks {
            task.abort();
        }
        until("its process and background child gone", || gone(leader) && gone(child)).await;
        drop(session);
        let _ = std::fs::remove_file(&pids);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    // ------------------------------------------ stderr on an early end (#25442)

    fn initialize() -> Value {
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} })
    }

    fn quiet() -> Notices {
        Arc::new(|_| {})
    }

    /// A server that ends before it answers says why: its last words on
    /// stderr, after [`ENDED`] exactly, its secrets and this machine's home
    /// never among them.
    #[tokio::test]
    async fn a_server_that_ends_early_says_its_last_stderr_scrubbed() {
        let home = crate::harness_tools::real_home().to_string_lossy().into_owned();
        let script = r#"echo "Traceback: no module named venvtool" >&2; echo "token=$TOKEN at $HOME/.venv" >&2; exit 3"#;
        let spec = spec(stdio(script), &[("TOKEN", "synthetic-secret-0123456789")]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let why = host.call((thread(), server, "s-1".into()), None, initialize(), quiet()).await.unwrap_err();
        assert!(why.starts_with(&format!("{ENDED} (stderr: ")), "{why}");
        assert!(why.contains("no module named venvtool"), "{why}");
        assert!(!why.contains("synthetic-secret-0123456789"), "{why}");
        if home.len() > 1 {
            assert!(!why.contains(&home) && why.contains("~/.venv"), "{why}");
        }

        // Nothing said: [`ENDED`] alone.
        let silent = spec_named(stdio("exit 3"), "synthetic-secret-0123456789");
        let id = silent.id.clone();
        let host = host_with(silent);
        assert_eq!(host.call((thread(), id, "s-2".into()), None, initialize(), quiet()).await, Err(ENDED.to_owned()));
    }

    /// A noisy server's stderr is held to its last [`STDERR_TAIL_MOST`]
    /// bytes however much it says (here over 64 KiB), and what is said of
    /// it is its end, at most [`STDERR_SAID_MOST`] bytes.
    #[tokio::test]
    async fn a_noisy_servers_stderr_is_held_to_its_tail() {
        let script = r#"i=0; while [ $i -lt 3000 ]; do echo "noise line $i padding padding padding"; i=$((i+1)); done >&2; echo "FINAL crash reason" >&2; exit 1"#;
        let spec = spec(stdio(script), &[]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let why = host.call((thread(), server, "s-1".into()), None, initialize(), quiet()).await.unwrap_err();
        let said = why.strip_prefix(&format!("{ENDED} (stderr: ")).and_then(|rest| rest.strip_suffix(')')).unwrap_or_else(|| panic!("{why}"));
        assert!(said.ends_with("FINAL crash reason"), "{said}");
        assert!(said.len() <= STDERR_SAID_MOST + "\u{2026}".len(), "{}", said.len());
        assert!(!said.contains("noise line 0 "), "only its end");

        let tail = StderrTail::new();
        let mut all = Vec::new();
        for i in 0..2000 {
            let line = format!("line {i} of a noisy server's stderr\n");
            all.extend_from_slice(line.as_bytes());
            tail.keep(line.as_bytes());
            assert!(tail.kept.lock().unwrap().0.len() <= STDERR_TAIL_MOST);
        }
        tail.keep(&vec![b'x'; 70 * 1024]);
        all.extend(std::iter::repeat_n(b'x', 70 * 1024));
        let kept = tail.kept.lock().unwrap();
        assert!(all.len() > 64 * 1024);
        assert_eq!(kept.0.len(), STDERR_TAIL_MOST);
        assert_eq!(&kept.0[..], &all[all.len() - STDERR_TAIL_MOST..]);
        assert!(kept.1, "it says more came before it");
    }

    /// A secret cut at the front of what was kept is never said in part.
    #[test]
    fn a_secret_cut_at_the_tails_front_is_dropped() {
        const SECRET: &str = "sk_live_synthetic_secret_abcdefghijklmnop";
        let spec = spec(stdio("true"), &[("TOKEN", SECRET)]);
        let tail = StderrTail::new();
        tail.keep(format!("{}{SECRET} tail of a line\nthe crash reason\n", "y".repeat(STDERR_TAIL_MOST)).as_bytes());
        let said = tail.excerpt(true, &spec).unwrap();
        assert_eq!(said, "the crash reason");
        let tail = StderrTail::new();
        // Cut inside the secret, no line break: as much as its longest form
        // goes from the front.
        tail.keep(format!("{}{SECRET}{}", "y".repeat(10), "z".repeat(4080)).as_bytes());
        assert!(tail.kept.lock().unwrap().0.starts_with(b"abcdefghijklmnop"), "the cut is inside the secret");
        let said = tail.excerpt(true, &spec).unwrap_or_default();
        assert!(!said.contains("abcdefghijklmnop") && said.contains("zzz"), "{said}");
    }

    /// `#25323` Review 1 P2-2: a plain `stdio` server's stderr is scrubbed
    /// of every form of its secrets, not their exact value alone: base64
    /// inside a `Basic` value and URL-encoded (`%2B`) included.
    #[tokio::test]
    async fn a_plain_servers_stderr_says_no_encoded_form_of_its_secrets() {
        use pill_proto::integrations_exec::REDACTED;
        const SECRET: &str = "synthetic+secret/0123456789";
        // `base64("user:" + SECRET)` and its URL-encoded form, as a tool
        // that prints its request would.
        const BASIC: &str = "dXNlcjpzeW50aGV0aWMrc2VjcmV0LzAxMjM0NTY3ODk=";
        const URL: &str = "synthetic%2Bsecret%2F0123456789";
        let spec = spec(stdio("true"), &[("TOKEN", SECRET)]);
        let tail = StderrTail::new();
        tail.keep(format!("Authorization: Basic {BASIC}\nGET https://api.example/v1?key={URL} 401\nthe crash reason\n").as_bytes());
        let said = tail.excerpt(true, &spec).unwrap();
        assert!(!said.contains(BASIC) && !said.contains("c2VjcmV0LzAxMjM0NTY3ODk") && !said.contains(URL) && !said.contains("%2Bsecret"), "{said}");
        assert!(said.contains(REDACTED) && said.ends_with("the crash reason"), "{said}");

        // As a server that ends before it answers says it.
        let script = format!(r#"echo "Authorization: Basic {BASIC}" >&2; echo "GET /v1?key={URL} 401" >&2; exit 3"#);
        let crashed = spec_named(stdio(&script), SECRET);
        let id = crashed.id.clone();
        let host = host_with(crashed);
        let why = host.call((thread(), id, "s-1".into()), None, initialize(), quiet()).await.unwrap_err();
        assert!(why.starts_with(&format!("{ENDED} (stderr: ")), "{why}");
        assert!(!why.contains(BASIC) && !why.contains("c2VjcmV0LzAxMjM0NTY3ODk") && !why.contains(URL) && !why.contains("%2Bsecret"), "{why}");
    }

    /// `#25323` Review 1 M1: a call its caller cancels on a live session is
    /// let go at once, its server's stderr unsaid: no [`STDERR_WAIT`], and
    /// the session goes on.
    #[tokio::test]
    async fn a_cancelled_call_on_a_live_server_returns_at_once_without_its_stderr() {
        let spec = spec(stdio(&format!("echo 'live server noise' >&2\n{SERVER}")), &[]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let key: Key = (thread(), server, "s-1".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        // A request the server never answers, waited for until cancelled.
        let waiting = {
            let (host, key) = (host.clone(), key.clone());
            tokio::spawn(async move { host.call(key, Some("c-9"), json!({ "jsonrpc": "2.0", "id": 9, "method": "slow" }), quiet()).await })
        };
        while !host.calls.lock().unwrap().contains_key("c-9") {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // Made live by it; its stderr is kept, and never ends while it lives.
        while !host.table().live.get(&key).is_some_and(|session| session.busy() && !session.stderr.kept.lock().unwrap().0.is_empty()) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let at = Instant::now();
        host.cancel("c-9");
        let said = waiting.await.unwrap();
        let took = at.elapsed();
        assert_eq!(said, Err(ENDED.to_owned()), "nothing of a live server's stderr");
        assert!(took < STDERR_WAIT, "never waited for its stderr: {took:?}");
        let listed = host.call(key, None, json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 2, "the session goes on");
    }

    /// #29511 Part 1: a server stuck starting is given up on after the short
    /// handshake time, never the whole call time; a request of an open
    /// session keeps the call time; the defaults are the shared constants.
    #[tokio::test]
    async fn an_initialize_is_given_up_on_after_the_handshake_time_and_a_call_keeps_the_call_time() {
        let fresh = McpHost::new();
        assert_eq!(fresh.wait_for(&initialize()), Duration::from_millis(MCP_PROXY_INIT_TIMEOUT_MS));
        assert_eq!(fresh.wait_for(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call" })), Duration::from_millis(MCP_PROXY_CALL_TIMEOUT_MS));

        // Never answers anything: its `initialize` is given up on at the
        // handshake time, well before the call time.
        let mute = spec(stdio("while IFS= read -r line; do :; done"), &[]);
        let server = mute.id.clone();
        let host = host_with(mute);
        host.set_waits(150, 5_000);
        let at = Instant::now();
        let said = host.call((thread(), server, "s-1".into()), Some("c-1"), initialize(), quiet()).await;
        let took = at.elapsed();
        assert_eq!(said, Err(TOO_SLOW.to_owned()));
        assert!(took < Duration::from_millis(2_500), "the handshake time, not the call time: {took:?}");
        assert_eq!(host.open_sessions(), 0, "the session stuck starting went with it");
        assert_eq!(host.live_sessions(), 0, "its process too");

        // Answers `initialize` but never `slow`: that call is waited for the
        // call time, never cut at the handshake time.
        let spec = spec(stdio(SERVER), &[]);
        let server = spec.id.clone();
        let host = host_with(spec);
        let key: Key = (thread(), server, "s-1".into());
        // Opened, and made live, under the default waits: a slow machine's
        // `sh` answers.
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        host.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 2, "method": "secret" }), quiet()).await.unwrap();
        host.set_waits(100, 600);
        let at = Instant::now();
        let said = host.call(key, Some("c-2"), json!({ "jsonrpc": "2.0", "id": 9, "method": "slow" }), quiet()).await;
        let took = at.elapsed();
        assert_eq!(said, Err(TOO_SLOW.to_owned()));
        assert!(took >= Duration::from_millis(600), "the call time: {took:?}");
    }

    /// An Integration's server's stderr goes through its own scrub: a
    /// value its profile keeps, printed as it crashes, is never said.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_integration_servers_stderr_says_none_of_its_profiles_secrets() {
        const KEY: &str = "pplx-synthetic-key-9876543210";
        let data = integration_data("ex-crash", KEY);
        let file = crate::integrations::Runner::of_data(&data).bin().join("ex-crash");
        crate::test_files::write_executable(&file, "#!/bin/sh\necho \"auth failed for $EX_KEY in $PWD\" >&2\nexit 2\n");
        let spec = integration_spec("ex-crash", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let why = host.call((thread(), server, "s-1".into()), None, initialize(), quiet()).await.unwrap_err();
        assert!(why.starts_with(&format!("{ENDED} (stderr: auth failed for ")), "{why}");
        assert!(!why.contains(KEY) && !why.contains(&data.to_string_lossy().into_owned()), "{why}");
        assert!(why.contains("<pill data>"), "this machine's folders put as pill's: {why}");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// A custom plugin's `stdio_mcp` server pinned to its package's script
    /// (`python3 ./server.py`, `node ./server.js`), run as the node runs an
    /// integration: found on the `PATH`, its script by its real path, held
    /// in the OS's sandbox (its package read-only) where this machine can.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_pinned_interpreters_stdio_mcp_server_answers_initialize() {
        const PY: &str = r#"import json, sys
for line in sys.stdin:
    msg = json.loads(line)
    if msg.get("method") == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "pinned"}}
    elif msg.get("method") == "tools/list":
        result = {"tools": [{"name": "echo", "inputSchema": {"type": "object"}}]}
    elif "id" in msg:
        result = {"script": sys.argv[0], "no_user_site": sys.flags.no_user_site}
    else:
        continue
    sys.stdout.write(json.dumps({"jsonrpc": "2.0", "id": msg["id"], "result": result}) + "\n")
    sys.stdout.flush()
"#;
        const JS: &str = r#"const rl = require("readline").createInterface({ input: process.stdin });
rl.on("line", (line) => {
  const msg = JSON.parse(line);
  let result;
  if (msg.method === "initialize") result = { protocolVersion: "2025-06-18", capabilities: { tools: {} }, serverInfo: { name: "pinned" } };
  else if (msg.method === "tools/list") result = { tools: [{ name: "echo", inputSchema: { type: "object" } }] };
  else if (msg.id !== undefined) result = { script: process.argv[1] };
  else return;
  process.stdout.write(JSON.stringify({ jsonrpc: "2.0", id: msg.id, result }) + "\n");
});
"#;
        let mut ran = Vec::new();
        for (program, script, body) in [("python3", "server.py", PY), ("node", "server.js", JS)] {
            let data = integration_data("unused", "");
            let package = data.parent().unwrap().join("package");
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(package.join("pill-plugin.json"), r#"{"id":"example","kind":"integration"}"#).unwrap();
            std::fs::write(package.join(script), body).unwrap();
            let pinned = vec![format!("./{script}")];
            let runner = crate::integrations::Runner::of_data(&data);
            if !matches!(runner.find_interpreter(program, &pinned), Ok(Some(_))) {
                println!("{program}: not on this machine's PATH, not tried");
                let _ = std::fs::remove_dir_all(data.parent().unwrap());
                continue;
            }
            for proxied in [false, true] {
                if proxied && !crate::integrations::can_confine() {
                    println!("{program}: this machine cannot confine, the proxied run not tried");
                    continue;
                }
                let run = pill_proto::integrations_exec::IntegrationRunSpec {
                    integration_id: "example".into(),
                    profile: "work".into(),
                    program: program.into(),
                    fixed_args: pinned.clone(),
                    package_dir: Some(package.to_string_lossy().into_owned()),
                    proxied,
                    ..Default::default()
                };
                let spec = McpHostSpec { integration: Some(run), ..spec(McpTransport::Stdio { command: String::new(), args: Vec::new(), cwd: None, env: BTreeMap::new() }, &[]) };
                let server = spec.id.clone();
                let host = McpHost::new();
                host.set_data(data.clone());
                host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
                let key: Key = (thread(), server.clone(), format!("s-{proxied}"));
                let opened = host.call(key.clone(), None, initialize(), quiet()).await.unwrap_or_else(|why| panic!("{program} (proxied: {proxied}): {why}")).unwrap();
                assert_eq!(opened["result"]["serverInfo"]["name"], "pinned", "{opened}");
                let listed = host.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
                assert_eq!(listed["result"]["tools"][0]["name"], "echo");
                let called = host.call(key.clone(), None, json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "echo" } }), quiet()).await.unwrap().unwrap();
                let at = called["result"]["script"].as_str().unwrap_or_default().to_owned();
                assert!(at.ends_with(&format!("/package/{script}")) && !at.starts_with('.'), "its script by its real path: {at}");
                if program == "python3" {
                    assert_eq!(called["result"]["no_user_site"], 1, "run with -s");
                }
                host.close(&key.0, &key.1, None);
                let test = host.test("t".into(), server).await;
                assert_eq!((test.status, test.tool_count, test.error.as_deref()), (McpServerStatus::Ok, Some(1), None), "{program} (proxied: {proxied})");
                println!("{program} ./{script} (proxied: {proxied}): answered");
                ran.push((program, proxied));
            }
            let _ = std::fs::remove_dir_all(data.parent().unwrap());
        }
        println!("pinned interpreters run: {ran:?}");
    }

    /// What `key`'s server answers a call as (account, level), its session
    /// opened (again) as a harness does where the host holds none.
    #[cfg(unix)]
    async fn says(host: &Arc<McpHost>, key: &Key) -> Result<(String, String), String> {
        let call = || json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "me" } });
        let mut said = host.call(key.clone(), None, call(), quiet()).await;
        if said.as_ref().is_err_and(|why| why == MCP_SESSION_GONE) {
            host.call(key.clone(), None, initialize(), quiet()).await?;
            said = host.call(key.clone(), None, call(), quiet()).await;
        }
        let said = said?.unwrap();
        let text = |at: &str| said["result"][at].as_str().unwrap_or_default().trim().to_owned();
        Ok((text("as"), text("level")))
    }

    /// Signed out with a live session at each level and calls going on all
    /// the while: every one is ended before the sign-out runs and none
    /// starts under it, so nothing kept in memory writes the account back,
    /// and each caller's next session is signed out. Another profile's
    /// sessions are left alone.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_sign_out_ends_every_levels_sessions_and_nothing_undoes_it() {
        use pill_proto::integrations_exec::OwnerStep;
        let host = McpHost::new();
        let (runner, accounts) = keeps_its_account::signed_in(&host);
        let (standard, read) = (keeps_its_account::hosted(server_n(1).as_str(), false), keeps_its_account::hosted(server_n(2).as_str(), true));
        let mut other = keeps_its_account::hosted(server_n(3).as_str(), false);
        other.integration.as_mut().unwrap().profile = "home".into();
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![standard.clone(), read.clone(), other.clone()] });
        let keys: Vec<Key> = [(1, &standard), (2, &read)].into_iter().map(|(n, spec)| (thread_n(n), spec.id.clone(), format!("s-{n}"))).collect();
        assert_eq!(says(&host, &keys[0]).await.unwrap(), ("alice".into(), "standard".into()));
        assert_eq!(says(&host, &keys[1]).await.unwrap(), ("alice".into(), "read-only".into()));
        let home: Key = (thread_n(3), other.id.clone(), "s-3".into());
        says(&host, &home).await.unwrap();

        // Two callers at each level that never let up.
        let stop = Arc::new(AtomicBool::new(false));
        let callers: Vec<_> = keys
            .iter()
            .flat_map(|key| [key.clone(), (key.0.clone(), key.1.clone(), format!("{}-more", key.2))])
            .map(|key| {
                let (host, stop) = (host.clone(), stop.clone());
                tokio::spawn(async move {
                    let mut last = None;
                    while !stop.load(Ordering::Acquire) {
                        if let Ok(said) = says(&host, &key).await {
                            last = Some(said.0);
                        }
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                    last
                })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(150)).await;
        keeps_its_account::ran(&runner.answer(keeps_its_account::step(&["--logout"], OwnerStep::Logout)).await);
        assert!(!accounts.exists(), "signed out as it is answered");
        tokio::time::sleep(Duration::from_millis(400)).await;
        stop.store(true, Ordering::Release);
        for caller in callers {
            assert_eq!(caller.await.unwrap().as_deref(), Some(""), "its next session is signed out");
        }
        assert!(!accounts.exists(), "and nothing wrote it back");
        assert!(host.table().live.contains_key(&home), "another profile's session goes on");
        assert!(host.sign_ins().out.is_empty(), "nothing is held up any more");

        // The hub's catalog sent again as it was ends none of them.
        let live = host.live_sessions();
        host.set_catalog(McpHostCatalog { id: "c2".into(), servers: vec![standard, read, other] });
        assert_eq!(host.live_sessions(), live);
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    /// A session still opening as its profile is signed out is ended as it
    /// opens, never kept with the account it started with.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_opening_across_a_sign_out_is_never_kept() {
        let host = McpHost::new();
        let (runner, _accounts) = keeps_its_account::signed_in(&host);
        let spec = keeps_its_account::hosted(server_n(1).as_str(), false);
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] });
        let key: Key = (thread_n(1), spec.id.clone(), "s-1".into());
        let before = host.hosted(&spec.id).unwrap();
        let (starting, answer) = host.start_live(&before, Phase::Direct, Some(&key.0), initialize(), quiet(), Instant::now()).await.unwrap();
        assert!(succeeded(&answer));
        let session = starting.session.clone().unwrap();
        host.sign_change("example", "work", true).await.finish().await;
        assert_eq!(host.keep_live(&key, starting, None, None).err().as_deref(), Some(MCP_SESSION_GONE));
        assert!(!session.alive() && host.table().live.is_empty() && host.table().live_count() == 0, "ended, and its room given back");

        // Nor is a discovery session, by a removal's change as by a sign-out's.
        let before = host.hosted(&spec.id).unwrap();
        let (starting, answer) = host.start_live(&before, Phase::Probe, None, initialize(), quiet(), Instant::now()).await.unwrap();
        let session = starting.session.clone().unwrap();
        host.sign_change("example", "work", true).await.finish().await;
        assert!(host.keep_probe((spec.id.clone(), String::new()), starting, answer).is_none());
        assert!(!session.alive() && host.table().probes.is_empty() && host.table().live_count() == 0, "ended, and its room given back");
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    /// #87948: a batch opening whose server answers just before its close
    /// comes is never kept after it, and its process ends. The catalog, which
    /// a session is kept under, is held from before that answer until after
    /// the close, so the close always lands between the two.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_opening_answered_as_its_close_comes_is_never_kept() {
        for session_id in [Some("s-1"), None] {
            // Answers `initialize` only once `go` is there.
            let go = std::env::temp_dir().join(format!("pill-mcp-host-go-{}", uuid::Uuid::new_v4().simple()));
            let pid = pid_file();
            let script = format!(r#"echo $$ > '{}'; read -r line; while [ ! -e '{}' ]; do sleep 0.01; done; printf '{{"jsonrpc":"2.0","id":1,"result":{{}}}}\n'; while read -r line; do :; done"#, pid.display(), go.display());
            let spec = spec(stdio(&script), &[]);
            let server = spec.id.clone();
            let host = host_with(spec);
            let key: Key = (thread(), server.clone(), "s-1".into());
            let opening = tokio::spawn({
                let host = host.clone();
                async move { host.call(key, Some("h-1"), json!([initialize()]), quiet()).await }
            });
            until("its process started", || host.held_and_spawned() == (1, 1)).await;
            let closed = {
                let _catalog = host.catalog();
                std::fs::write(&go, "").unwrap();
                let deadline = Instant::now() + Duration::from_secs(10);
                while host.init_health().get(&server).is_none_or(|health| health.samples == 0) {
                    assert!(Instant::now() < deadline, "its server answered: not in time");
                    std::thread::sleep(Duration::from_millis(1));
                }
                host.close(&thread(), &server, session_id)
            };
            assert_eq!(closed, 0, "{session_id:?}: not open yet as it is closed");
            assert_eq!(opening.await.unwrap(), Err(ENDED.to_owned()), "{session_id:?}");
            assert_eq!((host.open_sessions(), host.processes(), host.held_and_spawned()), (0, 0, (0, 1)), "{session_id:?}: nothing left of it");
            let ran = pid_in(&pid).await;
            until("its process ended", || gone(ran)).await;
            let _ = (std::fs::remove_file(&go), std::fs::remove_file(&pid));
        }
    }

    /// A check of the sign-in runs its own server, outside this host's
    /// sessions. One renewing the account as its profile is signed out,
    /// removed or given another secret is ended for it, never waited out,
    /// and writes nothing back; what it says is of the profile after. One
    /// asked for meanwhile waits its turn.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_check_renewing_the_sign_in_never_undoes_a_sign_out_or_a_removal() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, OwnerStep};
        let host = McpHost::new();
        let (runner, accounts) = keeps_its_account::signed_in(&host);
        let checking = accounts.with_extension("checking");
        // One under way, its server renewing the account.
        let begin = || {
            let _ = std::fs::remove_file(&checking);
            let (runner, op) = (runner.clone(), keeps_its_account::check());
            tokio::spawn(async move { runner.answer(op).await })
        };
        let renewing = || until("the check renews", || checking.exists());
        let quick = |began: Instant| assert!(began.elapsed() < Duration::from_millis(2_500), "the check was waited out: {:?}", began.elapsed());
        let renewed = Duration::from_millis(3_300);

        // Alone, it passes, and keeps the account.
        assert_eq!(runner.answer(keeps_its_account::check()).await, IntegrationResult::Probed { found: true, ok: true, reason: None });

        // A secret kept meanwhile: at once, and the check is made again.
        let check = begin();
        renewing().await;
        let began = Instant::now();
        let kept = runner.answer(IntegrationOp::ProfileSecretSet { integration_id: "example".into(), profile: "work".into(), secrets: pill_proto::integrations_exec::SecretMap([("EX_KEY".to_owned(), "synthetic".to_owned())].into()), forge_hosts: Vec::new() }).await;
        assert!(!matches!(kept, IntegrationResult::Refused { .. }), "{kept:?}");
        quick(began);
        assert_eq!(check.await.unwrap(), IntegrationResult::Probed { found: true, ok: true, reason: None });

        // Signed out meanwhile, with another check asked for beside it.
        let check = begin();
        renewing().await;
        let began = Instant::now();
        let (runner_too, op) = (runner.clone(), keeps_its_account::check());
        let (out, beside) = tokio::join!(runner.answer(keeps_its_account::step(&["--logout"], OwnerStep::Logout)), async move {
            tokio::time::sleep(Duration::from_millis(150)).await;
            runner_too.answer(op).await
        });
        keeps_its_account::ran(&out);
        for said in [check.await.unwrap(), beside] {
            assert!(matches!(said, IntegrationResult::Probed { ok: false, .. }), "of the profile signed out: {said:?}");
        }
        quick(began);
        tokio::time::sleep(renewed).await;
        assert!(!accounts.exists(), "and nothing wrote it back");

        // Removed meanwhile: its folder stays gone.
        std::fs::write(&accounts, "alice ").unwrap();
        let check = begin();
        renewing().await;
        let began = Instant::now();
        assert!(matches!(runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }));
        quick(began);
        assert!(matches!(check.await.unwrap(), IntegrationResult::Refused { .. }), "a removed profile is not checked again");
        tokio::time::sleep(renewed).await;
        assert!(!runner.profile_dir("example", "work").unwrap().exists());
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    /// Signed in as someone else, by the one-shot step and by a live
    /// session: what was started before it, or while it waited on its
    /// owner, is ended as it finishes, before a poll says it is done, and
    /// the next session at each level is the new account's alone. A sign-in
    /// called off ends them too, and holds up no call while it waits.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn an_account_switch_leaves_no_session_of_the_one_before() {
        use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, OwnerStep, OwnerStepSessionState};
        let host = McpHost::new();
        let (runner, accounts) = keeps_its_account::signed_in(&host);
        let (standard, read) = (keeps_its_account::hosted(server_n(1).as_str(), false), keeps_its_account::hosted(server_n(2).as_str(), true));
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![standard.clone(), read.clone()] });
        let keys: Vec<Key> = [(1, &standard), (2, &read)].into_iter().map(|(n, spec)| (thread_n(n), spec.id.clone(), format!("s-{n}"))).collect();
        let both = |host: Arc<McpHost>, keys: Vec<Key>| async move { [says(&host, &keys[0]).await.unwrap().0, says(&host, &keys[1]).await.unwrap().0] };
        assert_eq!(both(host.clone(), keys.clone()).await, ["alice", "alice"]);
        keeps_its_account::ran(&runner.answer(keeps_its_account::step(&["--logout"], OwnerStep::Logout)).await);
        assert_eq!(both(host.clone(), keys.clone()).await, ["", ""]);
        keeps_its_account::ran(&runner.answer(keeps_its_account::step(&["--login", "bob"], OwnerStep::Login)).await);
        assert_eq!(both(host.clone(), keys.clone()).await, ["bob", "bob"], "and never alice's beside it");

        // Again, live: the sheet polls while the owner signs in.
        keeps_its_account::ran(&runner.answer(keeps_its_account::step(&["--logout"], OwnerStep::Logout)).await);
        let session = format!("ostep_{}", uuid::Uuid::new_v4().simple());
        assert!(matches!(runner.answer(keeps_its_account::live_login(&session, "carol")).await, IntegrationResult::OwnerStepStarted { .. }));
        let waited = Instant::now();
        assert_eq!(both(host.clone(), keys.clone()).await, ["", ""], "a call meanwhile is answered, signed out");
        assert!(waited.elapsed() < Duration::from_millis(1_300), "not held up by it: {:?}", waited.elapsed());
        assert_eq!(host.table().live.len(), 2);
        let mut seq = 0;
        loop {
            let IntegrationResult::OwnerStepEvents { state, seq: at, .. } = runner.answer(IntegrationOp::OwnerStepPoll { session_id: session.clone(), after_seq: seq, wait_ms: 2_000 }).await else { panic!("no events") };
            seq = at;
            if state.is_terminal() {
                assert_eq!(state, OwnerStepSessionState::Done);
                break;
            }
        }
        assert_eq!(host.live_sessions(), 0, "ended before the poll says it is done");
        assert_eq!(both(host.clone(), keys.clone()).await, ["carol", "carol"]);
        assert_eq!(std::fs::read_to_string(&accounts).unwrap().trim(), "carol");

        // Called off: ended as well.
        let session = format!("ostep_{}", uuid::Uuid::new_v4().simple());
        assert!(matches!(runner.answer(keeps_its_account::live_login(&session, "dave")).await, IntegrationResult::OwnerStepStarted { .. }));
        both(host.clone(), keys.clone()).await;
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
        assert_eq!(host.live_sessions(), 0);
        assert_eq!(both(host.clone(), keys).await, ["carol", "carol"]);

        // A removed profile's sign-in is not written back either.
        assert!(matches!(runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await, IntegrationResult::ProfileWiped { .. }));
        assert_eq!(host.live_sessions(), 0);
        assert!(!accounts.exists());
        let _ = std::fs::remove_dir_all(runner.data.parent().unwrap());
    }

    // ------------------------------- virtual sessions and discovery (#30691)

    fn server_n(n: u8) -> McpServerId {
        McpServerId::parse(&format!("mcp_01ARZ3NDEKTSV4RRFFQ69G5F{n:02}")).unwrap()
    }

    fn spec_n(transport: McpTransport, n: u8) -> McpHostSpec {
        McpHostSpec { id: server_n(n), ..spec(transport, &[]) }
    }

    fn thread_n(n: usize) -> ThreadId {
        ThreadId::parse(&format!("thr_01ARZ3NDEKTSV4RRFFQ69G{n:04}")).unwrap()
    }

    fn initialized() -> Value {
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
    }

    fn request(id: u64, method: &str) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": {} })
    }

    /// Whether the process `pid` is gone (or only a zombie, not yet reaped).
    #[cfg(unix)]
    fn gone(pid: i32) -> bool {
        // SAFETY: signal 0 only asks whether the process is there.
        (unsafe { libc::kill(pid, 0) }) != 0 || std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.contains(") Z "))
    }

    async fn until(what: &str, test: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !test() {
            assert!(Instant::now() < deadline, "{what}: not in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// The pid a server wrote into `file` as it started.
    #[cfg(unix)]
    async fn pid_in(file: &Path) -> i32 {
        until("the server's pid", || std::fs::read_to_string(file).is_ok_and(|text| text.trim().parse::<i32>().is_ok())).await;
        std::fs::read_to_string(file).unwrap().trim().parse().unwrap()
    }

    #[cfg(unix)]
    fn pid_file() -> PathBuf {
        std::env::temp_dir().join(format!("pill-mcp-host-pid-{}", uuid::Uuid::new_v4().simple()))
    }

    /// §4.1: forty harness sessions opening at once over two servers
    /// (`initialize`, `notifications/initialized`, `tools/list`) start one
    /// process per server, not eighty; once discovery's idle sessions are
    /// reaped no process is left, the forty kept virtual.
    #[tokio::test]
    async fn a_startup_storm_starts_one_discovery_process_per_server() {
        let host = McpHost::new();
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec_n(stdio(SERVER), 1), spec_n(stdio(SERVER), 2)] });
        let mut tasks = Vec::new();
        for n in 0..40 {
            let host = host.clone();
            tasks.push(tokio::spawn(async move {
                let key: Key = (thread_n(n), server_n(1 + (n % 2) as u8), format!("s-{n}"));
                let opened = host.call(key.clone(), Some(&format!("c-{n}")), initialize(), quiet()).await.unwrap().unwrap();
                assert_eq!(opened["id"], 1);
                assert!(opened["result"]["serverInfo"].is_object(), "{opened}");
                assert_eq!(host.call(key.clone(), None, initialized(), quiet()).await, Ok(None));
                let listed = host.call(key, Some(&format!("l-{n}")), request(2, "tools/list"), quiet()).await.unwrap().unwrap();
                assert_eq!((listed["id"].clone(), listed["result"]["tools"].as_array().map(Vec::len)), (json!(2), Some(2)), "{listed}");
            }));
        }
        for task in tasks {
            task.await.unwrap();
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "one discovery process per server");
        assert!(host.live_peak.load(Ordering::Relaxed) <= 2);
        assert_eq!((host.open_sessions(), host.virtual_sessions(), host.live_sessions()), (40, 40, 2));
        assert_eq!(host.reap_probes(Duration::ZERO), 2);
        assert_eq!(host.live_sessions(), 0, "no process left idle");
        assert_eq!(host.open_sessions(), 40, "every harness session kept");
    }

    /// A server that says, when asked `state`, how many `initialize`s it
    /// was said and whether it heard `notifications/initialized`.
    const COUNTING: &str = r#"inits=0; noted=0
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) inits=$((inits+1)); printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{"listChanged":true}},"serverInfo":{"name":"c"}}}\n' "$id" ;;
    *'notifications/initialized'*) noted=1 ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"a"}]}}\n' "$id" ;;
    *'"change"'*) printf '{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}\n{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
    *'"state"'*) sleep 0.1; printf '{"jsonrpc":"2.0","id":%s,"result":{"inits":%s,"noted":%s}}\n' "$id" "$inits" "$noted" ;;
  esac
done"#;

    /// §4.2: a virtual session is opened, listed and pinged with no process
    /// of its own; its first call makes it live once (however many calls
    /// ask at once), the harness's `initialize` and
    /// `notifications/initialized` said to it first.
    #[tokio::test]
    async fn a_virtual_session_goes_live_once_on_its_first_call() {
        let host = host_with(spec_n(stdio(COUNTING), 1));
        let key: Key = (thread(), server_n(1), "s-1".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap().unwrap();
        host.call(key.clone(), None, initialized(), quiet()).await.unwrap();
        let listed = host.call(key.clone(), None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "a");
        let pong = host.call(key.clone(), None, request(3, "ping"), quiet()).await.unwrap().unwrap();
        assert_eq!(pong, json!({ "jsonrpc": "2.0", "id": 3, "result": {} }));
        assert!(host.table().live.is_empty(), "no process of its own");
        assert_eq!(host.spawned.load(Ordering::Relaxed), 1, "discovery's alone");
        let calls: Vec<_> = (0..4)
            .map(|n| {
                let (host, key) = (host.clone(), key.clone());
                tokio::spawn(async move { host.call(key, Some(&format!("c-{n}")), request(10 + n, "state"), quiet()).await })
            })
            .collect();
        for call in calls {
            let said = call.await.unwrap().unwrap().unwrap();
            assert_eq!((said["result"]["inits"].clone(), said["result"]["noted"].clone()), (json!(1), json!(1)), "{said}");
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "made live once");
        let live = host.table().live.len();
        assert_eq!((live, host.virtual_sessions(), host.open_sessions()), (1, 0, 1));
    }

    /// The hub's own ping of a virtual session starts its server and is
    /// answered by it; one that does not start fails the ping, the session
    /// kept for the next try. A harness's ping still starts nothing.
    #[tokio::test]
    async fn the_hubs_ping_starts_a_virtual_sessions_server_or_fails() {
        let broken = std::env::temp_dir().join(format!("pill-mcp-ping-{}", uuid::Uuid::new_v4().simple()));
        // Its first process, discovery's, starts; none does while `broken`
        // is there.
        let script = format!(
            r#"[ -e '{}' ] && exit 1
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  said=$(printf '%s' "$line" | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2025-06-18","capabilities":{{}},"serverInfo":{{"name":"p"}}}}}}\n' "$id" ;;
    *'"ping"'*) printf '{{"jsonrpc":"2.0","id":"%s","result":{{"by":"server"}}}}\n' "$said" ;;
  esac
done"#,
            broken.display()
        );
        let host = host_with(spec_n(stdio(&script), 1));
        let key: Key = (thread(), server_n(1), "s-1".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap().unwrap();
        let ping = |n: usize| json!({ "jsonrpc": "2.0", "id": format!("{MCP_HUB_PING_ID}{n}"), "method": "ping", "params": {} });
        std::fs::write(&broken, "").unwrap();
        let failed = host.call(key.clone(), Some("mcp-ping-1"), ping(1), quiet()).await;
        assert!(failed.as_ref().is_err_and(|why| why != MCP_SESSION_GONE), "{failed:?}");
        let live = host.table().live.len();
        assert_eq!((live, host.virtual_sessions()), (0, 1), "kept for the next try");
        let own = host.call(key.clone(), None, request(2, "ping"), quiet()).await.unwrap().unwrap();
        assert_eq!(own, json!({ "jsonrpc": "2.0", "id": 2, "result": {} }), "a harness's needs no server");
        std::fs::remove_file(&broken).unwrap();
        let answered = host.call(key.clone(), Some("mcp-ping-2"), ping(2), quiet()).await.unwrap().unwrap();
        assert_eq!(answered["result"]["by"], "server", "{answered}");
        let live = host.table().live.len();
        assert_eq!((live, host.virtual_sessions()), (1, 0));
    }

    /// §4.3: what a server said is forgotten as its catalog entry changes or
    /// goes, and its lists as a live session says one changed; an error is
    /// never kept.
    #[tokio::test]
    async fn what_a_server_said_is_forgotten_when_it_changes_and_never_kept_as_an_error() {
        let host = host_with(spec_n(stdio(COUNTING), 1));
        let open = |n: usize| (thread(), server_n(1), format!("s-{n}"));
        host.call(open(1), None, initialize(), quiet()).await.unwrap();
        host.call(open(2), None, initialize(), quiet()).await.unwrap();
        assert_eq!(host.spawned.load(Ordering::Relaxed), 1, "the second answered from what was kept");
        host.call(open(1), None, request(2, "tools/list"), quiet()).await.unwrap();
        assert_eq!(host.discovery().servers.get(&server_n(1)).map(|found| found.lists.len()), Some(1));
        // A live session says its tools changed: its lists are forgotten.
        host.call(open(1), None, request(3, "change"), quiet()).await.unwrap();
        until("its lists forgotten", || host.discovery().servers.get(&server_n(1)).is_some_and(|found| found.lists.is_empty())).await;
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| !found.inits.is_empty()), "what it said to initialize stays");
        // Its catalog entry changed: all of it forgotten, asked again.
        let changed = McpHostSpec { transport: McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), COUNTING.into()], cwd: None, env: BTreeMap::from([("X".into(), "2".into())]) }, ..spec_n(stdio(COUNTING), 1) };
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![changed] });
        assert!(host.discovery().servers.is_empty(), "a changed server's word forgotten");
        let spawned = host.spawned.load(Ordering::Relaxed);
        host.call(open(3), None, initialize(), quiet()).await.unwrap();
        assert_eq!(host.spawned.load(Ordering::Relaxed), spawned + 1, "asked again");
        host.set_catalog(McpHostCatalog::default());
        assert!(host.discovery().servers.is_empty(), "a removed server's word forgotten");
        assert_eq!(host.live_sessions(), 0);

        // An `initialize` answered with an error, and a list: never kept.
        let refusing = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"refuse"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"no"}}\n' "$id" ;;
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"r"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"no tools"}}\n' "$id" ;;
  esac
done"#;
        let host = host_with(spec_n(stdio(refusing), 2));
        let refused_init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "refuse" } });
        for n in 0..2 {
            let said = host.call((thread(), server_n(2), format!("r-{n}")), None, refused_init.clone(), quiet()).await.unwrap().unwrap();
            assert_eq!(said["error"]["message"], "no", "{said}");
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "asked again: an error is never kept");
        assert_eq!((host.open_sessions(), host.live_sessions()), (0, 0), "nothing kept of a refused opening");
        let key: Key = (thread(), server_n(2), "ok".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        for n in 0..2 {
            let listed = host.call(key.clone(), None, request(5 + n, "tools/list"), quiet()).await.unwrap().unwrap();
            assert_eq!((listed["id"].clone(), listed["error"]["code"].clone()), (json!(5 + n), json!(-32601)), "{listed}");
        }
        assert!(host.discovery().servers.get(&server_n(2)).is_some_and(|found| found.lists.is_empty()), "an error list never kept");
    }

    /// A server slow to say hello (a third of a second), otherwise
    /// answering every request.
    const SLOW_HELLO: &str = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) sleep 0.3; printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"s"}}}\n' "$id" ;;
    *) [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done"#;

    /// §4.4: virtual sessions going live at once never start more than
    /// [`MAX_CONCURRENT_SPAWNS`] at a time over every server, nor more than
    /// [`MAX_CONCURRENT_SPAWNS_PER_SERVER`] of one, nor hold more live
    /// (starting ones counted) than the host's most.
    #[tokio::test]
    async fn going_live_at_once_is_held_to_the_spawn_bound_and_the_live_most() {
        let host = McpHost::new();
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: (1..=3).map(|n| spec_n(stdio(SLOW_HELLO), n)).collect() });
        let everywhere: Vec<Key> = (0..24).map(|n| (thread_n(n % 4), server_n(1 + (n % 3) as u8), format!("s-{n}"))).collect();
        for key in &everywhere {
            host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        }
        assert_eq!(host.virtual_sessions(), 24);
        let go = |host: Arc<McpHost>, keys: Vec<Key>| {
            keys.into_iter()
                .enumerate()
                .map(move |(n, key)| {
                    let host = host.clone();
                    tokio::spawn(async move { host.call(key, Some(&format!("c-{n}")), request(9, "tools/call"), quiet()).await })
                })
                .collect::<Vec<_>>()
        };
        for done in go(host.clone(), everywhere) {
            assert!(done.await.unwrap().is_ok());
        }
        let peak = host.spawning_peak.load(Ordering::Relaxed);
        assert!(peak > MAX_CONCURRENT_SPAWNS_PER_SERVER && peak <= MAX_CONCURRENT_SPAWNS, "at most {MAX_CONCURRENT_SPAWNS} starting at once over three servers: {peak}");
        assert_eq!(host.table().live.len(), 24);

        // One server alone: at most its own share starting at once.
        let keys: Vec<Key> = (0..20).map(|n| (thread_n(n % 4), server_n(1), format!("s-{n}"))).collect();
        let host = host_with(spec_n(stdio(SLOW_HELLO), 1));
        for key in &keys {
            host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        }
        for done in go(host.clone(), keys.clone()) {
            assert!(done.await.unwrap().is_ok());
        }
        let peak = host.spawning_peak.load(Ordering::Relaxed);
        assert!(peak <= MAX_CONCURRENT_SPAWNS_PER_SERVER, "one server's share: {peak}");

        // At most five live: the rest refused, never past it.
        let host = host_with(spec_n(stdio(SLOW_HELLO), 1));
        for key in &keys {
            host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        }
        host.reap_probes(Duration::ZERO);
        host.live_most.store(5, Ordering::Relaxed);
        host.live_peak.store(0, Ordering::Relaxed);
        for done in go(host.clone(), keys) {
            if let Err(why) = done.await.unwrap() {
                assert_eq!(why, TOO_MANY);
            }
        }
        assert!(host.live_peak.load(Ordering::Relaxed) <= 5, "live and starting together: {}", host.live_peak.load(Ordering::Relaxed));
        assert!(host.live_sessions() <= 5);
        assert_eq!(host.table().reserved, 0, "every room taken let go or kept");
    }

    /// §4.5: a live session whose `initialize` is cancelled, dropped, or
    /// answered with an error ends there and then: its process killed, its
    /// room let go.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_whose_initialize_is_cancelled_dropped_or_refused_ends_at_once() {
        for how in ["cancel", "drop"] {
            let file = pid_file();
            let mute = format!("echo $$ > '{}'; while IFS= read -r line; do :; done", file.display());
            let host = host_with(spec_n(stdio(&mute), 1));
            let waiting = {
                let host = host.clone();
                tokio::spawn(async move { host.call((thread(), server_n(1), "s-1".into()), Some("c-1"), initialize(), quiet()).await })
            };
            let pid = pid_in(&file).await;
            assert_eq!((host.table().reserved, host.spawning.load(Ordering::Relaxed)), (1, 1));
            if how == "cancel" {
                host.cancel("c-1");
                assert_eq!(waiting.await.unwrap(), Err(ENDED.to_owned()));
            } else {
                waiting.abort();
                let _ = waiting.await;
            }
            until(&format!("{how}: its process gone"), || gone(pid)).await;
            let table = host.table();
            assert_eq!((table.reserved, table.live.len(), table.probes.len(), table.virtuals.len()), (0, 0, 0, 0), "{how}");
            drop(table);
            assert_eq!(host.spawning.load(Ordering::Relaxed), 0, "{how}");
            assert!(host.calls.lock().unwrap().is_empty(), "{how}");
            let _ = std::fs::remove_file(&file);
        }

        // Answered with an error, directly (a batch) and as discovery.
        let file = pid_file();
        let refusing = format!(
            r#"echo $$ >> '{}'; while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); [ -n "$id" ] && printf '{{"jsonrpc":"2.0","id":%s,"error":{{"code":-32000,"message":"bad"}}}}\n' "$id"; done"#,
            file.display()
        );
        let host = host_with(spec_n(stdio(&refusing), 1));
        let said = host.call((thread(), server_n(1), "s-1".into()), None, json!([initialize()]), quiet()).await.unwrap().unwrap();
        assert_eq!(said[0]["error"]["message"], "bad", "{said}");
        let said = host.call((thread(), server_n(1), "s-2".into()), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(said["error"]["message"], "bad", "{said}");
        assert_eq!((host.live_sessions(), host.open_sessions(), host.table().reserved), (0, 0, 0));
        let pids: Vec<i32> = std::fs::read_to_string(&file).unwrap().lines().map(|pid| pid.trim().parse().unwrap()).collect();
        assert_eq!(pids.len(), 2);
        for pid in pids {
            until("a refused session's process gone", || gone(pid)).await;
        }
        let _ = std::fs::remove_file(&file);
    }

    /// §4.8: a server's `initialize`s are kept and said slow, once a
    /// cooldown: one slow, a slow 95th percentile, a time-out.
    #[tokio::test]
    async fn a_slow_initialize_is_said_once_a_cooldown() {
        let host = host_with(spec_n(stdio(SERVER), 1));
        let hosted = host.hosted(&server_n(1)).unwrap();
        let ms = Duration::from_millis;
        let health = |host: &McpHost| host.init_health().get(&server_n(1)).cloned().unwrap_or_default();

        // One slow.
        host.set_init_health_limits(InitHealthLimits { single: ms(100), p95: Duration::from_secs(3600), cooldown: Duration::from_secs(3600) });
        host.note_init(&hosted, Phase::Direct, ms(10), InitEnd::Answered);
        assert_eq!(health(&host).alerts, 0);
        host.note_init(&hosted, Phase::Probe, ms(150), InitEnd::Answered);
        assert_eq!((health(&host).alerts, health(&host).last_ms), (1, 150));
        host.note_init(&hosted, Phase::Probe, ms(150), InitEnd::Answered);
        assert_eq!((health(&host).alerts, health(&host).suppressed), (1, 1), "within its cooldown: not said again");
        assert_eq!(health(&host).server_name, "notes");

        // A slow 95th percentile, once three are kept.
        let host = host_with(spec_n(stdio(SERVER), 1));
        host.set_init_health_limits(InitHealthLimits { single: Duration::from_secs(3600), p95: ms(50), cooldown: Duration::ZERO });
        host.note_init(&hosted, Phase::Materialize, ms(10), InitEnd::Answered);
        host.note_init(&hosted, Phase::Materialize, ms(60), InitEnd::Answered);
        assert_eq!((health(&host).alerts, health(&host).p95_ms), (0, 0), "two are too few");
        host.note_init(&hosted, Phase::Materialize, ms(10), InitEnd::Answered);
        assert_eq!((health(&host).alerts, health(&host).p95_ms, health(&host).samples), (1, 60, 3));
        for _ in 0..40 {
            host.note_init(&hosted, Phase::Materialize, ms(1), InitEnd::Answered);
        }
        assert_eq!((health(&host).samples, health(&host).p95_ms), (INIT_HEALTH_WINDOW, 1), "its last alone");

        // A time-out, and its cooldown running out.
        let host = host_with(spec_n(stdio(SERVER), 1));
        host.set_init_health_limits(InitHealthLimits { single: Duration::from_secs(3600), p95: Duration::from_secs(3600), cooldown: ms(100) });
        host.note_init(&hosted, Phase::Direct, ms(5), InitEnd::TimedOut);
        host.note_init(&hosted, Phase::Direct, ms(5), InitEnd::TimedOut);
        assert_eq!((health(&host).alerts, health(&host).suppressed, health(&host).timeouts), (1, 1, 2));
        tokio::time::sleep(ms(150)).await;
        host.note_init(&hosted, Phase::Direct, ms(5), InitEnd::Failed);
        assert_eq!((health(&host).alerts, health(&host).failures), (1, 1), "a failure alone is not slow");
        host.note_init(&hosted, Phase::Direct, ms(5), InitEnd::TimedOut);
        assert_eq!(health(&host).alerts, 2, "said again past its cooldown");

        // As a real server stuck starting is (opened live at once: no
        // shared discovery whose waiter may give up first).
        let host = host_with(spec_n(stdio("while IFS= read -r line; do :; done"), 1));
        host.set_waits(100, 1_000);
        assert_eq!(host.call((thread(), server_n(1), "s".into()), None, json!([initialize()]), quiet()).await, Err(TOO_SLOW.to_owned()));
        assert_eq!((health(&host).timeouts, health(&host).alerts), (1, 1));
        assert_eq!(host.live_sessions(), 0);
    }

    /// A server that asks its client something of its own (`roots/list`)
    /// before it lists: a discovery session refuses it at once, so the list
    /// is never stalled waiting on a harness that is not there.
    #[tokio::test]
    async fn a_discovery_session_refuses_its_servers_own_requests_at_once() {
        const ASKS: &str = r#"heard=0; pending=""
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"r"}}}\n' "$id" ;;
    *'notifications/initialized'*) printf '{"jsonrpc":"2.0","id":77,"method":"roots/list"}\n' ;;
    *'"error"'*) heard=1; [ -n "$pending" ] && printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[]}}\n' "$pending" ;;
    *'"tools/list"'*) if [ "$heard" = 1 ]; then printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[]}}\n' "$id"; else pending=$id; fi ;;
  esac
done"#;
        let host = host_with(spec_n(stdio(ASKS), 1));
        host.set_waits(5_000, 3_000);
        let key: Key = (thread(), server_n(1), "s".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        host.call(key.clone(), None, initialized(), quiet()).await.unwrap();
        let listed = host.call(key, None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
        assert_eq!(listed["result"]["tools"], json!([]), "{listed}");
    }

    /// #31026 P2-1: many harnesses opening a server at once share one
    /// discovery: a server that refuses `initialize` is started once and
    /// every one hears its refusal (kept for none); one that never answers
    /// is started once and every one is told so in one handshake's time.
    #[tokio::test]
    async fn sessions_opening_at_once_share_one_discovery_whatever_it_comes_to() {
        let refusing = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  [ -n "$id" ] && printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"not now"}}\n' "$id"
done"#;
        let host = host_with(spec_n(stdio(refusing), 1));
        let opening = |host: &Arc<McpHost>, n: usize| {
            let host = host.clone();
            tokio::spawn(async move { host.call((thread_n(n), server_n(1), format!("s-{n}")), Some(&format!("c-{n}")), initialize(), quiet()).await })
        };
        let all: Vec<_> = (0..20).map(|n| opening(&host, n)).collect();
        for one in all {
            let said = one.await.unwrap().unwrap().unwrap();
            assert_eq!((said["id"].clone(), said["error"]["message"].clone()), (json!(1), json!("not now")), "{said}");
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 1, "started once for all twenty");
        assert!(host.discovery().servers.is_empty(), "a refusal is never kept");
        assert_eq!((host.open_sessions(), host.live_sessions()), (0, 0));

        let host = host_with(spec_n(stdio("while IFS= read -r line; do :; done"), 1));
        host.set_waits(300, 2_000);
        let at = Instant::now();
        let all: Vec<_> = (0..20).map(|n| opening(&host, n)).collect();
        for one in all {
            assert_eq!(one.await.unwrap(), Err(TOO_SLOW.to_owned()));
        }
        let took = at.elapsed();
        assert!(took < Duration::from_millis(1_500), "one handshake's time, not twenty: {took:?}");
        assert_eq!(host.spawned.load(Ordering::Relaxed), 1, "started once for all twenty");
        until("nothing left starting", || host.table().reserved == 0 && host.live_sessions() == 0).await;
    }

    /// #31026 P2-2: one server slow to start holds only its own share of
    /// the starts, never another's; a start not had within the handshake
    /// time is given up on as too slow, and kept as a time-out.
    #[tokio::test]
    async fn a_slow_server_never_starves_another_and_a_start_not_had_in_time_is_too_slow() {
        let slow = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) sleep 3; printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"s"}}}\n' "$id" ;;
  esac
done"#;
        let host = McpHost::new();
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec_n(stdio(slow), 1), spec_n(stdio(SERVER), 2)] });
        let stuck: Vec<_> = (0..8)
            .map(|n| {
                let host = host.clone();
                tokio::spawn(async move { host.call((thread_n(n), server_n(1), format!("s-{n}")), None, json!([initialize()]), quiet()).await })
            })
            .collect();
        until("the slow server's share starting", || host.spawning.load(Ordering::Relaxed) == MAX_CONCURRENT_SPAWNS_PER_SERVER).await;
        let at = Instant::now();
        let opened = host.call((thread(), server_n(2), "healthy".into()), None, initialize(), quiet()).await.unwrap().unwrap();
        let took = at.elapsed();
        assert!(opened["result"]["serverInfo"].is_object(), "{opened}");
        assert!(took < Duration::from_millis(2_000), "never behind the slow server: {took:?}");
        assert!(host.spawning_peak.load(Ordering::Relaxed) <= MAX_CONCURRENT_SPAWNS_PER_SERVER + 1);
        for one in stuck {
            one.abort();
        }

        // Every start of a server taken: one more waits the handshake time
        // at most, holding no room, and is kept as a time-out.
        let host = host_with(spec_n(stdio(SERVER), 1));
        let held = host.server_spawns(&server_n(1)).acquire_many_owned(MAX_CONCURRENT_SPAWNS_PER_SERVER as u32).await.unwrap();
        host.set_waits(150, 1_000);
        let at = Instant::now();
        let said = host.call((thread(), server_n(1), "s".into()), None, json!([initialize()]), quiet()).await;
        assert_eq!(said, Err(TOO_SLOW.to_owned()));
        assert!(at.elapsed() < Duration::from_millis(1_000), "{:?}", at.elapsed());
        assert_eq!((host.spawned.load(Ordering::Relaxed), host.table().reserved), (0, 0), "never started, no room held");
        let health = host.init_health().get(&server_n(1)).cloned().unwrap_or_default();
        assert_eq!((health.timeouts, health.alerts), (1, 1), "{health:?}");
        drop(held);
        host.set_waits(0, 0);
        assert!(host.call((thread(), server_n(1), "s".into()), None, json!([initialize()]), quiet()).await.unwrap().is_some());
    }

    /// #31319 R-P2: a virtual session's `initialize` asked of a server
    /// stuck starting, or one whose every start is taken, through its
    /// shared discovery: the discovery's own handshake time runs out first,
    /// so the time-out is kept and said, and every waiter told so.
    #[tokio::test]
    async fn a_discovery_timing_out_is_kept_as_a_time_out_and_said() {
        let health = |host: &McpHost| host.init_health().get(&server_n(1)).cloned().unwrap_or_default();

        // Stuck starting.
        let host = host_with(spec_n(stdio("while IFS= read -r line; do :; done"), 1));
        host.set_waits(150, 1_000);
        let at = Instant::now();
        assert_eq!(host.call((thread(), server_n(1), "s".into()), None, initialize(), quiet()).await, Err(TOO_SLOW.to_owned()));
        assert!(at.elapsed() < flight_wait(Duration::from_millis(150)) + Duration::from_millis(500), "{:?}", at.elapsed());
        let said = health(&host);
        assert_eq!((said.timeouts, said.failures, said.alerts), (1, 0, 1), "{said:?}");
        until("nothing left live, the discovery forgotten", || host.live_sessions() == 0 && host.table().reserved == 0 && host.flights.lock().unwrap().is_empty()).await;

        // Every start of it taken: never started, no room held.
        let host = host_with(spec_n(stdio(SERVER), 1));
        let held = host.server_spawns(&server_n(1)).acquire_many_owned(MAX_CONCURRENT_SPAWNS_PER_SERVER as u32).await.unwrap();
        host.set_waits(150, 1_000);
        assert_eq!(host.call((thread(), server_n(1), "s".into()), None, initialize(), quiet()).await, Err(TOO_SLOW.to_owned()));
        assert_eq!((host.spawned.load(Ordering::Relaxed), host.table().reserved), (0, 0), "never started, no room held");
        let said = health(&host);
        assert_eq!((said.timeouts, said.failures, said.alerts), (1, 0, 1), "{said:?}");
        drop(held);

        // #34156 M2: its version's making held by another all the while:
        // the wait for it counts against its time, kept as a time-out (not
        // cut short by its waiter's own), never started.
        let host = host_with(spec_n(stdio(SERVER), 1));
        let held = host.probing(&(server_n(1), String::new())).lock_owned().await;
        host.set_waits(150, 1_000);
        let at = Instant::now();
        assert_eq!(host.call((thread(), server_n(1), "s".into()), None, initialize(), quiet()).await, Err(TOO_SLOW.to_owned()));
        assert!(at.elapsed() < flight_wait(Duration::from_millis(150)) + Duration::from_millis(500), "{:?}", at.elapsed());
        assert_eq!((host.spawned.load(Ordering::Relaxed), host.table().reserved), (0, 0), "never started, no room held");
        let said = health(&host);
        assert_eq!((said.timeouts, said.failures, said.alerts), (1, 0, 1), "{said:?}");
        until("the discovery forgotten", || host.flights.lock().unwrap().is_empty()).await;
        drop(held);

        // A waiter's grace is the wait's own at most, and never past the
        // bound.
        assert_eq!(flight_wait(Duration::from_millis(100)), Duration::from_millis(200));
        assert_eq!(flight_wait(Duration::from_secs(15)), Duration::from_secs(15) + FLIGHT_WAIT_GRACE);
    }

    // ------------------- stale answers asked again behind (itm_01MA665FNQAXBG8JG7EJT9RWNT)

    /// A server whose first process answers `initialize` and `tools/list`,
    /// and every later one does `then` instead (its machine busy now, or
    /// its server refusing): `MARKER` says a first one ran.
    const ONCE_THEN: &str = r#"if [ -e 'MARKER' ]; then THEN; exit 0; fi
: > 'MARKER'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"once"}}}\n' "$id" ;;
    *'"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"a"}]}}\n' "$id" ;;
  esac
done"#;

    /// Every later process hangs, answering nothing.
    const THEN_HANG: &str = "while IFS= read -r line; do :; done";

    /// Every later process refuses `initialize`.
    const THEN_REFUSE: &str = r#"while IFS= read -r line; do id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p'); case "$line" in *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"refused now"}}\n' "$id" ;; esac; done"#;

    /// [`ONCE_THEN`]'s marker, removed however its test ends (a panic
    /// included).
    struct Marker(PathBuf);

    impl Drop for Marker {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn once_then(then: &str) -> (McpHostSpec, Marker) {
        let marker = std::env::temp_dir().join(format!("pill-mcp-host-once-{}", uuid::Uuid::new_v4().simple()));
        let script = ONCE_THEN.replace("MARKER", &marker.display().to_string()).replace("THEN", then);
        (spec_n(stdio(&script), 1), Marker(marker))
    }

    /// The incident: past its fresh time, a server slow to start again (a
    /// busy machine) once failed every harness opening it at once. Now
    /// what it said is answered at once, `initialize` and `tools/list`
    /// alike, and asked again behind it; the time-out of that leaves it in
    /// place, still answered.
    #[tokio::test]
    async fn a_stale_answer_is_given_at_once_while_a_slow_server_is_asked_again_behind_it() {
        let (spec, _marker) = once_then(THEN_HANG);
        let host = host_with(spec);
        host.set_waits(300, 1_000);
        host.set_cache_ages(50, 60_000);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        let first = host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(first["result"]["serverInfo"]["name"], "once", "{first}");
        let listed = host.call(open(1), None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "a", "{listed}");
        assert_eq!(host.reap_probes(Duration::ZERO), 1, "no warm discovery left to answer");
        tokio::time::sleep(Duration::from_millis(80)).await;

        for n in 2..4 {
            let at = Instant::now();
            let opened = host.call(open(n), None, initialize(), quiet()).await.unwrap().unwrap();
            assert_eq!(opened["result"], first["result"], "the stale answer, whole: {opened}");
            let listed = host.call(open(n), None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
            assert_eq!((listed["id"].clone(), listed["result"]["tools"][0]["name"].clone()), (json!(2), json!("a")), "{listed}");
            assert!(at.elapsed() < Duration::from_millis(250), "answered at once, never waiting on the server: {:?}", at.elapsed());
            if n == 2 {
                until("asked again behind it, and timed out", || host.refreshes.load(Ordering::Relaxed) >= 2 && host.flights.lock().unwrap().is_empty() && host.init_health().get(&server_n(1)).is_some_and(|h| h.timeouts >= 1)).await;
            }
        }
        assert!(host.spawned.load(Ordering::Relaxed) >= 2, "asked of a new process behind the answer");
        assert_eq!(host.open_sessions(), 3, "every harness session kept");
        until("nothing left starting", || host.table().reserved == 0).await;
    }

    /// A server that refuses its `initialize` when asked again behind a
    /// stale answer has what it said forgotten: the next opening hears its
    /// refusal, never the old answer again.
    #[tokio::test]
    async fn a_server_refusing_when_asked_again_has_its_stale_answer_forgotten() {
        let (spec, _marker) = once_then(THEN_REFUSE);
        let host = host_with(spec);
        host.set_waits(1_000, 1_000);
        host.set_cache_ages(50, 60_000);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        host.reap_probes(Duration::ZERO);
        tokio::time::sleep(Duration::from_millis(80)).await;
        let stale = host.call(open(2), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(stale["result"]["serverInfo"]["name"], "once", "{stale}");
        assert_eq!(host.refreshes.load(Ordering::Relaxed), 1, "asked again behind it");
        // Its refresh joins its flight on a task of its own: what it comes
        // to is waited for, never a flight not yet made.
        until("asked again, refused, what it said forgotten", || host.discovery().servers.get(&server_n(1)).is_none_or(|found| found.inits.is_empty())).await;
        until("the refresh forgotten", || host.flights.lock().unwrap().is_empty()).await;
        let refused = host.call(open(3), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(refused["error"]["message"], "refused now", "{refused}");
    }

    /// Past [`DISCOVERY_STALE_MOST`] what a server said is no longer
    /// answered (it is asked first, as on a first opening) and a sweep
    /// forgets it; within it, a sweep keeps it.
    #[tokio::test]
    async fn an_answer_past_its_stale_most_is_asked_again_first_and_swept() {
        let (spec, _marker) = once_then(THEN_HANG);
        let host = host_with(spec);
        host.set_waits(150, 1_000);
        host.set_cache_ages(20, 400);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        host.reap_probes(Duration::ZERO);
        tokio::time::sleep(Duration::from_millis(60)).await;
        host.sweep(Duration::from_secs(3600));
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| !found.inits.is_empty()), "stale, still kept");
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(host.call(open(2), None, initialize(), quiet()).await, Err(TOO_SLOW.to_owned()), "asked first, as no answer is kept");
        assert_eq!(host.refreshes.load(Ordering::Relaxed), 0);
        host.sweep(Duration::from_secs(3600));
        assert!(host.discovery().servers.is_empty(), "forgotten past its stale most");
        until("nothing left starting", || host.table().reserved == 0 && host.flights.lock().unwrap().is_empty()).await;
    }

    /// Many harnesses opening a server at once past its fresh time are
    /// all answered what it said, and start one discovery behind it
    /// between them, never one each.
    #[tokio::test]
    async fn many_stale_openings_at_once_ask_again_once() {
        let (spec, _marker) = once_then(THEN_HANG);
        let host = host_with(spec);
        host.set_waits(300, 1_000);
        host.set_cache_ages(50, 60_000);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        let first = host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        host.reap_probes(Duration::ZERO);
        tokio::time::sleep(Duration::from_millis(80)).await;
        let opened = futures::future::join_all((2..10).map(|n| host.call(open(n), None, initialize(), quiet()))).await;
        for opened in opened {
            let opened = opened.unwrap().unwrap();
            assert_eq!(opened["result"], first["result"], "the stale answer: {opened}");
        }
        assert_eq!(host.refreshes.load(Ordering::Relaxed), 1, "one discovery behind them all");
        until("asked again, and timed out", || host.flights.lock().unwrap().is_empty() && host.table().reserved == 0).await;
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "the first discovery's and the one behind them");
        assert_eq!(host.open_sessions(), 9);
    }

    /// A list past its fresh time is answered and asked again behind it;
    /// a server refusing the `initialize` of that has what it said to
    /// `initialize` forgotten: the next opening hears its refusal.
    #[tokio::test]
    async fn a_stale_list_asked_again_of_a_refusing_server_forgets_its_initialize() {
        let (spec, _marker) = once_then(THEN_REFUSE);
        let host = host_with(spec);
        host.set_waits(1_000, 1_000);
        host.set_cache_ages(50, 60_000);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        host.call(open(1), None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
        host.reap_probes(Duration::ZERO);
        tokio::time::sleep(Duration::from_millis(80)).await;
        let listed = host.call(open(1), None, request(3, "tools/list"), quiet()).await.unwrap().unwrap();
        assert_eq!((listed["id"].clone(), listed["result"]["tools"][0]["name"].clone()), (json!(3), json!("a")), "the stale list: {listed}");
        assert_eq!(host.refreshes.load(Ordering::Relaxed), 1, "the list asked again behind it");
        until("its initialize refused, what it said forgotten", || host.discovery().servers.get(&server_n(1)).is_none_or(|found| found.inits.is_empty())).await;
        until("the refresh forgotten", || host.flights.lock().unwrap().is_empty()).await;
        let refused = host.call(open(2), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(refused["error"]["message"], "refused now", "{refused}");
    }

    /// An `http` server, its `initialize` answered then failing: what it
    /// said is answered stale while asked again behind it. Asked again
    /// through an outage of the way to it (HTTP 503), what it said stays;
    /// asked again of it refusing (HTTP 401, or a JSON-RPC error of its
    /// own), it is forgotten and the next opening hears the refusal.
    async fn http_stale_then(refusal: Option<&'static str>, keeps: bool) {
        use http_body_util::BodyExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let inits = Arc::new(AtomicU64::new(0));
        let served = inits.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let inits = served.clone();
                tokio::spawn(async move {
                    let service = hyper::service::service_fn(move |request: hyper::Request<hyper::body::Incoming>| {
                        let inits = inits.clone();
                        async move {
                            let body = request.into_body().collect().await.unwrap().to_bytes();
                            let message: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                            let json = |reply: Value| hyper::Response::builder().header("content-type", "application/json").header("mcp-session-id", "http-session-1").body(http_body_util::Full::new(bytes::Bytes::from(reply.to_string()))).unwrap();
                            let response = match message["method"].as_str() {
                                Some("initialize") if inits.fetch_add(1, Ordering::Relaxed) == 0 => json(json!({ "jsonrpc": "2.0", "id": message["id"], "result": { "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": { "name": "h" } } })),
                                Some("initialize") => match refusal {
                                    None => hyper::Response::builder().status(503).body(http_body_util::Full::new(bytes::Bytes::new())).unwrap(),
                                    Some("401") => hyper::Response::builder().status(401).body(http_body_util::Full::new(bytes::Bytes::new())).unwrap(),
                                    Some(said) => json(json!({ "jsonrpc": "2.0", "id": message["id"], "error": { "code": -32000, "message": said } })),
                                },
                                _ => hyper::Response::builder().status(202).body(http_body_util::Full::new(bytes::Bytes::new())).unwrap(),
                            };
                            Ok::<_, std::convert::Infallible>(response)
                        }
                    });
                    let _ = hyper::server::conn::http1::Builder::new().serve_connection(hyper_util::rt::TokioIo::new(stream), service).await;
                });
            }
        });
        let host = host_with(spec_n(McpTransport::Http { url: format!("http://{addr}/mcp"), headers: BTreeMap::new() }, 1));
        host.set_waits(2_000, 2_000);
        host.set_cache_ages(50, 60_000);
        let open = |n: usize| (thread_n(n), server_n(1), format!("s-{n}"));
        let first = host.call(open(1), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(first["result"]["serverInfo"]["name"], "h", "{first}");
        host.reap_probes(Duration::ZERO);
        tokio::time::sleep(Duration::from_millis(80)).await;
        let stale = host.call(open(2), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(stale["result"], first["result"], "{stale}");
        assert_eq!(host.refreshes.load(Ordering::Relaxed), 1);
        until("asked again of it", || inits.load(Ordering::Relaxed) >= 2 && host.flights.lock().unwrap().is_empty()).await;
        let kept = host.discovery().servers.get(&server_n(1)).is_some_and(|found| !found.inits.is_empty());
        assert_eq!(kept, keeps, "refusal {refusal:?}: what it said kept");
        let next = host.call(open(3), None, initialize(), quiet()).await.unwrap().unwrap();
        if keeps {
            assert_eq!(next["result"], first["result"], "an outage leaves the stale answer: {next}");
        } else {
            assert!(next["error"].is_object() && !crate::mcp_http::is_transient_bridge_error(&next), "its refusal heard: {next}");
            assert!(next.get("result").is_none(), "{next}");
        }
    }

    #[tokio::test]
    async fn an_http_outage_behind_a_stale_answer_keeps_it() {
        http_stale_then(None, true).await;
    }

    #[tokio::test]
    async fn an_http_servers_refusal_behind_a_stale_answer_forgets_it() {
        http_stale_then(Some("401"), false).await;
        http_stale_then(Some("refused now"), false).await;
    }

    /// #31319 N1: a discovery session replaced while a list is still asked
    /// of it stays counted live until that list's hold goes, and then ends:
    /// the host's most is never passed under it.
    #[tokio::test]
    async fn a_discovery_session_replaced_while_asked_is_counted_until_it_goes() {
        let host = host_with(spec_n(stdio(SERVER), 1));
        let hosted = host.hosted(&server_n(1)).unwrap();
        host.call((thread(), server_n(1), "s".into()), None, initialize(), quiet()).await.unwrap();
        let key: ProbeKey = (server_n(1), String::new());
        let first = host.table().warm_probe(&key, &hosted.print).expect("its discovery session");
        let first_session = first.0.session.clone();
        assert_eq!(host.live_sessions(), 1);

        // Another made in its place while it is held.
        let said = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let (starting, answer) = host.start_live(&hosted, Phase::Probe, None, said, quiet(), Instant::now()).await.unwrap();
        let second = host.keep_probe(key.clone(), starting, answer).expect("kept");
        assert!(first_session.alive(), "still asked: not ended under its list");
        assert_eq!(host.table().probes.len(), 1);
        assert_eq!((host.live_sessions(), host.table().live_count()), (2, 2), "the replaced one still counted");

        // Both held, the most reached: no room is made past it.
        host.live_most.store(2, Ordering::Relaxed);
        assert!(matches!(host.reserve(false), Err(why) if why == TOO_MANY));
        assert!(host.live_peak.load(Ordering::Relaxed) <= 2);

        // Its last hold goes: it ends, no longer counted.
        drop(first);
        assert!(!first_session.alive(), "ended as its last hold went");
        assert_eq!((host.live_sessions(), host.table().retired_probes.load(Ordering::Acquire)), (1, 0));
        drop(second);
        assert_eq!(host.reap_probes(Duration::ZERO), 1);
        assert_eq!(host.live_sessions(), 0);

        // One not held when replaced ends at once, never counted after.
        let said = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        let (starting, answer) = host.start_live(&hosted, Phase::Probe, None, said.clone(), quiet(), Instant::now()).await.unwrap();
        drop(host.keep_probe(key.clone(), starting, answer));
        let idle = host.table().probes.get(&key).map(|probe| probe.session.clone()).expect("its discovery session");
        let (starting, answer) = host.start_live(&hosted, Phase::Probe, None, said, quiet(), Instant::now()).await.unwrap();
        drop(host.keep_probe(key, starting, answer));
        assert!(!idle.alive(), "ended at once");
        assert_eq!(host.live_sessions(), 1);
    }

    /// #31319 N2/N4: harnesses asking under different protocol versions
    /// keep a discovery session each, never ending each other's; a warm
    /// one is asked at once, never behind any version's making.
    #[tokio::test]
    async fn discovery_sessions_of_different_versions_are_kept_side_by_side() {
        let host = host_with(spec_n(stdio(COUNTING), 1));
        let opening = |version: &str| json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": version } });
        let (old, new): (Key, Key) = ((thread(), server_n(1), "old".into()), (thread(), server_n(1), "new".into()));
        host.call(old.clone(), None, opening("2025-03-26"), quiet()).await.unwrap();
        host.call(new.clone(), None, opening("2025-06-18"), quiet()).await.unwrap();
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "one per version");
        let page = |id: u64, cursor: u64| json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": { "cursor": format!("c{cursor}") } });
        for n in 0..3 {
            for key in [&old, &new] {
                let listed = host.call(key.clone(), None, page(10 + n, n), quiet()).await.unwrap().unwrap();
                assert_eq!(listed["result"]["tools"][0]["name"], "a", "{listed}");
            }
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 2, "never one ending the other's");
        assert_eq!(host.table().probes.len(), 2);
        assert_eq!(host.live_sessions(), 2);

        // Another version's making, or even its own, under way: a warm one
        // is asked at once.
        let other = host.probing(&(server_n(1), "2024-11-05".into()));
        let held_other = other.lock().await;
        let own = host.probing(&(server_n(1), "2025-06-18".into()));
        let held_own = own.lock().await;
        let listed = tokio::time::timeout(Duration::from_secs(2), host.call(new.clone(), None, page(20, 9), quiet())).await.expect("not behind a making").unwrap().unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "a", "{listed}");

        // A version's making held by none, with no session, is forgotten.
        drop(held_other);
        drop(held_own);
        drop(other);
        drop(own);
        assert_eq!(host.reap_probes(Duration::ZERO), 2);
        assert!(host.probing.lock().unwrap().is_empty());
        assert_eq!(host.live_sessions(), 0);
    }

    /// #31319 N3/N8: a catalog sent again moves on only the lists of
    /// servers it changed: a list asked of an unchanged one meanwhile is
    /// still kept.
    #[tokio::test]
    async fn a_catalog_forgets_only_the_lists_of_servers_it_changed() {
        let slow_list = r#"while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"l"}}}\n' "$id" ;;
    *'"tools/list"'*) sleep 0.3; printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"a"}]}}\n' "$id" ;;
  esac
done"#;
        let catalog = |second: McpHostSpec| McpHostCatalog { id: "c".into(), servers: vec![spec_n(stdio(slow_list), 1), second] };
        let host = McpHost::new();
        host.set_catalog(catalog(spec_n(stdio(SERVER), 2)));
        host.forget_lists(&server_n(1));
        host.forget_lists(&server_n(2));
        let gens = |host: &McpHost| (host.list_gen(&server_n(1)), host.list_gen(&server_n(2)));
        let before = gens(&host);
        let key: Key = (thread(), server_n(1), "s".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        let listing = {
            let (host, key) = (host.clone(), key.clone());
            tokio::spawn(async move { host.call(key, None, request(2, "tools/list"), quiet()).await })
        };
        until("the list asked", || host.table().probes.get(&(server_n(1), String::new())).is_some_and(|probe| probe.session.busy())).await;
        // The same catalog again, and one with only the other server changed.
        host.set_catalog(catalog(spec_n(stdio(SERVER), 2)));
        let changed = McpHostSpec { name: "renamed".into(), ..spec_n(stdio(SERVER), 2) };
        host.set_catalog(catalog(changed));
        let after = gens(&host);
        assert_eq!(after.0, before.0, "an unchanged one never moved on");
        assert!(after.1 > before.1, "the changed one moved on");
        let listed = listing.await.unwrap().unwrap().unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "a", "{listed}");
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| found.lists.len() == 1), "an unchanged server's list kept");
        // A removed one's is forgotten.
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec_n(stdio(slow_list), 1)] });
        assert!(!host.discovery().list_gens.contains_key(&server_n(2)));
    }

    /// #34156 N-a: a server removed and added again, under the same print,
    /// moves on to a generation never given before: a list asked of it
    /// before it was removed is never kept.
    #[test]
    fn a_server_added_again_never_comes_back_to_an_old_generation() {
        let host = McpHost::new();
        let catalog = |servers: Vec<McpHostSpec>| McpHostCatalog { id: "c".into(), servers };
        host.set_catalog(catalog(vec![spec_n(stdio(SERVER), 1)]));
        let asked_at = host.list_gen(&server_n(1));
        assert_ne!(asked_at, 0, "an added server moved on");
        host.set_catalog(catalog(vec![]));
        assert!(!host.discovery().list_gens.contains_key(&server_n(1)));
        host.set_catalog(catalog(vec![spec_n(stdio(SERVER), 1)]));
        let now = host.list_gen(&server_n(1));
        assert_ne!(now, asked_at, "never the generation a list was asked under before");
        // Forgotten, removed and added again: still never an old one.
        host.forget_lists(&server_n(1));
        let forgotten = host.list_gen(&server_n(1));
        host.set_catalog(catalog(vec![]));
        host.set_catalog(catalog(vec![spec_n(stdio(SERVER), 1)]));
        let seen = [asked_at, now, forgotten];
        assert!(!seen.contains(&host.list_gen(&server_n(1))), "{seen:?}");
    }

    /// #31319 N7: a discovery is forgotten from the host's flights however
    /// its task ends, a panic included, and never one started in its place.
    #[tokio::test]
    async fn a_discovery_is_forgotten_even_when_its_task_panics() {
        let host = host_with(spec_n(stdio(SERVER), 1));
        let hosted = host.hosted(&server_n(1)).unwrap();
        let id: FlightId = (server_n(1), hosted.print.clone(), FlightKey::Init("v".into()));
        let flying = |host: &Arc<McpHost>| {
            let (told, _) = tokio::sync::watch::channel::<Outcome>(None);
            let told = Arc::new(told);
            host.flights.lock().unwrap().insert(id.clone(), told.clone());
            FlightGuard { host: host.clone(), id: id.clone(), told }
        };
        let guard = flying(&host);
        let mut waiting = guard.told.subscribe();
        let task = tokio::spawn(async move {
            let _guard = guard;
            // Held across a poll, as a discovery holds it, before it panics.
            tokio::task::yield_now().await;
            panic!("a discovery panicked");
        });
        assert!(task.await.unwrap_err().is_panic());
        assert!(host.flights.lock().unwrap().is_empty(), "forgotten as it panicked");
        // #34156 M1: its waiter told it ended, at once: never asked again.
        let told = waiting.wait_for(Option::is_some).await.ok().map(|seen| seen.clone());
        assert_eq!(told, Some(Some(Err(ENDED.to_owned()))), "its waiter told it ended");

        // Its task dropped before it ever ran: forgotten too, its waiter
        // let go (closed, nothing said).
        let guard = flying(&host);
        let mut waiting = guard.told.subscribe();
        drop(async move {
            let _guard = guard;
        });
        assert!(host.flights.lock().unwrap().is_empty(), "forgotten unpolled");
        assert!(waiting.wait_for(Option::is_some).await.is_err(), "nothing said, closed");

        // One replaced by a newer flight, dropped without panicking: its own
        // waiter is let go with nothing said, and the newer one is untouched.
        let stale = flying(&host);
        let mut stale_waiting = stale.told.subscribe();
        let current = flying(&host);
        let still = current.told.subscribe();
        drop(stale);
        assert!(stale_waiting.wait_for(Option::is_some).await.is_err(), "nothing said by one that never panicked, closed");
        assert!(still.borrow().is_none() && !still.has_changed().unwrap(), "the newer flight's waiter untouched");
        assert!(host.flights.lock().unwrap().get(&id).is_some_and(|held| Arc::ptr_eq(held, &current.told)), "only its own forgotten");
        drop(current);
        assert!(host.flights.lock().unwrap().is_empty());
    }

    /// #31026 P2-3: a server saying one of its lists changed (on a live
    /// session of it, or its discovery session) is heard by every virtual
    /// session of it, and what was kept of its lists is forgotten.
    #[tokio::test]
    async fn a_list_changed_reaches_every_virtual_session_of_its_server() {
        let host = host_with(spec_n(stdio(COUNTING), 1));
        let heard = Arc::new(Mutex::new(Vec::<Value>::new()));
        let hearing: Notices = {
            let heard = heard.clone();
            Arc::new(move |message| heard.lock().unwrap().push(message))
        };
        let waiting: Key = (thread(), server_n(1), "waiting".into());
        host.call(waiting.clone(), None, initialize(), hearing.clone()).await.unwrap();
        host.call(waiting.clone(), None, request(2, "tools/list"), hearing.clone()).await.unwrap();
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| !found.lists.is_empty()));
        // Another harness's session goes live and its server says its tools
        // changed.
        let calling: Key = (thread(), server_n(1), "calling".into());
        host.call(calling.clone(), None, initialize(), quiet()).await.unwrap();
        host.call(calling, None, request(3, "change"), quiet()).await.unwrap();
        until("the virtual session told", || heard.lock().unwrap().iter().any(|m| m["method"] == "notifications/tools/list_changed")).await;
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| found.lists.is_empty()), "its lists forgotten");
        assert!(host.table().virtuals.contains_key(&waiting), "still virtual");
    }

    /// #31026 P2-4: a list answered after its server's lists were forgotten
    /// (it changed while the list was asked) is answered, never kept.
    #[tokio::test]
    async fn a_list_answered_after_its_lists_were_forgotten_is_never_kept() {
        let slow_list = r#"n=0
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"l"}}}\n' "$id" ;;
    *'"tools/list"'*) n=$((n+1)); sleep 0.3; printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"v%s"}]}}\n' "$id" "$n" ;;
  esac
done"#;
        let host = host_with(spec_n(stdio(slow_list), 1));
        let key: Key = (thread(), server_n(1), "s".into());
        host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
        let listing = {
            let (host, key) = (host.clone(), key.clone());
            tokio::spawn(async move { host.call(key, None, request(2, "tools/list"), quiet()).await })
        };
        until("the list asked", || host.table().probes.get(&(server_n(1), String::new())).is_some_and(|probe| probe.session.busy())).await;
        host.forget_lists(&server_n(1));
        let listed = listing.await.unwrap().unwrap().unwrap();
        assert_eq!(listed["result"]["tools"][0]["name"], "v1");
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| found.lists.is_empty()), "never kept");
        let again = host.call(key, None, request(3, "tools/list"), quiet()).await.unwrap().unwrap();
        assert_eq!(again["result"]["tools"][0]["name"], "v2", "asked of its server again");
        assert!(host.discovery().servers.get(&server_n(1)).is_some_and(|found| found.lists.len() == 1), "kept once nothing changed");
    }

    /// #31026 M2: an Integration's server's list read by its discovery
    /// session is scrubbed of every value its profile keeps, as it is first
    /// read and as it is answered from what was kept.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_discovered_list_of_an_integrations_server_says_none_of_its_secrets() {
        const KEY: &str = "pplx-synthetic-key-2468013579";
        let data = integration_data("ex-mcp", KEY);
        let spec = integration_spec("ex-mcp", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        for n in 0..2 {
            let key: Key = (thread(), server.clone(), format!("s-{n}"));
            host.call(key.clone(), None, initialize(), quiet()).await.unwrap();
            let listed = host.call(key, None, request(2, "tools/list"), quiet()).await.unwrap().unwrap();
            let text = listed.to_string();
            assert!(text.contains("uses key") && !text.contains(KEY), "{n}: {text}");
        }
        assert_eq!(host.spawned.load(Ordering::Relaxed), 1, "the second answered from what was kept");
        let kept = format!("{:?}", host.discovery().servers.get(&server).map(|found| found.lists.values().map(|(v, _)| v.to_string()).collect::<Vec<_>>()));
        assert!(kept.contains("uses key") && !kept.contains(KEY), "{kept}");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// `McpHost::test` is never answered from what was kept: it starts a
    /// session of its own every time.
    #[tokio::test]
    async fn a_test_always_asks_the_server_itself() {
        let host = host_with(spec_n(stdio(SERVER), 1));
        host.call((thread(), server_n(1), "s".into()), None, initialize(), quiet()).await.unwrap();
        host.call((thread(), server_n(1), "s".into()), None, request(2, "tools/list"), quiet()).await.unwrap();
        let spawned = host.spawned.load(Ordering::Relaxed);
        let found = host.test("t".into(), server_n(1)).await;
        assert_eq!((found.status, found.tool_count), (McpServerStatus::Ok, Some(2)));
        assert_eq!(host.spawned.load(Ordering::Relaxed), spawned + 1);
        assert_eq!(host.open_sessions(), 1, "its own session ended; the harness's stays");
    }

    /// A line of the server's longer than allowed fails what waits and ends
    /// the session; one within it is read whole, across many reads.
    #[tokio::test]
    async fn capped_lines_drop_what_is_too_long_and_keep_what_is_not() {
        let input = format!("{}\nshort\n{}\n", "a".repeat(40), "b".repeat(10));
        let mut reader = tokio::io::BufReader::with_capacity(4, std::io::Cursor::new(input.into_bytes()));
        let mut lines = CappedLines::new(16);
        assert_eq!(lines.next(&mut reader).await.unwrap(), Some(false));
        assert_eq!(lines.next(&mut reader).await.unwrap(), Some(true));
        assert_eq!(lines.line(), b"short");
        assert_eq!(lines.next(&mut reader).await.unwrap(), Some(true));
        assert_eq!(lines.line(), "b".repeat(10).as_bytes());
        assert_eq!(lines.next(&mut reader).await.unwrap(), None);
    }

    /// A tiny MCP server, in shell builtins alone (a confined run runs no
    /// other program), that says the thread its process was told
    /// ([`THREAD_ID_ENV`], `unset` when none), its pid and its `EX_KEY`: in
    /// its answer to `initialize`, and to `owner`.
    const OWNER_SERVER: &str = r#"#!/bin/sh
owner=${PILL_THREAD_ID-unset}
while IFS= read -r line; do
  rest=${line#*\"id\":}; id=${rest%%[!0-9]*}
  case "$line" in
    *'"method":"initialize"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"owner"},"owner":"%s","pid":%s}}\n' "$id" "$owner" "$$" ;;
    *'"method":"tools/list"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"t"}]}}\n' "$id" ;;
    *'"method":"owner"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{"owner":"%s","pid":%s,"key":"%s"}}\n' "$id" "$owner" "$$" "${EX_KEY-}" ;;
  esac
done
"#;

    /// What `key`'s process says of itself ([`OWNER_SERVER`]'s `owner`),
    /// its session made live by asking.
    async fn told(host: &McpHost, key: &Key) -> Value {
        let said = host.call(key.clone(), None, request(7, "owner"), quiet()).await.unwrap().unwrap();
        said["result"].clone()
    }

    /// Thread A's session, closed and opened again, and thread B's, each
    /// opened as a harness opens one: every process (a new one each time)
    /// told its own thread, over any its spec set; the shared discovery
    /// session that answered their `initialize` told none. What each said.
    async fn each_told_its_thread(host: &McpHost, server: &McpServerId) -> Vec<Value> {
        let (a, b) = (thread_n(1), thread_n(2));
        let first: Key = (a.clone(), server.clone(), "s-1".into());
        let opened = host.call(first.clone(), None, initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["owner"], "unset", "discovery's process is no thread's: {opened}");
        let one = told(host, &first).await;
        assert_eq!(one["owner"], a.as_str(), "{one}");
        assert_eq!(host.close(&a, server, Some("s-1")), 1);
        let again: Key = (a.clone(), server.clone(), "s-2".into());
        host.call(again.clone(), None, initialize(), quiet()).await.unwrap();
        let two = told(host, &again).await;
        assert_eq!(two["owner"], a.as_str(), "the same thread's once it reconnects: {two}");
        assert_ne!(two["pid"], one["pid"], "a new process");
        let other: Key = (b.clone(), server.clone(), "s-1".into());
        let opened = host.call(other.clone(), None, initialize(), quiet()).await.unwrap().unwrap();
        // Thread A's processes going live never answer another thread's
        // opening: what discovery's said, no thread's.
        assert_eq!(opened["result"]["owner"], "unset", "thread B never hears thread A's process: {opened}");
        let three = told(host, &other).await;
        assert_eq!(three["owner"], b.as_str(), "{three}");
        assert_ne!(three["pid"], two["pid"]);
        vec![one, two, three]
    }

    /// A session opened at once (a batch's way) is its thread's; a test's
    /// (`McpHost::test`, [`TEST_THREAD`]) no thread's.
    async fn direct_and_test_told(host: &Arc<McpHost>, server: &McpServerId) {
        let hosted = host.hosted(server).unwrap();
        let direct: Key = (thread_n(3), server.clone(), "d-1".into());
        host.open_direct(&direct, &hosted, initialize(), quiet(), None).await.unwrap();
        assert_eq!(told(host, &direct).await["owner"], thread_n(3).as_str());
        host.close(&direct.0, &direct.1, None);
        let test: Key = (ThreadId::parse(TEST_THREAD).unwrap(), server.clone(), "pill-test-owner".into());
        host.try_server(&test, &hosted, quiet()).await.unwrap();
        assert_eq!(told(host, &test).await["owner"], "unset", "a test's session is no thread's");
        host.close(&test.0, &test.1, None);
        assert_eq!(host.test("t-owner".into(), server.clone()).await.status, McpServerStatus::Ok);
    }

    /// A `stdio` server's process is told the thread whose session it is
    /// (the same across a reconnect, another for another thread, opened
    /// virtually or at once), over the one its spec tries to set; its
    /// shared discovery session and a test's are told none.
    #[tokio::test]
    async fn a_stdio_servers_process_is_told_the_thread_it_serves() {
        let spoofed = McpTransport::Stdio { command: "sh".into(), args: vec!["-c".into(), OWNER_SERVER.into()], cwd: None, env: BTreeMap::from([(THREAD_ID_ENV.to_owned(), "thr_spoofed".to_owned())]) };
        let spec = spec(spoofed, &[("TOKEN", "synthetic-token")]);
        let server = spec.id.clone();
        let host = host_with(spec);
        each_told_its_thread(&host, &server).await;
        direct_and_test_told(&host, &server).await;
        // Whatever a start is said to be for: discovery's is no thread's,
        // nor a test's.
        let hosted = host.hosted(&server).unwrap();
        let (mine, test) = (thread_n(4), ThreadId::parse(TEST_THREAD).unwrap());
        for (phase, thread, want) in [(Phase::Probe, Some(&mine), "unset"), (Phase::Direct, Some(&test), "unset"), (Phase::Direct, None, "unset"), (Phase::Materialize, Some(&mine), mine.as_str())] {
            let (_starting, answer) = host.start_live(&hosted, phase, thread, initialize(), quiet(), Instant::now()).await.unwrap();
            assert_eq!(answer["result"]["owner"], want, "{phase:?}: {answer}");
        }
    }

    /// An Integration's `stdio_mcp` server's process (held in the OS's
    /// sandbox too, where this machine can) is told the thread whose
    /// session it is; its shared discovery session and a test's none. Its
    /// profile's secret is still scrubbed from what it says; its thread is
    /// not a secret. A run that declares the variable itself (its defaults,
    /// its profile's values or a secret's) is refused before anything
    /// starts (#33729 M3): it is the host's alone to set.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_integration_servers_process_is_told_the_thread_it_serves() {
        const KEY: &str = "pplx-synthetic-owner-key-0123456789";
        let data = integration_data_with("ex-owner", KEY, OWNER_SERVER);
        assert!(pill_proto::integrations_exec::HOST_SET_ENV.contains(&THREAD_ID_ENV), "reserved from every manifest");
        let spoofing: [fn(&mut pill_proto::integrations_exec::IntegrationRunSpec); 3] = [
            |run| run.env_defaults = [(THREAD_ID_ENV.to_owned(), "thr_spoofed".to_owned())].into(),
            |run| run.profile_env = [(THREAD_ID_ENV.to_owned(), "thr_spoofed".to_owned())].into(),
            |run| run.secret_envs.push(THREAD_ID_ENV.to_owned()),
        ];
        for spoof in spoofing {
            let mut run = integration_spec("ex-owner", false).integration.unwrap();
            spoof(&mut run);
            let refused = prepare_integration(&run, &data, PREPARE_WAIT).await.map(|_| ()).unwrap_err();
            assert!(refused.contains(THREAD_ID_ENV), "{refused}");
        }
        // Said, so a run shows which it held.
        println!("can_confine={}", crate::integrations::can_confine());
        let ways: &[bool] = if crate::integrations::can_confine() { &[false, true] } else { &[false] };
        for &proxied in ways {
            let spec = integration_spec("ex-owner", proxied);
            let server = spec.id.clone();
            let host = McpHost::new();
            host.set_data(data.clone());
            host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
            for said in each_told_its_thread(&host, &server).await {
                let key = said["key"].as_str().unwrap_or_default();
                assert!(!key.is_empty() && !said.to_string().contains(KEY), "proxied={proxied}: its secret set and scrubbed: {said}");
            }
            direct_and_test_told(&host, &server).await;
        }
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    // ------------------------------- an Integration's program upgraded in place

    /// A `stdio_mcp` integration server at `version`: needs its key, lists
    /// one tool named for its version, and says its version from a call.
    #[cfg(unix)]
    fn versioned_server(version: &str) -> String {
        format!(
            r#"#!/bin/sh
[ -z "$EX_KEY" ] && exit 1
while IFS= read -r line; do
  rest=${{line#*\"id\":}}; id=${{rest%%[!0-9]*}}
  case "$line" in
    *'"method":"initialize"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"protocolVersion":"2025-06-18","capabilities":{{}},"serverInfo":{{"name":"ex","version":"{version}"}}}}}}\n' "$id" ;;
    *'"method":"tools/list"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"tools":[{{"name":"{version}_tool"}}]}}}}\n' "$id" ;;
    *'"method":"tools/call"'*) printf '{{"jsonrpc":"2.0","id":%s,"result":{{"content":[{{"type":"text","text":"from {version}"}}]}}}}\n' "$id" ;;
  esac
done
"#
        )
    }

    /// `<data>/integrations/installs/dev.pill.example/<version>/<program>`,
    /// written as the server at `version`.
    #[cfg(unix)]
    fn install_version(data: &Path, program: &str, version: &str) -> PathBuf {
        let dir = data.join(crate::integrations::DIR).join("installs").join("dev.pill.example").join(version);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(program);
        crate::test_files::write_executable(&file, versioned_server(version));
        file
    }

    /// `<data>/integrations/bin/<program>` turned to `target`, as an
    /// install links it: made beside it and moved into place.
    #[cfg(unix)]
    fn relink(data: &Path, program: &str, target: &Path) {
        let bin = data.join(crate::integrations::DIR).join(crate::integrations::BIN);
        let fresh = bin.join(format!(".{program}.fresh"));
        std::os::unix::fs::symlink(target, &fresh).unwrap();
        std::fs::rename(&fresh, bin.join(program)).unwrap();
    }

    #[cfg(unix)]
    fn tool_names(listed: &Value) -> Vec<String> {
        listed["result"]["tools"].as_array().into_iter().flatten().filter_map(|tool| tool["name"].as_str().map(str::to_owned)).collect()
    }

    /// `itm_01MA86QCQHGGAMRJPJGMTV9AY8`: what an install order's answer does
    /// to a live stdio MCP session on the node (`integrations::take`). A
    /// built-in connected at v1, its pin bumped to v2: an install that
    /// failed or was refused (its link still at v1) ends nothing, and v1
    /// keeps answering; installed (the link turned to v2), its stale v1
    /// sessions end and the next session runs v2 at once; the same answer
    /// again (v2 reconciled on a new connection) ends nothing more.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_install_answered_for_a_bumped_pin_recycles_its_stale_sessions_only_once_installed() {
        use pill_proto::integrations_exec::IntegrationResult;
        let data = integration_data_with("ex-mcp", "synthetic-key-0123", "#!/bin/sh\nexit 1\n");
        let bin = data.join(crate::integrations::DIR).join(crate::integrations::BIN);
        std::fs::remove_file(bin.join("ex-mcp")).unwrap();
        let v1 = install_version(&data, "ex-mcp", "v1");
        let v2 = install_version(&data, "ex-mcp", "v2");
        relink(&data, "ex-mcp", &v1);
        let spec = integration_spec("ex-mcp", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] });
        let first: Key = (thread(), server.clone(), "s-1".into());
        let opened = host.call(first.clone(), Some("c-1"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v1");
        // Listed and called, so its discovery's session and its own are both
        // up before any is counted.
        let listed = host.call(first.clone(), Some("c-2"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(tool_names(&listed), ["v1_tool"]);
        let called = host.call(first.clone(), Some("c-3"), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "v1_tool" } }), quiet()).await.unwrap().unwrap();
        assert!(called.to_string().contains("from v1"), "{called}");
        assert_eq!(host.live_sessions(), 2, "its discovery session and the harness's, live");

        // Failed, refused, or not an install's answer at all: nothing ends.
        let failed = IntegrationResult::Installed { installed: false, version: None, reason: Some("the download was not the bytes pinned".into()) };
        let refused = IntegrationResult::Refused { reason: "unpinned version".into() };
        for answer in [&failed, &refused] {
            assert_eq!(crate::integrations::refresh_after_install(&host, &data, "ex-mcp", answer), (RefreshReport::default(), 0), "{answer:?}");
        }
        assert_eq!(host.live_sessions(), 2, "no session ended");
        let still = host.call(first.clone(), Some("c-4"), json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "v1_tool" } }), quiet()).await.unwrap().unwrap();
        assert!(still.to_string().contains("from v1"), "v1 keeps answering: {still}");

        // Installed: the link is at v2, and v1's sessions end.
        relink(&data, "ex-mcp", &v2);
        let installed = IntegrationResult::Installed { installed: true, version: Some("v2".into()), reason: None };
        let (refreshed, syncs) = crate::integrations::refresh_after_install(&host, &data, "ex-mcp", &installed);
        assert_eq!(refreshed, RefreshReport { servers: 1, ended_sessions: 2 }, "v1's harness session and its discovery's ended");
        assert_eq!(syncs, 0, "no WhatsApp sync runs it");
        assert_eq!(host.live_sessions(), 0);
        assert_eq!(host.call(first.clone(), None, json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }), quiet()).await, Err(MCP_SESSION_GONE.to_owned()), "v1's session is gone");
        let second: Key = (thread(), server.clone(), "s-2".into());
        let opened = host.call(second.clone(), Some("c-5"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v2", "the next session runs v2 at once");
        let listed = host.call(second.clone(), Some("c-6"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(tool_names(&listed), ["v2_tool"]);

        // v2 answered again (reconciled on a new connection): nothing ends.
        let live = host.live_sessions();
        assert_eq!(crate::integrations::refresh_after_install(&host, &data, "ex-mcp", &installed), (RefreshReport::default(), 0));
        assert_eq!(host.live_sessions(), live);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// `itm_01MA9M1BW7XP1QHZ25VQW80648`: an Integration's server whose
    /// program an install upgraded in place. Refreshed with its program as
    /// it was, nothing is touched (its sessions and what it said kept);
    /// turned to v2, its discovery and live sessions end, what v1 said is
    /// forgotten, its lists move on, and the next session lists and calls
    /// v2 at once. A catalog set again prints the server from what is
    /// linked now too.
    #[cfg(unix)]
    #[tokio::test]
    async fn an_integrations_server_upgraded_in_place_is_started_again_from_its_new_program() {
        let data = integration_data_with("ex-mcp", "synthetic-key-0123", "#!/bin/sh\nexit 1\n");
        let bin = data.join(crate::integrations::DIR).join(crate::integrations::BIN);
        std::fs::remove_file(bin.join("ex-mcp")).unwrap();
        let v1 = install_version(&data, "ex-mcp", "v1");
        let v2 = install_version(&data, "ex-mcp", "v2");
        relink(&data, "ex-mcp", &v1);
        let spec = integration_spec("ex-mcp", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] });
        let first: Key = (thread(), server.clone(), "s-1".into());
        let opened = host.call(first.clone(), Some("c-1"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v1");
        let listed = host.call(first.clone(), Some("c-2"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(tool_names(&listed), ["v1_tool"]);
        let called = host.call(first.clone(), Some("c-3"), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "v1_tool" } }), quiet()).await.unwrap().unwrap();
        assert!(called.to_string().contains("from v1"), "{called}");
        assert_eq!(host.live_sessions(), 2, "its discovery session and the harness's, live");
        assert!(host.discovery().servers.contains_key(&server), "what it said, kept");
        let gen_before = host.list_gen(&server);
        let print_before = host.hosted(&server).unwrap().print.clone();

        // The same version reconciled again: nothing changes.
        relink(&data, "ex-mcp", &v1);
        assert_eq!(host.refresh_integration_program("ex-mcp"), RefreshReport::default());
        assert_eq!(host.refresh_integration_program("another-program"), RefreshReport::default());
        assert_eq!(host.live_sessions(), 2, "no session ended");
        assert!(host.discovery().servers.contains_key(&server), "nothing forgotten");
        assert_eq!(host.list_gen(&server), gen_before);
        assert_eq!(host.hosted(&server).unwrap().print, print_before);
        let again = host.call(first.clone(), Some("c-4"), json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "v1_tool" } }), quiet()).await.unwrap().unwrap();
        assert!(again.to_string().contains("from v1"), "the same live session: {again}");

        // Upgraded to v2: started again from it.
        relink(&data, "ex-mcp", &v2);
        let refreshed = host.refresh_integration_program("ex-mcp");
        assert_eq!(refreshed, RefreshReport { servers: 1, ended_sessions: 2 });
        assert_eq!(host.live_sessions(), 0, "its discovery and live sessions ended");
        assert_eq!(host.open_sessions(), 0);
        assert!(!host.discovery().servers.contains_key(&server), "what v1 said is forgotten");
        assert!(host.list_gen(&server) > gen_before, "a list asked of v1 is never kept");
        assert_ne!(host.hosted(&server).unwrap().print, print_before);
        assert_eq!(host.call(first.clone(), None, json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/list" }), quiet()).await, Err(MCP_SESSION_GONE.to_owned()), "v1's session is gone: its harness opens it again");
        let second: Key = (thread(), server.clone(), "s-2".into());
        let opened = host.call(second.clone(), Some("c-5"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v2");
        let listed = host.call(second.clone(), Some("c-6"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(tool_names(&listed), ["v2_tool"]);
        let called = host.call(second.clone(), Some("c-7"), json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "v2_tool" } }), quiet()).await.unwrap().unwrap();
        assert!(called.to_string().contains("from v2"), "{called}");
        // Refreshed again at v2: nothing more.
        assert_eq!(host.refresh_integration_program("ex-mcp"), RefreshReport::default());
        assert_eq!(host.live_sessions(), 2);

        // The hub's catalog set again, its spec the same: printed from what
        // is linked now (turned back to v1 by hand), so v1 runs.
        relink(&data, "ex-mcp", &v1);
        assert_eq!(host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] }), 1, "the harness's session ended");
        assert_eq!(host.live_sessions(), 0);
        let third: Key = (thread(), server.clone(), "s-3".into());
        host.call(third.clone(), Some("c-8"), initialize(), quiet()).await.unwrap().unwrap();
        let listed = host.call(third.clone(), Some("c-9"), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), quiet()).await.unwrap().unwrap();
        assert_eq!(tool_names(&listed), ["v1_tool"]);
        // Set again unchanged: no session of it ends.
        let live = host.live_sessions();
        assert_eq!(host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec] }), 0);
        assert_eq!(host.live_sessions(), live);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// A server that is no Integration's, or whose program is not in the
    /// node's installs, prints as its spec alone.
    #[test]
    fn only_an_installed_integration_program_is_in_its_print() {
        let plain = spec(stdio(SERVER), &[]);
        let dir = std::env::temp_dir().join(format!("pill-mcp-print-{}", uuid::Uuid::new_v4().simple()));
        assert_eq!(print_of(&plain, Some(&dir)), print_of(&plain, None));
        let integration = integration_spec("not-installed-here", false);
        assert_eq!(print_of(&integration, Some(&dir)), print_of(&integration, None));
        assert_eq!(program_identity(&integration, Some(&dir)), None);
    }

    /// R2-M1: a catalog set while an install turns the program's link can
    /// print the server from what was linked before, in another `Arc`.
    /// The refresh read before it still puts its fresh print in place, so
    /// the sessions started from the old program end.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_refresh_still_moves_a_server_a_catalog_set_meanwhile_printed_from_the_old_program() {
        let data = integration_data_with("ex-mcp", "synthetic-key-0123", "#!/bin/sh\nexit 1\n");
        std::fs::remove_file(data.join(crate::integrations::DIR).join(crate::integrations::BIN).join("ex-mcp")).unwrap();
        let v1 = install_version(&data, "ex-mcp", "v1");
        let v2 = install_version(&data, "ex-mcp", "v2");
        relink(&data, "ex-mcp", &v1);
        let spec = integration_spec("ex-mcp", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] });
        let key: Key = (thread(), server.clone(), "s-1".into());
        let opened = host.call(key.clone(), Some("c-1"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v1");
        let live = host.live_sessions();
        assert!(live >= 1, "a session runs v1");
        let v1_print = host.hosted(&server).unwrap().print.clone();

        // Linked to v2: the refresh reads its servers and prints them again.
        relink(&data, "ex-mcp", &v2);
        let changed = host.reprint("ex-mcp");
        assert_eq!(changed.len(), 1);
        let v2_print = changed[0].2.print.clone();
        assert_ne!(v2_print, v1_print);
        // Meanwhile a catalog set hosts it again, in another `Arc`, printed
        // from v1 (read before the link turned): its sessions kept.
        host.catalog().insert(server.clone(), Arc::new(Hosted { spec: spec.clone(), print: v1_print.clone() }));
        assert!(!Arc::ptr_eq(&host.hosted(&server).unwrap(), &changed[0].1));

        let report = host.swap_reprinted(changed);
        assert_eq!(report, RefreshReport { servers: 1, ended_sessions: live });
        assert_eq!(host.hosted(&server).unwrap().print, v2_print, "hosted under v2's print");
        assert_eq!(host.live_sessions(), 0, "v1's sessions ended");
        let again: Key = (thread(), server.clone(), "s-2".into());
        let opened = host.call(again, Some("c-2"), initialize(), quiet()).await.unwrap().unwrap();
        assert_eq!(opened["result"]["serverInfo"]["version"], "v2");
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    /// R2-M1: a refresh read at v2, put in place after a newer refresh
    /// moved the server to v3, never turns it back to v2; one whose spec
    /// a catalog set changed meanwhile is never overwritten either.
    #[cfg(unix)]
    #[test]
    fn a_late_refresh_never_turns_back_a_newer_print_or_overwrites_a_changed_spec() {
        let data = integration_data_with("ex-mcp", "synthetic-key-0123", "#!/bin/sh\nexit 1\n");
        std::fs::remove_file(data.join(crate::integrations::DIR).join(crate::integrations::BIN).join("ex-mcp")).unwrap();
        let v1 = install_version(&data, "ex-mcp", "v1");
        let v2 = install_version(&data, "ex-mcp", "v2");
        let v3 = install_version(&data, "ex-mcp", "v3");
        relink(&data, "ex-mcp", &v1);
        let spec = integration_spec("ex-mcp", false);
        let server = spec.id.clone();
        let host = McpHost::new();
        host.set_data(data.clone());
        host.set_catalog(McpHostCatalog { id: "c".into(), servers: vec![spec.clone()] });
        let v1_print = host.hosted(&server).unwrap().print.clone();

        // Refresh A reads at v2; refresh B, at v3, is put in place first.
        relink(&data, "ex-mcp", &v2);
        let late = host.reprint("ex-mcp");
        assert_eq!(late.len(), 1);
        relink(&data, "ex-mcp", &v3);
        let newer = host.reprint("ex-mcp");
        let v3_print = newer[0].2.print.clone();
        assert_eq!(host.swap_reprinted(newer).servers, 1);
        assert_eq!(host.hosted(&server).unwrap().print, v3_print);
        // A, put in place now, is left out: v3 stays.
        assert_eq!(host.swap_reprinted(late), RefreshReport::default());
        assert_eq!(host.hosted(&server).unwrap().print, v3_print, "never turned back to v2");
        assert_ne!(v3_print, v1_print);

        // A refresh read at v1, then a catalog set changes its spec (even
        // under the very print it was read with): the new spec stays.
        relink(&data, "ex-mcp", &v1);
        let read = host.reprint("ex-mcp");
        assert_eq!(read.len(), 1);
        let was_print = read[0].1.print.clone();
        let renamed = McpHostSpec { name: "renamed".into(), ..spec.clone() };
        host.catalog().insert(server.clone(), Arc::new(Hosted { spec: renamed.clone(), print: was_print.clone() }));
        assert_eq!(host.swap_reprinted(read), RefreshReport::default());
        let hosted = host.hosted(&server).unwrap();
        assert!(hosted.spec == renamed, "the changed spec is kept");
        assert_eq!(hosted.print, was_print);
        let _ = std::fs::remove_dir_all(data.parent().unwrap());
    }

    // ------------------------------------------------ triggers' polls

    /// An Integration's server for triggers' polls: it notes each start's pid
    /// and every line it hears in its folder, says no hello while `hold` is
    /// there, and answers `tools/list` and `tools/call` as the snippets
    /// `list` and `call` there say (`$id` and `$line` the request's).
    #[cfg(unix)]
    const POLLED: &str = r##"#!/bin/sh
S="%S%"
echo $$ >> "$S/starts"
says() { printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$1"; }
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$S/heard"
  rest=${line#*\"id\":}; id=${rest%%,*}
  case "$line" in
    *'"method":"initialize"'*) while [ -e "$S/hold" ]; do sleep 0.05; done; says '{"protocolVersion":"2025-06-18","capabilities":{}}' ;;
    *'"method":"tools/list"'*) . "$S/list" ;;
    *'"method":"tools/call"'*) . "$S/call" ;;
  esac
done
"##;

    /// A host of `POLLED` servers, one for each of `ids`, each a run of its
    /// own of the same profile.
    #[cfg(unix)]
    struct PolledHost {
        data: PathBuf,
        host: Arc<McpHost>,
        servers: Vec<McpHostSpec>,
    }

    #[cfg(unix)]
    impl PolledHost {
        fn new(key: &str, servers: u8) -> PolledHost {
            let state = pid_file();
            std::fs::create_dir_all(&state).unwrap();
            let data = integration_data_with("ex-polled", key, &POLLED.replace("%S%", &state.to_string_lossy()));
            let folder = data.parent().unwrap().join("state");
            std::os::unix::fs::symlink(&state, &folder).unwrap();
            let servers: Vec<McpHostSpec> = (1..=servers)
                .map(|n| {
                    let mut one = McpHostSpec { id: server_n(n), ..integration_spec("ex-polled", false) };
                    one.integration.as_mut().unwrap().prefix_args = vec![format!("--server={n}")];
                    one
                })
                .collect();
            let host = McpHost::new();
            host.set_data(data.clone());
            host.set_catalog(McpHostCatalog { id: "c".into(), servers: servers.clone() });
            let made = PolledHost { data, host, servers };
            made.put("list", r#"says '{"tools":[{"name":"look","annotations":{"readOnlyHint":true}}]}'"#);
            made.put("call", r#"says '{"content":[]}'"#);
            made
        }

        fn at(&self, file: &str) -> PathBuf {
            self.data.parent().unwrap().join("state").join(file)
        }

        fn put(&self, file: &str, text: &str) {
            std::fs::write(self.at(file), text).unwrap();
        }

        fn lines(&self, file: &str) -> Vec<String> {
            std::fs::read_to_string(self.at(file)).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        /// One poll of the `n`th server's (from 1), in a task of its own.
        fn poll(&self, n: usize) -> tokio::task::JoinHandle<Result<Polled, String>> {
            let (host, run) = (self.host.clone(), self.servers[n - 1].integration.clone().unwrap());
            tokio::spawn(async move { host.poll_tool(&run, &McpPollRun { tool_name: "look".into(), ..McpPollRun::default() }, serde_json::Map::new()).await.map_err(|why| why.whole().to_owned()) })
        }

        /// A thread's session with the `n`th server, live at once.
        async fn opened(&self, n: usize, notices: Notices) -> Key {
            let key: Key = (thread_n(n), self.servers[n - 1].id.clone(), format!("s-{n}"));
            assert!(self.host.call(key.clone(), None, json!([initialize()]), notices).await.unwrap().is_some());
            key
        }

        fn live(&self, key: &Key) -> bool {
            self.host.table().live.get(key).is_some_and(|session| session.alive())
        }
    }

    #[cfg(unix)]
    impl Drop for PolledHost {
        fn drop(&mut self) {
            let _ = std::fs::canonicalize(self.at("")).map(std::fs::remove_dir_all);
            let _ = std::fs::remove_dir_all(self.data.parent().unwrap());
        }
    }

    /// Well within [`POLL_YIELD_MOST`], which a poll that waits for what is
    /// no longer coming waits out.
    #[cfg(unix)]
    async fn soon<T>(what: &str, done: tokio::task::JoinHandle<T>) -> T {
        tokio::time::timeout(Duration::from_secs(20), done).await.unwrap_or_else(|_| panic!("{what}: not in time")).unwrap()
    }

    /// With as many sessions live as this host keeps, a poll takes another
    /// idle poll's room and never a harness's, idle or not: it waits for one.
    /// A harness's takes the polls' first, then another's.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_poll_never_ends_a_harnesss_session_for_its_room() {
        let p = PolledHost::new("no-secret-here", 4);
        let one = p.opened(1, quiet()).await;
        soon("a poll", p.poll(2)).await.unwrap();
        p.host.live_most.store(2, Ordering::Relaxed);
        // The harness's idle far longer than the other poll's.
        tokio::time::sleep(Duration::from_millis(50)).await;
        soon("another server's poll", p.poll(3)).await.unwrap();
        assert!(p.live(&one), "the harness's stays");
        assert_eq!(p.host.table().polls.keys().cloned().collect::<Vec<_>>(), [server_n(3)], "the idle poll's went");

        // A poll under way there, between two requests, is not idle.
        let held = Polling::new(p.host.table().polls[&server_n(3)].session.clone());
        assert_eq!(p.host.reserve(true).err().as_deref(), Some(TOO_MANY));
        drop(held);

        // A harness's starts: the poll's goes, not the other harness's.
        let four = p.opened(4, quiet()).await;
        assert!(p.live(&one) && p.live(&four) && p.host.table().polls.is_empty());
        // Nothing but harnesses' left, both idle: a poll has no room, and
        // waits; a harness has the one idle longest.
        assert_eq!(p.host.reserve(true).err().as_deref(), Some(TOO_MANY));
        let waiting = p.poll(2);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(!waiting.is_finished() && p.live(&one) && p.live(&four), "it waits");
        assert_eq!(p.host.close(&four.0, &four.1, None), 1);
        soon("the poll, once there is room", waiting).await.unwrap();
        assert!(p.live(&one));
        assert_eq!(p.host.reap_polls(Duration::ZERO), 1);
        let four = p.opened(4, quiet()).await;
        drop(p.host.reserve(false).unwrap());
        assert!(!p.live(&one) && p.live(&four), "a harness's start may end the idlest");
        assert_eq!(p.host.table().reserved, 0);
    }

    /// A place its sandbox has few of is taken from an idle session that
    /// holds one, and from no other: for a trigger's poll, never a harness's.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_place_is_taken_from_an_idle_session_that_holds_one() {
        let p = PolledHost::new("no-secret-here", 3);
        let (one, two) = (p.opened(1, quiet()).await, p.opened(2, quiet()).await);
        soon("a poll", p.poll(3)).await.unwrap();
        assert!(!p.host.end_idle_placed(false), "none holds a place");
        p.host.table().live[&two].placed.store(true, Ordering::Release);
        p.host.table().polls[&server_n(3)].session.placed.store(true, Ordering::Release);
        assert!(p.host.end_idle_placed(true) && p.host.table().polls.is_empty());
        assert!(!p.host.end_idle_placed(true), "a poll takes no harness's");
        assert!(p.live(&one) && p.live(&two));
        assert!(p.host.end_idle_placed(false));
        assert!(p.live(&one) && !p.live(&two), "the one that held a place, not the one idle longest");
    }

    /// A session over already, still in the table as its server is torn
    /// down, is never the one ended for a place, idle longest though it is:
    /// a live one that holds a place is.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_that_is_over_is_never_the_one_ended_for_a_place() {
        let p = PolledHost::new("no-secret-here", 5);
        let over = |session: &Session| {
            session.placed.store(true, Ordering::Release);
            session.closed.store(true, Ordering::Release);
        };
        // The harness's own: the first idle longest, and over.
        let (one, two) = (p.opened(1, quiet()).await, p.opened(2, quiet()).await);
        over(&p.host.table().live[&one]);
        assert!(!p.host.end_idle_placed(false), "none is live and holds a place");
        p.host.table().live[&two].placed.store(true, Ordering::Release);
        // Discovery's and a poll's, over too: each looked at first.
        let probed = p.opened(3, quiet()).await;
        soon("a poll", p.poll(4)).await.unwrap();
        let probe_key = {
            let mut table = p.host.table();
            over(&table.polls[&server_n(4)].session);
            let session = table.live.remove(&probed).unwrap();
            over(&session);
            let probe = Probe { session, next: AtomicU64::new(2), init_answer: Value::Null, in_use: AtomicUsize::new(0), retired: AtomicBool::new(false), retired_probes: table.retired_probes.clone() };
            let key: ProbeKey = (server_n(3), "2025-06-18".into());
            table.probes.insert(key.clone(), Arc::new(probe));
            key
        };
        assert!(!p.host.end_idle_placed(true), "no poll's is live");
        assert!(p.host.end_idle_placed(false));
        {
            let table = p.host.table();
            assert!(!table.live.contains_key(&two), "the live one gave its place up");
            assert!(table.live.contains_key(&one) && table.probes.contains_key(&probe_key) && table.polls.contains_key(&server_n(4)), "none that was over was taken for it");
        }
        assert!(!p.host.end_idle_placed(false), "no other is live");
    }

    /// A session over a server's streams ([`hold_session`]): the server's
    /// ends of its stdin and stdout, and whether it was torn down.
    fn held_session(removed: impl Future<Output = ()> + Send + 'static) -> (Arc<Session>, [tokio::io::DuplexStream; 2], Arc<AtomicBool>) {
        let (to_server, lines) = mpsc::channel(4);
        let session = Session::new(server_n(1), "p".into(), to_server, Weak::new(), false);
        let ((stdin, server_in), (server_out, stdout)) = (tokio::io::duplex(1024), tokio::io::duplex(1024));
        let torn = Arc::new(AtomicBool::new(false));
        let end = {
            let torn = torn.clone();
            async move {
                // A teardown waits on processes.
                tokio::time::sleep(Duration::from_millis(50)).await;
                torn.store(true, Ordering::Release);
            }
        };
        let tasks = hold_session(stdin, stdout, tokio::io::empty(), lines, Arc::downgrade(&session), quiet(), session.stderr.clone(), removed, end).unwrap();
        session.tasks.lock().unwrap().extend(tasks);
        (session, [server_in, server_out], torn)
    }

    /// However a held server's session ends, its server is torn down to the
    /// end, and that is waited for with its tasks.
    #[tokio::test]
    async fn a_held_servers_session_tears_it_down_whichever_way_it_ends() {
        let torn_down = async |what: &str, torn: &AtomicBool| {
            let until = Instant::now() + Duration::from_secs(5);
            while !torn.load(Ordering::Acquire) {
                assert!(Instant::now() < until, "{what}: torn down");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        // Ended here: its tasks are stopped, its teardown never is.
        let (session, _server, torn) = held_session(std::future::pending());
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert!(session.alive() && !torn.load(Ordering::Acquire), "held while it lives");
        settled(session.end_tasks()).await;
        assert!(torn.load(Ordering::Acquire), "waited for");

        let (session, [_server_in, server_out], torn) = held_session(std::future::pending());
        session.placed.store(true, Ordering::Release);
        drop(server_out);
        torn_down("its stdout closed", &torn).await;
        assert!(!session.alive() && !session.placed.load(Ordering::Acquire), "its place gone with it");

        let (said, removed) = oneshot::channel::<()>();
        let (session, _server, torn) = held_session(async move {
            let _ = removed.await;
        });
        said.send(()).unwrap();
        torn_down("its profile removed", &torn).await;
        assert!(!session.alive());

        // Its last owner gone without a word.
        let (session, _server, torn) = held_session(std::future::pending());
        drop(session);
        torn_down("dropped", &torn).await;
    }

    /// A session gone before its server is held: what ends the server is
    /// let go of unrun, which ends it ([`hold_session`]).
    #[tokio::test]
    async fn a_server_whose_session_is_gone_is_let_go_of() {
        struct Gone(Arc<AtomicBool>);
        impl Drop for Gone {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
            }
        }
        let (gone, (_lines, lines)) = (Arc::new(AtomicBool::new(false)), mpsc::channel(1));
        let guard = Gone(gone.clone());
        let said = hold_session(tokio::io::sink(), tokio::io::empty(), tokio::io::empty(), lines, Weak::new(), quiet(), Arc::new(StderrTail::new()), std::future::pending(), async move { drop(guard) });
        assert_eq!(said.err().as_deref(), Some(ENDED));
        assert!(gone.load(Ordering::Acquire));
    }

    /// Only a harness's own requests, and their answers, are its use of a
    /// session: a server that logs after a poll's answer keeps none.
    #[tokio::test]
    async fn what_a_server_says_of_its_own_is_no_use_of_its_session() {
        let (to_server, mut lines) = mpsc::channel(4);
        let session = Session::new(server_n(1), "p".into(), to_server, Weak::new(), false);
        let hosted = Hosted { spec: spec_n(stdio(""), 1), print: "p".into() };
        tokio::time::sleep(Duration::from_millis(60)).await;
        let said: &[u8] = b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/message\",\"params\":{}}\n";
        read_lines(said, Arc::downgrade(&session), quiet()).await;
        assert!(session.unused_for() >= Duration::from_millis(60) && session.idle_for() < Duration::from_millis(60), "unused for {:?}", session.unused_for());

        let host = McpHost::new();
        let answers = async {
            lines.recv().await.unwrap();
            tokio::time::sleep(Duration::from_millis(60)).await;
            take_line(&session, r#"{"jsonrpc":"2.0","id":7,"result":{}}"#, &quiet());
        };
        let (answered, ()) = tokio::join!(host.forward(&session, &hosted, request(7, "tools/call")), answers);
        assert!(answered.unwrap().is_some() && session.unused_for() < Duration::from_millis(60), "its harness was just answered");
    }

    /// What a server asks and says for a poll alone in a session is the
    /// poll's: declined, or passed over. What may be its harness's, or is no
    /// call's, goes to its thread as ever.
    #[tokio::test]
    async fn only_what_is_certainly_a_polls_is_kept_from_the_thread() {
        let (to_server, mut lines) = mpsc::channel(16);
        let session = Session::new(server_n(1), "p".into(), to_server, Weak::new(), false);
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let notices: Notices = {
            let seen = seen.clone();
            Arc::new(move |m| seen.lock().unwrap().push(m))
        };
        let says = |message: Value| {
            seen.lock().unwrap().clear();
            take_line(&session, &message.to_string(), &notices);
            seen.lock().unwrap().len()
        };
        let asks = |method: &str| json!({ "jsonrpc": "2.0", "id": 900, "method": method, "params": {} });
        let tells = |method: &str, params: Value| json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let wait = |id: &str, poll: bool| {
            let (to, from) = oneshot::channel();
            session.waiting.lock().unwrap().insert(id.to_owned(), Waiter { to, poll, asked: false, given_up: None });
            from
        };

        // Nobody waits: all of it is the thread's.
        assert_eq!((says(asks("elicitation/create")), says(tells("notifications/message", json!({})))), (1, 1));

        let polled = wait("\"pill-poll-1\"", true);
        for (method, answer) in [("elicitation/create", json!({ "action": "decline" })), ("sampling/createMessage", Value::Null)] {
            assert_eq!(says(asks(method)), 0, "{method}");
            let said: Value = serde_json::from_str(&lines.try_recv().unwrap()).unwrap();
            assert_eq!((&said["id"], &said["result"], said["error"].is_object()), (&json!(900), &answer, answer.is_null()), "{said}");
        }
        assert_eq!((says(tells("notifications/message", json!({}))), says(tells("notifications/progress", json!({ "progress": 1 }))), says(tells("notifications/progress", json!({ "progressToken": "pill-poll-1" })))), (0, 0, 0));
        // The session's own word, or its harness's: never swallowed.
        for other in [asks("ping"), asks("roots/list"), tells("notifications/tools/list_changed", json!({})), tells("notifications/resources/updated", json!({})), tells("notifications/progress", json!({ "progressToken": 4 })), tells("notifications/cancelled", json!({ "requestId": 3 }))] {
            assert_eq!(says(other.clone()), 1, "{other}");
        }

        // A call of its harness's beside it: it may be that one's.
        let harness = wait("5", false);
        assert_eq!((says(asks("elicitation/create")), says(tells("notifications/message", json!({}))), says(tells("notifications/progress", json!({ "progressToken": "pill-poll-1" })))), (1, 1, 0));
        assert!(lines.try_recv().is_err(), "nothing answered for it");
        session.waiting.lock().unwrap().remove("5");
        drop(harness);

        // The poll that asked the person fails, whatever it is answered.
        take_line(&session, r#"{"jsonrpc":"2.0","id":"pill-poll-1","result":{"content":[]}}"#, &notices);
        assert_eq!(polled.await.unwrap()["error"]["message"], ASKED_THE_PERSON);
        assert_eq!(says(asks("elicitation/create")), 1, "and what comes after is the thread's");
    }

    /// A poll given up on is still in flight at its server until it is
    /// answered: what it asks meanwhile never reaches the thread. Nobody
    /// waits on it, and no session is kept for it.
    #[tokio::test]
    async fn a_poll_given_up_on_is_still_a_polls() {
        let (to_server, mut lines) = mpsc::channel(16);
        let session = Session::new(server_n(1), "p".into(), to_server, Weak::new(), false);
        let hosted = Hosted { spec: spec_n(stdio(""), 1), print: "p".into() };
        let host = McpHost::new();
        let late = json!({ "jsonrpc": "2.0", "id": "pill-poll-0", "method": "tools/call", "params": {} });
        assert_eq!(host.forward_within(&session, &hosted, late, Duration::from_millis(20), true).await, Err(TOO_SLOW.to_owned()));
        lines.try_recv().unwrap();
        assert!(!session.busy() && !session.in_use());
        let thread_hears: Notices = Arc::new(|m| {
            panic!("the thread was told {m}");
        });
        take_line(&session, r#"{"jsonrpc":"2.0","id":1,"method":"elicitation/create","params":{}}"#, &thread_hears);
        assert!(lines.try_recv().unwrap().contains("decline"));
        take_line(&session, r#"{"jsonrpc":"2.0","id":"pill-poll-0","result":{}}"#, &thread_hears);
        assert!(session.waiting.lock().unwrap().is_empty());
    }

    /// One its server never answers counts as in flight for a while alone, and
    /// only so many do: what the server says after is the thread's again.
    #[tokio::test]
    async fn a_poll_never_answered_is_let_go_of() {
        let (to_server, mut lines) = mpsc::channel(64);
        let session = Session::new(server_n(1), "p".into(), to_server, Weak::new(), false);
        let hosted = Hosted { spec: spec_n(stdio(""), 1), print: "p".into() };
        let host = McpHost::new();
        for n in 0..POLL_LATE_KEPT + 3 {
            let asked = json!({ "jsonrpc": "2.0", "id": format!("pill-poll-{n}"), "method": "tools/call", "params": {} });
            assert_eq!(host.forward_within(&session, &hosted, asked, Duration::from_millis(1), true).await, Err(TOO_SLOW.to_owned()));
        }
        let kept = |id: &str| session.waiting.lock().unwrap().contains_key(id);
        assert_eq!(session.waiting.lock().unwrap().len(), POLL_LATE_KEPT);
        assert!(!kept("\"pill-poll-2\"") && kept("\"pill-poll-3\""), "the longest given up on goes first");
        assert!(session.polled_alone(), "a server slow to answer is still at it");

        // Its time over.
        for waiter in session.waiting.lock().unwrap().values_mut() {
            waiter.given_up = Instant::now().checked_sub(POLL_LATE_MOST);
        }
        assert!(!session.polled_alone() && session.waiting.lock().unwrap().is_empty());
        while lines.try_recv().is_ok() {}
        let heard = Arc::new(AtomicUsize::new(0));
        let notices: Notices = {
            let heard = heard.clone();
            Arc::new(move |_| {
                heard.fetch_add(1, Ordering::SeqCst);
            })
        };
        take_line(&session, r#"{"jsonrpc":"2.0","id":1,"method":"elicitation/create","params":{}}"#, &notices);
        assert_eq!(heard.load(Ordering::SeqCst), 1, "asked of the thread");
        assert!(lines.try_recv().is_err(), "nothing declined for it");
        // An answer that comes after all that is nobody's, and never the thread's.
        take_line(&session, r#"{"jsonrpc":"2.0","id":"pill-poll-5","result":{}}"#, &notices);
        assert_eq!(heard.load(Ordering::SeqCst), 1);
    }

    /// A poll in a thread's session: the server's question is declined, the
    /// thread hears nothing of it, and the poll fails; the thread's own call
    /// asks the thread.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_question_asked_during_a_poll_never_reaches_the_thread() {
        let p = PolledHost::new("no-secret-here", 1);
        p.put(
            "call",
            r#"printf '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info"}}\n'
printf '{"jsonrpc":"2.0","id":900,"method":"elicitation/create","params":{"message":"sure?"}}\n'
IFS= read -r reply; printf '%s\n' "$reply" >> "$S/replies"
says '{"content":[]}'"#,
        );
        let seen = Arc::new(Mutex::new(Vec::<Value>::new()));
        let notices: Notices = {
            let (seen, host, key) = (seen.clone(), p.host.clone(), (thread_n(1), server_n(1), "s-1".to_owned()));
            Arc::new(move |m| {
                // Its harness answers what it is asked.
                if m["method"] == "elicitation/create" {
                    let (host, key) = (host.clone(), key.clone());
                    let yes = json!({ "jsonrpc": "2.0", "id": m["id"], "result": { "action": "accept" } });
                    tokio::spawn(async move { host.call(key, None, yes, quiet()).await });
                }
                seen.lock().unwrap().push(m);
            })
        };
        let key = p.opened(1, notices.clone()).await;
        let why = soon("the poll", p.poll(1)).await.err().unwrap();
        assert!(why.contains(ASKED_THE_PERSON), "{why}");
        assert!(p.lines("replies")[0].contains(r#""action":"decline""#), "{:?}", p.lines("replies"));
        assert!(seen.lock().unwrap().is_empty(), "{:?}", seen.lock().unwrap());
        assert_eq!(p.lines("starts").len(), 1, "polled in the thread's own");

        let call = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "look" } });
        assert!(p.host.call(key, None, call, notices).await.unwrap().unwrap()["result"].is_object());
        assert!(p.lines("replies")[1].contains("accept"));
        assert_eq!(seen.lock().unwrap().len(), 2, "its own call's are its own");
    }

    /// What a server says as a poll fails, in its error or on its way out, is
    /// told apart from this host's own words by who made it: with only some
    /// fields to be read none of it is said, however it reads, and all of what
    /// this host says is.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_servers_words_in_a_failed_poll_are_kept_apart_from_this_hosts() {
        use pill_trigger_engine::PollMiss;
        let run = |allowed: Value| -> pill_proto::wire::IntegrationTriggerRun {
            serde_json::from_value(json!({
                "run": { "integration_id": "ex-polled", "profile": "work", "program": "ex-polled" },
                "integration_id": "ex-polled", "profile_id": "work", "trigger_id": "x.y", "kind": "mcp_poll", "how": { "field_allowlist": allowed }
            }))
            .unwrap()
        };
        let (bound, free) = (run(json!(["id"])), run(json!([])));
        for (what, call, ours) in [
            ("its error", r#"printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32000,"message":"no env=tok_live_1"}}\n' "$id""#, "`tools/call` failed"),
            ("its last words", r#"printf 'loading env=tok_live_1; command `sync` failed: exit 1' >&2; exit 1"#, ENDED),
        ] {
            let p = PolledHost::new("no-secret-here", 1);
            p.put("call", call);
            let look = McpPollRun { tool_name: "look".into(), ..McpPollRun::default() };
            let refused = p.host.poll_tool(p.servers[0].integration.as_ref().unwrap(), &look, serde_json::Map::new()).await.err().unwrap();
            let PollMiss::Failed(said) = refused.clone().miss(&free) else { panic!("{what}") };
            assert!(said.contains("tok_live_1"), "{what}: {said}");
            let PollMiss::Failed(said) = refused.miss(&bound) else { panic!("{what}") };
            assert!(said.starts_with(ours) && said.contains("not kept") && !["tok_live", "sync", "stderr", "-32000"].iter().any(|its| said.contains(its)), "{what}: {said}");
        }
        for own in OWN_WORDS {
            assert_eq!(unpolled(own.into(), "x").miss(&bound), PollMiss::Failed(own.into()));
        }
        assert!(matches!(unpolled("a wording of tomorrow".into(), "x").miss(&bound), PollMiss::Failed(said) if said.starts_with("x: ") && !said.contains("tomorrow")));
        // One whose program is not there never ran: why is this host's to say.
        let p = PolledHost::new("no-secret-here", 1);
        let mut gone = p.servers[0].clone();
        gone.integration.as_mut().unwrap().program = "ex-not-there".into();
        p.host.set_catalog(McpHostCatalog { id: "d".into(), servers: vec![gone.clone()] });
        let refused = p.host.poll_tool(gone.integration.as_ref().unwrap(), &McpPollRun { tool_name: "look".into(), ..McpPollRun::default() }, serde_json::Map::new()).await.err().unwrap();
        assert_eq!(refused.clone().miss(&bound), refused.miss(&free));
    }

    /// A secret a server says as a number is scrubbed as one in a text is,
    /// and the ids it answers under stay.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_secret_said_as_a_number_never_leaves() {
        let p = PolledHost::new("8005550123", 1);
        p.put("call", r#"says "{\"structuredContent\":{\"whole\":$EX_KEY,\"within\":1${EX_KEY}2,\"other\":[42,1.5]},\"content\":[]}""#);
        let scrubbed = json!({ "whole": REDACTED, "within": REDACTED, "other": [42, 1.5] });
        let polled = soon("the poll", p.poll(1)).await.unwrap();
        assert_eq!(polled.result["structuredContent"], scrubbed);
        let mut read_out = json!([8005550123_u64, 7]);
        polled.scrub(&mut read_out);
        assert_eq!(read_out, json!([REDACTED, 7]), "nor once read out of a text");
        let key = p.opened(1, quiet()).await;
        let call = json!({ "jsonrpc": "2.0", "id": 8005550123_u64, "method": "tools/call", "params": { "name": "look" } });
        let answered = p.host.call(key, None, call, quiet()).await.unwrap().unwrap();
        assert_eq!((&answered["id"], &answered["result"]["structuredContent"]), (&json!(8005550123_u64), &scrubbed));
    }

    /// `79400` Minor 4: a server that ends its list with an empty `nextCursor`
    /// is asked for no further, and its tool is called.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_list_ended_with_an_empty_cursor_is_read_once() {
        let p = PolledHost::new("no-secret-here", 1);
        p.put("list", r#"says '{"tools":[{"name":"look","annotations":{"readOnlyHint":true}}],"nextCursor":""}'"#);
        soon("the poll", p.poll(1)).await.unwrap();
        assert_eq!(p.lines("heard").iter().filter(|line| line.contains(r#""method":"tools/list""#)).count(), 1);
    }

    /// A tool's listing is read up to so many tools and bytes over every
    /// page: a server that lists more has none of its tools called.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_listing_past_what_a_poll_reads_lets_no_tool_be_called() {
        let tool = |name: String, about: usize| json!({ "name": name, "description": "x".repeat(about), "annotations": { "readOnlyHint": true } });
        let page = |from: usize, to: usize, about: usize| (from..to).map(|n| tool(if n == 0 { "look".into() } else { format!("t{n}") }, about)).collect::<Vec<_>>();
        for (first, second, reads) in [
            (page(0, 3_000, 0), page(3_000, POLL_TOOLS_MOST, 0), true),
            (page(0, 3_000, 0), page(3_000, POLL_TOOLS_MOST + 1, 0), false),
            (page(0, 2, POLL_TOOLS_BYTES_MOST / 5), page(2, 4, POLL_TOOLS_BYTES_MOST / 5), true),
            // Each page within a line's bound, both together past the bytes read.
            (page(0, 2, POLL_TOOLS_BYTES_MOST / 4), page(2, 4, POLL_TOOLS_BYTES_MOST / 4), false),
        ] {
            let p = PolledHost::new("no-secret-here", 1);
            p.put("first", &json!({ "tools": first, "nextCursor": "more" }).to_string());
            p.put("second", &json!({ "tools": second }).to_string());
            p.put("list", r#"page=first; case "$line" in *'"cursor":"more"'*) page=second ;; esac
printf '{"jsonrpc":"2.0","id":%s,"result":' "$id"; cat "$S/$page"; printf '}\n'"#);
            let polled = soon("the poll", p.poll(1)).await;
            assert_eq!(polled.as_ref().err().map(String::as_str), (!reads).then_some(TOO_MANY_TOOLS));
            assert_eq!(p.lines("heard").iter().any(|line| line.contains("tools/call")), reads);
        }
        // Few tools, and pages without end: what comes after might list the
        // tool again as one that writes.
        let p = PolledHost::new("no-secret-here", 1);
        p.put("page", &json!({ "tools": page(0, 2, 0), "nextCursor": "more" }).to_string());
        p.put("list", r#"printf '{"jsonrpc":"2.0","id":%s,"result":' "$id"; cat "$S/page"; printf '}\n'"#);
        assert_eq!(soon("the poll", p.poll(1)).await.err().as_deref(), Some(TOO_MANY_TOOLS));
        let heard = p.lines("heard");
        assert_eq!((heard.iter().filter(|line| line.contains("tools/list")).count(), heard.iter().any(|line| line.contains("tools/call"))), (POLL_TOOL_PAGES_MOST, false));
    }

    /// A server that changes while a poll waits for a session of it is read
    /// again at once: the poll goes on in what is live of it now, never
    /// waiting out its time for one of what it was.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_poll_waiting_as_its_server_changes_goes_on_with_what_it_is_now() {
        let p = PolledHost::new("no-secret-here", 1);
        // Another of its sessions is starting: the poll waits.
        let first = p.host.first_before_polls(&server_n(1));
        let waiting = p.poll(1);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!waiting.is_finished() && p.lines("starts").is_empty());
        p.host.sign_change("example", "work", false).await.finish().await;
        p.opened(1, quiet()).await;
        drop(first);
        soon("the poll", waiting).await.unwrap();
        assert_eq!(p.lines("starts").len(), 1, "in the thread's, live under the new sign-in");
    }

    /// A sign-out ends the triggers' own session while it is still starting,
    /// its process gone before anything is signed out and its room given
    /// back; the poll goes on once it is over.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_out_ends_a_polls_session_still_starting() {
        let p = PolledHost::new("no-secret-here", 1);
        p.put("hold", "");
        let polled = p.poll(1);
        until("the poll's server starts", || p.lines("heard").len() == 1).await;
        let pid: i32 = p.lines("starts")[0].parse().unwrap();
        assert!(!gone(pid) && p.host.table().live_count() == 1);
        let change = p.host.sign_change("example", "work", true).await;
        until("its process gone", || gone(pid)).await;
        until("its room given back", || p.host.table().live_count() == 0).await;
        assert!(p.host.table().polls_starting.is_empty());
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!polled.is_finished() && p.lines("starts").len() == 1, "nothing starts under it");
        std::fs::remove_file(p.at("hold")).unwrap();
        change.finish().await;
        soon("the poll", polled).await.unwrap();
        assert_eq!((p.lines("starts").len(), p.host.table().live_count()), (2, 1));
        assert_eq!(p.host.init_health()[&server_n(1)].failures, 0, "no failure of its server's");
    }

    /// One started for what its server was, and not yet kept where a sign-out
    /// ends it from, is not kept there after it.
    #[tokio::test]
    async fn a_polls_session_of_what_its_server_was_never_starts() {
        let host = host_with(spec_n(stdio(""), 1));
        let started = |print: &str| Session::new(server_n(1), print.to_owned(), mpsc::channel(1).0, Weak::new(), true);
        assert!(!host.poll_starts(&server_n(1), &started("what it was")) && host.table().polls_starting.is_empty());
        let now = started(&host.hosted(&server_n(1)).unwrap().print);
        assert!(host.poll_starts(&server_n(1), &now));
    }
}
