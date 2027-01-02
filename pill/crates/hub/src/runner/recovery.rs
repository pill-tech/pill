//! HC-R2: a thread taken up again by itself, silently, after its harness
//! crashed under it (C4: a `SIGKILL`, an out-of-memory kill, an unexpected
//! exit) or its hub, node or host restarted in the middle of a turn (C6).
//!
//! Nobody is asked and nobody has to say "continue": the thread is told
//! [`crate::config::RECOVERY_PICKUP_PROMPT`] as the hub's own system message
//! (`Actor::Hub`, read as `MessageFrom::System`), never as a member's.
//!
//! A turn a member stopped is never taken up again
//! ([`Runner::is_user_stopped`]), and a thread that crashes again and again
//! without getting anywhere stops being taken up after
//! [`Config::max_crash_resumes`] in a row ([`crash_step`]): progress (words
//! or actions of its harness's own) resets the count.

use super::*;
use crate::sandbox_git::{NOT_ON_ITS_FORGE, PROFILE_KEEPS_NONE, PROFILE_NOT_GIVEN, PROFILE_OF_NO_SITE, PROFILE_READ_ONLY, UNSEEDABLE_REPO};
use crate::sandbox_links::{AFTER_PROVIDER, AROUND_PROVIDER, NO_PROVIDER_COULD};
use crate::transcripts::PendingRecovery;
use pill_proto::rows::{Outcome, OutcomeState};
use pill_proto::Rank;

/// Words of an unplanned end of a harness's process, lowercase, anywhere in
/// the error: what a harness says when its process exited or was killed
/// under it.
const CRASH_SAID: &[&str] = &["exited unexpectedly", "killed by signal", "stream ended without done"];

/// Words of an unplanned end, lowercase, read only in the error's first
/// line (the harness's own headline): common enough in what an agent or a
/// tool writes that elsewhere they say nothing of the harness.
const CRASH_LEADING: &[&str] = &[
    "exit code 137",
    "exit status 137",
    "exit code 139",
    "exit status 139",
    "exit code 134",
    "exit status 134",
    "sigkill",
    "sigsegv",
    "sigabrt",
    "sigbus",
    "segmentation fault",
    "core dumped",
    "out of memory",
    "process exited",
    "unexpected eof",
    "broken pipe",
    "connection reset",
];

/// What no fresh process changes, lowercase, though it is said beside a
/// crash: a harness that is not there or cannot start, a configuration or
/// model refused, a stop someone asked for.
const NOT_A_CRASH: &[&str] = &[
    "command not found",
    "no such file or directory",
    "enoent",
    "failed to spawn",
    "could not be started",
    "not installed",
    "invalid config",
    "invalid configuration",
    "invalid model",
    "unknown model",
    "model not found",
    "interrupted by the user",
    "was stopped",
    "stopped by",
    "cancelled",
    "canceled",
];

/// What a node says when a thread's Isolated VM cannot run its harness until
/// someone sets the machine up otherwise (a guest image too old, the VM's
/// network off, a harness the VM does not have, a machine that runs none, no
/// credential its proxy can carry), lowercase, anywhere in the error:
/// `pill-node vm-exec` says it and exits, and its engine wraps that as a
/// harness that `exited unexpectedly`. A fresh process is refused the same
/// way. Never the words such a refusal ends in (`never runs on this machine
/// itself`): a proxy that did not start says them too, and the next may. The
/// node reads by the same words (`pill-node`'s `process::VM_REFUSED`).
const VM_REFUSED: &[&str] = &[
    "its guest image is older",
    "update the guest image on this machine",
    "isolated vm's network is off",
    "not installed in the thread's isolated vm",
    "cannot run an isolated vm",
    "holds no model credential",
    "the vm's proxy cannot carry",
];

/// Whether an error's first line (`first`, lowercase) is the harness's word
/// that its process wedged on a prompt sent right after a cancel and was
/// retired for it (zeron-harness's `post_cancel_stall_error`: `Antigravity
/// didn't respond for 1 min after cancelling the earlier turn.`). The wedge
/// is that process's own, never the provider's nor the session's, so a
/// fresh one takes the turn up as after a crash. Never a turn silence
/// (`…, so the turn was ended.`), which its engine counts against the
/// session itself.
fn post_cancel_stall(first: &str) -> bool {
    first.split_once("didn't respond for ").is_some_and(|(_, after)| after.trim_end().ends_with(" after cancelling the earlier turn."))
}

/// Whether `word` stands in `text` as a word of its own (no letter or digit
/// on either side): `oom` in `oom-killed`, never in `room`.
fn has_word(text: &str, word: &str) -> bool {
    let alnum = |c: char| c.is_ascii_alphanumeric();
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(alnum) && !after.is_some_and(alnum)
    })
}

/// Whether a failed turn's error says its harness's process ended under it
/// unplanned (C4): it exited unexpectedly, was killed by a signal (an
/// out-of-memory kill among them), crashed, its stream to the node was cut,
/// or it wedged on a prompt sent right after a cancel and was retired
/// ([`post_cancel_stall`]). Never a usage, rate or quota limit ([`retryable`], held and waited
/// out instead), a refused sign-in, an account Google wants verified
/// ([`crate::grant_broker::validation_required`]: Antigravity exits on it
/// mid-prompt, and says so beside why), an MCP server that failed to start, a
/// context the provider rejects, a harness that is not there, an Isolated VM
/// that cannot run it as the machine is set up ([`VM_REFUSED`]), a
/// configuration or model refused, or a stop someone asked for. A reply
/// stream answered with an HTTP failure is read by its status line alone
/// ([`stream_chunk_headline`]).
pub(crate) fn is_unplanned_crash(error: &str) -> bool {
    let error = stream_chunk_headline(error).unwrap_or(error);
    if crate::grant_broker::validation_required(error) {
        return false;
    }
    let error = error.to_lowercase();
    if error.trim().is_empty() || is_context_poison_or_refusal(&error) || VM_REFUSED.iter().any(|said| error.contains(said)) {
        return false;
    }
    let first = error.lines().next().unwrap_or_default();
    if mcp_init_failure(first) || retryable(&error) || signin_refused(&error) {
        return false;
    }
    if NOT_A_CRASH.iter().any(|said| first.contains(said)) {
        return false;
    }
    CRASH_SAID.iter().any(|said| error.contains(said)) || CRASH_LEADING.iter().any(|said| first.contains(said)) || has_word(first, "oom") || post_cancel_stall(first)
}

/// Whether an unplanned end ([`is_unplanned_crash`]) says, in words, that
/// the machine ran out of memory: `out of memory`, `oom-kill`, `oomkill`,
/// or `oom` as a word of its own. A plain `SIGKILL` (signal 9, exit 137)
/// with nothing saying why is no such word ([`is_sigkill_crash`]).
pub(crate) fn is_oom_crash(error: &str) -> bool {
    let error = error.to_lowercase();
    ["out of memory", "oom-kill", "oomkill"].iter().any(|said| error.contains(said)) || has_word(&error, "oom")
}

/// Whether an unplanned end ([`is_unplanned_crash`]) was a plain `SIGKILL`
/// (signal 9, exit 137). Its node lets idle warm sessions go before the
/// thread is taken up again, in case it was the kernel's out-of-memory
/// killer, but nothing here says it was.
pub(crate) fn is_sigkill_crash(error: &str) -> bool {
    let error = error.to_lowercase();
    ["signal 9", "exit code 137", "exit status 137", "sigkill"].iter().any(|said| error.contains(said))
}

/// What the hub's log adds to a crash's line (C4): out of memory only when
/// the error said so ([`is_oom_crash`]); a plain `SIGKILL` says only that.
pub(crate) fn crash_kill_said(error: &str) -> &'static str {
    if is_oom_crash(error) {
        " (out of memory: its node lets idle sessions go first)"
    } else if is_sigkill_crash(error) {
        " (killed by SIGKILL: its node lets idle sessions go first)"
    } else {
        ""
    }
}

/// How long a carry-on handed before its node went, its node back without
/// it ([`Runner::back_without`]), is watched before it is handed again
/// ([`Runner::on_ghost_check`]): the short grace a watch past its wait has
/// ([`overdue_ghost_grace_ms`]), never more than a node is given to say
/// again what it holds ([`WORD_SETTLE`]), so what it ran while the hub was
/// away (its start, its end, sent after its welcome) is read first. 5 s
/// with a 120 s ghost-turn wait (Track C, HC-R2 C6).
pub(super) fn back_grace_ms(ghost_ms: u64) -> u64 {
    overdue_ghost_grace_ms(ghost_ms).min(u64::try_from(WORD_SETTLE.as_millis()).unwrap_or(u64::MAX))
}

/// [`Runner::back_without`] as a rule: the node said what is live on the
/// connection it has now (`said_on` is `connection`), the thread was not
/// among it, and nothing was handed it for the thread on that connection.
pub(super) fn came_back_without(said_on: u64, connection: u64, live: bool, handed_here: bool) -> bool {
    said_on == connection && !live && !handed_here
}

/// How long the `attempt`th crash in a row with no progress waits before
/// its thread is taken up again: `base` doubled for each one after the
/// first, never past `most`.
pub(super) fn crash_wait(attempt: u8, base: Duration, most: Duration) -> Duration {
    let doubled = base.saturating_mul(1u32 << u32::from(attempt.saturating_sub(1)).min(16));
    doubled.min(most.max(base))
}

/// What a crash (or a boot mid-turn) at piece `seq` makes of a thread's
/// count ([`KeptResume`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CrashStep {
    /// Taken up again, kept so: its count now and where it was counted.
    Resume(KeptResume),
    /// Its crashes are spent: not taken up again.
    Spent(KeptResume),
}

/// The limits of the crash-loop guard ([`crash_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CrashLimits {
    /// Crashes in a row with no progress between them.
    pub in_a_row: u8,
    /// Pickups of one chain of turns in all, progress or not.
    pub in_all: u8,
}

/// The crash-loop guard: a crash at piece `seq` of a thread kept as `kept`,
/// whose newest progress (its harness's own words, or an action it
/// completed: [`progress_in`]) is at `progress`, at `now`. Progress past
/// the last counted ([`KeptResume::progress_seq`]) resets the count in a
/// row, so a long task that crashes now and then is never left for a
/// person while it gets somewhere; past `limits.in_a_row` crashes in a row
/// with none, or `limits.in_all` pickups of the chain whatever it did, it
/// is spent.
///
/// `marks_end`: the thread is run again from the end at `seq` the way a
/// passing provider fault is (B69), so `seq` is kept as that end
/// ([`KeptResume::seq`]) and a reconcile knows it ends nothing; what an
/// earlier end was run again for ([`KeptResume::kind`]) is not this one's,
/// and goes. A cut, a
/// node back without its turn or a turn ended while its node was away is
/// taken up through its own paths, and leaves it as it was.
pub(super) fn crash_step(kept: Option<KeptResume>, seq: u64, progress: Option<u64>, limits: CrashLimits, now: u64, marks_end: bool) -> CrashStep {
    let mut next = kept.unwrap_or_default();
    if let Some(at) = progress.filter(|at| *at > next.progress_seq) {
        next.crash_count = 0;
        next.progress_seq = at;
    }
    if next.crash_count >= limits.in_a_row || next.total_crashes >= limits.in_all {
        return CrashStep::Spent(next);
    }
    next.crash_count += 1;
    next.total_crashes = next.total_crashes.saturating_add(1);
    if marks_end {
        next.seq = seq;
        next.kind = None;
    }
    next.last_crash_at = now;
    CrashStep::Resume(next)
}

/// The newest piece of progress among `pieces` strictly between `after`
/// and `before`: words of its harness's own (never words taken back, nor
/// the provider error it ended on, streamed as its reply, nor agy's lost
/// harness process with its stderr below,
/// [`super::lifecycle::lost_connection_streamed`]) or an action it
/// completed (`ActionState::Done`). Never thinking, an action still
/// running or failed (the call it crashed in is closed failed), the
/// messages it was handed, nor a turn's marks. `None` when there is none.
pub(super) fn progress_in(pieces: &[wire::EntryFrame], after: u64, before: u64, error: Option<&str>) -> Option<u64> {
    use pill_proto::transcript::{ActionState, EntryBody};
    let streamed = error.and_then(streamed_error).map(str::trim);
    let read = || pieces.iter().filter(|piece| piece.seq > after && piece.seq < before && !piece.retract && piece.turn.is_none());
    // Its words in all, as they may have come in several pieces.
    let lost = error.is_some_and(|error| {
        let words: String = read().filter_map(|piece| if let Some(EntryBody::Text { text }) = &piece.entry { Some(text.as_str()) } else { None }).collect();
        super::lifecycle::lost_connection_streamed(error, &words)
    });
    read()
        .filter(|piece| match &piece.entry {
            Some(EntryBody::Text { text }) => !lost && !text.trim().is_empty() && Some(text.trim()) != streamed,
            Some(EntryBody::Action { state: ActionState::Done, .. }) => true,
            _ => false,
        })
        .map(|piece| piece.seq)
        .max()
}

/// The end the hub's carry-on `id` was made from (`again-{seq}`,
/// [`Runner::cut_as`]). `None` for any other message run ahead of the queue
/// (a held turn's `again-retry-`, a steer's `again-steer-`).
pub(super) fn carry_on_end(id: &str) -> Option<u64> {
    id.strip_prefix(AGAIN)?.parse().ok()
}

/// Whether a turn a node began by itself at piece `seq` takes the place of a
/// pickup made from the end at `from`: it began after that end. One cut as
/// its node came back is anchored at the next piece to be written
/// ([`Runner::settle`]), which that start may be, so the same piece counts;
/// an earlier start, replayed, is the cut turn's own and takes no one's
/// place. A wait with no end known is any new start's.
pub(super) fn start_supersedes_pickup(from: Option<u64>, seq: u64) -> bool {
    from.is_none_or(|from| from <= seq)
}

/// Whether the newest turn `view` shows is still to be settled: open on its
/// node, or ended there with that end not accounted for yet.
pub(super) fn turn_unsettled(view: &ThreadView) -> bool {
    view.turn_open || view.ended_seq > view.told_seq
}

/// Whether the pickup kept on disk (`pending`, held) is one a turn its node
/// began by itself overtook, still to be taken up ([`Runner::recall_overtaken`]):
/// a start its node shows came after its end, it is the record's running
/// turn's or its last one's, and nothing was handed for either since.
pub(super) fn recalls_overtaken(row: &Thread, view: &ThreadView, pending: &PendingRecovery) -> bool {
    let last = row.last_turn.as_ref().map(|last| &last.turn);
    let its = |turn: Option<&pill_proto::TurnId>| turn.is_some_and(|turn| turn.as_str() == pending.turn);
    let handed = sent_parts(&view.sent).0.is_some_and(|sent| sent == pending.turn) || sent_for_turn(&view.sent, row.turn.as_ref());
    !matches!(row.state, ThreadState::Archived | ThreadState::Parked) && (its(row.turn.as_ref()) || its(last)) && start_supersedes_pickup(Some(pending.seq), view.started_seq) && !handed
}

/// A thread to take up again, with what orders it ([`recovery_order`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RecoveryRank {
    pub thread: ThreadId,
    /// The best (lowest) rank of the open outcomes it is linked to.
    pub rank: Option<Rank>,
    /// A member's message waits in its queue.
    pub member_waiting: bool,
}

/// Threads to take up again in Ranked Outcomes order: the lowest open
/// outcome rank first, a thread a member waits on first within a rank,
/// threads under no ranked outcome after every ranked one, and the
/// thread's id last, so the order is the same however it is asked.
pub(super) fn recovery_order(mut threads: Vec<RecoveryRank>) -> Vec<ThreadId> {
    threads.sort_by(|a, b| {
        (a.rank.is_none(), &a.rank, !a.member_waiting, a.thread.as_str()).cmp(&(b.rank.is_none(), &b.rank, !b.member_waiting, b.thread.as_str()))
    });
    threads.into_iter().map(|ranked| ranked.thread).collect()
}

/// The error of the end its node shows that a reconcile takes up again as
/// a crash of its harness ([`is_unplanned_crash`], HC-R2 C4, its end come
/// while the hub was away), on the terms of [`unhandled_transient_end`]:
/// only the running turn's own end, never one told already or one a
/// passing provider fault or a file its provider could not decode
/// ([`file_decode_refusal`]) runs again, nor a blocked reply's
/// ([`content_blocked`]).
pub(super) fn unhandled_crash_end<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>) -> Option<&'a str> {
    unhandled_end_where(view, turn, last_turn, |error| !transient_resume(error) && !file_decode_refusal(error) && !content_blocked(error) && is_unplanned_crash(error))
}

/// Whether the end its node shows is the running turn's own, cut under it
/// (`TurnEnd::Cut`: its engine or node went down, nobody asked) while the
/// hub was away, and never taken up (HC-R2 C6). A stop
/// (`TurnEnd::Stopped`) is `Interrupted` too, and never this; nor is an
/// end of a turn the hub cut itself (`cut_seq`), nor one with no `how`
/// kept (a store from before HC-R2), which ends as it did.
pub(super) fn unhandled_cut_end(view: &ThreadView, turn: Option<&pill_proto::TurnId>) -> bool {
    let this_turn = sent_parts(&view.sent).0.is_some_and(|sent| turn.is_some_and(|turn| turn.to_string() == sent));
    !view.turn_open
        && view.ended_seq > view.told_seq
        && view.outcome == Some(TurnOutcome::Interrupted)
        && view.ended_how == Some(wire::TurnEnd::Cut)
        && view.cut_seq == 0
        && !view.resumed.is_some_and(|kept| kept.seq == view.ended_seq)
        && this_turn
}

/// The hub's own message that takes a thread up again: `Actor::Hub`, so
/// its node and its list read it as the hub's system message.
pub(super) fn recovery_message(id: String, text: String, at: Millis) -> QueuedMessage {
    QueuedMessage { id, text, by: Actor::Hub, at, via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false }
}

/// A turn the record ended before its node began it, at a member's word
/// (`thread.interrupt` of a thread waiting for room): the end's reason.
const INTERRUPTED_BEFORE_START: &str = "interrupted before it started";

/// The most pieces read to tell a crashed turn's progress: a turn that
/// wrote more since its last count made some.
const PROGRESS_READ_MOST: u64 = 4_000;

/// Carry-ons an earlier hub wrote by default, before
/// [`crate::config::RECOVERY_PICKUP_PROMPT`]: a carry-on kept in a queue
/// or on disk from then is still told apart as the hub's (HC-R2 FU M3).
const LEGACY_CARRY_ONS: &[&str] = &["Continue where you left off."];

/// What follows the hub's carry-on that `text` starts with (one of
/// `prompts`, [`Runner::carry_ons`], or one an earlier hub wrote,
/// [`LEGACY_CARRY_ONS`]), trimmed: empty for a bare carry-on, someone's
/// words for one they were folded into. `None` when it starts with none of
/// them: not the hub's carry-on.
///
/// Every carry-on is stripped, never only the first (M3): one folded into
/// another (a cut of a turn whose carry-on was not handed yet) leaves no
/// hub words behind in what is kept, wherever it stands between them. The
/// longest is tried first, so a shorter one a longer one starts with (an
/// older default) never leaves the rest of the longer as someone's words.
/// What a carry-on says of the asks its cut withdrew
/// ([`is_withdrawn_asks_paragraph`]), and of the jobs its thread still has
/// going ([`is_active_jobs_paragraph`]), is the hub's too: never kept.
pub(super) fn hub_prompt_rest(text: &str, prompts: &[String]) -> Option<String> {
    let prompts: Vec<&str> = prompts.iter().map(String::as_str).collect();
    hub_prompt_rest_for(text, &prompts, true)
}

/// [`hub_prompt_rest`] of `prompts`, and of [`LEGACY_CARRY_ONS`] too only
/// with `include_legacy`: what follows the hub's words `text` starts with,
/// `None` when it starts with none of them.
pub(super) fn hub_prompt_rest_for(text: &str, prompts: &[&str], include_legacy: bool) -> Option<String> {
    let known = known_carry_ons(prompts, include_legacy);
    let breaks = |c: char| c == '\n' || c == '\r';
    let mut rest = text.trim_start();
    let mut found = false;
    while let Some(after) = known.iter().find_map(|prompt| rest.strip_prefix(prompt)) {
        found = true;
        // The rest of the prompt's line and the blank lines after it; the
        // next line's indentation is someone's.
        let line = after.trim_start_matches([' ', '\t']);
        rest = if line.is_empty() || line.starts_with(breaks) { line.trim_start_matches(breaks) } else { line };
    }
    if !found {
        return None;
    }
    // Told apart on their trimmed words, kept as written: someone's
    // indentation and blank lines stay theirs (Minor 3).
    let words: Vec<&str> = rest.split("\n\n").filter(|said| !known.contains(&said.trim()) && !is_withdrawn_asks_paragraph(said) && !is_active_jobs_paragraph(said)).collect();
    Some(words.join("\n\n").trim_matches(breaks).trim_end().to_owned())
}

/// `rest` ([`hub_prompt_rest`]) in two: what else it says, and its
/// paragraphs that only tell of claims taken
/// ([`pill_record::tells_claim_revoked`]). Either is empty with none.
pub(super) fn claims_told_apart(rest: &str) -> (String, String) {
    let (told, words): (Vec<&str>, Vec<&str>) = rest.split("\n\n").partition(|said| pill_record::tells_claim_revoked(said));
    (words.join("\n\n"), told.join("\n\n"))
}

/// `rest` ([`hub_prompt_rest`]) with none of `words`, each a paragraph of it
/// told only for a turn ([`Steered::turn_words`]), taken out once for each:
/// the same words told durably as well stay.
pub(super) fn without_turn_words(rest: &str, words: &[String]) -> String {
    let mut words: Vec<&str> = words.iter().map(|word| word.trim()).collect();
    let taken = |said: &&str| match words.iter().position(|word| *word == said.trim()) {
        Some(at) => {
            words.swap_remove(at);
            false
        }
        None => true,
    };
    rest.split("\n\n").filter(taken).collect::<Vec<_>>().join("\n\n")
}

/// The hub's words a message may start with: `prompts`, trimmed, and
/// [`LEGACY_CARRY_ONS`] too only with `include_legacy`; the longest first,
/// never an empty one.
fn known_carry_ons<'a>(prompts: &[&'a str], include_legacy: bool) -> Vec<&'a str> {
    let legacy: &[&str] = if include_legacy { LEGACY_CARRY_ONS } else { &[] };
    let mut known: Vec<&str> = prompts.iter().map(|prompt| prompt.trim()).chain(legacy.iter().copied()).filter(|prompt| !prompt.is_empty()).collect();
    known.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    known.dedup();
    known
}

/// Where the hub's carry-on that `text` starts with ends in it, as
/// [`hub_prompt_rest`] tells it: `None` when it starts with none of them.
pub(super) fn leading_carry_on(text: &str, prompts: &[String]) -> Option<usize> {
    let prompts: Vec<&str> = prompts.iter().map(String::as_str).collect();
    let said = text.trim_start();
    let prompt = known_carry_ons(&prompts, true).into_iter().find(|prompt| said.starts_with(prompt))?;
    Some(text.len() - said.len() + prompt.len())
}

/// `kept`, a carry-on kept on disk, with `words` for the hub's prompt it
/// starts with ([`leading_carry_on`]) and all that follows it as it was: as
/// it is when it starts with none of `prompts` (one set otherwise since), so
/// nothing it says is lost.
pub(super) fn led_by(words: &str, kept: &str, prompts: &[String]) -> String {
    match leading_carry_on(kept, prompts) {
        Some(end) => format!("{words}{}", &kept[end..]),
        None => kept.to_owned(),
    }
}

/// The hub's carry-ons, as `config` says them ([`Runner::carry_ons`]): what
/// a cut, a crash or a restart's pickup, a passing provider fault, a
/// refused sign-in, a file its provider could not decode
/// ([`FILE_DECODE_AGAIN`]), a blocked reply ([`CONTENT_BLOCKED_AGAIN`]), a
/// turn never answered ([`SILENCE_AGAIN`]), Pill's gateway relay or its
/// sign-in away ([`GATEWAY_RELAY_AGAIN`], [`GATEWAY_AUTH_AGAIN`]), a lease
/// moved off ([`LEASE_ROTATED_AGAIN`]) or lapsed on its node
/// ([`LEASE_EXPIRED_AGAIN`]) and an MCP server that failed to start
/// ([`MCP_INIT_AGAIN`]) are told.
pub(crate) fn carry_ons_of(config: &crate::config::Config) -> [String; 11] {
    [
        config.carry_on.clone(),
        config.transient_again.clone(),
        config.signin_again.clone(),
        FILE_DECODE_AGAIN.to_owned(),
        CONTENT_BLOCKED_AGAIN.to_owned(),
        SILENCE_AGAIN.to_owned(),
        GATEWAY_RELAY_AGAIN.to_owned(),
        GATEWAY_AUTH_AGAIN.to_owned(),
        LEASE_ROTATED_AGAIN.to_owned(),
        LEASE_EXPIRED_AGAIN.to_owned(),
        MCP_INIT_AGAIN.to_owned(),
    ]
}

/// Whether `message` is the hub's carry-on ([`hub_prompt_rest`]), with
/// someone's words folded into it or not.
pub(super) fn is_hub_carry_on(message: &QueuedMessage, prompts: &[String]) -> bool {
    matches!(message.by, Actor::Hub) && hub_prompt_rest(&message.text, prompts).is_some()
}

/// Whether `head` still waits in `queued` as the hub's carry-on holding
/// someone's words ([`hub_prompt_rest`] not empty): what
/// [`Runner::forget_pickup`] leaves where it was when the record refused
/// to queue those words again on their own (or the thread was archived
/// meanwhile), until they are ([`Runner::kept_hold`]). A stop never takes
/// such a head off the queue (B69 FU3).
pub(super) fn put_back_holds_words(queued: &[QueuedMessage], head: &str, prompts: &[String]) -> bool {
    queued.iter().find(|message| message.id == head).is_some_and(|message| matches!(message.by, Actor::Hub) && hub_prompt_rest(&message.text, prompts).is_some_and(|rest| !rest.is_empty()))
}

/// Whether a stop leaves `head` where it is in the queue, as read
/// (`queued`): while it holds someone's words ([`put_back_holds_words`]).
/// Not read (`None`: the store failed), nobody can say what it holds: it
/// stays only where a hold is kept on disk (`kept`,
/// [`Runner::kept_hold`]), which never lets it run by itself. With none it
/// goes, as a member's own message put back does: left, it would run again
/// after the stop.
pub(super) fn stop_spares_head(queued: Option<&[QueuedMessage]>, head: &str, prompts: &[String], kept: bool) -> bool {
    queued.map_or(kept, |queued| put_back_holds_words(queued, head, prompts))
}

/// Whether a `thread.message_queued` tells only of a released message's
/// file, fetched and opened since (`hub.assistant_attached`): as a message
/// of its own, or onto its message, still waiting.
fn file_came(event: &Event) -> bool {
    event.detail["opened_file"].as_bool() == Some(true)
}

/// Whose words were folded into a carry-on (M1), as the one sender kept of
/// them: the first of `folded`'s senders who is a person ([`is_person`]),
/// whoever wrote before them, for a person's words are never fenced away;
/// else the first who is not the hub.
pub(super) fn sender_of(folded: &Folded) -> Option<Actor> {
    let person = folded.senders.iter().find(|by| is_person(by));
    person.or_else(|| folded.senders.iter().find(|by| !matches!(by, Actor::Hub))).cloned()
}

/// Why a message parked for its cloud sandbox was let go past its time to
/// live ([`Runner::unstarted_expired`]): its turn's failure, as told.
pub(super) const UNSTARTED_EXPIRED: &str = "its sandbox stayed away too long";

/// Why a turn cut as its machine went away, its pickup kept or parked for
/// that machine, was given up past its time to live ([`Runner::expired`],
/// [`Runner::expire_parked`]): its turn's failure, as told, and the note's
/// words.
pub(super) const PICKUP_EXPIRED: &str = "its machine stayed away too long";

/// Words of a sandbox start refused for good, lowercase: no try again
/// changes them (a key, a bill, what was asked, the image, the provider or
/// the thread put away). Read before [`SANDBOX_START_TRANSIENT`].
const SANDBOX_START_PERMANENT: &[&str] = &[
    "unauthorized",
    "unauthenticated",
    "forbidden",
    "invalid api key",
    "invalid_api_key",
    "authentication",
    "payment required",
    "insufficient credits",
    "billing",
    "printed its secret",
    "leaked",
    "invalid_input",
    "bad_args",
    "unsupported",
    "not_found",
    "no such image",
    "invalid image",
    "size_refused",
    "disabled",
    // A sandbox paused until it is resumed (E2B's), never a provider its
    // operator paused for a while ([`crate::sandboxes::is_provider_paused_text`]).
    "sandbox_paused",
    "too old",
    "cannot run",
    "this hub runs no thread",
    "runs no thread in its sandboxes",
    "none of its sandbox providers",
    "was archived",
    // Its provider has not the base the thread named, and started another:
    // the same next time, each try a sandbox made and destroyed.
    crate::sandbox_links::WRONG_BASE,
    "no longer a thread's",
    "being removed",
    "being destroyed",
    "sealed",
    // A plugin that broke its own contract (`endpoint` and `create`
    // answers checked by the hub): it says the same next time.
    "did not answer in json",
    "did not say the address is private",
    "gave no https:// address",
    "as the address's header",
];

/// What Git says where a repository asks for a sign-in and it has none to
/// give (its prompts are off, as the hub runs it), lowercase: never
/// [`SANDBOX_START_PERMANENT`]'s `disabled`. Why it had none is what the
/// seeding's note says ([`seed_token_note`]).
const GIT_ASKED_FOR_SIGN_IN: &str = "terminal prompts disabled";

/// What comes before a seeding's note of why it had no token
/// (`crate::sandbox_git`), lowercase. The note ends at its `)`.
const SEED_NOTE: &str = "its clone failed (";

/// How what Git says starts, lowercase: what comes after a seeding's note
/// and its `): `.
const GIT_SAYS: &[&str] = &["fatal:", "remote:", "error:", "warning:"];

/// Words of a seeding's note that no token came for now, lowercase: the
/// machine whose CLI (or profile) holds it away, as one reconnecting after
/// the hub or it restarted is, about to restart or stopping
/// ([`pill_proto::integrations_exec::RESTARTING_REFUSED`],
/// [`pill_proto::integrations_exec::STOPPING_REFUSED`]), or not answering in
/// time; or the hub's own record not read just then.
const SEED_TOKEN_PASSING: &[&str] = &[
    "is offline",
    " is away",
    crate::files::MACHINE_WENT_AWAY,
    crate::files::MACHINE_DID_NOT_ANSWER,
    "there was no time left to ask",
    "timed out while retrieving a token",
    "so this never ran; retry once it is back",
    "whether that profile was removed could not be read",
];

/// Words of a seeding's note that no token comes until someone changes
/// something, lowercase. Read before [`SEED_TOKEN_PASSING`].
const SEED_TOKEN_REFUSED: &[&str] = &[
    "is revoked",
    "is not a paired machine",
    "is not signed in",
    "is signed in to",
    "too old to hand over",
    "cannot hand over its sign-in",
    "gave no usable token",
    "does not reach this project",
    "is not given to this project",
    "no token is kept for",
    "the token kept for",
    "keeps no git sign-in",
    "from before forge profiles' git tokens",
    "gave something that is not a token for",
    "answered something else when asked for",
    "cannot ask a git cli for a token",
];

/// Words of a seeding's note of a CLI (or a forge profile's) that failed to
/// give its token, lowercase: for now or for good as what it wrote says
/// ([`crate::git::is_transient_cli_error`]).
const SEED_TOKEN_FAILED: &[&str] = &["cannot sign in to", "could not give a token for", "gave no token for"];

/// HTTP statuses of a sandbox start refused for good, as words of their own
/// ([`has_status`]).
const SANDBOX_START_PERMANENT_STATUS: &[&str] = &["400", "401", "402", "403", "404", "422"];

/// Words of a sandbox start that failed for now, lowercase: a provider or
/// sandbox not reached or slow to answer, the network between, an upstream
/// that is down, full or rate limited. Tried again, it may well start.
const SANDBOX_START_TRANSIENT: &[&str] = &[
    "could not be reached",
    // A provider's own server (`home-sandboxd`) not reached over TCP.
    "did not accept a connection",
    "did not answer within",
    "did not answer in time",
    "no answer within",
    "did not run within",
    "timeout",
    "timed out",
    "is being made ready",
    // A sandbox server reached whose handshake stalled or broke, as
    // `crate::nodes` says it: a server busy waking, or the network
    // between. Its first frame not a hello is not among them.
    crate::nodes::SANDBOX_LINK_ENDED_BEFORE_WELCOME,
    crate::nodes::SANDBOX_NO_HELLO,
    crate::nodes::SANDBOX_LINK_BROKE_BEFORE_WELCOME,
    crate::nodes::SANDBOX_TOOK_NO_WELCOME,
    // A dial that took too long (`crate::sandbox_links`).
    "did not finish within",
    "did not open its websocket within",
    "unexpected end of file",
    "lost the sandbox before it ran",
    "network:",
    "error sending request",
    "connection reset",
    "connection refused",
    "connection closed",
    "broken pipe",
    "unexpected eof",
    "dns error",
    "failed to lookup address",
    "failed to download",
    "download failed",
    "bad gateway",
    "service unavailable",
    "gateway timeout",
    "temporarily unavailable",
    "overloaded",
    "at capacity",
    "has no room to wake",
    "is busy and cannot wake",
    "rate_limit",
    "rate limit",
    "too many requests",
    // A plugin's own codes for the same, as its error is said
    // (`<code>: <message>`, [`crate::sandboxes::BUSY_CODES`],
    // [`crate::sandboxes::VM_CAPACITY_CODES`]).
    "unavailable:",
    "busy:",
    "capacity_exhausted",
    "no_capacity",
    "insufficient_capacity",
    "no_ready_machine",
    "out of capacity",
    // Stopped again, by no member, as it was woken.
    crate::sandbox_links::STOPPED_WHILE_REACHED,
    // A stop under way that outlasted the wake asked for: it wakes once
    // stopped. Never `sandbox_paused`, which waits for someone.
    "sandbox_stopping",
    // boat.dev's `409 (sandbox_busy)`: another resume, or an update, holds
    // the machine, and lets it go with no one's help. Said in boat.dev's
    // words, so no `busy:` above. That code alone, never a `409` as such:
    // others are refused for good.
    "sandbox_busy",
    // A push of pill-node into the sandbox (a sandbox upgraded in place as
    // a release rolls out) that found no turn behind its provider's others
    // in time, or found that provider's pushes paused for a while
    // ([`crate::sandbox_bin::PushLimiter`]): passes as they drain.
    crate::sandbox_bin::PUSH_NO_TURN,
    crate::sandbox_bin::PUSH_BREAKER_SAID,
    // A script in the sandbox cut off by a signal (its provider paused or
    // its sandbox stopped under it): `SIGHUP`, `SIGINT`, `SIGKILL`,
    // `SIGPIPE`, `SIGTERM`, or one its exit does not say
    // (`crate::sandbox_bin`). Never a crash's (134, 139).
    "it exited 129",
    "it exited 130",
    "it exited 137",
    "it exited 141",
    "it exited 143",
    "it was ended by a signal",
    // One its plugin stopped past its time (`crate::sandbox_bin`): its
    // words, and its exit where they are not said.
    "the command ran past",
    "it exited 124",
];

/// HTTP statuses of a sandbox start that failed for now, as words of their
/// own ([`has_status`]).
const SANDBOX_START_TRANSIENT_STATUS: &[&str] = &["429", "500", "502", "503", "504"];

