//! B134a: a turn runs in the harness the hub says it runs in, whatever
//! harness the node made the thread in. The node's row, the engine's chat
//! and the harness's sign-in all follow the turn; a row an older node left
//! in one harness with another's model is put right by its next turn; an
//! older hub's turn (no harness said) runs where the thread is; and a
//! grant for another harness than the turn's is refused before anything of
//! it is written, so no harness is put on its own account node-wide.
//!
//! The second harness is Devin with no program on the machine: the engine
//! knows it and resolves it, and a turn in it fails to start its session,
//! with why. That failure says the turn ran there.
//!
//! Run with `cargo test -p pill-node --test harness_switch`.

mod common;

use std::path::Path;
use std::time::Duration;

use common::*;
use pill_proto::wire::{HarnessGrant, HubFrame, TurnAuth, TurnMark, TurnOutcome};
use pill_proto::ThreadId;

/// The engine's name for its stand-in agent.
const STAND_IN: &str = "mock";
const SOON: Duration = Duration::from_secs(60);

/// The harness and model the node's row holds for `thread`.
fn row_of(node: &NodeProcess, thread: &ThreadId) -> (String, Option<String>) {
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.query_row("SELECT harness, model FROM threads WHERE thread = ?1", [thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap()
}

/// How the thread's last turn was signed in, as its row keeps it
/// (`account` or `api`; none before any turn ran). Never node-wide (B126):
/// no `grants/modes.json` is written.
fn run_auth(node: &NodeProcess, thread: &ThreadId) -> Option<String> {
    assert!(!node.data.join("grants").join("modes.json").exists(), "no mode is kept node-wide");
    let db = rusqlite::Connection::open_with_flags(node.data.join("node.sqlite3"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    db.query_row("SELECT run_auth FROM threads WHERE thread = ?1", [thread.as_str()], |row| row.get(0)).unwrap()
}

fn failed_turns(hub: &Hub, thread: &ThreadId) -> Vec<String> {
    hub.seen(|seen| {
        seen.list(thread)
            .iter()
            .filter_map(|piece| match &piece.turn {
                Some(TurnMark::Ended { outcome: TurnOutcome::Failed, error, .. }) => Some(error.clone().unwrap_or_default()),
                _ => None,
            })
            .collect()
    })
}

/// The harness the thread's last turn said it started in.
fn last_start(hub: &Hub, thread: &ThreadId) -> Option<String> {
    hub.seen(|seen| {
        seen.list(thread)
            .iter()
            .rev()
            .find_map(|piece| match &piece.turn {
                Some(TurnMark::Started { harness, .. }) => Some(harness.clone()),
                _ => None,
            })
            .flatten()
    })
}

fn prompts(path: &Path) -> usize {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter(|line| !line.trim().is_empty()).count()
}

/// A turn of `thread` in `harness` (None: as an older hub sends it), on
/// its own account with no grant to write, as the hub sends a turn on an
/// account the node already holds.
async fn turn_in(hub: &Hub, thread: &ThreadId, text: &str, harness: Option<&str>) -> pill_proto::wire::Applied {
    let (id, mut frame) = hub.turn_frame(thread, text, None);
    if let HubFrame::StartTurn(order) = &mut frame {
        order.harness = harness.map(str::to_owned);
        order.auth = Some(TurnAuth::Account { grant: None });
    }
    hub.order(&id, &frame).await
}

/// The engine's harness for the thread's chat (`setChatConfig`).
async fn chat_harness(engine: &mut EngineSocket, title: &str) -> Option<String> {
    let row = engine.thread_titled(title).await?;
    row["config"]["harness"].as_str().map(str::to_owned)
}

/// The live wedge: a thread the node made in one harness, which the record
/// moved to another, its row left with the new harness's model. Its next
/// turn says the harness: it runs there, the row and the engine's chat move
/// with it, only that harness is noted on its account, and it moves back as
/// cleanly. An older hub's turn runs where the thread is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_in_another_harness_runs_there_and_moves_the_thread_with_it() {
    let scratch = Scratch::new("harness-switch");
    let missing = scratch.dir.join("no-devin-here");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("DEVIN_EXECUTABLE", missing.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let title = "Made in one harness";
    let thread = hub.create(title, "devin").await;
    let mut engine = EngineSocket::connect(&node).await;
    assert_eq!(row_of(&node, &thread).0, "devin");
    assert_eq!(chat_harness(&mut engine, title).await.as_deref(), Some("devin"));

    // Said in the stand-in: it runs there, and the thread is there now.
    let applied = turn_in(&hub, &thread, "Run where the hub says", Some(STAND_IN)).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed], "it ran in the stand-in, not in Devin: {:?}", failed_turns(&hub, &thread));
    assert_eq!(prompts(&log), 1, "the stand-in ran it");
    assert_eq!(row_of(&node, &thread).0, STAND_IN, "the row moved with the turn");
    assert_eq!(chat_harness(&mut engine, title).await.as_deref(), Some(STAND_IN), "and the engine's chat");
    assert_eq!(run_auth(&node, &thread).as_deref(), Some("account"), "the thread's turn ran on its account");

    // An older hub says no harness: where the thread is now.
    let applied = turn_in(&hub, &thread, "Again, from an older hub", None).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&thread, 2, SOON).await, [TurnOutcome::Completed, TurnOutcome::Completed]);
    assert_eq!(prompts(&log), 2);
    assert_eq!(row_of(&node, &thread).0, STAND_IN);

    // Back to Devin: it runs there (and fails to start, with no program).
    turn_in(&hub, &thread, "Back where it was made", Some("devin")).await;
    let ended = hub.turns_ended(&thread, 3, SOON).await;
    assert_eq!(ended[2], TurnOutcome::Failed);
    assert!(failed_turns(&hub, &thread).iter().any(|why| why.contains("no-devin-here")), "it ran in Devin: {:?}", failed_turns(&hub, &thread));
    assert_eq!(prompts(&log), 2, "never in the stand-in");
    assert_eq!(row_of(&node, &thread).0, "devin");
    assert_eq!(last_start(&hub, &thread).as_deref(), Some("devin"), "said as Devin's, never the stand-in's that ran before");
    assert_eq!(chat_harness(&mut engine, title).await.as_deref(), Some("devin"));

    // And to the stand-in again.
    let applied = turn_in(&hub, &thread, "And here again", Some(STAND_IN)).await;
    assert!(applied.ok, "{:?}", applied.error);
    let ended = hub.turns_ended(&thread, 4, SOON).await;
    assert_eq!(ended[3], TurnOutcome::Completed);
    assert_eq!(prompts(&log), 3);
    assert_eq!(row_of(&node, &thread).0, STAND_IN);
    node.stop();
}

