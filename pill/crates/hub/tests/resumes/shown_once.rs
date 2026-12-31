//! A message whose turn failed before its harness answered is put back and
//! run again, and its thread shows it once: the turn that first wrote it
//! into the transcript is the only one that does, however often it runs
//! again. One no turn wrote there (its node never had it, or refused it
//! unwritten) is shown by the turn that takes it.
//!
//! The stand-in node writes a turn's message as a node does: not one the
//! hub says the transcript shows already (`TurnMessage::silent`).
//!
//! Run with `cargo test -p pill-hub --test resumes shown_once::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::EntryBody;
use pill_proto::wire::{Applied, EntryFrame, HubFrame, NodeFrame, StartTurn, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(10);
/// The runs again in a row a passing fault is given.
const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
/// Fails a turn for good: no run again, no hold.
const REJECTED: &str = "400: This model requires adaptive thinking. Use output_config.effort to control reasoning.";
/// Runs a turn again on a fresh process.
const PASSING: &str = "stream error: unexpected EOF";
/// Holds a turn, to run again.
const LIMIT: &str = "429 Too Many Requests: rate limit reached. Retry-After: 1";

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// A thread on a stand-in node, and all its node wrote of it.
struct Shown {
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
    thread: String,
    tid: ThreadId,
    pieces: Vec<EntryFrame>,
}

impl Shown {
    async fn start(scratch: &Scratch) -> Shown {
        Shown::start_with(scratch, &[]).await
    }

    /// [`Shown::start`] on a hub with `env` too.
    async fn start_with(scratch: &Scratch, env: &[(&str, &str)]) -> Shown {
        let env = [&[("PILL_HUB_RETRY_LEAST_MS", "100"), ("PILL_HUB_RETRY_MS", "400")], env].concat();
        let hub = HubProcess::start(&scratch.dir, &env);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let thread = client.created("thread.create", json!({ "title": "Books", "harness": "a-harness" }));
        let tid = thread_id(&thread);
        Shown { hub, client, node, node_id, key, thread, tid, pieces: Vec::new() }
    }

    fn says(&mut self, text: &str) {
        self.client.done("thread.send", json!({ "thread": self.thread, "text": text }));
    }

    async fn turn(&mut self) -> StartTurn {
        let tid = self.tid.clone();
        self.turn_of(&tid).await
    }

    /// The next turn of `thread`, any other thread's passed over.
    async fn turn_of(&mut self, thread: &ThreadId) -> StartTurn {
        let next = self.node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        });
        tokio::time::timeout(QUICK, next).await.expect("a turn in time")
    }

    async fn writes(&mut self, entry: Option<EntryBody>, turn: Option<TurnMark>) {
        let seq = self.pieces.len() as u64 + 1;
        let piece = EntryFrame { entry, turn, ..text_piece(&self.tid, seq, seq, false, "") };
        self.node.send(&NodeFrame::Entry(piece.clone())).await;
        self.pieces.push(piece);
        let tid = self.tid.clone();
        self.node.until("the piece, acknowledged", |frame| acked(frame, &tid, seq)).await;
    }

    /// [`Shown::start_with`], on a hub whose runner can be kept from hearing
    /// a turn's end ([`Shown::misses`]).
    async fn start_missing(scratch: &Scratch, env: &[(&str, &str)]) -> Shown {
        let dropped = scratch.dir.join("dropped-ends");
        std::fs::create_dir_all(&dropped).unwrap();
        let dropped = dropped.display().to_string();
        Shown::start_with(scratch, &[&[("PILL_HUB_TEST_DROP_END_MARKS", dropped.as_str())], env].concat()).await
    }

    /// The file that keeps the ends of the thread's turns from the runner.
    fn dropped(&self, scratch: &Scratch) -> std::path::PathBuf {
        scratch.dir.join("dropped-ends").join(self.tid.as_str())
    }

    /// The node runs `turn` to its `end`, its harness writing `words` first
    /// where given, and that end never reaches the runner: a reconcile reads
    /// it first, as the node's line drops and it comes back, or as the hub
    /// starts again (`restart`). [`Shown::hears_again`] lets the next through.
    async fn misses(&mut self, scratch: &Scratch, turn: &StartTurn, words: Option<&str>, end: TurnMark, restart: bool) {
        std::fs::write(self.dropped(scratch), b"").unwrap();
        self.node.applied(&turn.id).await;
        self.opens(turn).await;
        self.writes(None, Some(started())).await;
        if let Some(words) = words {
            self.writes(Some(EntryBody::Text { text: words.into() }), None).await;
        }
        self.writes(None, Some(end)).await;
        if restart {
            self.restarts();
        }
    }

    /// The hub stops and starts again.
    fn restarts(&mut self) {
        self.hub.stop();
        self.hub.start_again();
        self.client = self.hub.client();
    }

    /// The node dials the hub again.
    async fn comes_back(&mut self) {
        self.node = StandIn::welcomed(&self.hub.address(), &self.node_id, &self.key).await.0;
    }

    /// Ends reach the runner again: only once what was settled of the one
    /// missed is seen, as its mark was ahead of it.
    fn hears_again(&self, scratch: &Scratch) {
        std::fs::remove_file(self.dropped(scratch)).unwrap();
    }

    /// What the hub's store keeps on disk of the thread in `column`: nothing,
    /// or the JSON it wrote.
    fn kept(&self, column: &str) -> Value {
        let db = rusqlite::Connection::open_with_flags(self.hub.data.join("transcripts.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).expect("the transcripts");
        let kept: String = db.query_row(&format!("SELECT {column} FROM thread WHERE thread = ?"), [&self.thread], |row| row.get(0)).unwrap_or_default();
        serde_json::from_str(&kept).unwrap_or(Value::Null)
    }

    /// No message is kept for the thread's turn on disk, once what the hub
    /// changed is written there (soon after it holds, never at once).
    fn keeps_no_message(&self, what: &str) {
        wait(&format!("no message kept on disk: {what}"), QUICK, || (self.kept("in_flight").is_null() && self.kept("retry")["unread"].is_null()).then_some(()));
    }

    /// The turn's message, as a node writes it above the turn's start.
    async fn opens(&mut self, turn: &StartTurn) {
        if !turn.message.silent {
            let m = turn.message.clone();
            let entry = EntryBody::Message { from: m.from, text: m.text, mentions: m.mentions, files: m.files, via: m.via, in_app: m.in_app, via_from: m.via_from, sender_name: m.sender_name, attached: m.attached };
            self.writes(Some(entry), None).await;
        }
    }

    /// The node runs `turn` to its `end`, its harness writing nothing.
    async fn runs(&mut self, turn: &StartTurn, end: TurnMark) {
        self.node.applied(&turn.id).await;
        self.opens(turn).await;
        self.writes(None, Some(started())).await;
        self.writes(None, Some(end)).await;
    }

    async fn answers(&mut self, turn: &StartTurn) {
        self.node.applied(&turn.id).await;
        self.opens(turn).await;
        self.writes(None, Some(started())).await;
        self.writes(Some(EntryBody::Text { text: "Done.".into() }), None).await;
        self.writes(None, Some(ended(TurnOutcome::Completed))).await;
    }

    async fn refuses(&mut self, turn: &StartTurn, why: &str) {
        self.node.send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: false, error: Some(why.into()), stopped: false, rotated: false })).await;
    }

    /// What the hub asks its node to write into the thread, up to a moment
    /// after its turn is over. No turn is sent meanwhile.
    async fn said_by_the_hub(&mut self) -> Vec<String> {
        let (mut said, deadline) = (Vec::new(), Instant::now() + QUICK);
        let mut over: Option<Instant> = None;
        while over.is_none_or(|at| at.elapsed() < Duration::from_millis(1_500)) {
            assert!(Instant::now() < deadline, "never over");
            match self.node.next(Duration::from_millis(250)).await {
                Ok(HubFrame::StartTurn(turn)) => panic!("sent again: {}", turn.id),
                Ok(HubFrame::ThreadEntry(order)) if order.thread == self.tid => said.push(order.key),
                Ok(_) => {}
                Err(why) if why.contains("no frame in time") => {}
                Err(why) => panic!("the line: {why}"),
            }
            if over.is_none() && self.row()["last_turn"]["how"] == "interrupted" {
                over = Some(Instant::now());
            }
        }
        said
    }

    fn row(&mut self) -> Value {
        self.client.thread(&self.thread).0
    }

    /// What heads the queue of the thread at rest: its words, and whether
    /// it says the transcript shows them.
    fn put_back(&mut self) -> (String, bool) {
        let row = wait("the message put back", QUICK, || {
            let row = self.client.thread(&self.thread).0;
            (row["state"] != "running" && row["queued"][0].is_object()).then_some(row)
        });
        let head = &row["queued"][0];
        assert!(head["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
        (head["text"].as_str().unwrap_or_default().to_owned(), head["in_transcript"] == true)
    }

    fn shown(&self) -> Vec<String> {
        messages(&self.pieces)
    }
}

/// Maya's report: a member's message whose turn its provider rejects each
/// time is shown once in all, through every run again, though the second
/// ran without writing it anew; then it is answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_rejected_again_and_again_is_shown_once() {
    let scratch = Scratch::new("shown-once");
    let mut s = Shown::start(&scratch).await;
    s.says("Set up my books");
    let first = s.turn().await;
    assert!(!first.message.silent, "shown by the turn that first takes it");
    s.runs(&first, failed(PASSING)).await;
    // Run again at once, and failed again with nothing written.
    let second = s.turn().await;
    assert_ne!(second.message.id, first.message.id);
    assert_eq!((second.message.text.as_str(), second.message.silent), ("Set up my books", true));
    s.runs(&second, failed(REJECTED)).await;
    assert_eq!(s.put_back(), ("Set up my books".into(), true), "still shown, though this turn wrote it not");
    // Something changes: it goes first, the new message after it.
    s.says("Any news?");
    let third = s.turn().await;
    assert_eq!((third.message.text.as_str(), third.message.silent), ("Set up my books", true));
    s.answers(&third).await;
    let next = s.turn().await;
    assert_eq!((next.message.text.as_str(), next.message.silent), ("Any news?", false));
    s.answers(&next).await;
    assert_eq!(s.shown(), ["Set up my books", "Any news?"]);
}

