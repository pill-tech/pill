//! Claude Code's mid-turn watchdog, end-turn drain and exit reaper, against
//! the wedging fake CLI in `tests/fixtures/fake-claude-wedge.sh`.
//!
//! - A turn that goes silent, or keeps writing only bookkeeping, past its
//!   bound ends Errored in the words the engine reads back as a silence
//!   (`is_turn_silence_error`), and the wedged process is retired.
//! - An open command, or a question waiting on the person, holds it.
//! - A turn whose last message said it was done (`end_turn`) but whose
//!   `result` never comes settles Completed after the drain and the process
//!   is retired; a `result` in time parks the process warm as ever, and a
//!   `tool_use` message never drains.
//! - A CLI that exits while a descendant holds its stdout open ends the run
//!   within moments, not when the descendant lets go.
//!
//! Every bound is set through the harness's builders: no env.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    CancellationToken, ClaudeHarness, Harness, HarnessError, RunControls, SteerMessage,
    WatchdogConfig,
};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

const BOUND: Duration = Duration::from_millis(1000);

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-claude-wedge.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

/// The fake CLI with a 1 s silence bound and the drain off, unless a test
/// sets its own.
fn harness() -> ClaudeHarness {
    ClaudeHarness::new()
        .with_executable(fixture_path())
        .with_graces(Duration::from_millis(300), Duration::from_millis(300))
        .with_turn_silence(Some(BOUND))
        .with_end_turn_drain(None)
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: String::new(),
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

/// Controls whose input bridge answers every question with `label` after
/// `delay`: a person taking their time.
fn controls(
    label: &'static str,
    delay: Duration,
) -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
    let token = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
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
        steering: steer_rx,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, steer_tx, token)
}

async fn start(
    harness: ClaudeHarness,
    prompt: &str,
) -> (Events, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (run, steer, token) = controls("A", Duration::ZERO);
    let stream = harness.run(request(prompt), run).await.expect("run starts");
    (stream, steer, token)
}

/// Every event up to and including the turn's Done.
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
    .expect("the turn must settle")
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
            result,
            error,
            ..
        }) => (*status, result.clone(), error.clone()),
        other => panic!("the turn must end with a Done, got {other:?}"),
    }
}

fn alive(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn pid_in(file: &Path) -> i32 {
    std::fs::read_to_string(file)
        .expect("the fixture recorded a pid")
        .trim()
        .parse()
        .unwrap()
}

/// The stream ends with nothing after its Done, and the process that wrote
/// `pidfile` is gone.
async fn assert_retired(stream: Events, pidfile: &Path) {
    let rest = tokio::time::timeout(Duration::from_secs(10), stream.collect::<Vec<_>>())
        .await
        .expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid = pid_in(pidfile);
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "the wedged CLI ({pid}) was retired");
}

/// The watchdog ended the turn, saying `ended`: one visible error, and an
/// Errored Done the engine reads as a silence.
fn assert_watchdog_ended(events: &[AgentEvent], ended: &str) {
    let errors = errors(events);
    assert_eq!(errors.len(), 1, "one visible error: {events:?}");
    assert_eq!(
        errors[0],
        format!("Claude {ended} Your next message picks up where it left off.")
    );
    let (status, _, error) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(format!("Claude {ended}").as_str()));
    assert!(error.as_deref().is_some_and(zeron_proto::is_turn_silence_error));
}

#[tokio::test]
async fn a_silent_mid_turn_hang_ends_the_turn_and_retires_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("cli.pid");
    let started = Instant::now();
    let (mut stream, _steer, _token) =
        start(harness(), &format!("scenario:silent-hang {}", pidfile.display())).await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();
    assert!(
        events.contains(&AgentEvent::TextDelta { text: "working".into() }),
        "{events:?}"
    );
    assert_watchdog_ended(&events, "stopped responding for 1 s, so the turn was ended.");
    assert!(elapsed >= BOUND, "fired only after the bound: {elapsed:?}");
    assert!(elapsed < Duration::from_secs(5), "fired near the bound: {elapsed:?}");
    assert_retired(stream, &pidfile).await;
}

