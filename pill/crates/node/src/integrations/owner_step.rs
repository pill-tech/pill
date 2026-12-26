//! A live sign-in session (`architecture/integrations` §15.3): one of the
//! manifest's own setup steps for the owner (`auth.login_args`), started on
//! this machine and left running while what it prints is read as it comes,
//! so the owner's screen shows a device code or a QR before the step ends,
//! and a QR that refreshes refreshes there too.
//!
//! - **Prepared as the one-shot step is** ([`Runner::prepare`] with
//!   `owner_step`): the profile's folder, its secrets in the program's
//!   environment alone, held to neither of the agents' blocked lists.
//! - **Its own process group.** A cancel, a timeout or a screen gone quiet
//!   ends the whole group: `SIGTERM`, then `SIGKILL` once its leader has
//!   ended or after [`TERM_GRACE`] while the leader is still unreaped (its
//!   group id can be no one else's yet), then the leader is reaped. What it
//!   left running after a normal end goes too ([`Ends`]).
//! - **Scrubbed before a byte leaves.** Every secret the profile keeps, in
//!   every form ([`scrub_forms`]), the manifest's pairing link and its own
//!   output redaction, terminal escapes stripped ([`strip_ansi`]). What is
//!   read is held back where it could be the start of a secret or an
//!   escape not read whole yet ([`secret_hold`], [`ansi_hold`]), so a
//!   secret split across two reads is never sent in part.
//! - **Given one code, once.** A step started with `stdin_pipe` keeps its
//!   program's standard input open for the code its page shows the owner
//!   ([`paste_code`]): written as one line, then closed. The code is one more
//!   secret scrubbed ([`Session::hide`]) from before it is written.
//! - **Handed one return, once.** Where its program printed that it listens
//!   on this machine's loopback for the browser, a return caught on another
//!   machine is let through to that very address, once and only with the
//!   `state` it printed ([`callback_for`]): never a port the hub names.
//! - **Kept briefly, in memory alone.** At most [`OWNER_STEP_RETAINED_MOST`]
//!   of its output for the polls to come, older pieces first to go; never
//!   logged, never written. A session that has ended is let go once a poll
//!   has read it, or once no screen came for it in time (what it printed
//!   let go after [`DRAIN_KEPT`]).
//! - **One key, where the manifest says so.** A step at a terminal that
//!   waits for a key (`heroku login`'s "Press any key") is typed one line
//!   end, once, [`ENTER_AFTER`] after either output holds the words its
//!   manifest names ([`Enter`]).
//! - **One store for the node** ([`sessions`]): each order runs in a task
//!   of its own ([`super::take`]), so a poll waiting never holds up a
//!   cancel.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use pill_proto::integrations_exec::{
    ansi_hold, cut_outside_patterns, merged_match_intervals, owner_step_code_check, owner_step_idle_limit_ms, owner_step_input_check, owner_step_session_id_check, scrub_forms, scrub_with_forms, secret_hold, strip_ansi, IntegrationResult, IntegrationRunSpec, OwnerStep, OwnerStepCallback, OwnerStepChunk, OwnerStepParsed, OwnerStepParser, OwnerStepPromptKind, OwnerStepSessionState, OwnerStepStream, SecretString, OWNER_STEP_CONCURRENT_MOST, OWNER_STEP_IDLE_EXPIRE_MS,
    OWNER_STEP_POLL_WAIT_MOST_MS, OWNER_STEP_RETAINED_MOST, OWNER_STEP_SESSION_MAX_MS, REDACTED,
};
use pill_proto::wire::{oauth_percent_decode, oauth_state_of, OauthCaptureDeliver, OAUTH_CAPTURE_TTL_MOST_MS};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, watch, Notify};

use super::local_import::wipes_of;
use super::{confined_command, leader_ended, longest_secret_form, refused, scrub_links, signal_group, standard_out, stdout_of, Keys, Prepared, Runner, Signal, StdoutReader};
use crate::connections::Ends;

/// How long a line not ended yet waits for more before it is sent as it
/// is (a prompt that prints a code and waits).
const PARTIAL_FLUSH: Duration = Duration::from_millis(75);
/// How long after a step says it waits for a key it is given one: a
/// program prints its prompt before it starts to listen.
const ENTER_AFTER: Duration = Duration::from_millis(50);
/// How much of each output is kept to find those words in: they are at most
/// [`pill_proto::integrations_exec::TERMINAL_ENTER_ON_MOST`] long, with room
/// for the colours between them.
const ENTER_TAIL: usize = 1024;
/// How long a session's group has after `SIGTERM`.
const TERM_GRACE: Duration = Duration::from_millis(250);
/// How long what a session printed last is read for once its program ends.
const EXIT_DRAIN: Duration = Duration::from_millis(500);
/// How long a session that ended is kept for a poll still to read it.
const DRAIN_KEPT: Duration = Duration::from_secs(30);
/// How often a running session checks that a screen still polls it.
pub(super) const IDLE_CHECK: Duration = Duration::from_secs(1);
/// How long a cancel waits for the session's group to be ended.
const CANCEL_WAIT: Duration = Duration::from_secs(3);
/// How long the owner's code may take to be written to the program.
const INPUT_WAIT: Duration = Duration::from_secs(5);
/// The longest a line not ended yet is held before it is sent anyway.
const PENDING_MOST: usize = 16 * 1024;
/// Said of a sign-in whose profile was removed while it ran.
pub(super) const PROFILE_REMOVED: &str = "this profile was removed before the sign-in finished";

/// How long a new session may go unpolled before a code is shown
/// ([`OWNER_STEP_IDLE_EXPIRE_MS`]); a test sets its own, on its own thread.
fn idle_window() -> Duration {
    #[cfg(test)]
    if let Some(idle) = tests::IDLE.with(std::cell::Cell::get) {
        return idle;
    }
    Duration::from_millis(OWNER_STEP_IDLE_EXPIRE_MS)
}

/// Every live session on this node, by the hub's id.
#[derive(Default)]
pub(crate) struct Sessions {
    map: Mutex<HashMap<String, Arc<Session>>>,
}

/// The node's one store of sessions: never made again for an order.
pub(crate) fn sessions() -> &'static Sessions {
    static SESSIONS: OnceLock<Sessions> = OnceLock::new();
    SESSIONS.get_or_init(Sessions::default)
}

impl Sessions {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Session>>> {
        self.map.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, id: &str) -> Option<Arc<Session>> {
        self.lock().get(id).cloned()
    }

    fn remove(&self, id: &str) {
        self.lock().remove(id);
    }

    /// Every session of one profile of the node at `data` that still runs.
    fn live_of(&self, data: &Path, integration: &str, profile: &str) -> Vec<Arc<Session>> {
        self.lock().values().filter(|session| session.data == data && session.integration == integration && session.profile == profile && !session.state().is_terminal()).cloned().collect()
    }

    /// Lets go of every session that ended longer ago than it is kept
    /// ([`Session::keep_limit`]: a screen asleep on a phone still reads how
    /// it ended when it wakes); what one printed is let go after
    /// [`DRAIN_KEPT`], how it ended kept.
    fn sweep(&self) {
        self.sweep_at(Instant::now());
    }

    /// [`Sessions::sweep`] as it stands at `now`.
    fn sweep_at(&self, now: Instant) {
        self.lock().retain(|_, session| {
            session.with(|shared| {
                let Some(at) = shared.ended_at else { return true };
                let age = now.saturating_duration_since(at);
                if age >= DRAIN_KEPT {
                    shared.chunks.clear();
                    shared.bytes = 0;
                }
                // Never let go before the drain, whatever its window.
                age < session.keep_limit(shared).max(DRAIN_KEPT)
            })
        });
    }
}

/// One live session.
struct Session {
    /// The data folder of the node that runs it: the cap on sessions at
    /// once is its own.
    data: PathBuf,
    /// The integration and the profile it signs in: removed, it is called
    /// off ([`end_removed`]).
    integration: String,
    profile: String,
    /// A program the node started runs for it; else the node signs in
    /// itself ([`NativeSession`]).
    program: bool,
    shared: Mutex<Shared>,
    /// Woken at every new event and at its end.
    changed: Notify,
    /// Set to call it off.
    cancel: watch::Sender<bool>,
    /// Called off because its profile was removed, not by the owner: set
    /// before `cancel` is.
    removed: AtomicBool,
    /// When a screen last asked after it: unpolled for `idle` (and, once
    /// a code or its page is shown, as long as it works:
    /// [`owner_step_idle_limit_ms`]), it is ended.
    seen: Mutex<Instant>,
    /// How long it may go unpolled before a code is shown.
    idle: Duration,
    /// Where the owner's answers go: a sign-in that asks for none has none.
    /// An answer is held here only until its sign-in takes it.
    answers: Mutex<Option<mpsc::Sender<Answer>>>,
    /// Its program waits for the owner's code (`stdin_pipe`).
    takes_code: bool,
    /// Its program's standard input, open until the one code is written or
    /// it ends: taken once.
    stdin: Mutex<Option<tokio::process::ChildStdin>>,
    /// What it was given since it started, never said back: read by its
    /// [`Emitter`] before each piece it sends.
    hidden: Mutex<Vec<String>>,
}

/// The owner's answer to a prompt, on its way to the sign-in that asked.
pub(super) struct Answer {
    pub(super) kind: OwnerStepPromptKind,
    pub(super) value: SecretString,
}

/// What a session holds for its polls.
#[derive(Default)]
struct Shared {
    state: OwnerStepSessionState,
    seq: u64,
    chunks: VecDeque<OwnerStepChunk>,
    bytes: usize,
    parsed: OwnerStepParsed,
    exit_code: Option<i32>,
    error: Option<String>,
    ended_at: Option<Instant>,
    /// What it asks for and has not been answered: one answer a prompt.
    asking: Option<OwnerStepPromptKind>,
    /// A poll has handed a screen the code, or the page to approve on: the
    /// owner may be there, Pill's page asleep, for as long as it works.
    code_delivered: bool,
    /// Its one return was let through ([`callback_for`]).
    returned: bool,
}

/// A return is let through for as long as its session runs, never longer
/// than one is caught for.
const _: () = assert!(OWNER_STEP_SESSION_MAX_MS <= OAUTH_CAPTURE_TTL_MOST_MS);

impl Session {
    fn new(data: PathBuf, integration: &str, profile: &str, program: bool, takes_code: bool) -> Session {
        Session {
            data,
            integration: integration.to_owned(),
            profile: profile.to_owned(),
            program,
            shared: Mutex::new(Shared::default()),
            changed: Notify::new(),
            cancel: watch::channel(false).0,
            removed: AtomicBool::new(false),
            seen: Mutex::new(Instant::now()),
            idle: idle_window(),
            answers: Mutex::new(None),
            takes_code,
            stdin: Mutex::new(None),
            hidden: Mutex::new(Vec::new()),
        }
    }

    /// Why it was called off, where not by the owner.
    fn called_off(&self) -> Option<String> {
        self.removed.load(Ordering::SeqCst).then(|| PROFILE_REMOVED.to_owned())
    }

    /// Waits until it has ended, at most until `deadline`.
    async fn ended_by(&self, deadline: tokio::time::Instant) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.state().is_terminal() || tokio::time::timeout_at(deadline, changed).await.is_err() {
                return;
            }
        }
    }

    /// Its program's standard input, kept until the code comes.
    fn keep_stdin(&self, stdin: Option<tokio::process::ChildStdin>) {
        *self.stdin.lock().unwrap_or_else(PoisonError::into_inner) = stdin;
    }

    /// Its program's standard input, for the one code: none once taken.
    fn take_stdin(&self) -> Option<tokio::process::ChildStdin> {
        self.stdin.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// One more secret never said back, in any form.
    fn hide(&self, secret: &str) {
        self.hidden.lock().unwrap_or_else(PoisonError::into_inner).push(secret.to_owned());
    }

    /// Every secret it was given, where there are more than `known`.
    fn hidden_since(&self, known: usize) -> Option<Vec<String>> {
        let hidden = self.hidden.lock().unwrap_or_else(PoisonError::into_inner);
        (hidden.len() > known).then(|| hidden.clone())
    }

    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        f(&mut self.shared.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn state(&self) -> OwnerStepSessionState {
        self.with(|shared| shared.state)
    }

    fn see(&self) {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }

    fn unseen_for(&self) -> Duration {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).elapsed()
    }

    /// How long it waits for a screen, running unpolled or ended unread:
    /// its idle window, and once a poll has handed out a code or its page,
    /// as long as it works ([`owner_step_idle_limit_ms`]).
    fn keep_limit(&self, shared: &Shared) -> Duration {
        if !shared.code_delivered {
            return self.idle;
        }
        let idle_ms = u64::try_from(self.idle.as_millis()).unwrap_or(u64::MAX);
        Duration::from_millis(owner_step_idle_limit_ms(idle_ms, &shared.parsed))
    }

    /// Whether no screen has asked after it for longer than it may wait.
    fn forgotten(&self) -> bool {
        let limit = self.with(|shared| self.keep_limit(shared));
        self.unseen_for() > limit
    }

    /// A new event: a piece of output, what was found in it, or both.
    fn push(&self, stream: OwnerStepStream, text: String, parsed: Option<OwnerStepParsed>) {
        let pushed = self.with(|shared| {
            if shared.state.is_terminal() || (text.is_empty() && parsed.is_none()) {
                return false;
            }
            shared.seq += 1;
            if !text.is_empty() {
                shared.bytes += text.len();
                shared.chunks.push_back(OwnerStepChunk { seq: shared.seq, stream, text });
                while shared.bytes > OWNER_STEP_RETAINED_MOST && shared.chunks.len() > 1 {
                    if let Some(old) = shared.chunks.pop_front() {
                        shared.bytes -= old.text.len();
                    }
                }
            }
            if let Some(parsed) = parsed {
                shared.asking = parsed.prompt.as_ref().map(|prompt| prompt.kind);
                shared.parsed = parsed;
            }
            true
        });
        if pushed {
            self.changed.notify_waiters();
        }
    }

    /// It ended: how, once, then every poll is woken. A session called
    /// off lets go of what it printed.
    fn end(&self, state: OwnerStepSessionState, exit_code: Option<i32>, error: Option<String>) {
        self.with(|shared| {
            if shared.state.is_terminal() {
                return;
            }
            shared.state = state;
            shared.seq += 1;
            shared.exit_code = exit_code;
            shared.error = error;
            shared.ended_at = Some(Instant::now());
            shared.asking = None;
            if state == OwnerStepSessionState::Cancelled {
                shared.chunks.clear();
                shared.bytes = 0;
                shared.parsed = OwnerStepParsed::default();
            }
        });
        drop(self.take_stdin());
        self.changed.notify_waiters();
    }
}

/// How a session's run stopped.
enum Ending {
    /// Its program ended by itself.
    Exited,
    /// It ran past its time.
    Expired,
    /// The owner called it off, its profile was removed, or no screen
    /// polled it: why, where not the owner.
    Cancelled(Option<String>),
    /// It could not be read or waited for.
    Failed(String),
}

impl Runner {
    /// A live session started ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepStart`]):
    /// its program running in its own process group, read by a task of its
    /// own, under the hub's id.
    /// A check (`OwnerStep::Probe`) is refused without the secrets its way
    /// in requires ([`Runner::prepare`]); a sign-in or sign-out never is.
    /// `stdin_pipe`: its standard input stays open for the owner's one code
    /// ([`paste_code`]); a sign-in's alone, and never one at a terminal.
    /// `wipes`: how often its profile was wiped as the order came
    /// ([`wipes_of`]).
    /// `change`: what its profile's sign-in changing ends, finished as the
    /// session ends, however it does, before any poll is told so.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn owner_step_start(&self, session_id: &str, run: &IntegrationRunSpec, step: OwnerStep, timeout_ms: u64, stdin_pipe: bool, wipes: u64, change: Option<crate::mcp_host::SignChange>) -> IntegrationResult {
        if let Err(why) = owner_step_session_id_check(session_id) {
            return refused(&why);
        }
        if stdin_pipe && (run.terminal || step != OwnerStep::Login) {
            return refused("only a sign-in that opens no window of its own takes a code");
        }
        // Started whole or not at all beside its profile's removal, which
        // takes the same lock: one counted since the order came refuses it
        // before its folder is made again, and one after finds its session.
        // An order that comes once a removal is counted, while it still
        // waits for what it called off ([`end_removed`]), goes ahead after
        // it: it reads as one for a profile added again under the same name.
        let _turn = self.profile_lock(&run.integration_id, &run.profile).lock_owned().await;
        if wipes_of(self, &run.integration_id, &run.profile) != wipes {
            return refused(PROFILE_REMOVED);
        }
        // In the turn it starts in: no adoption left open is put back over
        // what it signs in or out.
        if step != OwnerStep::Probe
            && let Err(why) = super::local_signin::close_open(self, &run.integration_id, &run.profile)
        {
            return refused(&why);
        }
        let store = sessions();
        store.sweep();
        let prepared = match self.prepare(run, &run.argv, true, step == OwnerStep::Probe) {
            Ok(prepared) => prepared,
            Err(why) => return refused(&why),
        };
        let mut command = match confined_command(&prepared, None) {
            Ok(command) => command,
            Err(why) => return refused(&why),
        };
        command.env_clear().envs(&prepared.env).current_dir(&prepared.cwd).stdin(if stdin_pipe { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let terminal = match standard_out(&mut command, &prepared) {
            Ok(terminal) => terminal,
            Err(why) => return refused(&why),
        };
        let (terminal, keys) = terminal.map_or((None, None), |(near, keys)| (Some(near), keys));
        let enter = keys.zip(prepared.enter_on.clone()).map(|(keys, on)| Enter::new(keys, on));
        let session = Arc::new(Session::new(self.data.clone(), &run.integration_id, &run.profile, true, stdin_pipe));
        {
            let mut map = store.lock();
            if map.contains_key(session_id) {
                return refused("that sign-in session runs already");
            }
            if map.values().filter(|session| session.data == self.data && !session.state().is_terminal()).count() >= OWNER_STEP_CONCURRENT_MOST {
                return refused(&format!("{OWNER_STEP_CONCURRENT_MOST} sign-ins run on this machine already: finish or stop one, then retry"));
            }
            map.insert(session_id.to_owned(), session.clone());
        }
        let mut child = match crate::process::with_spawn_lock(|| command.spawn()) {
            Ok(child) => child,
            Err(err) => {
                store.remove(session_id);
                return refused(&format!("{} could not start: {err}", prepared.program.display()));
            }
        };
        // The terminal's far end is the step's alone from here
        // ([`super::standard_out`]).
        drop(command);
        let group = Ends::new(child.id());
        let out = match stdout_of(&mut child, terminal) {
            Ok(out) => out,
            Err(why) => {
                drop(group);
                let _ = child.wait().await;
                store.remove(session_id);
                return refused(&why);
            }
        };
        if let Some(egress) = &prepared.egress
            && let Err(why) = egress.started()
        {
            // Its output let go of before it is waited for, as in [`drive`].
            drop(out);
            drop(group);
            let _ = child.wait().await;
            store.remove(session_id);
            return refused(&why);
        }
        session.keep_stdin(child.stdin.take());
        let wait = Duration::from_millis(timeout_ms.clamp(1_000, OWNER_STEP_SESSION_MAX_MS));
        tokio::spawn(drive(session, child, out, group, prepared, wait, run.program.clone(), enter, change));
        IntegrationResult::OwnerStepStarted { session_id: session_id.to_owned() }
    }
}

/// A live sign-in the node runs itself, no program started (AWS IAM
/// Identity Center's device flow, [`super::aws_sso`]; an OAuth device
/// sign-in, [`super::oauth_device`]): kept, polled and
/// called off as any session is, what it says scrubbed of every secret the
/// profile keeps and every one it adds ([`NativeSession::hide`]).
pub(super) struct NativeSession {
    session: Arc<Session>,
    /// Every secret never said: the profile's kept values and those the
    /// sign-in adds.
    forms: Mutex<Vec<String>>,
}

impl NativeSession {
    /// A line for the owner's screen, scrubbed, and what was found in it.
    pub(super) fn say(&self, text: &str, parsed: OwnerStepParsed) {
        let forms = self.forms.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let text = scrub_shown(&strip_ansi(text), &scrub_forms(&forms));
        let parsed = (parsed != OwnerStepParsed::default()).then(|| parsed.checked());
        self.session.push(OwnerStepStream::Stdout, text, parsed);
    }

    /// One more secret never said, in any form.
    pub(super) fn hide(&self, secret: &str) {
        if secret.len() >= pill_proto::integrations_exec::MIN_SECRET_LEN {
            self.forms.lock().unwrap_or_else(PoisonError::into_inner).push(secret.to_owned());
        }
    }

    /// The owner's answers to what this sign-in asks for
    /// ([`OwnerStepParsed::prompt`]), at most one for each prompt ([`input`]).
    pub(super) fn answers(&self) -> mpsc::Receiver<Answer> {
        let (to, from) = mpsc::channel(1);
        *self.session.answers.lock().unwrap_or_else(PoisonError::into_inner) = Some(to);
        from
    }

    /// Set once the owner calls it off, or its profile is removed.
    pub(super) fn cancelled(&self) -> watch::Receiver<bool> {
        self.session.cancel.subscribe()
    }

    /// Whether it has been called off by now ([`NativeSession::cancelled`]).
    pub(super) fn called_off(&self) -> bool {
        *self.session.cancel.borrow()
    }

    /// Whether no screen has asked after it for longer than it may wait.
    pub(super) fn forgotten(&self) -> bool {
        self.session.forgotten()
    }

