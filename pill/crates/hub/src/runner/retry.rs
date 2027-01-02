//! Failures and their retries: classes, backoff, retry-after, context rejections, sign-in.

use super::*;

/// The longest a turn held while Pill's gateway is not connected to the
/// hub waits before it is looked at again ([`Runner::hold_gateway_link`]),
/// whatever the hub's most is: the gateway is most often back in seconds,
/// and a hub that ticks wakes it sooner still.
pub(super) const GATEWAY_LINK_WAIT_MOST: Duration = Duration::from_secs(10);

/// The longest a turn held for its API provider to answer waits before the
/// provider is asked again ([`Runner::hold_provider_answer`]), whatever the
/// hub's most is. The least is as long as no answer is kept
/// ([`crate::codex_security::PROBE_UNVERIFIED_KEPT`]): sooner would only
/// read it again.
pub(super) const PROVIDER_ANSWER_WAIT_MOST: Duration = Duration::from_secs(60);

/// What a turn that could not start waits for ([`Runner::hold_start`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldFor {
    /// The record to say how it starts: watched by its harness's limit
    /// watch too.
    Record,
    /// Pill's gateway to connect to the hub.
    GatewayLink,
    /// Its API provider to answer whether it is a pill-router, asked before
    /// a turn of Codex Security starts there.
    ProviderAnswer,
    /// What its node said it wrote and the hub does not hold yet, which may
    /// say its last handoff got somewhere ([`Runner::hold_for_pieces`]).
    Pieces,
}

/// How many times a turn waits for what its node has still to send
/// ([`Runner::hold_for_pieces`]), each wait twice the one before from
/// [`PIECES_WAIT_LEAST`]: about 3 s in all. A piece that never comes holds
/// its turn no longer.
pub(super) const PIECES_WAITS_MOST: u32 = 5;
const PIECES_WAIT_LEAST: Duration = Duration::from_millis(100);
const PIECES_WAIT_MOST: Duration = Duration::from_secs(2);

/// How long a turn held for a record that did not answer waits before its
/// `attempt`th read again: the least, doubled each try, never past the most.
pub(super) fn signin_wait(attempt: u32, least: Duration, most: Duration) -> Duration {
    let least = least.min(most);
    least.saturating_mul(1u32 << attempt.saturating_sub(1).min(16)).min(most)
}

/// `message`'s turn held until `until` while its API provider is asked
/// whether it is a pill-router: no try of its own, so what was held of it
/// `before` (its tries, since when, whether its wait was told of) goes on.
pub(super) fn held_while_asked(before: Option<LeaseHold>, message: &str, now: Millis, until: Millis) -> LeaseHold {
    let (attempts, since, noticed, behind) = before.map_or((0, now, false, 0), |held| (held.attempts, held.since, held.noticed, held.behind));
    LeaseHold { message: message.to_owned(), attempts, since, until, hold: HoldFor::ProviderAnswer, noticed, behind }
}

/// Whether the hub's one notice of a held turn's wait is due: it waits for
/// its provider to answer, has for `after` (in milliseconds) by `now`, and
/// none was posted of it yet.
pub(super) fn provider_wait_untold(held: &LeaseHold, now: Millis, after: u64) -> bool {
    held.hold == HoldFor::ProviderAnswer && !held.noticed && u64::try_from(now.saturating_sub(held.since)).unwrap_or(0) >= after
}

/// The hub's own notice of a turn that has waited `held_for` milliseconds
/// for its API provider to answer: the thread by its title, and `why` it
/// waits, which names no address and no key.
pub(super) fn provider_wait_notice(row: Option<&Thread>, held_for: Millis, why: &str) -> String {
    let prefix = format!("{}: ", crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED);
    let why = why.strip_prefix(&prefix).unwrap_or(why);
    format!(
        "{} has waited {} to start because its provider does not answer. {why} Pill keeps asking until the provider answers or the thread is stopped.",
        thread_label(row),
        crate::session_rotation::span(held_for)
    )
}

/// Whether the record's refusal to admit a thread's turn (`HubTurnWanted`)
/// is worth asking again ([`Runner::hold_want`]): only the store failing to
/// read or write what admitting it reads (SQL, JSON), never a writer that
/// has stopped, nor anything the record decided (a conflict, a row not
/// found, a held project, a refusal, an id used before).
pub(super) fn is_want_retryable(err: &Rejected) -> bool {
    matches!(err, Rejected::Failed { error } if *error != crate::record::RecordError::Stopped.to_string())
}

/// What becomes of an admission the store could not read for
/// ([`want_step`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WantStep {
    /// It waits this long, held so, and is asked for again.
    Wait(WantHold, Duration),
    /// Past the tries or the time any held turn is given: asked for no
    /// more. `message`, the head it was held for, where known; `tries`, how
    /// often it was asked; `since`, when it was first held; `held_for`, for
    /// how long, in milliseconds.
    GiveUp { message: Option<String>, tries: u32, since: Millis, held_for: u64 },
}

/// Whether [`Runner::want`] leaves a held admission to its timer rather
/// than reading or asking now: held for its row (`head` None, before the row
/// is read) or for this very head, its wait not up. Its timer, a member's
/// message or its node coming back end the wait.
pub(super) fn want_waits(held: Option<&WantHold>, head: Option<&str>, now: Millis) -> bool {
    held.is_some_and(|held| held.until > now && held.message.as_deref() == head)
}

/// Whether a [`Msg::WantRetry`] timer (`message`, `generation`) is the one
/// `held` waits on: a timer of a wait since superseded, or of one dropped,
/// finds nothing to do.
pub(super) fn want_retry_due(held: Option<&WantHold>, message: Option<&str>, generation: u64) -> bool {
    held.is_some_and(|held| held.message.as_deref() == message && held.generation == generation)
}

/// The next step of an admission held for the store ([`Runner::hold_want`]):
/// `before`, what held it; `message`, the head of its queue now (None where
/// its row could not be read). A hold for its row (no message) and one for
/// its message are one budget, whichever comes first: tries, and the time
/// since the first, carry over, so reads failing by turns never start it
/// again. Only a hold for another message starts afresh. `generation`, the
/// new wait's ([`Runner::want_gen`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn want_step(before: Option<&WantHold>, message: Option<&str>, now: Millis, tries_most: u32, for_most_ms: u64, least: Duration, most: Duration, generation: u64) -> WantStep {
    let before = before.filter(|held| held.message.is_none() || message.is_none() || held.message.as_deref() == message);
    let attempts = before.map_or(0, |held| held.attempts) + 1;
    let since = before.map_or(now, |held| held.since);
    let held_for = u64::try_from(now.saturating_sub(since)).unwrap_or(0);
    let message = message.map(str::to_owned).or_else(|| before.and_then(|held| held.message.clone()));
    if attempts > tries_most || held_for >= for_most_ms {
        return WantStep::GiveUp { message, tries: attempts - 1, since, held_for };
    }
    let wait = signin_wait(attempts, least, most);
    WantStep::Wait(WantHold { message, attempts, since, until: now + wait.as_millis() as Millis, generation }, wait)
}

/// The hold of an admission the record turned away only because it is
/// frozen for a move's copy ([`Runner::hold_thaw`]): held for `message`
/// until the thaw asks again (no wait of its own runs out, so `until` is
/// never reached), its tries and the time since the first carried from a
/// hold for the store (`before`, for this head or for its row), never one
/// more counted: a freeze is not the store failing.
pub(super) fn thaw_hold(before: Option<&WantHold>, message: &str, now: Millis, generation: u64) -> WantHold {
    let before = before.filter(|held| held.message.is_none() || held.message.as_deref() == Some(message));
    WantHold { message: Some(message.to_owned()), attempts: before.map_or(0, |held| held.attempts), since: before.map_or(now, |held| held.since), until: Millis::MAX, generation }
}

/// Which turn of a thread is a sign-in's run once more
/// ([`Runner::signed_in_again`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SignInAgain {
    /// This one: the turn the record ran or queued once the cut was
    /// applied.
    Is(pill_proto::TurnId),
    /// The record's next turn after this one, the turn cut for it: the
    /// record had none for it yet (it waits for a resource).
    After(pill_proto::TurnId),
}

/// How the hub's cut of a turn refused a sign-in begins its reason: read
/// back from the record's last end by a hub restarted before the run once
/// more ended ([`signed_in_again_runs`]).
pub(super) const SIGNIN_CUT: &str = "its harness was refused a sign-in (";

/// The reason a turn refused a sign-in is cut with to run once more on a
/// fresh process, its `run`th time of `most` ([`signin_runs_of`] reads the
/// count back). The first says no count, as it always did.
pub(super) fn signin_cut_reason(refused: &str, run: u32, most: u32) -> String {
    match run {
        0 | 1 => format!("{SIGNIN_CUT}{refused}); it runs again on a fresh process"),
        run => format!("{SIGNIN_CUT}{refused}); it runs again on a fresh process ({run} of {most})"),
    }
}

/// How many times the turn cut with `reason` for a refused sign-in has run
/// once more ([`signin_cut_reason`]): read back by a hub restarted before
/// the run once more ended, with nothing in memory (B110). One for a cut
/// that names no count; `None` for any other reason.
pub(super) fn signin_runs_of(reason: &str) -> Option<u32> {
    if !reason.starts_with(SIGNIN_CUT) {
        return None;
    }
    let counted = reason.rsplit_once(" (").and_then(|(_, tail)| tail.strip_suffix(')')).and_then(|tail| tail.split_once(" of ")).and_then(|(run, _)| run.parse::<u32>().ok());
    Some(counted.unwrap_or(1).max(1))
}

/// Whether a turn refused a sign-in is run once more on a fresh process
/// (B110). `tried`: the turn that ended is a run once more already
/// ([`signed_in_again_runs`]); `wrote`: that run wrote anything of its own
/// harness's before it was refused; `runs`: how many times it has run once
/// more; `most`: the hub's most ([`crate::config::Config::max_signin_runs`]).
///
/// A first refusal runs once more. A run once more refused again before
/// its harness wrote anything fails: the sign-in itself is wrong. One that
/// made progress first was let in and lapsed again (a leased token that
/// outlived its life in a long turn), so it runs once more again, as a
/// held turn's streak starts again once a run writes anything
/// ([`Retrying::streak`]), but never past `most` in all.
pub(super) fn signin_runs_once_more(tried: bool, wrote: bool, runs: u32, most: u32) -> bool {
    !tried || (wrote && runs < most)
}

/// How many times a sign-in's run once more has run once more, when the
/// turn that ended is one (`tried`): as kept in memory (`kept`,
/// [`Runner::signin_runs`]), else as the record's last end says (a hub
/// restarted meanwhile, [`signin_runs_of`]), else once. None (0) when it
/// is no run once more.
pub(super) fn signin_runs_known(tried: bool, kept: Option<u32>, last: Option<&pill_proto::TurnOver>) -> u32 {
    if !tried {
        return 0;
    }
    kept.or_else(|| last.and_then(|last| last.reason.as_deref()).and_then(signin_runs_of)).unwrap_or(1).max(1)
}

/// Whether the turn the record runs now (`turn`, its last end `last`) is a
/// sign-in's run once more, after `again` ([`Runner::signed_in_again`]):
/// the very turn, or the record's next after the turn cut for it. With
/// nothing in memory (a hub restarted meanwhile), the record's last end
/// says: a turn cut for a refused sign-in.
pub(super) fn signed_in_again_runs(again: Option<&SignInAgain>, turn: Option<&pill_proto::TurnId>, last: Option<&pill_proto::TurnOver>) -> bool {
    let Some(turn) = turn else { return false };
    match again {
        Some(SignInAgain::Is(again)) => turn == again,
        Some(SignInAgain::After(cut)) => turn != cut && last.is_some_and(|last| last.turn == *cut),
        None => last.is_some_and(|last| last.turn != *turn && last.how == HowEnded::Interrupted && last.reason.as_deref().is_some_and(|why| why.starts_with(SIGNIN_CUT))),
    }
}

/// Which turn is a sign-in's run once more, run again by cutting `cut`,
/// now the record runs `next` ([`Runner::signed_in_again_after`]): the
/// turn the record runs, whichever it is (`cut` itself too, when a late
/// end of a turn run again already changed nothing); or, with none yet (it
/// waits for a resource), the record's next after `cut`. None for a row
/// from before turns had ids: the record's last end says.
pub(super) fn sign_in_again_of(next: Option<pill_proto::TurnId>, cut: Option<pill_proto::TurnId>) -> Option<SignInAgain> {
    match (next, cut) {
        (Some(next), _) => Some(SignInAgain::Is(next)),
        (None, Some(cut)) => Some(SignInAgain::After(cut)),
        (None, None) => None,
    }
}

/// What a passing fault's run again (B69) leaves of a sign-in's guard
/// `again`, taken off for the end it ran again from
/// ([`Runner::signed_in_again`]).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum AgainResumed {
    /// The turn run again was the run once more (`tried`): noted on the
    /// turn the record runs as now ([`Runner::signed_in_again_after`]).
    Note,
    /// The record runs no turn: nothing was cut now (only an end run
    /// again already, by a reconcile first, runs again with none), so the
    /// guard goes back as it was, for the turn the record starts next.
    Keep(SignInAgain),
    /// Another turn's: it is gone.
    Gone,
}

/// [`AgainResumed`] for the end of a turn run again after a passing fault,
/// with `again` the guard taken off, `tried` whether the turn that ended
/// was the run once more, and `current` the turn the record runs now
/// (B47 follow-up 2, #3886 P2-1).
pub(super) fn sign_in_again_resumed(again: Option<SignInAgain>, tried: bool, current: Option<&pill_proto::TurnId>) -> AgainResumed {
    match again {
        _ if tried => AgainResumed::Note,
        Some(again) if current.is_none() => AgainResumed::Keep(again),
        _ => AgainResumed::Gone,
    }
}

/// A turn held after a limit: the piece that marked the end it is held
/// from, how many times it has been tried again, since when, and whether it
/// waits out the limit now (`held`) or has been run again and is on its
/// node. Only a held turn is stopped here and left alone by a reconcile; one
/// run again is stopped on its node like any other.
///
/// `rotated`: the grant broker moves it to another account, so it never
/// waits on its model's state. `error`: what it last stopped at, said when
/// it fails. `gated`: the model it waits on past its own wait, limited in
/// the record ([`retry_gate`]), looked at again when that model's state
/// changes.
#[derive(Clone, Debug)]
pub(crate) struct Retrying {
    pub seq: u64,
    pub attempts: u32,
    pub since: Millis,
    /// Since when its runs have stopped one after another with nothing
    /// written of their own: a run that wrote anything starts it again.
    /// What a failure that names no wait may be held is counted from here.
    pub streak: Millis,
    pub held: bool,
    pub rotated: bool,
    pub error: String,
    pub gated: Option<String>,
    /// When it last stopped at `error`: what a reset `error` names counts
    /// from.
    pub stopped_at: Millis,
    /// The open item claims its thread held when it was first held, each
    /// with its epoch: once none is its own any longer (and it holds no
    /// other) with no person waiting, it is not run again
    /// ([`Runner::resume_fenced`]).
    pub claims: Vec<(pill_proto::ItemId, u64)>,
}

/// A message a thread's turn was handed from its queue, while that turn
/// runs ([`Runner::in_flight`]).
#[derive(Clone, Debug)]
pub(crate) struct InFlight {
    /// The record's turn it went to, from the row as it is dispatched; set
    /// as the turn starts when the row had none yet.
    pub turn: Option<pill_proto::TurnId>,
    pub message: QueuedMessage,
    /// Put back in the queue already, under this id, for a turn run again
    /// after a refused sign-in: never put back twice.
    pub requeued: Option<String>,
    /// Its turn is held at a limit, its harness having never read it: the
    /// turn is run again with it ([`Runner::on_retry`]), and it is kept
    /// through that run.
    pub held: bool,
    /// How many times it was put back already after a failed turn.
    pub requeues: u8,
    /// The last piece of the thread's transcript as it was last handed (the
    /// end it is held after, until it is handed again): its own `message`
    /// entry, where its node wrote one, comes after it, and an earlier
    /// turn's, or an earlier run's of it, never does ([`message_shown`]).
    pub since_seq: u64,
}

/// How many times a message whose turn fails before the harness could
/// answer it is put back at the head of its queue: once more, then it is
/// let go with a notice, so one that always fails never holds up the
/// messages behind it.
pub(super) const MAX_FAILED_REQUEUES: u8 = 1;

/// How the id of the command that puts back a message whose turn failed
/// before its harness wrote anything starts: the queued event it causes is
/// the hub's own, never a new message that may run now.
pub(super) const REQUEUE_FAILED: &str = "requeue-failed:";

/// How the id of the command that puts back a parked thread's held or
/// handed message starts ([`Runner::park_thread`],
/// [`Runner::settle_stopped_start`]): the hub's own, so it lifts no hold a
/// stop kept ([`is_hub_requeue_cause`]); it still asks for the thread,
/// taken up again, to run it.
pub(super) const REQUEUE_PARKED: &str = "requeue-parked:";

/// Whether a queued event's `cause` is the hub putting back a message of
/// its own accord ([`REQUEUE_FAILED`], [`REQUEUE_PARKED`]): never someone
/// acting on its thread.
pub(super) fn is_hub_requeue_cause(cause: &Cause) -> bool {
    matches!(cause, Cause::Command { id } if id.starts_with(REQUEUE_FAILED) || id.starts_with(REQUEUE_PARKED))
}

/// How a failed turn's error reads, status first ([`failure_class`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FailureClass {
    /// What waiting never changes, whatever status it also names: a
    /// rejected context, the gateway's word that every account needs signing
    /// in or is switched off, money, or a context or payload too large.
    /// Also a fault never held but run again at once on a fresh process
    /// ([`transient_resume`]): an MCP server's passing failure to start
    /// ([`transient_mcp_init`]) or Pill's own relay away
    /// ([`local_gateway_relay_fault`]).
    Terminal,
    /// A passing limit or overload: a 429, 503 or 529, or words for one.
    Transient,
    /// A request or a sign-in refused as it is (403, 404, 422, an invalid
    /// request, key, token or model, an authentication error).
    Permanent,
    /// Nothing either way.
    Unknown,
}

/// Words for money run out: waiting changes nothing.
pub(super) const BILLING: &[&str] = &["insufficient_quota", "insufficient quota", "billing", "credit balance", "credits", "out of credit", "payment required", "payment_required"];

/// Words for a context or payload too large: trying again changes nothing.
/// Never the bare word `context` (`context canceled`, `context deadline
/// exceeded` are a stream's, and pass).
pub(super) const CONTEXT_OVERFLOW: &[&str] = &[
    "too long",
    "prompt is too long",
    "prompt_too_long",
    "context length",
    "context_length",
    "context window",
    "context_window",
    "maximum context",
    "input context",
    "context size",
    "context_size",
    "request entity too large",
];

/// Claude Code's words before why an automatic compaction failed, after the
/// overflow it compacted for (`Prompt is too long · automatic compaction
/// failed: <cause>`). Lowercase.
const CLAUDE_COMPACTION_FAILED: &str = "automatic compaction failed:";

/// Pi's words before why its compaction failed, after the overflow it
/// compacted for (`<overflow> (compacting the conversation to recover
/// failed: <cause>)`, zeron-harness's `overflow_compacted`), pinned by
/// `pis_words_for_a_failed_compaction_are_its_harnesses`. Lowercase.
pub(super) const PI_COMPACTION_FAILED: &str = "(compacting the conversation to recover failed:";

/// What a turn that failed on a context overflow whose compaction then
/// failed too stopped on ([`compaction_failure`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CompactionFailure<'a> {
    /// The compaction failed for a reason of its own that passes (a cut
    /// stream, a limit, an overload, Pill's relay away, a refused sign-in):
    /// that cause, as the harness wrote it. The turn is read by it alone,
    /// never by the overflow before it, which the next compaction clears.
    Passing(&'a str),
    /// It was refused as it is ([`FailureClass::Permanent`]): the context
    /// stays too long.
    Permanent,
    /// Nothing says another try gets past it (still too long, money, a
    /// policy refusal, no cause or one that says nothing): the context stays
    /// too long.
    Terminal,
}

/// Whether an error (lowercase) names a context too long outright, whatever
/// limit it also names: [`CONTEXT_OVERFLOW`]'s words but the bare `too long`
/// (a command can take that), Gemini's own, and the `context limit` Pi
/// compacts for. Never the same words of a rate (`… tokens allowed per
/// minute`), nor `too many tokens`, which a limit per minute says too.
fn names_overflow(lower: &str) -> bool {
    CONTEXT_OVERFLOW
        .iter()
        .filter(|said| **said != "too long")
        .chain(&[
            "input is too long",
            "exceeds the maximum number of tokens allowed",
            "context limit",
        ])
        .any(|said| {
            lower
                .match_indices(said)
                .any(|(at, _)| !lower[at + said.len()..].trim_start().starts_with("per "))
        })
}

/// Whether an overflow's headline (`before`, lowercase) names a refusal no
/// compaction changes beside it: money, files or a context refused, a
/// request or sign-in refused as it is, or a 401, 402, 403, 404 or 422 that
/// is no count of tokens (`403 tokens > 200 maximum`). Never the words
/// providers refuse an overflow itself in (a 400 or 413, `invalid_request_error`,
/// OpenCode's `provider.invalid-request`, `INVALID_ARGUMENT`).
fn refused_beside_overflow(before: &str) -> bool {
    const OVERFLOWS_TOO: &[&str] = &[
        "invalid request",
        "invalid argument",
        "invalid_request_error",
        "provider.invalid-request",
        "invalid_argument",
    ];
    let refused = REFUSED_FIRST_LINE
        .iter()
        .chain(REFUSED_STRUCTURED)
        .filter(|said| !OVERFLOWS_TOO.contains(said));
    if BILLING
        .iter()
        .chain(MEDIA_REFUSED)
        .chain(ROUTER_REQUEST_REFUSED)
        .chain(refused)
        .any(|said| before.contains(said))
        || is_context_poison_or_refusal(before)
    {
        return true;
    }
    ["401", "402", "403", "404", "422"].iter().any(|code| {
        // Counts of tokens blanked, so only a status is left to read.
        let mut rest = String::with_capacity(before.len());
        let mut from = 0;
        for (at, _) in before.match_indices(code) {
            let end = at + code.len();
            let lead = before[..at].trim_end_matches(|c: char| c.is_ascii_digit() || c == ',');
            if before[end..].trim_start().starts_with("tokens")
                || lead.ends_with("> ")
                || lead.ends_with("count (")
                || lead.ends_with("count ")
            {
                rest.push_str(&before[from..at]);
                rest.push('_');
                from = end;
            }
        }
        rest.push_str(&before[from..]);
        status_code(&rest, code)
    })
}

/// Why the compaction of a turn's overflowing context failed, where `error`
/// says one did: a harness's own headline (the first line) that names an
/// overflow, then [`CLAUDE_COMPACTION_FAILED`] or [`PI_COMPACTION_FAILED`].
/// Every reading of a turn's error goes by it first ([`failure_class`],
/// [`transient_resume_kind`], [`signin_refused`], [`context_overflow`], …),
/// so they agree on what the turn stopped on.
///
/// None for the same words below the first line (an agent's or a tool's),
/// or after a headline that names no overflow, or names a refusal no
/// compaction changes beside it ([`refused_beside_overflow`]): the error is
/// read whole, as any other.
///
/// Only a cause that passes on its own headline is
/// [`CompactionFailure::Passing`]: a tool's `503` below `unknown error` is
/// none. A cause that is an overflow (whatever limit it also names,
/// [`names_overflow`]), or another failed compaction (read once, never
/// deeper), never is, so nothing runs a context that stays too long round in
/// a loop. Nor is the session's own history refused
/// ([`ResumeKind::PoisonedHistory`]) after an overflow in a permanent word
/// ([`permanent`]): the node's engine reads the whole error, so it never
/// retires that session. After Pi's `context limits`, which is none, it does,
/// and the turn runs again into the fresh one.
fn compaction_failure(error: &str) -> Option<CompactionFailure<'_>> {
    // ASCII lowercase keeps every byte where it was: the cause is cut from
    // the error as written.
    let first = error.lines().next()?.to_ascii_lowercase();
    let marker = |line: &str| {
        [CLAUDE_COMPACTION_FAILED, PI_COMPACTION_FAILED]
            .into_iter()
            .filter_map(|said| Some((line.find(said)?, said)))
            .min()
    };
    let (at, said) = marker(&first)?;
    let before = &first[..at];
    if !(names_overflow(before) || context_overflow(before)) || refused_beside_overflow(before) {
        return None;
    }
    let mut cause = error[at + said.len()..].trim_end();
    // The bracket Pi closes after the cause, never one of the cause's own.
    if said == PI_COMPACTION_FAILED && cause.matches(')').count() > cause.matches('(').count() {
        cause = cause.strip_suffix(')').unwrap_or(cause);
    }
    // Never past a line break: a line below is no headline of the cause's.
    let cause = cause.trim_start_matches([' ', '\t']);
    let headline = cause.lines().next().unwrap_or_default();
    if !headline.contains(char::is_alphanumeric)
        || marker(&headline.to_ascii_lowercase()).is_some()
        || names_overflow(&cause.to_ascii_lowercase())
        || context_overflow(cause)
    {
        return Some(CompactionFailure::Terminal);
    }
    let resumes = |kind: ResumeKind| kind != ResumeKind::PoisonedHistory || !permanent(before);
    let passes = |said: &str| {
        failure_class(said) == FailureClass::Transient
            || signin_refused(said)
            || transient_resume_kind(said).is_some_and(resumes)
    };
    Some(if passes(headline) && passes(cause) {
        CompactionFailure::Passing(cause)
    } else if failure_class(cause) == FailureClass::Permanent {
        CompactionFailure::Permanent
    } else {
        CompactionFailure::Terminal
    })
}

/// Whether an error says, definitively, that the request was too long for
/// its model's context (a provider's `prompt_too_long`, `context_length_exceeded`
/// or `context_window_exceeded`, a 413): [`CONTEXT_OVERFLOW`]'s words but
/// the bare `too long` (a command or a wait can be that too), too many
/// tokens and Gemini's own words; never a limit per minute or a 429 (as
/// a status of its own: a count of tokens that holds the digits is no 429). What a handoff's first turn is run once more for, tightened
/// ([`crate::handoff::Overflow`]). An overflow whose compaction failed for a
/// reason that passes is none ([`compaction_failure`]): less of the
/// conversation is not what gets past it.
pub(crate) fn context_overflow(error: &str) -> bool {
    if let Some(failed) = compaction_failure(error) {
        return !matches!(failed, CompactionFailure::Passing(_));
    }
    let lower = error.to_ascii_lowercase();
    // A limit per minute is a rate, never the context: waiting clears it.
    if ["tokens per minute", "per minute", "rate limit", "rate_limit"].iter().any(|said| lower.contains(said)) || status_code(&lower, "429") {
        return false;
    }
    CONTEXT_OVERFLOW
        .iter()
        .filter(|said| **said != "too long")
        .chain(["too many tokens", "input is too long", "exceeds the maximum number of tokens allowed"].iter())
        .any(|said| lower.contains(said))
}

/// A request or a sign-in refused as it is, in words an agent or a tool
/// may well write too (a tool's `401 unauthorized`, a test's `invalid
/// request`): only in the error's first line, the harness's own headline.
/// Never the bare word `invalid` (`cache invalidation`, `invalidating` are
/// no refusal).
pub(super) const REFUSED_FIRST_LINE: &[&str] = &[
    "unauthorized",
    "unauthenticated",
    "permission_denied",
    "invalid request",
    "invalid argument",
    "invalid token",
    "invalid model",
    "invalid json",
    "invalid authentication",
    "invalid credentials",
    "invalid api key",
    "invalid x-api-key",
    "api key not valid",
];

/// A request or a sign-in refused as it is, in a provider's own structured
/// words: wherever they are.
pub(super) const REFUSED_STRUCTURED: &[&str] = &[
    "tos_violation",
    "invalid_request_error",
    // OpenCode's own type for a request its provider refused.
    "provider.invalid-request",
    "invalid_argument",
    "invalid_api_key",
    "invalid_grant",
    "invalid_token",
    "invalid_model",
    "invalid_json",
    "malformed_request",
    "authentication_error",
    "oauth token has expired",
    "please run /login",
];

/// pill-router's own refusals of a turn's files (MM-2): a modality its
/// route cannot take (`400 unsupported_input_modality`), one only a target
/// switched off or paused by a $0 spend cap can (`400
/// input_modality_disabled`: someone has to switch it on, so no wait gets
/// past it, and the session is sound), or files too large for one request
/// (`413 input_too_large`). Sending the same files on the same route gets
/// the same answer, wherever the harness put the words.
pub(super) const MEDIA_REFUSED: &[&str] = &["unsupported_input_modality", "input_modality_disabled", "input_too_large"];

/// pill-router's own refusals of a request its subscription route cannot
/// take, lowercase: Anthropic's OAuth turned it away and no API-key provider
/// is there to take it (`400 oauth_terse_429_unsupported`, whose message
/// quoted the `terse 429` it met until pill-router reworded it as `Claude
/// accounts can't serve this …`), or the route takes no client-side tools
/// (`client_tools_unsupported`). Someone has to add a provider or change the
/// request: the same one gets the same answer, so the 429 it quotes is no
/// limit to wait out. By code, and by message, as a harness may print the
/// message alone.
pub(super) const ROUTER_REQUEST_REFUSED: &[&str] = &[
    "oauth_terse_429_unsupported",
    "anthropic http oauth refused this request",
    "claude accounts can't serve this",
    "client_tools_unsupported",
    "client-side `tools` are not supported on subscription",
];

/// Words for a passing limit or overload, where no status says so.
pub(super) const PASSING: &[&str] = &[
    "rate limit",
    "rate-limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "quota",
    "usage limit",
    "usage_limit",
    "limit reached",
    "limit exceeded",
    "resource_exhausted",
    "resource exhausted",
    "overloaded",
    "service unavailable",
    "temporarily unavailable",
    "try again later",
    "no capacity",
    "out of capacity",
];