/// The hub's own message (a project's setup) is shown once too, and its put
/// back keeps saying so over a restart of the hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_system_message_put_back_is_shown_once_over_a_restart() {
    const SETUP: &str = "Project setup started for Books.\n\nThis discussion is where the member sets it up with you.";
    let scratch = Scratch::new("shown-once-system");
    let mut s = Shown::start(&scratch).await;
    // From another thread's agent: any sender's but the member's.
    let peer = s.client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    s.client.done("thread.send", json!({ "thread": peer, "text": "Set the project up" }));
    let theirs = s.turn_of(&peer_id).await;
    s.node.applied(&theirs.id).await;
    s.node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    s.node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    s.node.send(&NodeFrame::ToolCall(pill_proto::wire::ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": s.thread, "text": SETUP }), at: now_ms() })).await;
    let first = s.turn().await;
    assert_eq!(first.message.text, SETUP);
    s.runs(&first, failed(REJECTED)).await;
    assert_eq!(s.put_back(), (SETUP.into(), true));
    // The sender's own turn runs on, and is carried on after the restart.
    s.hub.stop();
    s.hub.start_again();
    s.client = s.hub.client();
    assert_eq!(s.row()["queued"][0]["in_transcript"], true, "kept in the record");
    s.node = StandIn::welcomed_live(&s.hub.address(), &s.node_id, &s.key, &[]).await.0;
    s.says("Go on");
    let again = s.turn().await;
    assert_eq!((again.message.text.as_str(), again.message.silent), (SETUP, true));
    s.answers(&again).await;
    assert_eq!(s.shown(), [SETUP]);
}

/// A message its node wrote with no start of a turn at all, before its end:
/// it is shown, all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_written_above_a_turn_with_nothing_else_is_shown_once() {
    let scratch = Scratch::new("shown-once-unbegun");
    let mut s = Shown::start(&scratch).await;
    s.says("Count the links");
    let first = s.turn().await;
    s.node.applied(&first.id).await;
    s.opens(&first).await;
    s.writes(None, Some(failed(REJECTED))).await;
    assert_eq!(s.put_back(), ("Count the links".into(), true));
}

