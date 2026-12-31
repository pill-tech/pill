//! The dead-coordinator watchdog (B96 follow-up 5).
//!
//! A project's Hive, or a thread kept as an outcome's keeper, that ends
//! turn after turn the same way without calling a single tool has stopped
//! coordinating: B96's incident ran 1,563 such turns in silence. This
//! watches the ends of those threads' turns and says when one is in such a
//! run, once per run: [`DEAD_TURNS_IN_A_ROW`] alike in a row, or B69's runs
//! again ([`super::MAX_TRANSIENT_RESUMES`]) all spent on the same error.
//!
//! It only watches. Nothing here stops, retries or holds a turn, so B69's
//! recovery from passing provider faults goes on exactly as it did. Kept in
//! memory only: a hub restarted meanwhile counts a run afresh.

use std::collections::HashMap;

use pill_proto::transcript::EntryBody;
use pill_proto::wire::{EntryFrame, TurnOutcome};
use pill_proto::{Millis, ThreadId};

/// How many turns alike, in a row and with no tool called, make a
/// coordinator's run of them worth telling. More than a turn and all its runs
/// again, so one that spent them is told as that ([`DeadTurns::resumes_spent`]).
pub const DEAD_TURNS_IN_A_ROW: u32 = 6;
const _: () = assert!(DEAD_TURNS_IN_A_ROW > super::MAX_TRANSIENT_RESUMES as u32 + 1);

/// The most a completed turn may say and still count as a short reply.
pub const SHORT_REPLY: usize = 400;

/// A turn longer than this, in pieces, did something: it is not read.
pub const MOST_PIECES: u64 = 400;

/// The longest a completed reply's run may pause between two turns alike
/// and still be one run: a Hive that answers the same short line to
/// check-ins an hour apart is idle, not looping. A run of failures alike
/// has no such bound: each new message failing the same way is the run.
pub const SAID_GAP_MS: Millis = 10 * 60 * 1000;

/// How much of an error or reply a notice shows.
const SHOWN: usize = 300;

/// The most of an end's written-down form kept to compare by, in bytes.
pub const MOST_KEPT: usize = 2048;

/// How a turn of a coordinator ended, when it called no tool: its error
/// when it failed, or what it said when it completed with a short reply.
/// Compared as written down here ([`written_down`]): blanks, and any word
/// with a digit in it, do not tell two ends apart, so a counter or an id
/// in an error (`4821`, `req_011CVa9Lr2…`, a UUID, a hex trace id) leaves
/// it the same. A notice still shows the error as it was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeadEnd {
    Failed(String),
    Said(String),
}

/// A run worth telling: since which piece, how many turns, whether they
/// failed (and whether B69's runs again are spent on it), and the error or
/// reply (as its harness wrote it, clipped).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alarm {
    pub from: u64,
    pub count: u32,
    pub failed: bool,
    pub spent: bool,
    pub said: String,
}

impl Alarm {
    /// The dead-coordinator notice's text, for the thread named `label`:
    /// an operational alert kept under the project for Hive and
    /// diagnostics, never listed in the member's Inbox.
    pub fn notice(&self, label: &str) -> String {
        let count = self.count;
        match (self.failed, self.said.is_empty()) {
            (true, _) if self.spent => format!(
                "{label} failed {count} turns in a row on the same error without calling a tool, and its retries are used up: \"{}\". It may be stuck; check on it.",
                self.said
            ),
            (true, _) => format!("{label} failed {count} turns in a row on the same error without calling a tool: \"{}\". It may be stuck; check on it.", self.said),
            (false, true) => format!("{label} ended {count} turns in a row without replying or calling a tool. It may be stuck; check on it."),
            (false, false) => format!("{label} ended {count} turns in a row with the same reply and no tool called: \"{}\". It may be stuck; check on it.", self.said),
        }
    }
}

