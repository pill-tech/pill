//! No more than `ZERON_MAX_IDLE_SESSIONS` (4 to 24 by the host's memory) regular persistent sessions
//! stay parked between turns at once: past the cap, the least recently used
//! idle one ends the way the idle reaper ends one. A chat pinned warm
//! (`SessionsEngine::set_keep_warm`) is out of that cap, in a pinned pool of
//! its own (`ZERON_MAX_IDLE_PINNED_SESSIONS`, 4). A session with a turn
//! running, background work, or a live background subagent is never ended by
//! a cap, however old its park.
//!
//! Measured on a MacBook Pro before the cap: 25 `claude`, 19
//! `localharness_external` and 21 ACP adapters stayed resident at once
//! (12 GB, 3.5 GB of swap), each parked warm for the idle reaper (then
//! 30 minutes; 10 now).

use std::collections::HashMap;
use std::sync::{Arc, Once};
use std::time::Duration;

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_engine::{IdlePriority, KeepWarm, SteerOutcome};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls, SteerMessage, TurnControl};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode, ToolCall, WaitingKind, WaitingOn,
};

/// The cap for this test process (env knobs are process-global, and this
/// file is a process of its own).
const CAP: usize = 2;

/// How long a session that declined to go is left out of the count here
/// (60 s in production).
const DECLINE_HOLD: Duration = Duration::from_millis(300);

/// How long after its background work drains a parked session is held for
/// its wake turn here (15 s in production).
const WAKE_GRACE: Duration = Duration::from_secs(3);

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: before any engine (any reader of these) exists here.
        unsafe {
            std::env::set_var("ZERON_MAX_IDLE_SESSIONS", CAP.to_string());
            // The idle reaper stays out of the way: only the cap ends runs.
            std::env::set_var("ZERON_SESSION_IDLE_MS", "600000");
            std::env::set_var(
                "ZERON_IDLE_DECLINE_HOLD_MS",
                DECLINE_HOLD.as_millis().to_string(),
            );
            std::env::set_var("ZERON_WAKE_GRACE_MS", WAKE_GRACE.as_millis().to_string());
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

/// Settle, then whether each run is still alive (its feed still read).
async fn alive(feeds: &[(&str, &mpsc::UnboundedSender<AgentEvent>)]) -> Vec<(String, bool)> {
    tokio::time::sleep(Duration::from_millis(300)).await;
    feeds
        .iter()
        .map(|(chat, feed)| ((*chat).to_owned(), !feed.is_closed()))
        .collect()
}

#[tokio::test]
async fn over_the_cap_the_least_recently_used_idle_session_ends_and_busy_ones_stay() {
    let rig = Rig::new();

    // A turn still running: never counted, never ended.
    let busy = rig.start("busy").await;

    // Parked first (the oldest), but its agent reports background work.
    let background = rig.start("background").await;
    rig.turn("background").set_background(1);
    rig.park("background", &background).await;

    // Parked second, with a background subagent still streaming.
    let subagent = rig.start("subagent").await;
    subagent
        .send(AgentEvent::ToolCall {
            id: "toolu_spawn".into(),
            call: ToolCall::Unknown {
                name: "Agent: scout".into(),
                input: Some(serde_json::json!({"description": "scout", "prompt": "look around"})),
            },
        })
        .unwrap();
    subagent
        .send(AgentEvent::Subagent {
            parent_tool_use_id: "toolu_spawn".into(),
            event: Box::new(AgentEvent::TextDelta {
                text: "digging. ".into(),
            }),
        })
        .unwrap();
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("subagent")
                .is_some_and(|s| s.running_subagents > 0)
        },
        "the subagent streaming",
    )
    .await;
    rig.park("subagent", &subagent).await;

    // Plain idle sessions, oldest first.
    let first = rig.start("first").await;
    rig.park("first", &first).await;
    let second = rig.start("second").await;
    rig.park("second", &second).await;

    // Four parked, two of them still in use: the two truly idle fit the cap.
    let feeds = [
        ("busy", &busy),
        ("background", &background),
        ("subagent", &subagent),
        ("first", &first),
        ("second", &second),
    ];
    assert!(
        alive(&feeds).await.iter().all(|(_, alive)| *alive),
        "nothing over the cap yet: {:?}",
        alive(&feeds).await
    );

    // A third idle one: the least recently used truly idle session ends,
    // not the older ones still in use, and not the turn still running.
    let third = rig.start("third").await;
    rig.park("third", &third).await;
    let feeds = [
        ("busy", &busy),
        ("background", &background),
        ("subagent", &subagent),
        ("first", &first),
        ("second", &second),
        ("third", &third),
    ];
    wait_for(
        || first.is_closed(),
        "the least recently used idle session ends",
    )
    .await;
    assert_eq!(
        alive(&feeds).await,
        vec![
            ("busy".to_owned(), true),
            ("background".to_owned(), true),
            ("subagent".to_owned(), true),
            ("first".to_owned(), false),
            ("second".to_owned(), true),
            ("third".to_owned(), true),
        ]
    );
    // Its turn stays done: the cap ends a parked run cleanly, as the reaper.
    assert_eq!(
        rig.core.sessions.session_status("first").map(|s| s.status),
        Some(SessionStatus::Idle)
    );

    // The busy turn finishes and parks: it is the newest, so the next least
    // recently used idle one (second) goes.
    rig.park("busy", &busy).await;
    wait_for(|| second.is_closed(), "the next least recently used ends").await;
    assert!(!busy.is_closed() && !third.is_closed());
    assert!(!background.is_closed() && !subagent.is_closed());

    rig.core.sessions.shutdown().await;
}