/// The same words again: an earlier turn's, answered, are not this
/// message's. Failed before its node wrote it, it is not said to be shown,
/// and the turn that takes it again shows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_never_written_is_shown_by_its_run_again_whatever_was_said_before() {
    let scratch = Scratch::new("shown-once-same-words");
    let mut s = Shown::start(&scratch).await;
    s.says("continue");
    let first = s.turn().await;
    s.answers(&first).await;
    wait("the first turn's end", QUICK, || (s.client.thread(&s.thread).0["state"] != "running").then_some(()));
    s.says("continue");
    let second = s.turn().await;
    s.node.applied(&second.id).await;
    // Begun and failed, its message never written.
    s.writes(None, Some(started())).await;
    s.writes(None, Some(failed(REJECTED))).await;
    assert_eq!(s.put_back(), ("continue".into(), false), "the first turn's is not it");
    s.says("Any news?");
    let again = s.turn().await;
    assert_eq!((again.message.text.as_str(), again.message.silent), ("continue", false));
    s.answers(&again).await;
    assert_eq!(s.shown(), ["continue", "continue"], "each said once");
}

/// A turn held at a limit runs again without showing its message anew. With
/// a member's steer joined to it, the words are new: shown, once, by the run
/// that writes them, and put back as shown when that run fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turns_message_is_shown_again_only_with_what_joined_it() {
    let scratch = Scratch::new("shown-once-held");
    let mut s = Shown::start(&scratch).await;
    s.says("Count the links");
    let first = s.turn().await;
    s.runs(&first, failed(LIMIT)).await;
    let second = s.turn().await;
    assert_eq!((second.message.text.as_str(), second.message.silent), ("Count the links", true));
    s.runs(&second, failed(LIMIT)).await;
    s.client.done("thread.steer", json!({ "thread": s.thread, "text": "Skip the docs" }));
    let third = s.turn().await;
    let joined = third.message.text.clone();
    assert!(joined.starts_with("Count the links") && joined.contains("Skip the docs"), "{joined:?}");
    assert!(!third.message.silent, "these words are shown nowhere yet");
    s.runs(&third, failed(REJECTED)).await;
    assert_eq!(s.put_back(), (joined.clone(), true), "shown by the run that failed");
    assert_eq!(s.shown(), ["Count the links".to_owned(), joined]);
}