/// Units a count of time is said in, lowercase: a `code` followed by one
/// (`within 400 s`, `404 ms`) is a duration, never a status.
const DURATION_UNITS: &[&str] = &["ms", "s", "sec", "secs", "min", "mins"];

/// Whether `rest`, what follows a number, starts with a unit of time
/// ([`DURATION_UNITS`]) after at most one space, ending there.
fn says_duration(rest: &str) -> bool {
    let rest = rest.strip_prefix(' ').unwrap_or(rest);
    DURATION_UNITS.iter().any(|unit| rest.strip_prefix(unit).is_some_and(|tail| !tail.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())))
}

/// Whether `code` stands in `text` as an HTTP status: no letter or digit on
/// either side, nor a `.` or `:` before it, nor a `.` and a digit after it,
/// nor a unit of time after it ([`says_duration`]), so a port
/// (`127.0.0.1:5003`, `host:502`), an address or a version (`1.502.3`), a
/// longer number (`15003`) or a duration (`within 400 s`) never reads as one.
fn has_status(text: &str, code: &str) -> bool {
    text.match_indices(code).any(|(at, _)| {
        if says_duration(&text[at + code.len()..]) {
            return false;
        }
        let before = text[..at].chars().next_back();
        let mut after = text[at + code.len()..].chars();
        let next = after.next();
        let bounded_before = !before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '.' || c == ':');
        let bounded_after = match next {
            Some('.') => !after.next().is_some_and(|c| c.is_ascii_digit()),
            Some(c) => !c.is_ascii_alphanumeric(),
            None => true,
        };
        bounded_before && bounded_after
    })
}

/// `said` with what follows each `://` left out, up to a space, a quote, a
/// `)` or a `;` (what it stands in goes on there): an address (a
/// repository's, say `https://github.com/acme/billing.git`) holds a name,
/// never why a start failed.
fn without_addresses(said: &str) -> String {
    let mut out = String::with_capacity(said.len());
    let mut rest = said;
    while let Some(at) = rest.find("://") {
        let (head, tail) = rest.split_at(at + 3);
        out.push_str(head);
        rest = tail.find(|c: char| c.is_whitespace() || matches!(c, '`' | '\'' | '"' | ')' | ';')).map_or("", |end| &tail[end..]);
    }
    out.push_str(rest);
    out
}

/// `said` with what follows the `/` a path starts with left out, up to a
/// space, a quote, a `(`, a `)`, a `;`, a `:` or a `,`: a repository's folder is
/// named for it (`/home/user/work/billing/.git`), and so is what is in it.
/// A path starts a word, or stands after a quote, a `(` or a `=`: a `/`
/// within one (`i/o timeout`, `http/1.1`) starts none.
fn without_paths(said: &str) -> String {
    const QUOTES: [char; 5] = ['`', '\'', '"', '\u{2018}', '\u{2019}'];
    let mut out = String::with_capacity(said.len());
    let mut rest = said;
    while let Some(at) = rest.find('/') {
        out.push_str(&rest[..at]);
        let starts = out.chars().next_back().is_none_or(|c| c.is_whitespace() || QUOTES.contains(&c) || matches!(c, '(' | '='));
        out.push('/');
        rest = &rest[at + 1..];
        if starts {
            rest = rest.find(|c: char| c.is_whitespace() || QUOTES.contains(&c) || matches!(c, '(' | ')' | ';' | ':' | ',')).map_or("", |end| &rest[end..]);
        }
    }
    out.push_str(rest);
    out
}

/// `said` with the name of a required repository that cannot be seeded left
/// out ([`UNSEEDABLE_REPO`]), and where it is said again in quotes: as it is,
/// or with no `/` last, as `crate::sandbox_git::repo_url` says it. A space it
/// begins with (`git@ acme/web/`, its user left out) is in both.
fn without_unseedable_repo(said: &str) -> String {
    let (before, after) = UNSEEDABLE_REPO;
    let named = said.split_once(before).and_then(|(head, rest)| rest.split_once(after).map(|(name, why)| (head, name, why)));
    let Some((head, name, why)) = named else { return said.to_owned() };
    let mut why = why.replace(&format!("`{name}`"), "``");
    let bare = name.trim_end().trim_end_matches('/').trim_end();
    if !bare.is_empty() && bare != name {
        why = why.replace(&format!("`{bare}`"), "``");
    }
    format!("{head}{before}{after}{why}")
}

/// `said` with what comes before each of `afters` left out, back to the
/// `": "`, `"; "`, line or `(` still open it follows: a name said first. A
/// `(` closed before it is the name's own (`Home (US)`).
fn without_before(said: &str, afters: &[&str]) -> String {
    let mut out = said.to_owned();
    for after in afters {
        let mut from = 0;
        while let Some(at) = out[from..].find(after).map(|at| from + at) {
            let within = &out[from..at];
            let marks = [": ", "; ", "\n"].iter().filter_map(|mark| within.rfind(mark).map(|found| found + mark.len()));
            let start = from + marks.chain(still_open(within).map(|open| open + 1)).max().unwrap_or(0);
            out.replace_range(start..at, "");
            from = start + after.len();
        }
    }
    out
}

/// Where the last `(` of `said` that nothing in it closes is, if any.
fn still_open(said: &str) -> Option<usize> {
    let mut closed = 0usize;
    said.char_indices().rev().find_map(|(at, c)| {
        match c {
            ')' => closed += 1,
            '(' if closed == 0 => return Some(at),
            '(' => closed -= 1,
            _ => {}
        }
        None
    })
}

/// `said` with what stands between `before` and the first `after` following
/// it left out, where both are on one line of one reason, with no other
/// `before` between them.
fn without_between(said: &str, (before, after): (&str, &str)) -> String {
    let mut out = String::with_capacity(said.len());
    let mut rest = said;
    while let Some(at) = rest.find(before) {
        let (head, tail) = rest.split_at(at + before.len());
        out.push_str(head);
        let named = |end: &usize| !["\n", "; ", before].iter().any(|mark| tail[..*end].contains(mark));
        rest = tail.find(after).filter(named).map_or(tail, |end| &tail[end..]);
    }
    out.push_str(rest);
    out
}

/// `said` with each provider's name in it left out, by what the hub says
/// after it or around it ([`AFTER_PROVIDER`], [`AROUND_PROVIDER`]): a member
/// may name one `Billing`, or `Disabled`.
fn without_providers(said: &str) -> String {
    // `{name}: its plugin cannot …`, of what a plugin does not take.
    let said = without_before(&without_before(said, AFTER_PROVIDER), &[": its plugin cannot "]);
    AROUND_PROVIDER.iter().fold(said, |said, words| without_between(&said, *words))
}

/// What a name of one word (a forge's host, a login) ends at.
fn word_ends(c: char) -> bool {
    c.is_whitespace() || matches!(c, '`' | '\'' | '"' | '(' | ')' | ';' | ':' | ',')
}

/// Where a forge's host `said` begins with ends: after its port, where it
/// has one (`git.corp.example:8443`, `[::1]:8443`), as
/// [`pill_proto::forge_host_of`] keeps it.
fn host_end(said: &str) -> usize {
    let address = |within: &str| within.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '.'));
    let bracketed = said.strip_prefix('[').and_then(|rest| rest.split_once(']')).filter(|(within, _)| address(within)).map(|(within, _)| within.len() + 2);
    let end = bracketed.unwrap_or_else(|| said.find(word_ends).unwrap_or(said.len()));
    let Some(rest) = said[end..].strip_prefix(':') else { return end };
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let port = rest.len() - after.len();
    if port > 0 && !after.chars().next().is_some_and(char::is_alphanumeric) { end + 1 + port } else { end }
}

/// What comes right before a forge's host, lowercase, as the hub's notes of a
/// token say it, and Git. The longer of two that end alike comes first. A
/// token's are the hub's and the node's own words alone: `no token for
/// billing` or `invalid token for authentication` is a provider's reason.
const BEFORE_HOST: &[&str] = &["a token for ", "gave no usable token for ", "gave no token for ", "sign in to ", "signed in to ", "resolve host: ", "resolve hostname ", "connect to host ", "connect to ", "connecting to ", "connection to ", "host name '"];

/// `said` with the names of forges in it left out: a forge profile's, a Git
/// account's (`octo@github.com`), and a forge's host, with the login it is
/// asked for there. Each is a member's own, or its server's.
fn without_forges(said: &str) -> String {
    let said = without_between(&without_between(said, PROFILE_OF_NO_SITE), NOT_ON_ITS_FORGE);
    let mut out = without_profiles(&said);
    const ACCOUNT: &str = "git account ";
    let mut from = 0;
    while let Some(at) = out[from..].find(ACCOUNT).map(|at| from + at + ACCOUNT.len()) {
        if let Some((login, host)) = out[at..].split_once('@').filter(|(login, _)| !login.contains(word_ends)) {
            let end = at + login.len() + 1 + host_end(host);
            out.replace_range(at..end, "");
        }
        from = at;
    }
    for before in BEFORE_HOST {
        let mut from = 0;
        while let Some(at) = out[from..].find(before).map(|at| from + at + before.len()) {
            let end = at + host_end(&out[at..]);
            out.replace_range(at..end, "");
            // `… as octo`, `… as mallory, not octo`.
            for login in [" as ", ", not "] {
                let Some(rest) = out[at..].strip_prefix(login) else { break };
                let end = rest.find(word_ends).unwrap_or(rest.len());
                out.replace_range(at..at + login.len() + end, "");
            }
            from = at;
        }
    }
    out
}

/// `said` with each forge profile's name left out, as a seeding's note says
/// it after its integration (`github profile Work`): up to what is said of
/// it, or the note's end.
fn without_profiles(said: &str) -> String {
    const PROFILE: &str = " profile ";
    let keeps_none = PROFILE_KEEPS_NONE.to_lowercase();
    let ends = [PROFILE_READ_ONLY, PROFILE_NOT_GIVEN, keeps_none.as_str(), " is not one", "'s token", "; sign it in again"];
    let mut out = said.to_owned();
    let mut from = 0;
    while let Some(at) = out[from..].find(PROFILE).map(|at| from + at) {
        from = at + PROFILE.len();
        let before = &out[..at];
        let Some(integration) = ["github", "gitlab", "forgejo", "git"].iter().find(|id| before.ends_with(*id)) else { continue };
        let rest = &out[from..];
        let git_says = |end: &usize| GIT_SAYS.iter().any(|word| rest[*end + 3..].starts_with(word));
        let note = rest.match_indices("): ").map(|(end, _)| end).find(git_says);
        let within = &rest[..note.unwrap_or(rest.len())];
        let end = if before[..before.len() - integration.len()].ends_with("gave no token for ") {
            // Its short name, then what its own tool said: read.
            within.find(": ")
        } else {
            ends.iter().filter_map(|end| within.find(end)).min().or_else(|| within.find(": ")).or(note)
        };
        if let Some(end) = end {
            out.replace_range(from..from + end, "");
        }
    }
    out
}

/// What Git (or `mkdir`) says right before a file's name in quotes,
/// lowercase.
const BEFORE_QUOTED_FILE: &[&str] = &[
    "create directory at ",
    "create directory ",
    "create leading directories of ",
    "create regular file ",
    "create symlink ",
    "unable to create ",
    "could not create ",
    "could not open ",
    "could not read ",
    "could not write ",
    "could not stat ",
    "could not remove ",
    "unable to append to ",
    "unable to index file ",
    "unable to open ",
    "unable to read ",
    "unable to stat ",
    "unable to unlink ",
    "unable to unlink old ",
    "unable to write ",
    "cannot create ",
    "cannot lstat ",
    "cannot mkdir ",
    "cannot open ",
    "cannot remove ",
    "cannot rmdir ",
    "cannot stat ",
    "cannot unlink ",
    "cannot write ",
    "failed to copy file to ",
    "failed to remove ",
    "failed to stat ",
    "invalid path ",
    "pathspec ",
];

/// What Git (or Git LFS) says right before a file's name in no quotes, and a
/// `": "` after it, lowercase.
const BEFORE_FILE: &[&str] = &["unable to create file ", "unable to write file ", "unable to stat just-written file ", "unable to create symlink ", "read error while indexing ", "short read while indexing ", "error downloading object: "];

/// What ends a file's name in no quotes. Why it failed comes after.
const AFTER_FILE: &[&str] = &[": ", "; ", " (", "\n", " fatal:", " error:", " warning:", " remote:"];

/// `said` with each file Git names by its path in the repository
/// (`public/404.html`, `src/authentication`) left out: only where Git says
/// one, as any other word with a `/` in it, or in quotes, may be why it
/// failed (`auth/unauthorized`). `tar` and a filter name one first.
fn without_repo_files(said: &str) -> String {
    let mut out = said.to_owned();
    for before in BEFORE_QUOTED_FILE {
        for (open, close) in [("'", '\''), ("\"", '"'), ("\u{2018}", '\u{2019}')] {
            let before = format!("{before}{open}");
            let mut from = 0;
            while let Some(at) = out[from..].find(&before).map(|at| from + at + before.len()) {
                // Its own closing quote, never one within its name (`it's`),
                // nor another line's: with none it was cut short, and is read.
                let line = out[at..].find('\n').map_or(out.len(), |end| at + end);
                let ends = |end: &usize| !out[at + end + close.len_utf8()..].chars().next().is_some_and(char::is_alphanumeric);
                if let Some(end) = out[at..line].match_indices(close).map(|(end, _)| end).find(ends) {
                    out.replace_range(at..at + end, "");
                }
                from = at;
            }
        }
    }
    for before in BEFORE_FILE {
        let mut from = 0;
        while let Some(at) = out[from..].find(before).map(|at| from + at + before.len()) {
            let rest = &out[at..];
            let end = AFTER_FILE.iter().filter_map(|after| rest.find(after)).min().or_else(|| rest.find(char::is_whitespace)).unwrap_or(rest.len());
            out.replace_range(at..at + end, "");
            from = at;
        }
    }
    without_before(&without_between(&out, ("tar: ", ": cannot ")), &[": smudge filter ", ": clean filter "])
}

/// `said` (lowercase) with the names in it left out, so none is read as why
/// it failed: addresses ([`without_addresses`]), the name of a required
/// repository that cannot be seeded ([`without_unseedable_repo`]), a sandbox
/// provider's ([`without_providers`]), a forge's ([`without_forges`]), a
/// file's in the repository ([`without_repo_files`]) and absolute paths
/// ([`without_paths`]). Each is told by the words it stands in, never by
/// what it looks like: any other is read still, a machine's among them.
fn without_names(said: &str) -> String {
    let said = without_unseedable_repo(&without_addresses(said));
    without_paths(&without_repo_files(&without_forges(&without_providers(&said))))
}

/// Each reason a sandbox start failed, lowercase and with no name in it
/// ([`without_names`]): those of every provider tried, where none of
/// several could make it, each without its provider's name before it
/// ([`without_provider_before`]), else the one it said. Also for a caller
/// with words of its own to look for
/// ([`crate::sandbox_links::transfer_wake_passes`]).
pub(crate) fn sandbox_start_reasons(why: &str) -> Vec<String> {
    let why = why.trim();
    // Each byte where it is in `why`, so each reason is found there as said.
    let words = why.to_ascii_lowercase();
    let Some(each) = words.strip_prefix(NO_PROVIDER_COULD) else { return vec![without_names(&why.to_lowercase())] };
    let mut at = NO_PROVIDER_COULD.len();
    let as_said = split_reasons(each).into_iter().map(|said| {
        let from = at;
        at += said.len() + "; ".len();
        why[from..from + said.len()].trim()
    });
    as_said.enumerate().map(|(n, said)| without_provider_before(said, n == 0)).filter(|said| !said.is_empty()).map(|said| without_names(&said.to_lowercase())).collect()
}

/// Why a sandbox's start or wake failed, as [`sandbox_start_reasons`] reads
/// it, in one text.
#[cfg(test)]
pub(crate) fn sandbox_words(why: &str) -> String {
    sandbox_start_reasons(why).join("; ")
}

/// One of several providers' reasons, as it was said, without the name of its
/// provider, which comes before it and a `": "`. The `first` always has one.
/// A later one may be the rest of a reason with a `"; "` in it, so what
/// begins it is no name where it goes on to another line, opens a `(` it does
/// not close, or says a failure ([`begins_a_failure`]).
fn without_provider_before(said: &str, first: bool) -> &str {
    let Some((name, rest)) = said.split_once(": ") else { return said };
    if !first && (name.contains('\n') || still_open(name).is_some() || begins_a_failure(name)) { said } else { rest }
}

/// Whether what stands before a reason's first `": "` (`name`, as it was
/// said) says a failure, so names no provider: a plugin's code, several words
/// of a failure (`connection timed out`), a word of one after others (`TLS
/// handshake timeout`), or a status with its `HTTP` (`HTTP 503`, `HTTP/1.1
/// 503`). All but the last only in lowercase, as a failure says them: a
/// provider may be named `Busy`, `Rate limit` or `503`.
fn begins_a_failure(name: &str) -> bool {
    let codes = [crate::sandboxes::NO_FAILOVER_CODES, crate::sandboxes::VM_CAPACITY_CODES, crate::sandboxes::BUSY_CODES, crate::sandboxes::UNRESPONSIVE_CODES, crate::sandboxes::PERMANENT_CODES];
    let of_a_failure = || SANDBOX_START_PERMANENT.iter().chain(SANDBOX_START_TRANSIENT);
    let lower = name.to_ascii_lowercase();
    let statuses = || SANDBOX_START_PERMANENT_STATUS.iter().chain(SANDBOX_START_TRANSIENT_STATUS);
    let status = || {
        lower.split("http").skip(1).any(|said| {
            let said = said.strip_prefix('/').map_or(said, |version| version.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.'));
            said.strip_prefix(' ').is_some_and(|said| statuses().any(|code| said.split(|c: char| !c.is_alphanumeric()).next() == Some(*code)))
        })
    };
    codes.iter().any(|codes| codes.contains(&name))
        || of_a_failure().any(|words| words.contains(' ') && name.contains(words))
        || name.split_whitespace().skip(1).any(|word| of_a_failure().any(|said| *said == word))
        || status()
}

/// Where the `)` closing a `(` just before `rest` is, if it is closed.
fn closing(rest: &str) -> Option<usize> {
    let mut depth = 1usize;
    rest.char_indices().find_map(|(at, c)| {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(at)
    })
}

/// Where the `)` ending a seeding's note is, `rest` being what follows its
/// [`SEED_NOTE`]: the one closing it before what Git says, else (a `(` in it
/// cut short, or a lone `)` in a name) the first one Git's words follow,
/// never past another seeding's note. Else whichever closes it, if any does.
fn seed_note_end(rest: &str) -> Option<usize> {
    let closed = closing(rest);
    let git_says = |at: &usize| rest[*at..].strip_prefix("): ").is_some_and(|said| GIT_SAYS.iter().any(|word| said.starts_with(word)));
    let own = rest.find(SEED_NOTE).unwrap_or(rest.len());
    closed.filter(git_says).or_else(|| rest[..own].match_indices("): ").map(|(at, _)| at).find(git_says)).or(closed)
}

/// Several providers' reasons, joined by `"; "`, each apart: one within
/// parentheses is part of a reason (`gh on the laptop is offline; connect
/// the laptop`), never between two. A seeding's note is held together up to
/// its end ([`seed_note_end`]), though something in it was cut short; any
/// other `(` never closed holds nothing together.
fn split_reasons(each: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut from, mut at) = (0, 0);
    while let Some(next) = each[at..].find(['(', ';']) {
        let mark = at + next;
        at = mark + 1;
        if each[mark..].starts_with('(') {
            let rest = &each[at..];
            let end = if each[..at].ends_with(SEED_NOTE) { seed_note_end(rest) } else { closing(rest) };
            at += end.map_or(0, |end| end + 1);
        } else if each[mark..].starts_with("; ") {
            out.push(&each[from..mark]);
            at += 1;
            from = at;
        }
    }
    out.push(&each[from..]);
    out
}

/// Where in a reason (lowercase) whose clone failed the note of why its
/// seeding had no token is: up to its end ([`seed_note_end`]), else the
/// last `): `.
fn seed_token_note(said: &str) -> Option<std::ops::Range<usize>> {
    let from = said.find(SEED_NOTE)? + SEED_NOTE.len();
    let rest = &said[from..];
    let end = seed_note_end(rest).or_else(|| rest.rfind("): ")).unwrap_or(rest.len());
    Some(from..from + end)
}

/// Whether a seeding had no token only for now (`true`) or for good
/// (`false`), as the note in `said` (lowercase) says. None: no note, or one
/// that does not say.
fn seed_token_passes(said: &str) -> Option<bool> {
    let note = &said[seed_token_note(said)?];
    let says = |words: &[&str]| words.iter().any(|word| note.contains(word));
    if says(SEED_TOKEN_REFUSED) {
        Some(false)
    } else if says(SEED_TOKEN_PASSING) {
        Some(true)
    } else if says(SEED_TOKEN_FAILED) {
        // What it wrote, without what the hub says to do of it. `(timeout)`:
        // the state `gh` gives an account it could not check. `did not
        // answer within`: a profile's machine, of a CLI it waited out.
        let wrote = note.split("; sign in again").next().unwrap_or(note);
        Some(wrote.contains("(timeout)") || wrote.contains("did not answer within") || crate::git::is_transient_cli_error(wrote))
    } else {
        None
    }
}

/// One provider's reason (lowercase) as it is read: its words that say why
/// its start failed, and, where Git asked for a sign-in, what its seeding's
/// note says of the token ([`seed_token_passes`]). Of a clone that failed
/// otherwise the note is left out, so what Git said alone is read; so is one
/// of a token that did not come for now, whose machine's name is no reason.
fn read_reason(said: &str) -> (String, Option<Option<bool>>) {
    let asked = said.contains(GIT_ASKED_FOR_SIGN_IN);
    let mut words = said.replace(GIT_ASKED_FOR_SIGN_IN, "");
    let token = asked.then(|| seed_token_passes(&words));
    if matches!(token, None | Some(Some(true))) {
        if let Some(note) = seed_token_note(&words) {
            words.replace_range(note, "");
        }
    }
    (words, token)
}

/// Whether one provider's reason (lowercase) says its start was refused
/// for good: a repository that asked for a sign-in among them, unless its
/// token did not come only for now, or, its note not saying which, other
/// words of the reason say that it passes. A 403 the forge says is its rate
/// limit ([`crate::sandbox_git::is_rate_limit_error`]) refuses nothing by
/// itself, where Git said no other refusal with it
/// ([`crate::sandbox_git::is_transient_git_error`]).
fn sandbox_reason_permanent(said: &str) -> bool {
    let (words, token) = read_reason(said);
    let rate_limited = crate::sandbox_git::is_rate_limit_error(&words) && crate::sandbox_git::is_transient_git_error(&words);
    SANDBOX_START_PERMANENT.iter().any(|word| words.contains(word))
        || SANDBOX_START_PERMANENT_STATUS.iter().any(|code| has_status(&words, code) && !(rate_limited && *code == "403"))
        || token.is_some_and(|passes| !passes.unwrap_or_else(|| words_say_transient(&words)))
}

/// Whether one provider's reason (lowercase) says its start failed for
/// now, and nothing in it says for good: a provider paused by its operator
/// ([`crate::sandboxes::is_provider_paused_text`]) among them, unpaused
/// with no try of ours, and a repository that asked for a sign-in whose
/// token's machine is away or slow ([`seed_token_passes`]).
fn sandbox_reason_transient(said: &str) -> bool {
    let (words, token) = read_reason(said);
    !sandbox_reason_permanent(said) && (words_say_transient(&words) || crate::sandboxes::is_provider_paused_text(&words) || token == Some(Some(true)))
}

/// Whether `said` (lowercase) holds words of a sandbox start or wake that
/// failed for now ([`SANDBOX_START_TRANSIENT`],
/// [`SANDBOX_START_TRANSIENT_STATUS`]), whatever else it says: for a caller
/// that reads its own words for good first
/// ([`crate::sandbox_links::transfer_wake_passes`], which waits out any
/// pause nothing for good is said beside; a start or wake waits out only a
/// provider paused by its operator, [`sandbox_reason_transient`]). Names in it
/// say nothing ([`without_names`]).
pub(crate) fn says_transient(said: &str) -> bool {
    words_say_transient(&without_names(said))
}

/// [`says_transient`] of a reason whose names are left out already
/// ([`sandbox_start_reasons`]).
pub(crate) fn words_say_transient(said: &str) -> bool {
    SANDBOX_START_TRANSIENT.iter().any(|word| said.contains(word)) || SANDBOX_START_TRANSIENT_STATUS.iter().any(|code| has_status(said, code))
}

/// Whether a thread's cloud sandbox that could not be made ready (`why`,
/// as [`Msg::SandboxFailed`] says it, or the wait it was made ready in)
/// failed only for now: a provider not reached or slow to answer, the
/// network, an upstream down, full, busy or rate limited. A message never
/// handed parks for its sandbox then ([`Runner::park_unstarted`]), woken for
/// again until its time to live, rather than refused for good. Of several
/// providers tried, one that failed for now is enough; a reason that says
/// it was refused for good (a key or bill, what was asked, the image, the
/// thread put away: [`is_permanent_sandbox_start_error`]) never is one.
pub(super) fn is_transient_sandbox_start_error(why: &str) -> bool {
    sandbox_start_reasons(why).iter().any(|said| sandbox_reason_transient(said))
}

/// How many times a message is parked again for its sandbox after its
/// repository's clone was too slow: each try makes a fresh sandbox and may
/// spend the whole time a clone may take, so a repository that never clones
/// in time is said after a few (about a quarter of an hour of them, most of
/// it the clones'), not tried until its message's time to live. Only slow
/// clones count: tries that failed for something else passing (a provider
/// full, not reached) leave it all of these.
const SLOW_CLONE_RETRIES: u8 = 3;

/// Whether a thread's cloud sandbox could not be made ready (`why`) for
/// nothing passing but a repository's clone too slow
/// ([`crate::sandbox_git::says_clone_too_slow`]): tried again only
/// [`SLOW_CLONE_RETRIES`] times. Beside another provider's passing failure
/// (full, not reached) that one is waited out.
pub(super) fn is_slow_clone_start_error(why: &str) -> bool {
    let mut passing = sandbox_start_reasons(why).into_iter().filter(|said| sandbox_reason_transient(said)).peekable();
    passing.peek().is_some() && passing.all(|said| crate::sandbox_git::says_clone_too_slow(&said))
}

/// Whether a thread's cloud sandbox that could not be made ready (`why`)
/// was refused for good by every provider tried: no try again changes it,
/// so a message parked for its sandbox is let go and said, once per message,
/// never tried again until its time to live.
pub(super) fn is_permanent_sandbox_start_error(why: &str) -> bool {
    let reasons = sandbox_start_reasons(why);
    !reasons.is_empty() && reasons.iter().all(|said| sandbox_reason_permanent(said))
}

/// How long a parked pickup of a thread in a cloud sandbox waits before
/// its sandbox is woken again, after `wakes` tries (R2): `base` doubled for
/// each one, never past `most`. Its time to live ends the tries.
pub(super) fn parked_wake_wait(wakes: u8, base: Duration, most: Duration) -> Duration {
    crash_wait(wakes.saturating_add(1), base, most)
}

/// What a due wake of a parked pickup ([`Runner::wake_parked`]) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParkedWake {
    /// Nothing: no longer parked, a later wake is set (`wakes` moved on), a
    /// turn of it runs or waits, it runs on a machine now, or its
    /// harness's watch waits on it.
    Skip,
    /// Past its time to live: let go ([`Runner::expire_parked`]).
    Expire,
    /// Its sandbox is woken again: a turn is asked for.
    Wake,
    /// Its worker's claims all settled while it waited (`fenced`,
    /// [`pickup_fenced`]): let go for good ([`Runner::fence_parked`]), its
    /// sandbox never woken for it.
    Fence,
}

/// The wake due after `wakes` tries for a thread kept as `pending` (R2):
/// `busy`, a turn of it runs or waits for room; `in_sandbox`, it runs in a
/// cloud sandbox still; `watched`, its harness's watch waits on it; `now`
/// against its first park (or its cut) and `ttl`; `fenced`, its worker's
/// claims all settled while it waited ([`pickup_fenced`]), which lets it go
/// before its time to live is looked at: no note for a pickup nobody waits
/// on. A pickup parked in its queue is woken for, and so is a turn cut
/// mid-flight and kept to take up (HC-R2 FU-2 F3: neither `held` nor
/// `folded`); never words a stop kept.
#[allow(clippy::too_many_arguments)]
pub(super) fn parked_wake_step(pending: Option<&PendingRecovery>, wakes: u8, busy: bool, in_sandbox: bool, watched: bool, now: Millis, ttl: u64, fenced: bool) -> ParkedWake {
    let woken_for = |pending: &PendingRecovery| pending.parked || (!pending.held && !pending.folded);
    let Some(pending) = pending.filter(|pending| woken_for(pending) && !pending.kept && pending.wakes == wakes) else { return ParkedWake::Skip };
    if busy || !in_sandbox || watched {
        return ParkedWake::Skip;
    }
    if fenced {
        return ParkedWake::Fence;
    }
    if now.saturating_sub(pending.at) > ttl.min(i64::MAX as u64) as i64 {
        return ParkedWake::Expire;
    }
    ParkedWake::Wake
}

/// Whether a hold's words (`pending`, `kept`) are on disk alone still: not
/// queued yet ([`Runner::forget_pickup`]), so never to be let go.
pub(super) fn words_left(pending: &PendingRecovery) -> bool {
    pending.queued.is_none() && pending.text.is_some()
}

/// What a kept hold holds once its words were queued again: the message
/// they head the queue as (`queued`, the newest queued); or, none of them
/// queued now, what heads the queue (`first`) only when the record took
/// them already (`replayed`: a hub stopped in between queued them). Never
/// an unrelated head (a carry-on about to leave the queue) when they were
/// never queued (Review 2 B).
pub(super) fn held_head(queued: Option<String>, replayed: bool, first: Option<String>) -> Option<String> {
    queued.or(if replayed { first } else { None })
}

/// The kept hold `marker` once its words were queued again, `head` heading
/// the queue ([`held_head`]): when the words kept on disk alone (its
/// `text`) are queued, now or before (`carried_queued`), their text goes
/// and the hold points at `head`. Otherwise it stays as it was, its words
/// on disk, to be queued when the thread is next looked at
/// ([`Runner::kept_hold`]): never lost.
pub(super) fn kept_once_queued(marker: PendingRecovery, head: Option<String>, carried_queued: bool) -> PendingRecovery {
    if !carried_queued {
        return marker;
    }
    PendingRecovery { queued: head, text: None, ..marker }
}

/// Whether the thread (its row, if any) moved on from the turn kept to take
/// up (`pending`): archived or gone, running a turn, or another turn ran
/// since (a member's message, say). Nothing is left to pick up then.
pub(super) fn moved_on_from(row: Option<&Thread>, pending: &PendingRecovery) -> bool {
    row.is_none_or(|row| row.state == ThreadState::Archived || row.turn.is_some() || row.last_turn.as_ref().is_some_and(|last| last.turn.as_str() != pending.turn))
}

/// Whether `pending` is a turn cut mid-flight and kept to take up
/// ([`Runner::on_away`]), its carry-on not queued yet: neither held, parked
/// in its queue, words a stop kept, nor folded in while it waits for room.
pub(super) fn is_cut_recovery(pending: &PendingRecovery) -> bool {
    !pending.held && !pending.parked && !pending.kept && !pending.folded
}

/// Whether `thread` keeps a cut turn to take up whose carry-on is not
/// queued yet ([`is_cut_recovery`]).
pub(super) fn has_unparked_cut_recovery(transcripts: &Transcripts, thread: &ThreadId) -> bool {
    transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| is_cut_recovery(&pending))
}

/// Whether the thread (its row `row`), kept as `pending`, still waits for its
/// cut turn to be taken up ([`is_cut_recovery`]): its carry-on goes ahead of
/// what waits in its queue, so the refusal of its head stands until then. Not
/// once it moved on ([`moved_on_from`]): what is kept of the cut turn is
/// stale then, and a refusal since is of another turn's making.
pub(super) fn waits_for_cut_recovery(pending: Option<&PendingRecovery>, row: &Thread) -> bool {
    pending.is_some_and(|pending| is_cut_recovery(pending) && !moved_on_from(Some(row), pending))
}

impl Runner {
    /// [`waits_for_cut_recovery`], as `row`'s thread is kept now, and only
    /// while something can still take the cut turn up where it runs now
    /// ([`Runner::cut_can_be_taken_up`]): moved off what cut it, its queue
    /// is held for nothing.
    pub(super) fn awaits_cut_recovery(&self, row: &Thread) -> bool {
        self.transcripts.view(&row.id).is_some_and(|view| waits_for_cut_recovery(view.pending_recovery.as_deref(), row) && self.cut_can_be_taken_up(&view, row))
    }

    /// Whether a turn cut where `view` says the thread ran can still be
    /// taken up where `row` says it runs now. Only a target of its own moves
    /// a thread off the machine or out of the sandbox it lives in
    /// ([`crate::targets::effective_of`]); what it inherits never does, nor
    /// does any target a contact's conversation.
    ///
    /// - On the machine that cut it: as that machine comes back
    ///   ([`Runner::recover_pending`]). Not once it is back and was looked
    ///   at (the thread moved away meanwhile, then back): nothing looks
    ///   again.
    /// - On another machine: never.
    /// - In a cloud sandbox: by its wake ([`Runner::take_up_in_sandbox`]),
    ///   armed as it was cut, as the hub starts, or as it moves there
    ///   ([`Runner::wake_for_cut`]). One cut on a machine has no link of its
    ///   own to come back instead, so only where the hub may wake it.
    pub(super) fn cut_can_be_taken_up(&self, view: &ThreadView, row: &Thread) -> bool {
        use pill_proto::targets::ExecTarget;
        let to_come = |node: &NodeId| !self.back_live.get(node).is_some_and(|(conn, _)| self.outbox.connection(node) == Some(*conn));
        let own = row.target.as_ref().filter(|_| crate::targets::pinned(row).is_none());
        match (own, view.node.as_ref()) {
            (Some(ExecTarget::Node { node } | ExecTarget::Vm { node }), cut_on) => cut_on == Some(node) && to_come(node),
            (Some(_), Some(_)) => self.may_wake_sandbox(&row.id),
            (None, Some(cut_on)) => to_come(cut_on),
            (_, None) => true,
        }
    }