/// A session that comes back into use (a new turn) leaves the count: the
/// cap never ends a run with a turn in flight.
#[tokio::test]
async fn a_session_back_in_use_is_not_counted() {
    let rig = Rig::new();
    let a = rig.start("again-a").await;
    rig.park("again-a", &a).await;
    let b = rig.start("again-b").await;
    rig.park("again-b", &b).await;

    // `again-a` (the oldest) starts working again on its own.
    a.send(AgentEvent::TextDelta {
        text: "a wake turn. ".into(),
    })
    .unwrap();
    // Self-continued output resumes a park only after its gate (1 s).
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    a.send(AgentEvent::TextDelta {
        text: "more. ".into(),
    })
    .unwrap();
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("again-a")
                .is_some_and(|s| s.status == SessionStatus::Working)
        },
        "again-a working again",
    )
    .await;

    // Two more park: three idle, over the cap, and `again-a` (parked
    // first) is in a turn: `again-b` is the least recently used idle one.
    let c = rig.start("again-c").await;
    rig.park("again-c", &c).await;
    assert!(!b.is_closed(), "two idle fit the cap");
    let d = rig.start("again-d").await;
    rig.park("again-d", &d).await;
    wait_for(|| b.is_closed(), "the oldest idle one (b) ends").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!a.is_closed(), "a session in a turn was ended by the cap");
    assert!(!c.is_closed() && !d.is_closed());

    rig.core.sessions.shutdown().await;
}

/// A person's message accepted into a parked session's mailbox, not yet a
/// turn (the agent has not taken it), holds it: ending it over the cap would
/// lose that message's turn. The next least recently used goes instead.
#[tokio::test]
async fn a_parked_session_with_a_queued_steer_is_not_ended() {
    let rig = Rig::new();
    let steered = rig.start("steer-held").await;
    rig.park("steer-held", &steered).await;
    let outcome = rig
        .core
        .sessions
        .steer("steer-held", "and one more thing", None)
        .await
        .expect("steer");
    assert_eq!(outcome, SteerOutcome::Accepted);

    let a = rig.start("steer-a").await;
    rig.park("steer-a", &a).await;
    let b = rig.start("steer-b").await;
    rig.park("steer-b", &b).await;
    // Three parked, over the cap: the oldest holds a queued steer, so it
    // declines and is not counted; the two others fit.
    let c = rig.start("steer-c").await;
    rig.park("steer-c", &c).await;
    // Over again: still not the one holding a steer.
    wait_for(|| a.is_closed(), "the next least recently used ends").await;
    assert_eq!(
        alive(&[
            ("steer-held", &steered),
            ("steer-a", &a),
            ("steer-b", &b),
            ("steer-c", &c)
        ])
        .await,
        vec![
            ("steer-held".to_owned(), true),
            ("steer-a".to_owned(), false),
            ("steer-b".to_owned(), true),
            ("steer-c".to_owned(), true),
        ]
    );

    rig.core.sessions.shutdown().await;
}