/// Moved to another harness with nothing left draining, the key the last
/// one was given goes with it: what it had opened ends, nothing opens with
/// it again, and the new harness's run is given another.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_in_another_harness_retires_the_last_ones_tools_key() {
    let scratch = Scratch::new("harness-switch-key");
    let missing = scratch.dir.join("no-devin-here");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("DEVIN_EXECUTABLE", missing.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Moves on", STAND_IN).await;
    assert!(turn_in(&hub, &thread, "Here first", Some(STAND_IN)).await.ok);
    hub.turns_ended(&thread, 1, SOON).await;
    let (at, old) = tool_server_of(&node, &thread).expect("its key");
    let mut relay = ToolClient::start_with(&at, &old).await.unwrap();
    let (_, session) = http_tool_request(&at, &old, None, "initialize").await;
    let session = session.expect("a session");

    turn_in(&hub, &thread, "Now in Devin", Some("devin")).await;
    hub.turns_ended(&thread, 2, SOON).await;
    until("the relay it had open ended", SOON, || relay.ended()).await;
    assert!(ToolClient::start_with(&at, &old).await.is_err(), "no relay opens with it");
    assert_eq!(http_tool_request(&at, &old, Some(&session), "tools/list").await.0, 401);

    turn_in(&hub, &thread, "And back", Some(STAND_IN)).await;
    hub.turns_ended(&thread, 3, SOON).await;
    let (at, new) = tool_server_of(&node, &thread).expect("another key");
    assert_ne!(new, old);
    ToolClient::start_with(&at, &new).await.unwrap();
    node.stop();
}

/// An older hub's turn (no harness said) on a thread made in Devin runs in
/// Devin, as before: the node never guesses a harness.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_hubs_turn_runs_in_the_harness_the_thread_was_made_in() {
    let scratch = Scratch::new("harness-older-hub");
    let missing = scratch.dir.join("no-devin-here");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(
        &scratch.dir,
        &hub.address(),
        free_port(),
        &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap()), ("DEVIN_EXECUTABLE", missing.to_str().unwrap())],
    );
    hub.hellos(1, SOON).await;
    let thread = hub.create("Made in Devin", "devin").await;
    turn_in(&hub, &thread, "As an older hub sends it", None).await;
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Failed]);
    assert!(failed_turns(&hub, &thread)[0].contains("no-devin-here"), "{:?}", failed_turns(&hub, &thread));
    assert_eq!(prompts(&log), 0);
    assert_eq!(row_of(&node, &thread).0, "devin");
    let stand_in = hub.create("Made in the stand-in", STAND_IN).await;
    let applied = turn_in(&hub, &stand_in, "As an older hub sends it", None).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&stand_in, 1, SOON).await, [TurnOutcome::Completed]);
    assert_eq!(row_of(&node, &stand_in).0, STAND_IN);
    node.stop();
}