    /// Where `thread` may run changed, or its refused message did: its cut
    /// turn still to be taken up ([`Runner::awaits_cut_recovery`]) in a
    /// cloud sandbox is woken for now, not at the end of its backoff, and
    /// what waits behind it waits for that wake. True when it is: nothing in
    /// its queue is to be asked for. Another wake armed before is passed
    /// over once this one took it up ([`Runner::wake_parked`]).
    pub(super) async fn wake_for_cut(&mut self, thread: &ThreadId) -> bool {
        let Some(pending) = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| is_cut_recovery(pending)) else { return false };
        let Some(row) = self.thread(thread).await.filter(|row| self.awaits_cut_recovery(row)) else { return false };
        if !self.wakes_sandbox(thread, &row).await {
            return false;
        }
        self.later(Duration::ZERO, Msg::ParkedWake { thread: thread.clone(), wakes: pending.wakes });
        if let Some(head) = self.refused.get(thread).cloned() {
            self.sandbox_parked.insert(thread.clone(), head);
        }
        true
    }

    /// Of the threads with a message refused, those that still wait for
    /// their cut turn to be taken up ([`Runner::awaits_cut_recovery`]). Only
    /// the rows of threads that keep one are read; one that cannot be read is
    /// taken to wait still.
    pub(super) async fn refused_for_cut_recovery(&self) -> std::collections::HashSet<ThreadId> {
        let kept: Vec<ThreadId> = self.refused.keys().filter(|thread| has_unparked_cut_recovery(&self.transcripts, thread)).cloned().collect();
        let mut waits = std::collections::HashSet::new();
        for thread in kept {
            if self.thread(&thread).await.is_none_or(|row| self.awaits_cut_recovery(&row)) {
                waits.insert(thread);
            }
        }
        waits
    }

    /// Refuses the head of the queue of `row`'s thread while its cut turn
    /// is still to be taken up ([`Runner::awaits_cut_recovery`]), as
    /// [`Runner::on_away`] refused what headed it then, so it never runs
    /// ahead of the carry-on. False, nothing refused, where nothing holds it
    /// back: no such turn, nothing queued, a turn asked for or running, or
    /// the carry-on itself at the head (queued by a hub stopped before it
    /// kept that it was). `woken`: a wake of its sandbox is armed for it, so
    /// the head is parked for that wake too; never said on a guess, as only
    /// a wake lets such a head go.
    pub(super) fn refuse_behind_cut(&mut self, row: &Thread, woken: bool) -> bool {
        let at_rest = matches!(row.state, ThreadState::Warm | ThreadState::Asleep | ThreadState::Parked);
        let Some(first) = row.queued.first().filter(|_| at_rest && self.awaits_cut_recovery(row)) else { return false };
        if is_hub_carry_on(first, &self.carry_ons()) {
            return false;
        }
        self.refused.insert(row.id.clone(), first.id.clone());
        if woken {
            self.sandbox_parked.insert(row.id.clone(), first.id.clone());
        }
        true
    }

    /// Whether the head of the queue of `row`'s thread, not the message
    /// refused there, waits all the same for its cut turn to be taken up
    /// ([`Runner::awaits_cut_recovery`]): refused now, it does. Asked as a
    /// turn is wanted, from the row as it is then: the queue may have
    /// changed since the cut with the runner yet to hear of it, as it asks
    /// for the turn after the cut one, say.
    ///
    /// Another message refused (cancelled since, or one moved ahead of it):
    /// the head waits in its place, for the same wake. None refused: only
    /// where all that waits is the hub's own, come into a queue empty at the
    /// cut; no wake is known here to be armed for it, so none is said to be:
    /// the cut turn itself holds it. Someone's words with none refused
    /// lifted the refusal, and run.
    pub(super) fn moved_head_waits_behind_cut(&mut self, row: &Thread) -> bool {
        let woken = match self.refused.get(&row.id) {
            Some(head) => self.sandbox_parked.get(&row.id) == Some(head),
            None if row.queued.iter().all(|queued| hub_line(Some(queued))) => false,
            None => return false,
        };
        self.refuse_behind_cut(row, woken)
    }

    /// Lets go of `thread`'s cut turn kept to take up
    /// ([`is_cut_recovery`]) with nothing asked for: no wake of its sandbox
    /// is due for it any more, so its queue's head is no longer held as
    /// parked for one. The head stays refused, as any other, until something
    /// changes.
    async fn let_go_of_cut(&mut self, thread: &ThreadId) {
        self.sandbox_parked.remove(thread);
        self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
    }

    /// Whether the record's turn `turn` of `thread` was stopped by a
    /// member: a stop asked of it on this run of the hub or kept with its
    /// orders ([`crate::orders::kept_stops`]), or kept on disk with the
    /// thread ([`ThreadView::user_stopped_turn`]), which outlives both a
    /// restart and the stop's order being done. A turn stopped is never
    /// taken up again by itself.
    pub(super) fn is_user_stopped(&self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>) -> bool {
        if stop_asked_for(self.stop_asked.get(thread), turn) {
            return true;
        }
        let Some(turn) = turn else { return false };
        self.transcripts.view(thread).and_then(|view| view.user_stopped_turn).is_some_and(|stopped| &*stopped == turn.as_str())
    }

    /// What the record told of `thread` that bears on its pickups, before
    /// anything else hears of it: a member's stop of its turn, running or
    /// waiting for room, drops the hub's pickup of it
    /// ([`Runner::stop_drops_pickup`]); archived or parked, a pickup held
    /// for it is let go ([`Runner::forget_pickup`]).
    pub(super) async fn recovery_event(&mut self, thread: &ThreadId, event: &Event) {
        match event.kind {
            // Each on the heap: the batch of events this runs in is polled
            // deep already.
            EventKind::ThreadInterruptAsked => {
                // A turn its node began by itself runs there while the
                // pickup waits: the stop is that turn's, sent to its node,
                // never one of a wait with nothing running.
                if self.resume_after.contains_key(thread) && Box::pin(self.overtaken_now(thread)).await {
                    self.clear_resume_wait(thread);
                }
                Box::pin(self.note_stopped_take(thread, &event.detail)).await;
                Box::pin(self.stop_drops_pickup(thread, event.detail["turn"].as_str())).await
            }
            EventKind::TurnEnded if event.detail["reason"].as_str() == Some(INTERRUPTED_BEFORE_START) => {
                // The pickup first: a member's words folded into a carry-on
                // put back at the head are queued again as their own (held)
                // before that head leaves the queue for good.
                Box::pin(self.stop_drops_pickup(thread, event.detail["turn"].as_str())).await;
                // The stop kept a notice of the hub's own at the head (a
                // helper's answer told, a job's end): held, never run by
                // itself, never lost. Before a wait for room asked for
                // between the stop and this is given up below, which leaves
                // the queue only for a head that is held.
                if let Some(notice) = event.detail["kept_notice"].as_str() {
                    Box::pin(self.stop_keeps_notice(thread, event.detail["turn"].as_str(), notice)).await;
                }
                Box::pin(self.stop_drops_cut_head(thread, event.detail["turn"].as_str())).await;
            }
            EventKind::ThreadArchived => {
                Box::pin(self.forget_pickup(thread, Forget::Leave)).await;
            }
            EventKind::ThreadParked => {
                Box::pin(self.forget_pickup(thread, Forget::Park)).await;
            }
            EventKind::ThreadUnarchived => Box::pin(self.finish_kept(thread)).await,
            EventKind::ThreadMessageQueued | EventKind::ThreadQueuedCancelled | EventKind::TurnStarted => {
                Box::pin(self.someone_acted(thread, event)).await;
                // Its next turn starts before its node is back, the pickup
                // it is for lost from memory with a restart: held again
                // first, or the turn would run nothing, or what waits
                // behind it ([`Runner::recall_overtaken`]).
                if event.kind == EventKind::TurnStarted && !self.again.contains_key(thread) {
                    if let Some(view) = self.transcripts.view(thread).filter(|view| view.pending_recovery.as_deref().is_some_and(|pending| pending.held)) {
                        if let Some(row) = Box::pin(self.thread(thread)).await {
                            if self.recall_overtaken(&row, &view) && Box::pin(self.fence_recalled(&row, &view)).await {
                                return;
                            }
                        }
                    }
                }
                // A pickup kept past the turn that overtook it is this
                // turn's now: kept on disk as its own.
                // Nothing is read for a thread that holds none.
                if let Some(from) = self.pickup_unhanded(thread).filter(|_| event.kind == EventKind::TurnStarted) {
                    let turn = Box::pin(self.thread(thread)).await.and_then(|row| row.turn);
                    let anothers = turn.is_some_and(|turn| self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.held && pending.turn != turn.as_str()));
                    if anothers {
                        Box::pin(self.hold_pickup_again(thread, from)).await;
                    }
                }
            }
            _ => {}
        }
    }

    /// A member's stop of a turn that waited for room for a notice of the
    /// hub's own (`kept_notice` on its end: a helper's answer told, a job's
    /// end, a wake): the record left the notice heading the queue, so it
    /// is never lost (a `job-ended:` one still waits to be told), but it
    /// must not run by itself either, or the stop would not hold. A `kept`
    /// hold on disk names it, and it is refused, until someone acts on the
    /// thread ([`Runner::someone_acted`]). Nothing when a hold is kept
    /// already (a stop's own words held: they head the queue), or the
    /// notice heads it no more. A wait for room asked for since the stop
    /// gives up its place right after, the head held now
    /// ([`Runner::stop_drops_cut_head`]). So too for a notice whose turn ran
    /// in the record and began on no node ([`Runner::drop_stopped_take`]).
    pub(super) async fn stop_keeps_notice(&mut self, thread: &ThreadId, turn: Option<&str>, notice: &str) {
        if self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept) {
            return;
        }
        let head = Box::pin(self.thread(thread)).await.and_then(|row| row.queued.first().map(|first| first.id.clone()));
        if head.as_deref() != Some(notice) {
            return;
        }
        let hold = PendingRecovery {
            turn: turn.unwrap_or_default().to_owned(),
            seq: 0,
            at: self.clock.now(),
            why: "a stop kept this notice".into(),
            kept: true,
            queued: Some(notice.to_owned()),
            ..Default::default()
        };
        Box::pin(self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(hold))))).await;
        self.refused.insert(thread.clone(), notice.to_owned());
    }

    /// The words a hold kept on disk alone (`pending`, [`words_left`])
    /// queued again at the head of `thread`'s queue, as theirs, under the
    /// id [`Runner::forget_pickup`] queues them under. Said, not retried,
    /// when the record refuses them.
    async fn queue_words_left(&mut self, thread: &ThreadId, pending: &PendingRecovery) {
        let Some(text) = pending.text.clone().filter(|text| !text.trim().is_empty()) else { return };
        let id = format!("{AGAIN}{}", pending.seq);
        let words = QueuedMessage { text, by: pending.by.clone().unwrap_or(Actor::Hub), ..recovery_message(id.clone(), String::new(), self.clock.now()) };
        let command = format!("{}{thread}:{id}", pill_record::STOP_KEPT);
        if Box::pin(self.requeue(thread, command.clone(), &words, true, true)).await.is_none() && !Box::pin(self.recorded(command)).await {
            eprintln!("pill-hub: thread {thread}'s words a stop kept could not be queued again as someone acted; they are let go with its hold");
        }
    }

    /// `thread` brought back: what its archive left undone of words a stop
    /// or the archive kept ([`Runner::forget_pickup`] queues nothing on an
    /// archived thread) is done now, as [`Runner::kept_hold`] does: the
    /// words queued again, the hub's carry-ons out of the queue. The hold
    /// stays, on disk, until someone acts.
    async fn finish_kept(&mut self, thread: &ThreadId) {
        if !self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept) {
            return;
        }
        let Some(row) = Box::pin(self.thread(thread)).await.filter(|row| row.state != ThreadState::Archived) else { return };
        Box::pin(self.kept_hold(thread, &row)).await;
    }

    /// Words a member's stop kept wait, held, until someone acts on the
    /// thread (HC-R2 FU M2): a message of their own (never one the hub
    /// put back, nor one of its own, a job's end told say; anyone's but the
    /// hub's, as before this hold), the held message itself cancelled, or a
    /// turn of it begun. Then the hold kept on disk goes, and the thread runs
    /// as any does: the runner lets the refusal go and asks for a turn on
    /// each of those (Minor 2), so the hold never goes with the refusal
    /// left to the next unrelated release. Another queue edit, a move, or
    /// the thread brought back is no reason to run the words: it stays held.
    ///
    /// The held words cancelled while the refusal stands on another
    /// message (one moved ahead of them, refused at the next look): the
    /// runner lets go only the message it refused, so the refusal goes
    /// here, with the hold, and a turn is asked for (Review 2 A). Never
    /// one its harness's watch holds (Minor 6).
    ///
    /// Nor is a released message's file, opened since, anyone acting: the
    /// hub fetched it, whoever it is posted as, and it waits with the words
    /// held ([`file_came`], and [`QueuedMessage::tells_opened_file`] for the
    /// word of one put back).
    async fn someone_acted(&mut self, thread: &ThreadId, event: &Event) {
        let Some(pending) = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.kept) else {
            return;
        };
        let lifted = match event.kind {
            EventKind::ThreadMessageQueued => {
                if is_hub_requeue_cause(&event.cause) || file_came(event) {
                    return;
                }
                let Some(message) = event.detail["message"].as_str() else { return };
                // Told late: the held message itself, or one queued before
                // the hold was written (a fence holds what waited with it),
                // is no one acting since.
                if pending.queued.as_deref() == Some(message) || event.at < pending.at {
                    return;
                }
                self.thread(thread).await.and_then(|row| row.queued.iter().find(|queued| queued.id == message).map(|queued| !matches!(queued.by, Actor::Hub) && !queued.tells_opened_file())) == Some(true)
            }
            // The runner lets the refusal go only for the message it refused.
            EventKind::ThreadQueuedCancelled => {
                let message = event.detail["message"].as_str();
                !matches!(event.actor, Actor::Hub) && message.is_some() && (message == pending.queued.as_deref() || message == self.refused.get(thread).map(String::as_str))
            }
            // A turn the record started by itself on the hub's own doing
            // (a fence's queue edits: its held words queued, its carry-on
            // taken off, its place cancelled) or as it let the thread in from
            // its queue (room or a resource come) is no one acting: the hold
            // stays, and the turn hands nothing ([`Runner::dispatch`]).
            EventKind::TurnStarted => !matches!(event.actor, Actor::Hub) && !self.let_in.iter().any(|(let_in, cause)| let_in == thread && *cause == event.cause),
            _ => false,
        };
        if !lifted {
            return;
        }
        // Words on disk alone still (their requeue failed): queued now, at
        // the head, as they would have been, before the hold that keeps
        // them goes (Review 1 M2). Under the same id as every try before,
        // so never twice; the runner's arm does not take it as a reason to
        // run (a put-back), and nothing refuses it.
        if words_left(&pending) {
            Box::pin(self.queue_words_left(thread, &pending)).await;
        }
        self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
        if event.kind == EventKind::ThreadQueuedCancelled {
            let message = event.detail["message"].as_str();
            // The message it refused is the runner's to let go, after this.
            if self.refused.get(thread).map(String::as_str) != message && !self.watched(thread) {
                self.unrefuse(thread);
                Box::pin(self.want(thread)).await;
            }
        }
    }

    /// A member's stop of a thread whose cut turn (a run again after a
    /// passing fault, a crash's pickup, a run once more after a refused
    /// sign-in) waited in the queue for room, as the record answered its
    /// cut (`hub.turn_cut` → its place in the queue): the record ended it
    /// before it started, and the message put back at the head for it
    /// (`failed-`, its harness never read it) leaves the queue for good, as
    /// a stop while a run again waits to be handed takes it (B69 R1). Else
    /// the turn's end would want a turn for it again
    /// ([`Runner::after_turn`]). What waits behind it runs as it would; a
    /// wait for the run again, and its run of runs again, go with the turn.
    /// Called after [`Runner::stop_drops_pickup`], so a member's words
    /// folded into that head are queued again as their own first; where
    /// they could not be, the head stays ([`Runner::stop_drops_put_back`]).
    ///
    /// The runner may have asked for a turn for that head already, between
    /// the stop and this: the record applies a member's stop at once, and
    /// a `want` that reads the row after it (the cut turn's own end, read
    /// as the stop lands, on a loaded hub) finds the thread at rest with
    /// the head still queued, so the head waits for room again in a turn of
    /// its own. So too where no message was put back, its harness having
    /// read it: the head was the hub's carry-on then, taken off just before
    /// this ([`Runner::stop_drops_pickup`]). Once the head is gone, either
    /// way (or stays, held), a wait left with nothing that runs by itself
    /// (nothing queued, or only words or a notice the stop kept
    /// ([`Runner::stop_keeps_notice`], held before this), or a refused head)
    /// gives up its place ([`Runner::leave_queue_if_idle`]), as a fenced
    /// pickup's does ([`Runner::fence_waiting_end`]): else the thread waits
    /// for room and, let in, starts an empty turn or runs words that wait
    /// for someone to act, its stop not holding.
    pub(super) async fn stop_drops_cut_head(&mut self, thread: &ThreadId, turn: Option<&str>) {
        self.clear_resume_wait(thread);
        self.clear_resumed(thread);
        if let Some(head) = self.in_flight.get(thread).and_then(|flight| flight.requeued.clone()) {
            self.in_flight.remove(thread);
            Box::pin(self.stop_drops_put_back(thread, head, turn.map(str::to_owned))).await;
        }
        let Some(row) = self.thread(thread).await else { return };
        let kept = self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        let refused_head = row.queued.first().is_some_and(|head| self.refused.get(thread) == Some(&head.id));
        if Box::pin(self.leave_queue_if_idle(thread, &row, &format!("stopped:{}", turn.unwrap_or_default()), kept || refused_head)).await {
            eprintln!("pill-hub: thread {thread} waited for room with nothing to run after its stop; its place is given up");
        }
    }

    /// A member's stop lets go of the message put back at the head of
    /// `thread`'s queue for its run again (`head`), as the stop ended
    /// `turn` (R1, N2): it leaves the queue for good, with what was noted
    /// for it ([`Runner::dequeue_put_back`]). Called after
    /// [`Runner::stop_drops_pickup`]: a head that is the hub's carry-on
    /// still holding someone's words ([`put_back_holds_words`]: their
    /// requeue refused, or the thread archived meanwhile) stays where
    /// [`Runner::forget_pickup`] left it, so those words are never lost;
    /// only its count of tries goes with the run again (B69 FU3). A head
    /// whose row cannot be read stays too, while a hold is kept
    /// ([`stop_spares_head`]).
    pub(super) async fn stop_drops_put_back(&mut self, thread: &ThreadId, head: String, turn: Option<String>) {
        let id = thread.clone();
        // A failed read is told from a thread that is gone, as
        // [`Runner::thread`] does not.
        let queued = match Box::pin(self.record.read_fast(move |store| store.find::<Thread>(id.as_str()))).await {
            Ok(row) => Some(row.map(|row| row.queued).unwrap_or_default()),
            Err(err) => {
                eprintln!("pill-hub: thread {thread}'s queue could not be read as it was stopped: {err}");
                None
            }
        };
        let kept = self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        if stop_spares_head(queued.as_deref(), &head, &self.carry_ons(), kept) {
            self.requeue_tries.remove(&head);
            return;
        }
        Box::pin(self.dequeue_put_back(thread, head, turn)).await;
    }

    /// A member stopped `thread`'s turn (`turn`): kept on disk first, so
    /// neither a crash nor a restart takes it up again; then whatever the
    /// hub held to take it up and has not handed to its node goes: its
    /// carry-on (`again`), the recovery prompt it put in the record's
    /// queue (never a member's message), and a turn kept to take up once
    /// its node is back.
    pub(super) async fn stop_drops_pickup(&mut self, thread: &ThreadId, turn: Option<&str>) {
        if let Some(turn) = turn {
            self.transcripts.set_durable(thread, Meta::UserStopped(Some(turn.to_owned()))).await;
        }
        Box::pin(self.forget_pickup(thread, Forget::Stop)).await;
    }

    /// Lets go of every pickup the hub holds for `thread` and has not
    /// handed to its node ([`Runner::stop_drops_pickup`]): the hub's own
    /// words, never a member's. A carry-on (in memory; kept on disk and lost
    /// from memory with a restart; or folded into the record's queue:
    /// [`Runner::park_pickup`], a cut waiting for room) is told apart by its
    /// words starting with one of the hub's carry-ons ([`hub_prompt_rest`]),
    /// which reads the same after a restart. What follows those words (a
    /// steer folded into it) is kept: queued again as a message of its own,
    /// from whoever wrote it (M1), never lost.
    ///
    /// `why`: on a stop, or the thread archived or parked, the words are held
    /// (a `kept` hold, on disk: M2) until someone acts
    /// ([`Runner::someone_acted`]), so they never run by themselves, after a
    /// restart or a node coming back among others. Past a parked pickup's
    /// time ([`Forget::Expiry`]) they are only queued again: nobody stopped
    /// anything (Minor 1).
    ///
    /// The hold, with the words not in the queue yet, is on disk first;
    /// the words are queued again, each under an id of its own carry-on's;
    /// only then do the hub's words leave the queue (M5, Minor 7): only a
    /// carry-on whose words are queued (now, or by a hub stopped in between:
    /// its id recorded already) leaves it. Words not queued (the record
    /// refused them) stay where they were, the carry-on in the queue and
    /// the words on disk with the hold, and are queued when the thread is
    /// next looked at ([`Runner::kept_hold`]): nothing is queued twice. On
    /// an archived thread nothing is queued (the record would skip it): its
    /// words wait so until it is brought back ([`Runner::finish_kept`]).
    ///
    /// What is kept on disk of words not queued yet is their text alone: a
    /// hub stopped before they were queued queues them again without the
    /// files, tags or channel they came with. Past a parked pickup's time
    /// ([`Forget::Expiry`]), with no hold, words the record refused to queue
    /// stay in their carry-on, in the queue.
    ///
    /// Fenced, or its project stopped, nobody stopped the thread itself: what
    /// a carry-on was told of claims taken is no one's words to hold. Told
    /// only for its turn ([`Steered::turn_words`]), it goes with the hub's
    /// own; told durably, it is queued as the hub's line, held by nothing of
    /// its own ([`Runner::queue_claims_told`]), for its next turn. True where
    /// such a line was queued: a fence asks for that turn.
    pub(super) async fn forget_pickup(&mut self, thread: &ThreadId, why: Forget) -> bool {
        let prompts = self.carry_ons();
        let (sent, pending) = self.transcripts.view(thread).map(|view| (sent_parts(&view.sent).1.to_owned(), view.pending_recovery)).unwrap_or_default();
        let hold = why != Forget::Expiry;
        let apart = matches!(why, Forget::Fence | Forget::Park);
        // What a carry-on says after the hub's words, and what it was told
        // durably of claims taken, where that is queued apart.
        let words_in = |text: &str, turn_words: &[String]| {
            let rest = hub_prompt_rest(text, &prompts)?;
            Some(if apart { claims_told_apart(&without_turn_words(&rest, turn_words)) } else { (rest, String::new()) })
        };
        let mut told_any = false;
        // Only what is needed of the row: a whole one held across the awaits
        // below makes this future (and its poll) needlessly large.
        let (current, queued, archived) = Box::pin(self.thread(thread)).await.map(|row| (row.turn.as_ref().map(|turn| turn.to_string()), row.queued, row.state == ThreadState::Archived)).unwrap_or_default();
        // Whose words were folded into the carry-on, as kept on disk with
        // it: what is noted in memory is gone after a restart.
        let kept_by = |id: &str, held: bool| -> Option<Actor> {
            pending.as_deref().filter(|pending| pending.kept || (held && pending.held) || pending.queued.as_deref() == Some(id)).and_then(|pending| pending.by.clone())
        };
        // The carry-on not handed yet, with what was folded into it: in
        // memory, or as kept on disk when a restart lost it from memory (a
        // carry-on held for its node, or words a stop kept and never queued).
        let mut carried: Option<QueuedMessage> = None;
        if self.again.contains_key(thread) {
            // A held turn's run again, its thread parked, is
            // [`Runner::park_thread`]'s to put back, with its unread message.
            let ours = self.again.get(thread).is_some_and(|again| matches!(again.by, Actor::Hub) && hub_prompt_rest(&again.text, &prompts).is_some() && forget_pickup_takes_again(why, &again.id));
            if ours && !self.again_handed(thread) {
                if let Some(gone) = self.again.remove(thread) {
                    let senders = self.folded_in(thread, &gone);
                    let turn_words = self.clear_steered(thread, &gone.id).map(|noted| noted.turn_words).unwrap_or_default();
                    let (rest, told) = words_in(&gone.text, &turn_words).unwrap_or_default();
                    let rest = self.tell_claims_apart(thread, &gone.id, rest, told, &mut told_any).await;
                    if !rest.is_empty() {
                        let by = sender_of(&senders).or_else(|| kept_by(&gone.id, true)).unwrap_or(Actor::Hub);
                        carried = Some(QueuedMessage { text: rest, by, in_transcript: false, ..gone });
                    }
                }
            }
        } else if let Some(on_disk) = pending.as_deref().filter(|pending| (pending.held && current.as_deref() == Some(pending.turn.as_str())) || (pending.kept && pending.queued.is_none())) {
            let id = format!("{AGAIN}{}", on_disk.seq);
            let handed = sent == id;
            let (rest, told) = match &on_disk.text {
                Some(text) if on_disk.held && !handed => words_in(text, &on_disk.turn_words).unwrap_or_default(),
                Some(text) if !handed => (text.clone(), String::new()),
                _ => Default::default(),
            };
            let rest = self.tell_claims_apart(thread, &id, rest, told, &mut told_any).await;
            if !rest.is_empty() {
                let by = on_disk.by.clone().unwrap_or(Actor::Hub);
                carried = Some(QueuedMessage { text: rest, by, ..recovery_message(id, String::new(), self.clock.now()) });
            }
        }
        let mut kept: Vec<QueuedMessage> = carried.iter().cloned().collect();
        // The hub's carry-ons in the queue, each with whether it holds
        // someone's words.
        let mut ours_queued: Vec<(String, bool)> = Vec::new();
        let turn = current;
        for queued in queued.iter().filter(|queued| is_hub_carry_on(queued, &prompts)) {
            let senders = self.folded_in(thread, queued);
            // What was told only for its turn, noted in memory, or kept on
            // disk with it by a hub restarted since.
            let noted = self.turn_words(thread, &queued.id);
            let kept_with = pending.as_deref().filter(|pending| noted.is_empty() && pending.queued.as_deref() == Some(queued.id.as_str())).map(|pending| pending.turn_words.clone());
            let (rest, told) = words_in(&queued.text, &kept_with.unwrap_or(noted)).unwrap_or_default();
            let rest = self.tell_claims_apart(thread, &queued.id, rest, told, &mut told_any).await;
            ours_queued.push((queued.id.clone(), !rest.is_empty()));
            if !rest.is_empty() {
                let by = sender_of(&senders).or_else(|| kept_by(&queued.id, false)).unwrap_or(Actor::Hub);
                kept.push(QueuedMessage { text: rest, by, in_transcript: false, ..queued.clone() });
            }
        }
        // The hold is on disk before anything moves, with the words of a
        // carry-on that is nowhere else on disk: words queued again are
        // never let run by themselves, nor lost, whatever stops the hub next.
        let mut marker = None;
        if hold && !kept.is_empty() {
            let by = kept.iter().find(|words| !matches!(words.by, Actor::Hub)).map(|words| words.by.clone());
            let seq = carried.as_ref().and_then(|carry| carry.id.strip_prefix(AGAIN)).and_then(|seq| seq.parse().ok()).unwrap_or_default();
            // A hold kept before (one finished now) keeps why it was kept.
            let before = pending.as_deref().filter(|pending| pending.kept).map(|pending| pending.why.clone());
            let kept_hold = PendingRecovery {
                turn: turn.clone().or_else(|| pending.as_deref().map(|pending| pending.turn.clone())).unwrap_or_default(),
                seq,
                at: self.clock.now(),
                why: before.unwrap_or_else(|| match why {
                    Forget::Stop => "a member's stop kept these words".into(),
                    Forget::Fence => "its item's claim settled while its pickup waited".into(),
                    _ => "kept as the thread was archived or parked".into(),
                }),
                text: carried.as_ref().map(|carry| carry.text.clone()),
                kept: true,
                by,
                ..Default::default()
            };
            Box::pin(self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(kept_hold.clone()))))).await;
            // No wake is due for words held for someone to act.
            self.sandbox_parked.remove(thread);
            marker = Some(kept_hold);
        }
        // Each at the head, in turn: the last one queued heads the queue,
        // and is refused, so nothing behind it runs by itself either. Words
        // queued already by a hub stopped in between (the same id, told
        // again a little differently: the record refuses it) are queued all
        // the same. Nothing on an archived thread.
        let mut head = None;
        let mut replayed = false;
        let mut queued_words: Vec<String> = Vec::new();
        if !archived {
            for words in kept.iter().rev() {
                let id = kept_words_id(thread, &words.id, hold);
                match Box::pin(self.requeue(thread, id.clone(), words, true, true)).await {
                    Some(queued) => {
                        self.words_noted_alone(thread, &queued);
                        head = Some(queued);
                    }
                    None if Box::pin(self.recorded(id.clone())).await => replayed = true,
                    None => continue,
                }
                queued_words.push(words.id.clone());
            }
        }
        // Queued already by a hub stopped in between: what heads the queue
        // is held. Never when nothing was queued, now or before: what heads
        // it then is no word of theirs (Review 2 B).
        if marker.is_some() {
            let first = if head.is_none() && replayed { Box::pin(self.thread(thread)).await.and_then(|row| row.queued.first().map(|first| first.id.clone())) } else { None };
            head = held_head(head, replayed, first);
        }
        // Only now the hub's own words leave the queue, and a refusal of
        // one of them with it: a bare carry-on, or one whose words are
        // queued.
        for (id, words) in ours_queued {
            if words && !queued_words.contains(&id) {
                continue;
            }
            if self.refused.get(thread) == Some(&id) {
                self.unrefuse(thread);
            }
            self.clear_steered(thread, &id);
            let sent = Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: id.clone() });
            let _ = Box::pin(self.record.hub(queued_sent_id(thread, turn.as_deref(), &id), sent)).await;
        }
        if let Some(head) = head.as_ref().filter(|_| !archived) {
            self.refused.insert(thread.clone(), head.clone());
        }
        match marker {
            Some(marker) => {
                let carried_queued = carried.as_ref().is_none_or(|carry| queued_words.contains(&carry.id));
                let done = kept_once_queued(marker.clone(), head, carried_queued);
                if done != marker {
                    Box::pin(self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(done))))).await;
                }
            }
            // Nothing of a member's is held now: a pickup kept for it goes.
            // A hold of words kept before stays until someone acts.
            None => {
                if pending.as_deref().is_some_and(|pending| !pending.kept) {
                    Box::pin(self.let_go_of_cut(thread)).await;
                }
            }
        }
        told_any
    }

    /// `told`, what the carry-on `of` of `thread`'s was told durably of
    /// claims taken, queued as a line of its own
    /// ([`Runner::queue_claims_told`]; `told_any` says so), and what is left
    /// of the carry-on to keep: `rest`, with `told` still after it only where
    /// the record did not take the line, so it is never lost.
    async fn tell_claims_apart(&mut self, thread: &ThreadId, of: &str, rest: String, told: String, told_any: &mut bool) -> String {
        if told.is_empty() {
            return rest;
        }
        if Box::pin(self.queue_claims_told(thread, of, told.clone())).await {
            *told_any = true;
            return rest;
        }
        if rest.is_empty() { told } else { format!("{rest}\n\n{told}") }
    }

    /// The end `thread`'s pickup was made from, while the hub holds it in
    /// memory and its node was not handed it: `None` with none, for any
    /// other message run ahead of the queue, and once it was handed
    /// ([`Runner::again_handed`]): a turn its node begins is then its own.
    pub(super) fn pickup_unhanded(&self, thread: &ThreadId) -> Option<u64> {
        let from = carry_on_end(&self.again.get(thread)?.id)?;
        let ours = is_hub_carry_on(self.again.get(thread)?, &self.carry_ons());
        (ours && !self.again_handed(thread)).then_some(from)
    }

    /// Whether the newest turn `view` shows is one `thread`'s node began by
    /// itself after the end its pickup not handed yet was made from
    /// ([`start_supersedes_pickup`]), with nothing handed for the record's
    /// `turn` (a compaction of the hub's own is): that turn overtook the
    /// pickup, and its end is the record's turn's to settle. Never a
    /// compaction lost with its node ([`Runner::compaction_lost`]), whose
    /// late end is its own though nothing is said handed any more.
    pub(super) fn overtaken(&self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, view: &ThreadView) -> bool {
        let put_back = || self.cut_from.get(thread).copied().filter(|_| !self.again.contains_key(thread));
        let Some(from) = self.pickup_unhanded(thread).or_else(put_back) else { return false };
        start_supersedes_pickup(Some(from), view.started_seq) && !sent_for_turn(&view.sent, turn) && self.lost_compactions.get(thread) != Some(&view.started_seq)
    }

    /// [`Runner::overtaken`] by a turn not over yet for the record: open on
    /// its node, or ended there with that end still to be read.
    pub(super) async fn overtaken_now(&self, thread: &ThreadId) -> bool {
        let Some(view) = self.transcripts.view(thread) else { return false };
        if !turn_unsettled(&view) {
            return false;
        }
        let turn = Box::pin(self.thread(thread)).await.and_then(|row| row.turn);
        self.overtaken(thread, turn.as_ref(), &view)
    }

    /// The turn of `thread` its node began at `started` ended at `ended`,
    /// the record's `turn` still running. Where it overtook a pickup the hub
    /// holds, not handed yet (after a crash whose prompt never went in, its
    /// engine runs the steer it could not deliver at once,
    /// `spawn_orphan_redispatch`, well inside the crash's backoff):
    ///
    /// - run to its end (`completed`), it did what the pickup was for: the
    ///   pickup goes, and never runs ahead of the queue after it. Someone's
    ///   words folded into it head the queue, as whoever's they were. Those
    ///   the record would not queue stay in the pickup, in memory and on
    ///   disk, which then runs as it was: none is lost;
    /// - stopped by a member, the pickup goes as at any stop of theirs;
    /// - over any other way, it stays, handed once this turn is over. A turn
    ///   its engine revived as it started is stopped by the hub itself
    ///   ([`Runner::settle`]): its pickup is all that takes it up (HC-R2 C6).
    ///
    /// Called before the record is told the end, which forgets a stop.
    pub(super) async fn overtaking_turn_ended(&mut self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, started: u64, ended: u64, completed: bool) {
        let Some(from) = self.pickup_unhanded(thread).filter(|from| start_supersedes_pickup(Some(*from), started) && started < ended) else { return };
        if self.is_user_stopped(thread, turn) {
            Box::pin(self.forget_pickup(thread, Forget::Stop)).await;
            return;
        }
        if !completed {
            return;
        }
        let Some(gone) = self.again.get(thread).cloned() else { return };
        let pending = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.held && pending.seq == from);
        let noted = self.noted(thread, &gone.id).cloned();
        if let Some((mut words, mut folded)) = parked_run_again_words(&self.carry_ons(), &gone, &self.folded_in(thread, &gone)) {
            // Whose they are is gone from memory after a restart, kept on
            // disk with this very pickup.
            if let Some(by) = pending.as_deref().and_then(|pending| pending.by.clone()).filter(|_| words.by.is_hub()) {
                folded = Folded::of([&by]);
                words.by = by;
            }
            steered_put(&mut self.again_steered, thread, &words.id, Steered { summary: None, folded, ..Default::default() });
            let id = format!("{REQUEUE_PARKED}{thread}:superseded:{}", words.id);
            // Queued already by a hub stopped in between: not queued twice.
            if Box::pin(self.requeue(thread, id.clone(), &words, true, false)).await.is_none() && !Box::pin(self.recorded(id)).await {
                self.clear_steered(thread, &gone.id);
                if let Some(noted) = noted {
                    steered_put(&mut self.again_steered, thread, &gone.id, noted);
                }
                eprintln!("pill-hub: thread {thread}: the words folded into its pickup could not be queued; the pickup is kept with them");
                return;
            }
        }
        self.again.remove(thread);
        self.clear_steered(thread, &gone.id);
        if pending.is_some() {
            Box::pin(self.transcripts.set_durable(thread, Meta::PendingRecovery(None))).await;
        }
        eprintln!("pill-hub: thread {thread}'s node ran a turn of its own to its end (from piece {started}) before its pickup was handed; the pickup is let go");
    }

    /// `thread`'s pickup made from the end at `from`, held in memory, kept
    /// on disk again as it is now: with what was folded into it since, for
    /// the turn the record runs now. Only where it is kept there still.
    pub(super) async fn hold_pickup_again(&mut self, thread: &ThreadId, from: u64) {
        let why = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.held && pending.seq == from).map(|pending| pending.why.clone());
        if let Some(why) = why {
            self.hold_pickup(thread, from, &why).await;
        }
    }

    /// A pickup kept on disk that a turn of its node's own overtook
    /// ([`Runner::overtaken`]), lost from memory with a hub restart: held
    /// again, whatever that turn came to, for its end to settle
    /// ([`Runner::overtaking_turn_ended`]), the next cut to take in with
    /// the words folded into it, or, that turn over already, to be handed.
    /// Never one handed, nor one a member stopped, nor of an earlier turn.
    pub(super) fn recall_overtaken(&mut self, row: &Thread, view: &ThreadView) -> bool {
        let Some(pending) = view.pending_recovery.as_deref().filter(|pending| pending.held) else { return false };
        let turn = pill_proto::TurnId::parse(&pending.turn).ok();
        if self.again.contains_key(&row.id) || !recalls_overtaken(row, view, pending) || self.is_user_stopped(&row.id, turn.as_ref()) || self.is_user_stopped(&row.id, row.turn.as_ref()) {
            return false;
        }
        let id = format!("{AGAIN}{}", pending.seq);
        // Its node just refused it: held again, it would go ahead of what
        // waits behind it and be refused, turn after turn.
        if self.refused.get(&row.id) == Some(&id) {
            return false;
        }
        let text = pending.text.clone().unwrap_or_else(|| self.config.carry_on.clone());
        // Whose words were folded into it, noted again as it is held.
        if let Some(by) = &pending.by {
            self.mark_steered(&row.id, &id, true, Folded::of([&Actor::Hub, by]));
        }
        self.note_turn_words(&row.id, &id, pending.turn_words.clone());
        // The turn that overtook it over for the record: so is its end, even
        // where the hub was killed before that was written down. Left, it
        // would be read as the end of the turn that runs next.
        if !view.turn_open && row.turn.as_ref().is_none_or(|turn| turn.as_str() != pending.turn) {
            self.account_ends_upto(&row.id, None);
        }
        self.again.insert(row.id.clone(), recovery_message(id, text, self.clock.now()));
        eprintln!("pill-hub: thread {}'s pickup, kept on disk, is held again after a restart", row.id);
        true
    }

    /// The pickup of `thread` just held again ([`Runner::recall_overtaken`])
    /// let go instead of handed, its worker's claims all settled or taken
    /// back while the hub or its node was away, no person's words waiting on
    /// it ([`Runner::pickup_fenced_now`]), as [`Runner::restore_held`] does.
    /// Never while the turn that overtook it runs, or its end is still to be
    /// read: that turn is the thread's own to end. Its end is still to be
    /// read only while the record runs the turn it was (`pending.turn`): a
    /// hub killed as it ended may not have written down that it was read.
    /// True where it was let go.
    pub(super) async fn fence_recalled(&mut self, row: &Thread, view: &ThreadView) -> bool {
        let Some(pending) = view.pending_recovery.as_deref() else { return false };
        if view.turn_open || (turn_unsettled(view) && row.turn.as_ref().is_some_and(|turn| turn.as_str() == pending.turn)) {
            return false;
        }
        if !Box::pin(self.pickup_fenced_now(row, pending)).await {
            return false;
        }
        Box::pin(self.fence_pickup(&row.id, PICKUP_FENCED)).await;
        true
    }

    /// Whether the record took a command with this id already (its
    /// `SqliteStore::recorded`), whatever came of it: a requeue told again
    /// a little differently is refused, its words queued the first time it
    /// was told. A first one the record skipped (the thread archived between
    /// the row read and the requeue) reads as taken all the same, so its
    /// words are taken as queued and lost with the carry-on: a narrow race,
    /// not told apart here. False when it cannot be read.
    pub(super) async fn recorded(&self, id: String) -> bool {
        self.record.read_fast(move |store| store.recorded(&id)).await.unwrap_or(false)
    }

    /// What is noted of the words queued again as `id` (Review 1 P2-1): the
    /// note of the carry-on they were folded into moves onto them with the
    /// requeue ([`Runner::requeue`]), but the hub's note stays behind, so
    /// the hub is no sender of theirs and no summary says it resumed. Words
    /// of one sender are tagged as theirs alone; several's stay so noted.
    fn words_noted_alone(&mut self, thread: &ThreadId, id: &str) {
        let Some(noted) = self.clear_steered(thread, id) else { return };
        let mut folded = noted.folded;
        folded.senders.retain(|by| !by.is_hub());
        // Mixed still: noted as several's, with no summary. One sender's
        // words are noted as nothing ([`Runner::mark_steered`] forgets it).
        self.mark_steered(thread, id, false, folded);
    }

    /// Holds `thread`'s queue, as [`Runner::want`] is to ask for its turn,
    /// while words a member's stop kept wait for someone to act (M2), the
    /// hold kept on disk: a node coming back, the routing or an account
    /// changing, or a hub restart lets no turn run them. A hub carry-on
    /// still beside them, or kept words not queued yet (a hub stopped in
    /// the middle of [`Runner::forget_pickup`]: M5), is let go or queued
    /// first, as it would have been. True while it holds.
    pub(super) async fn kept_hold(&mut self, thread: &ThreadId, row: &Thread) -> bool {
        let Some(pending) = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.kept) else {
            return false;
        };
        let prompts = self.carry_ons();
        let unfinished = words_left(&pending);
        let head = if unfinished || row.queued.iter().any(|queued| is_hub_carry_on(queued, &prompts)) {
            Box::pin(self.forget_pickup(thread, Forget::Stop)).await;
            if !self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept) {
                return false;
            }
            Box::pin(self.thread(thread)).await.and_then(|row| row.queued.first().map(|first| first.id.clone()))
        } else {
            row.queued.first().map(|first| first.id.clone())
        };
        match head {
            Some(head) => {
                self.refused.insert(thread.clone(), head);
                true
            }
            // Nothing is left to hold, unless its words are on disk still,
            // never queued (the record refused them): they are kept, and
            // queued when it is next looked at (Review 2 B).
            None => {
                if self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept && words_left(&pending)) {
                    return true;
                }
                Box::pin(self.transcripts.set_durable(thread, Meta::PendingRecovery(None))).await;
                false
            }
        }
    }

    /// The hub's carry-ons, as its settings say them: what a cut, a crash
    /// or a restart's pickup ([`Config::carry_on`]), a passing provider
    /// fault ([`Config::transient_again`]), a refused sign-in
    /// ([`Config::signin_again`]), a file its provider could not decode
    /// ([`FILE_DECODE_AGAIN`]), a blocked reply
    /// ([`CONTENT_BLOCKED_AGAIN`]), a turn never answered
    /// ([`SILENCE_AGAIN`]), Pill's gateway relay or its sign-in away
    /// ([`GATEWAY_RELAY_AGAIN`], [`GATEWAY_AUTH_AGAIN`]), a lease moved off
    /// ([`LEASE_ROTATED_AGAIN`]) or lapsed on its node
    /// ([`LEASE_EXPIRED_AGAIN`]) and an MCP server that failed to start
    /// ([`MCP_INIT_AGAIN`]) are told.
    pub(super) fn carry_ons(&self) -> [String; 11] {
        carry_ons_of(&self.config)
    }

    /// The newest progress of the turn of `thread` that began at `started`,
    /// strictly before piece `before`, past the last progress counted
    /// ([`progress_in`]). Its error streamed as its reply is not progress.
    pub(super) async fn progress_since(&self, thread: &ThreadId, started: u64, before: u64, error: Option<&str>) -> Option<u64> {
        let counted = self.transcripts.view(thread).and_then(|view| view.resumed).map_or(0, |kept| kept.progress_seq);
        let after = started.saturating_sub(1).max(counted);
        if before <= after + 1 {
            return None;
        }
        if before - after - 1 > PROGRESS_READ_MOST {
            return Some(before - 1);
        }
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.map(str::to_owned));
        let limit = (before - after - 1) as usize;
        tokio::task::spawn_blocking(move || transcripts.read(&id, after, limit, false).ok().and_then(|pieces| progress_in(&pieces, after, before, error.as_deref())))
            .await
            .ok()
            .flatten()
    }

    /// The crash-loop guard for `thread` at piece `seq`, kept on disk when
    /// it is taken up again ([`crash_step`]).
    pub(super) async fn count_crash(&self, thread: &ThreadId, seq: u64, progress: Option<u64>, marks_end: bool) -> CrashStep {
        let kept = self.transcripts.view(thread).and_then(|view| view.resumed);
        let limits = CrashLimits { in_a_row: self.config.max_crash_resumes, in_all: self.config.max_total_crash_resumes };
        let step = crash_step(kept, seq, progress, limits, self.clock.now().max(0) as u64, marks_end);
        if let CrashStep::Resume(next) = step {
            self.transcripts.set_durable(thread, Meta::Resumed(Some(next))).await;
        }
        step
    }

    /// Its crashes are spent: one short note, the only thing a person is
    /// told of a recovery. Every thread that sees this one reads it, so it
    /// never says why: `error` may name the machine, and is told on the
    /// thread itself, to each reader as it may be ([`pill_record::notice_told`]
    /// for a note from before).
    pub(super) async fn tell_crash_spent(&self, thread: &ThreadId, seq: u64, error: &str, kept: KeptResume) {
        let said: String = error.lines().next().unwrap_or_default().chars().take(200).collect();
        let row = self.thread(thread).await;
        let label = thread_label(row.as_ref());
        let project = row.and_then(|row| row.project);
        let in_all = kept.total_crashes >= self.config.max_total_crash_resumes;
        let crashes = if in_all { kept.total_crashes } else { kept.crash_count };
        eprintln!("pill-hub: thread {thread} crashed again ({said}), {crashes} {}; it is not taken up again by itself", if in_all { "in all" } else { "in a row with no progress" });
        let text = pill_record::crash_spent_words(&label, crashes.into(), in_all);
        let key = format!("{}{thread}:{seq}", pill_record::CRASH_SPENT);
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project, thread: Some(thread.clone()), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            notice_not_posted(&err);
        }
    }

    /// A turn that failed at `seq` because its harness's process ended
    /// under it ([`is_unplanned_crash`], C4) is taken up again on a fresh
    /// process, silently: its run epoch moves on (`hub.turn_cut`, a new
    /// turn id, so nothing the crashed run still says lands in the new
    /// one), and it is told [`Config::carry_on`] as the hub's own message,
    /// its steers folded in; or, when its harness never read its message
    /// (`unanswered`), with that message as it came. After a wait that
    /// doubles with each crash in a row with no progress ([`crash_wait`]),
    /// within the guard's limits ([`crash_step`]). Never a turn someone
    /// stopped. False when it is not taken up again.
    pub(super) async fn resume_crash(&mut self, thread: &ThreadId, seq: u64, error: &str, unanswered: Option<&QueuedMessage>) -> bool {
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running && row.turn.is_some()) else {
            return false;
        };
        if self.is_user_stopped(thread, row.turn.as_ref()) {
            return false;
        }
        let kept = self.transcripts.view(thread).and_then(|view| view.resumed);
        // Taken up again from this very end already: what it was taken up
        // as goes on, never cut a second time.
        if kept.is_some_and(|kept| kept.seq == seq) {
            return true;
        }
        let started = self.transcripts.view(thread).map_or(0, |view| view.started_seq);
        let progress = self.progress_since(thread, started, seq, Some(error)).await;
        let next = match self.count_crash(thread, seq, progress, true).await {
            CrashStep::Resume(next) => next,
            CrashStep::Spent(spent) => {
                self.tell_crash_spent(thread, seq, error, spent).await;
                return false;
            }
        };
        let said: String = error.lines().next().unwrap_or_default().chars().take(300).collect();
        let (attempt, most) = (next.crash_count, self.config.max_crash_resumes);
        let reason = format!("its harness exited unexpectedly ({said}); it picks up again on a fresh process ({attempt} of {most} with no progress)");
        let again = match unanswered {
            Some(message) => self.cut_requeued(thread, seq, reason, message, "requeue-crash").await,
            None => {
                let text = self.config.carry_on.clone();
                self.cut_as(thread, seq, Some(reason), text).await
            }
        };
        if !again {
            // Not cut: as it was, so the end that follows clears it.
            self.transcripts.set_durable(thread, Meta::Resumed(kept)).await;
            return false;
        }
        let wait = crash_wait(attempt, Duration::from_millis(self.config.crash_resume_ms), Duration::from_millis(self.config.retry_most_ms));
        if !wait.is_zero() {
            // No epoch: a crash's pickup, never fenced as a run again after
            // a passing fault is; one such waiting before it is let go.
            self.set_resume_wait(thread, tokio::time::Instant::now() + wait, None);
            self.later(wait, Msg::ResumeDue { thread: thread.clone(), epoch: None });
        }
        let kill = crash_kill_said(error);
        eprintln!("pill-hub: thread {thread}'s harness crashed ({said}){kill}; picking it up again on a fresh process in {}ms ({attempt} of {most} with no progress)", wait.as_millis());
        true
    }

    /// Spreads the threads a node or hub that came back takes up again
    /// ([`Runner::settle`], [`Runner::recover_pending`]): the `nth` in
    /// Ranked Outcomes order is handed `recovery_stagger_ms` after the one
    /// before it, so a reboot never starts every harness at once.
    pub(super) fn stagger(&mut self, thread: &ThreadId, nth: usize) {
        let wait = Duration::from_millis(self.config.recovery_stagger_ms.saturating_mul(nth as u64));
        if wait.is_zero() {
            return;
        }
        let due = tokio::time::Instant::now() + wait;
        // Never sooner than a wait it has already; later than a run
        // again's own wait, it keeps its epoch, so the stagger never hands
        // it past the fence it is bound to.
        let Some(epoch) = staggered_wake(self.resume_after.get(thread).copied(), due, self.resume_epochs.get(thread)) else { return };
        self.set_resume_wait(thread, due, epoch.clone());
        self.later(wait, Msg::ResumeDue { thread: thread.clone(), epoch });
    }

    /// `threads` in Ranked Outcomes order ([`recovery_order`]), read from
    /// the record. Unread, they keep their ids' order.
    pub(super) async fn in_recovery_order(&self, threads: Vec<ThreadId>) -> Vec<ThreadId> {
        if threads.len() < 2 {
            return threads;
        }
        let asked = threads.clone();
        let ranked = self
            .record
            .read(move |store| {
                let mut ranked = Vec::with_capacity(asked.len());
                for thread in asked {
                    let row = store.find::<Thread>(thread.as_str())?;
                    let mut rank: Option<Rank> = None;
                    let mut member_waiting = false;
                    if let Some(row) = row {
                        member_waiting = row.queued.iter().any(|message| matches!(message.by, Actor::Member { .. }));
                        for outcome in &row.outcomes {
                            if let Some(outcome) = store.find::<Outcome>(outcome.as_str())?.filter(|outcome| outcome.state == OutcomeState::Open) {
                                if rank.as_ref().is_none_or(|best| outcome.rank < *best) {
                                    rank = Some(outcome.rank);
                                }
                            }
                        }
                    }
                    ranked.push(RecoveryRank { thread, rank, member_waiting });
                }
                Ok(ranked)
            })
            .await;
        match ranked {
            Ok(ranked) => recovery_order(ranked),
            Err(_) => {
                let mut threads = threads;
                threads.sort_by(|a, b| a.as_str().cmp(b.as_str()));
                threads
            }
        }
    }

    /// A running thread whose last turn the hub cut and whose carry-on was
    /// lost with a hub restart ([`Runner::orphaned_by_cut`], C6): taken up
    /// again with [`Config::carry_on`] rather than ended, unless it was
    /// stopped, or its boots are spent (said once, here).
    pub(super) async fn recover_orphan(&mut self, row: &Thread, view: &ThreadView) -> Pickup {
        if self.is_user_stopped(&row.id, row.turn.as_ref()) {
            return Pickup::Not;
        }
        let seq = view.cut_seq.max(view.ended_seq);
        let progress = self.progress_since(&row.id, view.started_seq, view.last_seq + 1, view.error.as_deref()).await;
        if let CrashStep::Spent(spent) = self.count_crash(&row.id, seq, progress, false).await {
            self.tell_crash_spent(&row.id, seq, "its hub or node restarted again and again in the middle of the turn", spent).await;
            return Pickup::Spent;
        }
        let message = recovery_message(format!("{AGAIN}{seq}"), self.config.carry_on.clone(), self.clock.now());
        self.clear_steered(&row.id, &message.id);
        self.again.insert(row.id.clone(), message);
        eprintln!("pill-hub: thread {}'s cut turn lost its carry-on with a restart; picking it up again", row.id);
        Pickup::Again
    }

    /// The cut `thread` was just taken up from at `seq` (`cut_as`), its
    /// carry-on held in memory to be handed: kept on disk until its node
    /// begins it ([`PendingRecovery::held`]), so a hub stopped first (a
    /// drain that took the node's cut in, a crash) hands it once it is back
    /// rather than leave the turn to end with nothing to start it.
    pub(super) async fn hold_pickup(&mut self, thread: &ThreadId, seq: u64, why: &str) {
        let Some(carry) = self.again.get(thread).filter(|carry| carry.id == format!("{AGAIN}{seq}")).cloned() else { return };
        let Some(turn) = self.thread(thread).await.and_then(|row| row.turn) else { return };
        // Whose words were folded into it, kept with it (M1): a restart
        // loses what is noted in memory.
        let kept = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.held && pending.seq == seq);
        let by = sender_of(&self.folded_in(thread, &carry)).or_else(|| kept.and_then(|kept| kept.by.clone()));
        // The claims it is fenced by when it is taken up after a restart
        // ([`Runner::restore_held`]): those its run again is bound to, else
        // those it holds now.
        let claims = match self.resume_epochs.get(thread).filter(|epoch| !epoch.claims.is_empty()) {
            Some(epoch) => epoch.claims.clone(),
            None => self.open_claims_of(thread).await,
        };
        let pending = PendingRecovery { turn: turn.to_string(), seq, at: self.clock.now(), why: why.to_owned(), held: true, turn_words: self.turn_words(thread, &carry.id), text: Some(carry.text), by, claims: Some(claims), ..Default::default() };
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(pending)))).await;
    }

    /// The cut `thread` was just taken up from at `seq` waits in the queue
    /// for a resource (`cut_as`, `Output::Queued`): its carry-on goes to the
    /// head of its queue in the record ([`Runner::keep_carry_on`]), and who
    /// wrote the words folded into it is kept on disk with its id there
    /// ([`PendingRecovery::folded`], M1), so a stop after a restart keeps
    /// them as theirs: the very message it was queued as, never another
    /// carry-on of the queue's (Review 2 E).
    pub(super) async fn keep_room_wait_carry_on(&mut self, thread: &ThreadId, seq: u64) {
        let by = self.again.get(thread).and_then(|again| sender_of(&self.folded_in(thread, again)));
        let Some(queued) = Box::pin(self.keep_carry_on(thread, seq)).await else { return };
        let Some(by) = by else {
            // What is held on disk still is of a pickup from an end before
            // this one, taken into it (this cut's own is never held: it
            // went to the queue): left, a restart would run it once more.
            if self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.held && pending.seq <= seq) {
                self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
            }
            return;
        };
        let turn = Box::pin(self.thread(thread)).await.and_then(|row| row.turn).map(|turn| turn.to_string()).unwrap_or_default();
        let pending = PendingRecovery { turn, seq, at: self.clock.now(), why: "its carry-on waits for room".into(), folded: true, turn_words: self.turn_words(thread, &queued), queued: Some(queued), by: Some(by), ..Default::default() };
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(pending)))).await;
    }

    /// `thread`'s carry-on kept on disk ([`Runner::hold_pickup`]) and lost
    /// from memory (a hub restarted before handing it), for the turn the
    /// record runs now: held again, to be handed. One handed already (its
    /// node took it, `Meta::Sent`) is the watch's: only `rehand` (the watch
    /// found it never began, its node gone with the hub) hands it again,
    /// within the crash guard's limits. `Again` when it is held again;
    /// `Spent` when the guard says no more (said once); `Not` when there is
    /// nothing to take up (still held in memory, handed and not to hand
    /// again, another turn runs, or it was stopped), letting a stale one go.
    pub(super) async fn restore_held(&mut self, row: &Thread, view: &ThreadView, rehand: bool) -> Pickup {
        let Some(pending) = view.pending_recovery.as_deref().filter(|pending| pending.held) else { return Pickup::Not };
        // Still held in memory: nothing was lost.
        if self.again.contains_key(&row.id) {
            return Pickup::Not;
        }
        // Running, or its turn waits for room: either way the record's turn
        // the carry-on is for.
        let current = matches!(row.state, ThreadState::Running | ThreadState::Queued) && row.turn.as_ref().is_some_and(|turn| turn.as_str() == pending.turn);
        if !current || self.is_user_stopped(&row.id, row.turn.as_ref()) {
            self.transcripts.set_durable(&row.id, Meta::PendingRecovery(None)).await;
            return Pickup::Not;
        }
        let id = format!("{AGAIN}{}", pending.seq);
        let handed = sent_parts(&view.sent).1 == id;
        // Handed already: the watch's, which hands it again (`rehand`) only
        // once it finds it never began; its node may begin it meanwhile.
        if handed && !rehand {
            return Pickup::Not;
        }
        // Its worker's claims all settled or taken back while the hub or
        // its node was away, no person's words waiting on it: never held
        // again, its turn ended here.
        if Box::pin(self.pickup_fenced_now(row, pending)).await {
            Box::pin(self.fence_pickup(&row.id, PICKUP_FENCED)).await;
            return Pickup::Fenced;
        }
        if handed {
            let progress = self.progress_since(&row.id, view.started_seq, view.last_seq + 1, view.error.as_deref()).await;
            if let CrashStep::Spent(spent) = self.count_crash(&row.id, pending.seq, progress, false).await {
                self.tell_crash_spent(&row.id, pending.seq, &pending.why, spent).await;
                self.transcripts.set_durable(&row.id, Meta::PendingRecovery(None)).await;
                return Pickup::Spent;
            }
        }
        let text = pending.text.clone().unwrap_or_else(|| self.config.carry_on.clone());
        // Whose words were folded into it, noted again (M1): what waits on a
        // person is never fenced, though this run stops before it is read.
        if let Some(by) = &pending.by {
            self.mark_steered(&row.id, &id, true, Folded::of([&Actor::Hub, by]));
        }
        self.note_turn_words(&row.id, &id, pending.turn_words.clone());
        self.again.insert(row.id.clone(), recovery_message(id, text, self.clock.now()));
        eprintln!("pill-hub: thread {}'s carry-on, kept on disk, is handed again after a restart", row.id);
        Pickup::Again
    }

    /// Whether `thread`'s node came back, on the connection it has now,
    /// saying the thread is not live there, and nothing was handed it for
    /// the thread on that connection since ([`Runner::handed`]): what it
    /// was handed before (kept as handed on disk, `Meta::Sent`, or sent to
    /// a connection gone with a restart) never began there, and never will
    /// (Track C, HC-R2 C6). Never with a turn open, nor for a node that
    /// said nothing of what is live (an older node: its watch waits as it
    /// did), nor for one the thread is live on.
    pub(super) fn back_without(&self, thread: &ThreadId, view: &ThreadView) -> bool {
        if view.turn_open {
            return false;
        }
        let Some(node) = view.runner() else { return false };
        let Some(connection) = self.outbox.connection(&node) else { return false };
        let Some((said_on, live)) = self.back_live.get(&node) else { return false };
        let handed_here = self.handed.get(thread).is_some_and(|(to, on, _, _)| *to == node && *on == connection);
        came_back_without(*said_on, connection, live.contains(thread), handed_here)
    }

    /// A turn of `thread` began on its node: a carry-on kept on disk for
    /// it has been handed ([`Runner::hold_pickup`]), or one parked in its
    /// queue taken ([`Runner::park_pickup`]).
    pub(super) fn pickup_begun(&self, thread: &ThreadId) {
        if self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.held || pending.parked || pending.folded) {
            self.transcripts.set(thread, Meta::PendingRecovery(None));
        }
    }

    /// `thread` holds a pickup not handed yet (a carry-on, or a wait before
    /// it is handed: a crash's backoff, a reboot's stagger) as its turn is
    /// to end for want of its node (`on_away`, `on_no_node`): the carry-on
    /// goes to the head of its queue in the record, so the turn taken up
    /// once a node is there runs it, and true, so nobody is told the turn
    /// was interrupted. Never one a member stopped.
    ///
    /// A carry-on parked so and let out again with no node there (HC-R2 FU
    /// R1: a refusal is let go by any node coming back, the routing or an
    /// account changing, a hub restart or a new message), or one folded in
    /// while it waited for room and let in while its node is away, heads
    /// the queue as the turn ends: held the same, refused again, with no
    /// notice. Parked, it is kept on disk (R2): let go past its time to
    /// live with one note ([`Runner::expire_parked`]), whether or not the
    /// hub restarted meanwhile, and a thread in a cloud sandbox wakes it
    /// again now and then ([`Runner::wake_parked`]).
    ///
    /// Not for a worker every claim of which settled or was taken back
    /// while its pickup waited, no person's words waiting on it: by the
    /// claims its run again was bound to ([`Runner::resume_fenced`]), or
    /// those kept with it as it parked before ([`pickup_fenced`]). Then it
    /// is let go here for good ([`Runner::fence_pickup`]: its turn ended,
    /// what is kept of it on disk cleared, its pure carry-on off its
    /// queue), and its caller ends, restores and tells nothing more
    /// ([`ParkOutcome::Fenced`]). Parked, the claims it holds are kept with
    /// it, so claims that settle while its node stays away fence it too.
    ///
    /// `away`: its node went away past its time ([`Runner::on_away`]), not
    /// merely none there to start it ([`Runner::on_no_node`]): holding no
    /// claim now, it may have held one whose lease lapsed in the moments
    /// before, so none known is kept ([`pickup_fenced`]'s grace window).
    pub(super) async fn park_pickup(&mut self, thread: &ThreadId, row: &Thread, key: u64, away: bool) -> ParkOutcome {
        let prompts = self.carry_ons();
        let queued = row.queued.first().is_some_and(|first| is_hub_carry_on(first, &prompts));
        let held = (self.again.contains_key(thread) && !self.again_handed(thread)) || self.resume_after.contains_key(thread) || queued;
        if !held || self.is_user_stopped(thread, row.turn.as_ref()) {
            return ParkOutcome::NotHeld;
        }
        // Bound to the claims it held as it faulted: checked before its
        // wait and epoch go, never parked past its fence.
        let epoch = self.resume_epochs.get(thread).cloned();
        if let Some(epoch) = &epoch {
            if Box::pin(self.resume_fenced(row, &epoch.claims)).await {
                Box::pin(self.fence_resumed(thread)).await;
                return ParkOutcome::Fenced;
            }
        }
        // Parked before, and let out again with no node there (a restart,
        // the routing changing): checked by the claims kept with it.
        let kept_before = self.transcripts.view(thread).and_then(|view| view.pending_recovery);
        // A carry-on held for its node as it was cut: the claims kept then.
        let held_claims = kept_before.as_deref().filter(|pending| pending.held).and_then(|pending| pending.claims.clone());
        let before_parked = kept_before.filter(|pending| pending.parked && row.queued.first().is_some_and(|head| pending.queued.as_deref() == Some(head.id.as_str())));
        // Verified clear of its fence, one kept with no claims known parks
        // again with the claims its thread holds now (Review 1 Minor 1).
        let mut pinned = None;
        if let Some(before) = before_parked.as_deref() {
            let check = Box::pin(self.pickup_fence_check(row, before)).await;
            if check == Some(PickupCheck::Fenced) {
                Box::pin(self.fence_pickup(thread, PICKUP_FENCED)).await;
                return ParkOutcome::Fenced;
            }
            pinned = pinned_claims(before, check.as_ref());
        }
        self.clear_resume_wait(thread);
        // Whose words were folded into it, before it leaves memory (M1).
        let mut by = self.again.get(thread).and_then(|again| sender_of(&self.folded_in(thread, again)));
        // Queued under a put-back's id: its being queued is no reason to
        // try it again ([`REQUEUE_FAILED`]), so it stays refused until a
        // node is back and the thread is looked at again.
        if self.again.contains_key(thread) {
            self.keep_carry_on_as(thread, format!("{REQUEUE_FAILED}park:{thread}:{key}")).await;
        }
        let now = self.thread(thread).await;
        let head = now.as_ref().and_then(|row| row.queued.first().cloned());
        let view = self.transcripts.view(thread).unwrap_or_default();
        // Whether a wake of its cloud sandbox was armed for it: only then is
        // it held as parked for its sandbox (`sandbox_parked`); a machine's
        // waits for its node to come back.
        let mut sandbox_wake = false;
        match head.as_ref().filter(|head| is_hub_carry_on(head, &prompts)) {
            Some(carry) => {
                if by.is_none() {
                    by = sender_of(&self.folded_in(thread, carry));
                }
                // Who wrote what was folded into it, kept on disk with its id
                // (parked before, or folded in while it waited for room).
                let same = view.pending_recovery.as_deref().filter(|pending| pending.queued.as_deref() == Some(carry.id.as_str()));
                if by.is_none() {
                    by = same.and_then(|pending| pending.by.clone());
                }
                // Parked before as it is now: its time to live and its wakes
                // go on from then. A carry-on that waited for room parks for
                // the first time now: its wait for room is no wait for a node.
                let before = same.filter(|pending| pending.parked).cloned();
                // The claims it is fenced by while it waits: those its run
                // again was bound to, else those kept as it parked before or
                // as its carry-on was held, else those it holds now (none
                // known as its node went away holding none).
                let claims = match epoch.as_ref().filter(|epoch| !epoch.claims.is_empty()) {
                    Some(epoch) => Some(epoch.claims.clone()),
                    None => match before.as_ref().map(|before| before.claims.clone().or_else(|| pinned.clone())).or_else(|| held_claims.clone().map(Some)) {
                        Some(kept) => kept,
                        None => {
                            let now = Box::pin(self.open_claims_of(thread)).await;
                            (!(away && now.is_empty())).then_some(now)
                        }
                    },
                };
                let pending = PendingRecovery {
                    turn: before.as_ref().map(|before| before.turn.clone()).or_else(|| row.turn.as_ref().map(|turn| turn.to_string())).unwrap_or_default(),
                    seq: before.as_ref().map_or(key, |before| before.seq),
                    at: before.as_ref().map_or_else(|| self.clock.now(), |before| before.at),
                    why: "its node could not be reached".into(),
                    parked: true,
                    queued: Some(carry.id.clone()),
                    by: by.or_else(|| before.as_ref().and_then(|before| before.by.clone())),
                    turn_words: Some(self.turn_words(thread, &carry.id)).filter(|noted| !noted.is_empty()).or_else(|| same.map(|pending| pending.turn_words.clone())).unwrap_or_default(),
                    wakes: before.as_ref().map_or(0, |before| before.wakes),
                    claims,
                    ..Default::default()
                };
                self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(pending.clone())))).await;
                sandbox_wake = self.wake_sandbox_later(thread, row, pending.wakes).await;
            }
            // Its carry-on could not be queued (kept in memory, for its next
            // turn): nothing on disk stands for it.
            None => {
                if view.pending_recovery.as_deref().is_some_and(|pending| pending.held) {
                    self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
                }
            }
        }
        // Not run again by itself until a node is there to take it.
        if let Some(head) = head {
            if sandbox_wake {
                self.sandbox_parked.insert(thread.clone(), head.id.clone());
            }
            self.refused.insert(thread.clone(), head.id);
        }
        eprintln!("pill-hub: thread {thread}'s pickup waits in its queue for its node");
        ParkOutcome::Parked
    }

    /// `thread`'s carry-on parked in its queue (its row `row`), its
    /// worker's claims all settled while it waited: let go for good
    /// ([`Runner::fence_pickup`]). The hub's words leave its queue; words of
    /// someone else's folded into them stay, held until someone acts, so
    /// the refusals a node's welcome lets go never run them; a turn let out
    /// for it (waiting for a node) ends here. Its sandbox is never woken for
    /// it.
    pub(super) async fn fence_parked(&mut self, thread: &ThreadId, row: &Thread) {
        eprintln!("pill-hub: thread {thread}'s parked pickup ({}) is let go: {PICKUP_FENCED}", row.state.as_str());
        Box::pin(self.fence_pickup(thread, PICKUP_FENCED)).await;
    }

    /// A pickup of `thread` (its row `row`) waiting on a cloud sandbox that
    /// only a turn's dispatch wakes or makes again: tried again
    /// ([`Msg::ParkedWake`]) after a wait that starts at
    /// `sandbox_wake_retry_ms` (never at `no_node_ms`, how long a turn waits
    /// for a node) and doubles with each of its `wakes` tries
    /// ([`parked_wake_wait`]). Nothing for a thread on a node,
    /// which its node coming back lets out, nor for one its harness's watch
    /// waits on (a limit or an outage: a node coming back sends nothing into
    /// it either). True when a wake is set.
    /// Never one whose sandbox a member stopped, nor a sub-agent run over
    /// another thread's link ([`Runner::may_wake_sandbox`]).
    pub(super) async fn wake_sandbox_later(&self, thread: &ThreadId, row: &Thread, wakes: u8) -> bool {
        self.wake_sandbox_in(thread, row, wakes, Duration::ZERO).await
    }

    /// [`Runner::wake_sandbox_later`], `extra` later still.
    async fn wake_sandbox_in(&self, thread: &ThreadId, row: &Thread, wakes: u8, extra: Duration) -> bool {
        if !self.wakes_sandbox(thread, row).await {
            return false;
        }
        let base = Duration::from_millis(self.config.sandbox_wake_retry_ms.max(self.config.crash_resume_ms).max(1));
        let wait = parked_wake_wait(wakes, base, Duration::from_millis(self.config.retry_most_ms)).saturating_add(extra);
        self.later(wait, Msg::ParkedWake { thread: thread.clone(), wakes });
        // Numbered as the wake itself says it once due (`try 1`, the first).
        eprintln!("pill-hub: thread {thread}'s sandbox is woken for it again in {}ms (retry #{})", wait.as_millis(), wakes.saturating_add(1));
        true
    }

    /// Whether the hub wakes a cloud sandbox for `thread` (its row `row`)
    /// by itself ([`Runner::wake_sandbox_later`]).
    async fn wakes_sandbox(&self, thread: &ThreadId, row: &Thread) -> bool {
        !self.watched(thread) && self.may_wake_sandbox(thread) && self.sandbox_held(thread, row).await
    }

    /// Whether a member stopped `thread`'s sandbox and nothing reached it
    /// since (HC-R2 FU-2 P2-1): its stop is never undone by the hub. What
    /// it cut stays kept for its next turn, a member's wake or its link
    /// coming back ([`Runner::recover_pending`]).
    pub(super) fn sandbox_member_stopped(&self, thread: &ThreadId) -> bool {
        self.sandbox_links.as_ref().is_some_and(|links| links.is_member_stopped(thread))
    }

    /// Whether `thread` is a sub-agent another thread's sandbox link was
    /// given leave to run (HC-R2 FU-2 P2-2): its run is its parent's
    /// agent's, taken up with that parent, never on its own (nor in a
    /// sandbox of its own). A helper thread with a sandbox of its own is
    /// none.
    pub(super) fn is_link_helper(&self, thread: &ThreadId) -> bool {
        let Some(link) = self.sandbox_links.as_ref().and_then(|links| links.helper_link(thread)) else { return false };
        // Still run over that link: one run since in a sandbox of its own
        // (a stale row of the link's, kept until the link is forgotten) is
        // its own to take up.
        self.transcripts.view(thread).is_some_and(|view| view.runner().as_ref() == Some(&link))
    }

    /// Whether the hub may wake `thread`'s cloud sandbox by itself for a
    /// pickup: never one a member stopped, nor a link's sub-agent.
    fn may_wake_sandbox(&self, thread: &ThreadId) -> bool {
        !self.sandbox_member_stopped(thread) && !self.is_link_helper(thread)
    }

    /// Lifts `thread`'s refusal and asks for its turn, whose dispatch wakes
    /// or makes its cloud sandbox again ([`Runner::wake_sandbox_later`]).
    /// Never for one its harness's watch waits on.
    pub(super) async fn try_sandbox_again(&mut self, thread: &ThreadId) {
        if self.watched(thread) {
            return;
        }
        self.unrefuse(thread);
        Box::pin(self.want(thread)).await;
    }

    /// Whether `thread`'s harness's watch waits on it (a limit, an outage):
    /// its refusal is the watch's to lift (Minor 6).
    fn watched(&self, thread: &ThreadId) -> bool {
        self.limit_watch.is_watching(thread) || self.limit_watch.is_outage_parked(thread)
    }

    /// Whether `thread` (its row `row`) runs in a cloud sandbox: where its
    /// dispatch places it says so (its own target, else its role's, its
    /// project's or the workspace's: [`crate::targets::placing`]); naming
    /// none, a sandbox bound to it does.
    pub(super) async fn sandbox_held(&self, thread: &ThreadId, row: &Thread) -> bool {
        use pill_proto::targets::ExecTarget;
        let of = row.clone();
        match self.record.read(move |store| crate::targets::placing(store, &of)).await {
            Ok(Some(placing)) => matches!(placing.target, ExecTarget::Sandbox { .. } | ExecTarget::SandboxAuto | ExecTarget::SandboxChain { .. }),
            _ => self.sandbox_links.as_ref().is_some_and(|links| links.binding(thread).is_some()),
        }
    }

    /// A parked pickup of a thread in a cloud sandbox is due to be tried
    /// again (R2, [`Msg::ParkedWake`]): a sandbox gone with its link comes
    /// back only when a turn's dispatch wakes or makes it, which its
    /// refusal holds back. So the refusal is lifted and a turn asked for:
    /// its dispatch wakes the sandbox, and should that fail it parks again
    /// ([`Runner::park_pickup`]) and waits longer, until its time to live
    /// is out ([`parked_wake_step`]). Not when it moved on: its carry-on ran
    /// or left the queue, a turn of its runs already, a later wake is set,
    /// it runs on a machine now, or its harness's watch waits on it.
    pub(super) async fn wake_parked(&mut self, thread: &ThreadId, wakes: u8) {
        let pending = self.transcripts.view(thread).and_then(|view| view.pending_recovery);
        // A stale wake (a later one is set, or nothing waits): nothing is
        // read for it, where it runs least of all (Review 2 E).
        if !pending.as_deref().is_some_and(|pending| pending.wakes == wakes) {
            return;
        }
        let row = self.thread(thread).await;
        let busy = row.as_ref().is_none_or(|row| matches!(row.state, ThreadState::Running | ThreadState::Queued));
        let in_sandbox = match &row {
            Some(row) => self.sandbox_held(thread, row).await,
            None => false,
        };
        let ttl = self.config.pending_recovery_ttl_ms;
        // Its worker's claims, looked at only for a wake that could go on.
        // Never someone's unbegun message (`unstarted`), nor words a stop
        // kept: neither is a pickup of the hub's.
        // `None`: not looked at (or the record did not answer).
        let check = match (&row, pending.as_deref()) {
            (Some(row), Some(kept)) if !busy && in_sandbox && (kept.parked || (!kept.held && !kept.folded)) && !kept.unstarted && !kept.kept && kept.wakes == wakes => Box::pin(self.pickup_fence_check(row, kept)).await,
            _ => None,
        };
        let fenced = check == Some(PickupCheck::Fenced);
        match parked_wake_step(pending.as_deref(), wakes, busy, in_sandbox, self.watched(thread), self.clock.now(), ttl, fenced) {
            ParkedWake::Skip => {}
            ParkedWake::Fence => match pending {
                // A carry-on parked in its queue: let go for good.
                Some(pending) if pending.parked => {
                    if let Some(row) = row {
                        Box::pin(self.fence_parked(thread, &row)).await;
                    }
                }
                // A turn cut mid-flight in its sandbox (no carry-on queued
                // yet): nothing is taken up, and nobody told it waited. What
                // it held or waited in line for is given back: a fenced
                // worker never keeps another waiting (R2b-2). Not where the
                // thread moved on (a newer turn ran since): what it holds is
                // that turn's, so only the stale pickup goes (Review 1 P2).
                Some(pending) => {
                    self.let_go_of_cut(thread).await;
                    if !moved_on_from(row.as_ref(), &pending) {
                        eprintln!("pill-hub: thread {thread}'s turn cut mid-flight in its sandbox is not taken up again: {PICKUP_FENCED}");
                        Box::pin(self.let_go_of_resources(thread, true)).await;
                    }
                }
                None => {}
            },
            ParkedWake::Expire => match pending {
                Some(pending) if pending.parked => {
                    self.expire_parked(thread, &pending).await;
                }
                // A turn cut mid-flight, waited for past its time: let go
                // with one note, unless the thread moved on (no note).
                Some(pending) => {
                    if moved_on_from(row.as_ref(), &pending) {
                        self.let_go_of_cut(thread).await;
                    } else {
                        Box::pin(self.expired(thread, &pending)).await;
                    }
                }
                None => {}
            },
            // Its sandbox stopped by a member, or a link's sub-agent: kept
            // as it is, for a member's wake or its next turn (P2-1, P2-2).
            ParkedWake::Wake if !self.may_wake_sandbox(thread) => {}
            ParkedWake::Wake => {
                let Some(pending) = pending else { return };
                if !pending.parked {
                    Box::pin(self.take_up_in_sandbox(thread, &pending, wakes, check)).await;
                    return;
                }
                // Its carry-on ran or left the queue meanwhile: let go.
                if !row.as_ref().is_some_and(|row| pending.queued.as_ref().is_some_and(|id| row.queued.iter().any(|queued| &queued.id == id))) {
                    self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
                    return;
                }
                let woken = PendingRecovery { wakes: wakes.saturating_add(1), ..*pending };
                self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(woken)))).await;
                eprintln!("pill-hub: thread {thread}'s parked pickup wakes its sandbox again (try {})", wakes.saturating_add(1));
                self.try_sandbox_again(thread).await;
            }
        }
    }

    /// A turn of `thread` cut mid-flight in its cloud sandbox and kept to
    /// take up (`pending`, neither held nor parked: [`Runner::on_away`]) is
    /// due (HC-R2 FU-2 F3). Its sandbox comes back only for a turn's
    /// dispatch, which wakes it or makes it again, maybe under a new link:
    /// waiting for its old link to be back ([`Runner::recover_pending`])
    /// would wait until its time ran out. So it is taken up as that would
    /// take it up: unless stopped, moved on from, or its crashes spent, the
    /// hub's carry-on goes to the head of its queue (under the same id a
    /// return of its link would queue it, so never twice) and is parked
    /// there for the sandbox, its time to live still from the cut and its
    /// wakes going on; then its turn is asked for. A dispatch that cannot
    /// reach the sandbox parks it again ([`Runner::park_pickup`]), until it
    /// waited past its time ([`Runner::expire_parked`]).
    ///
    /// `check`: what its wake found of its fence
    /// ([`Runner::pickup_fence_check`]): verified clear, a pickup kept with
    /// no claims known is parked with the claims its thread held in that
    /// check's own read ([`pinned_claims`]), so no later look reads every
    /// item, and nothing written since (its crash counted, its carry-on
    /// queued) is read past.
    pub(super) async fn take_up_in_sandbox(&mut self, thread: &ThreadId, pending: &PendingRecovery, wakes: u8, check: Option<PickupCheck>) {
        // A link's sub-agent is its parent's to take up: let go (P2-2).
        if self.is_link_helper(thread) {
            self.let_go_of_cut(thread).await;
            return;
        }
        // A member stopped its sandbox: kept, never woken by the hub (P2-1).
        if self.sandbox_member_stopped(thread) {
            return;
        }
        let row = self.thread(thread).await;
        let turn = pill_proto::TurnId::parse(&pending.turn).ok();
        let stopped = turn.is_some() && self.is_user_stopped(thread, turn.as_ref());
        if stopped || moved_on_from(row.as_ref(), pending) {
            self.let_go_of_cut(thread).await;
            return;
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        let progress = Box::pin(self.progress_since(thread, pending.seq, view.last_seq + 1, view.error.as_deref())).await;
        if let CrashStep::Spent(spent) = Box::pin(self.count_crash(thread, view.last_seq.max(pending.seq), progress, false)).await {
            Box::pin(self.tell_crash_spent(thread, pending.seq, &pending.why, spent)).await;
            self.let_go_of_cut(thread).await;
            return;
        }
        let message = recovery_message(format!("recover-{}", pending.seq), self.config.carry_on.clone(), self.clock.now());
        let Some(queued) = Box::pin(self.requeue(thread, format!("recover:{thread}:{}:{}", pending.turn, pending.seq), &message, true, false)).await else {
            self.clear_resume_wait(thread);
            self.let_go_of_cut(thread).await;
            return;
        };
        let claims = pinned_claims(pending, check.as_ref()).or_else(|| pending.claims.clone());
        let parked = PendingRecovery { parked: true, held: false, queued: Some(queued), wakes: wakes.saturating_add(1), claims, ..pending.clone() };
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(parked)))).await;
        eprintln!("pill-hub: thread {thread}'s turn cut in its sandbox is picked up again; its sandbox is woken or made again (try {})", wakes.saturating_add(1));
        self.try_sandbox_again(thread).await;
    }

    /// A message heading `thread`'s queue (its row `row`) whose turn never
    /// began, its cloud sandbox gone before it did (HC-R2 FU-2 F3): kept in
    /// its queue for the sandbox, as a parked carry-on is (`unstarted`), not
    /// refused for good with a note. Refused for now, and the sandbox woken
    /// for it after a wait that grows ([`Runner::wake_sandbox_later`]):
    /// each wake's dispatch wakes or makes it again. `fresh`: parked for the
    /// first time, as its sandbox went away ([`Runner::on_away`]) or, never
    /// handed, its sandbox could not be made ready for now
    /// ([`is_transient_sandbox_start_error`], [`Runner::on_no_node`]: cloud
    /// providers coming back send no `NodeUp`); otherwise only parked again
    /// as a wake for it could not reach the sandbox, so a sandbox that never
    /// comes is said as the message first fails, once per message. A start
    /// refused for good ([`is_permanent_sandbox_start_error`]) never parks
    /// here: its caller lets a message parked before go
    /// ([`Runner::let_go_unstarted`]) and says the failure, once per message
    /// (keyed by it, as `turn-refused:` is). Never for a turn a member stopped, a thread its
    /// harness's watch waits on, a sandbox a member stopped, a link's
    /// sub-agent ([`Runner::may_wake_sandbox`]), nor one on a machine; one past its time to
    /// live is let go here, with one note ([`Runner::unstarted_expired`]).
    /// [`ParkUnstarted::Parked`] when it waits, [`ParkUnstarted::Expired`]
    /// when it was let go and said so: either way its caller says nothing
    /// more, but only one that waits ended for now, not for good.
    /// `slow_clone`: it failed as its repository's clone was too slow
    /// ([`is_slow_clone_start_error`]), counted for
    /// [`Runner::slow_clones_spent`].
    pub(super) async fn park_unstarted(&mut self, thread: &ThreadId, row: &Thread, fresh: bool, slow_clone: bool) -> ParkUnstarted {
        let Some(first) = row.queued.first() else { return ParkUnstarted::NotParked };
        let before = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.parked && pending.unstarted && pending.queued.as_deref() == Some(first.id.as_str()));
        // `fresh` false parks again only the very message parked before,
        // heading the queue still: one behind it that came to the head (the
        // parked one cancelled) is said and refused as any start that found
        // no node is.
        if (before.is_none() && !fresh) || self.watched(thread) || !self.may_wake_sandbox(thread) || self.is_user_stopped(thread, row.turn.as_ref()) || !self.sandbox_held(thread, row).await {
            return ParkUnstarted::NotParked;
        }
        let now = self.clock.now();
        if let Some(before) = before.as_deref().filter(|before| now.saturating_sub(before.at) > self.config.pending_recovery_ttl_ms.min(i64::MAX as u64) as i64) {
            Box::pin(self.unstarted_expired(thread, row, before)).await;
            return ParkUnstarted::Expired;
        }
        let pending = PendingRecovery {
            turn: before.as_ref().map(|before| before.turn.clone()).or_else(|| row.turn.as_ref().map(|turn| turn.to_string())).unwrap_or_default(),
            seq: before.as_ref().map_or(0, |before| before.seq),
            at: before.as_ref().map_or(now, |before| before.at),
            why: "its sandbox could not be reached".into(),
            parked: true,
            unstarted: true,
            queued: Some(first.id.clone()),
            wakes: before.as_ref().map_or(0, |before| before.wakes),
            slow_clones: before.as_ref().map_or(0, |before| before.slow_clones).saturating_add(u8::from(slow_clone)),
            ..Default::default()
        };
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(pending.clone())))).await;
        self.refused.insert(thread.clone(), first.id.clone());
        if self.wake_sandbox_later(thread, row, pending.wakes).await {
            self.sandbox_parked.insert(thread.clone(), first.id.clone());
        }
        eprintln!("pill-hub: thread {thread}'s message waits in its queue for its sandbox (try {})", pending.wakes);
        ParkUnstarted::Parked
    }

    /// Whether `thread`'s head message, parked for its sandbox (F3), was
    /// parked for its repository's clone too slow as often as it may be
    /// ([`SLOW_CLONE_RETRIES`]; tries that failed for anything else do not
    /// count): that again lets it go, as one refused for good is
    /// ([`Runner::let_go_unstarted`]).
    pub(super) fn slow_clones_spent(&self, thread: &ThreadId, row: &Thread) -> bool {
        let Some(first) = row.queued.first() else { return false };
        self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.parked && pending.unstarted && pending.queued.as_deref() == Some(first.id.as_str()) && pending.slow_clones >= SLOW_CLONE_RETRIES)
    }

    /// A message of `thread` parked for its sandbox (F3) whose start was
    /// just refused for good ([`is_permanent_sandbox_start_error`]), or
    /// whose repository's clone was too slow once too often (`slow_clone`,
    /// [`Runner::slow_clones_spent`]): no longer waited for, so its start's
    /// failure is said now, unless it was for this message before (one
    /// notice per message, [`Runner::on_no_node`]), rather than tried again
    /// until its time to live. It stays queued, refused. True when one was
    /// parked.
    pub(super) async fn let_go_unstarted(&mut self, thread: &ThreadId, row: &Thread, slow_clone: bool) -> bool {
        let Some(first) = row.queued.first() else { return false };
        let parked = self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.parked && pending.unstarted && pending.queued.as_deref() == Some(first.id.as_str()));
        if parked {
            self.sandbox_parked.remove(thread);
            self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
            let why = if slow_clone { "its repository's clone was too slow too often" } else { "its start was refused for good" };
            eprintln!("pill-hub: thread {thread}'s message no longer waits for its sandbox: {why}");
        }
        parked
    }

    /// A message whose turn its sandbox never began (`pending`, parked
    /// `unstarted`: F3) waited for it past its time to live: someone's,
    /// never the hub's to drop, so it stays queued, refused until something
    /// changes, with one note. Let go as a turn for it runs (a try that
    /// found no sandbox, [`Runner::on_no_node`], or its sandbox going,
    /// [`Runner::on_away`]), that caller ends the turn failed. Let go at
    /// rest (a wake past its time, [`Runner::expire_parked`]), the turn it
    /// last ended for now (interrupted) is given up for good: told again as
    /// failed (`hub.turn_abandoned`), so a parent waiting on it as a helper
    /// and a routine whose turn it was hear it failed (#44807 P1-1).
    async fn unstarted_expired(&mut self, thread: &ThreadId, row: &Thread, pending: &PendingRecovery) {
        // No longer parked for its sandbox: refused as any other, so a
        // change (the routing, an account) lets it out again (#48008).
        self.sandbox_parked.remove(thread);
        self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
        if let Some(queued) = &pending.queued {
            self.refused.insert(thread.clone(), queued.clone());
        }
        if row.state != ThreadState::Running {
            let reason = UNSTARTED_EXPIRED.to_owned();
            self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(reason.clone()) });
            // The thread's last turn, never `pending.turn`: each try woken
            // for it since ended a turn of its own.
            self.give_up_last_turn(thread, row, reason).await;
        }
        let label = thread_label(Some(row));
        eprintln!("pill-hub: thread {thread}'s message waited too long for its sandbox; it is not tried again by itself");
        let text = format!("{label} could not start: {UNSTARTED_EXPIRED}. Its message is still queued.");
        let key = format!("unstarted-expired:{thread}:{}", pending.queued.as_deref().unwrap_or_default());
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: row.project.clone(), thread: Some(thread.clone()), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            notice_not_posted(&err);
        }
    }

    /// `thread`'s last turn (`row`'s), ended for now (interrupted) and let
    /// go past its time to live, given up for good: told again as failed
    /// (`hub.turn_abandoned`, `reason` its why), so a parent waiting on it
    /// as a helper, a worker's failure and a routine whose turn it was are
    /// told it failed. Nothing for a last turn that ended otherwise; the
    /// record skips it too should the thread no longer be at rest (a
    /// message come since the hub read it). Once per turn, however often.
    async fn give_up_last_turn(&mut self, thread: &ThreadId, row: &Thread, reason: String) {
        let Some(last) = row.last_turn.as_ref().filter(|last| last.how == HowEnded::Interrupted) else { return };
        let command = Command::HubTurnAbandoned(pill_proto::command::TurnAbandoned { thread: thread.clone(), turn: last.turn.clone(), reason });
        if let Err(err) = self.record.hub(format!("turn-abandoned:{thread}:{}", last.turn), command).await {
            eprintln!("pill-hub: thread {thread}'s parked turn could not be given up: {err}");
        }
    }

    /// After the hub started: each turn cut mid-flight in a cloud sandbox
    /// and kept to take up (HC-R2 FU-2 F3) is woken for again, its wait
    /// going on from its wakes so far. A pickup parked in its queue needs
    /// nothing: its refusal went with the restart, so its turn is asked for
    /// as the hub looks at every thread, and parks again should its sandbox
    /// still not come.
    ///
    /// Run before the hub looks at every thread: what waits in the queue of
    /// a thread whose cut turn is still to take up, in a sandbox or on a
    /// machine, is refused again first, as [`Runner::on_away`] refused it, so
    /// it never runs ahead of the carry-on. A thread that moved on is refused
    /// nothing (its stale pickup is still woken for, to be let go).
    pub(super) async fn wake_sandboxes_at_start(&mut self) {
        // Spread apart as pickups after a reboot are ([`Runner::stagger`]):
        // never every sandbox woken or made at once.
        let mut armed: u32 = 0;
        for (thread, pending) in self.transcripts.pending_recoveries().into_iter().filter(|(_, pending)| is_cut_recovery(pending)) {
            let Some(row) = self.thread(&thread).await else { continue };
            let extra = Duration::from_millis(self.config.recovery_stagger_ms).saturating_mul(armed);
            let woken = self.wake_sandbox_in(&thread, &row, pending.wakes, extra).await;
            if woken {
                armed = armed.saturating_add(1);
            }
            self.refuse_behind_cut(&row, woken);
        }
    }

    /// `thread`'s carry-on parked in its queue (`pending`, R2): let go once
    /// it waited past `pending_recovery_ttl_ms`, with one short note, its
    /// hub words dropped and any member's words queued again as theirs, not
    /// held: nobody stopped it ([`Runner::forget_pickup`], Minor 1); the
    /// turn it was cut in, ended for now (interrupted), given up for good
    /// first ([`Runner::give_up_last_turn`], #44807 Review 2 Minor 2); the
    /// hold on disk let go with no note once it ran, left the queue or the
    /// thread was archived. A turn let out for it that waits for a node now
    /// is left be: it parks again as it ends, and is let go then. True when
    /// it was let go past its time.
    pub(super) async fn expire_parked(&mut self, thread: &ThreadId, pending: &PendingRecovery) -> bool {
        let row = self.thread(thread).await;
        let waits = row.as_ref().is_some_and(|row| row.state != ThreadState::Archived && pending.queued.as_ref().is_some_and(|id| row.queued.iter().any(|queued| &queued.id == id)));
        if !waits {
            self.sandbox_parked.remove(thread);
            self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
            return false;
        }
        let Some(row) = row.filter(|row| !matches!(row.state, ThreadState::Running | ThreadState::Queued)) else { return false };
        if self.clock.now().saturating_sub(pending.at) <= self.config.pending_recovery_ttl_ms.min(i64::MAX as u64) as i64 {
            return false;
        }
        // Past its time to live: no longer waited for with a wake of its
        // sandbox, whichever way it is let go (#48008).
        self.sandbox_parked.remove(thread);
        if pending.unstarted {
            Box::pin(self.unstarted_expired(thread, &row, pending)).await;
            return true;
        }
        // At rest (neither running, waiting in the queue nor archived, as
        // read above): the turn it was cut in is given up for good before
        // its words go, so a routine whose carry-on it was fails its run
        // and a worker's failure is told, as when the pickup was failed at
        // once (#44807 Review 2 Minor 2).
        if row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Interrupted) {
            self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(PICKUP_EXPIRED.to_owned()) });
            Box::pin(self.give_up_last_turn(thread, &row, PICKUP_EXPIRED.to_owned())).await;
        }
        Box::pin(self.forget_pickup(thread, Forget::Expiry)).await;
        // Its own words gone, the thread no longer waits for a node.
        if self.transcripts.view(thread).is_some_and(|view| view.pending_recovery.is_some_and(|pending| pending.parked)) {
            self.transcripts.set_durable(thread, Meta::PendingRecovery(None)).await;
        }
        let label = thread_label(Some(&row));
        eprintln!("pill-hub: thread {thread}'s parked pickup waited too long for its node to come back; it is not picked up again");
        let text = format!("{label} was not picked up again: {PICKUP_EXPIRED}. Send it a message to carry on.");
        let key = format!("pickup-expired:{thread}:{}", pending.turn);
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: row.project.clone(), thread: Some(thread.clone()), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            notice_not_posted(&err);
        }
        true
    }

    /// The turns `node`'s threads have to take up, now it is back: each
    /// carry-on kept on disk is held again and handed
    /// ([`Runner::restore_held`]); each turn ended while it was away
    /// ([`Runner::on_away`]) is queued again with [`Config::carry_on`], as
    /// the hub's own message. In Ranked Outcomes order and spread apart
    /// ([`Runner::stagger`]). Not one a member stopped, one archived, one
    /// that runs another turn or ran one since, one kept past
    /// `pending_recovery_ttl_ms` (let go with one note), or one whose
    /// boots are spent. `first` is how many were taken up before these on
    /// this return, so the spread goes on from them.
    pub(super) async fn recover_pending(&mut self, node: &NodeId, first: usize) {
        let pending: Vec<(ThreadId, ThreadView, PendingRecovery)> = self
            .transcripts
            .threads_on(node)
            .into_iter()
            .filter_map(|(thread, view)| view.pending_recovery.as_deref().cloned().map(|pending| (thread, view, pending)))
            .collect();
        let mut ready = Vec::new();
        // Carry-ons handed before their node went, the message each was
        // handed as and its turn: watched a short grace, spread apart
        // (Track C).
        let mut watched: Vec<(ThreadId, String, Option<String>)> = Vec::new();
        // The record's items and when each thread's last claim ended, read
        // once for them all, and only as far as they need
        // ([`Runner::claims_for`]): nothing where none could be fenced. Only
        // a carry-on parked in its queue or a turn ended while its node was
        // away is looked at by its claims below: words a stop kept, one
        // folded in or one held are not.
        let claims = self.claims_for(pending.iter().filter(|(_, _, pending)| !pending.kept && !pending.folded && !pending.held).map(|(thread, _, pending)| (thread, pending))).await;
        for (thread, view, pending) in pending {
            let Some(row) = self.thread(&thread).await else {
                self.let_go_of_cut(&thread).await;
                continue;
            };
            // A link's sub-agent is taken up with its parent, never on its
            // own (P2-2): only words a member's stop kept stay.
            if self.is_link_helper(&thread) {
                if !pending.kept {
                    self.let_go_of_cut(&thread).await;
                }
                continue;
            }
            // Words a member's stop kept wait for someone to act, never for
            // a node (M2); a carry-on folded in while it waits for room runs
            // when the room comes.
            if pending.kept || pending.folded {
                continue;
            }
            // A carry-on parked in its queue runs from there, its refusal let
            // go as the node is welcomed, unless it waited past its time (R2),
            // or its worker's claims all settled while it waited: then it
            // leaves its queue before the refusal is let go.
            if pending.parked {
                if row.state != ThreadState::Archived && self.pickup_fenced_by(&row, &pending, claims.as_ref()) {
                    Box::pin(self.fence_parked(&thread, &row)).await;
                    continue;
                }
                self.expire_parked(&thread, &pending).await;
                continue;
            }
            if pending.held {
                // Overtaken by a turn of its node's own that is over, the
                // hub stopped before the pickup was handed: a turn is asked
                // for it (one the record runs already is handed it below).
                if self.recall_overtaken(&row, &view) {
                    if Box::pin(self.fence_recalled(&row, &view)).await {
                        continue;
                    }
                    if row.state == ThreadState::Running {
                        ready.push((thread, pending));
                    } else {
                        Box::pin(self.want(&thread)).await;
                    }
                    continue;
                }
                // Handed before its node went (kept as handed on disk, or
                // sent to a connection gone with a restart) and its node
                // back without it (Track C, HC-R2 C6): watched for a short
                // grace only, spread apart in Ranked Outcomes order, never a
                // whole ghost-turn wait. Not handed again at once: a node
                // that ran it while the hub was away says so in what it
                // sends after its welcome (its start, its end), and that
                // settles it with no crash counted ([`Runner::on_ghost_check`]
                // hands it again only if nothing of it comes). One a member
                // stopped is let go below, as ever.
                let handed = sent_parts(&view.sent).1 == format!("{AGAIN}{}", pending.seq);
                let stopped = self.is_user_stopped(&thread, row.turn.as_ref());
                if handed && !stopped && !self.again.contains_key(&thread) && self.back_without(&thread, &view) {
                    watched.push((thread, sent_parts(&view.sent).1.to_owned(), row.turn.as_ref().map(|turn| turn.to_string())));
                    continue;
                }
                if self.restore_held(&row, &view, false).await == Pickup::Again {
                    ready.push((thread, pending));
                }
                continue;
            }
            let turn = pill_proto::TurnId::parse(&pending.turn).ok();
            let stopped = turn.is_some() && self.is_user_stopped(&thread, turn.as_ref());
            // Archived, running another turn, or another turn ran since
            // (a member's message, say): nothing is left to pick up.
            let gone = row.state == ThreadState::Archived || row.turn.is_some() || row.last_turn.as_ref().is_some_and(|last| last.turn.as_str() != pending.turn);
            if stopped || gone {
                self.let_go_of_cut(&thread).await;
                continue;
            }
            // Not on a node that cannot serve where the thread runs now
            // (moved to another machine, or into an Isolated VM this node
            // does not run): kept until a node that can is back, the thread
            // moves on, or it waits past its time.
            if !self.serves_target(node, row.target.as_ref()) {
                continue;
            }
            // Its worker's claims all settled or were taken back while its
            // node was away (or lapsed as it went), no person's words
            // waiting on it: never taken up beside the item placed again,
            // no crash counted for it, and no note that it waited too long.
            // Its turn ended already.
            // What it held or waited in line for is given back: a fenced
            // worker never keeps another waiting (R2b-2).
            if self.pickup_fenced_by(&row, &pending, claims.as_ref()) {
                eprintln!("pill-hub: thread {thread}'s turn ended while its node was away is not picked up again: {PICKUP_FENCED}");
                self.let_go_of_cut(&thread).await;
                Box::pin(self.let_go_of_resources(&thread, true)).await;
                continue;
            }
            // Only one still to pick up can have waited too long: one the
            // thread moved on from is let go above, with no note.
            if self.expired(&thread, &pending).await {
                continue;
            }
            let progress = self.progress_since(&thread, pending.seq, view.last_seq + 1, view.error.as_deref()).await;
            if let CrashStep::Spent(spent) = self.count_crash(&thread, view.last_seq.max(pending.seq), progress, false).await {
                self.tell_crash_spent(&thread, pending.seq, &pending.why, spent).await;
                self.let_go_of_cut(&thread).await;
                continue;
            }
            ready.push((thread, pending));
        }
        if !watched.is_empty() {
            let grace = back_grace_ms(self.config.ghost_turn_ms);
            let order = self.in_recovery_order(watched.iter().map(|(thread, _, _)| thread.clone()).collect()).await;
            for (n, thread) in order.into_iter().enumerate() {
                let Some((_, message, turn)) = watched.iter().find(|(id, _, _)| *id == thread).cloned() else { continue };
                let wait = grace.saturating_add(self.config.recovery_stagger_ms.saturating_mul((first + n) as u64));
                eprintln!("pill-hub: thread {thread}'s carry-on was handed before its node went, and its node is back without it; looked at again in {wait}ms");
                self.watch_handed_over_in(&thread, turn, message, wait);
            }
        }
        let order = self.in_recovery_order(ready.iter().map(|(thread, _)| thread.clone()).collect()).await;
        for (n, thread) in order.into_iter().enumerate() {
            let Some((_, pending)) = ready.iter().find(|(id, _)| *id == thread).cloned() else { continue };
            self.stagger(&thread, first + n);
            if pending.held {
                // Held again: handed as its place comes ([`Msg::ResumeDue`]),
                // or at once.
                eprintln!("pill-hub: thread {thread}'s carry-on is handed now its node is back");
                self.dispatch(&thread, None, false).await;
                continue;
            }
            let message = recovery_message(format!("recover-{}", pending.seq), self.config.carry_on.clone(), self.clock.now());
            if self.requeue(&thread, format!("recover:{thread}:{}:{}", pending.turn, pending.seq), &message, true, false).await.is_some() {
                eprintln!("pill-hub: thread {thread}'s turn ended while its node was away; its node is back, picking it up again");
            } else {
                self.clear_resume_wait(&thread);
            }
            self.let_go_of_cut(&thread).await;
        }
    }

    /// Whether `node`, back, can run a thread whose target is `target`: one
    /// that names another machine, or an Isolated VM this node does not
    /// run (it said so as it was welcomed), it cannot. No target, or a
    /// sandbox's (whose link is the node that came back), it can.
    pub(super) fn serves_target(&self, node: &NodeId, target: Option<&pill_proto::targets::ExecTarget>) -> bool {
        use pill_proto::targets::ExecTarget;
        match target {
            Some(ExecTarget::Vm { node: target }) => target == node && self.outbox.speaks(node).microvm,
            Some(ExecTarget::Node { node: target }) => target == node,
            _ => true,
        }
    }

    /// Whether `thread`'s turn kept to take up (`pending`) waited past
    /// `pending_recovery_ttl_ms`: then it is let go, with one short note,
    /// never picked up days later, and the turn it was kept for, ended for
    /// now (interrupted), is given up for good ([`Runner::give_up_last_turn`]),
    /// as a parked one's is ([`Runner::expire_parked`]). A carry-on held for
    /// a turn the record still runs never expires: the record's own watches
    /// end that turn. Its callers let go of one the thread moved on from
    /// ([`moved_on_from`]) themselves, with no note.
    pub(super) async fn expired(&mut self, thread: &ThreadId, pending: &PendingRecovery) -> bool {
        if pending.held || pending.parked || pending.kept || pending.folded || self.clock.now().saturating_sub(pending.at) <= self.config.pending_recovery_ttl_ms.min(i64::MAX as u64) as i64 {
            return false;
        }
        let row = self.thread(thread).await;
        // At rest since that turn (not moved on, nor waiting in the queue
        // for room): given up for good, so a routine whose turn it was fails
        // its run, and a parent waiting on it as a helper and a worker's
        // failure are told (#52850 Minor 3). Before the pickup kept on disk
        // goes: a hub stopped in between gives it up again, once.
        if let Some(row) = row.as_ref().filter(|row| !moved_on_from(Some(row), pending) && row.state != ThreadState::Queued && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Interrupted)) {
            self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(PICKUP_EXPIRED.to_owned()) });
            Box::pin(self.give_up_last_turn(thread, row, PICKUP_EXPIRED.to_owned())).await;
        }
        self.let_go_of_cut(thread).await;
        let label = thread_label(row.as_ref());
        eprintln!("pill-hub: thread {thread}'s turn waited too long for its node to come back; it is not picked up again");
        let text = format!("{label} was not picked up again: {PICKUP_EXPIRED}. Send it a message to carry on.");
        let key = format!("pickup-expired:{thread}:{}", pending.turn);
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: row.and_then(|row| row.project), thread: Some(thread.clone()), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            notice_not_posted(&err);
        }
        true
    }

    /// Lets go of every turn kept to take up that waited past its time
    /// ([`Runner::expired`]), and every carry-on parked past it
    /// ([`Runner::expire_parked`]), whether or not its node ever comes
    /// back, and whether or not the hub restarted meanwhile.
    pub(super) async fn expire_pending(&mut self) {
        let ttl = self.config.pending_recovery_ttl_ms.min(i64::MAX as u64) as i64;
        let due: Vec<(ThreadId, PendingRecovery)> = self.transcripts.pending_recoveries().into_iter().filter(|(_, pending)| !pending.held && !pending.kept && !pending.folded).collect();
        // Those past their time, with their rows: a worker whose claims all
        // settled is let go with no note that it waited too long. Not a
        // carry-on parked in its queue whose thread runs or waits for room
        // (let out by a message, say): its time to live does not let it go
        // then ([`Runner::expire_parked`]), so it would be looked at each
        // sweep; the turn it waits in is fenced as it is handed
        // ([`Runner::dispatch`]) or as it parks again for want of a node
        // ([`Runner::park_pickup`]).
        let mut past = Vec::new();
        for (thread, pending) in &due {
            if self.clock.now().saturating_sub(pending.at) <= ttl {
                continue;
            }
            let Some(row) = self.thread(thread).await.filter(|row| row.state != ThreadState::Archived) else { continue };
            // Bounded trade-off: a fenced worker waiting for room keeps its
            // room and resources until let in, where it is fenced.
            if pending.parked && matches!(row.state, ThreadState::Running | ThreadState::Queued) {
                continue;
            }
            // A turn ended away that the thread moved on from (a newer
            // turn ran since): never fenced, so nothing it holds now (that
            // turn's) is given back; let go below with no note (Review 1
            // P2).
            if !pending.parked && moved_on_from(Some(&row), pending) {
                continue;
            }
            past.push((thread.clone(), row));
        }
        // Read once for them all, and only as far as they need
        // ([`Runner::claims_for`]): nothing where none is past its time.
        let claims = self.claims_for(due.iter().filter(|(thread, _)| past.iter().any(|(id, _)| id == thread)).map(|(thread, pending)| (thread, pending))).await;
        for (thread, pending) in due {
            if let Some((_, row)) = past.iter().find(|(id, _)| *id == thread) {
                if self.pickup_fenced_by(row, &pending, claims.as_ref()) {
                    if pending.parked {
                        let row = row.clone();
                        Box::pin(self.fence_parked(&thread, &row)).await;
                    } else {
                        // What it held or waited in line for is given back
                        // (R2b-2).
                        eprintln!("pill-hub: thread {thread}'s turn ended while its node was away is let go: {PICKUP_FENCED}");
                        self.let_go_of_cut(&thread).await;
                        Box::pin(self.let_go_of_resources(&thread, true)).await;
                    }
                    continue;
                }
            }
            if pending.parked {
                self.expire_parked(&thread, &pending).await;
                continue;
            }
            // One the thread moved on from (archived, running or having run
            // another turn) is let go with no note.
            let moved_on = moved_on_from(self.thread(&thread).await.as_ref(), &pending);
            if moved_on {
                if self.clock.now().saturating_sub(pending.at) > self.config.pending_recovery_ttl_ms.min(i64::MAX as u64) as i64 {
                    self.let_go_of_cut(&thread).await;
                }
                continue;
            }
            self.expired(&thread, &pending).await;
        }
    }
}

