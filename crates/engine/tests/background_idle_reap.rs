//! HC-1D: a regular background session (`IdlePriority::Low`: workers,
//! helpers, hidden hub threads) lets its warm process go on the shorter
//! background window (`ZERON_BACKGROUND_SESSION_IDLE_MS`, 60 s by default),
//! while an interactive (`Normal`) one parked beside it keeps the full
//! window. A reaped session resumes its harness session on its next message,
//! and a session parked into a wait (`wait_on_background`) is never reaped
//! while the wait stands, however short its window. A park the quiesce
//! watchdog guessed (no harness Done: the turn may still be running) keeps
//! the regular window, never the background one.
//!
//! A process of its own: the windows are process-global env knobs.

use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{EngineCore, HarnessRegistry, IdlePriority};
use zeron_harness::{Harness, HarnessError, RunControls, SteerMessage, TurnControl};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode, WaitingKind, WaitingOn,
};

/// The background window for this test process.
const BACKGROUND_IDLE_MS: u64 = 300;
/// How long a wait outlives its drained work here.
const WAKE_GRACE_MS: u64 = 200;
/// The quiesce watchdog's window here: well past a test's own start-to-Done
/// gap, so only a turn left silent on purpose quiesces.
const QUIESCE_MS: u64 = 800;

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: before any engine (any reader of these) exists here.
        unsafe {
            // The regular window and the cap stay out of the way: only the
            // background window ends runs here.
            std::env::set_var("ZERON_SESSION_IDLE_MS", "600000");
            std::env::set_var("ZERON_MAX_IDLE_SESSIONS", "0");
            std::env::set_var(
                "ZERON_BACKGROUND_SESSION_IDLE_MS",
                BACKGROUND_IDLE_MS.to_string(),
            );
            std::env::set_var("ZERON_WAKE_GRACE_MS", WAKE_GRACE_MS.to_string());
            std::env::set_var("ZERON_TURN_QUIESCE_MS", QUIESCE_MS.to_string());
        }
    });
}

fn run_request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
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
    }
}

fn done() -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some("hs".into()),
    }
}

/// A chat's turn completes, in its own harness session.
fn done_in(chat: &str) -> AgentEvent {
    AgentEvent::Done {
        status: DoneStatus::Completed,
        result: None,
        error: None,
        session_id: Some(format!("hs-{chat}")),
    }
}

/// One feed per chat, keyed by its prompt: the test pushes each chat's
/// harness events by hand. A run's feed closes when the engine cancels it,
/// like a reaped child's stdout closing.
#[derive(Default)]
struct FeedHarness {
    feeds: std::sync::Mutex<HashMap<String, mpsc::UnboundedReceiver<AgentEvent>>>,
    turns: std::sync::Mutex<HashMap<String, TurnControl>>,
    /// Each run's mailbox, held open and never read: a steer sent to it is
    /// accepted and stays queued, never confirmed.
    mailboxes: std::sync::Mutex<Vec<mpsc::Receiver<SteerMessage>>>,
}

#[async_trait]
impl Harness for FeedHarness {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Feed"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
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
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let Some(mut feed) = self.feeds.lock().unwrap().remove(&request.prompt) else {
            // Anything else (a title, a re-dispatch): one quick turn.
            return Ok(futures::stream::iter(vec![Ok(done())]).boxed());
        };
        let RunControls {
            steering,
            interrupt,
            turn,
            ..
        } = controls;
        self.turns
            .lock()
            .unwrap()
            .insert(request.prompt.clone(), turn);
        self.mailboxes.lock().unwrap().push(steering);
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        let cancel = interrupt;
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    event = feed.recv() => match event {
                        Some(event) => {
                            if tx.send(Ok(event)).await.is_err() {
                                return;
                            }
                        }
                        None => return,
                    },
                }
            }
        });
        Ok(futures::stream::unfold(rx, |mut rx| async move {
            rx.recv().await.map(|event| (event, rx))
        })
        .boxed())
    }
}

async fn wait_for<F>(mut predicate: F, what: &str)
where
    F: FnMut() -> bool,
{
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

struct Rig {
    core: EngineCore,
    harness: Arc<FeedHarness>,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn new() -> Self {
        init_env();
        let harness = Arc::new(FeedHarness::default());
        let registry = HarnessRegistry::new();
        registry.register(harness.clone());
        let dir = tempfile::tempdir().unwrap();
        let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None)
            .expect("engine core assembles");
        Self {
            core,
            harness,
            _dir: dir,
        }
    }

    /// Start a turn in `chat`: its feed, with the turn begun.
    async fn start(&self, chat: &str) -> mpsc::UnboundedSender<AgentEvent> {
        let (feed, rx) = mpsc::unbounded_channel();
        self.harness
            .feeds
            .lock()
            .unwrap()
            .insert(chat.to_owned(), rx);
        self.core
            .sessions
            .dispatch(chat, HarnessId::Mock, run_request(chat), None)
            .await
            .expect("dispatch");
        feed.send(AgentEvent::SessionStarted {
            harness: HarnessId::Mock,
            model: "mock-1".into(),
            tools: vec![],
            cwd: "/tmp".into(),
            session_id: format!("hs-{chat}"),
            assistant_message_id: format!("a-{chat}"),
        })
        .unwrap();
        feed.send(AgentEvent::TextDelta {
            text: "working. ".into(),
        })
        .unwrap();
        // Working is published at dispatch, before the run's task reaches
        // the harness: wait for the harness to have taken this chat's feed
        // too, so its turn control is there to report background work on.
        wait_for(
            || {
                self.core
                    .sessions
                    .session_status(chat)
                    .is_some_and(|s| s.status == SessionStatus::Working)
                    && self.harness.turns.lock().unwrap().contains_key(chat)
            },
            &format!("{chat} working"),
        )
        .await;
        feed
    }

    /// End `chat`'s turn: it parks, warm.
    async fn park(&self, chat: &str, feed: &mpsc::UnboundedSender<AgentEvent>) {
        feed.send(done_in(chat)).unwrap();
        wait_for(
            || {
                self.core
                    .sessions
                    .session_status(chat)
                    .is_some_and(|s| s.status == SessionStatus::Idle)
            },
            &format!("{chat} parked"),
        )
        .await;
        // Parks are ordered by time: keep them apart.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    fn turn(&self, chat: &str) -> TurnControl {
        self.harness.turns.lock().unwrap()[chat].clone()
    }
}

