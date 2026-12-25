//! Codex's turn watchdog and wedged-pipe reaper, against
//! `tests/fixtures/fake-codex-watchdog.sh`.
//!
//! - An app-server that starts a turn and goes silent ends the turn Errored
//!   in the words the engine reads back as turn silence, and is retired.
//! - One that keeps writing only bookkeeping (token usage, rate limits,
//!   thread status) while the model makes no progress is ended as stalled.
//! - Parked between turns, nothing runs: a quiet app-server takes the next
//!   message as ever.
//! - An app-server that exits while a grandchild holds its stdout open ends
//!   the run within moments, and the grandchild goes with its group.
//!
//! Bounds come from the harness's builders, never the process environment.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    CancellationToken, CodexHarness, Harness, HarnessError, RunControls, SteerMessage, TurnControl,
    WatchdogConfig,
};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-codex-watchdog.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> CodexHarness {
    CodexHarness::new()
        .with_executable(fixture_path())
        .with_graces(Duration::from_millis(100), Duration::from_millis(300))
}

fn request(prompt: &str, cwd: &Path) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: Some("gpt-6.1-terra".into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: cwd.display().to_string(),
        sandbox: SandboxLevel::DangerFullAccess,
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

struct Run {
    stream: Events,
    steer: mpsc::Sender<SteerMessage>,
    _token: CancellationToken,
    _turn: TurnControl,
    dir: tempfile::TempDir,
}

async fn start(harness: CodexHarness, scenario: &str) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let (steer, steer_rx) = mpsc::channel(8);
    let token = CancellationToken::new();
    let turn = TurnControl::default();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        steering: steer_rx,
        interrupt: token.clone(),
        turn: turn.clone(),
    };
    let stream = harness
        .run(request(&format!("scenario:{scenario}"), dir.path()), controls)
        .await
        .expect("run starts");
    Run {
        stream,
        steer,
        _token: token,
        _turn: turn,
        dir,
    }
}

/// Every event up to and including the turn's Done.
async fn until_done(stream: &mut Events) -> Vec<AgentEvent> {
    tokio::time::timeout(Duration::from_secs(10), async {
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
    .expect("the turn settles")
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

fn read_pid(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn gone_within(pid: i32, within: Duration) -> bool {
    let until = Instant::now() + within;
    while alive(pid) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

/// The rest of the stream closes (nothing after the Done) and the
/// app-server is gone.
async fn assert_retired(run: Run) {
    let Run {
        stream, dir, steer, ..
    } = run;
    let rest = tokio::time::timeout(Duration::from_secs(5), stream.collect::<Vec<_>>())
        .await
        .expect("the stream closes once the app-server is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    drop(steer);
    let app = read_pid(&dir.path().join("codex.pid")).expect("pid");
    assert!(
        gone_within(app, Duration::from_secs(5)).await,
        "the wedged app-server ({app}) is retired"
    );
}

/// The watchdog ended the turn: one visible error, an Errored Done in the
/// engine's turn-silence words, the thread kept.
fn assert_watchdog_ended(events: &[AgentEvent], ended: &str) {
    let errors = errors(events);
    assert_eq!(errors.len(), 1, "one visible error: {events:?}");
    assert_eq!(
        errors[0],
        format!("{ended} Your next message picks up where it left off.")
    );
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(ended));
    assert!(error.as_deref().is_some_and(zeron_proto::is_turn_silence_error));
    assert_eq!(session_id.as_deref(), Some("th-w"));
}

#[tokio::test]
async fn a_silent_mid_turn_hang_ends_the_turn_and_retires_the_app_server() {
    let began = Instant::now();
    let mut run = start(
        harness().with_turn_silence(Some(Duration::from_millis(500))),
        "silent-hang",
    )
    .await;
    let events = until_done(&mut run.stream).await;
    let took = began.elapsed();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("working"))),
        "{events:?}"
    );
    assert_watchdog_ended(
        &events,
        "Codex stopped responding for 0.5 s, so the turn was ended.",
    );
    assert!(took >= Duration::from_millis(500), "after the bound: {took:?}");
    assert!(took < Duration::from_secs(3), "{took:?}");
    assert_retired(run).await;
}

#[tokio::test]
async fn bookkeeping_without_progress_ends_the_turn_as_stalled() {
    let config = WatchdogConfig {
        first_progress: Some(Duration::from_secs(1)),
        idle: Some(Duration::from_secs(1)),
        stalled: Some(Duration::from_millis(1500)),
    };
    let began = Instant::now();
    let mut run = start(harness().with_turn_watchdog(config), "keepalive-stall").await;
    let events = until_done(&mut run.stream).await;
    let took = began.elapsed();
    assert_watchdog_ended(
        &events,
        "Codex stalled without progress for 1.5 s, so the turn was ended.",
    );
    // The keepalives arrived every 0.2 s: the idle bound alone never ran out.
    assert!(took >= Duration::from_millis(1500), "{took:?}");
    assert!(took < Duration::from_secs(4), "{took:?}");
    assert_retired(run).await;
}

#[tokio::test]
async fn a_parked_app_server_never_trips_the_watchdog() {
    let mut run = start(
        harness().with_turn_silence(Some(Duration::from_millis(300))),
        "ok",
    )
    .await;
    let first = until_done(&mut run.stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    // Parked well past every tier (first progress, idle, stalled 0.9 s).
    let quiet = tokio::time::timeout(Duration::from_millis(1500), run.stream.next()).await;
    assert!(quiet.is_err(), "nothing while parked: {quiet:?}");
    run.steer
        .send(SteerMessage::text("scenario:ok again"))
        .await
        .unwrap();
    let second = until_done(&mut run.stream).await;
    assert!(errors(&second).is_empty(), "{second:?}");
    assert_eq!(done(&second).0, DoneStatus::Completed, "{second:?}");
}

#[tokio::test]
async fn an_app_server_exiting_under_a_held_stdout_is_reaped_at_once() {
    let began = Instant::now();
    // No watchdog: only the reaper may end this run.
    let mut run = start(harness().with_turn_silence(None), "exit-held-stdout").await;
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        while let Some(event) = run.stream.next().await {
            match event {
                Ok(event) => events.push(event),
                Err(error) => events.push(AgentEvent::Error {
                    message: error.to_string(),
                }),
            }
        }
        events
    })
    .await
    .expect("the run ends without waiting for the held stdout");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(5), "took {took:?}");
    let dones: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(dones.len(), 1, "exactly one end: {events:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "a lost app-server never completes: {events:?}");
    assert!(
        dones[0]
            .1
            .as_deref()
            .is_some_and(|e| e.contains("exited unexpectedly")),
        "{events:?}"
    );
    let grandchild = read_pid(&run.dir.path().join("grandchild.pid")).expect("grandchild pid");
    let reaped = gone_within(grandchild, Duration::from_secs(3)).await;
    if !reaped {
        // SAFETY: cleanup of the fixture's own sleeper.
        unsafe { libc::kill(grandchild, libc::SIGKILL) };
    }
    assert!(reaped, "the grandchild holding stdout goes with the group");
}