/// How a failed turn's error reads, in this order: what waiting never
/// changes ([`FailureClass::Terminal`]) wins over everything; then a 429,
/// 503 or 529 status ([`FailureClass::Transient`]) wins over any word of a
/// refusal written with it (`429 Too Many Requests: cache invalidation`),
/// unless the headline's own status is a client error that only quotes it
/// (`HTTP 400: … (terse 429)`: [`leading_client_error`]);
/// then a request or sign-in refused as it is ([`FailureClass::Permanent`])
/// wins over words for a limit written with it (`403 Forbidden: quota`,
/// `401 Unauthorized: try again later`); then words for a limit or an
/// overload. A bare 401 is none of these (`HTTP 401, try again later` is a
/// limit's, by its words).
///
/// A 402, 403, 404, 413 or 422, and the common words of a refusal, count
/// only in the error's first line, the harness's own headline: what follows
/// may be an agent's or a tool's (`curl: … error: 404` under a usage limit
/// is no refusal of the turn). A context too long whose compaction failed is
/// read by why it did ([`compaction_failure`]). A reply stream answered with
/// an HTTP failure is read by its status line alone
/// ([`stream_chunk_headline`]).
pub(super) fn failure_class(error: &str) -> FailureClass {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return failure_class(cause),
        Some(CompactionFailure::Permanent) => return FailureClass::Permanent,
        Some(CompactionFailure::Terminal) => return FailureClass::Terminal,
        None => {}
    }
    let error = error.to_lowercase();
    let first_line = error.lines().next().unwrap_or_default();
    let said = |words: &[&str]| words.iter().any(|w| error.contains(w));
    // An MCP server that failed to start, for any reason, is no limit or
    // refusal of the model's: one failing for a passing reason (its 503
    // among them) runs again on a fresh process ([`transient_resume`]),
    // never held (B97); one failing for good (its own 401, 403 or 429, a
    // binary not there) is that server's, so nothing holds or watches the
    // model or its account for it, and nothing runs it again as it is (the
    // engine leaves an optional server out and runs the turn without it).
    if mcp_init_failure(first_line) {
        return FailureClass::Terminal;
    }
    // Pill's own relay to the hub's gateway (the node's loopback proxy, a
    // sandbox's tunnel, the gateway itself) away for a moment, a hub
    // disconnect or restart, whatever its 502 or 503 says: no limit or
    // overload of the provider's, never held nor watched; it runs again on
    // a fresh process at once ([`transient_resume`]).
    if local_gateway_relay_fault(&error) {
        return FailureClass::Terminal;
    }
    // A context the provider rejects the same way each time
    // ([`is_context_poison_or_refusal`]); the gateway's own word that every
    // account of the model needs signing in again, or is switched off (a
    // person has to act, whatever its 503 says); money; a context or a
    // payload too large.
    if is_context_poison_or_refusal(&error)
        || matches!(gateway_no_room(&error), Some(NoRoom::SignIn | NoRoom::Off))
        || said(BILLING)
        || status_code(first_line, "402")
        || said(CONTEXT_OVERFLOW)
        || status_code(first_line, "413")
        || said(MEDIA_REFUSED)
        || said(ROUTER_REQUEST_REFUSED)
    {
        return FailureClass::Terminal;
    }
    if !leading_client_error(first_line) && PASSING_STATUSES.iter().any(|code| status_code(&error, code)) {
        return FailureClass::Transient;
    }
    if ["403", "404", "422"].iter().any(|code| status_code(first_line, code)) || REFUSED_FIRST_LINE.iter().any(|w| first_line.contains(w)) || said(REFUSED_STRUCTURED) {
        return FailureClass::Permanent;
    }
    if said(PASSING) {
        return FailureClass::Transient;
    }
    FailureClass::Unknown
}

/// How agy's words for a model reply stream answered with an HTTP failure
/// name it, lowercase: that answer's status line, whose lines after it are
/// its headers (zeron-proto's `bare_invalid_stream_chunk`).
const INVALID_STREAM_CHUNK: &str = "iterateresponsestream: invalid stream chunk: http/";

/// The first line of a turn's error when it is a model reply stream answered
/// with an HTTP failure ([`INVALID_STREAM_CHUNK`]), as its harness says it
/// ([`streamed_error`]): the status is there, and the lines after it are the
/// gateway's headers, never a cause (`Content-Length: 404`,
/// `Permissions-Policy: payment=()`, `X-RateLimit-Remaining: 5`). `None` for
/// any other error. Any wait those headers name (`Retry-After`) is read from
/// the whole error ([`retry_after`]).
pub(crate) fn stream_chunk_headline(error: &str) -> Option<&str> {
    let first = error.lines().next().unwrap_or_default();
    streamed_error(first)?.to_ascii_lowercase().contains(INVALID_STREAM_CHUNK).then_some(first)
}

/// Whether a failed turn's error is one to wait out and try again: a usage
/// or rate limit (429), a quota, or a provider that is overloaded or
/// briefly unavailable ([`failure_class`]). A context that is too long, a
/// request refused as it is, or money run out is not: trying again changes
/// nothing.
pub(crate) fn retryable(error: &str) -> bool {
    failure_class(error) == FailureClass::Transient
}

/// What the gateway's own `no_room` refusal (a 503) says of the accounts
/// that serve a model: all at a limit, all needing signing in again, or all
/// switched off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoRoom {
    Limited,
    SignIn,
    Off,
}

/// pill-router's own word that a model's pool has no room now
/// (`local_capacity_503`, `RouteError::NoCapacity`: `no capacity for `m`
/// until <time>: …`). Lowercase.
pub(super) const PILL_ROUTER_NO_CAPACITY: &str = "no capacity for ";

/// What follows [`PILL_ROUTER_NO_CAPACITY`] on its line when the pool that
/// can serve the request is spent, in each of pill-router's wordings: every
/// tier; every target that can take the request's media, or run its
/// client-side `tools` (`… is exhausted or locked for now`); every target
/// tried and failed. Lowercase.
pub(super) const PILL_ROUTER_POOL_SPENT: &[&str] = &["every tier is exhausted or ineligible", "is exhausted or locked for now", ": every target failed"];

/// The gateway's `no_room` refusal in a turn's error, by its words
/// (`every account that serves `m` is at a limit…`, `…needs signing in
/// again`, `…is switched off`), wherever the harness put them; or
/// pill-router's word that the model's pool is spent
/// ([`PILL_ROUTER_NO_CAPACITY`], [`PILL_ROUTER_POOL_SPENT`]), a limit of the
/// model's alone: never an account's, which pill-router keeps itself.
/// Google's own `No capacity available for model …` is neither. Every place
/// each is said is read, the gateway's first: words that say nothing never
/// hide a refusal said after them.
pub(super) fn gateway_no_room(error: &str) -> Option<NoRoom> {
    let error = error.to_lowercase();
    let line_at = |at: usize| error[at..].lines().next().unwrap_or_default();
    let gateway = error.match_indices("every account that serves").find_map(|(at, _)| {
        let said = line_at(at);
        if said.contains("is at a limit") {
            Some(NoRoom::Limited)
        } else if said.contains("needs signing in again") {
            Some(NoRoom::SignIn)
        } else if said.contains("is switched off") {
            Some(NoRoom::Off)
        } else {
            None
        }
    });
    gateway.or_else(|| {
        error
            .match_indices(PILL_ROUTER_NO_CAPACITY)
            .any(|(at, _)| {
                let said = line_at(at);
                PILL_ROUTER_POOL_SPENT.iter().any(|spent| said.contains(spent))
            })
            .then_some(NoRoom::Limited)
    })
}

/// The hub's own prompts for a turn run again, as `config` says them
/// ([`Runner::run_again_prompts`]): after a limit, a passing fault, a
/// refused sign-in, a cut, a file its provider could not decode
/// ([`FILE_DECODE_AGAIN`]), a reply its content safety filters blocked
/// ([`CONTENT_BLOCKED_AGAIN`]), a turn never answered ([`SILENCE_AGAIN`]),
/// Pill's gateway relay or its sign-in away ([`GATEWAY_RELAY_AGAIN`],
/// [`GATEWAY_AUTH_AGAIN`]), a lease moved off ([`LEASE_ROTATED_AGAIN`]) or
/// lapsed on its node ([`LEASE_EXPIRED_AGAIN`]), and an MCP server that
/// failed to start ([`MCP_INIT_AGAIN`]).
pub(crate) fn run_again_prompts_of(config: &crate::config::Config) -> [&str; 12] {
    [
        config.retry_text.as_str(),
        config.transient_again.as_str(),
        config.signin_again.as_str(),
        config.carry_on.as_str(),
        FILE_DECODE_AGAIN,
        CONTENT_BLOCKED_AGAIN,
        SILENCE_AGAIN,
        GATEWAY_RELAY_AGAIN,
        GATEWAY_AUTH_AGAIN,
        LEASE_ROTATED_AGAIN,
        LEASE_EXPIRED_AGAIN,
        MCP_INIT_AGAIN,
    ]
}

/// Whether `text`, trimmed, is one of `prompts` (the hub's own prompts for
/// a turn run again: after a limit, a passing fault, a refused sign-in, or
/// a cut), with nothing else in it.
pub(crate) fn is_run_again_prompt(prompts: &[&str], text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && prompts.iter().any(|prompt| prompt.trim() == text)
}

/// Whether `folded`, folded into `base`, both run-again prompts of the
/// hub's ([`is_run_again_prompt`]), is that prompt alone: the hub's words
/// only (`hubs_alone`: nobody else's folded into it), on the same line as
/// `base` (`via`; a thread on a channel runs again on it), no files. Then
/// the two are one, never stacked.
pub(crate) fn coalesces_run_again(prompts: &[&str], base: &str, via: Option<&str>, folded: &QueuedMessage, hubs_alone: bool) -> bool {
    hubs_alone && matches!(folded.by, Actor::Hub) && folded.via.as_deref() == via && folded.attachments.is_empty() && is_run_again_prompt(prompts, base) && is_run_again_prompt(prompts, &folded.text)
}

/// A thread's own share of `span_ms` for its `n`th try: fixed, so the same
/// each run, and different from thread to thread, so turns held at once
/// do not all come back at once.
pub(crate) fn spread(thread: &str, n: u32, span_ms: u64) -> Duration {
    // FNV-1a over the thread and the try.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in thread.bytes().chain(n.to_le_bytes()) {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    // Never a divisor of 0, whatever span is asked.
    Duration::from_millis(hash % span_ms.saturating_add(1))
}

/// A held turn's unread message (`unread`, kept in `in_flight`) once the
/// run again made from it (`again`, [`Runner::on_retry`]) is answered by
/// its node, taken or refused, and the hub lets that run again go: what was
/// folded into it (a steer kept while it was held, a carry-on, their files
/// and tags) goes onto `unread`, and so does whose words it holds, noted
/// under `unread`'s id now (`steered`). `unread` keeps its own id, sender,
/// line and the rest: what puts it back, holds it again or gives it back
/// reads it by them (a line the run again ran on is never adopted: a
/// peer's message or a hub prompt with none stays with none). So a run
/// that fails unread again runs again (or is put back) with every word it
/// was run again with, and a person whose steer was folded in is still
/// seen waiting ([`Runner::person_waits`]).
///
/// A run again that added nothing to `unread`'s words or files changes
/// nothing of it: a pure run-again prompt of the hub's stays one.
pub(super) fn unread_with_run_again(steered: &mut SteeredIds, thread: &ThreadId, unread: &mut QueuedMessage, again: &QueuedMessage) {
    if let Some(noted) = steered_clear(steered, thread, &again.id) {
        steered_put(steered, thread, &unread.id, noted);
    }
    if again.text == unread.text && again.attachments == unread.attachments {
        return;
    }
    unread.text = again.text.clone();
    unread.attachments = again.attachments.clone();
    // Shown before without what joined it: these words are not in the
    // transcript, unless the run again's node wrote them ([`message_shown`]).
    unread.in_transcript = false;
    // Whether `thread.send_attached` wrote all of it, as the run again
    // joined it (#44299 N6): a plain steer joined on fails it closed.
    unread.attached = again.attached;
    // Nor is it less the local key's for what joined it.
    unread.local_key |= again.local_key;
    // Nor free of the hold a thread whose words joined it was under.
    if unread.sender_hold.is_none() {
        unread.sender_hold = again.sender_hold.clone();
    }
    // The word that a file was opened, once the member's own words joined
    // it, is his message ([`words_join`]).
    if unread.opened_file && !again.opened_file {
        unread.by = again.by.clone();
    }
    unread.opened_file = again.opened_file;
    unread.mentions = again.mentions.clone();
    // Words added to a joined message: its parts no longer tell them, as
    // the run again found.
    unread.via_parts = again.via_parts.clone();
    unread.via_reply_to = again.via_reply_to.clone();
    unread.via_reply_to_text = again.via_reply_to_text.clone();
}

/// A run again (`gone`) let go as its start was stopped before it began
/// ([`Runner::settle_stopped_start`]). A held turn's (`retry-`), its
/// thread parked (`parked`), with the turn's unread message still in hand
/// (`flight`): what it carried (a steer folded in while it was held, and
/// whose it was) goes onto that message ([`unread_with_run_again`]), which
/// is put back at the head of its queue with it. Any other: what was noted
/// for it is cleared, as nothing runs it.
pub(super) fn let_go_stopped_run_again(steered: &mut SteeredIds, thread: &ThreadId, parked: bool, flight: Option<&mut InFlight>, gone: &QueuedMessage) {
    match flight.filter(|flight| parked && flight.held && gone.id.starts_with(&format!("{AGAIN}retry-"))) {
        Some(flight) => unread_with_run_again(steered, thread, &mut flight.message, gone),
        None => {
            steered_clear(steered, thread, &gone.id);
        }
    }
}

/// What a thread's run again (`again`) is, by its id, as its thread is
/// parked ([`Runner::park_thread`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ParkedAgain {
    /// A held turn's run again (`retry-`, [`Runner::on_retry`]).
    Retry,
    /// Steers its node bounced, carried for the next turn (`steer-`,
    /// [`Runner::carry`]).
    Steer,
    /// Any other (a cut's carry-on, a pickup): left as it is.
    Other,
}

/// [`ParkedAgain`] of the run again `id`.
pub(super) fn parked_again(id: &str) -> ParkedAgain {
    match id.strip_prefix(AGAIN) {
        Some(rest) if rest.starts_with("retry-") => ParkedAgain::Retry,
        Some(rest) if rest.starts_with("steer-") => ParkedAgain::Steer,
        _ => ParkedAgain::Other,
    }
}

/// A held turn's unread message as kept on disk (`kept`,
/// [`KeptRetry::unread`]), for a thread parked while it ran whose hub lost
/// it from memory (a restart before it was held again,
/// [`Runner::restore_unread`]): only where the turn it was kept for is the
/// one the park ended (`last_turn`, the row's last turn now). Else none.
/// Marked as it was kept ([`note_restored`]). What its run again wrote
/// comes after the end it was kept for ([`InFlight::since_seq`]).
pub(super) fn parked_unread(kept: Option<&KeptRetry>, last_turn: Option<&str>) -> Option<InFlight> {
    let kept = kept?;
    let message = kept.unread.clone()?;
    (last_turn == Some(kept.turn.as_str())).then_some(InFlight { turn: None, message, requeued: None, held: true, requeues: kept.requeues, since_seq: kept.seq })
}

/// The message `turn` was handed, as `view` keeps it on disk: with the hold
/// of a turn held at a limit ([`KeptRetry::unread`]), held still; else as a
/// turn never held was handed it ([`ThreadView::in_flight`]). None kept, or
/// kept for another turn: none.
pub(super) fn kept_unread(view: &ThreadView, turn: &pill_proto::TurnId) -> Option<InFlight> {
    let flight = |message: &QueuedMessage, held, requeues, since_seq| InFlight { turn: Some(turn.clone()), message: message.clone(), requeued: None, held, requeues, since_seq };
    let held = view.retry.as_ref().filter(|kept| kept.turn == turn.as_str()).and_then(|kept| Some(flight(kept.unread.as_ref()?, true, kept.requeues, kept.seq)));
    held.or_else(|| view.in_flight.as_deref().filter(|kept| kept.turn == turn.as_str()).map(|kept| flight(&kept.message, false, kept.requeues, kept.since_seq)))
}

/// What the message [`kept_unread`] reads says of claims taken that was told
/// only for its turn, as kept with it ([`Steered::turn_words`]).
pub(super) fn kept_turn_words(view: &ThreadView, turn: &pill_proto::TurnId) -> Vec<String> {
    let held = view.retry.as_ref().filter(|kept| kept.turn == turn.as_str() && kept.unread.is_some()).map(|kept| kept.turn_words.clone());
    held.or_else(|| view.in_flight.as_deref().filter(|kept| kept.turn == turn.as_str()).map(|kept| kept.turn_words.clone())).unwrap_or_default()
}

/// A held turn's unread message (`message`) taken up again from disk after
/// a restart ([`KeptRetry::unread`]). It was marked as it left the queue
/// ([`QueuedMessage::taken`]), so `opened_file` alone says what it is: the
/// word that a file was opened keeps its id once the member's own words
/// joined it, and is his message then, never the hub's by that id. That his
/// words are in it was noted in memory alone, so it is noted again here
/// (`steered`), or what reads whose words it holds ([`Runner::folded_in`],
/// [`Runner::holds_others`]) would go by the id.
///
/// So is what it says of claims taken that was told only for its turn
/// (`turn_words`, kept with it): with none, all it says was told durably.
pub(super) fn note_restored(steered: &mut SteeredIds, thread: &ThreadId, message: &QueuedMessage, turn_words: Vec<String>) {
    let (summary, folded) = match !message.opened_file && *message.word() != message.by {
        true => (Some(RESUMED_WITH_QUEUED), Folded::of([&Actor::Hub, &message.by])),
        false => (None, Folded::of([message.word()])),
    };
    if summary.is_some() || !turn_words.is_empty() {
        steered_put(steered, thread, &message.id, Steered { summary, folded, turn_words });
    }
}

/// A held turn's run again (`gone`, `retry-`) made with no unread message
/// in hand (its harness had read it), let go as its thread is parked
/// before its node took it ([`Runner::park_thread`]): the words folded
/// into it (a steer kept while it was held) with the hub's prompts taken
/// out (`prompts`, [`hub_prompt_rest`]), as the words of whoever sent them
/// (`folded`, the first not the hub's), with its files, tags
/// and line; and whose words they are, the hub's no longer among them.
/// None where nothing is left (the hub's prompt alone, no files).
pub(super) fn parked_run_again_words(prompts: &[String], gone: &QueuedMessage, folded: &Folded) -> Option<(QueuedMessage, Folded)> {
    let rest = hub_prompt_rest(&gone.text, prompts).unwrap_or_else(|| gone.text.trim().to_owned());
    if rest.is_empty() && gone.attachments.is_empty() {
        return None;
    }
    let others = Folded::of(folded.senders.iter().filter(|by| !matches!(by, Actor::Hub)));
    let by = others.senders.first().cloned().unwrap_or_else(|| gone.by.clone());
    Some((QueuedMessage { text: rest, by, in_transcript: false, ..gone.clone() }, others))
}

/// How long a held turn waits when its error names no wait: the hub's
/// interval (`base`), doubled for each try after the first, never past
/// nine tenths of `most`, and a little more of the thread's own (up to a
/// tenth, [`spread`]), so turns held at once come back apart even once
/// their waits are at the most. The same thread and try always wait the
/// same.
pub(super) fn backoff(base: Duration, most: Duration, attempts: u32, thread: &str) -> Duration {
    let most = most.as_millis().min(u64::MAX as u128) as u64;
    let base = base.as_millis().min(u64::MAX as u128) as u64;
    let step = base.saturating_mul(1u64 << attempts.saturating_sub(1).min(32)).min(most - most / 10);
    (Duration::from_millis(step) + spread(thread, attempts, step / 10)).min(Duration::from_millis(most))
}

/// The longest a held turn ever waits for a wait its error named
/// ([`retry_after_wait`]), whatever the hub's most is set to.
pub(super) const MAX_RETRY_WAIT: Duration = Duration::from_secs(3_600);

/// A limit whose named wait is longer than this is not held: its turn ends
/// at once, freeing its room, and its harness's watch resumes it once the
/// limit has passed ([`crate::limit_watch`]).
pub(super) const LONG_WAIT_HANDOFF: Duration = Duration::from_secs(300);

/// The wait an error named (`named`) where a turn stopped on it is not
/// held ([`Runner::hold`]): one past the time it may still be held
/// (`left`, ms), or a limit's ([`limit_stop`]) longer than
/// [`LONG_WAIT_HANDOFF`], which its harness's watch waits out instead
/// (pill-router's `no capacity for `m` until <time>` among them). Never the
/// same end held again after a restart (`same_end`): what was left of its
/// wait is waited.
pub(super) fn held_past(named: Option<Duration>, same_end: bool, left: u64, error: &str) -> Option<Duration> {
    named.filter(|after| !same_end && (after.as_millis() > u128::from(left) || (*after > LONG_WAIT_HANDOFF && limit_stop(error))))
}

/// How long a held turn waits for the wait its error named (`after`): that
/// wait, never less than `least` nor more than `most` (and never more than
/// [`MAX_RETRY_WAIT`]), and a little more of the thread's own, up to a
/// fifth of it ([`spread`]), so turns held at once on one limit come back
/// apart. Never less than the wait named (where it is within the most):
/// trying before the provider said to only fails again.
pub(super) fn retry_after_wait(after: Duration, least: Duration, most: Duration, attempts: u32, thread: &str) -> Duration {
    let cap = most.min(MAX_RETRY_WAIT);
    let floor = least.min(cap);
    let base = after.min(cap).max(floor);
    let base_ms = u64::try_from(base.as_millis()).unwrap_or(u64::MAX);
    (base + spread(thread, attempts, base_ms / 5)).min(cap)
}

/// Whether a held turn due now waits on instead, how long, and the end of
/// its model's limit where one is known: the model it runs on is limited in
/// the record, with no end known or an end still ahead, so running it now
/// would only stop at the same limit and put one more message in front of
/// its harness. An end known is waited for, and the thread's own `jitter`
/// after it; with none, `otherwise` (it is looked at again as soon as the
/// model's state changes). Never less than `least`, nor more than `most`.
pub(super) fn retry_gate(state: &pill_proto::ModelState, now: Millis, otherwise: Duration, jitter: Duration, least: Duration, most: Duration) -> Option<(Duration, Option<Millis>)> {
    let pill_proto::ModelState::Limited { until } = state else { return None };
    let wait = match until {
        Some(until) if *until > now => Duration::from_millis(u64::try_from(until - now).unwrap_or(0)) + jitter,
        Some(_) => return None,
        None => otherwise,
    };
    Some((wait.min(most).max(least.min(most)), *until))
}

/// Whether a held turn due now waits on pill-router (B133), and how long:
/// pill-router connected and on, and either not answering ok, or not
/// serving the model it runs on now (`available` false, by its id or an
/// alias). Its own wait (`otherwise`), never less than `least` nor more
/// than `most`. A model pill-router does not route, or one switched off,
/// never waits: no sync brings it back, so the turn runs and fails rather
/// than keep its room. pill-router not connected or off is no wait of
/// its either.
pub(super) fn pill_router_retry_gate(pill_router: Option<&pill_proto::api::PillRouter>, model: &str, otherwise: Duration, least: Duration, most: Duration) -> Option<Duration> {
    let pr = pill_router.filter(|pr| pr.enabled)?;
    let wait = otherwise.min(most).max(least.min(most));
    if pr.status.as_ref().is_none_or(|status| !status.ok) {
        return Some(wait);
    }
    pill_router_model(pr, model).filter(|m| m.enabled && !m.available).map(|_| wait)
}

/// Whether a held turn runs on the workspace's pill-router, not on a
/// lease (`on_lease`): bound to one of its views, or in a harness put on
/// it (as [`limit_is_pill_routers`] and the watches read it).
pub(super) fn retries_on_pill_router(bound: Option<&str>, harness: Option<&str>, on_lease: bool, routing: &pill_proto::Routing, accounts: &[pill_proto::Account]) -> bool {
    !on_lease && (bound.is_some_and(pill_proto::api::pill_router_view_name) || harness.is_some_and(|h| pill_proto::api::harness_auth(h, routing, accounts) == pill_proto::api::EffectiveAuth::PillRouter))
}

/// What a held turn due now waits on ([`Runner::retry_waits`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RetryWait {
    /// The model it runs on.
    pub(super) model: String,
    /// How long it waits on.
    pub(super) wait: Duration,
    /// The end of its model's limit, where the record knows one.
    pub(super) end: Option<Millis>,
    /// Whether pill-router is asked again what it serves: a turn on it,
    /// waiting on what pill-router last said, where neither its last kept
    /// look nor the runner's last ask of it is within
    /// [`RetryBounds::nudge_after`] ([`pill_router_nudge_due`]).
    pub(super) nudge_pill_router: bool,
}

/// How long a held turn due now may wait on ([`held_retry_wait`]): its own
/// wait (`otherwise`), the thread's spread past a limit's end (`jitter`),
/// never less than `least` nor more than `most`; and how long since
/// pill-router was last looked at or asked before it is asked again
/// (`nudge_after`: the watches' period). The runner's own last ask counts
/// as well as the last look kept, so asks stay bounded even while
/// pill-router is unreachable and no look is kept ([`pill_router_nudge_due`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RetryBounds {
    pub(super) otherwise: Duration,
    pub(super) jitter: Duration,
    pub(super) least: Duration,
    pub(super) most: Duration,
    pub(super) nudge_after: Duration,
}

/// Whether pill-router is asked again what it serves for a turn waiting on
/// it: only where `nudge_after` or more has passed since the later of its
/// last kept look (`status.checked_at`) and the runner's own last ask of
/// it (`last_nudge`); neither known, it is asked. The runner's ask counts
/// because a look that finds pill-router unreachable for the same cause as
/// before keeps nothing (the syncer writes no new status), so `checked_at`
/// alone stays stale and every timed retry would ask again, cutting short
/// the syncer's own backoff (Review 2 m1). A time said to be later than
/// `now` (a clock behind) is fresh. Never more than one ask per
/// `nudge_after`, however many turns wait, reachable or not.
pub(super) fn pill_router_nudge_due(status: Option<&pill_proto::api::PillRouterStatus>, last_nudge: Option<Millis>, now: Millis, nudge_after: Duration) -> bool {
    let nudge_after_ms = nudge_after.as_millis().min(i64::MAX as u128) as Millis;
    let last = status.map(|status| status.checked_at).max(last_nudge);
    last.is_none_or(|last| now.saturating_sub(last) >= nudge_after_ms)
}

/// Whether a held turn due now on `model` waits on, and how: on
/// pill-router (`on_pill_router`), by what pill-router says alone
/// ([`pill_router_retry_gate`]), never the model's row in the record, which
/// says nothing of pill-router's capacity (B133), asking it again only
/// where neither its last look nor the runner's last ask (`last_nudge`) is
/// within `nudge_after` ([`pill_router_nudge_due`]); else by the model's
/// state in the record ([`retry_gate`]), none where it has no row.
pub(super) fn held_retry_wait(model: String, on_pill_router: bool, pill_router: Option<&pill_proto::api::PillRouter>, state: Option<&pill_proto::ModelState>, last_nudge: Option<Millis>, now: Millis, bounds: RetryBounds) -> Option<RetryWait> {
    let RetryBounds { otherwise, jitter, least, most, nudge_after } = bounds;
    if on_pill_router {
        let wait = pill_router_retry_gate(pill_router, &model, otherwise, least, most)?;
        let nudge_pill_router = pill_router_nudge_due(pill_router.and_then(|pr| pr.status.as_ref()), last_nudge, now, nudge_after);
        return Some(RetryWait { model, wait, end: None, nudge_pill_router });
    }
    let (wait, end) = retry_gate(state?, now, otherwise, jitter, least, most)?;
    Some(RetryWait { model, wait, end, nudge_pill_router: false })
}

/// Whether a failed turn's error says its harness was refused a sign-in: a
/// process that lives on between turns (one a finished background task
/// woke, most often) still holds the sign-in it started on after that one
/// has lapsed or been renewed elsewhere. A turn's failed end retires its
/// process, so once more on a fresh one reads the sign-in held now.
///
/// Only a harness's own words count. A turn's error can carry what the
/// agent or a tool wrote after the harness's headline (its last message,
/// a command's stderr), and a 401 from some other service there is no
/// refusal of the harness's sign-in. One refused to a compaction is the
/// harness's own ([`compaction_failure`]). Nor do a gateway's headers say so
/// ([`stream_chunk_headline`]).
pub(crate) fn signin_refused(error: &str) -> bool {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return signin_refused(cause),
        Some(_) => return false,
        None => {}
    }
    // Google wants the account verified: a node from before says so behind
    // `isn't signed in`, and no fresh sign-in gets past it.
    if crate::grant_broker::validation_required(error) {
        return false;
    }
    let error = error.to_lowercase();
    // A context its provider refused, whose fallback model then failed on a
    // 401: a fresh sign-in meets the same refusal.
    if is_context_poison_or_refusal(&error) {
        return false;
    }
    // An MCP server refusing its own sign-in (its `status 401`) is that
    // server's, never the harness's; the node's own Cloud Code proxy
    // refusing a lease that lapsed before the hub's renewal (its `HTTP
    // 401` on older nodes) is no sign-in refused either: the turn runs
    // again on a fresh lease ([`transient_resume_kind`]).
    let headline = error.lines().next().unwrap_or_default();
    if mcp_init_failure(headline) || crate::grant_broker::is_local_lease_expired(headline) {
        return false;
    }
    // What a harness says of its own sign-in, wherever it stands: words no
    // agent or tool writes of anything else.
    const SAID: &[&str] = &["authentication failed — sign in to claude again", "oauth token has expired", "invalid api key · fix external api key"];
    // A 401 only as a harness writes a status, and whole ([`status_said`]).
    const STATUS: &[&str] = &["api error: 401", "status 401", "status: 401", "status=401", "http 401", "(401)"];
    // Words an agent or a tool may write too (a GitHub 401, a branch named
    // for an error, a CLI's own login): only in the error's first
    // sentence, the harness's own (B47 Review 2 R1). Codex's own, as its
    // harness words it, "Codex's credentials were rejected. Run codex
    // login …", or as a run error, "Codex: unauthorized, run codex login"
    // (R2).
    const LEADING: &[&str] = &[
        "authentication_error",
        "please run /login",
        "refresh token",
        "logged out",
        "isn't signed in",
        "isn’t signed in",
        "is not signed in",
        "codex's credentials were rejected",
        "codex’s credentials were rejected",
        "run codex login",
    ];
    // Claude Code's own headline of a 401, its status in a second sentence:
    // "Failed to authenticate. API Error: 401 …".
    if headline.trim_start().strip_prefix("failed to authenticate. ").and_then(|rest| rest.strip_prefix("api error: 401")).is_some_and(status_whole) {
        return true;
    }
    let first = error.split(['\n', '.']).next().unwrap_or_default();
    SAID.iter().any(|said| error.contains(said)) || STATUS.iter().any(|said| status_said(first, said)) || LEADING.iter().any(|said| first.contains(said))
}

