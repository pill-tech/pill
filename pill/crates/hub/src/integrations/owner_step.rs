//! A live sign-in session (`architecture/integrations` §15.3): the owner's
//! `login` step started on the profile's machine and read while it runs,
//! so the sheet shows a device code or a QR that refreshes before the step
//! ends, and a "Stop waiting" ends the program's whole process group there.
//!
//! - `integration.owner_step_start`: the owner's alone; the manifest's
//!   own words planned as the one-shot step plans them
//!   ([`super::plan_owner_step_for`], [`super::plan_owner_step`]), under a
//!   session id the hub mints (`ostep_<ulid>`); only to a node that says
//!   [`pill_proto::integrations_exec::INTEGRATION_OWNER_STEP_STREAM_FEATURE`].
//! - `integration.owner_step_poll`: the owner who started it alone (any
//!   other member, or an id not known, is refused); what the machine read
//!   since `after_seq`, scrubbed there and checked again here
//!   ([`rescrub`]); a machine away ends it as `failed`, but for one that
//!   was just sent the sign-in's return ([`OwnerStepRegistry::still_to_say`]).
//! - `integration.owner_step_input`: the owner who started it alone; what
//!   the session asks for now (a phone number, a code, a password), checked
//!   ([`owner_step_input_check`]), handed to its machine and dropped: never
//!   kept, logged or said back, in an error or otherwise. A thread's tool
//!   never carries a password: what it is given stays in its transcript. A
//!   program that waits for the code its page showed him
//!   (`auth.login_stdin_code`) is given that one, as `code`, once
//!   ([`pasted_code`]): never through a thread either.
//! - `integration.owner_step_cancel`: the owner who started it alone; the
//!   session forgotten here, and its group ended there, best-effort.
//!
//! Where the program listens on its machine's loopback for the browser, its
//! return is caught on the member's own machine and handed to it once
//! ([`crate::oauth_capture::for_step`]), until the session is over. A return
//! that never got to it ends the session at its next poll, saying why
//! ([`Lost`]): the program would wait for one that comes no more.
//!
//! The hub keeps only which member started which session on which machine,
//! in memory ([`OwnerStepRegistry`], at most [`OWNER_STEP_REGISTRY_MOST`]):
//! never the record, never an event, never a log line, never what the step
//! printed, but for what the screen draws of one that listens for its return
//! ([`Shown`]). Every answer is `Applied` with no event.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use pill_proto::integrations_exec::{
    owner_step_code_check, owner_step_error_text, owner_step_input_check, owner_step_session_id_check, redact_output, strip_ansi, IntegrationOp, IntegrationResult, IntegrationRunSpec, OwnerStepCallback, OwnerStepChunk, OwnerStepParsed, OwnerStepPrompt, OwnerStepPromptKind, OwnerStepSessionState, RedactionPreset, SecretString,
    TelegramAuthMode, DEFAULT_PROFILE, OWNER_STEP_CANCEL_COMMAND, OWNER_STEP_INPUT_COMMAND, OWNER_STEP_POLL_COMMAND, OWNER_STEP_POLL_WAIT_MOST_MS, OWNER_STEP_RETAINED_MOST, OWNER_STEP_SESSION_MAX_MS, OWNER_STEP_START_COMMAND, PAIR_STEP_MS,
};
use pill_proto::{Actor, Applied, MemberId, NodeId, Output, Rejected, ThreadId};
use serde_json::Value;

use super::{kind, opt_text, owner_only, owner_target_in, plan_owner_step, plan_owner_step_for, profile_signed_in_again, signing_way, Entry, OwnerStep, ANSWER_GRACE};
use crate::way_in::WayIn;

/// The most live sign-in sessions the hub keeps track of at once.
pub const OWNER_STEP_REGISTRY_MOST: usize = 32;
/// How long a poll waits on its machine when the screen says nothing.
pub const OWNER_STEP_POLL_WAIT_DEFAULT_MS: u64 = 4_000;
/// How long a session no screen polls is kept track of: its machine ends
/// it after [`pill_proto::integrations_exec::OWNER_STEP_IDLE_EXPIRE_MS`], or, once a code is shown, as long
/// as the code works, never past a session's end; a minute more here.
const UNPOLLED_KEPT: Duration = Duration::from_millis(OWNER_STEP_SESSION_MAX_MS + 60_000);
/// How long a session is kept track of at most: its machine ends it after
/// [`OWNER_STEP_SESSION_MAX_MS`].
const SESSION_KEPT: Duration = Duration::from_millis(OWNER_STEP_SESSION_MAX_MS + 60_000);
/// How long a cancel waits for its machine to end the session's group.
const CANCEL_WAIT: Duration = Duration::from_secs(4);
/// How long an answer waits for its machine to take it: what comes of it is
/// the next poll's.
const INPUT_WAIT: Duration = Duration::from_secs(4);
/// How long the owner's pasted code may take to reach its session's program.
const CODE_WAIT: Duration = Duration::from_secs(10);
/// How long the machine has to say what came of a return it was sent: past
/// the longest it takes itself, a connection on each loopback, the request
/// and the answer. As long from its sending, a line that is down ends no
/// sign-in whose program has it ([`OwnerStepRegistry::still_to_say`]).
const ACK_WITHIN: Duration = Duration::from_secs(60);
/// How long a poll waits on, at most and at least, before it says a sign-in
/// goes on whose machine is away: the screen asks again at once.
const AWAY_PAUSE_MOST: Duration = Duration::from_secs(2);
const AWAY_PAUSE_LEAST: Duration = Duration::from_millis(500);
/// What a thread that would type a password is told.
const NO_PASSWORD_BY_A_THREAD: &str = "a password is never given through a thread, which keeps what it is given: call this sign-in off and ask the owner to sign in from Settings, Integrations";
/// The unknown or another's session, said the same way.
const NO_SESSION: &str = "that sign-in session is not running: start it again";

/// Why a return never got to the program that waits for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lost {
    /// Its machine was away as it came, never said what came of it, or says
    /// no sign-in waits for it there.
    NotReached,
    /// Nothing listened for it on its machine.
    NotListening,
    /// The program did not take it.
    Refused,
}

impl Lost {
    /// It, to the member: `on` is the machine's name. The hub's own words
    /// alone, so nothing of the return is ever in them.
    fn said(self, on: &str) -> String {
        match self {
            Lost::NotReached => format!("The sign-in came back, but did not reach {on}. Try again."),
            Lost::NotListening => format!("The sign-in came back, but its program on {on} was no longer waiting for it. Try again."),
            Lost::Refused => format!("The sign-in came back, but its program on {on} did not accept it. Try again."),
        }
    }
}

/// How the one return a session's program waits for stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handed {
    /// None came yet.
    No,
    /// Sent to its machine then, which has yet to say what came of it.
    Sent(Instant),
    /// Its program has it, as far as its machine says, and may be trading
    /// its code still: sent then.
    Taken(Instant),
    Lost(Lost),
}

/// What the screen draws of a session, as its last poll told it: said again
/// while its machine is away, as a poll that said none would clear the page
/// off the screen. Its `Debug` says nothing of it: the page's address holds
/// the sign-in's `state`.
#[derive(Clone, Default)]
struct Shown(OwnerStepParsed);

