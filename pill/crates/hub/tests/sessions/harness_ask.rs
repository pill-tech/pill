//! System jobs through the harness the member chose: the hub sends a
//! connected node `AskHarness` with the harness, the model as that harness
//! names it, the member's effort verbatim and the sign-in a thread's turn of
//! that harness gets, and takes the node's `HarnessAnswer` as the answer.
//! Memory is waited for as long as it takes; a node that goes away, a node
//! too old to run system jobs, and a harness's own failure each say why.
//!
//! Run with `cargo test -p pill-hub --test sessions harness_ask::`.

use crate::common;

use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::asker::{AskJob, Choice, InTurn, JobKind};
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_proto::wire::{AskHarness, HarnessAnswer, Heartbeat, HubFrame, JobProgress, NodeFrame, TurnAuth};
use pill_proto::{NodeId, Reaching};
use serde_json::json;

const T0: i64 = 1_900_000_000_000;

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    clock: Arc<ManualClock>,
}

async fn start(name: &str) -> Started {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("claude-code");
    Started { _scratch: scratch, hub, member, clock }
}

fn pair(started: &mut Started, n: u8) -> (String, String) {
    let id = format!("nod_01JD00000000000000000000{n:02}");
    let key = format!("the-key-of-node-{n}");
    started.member.done("node.pair", json!({ "id": id, "name": format!("machine {n}"), "public_key": pill_hub::keys::digest(&key) }));
    (id, key)
}

fn open_work() -> Vec<Reaching> {
    vec![Reaching::work(pill_proto::ReachCtx { project: Some(pill_proto::ProjectId::parse("prj_01JD0000000000000000000021").unwrap()), ..Default::default() })]
}

fn job(kind: JobKind, effort: Option<&str>) -> (JobKind, Choice) {
    (kind, Choice::named("claude-code", "test-model-x", effort))
}

async fn cancelled(node: &mut StandIn) -> String {
    node.until("a job's cancel", |frame| match frame {
        HubFrame::CancelAsk(cancel) => Some(cancel.id.clone()),
        _ => None,
    })
    .await
}

/// Asks in a task of its own, as the hub's callers do.
fn ask(hub: &Hub, (kind, choice): (JobKind, Choice), prompt: &str) -> tokio::task::JoinHandle<Result<pill_hub::asker::Asked, String>> {
    let asker = hub.asker.clone();
    let prompt = prompt.to_owned();
    tokio::spawn(async move { asker.ask(AskJob { kind, choice, system: "Answer from the evidence.", prompt: &prompt, required: &open_work() }).await })
}

async fn asked(node: &mut StandIn) -> AskHarness {
    node.until("a system job", |frame| match frame {
        HubFrame::AskHarness(ask) => Some(ask.clone()),
        _ => None,
    })
    .await
}

/// Waits until `look` holds, looking every 10 ms.
async fn until_so(what: &str, look: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !look() {
        assert!(Instant::now() < deadline, "waited 10 s for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Waits until the hub says `node` is connected and runs system jobs, and
/// all its welcome brings is on its way to it, ahead of any job asked from
/// here on. Its settings are sent after its welcome; settings that came
/// behind a job would be answered by the node while it is to be silent, and
/// it would be heard from.
async fn wait_connected(hub: &Hub, node: &mut StandIn) {
    let id = node.node.clone();
    said_connected_when(hub, &id, "harness_ask_bare", |nodes| nodes.says(&id, "harness_ask_bare")).await;
    // Its frames are read only once the hub has sent it all of its welcome.
    beats(hub, node).await;
    // Whatever the record's changes before this have the runner send it.
    hub.settle().await;
}

/// Memory goes to the node that has the harness, with the model, the
/// member's effort as set (one no catalog lists) and the sign-in of a
/// thread's turn; the node's answer is Memory's answer, however long it
/// took.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn memory_runs_on_the_chosen_harness_at_the_members_effort_and_is_waited_for() {
    let mut started = start("ask-memory").await;
    let (id, key) = pair(&mut started, 1);
    let hub = &started.hub;
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), &id, &key, &["claude-code"]).await;
    wait_connected(hub, &mut node).await;
    // Naming's wait shortened: Memory's is not touched by it.
    hub.asker.within_for_tests(JobKind::Naming, Duration::from_secs(1));

    let pending = ask(hub, job(JobKind::Memory, Some("ultrathink")), "Question: what is the dog called?");
    let frame = asked(&mut node).await;
    assert_eq!(frame.harness, "claude-code");
    assert_eq!(frame.model.as_deref(), Some("test-model-x"));
    assert_eq!(frame.effort.as_deref(), Some("ultrathink"), "the member's effort, verbatim");
    assert_eq!(frame.system, "Answer from the evidence.");
    assert!(frame.prompt.contains("what is the dog called"));
    assert!(matches!(frame.auth, TurnAuth::Account { .. }), "signed in as a thread's turn of claude-code is: {:?}", frame.auth);
    assert!(frame.token.is_none(), "a token only for a job through the gateway");
    assert!(frame.id.starts_with("ask:memory:"), "{}", frame.id);
    // Slower than Naming may take: still waited for.
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(!pending.is_finished(), "Memory has no deadline of its own");
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Milo.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let answered = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap();
    assert_eq!(answered.text, "Milo.");
    assert_eq!(answered.by(), "harness:claude-code/test-model-x");
    assert_eq!(answered.node.as_str(), id);
    assert!(hub.nodes.asks().is_empty(), "nobody waits any longer");

    // Naming, unanswered, is given up on within its time, and says so.
    let pending = ask(hub, job(JobKind::Naming, None), "<message>\nfix the login\n</message>");
    let frame = asked(&mut node).await;
    assert!(frame.id.starts_with("ask:naming:"), "{}", frame.id);
    assert_eq!(frame.effort, None, "no effort set: none sent, the harness's own");
    let why = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.contains("gave no answer within 1 s"), "{why}");
    // Given up on, the job is stopped on its node: no harness runs on for nobody.
    assert_eq!(cancelled(&mut node).await, frame.id);
    assert!(hub.nodes.asks().is_empty());

    // The harness's own failure is the reason given, with who failed.
    let pending = ask(hub, job(JobKind::Memory, Some("high")), "Question: again?");
    let frame = asked(&mut node).await;
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: None, error: Some("401 from the provider".into()), node_trouble: false, ..Default::default() })).await;
    let why = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.contains("claude-code (test-model-x)") && why.contains("401 from the provider"), "{why}");
    node.close().await;
}

