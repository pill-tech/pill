//! One usage-limit watch per harness, with a stand-in node: threads whose
//! turns failed for good at a limit are resumed once their harness has
//! capacity again. Where nothing says so (a harness signed in on its node),
//! one thread goes first and the others follow only once it gets through;
//! a thread resumed runs with the message its harness never read (never
//! queued twice), or, where its harness had read it, is told to carry on.
//!
//! Run with `cargo test -p pill-hub --test limits limit_watch::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::wire::{HubFrame, NodeFrame, StartTurn, ToolCallFrame, TurnEnd, TurnMark, TurnOutcome};
use pill_proto::ThreadId;
use serde_json::json;

const QUICK: Duration = Duration::from_secs(15);

fn failed(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None }
}

/// Runs one turn on the stand-in to its end: started at `seq`, ended at
/// `seq + 1` with `end`.
async fn run(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64, end: TurnMark) {
    run_keeping(node, thread, turn, seq, end, &mut Vec::new()).await;
}

/// [`run`], every turn started meanwhile kept in `early`.
async fn run_keeping(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64, end: TurnMark, early: &mut Vec<StartTurn>) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, end))).await;
    until_keeping(node, "the end, acknowledged", early, |frame| acked(frame, thread, seq + 1)).await;
}

/// [`StandIn::until`], every turn it reads past kept in `early`.
async fn until_keeping<T>(node: &mut StandIn, what: &str, early: &mut Vec<StartTurn>, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
    node.until(what, |frame| {
        let found = wanted(frame);
        if let (None, HubFrame::StartTurn(turn)) = (&found, frame) {
            early.push(turn.clone());
        }
        found
    })
    .await
}

/// The next turn of any thread.
async fn a_turn(node: &mut StandIn, within: Duration) -> StartTurn {
    tokio::time::timeout(
        within,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

/// The next turn of `thread`, any other thread's passed over.
async fn turn_of(node: &mut StandIn, thread: &ThreadId, within: Duration) -> StartTurn {
    turn_of_keeping(node, thread, within, &mut Vec::new()).await
}

/// The next turn of `thread`, any other thread's kept in `early`.
async fn turn_of_keeping(node: &mut StandIn, thread: &ThreadId, within: Duration, early: &mut Vec<StartTurn>) -> StartTurn {
    tokio::time::timeout(
        within,
        until_keeping(node, "a turn of the thread", early, |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn of the thread in time")
}

/// No turn of any thread within `within`.
async fn no_turn(node: &mut StandIn, within: Duration) -> bool {
    tokio::time::timeout(
        within,
        node.until("no turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .is_err()
}

/// A new thread's turn that stops at `error` twice (held once, then failed
/// for good on a hub that tries once): the thread waits on its harness's
/// watch.
async fn stopped_at_a_limit(client: &mut Client, node: &mut StandIn, thread: &str, text: &str, error: &str) {
    stopped_at_a_limit_keeping(client, node, thread, text, error, &mut Vec::new()).await;
}

/// [`stopped_at_a_limit`], every other turn started meanwhile kept in
/// `early`: where threads waited on the harness's watch before this one,
/// the watch may send its first off ([`first_canary`]) before this one has
/// stopped.
async fn stopped_at_a_limit_keeping(client: &mut Client, node: &mut StandIn, thread: &str, text: &str, error: &str, early: &mut Vec<StartTurn>) {
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    let first = turn_of_keeping(node, &tid, QUICK, early).await;
    run_keeping(node, &tid, &first, 1, failed(error), early).await;
    let second = turn_of_keeping(node, &tid, QUICK, early).await;
    run_keeping(node, &tid, &second, 3, failed(error), early).await;
    // By its turn's end in the record (its first: a held turn has not
    // ended), never by the thread at rest: the watch may have it run again
    // by the time it is looked at.
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(thread);
        (!row["last_turn"].is_null()).then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// The turn of the thread a watch sends first: the one it sent while the
/// test was still stopping others (`early`), unanswered since, else the
/// next. Never more than one before it is answered.
async fn first_canary(node: &mut StandIn, early: Vec<StartTurn>, within: Duration) -> StartTurn {
    assert!(early.len() <= 1, "more than one went first: {:?}", early.iter().map(|turn| turn.thread.clone()).collect::<Vec<_>>());
    match early.into_iter().next() {
        Some(turn) => turn,
        None => a_turn(node, within).await,
    }
}

/// A thread's turn on a model pill-router does not serve that stops at
/// `error`: held, but never run again into the dry pool (its retry waits
/// on pill-router), and failed for good once the hub's tries are spent;
/// the thread waits on its harness's watch.
async fn stopped_while_pill_router_cannot_serve(client: &mut Client, node: &mut StandIn, thread: &str, text: &str, error: &str) {
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    let first = turn_of(node, &tid, QUICK).await;
    run(node, &tid, &first, 1, failed(error)).await;
    // Pointed: a held turn run again into the dry pool fails here at once,
    // not as a wait for the row to settle that times out (Review 2 m2).
    assert!(no_turn(node, Duration::from_millis(300)).await, "the held turn was run again while pill-router cannot serve its model");
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// Two threads of a harness signed in on its node fail for good at a limit
/// that names no reset. One watch looks for the harness: its first thread
/// goes first, alone, with its own message; the other follows only once it
/// gets through, with its own message too. Neither message is queued twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopped_threads_are_resumed_one_first_then_the_rest() {
    let scratch = Scratch::new("limit-watch-canary");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "3000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let (first_id, second_id) = (thread_id(&first), thread_id(&second));
    let began = Instant::now();
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &first, "Count the files", "429 Too Many Requests", &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &second, "Count the folders", "429 Too Many Requests", &mut early).await;

    // The watch's first look: the thread that stopped first goes first,
    // with the message its harness never read.
    let canary = first_canary(&mut node, early, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    assert_eq!(canary.message.text, "Count the files");
    assert!(began.elapsed() >= Duration::from_millis(2_500), "{:?}", began.elapsed());
    // The other waits while it runs.
    node.applied(&canary.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 5, started()))).await;
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "the others went before the first got through");
    // It gets through: the others follow.
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 6, ended(TurnOutcome::Completed)))).await;
    let follower = turn_of(&mut node, &second_id, Duration::from_secs(10)).await;
    assert_eq!(follower.message.text, "Count the folders");
    run(&mut node, &second_id, &follower, 5, ended(TurnOutcome::Completed)).await;
    for thread in [&first, &second] {
        let row = wait("the resumed turn's end", QUICK, || {
            let (row, _) = client.thread(thread);
            (row["state"] != "running").then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "completed", "{row}");
        assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "a message left queued twice: {row}");
    }
    // Nothing waits: nothing more is run.
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a thread was resumed again");
}

/// A first thread sent off that stops at the limit again: the others stay
/// where they are, and nothing runs again until the next look.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_first_thread_still_at_the_limit_holds_the_others_back() {
    let scratch = Scratch::new("limit-watch-canary-again");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "2000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let first_id = thread_id(&first);
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &first, "Count the files", "usage limit reached", &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &second, "Count the folders", "usage limit reached", &mut early).await;
    let canary = first_canary(&mut node, early, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id);
    // Still at the limit: held once more, then failed for good again.
    run(&mut node, &first_id, &canary, 5, failed("usage limit reached")).await;
    let again = turn_of(&mut node, &first_id, QUICK).await;
    run(&mut node, &first_id, &again, 7, failed("usage limit reached")).await;
    // The second is not sent off meanwhile, nor at the next look (the next
    // first goes only after a backoff of one look).
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "the others went though the first did not get through");
}

/// A thread whose harness read its message before the limit (it wrote) is
/// told to carry on when resumed: once, under an id of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_whose_message_was_read_is_told_to_carry_on() {
    let scratch = Scratch::new("limit-watch-carry-on");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed("429 Too Many Requests")).await;
    // Run again, it writes, then stops at a limit that resets in 2 s.
    let second = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 4, 1, false, "Counting the files now."))).await;
    let stopped = Instant::now();
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, failed("Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 2 seconds.")))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 5)).await;
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    // Past its reset it is resumed, told to carry on.
    let resumed = turn_of(&mut node, &tid, Duration::from_secs(10)).await;
    assert!(stopped.elapsed() >= Duration::from_millis(1_800), "resumed before its reset: {:?}", stopped.elapsed());
    assert!(resumed.message.text.contains("Carry on from where it stopped"), "{:?}", resumed.message.text);
    run(&mut node, &tid, &resumed, 6, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "{row}");
    assert!(no_turn(&mut node, Duration::from_millis(2_500)).await, "told to carry on twice");
}

/// A permanent failure (a refused key) is never watched nor resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_permanent_failure_is_never_resumed() {
    let scratch = Scratch::new("limit-watch-permanent");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_LIMIT_WATCH_MS", "1000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed("invalid api key: billing is disabled for this account")).await;
    let row = wait("the turn failed", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a permanent failure was resumed");
}

/// Runs a thread's turn that writes, after one held try, and then stops for
/// good at a limit that resets in `reset`: the harness read its message, so
/// nothing of it is queued again.
async fn stopped_after_writing(client: &mut Client, node: &mut StandIn, thread: &str, reset: &str) {
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = turn_of(node, &tid, QUICK).await;
    run(node, &tid, &first, 1, failed("429 Too Many Requests")).await;
    let second = turn_of(node, &tid, QUICK).await;
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 4, 1, false, "Counting the files now."))).await;
    let banner = format!("Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in {reset}.");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 5, failed(&banner)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 5)).await;
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// Review 1 P2-1: a hub restarted while a thread waits on its harness's
/// limit watches it again (from the thread's last turn), and resumes it
/// once its reset is past, as it would have with no restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_keeps_watching_a_thread_stopped_at_a_limit() {
    let scratch = Scratch::new("limit-watch-restart");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    stopped_after_writing(&mut client, &mut node, &thread, "6 seconds").await;
    let stopped = Instant::now();
    drop(node);
    hub.stop();
    hub.start_again();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let resumed = turn_of(&mut node, &tid, Duration::from_secs(20)).await;
    assert!(stopped.elapsed() >= Duration::from_millis(5_000), "resumed before its reset: {:?}", stopped.elapsed());
    assert!(resumed.message.text.contains("Carry on from where it stopped"), "{:?}", resumed.message.text);
    run(&mut node, &tid, &resumed, 6, ended(TurnOutcome::Completed)).await;
    let mut client = hub.client();
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// A person archiving a thread stopped at a limit: it is let go, never
/// resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_archived_thread_is_never_resumed() {
    let scratch = Scratch::new("limit-watch-archived");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    stopped_after_writing(&mut client, &mut node, &thread, "1 second").await;
    client.done("thread.archive", json!({ "thread": thread }));
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "an archived thread was resumed");
}

/// A project archived with a thread an outage stopped: refused its turn, it
/// is never the one sent first, so a live project's thread goes at the
/// watch's next look rather than wait the other out. The same on a hub
/// started again, which watches the stopped threads afresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_of_an_archived_project_is_never_sent_first() {
    let scratch = Scratch::new("limit-watch-project-archived");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "5000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Old launch" }));
    let gone = client.created("thread.create", json!({ "title": "Gone", "harness": "a-harness", "project": project }));
    let live = client.created("thread.create", json!({ "title": "Live", "harness": "a-harness" }));
    let (gone_id, live_id) = (thread_id(&gone), thread_id(&live));
    // The first to stop is the first in turn.
    stopped_at_a_limit(&mut client, &mut node, &gone, "Count the files", OVERLOADED).await;
    stopped_at_a_limit(&mut client, &mut node, &live, "Count the folders", OVERLOADED).await;
    client.done("project.archive", json!({ "project": project }));
    let (row, _) = client.thread(&gone);
    assert!(row["state"] != "archived" && !row["queued"].as_array().unwrap().is_empty(), "the premise: at rest, its message still there: {row}");

    let canary = a_turn(&mut node, Duration::from_secs(12)).await;
    assert_eq!(canary.thread, live_id, "the archived project's thread, stopped first, held it back: {}", hub.log_tail());
    a_probe_fails(&mut node, &live_id, &canary, 5).await;
    let log = hub.log_text();
    assert!(log.contains(&format!("thread {gone_id} no longer waits on")) && !log.contains(&format!("thread {gone_id} goes first")), "{log}");

    drop(node);
    hub.stop();
    hub.start_again();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let canary = a_turn(&mut node, Duration::from_secs(20)).await;
    assert_eq!(canary.thread, live_id, "watched again after a restart: {}", hub.log_tail());
    run(&mut node, &live_id, &canary, 7, ended(TurnOutcome::Completed)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a thread of an archived project was resumed with the rest");
    let mut client = hub.client();
    completed_with_nothing_queued(&mut client, &live);
}

/// B133: a stand-in pill-router whose `/v1/capabilities` answers with the
/// models it holds now (changed with [`Router::set`]), counting the looks.
struct Router {
    url: String,
    models: std::sync::Arc<std::sync::Mutex<serde_json::Value>>,
    looks: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Router {
    async fn start(models: serde_json::Value) -> Router {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let models = std::sync::Arc::new(std::sync::Mutex::new(models));
        let looks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (held, counted) = (models.clone(), looks.clone());
        tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let (held, counted) = (held.clone(), counted.clone());
                tokio::spawn(async move {
                    let mut read = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while !read.windows(4).any(|w| w == b"\r\n\r\n") {
                        let Ok(n) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if n == 0 {
                            return;
                        }
                        read.extend_from_slice(&chunk[..n]);
                    }
                    let head = String::from_utf8_lossy(&read).into_owned();
                    let path = head
                        .split_whitespace()
                        .nth(1)
                        .unwrap_or_default()
                        .to_owned();
                    let (status, body) = if path == "/v1/capabilities" {
                        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let models = held.lock().unwrap().clone();
                        let body = json!({ "service": "pill-router", "version": "0.2.0", "models": models });
                        (200, serde_json::to_vec(&body).unwrap())
                    } else {
                        (404, b"{}".to_vec())
                    };
                    let head = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                    let _ = stream.write_all(head.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        Router { url, models, looks }
    }

    fn set(&self, models: serde_json::Value) {
        *self.models.lock().unwrap() = models;
    }

    fn looks(&self) -> usize {
        self.looks.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A Claude model pill-router routes for Claude Code.
fn claude_model(id: &str, available: bool) -> serde_json::Value {
    json!({ "id": id, "wires": ["anthropic"], "recommended_harnesses": ["claude-code"], "available": available, "http_tools_supported": true })
}

/// Claude Code put on the stand-in pill-router, beside its legacy `claude`
/// sign-in left ok and serving Fable (the B133 incident's workspace).
fn claude_code_on_pill_router(client: &mut Client, router: &Router) {
    client.harness("claude-code");
    client.done("pill_router.connect", json!({ "url": router.url }));
    wait("pill-router synced", QUICK, || {
        client
            .events()
            .iter()
            .any(|event| {
                event["kind"] == "workspace.pill_router_synced" && event["detail"]["ok"] == true
            })
            .then_some(())
    });
    client.done(
        "harness.set_auth",
        json!({ "harness": "claude-code", "mode": "pill_router" }),
    );
    client.done(
        "account.add",
        json!({
            "name": "claude", "provider": "claude", "kind": "sign_in", "format": "messages",
            "address": "https://api.anthropic.com", "credential": "account:claude",
            "models": { "claude-fable-5-2": "", "claude-opus-5-5": "" },
        }),
    );
}

/// B133, the live incident end to end: Claude Code on pill-router, a Fable
/// thread stopped at a limit while pill-router says Fable is unavailable,
/// its legacy `claude` sign-in ok and serving Fable. No look resumes it
/// (the legacy rows are never read for it), however many go by, and each
/// periodic one asks pill-router again; once pill-router says Fable is
/// available again, it is resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b133_a_thread_on_an_unavailable_pill_router_model_waits_until_it_serves_again() {
    let router = Router::start(json!([
        claude_model("claude-fable-5-2", false),
        claude_model("claude-opus-5-5", true)
    ]))
    .await;
    let scratch = Scratch::new("limit-watch-b133-incident");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "1"),
            ("PILL_HUB_LIMIT_WATCH_MS", "1000"),
        ],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let fable = client.created(
        "thread.create",
        json!({ "title": "Fable", "harness": "claude-code", "model": "claude-fable-5-2" }),
    );
    let fable_id = thread_id(&fable);
    stopped_while_pill_router_cannot_serve(
        &mut client,
        &mut node,
        &fable,
        "Count the files",
        "429 Too Many Requests",
    )
    .await;
    let before = router.looks();
    // Over at least three looks: never resumed, and pill-router asked again.
    assert!(
        no_turn(&mut node, Duration::from_millis(4_000)).await,
        "resumed onto a model pill-router cannot serve: {}",
        hub.log_tail()
    );
    assert!(
        router.looks() > before,
        "pill-router was never asked again while Fable was out"
    );
    // pill-router serves Fable again: the thread is resumed, with its message.
    router.set(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", true)
    ]));
    let resumed = turn_of(&mut node, &fable_id, Duration::from_secs(15)).await;
    assert_eq!(resumed.message.text, "Count the files");
    run(
        &mut node,
        &fable_id,
        &resumed,
        3,
        ended(TurnOutcome::Completed),
    )
    .await;
    assert!(
        no_turn(&mut node, Duration::from_millis(2_000)).await,
        "resumed twice"
    );
}

/// B133, a mixed watch end to end: a Fable thread and an Opus thread of
/// Claude Code on pill-router both stopped at a limit, pill-router saying
/// Fable is unavailable and Opus available. The Opus thread goes first
/// (never the older Fable one); it gets through and the Fable thread keeps
/// waiting, the canary cleared, so pill-router serving Fable again resumes
/// it at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn b133_a_canary_on_a_served_model_never_wakes_an_unavailable_one() {
    let router = Router::start(json!([
        claude_model("claude-fable-5-2", false),
        claude_model("claude-opus-5-5", true)
    ]))
    .await;
    let scratch = Scratch::new("limit-watch-b133-mixed");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "1"),
            ("PILL_HUB_LIMIT_WATCH_MS", "1000"),
        ],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let fable = client.created(
        "thread.create",
        json!({ "title": "Fable", "harness": "claude-code", "model": "claude-fable-5-2" }),
    );
    let opus = client.created(
        "thread.create",
        json!({ "title": "Opus", "harness": "claude-code", "model": "claude-opus-5-5" }),
    );
    let (fable_id, opus_id) = (thread_id(&fable), thread_id(&opus));
    stopped_while_pill_router_cannot_serve(
        &mut client,
        &mut node,
        &fable,
        "Count the files",
        "429 Too Many Requests",
    )
    .await;
    stopped_at_a_limit(
        &mut client,
        &mut node,
        &opus,
        "Count the folders",
        "429 Too Many Requests",
    )
    .await;
    // The first to go is on Opus; it gets through.
    let canary = a_turn(&mut node, Duration::from_secs(15)).await;
    assert_eq!(
        canary.thread, opus_id,
        "a thread on a model pill-router cannot serve went first"
    );
    run(
        &mut node,
        &opus_id,
        &canary,
        5,
        ended(TurnOutcome::Completed),
    )
    .await;
    // The Fable thread keeps waiting, over several looks.
    assert!(
        no_turn(&mut node, Duration::from_millis(3_500)).await,
        "woken onto a model pill-router cannot serve: {}",
        hub.log_tail()
    );
    // Served again: resumed at once (no canary left out holds it back).
    router.set(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", true)
    ]));
    let resumed = turn_of(&mut node, &fable_id, Duration::from_secs(15)).await;
    assert_eq!(resumed.message.text, "Count the files");
    run(
        &mut node,
        &fable_id,
        &resumed,
        3,
        ended(TurnOutcome::Completed),
    )
    .await;
    let (row, _) = client.thread(&opus);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// A provider's overload, as Claude Code reports it.
const OVERLOADED: &str = r#"API Error: 529 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
/// A provider's own fault, as Claude Code reports it.
const SERVER_ERROR: &str = r#"API Error: 500 {"type":"error","error":{"type":"api_error","message":"Internal server error"}}"#;

/// A canary of an outage that is still on, from `seq`: failed for good at
/// once, never held to run again (Review 1 P1-1), and no other thread is
/// sent off beside it. The next free seq.
async fn a_probe_fails(node: &mut StandIn, thread: &ThreadId, canary: &StartTurn, seq: u64) -> u64 {
    run(node, thread, canary, seq, failed(OVERLOADED)).await;
    assert!(no_turn(node, Duration::from_millis(500)).await, "a failed probe was held to run again, or another went beside it");
    seq + 2
}

/// The end of a thread's resumed turn: completed, nothing left queued.
fn completed_with_nothing_queued(client: &mut Client, thread: &str) {
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "a message left queued: {row}");
}