/// The id of the hub's command that queues again `words` a let-go pickup
/// kept ([`Runner::forget_pickup`]). Held (`hold`: a stop, a fence, a
/// thread left), a durable hold keeps them from running by themselves, so
/// they go under [`pill_record::STOP_KEPT`], which lets a parent waiting on
/// the thread go. Queued again with no hold (a parked pickup's expiry,
/// [`Forget::Expiry`]), they are refused only in memory, as the head this
/// lets go of queues them: until someone acts on the thread, or the hub
/// restarts, after which nothing holds them and they may run by
/// themselves. So they go under `expiry-kept:`, and their parent still
/// waits on them. Both are put-backs of the hub's ([`REQUEUE_FAILED`]).
pub(super) fn kept_words_id(thread: &ThreadId, words: &str, hold: bool) -> String {
    if hold {
        format!("{}{thread}:{words}", pill_record::STOP_KEPT)
    } else {
        format!("{REQUEUE_FAILED}expiry-kept:{thread}:{words}")
    }
}

/// Why the hub lets go of a thread's pickup ([`Runner::forget_pickup`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Forget {
    /// A member stopped its turn: what is kept of their words waits, held,
    /// until someone acts.
    Stop,
    /// It was archived: the same.
    Leave,
    /// It was parked: the same, but a held turn's run again (`retry-`) is
    /// left to [`Runner::park_thread`], which puts it back with the unread
    /// message ([`forget_pickup_takes_again`]).
    Park,
    /// A parked pickup waited past its time: the hub's words go, and
    /// someone's words folded into them are only queued again.
    Expiry,
    /// Its worker's claims all settled while its pickup waited
    /// ([`Runner::fence_pickup`]): the hub's words go, and someone's words
    /// folded into them are held, as on a stop, until someone acts: never
    /// run by themselves beside the item placed again.
    Fence,
}