/// The run a steer joined writes the new words, then stops at the limit
/// again, and that end never reaches the runner
/// (`PILL_HUB_TEST_DROP_END_MARKS`): a reconcile reads it first, as its node
/// comes back or as the hub starts again. The next run says the words are
/// shown, as when the end is told, and shows them no second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_joined_a_held_turn_is_shown_once_though_its_end_was_missed() {
    for restart in [false, true] {
        let scratch = Scratch::new(if restart { "shown-once-missed-restart" } else { "shown-once-missed" });
        let dropped = scratch.dir.join("dropped-ends");
        std::fs::create_dir_all(&dropped).unwrap();
        let mut s = Shown::start_with(&scratch, &[("PILL_HUB_TEST_DROP_END_MARKS", dropped.display().to_string().as_str())]).await;
        s.says("Count the links");
        let first = s.turn().await;
        s.runs(&first, failed(LIMIT)).await;
        s.client.done("thread.steer", json!({ "thread": s.thread, "text": "Skip the docs" }));
        let second = s.turn().await;
        let joined = second.message.text.clone();
        assert!(joined.starts_with("Count the links") && joined.contains("Skip the docs"), "{joined:?}");
        assert!(!second.message.silent, "these words are shown nowhere yet");
        // Its end is kept from the runner; its node's line drops.
        std::fs::write(dropped.join(s.tid.as_str()), b"").unwrap();
        s.runs(&second, failed(LIMIT)).await;
        if restart {
            s.hub.stop();
            s.hub.start_again();
            s.client = s.hub.client();
        }
        s.node = StandIn::welcomed(&s.hub.address(), &s.node_id, &s.key).await.0;
        let third = s.turn().await;
        std::fs::remove_file(dropped.join(s.tid.as_str())).unwrap();
        assert_eq!((third.message.text.as_str(), third.message.silent), (joined.as_str(), true), "restart {restart}: shown by the run before");
        s.answers(&third).await;
        assert_eq!(s.shown(), ["Count the links".to_owned(), joined], "restart {restart}");
    }
}

