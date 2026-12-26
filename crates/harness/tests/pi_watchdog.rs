//! Pi's mid-turn watchdog (see `crate::watchdog`), against a Pi RPC peer
//! (`fixtures/fake-pi-watchdog.py`): a turn that goes silent, or keeps
//! writing only frames that are no progress, ends Errored in the words the
//! engine reads back as a silence, and its process is retired; a dialog
//! waiting on the person holds it; a run parked between turns never trips
//! it. Bounds are set through the builders, never the environment.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, HarnessError, PiHarness, RunControls, SteerMessage,
    WatchdogConfig,
};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

const BOUND: Duration = Duration::from_secs(1);

fn fixture() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-pi-watchdog.py");
    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    path
}

fn harness(dir: &Path) -> PiHarness {
    PiHarness::new()
        .with_executable(fixture())
        .with_agent_dir(dir.join("agent"))
        .with_session_store(dir.join("index"))
        .with_graces(Duration::from_millis(100), Duration::from_millis(200))
        .with_turn_silence(Some(BOUND))
}

fn request(dir: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: dir.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env: Default::default(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

/// Controls whose input bridge answers every question with `label` after
/// `delay`: a person taking their time.
fn controls(label: &'static str, delay: Duration) -> (RunControls, mpsc::Sender<SteerMessage>) {
    let (tx, rx) = mpsc::channel(8);
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering: rx,
            interrupt: CancellationToken::new(),
            request_input: Box::new(move |questions| {
                let (tx, rx) = oneshot::channel();
                let answers: Vec<UserInputAnswer> = questions
                    .iter()
                    .map(|q| UserInputAnswer {
                        question_id: q.id.clone(),
                        labels: vec![label.into()],
                    })
                    .collect();
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    let _ = tx.send(answers);
                });
                rx
            }),
            turn: Default::default(),
        },
        tx,
    )
}

async fn until_done(stream: &mut Events) -> Vec<AgentEvent> {
    tokio::time::timeout(Duration::from_secs(15), async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let done = matches!(event, AgentEvent::Done { .. });
            events.push(event);
            if done {
                return events;
            }
        }
        panic!("the stream ended before a Done: {events:?}");
    })
    .await
    .expect("the turn settles in time")
}

fn errors(events: &[AgentEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done {
            status,
            error,
            session_id,
            ..
        }) => (*status, error.clone(), session_id.clone()),
        other => panic!("a Done last, got {other:?}"),
    }
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// The stream closes after its Done and the fixture process is gone.
async fn assert_retired(stream: Events, dir: &Path) {
    let rest = tokio::time::timeout(Duration::from_secs(10), stream.collect::<Vec<_>>())
        .await
        .expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid: i32 = std::fs::read_to_string(dir.join("pi.pid"))
        .expect("the fixture recorded its pid")
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "the wedged Pi ({pid}) was retired");
}

/// The watchdog ended the turn saying `ended`: one visible error, an
/// Errored Done the engine reads as a silence, the session kept.
fn assert_watchdog_ended(events: &[AgentEvent], ended: &str) {
    let errors = errors(events);
    assert_eq!(
        errors,
        vec![format!("{ended} Your next message picks up where it left off.")],
        "{events:?}"
    );
    let (status, error, session) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(ended));
    assert!(error.as_deref().is_some_and(zeron_proto::is_turn_silence_error));
    assert_eq!(session.as_deref(), Some("pi-watchdog-session"));
}

#[tokio::test]
async fn a_silent_mid_turn_hang_ends_the_turn_and_retires_pi() {
    let dir = tempfile::tempdir().unwrap();
    let (run, _steer) = controls("unused", Duration::ZERO);
    let started = Instant::now();
    let mut stream = harness(dir.path())
        .run(request(dir.path(), "silent"), run)
        .await
        .expect("run starts");
    let events = until_done(&mut stream).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text == "working")),
        "{events:?}"
    );
    assert_watchdog_ended(&events, "Pi stopped responding for 1 s, so the turn was ended.");
    assert!(started.elapsed() >= BOUND, "only after the bound");
    assert_retired(stream, dir.path()).await;
}

#[tokio::test]
async fn keepalives_alone_stall_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let (run, _steer) = controls("unused", Duration::ZERO);
    let mut stream = harness(dir.path())
        .with_turn_watchdog(WatchdogConfig::from_idle(Some(BOUND)).with_stalled(Some(2 * BOUND)))
        .run(request(dir.path(), "keepalive"), run)
        .await
        .expect("run starts");
    let events = until_done(&mut stream).await;
    assert_watchdog_ended(
        &events,
        "Pi stalled without progress for 2 s, so the turn was ended.",
    );
    assert_retired(stream, dir.path()).await;
}

#[tokio::test]
async fn a_dialog_waiting_on_the_person_holds_the_watchdog() {
    let dir = tempfile::tempdir().unwrap();
    // The person takes well over the bound (and the stalled bound) to answer.
    let (run, _steer) = controls("first", 3 * BOUND + BOUND / 2);
    let mut stream = harness(dir.path())
        .run(request(dir.path(), "question"), run)
        .await
        .expect("run starts");
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "no watchdog error: {events:?}");
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
}

#[tokio::test]
async fn a_run_parked_between_turns_never_trips_the_watchdog() {
    let dir = tempfile::tempdir().unwrap();
    let (run, steer) = controls("unused", Duration::ZERO);
    let mut stream = harness(dir.path())
        .run(request(dir.path(), "quick"), run)
        .await
        .expect("run starts");
    let first = until_done(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    // Parked for longer than every tier.
    tokio::time::sleep(3 * BOUND + BOUND / 2).await;
    steer.send(SteerMessage::text("quick")).await.unwrap();
    let second = until_done(&mut stream).await;
    assert!(errors(&second).is_empty(), "{second:?}");
    assert_eq!(done(&second).0, DoneStatus::Completed, "{second:?}");
}
