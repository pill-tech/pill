//! A warm read-only consult's later turn (`ask::run_reading`, M1 #21720)
//! with an earlier run's tail already in its chat's journal as it is
//! queued: the tail is read past before the turn is queued (`drain_ready`),
//! never poisons or ends it early, and the turn settles with its own
//! answer, its warm session kept.
//!
//! In-process, a node of its own over the engine's stand-in harness, which
//! stands in for Claude Code here (`ask::run_reading_for_tests`): it opens
//! each run with its own `sessionStarted` (`ZERON_MOCK_PROMPT_LOG`) as a
//! real harness does, and asks leave before its command, which the turn
//! refuses. A process of its own: it sets `HOME` and the stand-in's knobs.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::free_port;
use pill_node::ask::{self, ReadOnlyHarness};
use pill_node::engine::{self, Engine, Options};
use pill_node::node::{Config, Ephemeral, Node, Shared};
use pill_node::sessions::Sessions;
use pill_node::store::Store;
use pill_proto::wire::{AskHarness, AskLane, Settings, TurnAuth};
use serde_json::{Value, json};

/// The engine's stand-in harness: it calls nothing outside.
const STAND_IN: &str = "mock";

/// What the earlier run's tail says: never the later turn's answer or reason.
const TAIL: &str = "the last turn's tail";

/// The most a turn may take here.
const TURN_LIMIT: Duration = Duration::from_secs(90);

fn config(data: &Path, engine_port: u16) -> Config {
    Config {
        data: data.to_path_buf(),
        hub: "ws://127.0.0.1:9".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(engine_port),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    }
}

/// A warm consult's turn on the stand-in: a new session, or `session`'s.
fn consult(id: &str, session: Option<String>) -> AskHarness {
    AskHarness {
        id: id.into(),
        harness: STAND_IN.into(),
        model: None,
        effort: None,
        system: "Answer from what you read in the folder.".into(),
        prompt: "What does the folder hold?".into(),
        auth: TurnAuth::Account { grant: None },
        api_models: Vec::new(),
        token: None,
        read_only_thread: None,
        lane: Some(AskLane::Consult),
        keep_session: true,
        session_id: session,
        session_thread: None,
    }
}

