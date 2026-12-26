//! What a host says before a message (`RunRequest::prompt_prefix`,
//! `Steer::prompt_prefix`) reaches a driver that takes it apart as it was
//! sent, on a run, a steer and a warm follow-up; any other driver gets the
//! one text the two make, as before prefixes were. The transcript keeps that
//! one text, once, for every replay of it.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_doc::{MessagePart, MessageRole, SessionCommandPayload};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SteeringMode,
};

const CHAT: &str = "chat-prompt-prefix";
const FRAMING: &str =
    "<pill_instructions>\nBe brief.\n</pill_instructions>\n\n[From Owner (member)]";

/// What an agent was given: a prompt's prefix, and the prompt.
type Given = (Option<String>, String);

/// How a test ends the turn in flight.
enum End {
    /// The turn alone: the agent stays up, parked, for the next message.
    Turn,
    /// The turn and the agent's process with it.
    Run,
}

fn done() -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some("sess-prefix".into()),
    }
}

/// An agent whose turns run until the test ends them, reading its mailbox
/// all the while.
struct Agent {
    apart: bool,
    mode: SteeringMode,
    runs: Arc<Mutex<Vec<Given>>>,
    steers: Arc<Mutex<Vec<Given>>>,
    ends: Arc<tokio::sync::Mutex<mpsc::UnboundedReceiver<End>>>,
}

#[async_trait]
impl Harness for Agent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Prefix"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        self.mode
    }
    fn takes_prompt_prefix(&self) -> bool {
        self.apart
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
        self.runs
            .lock()
            .unwrap()
            .push((request.prompt_prefix.clone(), request.prompt.clone()));
        let (steers, ends) = (self.steers.clone(), self.ends.clone());
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let _ = tx
                .send(Ok(AgentEvent::SessionStarted {
                    harness: HarnessId::Mock,
                    model: "mock-1".into(),
                    tools: vec![],
                    cwd: request.cwd.clone(),
                    session_id: "sess-prefix".into(),
                    assistant_message_id: "a-1".into(),
                }))
                .await;
            let mut ends = ends.lock().await;
            loop {
                tokio::select! {
                    _ = controls.interrupt.cancelled() => break,
                    end = ends.recv() => match end {
                        Some(End::Turn) => { let _ = tx.send(Ok(done())).await; }
                        Some(End::Run) | None => break,
                    },
                    steer = controls.steering.recv() => {
                        let Some(steer) = steer else { break };
                        steers.lock().unwrap().push((steer.prompt_prefix, steer.prompt));
                        let _ = tx.send(Ok(AgentEvent::Steered { assistant_message_id: None, next_assistant_message_id: None, message_id: steer.message_id })).await;
                    }
                }
            }
            let _ = tx.send(Ok(done())).await;
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        })
        .boxed())
    }
}

struct Fixture {
    core: EngineCore,
    runs: Arc<Mutex<Vec<Given>>>,
    steers: Arc<Mutex<Vec<Given>>>,
    ends: mpsc::UnboundedSender<End>,
}

impl Fixture {
    async fn new(apart: bool, mode: SteeringMode) -> Self {
        let path = tempfile::tempdir().unwrap().keep();
        let (ends, rx) = mpsc::unbounded_channel();
        let (runs, steers) = (Arc::default(), Arc::default());
        let registry = HarnessRegistry::new();
        registry.register(Arc::new(Agent {
            apart,
            mode,
            runs: Arc::clone(&runs),
            steers: Arc::clone(&steers),
            ends: Arc::new(tokio::sync::Mutex::new(rx)),
        }));
        let core = EngineCore::assemble(
            &path.join("data"),
            Arc::new(registry),
            HarnessId::Mock,
            None,
        )
        .expect("engine core assembles");
        core.sessions.set_no_ipc_port();
        let client = zeron_rpc::memory_client(core.rpc_service());
        client
            .call(zeron_rpc::methods::MUTATE, serde_json::json!({ "op": "createChat", "chatId": CHAT, "deviceId": core.device_id }))
            .await
            .expect("createChat");
        core.workspace
            .rename_chat(CHAT, "Pre-titled")
            .expect("rename chat");
        Fixture {
            core,
            runs,
            steers,
            ends,
        }
    }

    fn send(&self, command: serde_json::Value) {
        let command: SessionCommandPayload = serde_json::from_value(command).expect("a command");
        self.core
            .doc_host
            .queue_command(CHAT, command)
            .expect("queued");
    }

    async fn run(&self, id: &str, prefix: Option<&str>, prompt: &str) {
        let mut request = serde_json::json!({ "prompt": prompt, "harness": "mock", "model": null, "reasoning": null, "cwd": std::env::temp_dir(), "sandbox": "danger-full-access", "autoApprove": true, "resume": null });
        if let Some(prefix) = prefix {
            request["promptPrefix"] = prefix.into();
        }
        self.send(serde_json::json!({ "kind": "run", "messageId": id, "request": request }));
        wait_for(
            || self.core.sessions.turn_in_flight(CHAT) && !self.runs.lock().unwrap().is_empty(),
            "the run",
        )
        .await;
    }

    fn steer(&self, id: &str, prefix: &str, prompt: &str) {
        self.send(serde_json::json!({ "kind": "steer", "messageId": id, "promptPrefix": prefix, "prompt": prompt }));
    }

    /// Every message the transcript keeps, in order: its id and its text.
    fn messages(&self) -> Vec<(String, String)> {
        let entries = self
            .core
            .doc_host
            .open(CHAT)
            .unwrap()
            .doc()
            .read_entries()
            .unwrap();
        entries
            .into_iter()
            .filter(|entry| entry.role == MessageRole::User)
            .filter_map(|entry| {
                let text = entry.parts.into_iter().find_map(|part| match part {
                    MessagePart::Text { text, .. } => Some(text),
                    _ => None,
                })?;
                Some((entry.id, text))
            })
            .collect()
    }