/// A node that goes away while Memory waits fails it at once, with why;
/// with no node at all, or none new enough, the job says so before it is
/// sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_goes_away_or_cannot_run_system_jobs_is_said() {
    let mut started = start("ask-gone").await;
    let hub_address = format!("ws://{}", started.hub.node_address());
    let why = started.hub.asker.ask(AskJob { kind: JobKind::Memory, choice: job(JobKind::Memory, None).1, system: "s", prompt: "p", required: &open_work() }).await.unwrap_err();
    assert!(why.contains("no node is connected"), "{why}");

    // A node of an older pill: connected, but it cannot run them.
    let (old_id, old_key) = pair(&mut started, 2);
    let (old, _) = StandIn::welcomed(&hub_address, &old_id, &old_key).await;
    said_connected(&started.hub, &NodeId::parse(&old_id).unwrap()).await;
    let why = started.hub.asker.ask(AskJob { kind: JobKind::Memory, choice: job(JobKind::Memory, None).1, system: "s", prompt: "p", required: &open_work() }).await.unwrap_err();
    assert!(why.contains("update pill there"), "{why}");
    old.close().await;

    let (id, key) = pair(&mut started, 3);
    let mut node = StandIn::welcomed_asking(&hub_address, &id, &key, &["claude-code"]).await;
    wait_connected(&started.hub, &mut node).await;
    let pending = ask(&started.hub, job(JobKind::Memory, None), "Question: who?");
    let _frame = asked(&mut node).await;
    node.close().await;
    let why = tokio::time::timeout(Duration::from_secs(20), pending).await.expect("told at once, not left waiting").unwrap().unwrap_err();
    assert!(why.contains("went away"), "{why}");
    assert!(started.hub.nodes.asks().is_empty());
}

/// Whoever asked going away (the client's line closed mid-Memory, an outer
/// deadline) stops the job on its node; an answered job is never cancelled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_nobody_waits_for_is_stopped_on_its_node() {
    let mut started = start("ask-dropped").await;
    let (id, key) = pair(&mut started, 1);
    let hub = &started.hub;
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), &id, &key, &["claude-code"]).await;
    wait_connected(hub, &mut node).await;
    let pending = ask(hub, job(JobKind::Memory, None), "Question: who?");
    let frame = asked(&mut node).await;
    pending.abort();
    assert_eq!(cancelled(&mut node).await, frame.id, "the dropped wait tells the node");
    for _ in 0..200 {
        if hub.nodes.asks().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(hub.nodes.asks().is_empty(), "nobody waits");
    node.close().await;
}

/// A paused node is never sent a job; with no harness named, the job goes
/// to the first harness that can run it now; with none, each says why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paused_node_takes_no_job_and_an_unnamed_harness_falls_to_one_that_can() {
    let mut started = start("ask-paused").await;
    let (id, key) = pair(&mut started, 1);
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", started.hub.node_address()), &id, &key, &["claude-code"]).await;
    wait_connected(&started.hub, &mut node).await;
    // Not named: Codex first (no node has it), then Claude Code.
    let choice = Choice { candidates: vec!["codex".into(), "claude-code".into()], ..Choice::named("codex", "test-model-x", None) };
    let pending = ask(&started.hub, (JobKind::Memory, choice.clone()), "Question: who?");
    let frame = asked(&mut node).await;
    assert_eq!(frame.harness, "claude-code", "the first that can run it");
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Milo.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let answered = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap();
    assert_eq!(answered.harness, "claude-code");
    // Paused: it takes no job, and why is said, for every harness tried.
    started.member.done("node.pause", json!({ "node": id }));
    let mut why = String::new();
    for _ in 0..200 {
        why = started.hub.asker.ask(AskJob { kind: JobKind::Memory, choice: choice.clone(), system: "s", prompt: "p", required: &open_work() }).await.unwrap_err();
        if why.contains("paused") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(why.contains("on any harness that runs it") && why.contains("codex:") && why.contains("claude-code:") && why.contains("(paused)"), "{why}");
    // Resumed, it takes them again.
    started.member.done("node.resume", json!({ "node": id }));
    let pending = ask(&started.hub, job(JobKind::Memory, None), "Question: again?");
    let frame = asked(&mut node).await;
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Rex.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap().text, "Rex.");
    node.close().await;
}