async fn turn(node: &Arc<Node>, ask: &AskHarness, folder: &Path) -> (Result<String, String>, Option<String>) {
    tokio::time::timeout(TURN_LIMIT, ask::run_reading_for_tests(node, ask, ReadOnlyHarness::Claude, folder.to_path_buf()))
        .await
        .unwrap_or_else(|_| panic!("the turn {} did not settle within {TURN_LIMIT:?}", ask.id))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_warm_turn_reads_past_the_last_runs_tail_and_settles_with_its_own_answer() {
    let root = std::env::temp_dir().join(format!("pill-node-ask-warm-tail-{}", uuid::Uuid::new_v4()));
    let (data, home, reads) = (root.join("data"), root.join("home"), root.join("reads"));
    for dir in [&data, &home, &reads] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(reads.join("README.md"), "A folder a consult reads.\n").unwrap();
    // SAFETY: this test binary runs this one test, before anything reads them.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(pill_node::harness_tools::REAL_HOME, &home);
        // Each run of the stand-in opens with its own `sessionStarted`.
        std::env::set_var("ZERON_MOCK_PROMPT_LOG", root.join("prompts.jsonl"));
    }

    let store = Store::open(&data.join("node.sqlite3")).unwrap();
    let port = free_port();
    let shared = Arc::new(Shared::open(config(&data, port), store, Settings::default()).unwrap());
    let options = Options { data_dir: data.join("engine"), port: Some(port), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
    let engine = Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
    let past = Sessions::open(&data).unwrap();
    let node = Arc::new(Node::new(shared, engine, past));

    // Turn N: a fresh warm session, its ask refused, its own answer.
    // What it asks lists a file as the engine lists its own: only words.
    let listed = "- pending://up-1/a.png\n\nAttached images (local files):\n- /x/abcd1234-b.png";
    let opening = AskHarness { prompt: format!("What does the folder hold?\n{listed}"), ..consult("turn-1", None) };
    let (first, session) = turn(&node, &opening, &reads).await;
    let answer = first.expect("turn one answers");
    assert!(answer.ends_with("Understood, I won't run it."), "turn one's answer: {answer:?}");
    let session = session.expect("turn one's session is kept warm");
    let chats = ask::leftover_chats(&data);
    assert_eq!(chats.len(), 1, "one warm session's chat: {chats:?}");
    let chat = chats[0].clone();
    assert!(!node.engine.turn_running(&chat), "turn one settled");

    // An earlier run's tail lands in the chat's journal after what turn N
    // read past: its own start, its error and its failed `done`, as a late
    // run would leave them. Read unread, it would open turn N+1's gate and
    // end it with this run's error.
    node.shared.set_ephemeral(&chat, Ephemeral { harness: STAND_IN.into(), system: "A run before the next turn.".into(), ..Ephemeral::default() });
    let tail = json!({
        "kind": "run",
        "messageId": "the-last-turns-tail",
        "request": {
            "prompt": format!("/error {TAIL}"),
            "harness": STAND_IN,
            "model": Value::Null,
            "reasoning": Value::Null,
            "cwd": reads.to_string_lossy(),
            // Not read-only: the engine holds a read-only run on the
            // stand-in to asking first, and this run asks nothing.
            "sandbox": "workspace-write",
            "autoApprove": true,
            "access": "full-access",
            "resume": Value::Null,
        },
    });
    node.engine.call(engine::CALL_COMMAND, json!({ "chatId": chat, "command": tail })).await.expect("the tail's run is queued");
    let mut journal = node.engine.journal(&chat, 0).expect("the chat's journal");
    let (mut said, mut ended) = (false, false);
    tokio::time::timeout(TURN_LIMIT, async {
        while !ended {
            let (_, event) = journal.next().await.expect("the engine is up");
            match event.get("type").and_then(Value::as_str) {
                Some("error") if event.get("message").and_then(Value::as_str) == Some(TAIL) => said = true,
                Some("done") if said => ended = true,
                _ => {}
            }
        }
    })
    .await
    .expect("the tail's run ends");
    drop(journal);
    for _ in 0..200 {
        if !node.engine.turn_running(&chat) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!node.engine.turn_running(&chat), "the tail's run settled");
    node.shared.forget_ephemeral(&chat);

    // Turn N+1 in the same session: the tail read past, its own answer.
    let (second, kept) = turn(&node, &consult("turn-2", Some(session.clone())), &reads).await;
    let second = second.unwrap_or_else(|why| panic!("turn two ended with no answer: {why}"));
    assert!(!second.contains(TAIL), "turn two's answer holds the tail: {second:?}");
    assert_eq!(second, answer, "turn two settles with its own answer");
    assert_eq!(kept, Some(session.clone()), "its session is kept warm still");
    assert_eq!(ask::leftover_chats(&data), vec![chat.clone()], "the same chat");

    // Each run was the stand-in's: turn N, the tail, turn N+1 (resumed).
    let prompts: Vec<Value> = std::fs::read_to_string(root.join("prompts.jsonl")).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    assert_eq!(prompts.len(), 3, "{prompts:?}");
    assert!(prompts[0]["resume"].is_null(), "turn one is a fresh session: {}", prompts[0]);
    let given = prompts[0]["prompt"].as_str().unwrap();
    assert!(given.contains("- `pending://up-1/a.png`"), "still said: {given}");
    assert_eq!(zeron_engine::uploads::pending_refs_in(given), Vec::<String>::new(), "{given}");
    assert_eq!(zeron_engine::uploads::attachment_lines_in(given), Vec::<String>::new(), "{given}");
    assert!(prompts[2]["resume"].is_string(), "turn two resumes its session: {}", prompts[2]);

    // Itm 01MA16NM M2: a later turn whose resumed harness session is gone
    // (the stand-in failing as Claude Code does once its transcript is
    // gone) is answered `warm_session_expired`, and the session is ended at
    // once: its chat and folder put away, and the next turn of it is gone
    // too, never run.
    let lost = AskHarness { system: String::new(), prompt: "/error No conversation found with session ID: s-1".into(), ..consult("turn-3", Some(session.clone())) };
    let (third, kept) = turn(&node, &lost, &reads).await;
    assert_eq!(third, Err(pill_proto::wire::WARM_SESSION_GONE.to_owned()), "turn three's lost resume");
    assert_eq!(kept, None, "no session kept");
    let prompts_after = |root: &Path| std::fs::read_to_string(root.join("prompts.jsonl")).unwrap().lines().count();
    assert_eq!(prompts_after(&root), 4, "turn three ran once");
    for _ in 0..200 {
        if ask::leftover_chats(&data).is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(ask::leftover_chats(&data).is_empty(), "the session's chat and folder are put away: {:?}", ask::leftover_chats(&data));
    let (fourth, kept) = turn(&node, &consult("turn-4", Some(session.clone())), &reads).await;
    assert_eq!((fourth, kept), (Err(pill_proto::wire::WARM_SESSION_GONE.to_owned()), None), "turn four: its session is gone");
    assert_eq!(prompts_after(&root), 4, "turn four never ran");

    ask::close_session(&node, &session);
    drop(node);
    let _ = std::fs::remove_dir_all(&root);
}