#[derive(Clone, Debug)]
struct Run {
    end: DeadEnd,
    said: String,
    from: u64,
    last_seq: u64,
    count: u32,
    last_at: Millis,
    told: bool,
}

impl Run {
    fn alarm(&self, spent: bool) -> Alarm {
        Alarm { from: self.from, count: self.count, failed: matches!(self.end, DeadEnd::Failed(_)), spent, said: self.said.clone() }
    }
}

/// Each watched thread's current run of turns alike.
#[derive(Debug, Default)]
pub struct DeadTurns {
    runs: HashMap<ThreadId, Run>,
}

impl DeadTurns {
    /// A watched thread's turn ended at piece `seq`, at `at`: `end` says how
    /// when it called no tool, `None` when it did something (or was
    /// stopped), which ends the run. The alarm comes once per run, when it
    /// reaches [`DEAD_TURNS_IN_A_ROW`]. An end seen already (at or before
    /// the last one counted) changes nothing.
    pub fn ended(&mut self, thread: &ThreadId, seq: u64, at: Millis, end: Option<(DeadEnd, String)>) -> Option<Alarm> {
        if self.runs.get(thread).is_some_and(|run| seq <= run.last_seq) {
            return None;
        }
        let Some((end, said)) = end else {
            self.runs.remove(thread);
            return None;
        };
        let goes_on = self.runs.get(thread).is_some_and(|run| {
            run.end == end && match end {
                DeadEnd::Failed(_) => true,
                DeadEnd::Said(_) => at.saturating_sub(run.last_at) <= SAID_GAP_MS,
            }
        });
        if !goes_on {
            self.runs.insert(thread.clone(), Run { end, said, from: seq, last_seq: seq, count: 0, last_at: at, told: false });
        }
        let run = self.runs.get_mut(thread)?;
        run.count = run.count.saturating_add(1);
        run.last_at = at;
        run.last_seq = seq;
        if run.told || run.count < DEAD_TURNS_IN_A_ROW {
            return None;
        }
        run.told = true;
        Some(run.alarm(false))
    }

    /// B69's runs again for the thread are spent, and its turn fails now.
    /// When every one of those `resumes` failed on the same error as the
    /// turn they took up (a run of more than `resumes` failures alike), the
    /// run is told now, before it reaches [`DEAD_TURNS_IN_A_ROW`]; once.
    pub fn resumes_spent(&mut self, thread: &ThreadId, resumes: u8) -> Option<Alarm> {
        let run = self.runs.get_mut(thread)?;
        if run.told || !matches!(run.end, DeadEnd::Failed(_)) || run.count <= u32::from(resumes) {
            return None;
        }
        run.told = true;
        Some(run.alarm(true))
    }

    /// The thread is gone, or no longer watched.
    pub fn forget(&mut self, thread: &ThreadId) {
        self.runs.remove(thread);
    }

    #[cfg(test)]
    fn count(&self, thread: &ThreadId) -> u32 {
        self.runs.get(thread).map_or(0, |run| run.count)
    }
}

/// How a turn that ended at piece `ended` with `outcome` and `error`
/// ended, read from its `pieces` (those from its start on): `None` when its
/// harness called a tool (an action, an ask, changes, a helper or a page),
/// or it completed with more than [`SHORT_REPLY`] to say, or it was
/// interrupted. Only pieces after the last turn mark before `ended` count,
/// as in [`super::turn_has_harness_output`].
pub fn dead_end(pieces: &[EntryFrame], ended: u64, outcome: TurnOutcome, error: Option<&str>) -> Option<(DeadEnd, String)> {
    let mut acted = false;
    let mut reply = String::new();
    let mut block = None;
    for piece in pieces {
        if piece.seq >= ended {
            break;
        }
        if piece.turn.is_some() {
            acted = false;
            reply.clear();
            block = None;
            continue;
        }
        match &piece.entry {
            Some(EntryBody::Action { .. } | EntryBody::Ask { .. } | EntryBody::Changes { .. } | EntryBody::Helper { .. } | EntryBody::Page { .. }) => acted = true,
            Some(EntryBody::Text { text }) => {
                if block.is_some_and(|block| block != piece.block) || (piece.block == 0 && !reply.is_empty()) {
                    reply.push('\n');
                }
                block = Some(piece.block);
                reply.push_str(text);
            }
            _ => {}
        }
    }
    if acted {
        return None;
    }
    match outcome {
        TurnOutcome::Failed => {
            let error = error.map(str::trim).filter(|error| !error.is_empty())?;
            Some((DeadEnd::Failed(written_down(error)), clipped(error)))
        }
        TurnOutcome::Completed => {
            let reply = reply.trim();
            if reply.chars().count() > SHORT_REPLY {
                return None;
            }
            Some((DeadEnd::Said(written_down(reply)), clipped(reply)))
        }
        TurnOutcome::Interrupted => None,
    }
}