/// A heartbeat from `node`, taken in by the hub before this returns, as is
/// all the node sent before it: it is heard from now, by the hub's clock.
async fn beats(hub: &Hub, node: &mut StandIn) {
    beats_saying(hub, node, Heartbeat::default()).await;
}

/// [`beats`], the heartbeat saying what `beat` does. Its time is its own, so
/// that it is told from every one before it.
async fn beats_saying(hub: &Hub, node: &mut StandIn, beat: Heartbeat) {
    static BEATS: AtomicI64 = AtomicI64::new(T0);
    let at = BEATS.fetch_add(1, Ordering::Relaxed);
    node.send(&NodeFrame::Heartbeat(Heartbeat { at, ..beat })).await;
    until_so("the heartbeat, read by the hub", || hub.nodes.beat(&node.node).is_some_and(|(_, beat)| beat.at == at)).await;
}

/// Time for the hub to look, several times over, at how silent each node is
/// (every 50 ms here) while its clock stands still: a try it would wrongly
/// give up on is given up on before this returns.
async fn looked_at() {
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// 61 s of the hub's clock with `busy` silent and `other` heard from half
/// way: a try on `busy` stalls past the 60 s limit, and `other` is not
/// already silent when the next try is picked. What `busy` sent before is
/// read before the clock moves: read after, it would be heard from then.
async fn stall_keeping(hub: &Hub, clock: &ManualClock, busy: &mut StandIn, other: &mut StandIn) {
    beats(hub, busy).await;
    clock.advance(31_000);
    beats(hub, other).await;
    clock.advance(30_000);
}

async fn answers(node: &mut StandIn, id: &str, text: Option<&str>, error: Option<&str>) {
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: id.to_owned(), text: text.map(str::to_owned), error: error.map(str::to_owned), node_trouble: false, ..Default::default() })).await;
}

/// B48 follow-up (P2-2): a try that fails (the harness's own error, its
/// node gone) or stalls (its node silent past the limit) is stopped on its
/// node and the job goes to the next candidate harness, never back to a
/// node it stalled on; a node still heard from is never given up on,
/// however long its harness takes; when every one fails, each is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_or_stalled_try_fails_over_to_the_next_harness_and_every_failure_is_said() {
    let mut started = start("ask-failover").await;
    started.member.harness("codex");
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["codex"]).await;
    wait_connected(hub, &mut two).await;
    let both = Choice { candidates: vec!["claude-code".into(), "codex".into()], ..Choice::named("claude-code", "test-model-x", None) };
    let within = Duration::from_secs(20);

    // The harness's own error: the next harness is asked, and its answer is the answer.
    let pending = ask(hub, (JobKind::Memory, both.clone()), "Question: who?");
    let first = asked(&mut one).await;
    assert_eq!(first.harness, "claude-code");
    answers(&mut one, &first.id, None, Some("401 from the provider")).await;
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "codex");
    assert_ne!(second.id, first.id, "each try its own job");
    answers(&mut two, &second.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str(), answered.node.as_str()), ("Milo.", "codex", id2.as_str()));
    assert!(hub.nodes.asks().is_empty());

    // Heard from, a try is waited for however long it takes: never stalled.
    let pending = ask(hub, (JobKind::Memory, both.clone()), "Question: who now?");
    let first = asked(&mut one).await;
    for _ in 0..4 {
        clock.advance(50_000);
        beats(hub, &mut one).await;
        beats(hub, &mut two).await;
        looked_at().await;
    }
    assert!(!pending.is_finished(), "a node still heard from is waited for: 200 s and on");
    // Then silent past the limit: stalled, stopped on its node, and the next harness answers.
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    assert_eq!(cancelled(&mut one).await, first.id, "the stalled try is stopped on its node");
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "codex");
    answers(&mut two, &second.id, Some("Rex."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str()), ("Rex.", "codex"));

    // Every one fails: each failure is said, in order, naming its harness.
    beats(hub, &mut one).await;
    let pending = ask(hub, (JobKind::Memory, both.clone()), "Question: and now?");
    let first = asked(&mut one).await;
    answers(&mut one, &first.id, None, Some("401 from the provider")).await;
    let second = asked(&mut two).await;
    answers(&mut two, &second.id, None, Some("over its usage limit")).await;
    let why = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.starts_with("Memory cannot run test-model-x on any harness that runs it: "), "{why}");
    let (a, b) = (why.find("claude-code (test-model-x) on machine 1: 401 from the provider").expect(&why), why.find("codex (test-model-x) on machine 2: over its usage limit").expect(&why));
    assert!(a < b, "in the order tried: {why}");

    // The node gone mid-try: the next harness answers.
    let pending = ask(hub, (JobKind::Memory, both.clone()), "Question: last?");
    let _first = asked(&mut one).await;
    one.close().await;
    let second = asked(&mut two).await;
    answers(&mut two, &second.id, Some("Bo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str()), ("Bo.", "codex"));
    assert!(hub.nodes.asks().is_empty());
    two.close().await;
}

/// B48 follow-up, Review 1 P2-A and Minor 1: a node busy sending frames
/// sends no heartbeat between them, and is heard from all the same: a try
/// on it is never stalled while anything comes from it, however long. Once
/// it does fall silent, the try stalls there, and that node is never sent
/// another of the job's tries, though it has the next harness too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_streaming_frames_is_never_stalled_and_one_that_stalled_is_not_tried_again() {
    let mut started = start("ask-streaming").await;
    started.member.harness("codex");
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    let address = format!("ws://{}", hub.node_address());
    // Node one connects first, so it is picked first for either harness.
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code", "codex"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["codex"]).await;
    wait_connected(hub, &mut two).await;
    let both = Choice { candidates: vec!["claude-code".into(), "codex".into()], ..Choice::named("claude-code", "test-model-x", None) };

    let pending = ask(hub, (JobKind::Memory, both), "Question: who?");
    let first = asked(&mut one).await;
    assert_eq!(first.harness, "claude-code");
    // 200 s of the hub's clock with pieces streaming from it and never a
    // heartbeat: heard from, never stalled.
    let streaming = pill_proto::ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    for seq in 1..=4 {
        clock.advance(50_000);
        one.send(&NodeFrame::Entry(text_piece(&streaming, seq, seq, false, "still writing"))).await;
        let now = clock.now();
        until_so("the piece, read by the hub", || hub.nodes.heard(&one.node) == Some(now)).await;
        beats(hub, &mut two).await;
        looked_at().await;
    }
    assert!(!pending.is_finished(), "a node still sending frames is waited for, heartbeat or not");
    // Then nothing at all past the limit: stalled, stopped on its node.
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    assert_eq!(cancelled(&mut one).await, first.id);
    // The next harness goes to node two: node one has it too, and was
    // picked first so far, but it stalled on this job.
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "codex");
    answers(&mut two, &second.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str(), answered.node.as_str()), ("Milo.", "codex", id2.as_str()));
    assert!(hub.nodes.asks().is_empty());
    one.close().await;
    two.close().await;
}

