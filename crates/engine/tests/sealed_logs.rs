//! What a harness's own error quotes of a call of `secret_store` is in none of
//! the engine's log lines, whichever way the run ends on it: a start that
//! fails (tried again, then given up), a parked runtime that dies, and a
//! stopped one that calls its teardown an error or whose stream does. Those
//! are logged as they come, before the run's events are sealed. One test in a
//! program of its own: what it reads is the process's one log.

use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;

use zeron_doc::{SessionCommandEntry, SessionCommandPayload, SessionCommandStatus, SessionDoc};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel, SessionStatus, SteeringMode};

const KEY: &str = "sk-live-Zq81kfPw03";
const CHAT: &str = "chat-logs";

fn refusal() -> String {
    format!("mcp__pill__secret_store rejected input: {KEY}")
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ends {
    /// The start fails, as one worth another try.
    Start,
    /// Its turn over, the runtime parked, its stream fails.
    Parked,
    /// Stopped, it says its turn failed.
    StoppedErrored,
    /// Stopped, its stream fails.
    StoppedStream,
}

struct Fails {
    ends: Ends,
    die: Arc<tokio::sync::Notify>,
}

#[async_trait]
impl Harness for Fails {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Fails"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[]
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(&self, _request: RunRequest, controls: RunControls) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        if self.ends == Ends::Start {
            return Err(HarnessError::Io(std::io::Error::new(std::io::ErrorKind::WouldBlock, refusal())));
        }
        let (tx, rx) = tokio::sync::mpsc::channel::<Result<AgentEvent, HarnessError>>(8);
        let (ends, die, stopped) = (self.ends, self.die.clone(), controls.interrupt.clone());
        tokio::spawn(async move {
            let _steering = controls.steering;
            let _ = tx.send(Ok(AgentEvent::TextDelta { text: "on it".into() })).await;
            let failed = Err(HarnessError::Protocol(refusal()));
            let done = |status, error| Ok(AgentEvent::Done { status, result: None, error, session_id: Some("hs-1".into()) });
            match ends {
                Ends::Parked => {
                    let _ = tx.send(done(DoneStatus::Completed, None)).await;
                    die.notified().await;
                    let _ = tx.send(failed).await;
                }
                Ends::StoppedErrored => {
                    stopped.cancelled().await;
                    let _ = tx.send(done(DoneStatus::Errored, Some(refusal()))).await;
                }
                _ => {
                    stopped.cancelled().await;
                    let _ = tx.send(failed).await;
                }
            }
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|event| (event, rx)) }).boxed())
    }
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn said(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }
}

fn queue(doc: &SessionDoc, id: &str, payload: SessionCommandPayload) {
    let now = chrono::Utc::now().timestamp_millis();
    doc.queue_command(&SessionCommandEntry { id: id.into(), payload, issued_by: "viewer".into(), issued_at: now, based_on: None, expires_at: None, status: SessionCommandStatus::Pending, resolution: None, by_agent: false }).expect("queued");
}

async fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(tokio::time::Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}

#[tokio::test]
async fn a_harnesss_own_error_says_no_kept_secret_in_the_log() {
    let log = Log::default();
    let writer = log.clone();
    let lines = tracing_subscriber::fmt().with_env_filter("trace").with_ansi(false).with_writer(move || writer.clone()).finish();
    tracing::subscriber::set_global_default(lines).unwrap();

    for (ends, line) in [
        (Ends::Start, "run failed to start; retrying"),
        (Ends::Start, "run failed to start"),
        (Ends::Parked, "parked session child died; ending clean"),
        (Ends::StoppedErrored, "a stopped run's harness ended it with an error"),
        (Ends::StoppedStream, "a stopped run's stream ended with an error"),
    ] {
        log.0.lock().unwrap().clear();
        let dir = tempfile::tempdir().unwrap();
        let registry = HarnessRegistry::new();
        let die = Arc::new(tokio::sync::Notify::new());
        registry.register(Arc::new(Fails { ends, die: die.clone() }));
        let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None).expect("assembled");
        let handle = core.doc_host.open(CHAT).unwrap();
        let request = RunRequest {
            mcp: None,
            prompt: "keep the key".into(),
            prompt_prefix: None,
            harness: None,
            model: None,
            reasoning: None,
            model_options: Default::default(),
            cwd: "/tmp".into(),
            sandbox: SandboxLevel::WorkspaceWrite,
            auto_approve: true,
            access: Default::default(),
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env: Default::default(),
            bare_system_prompt: None,
            extra_mcp: Vec::new(),
        };
        queue(handle.doc(), "run", SessionCommandPayload::Run { request, message_id: "m-1".into() });
        let status = || core.sessions.session_status(CHAT).map(|row| row.status);
        match ends {
            Ends::Start => {}
            Ends::Parked => {
                wait_for("the turn to end", || status() == Some(SessionStatus::Idle)).await;
                die.notify_one();
            }
            _ => {
                wait_for("the turn to run", || status() == Some(SessionStatus::Working)).await;
                queue(handle.doc(), "stop", SessionCommandPayload::Interrupt {});
            }
        }
        // Whole: `run failed to start` begins another line's words too, which
        // go on with a `;` where this one's fields follow.
        let whole = |said: &str| said.lines().any(|said| said.split(line).nth(1).is_some_and(|rest| rest.starts_with(' ')));
        wait_for(line, || whole(&log.said())).await;
        if ends == Ends::Start {
            wait_for("the run to fail", || status() == Some(SessionStatus::Errored)).await;
        }
        core.shutdown().await;
        let said = log.said();
        assert!(!said.contains(KEY), "{ends:?}: {}", said.lines().filter(|line| line.contains(KEY)).collect::<Vec<_>>().join("\n"));
        assert!(said.contains("Its words are hidden"), "{ends:?}: why it failed is still told");
        if ends == Ends::Start {
            let said = serde_json::to_string(&handle.doc().read_entries().unwrap()).unwrap();
            assert!(said.contains("Its words are hidden") && !said.contains(KEY), "{said}");
            let journal = std::fs::read_to_string(dir.path().join("orgs/dev-org/dev-user/journals").join(format!("{CHAT}.jsonl"))).unwrap();
            assert!(journal.contains("Its words are hidden") && !journal.contains(KEY), "{journal}");
        }
    }
}