/// The hub restarts after a reconcile held the turn whose end was missed,
/// before it runs again: what the run before wrote of the message is kept
/// with the hold on disk, so the run again shows none of it anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_missed_end_wrote_is_kept_with_its_hold_over_a_restart() {
    let scratch = Scratch::new("shown-once-held-restart");
    let mut s = Shown::start_missing(&scratch, &[]).await;
    s.says("Count the links");
    let first = s.turn().await;
    s.runs(&first, failed(LIMIT)).await;
    s.client.done("thread.steer", json!({ "thread": s.thread, "text": "Skip the docs" }));
    let second = s.turn().await;
    let joined = second.message.text.clone();
    assert!(joined.contains("Skip the docs") && !second.message.silent, "{joined:?}");
    // Long enough for the hub to restart before the run again is due.
    s.misses(&scratch, &second, None, failed("429 Too Many Requests: rate limit reached. Retry-After: 4"), false).await;
    let ended = s.pieces.len() as u64;
    s.comes_back().await;
    let kept = wait("the turn held from the end that was missed", QUICK, || Some(s.kept("retry")).filter(|kept| kept["seq"] == ended && kept["unread"].is_object()));
    assert_eq!((&kept["unread"]["text"], &kept["unread"]["in_transcript"]), (&json!(joined), &json!(true)), "{kept}");
    s.restarts();
    s.comes_back().await;
    let third = s.turn().await;
    s.hears_again(&scratch);
    assert_eq!((third.message.text.as_str(), third.message.silent), (joined.as_str(), true));
    s.answers(&third).await;
    assert_eq!(s.shown(), ["Count the links".to_owned(), joined]);
}

/// The end of a message's first run, which its harness failed before
/// reading it, never reaches the runner. Read by a reconcile, the hub up all
/// along or started again since, it comes to what it would have told: held
/// at a limit or run again after a passing fault, the message itself runs
/// again, never the hub's word to carry on; rejected outright, it waits in
/// its queue. It is shown once whichever it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_unread_by_its_first_run_is_kept_though_its_end_was_missed() {
    for restart in [false, true] {
        for (n, error, again) in [(0, LIMIT, Some("again-")), (1, PASSING, Some("failed-")), (2, REJECTED, None)] {
            let what = format!("restart {restart}, {error}");
            let scratch = Scratch::new(&format!("shown-once-first-{restart}-{n}"));
            let mut s = Shown::start_missing(&scratch, &[]).await;
            s.says("Count the links");
            let first = s.turn().await;
            assert!(!first.message.silent, "{what}");
            s.misses(&scratch, &first, None, failed(error), restart).await;
            // A hub started again settles it before its node is back, which
            // may take up what waits then.
            if !(restart && again.is_none()) {
                s.comes_back().await;
            }
            let next = match again {
                Some(id) => {
                    let next = s.turn().await;
                    assert!(next.message.id.starts_with(id), "{what}: {}", next.message.id);
                    next
                }
                None => {
                    assert_eq!(s.put_back(), ("Count the links".into(), true), "{what}");
                    if restart {
                        s.comes_back().await;
                    }
                    s.says("Any news?");
                    s.turn().await
                }
            };
            s.hears_again(&scratch);
            assert_eq!((next.message.text.as_str(), next.message.silent), ("Count the links", true), "{what}: shown by the run before");
            s.answers(&next).await;
            assert_eq!(s.shown(), ["Count the links"], "{what}");
            // What waited behind it runs next, and is what is kept then.
            if again.is_none() {
                let after = s.turn().await;
                assert_eq!(after.message.text, "Any news?", "{what}");
                wait("the message after it kept on disk", QUICK, || (s.kept("in_flight")["message"]["text"] == "Any news?").then_some(()));
                s.answers(&after).await;
            }
            wait("nothing of it kept on disk", QUICK, || s.kept("in_flight").is_null().then_some(()));
        }
    }
}

