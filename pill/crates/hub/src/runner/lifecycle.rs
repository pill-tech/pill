//! A turn's marks and life: ends, requeues, resumes, stale and quiet turns, reconcile.

use super::*;
use pill_proto::{RowRef, TurnId};
use crate::transcripts::{AdoptedTurn, HandoffLook, HandoffLooked, PendingRecovery};

/// How a turn ended, as the record says it.
pub(crate) fn how_of(outcome: TurnOutcome) -> HowEnded {
    match outcome {
        TurnOutcome::Completed => HowEnded::Completed,
        TurnOutcome::Interrupted => HowEnded::Interrupted,
        TurnOutcome::Failed => HowEnded::Failed,
    }
}

/// Whether a turn's end is a failure (not one stopped, nor cut) on its
/// node's own Cloud Code proxy refusing a lease that lapsed there before the
/// hub's renewal came ([`crate::grant_broker::is_local_lease_expired`]):
/// that lease is invalidated before the turn runs again.
pub(super) fn expired_lease_failure(outcome: TurnOutcome, how: Option<wire::TurnEnd>, error: Option<&str>) -> bool {
    outcome == TurnOutcome::Failed && !matches!(how, Some(wire::TurnEnd::Stopped | wire::TurnEnd::Cut)) && error.is_some_and(crate::grant_broker::is_local_lease_expired)
}

/// What a turn's end its node wrote says beside what a view keeps of it
/// ([`Runner::end_said`]): the grant the turn ran on, and whether its harness
/// wrote the prompt into its session before it failed.
#[derive(Default)]
struct EndSaid {
    grant: Option<wire::TurnGrant>,
    prompt_persisted: bool,
}

/// Why the hub ended a turn whose message its node took and never ran.
const GHOST_WHY: &str = "the turn never started";

/// What a stale-`Running` watch is kept under, in place of a message.
pub(super) const STALE: &str = "reconcile-stale-";

/// Why a turn that ran in the record and nowhere else was ended.
const STALE_WHY: &str = "its node showed no running turn for it";

/// Whether a turn's harness wrote anything of its own between the piece
/// that starts it (`started`) and the one that ends it (`ended`): words,
/// thinking, an action, an ask, changes, a helper, a page or a compaction.
/// The message it was handed, notices and turn marks are not its own. Only
/// pieces after the last turn mark before `ended` count, so a start never
/// written leaves an earlier turn's output out. False when no start is
/// known; true when the last start is after this end (the next turn has
/// begun), so nothing is run twice.
///
/// A turn that failed (`error`) on a provider error its harness streamed as
/// its reply ([`streamed_error`], B96/B97) and wrote nothing else, its words
/// that error and only it, wrote nothing of its own: its harness failed
/// before it did any work, and never read its message.
pub(crate) fn turn_has_harness_output(transcripts: &Transcripts, thread: &ThreadId, started: u64, ended: u64, error: Option<&str>) -> bool {
    // Unread, it is taken to have written: nothing is run twice.
    harness_output_read(transcripts, thread, started, ended, error).unwrap_or(true)
}

/// [`turn_has_harness_output`], or `None` where that is not known: the next
/// turn has begun, or the pieces could not be read.
pub(crate) fn harness_output_read(transcripts: &Transcripts, thread: &ThreadId, started: u64, ended: u64, error: Option<&str>) -> Option<bool> {
    if started == 0 {
        return Some(false);
    }
    if started > ended {
        return None;
    }
    // A turn longer than this has written something.
    const MOST: u64 = 4_000;
    if ended - started > MOST {
        return Some(true);
    }
    let pieces = transcripts.read(thread, started.saturating_sub(1), (ended - started + 1) as usize, false).ok()?;
    Some(harness_wrote(&pieces, ended, error))
}

/// How a harness's error says its agent ended the turn on a provider error
/// it streamed as its reply (B96, B97): `<agent> ended the turn on a
/// provider error: <its words>`.
pub(super) const STREAMED_ERROR: &str = " ended the turn on a provider error: ";

/// Why a run again after a passing fault is let go, its worker's
/// claims settled while it waited ([`Runner::fence_resumed`]).
pub(super) const RESUME_FENCED: &str = "its item's claim was settled or taken back while it waited to run again after a passing fault, so it is not run again";

/// Why a pickup kept for its node or the hub to come back is let go, its
/// worker's claims settled while it waited ([`Runner::fence_pickup`]).
pub(super) const PICKUP_FENCED: &str = "its item's claim was settled or taken back while it waited to be picked up again, so it is not picked up again";

/// The words a harness streamed as its reply when it ended the turn on a
/// provider error ([`STREAMED_ERROR`]), trimmed, from the turn's error. Only
/// the error's headline (its first line) says so, never words after it.
pub(super) fn streamed_error(error: &str) -> Option<&str> {
    let first = error.lines().next().unwrap_or_default();
    let at = first.find(STREAMED_ERROR)? + STREAMED_ERROR.len();
    Some(error[at..].trim()).filter(|said| !said.is_empty())
}

/// Whether `words`, all a turn's harness streamed, are the lost harness
/// process `error` says it failed on ([`super::retry::connection_lost`]): the
/// error's words open them. Its harness read them as nothing else before it
/// said so. A node holds them back now; an older one streams them.
pub(super) fn lost_connection_streamed(error: &str, words: &str) -> bool {
    super::retry::connection_lost(error) && streamed_error(error).is_some_and(|said| words.trim_start().starts_with(said))
}

/// The most pieces read for a message its node took and never began a turn
/// for ([`Runner::say_taken_unbegun`]): past them it is taken as written.
const TAKEN_READ_MOST: usize = 500;

/// Whether `piece` is a message that says `text`: the hub's carry-on (one of
/// `prompts`) as it was handed too, which names its thread's jobs in the
/// turn's frame alone ([`Runner::words_handed`]). `carried`: the message's
/// files, where it has any: the same words written without those very files
/// are not it, so files that joined it later are never taken for shown.
pub(super) fn wrote_message(piece: &wire::EntryFrame, text: &str, carried: &[pill_proto::AttachmentMeta], prompts: &[String]) -> bool {
    let plain = |said: &str| with_active_jobs(said, prompts, None);
    let with_its_files = |files: &[pill_proto::transcript::MessageFile]| carried.is_empty() || carried.iter().map(|att| &att.id).eq(files.iter().map(|file| &file.id));
    matches!(&piece.entry, Some(pill_proto::transcript::EntryBody::Message { text: said, files, .. }) if with_its_files(files) && (said == text || plain(said) == plain(text)))
}

/// Whether the pieces of `thread`'s transcript after `since`, up to `upto`,
/// show `message` ([`wrote_message`]): what a turn handed
/// it as the transcript stood at `since` wrote of it, before its start mark
/// or with none at all (refused by its node before it began). Not known (it
/// could not be read, or is not among the first [`TAKEN_READ_MOST`]) reads
/// as not shown: a message is shown twice rather than never. This reads the
/// disk: call it off the async threads.
pub(super) fn message_shown(transcripts: &Transcripts, thread: &ThreadId, since: u64, upto: u64, message: &QueuedMessage, prompts: &[String]) -> bool {
    transcripts.read(thread, since, TAKEN_READ_MOST, false).is_ok_and(|pieces| shows_message(&pieces, upto, message, prompts))
}

/// [`message_shown`] over the pieces read.
pub(super) fn shows_message(pieces: &[wire::EntryFrame], upto: u64, message: &QueuedMessage, prompts: &[String]) -> bool {
    pieces.iter().take_while(|piece| piece.seq <= upto).any(|piece| !piece.retract && wrote_message(piece, &message.text, &message.attachments, prompts))
}

/// [`turn_has_harness_output`] over the pieces read. Words and thinking a
/// retried request took back are kept as pieces with nothing in them
/// (`retract`), so a turn whose only words were taken back wrote nothing:
/// a failed one leaves its message unanswered, to be run again.
pub(super) fn harness_wrote(pieces: &[wire::EntryFrame], ended: u64, error: Option<&str>) -> bool {
    use pill_proto::transcript::EntryBody;
    // Anything of its own but words, and its words, since the last turn mark.
    let mut other = false;
    let mut words: Option<String> = None;
    for piece in pieces {
        if piece.seq >= ended {
            break;
        }
        if piece.turn.is_some() {
            // Another turn's mark: what came before it was not this turn's.
            other = false;
            words = None;
            continue;
        }
        match &piece.entry {
            Some(EntryBody::Text { text }) => words.get_or_insert_with(String::new).push_str(text),
            Some(
                EntryBody::Thinking { .. }
                | EntryBody::Action { .. }
                | EntryBody::Ask { .. }
                | EntryBody::Changes { .. }
                | EntryBody::Helper { .. }
                | EntryBody::Page { .. }
                | EntryBody::Compaction { .. },
            ) => other = true,
            _ => {}
        }
    }
    match words {
        _ if other => true,
        None => false,
        // Its words were only its node refusing a rotated-out lease, which
        // the error may say in another envelope than it streamed.
        Some(words) if error.is_some_and(crate::grant_broker::is_local_lease_rotated) && crate::grant_broker::only_lease_rotated(&words) => false,
        // Its words were only agy's lost connection, of which the error keeps
        // the first line and none of the stderr streamed below it.
        Some(words) if error.is_some_and(|error| lost_connection_streamed(error, &words)) => false,
        // Its words were only the provider error it ended the turn on.
        Some(words) => error.and_then(streamed_error).is_none_or(|said| words.trim() != said),
    }
}

/// How many pieces before a turn's start its opening message is looked for
/// in ([`silent_untouched`]): the node puts it right above the start.
const OPENER_WITHIN: u64 = 32;

/// The steers sent into one turn, by their words: what tells a steer from
/// the message that opened the turn in the thread's list, which names
/// neither ([`silent_untouched`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TurnSteers {
    /// Kept past the turn: the node's engine sends one its harness never
    /// took again itself, as a turn of its own.
    pub(super) durable: Vec<String>,
    /// Only for the turn (the hub's nudge or reminder, another thread's
    /// question): the engine drops one its harness never took.
    pub(super) turn_only: Vec<String>,
}

impl TurnSteers {
    /// The kinds of the record's events that say so ([`Self::of`]).
    pub(super) const KINDS: [EventKind; 4] = [EventKind::ThreadSteered, EventKind::ThreadPeerAsked, EventKind::ThreadPeerAnswered, EventKind::ThreadPeerUnanswered];

    /// Those the record's `events` of a thread ([`Self::KINDS`]) say went
    /// into `turn`, and the hub's own `nudge`, which the record holds no
    /// words of. One not said to be only for its turn is durable
    /// ([`ephemeral_of`]). So is what came back for a question the turn
    /// asked, listed in the words the hub steers it in
    /// ([`peer_answer_text`]): the event keeps the bare answer.
    pub(super) fn of(events: &[pill_proto::Event], turn: &TurnId, nudge: &str) -> TurnSteers {
        let mut steers = TurnSteers { turn_only: vec![nudge.to_owned()], ..TurnSteers::default() };
        for event in events.iter().filter(|event| event.detail["turn"].as_str() == Some(turn.as_str())) {
            let Some(text) = event.detail["text"].as_str().map(str::to_owned) else { continue };
            match event.kind {
                EventKind::ThreadSteered if !ephemeral_of(&event.detail) => steers.durable.push(text),
                EventKind::ThreadSteered | EventKind::ThreadPeerAsked => steers.turn_only.push(text),
                EventKind::ThreadPeerAnswered | EventKind::ThreadPeerUnanswered => {
                    let said = |key: &str| event.detail[key].as_str().unwrap_or_default();
                    steers.durable.push(peer_answer_text(said("question"), said("by"), event.kind == EventKind::ThreadPeerAnswered, &text));
                }
                _ => {}
            }
        }
        steers
    }
}

/// Whether the turn that began at piece `started` and failed at `ended` had
/// nothing done in it and nothing steered into it that outlives it, over the
/// pieces read from [`OPENER_WITHIN`] before its start: its harness wrote
/// nothing ([`harness_wrote`]), and at most one message (the one that opened
/// it) is there since the turn before it ended. A second one is a steer,
/// which the node's engine sends again itself where its harness never took
/// it. So is the first in a turn whose own message was shown before it
/// (`shown_before`, [`ThreadView::sent_silent`]): its node writes none. So is
/// any the record says was steered into it (`steers`), alone too: the opener
/// may be listed inside the turn before, where it came while that one ran.
/// One only for the turn counts for nothing: the engine drops it.
pub(super) fn silent_untouched(pieces: &[wire::EntryFrame], started: u64, ended: u64, error: Option<&str>, shown_before: bool, steers: &TurnSteers) -> bool {
    use pill_proto::transcript::EntryBody;
    let mut messages = 0;
    let mut steered = false;
    for piece in pieces.iter().take_while(|piece| piece.seq < ended) {
        if piece.turn.is_some() && piece.seq != started {
            // Another turn's mark: what came before it was not this turn's.
            (messages, steered) = (0, false);
        } else if let Some(EntryBody::Message { text, .. }) = &piece.entry {
            // The same words sent both ways are read as the steer that
            // stays: a turn left to the engine is never run twice.
            if steers.durable.contains(text) {
                steered = true;
            } else if !steers.turn_only.contains(text) {
                messages += 1;
            }
        }
    }
    !steered && messages <= usize::from(!shown_before) && !harness_wrote(pieces, ended, error)
}

/// `more` added to `tags`: each tag once, and no more than a message carries.
pub(super) fn merge_tags(tags: &mut Vec<pill_proto::TurnMention>, more: &[pill_proto::TurnMention]) {
    if more.is_empty() {
        return;
    }
    tags.extend_from_slice(more);
    let mut merged = pill_proto::dedupe_mentions(tags);
    merged.truncate(pill_proto::MAX_MENTIONS);
    *tags = merged;
}

/// Whether the words of `message` (whose they are: `folded`,
/// [`Runner::folded_in`]) are all its sender's: none of a peer's or the
/// hub's folded in. Only then are the decisions a turn settled on it
/// captured as its sender's ([`crate::decision_ledger::capture_after_turn`]):
/// a member's own steers folded into their message still are.
pub(super) fn words_all_its_senders(folded: &Folded, message: &QueuedMessage) -> bool {
    folded.senders.iter().all(|by| *by == message.by)
}

/// Whether a reconcile ends the running turn with the end its node shows:
/// one ended there and none open since, never accounted for
/// ([`ThreadView::told_seq`]), not run again from already, and the running
/// turn handed to its node. One accounted for is an earlier turn's (told,
/// cut, engine-cut, given up, or failed for good), kept so on
/// disk: it would end the running turn with that turn's outcome and
/// reason, whether that turn waits for a node or a lease, was handed and
/// has not begun there yet, or the hub restarted meanwhile. One not
/// handed yet (`unhanded`: waiting for a node or a lease, or its carry-on
/// never handed) has not begun there either. What `view.sent` names plays
/// no part: a turn its node began by itself keeps an older one there, and
/// its own end, never told, still ends it.
pub(super) fn ends_untold(view: &ThreadView, resumed_from: bool, unhanded: bool) -> bool {
    !resumed_from && !unhanded && !view.turn_open && view.ended_seq > view.told_seq
}

/// Whether a mark of `mark_turn` is of `current_turn`, the turn the record
/// runs: one that names none (an older node's, or of a turn the node began
/// by itself) may be of any; one that names its own is of that turn alone.
/// A node whose hub was put back to an older copy sends the marks of turns
/// long over again, while another runs.
pub(super) fn mark_matches_turn(mark_turn: Option<&TurnId>, current_turn: Option<&TurnId>) -> bool {
    match mark_turn {
        None => true,
        Some(mark_turn) => current_turn == Some(mark_turn),
    }
}

/// Whether `row` runs a turn let in for a message of its queue, and nothing
/// of that turn was handed to its node: what was kept of the message last
/// handed (`view`'s `sent`) does not say so, and the message waits in the
/// queue still. The record may be told already which one it takes
/// (`turn_message`): it is before a compaction goes ahead of it, and that one
/// waits still. Read from what is kept on disk, so a hub restarted since says
/// the same.
///
/// Never a turn its node began by itself and the record let in, nor a
/// helper's first, which its parent's harness runs: neither takes a message,
/// so neither is anyone's ([`Thread::turn_by`]), whatever waits behind it. Not
/// [`Thread::turn_unsaid`], which says nothing of either on its own: a
/// helper's stays unsaid, and a queued message's is said to take none where
/// its node was found to run a turn on a sandbox's link
/// ([`Runner::note_begun_on_link`]).
pub(super) fn never_handed(row: &Thread, view: &ThreadView) -> bool {
    row.state == ThreadState::Running && row.turn.is_some() && row.turn_by.is_some() && !row.queued.is_empty() && row.turn_message.as_ref().is_none_or(|taken| row.queued.iter().any(|message| message.id == *taken)) && !sent_for_turn(&view.sent, row.turn.as_ref())
}

/// Whether the late end of a turn the hub cut, or of a compaction of its own
/// lost with its node (`compaction`), may let go of the refusal that stands
/// in its thread ([`Runner::lift_late_ends_refusal`]). `of`: the record's
/// turn it names, if it names one. `began`: the turn `row` runs is known to
/// have begun on its node before that end.
///
/// A refusal of a turn let in and stopped before its node began it still
/// counts from the start of the one before, so its number alone never tells
/// the two apart. While the record runs a turn, the refusal is that turn's:
/// the one before's was let go of as it was let in. So only that turn's own
/// end lets go of it, which a compaction's never is, though it may name the
/// turn it was handed ahead of. The record may well run the cut turn itself
/// still: it is marked cut before the record ends it.
///
/// An end that names no turn (an older node's, or of a turn the node began by
/// itself) is not taken for the running turn's as any other mark would be
/// ([`mark_matches_turn`]), only where that turn began: then nothing else is
/// cut there. Kept wrongly, a refusal still goes with its node's word that it
/// rests, or the next turn let in; let go of wrongly, a stopped turn is
/// served again.
///
/// With none running, one that names a turn lets go of the last turn's
/// alone, and one that names none of any begun before it: a turn the node
/// began by itself and the hub kept out names none at its end.
pub(super) fn late_end_lifts(row: &Thread, of: Option<&TurnId>, began: bool, compaction: bool) -> bool {
    if row.state == ThreadState::Running {
        return !compaction && of.map_or(began, |of| row.turn.as_ref() == Some(of));
    }
    of.is_none_or(|of| row.last_turn.as_ref().is_some_and(|last| last.turn == *of))
}

/// Whose a mark of a thread's node is, against the turn the record runs in
/// it ([`Runner::mark_stands`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkStands {
    /// The running turn's, or one that names no turn.
    Running,
    /// The end, naming no turn, of one the node began by itself ahead of the
    /// running turn, of which nothing was handed yet
    /// ([`Runner::begun_ahead`]): it never ends that one.
    Ahead,
    /// The start of the record's last turn, which it has ended already (an
    /// unnamed end met it first, say), and which runs on its node now: let
    /// in again, so no turn runs that the hub does not hold open.
    Late,
    /// The start of the record's last turn, as [`MarkStands::Late`], which a
    /// member stopped: its run refused once it was let go, which its node
    /// says as a start and an end, or taken up in spite of the stop. Never
    /// let in again: a thread stopped would show a turn that failed, or run.
    Stopped,
    /// Another turn's: over, or lost to the record, and sent again.
    Astray,
    /// Not known: the thread could not be read.
    Unread,
}

/// What a turn a thread's node began is to the record ([`Runner::begun_as`]).
#[derive(Debug)]
enum Begun {
    /// The one it runs, noted as begun. None: the thread could not be read,
    /// so it stands as the record last answered, and nothing is noted.
    Runs(Option<TurnId>),
    /// Not the one it runs: another's.
    Another,
    /// The record runs none in the thread.
    Over,
    /// Refused where it runs: ended and stopped.
    Refused,
}

/// Tests only: holds the runner as it takes a thread's start of a turn, at a
/// step of [`Runner::take_mark`], while the record moves on.
#[cfg(test)]
pub(super) mod begun_gate {
    use super::ThreadId;
    use std::collections::HashMap;
    use std::sync::{Arc, LazyLock, Mutex, PoisonError};
    use tokio::sync::Notify;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(in crate::runner) enum At {
        /// Whose the start is was read; the thread is read again next.
        Read,
        /// The thread was read; the record is asked to let the turn in next.
        Asked,
        /// The record has answered.
        LetIn,
    }

    #[derive(Default)]
    pub(in crate::runner) struct Gate {
        reached: Notify,
        open: Notify,
    }

    type Gates = HashMap<(ThreadId, At), Arc<Gate>>;

    static GATES: LazyLock<Mutex<Gates>> = LazyLock::new(Default::default);

    /// The next start of `thread` waits at `at` until it is let by.
    pub(in crate::runner) fn hold(thread: &ThreadId, at: At) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        GATES.lock().unwrap_or_else(PoisonError::into_inner).insert((thread.clone(), at), gate.clone());
        gate
    }

    impl Gate {
        pub(in crate::runner) async fn reached(&self) {
            tokio::time::timeout(std::time::Duration::from_secs(20), self.reached.notified()).await.expect("the start is taken so far");
        }

        pub(in crate::runner) fn let_by(&self) {
            self.open.notify_one();
        }
    }

    pub(super) async fn pass(thread: &ThreadId, at: At) {
        let held = GATES.lock().unwrap_or_else(PoisonError::into_inner).remove(&(thread.clone(), at));
        if let Some(gate) = held {
            gate.reached.notify_one();
            gate.open.notified().await;
        }
    }
}

/// Tests only: how the next mark of a thread that names its turn is read,
/// once, in place of its row ([`Runner::mark_stands`]).
#[cfg(test)]
pub(super) mod stands_for_test {
    use super::{MarkStands, ThreadId};
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex, PoisonError};

    static NEXT: LazyLock<Mutex<HashMap<ThreadId, MarkStands>>> = LazyLock::new(Default::default);

    pub(in crate::runner) fn unread(thread: &ThreadId) {
        NEXT.lock().unwrap_or_else(PoisonError::into_inner).insert(thread.clone(), MarkStands::Unread);
    }

    pub(in crate::runner) fn astray(thread: &ThreadId) {
        NEXT.lock().unwrap_or_else(PoisonError::into_inner).insert(thread.clone(), MarkStands::Astray);
    }

    pub(super) fn take(thread: &ThreadId) -> Option<MarkStands> {
        NEXT.lock().unwrap_or_else(PoisonError::into_inner).remove(thread)
    }
}

/// The turn a mark names, if it names one, as its node says it: the record's
/// may be another ([`ThreadView::record_turn`]).
pub(super) fn mark_turn(mark: &TurnMark) -> Option<&TurnId> {
    match mark {
        TurnMark::Started { turn_id, .. } | TurnMark::Ended { turn_id, .. } => turn_id.as_ref(),
    }
}

/// Whether a turn's end at `seq` told to `on_mark` is accounted for
/// already, and acts on nothing: at or below the view's `told_seq` (read
/// by a reconcile first, cut, given up), or the very end the thread's turn
/// was cut from to run again (`Runner::cut_from`). That run
/// again is a turn of its own: a late end of the one it was cut from never
/// holds it at a broker's rotation, reports it, nor ends it (B110 Review 3
/// note 1), even should the view not yet account for that end.
pub(super) fn end_accounted(view: Option<&ThreadView>, cut_from: Option<u64>, seq: u64) -> bool {
    view.is_some_and(|view| seq <= view.told_seq) || cut_from == Some(seq)
}

/// Tests only (builds with debug assertions): while the file the variable
/// `var` names exists, wait, at most 20 seconds, so a test can have its
/// node write more before the runner goes on (a turn's end told while a
/// later end is written already). Never set, it returns at once; release
/// builds have none of it. As `held_for_test` (B110): one is enough once
/// both are in.
#[cfg(debug_assertions)]
pub(super) async fn paused_for_test(var: &str) {
    let Some(path) = std::env::var_os(var).map(std::path::PathBuf::from) else { return };
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while path.exists() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Tests only (builds with debug assertions): whether an end mark of
/// `thread` never reaches [`Runner::on_mark`], while a file named by its
/// id is in the folder the variable `PILL_HUB_TEST_DROP_END_MARKS` names,
/// or, in this crate's own tests, its hub was told to
/// ([`crate::outbox::Outbox::drop_ends_of`]).
/// Its end is then read first by a reconcile or the stale sweep
/// ([`Runner::settle_untold_end`]), as one its node sent as it was
/// welcomed again (Track C). Never set, nothing is dropped; release
/// builds have none of it. Looked at where it always was, in the end's
/// own handling after a hub compaction's ([`Runner::take_mark`]), so a
/// compaction's end is never dropped; and by [`Runner::on_mark`], so a
/// dropped end weighs nothing of the queue either.
#[cfg(debug_assertions)]
fn end_mark_dropped_for_test(#[cfg_attr(not(test), allow(unused_variables))] outbox: &crate::outbox::Outbox, thread: &ThreadId) -> bool {
    #[cfg(test)]
    if outbox.drops_ends_of(thread) {
        return true;
    }
    std::env::var_os("PILL_HUB_TEST_DROP_END_MARKS").is_some_and(|folder| std::path::Path::new(&folder).join(thread.as_str()).exists())
}

/// The error of the end its node shows that a reconcile runs again as a
/// passing provider fault (B69): a failed end, not open, of the turn the
/// record runs now (its message the last one handed, `turn`) that the
/// hub never handled: the record does not hold this very failure as its
/// last turn's end (`last_turn`), and it was not run again from already.
pub(super) fn unhandled_transient_end<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>) -> Option<&'a str> {
    unhandled_end_where(view, turn, last_turn, transient_resume)
}

/// The error of the end its node shows that a reconcile runs again as a
/// sign-in refused through Pill's gateway while it was away
/// ([`gateway_transient_auth_refusal`]), on the same terms as
/// [`unhandled_transient_end`]. Only for a thread that signs in through the
/// gateway ([`uses_gateway_auth`]): the caller reads that.
pub(super) fn unhandled_gateway_auth_end<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>) -> Option<&'a str> {
    unhandled_end_where(view, turn, last_turn, gateway_transient_auth_refusal)
}

/// The error of the end its node shows that a reconcile runs again as a
/// file or image its model's provider could not decode
/// ([`file_decode_refusal`], [`ResumeKind::FileDecode`]), on the same terms
/// as [`unhandled_transient_end`], and only where no other passing cause
/// ([`transient_resume`]) is read first. Only for a thread on Antigravity
/// ([`file_decode_runs_again`]): the caller reads that.
pub(super) fn unhandled_file_decode_end<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>) -> Option<&'a str> {
    unhandled_end_where(view, turn, last_turn, |error| !transient_resume(error) && file_decode_refusal(error))
}

/// The error of the end its node shows that a reconcile runs again as a
/// reply its model's content safety filters blocked ([`content_blocked`],
/// [`ResumeKind::ContentBlocked`]), on the same terms as
/// [`unhandled_file_decode_end`].
pub(super) fn unhandled_content_blocked_end<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>) -> Option<&'a str> {
    unhandled_end_where(view, turn, last_turn, content_blocked)
}

/// [`unhandled_transient_end`], its error read by `runs_again`.
pub(super) fn unhandled_end_where<'a>(view: &'a ThreadView, turn: Option<&pill_proto::TurnId>, last_turn: Option<&pill_proto::TurnOver>, runs_again: fn(&str) -> bool) -> Option<&'a str> {
    if view.turn_open || view.ended_seq == 0 || view.outcome != Some(TurnOutcome::Failed) || view.resumed.is_some_and(|kept| kept.seq == view.ended_seq) {
        return None;
    }
    let this_turn = sent_parts(&view.sent).0.is_some_and(|sent| turn.is_some_and(|turn| turn.to_string() == sent));
    let told = last_turn.is_some_and(|last| last.how == HowEnded::Failed && last.reason.as_deref() == view.error.as_deref());
    view.error.as_deref().filter(|error| this_turn && !told && runs_again(error))
}

/// A thread the record holds running that nothing shows running: no turn
/// open or live on its node (`connected`, and every piece it wrote held),
/// nothing in its queue, silent since it began or last moved for at least
/// `ghost_ms`.
pub(super) fn stale_running(row: &Thread, view: &ThreadView, connected: bool, holds_all: bool, now: Millis, ghost_ms: u64) -> bool {
    let Some(since) = row.running_since.max(row.last_at) else { return false };
    row.state == ThreadState::Running
        && !view.turn_open
        && view.live != Some(pill_proto::wire::LiveState::Running)
        && row.queued.is_empty()
        && connected
        && holds_all
        && now.saturating_sub(since) >= i64::try_from(ghost_ms).unwrap_or(i64::MAX)
}

/// Whether the running turn `turn` was seen to begin (`started`: the turn
/// the record ran then, the piece that marks its start, and the message
/// last handed for it then, [`ThreadView::sent`]) and shows neither a turn
/// open nor an end written since that start: begun and dropped with no end
/// (#26999), never a message its node never began. A turn held at a limit
/// and run again under the same id has an end after its first start, and
/// a message handed again under the same id after that start (its queue's
/// next, its node back) is not the one that began: either, taken and
/// never begun, is not this.
pub(super) fn began_unended(started: Option<&(pill_proto::TurnId, u64, String)>, turn: Option<&pill_proto::TurnId>, view: &ThreadView) -> bool {
    let Some((started, seq, sent)) = started else { return false };
    turn == Some(started) && !view.turn_open && view.started_seq >= *seq && view.ended_seq < *seq && view.sent == *sent
}

/// Whether something else was handed to its node for `turn` since the node
/// began it, `sent` being what it was handed as it began
/// ([`Runner::started_turn`]): a turn cut there and run again under the same
/// id, say. Nothing handed now (let go of since) is no other hand-off, nor
/// is what names another turn or none.
pub(super) fn handed_anew(sent: &str, view: &ThreadView, turn: &pill_proto::TurnId) -> bool {
    view.sent != sent && sent_names_turn(&view.sent, turn)
}

/// The least a watch of a turn already past the ghost-turn wait waits
/// before it is looked at: a tenth of the wait, between 50 ms and 10 s,
/// never more than the wait itself.
pub(super) fn overdue_ghost_grace_ms(ghost_ms: u64) -> u64 {
    (ghost_ms / 10).clamp(50, 10_000).min(ghost_ms)
}

/// How long a watch of a running turn waits before it is looked at: what
/// is left of `ghost_ms` since the turn began or last moved (`since`), at
/// least [`overdue_ghost_grace_ms`]. With no time known, the whole wait.
pub(super) fn ghost_wait_ms(since: Option<Millis>, now: Millis, ghost_ms: u64) -> u64 {
    let Some(since) = since else { return ghost_ms };
    let elapsed = u64::try_from(now.saturating_sub(since)).unwrap_or(0);
    ghost_ms.saturating_sub(elapsed).max(overdue_ghost_grace_ms(ghost_ms))
}

/// The least a watch of a message its node took waits, once its node is
/// there to start it: a quarter of the wait, between 50 ms and 30 s, never
/// more than the wait itself. Longer than [`overdue_ghost_grace_ms`], as a
/// message handed may still be starting (a VM booting, a cold harness, a
/// large session resumed), where nothing was handed for a stale turn.
pub(super) fn taken_ghost_grace_ms(ghost_ms: u64) -> u64 {
    (ghost_ms / 4).clamp(50, 30_000).min(ghost_ms)
}

/// [`ghost_wait_ms`] for a message its node took: never under
/// [`taken_ghost_grace_ms`].
pub(super) fn taken_ghost_wait_ms(since: Option<Millis>, now: Millis, ghost_ms: u64) -> u64 {
    ghost_wait_ms(since, now, ghost_ms).max(taken_ghost_grace_ms(ghost_ms))
}

/// A thread the record holds running whose last turn the hub cut
/// (`cut_seq`, its node back without it) with no turn begun on its node
/// since: none open or live there (`connected`, and every piece it wrote
/// held), and nothing in its queue. Only the carry-on the cut kept in
/// memory could start it; once that is gone, nothing will.
///
/// Safe only because the hub keeps a carry-on as handed (`Meta::Sent`)
/// before its node is sent it (`dispatch`, then `send_after`): one its
/// node has is always taken ([`taken_for`]), never an orphan. Once
/// `cut_seq` is let go (a late end of the cut turn, or a turn begun since),
/// a carry-on lost is found by [`stale_running`] instead.
pub(super) fn post_cut_orphan(row: &Thread, view: &ThreadView, connected: bool, holds_all: bool) -> bool {
    row.state == ThreadState::Running
        && row.queued.is_empty()
        && !view.turn_open
        && view.live != Some(pill_proto::wire::LiveState::Running)
        && connected
        && holds_all
        && view.cut_seq != 0
        && view.cut_seq >= view.started_seq
}

/// Whether `thread` coordinates its project, and so is watched for runs of
/// dead turns ([`dead_turns`]): a live thread of its project's Hive role
/// ([`is_discussion`]). An outcome's keeper is one of these: since HM-1 a
/// keeper can only be an open Hive discussion of its own project
/// (`outcome.hand_over`), so no outcome is read here. An archived or
/// unknown thread does not.
pub(super) fn coordinates(store: &SqliteStore, thread: &ThreadId) -> Result<bool, StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(false) };
    if row.state == ThreadState::Archived {
        return Ok(false);
    }
    is_discussion(store, &row)
}

/// A thread named as a person reads it: its title, never its id.
pub(super) fn thread_label(row: Option<&Thread>) -> String {
    match row.map(|row| row.title.trim()) {
        Some(title) if !title.is_empty() => format!("\"{title}\""),
        _ => "Untitled thread".to_owned(),
    }
}

/// The hub's own notice when whether a quiet thread is stuck could not be
/// decided: the thread by its title, kept in the record under the thread's
/// project, if it has one, for Hive and diagnostics. An operational alert
/// (`Actor::Hub`), it is never listed in the member's Inbox, and after seven
/// days leaves what clients hold, as the hub's operational alerts do (the
/// row stays).
pub(super) fn quiet_undecided_notice(row: Option<&Thread>) -> (String, Option<pill_proto::ProjectId>) {
    let text = format!(
        "{} stayed quiet after it was nudged, and whether it is stuck could not be decided. Nothing it holds was handed on.",
        thread_label(row)
    );
    (text, row.and_then(|row| row.project.clone()))
}

/// A nudged turn that has done nothing since but reply to its nudge.
/// Why a turn is stuck, when the stuck-or-slow check says it is, and who
/// said so. `None`: it said only slow, or said nothing about it.
pub fn stuck_reason(decided: &crate::decisions::Decided) -> Option<String> {
    let answer = decided.answers.get("stuck")?;
    answer
        .yes()
        .then(|| format!("judged stuck by {}: it waits on nothing that will come, loops, or stopped without saying so", decided.by))
}

pub(super) fn still_quiet(view: &ThreadView) -> bool {
    view.nudged_seq != 0 && view.nudged_seq == view.started_seq && view.nudge_at != 0 && !view.moved
}

/// What a running turn's row was last brought up to ([`Runner::progress`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progressed {
    /// Its last piece.
    pub(super) last_seq: u64,
    /// Its context in use and its window, as last told. One left out, while
    /// it may be that of a session already left, is not told.
    pub(super) context: Option<(u64, u64)>,
    /// How many times its row was told so far: each tells another command.
    pub(super) emits: u64,
}

impl Progressed {
    /// Whether `view` holds more than was told: a newer piece, or, with
    /// none, another context (its node says one apart from any piece).
    pub(super) fn moved_by(self, view: &ThreadView) -> bool {
        let context = view.context_used.zip(view.context_limit);
        view.last_seq > self.last_seq || (view.last_seq == self.last_seq && context.is_some() && context != self.context)
    }
}

/// The context in use a running turn's row is told from `view`: none while a
/// fresh session is pending or not confirmed (`fresh_unconfirmed`), when what
/// the hub holds may be the old session's.
pub(super) fn context_told(view: &ThreadView, fresh_unconfirmed: bool) -> Option<ContextUse> {
    view.context_used.zip(view.context_limit).filter(|_| !fresh_unconfirmed).map(|(used, limit)| ContextUse { used, limit, compacts_at: None })
}

/// How many quiet times in a row a turn's nudge may wait on its node, never
/// given, behind the action in progress, with nothing new in the turn, before
/// that action is taken as hung and the turn is stopped (B79). The node says
/// a turn is quiet once each `quiet_after_ms` it stays silent: the first
/// time it is nudged, so the turn is stopped once it has been silent three
/// quiet times and its nudge held two of them. A slow turn whose harness
/// takes the nudge is never stopped by this: its nudge is not held.
pub(super) const HELD_NUDGE_QUIETS: u32 = 2;

/// The least a turn must have been quiet, whatever its own quiet time,
/// before a nudge held behind its action stops it: half an hour. A role or
/// project may set a quiet time of a minute, and a call the harness waits on
/// in silence by design (a long command given its own timeout, a long
/// read) is no hung action for being quiet a few minutes.
pub(super) const HELD_NUDGE_MIN_QUIET_MS: u64 = 30 * 60 * 1_000;
const _: () = assert!(
    crate::tools::CALLING_MOST.as_millis() < HELD_NUDGE_MIN_QUIET_MS as u128,
    "CALLING_MOST must stay under HELD_NUDGE_MIN_QUIET_MS so held calls expire before B79's hung-action stop",
);

/// A quiet turn's nudge, held on its node: the turn (by the piece that
/// marks its start), when the turn last made progress as its node counts it
/// (the quiet frame's `since`), and how many quiet times in a row it has
/// been held since.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeldNudge {
    pub turn: u64,
    pub since: Millis,
    pub quiets: u32,
}

/// What the member and Hive are told of a stuck turn, after its name: as it
/// was stopped on its node, or not (the record did not end it here).
#[derive(Clone, Copy, Debug)]
pub(super) struct Said<'a> {
    pub(super) stopped: &'a str,
    pub(super) not_stopped: &'a str,
}

/// The id of the message a nudge of `thread`'s turn `turn` goes as, up to
/// the last piece it was sent at.
pub(super) fn nudge_prefix(thread: &ThreadId, turn: u64) -> String {
    format!("nudge-{thread}-{turn}-")
}

/// Whether the thread's node holds a nudge of its running turn, never given
/// to the harness: the action in progress has not returned since it came.
pub(super) fn nudge_held(thread: &ThreadId, view: &ThreadView) -> bool {
    let prefix = nudge_prefix(thread, view.started_seq);
    view.turn_open && view.started_seq != 0 && view.held.iter().any(|id| id.starts_with(&prefix))
}

/// Why a turn `row`'s node began by itself woke, for the usage events of
/// its model requests ([`crate::usage::wakes::cause_of_node_begun`]): its
/// harness as its start names it (`started_on`), else the thread's, else
/// the hub's (`configured`). A helper thread's are all counted `other`
/// (erring safe: whoever began them, never Claude Code waking itself).
pub(super) fn node_begun_wake(row: &Thread, started_on: Option<&str>, configured: Option<&str>, person_waiting: bool) -> crate::usage::ingest::WakeCause {
    let harness = started_on.filter(|harness| !harness.trim().is_empty()).or(row.harness.as_deref()).or(configured);
    let helper = row.parent.as_ref().is_some_and(|parent| parent.parent_as == pill_proto::ParentAs::Helper);
    crate::usage::wakes::cause_of_node_begun(person_waiting, harness, helper)
}

/// The hub's ask that the record weigh the queue again for a thread it read
/// as waiting there, once a turn of its node the hub refused is over
/// ([`Runner::reweigh_after_refusal`]). Only one that still waits
/// (`move_up_only_if_queued`: one that no longer does is refused, never
/// started or queued again), and for no one new (`person_waiting` false): it
/// moves nothing in the queue, only has its room looked at again.
pub(super) fn reweigh(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: true })
}

/// Whether an end of its node at piece `ended` closed the turn the hub
/// refused there, begun at piece `started`, and nothing written after it
/// says otherwise: the end is past that start, the last turn its node began
/// is below the end (none begun since, as a newer start written in the same
/// batch would show), and none is open.
pub(super) fn refused_turn_closed(started: u64, ended: u64, view: &ThreadView) -> bool {
    started < ended && view.started_seq < ended && !view.turn_open
}

/// Whether its node's last word (`live`) is that it runs a turn begun after
/// the end at piece `ended`, by the piece that word names (`node_seq`, the
/// last its node said it gave). A node says it runs one as soon as its
/// harness does, naming the last piece it gave, and gives that turn's start
/// only with its first output: until then no piece shows the newer turn,
/// written or missing, and this word alone tells of it. The refused turn's
/// own word that it runs was said before its end, and names a piece below
/// it: left behind (its word that it rests lost, or still to come), it is
/// no newer turn's.
pub(super) fn runs_again(ended: u64, view: &ThreadView, node_seq: u64) -> bool {
    view.live == Some(wire::LiveState::Running) && node_seq >= ended
}

/// Whether the piece the thread's list stops before was given up on
/// (`Msg::Gap`): what its node gave past it is never all written, however
/// long it is looked at. A mark the list has moved past since is no gap.
pub(super) fn stops_at_a_gap(view: &ThreadView) -> bool {
    view.gap_at != 0 && view.gap_at == view.last_seq.saturating_add(1)
}

/// Whether an end of its node at piece `ended` is the end of the turn the
/// hub refused there, begun at piece `started` ([`Runner::refused_turn_ended`]),
/// with nothing of its node's after it: it closed that turn
/// ([`refused_turn_closed`]), its node does not say it runs a newer one
/// ([`runs_again`]), and every piece its node said it gave is written
/// (`holds_all`, nothing `unwritten`), so none missing begins one.
pub(super) fn refused_turn_over_at(started: u64, ended: u64, view: &ThreadView, node_seq: u64, holds_all: bool, unwritten: bool) -> bool {
    refused_turn_closed(started, ended, view) && !runs_again(ended, view, node_seq) && holds_all && !unwritten
}

/// Whether an end of its node at piece `ended` is the end of the refused
/// turn (begun at piece `started`) but for pieces its node gave that are not
/// all written here yet: [`refused_turn_over_at`] in all else. What is
/// missing may be a newer turn's start, so nothing is weighed on it, and may
/// be no mark at all (a background agent's last words, say), which tells the
/// runner nothing as it is written: it is looked at again in a moment
/// ([`Msg::RefusedTurnCheck`]). Not where its node says it runs a newer
/// turn: its word that it rests, or that turn's start, comes after. Nor
/// where the list stops at a gap: nothing looked at later would differ.
pub(super) fn refused_turn_end_deferred(started: u64, ended: u64, view: &ThreadView, node_seq: u64, holds_all: bool, unwritten: bool) -> bool {
    refused_turn_closed(started, ended, view) && !runs_again(ended, view, node_seq) && (!holds_all || unwritten) && !stops_at_a_gap(view)
}

/// Whether the refused turn begun at piece `started` is the last its node
/// began, has no end here, and its node does not say it runs one: it shows
/// open still, or the hub cut it (`cut_seq`: its node came back without it,
/// say) or ended it before its start was written (`shut_seq`), which closes
/// it here before any end of it came.
fn refused_turn_left_unended(started: u64, view: &ThreadView) -> bool {
    (view.turn_open || view.cut_seq == started || view.shut_seq == started) && view.started_seq == started && view.live != Some(wire::LiveState::Running)
}

/// Whether its node's word that it runs none (warm or asleep) says the turn
/// the hub refused there, begun at piece `started`, is over though its end
/// never came ([`Runner::refused_turn_rests`]): that turn, the last its node
/// began, was left with no end ([`refused_turn_left_unended`]), every piece
/// its node said it gave is written, and it has not said since that it runs
/// one (this may be asked a moment after that word,
/// [`Msg::RefusedTurnCheck`]). No end of it is to come then (a mark lost, or
/// none sent once it was stopped): its node runs nothing. A turn shown ended
/// is left to its end mark ([`refused_turn_over_at`]), taken in full before
/// the queue is weighed, so nothing of that end's handling meets a turn let
/// in since; and a word read ahead of an end it gave says a piece past what
/// is written, and waits for that end the same.
pub(super) fn refused_turn_at_rest(started: u64, view: &ThreadView, holds_all: bool, unwritten: bool) -> bool {
    refused_turn_left_unended(started, view) && holds_all && !unwritten
}

/// Whether its node's word that it runs none would say the refused turn
/// (begun at piece `started`) is over ([`refused_turn_at_rest`]) but for
/// pieces its node gave that are not all written here yet: looked at again
/// in a moment, as [`refused_turn_end_deferred`] is.
pub(super) fn refused_turn_rest_deferred(started: u64, view: &ThreadView, holds_all: bool, unwritten: bool) -> bool {
    refused_turn_left_unended(started, view) && (!holds_all || unwritten) && !stops_at_a_gap(view)
}

/// Whether a reconcile weighs the queue again for a refusal the runner holds
/// (`refused`): only its own node's look (`own`), and only once that turn's
/// end was taken (`end_seen`) and is its end with nothing after it
/// ([`refused_turn_over_at`]). With no end taken, one written may still be
/// on its way to the runner, and is never overtaken here.
pub(super) fn refused_turn_over_on_reconcile(refused: &RefusedBegun, view: &ThreadView, own: bool, node_seq: u64, holds_all: bool, unwritten: bool) -> bool {
    own && refused.end_seen.is_some_and(|ended| refused_turn_over_at(refused.started, ended, view, node_seq, holds_all, unwritten))
}

/// Most looks at a refused turn whose node's pieces are missing, one after
/// another with nothing new heard of it ([`RefusedBegun::look_in`]).
pub(super) const REFUSED_LOOKS_MAX: u8 = 8;

/// The longest wait before one of them, in times of [`STOP_SETTLE`].
const REFUSED_LOOK_LONGEST: u32 = 16;

/// The next [`Msg::RefusedTurnCheck`]'s token: never given twice, so a look
/// armed for a refusal since forgotten is never taken for a newer one's,
/// even of the same turn.
static REFUSED_LOOK_NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A turn a thread's node began by itself that the record kept out
/// ([`Runner::refused_begun`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RefusedBegun {
    /// The piece that turn began at.
    pub(super) started: u64,
    /// The piece of its end, once that end was taken in full
    /// ([`Runner::take_mark`], or a cut turn's) and the queue could not be
    /// weighed on it yet: pieces its node gave still missing here, or its
    /// node saying it runs a newer turn. None: no end was taken, and one
    /// written already is still to be.
    pub(super) end_seen: Option<u64>,
    /// The token of the [`Msg::RefusedTurnCheck`] on its way, if one is:
    /// never two at once, and any other look does nothing.
    pub(super) look: Option<u64>,
    /// How many looks were armed since something was last heard of it.
    pub(super) looks: u8,
}

impl RefusedBegun {
    pub(super) fn at(started: u64) -> RefusedBegun {
        RefusedBegun { started, end_seen: None, look: None, looks: 0 }
    }

    /// Its node said something of it (an end, or that it rests): looked at
    /// from the start again, soon. A look on its way that waits longer than
    /// the first ones is let go, so a new one may be armed in its place.
    pub(super) fn heard(&mut self) {
        if self.looks > 2 {
            self.look = None;
        }
        self.looks = 0;
    }

    /// Arms the look `token`, and says how long it waits: [`STOP_SETTLE`]
    /// the first two times, then twice as long each time, up to
    /// [`REFUSED_LOOK_LONGEST`] times that. None, and nothing armed, while a
    /// look is on its way, or after [`REFUSED_LOOKS_MAX`] of them: a node
    /// that never gives what it said it gave is not looked at for ever. Its
    /// next word has it looked at again ([`RefusedBegun::heard`]).
    pub(super) fn look_in(&mut self, token: u64) -> Option<Duration> {
        if self.look.is_some() || self.looks >= REFUSED_LOOKS_MAX {
            return None;
        }
        let times = (1u32 << self.looks.saturating_sub(1)).min(REFUSED_LOOK_LONGEST);
        self.look = Some(token);
        self.looks += 1;
        Some(STOP_SETTLE * times)
    }

    /// Whether the look `token`, for the turn begun at `started`, is the one
    /// on its way: taken then, so another may be armed.
    pub(super) fn takes_look(&mut self, started: u64, token: u64) -> bool {
        let mine = self.started == started && self.look == Some(token);
        if mine {
            self.look = None;
        }
        mine
    }
}

/// Whether a reconcile weighs the queue again for a thread that waits there
/// ([`Runner::reweigh_after_refusal`]): a hub restarted since it refused a
/// turn its node began keeps no refusal ([`Runner::refused_begun`]), so this
/// is its only way back. Only its own node's look (`own`), with every piece
/// that node said it gave written (`holds_all`, nothing `unwritten`), the
/// last turn its node began shown over (none open) and its node not saying
/// it runs one: a node's catch-up not yet in, or a turn it runs now, is
/// never weighed past.
///
/// Not only a refused turn's thread: any thread that waits and whose node
/// ran a turn of it (`started_seq` above none, a turn the hub started
/// included) is so. Weighing the queue again for it is no harm: it waits on
/// where nothing has room, and goes where room was there unweighed. It is
/// asked once per turn its node began, since the ask's id names that start
/// (`started_seq`): reconcile after reconcile asks nothing more until a new
/// turn begins there.
pub(super) fn reweighs_on_reconcile(row: &Thread, view: &ThreadView, own: bool, holds_all: bool, unwritten: bool) -> bool {
    row.state == ThreadState::Queued && own && holds_all && !unwritten && view.started_seq > 0 && !view.turn_open && view.live != Some(wire::LiveState::Running)
}

/// Whether a turn's start at `seq` is of a run already over: below an end
/// accounted for ([`ThreadView::told_seq`]). Pieces of one transcript run in
/// order, so an end above a start closed that run (or a later one), and
/// every new start, replayed or not, is above every end accounted for: one
/// at `told_seq` or above is a run still to adopt (Track C R3).
pub(super) fn start_already_over(view: &ThreadView, seq: u64) -> bool {
    seq < view.told_seq
}

/// Whether a turn's start at `seq` ends the watch on what was handed over
/// (N2): any start not over ends it, and a start over already ends it only
/// where it came after the handoff's own start (`started_seq`); one from
/// before it, replayed, never ends a newer handoff's watch.
pub(super) fn start_clears_handed_over(over: bool, handed: Option<&HandedOver>, seq: u64) -> bool {
    !over || handed.is_some_and(|handed| seq > handed.started_seq)
}

/// Whether a turn's start at `seq` says the carry-on kept on disk
/// ([`PendingRecovery`]) has begun (N2): any start not over does, and a
/// start over already does where it came after the marker's anchor. A
/// first-parked marker anchors on the wall-clock time it parked (`since`),
/// never a piece: an anchor above the next piece to be written
/// (`last_seq + 1`) is no piece known, so any start over says it began
/// (Track C FU R2 m1). A held marker may anchor at `last_seq + 1` itself
/// (a settle cuts there), so that one is a piece anchor, never wall-clock.
pub(super) fn start_clears_pending_recovery(over: bool, view: Option<&ThreadView>, seq: u64) -> bool {
    !over || view.is_some_and(|view| view.pending_recovery.as_deref().is_some_and(|pending| seq > pending.seq || pending.seq > view.last_seq.saturating_add(1)))
}

impl Runner {
    // ------------------------------------------------------------ transcripts

    /// The record runs the turn `thread`'s node began at `seq`: a word that
    /// its background work is done, deferred until it did
    /// ([`Runner::holds_work_clear_deferred`]), is told now, before that
    /// turn's end is handled, however close behind its start that end came
    /// (the record's own [`EventKind::TurnStarted`] may reach the runner
    /// after it).
    async fn flush_holds_work_clear(&mut self, thread: &ThreadId, seq: u64) {
        if self.holds_work_clear_deferred.remove(thread).is_some() {
            self.tell_holds_work(thread, false, false, &format!("turn-mark-started:{seq}")).await;
        }
    }

    /// A mark of `thread`'s node, at piece `seq` ([`Runner::take_mark`]).
    ///
    /// An end, once taken in full, may be the end of a turn its node began
    /// by itself that the record kept out (#48821 M1): kept out on the node
    /// that began it while another place had room, the thread waits in the
    /// queue, and nothing else would let it in there until some unrelated
    /// room came. Its node's turn over, the queue is weighed again for it
    /// ([`Runner::refused_turn_ended`]); never before, while the node still
    /// runs it and a turn let in elsewhere would run beside it. Taken last,
    /// so nothing of the end's own handling meets a turn let in since. An
    /// end the tests drop ([`end_mark_dropped_for_test`]) weighs nothing.
    pub(super) async fn on_mark(&mut self, thread: ThreadId, seq: u64, mark: TurnMark) {
        let ended = matches!(mark, TurnMark::Ended { .. });
        #[cfg(debug_assertions)]
        let ended = ended && !end_mark_dropped_for_test(&self.outbox, &thread);
        Box::pin(self.take_mark(thread.clone(), seq, mark)).await;
        if ended {
            Box::pin(self.refused_turn_ended(&thread, seq)).await;
        }
    }

    /// An end of `thread`'s node at piece `seq` (a mark's, or a cut turn's
    /// `Msg::CutEnded`): where it ends the turn the hub refused there
    /// ([`Runner::refused_begun`]), and the node shows nothing after it
    /// ([`refused_turn_over_at`]), the queue is weighed again for it. Where
    /// it closed that turn but cannot be weighed on yet, it is kept as taken
    /// (`end_seen`): with pieces its node gave still missing here, it is
    /// looked at again in a moment ([`refused_turn_end_deferred`]); with its
    /// node saying it runs a newer turn ([`runs_again`]), nothing is looked
    /// at until its node says it rests ([`Runner::refused_turn_rests`]), or
    /// gives that turn's start, refused or let in on its own.
    pub(super) async fn refused_turn_ended(&mut self, thread: &ThreadId, seq: u64) {
        let Some(view) = self.transcripts.view(thread) else { return };
        let (node_seq, holds_all, unwritten) = self.given_by_node(thread, &view);
        let Some(refused) = self.refused_begun.get_mut(thread) else { return };
        let started = refused.started;
        if refused_turn_over_at(started, seq, &view, node_seq, holds_all, unwritten) {
            Box::pin(self.reweigh_after_refusal(thread, started)).await;
        } else if refused_turn_closed(started, seq, &view) {
            refused.end_seen = refused.end_seen.max(Some(seq));
            refused.heard();
            if refused_turn_end_deferred(started, seq, &view, node_seq, holds_all, unwritten) {
                self.check_refused_turn_soon(thread, &view);
            }
        }
    }

    /// `thread`'s node says it runs none (warm or asleep), as its holder:
    /// where the turn the hub refused there is the last it began, and was
    /// left with no end with every piece it gave written
    /// ([`refused_turn_at_rest`]), that turn is over with no end to come
    /// (lost, or never sent once it was stopped), and the queue is weighed
    /// again for it. One with its end given is left to that end
    /// ([`Runner::refused_turn_ended`]), until that end is taken
    /// (`end_seen`): then it says the turn is over once nothing its node gave
    /// is missing. With pieces missing, it is looked at again in a moment. A
    /// node that comes back says its threads' states again before their
    /// pieces, so one whose look lapsed while its node was away is taken up
    /// again here.
    pub(super) async fn refused_turn_rests(&mut self, thread: &ThreadId) {
        if let Some(refused) = self.refused_begun.get_mut(thread) {
            refused.heard();
            self.look_at_refused_turn(thread).await;
        }
    }

    /// Weighs the queue again for `thread` where its refused turn shows over
    /// now, by its end taken or its node at rest, or has it looked at again
    /// in a moment where only pieces its node gave are missing.
    async fn look_at_refused_turn(&mut self, thread: &ThreadId) {
        let Some(&RefusedBegun { started, end_seen, .. }) = self.refused_begun.get(thread) else { return };
        let Some(view) = self.transcripts.view(thread) else { return };
        let (node_seq, holds_all, unwritten) = self.given_by_node(thread, &view);
        if end_seen.is_some_and(|ended| refused_turn_over_at(started, ended, &view, node_seq, holds_all, unwritten)) || refused_turn_at_rest(started, &view, holds_all, unwritten) {
            Box::pin(self.reweigh_after_refusal(thread, started)).await;
        } else if end_seen.is_some_and(|ended| refused_turn_end_deferred(started, ended, &view, node_seq, holds_all, unwritten)) || refused_turn_rest_deferred(started, &view, holds_all, unwritten) {
            self.check_refused_turn_soon(thread, &view);
        }
    }

    /// The last piece `thread`'s node said it gave (0: it never said),
    /// whether every piece up to there is written, and whether any taken is
    /// not yet.
    fn given_by_node(&self, thread: &ThreadId, view: &ThreadView) -> (u64, bool, bool) {
        (self.node_seq.get(thread).copied().unwrap_or(0), self.holds_all(thread, view), self.transcripts.unwritten(thread))
    }

    /// Looks at `thread`'s refused turn again in a moment
    /// ([`Msg::RefusedTurnCheck`]), later each time and only so many times
    /// ([`RefusedBegun::look_in`]), unless a look is on its way, or its node
    /// is away: what is missing comes only once it is back, and it says its
    /// states again then ([`Runner::refused_turn_rests`]).
    fn check_refused_turn_soon(&mut self, thread: &ThreadId, view: &ThreadView) {
        if !view.runner().is_some_and(|node| self.outbox.connected(&node)) {
            return;
        }
        let Some(refused) = self.refused_begun.get_mut(thread) else { return };
        let token = REFUSED_LOOK_NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let Some(wait) = refused.look_in(token) else { return };
        let (started, seq) = (refused.started, refused.end_seen);
        self.later(wait, Msg::RefusedTurnCheck { thread: thread.clone(), started, seq, token });
    }

    /// The refused turn of `thread` begun at `started`, a moment on, its end
    /// taken at `seq` if it was: pieces its node gave were missing, and what
    /// came since may have told the runner nothing. Weighed now if it is
    /// over with none missing, looked at again if some still are. A look
    /// that is not the one on its way (`token`: its refusal forgotten since,
    /// or a newer look armed) does nothing; and a thread that no longer
    /// waits is not looked at again.
    pub(super) async fn on_refused_turn_check(&mut self, thread: ThreadId, started: u64, seq: Option<u64>, token: u64) {
        let Some(refused) = self.refused_begun.get_mut(&thread) else { return };
        if !refused.takes_look(started, token) {
            return;
        }
        refused.end_seen = refused.end_seen.max(seq);
        if !self.thread(&thread).await.is_some_and(|row| row.state == ThreadState::Queued) {
            return;
        }
        Box::pin(self.look_at_refused_turn(&thread)).await;
    }

    /// A refused turn of `thread`'s node, begun at piece `started`, is over,
    /// and the thread may wait in the queue: the record is asked to weigh
    /// the queue again, so a place with room lets it in now. Only a thread
    /// that waits there: one that does not (started, idle, gone) is left as
    /// it is, as is what it waits for. Asked once per turn its node began
    /// (its id names that start, never none), so nothing asks it again and
    /// again: kept waiting (no place with room, a pause, a model that is not
    /// up), it waits for the next change of room as any thread in the queue
    /// does. The refusal is forgotten whichever way it goes.
    pub(super) async fn reweigh_after_refusal(&mut self, thread: &ThreadId, started: u64) {
        if self.refused_begun.get(thread).is_some_and(|refused| refused.started <= started) {
            self.refused_begun.remove(thread);
        }
        if started == 0 || !self.thread(thread).await.is_some_and(|row| row.state == ThreadState::Queued) {
            return;
        }
        let id = format!("turn-wanted:{thread}:reweigh:{started}");
        match self.record.hub(id, reweigh(thread)).await {
            // Let in, left waiting, or already asked; or no longer waiting
            // (a wait cancelled, a turn let in since it was read).
            Ok(_) | Err(Rejected::Conflict { .. } | Rejected::IdReused { .. }) => {}
            Err(why) => eprintln!("pill-hub: thread {thread}: the queue was not weighed again once its node's refused turn (piece {started}) was over: {why}"),
        }
    }

    /// The start at `seq`, of the turn `of` if it names one, as `row`'s turn runs:
    /// where that is the turn the hub sent, its harness is launched where the
    /// record placed it, and the record is told (`hub.turn_taken`). Only for a
    /// contact's, whose session is judged by it, placed isolated, and not known
    /// to be already. Never for what a harness begins by itself meanwhile, maybe
    /// the one from before, on the machine: a node that is sent ends of those
    /// ([`pill_proto::wire::HOST_END_FEATURE`]) names the turn it was sent in its
    /// start, and an older one, which may name none, had its harness there ended
    /// ahead of the turn, and is taken at its word once it shows what it was
    /// handed begun.
    async fn note_turn_taken(&self, thread: &ThreadId, seq: u64, row: &Thread, of: Option<&TurnId>) {
        if !row.contact_conversation() || !row.turn_isolated || row.session_isolated {
            return;
        }
        let Some(turn) = row.turn.clone() else { return };
        let taken = match of {
            Some(of) => of == &turn,
            None => self.transcripts.view(thread).is_some_and(|view| {
                let older = view.runner().and_then(|node| self.outbox.link(&node)).is_some_and(|(_, speaks)| !speaks.host_end);
                // By what was handed for this very turn, as the hub kept it: the
                // record forgets the message once the node says it took it. A
                // compaction handed ahead of the message is no start of it.
                let (handed, message) = sent_parts(&view.sent);
                older && handed == Some(turn.as_str()) && !message.starts_with(COMPACT_MESSAGE) && began_handed_turn(&view, handed, message)
            }),
        };
        if !taken {
            return;
        }
        let told = Command::HubTurnTaken(OnTurn { thread: thread.clone(), turn: turn.clone(), reason: None });
        if let Err(why) = self.record.hub(format!("turn-taken:{thread}:{turn}:{seq}"), told).await {
            eprintln!("pill-hub: that thread {thread}'s turn began where it was placed was not told, so its session is held as if on the machine: {why}");
        }
    }

    /// A turn the node of `row`'s thread began at `seq`, which the record runs
    /// but will not have there (`why`, [`Self::note_begun_on_link`]): the
    /// record's turn ends failed with why, and it is stopped on that node.
    async fn refused_on_link(&mut self, row: &Thread, seq: u64, why: String) {
        let thread = &row.id;
        self.end_turn(thread, format!("turn-ended:{thread}:refused:{seq}"), HowEnded::Failed, Some(why)).await;
        self.stop_unadmitted(thread, Some(row), seq).await;
    }

    /// Stops the turn `thread`'s node began at `seq`, which the record does
    /// not run, on that node: never on an Agent-Managed server that does not
    /// take its work. `known`: its row, as it was last read.
    async fn stop_unadmitted(&mut self, thread: &ThreadId, known: Option<&Thread>, seq: u64) {
        // Paused, off, out of reach, blocked or refused: the turn is
        // stopped, and ran for nothing (its wake is not noted). Nor
        // is what its node said it runs kept open, nor opened again
        // until it says it runs none.
        self.refuse_node_turn(thread, Some(seq));
        // Kept out, it may wait in the queue: weighed again once this
        // turn is over on its node, never before (#48821 M1).
        // Refused again for the same start (its node back, say), or an
        // older one's replayed, what is known of it stands.
        if self.refused_begun.get(thread).is_none_or(|refused| refused.started < seq) {
            self.refused_begun.insert(thread.clone(), RefusedBegun::at(seq));
        }
        let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()) else { return };
        if !server_refuses(&self.record, thread, &node).await {
            let id = format!("interrupt:{thread}:unadmitted:{seq}");
            self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        // A contact's harness that woke where they may run no more would only
        // wake again: it is ended with the turn.
        let id = thread.clone();
        let exposed = self.record.read_fast(move |store| match store.find::<Thread>(id.as_str())? {
            Some(row) => crate::targets::session_exposed(store, &row),
            None => Ok(false),
        });
        // Unread, a contact's may be one; nobody else's ever is.
        let exposed = exposed.await.unwrap_or_else(|err| {
            let may_be = known.is_none_or(Thread::contact_conversation);
            eprintln!("pill-hub: whether the harness of thread {thread} may stay up could not be read, so it is {}: {err}", if may_be { "ended" } else { "left" });
            may_be
        });
        if exposed {
            self.end_host_session(thread, &node);
        }
    }

    /// A turn's start in `thread`, which no machine runs: the thread left
    /// the server it began on. The record is not asked to let it in (asked of
    /// no machine, it would run the thread's turn nowhere), and it is closed,
    /// as its end is never taken. A turn of the record's own, held back while
    /// that one showed open, is looked at again.
    async fn begun_nowhere(&mut self, thread: &ThreadId) {
        if self.transcripts.view(thread).is_some_and(|view| view.turn_open) {
            self.close_left_turn(thread);
        }
        if self.thread(thread).await.is_some_and(|row| row.state == ThreadState::Running) {
            Box::pin(self.dispatch(thread, None, false)).await;
        }
    }

    /// The turn `thread`'s node began at `seq` is the one the record runs, if
    /// `row`, read just now, runs `of` (None: a start that names no turn may
    /// be of any, [`mark_matches_turn`]). Where it runs is told where the
    /// record does not know: its node began it on a sandbox's link before the
    /// hub placed the turn it wanted (or on the machine the thread was moved
    /// to, the record still showing the sandbox it left). Never for one the
    /// hub sent: that is placed before it is. Refused there, the record's turn
    /// ends failed with why, and it is stopped on the link.
    ///
    /// Only then is it noted as begun, so it never ends as a message its node
    /// never began (#26999), and open again if the hub ended it before its
    /// start was written ([`crate::transcripts::Transcripts::let_in`]): never
    /// by the start of a turn that is over, whatever else the thread runs.
    async fn begun_as(&mut self, thread: &ThreadId, seq: u64, row: Option<Thread>, of: Option<&TurnId>) -> Begun {
        let runs = |row: Option<Thread>| match row {
            None => Err(Begun::Runs(None)),
            Some(row) if row.state != ThreadState::Running => Err(Begun::Over),
            Some(row) if !mark_matches_turn(of, row.turn.as_ref()) => Err(Begun::Another),
            Some(row) => Ok(row),
        };
        let mut row = match runs(row) {
            Ok(row) => row,
            Err(not) => return not,
        };
        if turn_unplaced(&row) {
            if let Err(why) = self.note_turn_on_link(thread, row.turn.as_ref()).await {
                self.refused_on_link(&row, seq, why).await;
                return Begun::Refused;
            }
            // The record may have moved on while it was told.
            row = match runs(self.thread(thread).await) {
                Ok(row) => row,
                Err(not) => return not,
            };
        }
        self.transcripts.let_in(thread, seq);
        if let Some(turn) = row.turn.clone() {
            let sent = self.transcripts.view(thread).map(|view| view.sent).unwrap_or_default();
            self.started_turn.insert(thread.clone(), (turn, seq, sent));
        }
        Begun::Runs(row.turn)
    }

    async fn take_mark(&mut self, thread: ThreadId, seq: u64, mark: TurnMark) {
        // The record's turn it is of, and whether that is the one it runs: one
        // of another, sent again after a rollback, say, says nothing of it.
        let of = self.marked_turn(&thread, &mark);
        let stands = Box::pin(self.mark_stands(&thread, seq, &mark, of.as_ref())).await;
        // A mark held behind a probe, of a compaction turn of the hub's own
        // (one a restart or a lost connection forgot, held again first).
        if Box::pin(self.lost_compaction_mark(&thread, seq, &mark)).await {
            return;
        }
        Box::pin(self.adopt_compaction_for_mark(&thread, seq, &mark)).await;
        if self.compacting.contains_key(&thread) && Box::pin(self.compaction_mark(&thread, seq, &mark)).await {
            return;
        }
        // The start of a standalone compaction not held again, its node away
        // or back and not yet taken up ([`Runner::up_on`]): never a turn its
        // node began, as for a reconcile. That node's `NodeUp` decides.
        if matches!(mark, TurnMark::Started { .. }) && !self.compacting.contains_key(&thread) && self.transcripts.view(&thread).is_some_and(|view| standalone_message(&view.sent).is_some()) {
            return;
        }
        match mark {
            // The start of a named turn the record does not run is one of two
            // things. Its last turn, ended there before it began and running
            // on its node now, is let in again below ([`MarkStands::Late`]):
            // dropped, it would run with nobody able to stop it. Any other is
            // sent again of a turn long over, or lost to the record: never
            // let in, as a turn the node began by itself would be. Unread, a
            // reconcile finds it open.
            TurnMark::Started { .. } if matches!(stands, MarkStands::Astray | MarkStands::Unread) => {
                // Another turn's start, come after the turn made since: its
                // node took that one's frame all the same, so the files it
                // brought are the session's, though it was given up unheard.
                // By its name alone: never the running turn's frame, nor,
                // unread, anyone's; nor where it is of a compaction handed
                // ahead of that turn ([`inline::SessionInline::compacts_ahead`]).
                if let Some(turn) = of.as_ref().filter(|_| stands == MarkStands::Astray) {
                    if let Some(held) = self.inline_spent.get_mut(&thread) {
                        held.begun(Some(turn), seq);
                    }
                }
            }
            // Its last turn too, but stopped by a member: it stays stopped.
            // Its end behind it (a run refused as it was let go) is that
            // turn's own, and ends nothing; one that does run is stopped.
            TurnMark::Started { .. } if stands == MarkStands::Stopped => {
                if !self.start_over(&thread, seq) {
                    let row = self.thread(&thread).await;
                    self.stop_unadmitted(&thread, row.as_ref(), seq).await;
                }
            }
            TurnMark::Started { harness: started_on, turn_id: named, .. } => {
                // The record has been told this turn's end already, or the
                // start is below an end accounted for already
                // ([`ThreadView::told_seq`]): that run is over, as an end
                // above it closed it, and it is not a turn to adopt. A turn
                // the hub ended with no `upto` accounts every end its node
                // shows, one written as it ended included, and that end is
                // then never told (the `Ended` guard below): adopted, the
                // start would leave the thread running with nothing on its
                // node until the stale sweep (Track C R3). A new start,
                // replayed or not, is above every accounted end.
                let over = self.start_over(&thread, seq);
                // A turn began: what it was handed has its own end to come,
                // and a carry-on kept on disk until its node began it has
                // been (HC-R2). A start over already says so too where it
                // came after them (a carry-on its node ran to its end while
                // the hub was away); one from before them, replayed, never
                // ends a newer handoff's or carry-on's watch.
                if start_clears_handed_over(over, self.handed_over.get(&thread), seq) {
                    self.handed_over.remove(&thread);
                }
                // Begun by the node itself while the hub still holds a pickup
                // it has not handed: that one has not begun. It stays, in
                // memory and on disk (as it is now), until this turn's end
                // says whether anything is left to take up
                // ([`Runner::overtaking_turn_ended`]).
                let unhanded = self.pickup_unhanded(&thread);
                if let Some(from) = unhanded.filter(|from| !over && start_supersedes_pickup(Some(*from), seq)) {
                    Box::pin(self.hold_pickup_again(&thread, from)).await;
                }
                if unhanded.is_none() && start_clears_pending_recovery(over, self.transcripts.view(&thread).as_ref(), seq) {
                    self.pickup_begun(&thread);
                }
                if over {
                    return;
                }
                // Its node took the turn it was handed, whatever comes of
                // its answer: the files it brought are the session's. Never
                // said by a compaction's start (above), which brought none.
                if let Some(held) = self.inline_spent.get_mut(&thread) {
                    held.begun(of.as_ref(), seq);
                }
                // Begun on a server as its thread left it: let go of there,
                // so no machine runs it now.
                self.leave_refusing_server(&thread).await;
                let Some(node) = self.transcripts.view(&thread).and_then(|view| view.runner()) else {
                    return Box::pin(self.begun_nowhere(&thread)).await;
                };
                #[cfg(test)]
                begun_gate::pass(&thread, begun_gate::At::Read).await;
                let row = self.thread(&thread).await;
                // Another turn was let in since this start was read as the
                // last one's: astray now, it says nothing of that turn.
                if row.as_ref().is_some_and(|row| row.state == ThreadState::Running && !mark_matches_turn(of.as_ref(), row.turn.as_ref())) {
                    return;
                }
                self.busy.insert(thread.clone(), node);
                let Some(row) = row else { return };
                // The message handed for it goes with the turn that began.
                if let Some(flight) = self.in_flight.get_mut(&thread).filter(|flight| flight.turn.is_none()) {
                    flight.turn = row.turn.clone();
                    self.keep_in_flight(&thread);
                }
                // The record's running turn began on its node.
                if row.state == ThreadState::Running {
                    if let Begun::Runs(Some(_)) = Box::pin(self.begun_as(&thread, seq, Some(row.clone()), of.as_ref())).await {
                        self.note_turn_taken(&thread, seq, &row, of.as_ref()).await;
                        // Background work done as its node began this turn
                        // is told now: before its end, however close behind.
                        self.flush_holds_work_clear(&thread, seq).await;
                    }
                    return;
                }
                if row.state == ThreadState::Archived {
                    return;
                }
                // The node began a turn the record did not start: after a
                // crash the engine runs a cut turn again by itself, a
                // helper's first turn is begun by its parent, a message
                // given as the last turn ended begins the next, and a
                // harness wakes itself when its own background work is
                // done. The record is asked as for any other turn, for a
                // person when a member's message is what it takes; where
                // room is all it lacks, the record lets it in over that
                // room and counts it (`hub.turn_begun`): stopping it would
                // free nothing, and what it was for would be lost (B46).
                // From then it is a turn like any other: stopped, ended,
                // watched, turned off and asked about as the record's own.
                // Whether a person waits is read before the record is
                // asked, so a thread that waits for something else enters
                // the queue already as one a person waits for.
                let person_waiting = self.member_waits(&thread, &row, seq).await;
                // Why it woke, for the usage events of its model requests
                // ([`node_begun_wake`]). Noted once the record has said
                // where it stands (below).
                let woke = node_begun_wake(&row, started_on.as_deref(), self.config.harness.as_deref(), person_waiting);
                let started_at = self.clock.now();
                // One id per start: asked again (a hub that restarts, a
                // node that comes back), it is answered as it was then, or
                // refused as asked before with another answer; either way
                // where the thread stands now says.
                let id = format!("turn-begun:{thread}:{seq}");
                let node = self.transcripts.view(&thread).and_then(|view| view.runner());
                // On a cloud sandbox's link, with where it runs: let in and
                // placed in one write, so its first call finds it there.
                let (sandbox_provider, sandbox_workspace) = match node.as_ref().filter(|link| self.outbox.is_sandbox_link(link)) {
                    Some(link) => self.placed_on_link(&thread, &row, link).await,
                    None => (None, None),
                };
                // Beside the turn the hub last sent there: in the machine's
                // Isolated VM if that one was.
                let in_vm = node.as_ref().is_some_and(|node| self.sent_to_vm_of(&thread, node));
                let begun = Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting, node, sandbox_provider, sandbox_workspace, in_vm });
                #[cfg(test)]
                begun_gate::pass(&thread, begun_gate::At::Asked).await;
                // The turn it was let in as.
                let mut let_in = None;
                let asked = match self.record.hub(id, begun).await {
                    Ok(applied) if !applied.replayed => {
                        if matches!(applied.output, Output::Started) {
                            let started = applied.events.iter().find(|event| event.kind == EventKind::TurnStarted && event.row.id == thread.as_str());
                            let_in = started.and_then(|event| TurnId::parse(event.detail["turn"].as_str()?).ok());
                        }
                        matches!(applied.output, Output::Started | Output::Skipped { .. })
                    }
                    Ok(_) | Err(Rejected::IdReused { .. }) => true,
                    // An ask of its own blocks it, or it may take no turn,
                    // or none in that sandbox.
                    Err(why) => {
                        if matches!(&why, Rejected::Invalid { reason } if placement_refusal(reason).is_some()) {
                            eprintln!("pill-hub: thread {thread}'s turn its node began on a sandbox link may not run there ({why}): it is stopped");
                        }
                        false
                    }
                };
                // Its marks go on naming the turn it was handed as.
                if let (Some(turn), Some(named)) = (let_in.clone(), named) {
                    self.transcripts.set(&thread, Meta::Adopted(AdoptedTurn { turn, named }));
                }
                #[cfg(test)]
                begun_gate::pass(&thread, begun_gate::At::LetIn).await;
                // Let in, or running already, as the record answered: which
                // turn it runs by now, if any, only its row says. One the
                // record had running already, or let in by a hub that did
                // not say where, is told so now (`#19755` P2-1).
                let begun = match asked {
                    true => {
                        let row = self.thread(&thread).await;
                        Box::pin(self.begun_as(&thread, seq, row, let_in.as_ref().or(of.as_ref()))).await
                    }
                    false => Begun::Over,
                };
                match begun {
                    Begun::Runs(turn) => {
                        // Let in, it is the record's turn now, and its
                        // requests name it: noted by its id.
                        if turn.is_some() {
                            self.flush_holds_work_clear(&thread, seq).await;
                        }
                        self.note_node_begun_wake(&thread, turn.map(|turn| turn.to_string()), started_at, woke);
                        self.tokens.clear_refused_running(&thread);
                        self.refused_begun.remove(&thread);
                        return;
                    }
                    Begun::Another | Begun::Refused => return,
                    // Kept out, or over since (stopped, archived).
                    Begun::Over => {}
                }
                self.stop_unadmitted(&thread, Some(&row), seq).await;
            }
            TurnMark::Ended { outcome, error, how, grant, prompt_persisted, .. } => {
                #[cfg(debug_assertions)]
                if end_mark_dropped_for_test(&self.outbox, &thread) {
                    return;
                }
                // A refusal of this turn (stopped, over or not admitted)
                // ends with it: a node whose "runs none" never came keeps no
                // latch that would refuse its next wake or background work
                // (B50 R2). A cut turn's end never comes here: it comes as
                // `Msg::CutEnded`, which lets go of the same. Whether the
                // queue is weighed again for a turn the hub refused is the
                // runner's own to say ([`Runner::refused_turn_ended`]),
                // never this latch's: a node's word that it is at rest lets
                // go of it off the wire, before its end is read here.
                // Another turn's end lifts none here, but for the last turn's
                // own ([`Runner::lift_last_turns_refusal`]).
                if matches!(stands, MarkStands::Running | MarkStands::Ahead) {
                    self.tokens.lift_refusal(&thread, seq);
                }
                // An end accounted for already ([`ThreadView::told_seq`]): a
                // reconcile read it first (a cut its node sent as it was
                // welcomed, taken up there) and the turn running now is
                // another's, its carry-on's. Told twice it would end that
                // one, count its crash again and lose its carry-on (Track C
                // Step 4b): it ends nothing. Nor does the very end the turn
                // was cut from to run again (`cut_from`), whatever the view
                // says: held at a broker's rotation, reported to the broker
                // or ended, it would act on the run again the cut started
                // (B110 Review 3 note 1). Checked before any of that.
                if end_accounted(self.transcripts.view(&thread).as_ref(), self.cut_from.get(&thread).copied(), seq) {
                    if self.settled.get(&thread).is_some_and(|ended| *ended <= seq) {
                        self.settled.remove(&thread);
                    }
                    // Ending nothing, it still lets go of its own refusal.
                    if stands != MarkStands::Running {
                        if let Some(row) = self.thread(&thread).await {
                            self.lift_last_turns_refusal(&row, seq, of.as_ref());
                        }
                    }
                    return;
                }
                match stands {
                    // It may be the running turn's: left untold, so the stale
                    // sweep settles it once the thread can be read.
                    MarkStands::Unread => return,
                    MarkStands::Astray => return Box::pin(self.astray_end(&thread, seq, of.as_ref())).await,
                    // Said before the turn behind it is handed, as it may be
                    // on the same grant.
                    MarkStands::Ahead => {
                        self.report_refused_grant(&thread, outcome, how, error.as_deref(), grant.as_ref());
                        return Box::pin(self.ahead_end(&thread, seq)).await;
                    }
                    // Only a start stands so.
                    MarkStands::Running | MarkStands::Late | MarkStands::Stopped => {}
                }
                self.busy.remove(&thread);
                self.handed_over.remove(&thread);
                self.report_refused_grant(&thread, outcome, how, error.as_deref(), grant.as_ref());
                // A canary of a harness's usage-limit watch got through, or
                // hit the limit again; any turn that got through counts its
                // thread's automatic resumes again from none.
                self.watch_turn_end(&thread, outcome, how, error.as_deref()).await;
                // A coordinator ending turn after turn alike, calling no
                // tool, is told of once (B96 follow-up 5). It only watches:
                // whatever follows goes on as it would.
                self.watch_dead_turn(&thread, seq, outcome, error.as_deref(), how).await;
                // A turn on an account leased from the grant broker that
                // failed on a limit, a refused token or Google turning the
                // account away (not one stopped, nor one cut, which runs
                // again as it was): the broker is told, so it sets the
                // account aside, and the turn, tried again, is leased another.
                let reported = match (outcome, how, error.as_deref()) {
                    (TurnOutcome::Failed, how, Some(error)) if how != Some(wire::TurnEnd::Cut) => self.report_lease_failure(&thread, error, how == Some(wire::TurnEnd::Stopped), grant.as_ref()).await,
                    _ => None,
                };
                let rotated = reported.as_ref().is_some_and(|reported| reported.rotate);
                if self.settled.get(&thread).is_some_and(|ended| *ended <= seq) {
                    self.settled.remove(&thread);
                }
                // A run that began before a restart and failed after it: the
                // message its harness never read, a held turn's or not, is in
                // hand again first, as kept on disk, so it is never lost.
                if outcome == TurnOutcome::Failed {
                    self.restore_unread(&thread, seq, error.as_deref()).await;
                }
                // A member's message the turn answered in full: the
                // decisions it settled are captured beside, never holding
                // up the reply (Wave HM-5). Only where its words are all
                // its sender's: one carrying someone else's folded in (a
                // peer's or the hub's steer onto a member's message held
                // and run again) is never captured as that member's.
                if let Some(flight) = self
                    .in_flight
                    .get(&thread)
                    .filter(|flight| outcome == TurnOutcome::Completed && !matches!(how, Some(wire::TurnEnd::Stopped | wire::TurnEnd::Cut)) && words_all_its_senders(&self.folded_in(&thread, &flight.message), &flight.message))
                {
                    crate::decision_ledger::capture_after_turn(&self.record, &self.transcripts, &thread, flight.turn.as_ref(), &flight.message, seq);
                }
                // The pictures its reply names by a path where it ran, kept
                // now while its machine or sandbox is still there, beside
                // the turn's end, never holding it up. Where the turn began
                // is read from the store back from its end: a next turn may
                // already have begun.
                crate::reply_media::snapshot_after_turn(self.tools.way().clone(), thread.clone(), seq);
                // The message it was handed, when it failed before its
                // harness wrote anything: put back, never lost.
                let unanswered = self.unanswered(&thread, seq, outcome, how, error.as_deref()).await;
                // A hub carry-on that failed or was cut before its harness
                // wrote, with no message of its own to put back: what it was
                // handed is taken back now, before it is held, carried on
                // after its cut, run again or failed for good (HM-15b), so
                // each of those runs is told it again.
                // Its harness wrote the prompt into its session before it
                // failed (`prompt_persisted`): it read the carry-on and what
                // came with it, so nothing is taken back to be told again.
                Box::pin(self.carry_on_unwritten(&thread, seq, outcome, how, error.as_deref(), unanswered.is_some() || prompt_persisted)).await;
                // Cut under it, nobody asking: it runs again. A sign-in's
                // run once more stays that in its carry-on, with its count:
                // the row is read whatever is in memory, so a hub restarted
                // meanwhile reads both from the record's last end before the
                // cut overwrites it (B110 Review 1 P2-2).
                if how == Some(wire::TurnEnd::Cut) {
                    let again = self.signed_in_again.get(&thread).cloned();
                    let row = self.thread(&thread).await;
                    let was_again = signed_in_again_runs(again.as_ref(), row.as_ref().and_then(|row| row.turn.as_ref()), row.as_ref().and_then(|row| row.last_turn.as_ref()));
                    let runs = signin_runs_known(was_again, self.signin_runs.get(&thread).copied(), row.as_ref().and_then(|row| row.last_turn.as_ref()));
                    // A node or engine that goes down again and again in the
                    // middle of the turn with no progress between (HC-R2 C6
                    // boot loop) stops taking it up after a few: it ends cut.
                    let started = self.transcripts.view(&thread).map_or(0, |view| view.started_seq);
                    let progress = self.progress_since(&thread, started, seq, error.as_deref()).await;
                    let spent = match self.count_crash(&thread, seq, progress, false).await {
                        CrashStep::Spent(spent) => {
                            self.tell_crash_spent(&thread, seq, error.as_deref().unwrap_or("its node or engine went down under it again and again"), spent).await;
                            true
                        }
                        CrashStep::Resume(_) => false,
                    };
                    if !spent && self.cut(&thread, seq, error.clone()).await {
                        if was_again {
                            self.sign_in_again_carried(&thread, row.and_then(|row| row.turn), runs).await;
                        }
                        return;
                    }
                }
                // A handoff's first turn its target refused as too long, its
                // harness having written nothing: compiled again with its
                // budget tightened, a tier down, and run once more with its
                // own message at the head of its queue. Once only: refused
                // again, it fails as any turn does. And a native resume of a
                // slot (NH-3) whose first turn failed before its harness
                // wrote anything: that slot is never offered a resume again,
                // and the message runs once more from the whole
                // conversation. One call site for both: each one more in
                // this frame costs every turn's end its stack.
                if let Some(message) = unanswered.as_ref().filter(|_| outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped)) {
                    if let Some((reason, key)) = self.handoff_runs_again(&thread, &message.id, error.as_deref()) {
                        if self.cut_requeued(&thread, seq, reason, message, key).await {
                            // The message it runs once more with, by the id it
                            // waits under now: never run once more again.
                            let head = self.in_flight.get(&thread).and_then(|flight| flight.requeued.clone()).unwrap_or_else(|| message.id.clone());
                            self.handoff_retried.insert(thread.clone(), head);
                            return;
                        }
                    }
                }
                // Its harness wrote the message into its own session before
                // it failed, with nothing else to show (Antigravity appends
                // the prompt to its transcript as it takes it, then the
                // model fails): that session has it. Every run again below
                // goes on in that session, so it is told to carry on, never
                // handed the message again, nor is it put back in the queue
                // (each would be one more copy of it there). A handoff's
                // fresh run above, which discards that session, still runs
                // with it; one it put back already stays as it is.
                let unanswered = match unanswered {
                    Some(_) if prompt_persisted && self.in_flight.get(&thread).is_none_or(|flight| flight.requeued.is_none()) => {
                        self.let_go_unread(&thread);
                        None
                    }
                    unanswered => unanswered,
                };
                // A probe of an outage (its thread sent first by its
                // harness's watch) that failed on it again: never held nor
                // run again on a fresh process, so it gives its room back at
                // once and the watch's backoff alone says when the next goes.
                let probe_failed = outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && self.outage_probe_failed(&thread, error.as_deref());
                // Stopped at a limit: held, and run again once there is
                // capacity, rather than failed.
                let before = self.retrying.remove(&thread);
                if outcome == TurnOutcome::Failed
                    && how != Some(wire::TurnEnd::Stopped)
                    && !probe_failed
                    && (rotated || error.as_deref().is_some_and(retryable))
                    && self.hold(&thread, seq, error.as_deref().unwrap_or_default(), before, reported).await
                {
                    if let Some(message) = &unanswered {
                        self.held_unread(&thread, seq, &message.id);
                    }
                    return;
                }
                // Refused a sign-in: run once more on a fresh process, told
                // to carry on. Refused again before its harness wrote
                // anything, the sign-in itself is wrong, and the turn fails
                // with why; refused again after progress (a leased token
                // that lapsed again), it runs once more again, up to the
                // hub's most (B110). A turn someone stopped stays stopped,
                // whatever its harness said last.
                let again = self.signed_in_again.remove(&thread);
                let refusal = error.as_deref().filter(|error| outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && signin_refused(error));
                // A passing fault reads the row too: with nothing in memory
                // (a hub restarted meanwhile), the record's last end says
                // whether the turn run again is a run once more (#3886 M2).
                // So does a crash picked up again (B110 Review 1 P2-2).
                let faulted = outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && error.as_deref().is_some_and(|error| transient_resume(error) || file_decode_refusal(error) || content_blocked(error) || is_unplanned_crash(error));
                let row = if again.is_some() || refusal.is_some() || faulted { self.thread(&thread).await } else { None };
                let current = row.as_ref().and_then(|row| row.turn.clone());
                let tried = signed_in_again_runs(again.as_ref(), current.as_ref(), row.as_ref().and_then(|row| row.last_turn.as_ref()));
                // How many times it has run once more (B110), read now:
                // any run again below overwrites the record's last end a
                // hub restarted meanwhile would read it from (Review 1
                // P2-2). Carried with the guard on every run again.
                let signin_runs = signin_runs_known(tried, self.signin_runs.get(&thread).copied(), row.as_ref().and_then(|row| row.last_turn.as_ref()));
                // Refused a sign-in through Pill's own gateway, in words a
                // gateway away for a moment leaves (a hub or gateway
                // restarting): run again from the count of passing faults,
                // each after a wait, never the one run once more at once
                // and then failed. Past the count, it fails with why. On
                // its own account, a refusal is as it always was.
                let gateway_auth = match refusal {
                    Some(refused) if !probe_failed && gateway_transient_auth_refusal(refused) => self.thread_uses_gateway(&thread, row.as_ref()).await,
                    _ => false,
                };
                if let Some(refused) = refusal.filter(|_| gateway_auth) {
                    let stopped = stop_asked_for(self.stop_asked.get(&thread), current.as_ref());
                    if !stopped && self.resume_transient(&thread, seq, refused, unanswered.as_ref(), ResumeKind::GatewayAuth).await {
                        // A run once more after a refused sign-in on its
                        // own account (before its auth changed) stays that.
                        match sign_in_again_resumed(again, tried, current.as_ref()) {
                            AgainResumed::Note => self.sign_in_again_carried(&thread, current, signin_runs).await,
                            AgainResumed::Keep(again) => {
                                self.signed_in_again.insert(thread.clone(), again);
                            }
                            AgainResumed::Gone => {}
                        }
                        return;
                    }
                    let spent = self.transcripts.view(&thread).and_then(|view| view.resumed).is_some_and(|kept| kept.count >= MAX_TRANSIENT_RESUMES);
                    if !stopped && spent {
                        if let Some(alarm) = self.dead_turns.resumes_spent(&thread, MAX_TRANSIENT_RESUMES) {
                            self.tell_dead_run(&thread, alarm).await;
                        }
                    }
                }
                // Refused again in a run once more: the sign-in itself is
                // wrong only when that run wrote nothing of its own first.
                // One let in that made progress, then refused again (a
                // leased token that lapsed again in a long turn), runs once
                // more again, as a held turn's streak starts again after a
                // run that wrote anything, up to the hub's most in all
                // (B110).
                let signin_most = u32::from(self.config.max_signin_runs.max(1));
                // Words that were only the refusal it streamed are nothing
                // written (Review 1 P2-1).
                let wrote = tried && refusal.is_some() && !gateway_auth && self.ended_run_wrote(&thread, seq, error.as_deref()).await;
                if wrote && signin_runs >= signin_most {
                    eprintln!("pill-hub: thread {thread} was refused a sign-in again after {signin_runs} runs once more; it fails with why");
                }
                let refused = refusal.filter(|_| !gateway_auth && signin_runs_once_more(tried, wrote, signin_runs, signin_most));
                let stopped = refused.is_some() && stop_asked_for(self.stop_asked.get(&thread), current.as_ref());
                if let Some(refused) = refused.filter(|_| !stopped) {
                    let refused: String = refused.chars().take(300).collect();
                    let run = signin_runs.saturating_add(1);
                    let reason = signin_cut_reason(&refused, run, signin_most);
                    let text = self.config.signin_again.clone();
                    // One its harness never read runs again with its own
                    // message, back at the head of its queue; else told to
                    // carry on.
                    // A handoff its turn carried settles first, so the turn
                    // run again is a handoff again where it never took.
                    self.settle_handoff_before_cut(&thread).await;
                    let again = match &unanswered {
                        Some(message) => self.cut_requeued(&thread, seq, reason, message, "requeue-signin").await,
                        None => self.cut_as(&thread, seq, Some(reason), text).await,
                    };
                    if again {
                        eprintln!("pill-hub: thread {thread} was refused a sign-in ({refused}); running it once more on a fresh process ({run} of {signin_most})");
                        self.signed_in_again_after(&thread, current).await;
                        self.signin_runs.insert(thread.clone(), run);
                        return;
                    }
                }
                // A passing fault of its provider (B69): run again on a
                // fresh process, told to carry on (or with its own message,
                // when its harness never read it), a bounded number of times
                // in a row. Past them, it fails with why. A turn someone
                // stopped stays stopped.
                if let Some(fault) = error.as_deref().filter(|error| !gateway_auth && !probe_failed && outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && transient_resume(error)) {
                    let stopped = self.stop_asked.contains_key(&thread) && {
                        let turn = self.thread(&thread).await.and_then(|row| row.turn);
                        stop_asked_for(self.stop_asked.get(&thread), turn.as_ref())
                    };
                    if !stopped && self.resume_transient(&thread, seq, fault, unanswered.as_ref(), ResumeKind::of(fault)).await {
                        // A run once more after a refused sign-in stays
                        // that, with its count: a refusal after this run
                        // again fails as it would have, unless that run
                        // wrote first (B110); the fault's run again gives
                        // no fresh run once more of its own. Run again
                        // already by a reconcile while it waits for a
                        // resource (no turn yet), the guard stays as the
                        // reconcile left it.
                        match sign_in_again_resumed(again, tried, current.as_ref()) {
                            AgainResumed::Note => self.sign_in_again_carried(&thread, current, signin_runs).await,
                            AgainResumed::Keep(again) => {
                                self.signed_in_again.insert(thread.clone(), again);
                            }
                            AgainResumed::Gone => {}
                        }
                        return;
                    }
                    // Its runs again are spent: a coordinator that failed
                    // alike each time is told of now, before the turn fails.
                    let rotated_out = ResumeKind::of(fault) == ResumeKind::LeaseRotated;
                    let spent = self.transcripts.view(&thread).and_then(|view| view.resumed).is_some_and(|kept| (if rotated_out { kept.rotations } else { kept.count }) >= MAX_TRANSIENT_RESUMES);
                    if !stopped && spent {
                        if let Some(alarm) = self.dead_turns.resumes_spent(&thread, MAX_TRANSIENT_RESUMES) {
                            self.tell_dead_run(&thread, alarm).await;
                        }
                    }
                }
                // A file or image its model's provider could not decode (B96
                // follow-up 9), on Antigravity: its engine retired the
                // session on this first refusal and replays the
                // conversation into a fresh one as text alone, so the turn
                // runs again at once, told to carry on without that file
                // (or with its own message, when its harness never read
                // it), from the same bounded count as a passing fault.
                // Past it, it fails with why. On any other harness it is
                // not run again. A turn someone stopped stays stopped.
                // A reply its content safety filters blocked, on
                // Antigravity too, runs again the same way, but once.
                let row_harness = row.as_ref().and_then(|row| row.harness.as_deref());
                let failed = error.as_deref().filter(|_| !gateway_auth && !probe_failed && outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && row.is_some());
                if let Some((fault, kind)) = failed.and_then(|error| Some((error, antigravity_runs_again(row_harness, self.config.harness.as_deref(), error)?))) {
                    let stopped = stop_asked_for(self.stop_asked.get(&thread), current.as_ref());
                    if !stopped && self.resume_transient(&thread, seq, fault, unanswered.as_ref(), kind).await {
                        // A run once more after a refused sign-in stays
                        // that, as after a passing provider fault.
                        match sign_in_again_resumed(again, tried, current.as_ref()) {
                            AgainResumed::Note => self.sign_in_again_carried(&thread, current, signin_runs).await,
                            AgainResumed::Keep(again) => {
                                self.signed_in_again.insert(thread.clone(), again);
                            }
                            AgainResumed::Gone => {}
                        }
                        return;
                    }
                    let spent = self.transcripts.view(&thread).and_then(|view| view.resumed).is_some_and(|kept| kept.count >= kind.most());
                    if !stopped && spent {
                        if let Some(alarm) = self.dead_turns.resumes_spent(&thread, kind.most()) {
                            self.tell_dead_run(&thread, alarm).await;
                        }
                    }
                }
                // Its harness's process ended under it unplanned (HC-R2 C4:
                // a `SIGKILL`, an out-of-memory kill, an unexpected exit),
                // not a passing provider fault run again above: picked up
                // again on a fresh process, silently, with no one asked,
                // a bounded number of times in a row with no progress. A
                // turn someone stopped stays stopped.
                if let Some(crash) = error.as_deref().filter(|error| !gateway_auth && !probe_failed && outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped) && !transient_resume(error) && !file_decode_refusal(error) && !content_blocked(error) && is_unplanned_crash(error)) {
                    if self.resume_crash(&thread, seq, crash, unanswered.as_ref()).await {
                        // A run once more after a refused sign-in stays
                        // that, as after a passing provider fault.
                        match sign_in_again_resumed(again, tried, current.as_ref()) {
                            AgainResumed::Note => self.sign_in_again_carried(&thread, current, signin_runs).await,
                            AgainResumed::Keep(again) => {
                                self.signed_in_again.insert(thread.clone(), again);
                            }
                            AgainResumed::Gone => {}
                        }
                        return;
                    }
                }
                // Failed for good before its harness wrote anything: its
                // message waits at the head of the queue again.
                if let Some(message) = unanswered {
                    Box::pin(self.put_back_unanswered(&thread, seq, &message, how, error.as_deref())).await;
                }
                // A context its provider rejects the same way each time:
                // the error says how to get past it, more firmly in a row.
                let compacted = self.transcripts.view(&thread).map_or(0, |view| view.compacted_seq);
                let error = self.context_rejections.turn_ended(&thread, seq, outcome, how == Some(wire::TurnEnd::Stopped), compacted, error);
                // Failed for good at a usage, rate or quota limit (past what
                // a turn may be held): its harness's watch resumes it once
                // the harness has capacity again, unless a person acts first.
                // Or by a provider outage, a `529`, `503` or `5xx` (past
                // what a turn may be held, or its runs again on a fresh
                // process spent): a thread sent first decides when.
                let stopped_at_limit = (outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped)).then(|| error.clone()).flatten().filter(|error| stop_kind_of(error).is_some());
                // Never one someone stopped: read now, as ending the turn
                // forgets the stop (#5178 P2-2).
                let stopped = stopped_at_limit.is_some() && self.stop_asked.contains_key(&thread) && {
                    let turn = self.thread(&thread).await.and_then(|row| row.turn);
                    stop_asked_for(self.stop_asked.get(&thread), turn.as_ref())
                };
                // A run that wrote anything of its own before the limit got
                // through as far as its watch is concerned: its automatic
                // resumes count again from none, as a held turn's streak
                // does, so a long task stopped now and then at a long limit
                // is never left for a person while it makes progress.
                let wrote = stopped_at_limit.is_some() && !stopped && self.ended_run_wrote(&thread, seq, None).await;
                // One its node began by itself, ahead of a pickup not handed
                // yet: settled with it (`started_turn` is this turn's own
                // start, never that of the one the pickup was cut from). A
                // hub restarted since it began never saw that start: its
                // node's view says it, with nothing handed for the turn.
                if self.again.contains_key(&thread) {
                    let turn = Box::pin(self.thread(&thread)).await.and_then(|row| row.turn);
                    let seen = self.started_turn.get(&thread).filter(|(began, ..)| Some(began) == turn.as_ref()).map(|(_, at, _)| *at);
                    let shown = || self.transcripts.view(&thread).filter(|view| !sent_for_turn(&view.sent, turn.as_ref())).map(|view| view.started_seq);
                    if let Some(started) = seen.or_else(shown) {
                        let completed = outcome == TurnOutcome::Completed && !matches!(how, Some(wire::TurnEnd::Stopped | wire::TurnEnd::Cut));
                        Box::pin(self.overtaking_turn_ended(&thread, turn.as_ref(), started, seq, completed)).await;
                    }
                }
                #[cfg(debug_assertions)]
                paused_for_test("PILL_HUB_TEST_PAUSE_TURN_END").await;
                self.end_turn_of_upto(&thread, of, format!("turn-ended:{thread}:{seq}"), how_of(outcome), error, Some(seq)).await;
                // The thread at rest, before its next turn is asked for.
                #[cfg(debug_assertions)]
                paused_for_test("PILL_HUB_TEST_PAUSE_TURN_ENDED").await;
                if let Some(error) = stopped_at_limit.filter(|_| !stopped) {
                    if wrote {
                        self.limit_watch.got_through(&thread);
                    }
                    self.watch_stopped(&thread, seq, &error, false, None).await;
                }
            }
        }
    }

    /// The record's turn `mark` of `thread` is of, if it names one: the one it
    /// names, or the one that was let in as ([`ThreadView::record_turn`]).
    pub(super) fn marked_turn(&self, thread: &ThreadId, mark: &TurnMark) -> Option<TurnId> {
        let named = mark_turn(mark)?;
        match self.transcripts.view(thread) {
            Some(view) => view.record_turn(Some(named)).cloned(),
            None => Some(named.clone()),
        }
    }

    /// Whose `mark`, at `seq`, of the record's turn `of` is
    /// ([`Runner::marked_turn`]), read from `thread`'s row once. The last
    /// turn's start is late, not astray, only where no end came after it on
    /// its node, and no compaction of the hub's own is there: what shows open
    /// may then be that one's. One a member stopped is told apart from one cut
    /// or closed some other way ([`Runner::is_user_stopped`]), which may run
    /// there still.
    async fn mark_stands(&self, thread: &ThreadId, seq: u64, mark: &TurnMark, of: Option<&TurnId>) -> MarkStands {
        if of.is_none() {
            return if self.ends_ahead(thread, mark).await { MarkStands::Ahead } else { MarkStands::Running };
        }
        #[cfg(test)]
        if let Some(stands) = stands_for_test::take(thread) {
            return stands;
        }
        let Some(row) = self.thread(thread).await else { return MarkStands::Unread };
        if row.state == ThreadState::Running {
            return if mark_matches_turn(of, row.turn.as_ref()) { MarkStands::Running } else { MarkStands::Astray };
        }
        let late = matches!(mark, TurnMark::Started { .. })
            && row.state != ThreadState::Archived
            && row.last_turn.as_ref().map(|last| &last.turn) == of
            && !self.compacting.contains_key(thread)
            && self.transcripts.view(thread).is_some_and(|view| view.ended_seq < seq && standalone_message(&view.sent).is_none());
        match late {
            true if self.is_user_stopped(thread, of) => MarkStands::Stopped,
            true => MarkStands::Late,
            false => MarkStands::Astray,
        }
    }

    /// Whether the turn of `thread` its node began at `seq` is over for the
    /// record: it has been told this turn's end already, or the start is
    /// below an end accounted for already ([`ThreadView::told_seq`]).
    fn start_over(&self, thread: &ThreadId, seq: u64) -> bool {
        self.settled.get(thread).is_some_and(|ended| *ended > seq) || self.transcripts.view(thread).is_some_and(|view| start_already_over(&view, seq))
    }

    /// The end at `seq` of `of`, a turn the record does not run, is the last
    /// turn's own, which the hub stopped or refused before its node ended it:
    /// that refusal ends with it. Any other's lifts none, nor does it one of
    /// a turn begun since ([`crate::tokens::Tokens::lift_refusal`]): the run
    /// again of a turn cut there keeps its own. Nor any while the record runs
    /// a turn: the last one's was let go of as that turn was let in, so one
    /// that stands is that turn's, though its node has not begun it and the
    /// refusal still counts from the last turn's start.
    fn lift_last_turns_refusal(&self, row: &Thread, seq: u64, of: Option<&TurnId>) {
        if row.state != ThreadState::Running && of.is_some() && row.last_turn.as_ref().map(|last| &last.turn) == of {
            self.tokens.lift_refusal(&row.id, seq);
        }
    }

    /// The late end at `seq`, which names `named`, of a turn of `thread` the
    /// hub cut (`Msg::CutEnded`), or of a compaction of its own lost with its
    /// node (`compaction`): a refusal of what it ends is let go of
    /// ([`late_end_lifts`]). None where the thread cannot be read.
    pub(super) async fn lift_late_ends_refusal(&self, thread: &ThreadId, seq: u64, named: Option<&TurnId>, compaction: bool) {
        let Some(row) = self.thread(thread).await else { return };
        let view = self.transcripts.view(thread);
        let of = view.as_ref().map_or(named, |view| view.record_turn(named));
        let begun = self.started_turn.get(thread).filter(|(turn, at, _)| row.turn.as_ref() == Some(turn) && *at < seq);
        // Its node was handed that turn anew since it began there: the end is
        // the earlier run's, whether it names the turn or not, and the
        // refusal the later one's, which its node has not begun.
        if begun.zip(view.as_ref()).is_some_and(|((turn, _, sent), view)| handed_anew(sent, view, turn)) {
            return;
        }
        let began = begun.is_some();
        if late_end_lifts(&row, of, began, compaction) {
            self.tokens.lift_refusal(thread, seq);
        }
    }

    /// The end at `seq` of `of`, a turn of `thread` the record does not run
    /// ([`MarkStands::Astray`]): accounted for, so nothing looks at it again,
    /// and it ends, holds and reports nothing. A turn of the record's held
    /// back while that one showed open there waits for no other word: looked
    /// at again now. With none running, nothing of the thread's is on a node.
    async fn astray_end(&mut self, thread: &ThreadId, seq: u64, of: Option<&TurnId>) {
        // Read again, as what it accounts for is never settled after: unread,
        // or the running turn's by now, it is left untold for the sweep.
        let Some(row) = self.thread(thread).await else { return };
        let running = row.state == ThreadState::Running;
        if running && mark_matches_turn(of, row.turn.as_ref()) {
            return;
        }
        self.transcripts.set(thread, Meta::Told(seq));
        self.lift_last_turns_refusal(&row, seq, of);
        // A compaction there holds the thread until its own end.
        if self.compacting.contains_key(thread) {
            return;
        }
        if !running {
            self.busy.remove(thread);
            return;
        }
        if self.transcripts.view(thread).is_some_and(|view| !view.turn_open && !sent_for_turn(&view.sent, row.turn.as_ref())) {
            Box::pin(self.dispatch(thread, None, false)).await;
        }
    }

    /// Whether `row`'s running turn was never handed to its node
    /// ([`never_handed`]), so what the node runs or ended there, named by no
    /// turn, is one it began by itself ahead of it (its harness woke as the
    /// message was let in). Never where the end is the running turn's to
    /// settle all the same: a pickup of it the hub still holds, in memory
    /// (`again`) or on disk alone, which that turn overtook
    /// ([`Runner::overtaken`]), or a stop of the running turn, sent to what
    /// runs there. Nor where it may be of a compaction let go that ran after
    /// all: its own marks say so ([`Runner::adopt_compaction_for_mark`]), and
    /// its end accounted for before them would leave it held with none to
    /// come. A message put back to run again is in no pickup: it waits as any.
    fn begun_ahead(&self, row: &Thread, view: &ThreadView) -> bool {
        never_handed(row, view)
            && !self.again.contains_key(&row.id)
            && !view.pending_recovery.as_deref().is_some_and(|pending| pending.held && row.turn.as_ref().is_some_and(|turn| turn.as_str() == pending.turn))
            && !self.compacting_let_go.contains_key(&row.id)
            && !self.is_user_stopped(&row.id, row.turn.as_ref())
    }

    /// Whether `mark` of `thread` is the end of a turn its node began by
    /// itself ahead of the record's ([`Runner::begun_ahead`]).
    pub(super) async fn ends_ahead(&self, thread: &ThreadId, mark: &TurnMark) -> bool {
        if !matches!(mark, TurnMark::Ended { turn_id: None, .. }) {
            return false;
        }
        let (Some(row), Some(view)) = (self.thread(thread).await, self.transcripts.view(thread)) else { return false };
        self.begun_ahead(&row, &view)
    }

    /// Whether the last end `view` shows is one of a turn begun ahead of the
    /// running one ([`Runner::begun_ahead`]), and the record was not told of
    /// it. Not one the running turn runs again from.
    fn untold_ahead(&self, row: &Thread, view: &ThreadView) -> bool {
        let (resumed_from, cut_from, _) = self.untold_flags(row, view);
        ends_untold(view, resumed_from, false) && view.ended_turn_id.is_none() && !cut_from && !self.retrying.contains_key(&row.id) && self.begun_ahead(row, view)
    }

    /// The end `view` shows of a turn begun ahead of the running one is
    /// accounted for ([`Runner::untold_ahead`]), before that one is handed:
    /// its mark, still to be taken, would end it then. Whether there was one.
    pub(super) async fn let_go_untold_ahead(&mut self, row: &Thread, view: &ThreadView) -> bool {
        let ahead = self.untold_ahead(row, view);
        if ahead {
            let grant = self.end_said(&row.id, view.ended_seq).await.grant;
            self.report_untold_grant(&row.id, view, grant.as_ref());
            self.let_go_ahead(&row.id, view.ended_seq);
        }
        ahead
    }

    /// What the end of a turn of `thread` says of the grant it ran on
    /// (`grant`), told where grants are kept, before anything runs on it
    /// again: this turn, or the one that waited behind it
    /// ([`MarkStands::Ahead`]).
    ///
    /// Its provider refused the key the hub granted it (Muse Code's): a new
    /// one is minted once, at the hub, for every turn that ran on that key,
    /// and sent to the nodes. That goes on beside this: a mint asks the
    /// provider, and never holds the runner up.
    ///
    /// The node's own Cloud Code proxy refused a lease that lapsed there
    /// before the hub's renewal reached it: that lease is dropped now, so the
    /// next turn on it is leased afresh, never handed it. No account is
    /// blamed for it (`grant_broker::outcome_of`). A node that says the grant
    /// the turn ran on keeps a newer token it holds now: only the one that
    /// lapsed is dropped.
    fn report_refused_grant(&self, thread: &ThreadId, outcome: TurnOutcome, how: Option<wire::TurnEnd>, error: Option<&str>, grant: Option<&wire::TurnGrant>) {
        if let (Some(grant), Some(gateway)) = (grant.filter(|grant| grant.auth_rejected).cloned(), self.gateway.as_ref()) {
            let (grants, feed, now) = (self.grants.clone(), gateway.feed().clone(), self.clock.now());
            tokio::spawn(async move { grants.key_rejected(&feed, &grant, now).await });
        }
        if expired_lease_failure(outcome, how, error) {
            if let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()) {
                self.grants.invalidate_expired_lease(&node, grant, self.clock.now());
            }
        }
    }

    /// [`Runner::report_refused_grant`] of the last end `view` shows, one the
    /// record was not told of, run on `grant` as that end says
    /// ([`Runner::end_said`]). None said (an older node's, or one not read):
    /// the lease its node holds now is taken for it.
    fn report_untold_grant(&self, thread: &ThreadId, view: &ThreadView, grant: Option<&wire::TurnGrant>) {
        if let Some(outcome) = view.outcome {
            self.report_refused_grant(thread, outcome, view.ended_how, view.error.as_deref(), grant);
        }
    }

    /// The end at `seq` of a turn of `thread` its node began by itself ahead
    /// of the running one: accounted for, and nothing of the running turn's
    /// begun by it. A refusal of it goes with it, as when its mark is taken:
    /// found by a reconcile, that may never come.
    fn let_go_ahead(&mut self, thread: &ThreadId, seq: u64) {
        self.tokens.lift_refusal(thread, seq);
        self.transcripts.set(thread, Meta::Told(seq));
        self.busy.remove(thread);
        self.handed_over.remove(thread);
        self.started_turn.remove(thread);
        crate::reply_media::snapshot_after_turn(self.tools.way().clone(), thread.clone(), seq);
    }

    /// The end at `seq` of a turn of `thread` its node began by itself ahead
    /// of the running one ([`MarkStands::Ahead`]) ends, holds and runs again
    /// nothing. The running turn, held back while that one showed open, is
    /// looked at as one just started: nothing of it was handed.
    async fn ahead_end(&mut self, thread: &ThreadId, seq: u64) {
        self.let_go_ahead(thread, seq);
        Box::pin(self.dispatch(thread, None, true)).await;
    }

    /// The record's turn the start its node wrote at `seq` names, read from
    /// the stored piece: a view keeps no such word. None when unread.
    async fn started_turn_id(&self, thread: &ThreadId, seq: u64) -> Option<TurnId> {
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        let pieces = tokio::task::spawn_blocking(move || transcripts.read(&id, seq.checked_sub(1)?, 1, false).ok()).await.ok().flatten()?;
        pieces.into_iter().find(|piece| piece.seq == seq).and_then(|piece| match piece.turn? {
            TurnMark::Started { turn_id, .. } => turn_id,
            TurnMark::Ended { .. } => None,
        })
    }

    /// A handoff's first turn its target refused as too long, its harness
    /// having written nothing: the floor for that target steps a tier down
    /// and tightens ([`crate::handoff::Overflow`], kept for every later try
    /// there), and whether `message` is to run once more: once per message
    /// ([`Runner::handoff_retried`]). Its handoff then settles failed (the
    /// hub notes the thread where it ran before), so the run once more is a
    /// handoff again.
    pub(super) fn handoff_overflowed(&mut self, thread: &ThreadId, message: &str) -> bool {
        let Some(pending) = self.handoffs.get(thread) else { return false };
        let (mode, to_model) = match &pending.entry {
            pill_proto::transcript::EntryBody::Handoff { mode, to: pill_proto::transcript::HandoffEnd::Model { model, .. }, .. } => (mode.unwrap_or_default(), Some(model.clone()).filter(|model| !model.is_empty())),
            pill_proto::transcript::EntryBody::Handoff { mode, .. } => (mode.unwrap_or_default(), None),
            _ => (pill_proto::transcript::HandoffMode::Verbatim, None),
        };
        let to_harness = pending.to_harness.clone();
        // Refused again at a floor already set there: tighter still.
        let before = self.handoff_overflow.get(thread).filter(|kept| kept.to_harness == to_harness && kept.to_model == to_model).map_or(10, |kept| kept.tighten_tenths);
        let tighten_tenths = (before * crate::handoff::OVERFLOW_TIGHTEN_TENTHS / 10).max(1);
        self.handoff_overflow.insert(thread.clone(), crate::handoff::Overflow { floor: crate::handoff::step_down(mode), tighten_tenths, to_harness, to_model });
        if self.handoff_retried.get(thread).is_some_and(|retried| retried == message) {
            return false;
        }
        self.settle_handoff(thread, false);
        true
    }

    /// A handoff's first turn that offered a native resume (NH-3) failed
    /// before its harness wrote anything: that slot is never offered a
    /// resume again ([`Runner::resume_refused`]), and whether `message` is to
    /// run once more: once per message ([`Runner::handoff_retried`]). Its
    /// handoff settles failed, so the run once more is a handoff again,
    /// carrying the whole conversation.
    pub(super) fn handoff_resume_refused(&mut self, thread: &ThreadId, message: &str) -> bool {
        let Some(pending) = self.handoffs.get(thread).filter(|pending| pending.resumed) else { return false };
        let to_slot = pill_proto::wire::foreground_slot(&pending.to_harness);
        self.resume_refused.insert((thread.clone(), to_slot.clone()));
        self.forget_left_slot(thread, &to_slot);
        if self.handoff_retried.get(thread).is_some_and(|retried| retried == message) {
            return false;
        }
        self.settle_handoff(thread, false);
        true
    }

    /// Whether a handoff's first turn that failed with nothing written runs
    /// once more, and why (kept out of the turn's end's frame): refused as
    /// too long by its target ([`Runner::handoff_overflowed`]), or a native
    /// resume its harness could not take ([`Runner::handoff_resume_refused`]).
    #[inline(never)]
    pub(super) fn handoff_runs_again(&mut self, thread: &ThreadId, message: &str, error: Option<&str>) -> Option<(String, &'static str)> {
        let said: String = error.unwrap_or_default().chars().take(300).collect();
        let again = if error.is_some_and(context_overflow) && self.handoff_overflowed(thread, message) {
            Some((format!("its new harness refused the conversation carried to it as too long ({said}); it runs once more, given less of it"), "requeue-handoff-overflow"))
        } else if error.is_some_and(resume_failure) && self.handoff_resume_refused(thread, message) {
            Some((format!("its harness could not go on from the session it left ({said}); it runs once more, given the whole conversation"), "requeue-handoff-resume"))
        } else {
            None
        };
        if let Some((_, key)) = &again {
            eprintln!("pill-hub: thread {thread}'s handoff runs once more ({key})");
        }
        again
    }

    /// The thread's draining slots a node says it still has (NH-3, Review 1
    /// P2-5a): each one's draining lease is put back, for what is left of its
    /// time, its lapse scheduled. Only the node or link that holds the
    /// thread is heard.
    #[inline(never)]
    pub(super) fn on_draining_slots(&mut self, node: &NodeId, said: wire::DrainingSlots) {
        for slot in said.slots {
            let holds = self.transcripts.view(&slot.thread).and_then(|view| view.runner()).as_ref() == Some(node);
            if !holds {
                continue;
            }
            let left = Duration::from_millis(slot.left_ms).min(crate::tokens::DRAIN_LEASE_TTL);
            if self.tokens.restore_draining_lease(&slot.thread, &slot.slot_id, &slot.harness, slot.generation, left) {
                self.later(left + Duration::from_secs(1), Msg::LeasesLapse { thread: slot.thread.clone() });
                self.ask_again(&slot.thread);
                // Not lost after all: its node still drains it (Review 2
                // P2-8b).
                if let Some(gone) = self.pending_lost_drains.get_mut(&slot.thread) {
                    gone.retain(|lost| lost.slot != slot.slot_id);
                    if gone.is_empty() {
                        self.pending_lost_drains.remove(&slot.thread);
                    }
                }
            }
        }
    }

    /// A draining lease of `thread` may have lapsed (Review 1 P2-4): what is
    /// lapsed is let go, and the gateway, which holds what it was told,
    /// asks again.
    pub(super) fn on_leases_lapse(&mut self, thread: &ThreadId) {
        if self.tokens.prune_lapsed(thread) {
            self.ask_again(thread);
        }
    }

    /// A node that takes the hub's handoffs came back saying whether it keeps
    /// slots draining (NH-3). The hub put every thread's foreground lease
    /// back as it started (`Hub::start`), before the gateway could ask; one
    /// of this node's threads missing its lease since (unarchived, say) has
    /// it put back here as the token its process holds, and the gateway,
    /// which may have been told it was no thread's, asks again.
    #[inline(never)]
    pub(super) fn draining_node_up(&mut self, node: &NodeId, draining: bool) {
        if !draining {
            self.draining_nodes.remove(node);
            return;
        }
        self.draining_nodes.insert(node.clone());
        for (thread, _) in self.transcripts.threads_on(node) {
            if let Some(harness) = self.transcripts.runs_on_harness(&thread) {
                // Put back only now: a gateway that was told the token was
                // no thread's asks again. Put back as the hub started:
                // nothing to tell.
                if self.tokens.restore_foreground_lease(&thread, &harness) {
                    self.ask_again(&thread);
                }
            }
        }
    }

    /// A thread's draining slot is done on `node` (NH-3,
    /// [`wire::NodeFrame::SlotDrained`]): its draining lease, as the handoff
    /// of the frame's generation left it, is revoked at once, never a lease
    /// of it taken up again since (Review 1 P2-2). A slot kept as the
    /// foreground (its node refused the handoff that was to leave it) is
    /// taken back in place, only while the fence is still that handoff's.
    /// A slot done one way or another is resumed no more (its session moved
    /// on, Review 1 M8), and a turn refused while it drained (past
    /// [`pill_proto::wire::MAX_DRAINING_SLOTS`]) is tried again now (P2-9).
    /// Only the node or link that holds the thread is heard.
    pub(super) async fn on_slot_drained(&mut self, node: &NodeId, frame: wire::SlotDrained) {
        let holds = self.transcripts.view(&frame.thread).and_then(|view| view.runner()).as_ref() == Some(node);
        if !holds {
            return;
        }
        if frame.kept {
            if self.tokens.keep_slot_foreground(&frame.thread, &frame.slot_id, frame.generation).is_some() {
                self.ask_again(&frame.thread);
            }
            self.forget_left_slot(&frame.thread, &frame.slot_id);
            return;
        }
        let revoked = self.tokens.revoke_draining_slot(&frame.thread, &frame.slot_id, frame.generation);
        if revoked > 0 {
            self.ask_again(&frame.thread);
        }
        // Whatever it drained, its session moved on: no resume of it.
        if !frame.tasks.is_empty() || frame.lost {
            self.forget_left_slot(&frame.thread, &frame.slot_id);
        }
        eprintln!(
            "pill-hub: slot drained thread={} slot={} harness={} generation={} tasks={} lost={} revoked={revoked}",
            frame.thread,
            frame.slot_id,
            frame.harness,
            frame.generation,
            frame.tasks.len(),
            frame.lost
        );
        // A slot freed: a message refused for want of one goes again; only
        // one refused for the drain cap (Review 2 P2-9), never one its
        // harness's watch waits out, nor after the member's Stop (which
        // forgot the refusal).
        if self.drain_cap_refused.remove(&frame.thread) && drain_cap_retry(&self.limit_watch, &frame.thread) && self.unrefuse(&frame.thread).is_some() {
            Box::pin(self.want(&frame.thread)).await;
        }
    }

    /// The handoff entries an earlier run of the hub left running for the
    /// idle threads `node` holds, closed soon after it is back on `conn`
    /// (NH-2 R1 minor #13), each thread once per run of the hub: never one
    /// with a handoff of this run pending, or a turn running.
    ///
    /// Only which threads is worked out here. They are read off the loop, a
    /// slice at a time and one slice at once whichever nodes are back (a
    /// node may hold thousands, each read a wait on the disk), and what is
    /// found is taken a slice at a time too
    /// ([`Runner::on_orphan_handoffs_swept`]). One sweep a node: this one
    /// takes over from any still under way, which stops.
    pub(super) fn sweep_idle_orphan_handoffs(&mut self, node: &NodeId, conn: u64) {
        self.chunked.orphan_sweeps.remove(node);
        if self.outbox.connection(node) != Some(conn) {
            return;
        }
        let held = self.transcripts.threads_on(node);
        self.read_for_orphan_handoffs(node, conn, held, 0, false);
    }

    /// Whether `node` said on `conn` how far it wrote `thread`, at rest
    /// ([`Runner::spoken_on`]). Until it has, what the hub knows of that is
    /// from an earlier connection, or nothing at all.
    fn spoke_on(&self, node: &NodeId, conn: u64, thread: &ThreadId) -> bool {
        self.spoken_on.get(node).is_some_and(|(on, threads)| *on == conn && threads.contains(thread))
    }

    /// `node` said on `conn` how far it wrote `thread`, at rest: whether for
    /// the first time on that connection. Never on one it has no more, whose
    /// word may be older than what was written since.
    pub(super) fn note_spoken(&mut self, node: &NodeId, conn: u64, thread: &ThreadId) -> bool {
        if self.outbox.connection(node) != Some(conn) {
            return false;
        }
        let spoken = self.spoken_on.entry(node.clone()).or_default();
        if spoken.0 != conn {
            *spoken = (conn, std::collections::HashSet::new());
        }
        spoken.1.insert(thread.clone())
    }

    /// `node` said for the first time on its connection `conn` how far it
    /// wrote `thread`, at rest ([`Runner::note_spoken`]): what it says of one
    /// it runs is not that yet, and leaves the first to come. It comes after the
    /// `NodeUp` its threads are swept from, and until then the hub takes each
    /// as whole ([`Runner::holds_all`]) by what it said before the connection
    /// was lost, or, just started, by nothing: one passed over (as running
    /// still, say), or found with none open, may have a handoff's entry on
    /// its way, or come since. Where it wrote past what was swept, the thread
    /// is looked at again, by the sweep under way (as often as if that began
    /// now) or one of its own.
    pub(super) fn first_word_of(&mut self, node: &NodeId, conn: u64, thread: &ThreadId) {
        let Some(view) = self.transcripts.view(thread).filter(|view| view.held_by(node)) else { return };
        // Swept through all of it: nothing to look for, now or on its way.
        if HandoffLook::of(thread, &view).is_none() && self.holds_all(thread, &view) {
            return;
        }
        // One not idle is its turn's end to sweep.
        if !sweeps_as_idle(&view, self.handoffs.contains_key(thread), self.handoffs_swept.contains(thread), self.busy.contains_key(thread)) {
            return;
        }
        // Nor one what is found of could not be said of: it has none under
        // way go on for longer.
        if self.orphans_said_on(&view).is_none() {
            return;
        }
        match self.chunked.orphan_sweeps.get_mut(node).filter(|sweep| sweep.conn == conn) {
            Some(sweep) => {
                // One being read is judged by this word as its read is taken,
                // and is looked at again after if there is more to come.
                if !sweep.reading.contains(thread) {
                    sweep.moved.insert(thread.clone());
                }
                sweep.late = true;
            }
            None => self.read_for_orphan_handoffs(node, conn, vec![(thread.clone(), view)], 0, false),
        }
    }

    /// Reads those of `held` that are idle and written to since they were
    /// last swept, off the loop, for a sweep of `node` on `conn`: its first
    /// look (`again` 0), or its `again`th more at those that moved while they
    /// were read ([`Runner::look_again_for_orphans`]). One with nothing
    /// written since it was swept, whose node said it wrote more than has
    /// come ([`Runner::holds_all`]), has nothing to read yet: it is looked at
    /// again after, as those that moved are, since what is on its way may be
    /// a handoff's entry. `late`: as [`OrphanSweep::late`], so far.
    fn read_for_orphan_handoffs(&mut self, node: &NodeId, conn: u64, held: Vec<(ThreadId, ThreadView)>, again: u32, late: bool) {
        let (mut idle, mut behind) = (Vec::new(), std::collections::HashSet::new());
        for (thread, view) in held {
            // Idle as the node and the transcript say too (Review 1 P2-10):
            // after a restart of the hub nothing is busy here yet, and a
            // handoff's turn still running there is never settled failed.
            if !sweeps_as_idle(&view, self.handoffs.contains_key(&thread), self.handoffs_swept.contains(&thread), self.busy.contains_key(&thread)) {
                continue;
            }
            // Read only where what is found could be said now.
            if self.orphans_said_on(&view).is_none() {
                continue;
            }
            match HandoffLook::of(&thread, &view) {
                Some(look) => idle.push((view.last_at, look)),
                // Nothing written since a sweep found none open: never read.
                None if self.holds_all(&thread, &view) => {}
                None => {
                    behind.insert(thread);
                }
            }
        }
        // Nothing to read yet: no reader is taken for it.
        if idle.is_empty() {
            self.look_again_for_orphans(node, conn, behind, again, late);
            return;
        }
        // What was used last is what someone is likeliest to look at.
        idle.sort_by_key(|(last_at, _)| std::cmp::Reverse(*last_at));
        let looks: Vec<HandoffLook> = idle.into_iter().map(|(_, look)| look).collect();
        let reading = looks.iter().map(|look| look.thread.clone()).collect();
        let generation = self.next_generation();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (transcripts, tx, reader, stopped, on) = (self.transcripts.clone(), self.tx.clone(), self.chunked.orphan_reader.clone(), stop.clone(), node.clone());
        let task = tokio::spawn(async move {
            let slices = looks.len().div_ceil(ORPHAN_SLICE);
            for (n, slice) in looks.chunks(ORPHAN_SLICE).enumerate() {
                let turn = reader.clone().lock_owned().await;
                let slice = slice.to_vec();
                let (transcripts, stopped) = (transcripts.clone(), stopped.clone());
                #[cfg(test)]
                let gated = on.clone();
                // Its turn at reading goes with the read, not with this
                // task: a sweep stopped mid-read has the next one wait for
                // that read to end, never read beside it.
                let looked = tokio::task::spawn_blocking(move || {
                    let _turn = turn;
                    let looked = transcripts.orphan_handoffs(&slice, || stopped.load(std::sync::atomic::Ordering::Relaxed));
                    #[cfg(test)]
                    super::dispatch::prep_gate::pass_orphans(&gated);
                    looked
                })
                .await
                .unwrap_or_default();
                if tx.send(Msg::OrphanHandoffsSwept { node: on.clone(), conn, generation, looked, last: n + 1 == slices }).is_err() {
                    return;
                }
            }
        });
        self.chunked.orphan_sweeps.insert(node.clone(), OrphanSweep { generation, conn, reading, moved: behind, late, again, stop, task: task.abort_handle() });
    }

    /// The `again`th look of `node`'s sweep on `conn` is over: those that
    /// `moved`, or have more to come, are looked at once more after a wait,
    /// which gives what they write time to come and be kept. What there is
    /// of each to read is worked out only once the wait is over
    /// ([`Runner::on_orphan_sweep_due`]): what came during it is read then.
    /// At most [`ORPHAN_AGAIN_MOST`] times, counted anew where its node
    /// first spoke of one of its threads meanwhile (`late`): each is given
    /// its full time.
    fn look_again_for_orphans(&mut self, node: &NodeId, conn: u64, moved: std::collections::HashSet<ThreadId>, again: u32, late: bool) {
        let again = if late { 1 } else { again + 1 };
        if moved.is_empty() || again > ORPHAN_AGAIN_MOST {
            return;
        }
        let generation = self.next_generation();
        let (tx, on) = (self.tx.clone(), node.clone());
        let task = tokio::spawn(async move {
            tokio::time::sleep(ORPHAN_AGAIN_AFTER * again).await;
            #[cfg(test)]
            super::dispatch::prep_gate::pass_orphan_wait(&on).await;
            let _ = tx.send(Msg::OrphanSweepDue { node: on, conn, generation });
        });
        let sweep = OrphanSweep { generation, conn, reading: Default::default(), moved, late: false, again, stop: Default::default(), task: task.abort_handle() };
        self.chunked.orphan_sweeps.insert(node.clone(), sweep);
    }

    /// The wait before a sweep's next look is over
    /// ([`Runner::look_again_for_orphans`]): its threads are looked at as
    /// they are now, if it is still the node's own on its present connection.
    pub(super) fn on_orphan_sweep_due(&mut self, node: &NodeId, conn: u64, generation: u64) {
        if self.chunked.orphan_sweeps.get(node).is_none_or(|sweep| sweep.generation != generation) {
            return;
        }
        let Some(mut sweep) = self.chunked.orphan_sweeps.remove(node) else { return };
        if self.outbox.connection(node) != Some(conn) {
            return;
        }
        let held = std::mem::take(&mut sweep.moved)
            .into_iter()
            .filter_map(|thread| self.transcripts.view(&thread).filter(|view| view.held_by(node)).map(|view| (thread, view)))
            .collect();
        self.read_for_orphan_handoffs(node, conn, held, sweep.again, sweep.late);
    }

    /// Where what a sweep finds left running in a thread is said: the
    /// sandbox link it runs over now, else its node, while that is
    /// connected and takes the hub's handoffs.
    fn orphans_said_on(&self, view: &ThreadView) -> Option<(NodeId, Link)> {
        let on = view.link.clone().or_else(|| view.node.clone())?;
        let link = self.outbox.link(&on).filter(|(_, speaks)| speaks.cross_harness)?;
        Some((on, link))
    }

    /// A slice of `node`'s idle threads was read
    /// ([`Runner::sweep_idle_orphan_handoffs`]): what each left running is
    /// closed, if the sweep is still the node's own on its present
    /// connection, and the thread is still idle and as it was read. One
    /// that began a turn since is its turn's to sweep. One only written to
    /// since, or whose pieces still wait to be written where something was
    /// found, is read again after this sweep, and it alone: what was found
    /// may say failed of a handoff that has got somewhere by now. So is one
    /// whose node said it wrote more than has come ([`Runner::holds_all`]),
    /// whatever was found: the handoff itself may be still to come. At most
    /// [`ORPHAN_AGAIN_MOST`] times, so one that never stands still holds up
    /// nothing: it is left to its turn's end, or its node's next connection.
    /// Counted anew where its node first spoke of a thread meanwhile
    /// ([`Runner::first_word_of`]), which it does once of each on a
    /// connection.
    pub(super) fn on_orphan_handoffs_swept(&mut self, node: &NodeId, conn: u64, generation: u64, looked: Vec<HandoffLooked>, last: bool) {
        if self.chunked.orphan_sweeps.get(node).is_none_or(|sweep| sweep.generation != generation) {
            return;
        }
        if self.outbox.connection(node) != Some(conn) {
            self.chunked.orphan_sweeps.remove(node);
            return;
        }
        let mut moved = Vec::new();
        for HandoffLooked { thread, through, open } in looked {
            if let Some(sweep) = self.chunked.orphan_sweeps.get_mut(node) {
                sweep.reading.remove(&thread);
            }
            let Some(view) = self.transcripts.view(&thread).filter(|view| view.held_by(node)) else { continue };
            if !sweeps_as_idle(&view, self.handoffs.contains_key(&thread), self.handoffs_swept.contains(&thread), self.busy.contains_key(&thread)) {
                continue;
            }
            if view.last_seq != through || !self.holds_all(&thread, &view) || (!open.is_empty() && self.transcripts.unwritten(&thread)) {
                moved.push(thread);
                continue;
            }
            let Some((on, link)) = self.orphans_said_on(&view) else { continue };
            if open.is_empty() {
                self.transcripts.set(&thread, Meta::HandoffSwept(through));
                // Its node has yet to say on this connection how far it
                // wrote: not done with in this run before that word
                // ([`Runner::first_word_of`]).
                if !self.spoke_on(node, conn, &thread) {
                    continue;
                }
            }
            self.put_back_orphaned(&thread, &open);
            self.settle_orphan_handoffs(&thread, &on, link, false, open);
        }
        let Some(sweep) = self.chunked.orphan_sweeps.get_mut(node) else { return };
        sweep.moved.extend(moved);
        if !last {
            return;
        }
        let (moved, again, late) = (std::mem::take(&mut sweep.moved), sweep.again, sweep.late);
        self.chunked.orphan_sweeps.remove(node);
        self.look_again_for_orphans(node, conn, moved, again, late);
    }

    /// Stops each sweep for handoffs left running whose node is no longer
    /// on the connection it was asked for: a hub that drains to stop closes
    /// them all with no word of each ([`Msg::NodeDown`]).
    pub(super) fn stop_orphan_sweeps_cut_off(&mut self) {
        let outbox = &self.outbox;
        self.chunked.orphan_sweeps.retain(|node, sweep| outbox.connection(node) == Some(sweep.conn));
    }

    /// Whether handoffs left running are being looked for in the threads of
    /// a node still on the connection it was asked for: `hub.settle()`
    /// waits for it. Never for a node gone since, as each is while a hub
    /// drains to stop.
    pub(super) fn orphan_sweep_in_flight(&self) -> bool {
        self.chunked.orphan_sweeps.iter().any(|(node, sweep)| self.outbox.connection(node) == Some(sweep.conn))
    }

    /// A turn cut to run again (a refused sign-in, a passing fault) settles
    /// the handoff it carried, by what its new harness wrote after it was
    /// dispatched ([`crate::handoff::progressed`], as a turn's end settles
    /// it): done where it wrote anything of its own, failed where it wrote
    /// nothing, so the turn run again is a handoff again with its history.
    /// Never inferred from the turn's message (a carry-on run again holds
    /// none in flight).
    pub(super) async fn settle_handoff_before_cut(&mut self, thread: &ThreadId) {
        let Some(after) = self.handoffs.get(thread).map(|pending| pending.dispatched_seq) else { return };
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        let progressed = tokio::task::spawn_blocking(move || transcripts.read(&id, after, 2_000, false).map(|pieces| crate::handoff::progressed(&pieces)).unwrap_or(false)).await.unwrap_or(false);
        self.settle_handoff(thread, progressed);
    }

    /// Keeps why a turn its node began woke with the usage of its requests
    /// ([`crate::usage::Requests::note_wake`]), off the loop: by its turn
    /// id where the record has made it one, else by when it began.
    pub(super) fn note_node_begun_wake(&self, thread: &ThreadId, turn: Option<String>, started_at: Millis, cause: crate::usage::ingest::WakeCause) {
        let Some(gateway) = &self.gateway else { return };
        let (feed, of) = (gateway.feed().clone(), thread.clone());
        tokio::task::spawn_blocking(move || {
            if let Err(err) = feed.requests().note_wake(&of, turn.as_deref(), started_at, cause) {
                eprintln!("pill-hub: why thread {of}'s own turn woke could not be kept with its usage: {err}");
            }
        });
    }

    /// The message a turn that just ended (at `seq`) was handed from its
    /// queue, when the turn failed before its harness wrote anything of its
    /// own and the message is in no queue now: to be put back rather than
    /// lost. A turn that completed, was stopped or cut, or wrote anything
    /// has had its message: it is forgotten. One a stop was asked for is
    /// left stopped. A turn whose only words were the provider error it
    /// failed on (`error`), streamed as its reply, wrote nothing
    /// ([`turn_has_harness_output`]).
    ///
    /// A cut turn's message is never put back either: the cut's carry-on
    /// ([`Runner::cut`]) takes the turn up again, and its harness session
    /// is never handed the same prompt twice. Cut before its harness wrote
    /// anything, though, what its turn was handed (its project pulse or
    /// delta, its stale-work advisories) is taken back, as for a hub
    /// carry-on cut so, so that carry-on is told it again
    /// ([`Runner::in_flight_unwritten_cut`], HM-15b R2).
    ///
    /// It says whether the transcript shows the message already
    /// ([`QueuedMessage::in_transcript`]): this turn wrote it there, or one
    /// before it did and this one ran it without showing it again. What is
    /// kept in flight says so too, for a turn held to run again with it.
    ///
    /// A message let go here is let go on disk too
    /// ([`Runner::let_go_unread`]): its turn may run on (held, told to carry
    /// on), and an end of that run is never taken for one that left it unread.
    pub(super) async fn unanswered(&mut self, thread: &ThreadId, seq: u64, outcome: TurnOutcome, how: Option<wire::TurnEnd>, error: Option<&str>) -> Option<QueuedMessage> {
        if how == Some(wire::TurnEnd::Cut) {
            self.in_flight_unwritten_cut(thread, seq, error).await;
            return None;
        }
        if outcome != TurnOutcome::Failed || how == Some(wire::TurnEnd::Stopped) {
            self.let_go_unread(thread);
            return None;
        }
        let flight = self.in_flight.get(thread)?.clone();
        let Some(row) = self.thread(thread).await else {
            self.in_flight.remove(thread);
            return None;
        };
        let other_turn = flight.turn.is_some() && flight.turn != row.turn;
        let stop_asked = stop_asked_for(self.stop_asked.get(thread), row.turn.as_ref());
        // A carry-on with someone's words in it, its node's answer to it not
        // read yet: still the thread's run again, which the next one takes in.
        let still_held = self.again.get(thread).is_some_and(|again| again.id == flight.message.id);
        if other_turn || stop_asked || still_held || row.queued.iter().any(|queued| queued.id == flight.message.id) {
            self.let_go_unread(thread);
            return None;
        }
        let started = self.transcripts.view(thread).map(|view| view.started_seq).unwrap_or(0);
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        let error = error.map(str::to_owned);
        let mut message = flight.message;
        let (since, asked, prompts) = (flight.since_seq, message.clone(), self.carry_ons());
        let (wrote, shown) = tokio::task::spawn_blocking(move || {
            let wrote = turn_has_harness_output(&transcripts, &id, started, seq, error.as_deref());
            (wrote, asked.in_transcript || (!wrote && message_shown(&transcripts, &id, since, seq, &asked, &prompts)))
        })
        .await
        .unwrap_or((true, false));
        if wrote {
            self.let_go_unread(thread);
            return None;
        }
        message.in_transcript = shown;
        if let Some(flight) = self.in_flight.get_mut(thread) {
            flight.message.in_transcript = shown;
        }
        Some(message)
    }

    /// Notes on `message`, about to be put back with no turn's end of its
    /// own read ([`Runner::unanswered`]), whether the transcript shows it
    /// already: written since `since` ([`InFlight::since_seq`]), or known to
    /// be before. One the hub or its sandbox failed before its node had it
    /// was never written, and is shown by the turn that takes it.
    pub(super) async fn note_shown(&self, thread: &ThreadId, since: u64, message: &mut QueuedMessage) {
        if message.in_transcript {
            return;
        }
        let (transcripts, id, asked, prompts) = (self.transcripts.clone(), thread.clone(), message.clone(), self.carry_ons());
        message.in_transcript = tokio::task::spawn_blocking(move || message_shown(&transcripts, &id, since, u64::MAX, &asked, &prompts)).await.unwrap_or(false);
    }

    /// The message a turn cut under it at `seq` was handed from its queue
    /// (a member's, a peer's, a held message's run again) is let go, as
    /// any cut turn's is ([`Runner::unanswered`]); where its harness wrote
    /// nothing of its own first, what its turn was handed (its project
    /// pulse or delta, its stale-work advisories) is taken back under the
    /// message's id ([`Runner::unsee_project_pulse`]), so the cut's
    /// carry-on is told it again, as a hub carry-on cut so is
    /// ([`Runner::carry_on_unwritten`], HM-15b R2). Never for a message of
    /// another turn, one a stop was asked for, or one back in its queue.
    /// From a cut's end told here ([`Runner::on_mark`]) or read first by a
    /// reconcile ([`Runner::settle_untold_end`]).
    pub(super) async fn in_flight_unwritten_cut(&mut self, thread: &ThreadId, seq: u64, error: Option<&str>) {
        let flight = self.in_flight.remove(thread);
        self.let_go_unread(thread);
        let Some(flight) = flight else { return };
        let Some(row) = self.thread(thread).await else { return };
        let other_turn = flight.turn.is_some() && flight.turn != row.turn;
        let stop_asked = stop_asked_for(self.stop_asked.get(thread), row.turn.as_ref());
        if other_turn || stop_asked || row.queued.iter().any(|queued| queued.id == flight.message.id) {
            return;
        }
        let started = self.transcripts.view(thread).map_or(0, |view| view.started_seq);
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.map(str::to_owned));
        let wrote = tokio::task::spawn_blocking(move || turn_has_harness_output(&transcripts, &id, started, seq, error.as_deref())).await.unwrap_or(true);
        if !wrote {
            self.unsee_project_pulse(thread, &flight.message.id);
        }
    }

    /// A turn's node took it: the project pulse or delta its message was
    /// handed is noted ([`note_project_pulse`]), and what was noted before
    /// is kept with the message's id, for [`Runner::unsee_project_pulse`].
    ///
    /// A held turn's run again (an `AGAIN` id) is kept under the message
    /// it runs again with, as a hold, [`Runner::keep_unanswered_as`] and
    /// [`Runner::cut_requeued`] name it, so each of them takes it back.
    pub(super) fn project_pulse_taken(&mut self, thread: &ThreadId, message: &str) {
        if let Some(note) = self.project_pulses_pending.remove(message) {
            let before = note_project_pulse(&mut self.project_pulse_sent, thread, note);
            let held = self.in_flight.get(thread).filter(|flight| flight.held && message.starts_with(AGAIN));
            let key = held.map_or_else(|| message.to_owned(), |flight| flight.message.id.clone());
            self.project_pulse_before.insert(thread.clone(), (key, before));
        }
    }

    /// A message put back unanswered (its harness wrote nothing): what was
    /// noted as handed with its turn is taken back, so the turn that takes
    /// it again is told it again. Only when its turn was the last one noted.
    pub(super) fn unsee_project_pulse(&mut self, thread: &ThreadId, message: &str) {
        // The stale-work advisory its turn was handed waits for the next
        // one again (HM-9b).
        self.stale_work.restore_advisory(thread, message);
        let Some((noted_for, before)) = self.project_pulse_before.remove(thread) else { return };
        if noted_for != message {
            self.project_pulse_before.insert(thread.clone(), (noted_for, before));
            return;
        }
        match before {
            Some(before) => self.project_pulse_sent.insert(thread.clone(), before),
            None => self.project_pulse_sent.remove(thread),
        };
    }

    /// A message whose turn failed for good before the harness could answer
    /// it: put back at the head of its queue under a `failed-` id that
    /// nothing joins, and refused until something changes (a new message,
    /// an account signed in, the routing, a node), so it never runs round in
    /// a loop; put back once at most (`requeues`), then let go with a
    /// notice so the messages behind it run. `key` names this failure.
    ///
    /// `watched`: its turn failed on a limit or a provider outage its
    /// harness's watch waits out, which resumes it with this message. Such
    /// a message is kept however often a probe of the outage fails, never
    /// counted as put back nor let go: it waits, refused, for the watch.
    ///
    /// Back in its queue, or let go with its notice, nothing is kept of it
    /// on disk ([`Runner::let_go_unread`]): its turn's end, one the record
    /// could not take yet, is settled again without it, never putting back a
    /// second copy or running it again beside the one that waits. Only where
    /// the record did not take it back is it kept, for that settle to try
    /// again under the same id.
    pub(super) async fn keep_unanswered_as(&mut self, thread: &ThreadId, message: &QueuedMessage, requeues: u8, key: &str, watched: bool) -> bool {
        self.unsee_project_pulse(thread, &message.id);
        if watched || requeues < MAX_FAILED_REQUEUES {
            if let Some(head) = self.requeue(thread, format!("{REQUEUE_FAILED}{thread}:{key}"), message, true, true).await {
                let counted = if watched { requeues } else { requeues + 1 };
                self.requeue_tries.insert(head.clone(), (thread.clone(), counted));
                self.refused.insert(thread.clone(), head);
                self.let_go_unread(thread);
            }
            return true;
        }
        let row = self.thread(thread).await;
        let text = format!("{}: a message failed before the harness could answer it. Send it again if you still need it.", thread_label(row.as_ref()));
        self.notice(text, format!("failed-dropped:{thread}:{key}"), Some(thread)).await;
        self.let_go_unread(thread);
        false
    }

    /// `message` back in the thread's queue as it came: its line, its
    /// sender there, its id there, its tags and its files
    /// (`hub.steer_folded`). `front`: ahead of everything that waits,
    /// joined only onto the head when that is its sender's; `failed`: under
    /// a `failed-` id nothing joins. The id it waits under now.
    pub(super) async fn requeue(&mut self, thread: &ThreadId, id: String, message: &QueuedMessage, front: bool, failed: bool) -> Option<String> {
        // Tests only: while the file the variable names is there, the record
        // takes no message put back, as one that cannot would not. Release
        // builds have none of it.
        #[cfg(debug_assertions)]
        if std::env::var_os("PILL_HUB_TEST_REFUSE_REQUEUE").is_some_and(|path| std::path::Path::new(&path).exists()) {
            eprintln!("pill-hub: thread {thread}'s message could not be put back in its queue: refused for a test ({id})");
            return None;
        }
        let folded = Command::HubSteerFolded(folded_back(thread, message, front, failed));
        let applied = match self.record.hub(id, folded).await {
            Ok(applied) => applied,
            Err(err) => {
                eprintln!("pill-hub: thread {thread}'s message, unanswered by a failed turn, could not be put back in its queue: {err}");
                return None;
            }
        };
        let queued = queued_as(&applied);
        // Its summary goes with it to the id it waits under now.
        if let Some(queued) = &queued {
            self.move_steered(thread, &message.id, queued);
        }
        queued
    }

    /// [`Runner::cut_as`] for a turn refused a sign-in whose harness never
    /// read its message: the message goes back at the head of the queue
    /// first, then the turn is cut, so the turn run again takes it as it
    /// came (its line, its id there, its files) rather than a carry-on.
    /// What was steered in and not taken follows it, in order.
    ///
    /// `key` names why it runs again (`requeue-signin`, `requeue-transient`),
    /// in the id the message is put back under.
    pub(super) async fn cut_requeued(&mut self, thread: &ThreadId, seq: u64, reason: String, message: &QueuedMessage, key: &str) -> bool {
        let Some(turn) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn) else {
            return false;
        };
        self.unsee_project_pulse(thread, &message.id);
        // Under a `failed-` id: nothing waiting behind it is ever joined
        // into a message that may fail again (and be let go with it).
        let Some(head) = self.requeue(thread, format!("{key}:{thread}:{turn}:{seq}"), message, true, true).await else {
            return false;
        };
        // The run once more takes it with the tries it had: bounded by
        // `signed_in_again` and its count `signin_runs` (B110), or the
        // thread's [`KeptResume`], it counts none.
        let requeues = self.in_flight.get(thread).map_or(0, |flight| flight.requeues);
        if let Some(flight) = self.in_flight.get_mut(thread) {
            flight.requeued = Some(head.clone());
        }
        self.requeue_tries.insert(head, (thread.clone(), requeues));
        self.turn_tags.remove(thread);
        self.turn_via.remove(thread);
        self.turn_default_reply.remove(thread);
        let steers = self.kept_steers(thread);
        let cut = Command::HubTurnCut(TurnCut { thread: thread.clone(), turn, reason });
        match self.record.hub(format!("turn-cut:{thread}:{seq}"), cut).await {
            Ok(_) => {
                if !steers.is_empty() {
                    self.fold(thread, steers).await;
                }
                self.cut_from.insert(thread.clone(), seq);
                self.account_ends_upto(thread, Some(seq));
                true
            }
            Err(_) => false,
        }
    }

    /// A turn run again after a passing provider fault (B69) is due to be
    /// handed to its node, bound to `epoch` (the end it was run again from,
    /// and the claims its thread held then). Due before its wait is over:
    /// looked at again when it is, never left waiting for good. A newer run
    /// again since (from a later end) hands itself over: this one is let
    /// go, so no second wake stacks on it. A worker every claim of which
    /// settled or was taken back meanwhile, no person waiting on it, is not
    /// run again: its turn ends ([`Runner::fence_resumed`]).
    ///
    /// A wake with no epoch (a crash's backoff, a reboot's stagger of a
    /// thread with no run again waiting) is stale while a run again's epoch
    /// is kept for the thread: that one's own wake hands it.
    pub(super) async fn on_resume_due(&mut self, thread: ThreadId, epoch: Option<crate::limit_watch::ResumeEpoch>) {
        let Some(due) = self.resume_after.get(&thread).copied() else { return };
        let resumed = self.transcripts.view(&thread).and_then(|view| view.resumed).map(|kept| kept.seq);
        if !resume_wake_holds(epoch.as_ref(), self.resume_epochs.get(&thread), resumed) {
            return;
        }
        let now = tokio::time::Instant::now();
        if due > now {
            self.later(due - now, Msg::ResumeDue { thread, epoch });
            return;
        }
        // A turn its node began by itself runs, or its end is still to be
        // read: what waited is handed, if at all, once that turn is over,
        // and no fence of it ends that turn.
        if Box::pin(self.overtaken_now(&thread)).await {
            self.clear_resume_wait(&thread);
            return;
        }
        if let Some(epoch) = &epoch {
            if let Some(row) = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running || self.cut_waits(row)) {
                if self.resume_fenced(&row, &epoch.claims).await {
                    self.fence_resumed(&thread).await;
                    return;
                }
                // Its cut waits for room or a resource, its carry-on (or
                // its message put back) heading its queue: nothing to hand
                // yet. Its wait, over, and its epoch are kept together, so
                // the dispatch that comes with the room checks it against
                // them ([`Runner::dispatch`]) before anything is handed.
                if row.state != ThreadState::Running {
                    return;
                }
            }
        }
        self.clear_resume_wait(&thread);
        // Nothing handed for its turn yet (a cut's run again, or a wake
        // with nothing out on its node): with nothing to say now (the
        // message put back for it cancelled while it waited), its turn ends
        // here as empty, never holding its room until the ghost watch.
        let turn = self.thread(&thread).await.and_then(|row| row.turn);
        let sent = self.transcripts.view(&thread).map(|view| view.sent).unwrap_or_default();
        let fresh = !self.handed.contains_key(&thread) && !sent_for_turn(&sent, turn.as_ref());
        self.dispatch(&thread, None, fresh).await;
    }

    /// Whether `row`'s cut turn waits to be let in, its run again's carry-on
    /// waiting with it: for room (the record queues the thread), or for a
    /// resource (its turn ended as it was cut, the hub's carry-on, or its
    /// message put back, heading its queue until the resource is its).
    pub(super) fn cut_waits(&self, row: &Thread) -> bool {
        if row.state == ThreadState::Queued {
            return true;
        }
        if matches!(row.state, ThreadState::Running | ThreadState::Archived) {
            return false;
        }
        let prompts = self.carry_ons();
        let put_back = self.in_flight.get(&row.id).and_then(|flight| flight.requeued.as_deref());
        row.queued.first().is_some_and(|head| is_hub_carry_on(head, &prompts) || put_back == Some(head.id.as_str()))
    }

    /// `thread` waits until `due` to be handed (`resume_after`), bound to
    /// `epoch` where it is a run again after a passing fault, unbound
    /// otherwise (a crash's backoff); an epoch kept before is replaced.
    pub(super) fn set_resume_wait(&mut self, thread: &ThreadId, due: tokio::time::Instant, epoch: Option<crate::limit_watch::ResumeEpoch>) {
        self.resume_after.insert(thread.clone(), due);
        match epoch {
            Some(epoch) => self.resume_epochs.insert(thread.clone(), epoch),
            None => self.resume_epochs.remove(thread),
        };
    }

    /// `thread` waits to be handed no longer: its wait and the epoch it was
    /// bound to go together.
    pub(super) fn clear_resume_wait(&mut self, thread: &ThreadId) {
        self.resume_after.remove(thread);
        self.resume_epochs.remove(thread);
    }

    /// A turn run again after a passing fault, still waiting to be
    /// handed to its node, whose worker's claims all settled or were taken
    /// back meanwhile: nothing runs on its node, so its turn ends here, and
    /// what it would have been run again with goes too. The message its
    /// harness never read leaves for good only where it is a pure run-again
    /// prompt of the hub's; any other (someone's words, or the hub's prompt
    /// with a steer folded in and carried onto it,
    /// [`unread_with_run_again`]) stays, refused, never deleted
    /// ([`Runner::fence_pickup`]).
    pub(super) async fn fence_resumed(&mut self, thread: &ThreadId) {
        self.fence_pickup(thread, RESUME_FENCED).await;
    }

    /// A pickup of `thread` not handed yet (a run again after a passing
    /// fault, a carry-on held or parked in its queue for its node, one
    /// folded into its queue while its cut waits for room), whose worker's
    /// claims all settled or were taken back meanwhile, no person's words
    /// waiting on it: let go for good, saying `why`.
    ///
    /// Its wait and epoch go. The hub's carry-ons go as on a stop
    /// ([`Runner::forget_pickup`], [`Forget::Fence`]), in memory, kept on
    /// disk or in its queue: pure, they leave for good (and so does what is
    /// kept of them on disk, so nothing takes them up on a restart); with
    /// someone's words folded in (a peer's steer, say), the hub's prompt
    /// goes and only those words stay, queued again as their sender's and
    /// held on disk ([`Runner::kept_hold`]) until someone acts, never told
    /// to carry on nor run by themselves by a node coming back, a restart
    /// or the room coming. Its message put back at the head when its
    /// harness never read it goes where it is a pure run-again prompt of
    /// the hub's, and stays refused otherwise: what it says is never
    /// deleted. A running turn then ends, interrupted, saying why; a thread
    /// with none running gives up its place ([`Runner::fence_waiting_end`]).
    ///
    /// What any of those was told durably of claims taken, its ask, its job
    /// or a message behind it still to come back to, is no part of the pickup
    /// let go: queued as the hub's own line ([`Runner::queue_claims_told`]),
    /// its next turn reads it.
    pub(super) async fn fence_pickup(&mut self, thread: &ThreadId, why: &str) {
        self.clear_resume_wait(thread);
        // What was steered in meanwhile and kept goes into its carry-on
        // first, so it is held with the rest of what was folded in; what
        // does not fold into one (none held in memory: a pickup parked in
        // its queue) is queued as the hub puts a message back, so its being
        // queued asks for no turn (R2-P2-1 b).
        self.drain_kept_held(thread).await;
        // What its message put back is, read before what is noted of it goes
        // with the carry-ons in its queue.
        let put_back = self.in_flight.get(thread).and_then(|flight| Some(QueuedMessage { id: flight.requeued.clone()?, ..flight.message.clone() }));
        let (pure, told) = put_back.map_or((false, None), |head| (self.is_pure_run_again(thread, &head), self.claims_told(thread, &head)));
        // Before what is kept on disk is let go: it says whose words were
        // folded in, and which carry-on is the hub's.
        let mut told_any = Box::pin(self.forget_pickup(thread, Forget::Fence)).await;
        // Someone else's words queued on their own while it waited (a
        // peer's steer kept, or folded into its queue as its turn could not
        // take it), and no hold written for them (the hub's carry-on was
        // pure, and left): held all the same, on disk, refused, never
        // deleted, so neither a node's welcome, a restart nor the record
        // runs them by itself beside the item placed again.
        Box::pin(self.hold_queued_steers(thread)).await;
        // Its message, put back at the head when its harness never read it
        // (no person's words in it, [`Runner::person_waits`]): a pure
        // run-again prompt of the hub's leaves the queue for good, as a
        // stop meanwhile takes it (a refusal held in memory alone would let
        // it run again by itself: a node welcomed, routing changed, a
        // restart). Any other (a peer's, a routine's, a handoff) stays,
        // refused: what it says is never deleted; so does the hub's prompt
        // with someone else's steer folded into its run again, the steer
        // and whose it was carried onto it as its node took that run again
        // ([`unread_with_run_again`]), and noted under its head since.
        self.forget_in_flight(thread);
        if let Some(flight) = self.in_flight.remove(thread) {
            if let Some(head) = flight.requeued {
                // Queued already where it was one of those carry-ons.
                let told = match told {
                    Some(told) => self.queue_claims_told(thread, &head, told).await,
                    None => false,
                };
                told_any |= told;
                if pure || told {
                    self.dequeue_pure_head(thread, head).await;
                } else {
                    self.refused.insert(thread.clone(), head);
                }
            }
        }
        // Its place in line for a resource goes before its turn ends (so
        // the record starts nothing as it lets it in), and what it holds is
        // given back: a fenced worker never keeps another waiting.
        Box::pin(self.let_go_of_resources(thread, true)).await;
        match self.thread(thread).await {
            Some(row) if row.state == ThreadState::Running => self.fence_resumed_end(thread, &row, why).await,
            Some(row) if row.state != ThreadState::Archived => {
                self.fence_waiting_end(thread, &row, why).await;
                // No turn ends here to ask for the next.
                if told_any {
                    Box::pin(self.want(thread)).await;
                }
            }
            _ => eprintln!("pill-hub: thread {thread}'s pickup is let go: {why}"),
        }
    }

    /// What heads `thread`'s queue after its pickup was fenced (someone
    /// else's words that waited with it, [`Runner::fence_pickup`]), held
    /// until someone acts ([`Runner::kept_hold`]) where no hold is kept
    /// already: only words the hub folded into its queue or put back
    /// (`folded-`, `failed-`), never a message sent it as any is, never a
    /// person's (whose words bypass the fence), never the hub's own.
    async fn hold_queued_steers(&mut self, thread: &ThreadId) {
        if self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept) {
            return;
        }
        let Some(row) = self.thread(thread).await else { return };
        // Only what the hub folded into its queue or put back (a steer
        // that missed its turn, a message its harness never read): an
        // ordinary message sent it since runs as any would.
        let ours = |id: &str| id.starts_with(pill_record::FOLDED) || id.starts_with(pill_record::FAILED);
        let Some(head) = row.queued.first().filter(|head| ours(&head.id) && !matches!(head.by, Actor::Hub) && !is_person(&head.by)) else { return };
        let hold = PendingRecovery {
            turn: row.turn.as_ref().or(row.last_turn.as_ref().map(|last| &last.turn)).map(|turn| turn.to_string()).unwrap_or_default(),
            at: self.clock.now(),
            why: "its item's claim settled while its pickup waited".into(),
            kept: true,
            queued: Some(head.id.clone()),
            by: Some(head.by.clone()),
            ..Default::default()
        };
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(Box::new(hold)))).await;
        self.refused.insert(thread.clone(), head.id.clone());
    }

    /// `thread` waits for and keeps no resource (R2b-2): its place in line
    /// for one is cancelled (`line`), and each it holds is given back, so
    /// those waiting behind it are let in. A fenced worker's, or one whose
    /// turn the record started on words held until someone acts.
    pub(super) async fn let_go_of_resources(&mut self, thread: &ThreadId, line: bool) {
        let who = pill_proto::Runner::Thread { thread: thread.clone() };
        let (key, of) = (who.key(), who.clone());
        let read = self.record.read(move |store| {
            let waits = store.find::<pill_proto::QueueEntry>(&key)?.is_some_and(|entry| matches!(entry.waits_for, pill_proto::Capacity::Resource { .. }));
            let held: Vec<pill_proto::ResourceId> = store.all::<pill_proto::Resource>()?.into_iter().filter(|resource| resource.holders.iter().any(|holder| holder.by == of)).map(|resource| resource.id).collect();
            Ok::<_, StoreError>((waits, held))
        });
        let Ok((waits, held)) = read.await else { return };
        let rev = self.record.revision();
        if line && waits {
            let cancel = Command::QueueCancel(OnQueued { who: who.clone() });
            let _ = self.record.hub(format!("queue-cancel:{thread}:fenced-line:{rev}"), cancel).await;
        }
        for resource in held {
            eprintln!("pill-hub: thread {thread} gives back {resource}: it runs no turn to use it");
            let back = Command::ResourceGiveBack(pill_proto::command::ResourceGiveBack { resource: resource.clone(), by: Some(who.clone()) });
            let _ = self.record.hub(format!("give-back:{thread}:{resource}:{rev}"), back).await;
        }
    }

    /// A fenced run again's put-back head, shown to be a pure run-again
    /// prompt of the hub's, leaves its queue for good.
    async fn dequeue_pure_head(&mut self, thread: &ThreadId, head: String) {
        let turn = self.thread(thread).await.and_then(|row| row.turn).map(|turn| turn.to_string());
        self.dequeue_put_back(thread, head, turn).await;
    }

    /// The message put back at the head of `thread`'s queue for a run again
    /// (`head`) leaves the queue for good, under `turn` (the turn it was
    /// put back for, or the one a stop ended), with what was noted for it.
    pub(super) async fn dequeue_put_back(&mut self, thread: &ThreadId, head: String, turn: Option<String>) {
        self.requeue_tries.remove(&head);
        self.clear_steered(thread, &head);
        if self.refused.get(thread) == Some(&head) {
            self.unrefuse(thread);
        }
        let sent = Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head.clone() });
        let _ = self.record.hub(queued_sent_id(thread, turn.as_deref(), &head), sent).await;
    }

    /// [`Runner::fence_pickup`]'s end: the running turn of `row` ends,
    /// interrupted, saying why.
    async fn fence_resumed_end(&mut self, thread: &ThreadId, row: &Thread, why: &str) {
        eprintln!("pill-hub: thread {thread}'s pickup is let go: {why}");
        // Always under the record's own turn: one fenced end per turn,
        // never shared with another's (as a held end's `:held` and a
        // stop's `:stopped`). An end its node wrote earlier names a turn
        // that already ended (one that completed, say): its id is taken,
        // so ending this one under it would be refused as reused and leave
        // this turn running, holding back whatever waits behind it
        // (Review 1 P1). Once ended, every end its node shows is accounted
        // for ([`Runner::account_ends_upto`]): no reconcile tells one again.
        let turn = row.turn.as_ref().map(ToString::to_string).unwrap_or_default();
        let id = format!("turn-ended:{thread}:{turn}:fenced");
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        self.end_turn(thread, id, HowEnded::Interrupted, Some(why.into())).await;
    }

    /// [`Runner::fence_pickup`]'s end for a thread with no turn running
    /// (`row`): its cut waiting for room or a resource, or its pickup parked
    /// for its node. No turn runs to end (its last one ended as it was cut
    /// or as its node went, saying so), so none is ended, and no outcome is
    /// noted for a turn that never began. Its run of runs again is over. Nothing left in its queue to
    /// run by itself (empty, or what heads it held until someone acts or
    /// refused), it gives up its place, in the queue for room or in line
    /// for a resource: the record lets in a turn there with no word of the
    /// hub's, so neither the room nor the resource ever starts one with
    /// words that wait to be acted on.
    async fn fence_waiting_end(&mut self, thread: &ThreadId, row: &Thread, why: &str) {
        self.clear_resumed(thread);
        eprintln!("pill-hub: thread {thread}'s pickup waiting to be let in is let go: {why}");
        let row = self.thread(thread).await.unwrap_or_else(|| row.clone());
        let held = self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        let refused_head = row.queued.first().is_some_and(|head| self.refused.get(thread) == Some(&head.id));
        if self.again.contains_key(thread) || self.held.contains_key(thread) || !(row.queued.is_empty() || held || refused_head) {
            return;
        }
        // Waiting in no line at all: the record answers that it has no such
        // place, and nothing changes.
        let key = format!("fenced:{}", self.record.revision());
        let cancel = Command::QueueCancel(OnQueued { who: pill_proto::Runner::Thread { thread: thread.clone() } });
        let _ = self.record.hub(format!("queue-cancel:{thread}:{key}"), cancel).await;
    }

    /// A turn that failed at `seq` on a passing fault of its provider
    /// ([`transient_resume`]) runs again on a fresh process, as a cut turn
    /// does ([`Runner::cut_as`]): told to carry on, its steers, tags and
    /// channel kept; or, when its harness never read its message
    /// (`unanswered`), with that message as it came
    /// ([`Runner::cut_requeued`]). B69.
    ///
    /// At most [`MAX_TRANSIENT_RESUMES`] times in a row for the thread (once
    /// for a blocked reply, [`ResumeKind::most`]):
    /// past them it is not run again, and fails with why. The count is
    /// written to disk before the turn is cut ([`KeptResume`]), so a hub
    /// restarted at any point neither loses it nor runs the same end
    /// again. False when it does not run again.
    ///
    /// A lease rotated out under it ([`ResumeKind::LeaseRotated`]) has a
    /// count of its own there ([`super::retry::rotated_step`]).
    ///
    /// A sign-in refused through Pill's gateway while it was away
    /// ([`ResumeKind::GatewayAuth`]) shares the same count, and is said as
    /// that: the gateway is asked again about the thread's token, and even
    /// the first run again waits a moment ([`resume_wait_of`]), so
    /// its runs span the gateway's coming back rather than spend themselves
    /// at once.
    pub(super) async fn resume_transient(&mut self, thread: &ThreadId, seq: u64, error: &str, unanswered: Option<&QueuedMessage>, kind: ResumeKind) -> bool {
        let kept = self.transcripts.view(thread).and_then(|view| view.resumed);
        // Run again from this very end already: what it was run again as
        // goes on, never cut a second time.
        if kept.is_some_and(|kept| kept.seq == seq) {
            return true;
        }
        // Not on the silence of a steer the node's engine sends again.
        if kind == ResumeKind::Silence && unanswered.is_none() && !Box::pin(self.silence_is_the_hubs(thread, seq, error)).await {
            eprintln!("pill-hub: thread {thread} went silent after it had begun or been steered; it is not run again");
            return false;
        }
        let most_runs = kind.most();
        // A rotated-out lease is counted apart ([`super::retry::rotated_step`]).
        let (count, next) = if kind == ResumeKind::LeaseRotated {
            let wrote = self.ended_run_wrote_read(thread, seq, error).await;
            (kept.map_or(0, |kept| kept.total_rotations), super::retry::rotated_step(kept, seq, wrote))
        } else {
            let count = kept.map_or(0, |kept| kept.count);
            (count, (count < most_runs).then(|| transient_resume_kept(kept, count + 1, seq, kind)))
        };
        let said: String = error.chars().take(300).collect();
        // Its agent's process died on its node: no fault of the provider's.
        let lost_process = super::retry::session_lost_in_process(error);
        // Pill's own relay to the hub's gateway away for a moment (a hub
        // disconnect or restart) is said as that, never blamed on the
        // provider; so are a sign-in through the gateway refused meanwhile,
        // a lease its node lost and an MCP server that failed to start.
        let fault = match kind {
            ResumeKind::GatewayRelay => "a local gateway relay fault",
            ResumeKind::GatewayAuth => "a sign-in through Pill's gateway refused while it was away",
            ResumeKind::PoisonedHistory => "its session's history refused by the provider",
            ResumeKind::FileDecode => "a file or image its model's provider could not decode",
            ResumeKind::ContentBlocked => "a reply its model's content safety filters blocked",
            ResumeKind::LeaseRotated => "its node's Antigravity lease moved to another account",
            ResumeKind::LeaseExpired => "its node's Antigravity lease lapsing before renewal",
            ResumeKind::McpInit => "an MCP server failing to start",
            ResumeKind::Silence => "its harness never answering",
            ResumeKind::Provider if lost_process => "its agent's own process lost on its machine",
            ResumeKind::Provider => "a passing provider error",
        };
        let Some(next) = next else {
            let runs = if kind == ResumeKind::LeaseRotated { "runs again" } else { "runs again in a row" };
            eprintln!("pill-hub: thread {thread} failed on {fault} again ({said}) after {count} {runs}; it fails");
            return false;
        };
        if !self.thread(thread).await.is_some_and(|row| row.state == ThreadState::Running && row.turn.is_some()) {
            return false;
        }
        let attempt = if kind == ResumeKind::LeaseRotated { next.rotations } else { next.count };
        // The claims it holds as it faulted, read before its turn is cut:
        // what its run again is checked against when it is due
        // ([`Runner::on_resume_due`]), however soon after they settle.
        let claims = self.open_claims_of(thread).await;
        self.transcripts.set_durable(thread, Meta::Resumed(Some(next))).await;
        let reason = match kind {
            ResumeKind::GatewayRelay => format!("Pill's gateway relay was briefly unavailable ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::GatewayAuth => format!("Pill's gateway auth was briefly unavailable ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::PoisonedHistory => format!("its model's provider refused this session's history ({said}); it runs again at once on a fresh process, and a second refusal in a row starts a fresh session with the conversation so far ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::FileDecode => format!("its model's provider could not decode a file or image it opened ({said}); it runs again on a fresh session without that file ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::ContentBlocked => format!("its model's content safety filters blocked the reply ({said}); it runs again once on a fresh process"),
            ResumeKind::LeaseRotated => format!("its node's Antigravity lease moved to another account ({said}); it runs again at once on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::LeaseExpired => format!("its node's Antigravity lease lapsed before renewal ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::McpInit => format!("an MCP server failed to start ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::Silence => format!("its harness never answered ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::Provider if lost_process => format!("its agent's own process on its machine was lost ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
            ResumeKind::Provider => format!("its model's provider hit a passing error ({said}); it runs again on a fresh process ({attempt} of {MAX_TRANSIENT_RESUMES})"),
        };
        // A handoff its turn carried settles first, so the turn run again is
        // a handoff again where it never took.
        self.settle_handoff_before_cut(thread).await;
        let again = match unanswered {
            Some(message) => self.cut_requeued(thread, seq, reason, message, "requeue-transient").await,
            None => {
                // A file its provider could not decode is told as that: the
                // fresh session never saw it, and should not reopen it as
                // it is. So is a blocked reply, to be worded differently. One
                // never answered blames no provider, nor does Pill's own
                // gateway relay or its sign-in away, a lease its node was
                // moved off or that lapsed there, or an MCP server that
                // failed to start: each is told as what it was.
                let text = run_again_words(kind, &self.config).to_owned();
                self.cut_as(thread, seq, Some(reason), text).await
            }
        };
        if again {
            // The first run again goes at once: a single blip. Those after
            // it wait, longer each time and a little different from thread
            // to thread, so one provider incident does not use the whole
            // budget in seconds, nor bring every thread it hit back at the
            // same moment ([`resume_wait_of`]). The record's turn keeps the
            // thread's room meanwhile.
            if kind == ResumeKind::GatewayAuth {
                // Asked again about the thread's token when it is next used.
                self.ask_again(thread);
            }
            let wait = resume_wait_of(kind, lost_process, attempt, &self.config, thread.as_str());
            if !wait.is_zero() {
                // Bound to this end and the claims the thread holds now:
                // checked again when it is due ([`Runner::on_resume_due`]).
                let epoch = crate::limit_watch::ResumeEpoch { seq, turn: None, claims, carry_on: false };
                self.set_resume_wait(thread, tokio::time::Instant::now() + wait, Some(epoch.clone()));
                self.later(wait, Msg::ResumeDue { thread: thread.clone(), epoch: Some(epoch) });
            }
            let hit = match kind {
                ResumeKind::GatewayRelay => "hit a local gateway relay fault",
                ResumeKind::GatewayAuth => "was refused a sign-in through Pill's gateway while it was away",
                ResumeKind::PoisonedHistory => "had its session's history refused by the provider",
                ResumeKind::FileDecode => "had a file or image refused by the provider",
                ResumeKind::ContentBlocked => "had its reply blocked by the model's content safety filters",
                ResumeKind::LeaseRotated => "ran on an Antigravity lease its node was moved off",
                ResumeKind::LeaseExpired => "ran on an Antigravity lease that lapsed before renewal",
                ResumeKind::McpInit => "could not start an MCP server",
                ResumeKind::Silence => "was never answered by its harness",
                ResumeKind::Provider if lost_process => "lost its agent's own process",
                ResumeKind::Provider => "failed on a passing provider error",
            };
            let fresh = if kind == ResumeKind::FileDecode { "session" } else { "process" };
            eprintln!("pill-hub: thread {thread} {hit} ({said}); running it again on a fresh {fresh} in {}ms ({attempt} of {most_runs})", wait.as_millis());
        } else {
            // Not cut: as it was, so the end that follows clears it.
            self.transcripts.set_durable(thread, Meta::Resumed(kept)).await;
        }
        again
    }

    /// Whether a turn its harness's silence watchdog ended at `seq`
    /// ([`never_answered`]), with no message of its own to put back, is the
    /// hub's to run again: the hub handed the running turn what opened it, a
    /// message its harness wrote into its session (`prompt_persisted`, as
    /// that end says) or the hub's own carry-on ([`AGAIN`]), and nothing was
    /// done in it nor steered into it since ([`silent_untouched`]). A carry-on
    /// with someone's words in it is a message of its own to put back
    /// ([`Runner::carries_words`]), so it never comes here unread. Any other
    /// message was never read and is not in hand (it waits in its queue, say):
    /// told to carry on, the agent would never see it.
    ///
    /// The watchdog's words alone do not say so. A steer cancels the prompt
    /// in flight and starts the watchdog over, so a turn that ran tools, was
    /// steered and then went silent ends on them too; the node's engine
    /// sends that steer again as a turn of its own, and a run again of the
    /// hub's beside it would run the thread twice. Nor does
    /// `prompt_persisted`: it is said where any prompt of the turn was
    /// written, the first one included. Read from what is kept on disk
    /// alone (the pieces and the record), so it reads the same when the end
    /// is told, and at a reconcile after a restart. Not read, it is not the
    /// hub's.
    async fn silence_is_the_hubs(&self, thread: &ThreadId, seq: u64, error: &str) -> bool {
        let Some(view) = self.transcripts.view(thread) else { return false };
        let Some(turn) = self.thread(thread).await.and_then(|row| row.turn) else { return false };
        // A turn its node began on its own (a wake) was handed nothing.
        let (sent_turn, message) = sent_parts(&view.sent);
        if sent_turn != Some(turn.as_str()) {
            return false;
        }
        if !message.starts_with(AGAIN) && !self.end_said(thread, seq).await.prompt_persisted {
            return false;
        }
        let started = view.started_seq;
        if started == 0 || started > seq || seq - started > dead_turns::MOST_PIECES {
            return false;
        }
        let row = pill_proto::RowRef::new(pill_proto::RowKind::Thread, thread.as_str());
        let Ok(events) = self.record.read(move |store| store.events_of_kinds(&row, &TurnSteers::KINDS)).await else { return false };
        let steers = TurnSteers::of(&events, &turn, &self.config.nudge);
        let shown_before = view.sent_silent.as_deref() == Some(view.sent.as_str());
        let after = started.saturating_sub(OPENER_WITHIN + 1);
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.to_owned());
        tokio::task::spawn_blocking(move || transcripts.read(&id, after, (seq - after) as usize, false).is_ok_and(|pieces| silent_untouched(&pieces, started, seq, Some(&error), shown_before, &steers))).await.unwrap_or(false)
    }

    /// Watches the end, at piece `seq`, of a turn of a project's Hive or an
    /// outcome's keeper ([`dead_turns`]): one that called no tool and ended
    /// as the turns before it did adds to their run, anything else ends
    /// the run. A run long enough is told once ([`Runner::tell_dead_run`]).
    /// A turn cut under it says nothing of the thread, and one whose pieces
    /// cannot be read is left out: neither is counted, nor ends a run.
    /// Only watches: nothing here changes what follows the end.
    pub(super) async fn watch_dead_turn(&mut self, thread: &ThreadId, seq: u64, outcome: TurnOutcome, error: Option<&str>, how: Option<wire::TurnEnd>) {
        if how == Some(wire::TurnEnd::Cut) {
            return;
        }
        let id = thread.clone();
        if !self.record.read(move |store| coordinates(store, &id)).await.unwrap_or(false) {
            self.dead_turns.forget(thread);
            return;
        }
        let end = if how == Some(wire::TurnEnd::Stopped) {
            // Someone stopped it: whatever it was doing, the run is over.
            None
        } else {
            let started = self.transcripts.view(thread).map_or(0, |view| view.started_seq);
            // Its start unknown, or another turn begun already: not read.
            if started == 0 || started > seq {
                return;
            }
            if seq - started > dead_turns::MOST_PIECES {
                None
            } else {
                let (transcripts, id) = (self.transcripts.clone(), thread.clone());
                let read = tokio::task::spawn_blocking(move || transcripts.read(&id, started.saturating_sub(1), (seq - started + 1) as usize, false)).await;
                let Ok(Ok(pieces)) = read else { return };
                dead_turns::dead_end(&pieces, seq, outcome, error)
            }
        };
        let at = self.clock.now();
        if let Some(alarm) = self.dead_turns.ended(thread, seq, at, end) {
            self.tell_dead_run(thread, alarm).await;
        }
    }

    /// One notice of a coordinator's run of turns alike, kept in the record
    /// under its project for Hive and diagnostics (as
    /// [`quiet_undecided_notice`] is), keyed by the thread and the run's
    /// first end so the record posts it once per run. An operational alert
    /// (`Actor::Hub`): never listed in the member's Inbox, and after seven
    /// days it leaves what clients hold (the row stays).
    pub(super) async fn tell_dead_run(&self, thread: &ThreadId, alarm: dead_turns::Alarm) {
        let row = self.thread(thread).await;
        let text = alarm.notice(&thread_label(row.as_ref()));
        eprintln!("pill-hub: thread {thread} ended {} turns in a row alike without calling a tool ({}); posting a notice to its project", alarm.count, alarm.said);
        let key = format!("dead-coordinator:{thread}:{}", alarm.from);
        let project = row.and_then(|row| row.project);
        let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project, thread: Some(thread.clone()), supersedes: Vec::new() });
        if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
            eprintln!("pill-hub: a notice could not be posted: {err}");
        }
    }

    /// A member steered the thread: its count of runs again starts over,
    /// and the end it was last run again from is kept, so a reconcile
    /// still knows that end is not the running turn's ([`KeptResume`]).
    pub(super) fn restart_resumes(&self, thread: &ThreadId) {
        // Its crash counts too, in a row and in all (HC-R2), whatever the
        // count of passing faults.
        if let Some(kept) = self.transcripts.view(thread).and_then(|view| view.resumed).filter(|kept| kept.count > 0 || kept.crash_count > 0 || kept.total_crashes > 0 || kept.total_rotations > 0) {
            self.transcripts.set(thread, Meta::Resumed(Some(KeptResume { count: 0, crash_count: 0, total_crashes: 0, rotations: 0, total_rotations: 0, ..kept })));
        }
    }

    /// The thread's run of turns taken up again after passing provider
    /// faults is over ([`KeptResume`]).
    pub(super) fn clear_resumed(&self, thread: &ThreadId) {
        if self.transcripts.view(thread).is_some_and(|view| view.resumed.is_some()) {
            self.transcripts.set(thread, Meta::Resumed(None));
        }
    }

    /// A thread's carry-on (`again`) put at the head of its queue in the
    /// record, for a thread that takes no turn for now. Kept here when the
    /// record does not take it. The id it waits under in the queue.
    pub(super) async fn keep_carry_on(&mut self, thread: &ThreadId, seq: u64) -> Option<String> {
        self.keep_carry_on_as(thread, format!("carry-on-kept:{thread}:{seq}")).await
    }

    /// [`Runner::keep_carry_on`] under the command id `id`.
    pub(super) async fn keep_carry_on_as(&mut self, thread: &ThreadId, id: String) -> Option<String> {
        let carry = self.again.remove(thread)?;
        let folded = Command::HubSteerFolded(folded_back(thread, &carry, true, false));
        match self.record.hub(id, folded).await {
            // Its summary goes with it to the id the record queued it under.
            Ok(applied) => {
                let queued = queued_as(&applied);
                if let Some(queued) = &queued {
                    self.move_steered(thread, &carry.id, queued);
                }
                queued
            }
            Err(err) => {
                eprintln!("pill-hub: the carry-on of thread {thread}'s cut turn could not be queued, kept for its next turn: {err}");
                self.again.insert(thread.clone(), carry);
                None
            }
        }
    }

    /// A node has stayed away as long as it may: its running turns are
    /// recorded as interrupted, with that reason, so that their room is
    /// free. What the node still sends for them when it returns is kept.
    /// Whether its threads hold background work is left as it was in the
    /// record: unknown while it is away, it fails safe as held, and the
    /// states it sends again when it is back say what holds now. Their
    /// tokens, kept served while it might be back in a moment, are closed
    /// between turns from now.
    pub(super) async fn on_away(&mut self, node: NodeId, since: Millis) {
        // It came back since, even if it has gone again: that is another
        // going away, with its own time. Else settled now, and no longer
        // kept as away: a link that never comes back (a sandbox let go)
        // is never kept for good.
        if !settle_away(&mut self.away, &node, since, self.outbox.connected(&node)) {
            return;
        }
        // Gone for good: what it said its threads run or hold is let go,
        // and their tokens are closed between turns. It says so again when
        // it is back.
        let held: Vec<ThreadId> = self.transcripts.threads_on(&node).into_iter().map(|(thread, _)| thread).collect();
        for thread in self.tokens.clear_holds_work_for(&held) {
            self.ask_again(&thread);
        }
        // Nor does anything a slot of theirs drained there go on (NH-3):
        // said lost once the node is back, or wherever the thread is made
        // next (Review 2 P2-8b).
        for thread in &held {
            self.slots_moved_away(thread);
        }
        // Nor does it say any more whether a call made there between turns
        // has its answer: what such an answer took is told to the thread,
        // which may be at rest with no turn's end to give it back.
        for thread in &held {
            self.tools.ops().node_gone(thread);
        }
        // Nor is a compaction of the hub's own begun there going on: let go
        // of for every thread it was open on, idle ones too, or the thread
        // would show a turn open for good and never run another message. A
        // turn waiting behind one never ran there: not this node's to end.
        // One dispatched as this was looked at before is not either.
        let mut behind = self.away_behind.remove(&node).unwrap_or_default();
        let mut unread = None;
        for (thread, view) in self.transcripts.threads_on(&node).into_iter().filter(|(_, view)| view.turn_open) {
            match Box::pin(self.compaction_lost(&node, &thread, &view)).await {
                Ok(LostCompaction::AheadOfTurn) => {
                    behind.insert(thread);
                }
                Ok(LostCompaction::Alone | LostCompaction::Not) => {}
                Err(err) => unread = Some(err),
            }
        }
        // Only the rows acted on below are read, never every thread nor
        // every thread the node ever held: the threads running now, through
        // the index on `state`, that it runs. None are while a compaction is
        // still open there for want of its thread's row: the turn waiting
        // behind it would be ended as one that ran.
        let running = match unread {
            Some(err) => Err(err),
            None => {
                #[cfg(test)]
                self.outbox.paused("away:read").await;
                self.record.read_fast(|store| store.running_threads()).await
            }
        };
        let running = match running {
            Ok(running) => running,
            Err(err) => {
                eprintln!("pill-hub: the threads running on node {node}, away since {since}, could not be read ({err}): looked at again in {} s", WORD_SETTLE.as_secs());
                #[cfg(test)]
                self.outbox.paused("away:unread").await;
                // Their compactions are let go of already: nothing else
                // would dispatch what waited behind them.
                for thread in &behind {
                    self.dispatch(thread, None, false).await;
                }
                // Still away, from then: the rest is settled at the next look.
                if !behind.is_empty() {
                    self.away_behind.insert(node.clone(), behind);
                }
                self.away.insert(node.clone(), since);
                self.later(WORD_SETTLE, Msg::AwayCheck { node, since });
                return;
            }
        };
        let rows = running_on_node(running, |thread| self.transcripts.view(thread).and_then(|view| view.runner()).as_ref() == Some(&node));
        // Turns left be that nothing else sees through: dispatched again
        // once the rest are settled.
        let mut stranded = Vec::new();
        for row in rows.into_iter().filter(|row| row.state == ThreadState::Running) {
            let thread = row.id.clone();
            if self.transcripts.view(&thread).and_then(|view| view.runner()).as_ref() != Some(&node) {
                continue;
            }
            // It waited behind a compaction lost with the node, which held
            // its dispatch back: nothing else sees it through, so it is
            // dispatched now, to be placed, to wake its sandbox or to wait
            // for a node as any message is.
            if behind.contains(&thread) {
                stranded.push(thread);
                continue;
            }
            let view = self.transcripts.view(&thread).unwrap_or_default();
            // Only a turn that was there: one dispatched after its idle
            // sandbox was put to sleep, or waiting for it to wake, is not
            // the node's to end (its last link's going says nothing of it).
            let open = view.turn_open;
            let handed = handed_to(&node, self.handed.get(&thread).map(|(to, _, _, turn)| (to, turn.as_deref())), &view, &row);
            // Its binding read only when that could spare it: a turn open or
            // handed there is the node's whatever its sandbox is doing.
            let resting = !open
                && !handed
                && self.sandbox_links.as_ref().and_then(|links| links.binding(&thread)).is_some_and(|binding| matches!(binding.state, crate::sandbox_links::BindingState::Sleeping | crate::sandbox_links::BindingState::Waking));
            let turn = AwayTurn { open, handed, running_since: row.running_since, waiting: self.waiting.contains_key(&thread), resting };
            match away_verdict(turn, since, self.clock.now(), self.config.node_away_ms) {
                AwayVerdict::Reap => {}
                AwayVerdict::Spare => {
                    eprintln!("pill-hub: thread {thread}'s turn never ran on node {node}, away since {since}: left be ({turn:?})");
                    continue;
                }
                AwayVerdict::Dispatch => {
                    eprintln!("pill-hub: thread {thread}'s turn never ran on node {node}, away since {since}: dispatched again ({turn:?})");
                    stranded.push(thread);
                    continue;
                }
            }
            // Stopped, and never begun there: over as any such stop, never
            // refused, parked for its node, nor told of as interrupted.
            if !view.turn_open && self.is_user_stopped(&thread, row.turn.as_ref()) && Box::pin(self.settle_stop_unbegun(&row)).await {
                continue;
            }
            let why = format!("its node could not be reached for {} s", self.config.node_away_ms / 1000);
            if view.turn_open {
                // Its end, when the node sends it, is this turn's alone.
                self.transcripts.set(&thread, Meta::Cut(view.started_seq));
            } else {
                // A message the node never began a turn for is still to be run.
                self.transcripts.set(&thread, Meta::Sent(String::new()));
            }
            self.busy.remove(&thread);
            self.handed.remove(&thread);
            self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.clone()) });
            if let Some(first) = row.queued.first() {
                self.refused.insert(thread.clone(), first.id.clone());
            }
            // A turn that was running, nobody having stopped it (HC-R2 C6:
            // its host rebooting, say): kept on disk to be taken up again
            // once its node is back ([`Runner::recover_pending`]), its
            // crash count kept with it, and nobody told it was interrupted.
            // A sub-agent run over another thread's sandbox link is that
            // thread's agent's: taken up with it, never on its own, and
            // nobody is told of it apart (HC-R2 FU-2 P2-2).
            let link_helper = self.is_link_helper(&thread);
            let recovers = !link_helper && view.turn_open && row.turn.is_some() && !self.is_user_stopped(&thread, row.turn.as_ref());
            let kept = view.resumed;
            // A pickup it holds and has not handed (a carry-on, a crash's
            // backoff, a reboot's stagger) waits in its queue instead, for
            // its node (HC-R2 P2-1): nobody is told it was interrupted.
            let parked = if link_helper || view.turn_open { ParkOutcome::NotHeld } else { self.park_pickup(&thread, &row, since.max(0) as u64, true).await };
            // Its worker's claims settled while its pickup waited: let go
            // for good, its turn ended already, and nobody told twice.
            if parked == ParkOutcome::Fenced {
                continue;
            }
            let parked = parked == ParkOutcome::Parked;
            // Any other message its cloud sandbox went before beginning (a
            // member's, a job's end told) waits in its queue for the
            // sandbox too, woken for now and then, rather than refused for
            // good (HC-R2 FU-2 F3).
            let unstarted = if parked || link_helper || view.turn_open { ParkUnstarted::NotParked } else { Box::pin(self.park_unstarted(&thread, &row, true, false)).await };
            // Waits in its queue to be tried again; or, past its time to
            // live, let go with its one note said already.
            let parked_for_retry = parked || unstarted == ParkUnstarted::Parked;
            let parked = parked || unstarted != ParkUnstarted::NotParked;
            // Let go past its time to live, said once already: its turn
            // ends for good (failed), so a parent waiting on it as a helper
            // hears so (#44807 P1-1). Never one open (`recovers`): only a
            // turn its sandbox never began parks so.
            let how = if unstarted == ParkUnstarted::Expired {
                self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(why.clone()) });
                HowEnded::Failed
            } else {
                HowEnded::Interrupted
            };
            if self.end_turn(&thread, format!("turn-ended:{thread}:away:{since}"), how, Some(why.clone())).await {
                if parked_for_retry && kept.is_some() {
                    self.transcripts.set_durable(&thread, Meta::Resumed(kept)).await;
                }
                if recovers {
                    let turn = row.turn.as_ref().map(|turn| turn.to_string()).unwrap_or_default();
                    // The claims it holds as it is kept: claims that settle
                    // while its node stays away fence it
                    // ([`Runner::recover_pending`]). Holding none, none is
                    // known: a lease that lapsed as its node went fences it
                    // too ([`pickup_fenced`]).
                    let claims = Some(self.open_claims_of(&thread).await).filter(|claims| !claims.is_empty());
                    // A person whose words its turn took or was steered
                    // with, kept on disk (P2-2): never fenced, a restart
                    // included.
                    let by = self.person_of_turn(&thread);
                    let pending = PendingRecovery { turn, seq: view.started_seq, at: self.clock.now(), why: why.clone(), held: false, text: None, by, claims, ..Default::default() };
                    self.transcripts.set_durable(&thread, Meta::PendingRecovery(Some(Box::new(pending)))).await;
                    if kept.is_some() {
                        self.transcripts.set_durable(&thread, Meta::Resumed(kept)).await;
                    }
                    // Moved elsewhere while it ran (`thread.set_target`):
                    // nothing there takes it up, so what waits in its queue
                    // runs there as this end is read ([`Runner::after_turn`]).
                    // Else, a cloud sandbox is hub-dialled: nothing brings
                    // its link back but a dispatch, so it is woken for (F3),
                    // and what waits in its queue is held for that wake:
                    // never run ahead of its carry-on.
                    if !self.cut_can_be_taken_up(&view, &row) {
                        self.unrefuse(&thread);
                        eprintln!("pill-hub: thread {thread}'s turn ended as {why}; it was moved meanwhile, and goes on there");
                    } else if self.wake_sandbox_later(&thread, &row, 0).await {
                        if let Some(head) = self.refused.get(&thread).cloned() {
                            self.sandbox_parked.insert(thread.clone(), head);
                        }
                        eprintln!("pill-hub: thread {thread}'s turn ended as {why}; its sandbox is woken for it to be picked up again");
                    } else {
                        eprintln!("pill-hub: thread {thread}'s turn ended as {why}; it is picked up again once its node is back");
                    }
                } else if !parked && !link_helper {
                    let text = format!("A turn in thread {thread} was interrupted: {why}.");
                    self.notice(text, format!("node-away:{thread}:{since}"), Some(&thread)).await;
                }
            }
        }
        for thread in stranded {
            self.dispatch(&thread, None, false).await;
        }
    }

    /// A node that came back on `connection` has had its time to say again
    /// what its threads hold: what it said nothing of holds nothing there
    /// now (its harness went with a restart, say), and is let go. Nor does
    /// anybody there wait for the calls such a thread made between turns:
    /// they are given up, and what they took goes back
    /// ([`crate::ops::HubOps::node_gone`]). On a connection that has gone
    /// since, nothing: the next one, or its going for good
    /// ([`Runner::on_away`]), settles it.
    pub(super) fn on_word_due(&mut self, node: &NodeId, connection: u64) {
        if self.outbox.connection(node) != Some(connection) {
            return;
        }
        for thread in self.tokens.clear_unconfirmed(connection) {
            self.ask_again(&thread);
        }
        if self.resting_unsaid.get(node).is_some_and(|(on, _)| *on == connection) {
            for thread in self.resting_unsaid.remove(node).into_iter().flat_map(|(_, resting)| resting) {
                self.tools.ops().node_gone(&thread);
            }
        }
    }

    /// Looks over the threads the record holds running. One whose turn's
    /// end is being probed ([`Runner::delegation_probing`]) is left to
    /// that probe; one whose node wrote an end the record was never told of
    /// ([`Runner::untold_end`]) is left one sweep, then settled as its node
    /// says ([`Runner::settle_untold_end`]), never watched as a message
    /// taken (#26999). Of the rest, one whose node took a message for it
    /// is watched as that message ([`Runner::watch_taken`]); one its node,
    /// connected and caught up, shows no turn of, silent past the
    /// ghost-turn wait, is watched as a stale turn, so it ends rather than
    /// hold its room for good. One already watched, waiting for a lease, a
    /// node or the moment of its run again, or held after a limit, is left
    /// be. One running thread of the stale sweep's first part
    /// ([`Runner::stale_sweep_step`]), its row read fresh for it.
    pub(super) async fn sweep_stale_thread(&mut self, row: Thread) {
        if self.retrying.get(&row.id).is_some_and(|r| r.held) {
            return;
        }
        // Its turn's end is being probed (#26999): told to `on_mark`
        // within the probe's deadline, never watched as a message its
        // node never began meanwhile.
        if self.delegation_probing(&row.id) {
            return;
        }
        let view = self.transcripts.view(&row.id).unwrap_or_default();
        let waits = self.lease_held.contains_key(&row.id) || self.signin_held.contains_key(&row.id) || self.waiting.contains_key(&row.id);
        // A pickup not handed waits (a carry-on, or a run again whose moment
        // has not come, its message put back cancelled or not), unless a turn
        // its node began by itself overtook it and its end was never told:
        // that end is settled.
        let again = (self.again.contains_key(&row.id) || self.resume_after.contains_key(&row.id)) && !(view.ended_seq > view.told_seq && self.overtaken(&row.id, row.turn.as_ref(), &view));
        if view.turn_open || waits || again || self.handed_over.contains_key(&row.id) {
            return;
        }
        // An end its node wrote that the record was never told of
        // (#26999): a turn that ran to its end, never one that never
        // began. Seen first, it is left a sweep, so a mark on its way
        // here (a settlement probe's) is handled as it comes; still
        // untold at the same end on the next, it is settled as
        // `reconcile` settles it. Never watched as a message taken.
        if self.untold_end(&row, &view) {
            if self.untold_seen.get(&row.id) == Some(&view.ended_seq) {
                if !self.settle_untold_end(&row, &view, false).await {
                    self.untold_not_told(&row.id, view.ended_seq);
                }
            } else {
                self.untold_seen.insert(row.id.clone(), view.ended_seq);
            }
            return;
        }
        self.untold_seen.remove(&row.id);
        self.untold_logged.remove(&row.id);
        // A message its node took for this turn has its own watch: one
        // let go while its node was away, and never watched again since
        // (a run again after a limit, say), is watched again here.
        if self.watch_taken(&row, &view) {
            return;
        }
        let turn = row.turn.as_ref().map(|turn| turn.to_string());
        // Its last turn cut (its node came back without it) and the
        // carry-on that was to follow lost (the hub restarted before
        // handing it): nothing will ever start it, so it is ended after
        // a short grace rather than a whole ghost-turn wait.
        if self.orphaned_by_cut(&row, &view) {
            let id = row.id.clone();
            self.watch_handed_over_in(&id, turn, format!("{STALE}{id}"), overdue_ghost_grace_ms(self.config.ghost_turn_ms));
        } else if self.stale_running(&row, &view) {
            let id = row.id.clone();
            let wait = self.ghost_wait_of(&row);
            self.watch_handed_over_in(&id, turn, format!("{STALE}{id}"), wait);
        }
    }

    /// The backstop for an idle thread (warm or asleep) left with a message
    /// queued and no turn asked for: an admission missed, or one that
    /// failed for good, would otherwise wait for its node to connect again
    /// or the hub to restart (`reconcile`). Each head is asked for once
    /// ([`Runner::want`], `swept_idle`), unless something already holds it:
    /// a rest someone chose (taken out of the queue, brought back from the
    /// archive: `sweep_rested`), an admission waiting to be read again, an
    /// ask of its own blocking it, its head refused (unless that refusal
    /// wedges a check-in), a gathering of its head still within its window,
    /// or words a member's stop kept. A parked thread (its project stopped)
    /// is never asked for: stopping took its place in the queue on purpose.
    /// The head is `want()`'s: a carry-on kept to go ahead of the queue
    /// (`again`), else the queue's first. A row written after the newest
    /// revision whose events the runner took in (`seen_rev`) is left to
    /// those events ([`classify_idle_queued`]). One thread of the sweep's
    /// second part, its row read fresh for it.
    ///
    /// A setup discussion held with nothing to run on is looked at again by
    /// every sweep, never counted as asked for: whatever may give it a model
    /// wakes it at once ([`Runner::wake_setups_held`]), and this is behind
    /// that.
    pub(super) async fn sweep_idle_thread(&mut self, row: Thread) {
        let now = self.clock.now();
        let setup_held = self.setups_held.contains_key(&row.id);
        let holds = IdleHolds {
            rested: self.sweep_rested.contains_key(&row.id),
            want_held: self.want_held.contains_key(&row.id),
            blocked: self.blocked.values().any(|threads| threads.contains(&row.id)),
            again: self.again.get(&row.id),
            refused: self.refused.get(&row.id).map(String::as_str),
            placement_refused: self.placement_refused.get(&row.id).map(String::as_str),
            sandbox_parked: self.sandbox_parked.get(&row.id).map(String::as_str),
            fenced_refused: self.fenced_refused.get(&row.id).map(String::as_str),
            sandbox_start_refused: self.sandbox_start_refused.get(&row.id).map(String::as_str),
            runs_refused: self.runs_refused.get(&row.id).map(|runs| runs.head.as_str()),
            cut_recovery: self.awaits_cut_recovery(&row),
            limit_parked: self.limit_watch.is_watching(&row.id) || self.limit_watch.is_outage_parked(&row.id),
            swept: self.swept_idle.get(&row.id).filter(|_| !setup_held).map(String::as_str),
            gathering: self.gathering.get(&row.id),
        };
        let verdict = classify_idle_queued(&row, self.seen_rev, &holds, now, self.config.gather_ms);
        if verdict == IdleSweep::Skip || Box::pin(self.kept_hold(&row.id, &row)).await {
            return;
        }
        // Nor one whose project is archived, or stopped and does not keep
        // it, as a reconcile leaves it ([`Runner::project_shut`]).
        if self.project_shut(&row).await {
            return;
        }
        if setup_held {
            Box::pin(self.want_as_read(&row.id, Some(row.rev))).await;
            return;
        }
        // The head this sweep counts as asked for, if it rescues one.
        let marked = if let IdleSweep::Rescue { head, at } = verdict {
            self.swept_idle.insert(row.id.clone(), head.clone());
            eprintln!(
                "pill-hub: sweep_stale rescuing idle thread {} (state={:?}, queued={}, head={}, age_ms={})",
                row.id,
                row.state,
                row.queued.len(),
                head,
                now.saturating_sub(at)
            );
            Some(head)
        } else {
            None
        };
        // Asked for only as the sweep read it (N1): a row written since (a
        // project's stop committed between this thread's read and this ask)
        // is left to its own events, and the head is not counted as asked
        // for, so a later sweep reads it afresh.
        let moved = Box::pin(self.want_as_read(&row.id, Some(row.rev))).await;
        if moved && marked.is_some() && self.swept_idle.get(&row.id) == marked.as_ref() {
            self.swept_idle.remove(&row.id);
        }
    }

    /// A thread the record holds running whose node shows no turn of it
    /// (none open, none live), with nothing in its queue, its node
    /// connected and everything it wrote held, silent for the ghost-turn
    /// wait: a turn its node dropped without saying so.
    pub(super) fn stale_running(&self, row: &Thread, view: &ThreadView) -> bool {
        let connected = view.runner().is_some_and(|node| self.outbox.connected(&node));
        stale_running(row, view, connected, self.holds_all(&row.id, view), self.clock.now(), self.config.ghost_turn_ms)
    }

    /// A running thread whose last turn its node never began again after
    /// the hub cut it ([`post_cut_orphan`]), its node connected and caught
    /// up, and nothing kept to start it: no carry-on (`again`) and no run
    /// again waiting to be handed (`resume_after`).
    pub(super) fn orphaned_by_cut(&self, row: &Thread, view: &ThreadView) -> bool {
        if self.again.contains_key(&row.id) || self.resume_after.contains_key(&row.id) {
            return false;
        }
        let connected = view.runner().is_some_and(|node| self.outbox.connected(&node));
        post_cut_orphan(row, view, connected, self.holds_all(&row.id, view))
    }

    /// How long a watch of a turn the record has run a while already waits
    /// ([`ghost_wait_ms`]): what is left of the ghost-turn wait since it
    /// began or last moved, so a restart never starts it over.
    pub(super) fn ghost_wait_of(&self, row: &Thread) -> u64 {
        ghost_wait_ms(row.running_since.max(row.last_at), self.clock.now(), self.config.ghost_turn_ms)
    }

    /// How long a watch of a message its node took a while ago waits
    /// ([`taken_ghost_wait_ms`]): as [`Runner::ghost_wait_of`], never under
    /// [`taken_ghost_grace_ms`]. The turn's start in the record may be long
    /// before its message was handed (a carry-on, a run again, a turn that
    /// waited for a lease or a node), so a slow start is given its time.
    pub(super) fn taken_ghost_wait_of(&self, row: &Thread) -> u64 {
        taken_ghost_wait_ms(row.running_since.max(row.last_at), self.clock.now(), self.config.ghost_turn_ms)
    }

    /// Whether its node took a message for the thread's running turn
    /// ([`taken_for`]). When it did, the turn is not watched yet, nothing
    /// shows open, nothing waits, no carry-on is kept, and its node is
    /// connected, it is watched from here ([`Runner::taken_ghost_wait_of`]):
    /// a watch let go while its node was away is armed again once it is
    /// back, whichever way the turn is looked at. Never while its node is
    /// away, so no watch armed at a hub's start judges a node not back yet.
    ///
    /// Never for a turn that did begin (#26999): one whose end is being
    /// probed, or whose node wrote an end the record was never told of, is
    /// left to that end (`true`, nothing armed); one begun and gone with no
    /// end since is watched as a stale turn (`STALE`, as long as a message
    /// taken is, [`Runner::taken_wait_of`], so a message handed it as its
    /// node is back has its time to begin), so it ends as one that ran and
    /// dropped, never said to have never started, whatever waits in its
    /// queue behind it.
    pub(super) fn watch_taken(&mut self, row: &Thread, view: &ThreadView) -> bool {
        if self.delegation_probing(&row.id) {
            return true;
        }
        let turn = row.turn.as_ref().map(|turn| turn.to_string());
        let Some(sent) = taken_for(&view.sent, turn.as_deref(), row.queued.first().map(|first| first.id.as_str())).map(str::to_owned) else {
            return false;
        };
        if self.untold_end(row, view) {
            return true;
        }
        let waits = self.lease_held.contains_key(&row.id) || self.signin_held.contains_key(&row.id) || self.waiting.contains_key(&row.id);
        let connected = view.runner().is_some_and(|node| self.outbox.connected(&node));
        // Begun and dropped with no end (#26999): watched as a stale turn.
        // `stale_running` would never take it while a message waits in its
        // queue (Review 1 P2-1).
        if self.began_unended(&row.id, row.turn.as_ref(), view) {
            if connected && !view.turn_open && !waits && !self.again.contains_key(&row.id) && !self.handed_over.contains_key(&row.id) {
                let wait = self.taken_wait_of(row, view);
                self.watch_handed_over_in(&row.id, turn, format!("{STALE}{}", row.id), wait);
            }
            return true;
        }
        if connected && !view.turn_open && !waits && !self.again.contains_key(&row.id) && !self.handed_over.contains_key(&row.id) {
            let wait = self.taken_wait_of(row, view);
            self.watch_handed_over_in(&row.id, turn, sent, wait);
        }
        true
    }

    /// How long a watch of a message its node took waits
    /// ([`Runner::taken_ghost_wait_of`]); only a short grace
    /// ([`overdue_ghost_grace_ms`]) where its node came back without the
    /// thread and was handed nothing of it since ([`Runner::back_without`]):
    /// what it took before it went never begins (Track C, HC-R2 C6), and
    /// its carry-on, if it has one, is handed again then
    /// ([`Runner::on_ghost_check`]), never after a whole ghost-turn wait.
    pub(super) fn taken_wait_of(&self, row: &Thread, view: &ThreadView) -> u64 {
        let wait = self.taken_ghost_wait_of(row);
        if self.back_without(&row.id, view) {
            return wait.min(overdue_ghost_grace_ms(self.config.ghost_turn_ms));
        }
        wait
    }

    /// Whether the hub saw the thread's running turn `turn` begin on its
    /// node ([`Runner::started_turn`]), with no turn open and no end written
    /// since that start: a turn begun and dropped without an end, never a
    /// message its node never began (#26999). A turn held at a limit and run
    /// again under the same id has an end after its first start, and a
    /// message handed again under the same id is not the one that began
    /// ([`began_unended`]), so either, taken and never begun, is still a
    /// message never begun.
    pub(super) fn began_unended(&self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, view: &ThreadView) -> bool {
        began_unended(self.started_turn.get(thread), turn, view)
    }

    /// A message its node has just taken: watched for the whole ghost-turn
    /// wait.
    pub(super) fn watch_handed_over(&mut self, thread: &ThreadId, turn: Option<String>, message: String) {
        self.watch_handed_over_in(thread, turn, message, self.config.ghost_turn_ms);
    }

    /// Watched as [`Runner::watch_handed_over`], looked at after `wait_ms`.
    pub(super) fn watch_handed_over_in(&mut self, thread: &ThreadId, turn: Option<String>, message: String, wait_ms: u64) {
        let view = self.transcripts.view(thread).unwrap_or_default();
        if view.turn_open {
            return;
        }
        let since = self.clock.now();
        self.handed_over.insert(thread.clone(), HandedOver { turn, message, started_seq: view.started_seq, last_seq: view.last_seq, since });
        self.later(Duration::from_millis(wait_ms), Msg::GhostCheck { thread: thread.clone(), since });
    }

    /// A turn whose message its node took has been waited on: if no turn
    /// began for it, nothing came from the node since, and the node does
    /// not say it runs one, it never will. It is ended, so the thread and
    /// what waits in its queue go on.
    pub(super) async fn on_ghost_check(&mut self, thread: ThreadId, since: Millis) {
        let Some(handed) = self.handed_over.get(&thread).cloned() else { return };
        if handed.since != since {
            return;
        }
        // Its turn's end is being probed (#26999): `on_probed` hands it to
        // `on_mark` within the probe's deadline. Let go: the stale sweep
        // looks at the thread again after.
        if self.delegation_probing(&thread) {
            eprintln!("pill-hub: thread {thread}: its turn's end is being probed; its watch is let go");
            self.handed_over.remove(&thread);
            return;
        }
        let row = self.thread(&thread).await;
        let current = row.as_ref().filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn.as_ref()).map(|turn| turn.to_string());
        let same_turn = match (&handed.turn, &current) {
            (Some(handed), Some(current)) => handed == current,
            (None, _) => row.as_ref().is_some_and(|row| row.state == ThreadState::Running),
            (Some(_), None) => false,
        };
        let view = self.transcripts.view(&thread).unwrap_or_default();
        if !same_turn || view.turn_open || view.started_seq != handed.started_seq {
            self.handed_over.remove(&thread);
            return;
        }
        // Its node wrote an end the record was never told of (#26999): the
        // turn ran, so it is never ended as one that never began. Seen at
        // that end before (by the stale sweep), it is settled as its node
        // says; seen first, it is left a sweep, as the sweep leaves it, so
        // a mark of that end on its way here (a settlement probe's) is
        // handled first, never settled twice (a cut's crash counted
        // twice, Review 1 M1). Not settled yet (the record refused it), the
        // stale sweep tells it again.
        if let Some(row) = row.as_ref().filter(|row| self.untold_end(row, &view)) {
            self.handed_over.remove(&thread);
            if self.untold_seen.get(&thread) == Some(&view.ended_seq) {
                if !self.settle_untold_end(row, &view, false).await {
                    self.untold_not_told(&thread, view.ended_seq);
                }
            } else {
                self.untold_seen.insert(thread.clone(), view.ended_seq);
            }
            return;
        }
        // Its node is away: its own check settles that, and once it is
        // back its reconcile watches the turn again from what is left of
        // the wait, so no whole wait is kept running for it meanwhile.
        let node = view.runner().filter(|node| self.outbox.connected(node));
        if node.is_none() {
            self.handed_over.remove(&thread);
            return;
        }
        // Something still comes from it, it says the thread is running, or
        // the turn waits out a limit or the moment of its run again: looked
        // at again after a whole wait. Only still catching up on what its
        // node wrote: looked at again after what is left of the wait, never
        // a whole one anew.
        let live = view.live == Some(pill_proto::wire::LiveState::Running);
        let held = self.retrying.get(&thread).is_some_and(|retry| retry.held) || self.resume_after.contains_key(&thread);
        let moved = live || view.last_seq != handed.last_seq || held;
        if moved || !self.holds_all(&thread, &view) {
            let wait = match row.as_ref().filter(|_| !moved) {
                Some(row) if handed.message.starts_with(STALE) => self.ghost_wait_of(row),
                // Only catching up on what a node that came back without it
                // wrote: looked at again after the short grace (Track C).
                Some(row) => self.taken_wait_of(row, &view),
                None => self.config.ghost_turn_ms,
            };
            let since = self.clock.now();
            self.handed_over.insert(thread.clone(), HandedOver { last_seq: view.last_seq, since, ..handed });
            self.later(Duration::from_millis(wait), Msg::GhostCheck { thread, since });
            return;
        }
        self.handed_over.remove(&thread);
        // A turn found running in the record and nowhere else (no message
        // taken: `sweep_stale`, `reconcile`) is said as what it is. So is
        // one its node began and dropped with no end (#26999): it did
        // start, so it is never said to have never started, and one the
        // hub cut is taken up again as any stale turn the hub cut is
        // (`recover_orphan`, Review 1 M2).
        let began = self.began_unended(&thread, row.as_ref().and_then(|row| row.turn.as_ref()), &view);
        let stale = handed.message.starts_with(STALE) || began;
        // Its carry-on kept on disk and lost from memory with a restart, or
        // handed to a node that went down before it began it (HC-R2 C6):
        // handed again rather than ended, within the crash guard's limits;
        // spent, it ends with no other notice.
        let mut quiet = false;
        if let Some(row) = row.as_ref() {
            match self.restore_held(row, &view, true).await {
                Pickup::Again => {
                    self.dispatch(&thread, None, false).await;
                    return;
                }
                // Its claims settled meanwhile: its turn ended already.
                Pickup::Fenced => return,
                Pickup::Spent => quiet = true,
                Pickup::Not => {}
            }
        }
        // Its last turn cut and the carry-on to follow lost with a restart
        // (HC-R2 C6): taken up again rather than ended, unless it was
        // stopped or its boots are spent (said once already: the turn ends
        // with no other notice). Looked at only now, a grace after its
        // node came back, so the node's welcome (what it reads, system
        // messages among them) is taken first.
        if let Some(row) = row.as_ref().filter(|row| !quiet && stale && self.orphaned_by_cut(row, &view)) {
            match self.recover_orphan(row, &view).await {
                Pickup::Again => {
                    self.dispatch(&thread, None, false).await;
                    return;
                }
                Pickup::Fenced => return,
                Pickup::Spent => quiet = true,
                Pickup::Not => {}
            }
        }
        // A message of its own (a member's, a thread's), taken and never
        // begun, is ended with a notice, never handed again by itself, even
        // after only the short grace of a node that came back without it
        // (`taken_wait_of`): that node may have run it while the hub was
        // away, its start still on the way, and handed again under a new id
        // it would run twice, its side effects with it; under the same id
        // the node's inbox drops it and the turn only waits again. Only the
        // hub's own carry-on is handed again (above), under its one id
        // (Track C R1 Minor 3).
        let why = if stale { STALE_WHY } else { GHOST_WHY };
        if stale {
            eprintln!("pill-hub: thread {thread}: running in the record, and its node shows no turn for it: the turn is ended");
        } else {
            eprintln!("pill-hub: thread {thread}: its node took message {} and never began a turn for it: the turn is ended", handed.message);
        }
        let turn = handed.turn.as_deref().and_then(|turn| pill_proto::TurnId::parse(turn).ok());
        let key = handed.turn.clone().unwrap_or_else(|| format!("message-{}", handed.message));
        // Over for the record: what its node still says it runs opens
        // nothing. Closed before the node is told, as every refusal is.
        self.refuse_node_turn(&thread, None);
        // The node is told the turn is over before anything else of the
        // thread's reaches it: a run of it the node still held never begins
        // after the next turn's. Never an Agent-Managed server that does not
        // take its work.
        if let (Some(node), Some(turn)) = (&node, &turn) {
            if !server_refuses(&self.record, &thread, node).await {
                let id = format!("interrupt:{thread}:over:{turn}");
                self.transcripts.send_after(node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
            }
        }
        self.busy.remove(&thread);
        self.handed.remove(&thread);
        self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(why.into()) });
        let (end_key, notice_key) = if stale { ("stale", "stale-running") } else { ("never-began", "never-began") };
        if self.end_turn_of(&thread, turn, format!("turn-ended:{thread}:{key}:{end_key}"), HowEnded::Failed, Some(why.into())).await && !quiet {
            let text = if stale {
                format!("{}: its turn was running here, but its machine showed nothing running for it, so it was ended. Send your message again if you still need it.", thread_label(row.as_ref()))
            } else {
                format!("{}: its last message never ran. Send it again if you still need it.", thread_label(row.as_ref()))
            };
            self.notice(text, format!("{notice_key}:{thread}:{key}"), Some(&thread)).await;
        }
    }

    /// A stop its node carried out, a moment on: the turn it was for still
    /// runs in the record, yet its node shows no turn open and none begun
    /// since. Nothing on the node is left to end it, so it is ended here:
    /// its message, where it waits in the queue still (the start was never
    /// answered, or never sent), leaves it with the turn
    /// ([`Runner::settle_stop_unbegun`]). One its node took and let go of
    /// before it began is in no queue, and is said in the thread.
    pub(super) async fn on_stop_check(&mut self, thread: ThreadId, turn: String, started_seq: u64) {
        let Some(row) = self.thread(&thread).await else { return };
        if row.state != ThreadState::Running || row.turn.as_ref().map(|t| t.to_string()).as_deref() != Some(turn.as_str()) {
            return;
        }
        let view = self.transcripts.view(&thread).unwrap_or_default();
        if view.turn_open || view.started_seq != started_seq || view.live == Some(pill_proto::wire::LiveState::Running) {
            return;
        }
        // Its node is away, or what it wrote has not all come yet: the end
        // it may have written is still to come. Looked at again in a moment.
        let node_here = view.runner().is_some_and(|node| self.outbox.connected(&node));
        if !node_here || !self.holds_all(&thread, &view) {
            self.later(STOP_SETTLE, Msg::StopCheck { thread, turn, started_seq });
            return;
        }
        // A compaction of the hub's own handed for it and never begun: its
        // message leaves the queue with it, never run after.
        let compaction = self.compacting.get(&thread).filter(|compacting| compacting.turn.as_ref().map(ToString::to_string).as_deref() == Some(turn.as_str())).cloned();
        if let Some(compacting) = compaction {
            self.compacting.remove(&thread);
            self.compacted_in.insert(thread.clone(), compacting.turn.clone());
            Box::pin(self.compaction_stopped(&thread, &compacting, None)).await;
            return;
        }
        if Box::pin(self.settle_stop_beside_idle(&row)).await {
            return;
        }
        // Stopped where it ran alone (its machine turned off): its node, idle,
        // never began the message, which is still to run. Kept as handed, it
        // would leave the queue as delivered ([`Runner::delivered`]).
        if self.stop_left_unbegun(&row, &view) {
            self.transcripts.set(&thread, Meta::Sent(String::new()));
        }
        self.say_taken_unbegun(&row, &view).await;
        let why = "it was stopped";
        self.busy.remove(&thread);
        self.handed.remove(&thread);
        self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        let id = format!("turn-ended:{thread}:{turn}:stopped");
        let turn = pill_proto::TurnId::parse(&turn).ok();
        self.end_turn_of(&thread, turn, id, HowEnded::Interrupted, Some(why.into())).await;
    }

    /// Whether `row`'s running turn was stopped where it ran and not its
    /// message ([`steer::StoppedTake::turn_alone`]), which still waits in the
    /// queue though its node was handed it, and never began it.
    fn stop_left_unbegun(&self, row: &Thread, view: &ThreadView) -> bool {
        let Some(turn) = row.turn.as_ref().map(ToString::to_string) else { return false };
        let left = self.stopped_take(&row.id, &turn).filter(|take| take.turn_alone).and_then(|take| take.message.as_deref());
        left.is_some_and(|message| sent_parts(&view.sent).1 == message && row.queued.iter().any(|queued| queued.id == message) && !began_handed_turn(view, Some(&turn), message))
    }

    /// The message of `row`'s stopped turn, taken by its node (so out of the
    /// queue) and dropped there before the turn began, said in its thread as
    /// it was sent: neither the queue nor a turn shows it otherwise. Nothing
    /// where its node wrote it, or began the turn.
    async fn say_taken_unbegun(&self, row: &Thread, view: &ThreadView) {
        let turn = row.turn.as_ref().map(ToString::to_string);
        let sent = sent_parts(&view.sent).1;
        let Some(message) = self.in_flight.get(&row.id).filter(|flight| flight.turn == row.turn && !flight.held && flight.requeued.is_none() && flight.message.id == sent).map(|flight| flight.message.clone()) else { return };
        if began_handed_turn(view, turn.as_deref(), &message.id) || row.queued.iter().any(|queued| queued.id == message.id) {
            return;
        }
        let (transcripts, id, after, asked, prompts) = (self.transcripts.clone(), row.id.clone(), view.told_seq, message.clone(), self.carry_ons());
        let wrote = tokio::task::spawn_blocking(move || transcripts.read(&id, after, TAKEN_READ_MOST, false).map(|pieces| pieces.len() >= TAKEN_READ_MOST || pieces.iter().any(|piece| wrote_message(piece, &asked.text, &asked.attachments, &prompts)))).await;
        // Not known: taken as written, never said twice.
        if matches!(wrote, Ok(Ok(false))) {
            self.say_stopped_message(&row.id, &message);
        }
    }

    /// A node says a running turn has shown nothing new. The first time,
    /// the turn is nudged. If it is still quiet the next time, the decision
    /// model is asked whether it is stuck or only slow; only a verdict of
    /// stuck hands its work on. Apart from that, a nudge its node still holds
    /// behind the action in progress, never given, through
    /// [`HELD_NUDGE_QUIETS`] quiet times with no progress, once the turn has
    /// been quiet [`HELD_NUDGE_MIN_QUIET_MS`] at least, means that action is
    /// hung (B79): the turn is handed on as stuck and its node stops it.
    /// Only the node that holds the thread is heard.
    ///
    /// Silence while one of the turn's calls to the hub is in flight
    /// ([`crate::tools::Tools::calling`]: an MCP call from its harness, or a
    /// shell or CLI call on the hub's socket,
    /// [`crate::tools::Tools::run_for_socket`]; a blocking `thread_ask_peer`,
    /// a `board_read` long poll, a command) is the hub's, never the turn's:
    /// no quiet time is counted against it, no nudge is sent, the decision
    /// model is not asked, and nothing is stopped. That holds only while the
    /// turn has been quiet under [`crate::tools::CALLING_MOST`] (the longest
    /// the hub holds any call waiting, and a minute more), and while its
    /// oldest call in flight has been held under it: past it the call is
    /// wedged, or the turn only loops on calls, and its quiet is handled as
    /// any other's. A quiet check that lands while it is spared clears the
    /// turn's nudge (`Meta::Nudged(0)`), so once the call is done its quiet
    /// starts over: the first quiet nudges again, the next asks the decision
    /// model.
    pub(super) async fn on_quiet(&mut self, from: NodeId, frame: QuietFrame) {
        let thread = frame.thread.clone();
        let Some(view) = self.transcripts.view(&thread) else { return };
        if !view.turn_open || view.started_seq == 0 {
            return;
        }
        // A node that no longer holds the thread (it moved, or a late frame
        // of one gone) speaks for no turn running here.
        if view.node.as_ref() != Some(&from) {
            return;
        }
        // A turn that waits on a person's answer is not stuck, and a nudge
        // would not move it.
        if self.transcripts.asking(&thread) {
            return;
        }
        // A turn held for a usage limit (429, 529, quota) waits to be tried
        // again: that wait is not silence, and is never judged stuck.
        if self.retrying.get(&thread).is_some_and(|r| r.held) {
            return;
        }
        // A turn whose call the hub itself holds in flight, from its harness
        // over MCP or from its shell on the hub's socket (a blocking peer
        // question, a long read, a command), waits on the hub: that silence
        // is the hub's own. It is never nudged, never asked after as stuck,
        // and never stopped as hung, while it has been quiet under the most
        // the hub holds a call waiting ([`crate::tools::CALLING_MOST`]) and
        // its oldest call has been held under it too; its held nudge, if
        // any, is not counted. A nudge of this turn's is let go (as a
        // verdict of slow lets it go): after the call, its quiet starts over
        // with a nudge of its own. Quiet past that most is the turn's own,
        // however many calls it is in.
        if frame.quiet_ms < self.tools.calling_most_ms() && self.tools.calling(&thread, view.started_seq) {
            if view.nudged_seq != 0 && view.nudged_seq == view.started_seq {
                self.transcripts.set(&thread, Meta::Nudged(0));
            }
            return;
        }
        let Some(node) = view.runner() else { return };
        let turn = view.started_seq;
        // Its nudge has waited on its node, never given, behind the action
        // in progress for as many quiet times more with nothing new: that
        // action is hung (B79). A harness that reads only between steps
        // would never read the nudge, nor anything sent after it, and no
        // verdict of slow (or none at all) would ever free the thread, so
        // the turn is handed on as stuck and its node stops it: the hung
        // action is ended, and what the member or other threads sent stays
        // queued there for the thread's next turn.
        // Never before it has been quiet a long while whatever its own quiet
        // time (a role may set a minute): counted all the same, so it is
        // stopped at its first quiet past it. (A call of the hub's in flight
        // under its most returned above: none is counted then.)
        let held = if view.stuck_seq == turn { 0 } else { self.nudge_held_quiets(&thread, &view, frame.since) };
        if held >= HELD_NUDGE_QUIETS && frame.quiet_ms >= HELD_NUDGE_MIN_QUIET_MS {
            self.held_nudges.remove(&thread);
            let reason = format!(
                "its action in progress hung: the hub's nudge waited behind it, never read, through {HELD_NUDGE_QUIETS} more quiet checks with nothing new"
            );
            let said = Said {
                stopped: "had an action in progress that hung: the hub's nudge waited behind it, never read, while nothing new came, so its turn was stopped and the hung action ended. Anything sent to it meanwhile waits for its next turn.",
                not_stopped: "had an action in progress that hung: the hub's nudge waited behind it, never read, while nothing new came.",
            };
            // The record holds a turn as stuck only once it holds it as
            // nudged. Its row may have taken progress the hub had held back
            // since the last nudge (that ends its quiet there), and the nudge
            // is not sent again here: it is still waiting on the node. So the
            // record is told of it again first (it skips one it holds).
            let named = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn);
            if let Some(named) = named {
                let nudged = Command::HubNudged(OnTurn { thread: thread.clone(), turn: named.clone(), reason: None });
                let _ = self.record.hub(format!("nudged:{thread}:{named}:{}:{}", view.last_seq, self.clock.now()), nudged).await;
            }
            self.hand_on_stuck(&thread, turn, &view, reason, said).await;
            return;
        }
        // The record's id of the turn. A row from before turns had ids has
        // none: its items are released here instead.
        let named = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn);
        // A turn that did more than reply after its nudge and is quiet
        // again is nudged again.
        if view.nudged_seq != turn || !still_quiet(&view) {
            self.transcripts.set(&thread, Meta::Nudged(turn));
            let at = view.last_seq;
            let message = TurnMessage {
                id: format!("{}{at}", nudge_prefix(&thread, turn)),
                from: from_of(&Actor::Hub, &thread, &self.config.nudge, self.outbox.speaks(&node).system_message),
                text: self.config.nudge.clone(),
                attachments: Vec::new(),
                // Told as the system's, summed up from its words: a nudge
                // set to other words is said as what they read as.
                mentions: Vec::new(), context: sender_message_context(&Actor::Hub, &thread, &self.config.nudge, None, None, &SenderNames::default(), SentWhen::default()),
                attachment_notes: None,
                files: Vec::new(),
                staged: Vec::new(),
                via: None,
                in_app: false,
                via_from: None,
                sender_name: None,
                attached: Some(false),
                silent: false,
            };
            let id = format!("nudge:{thread}:{turn}:{at}");
            self.transcripts.send_after(&node, &HubFrame::Steer(Steer { id, thread: thread.clone(), message, ephemeral: Some(true), only_running: false }));
            // Each nudge is its own command: one after progress the record
            // took since the last (which ends its quiet) must reach it, or
            // the turn could never be stuck. The record skips a nudge of a
            // turn it holds as nudged already.
            if let Some(named) = named {
                let nudged = Command::HubNudged(OnTurn { thread: thread.clone(), turn: named.clone(), reason: None });
                let _ = self.record.hub(format!("nudged:{thread}:{named}:{at}:{}", self.clock.now()), nudged).await;
            }
            return;
        }
        if view.stuck_seq == turn || self.deciding.get(&thread) == Some(&turn) {
            return;
        }
        // Stuck, or only slow? The decision model is asked, away from this
        // task. Only its verdict that the turn is stuck, with its reason,
        // hands the thread's work on; with none to ask, or no answer,
        // nothing is handed on and the member and Hive are told.
        self.deciding.insert(thread.clone(), turn);
        let state = serde_json::json!({
            "thread": thread,
            "quiet_for_ms": view.last_at.map(|at| self.clock.now().saturating_sub(at)),
            "last_line": view.last_line,
            "doing": view.live,
        });
        let decider = self.decider.clone();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let (stuck, decided) = match decider.decide(state, &[crate::decisions::ask::stuck()]).await {
                Ok(Some(decided)) => (stuck_reason(&decided), true),
                Ok(None) => (None, false),
                Err(why) => {
                    eprintln!("pill-hub: whether {thread} is stuck was not decided: {why}");
                    (None, false)
                }
            };
            let _ = tx.send(Msg::QuietDecided { thread, turn, stuck, decided });
        });
    }

    /// One test question of a decisions provider, away from this task, and
    /// a notice of how it went. The key is never in it.
    pub(super) fn check_decisions(&self, provider: String, model: Option<String>, seq: u64) {
        let decider = self.decider.clone();
        let record = self.record.clone();
        tokio::spawn(async move {
            let Some(checked) = decider.check(&provider, model.as_deref()).await else { return };
            let asked = match &model {
                Some(model) => format!("The decision model {model} at {provider}"),
                None => format!("The decisions provider {provider}"),
            };
            let text = match checked {
                Ok(decided) => format!("{asked} answered its test question in {} ms.", decided.ms),
                Err(why) => format!("{asked} did not answer its test question: {why}"),
            };
            let key = format!("decisions-check:{provider}:{seq}");
            let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project: None, thread: None, supersedes: Vec::new() });
            if let Err(err) = record.hub(format!("notice:{key}"), post).await {
                eprintln!("pill-hub: a notice could not be posted: {err}");
            }
        });
    }

    /// The stuck-or-slow answer for a quiet turn. A turn that moved or
    /// ended meanwhile is left be. One with a call of the hub's in flight
    /// now (begun while the model was asked; an MCP call from its harness
    /// or a shell call on the hub's socket,
    /// [`crate::tools::Tools::run_for_socket`]) waits on the hub, while it
    /// has been quiet under [`crate::tools::CALLING_MOST`] and its oldest
    /// call has been held under it: a verdict of stuck neither stops it nor
    /// releases its claims, and its nudge is let go, so once the call is
    /// done its quiet starts over with a nudge. Past that most, the verdict
    /// holds as for any other turn. One only slow is nudged again at its
    /// next quiet; one stuck has its claims released.
    pub(super) async fn on_quiet_decided(&mut self, thread: ThreadId, turn: u64, stuck: Option<String>, decided: bool) {
        if self.deciding.get(&thread) == Some(&turn) {
            self.deciding.remove(&thread);
        }
        let Some(view) = self.transcripts.view(&thread) else { return };
        if !view.turn_open || view.started_seq != turn || view.nudged_seq != turn || !still_quiet(&view) || view.stuck_seq == turn {
            return;
        }
        let quiet_under = view.last_at.is_none_or(|at| u64::try_from(self.clock.now().saturating_sub(at)).unwrap_or(0) < self.tools.calling_most_ms());
        if quiet_under && self.tools.calling(&thread, turn) {
            self.transcripts.set(&thread, Meta::Nudged(0));
            return;
        }
        let Some(reason) = stuck else {
            // Slow, or not decided: silence alone never hands work on. Not
            // decided, the hub notes it once for this quiet: an operational
            // notice under the thread's project for Hive and diagnostics,
            // never listed in the member's Inbox.
            self.transcripts.set(&thread, Meta::Nudged(0));
            if !decided {
                let key = format!("quiet-undecided:{thread}:{turn}");
                let row = self.thread(&thread).await;
                let (text, project) = quiet_undecided_notice(row.as_ref());
                let post = Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text, key: Some(key.clone()), project, thread: Some(thread.clone()), supersedes: Vec::new() });
                if let Err(err) = self.record.hub(format!("notice:{key}"), post).await {
                    eprintln!("pill-hub: a notice could not be posted: {err}");
                }
            }
            return;
        };
        let said = "stayed quiet after it was nudged.";
        self.hand_on_stuck(&thread, turn, &view, reason, Said { stopped: said, not_stopped: said }).await;
    }

    /// How many quiet times in a row, this one counted, the turn's nudge
    /// has waited on its node, never given to the harness, with no progress
    /// in the turn meanwhile. Progress is what the node counts as such
    /// (`since`, the quiet frame's last progress): a message the member or
    /// another thread sent, held behind the same action, is none. Zero when
    /// its node holds no nudge of this turn: one given, a turn that made
    /// progress or a node that holds nothing starts the count again.
    pub(super) fn nudge_held_quiets(&mut self, thread: &ThreadId, view: &ThreadView, since: Millis) -> u32 {
        let turn = view.started_seq;
        if !nudge_held(thread, view) {
            self.held_nudges.remove(thread);
            return 0;
        }
        let held = self.held_nudges.entry(thread.clone()).or_insert(HeldNudge { turn, since, quiets: 0 });
        if held.turn != turn || held.since != since {
            *held = HeldNudge { turn, since, quiets: 0 };
        }
        held.quiets += 1;
        held.quiets
    }

    /// A quiet turn is stuck, for `reason`: the record releases the claims
    /// of its thread and ends the turn, its node stops what still runs for
    /// it, and the member and Hive are told (`said`, after the thread's
    /// name, as the turn was stopped or not). Where the record does not
    /// take it (it saw the turn move, or refused), nothing is handed on and
    /// nobody is told: the turn is quiet again as before, so the next quiet
    /// nudges it and it can be found stuck again.
    pub(super) async fn hand_on_stuck(&mut self, thread: &ThreadId, turn: u64, view: &ThreadView, reason: String, said: Said<'_>) {
        let thread = thread.clone();
        let named = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn);
        self.transcripts.set(&thread, Meta::Stuck(turn));
        // Only a turn the record ended here is stopped on its node.
        let mut ended = false;
        let holder = thread.clone();
        let held = self
            .record
            .read(move |store| Ok(store.open_items_claimed_by(&holder)?.into_iter().map(|item| item.id).collect::<Vec<_>>()))
            .await
            .unwrap_or_default();
        match named {
            // The record releases the thread's claims and says why each
            // item is stuck. Where the record saw the turn move after its
            // nudge (a nudge from before the hub restarted), it is not
            // stuck: the next quiet nudges it again.
            Some(named) => {
                let on = OnTurn { thread: thread.clone(), turn: named.clone(), reason: Some(reason.clone()) };
                let stuck = self.record.hub(format!("stuck:{thread}:{named}"), Command::HubStuck(on)).await;
                if let Err(err) = &stuck {
                    if !matches!(err, Rejected::Conflict { .. }) {
                        eprintln!("pill-hub: thread {thread}'s stuck turn could not be handed on: {err}");
                    }
                    self.transcripts.set(&thread, Meta::Stuck(0));
                    self.transcripts.set(&thread, Meta::Nudged(0));
                    return;
                }
                // Skipped (the turn is no longer the thread's) or refused:
                // whatever runs there now is another turn's, not stopped.
                ended = matches!(&stuck, Ok(applied) if matches!(applied.output, Output::Done));
            }
            None => {
                for item in &held {
                    let release = Command::ItemRelease(ItemRelease {
                        item: item.clone(),
                        note: Some("its thread stayed quiet after it was nudged".into()),
                    });
                    let _ = self.record.hub(format!("stuck:{item}:{thread}:{turn}"), release).await;
                }
            }
        }
        // The record ended the stuck turn: its node stops what still runs
        // for it, so the hung process frees its place and the thread's
        // next message runs.
        if ended {
            // Its end, when the node sends it, is this turn's alone: a late
            // end of the stuck turn never ends the next one.
            self.transcripts.set(&thread, Meta::Cut(turn));
            self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Failed, error: Some(reason.clone()) });
            // Every end before the stuck turn is over with it (a held
            // turn's, run again and stuck): none ends the next turn.
            self.account_ends_upto(&thread, Some(turn));
            self.busy.remove(&thread);
            self.handed.remove(&thread);
            // What the stuck turn's node still says it runs opens nothing:
            // closed before the node is told, as every refusal is. Never an
            // Agent-Managed server that does not take its work.
            self.refuse_node_turn(&thread, Some(turn));
            if let Some(node) = view.runner().as_ref() {
                if !server_refuses(&self.record, &thread, node).await {
                    let id = format!("interrupt:{thread}:stuck:{turn}");
                    self.transcripts.send_after(node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
                }
            }
        }
        let label = thread_label(self.thread(&thread).await.as_ref());
        let said = if ended { said.stopped } else { said.not_stopped };
        let text = format!(
            "{label} {said} {} it held {} released.",
            match held.len() {
                0 => "It held no item, so nothing".to_owned(),
                1 => "The one item".to_owned(),
                n => format!("The {n} items"),
            },
            if held.len() == 1 { "was" } else { "were" }
        );
        self.notice(text, format!("stuck:{thread}:{turn}"), Some(&thread)).await;
    }

    /// The flags under which an end its node shows is, or is not, one the
    /// record was never told of ([`ends_untold`]): run again already from
    /// it after a passing provider fault (`resumed_from`), cut at it to run
    /// again on a fresh process (`cut_from`), or the turn not on its node
    /// yet (`unhanded`).
    pub(super) fn untold_flags(&self, row: &Thread, view: &ThreadView) -> (bool, bool, bool) {
        // Run again already from the end its node shows, after a passing
        // provider fault (B69), and the run again not begun there yet: that
        // end is not the running turn's, so it ends nothing.
        let resumed_from = !view.turn_open && view.ended_seq > 0 && view.resumed.is_some_and(|kept| kept.seq == view.ended_seq);
        // Cut at the end its node shows, to run again on a fresh process (a
        // sign-in refused, a cut under it), and the run again not begun
        // there yet: as above, that end ends nothing, and the turn is sent.
        let cut_from = !view.turn_open && view.ended_seq > 0 && self.cut_from.get(&row.id) == Some(&view.ended_seq);
        // Not on its node yet: it waits for a node or a lease,
        // or its carry-on was never handed. What its node shows
        // ended is then an earlier turn's, already accounted
        // for: one the hub cut (its node away, `settle`, stuck),
        // whose late end was kept and told nobody; one its
        // engine cut (`turn-cut:`); one held at a limit that
        // gave up (`held-waited:`); or one that failed for good
        // at a limit. It neither ends nor holds this turn. Each
        // of those is accounted for on disk too (`told_seq`):
        // an end at or before it is never acted on again, so a
        // turn handed and not begun on its node yet, or one
        // that waits after a restart emptied these maps, is
        // safe as well.
        let waits = self.lease_held.contains_key(&row.id) || self.signin_held.contains_key(&row.id) || self.waiting.contains_key(&row.id);
        // Never a turn its node began by itself ahead of that carry-on: its
        // end is the running turn's own ([`Runner::overtaken`]).
        let unhanded = waits || (self.again.contains_key(&row.id) && !self.again_handed(&row.id) && !self.overtaken(&row.id, row.turn.as_ref(), view));
        (resumed_from, cut_from, unhanded)
    }

    /// Whether the running thread's node shows an end the record was never
    /// told of that is the running turn's to settle: not open, past what
    /// was accounted for (`told_seq`), under none of [`Runner::untold_flags`],
    /// not the end a turn held at a limit runs again from, and not named as
    /// another turn's ([`mark_matches_turn`]).
    pub(super) fn untold_end(&self, row: &Thread, view: &ThreadView) -> bool {
        let (resumed_from, cut_from, unhanded) = self.untold_flags(row, view);
        let held_from = self.retrying.get(&row.id).is_some_and(|retried| !view.turn_open && view.ended_seq <= retried.seq);
        !cut_from && !held_from && ends_untold(view, resumed_from, unhanded) && mark_matches_turn(view.record_turn(view.ended_turn_id.as_ref()), row.turn.as_ref())
    }

    /// An untold end ([`Runner::untold_end`]) the record could not be told
    /// yet: said once per end (`thread`, `ended_seq`), never on every sweep
    /// that tries it again (Review 1 M3).
    pub(super) fn untold_not_told(&mut self, thread: &ThreadId, ended_seq: u64) {
        if self.untold_logged.insert(thread.clone(), ended_seq) != Some(ended_seq) {
            eprintln!("pill-hub: thread {thread}: its node ended its turn at piece {ended_seq} and the record could not be told yet; tried again on the next sweep");
        }
    }

    /// What the end its node wrote at `seq` says that a view keeps no word
    /// of ([`EndSaid`]), read from the stored piece: for an end the record
    /// was never told of ([`Runner::settle_untold_end`]). Unread, it says
    /// nothing: the message is kept, never lost.
    async fn end_said(&self, thread: &ThreadId, seq: u64) -> EndSaid {
        if seq == 0 {
            return EndSaid::default();
        }
        let (transcripts, id) = (self.transcripts.clone(), thread.clone());
        tokio::task::spawn_blocking(move || {
            let pieces = transcripts.read(&id, seq - 1, 1, false).unwrap_or_default();
            pieces.into_iter().filter(|piece| piece.seq == seq).find_map(|piece| match piece.turn {
                Some(TurnMark::Ended { grant, prompt_persisted, .. }) => Some(EndSaid { grant, prompt_persisted }),
                _ => None,
            })
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
    }

    /// An end its node wrote that the record was never told of
    /// ([`Runner::untold_end`]), put right as it would have been when told:
    /// held at a limit, run again after a passing fault, a crash, a
    /// gateway's refused sign-in or a cut, or else ended as its node says.
    /// The one path of `reconcile`, the stale sweep and the ghost watch
    /// (#26999), so a turn that ran to its end is never said to have never
    /// started. `node_back`: this look is its node's own, back and
    /// welcomed (`reconcile` for that node), so a cut's carry-on is handed
    /// at once. `true` once the thread is handled.
    pub(super) async fn settle_untold_end(&mut self, row: &Thread, view: &ThreadView, node_back: bool) -> bool {
        // The end of an earlier turn, sent again: nothing of this one's.
        let of = view.record_turn(view.ended_turn_id.as_ref());
        if !mark_matches_turn(of, row.turn.as_ref()) {
            return false;
        }
        // Nor of one its node began by itself before this one was handed.
        if self.untold_ahead(row, view) {
            let grant = self.end_said(&row.id, view.ended_seq).await.grant;
            self.report_untold_grant(&row.id, view, grant.as_ref());
            Box::pin(self.ahead_end(&row.id, view.ended_seq)).await;
            return true;
        }
        let (resumed_from, cut_from, unhanded) = self.untold_flags(row, view);
        // The end a turn held at a limit is run again from: its run again
        // has not begun yet, so that end ends nothing.
        if self.retrying.get(&row.id).is_some_and(|retried| !view.turn_open && view.ended_seq <= retried.seq) {
            return false;
        }
        // Its node said it failed at a limit, and the record was
        // never told (an end past `told_seq`): held from here,
        // as it would have been.
        // The message its harness never read, in hand or kept on
        // disk by the hub before a restart, goes with it as when
        // its end is told: into the hold or the run again, or back
        // to its queue where the turn failed for good, never lost.
        if !resumed_from && !cut_from && !unhanded && !view.turn_open && view.ended_seq > view.told_seq && view.outcome == Some(TurnOutcome::Failed) {
            let (error, stopped) = (view.error.as_deref(), view.ended_how == Some(wire::TurnEnd::Stopped));
            // Its harness wrote the prompt into its session before it failed
            // (the end its node wrote says so): the message is in that
            // session, so what was kept of it is let go and never held or
            // given back again, as when its end is told.
            let EndSaid { grant, prompt_persisted } = self.end_said(&row.id, view.ended_seq).await;
            // Its provider refused its key, or its lease lapsed on its node:
            // said before it is held or run again, as when its end is told.
            self.report_untold_grant(&row.id, view, grant.as_ref());
            let unanswered = if prompt_persisted {
                self.let_go_unread(&row.id);
                None
            } else {
                Box::pin(self.restore_unread(&row.id, view.ended_seq, error)).await;
                Box::pin(self.unanswered(&row.id, view.ended_seq, TurnOutcome::Failed, view.ended_how, error)).await
            };
            // A hub carry-on that failed before its harness wrote: what it
            // was handed is taken back before it is held, run again or
            // failed for good, as when its end is told (HM-15b R1). Never
            // with a message of its own to put back, nor when its harness
            // read it (`prompt_persisted`).
            Box::pin(self.carry_on_unwritten(&row.id, view.ended_seq, TurnOutcome::Failed, view.ended_how, error, unanswered.is_some() || prompt_persisted)).await;
            // An outage probe failing on it again is neither held
            // nor run again: the watch stops it again below.
            let probe_failed = !stopped && self.outage_probe_failed(&row.id, error);
            // One stopped runs again for nothing it hit on the way out.
            let runs_again = !stopped && !probe_failed;
            // Held no longer unless it is held again here, as when its end is
            // told: left, it would keep the message on disk from being taken
            // up again ([`Runner::restore_unread`]) should this end be
            // settled once more.
            let retried = self.retrying.remove(&row.id);
            if runs_again && error.is_some_and(retryable) && self.hold(&row.id, view.ended_seq, error.unwrap_or_default(), retried, None).await {
                if let Some(message) = &unanswered {
                    self.held_unread(&row.id, view.ended_seq, &message.id);
                }
                return true;
            }
            // A sign-in's run once more run again so (or picked
            // up again after a crash, or cut, below) stays that,
            // with its count, read before the run again
            // overwrites the record's last end: refused after,
            // it fails as when its end is told, unless that run
            // wrote first (B110, Review 1 P2-2).
            let was_again = signed_in_again_runs(self.signed_in_again.get(&row.id), row.turn.as_ref(), row.last_turn.as_ref());
            let runs = signin_runs_known(was_again, self.signin_runs.get(&row.id).copied(), row.last_turn.as_ref());
            // Refused a sign-in through Pill's own gateway while
            // the hub was away (its restart, most often): run
            // again from the same count kept on disk, as when
            // its end is told, never failed at once. First, as
            // there ([`Runner::take_mark`]): whatever passing words
            // come with it, it is the gateway's, and one past its
            // count is taken up as nothing else below.
            let gateway_auth = match unhandled_gateway_auth_end(view, row.turn.as_ref(), row.last_turn.as_ref()).filter(|_| runs_again) {
                Some(error) if self.thread_uses_gateway(&row.id, Some(row)).await => Some(error),
                _ => None,
            };
            if let Some(error) = gateway_auth {
                if self.resume_transient(&row.id, view.ended_seq, error, unanswered.as_ref(), ResumeKind::GatewayAuth).await {
                    if was_again {
                        self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                    }
                    return true;
                }
            }
            let other_fault = gateway_auth.is_none() && runs_again;
            // Failed on a passing provider fault, and the record
            // never told (B69): run again as it would have been,
            // from the count kept on disk, so a restart gives it
            // no fresh budget. Only an end of the turn running
            // now: its message was the last one handed, and the
            // record does not hold this very failure as its last
            // turn's end already.
            if let Some(error) = unhandled_transient_end(view, row.turn.as_ref(), row.last_turn.as_ref()).filter(|_| other_fault) {
                if self.resume_transient(&row.id, view.ended_seq, error, unanswered.as_ref(), ResumeKind::of(error)).await {
                    if was_again {
                        self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                    }
                    return true;
                }
            }
            // A file or image its model's provider could not
            // decode, on Antigravity, while the hub was away: run
            // again at once on the fresh session its engine
            // started, from the same count kept on disk, as when
            // its end is told. Never on any other harness.
            if let Some(error) = unhandled_file_decode_end(view, row.turn.as_ref(), row.last_turn.as_ref()).filter(|_| other_fault) {
                if file_decode_runs_again(row.harness.as_deref(), self.config.harness.as_deref(), error) && self.resume_transient(&row.id, view.ended_seq, error, unanswered.as_ref(), ResumeKind::FileDecode).await {
                    if was_again {
                        self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                    }
                    return true;
                }
            }
            // A reply its model's content safety filters blocked,
            // on Antigravity, while the hub was away: run again
            // once, as when its end is told.
            if let Some(error) = unhandled_content_blocked_end(view, row.turn.as_ref(), row.last_turn.as_ref()).filter(|_| other_fault) {
                if let Some(kind) = antigravity_runs_again(row.harness.as_deref(), self.config.harness.as_deref(), error) {
                    if self.resume_transient(&row.id, view.ended_seq, error, unanswered.as_ref(), kind).await {
                        if was_again {
                            self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                        }
                        return true;
                    }
                }
            }
            // Its harness crashed under it while the hub was
            // away (HC-R2 C4): picked up again as it would have
            // been, from the crash count kept on disk.
            if let Some(error) = unhandled_crash_end(view, row.turn.as_ref(), row.last_turn.as_ref()).filter(|_| other_fault) {
                if self.resume_crash(&row.id, view.ended_seq, error, unanswered.as_ref()).await {
                    if was_again {
                        self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                    }
                    return true;
                }
            }
            // Failed for good: its message waits at the head of
            // the queue again, before its turn ends below.
            if let Some(message) = unanswered {
                Box::pin(self.put_back_unanswered(&row.id, view.ended_seq, &message, view.ended_how, error)).await;
            }
        }
        // Cut under it while the hub was away (HC-R2 C6: its
        // engine or node restarted with the hub, say), nobody
        // having stopped it: taken up again, never ended as
        // interrupted, unless its boots with no progress are
        // spent.
        if !cut_from && !unhanded && ends_untold(view, resumed_from, unhanded) && unhandled_cut_end(view, row.turn.as_ref()) && !self.is_user_stopped(&row.id, row.turn.as_ref()) {
            let progress = self.progress_since(&row.id, view.started_seq, view.ended_seq, view.error.as_deref()).await;
            // A sign-in's run once more so cut stays that, with
            // its count (B110 Review 1 P2-2).
            let was_again = signed_in_again_runs(self.signed_in_again.get(&row.id), row.turn.as_ref(), row.last_turn.as_ref());
            let runs = signin_runs_known(was_again, self.signin_runs.get(&row.id).copied(), row.last_turn.as_ref());
            // Cut before its harness wrote: what the turn was handed (a
            // hub carry-on's, or its queued message's) is taken back before
            // it is carried on or its boots are spent, as when its end is
            // told, so its carry-on is told it again (HM-15b R1, R2).
            Box::pin(self.in_flight_unwritten_cut(&row.id, view.ended_seq, view.error.as_deref())).await;
            Box::pin(self.carry_on_unwritten(&row.id, view.ended_seq, view.outcome.unwrap_or(TurnOutcome::Interrupted), view.ended_how, view.error.as_deref(), false)).await;
            match self.count_crash(&row.id, view.ended_seq, progress, false).await {
                CrashStep::Resume(_) => {
                    if self.cut(&row.id, view.ended_seq, view.error.clone()).await {
                        eprintln!("pill-hub: thread {}'s turn was cut under it, its end never told (read by a reconcile); picking it up again", row.id);
                        // Carried before the carry-on is
                        // handed: a dispatch that ends the turn
                        // at once clears the guard with it,
                        // never left pinned to a later turn.
                        if was_again {
                            self.sign_in_again_carried(&row.id, row.turn.clone(), runs).await;
                        }
                        // Its node is back (this look is its
                        // own) or connected: the carry-on is
                        // handed now. Its end, read here first,
                        // is never told again to hand it (Track
                        // C: a cut its node sends as it is
                        // welcomed). With its node away it waits
                        // for that node's own look.
                        if node_back || view.runner().is_some_and(|runner| self.outbox.connected(&runner)) {
                            self.dispatch(&row.id, None, false).await;
                        }
                        return true;
                    }
                }
                CrashStep::Spent(spent) => self.tell_crash_spent(&row.id, view.ended_seq, view.error.as_deref().unwrap_or("its node went down under it again and again"), spent).await,
            }
        }
        if !cut_from && ends_untold(view, resumed_from, unhanded) {
            // Never told: the turn ends now, and its marks, if
            // they are still on their way here, are of a turn
            // that is over. An end accounted for already is
            // never told again, so nothing of the running
            // turn's (its tags, its channel, a stop asked) is
            // cleared by it: a turn that never began is the
            // watch's below.
            let how = view.outcome.map(how_of).unwrap_or(HowEnded::Completed);
            let id = format!("turn-ended:{}:{}", row.id, view.ended_seq);
            // Read before the end forgets a stop asked of it.
            let watch_error = view.error.clone().filter(|error| how == HowEnded::Failed && view.ended_how != Some(wire::TurnEnd::Stopped) && stop_kind_of(error).is_some() && !stop_asked_for(self.stop_asked.get(&row.id), row.turn.as_ref()));
            // As when its end is told: a pickup it overtook goes or stays.
            if !sent_for_turn(&view.sent, row.turn.as_ref()) {
                Box::pin(self.overtaking_turn_ended(&row.id, row.turn.as_ref(), view.started_seq, view.ended_seq, how == HowEnded::Completed)).await;
            }
            if self.end_turn_of_upto(&row.id, of.cloned(), id, how, view.error.clone(), Some(view.ended_seq)).await {
                self.settled.insert(row.id.clone(), view.ended_seq);
                // Failed for good at a limit or by an outage (its
                // hold over while the hub was away, say): its
                // harness's watch resumes it, as it would have.
                if let Some(error) = watch_error {
                    self.watch_stopped(&row.id, view.ended_seq, &error, false, None).await;
                }
                return true;
            }
        }
        false
    }

    /// As the hub starts, once nodes may dial in (`Msg::NodesListening`),
    /// a node or sandbox link that runs a turn running in the record and is
    /// not connected is away from now, and looked at once it has been away
    /// as long as it may ([`Runner::on_away`]), as if it had gone then.
    /// Only `Msg::NodeDown` set a node away before: one already gone when
    /// the hub restarted, and never back, held its threads' turns running,
    /// and their place's rooms, for good (none of the ghost watches looks at
    /// a turn whose node is not connected). One back meanwhile is no longer
    /// away (`Msg::NodeUp`), and its check does nothing ([`settle_away`]).
    /// One back before is connected, or away from a going of its own, and
    /// is left be ([`gone_at_start`]).
    pub(super) async fn away_at_start(&mut self) {
        let Ok(running) = self.record.read_fast(|store| store.running_threads()).await else { return };
        let runners: Vec<NodeId> = running.iter().filter(|row| row.state == ThreadState::Running).filter_map(|row| self.transcripts.view(&row.id).and_then(|view| view.runner())).collect();
        let gone = gone_at_start(runners, |node| self.outbox.connected(node), &self.away);
        if gone.is_empty() {
            return;
        }
        let at = self.clock.now();
        let wait = Duration::from_millis(self.config.node_away_ms);
        eprintln!("pill-hub: {} node(s) with turns running in the record not yet back as the hub starts: given {} s to come back", gone.len(), self.config.node_away_ms / 1000);
        for node in gone {
            self.away.insert(node.clone(), at);
            self.later(wait, Msg::AwayCheck { node, since: at });
        }
    }

    // -------------------------------------------------------------- reconcile

    /// Puts back to rest (`sweep_rested`) each thread whose wait for a turn
    /// was cancelled before the hub stopped, with nothing new for it since
    /// ([`rests_since_cancel`]): as the hub starts, before anything is
    /// watched for its limit or reconciled, so neither of those nor its
    /// node's return starts what someone took out of the queue. Where the
    /// record does not answer, none is: each is looked at as any other.
    pub(super) async fn rebuild_rests(&mut self) {
        let read = self.record.read(rests_of).await;
        match read {
            Ok(resting) => self.sweep_rested.extend(resting.into_iter().map(|thread| (thread, false))),
            Err(why) => eprintln!("pill-hub: the threads whose wait was cancelled were not read as the hub started: {why}"),
        }
    }

    /// Looks at every thread, or at one node's, and puts right whatever the
    /// record and the nodes disagree on: an end the record was never told
    /// of, a turn the record started that was never sent, a message that
    /// waits with no turn asked for. Every one looked at in one go: only as
    /// the hub starts, before the loop takes any message; every later look
    /// is asked of the loop ([`Runner::request_reconcile`]) and taken a slice
    /// at a time. So is a second look at those left to a write the runner
    /// has not heard of yet ([`ReconcileWork::leave`]), once the loop runs.
    pub(super) async fn reconcile(&mut self, node: Option<NodeId>) {
        // Never from inside a batch of events: its frames and ours under it
        // pass a worker's stack in a debug build (#25070). The loop runs it
        // once the batch is done ([`super::AfterBatch::Reconcile`]).
        debug_assert!(!super::in_event_batch(), "reconcile polled inside a batch of events: return AfterBatch::Reconcile and let the loop run it");
        let Some(rows) = self.reconcile_rows().await else { return };
        let scope = ReconcileScope::of(node, None);
        let mut left = None;
        for row in rows {
            let id = row.id.clone();
            let view = self.transcripts.view(&id).unwrap_or_default();
            let Some(own) = self.reconcile_look(&scope, &view) else { continue };
            if let Some(read_at) = self.reconcile_thread_on_heap(row, view, own, self.seen_rev).await {
                left = Some(self.reconcile_under_way());
                if let Some(work) = self.chunked.reconcile.as_mut() {
                    work.leave(id, scope.clone(), read_at);
                }
            }
        }
        // One step for all of them, behind one barrier.
        if let Some(generation) = left {
            self.reconcile_handed_back(generation, None);
        }
    }

    /// The candidates of a reconcile, in the order it looks at them: only
    /// the threads something could be wrong with (a turn running in the
    /// record, a message waiting, or a turn open on a node), each read
    /// through its own index (state, queue) or by its key, never every
    /// thread; one in more than one is looked at once, in the order of its
    /// id as the whole table's read gave it. None where the record did not
    /// answer.
    async fn reconcile_rows(&self) -> Option<Vec<Thread>> {
        let open = self.transcripts.open_turns();
        self.record
            .read(move |store| {
                let mut rows = std::collections::BTreeMap::new();
                for row in store.running_threads()?.into_iter().chain(store.threads_with_queued()?) {
                    rows.entry(row.id.clone()).or_insert(row);
                }
                let mut open: Vec<ThreadId> = open.into_iter().filter(|id| !rows.contains_key(id)).collect();
                open.sort();
                for id in open {
                    if let Some(row) = store.find::<Thread>(id.as_str())? {
                        rows.insert(id, row);
                    }
                }
                Ok(rows.into_values().collect::<Vec<_>>())
            })
            .await
            .ok()
    }

    /// [`Runner::reconcile_rows`]' candidates by id alone, in the same
    /// order, for a reconcile taken a slice at a time: each is read fresh,
    /// by its key, as it is reached, so no row is parsed here (the record's
    /// id-only reads through the same indexes, an open turn's thread kept
    /// only where the record still holds it). None where the record did
    /// not answer.
    async fn reconcile_ids(&self) -> Option<Vec<ThreadId>> {
        let open = self.transcripts.open_turns();
        self.record
            .read(move |store| {
                let mut ids: std::collections::BTreeSet<ThreadId> = store.running_thread_ids()?.into_iter().chain(store.queued_thread_ids()?).collect();
                let open: Vec<ThreadId> = open.into_iter().filter(|id| !ids.contains(id)).collect();
                ids.extend(store.thread_ids_present(&open)?);
                Ok(ids.into_iter().collect::<Vec<_>>())
            })
            .await
            .ok()
    }

    /// Whether a reconcile of `scope` looks at a thread its node shows as
    /// `view` ([`reconcile_look`]), against the connections its nodes have now.
    fn reconcile_look(&self, scope: &ReconcileScope, view: &ThreadView) -> Option<bool> {
        reconcile_look(scope, view.runner().as_ref(), |node| self.outbox.connection(node))
    }

    /// Whether `row`'s project keeps a turn from being asked for it
    /// (`SqliteStore::project_shut`). A record that does not answer keeps
    /// nothing back: what is asked for is still the record's to refuse.
    pub(super) async fn project_shut(&self, row: &Thread) -> bool {
        if row.project.is_none() {
            return false;
        }
        let row = row.clone();
        Box::pin(self.record.read_fast(move |store| store.project_shut(&row))).await.unwrap_or(false)
    }

    /// `project` was archived, at `at`: its threads run no turn again, so
    /// nothing the runner holds for one of theirs waits any more, as when
    /// each is archived itself (`EventKind::ThreadArchived`): a refusal, an
    /// admission to ask for again, a carry-on, a watch for capacity, what
    /// was kept for its node, what it asked and nobody will answer it. A
    /// cloud sandbox of its own goes too, its commits checkpointed first,
    /// unless it is in use
    /// ([`crate::sandbox_links::SandboxLinks::teardown_unless_used`]).
    ///
    /// Two things differ. One still running (a setup discussion's first
    /// turn, asked to stop) keeps what its end needs, its stop among what
    /// is kept for its node. And background work goes on, as its jobs do:
    /// whether a thread holds some stays as the record has it, a word that
    /// it ended told now where it waited for a turn's start.
    pub(super) async fn forget_archived_project(&mut self, project: &pill_proto::ProjectId, at: Millis) {
        let of = project.clone();
        let theirs = match self.record.read(move |store| store.open_threads_of(&of)).await {
            Ok(rows) => rows.into_iter().map(|row| (row.id, row.state == ThreadState::Running)).collect::<Vec<_>>(),
            Err(why) => {
                eprintln!("pill-hub: the threads of archived project {project} were not read to let go of what waits for them: {why}");
                return;
            }
        };
        for (thread, running) in theirs {
            self.watch_forget(&thread, "its project was archived");
            self.want_held.remove(&thread);
            self.unrefuse(&thread);
            self.setups_held.remove(&thread);
            self.gathering.remove(&thread);
            self.swept_idle.remove(&thread);
            if !running {
                self.stale_work.forget(&thread);
                self.stale.forget(&thread);
                self.forget_check_in(&thread);
                self.tools.peer_waits().turn_ended(&thread, None);
                self.tools.ops().turn_ended(&thread, None);
                self.tools.peer_entries().asker_gone(&thread, at);
                self.tools.consults().thread_gone(&thread);
                self.retrying.remove(&thread);
                self.carry_on_flight.remove(&thread);
                self.fresh_sent.remove(&thread);
                if self.holds_work_clear_deferred.remove(&thread).is_some() {
                    Box::pin(self.tell_holds_work(&thread, false, false, &format!("project-archived:{at}"))).await;
                }
                Box::pin(self.discard_kept_archived(&thread)).await;
                self.sandbox_gone_unless_used(&thread);
            }
            // Last: what was kept may have been folded into it.
            if let Some(gone) = self.again.remove(&thread) {
                self.clear_steered(&thread, &gone.id);
            }
        }
    }

    /// [`Runner::reconcile_thread`], on the heap, made here rather than in
    /// the frame that awaits it: an unoptimised build gives every frame that
    /// builds a future room for all of it (#25070).
    fn reconcile_thread_on_heap(&mut self, row: Thread, view: ThreadView, own: bool, heard: pill_proto::Revision) -> OnHeap<'_, Option<pill_proto::Revision>> {
        Box::pin(self.reconcile_thread(row, view, own, heard))
    }

    /// One thread of a reconcile, as its row and its node's view were read
    /// for it: `own`, a look of its own node's, back and welcomed
    /// ([`reconcile_look`]). `heard`: the newest revision whose events were
    /// taken in, for this thread. An idle one written after it holds a
    /// change the runner has not heard of yet (brought back from the
    /// archive, taken out of the queue, stopped), so whether it rests on
    /// purpose is not known: nothing is asked for, and the revision it was
    /// read at is returned, for it to be looked at again once that is heard
    /// ([`ReconcileWork::leave`]).
    async fn reconcile_thread(&mut self, row: Thread, view: ThreadView, own: bool, heard: pill_proto::Revision) -> Option<pill_proto::Revision> {
        // Before anything of it is taken up: looked at again, it is whole.
        if !view.turn_open && row.rev > heard && matches!(row.state, ThreadState::Warm | ThreadState::Asleep | ThreadState::Parked) {
            return Some(row.rev);
        }
        let mut view = self.past_lost_compaction(&row.id, view);
        // A compaction of the hub's own said to be held by an Agent-Managed
        // server its thread left (the hub stopped before it let go of one)
        // is never held again: nothing of it is heard any more.
        if sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) && self.leave_refusing_server(&row.id).await {
            view = self.transcripts.view(&row.id).unwrap_or_default();
        }
        // Its start seen is of a turn over for the record.
        if row.state != ThreadState::Running {
            self.started_turn.remove(&row.id);
        }
        // A pickup a turn of its node's own overtook, lost from memory with
        // a restart: held again before anything here cuts, ends or starts a
        // turn of the thread's. One whose next turn waits already is left to
        // its node's return ([`Runner::recover_pending`]).
        let recalled = (turn_unsettled(&view) || matches!(row.state, ThreadState::Warm | ThreadState::Asleep)) && self.recall_overtaken(&row, &view);
        // A turn the node shows that the record never heard of.
        if view.turn_open && !matches!(row.state, ThreadState::Running | ThreadState::Archived) {
            // A standalone compaction of the hub's own it still runs (the
            // hub restarted, or its node's connection was lost and back):
            // held again standalone, and its start is the compaction's,
            // never a turn its node began asked of the record. Its node not
            // back yet, nothing is done: its own look decides.
            if standalone_compaction_sent(&view.sent, &row).is_some() && !self.adopt_compaction(&row.id, &row) {
                return None;
            }
            // As its node wrote it: one that names a turn is let in, or not,
            // here as when it is told.
            let turn_id = self.started_turn_id(&row.id, view.started_seq).await;
            self.on_mark(row.id.clone(), view.started_seq, TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id }).await;
            return None;
        }
        match row.state {
            // Held after a limit: it is run again when it is due.
            ThreadState::Running if self.retrying.get(&row.id).is_some_and(|r| r.held) => {}
            // Its turn's end is being probed (#26999): the end, and any
            // mark behind it, reach `on_mark` within the probe's
            // deadline, so nothing is settled, watched or sent for it
            // meanwhile; the stale sweep looks at it again after.
            ThreadState::Running if self.delegation_probing(&row.id) => {
                eprintln!("pill-hub: thread {}: its turn's end is being probed; the reconcile leaves it be", row.id);
            }
            ThreadState::Running => {
                // A compaction of the hub's own handed for this turn
                // (held, or on disk only after a restart): what its
                // node shows is the compaction's, never this turn's end.
                if Box::pin(self.reconcile_compaction(&row, &view, own)).await {
                    return None;
                }
                // Open on a sandbox's link, and the record does not know
                // where (its start was taken before the record could say,
                // by a hub since restarted): told now, as its start would.
                if view.turn_open && turn_unplaced(&row) {
                    if let Err(why) = Box::pin(self.note_begun_on_link(&row.id)).await {
                        Box::pin(self.refused_on_link(&row, view.started_seq, why)).await;
                        return None;
                    }
                }
                // Its carry-on kept on disk and lost from memory with a
                // restart (HC-R2 C6, a drain that took its node's cut
                // in), never handed: held again, and handed below. Only
                // once its node is back and welcomed (this reconcile is
                // its own), so the frame says what that node reads.
                // Its claims settled meanwhile: its turn ended there.
                if own && self.restore_held(&row, &view, false).await == Pickup::Fenced {
                    return None;
                }
                // Run again after a limit, and its node shows nothing
                // newer than the end it was held from: the turn has not
                // begun there yet, so it is sent, not ended.
                let retried = self.retrying.get(&row.id).cloned();
                if retried.as_ref().is_some_and(|r| !view.turn_open && view.ended_seq <= r.seq) {
                    // Its run again taken by its node already, and its
                    // watch let go while the node was away: watched
                    // again, so it never holds its room for good.
                    self.watch_taken(&row, &view);
                    self.dispatch(&row.id, None, false).await;
                    return None;
                }
                // Run again already from the end its node shows, after
                // a passing provider fault (B69), and the run again not
                // begun there yet: that end is not the running turn's,
                // so it ends nothing, and the turn is sent. A hub
                // restarted since lost the carry-on it held in memory:
                // told to carry on again, unless a message of its own
                // (put back when its harness never read it) waits
                // first. Under the same id as before, so the same frame:
                // a node that took it already does it once.
                let resumed_from = !view.turn_open && view.ended_seq > 0 && view.resumed.is_some_and(|kept| kept.seq == view.ended_seq);
                if resumed_from && !self.again.contains_key(&row.id) && row.queued.is_empty() {
                    // Told to carry on and nothing else: whatever an
                    // earlier carry-on under this id held is not in it.
                    self.clear_steered(&row.id, &format!("{AGAIN}{}", view.ended_seq));
                    // Taken up after a crash or a cut (HC-R2), it is
                    // told to pick up as it was.
                    let kept_kind = view.resumed.and_then(|kept| kept.kind);
                    let crashed = reconcile_carry_on_is_crash(view.outcome, kept_kind, view.error.as_deref());
                    let kind = reconcile_resume_kind(kept_kind, view.error.as_deref());
                    // Kept on disk for this turn ([`Runner::hold_pickup`]):
                    // it says what followed its prompt there, a claim
                    // taken since with it, as theirs whose words were
                    // folded in, and is checked by the claims it was
                    // bound to before it is handed, as it was to be
                    // before the restart. One handed already is not: its
                    // node may run it, so it is told, never fenced
                    // ([`Runner::restore_held`]). Its prompt is still told
                    // by the kind kept, never by the words kept.
                    let held = view.pending_recovery.as_deref().filter(|pending| pending.held && pending.seq == view.ended_seq && row.turn.as_ref().is_some_and(|turn| turn.as_str() == pending.turn));
                    if let Some(by) = held.and_then(|pending| pending.by.as_ref()) {
                        self.mark_steered(&row.id, &format!("{AGAIN}{}", view.ended_seq), true, Folded::of([&Actor::Hub, by]));
                    }
                    if let Some(pending) = held {
                        self.note_turn_words(&row.id, &format!("{AGAIN}{}", view.ended_seq), pending.turn_words.clone());
                    }
                    let handed_before = sent_parts(&view.sent).1 == format!("{AGAIN}{}", view.ended_seq);
                    if let Some(claims) = held.filter(|pending| !handed_before && pickup_fenceable(pending)).and_then(|pending| pending.claims.clone()) {
                        self.resume_epochs.entry(row.id.clone()).or_insert(crate::limit_watch::ResumeEpoch { seq: view.ended_seq, turn: None, claims, carry_on: false });
                    }
                    let words = if crashed { self.config.carry_on.as_str() } else { run_again_words(kind, &self.config) };
                    let text = match held.and_then(|pending| pending.text.as_deref()) {
                        Some(kept) => led_by(words, kept, &self.carry_ons()),
                        None => words.to_owned(),
                    };
                    let message = QueuedMessage { id: format!("{AGAIN}{}", view.ended_seq), text, by: Actor::Hub, at: self.clock.now(), via: None, via_id: None, via_from: None, via_group: None, via_event: Default::default(), attachments: Vec::new(), mentions: Vec::new(), via_reply_to: None, via_reply_to_text: None, via_parts: Vec::new(), from_routine: None, via_unproven: false, via_from_name: None, job_ended: Vec::new(), execution_target: None, directed_by: None, local_key: false, attached: Some(false), opened_file: false, coalesced_ids: Vec::new(), coalesced_from: Vec::new(), sender_hold: None, in_transcript: false };
                    self.again.insert(row.id.clone(), message);
                }
                // An end its node wrote that the record was never told
                // of: held, run again, picked up or ended as it would
                // have been ([`Runner::settle_untold_end`]).
                let waits = self.lease_held.contains_key(&row.id) || self.signin_held.contains_key(&row.id) || self.waiting.contains_key(&row.id) || self.resume_after.contains_key(&row.id);
                if self.settle_untold_end(&row, &view, own).await {
                    return None;
                }
                // Its message was taken by its node (it is no longer
                // first in the queue) and no turn shows open there: the
                // turn is watched, and ended if it never begins. What a
                // hub that restarted finds stuck so is put right too.
                // Only a message handed for this very turn: one kept from
                // an earlier turn says nothing of a turn that waits for
                // a lease or a node and was never handed.
                // Watched from what is left of the ghost-turn wait
                // since the turn began or last moved, never under a
                // floor for a slow start: a hub restarted meanwhile
                // never starts a whole wait over. Only once its node
                // is connected: at a hub's start, when its node is back.
                let taken = self.watch_taken(&row, &view);
                let unwatched = !taken && !view.turn_open && !waits && !self.again.contains_key(&row.id) && !self.handed_over.contains_key(&row.id);
                let turn = row.turn.as_ref().map(|turn| turn.to_string());
                if unwatched && self.orphaned_by_cut(&row, &view) {
                    // Its last turn was cut (its node came back
                    // without it) and the carry-on that was to run next
                    // is gone with a restart: no message kept as taken,
                    // nothing in its queue, nothing waiting. Looked at
                    // again after a short grace: taken up again then
                    // with a fresh carry-on (HC-R2 C6, [`Runner::on_ghost_check`]),
                    // or, stopped or its boots with no progress spent,
                    // ended.
                    let id = row.id.clone();
                    self.watch_handed_over_in(&id, turn, format!("{STALE}{id}"), overdue_ghost_grace_ms(self.config.ghost_turn_ms));
                } else if unwatched && self.stale_running(&row, &view) {
                    // Running in the record with nothing to show for
                    // it anywhere: no message kept as taken, no turn
                    // open or live on its node, nothing waiting, and
                    // silent past the ghost-turn wait. Watched like a
                    // message taken and never run, so it ends rather
                    // than hold its room for good.
                    let id = row.id.clone();
                    let wait = self.ghost_wait_of(&row);
                    self.watch_handed_over_in(&id, turn, format!("{STALE}{id}"), wait);
                }
                self.dispatch(&row.id, None, false).await;
            }
            // A thread put to rest on purpose (taken out of the queue,
            // brought back from the archive: `sweep_rested`) stays at rest
            // as its node comes back (N4), as it does through the stale
            // sweep: only something new queued for it, or a turn of its
            // own, ends the rest. Nor is one asked for whose project is
            // archived, or stopped and does not keep it: stopping took its
            // place in the queue on purpose, and asked for again it would
            // stand there for whatever lifts the hold next.
            ThreadState::Warm | ThreadState::Asleep | ThreadState::Parked => {
                if recalled && Box::pin(self.fence_recalled(&row, &view)).await {
                    return None;
                }
                if (recalled || !row.queued.is_empty()) && !self.sweep_rested.contains_key(&row.id) && !self.project_shut(&row).await {
                    // Asked for only as it was read (N1), save a pickup held
                    // again just now, which a second look would not find.
                    let seen = (!recalled).then_some(row.rev);
                    #[cfg(test)]
                    ask_gate::pass(&row.id).await;
                    // One a rewind holds waits on no write: it is asked for
                    // as the rewind lets go ([`Msg::RewindEnded`]). Left to
                    // one, it would be looked at over and over until then.
                    if Box::pin(self.want_as_read(&row.id, seen)).await && !crate::rewinds::holds(&row.id) {
                        return Some(row.rev);
                    }
                } else if !row.queued.is_empty() && !crate::rewinds::holds(&row.id) {
                    // At rest, no turn is asked for; but words a stop kept
                    // that the record would not queue (its place in the
                    // queue given up as it was stopped, or brought back
                    // from the archive) are queued on their own now, held
                    // still, as they are for one not at rest.
                    Box::pin(self.kept_hold(&row.id, &row)).await;
                }
            }
            // Waiting in the queue after a turn its node began, now over:
            // the queue is weighed again for it, once per such turn (a hub
            // restarted since keeps no refusal for its end to let go of).
            // A refusal the runner holds is left to its end or its node's
            // word ([`Runner::refused_turn_ended`]): an end written, its mark
            // not yet taken, is never met by a turn let in here first. One
            // whose end was taken before it could be weighed on (`end_seen`)
            // is weighed here, as its own node's look, once it can be.
            ThreadState::Queued => {
                let (node_seq, holds_all, unwritten) = self.given_by_node(&row.id, &view);
                let over = match self.refused_begun.get(&row.id) {
                    Some(refused) => refused_turn_over_on_reconcile(refused, &view, own, node_seq, holds_all, unwritten).then_some(refused.started),
                    None => reweighs_on_reconcile(&row, &view, own, holds_all, unwritten).then_some(view.started_seq),
                };
                if let Some(started) = over {
                    Box::pin(self.reweigh_after_refusal(&row.id, started)).await;
                }
            }
            ThreadState::Archived => {}
        }
        None
    }
}

/// For tests alone: holds a reconcile between its read of a thread and its
/// ask for that thread's turn, once, until let go.
#[cfg(test)]
pub(super) mod ask_gate {
    use std::sync::Mutex;

    use pill_proto::ThreadId;
    use tokio::sync::oneshot;

    type Gate = (ThreadId, oneshot::Sender<()>, oneshot::Receiver<()>);

    static GATES: Mutex<Vec<Gate>> = Mutex::new(Vec::new());

    /// Holds the next ask for `thread`: told once it is reached, and let go
    /// by the sender.
    pub(crate) fn hold(thread: &ThreadId) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached, wait) = oneshot::channel();
        let (release, held) = oneshot::channel();
        GATES.lock().unwrap().push((thread.clone(), reached, held));
        (wait, release)
    }

    fn take(thread: &ThreadId) -> Option<Gate> {
        let mut gates = GATES.lock().unwrap();
        let at = gates.iter().position(|(held, _, _)| held == thread)?;
        Some(gates.remove(at))
    }

    pub(super) async fn pass(thread: &ThreadId) {
        if let Some((_, reached, held)) = take(thread) {
            let _ = reached.send(());
            let _ = held.await;
        }
    }
}

// ============================================================ chunked work

/// Most threads one step of a reconcile taken a slice at a time looks at
/// ([`Runner::reconcile_step`]).
pub(crate) const RECONCILE_STEP_MAX: usize = 8;

/// Most threads one step of the stale sweep looks at
/// ([`Runner::stale_sweep_step`]).
pub(crate) const SWEEP_STEP_MAX: usize = 16;

/// How long one step of chunked work may hold the loop before it hands it
/// back, once it has looked at one thread at least (so it always moves).
pub(crate) const STEP_BUDGET: Duration = Duration::from_millis(50);

/// How long a step whose rows the record could not read waits before it
/// tries them again.
pub(crate) const READ_RETRY: Duration = Duration::from_millis(50);

/// How many reads in a row the record may fail a pass of chunked work
/// before the pass is given up (the stale sweep's next is armed as ever,
/// a reconcile's `NodeUp` tails still run). Every failure counts the same:
/// for a read, `RecordError::Stopped` is a reply dropped (a snapshot that
/// could not begin, a reader that panicked), never the hub stopping, which
/// aborts the runner before its record goes.
pub(crate) const READ_ERRORS_MOST: u8 = 3;

/// Whom a reconcile looks at: every thread (`all`: a batch of events that
/// lifted refusals), and the threads of nodes back (`nodes`), each with the
/// connection it was welcomed on (`None`: as it is now, the hub's start).
/// Two asked while one is under way are one: the wider of each, the newer
/// connection of a node.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReconcileScope {
    pub all: bool,
    pub nodes: std::collections::BTreeMap<NodeId, Option<u64>>,
}

impl ReconcileScope {
    /// Every thread (`None`), or one node's, on `conn`.
    pub(crate) fn of(node: Option<NodeId>, conn: Option<u64>) -> ReconcileScope {
        match node {
            None => ReconcileScope { all: true, nodes: Default::default() },
            Some(node) => ReconcileScope { all: false, nodes: [(node, conn)].into_iter().collect() },
        }
    }

    /// Takes in `other`'s too: never narrower than either. A node's
    /// connection only ever moves on, never back: of two, the newer (a
    /// node's connections are numbered as they come); a connection named
    /// over none held to (`None`: as it is now).
    pub(crate) fn merge(&mut self, other: &ReconcileScope) {
        self.all |= other.all;
        for (node, conn) in &other.nodes {
            let held = self.nodes.entry(node.clone()).or_insert(*conn);
            *held = (*held).max(*conn);
        }
    }
}

/// Whether a reconcile of `scope` looks at a thread its node shows on
/// `runner`, and how: `Some(true)`, as its own node's look (a node of the
/// scope, still on the connection it was welcomed on; or, with nodes in the
/// scope, a thread on none, as [`Runner::reconcile`] of one node always
/// looked at those); `Some(false)`, as every thread's; `None`, not at all.
/// A node of the scope now on a newer connection is its own `NodeUp`'s to
/// look at once that has settled it (never before its `settle` and
/// `send_kept`); one gone since (`connection` none) is looked at as it was
/// welcomed, as a `NodeUp` taken after its node went always was.
pub(crate) fn reconcile_look(scope: &ReconcileScope, runner: Option<&NodeId>, connection: impl Fn(&NodeId) -> Option<u64>) -> Option<bool> {
    let own = match runner {
        None => !scope.nodes.is_empty(),
        Some(runner) => scope.nodes.get(runner).is_some_and(|conn| conn.is_none_or(|conn| connection(runner).is_none_or(|now| now == conn))),
    };
    if own {
        return Some(true);
    }
    scope.all.then_some(false)
}

/// What a node's `NodeUp` does once the reconcile it asked is done, in the
/// order it always did after it: admissions held for the record asked for,
/// asks answered meanwhile told, its folders of past sessions, and the
/// handoff entries an earlier hub left for its idle threads.
/// Only for the connection it was welcomed on (`conn`): one replaced since
/// is its newer connection's `NodeUp`'s to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeUpTail {
    pub node: NodeId,
    pub conn: u64,
    pub cross_harness: bool,
}

/// A reconcile taken a slice at a time ([`Runner::request_reconcile`]):
/// the threads still to look at, in order, each with whom it is looked at
/// for (one asked for twice is held once, its scope the wider), and what
/// the `NodeUp`s that asked for it do once it is done.
#[derive(Debug, Default)]
pub(crate) struct ReconcileWork {
    pub generation: u64,
    pub pending: std::collections::VecDeque<ThreadId>,
    pub scopes: HashMap<ThreadId, ReconcileScope>,
    pub tails: Vec<NodeUpTail>,
    /// A `Msg::ReconcileStep` of this generation is on its way: never two.
    pub step_queued: bool,
    /// Threads left to a write the runner has not heard of yet
    /// ([`ReconcileWork::leave`]), each with the revision it was read at.
    /// Still held (`scopes`), so no tail runs before them.
    pub unheard: Vec<(ThreadId, pill_proto::Revision)>,
    /// Those of `unheard` the step on its way is for: the record has told
    /// all it had written by then ahead of it.
    pub telling: Vec<(ThreadId, pill_proto::Revision)>,
    /// The revision a thread waiting to be looked at again was heard to,
    /// whether or not its write had events: never left twice for one.
    pub heard: HashMap<ThreadId, pill_proto::Revision>,
}

impl ReconcileWork {
    /// Leaves a thread just looked at, read at `read_at`, to a write the
    /// runner has not heard of yet: looked at again, for the same scope,
    /// once the record has told it.
    pub(crate) fn leave(&mut self, id: ThreadId, scope: ReconcileScope, read_at: pill_proto::Revision) {
        match self.scopes.get_mut(&id) {
            Some(held) => held.merge(&scope),
            None => {
                self.scopes.insert(id.clone(), scope);
                self.unheard.push((id, read_at));
            }
        }
    }

    /// Whether all that is left waits on what the record has yet to tell:
    /// those threads are then the next step's, to be queued behind it.
    pub(crate) fn waits_to_hear(&mut self) -> bool {
        if !self.pending.is_empty() || self.next_tail().is_some() {
            return false;
        }
        self.telling.append(&mut self.unheard);
        !self.telling.is_empty()
    }

    /// The step queued behind what the record told is here: the threads
    /// left to it wait to be looked at again.
    pub(crate) fn told(&mut self) {
        for (id, read_at) in self.telling.drain(..) {
            self.heard.insert(id.clone(), read_at);
            self.pending.push_back(id);
        }
    }

    /// The threads waiting to be looked at are given up, a step's `slice`
    /// that could not be read among them, and what they were heard to with
    /// them; those left to a write not heard of yet are still looked at
    /// after it.
    pub(crate) fn give_up(&mut self, slice: Vec<(ThreadId, ReconcileScope)>) {
        self.put_back(slice);
        for id in self.pending.drain(..) {
            self.scopes.remove(&id);
            self.heard.remove(&id);
        }
    }

    /// Takes in a fresh look of `scope` at `ids`: one still waiting widens
    /// its scope; any other (new, or looked at already, before what asked
    /// for this) waits at the end, to be looked at again.
    pub(crate) fn add(&mut self, ids: impl IntoIterator<Item = ThreadId>, scope: &ReconcileScope) {
        for id in ids {
            match self.scopes.get_mut(&id) {
                Some(held) => held.merge(scope),
                None => {
                    self.scopes.insert(id.clone(), scope.clone());
                    self.pending.push_back(id);
                }
            }
        }
    }

    /// A `NodeUp`'s tail, once: a node back again on a newer connection
    /// replaces its own, never one on an older.
    pub(crate) fn add_tail(&mut self, tail: NodeUpTail) {
        match self.tails.iter_mut().find(|held| held.node == tail.node) {
            Some(held) if held.conn <= tail.conn => *held = tail,
            Some(_) => {}
            None => self.tails.push(tail),
        }
    }

    /// The first tail, in the order asked, of a node none of whose threads
    /// waits any longer: taken out, to be run now.
    pub(crate) fn ready_tail(&mut self) -> Option<NodeUpTail> {
        let at = self.next_tail()?;
        Some(self.tails.remove(at))
    }

    fn next_tail(&self) -> Option<usize> {
        self.tails.iter().position(|tail| !self.scopes.values().any(|scope| scope.nodes.contains_key(&tail.node)))
    }

    /// Nothing left: no thread to look at, now or once more is heard, no
    /// tail to run.
    pub(crate) fn is_done(&self) -> bool {
        self.scopes.is_empty() && self.tails.is_empty()
    }

    /// The next `most` threads to look at, with their scopes.
    pub(crate) fn take(&mut self, most: usize) -> Vec<(ThreadId, ReconcileScope)> {
        let mut slice = Vec::new();
        while slice.len() < most {
            let Some(id) = self.pending.pop_front() else { break };
            let scope = self.scopes.remove(&id).unwrap_or_default();
            slice.push((id, scope));
        }
        slice
    }

    /// What a step took and did not get to, put back at the head, in order.
    pub(crate) fn put_back(&mut self, rest: Vec<(ThreadId, ReconcileScope)>) {
        for (id, scope) in rest.into_iter().rev() {
            match self.scopes.get_mut(&id) {
                Some(held) => held.merge(&scope),
                None => {
                    self.scopes.insert(id.clone(), scope);
                    self.pending.push_front(id);
                }
            }
        }
    }
}

/// Which part of the stale sweep is under way: its running threads, then
/// its idle threads with a message queued.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SweepPart {
    Running,
    Idle,
}

/// The stale sweep taken a slice at a time ([`Runner::start_stale_sweep`]):
/// one at a time, the next armed only once it is done.
#[derive(Debug)]
pub(crate) struct StaleSweepWork {
    pub generation: u64,
    pub part: SweepPart,
    pub pending: std::collections::VecDeque<ThreadId>,
    /// A `Msg::StaleSweepStep` of this generation is on its way: never two.
    pub step_queued: bool,
}

/// How many threads are read at once, with one reader, for handoff entries
/// left running ([`Runner::sweep_idle_orphan_handoffs`]).
pub(super) const ORPHAN_SLICE: usize = 64;

/// How many times more a sweep reads the threads that moved while it read
/// them ([`Runner::on_orphan_handoffs_swept`]).
pub(super) const ORPHAN_AGAIN_MOST: u32 = 2;

/// How long it waits before the first of those, and as much longer before
/// each after it: past what a write waits to be kept with others
/// ([`crate::Config::group_ms`]).
const ORPHAN_AGAIN_AFTER: Duration = Duration::from_millis(100);

/// A node's idle threads being read, off the loop, for handoff entries left
/// running ([`Runner::sweep_idle_orphan_handoffs`]), or, with none being
/// read, waiting to look at some again. Dropped, it stops: before its next
/// thread, where it is reading.
#[derive(Debug)]
pub(crate) struct OrphanSweep {
    pub generation: u64,
    pub conn: u64,
    /// The threads whose read has not been taken yet.
    pub reading: std::collections::HashSet<ThreadId>,
    /// The threads it read that were written to since, or are still to be,
    /// and those it had nothing of to read yet: looked at again after.
    pub moved: std::collections::HashSet<ThreadId>,
    /// Whether its node first spoke of any of its threads while it was under
    /// way ([`Runner::first_word_of`]).
    pub late: bool,
    /// Which look this is, or waits to be: 0 the sweep's first.
    pub again: u32,
    stop: Arc<std::sync::atomic::AtomicBool>,
    task: tokio::task::AbortHandle,
}

impl Drop for OrphanSweep {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.task.abort();
    }
}

/// What the loop has under way a slice at a time, between its messages.
#[derive(Debug, Default)]
pub(crate) struct Chunked {
    /// The generation the next piece of work is numbered with.
    pub generation: u64,
    pub reconcile: Option<ReconcileWork>,
    pub sweep: Option<StaleSweepWork>,
    /// Each node's sweep for handoffs left running, and whose turn it is to
    /// read among them: one slice at once.
    pub orphan_sweeps: HashMap<NodeId, OrphanSweep>,
    pub orphan_reader: Arc<tokio::sync::Mutex<()>>,
    /// Threads looked at by reconciles taken a slice at a time, and by
    /// stale sweeps, since the hub started: what tests and diagnostics count.
    pub reconciled: u64,
    pub swept: u64,
    /// Steps taken of each.
    pub reconcile_steps: u64,
    pub sweep_steps: u64,
    /// Stale sweeps started.
    pub sweeps: u64,
    /// Threads a stale sweep passed over as a reconcile under way still
    /// holds them.
    pub sweep_skipped: u64,
    /// Reads of a reconcile's rows, and of the stale sweep's, the record
    /// failed in a row: each its own, so neither's success clears the
    /// other's run.
    pub reconcile_read_errors: u8,
    pub sweep_read_errors: u8,
    /// The `NodeUp` tails run (node, connection, the reconcile step), and
    /// those passed over as replaced: what tests read.
    #[cfg(test)]
    pub tails_ran: Vec<(NodeId, u64, u64)>,
    #[cfg(test)]
    pub tails_skipped: u64,
}

/// What a test reads of a reconcile under way: its generation, what waits
/// (with whom each is looked at for), and the `NodeUp` tails after it.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct ReconcileProbe {
    pub generation: u64,
    pub pending: Vec<(ThreadId, ReconcileScope)>,
    pub tails: Vec<NodeUpTail>,
}

/// What a test reads of the loop's chunked work between its messages.
#[cfg(test)]
#[derive(Clone, Debug, Default)]
pub struct ChunkedProbe {
    pub reconcile: Option<ReconcileProbe>,
    pub sweep: Option<(u64, SweepPart, usize)>,
    pub reconciled: u64,
    pub swept: u64,
    pub reconcile_steps: u64,
    pub sweep_steps: u64,
    pub sweeps: u64,
    pub sweep_skipped: u64,
    pub tails_ran: Vec<(NodeId, u64, u64)>,
    pub tails_skipped: u64,
    /// The nodes whose handoffs left running are being looked for, and the
    /// threads swept for them.
    pub orphan_sweeps: Vec<(NodeId, u64)>,
    pub handoffs_swept: std::collections::HashSet<ThreadId>,
    /// The threads whose turn waits for what their node has still to send.
    pub pieces_held: Vec<ThreadId>,
    /// The threads watched as handed over (`STALE` among them).
    pub handed_over: Vec<ThreadId>,
    /// The setup discussions held with nothing to run on.
    pub setups_held: std::collections::HashSet<ThreadId>,
    /// The threads with a compaction lost with its node, its end to come.
    pub lost_compactions: Vec<ThreadId>,
    /// The threads a compaction is held for, each with its message's id.
    pub compacting: Vec<(ThreadId, String)>,
    pub seen_rev: pill_proto::Revision,
}

/// Whether a step that began at `began` and has looked at `done` threads
/// hands the loop back: never before one, always at `most`, and once past
/// [`STEP_BUDGET`].
pub(crate) fn step_over(done: usize, most: usize, began: std::time::Instant) -> bool {
    done >= most || (done > 0 && began.elapsed() >= STEP_BUDGET)
}

/// A line for one thread of chunked work that held the loop past
/// [`SLOW_DISPATCH_MS`]: what it was, the thread, how long. Nothing it says.
pub(crate) fn slow_step(what: &str, thread: &ThreadId, took: Duration) -> Option<String> {
    let ms = took.as_millis();
    (ms >= u128::try_from(SLOW_DISPATCH_MS).unwrap_or(u128::MAX)).then(|| format!("pill-hub: slow {what}: thread={thread} elapsed_ms={ms}"))
}

impl Runner {
    /// Whether a reconcile is under way a slice at a time: `hub.settle()`
    /// waits for it.
    pub(super) fn reconcile_in_flight(&self) -> bool {
        self.chunked.reconcile.is_some()
    }

    /// Whether a stale sweep is under way a slice at a time:
    /// `hub.settle()` waits for it.
    pub(super) fn stale_sweep_in_flight(&self) -> bool {
        self.chunked.sweep.is_some()
    }

    /// How often the stale sweep runs: a turn running in the record that
    /// its node, still connected, shows nothing of is found while the hub
    /// runs, not only when it starts or a node comes back.
    pub(super) fn sweep_every(&self) -> Duration {
        Duration::from_millis((self.config.ghost_turn_ms / 4).clamp(100, 30_000))
    }

    /// The next generation of chunked work.
    fn next_generation(&mut self) -> u64 {
        self.chunked.generation += 1;
        self.chunked.generation
    }

    /// Asks for a reconcile of `scope` ([`Runner::reconcile`]) once the hub
    /// runs, taken a slice at a time so the loop takes its other messages
    /// between: its candidates read now and taken into the one under way,
    /// if any (never two at once), and its first slice looked at here.
    /// `tail`: what the `NodeUp` that asked does once it is done.
    /// On the heap, made here (#25070): the loop's frame holds a pointer.
    pub(super) fn request_reconcile(&mut self, scope: ReconcileScope, tail: Option<NodeUpTail>) -> OnHeap<'_, ()> {
        Box::pin(self.request_reconcile_now(scope, tail))
    }

    pub(super) async fn request_reconcile_now(&mut self, scope: ReconcileScope, tail: Option<NodeUpTail>) {
        debug_assert!(!super::in_event_batch(), "a reconcile asked inside a batch of events: return AfterBatch::Reconcile and let the loop ask it");
        // Unread, nothing is looked at; what asked still has its tail. Only
        // the threads this scope looks at as they stand now (a node's own,
        // say), as the reconcile always chose them: looked at again as each
        // is reached.
        let ids: Vec<ThreadId> = self
            .reconcile_ids()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|id| {
                let view = self.transcripts.view(id).unwrap_or_default();
                self.reconcile_look(&scope, &view).is_some()
            })
            .collect();
        let generation = self.reconcile_under_way();
        let Some(work) = self.chunked.reconcile.as_mut() else { return };
        work.add(ids, &scope);
        if let Some(tail) = tail {
            work.add_tail(tail);
        }
        self.reconcile_slice(generation).await;
    }

    /// The generation of the reconcile under way, one begun if none is.
    fn reconcile_under_way(&mut self) -> u64 {
        if let Some(work) = &self.chunked.reconcile {
            return work.generation;
        }
        let generation = self.next_generation();
        self.chunked.reconcile = Some(ReconcileWork { generation, ..Default::default() });
        generation
    }

    /// A `Msg::ReconcileStep`: the next slice of the reconcile under way,
    /// if it is still `generation`'s.
    pub(super) async fn reconcile_step(&mut self, generation: u64) {
        match self.chunked.reconcile.as_mut() {
            Some(work) if work.generation == generation => {
                work.step_queued = false;
                work.told();
            }
            _ => return,
        }
        self.reconcile_slice(generation).await;
    }

    /// [`Runner::reconcile_slice_now`], on the heap, made here (#25070).
    pub(super) fn reconcile_slice(&mut self, generation: u64) -> OnHeap<'_, ()> {
        Box::pin(self.reconcile_slice_now(generation))
    }

    /// Looks at up to [`RECONCILE_STEP_MAX`] threads of the reconcile under
    /// way, within [`STEP_BUDGET`], each read fresh (one archived or gone
    /// since is looked at as it is now, or not at all), or runs one
    /// `NodeUp`'s tail ([`NodeUpTail`]) once none of its node's threads waits
    /// any longer: then hands the loop back with a step queued behind what
    /// waits, or, nothing left, ends it. Never more than one tail a step, so
    /// many nodes back at once never run theirs all in one turn.
    pub(super) async fn reconcile_slice_now(&mut self, generation: u64) {
        let began = std::time::Instant::now();
        self.chunked.reconcile_steps += 1;
        let mut done = 0;
        loop {
            let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) else { return };
            // A node whose threads are all looked at: what its `NodeUp` does
            // after, now, and the loop handed back if anything is left.
            if let Some(tail) = work.ready_tail() {
                Box::pin(self.node_up_tail(tail)).await;
                self.reconcile_handed_back(generation, None);
                return;
            }
            if work.pending.is_empty() || step_over(done, RECONCILE_STEP_MAX, began) {
                self.reconcile_handed_back(generation, None);
                return;
            }
            let slice = work.take(RECONCILE_STEP_MAX - done);
            let ids: Vec<ThreadId> = slice.iter().map(|(id, _)| id.clone()).collect();
            let mut rows = match self.read_rows(ids).await {
                Ok(rows) => {
                    self.chunked.reconcile_read_errors = 0;
                    rows
                }
                Err(err) => {
                    // Unread: tried again shortly, never taken as gone; its
                    // threads given up when the record fails again and
                    // again, its `NodeUp` tails still run, one a step.
                    self.chunked.reconcile_read_errors = self.chunked.reconcile_read_errors.saturating_add(1);
                    let give_up = self.chunked.reconcile_read_errors >= READ_ERRORS_MOST;
                    eprintln!("pill-hub: a reconcile could not read {} threads ({err}){}", slice.len(), if give_up { "; its threads are given up, what its nodes do after still done" } else { "; tried again shortly" });
                    if give_up {
                        self.chunked.reconcile_read_errors = 0;
                        if let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) {
                            work.give_up(slice);
                        }
                        self.reconcile_handed_back(generation, None);
                        return;
                    }
                    if let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) {
                        work.put_back(slice);
                    }
                    self.reconcile_handed_back(generation, Some(READ_RETRY));
                    return;
                }
            };
            let mut slice = slice.into_iter();
            for (id, scope) in slice.by_ref() {
                let told = self.chunked.reconcile.as_mut().and_then(|work| work.heard.remove(&id));
                if let Some(row) = rows.remove(&id) {
                    let view = self.transcripts.view(&id).unwrap_or_default();
                    if let Some(own) = self.reconcile_look(&scope, &view) {
                        let one = std::time::Instant::now();
                        let heard = told.map_or(self.seen_rev, |told| told.max(self.seen_rev));
                        match self.reconcile_thread_on_heap(row, view, own, heard).await {
                            Some(read_at) => {
                                if let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) {
                                    work.leave(id.clone(), scope, read_at);
                                }
                            }
                            None => self.chunked.reconciled += 1,
                        }
                        if let Some(line) = slow_step("reconcile step", &id, one.elapsed()) {
                            eprintln!("{line}");
                        }
                    }
                }
                done += 1;
                if step_over(done, RECONCILE_STEP_MAX, began) {
                    break;
                }
            }
            // What this step took and did not get to waits first.
            let rest: Vec<(ThreadId, ReconcileScope)> = slice.collect();
            if !rest.is_empty() {
                if let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) {
                    work.put_back(rest);
                }
            }
        }
    }

    /// The reconcile of `generation` hands the loop back: ended if nothing
    /// is left, else its next step queued (once), at once or `after` a wait,
    /// or, with only threads left to writes not heard of yet, behind those.
    fn reconcile_handed_back(&mut self, generation: u64, after: Option<Duration>) {
        let Some(work) = self.chunked.reconcile.as_mut().filter(|work| work.generation == generation) else { return };
        if work.is_done() {
            self.chunked.reconcile = None;
            return;
        }
        if work.step_queued {
            return;
        }
        work.step_queued = true;
        match after {
            Some(after) => self.later(after, Msg::ReconcileStep { generation }),
            // Behind all the record has written so far: it hands the runner
            // a write's events before it takes the barrier. Off this loop,
            // which may have to take them first.
            None if work.waits_to_hear() => {
                let (record, tx) = (self.record.clone(), self.tx.clone());
                tokio::spawn(async move {
                    record.barrier().await;
                    let _ = tx.send(Msg::ReconcileStep { generation });
                });
            }
            None => {
                let _ = self.tx.send(Msg::ReconcileStep { generation });
            }
        }
    }

    /// What a `NodeUp` does once its node's threads are looked at
    /// ([`NodeUpTail`]): nothing when its connection was replaced since,
    /// that one's own `NodeUp` doing it after its own `settle` and
    /// `send_kept`.
    async fn node_up_tail(&mut self, tail: NodeUpTail) {
        let node = tail.node;
        if superseded_node_up(self.outbox.connection(&node), tail.conn) {
            eprintln!("pill-hub: node {node}'s connection {} was replaced before its threads were looked at: what its NodeUp does after is its newer connection's", tail.conn);
            #[cfg(test)]
            {
                self.chunked.tails_skipped += 1;
            }
            return;
        }
        let began = std::time::Instant::now();
        let health = self.health.clone();
        // Admissions held for the record, of threads it runs (or that no
        // node runs yet), are asked for now.
        let mut sub = health.enter("msg:node_up:want_holds", Some(format!("node {node}")));
        Box::pin(self.wake_want_holds(Some(&node))).await;
        // What was answered while it was away, it hears now.
        sub.switch("msg:node_up:asks_waiting");
        Box::pin(self.asks_waiting(Some(&node))).await;
        // The folders of past sessions it reads.
        sub.switch("msg:node_up:sources");
        Box::pin(self.sources_of(&node)).await;
        // A handoff entry an earlier run of the hub left running for an
        // idle thread of it is closed soon, not at that thread's next
        // turn's end (NH-2 R1 minor #13): looked for off this loop.
        if tail.cross_harness {
            sub.switch("msg:node_up:orphan_handoffs");
            self.sweep_idle_orphan_handoffs(&node, tail.conn);
        }
        drop(sub);
        let took = began.elapsed();
        if took.as_millis() >= u128::try_from(SLOW_DISPATCH_MS).unwrap_or(u128::MAX) {
            eprintln!("pill-hub: slow node up tail: node={node} elapsed_ms={}", took.as_millis());
        }
        #[cfg(test)]
        {
            let step = self.chunked.reconcile_steps;
            self.chunked.tails_ran.push((node, tail.conn, step));
        }
    }

    /// Each of `ids`' rows as the record holds it now: one gone is not
    /// among them. An error where the record did not answer: never taken
    /// as every one of them gone.
    async fn read_rows(&self, ids: Vec<ThreadId>) -> Result<HashMap<ThreadId, Thread>, crate::record::RecordError> {
        self.record
            .read(move |store| {
                let mut rows = HashMap::new();
                for id in ids {
                    if let Some(row) = store.find::<Thread>(id.as_str())? {
                        rows.insert(id, row);
                    }
                }
                Ok::<_, StoreError>(rows)
            })
            .await
    }

    /// A `Msg::StaleSweep`: the stale sweep starts, taken a slice at a time
    /// ([`Runner::stale_sweep_step`]), unless one is under way already
    /// (that one arms the next as it ends). Turns kept to take up once
    /// their node is back, waited past their time, are let go first; what
    /// is kept of turns no longer running goes, once for the sweep.
    pub(super) async fn start_stale_sweep(&mut self) {
        if self.chunked.sweep.is_some() {
            return;
        }
        // Turns kept to take up once their node is back, waited past their
        // time: let go, with one note (HC-R2).
        self.expire_pending().await;
        // Left on the shared readers: a list of every running thread, read
        // by a sweep that no one waits on; the point look-up readers are
        // kept for keyed reads.
        // By id alone: each is read fresh, by its key, as the sweep reaches it.
        let Ok(ids) = self.record.read(|store| store.running_thread_ids()).await else {
            // Unread: looked at again at the next.
            self.later(self.sweep_every(), Msg::StaleSweep);
            return;
        };
        // What is kept of turns no longer running goes.
        let running: std::collections::HashSet<ThreadId> = ids.iter().cloned().collect();
        self.untold_seen.retain(|thread, _| running.contains(thread));
        self.untold_logged.retain(|thread, _| running.contains(thread));
        self.started_turn.retain(|thread, _| running.contains(thread));
        let generation = self.next_generation();
        self.chunked.sweeps += 1;
        let pending = ids.into_iter().collect();
        self.chunked.sweep = Some(StaleSweepWork { generation, part: SweepPart::Running, pending, step_queued: false });
        self.stale_sweep_slice(generation).await;
    }

    /// A `Msg::StaleSweepStep`: the next slice of the stale sweep under
    /// way, if it is still `generation`'s.
    pub(super) async fn stale_sweep_step(&mut self, generation: u64) {
        match self.chunked.sweep.as_mut() {
            Some(work) if work.generation == generation => work.step_queued = false,
            _ => return,
        }
        self.stale_sweep_slice(generation).await;
    }

    /// [`Runner::stale_sweep_slice_now`], on the heap, made here (#25070).
    pub(super) fn stale_sweep_slice(&mut self, generation: u64) -> OnHeap<'_, ()> {
        Box::pin(self.stale_sweep_slice_now(generation))
    }

    /// One running thread of the sweep, on the heap, made here (#25070).
    fn sweep_stale_thread_on_heap(&mut self, row: Thread) -> OnHeap<'_, ()> {
        Box::pin(self.sweep_stale_thread(row))
    }

    /// One idle thread of the sweep, on the heap, made here (#25070).
    fn sweep_idle_thread_on_heap(&mut self, row: Thread) -> OnHeap<'_, ()> {
        Box::pin(self.sweep_idle_thread(row))
    }

    /// Looks at up to [`SWEEP_STEP_MAX`] threads of the stale sweep under
    /// way, within [`STEP_BUDGET`], each read fresh: its running threads
    /// ([`Runner::sweep_stale_thread`], one no longer running passed
    /// over), then its idle threads with a message queued
    /// ([`Runner::sweep_idle_thread`]), read once the first part is done.
    /// A thread a reconcile under way still holds is the reconcile's (a
    /// node's own look restores what it kept, say): passed over, never
    /// watched or asked for here. Then hands the loop back with a step
    /// queued behind what waits, or, all looked at, ends the sweep and arms
    /// the next.
    pub(super) async fn stale_sweep_slice_now(&mut self, generation: u64) {
        let began = std::time::Instant::now();
        self.chunked.sweep_steps += 1;
        let mut done = 0;
        loop {
            let Some(work) = self.chunked.sweep.as_mut().filter(|work| work.generation == generation) else { return };
            if work.pending.is_empty() {
                if work.part == SweepPart::Idle {
                    break;
                }
                // Idle threads with a message no turn was asked for.
                work.part = SweepPart::Idle;
                let Ok(ids) = self.record.read(|store| store.queued_thread_ids()).await else { break };
                if let Some(work) = self.chunked.sweep.as_mut().filter(|work| work.generation == generation) {
                    work.pending = ids.into_iter().collect();
                }
                continue;
            }
            if step_over(done, SWEEP_STEP_MAX, began) {
                if !work.step_queued {
                    work.step_queued = true;
                    let _ = self.tx.send(Msg::StaleSweepStep { generation });
                }
                return;
            }
            let part = work.part;
            let most = (SWEEP_STEP_MAX - done).min(work.pending.len());
            let taken: Vec<ThreadId> = work.pending.drain(..most).collect();
            // Held by a reconcile under way: its, and passed over, nothing
            // read for it.
            let held = |id: &ThreadId| self.chunked.reconcile.as_ref().is_some_and(|reconcile| reconcile.scopes.contains_key(id));
            let (slice, skipped): (Vec<ThreadId>, Vec<ThreadId>) = taken.into_iter().partition(|id| !held(id));
            self.chunked.sweep_skipped += skipped.len() as u64;
            if slice.is_empty() {
                continue;
            }
            let mut rows = match self.read_rows(slice.clone()).await {
                Ok(rows) => {
                    self.chunked.sweep_read_errors = 0;
                    rows
                }
                Err(err) => {
                    self.chunked.sweep_read_errors = self.chunked.sweep_read_errors.saturating_add(1);
                    let give_up = self.chunked.sweep_read_errors >= READ_ERRORS_MOST;
                    eprintln!("pill-hub: the stale sweep could not read {} threads ({err}){}", slice.len(), if give_up { "; this sweep is given up, the next armed" } else { "; tried again shortly" });
                    if give_up {
                        self.chunked.sweep_read_errors = 0;
                        self.chunked.sweep = None;
                        // The sweep is the backstop for ghost turns and idle
                        // queues: its next is always armed (harmless as the
                        // hub stops, which aborts the runner).
                        self.later(self.sweep_every(), Msg::StaleSweep);
                        return;
                    }
                    if let Some(work) = self.chunked.sweep.as_mut().filter(|work| work.generation == generation) {
                        for id in slice.into_iter().rev() {
                            work.pending.push_front(id);
                        }
                        if !work.step_queued {
                            work.step_queued = true;
                            self.later(READ_RETRY, Msg::StaleSweepStep { generation });
                        }
                    }
                    return;
                }
            };
            let mut slice = slice.into_iter();
            for id in slice.by_ref() {
                if let Some(row) = rows.remove(&id) {
                    let one = std::time::Instant::now();
                    match part {
                        // No longer running: nothing of this part's.
                        SweepPart::Running if row.state != ThreadState::Running => {}
                        SweepPart::Running => self.sweep_stale_thread_on_heap(row).await,
                        SweepPart::Idle => self.sweep_idle_thread_on_heap(row).await,
                    }
                    self.chunked.swept += 1;
                    if let Some(line) = slow_step("stale sweep step", &id, one.elapsed()) {
                        eprintln!("{line}");
                    }
                }
                done += 1;
                if step_over(done, SWEEP_STEP_MAX, began) {
                    break;
                }
            }
            let rest: Vec<ThreadId> = slice.collect();
            if let Some(work) = self.chunked.sweep.as_mut().filter(|work| work.generation == generation) {
                for id in rest.into_iter().rev() {
                    work.pending.push_front(id);
                }
            }
        }
        // All looked at: the next sweep is armed now, never while this one
        // is under way.
        self.chunked.sweep = None;
        self.later(self.sweep_every(), Msg::StaleSweep);
    }

    /// What a test reads of the chunked work under way.
    #[cfg(test)]
    pub(super) fn chunked_probe(&self) -> ChunkedProbe {
        ChunkedProbe {
            reconcile: self.chunked.reconcile.as_ref().map(|work| {
                let pending = work.pending.iter().map(|id| (id.clone(), work.scopes.get(id).cloned().unwrap_or_default())).collect();
                ReconcileProbe { generation: work.generation, pending, tails: work.tails.clone() }
            }),
            sweep: self.chunked.sweep.as_ref().map(|work| (work.generation, work.part, work.pending.len())),
            reconciled: self.chunked.reconciled,
            swept: self.chunked.swept,
            reconcile_steps: self.chunked.reconcile_steps,
            sweep_steps: self.chunked.sweep_steps,
            sweeps: self.chunked.sweeps,
            sweep_skipped: self.chunked.sweep_skipped,
            tails_ran: self.chunked.tails_ran.clone(),
            tails_skipped: self.chunked.tails_skipped,
            orphan_sweeps: self.chunked.orphan_sweeps.iter().map(|(node, sweep)| (node.clone(), sweep.conn)).collect(),
            handoffs_swept: self.handoffs_swept.clone(),
            pieces_held: self.signin_held.iter().filter(|(_, held)| held.hold == HoldFor::Pieces).map(|(thread, _)| thread.clone()).collect(),
            handed_over: self.handed_over.keys().cloned().collect(),
            setups_held: self.setups_held.keys().cloned().collect(),
            lost_compactions: self.lost_compactions.keys().cloned().collect(),
            compacting: self.compacting.iter().map(|(thread, compacting)| (thread.clone(), compacting.message.clone())).collect(),
            seen_rev: self.seen_rev,
        }
    }
}

// ============================================================ stale work

impl Runner {
    /// The changes of a batch stale work reacts to
    /// ([`crate::stale_work::reacts_to`]), each with how deep the work that
    /// made it runs: 1 for reacted work (its thread's, or the writer's a
    /// watch-path check names), read before the batch moves any mark. And
    /// what reacted work starts carries its mark: a thread it opens (a
    /// helper, a handoff), and the message it sends another thread.
    pub(super) fn stale_changes_of(&mut self, events: &[Event]) -> Vec<crate::stale_work::NotedChange> {
        let now = self.clock.now();
        for event in events {
            let depth = self.stale_work.depth_of(&event.actor, event.at);
            if depth == 0 || event.row.kind != RowKind::Thread {
                continue;
            }
            let Ok(target) = ThreadId::parse(&event.row.id) else { continue };
            if event.actor.thread() == Some(&target) {
                continue;
            }
            match event.kind {
                EventKind::ThreadCreated => self.stale_work.mark_inherited(&target, depth, now),
                EventKind::ThreadMessageQueued => {
                    if let Some(message) = event.detail["message"].as_str() {
                        self.stale_work.mark_wake(&target, depth, message, now);
                    }
                }
                _ => {}
            }
        }
        events
            .iter()
            .filter(|event| crate::stale_work::reacts_to(event.kind))
            .map(|event| {
                // By the change's own time, as the record stamped it: a
                // runner that lags never lets a grace run out under it.
                let writer = crate::stale_work::watch_check_writer(event).map_or(0, |thread| self.stale_work.depth_of_thread(&thread, event.at));
                crate::stale_work::NotedChange { event: event.clone(), depth: self.stale_work.depth_of(&event.actor, event.at).max(writer), seq: 0 }
            })
            .collect()
    }

    /// Hands a batch of changes (Wave HM-9b) to the runner's one stale-work
    /// task, returning at once (itm_01MA8M4JMC4979MS45F7F0WWBG): the task
    /// reads every change's source and each project's open threads once,
    /// ranks each change against them and reads the walls of its matches
    /// alone, off this loop ([`prepare_stale_work`]); what it prepared comes
    /// back ([`Msg::StaleWorkPrepared`]) to be planned and carried out here
    /// ([`Runner::apply_stale_work`]). One task, reading one batch at a
    /// time, holds at most one of the record's readers, and the batches
    /// that came while it read are read as one. Each batch is numbered
    /// ([`StaleFlight`]): turn-end wakes wait behind those handed off before
    /// them, as they waited behind the reactions of their batch when these
    /// were read on the loop. A task that has gone is started again, the
    /// batches it took counted as done.
    pub(super) fn enqueue_stale_work(&mut self, mut changes: Vec<crate::stale_work::NotedChange>) {
        if changes.is_empty() {
            return;
        }
        let now = self.clock.now();
        self.stale_work.prune(now, false);
        let seq = self.stale.next_batch();
        for change in &mut changes {
            change.seq = seq;
        }
        let batch = StaleBatch { changes, now, remembered: self.stale_work.remembered.clone(), through: seq };
        let batch = match self.stale.worker.as_ref() {
            Some(worker) => match worker.send(batch) {
                Ok(()) => return,
                Err(mpsc::error::SendError(batch)) => {
                    eprintln!("pill-hub: the task that reads stale work off the loop had stopped: started again");
                    self.stale.lost_through(seq - 1);
                    batch
                }
            },
            None => batch,
        };
        let worker = spawn_stale_worker(self.record.clone(), self.tx.downgrade(), self.stale.pause.clone());
        let _ = worker.send(batch);
        self.stale.worker = Some(worker);
    }

    /// Plans and carries out what the stale-work task prepared
    /// ([`prepare_stale_work`]), on this loop, at the time it is now: each
    /// change's plan ([`crate::stale_work::StaleWorkPlanner`]) from its
    /// matches, ranked once off the loop and never again, the walled ones
    /// left out: a steer into a running turn, a bounded wake of an idle
    /// thread, or an advisory kept for a thread's next turn. Work a thread
    /// took on tells its duplicates to stand down.
    ///
    /// Every thread matched is read again first, in one read on primary
    /// keys, and taken as it is now ([`open_target`]): one gone, archived,
    /// parked, moved, a contact's, or forgotten after its change was handed
    /// off is told nothing. One at rest when read and running now is
    /// steered, never woken behind its turn; one running when read and at
    /// rest now is planned as running (what it was read as), its steer
    /// never sent but kept for its next turn, to wake it as that turn ended
    /// should it wait for that. One at rest both times is held to its queue
    /// as it is now.
    ///
    /// Then the batches it read count as done: the turn-end wakes that
    /// waited behind them, and the high matches kept to wake their thread
    /// as its turn completes whose turn ended meanwhile, are woken now, in
    /// that order, after every reaction ([`Runner::wake_ended_turns`]).
    pub(super) async fn apply_stale_work(&mut self, prepared: PreparedStaleWork) {
        use crate::stale_work::{PlanContext, ReactivePolicy, StaleWorkPlanner};
        let now = self.clock.now();
        let PreparedStaleWork { projects, work_views, changes, through } = prepared;
        // Batches handed off after these are out still: an idle wake made
        // now waits for them, as the turn-end wakes do (Review 2 P1-1 b).
        let more_out = through < self.stale.enqueued;
        let matched: Vec<ThreadId> = changes.iter().flat_map(|prepared| prepared.ranked.iter().map(|(found, _)| found.thread_id.clone())).collect();
        let rows = self.read_targets(matched).await;
        // Each wake to make once this batch is planned: its thread, and
        // whether it needs a completed turn.
        let mut wake_on_end: Vec<(ThreadId, bool)> = Vec::new();
        for (at, PreparedChange { change, mut ranked }) in changes.into_iter().enumerate() {
            // A burst lets the hub's other tasks on this worker run between
            // its changes.
            if at > 0 && at % STALE_CHANGES_PER_YIELD == 0 {
                tokio::task::yield_now().await;
            }
            // Work a thread took on (HM-10): its duplicates are told to
            // stand down, by the matcher of their own, on a narrow view.
            if change.source.kind() == crate::stale_work::StaleSourceKind::WorkClaim {
                if let Some(view) = work_views.get(&change.project) {
                    self.react_to_duplicate_work(&change, view, now).await;
                }
                continue;
            }
            let Some(view) = projects.get(&change.project) else { continue };
            // Each match as its thread is now.
            let mut running_now: std::collections::HashSet<ThreadId> = std::collections::HashSet::new();
            let mut queued_now: std::collections::HashSet<ThreadId> = std::collections::HashSet::new();
            ranked.retain_mut(|(found, running)| {
                let Some(row) = open_target(&change, &self.stale.forgotten_at, &found.thread_id, rows.get(&found.thread_id)) else { return false };
                if row.state == ThreadState::Running {
                    running_now.insert(found.thread_id.clone());
                    *running = true;
                } else if !*running {
                    let queued = row.state == ThreadState::Queued || !row.queued.is_empty();
                    if queued {
                        queued_now.insert(found.thread_id.clone());
                    } else if view.queued.contains(&found.thread_id) && row.turn_by == Some(Actor::Hub) {
                        // Its turn waiting in the queue ran and ended
                        // meanwhile, the hub's own: never woken again if
                        // that was a stale wake (HM-16).
                        found.last_turn_by_hub = true;
                    }
                }
                true
            });
            if ranked.is_empty() {
                continue;
            }
            let policy = ReactivePolicy { source_cascade_depth: change.depth, wake_idle_topic: view.wake_idle_topic || self.config.stale_wake_idle_topic };
            let ctx = PlanContext { project: &change.project, project_folders: &view.folders, source_label: &change.label, policy, now };
            let running: std::collections::HashSet<ThreadId> = ranked.iter().filter(|(_, running)| *running).map(|(found, _)| found.thread_id.clone()).collect();
            let no_wake = |thread: &ThreadId| change.wakes_nothing || queued_now.contains(thread);
            // A turn a stale wake started is never steered by a medium
            // match (HM-16): told on its next turn instead.
            let stale = &self.stale_work;
            let wake_running = |thread: &ThreadId| stale.is_stale_wake_running(thread);
            let plan = StaleWorkPlanner::plan_ranked_with(&ctx, &change.source, ranked, &stale.guard, change.registered, &no_wake, &wake_running);
            // A change that may wake (HM-15b, `S04`): not reacted work, nor
            // one that wakes no one.
            let may_wake = change.depth == 0 && !change.wakes_nothing && !matches!(change.source, crate::stale_work::StaleSourceEvent::WikiChanged { watch_triggered: true, .. });
            for planned in plan.actions {
                // A high match of a running thread held back by its steer
                // cooldown or its steer burst cap, or whose steer the record
                // refuses as its turn ended meanwhile, wakes it once as its
                // turn completes, should it still wait then
                // ([`crate::stale_work::PlannedAction::wakes_on_turn_end`]).
                let wake_on_turn_end = may_wake && planned.wakes_on_turn_end(running.contains(&planned.matched.thread_id));
                let thread = planned.action.thread().clone();
                let live = running_now.contains(&thread);
                let deferred = self.carry_out_reaction(&change, queued_now.contains(&thread), planned.action, wake_on_turn_end, live, more_out, now).await;
                if wake_on_turn_end || deferred {
                    add_wake(&mut wake_on_end, thread, !deferred);
                }
            }
        }
        // What it read is done: the wakes held behind it go now, first (they
        // were made before its own), then its own, after its reactions; with
        // later batches still out, its own wait for them, and so does a
        // held one of a thread it wakes again.
        let mut due = self.stale.applied_through(through);
        if self.stale.out() {
            self.stale.hold_wakes(wake_on_end);
            due.retain(|(thread, _)| !self.stale.is_held(thread));
        } else {
            for (thread, needs_completed) in wake_on_end {
                add_wake(&mut due, thread, needs_completed);
            }
        }
        if !due.is_empty() {
            Box::pin(self.wake_ended_turns(due)).await;
        }
    }

    /// `threads`, each read as the record has it now, in one read on
    /// primary keys: one not there (or not read, failing closed) is left
    /// out. At most the batch's distinct matches, each by key, on the fast
    /// readers (`Record::read_fast`): never queued behind a long read
    /// holding every shared reader.
    async fn read_targets(&self, mut asked: Vec<ThreadId>) -> HashMap<ThreadId, Thread> {
        asked.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        asked.dedup();
        if asked.is_empty() {
            return HashMap::new();
        }
        let read = self
            .record
            .read_fast(move |store| {
                let mut out = HashMap::new();
                for thread in asked {
                    if let Some(row) = store.find::<Thread>(thread.as_str())? {
                        out.insert(thread, row);
                    }
                }
                Ok(out)
            })
            .await;
        read.unwrap_or_else(|why| {
            eprintln!("pill-hub: the threads stale work matched were not read again: {why}");
            HashMap::new()
        })
    }

    /// The wakes due now, each a thread with a change kept to wake it
    /// ([`crate::stale_work::PendingAdvisory::wake_on_turn_end`]), read
    /// fresh: one running now is left for its turn's end to wake; one whose
    /// wake needs a completed turn (a turn's end, or a change kept for a
    /// running thread's end) is woken if its last turn completed, else
    /// what waits is kept for its next turn, waking nothing; one held as an
    /// idle wake is woken at rest, whatever its last turn. Each woken as a
    /// turn's end would ([`Runner::turn_end_stale_wakes`], which reads it
    /// again, failing closed). Read failing soft: a thread not read is left
    /// as it is.
    async fn wake_ended_turns(&mut self, wakes: Vec<(ThreadId, bool)>) {
        let wakes: Vec<(ThreadId, bool)> = wakes.into_iter().filter(|(thread, _)| self.stale_work.wakes_on_turn_end(thread)).collect();
        if wakes.is_empty() {
            return;
        }
        let asked: Vec<ThreadId> = wakes.iter().map(|(thread, _)| thread.clone()).collect();
        let rows = self.record.read(move |store| asked.iter().map(|thread| store.find::<Thread>(thread.as_str())).collect::<Result<Vec<_>, _>>()).await;
        let rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                eprintln!("pill-hub: threads kept to be woken were not read: {why}");
                return;
            }
        };
        let mut ready: Vec<ThreadId> = Vec::new();
        for ((thread, needs_completed), row) in wakes.into_iter().zip(rows) {
            match row {
                // Its end is still to come, and wakes it then.
                Some(row) if row.state == ThreadState::Running => {}
                Some(row) if !needs_completed || row.last_turn.as_ref().is_some_and(|turn| turn.how == HowEnded::Completed) => ready.push(thread),
                _ => self.stale_work.clear_turn_end_wake(&thread),
            }
        }
        if !ready.is_empty() {
            Box::pin(self.turn_end_stale_wakes(ready)).await;
        }
    }

    /// Acts on work a thread took on (Wave HM-10): the project's running and
    /// queued threads doing the same work ([`crate::stale_work::duplicate_targets`]),
    /// that the leader leads and that no other leads first, are told once to
    /// stand down, each that may see the leader (walls read for them alone,
    /// fail closed): a running one steered (up to
    /// [`crate::stale_work::MAX_DUPLICATE_WORK_TARGETS`] at once), a queued
    /// one on its next turn. No thread is ever woken (`wakes_nothing`), and
    /// the leader is never told to stand down by a thread it leads.
    async fn react_to_duplicate_work(&mut self, change: &crate::stale_work::ReadChange, view: &crate::stale_work::ProjectView, now: Millis) {
        use crate::stale_work::{duplicate_targets, plan_duplicates, project_words, walled_targets, PlanContext, ReactivePolicy};
        let Some(leader) = change.source.source_thread().cloned() else { return };
        let mut targets = duplicate_targets(&leader, view, &project_words(&view.name), &self.stale_work.guard);
        if targets.is_empty() {
            return;
        }
        let matched: Vec<ThreadId> = targets.iter().map(|(thread, _, _)| thread.clone()).collect();
        let (project, source, named) = (change.project.clone(), change.source.clone(), matched.clone());
        // The walls of the targets matched in the leader's narrow view
        // alone (its steering capped at `MAX_DUPLICATE_WORK_TARGETS`), on
        // the short readers as that view was read.
        let walled = self.record.read_fast(move |store| Ok(walled_targets(store, &project, &source, &named, now))).await.unwrap_or_else(|_| matched.iter().cloned().collect());
        // Each as it is now ([`open_target`]), as `apply_stale_work` takes
        // its matches.
        let open: Vec<ThreadId> = matched.iter().filter(|thread| !walled.contains(*thread)).cloned().collect();
        let rows = self.read_targets(open).await;
        targets.retain(|(thread, _, _)| !walled.contains(thread) && open_target(change, &self.stale.forgotten_at, thread, rows.get(thread)).is_some());
        let ctx = PlanContext { project: &change.project, project_folders: &view.folders, source_label: &change.label, policy: ReactivePolicy { source_cascade_depth: change.depth, ..ReactivePolicy::default() }, now };
        for action in plan_duplicates(&ctx, &change.source, targets, &self.stale_work.guard) {
            let (queued, live) = match rows.get(action.thread()) {
                Some(row) => (row.state == ThreadState::Queued || !row.queued.is_empty(), row.state == ThreadState::Running),
                None => (false, false),
            };
            self.carry_out_reaction(change, queued, action, false, live, false, now).await;
        }
    }

    /// Carries out one planned reaction, recording it in the guard once it
    /// is done.
    ///
    /// - A wake of a thread waiting in the queue, or of a plain wiki write,
    ///   is kept for the thread's next turn instead: it never wakes it.
    /// - A steer or wake marks the thread first, so the work it starts
    ///   reacts no further (`no_cascade`): a steer its turn, a wake the
    ///   message it queued. Steered, it is kept, so it never wakes the
    ///   thread should it miss its turn ([`Runner::fold`] tells it next
    ///   turn instead).
    /// - One the record refused (the turn ended meanwhile) is kept for the
    ///   next turn, waking nothing, its mark taken back.
    /// - Once told, an older advisory of the same change is dropped, and
    ///   so is one of an older decision it replaces (HM-15b).
    /// - `wake_on_turn_end`: an advisory kept for a running thread's next
    ///   turn for its steer cooldown or burst cap, or for a steer refused,
    ///   wakes it once as its turn completes, should it still wait then
    ///   (HM-15b, [`Runner::turn_end_stale_wakes`]).
    /// - `steer_live`: whether the thread runs now. A steer of one whose
    ///   turn ended since its change was read is never sent (the record
    ///   would refuse it): kept for its next turn, as a refused one is.
    /// - `defer_wake`: batches handed off after this change are still out.
    ///   An idle wake is not sent yet: kept as a change that wakes it, and
    ///   counted as told on its next turn (no wake spent), for the caller to
    ///   hold until those batches are planned. Answers whether it was.
    #[allow(clippy::too_many_arguments)]
    async fn carry_out_reaction(&mut self, change: &crate::stale_work::ReadChange, queued: bool, action: crate::stale_work::ReactiveAction, wake_on_turn_end: bool, steer_live: bool, defer_wake: bool, now: Millis) -> bool {
        use crate::stale_work::{reaction_id, PendingAdvisory, ReactiveAction};
        let source = &change.source;
        let notice = action.notice().to_owned();
        let advisory = PendingAdvisory::of(source, notice.clone(), now);
        let thread = action.thread().clone();
        let project = change.project.clone();
        let advise = |stale: &mut crate::stale_work::ReactiveStaleWork| {
            let mut kept = advisory.clone();
            // An advisory held by the steer cooldown or burst cap, or a
            // steer refused (its turn ended meanwhile; that end is read in
            // a later batch): never a wake told next turn instead.
            kept.wake_on_turn_end = wake_on_turn_end && matches!(action, ReactiveAction::QueueNextTurnAdvisory { .. } | ReactiveAction::SteerRunning { .. });
            stale.queue_advisory(&thread, kept);
            let queued = ReactiveAction::QueueNextTurnAdvisory { thread: thread.clone(), notice: notice.clone() };
            stale.guard.record_dispatched_in(Some(&project), source, &queued, now);
        };
        let (steer, depth) = match &action {
            ReactiveAction::SteerRunning { next_depth, .. } if steer_live => (true, *next_depth),
            ReactiveAction::WakeIdle { .. } if !queued && !change.wakes_nothing && defer_wake => {
                let mut kept = advisory.clone();
                kept.wake_on_turn_end = true;
                self.stale_work.queue_advisory(&thread, kept);
                let held = ReactiveAction::QueueNextTurnAdvisory { thread: thread.clone(), notice: notice.clone() };
                self.stale_work.guard.record_dispatched_in(Some(&project), source, &held, now);
                return true;
            }
            ReactiveAction::WakeIdle { next_depth, .. } if !queued && !change.wakes_nothing => (false, *next_depth),
            _ => {
                advise(&mut self.stale_work);
                return false;
            }
        };
        let was = self.stale_work.mark_of(&thread);
        if steer {
            // The running turn's message is its cause: handed again, it is
            // still reacted work.
            let message = self.in_flight.get(&thread).map(|flight| flight.message.id.clone());
            self.stale_work.mark_steered(&thread, depth, message.as_deref(), now);
        }
        let say = pill_proto::command::ThreadText { thread: thread.clone(), text: notice.clone(), mentions: Vec::new(), execution_target: None, draft: None };
        let (id, command) = if steer { (reaction_id("steer", source, &thread), Command::ThreadSteer(say)) } else { (reaction_id("wake", source, &thread), Command::ThreadSend(say)) };
        match self.record.hub(id, command).await {
            Ok(applied) => {
                let said = |kind: EventKind| applied.events.iter().find(|event| event.kind == kind && event.row.id == thread.as_str()).and_then(|event| event.detail["message"].as_str()).map(str::to_owned);
                if steer {
                    if let Some(message) = said(EventKind::ThreadSteered) {
                        self.stale_work.steer_sent(&thread, &message, advisory.clone());
                    }
                } else {
                    match said(EventKind::ThreadMessageQueued) {
                        Some(message) => self.stale_work.mark_wake(&thread, depth, &message, now),
                        // Done before (a hub started again): what it queued
                        // is not known, so its next turn is taken as the wake.
                        None => self.stale_work.mark_inherited(&thread, depth, now),
                    }
                }
                self.stale_work.told_change(&thread, &advisory);
                self.stale_work.guard.record_dispatched_in(Some(&change.project), source, &action, now);
            }
            Err(_) => {
                self.stale_work.unmark(&thread, was);
                advise(&mut self.stale_work);
            }
        }
        false
    }
}

impl Runner {
    /// Wakes each of `threads` once (HM-15b, `S04`), whose turn just
    /// completed while a high change held back by its steer cooldown or
    /// burst cap still waits for its next turn ([`crate::stale_work::PendingAdvisory::wake_on_turn_end`]).
    /// Read fresh and failing closed ([`crate::stale_work::turn_end_wake_target`]):
    /// a thread no longer at rest with an empty queue, archived, parked, a
    /// contact's, finished or long idle, or of a project that no longer
    /// reacts, is not woken, and what waits stays for its next turn. Each
    /// waiting change is checked against the thread's walls again, and one
    /// it may not see is dropped. A thread whose last turn was a stale wake
    /// of the planner's (remembered here, or kept in the record, HM-16) is
    /// not woken either, unless what waits reverses a decision it was told
    /// live ([`crate::stale_work::ReactiveStaleWork::turn_end_reversal`]),
    /// nor is one past the burst caps (the workspace's and its project's):
    /// what waits stays for its next turn.
    /// Nor is one whose carry-on of the hub's own waits to run
    /// ([`carry_on_takes_turn_end_wake`], M5): that carry-on is handed what
    /// waits. Otherwise one message of the hub's (`turn-end-stale-wake:{thread}:{rev}`)
    /// tells it what waits, what it is woken for first, as far as there is
    /// room ([`crate::stale_work::format_turn_end_wake`]), its newest notice
    /// ending in [`crate::stale_work::WAKE_NOTICE_TAIL`]; the turn it starts
    /// is reacted work (depth 1), and the wake counts in the guard as any
    /// other. What was left out waits for its next turn, not told yet;
    /// refused, all that was taken does.
    pub(super) async fn turn_end_stale_wakes(&mut self, threads: Vec<ThreadId>) {
        use crate::stale_work::{turn_end_wake_target, StaleSourceKind};
        let now = self.clock.now();
        for thread in threads {
            if !self.stale_work.wakes_on_turn_end(&thread) {
                continue;
            }
            if carry_on_takes_turn_end_wake(&mut self.stale_work, &self.again, &thread) {
                continue;
            }
            let pending = self.stale_work.pending_for(&thread).to_vec();
            let sources: Vec<_> = pending.iter().map(|advisory| advisory.source_event()).collect();
            let (id, asked) = (thread.clone(), sources);
            let target = match self.record.read(move |store| turn_end_wake_target(store, &id, &asked, now)).await {
                Ok(Some(target)) => target,
                Ok(None) => {
                    self.stale_work.clear_turn_end_wake(&thread);
                    continue;
                }
                Err(why) => {
                    eprintln!("pill-hub: thread {thread} was not woken for stale work as its turn ended: {why}");
                    self.stale_work.clear_turn_end_wake(&thread);
                    continue;
                }
            };
            let walled: Vec<(StaleSourceKind, String)> = target.walled.iter().filter_map(|at| pending.get(*at)).map(|advisory| (advisory.kind, advisory.source_id.clone())).collect();
            if !walled.is_empty() {
                self.stale_work.drop_walled(&thread, &walled);
            }
            if !self.stale_work.wakes_on_turn_end(&thread) {
                continue;
            }
            // Its last turn a stale wake, as the record keeps it (HM-16,
            // across a restart) or as this hub remembers waking it.
            let woken_last = target.last_turn_was_stale_wake || (target.turn_by_hub && self.stale_work.guard.was_stale_woken(&thread, now));
            // Never woken twice in a row, but for a decision that reverses one
            // it was told live: left at rest it would stay on the reversed
            // one (HiveBench `S04`). The burst caps hold all the same, and
            // so does its own cap on such wakes.
            let held = woken_last && !self.stale_work.turn_end_reversal(&thread, now);
            if held || self.stale_work.guard.wake_burst_capped(&target.project, now) {
                self.stale_work.clear_turn_end_wake(&thread);
                continue;
            }
            let list = self.stale_work.take_pending(&thread);
            let Some((wake, rev)) = self.stale_work.turn_end_wake(&thread, &list).and_then(|wake| wake.woke().map(|woke| woke.rev).map(|rev| (wake, rev))) else {
                self.stale_work.restore_pending(&thread, list);
                continue;
            };
            let say = pill_proto::command::ThreadText { thread: thread.clone(), text: wake.text.clone(), mentions: Vec::new(), execution_target: None, draft: None };
            let id = format!("turn-end-stale-wake:{thread}:{rev}");
            match self.record.hub(id, Command::ThreadSend(say)).await {
                Ok(applied) => {
                    let queued = applied.events.iter().find(|event| event.kind == EventKind::ThreadMessageQueued && event.row.id == thread.as_str()).and_then(|event| event.detail["message"].as_str()).map(str::to_owned);
                    match queued {
                        Some(message) => self.stale_work.mark_wake(&thread, 1, &message, now),
                        // Done before (a hub started again): its next turn
                        // is taken as the wake.
                        None => self.stale_work.mark_inherited(&thread, 1, now),
                    }
                    self.stale_work.turn_end_woken(&target.project, &thread, wake, now);
                }
                Err(why) => {
                    eprintln!("pill-hub: thread {thread} was not woken for stale work as its turn ended: {why:?}");
                    self.stale_work.restore_pending(&thread, list);
                }
            }
        }
    }

    /// A hub carry-on (an `AGAIN` id, [`Runner::carry_on_flight`]) whose
    /// turn ended at `seq` failed (not stopped) or was cut before its harness
    /// wrote anything, with no queued message of its own to put back (HM-15b,
    /// HM-4b): what it was handed (its project pulse or delta, its
    /// relevance told-set, its stale-work advisories) is taken back under
    /// its id, so whatever runs next (a hold's run again, a cut's or a
    /// resume's carry-on, the thread's next message) is told it again. The
    /// carry-on is let go at any end of its own turn.
    pub(super) async fn carry_on_unwritten(&mut self, thread: &ThreadId, seq: u64, outcome: TurnOutcome, how: Option<wire::TurnEnd>, error: Option<&str>, unanswered: bool) {
        let Some((carry_on, after)) = self.carry_on_flight.get(thread).cloned() else { return };
        // An end of a turn from before it was handed is not its own.
        if seq <= after {
            return;
        }
        self.carry_on_flight.remove(thread);
        // Failed (never stopped), or cut under it (a node or engine that
        // went down, a turn that never began): either way, run again.
        let runs_again = (outcome == TurnOutcome::Failed && how != Some(wire::TurnEnd::Stopped)) || how == Some(wire::TurnEnd::Cut);
        if unanswered || !runs_again {
            return;
        }
        let started = self.transcripts.view(thread).map_or(0, |view| view.started_seq);
        let (transcripts, id, error) = (self.transcripts.clone(), thread.clone(), error.map(str::to_owned));
        let wrote = tokio::task::spawn_blocking(move || turn_has_harness_output(&transcripts, &id, started, seq, error.as_deref())).await.unwrap_or(true);
        if !wrote {
            self.unsee_project_pulse(thread, &carry_on);
        }
    }
}

/// Whether a carry-on of the hub's own waits to run for `thread`
/// ([`Runner::again`]: a cut's, a held turn's run again) as its turn ends
/// with a change kept to wake it (HM-15b M5): that carry-on is its next
/// turn, and is handed what waits, so no wake of its own is sent besides.
/// The wake is let go ([`crate::stale_work::ReactiveStaleWork::clear_turn_end_wake`]);
/// what waits stays queued for the carry-on.
pub(super) fn carry_on_takes_turn_end_wake(stale_work: &mut crate::stale_work::ReactiveStaleWork, again: &HashMap<ThreadId, QueuedMessage>, thread: &ThreadId) -> bool {
    if !again.contains_key(thread) {
        return false;
    }
    stale_work.clear_turn_end_wake(thread);
    true
}

/// What a thread's turn was run again for from the end its node shows, once
/// a restart lost the carry-on that said so: as it was kept with that end
/// (`kept_kind`, [`KeptResume::kind`]), never read again from its words. One
/// an earlier hub kept says none, and is read from that end's `error`, in
/// the order its end was as it was told ([`Runner::take_mark`]): a
/// refused sign-in is run again on this count only when Pill's gateway was
/// away, whatever passing words come with it.
pub(super) fn reconcile_resume_kind(kept_kind: Option<ResumeKind>, error: Option<&str>) -> ResumeKind {
    if let Some(kind) = kept_kind {
        return kind;
    }
    match error {
        Some(error) if gateway_transient_auth_refusal(error) => ResumeKind::GatewayAuth,
        Some(error) if transient_resume(error) => ResumeKind::of(error),
        Some(error) if file_decode_refusal(error) => ResumeKind::FileDecode,
        Some(error) if content_blocked(error) => ResumeKind::ContentBlocked,
        _ => ResumeKind::Provider,
    }
}

/// Whether a thread's turn, its carry-on lost with a restart, was taken up
/// after a cut or a crash ([`Runner::resume_crash`]), and so is told to pick
/// up ([`Config::carry_on`]), not what it was run again for
/// ([`reconcile_resume_kind`]). A cut always was. A crash keeps no kind with
/// its end ([`crash_step`]): one kept with a kind (`kept_kind`) was run again
/// for that, whatever its `error` says; with none, its error is read, as its
/// end was when it was told.
pub(super) fn reconcile_carry_on_is_crash(outcome: Option<TurnOutcome>, kept_kind: Option<ResumeKind>, error: Option<&str>) -> bool {
    outcome == Some(TurnOutcome::Interrupted)
        || (kept_kind.is_none() && error.is_some_and(|error| !transient_resume(error) && !file_decode_refusal(error) && !content_blocked(error) && is_unplanned_crash(error)))
}

/// What is kept on disk for a run again after a passing fault, the
/// `attempt`th in a row, from the end at `seq`, for `kind`: the count, end
/// and kind of runs again, and whatever else `kept` held (HC-R2's crash
/// counters: crashes with no progress, the progress mark, the last crash and
/// the total), so a passing fault never resets a crash budget.
pub(super) fn transient_resume_kept(kept: Option<KeptResume>, attempt: u8, seq: u64, kind: ResumeKind) -> KeptResume {
    KeptResume { count: attempt, seq, kind: Some(kind), ..kept.unwrap_or_default() }
}

/// Whether a handoff's first turn failed for its native resume (NH-3,
/// Review 1 P2-6): never a limit, a rate, a sign-in or a passing fault of
/// the gateway's, which their own paths take up; an error that names the
/// session or conversation it could not go on from.
pub(super) fn resume_failure(error: &str) -> bool {
    if retryable(error) || signin_refused(error) || transient_resume(error) || gateway_transient_auth_refusal(error) || context_overflow(error) {
        return false;
    }
    let lower = error.to_ascii_lowercase();
    ["session", "conversation", "resume"].iter().any(|word| lower.contains(word))
}

/// Whether a message refused for the drain cap goes again now one of its
/// thread's slots is done draining (NH-3, Review 2 P2-9): never while its
/// harness's watch waits out a limit or an outage for it.
pub(super) fn drain_cap_retry(watch: &crate::limit_watch::LimitWatch, thread: &ThreadId) -> bool {
    !watch.is_watching(thread) && !watch.is_outage_parked(thread)
}

/// Whether a thread whose node is back is idle enough for the handoff
/// entries an earlier run of the hub left running to be closed (NH-2 R1
/// minor #13, Review 1 P2-10): no handoff of this run pending, not swept
/// already, nothing busy at the hub, and no turn open or running as its
/// transcript or its node says.
pub(super) fn sweeps_as_idle(view: &ThreadView, pending: bool, swept: bool, busy: bool) -> bool {
    !pending && !swept && !busy && !view.turn_open && view.live != Some(wire::LiveState::Running)
}

/// Whether what a same-harness handoff still owes a thread is paid now
/// (NH-2 R2 note #3): it was owed, and a fork or a fresh sandbox's
/// carry-over starts its harness afresh with the conversation, or a
/// handoff of it settled done (as found by the sweep, or as it settles).
pub(super) fn handoff_debt_paid(owed: bool, fresh_with_history: bool, settled_done: bool) -> bool {
    owed && (fresh_with_history || settled_done)
}

/// The rows a node going away acts on ([`Runner::on_away`]): the running
/// threads it runs (`runs_here`), in the order of their ids, as a read of
/// every thread had them.
pub(super) fn running_on_node(running: Vec<Thread>, runs_here: impl Fn(&ThreadId) -> bool) -> Vec<Thread> {
    let mut rows: Vec<Thread> = running.into_iter().filter(|row| row.state == ThreadState::Running && runs_here(&row.id)).collect();
    rows.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    rows
}

/// Whether a node's going away at `since` is settled now
/// ([`Runner::on_away`]): it is still away, and from then. A node that came
/// back since, even if it has gone again, went away anew, with its own
/// time. Settled, it is no longer kept as away (`away`).
pub(super) fn settle_away(away: &mut HashMap<NodeId, Millis>, node: &NodeId, since: Millis, connected: bool) -> bool {
    if connected || away.get(node) != Some(&since) {
        return false;
    }
    away.remove(node);
    true
}

/// The nodes and sandbox links set away as the hub starts
/// ([`Runner::away_at_start`]): each that runs a turn running in the record
/// (`runners`, one per such turn), is not connected, and is not away
/// already, once and in order.
pub(super) fn gone_at_start(runners: impl IntoIterator<Item = NodeId>, connected: impl Fn(&NodeId) -> bool, away: &HashMap<NodeId, Millis>) -> std::collections::BTreeSet<NodeId> {
    runners.into_iter().filter(|node| !away.contains_key(node) && !connected(node)).collect()
}

/// What [`Runner::on_away`] knows of one turn running in the record on the
/// node that went away.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct AwayTurn {
    /// A turn shows open there.
    pub open: bool,
    /// Its message was handed to that node, and its turn not yet begun.
    pub handed: bool,
    /// When the record began running it.
    pub running_since: Option<Millis>,
    /// It waits for a node, or for its sandbox to be ready (`NoNodeCheck`).
    pub waiting: bool,
    /// Its cloud sandbox was put to sleep by the hub, or is being woken.
    pub resting: bool,
}

/// What [`Runner::on_away`] does with one turn running on a node that
/// stayed away as long as it may.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AwayVerdict {
    /// It ran there, or was handed there: ended as interrupted.
    Reap,
    /// Never there, and something else already sees it through (a newer
    /// dispatch, the wait for a node, the sandbox's wake): left be.
    Spare,
    /// Never there, and nothing sees it through: left be, and dispatched
    /// again so it wakes its sandbox or waits for a node rather than being
    /// stranded.
    Dispatch,
}

/// Whether a turn running in the record on a node away since `since` is
/// that node's to end ([`AwayVerdict::Reap`]). A turn open there, or one
/// whose message was handed there and not begun, is (HC-R2 C6, FU-2). One
/// never there is not when it began after the node went (an idle sandbox
/// put to sleep, a message arriving within the away wait), waits for a
/// node or a sandbox's wake, rests in a sandbox the hub put to sleep or is
/// waking, or the node has not been away a whole away wait by the hub's
/// clock.
pub(super) fn away_verdict(turn: AwayTurn, since: Millis, now: Millis, away_ms: u64) -> AwayVerdict {
    if turn.open || turn.handed {
        return AwayVerdict::Reap;
    }
    let started_after = turn.running_since.is_some_and(|started| started > since);
    // Not a whole away wait since the node went, by the hub's clock (a turn
    // begun after is spared above). The check itself comes on a monotonic
    // timer, so this holds only when the wall clock stepped back since.
    let early = now.saturating_sub(since) < i64::try_from(away_ms).unwrap_or(i64::MAX);
    if !(started_after || turn.waiting || turn.resting || early) {
        return AwayVerdict::Reap;
    }
    // Dispatched after the node went, or waiting already: something sees
    // it through. Begun before (held behind the node's closing, say): sent
    // again, so it is never stranded.
    if started_after || turn.waiting {
        AwayVerdict::Spare
    } else {
        AwayVerdict::Dispatch
    }
}

/// Whether a thread's running turn was handed to `node` and not begun
/// there: the hand-off kept in memory (`handed`: where to, and for which
/// turn) is to that node for this turn ([`super::dispatch::handed_for`]), or
/// the message kept as last handed is its queue's head or was kept for this
/// very turn (HC-R2 FU-2). One kept from an earlier turn on that node, not
/// yet let go as it ended, says nothing of this one.
pub(super) fn handed_to(node: &NodeId, handed: Option<(&NodeId, Option<&str>)>, view: &ThreadView, row: &Thread) -> bool {
    if view.turn_open {
        return false;
    }
    if handed.is_some_and(|(to, turn)| to == node && super::dispatch::handed_for(turn, row.turn.as_ref().map(|turn| turn.as_str()))) {
        return true;
    }
    let (sent_turn, message) = sent_parts(&view.sent);
    if message.is_empty() {
        return false;
    }
    let head = row.queued.first().is_some_and(|first| first.id == message);
    let this_turn = sent_turn.is_some() && sent_turn == row.turn.as_ref().map(|turn| turn.as_str());
    head || this_turn
}

/// The threads whose wait for a turn was cancelled and that rest still, as
/// the record says ([`Runner::rebuild_rests`]). A cancelled wait leaves its
/// thread asleep, and its project stopping parks it: in any other state
/// what it waited with is a stop's kept notice, or a turn is coming
/// already, or none may.
pub(super) fn rests_of(store: &SqliteStore) -> Result<Vec<ThreadId>, StoreError> {
    let mut resting = Vec::new();
    for row in store.threads_with_queued()? {
        if !matches!(row.state, ThreadState::Asleep | ThreadState::Parked) {
            continue;
        }
        let Some(cancelled_at) = row.wait_cancelled_at else { continue };
        let entry = RowRef::new(RowKind::QueueEntry, pill_proto::Runner::Thread { thread: row.id.clone() }.key());
        let cancels = store.events_of_kinds(&entry, &[EventKind::QueueCancelled])?;
        let since = store.events_of_kinds(&RowRef::new(RowKind::Thread, row.id.as_str()), &RESTS_SINCE)?;
        if rests_since_cancel(cancelled_at, &cancels, &since) {
            resting.push(row.id);
        }
    }
    Ok(resting)
}

/// The events of a thread [`rests_since_cancel`] judges by.
const RESTS_SINCE: [EventKind; 6] = [EventKind::ThreadMessageQueued, EventKind::ThreadPeerAsked, EventKind::ThreadPeerAnswered, EventKind::ThreadPeerUnanswered, EventKind::ThreadQueued, EventKind::TurnEnded];

/// Whether a thread whose wait was cancelled at `cancelled_at`
/// (`Thread::wait_cancelled_at`) is at rest still: nothing new was queued
/// for it since, and it was not put back in the queue, as the runner lets
/// go of a rest while it runs (a turn that ran takes `cancelled_at` itself
/// away). Told by the record's events, `cancels` of its place in the queue
/// and `since` of the thread, never by its messages' own times: a channel's
/// are its provider's, which may be behind the hub's clock or ahead of it.
/// By the order of the events where the cancel's is kept, for one queued in
/// the same millisecond; by their times once it was let go of (its row is
/// gone from the record, so its history goes in time).
///
/// Not for a stop that kept a notice of the hub's own, which says
/// `wait_cancelled_at` too: a hold on disk keeps that one, and lets it go
/// ([`Runner::stop_keeps_notice`]).
pub(super) fn rests_since_cancel(cancelled_at: Millis, cancels: &[Event], since: &[Event]) -> bool {
    if since.iter().any(|event| event.kind == EventKind::TurnEnded && event.at == cancelled_at && event.detail.get("kept_notice").is_some()) {
        return false;
    }
    let cancel = cancels.iter().rev().find(|event| event.at == cancelled_at && event.detail.get("why").is_none());
    !since.iter().any(|event| {
        let later = cancel.map_or(event.at > cancelled_at, |cancel| event.seq > cancel.seq);
        later
            && match event.kind {
                EventKind::ThreadQueued => true,
                // One the hub put back itself after its turn failed is
                // nothing new.
                EventKind::ThreadMessageQueued => !matches!(&event.cause, Cause::Command { id } if id.starts_with(REQUEUE_FAILED)),
                // Another thread's question, or what came back for one of
                // its own, queued for a turn of it says so itself: never
                // one put into a turn, or withdrawn.
                EventKind::ThreadPeerAsked | EventKind::ThreadPeerAnswered | EventKind::ThreadPeerUnanswered => event.detail["queued"] == true,
                _ => false,
            }
    })
}

/// What holds an idle queued thread back from the stale sweep, as the
/// runner knows it ([`classify_idle_queued`]).
#[derive(Debug, Default)]
pub(super) struct IdleHolds<'a> {
    /// Put to rest on purpose (`sweep_rested`).
    pub rested: bool,
    /// An admission waiting to be read again (`want_held`).
    pub want_held: bool,
    /// An ask of its own blocks it (`blocked`).
    pub blocked: bool,
    /// A carry-on kept to go ahead of its queue (`again`).
    pub again: Option<&'a QueuedMessage>,
    /// The message refused for it (`refused`).
    pub refused: Option<&'a str>,
    /// The message refused for it for where its target says it runs, in a
    /// way that lasts (`placement_refused`): never lifted for a wedged
    /// check-in.
    pub placement_refused: Option<&'a str>,
    /// The message parked for its cloud sandbox (`sandbox_parked`), woken
    /// for on its own backoff: never lifted for a wedged check-in either.
    pub sandbox_parked: Option<&'a str>,
    /// The failed message its worker's fence left queued
    /// (`fenced_refused`): never lifted for a wedged check-in either.
    pub fenced_refused: Option<&'a str>,
    /// The message refused as its cloud sandbox could not be started
    /// (`sandbox_start_refused`): never lifted for a wedged check-in either.
    pub sandbox_start_refused: Option<&'a str>,
    /// The message refused for what its thread runs on (`runs_refused`):
    /// never lifted for a wedged check-in either, as the next would fail the
    /// same.
    pub runs_refused: Option<&'a str>,
    /// Its cut turn is still to be taken up
    /// ([`Runner::awaits_cut_recovery`]), ahead of the message refused for
    /// it: never lifted for a wedged check-in either.
    pub cut_recovery: bool,
    /// A limit's watch holds it, or an outage parked it.
    pub limit_parked: bool,
    /// The head the sweep asked a turn for last (`swept_idle`).
    pub swept: Option<&'a str>,
    /// Its gathering: the head it gathers behind, and whether gathered.
    pub gathering: Option<&'a (String, bool)>,
}

/// What the stale sweep does with an idle queued thread.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum IdleSweep {
    /// Left be.
    Skip,
    /// Its head still gathers and no timer is armed for it: `want()` arms one.
    ArmGather,
    /// Asked for, once for this head: stranded with nothing holding it.
    Rescue { head: String, at: Millis },
}

/// The stale sweep's choice for one thread with messages queued
/// ([`Runner::sweep_idle_thread`]), before its kept hold is read. Never a
/// row written after the newest revision the runner took in the events of
/// (`seen_rev`): its own events, still on their way, say what was done to
/// it (taken out of the queue, restored, stopped). Only a warm or asleep
/// thread, never one parked. Its head is `want()`'s: a carry-on ahead of
/// the queue, else the queue's first.
pub(super) fn classify_idle_queued(row: &Thread, seen_rev: pill_proto::Revision, holds: &IdleHolds<'_>, now: Millis, gather_ms: u64) -> IdleSweep {
    if row.rev > seen_rev || !matches!(row.state, ThreadState::Warm | ThreadState::Asleep) {
        return IdleSweep::Skip;
    }
    if holds.rested || holds.want_held || holds.blocked {
        return IdleSweep::Skip;
    }
    let Some(first) = holds.again.or(row.queued.first()) else {
        return IdleSweep::Skip;
    };
    let lasting = [holds.placement_refused, holds.sandbox_parked, holds.fenced_refused, holds.sandbox_start_refused, holds.runs_refused].contains(&Some(first.id.as_str())) || holds.cut_recovery;
    if holds.refused == Some(first.id.as_str()) && !wedged_lift(row, holds.limit_parked, lasting) {
        return IdleSweep::Skip;
    }
    // Asked for once already: its head has not moved since.
    if holds.swept == Some(first.id.as_str()) {
        return IdleSweep::Skip;
    }
    let wait = if holds.again.is_some() { Duration::ZERO } else { super::dispatch::remaining_gather_wait(&row.queued, now, gather_ms) };
    if wait.is_zero() {
        return IdleSweep::Rescue { head: first.id.clone(), at: first.at };
    }
    if holds.gathering.is_some_and(|(head, ready)| head == &first.id && !ready) {
        IdleSweep::Skip
    } else {
        IdleSweep::ArmGather
    }
}

/// A batch of changes stale work reacts to, handed to the runner's one
/// stale-work task ([`Runner::enqueue_stale_work`]): the changes, when they
/// were taken up, the requests the runner's turns started with (HM-15b), as
/// the runner held them then, and the newest batch number it holds
/// ([`StaleFlight`]).
pub struct StaleBatch {
    pub changes: Vec<crate::stale_work::NotedChange>,
    pub now: Millis,
    pub remembered: Arc<crate::stale_work::RememberedRequests>,
    pub through: u64,
}

/// How many changes of a batch are planned between two yields
/// ([`Runner::apply_stale_work`]).
const STALE_CHANGES_PER_YIELD: usize = 16;

/// One change as the stale-work task prepared it: read against the record,
/// and its matches ranked once, the walled ones left out, held to what one
/// change and one batch prepare ([`settle_matches`]; none for work a thread
/// took on, planned on its narrow view instead).
#[derive(Clone, Debug)]
pub struct PreparedChange {
    pub change: crate::stale_work::ReadChange,
    pub ranked: Vec<(crate::stale_work::StaleMatch, bool)>,
}

/// What the stale-work task prepared of a burst of batches
/// ([`prepare_stale_work`]): each project's view read once, each project's
/// narrow view for work taken on, each change with a match, and the newest
/// batch it read (`through`), told even when nothing is left to plan.
#[derive(Clone, Debug, Default)]
pub struct PreparedStaleWork {
    pub projects: HashMap<pill_proto::ProjectId, crate::stale_work::ProjectView>,
    pub work_views: HashMap<pill_proto::ProjectId, crate::stale_work::ProjectView>,
    pub changes: Vec<PreparedChange>,
    pub through: u64,
}

/// The runner's stale work off its loop, as the loop keeps it: the task's
/// line, the batches handed to it and those it is done with (each counted
/// from 1), the wakes held behind batches still out, and the threads
/// forgotten while batches were out. A change was planned in the order it
/// came when changes were read on the loop: a wake (a turn's end, or one a
/// change itself makes) never went out ahead of a change that came before
/// it. So a wake made while a batch handed off before it is out waits for
/// that batch, and goes once it is planned (itm_01MA8M4JMC4979MS45F7F0WWBG).
#[derive(Default)]
pub struct StaleFlight {
    pub(super) worker: Option<mpsc::UnboundedSender<StaleBatch>>,
    pub(super) enqueued: u64,
    pub(super) applied: u64,
    held_wakes: Vec<HeldWake>,
    /// Each thread archived or removed while batches were out, and the
    /// newest out then: a change of one of those is told it never.
    pub(super) forgotten_at: HashMap<ThreadId, u64>,
    pub(super) pause: Arc<StaleWorkPause>,
}

/// A wake held behind the batches out when it was made
/// ([`StaleFlight`]): its thread, the newest batch out then, and whether it
/// wakes only after a turn that completed (a turn's end, or a change kept
/// for a running thread's end) or a thread at rest whatever its last turn
/// (an idle wake a change made, held instead of sent).
#[derive(Clone, Debug, PartialEq, Eq)]
struct HeldWake {
    thread: ThreadId,
    after: u64,
    needs_completed: bool,
}

impl StaleFlight {
    /// One whose task stops at `pause` ([`StaleWorkPause`]).
    pub fn new(pause: Arc<StaleWorkPause>) -> StaleFlight {
        StaleFlight { pause, ..StaleFlight::default() }
    }

    /// Whether a batch handed off is not done yet.
    pub(super) fn out(&self) -> bool {
        self.applied < self.enqueued
    }

    /// The number of the next batch, handed off now.
    pub(super) fn next_batch(&mut self) -> u64 {
        self.enqueued += 1;
        self.pause.progress(self.enqueued, self.applied);
        self.enqueued
    }

    /// Of `threads`, whose turn just completed with a wake to make, those
    /// to wake now: none while a batch is out, each held until it is done
    /// ([`StaleFlight::applied_through`]).
    pub(super) fn hold_turn_end_wakes(&mut self, threads: Vec<ThreadId>) -> Vec<ThreadId> {
        if !self.out() {
            return threads;
        }
        self.hold_wakes(threads.into_iter().map(|thread| (thread, true)).collect());
        Vec::new()
    }

    /// Holds each of `wakes` (its thread, and whether it needs a completed
    /// turn) behind every batch out now. A thread already held waits for
    /// these too, and needs a completed turn only if both do.
    pub(super) fn hold_wakes(&mut self, wakes: Vec<(ThreadId, bool)>) {
        let after = self.enqueued;
        for (thread, needs_completed) in wakes {
            match self.held_wakes.iter_mut().find(|held| held.thread == thread) {
                Some(held) => {
                    held.after = after;
                    held.needs_completed &= needs_completed;
                }
                None => self.held_wakes.push(HeldWake { thread, after, needs_completed }),
            }
        }
    }

    /// Whether a wake for `thread` is held.
    pub(super) fn is_held(&self, thread: &ThreadId) -> bool {
        self.held_wakes.iter().any(|held| &held.thread == thread)
    }

    /// No wake waits for `thread` any more: a new turn started, or its turn
    /// ended other than completed.
    pub(super) fn unhold(&mut self, thread: &ThreadId) {
        self.held_wakes.retain(|held| &held.thread != thread);
    }

    /// `thread` was archived or removed: no wake waits for it, and no change
    /// out now is told to it.
    pub(super) fn forget(&mut self, thread: &ThreadId) {
        self.unhold(thread);
        if self.out() {
            self.forgotten_at.insert(thread.clone(), self.enqueued);
        }
    }

    /// The batches through `through` are done: the wakes that waited for
    /// them, in the order they were held, each with whether it needs a
    /// completed turn.
    pub(super) fn applied_through(&mut self, through: u64) -> Vec<(ThreadId, bool)> {
        self.applied = self.applied.max(through);
        self.pause.progress(self.enqueued, self.applied);
        let applied = self.applied;
        self.forgotten_at.retain(|_, at| *at > applied);
        let (due, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held_wakes).into_iter().partition(|held| held.after <= applied);
        self.held_wakes = held;
        due.into_iter().map(|held| (held.thread, held.needs_completed)).collect()
    }

    /// The task had stopped, the batches through `lost` with it: they count
    /// as done, and a wake held for them waits for the next batch instead
    /// (handed to the task started again).
    pub(super) fn lost_through(&mut self, lost: u64) {
        self.applied = self.applied.max(lost);
        self.pause.progress(self.enqueued, self.applied);
        let next = lost + 1;
        for held in &mut self.held_wakes {
            if held.after <= lost {
                held.after = next;
            }
        }
        self.forgotten_at.retain(|_, at| *at > lost);
    }
}

/// Adds a wake of `thread` to `wakes`: one already there needs a completed
/// turn only if both do.
fn add_wake(wakes: &mut Vec<(ThreadId, bool)>, thread: ThreadId, needs_completed: bool) {
    match wakes.iter_mut().find(|(held, _)| *held == thread) {
        Some((_, needs)) => *needs &= needs_completed,
        None => wakes.push((thread, needs_completed)),
    }
}

/// A thread a change matched, as it is now ([`Runner::apply_stale_work`]):
/// its row, unless it is gone, archived, parked, no longer of the change's
/// project, a contact's conversation, or forgotten after the change was
/// handed off the loop.
fn open_target<'a>(change: &crate::stale_work::ReadChange, forgotten_at: &HashMap<ThreadId, u64>, thread: &ThreadId, row: Option<&'a Thread>) -> Option<&'a Thread> {
    if forgotten_at.get(thread).is_some_and(|at| change.seq <= *at) {
        return None;
    }
    let row = row?;
    if matches!(row.state, ThreadState::Archived | ThreadState::Parked) || row.project.as_ref() != Some(&change.project) || crate::stale_work::contact_owned(row) {
        return None;
    }
    Some(row)
}

/// Where the runner's stale-work task stops before it tells what it
/// prepared, while held, and how far the runner's stale work has gone: one
/// per hub, for tests to hold a change between its read and its plan
/// (`hold`, `paused`, `release_one`, `release`) and to know which batch is
/// held (`enqueued`, `applied`, `until`). Not held, it costs one atomic
/// read.
#[doc(hidden)]
#[derive(Default)]
pub struct StaleWorkPause {
    held: std::sync::atomic::AtomicBool,
    /// Batches let through while held, and the task's stops waiting now.
    gate: std::sync::Mutex<PauseGate>,
    enqueued: std::sync::atomic::AtomicU64,
    applied: std::sync::atomic::AtomicU64,
    changed: tokio::sync::Notify,
}

#[derive(Default)]
struct PauseGate {
    permits: usize,
    waiting: usize,
}

impl StaleWorkPause {
    fn gate(&self) -> std::sync::MutexGuard<'_, PauseGate> {
        self.gate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn is_held(&self) -> bool {
        self.held.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The task stops at its next batch, once read.
    pub fn hold(&self) {
        self.held.store(true, std::sync::atomic::Ordering::SeqCst);
        self.changed.notify_waiters();
    }

    /// The task goes on, and stops no more.
    pub fn release(&self) {
        self.held.store(false, std::sync::atomic::Ordering::SeqCst);
        self.gate().permits = 0;
        self.changed.notify_waiters();
    }

    /// One batch goes on (the one stopped now, else the next to stop); the
    /// task stops again at the one after.
    pub fn release_one(&self) {
        self.gate().permits += 1;
        self.changed.notify_waiters();
    }

    /// Whether the task waits now.
    pub fn is_paused(&self) -> bool {
        self.gate().waiting > 0
    }

    /// The batches handed to the task so far.
    pub fn enqueued(&self) -> u64 {
        self.enqueued.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// The batches planned so far.
    pub fn applied(&self) -> u64 {
        self.applied.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Once `done` holds of (`enqueued`, `applied`, `is_paused`).
    pub async fn until(&self, done: impl Fn(u64, u64, bool) -> bool) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if done(self.enqueued(), self.applied(), self.is_paused()) {
                return;
            }
            changed.await;
        }
    }

    /// Once the task waits.
    pub async fn paused(&self) {
        self.until(|_, _, paused| paused).await;
    }

    /// The runner's stale work has gone this far.
    fn progress(&self, enqueued: u64, applied: u64) {
        self.enqueued.store(enqueued, std::sync::atomic::Ordering::SeqCst);
        self.applied.store(applied, std::sync::atomic::Ordering::SeqCst);
        self.changed.notify_waiters();
    }

    /// Where the task stops while held, until let through.
    async fn checkpoint(&self) {
        if !self.is_held() {
            return;
        }
        let mut counted = false;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut gate = self.gate();
                let held = self.is_held();
                if !held || gate.permits > 0 {
                    if held {
                        gate.permits -= 1;
                    }
                    if counted {
                        gate.waiting -= 1;
                    }
                    drop(gate);
                    self.changed.notify_waiters();
                    return;
                }
                if !counted {
                    gate.waiting += 1;
                    counted = true;
                    drop(gate);
                    self.changed.notify_waiters();
                }
            }
            changed.await;
        }
    }
}

/// Starts the runner's one stale-work task ([`stale_worker`]), reading
/// `record` and telling the runner through `runner`: held weakly, so the
/// task never keeps the runner's line open, and ends once the runner drops
/// the sender this gives (or is gone).
fn spawn_stale_worker(record: Record, runner: mpsc::WeakUnboundedSender<Msg>, pause: Arc<StaleWorkPause>) -> mpsc::UnboundedSender<StaleBatch> {
    let (tx, rx) = mpsc::unbounded_channel::<StaleBatch>();
    tokio::spawn(stale_worker(
        rx,
        move |batch| {
            let record = record.clone();
            async move { prepare_stale_work(&record, batch).await }
        },
        runner,
        pause,
    ));
    tx
}

/// The stale-work task: one batch at a time, every batch that came while
/// the last was read taken with the next as one ([`coalesce`]), so a burst
/// is read once per project; what `prepare` makes of it is sent to the
/// runner with the newest batch it read, even nothing (so turn-end wakes
/// held behind it go). A `prepare` that panics prepares nothing, and the
/// task goes on. Ends when the runner drops its sender, or is gone.
async fn stale_worker<F, Fut>(mut rx: mpsc::UnboundedReceiver<StaleBatch>, mut prepare: F, runner: mpsc::WeakUnboundedSender<Msg>, pause: Arc<StaleWorkPause>)
where
    F: FnMut(StaleBatch) -> Fut,
    Fut: std::future::Future<Output = Option<PreparedStaleWork>>,
{
    use futures_util::FutureExt;
    while let Some(first) = rx.recv().await {
        let batch = coalesce(first, &mut rx);
        let through = batch.through;
        let prepared = std::panic::AssertUnwindSafe(prepare(batch)).catch_unwind().await.unwrap_or_else(|_| {
            eprintln!("pill-hub: stale work through batch {through} could not be read (it panicked): nothing of it is planned");
            None
        });
        pause.checkpoint().await;
        let mut prepared = prepared.unwrap_or_default();
        prepared.through = through;
        let Some(runner) = runner.upgrade() else { return };
        if runner.send(Msg::StaleWorkPrepared(Box::new(prepared))).is_err() {
            return;
        }
    }
}

/// `first` and every batch waiting behind it, as one: their changes in the
/// order they came, at the latest time any was taken up, with the latest
/// requests remembered, through the newest batch.
fn coalesce(mut batch: StaleBatch, rx: &mut mpsc::UnboundedReceiver<StaleBatch>) -> StaleBatch {
    while let Ok(more) = rx.try_recv() {
        batch.changes.extend(more.changes);
        batch.now = batch.now.max(more.now);
        batch.remembered = more.remembered;
        batch.through = batch.through.max(more.through);
    }
    batch
}

/// What is left to plan of `prepared` once its walls are read: of each
/// change `asked_by` names, in order, its matches less those `walled` holds
/// for it (every one when the walls could not be read, failing closed), held
/// to what one change prepares ([`crate::stale_work::hold_change`]), and then
/// all of them to what one batch does ([`crate::stale_work::hold_batch`]).
/// Walled ones go first, so none takes the place of one that may be told.
/// How many matches the caps left out.
fn settle_matches(prepared: &mut [PreparedChange], asked_by: &[usize], standings: &HashMap<&pill_proto::ProjectId, crate::stale_work::Standing<'_>>, walled: Result<Vec<std::collections::HashSet<ThreadId>>, crate::record::RecordError>) -> usize {
    use crate::stale_work::{hold_batch, hold_change, BatchChange, MAX_PREPARED_MATCHES_PER_CHANGE};
    if let Err(why) = &walled {
        eprintln!("pill-hub: the walls of what stale work matched were not read: {why}");
    }
    let mut walled = walled.unwrap_or_default().into_iter();
    for at in asked_by {
        match walled.next() {
            Some(walled) => prepared[*at].ranked.retain(|(found, _)| !walled.contains(&found.thread_id)),
            None => prepared[*at].ranked.clear(),
        }
    }
    let mut left_out = 0;
    let mut batch: Vec<BatchChange<'_>> = Vec::new();
    for PreparedChange { change, ranked } in prepared {
        let Some(standing) = standings.get(&change.project) else { continue };
        left_out += hold_change(ranked, standing, MAX_PREPARED_MATCHES_PER_CHANGE);
        batch.push(BatchChange { project: &change.project, standing, ranked });
    }
    left_out + hold_batch(&mut batch)
}

/// Prepares a batch of changes off the runner's loop (Wave HM-9b,
/// itm_01MA8M4JMC4979MS45F7F0WWBG): one read takes every change's source and
/// each project's open threads once ([`crate::stale_work::read_reactive_batch`]);
/// each thread's words are read once and each change ranked against them
/// once ([`crate::stale_work::ProjectRanking`]); then one more read takes the
/// walls of every change's matches alone
/// ([`crate::stale_work::walled_batch`]), and what is left is held to what a
/// change and a batch prepare ([`settle_matches`]). A leader's several claims are one
/// ([`crate::stale_work::newest_work_claims`]). A project that does not
/// react (its memory off, or opted out) is read no further than its row.
/// None when nothing is left to plan.
pub async fn prepare_stale_work(record: &Record, batch: StaleBatch) -> Option<PreparedStaleWork> {
    use crate::stale_work::{hold_change, newest_work_claims, project_words, read_reactive_batch, walled_batch, ProjectRanking, Standing, StaleSourceKind, WallAsk, MAX_WALL_READS_PER_CHANGE};
    let StaleBatch { changes, now, remembered, .. } = batch;
    if changes.is_empty() {
        return None;
    }
    // A batch of work taken on alone (a claim, an item filed claimed, a
    // registration: a Discussion's first message among them) reads each
    // leader's narrow view, by key and by index
    // ([`crate::stale_work::narrow_view`], as a turn's duplicate check
    // does): on the short readers, so the runner never waits behind the
    // long reads of the shared queue to take up the next batch (Latency
    // Wave A3). Any other change reads its project's whole view, there.
    let work_only = changes.iter().all(|noted| crate::stale_work::claims_work(noted.event.kind));
    let read = move |store: &SqliteStore| read_reactive_batch(store, &remembered, &changes, now);
    let read = if work_only { record.read_fast(read).await } else { record.read(read).await };
    let read = match read {
        Ok(read) => read,
        Err(why) => {
            eprintln!("pill-hub: changes were not checked for stale work: {why}");
            return None;
        }
    };
    let crate::stale_work::ReactiveBatch { changes, projects, work_views } = read;
    // Each project's threads read once, for every change of the batch.
    let mut rankings: HashMap<&pill_proto::ProjectId, (ProjectRanking<'_>, Standing<'_>)> = HashMap::new();
    // How many matches the caps left out.
    let mut left_out = 0usize;
    let mut prepared: Vec<PreparedChange> = Vec::new();
    // The walls to read, and the prepared change each is of.
    let mut asks: Vec<WallAsk> = Vec::new();
    let mut asked_by: Vec<usize> = Vec::new();
    for change in newest_work_claims(changes) {
        if change.source.kind() == StaleSourceKind::WorkClaim {
            if work_views.contains_key(&change.project) {
                prepared.push(PreparedChange { change, ranked: Vec::new() });
            }
            continue;
        }
        let Some((project, view)) = projects.get_key_value(&change.project) else { continue };
        // Ranking a large project is work of its own: the hub's other tasks
        // on this worker run between two changes.
        tokio::task::yield_now().await;
        let (ranking, standing) = rankings.entry(project).or_insert_with(|| {
            // The project's own name says nothing of one thread's work
            // (HM-16).
            let ranking = ProjectRanking::new(project, &view.folders, &view.candidates, &project_words(&view.name));
            let standing = Standing { queued: &view.queued, resting: ranking.resting() };
            (ranking, standing)
        });
        let of_role = |thread: &ThreadId| view.roles.get(thread).is_some_and(|role| role.as_ref() == change.only_role.as_ref());
        // Ranked once: the plan is made from these matches, never ranked
        // again without the walled ones (which would weigh words anew and
        // could make a match of a thread whose walls were never read).
        let mut ranked = ranking.rank(&change.source, &change.skip, change.only_role.is_some().then_some(&of_role as &dyn Fn(&ThreadId) -> bool));
        left_out += hold_change(&mut ranked, standing, MAX_WALL_READS_PER_CHANGE);
        if ranked.is_empty() {
            continue;
        }
        asks.push(WallAsk { project: change.project.clone(), source: change.source.clone(), targets: ranked.iter().map(|(found, _)| found.thread_id.clone()).collect() });
        asked_by.push(prepared.len());
        prepared.push(PreparedChange { change, ranked });
    }
    let standings: HashMap<&pill_proto::ProjectId, Standing<'_>> = rankings.into_iter().map(|(project, (_, standing))| (project, standing)).collect();
    if !asks.is_empty() {
        // Walls, for the matches alone, every change's on one state of the
        // record.
        let walled = record.read(move |store| Ok(walled_batch(store, &asks, now))).await;
        left_out += settle_matches(&mut prepared, &asked_by, &standings, walled);
    }
    if left_out > 0 {
        eprintln!("pill-hub: stale work left out {left_out} matches past its caps ({} changes, {} projects)", asked_by.len(), standings.len());
    }
    if prepared.is_empty() {
        return None;
    }
    Some(PreparedStaleWork { projects, work_views, changes: prepared, through: 0 })
}

/// A queued message as the record is asked to queue it again
/// (`hub.steer_folded`): a failed turn's message put back
/// ([`Runner::requeue`]) or a cut turn's carry-on kept for a thread that
/// takes no turn for now ([`Runner::keep_carry_on`]). Everything it came
/// with goes again as it came: its words, its sender, its channel line and
/// sender there, what it answers and each message it joins, its tags, its
/// files, whose run it was (invariant 9), whether `thread.send_attached`
/// wrote it, whose messages it took and when it was sent. `front` and
/// `failed` as [`Runner::requeue`] says.
pub(super) fn folded_back(thread: &ThreadId, message: &QueuedMessage, front: bool, failed: bool) -> SteerFolded {
    // Every field named: one a queued message gains is decided here, never
    // dropped unseen. The record gives it a new id and works out
    // `directed_by` again; `job_ended` and `execution_target` are dropped.
    let QueuedMessage {
        id: _,
        text,
        by,
        at,
        via,
        via_id,
        via_from,
        via_from_name,
        via_unproven,
        via_group,
        via_event,
        attachments,
        mentions,
        via_reply_to,
        via_reply_to_text,
        via_parts,
        from_routine,
        directed_by: _,
        local_key,
        job_ended: _,
        execution_target: _,
        attached,
        opened_file,
        coalesced_ids,
        coalesced_from,
        sender_hold,
        in_transcript,
    } = message;
    SteerFolded {
        thread: thread.clone(),
        text: text.clone(),
        by: by.clone(),
        mentions: mentions.clone(),
        after: None,
        via: via.clone(),
        via_id: via_id.clone(),
        via_from: via_from.clone(),
        via_group: via_group.clone(),
        via_event: *via_event,
        attachments: attachments.clone(),
        front,
        failed,
        via_reply_to: via_reply_to.clone(),
        via_reply_to_text: via_reply_to_text.clone(),
        via_parts: via_parts.clone(),
        via_unproven: *via_unproven,
        via_from_name: via_from_name.clone(),
        // Whose run it was stays so (invariant 9), whatever turn the thread
        // runs by the time it is put back.
        from_routine: from_routine.clone(),
        local_key: *local_key,
        attached: *attached,
        opened_file: *opened_file,
        coalesced_ids: coalesced_ids.clone(),
        coalesced_from: coalesced_from.clone(),
        // So does the hold its sender was under as it wrote it.
        sender_hold: sender_hold.clone(),
        sent_at: Some(*at),
        // Shown already by the turn it is put back from: the turn that takes
        // it again shows it no second time.
        in_transcript: *in_transcript,
    }
}

#[cfg(test)]
mod stale_worker_tests {
    //! itm_01MA8M4JMC4979MS45F7F0WWBG: the runner's one stale-work task
    //! reads one batch at a time, takes every batch that came meanwhile as
    //! one, in order, tells the runner how far it read every time, stops
    //! where a test holds it, and ends with the runner's sender; the loop's
    //! account of the batches out holds turn-end wakes behind them.

    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use pill_proto::{Actor, Cause, Event, EventKind, Revision, RowKind, RowRef, ThreadId};
    use tokio::sync::{mpsc, Semaphore};

    use super::{coalesce, stale_worker, Msg, PreparedStaleWork, StaleBatch, StaleFlight, StaleWorkPause};
    use crate::stale_work::{NotedChange, RememberedRequests};

    /// One read the task made: the changes' seqs, and its time.
    type Read = (Vec<u64>, i64);

    fn change(seq: u64) -> NotedChange {
        let event = Event { seq, rev: Revision(seq), at: seq as i64, actor: Actor::Hub, cause: Cause::Tick, kind: EventKind::WikiWritten, row: RowRef::new(RowKind::WikiPage, "wik_x"), detail: serde_json::Value::Null };
        NotedChange { event, depth: 0, seq }
    }

    /// A batch of changes numbered `seqs`, the batch the last of them.
    fn batch(seqs: &[u64], now: i64) -> StaleBatch {
        StaleBatch { changes: seqs.iter().copied().map(change).collect(), now, remembered: Arc::new(RememberedRequests::default()), through: seqs.iter().copied().max().unwrap_or(0) }
    }

    fn seqs(batch: &StaleBatch) -> Vec<u64> {
        batch.changes.iter().map(|change| change.event.seq).collect()
    }

    fn thread(n: u8) -> ThreadId {
        format!("thr_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    /// The next thing the runner is told: what was prepared, through which
    /// batch.
    async fn told(runner: &mut mpsc::UnboundedReceiver<Msg>) -> PreparedStaleWork {
        match tokio::time::timeout(Duration::from_secs(10), runner.recv()).await.expect("the runner is told").expect("its line is open") {
            Msg::StaleWorkPrepared(prepared) => *prepared,
            _ => panic!("the runner was told something else"),
        }
    }

    /// A batch is prepared from a record: a leader that registered three
    /// times over is prepared once, by its newest; each flagged page has its
    /// own matches alone.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_batch_is_prepared_with_a_leaders_claims_once_and_each_changes_own_matches() {
        use pill_proto::{Command, Envelope, Output};

        let dir = std::env::temp_dir().join(format!("pill-hub-prepare-stale-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(1_800_000_000_000));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let n = std::sync::atomic::AtomicU32::new(0);
        let send = |actor: &Actor, name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let id = format!("c{}", n.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let (record, actor) = (record.clone(), actor.clone());
            async move { record.apply(Envelope::new(id, actor, command)).await.unwrap() }
        };
        let made = |applied: &pill_proto::Applied| match &applied.output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project = made(&send(&me, "project.create", serde_json::json!({ "name": "Orchard" })).await);
        let mut threads: Vec<ThreadId> = Vec::new();
        for title in ["Pears", "Cherries", "Quinces"] {
            threads.push(made(&send(&me, "thread.create", serde_json::json!({ "project": project, "title": title })).await).parse().unwrap());
        }
        let mut events: Vec<Event> = Vec::new();
        for (thread, paths) in [(0, "orchard/pears/rows.md"), (1, "orchard/pears/nets.md"), (2, "orchard/quinces/rows.md")] {
            let actor = Actor::Thread { thread: threads[thread].clone() };
            let times = if thread == 0 { 3 } else { 1 };
            for time in 0..times {
                events.extend(send(&actor, "thread.register", serde_json::json!({ "title": format!("Rows {thread}, take {time}"), "short_desc": "Pruning the rows", "focus_paths": [paths] })).await.events);
            }
        }
        for page in ["pears", "quinces"] {
            events.extend(send(&me, "wiki.write", serde_json::json!({ "project": project, "slug": page, "title": page, "summary": "Rows", "body": "Rows.", "watch_paths": [format!("orchard/{page}")], "change_summary": "Written" })).await.events);
        }
        let changes: Vec<NotedChange> = events.into_iter().filter(|event| crate::stale_work::reacts_to(event.kind)).map(|event| NotedChange { event, depth: 0, seq: 1 }).collect();
        let claims = changes.iter().filter(|change| crate::stale_work::claims_work(change.event.kind)).count();
        assert!(claims >= 5, "the premise: every registration is a claim ({claims})");
        let batch = || StaleBatch { changes: changes.clone(), now: 1_800_000_000_000, remembered: Arc::new(RememberedRequests::default()), through: 1 };

        let prepared = super::prepare_stale_work(&record, batch()).await.expect("something to plan");
        let claimed: Vec<&crate::stale_work::ReadChange> = prepared.changes.iter().map(|change| &change.change).filter(|change| change.source.kind() == crate::stale_work::StaleSourceKind::WorkClaim).collect();
        assert_eq!(claimed.len(), 3, "each leader once");
        let newest = changes.iter().filter(|change| change.event.row.id == threads[0].as_str()).map(|change| change.event.rev.0).max().unwrap();
        assert!(claimed.iter().any(|change| change.source.source_thread() == Some(&threads[0]) && change.source.rev() == newest), "by its newest");
        let mut told: Vec<(String, Vec<ThreadId>)> = prepared
            .changes
            .iter()
            .filter(|change| change.change.source.kind() == crate::stale_work::StaleSourceKind::Wiki)
            .map(|change| {
                let mut threads: Vec<ThreadId> = change.ranked.iter().map(|(found, _)| found.thread_id.clone()).collect();
                threads.sort();
                (change.change.source.source_id().to_owned(), threads)
            })
            .collect();
        told.sort();
        let mut pears = threads[..2].to_vec();
        pears.sort();
        assert_eq!(told, vec![("pears".to_owned(), pears), ("quinces".to_owned(), vec![threads[2].clone()])]);
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A burst past every cap, prepared from a record: nine pages and a
    /// deliverable change at once, over 3,000 threads. Each change is held to
    /// its most and the batch to its own, yet a thread waiting in the queue
    /// after days at rest is told of each change it matched, and one as long
    /// at rest that made the deliverable is told of that, though hundreds
    /// made today match as well.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_burst_past_every_cap_still_tells_a_queued_thread_and_the_deliverables_own() {
        use std::collections::HashSet;

        use crate::stale_work::{MatchReason, StaleSourceKind, MAX_OTHER_THREADS_PER_BATCH, MAX_PREPARED_MATCHES_PER_CHANGE, MAX_WALL_READS_PER_CHANGE};
        use pill_proto::{Command, DeliverableOut, Envelope, IdGen, Output, ThreadState};

        const NOW: i64 = 1_800_000_000_000;
        const DAY: i64 = 24 * 60 * 60 * 1000;
        const PAGES: usize = 9;
        let dir = std::env::temp_dir().join(format!("pill-hub-prepare-stale-caps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::clock::ManualClock::at(NOW));
        let path = dir.join("record.db");
        let owner = crate::record::init(&path, "A workspace", "Its owner", clock.as_ref()).unwrap();
        let (tx, _rx) = mpsc::unbounded_channel();
        let grouping = crate::transcripts::Grouping { every: Duration::from_millis(5), most: 1_000, backlog: 10_000 };
        let transcripts = crate::transcripts::Transcripts::open(&dir.join("transcripts.db"), grouping, crate::outbox::Outbox::with_bound(16), tx.clone()).unwrap();
        let record = crate::record::Record::open(&path, transcripts.said().unwrap(), clock, tx, false, pill_proto::DEFAULT_REGISTRY_NUDGE_MS, pill_record::DEFAULT_BOARD_SWEEP_MS).unwrap();
        let me = Actor::Member { member: owner };
        let n = std::sync::atomic::AtomicU32::new(0);
        let send = |name: &str, args: serde_json::Value| {
            let command: Command = serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap();
            let id = format!("c{}", n.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
            let (record, me) = (record.clone(), me.clone());
            async move { record.apply(Envelope::new(id, me, command)).await.unwrap() }
        };
        let made = |applied: &pill_proto::Applied| match &applied.output {
            Output::Created { row } => row.id.clone(),
            other => panic!("{other:?}"),
        };
        let project = made(&send("project.create", serde_json::json!({ "name": "Orchard" })).await);
        let template = made(&send("thread.create", serde_json::json!({ "project": project, "title": "Template" })).await);
        let row = record.read(move |store| store.find::<pill_proto::Thread>(&template)).await.unwrap().expect("the template's row");

        // Threads made today on each page's folder, more on the first than a
        // change has its walls read for; and, made three days ago and never
        // run, one waiting in the queue there and one on no folder.
        let mut gen = IdGen::new();
        let mut rows: Vec<pill_proto::Thread> = Vec::new();
        let mut thread = |at: i64, state: ThreadState, folder: Option<usize>| {
            let mut copy = row.clone();
            copy.id = gen.id(at);
            copy.title = "Thread".into();
            copy.state = state;
            copy.paths = folder.map(|folder| format!("plot{folder}")).into_iter().collect();
            rows.push(copy.clone());
            copy.id
        };
        let queued = thread(NOW - 3 * DAY, ThreadState::Queued, Some(0));
        let maker = thread(NOW - 3 * DAY, ThreadState::Warm, None);
        for folder in 0..PAGES {
            for _ in 0..if folder == 0 { MAX_WALL_READS_PER_CHANGE + 100 } else { MAX_PREPARED_MATCHES_PER_CHANGE + 50 } {
                thread(NOW - 1_000, ThreadState::Warm, Some(folder));
            }
        }
        {
            let mut raw = rusqlite::Connection::open(&path).unwrap();
            raw.busy_timeout(Duration::from_secs(10)).unwrap();
            let put = raw.transaction().unwrap();
            for thread in &rows {
                put.execute(
                    "INSERT INTO r_thread (id, rev, created_rev, body, project, state) VALUES (?1, ?2, ?2, ?3, ?4, ?5)",
                    rusqlite::params![thread.id.as_str(), row.rev.0 as i64, serde_json::to_string(thread).unwrap(), project, thread.state.as_str()],
                )
                .unwrap();
            }
            put.commit().unwrap();
        }

        let node = "nod_01ARZ3NDEKTSV4RRFFQ69M0402";
        send("node.pair", serde_json::json!({ "id": node, "name": "the shed", "public_key": crate::keys::digest("a-node-key") })).await;
        let mut events: Vec<Event> = Vec::new();
        for page in 0..PAGES {
            events.extend(send("wiki.write", serde_json::json!({ "project": project, "slug": format!("p{page}"), "title": "Page", "summary": "Page", "body": "Page.", "watch_paths": [format!("plot{page}/rows")], "change_summary": "Written" })).await.events);
        }
        let sheet = send("deliverable.register", serde_json::json!({ "project": project, "thread": maker, "name": "Sheet", "media_type": "text/csv", "source": { "kind": "node", "node": node, "path": "plot0/sheet.csv" } })).await;
        let Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable: sheet_id, .. } } = &sheet.output else { panic!("{:?}", sheet.output) };
        let sheet_id = sheet_id.to_string();
        events.extend(sheet.events);
        let changes: Vec<NotedChange> = events.into_iter().filter(|event| crate::stale_work::reacts_to(event.kind)).map(|event| NotedChange { event, depth: 0, seq: 1 }).collect();
        assert_eq!(changes.len(), PAGES + 1);

        let batch = StaleBatch { changes, now: NOW, remembered: Arc::new(RememberedRequests::default()), through: 1 };
        let prepared = super::prepare_stale_work(&record, batch).await.expect("something to plan");
        let view = prepared.projects.values().next().expect("the project's view");
        assert!(view.queued.contains(&queued), "the premise: it waits in the queue");
        assert!(view.candidates.iter().filter(|c| c.is_long_idle).map(|c| &c.thread_id).collect::<HashSet<_>>() == HashSet::from([&queued, &maker]), "the premise: those two alone are long at rest");
        assert_eq!(prepared.changes.len(), PAGES + 1);
        let told_of = |source: &str| {
            let change = prepared.changes.iter().find(|change| change.change.source.source_id() == source).expect("prepared");
            change.ranked.iter().map(|(found, _)| (&found.thread_id, &found.reason)).collect::<Vec<_>>()
        };
        assert!(prepared.changes.iter().all(|change| change.ranked.len() <= MAX_PREPARED_MATCHES_PER_CHANGE), "each change held to its most");
        for source in ["p0", sheet_id.as_str()] {
            assert!(told_of(source).iter().any(|(thread, _)| **thread == queued), "{source}: the queued thread was left out");
        }
        assert!(told_of(&sheet_id).contains(&(&maker, &MatchReason::SameDeliverable)), "the deliverable's own thread was left out");
        assert!(prepared.changes.iter().any(|change| change.change.source.kind() == StaleSourceKind::Deliverable));
        let told: HashSet<&ThreadId> = prepared.changes.iter().flat_map(|change| &change.ranked).map(|(found, _)| &found.thread_id).collect();
        assert_eq!(told.len(), MAX_OTHER_THREADS_PER_BATCH + 1, "the batch held to its most besides the queued one");
        drop(transcripts);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `count` medium matches of threads numbered from `from`.
    fn matches(from: usize, count: usize) -> Vec<(crate::stale_work::StaleMatch, bool)> {
        use crate::stale_work::{MatchReason, MatchTier, StaleMatch};
        (from..from + count)
            .map(|n| (StaleMatch { thread_id: format!("thr_01JD{n:022}").parse().unwrap(), tier: MatchTier::Medium, score: 300, specificity: 0, reason: MatchReason::SameTopic { terms: Vec::new(), contradiction: false }, last_turn_by_hub: false, last_turn_was_stale_wake: false }, false))
            .collect()
    }

    /// A change of `project` with `ranked`, as prepared before its walls are
    /// read.
    fn matched(project: &pill_proto::ProjectId, ranked: Vec<(crate::stale_work::StaleMatch, bool)>) -> super::PreparedChange {
        let source = crate::stale_work::StaleSourceEvent::FileChanged { path: "orchard/pears.md".into(), source_thread: None, rev: 1 };
        let change = crate::stale_work::ReadChange { project: project.clone(), source, label: String::new(), depth: 0, skip: Vec::new(), only_role: None, wakes_nothing: false, registered: false, seq: 1 };
        super::PreparedChange { change, ranked }
    }

    /// Walls that cannot be read, or not for every change, wall every match
    /// of the changes they were not read for: nothing is told, a running
    /// thread included. Read, only the walled ones go.
    #[test]
    fn walls_not_read_leave_no_match_to_plan() {
        use std::collections::{HashMap, HashSet};
        let project: pill_proto::ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let queued = HashSet::new();
        let standings = HashMap::from([(&project, crate::stale_work::Standing { queued: &queued, resting: HashSet::new() })]);
        let both = || {
            let mut first = matches(0, 3);
            first[0].1 = true;
            vec![matched(&project, first), matched(&project, matches(10, 2))]
        };
        let left = |prepared: &[super::PreparedChange]| prepared.iter().map(|change| change.ranked.len()).collect::<Vec<_>>();

        let mut prepared = both();
        assert_eq!(super::settle_matches(&mut prepared, &[0, 1], &standings, Err(crate::record::RecordError::Stopped)), 0);
        assert_eq!(left(&prepared), [0, 0], "nothing read: every match walled");
        let walled = HashSet::from([matches(1, 1)[0].0.thread_id.clone()]);
        let mut prepared = both();
        super::settle_matches(&mut prepared, &[0, 1], &standings, Ok(vec![walled.clone()]));
        assert_eq!(left(&prepared), [2, 0], "the second's were not read");
        let mut prepared = both();
        super::settle_matches(&mut prepared, &[0, 1], &standings, Ok(vec![walled, HashSet::new()]));
        assert_eq!(left(&prepared), [2, 2]);
    }

    /// Walled matches take no place under either cap: those left are held as
    /// if the walled ones had never matched.
    #[test]
    fn walled_matches_take_no_place_under_the_caps() {
        use crate::stale_work::{MAX_OTHER_THREADS_PER_BATCH, MAX_PREPARED_MATCHES_PER_CHANGE as MOST};
        use std::collections::{HashMap, HashSet};
        let project: pill_proto::ProjectId = "prj_01JD0000000000000000000001".parse().unwrap();
        let queued = HashSet::new();
        let standings = HashMap::from([(&project, crate::stale_work::Standing { queued: &queued, resting: HashSet::new() })]);
        let ids = |from: usize, count: usize| matches(from, count).into_iter().map(|(found, _)| found.thread_id).collect::<HashSet<ThreadId>>();
        // Each change's strongest are walled; as many changes as fill the
        // batch, twice over with the walled ones.
        let changes = MAX_OTHER_THREADS_PER_BATCH / MOST;
        let mut prepared: Vec<_> = (0..changes).map(|n| matched(&project, matches(n * 2 * MOST, 2 * MOST))).collect();
        let walled = (0..changes).map(|n| ids(n * 2 * MOST, MOST)).collect();
        let asked_by: Vec<usize> = (0..changes).collect();
        assert_eq!(super::settle_matches(&mut prepared, &asked_by, &standings, Ok(walled)), 0, "none left out by a cap");
        for (n, change) in prepared.iter().enumerate() {
            let told: HashSet<ThreadId> = change.ranked.iter().map(|(found, _)| found.thread_id.clone()).collect();
            assert_eq!(told, ids(n * 2 * MOST + MOST, MOST), "change {n}: every one it may tell");
        }
    }

    #[test]
    fn batches_waiting_are_taken_as_one_in_the_order_they_came() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(batch(&[2, 3], 20)).unwrap();
        tx.send(batch(&[4], 30)).unwrap();
        let one = coalesce(batch(&[1], 10), &mut rx);
        assert_eq!((seqs(&one), one.now, one.through), (vec![1, 2, 3, 4], 30, 4));
        assert!(rx.try_recv().is_err(), "every batch waiting was taken");
        // Alone, a batch is itself.
        let alone = coalesce(batch(&[5], 50), &mut rx);
        assert_eq!((seqs(&alone), alone.now, alone.through), (vec![5], 50, 5));
    }

    /// A burst that comes while the task reads is read once, after it, as
    /// one batch; what each read makes is sent to the runner with how far
    /// it read; and the task ends once the runner's sender is dropped,
    /// never kept by its own line to the runner.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_burst_while_reading_is_read_once_after_and_the_task_ends_with_its_sender() {
        let (runner_tx, mut runner_rx) = mpsc::unbounded_channel::<Msg>();
        let (tx, rx) = mpsc::unbounded_channel::<StaleBatch>();
        let reads: Arc<Mutex<Vec<Read>>> = Default::default();
        let gate = Arc::new(Semaphore::new(0));
        let task = tokio::spawn(stale_worker(
            rx,
            {
                let (reads, gate) = (reads.clone(), gate.clone());
                move |batch: StaleBatch| {
                    let (reads, gate) = (reads.clone(), gate.clone());
                    async move {
                        reads.lock().unwrap().push((seqs(&batch), batch.now));
                        gate.acquire().await.unwrap().forget();
                        Some(PreparedStaleWork::default())
                    }
                }
            },
            runner_tx.downgrade(),
            Arc::new(StaleWorkPause::default()),
        ));
        tx.send(batch(&[1], 10)).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while reads.lock().unwrap().is_empty() {
            assert!(std::time::Instant::now() < deadline, "the first batch was never read");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // A burst while the first is read: never read alongside it.
        for (n, seq) in [2u64, 3, 4, 5].into_iter().enumerate() {
            tx.send(batch(&[seq], 20 + n as i64)).unwrap();
        }
        assert_eq!(reads.lock().unwrap().len(), 1, "one read at a time");
        gate.add_permits(2);
        assert_eq!(told(&mut runner_rx).await.through, 1);
        assert_eq!(told(&mut runner_rx).await.through, 5);
        assert_eq!(*reads.lock().unwrap(), vec![(vec![1], 10), (vec![2, 3, 4, 5], 23)], "the burst read once, in order, at its latest time");
        drop(tx);
        tokio::time::timeout(Duration::from_secs(10), task).await.expect("the task ends with its sender").unwrap();
        // It never held the runner's line open: dropped, the runner's
        // receiver sees the end.
        drop(runner_tx);
        assert!(runner_rx.recv().await.is_none());
    }

    /// A read that leaves nothing to plan, or that panics, still tells the
    /// runner how far it read (so wakes held behind it go), the task going
    /// on after a panic; a runner gone ends the task.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn nothing_prepared_or_a_panic_still_tells_how_far_and_a_runner_gone_ends_the_task() {
        let (runner_tx, mut runner_rx) = mpsc::unbounded_channel::<Msg>();
        let (tx, rx) = mpsc::unbounded_channel::<StaleBatch>();
        let task = tokio::spawn(stale_worker(
            rx,
            |batch: StaleBatch| async move {
                assert_ne!(batch.now, 13, "a read that panics");
                (batch.now > 0).then(PreparedStaleWork::default)
            },
            runner_tx.downgrade(),
            Arc::new(StaleWorkPause::default()),
        ));
        tx.send(batch(&[1], 0)).unwrap();
        let first = told(&mut runner_rx).await;
        assert_eq!((first.through, first.changes.len()), (1, 0), "nothing prepared, still told");
        tx.send(batch(&[2], 13)).unwrap();
        assert_eq!(told(&mut runner_rx).await.through, 2, "a read that panicked, still told");
        tx.send(batch(&[3], 5)).unwrap();
        assert_eq!(told(&mut runner_rx).await.through, 3, "the task went on");
        drop(runner_tx);
        drop(runner_rx);
        tx.send(batch(&[4], 5)).unwrap();
        tokio::time::timeout(Duration::from_secs(10), task).await.expect("the task ends once the runner is gone").unwrap();
    }

    /// Held, the task stops once a batch is read and tells nothing until
    /// let go; not held, it never stops.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_held_task_stops_after_its_read_until_let_go() {
        let (runner_tx, mut runner_rx) = mpsc::unbounded_channel::<Msg>();
        let (tx, rx) = mpsc::unbounded_channel::<StaleBatch>();
        let pause = Arc::new(StaleWorkPause::default());
        let reads = Arc::new(Mutex::new(0usize));
        let counted = reads.clone();
        let _task = tokio::spawn(stale_worker(
            rx,
            move |_batch: StaleBatch| {
                let counted = counted.clone();
                async move {
                    *counted.lock().unwrap() += 1;
                    Some(PreparedStaleWork::default())
                }
            },
            runner_tx.downgrade(),
            pause.clone(),
        ));
        pause.hold();
        tx.send(batch(&[1], 1)).unwrap();
        tokio::time::timeout(Duration::from_secs(10), pause.paused()).await.expect("the task stops");
        assert!(pause.is_paused());
        assert_eq!(*reads.lock().unwrap(), 1, "it stops once read");
        assert!(tokio::time::timeout(Duration::from_millis(200), runner_rx.recv()).await.is_err(), "nothing told while held");
        pause.release();
        assert_eq!(told(&mut runner_rx).await.through, 1);
        assert!(!pause.is_paused());
        tx.send(batch(&[2], 2)).unwrap();
        assert_eq!(told(&mut runner_rx).await.through, 2, "let go, it never stops");
    }

    /// The loop's account of the batches out: a turn-end wake goes at once
    /// with none out, and is held behind every batch out when it came
    /// otherwise, going (in the order held) once they are done; a new turn
    /// or a turn that did not complete lets it go unwoken; a thread
    /// forgotten while batches are out is remembered until they are done;
    /// and batches lost with the task count as done, a wake held for them
    /// waiting for the next.
    #[test]
    fn turn_end_wakes_wait_behind_the_batches_out_when_they_came() {
        let mut flight = StaleFlight::new(Arc::new(StaleWorkPause::default()));
        assert_eq!(flight.hold_turn_end_wakes(vec![thread(1)]), vec![thread(1)], "none out: at once");
        flight.enqueued = 2;
        assert!(flight.hold_turn_end_wakes(vec![thread(1), thread(2)]).is_empty(), "held behind batch 2");
        flight.enqueued = 3;
        assert!(flight.hold_turn_end_wakes(vec![thread(3), thread(4)]).is_empty(), "held behind batch 3");
        flight.unhold(&thread(4));
        flight.forget(&thread(2));
        assert_eq!(flight.forgotten_at.get(&thread(2)), Some(&3), "forgotten while batch 3 is out");
        assert_eq!(flight.applied_through(1), Vec::<(ThreadId, bool)>::new(), "batch 2 is still out");
        assert_eq!(flight.applied_through(2), vec![(thread(1), true)]);
        assert!(flight.forgotten_at.contains_key(&thread(2)), "batch 3 is still out");
        assert_eq!(flight.applied_through(3), vec![(thread(3), true)]);
        assert!(flight.forgotten_at.is_empty());
        assert_eq!(flight.applied_through(2), Vec::<(ThreadId, bool)>::new(), "never goes back");
        assert_eq!(flight.applied, 3);
        // The task lost with batches 4 and 5: a wake held for 5 waits for 6.
        flight.enqueued = 5;
        assert!(flight.hold_turn_end_wakes(vec![thread(5)]).is_empty());
        flight.forget(&thread(6));
        flight.enqueued = 6;
        flight.lost_through(5);
        assert_eq!(flight.applied, 5);
        assert!(flight.forgotten_at.is_empty());
        assert_eq!(flight.applied_through(5), Vec::<(ThreadId, bool)>::new(), "waits for the batch handed to the new task");
        assert_eq!(flight.applied_through(6), vec![(thread(5), true)]);
    }

    /// A wake a change makes while later batches are out is held behind
    /// them too: an idle one wakes its thread at rest whatever its last
    /// turn, and held again with a turn-end wake of the same thread it
    /// waits for the newer batch, needing a completed turn only if both do.
    #[test]
    fn a_wake_held_again_waits_for_the_newest_batch_and_needs_a_completed_turn_only_if_both_do() {
        let mut flight = StaleFlight::new(Arc::new(StaleWorkPause::default()));
        flight.enqueued = 2;
        flight.hold_wakes(vec![(thread(1), false), (thread(2), true)]);
        assert!(flight.is_held(&thread(1)) && flight.is_held(&thread(2)));
        flight.enqueued = 3;
        assert!(flight.hold_turn_end_wakes(vec![thread(1)]).is_empty());
        flight.hold_wakes(vec![(thread(2), true)]);
        assert_eq!(flight.applied_through(2), Vec::<(ThreadId, bool)>::new(), "both wait for batch 3 now");
        assert_eq!(flight.applied_through(3), vec![(thread(1), false), (thread(2), true)], "an idle wake held again stays one");
        assert!(!flight.out());
        assert_eq!(flight.next_batch(), 4);
        assert!(flight.out());
        assert_eq!((flight.pause.enqueued(), flight.pause.applied()), (4, 3), "the hub's progress is told");
    }

    /// One batch let through while held goes on, the next stops again; a
    /// batch let through before it stops never stops; and progress is told
    /// to whoever waits for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn release_one_lets_one_batch_through() {
        let pause = Arc::new(StaleWorkPause::default());
        pause.hold();
        let stops = |pause: &Arc<StaleWorkPause>| {
            let pause = pause.clone();
            tokio::spawn(async move { pause.checkpoint().await })
        };
        let first = stops(&pause);
        tokio::time::timeout(Duration::from_secs(10), pause.paused()).await.expect("the first stops");
        pause.release_one();
        tokio::time::timeout(Duration::from_secs(10), first).await.expect("one goes on").unwrap();
        let second = stops(&pause);
        tokio::time::timeout(Duration::from_secs(10), pause.paused()).await.expect("the next stops again");
        assert!(!second.is_finished());
        pause.release_one();
        tokio::time::timeout(Duration::from_secs(10), second).await.expect("the second goes on").unwrap();
        pause.release_one();
        tokio::time::timeout(Duration::from_secs(10), stops(&pause)).await.expect("a permit kept for the next").unwrap();
        let waiter = {
            let pause = pause.clone();
            tokio::spawn(async move { pause.until(|enqueued, applied, _| enqueued == 2 && applied == 1).await })
        };
        pause.progress(2, 1);
        tokio::time::timeout(Duration::from_secs(10), waiter).await.expect("progress is told").unwrap();
        pause.release();
        tokio::time::timeout(Duration::from_secs(10), stops(&pause)).await.expect("let go, none stops").unwrap();
    }
}