/// Whether `text` says the status `said` ends in, whole ([`status_whole`]).
fn status_said(text: &str, said: &str) -> bool {
    text.match_indices(said).any(|(at, _)| status_whole(&text[at + said.len()..]))
}

/// Whether a status read just before `after` ends there: no digit goes on
/// with it (`api error: 4010` says no 401).
fn status_whole(after: &str) -> bool {
    !after.starts_with(|next: char| next.is_ascii_digit())
}

/// Whether a turn of `harness` signs in through Pill's own gateway (the
/// grant broker's [`wire::TurnAuth::Api`]: an API provider, or pill-router
/// through the gateway) rather than on an account of its own: what
/// `crate::grants::Grants::for_turn` decides, read without its refusals.
/// Its harness's "Not logged in" or 401 then says the gateway (or the
/// node's way to it) was away, never that a sign-in of the member's is
/// wrong. Antigravity on pill-router runs on a lease of an account, and any
/// harness marked `gateway_unreachable` on a sign-in of its own: neither does.
pub(crate) fn uses_gateway_auth(harness: &str, routing: &pill_proto::Routing, accounts: &[pill_proto::Account]) -> bool {
    use pill_proto::api::{gateway_unreachable, harness_auth, harness_id, pill_router_unreachable, EffectiveAuth};
    let id = harness_id(harness);
    if gateway_unreachable(&id) {
        return false;
    }
    let auth = harness_auth(&id, routing, accounts);
    // Only an API provider it can run on, or pill-router through the
    // gateway, points it there. Its own account, or nothing set up, is a
    // sign-in of its own: an account harness's, or the node's for one a
    // member added (`pill_proto::api::keeps_own_sign_in`), which the
    // grant broker hands the gateway's auth though its settings may never
    // name the gateway.
    match auth {
        EffectiveAuth::Api { provider } => provider.is_some(),
        // Antigravity on pill-router runs on a lease of an account.
        EffectiveAuth::PillRouter => id != "antigravity" && pill_router_unreachable(&id).is_none(),
        EffectiveAuth::Account { .. } | EffectiveAuth::NotSetUp => false,
    }
}

/// The pill.dev gateway's refusals of its own token that no attempt can
/// mend (zeron-proto's `TERMINAL_GATEWAY_TOKEN_REFUSALS`): no token, one the
/// hub never issued, one whose thread has ended. Never `turn_closed`, nor
/// "the token was refused after repeated retries": both pass. Lowercase.
pub(super) const TERMINAL_GATEWAY_TOKEN_REFUSALS: &[&str] = &[
    "no_token",
    "unknown_token",
    "thread_ended",
    "pill.dev gateway: the request carries no token",
    "pill.dev gateway: the token belongs to no thread",
    "pill.dev gateway: the token's thread has ended",
];

/// Whether a refused sign-in ([`signin_refused`]) of a turn that signs in
/// through Pill's gateway ([`uses_gateway_auth`]) is one a later run gets
/// past: the gateway, or the node's way to it, away for a moment (a hub
/// or gateway restarting), so the harness found no gateway, or a token
/// not yet seated (Claude Code's "Not logged in · Please run /login", its
/// "Authentication failed — sign in to Claude again", a `401`, the
/// gateway's `turn_closed` or its "token was refused after repeated
/// retries"). Never a context rejected, the gateway's `no_room`, or one of
/// its refusals of a token for good ([`TERMINAL_GATEWAY_TOKEN_REFUSALS`]).
/// Read only for such turns: on its own account a refusal runs once more
/// and then fails, as it always did.
pub(crate) fn gateway_transient_auth_refusal(error: &str) -> bool {
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return gateway_transient_auth_refusal(cause),
        Some(_) => return false,
        None => {}
    }
    let lower = error.to_lowercase().replace('\u{2019}', "'");
    signin_refused(error)
        && !is_context_poison_or_refusal(&lower)
        && gateway_no_room(&lower).is_none()
        && !TERMINAL_GATEWAY_TOKEN_REFUSALS.iter().any(|said| lower.contains(said))
}

/// How a passing fault a turn is run again from ([`Runner::resume_transient`])
/// came about: said as such in the cut's reason, and waited for so. Kept on
/// disk with the end it was run again from ([`KeptResume`]), by these names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ResumeKind {
    /// Its model's provider ([`transient_resume`]).
    Provider,
    /// Pill's own relay to the hub's gateway ([`local_gateway_relay_fault`]).
    GatewayRelay,
    /// A sign-in through Pill's gateway refused while the gateway was away
    /// ([`gateway_transient_auth_refusal`]).
    GatewayAuth,
    /// Its model's provider refused the session's own history
    /// ([`poisoned_history`]): run again at once each time, as no wait
    /// changes the history, while the node's engine retires the session
    /// after two such refusals in a row and carries the conversation into
    /// a fresh one.
    PoisonedHistory,
    /// Its model's provider could not decode a file or image the session
    /// opened ([`file_decode_refusal`]), on Antigravity alone: run again at
    /// once each time, as no wait changes the file, while the node's engine
    /// retires the session on the first such refusal and carries the
    /// conversation into a fresh one as text alone.
    FileDecode,
    /// Its model's content safety filters blocked the reply
    /// ([`content_blocked`]), on Antigravity alone: often a false positive
    /// another sampling gets past, so run again at once, but only once
    /// ([`ResumeKind::most`]).
    ContentBlocked,
    /// Its node's own Cloud Code proxy refused a token of an account the
    /// node's Antigravity lease was moved off
    /// ([`crate::grant_broker::is_local_lease_rotated`]): no fault of the
    /// provider's, and no wait gets past it. A fresh process reads the lease
    /// the node holds now, so it runs again at once each time. Counted
    /// apart from the others ([`rotated_step`]): a long turn may meet one
    /// rotation after another, hours apart, and a run that wrote anything of
    /// its own ran on a good lease.
    LeaseRotated,
    /// Its node's own Cloud Code proxy refused an Antigravity lease that
    /// lapsed there before the hub's renewal reached it
    /// ([`crate::grant_broker::is_local_lease_expired`]): no fault of the
    /// provider's. The hub drops the lapsed lease first, so the run again is
    /// leased afresh.
    LeaseExpired,
    /// An MCP server failed to start as its harness did, for a passing
    /// reason ([`mcp_init_failure`], [`transient_mcp_init`]): its transport
    /// cut, refused or timed out, no fault of the provider's.
    McpInit,
    /// Its harness never answered: the node's turn-silence watchdog ended
    /// it with nothing out of it at all ([`never_answered`]).
    Silence,
}

/// How the node's turn-silence watchdog says a turn produced nothing at
/// all, lowercase, between the agent's name and how long it waited:
/// `zeron-harness`'s `Tier::FirstProgress`.
const NEVER_ANSWERED: &str = " didn't respond for ";

/// How every turn that watchdog ended closes: zeron-proto's
/// `TURN_SILENCE_ENDED`.
const SILENCE_ENDED: &str = ", so the turn was ended.";

/// What a turn its harness never answered ([`never_answered`]) is told when
/// it runs again and has no message of its own to send again: no provider
/// is blamed, as nothing says one failed.
pub(crate) const SILENCE_AGAIN: &str = "Your last turn failed before it finished: nothing came back for so long that it was ended, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn cut off by Pill's own relay to the hub's gateway being away
/// ([`ResumeKind::GatewayRelay`]) is told when it runs again, its harness
/// having read its message already: Pill's fault, so no provider is blamed.
pub(crate) const GATEWAY_RELAY_AGAIN: &str = "Your last turn failed before it finished: Pill's gateway relay was briefly unavailable (for example during a hub reconnect or restart), and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn refused a sign-in through Pill's gateway while the gateway
/// was away ([`ResumeKind::GatewayAuth`]) is told likewise: neither a
/// provider nor a sign-in of its own is blamed.
pub(crate) const GATEWAY_AUTH_AGAIN: &str = "Your last turn failed before it finished: Pill's gateway auth was briefly unavailable while the hub or gateway reconnected, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn whose node's Antigravity lease was moved off under it
/// ([`ResumeKind::LeaseRotated`]) is told likewise: no provider is blamed.
pub(crate) const LEASE_ROTATED_AGAIN: &str = "Your last turn failed before it finished: its node's Antigravity lease moved to another account, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn whose node's Antigravity lease lapsed before the hub renewed
/// it ([`ResumeKind::LeaseExpired`]) is told likewise: no provider is blamed.
pub(crate) const LEASE_EXPIRED_AGAIN: &str = "Your last turn failed before it finished: its node's Antigravity lease lapsed before renewal, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn an MCP server failed to start for ([`ResumeKind::McpInit`]) is
/// told likewise: no provider is blamed.
pub(crate) const MCP_INIT_AGAIN: &str = "Your last turn failed before it finished: an MCP server failed to start, and it now runs on a fresh process. Carry on from where it stopped. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// Whether a turn's error (lowercase) is its harness's watchdog ending a
/// prompt nothing at all came back on (`Antigravity didn't respond for 10
/// min, so the turn was ended.`, the whole error, one line). A turn that
/// went silent after its prompt had begun (`stopped responding`, `stalled
/// without progress`) is not one: a command of its own may still be
/// running. Nor is a prompt lost after a cancel (`… after cancelling the
/// earlier turn.`), which the node's engine resumes itself.
///
/// It speaks of the last prompt, not the turn: a steer's prompt starts the
/// watchdog over, so a turn that ran tools before it ends on these words
/// too. Whether the turn is the hub's to run again is
/// [`Runner::silence_is_the_hubs`]'s to say.
pub(super) fn never_answered(error: &str) -> bool {
    let error = error.trim();
    !error.contains(['\n', '\r']) && error.ends_with(SILENCE_ENDED) && error.contains(NEVER_ANSWERED)
}

impl ResumeKind {
    /// How many runs again in a row, whatever each was for, a thread may
    /// have had for this fault to run it again: [`MAX_TRANSIENT_RESUMES`],
    /// or one for a blocked reply, which the same context mostly meets
    /// again.
    pub(super) fn most(self) -> u8 {
        match self {
            ResumeKind::ContentBlocked => 1,
            _ => MAX_TRANSIENT_RESUMES,
        }
    }

    /// What a fault read by [`transient_resume`] is ([`transient_resume_kind`]).
    /// A refused history in the harness's headline is
    /// [`ResumeKind::PoisonedHistory`], whatever envelope wraps it on that
    /// line; said lower down, only when no other passing cause holds: a
    /// `502` headline or a cut stream with its words below waits as any
    /// passing provider fault does.
    pub(super) fn of(error: &str) -> Self {
        transient_resume_kind(error).unwrap_or(ResumeKind::Provider)
    }
}

/// How long the `attempt`th run again in a row of a turn refused a sign-in
/// through Pill's gateway waits ([`ResumeKind::GatewayAuth`]): never at
/// once, the first too, as the gateway it found away is most likely still
/// coming back; the hub's least wait, doubled for each one after it, and a
/// little of the thread's own ([`backoff`]), never past `most`.
pub(crate) fn gateway_auth_resume_wait(attempt: u8, least: Duration, most: Duration, thread: &str) -> Duration {
    backoff(least.min(most), most, u32::from(attempt.max(1)), thread)
}

/// How many times in a row a thread's turns are run again after a passing
/// fault of their provider ([`transient_resume`]) before the next such
/// fault fails the turn with why (B69). The count is the thread's, kept on
/// disk ([`KeptResume`]): it goes on across the runs again and across a
/// restart of the hub, and starts again only once a turn of the thread
/// ends (completed, stopped or failed for good) or a member steers it.
///
/// Four, so that with [`Config::transient_resume_ms`] a provider's outage of
/// three minutes or so is waited out ([`resume_wait_of`]).
pub const MAX_TRANSIENT_RESUMES: u8 = 4;

/// How many times in all one chain of turns is run again off rotated-out
/// leases, whatever it did between them ([`rotated_step`]): most of a day at
/// a rotation an hour. Past it the turn fails with why, and its harness's
/// watch takes it from there, as after any passing fault's last run again.
pub const MAX_ROTATED_RESUMES: u8 = 16;

/// A turn failed at piece `seq` on a rotated-out lease of its node's
/// ([`ResumeKind::LeaseRotated`]), its thread kept as `kept`: what is kept
/// as it runs again, or `None` once its runs again are spent. `wrote`:
/// whether the run that failed wrote anything of its harness's own, which
/// only a good lease lets it; `None` where that could not be read, which
/// counts as nothing written.
///
/// At most [`MAX_TRANSIENT_RESUMES`] in a row with nothing written, and
/// [`MAX_ROTATED_RESUMES`] in all until the chain of turns ends or a member
/// steers it. A provider's own faults ([`KeptResume::count`]) and crashes
/// keep their counts as they are.
pub(crate) fn rotated_step(kept: Option<KeptResume>, seq: u64, wrote: Option<bool>) -> Option<KeptResume> {
    let kept = kept.unwrap_or_default();
    let in_a_row = if wrote == Some(true) { 0 } else { kept.rotations };
    if in_a_row >= MAX_TRANSIENT_RESUMES || kept.total_rotations >= MAX_ROTATED_RESUMES {
        return None;
    }
    Some(KeptResume { seq, rotations: in_a_row + 1, total_rotations: kept.total_rotations + 1, kind: Some(ResumeKind::LeaseRotated), ..kept })
}

/// How long the `attempt`th run again in a row after a passing provider
/// fault waits before its turn is handed to its node (B69): the first at
/// once, a single blip; those after it `base` doubled for each one after
/// the second, and a little of the thread's own ([`backoff`]), never past
/// `most`.
pub(crate) fn resume_wait(attempt: u8, base: Duration, most: Duration, thread: &str) -> Duration {
    match attempt {
        0 | 1 => Duration::ZERO,
        n => backoff(base.min(most), most, u32::from(n - 1), thread),
    }
}

/// How long the `attempt`th run again in a row for `kind` waits before its
/// turn is handed to its node. `lost_process`: the fault was its agent's own
/// process lost ([`session_lost_in_process`]), no fault of the provider's.
///
/// A provider's fault waits on [`Config::transient_resume_ms`], so its runs
/// again span an outage of a few minutes. What is no provider's to get over
/// (Pill's own gateway or relay away, a lapsed lease, an MCP server, a
/// harness or its process gone) is back in seconds, and waits on
/// [`Config::retry_least_ms`].
pub(crate) fn resume_wait_of(kind: ResumeKind, lost_process: bool, attempt: u8, config: &crate::config::Config, thread: &str) -> Duration {
    let (least, most) = (Duration::from_millis(config.retry_least_ms), Duration::from_millis(config.retry_most_ms));
    match kind {
        ResumeKind::Provider if !lost_process => resume_wait(attempt, Duration::from_millis(config.transient_resume_ms), most, thread),
        ResumeKind::Provider | ResumeKind::GatewayRelay | ResumeKind::Silence | ResumeKind::LeaseExpired | ResumeKind::McpInit => resume_wait(attempt, least, most, thread),
        // The gateway it found away is given a moment to come back first,
        // the first time too.
        ResumeKind::GatewayAuth => gateway_auth_resume_wait(attempt, least, most, thread),
        // A refused history is the same after any wait: what gets past it is
        // the engine's fresh session after two, so each run again goes at
        // once, still bounded by the count. A file its provider could not
        // decode is the same after any wait too: the engine's fresh session,
        // started on the first refusal, is what gets past it. A blocked reply
        // is another sampling's to get past, not a wait's. A rotated-out
        // lease too: the node holds the new one already, and a fresh process
        // reads it.
        ResumeKind::PoisonedHistory | ResumeKind::FileDecode | ResumeKind::ContentBlocked | ResumeKind::LeaseRotated => Duration::ZERO,
    }
}

/// Google's words for a passing `404 NOT_FOUND` as agy streams them
/// (B96 follow-up 6), lowercase: zeron-proto's `ENTITY_NOT_FOUND_SAID`,
/// pinned by `a_passing_entity_not_found_runs_again_and_a_permanent_one_does_not`.
pub(super) const ENTITY_NOT_FOUND: &str = "requested entity was not found";

/// Google's words, lowercase, for a `400` refusing a file part (an image)
/// its request carried that it could not decode, as agy streams them
/// (B96 follow-up 9): zeron-proto's `FILE_DECODE_SAID`, pinned by
/// `the_hubs_words_are_zeron_protos`.
pub(super) const FILE_DECODE_SAID: &str = "the provided file is malformed or corrupted and could not be decoded";

/// Google's other words, lowercase, for the same refusal, after agy's
/// `read_file` or `view_file` read an image its model cannot take:
/// zeron-proto's `MEDIA_DECODE_SAID`, pinned likewise.
pub(super) const MEDIA_DECODE_SAID: &str = "unable to process input: the file or media data is empty, corrupted, or malformed";

/// Every phrasing, lowercase, of a provider refusing a file or media part
/// it could not decode ([`file_decode_refusal`]): zeron-proto's
/// `FILE_DECODE_PHRASES`, pinned likewise.
pub(super) const FILE_DECODE_PHRASES: &[&str] = &[FILE_DECODE_SAID, MEDIA_DECODE_SAID];

/// Words, lowercase, of a harness's own sign-in having lapsed, as
/// zeron-proto's `SIGNIN_SAID` holds them (pinned by
/// `the_hubs_words_are_zeron_protos`): beside a file-decode refusal they
/// make it the sign-in's ([`file_decode_refusal`]), as the engine reads it.
pub(super) const FILE_DECODE_SIGNIN: &[&str] = &["oauth token", "refresh token", "authentication_error", "logged out", "please run /login"];

/// What a turn run again after its model's provider could not decode a
/// file or image it opened is told ([`ResumeKind::FileDecode`]), when its
/// harness read its message already. Opens as the hub's other run-again
/// prompts do (`Your last turn failed before it finished:`), so the
/// transcript sums it up as a thread resumed after an error.
pub(crate) const FILE_DECODE_AGAIN: &str = "Your last turn failed before it finished: its model's provider could not decode a file or image it opened (it may be malformed, corrupted, or misnamed), and it now runs on a fresh session without that file. Check the file's format or bytes, or convert it to a valid image before reopening it; otherwise skip it and carry on from where you stopped.";

/// What a turn run again after its model's content safety filters blocked
/// its reply is told ([`ResumeKind::ContentBlocked`]), when its harness read
/// its message already: the same reply would most likely be blocked again.
/// Opens as [`FILE_DECODE_AGAIN`] does, for the same summary.
pub(crate) const CONTENT_BLOCKED_AGAIN: &str = "Your last turn failed before it finished: its model's content safety filters blocked its last reply (often a false positive), and it now runs on a fresh process. Carry on from where it stopped, but do not send the same reply again: word it differently, and sum up raw output or quoted text rather than repeat it. If you cannot help with the request, say so briefly. If you were waiting on background work, check how it ended; what you had already done is in your history, so do not do it again.";

/// What a turn run again for `kind` is told, when its harness read its
/// message already: a file, a blocked reply, a turn never answered, Pill's
/// gateway away, a lease moved off or lapsed, or an MCP server that failed to
/// start as what it was; only a fault of its provider's as a passing error
/// ([`crate::config::Config::transient_again`]).
/// Every kind is named, so a new one is never told as its provider's fault
/// unless that is chosen here.
pub(super) fn run_again_words(kind: ResumeKind, config: &crate::config::Config) -> &str {
    match kind {
        ResumeKind::FileDecode => FILE_DECODE_AGAIN,
        ResumeKind::ContentBlocked => CONTENT_BLOCKED_AGAIN,
        ResumeKind::Silence => SILENCE_AGAIN,
        ResumeKind::GatewayRelay => GATEWAY_RELAY_AGAIN,
        ResumeKind::GatewayAuth => GATEWAY_AUTH_AGAIN,
        ResumeKind::LeaseRotated => LEASE_ROTATED_AGAIN,
        ResumeKind::LeaseExpired => LEASE_EXPIRED_AGAIN,
        ResumeKind::McpInit => MCP_INIT_AGAIN,
        ResumeKind::Provider | ResumeKind::PoisonedHistory => &config.transient_again,
    }
}

/// Whether a failed turn's error is its model's provider refusing a file or
/// image part it could not decode (any of [`FILE_DECODE_PHRASES`], any
/// case, B96 follow-up 9) and nothing that makes it permanent or another
/// cause's besides, exactly as zeron-proto's `is_file_decode_error` reads
/// it: with the phrases themselves taken out, none of the permanent words
/// ([`PERMANENT`]) and statuses ([`PERMANENT_STATUSES`], as
/// [`request_status_code`] reads them), no limit a wait gets past
/// ([`PASSING`], a `429`, `503` or `529`, [`retryable`]), and no lapsed
/// sign-in ([`FILE_DECODE_SIGNIN`], [`signin_refused`]). The hub's own
/// vetoes come first: a context rejected the same way each time
/// ([`is_context_poison_or_refusal`]), the gateway's `no_room`, an MCP
/// server that failed to start ([`mcp_init_failure`]) and Pill's own relay
/// away ([`local_gateway_relay_fault`]) are never this.
///
/// The node's engine retires an Antigravity session on the first such
/// refusal and replays its conversation into a fresh one as text alone, so
/// the hub runs an Antigravity turn so failed again at once
/// ([`ResumeKind::FileDecode`]); on any other harness it is not run again.
pub(crate) fn file_decode_refusal(error: &str) -> bool {
    let lower = error.to_lowercase();
    if lower.trim().is_empty() || is_context_poison_or_refusal(&lower) || gateway_no_room(&lower).is_some() {
        return false;
    }
    let first = lower.lines().next().unwrap_or_default();
    if mcp_init_failure(first) || local_gateway_relay_fault(&lower) {
        return false;
    }
    if !FILE_DECODE_PHRASES.iter().any(|said| lower.contains(said)) {
        return false;
    }
    // A space, so the words either side of the phrase never run together.
    let rest = FILE_DECODE_PHRASES.iter().fold(lower, |rest, said| rest.replace(said, " "));
    !PERMANENT.iter().any(|said| rest.contains(said))
        && !PERMANENT_STATUSES.iter().any(|code| request_status_code(&rest, code))
        && !PASSING.iter().any(|said| rest.contains(said))
        && !FILE_DECODE_SIGNIN.iter().any(|said| rest.contains(said))
        && !["429", "503", "529"].iter().any(|code| request_status_code(&rest, code))
        && !retryable(&rest)
        && !signin_refused(&rest)
}

/// Whether a turn that failed with `error` runs again as a file its model's
/// provider could not decode ([`ResumeKind::FileDecode`]): on Antigravity
/// alone, whose engine retires the session on the first such refusal, and
/// only where no other passing cause ([`transient_resume`]) takes it up
/// first. Its harness is its thread's (`row_harness`), or the hub's default
/// (`default_harness`) for a thread that names none, as dispatch reads it.
pub(crate) fn file_decode_runs_again(row_harness: Option<&str>, default_harness: Option<&str>, error: &str) -> bool {
    row_harness.or(default_harness).is_some_and(|harness| pill_proto::api::harness_id(harness) == "antigravity") && !transient_resume(error) && file_decode_refusal(error)
}

/// The code, lowercase, the error of a turn whose reply the model's content
/// safety filters blocked opens with: zeron-proto's `CONTENT_BLOCKED_CODE`,
/// pinned by `the_hubs_words_are_zeron_protos`.
pub(super) const CONTENT_BLOCKED_CODE: &str = "content_blocked";

/// Whether a failed turn's error is its model's content safety filters
/// blocking the reply: it opens with [`CONTENT_BLOCKED_CODE`] as its code
/// (`content_blocked: Antigravity ended the turn on a provider error: …`).
/// The same words anywhere else are an agent's or a tool's.
pub(crate) fn content_blocked(error: &str) -> bool {
    error.trim_start().to_lowercase().strip_prefix(CONTENT_BLOCKED_CODE).is_some_and(|rest| rest.starts_with(':'))
}

/// Words, lowercase, of a content block that say the prompt itself was
/// blocked, not the reply to it.
const PROMPT_BLOCKED: &[&str] = &["the prompt is blocked", "the prompt was blocked"];

/// Whether a blocked turn ([`content_blocked`]) says, in its headline, that
/// its prompt was what the filters blocked (`… content safety filters: The
/// prompt is blocked due to safety.`): another sampling sends the same
/// prompt, so it never runs again by itself.
pub(super) fn prompt_blocked(error: &str) -> bool {
    let first = error.trim_start().lines().next().unwrap_or_default().to_lowercase();
    content_blocked(&first) && PROMPT_BLOCKED.iter().any(|said| first.contains(said))
}

/// Why a turn that failed with `error` runs again on Antigravity alone,
/// where no passing cause of every harness's ([`transient_resume`]) takes
/// it up first: a file its provider could not decode
/// ([`file_decode_runs_again`]) or a reply its content safety filters
/// blocked ([`content_blocked`]), never a prompt they blocked
/// ([`prompt_blocked`]). Its harness is read as there.
pub(crate) fn antigravity_runs_again(row_harness: Option<&str>, default_harness: Option<&str>, error: &str) -> Option<ResumeKind> {
    if file_decode_runs_again(row_harness, default_harness, error) {
        return Some(ResumeKind::FileDecode);
    }
    let antigravity = row_harness.or(default_harness).is_some_and(|harness| pill_proto::api::harness_id(harness) == "antigravity");
    (antigravity && content_blocked(error) && !prompt_blocked(error)).then_some(ResumeKind::ContentBlocked)
}

/// Whether a failed turn's error is a passing fault of its provider or of
/// the stream to it, one a fresh process carrying on from its history
/// most likely gets past (B69): Google's `Request contains an invalid
/// argument` (the 400 Gemini answers a streaming hiccup with as often as a
/// bad request), an internal error or a 500, 502 or 504, a stream or
/// connection cut short (`unexpected EOF`, `connection reset`, `broken
/// pipe`).
///
/// Never what a fresh process cannot change: a key, model, token or grant
/// that is invalid, a model or input not supported, an account suspended
/// or disabled, a request Gemini cannot take as written (its tools'
/// function declarations), a context or input that is too long, billing
/// or credits, permission denied, a thing not found, a turn stopped, a
/// refused sign-in
/// ([`signin_refused`], with its own run once more), or a limit
/// ([`retryable`], held and waited out instead).
///
/// Words specific to a provider's fault count wherever they are. Words an
/// agent or a tool may well write (an `internal error` or a `bad gateway`
/// in a command's output, a `broken pipe` in its stderr, a `500` in a log)
/// count only in the error's first line, the harness's own headline: Go's
/// bare `: EOF` (`Post "…": EOF`, [`bare_eof`]) among them.
///
/// An MCP server that failed to start (B97, [`mcp_init_failure`]) is read
/// by its own rule alone ([`transient_mcp_init`]): passing when its
/// transport was cut, refused or timed out, never when it is not there,
/// cannot be read or refuses the sign-in.
///
/// Google's `Requested entity was not found` ([`ENTITY_NOT_FOUND`], B96
/// follow-up 6) is a passing fault though it says `not found`, but only in
/// the harness's headline or in the reply its agent streamed
/// ([`streamed_error`]): there, the permanent words and statuses are read in
/// the rest of the error, so a `404 Not Found: Requested entity was not
/// found.` or a `model not found` beside it stays permanent. Below another
/// headline it is a tool's own 404 (a GCP client's, a gRPC `NotFound`), and
/// stays permanent.
///
/// A provider refusing the session's own history ([`poisoned_history`]:
/// Anthropic's, OpenAI's and Gemini's words for a tool call with no
/// result, a result with no call, or reasoning signed elsewhere) runs again
/// too, wherever its words are, unless a permanent word or status is there
/// as well ([`poisoned_history_refusal`]: the permanent statuses read as
/// zeron-proto's `names_status_code` reads them, so a refusal of the part
/// at `position 404` still runs again). The node's engine retires such a
/// session after two refusals in a row and carries the conversation into a
/// fresh one, so the runs again recover it without a person sending the
/// same message twice. The hub's own vetoes above (a rejected context, a
/// limit, a refused sign-in, `no_room`) still come first: there the engine
/// may retire a session the hub never runs again.
///
/// A turn the node's silence watchdog ended with nothing out of it at all
/// ([`never_answered`], bugs #55601) runs again too: the node retires the
/// wedged process, and its engine the session (Antigravity's after one such
/// silence, any other harness's after two), but neither runs the turn
/// again, so its message went unanswered until a person wrote.
pub(crate) fn transient_resume(error: &str) -> bool {
    transient_resume_kind(error).is_some()
}