/// #1870 P2-B: a try whose node stalled or went away is tried again with
/// the same harness on the next connected node that has it, each harness
/// once on each node. When every node that has a harness stalled, each
/// failure is said, and a later harness whose only node stalled says that
/// node was set aside, never that no node has it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_stalls_or_goes_away_has_the_same_harness_tried_on_the_next_node() {
    let mut started = start("ask-same-harness").await;
    started.member.harness("codex");
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    let address = format!("ws://{}", hub.node_address());
    // Node one connects first, so it is picked first; only it has codex.
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code", "codex"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["claude-code"]).await;
    wait_connected(hub, &mut two).await;
    let within = Duration::from_secs(20);

    // The member's harness alone, its node stalls: the same harness on node two answers.
    let pending = ask(hub, job(JobKind::Memory, None), "Question: who?");
    let first = asked(&mut one).await;
    assert_eq!(first.harness, "claude-code");
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    assert_eq!(cancelled(&mut one).await, first.id, "the stalled try is stopped on its node");
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code", "the same harness, on the next node that has it");
    assert_ne!(second.id, first.id);
    answers(&mut two, &second.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str(), answered.node.as_str()), ("Milo.", "claude-code", id2.as_str()));
    assert!(hub.nodes.asks().is_empty());

    // Every node that has claude-code stalls, each tried once; codex's only
    // node stalled on this job, so codex is said set aside, not missing.
    beats(hub, &mut one).await;
    let both = Choice { candidates: vec!["claude-code".into(), "codex".into()], ..Choice::named("claude-code", "test-model-x", None) };
    let pending = ask(hub, (JobKind::Memory, both), "Question: and now?");
    let first = asked(&mut one).await;
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    assert_eq!(cancelled(&mut one).await, first.id);
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code");
    clock.advance(61_000);
    assert_eq!(cancelled(&mut two).await, second.id);
    let why = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.starts_with("Memory cannot run test-model-x on any harness that runs it: "), "{why}");
    let (a, b) = (
        why.find("claude-code (test-model-x) on machine 1 stalled: its node said nothing for 60 s").expect(&why),
        why.find("claude-code (test-model-x) on machine 2 stalled: its node said nothing for 60 s").expect(&why),
    );
    assert!(a < b, "in the order tried: {why}");
    assert_eq!(why.matches("claude-code (test-model-x) on").count(), 2, "each node tried once: {why}");
    assert!(why.contains("codex: the only connected node that has codex, machine 1, was set aside for this job: stalled: said nothing for 60 s"), "{why}");
    assert!(!why.contains("not installed"), "{why}");
    assert!(hub.nodes.asks().is_empty());

    // The node gone mid-try: the same harness on the next node answers.
    beats(hub, &mut one).await;
    beats(hub, &mut two).await;
    let pending = ask(hub, job(JobKind::Memory, None), "Question: last?");
    let _first = asked(&mut one).await;
    one.close().await;
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code");
    answers(&mut two, &second.id, Some("Bo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.node.as_str()), ("Bo.", id2.as_str()));
    assert!(hub.nodes.asks().is_empty());
    two.close().await;
}

/// #1870 P2-C: a node heard from whose heartbeat says the job's run is
/// making progress is waited for however long the run takes; once a fresh
/// heartbeat says nothing has come from the run for the limit, the try
/// hung: it is stopped on its node, and the same harness answers on the
/// next node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_node_whose_job_makes_no_progress_fails_over_and_one_making_progress_never_does() {
    let mut started = start("ask-hung").await;
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    hub.asker.job_quiet_for_tests(Duration::from_secs(300));
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["claude-code"]).await;
    wait_connected(hub, &mut two).await;

    let pending = ask(hub, job(JobKind::Memory, None), "Question: who?");
    let first = asked(&mut one).await;
    let beat = |id: &str, running_ms: u64, quiet_ms: u64, heard: bool| {
        Heartbeat { every_ms: Some(15_000), jobs: vec![JobProgress { id: id.to_owned(), running_ms, quiet_ms, heard }], ..Heartbeat::default() }
    };
    // 400 s of the hub's clock, past the quiet limit, its run saying
    // something all along: waited for, never cut.
    for n in 1..=8u64 {
        clock.advance(50_000);
        beats_saying(hub, &mut one, beat(&first.id, n * 50_000, 2_000, true)).await;
        beats(hub, &mut two).await;
        looked_at().await;
    }
    assert!(!pending.is_finished(), "a run still making progress is waited for, however long");
    // Its node still beats, but nothing at all has come from its run for
    // past the limit: hung, stopped on its node, the same harness on node two.
    clock.advance(15_000);
    beats_saying(hub, &mut one, beat(&first.id, 415_000, 301_000, false)).await;
    assert_eq!(cancelled(&mut one).await, first.id, "the hung try is stopped on its node");
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code");
    answers(&mut two, &second.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.node.as_str()), ("Milo.", id2.as_str()));
    assert!(hub.nodes.asks().is_empty());

    // Hung is the harness on that node, not the node: the next job still
    // goes to node one, first connected.
    let pending = ask(hub, job(JobKind::Memory, None), "Question: again?");
    let third = asked(&mut one).await;
    answers(&mut one, &third.id, Some("Rex."), None).await;
    let answered = tokio::time::timeout(Duration::from_secs(20), pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.node.as_str()), ("Rex.", id1.as_str()));
    one.close().await;
    two.close().await;
}