#[tokio::test]
async fn a_background_session_goes_on_its_short_window_and_resumes_on_its_next_message() {
    let rig = Rig::new();
    rig.core.sessions.set_idle_priority("bg-worker", IdlePriority::Low);
    let worker = rig.start("bg-worker").await;
    // Taken as the turn's Done is sent, after the dispatch: the park is a
    // few milliseconds later, so a reap before the window is caught, and a
    // reap on time is never read as early (`park` itself waits 20 ms more,
    // and its polling more, after the park).
    let parked_at = tokio::time::Instant::now();
    rig.park("bg-worker", &worker).await;
    let discussion = rig.start("bg-discussion").await;
    rig.park("bg-discussion", &discussion).await;

    wait_for(|| worker.is_closed(), "the background session reaped").await;
    assert!(
        parked_at.elapsed() >= Duration::from_millis(BACKGROUND_IDLE_MS),
        "reaped after {:?}, before its window",
        parked_at.elapsed()
    );
    tokio::time::sleep(Duration::from_millis(BACKGROUND_IDLE_MS * 3)).await;
    assert!(
        !discussion.is_closed(),
        "an interactive session was reaped on the background window"
    );
    assert_eq!(
        rig.core.sessions.session_status("bg-worker").map(|s| s.status),
        Some(SessionStatus::Idle),
        "ended cleanly: no error, no aborted turn"
    );

    // The next message: a new run, resuming the same harness session.
    let again = rig.start("bg-worker").await;
    let request = rig
        .core
        .sessions
        .last_request("bg-worker")
        .expect("the new run's request");
    assert_eq!(request.resume.as_deref(), Some("hs-bg-worker"));
    assert!(!again.is_closed());

    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_background_session_waiting_on_background_work_is_not_reaped() {
    let rig = Rig::new();
    rig.core.sessions.set_idle_priority("bg-waiter", IdlePriority::Low);
    let waiter = rig.start("bg-waiter").await;
    let turn = rig.turn("bg-waiter");
    turn.set_wakes_on_background(true);
    turn.set_background_agents(vec![WaitingOn {
        id: "job-1".into(),
        kind: WaitingKind::Agent,
        label: "a sandbox build".into(),
    }]);
    rig.park("bg-waiter", &waiter).await;
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("bg-waiter")
                .is_some_and(|s| s.waiting.is_some())
        },
        "bg-waiter parked into its wait",
    )
    .await;

    // Many background windows pass: the wait holds it.
    tokio::time::sleep(Duration::from_millis(BACKGROUND_IDLE_MS * 5)).await;
    assert!(!waiter.is_closed(), "a session waiting on background work was reaped");

    // The work ends and no wake comes: once the wait settles, nothing holds
    // it, and it goes on its window, cleanly.
    turn.set_background_agents(Vec::new());
    wait_for(|| waiter.is_closed(), "the settled session reaped").await;
    let status = rig.core.sessions.session_status("bg-waiter").expect("a status");
    assert_eq!(status.status, SessionStatus::Idle);
    assert!(status.waiting.is_none(), "the wait settled before the reap");

    rig.core.sessions.shutdown().await;
}

/// HC-1D P2-2: the quiesce watchdog parks a Low session whose stream went
/// silent after output with no harness Done. That park is a guess (the cap
/// never counts it): it keeps the regular window, so the background window
/// never kills a turn that was only quiet. A real Done afterwards parks it
/// for good, and then the background window applies.
#[tokio::test]
async fn a_quiesce_parked_background_session_keeps_the_regular_window() {
    let rig = Rig::new();
    rig.core.sessions.set_idle_priority("bg-quiet", IdlePriority::Low);
    // Output, then silence: no Done.
    let quiet = rig.start("bg-quiet").await;
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("bg-quiet")
                .is_some_and(|s| s.status == SessionStatus::Idle)
        },
        "bg-quiet parked by the quiesce watchdog",
    )
    .await;

    // Many background windows pass: the guessed park is not reaped.
    tokio::time::sleep(Duration::from_millis(BACKGROUND_IDLE_MS * 5)).await;
    assert!(
        !quiet.is_closed(),
        "a quiesce-parked session was reaped on the background window"
    );

    // The harness's Done arrives: a settled park, reaped on its window.
    quiet.send(done_in("bg-quiet")).unwrap();
    wait_for(|| quiet.is_closed(), "the settled background session reaped").await;
    assert_eq!(
        rig.core.sessions.session_status("bg-quiet").map(|s| s.status),
        Some(SessionStatus::Idle)
    );

    rig.core.sessions.shutdown().await;
}