impl std::fmt::Debug for Shown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Shown(..)")
    }
}

/// One live session the hub started: whose, where, and what of its output
/// the hub scrubs again. Nothing it printed but [`Shown`].
#[derive(Clone, Debug)]
struct Kept {
    member: MemberId,
    /// The thread that started it for the owner (MCP tool parity Wave 1),
    /// or none for his own screen's: only that one polls or calls it off.
    by: Option<ThreadId>,
    node: NodeId,
    /// The integration it signs in to, by its catalog id.
    integration: String,
    /// The profile it signs in, by id: none for a connection's own sign-in
    /// (no profile named). A background check leaves a profile alone while
    /// one runs for it; once it ends in `Done`, any running MCP server
    /// sessions for `(integration, profile)` are ended so they pick up the
    /// fresh sign-in.
    profile: Option<String>,
    presets: Vec<RedactionPreset>,
    /// Its program waits for the owner's code (`auth.login_stdin_code`).
    accepts_stdin: bool,
    /// Where its program listens for the browser's return, and the order one
    /// is caught for it under ([`crate::oauth_capture::for_step`]).
    catching: Option<(OwnerStepCallback, String)>,
    /// The latest of its machine's answers (its `seq`) that said where.
    said_at: u64,
    /// Its return, once one came: no other is caught.
    handed: Handed,
    /// What its screen draws, once its program listened for a return: none
    /// of any other sign-in's.
    shown: Option<Shown>,
    created: Instant,
    seen: Instant,
}

/// The live sign-in sessions the hub started, by id: in memory alone,
/// bounded, never written.
#[derive(Debug, Default)]
pub struct OwnerStepRegistry {
    sessions: Mutex<HashMap<String, Kept>>,
}

impl OwnerStepRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kept>> {
        self.sessions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets go of every session its machine has ended by now for want of a
    /// poll or of time.
    fn sweep(&self) {
        self.sweep_at(Instant::now());
    }

    /// [`OwnerStepRegistry::sweep`] as it stands at `now`.
    fn sweep_at(&self, now: Instant) {
        self.lock().retain(|_, kept| now.saturating_duration_since(kept.seen) < UNPOLLED_KEPT && now.saturating_duration_since(kept.created) < SESSION_KEPT);
    }

    /// Keeps track of a new session: refused when too many are.
    fn add(&self, id: &str, kept: Kept) -> Result<(), Rejected> {
        self.sweep();
        let mut sessions = self.lock();
        if sessions.len() >= OWNER_STEP_REGISTRY_MOST {
            return Err(Rejected::Failed { error: format!("{OWNER_STEP_REGISTRY_MOST} sign-ins are waiting already: finish or stop one, then retry") });
        }
        sessions.insert(id.to_owned(), kept);
        Ok(())
    }

    /// The session `id`, where `member` started it: seen now. Any other
    /// member's, or one not known, is refused alike.
    fn bound(&self, id: &str, member: &MemberId, by: Option<&ThreadId>) -> Result<Kept, Rejected> {
        let mut sessions = self.lock();
        match sessions.get_mut(id) {
            Some(kept) if &kept.member == member && kept.by.as_ref() == by => {
                kept.seen = Instant::now();
                Ok(kept.clone())
            }
            _ => Err(Rejected::invalid(NO_SESSION)),
        }
    }

    fn remove(&self, id: &str) -> Option<Kept> {
        self.lock().remove(id)
    }

    /// The session `id`'s program listens at `callback`, as its machine's
    /// answer `seq` says: `open` has its return caught for, given whose it
    /// is, its machine and how long it has left, and says under which order.
    /// Done in one with noting it, so no other answer comes between. None,
    /// `open` never asked, where that is caught for already, one was handed
    /// over, a later answer was read first, or its machine takes none
    /// (`takes`). Where `open` has none, a later poll asks again.
    pub(crate) fn catch_at<T>(&self, id: &str, callback: &OwnerStepCallback, seq: u64, takes: impl Fn(&NodeId) -> bool, open: impl FnOnce(&MemberId, &NodeId, Duration) -> Option<(String, T)>) -> Option<T> {
        let mut sessions = self.lock();
        let kept = sessions.get_mut(id).filter(|kept| kept.handed == Handed::No && seq >= kept.said_at)?;
        kept.said_at = seq;
        if kept.catching.as_ref().is_some_and(|(caught, _)| caught == callback) || !takes(&kept.node) {
            return None;
        }
        let left = Duration::from_millis(OWNER_STEP_SESSION_MAX_MS).checked_sub(kept.created.elapsed())?;
        let (order, opened) = open(&kept.member, &kept.node, left)?;
        kept.catching = Some((callback.clone(), order));
        Some(opened)
    }

    /// Where the session `id`'s program listens, once, as the return `order`
    /// caught for it is handed over: none, and nothing used up, for an order
    /// that is not the one it waits for now. Where its machine takes none any
    /// more (`takes`), or went away since it was caught, that return is lost.
    /// A machine that does not say what comes of one (`acks`) is taken to
    /// have handed it on.
    pub(crate) fn hand_over(&self, id: &str, order: &str, takes: bool, acks: bool) -> Option<OwnerStepCallback> {
        let mut sessions = self.lock();
        let kept = sessions.get_mut(id).filter(|kept| kept.handed == Handed::No)?;
        if kept.catching.as_ref().is_some_and(|(_, waits)| waits != order) {
            return None;
        }
        let callback = kept.catching.take().map(|(callback, _)| callback).filter(|_| takes);
        let now = Instant::now();
        kept.handed = match callback {
            None => Handed::Lost(Lost::NotReached),
            Some(_) if acks => Handed::Sent(now),
            Some(_) => Handed::Taken(now),
        };
        callback
    }

    /// The return handed over for the session `id` found no line to go on.
    pub(crate) fn unsent(&self, id: &str) {
        if let Some(kept) = self.lock().get_mut(id) {
            kept.handed = Handed::Lost(Lost::NotReached);
        }
    }

    /// What came of the return handed over for the session `id`, as `node`,
    /// the machine it runs on alone, says: `lost`, or taken. Said late, once
    /// its line is back, it still counts; said again, it does not.
    pub(crate) fn delivered(&self, id: &str, node: &NodeId, lost: Option<Lost>) {
        let mut sessions = self.lock();
        let waits = |kept: &&mut Kept| &kept.node == node && matches!(kept.handed, Handed::Sent(_) | Handed::Lost(Lost::NotReached));
        if let Some(kept) = sessions.get_mut(id).filter(waits) {
            // One taken for lost has no time it was sent: this one's.
            let sent = if let Handed::Sent(at) = kept.handed { at } else { Instant::now() };
            kept.handed = lost.map_or(Handed::Taken(sent), Handed::Lost);
        }
    }