/// Whether [`Runner::forget_pickup`], letting go of a thread's pickup
/// (`why`), takes its run again `id` too: all but a held turn's
/// (`retry-`) as its thread parks, which [`Runner::park_thread`] puts back
/// with what it carried, never twice.
pub(super) fn forget_pickup_takes_again(why: Forget, id: &str) -> bool {
    !(why == Forget::Park && parked_again(id) == ParkedAgain::Retry)
}

/// What became of a pickup the hub tried ([`Runner::recover_orphan`],
/// [`Runner::restore_held`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pickup {
    /// Held again, to be handed.
    Again,
    /// Its crashes or boots are spent: said once already.
    Spent,
    /// Not the hub's to take up: stopped.
    Not,
    /// Its worker's claims all settled or were taken back while it waited,
    /// no person's words waiting on it: let go for good, its turn ended
    /// already ([`Runner::fence_pickup`]); nothing more is to be done.
    Fenced,
}

/// What became of a message never begun as its turn ended for want of its
/// cloud sandbox ([`Runner::park_unstarted`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParkUnstarted {
    /// Not the sandbox's to wait for: the turn ends as any would, and is
    /// said.
    NotParked,
    /// Parked in its queue for its sandbox, woken for again: its turn ends
    /// for now (interrupted), and nobody is told.
    Parked,
    /// Waited past its time to live: let go with one note already
    /// ([`Runner::unstarted_expired`]). Its turn ends for good (failed),
    /// and nothing more is said.
    Expired,
}