/// A session that parked into a wait (its agent waits on a background agent
/// that will wake it) is not ended over the cap: the wake turn would be lost.
#[tokio::test]
async fn a_parked_session_waiting_on_background_work_is_not_ended() {
    let rig = Rig::new();
    let waiting = rig.start("wait-held").await;
    let turn = rig.turn("wait-held");
    turn.set_wakes_on_background(true);
    turn.set_background_agents(vec![WaitingOn {
        id: "agent-1".into(),
        kind: WaitingKind::Agent,
        label: "scout the repo".into(),
    }]);
    rig.park("wait-held", &waiting).await;
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("wait-held")
                .is_some_and(|s| s.waiting.is_some())
        },
        "wait-held parked into its wait",
    )
    .await;

    let a = rig.start("wait-a").await;
    rig.park("wait-a", &a).await;
    let b = rig.start("wait-b").await;
    rig.park("wait-b", &b).await;
    // The waiting one (oldest) declines and is not counted: the two others
    // fit. One more, and the next least recently used goes, not it.
    let c = rig.start("wait-c").await;
    rig.park("wait-c", &c).await;
    wait_for(|| a.is_closed(), "the next least recently used ends").await;
    assert_eq!(
        alive(&[
            ("wait-held", &waiting),
            ("wait-a", &a),
            ("wait-b", &b),
            ("wait-c", &c)
        ])
        .await,
        vec![
            ("wait-held".to_owned(), true),
            ("wait-a".to_owned(), false),
            ("wait-b".to_owned(), true),
            ("wait-c".to_owned(), true),
        ]
    );

    rig.core.sessions.shutdown().await;
}

/// The cap ends a session cleanly: the chat's next message starts a new
/// process that resumes the same harness session, as after the idle reaper.
#[tokio::test]
async fn a_session_the_cap_ended_resumes_its_harness_session_on_the_next_message() {
    let rig = Rig::new();
    let ended = rig.start("resume-me").await;
    rig.park("resume-me", &ended).await;
    let a = rig.start("resume-a").await;
    rig.park("resume-a", &a).await;
    let b = rig.start("resume-b").await;
    rig.park("resume-b", &b).await;
    wait_for(|| ended.is_closed(), "the least recently used ends").await;
    assert_eq!(
        rig.core
            .sessions
            .session_status("resume-me")
            .map(|s| s.status),
        Some(SessionStatus::Idle)
    );

    // The next message: a new run, resuming `hs-resume-me`.
    let again = rig.start("resume-me").await;
    let request = rig
        .core
        .sessions
        .last_request("resume-me")
        .expect("the new run's request");
    assert_eq!(request.resume.as_deref(), Some("hs-resume-me"));
    assert!(!again.is_closed());

    rig.core.sessions.shutdown().await;
}

/// Background work holds a parked session; when it drains, the wake turn
/// it brings may be a moment behind (#831), so the cap still holds the
/// session until a turn runs. After that turn parks it again, nothing holds
/// it any more: it goes in its turn as the least recently used.
#[tokio::test]
async fn background_work_holds_a_session_across_its_drain_until_the_wake_turn() {
    let rig = Rig::new();
    let x = rig.start("drain-x").await;
    rig.turn("drain-x").set_background(1);
    rig.park("drain-x", &x).await;
    let a = rig.start("drain-a").await;
    rig.park("drain-a", &a).await;
    let b = rig.start("drain-b").await;
    rig.park("drain-b", &b).await;
    // Three parked, over the cap: `drain-x` (the oldest) declines.
    assert_eq!(
        alive(&[("drain-x", &x), ("drain-a", &a), ("drain-b", &b)]).await,
        vec![
            ("drain-x".to_owned(), true),
            ("drain-a".to_owned(), true),
            ("drain-b".to_owned(), true),
        ]
    );

    // The work drains; no wake turn yet. Once its decline has run out,
    // `drain-x` is asked again and still holds.
    rig.turn("drain-x").set_background(0);
    tokio::time::sleep(DECLINE_HOLD + Duration::from_millis(100)).await;
    let c = rig.start("drain-c").await;
    rig.park("drain-c", &c).await;
    wait_for(|| a.is_closed(), "the next least recently used ends").await;
    assert_eq!(
        alive(&[
            ("drain-x", &x),
            ("drain-a", &a),
            ("drain-b", &b),
            ("drain-c", &c)
        ])
        .await,
        vec![
            ("drain-x".to_owned(), true),
            ("drain-a".to_owned(), false),
            ("drain-b".to_owned(), true),
            ("drain-c".to_owned(), true),
        ],
        "the cap ended a session between its background work's end and its wake turn"
    );

    // The wake turn runs and ends: `drain-x` parks again, the newest.
    rig.turn("drain-x").note_wake();
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("drain-x")
                .is_some_and(|s| s.status == SessionStatus::Working)
        },
        "drain-x's wake turn",
    )
    .await;
    rig.park("drain-x", &x).await;
    wait_for(|| b.is_closed(), "b, now the least recently used, ends").await;
    let d = rig.start("drain-d").await;
    rig.park("drain-d", &d).await;
    wait_for(|| c.is_closed(), "c, now the least recently used, ends").await;
    // Now `drain-x` is the least recently used, and nothing holds it.
    let e = rig.start("drain-e").await;
    rig.park("drain-e", &e).await;
    wait_for(|| x.is_closed(), "drain-x ends once its wake turn has run").await;
    assert!(!d.is_closed() && !e.is_closed());

    rig.core.sessions.shutdown().await;
}