#[tokio::test]
async fn a_cli_writing_only_keepalives_stalls_out() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("cli.pid");
    let started = Instant::now();
    let harness = harness().with_turn_watchdog(
        WatchdogConfig::from_idle(Some(BOUND)).with_stalled(Some(Duration::from_millis(1500))),
    );
    let (mut stream, _steer, _token) =
        start(harness, &format!("scenario:keepalive-stall {}", pidfile.display())).await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();
    // The keepalives came every 0.2 s: the idle tier never ran out, the
    // stalled one did.
    assert_watchdog_ended(
        &events,
        "stalled without progress for 1.5 s, so the turn was ended.",
    );
    assert!(elapsed >= Duration::from_millis(1500), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    assert_retired(stream, &pidfile).await;
}

#[tokio::test]
async fn an_open_command_holds_the_watchdog() {
    let (mut stream, _steer, _token) = start(harness(), "scenario:tool-hold").await;
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "no watchdog error: {events:?}");
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("built"));
}

#[tokio::test]
async fn a_question_waiting_on_the_person_holds_the_watchdog() {
    // The person takes twice the bound to answer.
    let (run, _steer, _token) = controls("A", BOUND * 2 + Duration::from_millis(300));
    let mut stream = harness()
        .run(request("scenario:question"), run)
        .await
        .expect("run starts");
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "no watchdog error: {events:?}");
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("answered"));
}

#[tokio::test]
async fn a_missing_result_after_end_turn_settles_completed_and_retires_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("cli.pid");
    let harness = ClaudeHarness::new()
        .with_executable(fixture_path())
        .with_graces(Duration::from_millis(300), Duration::from_millis(300))
        .with_end_turn_drain(Some(Duration::from_millis(500)));
    let started = Instant::now();
    let (mut stream, _steer, _token) =
        start(harness, &format!("scenario:end-turn-wedge {}", pidfile.display())).await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();
    assert!(errors(&events).is_empty(), "no error: {events:?}");
    assert!(
        events.contains(&AgentEvent::TextDelta { text: "the answer".into() }),
        "the reply stands: {events:?}"
    );
    let (status, result, error) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!((result, error), (None, None));
    assert!(elapsed >= Duration::from_millis(500), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    assert_retired(stream, &pidfile).await;
}

/// The live CLI's turn end: `assistant` (`stop_reason: null`), then the
/// `message_delta` saying `end_turn`, then `message_stop`, then no
/// `result`. The drain arms on the `message_delta` (the `message_stop` is
/// the same message ending) and settles the turn Completed.
#[tokio::test]
async fn a_live_end_turn_without_its_result_settles_completed_and_retires_the_cli() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("cli.pid");
    let harness = ClaudeHarness::new()
        .with_executable(fixture_path())
        .with_graces(Duration::from_millis(300), Duration::from_millis(300))
        .with_end_turn_drain(Some(Duration::from_millis(500)));
    let started = Instant::now();
    let (mut stream, _steer, _token) =
        start(harness, &format!("scenario:live-end-turn-wedge {}", pidfile.display())).await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();
    assert!(errors(&events).is_empty(), "no error: {events:?}");
    let (status, result, error) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!((result, error), (None, None));
    assert!(elapsed >= Duration::from_millis(500), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(5), "{elapsed:?}");
    assert_retired(stream, &pidfile).await;
}

/// A new message starting inside the drain is the turn going on: the drain
/// lets go, and the turn ends with its own `result`.
#[tokio::test]
async fn a_message_starting_inside_the_drain_disarms_it() {
    let harness = harness()
        .with_turn_silence(Some(Duration::from_secs(5)))
        .with_end_turn_drain(Some(Duration::from_secs(1)));
    let (mut stream, _steer, _token) = start(harness, "scenario:live-end-turn-continues").await;
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "{events:?}");
    assert!(
        events.contains(&AgentEvent::TextDelta { text: "more".into() }),
        "the turn went on past the first drain: {events:?}"
    );
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("done"));
}