    /// Why the session `id`'s return never got to its program, where it did
    /// not: one its machine says nothing of in [`ACK_WITHIN`] is lost too.
    fn lost(&self, id: &str) -> Option<Lost> {
        match self.lock().get(id)?.handed {
            Handed::Lost(why) => Some(why),
            Handed::Sent(at) if at.elapsed() >= ACK_WITHIN => Some(Lost::NotReached),
            _ => None,
        }
    }

    /// How long the machine of the session `id` still has to say what came of
    /// the return it was sent ([`ACK_WITHIN`] of its sending in all), so a
    /// line that is down meanwhile ends nothing. One its program took counts
    /// too: it may answer the browser before it trades the code. None where
    /// it was sent none, one was lost, or its time is over.
    fn still_to_say(&self, id: &str) -> Option<Duration> {
        let (Handed::Sent(at) | Handed::Taken(at)) = self.lock().get(id)?.handed else { return None };
        ACK_WITHIN.checked_sub(at.elapsed()).filter(|left| !left.is_zero())
    }

    /// Its screen was told `parsed` of the session `id`. Kept only where its
    /// program listens for a return (`listens`), or did.
    fn told(&self, id: &str, parsed: &OwnerStepParsed, listens: bool) {
        if let Some(kept) = self.lock().get_mut(id).filter(|kept| listens || kept.shown.is_some()) {
            kept.shown = Some(Shown(parsed.clone()));
        }
    }

    /// What its screen draws of the session `id`.
    fn shown(&self, id: &str) -> OwnerStepParsed {
        self.lock().get(id).and_then(|kept| kept.shown.clone()).unwrap_or_default().0
    }

    /// `node` went away: the orders its sessions' returns were caught for
    /// under, no longer. A session it still runs as it is back is caught for
    /// again by its next poll, but for one whose return was sent already: a
    /// line that drops for a moment says nothing of a program that has it, so
    /// that stands until its machine says, or [`ACK_WITHIN`] is over.
    pub(crate) fn uncaught_on(&self, node: &NodeId) -> Vec<String> {
        let mut orders = Vec::new();
        for kept in self.lock().values_mut().filter(|kept| &kept.node == node) {
            orders.extend(kept.catching.take().map(|(_, order)| order));
        }
        orders
    }

    /// A session `member` started on `node`, for tests.
    #[cfg(test)]
    pub(crate) fn add_for_tests(&self, id: &str, member: &MemberId, node: &NodeId) {
        let now = Instant::now();
        let kept = Kept { member: member.clone(), by: None, node: node.clone(), integration: "github".into(), profile: None, presets: Vec::new(), accepts_stdin: false, catching: None, said_at: 0, handed: Handed::No, shown: None, created: now, seen: now };
        self.add(id, kept).unwrap();
    }

    /// Whether a live sign-in runs now for profile `id` (its sheet waits on
    /// a code or a QR): its background check waits for it to end.
    pub(crate) fn live_for(&self, id: &str) -> bool {
        self.sweep();
        self.lock().values().any(|kept| kept.profile.as_deref() == Some(id))
    }

    /// How many sessions it keeps track of: for tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.lock().len()
    }
}

/// The session `id` is over: forgotten, and its return caught for no longer.
fn let_go(way: &WayIn, id: &str) {
    if let Some((_, order)) = way.owner_steps.remove(id).and_then(|kept| kept.catching) {
        crate::oauth_capture::end_order(way, &order);
    }
}

/// A count argument (`after_seq`, `wait_ms`), or none.
fn opt_count(args: &Value, key: &str) -> Result<Option<u64>, Rejected> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or_else(|| Rejected::invalid(format!("`{key}` is a whole number"))),
    }
}

/// How a sign-in begins (`mode`), set on a run whose way in takes one: one
/// of the way's own, else its first. Refused for any other way in.
fn begin_with(entry: &Entry, provider: Option<&str>, mode: Option<&str>, run: &mut IntegrationRunSpec) -> Result<(), String> {
    let Some(mode) = mode else { return Ok(()) };
    let way = entry.manifest.way(provider).ok();
    let (Some(telegram), Some(auth)) = (way.and_then(|way| way.telegram_auth), run.telegram_auth.as_mut()) else {
        return Err(format!("{} signs in one way: leave `mode` out", entry.name()));
    };
    auth.mode = match mode {
        "qr" => TelegramAuthMode::Qr,
        "phone" => TelegramAuthMode::Phone,
        _ => return Err("`mode` is `qr` or `phone`".into()),
    };
    if !telegram.modes.contains(&auth.mode) {
        return Err(format!("{} does not sign in by `{mode}`", entry.name()));
    }
    Ok(())
}

/// The prompt an answer is for.
fn prompt_arg(args: &Value) -> Result<OwnerStepPromptKind, Rejected> {
    match args.get("kind").and_then(Value::as_str) {
        Some("phone") => Ok(OwnerStepPromptKind::Phone),
        Some("code") => Ok(OwnerStepPromptKind::Code),
        Some("password") => Ok(OwnerStepPromptKind::Password),
        _ => Err(Rejected::invalid("`kind` is `phone`, `code` or `password`")),
    }
}

/// The session a poll or a cancel names, checked.
fn session_arg(args: &Value) -> Result<String, Rejected> {
    let id = opt_text(args, "session_id")?.ok_or_else(|| Rejected::invalid("name the `session_id`"))?;
    owner_step_session_id_check(&id).map_err(Rejected::invalid)?;
    Ok(id)
}

/// What a machine read, checked again here before the screen gets it: its
/// escapes stripped, the integration's own output redaction run over it
/// (a card number never reaches a screen, whatever the machine did), held
/// to [`OWNER_STEP_RETAINED_MOST`] in all; and what was found in it checked
/// ([`OwnerStepParsed::checked`]: an address that is not `https` dropped).
/// Why it ended is held to one plain line ([`owner_step_error_text`]), with
/// the same redaction.
fn rescrub(chunks: Vec<OwnerStepChunk>, parsed: OwnerStepParsed, error: Option<String>, presets: &[RedactionPreset]) -> (Vec<OwnerStepChunk>, OwnerStepParsed, Option<String>) {
    let mut room = OWNER_STEP_RETAINED_MOST;
    let mut kept = Vec::with_capacity(chunks.len());
    // The newest are kept where there are too many.
    for mut chunk in chunks.into_iter().rev() {
        let clean = strip_ansi(&chunk.text);
        chunk.text = if presets.is_empty() { clean } else { redact_output(&clean, presets, false, false) };
        if chunk.text.len() > room {
            break;
        }
        room -= chunk.text.len();
        kept.push(chunk);
    }
    kept.reverse();
    let mut parsed = parsed.checked();
    if !presets.is_empty() {
        parsed.device_code = parsed.device_code.filter(|code| redact_output(code, presets, false, false) == *code);
    }
    let error = error.as_deref().and_then(owner_step_error_text).map(|why| if presets.is_empty() { why } else { redact_output(&why, presets, false, false) });
    (kept, parsed, error)
}

/// A prompt as a thread's poll hears it: with no hint. A cloud password's
/// hint is the owner's own and would stay in the thread's transcript, and a
/// thread never answers that prompt.
fn told_to_a_thread(prompt: OwnerStepPrompt) -> OwnerStepPrompt {
    OwnerStepPrompt { hint: None, ..prompt }
}