/// A provider outage (`529`) stops two threads for good. Their harness's
/// watch sends one first at a time, never both: the first still fails, so
/// the other goes next (in turn, never the same one again first), and only
/// once it gets through does the first follow. The first's message, its
/// harness never having read it, survives its failed probe (never let go
/// as a message failed twice) and runs when it is resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outage_is_probed_one_thread_at_a_time_and_then_every_thread_recovers() {
    let scratch = Scratch::new("limit-watch-outage");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let (first_id, second_id) = (thread_id(&first), thread_id(&second));
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &first, "Count the files", OVERLOADED, &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &second, "Count the folders", OVERLOADED, &mut early).await;
    let log = hub.log_tail();
    assert!(log.contains("stopped by a provider outage"), "{log}");

    // The first goes first, alone, and the outage is still on.
    let canary = first_canary(&mut node, early, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    assert_eq!(canary.message.text, "Count the files");
    a_probe_fails(&mut node, &first_id, &canary, 5).await;

    // The next probe is the other thread's, alone; it gets through.
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, second_id, "the thread that failed its probe went first again");
    assert_eq!(canary.message.text, "Count the folders");
    run(&mut node, &second_id, &canary, 5, ended(TurnOutcome::Completed)).await;

    // The first follows, with its own message kept through its failed probe.
    let follower = turn_of(&mut node, &first_id, Duration::from_secs(10)).await;
    assert_eq!(follower.message.text, "Count the files", "its message was let go");
    run(&mut node, &first_id, &follower, 7, ended(TurnOutcome::Completed)).await;
    for thread in [&first, &second] {
        completed_with_nothing_queued(&mut client, thread);
    }
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a thread was resumed again");
}

/// A provider's own fault (`500`) on every run: past its runs again on a
/// fresh process, the thread fails for good, and its harness's watch waits
/// the outage out. A probe that still faults runs once, never again on a
/// fresh process (Review 1 P2-2), and fails as the first did; the next gets
/// through, with the message its harness never read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_error_past_its_runs_again_is_watched_until_the_provider_answers() {
    const MOST: usize = pill_hub::runner::MAX_TRANSIENT_RESUMES as usize;
    let scratch = Scratch::new("limit-watch-server-error");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let mut seq = 1;
    // The turn itself, run again on a fresh process as often as it may be;
    // then a probe of the watch's, run once.
    for runs in [MOST + 1, 1] {
        for n in 0..runs {
            let turn = a_turn(&mut node, Duration::from_secs(10)).await;
            assert_eq!(turn.thread, tid);
            assert_eq!(turn.message.text, "Count the files", "run {n} of {runs}");
            run(&mut node, &tid, &turn, seq, failed(SERVER_ERROR)).await;
            seq += 2;
        }
        let row = wait("the turn failed for good", QUICK, || {
            let (row, _) = client.thread(&thread);
            (row["state"] != "running").then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        assert!(row["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "its message was let go: {row}");
    }
    assert!(no_turn(&mut node, Duration::from_millis(700)).await, "a probe was run again on a fresh process");
    assert!(hub.log_tail().contains("stopped by a provider outage"), "{}", hub.log_tail());
    // The provider answers again.
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.message.text, "Count the files");
    run(&mut node, &tid, &canary, seq, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &thread);
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "resumed again");
}

/// Every turn started within `within`, of any thread.
async fn turns_within(node: &mut StandIn, within: Duration) -> Vec<StartTurn> {
    let until = Instant::now() + within;
    let mut turns = Vec::new();
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return turns;
        }
        let next = tokio::time::timeout(
            left,
            node.until("a turn", |frame| match frame {
                HubFrame::StartTurn(turn) => Some(turn.clone()),
                _ => None,
            }),
        )
        .await;
        match next {
            Ok(turn) => turns.push(turn),
            Err(_) => return turns,
        }
    }
}

/// A thread's turn that faults (`500`) on every run until it fails for good
/// and waits on its harness's watch (never held: no hold of a minute).
async fn stopped_by_server_errors(client: &mut Client, node: &mut StandIn, thread: &str, text: &str) {
    const MOST: u64 = pill_hub::runner::MAX_TRANSIENT_RESUMES as u64;
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": text }));
    for n in 0..=MOST {
        let turn = turn_of(node, &tid, QUICK).await;
        run(node, &tid, &turn, 1 + 2 * n, failed(SERVER_ERROR)).await;
    }
    let row = wait("the turn failed for good", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// Review 1 P1-1 and P2-2, with a hold of a minute as a hub holds by
/// default: a probe failing on an overload (`529`) is never held (it gives
/// its room back at once, and no second probe runs beside it), and one
/// failing on a `500` runs once. Probes go in turn; once one gets through,
/// the other follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_outage_probe_is_never_held_nor_run_again() {
    let scratch = Scratch::new("limit-watch-outage-no-hold");
    let hub = HubProcess::start(&scratch.dir, &[("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_LIMIT_WATCH_MS", "3000")]);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let (first_id, second_id) = (thread_id(&first), thread_id(&second));
    stopped_by_server_errors(&mut client, &mut node, &first, "Count the files").await;
    stopped_by_server_errors(&mut client, &mut node, &second, "Count the folders").await;
    let seq = 1 + 2 * (pill_hub::runner::MAX_TRANSIENT_RESUMES as u64 + 1);

    // The first probe meets an overload: failed at once, never held.
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id);
    run(&mut node, &first_id, &canary, seq, failed(OVERLOADED)).await;
    let row = wait("the probe failed at once", Duration::from_secs(3), || {
        let (row, _) = client.thread(&first);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "held: {row}");
    // The next probe is the other's, alone; it meets a 500 and runs once.
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, second_id, "a probe beside a held one, or out of turn");
    run(&mut node, &second_id, &canary, seq, failed(SERVER_ERROR)).await;
    assert!(no_turn(&mut node, Duration::from_millis(700)).await, "a probe was run again on a fresh process");
    // The first again, in turn: it gets through, and the other follows.
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id);
    assert_eq!(canary.message.text, "Count the files");
    run(&mut node, &first_id, &canary, seq + 2, ended(TurnOutcome::Completed)).await;
    let follower = turn_of(&mut node, &second_id, Duration::from_secs(10)).await;
    assert_eq!(follower.message.text, "Count the folders");
    run(&mut node, &second_id, &follower, seq + 2, ended(TurnOutcome::Completed)).await;
    for thread in [&first, &second] {
        completed_with_nothing_queued(&mut client, thread);
    }
    let log = hub.log_tail();
    assert!(!log.contains("hit a transient provider error"), "an outage probe was held:\n{log}");
}

/// Claude Code on pill-router, which says Opus is available all through a
/// provider outage (Fable is not): Opus threads stopped by it are never
/// all woken by that, one goes first at a time, in turn; once one gets
/// through the other Opus thread follows, and the Fable one, on a model
/// pill-router cannot serve, keeps waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_outage_on_pill_router_is_probed_one_thread_at_a_time_whatever_it_says() {
    let router = Router::start(json!([claude_model("claude-fable-5-2", false), claude_model("claude-opus-5-5", true)])).await;
    let scratch = Scratch::new("limit-watch-outage-pill-router");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let opus = |client: &mut Client, title: &str| client.created("thread.create", json!({ "title": title, "harness": "claude-code", "model": "claude-opus-5-5" }));
    let fable = client.created("thread.create", json!({ "title": "Fable", "harness": "claude-code", "model": "claude-fable-5-2" }));
    let one = opus(&mut client, "One");
    let two = opus(&mut client, "Two");
    let (one_id, two_id) = (thread_id(&one), thread_id(&two));
    stopped_while_pill_router_cannot_serve(&mut client, &mut node, &fable, "Count the lines", OVERLOADED).await;
    // The watch has looked every second since the Fable thread stopped: it
    // may send One off while Two still stops, or before.
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &one, "Count the files", OVERLOADED, &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &two, "Count the folders", OVERLOADED, &mut early).await;

    let canary = first_canary(&mut node, early, Duration::from_secs(15)).await;
    assert_eq!(canary.thread, one_id, "not the oldest on a model pill-router serves: {}", hub.log_tail());
    a_probe_fails(&mut node, &one_id, &canary, 5).await;
    let canary = a_turn(&mut node, Duration::from_secs(15)).await;
    assert_eq!(canary.thread, two_id, "not the next in turn: {}", hub.log_tail());
    assert_eq!(canary.message.text, "Count the folders");
    run(&mut node, &two_id, &canary, 5, ended(TurnOutcome::Completed)).await;
    let follower = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(follower.thread, one_id, "woken onto a model pill-router cannot serve");
    assert_eq!(follower.message.text, "Count the files");
    run(&mut node, &one_id, &follower, 7, ended(TurnOutcome::Completed)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "the Fable thread was woken: {}", hub.log_tail());
    let (row, _) = client.thread(&fable);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
}

/// Two threads stopped by an outage (`529`) waiting, then the hub restarts:
/// neither is sent off as the hub comes back, nor as its node reconnects
/// (their failed messages refused again first); one goes first on the
/// watch's look, alone, and once it gets through the other follows.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_mid_outage_sends_one_thread_first_never_all() {
    let scratch = Scratch::new("limit-watch-outage-restart");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "6000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let (first_id, second_id) = (thread_id(&first), thread_id(&second));
    stopped_at_a_limit(&mut client, &mut node, &first, "Count the files", OVERLOADED).await;
    stopped_at_a_limit(&mut client, &mut node, &second, "Count the folders", OVERLOADED).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "sent off as the hub came back: {}", hub.log_tail());
    let canary = a_turn(&mut node, Duration::from_secs(15)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    assert_eq!(canary.message.text, "Count the files");
    node.applied(&canary.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 5, started()))).await;
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "the other went before the first got through");
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 6, ended(TurnOutcome::Completed)))).await;
    let follower = turn_of(&mut node, &second_id, Duration::from_secs(10)).await;
    assert_eq!(follower.message.text, "Count the folders");
    run(&mut node, &second_id, &follower, 5, ended(TurnOutcome::Completed)).await;
    let mut client = hub.client();
    for thread in [&first, &second] {
        completed_with_nothing_queued(&mut client, thread);
    }
}

/// A node that reconnects mid-outage sends nothing into it: the threads
/// stopped by the outage stay refused, and the watch sends one first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_back_mid_outage_sends_nothing_into_it() {
    let scratch = Scratch::new("limit-watch-outage-node-up");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "5000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let first_id = thread_id(&first);
    stopped_at_a_limit(&mut client, &mut node, &first, "Count the files", OVERLOADED).await;
    stopped_at_a_limit(&mut client, &mut node, &second, "Count the folders", OVERLOADED).await;
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "sent into the outage as the node came back: {}", hub.log_tail());
    let canary = a_turn(&mut node, Duration::from_secs(15)).await;
    assert_eq!(canary.thread, first_id, "not one first");
    node.applied(&canary.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 5, started()))).await;
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "the other went before the first got through");
}

/// Review 1 P1-2: a node away longer than a turn waits for one, mid-outage:
/// no thread stopped by the outage on it is sent off meanwhile (none fails
/// for want of a node, nor tells a person so), and as it comes back, one
/// goes first, alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_away_mid_outage_is_never_probed_and_one_goes_first_once_back() {
    let scratch = Scratch::new("limit-watch-outage-node-away");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_NO_NODE_MS", "1500")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let (first_id, second_id) = (thread_id(&first), thread_id(&second));
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &first, "Count the files", OVERLOADED, &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &second, "Count the folders", OVERLOADED, &mut early).await;
    // Each is probed once, the outage still on: the watch then sends none
    // off for two seconds, so none is on its way as the node leaves.
    let canary = first_canary(&mut node, early, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    run(&mut node, &first_id, &canary, 5, failed(OVERLOADED)).await;
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, second_id, "not the next in turn");
    run(&mut node, &second_id, &canary, 5, failed(OVERLOADED)).await;
    drop(node);
    // Away past that, several looks and a turn's wait for a node.
    tokio::time::sleep(Duration::from_millis(5_000)).await;
    for thread in [&first, &second] {
        let (row, _) = client.thread(thread);
        assert_ne!(row["state"], "running", "sent off while its node was away: {row}");
        assert!(!row["last_turn"]["reason"].as_str().unwrap_or_default().contains("no node"), "failed for want of a node: {row}");
    }
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let canary = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id, "not one first");
    assert_eq!(canary.message.text, "Count the files");
    node.applied(&canary.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&first_id, 7, started()))).await;
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "the other went before the first got through: {}", hub.log_tail());
}

/// Review 1 P2-1: a turn held on an outage as the hub stops, whose hold is
/// over by the time it is back: the restarted hub fails it, keeps its
/// message, and its harness's watch waits the outage out (nothing sends it
/// off as its node reconnects), then sends it first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hold_over_across_a_restart_is_watched_with_its_message() {
    let scratch = Scratch::new("limit-watch-outage-held-restart");
    let env = [("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_FOR_MS", "3000"), ("PILL_HUB_LIMIT_WATCH_MS", "4000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let turn = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &turn, 1, failed(OVERLOADED)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&thread).1["retry"]["seq"] == 2).then_some(()));
    assert_eq!(client.thread(&thread).0["state"], "running", "held");
    drop(node);
    hub.stop();
    tokio::time::sleep(Duration::from_millis(3_500)).await;
    hub.start_again();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "sent off as its node came back: {}", hub.log_tail());
    let mut client = hub.client();
    let (row, _) = client.thread(&thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(row["queued"][0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "its message was let go: {row}");
    assert!(hub.log_tail().contains("stopped by a provider outage"), "{}", hub.log_tail());
    let canary = turn_of(&mut node, &tid, Duration::from_secs(15)).await;
    assert_eq!(canary.message.text, "Count the files");
    run(&mut node, &tid, &canary, 3, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &thread);
}

/// Review 1 P2-3: a change of what some thread runs on (a model added that
/// none of them runs on) sends none of the threads stopped by an outage
/// into it: at most the watch's one canary goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unrelated_change_of_what_threads_run_on_sends_nothing_into_an_outage() {
    let scratch = Scratch::new("limit-watch-outage-runs-on");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "5000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let first_id = thread_id(&first);
    stopped_at_a_limit(&mut client, &mut node, &first, "Count the files", OVERLOADED).await;
    stopped_at_a_limit(&mut client, &mut node, &second, "Count the folders", OVERLOADED).await;
    client.done("model.add", json!({ "name": "an-unrelated-model" }));
    let turns = turns_within(&mut node, Duration::from_millis(3_000)).await;
    assert!(turns.len() <= 1, "a herd into the outage: {:?}", turns.iter().map(|t| t.thread.clone()).collect::<Vec<_>>());
    assert!(turns.iter().all(|turn| turn.thread == first_id), "not the watch's canary: {:?}", turns.iter().map(|t| t.thread.clone()).collect::<Vec<_>>());
}

// ------------------------------------------ Token Efficiency Fix 4 (P2-5)

/// Files an item owed by `thread` and claimed by it; its id.
fn claimed_by(client: &mut Client, thread: &str, title: &str) -> String {
    let filed = client.done("item.file", json!({ "thread": thread, "title": title, "claim": { "thread": thread, "lease": 3_600_000 } }));
    filed["output"]["item"].as_str().expect("the item's id").to_owned()
}

/// A thread's row once it is not running.
fn at_rest(client: &mut Client, thread: &str) -> serde_json::Value {
    wait("the thread at rest", QUICK, || {
        let (row, _) = client.thread(thread);
        (row["state"] != "running").then_some(row)
    })
}

/// Review 1 P2-5 (a): workers stopped at a limit whose items settle while
/// they wait (one closed, one released) are let go: past their resets, and
/// after what lifts a refusal (a harness added, the node back), neither
/// is resumed, nor told to carry on, nor left anything queued.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_a_stopped_worker_whose_item_settled_is_never_resumed() {
    let scratch = Scratch::new("limit-watch-fix4-settled");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let closed = client.created("thread.create", json!({ "title": "Closed worker", "harness": "a-harness" }));
    let released = client.created("thread.create", json!({ "title": "Released worker", "harness": "a-harness" }));
    let closed_item = claimed_by(&mut client, &closed, "Count the files");
    let released_item = claimed_by(&mut client, &released, "Count the folders");
    stopped_after_writing(&mut client, &mut node, &closed, "5 seconds").await;
    stopped_after_writing(&mut client, &mut node, &released, "5 seconds").await;
    // The items settle while both wait on the limit.
    client.done("item.close", json!({ "item": closed_item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    client.done("item.release", json!({ "item": released_item }));
    // Past their resets and a few looks: neither is resumed.
    assert!(no_turn(&mut node, Duration::from_millis(7_000)).await, "a worker whose item settled was resumed");
    // What lifts a refusal held in memory: a harness added, the node back.
    client.harness("b-harness");
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a fenced worker ran once its refusal was lifted");
    for thread in [&closed, &released] {
        let row = at_rest(&mut client, thread);
        assert_eq!(row["last_turn"]["how"], "failed", "{row}");
        assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "nothing queued to carry it on: {row}");
    }
}

/// Review 1 P2-5 (b): a member's message, held with its turn at a limit
/// before the worker's harness read it, is never fenced when the worker's
/// item is released meanwhile: the turn runs again with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_a_members_held_message_is_never_fenced() {
    let scratch = Scratch::new("limit-watch-fix4-member-held");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2000"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "30000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let item = claimed_by(&mut client, &thread, "Count the files");
    client.done("thread.send", json!({ "thread": thread, "text": "Count the files" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed("429 Too Many Requests")).await;
    // The hub holds the turn, its message unread, with the claims the thread
    // has then: an item released before that is none the hold could be
    // fenced by.
    wait("the turn held at its end", QUICK, || (client.thread(&thread).1["retry"]["seq"] == 2).then_some(()));
    // Held at the limit with the member's message unread: the item is
    // released meanwhile.
    client.done("item.release", json!({ "item": item }));
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(again.message.text, "Count the files", "run again with the member's message");
    run(&mut node, &tid, &again, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// Review 1 P2-5 (c): looks of the watch that overlap a drain's later
/// slot (the watch looking again while that slot waits) resume each stopped
/// thread exactly once. A stop already fanned out is never picked up
/// again, so this does not reach `is_resume_pending_at`'s dedup of the same
/// stop twice: that is unit-tested
/// (`limit_watch::tests::a_resume_of_the_same_stop_is_scheduled_once`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_overlapping_recoveries_resume_a_stop_exactly_once() {
    let scratch = Scratch::new("limit-watch-fix4-once");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "1"),
            ("PILL_HUB_LIMIT_WATCH_MS", "4000"),
            ("PILL_HUB_LIMIT_DRAIN_STEP_MS", "3000"),
            ("PILL_HUB_LIMIT_DRAIN_JITTER_MS", "0"),
        ],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let second = client.created("thread.create", json!({ "title": "Second", "harness": "a-harness" }));
    let third = client.created("thread.create", json!({ "title": "Third", "harness": "a-harness" }));
    let (first_id, second_id, third_id) = (thread_id(&first), thread_id(&second), thread_id(&third));
    let mut early = Vec::new();
    stopped_at_a_limit_keeping(&mut client, &mut node, &first, "Count the files", "429 Too Many Requests", &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &second, "Count the folders", "429 Too Many Requests", &mut early).await;
    stopped_at_a_limit_keeping(&mut client, &mut node, &third, "Count the links", "429 Too Many Requests", &mut early).await;
    let canary = first_canary(&mut node, early, Duration::from_secs(10)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    run(&mut node, &first_id, &canary, 5, ended(TurnOutcome::Completed)).await;
    // The others follow one drain step apart; the watch keeps looking
    // meanwhile (every 4 s). Each runs once, through, and nothing more.
    let mut turns: Vec<ThreadId> = Vec::new();
    let until = Instant::now() + Duration::from_millis(12_000);
    while let Some(left) = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        let Ok(turn) = tokio::time::timeout(
            left,
            node.until("a turn", |frame| match frame {
                HubFrame::StartTurn(turn) => Some(turn.clone()),
                _ => None,
            }),
        )
        .await
        else {
            break;
        };
        run(&mut node, &turn.thread, &turn, 5, ended(TurnOutcome::Completed)).await;
        turns.push(turn.thread.clone());
    }
    let of = |thread: &ThreadId| turns.iter().filter(|turn| *turn == thread).count();
    assert_eq!((of(&first_id), of(&second_id), of(&third_id)), (0, 1, 1), "{turns:?}");
    for thread in [&second, &third] {
        completed_with_nothing_queued(&mut client, thread);
    }
}

/// Review 1 P2-5 (d): one recovery drain resumes what a member waits on
/// before other work, whichever stopped first: a member's thread that
/// stopped last goes before an imported thread that stopped earlier.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4_a_drain_resumes_a_members_thread_first() {
    let scratch = Scratch::new("limit-watch-fix4-priority");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "1"),
            ("PILL_HUB_LIMIT_WATCH_MS", "1000"),
            ("PILL_HUB_LIMIT_DRAIN_STEP_MS", "1500"),
            ("PILL_HUB_LIMIT_DRAIN_JITTER_MS", "200"),
        ],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let first = client.created("thread.create", json!({ "title": "First", "harness": "a-harness" }));
    let imported = client.created("thread.create", json!({ "title": "Imported", "harness": "a-harness", "origin": { "kind": "import", "from": "codex" } }));
    let members = client.created("thread.create", json!({ "title": "The member's", "harness": "a-harness" }));
    let (first_id, imported_id, members_id) = (thread_id(&first), thread_id(&imported), thread_id(&members));
    // Each read its message before the limit: nothing of a person's waits
    // in any queue, so only where each comes from places it.
    stopped_after_writing(&mut client, &mut node, &first, "6 seconds").await;
    stopped_after_writing(&mut client, &mut node, &imported, "6 seconds").await;
    stopped_after_writing(&mut client, &mut node, &members, "6 seconds").await;
    let canary = a_turn(&mut node, Duration::from_secs(15)).await;
    assert_eq!(canary.thread, first_id, "the oldest goes first");
    run(&mut node, &first_id, &canary, 6, ended(TurnOutcome::Completed)).await;
    let next = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(next.thread, members_id, "the member's thread first");
    let then = a_turn(&mut node, Duration::from_secs(10)).await;
    assert_eq!(then.thread, imported_id, "the imported thread after it");
}