    /// It ended: how, once.
    pub(super) fn end(&self, state: OwnerStepSessionState, exit_code: Option<i32>, error: Option<String>) {
        let forms = self.forms.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let scrubbed = scrub_forms(&forms);
        self.session.end(state, exit_code, error.map(|why| scrub_shown(&strip_ansi(&why), &scrubbed)));
    }
}

impl Runner {
    /// A [`NativeSession`] under the hub's id, held to the same cap on
    /// sessions at once as one with a program; `secrets` are the profile's
    /// kept values, never said.
    /// Refused with the answer to give, boxed: it is large beside a session.
    pub(super) fn owner_step_native(&self, session_id: &str, run: &IntegrationRunSpec, secrets: &[String]) -> Result<NativeSession, Box<IntegrationResult>> {
        owner_step_session_id_check(session_id).map_err(|why| Box::new(refused(&why)))?;
        let store = sessions();
        store.sweep();
        let session = Arc::new(Session::new(self.data.clone(), &run.integration_id, &run.profile, false, false));
        {
            let mut map = store.lock();
            if map.contains_key(session_id) {
                return Err(Box::new(refused("that sign-in session runs already")));
            }
            if map.values().filter(|session| session.data == self.data && !session.state().is_terminal()).count() >= OWNER_STEP_CONCURRENT_MOST {
                return Err(Box::new(refused(&format!("{OWNER_STEP_CONCURRENT_MOST} sign-ins run on this machine already: finish or stop one, then retry"))));
            }
            map.insert(session_id.to_owned(), session.clone());
        }
        Ok(NativeSession { session, forms: Mutex::new(secrets.to_vec()) })
    }
}

/// What a session printed after `after_seq` and how it stands
/// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepPoll`]), waited
/// for at most `wait_ms` when there is nothing new. A session that has
/// ended is let go once read.
pub(super) async fn poll(session_id: &str, after_seq: u64, wait_ms: u64) -> IntegrationResult {
    let store = sessions();
    store.sweep();
    let Some(session) = store.get(session_id) else {
        return refused("that sign-in session is not running on this machine: start it again");
    };
    session.see();
    let wait = Duration::from_millis(wait_ms.min(OWNER_STEP_POLL_WAIT_MOST_MS));
    let changed = session.changed.notified();
    tokio::pin!(changed);
    changed.as_mut().enable();
    let ready = session.with(|shared| shared.state.is_terminal() || shared.seq > after_seq);
    if !ready && !wait.is_zero() {
        let _ = tokio::time::timeout(wait, changed).await;
    }
    session.see();
    // What is answered and whether it ended, from one look: a session that
    // ends between two looks is never let go while answered as running.
    let (events, ended) = session.with(|shared| {
        shared.code_delivered |= shared.parsed.sends_owner_away();
        let events = IntegrationResult::OwnerStepEvents {
            session_id: session_id.to_owned(),
            state: shared.state,
            seq: shared.seq,
            chunks: shared.chunks.iter().filter(|chunk| chunk.seq > after_seq).cloned().collect(),
            parsed: shared.parsed.clone(),
            exit_code: shared.exit_code,
            error: shared.error.clone(),
        };
        (events, shared.state.is_terminal())
    });
    if ended {
        store.remove(session_id);
    }
    events
}

/// The code the sign-in's page showed the owner, given to a running session's
/// program ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepCode`]):
/// one line on its standard input, which then ends. Once: refused for a
/// session that takes none, had its code already or has ended. Scrubbed from
/// everything the program prints from before it is written; never logged,
/// and no refusal says it back.
pub(super) async fn paste_code(session_id: &str, code: &SecretString) -> IntegrationResult {
    if let Err(why) = owner_step_code_check(code.expose(), true) {
        return refused(&why);
    }
    let store = sessions();
    store.sweep();
    let Some(session) = store.get(session_id) else {
        return refused("that sign-in session is not running on this machine: start it again");
    };
    session.see();
    if !session.takes_code {
        return refused("that sign-in takes no code");
    }
    let Some(mut stdin) = session.take_stdin() else {
        return refused(if session.state().is_terminal() { "that sign-in has ended: start it again" } else { "that sign-in has its code already" });
    };
    session.hide(code.expose());
    let line = format!("{}\n", code.expose());
    let written = tokio::time::timeout(INPUT_WAIT, async {
        stdin.write_all(line.as_bytes()).await?;
        stdin.flush().await
    })
    .await;
    // Closed: the program reads one line, then the end.
    drop(stdin);
    match written {
        Ok(Ok(())) => IntegrationResult::OwnerStepInputAccepted { session_id: session_id.to_owned() },
        _ => refused("the sign-in ended before it read the code: start it again"),
    }
}

/// Where the return `order` brings may go: the address the program of the
/// live session it names printed itself, used up by this. Refused for a
/// session that has ended, was called off or had its return already, and for
/// any other address or `state` (compared in constant time) than it printed,
/// which leaves the true one still to come. Its one-time code is scrubbed
/// from everything the program prints from before it is sent: a program that
/// logs its requests says it back.
pub(crate) fn callback_for(order: &OauthCaptureDeliver) -> Result<OwnerStepCallback, &'static str> {
    let session = sessions().get(&order.id).ok_or("no such sign-in runs here")?;
    if *session.cancel.borrow() {
        return Err("that sign-in was called off");
    }
    let to = session.with(|shared| {
        if shared.state.is_terminal() {
            return Err("that sign-in has ended");
        }
        if shared.returned {
            return Err("that sign-in had its return already");
        }
        let callback = shared.parsed.callback.as_ref().ok_or("that sign-in waits for no return here")?;
        if (&order.host, order.port, &order.path) != (&callback.host, callback.port, &callback.path) {
            return Err("that sign-in's program listens elsewhere");
        }
        let state = oauth_state_of(&order.query).unwrap_or_default();
        if !bool::from(state.as_bytes().ct_eq(callback.state.as_bytes())) {
            return Err("it is another sign-in's return");
        }
        shared.returned = true;
        Ok(callback.clone())
    })?;
    for pair in order.query.split('&') {
        let (key, code) = pair.split_once('=').unwrap_or((pair, ""));
        if oauth_percent_decode(key) == "code" && !code.is_empty() {
            session.hide(code);
            session.hide(&oauth_percent_decode(code));
        }
    }
    Ok(to)
}

/// A session called off
/// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepCancel`]): its
/// whole group ended (waited for, at most [`CANCEL_WAIT`]), what it printed
/// let go. `cancelled` when this ended it; again, or for a session that had
/// ended or is not known, false. One not ended in that time stays known, so
/// its profile's removal still waits for it ([`end_removed`]) and it counts
/// as running until it has ended ([`Sessions::sweep`] lets it go then).
pub(super) async fn cancel(session_id: &str) -> IntegrationResult {
    let store = sessions();
    let Some(session) = store.get(session_id) else {
        return IntegrationResult::OwnerStepCancelled { session_id: session_id.to_owned(), cancelled: false };
    };
    let deadline = tokio::time::Instant::now() + CANCEL_WAIT;
    let was_running = !session.state().is_terminal();
    if was_running {
        // Kept whether or not its task listens yet: one called off before
        // its task first ran ends at that task's first look.
        session.cancel.send_replace(true);
        session.ended_by(deadline).await;
    }
    let state = session.state();
    let cancelled = was_running && state == OwnerStepSessionState::Cancelled;
    if state.is_terminal() {
        store.remove(session_id);
    }
    IntegrationResult::OwnerStepCancelled { session_id: session_id.to_owned(), cancelled }
}

/// A one-shot step of the owner's under way ([`Runner::owner_step`]), kept
/// where its profile's removal finds it ([`end_removed`]) from before its
/// folder is made until its program has ended, when this is dropped. No
/// screen reads it, so it is no [`Session`].
pub(super) struct OneShot {
    step: Arc<Step>,
    /// Dropped after `step` is let go of: with every other it gave out
    /// gone, the step is over ([`watch::Sender::closed`]).
    told: watch::Receiver<bool>,
}

/// What a removal knows of a [`OneShot`].
struct Step {
    data: PathBuf,
    integration: String,
    profile: String,
    /// Set to call it off; its receivers all gone once it is over.
    off: watch::Sender<bool>,
}

/// Every one-shot step under way on this node.
static STEPS: Mutex<Vec<Arc<Step>>> = Mutex::new(Vec::new());

impl OneShot {
    /// Known from here on. The profile's lock is held.
    pub(super) fn new(runner: &Runner, run: &IntegrationRunSpec) -> OneShot {
        let (off, told) = watch::channel(false);
        let step = Arc::new(Step { data: runner.data.clone(), integration: run.integration_id.clone(), profile: run.profile.clone(), off });
        STEPS.lock().unwrap_or_else(PoisonError::into_inner).push(step.clone());
        OneShot { step, told }
    }

    /// Set once its profile is removed.
    pub(super) fn told(&self) -> watch::Receiver<bool> {
        self.told.clone()
    }

    /// Whether its profile has been removed by now.
    pub(super) fn called_off(&self) -> bool {
        *self.told.borrow()
    }
}

impl Drop for OneShot {
    fn drop(&mut self) {
        STEPS.lock().unwrap_or_else(PoisonError::into_inner).retain(|step| !Arc::ptr_eq(step, &self.step));
    }
}

/// Every live session and one-shot step ([`OneShot`]) of a profile being
/// removed ([`pill_proto::integrations_exec::IntegrationOp::ProfileWipe`])
/// called off, under the profile's lock and before its folder goes: a
/// program still signing in would write its login back into the removed
/// profile. Each program is waited for, all at once, at most
/// [`CANCEL_WAIT`]: it has been reaped by then, and whatever else ran in its
/// group sent `SIGKILL`. The node's own sign-in ([`NativeSession`]) is only
/// told, as it takes that same lock before it keeps anything. The sessions
/// stay for their screens to read why they ended.
pub(super) async fn end_removed(runner: &Runner, integration: &str, profile: &str) {
    let live = sessions().live_of(&runner.data, integration, profile);
    let steps: Vec<Arc<Step>> = STEPS.lock().unwrap_or_else(PoisonError::into_inner).iter().filter(|step| step.data == runner.data && step.integration == integration && step.profile == profile).cloned().collect();
    for session in &live {
        session.removed.store(true, Ordering::SeqCst);
        session.cancel.send_replace(true);
    }
    for step in &steps {
        step.off.send_replace(true);
    }
    let deadline = tokio::time::Instant::now() + CANCEL_WAIT;
    let mut left = 0;
    for session in live.iter().filter(|session| session.program) {
        session.ended_by(deadline).await;
        left += usize::from(!session.state().is_terminal());
    }
    for step in &steps {
        left += usize::from(tokio::time::timeout_at(deadline, step.off.closed()).await.is_err());
    }
    if left > 0 {
        tracing::warn!(integration, profile, left, "a removed profile's sign-in has not ended in time: its folder goes while it may still write there");
    }
}

/// The owner's answer to what a session asks for now
/// ([`pill_proto::integrations_exec::IntegrationOp::OwnerStepInput`]):
/// checked again here, handed to its sign-in once, and dropped. Refused
/// when the session asks for nothing, for something else, or has been
/// answered already. Never logged, kept or said back.
pub(super) fn input(session_id: &str, kind: OwnerStepPromptKind, value: SecretString) -> IntegrationResult {
    if let Err(why) = owner_step_input_check(kind, value.expose()) {
        return refused(&why);
    }
    let Some(session) = sessions().get(session_id) else {
        return refused("that sign-in session is not running on this machine: start it again");
    };
    session.see();
    let Some(to) = session.answers.lock().unwrap_or_else(PoisonError::into_inner).clone() else {
        return refused("that sign-in asks for nothing");
    };
    let asked = session.with(|shared| shared.asking.take_if(|asking| *asking == kind).is_some());
    if !asked {
        return refused("that sign-in is not asking for that now");
    }
    match to.try_send(Answer { kind, value }) {
        Ok(()) => IntegrationResult::OwnerStepInputAccepted { session_id: session_id.to_owned() },
        Err(_) => refused("that sign-in has ended: start it again"),
    }
}

/// Reads from a pipe while there is one; never ready once it is gone.
async fn read_from<R: AsyncRead + Unpin>(pipe: &mut Option<R>, buffer: &mut [u8]) -> std::io::Result<usize> {
    match pipe {
        Some(pipe) => pipe.read(buffer).await,
        None => std::future::pending().await,
    }
}

/// Sleeps until `at`, where there is one; else never wakes.
async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The one line end a step at a terminal waits for
/// ([`Prepared::enter_on`]): typed once, [`ENTER_AFTER`] after either
/// output holds its words, then let go of.
struct Enter {
    keys: Keys,
    on: String,
    /// The end of each output, as read: the words may come in pieces.
    tails: [Vec<u8>; 2],
    /// When it is typed, once the words have come.
    due: Option<tokio::time::Instant>,
}

impl Enter {
    fn new(keys: Keys, on: String) -> Enter {
        Enter { keys, on, tails: [Vec::new(), Vec::new()], due: None }
    }

    /// Looks for the words in what one output just gave, joined to what it
    /// gave before: never across the two, nor split by a colour.
    fn read(&mut self, stream: OwnerStepStream, bytes: &[u8]) {
        if self.due.is_some() {
            return;
        }
        let tail = &mut self.tails[at(stream)];
        tail.extend_from_slice(bytes);
        if strip_ansi(&String::from_utf8_lossy(tail)).contains(&self.on) {
            self.due = Some(tokio::time::Instant::now() + ENTER_AFTER);
            self.tails = [Vec::new(), Vec::new()];
        } else if tail.len() > ENTER_TAIL {
            tail.drain(..tail.len() - ENTER_TAIL);
        }
    }
}

/// Runs a session to its end: what it prints read and sent on as it comes,
/// the key it waits for typed once (`enter`), then its group ended, however
/// it ended, then `change` finished.
#[allow(clippy::too_many_arguments)]
async fn drive(session: Arc<Session>, mut child: tokio::process::Child, out: StdoutReader, mut group: Ends, prepared: Prepared, wait: Duration, program: String, mut enter: Option<Enter>, change: Option<crate::mcp_host::SignChange>) {
    let mut out = Some(out);
    let mut err = child.stderr.take();
    let mut cancel = session.cancel.subscribe();
    let mut emitter = Emitter::new(&session, &prepared);
    let deadline = tokio::time::Instant::now() + wait;
    let mut idle = tokio::time::interval(IDLE_CHECK);
    let (mut out_buffer, mut err_buffer) = ([0u8; 8 * 1024], [0u8; 8 * 1024]);
    let mut flush_at: Option<tokio::time::Instant> = None;
    let mut drain_until: Option<tokio::time::Instant> = None;
    let mut exited: Option<std::process::ExitStatus> = None;
    let ending = loop {
        if *cancel.borrow_and_update() {
            break Ending::Cancelled(session.called_off());
        }
        if exited.is_some() && out.is_none() && err.is_none() {
            break Ending::Exited;
        }
        let enter_due = enter.as_ref().and_then(|enter| enter.due);
        tokio::select! {
            biased;
            _ = cancel.changed() => break Ending::Cancelled(session.called_off()),
            () = tokio::time::sleep_until(deadline) => break Ending::Expired,
            // Taken, so never twice; one that ended meanwhile reads nothing.
            () = until(enter_due) => {
                if let Some(enter) = enter.take() {
                    let _ = enter.keys.enter();
                }
            }
            _ = idle.tick() => {
                if session.forgotten() {
                    break Ending::Cancelled(Some("no screen was waiting for it any more".into()));
                }
            }
            read = read_from(&mut out, &mut out_buffer) => match read {
                Ok(0) | Err(_) => out = None,
                Ok(n) => {
                    if let Some(enter) = enter.as_mut() {
                        enter.read(OwnerStepStream::Stdout, &out_buffer[..n]);
                    }
                    emitter.read(OwnerStepStream::Stdout, &out_buffer[..n]);
                    flush_at = Some(tokio::time::Instant::now() + PARTIAL_FLUSH);
                }
            },
            read = read_from(&mut err, &mut err_buffer) => match read {
                Ok(0) | Err(_) => err = None,
                Ok(n) => {
                    if let Some(enter) = enter.as_mut() {
                        enter.read(OwnerStepStream::Stderr, &err_buffer[..n]);
                    }
                    emitter.read(OwnerStepStream::Stderr, &err_buffer[..n]);
                    flush_at = Some(tokio::time::Instant::now() + PARTIAL_FLUSH);
                }
            },
            () = until(flush_at) => {
                flush_at = None;
                emitter.pause();
            }
            // The rest of what it wrote is read for a moment: a pipe still
            // held by what it left running is given up on.
            status = child.wait(), if exited.is_none() => match status {
                Ok(status) => {
                    exited = Some(status);
                    drain_until = Some(tokio::time::Instant::now() + EXIT_DRAIN);
                }
                Err(why) => break Ending::Failed(format!("{program} could not be waited for: {why}")),
            },
            () = until(drain_until) => break Ending::Exited,
        }
    };
    // Nothing after the loop reads what it writes: let go of it before its
    // group is ended. On a terminal this comes first: macOS drains a
    // terminal's output on its last close with no deadline while the near
    // end is still open, so a leader that wrote what was not read yet would
    // never finish exiting, and `end_group` would wait for it for ever.
    // Its keys never typed hold the near end open too.
    drop(enter);
    drop(out);
    drop(err);
    // Whatever way it ended, nothing of its group is left running: one
    // ended here while its leader runs is killed once, before that leader
    // is reaped, and the drop then does nothing. After a normal end, or a
    // cancel or expiry that lands once its leader has exited already (in
    // [`EXIT_DRAIN`], where `end_group` signals nothing), the drop ends
    // what it left.
    if !matches!(ending, Ending::Exited) {
        end_group(&mut child, &mut group).await;
    }
    drop(group);
    if let Some(change) = change {
        change.finish().await;
    }
    match ending {
        Ending::Exited => {
            emitter.finish();
            let code = exited.and_then(|status| status.code());
            match code {
                Some(0) => session.end(OwnerStepSessionState::Done, Some(0), None),
                Some(code) => session.end(OwnerStepSessionState::Failed, Some(code), Some(format!("{program} ended with exit code {code}"))),
                None => session.end(OwnerStepSessionState::Failed, None, Some(format!("{program} was ended by a signal"))),
            }
        }
        Ending::Expired => {
            emitter.finish();
            session.end(OwnerStepSessionState::Expired, None, Some(format!("{program} timed out after {}s", wait.as_secs())));
        }
        Ending::Cancelled(why) => session.end(OwnerStepSessionState::Cancelled, None, why),
        Ending::Failed(why) => session.end(OwnerStepSessionState::Failed, None, Some(why)),
    }
    drop(emitter);
    // Its run's folders and file secrets go now, never before its group.
    drop(prepared);
}

/// Ends a session's whole process group, while its leader is not reaped
/// yet (its group id can be no one else's): `SIGTERM`, then `SIGKILL` once
/// the leader has ended or after [`TERM_GRACE`] (with [`Ends::fire`], so
/// the guard never signals the id again once the leader is reaped), then
/// the leader reaped, waited on [`crate::tasks::REAP`] at most. One that
/// ended already is reaped, and what it left goes with [`Ends`].
pub(super) async fn end_group(child: &mut tokio::process::Child, group: &mut Ends) {
    if !matches!(child.try_wait(), Ok(None)) {
        return;
    }
    // No process groups to signal: the program itself is ended.
    if cfg!(not(unix)) {
        crate::tasks::kill_within(child, crate::tasks::REAP).await;
        return;
    }
    let Some(id) = group.pid().and_then(|pid| i32::try_from(pid).ok()).filter(|pid| *pid > 0) else {
        crate::tasks::kill_within(child, crate::tasks::REAP).await;
        return;
    };
    signal_group(id, Signal::Term);
    let deadline = Instant::now() + TERM_GRACE;
    while !leader_ended(id) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    group.fire();
    crate::tasks::kill_within(child, crate::tasks::REAP).await;
}

/// Turns what a session reads into scrubbed pieces and what is found in
/// them, holding back what could be the start of a secret or an escape.
struct Emitter<'a> {
    session: &'a Session,
    prepared: &'a Prepared,
    /// Every form of every secret the profile keeps, and of what the session
    /// was given since ([`Emitter::learn`]).
    forms: Vec<String>,
    /// The longest of `forms`.
    longest_form: usize,
    /// How many secrets the session was given are in `forms`.
    hidden: usize,
    /// Every form of many lines, as it shows, with its borders: built once
    /// ([`multiline_patterns`]), shared by every [`Suppress`].
    patterns: Vec<Arc<Pattern>>,
    /// Whether a line not ended yet may go out as it is: never where a
    /// pattern (a pairing link, the integration's own redaction) could match
    /// across the cut.
    partial_ok: bool,
    parser: OwnerStepParser,
    /// Read and not sent yet, by stream: text, and the bytes of a character
    /// not read whole yet.
    pending: [String; 2],
    raw: [Vec<u8>; 2],
    /// The last piece of each stream was cut out of a line.
    cut: [bool; 2],
    /// A line that could not be sent within [`PENDING_MOST`] or the
    /// longest secret form, whichever is more (a secret run, or an escape,
    /// held back past both), went out as one [`REDACTED`]: the rest of that
    /// line is dropped until its end (`#23538` Review 1 P2-1, Review 2 P2),
    /// and first what is left of a secret of many lines it was the start
    /// of ([`Suppress`]), so none of that secret's later lines goes out.
    suppressed: [Option<Suppress>; 2],
}

/// What is dropped of a stream whose line went out as one [`REDACTED`].
#[derive(Debug, Default)]
struct Suppress {
    /// Bytes shown (as [`shown`] shows them) still to drop before the
    /// line's end is looked for: what is left of a secret of many lines
    /// the dropped text ended in the start of ([`remainder_with_shown`]),
    /// or one that started inside it ([`Confirm`]).
    rem: usize,
    /// A terminal escape not read whole yet: the rest of it is dropped and
    /// counts for nothing, and no `\n` in it ends the line.
    escape: Escape,
    /// Where the shown text dropped so far ends in each secret form of
    /// many lines, so a copy of one starting anywhere in it is seen at
    /// the line's end (`#25650` Review 1 P2-1).
    trackers: Vec<Tracker>,
    /// The line's end was a form's line end: what follows is held while
    /// it goes on as that form.
    confirm: Option<Confirm>,
}