/// The code an owner pasted (`code`), checked: one plain word, at most
/// [`pill_proto::integrations_exec::OWNER_STEP_PASTED_CODE_MOST`] bytes and
/// never a flag. Never from a thread, which keeps what it is given; why not
/// never holds it.
fn pasted_code_arg(by: Option<&ThreadId>, args: &Value) -> Result<String, Rejected> {
    if by.is_some() {
        return Err(Rejected::invalid(super::PASTED_CODE_IS_THE_OWNERS));
    }
    let code = opt_text(args, "code")?.unwrap_or_default();
    owner_step_code_check(&code, true).map_err(Rejected::invalid)?;
    Ok(code)
}

/// `integration.owner_step_input` for a session whose program waits for the
/// code its sign-in page showed the owner ([`Kept::accepts_stdin`]): one
/// plain word, from his own screen alone, handed to its machine once and
/// dropped. Never kept, logged or said back.
async fn pasted_code(way: &WayIn, files: &crate::files::Files, kept: &Kept, by: Option<&ThreadId>, session_id: String, args: &Value) -> Result<Applied, Rejected> {
    let failed = |error: String| Rejected::Failed { error };
    let code = pasted_code_arg(by, args)?;
    let op = IntegrationOp::OwnerStepCode { session_id: session_id.clone(), code: SecretString::new(code.clone()) };
    let output = match files.integration(&kept.node, op, CODE_WAIT + ANSWER_GRACE).await {
        Ok(IntegrationResult::OwnerStepInputAccepted { session_id: taken }) if taken == session_id => Output::IntegrationOwnerStepInputAccepted { session_id },
        Ok(IntegrationResult::Refused { reason }) if !reason.contains(&code) => return Err(failed(reason)),
        Ok(IntegrationResult::Refused { .. }) => return Err(failed("the machine did not take that code: try again".into())),
        Ok(other) => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
        Err(why) => return Err(failed(why)),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

/// `integration.owner_step_start`, `.owner_step_poll`, `.owner_step_input`
/// and `.owner_step_cancel`: the owner's alone, never written.
pub(super) async fn command(way: &WayIn, actor: &Actor, name: &str, args: &Value) -> Result<Applied, Rejected> {
    command_by(way, actor, None, name, args).await
}

/// [`command`] for a session a thread runs for the owner (`by`), or his
/// own screen's (none): each polls and calls off only its own.
pub(super) async fn command_by(way: &WayIn, actor: &Actor, by: Option<&ThreadId>, name: &str, args: &Value) -> Result<Applied, Rejected> {
    owner_only(way, actor, name).await?;
    let Actor::Member { member } = actor else { return Err(Rejected::MembersOnly { command: name.to_owned() }) };
    let files = way.files().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    let failed = |error: String| Rejected::Failed { error };
    let output = match name {
        OWNER_STEP_START_COMMAND => {
            match opt_text(args, "step")?.as_deref() {
                None | Some("login") => {}
                _ => return Err(Rejected::invalid("a live sign-in runs `step: login` alone: a check or a sign-out runs as `integration.owner_step`")),
            }
            // With no profile named, a kept `default` profile's, as
            // `integration.owner_step` takes it; for a thread, only one it
            // sees ([`owner_target_in`]).
            let target = owner_target_in(way, args, by).await?;
            if let (Some(_), Some(given)) = (&target.row, opt_text(args, "provider")?) {
                let own = target.entry.provider_of(target.row.as_ref());
                if own != Some(given.as_str()) {
                    return Err(Rejected::invalid(format!(
                        "that profile signs in {}: it signs in again under the profile's own way in",
                        own.map_or_else(|| "no way chosen yet".to_owned(), |own| format!("with `{own}`, not `{given}`"))
                    )));
                }
            }
            // The way in it signs in with, as the plan below reads it: whether
            // its page gives a code to paste back, and how the program takes
            // it. A machine that takes none is said to be out of date now,
            // before anything runs, never once the owner is back with one.
            let named = opt_text(args, "provider")?;
            let auth_way = signing_way(&target.entry, target.row.as_ref(), named.as_deref());
            let accepts_stdin = auth_way.as_ref().is_some_and(|auth_way| auth_way.login_stdin_code);
            if auth_way.as_ref().is_some_and(|auth_way| auth_way.pastes_code()) {
                // Looked at again here: a `default` profile kept since the
                // thread's call was weighed may sign in so.
                if by.is_some() {
                    return Err(Rejected::invalid(super::PASTED_CODE_IS_THE_OWNERS));
                }
                if let Some(why) = files.owner_step_input_missing(&target.node) {
                    return Err(failed(why));
                }
            }
            let mut run = match &target.row {
                Some(row) => plan_owner_step_for(&target.entry, Some(row), OwnerStep::Login),
                None => plan_owner_step(&target.entry, DEFAULT_PROFILE, named.as_deref(), OwnerStep::Login),
            }
            .map_err(Rejected::invalid)?;
            let provider = if target.row.is_some() { target.entry.provider_of(target.row.as_ref()) } else { named.as_deref() };
            super::way_offered(way.offers_feature(super::IN_APP_LOGIN), &target.entry, provider).map_err(Rejected::invalid)?;
            begin_with(&target.entry, provider, opt_text(args, "mode")?.as_deref(), &mut run).map_err(Rejected::invalid)?;
            let presets = run.output_redaction.as_ref().map(|rule| rule.presets.clone()).unwrap_or_default();
            let session_id = format!("ostep_{}", way.fresh_ulid()).to_lowercase();
            let now = Instant::now();
            way.owner_steps.add(&session_id, Kept { member: member.clone(), by: by.cloned(), node: target.node.clone(), integration: target.entry.id.clone(), profile: target.row.as_ref().map(|row| row.id.to_string()), presets, accepts_stdin, catching: None, said_at: 0, handed: Handed::No, shown: None, created: now, seen: now })?;
            let op = IntegrationOp::OwnerStepStart { session_id: session_id.clone(), run, step: OwnerStep::Login, timeout_ms: OWNER_STEP_SESSION_MAX_MS, stdin_pipe: accepts_stdin };
            match files.integration_planned(&target.node, &target.planned, op, Duration::from_millis(PAIR_STEP_MS) + ANSWER_GRACE).await {
                Ok(IntegrationResult::OwnerStepStarted { session_id: started }) if started == session_id => Output::IntegrationOwnerStepStarted { session_id },
                Ok(IntegrationResult::Refused { reason }) => {
                    let_go(way, &session_id);
                    return Err(failed(reason));
                }
                Ok(other) => {
                    let_go(way, &session_id);
                    return Err(failed(format!("the machine answered something else: {}", kind(&other))));
                }
                Err(why) => {
                    let_go(way, &session_id);
                    return Err(failed(why));
                }
            }
        }
        OWNER_STEP_POLL_COMMAND => {
            let session_id = session_arg(args)?;
            let after_seq = opt_count(args, "after_seq")?.unwrap_or(0);
            let wait_ms = opt_count(args, "wait_ms")?.unwrap_or(OWNER_STEP_POLL_WAIT_DEFAULT_MS).min(OWNER_STEP_POLL_WAIT_MOST_MS);
            let kept = way.owner_steps.bound(&session_id, member, by)?;
            let op = IntegrationOp::OwnerStepPoll { session_id: session_id.clone(), after_seq, wait_ms };
            let ended = |error: String| Output::IntegrationOwnerStepEvents { session_id: session_id.clone(), state: OwnerStepSessionState::Failed, seq: after_seq, chunks: Vec::new(), parsed: Box::default(), exit_code: None, error: Some(error) };
            match files.integration_checked(&kept.node, op, Duration::from_millis(wait_ms) + ANSWER_GRACE).await {
                Ok(IntegrationResult::OwnerStepEvents { session_id: polled, state, seq, chunks, parsed, exit_code, error }) if polled == session_id => {
                    // Its return never got to its program, which waits on for
                    // it: over, and ended there, so nothing of it is in the
                    // way of a new one. One that ended by itself says how.
                    let lost = way.owner_steps.lost(&session_id).filter(|_| !state.is_terminal());
                    let state = if lost.is_some() { OwnerStepSessionState::Failed } else { state };
                    if state.is_terminal() {
                        let_go(way, &session_id);
                    }
                    if lost.is_some() {
                        let op = IntegrationOp::OwnerStepCancel { session_id: session_id.clone() };
                        let _ = files.integration(&kept.node, op, CANCEL_WAIT + ANSWER_GRACE).await;
                    }
                    // Signed in, as another account perhaps: what its
                    // server's sessions hold is of before.
                    if state == OwnerStepSessionState::Done {
                        if let Some(profile) = kept.profile.as_deref().and_then(|id| id.parse().ok()) {
                            profile_signed_in_again(way, &kept.integration, &profile);
                        }
                    }
                    let (chunks, mut parsed, error) = rescrub(chunks, parsed, error, &kept.presets);
                    let error = lost.map(|lost| lost.said(&files.name_of(&kept.node))).or(error);
                    // The hub's own: no screen or thread is told it.
                    let callback = parsed.callback.take().filter(|_| !state.is_terminal());
                    if by.is_some() {
                        parsed.prompt = parsed.prompt.map(told_to_a_thread);
                    }
                    way.owner_steps.told(&session_id, &parsed, callback.is_some());
                    if let Some(callback) = callback {
                        crate::oauth_capture::for_step(way, &session_id, &callback, seq).await;
                    }
                    Output::IntegrationOwnerStepEvents { session_id, state, seq, chunks, parsed: Box::new(parsed), exit_code, error }
                }
                // Its machine does not run it any more (it restarted), or
                // answered otherwise: it ended, as failed.
                Ok(IntegrationResult::Refused { reason }) => {
                    let_go(way, &session_id);
                    ended(reason)
                }
                Ok(other) => {
                    let_go(way, &session_id);
                    ended(format!("the machine answered something else: {}", kind(&other)))
                }
                // Its machine is away, or silent. Sent the sign-in's return a
                // moment ago, its program has it and goes on: so does the
                // sign-in, until that machine is back or its time to say is
                // over. Any other ends, as failed.
                Err(why) => match way.owner_steps.still_to_say(&session_id).filter(|_| why.is_transport()) {
                    Some(left) => {
                        let parsed = way.owner_steps.shown(&session_id);
                        tokio::time::sleep(Duration::from_millis(wait_ms).clamp(AWAY_PAUSE_LEAST, AWAY_PAUSE_MOST).min(left)).await;
                        Output::IntegrationOwnerStepEvents { session_id, state: OwnerStepSessionState::Running, seq: after_seq, chunks: Vec::new(), parsed: Box::new(parsed), exit_code: None, error: None }
                    }
                    None => {
                        // A return that never got there says more than that
                        // its machine is away.
                        let lost = way.owner_steps.lost(&session_id).map(|lost| lost.said(&files.name_of(&kept.node)));
                        let_go(way, &session_id);
                        ended(lost.unwrap_or_else(|| why.into_message()))
                    }
                },
            }
        }
        OWNER_STEP_INPUT_COMMAND => {
            let session_id = session_arg(args)?;
            let kept = way.owner_steps.bound(&session_id, member, by)?;
            // The session says which it waits for: a program's own sign-in
            // takes the one code its page showed, any other what it asked.
            if kept.accepts_stdin {
                return pasted_code(way, files, &kept, by, session_id, args).await;
            }
            if args.get("code").is_some_and(|code| !code.is_null()) {
                return Err(Rejected::invalid("that sign-in takes no code from its page: give what it asks for as `kind` and `value`"));
            }
            let asked = prompt_arg(args)?;
            // As it was typed: a password's own spaces are kept.
            let value = args.get("value").and_then(Value::as_str).ok_or_else(|| Rejected::invalid("`value` is text"))?;
            if by.is_some() && asked == OwnerStepPromptKind::Password {
                return Err(Rejected::invalid(NO_PASSWORD_BY_A_THREAD));
            }
            owner_step_input_check(asked, value).map_err(Rejected::invalid)?;
            let op = IntegrationOp::OwnerStepInput { session_id: session_id.clone(), kind: asked, value: SecretString::new(value) };
            match files.integration(&kept.node, op, INPUT_WAIT + ANSWER_GRACE).await {
                Ok(IntegrationResult::OwnerStepInputAccepted { session_id: taken }) if taken == session_id => Output::IntegrationOwnerStepInputAccepted { session_id },
                // The session goes on, or its next poll says how it ended:
                // it is never let go here. No machine's words hold what was
                // typed.
                Ok(IntegrationResult::Refused { reason }) if !reason.contains(value) => return Err(failed(reason)),
                Ok(IntegrationResult::Refused { .. }) => return Err(failed("the machine did not take that answer: try again".into())),
                Ok(other) => return Err(failed(format!("the machine answered something else: {}", kind(&other)))),
                Err(why) => return Err(failed(why)),
            }
        }
        OWNER_STEP_CANCEL_COMMAND => {
            let session_id = session_arg(args)?;
            let kept = way.owner_steps.bound(&session_id, member, by)?;
            let_go(way, &session_id);
            let op = IntegrationOp::OwnerStepCancel { session_id: session_id.clone() };
            let cancelled = matches!(files.integration(&kept.node, op, CANCEL_WAIT + ANSWER_GRACE).await, Ok(IntegrationResult::OwnerStepCancelled { cancelled: true, .. }));
            Output::IntegrationOwnerStepCancelled { session_id, cancelled }
        }
        other => return Err(Rejected::invalid(format!("`{other}` is not a live sign-in's command"))),
    };
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output, replayed: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::integrations_exec::{OwnerStepStream, CARD_REDACTED};
    use serde_json::json;

    const OWNER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5F01";
    const OTHER: &str = "mem_01ARZ3NDEKTSV4RRFFQ69G5F02";

    fn kept(member: &str) -> Kept {
        let now = Instant::now();
        Kept { member: member.parse().unwrap(), by: None, node: "nod_01ARZ3NDEKTSV4RRFFQ69G5FAW".parse().unwrap(), integration: "github".into(), profile: None, presets: Vec::new(), accepts_stdin: false, catching: None, said_at: 0, handed: Handed::No, shown: None, created: now, seen: now }
    }

    #[test]
    fn a_pasted_code_is_checked_and_never_taken_from_a_thread() {
        const CODE: &str = "4/0AbCd-EfGh_zz9PluralZAlpha";
        let thread: ThreadId = "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap();
        assert_eq!(pasted_code_arg(None, &json!({ "code": CODE })).unwrap(), CODE);
        let refused = pasted_code_arg(Some(&thread), &json!({ "code": CODE })).unwrap_err().to_string();
        assert!(refused.contains(super::super::PASTED_CODE_IS_THE_OWNERS) && !refused.contains(CODE), "{refused}");
        for bad in [json!({}), json!({ "code": "" }), json!({ "code": "two words" }), json!({ "code": "-flag" }), json!({ "code": "x".repeat(4097) }), json!({ "kind": "code", "value": CODE })] {
            let why = pasted_code_arg(None, &bad).unwrap_err().to_string();
            assert!(!why.contains("two words") && !why.contains("-flag") && !why.contains(CODE), "{why}");
        }
    }

    #[test]
    fn a_session_is_its_starters_alone_and_the_registry_is_bounded() {
        let registry = OwnerStepRegistry::default();
        registry.add("ostep_a", kept(OWNER)).unwrap();
        assert!(registry.bound("ostep_a", &OWNER.parse::<MemberId>().unwrap(), None).is_ok());
        // A thread never polls the owner's own screen's session.
        let thread: ThreadId = "thr_01M9MYSZ810B9B9QGWMNZF7PY7".parse().unwrap();
        assert!(registry.bound("ostep_a", &OWNER.parse::<MemberId>().unwrap(), Some(&thread)).is_err());
        let other = registry.bound("ostep_a", &OTHER.parse::<MemberId>().unwrap(), None).unwrap_err().to_string();
        let unknown = registry.bound("ostep_b", &OWNER.parse::<MemberId>().unwrap(), None).unwrap_err().to_string();
        assert_eq!(other, unknown, "another's session reads as one not known");
        registry.remove("ostep_a");
        for n in 0..OWNER_STEP_REGISTRY_MOST {
            registry.add(&format!("ostep_{n}"), kept(OWNER)).unwrap();
        }
        assert!(registry.add("ostep_more", kept(OWNER)).is_err());
        assert_eq!(registry.len(), OWNER_STEP_REGISTRY_MOST);
        // Ones their machine has ended for want of a poll are let go: kept
        // just under the time, never past it.
        let fresh = Instant::now();
        registry.sweep_at(fresh + UNPOLLED_KEPT - Duration::from_secs(5));
        assert_eq!(registry.len(), OWNER_STEP_REGISTRY_MOST, "polled within the time: kept");
        registry.sweep_at(fresh + UNPOLLED_KEPT + Duration::from_secs(1));
        assert_eq!(registry.len(), 0, "unpolled past it: let go");
        registry.add("ostep_more", kept(OWNER)).unwrap();
        assert!(registry.bound("ostep_0", &OWNER.parse::<MemberId>().unwrap(), None).is_err());
    }

    /// Where a session's program listens is caught for once and handed over
    /// once, on its own machine, and let go with it.
    #[test]
    fn a_sessions_return_is_caught_for_once_and_handed_over_once() {
        let registry = OwnerStepRegistry::default();
        let node = kept(OWNER).node;
        let elsewhere: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap();
        let at = |state: &str| OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/cb".into(), state: state.into() };
        let catch = |id: &str, state: &str, seq: u64, order: &str| registry.catch_at(id, &at(state), seq, |_| true, |member, on, left| {
            assert!(member.as_str() == OWNER && on == &node && left <= Duration::from_millis(OWNER_STEP_SESSION_MAX_MS));
            Some((order.to_owned(), ()))
        });
        registry.add("ostep_a", kept(OWNER)).unwrap();
        assert!(registry.catch_at("ostep_a", &at("s"), 1, |_| false, |_, _, _| Some((String::new(), ()))).is_none(), "its machine takes none");
        assert!(catch("ostep_b", "s", 1, "1").is_none());
        assert!(catch("ostep_a", "s", 1, "1").is_some());
        assert!(catch("ostep_a", "s", 2, "2").is_none(), "each poll says it again");
        assert!(catch("ostep_a", "s2", 3, "3").is_some(), "it asked anew");
        // Its machine away: caught for again once it is back.
        assert!(registry.uncaught_on(&elsewhere).is_empty());
        assert_eq!(registry.uncaught_on(&node), ["3"]);
        assert!(catch("ostep_a", "s2", 3, "5").is_some());
        assert!(registry.hand_over("ostep_a", "4", true, true).is_none() && registry.hand_over("ostep_b", "5", true, true).is_none());
        assert_eq!(registry.lost("ostep_a"), None, "nothing used up");
        assert_eq!(registry.hand_over("ostep_a", "5", true, true), Some(at("s2")));
        assert!(registry.hand_over("ostep_a", "5", true, true).is_none(), "once");
        assert!(catch("ostep_a", "s3", 9, "6").is_none(), "and none after it");
        // One with no time left.
        let Some(created) = Instant::now().checked_sub(Duration::from_millis(OWNER_STEP_SESSION_MAX_MS + 1)) else { return };
        registry.add("ostep_c", Kept { created, ..kept(OWNER) }).unwrap();
        assert!(catch("ostep_c", "s", 1, "7").is_none());
    }

    /// What became of a return handed over: its own machine's word alone, no
    /// line to send it on, or no word in time. None lost is waited on.
    #[test]
    fn a_return_that_never_got_to_its_program_is_known_to_be_lost() {
        let node = kept(OWNER).node;
        let elsewhere: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap();
        let at = OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/cb".into(), state: "s".into() };
        let caught = || {
            let registry = OwnerStepRegistry::default();
            registry.add("ostep_a", kept(OWNER)).unwrap();
            registry.catch_at("ostep_a", &at, 1, |_| true, |_, _, _| Some(("1".to_owned(), ()))).unwrap();
            registry
        };
        let sent = |acks: bool| {
            let registry = caught();
            assert!(registry.hand_over("ostep_a", "1", true, acks).is_some());
            assert_eq!(registry.lost("ostep_a"), None);
            registry
        };

        let registry = sent(true);
        registry.delivered("ostep_a", &elsewhere, Some(Lost::Refused));
        registry.delivered("ostep_b", &node, Some(Lost::Refused));
        assert_eq!(registry.lost("ostep_a"), None, "another machine's word, or of another sign-in");
        registry.delivered("ostep_a", &node, Some(Lost::NotListening));
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotListening));
        registry.delivered("ostep_a", &node, None);
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotListening), "said once");

        let registry = sent(true);
        registry.delivered("ostep_a", &node, None);
        registry.uncaught_on(&node);
        assert_eq!(registry.lost("ostep_a"), None, "taken: its machine may go");

        // Never sent: its line was gone. Lost at once, however long is left.
        let registry = sent(true);
        registry.unsent("ostep_a");
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotReached));
        registry.uncaught_on(&node);
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotReached), "its machine going after changes nothing");
        registry.unsent("ostep_b");
        assert_eq!(registry.lost("ostep_b"), None, "one not known");

        // Away as its return came, before or after that was noted.
        let registry = caught();
        assert!(registry.hand_over("ostep_a", "1", false, true).is_none());
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotReached));
        let registry = caught();
        registry.uncaught_on(&node);
        assert!(registry.hand_over("ostep_a", "1", true, true).is_none());
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotReached));

        // A machine from before, which says nothing of it.
        let registry = sent(false);
        registry.uncaught_on(&node);
        assert_eq!(registry.lost("ostep_a"), None);
    }

    /// The machine's line drops for a moment as its program trades the code:
    /// the sign-in goes on, and what its machine says once it is back stands.
    /// One that never comes back is lost once its time to say is over.
    #[test]
    fn a_line_that_drops_after_a_return_was_sent_does_not_lose_it() {
        let node = kept(OWNER).node;
        let elsewhere: NodeId = "nod_01ARZ3NDEKTSV4RRFFQ69G5FAX".parse().unwrap();
        let at = OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/cb".into(), state: "s".into() };
        let sent_at = |registry: &OwnerStepRegistry| match registry.lock()["ostep_a"].handed {
            Handed::Sent(at) => Some(at),
            _ => None,
        };
        let dropped = || {
            let registry = OwnerStepRegistry::default();
            registry.add("ostep_a", kept(OWNER)).unwrap();
            registry.catch_at("ostep_a", &at, 1, |_| true, |_, _, _| Some(("1".to_owned(), ()))).unwrap();
            assert!(registry.hand_over("ostep_a", "1", true, true).is_some());
            let sent = sent_at(&registry);
            assert!(sent.is_some());
            // Its order went as it was handed over: none is left to call off.
            assert!(registry.uncaught_on(&elsewhere).is_empty() && registry.uncaught_on(&node).is_empty());
            assert_eq!(registry.lost("ostep_a"), None, "a moment away is not a return lost");
            assert_eq!(sent_at(&registry), sent, "nor does it have longer to say");
            let caught = registry.catch_at("ostep_a", &at, 2, |_| true, |_, _, _| Some(("2".to_owned(), ())));
            assert!(caught.is_none(), "nor is another caught for");
            registry
        };

        // Back, it says: taken, or why not. Said once.
        for (said, stands) in [(None, None), (Some(Lost::Refused), Some(Lost::Refused)), (Some(Lost::NotListening), Some(Lost::NotListening))] {
            let registry = dropped();
            registry.delivered("ostep_a", &elsewhere, Some(Lost::NotReached));
            assert_eq!(registry.lost("ostep_a"), None, "another machine's word");
            registry.delivered("ostep_a", &node, said);
            assert_eq!(registry.lost("ostep_a"), stands);
            assert_eq!(sent_at(&registry), None, "said: no longer waited on");
            registry.uncaught_on(&node);
            assert_eq!(registry.lost("ostep_a"), stands, "its line dropping again changes nothing");
        }

        // Away for good, or back and silent: lost once its time is over, never before.
        let Some(over) = Instant::now().checked_sub(ACK_WITHIN) else { return };
        let registry = dropped();
        let sent = |at: Instant| registry.lock().get_mut("ostep_a").unwrap().handed = Handed::Sent(at);
        sent(over + Duration::from_secs(30));
        registry.uncaught_on(&node);
        assert_eq!(registry.lost("ostep_a"), None, "within its time");
        sent(over);
        registry.uncaught_on(&node);
        assert_eq!(registry.lost("ostep_a"), Some(Lost::NotReached));
    }

    /// A machine away is waited for only once it was sent the return, taken
    /// by its program or not yet, and only for the time it has from then.
    #[test]
    fn a_machine_away_is_waited_for_only_while_it_has_a_return_to_answer_for() {
        let node = kept(OWNER).node;
        let at = OwnerStepCallback { host: "localhost".into(), port: 8085, path: "/cb".into(), state: "s".into() };
        let sent = |acks: bool| {
            let registry = OwnerStepRegistry::default();
            registry.add("ostep_a", kept(OWNER)).unwrap();
            registry.catch_at("ostep_a", &at, 1, |_| true, |_, _, _| Some(("1".to_owned(), ()))).unwrap();
            assert_eq!(registry.still_to_say("ostep_a"), None, "caught for, none sent: it ends");
            registry.hand_over("ostep_a", "1", true, acks).unwrap();
            registry
        };
        let handed = |registry: &OwnerStepRegistry| registry.lock()["ostep_a"].handed;

        let registry = sent(true);
        registry.uncaught_on(&node);
        assert!(registry.still_to_say("ostep_a").is_some_and(|left| left <= ACK_WITHIN));
        assert_eq!(registry.still_to_say("ostep_b"), None, "one not known");

        // Taken: its program may be trading the code still. It has no longer
        // for it than from when it was sent.
        let Handed::Sent(at) = handed(&registry) else { panic!("{registry:?}") };
        registry.delivered("ostep_a", &node, None);
        assert_eq!(handed(&registry), Handed::Taken(at));
        registry.uncaught_on(&node);
        assert!(registry.still_to_say("ostep_a").is_some_and(|left| left <= ACK_WITHIN));
        // Refused, or never sent: over.
        for lose in [|r: &OwnerStepRegistry, n: &NodeId| r.delivered("ostep_a", n, Some(Lost::Refused)), |r: &OwnerStepRegistry, _: &NodeId| r.unsent("ostep_a")] {
            let registry = sent(true);
            lose(&registry, &node);
            assert_eq!(registry.still_to_say("ostep_a"), None);
        }
        // A machine that says nothing of a return is taken to have it.
        assert!(sent(false).still_to_say("ostep_a").is_some());

        let Some(over) = Instant::now().checked_sub(ACK_WITHIN) else { return };
        for (handed, lost) in [(Handed::Sent(over), Some(Lost::NotReached)), (Handed::Taken(over), None)] {
            let registry = sent(true);
            registry.lock().get_mut("ostep_a").unwrap().handed = handed;
            assert_eq!(registry.still_to_say("ostep_a"), None, "its time is over");
            assert_eq!(registry.lost("ostep_a"), lost, "one taken is never lost");
        }
    }

    /// What a screen draws is kept for a sign-in that listens for its return
    /// alone, as last told, and never said in a log.
    #[test]
    fn what_a_screen_draws_is_kept_only_of_a_sign_in_that_listens() {
        let registry = OwnerStepRegistry::default();
        registry.add("ostep_a", kept(OWNER)).unwrap();
        let page = |state: &str| OwnerStepParsed { verification_uri: Some(format!("https://auth.example.com/authorize?state={state}")), ..OwnerStepParsed::default() };
        registry.told("ostep_a", &page("one"), false);
        assert_eq!(registry.shown("ostep_a"), OwnerStepParsed::default());
        registry.told("ostep_a", &page("two"), true);
        assert_eq!(registry.shown("ostep_a"), page("two"));
        registry.told("ostep_a", &page("three"), false);
        assert_eq!(registry.shown("ostep_a"), page("three"), "as last told");
        assert!(!format!("{registry:?}").contains("three"));
        registry.remove("ostep_a");
        assert_eq!(registry.shown("ostep_a"), OwnerStepParsed::default(), "gone with it");
    }

    /// `itm_01MA7KBN3MNKNZXSTJW38FBPSA` (P2-2): a background check leaves a
    /// profile alone while a live sign-in runs for it, and only that one.
    #[test]
    fn a_live_sign_in_is_known_by_the_profile_it_signs_in() {
        let registry = OwnerStepRegistry::default();
        assert!(!registry.live_for("ipf_a"));
        registry.add("ostep_a", Kept { profile: Some("ipf_a".into()), ..kept(OWNER) }).unwrap();
        registry.add("ostep_none", kept(OWNER)).unwrap();
        assert!(registry.live_for("ipf_a"));
        assert!(!registry.live_for("ipf_b"), "another profile's check is not held up");
        registry.remove("ostep_a");
        assert!(!registry.live_for("ipf_a"), "ended: checked again");
    }

    /// `mode` is a Telegram way's own, one of its manifest's, and refused
    /// for a pasted session string and for any other integration.
    #[test]
    fn a_sign_in_begins_only_as_its_way_in_offers() {
        let catalog = super::super::tests::bundled();
        let telegram = catalog.get("telegram").unwrap();
        let planned = |provider: &str| plan_owner_step(telegram, DEFAULT_PROFILE, Some(provider), OwnerStep::Login);
        let mut run = planned("telegram_login").unwrap();
        assert_eq!(run.telegram_auth.unwrap().mode, TelegramAuthMode::Qr, "a QR unless told");
        begin_with(telegram, Some("telegram_login"), None, &mut run).unwrap();
        assert_eq!(run.telegram_auth.unwrap().mode, TelegramAuthMode::Qr);
        begin_with(telegram, Some("telegram_login"), Some("phone"), &mut run).unwrap();
        assert_eq!(run.telegram_auth.unwrap().mode, TelegramAuthMode::Phone);
        assert!(begin_with(telegram, Some("telegram_login"), Some("sms"), &mut run).unwrap_err().contains("`qr` or `phone`"));
        assert!(planned("session_string").is_err(), "a pasted session string has no sign-in to run");
        let github = catalog.get("github").unwrap();
        let mut run = plan_owner_step(github, DEFAULT_PROFILE, None, OwnerStep::Login).unwrap();
        assert!(begin_with(github, None, Some("qr"), &mut run).unwrap_err().contains("leave `mode` out"));
        assert!(run.telegram_auth.is_none());
        let mut one = telegram.clone();
        one.manifest.auth.providers[0].telegram_auth.as_mut().unwrap().modes = vec![TelegramAuthMode::Phone];
        let mut run = plan_owner_step(&one, DEFAULT_PROFILE, Some("telegram_login"), OwnerStep::Login).unwrap();
        assert_eq!(run.telegram_auth.unwrap().mode, TelegramAuthMode::Phone, "the way's first");
        assert!(begin_with(&one, Some("telegram_login"), Some("qr"), &mut run).unwrap_err().contains("does not sign in by `qr`"));
    }

    #[test]
    fn a_prompt_reaches_the_screen_cleaned() {
        use pill_proto::integrations_exec::OwnerStepPrompt;
        let prompt = OwnerStepPrompt { kind: OwnerStepPromptKind::Password, seq: 3, hint: Some("\u{1b}[1mmy dog\u{202e}\r\n".into()), delivery: None, error: Some("x".repeat(9_000)) };
        let (_, parsed, _) = rescrub(Vec::new(), OwnerStepParsed { qr_data: Some("tg://login?token=AQIDBAUGBwg".into()), prompt: Some(prompt), ..OwnerStepParsed::default() }, None, &[]);
        assert_eq!(parsed.qr_data, None);
        let prompt = parsed.prompt.unwrap();
        assert_eq!((prompt.seq, prompt.hint.as_deref()), (3, Some("my dog")));
        let to_a_thread = told_to_a_thread(prompt.clone());
        assert_eq!((to_a_thread.hint.as_deref(), &to_a_thread.error, to_a_thread.seq), (None, &prompt.error, 3), "a thread is never told the hint");
        assert!(prompt.error.unwrap().chars().count() <= pill_proto::integrations_exec::OWNER_STEP_PROMPT_TEXT_MOST);
        assert!(prompt_arg(&serde_json::json!({ "kind": "code" })).is_ok() && prompt_arg(&serde_json::json!({ "kind": "session" })).is_err() && prompt_arg(&serde_json::json!({})).is_err());
    }

    #[test]
    fn what_a_machine_read_is_checked_again_on_the_hub() {
        let chunks = vec![
            OwnerStepChunk { seq: 1, stream: OwnerStepStream::Stdout, text: "\u{1b}[1mcard 4242 4242 4242 4242\u{1b}[0m\n".into() },
            OwnerStepChunk { seq: 2, stream: OwnerStepStream::Stderr, text: "ok\n".into() },
        ];
        let parsed = OwnerStepParsed { device_code: Some("WXYZ-1234".into()), verification_uri: Some("javascript:alert(1)".into()), ..OwnerStepParsed::default() };
        let why = Some("\u{1b}[31mno:\u{202e} card\r\n4242 4242 4242 4242\u{1b}[0m\u{0}".to_owned());
        let (chunks, parsed, why) = rescrub(chunks, parsed, why, &[RedactionPreset::PaymentCard]);
        let why = why.unwrap();
        assert!(why.starts_with("no: card") && why.contains(CARD_REDACTED) && !why.contains("4242") && !why.contains(|c: char| c.is_control() || c == '\u{202e}'), "why it ended is cleaned too: {why:?}");
        assert_eq!(rescrub(Vec::new(), OwnerStepParsed::default(), Some("\u{1b}[0m \n".into()), &[]).2, None);
        assert_eq!(rescrub(Vec::new(), OwnerStepParsed::default(), Some("x".repeat(9_000)), &[]).2.unwrap().len(), pill_proto::integrations_exec::OWNER_STEP_ERROR_TEXT_MOST);
        assert_eq!(chunks[0].text, format!("card {CARD_REDACTED}\n"));
        assert_eq!(chunks[1].text, "ok\n");
        assert_eq!(parsed.device_code.as_deref(), Some("WXYZ-1234"));
        assert_eq!(parsed.verification_uri, None, "never an address that is not https");
        let many: Vec<OwnerStepChunk> = (1..=40).map(|seq| OwnerStepChunk { seq, stream: OwnerStepStream::Stdout, text: "x".repeat(4096) }).collect();
        let (kept, ..) = rescrub(many, OwnerStepParsed::default(), None, &[]);
        assert!(kept.iter().map(|c| c.text.len()).sum::<usize>() <= OWNER_STEP_RETAINED_MOST);
        assert_eq!(kept.last().unwrap().seq, 40, "the newest are kept");
    }
}