/// The node's own answer that it cannot run the job: it is stopping.
async fn stopping(node: &mut StandIn, id: &str) {
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: id.to_owned(), error: Some("this machine's node is stopping".into()), node_trouble: true, ..HarnessAnswer::default() })).await;
}

/// #2172 P2-1 and Minor 1: a node that answers with its own trouble (it is
/// stopping) has the same harness tried on the next node at once, the one
/// candidate the member named included. That, like a run that hung, sets
/// aside only the harness on that node: once the same harness fails of its
/// own on the next node, the next harness still goes to the first node, on
/// the same job.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nodes_own_trouble_or_hung_run_sets_aside_only_that_harness_there() {
    let mut started = start("ask-node-trouble").await;
    started.member.harness("codex");
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    hub.asker.job_quiet_for_tests(Duration::from_secs(300));
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code", "codex"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["claude-code"]).await;
    wait_connected(hub, &mut two).await;
    let within = Duration::from_secs(20);

    // The member's harness alone: node one stops mid-job, the same harness answers on node two.
    let pending = ask(hub, job(JobKind::Memory, None), "Question: who?");
    let first = asked(&mut one).await;
    stopping(&mut one, &first.id).await;
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code", "the same harness, on the next node, without waiting for the line to close");
    answers(&mut two, &second.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.node.as_str()), ("Milo.", id2.as_str()));

    let both = Choice { candidates: vec!["claude-code".into(), "codex".into()], ..Choice::named("claude-code", "test-model-x", None) };
    // Stopping: claude-code set aside on node one, fails of its own on node
    // two, and codex still goes to node one on this very job.
    let pending = ask(hub, (JobKind::Memory, both.clone()), "Question: stopping?");
    let first = asked(&mut one).await;
    stopping(&mut one, &first.id).await;
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code");
    answers(&mut two, &second.id, None, Some("401 from the provider")).await;
    let third = asked(&mut one).await;
    assert_eq!(third.harness, "codex", "node one is set aside for claude-code alone");
    answers(&mut one, &third.id, Some("Rex."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str(), answered.node.as_str()), ("Rex.", "codex", id1.as_str()));

    // Hung: the same, on the same job.
    let pending = ask(hub, (JobKind::Memory, both), "Question: hung?");
    let first = asked(&mut one).await;
    let hung = Heartbeat { at: T0, every_ms: Some(15_000), jobs: vec![JobProgress { id: first.id.clone(), running_ms: 301_000, quiet_ms: 301_000, heard: false }], ..Heartbeat::default() };
    one.send(&NodeFrame::Heartbeat(hung)).await;
    assert_eq!(cancelled(&mut one).await, first.id);
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code");
    answers(&mut two, &second.id, None, Some("401 from the provider")).await;
    let third = asked(&mut one).await;
    assert_eq!(third.harness, "codex", "a hang sets aside the harness on that node, not the node");
    answers(&mut one, &third.id, Some("Bo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str(), answered.node.as_str()), ("Bo.", "codex", id1.as_str()));
    assert!(hub.nodes.asks().is_empty());
    one.close().await;
    two.close().await;
}

/// #2172 P2-2: a node connected first but already silent past its limit (a
/// machine asleep) is passed over at once: Memory and Naming each go
/// straight to the node that is heard from, with no wait on the silent one,
/// which is chosen again once it is heard from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_already_silent_is_passed_over_at_once_until_heard_from() {
    let mut started = start("ask-asleep").await;
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_millis(50));
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["claude-code"]).await;
    wait_connected(hub, &mut two).await;
    // Node one says nothing for 61 s; node two is heard from on the way.
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    let within = Duration::from_secs(10);

    // No clock moves from here: a try sent to node one would never end.
    let pending = ask(hub, job(JobKind::Memory, None), "Question: asleep?");
    let first = asked(&mut two).await;
    assert!(first.id.starts_with("ask:memory:"), "{}", first.id);
    answers(&mut two, &first.id, Some("Milo."), None).await;
    let answered = tokio::time::timeout(within, pending).await.expect("no wait on the silent node").unwrap().unwrap();
    assert_eq!(answered.node.as_str(), id2);
    let pending = ask(hub, job(JobKind::Naming, None), "<message>\nfix the login\n</message>");
    let naming = asked(&mut two).await;
    assert!(naming.id.starts_with("ask:naming:"), "{}", naming.id);
    answers(&mut two, &naming.id, Some("Fix the login"), None).await;
    let answered = tokio::time::timeout(within, pending).await.expect("no wait on the silent node").unwrap().unwrap();
    assert_eq!(answered.node.as_str(), id2);

    // Heard from again: chosen first again, and this is the first job it was ever sent.
    beats(hub, &mut one).await;
    let pending = ask(hub, job(JobKind::Memory, None), "Question: awake?");
    let third = asked(&mut one).await;
    assert!(third.prompt.contains("awake?"), "node one was never sent the jobs before: {}", third.prompt);
    answers(&mut one, &third.id, Some("Rex."), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!(answered.node.as_str(), id1);
    assert!(hub.nodes.asks().is_empty());
    one.close().await;
    two.close().await;
}