// ----------------------------------------- Token Efficiency Fix 4 (4b)

/// The head of `thread`'s queue, as the record holds it.
fn queue_head(client: &mut Client, thread: &str) -> serde_json::Value {
    client.thread(thread).0["queued"][0].clone()
}

/// A worker whose turn read its message and stopped at a limit that resets
/// in 2 s is sent first once it is past; that run (told to carry on, the
/// hub's own prompt) stops at the limit again before its harness reads it,
/// held once and then for good: its put-back head is the hub's run-again
/// prompt alone.
async fn stopped_with_a_prompt_unread(client: &mut Client, node: &mut StandIn, thread: &str) {
    let tid = thread_id(thread);
    stopped_after_writing(client, node, thread, "2 seconds").await;
    let resumed = turn_of(node, &tid, Duration::from_secs(15)).await;
    assert!(resumed.message.text.contains("Carry on from where it stopped"), "{:?}", resumed.message.text);
    run(node, &tid, &resumed, 6, failed("429 Too Many Requests")).await;
    let again = turn_of(node, &tid, QUICK).await;
    run(node, &tid, &again, 8, failed("429 Too Many Requests")).await;
    let row = at_rest(client, thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let head = &row["queued"][0];
    assert!(head["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "its prompt put back: {row}");
    assert!(head["text"].as_str().is_some_and(|text| text.contains("Carry on from where it stopped")), "{row}");
}

/// Review 2 R2-P2c: a worker stopped with its put-back head the hub's own
/// run-again prompt, unread. Its item settles: the head leaves its queue for
/// good, so nothing runs it when a harness is added, the node comes back,
/// or the hub restarts (whose rebuild, its claim ended since its stop,
/// watches it no more).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4b_a_fenced_workers_unread_prompt_is_gone_for_good() {
    let scratch = Scratch::new("limit-watch-fix4b-prompt-gone");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &thread, "Count the files");
    stopped_with_a_prompt_unread(&mut client, &mut node, &thread).await;
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    wait("the prompt off its queue", QUICK, || queue_head(&mut client, &thread).is_null().then_some(()));
    // What lifts a refusal held in memory: a harness added, the node back.
    client.harness("b-harness");
    drop(node);
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let mut node = node;
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a fenced worker ran");
    // A restart: its claim ended since its stop, it is watched no more.
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(5_000)).await, "a fenced worker ran after a restart");
    assert!(queue_head(&mut client, &thread).is_null(), "{}", client.thread(&thread).0);
}

/// Review 2 R2-P2a: a worker stopped with a peer's message unread at the
/// head of its queue. Its item settles: the worker is let go, but the
/// peer's message is refused, never deleted: it stays at the head.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4b_a_peers_unread_message_on_a_fenced_worker_survives() {
    let scratch = Scratch::new("limit-watch-fix4b-peer");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "30000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let (peer_id, worker_id) = (thread_id(&peer), thread_id(&worker));
    let item = claimed_by(&mut client, &worker, "Count the links");
    // The peer, in a turn of its own, sends the worker its work.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the links over" }));
    let turn = turn_of(&mut node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Count the links" }), at: now_ms() })).await;
    // The worker's turn on it stops at a limit before reading it: held
    // once, then for good.
    let first = turn_of(&mut node, &worker_id, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &worker_id, &first, 1, failed("429 Too Many Requests")).await;
    let second = turn_of(&mut node, &worker_id, QUICK).await;
    run(&mut node, &worker_id, &second, 3, failed("429 Too Many Requests")).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["queued"][0]["text"], "Count the links", "the peer's message put back: {row}");
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let head = queue_head(&mut client, &worker);
    assert_eq!(head["text"], "Count the links", "refused, never deleted: {}", client.thread(&worker).0);
}

// ----------------------------------------- Token Efficiency Fix 4 (4c)

/// Review 2b P2-A: a worker resumed from a stop (told to carry on, the
/// hub's own prompt, `folded-`) is held at the limit again before its
/// harness reads it. Its item closes while it is held: the held turn ends
/// interrupted and its carry-on goes with it, never put back. Nothing is
/// left queued, and nothing runs when a harness is added or the node comes
/// back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4c_a_held_carry_on_on_a_fenced_worker_is_dropped_not_requeued() {
    let scratch = Scratch::new("limit-watch-fix4c-carry-on");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "2000"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    let item = claimed_by(&mut client, &thread, "Count the files");
    stopped_after_writing(&mut client, &mut node, &thread, "2 seconds").await;
    // Past its reset it is resumed, told to carry on; that turn stops at
    // the limit before its harness reads it, and is held.
    let resumed = turn_of(&mut node, &tid, Duration::from_secs(15)).await;
    assert!(resumed.message.text.contains("Carry on from where it stopped"), "{:?}", resumed.message.text);
    run(&mut node, &tid, &resumed, 6, failed("429 Too Many Requests")).await;
    // The hub holds the turn, with the claims the thread has then: its end
    // written (`ended_seq`) comes before that, and an item closed in between
    // is none the hold could be fenced by.
    wait("the turn held at its end", QUICK, || (client.thread(&thread).1["retry"]["seq"] == 7).then_some(()));
    // Held, its carry-on unread: the item closes meanwhile.
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    let row = wait("the held turn fenced", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running" && row["last_turn"]["how"] == "interrupted").then_some(row)
    });
    assert!(row["queued"].as_array().is_none_or(|queued| queued.is_empty()), "its carry-on dropped, never put back: {row}");
    // What lifts a refusal held in memory: a harness added, the node back.
    client.harness("b-harness");
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a fenced worker's carry-on ran");
    assert!(queue_head(&mut client, &thread).is_null(), "{}", client.thread(&thread).0);
}

/// A stand-in for pill-router's grant broker: answers each lease with the
/// next of `answers` (the last again once they run out), any report with
/// ok, and a look at what it can do (`GET /v1/capabilities`, the hub's as
/// it starts) with not found, so the look never takes a lease's answer. An
/// answer's `__delay_ms` is waited before it is given.
async fn grant_router(answers: Vec<(u16, serde_json::Value)>) -> String {
    grant_router_of(std::sync::Arc::new(std::sync::Mutex::new(answers.into()))).await
}

/// What a [`grant_router`] answers next, for a test that changes it.
type GrantAnswers = std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<(u16, serde_json::Value)>>>;

/// [`grant_router`], its answers changed by the test meanwhile.
async fn grant_router_of(answers: GrantAnswers) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { return };
            let answers = answers.clone();
            tokio::spawn(async move {
                let mut read = Vec::new();
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        return;
                    }
                    read.extend_from_slice(&chunk[..n]);
                    if let Some(at) = read.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&read[..head_end]).to_string();
                let length: usize = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                while read.len() < head_end + length {
                    let Ok(n) = stream.read(&mut chunk).await else { return };
                    if n == 0 {
                        break;
                    }
                    read.extend_from_slice(&chunk[..n]);
                }
                let path = head.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let (status, mut answer) = if path.ends_with("/feedback") {
                    (200, json!({ "ok": true, "locked": true }))
                } else if head.starts_with("GET ") {
                    (404, json!({}))
                } else {
                    let mut answers = answers.lock().unwrap();
                    if answers.len() > 1 { answers.pop_front().unwrap() } else { answers.front().cloned().unwrap_or((500, json!({}))) }
                };
                if let Some(delay) = answer.as_object_mut().and_then(|answer| answer.remove("__delay_ms")).and_then(|ms| ms.as_u64()) {
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                }
                let answer = answer.to_string();
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}", answer.len());
                let _ = stream.write_all(reply.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    url
}

/// Review 2 R2-P1: a peer hands an Antigravity worker its work; the
/// worker's account hits its quota before its harness reads it, and the
/// turn is held for another account. A member steers it meanwhile: the
/// steer is folded into the run again (the peer's message, the member's
/// words with it), which finds no account left to lease and is put back at
/// the head of the queue as the peer's, the member's words noted in it. The
/// worker's item is released while it waits: the member's words are never
/// deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fix4b_a_members_words_folded_into_a_put_back_head_survive_a_fence() {
    const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
    let lease = (200, json!({ "account_id": "ag-1", "access_token": "ya29.one", "token_type": "Bearer", "expires_at_ms": now_ms() + 3_600_000, "project_id": "proj-1" }));
    let no_account = (503, json!({ "error": { "type": "no_eligible_account", "message": "no eligible account" } }));
    let url = grant_router(vec![lease, no_account]).await;
    let scratch = Scratch::new("limit-watch-fix4b-folded");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", url.as_str()), ("PILL_HUB_RETRY_LEAST_MS", "3000"), ("PILL_HUB_RETRY_MS", "60000"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("antigravity");
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "antigravity" }));
    let (peer_id, tid) = (thread_id(&peer), thread_id(&worker));
    let item = claimed_by(&mut client, &worker, "Do the thing");
    // The peer, in a turn of its own, sends the worker its work.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the work over" }));
    let turn = turn_of(&mut node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Do the thing" }), at: now_ms() })).await;
    // Its quota hit before its harness read the peer's message.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Do the thing");
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, failed(QUOTA)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 2)).await;
    // Held for another account (3 s); once the hub holds the turn, the
    // member steers meanwhile: kept for the run again, never sent to the
    // node.
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let holds_steer = |row: &serde_json::Value| row["queued"].as_array().is_some_and(|queued| queued.iter().any(|m| m["text"].as_str().is_some_and(|text| text.contains("Skip the docs"))));
    let row = wait("the run again failed for want of an account", Duration::from_secs(20), || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(holds_steer(&row), "the run again put back with the member's words: {row}");
    client.done("item.release", json!({ "item": item }));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let row = client.thread(&worker).0;
    assert!(holds_steer(&row), "the member's words were deleted: {row}");
}

// ------------------------- Held run again's folded steer (itm_01MA03ZQ3X)

/// A peer hands a worker its work; the worker's turn stops at a limit
/// before its harness reads it, and is held. A member steers it meanwhile:
/// the steer is folded into the run again, which its node takes and which
/// stops at the limit unread again. What that run again carried rides on
/// the message its harness never read: the turn is held again with the
/// member's words, so its item closing meanwhile never fences it (a
/// person's words wait on it), the next run again still says them, and
/// failed for good, they are put back with the peer's message, never lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_folded_into_a_held_run_again_survives_failing_unread_twice() {
    const LIMIT: &str = "429 Too Many Requests: rate limit reached. Retry-After: 1";
    let scratch = Scratch::new("limit-watch-held-steer-twice");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "2"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let (peer_id, tid) = (thread_id(&peer), thread_id(&worker));
    let item = claimed_by(&mut client, &worker, "Count the links");
    // The peer, in a turn of its own, sends the worker its work.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the links over" }));
    let turn = turn_of(&mut node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Count the links" }), at: now_ms() })).await;
    // Stopped at the limit before its harness read the peer's message: held.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &tid, &first, 1, failed(LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    // The member steers it while it is held: kept for its run again.
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links") && second.message.text.contains("Skip the docs"), "the steer folded into the run again: {:?}", second.message.text);
    // Its node takes the run again, and it stops at the limit unread again.
    run(&mut node, &tid, &second, 3, failed(LIMIT)).await;
    wait("the turn held again at its second end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 4).then_some(()));
    assert_eq!(client.thread(&worker).0["state"], "running", "held again");
    // Its item closes while it is held: the member's words still wait on
    // it, so it is never fenced, and runs again with them.
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    let third = turn_of(&mut node, &tid, QUICK).await;
    assert!(third.message.text.starts_with("Count the links"), "{:?}", third.message.text);
    assert!(third.message.text.contains("Skip the docs"), "the member's steer lost on the second unread failure: {:?}", third.message.text);
    assert_eq!(third.message.text.matches("Skip the docs").count(), 1, "said once: {:?}", third.message.text);
    // Past the hub's tries it fails for good: put back with the member's words.
    run(&mut node, &tid, &third, 5, failed(LIMIT)).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let holds = |head: &serde_json::Value| head["text"].as_str().is_some_and(|text| text.contains("Count the links") && text.contains("Skip the docs"));
    assert!(holds(&row["queued"][0]), "put back with the member's words: {row}");
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let head = queue_head(&mut client, &worker);
    assert!(holds(&head), "the member's words were deleted: {}", client.thread(&worker).0);
}

/// Step 3 P2-1: a member's steer folded into a held turn's run again,
/// which its node takes; the hub restarts while that run goes on. What the
/// run again carried was kept on disk with the unread message as its node
/// took it (`KeptRetry::unread`), so the restarted hub holds the message
/// again with the steer's words: the run failing unread past the hub's
/// tries puts them back with the member's message, said once, never lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_folded_into_a_held_run_again_survives_a_restart_mid_run() {
    const LIMIT: &str = "429 Too Many Requests: rate limit reached. Retry-After: 1";
    let scratch = Scratch::new("limit-watch-held-steer-restart");
    let env = [("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    // Stopped at the limit before its harness read it: held.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &tid, &first, 1, failed(LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    // The member steers it while it is held: folded into its run again.
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links") && second.message.text.contains("Skip the docs"), "the steer folded into the run again: {:?}", second.message.text);
    // Its node takes the run again and begins it: the hub restarts.
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 3)).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    // It stops at the limit again, past its one try, having read nothing.
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, failed(LIMIT)))).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let head = &row["queued"][0];
    assert!(head["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
    let text = head["text"].as_str().unwrap_or_default();
    assert!(text.starts_with("Count the links") && text.contains("Skip the docs"), "the member's steer lost across the restart: {row}");
    let said = row["queued"].as_array().map_or(0, |queued| queued.iter().map(|m| m["text"].as_str().unwrap_or_default().matches("Skip the docs").count()).sum::<usize>());
    assert_eq!(said, 1, "said once: {row}");
}

/// Step 3 M5: a peer hands a worker its work, held at a limit unread; a
/// member's steer is folded into its run again, which its node refuses
/// (not stopped: refused). The peer's message goes back at the head of the
/// queue with the member's words, whose words they are noted under it: its
/// item closing meanwhile never deletes them (a person's words wait on it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_folded_into_a_refused_held_run_again_is_put_back_and_never_fenced() {
    const LIMIT: &str = "429 Too Many Requests: rate limit reached. Retry-After: 1";
    let scratch = Scratch::new("limit-watch-held-steer-refused");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let (peer_id, tid) = (thread_id(&peer), thread_id(&worker));
    let item = claimed_by(&mut client, &worker, "Count the links");
    // The peer, in a turn of its own, sends the worker its work.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the links over" }));
    let turn = turn_of(&mut node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Count the links" }), at: now_ms() })).await;
    // Stopped at the limit before its harness read the peer's message: held.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &tid, &first, 1, failed(LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    // The member steers it while it is held: folded into its run again.
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links") && second.message.text.contains("Skip the docs"), "the steer folded into the run again: {:?}", second.message.text);
    // Its node refuses the run again (not stopped before it began).
    let refused = pill_proto::wire::Applied { id: second.id.clone(), ok: false, error: Some("the thread's folder is gone".into()), stopped: false, rotated: false };
    node.send(&NodeFrame::Applied(refused)).await;
    let row = at_rest(&mut client, &worker);
    let holds = |head: &serde_json::Value| head["text"].as_str().is_some_and(|text| text.starts_with("Count the links") && text.contains("Skip the docs"));
    let head = &row["queued"][0];
    assert!(holds(head), "put back with the member's words: {row}");
    assert!(head["id"].as_str().unwrap_or_default().starts_with("failed-"), "{row}");
    assert_eq!(head["by"]["kind"], "thread", "still the peer's message: {row}");
    // Its item closes meanwhile: a person's words wait on it, never deleted.
    client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } }));
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let head = queue_head(&mut client, &worker);
    assert!(holds(&head), "the member's words were deleted: {}", client.thread(&worker).0);
}

// --- itm_01MA9VZ5H518FJAC5P9WB2ZFE4: a held turn parked with its project -----

const PARK_LIMIT: &str = "429 Too Many Requests: rate limit reached. Retry-After: 1";

/// The hub's stop and end of `thread` on its node as its project stops.
async fn stopped_and_ended(node: &mut StandIn, thread: &ThreadId) {
    node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(order) if &order.thread == thread).then_some(())).await;
    node.until("the end", |frame| matches!(frame, HubFrame::EndThread(order) if &order.thread == thread).then_some(())).await;
}