/// A grant for another harness than the one the turn runs in (an older hub
/// that leased Antigravity for a thread the node holds in the stand-in) is
/// refused before anything is written: the turn never begins, the harness
/// is never put on its own account, no grant is kept, and the row is left.
/// Said in the grant's own harness, it would be taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grant_for_another_harness_is_refused_and_poisons_nothing() {
    let scratch = Scratch::new("harness-grant-mismatch");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    let thread = hub.create("Held in the stand-in", STAND_IN).await;
    let grant = HarnessGrant { harness: "antigravity".into(), account: "pill-router:ag-1".into(), version: 1, expires_at: None, files: Vec::new(), revoked: false };
    let (id, mut frame) = hub.turn_frame(&thread, "Signed in as another harness", None);
    if let HubFrame::StartTurn(order) = &mut frame {
        order.harness = None;
        order.model = Some("gemini-4-neon-high".into());
        order.auth = Some(TurnAuth::Account { grant: Some(grant) });
    }
    let applied = hub.order(&id, &frame).await;
    assert!(!applied.ok, "a turn signed in as another harness was taken");
    let why = applied.error.unwrap_or_default();
    assert!(why.contains("antigravity") && why.contains(STAND_IN), "{why}");
    assert_eq!(run_auth(&node, &thread), None, "nothing put on an account");
    assert!(!node.data.join("grants").join("antigravity.json").exists(), "no grant kept");
    assert_eq!(prompts(&log), 0, "the turn never began");
    assert_eq!(row_of(&node, &thread), (STAND_IN.to_owned(), None), "the row is left as it was");
    // The thread runs as before.
    let applied = turn_in(&hub, &thread, "On its own sign-in", None).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    node.stop();
}

/// The owner's TOS rule (Antigravity bans an account used with another
/// harness): a turn that would run a model of one provider's family in
/// another's account harness is refused before anything of it is written,
/// on an older hub's turn (the row's stale harness beside its new model)
/// and on a turn that says its harness alike. The row and its sign-in are
/// left as they were; a harness that runs any provider's models still runs
/// them.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cross_provider_pair_fails_closed_before_anything_is_written() {
    let scratch = Scratch::new("harness-tos-pair");
    let log = scratch.dir.join("prompts.jsonl");
    let hub = Hub::start().await;
    let mut node = NodeProcess::start(&scratch.dir, &hub.address(), free_port(), &[("ZERON_MOCK_DELAY_MS", "5"), ("ZERON_MOCK_PROMPT_LOG", log.to_str().unwrap())]);
    hub.hellos(1, SOON).await;
    // The live wedge: a thread the node holds in Codex, its turns now on
    // Antigravity's Gemini, from a hub that says no harness.
    let thread = hub.create("Held in Codex", "codex").await;
    let refused = |applied: pill_proto::wire::Applied, model: &str| {
        assert!(!applied.ok, "{model} was let run");
        let why = applied.error.unwrap_or_default();
        assert!(why.contains("refused") && why.contains(model), "{why}");
    };
    for (harness, model) in [
        (None, "gemini-4-neon-high"),
        (Some("codex"), "gemini-4-neon-high"),
        (Some("codex"), "Gemini 4 Neon"),
        (Some("antigravity"), "claude-opus-5-5"),
        (Some("antigravity"), "opus"),
        (Some("antigravity"), "gpt-6.1-sol"),
        (Some("antigravity"), "o4-mini"),
        // An older hub's turn names the model as its last harness took it:
        // in the Codex the node holds, never a Claude one.
        (None, "claude-opus-5-5"),
        (None, "sonnet"),
    ] {
        let (id, mut frame) = hub.turn_frame(&thread, "Run where it must not", None);
        if let HubFrame::StartTurn(order) = &mut frame {
            order.harness = harness.map(str::to_owned);
            order.model = Some(model.to_owned());
            order.auth = Some(TurnAuth::Account { grant: None });
        }
        refused(hub.order(&id, &frame).await, model);
        assert_eq!(row_of(&node, &thread), ("codex".to_owned(), None), "{harness:?} {model}: the row is left as it was");
        assert_eq!(run_auth(&node, &thread), None, "{harness:?} {model}: nothing put on an account");
    }
    assert_eq!(prompts(&log), 0, "no turn began");
    // A row an older node left wedged (Codex beside Gemini): an older hub's
    // turn naming no model is refused on the row's own.
    {
        let db = rusqlite::Connection::open(node.data.join("node.sqlite3")).unwrap();
        db.execute("UPDATE threads SET model = 'gemini-4-neon-high' WHERE thread = ?1", [thread.as_str()]).unwrap();
    }
    let (id, mut frame) = hub.turn_frame(&thread, "From an older hub", None);
    if let HubFrame::StartTurn(order) = &mut frame {
        order.auth = Some(TurnAuth::Account { grant: None });
    }
    refused(hub.order(&id, &frame).await, "gemini-4-neon-high");
    assert_eq!(run_auth(&node, &thread), None);
    // Said in a harness that runs any provider's models, it runs, and the
    // row heals to it.
    let applied = turn_in(&hub, &thread, "In the stand-in", Some(STAND_IN)).await;
    assert!(applied.ok, "{:?}", applied.error);
    assert_eq!(hub.turns_ended(&thread, 1, SOON).await, [TurnOutcome::Completed]);
    assert_eq!(row_of(&node, &thread), (STAND_IN.to_owned(), None), "moved naming no model: the last harness's model is cleared, never kept beside the new harness");
    node.stop();
}