/// What [`transient_resume`] runs a turn again for, or `None` when it does
/// not, read in this order: an MCP server's start ([`ResumeKind::McpInit`]),
/// the node's own Cloud Code proxy refusing a lease that lapsed there, in
/// the headline ([`crate::grant_broker::is_local_lease_expired`]:
/// [`ResumeKind::LeaseExpired`]), Pill's own relay away
/// ([`ResumeKind::GatewayRelay`]), the hub's vetoes,
/// the session's own history refused in the harness's headline
/// ([`ResumeKind::PoisonedHistory`]), a file or image the provider could
/// not decode in the harness's headline (`None`: no passing fault of the
/// provider's, whatever envelope wraps it; only Antigravity runs it again,
/// [`file_decode_runs_again`]), a turn its harness never answered
/// ([`ResumeKind::Silence`]), one whose agent process lost its session
/// ([`session_lost_in_process`]: [`ResumeKind::Provider`]), a passing fault of the provider
/// ([`ResumeKind::Provider`], or [`ResumeKind::LeaseRotated`] where its
/// headline is the node's own proxy refusing a rotated-out lease), and last a refused history said lower down
/// with nothing else passing beside it ([`ResumeKind::PoisonedHistory`]).
/// Before all of them, a context too long whose compaction failed is read by
/// why it did ([`compaction_failure`]); a reply stream answered with an HTTP
/// failure, by its status line alone ([`stream_chunk_headline`]).
pub(crate) fn transient_resume_kind(error: &str) -> Option<ResumeKind> {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return transient_resume_kind(cause),
        Some(_) => return None,
        None => {}
    }
    let error = error.to_lowercase();
    // A context the provider rejects the same way each time never runs
    // again on its own, whatever else it says ([`is_context_poison_or_refusal`]).
    if error.trim().is_empty() || is_context_poison_or_refusal(&error) {
        return None;
    }
    // Nor do files or a request pill-router refused ([`MEDIA_REFUSED`],
    // [`ROUTER_REQUEST_REFUSED`]): the same ones on a fresh process are
    // refused the same way.
    if MEDIA_REFUSED.iter().chain(ROUTER_REQUEST_REFUSED).any(|said| error.contains(said)) {
        return None;
    }
    let first = error.lines().next().unwrap_or_default();
    if mcp_init_failure(first) {
        return transient_mcp_init(&error).then_some(ResumeKind::McpInit);
    }
    // The node's own Cloud Code proxy refusing a lease that lapsed before
    // the hub's renewal reached it, said in the headline: a passing fault
    // of Pill's, whatever status it carries (an older node's `HTTP 401`,
    // which reads as permanent below). The hub drops the stale lease first,
    // so the turn run again is leased afresh. Said lower down only, the
    // headline's own cause (a limit, a refusal, a ban) is read below.
    if crate::grant_broker::is_local_lease_expired(first) {
        return Some(ResumeKind::LeaseExpired);
    }
    // Pill's own relay away for a moment (a hub disconnect or restart):
    // run again on a fresh process, never held as a limit.
    if local_gateway_relay_fault(&error) {
        return Some(ResumeKind::GatewayRelay);
    }
    if retryable(&error) || signin_refused(&error) || gateway_no_room(&error).is_some() {
        return None;
    }
    // A refusal said in the harness's own headline is the refused history,
    // whatever passing words its own envelope wraps it in on that line:
    // Gemini's `"status":"INVALID_ARGUMENT"` JSON as Pi forwards it, agy's
    // `hit an internal error and ended the turn: Agent execution error: …`,
    // Codex's `stream disconnected before completion: …`.
    if poisoned_history(first) && poisoned_history_refusal(&error) {
        return Some(ResumeKind::PoisonedHistory);
    }
    // A file or image its provider could not decode, said in the harness's
    // own headline (whatever `internal error` or `400 INVALID_ARGUMENT`
    // envelope wraps it there), is no passing fault of the provider's: no
    // outage, no account's fault. Only Antigravity's engine gets past it,
    // on a fresh session ([`file_decode_runs_again`]). Said below another
    // passing cause's headline (a `502`), it is that cause's.
    if FILE_DECODE_PHRASES.iter().any(|said| first.contains(said)) && file_decode_refusal(&error) {
        return None;
    }
    if never_answered(&error) {
        return Some(ResumeKind::Silence);
    }
    // Its cause may hold any words (`rpc error: code = Canceled`, a socket
    // `not found`) and none is this turn's: only our process died. A stop
    // asked for never gets here.
    if connection_lost(first) {
        return Some(ResumeKind::Provider);
    }
    if prompt_session_missing(first) {
        let rest = MISSING_SESSION_SAID.iter().fold(error.clone(), |rest, said| rest.replace(said, " "));
        return (!permanent(&rest)).then_some(ResumeKind::Provider);
    }
    if passing_provider_fault(&error, first) {
        // The node's own proxy refusing a rotated-out lease is worded as a
        // passing `502`; read last, so every veto above holds for it too.
        return Some(if crate::grant_broker::is_local_lease_rotated(first) { ResumeKind::LeaseRotated } else { ResumeKind::Provider });
    }
    poisoned_history_refusal(&error).then_some(ResumeKind::PoisonedHistory)
}

/// How agy's reply opens, lowercase, when it lost the connection to its
/// harness process and could not rebuild it; the error follows.
/// zeron-proto's `CONNECTION_LOST_SAID` is the same.
pub(super) const CONNECTION_LOST_SAID: &str = "agent connection was lost and could not be re-established:";

/// How agy's reply opens, lowercase, when its harness process died under a
/// prompt already sent. zeron-proto's `HARNESS_EXIT_SAID` is the same.
pub(super) const HARNESS_EXIT_SAID: &str = "agent execution error: harness process exited ";

/// How agy's refusal of a prompt reads, lowercase, from its JSON on, when the
/// new harness process it starts for a changed model did not come up.
/// zeron-proto's `REBUILD_REFUSED_SAID` is the same.
pub(super) const REBUILD_REFUSED_SAID: &str = "{\"details\":\"failed to rebuild agent:";

/// Whether `error` says, in its headline, that agy's harness process was lost
/// under the turn. zeron-proto's `is_connection_lost_error`, token for token.
pub(super) fn connection_lost(error: &str) -> bool {
    let headline = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    if let Some(said) = headline.strip_prefix(PROMPT_REFUSED_SAID) {
        return said.contains(REBUILD_REFUSED_SAID);
    }
    headline
        .split_once(" ended the turn on a provider error: ")
        .is_some_and(|(_, said)| said.starts_with(CONNECTION_LOST_SAID) || said.starts_with(HARNESS_EXIT_SAID))
}

/// How the error of a `session/prompt` an ACP agent refused opens,
/// lowercase. zeron-proto's `PROMPT_REFUSED_SAID` is the same.
pub(super) const PROMPT_REFUSED_SAID: &str = "harness protocol error: session/prompt: ";

/// An agent's words, lowercase, for a session its process does not have.
/// zeron-proto's `MISSING_SESSION_SAID` holds the same ones. They hold the
/// permanent `not found`, so they are read here first, in this one place.
pub(super) const MISSING_SESSION_SAID: &[&str] = &["session not found", "no such session", "unknown session id", "unknown session:"];

/// Whether `error` is a live agent process refusing the prompt because it no
/// longer has the session, in its headline. zeron-proto's
/// `is_prompt_session_missing_error`, token for token.
pub(super) fn prompt_session_missing(error: &str) -> bool {
    let headline = error.lines().next().unwrap_or_default().to_ascii_lowercase();
    let Some(said) = headline.strip_prefix(PROMPT_REFUSED_SAID) else { return false };
    !said.contains("mcp")
        && MISSING_SESSION_SAID.iter().any(|missing| {
            said.match_indices(missing).any(|(at, _)| at == 0 || said[..at].ends_with('"') || said[..at].ends_with(": "))
        })
}

/// Whether a turn's error says, in its headline, that its agent process lost
/// the session under it: agy's harness process gone, before the prompt ran or
/// as it did ([`connection_lost`]), or the prompt
/// refused for a session the process no longer has
/// ([`prompt_session_missing`]). The process is gone with it, and the node's
/// engine takes the conversation up in a fresh one, so the turn runs again
/// with its message. The process's own fault: never an outage of its
/// provider ([`outage_stop`]).
pub(super) fn session_lost_in_process(error: &str) -> bool {
    prompt_session_missing(error) || connection_lost(error)
}

/// Whether `error` (lowercase, `first` its first line) is a passing fault
/// of its provider or of the stream to it ([`transient_resume`]): its words
/// with nothing permanent beside them.
fn passing_provider_fault(error: &str, first: &str) -> bool {
    // Google's passing 404 as agy streams it (B96 follow-up 6) holds the
    // permanent `not found` itself: where it is the harness's own words,
    // read the rest of the error without it.
    let entity_in_headline =
        first.contains(ENTITY_NOT_FOUND) || streamed_error(error).is_some_and(|said| said.contains(ENTITY_NOT_FOUND));
    let is_permanent = if entity_in_headline { permanent(&error.replace(ENTITY_NOT_FOUND, " ")) } else { permanent(error) };
    if is_permanent {
        return false;
    }
    // A provider's own words for a fault of its own, wherever they are.
    const SAID: &[&str] = &[
        "request contains an invalid argument",
        "server_error",
        "upstream connect error",
        "unexpected end of stream",
        "stream ended unexpectedly",
        "stream disconnected",
        "incomplete chunked",
        "error decoding response body",
        // Claude Code's, of a reply's stream cut under it.
        "connection lost mid-response",
    ];
    // Words common enough in what an agent or a tool writes: only in the
    // harness's own headline.
    const LEADING: &[&str] = &[
        ENTITY_NOT_FOUND,
        "internal server error",
        "internal error",
        "internal_error",
        "bad gateway",
        "gateway timeout",
        "gateway time-out",
        "invalid_argument",
        "unexpected eof",
        "connection reset",
        "econnreset",
        "connection closed",
        "connection aborted",
        "connection lost",
        "econnaborted",
        "broken pipe",
        "epipe",
        "socket hang up",
        "premature close",
        "deadline exceeded",
        "deadline_exceeded",
        "timed out",
        "etimedout",
        "i/o timeout",
    ];
    SAID.iter().any(|said| error.contains(said))
        || LEADING.iter().any(|said| first.contains(said))
        || entity_in_headline
        || bare_eof(first)
        || ["500", "502", "504"].iter().any(|code| status_code(first, code))
}

/// Providers' words, lowercase, for a `400` that refuses the session's own
/// history rather than the request: a tool call with no result, a result
/// with no call, or reasoning signed by another model or account
/// ([`poisoned_history`]). zeron-proto's `POISONED_HISTORY_SAID` holds the
/// same ones, in the same order: its engine retires a session that meets
/// one twice in a row. Pinned both ways, by `the_hubs_words_are_zeron_protos`
/// here and its `the_poisoned_history_words_match_the_hubs`.
pub(super) const POISONED_HISTORY: &[&str] = &[
    // Anthropic Messages.
    "ids were found without `tool_result`",
    "ids were found without tool_result",
    "unexpected `tool_use_id`",
    "unexpected tool_use_id",
    "must have a corresponding `tool_use`",
    "must have a corresponding tool_use",
    "invalid `signature` in `thinking`",
    "invalid signature in thinking",
    "blocks in the latest assistant message cannot be modified",
    "must start with a thinking block",
    "`tool_use` ids must be unique",
    "tool_use ids must be unique",
    "all messages must have non-empty content",
    // OpenAI Chat Completions and Responses.
    "must be followed by tool messages responding to each",
    "must be a response to a preceeding message with 'tool_calls'",
    "must be a response to a preceding message with 'tool_calls'",
    "no tool call found for function call output",
    "no tool output found for function call",
    "invalid_encrypted_content",
    "encrypted content could not be",
    "without its required 'reasoning' item",
    "without its required following item",
    // Gemini and Vertex.
    "missing a thought_signature",
    "missing a `thought_signature`",
    "number of function response parts",
    "corrupted thought signature",
    "invalid thought signature",
    // Pi and OpenAI-compatible gateways.
    "invalid assistant tool calls",
    // Muse Code's own `reasoningReplayRefused` error kind.
    "refused to replay this session's earlier reasoning",
];

/// Whether an error (lowercase) is a provider refusing the session's own
/// history ([`POISONED_HISTORY`]), wherever its words are. Read alone: the
/// permanent words and statuses that rule it out are [`transient_resume`]'s.
pub(crate) fn poisoned_history(lower: &str) -> bool {
    POISONED_HISTORY.iter().any(|said| lower.contains(said))
}

/// Whether an error (lowercase) is a refused history ([`poisoned_history`])
/// with nothing permanent beside it, exactly as zeron-proto's
/// `is_poisoned_session_error_for` rules one out: one of [`PERMANENT`]'s
/// words, or one of [`PERMANENT_STATUSES`] as a word of its own and not a
/// place in the request ([`request_status_code`]). So the hub runs a turn
/// again on what the node's engine retires a session for, and on nothing
/// it never retires.
pub(super) fn poisoned_history_refusal(lower: &str) -> bool {
    poisoned_history(lower)
        && !PERMANENT.iter().any(|said| lower.contains(said))
        && !PERMANENT_STATUSES.iter().any(|code| request_status_code(lower, code))
}

/// What no fresh process changes ([`transient_resume`]), lowercase. A
/// context that is too long, in words for a context window only: Go's
/// `context deadline exceeded` is a timeout, and passes. zeron-proto's
/// `INVALID_ARGUMENT_PERMANENT` holds the same ones, pinned by its
/// `the_permanent_words_match_the_hubs`.
pub(super) const PERMANENT: &[&str] = &[
    "api key",
    "api_key",
    "x-api-key",
    "invalid model",
    "invalid_model",
    "unknown model",
    "model not found",
    "invalid token",
    "invalid_token",
    "invalid grant",
    "invalid_grant",
    "invalid json payload",
    "unknown name",
    "generatecontentrequest.",
    "function_declarations",
    "not supported",
    "unsupported",
    "suspended",
    "disabled",
    "deactivated",
    "context window",
    "context_window",
    "context length",
    "context_length",
    "maximum context",
    "exceeds the maximum",
    "too long",
    "too large",
    "too many tokens",
    "billing",
    "credit",
    "insufficient_quota",
    "payment",
    "permission denied",
    "permission_denied",
    "forbidden",
    "unauthorized",
    "unauthenticated",
    "not found",
    "not_found",
    // A stop asked for: a turn that ends stopped never gets here, but
    // its calls may fail first with these words.
    "was stopped",
    "stopped by",
    "cancelled",
    "canceled",
    "interrupted by the user",
    "sign in",
    "signing in",
    "safety",
    "content policy",
    "plan model not specified",
    "failed to construct executor",
    "ignoring admin settings",
    "invalid admin settings",
    "agent does not advertise requested model",
];

/// Whether an error (lowercase) names what no fresh process changes: one of
/// [`PERMANENT`]'s words, or a 401, 402, 403, 404 or 413 as a word of its
/// own ([`PERMANENT_STATUSES`]).
pub(super) fn permanent(error: &str) -> bool {
    PERMANENT.iter().any(|said| error.contains(said)) || PERMANENT_STATUSES.iter().any(|code| status_code(error, code))
}

/// HTTP statuses no fresh process changes, as a word of their own
/// ([`status_code`]). zeron-proto's `INVALID_ARGUMENT_PERMANENT_STATUSES`
/// holds the same ones.
pub(super) const PERMANENT_STATUSES: &[&str] = &["401", "402", "403", "404", "413"];

/// Words that make an MCP server's failure to start one no fresh process
/// changes, lowercase: a binary or file that is not there, a configuration
/// that cannot be read (B97), or Pill's own proxy refusing the server for
/// good (its words in `mcp_proxy`). zeron-proto's `MCP_INIT_PERMANENT` holds the
/// same ones, pinned by its `the_mcp_init_words_match_the_hubs`.
pub(super) const MCP_INIT_PERMANENT: &[&str] = &[
    "executable file not found",
    "no such file or directory",
    "command not found",
    "enoent",
    "invalid config",
    "invalid url",
    "malformed",
    "parse error",
    "missing required",
    "missing env",
    "this integration is signed out",
    "sign-in expired",
    "not this thread's to use",
    "not given to this thread's turn",
    "does not run at this place",
    "machine is offline",
    "cannot hold a server",
    "update that machine's pill.dev",
    "rejected this token",
    "asked for something pill does not give it",
    "elicitation is answered by the owner",
];

/// A passing cause of an MCP server's failure to start, lowercase,
/// wherever it is in the error (B97). zeron-proto's `MCP_INIT_TRANSIENT`
/// holds the same ones.
pub(super) const MCP_INIT_TRANSIENT: &[&str] = &[
    "unexpected eof",
    "connection reset",
    "econnreset",
    "connection refused",
    "econnrefused",
    "connection closed",
    "connection aborted",
    "econnaborted",
    "broken pipe",
    "epipe",
    "socket hang up",
    "premature close",
    "deadline exceeded",
    "deadline_exceeded",
    "timed out",
    "etimedout",
    "i/o timeout",
    "tls handshake timeout",
    "too many open files",
    "emfile",
    "bad gateway",
    "service unavailable",
    "gateway timeout",
    "gateway time-out",
    "server_error",
    "session ended before it answered",
    // The `initialize` call's context cut (redpill.26), its transport
    // refusing the call, or the client's connection to it dropped.
    "context canceled",
    "context cancelled",
    "rejected by transport",
    "client connection lost",
    // Pill's own proxy to the server away or busy for a moment (`pill-node`'s
    // and this crate's `mcp_proxy`), its machine gone mid-call, or a profile
    // being signed out (`pill-node`'s `mcp_host`).
    "the hub cannot be reached now",
    "this mcp server took too long to answer",
    "this mcp server's machine is busy",
    "this mcp server's session ended",
    "this mcp server gave no answer",
    "too many mcp calls are under way",
    "this hosted mcp server could not be reached",
    "this mcp server's machine went away",
    "the hub could not check this call just now",
    "this integration's profile is being signed out",
];

/// A cut `initialize` context ([`MCP_INIT_TRANSIENT`]): a passing cause of
/// an MCP server's failure to start, never the stop asked for that
/// [`PERMANENT`]'s `canceled` and `cancelled` stand for. zeron-proto's
/// `MCP_INIT_CONTEXT_CUT` holds the same ones.
pub(super) const MCP_INIT_CONTEXT_CUT: &[&str] = &["context canceled", "context cancelled"];

/// Pill's own words for an MCP server that did not answer in time
/// ([`MCP_INIT_TRANSIENT`]), whose `too long` is never the overlong context
/// [`PERMANENT`]'s stands for. zeron-proto's `MCP_INIT_NO_ANSWER` is the same.
pub(super) const MCP_INIT_NO_ANSWER: &str = "this mcp server took too long to answer";

/// Whether an error (lowercase) says an MCP server failed to start:
/// Antigravity's `The MCP server '<name>' failed to initialize: …`, or
/// `MCP load failed for …` (B97).
pub(crate) fn mcp_init_failure(error: &str) -> bool {
    (error.contains("mcp server") && error.contains("failed to initialize")) || error.contains("mcp load failed")
}

/// HTTP statuses that, as a word of their own ([`status_code`]), are a
/// passing cause of an MCP server's failure to start (B97). zeron-proto's
/// `MCP_INIT_TRANSIENT_STATUSES` holds the same ones.
pub(super) const MCP_INIT_TRANSIENT_STATUSES: &[&str] = &["500", "502", "503", "504"];

/// Whether an error (lowercase) holds Go's bare `: EOF` (`net/http`'s
/// `Post "…": EOF`, `read: EOF`) as a word of its own: `: eof` at the end,
/// before a full stop, comma, semicolon, closing bracket, quote or line
/// break, or before spaces and then no letter (`: eof (closed)`). Never a
/// longer word (`: eof_marker`, `: eof-marker`, `: eofs`), nor words going
/// on after it, as serde's `: EOF while parsing a value` does (a file cut
/// short, which no fresh process changes). The same rule as zeron-proto's
/// `names_bare_eof`.
pub(super) fn bare_eof(error: &str) -> bool {
    const SAID: &str = ": eof";
    let bytes = error.as_bytes();
    let mut from = 0;
    while let Some(found) = error[from..].find(SAID) {
        let end = from + found + SAID.len();
        from = end;
        let bare = match bytes.get(end) {
            None => true,
            Some(b'.' | b',' | b';' | b')' | b']' | b'}' | b'"' | b'\'' | b'\n' | b'\r') => true,
            Some(b' ' | b'\t') => !bytes[end..].iter().find(|b| !matches!(b, b' ' | b'\t')).is_some_and(u8::is_ascii_alphabetic),
            Some(_) => false,
        };
        if bare {
            return true;
        }
    }
    false
}

/// An error (lowercase) with what its user named blanked to `_`, so no word
/// in it is read as a cause (B97): the MCP server's name in
/// `the mcp server '<name>' failed to initialize` and after
/// `mcp load failed for ` (up to a `:` or a space), and every `http://`,
/// `https://`, `ws://` or `wss://` address. A quoted address is blanked to
/// its closing quote, the quotes kept (`post "_": eof`); one unquoted to a
/// space, a quote, `)`, `>` or `: `, so what follows it (`: eof`,
/// `: connection reset`) stays. The same as zeron-proto's `mask_mcp_names`.
pub(super) fn mask_mcp_names(error: &str) -> String {
    const SERVER: &str = "the mcp server '";
    const LOAD_FAILED: &str = "mcp load failed for ";
    // The quoted name agy writes.
    let mut out = String::with_capacity(error.len());
    let mut rest = error;
    while let Some(at) = rest.find(SERVER) {
        let from = at + SERVER.len();
        out.push_str(&rest[..from]);
        let tail = &rest[from..];
        match tail.find('\'') {
            Some(end) if end > 0 && !tail[..end].contains('\n') && tail[end..].starts_with("' failed to initialize") => {
                out.push('_');
                rest = &tail[end..];
            }
            _ => rest = tail,
        }
    }
    out.push_str(rest);
    // The SDK's own words for it.
    let error = std::mem::take(&mut out);
    let mut rest = error.as_str();
    while let Some(at) = rest.find(LOAD_FAILED) {
        let from = at + LOAD_FAILED.len();
        out.push_str(&rest[..from]);
        let tail = &rest[from..];
        let end = tail.find(|c: char| c == ':' || c.is_whitespace()).unwrap_or(tail.len());
        if end > 0 {
            out.push('_');
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    // Addresses.
    let error = std::mem::take(&mut out);
    let mut rest = error.as_str();
    while let Some(at) = rest.find("://") {
        let start = at - rest[..at].bytes().rev().take_while(u8::is_ascii_alphabetic).count();
        if !matches!(&rest[start..at], "http" | "https" | "ws" | "wss") {
            out.push_str(&rest[..at + 3]);
            rest = &rest[at + 3..];
            continue;
        }
        out.push_str(&rest[..start]);
        let address = &rest[start..];
        let quote = rest[..start].bytes().last().filter(|b| matches!(b, b'"' | b'\''));
        let end = quote
            .and_then(|q| address.find(char::from(q)))
            .filter(|end| !address[..*end].contains('\n'))
            .unwrap_or_else(|| unquoted_address_end(address));
        out.push('_');
        rest = &address[end..];
    }
    out.push_str(rest);
    out
}

/// Where an unquoted address in an error ends: a space, a quote, `)`, `>`
/// or `: ` (Go's `Get <url>: …`), else the end.
pub(super) fn unquoted_address_end(address: &str) -> usize {
    let bytes = address.as_bytes();
    bytes
        .iter()
        .enumerate()
        .find(|(at, b)| b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b')' | b'>') || (**b == b':' && bytes.get(at + 1) == Some(&b' ')))
        .map_or(bytes.len(), |(at, _)| at)
}

/// Whether an error (lowercase) is an MCP server that failed to start for
/// a passing reason (B97): one, in its headline (its first line, never what
/// an agent or a tool wrote after it; [`mcp_init_failure`]), with nothing that
/// makes it permanent ([`permanent`], [`MCP_INIT_PERMANENT`]) and a passing
/// cause: its transport cut, refused or timed out ([`bare_eof`],
/// [`MCP_INIT_TRANSIENT`]), its `initialize` context cut
/// ([`MCP_INIT_CONTEXT_CUT`]) or a passing status
/// ([`MCP_INIT_TRANSIENT_STATUSES`]), each read with the server's name and
/// address blanked ([`mask_mcp_names`]). The same rule as zeron-proto's
/// `is_transient_mcp_init_error`, which the ACP harness and the engine read
/// it by.
pub(super) fn transient_mcp_init(error: &str) -> bool {
    if !mcp_init_failure(error.lines().next().unwrap_or_default()) {
        return false;
    }
    let error = mask_mcp_names(error);
    // A cut `initialize` context is no stop asked for, nor a server slow to
    // answer a context too long: neither is read as a permanent word.
    let uncut = MCP_INIT_CONTEXT_CUT.iter().chain([&MCP_INIT_NO_ANSWER]).fold(error.clone(), |error, cut| error.replace(cut, " "));
    !permanent(&uncut)
        && !MCP_INIT_PERMANENT.iter().any(|said| uncut.contains(said))
        && (bare_eof(&error) || MCP_INIT_TRANSIENT.iter().any(|said| error.contains(said)) || MCP_INIT_TRANSIENT_STATUSES.iter().any(|code| status_code(&error, code)))
}

/// The Pill node's loopback proxy's (`pill-node`'s `gateway_proxy`) words for
/// a hub gateway it cannot pass a request to now. Lowercase.
pub(super) const RELAY_PROXY_AWAY: &[&str] = &[
    "no hub gateway is set for this node",
    "the gateway proxy is stopping",
    "the hub's gateway could not be reached",
    "the request to the hub's gateway failed",
    "the hub's gateway answer was cut",
];

/// A sandbox's gateway tunnel's (`pill-node`'s `gateway_tunnel`) words for a
/// hub it cannot carry a request to now. Lowercase. Never a tunnel full
/// for a moment ([`RELAY_TUNNEL_FULL`]): that is load, not a disconnect.
/// The last two are the hub's end of the tunnel's, of a request whose body
/// did not reach it whole.
pub(super) const RELAY_TUNNEL_AWAY: &[&str] = &[
    "the sandbox is not connected to its hub",
    "the sandbox's connection to its hub dropped",
    "the gateway tunnel is stopping",
    pill_proto::sandbox_tunnel::BODY_STALLED,
    pill_proto::sandbox_tunnel::BODY_CUT,
];

/// `pill-gateway`'s words, beside `pill.dev gateway`, for a request it gave
/// up waiting for the rest of: a `400` `bad_request`, though nothing is wrong
/// with the request ([`gateway_arrival_timeout`]). Lowercase.
pub(super) const GATEWAY_ARRIVAL_TIMEOUT: &str = "the request did not arrive within";

/// Whether an error (lowercase, any escaping taken out; `first` its first
/// line) is `pill-gateway` giving a request up because it stopped coming on
/// its way there: a relay that stalled, before any provider was asked. Read
/// in two places:
///
/// - the headline, wherever in it `pill.dev gateway` and the words stand: one
///   whose own JSON quotes them is taken for the gateway's too;
/// - the JSON a headline that names no cause of its own ([`BARE_REFUSAL`])
///   opens, printed over several lines ([`headline_json`]): its error's
///   message, beside the gateway's `"origin":"gateway"`.
///
/// Nothing else below the headline counts: not what follows that JSON, nor
/// any JSON under a headline that opens none (`API Error: 400 Bad Request`),
/// which a provider's refusal, an agent or a tool may merely quote.
fn gateway_arrival_timeout(flat: &str, first: &str) -> bool {
    if first.contains("pill.dev gateway") && first.contains(GATEWAY_ARRIVAL_TIMEOUT) {
        return true;
    }
    let bare = first.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).all(|word| BARE_REFUSAL.contains(&word));
    let Some(answer) = headline_json(flat).filter(|_| bare) else { return false };
    let error = answer.get("error").unwrap_or(&answer);
    let is_its_message = error
        .get("message")
        .and_then(serde_json::Value::as_str)
        .and_then(|said| said.strip_prefix("pill.dev gateway: "))
        .is_some_and(|said| said.starts_with(GATEWAY_ARRIVAL_TIMEOUT));
    // Gemini's shape keeps the origin in its `details`.
    is_its_message && [error.get("origin"), error.pointer("/details/0/origin")].into_iter().flatten().any(|origin| origin == "gateway")
}

/// The JSON an error's headline opens as its own body: from the first `{` on
/// that line, or on the line below one that ends on a colon. Only the first
/// value there, whole; `None` where it is cut short.
fn headline_json(error: &str) -> Option<serde_json::Value> {
    let (headline, below) = error.split_once('\n').unwrap_or((error, ""));
    let body = match headline.find('{') {
        Some(at) => &error[at..],
        None if headline.trim_end().ends_with(':') => below.trim_start(),
        None => return None,
    };
    serde_json::Deserializer::from_str(body).into_iter().next()?.ok().filter(serde_json::Value::is_object)
}

/// The words of a headline that says only that a request was refused with a
/// `400` (`API Error: 400 {`, `unexpected status 400 Bad Request:`), and
/// nothing of why. Lowercase.
const BARE_REFUSAL: &[&str] = &["api", "error", "http", "unexpected", "status", "code", "400", "bad", "request"];

/// `pill-gateway`'s words for the hub away (`hub_away`) or itself stopping
/// (`stopping`), read only beside `pill.dev gateway`. Lowercase, JSON with
/// any escaping taken out.
pub(super) const RELAY_GATEWAY_AWAY: &[&str] = &[
    "the hub cannot be asked now",
    "the hub cannot be told now",
    "the gateway is stopping",
    "\"type\":\"hub_away\"",
    "\"type\": \"hub_away\"",
    "\"type\":\"stopping\"",
    "\"type\": \"stopping\"",
    "\"code\":\"hub_away\"",
    "\"code\": \"hub_away\"",
    "\"code\":\"stopping\"",
    "\"code\": \"stopping\"",
];

/// The structured types of the node's own relay refusals. Lowercase, JSON
/// with any escaping taken out.
pub(super) const RELAY_TYPES: &[&str] = &[
    "\"type\":\"gateway_proxy\"",
    "\"type\": \"gateway_proxy\"",
    "\"type\":\"gateway_tunnel\"",
    "\"type\": \"gateway_tunnel\"",
];

/// A gateway tunnel full for a moment (`more than N gateway requests in
/// flight`), on the node or the hub: local load, not a disconnect. Held and
/// backed off ([`retryable`]), never run again at once on a fresh process,
/// which would add to the load. Lowercase.
pub(super) const RELAY_TUNNEL_FULL: &str = "gateway requests in flight";

/// Words for an account's limit that, in the error's first line, make it a
/// limit whatever relay words a tool's output below it holds. Never
/// `overloaded`: a gateway's 503 from before is typed `overloaded_error` in
/// its headline. Lowercase.
pub(super) const LIMIT_FIRST_LINE: &[&str] = &[
    "rate limit",
    "rate-limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "quota",
    "usage limit",
    "usage_limit",
    "limit reached",
    "limit exceeded",
    "resource_exhausted",
    "resource exhausted",
];

/// Client-error statuses that, in the error's first line, make a relay's
/// refusal one of the request itself (a bad path or method, a body too
/// large): never run again for it.
pub(super) const RELAY_REFUSED_STATUSES: &[&str] = &["400", "401", "402", "403", "404", "405", "413", "422"];

