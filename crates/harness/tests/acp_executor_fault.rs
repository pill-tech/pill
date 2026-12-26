//! B129: `antigravity-cli` handed a gateway it refuses (plain `http://` to a
//! non-loopback host) writes `Ignoring admin settings: …` to stderr,
//! advertises no models, and settles every prompt `end_turn` with nothing,
//! or only its warnings, as the reply. Read as written, each such turn
//! "completed". The ACP harness must fail it, say why, and retire the
//! process; a turn that answers in words of its own or acts stays a
//! completed turn on a warm process. A blank or `default` model, or a
//! session asked for a model that advertises none, never reaches a prompt.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{AcpHarness, CancellationToken, Harness, HarnessError, RunControls, SteerMessage, TurnControl};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer, UserInputQuestion};

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-agy-executor-fault.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn antigravity() -> AcpHarness {
    AcpHarness::antigravity().with_executable(fixture_path())
}

fn request(prompt: &str, cwd: &Path, model: Option<&str>, env: &[(&str, &str)]) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: model.map(str::to_owned),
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
        env: env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_questions: Vec<UserInputQuestion>| oneshot::channel::<Vec<UserInputAnswer>>().1),
        steering: steer_rx,
        interrupt: interrupt.clone(),
        turn: TurnControl::default(),
    };
    (controls, steer_tx, interrupt)
}

struct Run {
    stream: Events,
    steer: mpsc::Sender<SteerMessage>,
    _interrupt: CancellationToken,
    pidfile: PathBuf,
    _dir: tempfile::TempDir,
}

async fn start(scenario: &str, model: Option<&str>, env: &[(&str, &str)]) -> Result<Run, HarnessError> {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let (controls, steer, interrupt) = controls();
    let prompt = format!("scenario:{scenario} pidfile:{}", pidfile.display());
    let stream = antigravity().run(request(&prompt, dir.path(), model, env), controls).await?;
    Ok(Run { stream, steer, _interrupt: interrupt, pidfile, _dir: dir })
}

const FAULT: &[(&str, &str)] = &[("FAKE_AGY_FAULT", "1")];

/// Every event up to and including the turn's Done.
async fn until_done(stream: &mut Events) -> Vec<AgentEvent> {
    tokio::time::timeout(Duration::from_secs(20), async {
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

/// Every error the run says, as text, until its stream ends: `Err` items,
/// `Error` events and a `Done`'s error.
async fn every_error(mut stream: Events) -> Vec<String> {
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut said = Vec::new();
        while let Some(event) = stream.next().await {
            match event {
                Err(error) => said.push(error.to_string()),
                Ok(AgentEvent::Error { message }) => said.push(message),
                Ok(AgentEvent::Done { error: Some(error), .. }) => said.push(error),
                Ok(_) => {}
            }
        }
        said
    })
    .await
    .expect("the run must end")
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done { status, error, .. }) => (*status, error.clone()),
        other => panic!("the turn must end with a Done, got {other:?}"),
    }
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

fn pid(pidfile: &Path) -> i32 {
    std::fs::read_to_string(pidfile).expect("the fixture recorded its pid").trim().parse().unwrap()
}

fn alive(pid: i32) -> bool {
    std::process::Command::new("kill").args(["-0", &pid.to_string()]).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
}

/// The turn failed on `said` (one visible error, an Errored Done in words
/// no retry changes) and the process is gone.
async fn assert_failed_and_retired(run: Run, events: &[AgentEvent], said: &str) {
    let (status, error) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("an error");
    assert!(error.starts_with("Antigravity could not run the turn: "), "{error}");
    assert!(error.contains(said), "{error}");
    let lower = error.to_lowercase();
    assert!(zeron_proto::INVALID_ARGUMENT_PERMANENT.iter().any(|word| lower.contains(word)), "{error}");
    assert_eq!(errors(events), vec![error.clone()], "{events:?}");
    let rest = tokio::time::timeout(Duration::from_secs(10), run.stream.collect::<Vec<_>>()).await.expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid = pid(&run.pidfile);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while alive(pid) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "the broken agent process ({pid}) was retired");
}