/// A refusal is a failed turn and `max_tokens` one that goes on: neither
/// arms the drain, so neither is ever settled Completed; a wedge after
/// either is the watchdog's to end, Errored.
#[tokio::test]
async fn a_refusal_or_max_tokens_never_drains() {
    for scenario in ["scenario:refusal-wedge", "scenario:max-tokens-wedge"] {
        let harness = harness().with_end_turn_drain(Some(Duration::from_millis(300)));
        let started = Instant::now();
        let (mut stream, _steer, _token) = start(harness, scenario).await;
        let events = until_done(&mut stream).await;
        let elapsed = started.elapsed();
        let (status, _, error) = done(&events);
        assert_eq!(status, DoneStatus::Errored, "{scenario}: {events:?}");
        assert!(
            error.as_deref().is_some_and(zeron_proto::is_turn_silence_error),
            "{scenario}: the watchdog's end, not the drain's: {events:?}"
        );
        assert!(elapsed >= BOUND, "{scenario}: not at the drain: {elapsed:?}");
    }
}

/// Thinking the CLI only counts (`thinking_tokens`) is the model making
/// progress: it never stalls out, however long it runs past the stalled
/// bound.
#[tokio::test]
async fn counted_thinking_is_progress() {
    let harness = harness().with_turn_watchdog(
        WatchdogConfig::from_idle(Some(BOUND)).with_stalled(Some(BOUND)),
    );
    let (mut stream, _steer, _token) = start(harness, "scenario:thinking-tokens").await;
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "no watchdog error: {events:?}");
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("thought"));
}

#[tokio::test]
async fn a_result_in_time_parks_the_cli_warm() {
    let harness = harness().with_end_turn_drain(Some(Duration::from_millis(300)));
    let (mut stream, steer, _token) = start(harness, "scenario:end-turn-then-result").await;
    let events = until_done(&mut stream).await;
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("first"));
    // Well past the drain and the silence bound, parked: nothing more, and
    // the stream stays open.
    let idle = tokio::time::timeout(BOUND * 2, stream.next()).await;
    assert!(idle.is_err(), "parked warm, nothing after the Done: {idle:?}");
    // The same process takes the next message.
    steer
        .send(SteerMessage {
            prompt: "again".into(),
            prompt_prefix: None,
            message_id: None,
            attachments: Vec::new(),
            config: None,
            non_preemptive: false,
        })
        .await
        .unwrap();
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "{events:?}");
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("second"));
}

#[tokio::test]
async fn a_tool_use_message_never_drains() {
    let harness = harness().with_end_turn_drain(Some(Duration::from_millis(300)));
    let (mut stream, _steer, _token) = start(harness, "scenario:tool-use-no-drain").await;
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "{events:?}");
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    // The turn's own result, after the tool: no early settle.
    assert_eq!(result.as_deref(), Some("after tool"));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "t-read")),
        "{events:?}"
    );
}

/// Ends the grandchild a scenario left behind.
fn end_grandchild(pidfile: &Path) {
    if let Ok(pid) = std::fs::read_to_string(pidfile) {
        let _ = std::process::Command::new("kill")
            .args(["-9", pid.trim()])
            .status();
    }
}

#[tokio::test]
async fn a_cli_exiting_under_a_grandchild_holding_stdout_ends_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("grandchild.pid");
    let (mut stream, _steer, _token) = start(
        harness(),
        &format!("scenario:grandchild-after-result {}", pidfile.display()),
    )
    .await;
    let events = until_done(&mut stream).await;
    let (status, result, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(result.as_deref(), Some("bye"));
    // The grandchild holds stdout for 20 s: the run ends on the CLI's exit.
    let ended = Instant::now();
    let rest = tokio::time::timeout(Duration::from_secs(3), stream.collect::<Vec<_>>()).await;
    let waited = ended.elapsed();
    end_grandchild(&pidfile);
    let rest = rest.expect("the run ends once the CLI exits");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    assert!(waited < Duration::from_secs(2), "{waited:?}");
}

#[tokio::test]
async fn a_cli_crashing_under_a_grandchild_holding_stdout_reports_the_crash() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("grandchild.pid");
    let started = Instant::now();
    let (mut stream, _steer, _token) = start(
        harness(),
        &format!("scenario:grandchild-crash {}", pidfile.display()),
    )
    .await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();
    end_grandchild(&pidfile);
    let (status, _, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.unwrap_or_default();
    assert!(error.contains("exited unexpectedly"), "{error}");
    // Not a silence: the crash, with its exit status.
    assert!(!zeron_proto::is_turn_silence_error(&error), "{error}");
    assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
}