/// Whether a failed turn's error is Pill's own relay to the hub's gateway
/// away for a moment, not the provider: the node's loopback proxy or a
/// sandbox's tunnel with no hub (or its connection dropped, or stopping, or
/// a request's body stalled or cut on its way), or `pill-gateway` with the
/// hub away (`hub_away`), stopping, or giving up on the rest of a request
/// ([`gateway_arrival_timeout`]). Read by its words, whatever status it
/// carries: `502` now, or `503` from a node or a gateway from before (a
/// rolling upgrade).
/// Claude Code reads a run of these as "Repeated 529 Overloaded errors",
/// and they are no limit nor overload of the provider's: such a turn runs
/// again on a fresh process at once ([`transient_resume`]), never held as a
/// limit ([`retryable`]) nor watched for one ([`limit_stop`]).
///
/// Never a context rejected ([`is_context_poison_or_refusal`]), the
/// gateway's `no_room` ([`gateway_no_room`], read as it always was), a
/// relay's refusal of the request itself (a `4xx` in the first line: a bad
/// path or method, a body too large; but for the gateway's `400` of a request
/// that did not arrive in time), a limit or an overload in the first
/// line (a `429` or `529`, [`LIMIT_FIRST_LINE`]) whatever relay words a
/// tool's output below it holds, or a tunnel full for a moment
/// ([`RELAY_TUNNEL_FULL`]: load, held and backed off). Claude Code's `check your inference
/// gateway (127.0.0.1:…)` alone is none either: it says that of a real
/// provider 529 too.
pub(super) fn local_gateway_relay_fault(error: &str) -> bool {
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return local_gateway_relay_fault(cause),
        Some(_) => return false,
        None => {}
    }
    let lower = error.to_lowercase();
    if lower.trim().is_empty() || is_context_poison_or_refusal(&lower) || gateway_no_room(&lower).is_some() {
        return false;
    }
    let first = lower.lines().next().unwrap_or_default();
    // JSON a harness quoted inside a string of its own (`\"type\":…`).
    let flat = lower.replace('\\', "");
    let late = gateway_arrival_timeout(&flat, first);
    // The gateway says a request that did not arrive is a `400`: that status
    // alone is let by, and only for it.
    if RELAY_REFUSED_STATUSES.iter().any(|code| status_code(first, code) && !(late && *code == "400")) {
        return false;
    }
    // A limit or an overload in the harness's own headline is that, whatever
    // relay words a tool's output below it holds.
    if ["429", "529"].iter().any(|code| status_code(first, code)) || LIMIT_FIRST_LINE.iter().any(|said| first.contains(said)) {
        return false;
    }
    if flat.contains(RELAY_TUNNEL_FULL) {
        return false;
    }
    if late {
        return true;
    }
    let said = |words: &[&str]| words.iter().any(|w| flat.contains(w));
    if said(RELAY_PROXY_AWAY) || said(RELAY_TUNNEL_AWAY) {
        return true;
    }
    if flat.contains("pill.dev gateway") && said(RELAY_GATEWAY_AWAY) {
        return true;
    }
    said(RELAY_TYPES) && (status_code(first, "502") || status_code(first, "503"))
}

/// Whether a failed turn's error says the provider rejected the context
/// itself, the same way each time it is sent: an empty completion from
/// every upstream target (the router's `upstream returned an empty
/// completion on 2 targets; not trying further targets`), or a policy
/// refusal (the harness's "upstream policy refusal", Claude Code's own
/// "…'s safeguards flagged this message …" notice, a content filter,
/// Antigravity's blocked reply, [`content_blocked`]).
/// Sending the same context again gets the same answer, so such a turn is
/// never held ([`retryable`]) nor run again by itself ([`transient_resume`]),
/// but for Antigravity's blocked reply (never a blocked prompt), once
/// ([`antigravity_runs_again`]);
/// its error says how to get past it instead ([`ContextRejections`]).
///
/// The router's words are its own and count wherever they are. Refusal
/// words an agent or a tool may well write (a quoted policy notice in a
/// command's output, a thread discussing refusals) count only in the
/// error's first line, the harness's own headline.
pub(super) fn is_context_poison_or_refusal(error: &str) -> bool {
    const ROUTER: &[&str] = &["empty completion on", "upstream returned an empty completion", "not trying further targets"];
    const LEADING: &[&str] = &[
        "policy refusal",
        "stop_reason: refusal",
        "stop_reason\":\"refusal\"",
        "stop_reason=refusal",
        "content filtering policy",
        "blocked by content filtering",
        "violate our usage policy",
        "violates our usage policy",
        // Claude Code 2.1.319's refusal notices.
        "safeguards flagged this message",
        // Claude Code 2.1.351's, which it says of a stopped response and of
        // a session it moves to a fallback model.
        "safeguards flagged this session",
        "safeguards stopped the response",
        "can't respond to this message with",
        "can't respond to your last message with",
        "can't help with this. start a new session",
    ];
    let error = error.to_lowercase().replace('\u{2019}', "'");
    // Its first line past any blank ones, as `content_blocked` reads it.
    let first = error.trim_start().lines().next().unwrap_or_default();
    content_blocked(first) || ROUTER.iter().any(|said| error.contains(said)) || LEADING.iter().any(|said| first.contains(said))
}

/// What a thread's first rejected context is told, after its error.
pub(super) const CONTEXT_REJECTED_HINT: &str = "This context was rejected upstream (often triggered by quoted tool output or text hitting a content filter). Try omitting the offending output, switching models, or starting a fresh thread; /compact may also help, though summarizing can hit the same filter.";

/// What a thread's rejected context is told, after its error, the
/// `attempt`th time in a row (from the 2nd on).
pub(super) fn context_rejected_again(attempt: u32) -> String {
    format!("Repeated rejection on the same context (attempt {attempt}) — retrying as-is will keep failing. Omit the offending output, switch models, or start a fresh thread; /compact may clear it, though summarizing can hit the same filter.")
}

/// A rejected context's error with how to get past it after it: the hint
/// for a first rejection, the stronger one for a repeat. An error that
/// already says either is left as it is.
pub(super) fn with_rejection_guidance(error: &str, attempt: u32) -> String {
    if error.contains("This context was rejected upstream") || error.contains("Repeated rejection on the same context") {
        return error.to_owned();
    }
    let guidance = if attempt <= 1 { CONTEXT_REJECTED_HINT.to_owned() } else { context_rejected_again(attempt) };
    let error = error.trim_end();
    if error.is_empty() {
        guidance
    } else {
        format!("{error} {guidance}")
    }
}

/// How many turns of each thread in a row failed on a rejected context
/// ([`is_context_poison_or_refusal`]), with the thread's last compaction
/// when the last one failed, and the piece that ended it. A turn that
/// completes, a compaction since, or the thread archived or removed starts
/// the count again. In memory only.
#[derive(Debug, Default)]
pub(crate) struct ContextRejections(pub(super) HashMap<ThreadId, RejectedRun>);

/// A thread's rejected contexts in a row ([`ContextRejections`]).
#[derive(Clone, Copy, Debug)]
pub(super) struct RejectedRun {
    pub(super) hits: u32,
    pub(super) compacted_seq: u64,
    /// The piece that ended the last turn counted: an end at or below it
    /// is one its node sent again, never counted twice (as B69's
    /// [`KeptResume`]).
    pub(super) seq: u64,
}

impl ContextRejections {
    /// A turn of `thread` ended at piece `seq`: its error with how to get
    /// past it, when it failed on a rejected context, counted.
    /// `compacted_seq` is the thread's last compaction. A completed turn
    /// clears the count; any other end leaves it. An end at or below the
    /// last one counted is a replay: it is told the same, and counts
    /// nothing.
    pub(crate) fn turn_ended(&mut self, thread: &ThreadId, seq: u64, outcome: TurnOutcome, stopped: bool, compacted_seq: u64, error: Option<String>) -> Option<String> {
        let last = self.0.get(thread).copied();
        let replay = last.is_some_and(|last| seq <= last.seq);
        if outcome == TurnOutcome::Completed {
            if !replay {
                self.0.remove(thread);
            }
            return error;
        }
        let error = error?;
        if outcome != TurnOutcome::Failed || stopped || !is_context_poison_or_refusal(&error) {
            return Some(error);
        }
        let hits = match last {
            Some(last) if replay => last.hits,
            Some(last) if last.compacted_seq == compacted_seq => last.hits.saturating_add(1),
            _ => 1,
        };
        if !replay {
            self.0.insert(thread.clone(), RejectedRun { hits, compacted_seq, seq });
        }
        Some(with_rejection_guidance(&error, hits))
    }

    /// The thread is archived or removed: its count is over.
    pub(crate) fn forget(&mut self, thread: &ThreadId) {
        self.0.remove(thread);
    }
}

/// Whether `error` names the HTTP status `code` as a word of its own,
/// exactly as zeron-proto's `names_status_code` reads it: as
/// [`status_code`], but never as a place in the request (`position 404`,
/// `index 413`, `contents[401]`, `[404]`), as Gemini's refusals name the
/// part they refused, and with no `key=` rule of the hub's own. Read only
/// for the permanent statuses beside a refused history
/// ([`poisoned_history_refusal`]), where the hub must rule out exactly what
/// the engine does. Its body is proto's, token for token: pinned by
/// `the_hubs_request_status_is_zeron_protos`.
pub(super) fn request_status_code(error: &str, code: &str) -> bool {
    let bytes = error.as_bytes();
    let mut from = 0;
    while let Some(found) = error[from..].find(code) {
        let at = from + found;
        let end = at + code.len();
        from = at + 1;
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(end).copied();
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b == b'/';
        if before.is_some_and(word) || after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        if before == Some(b':') && at >= 2 && bytes[at - 2].is_ascii_alphanumeric() {
            continue;
        }
        let lead = error[..at].trim_end();
        if lead.ends_with("line") || lead.ends_with("position") || lead.ends_with("index") {
            continue;
        }
        if before == Some(b'[') && (after == Some(b']') || (at >= 2 && (bytes[at - 2].is_ascii_alphanumeric() || bytes[at - 2] == b'_'))) {
            continue;
        }
        return true;
    }
    false
}

/// Whether an error names an HTTP status code as a word of its own: `429`,
/// `HTTP 429`, `status=429`, `(529)`. Not inside a longer number or a
/// name (`req_8a429f`, `14290`), and not as a line number (`line 503`,
/// `main.rs:503`).
pub(crate) fn status_code(error: &str, code: &str) -> bool {
    status_code_at(error, code).is_some()
}

/// Where an error first names an HTTP status code as a word of its own, in
/// bytes, as [`status_code`] reads one.
fn status_code_at(error: &str, code: &str) -> Option<usize> {
    status_codes_at(error, code).next()
}

/// Everywhere an error names an HTTP status code as a word of its own, in
/// bytes, as [`status_code`] reads one.
fn status_codes_at<'a>(error: &'a str, code: &'a str) -> impl Iterator<Item = usize> + 'a {
    let bytes = error.as_bytes();
    error.match_indices(code).map(|(at, _)| at).filter(move |&at| {
        let before = at.checked_sub(1).map(|i| bytes[i]);
        let after = bytes.get(at + code.len()).copied();
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.' || b == b'/';
        if before.is_some_and(word) || after.is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return false;
        }
        // `path.rs:503` and `line 503` are places in code, not statuses.
        if before == Some(b':') && at >= 2 && bytes[at - 2].is_ascii_alphanumeric() {
            return false;
        }
        if error[..at].trim_end().ends_with("line") {
            return false;
        }
        // `key=503` is a status only when its key names one (`status=503`,
        // `code=503`, `http_status=503`): `bytes=503` or
        // `output_tokens=429` (pill-router's diagnostics) are counts.
        if before == Some(b'=') {
            let key: String = error[..at - 1].chars().rev().take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect::<Vec<_>>().into_iter().rev().collect::<String>().to_ascii_lowercase();
            if !(key.ends_with("status") || key.ends_with("code") || key == "http") {
                return false;
            }
        }
        true
    })
}

/// The statuses of a passing limit or overload.
const PASSING_STATUSES: &[&str] = &["429", "503", "529"];

/// Whether the status an error's headline (`first_line`, lowercase) opens on
/// is a client error (a 400, 403, 404 or 422), named before any 429, 503 or
/// 529 there: the request was refused as it is, and a passing status after
/// it, on that line or below, is one its message quotes (`HTTP 400: upstream
/// returned (terse 429)`). A passing status named first is the error's own
/// (`429 Too Many Requests: … 404`), and so is one after a number that only
/// looks like a client error's (`failed after 400 ms: HTTP 429`:
/// [`counts_or_places`]).
fn leading_client_error(first_line: &str) -> bool {
    let refused = ["400", "403", "404", "422"]
        .iter()
        .filter_map(|code| status_codes_at(first_line, code).find(|&at| !counts_or_places(first_line, at, at + code.len())))
        .min();
    let passing = PASSING_STATUSES.iter().filter_map(|code| status_code_at(first_line, code)).min();
    refused.is_some_and(|refused| passing.is_none_or(|passing| refused < passing))
}

/// What a number is a count of when one of these follows it: a time, a size,
/// tokens, requests or tries.
const COUNTED: &[&str] = &[
    "ms", "s", "sec", "secs", "second", "seconds", "min", "mins", "minute", "minutes", "h", "hr", "hrs", "hour", "hours", "d", "day", "days", "token", "tokens", "byte", "bytes", "kb", "mb", "gb",
    "rpm", "tpm", "req", "reqs", "requests", "retry", "retries", "attempt", "attempts", "of",
];

/// What makes `400 request …` a count when it comes next (`400 request limit
/// hit`), as a hyphen or a rate does (`400-request cap`, `400 request/min`).
/// Before any other word it is a status and its reason (`400 request
/// rejected`, `403 Request not allowed`).
const REQUEST_COUNTED: &[&str] = &["limit", "limits", "cap", "quota", "budget", "per", "token", "tokens", "byte", "bytes"];

/// Names of a wait, a place or a count, before its number with a colon or
/// without (`Retry-After: 400`, `port 404`).
const MEASURES: &[&str] = &[
    "retry-after", "retry_after", "retry after", "timeout", "delay", "backoff", "wait", "port", "pid", "length", "size", "count", "limit", "attempt", "step", "position", "index",
];

/// More of them, only with a colon (`latency: 400`).
const MEASURE_LABELS: &[&str] = &["latency", "latency_ms", "duration", "duration_ms", "elapsed", "bytes", "tokens"];

/// Words that lead to a number that is no status, only without a colon
/// (`after 400`, `retry in 400`; `body: 400 Bad Request` is one).
const MEASURE_WORDS: &[&str] = &["after", "exceeded", "used", "body", "of", "in", "for"];

/// The key a lowercase line ends on, in quotes, where it is a JSON object's:
/// a bare identifier whose opening quote follows a `{` or a `,`, escaped or
/// not (`{"retry_after"`, `{\"retry_after\"`). Never any other quoted text: an
/// address or a model's name (`post "https://…/messages"`, `model "gpt-6"`).
fn json_key(text: &str) -> Option<&str> {
    let quote = text.chars().next_back().filter(|c| matches!(c, '"' | '\''))?;
    let inside = text.strip_suffix(quote)?.trim_end_matches('\\');
    let (before, key) = inside.rsplit_once(quote)?;
    let identifier = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    // Past the quote's own escape, then any space, escaped (`\n`) or not.
    let mut before = before.trim_end_matches('\\').trim_end();
    while let Some(rest) = ["\\n", "\\r", "\\t"].iter().find_map(|space| before.strip_suffix(space)) {
        before = rest.trim_end_matches('\\').trim_end();
    }
    (identifier && before.ends_with(['{', ','])).then_some(key)
}

/// Whether the number at `at..end` of a lowercase line, one [`status_code`]
/// reads as a status, is by what stands around it a count, a wait or a place
/// instead: part of a longer number or a rate (`12,404`, `400/min`), counted
/// in a unit (`400 ms`, `400 tokens`), or named as one (`"latency_ms":404`,
/// `Retry-After: 400`, `port 404`). Never one named a status outright (`HTTP
/// 400 request failed`, `"code": 400`).
fn counts_or_places(line: &str, at: usize, end: usize) -> bool {
    let (before, after) = (&line[..at], &line[end..]);
    let lead = before.trim_end();
    // `"retry_after":"400"` is its key's as `"retry_after":400` is.
    let lead = lead.strip_suffix('"').filter(|_| after.starts_with('"')).map_or(lead, str::trim_end);
    // Whether `text` ends on `word`, whole.
    let ends = |text: &str, word: &str| text.strip_suffix(word).is_some_and(|rest| !rest.ends_with(|c: char| c.is_ascii_alphanumeric()));
    let label = lead.strip_suffix([':', '=']).map(str::trim_end);
    // A JSON key says what its number is.
    if let Some(key) = label.and_then(json_key) {
        return !(key.ends_with("status") || key.ends_with("code"));
    }
    let named = label.unwrap_or(lead);
    let named = named.strip_suffix(" of").unwrap_or(named);
    if ["http", "status", "status code", "status_code", "error code", "error_code"].iter().any(|word| ends(named, word))
        || named.rsplit(char::is_whitespace).next().is_some_and(|word| word.trim_start_matches(['(', '[', '"']).starts_with("http/"))
    {
        return false;
    }
    let digit = |b: Option<&u8>| b.is_some_and(u8::is_ascii_digit);
    let next = after.as_bytes();
    if before.strip_suffix(',').is_some_and(|rest| digit(rest.as_bytes().last())) || next.first() == Some(&b'/') || (matches!(next.first(), Some(b',' | b'.')) && digit(next.get(1))) {
        return true;
    }
    let unit = after.strip_prefix('-').unwrap_or(after).trim_start();
    let (unit, rest) = unit.split_at(unit.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(unit.len()));
    let requests = || {
        let next = rest.trim_start().split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default();
        after.starts_with('-') || rest.starts_with('/') || REQUEST_COUNTED.contains(&next)
    };
    if COUNTED.contains(&unit) || (unit == "request" && requests()) || MEASURES.iter().any(|word| ends(named, word)) {
        return true;
    }
    match label {
        Some(label) => MEASURE_LABELS.iter().any(|word| ends(label, word)),
        // Whole words alone: a `sign-in 403` is no `in 403`.
        None => lead.rsplit(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_')).next().is_some_and(|word| MEASURE_WORDS.contains(&word)),
    }
}

/// The longest wait an error is ever read as naming: a wait or a time
/// further off than this is read as this.
pub(crate) const MAX_PARSED_RETRY_AFTER: Duration = Duration::from_secs(30 * 86_400);

/// Where an error names a wait (or a time) to try again after: each is
/// read for a time first ([`time_said`]), then a wait ([`wait_said`]).
/// Google's `Your quota will reset after 2h32m0s.` is one (as the gateway
/// reads it: `pick.rs`'s `reset_after`).
pub(super) const WAIT_KEYS: &[&str] = &["retry-after", "retry_after", "retry after", "retry in", "try again in", "resets in", "reset in", "resets after", "reset after"];

/// Where an error names a time to try again at (never a wait):
/// Google's `quotaResetTimeStamp`, a `reset_at`, `try again at …`.
pub(super) const TIME_KEYS: &[&str] = &[
    "quotaresettimestamp",
    "quota_reset_timestamp",
    "quota_reset_time",
    "reset_at",
    "resetat",
    "resets at",
    "reset at",
    "retry_at",
    "retryat",
    "try again at",
    "available at",
    // pill-router's `no capacity for `m` until <time>`; last, so a key
    // that names its time outright is read first. Only as a word of its
    // own ([`key_at_word`]).
    "until",
];

/// Keys read only where they stand as a word of their own: never inside
/// another word.
pub(super) const WORD_KEYS: &[&str] = &["until"];

/// Whether the key at byte `at` of `lower` may be read there: any key but
/// one of [`WORD_KEYS`], or one that starts a word.
pub(super) fn key_at_word(lower: &str, said: &str, at: usize) -> bool {
    !WORD_KEYS.contains(&said) || at == 0 || !lower.as_bytes()[at - 1].is_ascii_alphanumeric()
}

/// How long an error says to wait before trying again, where it says:
/// `Retry-After: 30`, `retry after 2m`, `try again in 20s`, `retry in
/// 500ms`, `resets in 1 day`, Antigravity's `Your limit will reset in 51
/// minutes, 9 seconds`, Google's `Your quota will reset after 2h32m0s.`,
/// or a time to try again at
/// (`quotaResetTimeStamp: 2026-12-10T12:00:00Z`, `Retry-After: Wed, 21 Oct
/// 2026 07:28:00 GMT`), counted from now ([`retry_after_at`]).
pub(crate) fn retry_after(error: &str) -> Option<Duration> {
    retry_after_at(error, chrono::Utc::now().timestamp_millis())
}

/// [`retry_after`] as of `now_ms`. A wait may be made of several parts (`3
/// days, 59 minutes`, `1 hour, 23 minutes, 45 seconds`, `1 day and 2 hours`,
/// `2h 14m 5s`), added up; a number with no unit is seconds. A time (ISO
/// 8601 / RFC 3339, or any of RFC 7231's HTTP dates, in any case) is read
/// before a wait, so `2026-12-10T12:00:00Z` is never 2026 seconds; one
/// already past waits nothing. A number run into a date that cannot be
/// read (`2026-13-45`) is no wait. Nothing is read as longer than
/// [`MAX_PARSED_RETRY_AFTER`]. Where a compaction failed for a reason that
/// passes, only that reason's wait counts ([`compaction_failure`]).
pub(crate) fn retry_after_at(error: &str, now_ms: Millis) -> Option<Duration> {
    let error = match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => cause,
        _ => error,
    };
    // ASCII lowercase keeps every byte where it was: what follows a key is
    // read from the error as written.
    let lower = error.to_ascii_lowercase();
    // Each place a key is said, in turn: words before (`wait until later:
    // … until 2026-12-21T07:00:00Z`) never hide a time said after.
    let said_at = WAIT_KEYS.iter().map(|k| (*k, true)).chain(TIME_KEYS.iter().map(|k| (*k, false))).flat_map(|(said, waits)| lower.match_indices(said).map(move |(at, _)| (said, waits, at)));
    for (said, waits, at) in said_at {
        if !key_at_word(&lower, said, at) {
            continue;
        }
        let rest = error[at + said.len()..].trim_start_matches([':', '=', ' ', '"', '\'']);
        if let Some(time) = time_said(rest) {
            return Some(wait_until(time, now_ms));
        }
        if !waits {
            // A time as a Unix timestamp, in seconds or milliseconds.
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            let epoch = match digits.len() {
                10 => digits.parse::<i64>().ok().map(|secs| secs.saturating_mul(1_000)),
                13 => digits.parse::<i64>().ok(),
                _ => None,
            };
            if let Some(time) = epoch.filter(|_| !rest[digits.len()..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == ':')) {
                return Some(wait_until(time, now_ms));
            }
            continue;
        }
        // A date (`2026-…`) or a time of day (`12:…`) that could not be
        // read: its first number is no wait. A range (`30-60 seconds`, `5/10
        // seconds`) is read from its first number, as before.
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if (digits == 4 && rest[4..].starts_with('-')) || ((1..=2).contains(&digits) && rest[digits..].starts_with(':')) {
            continue;
        }
        let Some(ms) = wait_said(&rest.to_ascii_lowercase()) else { continue };
        if ms.is_finite() && ms >= 0.0 {
            return Some(Duration::from_millis(ms.min(MAX_PARSED_RETRY_AFTER.as_millis() as f64) as u64));
        }
    }
    None
}

/// How long from `now` until `at`: nothing where it is past, and never
/// more than [`MAX_PARSED_RETRY_AFTER`].
pub(crate) fn wait_until(at: Millis, now: Millis) -> Duration {
    let left = u64::try_from(at.saturating_sub(now)).unwrap_or(0);
    Duration::from_millis(left).min(MAX_PARSED_RETRY_AFTER)
}

/// The time at the start of `text`, where it is one: ISO 8601 / RFC 3339
/// (`2026-12-10T12:00:00Z`, `2026-12-10t12:00:00.5+04:00`, with no offset
/// read as UTC), or an HTTP date in any of RFC 7231's three forms
/// (`Wed, 21 Oct 2026 07:28:00 GMT`, `Wednesday, 21-Oct-26 07:28:00 GMT`,
/// `Wed Oct 21 07:28:00 2026`), in any case. What follows it is not read.
pub(crate) fn time_said(text: &str) -> Option<Millis> {
    iso_time_said(text).or_else(|| http_date_said(text))
}

pub(super) fn iso_time_said(text: &str) -> Option<Millis> {
    let text = text.trim_start();
    let bytes = text.as_bytes();
    // `YYYY-MM-DD` and a `T` (or one space) before a time.
    if bytes.len() < 19 || !bytes[..4].iter().all(u8::is_ascii_digit) || bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b't' | b' ') {
        return None;
    }
    let len = 11 + text[11..].bytes().take_while(|b| b.is_ascii_digit() || matches!(b, b':' | b'.' | b'+' | b'-' | b'Z' | b'z')).count();
    let candidate = format!("{}T{}", &text[..10], &text[11..len]).to_ascii_uppercase();
    let candidate = candidate.trim_end_matches(['.', ':', '-', '+']);
    if let Ok(at) = chrono::DateTime::parse_from_rfc3339(candidate) {
        return Some(at.timestamp_millis());
    }
    chrono::NaiveDateTime::parse_from_str(candidate, "%Y-%m-%dT%H:%M:%S%.f").ok().map(|at| at.and_utc().timestamp_millis())
}

pub(super) fn month_said(word: &str) -> Option<u32> {
    let word = word.to_ascii_lowercase();
    let at = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|m| word == *m)?;
    Some(at as u32 + 1)
}

pub(super) fn weekday_said(word: &str) -> bool {
    let word = word.to_ascii_lowercase();
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].contains(&word.as_str())
        || ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"].contains(&word.as_str())
}

pub(super) fn http_date_said(text: &str) -> Option<Millis> {
    let words: Vec<&str> = text.split_whitespace().take(6).map(|w| w.trim_end_matches(['.', ',', ';', ')', '"', '\''])).collect();
    let first = text.split_whitespace().next()?;
    let number = |w: &str, most: usize| -> Option<u32> { (!w.is_empty() && w.len() <= most && w.bytes().all(|b| b.is_ascii_digit())).then(|| w.parse().ok()).flatten() };
    let clock = |w: &str| -> Option<(u32, u32, u32)> {
        let mut parts = w.split(':');
        let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
        (parts.next().is_none() && h.len() == 2 && m.len() == 2 && s.len() == 2).then_some(())?;
        Some((h.parse().ok()?, m.parse().ok()?, s.parse().ok()?))
    };
    let at = |year: i32, month: u32, day: u32, (h, m, s): (u32, u32, u32)| chrono::NaiveDate::from_ymd_opt(year, month, day)?.and_hms_opt(h, m, s).map(|t| t.and_utc().timestamp_millis());
    if !weekday_said(words.first()?) {
        return None;
    }
    if first.ends_with(',') {
        // IMF-fixdate: `Wed, 21 Oct 2026 07:28:00 GMT`.
        if words.len() >= 5 {
            if let (Some(day), Some(month), Some(year), Some(time)) = (number(words[1], 2), month_said(words[2]), number(words[3], 4).filter(|_| words[3].len() == 4), clock(words[4])) {
                return at(year as i32, month, day, time);
            }
        }
        // RFC 850: `Wednesday, 21-Oct-26 07:28:00 GMT`.
        if words.len() >= 3 {
            let mut parts = words[1].split('-');
            if let (Some(day), Some(month), Some(year), None) = (parts.next(), parts.next(), parts.next(), parts.next()) {
                if let (Some(day), Some(month), Some(year), Some(time)) = (number(day, 2), month_said(month), number(year, 4), clock(words[2])) {
                    let year = match (year, words[1].rsplit('-').next().map(str::len)) {
                        (y, Some(2)) if y < 70 => 2000 + y as i32,
                        (y, Some(2)) => 1900 + y as i32,
                        (y, _) => y as i32,
                    };
                    return at(year, month, day, time);
                }
            }
        }
        return None;
    }
    // ANSI C's `asctime()`: `Wed Oct 21 07:28:00 2026` (`Oct  7` too).
    if words.len() >= 5 {
        if let (Some(month), Some(day), Some(time), Some(year)) = (month_said(words[1]), number(words[2], 2), clock(words[3]), number(words[4], 4).filter(|_| words[4].len() == 4)) {
            return at(year as i32, month, day, time);
        }
    }
    None
}

/// The milliseconds a unit stands for, where it is one.
pub(super) fn unit_ms(unit: &str) -> Option<f64> {
    Some(match unit {
        "ms" | "msec" | "msecs" | "millis" | "millisecond" | "milliseconds" => 1.0,
        "s" | "sec" | "secs" | "second" | "seconds" => 1_000.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60_000.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600_000.0,
        "d" | "day" | "days" => 86_400_000.0,
        _ => return None,
    })
}

/// The wait at the start of `text`, in ms: one `<number><unit>` or several
/// (joined by spaces, commas or `and`), added up. The first number alone, or
/// with a word that is no unit after it, is seconds; a later one stops the
/// wait where it is.
pub(super) fn wait_said(text: &str) -> Option<f64> {
    let mut rest = text;
    let mut total = 0.0;
    let mut parts = 0;
    loop {
        if parts > 0 {
            rest = rest.trim_start_matches([',', ' ', '\t']);
            if let Some(after) = rest.strip_prefix("and ") {
                rest = after.trim_start();
            }
        }
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(number) = digits.trim_end_matches('.').parse::<f64>() else { break };
        let after = rest[digits.len()..].trim_start();
        let unit: String = after.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
        match unit_ms(&unit) {
            Some(ms) => {
                total += number * ms;
                parts += 1;
                rest = &after[unit.len()..];
            }
            None => {
                if parts == 0 {
                    total = number * 1_000.0;
                    parts = 1;
                }
                break;
            }
        }
    }
    (parts > 0).then_some(total)
}

/// Whether a limit is one of the account the turn ran on (a rate or usage
/// limit, a quota), as against the provider being overloaded or down for
/// everyone.
pub(crate) fn limit_of_account(error: &str) -> bool {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return limit_of_account(cause),
        Some(_) => return false,
        None => {}
    }
    let error = error.to_lowercase();
    // The gateway's own no-room refusal is no word from a provider about an
    // account: the gateway reports its accounts' and models' states itself.
    if gateway_no_room(&error).is_some() {
        return false;
    }
    // Pill's own relay away is no account's limit either.
    if local_gateway_relay_fault(&error) {
        return false;
    }
    // Nor are files or a request pill-router refused, whatever 429 it quotes.
    if MEDIA_REFUSED.iter().chain(ROUTER_REQUEST_REFUSED).any(|said| error.contains(said)) {
        return false;
    }
    (status_code(&error, "429") && !leading_client_error(error.lines().next().unwrap_or_default()))
        || ["rate limit", "rate-limit", "rate_limit", "ratelimit", "too many requests", "quota", "usage limit", "usage_limit", "limit reached", "limit exceeded", "resource_exhausted", "resource exhausted"]
            .iter()
            .any(|said| error.contains(said))
}

