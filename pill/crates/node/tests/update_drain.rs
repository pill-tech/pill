//! An update's drain (`update::drain_counting`) waits for the work a
//! restart would cut: a turn running, or agents a harness runs in the
//! background between turns (model work, as Claude Code's subagents). A
//! command or shell left running alone (a dev server) holds no model and
//! never holds an update back; the restart ends it, and its thread is told.
//!
//! In-process, a node of its own over the engine's stand-in harness, so the
//! drain is run on it directly. A process of its own: it sets `HOME` and the
//! stand-in's knobs.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pill_node::engine::{Engine, Options};
use pill_node::node::{Config, Node, Shared};
use pill_node::sessions::Sessions;
use pill_node::store::Store;
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{AskBefore, CreateThread, HubFrame, IdlePriority, KeepWarm, Settings, StartTurn, TurnMessage};
use pill_proto::{IdGen, MemberId, ThreadId};

/// The engine's stand-in harness: it calls nothing outside.
const STAND_IN: &str = "mock";
const SOON: Duration = Duration::from_secs(30);

fn config(data: &Path) -> Config {
    Config {
        data: data.to_path_buf(),
        hub: "ws://127.0.0.1:9".into(),
        key: "a-key".into(),
        node: None,
        engine_port: Some(0),
        engine_feed: "http://127.0.0.1:9".into(),
        heartbeat_ms: 15_000,
        key_file: None,
        stop_grace: Duration::from_secs(1),
        run_taken: Duration::from_secs(5),
        join: None,
    }
}

/// Apply an order as the hub's, and say whether the node did it.
async fn apply(node: &Arc<Node>, frame: HubFrame, id: &str) {
    let raw = serde_json::to_string(&frame).unwrap();
    pill_node::drive::apply(node, frame, raw).await;
    let done = node.store().done(id).unwrap();
    assert!(matches!(done, Some((true, _))), "the order {id} was not done: {done:?}");
}

async fn create(node: &Arc<Node>, thread: &ThreadId, id: &str) -> String {
    let frame = HubFrame::CreateThread(CreateThread {
        id: id.into(),
        thread: thread.clone(),
        title: id.into(),
        harness: STAND_IN.into(),
        model: None,
        folder: None,
        ask_before: AskBefore::Nothing,
        worktree: false,
        reads_only: false,
        moved: false,
        base: 0,
        folder_threads: Vec::new(),
    });
    apply(node, frame, id).await;
    node.store().thread(thread).unwrap().expect("the thread's row").chat
}

async fn start_turn(node: &Arc<Node>, thread: &ThreadId, member: &MemberId, id: &str, text: &str) {
    let frame = HubFrame::StartTurn(StartTurn {
        id: id.into(),
        thread: thread.clone(),
        message: TurnMessage { id: format!("message-{id}"), from: MessageFrom::Member { member: member.clone() }, text: text.into(), attachments: Vec::new(), mentions: Vec::new(), context: None, attachment_notes: None, files: Vec::new(), staged: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None, silent: false },
        opening: None,
        turn_rules: Vec::new(),
        harness: None,
        model: None,
        token: "a-token-for-the-test".into(),
        quiet_after_ms: None,
        isolated: None,
        fork: None,
        auth: None,
        api_models: Vec::new(),
        effort: None,
        model_options: serde_json::Map::new(),
        ask_before: None,
        reads_only: None,
        project: None,
        keep_warm: KeepWarm::Off,
        idle_priority: IdlePriority::Normal,
        skills: Vec::new(),
        mcp_servers: Vec::new(),
        host_access: false,
        slot_id: None,
        generation: None,
        handoff: None,
        fresh_session: false,
        rotation_brief: None,
        rotation_kind: None,
        folder_threads: None,
        compact: None,
    });
    apply(node, frame, id).await;
}

async fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + SOON;
    while !holds() {
        assert!(Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Run the drain on its own task, its counts kept.
fn drain(node: &Arc<Node>, bound: Duration) -> (tokio::task::JoinHandle<Duration>, Arc<Mutex<Vec<usize>>>) {
    let counts = Arc::new(Mutex::new(Vec::new()));
    let (node, said) = (node.clone(), counts.clone());
    let task = tokio::spawn(async move {
        let began = Instant::now();
        pill_node::update::drain_counting(&node, bound, &|active| said.lock().unwrap().push(active)).await;
        began.elapsed()
    });
    (task, counts)
}

/// A node of its own on `data`, over the stand-in harness. The engine binds
/// a port the system picks (0): one found free first and let go could be
/// taken before the engine binds it. The stand-in never calls it.
async fn open_node(data: &Path) -> Arc<Node> {
    let store = Store::open(&data.join("node.sqlite3")).unwrap();
    let shared = Arc::new(Shared::open(config(data), store, Settings::default()).unwrap());
    let options = Options { data_dir: data.join("engine"), port: Some(0), feed: "http://127.0.0.1:9".into(), forget: Vec::new() };
    let engine = Engine::start(options, shared.clone(), shared.clone()).await.unwrap();
    let past = Sessions::open(data).unwrap();
    Arc::new(Node::new(shared, engine, past))
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()
}

/// Each phase on a runtime of its own, ended before the stand-in's knobs
/// change for the next: no worker thread runs while the environment does.
#[test]
fn the_drain_waits_for_background_agents_and_never_for_commands_left_running() {
    let root = std::env::temp_dir().join(format!("pill-node-update-drain-{}", uuid::Uuid::new_v4()));
    let home = root.join("home");
    let (agents, commands) = (root.join("agents"), root.join("commands"));
    for dir in [&home, &agents, &commands] {
        std::fs::create_dir_all(dir).unwrap();
    }
    let agent_done = root.join("background-agent-done");
    // SAFETY: before any runtime or other thread of this test binary's one
    // test exists.
    unsafe {
        std::env::set_var("HOME", &home);
        std::env::set_var(pill_node::harness_tools::REAL_HOME, &home);
        std::env::set_var("ZERON_MOCK_DELAY_MS", "5");
        std::env::set_var("ZERON_MOCK_BACKGROUND_AGENT", &agent_done);
    }
    let mut ids = IdGen::new();
    let member: MemberId = ids.id(1);

    // A turn that ends with an agent of the harness's own still at work in
    // the background: no turn runs, yet the update waits for it.
    let first = runtime();
    first.block_on(async {
        let node = open_node(&agents).await;
        assert_eq!(node.active_work_count(), 0, "a node with nothing running");
        let scouting: ThreadId = ids.id(2);
        let chat = create(&node, &scouting, "create-scouting").await;
        start_turn(&node, &scouting, &member, "turn-scouting", "Scout the repo in the background").await;
        until("the turn over, its background agent at work", || !node.engine.turn_running(&chat) && node.engine.holds_model_work(&chat)).await;
        assert_eq!(node.active_work_count(), 1, "background model work counts");
        let (task, counts) = drain(&node, Duration::from_secs(60));
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert!(!task.is_finished(), "the drain let go while a background agent still worked");
        assert_eq!(counts.lock().unwrap().first(), Some(&1), "the drain says one thread still works");
        std::fs::write(&agent_done, b"").unwrap();
        let took = tokio::time::timeout(SOON, task).await.expect("the drain ends once the agent has").unwrap();
        assert!(took < Duration::from_secs(40), "drained at the agent's end, not the bound: {took:?}");
        assert!(!node.engine.holds_model_work(&chat));
        assert_eq!(node.active_work_count(), 0);
        node.engine.shutdown().await;
    });
    first.shutdown_timeout(Duration::from_secs(10));

    // A turn that leaves a command running in the background (`sleep 600`)
    // and ends: commands alone hold no model, and the drain never waits.
    // SAFETY: the first runtime is gone, and the next not yet made.
    unsafe {
        std::env::remove_var("ZERON_MOCK_BACKGROUND_AGENT");
        std::env::set_var("ZERON_MOCK_LONG_TOOL", "1");
        std::env::set_var("ZERON_MOCK_TOOL_SECS", "1");
    }
    let second = runtime();
    second.block_on(async {
        let node = open_node(&commands).await;
        let serving: ThreadId = ids.id(3);
        let chat = create(&node, &serving, "create-serving").await;
        start_turn(&node, &serving, &member, "turn-serving", "Start the dev server").await;
        until("the turn over, its command left running", || !node.engine.turn_running(&chat) && node.engine.holds_work(&chat)).await;
        assert!(!node.engine.holds_model_work(&chat), "a command left running is no model work");
        // The count is also what was last said to the hub, which the thread's
        // follower says a moment after the engine ends the turn. So wait for
        // the turn's end to be kept (nothing says it running after that) and
        // for the count to follow. A command that counted would hold it at one.
        until("a command left running never counts", || node.live_turns().unwrap().is_empty() && node.active_work_count() == 0).await;
        let (task, counts) = drain(&node, Duration::from_secs(60));
        let took = tokio::time::timeout(Duration::from_secs(5), task).await.expect("the drain never waits on a command left running").unwrap();
        assert!(took < Duration::from_secs(2), "{took:?}");
        assert!(counts.lock().unwrap().is_empty(), "nothing said to wait on: {:?}", counts.lock().unwrap());
        assert!(node.engine.holds_work(&chat), "and the command still runs");
        // Yet the restart ends it with its harness: its thread is told.
        assert_eq!(node.keep_interrupted_background(), 1, "the command the stop cuts is kept");
        let owed = node.store().ended_work(&serving).unwrap().expect("its next turn is told");
        assert!(owed.contains("> - mock-long-bg · sleep 600"), "{owed}");
        node.engine.shutdown().await;
    });
    second.shutdown_timeout(Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&root);
}