/// A run that began before the hub restarted and fails unread after it, its
/// end told: its message is kept as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_run_failing_unread_after_a_restart_keeps_its_message() {
    let scratch = Scratch::new("shown-once-first-told");
    let mut s = Shown::start(&scratch).await;
    s.says("Count the links");
    let first = s.turn().await;
    s.node.applied(&first.id).await;
    s.opens(&first).await;
    s.writes(None, Some(started())).await;
    s.restarts();
    s.node = StandIn::welcomed_live(&s.hub.address(), &s.node_id, &s.key, std::slice::from_ref(&s.tid)).await.0;
    s.writes(None, Some(failed(LIMIT))).await;
    let again = s.turn().await;
    assert_eq!((again.message.text.as_str(), again.message.silent), ("Count the links", true));
    s.answers(&again).await;
    assert_eq!(s.shown(), ["Count the links"]);
}

/// A run that wrote output of its own read its message, though its end was
/// missed: a first run's or a held one's, its turn held at the limit is told
/// to carry on, never handed the message again. Nor is it once that run
/// fails with nothing written, its end missed too: the message is gone for
/// good, on disk as in memory.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_answered_by_a_run_whose_end_was_missed_is_never_run_again() {
    for restart in [false, true] {
        for held in [false, true] {
            let what = format!("restart {restart}, held before {held}");
            let scratch = Scratch::new(&format!("shown-once-answered-{restart}-{held}"));
            let mut s = Shown::start_missing(&scratch, &[]).await;
            s.says("Count the links");
            let mut turn = s.turn().await;
            if held {
                s.runs(&turn, failed(LIMIT)).await;
                turn = s.turn().await;
                assert_eq!(turn.message.text, "Count the links", "{what}: run again with it");
            }
            s.misses(&scratch, &turn, Some("Twelve so far."), failed(LIMIT), restart).await;
            s.comes_back().await;
            let carries_on = |turn: &StartTurn| turn.message.text.contains("Carry on") && !turn.message.text.contains("Count the links");
            let next = s.turn().await;
            assert!(carries_on(&next), "{what}: {:?}", next.message.text);
            s.keeps_no_message(&what);
            // The carry-on fails unread, its end missed as well.
            s.misses(&scratch, &next, None, failed(LIMIT), restart).await;
            s.comes_back().await;
            let last = s.turn().await;
            s.hears_again(&scratch);
            assert!(carries_on(&last), "{what}, once more: {:?}", last.message.text);
            s.answers(&last).await;
            let row = wait("the turn's end", QUICK, || Some(s.row()).filter(|row| row["state"] != "running"));
            assert_eq!(row["last_turn"]["how"], "completed", "{what}: {row}");
            assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{what}: {row}");
        }
    }
}

/// The texts that wait in the thread's queue.
fn waiting(row: &Value) -> Vec<&str> {
    row["queued"].as_array().into_iter().flatten().filter_map(|queued| queued["text"].as_str()).collect()
}

/// A turn failed for good, its runs again spent, its message back in the
/// queue, and the record refuses its end: that end, settled again by the
/// sweep, puts no second copy of the message beside the first, and the
/// message runs once more alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_put_back_is_never_run_twice_though_its_turns_end_was_refused() {
    let scratch = Scratch::new("shown-once-end-refused");
    let refuse = scratch.dir.join("refuse-turn-end");
    let refuse_env = refuse.display().to_string();
    let mut s = Shown::start_with(&scratch, &[("PILL_HUB_GHOST_TURN_MS", "1500"), ("PILL_HUB_TEST_REFUSE_TURN_END", refuse_env.as_str())]).await;
    s.says("Count the links");
    // Its first run, and those again a passing fault is given.
    for run in 0..=MOST {
        let turn = s.turn().await;
        assert_eq!(turn.message.text, "Count the links", "run {run}");
        if run == MOST {
            std::fs::write(&refuse, b"failed").unwrap();
        }
        s.runs(&turn, failed(PASSING)).await;
    }
    wait("the turn's end refused", QUICK, || s.hub.log_text().contains("the record refused its turn's end").then_some(()));
    let row = s.row();
    assert_eq!((row["state"].as_str(), waiting(&row)), (Some("running"), vec!["Count the links"]), "put back, its turn not over: {row}");
    s.keeps_no_message("waiting in its queue, it is kept nowhere else");
    // The sweep settles that end once more: the turn goes on without the
    // message, which waits still.
    let next = s.turn().await;
    std::fs::remove_file(&refuse).unwrap();
    let carry_on = next.message.text.clone();
    assert!(carry_on.contains("Carry on") && !carry_on.contains("Count the links"), "{carry_on:?}");
    let row = s.row();
    assert_eq!(waiting(&row), ["Count the links"], "one copy: {row}");
    s.answers(&next).await;
    assert_eq!(s.put_back(), ("Count the links".into(), true));
    s.says("Any news?");
    for text in ["Count the links", "Any news?"] {
        let turn = s.turn().await;
        assert_eq!(turn.message.text, text);
        s.answers(&turn).await;
    }
    let row = wait("the turn's end", QUICK, || Some(s.row()).filter(|row| row["state"] != "running"));
    assert!(waiting(&row).is_empty(), "{row}");
    // The message is shown once; the carry-on is the hub's own prompt.
    assert_eq!(s.shown(), ["Count the links", carry_on.as_str(), "Any news?"]);
}