/// A wake turn can also arrive as nothing but its Done, while the session is
/// still parked (no `note_wake`, no output first). That Done parks the
/// session again in the same pass, so the loop top never sees a turn
/// running: the park itself must clear the #831 hold, or the session would
/// keep declining the cap after its wake turn has come and gone.
#[tokio::test]
async fn a_wake_turn_that_only_ends_while_parked_clears_the_background_hold() {
    let rig = Rig::new();
    let x = rig.start("bare-x").await;
    rig.turn("bare-x").set_background(1);
    rig.park("bare-x", &x).await;
    let a = rig.start("bare-a").await;
    rig.park("bare-a", &a).await;
    let b = rig.start("bare-b").await;
    rig.park("bare-b", &b).await;

    // The work drains and the hold outlasts its decline: `bare-a` goes.
    rig.turn("bare-x").set_background(0);
    tokio::time::sleep(DECLINE_HOLD + Duration::from_millis(100)).await;
    let c = rig.start("bare-c").await;
    rig.park("bare-c", &c).await;
    wait_for(|| a.is_closed(), "the next least recently used ends").await;
    assert!(!x.is_closed(), "the #831 hold keeps bare-x past its drain");

    // The wake turn: only its Done, while parked. `bare-x` parks again as
    // the newest, so `bare-b` is now the least recently used.
    x.send(done_in("bare-x")).unwrap();
    wait_for(|| b.is_closed(), "b, now the least recently used, ends").await;
    let d = rig.start("bare-d").await;
    rig.park("bare-d", &d).await;
    wait_for(|| c.is_closed(), "c, now the least recently used, ends").await;
    // Now `bare-x` is the least recently used, and nothing holds it.
    let e = rig.start("bare-e").await;
    rig.park("bare-e", &e).await;
    wait_for(
        || x.is_closed(),
        "bare-x ends once its wake turn's Done parked it again",
    )
    .await;
    assert!(!d.is_closed() && !e.is_closed());

    rig.core.sessions.shutdown().await;
}

/// M6: background work that drained while nothing asked (no cap ask saw
/// it live, so the #831 latch never set; a driver's own wake hold already
/// lapsed, or the driver holds none) still holds a parked session for
/// `ZERON_WAKE_GRACE_MS` after the drain: its wake turn may be on its way.
/// Once that grace has passed with no wake, the cap ends it in its turn.
#[tokio::test]
async fn a_drain_nobody_saw_holds_a_session_through_its_wake_grace_then_it_goes() {
    let rig = Rig::new();
    let x = rig.start("grace-x").await;
    rig.park("grace-x", &x).await;
    // Under the cap: nobody asks while the work lives, then it drains. The
    // runtime wakes its agent when background work ends (Claude, Muse).
    let turn = rig.turn("grace-x");
    turn.set_wakes_on_background(true);
    turn.set_background(1);
    turn.set_background(0);
    let drained = tokio::time::Instant::now();
    assert!(!turn.background_live() && !turn.background_model_work());
    assert!(turn.drain_grace_until(WAKE_GRACE).is_some());

    let a = rig.start("grace-a").await;
    rig.park("grace-a", &a).await;
    let b = rig.start("grace-b").await;
    rig.park("grace-b", &b).await;
    // Three parked, over the cap: `grace-x` (the oldest) declines.
    assert_eq!(
        alive(&[("grace-x", &x), ("grace-a", &a), ("grace-b", &b)]).await,
        vec![
            ("grace-x".to_owned(), true),
            ("grace-a".to_owned(), true),
            ("grace-b".to_owned(), true),
        ],
        "the cap ended a session inside its wake grace"
    );
    assert!(
        drained.elapsed() < WAKE_GRACE,
        "the cap asked inside the grace"
    );

    // No wake came: past the grace (and its decline), the next park asks it
    // again, with `grace-a` (four parked, two over), and nothing holds it.
    tokio::time::sleep_until(drained + WAKE_GRACE + DECLINE_HOLD).await;
    assert_eq!(turn.drain_grace_until(WAKE_GRACE), None);
    let c = rig.start("grace-c").await;
    rig.park("grace-c", &c).await;
    wait_for(|| x.is_closed(), "grace-x ends once its grace has run out").await;
    assert_eq!(
        alive(&[("grace-a", &a), ("grace-b", &b), ("grace-c", &c)]).await,
        vec![
            ("grace-a".to_owned(), false),
            ("grace-b".to_owned(), true),
            ("grace-c".to_owned(), true),
        ]
    );
    // Ended the reaper's way: idle, its harness session kept to resume.
    assert_eq!(
        rig.core
            .sessions
            .session_status("grace-x")
            .map(|s| s.status),
        Some(SessionStatus::Idle)
    );

    rig.core.sessions.shutdown().await;
}