/// What became of a pickup held as its turn ended for want of its node
/// ([`Runner::park_pickup`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParkOutcome {
    /// No pickup held, or one a member stopped: the turn ends as any would.
    NotHeld,
    /// Parked in its queue for its node, kept on disk: nobody is told.
    Parked,
    /// Its worker's claims settled while it waited: let go for good, its
    /// turn ended already ([`Runner::fence_pickup`]). Its caller neither
    /// ends it again, nor restores what it kept, nor tells anyone.
    Fenced,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stop's drop of a waiting run again's put-back message, read after
    /// the runner asked for a turn for that message: a wait left with
    /// nothing that runs by itself (nothing queued, or only words the stop
    /// kept or a refused head) gives up its place. One with something to
    /// run (an unrefused message behind it, the hub's carry-on to run
    /// again, a run its node asked for waiting on its place), or a thread
    /// not waiting, is left as it is.
    #[test]
    fn a_wait_left_with_nothing_to_run_after_a_stop_gives_up_its_place() {
        assert!(waits_with_nothing_to_run(ThreadState::Queued, true, false, false, false), "nothing queued");
        assert!(waits_with_nothing_to_run(ThreadState::Queued, false, false, false, true), "only words a stop kept, or a refused head");
        assert!(!waits_with_nothing_to_run(ThreadState::Queued, false, false, false, false), "an unrefused message behind it runs");
        assert!(!waits_with_nothing_to_run(ThreadState::Queued, true, true, false, false), "the hub's carry-on runs again");
        assert!(!waits_with_nothing_to_run(ThreadState::Queued, true, false, true, false), "a run its node asked for waits on its place");
        assert!(!waits_with_nothing_to_run(ThreadState::Queued, false, true, false, true), "a carry-on runs, whatever is held");
        assert!(!waits_with_nothing_to_run(ThreadState::Queued, false, false, true, true), "a node's run waits, whatever is held");
        for state in [ThreadState::Warm, ThreadState::Asleep, ThreadState::Running, ThreadState::Parked, ThreadState::Archived] {
            assert!(!waits_with_nothing_to_run(state, true, false, false, false), "{state:?}: not waiting");
        }
    }

    /// Words a held pickup kept go under the record's own `STOP_KEPT`,
    /// which lets a waiting parent go; words a parked pickup's expiry
    /// queues again, unheld, go under `expiry-kept:`, which does not. Both
    /// are put-backs of the hub's (`REQUEUE_FAILED`).
    #[test]
    fn words_a_hold_kept_are_told_from_words_an_expiry_queued_again() {
        assert!(pill_record::STOP_KEPT.starts_with(REQUEUE_FAILED), "{}", pill_record::STOP_KEPT);
        let thread: ThreadId = pill_proto::IdGen::new().id(1);
        let held = kept_words_id(&thread, "again:7", true);
        assert_eq!(held, format!("{}{thread}:again:7", pill_record::STOP_KEPT));
        let expired = kept_words_id(&thread, "again:7", false);
        assert_eq!(expired, format!("{REQUEUE_FAILED}expiry-kept:{thread}:again:7"));
        assert!(expired.starts_with(REQUEUE_FAILED), "{expired}");
        assert!(!expired.starts_with(pill_record::STOP_KEPT), "{expired}");
    }

    #[test]
    fn an_unplanned_crash_is_told_from_what_no_fresh_process_changes() {
        for crash in [
            "Claude exited unexpectedly (killed by signal 9)",
            "claude exited unexpectedly (killed by signal 9)",
            "Codex exited unexpectedly (exit code 137): out of memory",
            "Claude exited unexpectedly (exit code 1): boom",
            "harness stream ended without Done",
            "process exited with signal SIGSEGV",
            "OOM-killed",
        ] {
            assert!(is_unplanned_crash(crash), "{crash}");
        }
        for other in [
            "",
            "429 Too Many Requests: rate limit reached",
            "claude: command not found",
            "spawn claude: No such file or directory",
            "Interrupted by the user",
            "invalid model: gpt-0",
            "the model said no",
            "the agent booked a room and zoomed out",
        ] {
            assert!(!is_unplanned_crash(other), "{other}");
        }
        assert!(is_oom_crash("Codex exited unexpectedly (exit code 137): out of memory") && is_oom_crash("OOM-killed") && is_oom_crash("oom-kill"));
        assert!(!is_oom_crash("Claude exited unexpectedly (exit code 1): boom") && !is_oom_crash("a room"));
    }

    /// zeron-harness's ACP adapter, read from its source: the hub cannot
    /// depend on that crate, so its words are pinned against the source.
    const ACP: &str = include_str!("../../../../../crates/harness/src/acp/mod.rs");

    /// The words of zeron-harness's `post_cancel_stall_error`, as written.
    const STALL: &str = "{agent} didn't respond for {span} after cancelling the earlier turn.";

    fn stalled(agent: &str, span: &str) -> String {
        STALL.replace("{agent}", agent).replace("{span}", span)
    }

    #[test]
    fn the_post_cancel_stall_is_told_by_the_words_its_harness_writes() {
        let head = "fn post_cancel_stall_error(agent: &str, span: &str) -> String {";
        let at = ACP.find(head).expect("zeron-harness's post_cancel_stall_error is gone") + head.len();
        let body = &ACP[at..at + ACP[at..].find("\n}").expect("it closes")];
        assert_eq!(body.trim(), format!("format!(\"{STALL}\")"), "reworded: `post_cancel_stall` must follow it");
    }

    /// A harness's process that wedged on a prompt sent right after a cancel
    /// ended unplanned: picked up on a fresh one, never waited out as an
    /// outage nor blamed on the account it ran on.
    #[test]
    fn a_post_cancel_stall_is_an_unplanned_end_and_nothing_else() {
        for (agent, span) in [("Antigravity", "1 min"), ("Antigravity", "45 s"), ("Grok", "0.8 s"), ("Muse Code", "2 min")] {
            let error = stalled(agent, span);
            assert!(is_unplanned_crash(&error), "{error}");
            assert!(is_unplanned_crash(&format!("{error}\nstderr: the agent said no more")), "{error}");
            assert!(!transient_resume(&error) && !file_decode_refusal(&error) && !retryable(&error), "{error}");
            assert!(!outage_stop(&error) && stop_kind_of(&error).is_none(), "{error}");
            assert!(crate::grant_broker::outcome_of(&error).is_none(), "{error}");
            assert!(!is_oom_crash(&error) && !is_sigkill_crash(&error), "{error}");
        }
        let error = stalled("Antigravity", "1 min");
        for other in [
            // A turn silence is its session's, which its engine retires.
            "Antigravity didn't respond for 10 min, so the turn was ended.".to_owned(),
            "Antigravity stopped responding for 10 min, so the turn was ended.".to_owned(),
            // Quoted below the headline: a tool's words, not the harness's.
            format!("the model said no\n{error}"),
            format!("\n{error}"),
            // Someone's stop, whatever is said beside it.
            format!("{error} It was retried."),
            format!("Interrupted by the user: {error}"),
            format!("The turn was cancelled. {error}"),
            "it was stopped after cancelling the earlier turn.".to_owned(),
            "stopped after cancelling the earlier turn. It didn't respond for 1 min".to_owned(),
            // What no fresh process changes.
            format!("The MCP server 'acme-logs' failed to initialize: {error}"),
        ] {
            assert!(!is_unplanned_crash(&other), "{other}");
        }
    }

    /// Its end read first by a reconcile is taken up as when it is told:
    /// only the running turn's own, once.
    #[test]
    fn an_untold_post_cancel_stall_is_taken_up_by_a_reconcile() {
        let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(1);
        let error = stalled("Antigravity", "1 min");
        let view = ThreadView { ended_seq: 4, outcome: Some(TurnOutcome::Failed), error: Some(error.clone()), sent: sent_value(Some(&turn), "m"), ..Default::default() };
        assert_eq!(unhandled_crash_end(&view, Some(&turn), None), Some(error.as_str()));
        let taken = ThreadView { resumed: Some(KeptResume { seq: 4, ..Default::default() }), ..view.clone() };
        assert_eq!(unhandled_crash_end(&taken, Some(&turn), None), None, "taken up from this end already");
        let other: pill_proto::TurnId = pill_proto::IdGen::new().id(2);
        assert_eq!(unhandled_crash_end(&view, Some(&other), None), None, "another turn's end");
    }

    /// Which pickups a start its node made by itself takes the place of.
    #[test]
    fn a_start_supersedes_only_a_pickup_from_an_earlier_end() {
        assert_eq!(carry_on_end(&format!("{AGAIN}7")), Some(7));
        for other in [format!("{AGAIN}retry-7"), format!("{AGAIN}steer-7"), "failed-7".into(), "7".into()] {
            assert_eq!(carry_on_end(&other), None, "{other}");
        }
        assert!(start_supersedes_pickup(Some(7), 8));
        assert!(start_supersedes_pickup(Some(7), 7), "cut at the next piece as its node came back, which the start took");
        assert!(!start_supersedes_pickup(Some(7), 6), "the cut turn's own start, replayed");
        assert!(start_supersedes_pickup(None, 1));
    }

    /// A pickup kept on disk is held again after a restart only where a
    /// turn of its node's own overtook it and nothing was handed since.
    #[test]
    fn only_an_overtaken_pickup_never_handed_is_recalled() {
        let mut ids = pill_proto::IdGen::new();
        let (turn, earlier): (pill_proto::TurnId, pill_proto::TurnId) = (ids.id(1), ids.id(1));
        let id: ThreadId = ids.id(1);
        let row = |state: &str, turn: Option<&pill_proto::TurnId>, last: Option<&pill_proto::TurnId>| -> Thread {
            let last = last.map(|turn| serde_json::json!({ "turn": turn, "how": "interrupted", "at": 1 }));
            serde_json::from_value(serde_json::json!({ "id": id, "title": "t", "state": state, "origin": { "kind": "hub", "why": "a test" }, "turn": turn, "last_turn": last, "rev": 1, "created_rev": 1 })).unwrap()
        };
        let pending = PendingRecovery { turn: turn.to_string(), seq: 3, held: true, ..Default::default() };
        let view = |started: u64, sent: Option<&pill_proto::TurnId>| ThreadView { started_seq: started, sent: sent_value(sent, "m"), ..Default::default() };
        let running = row("running", Some(&turn), Some(&earlier));
        assert!(recalls_overtaken(&running, &view(4, Some(&earlier)), &pending), "its node's own turn runs");
        assert!(recalls_overtaken(&row("warm", None, Some(&turn)), &view(4, Some(&earlier)), &pending), "that turn is over");
        assert!(!recalls_overtaken(&running, &view(1, Some(&earlier)), &pending), "nothing began since: restore_held's");
        assert!(!recalls_overtaken(&running, &view(4, Some(&turn)), &pending), "something was handed for it since");
        assert!(!recalls_overtaken(&row("warm", None, Some(&earlier)), &view(4, Some(&earlier)), &pending), "another turn ran since");
        assert!(!recalls_overtaken(&row("archived", None, Some(&turn)), &view(4, Some(&earlier)), &pending));
        assert!(!recalls_overtaken(&row("parked", None, Some(&turn)), &view(4, Some(&earlier)), &pending));
    }

    /// C4: a plain `SIGKILL` (signal 9, exit 137) never blames memory in the
    /// hub's crash line; words that say out of memory still do.
    #[test]
    fn a_plain_sigkill_is_never_said_to_be_out_of_memory() {
        for sigkill in ["Claude exited unexpectedly (killed by signal 9)", "claude exited unexpectedly (killed by signal 9)", "exit status 137", "Codex exited unexpectedly (exit code 137)", "killed by SIGKILL"] {
            assert!(is_unplanned_crash(sigkill), "{sigkill}");
            assert!(!is_oom_crash(sigkill), "{sigkill}");
            assert!(is_sigkill_crash(sigkill), "{sigkill}");
            let said = crash_kill_said(sigkill);
            assert!(!said.contains("out of memory"), "{sigkill}: {said}");
            assert!(said.contains("SIGKILL"), "{sigkill}: {said}");
        }
        for oom in ["Codex exited unexpectedly (exit code 137): out of memory", "OOM-killed", "harness oom-kill", "oomkill by the kernel"] {
            assert!(crash_kill_said(oom).contains("out of memory"), "{oom}");
        }
        assert_eq!(crash_kill_said("Claude exited unexpectedly (exit code 1): boom"), "");
    }

    #[test]
    fn progress_resets_the_crash_count_and_the_chain_has_a_hard_cap() {
        let limits = CrashLimits { in_a_row: 2, in_all: 4 };
        let step = |kept, seq, progress| crash_step(kept, seq, progress, limits, 7, true);
        let CrashStep::Resume(first) = step(None, 10, None) else { panic!("the first is taken up") };
        assert_eq!((first.crash_count, first.total_crashes, first.seq, first.last_crash_at), (1, 1, 10, 7));
        let CrashStep::Resume(second) = step(Some(first), 20, None) else { panic!("the second is taken up") };
        assert_eq!(second.crash_count, 2);
        assert!(matches!(step(Some(second), 30, None), CrashStep::Spent(_)), "past the cap in a row with no progress");
        // Progress already counted is no progress again.
        let CrashStep::Resume(third) = step(Some(second), 30, Some(25)) else { panic!("progress resets it") };
        assert_eq!((third.crash_count, third.progress_seq, third.total_crashes), (1, 25, 3));
        assert!(matches!(step(Some(KeptResume { crash_count: 2, ..third }), 40, Some(25)), CrashStep::Spent(_)), "the same progress twice counts once");
        // Progress every time: stopped by the chain's cap all the same.
        let CrashStep::Resume(fourth) = step(Some(third), 40, Some(35)) else { panic!() };
        assert_eq!(fourth.total_crashes, 4);
        assert!(matches!(step(Some(fourth), 50, Some(45)), CrashStep::Spent(_)), "the chain's hard cap");
        // A passing fault's count is kept beside it; a cut's leaves the end run again from.
        let kept = KeptResume { count: 2, ..first };
        let CrashStep::Resume(beside) = crash_step(Some(kept), 40, None, limits, 8, false) else { panic!() };
        assert_eq!((beside.count, beside.seq, beside.crash_count), (2, 10, 2));
    }

    fn piece(seq: u64, entry: pill_proto::transcript::EntryBody) -> wire::EntryFrame {
        wire::EntryFrame { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap(), seq, at: 0, block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false }
    }

    fn action(state: pill_proto::transcript::ActionState) -> pill_proto::transcript::EntryBody {
        serde_json::from_value(serde_json::json!({ "kind": "action", "label": "cat big.log", "state": state })).unwrap()
    }

    #[test]
    fn only_words_and_completed_actions_are_progress() {
        use pill_proto::transcript::{ActionState, EntryBody};
        let thinking = piece(2, EntryBody::Thinking { text: "Let me look again".into() });
        let running = piece(3, action(ActionState::Running));
        let failed = piece(4, action(ActionState::Failed));
        assert_eq!(progress_in(&[thinking.clone(), running.clone(), failed.clone()], 1, 10, None), None, "thinking and the call it crashed in are no progress");
        let done = piece(5, action(ActionState::Done));
        let words = piece(6, EntryBody::Text { text: "The build passed.".into() });
        let all = [thinking, running, failed, done, words];
        assert_eq!(progress_in(&all, 1, 10, None), Some(6));
        assert_eq!(progress_in(&all, 1, 6, None), Some(5), "the end is not read");
        assert_eq!(progress_in(&all, 5, 10, None), Some(6), "only past what was counted");
        assert_eq!(progress_in(&all, 6, 10, None), None);
        let taken_back = wire::EntryFrame { retract: true, ..piece(7, EntryBody::Text { text: String::new() }) };
        assert_eq!(progress_in(&[taken_back], 1, 10, None), None);
        let streamed = piece(8, EntryBody::Text { text: "overloaded".into() });
        assert_eq!(progress_in(&[streamed], 1, 10, Some(&format!("Claude{STREAMED_ERROR}overloaded"))), None, "its error streamed as its reply");
        // agy's lost connection as an older node streams it, its harness's
        // stderr below in pieces: no progress. A completed action beside it
        // is, and so are words of its own ahead of it.
        let lost = "Agent connection was lost and could not be re-established: Failed to rebuild agent: Harness process exited with code -15.";
        let error = format!("Antigravity{STREAMED_ERROR}{lost}");
        let dump = |seq, text: &str| piece(seq, EntryBody::Text { text: text.into() });
        let dumped = [dump(2, &format!("{lost}\nHarness std")), dump(3, "err:\nopen /tmp/x: permission denied\n")];
        assert_eq!(progress_in(&dumped, 1, 10, Some(&error)), None);
        assert_eq!(progress_in(&dumped, 1, 10, Some("Antigravity exited unexpectedly (exit code 1)")), Some(3));
        let acted = [dumped[0].clone(), dumped[1].clone(), piece(4, action(ActionState::Done))];
        assert_eq!(progress_in(&acted, 1, 10, Some(&error)), Some(4));
        assert_eq!(progress_in(&[dump(2, "The build passed."), dump(3, lost)], 1, 10, Some(&error)), Some(2));
    }

    /// P2-C: the hub's carry-ons are told apart by their words, whichever
    /// of them it is, after a restart too; what was folded after them (a
    /// member's steer) is what is kept.
    #[test]
    fn a_hub_carry_on_is_told_by_its_words_and_what_follows_is_kept() {
        let prompts = ["Continue where you left off.".to_owned(), "Your last turn failed before it finished: a passing error.".to_owned(), String::new()];
        assert_eq!(hub_prompt_rest("Continue where you left off.", &prompts).as_deref(), Some(""));
        assert_eq!(hub_prompt_rest("Continue where you left off.\n\nAnd count the links too", &prompts).as_deref(), Some("And count the links too"));
        assert_eq!(hub_prompt_rest("Your last turn failed before it finished: a passing error.\n\nShip it", &prompts).as_deref(), Some("Ship it"));
        assert_eq!(hub_prompt_rest("Count the links", &prompts), None, "a member's own words are never the hub's");
        assert_eq!(hub_prompt_rest("", &prompts), None, "an empty carry-on setting matches nothing");
    }

    /// M3: a carry-on folded into another, one an older hub wrote, and one
    /// standing between someone's words leave no hub words in what is kept;
    /// an older carry-on a newer one starts with never leaves the newer's
    /// tail behind as someone's words.
    #[test]
    fn nested_and_older_carry_ons_leave_no_hub_words() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let prompts = [pickup.to_owned(), "Your last turn failed before it finished: a passing error.".to_owned(), String::new()];
        assert_eq!(hub_prompt_rest(pickup, &prompts).as_deref(), Some(""), "the newer, never the older and its tail");
        assert_eq!(hub_prompt_rest(&format!("{pickup}\n\n{pickup}\n\nAnd count the links too"), &prompts).as_deref(), Some("And count the links too"));
        assert_eq!(hub_prompt_rest(&format!("{pickup}\n\n{pickup}"), &prompts).as_deref(), Some(""));
        assert_eq!(hub_prompt_rest("Continue where you left off.\n\nShip it", &prompts).as_deref(), Some("Ship it"), "one written under an older carry-on");
        assert_eq!(hub_prompt_rest(&format!("{pickup}\n\nFirst\n\n{pickup}\n\nSecond"), &prompts).as_deref(), Some("First\n\nSecond"));
        assert_eq!(hub_prompt_rest(&format!("Your last turn failed before it finished: a passing error.\n\n{pickup}\n\nShip it"), &prompts).as_deref(), Some("Ship it"));
        let mine = QueuedMessage { by: Actor::Member { member: pill_proto::IdGen::new().id(1) }, ..recovery_message("m".into(), pickup.into(), 0) };
        assert!(!is_hub_carry_on(&mine, &prompts), "a member's words are never the hub's, whatever they say");
        assert!(is_hub_carry_on(&recovery_message("r".into(), format!("{pickup}\n\nShip it"), 0), &prompts));
    }

    /// A carry-on kept on disk is led by the prompt it is told by now, and
    /// loses nothing that followed the one it was kept with.
    #[test]
    fn a_kept_carry_on_changes_its_prompt_and_nothing_else() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let prompts = [pickup.to_owned(), MCP_INIT_AGAIN.to_owned(), String::new()];
        let note = format!("{WITHDRAWN_ASKS_HEADER}\n- `ask_01ARZ3NDEKTSV4RRFFQ69G5FA1` \u{2014} May I tag the release?");
        let said = format!("\n\n{note}\n\nClaim revoked: count the files\n\n    let x = 1;");
        assert_eq!(led_by(MCP_INIT_AGAIN, pickup, &prompts), MCP_INIT_AGAIN, "a bare one");
        assert_eq!(led_by(MCP_INIT_AGAIN, &format!("{pickup}{said}"), &prompts), format!("{MCP_INIT_AGAIN}{said}"), "all that followed it");
        assert_eq!(led_by(pickup, &format!("{pickup}{said}"), &prompts), format!("{pickup}{said}"), "the same prompt: as it was");
        let unknown = format!("A prompt set before.{said}");
        assert_eq!(led_by(pickup, &unknown, &prompts), unknown, "one it does not know is kept whole");
    }

    /// P1-1: what a cut's carry-on says of the asks it withdrew is the
    /// hub's: never kept as someone's words, on a stop, a leave, a fence or
    /// an expiry, wherever it stands; someone's words around it are kept as
    /// written, and words that only quote its header are someone's.
    #[test]
    fn what_a_cut_says_of_withdrawn_asks_is_never_someones_words() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let transient = "Your last turn failed before it finished: a passing error.";
        let prompts = [pickup.to_owned(), transient.to_owned(), String::new()];
        let note = format!("{WITHDRAWN_ASKS_HEADER}\n- `ask_01ARZ3NDEKTSV4RRFFQ69G5FA1` \u{2014} May I tag the release?\n- `ask_01ARZ3NDEKTSV4RRFFQ69G5FA2` \u{2014} Which region?");
        assert!(is_withdrawn_asks_paragraph(&note));
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\n{note}"), &prompts).as_deref(), Some(""), "a bare carry-on");
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\n{note}\n\nShip it"), &prompts).as_deref(), Some("Ship it"), "a member's steer folded in");
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\n{note}\n\n{transient}\n\n{note}"), &prompts).as_deref(), Some(""), "cut twice before its pickup");
        assert_eq!(hub_prompt_rest(&format!("{pickup}\n\n{note}\n\n{transient}\n\n{note}\n\nShip it"), &prompts).as_deref(), Some("Ship it"), "cut twice, a steer folded in");
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\nShip it\n\n{note}"), &prompts).as_deref(), Some("Ship it"), "said after someone's words all the same");
        assert_eq!(hub_prompt_rest(&format!("{pickup}\n\n{note}\n\n    let x = 1;\n    let y = 2;"), &prompts).as_deref(), Some("    let x = 1;\n    let y = 2;"), "indentation after it stays");
        let quoted = format!("Why did it say \"{WITHDRAWN_ASKS_HEADER}\"?");
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\n{quoted}"), &prompts).as_deref(), Some(quoted.as_str()), "quoting it is someone's");
        assert_eq!(hub_prompt_rest(&format!("{transient}\n\n{WITHDRAWN_ASKS_HEADER}"), &prompts).as_deref(), Some(WITHDRAWN_ASKS_HEADER), "its header naming no ask is someone's");
        assert_eq!(hub_prompt_rest(&note, &prompts), None, "never a carry-on by itself");
        let noted = recovery_message("again-1".into(), format!("{transient}\n\n{note}"), 0);
        assert!(is_hub_carry_on(&noted, &prompts));
    }

    /// What a carry-on says of its thread's jobs still going is the hub's
    /// too, alone or beside what its cut withdrew, cut once or twice: never
    /// kept as someone's words, whose own around it are.
    #[test]
    fn what_a_carry_on_says_of_active_jobs_is_never_someones_words() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let transient = "Your last turn failed before it finished: a passing error.";
        let prompts = [pickup.to_owned(), transient.to_owned(), String::new()];
        let jobs = format!("{ACTIVE_JOBS_HEADER}\n- `job_01ARZ3NDEKTSV4RRFFQ69G5FA1` (running) \u{2014} cargo test\n- `job_01ARZ3NDEKTSV4RRFFQ69G5FA2` (queued) \u{2014} make");
        let asks = format!("{WITHDRAWN_ASKS_HEADER}\n- `ask_01ARZ3NDEKTSV4RRFFQ69G5FA1` \u{2014} May I tag the release?");
        let rest = |text: String| hub_prompt_rest(&text, &prompts);
        assert_eq!(rest(format!("{pickup}\n\n{jobs}")).as_deref(), Some(""), "a bare carry-on");
        assert_eq!(rest(format!("{pickup}\n\n{jobs}\n\n{asks}")).as_deref(), Some(""), "beside what its cut withdrew");
        assert_eq!(rest(format!("{pickup}\n\n{jobs}\n\n{asks}\n\n{transient}\n\n{asks}\n\n{jobs}\n\nShip it")).as_deref(), Some("Ship it"), "cut twice, a steer folded in");
        assert_eq!(rest(format!("{pickup}\n\n{jobs}\n\n    let x = 1;")).as_deref(), Some("    let x = 1;"), "indentation after it stays");
        let quoted = format!("Why did it say \"{ACTIVE_JOBS_HEADER}\"?");
        assert_eq!(rest(format!("{pickup}\n\n{quoted}")).as_deref(), Some(quoted.as_str()), "quoting it is someone's");
        assert_eq!(rest(jobs.clone()), None, "never a carry-on by itself");
        assert!(is_hub_carry_on(&recovery_message("recover-1".into(), format!("{pickup}\n\n{jobs}"), 0), &prompts));
    }

    /// What a carry-on was told durably of claims taken is told apart from
    /// someone's words beside it, which stay as written; words that only
    /// quote it are someone's.
    #[test]
    fn what_a_carry_on_says_of_claims_taken_is_told_apart() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let taken = "What happened:\n- Claim revoked: your claim on `itm_01ARZ3NDEKTSV4RRFFQ69G5FA1` (Count the files) was taken: Mine now. Stop your work on it now.";
        let apart = |text: String| claims_told_apart(&hub_prompt_rest(&text, &[pickup.to_owned()]).expect("a carry-on"));
        let pair = |words: &str, told: &str| (words.to_owned(), told.to_owned());
        assert_eq!(apart(pickup.to_owned()), pair("", ""), "a bare one");
        assert_eq!(apart(format!("{pickup}\n\n{taken}")), pair("", taken));
        assert_eq!(apart(format!("{pickup}\n\n{taken}\n\n{taken}")), pair("", &format!("{taken}\n\n{taken}")), "two claims");
        assert_eq!(apart(format!("{pickup}\n\nShip it\n\n    now\n\n{taken}")), pair("Ship it\n\n    now", taken), "a steer folded in first");
        let quoted = format!("Why was I told \"{taken}\"?");
        assert_eq!(apart(format!("{pickup}\n\n{quoted}")), pair(&quoted, ""));
    }

    /// What was told only for a turn is taken out of a carry-on word for
    /// word, once for each time it was told so; the same words told durably
    /// stay, as does anything else.
    #[test]
    fn only_what_was_told_for_a_turn_is_taken_out_of_a_carry_on() {
        let taken = |title: &str| format!("What happened:\n- Claim revoked: your claim on `itm_01ARZ3NDEKTSV4RRFFQ69G5FA1` ({title}) was taken: Mine now. Stop your work on it now.");
        let (files, folders) = (taken("Count the files"), taken("Count the folders"));
        let without = |rest: &str, words: &[&String]| without_turn_words(rest, &words.iter().map(|word| (*word).clone()).collect::<Vec<_>>());
        assert_eq!(without(&files, &[&files]), "");
        assert_eq!(without(&format!("{files}\n\n{folders}"), &[&folders, &files]), "", "two claims, both only for it");
        assert_eq!(without(&format!("{files}\n\n{folders}"), &[&files]), folders, "the other told durably");
        assert_eq!(without(&format!("{files}\n\n{files}"), &[&files]), files, "the same words told both ways");
        assert_eq!(without(&files, &[]), files, "none known to be only for a turn");
        assert_eq!(without(&format!("{files}\n\nShip it\n\n    now"), &[&files]), "Ship it\n\n    now");
    }

    /// B69 FU3: a stop's let-go of a run again's put-back head spares only
    /// a hub carry-on that still holds someone's words in the queue; a
    /// bare carry-on, a member's own message, or a head gone from the
    /// queue goes as before.
    #[test]
    fn a_stop_spares_only_a_queued_carry_on_holding_someones_words() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let prompts = [pickup.to_owned()];
        let holding = recovery_message("failed-carry".into(), format!("{pickup}\n\nShip it"), 0);
        let bare = recovery_message("failed-bare".into(), pickup.into(), 0);
        let mine = QueuedMessage { by: Actor::Member { member: pill_proto::IdGen::new().id(1) }, ..recovery_message("failed-mine".into(), format!("{pickup}\n\nShip it"), 0) };
        let queued = [holding.clone(), bare.clone(), mine.clone()];
        assert!(put_back_holds_words(&queued, &holding.id, &prompts), "its words were never queued on their own: it stays");
        assert!(!put_back_holds_words(&queued, &bare.id, &prompts), "nothing of anyone's in it");
        assert!(!put_back_holds_words(&queued, &mine.id, &prompts), "a member's own message is no carry-on");
        assert!(!put_back_holds_words(&queued[1..], &holding.id, &prompts), "off the queue already");
        assert!(!put_back_holds_words(&[], "failed-carry", &prompts));
        // Read, the queue decides, whatever is held; not read, only a hold
        // kept on disk keeps the head.
        for kept in [true, false] {
            assert!(stop_spares_head(Some(&queued), &holding.id, &prompts, kept), "kept {kept}");
            assert!(!stop_spares_head(Some(&queued), &mine.id, &prompts, kept), "kept {kept}");
            assert!(!stop_spares_head(Some(&[]), &holding.id, &prompts, kept), "gone, kept {kept}");
        }
        assert!(stop_spares_head(None, &holding.id, &prompts, true), "it may hold words, and never runs by itself");
        assert!(!stop_spares_head(None, &mine.id, &prompts, false), "left with no hold, it would run again after the stop");
    }

    /// Minor 3: someone's words are told apart from the hub's on their
    /// trimmed words, and kept as they wrote them: indentation and blank
    /// lines stay.
    #[test]
    fn kept_words_keep_their_indentation_and_blank_lines() {
        let pickup = crate::config::RECOVERY_PICKUP_PROMPT;
        let prompts = [pickup.to_owned(), String::new(), String::new()];
        let text = format!("{pickup}\n\n    let x = 1;\n    let y = 2;\n\n\n\nThen ship it\n\n  {pickup}  ");
        assert_eq!(hub_prompt_rest(&text, &prompts).as_deref(), Some("    let x = 1;\n    let y = 2;\n\n\n\nThen ship it"));
    }

    /// R2: what a due wake of a parked pickup does. A wake set before a
    /// later one is a no-op; past its time to live it is let go; a turn of
    /// it running or waiting, a thread moved to a machine, or one its
    /// harness's watch waits on is left be; else its sandbox is woken.
    #[test]
    fn a_due_parked_wake_wakes_only_a_parked_sandbox_thread_within_its_time() {
        let parked = PendingRecovery { parked: true, at: 1_000, wakes: 2, queued: Some("folded-1".into()), ..Default::default() };
        let step = |pending: Option<&PendingRecovery>, wakes, busy, in_sandbox, watched, now| parked_wake_step(pending, wakes, busy, in_sandbox, watched, now, 5_000, false);
        assert_eq!(step(Some(&parked), 2, false, true, false, 2_000), ParkedWake::Wake);
        assert_eq!(step(Some(&parked), 1, false, true, false, 2_000), ParkedWake::Skip, "a stale wake: a later one is set");
        assert_eq!(step(Some(&parked), 2, false, true, false, 6_001), ParkedWake::Expire, "past its time to live");
        assert_eq!(step(Some(&parked), 2, false, true, false, 6_000), ParkedWake::Wake, "at its time to live still");
        assert_eq!(step(Some(&parked), 2, true, true, false, 2_000), ParkedWake::Skip, "a turn of it runs or waits");
        assert_eq!(step(Some(&parked), 2, false, false, false, 2_000), ParkedWake::Skip, "moved to a machine");
        assert_eq!(step(Some(&parked), 2, false, true, true, 2_000), ParkedWake::Skip, "its harness's watch waits on it");
        assert_eq!(step(None, 0, false, true, false, 2_000), ParkedWake::Skip, "no longer parked");
        let kept = PendingRecovery { kept: true, parked: false, ..parked.clone() };
        assert_eq!(step(Some(&kept), 2, false, true, false, 2_000), ParkedWake::Skip, "words a stop kept are never woken");
    }

    /// HC-R2 FU-2 F3: a turn cut mid-flight in a sandbox and kept to take
    /// up (neither held nor parked) is woken for as a parked pickup is,
    /// within its time from the cut; a carry-on held for its node, or one
    /// folded in while it waits for room, never is.
    #[test]
    fn a_turn_cut_mid_flight_in_a_sandbox_is_woken_for_within_its_time() {
        let cut = PendingRecovery { turn: "t".into(), seq: 4, at: 1_000, why: "its node could not be reached for 120 s".into(), ..Default::default() };
        let step = |pending: &PendingRecovery, wakes, busy, in_sandbox, watched, now| parked_wake_step(Some(pending), wakes, busy, in_sandbox, watched, now, 5_000, false);
        assert_eq!(step(&cut, 0, false, true, false, 2_000), ParkedWake::Wake);
        assert_eq!(step(&cut, 0, false, true, false, 6_001), ParkedWake::Expire, "past its time from the cut");
        assert_eq!(step(&cut, 1, false, true, false, 2_000), ParkedWake::Skip, "a stale wake");
        assert_eq!(step(&cut, 0, true, true, false, 2_000), ParkedWake::Skip, "a turn of it runs or waits");
        assert_eq!(step(&cut, 0, false, false, false, 2_000), ParkedWake::Skip, "on a machine: its node coming back takes it up");
        assert_eq!(step(&cut, 0, false, true, true, 2_000), ParkedWake::Skip, "its harness's watch waits on it");
        for never in [PendingRecovery { held: true, ..cut.clone() }, PendingRecovery { folded: true, ..cut.clone() }, PendingRecovery { kept: true, ..cut.clone() }] {
            assert_eq!(step(&never, 0, false, true, false, 2_000), ParkedWake::Skip, "{never:?}");
        }
        let unstarted = PendingRecovery { parked: true, unstarted: true, queued: Some("msg-1".into()), ..cut.clone() };
        assert_eq!(step(&unstarted, 0, false, true, false, 2_000), ParkedWake::Wake, "a message whose turn never began");
        // Its worker's claims all settled: a cut mid-flight is let go too.
        assert_eq!(parked_wake_step(Some(&cut), 0, false, true, false, 2_000, 5_000, true), ParkedWake::Fence, "fenced: let go");
    }

    /// HC-R2 claim fencing (P2-3): a due wake of a parked pickup whose
    /// worker's claims all settled lets it go ([`Runner::fence_parked`]),
    /// its sandbox never woken, even past its time to live (no note for
    /// it); one not due to wake (a stale wake, a turn of it under way, moved
    /// to a machine, watched) is left be as ever.
    #[test]
    fn a_due_parked_wake_of_a_fenced_worker_lets_it_go_and_wakes_nothing() {
        let parked = PendingRecovery { parked: true, at: 1_000, wakes: 2, queued: Some("folded-1".into()), claims: Some(vec![(pill_proto::IdGen::new().id(1), 1)]), ..Default::default() };
        let fenced = |pending: Option<&PendingRecovery>, wakes, busy, in_sandbox, watched, now| parked_wake_step(pending, wakes, busy, in_sandbox, watched, now, 5_000, true);
        assert_eq!(fenced(Some(&parked), 2, false, true, false, 2_000), ParkedWake::Fence);
        assert_eq!(fenced(Some(&parked), 2, false, true, false, 9_000), ParkedWake::Fence, "past its time to live: let go with no note");
        assert_eq!(fenced(Some(&parked), 1, false, true, false, 2_000), ParkedWake::Skip, "a stale wake");
        assert_eq!(fenced(Some(&parked), 2, true, true, false, 2_000), ParkedWake::Skip, "a turn of it under way");
        assert_eq!(fenced(Some(&parked), 2, false, false, false, 2_000), ParkedWake::Skip, "moved to a machine");
        assert_eq!(fenced(Some(&parked), 2, false, true, true, 2_000), ParkedWake::Skip, "its harness's watch waits on it");
    }

    /// What these futures cost the frames that poll them, read off their
    /// functions' types: an unoptimised build (every test run) copies an
    /// awaited future into each frame that polls it, and the runner's
    /// batch of events polls deep already, on a worker's 2 MiB stack
    /// (`way_in::future_sizes` says the same of the way in). A stop's
    /// pickup grown here overflowed it.
    #[test]
    fn the_pickups_futures_stay_small() {
        fn two<'a, A: 'a, B: 'a, F, Fut>(_: F) -> usize
        where
            F: FnOnce(&'a mut Runner, A, B) -> Fut,
        {
            std::mem::size_of::<Fut>()
        }
        fn one<'a, A: 'a, F, Fut>(_: F) -> usize
        where
            F: FnOnce(&'a mut Runner, A) -> Fut,
        {
            std::mem::size_of::<Fut>()
        }
        fn three<'a, A: 'a, B: 'a, C: 'a, F, Fut>(_: F) -> usize
        where
            F: FnOnce(&'a mut Runner, A, B, C) -> Fut,
        {
            std::mem::size_of::<Fut>()
        }
        fn four<'a, A: 'a, B: 'a, C: 'a, D: 'a, F, Fut>(_: F) -> usize
        where
            F: FnOnce(&'a mut Runner, A, B, C, D) -> Fut,
        {
            std::mem::size_of::<Fut>()
        }
        let sizes = [
            ("forget_pickup", two::<&ThreadId, Forget, _, _>(Runner::forget_pickup)),
            ("kept_hold", two::<&ThreadId, &Thread, _, _>(Runner::kept_hold)),
            ("stop_drops_pickup", two::<&ThreadId, Option<&str>, _, _>(Runner::stop_drops_pickup)),
            ("recovery_event", two::<&ThreadId, &Event, _, _>(Runner::recovery_event)),
            ("expired", two::<&ThreadId, &PendingRecovery, _, _>(Runner::expired)),
            ("expire_parked", two::<&ThreadId, &PendingRecovery, _, _>(Runner::expire_parked)),
            ("wake_parked", two::<&ThreadId, u8, _, _>(Runner::wake_parked)),
            ("give_up_last_turn", three::<&ThreadId, &Thread, String, _, _>(Runner::give_up_last_turn)),
            ("park_pickup", four::<&ThreadId, &Thread, u64, bool, _, _>(Runner::park_pickup)),
            ("park_unstarted", four::<&ThreadId, &Thread, bool, bool, _, _>(Runner::park_unstarted)),
            ("let_go_unstarted", three::<&ThreadId, &Thread, bool, _, _>(Runner::let_go_unstarted)),
            ("take_up_in_sandbox", four::<&ThreadId, &PendingRecovery, u8, Option<PickupCheck>, _, _>(Runner::take_up_in_sandbox)),
            ("fence_pickup", two::<&ThreadId, &str, _, _>(Runner::fence_pickup)),
            ("restore_held", three::<&Thread, &ThreadView, bool, _, _>(Runner::restore_held)),
            ("someone_acted", two::<&ThreadId, &Event, _, _>(Runner::someone_acted)),
            ("finish_kept", one::<&ThreadId, _, _>(Runner::finish_kept)),
            ("queue_words_left", two::<&ThreadId, &PendingRecovery, _, _>(Runner::queue_words_left)),
            ("keep_room_wait_carry_on", two::<&ThreadId, u64, _, _>(Runner::keep_room_wait_carry_on)),
        ];
        eprintln!("{sizes:?}");
        for (name, size) in sizes {
            assert!(size <= 16 * 1024, "{name}'s future is {size} bytes: keep what it awaits on the heap");
        }
    }

    /// A file that came onto a message still waiting names that message,
    /// which is a person's: the event itself says it is a file, and nobody
    /// acting.
    #[test]
    fn a_file_that_came_is_told_from_someone_acting() {
        let event = |detail: serde_json::Value| -> Event {
            serde_json::from_value(serde_json::json!({ "seq": 1, "rev": 1, "at": 1, "actor": { "kind": "hub" }, "cause": { "kind": "command", "id": "c1" }, "kind": "thread.message_queued", "row": { "kind": "thread", "id": "thr_01M90GF409V5KE71TTKBFF69G1" }, "detail": detail })).unwrap()
        };
        assert!(file_came(&event(serde_json::json!({ "message": "held:r:m1", "opened_file": true, "waiting": 2, "via": "iMessage" }))));
        assert!(!file_came(&event(serde_json::json!({ "message": "held:r:m1", "waiting": 2, "via": "iMessage" }))));
    }

    /// Review 2 B: a kept hold points at what heads the queue only when its
    /// words were queued (now, or already by a hub stopped in between);
    /// words never queued (an archived thread, the record refusing them)
    /// keep their text on disk, never pointed at an unrelated head.
    #[test]
    fn a_kept_hold_keeps_its_words_until_they_are_queued() {
        let first = || Some("folded-carry-on".to_owned());
        assert_eq!(held_head(Some("failed-words".into()), false, first()), Some("failed-words".into()), "queued now: the newest queued heads it");
        assert_eq!(held_head(None, true, first()), first(), "queued already, before a stop of the hub: what heads the queue");
        assert_eq!(held_head(None, false, first()), None, "never queued: never the queue's head (often the carry-on about to go)");

        let marker = PendingRecovery { turn: "t".into(), seq: 7, kept: true, text: Some("And count the links too".into()), ..Default::default() };
        assert!(words_left(&marker));
        let unqueued = kept_once_queued(marker.clone(), None, false);
        assert_eq!(unqueued, marker, "nothing queued: its words stay on disk");
        assert!(words_left(&unqueued), "and are queued when it is next looked at");
        assert_eq!(kept_once_queued(marker.clone(), Some("failed-other".into()), false), marker, "others queued, its own words not: kept still");
        let done = kept_once_queued(marker.clone(), Some("failed-words".into()), true);
        assert_eq!((done.queued.as_deref(), done.text.as_deref(), done.kept), (Some("failed-words"), None, true), "{done:?}");
        assert!(!words_left(&done));
        let gone = kept_once_queued(marker, None, true);
        assert!(!words_left(&gone) && gone.queued.is_none(), "queued before and taken since: nothing left on disk: {gone:?}");
    }

    /// Stuck-queued P1: a sandbox start that failed for now (not reached,
    /// slow, the network, an upstream down, full, busy or rate limited) is
    /// told from one refused for good (a key, a bill, what was asked, the
    /// image, the thread put away), each as the hub and its providers say
    /// them; of several providers tried, one that failed for now is enough.
    #[test]
    fn a_sandbox_start_that_failed_for_now_is_told_from_one_refused_for_good() {
        let transient = [
            // The live report's own words.
            "endpoint: boat.dev could not be reached: no answer within 25 s",
            "network: create: endpoint: boat.dev could not be reached: no answer within 25 s",
            "its Mock Cloud sandbox is being made ready",
            "the sandbox at 10.0.0.7:41932 could not be reached: error sending request for url (http://10.0.0.7:41932/ws)",
            "the sandbox's link ended before it was welcomed",
            "Boat lost the sandbox before it ran",
            "its server did not answer within 30 s",
            "create: operation timed out",
            "create: Timeout waiting for the VM",
            "resume: connection reset by peer",
            "create: tcp connect error: Connection refused (os error 111)",
            "dns error: failed to lookup address information",
            "image: failed to download the base",
            "resume: 502 Bad Gateway",
            "create: HTTP 503",
            "create: status=504",
            "http_503: create: upstream",
            "create: 429",
            "create: 500 internal server error",
            "rate_limited: create: Too Many Requests",
            "busy: create: the provider is overloaded",
            "unavailable: create: the provider is down",
            "capacity_exhausted: create: max concurrent VMs",
            // A stop that outlasted the wake, and a wake that timed out.
            "sandbox_stopping: resume: a stop holds the machine",
            "resume: boat.dev answered 409 (sandbox_stopping): a stop holds the machine",
            "resume: boat.dev answered 409 (sandbox_busy): a resume holds the machine",
            "resume: boat.dev could not be reached: no answer within 25 s",
            "Boat has no room to wake this thread's sandbox now: no other thread's sandbox there is idle to put to sleep (full). It stays asleep and wakes with a later turn.",
            "Boat is busy and cannot wake this thread's sandbox now (rate limited). It stays asleep and wakes with a later turn.",
            // Stopped again by its provider's operator as it was woken.
            "Proxmox Threads 1's sandbox stopped while being reached. It stays asleep and wakes with a later turn.",
            "Home Sandbox is at capacity",
            "endpoint: 503 Service Unavailable",
            "create: the plugin did not answer in time",
            // A count of time beside a number that is a status elsewhere.
            "Boat's sandbox did not run within 400 s",
            // Several providers: one for now is enough.
            "no sandbox provider could make this thread's sandbox: Lab Sandbox: invalid_input: create: cannot make one now; Mock Cloud: network: create: endpoint: boat.dev could not be reached: no answer within 25 s",
            "no sandbox provider could make this thread's sandbox: Lab Sandbox: capacity_exhausted: create: full; Mock Cloud: provider_paused: create: paused",
            // A provider paused by its operator (#48008): unpaused with no
            // try of ours, so waited out with backoff, never let go.
            "provider_paused: create: paused by its owner",
            "resume: home-sandboxd is paused by operator",
            "Home Sandbox is paused and cannot wake this thread's sandbox now (provider_paused: resume: home-sandboxd is paused by operator). It stays asleep and wakes with a later turn.",
            "no sandbox provider could make this thread's sandbox: Home Sandbox: provider_paused: create: paused by its owner; boat.dev: invalid_input: create: no such size",
            // One that has not the base, beside one that only failed for now.
            "no sandbox provider could make this thread's sandbox: Lab: Lab has no `t3os` base: it started from `ubuntu` instead; Mock Cloud: create: HTTP 503",
        ];
        for why in transient {
            assert!(is_transient_sandbox_start_error(why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(why), "never for good: {why}");
        }
        let permanent = [
            "auth: create: 401 unauthorized: the key was refused",
            "create: HTTP 403 Forbidden",
            "Proxmox Threads 1: create: HTTP 403 Forbidden",
            "Proxmox Threads 1: resume: HTTP 403",
            "create: 404",
            "create: 402 Payment Required",
            "create: invalid api key",
            "create: insufficient credits on the account",
            "billing: create: the card was declined",
            "create: the plugin printed its secret back: its answer was dropped",
            "invalid_input: create: no such size",
            "bad_args: create: --ttl",
            "unsupported: create: inbound",
            "not_found: resume: no such sandbox",
            "create: no such image: pill-rust",
            "create: invalid image reference",
            "size_refused: create: xlarge",
            "the provider is disabled",
            // Paused for good: the account's bill, or a sandbox paused
            // until it is resumed, never an operator's pause.
            "forbidden: account paused for billing",
            "provider_paused: create: unauthorized: the account is paused",
            "sandbox_paused: resume: E2B's sandbox sbx_1 is paused: resume it first",
            "its pill-node is too old for this hub",
            "Boat runs no thread in its sandboxes",
            "this hub runs no thread in a Boat sandbox",
            "none of its sandbox providers runs threads",
            "Lab has no `t3os` base: it started from `ubuntu` instead",
            "no sandbox provider could make this thread's sandbox: Lab: Lab has no `t3os` base: it started from `ubuntu` instead; Mock Cloud: size_refused: create: no `t3os` here",
            "the thread was archived while its sandbox was made",
            "Boat is being removed",
            "the sandbox is being destroyed",
            "the thread is sealed",
            "create: 422 Unprocessable Entity",
            // A plugin that broke its own contract: the same next time.
            "create: the plugin did not answer in JSON",
            "endpoint: the plugin did not say the address is private",
            "endpoint: the plugin gave no https:// address",
            "endpoint: the plugin gave the provider's own key as the address's header: refused",
            // Refused for good beside words of a passing failure: for good.
            "invalid_input: create: timeout must be at most 3600",
            "auth: create: 401 after the request timed out",
            // Every provider refused it for good.
            "no sandbox provider could make this thread's sandbox: Lab Sandbox: invalid_input: create: cannot make one now; Mock Cloud: auth: create: 401 unauthorized",
        ];
        for why in permanent {
            assert!(is_permanent_sandbox_start_error(why), "for good: {why}");
            assert!(!is_transient_sandbox_start_error(why), "never for now: {why}");
        }
        // Neither: said as before, parked again only if parked before.
        for why in ["no node was there to run it", "", "   ", "the harness said something odd", "no sandbox provider could make this thread's sandbox: "] {
            assert!(!is_transient_sandbox_start_error(why) && !is_permanent_sandbox_start_error(why), "neither: {why:?}");
        }
        // A number that only looks like a status: a port, an address, a
        // version, a longer number, a count.
        for why in ["the sandbox at 127.0.0.1:5003 said no", "the sandbox at host:502 said no", "version 1.502.3 said no", "sandbox 15003 said no", "id sbx_500a said no", "50000 said no"] {
            assert!(!is_transient_sandbox_start_error(why), "no status in: {why}");
        }
        for why in ["the sandbox at 127.0.0.1:401 said no", "version 2.403.1 said no", "sandbox 14041 said no"] {
            assert!(!is_permanent_sandbox_start_error(why), "no status in: {why}");
        }
        assert!(has_status("HTTP 503.", "503") && has_status("(503)", "503") && has_status("503", "503") && has_status("status=503,", "503"));
        assert!(!has_status("5030", "503") && !has_status(":503", "503") && !has_status("1.503", "503") && !has_status("503.1", "503"));
        // A duration is never a status, with a space or none before its unit.
        for (text, code) in [("within 404 ms", "404"), ("within 500 s", "500"), ("within 400 s", "400"), ("within 500s", "500"), ("after 429 sec.", "429"), ("for 503 secs", "503"), ("for 502 min", "502"), ("for 504 mins,", "504")] {
            assert!(!has_status(text, code), "a duration, not a status: {text}");
        }
        // A word that only starts like a unit is no unit: still a status.
        assert!(has_status("503 service unavailable", "503") && has_status("500 server error", "500") && has_status("404 missing", "404") && has_status("429 minutes", "429"));
        // A bare `endpoint:` says nothing of its own: neither, unless the
        // rest of its words do.
        assert!(!is_transient_sandbox_start_error("endpoint: something odd") && !is_permanent_sandbox_start_error("endpoint: something odd"));
    }

    /// GitHub answers its rate limits with a 403: a clone that failed so,
    /// its tries on the hub spent, is waited out as any rate limit is,
    /// unless any other word or status of a refusal comes with it.
    #[test]
    fn a_clone_refused_by_the_rate_limit_is_waited_out() {
        let failed = |said: &str| format!("https://github.com/acme/web.git could not be seeded: its clone failed: remote: {said}\nfatal: unable to access 'https://github.com/acme/web.git/': The requested URL returned error: 403");
        let several = |why: &str| format!("no sandbox provider could make this thread's sandbox: Lab: {why}; Mock: unauthorized: create: no");
        for limit in ["API rate limit exceeded for user ID 1234567.", "You have exceeded a secondary rate limit."] {
            let why = failed(limit);
            says_it_passes(&why);
            says_it_passes(&several(&why));
            // Its seeding's note of a key that did not come changes nothing.
            says_it_passes(&why.replace("its clone failed: ", "its clone failed (Git account octo@github.com does not reach this project): "));
            for refusal in [
                "fatal: Authentication failed for 'https://github.com/acme/web.git/'",
                "remote: Invalid username or token.",
                "remote: Repository not found.",
                "remote: Access denied",
                "remote: Forbidden",
                "The requested URL returned error: 401",
                "The requested URL returned error: 404",
                "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
            ] {
                let refused = format!("{why}\n{refusal}");
                says_for_good(&refused);
                says_for_good(&several(&refused));
            }
        }
        // A 403 alone, or of a repository named for the limit: for good.
        says_for_good(&failed("Write access to repository not granted."));
        for name in ["api-rate-limit-exceeded", "secondary-rate-limit"] {
            says_for_good(&failed("Write access to repository not granted.").replace("acme/web", &format!("acme/{name}")));
        }
    }

    /// A repository's address is no reason: one named for a word of a
    /// refusal, or of a failure for now, or for a status, is read by what
    /// is said beside it.
    #[test]
    fn a_repositorys_address_never_says_why_a_start_failed() {
        for repo in ["https://github.com/acme/billing.git", "https://github.com/acme/Disabled", "https://git.corp.invalid/scm/authentication/401.git"] {
            for why in [
                format!("{repo} could not be seeded: its checkout failed: it exited 124"),
                format!("{repo} could not be seeded: its checkout failed: Updating files (it exited 124)"),
                format!("{repo} could not be seeded: its clone failed: fatal: unable to access '{repo}/': the requested URL returned error: 503"),
                format!("no sandbox provider could make this thread's sandbox: Lab: {repo} could not be seeded: seeding ran out of time (timed out); Mock: unauthorized: create: no"),
                // Its address last, before the next provider's.
                format!("no sandbox provider could make this thread's sandbox: Lab: timed out on {repo}; Mock: unauthorized: create: no"),
                format!("no sandbox provider could make this thread's sandbox: Lab: something odd on {repo}; Mock: network: create: no"),
            ] {
                assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
                assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
            }
            let refused = format!("{repo} could not be seeded: its clone failed: fatal: Authentication failed for '{repo}/' (timed out)");
            assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
            let other = format!("{repo} could not be seeded: its checkout failed: No space left on device");
            assert!(!is_transient_sandbox_start_error(&other) && !is_permanent_sandbox_start_error(&other), "neither: {other}");
        }
        let named = "https://github.com/acme/rate_limit.git could not be seeded: its checkout failed: No space left on device";
        assert!(!is_transient_sandbox_start_error(named), "{named}");
        assert_eq!(without_addresses("a `https://x.invalid/billing` b http://y.invalid/401"), "a `https://` b http://");
        assert_eq!(without_addresses("the plugin gave no https:// address"), "the plugin gave no https:// address");
        // What it stands in goes on after it.
        assert_eq!(without_addresses("a (https://x.invalid/billing): b (http://y.invalid/401); c http://z.invalid; d"), "a (https://): b (http://); c http://; d");
    }

    /// #itm_01MAMNGEW05CWB8EPT054A7N4A: nor is a repository's name said
    /// without its address: the folder it is checked out in, of several
    /// (`crate::sandbox_git::dir_of`), and a required one that cannot be
    /// seeded, named as its project has it. Each reads as one of any other
    /// name does.
    #[test]
    fn a_repositorys_folder_or_name_never_says_why_a_start_failed() {
        let several = |why: &str| format!("no sandbox provider could make this thread's sandbox: Lab: {why}; Mock: unauthorized: create: no");
        for name in ["web", "billing", "authentication", "disabled", "sealed", "unsupported-api", "rate_limit", "timeout", "401", "503"] {
            let failed = |said: &str| format!("https://github.com/acme/{name}.git could not be seeded: its checkout failed: {said}");
            // Cut off, or the way to it slow: for now, whatever its folder.
            for said in [
                format!("fatal: Unable to create '/home/user/work/{name}/.git/index.lock': File exists. (it exited 137)"),
                format!("mkdir: cannot create directory \u{2018}/home/user/work/{name}/.git\u{2019}: Connection timed out"),
                format!("tar: /home/user/work/{name}/.git: Cannot open: Connection timed out"),
                format!("error: unable to write file (/home/user/work/{name}) (it exited 143)"),
            ] {
                for why in [failed(&said), several(&failed(&said))] {
                    assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
                    assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
                }
            }
            // Refused for good beside it still is.
            for said in [format!("/home/user/work/{name}: 403 forbidden"), format!("rm: '/home/user/work/{name}': unsupported (it exited 137)")] {
                let why = failed(&said);
                assert!(is_permanent_sandbox_start_error(&why) && !is_transient_sandbox_start_error(&why), "for good: {why}");
            }
            // Neither, whatever its folder or its name.
            for why in [
                failed(&format!("fatal: cannot write '/home/user/work/{name}/.git/index': No space left on device")),
                format!("the project's repository acme/{name} cannot be seeded: its Git account is gone; set one for it in the project's settings"),
                format!("the project's repository github.com:acme/{name} cannot be seeded: it names no forge profile or Git account; set one for it in the project's settings"),
                format!("the project's repository acme//{name} cannot be seeded: `acme//{name}` is not a repository's path"),
            ] {
                assert!(!is_transient_sandbox_start_error(&why) && !is_permanent_sandbox_start_error(&why), "neither: {why}");
            }
        }
        // What is no name is read as it was: a word with a `/` in it, a
        // status after one, a path's end.
        assert_eq!(without_names("read tcp 10.0.0.7: i/o timeout"), "read tcp 10.0.0.7: i/o timeout");
        assert_eq!(without_names("http/1.1 503; auth/unauthorized"), "http/1.1 503; auth/unauthorized");
        assert_eq!(without_names("the plugin gave no https:// address"), "the plugin gave no https:// address");
        assert_eq!(without_names("get /v1/billing: 402, '/w/401' (/w/503); at=/w/sealed"), "get /: 402, '/' (/); at=/");
        assert_eq!(without_names("a / b //billing/x c /"), "a / b / c /");
        assert_eq!(without_names("the project's repository acme/billing was archived"), "the project's repository acme/billing was archived");
    }

    /// A required repository its project names with a `/` last is said again
    /// without it (`crate::sandbox_git::repo_url`): left out there too.
    #[test]
    fn a_repository_named_with_a_slash_last_never_says_why_a_start_failed() {
        for name in ["web", "billing", "disabled", "timeout", "rate_limit"] {
            for (named, again) in [
                (format!("acme//{name}/"), format!("acme//{name}")),
                (format!("github.com:acme/{name}/"), format!("github.com:acme/{name}")),
                (format!("acme//{name} /"), format!("acme//{name}")),
                (format!("acme/./{name}//"), format!("acme/./{name}")),
            ] {
                let why = format!("the project's repository {named} cannot be seeded: `{again}` is not a repository's path");
                assert!(!is_transient_sandbox_start_error(&why) && !is_permanent_sandbox_start_error(&why), "neither: {why}");
            }
        }
        // Nothing but a `/`: no name to leave out.
        assert_eq!(without_names("the project's repository / cannot be seeded: `` is not a repository's path"), "the project's repository  cannot be seeded: `` is not a repository's path");
    }

    /// Names a member may give what is theirs, each a word a start's failure
    /// is told by.
    const TELLING_NAMES: [&str; 7] = ["Billing", "Disabled", "Unauthorized", "Timeout", "Rate limit", "401", "503"];

    fn says_neither(why: &str) {
        assert!(!is_transient_sandbox_start_error(why) && !is_permanent_sandbox_start_error(why), "neither: {why}");
    }

    fn says_it_passes(why: &str) {
        assert!(is_transient_sandbox_start_error(why) && !is_permanent_sandbox_start_error(why), "passes: {why}");
    }

    fn says_for_good(why: &str) {
        assert!(!is_transient_sandbox_start_error(why) && is_permanent_sandbox_start_error(why), "for good: {why}");
    }

    /// `git@ billing//`: its user left out, a space begins the name in both
    /// places it is said.
    #[test]
    fn a_repository_named_after_a_user_and_a_space_never_says_why_a_start_failed() {
        for name in ["web", "billing", "disabled", "timeout", "rate_limit"] {
            for (named, again) in [(format!(" {name}//"), format!(" {name}")), (format!(" acme//{name}/ "), format!(" acme//{name}")), (format!(" {name}"), format!(" {name}"))] {
                let why = format!("{}{named}{}`{again}` is not a repository's path", UNSEEDABLE_REPO.0, UNSEEDABLE_REPO.1);
                assert_eq!(without_names(&why), "the project's repository  cannot be seeded: `` is not a repository's path");
                says_neither(&why);
            }
        }
    }

    /// A file Git names by its path in the repository is no reason; what is
    /// said after it is.
    #[test]
    fn a_file_in_the_repository_never_says_why_a_start_failed() {
        for file in ["public/404.html", "src/authentication", "src/billing/index.ts", "docs/rate limit.md", "timeout", "it's disabled/503"] {
            for said in [
                format!("error: unable to create file {file}"),
                format!("fatal: cannot create directory at '{file}'"),
                format!("error: unable to unlink old '{file}'"),
                format!("error: unable to write file {file}"),
                format!("fatal: unable to stat just-written file {file}"),
                format!("error: read error while indexing {file}"),
                format!("error: invalid path '{file}'"),
                format!("fatal: could not open '{file}' for writing"),
                format!("mkdir: cannot create directory \u{2018}{file}\u{2019}"),
                format!("tar: {file}: Cannot open"),
            ] {
                let checkout = format!("its checkout failed: {said}");
                says_neither(&format!("{checkout}: No such file or directory"));
                says_it_passes(&format!("{checkout}: Connection timed out"));
                says_for_good(&format!("{checkout}: Unauthorized"));
            }
            says_it_passes(&format!("its checkout failed: fatal: {file}: smudge filter lfs failed: connection timed out"));
        }
        // A word is never left out for the `/` in it, or its quotes.
        for refused in ["create: auth/unauthorized", "create: 'unauthorized'", "create: the request was refused: \"invalid api key\"", "error: unable to create file a/b: 403", "tar: unauthorized tar: a/b: Cannot open"] {
            says_for_good(refused);
        }
        assert_eq!(without_names("error: unable to create file public/404.html: connection timed out"), "error: unable to create file : connection timed out");
        // Cut short, or several on one line: each up to its own end.
        assert_eq!(without_names("error: unable to create file public/404.html fatal: unauthorized"), "error: unable to create file  fatal: unauthorized");
        assert_eq!(without_names("error: unable to create file public/404.html"), "error: unable to create file ");
        assert_eq!(without_names("fatal: cannot create directory at 'src/auth"), "fatal: cannot create directory at 'src/auth");
    }

    /// A sandbox provider's name is no reason, one alone or of several.
    #[test]
    fn a_providers_name_never_says_why_a_start_failed() {
        for name in TELLING_NAMES {
            for after in AFTER_PROVIDER {
                // Some say that it passes, or is for good: as they do of any
                // provider.
                let (why, other) = (format!("{name} {after}"), format!("Home {after}"));
                assert_eq!(sandbox_words(&why), *after);
                assert_eq!(is_transient_sandbox_start_error(&why), is_transient_sandbox_start_error(&other), "{why}");
                assert_eq!(is_permanent_sandbox_start_error(&why), is_permanent_sandbox_start_error(&other), "{why}");
            }
            for (before, after) in AROUND_PROVIDER {
                says_neither(&format!("pill-node {before}{name}{after}no"));
                says_it_passes(&format!("pill-node {before}{name}{after}connection refused"));
                says_for_good(&format!("pill-node {before}{name}{after}unauthorized"));
            }
            says_neither(&format!("{name}: its plugin cannot size a sandbox"));
            says_neither(&format!("{NO_PROVIDER_COULD}{name}: create: no; {name}: create: no; {name} 2: create: no"));
            says_it_passes(&format!("{NO_PROVIDER_COULD}{name}: create: no; {name}: create: connection refused"));
            says_for_good(&format!("{NO_PROVIDER_COULD}{name}: create: unauthorized; {name}: create: the card was declined: payment required"));
            // What is said before a name is read, as what follows it is.
            says_for_good(&format!("create: unauthorized: {name} gives no address into its sandboxes"));
            says_for_good(&format!("{name} could not say what it takes: invalid api key"));
        }
        // A plugin's code begins the rest of a reason with a `"; "` in it.
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; busy: try later"));
        says_neither(&format!("{NO_PROVIDER_COULD}Home: create: no; Busy: create: no"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; connection timed out: retry"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; POST /v1 connection timed out: retry"));
        says_neither(&format!("{NO_PROVIDER_COULD}Home: create: no; Payment Required: create: no; Service Unavailable 2: create: no"));
    }

    /// A forge profile's name, a Git account's and a forge's host are no
    /// reason; what a seeding's note says of them is.
    #[test]
    fn a_forges_names_never_say_why_a_start_failed() {
        let asked = "fatal: could not read Username for 'https://github.com': terminal prompts disabled";
        for name in TELLING_NAMES {
            let host = format!("{}.example.com", name.replace(' ', "-"));
            says_neither(&format!("{}acme/web{}{}{name}{}", UNSEEDABLE_REPO.0, UNSEEDABLE_REPO.1, PROFILE_OF_NO_SITE.0, PROFILE_OF_NO_SITE.1));
            says_neither(&format!("{}acme/web{}https://git.example.com/acme/web.git{}{host}{}", UNSEEDABLE_REPO.0, UNSEEDABLE_REPO.1, NOT_ON_ITS_FORGE.0, NOT_ON_ITS_FORGE.1));
            says_neither(&format!("its clone failed: fatal: unable to access: could not resolve host: {host}"));
            says_it_passes(&format!("its clone failed: fatal: failed to connect to {host} port 443: connection timed out"));
            // Refused for good, as it says, whatever the name.
            for refused in [
                format!("github profile {name}{PROFILE_READ_ONLY}a push needs it at Standard"),
                format!("github profile {name}{PROFILE_NOT_GIVEN} where this runs, or is not signed in"),
                format!("forgejo profile {name}{PROFILE_KEEPS_NONE} on a machine of yours"),
                format!("the laptop gave something that is not a token for gitlab profile {name}"),
            ] {
                let why = format!("its clone failed ({refused}): {asked}");
                says_for_good(&why);
                assert!(!sandbox_words(&why).contains(&format!("profile {}", name.to_lowercase())), "{why}");
            }
            // A token that did not come for now, and one that failed.
            says_it_passes(&format!("its clone failed (the laptop gave no token for github profile {}: connection refused): {asked}", name.replace(' ', "-")));
            says_for_good(&format!("its clone failed (the laptop gave no token for github profile {}: not logged in): {asked}", name.replace(' ', "-")));
            says_for_good(&format!("its clone failed (the laptop could not give a token for {host}: not logged in): {asked}"));
        }
        // No note's words, or a profile that is none of a forge's: read.
        assert_eq!(without_names("the aws profile billing is gone"), "the aws profile billing is gone");
        assert_eq!(without_names("git account octo@billing.example.com does not reach this project"), "git account  does not reach this project");
    }

    /// What Git says over several lines, a `"; "` in the first, is one reason:
    /// its provider's alone, or another's after one that refused.
    #[test]
    fn a_reason_going_on_to_another_line_keeps_what_begins_it() {
        let seeding = "https://github.com/acme/site.git could not be seeded: its clone failed: error: RPC failed";
        for said in [
            "curl 28 SSL connection timeout\nfatal: the remote end hung up unexpectedly",
            "curl 28 Connection timeout after 300012 ms\nfatal: expected flush after ref listing",
            "curl 28 Timeout was reached\nfatal: the remote end hung up unexpectedly",
        ] {
            for first in ["", "Home: create: no; "] {
                let why = format!("{NO_PROVIDER_COULD}{first}Mock Cloud: {seeding}; {said}");
                says_it_passes(&why);
                assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out too: {why}");
            }
            says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: unauthorized; Mock Cloud: {seeding}; {said}"));
        }
        // A word of the next provider's name, on a line of its own, is none.
        says_neither(&format!("{NO_PROVIDER_COULD}Mock Cloud: {seeding}; curl 92 HTTP/2 stream 5 was not closed cleanly\nfatal: early EOF; Timeout: create: no"));
    }

    /// What begins a later reason is looked at as that reason says it, never
    /// as another says the same word within parentheses.
    #[test]
    fn a_providers_name_is_told_by_its_own_reason_alone() {
        let why = format!("{NO_PROVIDER_COULD}Home: create: unauthorized (detail; busy: retry); Busy: create: no");
        assert!(!is_transient_sandbox_start_error(&why), "{why}");
        assert_eq!(sandbox_words(&why), "create: unauthorized (detail; busy: retry); create: no");
        // Each is found where it was said, whatever lowercases to more bytes.
        assert_eq!(sandbox_words(&format!("  {NO_PROVIDER_COULD}\u{130}\u{130}: create: \u{130}; Busy: create: no; busy: Later ")), "create: i\u{307}; create: no; busy: later");
    }

    /// A status with its `HTTP`, or a word of a failure after others, begins
    /// the rest of a reason; a status or such a word alone is a name.
    #[test]
    fn a_status_or_several_words_of_a_failure_begin_no_providers_name() {
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; HTTP 503: try later"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; http 429: try later"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; HTTP/1.1 503: gave up"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; HTTP/2 503: gave up"));
        says_for_good(&format!("{NO_PROVIDER_COULD}Home: create: unauthorized; HTTP 401: bad key"));
        says_it_passes(&format!("{NO_PROVIDER_COULD}Home: create: no; TLS handshake timeout: retry"));
        for name in TELLING_NAMES.into_iter().chain(["Busy", "Service Unavailable", "Payment Required", "HTTP 5030", "Home Timeout"]) {
            says_neither(&format!("{NO_PROVIDER_COULD}Home: create: no; {name}: create: no"));
        }
    }

    /// A provider's name within parentheses goes no further back than them;
    /// those in its name are its own.
    #[test]
    fn a_providers_name_in_parentheses_leaves_what_is_said_before_them() {
        let why = "create: unauthorized (Home's sandbox did not run within 120 s)";
        says_for_good(why);
        assert_eq!(sandbox_words(why), "create: unauthorized ('s sandbox did not run within 120 s)");
        assert_eq!(sandbox_words("Billing (US)'s sandbox did not run within 120 s"), "'s sandbox did not run within 120 s");
        assert_eq!(sandbox_words("create: no (Billing (US)'s sandbox did not run within 120 s)"), "create: no ('s sandbox did not run within 120 s)");
    }

    /// A forge's port is its host's: the login said after it is left out too.
    #[test]
    fn a_forges_host_is_left_out_with_its_port_and_login() {
        for host in ["git.corp.invalid", "git.corp.invalid:8443", "[2001:db8::1]:8443", "[::1]"] {
            let note = |login: &str, error: &str| format!("gh on the laptop cannot sign in to {host} as {login} (error): {error}; sign in again there or switch this Git account to an app/token sign-in");
            let why = |login: &str, error: &str| format!("https://git.corp.invalid:8443/acme/web.git could not be seeded: its clone failed ({}): fatal: could not read Username for 'https://git.corp.invalid:8443': terminal prompts disabled", note(login, error));
            says_it_passes(&why("unauthorized", "connection reset"));
            says_for_good(&why("eof", "keychain locked"));
            assert_eq!(without_names(&format!("gh is signed in to {host} as billing, not timeout")), "gh is signed in to ");
            assert_eq!(without_names(&format!("git account octo@{host} does not reach this project")), "git account  does not reach this project");
        }
        // No port: what is said after the host.
        assert_eq!(without_names("could not resolve host: billing.example: 503"), "could not resolve host: : 503");
        assert_eq!(without_names("connect to billing.example:x1"), "connect to :x1");
        assert_eq!(without_names("connect to billing.example:80x"), "connect to :80x");
    }

    /// What a token is for is a forge's host only as the hub or its node says
    /// so, never as a provider does.
    #[test]
    fn what_a_providers_token_is_for_is_read() {
        says_for_good("create: invalid token for authentication");
        says_for_good("create: no token for billing");
        for said in ["gh on the laptop could not give a token for", "gh on the laptop gave no usable token for", "gh in this profile gave no token for"] {
            assert_eq!(without_names(&format!("{said} billing.example.com:8443: no")), format!("{said} : no"));
        }
    }

    /// A file's name whose quote never closes on its line is read, and takes
    /// in nothing of the next; one after it is left out still.
    #[test]
    fn a_files_name_cut_short_takes_in_nothing_after_its_line() {
        says_for_good("its checkout failed: fatal: cannot create directory at 'src/foo\nfatal: unauthorized 'bar'");
        assert_eq!(without_names("fatal: cannot create directory at 'src/foo\nfatal: cannot create directory at 'src/billing': no"), "fatal: cannot create directory at 'src/foo\nfatal: cannot create directory at '': no");
    }

    /// A status said right after a path, in parentheses, is read.
    #[test]
    fn a_status_right_after_a_path_is_read() {
        assert_eq!(without_names("post /v1/billing(403)"), "post /(403)");
        let refused = "create: POST /v1/sandboxes(403)";
        assert!(is_permanent_sandbox_start_error(refused) && !is_transient_sandbox_start_error(refused), "{refused}");
        let down = "create: POST /v1/sandboxes(503)";
        assert!(is_transient_sandbox_start_error(down) && !is_permanent_sandbox_start_error(down), "{down}");
    }

    /// What a seeding reads as cut off (`crate::sandbox_git`) is told by the
    /// failure's words, never by the folder it was in.
    #[test]
    fn a_folder_never_says_a_failure_passes() {
        for name in ["web", "timeout", "rate_limit", "503"] {
            let lasting = format!("its checkout failed: fatal: cannot write '/workspace/{name}/.git/index': no space left on device");
            assert!(!says_transient(&lasting), "not for now: {lasting}");
            for said in ["connection timed out", "(it exited 137)", "503 service unavailable"] {
                let passing = format!("its checkout failed: tar: /workspace/{name}/.git: {said}");
                assert!(says_transient(&passing), "for now: {passing}");
            }
        }
        assert!(!says_transient("https://github.com/acme/timeout.git could not be seeded: no space left on device"));
    }

    /// A repository's clone too slow is waited out as a passing failure is,
    /// told apart so it is tried only a few times; beside another provider's
    /// passing failure, that one is waited out.
    #[test]
    fn a_clone_too_slow_is_told_from_what_is_waited_out_for_as_long_as_it_takes() {
        for why in [
            "https://github.com/acme/billing.git could not be seeded: its clone took longer than 180 s (timed out)",
            "https://github.com/acme/site.git could not be seeded: its fetch took longer than 180 s (timed out)",
            "https://github.com/acme/site.git could not be seeded: packing its clone took longer than 120 s (timed out)",
            "no sandbox provider could make this thread's sandbox: Lab Sandbox: invalid_input: create: no such size; Mock Cloud: https://github.com/acme/site.git could not be seeded: its clone took longer than 180 s (timed out)",
        ] {
            assert!(is_transient_sandbox_start_error(why) && is_slow_clone_start_error(why), "a few tries: {why}");
            assert!(!is_permanent_sandbox_start_error(why), "never for good: {why}");
        }
        // A check of `HEAD` takes no longer for a large repository: the
        // forge is slow, which passes.
        let head = "https://github.com/acme/site.git could not be seeded: its check of HEAD took longer than 10 s (timed out)";
        assert!(is_transient_sandbox_start_error(head) && !is_slow_clone_start_error(head), "waited out: {head}");
        for why in [
            "https://github.com/acme/site.git could not be seeded: seeding ran out of time (timed out)",
            "https://github.com/acme/site.git could not be seeded: its clone was not done in the 29 s its last try had left (timed out)",
            "https://github.com/acme/site.git could not be seeded: it is larger than 1024 MiB",
            "no sandbox provider could make this thread's sandbox: Home Sandbox: capacity_exhausted: create: full; Mock Cloud: https://github.com/acme/site.git could not be seeded: its clone took longer than 180 s (timed out)",
            "create: 401 unauthorized: its clone took longer than 180 s (timed out)",
            "",
        ] {
            assert!(!is_slow_clone_start_error(why), "no slow clone alone: {why}");
        }
    }

    /// #itm_01MAQ61WGTNREDX574SESXPS4A: a repository not cloned as the
    /// machine holding its token was away (reconnecting after the hub
    /// restarted) or slow failed only for now, for all Git's `terminal
    /// prompts disabled` and the note's own `; `: its turn parks and is tried
    /// again. One whose token is refused is for good.
    #[test]
    fn a_seeding_whose_tokens_machine_is_away_failed_for_now() {
        let alone = |note: &str| format!("https://github.com/acme/web.git could not be seeded: its clone failed ({note}): fatal: could not read Username for 'https://github.com': terminal prompts disabled");
        let of_several = |note: &str| format!("no sandbox provider could make this thread's sandbox: Proxmox Threads 1: {}", alone(note));
        // As the hub said it, whole (its names changed).
        let said = "no sandbox provider could make this thread's sandbox: Proxmox Threads 1: https://github.com/Acme-Works/acme-devops.git could not be seeded: its clone failed (gh on Sam’s MacBook Pro is offline; connect Sam’s MacBook Pro or switch this Git account to an app/token sign-in): fatal: could not read Username for 'https://github.com': terminal prompts disabled";
        assert!(is_transient_sandbox_start_error(said) && !is_permanent_sandbox_start_error(said), "{said}");
        for note in [
            "gh on the laptop is offline; connect the laptop or switch this Git account to an app/token sign-in",
            "gh on the laptop (work) is offline; connect the laptop (work) or switch this Git account to an app/token sign-in",
            "gh on the laptop timed out while retrieving a token",
            "there was no time left to ask the laptop for a token for github.com",
            "the laptop is away",
            crate::files::MACHINE_WENT_AWAY,
            crate::files::MACHINE_DID_NOT_ANSWER,
            // A machine about to restart onto an update, or stopping.
            &pill_proto::integrations_exec::restarting_reason("1.0.4"),
            &pill_proto::integrations_exec::stopping_reason("told by a signal"),
            "whether that profile was removed could not be read: database is locked",
            // A machine named for a word of a refusal, or for a status.
            "gh on Billing Mac is offline; connect Billing Mac or switch this Git account to an app/token sign-in",
            "gh on Lab 401 timed out while retrieving a token",
            // A lone `)` in a name.
            "gh on Sam :) is offline; connect Sam :) or switch this Git account to an app/token sign-in",
            "the laptop gave no token for github profile work: gh did not answer within 15 s",
            "the laptop gave no token for github profile work: gh in this profile gave no token for github.com: error connecting to api.github.com",
            // An address last within parentheses: its `)` closes them still.
            "gh on the laptop could not give a token for github.com: service unavailable (https://api.github.com/user)",
            "gh on the laptop could not give a token for github.com: connection refused (https://api.github.com/user)",
            "gh on the laptop cannot sign in to github.com as octo (error): bad gateway: the answer is invalid (https://api.github.com/); sign in again there or switch this Git account to an app/token sign-in",
            // Cut short within an address.
            "gh on the laptop could not give a token for github.com: HTTP 502: Bad Gateway; tried twice (https://api…",
            "gh on the laptop could not give a token for github.com: HTTP 502: Bad Gateway (https://api.github.com/user)",
            "gh on the laptop cannot sign in to github.com as octo (error): Get \"https://api.github.com/\": EOF; sign in again there or switch this Git account to an app/token sign-in",
            "gh on the laptop cannot sign in to github.com as octo (timeout); sign in again there or switch this Git account to an app/token sign-in",
        ] {
            for why in [alone(note), of_several(note)] {
                assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
                assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
            }
        }
        for note in [
            "the laptop is revoked, so gh there cannot give a token for github.com; pair it again or switch this Git account to an app/token sign-in",
            "the laptop is not a paired machine, so gh there cannot give a token for github.com; switch this Git account to an app/token sign-in",
            "gh on the laptop is not signed in to github.com",
            "gh on the laptop is signed in to github.com as mallory, not octo",
            "gh on the laptop is too old to hand over its sign-in (needs gh 2.81+); update gh or switch this Git account to an app/token sign-in",
            "gh on the laptop cannot sign in to github.com as octo (error): HTTP 401: Bad credentials (https://api.github.com/); sign in again there or switch this Git account to an app/token sign-in",
            "gh on the laptop cannot sign in to github.com as octo (error): The token in GH_TOKEN is invalid.; sign in again there or switch this Git account to an app/token sign-in",
            "gh on the laptop could not give a token for github.com: HTTP 403: Resource not accessible by integration; timed out",
            "Git account octo@github.com does not reach this project",
            "no token is kept for Git account octo@github.com; sign it in again in Settings",
            "github profile work is not given to this project where this runs, or is not signed in",
            "the laptop runs a pill.dev from before forge profiles' Git tokens",
            "the laptop gave something that is not a token for github profile work",
            "the laptop answered something else when asked for github profile work's token",
            "the laptop gave no token for github profile work: gh in this profile gave no token for github.com: no oauth token found for github.com",
            "the laptop gave no token for github profile work: gh in this profile gave no token for github.com",
            "the token kept for Git account octo@github.com is not one",
            "the hub cannot ask a Git CLI for a token here; add an app/token Git account in Settings for private repositories",
            // Refused, whatever passing words come with it.
            "gh on the laptop is not signed in to github.com (timed out)",
            // One the hub says that is not known here.
            "the laptop keeps its tokens elsewhere",
            // Cut short within an address, a `; ` before it.
            "gh on the laptop cannot sign in to github.com as octo (error): the token is invalid; see (https://api…",
        ] {
            for why in [alone(note), of_several(note)] {
                assert!(is_permanent_sandbox_start_error(&why), "for good: {why}");
                assert!(!is_transient_sandbox_start_error(&why), "never for now: {why}");
            }
        }
        // No note of why: for good, unless what is said beside it passes.
        let bare = "https://github.com/acme/web.git could not be seeded: its clone failed: fatal: could not read Username for 'https://github.com': terminal prompts disabled";
        assert!(!is_transient_sandbox_start_error(bare) && is_permanent_sandbox_start_error(bare), "{bare}");
        let beside = "https://github.com/acme/web.git could not be seeded: its clone failed: remote: service unavailable\nfatal: could not read Username for 'https://github.com': terminal prompts disabled";
        assert!(is_transient_sandbox_start_error(beside) && !is_permanent_sandbox_start_error(beside), "{beside}");
        assert!(is_permanent_sandbox_start_error("the provider is disabled (terminal prompts disabled)"));
        // Git asked for no sign-in: read by what it said, whatever the note.
        for note in ["gh on the laptop is not signed in to github.com", "gh on the laptop is offline; connect the laptop", "gh on the laptop timed out while retrieving a token", "gh on the laptop could not give a token for github.com: HTTP 401: Bad credentials"] {
            let failed = |said: &str| format!("https://github.com/acme/web.git could not be seeded: its clone failed ({note}): {said}");
            let down = failed("fatal: unable to access 'https://github.com/acme/web.git/': The requested URL returned error: 503");
            assert!(is_transient_sandbox_start_error(&down) && !is_permanent_sandbox_start_error(&down), "{down}");
            let gone = failed("fatal: unable to access 'https://github.com/acme/web.git/': The requested URL returned error: 404");
            assert!(is_permanent_sandbox_start_error(&gone) && !is_transient_sandbox_start_error(&gone), "{gone}");
            for said in ["fatal: could not write: No space left on device", "fatal: unable to access 'https://github.com/acme/web.git/': SSL certificate problem: self-signed certificate", "fatal: unable to update url base from redirection"] {
                let why = failed(said);
                assert!(!is_transient_sandbox_start_error(&why) && !is_permanent_sandbox_start_error(&why), "neither: {why}");
            }
        }
        // Beside another provider's: each read apart, a note's `; ` in one.
        let offline = of_several("gh on the laptop is offline; connect the laptop");
        let both = format!("{offline}; Mock Cloud: auth: create: 401 unauthorized");
        assert!(is_transient_sandbox_start_error(&both) && !is_permanent_sandbox_start_error(&both), "{both}");
        let revoked = of_several("the laptop is revoked, so gh there cannot give a token for github.com; pair it again");
        let both = format!("{revoked}; Mock Cloud: auth: create: 401 unauthorized");
        assert!(is_permanent_sandbox_start_error(&both) && !is_transient_sandbox_start_error(&both), "{both}");
        assert_eq!(split_reasons("a: x (one; two (three; four)); b: y; c: (cut; d: z (e; f)"), ["a: x (one; two (three; four))", "b: y", "c: (cut", "d: z (e; f)"]);
        assert_eq!(split_reasons("a;b; "), ["a;b", ""]);
        // A note cut short is one reason still, up to what Git said, and
        // never takes in the next provider's.
        let (cut, next) = ("a: its clone failed (one (two): three; four (https://api…): fatal: no", "b: its clone failed (five; six): fatal: no");
        assert_eq!(split_reasons(&format!("{cut}; {next}; c: y")), [cut, next, "c: y"]);
        assert_eq!(split_reasons(&format!("a: its clone failed (one; two; {next}")), ["a: its clone failed (one", "two", next]);
        let cut = of_several("gh on the laptop cannot sign in to github.com as octo (error): the token is invalid; see (https://api…");
        for (beside, passes) in [("Mock Cloud: auth: create: 401 unauthorized", false), ("Mock Cloud: network: create: no", true)] {
            let both = format!("{cut}; {beside}");
            assert_eq!((is_transient_sandbox_start_error(&both), is_permanent_sandbox_start_error(&both)), (passes, !passes), "{both}");
        }
    }

    /// #44807: a sandbox server reached whose handshake stalled or broke,
    /// or whose dial took too long, failed only for now, each as the hub
    /// says it; a first frame that was not a hello, or one refused for good
    /// beside such words, never is.
    #[test]
    fn a_sandbox_handshake_that_stalled_failed_for_now() {
        let transient = [
            "the sandbox said no hello in time",
            "the sandbox's link broke before it was welcomed",
            "the sandbox's link took no welcome in 10000 ms",
            "the sandbox's link ended before it was welcomed",
            "TLS to the sandbox at sbx-1.boat.dev did not finish within 10 s",
            "the sandbox at sbx-1.boat.dev did not open its WebSocket within 15 s",
            "the sandbox at sbx-1.boat.dev did not open its WebSocket: IO error: unexpected end of file",
            "the sandbox at sbx-1.boat.dev did not open its WebSocket: HTTP error: 502 Bad Gateway",
            "no sandbox provider could make this thread's sandbox: Mock Cloud: the sandbox said no hello in time",
        ];
        for why in transient {
            assert!(is_transient_sandbox_start_error(why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(why), "never for good: {why}");
        }
        // Its first frame not a hello: a server that speaks something else,
        // the same next time. Never for now.
        for why in ["the sandbox's first frame was not a hello", "its first frame was not a hello"] {
            assert!(!is_transient_sandbox_start_error(why), "never for now: {why}");
        }
        // Refused for good beside a stalled handshake's words: for good.
        for why in ["the sandbox at sbx-1.boat.dev did not open its WebSocket: HTTP error: 401 Unauthorized", "the sandbox said no hello in time: its pill-node is too old for this hub"] {
            assert!(is_permanent_sandbox_start_error(why), "for good: {why}");
            assert!(!is_transient_sandbox_start_error(why), "never for now: {why}");
        }
        // The hub's own words for each, as its producers say them: all four
        // park; only the two before a hello start its server anew.
        let no_welcome = format!("{} 10000 ms", crate::nodes::SANDBOX_TOOK_NO_WELCOME);
        for (why, restarts) in [
            (crate::nodes::SANDBOX_NO_HELLO, true),
            (crate::nodes::SANDBOX_LINK_ENDED_BEFORE_WELCOME, true),
            (crate::nodes::SANDBOX_LINK_BROKE_BEFORE_WELCOME, false),
            (no_welcome.as_str(), false),
        ] {
            assert!(is_transient_sandbox_start_error(why), "for now: {why}");
            assert_eq!(crate::sandbox_links::handshake_stalled(why), restarts, "started anew: {why}");
        }
        // A restart that failed too says both: the stall still parks, and a
        // refusal for good among them still wins.
        let both = format!("{}; the sandbox server could not be started in Mock Cloud's sandbox: exit 1", crate::nodes::SANDBOX_NO_HELLO);
        assert!(is_transient_sandbox_start_error(&both), "{both}");
        let refused = format!("{}; auth: exec: 401 unauthorized", crate::nodes::SANDBOX_NO_HELLO);
        assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
    }

    /// #itm_01MAER5D4ZNHG3211Q43J1M577: a sandbox upgraded in place as a
    /// release rolls out, whose push of pill-node found no turn behind its
    /// provider's others in time (or found its pushes paused a while),
    /// failed only for now: its turn parks and is tried again, interrupted,
    /// never failed (nor its parent told a helper stopped).
    #[test]
    fn a_push_of_pill_node_that_waited_too_long_for_its_turn_passes() {
        let passing = [
            // As the hub said it, word for word.
            "pill-node 0.1.1-redpill.44 could not be sent into the sandbox in place of its 0.1.1-redpill.43: pill-node could not be put into boat.dev's sandbox (release 0.1.1-redpill.44): no turn to push pill-node into this provider's sandboxes came within 60 s (4 at once already)".to_owned(),
            format!("the sandbox server could not be started in boat.dev's sandbox: pill-node 0.1.1-redpill.44 could not be sent into the sandbox in place of its 0.1.1-redpill.43: {} came within 180 s (4 at once already)", crate::sandbox_bin::PUSH_NO_TURN),
            format!("pill-node 0.1.1-redpill.44 could not be sent into the sandbox: {} are paused for 12 s, as those before kept failing on the way: connect timeout", crate::sandbox_bin::PUSH_BREAKER_SAID),
            format!("pill-node 0.1.1-redpill.44 could not be sent into the sandbox: {} wait for the one trying the way again, as those before kept failing on the way: eof", crate::sandbox_bin::PUSH_BREAKER_SAID),
            format!("no sandbox provider could make this thread's sandbox: boat.dev: {} came within 180 s (4 at once already)", crate::sandbox_bin::PUSH_NO_TURN),
        ];
        for why in &passing {
            assert!(is_transient_sandbox_start_error(why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(why), "never for good: {why}");
            assert!(crate::sandbox_links::transfer_wake_passes(why), "a transfer waits it out too: {why}");
        }
        // Refused for good beside it still wins.
        let refused = format!("{} came within 180 s (4 at once already); auth: exec: 401 unauthorized", crate::sandbox_bin::PUSH_NO_TURN);
        assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
    }

    /// #itm_01MAPBHYPB67145P1G3S7QRKXA: a push of pill-node cut off by a
    /// signal (its provider paused as a release rolled out) failed only for
    /// now: its turn parks and is tried again. A crash, or a refusal for
    /// good beside it, never is.
    #[test]
    fn a_push_of_pill_node_cut_by_a_signal_passes() {
        let unsent = |said: &str| format!("pill-node 1.0.1-redpill.4 could not be sent into the sandbox in place of its 1.0.1-redpill.3: pill-node could not be put into Proxmox Threads 1's sandbox (release 1.0.1-redpill.4): part 4 of 36 could not be sent: {said}");
        for said in ["it exited 143", "it exited 129", "it exited 130", "it exited 137", "it exited 141", "it was ended by a signal", "Terminated (it exited 143)", "Killed (it was ended by a signal)"] {
            let why = unsent(said);
            assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
            assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out too: {why}");
            // Refused for good beside it still wins.
            let refused = format!("{why}; auth: exec: 401 unauthorized");
            assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
            assert!(!crate::sandbox_links::transfer_wake_passes(&refused), "{refused}");
        }
        for said in ["it exited 1", "it exited 127", "it exited 134", "it exited 139"] {
            let why = unsent(said);
            assert!(!is_transient_sandbox_start_error(&why), "never for now: {why}");
        }
    }

    /// #itm_01MAWPV6W2RY5YNEKKRMWQNX76: a push of pill-node whose `exec` its
    /// plugin stopped past its time (124: a slow host as a release rolled
    /// out) failed only for now: its turn parks and is tried again. A
    /// refusal for good beside it still wins.
    #[test]
    fn a_push_of_pill_node_stopped_past_its_time_passes() {
        for said in ["pill-sandbox-home: the command ran past 57 s and was stopped (it exited 124)", "pill-sandbox-home: the command ran past 57 s and was stopped", "it exited 124"] {
            let part = format!("part 2 of 26 could not be sent: {said}");
            let unsent = format!("the sandbox server could not be started in Proxmox Threads 1's sandbox: pill-node 1.0.2-redpill.5 could not be sent into the sandbox in place of its 1.0.2-redpill.4: pill-node could not be put into Proxmox Threads 1's sandbox (release 1.0.2-redpill.5): {part}");
            for why in [part, unsent] {
                assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
                assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
                assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out too: {why}");
                let refused = format!("{why}; auth: exec: 401 unauthorized");
                assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
                assert!(!crate::sandbox_links::transfer_wake_passes(&refused), "{refused}");
            }
        }
    }

    /// #itm_01MAWQ383KKVVJ1Y6WJT9297ZB: a provider's own server not reached
    /// over TCP in time (the network between down), its plugin's code not
    /// said, failed only for now: its turn parks and is tried again. A
    /// refusal for good beside it still wins.
    #[test]
    fn a_sandbox_server_that_took_no_connection_passes() {
        for why in [
            "endpoint: home-sandboxd at 100.125.142.63:7420 did not accept a connection within 5000 ms",
            "status: home-sandboxd at 100.73.175.101:7420 did not accept a connection within 3000 ms",
        ] {
            assert!(is_transient_sandbox_start_error(why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(why), "never for good: {why}");
            assert!(crate::sandbox_links::transfer_wake_passes(why), "a transfer waits it out too: {why}");
            for refusal in ["auth: exec: 401 unauthorized", "create: invalid_input: no such size"] {
                let refused = format!("{why}; {refusal}");
                assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
                assert!(!crate::sandbox_links::transfer_wake_passes(&refused), "{refused}");
            }
        }
    }

    /// A plugin's `resume` that found the sandbox still stopping, as the hub
    /// says it on ([`crate::sandboxes::resume_outcome`]), failed only for
    /// now, whether or not the plugin's own words name the code.
    #[test]
    fn a_resume_of_a_sandbox_still_stopping_failed_for_now() {
        let said = |code: &str, why: &str| crate::sandboxes::resume_outcome(Err((Some(code.into()), why.into()))).expect_err("a failure");
        for why in [
            "resume: E2B was still pausing sbx_1 when the call's time was up",
            "resume: blaxel.ai's sandbox sbx-1 was still being archived when `resume` ran out of time",
            "resume: Morph Cloud was still pausing morphvm_1 when the call's time was up",
            "resume: boat.dev answered 409 (sandbox_stopping): stop in flight",
        ] {
            let why = said("sandbox_stopping", why);
            assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
        }
        // Its code is what says so: the same words under another say nothing.
        let other = said("resume_failed", "resume: Morph Cloud was still pausing morphvm_1 when the call's time was up");
        assert!(!is_transient_sandbox_start_error(&other), "{other}");
    }

    /// boat.dev's `409 (sandbox_busy)` (another resume, or an update, holds
    /// the machine) passes, for a turn as for a transfer. Its code is what
    /// says so: no other `409` is tried again for it, and one beside words
    /// of a refusal for good is for good.
    #[test]
    fn a_resume_boat_dev_refused_as_busy_failed_for_now_and_no_other_409_did() {
        let said = |code: &str, why: &str| crate::sandboxes::resume_outcome(Err((Some(code.into()), why.into()))).expect_err("a failure");
        for why in ["boat.dev answered 409 (sandbox_busy): a resume holds the machine", "boat.dev answered 409 (sandbox_busy): an update holds the machine", "boat.dev answered 409 (SANDBOX_BUSY)"] {
            let why = said("sandbox_busy", &format!("resume: {why}"));
            assert!(is_transient_sandbox_start_error(&why), "for now: {why}");
            assert!(!is_permanent_sandbox_start_error(&why), "never for good: {why}");
            assert!(crate::sandbox_links::transfer_wake_passes(&why), "a transfer waits it out too: {why}");
            for refusal in ["auth: exec: 401 unauthorized", "create: invalid_input: no such size", "the thread was archived while its sandbox was made"] {
                let refused = format!("{why}; {refusal}");
                assert!(is_permanent_sandbox_start_error(&refused) && !is_transient_sandbox_start_error(&refused), "{refused}");
            }
        }
        for (code, why) in [
            ("snapshot_data_expired", "resume: boat.dev answered 409 (snapshot_data_expired): its snapshot was deleted"),
            ("sandbox_not_stopped", "resume: boat.dev answered 409 (sandbox_not_stopped): it is not stopped"),
            ("conflict", "resume: boat.dev answered 409 (conflict): the sandbox cannot be resumed"),
            ("http_409", "resume: boat.dev answered 409 (http_409)"),
            ("resume_failed", "resume: boat.dev's sandbox sbx_1 did not start again (it is error): its machine was lost"),
        ] {
            let why = said(code, why);
            assert!(!is_transient_sandbox_start_error(&why), "not for now: {why}");
        }
        for why in ["resume: boat.dev answered 409 (forbidden): not this key's sandbox", "resume: boat.dev answered 409 (sandbox_paused): resume it first"] {
            assert!(is_permanent_sandbox_start_error(why) && !is_transient_sandbox_start_error(why), "for good: {why}");
        }
    }

    /// R2: a parked thread in a sandbox wakes it less often each try.
    #[test]
    fn a_parked_sandbox_is_woken_less_often_each_try() {
        let (base, most) = (Duration::from_millis(100), Duration::from_millis(1_000));
        let waits: Vec<u128> = (0..6).map(|n| parked_wake_wait(n, base, most).as_millis()).collect();
        assert_eq!(waits, [100, 200, 400, 800, 1_000, 1_000]);
        assert_eq!(parked_wake_wait(u8::MAX, base, most), most);
        // As a hub is set by default: from 15 s to 15 min.
        let config = crate::config::Config::at("/nowhere");
        let (base, most) = (Duration::from_millis(config.sandbox_wake_retry_ms), Duration::from_millis(config.retry_most_ms));
        let waits: Vec<u64> = (0..8).map(|n| parked_wake_wait(n, base, most).as_secs()).collect();
        assert_eq!(waits, [15, 30, 60, 120, 240, 480, 900, 900]);
    }

    /// R2, M1, M2: what a hub kept on disk before these fields reads as it
    /// was, and they are written only when set, so an older hub reads a
    /// held carry-on the same.
    #[test]
    fn a_pickup_kept_before_the_parked_and_kept_holds_reads_as_it_was() {
        let old: PendingRecovery = serde_json::from_str(r#"{"turn":"t","seq":3,"at":5,"why":"w","held":true,"text":"Continue"}"#).unwrap();
        assert!(old.held && !old.parked && !old.kept && old.queued.is_none() && old.by.is_none() && old.wakes == 0 && old.slow_clones == 0, "{old:?}");
        assert_eq!(old.claims, None, "kept before claims were: none known, {old:?}");
        let parked = PendingRecovery { parked: true, queued: Some("folded-1".into()), by: Some(Actor::Member { member: pill_proto::IdGen::new().id(1) }), wakes: 2, slow_clones: 1, claims: Some(vec![(pill_proto::IdGen::new().id(1), 3)]), ..Default::default() };
        let back: PendingRecovery = serde_json::from_str(&serde_json::to_string(&parked).unwrap()).unwrap();
        assert_eq!(back, parked);
        // Held none is kept as that, never read back as none known.
        let none_held = PendingRecovery { held: true, claims: Some(Vec::new()), ..Default::default() };
        let written = serde_json::to_value(&none_held).unwrap();
        assert_eq!(written["claims"], serde_json::json!([]), "{written}");
        assert_eq!(serde_json::from_value::<PendingRecovery>(written).unwrap(), none_held);
        let held = serde_json::to_value(PendingRecovery { held: true, ..Default::default() }).unwrap();
        for unset in ["parked", "kept", "queued", "by", "wakes", "slow_clones", "folded", "unstarted", "claims"] {
            assert!(held.get(unset).is_none(), "{unset} is written only when set: {held}");
        }
    }

    /// Only a turn cut mid-flight whose carry-on is not queued yet holds
    /// its thread's queue back, and only until the thread moves on: a stale
    /// pickup never makes a later turn's refusal one that lasts.
    #[test]
    fn a_cut_turn_holds_the_queue_until_its_thread_moves_on() {
        let cut = PendingRecovery { turn: "cut".into(), seq: 2, ..Default::default() };
        for (kept, why) in [
            (PendingRecovery { held: true, ..cut.clone() }, "held for its node"),
            (PendingRecovery { parked: true, ..cut.clone() }, "parked in its queue"),
            (PendingRecovery { kept: true, ..cut.clone() }, "words a stop kept"),
            (PendingRecovery { folded: true, ..cut.clone() }, "folded in for room"),
        ] {
            assert!(!is_cut_recovery(&kept), "{why}");
        }
        assert!(is_cut_recovery(&cut));

        let id: ThreadId = pill_proto::IdGen::new().id(1);
        let row = |state: &str, turn: Option<&str>, last: &str| -> Thread {
            let mut row = serde_json::json!({
                "id": id, "title": "Cut", "state": state, "origin": { "kind": "hub", "why": "a test" }, "rev": 1, "created_rev": 0,
                "last_turn": { "turn": last, "how": "interrupted", "at": 1 },
            });
            if let Some(turn) = turn {
                row["turn"] = turn.into();
            }
            serde_json::from_value(row).unwrap()
        };
        let mut ids = pill_proto::IdGen::new();
        let (first, second): (pill_proto::TurnId, pill_proto::TurnId) = (ids.id(1), ids.id(2));
        let cut = PendingRecovery { turn: first.to_string(), ..cut };
        for state in ["warm", "asleep", "parked"] {
            assert!(waits_for_cut_recovery(Some(&cut), &row(state, None, first.as_str())), "{state}");
        }
        assert!(!waits_for_cut_recovery(None, &row("warm", None, first.as_str())), "nothing kept");
        assert!(!waits_for_cut_recovery(Some(&cut), &row("warm", None, second.as_str())), "another turn ran since");
        assert!(!waits_for_cut_recovery(Some(&cut), &row("running", Some(second.as_str()), first.as_str())), "another turn runs");
        assert!(!waits_for_cut_recovery(Some(&cut), &row("archived", None, first.as_str())), "archived");
    }

    #[test]
    fn crash_waits_double_and_stay_under_the_most() {
        let (base, most) = (Duration::from_millis(100), Duration::from_millis(1_000));
        let waits: Vec<u128> = (1..=6).map(|n| crash_wait(n, base, most).as_millis()).collect();
        assert_eq!(waits, [100, 200, 400, 800, 1_000, 1_000]);
        assert_eq!(crash_wait(0, base, most), base);
        assert_eq!(crash_wait(255, base, most), most);
    }

    #[test]
    fn threads_are_taken_up_in_ranked_outcomes_order() {
        let mut ids = pill_proto::IdGen::new();
        let (a, b, c, d, e): (ThreadId, ThreadId, ThreadId, ThreadId, ThreadId) = (ids.id(1), ids.id(1), ids.id(1), ids.id(1), ids.id(1));
        let first = Rank::first();
        let after = Rank::after(&first);
        let ranked = vec![
            RecoveryRank { thread: a.clone(), rank: None, member_waiting: true },
            RecoveryRank { thread: b.clone(), rank: Some(after.clone()), member_waiting: false },
            RecoveryRank { thread: c.clone(), rank: Some(first.clone()), member_waiting: false },
            RecoveryRank { thread: d.clone(), rank: Some(first.clone()), member_waiting: true },
            RecoveryRank { thread: e.clone(), rank: None, member_waiting: false },
        ];
        assert_eq!(recovery_order(ranked), [d, c, b, a, e]);
    }
}