    /// The transcript's text of message `id`.
    fn kept(&self, id: &str) -> Option<String> {
        self.messages()
            .into_iter()
            .find(|(kept, _)| kept == id)
            .map(|(_, text)| text)
    }

    /// The next turn as the node sends it, a run, into the agent still up
    /// from the turn before: what its mailbox was given. The transcript keeps
    /// both messages whole, each once.
    async fn follow_up_into_the_parked_agent(&self) -> Given {
        self.run("m-1", Some(FRAMING), "replay:seed").await;
        let _ = self.ends.send(End::Turn);
        wait_for(
            || !self.core.sessions.turn_in_flight(CHAT),
            "the first turn to end",
        )
        .await;
        assert!(self.core.sessions.has_run(CHAT), "the agent stays up");
        self.run("m-2", Some("[From Owner (member)]"), "replay:seed")
            .await;
        wait_for(|| self.steers.lock().unwrap().len() == 1, "the follow-up").await;
        assert_eq!(
            self.runs.lock().unwrap().len(),
            1,
            "no second process: its mailbox took it"
        );
        assert_eq!(
            self.messages(),
            [
                ("m-1".to_owned(), whole(FRAMING, "replay:seed")),
                (
                    "m-2".to_owned(),
                    whole("[From Owner (member)]", "replay:seed")
                ),
            ]
        );
        self.steers.lock().unwrap()[0].clone()
    }
}

async fn wait_for<F: FnMut() -> bool>(mut predicate: F, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

fn whole(prefix: &str, prompt: &str) -> String {
    format!("{prefix}\n\n{prompt}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_driver_that_takes_prefixes_gets_a_messages_words_apart() {
    let f = Fixture::new(true, SteeringMode::StepBoundary).await;
    f.run("m-1", Some(FRAMING), "replay:seed").await;
    assert_eq!(
        f.runs.lock().unwrap()[0],
        (Some(FRAMING.into()), "replay:seed".into())
    );
    f.steer("m-2", "[From Owner (member)]", "replay:seed");
    wait_for(|| f.steers.lock().unwrap().len() == 1, "the steer").await;
    assert_eq!(
        f.steers.lock().unwrap()[0],
        (Some("[From Owner (member)]".into()), "replay:seed".into())
    );
    // The transcript keeps each whole, its framing once.
    wait_for(|| f.kept("m-2").is_some(), "the steer kept").await;
    assert_eq!(f.kept("m-1").unwrap(), whole(FRAMING, "replay:seed"));
    assert_eq!(
        f.kept("m-2").unwrap(),
        whole("[From Owner (member)]", "replay:seed")
    );
    // No prefix: the prompt alone, as ever.
    f.send(serde_json::json!({ "kind": "steer", "messageId": "m-3", "prompt": "plain" }));
    wait_for(|| f.steers.lock().unwrap().len() == 2, "the plain steer").await;
    assert_eq!(f.steers.lock().unwrap()[1], (None, "plain".into()));
    let _ = f.ends.send(End::Run);
    f.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn any_other_driver_gets_the_one_text_it_always_did() {
    let f = Fixture::new(false, SteeringMode::StepBoundary).await;
    f.run("m-1", Some(FRAMING), "replay:seed").await;
    assert_eq!(
        f.runs.lock().unwrap()[0],
        (None, whole(FRAMING, "replay:seed"))
    );
    f.steer("m-2", "[From Owner (member)]", "and this");
    wait_for(|| f.steers.lock().unwrap().len() == 1, "the steer").await;
    assert_eq!(
        f.steers.lock().unwrap()[0],
        (None, whole("[From Owner (member)]", "and this"))
    );
    let _ = f.ends.send(End::Run);
    f.core.shutdown().await;
}

/// Every later turn of a thread, while its agent is still up.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_follow_up_run_gets_a_messages_words_apart() {
    let f = Fixture::new(true, SteeringMode::StepBoundary).await;
    let given = f.follow_up_into_the_parked_agent().await;
    assert_eq!(
        given,
        (Some("[From Owner (member)]".into()), "replay:seed".into())
    );
    let _ = f.ends.send(End::Run);
    f.core.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_warm_follow_up_run_gives_any_other_driver_the_one_text() {
    let f = Fixture::new(false, SteeringMode::StepBoundary).await;
    let given = f.follow_up_into_the_parked_agent().await;
    assert_eq!(given, (None, whole("[From Owner (member)]", "replay:seed")));
    let _ = f.ends.send(End::Run);
    f.core.shutdown().await;
}

/// A steer held for the turn's end waits as one text in the queue, nothing
/// of it lost, and does not take the framing of the run before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_steer_keeps_its_own_framing_and_no_one_elses() {
    let f = Fixture::new(true, SteeringMode::TurnBoundary).await;
    f.run("m-1", Some(FRAMING), "first").await;
    f.steer("m-2", "[From Sam]", "second");
    let queued = || {
        f.core
            .doc_host
            .open(CHAT)
            .ok()
            .and_then(|h| h.doc().read_queue().ok())
            .is_some_and(|q| q.iter().any(|row| row.id == "m-2"))
    };
    wait_for(queued, "the steer held").await;
    let _ = f.ends.send(End::Run);
    wait_for(|| f.runs.lock().unwrap().len() == 2, "the held steer's run").await;
    let (prefix, prompt) = f.runs.lock().unwrap()[1].clone();
    assert_eq!(
        zeron_proto::combine_prompt(prefix.as_deref(), &prompt),
        whole("[From Sam]", "second")
    );
    let _ = f.ends.send(End::Run);
    f.core.shutdown().await;
}
