//! A session pinned warm (`SessionsEngine::set_keep_warm`: the owner's
//! assistant at `KeepWarm::Primary`, a channel's thread at
//! `KeepWarm::Pinned`) gets the idle reaper's longer, pinned window
//! (`PINNED_SESSION_IDLE`, 30 minutes; never shorter than the node's own)
//! while a regular session parked beside it goes after the regular one.
//! Before this, the owner's assistant was ended after 25-60 s idle and paid
//! a 33-51 s cold start on the next message.
//!
//! A process of its own: the windows are process-global env knobs.

use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{EngineCore, HarnessRegistry, KeepWarm};
use zeron_harness::{Harness, HarnessError, RunControls, SteerMessage, TurnControl};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode,
};

/// The regular idle window for this test process.
const IDLE_MS: u64 = 300;
/// The pinned idle window for this test process.
const PINNED_IDLE_MS: u64 = 1_500;

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: before any engine (any reader of these) exists here.
        unsafe {
            std::env::set_var("ZERON_SESSION_IDLE_MS", IDLE_MS.to_string());
            std::env::set_var("ZERON_PINNED_SESSION_IDLE_MS", PINNED_IDLE_MS.to_string());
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

/// Start `chat`'s turn, then end it: it parks, warm. Its feed comes back.
async fn start_and_park(
    core: &EngineCore,
    harness: &FeedHarness,
    chat: &str,
) -> mpsc::UnboundedSender<AgentEvent> {
    let (feed, rx) = mpsc::unbounded_channel();
    harness.feeds.lock().unwrap().insert(chat.to_owned(), rx);
    core.sessions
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
    wait_for(
        || harness.turns.lock().unwrap().contains_key(chat),
        &format!("{chat} running"),
    )
    .await;
    feed.send(done_in(chat)).unwrap();
    wait_for(
        || {
            core.sessions
                .session_status(chat)
                .is_some_and(|s| s.status == SessionStatus::Idle)
        },
        &format!("{chat} parked"),
    )
    .await;
    feed
}

#[tokio::test]
async fn the_idle_reaper_gives_a_pinned_session_its_longer_window() {
    init_env();
    let harness = Arc::new(FeedHarness::default());
    let registry = HarnessRegistry::new();
    registry.register(harness.clone());
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");

    core.sessions.set_keep_warm("ttl-pa", KeepWarm::Primary);
    core.sessions.set_keep_warm("ttl-channel", KeepWarm::Pinned);
    let parked_at = tokio::time::Instant::now();
    let pa = start_and_park(&core, &harness, "ttl-pa").await;
    let channel = start_and_park(&core, &harness, "ttl-channel").await;
    let regular = start_and_park(&core, &harness, "ttl-regular").await;

    // The regular window passes: the regular session is reaped, the pinned
    // ones stay.
    wait_for(|| regular.is_closed(), "the regular session reaped").await;
    assert!(!pa.is_closed(), "the primary session was reaped on the regular window");
    assert!(!channel.is_closed(), "the pinned session was reaped on the regular window");
    tokio::time::sleep(Duration::from_millis(IDLE_MS * 2)).await;
    assert!(
        !pa.is_closed() && !channel.is_closed(),
        "a pinned session was reaped well before its pinned window"
    );

    // Their own, longer window passes: they are reaped too, cleanly.
    wait_for(
        || pa.is_closed() && channel.is_closed(),
        "the pinned sessions reaped on their pinned window",
    )
    .await;
    assert!(
        parked_at.elapsed() >= Duration::from_millis(PINNED_IDLE_MS),
        "reaped after {:?}, before the pinned window",
        parked_at.elapsed()
    );
    for chat in ["ttl-pa", "ttl-channel", "ttl-regular"] {
        assert_eq!(
            core.sessions.session_status(chat).map(|s| s.status),
            Some(SessionStatus::Idle),
            "{chat} ended cleanly"
        );
    }

    core.sessions.shutdown().await;
}