/// M6: the wake turn answers the drain. Once it has run, the session is
/// the cap's like any other, inside what would have been the grace too.
#[tokio::test]
async fn a_wake_inside_the_grace_answers_the_drain() {
    let rig = Rig::new();
    let x = rig.start("woke-x").await;
    rig.park("woke-x", &x).await;
    let turn = rig.turn("woke-x");
    turn.set_wakes_on_background(true);
    turn.set_background(1);
    turn.set_background(0);
    let a = rig.start("woke-a").await;
    rig.park("woke-a", &a).await;
    let b = rig.start("woke-b").await;
    rig.park("woke-b", &b).await;
    assert!(!x.is_closed(), "held inside its grace");

    // The wake turn, slower than any driver hold, starts and ends.
    turn.note_wake();
    assert_eq!(turn.drained_at(), None, "its wake answers the drain");
    wait_for(
        || {
            rig.core
                .sessions
                .session_status("woke-x")
                .is_some_and(|s| s.status == SessionStatus::Working)
        },
        "woke-x's wake turn",
    )
    .await;
    rig.park("woke-x", &x).await;
    // `woke-x` parked again, the newest: the least recently used go first.
    wait_for(|| a.is_closed(), "a, the least recently used, ends").await;
    let c = rig.start("woke-c").await;
    rig.park("woke-c", &c).await;
    wait_for(|| b.is_closed(), "b, the least recently used, ends").await;
    // Now `woke-x` is the least recently used, and nothing holds it.
    let d = rig.start("woke-d").await;
    rig.park("woke-d", &d).await;
    wait_for(|| x.is_closed(), "woke-x ends once its wake turn has run").await;
    assert!(!c.is_closed() && !d.is_closed());

    rig.core.sessions.shutdown().await;
}

/// M6: a runtime that never wakes its agent (Codex, ACP agents) stamps its
/// drains too, but no wake can come of them: the cap ends such a session at
/// once, as it would with no drain at all.
#[tokio::test]
async fn a_drain_on_a_runtime_that_never_wakes_holds_nothing() {
    let rig = Rig::new();
    let x = rig.start("nowake-x").await;
    rig.park("nowake-x", &x).await;
    let turn = rig.turn("nowake-x");
    turn.set_background(1);
    turn.set_background(0);
    assert!(turn.drained_at().is_some(), "the drain is stamped");
    assert_eq!(turn.drain_grace_until(WAKE_GRACE), None);

    let a = rig.start("nowake-a").await;
    rig.park("nowake-a", &a).await;
    let b = rig.start("nowake-b").await;
    rig.park("nowake-b", &b).await;
    // Three parked, over the cap: `nowake-x` (the oldest) goes at once.
    wait_for(|| x.is_closed(), "nowake-x ends at the cap's first ask").await;
    assert_eq!(
        alive(&[("nowake-a", &a), ("nowake-b", &b)]).await,
        vec![("nowake-a".to_owned(), true), ("nowake-b".to_owned(), true)]
    );

    rig.core.sessions.shutdown().await;
}