/// Whether a failed turn's error is a usage, rate or quota limit its
/// harness's watch may wait out ([`crate::limit_watch`]): an account's limit
/// (`limit_of_account`), or the gateway's word that every account of the
/// model is at a limit. Never what waiting cannot change: a refused sign-in,
/// Google turning an account away, money, an overload of the provider's for
/// everyone, or anything else.
pub(crate) fn limit_stop(error: &str) -> bool {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return limit_stop(cause),
        Some(_) => return false,
        None => {}
    }
    let lower = error.to_lowercase();
    if signin_refused(&lower) || !retryable(&lower) {
        return false;
    }
    let turned_away = turned_away(&lower);
    !turned_away && (limit_of_account(&lower) || gateway_no_room(&lower) == Some(NoRoom::Limited))
}

/// Whether an error (lowercase) says the provider turned the account away
/// (Google's `TOS_VIOLATION`, a `PERMISSION_DENIED`, a 403 forbidden):
/// no limit and no outage, whatever else it says.
pub(super) fn turned_away(lower: &str) -> bool {
    lower.contains("tos_violation") || lower.contains("permission_denied") || (status_code(lower, "403") && (lower.contains("forbidden") || lower.contains("permission")))
}

/// Whether a failed turn's error is an outage of its provider's, for
/// everyone, that its harness's watch may wait out
/// ([`crate::limit_watch::StopKind::Outage`]), on any harness and however it
/// is signed in: an overload or a provider briefly unavailable (a `529`, a
/// `503` that is no gateway's `no_room`, `overloaded`, `service
/// unavailable`), or a provider's own fault a fresh process did not get past
/// (a `500`, `502` or `504`, `server_error`, a stream cut by it).
///
/// Never a usage, rate or quota limit ([`limit_stop`]: the two never both
/// hold), a refused sign-in, the gateway's `no_room`, an account turned
/// away, a context the provider rejects the same way each time, a session's
/// own history refused (in the harness's headline, or read as one,
/// [`ResumeKind::PoisonedHistory`]), a file or image the provider could not
/// decode in the harness's headline ([`file_decode_refusal`], whatever
/// `internal error` or `400 INVALID_ARGUMENT` envelope wraps it), an MCP
/// server that failed to start,
/// Pill's own relay away, or anything waiting never changes. Its words
/// below a passing provider fault's own headline (a `502`, a cut stream)
/// run again as that fault ([`ResumeKind::Provider`]), and are watched as
/// its outage too once its runs again are spent. Nor is a turn its harness
/// never answered ([`never_answered`]) or whose process lost its session
/// ([`session_lost_in_process`]): a wedged or dead process says nothing of
/// the provider, and must not park the harness's other threads.
pub(crate) fn outage_stop(error: &str) -> bool {
    let error = stream_chunk_headline(error).unwrap_or(error);
    match compaction_failure(error) {
        Some(CompactionFailure::Passing(cause)) => return outage_stop(cause),
        Some(_) => return false,
        None => {}
    }
    let lower = error.to_lowercase();
    if lower.trim().is_empty() || limit_stop(&lower) || signin_refused(&lower) || is_context_poison_or_refusal(&lower) || gateway_no_room(&lower).is_some() || turned_away(&lower) {
        return false;
    }
    let first_line = lower.lines().next().unwrap_or_default();
    // A refused history is no outage: a fresh session gets past it, never
    // a wait. Below another passing cause's headline, it is that cause's.
    let refused_history = poisoned_history(first_line) || transient_resume_kind(&lower) == Some(ResumeKind::PoisonedHistory);
    if mcp_init_failure(first_line) || local_gateway_relay_fault(&lower) || refused_history || never_answered(&lower) || session_lost_in_process(first_line) {
        return false;
    }
    (retryable(&lower) && !limit_of_account(&lower)) || transient_resume(&lower)
}

/// What a failed turn's error stopped it at, for its harness's watch: a
/// limit ([`limit_stop`]), an outage ([`outage_stop`]), or nothing to wait
/// out.
pub(crate) fn stop_kind_of(error: &str) -> Option<crate::limit_watch::StopKind> {
    if limit_stop(error) {
        Some(crate::limit_watch::StopKind::Limit)
    } else if outage_stop(error) {
        Some(crate::limit_watch::StopKind::Outage)
    } else {
        None
    }
}

/// How the message of a cut turn, run again, is named.
pub(super) const AGAIN: &str = "again-";

/// What a turn that could not start says of its message, put back or
/// still waiting in its queue.
pub(super) const FAILED_QUEUED: &str = "Its message is still queued.";

/// What a turn that could not start says of the run again the hub keeps
/// for it (a carry-on, its harness having read its message already): no
/// message of the thread waits in its queue for it.
pub(super) const FAILED_RUNS_AGAIN: &str = "It carries on once it can run again.";

/// Why a turn on Antigravity's leased accounts fails once every account it
/// could lease is at a usage limit: said for the member, with the limit the
/// last of them said, as it said it, so the turn's end reads as that limit
/// (and its reset) after a restart ([`limit_stop`], [`retry_after`]).
pub(super) fn every_account_limited(reason: &str) -> String {
    format!("every Antigravity account it could lease is at a usage limit, so it waits until one is free; the last one said: {}", reason.trim())
}

/// Why a turn on Antigravity's leased accounts fails once no account is left
/// to lease and it stopped at no limit, but at an account that does not offer
/// its model: said for the member, with what the last such account said, as
/// it said it. No limit ([`limit_stop`]): nothing waits for it to pass.
pub(super) fn every_account_unadvertised(reason: &str) -> String {
    format!("every Antigravity account it could lease does not advertise the requested model; the last one said: {}", reason.trim())
}