/// A turn held at a limit whose run again, or the one after that (run again
/// on a passing fault, held no longer), fails for good unread, its end missed
/// and the record taking neither the message back nor the end at first: the
/// next look puts the message back, never ends the turn without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_message_the_record_would_not_take_back_is_put_back_by_the_next_look() {
    for resumed in [false, true] {
        let what = format!("run again on a passing fault first: {resumed}");
        let scratch = Scratch::new(&format!("shown-once-held-refused-{resumed}"));
        let (requeue, end) = (scratch.dir.join("refuse-requeue"), scratch.dir.join("refuse-turn-end"));
        let (requeue_env, end_env) = (requeue.display().to_string(), end.display().to_string());
        let env = [("PILL_HUB_GHOST_TURN_MS", "1500"), ("PILL_HUB_TEST_REFUSE_REQUEUE", requeue_env.as_str()), ("PILL_HUB_TEST_REFUSE_TURN_END", end_env.as_str())];
        let mut s = Shown::start_missing(&scratch, &env).await;
        s.says("Count the links");
        let first = s.turn().await;
        s.runs(&first, failed(LIMIT)).await;
        let mut held = s.turn().await;
        assert!(held.message.id.starts_with("again-"), "{what}: {}", held.message.id);
        if resumed {
            s.misses(&scratch, &held, None, failed(PASSING), false).await;
            s.comes_back().await;
            held = s.turn().await;
        }
        assert_eq!(held.message.text, "Count the links", "{what}");
        std::fs::write(&end, b"failed").unwrap();
        std::fs::write(&requeue, b"").unwrap();
        s.misses(&scratch, &held, None, failed(REJECTED), false).await;
        s.comes_back().await;
        wait("neither taken by the record", QUICK, || {
            let log = s.hub.log_text();
            (log.contains("could not be put back in its queue: refused for a test") && log.contains("the record refused its turn's end")).then_some(())
        });
        // The record takes both again.
        std::fs::remove_file(&requeue).unwrap();
        std::fs::remove_file(&end).unwrap();
        assert_eq!(s.put_back(), ("Count the links".into(), true), "{what}");
        s.hears_again(&scratch);
        assert_eq!(waiting(&s.row()), ["Count the links"], "{what}: once");
        s.says("Any news?");
        for text in ["Count the links", "Any news?"] {
            let turn = s.turn().await;
            assert_eq!(turn.message.text, text, "{what}");
            s.answers(&turn).await;
        }
        assert_eq!(s.shown(), ["Count the links", "Any news?"], "{what}");
    }
}

/// The hub restarts with a message handed to its node, which wrote it and
/// never said so: the hub sends it again, and still knows the transcript has
/// it once that run fails unread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_again_after_a_restart_is_known_to_be_shown_already() {
    let scratch = Scratch::new("shown-once-sent-again");
    let mut s = Shown::start(&scratch).await;
    s.says("Count the links");
    let first = s.turn().await;
    s.opens(&first).await;
    s.restarts();
    s.comes_back().await;
    let again = s.turn().await;
    assert_eq!(again.message.id, first.message.id, "sent again");
    // Its node has it already, and writes it no second time.
    s.node.applied(&again.id).await;
    s.writes(None, Some(started())).await;
    s.writes(None, Some(failed(REJECTED))).await;
    assert_eq!(s.put_back(), ("Count the links".into(), true));
    s.says("Any news?");
    for text in ["Count the links", "Any news?"] {
        let turn = s.turn().await;
        assert_eq!(turn.message.text, text);
        s.answers(&turn).await;
    }
    assert_eq!(s.shown(), ["Count the links", "Any news?"]);
}