/// M6: a wake turn that only ends while parked (its Done alone) answers the
/// drain too, and so does any turn that runs: the person's own.
#[tokio::test]
async fn a_bare_wake_done_answers_the_drain() {
    let rig = Rig::new();
    let x = rig.start("bare-done-x").await;
    rig.park("bare-done-x", &x).await;
    let turn = rig.turn("bare-done-x");
    turn.set_wakes_on_background(true);
    turn.set_background(1);
    turn.set_background(0);
    assert!(turn.drained_at().is_some());
    x.send(done_in("bare-done-x")).unwrap();
    wait_for(
        || turn.drained_at().is_none(),
        "the bare Done answers the drain",
    )
    .await;
    assert!(!x.is_closed());
    rig.core.sessions.shutdown().await;
}

/// M6: the grace holds a session only from the cap and the reaper. The
/// person's Stop still ends it at once, as does shutdown.
#[tokio::test]
async fn a_stop_still_ends_a_session_inside_its_wake_grace() {
    let rig = Rig::new();
    let x = rig.start("stop-x").await;
    rig.park("stop-x", &x).await;
    let turn = rig.turn("stop-x");
    turn.set_wakes_on_background(true);
    turn.set_background(1);
    turn.set_background(0);
    assert!(turn.drain_grace_until(WAKE_GRACE).is_some());
    assert!(
        rig.core
            .sessions
            .interrupt("stop-x")
            .await
            .expect("interrupt")
    );
    wait_for(|| x.is_closed(), "the Stop ends the run inside its grace").await;

    let y = rig.start("shutdown-y").await;
    rig.park("shutdown-y", &y).await;
    let turn = rig.turn("shutdown-y");
    turn.set_wakes_on_background(true);
    turn.set_background(1);
    turn.set_background(0);
    assert!(turn.drain_grace_until(WAKE_GRACE).is_some());
    rig.core.sessions.shutdown().await;
    wait_for(|| y.is_closed(), "shutdown ends the run inside its grace").await;
}

/// A chat pinned warm (the owner's assistant, a channel's thread) is out of
/// the regular cap: parked first, the least recently used of all, it stays
/// while project sessions churn through the cap and the oldest of them end.
#[tokio::test]
async fn a_pinned_session_outlives_churn_past_the_regular_cap() {
    let rig = Rig::new();

    rig.core.sessions.set_keep_warm("assistant", KeepWarm::Primary);
    let assistant = rig.start("assistant").await;
    rig.park("assistant", &assistant).await;

    let p1 = rig.start("p1").await;
    rig.park("p1", &p1).await;
    let p2 = rig.start("p2").await;
    rig.park("p2", &p2).await;
    let p3 = rig.start("p3").await;
    rig.park("p3", &p3).await;
    let p4 = rig.start("p4").await;
    rig.park("p4", &p4).await;

    let feeds = [
        ("assistant", &assistant),
        ("p1", &p1),
        ("p2", &p2),
        ("p3", &p3),
        ("p4", &p4),
    ];
    assert_eq!(
        alive(&feeds).await,
        vec![
            ("assistant".to_owned(), true),
            ("p1".to_owned(), false),
            ("p2".to_owned(), false),
            ("p3".to_owned(), true),
            ("p4".to_owned(), true),
        ],
        "only the regular pool's least recently used end; the pinned one stays"
    );
    rig.core.sessions.set_keep_warm("assistant", KeepWarm::Off);
    rig.core.sessions.shutdown().await;
}

/// A background session (`IdlePriority::Low`: a worker, a helper, a
/// check-in) parked after every open Discussion still goes first when the
/// regular pool is over its cap; the Discussions stay warm.
#[tokio::test]
async fn a_background_session_goes_before_older_discussions() {
    let rig = Rig::new();

    let d1 = rig.start("discussion-1").await;
    rig.park("discussion-1", &d1).await;
    let d2 = rig.start("discussion-2").await;
    rig.park("discussion-2", &d2).await;

    // The newest of all, but background work.
    rig.core.sessions.set_idle_priority("worker", IdlePriority::Low);
    let worker = rig.start("worker").await;
    rig.park("worker", &worker).await;

    wait_for(|| worker.is_closed(), "the background session ends").await;
    assert!(
        !d1.is_closed() && !d2.is_closed(),
        "both Discussions stay warm, the older one too"
    );

    // Back to Normal (its chat ended): a new Discussion past the cap ends
    // the least recently used Discussion as before.
    rig.core.sessions.set_idle_priority("worker", IdlePriority::Normal);
    let d3 = rig.start("discussion-3").await;
    rig.park("discussion-3", &d3).await;
    wait_for(|| d1.is_closed(), "the oldest Discussion ends").await;
    assert!(!d2.is_closed() && !d3.is_closed());
    rig.core.sessions.shutdown().await;
}