/// #2178 ruling Q1: a Naming try whose time runs out on a node that has
/// said nothing for its full limit is that node's stall, not its harness's
/// lateness: the same harness is tried on the next node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_naming_try_whose_time_runs_out_on_a_silent_node_is_the_nodes_stall() {
    let mut started = start("ask-naming-silent").await;
    let clock = started.clock.clone();
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    // Silence is looked at only when the try's time runs out: time enough
    // for the clock to be moved first, however loaded the machine.
    hub.asker.stall_for_tests(Duration::from_secs(60), Duration::from_secs(3600));
    hub.asker.within_for_tests(JobKind::Naming, Duration::from_secs(10));
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["claude-code"]).await;
    wait_connected(hub, &mut two).await;

    let pending = ask(hub, job(JobKind::Naming, None), "<message>\nfix the login\n</message>");
    let first = asked(&mut one).await;
    stall_keeping(hub, &clock, &mut one, &mut two).await;
    assert_eq!(cancelled(&mut one).await, first.id);
    let second = asked(&mut two).await;
    assert_eq!(second.harness, "claude-code", "the node's stall: the same harness on the next node");
    answers(&mut two, &second.id, Some("Fix the login"), None).await;
    let answered = tokio::time::timeout(Duration::from_secs(30), pending).await.unwrap().unwrap().unwrap();
    assert_eq!(answered.node.as_str(), id2);

    // A node heard from whose harness is late is the harness's lateness, as before.
    hub.asker.within_for_tests(JobKind::Naming, Duration::from_secs(2));
    beats(hub, &mut one).await;
    let pending = ask(hub, job(JobKind::Naming, None), "<message>\nagain\n</message>");
    let _late = asked(&mut one).await;
    let why = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.contains("gave no answer within 2 s"), "{why}");
    one.close().await;
    two.close().await;
}

/// The frames up to the next system job: the job, and the harnesses whose
/// grant the hub took back before it.
async fn revokes_then_asked(node: &mut StandIn) -> (Vec<String>, AskHarness) {
    let mut revoked = Vec::new();
    let frame = node
        .until("a system job", |frame| match frame {
            HubFrame::Grant(grant) if grant.revoked => {
                revoked.push(grant.harness.clone());
                None
            }
            HubFrame::AskHarness(ask) => Some(ask.clone()),
            _ => None,
        })
        .await;
    (revoked, frame)
}