/// The texts in `thread`'s queue, in order.
fn queued_texts(client: &mut Client, thread: &str) -> Vec<String> {
    client.thread(thread).0["queued"].as_array().map(|queued| queued.iter().map(|m| m["text"].as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default()
}

/// How often `words` are said across `thread`'s queue.
fn said_in_queue(client: &mut Client, thread: &str, words: &str) -> usize {
    queued_texts(client, thread).iter().map(|text| text.matches(words).count()).sum()
}

/// `thread` at rest with its project stopped (parked, or queued behind
/// the stop once a message is put back), with `words` in its queue.
fn parked_with(client: &mut Client, thread: &str, words: &[&str]) -> serde_json::Value {
    let deadline = Instant::now() + QUICK;
    loop {
        let (row, _) = client.thread(thread);
        let all: String = row["queued"].as_array().map(|queued| queued.iter().map(|m| m["text"].as_str().unwrap_or_default()).collect::<Vec<_>>().join("\n")).unwrap_or_default();
        if row["state"] != "running" && words.iter().all(|words| all.contains(words)) {
            return row;
        }
        assert!(Instant::now() < deadline, "waited {QUICK:?} for the held message put back as its project stopped: {row}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// T1: a peer hands a worker its work; the worker's turn stops at a limit
/// before its harness reads it, and is held. A member steers it: the steer
/// is folded into its run again, which the hub hands its node. Before the
/// node answers, the project is stopped: the node is told to stop and end
/// the thread, and the peer's message goes back at the head of its queue
/// at once, with the member's words, still the peer's. The node's late
/// word that the run again was stopped before it began puts nothing back
/// twice, and nothing runs while the project is stopped. Started again,
/// the worker runs with both, said once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turns_unread_message_and_folded_steer_survive_its_project_stopping() {
    let scratch = Scratch::new("limit-watch-parked-held");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let peer = client.created("thread.create", json!({ "title": "Peer", "harness": "a-harness", "project": project }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let (peer_id, tid) = (thread_id(&peer), thread_id(&worker));
    // The peer, in a turn of its own, sends the worker its work.
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the links over" }));
    let turn = turn_of(&mut node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Count the links" }), at: now_ms() })).await;
    // Stopped at the limit before its harness read the peer's message: held.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &tid, &first, 1, failed(PARK_LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    // The member steers it while it is held: folded into its run again,
    // which its node is handed and has not answered yet.
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links") && second.message.text.contains("Skip the docs"), "the steer folded into the run again: {:?}", second.message.text);
    // The project stops: its node is told to stop and end the thread, and
    // the peer's message is back at the head with the member's words.
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    let row = parked_with(&mut client, &worker, &["Count the links", "Skip the docs"]);
    let head = &row["queued"][0];
    let text = head["text"].as_str().unwrap_or_default();
    assert!(text.starts_with("Count the links") && text.contains("Skip the docs"), "one message, the steer on it: {row}");
    assert_eq!(head["by"]["kind"], "thread", "still the peer's message: {row}");
    assert_eq!(head["by"]["thread"], peer.as_str(), "the peer's own: {row}");
    // The node's late word: the run again was stopped before it began.
    let stopped = pill_proto::wire::Applied { id: second.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false };
    node.send(&NodeFrame::Applied(stopped)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a turn ran while its project was stopped");
    assert_eq!(said_in_queue(&mut client, &worker, "Count the links"), 1, "put back once: {}", client.thread(&worker).0);
    assert_eq!(said_in_queue(&mut client, &worker, "Skip the docs"), 1, "put back once: {}", client.thread(&worker).0);
    // Started again: the worker runs with both, once.
    client.done("project.start", json!({ "project": project }));
    let third = turn_of(&mut node, &tid, QUICK).await;
    assert!(third.message.text.starts_with("Count the links"), "{:?}", third.message.text);
    assert_eq!(third.message.text.matches("Skip the docs").count(), 1, "the member's steer, said once: {:?}", third.message.text);
    assert_eq!(third.message.text.matches("Count the links").count(), 1, "{:?}", third.message.text);
}

/// T2: a member's message stops at a limit before its harness reads it,
/// held on a long wait; the member steers it meanwhile (kept for its run
/// again, which has not come yet). The project stops before the run again:
/// the message and the steer are both kept in its queue, in order, and
/// once the project is started again the worker runs with them, in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_parked_before_its_run_again_keeps_its_message_and_the_steer_kept_for_it() {
    let scratch = Scratch::new("limit-watch-parked-waiting");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "30000"), ("PILL_HUB_RETRY_LEAST_MS", "30000"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    run(&mut node, &tid, &first, 1, failed(PARK_LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    assert_eq!(client.thread(&worker).0["state"], "running", "held");
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    // Stopped long before its run again is due.
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    parked_with(&mut client, &worker, &["Count the links", "Skip the docs"]);
    let all = queued_texts(&mut client, &worker).join("\n\n");
    assert!(all.find("Count the links") < all.find("Skip the docs"), "in order: {all:?}");
    assert_eq!(all.matches("Count the links").count(), 1, "{all:?}");
    assert_eq!(all.matches("Skip the docs").count(), 1, "{all:?}");
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "a turn ran while its project was stopped");
    // Started again: both run, in order, each once.
    client.done("project.start", json!({ "project": project }));
    let next = turn_of(&mut node, &tid, QUICK).await;
    assert!(next.message.text.starts_with("Count the links"), "{:?}", next.message.text);
    let mut ran = next.message.text.clone();
    if !ran.contains("Skip the docs") {
        run(&mut node, &tid, &next, 3, ended(TurnOutcome::Completed)).await;
        let after = turn_of(&mut node, &tid, QUICK).await;
        ran = format!("{ran}\n\n{}", after.message.text);
    }
    assert_eq!(ran.matches("Count the links").count(), 1, "{ran:?}");
    assert_eq!(ran.matches("Skip the docs").count(), 1, "{ran:?}");
    assert!(ran.find("Count the links") < ran.find("Skip the docs"), "in order: {ran:?}");
}

/// T3: a held turn's run again is taken by its node, begins and writes
/// something of its own: its message was read. The project stopping then
/// puts nothing back: what was answered is never run twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turns_run_again_that_wrote_is_never_put_back_as_its_project_stops() {
    let scratch = Scratch::new("limit-watch-parked-wrote");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed(PARK_LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links"), "run again with its message: {:?}", second.message.text);
    // Taken, begun, and it writes.
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 4, 1, false, "Working on it..."))).await;
    node.until("the words, acknowledged", |frame| acked(frame, &tid, 4)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    let row = wait("at rest", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running").then_some(row)
    });
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let (row_now, _) = client.thread(&worker);
    assert!(row_now["queued"].as_array().is_none_or(Vec::is_empty), "an answered message put back: {row_now} (was {row})");
}

/// T4: a member's steer folded into a held turn's run again, which its
/// node takes and begins (nothing written); the hub restarts, and the
/// project is stopped before the run ends. The message and the steer kept
/// on disk with how it was held are put back once, and run once the
/// project is started again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_parked_after_a_restart_keeps_its_message_from_disk() {
    let scratch = Scratch::new("limit-watch-parked-restart");
    let env = [("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed(PARK_LIMIT)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 2).then_some(()));
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.starts_with("Count the links") && second.message.text.contains("Skip the docs"), "{:?}", second.message.text);
    // Taken and begun, nothing written: the hub restarts.
    node.applied(&second.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 3)).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed_live(&hub.address(), &node_id, &key, std::slice::from_ref(&tid)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    // Stopped before the run ends: its node stops the run, as asked, and
    // says so (nothing written).
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    let stop = TurnMark::Ended { outcome: TurnOutcome::Interrupted, error: None, how: Some(TurnEnd::Stopped), grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(&tid, 4, stop))).await;
    node.until("the stopped end, acknowledged", |frame| acked(frame, &tid, 4)).await;
    let row = parked_with(&mut client, &worker, &["Count the links", "Skip the docs"]);
    let text = row["queued"][0]["text"].as_str().unwrap_or_default();
    assert!(text.starts_with("Count the links") && text.contains("Skip the docs"), "{row}");
    // Held no longer: nothing of the hold is kept to put it back again.
    wait("the hold let go", QUICK, || client.thread(&worker).1["retry"].is_null().then_some(()));
    tokio::time::sleep(Duration::from_millis(1_000)).await;
    assert_eq!(said_in_queue(&mut client, &worker, "Count the links"), 1, "put back once: {}", client.thread(&worker).0);
    assert_eq!(said_in_queue(&mut client, &worker, "Skip the docs"), 1, "put back once: {}", client.thread(&worker).0);
    client.done("project.start", json!({ "project": project }));
    let third = turn_of(&mut node, &tid, QUICK).await;
    assert!(third.message.text.starts_with("Count the links"), "{:?}", third.message.text);
    assert_eq!(third.message.text.matches("Skip the docs").count(), 1, "{:?}", third.message.text);
}

/// T5 (P2-1a, P2-1b): a member's message is handed to its node, which is
/// still copying its files (no answer yet); the member steers it (sent to
/// the node), and the project is stopped. The node hands the steer back:
/// queued in the stopped project, the thread is asked for again. The
/// message never taken up stays queued with the steer, then and when the
/// node's late word says the start was stopped before it began: neither is
/// taken for sent. Nothing runs while the project is stopped; started
/// again, both run, each once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_message_never_begun_and_a_steer_survive_its_project_stopping() {
    let scratch = Scratch::new("limit-watch-parked-handed");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    // Handed, never answered: its node still copies its files.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The member's steer goes out to the node, kept by the hub until the
    // node answers it.
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let steer = node
        .until("the steer", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == tid && steer.message.text.contains("Skip the docs") => Some(steer.clone()),
            _ => None,
        })
        .await;
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    // Never given (no turn runs there): the node hands the steer back, and
    // it is queued behind the message in the stopped project.
    let back = pill_proto::wire::Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into is not running".into()), stopped: false, rotated: false };
    node.send(&NodeFrame::Applied(back)).await;
    parked_with(&mut client, &worker, &["Count the links", "Skip the docs"]);
    // The node's late word: the start was stopped before it began.
    let stopped = pill_proto::wire::Applied { id: first.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false };
    node.send(&NodeFrame::Applied(stopped)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a turn ran while its project was stopped");
    let all = queued_texts(&mut client, &worker).join("\n\n");
    assert_eq!(all.matches("Count the links").count(), 1, "kept once: {}", client.thread(&worker).0);
    assert_eq!(all.matches("Skip the docs").count(), 1, "kept once: {}", client.thread(&worker).0);
    // Where the handed-back steer lands in a parked thread's queue is the
    // fold's (it goes behind a message only while the thread runs): not
    // asserted here, only that nothing is lost or said twice.
    // Started again: both run, each once.
    client.done("project.start", json!({ "project": project }));
    let next = turn_of(&mut node, &tid, QUICK).await;
    let mut ran = next.message.text.clone();
    if !(ran.contains("Skip the docs") && ran.contains("Count the links")) {
        run(&mut node, &tid, &next, 1, ended(TurnOutcome::Completed)).await;
        let after = turn_of(&mut node, &tid, QUICK).await;
        ran = format!("{ran}\n\n{}", after.message.text);
    }
    assert_eq!(ran.matches("Count the links").count(), 1, "{ran:?}");
    assert_eq!(ran.matches("Skip the docs").count(), 1, "{ran:?}");
}

/// T6 (M3): a turn that wrote something of its own stops at a limit and
/// is held: its message was read, so its run again is the hub's prompt.
/// A member steers it while it is held (folded into the run again); its
/// node is handed the run again and has not answered when the project
/// stops. Only the member's words go back to its queue, as the member's,
/// once: never the hub's prompt. Started again, the worker runs them once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_parked_run_again_with_nothing_unread_keeps_only_the_members_steer() {
    let scratch = Scratch::new("limit-watch-parked-steer");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    // Read and answered in part, then stopped at the limit: held.
    let first = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Counted three so far"))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(PARK_LIMIT)))).await;
    node.until("the held end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    client.done("thread.steer", json!({ "thread": worker, "text": "Skip the docs" }));
    let second = turn_of(&mut node, &tid, QUICK).await;
    assert!(second.message.text.contains("Skip the docs"), "the steer folded into the run again: {:?}", second.message.text);
    assert!(!second.message.text.contains("Count the links"), "its message was read: {:?}", second.message.text);
    // Stopped before the node answers.
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    let row = parked_with(&mut client, &worker, &["Skip the docs"]);
    let stopped = pill_proto::wire::Applied { id: second.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false };
    node.send(&NodeFrame::Applied(stopped)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "a turn ran while its project was stopped");
    let (now, _) = client.thread(&worker);
    let queued = now["queued"].as_array().cloned().unwrap_or_default();
    assert_eq!(queued.len(), 1, "the member's words alone: {now} (was {row})");
    assert_eq!(queued[0]["text"].as_str().map(str::trim), Some("Skip the docs"), "the hub's prompt taken out: {now}");
    assert_eq!(queued[0]["by"]["kind"], "member", "the member's own: {now}");
    // Started again: the member's words run, once, never the hub's prompt.
    client.done("project.start", json!({ "project": project }));
    let third = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(third.message.text.matches("Skip the docs").count(), 1, "{:?}", third.message.text);
    assert!(!third.message.text.contains("capacity is back"), "never the hub's prompt: {:?}", third.message.text);
    assert!(!third.message.text.contains("Count the links"), "{:?}", third.message.text);
}

/// T5b (P2-1a): a member's message is handed to its node, which is still
/// copying its files (no answer yet), and the project is stopped. Started
/// again before the node says anything more, the thread is asked for
/// while it is still parked: the message never taken up is not taken for
/// delivered as it heads the queue, so it runs, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_message_never_begun_runs_once_its_project_is_started_again() {
    let scratch = Scratch::new("limit-watch-parked-handed-start");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "2500"), ("PILL_HUB_RETRY_LEAST_MS", "2500"), ("PILL_HUB_RETRY_TRIES", "3"), ("PILL_HUB_LIMIT_WATCH_MS", "60000")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    // Handed, never answered: its node still copies its files.
    let first = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(first.message.text, "Count the links");
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    parked_with(&mut client, &worker, &["Count the links"]);
    assert!(no_turn(&mut node, Duration::from_millis(1_000)).await, "a turn ran while its project was stopped");
    assert_eq!(said_in_queue(&mut client, &worker, "Count the links"), 1, "kept once: {}", client.thread(&worker).0);
    // Started again: the message runs, once.
    client.done("project.start", json!({ "project": project }));
    let next = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(next.message.text, "Count the links");
    run(&mut node, &tid, &next, 1, ended(TurnOutcome::Completed)).await;
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "run twice");
}

/// A hub with one place of one room that queues when full, its node
/// welcomed, and a project with a worker in it.
async fn one_room_project(name: &str) -> (Scratch, HubProcess, Client, StandIn, String, String, ThreadId) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, &[]);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let project = client.created("project.create", json!({ "name": "Links" }));
    let (node_id, key) = hub.pair("the laptop");
    let (node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness", "project": project }));
    let tid = thread_id(&worker);
    (scratch, hub, client, node, project, worker, tid)
}

/// Another thread, in no project, takes the only room: its turn begins
/// and runs on.
async fn room_held(client: &mut Client, node: &mut StandIn) -> ThreadId {
    let holder = client.created("thread.create", json!({ "title": "Hold the room", "harness": "a-harness" }));
    let hid = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
    let held = turn_of(node, &hid, QUICK).await;
    node.applied(&held.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&hid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &hid, 1)).await;
    hid
}

/// The holder's turn ends: the room is free. The turns handed before its
/// end is acknowledged (a thread waiting for the room is handed its turn
/// at once) are returned, never passed over.
async fn room_freed(node: &mut StandIn, holder: &ThreadId) -> Vec<StartTurn> {
    node.send(&NodeFrame::Entry(mark_piece(holder, 2, ended(TurnOutcome::Completed)))).await;
    let mut handed = Vec::new();
    node.until("the end, acknowledged", |frame| {
        if let HubFrame::StartTurn(turn) = frame {
            handed.push(turn.clone());
        }
        acked(frame, holder, 2)
    })
    .await;
    handed
}

/// No turn of `thread` within `within`; other threads' pass.
async fn no_turn_of(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let until = Instant::now() + within;
    while let Some(left) = until.checked_duration_since(Instant::now()) {
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if &turn.thread == thread => panic!("thread {thread} was started: {:?}", turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// T5c (P1-1): a thread that ran a turn before (what its node was handed
/// for it still kept) waits in line for the only room with its next
/// message as its project stops: parked, its place in the queue taken on
/// purpose. That earlier hand-off is none of the park's: nothing asks for
/// the thread, so started again, with room, it stays parked, its message
/// kept, never run by itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waiting_for_room_is_never_run_by_its_project_stopping_and_starting() {
    let (_scratch, _hub, mut client, mut node, project, worker, tid) = one_room_project("limit-watch-parked-queued").await;
    // A turn run to its end: what its node was handed for it is kept.
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, ended(TurnOutcome::Completed)).await;
    wait("the worker's turn over", QUICK, || (client.thread(&worker).0["state"] != "running").then_some(()));
    // Its next message waits for room.
    let holder = room_held(&mut client, &mut node).await;
    client.done("thread.send", json!({ "thread": worker, "text": "Skip the docs" }));
    wait("it to wait for room", QUICK, || (client.thread(&worker).0["state"] == "queued").then_some(()));
    // Its project stops: parked with its message.
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    wait("it parked", QUICK, || (client.thread(&worker).0["state"] == "parked").then_some(()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Started again, and the room freed: it stays parked.
    client.done("project.start", json!({ "project": project }));
    let handed = room_freed(&mut node, &holder).await;
    assert!(handed.iter().all(|turn| turn.thread != tid), "run by itself: {:?}", handed.iter().map(|turn| &turn.message.text).collect::<Vec<_>>());
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;
    let (row, _) = client.thread(&worker);
    assert_eq!(row["state"], "parked", "asked for by itself: {row}");
    assert_eq!(said_in_queue(&mut client, &worker, "Skip the docs"), 1, "kept: {}", client.thread(&worker).0);
}

/// T5d (R2-1): a message handed to its node and never begun, its project
/// stopped, then started again while another thread holds the only room
/// (its wait in line no longer held by the stopped project). The node's
/// late word that the start was stopped before it began, come after that,
/// is still the park's: the message stays queued, and runs, once, when the
/// room is free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handed_message_never_begun_survives_a_late_stop_after_its_project_starts_with_no_room() {
    let (_scratch, _hub, mut client, mut node, project, worker, tid) = one_room_project("limit-watch-parked-late-stop-no-room").await;
    client.done("thread.send", json!({ "thread": worker, "text": "Count the links" }));
    // Handed, never answered: its node still copies its files.
    let first = turn_of(&mut node, &tid, QUICK).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    stopped_and_ended(&mut node, &tid).await;
    parked_with(&mut client, &worker, &["Count the links"]);
    // Another thread takes the room; the project is started again.
    let holder = room_held(&mut client, &mut node).await;
    client.done("project.start", json!({ "project": project }));
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The node's late word: the start was stopped before it began.
    let stopped = pill_proto::wire::Applied { id: first.id.clone(), ok: false, error: Some("stopped before it began".into()), stopped: true, rotated: false };
    node.send(&NodeFrame::Applied(stopped)).await;
    no_turn_of(&mut node, &tid, Duration::from_millis(1_500)).await;
    assert_eq!(said_in_queue(&mut client, &worker, "Count the links"), 1, "kept once: {}", client.thread(&worker).0);
    // The room free: it runs, once.
    let handed = room_freed(&mut node, &holder).await;
    let next = match handed.into_iter().find(|turn| turn.thread == tid) {
        Some(next) => next,
        None => turn_of(&mut node, &tid, QUICK).await,
    };
    assert_eq!(next.message.text, "Count the links");
    run(&mut node, &tid, &next, 1, ended(TurnOutcome::Completed)).await;
    assert!(no_turn(&mut node, Duration::from_millis(1_500)).await, "run twice");
}

/// Review 1 P2-2 (a), the Crpko incident end to end: Claude Code on
/// pill-router, an Opus turn held on a passing 503 (tried again, not
/// failed) while pill-router says Opus is unavailable, its legacy `claude`
/// sign-in ok and serving Opus. Over many retry periods the held turn is
/// never run again into the dry pool (no false "capacity is back"), it
/// stays held, and pill-router is asked again what it serves, no more
/// often than the watches' period however often the turn is due. Once
/// pill-router serves Opus again, the turn runs with its message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_waits_on_pill_router_asking_it_again_and_runs_once_it_serves() {
    let router = Router::start(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", false)
    ]))
    .await;
    let scratch = Scratch::new("limit-watch-held-gate");
    // Held, not failed: tries enough for a minute at a 100 ms interval.
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "600"),
            ("PILL_HUB_LIMIT_WATCH_MS", "1000"),
        ],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let opus = client.created(
        "thread.create",
        json!({ "title": "Opus", "harness": "claude-code", "model": "claude-opus-5-5" }),
    );
    let opus_id = thread_id(&opus);
    client.done("thread.send", json!({ "thread": opus, "text": "Count the files" }));
    let first = turn_of(&mut node, &opus_id, QUICK).await;
    run(
        &mut node,
        &opus_id,
        &first,
        1,
        failed(r#"API Error: 503 {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#),
    )
    .await;
    let before = router.looks();
    // Forty or so retry periods: never run again while Opus is out.
    assert!(
        no_turn(&mut node, Duration::from_millis(4_000)).await,
        "a held turn ran into a model pill-router cannot serve: {}",
        hub.log_tail()
    );
    let (row, _) = client.thread(&opus);
    assert_eq!(row["state"], "running", "the turn was not held: {row}");
    let asked = router.looks() - before;
    assert!(asked >= 1, "pill-router was never asked again while the turn waited on Opus: {}", hub.log_tail());
    assert!(asked <= 10, "pill-router was asked {asked} times in 4 s: more often than the 1 s watch period");
    // pill-router serves Opus again: the turn runs, with its message.
    router.set(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", true)
    ]));
    let again = turn_of(&mut node, &opus_id, Duration::from_secs(15)).await;
    assert_eq!(again.message.text, "Count the files");
    run(&mut node, &opus_id, &again, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the turn's end", QUICK, || {
        let (row, _) = client.thread(&opus);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "run twice");
}