/// `text` as two ends are compared: blanks run together, and each word
/// (a run of ASCII letters, digits, `_` and `-`) with a digit in it is one
/// `#`: a number, a request id (`req_011CVa9Lr2…`), a UUID or a hex trace
/// id alike. Words without a digit are kept as written. At most
/// [`MOST_KEPT`] bytes are kept.
fn written_down(text: &str) -> String {
    fn put(word: &mut String, out: &mut String) {
        if word.bytes().any(|b| b.is_ascii_digit()) {
            out.push('#');
        } else {
            out.push_str(word);
        }
        word.clear();
    }
    let mut out = String::with_capacity(text.len().min(MOST_KEPT));
    let mut word = String::new();
    let mut blank = false;
    for c in text.trim().chars() {
        if c.is_whitespace() {
            put(&mut word, &mut out);
            blank = true;
            continue;
        }
        if blank {
            out.push(' ');
            blank = false;
        }
        if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
            word.push(c);
            continue;
        }
        put(&mut word, &mut out);
        out.push(c);
    }
    put(&mut word, &mut out);
    if out.len() > MOST_KEPT {
        let mut end = MOST_KEPT;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    out
}

/// The first line of `text` with something in it, at most [`SHOWN`]
/// characters.
fn clipped(text: &str) -> String {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
    let mut out: String = line.chars().take(SHOWN).collect();
    if line.chars().count() > SHOWN {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::TurnMark;

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01M97WCGQX70WNPKFT326MT4J9").unwrap()
    }

    fn piece(seq: u64, block: u64, entry: Option<EntryBody>, turn: Option<TurnMark>) -> EntryFrame {
        EntryFrame { thread: thread(), seq, at: 0, block, open: false, entry, detail: None, turn, ask: None, retract: false }
    }

    fn start(seq: u64) -> EntryFrame {
        piece(seq, seq, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }))
    }

    fn text(seq: u64, block: u64, said: &str) -> EntryFrame {
        piece(seq, block, Some(EntryBody::Text { text: said.into() }), None)
    }

    fn action(seq: u64) -> EntryFrame {
        piece(seq, seq, Some(EntryBody::Action { label: "board_read".into(), state: pill_proto::transcript::ActionState::Done, output: None, job: None, subagent: None, category: None, tool_id: None, visibility: None, integration: None, row_hint: None, inner_tools: Vec::new(), inner_calls: Vec::new(), created_entities: Vec::new(), inner_past: 0, images: Vec::new() }), None)
    }

    fn failed(error: &str) -> Option<(DeadEnd, String)> {
        Some((DeadEnd::Failed(written_down(error)), clipped(error)))
    }

    fn said(reply: &str) -> Option<(DeadEnd, String)> {
        Some((DeadEnd::Said(written_down(reply)), clipped(reply)))
    }

    const AGY: &str = "internal error: Agent execution error: model returned no content";

    #[test]
    fn a_turn_that_failed_without_a_tool_ends_dead_on_its_error() {
        let pieces = [start(10), text(11, 11, "Let me look")];
        assert_eq!(dead_end(&pieces, 12, TurnOutcome::Failed, Some(AGY)), failed(AGY));
        // A failure with nothing said of why is no end to compare.
        assert_eq!(dead_end(&pieces, 12, TurnOutcome::Failed, None), None);
        assert_eq!(dead_end(&pieces, 12, TurnOutcome::Failed, Some("  ")), None);
    }

    #[test]
    fn a_turn_that_called_a_tool_is_never_dead() {
        let pieces = [start(10), action(11), text(12, 12, "ok")];
        assert_eq!(dead_end(&pieces, 13, TurnOutcome::Failed, Some(AGY)), None);
        assert_eq!(dead_end(&pieces, 13, TurnOutcome::Completed, None), None);
        let asked = piece(11, 11, Some(EntryBody::Ask { ask: pill_proto::AskId::parse("ask_01M97WCGQX70WNPKFT326MT4J9").unwrap() }), None);
        assert_eq!(dead_end(&[start(10), asked], 12, TurnOutcome::Completed, None), None);
    }

    #[test]
    fn only_the_ending_turns_pieces_count() {
        // An earlier turn's action, before this turn's start, says nothing
        // of this one.
        let pieces = [start(1), action(2), piece(3, 3, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })), start(4), text(5, 5, "Done.")];
        assert_eq!(dead_end(&pieces, 6, TurnOutcome::Completed, None), said("Done."));
        // Pieces after the end are another turn's.
        let pieces = [start(4), text(5, 5, "Done."), action(7)];
        assert_eq!(dead_end(&pieces, 6, TurnOutcome::Completed, None), said("Done."));
    }

    #[test]
    fn a_completed_turn_is_dead_only_on_a_short_reply() {
        let streamed = [start(1), text(2, 2, "Nothing "), text(3, 2, "to do.")];
        assert_eq!(dead_end(&streamed, 4, TurnOutcome::Completed, None), said("Nothing to do."));
        let long = "word ".repeat(SHORT_REPLY);
        assert_eq!(dead_end(&[start(1), text(2, 2, &long)], 3, TurnOutcome::Completed, None), None);
        // An empty reply is as dead as a short one.
        assert_eq!(dead_end(&[start(1)], 2, TurnOutcome::Completed, None), said(""));
        // Interrupted turns are someone's doing.
        assert_eq!(dead_end(&[start(1)], 2, TurnOutcome::Interrupted, Some(AGY)), None);
    }

    #[test]
    fn ends_alike_ignore_blanks_and_digits_but_not_words() {
        assert_eq!(written_down(" Agent  execution error:\n request 4821 (1 of 3) "), written_down("Agent execution error: request 77 (2 of 3)"));
        assert_ne!(written_down("Agent execution error: quota"), written_down("Agent execution error: timeout"));
        assert_eq!(clipped("\n  first line  \nsecond"), "first line");
        let long = "x".repeat(SHOWN + 5);
        assert_eq!(clipped(&long).chars().count(), SHOWN + 1);
    }

    /// Claude's and Codex's errors carry a fresh request or trace id each
    /// time: ids made of letters and digits fold like numbers do (Review 1
    /// P2-1), while the notice keeps the line as written.
    #[test]
    fn request_uuid_and_trace_ids_do_not_tell_two_errors_apart() {
        let claude = |id: &str| format!(r#"API Error: 500 {{"type":"error","error":{{"type":"api_error","message":"Internal server error"}},"request_id":"{id}"}}"#);
        assert_eq!(written_down(&claude("req_011CVa9Lr2xYqZ4mN8pT3wKd")), written_down(&claude("req_011CVbQ7sE1uH5jR2nF6gLzA")));
        let codex = |id: &str| format!("stream error: An error occurred while processing your request. Please include the request ID {id} in your message.");
        assert_eq!(written_down(&codex("3f2b8c1e-9a4d-4e7b-8c21-0d6f5e4a3b2c")), written_down(&codex("a17c09d2-5be3-4f80-9e6a-7c4d21b08f95")));
        let traced = |id: &str| format!("502 Bad Gateway (trace {id})");
        assert_eq!(written_down(&traced("4bf92f3577b34da6a3ce929d0e0e4736")), written_down(&traced("00f067aa0ba902b7e1c5d3a8f4b6c290")));
        assert_eq!(written_down(&traced("4bf92f3577b34da6a3ce929d0e0e4736")), "# Bad Gateway (trace #)");
        // Words without a digit still tell errors apart.
        assert_ne!(written_down(&codex("3f2b8c1e-9a4d-4e7b-8c21-0d6f5e4a3b2c")), written_down(&traced("3f2b8c1e-9a4d-4e7b-8c21-0d6f5e4a3b2c")));
        assert_ne!(written_down("502 Bad Gateway"), written_down("502 Service Unavailable"));
        // The notice shows the first line as written, id and all.
        assert!(clipped(&claude("req_011CVa9Lr2xYqZ4mN8pT3wKd")).contains("req_011CVa9Lr2xYqZ4mN8pT3wKd"));
    }

    #[test]
    fn what_is_kept_to_compare_by_is_capped() {
        let long = "é".repeat(MOST_KEPT);
        let kept = written_down(&long);
        assert!(kept.len() <= MOST_KEPT && kept.len() > MOST_KEPT - 4, "{}", kept.len());
        assert_eq!(written_down(&format!("{long} one")), written_down(&format!("{long} two")));
    }

    #[test]
    fn a_run_of_failures_alike_is_told_once_at_the_threshold() {
        let mut turns = DeadTurns::default();
        let t = thread();
        for i in 1..DEAD_TURNS_IN_A_ROW {
            assert_eq!(turns.ended(&t, u64::from(i) * 10, 0, failed(&format!("{AGY} ({i})"))), None, "turn {i}");
        }
        // The counter in the error differs each time: still the same error.
        let alarm = turns.ended(&t, 1_000, 0, failed(&format!("{AGY} (99)"))).expect("told at the threshold");
        assert_eq!(alarm, Alarm { from: 10, count: DEAD_TURNS_IN_A_ROW, failed: true, spent: false, said: clipped(&format!("{AGY} (1)")) });
        // Told once per run, however long it goes on.
        for i in 0..50_i64 {
            assert_eq!(turns.ended(&t, 2_000 + u64::try_from(i).unwrap(), i * 3_600_000, failed(&format!("{AGY} ({i})"))), None);
        }
        assert_eq!(turns.count(&t), DEAD_TURNS_IN_A_ROW + 50);
    }

    #[test]
    fn a_different_end_or_a_tool_starts_the_run_over() {
        let mut turns = DeadTurns::default();
        let t = thread();
        for i in 0..DEAD_TURNS_IN_A_ROW - 1 {
            turns.ended(&t, u64::from(i) + 1, 0, failed(AGY));
        }
        // A turn that did something: recovered, the run is over.
        assert_eq!(turns.ended(&t, 100, 0, None), None);
        assert_eq!(turns.count(&t), 0);
        for i in 0..DEAD_TURNS_IN_A_ROW - 1 {
            turns.ended(&t, 200 + u64::from(i), 0, failed(AGY));
        }
        // Another error: a run of its own.
        assert_eq!(turns.ended(&t, 300, 0, failed("internal error: overloaded")), None);
        assert_eq!(turns.count(&t), 1);
        // A failure and a reply never make one run.
        assert_eq!(turns.ended(&t, 301, 0, said("internal error: overloaded")), None);
        assert_eq!(turns.count(&t), 1);
    }

    #[test]
    fn short_replies_alike_make_a_run_only_close_together() {
        let mut turns = DeadTurns::default();
        let t = thread();
        let minute = 60_000;
        // An idle Hive answering check-ins an hour apart is not looping.
        for i in 0..10_i64 {
            assert_eq!(turns.ended(&t, 1 + u64::try_from(i).unwrap(), i * 60 * minute, said("Nothing to do.")), None);
        }
        assert_eq!(turns.count(&t), 1);
        // The same reply turn after turn, seconds apart, is.
        turns.forget(&t);
        let mut told = None;
        for i in 0..i64::from(DEAD_TURNS_IN_A_ROW) {
            told = told.or(turns.ended(&t, 100 + u64::try_from(i).unwrap(), i * 2_000, said("Nothing to do.")));
        }
        assert_eq!(told.map(|alarm| (alarm.count, alarm.failed)), Some((DEAD_TURNS_IN_A_ROW, false)));
    }

    #[test]
    fn the_same_end_seen_again_is_not_counted_twice() {
        let mut turns = DeadTurns::default();
        let t = thread();
        turns.ended(&t, 10, 0, failed(AGY));
        turns.ended(&t, 20, 0, failed(AGY));
        // An end told again (or an older one): neither counted nor ending
        // the run.
        assert_eq!(turns.ended(&t, 20, 0, failed(AGY)), None);
        assert_eq!(turns.ended(&t, 15, 0, None), None);
        assert_eq!(turns.count(&t), 2);
    }

    #[test]
    fn the_notice_names_the_thread_and_what_it_repeats() {
        let alarm = Alarm { from: 1, count: 5, failed: true, spent: false, said: "boom".into() };
        assert_eq!(alarm.notice("\"Hive\""), "\"Hive\" failed 5 turns in a row on the same error without calling a tool: \"boom\". It may be stuck; check on it.");
        let spent = Alarm { spent: true, count: 4, ..alarm.clone() };
        assert!(spent.notice("\"Hive\"").contains("its retries are used up"));
        let replied = Alarm { failed: false, said: "ok".into(), ..alarm.clone() };
        assert!(replied.notice("\"Hive\"").contains("the same reply and no tool called: \"ok\""));
        let silent = Alarm { failed: false, said: String::new(), ..alarm };
        assert!(silent.notice("\"Hive\"").contains("without replying or calling a tool"));
    }

    #[test]
    fn spent_resumes_on_one_error_are_told_before_the_threshold() {
        let resumes = super::super::MAX_TRANSIENT_RESUMES;
        let mut turns = DeadTurns::default();
        let t = thread();
        // The turn, then each run again, failing alike.
        for i in 0..=u64::from(resumes) {
            assert_eq!(turns.ended(&t, 10 + i, 0, failed(AGY)), None);
        }
        let alarm = turns.resumes_spent(&t, resumes).expect("told once its runs again are spent");
        assert_eq!((alarm.count, alarm.failed, alarm.spent, alarm.from), (u32::from(resumes) + 1, true, true, 10));
        // Once.
        assert_eq!(turns.resumes_spent(&t, resumes), None);
        for i in 0..10 {
            assert_eq!(turns.ended(&t, 100 + i, 0, failed(AGY)), None);
        }
    }

    #[test]
    fn spent_resumes_on_errors_that_changed_are_not_a_dead_run() {
        let resumes = super::super::MAX_TRANSIENT_RESUMES;
        let mut turns = DeadTurns::default();
        let t = thread();
        turns.ended(&t, 10, 0, failed("internal error: overloaded"));
        for i in 0..u64::from(resumes) {
            turns.ended(&t, 11 + i, 0, failed(AGY));
        }
        assert_eq!(turns.resumes_spent(&t, resumes), None);
        // Nor is a thread with no run, or one of replies.
        assert_eq!(turns.resumes_spent(&ThreadId::parse("thr_01M97WB894DPXTHJX8MZNCYCZY").unwrap(), resumes), None);
        let mut replies = DeadTurns::default();
        for i in 0..10 {
            replies.ended(&t, i + 1, 0, said("ok"));
        }
        assert_eq!(replies.resumes_spent(&t, resumes), None);
    }
}