impl Runner {
    /// A turn that stopped at a limit is held: the record goes on seeing it
    /// run, so it keeps its room, and it is run again after the wait the
    /// error names, or the hub's own interval. Nobody is told. False when
    /// the record has no running turn to hold.
    ///
    /// `before` is how it was held last, for a turn that stops at a limit
    /// again. Past the hub's most tries, or held for longer than the hub
    /// keeps trying, it is not held: it fails with the error, so a limit
    /// that never lifts, or an error taken for one, is seen.
    ///
    /// A rate or usage limit is also written to the record: the account the
    /// thread is on is locked for its model until the wait is over, or the
    /// model is limited where no account is known, so other threads waiting
    /// for that model are passed over and its fallbacks are used meanwhile.
    ///
    /// A turn whose leased account the grant broker was told of
    /// (`reported`) is tried again only once the broker has heard (within
    /// its bounded time), so its next lease leaves that account out. One it
    /// may try again at once on another account (`rotate`) is, after the
    /// least wait; and nothing of the hub's is limited for a leased account:
    /// the broker sets it aside.
    ///
    /// Its tries and its time are kept on disk ([`KeptRetry`]): a hub
    /// restarted meanwhile goes on from them for the same turn, never from
    /// nothing, and the same end held again after a restart is no try more
    /// and waits only what was left of its wait.
    ///
    /// With no wait named, it waits the hub's interval doubled for each try
    /// after the first ([`backoff`]), and is held only as long as the hub's
    /// tries at its interval would take ([`Runner::untimed_budget_ms`]):
    /// the hub's longest time is for a limit whose end is known. One whose
    /// end is known and past what is left of that time fails at once,
    /// rather than keep its room until it would fail anyway.
    ///
    /// The message its harness never read is kept with it on disk, and a
    /// hub restarted meanwhile runs it again with that message.
    pub(super) async fn hold(&mut self, thread: &ThreadId, seq: u64, error: &str, before: Option<Retrying>, reported: Option<crate::grants::Reported>) -> bool {
        let rotated = reported.as_ref().is_some_and(|reported| reported.rotate);
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running && row.turn.is_some()) else {
            return false;
        };
        // A turn someone stopped is never held to run again, whatever
        // limit its harness hit on the way out (#5178 P2-2).
        if stop_asked_for(self.stop_asked.get(thread), row.turn.as_ref()) {
            return false;
        }
        let now = self.clock.now();
        let turn = row.turn.as_ref().map(ToString::to_string).unwrap_or_default();
        // Held by a hub before a restart: as it kept it, for this turn alone.
        let kept = match &before {
            Some(_) => None,
            None => self.transcripts.view(thread).and_then(|view| view.retry).filter(|kept| kept.turn == turn),
        };
        let same_end = kept.as_ref().filter(|kept| kept.seq == seq);
        let attempts = match (&before, &kept) {
            (Some(held), _) => held.attempts + 1,
            (None, Some(kept)) if kept.seq == seq => kept.attempts.max(1),
            (None, Some(kept)) => kept.attempts + 1,
            (None, None) => 1,
        };
        // The message its harness never read, kept on disk by a hub before
        // a restart: this hub holds it again before anything decides the
        // turn's fate, so it is run again with it, or given back if not.
        if before.is_none() {
            self.restore_unread(thread, seq, Some(error)).await;
        }
        let since = before.as_ref().map(|held| held.since).or(kept.as_ref().map(|kept| kept.since)).unwrap_or(now);
        let held_for = u64::try_from(now.saturating_sub(since)).unwrap_or(0);
        // A run that wrote anything of its own starts its streak again: the
        // time it worked is no time held.
        let streak = match (&before, same_end) {
            (None, Some(kept)) => kept.streak_since(),
            _ => {
                let earlier = before.as_ref().map(|held| held.streak).or(kept.as_ref().map(KeptRetry::streak_since));
                match earlier {
                    Some(earlier) if !self.ended_run_wrote(thread, seq, None).await => earlier,
                    _ => now,
                }
            }
        };
        let named = retry_after_at(error, now).filter(|_| !rotated);
        let left = self.hold_left(named.is_some(), now, since, streak);
        // Only a usage, rate or quota limit waits on its harness's watch and
        // is said as a limit: an overload (a 529, a 503 not of the gateway's
        // `no_room`) is tried again at its own time, never starting a
        // usage-limit watch.
        let is_limit = limit_stop(error);
        let stopped = if is_limit { "stopped at a limit" } else { "hit a transient provider error" };
        if attempts > self.config.retry_tries_most || left == 0 {
            eprintln!("pill-hub: thread {thread} {stopped} again ({error}) after {} tries over {}s; it fails", attempts - 1, held_for / 1_000);
            return false;
        }
        // Its limit ends past the time it may still be held: it fails now,
        // and its model is still limited for the others. A limit of an
        // account or a model that names a long wait ([`LONG_WAIT_HANDOFF`])
        // is not held either: its turn ends now, freeing its room (its
        // unread message kept), and its harness's watch resumes it once the
        // limit has passed, rather than keep the room for the whole wait.
        if let Some(after) = held_past(named, same_end.is_some(), left, error) {
            if after.as_millis() > u128::from(left) {
                eprintln!("pill-hub: thread {thread} {stopped} that ends in {}s, past the {}s it may still be held; it fails", after.as_secs(), left / 1_000);
            } else {
                eprintln!("pill-hub: thread {thread} stopped at a limit that ends in {}s, past the {}s a turn is held for; its room is freed and its harness's watch resumes it", after.as_secs(), LONG_WAIT_HANDOFF.as_secs());
            }
            let until = now.saturating_add(after.as_millis().min(i64::MAX as u128) as Millis);
            if reported.is_none() {
                self.limited(&row, seq, error, until).await;
            }
            return false;
        }
        let most = Duration::from_millis(self.config.retry_most_ms);
        let least = Duration::from_millis(self.config.retry_least_ms).min(most);
        let wait = match (rotated, same_end, named) {
            (true, _, _) => least,
            // What was left of the wait it was in when the hub restarted.
            (false, Some(kept), _) => Duration::from_millis(u64::try_from(kept.until.saturating_sub(now)).unwrap_or(0)).min(most).max(least),
            (false, None, Some(after)) => retry_after_wait(after, least, most, attempts, thread.as_str()),
            // Never past its time: its last try is at the end of it.
            (false, None, None) => backoff(Duration::from_millis(self.config.retry_ms), most, attempts, thread.as_str()).min(Duration::from_millis(left)).max(least),
        };
        let (unread, requeues) = self.in_flight.get(thread).filter(|flight| flight.held).map_or((None, 0), |flight| (Some(flight.message.clone()), flight.requeues));
        let turn_words = unread.as_ref().map(|message| self.turn_words(thread, &message.id)).unwrap_or_default();
        let error_kept: String = error.chars().take(2_000).collect();
        // Held again: the claims it held when first held, and any it took
        // as it ran again, so each is kept alive while it waits.
        let claims = match &before {
            Some(held) => held_again_claims(&held.claims, self.open_claims_of(thread).await),
            None => self.open_claims_of(thread).await,
        };
        self.retrying.insert(thread.clone(), Retrying { seq, attempts, since, streak, held: true, rotated, error: error_kept, gated: None, stopped_at: now, claims });
        let until = now.saturating_add(wait.as_millis().min(i64::MAX as u128) as Millis);
        self.transcripts.set(thread, Meta::Retry(Some(Box::new(KeptRetry { turn, seq, attempts, since, streak: Some(streak), until, unread, requeues, turn_words }))));
        self.handed.remove(thread);
        if rotated {
            eprintln!("pill-hub: thread {thread} is moved to another account after its turn failed ({error}); trying again in {}s (attempt {attempts})", wait.as_secs());
        } else {
            eprintln!("pill-hub: thread {thread} {stopped} ({error}); trying again in {}s (attempt {attempts})", wait.as_secs());
        }
        // Moved to another account at once: nothing to watch for yet.
        if !rotated && is_limit {
            self.watch_held(thread).await;
        }
        match reported {
            Some(reported) => {
                let tx = self.tx.clone();
                let retry = Msg::Retry { thread: thread.clone(), seq };
                tokio::spawn(async move {
                    let began = tokio::time::Instant::now();
                    let _ = reported.done.await;
                    tokio::time::sleep(wait.saturating_sub(began.elapsed())).await;
                    let _ = tx.send(retry);
                });
            }
            None => {
                self.later(wait, Msg::Retry { thread: thread.clone(), seq });
                // The record holds the limit until the end the provider
                // named, never the thread's own spread past it: other held
                // turns on the model wait for that end ([`retry_gate`]).
                let limited_until = match (same_end, named) {
                    (None, Some(after)) => now.saturating_add(after.as_millis().min(i64::MAX as u128) as Millis),
                    _ => until,
                };
                self.limited(&row, seq, error, limited_until).await;
            }
        }
        true
    }

    /// A turn stopped at a rate or usage limit: what it ran on is limited
    /// until `until` in the record. The account the thread is bound to is
    /// locked for the model, and the model itself is limited when no other
    /// account of it is in use, so the queue passes over threads that need
    /// it. An overload or an outage is not a limit of an account and is
    /// left to the gateway's probes.
    ///
    /// Not for the gateway's own no-room refusal: the gateway works out
    /// and reports its accounts' and models' states itself, every second,
    /// and a lock guessed here would hold an account it finds free again.
    ///
    /// A model the hub limited already until an earlier time is limited
    /// until the later one: a limit that lasts is never seen as over in
    /// between.
    pub(super) async fn limited(&mut self, row: &Thread, seq: u64, error: &str, until: Millis) {
        if !limit_of_account(error) {
            return;
        }
        let Some(model) = row.model.clone() else { return };
        let bound = row.account.as_ref().map(|bound| bound.name.clone());
        // A turn on the workspace's pill-router (bound to one of its views,
        // or in a harness put on it): its limit is pill-router's, which the
        // gateway keeps on its view. Never an account the thread was on
        // before locked for it, nor the model held limited for every other
        // harness and provider.
        let routing = self.record.read_fast(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.map(|ws| ws.routing).unwrap_or_default())).await.unwrap_or_default();
        if limit_is_pill_routers(bound.as_deref(), row.harness.as_deref(), &routing) {
            return;
        }
        let (name, at) = (model.clone(), self.clock.now());
        let read = self
            .record
            .read(move |store| {
                let Some(model) = store.find::<pill_proto::Model>(&name)? else { return Ok(None) };
                let mut others = false;
                for account in &model.accounts {
                    if bound.as_deref() == Some(account.as_str()) {
                        continue;
                    }
                    let Some(account) = store.find::<pill_proto::Account>(account)? else { continue };
                    let locked = account.locks.iter().any(|lock| lock.model == name && lock.until > at);
                    others |= account.state == pill_proto::AccountState::Ok && !locked;
                }
                // With no account known for the thread, the limit is taken
                // to be the model's.
                Ok(Some((model.state, bound.is_some() && others)))
            })
            .await;
        let Ok(Some((state, others))) = read else { return };
        let cause = error.chars().take(300).collect::<String>();
        if let Some(account) = &row.account {
            let learned = pill_proto::Learned::Locked { model: model.clone(), until, cause: cause.clone() };
            let command = Command::HubAccountLearned(pill_proto::command::AccountLearned { account: account.name.clone(), learned });
            let _ = self.record.hub(format!("retry-locked:{}:{}:{seq}", row.id, account.name), command).await;
        }
        let sooner = matches!(state, pill_proto::ModelState::Limited { until: Some(ends) } if ends < until);
        if !others && (state == pill_proto::ModelState::Up || sooner) {
            let command = Command::HubModelState(pill_proto::command::ModelStateSet {
                model: model.clone(),
                state: pill_proto::ModelState::Limited { until: Some(until) },
            });
            let _ = self.record.hub(format!("retry-limited:{}:{model}:{seq}", row.id), command).await;
        }
    }

    /// A held turn is due: it runs again where it ran, told to carry on.
    ///
    /// Not while the record still holds its model at a limit
    /// ([`retry_gate`]), nor, for a turn on the workspace's pill-router,
    /// while pill-router is not answering ok or does not serve its model
    /// ([`pill_router_retry_gate`]; its model's row is never read for it,
    /// B133): a run again then stops at once at the same limit, having put
    /// one more message (its own again, or the carry-on) in front of its
    /// harness and in its thread. It waits on, no try more, and is looked
    /// at again when its wait is up or its model changes (`woken`: that
    /// change, with its wait still on its way), or pill-router serves its
    /// model again ([`pill_router_gated_models_to_wake`]). A turn waiting on
    /// pill-router asks it again what it serves when its wait is up (never
    /// when `woken`, which a sync would wake again), and only where neither
    /// its last kept look nor the runner's last ask of it
    /// (`last_pill_router_nudge_at`) is within the watches' period
    /// ([`pill_router_nudge_due`]): however many turns wait, and whether
    /// pill-router answers or not, it is asked at most once a period from
    /// here, leaving the syncer's own backoff alone while it is unreachable.
    ///
    /// Held past its time (the hub's longest for a limit whose end is known, else
    /// [`Runner::untimed_budget_ms`]), or at a limit that ends past what is
    /// left of it, it fails with what it stopped at. Run again, each live
    /// claim it held with 20 minutes or less left is renewed for the
    /// default lease first ([`RUN_AGAIN_RENEW_MARGIN_MS`],
    /// [`Runner::queue_parked_claim_renewals`]).
    pub(super) async fn on_retry(&mut self, thread: ThreadId, seq: u64, woken: bool) {
        let Some(held) = self.retrying.get(&thread).filter(|held| held.seq == seq && held.held).cloned() else {
            return;
        };
        let Some(row) = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running) else {
            self.retrying.remove(&thread);
            self.drain_kept(&thread).await;
            return;
        };
        // A worker every claim of which settled or was taken back while
        // its turn waited, no person's words waiting on it: never run again
        // on work that is no longer its own, nor kept waiting on its model
        // for it.
        let (fenced, read) = self.resume_fence_read(&row, &held.claims).await;
        if fenced {
            self.fence_held(&thread, seq).await;
            return;
        }
        if let Some(RetryWait { model, wait, end, nudge_pill_router }) = self.retry_waits(&row, &held).await {
            let now = self.clock.now();
            let held_for = u64::try_from(now.saturating_sub(held.since)).unwrap_or(0);
            // The hub's longest time only for a limit whose end is known.
            let left = self.hold_left(end.is_some(), now, held.since, held.streak);
            if left == 0 {
                eprintln!("pill-hub: thread {thread}'s model {model} stayed at a limit for {}s while its turn waited; it fails", held_for / 1_000);
                let why = format!("{} (`{model}` stayed at a limit for {} minutes while the turn waited to run again)", held.error, held_for / 60_000);
                self.give_up_held(&thread, seq, why).await;
                return;
            }
            // Its model's limit ends past the time it may still be held: it
            // fails now, rather than keep its room until it would anyway.
            if let Some(ends) = end.filter(|ends| u64::try_from(ends.saturating_sub(now)).unwrap_or(0) > left) {
                let minutes = u64::try_from(ends.saturating_sub(now)).unwrap_or(0).div_ceil(60_000);
                eprintln!("pill-hub: thread {thread}'s model {model} is at a limit for {minutes} more minutes, past the time its turn may still be held; it fails");
                let why = format!("{} (`{model}` is at a limit for {minutes} more minutes, longer than the turn may wait to run again)", held.error);
                self.give_up_held(&thread, seq, why).await;
                return;
            }
            let wait = wait.min(Duration::from_millis(left));
            if held.gated.is_none() {
                eprintln!("pill-hub: thread {thread}'s turn waits on: its model {model} is still at a limit (attempt {})", held.attempts);
            }
            if let Some(held) = self.retrying.get_mut(&thread) {
                held.gated = Some(model);
            }
            if !woken {
                self.later(wait, Msg::Retry { thread: thread.clone(), seq });
                // pill-router is asked again what it serves, so the turn is
                // woken once it serves its model ([`pill_router_gated_models_to_wake`]).
                // Never on a wake: the sync it asked for would wake it again.
                if nudge_pill_router {
                    self.ask_pill_router();
                }
                if let Some(mut kept) = self.transcripts.view(&thread).and_then(|view| view.retry).filter(|kept| kept.seq == seq) {
                    kept.until = now.saturating_add(wait.as_millis().min(i64::MAX as u128) as Millis);
                    self.transcripts.set(&thread, Meta::Retry(Some(Box::new(kept))));
                }
            }
            return;
        }
        // Run again with at least the default lease less the keepalive's
        // margin ahead of the live claims it held, each renewed for the
        // default lease: a turn held for most of a lease never starts on
        // one about to lapse, and one a waker just topped up
        // ([`Runner::wake_gated`]) is not renewed twice in a row. By the
        // items the fence read above, read again only where it read none.
        if !held.claims.is_empty() {
            let items = match read {
                Some(items) => items,
                None => self.parked_claim_items(&thread).await,
            };
            let default = pill_proto::command::DEFAULT_ITEM_LEASE_MS;
            self.queue_parked_claim_renewals(&items, &thread, Some(&held.claims), self.clock.now(), RUN_AGAIN_RENEW_MARGIN_MS, default);
        }
        // Run again from here: a stop now goes to its node.
        let attempts = match self.retrying.get_mut(&thread) {
            Some(held) => {
                held.held = false;
                held.gated = None;
                held.attempts
            }
            None => 1,
        };
        // Its harness never read the message it was handed: it runs again
        // with that message, its words, line and files, rather than told to
        // carry on. Else told to carry on.
        let unread = self.in_flight.get(&thread).filter(|flight| flight.held).map(|flight| flight.message.clone());
        // Who sent it and where are kept: a contact's words are never
        // run again as the owner's or the hub's.
        let mut by = unread.as_ref().map_or(Actor::Hub, |message| message.by.clone());
        // Whether it only tells that a file was opened, until words of the
        // member's own join it.
        let mut opened_file = unread.as_ref().is_some_and(|message| message.opened_file);
        let outside = matches!(by, Actor::Outside { .. });
        // What was folded in for it already (a steer its node could not
        // take) goes with it.
        let mut text = unread.as_ref().map_or_else(|| self.config.retry_text.clone(), |message| message.text.clone());
        let mut mentions = self.turn_tags.get(&thread).cloned().unwrap_or_default();
        if let Some(message) = &unread {
            merge_tags(&mut mentions, &message.mentions);
        }
        // And the channel its message came in on, or what was folded in.
        let mut via = unread.as_ref().and_then(|message| message.via.clone()).or_else(|| self.turn_via.get(&thread).cloned());
        let mut attachments = unread.as_ref().map(|message| message.attachments.clone()).unwrap_or_default();
        // Whether `thread.send_attached` wrote its words: the unread
        // message's own; the hub's note is not; anything joined onto it
        // keeps it so only when it was too (fail closed).
        let mut attached = unread.as_ref().map_or(Some(false), |message| message.attached);
        let folded = self.again.remove(&thread);
        // Whether any of it was sent with the hub's local key alone.
        let mut local_key = unread.as_ref().is_some_and(|message| message.local_key);
        // The routine that held the sender of any of it, as it was sent.
        let mut sender_hold = unread.as_ref().and_then(|message| message.sender_hold.clone());
        let mut behind = Vec::new();
        // Whether someone else's words go into the hub's: its summary says
        // so. One run again whose carry-on held them already still does.
        let mut steered = unread.as_ref().is_some_and(|message| self.holds_others(&thread, message));
        // Whose words go into it: the unread message's (or the hub's note),
        // then each folded in.
        let mut senders = unread.as_ref().map_or_else(|| Folded::of([&Actor::Hub]), |message| self.folded_in(&thread, message));
        // What of it was told only for its turn ([`Steered::turn_words`]).
        let mut turn_words = unread.as_ref().map(|message| self.turn_words(&thread, &message.id)).unwrap_or_default();
        match folded {
            // Never mixed into someone else's words, and someone outside's
            // never into the hub's or another's: it waits behind them.
            Some(folded) if outside || matches!(folded.by, Actor::Outside { .. }) => behind.push(folded),
            Some(folded) => {
                // An earlier run-again prompt of the hub's alone is one with
                // this one: never said twice. Said once, it is this run
                // again's own (after a limit), the latest.
                let coalesced = self.coalesces_retry_prompt(&thread, &text, via.as_deref(), &folded);
                if coalesced && unread.is_some() {
                    text = self.config.retry_text.clone();
                    attached = Some(false);
                }
                steered |= self.holds_others(&thread, &folded);
                let theirs = self.folded_in(&thread, &folded);
                words_join(&mut opened_file, &mut by, &theirs);
                senders.join_all(&theirs);
                turn_words.extend(self.clear_steered(&thread, &folded.id).map(|noted| noted.turn_words).unwrap_or_default());
                if !coalesced {
                    text = format!("{text}\n\n{}", folded.text);
                    attached = pill_proto::joined_attached(attached, folded.attached);
                }
                local_key |= folded.local_key;
                sender_hold = sender_hold.or(folded.sender_hold);
                merge_tags(&mut mentions, &folded.mentions);
                via = via.or(folded.via);
                attachments.extend(folded.attachments);
            }
            None => {}
        }
        // What a line brought in keeps where it came from and its files, in
        // a message of its own right after this one ([`Runner::cut_as`]).
        // What no line brought joins this one, unless it is someone else's.
        // What it was told of claims taken from it while it was held goes
        // ahead of them, into this run alone: never folded into its queue,
        // so never said behind someone outside's words either.
        let revoked = self.kept_revocations(&thread, row.turn.as_ref().map(|turn| turn.as_str()));
        turn_words.extend(revoked.iter().map(|told| told.text.clone()));
        let (plain, mut channel) = split_plain(self.kept_steers(&thread));
        if outside {
            channel = plain.into_iter().chain(channel).collect();
        } else {
            // Onto several threads' messages taken together, each says whose
            // it is: with no line of its own it would read as the last's.
            let several = self.joins_several(&thread);
            for steer in revoked.into_iter().chain(plain) {
                steered |= !matches!(steer.by, Actor::Hub);
                senders.join(&steer.by);
                words_join(&mut opened_file, &mut by, &Folded::of([&steer.by]));
                let words = match several {
                    true => self.joined_words(&thread, vec![(steer.word().clone(), steer.channel.sent_at, steer.text.clone())]).await,
                    false => steer.text.clone(),
                };
                text = format!("{text}\n\n{words}");
                attached = pill_proto::joined_attached(attached, steer.channel.attached);
                local_key |= steer.channel.local_key;
                sender_hold = sender_hold.or(steer.channel.sender_hold);
                merge_tags(&mut mentions, &steer.mentions);
                // A member's files sent from the app go with his words.
                attachments.extend(steer.channel.attachments);
            }
        }
        let turn = row.turn.as_ref().map(|turn| turn.to_string()).unwrap_or_default();
        let id = format!("{AGAIN}retry-{turn}-{seq}-{attempts}");
        self.mark_steered(&thread, &id, steered, senders);
        self.note_turn_words(&thread, &id, turn_words);
        // Shown by the try before in these very words: not shown again.
        let in_transcript = unread.as_ref().is_some_and(|said| said.in_transcript && said.text == text && said.attachments == attachments);
        let mut message = match &unread {
            // Another thread's keeps when it was sent, and several taken
            // together whose they are: its turn is told both again.
            Some(said) => QueuedMessage { id, text, by, at: if matches!(said.by, Actor::Thread { .. }) { said.at } else { self.clock.now() }, via, via_id: said.via_id.clone(), via_from: said.via_from.clone(), via_group: said.via_group.clone(), via_event: said.via_event, attachments, mentions, via_reply_to: said.via_reply_to.clone(), via_reply_to_text: said.via_reply_to_text.clone(), via_parts: said.via_parts.clone(), from_routine: None, via_unproven: said.via_unproven, via_from_name: said.via_from_name.clone(), job_ended: Vec::new(), execution_target: None, directed_by: None, local_key, attached, opened_file, coalesced_ids: said.coalesced_ids.clone(), coalesced_from: said.coalesced_from.clone(), sender_hold, in_transcript },
            None => QueuedMessage { id, text, by, at: self.clock.now(), via, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments, mentions, via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key, attached, opened_file, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold, in_transcript: false },
        };
        // Words added to a joined message: its parts no longer tell them.
        if !message.via_parts.is_empty() && unread.as_ref().is_some_and(|said| said.text != message.text) {
            message.forget_channel_parts();
        }
        self.again.insert(thread.clone(), message);
        for (n, folded) in behind.into_iter().enumerate() {
            self.requeue(&thread, format!("retry-behind:{thread}:{turn}:{seq}:{attempts}:{n}"), &folded, false, false).await;
        }
        if !channel.is_empty() {
            self.fold(&thread, channel).await;
        }
        self.dispatch(&thread, None, false).await;
    }

    /// The hub's own prompts for a turn run again, as its settings say
    /// them: after a limit ([`Config::retry_text`]), a passing fault
    /// ([`Config::transient_again`]), a refused sign-in
    /// ([`Config::signin_again`]), a cut ([`Config::carry_on`]), a file
    /// its provider could not decode ([`FILE_DECODE_AGAIN`]), a reply its
    /// content safety filters blocked ([`CONTENT_BLOCKED_AGAIN`]), a turn
    /// never answered ([`SILENCE_AGAIN`]), Pill's gateway relay or its
    /// sign-in away ([`GATEWAY_RELAY_AGAIN`], [`GATEWAY_AUTH_AGAIN`]), a
    /// lease moved off ([`LEASE_ROTATED_AGAIN`]) or lapsed on its node
    /// ([`LEASE_EXPIRED_AGAIN`]), and an MCP server that failed to start
    /// ([`MCP_INIT_AGAIN`]).
    pub(super) fn run_again_prompts(&self) -> [&str; 12] {
        run_again_prompts_of(&self.config)
    }

    /// Whether `folded`, folded into a run-again prompt `base` of the
    /// hub's, is only an earlier run-again prompt of the hub's: nobody
    /// else's words in it, no line it came in on, no files. Then the two
    /// are one (`base`, the latest), never stacked; anything else is kept.
    pub(super) fn coalesces_retry_prompt(&self, thread: &ThreadId, base: &str, via: Option<&str>, folded: &QueuedMessage) -> bool {
        let prompts = self.run_again_prompts();
        let hubs_alone = !self.holds_others(thread, folded) && self.folded_in(thread, folded).senders.iter().all(|by| matches!(by, Actor::Hub));
        coalesces_run_again(&prompts, base, via, folded, hubs_alone)
    }

    /// A held turn of a worker whose claims all settled or were taken back
    /// while it waited, no person's words waiting on it
    /// ([`Runner::resume_fenced`]), ends here, interrupted, never run again;
    /// what was kept for it goes into the thread's next message, but what it
    /// was told of its claims taken only for this turn
    /// ([`is_turns_revocation`]): that goes with the turn, and never starts
    /// the thread again. What it was told durably of them waits in its queue
    /// as the hub's own line ([`Runner::queue_claims_told`]).
    pub(super) async fn fence_held(&mut self, thread: &ThreadId, seq: u64) {
        self.retrying.remove(thread);
        // No person's words in it ([`Runner::person_waits`]). The message
        // its harness never read goes with the turn where it is a pure
        // run-again prompt of the hub's, never back in its queue, where a
        // refusal held in memory alone would let it run again by itself (a
        // node welcomed, routing changed, a restart); a carry-on of the
        // hub's (`folded-`) as well as one a failed turn put back. Any other
        // (a peer's, a routine's, a handoff) goes back at the head of its
        // queue, refused: what it says is never deleted. Nor is one a run
        // again folded someone's steer into, taken by its node and failed
        // unread again: the steer rides on it ([`unread_with_run_again`]),
        // so it is no pure prompt, and a person's never lets it be fenced.
        let unread = self.in_flight.get(thread).filter(|flight| flight.held).map(|flight| flight.message.clone());
        let told = unread.as_ref().and_then(|message| Some((message.id.clone(), self.claims_told(thread, message)?)));
        // What of it waits in the queue from here on: what it was told
        // durably, by its own line, or all of it, given back. Nothing where
        // it goes with the turn.
        let said = match (told, unread) {
            (Some((id, told)), _) if self.queue_claims_told(thread, &id, told.clone()).await => {
                self.in_flight.remove(thread);
                told
            }
            (_, Some(message)) if !self.is_pure_run_again_content(thread, &message) => {
                self.give_back_unread(thread, &format!("{seq}:fenced"), true).await;
                message.text
            }
            _ => {
                self.in_flight.remove(thread);
                String::new()
            }
        };
        // Nor what it would have been run again with, but what that alone was
        // told durably of claims taken: never what waits by `said` already.
        if self.again.get(thread).is_some_and(|message| message.id.starts_with(&format!("{AGAIN}retry-"))) {
            if let Some(gone) = self.again.remove(thread) {
                let (_, told) = claims_told_apart(&self.without_its_turns(thread, &gone).text);
                let told: Vec<&str> = told.split("\n\n").filter(|told| !told.is_empty() && !said.contains(told)).collect();
                if !told.is_empty() {
                    self.queue_claims_told(thread, &gone.id, told.join("\n\n")).await;
                }
                self.clear_steered(thread, &gone.id);
            }
        }
        // It leaves its watch, held or out as its canary: never counted as
        // a canary that failed.
        self.watch_forget(thread, CLAIMS_SETTLED);
        self.drain_kept(thread).await;
        let why = "its item's claim was settled or taken back while its turn waited at a limit, so it is not run again";
        eprintln!("pill-hub: thread {thread}'s held turn ends: {why}");
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        self.end_turn(thread, format!("turn-ended:{thread}:held-fenced:{seq}"), HowEnded::Interrupted, Some(why.into())).await;
    }

    /// The model a held turn due now waits on, and for how long
    /// ([`held_retry_wait`]): on the workspace's pill-router (not on a
    /// lease), what pill-router last said of it ([`pill_router_retry_gate`]),
    /// with pill-router asked again only where that look and the runner's
    /// last ask of it are both older than the watches' period
    /// ([`RetryBounds::nudge_after`]); else its model's
    /// state in the record ([`retry_gate`]). None for one the grant broker
    /// moves to another account, or with no model, or whose model is served
    /// (not limited).
    pub(super) async fn retry_waits(&self, row: &Thread, held: &Retrying) -> Option<RetryWait> {
        if held.rotated {
            return None;
        }
        let model = row.model.clone()?;
        let name = model.clone();
        let (workspace, accounts, state) = self
            .record
            .read_fast(move |store| Ok::<_, StoreError>((store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<pill_proto::Account>()?, store.find::<pill_proto::Model>(&name)?.map(|row| row.state))))
            .await
            .ok()?;
        let routing = workspace.as_ref().map(|ws| ws.routing.clone()).unwrap_or_default();
        let harness = row.harness.as_deref().or(self.config.harness.as_deref());
        let on_lease = harness.is_some_and(|h| self.grants.runs_on_lease(h, &routing, &accounts));
        let bound = row.account.as_ref().map(|bound| bound.name.as_str());
        let on_pill_router = retries_on_pill_router(bound, harness, on_lease, &routing, &accounts);
        let most = Duration::from_millis(self.config.retry_most_ms);
        let least = Duration::from_millis(self.config.retry_least_ms);
        let otherwise = backoff(Duration::from_millis(self.config.retry_ms), most, held.attempts, row.id.as_str());
        let jitter = self.wake_spread(&row.id, held.attempts);
        let pill_router = workspace.as_ref().and_then(|ws| ws.pill_router.as_ref());
        let bounds = RetryBounds { otherwise, jitter, least, most, nudge_after: self.limit_watch_every() };
        held_retry_wait(model, on_pill_router, pill_router, state.as_ref(), self.last_pill_router_nudge_at, self.clock.now(), bounds)
    }

    /// Wakes the look at the workspace's pill-router
    /// ([`crate::pill_router::Syncer`]) and notes when (in memory only,
    /// nothing written), so a held turn's retry asks again no sooner than
    /// the watches' period after any ask of the runner's, even while
    /// pill-router is unreachable and no look is kept
    /// ([`pill_router_nudge_due`]).
    pub(super) fn ask_pill_router(&mut self) {
        self.last_pill_router_nudge_at = Some(self.clock.now());
        self.pill_router_sync.notify_one();
    }

    /// How long a turn held with no wait named may be held: the hub's tries
    /// at its interval, as before it backed off, and never past its longest
    /// time. Only a limit whose end is known is waited out for that longest
    /// time.
    pub(super) fn untimed_budget_ms(&self) -> u64 {
        u64::from(self.config.retry_tries_most).saturating_mul(self.config.retry_ms).min(self.config.retry_for_most_ms)
    }

    /// How much longer a held turn may be held, in ms: what is left of its
    /// budget counted from its streak (the hub's longest time where its
    /// limit's end is known, `timed`; else [`Runner::untimed_budget_ms`]),
    /// and never past the hub's longest time from its first hold
    /// (`since`). Zero: it may not be held any longer.
    pub(super) fn hold_left(&self, timed: bool, now: Millis, since: Millis, streak: Millis) -> u64 {
        let elapsed = |from: Millis| u64::try_from(now.saturating_sub(from)).unwrap_or(0);
        let budget = if timed { self.config.retry_for_most_ms } else { self.untimed_budget_ms() };
        budget.saturating_sub(elapsed(streak)).min(self.config.retry_for_most_ms.saturating_sub(elapsed(since)))
    }

    /// Whether the run of `thread` that ended at `seq` wrote anything of
    /// its own harness's. With the `error` it ended on, words that were
    /// only the provider error its harness streamed as its reply
    /// ([`STREAMED_ERROR`]) are nothing written (B110 Review 1 P2-1).
    pub(super) async fn ended_run_wrote(&self, thread: &ThreadId, seq: u64, error: Option<&str>) -> bool {
        let started = self.transcripts.view(thread).map(|view| view.started_seq).unwrap_or(0);
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.map(str::to_owned));
        tokio::task::spawn_blocking(move || turn_has_harness_output(&transcripts, &id, started, seq, error.as_deref())).await.unwrap_or(true)
    }

    /// [`Runner::ended_run_wrote`], or `None` where the run's pieces could
    /// not be read: for a guard that must not take that for progress.
    pub(super) async fn ended_run_wrote_read(&self, thread: &ThreadId, seq: u64, error: &str) -> Option<bool> {
        let started = self.transcripts.view(thread).map(|view| view.started_seq).unwrap_or(0);
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.to_owned());
        tokio::task::spawn_blocking(move || harness_output_read(&transcripts, &id, started, seq, Some(&error))).await.ok().flatten()
    }

    /// A sign-in's run once more run again for another cause (a passing
    /// fault, a crash, a cut under it) stays that, with its count: noted on
    /// the turn the record runs now (`cut` the turn run again from), its
    /// count `runs` kept, read before the run again overwrote the record's
    /// last end (B110 Review 1 P2-2). `runs` 0: no count to keep.
    pub(super) async fn sign_in_again_carried(&mut self, thread: &ThreadId, cut: Option<pill_proto::TurnId>, runs: u32) {
        self.signed_in_again_after(thread, cut).await;
        if runs > 0 {
            self.signin_runs.insert(thread.clone(), runs);
        }
    }

    /// After a restart, the message the running turn was handed is in hand
    /// again as it was before ([`kept_unread`]): a held turn's, held again
    /// ([`KeptRetry::unread`]), or that of a turn never held
    /// ([`crate::transcripts::KeptInFlight`]). For the record's turn the
    /// thread runs now alone, when this hub holds nothing of the turn itself.
    ///
    /// Not where the run that ended at `seq` wrote anything of its own (its
    /// harness read it then; words that were only the provider's `error` it
    /// streamed are nothing written), nor where the message waits in the
    /// queue all the same, nor where a member stopped the turn: what is kept
    /// of it is let go, so nothing later in the same turn takes it up.
    pub(super) async fn restore_unread(&mut self, thread: &ThreadId, seq: u64, error: Option<&str>) {
        if self.in_flight.contains_key(thread) || self.retrying.contains_key(thread) {
            return;
        }
        let Some(view) = self.transcripts.view(thread).filter(|view| view.in_flight.is_some() || view.retry.as_ref().is_some_and(|kept| kept.unread.is_some())) else { return };
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running) else { return };
        let Some(flight) = row.turn.as_ref().and_then(|turn| kept_unread(&view, turn)) else { return };
        let queued = row.queued.iter().any(|queued| queued.id == flight.message.id);
        if queued || self.is_user_stopped(thread, row.turn.as_ref()) || self.ended_run_wrote(thread, seq, error).await {
            self.let_go_unread(thread);
            return;
        }
        let turn_words = row.turn.as_ref().map(|turn| kept_turn_words(&view, turn)).unwrap_or_default();
        note_restored(&mut self.again_steered, thread, &flight.message, turn_words);
        self.in_flight.insert(thread.clone(), flight);
    }

    /// A held turn's run again `again_id` answered by its node, taken or
    /// refused, as the hub lets it go: what it carried goes onto the
    /// message its harness never read ([`unread_with_run_again`]), so a run
    /// that fails unread again loses no steer folded into it, nor whose
    /// words they were. Only a held turn's run again (`retry-`) that is
    /// still the thread's run again. What it carried is kept on disk with
    /// the unread message at once ([`KeptRetry::unread`]): a hub restarted
    /// before that run ends holds it again with the steer's words
    /// ([`Runner::restore_unread`]).
    pub(super) fn carry_run_again_onto_unread(&mut self, thread: &ThreadId, again_id: &str) {
        if !again_id.starts_with(&format!("{AGAIN}retry-")) {
            return;
        }
        let Some(again) = self.again.get(thread).filter(|again| again.id == again_id) else { return };
        let Some(flight) = self.in_flight.get_mut(thread).filter(|flight| flight.held) else { return };
        unread_with_run_again(&mut self.again_steered, thread, &mut flight.message, again);
        self.keep_unread(thread);
    }

    /// The message a held turn's harness never read goes back at the head
    /// of its queue (once), as for any turn that failed before its harness
    /// wrote anything: its turn is held no longer. `key` names the failure.
    /// `watched`: its harness's watch waits its failure out and resumes it
    /// with that message ([`Runner::keep_unanswered_as`]).
    pub(super) async fn give_back_unread(&mut self, thread: &ThreadId, key: &str, watched: bool) {
        if let Some(mut flight) = self.in_flight.remove(thread).filter(|flight| flight.held) {
            Box::pin(self.note_shown(thread, flight.since_seq, &mut flight.message)).await;
            let turn = self.thread(thread).await.and_then(|row| row.turn).map(|turn| turn.to_string()).unwrap_or_default();
            self.keep_unanswered_as(thread, &flight.message, flight.requeues, &format!("{turn}:{key}"), watched).await;
        }
    }

    /// `thread` parked (its project stopped, the record's `ThreadParked`
    /// at `event_seq`, `detail` its event's): its node is told to stop and
    /// end it ([`Runner::end_thread`]). A turn held at a limit loses
    /// nothing with it: the message its harness never read (in hand, or
    /// kept on disk by a hub restarted since, [`parked_unread`]), with what
    /// its run again carried (a steer folded in, and whose it was,
    /// [`let_go_stopped_run_again`]), goes back at the head of its queue,
    /// as do the words folded into a run again made with no unread message
    /// ([`parked_run_again_words`]); steers its node bounced follow it, and
    /// what was kept for it unsent comes after them, in order. Taken up
    /// again, the thread runs them; never twice: the hold is let go here
    /// (so a late stop of its run again, [`Runner::settle_stopped_start`],
    /// finds nothing in hand), and a run again that already wrote anything
    /// of its own, or a pure run-again prompt of the hub's, is never put
    /// back.
    pub(super) async fn park_thread(&mut self, thread: &ThreadId, event_seq: u64, detail: &serde_json::Value) {
        let view = self.transcripts.view(thread);
        let mut flight = if self.in_flight.get(thread).is_some_and(|flight| flight.held) { self.in_flight.remove(thread) } else { None };
        // Kept on disk only by a hub restarted while the turn was held:
        // the row is read for it alone.
        let unread_kept = view.as_ref().and_then(|view| view.retry.as_ref()).is_some_and(|kept| kept.unread.is_some());
        if flight.is_none() && unread_kept && detail["was"].as_str() == Some("running") {
            let last = self.thread(thread).await.and_then(|row| row.last_turn).map(|last| last.turn.to_string());
            flight = parked_unread(view.as_ref().and_then(|view| view.retry.as_ref()), last.as_deref());
            if let Some(flight) = &flight {
                let turn_words = view.as_ref().and_then(|view| view.retry.as_ref()).map(|kept| kept.turn_words.clone()).unwrap_or_default();
                note_restored(&mut self.again_steered, thread, &flight.message, turn_words);
            }
        }
        // What its run again carried, not handed to its node or not
        // answered by it yet.
        let mut parked_steer = None;
        let mut bounced_steer = None;
        match self.again.get(thread).map(|again| parked_again(&again.id)) {
            Some(ParkedAgain::Retry) => {
                if let Some(gone) = self.again.remove(thread) {
                    if flight.is_some() {
                        let_go_stopped_run_again(&mut self.again_steered, thread, true, flight.as_mut(), &gone);
                    } else {
                        let pure = self.is_pure_run_again_content(thread, &gone);
                        let senders = self.folded_in(thread, &gone);
                        self.clear_steered(thread, &gone.id);
                        let prompts: Vec<String> = self.run_again_prompts().iter().map(|prompt| (*prompt).to_owned()).collect();
                        if let Some((words, folded)) = parked_run_again_words(&prompts, &gone, &senders).filter(|_| !pure) {
                            steered_put(&mut self.again_steered, thread, &words.id, Steered { summary: None, folded, ..Default::default() });
                            parked_steer = Some(words);
                        }
                    }
                }
            }
            Some(ParkedAgain::Steer) => bounced_steer = self.again.remove(thread),
            Some(ParkedAgain::Other) | None => {}
        }
        // Its run again already wrote something of its own: what it was
        // run with was read, and is never run twice.
        if let Some(view) = view.as_ref().filter(|view| flight.is_some() && view.turn_open) {
            let (transcripts, id) = (self.transcripts.clone(), thread.clone());
            // Its last piece counts: the read stops short of the end it is told.
            let (started, ended) = (view.started_seq, view.last_seq.saturating_add(1));
            let wrote = tokio::task::spawn_blocking(move || turn_has_harness_output(&transcripts, &id, started, ended, None)).await.unwrap_or(true);
            if wrote {
                if let Some(gone) = flight.take() {
                    self.clear_steered(thread, &gone.message.id);
                }
            }
        }
        // A pure run-again prompt of the hub's goes with the turn.
        if flight.as_ref().is_some_and(|flight| self.is_pure_run_again_content(thread, &flight.message)) {
            if let Some(gone) = flight.take() {
                self.clear_steered(thread, &gone.message.id);
            }
        }
        // Held no longer: not run again, nor watched. What is kept of the
        // hold on disk goes only once the message is back in its queue
        // (below): a hub stopped in between still finds it there.
        self.retrying.remove(thread);
        self.limit_watch.release_held(thread);
        // A message handed to its node for the very turn this park ended,
        // and never begun (its files still copied as the park came), still
        // waits at the head of its queue: never taken for delivered as the
        // thread is asked for again ([`Runner::delivered`]), so it runs,
        // taken up again. Nor does a late stop of it
        // ([`Runner::settle_stopped_start`]) take it for a later hand-off.
        // What is kept of an earlier turn's hand-off, in a thread idle or
        // queued as it parked, is none of this park's: left as it is, and
        // the row is read only for a turn that ran ([`parked_unbegun`]).
        let mut unbegun = false;
        if let Some(view) = view.as_ref().filter(|view| flight.is_none() && detail["was"].as_str() == Some("running") && !view.turn_open && !view.sent.is_empty()) {
            let row = self.thread(thread).await;
            let last = row.as_ref().and_then(|row| row.last_turn.as_ref()).map(|last| last.turn.to_string());
            let head = row.as_ref().and_then(|row| row.queued.first()).map(|first| first.id.as_str());
            unbegun = parked_unbegun(&view.sent, view.turn_open, last.as_deref(), head);
        }
        if unbegun {
            self.transcripts.set(thread, Meta::Sent(String::new()));
            self.handed.remove(thread);
        }
        self.end_thread(thread, true).await;
        if let Some(mut flight) = flight {
            Box::pin(self.note_shown(thread, flight.since_seq, &mut flight.message)).await;
            self.unsee_project_pulse(thread, &flight.message.id);
            // One put back before keeps a `failed-` id and its count.
            let failed = flight.requeues > 0;
            if let Some(head) = self.requeue(thread, format!("{REQUEUE_PARKED}{thread}:parked:{event_seq}"), &flight.message, true, failed).await {
                if failed {
                    self.requeue_tries.insert(head, (thread.clone(), flight.requeues));
                }
            }
        }
        if view.as_ref().is_some_and(|view| view.retry.is_some()) {
            self.transcripts.set(thread, Meta::Retry(None));
        }
        if let Some(words) = parked_steer {
            self.requeue(thread, format!("{REQUEUE_PARKED}{thread}:parked-steer:{event_seq}"), &words, true, false).await;
        }
        if let Some(steer) = bounced_steer {
            self.requeue(thread, format!("{REQUEUE_PARKED}{thread}:parked-bounced:{event_seq}"), &steer, false, false).await;
        }
        self.drain_kept(thread).await;
        // What it was handed and never began waits in its queue with
        // nothing put back to ask for it: asked for now, it waits in line
        // behind its stopped project, and runs once that is started. Never
        // a thread that was not running as it parked: stopping took its
        // place in the queue on purpose.
        if unbegun {
            Box::pin(self.want(thread)).await;
        }
    }

    /// A held turn's own share of a tenth of the hub's interval, for its
    /// try: turns waiting on the same model come back apart.
    pub(super) fn wake_spread(&self, thread: &ThreadId, attempts: u32) -> Duration {
        spread(thread.as_str(), attempts, self.config.retry_ms / 10)
    }

    /// Held turns that wait on a model whose state just changed look
    /// again, rather than when their wait is up: in priority order (what a
    /// person waits on first, then claimed work, then background runs),
    /// one step apart within their own bounded share of a moment
    /// ([`crate::limit_watch::drain_delay`]), never all at once. One gone or
    /// no longer running takes no slot (its own wait settles it); a worker
    /// whose claims all settled ends here ([`Runner::fence_held`]). Each
    /// one woken has its live claims renewed for the default lease when
    /// its slot is scheduled, not when it comes
    /// ([`Runner::queue_parked_claim_renewals`]).
    pub(super) async fn wake_gated(&mut self, models: &[String]) {
        use crate::limit_watch::{drain_schedule, DrainSlot, RecoveryPriority};
        let woken: Vec<(ThreadId, u64, u32, Millis)> = self
            .retrying
            .iter()
            .filter(|(_, held)| held.held && held.gated.as_ref().is_some_and(|model| models.contains(model)))
            .map(|(thread, held)| (thread.clone(), held.seq, held.attempts, held.since))
            .collect();
        if woken.is_empty() {
            return;
        }
        let ids: Vec<ThreadId> = woken.iter().map(|(thread, ..)| thread.clone()).collect();
        let read = self
            .record
            .read(move |store| {
                let mut rows = HashMap::new();
                for id in &ids {
                    if let Some(row) = store.find::<Thread>(id.as_str())? {
                        rows.insert(id.clone(), row);
                    }
                }
                // The open claimed items alone, by the `claim_thread` index.
                let items: Vec<Item> = store.claimed_open_items()?;
                Ok::<_, StoreError>((rows, items))
            })
            .await
            .ok();
        let mut seqs = HashMap::new();
        let mut slots = Vec::new();
        for (thread, seq, attempts, since) in woken {
            let priority = match &read {
                Some((rows, items)) => {
                    // Gone, or no longer running: its own wait settles it,
                    // with no slot here.
                    let Some(row) = rows.get(&thread).filter(|row| row.state == ThreadState::Running) else { continue };
                    let person = self.person_waits(&thread, row);
                    // A worker whose claims all settled while it waited
                    // ends here, never woken into a slot.
                    if self.retrying.get(&thread).is_some_and(|held| fenced_by(&thread, person, &held.claims, items)) {
                        self.fence_held(&thread, seq).await;
                        continue;
                    }
                    // Woken with a whole default lease ahead of its live
                    // claims, by the items read above (as a limit watch's
                    // wake tops them up): its slot may come a while on.
                    if let Some(held) = self.retrying.get(&thread) {
                        let default = pill_proto::command::DEFAULT_ITEM_LEASE_MS;
                        self.queue_parked_claim_renewals(items, &thread, Some(&held.claims), self.clock.now(), default, default);
                    }
                    held_priority(Some(row), person, items)
                }
                None => RecoveryPriority::Claimed,
            };
            seqs.insert(thread.clone(), seq);
            slots.push(DrainSlot { thread, priority, held: true, since, attempts });
        }
        let (step, jitter, most) = (self.config.limit_drain_step_ms, self.config.limit_drain_jitter_ms, self.config.limit_drain_max_delay_ms);
        for (slot, after) in drain_schedule(slots, step, jitter, most) {
            let Some(seq) = seqs.remove(&slot.thread) else { continue };
            self.later(after, Msg::Wake { thread: slot.thread, seq });
        }
    }

    /// The message a held turn's harness never read, kept on disk with how
    /// it is held ([`KeptRetry::unread`]).
    pub(super) fn keep_unread(&self, thread: &ThreadId) {
        let Some(flight) = self.in_flight.get(thread).filter(|flight| flight.held) else { return };
        let Some(mut kept) = self.transcripts.view(thread).and_then(|view| view.retry) else { return };
        let turn_words = self.turn_words(thread, &flight.message.id);
        if kept.unread.as_ref() != Some(&flight.message) || kept.requeues != flight.requeues || kept.turn_words != turn_words {
            kept.turn_words = turn_words;
            kept.unread = Some(flight.message.clone());
            kept.requeues = flight.requeues;
            self.transcripts.set(thread, Meta::Retry(Some(Box::new(kept))));
        }
    }

    /// The message a held turn's harness never read is in its session after
    /// all (its harness said it wrote the prompt, `prompt_persisted`): what
    /// was kept of it on disk goes, so a hub restarted before the run again
    /// never holds it again ([`Runner::restore_unread`]) to send it twice.
    pub(super) fn forget_unread(&self, thread: &ThreadId) {
        let Some(mut kept) = self.transcripts.view(thread).and_then(|view| view.retry) else { return };
        if kept.unread.take().is_some() {
            kept.turn_words.clear();
            self.transcripts.set(thread, Meta::Retry(Some(Box::new(kept))));
        }
    }

    /// The message `thread`'s running turn was handed from its queue, kept on
    /// disk as it is in hand ([`crate::transcripts::KeptInFlight`]), so a hub
    /// restarted before that turn ends still has it
    /// ([`Runner::restore_unread`]). Only once its turn is known, and never
    /// one kept with its hold ([`Runner::keep_unread`]) or put back already.
    pub(super) fn keep_in_flight(&self, thread: &ThreadId) {
        let Some(flight) = self.in_flight.get(thread).filter(|flight| !flight.held && flight.requeued.is_none()) else { return };
        let Some(turn) = &flight.turn else { return };
        let kept = crate::transcripts::KeptInFlight { turn: turn.to_string(), message: flight.message.clone(), requeues: flight.requeues, since_seq: flight.since_seq, turn_words: self.turn_words(thread, &flight.message.id) };
        if self.transcripts.view(thread).is_none_or(|view| view.in_flight.as_deref() != Some(&kept)) {
            self.transcripts.set(thread, Meta::InFlight(Some(Box::new(kept))));
        }
    }

    /// What is kept on disk of the message a turn never held was handed goes
    /// ([`Runner::keep_in_flight`]).
    pub(super) fn forget_in_flight(&self, thread: &ThreadId) {
        if self.transcripts.view(thread).is_some_and(|view| view.in_flight.is_some()) {
            self.transcripts.set(thread, Meta::InFlight(None));
        }
    }

    /// The message `thread`'s turn was handed is no longer the hub's to hold
    /// or put back: its harness read it, it waits in its queue, or its turn
    /// is over. In memory and on disk, held or not, so no later look at the
    /// same turn, before a restart or after one, takes it up again
    /// ([`Runner::restore_unread`]).
    pub(super) fn let_go_unread(&mut self, thread: &ThreadId) {
        self.in_flight.remove(thread);
        self.forget_unread(thread);
        self.forget_in_flight(thread);
    }

    /// `thread`'s turn, ended at `seq` with its message (`message`, an id)
    /// unread, is held now ([`Runner::hold`]): it is run again with that
    /// message rather than told to carry on with what its harness never read.
    /// The message is kept with the hold from here on, and what its next run
    /// writes of it is looked for after this end. What it was told of its
    /// project was not read either: the run again is told it again.
    pub(super) fn held_unread(&mut self, thread: &ThreadId, seq: u64, message: &str) {
        if let Some(flight) = self.in_flight.get_mut(thread) {
            flight.held = true;
            flight.since_seq = seq;
        }
        self.keep_unread(thread);
        self.forget_in_flight(thread);
        self.unsee_project_pulse(thread, message);
    }

    /// `message`, which `thread`'s turn was handed and its harness never read
    /// before that turn failed for good at `seq`, waits at the head of the
    /// queue again, and is not tried again until something changes (a new
    /// message, an account signed in, the routing, a node), so it never runs
    /// round in a loop. Failed (`error`) on a limit or an outage its
    /// harness's watch waits out, it is kept for the watch, never let go.
    ///
    /// What is kept of it on disk goes once it waits there, and stays only
    /// where the record did not take it back
    /// ([`Runner::keep_unanswered_as`]).
    ///
    /// One that only says claims were taken, told for that turn alone
    /// ([`Runner::tells_turn_alone`]), is let go instead: put back, it would
    /// start the thread again. Kept for the watch all the same, which runs
    /// the thread again whatever it says: that run is told.
    pub(super) async fn put_back_unanswered(&mut self, thread: &ThreadId, seq: u64, message: &QueuedMessage, how: Option<wire::TurnEnd>, error: Option<&str>) {
        let flight = self.in_flight.remove(thread);
        let requeues = flight.as_ref().map_or(0, |flight| flight.requeues);
        let turn = self.thread(thread).await.and_then(|row| row.turn).map(|turn| turn.to_string()).unwrap_or_default();
        let watched = how != Some(wire::TurnEnd::Stopped) && self.keeps_watched(thread, error).await;
        match flight.and_then(|flight| flight.requeued) {
            Some(head) if !watched && self.tells_turn_alone(thread, &QueuedMessage { id: head.clone(), ..message.clone() }) => {
                self.dequeue_put_back(thread, head, Some(turn)).await;
                self.let_go_unread(thread);
            }
            // Put back already for a run once more that could not be cut: it
            // waits there, counted as put back.
            Some(head) => {
                let counted = if watched { requeues } else { requeues.saturating_add(1) };
                self.requeue_tries.insert(head.clone(), (thread.clone(), counted));
                self.refused.insert(thread.clone(), head);
                self.let_go_unread(thread);
            }
            None if !watched && self.tells_turn_alone(thread, message) => self.let_go_turn_words(thread, message),
            None => {
                self.keep_unanswered_as(thread, message, requeues, &format!("{turn}:{seq}"), watched).await;
            }
        }
    }

    /// `message` of `thread`'s, its turn failed for good, or its run again
    /// refused or cut short before it began ([`Runner::fail_turn_as`]), and
    /// told nothing but what was for that turn alone
    /// ([`Runner::tells_turn_alone`]), goes with it: in no queue, nor kept on
    /// disk. What else its turn was handed is told the next one again, as for
    /// a carry-on of the hub's own.
    pub(super) fn let_go_turn_words(&mut self, thread: &ThreadId, message: &QueuedMessage) {
        self.unsee_project_pulse(thread, &message.id);
        self.clear_steered(thread, &message.id);
        self.let_go_unread(thread);
        eprintln!("pill-hub: thread {thread}'s turn ended before it read that a claim of its was taken; that was only for that turn, and goes with it");
    }

    /// A held turn that waited past the hub's longest time fails with
    /// `why`, where it is seen. The message its harness never read goes back
    /// at the head of its queue (once), as for any turn that failed before
    /// its harness wrote anything, or goes with the turn
    /// ([`Runner::put_back_unanswered`]), and what was kept for it goes into
    /// the thread's next message.
    pub(super) async fn give_up_held(&mut self, thread: &ThreadId, seq: u64, why: String) {
        // The claims it held when first held go with it to its watch.
        let (stopped_at, claims) = self.retrying.remove(thread).map(|held| (held.stopped_at, held.claims)).unzip();
        // Held at a limit or an outage its harness's watch waits out: the
        // message is kept for the watch, never let go.
        let watched = self.keeps_watched(thread, Some(why.as_str())).await;
        let unread = self.in_flight.get(thread).filter(|flight| flight.held).map(|flight| flight.message.clone());
        match unread.filter(|message| !watched && self.tells_turn_alone(thread, message)) {
            Some(message) => self.let_go_turn_words(thread, &message),
            None => self.give_back_unread(thread, &format!("{seq}:waited"), watched).await,
        }
        self.drain_kept(thread).await;
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(why.clone()) });
        self.end_turn(thread, format!("turn-ended:{thread}:held-waited:{seq}"), HowEnded::Failed, Some(why.clone())).await;
        self.watch_stopped_holding(thread, seq, &why, false, stopped_at, claims).await;
    }

    /// A turn that could not start because the record did not answer what
    /// it starts from (`why`) waits, its message where it waits, and reads
    /// again ([`Msg::SigninRetry`]) after a wait that doubles each try from
    /// the hub's least to its most, within the tries and time any held turn
    /// is given. Past them it fails ([`Runner::fail_turn`]), its message
    /// still queued and refused until something changes; it is not watched
    /// for a limit. Nothing was granted or taken back for it, nor anything
    /// sent to its node.
    pub(super) async fn hold_signin(&mut self, thread: &ThreadId, message: &str, why: &str) {
        self.hold_start(thread, message, why, HoldFor::Record).await;
    }

    /// A turn that signs in through Pill's gateway ([`uses_gateway_auth`])
    /// while the gateway is not connected to the hub (it, or the hub, just
    /// restarted) is not started: it would only be refused a sign-in. It
    /// waits as a turn held for the record does ([`Runner::hold_signin`]),
    /// its message where it waits, and is dispatched again
    /// ([`Msg::SigninRetry`]) after a wait that doubles each try, never
    /// past [`GATEWAY_LINK_WAIT_MOST`], or at the hub's next tick once the
    /// gateway is back ([`Runner::wake_gateway_holds`]). It is held for as
    /// long as any held turn is, whatever its tries (they are many, and
    /// short), and is not watched for a limit: nothing is limited.
    pub(super) async fn hold_gateway_link(&mut self, thread: &ThreadId, message: &str) {
        self.hold_start(thread, message, "Pill's gateway is not connected to the hub yet", HoldFor::GatewayLink).await;
    }

    /// A turn of Codex Security whose API provider did not answer whether it
    /// is a pill-router ([`crate::codex_security::TurnCheck::Defer`]) waits
    /// as a turn held for the record does ([`Runner::hold_signin`]), its
    /// message where it waits, and the provider is asked again after as long
    /// as no answer is kept, doubled each try up to
    /// [`PROVIDER_ANSWER_WAIT_MOST`]. Neither refused nor failed meanwhile,
    /// so no node coming up tries it sooner. It is held for as long as any
    /// held turn is, whatever its tries, and is not watched for a limit.
    /// Past that it fails, not marked as lasting: whatever tries it again
    /// holds it as long again, so it never fails often. Held for the hub's
    /// `provider_notice_after_ms`, it is told of once
    /// ([`Runner::tell_provider_wait`]).
    pub(super) async fn hold_provider_answer(&mut self, thread: &ThreadId, message: &str, why: &str) {
        self.hold_start(thread, message, why, HoldFor::ProviderAnswer).await;
    }

    /// A turn whose thread would be taken to have got nowhere in its new
    /// harness by what the hub holds, its node having said it wrote more
    /// ([`Runner::put_back_before_dispatch`]), waits a moment for the rest,
    /// its message where it waits, and is dispatched again
    /// ([`Msg::SigninRetry`]). `false` once `message` has waited
    /// [`PIECES_WAITS_MOST`] times: its caller ends the wait. These waits are
    /// counted on their own: none is a try of what else a turn is held for.
    pub(super) fn hold_for_pieces(&mut self, thread: &ThreadId, message: &str) -> bool {
        let now = self.clock.now();
        let before = self.signin_held.get(thread).filter(|held| held.message == message).cloned();
        let behind = before.as_ref().map_or(0, |held| held.behind) + 1;
        if behind > PIECES_WAITS_MOST {
            eprintln!("pill-hub: warning: thread {thread}'s node never sent all it said it wrote; its turn starts from what came");
            return false;
        }
        if behind == 1 {
            eprintln!("pill-hub: thread {thread}'s turn waits for what its node wrote and has still to send, which may say its last handoff got somewhere");
        }
        let wait = signin_wait(behind, PIECES_WAIT_LEAST, PIECES_WAIT_MOST);
        let held = LeaseHold { hold: HoldFor::Pieces, behind, ..held_while_asked(before, message, now, now + wait.as_millis() as Millis) };
        self.signin_held.insert(thread.clone(), held);
        self.later(wait, Msg::SigninRetry { thread: thread.clone(), message: message.to_owned() });
        true
    }

    /// [`Runner::hold_signin`], [`Runner::hold_gateway_link`] and
    /// [`Runner::hold_provider_answer`].
    pub(super) async fn hold_start(&mut self, thread: &ThreadId, message: &str, why: &str, kind: HoldFor) {
        let now = self.clock.now();
        let before = self.signin_held.get(thread).filter(|held| held.message == message).cloned();
        let attempts = before.as_ref().map_or(0, |held| held.attempts) + 1;
        let since = before.as_ref().map_or(now, |held| held.since);
        let held_for = u64::try_from(now.saturating_sub(since)).unwrap_or(0);
        if (kind == HoldFor::Record && attempts > self.config.retry_tries_most) || held_for >= self.config.retry_for_most_ms {
            self.signin_held.remove(thread);
            let why = format!("the turn could not start: {why} (tried {} times over {}s)", attempts - 1, held_for / 1_000);
            eprintln!("pill-hub: warning: thread {thread}: {why}");
            self.fail_turn(thread, message, &why).await;
            return;
        }
        let (least, most) = (Duration::from_millis(self.config.retry_least_ms), Duration::from_millis(self.config.retry_most_ms));
        let wait = match kind {
            HoldFor::Record => signin_wait(attempts, least, most),
            HoldFor::GatewayLink => signin_wait(attempts, least, most.min(GATEWAY_LINK_WAIT_MOST)),
            HoldFor::ProviderAnswer => signin_wait(attempts, crate::codex_security::PROBE_UNVERIFIED_KEPT, PROVIDER_ANSWER_WAIT_MOST),
            // Counted and held on its own ([`Runner::hold_for_pieces`]).
            HoldFor::Pieces => signin_wait(attempts, PIECES_WAIT_LEAST, PIECES_WAIT_MOST),
        };
        let held = LeaseHold { message: message.to_owned(), attempts, since, until: now + wait.as_millis() as Millis, hold: kind, noticed: before.as_ref().is_some_and(|held| held.noticed), behind: before.map_or(0, |held| held.behind) };
        let untold = provider_wait_untold(&held, now, self.config.provider_notice_after_ms);
        self.signin_held.insert(thread.clone(), held);
        eprintln!("pill-hub: warning: thread {thread}'s turn was not started: {why}; nothing was granted or taken back; reading again in {}ms (attempt {attempts})", wait.as_millis());
        self.later(wait, Msg::SigninRetry { thread: thread.clone(), message: message.to_owned() });
        if kind == HoldFor::Record {
            self.watch_held(thread).await;
        }
        if untold && self.tell_provider_wait(thread, message, now.saturating_sub(since), why).await {
            if let Some(held) = self.signin_held.get_mut(thread).filter(|held| held.message == message) {
                held.noticed = true;
            }
        }
    }

    /// One notice of a turn that waits for its API provider to answer
    /// ([`Runner::hold_provider_answer`]), kept in the record under its
    /// thread's project for Hive and diagnostics (as
    /// [`quiet_undecided_notice`] is), keyed by the thread and the message
    /// held, so the record posts it once however often the hub restarts. An
    /// operational alert (`Actor::Hub`): never listed in the member's Inbox.
    /// Whether the record has it: not, it is posted at the next try.
    async fn tell_provider_wait(&self, thread: &ThreadId, message: &str, held_for: Millis, why: &str) -> bool {
        let row = self.thread(thread).await;
        let text = provider_wait_notice(row.as_ref(), held_for, why);
        let key = format!("provider-wait:{thread}:{message}");
        let project = row.and_then(|row| row.project);
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project, thread: Some(thread.clone()), supersedes: Vec::new() });
        match self.record.hub(format!("notice:{key}"), post).await {
            Ok(_) => true,
            Err(err) => {
                eprintln!("pill-hub: a notice could not be posted: {err}");
                false
            }
        }
    }

    /// Pill's gateway connected to the hub again: every turn held for it
    /// ([`Runner::hold_gateway_link`]) and not due yet is dispatched now,
    /// rather than at the end of its wait. Looked at on the hub's tick.
    pub(super) async fn wake_gateway_holds(&mut self) {
        if !self.gateway.as_ref().is_some_and(|gateway| gateway.view().link.connected) {
            return;
        }
        let now = self.clock.now();
        let due: Vec<(ThreadId, String)> = self.signin_held.iter().filter(|(_, held)| held.hold == HoldFor::GatewayLink && held.until > now).map(|(thread, held)| (thread.clone(), held.message.clone())).collect();
        for (thread, message) in due {
            self.on_signin_retry(thread, message).await;
        }
    }

    /// Whether `thread`'s turns sign in through Pill's gateway
    /// ([`uses_gateway_auth`]), as the record says now: its harness (`row`'s
    /// where given, else read; the hub's default where it names none), the
    /// workspace's routing and its accounts. False where the hub keeps no
    /// gateway (nothing of Pill's then stands between a harness and its
    /// sign-in), or where the record cannot be read: a refusal is then read
    /// as it always was.
    pub(super) async fn thread_uses_gateway(&self, thread: &ThreadId, row: Option<&Thread>) -> bool {
        if self.gateway.is_none() {
            return false;
        }
        let row = match row {
            Some(row) => Some(row.clone()),
            None => self.thread(thread).await,
        };
        let Some(harness) = row.as_ref().and_then(|row| row.harness.clone()).or_else(|| self.config.harness.clone()) else { return false };
        let role_id = row.as_ref().and_then(|r| r.role.clone());
        let wanted = row.as_ref().and_then(|r| r.model.clone());
        let read = self
            .record
            .read(move |store| {
                let role = match &role_id {
                    Some(role) => store.find::<pill_proto::Role>(role.as_str())?,
                    None => None,
                };
                let model_row = match &wanted {
                    Some(model) => store.find::<pill_proto::Model>(model)?,
                    None => None,
                };
                Ok((store.find::<Workspace>(WORKSPACE_KEY)?, store.all::<pill_proto::Account>()?, role, model_row))
            })
            .await;
        let Ok((workspace, accounts, role, model_row)) = read else { return false };
        let pill_router = workspace.as_ref().and_then(|w| w.pill_router.clone());
        let routing = workspace.map(|w| w.routing).unwrap_or_default();
        // A multi-source harness's turn on the source it ran on: its
        // thread's pin, else its role's.
        let model = row.as_ref().and_then(|r| r.model.clone());
        let source = row.as_ref().and_then(|r| super::context::pinned_source(r, role.as_ref(), model.as_deref()));
        let routing = pill_proto::api::routing_for_turn_of(&harness, model_row.as_ref(), model.as_deref(), source.as_deref(), &routing, &accounts, pill_router.as_ref());
        uses_gateway_auth(&harness, &routing, &accounts)
    }

    /// The record could not be asked for `thread`'s turn: the store failed
    /// reading (`why`) its row (`message` None) or what admitting the head
    /// of its queue (`message`) reads. It is asked again
    /// ([`Msg::WantRetry`]) after a wait that doubles each try from the
    /// hub's least to its most ([`want_step`]). Past the tries and time any
    /// held turn is given, it is asked for no more: no turn was admitted,
    /// so none is failed, and the member is told. Where its head was read,
    /// that message stays queued and refused until something changes; a
    /// give-up while only its row could not be read refuses nothing, and
    /// whatever asks next starts a fresh budget.
    pub(super) async fn hold_want(&mut self, thread: &ThreadId, message: Option<&str>, why: &str) {
        let now = self.clock.now();
        // Its row unread again while a wait already runs: that wait's timer
        // asks again; no second one, no extra try.
        if message.is_none() && self.want_held.get(thread).is_some_and(|held| held.until > now) {
            return;
        }
        let least = Duration::from_millis(self.config.retry_least_ms);
        let most = Duration::from_millis(self.config.retry_most_ms);
        let generation = self.want_gen + 1;
        match want_step(self.want_held.get(thread), message, now, self.config.retry_tries_most, self.config.retry_for_most_ms, least, most, generation) {
            WantStep::GiveUp { message, tries, since, held_for } => {
                self.want_held.remove(thread);
                eprintln!("pill-hub: warning: thread {thread}: a turn could not be asked for: {why} (tried {tries} times over {}s)", held_for / 1_000);
                let why = why.trim_end_matches(['.', ' ']);
                let (text, key) = match &message {
                    Some(message) => {
                        self.refused.insert(thread.clone(), message.clone());
                        (
                            format!("A turn in thread {thread} could not be asked for: the hub could not read what it needs to start it ({why}). {FAILED_QUEUED}"),
                            format!("turn-want-refused:{thread}:{message}"),
                        )
                    }
                    None => (format!("A turn in thread {thread} could not be asked for: the hub could not read the thread ({why})."), format!("turn-want-refused:{thread}:{since}")),
                };
                self.notice(text, key, Some(thread)).await;
            }
            WantStep::Wait(held, wait) => {
                self.want_gen = generation;
                let (attempts, message) = (held.attempts, held.message.clone());
                self.want_held.insert(thread.clone(), held);
                eprintln!("pill-hub: warning: thread {thread}: a turn could not be asked for: {why}; asking again in {}ms (attempt {attempts})", wait.as_millis());
                self.later(wait, Msg::WantRetry { thread: thread.clone(), message, generation });
            }
        }
    }

    /// Time to ask again for `thread`'s turn ([`Runner::hold_want`]), where
    /// it is still held for the same message, by the same wait
    /// ([`want_retry_due`]): whatever happened meanwhile (admitted,
    /// cancelled, ended, or asked again on a wait of its own) left this
    /// timer nothing to do.
    pub(super) async fn on_want_retry(&mut self, thread: ThreadId, message: Option<String>, generation: u64) {
        if !want_retry_due(self.want_held.get(&thread), message.as_deref(), generation) {
            return;
        }
        if let Some(held) = self.want_held.get_mut(&thread) {
            held.until = 0;
        }
        Box::pin(self.want(&thread)).await;
    }

    /// The record turned `thread`'s admission (`message`, its head) away
    /// only because it is frozen for a move's copy: held ([`thaw_hold`]),
    /// so nothing else asks meanwhile, and asked for again
    /// ([`Msg::WantRetry`]) once the record thaws, as a channel's message
    /// waits ([`crate::record::Record::thawed`]). The wait runs off the
    /// runner's loop. A copy demoted instead never asks: the hub went with
    /// the snapshot, and this record admits nothing more.
    pub(super) fn hold_thaw(&mut self, thread: &ThreadId, message: &str) {
        let generation = self.want_gen + 1;
        self.want_gen = generation;
        let held = thaw_hold(self.want_held.get(thread), message, self.clock.now(), generation);
        self.want_held.insert(thread.clone(), held);
        eprintln!("pill-hub: thread {thread}: the hub is being copied for its move; its turn is asked for once the copy is done");
        let (record, tx, thread, message) = (self.record.clone(), self.tx.clone(), thread.clone(), message.to_owned());
        tokio::spawn(async move {
            if record.thawed().await {
                let _ = tx.send(Msg::WantRetry { thread, message: Some(message), generation });
            }
        });
    }

    /// Something that may let a held admission be read came: every
    /// admission held for the record, not due yet, is asked for now rather
    /// than at the end of its wait. `Some(node)`: that node came back, for
    /// a thread it runs or that no node runs yet, as its coming back asked
    /// for it before it was held. `None`: a record change that may repair
    /// what admitting reads (an account usable again, the routing,
    /// pill-router or what a thread runs on: [`super::AfterBatch`]), for
    /// every thread. Nothing while the record is frozen for a move's copy:
    /// it admits nothing till it thaws, and the thaw asks by itself.
    pub(super) async fn wake_want_holds(&mut self, node: Option<&NodeId>) {
        if self.record.is_frozen() {
            return;
        }
        let now = self.clock.now();
        let due: Vec<(ThreadId, Option<String>, u64)> = self
            .want_held
            .iter()
            .filter(|(thread, held)| held.until > now && node.is_none_or(|node| self.transcripts.view(thread).and_then(|view| view.runner()).is_none_or(|runner| runner == *node)))
            .map(|(thread, held)| (thread.clone(), held.message.clone(), held.generation))
            .collect();
        for (thread, message, generation) in due {
            self.on_want_retry(thread, message, generation).await;
        }
    }

    /// Time to read again what `thread`'s held turn starts from: dispatched
    /// again, where it still waits on that read (not stopped meanwhile).
    pub(super) async fn on_signin_retry(&mut self, thread: ThreadId, message: String) {
        match self.signin_held.get_mut(&thread) {
            Some(held) if held.message == message => held.until = 0,
            _ => return,
        }
        self.dispatch(&thread, None, false).await;
    }
}