/// #1426 follow-up: a system job whose harness's sign-in a member switched
/// off is refused on that harness with why (`grants::for_turn`), never run
/// on the node's own sign-in, and goes to the next candidate harness. What
/// the node may hold of the switched-off harness is taken back once, before
/// the job; the job asked again, with nothing out, sends no other revoke.
/// Switched on again, the job runs on that harness.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_on_a_switched_off_sign_in_is_refused_there_and_runs_on_the_next_harness() {
    let mut started = start("ask-switched-off").await;
    started.member.harness("codex");
    started.member.done(
        "account.add",
        json!({ "name": "Claude Max", "provider": "claude", "kind": "sign_in", "format": "", "address": "", "models": {} }),
    );
    started.member.done("account.turn_off", json!({ "account": "Claude Max" }));
    let (id, key) = pair(&mut started, 1);
    let mut node = StandIn::welcomed_asking(&format!("ws://{}", started.hub.node_address()), &id, &key, &["claude-code", "codex"]).await;
    wait_connected(&started.hub, &mut node).await;
    let both = Choice { candidates: vec!["claude-code".into(), "codex".into()], ..Choice::named("claude-code", "test-model-x", None) };

    // Refused on Claude Code, its grant taken back once; run on Codex.
    let pending = ask(&started.hub, (JobKind::Memory, both.clone()), "Question: who?");
    let (revoked, frame) = revokes_then_asked(&mut node).await;
    // Codex, on its node's own sign-in, has whatever the hub granted it taken back before every job, as ever.
    assert_eq!(revoked.iter().filter(|h| *h == "claude-code").count(), 1, "taken back once, before the job: {revoked:?}");
    assert_eq!(frame.harness, "codex", "the next harness");
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Milo.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    let answered = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.harness.as_str()), ("Milo.", "codex"));

    // Claude Code alone: refused with why, the member told how to fix it.
    let why = started.hub.asker.ask(AskJob { kind: JobKind::Memory, choice: job(JobKind::Memory, None).1, system: "s", prompt: "p", required: &open_work() }).await.unwrap_err();
    assert!(why.contains("Claude's sign-in `Claude Max` is switched off") && why.contains("Settings → Harnesses"), "{why}");

    // Asked again with nothing out: no other revoke before the job.
    let pending = ask(&started.hub, (JobKind::Memory, both), "Question: again?");
    let (revoked, frame) = revokes_then_asked(&mut node).await;
    assert!(!revoked.iter().any(|h| h == "claude-code"), "nothing out, and the node was told: {revoked:?}");
    assert_eq!(frame.harness, "codex");
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Rex.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap().harness, "codex");

    // On again: the job runs on Claude Code.
    started.member.done("account.turn_on", json!({ "account": "Claude Max" }));
    let pending = ask(&started.hub, job(JobKind::Memory, None), "Question: on?");
    let frame = asked(&mut node).await;
    assert_eq!(frame.harness, "claude-code");
    node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: frame.id.clone(), text: Some("Bo.".into()), error: None, node_trouble: false, ..Default::default() })).await;
    assert_eq!(tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap().harness, "claude-code");
    node.close().await;
}

/// Wave D2 follow-up (N1): a system job whose own model gives no answer
/// falls back on its role's next model ([`choices_for`]'s order), sent
/// with that fallback's model and its effort; the first to answer is the
/// answer, and when every one fails, each model's failure is said in the
/// order tried.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_fails_on_its_own_model_falls_back_on_the_next_at_its_effort() {
    let mut started = start("ask-fallbacks").await;
    started.member.harness("codex");
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["codex"]).await;
    wait_connected(hub, &mut two).await;
    let within = Duration::from_secs(20);
    let choices = || vec![Choice::named("claude-code", "test-model-x", Some("medium")), Choice::named("codex", "test-model-y", Some("xhigh"))];
    let in_turn = |prompt: &'static str| {
        let asker = hub.asker.clone();
        let choices = choices();
        tokio::spawn(async move { asker.ask_in_turn(JobKind::Naming, InTurn::of(choices), "Name it.", prompt, &open_work()).await })
    };

    // The own model fails: its fallback is asked, at the fallback's effort.
    let pending = in_turn("<message>\nfix the login\n</message>");
    let first = asked(&mut one).await;
    assert_eq!((first.model.as_deref(), first.effort.as_deref()), (Some("test-model-x"), Some("medium")));
    answers(&mut one, &first.id, None, Some("over its usage limit")).await;
    let second = asked(&mut two).await;
    assert_eq!((second.harness.as_str(), second.model.as_deref(), second.effort.as_deref()), ("codex", Some("test-model-y"), Some("xhigh")), "the fallback's model at its own effort");
    answers(&mut two, &second.id, Some("Login fix"), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!((answered.text.as_str(), answered.by()), ("Login fix", "harness:codex/test-model-y".to_owned()));

    // The own model answers: no fallback is asked.
    let pending = in_turn("<message>\nship it\n</message>");
    let first = asked(&mut one).await;
    answers(&mut one, &first.id, Some("Ship it"), None).await;
    let answered = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap();
    assert_eq!(answered.by(), "harness:claude-code/test-model-x");

    // Every one fails: each model's failure, in the order tried.
    let pending = in_turn("<message>\nagain\n</message>");
    let first = asked(&mut one).await;
    answers(&mut one, &first.id, None, Some("401 from the provider")).await;
    let second = asked(&mut two).await;
    answers(&mut two, &second.id, None, Some("over its usage limit")).await;
    let why = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap_err();
    assert!(why.starts_with("Naming gave no answer on its model or any fallback: on test-model-x: "), "{why}");
    let (a, b) = (why.find("401 from the provider").expect(&why), why.find("; then on test-model-y: ").expect(&why));
    assert!(a < b && why[b..].contains("over its usage limit"), "{why}");
    assert!(hub.nodes.asks().is_empty());

    // One choice alone fails as `ask` would by itself.
    let asker = hub.asker.clone();
    let pending = tokio::spawn(async move { asker.ask_in_turn(JobKind::Naming, InTurn::of(vec![Choice::named("claude-code", "test-model-x", None)]), "Name it.", "<message>\nx\n</message>", &open_work()).await });
    let first = asked(&mut one).await;
    answers(&mut one, &first.id, None, Some("401 from the provider")).await;
    let why = tokio::time::timeout(within, pending).await.unwrap().unwrap().unwrap_err();
    assert!(!why.contains("any fallback") && why.contains("401 from the provider"), "{why}");
    one.close().await;
    two.close().await;
}