/// A `\n` shown that would end a dropped line, the dropped text ending
/// there in the start of a form of many lines: what follows it, held
/// (at most [`PENDING_MOST`]) until it shows whether that form goes on.
#[derive(Debug, Default)]
struct Confirm {
    /// Each start that may go on: its tracker and how much of its body is
    /// read.
    candidates: Vec<(usize, usize)>,
    /// What was read since that `\n`, as read.
    probe: String,
}

/// How a dropped stream's read ended.
#[derive(Debug, PartialEq, Eq)]
enum Skip {
    /// All of it dropped: the line goes on.
    Dropped,
    /// The line ended at a `\n`: what follows it, read as ever.
    Ended(String),
}

impl Suppress {
    /// What a line that went out as one [`REDACTED`] drops, from what was
    /// held of it: the rest of a secret of many lines it ended in the start
    /// of, an escape it ended inside, and where it ends in each form of
    /// many lines (`patterns`, [`multiline_patterns`] of `forms`, built
    /// once and shared).
    fn new(held: &str, forms: &[String], patterns: &[Arc<Pattern>]) -> Suppress {
        let held_shown = if patterns.is_empty() { String::new() } else { shown(held) };
        let trackers = patterns
            .iter()
            .map(|pattern| {
                let mut tracker = Tracker::new(Arc::clone(pattern));
                let tail = &held_shown.as_bytes()[held_shown.len().saturating_sub(tracker.body().len())..];
                tail.iter().for_each(|b| tracker.push(*b));
                tracker
            })
            .collect();
        let rem = remainder_with_shown(held, (!patterns.is_empty()).then_some(held_shown.as_str()), forms);
        Suppress { rem, escape: Escape::at_end(held), trackers, confirm: None }
    }

    /// Walks `text` as dropped: escapes, control characters and screens
    /// cleared count for nothing, shown bytes for [`Suppress::rem`] until
    /// it is used up, and then the first `\n` shown ends the line, unless
    /// the text dropped ends there in a line of a form of many lines and
    /// what follows goes on as it ([`Confirm`]): then that form's rest is
    /// dropped first. Where the line ends, what follows it in `text`.
    fn skip(&mut self, text: &str) -> Skip {
        for (at, c) in text.char_indices() {
            // Only an escape shows a form feed: it counts for nothing.
            let shown = self.escape.step(c).filter(|shown| *shown != '\u{c}');
            if let Some(confirm) = self.confirm.as_mut() {
                confirm.probe.push(c);
                if let Some(shown) = shown {
                    let mut buf = [0; 4];
                    let bytes = shown.encode_utf8(&mut buf).as_bytes();
                    bytes.iter().for_each(|b| self.trackers.iter_mut().for_each(|tracker| tracker.push(*b)));
                    let trackers = &self.trackers;
                    confirm.candidates.retain_mut(|(tracker, pos)| {
                        let body = trackers[*tracker].body().as_bytes();
                        let goes_on = body[*pos..].starts_with(bytes);
                        if goes_on {
                            *pos += bytes.len();
                        }
                        goes_on
                    });
                    if confirm.candidates.is_empty() {
                        // Not that form: the line ended at that `\n`, and
                        // all held since goes out as ever.
                        let mut rest = std::mem::take(&mut confirm.probe);
                        rest.push_str(&text[at + c.len_utf8()..]);
                        return Skip::Ended(rest);
                    }
                    if confirm.candidates.iter().any(|(tracker, pos)| *pos == trackers[*tracker].body().len() || trackers[*tracker].body().as_bytes()[*pos - 1] == b'\n') {
                        self.settle();
                        continue;
                    }
                }
                if self.confirm.as_ref().is_some_and(|confirm| confirm.probe.len() > PENDING_MOST) {
                    // Held past the most: kept dropped, never sent.
                    self.settle();
                }
                continue;
            }
            let Some(shown) = shown else { continue };
            let mut buf = [0; 4];
            shown.encode_utf8(&mut buf).bytes().for_each(|b| self.trackers.iter_mut().for_each(|tracker| tracker.push(b)));
            if self.rem > 0 {
                self.rem = self.rem.saturating_sub(shown.len_utf8());
            } else if shown == '\n' {
                let candidates: Vec<(usize, usize)> = self.trackers.iter().enumerate().flat_map(|(i, tracker)| tracker.starts().map(move |k| (i, k))).collect();
                if candidates.is_empty() {
                    return Skip::Ended(text[at + 1..].to_owned());
                }
                self.confirm = Some(Confirm { candidates, probe: String::new() });
            }
        }
        Skip::Dropped
    }

    /// A start held went on as its form (a whole line more, or its end),
    /// or was held past the most: what is held is dropped, and the most
    /// any start still going on has left is dropped next.
    fn settle(&mut self) {
        if let Some(confirm) = self.confirm.take() {
            self.rem = confirm.candidates.iter().map(|(tracker, pos)| self.trackers[*tracker].body().len() - pos).max().unwrap_or(0);
        }
    }
}

/// One secret form of many lines, as it shows (less one `\n` it ends in),
/// and its borders (Knuth–Morris–Pratt, [`borders`]).
#[derive(Debug)]
struct Pattern {
    body: String,
    border: Vec<usize>,
}

impl Pattern {
    fn new(body: String) -> Pattern {
        let border = borders(body.as_bytes());
        Pattern { body, border }
    }
}

/// Every form of many lines of `forms`, each once, as it shows (less one
/// `\n` it ends in), with its borders: built once for an emitter, so a
/// line dropped again never builds them again (Follow-Up 2f m-2). A form
/// with no `\n` is passed over unstripped: stripping never shows one that
/// was not there.
fn multiline_patterns(forms: &[String]) -> Vec<Arc<Pattern>> {
    let mut patterns: Vec<Arc<Pattern>> = Vec::new();
    for form in forms {
        if !form.contains('\n') {
            continue;
        }
        let form = shown(form);
        let body = form.strip_suffix('\n').unwrap_or(&form);
        if body.contains('\n') && !patterns.iter().any(|known| known.body == body) {
            patterns.push(Arc::new(Pattern::new(body.to_owned())));
        }
    }
    patterns
}

/// How much of one [`Pattern`]'s start the shown text read so far ends in
/// (Knuth–Morris–Pratt).
#[derive(Debug)]
struct Tracker {
    pattern: Arc<Pattern>,
    q: usize,
}

impl Tracker {
    fn new(pattern: Arc<Pattern>) -> Tracker {
        Tracker { pattern, q: 0 }
    }

    fn body(&self) -> &str {
        &self.pattern.body
    }

    fn push(&mut self, b: u8) {
        self.q = kmp_step(self.pattern.body.as_bytes(), &self.pattern.border, self.q, b);
    }

    /// Every proper start of the body, on a character's boundary, that
    /// what was read ends in, longest first.
    fn starts(&self) -> impl Iterator<Item = usize> + '_ {
        let Pattern { body, border } = &*self.pattern;
        std::iter::successors(Some(self.q).filter(|q| *q > 0), |q| Some(border[q - 1]).filter(|q| *q > 0)).filter(|k| *k < body.len() && body.is_char_boundary(*k))
    }
}

/// `text` as it shows ([`strip_ansi`]), less the form feeds only a screen
/// cleared shows.
fn shown(text: &str) -> String {
    let mut out = strip_ansi(text);
    out.retain(|c| c != '\u{c}');
    out
}

/// Where a terminal escape is, as [`strip_ansi`] reads one character at a
/// time, so text read in pieces is read as it would be whole.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
enum Escape {
    /// In none.
    #[default]
    None,
    /// Just after `ESC`.
    Esc,
    /// In `ESC [`, with its parameters so far (as many as [`strip_ansi`]
    /// keeps).
    Csi(String),
    /// In `ESC ]`, `ESC P`, `ESC _` or `ESC ^`, until `BEL` or `ESC`.
    Text,
    /// Just after the `ESC` that ends one of those: a `\` after it is
    /// dropped too.
    TextEsc,
    /// After `ESC (` and the like: one character more is dropped.
    Charset,
}

impl Escape {
    /// The character `c` shows, as [`strip_ansi`] shows it, if any: a form
    /// feed (`\u{c}`) for a screen cleared.
    fn step(&mut self, c: char) -> Option<char> {
        match std::mem::take(self) {
            Escape::None => match c {
                '\u{1b}' => {
                    *self = Escape::Esc;
                    None
                }
                '\n' | '\t' => Some(c),
                c if c.is_control() => None,
                c => Some(c),
            },
            Escape::Esc => match c {
                '[' => {
                    *self = Escape::Csi(String::new());
                    None
                }
                ']' | 'P' | '_' | '^' => {
                    *self = Escape::Text;
                    None
                }
                '(' | ')' | '*' | '+' | '#' | '%' => {
                    *self = Escape::Charset;
                    None
                }
                'c' => Some('\u{c}'),
                _ => None,
            },
            Escape::Csi(mut params) => {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    return (c == 'J' && (params == "2" || params == "3")).then_some('\u{c}');
                }
                if params.len() < 32 {
                    params.push(c);
                }
                *self = Escape::Csi(params);
                None
            }
            Escape::Text => {
                match c {
                    '\u{7}' => {}
                    '\u{1b}' => *self = Escape::TextEsc,
                    _ => *self = Escape::Text,
                }
                None
            }
            Escape::TextEsc if c == '\\' => None,
            Escape::TextEsc => self.step(c),
            Escape::Charset => None,
        }
    }

    /// Where an escape is at the end of `text`, read from none.
    fn at_end(text: &str) -> Escape {
        let mut escape = Escape::None;
        for c in text.chars() {
            escape.step(c);
        }
        escape
    }
}

/// [`strip_ansi`] of `text`, the same text, and for every byte of it where
/// in `text` the character it shows starts (a screen cleared: its `ESC`).
fn strip_ansi_with_map(text: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(text.len());
    let mut map = Vec::with_capacity(text.len());
    let mut escape = Escape::None;
    let mut escape_at = 0;
    for (at, c) in text.char_indices() {
        let shown = escape.step(c);
        if escape == Escape::Esc {
            escape_at = at;
        }
        if let Some(shown) = shown {
            // A form feed is only ever shown for an escape: `\u{c}` itself
            // is a control character, dropped.
            let from = if shown == '\u{c}' { escape_at } else { at };
            out.push(shown);
            map.extend(std::iter::repeat_n(from, shown.len_utf8()));
        }
    }
    (out, map)
}

/// `stripped` ([`strip_ansi`]) less its form feeds (screens cleared), and
/// for every byte of that the byte of `stripped` it is: so a secret split
/// by a screen cleared is found whole, and mapped back (Follow-Up 2f N-A).
/// `None` with no form feed in it: nothing more to look at.
fn without_form_feeds(stripped: &str) -> Option<(String, Vec<usize>)> {
    if !stripped.contains('\u{c}') {
        return None;
    }
    let mut out = String::with_capacity(stripped.len());
    let mut map = Vec::with_capacity(stripped.len());
    for (at, c) in stripped.char_indices() {
        if c != '\u{c}' {
            out.push(c);
            map.extend(at..at + c.len_utf8());
        }
    }
    Some((out, map))
}

/// How much of `ready` (no escape not read whole at its end) may go out
/// now: never the start of a secret ([`secret_hold`]) at its end, as it is
/// or as it shows once its escapes are stripped (a secret's start split by
/// an escape, or by a `\r`), or once the screens cleared are left out too
/// (one split by `ESC [2J`), and never a cut inside a whole one any of
/// those ways. With no escape or control character in it, as it is alone,
/// without stripping anything.
fn send_end(ready: &str, forms: &[String]) -> usize {
    if !ready.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return ready.len() - secret_hold(ready, forms);
    }
    let (stripped, map) = strip_ansi_with_map(ready);
    // Shown with no screen cleared, each byte mapped onto `ready`.
    let no_ff = without_form_feeds(&stripped).map(|(no_ff, to_stripped)| {
        let to_ready: Vec<usize> = to_stripped.into_iter().map(|at| map[at]).collect();
        (no_ff, to_ready)
    });
    let raw_end = ready.len() - secret_hold(ready, forms);
    let stripped_hold = secret_hold(&stripped, forms);
    let stripped_end = if stripped_hold == 0 { ready.len() } else { map[stripped.len() - stripped_hold] };
    let no_ff_end = no_ff.as_ref().map_or(ready.len(), |(no_ff, no_ff_map)| {
        let hold = secret_hold(no_ff, forms);
        if hold == 0 { ready.len() } else { no_ff_map[no_ff.len() - hold] }
    });
    let mut end = raw_end.min(stripped_end).min(no_ff_end);
    // Moved back out of any whole secret, as it is, as it shows and as it
    // shows with no screen cleared, until it is inside none any way: each
    // step only goes back.
    loop {
        let raw_cut = cut_outside_patterns(ready.as_bytes(), end, forms);
        let shown = map.partition_point(|from| *from < raw_cut);
        let shown_cut = cut_outside_patterns(stripped.as_bytes(), shown, forms);
        let mut next = if shown_cut == shown { raw_cut } else { map[shown_cut] };
        if let Some((no_ff, no_ff_map)) = no_ff.as_ref() {
            let nf_pos = no_ff_map.partition_point(|from| *from < next);
            let nf_cut = cut_outside_patterns(no_ff.as_bytes(), nf_pos, forms);
            if nf_cut < nf_pos {
                next = no_ff_map[nf_cut];
            }
        }
        if next == end {
            break;
        }
        end = next;
    }
    debug_assert!(ready.is_char_boundary(end));
    end
}

/// How many bytes shown are left of a secret of many lines that `held`
/// ends in the start of, as it is or as it shows ([`shown`], as
/// [`Suppress`] and its trackers read it: a start split by a screen
/// cleared too): the most any form with a `\n` still to come may have
/// left, from the shortest start of it `held` ends in. A form's own last
/// `\n` is left to end the line: what is left stops before it. Nothing for
/// a form of one line (one `\n` at its end aside), or one `held` is past
/// the last `\n` of already: the line's end is then the next `\n`.
/// `held_shown`, when given, is `shown(held)` already made, so it is not
/// made twice; with no form of many lines it is not made at all.
fn remainder_with_shown(held: &str, held_shown: Option<&str>, forms: &[String]) -> usize {
    if !forms.iter().any(|form| form.strip_suffix('\n').unwrap_or(form).contains('\n')) {
        return 0;
    }
    let made;
    let stripped = match held_shown {
        Some(held_shown) => held_shown,
        None => {
            made = shown(held);
            made.as_str()
        }
    };
    let mut rem = 0;
    for form in forms {
        let body = form.strip_suffix('\n').unwrap_or(form);
        let Some(last_nl) = body.rfind('\n') else { continue };
        let shortest = [held, stripped].into_iter().filter_map(|text| shortest_start_at_end(text, body, last_nl)).min();
        if let Some(k) = shortest {
            rem = rem.max(shown(&body[k..]).len());
        }
    }
    rem
}

/// [`remainder_with_shown`] with `shown(held)` made as needed.
#[cfg(test)]
fn remainder(held: &str, forms: &[String]) -> usize {
    remainder_with_shown(held, None, forms)
}

/// `border[j]`: the longest proper prefix of `pattern[..=j]` that ends it.
fn borders(pattern: &[u8]) -> Vec<usize> {
    let mut border = vec![0; pattern.len()];
    let mut q = 0;
    for (j, &b) in pattern.iter().enumerate().skip(1) {
        while q > 0 && b != pattern[q] {
            q = border[q - 1];
        }
        if b == pattern[q] {
            q += 1;
        }
        border[j] = q;
    }
    border
}

/// How much of `pattern`'s start the text read ends in, `q` before `b`.
fn kmp_step(pattern: &[u8], border: &[usize], mut q: usize, b: u8) -> usize {
    if pattern.is_empty() {
        return 0;
    }
    if q == pattern.len() {
        q = border[q - 1];
    }
    while q > 0 && b != pattern[q] {
        q = border[q - 1];
    }
    if b == pattern[q] {
        q += 1;
    }
    q
}

/// The shortest `k` in `1..=upto`, on a character's boundary of `form`,
/// such that `text` ends in `form[..k]`: in O(`upto` + `text`), by the
/// borders of `form[..upto]` (Knuth–Morris–Pratt) over `text`'s last
/// `upto` bytes.
fn shortest_start_at_end(text: &str, form: &str, upto: usize) -> Option<usize> {
    let pattern = &form.as_bytes()[..upto.min(form.len())];
    if pattern.is_empty() {
        return None;
    }
    let border = borders(pattern);
    let bytes = text.as_bytes();
    let q = bytes[bytes.len().saturating_sub(pattern.len())..].iter().fold(0, |q, b| kmp_step(pattern, &border, q, *b));
    // Every start of `pattern` `text` ends in, longest first.
    std::iter::successors(Some(q).filter(|q| *q > 0), |q| Some(border[q - 1]).filter(|q| *q > 0)).filter(|k| form.is_char_boundary(*k)).last()
}

fn at(stream: OwnerStepStream) -> usize {
    match stream {
        OwnerStepStream::Stdout => 0,
        OwnerStepStream::Stderr => 1,
    }
}

impl<'a> Emitter<'a> {
    fn new(session: &'a Session, prepared: &'a Prepared) -> Emitter<'a> {
        let forms = scrub_forms(&prepared.secrets);
        let patterns = multiline_patterns(&forms);
        Emitter {
            session,
            prepared,
            longest_form: longest_secret_form(&forms),
            hidden: 0,
            forms,
            patterns,
            partial_ok: prepared.redact.is_none() && prepared.link.is_none(),
            parser: OwnerStepParser::new(),
            pending: [String::new(), String::new()],
            raw: [Vec::new(), Vec::new()],
            cut: [false, false],
            suppressed: [None, None],
        }
    }

    /// Takes in what the session was given since the last piece
    /// ([`Session::hide`]), before anything more goes out: it was hidden
    /// before the program could read it, so before it could print it.
    fn learn(&mut self) {
        let Some(hidden) = self.session.hidden_since(self.hidden) else { return };
        self.hidden = hidden.len();
        let secrets: Vec<String> = self.prepared.secrets.iter().cloned().chain(hidden).collect();
        self.forms = scrub_forms(&secrets);
        self.longest_form = longest_secret_form(&self.forms);
        self.patterns = multiline_patterns(&self.forms);
    }

    /// Bytes read from one stream: every whole line goes out now. A line
    /// that cannot go out within [`PENDING_MOST`] or the longest secret
    /// form, whichever is more, because what it ends in is held back (a
    /// secret repeating past both, whose whole run is held) goes as one
    /// [`REDACTED`] and the rest of it is dropped until its end, so what is
    /// held stays bounded and no part of a secret goes out: first what is
    /// left of a secret of many lines it ended in the start of
    /// ([`remainder_with_shown`]), its escapes counting for nothing, then
    /// up to the next `\n` shown, past it while what follows goes on as a
    /// secret of many lines that started in what was dropped
    /// ([`Suppress::skip`]).
    /// One secret longer than [`PENDING_MOST`] (a key file of many lines)
    /// is held whole and scrubbed as ever.
    fn read(&mut self, stream: OwnerStepStream, bytes: &[u8]) {
        self.learn();
        let i = at(stream);
        self.raw[i].extend_from_slice(bytes);
        let mut text = decode(&mut self.raw[i]);
        if let Some(suppress) = self.suppressed[i].as_mut() {
            let Skip::Ended(rest) = suppress.skip(&text) else { return };
            self.suppressed[i] = None;
            self.cut[i] = false;
            self.emit(stream, "\n".to_owned());
            text = rest;
        }
        self.pending[i].push_str(&text);
        if let Some(end) = self.pending[i].rfind('\n') {
            self.send(stream, end + 1, false);
        }
        if self.pending[i].len() > PENDING_MOST {
            let end = self.pending[i].len();
            self.send(stream, end, false);
            if self.pending[i].len() > PENDING_MOST.max(self.longest_form) {
                let held = std::mem::take(&mut self.pending[i]);
                self.suppressed[i] = Some(Suppress::new(&held, &self.forms, &self.patterns));
                self.cut[i] = true;
                self.emit(stream, REDACTED.to_owned());
            }
        }
    }

    /// The output paused: a line not ended yet goes out (a prompt that
    /// waits), and a QR drawn whole is shown. Never a line that holds a
    /// terminal escape: a secret split by one is only whole once the escape
    /// is stripped, so it waits for its line's end.
    fn pause(&mut self) {
        self.learn();
        if self.partial_ok {
            for stream in [OwnerStepStream::Stdout, OwnerStepStream::Stderr] {
                let end = self.pending[at(stream)].len();
                if end > 0 && !self.pending[at(stream)].contains('\u{1b}') {
                    self.send(stream, end, false);
                }
            }
        }
        if self.parser.settle() {
            self.session.push(OwnerStepStream::Stdout, String::new(), Some(self.parser.parsed().clone()));
        }
    }

    /// The output ended: all that is left goes out, and is read whole.
    fn finish(&mut self) {
        self.learn();
        for stream in [OwnerStepStream::Stdout, OwnerStepStream::Stderr] {
            let i = at(stream);
            if self.suppressed[i].take().is_some() {
                // The rest of a line already sent as one marker.
                self.raw[i].clear();
                self.pending[i].clear();
                continue;
            }
            let rest = String::from_utf8_lossy(&std::mem::take(&mut self.raw[i])).into_owned();
            self.pending[i].push_str(&rest);
            let end = self.pending[i].len();
            self.send(stream, end, true);
        }
        if self.parser.finish() {
            self.session.push(OwnerStepStream::Stdout, String::new(), Some(self.parser.parsed().clone()));
        }
    }

    /// Sends up to `upto` bytes of a stream's pending text: less, unless
    /// `last`, what could be the start of a secret or an escape.
    fn send(&mut self, stream: OwnerStepStream, upto: usize, last: bool) {
        let i = at(stream);
        let mut end = upto.min(self.pending[i].len());
        if !last {
            // The escape's hold first, then the secret's on what is left, so
            // a cut before an escape never sends a secret's start; and the
            // secret's on what that shows too, so a cut never sends the
            // start of one split by a whole escape or a `\r` either.
            let ready = &self.pending[i][..end];
            let after_ansi = ready.len() - ansi_hold(ready);
            end = send_end(&ready[..after_ansi], &self.forms);
        }
        if end == 0 {
            return;
        }
        let text: String = self.pending[i].drain(..end).collect();
        let front = self.cut[i];
        let back = !last && !text.ends_with('\n');
        self.cut[i] = back;
        let scrubbed = without_noise(&self.scrub(&text, front, back), front, last);
        if !scrubbed.is_empty() {
            self.emit(stream, scrubbed);
        }
    }

    /// One piece of scrubbed text out: read for what it shows, and pushed.
    fn emit(&mut self, stream: OwnerStepStream, scrubbed: String) {
        let found = self.parser.feed_from(stream, &scrubbed).then(|| self.parser.parsed().clone());
        self.session.push(stream, scrubbed, found);
    }

    /// Every secret the profile keeps, in every form (as read and as shown
    /// once the escapes are stripped, so none split by one is missed, and
    /// one overlapping another never leaves a piece of it: [`scrub_shown`]),
    /// the pairing link, and the integration's own redaction: at a `front`
    /// or `back` cut, what is left of a card number there goes too.
    fn scrub(&self, text: &str, front: bool, back: bool) -> String {
        let clean = scrub_shown(text, &self.forms);
        let clean = scrub_links(&clean, self.prepared.link.as_ref());
        match &self.prepared.redact {
            Some(redact) => redact.apply(&clean, front, back),
            None => clean,
        }
    }
}