/// Whether what is kept of the message a parked thread's node was last
/// handed (`sent`, [`sent_parts`]) is one it never began, for the very turn
/// its park ended (`last`, the record's `last_turn`), that still heads its
/// queue (`head`) ([`Runner::park_thread`]). Never one kept of an earlier
/// turn, one named for no turn, a carry-on kept apart from the queue, nor
/// one whose turn opened.
pub(super) fn parked_unbegun(sent: &str, turn_open: bool, last: Option<&str>, head: Option<&str>) -> bool {
    let (turn, message) = sent_parts(sent);
    !turn_open && !message.is_empty() && turn.is_some() && turn == last && head == Some(message)
}

#[cfg(test)]
mod status_tests {
    use super::*;

    /// A 401 is read whole: a longer number that begins with it is no
    /// sign-in refused, in Claude Code's own headline or as any status.
    #[test]
    fn a_longer_number_is_no_401() {
        for said in [
            "Failed to authenticate. API Error: 401",
            "Failed to authenticate. API Error: 401 invalid x-api-key",
            "Failed to authenticate. API Error: 401: invalid x-api-key",
            "API Error: 401",
            "API Error: 401 {\"type\":\"error\"}",
            "HTTP 4010, then HTTP 401",
            "upstream answered status 401",
            "upstream answered (401)",
        ] {
            assert!(signin_refused(said), "{said}");
        }
        for said in [
            "Failed to authenticate. API Error: 4010",
            "Failed to authenticate. API Error: 4010 closed by the relay",
            "Failed to authenticate. API Error: 4010, once API Error: 401",
            "API Error: 4010 closed by the relay",
            "upstream answered status 4011",
            "upstream answered status: 40100",
            "upstream answered status=4012",
            "HTTP 4013 from the relay",
        ] {
            assert!(!signin_refused(said), "{said}");
        }
    }
}

#[cfg(test)]
mod reset_after_tests {
    use super::*;

    /// Google's `reset after <duration>` (compact `2h32m0s`, as the gateway
    /// reads it) names the wait; the phrases read before still are.
    #[test]
    fn googles_reset_after_names_its_wait() {
        const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
        assert_eq!(retry_after(QUOTA), Some(Duration::from_secs(9_120)));
        assert_eq!(retry_after("Your quota will reset after 5h0m0s."), Some(Duration::from_secs(5 * 3_600)));
        assert_eq!(retry_after("reset after 2m10s"), Some(Duration::from_secs(130)));
        assert_eq!(retry_after("reset after 10s"), Some(Duration::from_secs(10)));
        assert_eq!(retry_after("RESET AFTER 1h2m3s"), Some(Duration::from_secs(3_723)));
        assert_eq!(retry_after("the quota resets after 45 minutes"), Some(Duration::from_secs(45 * 60)));
        assert_eq!(retry_after_at("quota will reset after 2026-12-10T12:00:00Z", chrono::DateTime::parse_from_rfc3339("2026-12-10T11:00:00Z").unwrap().timestamp_millis()), Some(Duration::from_secs(3_600)));
        assert_eq!(retry_after("your quota will reset after a while"), None);
        // Unchanged: the phrases read before.
        assert_eq!(retry_after("Your limit will reset in 51 minutes, 9 seconds."), Some(Duration::from_secs(51 * 60 + 9)));
        assert_eq!(retry_after("please retry after 2m"), Some(Duration::from_secs(120)));
        assert_eq!(retry_after("resets in 2d"), Some(Duration::from_secs(2 * 86_400)));
    }
}

#[cfg(test)]
mod relay_arrival_tests {
    use super::*;

    /// What the gateway answered in production (`bugs/triage` 80773).
    const INCIDENT: &str = r#"{"error":{"code":"bad_request","message":"pill.dev gateway: the request did not arrive within 30 s: nothing more of it came for that long","origin":"gateway","param":null,"type":"invalid_request_error"}}"#;

    /// A request that stalled on its way to the gateway, as the gateway or
    /// the tunnel says it, is Pill's own relay away: run again on a fresh
    /// process, never held, watched nor blamed on the provider's account.
    #[test]
    fn a_request_that_stalled_on_its_way_runs_again_as_the_relays_fault() {
        let slowly = INCIDENT.replace("nothing more of it came for that long", "it came too slowly to be waited for");
        let printed = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(INCIDENT).unwrap()).unwrap();
        // Gemini's shape of it (`pill-gateway`'s `format/gemini.rs`).
        let gemini = serde_json::to_string_pretty(&serde_json::json!({"error": {
            "code": 400,
            "message": "pill.dev gateway: the request did not arrive within 30 s: nothing more of it came for that long",
            "status": "INVALID_ARGUMENT",
            "details": [{"reason": "bad_request", "origin": "gateway"}],
        }}))
        .unwrap();
        for said in [
            INCIDENT.to_owned(),
            slowly.clone(),
            format!("HTTP 400: {INCIDENT}"),
            format!("API Error: 400 {slowly}"),
            format!("unexpected status 400 Bad Request: {INCIDENT}, url: http://127.0.0.1:4100/v1/responses"),
            format!("API Error: 400 {}", INCIDENT.replace('"', "\\\"")),
            format!("API Error: 400 {printed}"),
            format!("unexpected status 400 Bad Request:\n{printed}"),
            format!("unexpected status 400 Bad Request:\r\n{INCIDENT}"),
            format!("API Error: 400 {printed}\n$ cat notes.md\n{{\"error\":{{\"message\":\"other\"}}}}"),
            format!("API Error: 400 {gemini}"),
            printed.clone(),
            "API Error: 400 pill.dev gateway: the request did not arrive within 30 s: nothing more of it came for that long".to_owned(),
            "no more of the sandbox's request body came for 25 s".to_owned(),
            "the gateway did not answer: client error (SendRequest): the sandbox's request body was cut off".to_owned(),
            r#"{"type":"error","error":{"type":"gateway_tunnel","origin":"gateway","message":"no more of the sandbox's request body came for 25 s"}}"#.to_owned(),
            r#"API Error: 502 {"type":"error","error":{"type":"gateway_tunnel","origin":"gateway","message":"no more of the sandbox's request body came for 25 s"}}"#.to_owned(),
            format!("API Error: 400 prompt is too long (compacting the conversation to recover failed: API Error: 400 {INCIDENT})"),
        ] {
            assert!(local_gateway_relay_fault(&said), "{said}");
            assert_eq!(transient_resume_kind(&said), Some(ResumeKind::GatewayRelay), "{said}");
            assert_eq!(failure_class(&said), FailureClass::Terminal, "{said}");
            assert!(!retryable(&said), "{said}");
            assert!(!limit_stop(&said) && !outage_stop(&said) && !limit_of_account(&said) && !signin_refused(&said), "{said}");
        }
    }

    /// Every other refusal is what it was: a `400` of the request itself,
    /// the gateway's own too; and a headline with a cause of its own,
    /// whatever is quoted below it.
    #[test]
    fn a_refusal_that_is_no_late_request_is_read_as_before() {
        let bad = r#"{"error":{"code":"bad_request","message":"pill.dev gateway: the request's body could not be read","origin":"gateway","param":null,"type":"invalid_request_error"}}"#;
        for refused in [
            r#"API Error: 400 {"type":"error","error":{"type":"invalid_request_error","message":"messages: at least one message is required"}}"#.to_owned(),
            bad.to_owned(),
            format!("API Error: 400 {bad}"),
            // The words with nothing of the gateway's beside them.
            "API Error: 400 the request did not arrive within 30 s".to_owned(),
            "API Error: 400 Bad Request\ngrep: pill.dev gateway: the request did not arrive within 30 s".to_owned(),
            // The tunnel's words below a refusal.
            "API Error: 400 Bad Request\nno more of the sandbox's request body came for 25 s".to_owned(),
        ] {
            assert!(!local_gateway_relay_fault(&refused), "{refused}");
            assert_eq!(transient_resume_kind(&refused), None, "{refused}");
        }
        // The gateway's answer merely quoted: under a bare `400` that opens no
        // JSON, or after a provider's own JSON, which says no message.
        let printed = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(INCIDENT).unwrap()).unwrap();
        for own in [
            "API Error: 400 Bad Request",
            "API Error: 400",
            "HTTP 400 Bad Request\n$ cat triage.md",
            "API Error: 400 Bad Request:\n$ cat triage.md",
            "API Error: 400 {\n  \"error\": {\n    \"type\": \"invalid_request_error\"\n  }\n}",
            "API Error: 400 {\n  \"type\": \"error\"\n}\n$ cat triage.md",
            "API Error: 400 {\"error\":{\"code\":400}}",
            "unexpected status 400 Bad Request:\n{\n  \"error\": {\"code\": 400}\n}",
            // Cut short: whose the rest is, nothing says.
            "API Error: 400 {\n  \"error\": {",
        ] {
            for quoted in [INCIDENT, printed.as_str()] {
                let (other, over) = (format!("{own}\n{bad}"), format!("{own}\n{quoted}"));
                assert!(!local_gateway_relay_fault(&over), "{over}");
                assert_eq!(transient_resume_kind(&over), None, "{over}");
                assert_eq!(failure_class(&over), failure_class(&other), "{over}");
            }
        }
        // The provider's words, with no `origin` of the gateway's in its JSON.
        let unsigned = printed.replace("\"origin\": \"gateway\"", "\"origin\": \"provider\"");
        assert_ne!(unsigned, printed);
        assert!(!local_gateway_relay_fault(&format!("API Error: 400 {unsigned}\n{INCIDENT}")));
        for headline in ["401 Unauthorized", "402 Payment Required", "403 Forbidden", "404 Not Found", "405 Method Not Allowed", "413 Payload Too Large", "422 Unprocessable Entity", "429 Too Many Requests", "529 Overloaded", "Claude AI usage limit reached"] {
            // Read as with any other `400` of the gateway's quoted there.
            let (other, over) = (format!("API Error: {headline}\n{bad}"), format!("API Error: {headline}\n{INCIDENT}"));
            assert!(!local_gateway_relay_fault(&over), "{over}");
            assert_eq!(transient_resume_kind(&over), None, "{over}");
            assert_eq!(failure_class(&over), failure_class(&other), "{over}");
            assert_eq!(limit_stop(&over), limit_stop(&other), "{over}");
        }
        // A `400` that says its own cause, on its first line or printed over
        // several, is read by that cause, whatever it quotes below.
        let overflow = r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 210000 tokens > 200000 maximum"}}"#;
        let history = r#"{"type":"error","error":{"type":"invalid_request_error","message":"messages.3: `tool_use` ids were found without `tool_result` blocks immediately after: toolu_01"}}"#;
        assert_eq!(transient_resume_kind(&format!("API Error: 400 {history}")), Some(ResumeKind::PoisonedHistory));
        for own in [overflow, history] {
            let printed = serde_json::to_string_pretty(&serde_json::from_str::<serde_json::Value>(own).unwrap()).unwrap();
            for headline in [format!("API Error: 400 {own}"), format!("API Error: 400 {printed}")] {
                let (other, over) = (format!("{headline}\n$ cat triage.md\n{bad}"), format!("{headline}\n$ cat triage.md\n{INCIDENT}"));
                assert!(!local_gateway_relay_fault(&over), "{over}");
                assert_ne!(transient_resume_kind(&over), Some(ResumeKind::GatewayRelay), "{over}");
                assert_eq!(transient_resume_kind(&over), transient_resume_kind(&other), "{over}");
                assert_eq!(failure_class(&over), failure_class(&other), "{over}");
            }
        }
        // An overflow is one still, and is not run again as it is.
        let over = format!("API Error: 400 {overflow}\n{INCIDENT}");
        assert!(context_overflow(&over), "{over}");
        assert_eq!(transient_resume_kind(&over), None, "{over}");
        // Nor a context refused, or no account with room, said beside it.
        for vetoed in [
            format!("upstream returned an empty completion on 2 targets; not trying further targets\n{INCIDENT}"),
            format!("{INCIDENT}\npill.dev gateway: every account that serves `m` is at a limit"),
            format!("{INCIDENT}\nmore than 64 gateway requests in flight"),
        ] {
            assert!(!local_gateway_relay_fault(&vetoed), "{vetoed}");
        }
    }
}