/// Wave D2 follow-up (#3251 P2-1): each model Naming is asked on in turn
/// is given a window of its own ([`pill_hub::asker::window`]). An own model
/// that runs out its time leaves its fallback a whole window, not what is
/// left of one: the fallback's name, come after a single window has gone
/// by, is still the answer. Models that all run out their time end within
/// [`pill_hub::asker::IN_TURN_WINDOWS`] windows, however many there are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_own_model_that_runs_out_its_time_leaves_its_fallback_a_whole_window() {
    let mut started = start("ask-fallback-window").await;
    started.member.harness("codex");
    let (id1, key1) = pair(&mut started, 1);
    let (id2, key2) = pair(&mut started, 2);
    let hub = &started.hub;
    let address = format!("ws://{}", hub.node_address());
    let mut one = StandIn::welcomed_asking(&address, &id1, &key1, &["claude-code"]).await;
    wait_connected(hub, &mut one).await;
    let mut two = StandIn::welcomed_asking(&address, &id2, &key2, &["codex"]).await;
    wait_connected(hub, &mut two).await;
    let within = Duration::from_secs(2);
    hub.asker.within_for_tests(JobKind::Naming, within);
    let one_window = pill_hub::asker::window(within);
    let in_turn = |choices: Vec<Choice>| {
        let asker = hub.asker.clone();
        tokio::spawn(async move { asker.ask_in_turn(JobKind::Naming, InTurn::of(choices), "Name it.", "<message>\nfix the login\n</message>", &open_work()).await })
    };

    // The own model never answers: its time runs out, and its fallback is
    // asked; the fallback answers once a single window has gone by.
    let began = Instant::now();
    let pending = in_turn(vec![Choice::named("claude-code", "test-model-x", None), Choice::named("codex", "test-model-y", Some("low"))]);
    let first = asked(&mut one).await;
    let second = asked(&mut two).await;
    assert!(began.elapsed() >= within, "the fallback only once the own model's time ran out: {:?}", began.elapsed());
    assert_eq!(cancelled(&mut one).await, first.id, "the own model's try is stopped on its node");
    let late = (began + one_window + Duration::from_millis(500)).saturating_duration_since(Instant::now());
    tokio::time::sleep(late).await;
    assert!(!pending.is_finished(), "still waiting on the fallback past one window");
    answers(&mut two, &second.id, Some("Login fix"), None).await;
    let answered = tokio::time::timeout(Duration::from_secs(10), pending).await.unwrap().unwrap().unwrap();
    assert!(began.elapsed() > one_window, "answered past what one window gave: {:?}", began.elapsed());
    assert_eq!((answered.text.as_str(), answered.by()), ("Login fix", "harness:codex/test-model-y".to_owned()));

    // Four models, none answering: done within three windows, each model's
    // failure said in turn.
    let began = Instant::now();
    let pending = in_turn(vec![
        Choice::named("claude-code", "test-model-x", None),
        Choice::named("codex", "test-model-y", None),
        Choice::named("claude-code", "test-model-z", None),
        Choice::named("codex", "test-model-w", None),
    ]);
    let why = tokio::time::timeout(one_window * 4, pending).await.expect("bounded by its windows").unwrap().unwrap_err();
    let took = began.elapsed();
    assert!(took <= one_window * pill_hub::asker::IN_TURN_WINDOWS + Duration::from_millis(500), "{took:?}: {why}");
    assert!(why.starts_with("Naming gave no answer on its model or any fallback: on test-model-x: "), "{why}");
    for model in ["test-model-y", "test-model-z", "test-model-w"] {
        assert!(why.contains(&format!("; then on {model}: ")), "{model}: {why}");
    }
    one.close().await;
    two.close().await;
}