/// Review 1 P2-2 (b), Addendum #41973 end to end: an Opus turn of Claude
/// Code on pill-router stops at `503 no capacity for `claude-opus-5-5`
/// until <12 minutes on>: every tier is exhausted or ineligible`. It is
/// never held for blind tries: it fails at once, its room freed, and its
/// harness's watch takes it, waiting while pill-router says Opus is out.
/// Once pill-router serves Opus again, the watch resumes it with its
/// message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pill_routers_no_capacity_until_far_off_frees_the_room_and_the_watch_resumes_it() {
    let router = Router::start(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", false)
    ]))
    .await;
    let scratch = Scratch::new("limit-watch-no-capacity-until");
    let hub = HubProcess::start(
        &scratch.dir,
        &[
            ("PILL_HUB_RETRY_MS", "100"),
            ("PILL_HUB_RETRY_LEAST_MS", "50"),
            ("PILL_HUB_RETRY_TRIES", "6"),
            ("PILL_HUB_LIMIT_WATCH_MS", "1000"),
        ],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let opus = client.created(
        "thread.create",
        json!({ "title": "Opus", "harness": "claude-code", "model": "claude-opus-5-5" }),
    );
    let opus_id = thread_id(&opus);
    client.done("thread.send", json!({ "thread": opus, "text": "Count the files" }));
    let first = turn_of(&mut node, &opus_id, QUICK).await;
    let until = chrono::DateTime::from_timestamp_millis(chrono::Utc::now().timestamp_millis() + 12 * 60_000).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let error = format!(
        "API Error: 503 no capacity for `claude-opus-5-5` until {until}: every tier is exhausted or ineligible. This is a server-side issue, usually temporary \u{2014} try again in a moment. If it persists, check your inference gateway (127.0.0.1:61570)."
    );
    let began = Instant::now();
    run(&mut node, &opus_id, &first, 1, failed(&error)).await;
    // Failed at once: never held for the hub's tries.
    let row = wait("the turn failed at once", QUICK, || {
        let (row, _) = client.thread(&opus);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(began.elapsed() < Duration::from_secs(5), "held before it failed: {:?}", began.elapsed());
    // Its watch waits while Opus is out (no held try, no resume), asking
    // pill-router again.
    let before = router.looks();
    assert!(
        no_turn(&mut node, Duration::from_millis(3_000)).await,
        "run again onto a model pill-router cannot serve: {}",
        hub.log_tail()
    );
    assert!(router.looks() > before, "the watch never asked pill-router again while Opus was out");
    // pill-router serves Opus again: the watch resumes it, with its message.
    router.set(json!([
        claude_model("claude-fable-5-2", true),
        claude_model("claude-opus-5-5", true)
    ]));
    let resumed = turn_of(&mut node, &opus_id, Duration::from_secs(15)).await;
    assert_eq!(resumed.message.text, "Count the files");
    run(&mut node, &opus_id, &resumed, 3, ended(TurnOutcome::Completed)).await;
    let row = wait("the resumed turn's end", QUICK, || {
        let (row, _) = client.thread(&opus);
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    assert!(no_turn(&mut node, Duration::from_millis(2_000)).await, "resumed twice");
}

/// pill-router's untimed `no capacity` 503, word for word as the
/// incident's worker (itm_01MABR4W11NXQRZ6VB44594RPA) ended on it.
const NO_CAPACITY_UNTIMED: &str = "API Error: 503 no capacity for `claude-opus-5-5`: every tier is exhausted or ineligible. This is a server-side issue, usually temporary \u{2014} try again in a moment. If it persists, check your inference gateway (127.0.0.1:61570).";

/// Says to the hub what pill-router serves now, and waits for the hub to
/// have synced it.
fn router_serves(client: &mut Client, router: &Router, models: serde_json::Value) {
    let synced = |client: &mut Client| client.events().iter().filter(|event| event["kind"] == "workspace.pill_router_synced" && event["detail"]["ok"] == true).count();
    let before = synced(client);
    router.set(models);
    client.done("pill_router.sync", json!({}));
    wait("pill-router synced again", QUICK, || (synced(client) > before).then_some(()));
}

/// An item's row.
fn item_row(client: &mut Client, item: &str) -> serde_json::Value {
    let rows = client.get("rows", json!({ "kind": "item" }));
    rows.as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["id"] == item))
        .map(|row| row["row"].clone())
        .unwrap_or_else(|| panic!("no item {item}: {rows}"))
}

/// itm_01MABR4W11NXQRZ6VB44594RPA, the incident end to end: a claimed
/// Opus worker of Claude Code on pill-router ends on pill-router's untimed
/// `no capacity … every tier is exhausted or ineligible` 503. It is held,
/// never failed, and never run again into the dry pool; its claim stays
/// its own and live, never said stuck. Once pill-router serves Opus again
/// it runs with its own message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claimed_worker_on_pill_routers_untimed_no_capacity_is_held_and_runs_once_it_serves() {
    let router = Router::start(json!([claude_model("claude-fable-5-2", true), claude_model("claude-opus-5-5", false)])).await;
    let scratch = Scratch::new("limit-watch-no-capacity-untimed");
    let hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "600"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")],
    );
    let mut client = hub.client();
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Opus worker", "harness": "claude-code", "model": "claude-opus-5-5" }));
    let tid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Rebase the branch");
    let claimed = item_row(&mut client, &item)["claim"].clone();
    client.done("thread.send", json!({ "thread": worker, "text": "Rebase the branch" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed(NO_CAPACITY_UNTIMED)).await;
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "run again into the dry pool: {}", hub.log_tail());
    let (row, _) = client.thread(&worker);
    assert_eq!(row["state"], "running", "failed, not held: {row}");
    let held = item_row(&mut client, &item);
    assert_eq!((&held["claim"]["thread"], &held["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "its claim: {held}");
    assert!(held["stuck"].is_null(), "a held worker is not stuck: {held}");
    router_serves(&mut client, &router, json!([claude_model("claude-fable-5-2", true), claude_model("claude-opus-5-5", true)]));
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(again.message.text, "Rebase the branch");
    run(&mut node, &tid, &again, 3, ended(TurnOutcome::Completed)).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
    let after = item_row(&mut client, &item);
    assert_eq!((&after["claim"]["thread"], &after["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "its claim: {after}");
    assert!(after["stuck"].is_null(), "{after}");
}

/// The `item.stuck` events of `item` so far, and how often its project's
/// Hive was told of it as stuck.
fn stuck_and_told(client: &mut Client, item: &str) -> (usize, usize) {
    let events = client.events();
    let told = events_of(&events, "hive.told", item).iter().filter(|event| event["detail"]["why"].as_str().is_some_and(|why| why.starts_with("Stuck: "))).count();
    (events_of(&events, "item.stuck", item).len(), told)
}

/// A worker of `project`'s, in its Workhorse role, started by a Hive thread
/// of its own on what `on` says (`harness`, `model`). One a member starts is
/// the project's Hive itself, which is never told of what it said stuck.
/// The hub takes the Hive's seat (`PILL_HUB_DEMO_SEATS=1`).
fn hives_worker(hub: &HubProcess, client: &mut Client, project: &str, on: serde_json::Value) -> String {
    let hive = client.created("thread.create", json!({ "title": "Plan the work", "project": project, "harness": "a-harness" }));
    let key = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let mut hive_client = Client::connect(&hub.socket(), json!({ "kind": "seat", "thread": hive, "key": key.trim() }));
    let mut asked = json!({ "title": "Worker", "project": project });
    asked.as_object_mut().unwrap().extend(on.as_object().unwrap().clone());
    let worker = hive_client.created("thread.create", asked);
    let role = |client: &mut Client, thread: &str| client.thread(thread).0["role"].clone();
    assert_ne!(role(client, &worker), role(client, &hive), "the worker is no Hive thread");
    worker
}

/// With the hub stopped, moves the end of `thread`'s last turn `by` ms into
/// the past in its record: as if the hub had been away that long.
fn ended_earlier(hub: &HubProcess, thread: &str, by: i64) {
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    let moved = db
        .execute("UPDATE r_thread SET body = json_set(body, '$.last_turn.at', json_extract(body, '$.last_turn.at') - ?1) WHERE id = ?2 AND json_extract(body, '$.last_turn.at') IS NOT NULL", rusqlite::params![by, thread])
        .unwrap();
    assert_eq!(moved, 1, "its last turn's end moved");
}

/// Longer than a thread stopped at a limit is watched (`STOPPED_WATCH_MS`).
const PAST_ITS_WATCH: i64 = 25 * 60 * 60_000;

/// itm_01MABR4W11NXQRZ6VB44594RPA, past what the hub does of itself: the
/// claimed worker's turn on pill-router's untimed `no capacity` 503 is
/// held, then failed and watched; each time pill-router serves Opus again
/// the watch resumes it, and each resume stops on the same 503 without
/// getting through. Past its automatic resumes it is left for a person:
/// its item is said stuck, as its own claim's, with why, its claim kept,
/// and its project's Hive is told at once. Nothing runs it again by itself.
///
/// Review 1 P2: another thread sends it on (as the incident's coordinator
/// did), and it stops on the same 503 again, on the same claim epoch: said
/// stuck again, its Hive told again, once for each turn that stops. A hub restarted once that stop is past
/// its window finds it said already, and says nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claimed_worker_left_for_a_person_on_no_capacity_has_its_item_said_stuck_each_time() {
    let dry = || json!([claude_model("claude-fable-5-2", true), claude_model("claude-opus-5-5", false)]);
    let serves = || json!([claude_model("claude-fable-5-2", true), claude_model("claude-opus-5-5", true)]);
    let router = Router::start(dry()).await;
    let scratch = Scratch::new("limit-watch-let-go-stuck");
    let mut hub = HubProcess::start(
        &scratch.dir,
        &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_DEMO_SEATS", "1")],
    );
    let mut client = hub.client();
    client.harness("a-harness");
    claude_code_on_pill_router(&mut client, &router);
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let worker = hives_worker(&hub, &mut client, &project, json!({ "harness": "claude-code", "model": "claude-opus-5-5" }));
    let coordinator = client.created("thread.create", json!({ "title": "Coordinator", "project": project, "harness": "a-harness" }));
    let (tid, coordinator_id) = (thread_id(&worker), thread_id(&coordinator));
    let item = claimed_by(&mut client, &worker, "Rebase the branch");
    let claimed = item_row(&mut client, &item)["claim"].clone();
    client.done("thread.send", json!({ "thread": worker, "text": "Rebase the branch" }));
    let mut turn = turn_of(&mut node, &tid, QUICK).await;
    let mut seq = 1;
    // Three automatic resumes (`MOST_AUTO_RESUMES`), each stopped again.
    for resume in 0..3 {
        run(&mut node, &tid, &turn, seq, failed(NO_CAPACITY_UNTIMED)).await;
        seq += 2;
        let row = at_rest(&mut client, &worker);
        assert_eq!(row["last_turn"]["how"], "failed", "resume {resume}: {row}");
        assert_eq!(stuck_and_told(&mut client, &item), (0, 0), "resume {resume}: watched, not stuck");
        router_serves(&mut client, &router, serves());
        turn = turn_of(&mut node, &tid, QUICK).await;
        router_serves(&mut client, &router, dry());
    }
    run(&mut node, &tid, &turn, seq, failed(NO_CAPACITY_UNTIMED)).await;
    seq += 2;
    wait("its item said stuck, its Hive told", QUICK, || (stuck_and_told(&mut client, &item) == (1, 1)).then_some(()));
    let stuck = item_row(&mut client, &item);
    assert_eq!(stuck["stuck"]["reason"], "Worker stopped at a usage or capacity limit on claude-opus-5-5 after 3 automatic resumes; claim still held", "{stuck}");
    assert_eq!(stuck["stuck"]["by"]["thread"], worker.as_str(), "said as its own claim's: {stuck}");
    assert_eq!((&stuck["claim"]["thread"], &stuck["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "its claim kept: {stuck}");
    assert_eq!(stuck["state"], "open", "{stuck}");
    // Left for a person: pill-router serving Opus again runs nothing.
    router_serves(&mut client, &router, serves());
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;
    router_serves(&mut client, &router, dry());

    // Another thread sends it on, in a turn of its own.
    client.done("thread.send", json!({ "thread": coordinator, "text": "Get the branch rebased" }));
    let asked = turn_of(&mut node, &coordinator_id, QUICK).await;
    node.applied(&asked.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&coordinator_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &coordinator_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-1".into(), thread: coordinator_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": "Try again" }), at: now_ms() })).await;
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(again.message.text, "Rebase the branch", "what it never read goes first");
    assert_eq!(stuck_and_told(&mut client, &item), (1, 1), "sent on, not stuck again yet");
    run(&mut node, &tid, &again, seq, failed(NO_CAPACITY_UNTIMED)).await;
    seq += 2;
    wait("its item said stuck again, its Hive told again", QUICK, || (stuck_and_told(&mut client, &item) == (2, 2)).then_some(()));
    let stuck = item_row(&mut client, &item);
    assert_eq!((&stuck["claim"]["thread"], &stuck["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "on the same claim epoch: {stuck}");
    // Put back once already, that message is let go, and the one behind it
    // runs in a turn of its own: another stop, said stuck once more.
    let behind = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(behind.message.text, "Try again");
    run(&mut node, &tid, &behind, seq, failed(NO_CAPACITY_UNTIMED)).await;
    wait("its item said stuck for that stop too", QUICK, || (stuck_and_told(&mut client, &item) == (3, 3)).then_some(()));

    // The message put back is taken out of its queue (left there, the
    // restart would run it), and the hub is away until that stop is past
    // its window: let go again as expired, another reason for the same
    // stop, said already.
    at_rest(&mut client, &worker);
    let head = queue_head(&mut client, &worker);
    client.done("thread.queued_cancel", json!({ "thread": worker, "message": head["id"] }));
    assert!(queue_head(&mut client, &worker).is_null(), "nothing left to run: {}", client.thread(&worker).0);
    drop(node);
    hub.stop();
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    wait("the same stop found said already", QUICK, || hub.log_text().contains(&format!("thread {worker}'s item {item} was said to be stuck for this stop already")).then_some(()));
    assert_eq!(stuck_and_told(&mut client, &item), (3, 3), "the same stop is said once");
    assert!(!hub.log_text().contains("was not said to be stuck"), "no refusal said: {}", hub.log_tail());
}

/// Review 1 M1: a claimed worker stopped at a limit whose watch runs out
/// while the hub is away is never watched again, and its item is said stuck
/// as the hub starts, its claim kept and its Hive told; a hub started once
/// more says nothing again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claimed_workers_stop_past_its_watch_at_a_restart_is_said_stuck_once() {
    let scratch = Scratch::new("limit-watch-restart-expired");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_DEMO_SEATS", "1")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let worker = hives_worker(&hub, &mut client, &project, json!({ "harness": "a-harness" }));
    let item = claimed_by(&mut client, &worker, "Count the files");
    let claimed = item_row(&mut client, &item)["claim"].clone();
    stopped_after_writing(&mut client, &mut node, &worker, "50 minutes").await;
    assert_eq!(stuck_and_told(&mut client, &item), (0, 0), "watched, not stuck");
    drop(node);
    hub.stop();
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    wait("its item said stuck, its Hive told", QUICK, || (stuck_and_told(&mut client, &item) == (1, 1)).then_some(()));
    let stuck = item_row(&mut client, &item);
    assert_eq!(stuck["stuck"]["reason"], "Worker stopped at a usage or capacity limit for longer than the hub waits; claim still held", "{stuck}");
    assert_eq!((&stuck["claim"]["thread"], &stuck["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "its claim kept: {stuck}");
    // Started once more: the same stop, said already.
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    wait("the same stop found said already", QUICK, || hub.log_text().contains(&format!("thread {worker}'s item {item} was said to be stuck for this stop already")).then_some(()));
    assert_eq!(stuck_and_told(&mut client, &item), (1, 1), "said once");
}

/// Review 2 m1: a claimed worker stopped at a limit before its harness read
/// its message, whose watch runs out while the hub is away. The message put
/// back runs once its node is back, so its item is never said stuck, nor its
/// Hive told, and its claim is kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_claimed_workers_stop_past_its_watch_at_a_restart_runs_its_put_back_message_never_said_stuck() {
    let scratch = Scratch::new("limit-watch-restart-expired-queued");
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_DEMO_SEATS", "1")];
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let worker = hives_worker(&hub, &mut client, &project, json!({ "harness": "a-harness" }));
    let tid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files");
    let claimed = item_row(&mut client, &item)["claim"].clone();
    // Its limit resets past what a turn is held for: failed at once, and
    // only the restart runs it again within this test.
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed("Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 50 minutes.")).await;
    let row = at_rest(&mut client, &worker);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    let head = queue_head(&mut client, &worker);
    assert!(head["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "its message put back: {head}");
    assert_eq!(stuck_and_told(&mut client, &item), (0, 0), "watched, not stuck");
    drop(node);
    hub.stop();
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(again.message.text, "Count the files");
    assert_eq!(stuck_and_told(&mut client, &item), (0, 0), "run, not said stuck: {}", hub.log_tail());
    run(&mut node, &tid, &again, 3, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &worker);
    let after = item_row(&mut client, &item);
    assert!(after["stuck"].is_null(), "{after}");
    assert_eq!((&after["claim"]["thread"], &after["claim"]["epoch"]), (&claimed["thread"], &claimed["epoch"]), "its claim kept: {after}");
    assert_eq!(stuck_and_told(&mut client, &item), (0, 0), "never said stuck");
}

/// A peer of `worker` in `project`, in a turn of its own left running, sends
/// it `text`: nobody's words but an agent's. The peer.
async fn a_peer_sends(client: &mut Client, node: &mut StandIn, project: &str, worker: &str, text: &str) -> ThreadId {
    let peer = client.created("thread.create", json!({ "title": "Peer", "project": project, "harness": "a-harness" }));
    let peer_id = thread_id(&peer);
    client.done("thread.send", json!({ "thread": peer, "text": "Hand the links over" }));
    let turn = turn_of(node, &peer_id, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&peer_id, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &peer_id, 1)).await;
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: format!("c-{peer}"), thread: peer_id.clone(), tool: "thread_send".into(), arguments: json!({ "thread": worker, "text": text }), at: now_ms() })).await;
    peer_id
}

/// `item` closed, or its claim taken back, by the owner.
fn settled(client: &mut Client, item: &str, closed: bool) {
    match closed {
        true => client.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Done elsewhere." } })),
        false => client.done("item.release", json!({ "item": item })),
    };
}

/// With the hub stopped, closes `item`, claimed by `thread`, in its record,
/// its thread's queue left as it was: as a hub that settled nothing of a
/// worker its watch had let go of left it.
fn closed_behind_the_hub(hub: &HubProcess, item: &str, thread: &str) {
    let past = json!([{ "thread": thread, "ended_how": "finished", "ended_at": now_ms() }]);
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    let changed = db
        .execute("UPDATE r_item SET state = 'closed', claim_thread = NULL, body = json_set(json_remove(body, '$.claim'), '$.state', 'closed', '$.past_claims', json(?1)) WHERE id = ?2", rusqlite::params![past.to_string(), item])
        .unwrap();
    assert_eq!(changed, 1, "{item}");
}

/// itm_01MAGP1J07F5ZHX54BNB7FRZY4: a worker's turn stops at a limit before
/// its harness reads a peer's message, put back in its queue. Its item is
/// settled meanwhile (`closed`, or its claim taken back), and the hub is
/// away until its watch has run out. The restart never runs that message
/// beside whoever has the item now: it stays queued, refused, through its
/// node coming back and a harness added.
async fn an_expired_settled_stop_never_runs_after_a_restart(name: &str, closed: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the links");
    a_peer_sends(&mut client, &mut node, &project, &worker, "Count the links").await;
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed(&quota("50 minutes"))).await;
    let row = at_rest(&mut client, &worker);
    assert!(row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "put back: {row}");
    settled(&mut client, &item, closed);
    drop(node);
    hub.stop();
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;
    client.harness("b-harness");
    no_turn_of(&mut node, &tid, Duration::from_millis(2_500)).await;
    assert!(hub.log_text().contains(&format!("thread {worker} is not watched again after the restart: every claim it held settled")), "{}", hub.log_tail());
    assert_eq!(queue_head(&mut client, &worker)["text"], "Count the links", "refused, never deleted: {}", client.thread(&worker).0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_stop_whose_item_closed_never_runs_its_put_back_message_after_a_restart() {
    an_expired_settled_stop_never_runs_after_a_restart("limit-watch-expired-closed", true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_stop_whose_claim_was_taken_back_never_runs_its_put_back_message_after_a_restart() {
    an_expired_settled_stop_never_runs_after_a_restart("limit-watch-expired-released", false).await;
}

/// The same for the hub's own run-again prompt, left queued by a hub that
/// settled nothing as the item closed: it leaves the queue for good.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_stop_whose_item_closed_drops_its_run_again_prompt_after_a_restart() {
    let scratch = Scratch::new("limit-watch-expired-closed-prompt");
    let mut hub = HubProcess::start(&scratch.dir, HELD_ONCE);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let item = claimed_by(&mut client, &worker, "Count the files");
    stopped_with_a_prompt_unread(&mut client, &mut node, &worker).await;
    drop(client);
    drop(node);
    hub.stop();
    closed_behind_the_hub(&hub, &item, &worker);
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a settled worker ran after a restart");
    assert!(queue_head(&mut client, &worker).is_null(), "{}", client.thread(&worker).0);
}

/// A person's words are run whatever became of the claim: a member's message
/// put back by the same stop, its item closed and its watch run out, runs
/// once the hub is started again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_expired_stop_whose_item_closed_still_runs_a_persons_message_after_a_restart() {
    let scratch = Scratch::new("limit-watch-expired-closed-person");
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "a-harness" }));
    let tid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the files");
    client.done("thread.send", json!({ "thread": worker, "text": "Count the files" }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    run(&mut node, &tid, &first, 1, failed(&quota("50 minutes"))).await;
    at_rest(&mut client, &worker);
    settled(&mut client, &item, true);
    drop(node);
    hub.stop();
    ended_earlier(&hub, &worker, PAST_ITS_WATCH);
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(again.message.text, "Count the files");
    run(&mut node, &tid, &again, 3, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &worker);
}

/// `worker`, sent [`a_peer_sends`]'s "Count the links", stops at a limit
/// before reading it on its first run and on each of its three automatic
/// resumes: no watch waits on it any more, and its `item` is said stuck.
/// That message, put back at the head of its queue.
async fn resumes_spent(client: &mut Client, node: &mut StandIn, worker: &str, item: &str) -> serde_json::Value {
    let tid = thread_id(worker);
    for n in 0..4 {
        let turn = turn_of(node, &tid, Duration::from_secs(30)).await;
        assert_eq!(turn.message.text, "Count the links", "run {n}");
        run(node, &tid, &turn, 1 + 2 * n, failed(&quota("2 seconds"))).await;
    }
    wait("its item said stuck", QUICK, || (!item_row(client, item)["stuck"].is_null()).then_some(()));
    let head = queue_head(client, worker);
    assert!(head["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "put back: {head}");
    head
}

/// The same settled while the hub is up: a worker's automatic resumes are
/// spent, so no watch waits on it and its item is said stuck, a peer's
/// message put back in its queue. Its item is settled then. Nothing that
/// lifts a refusal runs that message: a harness added, its node back, nor a
/// line of the hub's own (its board watch) queued behind it. A peer's new
/// message does, the one put back first.
async fn a_let_go_worker_whose_item_settled_never_runs_by_itself(name: &str, closed: bool) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD_SEATS);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let worker = client.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&worker);
    let item = claimed_by(&mut client, &worker, "Count the links");
    let peer = a_peer_sends(&mut client, &mut node, &project, &worker, "Count the links").await;
    let head = resumes_spent(&mut client, &mut node, &worker, &item).await;
    settled(&mut client, &item, closed);
    wait("its message settled", QUICK, || hub.log_text().contains(&format!("thread {worker}'s failed message no longer runs by itself")).then_some(()));

    client.harness("b-harness");
    no_turn_of(&mut node, &tid, Duration::from_millis(2_500)).await;
    drop(node);
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;
    let local = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let seat = |thread: &str| Client::connect(&hub.socket(), json!({ "kind": "seat", "thread": thread, "key": local.trim() }));
    seat(&worker).done("board.watch", json!({ "scope": "dev/" }));
    seat(peer.as_str()).done("board.post", json!({ "channel": "dev/hub", "body": "The links moved" }));
    let row = wait("its watch's line queued behind it", QUICK, || {
        let (row, _) = client.thread(&worker);
        (row["queued"].as_array().map_or(0, Vec::len) == 2).then_some(row)
    });
    assert_eq!(row["queued"][0]["id"], head["id"], "{row}");
    no_turn_of(&mut node, &tid, Duration::from_millis(2_500)).await;

    // Someone's message lets go of it.
    a_peer_sends(&mut client, &mut node, &project, &worker, "Count them again").await;
    let sent_on = turn_of(&mut node, &tid, QUICK).await;
    assert_eq!(sent_on.message.text, "Count the links", "what it never read goes first");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_let_go_worker_whose_item_closed_never_runs_its_put_back_message_by_itself() {
    a_let_go_worker_whose_item_settled_never_runs_by_itself("limit-watch-let-go-closed", true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_let_go_worker_whose_claim_was_taken_back_never_runs_its_put_back_message_by_itself() {
    a_let_go_worker_whose_item_settled_never_runs_by_itself("limit-watch-let-go-released", false).await;
}

/// A hub, its node, and a project's worker claiming an item, sent "Count
/// the links" by a peer whose own turn runs on.
struct Counting {
    hub: HubProcess,
    client: Client,
    node: StandIn,
    node_id: String,
    key: String,
    project: String,
    worker: String,
    tid: ThreadId,
    item: String,
    peer: ThreadId,
    /// Last: the hub stops before its folder goes.
    _scratch: Scratch,
}

impl Counting {
    async fn start(name: &str) -> Counting {
        let scratch = Scratch::new(name);
        let hub = HubProcess::start(&scratch.dir, NEVER_HELD_SEATS);
        let mut client = hub.client();
        client.harness("a-harness");
        // Room for the peer's turn and one more.
        client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 2, "when_full": { "then": "queue" } }));
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let project = client.created("project.create", json!({ "name": "Links" }));
        let worker = client.created("thread.create", json!({ "title": "Worker", "project": project, "harness": "a-harness" }));
        let item = claimed_by(&mut client, &worker, "Count the links");
        let peer = a_peer_sends(&mut client, &mut node, &project, &worker, "Count the links").await;
        let tid = thread_id(&worker);
        Counting { hub, client, node, node_id, key, project, worker, tid, item, peer, _scratch: scratch }
    }

    /// Its turn `turn` stops at a far-off limit, "Count the links" unread
    /// and put back.
    async fn stops(&mut self, turn: &StartTurn) {
        assert_eq!(turn.message.text, "Count the links");
        run(&mut self.node, &self.tid, turn, 1, failed(&quota("50 minutes"))).await;
        let row = at_rest(&mut self.client, &self.worker);
        assert!(row["queued"][0]["id"].as_str().is_some_and(|id| id.starts_with("failed-")), "put back: {row}");
    }

    /// Its watch lets it go, its claim settled.
    fn let_go(&self) {
        let said = format!("thread {} no longer waits on a-harness's usage limit: its item's claim was settled or taken back", self.worker);
        wait("its watch let it go", QUICK, || self.hub.log_text().contains(&said).then_some(()));
    }

    /// What waits in its queue once `n` messages do.
    fn queue_of(&mut self, n: usize) -> Vec<serde_json::Value> {
        wait("its queue", QUICK, || self.client.thread(&self.worker).0["queued"].as_array().filter(|queued| queued.len() == n).cloned())
    }

    async fn turn(&mut self) -> StartTurn {
        turn_of(&mut self.node, &self.tid, QUICK).await
    }

    async fn never_runs(&mut self) {
        no_turn_of(&mut self.node, &self.tid, Duration::from_millis(2_500)).await;
    }

    /// The hub away until its stop is past its watch, and started again.
    async fn restarted_past_its_watch(&mut self) {
        self.hub.stop();
        ended_earlier(&self.hub, &self.worker, PAST_ITS_WATCH);
        self.hub.start_again();
        self.client = self.hub.client();
        self.node = StandIn::welcomed(&self.hub.address(), &self.node_id, &self.key).await.0;
    }
}

/// #65385 P2-1: another thread's ask answered, a line of the hub's for a
/// fenced worker at the same revision (its wake on that answer) lets go of
/// nothing: its failed message stays held, the line behind it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_threads_answer_never_lets_go_of_a_fenced_workers_message() {
    let mut w = Counting::start("limit-watch-answer-other").await;
    let turn = w.turn().await;
    w.stops(&turn).await;
    let asker = w.client.created("thread.create", json!({ "title": "Asker", "project": w.project, "harness": "a-harness" }));
    let ask = asks(&mut w.client, &asker, "Which branch stays?", false);
    w.client.done("wake.set", json!({ "target": { "kind": "thread", "thread": w.worker }, "event": format!("ask.answered:{ask}") }));
    settled(&mut w.client, &w.item, false);
    w.let_go();
    answers(&mut w.client, &ask);
    let queued = w.queue_of(2);
    let events = w.client.events();
    let (answered, woken) = (events_of(&events, "ask.answered", &ask), events_of(&events, "thread.message_queued", &w.worker));
    assert_eq!(answered[0]["rev"], woken.last().expect("its wake queued")["rev"], "in one revision");
    assert_eq!(queued[0]["text"], "Count the links", "{queued:?}");
    w.never_runs().await;
}

/// #65400 P2-1: a fenced worker's own ask answered, the answer joining the
/// line that told it its claim was taken (no event of its own): its fence
/// goes, and it runs, what it never read first, the answer after it. The
/// answer is a no: one that approves carries the member's direct word, so it
/// is told in a message of its own, never joined into the hub's line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_joining_a_waiting_line_lets_go_of_its_askers_message() {
    let mut w = Counting::start("limit-watch-answer-joined").await;
    let turn = w.turn().await;
    let part = json!({ "id": "drop", "kind": "approve", "action": "Drop the old branch", "does": "Deletes it.", "where": "The repository", "undo": "Push it again." });
    let raised = w.client.done("ask.raise", json!({ "thread": w.worker, "title": "Drop the old branch?", "blocking": true, "parts": [part] }));
    let ask = raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned();
    w.stops(&turn).await;
    w.client.done("item.hold", json!({ "item": w.item, "holder": { "kind": "agent" }, "note": "Placed again", "auto_dispatch": false }));
    // The line telling it so, the owner's doing, let its watch go first.
    wait("its message settled", QUICK, || w.hub.log_text().contains(&format!("thread {}'s failed message no longer runs by itself", w.worker)).then_some(()));
    let queued = w.queue_of(2);
    assert!(queued[1]["text"].as_str().is_some_and(|text| text.contains("Claim revoked")), "{queued:?}");
    w.never_runs().await;
    let told = |events: &[serde_json::Value], worker: &str| events_of(events, "thread.message_queued", worker).len();
    let before = told(&w.client.events(), &w.worker);
    w.client.done("ask.answer", json!({ "ask": ask, "part": "drop", "value": { "kind": "no" }, "through": "the app" }));
    let again = w.turn().await;
    assert_eq!(again.message.text, "Count the links", "what it never read goes first");
    assert_eq!(told(&w.client.events(), &w.worker), before, "the answer joined the line that waited");
    run(&mut w.node, &w.tid, &again, 3, ended(TurnOutcome::Completed)).await;
    let next = w.turn().await;
    assert!(next.message.text.contains("Claim revoked") && next.message.text.contains("Drop the old branch: no"), "{:?}", next.message.text);
}

/// #65400 P2-1: a fenced worker told an answer to its own ask, another ask
/// of its still blocking it as the hub restarts: the restart never fences it
/// again, so it runs once nothing blocks it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_never_fences_a_worker_told_its_answer_before_it_ran() {
    let mut w = Counting::start("limit-watch-answer-restart").await;
    let turn = w.turn().await;
    let (ask, other) = (asks(&mut w.client, &w.worker, "Which branch stays?", true), asks(&mut w.client, &w.worker, "Which tag stays?", true));
    w.stops(&turn).await;
    settled(&mut w.client, &w.item, false);
    w.let_go();
    answers(&mut w.client, &ask);
    let queued = w.queue_of(2);
    assert!(queued[1]["text"].as_str().is_some_and(|text| text.contains(ANSWER)), "{queued:?}");
    w.never_runs().await;
    w.restarted_past_its_watch().await;
    w.never_runs().await;
    assert!(!w.hub.log_text().contains(&format!("thread {} is not watched again after the restart", w.worker)), "{}", w.hub.log_tail());
    w.client.done("ask.withdraw", json!({ "ask": other }));
    assert_eq!(w.turn().await.message.text, "Count the links");
}

/// #65400 P2-1: a worker its watch let go of, told an answer to its own ask
/// and waiting for room with it as its item's claim ends: it keeps its place
/// and runs once there is room.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answered_worker_waiting_for_room_is_never_fenced_as_its_claim_ends() {
    let mut w = Counting::start("limit-watch-answer-room").await;
    resumes_spent(&mut w.client, &mut w.node, &w.worker, &w.item).await;
    let ask = asks(&mut w.client, &w.worker, "Which branch stays?", false);
    let holder = room_held(&mut w.client, &mut w.node).await;
    answers(&mut w.client, &ask);
    wait("it waits for room", QUICK, || (w.client.thread(&w.worker).0["state"] == "queued").then_some(()));
    settled(&mut w.client, &w.item, false);
    w.never_runs().await;
    let (row, _) = w.client.thread(&w.worker);
    assert_eq!(row["state"], "queued", "its place given up: {row}");
    let handed = room_freed(&mut w.node, &holder).await;
    let turn = match handed.into_iter().find(|turn| turn.thread == w.tid) {
        Some(turn) => turn,
        None => w.turn().await,
    };
    assert_eq!(turn.message.text, "Count the links");
}

/// #65400 P2-2: a peer's message sent while the worker's turn ran waits
/// behind the one that turn never read, as its item settles. It lets go of
/// that one as a message sent later would, at once and after a restart
/// alike: the worker runs both, in order, never left with either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_peers_message_already_behind_a_fenced_workers_lets_go_of_it() {
    for restart in [false, true] {
        let mut w = Counting::start(if restart { "limit-watch-behind-restart" } else { "limit-watch-behind" }).await;
        let turn = w.turn().await;
        let local = std::fs::read_to_string(w.hub.data.join("local.key")).expect("the hub's local key");
        let mut seat = Client::connect(&w.hub.socket(), json!({ "kind": "seat", "thread": w.peer, "key": local.trim() }));
        seat.done("thread.send", json!({ "thread": w.worker, "text": "Count them again" }));
        w.stops(&turn).await;
        let queued = w.queue_of(2);
        assert_eq!(queued[1]["text"], "Count them again", "{queued:?}");
        w.never_runs().await;
        if restart {
            w.hub.stop();
            closed_behind_the_hub(&w.hub, &w.item, &w.worker);
            w.hub.start_again();
            w.client = w.hub.client();
            w.node = StandIn::welcomed(&w.hub.address(), &w.node_id, &w.key).await.0;
        } else {
            settled(&mut w.client, &w.item, true);
        }
        let first = w.turn().await;
        assert_eq!(first.message.text, "Count the links", "restart: {restart}");
        run(&mut w.node, &w.tid, &first, 3, ended(TurnOutcome::Completed)).await;
        assert_eq!(w.turn().await.message.text, "Count them again", "restart: {restart}");
    }
}

