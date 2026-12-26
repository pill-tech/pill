//! A steer's own image files (`Steer::attachments`) reach the agent with it,
//! whatever its steering: a step-boundary agent reads them with the steer in
//! its running turn; a turn-boundary agent (Antigravity) has the steer held
//! for the turn's end, and the run that then begins carries them, its prompt
//! naming them once.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_doc::SessionCommandPayload;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode};

const CHAT: &str = "chat-steer-attachments";

/// What the agent was given: each run's prompt and files, and each steer's
/// it read in a running turn.
#[derive(Default)]
struct Seen {
    runs: Mutex<Vec<(String, Vec<String>)>>,
    steers: Mutex<Vec<(String, Vec<String>)>>,
}

/// An agent whose every turn runs until the test ends it, reading steers
/// from its mailbox meanwhile when its steering is not the turn's boundary.
struct Agent {
    mode: SteeringMode,
    seen: Arc<Seen>,
    ends: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<()>>>,
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Attachments"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        self.mode
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.seen.runs.lock().unwrap().push((request.prompt.clone(), request.attachments.clone()));
        let (seen, ends) = (self.seen.clone(), self.ends.clone());
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let _ = tx
                .send(Ok(AgentEvent::SessionStarted {
                    harness: HarnessId::Mock,
                    model: "mock-1".into(),
                    tools: vec![],
                    cwd: request.cwd.clone(),
                    session_id: "sess-attachments".into(),
                    assistant_message_id: format!("a-{}", request.prompt.len()),
                }))
                .await;
            let mut ends = ends.lock().await;
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => break,
                    _ = ends.recv() => break,
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { break };
                        seen.steers.lock().unwrap().push((steer.prompt.clone(), steer.attachments.clone()));
                        let _ = tx.send(Ok(AgentEvent::Steered { assistant_message_id: None, next_assistant_message_id: None, message_id: None })).await;
                    }
                }
            }
            let _ = tx
                .send(Ok(AgentEvent::Done { status: DoneStatus::Completed, result: None, error: None, session_id: Some("sess-attachments".into()) }))
                .await;
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|event| (event, rx)) }).boxed())
    }
}

struct Fixture {
    core: EngineCore,
    seen: Arc<Seen>,
    ends: mpsc::UnboundedSender<()>,
}

impl Fixture {
    async fn new(mode: SteeringMode) -> Self {
        let path = tempfile::tempdir().unwrap().keep();
        let (ends, rx) = mpsc::unbounded_channel();
        let seen = Arc::new(Seen::default());
        let registry = HarnessRegistry::new();
        registry.register(Arc::new(Agent { mode, seen: seen.clone(), ends: Arc::new(tokio::sync::Mutex::new(rx)) }));
        let core = EngineCore::assemble(&path.join("data"), Arc::new(registry), HarnessId::Mock, None).expect("engine core assembles");
        core.sessions.set_no_ipc_port();
        let client = zeron_rpc::memory_client(core.rpc_service());
        client
            .call(zeron_rpc::methods::MUTATE, serde_json::json!({ "op": "createChat", "chatId": CHAT, "deviceId": core.device_id }))
            .await
            .expect("createChat");
        core.workspace.rename_chat(CHAT, "Pre-titled").expect("rename chat");
        Fixture { core, seen, ends }
    }

    fn run_with(&self, prompt: &str) -> Option<(String, Vec<String>)> {
        self.seen.runs.lock().unwrap().iter().find(|(p, _)| p.contains(prompt) && !p.contains("word title")).cloned()
    }

    fn steer(&self, id: &str, prompt: &str, attachments: &[&str]) {
        self.core
            .doc_host
            .queue_command(
                CHAT,
                SessionCommandPayload::Steer {
                    prompt: prompt.into(),
                    prompt_prefix: None,
                    message_id: Some(id.into()),
                    only_if_running: false,
                    keep_if_orphaned: false,
                    non_preemptive: false,
                    attachments: attachments.iter().map(|p| (*p).to_owned()).collect(),
                },
            )
            .expect("queue steer");
    }

    async fn opening(&self) {
        self.core.doc_host.queue_message(CHAT, "opening", Vec::new()).expect("queue opening");
        wait_for(|| self.run_with("opening").is_some(), "the opening turn").await;
        wait_for(|| self.core.sessions.turn_in_flight(CHAT), "the opening turn to run").await;
    }
}

async fn wait_for<F: FnMut() -> bool>(mut predicate: F, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

/// The node's own list of the files, as `pill-node` writes it.
const NODE_LIST: &str = "Attached images (local files): /staged/a.png, /staged/b.jpg";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_boundary_agent_gets_a_held_steers_files_on_the_next_run() {
    let f = Fixture::new(SteeringMode::TurnBoundary).await;
    f.opening().await;
    let prompt = format!("and these\n\n{NODE_LIST}");
    f.steer("m-held", &prompt, &["/staged/a.png", "/staged/b.jpg"]);
    // Held for the turn's end: the running turn reads nothing.
    wait_for(
        || f.core.doc_host.open(CHAT).ok().and_then(|h| h.doc().read_queue().ok()).is_some_and(|q| q.iter().any(|row| row.id == "m-held")),
        "the steer held in the queue",
    )
    .await;
    let row = f.core.doc_host.open(CHAT).unwrap().doc().read_queue().unwrap().into_iter().find(|row| row.id == "m-held").unwrap();
    assert_eq!(row.attachments, ["/staged/a.png", "/staged/b.jpg"], "its row keeps its files");
    assert!(f.seen.steers.lock().unwrap().is_empty());
    // The turn ends: the held steer is the next run, with its files.
    let _ = f.ends.send(());
    wait_for(|| f.run_with("and these").is_some(), "the held steer's run").await;
    let (given, files) = f.run_with("and these").unwrap();
    assert_eq!(files, ["/staged/a.png", "/staged/b.jpg"], "the run carries the steer's files");
    assert_eq!(given.matches("/staged/a.png").count(), 1, "named once, not listed again: {given}");
    assert!(!given.contains("open them to view"), "no second list: {given}");
    let _ = f.ends.send(());
    f.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_step_boundary_agent_reads_a_steers_files_in_its_running_turn() {
    let f = Fixture::new(SteeringMode::StepBoundary).await;
    f.opening().await;
    let prompt = format!("and these\n\n{NODE_LIST}");
    f.steer("m-live", &prompt, &["/staged/a.png", "/staged/b.jpg"]);
    wait_for(|| !f.seen.steers.lock().unwrap().is_empty(), "the steer read in the running turn").await;
    let (given, files) = f.seen.steers.lock().unwrap()[0].clone();
    assert!(given.contains("and these"), "{given}");
    assert_eq!(files, ["/staged/a.png", "/staged/b.jpg"]);
    // A steer with none brings none.
    f.steer("m-plain", "no files", &[]);
    wait_for(|| f.seen.steers.lock().unwrap().len() == 2, "the second steer").await;
    assert!(f.seen.steers.lock().unwrap()[1].1.is_empty());
    let _ = f.ends.send(());
    f.core.shutdown().await;
}