async fn assert_completed_and_warm(run: &mut Run, events: &[AgentEvent]) {
    assert!(errors(events).is_empty(), "{events:?}");
    assert_eq!(done(events), (DoneStatus::Completed, None), "{events:?}");
    let next = tokio::time::timeout(Duration::from_millis(400), run.stream.next()).await;
    assert!(next.is_err(), "the run stays open between turns: {next:?}");
    assert!(alive(pid(&run.pidfile)), "the agent process stays warm");
}

#[tokio::test]
async fn a_silent_turn_after_agy_dropped_its_admin_settings_fails_and_retires_the_process() {
    let mut run = start("silent", None, FAULT).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &events, "Ignoring admin settings: invalid admin settings").await;
}

#[tokio::test]
async fn a_warning_only_turn_after_agy_dropped_its_admin_settings_fails() {
    let mut run = start("warnings", None, FAULT).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &events, "Ignoring admin settings").await;
}

#[tokio::test]
async fn an_executor_fault_streamed_as_the_whole_reply_fails_without_stderr() {
    let mut run = start("warnings", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &events, "failed to construct executor: plan model not specified").await;
}

#[tokio::test]
async fn a_real_answer_or_a_turn_that_acted_stays_completed_despite_the_stderr_fault() {
    for scenario in ["answer", "quoted", "tool"] {
        let mut run = start(scenario, None, FAULT).await.unwrap();
        let events = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &events).await;
    }
}

#[tokio::test]
async fn a_silent_turn_with_nothing_on_stderr_stays_completed() {
    let mut run = start("silent", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &events).await;
}

#[tokio::test]
async fn a_blank_or_default_model_never_starts_antigravity() {
    for model in ["default", "Default", "", "  "] {
        let error = match start("answer", Some(model), &[]).await {
            Err(error) => error,
            Ok(_) => panic!("{model:?} must not start a run"),
        };
        assert!(error.to_string().contains("plan model not specified"), "{model:?}: {error}");
    }
}

#[tokio::test]
async fn a_session_that_advertises_no_models_fails_before_any_prompt() {
    let run = start("answer", Some("gemini-3.7-flash-high"), &[("FAKE_AGY_CATALOG", "none"), ("FAKE_AGY_FAULT", "1")]).await.unwrap();
    let said = every_error(run.stream).await;
    assert!(said.iter().any(|error| error.contains("agent does not advertise requested model gemini-3.7-flash-high")), "{said:?}");
    assert!(said.iter().any(|error| error.contains("Ignoring admin settings")), "stderr's fault is said too: {said:?}");

    // Without the stderr fault, a fresh session is still refused.
    let run = start("answer", Some("gemini-3.7-flash-high"), &[("FAKE_AGY_CATALOG", "none")]).await.unwrap();
    let said = every_error(run.stream).await;
    assert!(said.iter().any(|error| error.contains("agent does not advertise requested model")), "{said:?}");
}

#[tokio::test]
async fn a_session_that_advertises_the_requested_model_runs() {
    let mut run = start("answer", Some("gemini-3.7-flash-high"), &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &events).await;
}

/// B129 (Review 1 P2-3): a fault agy wrote to stderr no longer counts once a
/// turn of the process answered or acted despite it: a later silent or
/// reasoning-only turn of the warm process completes, never fails on it.
#[tokio::test]
async fn a_stderr_fault_a_turn_answered_despite_never_fails_a_later_turn() {
    // Written at start-up, then a turn that answers.
    let mut run = start("answer", None, FAULT).await.unwrap();
    let first = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &first).await;
    for next in ["scenario:silent", "scenario:reasoning"] {
        run.steer.send(SteerMessage::text(next)).await.unwrap();
        let events = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &events).await;
    }

    // Written mid-turn by a turn that still answered.
    let mut run = start("fault-then-answer", None, &[]).await.unwrap();
    let first = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &first).await;
    run.steer.send(SteerMessage::text("scenario:reasoning")).await.unwrap();
    let second = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &second).await;

    // A turn that acted clears it too.
    let mut run = start("tool", None, FAULT).await.unwrap();
    let first = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &first).await;
    run.steer.send(SteerMessage::text("scenario:silent")).await.unwrap();
    let second = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &second).await;
}

/// The setup fault still counts for the first prompt: a reasoning-only first
/// turn fails on it.
#[tokio::test]
async fn a_setup_fault_still_fails_a_reasoning_only_first_turn() {
    let mut run = start("reasoning", None, FAULT).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &events, "Ignoring admin settings").await;
}