/// #65400 Minor 1: a question a fenced worker put to a peer comes back with
/// no answer as the peer's turn ends. Nobody wrote to the worker: its failed
/// message stays held, a restart included.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_come_back_unanswered_never_lets_go_of_a_fenced_workers_message() {
    let mut w = Counting::start("limit-watch-unanswered").await;
    let turn = w.turn().await;
    w.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "q-1".into(), thread: w.tid.clone(), tool: "thread_ask_peer".into(), arguments: json!({ "thread": w.peer, "text": "Which links?" }), at: now_ms() })).await;
    let result = w.node.until("the question put", |frame| match frame {
        HubFrame::ToolResult(result) if result.call == "q-1" => Some(result.clone()),
        _ => None,
    });
    let result = result.await;
    assert_eq!(result.error, None, "{result:?}");
    w.stops(&turn).await;
    settled(&mut w.client, &w.item, false);
    w.let_go();
    let peer = w.peer.clone();
    w.node.send(&NodeFrame::Entry(mark_piece(&peer, 2, ended(TurnOutcome::Completed)))).await;
    let queued = w.queue_of(2);
    assert!(queued[1]["text"].as_str().is_some_and(|text| text.contains("No answer from")), "{queued:?}");
    w.never_runs().await;
    w.restarted_past_its_watch().await;
    w.never_runs().await;
    assert_eq!(w.queue_of(2)[0]["text"], "Count the links");
}

/// The hub of the hidden-thread tests: a limit that names its reset always
/// ends past what a turn may be held for, so its first stop fails for good,
/// as one resetting days away does.
const NEVER_HELD: &[(&str, &str)] = &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_FOR_MS", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
/// As [`NEVER_HELD`], each turn held once.
const HELD_ONCE: &[(&str, &str)] = &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
const CARRY_ON: &str = "Carry on from where it stopped";
const ASKED: &str = "Watch the merge";

fn quota(reset: &str) -> String {
    format!("Usage Limit Reached. You have reached your current quota for this period. Your limit will reset in {reset}.")
}

/// [`failed`], its harness having written the prompt into its session.
fn failed_persisted(error: &str) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.into()), how: Some(TurnEnd::Failed), grant: None, prompt_persisted: true, turn_id: None }
}

/// Makes `thread` one the hub opened hidden, behind the hub's back: for
/// `item` alone, or a project's check-in where none is given.
fn hidden(hub: &HubProcess, thread: &str, item: Option<&str>) {
    let mut origin = json!({ "kind": "hub", "why": pill_proto::HIVE_CHECK_IN, "hidden": true });
    if let Some(item) = item {
        origin["scope"] = json!({ "kind": "item", "item": item });
    }
    let db = rusqlite::Connection::open(hub.data.join("record.db")).unwrap();
    db.busy_timeout(Duration::from_secs(10)).unwrap();
    let changed = db.execute("UPDATE r_thread SET body = json_set(body, '$.origin', json(?1)) WHERE id = ?2", rusqlite::params![origin.to_string(), thread]).unwrap();
    assert_eq!(changed, 1, "{thread}");
}

/// A hidden thread the hub opened for one item of its own.
fn hidden_for_an_item(hub: &HubProcess, client: &mut Client, title: &str) -> String {
    hidden_for_an_item_on(hub, client, title, "a-harness")
}

/// [`hidden_for_an_item`], on `harness`.
fn hidden_for_an_item_on(hub: &HubProcess, client: &mut Client, title: &str, harness: &str) -> String {
    let thread = client.created("thread.create", json!({ "title": title, "harness": harness }));
    let item = client.done("item.file", json!({ "thread": thread, "title": title }))["output"]["item"].as_str().expect("the item's id").to_owned();
    hidden(hub, &thread, Some(&item));
    let (row, _) = client.thread(&thread);
    assert_eq!((&row["origin"]["hidden"], &row["origin"]["scope"]["item"]), (&json!(true), &json!(item)), "{row}");
    thread
}

/// Sends `thread` [`ASKED`]; its first run ends with `end`, its harness
/// writing nothing. Its row once at rest.
async fn asked_and_stopped(client: &mut Client, node: &mut StandIn, thread: &str, end: TurnMark) -> serde_json::Value {
    let tid = thread_id(thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let turn = turn_of(node, &tid, QUICK).await;
    assert!(turn.message.text.contains(ASKED), "{:?}", turn.message.text);
    run(node, &tid, &turn, 1, end).await;
    let row = at_rest(client, thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    row
}

fn nothing_queued(row: &serde_json::Value) -> bool {
    row["queued"].as_array().is_none_or(|queued| queued.is_empty())
}

/// `thread` is resumed told to carry on, never handed its message again,
/// and gets through from `seq`; it is not resumed twice.
async fn carries_on(client: &mut Client, node: &mut StandIn, thread: &str, seq: u64) {
    let tid = thread_id(thread);
    let resumed = turn_of(node, &tid, Duration::from_secs(20)).await;
    assert!(resumed.message.text.contains(CARRY_ON), "{:?}", resumed.message.text);
    assert!(!resumed.message.text.contains(ASKED), "handed its message again: {:?}", resumed.message.text);
    run(node, &tid, &resumed, seq, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(client, thread);
    no_turn_of(node, &tid, Duration::from_millis(2_500)).await;
}

/// itm_01MAG031HF4XY3K27GAB746PYN: a hidden thread the hub opened for an
/// item stops at a usage limit, its harness having written the prompt into
/// its session and nothing else: nothing is put back in its queue, and it
/// is resumed once the limit is over, told to carry on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_whose_prompt_was_persisted_is_resumed_after_a_limit() {
    let scratch = Scratch::new("limit-watch-hidden-persisted");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let row = asked_and_stopped(&mut client, &mut node, &thread, failed_persisted(&quota("2 seconds"))).await;
    assert!(nothing_queued(&row), "its session has the message: {row}");
    carries_on(&mut client, &mut node, &thread, 3).await;
}

/// The same for one stopped mid-turn, its harness having written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_that_wrote_is_resumed_after_a_limit() {
    let scratch = Scratch::new("limit-watch-hidden-wrote");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let turn = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Looking at the merge now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(&quota("2 seconds"))))).await;
    node.until("the end, acknowledged", |frame| acked(frame, &tid, 3)).await;
    let row = at_rest(&mut client, &thread);
    assert!(nothing_queued(&row), "{row}");
    carries_on(&mut client, &mut node, &thread, 4).await;
}

/// One that wrote, was held at the limit and told to carry on, and stopped
/// at it again before writing anything more: its last run shows nothing,
/// but its session holds the turn's work, and it is resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_whose_run_again_wrote_nothing_is_resumed_after_a_limit() {
    let scratch = Scratch::new("limit-watch-hidden-again");
    let hub = HubProcess::start(&scratch.dir, HELD_ONCE);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let turn = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Looking at the merge now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed("429 Too Many Requests")))).await;
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert!(again.message.text.contains(CARRY_ON), "{:?}", again.message.text);
    run(&mut node, &tid, &again, 4, failed(&quota("2 seconds"))).await;
    let row = at_rest(&mut client, &thread);
    assert!(nothing_queued(&row), "{row}");
    carries_on(&mut client, &mut node, &thread, 6).await;
}

/// Never told to carry on blind: a hidden thread whose harness never read
/// its message (put back, `failed-`), that message taken off its queue
/// while it waits, is let go. So is one held once first, its run again
/// (`again-`) having carried that unread message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_whose_unread_message_was_taken_off_is_never_resumed() {
    for (name, env) in [("limit-watch-hidden-stripped", NEVER_HELD), ("limit-watch-hidden-stripped-held", HELD_ONCE)] {
        let scratch = Scratch::new(name);
        let hub = HubProcess::start(&scratch.dir, env);
        let mut client = hub.client();
        client.harness("a-harness");
        let (node_id, key) = hub.pair("the laptop");
        let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
        let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
        let tid = thread_id(&thread);
        client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
        let mut turn = turn_of(&mut node, &tid, QUICK).await;
        let mut seq = 1;
        if env == HELD_ONCE {
            run(&mut node, &tid, &turn, seq, failed("429 Too Many Requests")).await;
            seq += 2;
            turn = turn_of(&mut node, &tid, QUICK).await;
            assert!(turn.message.text.contains(ASKED), "run again with its message: {:?}", turn.message.text);
        }
        run(&mut node, &tid, &turn, seq, failed(&quota("3 seconds"))).await;
        let row = at_rest(&mut client, &thread);
        let head = row["queued"][0]["id"].as_str().unwrap_or_default().to_owned();
        assert!(head.starts_with("failed-"), "{name}: put back: {row}");
        client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
        no_turn_of(&mut node, &tid, Duration::from_millis(7_000)).await;
        assert!(hub.log_text().contains("hidden check-in has nothing queued to resume"), "{name}: {}", hub.log_tail());
        assert!(nothing_queued(&client.thread(&thread).0), "{name}");
    }
}