/// A line a sign-in prints that is noise, not news: gh on a machine with
/// no clipboard tool says it could not copy the one-time code there
/// (`X Failed to copy one-time code to clipboard`), while the code and its
/// page are shown all the same. Never shown, never read as why it failed.
fn noise_line(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    line.contains("failed to copy") && line.contains("clipboard")
}

/// `text` with every whole [`noise_line`] in it taken out: never the rest
/// of a line already partly sent (`front`), nor a line not ended yet,
/// unless it is the `last` of what was printed.
fn without_noise(text: &str, front: bool, last: bool) -> String {
    let mut kept = String::with_capacity(text.len());
    for (n, line) in text.split_inclusive('\n').enumerate() {
        let whole = !(n == 0 && front) && (line.ends_with('\n') || last);
        if !(whole && noise_line(line)) {
            kept.push_str(line);
        }
    }
    kept
}

/// `text` as it shows ([`strip_ansi`]) with every run of `forms` found in
/// it replaced by one [`REDACTED`]: found as shown and as read (a form with
/// a `\r` in it), the one mapped onto the other, and the two merged, so a
/// form found one way overlapping one found the other goes whole
/// (`#25650` Review 1 N-1). Found too as it shows with no screen cleared
/// (one split by `ESC [2J`), mapped back. The form feeds outside the
/// secrets found stay, for [`OwnerStepParser`] (Follow-Up 2f N-A), but
/// for one directly between two secrets that touch once screens cleared
/// are taken out: it goes into their one [`REDACTED`], so nothing of
/// either goes out (fail closed, Follow-Up 2f M-1). One inside an escape
/// (a title) shows nothing. Text with no escape or control character in
/// it is scrubbed as it is.
fn scrub_shown(text: &str, forms: &[String]) -> String {
    if !text.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
        return scrub_with_forms(text, forms);
    }
    let (stripped, map) = strip_ansi_with_map(text);
    if forms.is_empty() {
        return stripped;
    }
    let mut found = merged_match_intervals(stripped.as_bytes(), forms);
    for (start, end) in merged_match_intervals(text.as_bytes(), forms) {
        let (from, to) = (map.partition_point(|at| *at < start), map.partition_point(|at| *at < end));
        if from < to {
            found.push((from, to));
        }
    }
    if let Some((no_ff, to_stripped)) = without_form_feeds(&stripped) {
        // A match starts and ends on a character's boundary: its last
        // byte's own, one on, ends it in `stripped` too.
        for (start, end) in merged_match_intervals(no_ff.as_bytes(), forms) {
            if start < end {
                found.push((to_stripped[start], to_stripped[end - 1] + 1));
            }
        }
    }
    found.sort_unstable();
    let mut out = String::with_capacity(stripped.len());
    let mut at = 0;
    let mut run: Option<(usize, usize)> = None;
    for (start, end) in found {
        match run {
            Some((run_start, run_end)) if start <= run_end => run = Some((run_start, run_end.max(end))),
            _ => {
                if let Some((run_start, run_end)) = run.replace((start, end)) {
                    out.push_str(&stripped[at..run_start]);
                    out.push_str(REDACTED);
                    at = run_end;
                }
            }
        }
    }
    if let Some((run_start, run_end)) = run {
        out.push_str(&stripped[at..run_start]);
        out.push_str(REDACTED);
        at = run_end;
    }
    out.push_str(&stripped[at..]);
    out
}