/// A turn told how its project stands, held at a limit before its harness
/// read any of it, its end missed: the run again is told it again, as when
/// that end is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_held_from_a_missed_end_is_told_its_project_again() {
    const PULSE: &str = "[Project pulse]";
    let scratch = Scratch::new("shown-once-pulse");
    let mut s = Shown::start_missing(&scratch, &[]).await;
    let (project, _) = s.client.project_with("Spring launch", json!({ "harness": "a-harness" }));
    s.client.done("board.create_channel", json!({ "project": project, "path": "waves/active" }));
    s.client.done("board.task_create", json!({ "project": project, "channel": "waves/active", "text": "Gateway handoff ready for review" }));
    s.thread = s.client.created("thread.create", json!({ "title": "Launch plan", "project": project }));
    s.tid = thread_id(&s.thread);
    s.says("Plan the launch");
    let told = |turn: &StartTurn| turn.message.context.as_deref().unwrap_or_default().contains(PULSE);
    let first = s.turn().await;
    assert!(told(&first), "the premise: {:?}", first.message.context);
    s.misses(&scratch, &first, None, failed(LIMIT), false).await;
    s.comes_back().await;
    let again = s.turn().await;
    s.hears_again(&scratch);
    assert_eq!(again.message.text, "Plan the launch");
    assert!(told(&again), "told it again: {:?}", again.message.context);
    s.answers(&again).await;
}

/// A held turn's run again its node refuses before anything is written: the
/// message, shown by the first run, is put back as shown; joined by a steer
/// the transcript has not, it is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_run_again_refused_is_put_back_as_the_transcript_has_it() {
    for steered in [false, true] {
        let scratch = Scratch::new(if steered { "shown-once-refused-steer" } else { "shown-once-refused" });
        let mut s = Shown::start(&scratch).await;
        s.says("Count the links");
        let first = s.turn().await;
        s.runs(&first, failed(LIMIT)).await;
        if steered {
            s.client.done("thread.steer", json!({ "thread": s.thread, "text": "Skip the docs" }));
        }
        let second = s.turn().await;
        assert_eq!((second.message.text.contains("Skip the docs"), second.message.silent), (steered, !steered));
        s.refuses(&second, "the thread's folder is gone").await;
        let (text, shown) = s.put_back();
        assert_eq!((text.contains("Skip the docs"), shown), (steered, !steered), "{text:?}");
    }
}

/// A message run again and stopped before that run began, however its node
/// answers the start: the thread shows it already, so the hub does not say
/// it there a second time, and it waits in no queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_stopped_before_it_begins_is_not_said_a_second_time() {
    for answer in ["refused", "never", "taken"] {
        let scratch = Scratch::new(&format!("shown-once-stopped-{answer}"));
        let mut s = Shown::start(&scratch).await;
        s.node = match StandIn::hello_full(&s.hub.address(), &s.node_id, &s.key, None, false, &["durable_steer", pill_proto::wire::THREAD_ENTRY_FEATURE]).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        s.says("Count the links");
        let first = s.turn().await;
        s.runs(&first, failed(PASSING)).await;
        let again = s.turn().await;
        assert!(again.message.silent, "{answer}");
        if answer == "taken" {
            s.node.applied(&again.id).await;
            wait("the message taken", QUICK, || s.row()["queued"].as_array().is_none_or(|queued| queued.is_empty()).then_some(()));
        }
        s.client.done("thread.interrupt", json!({ "thread": s.thread }));
        let tid = s.tid.clone();
        let stop = s.node.until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == tid => Some(order.id.clone()),
            _ => None,
        });
        let stop = tokio::time::timeout(QUICK, stop).await.expect("the stop in time");
        if answer == "refused" {
            s.refuses(&again, "the run was refused").await;
        }
        s.node.applied(&stop).await;
        assert_eq!(s.said_by_the_hub().await, Vec::<String>::new(), "{answer}: said again");
        let row = s.row();
        assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{answer}: {row}");
        assert_eq!(s.shown(), ["Count the links"], "{answer}");
    }
}