/// A project's check-in a newer one stands in for is let go, though its
/// session has its prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_superseded_check_in_whose_prompt_was_persisted_is_never_resumed() {
    let scratch = Scratch::new("limit-watch-hidden-superseded");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let project = client.created("project.create", json!({ "name": "Links" }));
    let older = client.created("thread.create", json!({ "title": "Check-in", "project": project, "harness": "a-harness" }));
    hidden(&hub, &older, None);
    let row = asked_and_stopped(&mut client, &mut node, &older, failed_persisted(&quota("4 seconds"))).await;
    assert!(nothing_queued(&row), "{row}");
    let newer = client.created("thread.create", json!({ "title": "Check-in", "project": project, "harness": "a-harness" }));
    hidden(&hub, &newer, None);
    no_turn_of(&mut node, &thread_id(&older), Duration::from_millis(8_000)).await;
    assert!(hub.log_text().contains("a newer check-in stands in for it"), "{}", hub.log_tail());
}

/// A hub restarted while hidden threads wait on a limit watches again the
/// one whose session has its prompt, and resumes it told to carry on; one
/// whose unread message was taken off its queue is neither watched again
/// nor resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_hidden_thread_with_its_prompt_persisted_alone() {
    let scratch = Scratch::new("limit-watch-hidden-restart");
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let persisted = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let stripped = hidden_for_an_item(&hub, &mut client, "Coordinate the docs");
    let row = asked_and_stopped(&mut client, &mut node, &stripped, failed(&quota("8 seconds"))).await;
    let head = row["queued"][0]["id"].as_str().expect("put back").to_owned();
    client.done("thread.queued_cancel", json!({ "thread": stripped, "message": head }));
    let row = asked_and_stopped(&mut client, &mut node, &persisted, failed_persisted(&quota("8 seconds"))).await;
    assert!(nothing_queued(&row), "{row}");
    drop(node);
    hub.stop();
    hub.start_again();
    let mut client = hub.client();
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    assert!(hub.log_text().contains("1 threads stopped at a limit before the restart are watched again"), "{}", hub.log_tail());
    // Any thread's turn: the stripped one's would come here too.
    let resumed = a_turn(&mut node, Duration::from_secs(25)).await;
    assert_eq!(resumed.thread, thread_id(&persisted));
    assert!(resumed.message.text.contains(CARRY_ON) && !resumed.message.text.contains(ASKED), "{:?}", resumed.message.text);
    run(&mut node, &resumed.thread, &resumed, 3, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &persisted);
    assert!(no_turn(&mut node, Duration::from_millis(4_000)).await, "a hidden thread with nothing to carry on with was resumed");
    assert!(nothing_queued(&client.thread(&stripped).0));
}

/// A hidden thread stopped by an outage, its prompt persisted, goes first as
/// its probe, fails on it again, and goes again: told to carry on each time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_thread_whose_prompt_was_persisted_probes_an_outage_until_it_is_over() {
    const MOST: u64 = pill_hub::runner::MAX_TRANSIENT_RESUMES as u64;
    let scratch = Scratch::new("limit-watch-hidden-outage");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let mut seq = 1;
    for _ in 0..=MOST {
        let turn = turn_of(&mut node, &tid, QUICK).await;
        run(&mut node, &tid, &turn, seq, failed_persisted(SERVER_ERROR)).await;
        seq += 2;
    }
    let row = at_rest(&mut client, &thread);
    assert_eq!(row["last_turn"]["how"], "failed", "{row}");
    assert!(nothing_queued(&row), "{row}");
    let probe = turn_of(&mut node, &tid, Duration::from_secs(20)).await;
    assert!(probe.message.text.contains(CARRY_ON), "{:?}", probe.message.text);
    run(&mut node, &tid, &probe, seq, failed_persisted(OVERLOADED)).await;
    let row = at_rest(&mut client, &thread);
    assert!(nothing_queued(&row), "{row}");
    carries_on(&mut client, &mut node, &thread, seq + 2).await;
}

/// The hub started again and its node back: a client of it, and the node.
async fn restarted(hub: &mut HubProcess, node: StandIn, node_id: &str, key: &str) -> (Client, StandIn) {
    drop(node);
    hub.stop();
    hub.start_again();
    let (node, _) = StandIn::welcomed(&hub.address(), node_id, key).await;
    (hub.client(), node)
}

/// Whether the hub's log says a hidden `thread` is not watched again.
fn said_not_watched_again(hub: &HubProcess, thread: &str) -> bool {
    hub.log_text().contains(&format!("hidden thread {thread} is not watched again after the restart"))
}

/// The hidden worker the hub opens for an item filed in a project watches
/// the board until that item closes, and stops at a limit that resets in
/// 8 s with its prompt in its session. The item said stuck then opens a
/// fresh worker for it, the first kept, at rest, by its watch. The first,
/// and the fresh one, its turn running on.
async fn replaced_worker(hub: &HubProcess, client: &mut Client, node: &mut StandIn) -> (ThreadId, ThreadId) {
    let (project, _) = client.project_with("Links", json!({ "harness": "a-harness", "asks_first": "nothing", "at_once": 8 }));
    let item = client.done("item.file", json!({ "project": project, "title": "Rebase the branch" }))["output"]["item"].as_str().expect("the item's id").to_owned();
    let turn = a_turn(node, QUICK).await;
    let older = turn.thread.clone();
    let (row, _) = client.thread(older.as_str());
    assert_eq!((&row["origin"]["hidden"], &row["origin"]["scope"]["item"]), (&json!(true), &json!(item)), "{row}");
    let key = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let mut seat = Client::connect(&hub.socket(), json!({ "kind": "seat", "thread": older, "key": key.trim() }));
    seat.done("board.watch", json!({ "scope": "dev/", "until_closed": { "kind": "item", "id": item } }));
    run(node, &older, &turn, 1, failed_persisted(&quota("8 seconds"))).await;
    let row = at_rest(client, older.as_str());
    assert!(nothing_queued(&row), "{row}");
    client.done("item.stuck", json!({ "item": item, "reason": "The branch has conflicts" }));
    let fresh = a_turn(node, QUICK).await;
    assert_ne!(fresh.thread, older, "a fresh worker");
    let (new, _) = client.thread(fresh.thread.as_str());
    assert_eq!(new["origin"]["scope"], row["origin"]["scope"], "of the same item: {new}");
    node.applied(&fresh.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&fresh.thread, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &fresh.thread, 1)).await;
    let (row, _) = client.thread(older.as_str());
    assert!(row["state"] != "archived" && row["origin"]["hidden"] == json!(true), "kept, hidden, by its watch: {row}");
    (older, fresh.thread)
}

/// [`NEVER_HELD`], with threads' seats taken by the test.
const NEVER_HELD_SEATS: &[(&str, &str)] = &[("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_FOR_MS", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "1000"), ("PILL_HUB_DEMO_SEATS", "1")];

/// Review 1 P2-1: an item's hidden worker a fresh one was opened in place of
/// is never resumed beside it, though its session has its prompt.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_worker_replaced_on_its_item_is_never_resumed_beside_the_fresh_one() {
    let scratch = Scratch::new("limit-watch-hidden-replaced");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD_SEATS);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (older, _) = replaced_worker(&hub, &mut client, &mut node).await;
    no_turn_of(&mut node, &older, Duration::from_millis(12_000)).await;
    assert!(hub.log_text().contains(&format!("thread {older} no longer waits on a-harness's usage limit: a newer check-in stands in for it")), "{}", hub.log_tail());
}

/// Review 1 P2-1, the hub restarted before the limit is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_worker_replaced_on_its_item_is_never_resumed_after_a_restart() {
    let scratch = Scratch::new("limit-watch-hidden-replaced-restart");
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD_SEATS);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (older, _) = replaced_worker(&hub, &mut client, &mut node).await;
    let (_client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    no_turn_of(&mut node, &older, Duration::from_millis(12_000)).await;
    assert!(!hub.log_text().contains("stopped at a limit before the restart are watched again"), "{}", hub.log_tail());
}

/// #60194: a worker replaced on its item, kept by its board watch, is woken
/// by a post it watches for once its watch let it go, and stops at a limit
/// on that wake. The fresh one was opened before that turn, and never had
/// the wake: the older one is resumed with it, once, as the limit is over,
/// the fresh one's turn running on untouched.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replaced_worker_woken_by_its_board_watch_is_resumed_once_after_a_limit() {
    const WAKE: &str = "Your board watch";
    let scratch = Scratch::new("limit-watch-hidden-replaced-woken");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD_SEATS);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (older, fresh) = replaced_worker(&hub, &mut client, &mut node).await;
    let fresh_turn = client.thread(fresh.as_str()).0["turn"].clone();
    assert!(fresh_turn.is_string(), "the fresh one runs");
    wait("the older one let go", QUICK, || hub.log_text().contains(&format!("thread {older} no longer waits on a-harness's usage limit: a newer check-in stands in for it")).then_some(()));
    let local = std::fs::read_to_string(hub.data.join("local.key")).expect("the hub's local key");
    let mut seat = Client::connect(&hub.socket(), json!({ "kind": "seat", "thread": fresh, "key": local.trim() }));
    seat.done("board.post", json!({ "channel": "dev/hub", "body": "The branch is rebased" }));
    let woken = turn_of(&mut node, &older, QUICK).await;
    assert!(woken.message.text.contains(WAKE), "{:?}", woken.message.text);
    run(&mut node, &older, &woken, 3, failed(&quota("3 seconds"))).await;
    // Only the older one is handed anything from here on.
    let resumed = a_turn(&mut node, Duration::from_secs(20)).await;
    assert_eq!(resumed.thread, older, "another thread was started");
    assert!(resumed.message.text.contains(WAKE), "{:?}", resumed.message.text);
    run(&mut node, &older, &resumed, 5, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, older.as_str());
    assert!(no_turn(&mut node, Duration::from_millis(3_000)).await, "resumed twice, or another thread started");
    assert_eq!(hub.log_text().matches(&format!("resuming thread {older} after its limit")).count(), 1, "{}", hub.log_tail());
    let (row, _) = client.thread(fresh.as_str());
    assert_eq!((&row["state"], &row["turn"]), (&json!("running"), &fresh_turn), "the fresh one's turn runs on: {row}");
}

/// Review 2 P2-1b: the hidden worker the hub opened for an item asks a
/// blocking question and rests. The item said stuck then opens a fresh
/// worker (one blocked is told nothing more), which finishes and is
/// archived. The question answered since, the first runs on the answer and
/// stops at a limit with `end`: the fresh one never had that answer, so the
/// first is resumed, with the answer where its harness never read it, else
/// told to carry on; the hub restarted meanwhile (`restart`) or not.
async fn resumed_on_its_answer(name: &str, end: TurnMark, restart: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (project, _) = client.project_with("Links", json!({ "harness": "a-harness", "asks_first": "nothing", "at_once": 8 }));
    let item = client.done("item.file", json!({ "project": project, "title": "Rebase the branch" }))["output"]["item"].as_str().expect("the item's id").to_owned();
    let turn = a_turn(&mut node, QUICK).await;
    let older = turn.thread.clone();
    let (ask, asked) = asks_and_rests(&mut client, &mut node, &turn).await;
    assert_eq!((&asked["origin"]["hidden"], &asked["origin"]["scope"]["item"]), (&json!(true), &json!(item)), "{asked}");
    client.done("item.stuck", json!({ "item": item, "reason": "The branch has conflicts" }));
    let fresh = a_turn(&mut node, QUICK).await;
    assert_ne!(fresh.thread, older, "a fresh worker");
    run(&mut node, &fresh.thread, &fresh, 1, ended(TurnOutcome::Completed)).await;
    let done = at_rest(&mut client, fresh.thread.as_str());
    assert_eq!((&done["origin"]["scope"], &done["state"]), (&asked["origin"]["scope"], &json!("archived")), "of the same item, and finished: {done}");
    answered_stopped_and_resumed(&mut hub, client, node, (&node_id, &key), &older, &ask, end, restart).await;
}

/// The label of the answer [`asks_and_rests`]'s question is given.
const ANSWER: &str = "Keep both branches";

/// `thread` asks which to keep, as `title`, blocking it or not: the ask.
fn asks(client: &mut Client, thread: &str, title: &str, blocking: bool) -> String {
    let part = json!({ "id": "keep", "kind": "choice", "question": "Which to keep?", "required": true, "options": [{ "id": "a", "label": ANSWER, "consequence": "Both stay." }, { "id": "b", "label": "Drop the old one", "consequence": "It goes." }] });
    let raised = client.done("ask.raise", json!({ "thread": thread, "title": title, "blocking": blocking, "parts": [part] }));
    raised["output"]["ask"]["id"].as_str().expect("the ask's id").to_owned()
}

/// The owner answers `ask` with [`ANSWER`].
fn answers(client: &mut Client, ask: &str) {
    client.done("ask.answer", json!({ "ask": ask, "part": "keep", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
}

/// In `turn`, its first, a hidden thread asks a blocking question and rests,
/// kept by it: the ask, and its row.
async fn asks_and_rests(client: &mut Client, node: &mut StandIn, turn: &StartTurn) -> (String, serde_json::Value) {
    let ask = asks(client, turn.thread.as_str(), "Which branch stays?", true);
    run(node, &turn.thread, turn, 1, ended(TurnOutcome::Completed)).await;
    let asked = at_rest(client, turn.thread.as_str());
    assert!(asked["state"] != "archived" && asked["last_turn"]["how"] == "completed", "kept by its ask: {asked}");
    (ask, asked)
}

/// `ask` of `older` answered, `older` runs on the answer and stops at a
/// limit with `end`; it is resumed with it, or told to carry on where its
/// session has it, by its watch, once, the hub restarted meanwhile
/// (`restart`) or not.
#[allow(clippy::too_many_arguments)]
async fn answered_stopped_and_resumed(hub: &mut HubProcess, mut client: Client, mut node: StandIn, (node_id, key): (&str, &str), older: &ThreadId, ask: &str, end: TurnMark, restart: bool) {
    let persisted = matches!(end, TurnMark::Ended { prompt_persisted: true, .. });
    answers(&mut client, ask);
    let told = turn_of(&mut node, older, QUICK).await;
    assert!(told.message.text.contains(ANSWER), "{:?}", told.message.text);
    run(&mut node, older, &told, 3, end).await;
    let row = at_rest(&mut client, older.as_str());
    assert!(row["last_turn"]["how"] == "failed" && nothing_queued(&row) == persisted, "{row}");
    if restart {
        drop(client);
        (client, node) = restarted(hub, node, node_id, key).await;
    }
    let resumed = turn_of(&mut node, older, Duration::from_secs(20)).await;
    assert_eq!((resumed.message.text.contains(ANSWER), resumed.message.text.contains(CARRY_ON)), (!persisted, persisted), "{:?}", resumed.message.text);
    // Resumed by its watch. One not watched again is let run as soon as its
    // node is back, into the limit it stopped at.
    let resumes = format!("resuming thread {older} after its limit");
    assert!(hub.log_text().contains(&resumes), "{}", hub.log_tail());
    assert_eq!(hub.log_text().contains("1 threads stopped at a limit before the restart are watched again"), restart, "{}", hub.log_tail());
    run(&mut node, older, &resumed, 5, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, older.as_str());
    no_turn_of(&mut node, older, Duration::from_millis(2_500)).await;
}

/// [`resumed_on_its_answer`], the answer never read: put back in its queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_worker_stopped_on_an_unread_answer_is_resumed_with_it() {
    resumed_on_its_answer("limit-watch-hidden-answer-unread", failed(&quota("8 seconds")), false).await;
}

/// [`resumed_on_its_answer`], the answer in its session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hidden_worker_stopped_with_its_answer_persisted_is_resumed() {
    resumed_on_its_answer("limit-watch-hidden-answer-persisted", failed_persisted(&quota("8 seconds")), false).await;
}

/// [`resumed_on_its_answer`], the answer never read, the hub restarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_hidden_worker_with_its_unread_answer() {
    resumed_on_its_answer("limit-watch-hidden-answer-unread-restart", failed(&quota("8 seconds")), true).await;
}

/// [`resumed_on_its_answer`], the answer in its session, the hub restarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_hidden_worker_with_its_answer_persisted() {
    resumed_on_its_answer("limit-watch-hidden-answer-persisted-restart", failed_persisted(&quota("8 seconds")), true).await;
}

/// #60194: a project's check-in asks a blocking question and rests, and a
/// newer check-in opens meanwhile. The question answered since, the first
/// runs on the answer and stops at a limit with `end`: the newer one never
/// had that answer, so the first is resumed, as an item's worker is
/// ([`resumed_on_its_answer`]). One whose last turn ended before the newer
/// one opened is still superseded
/// ([`a_superseded_check_in_whose_prompt_was_persisted_is_never_resumed`]).
async fn check_in_resumed_on_its_answer(name: &str, end: TurnMark, restart: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let (project, _) = client.project_with("Links", json!({ "harness": "a-harness", "asks_first": "nothing", "at_once": 8 }));
    let older = client.created("thread.create", json!({ "title": "Check-in", "project": project, "harness": "a-harness" }));
    hidden(&hub, &older, None);
    let older = thread_id(&older);
    client.done("thread.send", json!({ "thread": older, "text": ASKED }));
    let turn = turn_of(&mut node, &older, QUICK).await;
    let (ask, asked) = asks_and_rests(&mut client, &mut node, &turn).await;
    assert_eq!(asked["origin"]["hidden"], json!(true), "{asked}");
    let newer = client.created("thread.create", json!({ "title": "Check-in", "project": project, "harness": "a-harness" }));
    hidden(&hub, &newer, None);
    assert!(newer.as_str() > older.as_str());
    answered_stopped_and_resumed(&mut hub, client, node, (&node_id, &key), &older, &ask, end, restart).await;
    assert!(!hub.log_text().contains("a newer check-in stands in for it"), "{}", hub.log_tail());
}

/// [`check_in_resumed_on_its_answer`], the answer never read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_in_stopped_on_an_unread_answer_is_resumed_with_it() {
    check_in_resumed_on_its_answer("limit-watch-check-in-answer-unread", failed(&quota("8 seconds")), false).await;
}

/// [`check_in_resumed_on_its_answer`], the answer in its session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_check_in_stopped_with_its_answer_persisted_is_resumed() {
    check_in_resumed_on_its_answer("limit-watch-check-in-answer-persisted", failed_persisted(&quota("8 seconds")), false).await;
}

/// [`check_in_resumed_on_its_answer`], the answer never read, the hub
/// restarted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_check_in_with_its_unread_answer() {
    check_in_resumed_on_its_answer("limit-watch-check-in-answer-unread-restart", failed(&quota("8 seconds")), true).await;
}

/// Review 1 P2-2: a hidden thread's turn writes, then its provider faults,
/// and each run again told to carry on faults before it writes anything. A
/// hub restarted then still resumes it: its last run shows nothing, but it
/// was told to carry on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_hidden_thread_whose_runs_again_wrote_nothing_in_an_outage() {
    const MOST: u64 = pill_hub::runner::MAX_TRANSIENT_RESUMES as u64;
    let scratch = Scratch::new("limit-watch-hidden-again-restart");
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let turn = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Looking at the merge now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(SERVER_ERROR)))).await;
    let mut seq = 4;
    for _ in 0..MOST {
        let again = turn_of(&mut node, &tid, QUICK).await;
        assert!(!again.message.text.contains(ASKED), "{:?}", again.message.text);
        run(&mut node, &tid, &again, seq, failed(SERVER_ERROR)).await;
        seq += 2;
    }
    let row = at_rest(&mut client, &thread);
    assert!(row["last_turn"]["how"] == "failed" && nothing_queued(&row), "{row}");
    let (mut client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    carries_on(&mut client, &mut node, &thread, seq).await;
}