/// The text of `raw` that is whole characters, taken out of it: bytes that
/// are no character's become `U+FFFD`; the start of one not read whole yet
/// stays for the next read.
fn decode(raw: &mut Vec<u8>) -> String {
    let mut out = String::new();
    let mut from = 0;
    loop {
        match std::str::from_utf8(&raw[from..]) {
            Ok(text) => {
                out.push_str(text);
                from = raw.len();
                break;
            }
            Err(err) => {
                let valid = from + err.valid_up_to();
                out.push_str(std::str::from_utf8(&raw[from..valid]).unwrap_or_default());
                match err.error_len() {
                    Some(bad) => {
                        out.push('\u{fffd}');
                        from = valid + bad;
                    }
                    None => {
                        from = valid;
                        break;
                    }
                }
            }
        }
    }
    raw.drain(..from);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[cfg(unix)]
    use pill_proto::integrations_exec::IntegrationOp;
    use pill_proto::wire::NodeFrame;

    #[cfg(unix)]
    use super::super::{in_line, Clipboard};

    thread_local! {
        /// A test's own idle window for the sessions it starts on its thread.
        pub(super) static IDLE: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
    }

    #[cfg(unix)]
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pill-ostep-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::canonicalize(dir).unwrap()
    }

    #[cfg(unix)]
    fn runner(dir: &std::path::Path, program: &str, script: &str) -> Runner {
        let runner = Runner { data: dir.join("data"), path: std::ffi::OsString::from("/usr/bin:/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        std::fs::create_dir_all(runner.bin()).unwrap();
        let file = runner.bin().join(program);
        crate::test_files::write_executable(&file, script);
        runner
    }

    #[cfg(unix)]
    fn spec(program: &str) -> IntegrationRunSpec {
        IntegrationRunSpec { integration_id: "example".into(), profile: "work".into(), program: program.into(), argv: vec!["auth".into(), "login".into()], ..IntegrationRunSpec::default() }
    }

    fn id(name: &str) -> String {
        format!("ostep_{name}_{}", uuid::Uuid::new_v4().simple())
    }

    #[cfg(unix)]
    async fn start(runner: &Runner, session: &str, run: IntegrationRunSpec, timeout_ms: u64) {
        match runner.answer(IntegrationOp::OwnerStepStart { session_id: session.into(), run, step: OwnerStep::Login, timeout_ms, stdin_pipe: false }).await {
            IntegrationResult::OwnerStepStarted { session_id } => assert_eq!(session_id, session),
            other => panic!("{other:?}"),
        }
    }

    #[cfg(unix)]
    struct Polled {
        state: OwnerStepSessionState,
        seq: u64,
        chunks: Vec<OwnerStepChunk>,
        parsed: OwnerStepParsed,
        exit_code: Option<i32>,
        error: Option<String>,
    }

    #[cfg(unix)]
    async fn poll_once(runner: &Runner, session: &str, after_seq: u64, wait_ms: u64) -> Polled {
        match runner.answer(IntegrationOp::OwnerStepPoll { session_id: session.into(), after_seq, wait_ms }).await {
            IntegrationResult::OwnerStepEvents { session_id, state, seq, chunks, parsed, exit_code, error } => {
                assert_eq!(session_id, session);
                Polled { state, seq, chunks, parsed, exit_code, error }
            }
            other => panic!("{other:?}"),
        }
    }

    /// Polls until `until` holds of what was read so far, or the session
    /// ends: everything read, and how it last stood.
    #[cfg(unix)]
    async fn poll_until(runner: &Runner, session: &str, until: impl Fn(&OwnerStepParsed, &str) -> bool) -> (Polled, String) {
        let mut after = 0;
        let mut text = String::new();
        let started = Instant::now();
        loop {
            let polled = poll_once(runner, session, after, 2_000).await;
            for chunk in &polled.chunks {
                assert!(chunk.seq > after, "only what is new");
                text.push_str(&chunk.text);
            }
            after = polled.seq;
            if until(&polled.parsed, &text) || polled.state.is_terminal() {
                return (polled, text);
            }
            assert!(started.elapsed() < Duration::from_secs(20), "never came: {text:?}");
        }
    }

    #[cfg(unix)]
    fn alive(pid: i32) -> bool {
        // A zombie is no longer running.
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => !stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')),
            // SAFETY: kill with signal 0 only asks whether the process exists.
            Err(_) => cfg!(target_os = "macos") && unsafe { libc::kill(pid, 0) } == 0,
        }
    }

    #[cfg(unix)]
    async fn gone(pid: i32) -> bool {
        for _ in 0..100 {
            if !alive(pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// `#13499` P2-4: a live check (`OwnerStep::Probe`) is refused without
    /// the secret its way in requires, nothing started; a live sign-in or
    /// sign-out, which keep or clear it, run.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_live_check_needs_the_required_secret_and_sign_in_and_out_never_do() {
        let dir = scratch("required");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\ntouch \"$TMPDIR/ran-$2\"\necho \"ran $*\"\n");
        let marked = |word: &str| runner.profile_dir("example", "work").unwrap().join("tmp").join(format!("ran-{word}")).exists();
        let needs = |words: &[&str]| {
            let mut run = spec("ex-tool");
            run.argv = words.iter().map(|w| (*w).to_owned()).collect();
            run.secret_envs = vec!["EX_TOKEN".into()];
            run.required_secret_envs = vec!["EX_TOKEN".into()];
            run
        };
        let session = id("check");
        match runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: needs(&["auth", "status"]), step: OwnerStep::Probe, timeout_ms: 10_000, stdin_pipe: false }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("missing required secret(s) (EX_TOKEN)"), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert!(!marked("status"), "never started");
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepPoll { session_id: session, after_seq: 0, wait_ms: 0 }).await, IntegrationResult::Refused { .. }), "no session kept");
        for (word, step) in [("login", OwnerStep::Login), ("logout", OwnerStep::Logout)] {
            let session = id(word);
            match runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: needs(&["auth", word]), step, timeout_ms: 10_000, stdin_pipe: false }).await {
                IntegrationResult::OwnerStepStarted { session_id } => assert_eq!(session_id, session),
                other => panic!("{step:?}: {other:?}"),
            }
            let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
            assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Done, Some(0)), "{step:?}: {text}");
            assert!(text.contains(&format!("ran auth {word}")) && marked(word), "{step:?}: {text}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    const DEVICE: &str = "#!/bin/sh\nprintf '! First copy your one-time code: \\033[1mWXYZ-1234\\033[0m\\n'\nprintf 'Open https://github.com/login/device in your browser. It expires in 15 minutes.\\n'\nprintf 'token %s\\n' \"$EX_TOKEN\" >&2\nprintf 'Press Enter to open github.com in your browser... '\nsleep 2\necho done\n";

    #[cfg(unix)]
    #[tokio::test]
    async fn a_device_code_comes_back_before_the_step_ends_and_the_session_ends_done() {
        let dir = scratch("device");
        let runner = runner(&dir, "ex-tool", DEVICE);
        let mut run = spec("ex-tool");
        run.secret_envs = vec!["EX_TOKEN".into()];
        let secrets = runner.secrets_file("example", "work").unwrap();
        std::fs::create_dir_all(secrets.parent().unwrap()).unwrap();
        std::fs::write(&secrets, r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
        let session = id("device");
        start(&runner, &session, run, 30_000).await;
        // The code, its page and how long it works, while the step still runs.
        let (live, text) = poll_until(&runner, &session, |parsed, text| parsed.device_code.is_some() && parsed.verification_uri.is_some() && text.contains("Press Enter")).await;
        assert_eq!(live.state, OwnerStepSessionState::Running, "read before it ended");
        assert_eq!(live.parsed.device_code.as_deref(), Some("WXYZ-1234"));
        assert_eq!(live.parsed.verification_uri.as_deref(), Some("https://github.com/login/device"));
        assert_eq!(live.parsed.expires_in_secs, Some(900));
        assert!(text.contains("Press Enter to open github.com in your browser... "), "a prompt that waits goes out: {text:?}");
        assert!(!text.contains('\u{1b}'), "no escape reaches the screen: {text:?}");
        let (ended, rest) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Done, Some(0)));
        let all = format!("{text}{rest}");
        assert!(!all.contains("tok_live_abcdef123456") && all.contains("token [REDACTED]"), "{all}");
        // Read once ended, it is let go.
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepPoll { session_id: session.clone(), after_seq: 0, wait_ms: 0 }).await, IntegrationResult::Refused { .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that prints where it listens and waits, as `gcloud`,
    /// `wrangler` and the rest do.
    #[cfg(unix)]
    async fn waits_at(dir: &Path, name: &str, host: &str, port: u16) -> (Runner, String) {
        let program = format!("ex-{name}");
        let runner = runner(dir, &program, &format!("#!/bin/sh\necho 'Open https://auth.example.com/oauth2/authorize?client_id=cli&redirect_uri=http%3A%2F%2F{host}%3A{port}%2Fcallback&state=st-0123456789'\nsleep 20\n"));
        let session = id(name);
        start(&runner, &session, spec(&program), 30_000).await;
        let (live, _) = poll_until(&runner, &session, |parsed, _| parsed.callback.is_some()).await;
        assert_eq!(live.parsed.callback.map(|at| (at.host, at.port, at.path)), Some((host.to_owned(), port, "/callback".to_owned())));
        (runner, session)
    }

    #[cfg(unix)]
    fn brings(session: &str, host: &str, port: u16, query: &str) -> OauthCaptureDeliver {
        OauthCaptureDeliver { id: session.into(), host: host.into(), port, path: "/callback".into(), query: query.into() }
    }

    /// Hands `order` on: what this machine says came of it.
    #[cfg(unix)]
    fn hands(order: OauthCaptureDeliver) -> tokio::sync::oneshot::Receiver<NodeFrame> {
        let (say, said) = tokio::sync::oneshot::channel();
        crate::oauth_capture::deliver_saying(order, move |frame| drop(say.send(frame)));
        said
    }

    /// What came of it, as the hub is told: the session, and why not.
    #[cfg(unix)]
    async fn came(said: tokio::sync::oneshot::Receiver<NodeFrame>) -> (String, Option<String>) {
        let frame = tokio::time::timeout(Duration::from_secs(20), said).await.expect("it is said in time").expect("it is said");
        let whole = format!("{frame:?} {}", serde_json::to_string(&frame).unwrap());
        assert!(!whole.contains("the-code") && !whole.contains("st-0123456789"), "nothing of the return: {whole}");
        let NodeFrame::OauthCaptureDelivered(said) = frame else { panic!("{frame:?}") };
        assert_eq!(said.ok, said.reason.is_none());
        (said.id, said.reason)
    }

    /// The program's one request, and the answer it gives.
    #[cfg(unix)]
    async fn takes_one(listener: &tokio::net::TcpListener) -> String {
        let (mut line, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await.expect("it is handed its return").unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert_ne!(line.read_buf(&mut head).await.unwrap(), 0, "{head:?}");
        }
        line.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok").await.unwrap();
        String::from_utf8(head).unwrap()
    }

    #[cfg(unix)]
    async fn handed_nothing(listener: &tokio::net::TcpListener) {
        assert!(tokio::time::timeout(Duration::from_millis(300), listener.accept()).await.is_err(), "something reached it");
    }

    /// Its true return is handed to it once, as one plain `GET`; another
    /// `state`, port, path, host or session, a line end in the query, a
    /// second return, and one for a session called off never reach it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_programs_own_return_is_handed_to_it_once_and_nothing_else_is() {
        let dir = scratch("callback");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let elsewhere = other.local_addr().unwrap().port();
        let (runner, session) = waits_at(&dir, "waits", "127.0.0.1", port).await;
        const TRUE: &str = "code=the-code&state=st-0123456789";
        let good = brings(&session, "127.0.0.1", port, TRUE);
        for bad in [
            brings("ostep_none", "127.0.0.1", port, TRUE),
            brings(&session, "127.0.0.1", elsewhere, TRUE),
            brings(&session, "localhost", port, TRUE),
            OauthCaptureDeliver { path: "/admin".into(), ..good.clone() },
            brings(&session, "127.0.0.1", port, "code=the-code&state=st-0123456780"),
            brings(&session, "127.0.0.1", port, "code=the-code&state=st"),
            brings(&session, "127.0.0.1", port, "code=the-code"),
            brings(&session, "127.0.0.1", port, "code=c&state=st-0123456789&state=st-0123456789"),
            brings(&session, "127.0.0.1", port, &format!("{TRUE} HTTP/1.1\r\nX-Sent: 1\r\n\r\n")),
            brings(&session, "127.0.0.1", port, &format!("{TRUE}\n")),
            brings(&session, "127.0.0.1", port, &format!("{TRUE}#x")),
            brings(&session, "127.0.0.1", port, &format!("{TRUE}&pad={}", "x".repeat(pill_proto::wire::OAUTH_CAPTURE_QUERY_MOST))),
        ] {
            let id = bad.id.clone();
            assert_eq!(came(hands(bad)).await, (id, Some("not_waiting".into())));
        }
        handed_nothing(&listener).await;
        handed_nothing(&other).await;

        // None of them used it up. Two at once: one is let through.
        let said = [hands(good.clone()), hands(good.clone())];
        assert_eq!(takes_one(&listener).await, format!("GET /callback?{TRUE} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"));
        handed_nothing(&listener).await;
        let [one, other] = said;
        let mut said = [came(one).await.1, came(other).await.1];
        said.sort();
        assert_eq!(said, [None, Some("not_waiting".into())], "the one let through was taken");
        assert_eq!(came(hands(good.clone())).await.1.as_deref(), Some("not_waiting"));
        handed_nothing(&listener).await;
        assert_eq!(callback_for(&good), Err("that sign-in had its return already"));
        runner.answer(IntegrationOp::OwnerStepCancel { session_id: session.clone() }).await;
        assert_eq!(callback_for(&good), Err("no such sign-in runs here"));

        // Called off before it had one, and ended but not read yet.
        let (runner, session) = waits_at(&dir, "stopped", "127.0.0.1", port).await;
        let live = sessions().get(&session).unwrap();
        live.cancel.send_replace(true);
        assert_eq!(callback_for(&brings(&session, "127.0.0.1", port, TRUE)), Err("that sign-in was called off"));
        live.ended_by(tokio::time::Instant::now() + Duration::from_secs(10)).await;
        live.cancel.send_replace(false);
        assert_eq!(callback_for(&brings(&session, "127.0.0.1", port, TRUE)), Err("that sign-in has ended"));
        drop(runner);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that stopped listening, one that answers with an error and
    /// waits on, one that hangs up, and one that ends with no answer as it
    /// has the code: the hub is told which of them had its return.
    #[cfg(unix)]
    #[tokio::test]
    async fn what_came_of_a_return_is_said_to_the_hub() {
        const TRUE: &str = "code=the-code&state=st-0123456789";
        let dir = scratch("came");
        for (name, answer, wanted) in [
            ("gone", None, Some("not_listening")),
            ("errs", Some("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n"), Some("refused")),
            ("fails", Some("HTTP/1.0 500 the-code\r\n\r\nthe-code"), Some("refused")),
            ("moves", Some("HTTP/1.1 302 Found\r\nlocation: https://example.com/\r\n\r\n"), None),
            ("ends", Some(""), None),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let (runner, session) = waits_at(&dir, name, "127.0.0.1", port).await;
            let program = answer.map(|answer| {
                tokio::spawn(async move {
                    let (mut line, _) = listener.accept().await.unwrap();
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        assert_ne!(line.read_buf(&mut head).await.unwrap(), 0);
                    }
                    line.write_all(answer.as_bytes()).await.unwrap();
                })
            });
            assert_eq!(came(hands(brings(&session, "127.0.0.1", port, TRUE))).await, (session.clone(), wanted.map(Into::into)), "{name}");
            if let Some(program) = program {
                program.await.unwrap();
            }
            runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await;
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that logs the request it was sent, as many do: its poll
    /// never says the code back, as it was sent or decoded.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_that_logs_its_return_never_says_its_code_back() {
        const CODE: &str = "4%2F0AbCdEfGh-ijkl_MNOP";
        const DECODED: &str = "4/0AbCdEfGh-ijkl_MNOP";
        let dir = scratch("logged");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let log = dir.join("requests.log");
        let runner = runner(
            &dir,
            "ex-logs",
            &format!(
                "#!/bin/sh\necho 'Open https://auth.example.com/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A{port}%2Fcallback&state=st-0123456789'\nwhile [ ! -e '{0}' ]; do sleep 0.1; done\ncat '{0}'\ncat '{0}' >&2\n",
                log.display()
            ),
        );
        let session = id("logs");
        start(&runner, &session, spec("ex-logs"), 30_000).await;
        poll_until(&runner, &session, |parsed, _| parsed.callback.is_some()).await;
        let _said = hands(brings(&session, "127.0.0.1", port, &format!("code={CODE}&state=st-0123456789")));
        let head = takes_one(&listener).await;
        let line = head.lines().next().unwrap();
        assert!(line.contains(CODE), "it is handed the code as it came: {line}");
        // Whole or not at all: never a part of it read before it is there.
        let part = dir.join("part");
        std::fs::write(&part, format!("{line}\ncode was {DECODED}\n")).unwrap();
        std::fs::rename(&part, &log).unwrap();
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!(ended.state, OwnerStepSessionState::Done, "{text}");
        assert_eq!((text.matches("GET /callback?code=[REDACTED]&state=").count(), text.matches("code was [REDACTED]").count()), (2, 2), "both its outputs: {text}");
        assert!(!text.contains(CODE) && !text.contains(DECODED) && !text.contains("0AbCdEfGh"), "{text}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One that names `127.0.0.1` is never looked for on `[::1]`: whatever
    /// listens there is another program's.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_return_to_127_0_0_1_never_reaches_a_program_on_the_other_loopback() {
        let Ok(listener) = tokio::net::TcpListener::bind("[::1]:0").await else { return };
        let port = listener.local_addr().unwrap().port();
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return;
        }
        let dir = scratch("callback4");
        let (runner, session) = waits_at(&dir, "four", "127.0.0.1", port).await;
        assert_eq!(came(hands(brings(&session, "127.0.0.1", port, "code=the-code&state=st-0123456789"))).await.1.as_deref(), Some("not_listening"));
        handed_nothing(&listener).await;
        runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that listens on `[::1]` alone, as some do for `localhost`,
    /// is handed its return there.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_that_listens_on_the_other_loopback_is_handed_its_return_there() {
        let Ok(listener) = tokio::net::TcpListener::bind("[::1]:0").await else { return };
        let port = listener.local_addr().unwrap().port();
        if tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            return;
        }
        let dir = scratch("callback6");
        let (runner, session) = waits_at(&dir, "six", "localhost", port).await;
        let said = hands(brings(&session, "localhost", port, "error=access_denied&state=st-0123456789"));
        let head = takes_one(&listener).await;
        assert!(head.starts_with("GET /callback?error=access_denied&state=st-0123456789 HTTP/1.1\r\n") && head.contains(&format!("\r\nHost: localhost:{port}\r\n")), "{head}");
        assert_eq!(came(said).await.1, None);
        runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_secret_split_across_two_writes_never_goes_out_in_part() {
        let dir = scratch("split");
        // Half the token, a pause longer than a flush, then the rest.
        let script = "#!/bin/sh\nprintf 'key=tok_live_'\nsleep 0.4\nprintf 'abcdef123456\\n'\nsleep 0.3\n";
        let runner = runner(&dir, "ex-tool", script);
        let mut run = spec("ex-tool");
        run.secret_envs = vec!["EX_TOKEN".into()];
        let secrets = runner.secrets_file("example", "work").unwrap();
        std::fs::create_dir_all(secrets.parent().unwrap()).unwrap();
        std::fs::write(&secrets, r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
        let session = id("split");
        start(&runner, &session, run, 30_000).await;
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!(ended.state, OwnerStepSessionState::Done);
        assert_eq!(text, "key=[REDACTED]\n");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    const QR: &str = r#"#!/bin/sh
frame() {
  i=0
  while [ $i -lt 10 ]; do
    printf '%s\n' "$1"
    i=$((i+1))
  done
}
frame '█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█'
echo 'Scan the code with WhatsApp'
sleep 0.6
printf '\033[2J\033[H'
frame '█▄▄▄▄▄█ ▀▀ █▄▄▄▄▄█'
sleep "${WAIT:-30}"
"#;

    #[cfg(unix)]
    #[tokio::test]
    async fn a_qr_refreshes_in_place_and_a_cancel_ends_the_whole_group() {
        let dir = scratch("qr");
        // A child left running in the same group, its id written down.
        let script = QR.replace("sleep \"${WAIT:-30}\"", "sleep 300 &\necho $! > \"$TMPDIR/child.pid\"\nsleep 300");
        let runner = runner(&dir, "ex-tool", &script);
        let session = id("qr");
        start(&runner, &session, spec("ex-tool"), 60_000).await;
        let (first, _) = poll_until(&runner, &session, |parsed, _| parsed.qr_seq >= 1).await;
        assert_eq!(first.parsed.qr_seq, 1);
        assert!(first.parsed.qr_data.as_deref().unwrap().starts_with("█▀▀▀▀▀█"));
        // The QR drawn again over the first, with nothing after it: shown once
        // the output pauses, under a new number.
        let (second, _) = poll_until(&runner, &session, |parsed, _| parsed.qr_seq >= 2).await;
        assert_eq!(second.state, OwnerStepSessionState::Running);
        assert_eq!(second.parsed.qr_seq, 2);
        assert!(second.parsed.qr_data.as_deref().unwrap().starts_with("█▄▄▄▄▄█"));
        assert_eq!(second.parsed.qr_data.as_deref().unwrap().lines().count(), 10);
        let tmp = runner.profile_dir("example", "work").unwrap().join("tmp");
        let mut pid = None;
        for _ in 0..100 {
            if let Some(read) = std::fs::read_to_string(tmp.join("child.pid")).ok().and_then(|text| text.trim().parse::<i32>().ok()) {
                pid = Some(read);
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let pid = pid.expect("the child wrote its id");
        assert!(alive(pid));
        match runner.answer(IntegrationOp::OwnerStepCancel { session_id: session.clone() }).await {
            IntegrationResult::OwnerStepCancelled { cancelled, .. } => assert!(cancelled),
            other => panic!("{other:?}"),
        }
        assert!(gone(pid).await, "the child it left running was ended with it");
        // Again: nothing to call off.
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: session.clone() }).await, IntegrationResult::OwnerStepCancelled { cancelled: false, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A program that signs in once `go` is there, its leader and a child it
    /// started each writing a login, whatever `SIGTERM` says. Its folders are
    /// made again first, as a CLI makes its own.
    #[cfg(unix)]
    fn logs_in_once(go: &Path) -> String {
        format!(
            "#!/bin/sh\ntrap '' TERM\necho $$ > \"$TMPDIR/pid\"\necho 'First copy your one-time code: WXYZ-1234'\nlogin() {{\n  while [ ! -e '{}' ]; do sleep 0.05; done\n  mkdir -p \"$XDG_CONFIG_HOME\"\n  echo token > \"$XDG_CONFIG_HOME/$1\"\n}}\nlogin child &\nlogin leader\nwait\n",
            go.display()
        )
    }

    /// The logins [`logs_in_once`] wrote in a profile.
    #[cfg(unix)]
    fn logins(runner: &Runner, profile: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(runner.profile_dir("example", profile).unwrap().join("config")).map(|all| all.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        names.sort();
        names
    }

    /// A profile removed while a program signs it in: the program's whole
    /// group is ended before the folder goes, so what it would have written
    /// next (its folders made again first, as a CLI makes its own) never
    /// lands. Another profile's sign-in runs on, and one added again under
    /// the same name signs in as any does.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_profiles_sign_in_is_ended_and_never_makes_it_again() {
        let dir = scratch("wiped");
        // Writes its login once the owner has "entered the code" (`go`, kept
        // outside the profile), from a child too.
        let go = dir.join("go");
        let runner = runner(&dir, "ex-tool", &logs_in_once(&go));
        let coded = |parsed: &OwnerStepParsed, _: &str| parsed.device_code.is_some();
        let (removed, other) = (id("removed"), id("other"));
        start(&runner, &removed, spec("ex-tool"), 60_000).await;
        start(&runner, &other, IntegrationRunSpec { profile: "home".into(), ..spec("ex-tool") }, 60_000).await;
        poll_until(&runner, &removed, coded).await;
        poll_until(&runner, &other, coded).await;

        let folder = runner.profile_dir("example", "work").unwrap();
        assert!(folder.is_dir());
        let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
        std::fs::write(&go, "").unwrap();
        // The other profile's own login lands: the removed one's had as long.
        let (done, _) = poll_until(&runner, &other, |_, _| false).await;
        assert_eq!(done.state, OwnerStepSessionState::Done);
        let kept = |profile: &str| logins(&runner, profile);
        assert_eq!(kept("home"), ["child", "leader"]);
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!folder.exists(), "the removed profile's folder came back: {:?}", kept("work"));
        let ended = poll_once(&runner, &removed, 0, 0).await;
        assert_eq!((ended.state, ended.error.as_deref()), (OwnerStepSessionState::Cancelled, Some(PROFILE_REMOVED)));

        let again = id("again");
        start(&runner, &again, spec("ex-tool"), 60_000).await;
        let (done, _) = poll_until(&runner, &again, |_, _| false).await;
        assert_eq!(done.state, OwnerStepSessionState::Done);
        assert_eq!(kept("work"), ["child", "leader"]);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// As above for a one-shot step (`integration.owner_step`: GitLab's
    /// browser sign-in, its sheet closed while it waits): no session names
    /// it, and its program is ended all the same before the folder goes.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_removed_profiles_one_shot_sign_in_is_ended_and_never_makes_it_again() {
        let dir = scratch("one-shot");
        let go = dir.join("go");
        let runner = runner(&dir, "ex-tool", &logs_in_once(&go));
        let once = |profile: &str| {
            let (runner, run) = (runner.clone(), IntegrationRunSpec { profile: profile.into(), ..spec("ex-tool") });
            tokio::spawn(async move { runner.answer(IntegrationOp::OwnerStep { run, step: OwnerStep::Login, timeout_ms: 60_000, code: None }).await })
        };
        let (removed, other) = (once("work"), once("home"));
        let mut pids = Vec::new();
        for profile in ["work", "home"] {
            let file = runner.profile_dir("example", profile).unwrap().join("tmp/pid");
            let deadline = Instant::now() + Duration::from_secs(20);
            pids.push(loop {
                assert!(Instant::now() < deadline, "{profile}: never started");
                match std::fs::read_to_string(&file).ok().and_then(|pid| pid.trim().parse::<i32>().ok()) {
                    Some(pid) => break pid,
                    None => tokio::time::sleep(Duration::from_millis(10)).await,
                }
            });
        }

        let folder = runner.profile_dir("example", "work").unwrap();
        let asked = Instant::now();
        let wiped = runner.answer(IntegrationOp::ProfileWipe { integration_id: "example".into(), profile: "work".into() }).await;
        assert!(matches!(wiped, IntegrationResult::ProfileWiped { removed_profile_dir: true, .. }), "{wiped:?}");
        assert!(asked.elapsed() < CANCEL_WAIT, "ended, not waited out");
        assert!(!alive(pids[0]), "ended before the folder went");
        assert!(alive(pids[1]), "another profile's runs on");
        assert_eq!(refusal(removed.await.unwrap()), PROFILE_REMOVED);
        std::fs::write(&go, "").unwrap();
        assert!(matches!(other.await.unwrap(), IntegrationResult::Ran(out) if out.exit_code == Some(0)));
        assert_eq!(logins(&runner, "home"), ["child", "leader"]);
        // As long again as a login takes to be seen and written.
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(!folder.exists(), "the removed profile's folder came back: {:?}", logins(&runner, "work"));

        // Added again under the same name: signs in as any does.
        assert!(matches!(once("work").await.unwrap(), IntegrationResult::Ran(out) if out.exit_code == Some(0)));
        assert_eq!(logins(&runner, "work"), ["child", "leader"]);
        assert!(!STEPS.lock().unwrap().iter().any(|step| step.data == runner.data), "none is kept once it is over");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Any one-shot step (a check, a sign-in's second step) asked for before
    /// its profile's removal, its turn after it: refused, no folder made.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_one_shot_step_that_waits_on_its_profiles_removal_never_starts() {
        for (step, code) in [(OwnerStep::Login, None), (OwnerStep::Probe, None), (OwnerStep::LoginComplete, Some(SecretString::new(PASTED)))] {
            let dir = scratch("one-shot-overtaken");
            let runner = runner(&dir, "ex-tool", "#!/bin/sh\nexit 0\n");
            let lock = runner.profile_lock("example", "work");
            let turn = lock.clone().lock_owned().await;
            let held = Arc::strong_count(&lock);
            let starting = tokio::spawn({
                let runner = runner.clone();
                let run = IntegrationRunSpec { argv: vec!["login".into(), "{code}".into()], ..spec("ex-tool") };
                async move { runner.answer(IntegrationOp::OwnerStep { run, step, timeout_ms: 10_000, code }).await }
            });
            in_line(&lock, held).await;
            super::super::local_import::note_wipe(&runner, "example", "work");
            drop(turn);
            assert_eq!(refusal(starting.await.unwrap()), PROFILE_REMOVED, "{step:?}");
            assert!(!runner.profile_dir("example", "work").unwrap().exists(), "{step:?}");
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// A session not ended in time when it is called off stays known: its
    /// profile's removal still waits for it, and it goes once it has ended.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_session_that_outlasts_its_cancel_is_still_waited_for() {
        let data = std::env::temp_dir().join(id("outlasts"));
        let runner = Runner { data: data.clone(), path: std::ffi::OsString::new(), clipboard: Clipboard::Unavailable, mcp: None };
        let session_id = id("outlasts");
        let session = Arc::new(Session::new(data.clone(), "example", "work", true, false));
        sessions().lock().insert(session_id.clone(), session.clone());
        assert!(matches!(cancel(&session_id).await, IntegrationResult::OwnerStepCancelled { cancelled: false, .. }));
        assert_eq!(sessions().live_of(&data, "example", "work").len(), 1, "still running: still known");
        let removing = tokio::time::Instant::now();
        let ends_at = removing + Duration::from_secs(1);
        tokio::join!(end_removed(&runner, "example", "work"), async {
            tokio::time::sleep_until(ends_at).await;
            session.end(OwnerStepSessionState::Cancelled, None, session.called_off());
        });
        let waited = removing.elapsed();
        assert!((Duration::from_secs(1)..Duration::from_secs(2)).contains(&waited), "{waited:?}: waited for, no longer than it took");
        assert!(matches!(cancel(&session_id).await, IntegrationResult::OwnerStepCancelled { cancelled: false, .. }));
        assert!(sessions().get(&session_id).is_none(), "ended: let go");
    }

    /// A removal waits for a one-shot step it called off until the step is
    /// over, no longer than [`CANCEL_WAIT`], and for no other profile's.
    #[cfg(unix)]
    #[tokio::test(start_paused = true)]
    async fn a_removal_waits_for_its_own_one_shot_step_and_no_longer_than_it_may() {
        let runner = Runner { data: std::env::temp_dir().join(id("waits")), path: std::ffi::OsString::new(), clipboard: Clipboard::Unavailable, mcp: None };
        let other = OneShot::new(&runner, &IntegrationRunSpec { profile: "home".into(), ..spec("ex-tool") });
        for (takes, waits) in [(1, 1), (60, CANCEL_WAIT.as_secs())] {
            let step = OneShot::new(&runner, &spec("ex-tool"));
            let removing = tokio::time::Instant::now();
            let over = tokio::spawn(async move {
                assert!(step.told().wait_for(|off| *off).await.is_ok());
                tokio::time::sleep(Duration::from_secs(takes)).await;
                drop(step);
            });
            end_removed(&runner, "example", "work").await;
            let waited = removing.elapsed();
            assert!((Duration::from_secs(waits)..Duration::from_secs(waits + 1)).contains(&waited), "{takes} s: {waited:?}");
            over.await.unwrap();
        }
        assert!(!other.called_off(), "another profile's step runs on");
    }

    /// A sign-in asked for before its profile's removal, its turn after it:
    /// refused, no session left and no folder made.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_sign_in_that_waits_on_its_profiles_removal_never_starts() {
        let dir = scratch("overtaken");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nsleep 30\n");
        let lock = runner.profile_lock("example", "work");
        let turn = lock.clone().lock_owned().await;
        let held = Arc::strong_count(&lock);
        let session = id("overtaken");
        let starting = tokio::spawn({
            let (runner, session) = (runner.clone(), session.clone());
            async move { runner.answer(IntegrationOp::OwnerStepStart { session_id: session, run: spec("ex-tool"), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await }
        });
        // It waits for the lock; the removal under way counts.
        in_line(&lock, held).await;
        super::super::local_import::note_wipe(&runner, "example", "work");
        drop(turn);
        match starting.await.unwrap() {
            IntegrationResult::Refused { reason } => assert_eq!(reason, PROFILE_REMOVED),
            other => panic!("{other:?}"),
        }
        assert!(sessions().get(&session).is_none());
        assert!(!runner.profile_dir("example", "work").unwrap().exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_past_its_time_is_expired_and_its_group_ended() {
        let dir = scratch("expire");
        let script = "#!/bin/sh\necho 'Enter the code FDDKGCQAX to authenticate.'\nsleep 300 &\necho $! > \"$TMPDIR/child.pid\"\nsleep 300\n";
        let runner = runner(&dir, "ex-tool", script);
        let session = id("expire");
        start(&runner, &session, spec("ex-tool"), 1_000).await;
        let (ended, _) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!(ended.state, OwnerStepSessionState::Expired);
        assert_eq!(ended.parsed.device_code.as_deref(), Some("FDDKGCQAX"), "what was found stays");
        assert!(ended.error.unwrap().contains("timed out"));
        let pid: i32 = std::fs::read_to_string(runner.profile_dir("example", "work").unwrap().join("tmp/child.pid")).unwrap().trim().parse().unwrap();
        assert!(gone(pid).await);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failing_step_says_so_and_sessions_are_bounded() {
        let dir = scratch("bounded");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho nope >&2\nexit 3\n");
        let session = id("fail");
        start(&runner, &session, spec("ex-tool"), 30_000).await;
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Failed, Some(3)));
        assert_eq!(text, "nope\n");
        // A bad id, a program not there, and one too many.
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepStart { session_id: "../x".into(), run: spec("ex-tool"), step: OwnerStep::Login, timeout_ms: 1_000, stdin_pipe: false }).await, IntegrationResult::Refused { .. }));
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepStart { session_id: id("missing"), run: spec("not-there"), step: OwnerStep::Login, timeout_ms: 1_000, stdin_pipe: false }).await, IntegrationResult::Refused { .. }));
        let sleeper = "ex-sleep";
        let file = runner.bin().join(sleeper);
        crate::test_files::write_executable(&file, "#!/bin/sh\nsleep 30\n");
        let mut ids = Vec::new();
        let mut refused_one = false;
        for n in 0..=OWNER_STEP_CONCURRENT_MOST {
            let session = id(&format!("many{n}"));
            match runner.answer(IntegrationOp::OwnerStepStart { session_id: session.clone(), run: spec(sleeper), step: OwnerStep::Login, timeout_ms: 30_000, stdin_pipe: false }).await {
                IntegrationResult::OwnerStepStarted { .. } => ids.push(session),
                IntegrationResult::Refused { reason } => {
                    assert!(reason.contains("sign-ins run on this machine already"), "{reason}");
                    refused_one = true;
                }
                other => panic!("{other:?}"),
            }
        }
        assert!(refused_one, "never more than {OWNER_STEP_CONCURRENT_MOST} at once");
        for session in ids {
            assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The code each test pastes: with a `-` and a `/`, as Google's are, so
    /// its escaped forms differ from it.
    #[cfg(unix)]
    const PASTED: &str = "4/0AbCd-EfGh_1234567890";

    #[cfg(unix)]
    async fn start_for_code(runner: &Runner, session: &str, run: IntegrationRunSpec) -> IntegrationResult {
        runner.answer(IntegrationOp::OwnerStepStart { session_id: session.into(), run, step: OwnerStep::Login, timeout_ms: 30_000, stdin_pipe: true }).await
    }

    #[cfg(unix)]
    async fn paste(runner: &Runner, session: &str, code: &str) -> IntegrationResult {
        runner.answer(IntegrationOp::OwnerStepCode { session_id: session.into(), code: SecretString::new(code) }).await
    }

    #[cfg(unix)]
    fn refusal(answer: IntegrationResult) -> String {
        match answer {
            IntegrationResult::Refused { reason } => reason,
            other => panic!("not refused: {other:?}"),
        }
    }

    /// `itm_01MAFTE56ABRZE8T5AX5J95TVV`: a sign-in that waits for the code
    /// its page shows (`gcloud auth login --no-launch-browser`) is given it
    /// once, as one line and then the end of its input; whatever it prints
    /// of it, on either stream and in any form, comes back scrubbed.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_waiting_sign_in_is_given_its_code_once_and_never_says_it_back() {
        let dir = scratch("stdin");
        let script = "#!/bin/sh\necho 'Go to the following link:' >&2\necho '    https://accounts.google.com/o/oauth2/auth?response_type=code' >&2\nprintf 'Once finished, enter the verification code: '\nIFS= read -r code || exit 7\nif IFS= read -r more; then exit 8; fi\n[ \"$code\" = '4/0AbCd-EfGh_1234567890' ] || exit 9\nprintf '%s' \"$code\" > \"$TMPDIR/got\"\necho \"got $code\"\necho 'escaped 4%2F0AbCd-EfGh_1234567890' >&2\nprintf 'half 4/0AbCd-'\nsleep 0.2\nprintf 'EfGh_1234567890 whole\\n'\necho 'You are now logged in'\n";
        let runner = runner(&dir, "ex-tool", script);
        let session = id("stdin");
        assert!(matches!(start_for_code(&runner, &session, spec("ex-tool")).await, IntegrationResult::OwnerStepStarted { .. }));
        let (shown, _) = poll_until(&runner, &session, |parsed, _| parsed.verification_uri.is_some()).await;
        assert_eq!((shown.state, shown.parsed.verification_uri.as_deref()), (OwnerStepSessionState::Running, Some("https://accounts.google.com/o/oauth2/auth?response_type=code")));
        // A code that is none is refused with nothing written: the right one
        // still goes.
        for bad in ["", "two words", "line\nbreak"] {
            let why = refusal(paste(&runner, &session, bad).await);
            assert!(bad.is_empty() || !why.contains(bad), "{why}");
        }
        assert!(matches!(paste(&runner, &session, PASTED).await, IntegrationResult::OwnerStepInputAccepted { session_id } if session_id == session));
        let again = refusal(paste(&runner, &session, PASTED).await);
        assert!(again.contains("its code already") || again.contains("has ended"), "once: {again}");
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code, ended.error), (OwnerStepSessionState::Done, Some(0), None), "{text:?}");
        assert_eq!(std::fs::read_to_string(runner.profile_dir("example", "work").unwrap().join("tmp/got")).unwrap(), PASTED, "the program read it whole");
        assert!(text.contains(&format!("got {REDACTED}\n")) && text.contains(&format!("escaped {REDACTED}\n")) && text.contains(&format!("half {REDACTED} whole\n")), "{text:?}");
        assert!(!text.contains("AbCd") && !text.contains("1234567890"), "no part of it: {text:?}");
        assert!(text.contains("You are now logged in"));
        // Ended, and let go once read.
        assert!(refusal(paste(&runner, &session, PASTED).await).contains("not running"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A code goes only to a session started to take one, while it runs: not
    /// to any other sign-in (its input is empty), one that ended before it,
    /// a sign-out, or one at a terminal.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_code_goes_only_to_a_running_sign_in_that_waits_for_one() {
        let dir = scratch("stdin-not");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nif IFS= read -r code; then echo read; else echo empty; fi\nsleep 30\n");
        let plain = id("plain");
        start(&runner, &plain, spec("ex-tool"), 30_000).await;
        let (_, text) = poll_until(&runner, &plain, |_, text| text.contains('\n')).await;
        assert_eq!(text, "empty\n", "its input is empty, as before");
        assert!(refusal(paste(&runner, &plain, PASTED).await).contains("takes no code"));
        runner.answer(IntegrationOp::OwnerStepCancel { session_id: plain }).await;
        assert!(refusal(paste(&runner, &id("unknown"), PASTED).await).contains("not running"));

        // Called off while it waits: its group is ended, its input with it.
        let waits = id("waits");
        assert!(matches!(start_for_code(&runner, &waits, spec("ex-tool")).await, IntegrationResult::OwnerStepStarted { .. }));
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: waits.clone() }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
        assert!(refusal(paste(&runner, &waits, PASTED).await).contains("not running"));

        // Ended by itself before the code came: said so, never as taken.
        std::fs::write(runner.bin().join("ex-tool"), "#!/bin/sh\nexit 4\n").unwrap();
        let gone = id("gone");
        assert!(matches!(start_for_code(&runner, &gone, spec("ex-tool")).await, IntegrationResult::OwnerStepStarted { .. }));
        for _ in 0..200 {
            if sessions().get(&gone).is_none_or(|kept| kept.state().is_terminal()) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(refusal(paste(&runner, &gone, PASTED).await).contains("ended"));

        let at_terminal = IntegrationRunSpec { terminal: true, ..spec("ex-tool") };
        assert!(refusal(start_for_code(&runner, &id("terminal"), at_terminal).await).contains("takes a code"));
        for step in [OwnerStep::Logout, OwnerStep::Probe] {
            assert!(refusal(runner.answer(IntegrationOp::OwnerStepStart { session_id: id("step"), run: spec("ex-tool"), step, timeout_ms: 1_000, stdin_pipe: true }).await).contains("takes a code"), "{step:?}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The owner is on the sign-in's page, Pill's own asleep: a session that
    /// handed out that page is kept as long as one that handed out a code.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_session_whose_page_was_handed_out_waits_for_its_owner() {
        IDLE.with(|idle| idle.set(Some(Duration::from_millis(1_500))));
        let dir = scratch("stdin-idle");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\necho 'Open https://accounts.google.com/o/oauth2/auth?response_type=code'\nIFS= read -r code\necho done\n");
        let session = id("idle-page");
        assert!(matches!(start_for_code(&runner, &session, spec("ex-tool")).await, IntegrationResult::OwnerStepStarted { .. }));
        poll_until(&runner, &session, |parsed, _| parsed.verification_uri.is_some()).await;
        tokio::time::sleep(Duration::from_millis(3_500)).await;
        assert!(matches!(paste(&runner, &session, PASTED).await, IntegrationResult::OwnerStepInputAccepted { .. }), "still waiting for it");
        let (ended, _) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!(ended.state, OwnerStepSessionState::Done);
        IDLE.with(|idle| idle.set(None));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A sign-in's second step (`firebase login <code>`): the code goes in
    /// its one placeholder as the program starts, and comes back from
    /// neither stream; anything but one plain code in one placeholder is
    /// refused before anything runs, and no refusal says it back.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_second_step_is_given_its_code_in_one_argument_and_never_says_it_back() {
        let dir = scratch("complete");
        let script = "#!/bin/sh\nprintf '%s\\n' \"$#\" \"$@\" > \"$TMPDIR/args\"\necho \"Logged in with $2\"\necho \"at $2\" >&2\n[ \"$1\" = login ] || exit 3\n";
        let runner = runner(&dir, "ex-tool", script);
        let args = runner.profile_dir("example", "work").unwrap().join("tmp/args");
        let complete = |argv: &[&str], code: Option<&str>| {
            let mut run = spec("ex-tool");
            run.argv = argv.iter().map(|w| (*w).to_owned()).collect();
            IntegrationOp::OwnerStep { run, step: OwnerStep::LoginComplete, timeout_ms: 10_000, code: code.map(|code| SecretString::new(code.to_owned())) }
        };
        for (argv, code) in [
            (&["login", "{code}"][..], None),
            (&["login", "{code}"], Some("")),
            (&["login", "{code}"], Some("two words")),
            (&["login", "{code}"], Some("--reauth-all")),
            (&["login"], Some(PASTED)),
            (&["login", "{code}", "{code}"], Some(PASTED)),
            (&["login", "--code={code}"], Some(PASTED)),
        ] {
            let why = refusal(runner.answer(complete(argv, code)).await);
            assert!(!why.contains(PASTED) && !why.contains("reauth-all") && !why.contains("two words"), "{why}");
        }
        assert!(!args.exists(), "nothing ran");
        // Only the second step takes a code, and never as a live session.
        let IntegrationOp::OwnerStep { run, .. } = complete(&["login", "{code}"], None) else { unreachable!() };
        assert!(refusal(runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Login, timeout_ms: 1_000, code: Some(SecretString::new(PASTED)) }).await).contains("second step"));
        assert!(refusal(runner.answer(IntegrationOp::OwnerStepStart { session_id: id("complete"), run, step: OwnerStep::LoginComplete, timeout_ms: 1_000, stdin_pipe: false }).await).contains("second step"));
        assert!(!args.exists(), "nothing ran");

        match runner.answer(complete(&["login", "{code}"], Some(PASTED))).await {
            IntegrationResult::Ran(out) => {
                assert_eq!(out.exit_code, Some(0));
                assert_eq!((out.stdout.as_str(), out.stderr.as_str()), (format!("Logged in with {REDACTED}\n").as_str(), format!("at {REDACTED}\n").as_str()));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&args).unwrap(), format!("2\nlogin\n{PASTED}\n"), "one argument, whole");
        // After a `--`, a leading `-` is no flag.
        assert!(matches!(runner.answer(complete(&["login", "--", "{code}"], Some("-abcdef"))).await, IntegrationResult::Ran(out) if out.exit_code == Some(0)));
        // A program that fails says so with its code still scrubbed.
        match runner.answer(complete(&["other", "{code}"], Some(PASTED))).await {
            IntegrationResult::Ran(out) => assert!(out.exit_code == Some(3) && !out.stdout.contains(PASTED) && !out.stderr.contains(PASTED), "{out:?}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Opens its "window" only at a terminal, as uber-cli's `uber login`
    /// does (`interactive` is `stdin.isTTY` and human output, which is
    /// `stdout.isTTY`); else says to pass `--phone` and exits 1.
    #[cfg(unix)]
    const AT_A_TERMINAL: &str = "#!/bin/sh\nif [ -t 0 ] && [ -t 1 ]; then\n  printf 'A window is opening.\\nkey %s\\n' \"$EX_TOKEN\"\n  [ -t 2 ] || echo 'progress on a pipe' >&2\n  exit 0\nfi\necho 'Pass --phone to sign in without a terminal.' >&2\nexit 1\n";

    #[cfg(unix)]
    fn with_token(runner: &Runner) {
        let secrets = runner.secrets_file("example", "work").unwrap();
        std::fs::create_dir_all(secrets.parent().unwrap()).unwrap();
        std::fs::write(&secrets, r#"{"EX_TOKEN":"tok_live_abcdef123456"}"#).unwrap();
        std::fs::set_permissions(&secrets, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    /// `heroku login` 11.15.0's own shape: at a terminal it says on its
    /// standard error, after a word of its terms, that it waits for a key,
    /// reads one, and only then prints its page. The prompt comes in two
    /// writes, coloured in the middle; a second key would be said.
    #[cfg(unix)]
    const WAITS_FOR_A_KEY: &str = "#!/bin/sh\n[ -t 0 ] || { echo 'Cannot prompt for login in a non-interactive terminal.' >&2; exit 1; }\nprintf ' \\342\\200\\272   Warning: Our terms of service have changed: \\n \\342\\200\\272   https://dashboard.heroku.com/terms-of-service\\n' >&2\nprintf 'heroku: Press a' >&2\nsleep 0.2\nprintf 'ny \\033[33mkey\\033[39m to open up the browser to login or q to exit\\n' >&2\nread -r line\nprintf 'Opening browser to https://cli-auth.heroku.com/auth/cli/browser/628b4b24-aa81-4ba2-a132-bb8f2fb90dff?requestor=SFMyNTY.g2gD\\n\\n' >&2\nprintf 'Press any key again\\n' >&2\nstty -icanon min 0 time 10\n[ \"$(dd bs=1 count=1 2>/dev/null | wc -c)\" -eq 0 ] || echo 'typed twice'\necho 'heroku: Waiting for login...'\nsleep 1\n";

    /// `itm_01MAH8HM8XH85AXPADP0ZCZAZW`: a sign-in that waits for a key at
    /// its terminal is typed one line end, once, after the words its
    /// manifest names, however they were cut or coloured and whichever
    /// output said them; then its own page is found, never its terms'.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_that_waits_for_a_key_is_given_one_once() {
        let dir = scratch("enter");
        let runner = runner(&dir, "ex-tool", WAITS_FOR_A_KEY);
        let run = IntegrationRunSpec { terminal: true, terminal_enter_on: Some("Press any key".into()), ..spec("ex-tool") };
        let session = id("enter");
        start(&runner, &session, run.clone(), 30_000).await;
        let (live, _) = poll_until(&runner, &session, |parsed, _| parsed.verification_uri.is_some()).await;
        assert_eq!(live.state, OwnerStepSessionState::Running);
        assert_eq!(live.parsed.verification_uri.as_deref(), Some("https://cli-auth.heroku.com/auth/cli/browser/628b4b24-aa81-4ba2-a132-bb8f2fb90dff?requestor=SFMyNTY.g2gD"));
        let (ended, rest) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Done, Some(0)), "{rest}");
        assert!(!rest.contains("typed twice"), "{rest}");
        // Without the words it waits, and is ended with its time.
        let session = id("noenter");
        start(&runner, &session, IntegrationRunSpec { terminal_enter_on: None, ..run.clone() }, 1_500).await;
        let (ended, _) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.parsed.verification_uri), (OwnerStepSessionState::Expired, None), "its terms are no page to sign in on");
        // Refused where nothing could type it, and for words that are none.
        for (bad, says) in [
            (IntegrationRunSpec { terminal: false, ..run.clone() }, "only at a terminal"),
            (IntegrationRunSpec { terminal_enter_on: Some("a\nb".into()), ..run.clone() }, "printable ASCII"),
        ] {
            match runner.answer(IntegrationOp::OwnerStepStart { session_id: id("bad"), run: bad, step: OwnerStep::Login, timeout_ms: 5_000, stdin_pipe: false }).await {
                IntegrationResult::Refused { reason } => assert!(reason.contains(says), "{reason}"),
                other => panic!("{other:?}"),
            }
        }
        match runner.answer(IntegrationOp::OwnerStep { run, step: OwnerStep::Login, timeout_ms: 5_000, code: None }).await {
            IntegrationResult::Refused { reason } => assert!(reason.contains("live session"), "{reason}"),
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A page shown with no code (`flyctl auth login`) waits for its owner
    /// as a code does: past the idle window once a poll has handed it out,
    /// and no longer than that before.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_page_with_no_code_waits_as_long_as_a_code_does() {
        let dir = scratch("urlidle");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nprintf 'Open this URL in a browser and approve the login:\\n\\n    https://fly.io/app/auth/cli/6f747376746e\\n' >&2\nsleep 5\n");
        IDLE.with(|idle| idle.set(Some(Duration::from_millis(300))));
        let (shown, unread) = (id("shown"), id("unread"));
        start(&runner, &shown, spec("ex-tool"), 30_000).await;
        start(&runner, &unread, spec("ex-tool"), 30_000).await;
        IDLE.with(|idle| idle.set(None));
        let (live, _) = poll_until(&runner, &shown, |parsed, _| parsed.verification_uri.is_some()).await;
        assert_eq!((live.state, live.parsed.device_code), (OwnerStepSessionState::Running, None));
        tokio::time::sleep(Duration::from_millis(1_800)).await;
        assert_eq!(poll_once(&runner, &shown, live.seq, 0).await.state, OwnerStepSessionState::Running, "kept while its page works");
        assert_eq!(poll_once(&runner, &unread, 0, 0).await.state, OwnerStepSessionState::Cancelled, "no screen ever read it");
        let _ = runner.answer(IntegrationOp::OwnerStepCancel { session_id: shown }).await;
        let _ = std::fs::remove_dir_all(dir);
    }

    /// `itm_01MA013QCQVFS5SADB1YNHRCF4`: a `browser_session` sign-in the hub
    /// says runs at a terminal gets one for its input and output (its errors
    /// still a pipe, its secrets still scrubbed), live and one-shot; on pipes
    /// it fails as it did before.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_at_a_terminal_opens_its_window_and_one_on_pipes_says_why() {
        let dir = scratch("terminal");
        let runner = runner(&dir, "ex-tool", AT_A_TERMINAL);
        with_token(&runner);
        let mut run = spec("ex-tool");
        run.secret_envs = vec!["EX_TOKEN".into()];
        // Live.
        let at = IntegrationRunSpec { terminal: true, ..run.clone() };
        let session = id("terminal");
        start(&runner, &session, at.clone(), 30_000).await;
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Done, Some(0)), "{text:?} {:?}", ended.error);
        assert!(text.contains("A window is opening.\n") && text.contains("key [REDACTED]\n") && text.contains("progress on a pipe\n"), "{text:?}");
        assert!(!text.contains('\r') && !text.contains("tok_live_"), "{text:?}");
        let session = id("pipes");
        start(&runner, &session, run.clone(), 30_000).await;
        let (ended, text) = poll_until(&runner, &session, |_, _| false).await;
        assert_eq!((ended.state, ended.exit_code), (OwnerStepSessionState::Failed, Some(1)));
        assert!(text.contains("Pass --phone"), "{text:?}");
        // One-shot (an older screen).
        match runner.answer(IntegrationOp::OwnerStep { run: at.clone(), step: OwnerStep::Login, timeout_ms: 30_000, code: None }).await {
            IntegrationResult::Ran(out) => {
                assert_eq!(out.exit_code, Some(0), "{out:?}");
                assert_eq!(out.stdout, "A window is opening.\nkey [REDACTED]\n");
                assert_eq!(out.stderr, "progress on a pipe\n");
            }
            other => panic!("{other:?}"),
        }
        // An agent's run never gets one, whatever the spec says.
        match runner.answer(IntegrationOp::Exec { run: at, timeout_ms: 30_000, max_output_bytes: 4_096, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default() }).await {
            IntegrationResult::Ran(out) => {
                assert_eq!(out.exit_code, Some(1), "{out:?}");
                assert!(out.stderr.contains("Pass --phone"), "{out:?}");
            }
            other => panic!("{other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 (r3) P2-2: a sign-in at a terminal called off while it still
    /// writes (and shrugs off `SIGTERM`) ends in time. Its near end is let go
    /// of before its group is ended: macOS drains a terminal's unread output
    /// on its last close with no deadline while the near end is open.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_sign_in_at_a_terminal_called_off_while_it_writes_ends_in_time() {
        let dir = scratch("terminal-cancel");
        let script = "#!/bin/sh\ntrap '' TERM\nwhile :; do printf '%0512d\\n' 0; done\n";
        let runner = runner(&dir, "ex-tool", script);
        let at = IntegrationRunSpec { terminal: true, ..spec("ex-tool") };
        let session = id("terminal-cancel");
        start(&runner, &session, at, 60_000).await;
        let (running, _) = poll_until(&runner, &session, |_, text| text.len() >= 4_096).await;
        assert_eq!(running.state, OwnerStepSessionState::Running);
        let called_off = tokio::time::timeout(Duration::from_secs(10), runner.answer(IntegrationOp::OwnerStepCancel { session_id: session })).await.expect("calling it off ends");
        assert!(matches!(called_off, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }), "{called_off:?}");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 P1-1: `wacli auth --qr-format text` prints the QR's payload,
    /// one line for each code; each new one reaches the screen as a new QR.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_qr_printed_as_its_payload_comes_back_and_refreshes() {
        let dir = scratch("payload");
        let script = "#!/bin/sh\necho 2@AbCdEf123456,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==\nsleep 0.5\necho 2@GhIjKl789012,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==\nsleep 30\n";
        let runner = runner(&dir, "ex-tool", script);
        let session = id("payload");
        start(&runner, &session, spec("ex-tool"), 60_000).await;
        let (first, _) = poll_until(&runner, &session, |parsed, _| parsed.qr_seq >= 1).await;
        assert_eq!(first.parsed.qr_data.as_deref(), Some("2@AbCdEf123456,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ=="));
        let (second, _) = poll_until(&runner, &session, |parsed, _| parsed.qr_seq >= 2).await;
        assert_eq!(second.state, OwnerStepSessionState::Running);
        assert_eq!((second.parsed.qr_seq, second.parsed.qr_data.as_deref()), (2, Some("2@GhIjKl789012,bm9pc2Uta2V5LW9uZQ==,aWRlbnRpdHkta2V5,YWR2LW9uZQ==")));
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: session }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 1 P2-1: a poll lets a session go only when what it answers says
    /// it ended, decided from the same look.
    #[tokio::test]
    async fn a_poll_lets_a_session_go_only_when_its_answer_says_it_ended() {
        let session_id = id("snapshot");
        let session = Arc::new(Session::new(std::env::temp_dir(), "example", "work", true, false));
        sessions().lock().insert(session_id.clone(), session.clone());
        match poll(&session_id, 0, 0).await {
            IntegrationResult::OwnerStepEvents { state, .. } => assert_eq!(state, OwnerStepSessionState::Running),
            other => panic!("{other:?}"),
        }
        assert!(sessions().get(&session_id).is_some(), "answered running: kept");
        session.end(OwnerStepSessionState::Done, Some(0), None);
        match poll(&session_id, 0, 0).await {
            IntegrationResult::OwnerStepEvents { state, exit_code, .. } => assert_eq!((state, exit_code), (OwnerStepSessionState::Done, Some(0))),
            other => panic!("{other:?}"),
        }
        assert!(sessions().get(&session_id).is_none(), "answered done: let go");
    }

    /// Review 1 P2-2: a session no screen polls is ended after its idle
    /// window, but once a code is shown it waits as long as the code works
    /// (the owner is entering it elsewhere, Pill's page maybe asleep).
    #[cfg(unix)]
    #[tokio::test]
    async fn an_unpolled_session_ends_unless_its_code_is_still_good() {
        IDLE.with(|idle| idle.set(Some(Duration::from_millis(800))));
        let dir = scratch("idle");
        let runner = runner(&dir, "ex-tool", "#!/bin/sh\nsleep 30\n");
        let quiet = id("quiet");
        start(&runner, &quiet, spec("ex-tool"), 60_000).await;
        let coded = id("coded");
        let file = runner.bin().join("ex-code");
        crate::test_files::write_executable(&file, "#!/bin/sh\necho 'First copy your one-time code: WXYZ-1234'\necho 'It expires in 2 minutes.'\nsleep 30\n");
        start(&runner, &coded, spec("ex-code"), 60_000).await;
        let (shown, _) = poll_until(&runner, &coded, |parsed, _| parsed.device_code.is_some() && parsed.expires_in_secs.is_some()).await;
        assert_eq!(shown.state, OwnerStepSessionState::Running);
        // Neither is polled for well past the idle window.
        tokio::time::sleep(Duration::from_millis(2_600)).await;
        let ended = poll_once(&runner, &quiet, 0, 0).await;
        assert_eq!((ended.state, ended.error.as_deref()), (OwnerStepSessionState::Cancelled, Some("no screen was waiting for it any more")));
        let waiting = poll_once(&runner, &coded, 0, 0).await;
        assert_eq!(waiting.state, OwnerStepSessionState::Running, "its code still works: it waits");
        assert!(matches!(runner.answer(IntegrationOp::OwnerStepCancel { session_id: coded }).await, IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
        IDLE.with(|idle| idle.set(None));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Review 2 P2-R2-1: a session that ended while Pill's page slept (a
    /// phone, the owner signing in elsewhere) is kept for its screen as long
    /// as a running one would wait, its output let go after the drain; one
    /// past that, or never handed its code, is let go.
    #[tokio::test]
    async fn an_ended_session_is_kept_as_long_as_its_screen_may_sleep() {
        let ended = |code: Option<&str>, delivered: bool| {
            let session = Arc::new(Session::new(std::env::temp_dir(), "example", "work", true, false));
            session.push(OwnerStepStream::Stdout, "signed in\n".into(), code.map(|code| OwnerStepParsed { device_code: Some(code.into()), ..OwnerStepParsed::default() }));
            session.with(|shared| shared.code_delivered = delivered);
            session.end(OwnerStepSessionState::Done, Some(0), None);
            let at = session.with(|shared| shared.ended_at.unwrap());
            (session, at)
        };
        // A store of the test's own: the node's is every test's.
        let store = Sessions::default();
        let (plain, at) = ended(None, false);
        let (coded, coded_at) = ended(Some("WXYZ-1234"), true);
        let (never_read, never_at) = ended(Some("ABCD-5678"), false);
        for (id, session) in [("plain", &plain), ("coded", &coded), ("never-read", &never_read)] {
            store.lock().insert(id.into(), session.clone());
        }
        // Past the drain, within the idle window: all kept, their output let go.
        store.sweep_at(at + DRAIN_KEPT + Duration::from_secs(1));
        assert_eq!(store.lock().len(), 3);
        for session in [&plain, &coded, &never_read] {
            assert!(session.with(|shared| shared.chunks.is_empty() && shared.bytes == 0 && shared.state == OwnerStepSessionState::Done && shared.exit_code == Some(0)));
        }
        // Past the idle window: only the one whose code a screen was handed.
        store.sweep_at(never_at.max(at) + Duration::from_millis(OWNER_STEP_IDLE_EXPIRE_MS) + Duration::from_secs(1));
        assert!(store.get("plain").is_none() && store.get("never-read").is_none());
        assert!(store.get("coded").is_some(), "its code works on: kept");
        store.sweep_at(coded_at + Duration::from_millis(pill_proto::integrations_exec::OWNER_STEP_SESSION_MAX_MS) + Duration::from_secs(1));
        assert!(store.get("coded").is_none(), "never past a session's own end");
        // A screen back after the drain still reads how it ended, then it goes.
        let session_id = id("woke");
        let (woke, _) = ended(None, false);
        woke.with(|shared| {
            shared.chunks.clear();
            shared.bytes = 0;
        });
        sessions().lock().insert(session_id.clone(), woke);
        match poll(&session_id, 0, 0).await {
            IntegrationResult::OwnerStepEvents { state, exit_code, chunks, .. } => assert_eq!((state, exit_code, chunks.len()), (OwnerStepSessionState::Done, Some(0), 0)),
            other => panic!("{other:?}"),
        }
        assert!(sessions().get(&session_id).is_none(), "read once ended: let go");
    }

    /// An emitter over `secrets` alone (no pairing link, no redaction: a
    /// line not ended yet may go out at a pause), and what it pushed.
    fn emit(secrets: &[&str], steps: impl FnOnce(&mut Emitter<'_>)) -> Vec<String> {
        let secrets: Vec<String> = secrets.iter().map(|s| (*s).to_owned()).collect();
        let secret_forms = scrub_forms(&secrets);
        let secret_longest_form = secret_forms.iter().map(String::len).max().unwrap_or(0);
        let prepared = Prepared {
            umask: None,
            program: std::path::PathBuf::from("/bin/true"),
            args: Vec::new(),
            env: std::collections::BTreeMap::new(),
            cwd: std::path::PathBuf::from("/"),
            secrets,
            secret_forms,
            secret_longest_form,
            link: None,
            redact: None,
            confine: None,
            egress: None,
            _secret_files: None,
            _scratch: None,
            terminal: false,
            enter_on: None,
        };
        let session = Session::new(std::env::temp_dir(), "example", "work", true, false);
        let mut emitter = Emitter::new(&session, &prepared);
        assert!(emitter.partial_ok);
        steps(&mut emitter);
        session.with(|shared| shared.chunks.iter().map(|chunk| chunk.text.clone()).collect())
    }

    /// `#23538` PE1: a whole secret at the end of a line not ended yet is
    /// held back whole at a pause (and past [`PENDING_MOST`]), never sent
    /// with only its last byte held.
    #[test]
    fn a_whole_secret_at_a_pause_never_goes_out_in_part() {
        let token = "ghp_R4nd0mT0k3nV4lu3XyZg";
        let sent = emit(&[token], |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"token: ghp_R4nd0mT0k3nV4lu3XyZg");
            emitter.pause();
        });
        assert_eq!(sent, vec!["token: ".to_owned()], "nothing of the token at the pause");
        let sent = emit(&[token], |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"token: ghp_R4nd0mT0k3nV4lu3XyZg");
            emitter.pause();
            emitter.finish();
        });
        assert_eq!(sent, vec!["token: ".to_owned(), "[REDACTED]".to_owned()]);
        // A line past the most held at once.
        let long = format!("{}token: {token}", ".".repeat(PENDING_MOST));
        let sent = emit(&[token], |emitter| {
            emitter.read(OwnerStepStream::Stdout, long.as_bytes());
            assert!(!emitter.pending[0].is_empty(), "the token is held");
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains("ghp_")), "{:?}", sent.iter().map(|t| &t[t.len().saturating_sub(40)..]).collect::<Vec<_>>());
        assert!(sent.concat().ends_with("token: [REDACTED]"));
        // An overlapping pair: the first whole across the start of the
        // second.
        let pair = ["AAAA_secret_XYZW1", "XYZW1-tail-of-another-key"];
        let sent = emit(&pair, |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"x AAAA_secret_XYZW1");
            emitter.pause();
        });
        assert_eq!(sent, vec!["x ".to_owned()]);
        let sent = emit(&pair, |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"x AAAA_secret_XYZW1");
            emitter.pause();
            emitter.finish();
        });
        assert_eq!(sent, vec!["x ".to_owned(), "[REDACTED]".to_owned()]);
    }

    /// `#23538` Review 1 P2-1: a secret repeating past [`PENDING_MOST`]
    /// with no line end (its whole run held back) never holds more than
    /// that: the line goes as one [`REDACTED`], the rest of it is dropped
    /// until its end, and the next line goes out as ever.
    #[test]
    fn a_secret_repeating_past_the_most_held_goes_as_one_marker() {
        let chunk = vec![b'0'; 8 * 1024];
        let sent = emit(&["000000"], |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"start ");
            for _ in 0..6 {
                emitter.read(OwnerStepStream::Stdout, &chunk);
                assert!(emitter.pending[0].len() <= PENDING_MOST, "{}", emitter.pending[0].len());
                emitter.pause();
                assert!(emitter.pending[0].len() <= PENDING_MOST, "{}", emitter.pending[0].len());
            }
            emitter.read(OwnerStepStream::Stdout, b"000\nnext line\n");
            assert!(emitter.pending[0].is_empty() && emitter.suppressed[0].is_none());
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains('0')), "no piece of the run: {sent:?}");
        assert_eq!(sent.concat(), "start [REDACTED]\nnext line\n");
        assert_eq!(sent.iter().filter(|text| text.as_str() == "[REDACTED]").count(), 1);
        // Ended while the line is still dropped: none of it goes.
        let sent = emit(&["000000"], |emitter| {
            for _ in 0..4 {
                emitter.read(OwnerStepStream::Stdout, &chunk);
                assert!(emitter.pending[0].len() <= PENDING_MOST);
            }
            emitter.finish();
            assert!(emitter.pending[0].is_empty() && emitter.raw[0].is_empty() && emitter.suppressed[0].is_none());
        });
        assert_eq!(sent, vec!["[REDACTED]".to_owned()]);
        // Each stream on its own: stderr goes on while stdout is dropped.
        let sent = emit(&["000000"], |emitter| {
            for _ in 0..3 {
                emitter.read(OwnerStepStream::Stdout, &chunk);
            }
            emitter.read(OwnerStepStream::Stderr, b"err line\n");
            emitter.finish();
        });
        assert_eq!(sent, vec!["[REDACTED]".to_owned(), "err line\n".to_owned()]);
    }

    /// `#23538` Review 2 P2: one secret longer than [`PENDING_MOST`] (many
    /// lines of a key file) is held whole, never cut off as a run, and
    /// scrubbed as one; what is held never passes its longest form.
    #[test]
    fn a_secret_longer_than_the_most_held_is_held_whole_and_scrubbed() {
        let secret: String = (0..1000).map(|n| format!("line-{n:04}: secret-payload-{:08x}\n", n * 2_654_435_761_u64 % 0xffff_ffff)).collect::<String>().trim_end().to_owned();
        assert!(secret.len() > 30 * 1024 && secret.len() > PENDING_MOST);
        let output = format!("config:\n{secret}\n");
        let sent = emit(&[secret.as_str()], |emitter| {
            let longest = emitter.prepared.secret_longest_form;
            assert!(longest >= secret.len());
            for chunk in output.as_bytes().chunks(8 * 1024) {
                emitter.read(OwnerStepStream::Stdout, chunk);
                assert!(emitter.pending[0].len() <= longest, "{}", emitter.pending[0].len());
                emitter.pause();
                assert!(emitter.pending[0].len() <= longest, "{}", emitter.pending[0].len());
            }
            emitter.finish();
        });
        assert_eq!(sent.concat(), "config:\n[REDACTED]\n");
        for line in secret.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
    }

    /// `#23538` Review 1 N-1: the secret's hold is taken on what is left
    /// once an escape not read whole is held, so a cut before the escape
    /// never sends the start of a secret.
    #[test]
    fn a_secrets_start_before_a_held_escape_is_held_too() {
        let sent = emit(&["tok_live_abcdef123456"], |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"key=tok_live_\x1b[1");
            emitter.pause();
            let end = emitter.pending[0].len();
            emitter.send(OwnerStepStream::Stdout, end, false);
            emitter.read(OwnerStepStream::Stdout, b"mabcdef123456\n");
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains("tok_")), "{sent:?}");
        assert_eq!(sent.concat(), "key=[REDACTED]\n");
    }

    #[test]
    fn ghs_headless_clipboard_line_is_never_shown() {
        assert!(noise_line("X Failed to copy one-time code to clipboard\n"));
        assert!(!noise_line("! First copy your one-time code: 1A2B-3C4D\n"));
        assert!(!noise_line("error: failed to authenticate\n"));
        let printed = "! First copy your one-time code: 1A2B-3C4D\nX Failed to copy one-time code to clipboard\nOpen this URL to continue in your web browser: https://github.com/login/device\n";
        assert_eq!(without_noise(printed, false, false), "! First copy your one-time code: 1A2B-3C4D\nOpen this URL to continue in your web browser: https://github.com/login/device\n");
        assert_eq!(without_noise("Failed to copy one-time code to clipboard", false, true), "", "the last line, ended or not");
        assert_eq!(without_noise("Failed to copy one-time code to clipboard", false, false), "Failed to copy one-time code to clipboard", "a line not ended yet is not judged");
        assert_eq!(without_noise("failed to copy one-time code to clipboard\nnext\n", true, false), "failed to copy one-time code to clipboard\nnext\n", "the rest of a line already partly sent stays");
        let sent = emit(&[], |emitter| {
            emitter.read(OwnerStepStream::Stderr, b"X Failed to copy one-time code to clipboard\n! First copy your one-time code: 1A2B-3C4D\n");
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains("clipboard")), "{sent:?}");
        assert!(sent.concat().contains("1A2B-3C4D"), "{sent:?}");
    }

    #[test]
    fn decoding_keeps_a_character_split_across_reads() {
        let mut raw = "a█".as_bytes()[..3].to_vec();
        assert_eq!(decode(&mut raw), "a");
        assert_eq!(raw.len(), 2);
        raw.extend_from_slice(&"█".as_bytes()[2..]);
        raw.push(0xff);
        assert_eq!(decode(&mut raw), "█\u{fffd}");
        assert!(raw.is_empty());
    }

    /// Follow-Up 2e: [`strip_ansi_with_map`] shows what [`strip_ansi`]
    /// shows, and maps every byte of it to where its character starts (a
    /// screen cleared: its `ESC`).
    #[test]
    fn strip_ansi_with_map_shows_as_strip_ansi_does() {
        let long_params = format!("a\x1b[{}Jb", "2".repeat(40));
        let cases = [
            "plain words\tand a tab\n",
            "a\x1b[31mred\x1b[0m b",
            "x\x1b[2Jy\x1b[3Jz\x1b[1Jw\x1b[22Jv",
            "q\x1bcr\x1bZs",
            "\x1b]0;title\x07after",
            "\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\ done",
            "\x1b]0;t\x1bXafter",
            "\x1bPdata\x1b\\x\x1b_apc\x07y\x1b^pm\x07z",
            "\x1b(Bx\x1b)0y\x1b#8z\x1b%Gw\x1b*\nv\x1b+é",
            "a\rb\x08c\x00d\te\nf\x7fg\u{c}h",
            "a\u{85}b\u{9b}c\u{9f}d",
            "héllo █ 日本\x1b[1m語\x1b[0m 🔑",
            "a\x1b\x1bb\x1b\x1b[31mc",
            "a\x1b[\n1mb",
            long_params.as_str(),
            "abc\x1b[12",
            "abc\x1b]title",
            "abc\x1b",
            "abc\x1b(",
            "abc\x1b]t\x1b",
            "",
        ];
        for text in cases {
            let (stripped, map) = strip_ansi_with_map(text);
            assert_eq!(stripped, strip_ansi(text), "{text:?}");
            assert_eq!(map.len(), stripped.len(), "{text:?}");
            assert!(map.windows(2).all(|pair| pair[0] <= pair[1]), "{text:?}");
            for (at, shown) in stripped.char_indices() {
                let from = map[at];
                assert!(map[at..at + shown.len_utf8()].iter().all(|byte| *byte == from), "{text:?}");
                assert!(text.is_char_boundary(from), "{text:?}");
                if shown == '\u{c}' {
                    assert!(text[from..].starts_with('\u{1b}'), "{text:?} at {from}");
                } else {
                    assert!(text[from..].starts_with(shown), "{text:?} at {from}");
                }
            }
            // Read a character at a time, as a dropped line is: the same.
            let mut escape = Escape::None;
            let walked: String = text.chars().filter_map(|c| escape.step(c)).collect();
            assert_eq!(walked, stripped, "{text:?}");
        }
    }

    /// Follow-Up 2e (`#23538` Review 1 N-1): a forced cut at
    /// [`PENDING_MOST`] never sends the start of a secret split from its
    /// rest by a whole escape, or by a `\r`.
    #[test]
    fn a_secrets_start_split_by_a_whole_escape_at_a_forced_cut_is_held() {
        let token = "tok_live_abcdef123456";
        let dots = ".".repeat(PENDING_MOST - 5);
        for split in ["\x1b[31m", "\r", "\x1b]0;title\x07"] {
            let first = format!("{dots}tok_live_{split}");
            let sent = emit(&[token], |emitter| {
                emitter.read(OwnerStepStream::Stdout, first.as_bytes());
                assert_eq!(emitter.pending[0], format!("tok_live_{split}"), "nothing of the token's start went out");
                emitter.read(OwnerStepStream::Stdout, b"abcdef123456\n");
                emitter.finish();
            });
            assert!(sent.iter().all(|text| !text.contains("tok_")), "{split:?}: {:?}", sent.iter().map(|t| &t[t.len().saturating_sub(40)..]).collect::<Vec<_>>());
            assert_eq!(sent, vec![dots.clone(), "[REDACTED]\n".to_owned()], "{split:?}");
        }
    }

    /// Follow-Up 2e: a whole secret split by an escape, across a forced cut
    /// that falls inside it as it shows (the start of another one at its
    /// end), is held back whole: no piece of it goes out.
    #[test]
    fn a_whole_escape_split_secret_across_a_forced_cut_is_held_whole() {
        let pair = ["AAAA_secret_XYZW1", "XYZW1-tail-of-another-key"];
        let dots = ".".repeat(PENDING_MOST);
        let line = format!("{dots}x AAAA_secret_\x1b[1mXYZW1");
        let sent = emit(&pair, |emitter| {
            emitter.read(OwnerStepStream::Stdout, line.as_bytes());
            assert_eq!(emitter.pending[0], "AAAA_secret_\x1b[1mXYZW1");
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains("AAAA") && !text.contains("secret")), "{:?}", sent.iter().map(|t| &t[t.len().saturating_sub(40)..]).collect::<Vec<_>>());
        assert_eq!(sent, vec![format!("{dots}x "), "[REDACTED]".to_owned()]);
    }

    /// Follow-Up 2e: a secret repeating past [`PENDING_MOST`] with an
    /// escape after every byte (none of it whole until stripped) is held
    /// back as it shows: what is held stays bounded, one [`REDACTED`] goes
    /// for the line, and not a byte of the run.
    #[test]
    fn an_escape_split_secret_repeating_past_the_most_held_goes_as_one_marker() {
        let chunk = "0\x1b[0m".repeat(1500);
        let sent = emit(&["000000"], |emitter| {
            emitter.read(OwnerStepStream::Stdout, b"start ");
            for _ in 0..6 {
                emitter.read(OwnerStepStream::Stdout, chunk.as_bytes());
                assert!(emitter.pending[0].len() <= PENDING_MOST, "{}", emitter.pending[0].len());
                emitter.pause();
                assert!(emitter.pending[0].len() <= PENDING_MOST, "{}", emitter.pending[0].len());
            }
            emitter.read(OwnerStepStream::Stdout, b"0\x1b[0m00\nnext line\n");
            assert!(emitter.pending[0].is_empty() && emitter.suppressed[0].is_none());
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains('0')), "no piece of the run: {:?}", sent.iter().map(|t| &t[..t.len().min(40)]).collect::<Vec<_>>());
        assert_eq!(sent.concat(), "start [REDACTED]\nnext line\n");
        assert_eq!(sent.iter().filter(|text| text.as_str() == "[REDACTED]").count(), 1);
    }

    /// Follow-Up 2e: a secret of one line that ran past the most held
    /// leaves nothing to drop but the rest of its line: the line read
    /// right after its end goes out whole.
    #[test]
    fn a_dropped_line_of_a_one_line_secret_ends_at_its_own_end() {
        let chunk = vec![b'0'; 9 * 1024];
        let sent = emit(&["000000"], |emitter| {
            emitter.read(OwnerStepStream::Stdout, &chunk);
            assert!(emitter.suppressed[0].is_none());
            emitter.read(OwnerStepStream::Stdout, &chunk);
            let suppress = emitter.suppressed[0].as_ref().expect("the line is dropped");
            assert_eq!((suppress.rem, &suppress.escape), (0, &Escape::None));
            emitter.read(OwnerStepStream::Stdout, b"000\nnext line\n");
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        assert_eq!(sent.concat(), "[REDACTED]\nnext line\n");
    }

    /// A key of many lines, longer than [`PENDING_MOST`], starting and
    /// ending in the same line (so two of it can overlap), every other line
    /// its own; and that edge line.
    fn bordered_key() -> (String, &'static str) {
        let edge = "-----KEY BLOCK EDGE-----";
        let body: String = (0..700_u64).map(|n| format!("line-{n:04}: payload-{:08x}\n", n * 2_654_435_761 % 0xffff_ffff)).collect();
        let key = format!("{edge}\n{body}{edge}");
        assert!(key.len() > PENDING_MOST);
        (key, edge)
    }

    /// `text` in reads of whole lines, each at most `most` bytes (or one
    /// line).
    fn line_reads(text: &str, most: usize) -> Vec<String> {
        let mut reads: Vec<String> = Vec::new();
        for line in text.split_inclusive('\n') {
            match reads.last_mut() {
                Some(last) if last.len() + line.len() <= most => last.push_str(line),
                _ => reads.push(line.to_owned()),
            }
        }
        reads
    }

    /// Follow-Up 2e: two of a key of many lines overlapping (the second
    /// starting on the first's last line) push what is held past the most:
    /// the line goes as one [`REDACTED`], and what is left of the key is
    /// dropped before its line's end is looked for, so none of its lines go
    /// out and the line after it does, whole.
    #[test]
    fn overlapping_keys_of_many_lines_past_the_most_held_leak_no_line() {
        let (key, edge) = bordered_key();
        let output = format!("config:\n{}{key}\nnormal_after\n", &key[..key.len() - edge.len()]);
        let sent = emit(&[key.as_str()], |emitter| {
            let longest = emitter.prepared.secret_longest_form;
            assert!(longest < 2 * key.len() - edge.len(), "two overlapping run past the most held");
            let mut dropped = false;
            for read in line_reads(&output, 4096) {
                emitter.read(OwnerStepStream::Stdout, read.as_bytes());
                assert!(emitter.pending[0].len() <= longest, "{}", emitter.pending[0].len());
                if let Some(suppress) = emitter.suppressed[0].as_ref().filter(|_| !dropped) {
                    assert!(suppress.rem > 0 && suppress.rem < key.len(), "{}", suppress.rem);
                    dropped = true;
                }
            }
            assert!(dropped, "the line was dropped");
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        for line in key.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert!(sent.iter().all(|text| !text.contains("payload-") && !text.contains("KEY BLOCK")));
        assert_eq!(sent.concat(), "config:\n[REDACTED]\nnormal_after\n");
        assert_eq!(sent.iter().filter(|text| text.as_str() == "[REDACTED]").count(), 1);
    }

    /// Follow-Up 2e: an escape not read whole at the end of what is held
    /// when the line is dropped, its rest in the next read, and escapes
    /// among the key's lines still to come never count as what is left of
    /// the key: not a byte of it goes out, and the line after it does.
    #[test]
    fn escapes_while_a_keys_rest_is_dropped_count_for_nothing() {
        let (key, edge) = bordered_key();
        let overlapped = format!("{}{key}", &key[..key.len() - edge.len()]);
        let sent = emit(&[key.as_str()], |emitter| {
            let longest = emitter.prepared.secret_longest_form;
            emitter.read(OwnerStepStream::Stdout, b"config:\n");
            let mut reads = line_reads(&overlapped, 4096).into_iter();
            for read in reads.by_ref() {
                if emitter.pending[0].len() + read.len() + 2 > longest {
                    emitter.read(OwnerStepStream::Stdout, format!("{read}\x1b[").as_bytes());
                    break;
                }
                emitter.read(OwnerStepStream::Stdout, read.as_bytes());
                assert!(emitter.suppressed[0].is_none());
            }
            let suppress = emitter.suppressed[0].as_ref().expect("the line is dropped");
            assert_eq!(suppress.escape, Escape::Csi(String::new()), "an escape not read whole");
            assert!(suppress.rem > 0);
            // The escape's rest, many bytes and none of them shown.
            emitter.read(OwnerStepStream::Stdout, b"38;2;255;255;255m");
            for read in reads {
                let read = read.replace("payload-", "pay\x1b[1mload-\x1b[0m").replace(": ", ":\x1b]0;t\x07 ");
                emitter.read(OwnerStepStream::Stdout, read.as_bytes());
                assert!(emitter.suppressed[0].is_some(), "the key is not over yet");
            }
            emitter.read(OwnerStepStream::Stdout, b"\nnormal_after\n");
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        for line in key.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert!(sent.iter().all(|text| !text.contains("load-") && !text.contains("KEY BLOCK") && !text.contains("255")), "{sent:?}");
        assert_eq!(sent.concat(), "config:\n[REDACTED]\nnormal_after\n");
    }

    /// Follow-Up 2e: [`shortest_start_at_end`] (linear) finds what the
    /// plain search over every start does, and [`remainder`] counts what
    /// is left of a form as it shows.
    #[test]
    fn the_shortest_start_of_a_form_held_is_found_in_linear_time() {
        let naive = |text: &str, form: &str, upto: usize| (1..=upto.min(text.len())).find(|k| form.is_char_boundary(*k) && text.ends_with(&form[..*k]));
        let alphabet = ['a', 'b', '\n', 'é'];
        let mut seed = 0x2545_f491_u64;
        let mut word = |len: usize| -> String {
            (0..len)
                .map(|_| {
                    seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                    alphabet[usize::try_from(seed >> 62).unwrap_or(0)]
                })
                .collect()
        };
        for round in 0..2000 {
            let form = word(1 + round % 9);
            let text = word(round % 13);
            for upto in 0..=form.len() {
                assert_eq!(shortest_start_at_end(&text, &form, upto), naive(&text, &form, upto), "{text:?} {form:?} {upto}");
            }
            let mut tracker = Tracker::new(Arc::new(Pattern::new(form.clone())));
            text.bytes().for_each(|b| tracker.push(b));
            let starts: Vec<usize> = tracker.starts().collect();
            let every: Vec<usize> = (1..form.len()).rev().filter(|k| *k <= text.len() && form.is_char_boundary(*k) && text.ends_with(&form[..*k])).collect();
            assert_eq!(starts, every, "{text:?} {form:?}");
        }
        assert_eq!(shortest_start_at_end("xxab\nab", "ab\nab\ncd", 5), Some(2), "the shortest, for the most left");
        let forms = vec!["ab\nab\ncd".to_owned(), "one line only".to_owned()];
        assert_eq!(remainder("xxab\nab", &forms), "\nab\ncd".len());
        assert_eq!(remainder("x a\x1b[31mb", &forms), "\nab\ncd".len(), "as it shows");
        assert_eq!(remainder("x a\x1b[31mb\x1b[", &forms), "\nab\ncd".len(), "an escape not read whole is not shown");
        assert_eq!(remainder("one line", &forms), 0, "a form of one line leaves nothing");
        assert_eq!(remainder("ab\nab\nc", &forms), 0, "past its last line end: nothing");
        assert_eq!(remainder("xab", &["ab\r\ncd".to_owned()]), 3, "a `\\r` is not shown");
    }

    /// Follow-Up 2e Step 4 (`#25650` Review 1 P2-1, Repro A): three or
    /// more overlapping copies of a key of many lines, each starting inside
    /// the rest of the one before as it is dropped: not one line of any
    /// goes out, and the line after the last does, whole.
    #[test]
    fn many_overlapping_keys_of_many_lines_leak_no_line() {
        let (key, edge) = bordered_key();
        let body = &key[..key.len() - edge.len()];
        for copies in [3, 5] {
            let output = format!("config:\n{}{key}\nnormal_after\n", body.repeat(copies - 1));
            let sent = emit(&[key.as_str()], |emitter| {
                let longest = emitter.prepared.secret_longest_form;
                for read in line_reads(&output, 4096) {
                    emitter.read(OwnerStepStream::Stdout, read.as_bytes());
                    assert!(emitter.pending[0].len() <= longest, "{}", emitter.pending[0].len());
                }
                assert!(emitter.suppressed[0].is_none());
                emitter.finish();
            });
            for line in key.lines() {
                assert!(sent.iter().all(|text| !text.contains(line)), "{copies} copies: {line} went out");
            }
            assert_eq!(sent.concat(), "config:\n[REDACTED]\nnormal_after\n", "{copies} copies");
        }
    }

    /// A key of three lines kept in an environment variable (no per-line
    /// parts of a key file to scrub it by).
    const THREE_LINE_KEY: &str = "-----BEGIN TEST KEY-----\nMIIEvQIBADANBgkqhkiG9w0BAQEFAASC\nBKcwggSjAgEAAoIBAQC7VJTUt9Us8cKj\n-----END TEST KEY-----";

    /// Follow-Up 2e Step 4 (`#25650` Review 1 P2-1, Repro B): a key of many
    /// lines starting on the rest of a line already dropped (a secret's run
    /// before it) is dropped whole, and the line after it goes out; a line
    /// that only looks like its start is not dropped with it.
    #[test]
    fn a_key_of_many_lines_starting_on_a_dropped_line_is_dropped_whole() {
        let run = format!("code: {}", "0".repeat(20_000));
        let sent = emit(&["000000", THREE_LINE_KEY], |emitter| {
            emitter.read(OwnerStepStream::Stdout, run.as_bytes());
            assert!(emitter.suppressed[0].is_some());
            emitter.read(OwnerStepStream::Stdout, format!("{THREE_LINE_KEY}\nnext line\n").as_bytes());
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        for line in THREE_LINE_KEY.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert_eq!(sent.concat(), "code: [REDACTED]\nnext line\n");
        // Its first line alone, then other lines: they go out as ever.
        let sent = emit(&["000000", THREE_LINE_KEY], |emitter| {
            emitter.read(OwnerStepStream::Stdout, run.as_bytes());
            emitter.read(OwnerStepStream::Stdout, b"-----BEGIN TEST KEY-----\nnot the key\nnext line\n");
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        assert_eq!(sent.concat(), "code: [REDACTED]\nnot the key\nnext line\n");
        // Split across reads, an escape in its line: the same.
        let sent = emit(&["000000", THREE_LINE_KEY], |emitter| {
            emitter.read(OwnerStepStream::Stdout, run.as_bytes());
            emitter.read(OwnerStepStream::Stdout, b"-----BEGIN TEST KEY-----\nMIIEvQIB\x1b[1m");
            assert!(emitter.suppressed[0].as_ref().is_some_and(|suppress| suppress.confirm.is_some()), "held while it may be the key");
            emitter.read(OwnerStepStream::Stdout, b"ADANBgkqhkiG9w0BAQEFAASC\nBKcwggSjAgEAAoIBAQC7VJTUt9Us8cKj\n-----END TEST KEY-----\nnext line\n");
            emitter.finish();
        });
        assert!(sent.iter().all(|text| !text.contains("MIIE") && !text.contains("BKcw") && !text.contains("END TEST")), "{sent:?}");
        assert_eq!(sent.concat(), "code: [REDACTED]\nnext line\n");
    }

    /// Follow-Up 2e Step 4: what is held while a dropped line may go on as
    /// a key never passes [`PENDING_MOST`]: past it, it is dropped as the
    /// key's, never sent, and the line after the key ends the drop.
    #[test]
    fn what_is_held_to_tell_a_key_goes_on_stays_bounded() {
        let key = format!("HEAD-OF-THE-KEY\n{}\nTAIL-OF-THE-KEY", "x".repeat(20_000));
        let forms = scrub_forms(std::slice::from_ref(&key));
        let mut suppress = Suppress::new("dropped ", &forms, &multiline_patterns(&forms));
        assert_eq!(suppress.rem, 0);
        assert_eq!(suppress.skip("HEAD-OF-THE-KEY\n"), Skip::Dropped);
        assert!(suppress.confirm.is_some(), "held while it may be the key");
        let rest = format!("{}\nTAIL-OF-THE-KEY\nnext\n", "x".repeat(20_000));
        let mut ended = None;
        for chunk in rest.as_bytes().chunks(4096) {
            assert!(ended.is_none(), "nothing read once the drop ended");
            if let Skip::Ended(after) = suppress.skip(std::str::from_utf8(chunk).unwrap()) {
                ended = Some(after);
            }
            assert!(suppress.confirm.as_ref().map_or(0, |confirm| confirm.probe.len()) <= PENDING_MOST);
        }
        assert_eq!(ended.as_deref(), Some("next\n"));
    }

    /// Follow-Up 2e Step 4 (`#25650` Review 1 M-1): a key ending in its own
    /// `\n` (a key file, a PEM) stops at it: the line after it goes out.
    #[test]
    fn a_key_ending_in_a_line_end_never_eats_the_next_line() {
        let (key, edge) = bordered_key();
        let key = format!("{key}\n");
        let output = format!("config:\n{}{key}normal_after\nanother\n", &key[..key.len() - edge.len() - 1]);
        let sent = emit(&[key.as_str()], |emitter| {
            for read in line_reads(&output, 4096) {
                emitter.read(OwnerStepStream::Stdout, read.as_bytes());
            }
            assert!(emitter.suppressed[0].is_none());
            emitter.finish();
        });
        for line in key.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert_eq!(sent.concat(), "config:\n[REDACTED]\nnormal_after\nanother\n");
        assert_eq!(remainder("xab", &["ab\ncd\n".to_owned()]), "\ncd".len(), "its last `\\n` is not left to drop");
        assert_eq!(remainder("xsecret-on", &["secret-one\n".to_owned()]), 0, "one line and its end: nothing");
    }

    /// Follow-Up 2e Step 4 (`#25650` Review 1 M-2): screens cleared while a
    /// key's rest is dropped count for nothing.
    #[test]
    fn screens_cleared_while_a_keys_rest_is_dropped_count_for_nothing() {
        let (key, edge) = bordered_key();
        let output = format!("config:\n{}{key}\nnormal_after\n", &key[..key.len() - edge.len()]);
        let sent = emit(&[key.as_str()], |emitter| {
            let mut cleared = false;
            for read in line_reads(&output, 4096) {
                emitter.read(OwnerStepStream::Stdout, read.as_bytes());
                if let Some(rem) = emitter.suppressed[0].as_ref().filter(|_| !cleared).map(|suppress| suppress.rem) {
                    assert!(rem > 0);
                    emitter.read(OwnerStepStream::Stdout, "\x1b[2J\x1b[3J\x1bc".repeat(200).as_bytes());
                    let suppress = emitter.suppressed[0].as_ref().expect("still dropped");
                    assert_eq!((suppress.rem, &suppress.escape), (rem, &Escape::None), "screens cleared count for nothing");
                    cleared = true;
                }
            }
            assert!(cleared && emitter.suppressed[0].is_none());
            emitter.finish();
        });
        for line in key.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert_eq!(sent.concat(), "config:\n[REDACTED]\nnormal_after\n");
    }

    /// Follow-Up 2e Step 4 (`#25650` Review 1 N-1): a secret found as read
    /// and one found once its escapes are stripped, overlapping, go as one;
    /// one with a `\r` in it is found as read; one in a title shows nothing.
    #[test]
    fn secrets_found_as_read_and_as_shown_go_whole() {
        let line = |secret: &str, read: &[u8]| {
            emit(&[secret], |emitter| {
                emitter.read(OwnerStepStream::Stdout, read);
                emitter.finish();
            })
            .concat()
        };
        assert_eq!(line("k3y-AB12-k3y", b"k3y-AB\x1b[0m12-k3y-AB12-k3y\n"), "[REDACTED]\n");
        assert_eq!(line("000000", b"000\x1b[0m000000\n"), "[REDACTED]\n");
        assert_eq!(line("tok\rsecret-value-123", b"a tok\rsecret-value-123 b\n"), "a [REDACTED] b\n");
        assert_eq!(line("s3cr3t-title-value", b"x\x1b]0;s3cr3t-title-value\x07y\n"), "xy\n");
        let forms = scrub_forms(&["s3cr3t".to_owned()]);
        assert_eq!(scrub_shown("plain s3cr3t", &forms), "plain [REDACTED]");
        assert_eq!(scrub_shown("a\x1b[1ms3c\x1b[0mr3t b", &forms), "a[REDACTED] b");
        assert_eq!(scrub_shown("no secret\x1b[0m here", &forms), "no secret here");
        assert_eq!(scrub_shown("a\x1b[1m", &[]), "a");
    }

    /// Every way a screen is cleared ([`strip_ansi`] shows each as a form
    /// feed).
    const SCREEN_CLEARS: [&str; 3] = ["\x1b[2J", "\x1b[3J", "\x1bc"];

    /// Follow-Up 2f N-A: a secret split by a screen cleared is scrubbed
    /// whole, as it shows with no screen cleared, mapped back; the form
    /// feeds outside it stay, for the QR parser; characters of many bytes
    /// around and inside it keep their boundaries; and one found as read
    /// overlapping it goes with it as one [`REDACTED`].
    #[test]
    fn a_secret_split_by_a_screen_cleared_is_scrubbed_whole() {
        let forms = scrub_forms(&["sk-123456".to_owned()]);
        for clear in SCREEN_CLEARS {
            let text = format!("a {clear}b sk-{clear}123456 c{clear}d");
            assert_eq!(scrub_shown(&text, &forms), "a \u{c}b [REDACTED] c\u{c}d", "{clear:?}");
            let text = format!("{clear}sk-1{clear}2{clear}3456{clear}");
            assert_eq!(scrub_shown(&text, &forms), "\u{c}[REDACTED]\u{c}", "{clear:?}");
            // Two secrets touching once the screen cleared between them is
            // taken out: that form feed goes into their one marker.
            let text = format!("{clear}sk-123456{clear}sk-123456{clear}");
            assert_eq!(scrub_shown(&text, &forms), "\u{c}[REDACTED]\u{c}", "{clear:?}: touching");
        }
        // Characters of many bytes, in the secret and around it.
        let forms = scrub_forms(&["日本-sk-語の鍵".to_owned()]);
        assert_eq!(scrub_shown("é 日本-sk\x1b[2J-語の鍵\x1bc █", &forms), "é [REDACTED]\u{c} █");
        assert_eq!(scrub_shown("é 日\x1b[3J本-sk-語の\x1b[2J鍵█", &forms), "é [REDACTED]█");
        assert_eq!(scrub_shown("\x1bc日本-sk-語の鍵", &forms), "\u{c}[REDACTED]");
        // One found as read (a `\r` in it) overlapping one found only with
        // no screen cleared: one marker for both.
        let forms = scrub_forms(&["abc\rdefgh".to_owned(), "fgh-ij-klm".to_owned()]);
        assert_eq!(scrub_shown("x abc\rdefgh-ij\x1b[2J-klm y", &forms), "x [REDACTED] y");
        // A screen cleared with no secret across it stays as it was.
        assert_eq!(scrub_shown("sk-12\x1b[2Jxyz sk-123456", &scrub_forms(&["sk-123456".to_owned()])), "sk-12\u{c}xyz [REDACTED]");
    }

    /// Follow-Up 2f N-A: [`send_end`] holds the start of a secret split by
    /// a screen cleared, and never cuts inside a whole one split by one
    /// when another hold pulls the cut back into it.
    #[test]
    fn send_end_holds_a_secrets_start_split_by_a_screen_cleared() {
        let forms = scrub_forms(&["sk-123456".to_owned()]);
        for clear in SCREEN_CLEARS {
            assert_eq!(send_end(&format!("key=sk-{clear}123"), &forms), "key=".len(), "{clear:?}");
            assert_eq!(send_end(&format!("key=sk-{clear}"), &forms), "key=".len(), "{clear:?}");
            assert_eq!(send_end(&format!("key=s{clear}k-1"), &forms), "key=".len(), "{clear:?}");
            // Nothing of a secret: all of it goes.
            let plain = format!("key={clear}value");
            assert_eq!(send_end(&plain, &forms), plain.len(), "{clear:?}");
        }
        // A start held as read alone (a `\r` in the other form) falls
        // inside the first secret, whole only with no screen cleared: the
        // cut goes back to that one's start.
        let forms = scrub_forms(&["AAAA_secret_XYZW1".to_owned(), "W1\rtail-more".to_owned()]);
        for clear in SCREEN_CLEARS {
            let ready = format!("x AAAA_secret_{clear}XYZW1\rtail");
            assert_eq!(send_end(&ready, &forms), "x ".len(), "{clear:?}");
        }
    }

    /// Follow-Up 2f N-A: a secret split by a screen cleared, across reads
    /// and across a forced cut, never goes out in part, while a screen
    /// cleared of its own still reaches the QR parser and ends its frame.
    #[test]
    fn a_secret_split_by_a_screen_cleared_never_goes_out_while_clears_reach_the_parser() {
        let frame = |line: &str| format!("{line}\n").repeat(10);
        let (first, second) = (frame("█▀▀▀▀▀█ ▄▄ █▀▀▀▀▀█"), frame("█▄▄▄▄▄█ ▀▀ █▄▄▄▄▄█"));
        for clear in SCREEN_CLEARS {
            let sent = emit(&["sk-123456"], |emitter| {
                emitter.read(OwnerStepStream::Stdout, first.as_bytes());
                emitter.read(OwnerStepStream::Stdout, format!("key=sk-{clear}").as_bytes());
                emitter.pause();
                emitter.read(OwnerStepStream::Stdout, b"123456\n");
                emitter.read(OwnerStepStream::Stdout, format!("{clear}\x1b[H").as_bytes());
                emitter.pause();
                emitter.read(OwnerStepStream::Stdout, second.as_bytes());
                emitter.finish();
                let parsed = emitter.parser.parsed();
                assert_eq!(parsed.qr_seq, 2, "{clear:?}");
                assert!(parsed.qr_data.as_deref().is_some_and(|qr| qr.starts_with("█▄▄▄▄▄█")), "{clear:?}");
            });
            assert!(sent.iter().all(|text| !text.contains("sk-") && !text.contains("123456")), "{clear:?}: {sent:?}");
            assert_eq!(sent.concat(), format!("{first}key=[REDACTED]\n\u{c}{second}"), "{clear:?}");
        }
        // Forced out at the most held: the secret's start split by the
        // screen cleared is held, and scrubbed whole with its rest.
        let dots = ".".repeat(PENDING_MOST - 1);
        for clear in SCREEN_CLEARS {
            let sent = emit(&["sk-123456"], |emitter| {
                emitter.read(OwnerStepStream::Stdout, format!("{dots}sk-{clear}").as_bytes());
                assert_eq!(emitter.pending[0], format!("sk-{clear}"), "nothing of the secret's start went out");
                emitter.read(OwnerStepStream::Stdout, b"123456\n");
                emitter.finish();
            });
            assert!(sent.iter().all(|text| !text.contains("sk-")), "{clear:?}");
            assert_eq!(sent, vec![dots.clone(), "[REDACTED]\n".to_owned()], "{clear:?}");
        }
    }

    /// Follow-Up 2f m-1: [`remainder`] reads `held` as [`shown`] does, so
    /// the start of a secret of many lines split by a screen cleared counts
    /// what is left of it in full.
    #[test]
    fn remainder_sees_a_start_split_by_a_screen_cleared() {
        let forms = vec!["ab\nab\ncd".to_owned()];
        for clear in SCREEN_CLEARS {
            assert_eq!(remainder(&format!("x a{clear}b"), &forms), "\nab\ncd".len(), "{clear:?}");
            assert_eq!(remainder(&format!("x ab\n{clear}a{clear}b"), &forms), "\nab\ncd".len(), "{clear:?}: the shortest start");
            assert_eq!(remainder(&format!("x ab\na{clear}b\nc"), &forms), 0, "{clear:?}: past its last line end");
        }
    }

    /// Follow-Up 2f m-2: the forms of many lines are built once for an
    /// emitter and shared by every line dropped: dropped again and again,
    /// a key of many lines after each (once split by a screen cleared and
    /// an escape) is dropped whole every time.
    #[test]
    fn patterns_built_once_catch_a_key_of_many_lines_every_time() {
        let run = format!("code: {}", "0".repeat(20_000));
        let keys = [THREE_LINE_KEY.to_owned(), THREE_LINE_KEY.replace("MIIEvQIB", "MIIE\x1b[2JvQ\x1b[1mIB"), THREE_LINE_KEY.to_owned()];
        let sent = emit(&["000000", THREE_LINE_KEY], |emitter| {
            assert_eq!(emitter.patterns.len(), 1, "one form of many lines");
            assert_eq!(emitter.patterns[0].body, THREE_LINE_KEY);
            assert_eq!(multiline_patterns(&["one line only".to_owned(), "a\nb".to_owned(), "a\nb\n".to_owned()]).len(), 1, "each once, one line passed over");
            for key in &keys {
                emitter.read(OwnerStepStream::Stdout, run.as_bytes());
                let suppress = emitter.suppressed[0].as_ref().expect("the line is dropped");
                assert_eq!(suppress.trackers.len(), 1);
                assert!(Arc::ptr_eq(&suppress.trackers[0].pattern, &emitter.patterns[0]), "shared, not built again");
                emitter.read(OwnerStepStream::Stdout, format!("{key}\nnext line\n").as_bytes());
                assert!(emitter.suppressed[0].is_none());
            }
            emitter.finish();
        });
        for line in THREE_LINE_KEY.lines() {
            assert!(sent.iter().all(|text| !text.contains(line)), "{line} went out");
        }
        assert!(sent.iter().all(|text| !text.contains("MIIE") && !text.contains("vQ")), "{sent:?}");
        assert_eq!(sent.concat(), "code: [REDACTED]\nnext line\n".repeat(keys.len()));
    }

    #[test]
    fn native_session_scrubs_encoded_forms_in_say_and_end() {
        let session = Arc::new(Session::new(PathBuf::from("/tmp/native-scrub-test"), "example", "work", false, false));
        let native = NativeSession { session: session.clone(), forms: Mutex::new(vec!["a/b+c=secret123".to_owned()]) };
        native.say("url=a%2Fb%2Bc%3Dsecret123 b64=YS9iK2M9c2VjcmV0MTIz\n", OwnerStepParsed::default());
        native.end(OwnerStepSessionState::Failed, Some(1), Some("failed: a%2Fb%2Bc%3Dsecret123 / YS9iK2M9c2VjcmV0MTIz".to_owned()));
        let (chunks, error) = session.with(|shared| (shared.chunks.iter().map(|c| c.text.clone()).collect::<Vec<_>>(), shared.error.clone()));
        assert_eq!(chunks, vec!["url=[REDACTED] b64=[REDACTED]\n".to_owned()]);
        assert_eq!(error.as_deref(), Some("failed: [REDACTED] / [REDACTED]"));
    }
}