/// Review 1 P2-2, held: its first run wrote, and it was held twice since,
/// each run again stopped at the limit before writing. A hub restarted then
/// reads back over the turn's own runs, and resumes it. One whose message
/// no run ever read, and that message taken off its queue, is not resumed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_held_hidden_thread_by_what_its_earlier_runs_wrote_alone() {
    // It names its wait: held by the hub's tries alone, never by the short
    // time a limit with none named is.
    const LIMIT: &str = PARK_LIMIT;
    let env = [("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_TRIES", "2"), ("PILL_HUB_LIMIT_WATCH_MS", "1000")];
    let scratch = Scratch::new("limit-watch-hidden-held-restart");
    let mut hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let wrote = hidden_for_an_item(&hub, &mut client, "Coordinate the release");
    let unread = hidden_for_an_item(&hub, &mut client, "Coordinate the docs");
    for thread in [&unread, &wrote] {
        let tid = thread_id(thread);
        client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
        let turn = turn_of(&mut node, &tid, QUICK).await;
        node.applied(&turn.id).await;
        node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
        let words = if thread == &wrote { "Looking at the merge now." } else { "" };
        if !words.is_empty() {
            node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, words))).await;
        }
        let mut seq = if words.is_empty() { 2 } else { 3 };
        node.send(&NodeFrame::Entry(mark_piece(&tid, seq, failed(LIMIT)))).await;
        for error in [LIMIT.to_owned(), quota("10 seconds")] {
            let again = turn_of(&mut node, &tid, QUICK).await;
            assert_eq!(again.message.text.contains(ASKED), words.is_empty(), "{:?}", again.message.text);
            run(&mut node, &tid, &again, seq + 1, failed(&error)).await;
            seq += 2;
        }
        let row = at_rest(&mut client, thread);
        assert_eq!(nothing_queued(&row), !words.is_empty(), "{row}");
        if let Some(head) = row["queued"][0]["id"].as_str() {
            client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
        }
    }
    let (mut client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    assert!(said_not_watched_again(&hub, &unread), "{}", hub.log_tail());
    assert!(!said_not_watched_again(&hub, &wrote), "{}", hub.log_tail());
    carries_on(&mut client, &mut node, &wrote, 8).await;
    no_turn_of(&mut node, &thread_id(&unread), Duration::from_millis(2_000)).await;
}

/// What a grant broker answers: an account leased, or none left.
fn leased(account: &str) -> (u16, serde_json::Value) {
    (200, json!({ "account_id": account, "access_token": "ya29.one", "token_type": "Bearer", "expires_at_ms": now_ms() + 3_600_000, "project_id": "proj-1" }))
}

fn no_account(message: &str) -> (u16, serde_json::Value) {
    (503, json!({ "error": { "type": "no_eligible_account", "message": message } }))
}

/// A hub whose Antigravity turns are leased an account by `url`, each held
/// once and asking again at once.
fn leasing(url: &str) -> Vec<(&str, &str)> {
    vec![("PILL_HUB_ANTIGRAVITY_GRANT_BROKER_URL", url), ("PILL_HUB_RETRY_MS", "100"), ("PILL_HUB_RETRY_LEAST_MS", "50"), ("PILL_HUB_RETRY_MOST_MS", "200"), ("PILL_HUB_RETRY_TRIES", "1"), ("PILL_HUB_LIMIT_WATCH_MS", "2000")]
}

/// Step 3 P2: a hidden thread's turn stops at a limit with its prompt in
/// its session; its next message is refused before it reaches the node (no
/// account to lease), and is taken off its queue. A hub restarted then never
/// takes the earlier turn's end for the refused one's, though the node's
/// clock runs ten minutes ahead and dates that end after it: it is not
/// resumed blind once accounts are leased again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_never_resumes_a_hidden_thread_whose_new_message_found_no_account() {
    const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
    const AHEAD: i64 = 10 * 60_000;
    let answers = GrantAnswers::default();
    answers.lock().unwrap().extend([leased("ag-1"), leased("ag-2")]);
    let url = grant_router_of(answers.clone()).await;
    let scratch = Scratch::new("limit-watch-hidden-refused-restart");
    let mut hub = HubProcess::start(&scratch.dir, &leasing(&url));
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item_on(&hub, &mut client, "Coordinate the release", "antigravity");
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    for seq in [1, 3] {
        let turn = turn_of(&mut node, &tid, QUICK).await;
        if seq == 3 {
            *answers.lock().unwrap() = [no_account("429 Too Many Requests: every account is at its usage limit")].into();
        }
        node.applied(&turn.id).await;
        for (seq, mark) in [(seq, started()), (seq + 1, failed_persisted(QUOTA))] {
            let mut piece = mark_piece(&tid, seq, mark);
            piece.at += AHEAD;
            node.send(&NodeFrame::Entry(piece)).await;
        }
        node.until("the end, acknowledged", |frame| acked(frame, &tid, seq + 1)).await;
    }
    let earlier = at_rest(&mut client, &thread);
    assert!(nothing_queued(&earlier), "{earlier}");
    // A new message, refused before it reaches the node.
    client.done("thread.send", json!({ "thread": thread, "text": "Now the docs" }));
    let row = wait("the new message refused", QUICK, || {
        let (row, _) = client.thread(&thread);
        (row["state"] != "running" && row["last_turn"]["turn"] != earlier["last_turn"]["turn"]).then_some(row)
    });
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("could not be leased")), "{row}");
    assert_eq!(queued_texts(&mut client, &thread), ["Now the docs"], "never handed: {row}");
    let head = row["queued"][0]["id"].as_str().expect("its id").to_owned();
    client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
    drop(client);
    *answers.lock().unwrap() = [leased("ag-3")].into();
    let (mut client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    assert!(said_not_watched_again(&hub, &thread), "{}", hub.log_tail());
    no_turn_of(&mut node, &tid, Duration::from_millis(7_000)).await;
    assert!(nothing_queued(&client.thread(&thread).0));
}

/// A hidden thread's turn stops at its account's limit with its prompt in
/// its session, and its run again finds no other account to lease: refused
/// before it is handed, but the turn did run, and a hub restarted then knows
/// that end for its own, and resumes it once an account is leased again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restart_resumes_a_hidden_thread_whose_run_again_found_no_account() {
    const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 8s.";
    let answers = GrantAnswers::default();
    answers.lock().unwrap().extend([leased("ag-1"), no_account("no eligible account")]);
    let url = grant_router_of(answers.clone()).await;
    let scratch = Scratch::new("limit-watch-hidden-again-refused-restart");
    let mut hub = HubProcess::start(&scratch.dir, &leasing(&url));
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = hidden_for_an_item_on(&hub, &mut client, "Coordinate the release", "antigravity");
    let row = asked_and_stopped(&mut client, &mut node, &thread, failed_persisted(QUOTA)).await;
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("every Antigravity account it could lease is at a usage limit")), "{row}");
    assert!(nothing_queued(&row), "{row}");
    drop(client);
    *answers.lock().unwrap() = [leased("ag-3")].into();
    let (mut client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    assert!(!said_not_watched_again(&hub, &thread), "{}", hub.log_tail());
    carries_on(&mut client, &mut node, &thread, 3).await;
}

/// A worker of two claims loses one while its turn, which wrote, is held at
/// its account's limit: its run again says so, only for that turn, and stops
/// at the next account's limit unread. The run after that finds no account
/// left to lease. Its limit watch has the worker, so the word is kept for it:
/// nothing runs meanwhile, and once an account is leased the worker is
/// resumed told so, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_again_refused_a_lease_is_resumed_by_its_watch_told_of_the_claim_it_lost() {
    const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
    const REVOKED: &str = "Claim revoked: ";
    let answers = GrantAnswers::default();
    answers.lock().unwrap().extend([leased("ag-1"), leased("ag-2"), no_account("no eligible account")]);
    let url = grant_router_of(answers.clone()).await;
    let scratch = Scratch::new("limit-watch-again-refused-claim-taken");
    // Tried again after each limit, a moment later: time to take the claim.
    // The hub's interval too: a turn is held for its tries at that interval.
    let env = [leasing(&url), vec![("PILL_HUB_RETRY_TRIES", "4"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "3000"), ("PILL_HUB_RETRY_MOST_MS", "3000")]].concat();
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "antigravity" }));
    let tid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders");
    let item = claimed_by(&mut client, &worker, "Count the files");
    client.done("thread.send", json!({ "thread": worker, "text": ASKED }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(QUOTA)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    client.done("item.hold", json!({ "item": item, "holder": { "kind": "outside", "who": "Reviewer" } }));

    let told = format!("{REVOKED}your claim on `{item}` (Count the files) was taken: ");
    let again = turn_of(&mut node, &tid, QUICK).await;
    assert!(again.message.id.starts_with("again-retry-") && again.message.text.contains(&told), "the premise: its run again says so: {:?}", again.message);
    run(&mut node, &tid, &again, 4, failed(QUOTA)).await;
    let row = at_rest(&mut client, &worker);
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains("every Antigravity account it could lease is at a usage limit")), "the premise: refused a lease: {row}");
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;

    *answers.lock().unwrap() = [leased("ag-3")].into();
    let resumed = turn_of(&mut node, &tid, Duration::from_secs(30)).await;
    let said = format!("{}\n{}", resumed.message.context.as_deref().unwrap_or_default(), resumed.message.text);
    assert!(said.contains(&told) && said.matches(REVOKED).count() == 1, "told once: {said}");
    run(&mut node, &tid, &resumed, 6, ended(TurnOutcome::Completed)).await;
    completed_with_nothing_queued(&mut client, &worker);
    no_turn_of(&mut node, &tid, Duration::from_millis(2_500)).await;
}

/// A worker of two claims loses one while its turn is held at its account's
/// limit, and its run again, which says so, asks for an account to lease. A
/// member stops it with the last of those asks (`asks`, as the broker
/// answers each) not answered yet: nothing of the turn is on a node, so it
/// is the answer that ends it, `refused` a lease. The stop holds: its limit
/// watch never has the thread, and nothing runs though an account can be
/// leased from then on.
async fn a_stopped_run_again_refused_a_lease_is_never_resumed(name: &str, mut asks: Vec<(u16, serde_json::Value)>, refused: &str) {
    const QUOTA: &str = "429 RESOURCE_EXHAUSTED: You have exhausted your capacity on this model. Your quota will reset after 2h32m0s.";
    let answers = GrantAnswers::default();
    // Time to stop it before the last ask is answered.
    asks.last_mut().unwrap().1["__delay_ms"] = json!(3_000);
    answers.lock().unwrap().extend([vec![leased("ag-1")], asks, vec![leased("ag-3")]].concat());
    let url = grant_router_of(answers.clone()).await;
    let scratch = Scratch::new(name);
    // Time to take the claim before the run again. The limit watch of a turn
    // held for a lease asks the broker too: its first look comes after the
    // last ask is answered (about 9 s from the first hold), so it never takes
    // an answer meant for the turn.
    let env = [leasing(&url), vec![("PILL_HUB_RETRY_TRIES", "2"), ("PILL_HUB_RETRY_MS", "3000"), ("PILL_HUB_RETRY_LEAST_MS", "3000"), ("PILL_HUB_RETRY_MOST_MS", "3000"), ("PILL_HUB_LIMIT_WATCH_MS", "13000")]].concat();
    let hub = HubProcess::start(&scratch.dir, &env);
    let mut client = hub.client();
    client.harness("antigravity");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let worker = client.created("thread.create", json!({ "title": "Worker", "harness": "antigravity" }));
    let tid = thread_id(&worker);
    claimed_by(&mut client, &worker, "Count the folders");
    let item = claimed_by(&mut client, &worker, "Count the files");
    client.done("thread.send", json!({ "thread": worker, "text": ASKED }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&first.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.send(&NodeFrame::Entry(text_piece(&tid, 2, 1, false, "Counting them now."))).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 3, failed(QUOTA)))).await;
    wait("the turn held at its end", QUICK, || (client.thread(&worker).1["retry"]["seq"] == 3).then_some(()));
    client.done("item.hold", json!({ "item": item, "holder": { "kind": "outside", "who": "Reviewer" } }));

    // Only what is leased after them is left to answer: the last is asked.
    wait("the last ask for a lease", Duration::from_secs(30), || (answers.lock().unwrap().len() == 1).then_some(()));
    client.done("thread.interrupt", json!({ "thread": worker }));
    node.until("the stop", |frame| matches!(frame, HubFrame::Interrupt(order) if order.thread == tid).then_some(())).await;
    assert_eq!(client.thread(&worker).0["state"], "running", "the premise: stopped, and its turn not over yet");
    let row = wait("the lease refused for good", Duration::from_secs(30), || {
        let (row, _) = client.thread(&worker);
        (row["state"] != "running").then_some(row)
    });
    assert!(row["last_turn"]["reason"].as_str().is_some_and(|why| why.contains(refused)), "the premise: refused a lease: {row}");

    // Past the watch's first look.
    no_turn_of(&mut node, &tid, Duration::from_millis(16_000)).await;
    assert!(!hub.log_text().contains(&format!("thread {tid} stopped at a limit on")), "its watch has it: {}", hub.log_tail());
    let (row, _) = client.thread(&worker);
    assert!(nothing_queued(&row), "{row}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_run_again_left_no_account_to_lease_is_never_resumed() {
    a_stopped_run_again_refused_a_lease_is_never_resumed("limit-watch-again-stopped-no-account", vec![no_account("no eligible account")], "every Antigravity account it could lease is at a usage limit").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_run_again_whose_lease_tries_are_spent_is_never_resumed() {
    let down = || (502, json!({ "error": { "message": "upstream down" } }));
    a_stopped_run_again_refused_a_lease_is_never_resumed("limit-watch-again-stopped-tries-spent", vec![down(), down(), down()], "could not be leased").await;
}

/// B44: a thread stopped at a limit, sent on by its watch and taken out of
/// the queue as it waited for room, stays at rest across a hub restart: the
/// hub neither watches it again nor resumes it, until something new comes
/// for it. With `taken_back`, its one message is taken off the queue too,
/// so nothing on its row says it was cancelled.
async fn a_cancelled_stop_rests_through_a_restart(name: &str, taken_back: bool) {
    let scratch = Scratch::new(name);
    let mut hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    asked_and_stopped(&mut client, &mut node, &thread, failed(&quota("6 seconds"))).await;
    // Another takes the room before the limit is over, so the watch's
    // resume waits for it.
    let holder = room_held(&mut client, &mut node).await;
    wait("its resume, waiting for room", Duration::from_secs(30), || (client.thread(&thread).0["state"] == "queued").then_some(()));
    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": thread } }));
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "asleep", "{row}");
    let head = row["queued"][0]["id"].as_str().expect("its message, put back").to_owned();
    assert!(head.starts_with("failed-"), "{row}");
    if taken_back {
        client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
        assert!(nothing_queued(&client.thread(&thread).0));
    }
    room_freed(&mut node, &holder).await;
    no_turn_of(&mut node, &tid, Duration::from_millis(2_000)).await;

    let resumes = format!("resuming thread {thread} after its limit");
    let before = hub.log_text().matches(&resumes).count();
    let (mut client, mut node) = restarted(&mut hub, node, &node_id, &key).await;
    // Several looks of the watch.
    no_turn_of(&mut node, &tid, Duration::from_millis(6_000)).await;
    assert_eq!(hub.log_text().matches(&resumes).count(), before, "resumed again: {}", hub.log_tail());
    let (row, _) = client.thread(&thread);
    assert_eq!((&row["state"], nothing_queued(&row)), (&json!("asleep"), taken_back), "{row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Go on now" }));
    turn_of(&mut node, &tid, QUICK).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_thread_taken_out_of_the_queue_is_not_resumed_after_a_restart() {
    a_cancelled_stop_rests_through_a_restart("limit-watch-cancelled-restart", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_thread_whose_cancelled_message_was_taken_back_is_not_resumed_after_a_restart() {
    a_cancelled_stop_rests_through_a_restart("limit-watch-taken-back-restart", true).await;
}

/// B44: a thread stopped by an outage, sent on as its probe and taken out
/// of the queue as that waited for room, stays at rest while the hub runs
/// on: the watch, which hears the probe never ran and would send it again,
/// lets it go, until something new comes for it. With `taken_back`, its one
/// message is taken off the queue too, so nothing on its row says it was
/// cancelled.
async fn a_cancelled_probe_rests(name: &str, taken_back: bool) {
    let scratch = Scratch::new(name);
    let hub = HubProcess::start(&scratch.dir, HELD_ONCE);
    let mut client = hub.client();
    client.harness("a-harness");
    client.done("place.add", json!({ "name": "the laptop", "where": "away", "at_once": 1, "when_full": { "then": "queue" } }));
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let first = turn_of(&mut node, &tid, QUICK).await;
    // Another thread waits for the room already: it has it before the probe
    // does, whether its turn comes between the two failed runs or after.
    let holder = client.created("thread.create", json!({ "title": "Hold the room", "harness": "a-harness" }));
    let hid = thread_id(&holder);
    client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
    let mut early = Vec::new();
    run_keeping(&mut node, &tid, &first, 1, failed(OVERLOADED), &mut early).await;
    let second = turn_of_keeping(&mut node, &tid, QUICK, &mut early).await;
    run_keeping(&mut node, &tid, &second, 3, failed(OVERLOADED), &mut early).await;
    let held = match early.into_iter().find(|turn| turn.thread == hid) {
        Some(held) => held,
        None => turn_of(&mut node, &hid, QUICK).await,
    };
    node.applied(&held.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&hid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &hid, 1)).await;
    wait("its probe, waiting for room", Duration::from_secs(30), || (client.thread(&thread).0["state"] == "queued").then_some(()));
    assert!(hub.log_text().contains("stopped by a provider outage"), "the premise: {}", hub.log_tail());

    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": thread } }));
    let (row, _) = client.thread(&thread);
    assert_eq!(row["state"], "asleep", "{row}");
    if taken_back {
        let head = row["queued"][0]["id"].as_str().expect("its message, put back").to_owned();
        client.done("thread.queued_cancel", json!({ "thread": thread, "message": head }));
        assert!(nothing_queued(&client.thread(&thread).0));
    }
    let handed = room_freed(&mut node, &hid).await;
    assert!(handed.iter().all(|turn| turn.thread != tid), "run as the room was freed");

    // The watch comes to send it again, and lets it go instead.
    let let_go = "it was taken out of the queue, and rests until something new comes for it";
    let gone = |log: &str| log.lines().position(|line| line.contains(&thread) && line.contains(let_go));
    let until = Instant::now() + Duration::from_secs(25);
    while gone(&hub.log_text()).is_none() {
        assert!(Instant::now() < until, "never let go of by the watch: {}", hub.log_tail());
        no_turn_of(&mut node, &tid, Duration::from_millis(250)).await;
    }
    // Several more looks of the watch: it stays at rest, nor is it watched
    // again, to be sent on later than this waits.
    no_turn_of(&mut node, &tid, Duration::from_millis(3_000)).await;
    let log = hub.log_text();
    let after = log.lines().skip(gone(&log).expect("said before") + 1);
    let again: Vec<&str> = after.filter(|line| line.contains(&thread) && (line.contains("usage-limit watch") || line.contains("resuming"))).collect();
    assert!(again.is_empty(), "watched or resumed again once let go: {again:?}");
    let (row, _) = client.thread(&thread);
    assert_eq!((&row["state"], nothing_queued(&row)), (&json!("asleep"), taken_back), "{row}");

    client.done("thread.send", json!({ "thread": thread, "text": "Go on now" }));
    turn_of(&mut node, &tid, QUICK).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_probe_taken_out_of_the_queue_is_not_sent_again_while_the_hub_runs() {
    a_cancelled_probe_rests("limit-watch-cancelled-probe", false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_probe_whose_cancelled_message_was_taken_back_is_not_sent_again_while_the_hub_runs() {
    a_cancelled_probe_rests("limit-watch-taken-back-probe", true).await;
}

/// A running turn whose wait for a resource was cancelled was not taken out
/// of the queue for its turn: stopped at a limit after, its thread is
/// resumed as any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_wait_for_a_resource_never_keeps_a_stopped_thread_from_being_resumed() {
    let scratch = Scratch::new("limit-watch-resource-cancelled");
    let hub = HubProcess::start(&scratch.dir, NEVER_HELD);
    let mut client = hub.client();
    client.harness("a-harness");
    let (node_id, key) = hub.pair("the laptop");
    let (mut node, _) = StandIn::welcomed(&hub.address(), &node_id, &key).await;
    let holder = client.created("thread.create", json!({ "title": "Holds the printer", "harness": "a-harness" }));
    let printer = client.created("resource.add", json!({ "name": "The printer", "at_once": 1 }));
    client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": holder } }));
    let thread = client.created("thread.create", json!({ "title": "Count", "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": ASKED }));
    let turn = turn_of(&mut node, &tid, QUICK).await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    let took = client.done("resource.take", json!({ "resource": printer, "by": { "kind": "thread", "thread": thread } }));
    assert_eq!(took["output"]["kind"], "queued", "the premise: it waits for the printer: {took}");
    client.done("queue.cancel", json!({ "who": { "kind": "thread", "thread": thread } }));
    assert_eq!(client.thread(&thread).0["state"], "running", "the premise: its turn runs on");
    node.send(&NodeFrame::Entry(mark_piece(&tid, 2, failed(&quota("3 seconds"))))).await;
    let resumed = turn_of(&mut node, &tid, Duration::from_secs(25)).await;
    assert!(resumed.message.text.contains(ASKED), "{:?}", resumed.message.text);
}
