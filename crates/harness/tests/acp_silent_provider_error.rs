//! #32234: agy_acp_server 1.5.2 raises only Google's 400/401/403 out of a
//! failed agent step. For a 429 or 5xx it only logs `local_connection.py:526]
//! System step error (HTTP 429): …` (behind the CLI's `harness stderr: Agent
//! run failed: executor run failed: Error 429, …`) and can settle the prompt
//! `end_turn` with no reply, at the start of the turn (Hit #2) or right after
//! its tool calls (Hit #1). Read as written, each such turn "completed" and
//! the hub never heard of the limit. The ACP harness must fail it in words
//! the hub reads as the limit or outage it was, and retire the process; a
//! turn agy retried and answered, one whose tool merely quotes the words, or
//! a later turn of a process whose earlier turn saw such a line, stays a
//! completed turn on a warm process.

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
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-agy-silent-provider-error.sh");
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

/// The turn failed on agy's stderr provider error (one visible error, an
/// Errored Done in words the hub retries and reads as the limit or outage,
/// never as a cause no retry changes) and the process is gone.
async fn assert_failed_and_retired(run: Run, events: &[AgentEvent], said: &[&str]) -> String {
    let (status, error) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("an error");
    assert!(error.starts_with("Antigravity ended the turn on a provider error: HTTP "), "{error}");
    for said in said {
        assert!(error.contains(said), "{said:?} in {error}");
    }
    let lower = error.to_lowercase();
    assert!(!zeron_proto::INVALID_ARGUMENT_PERMANENT.iter().any(|word| lower.contains(word)), "{error}");
    assert_eq!(errors(events), vec![error.clone()], "{events:?}");
    let rest = tokio::time::timeout(Duration::from_secs(10), run.stream.collect::<Vec<_>>()).await.expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid = pid(&run.pidfile);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while alive(pid) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "the agent process ({pid}) was retired");
    error
}

async fn assert_completed_and_warm(run: &mut Run, events: &[AgentEvent]) {
    assert!(errors(events).is_empty(), "{events:?}");
    assert_eq!(done(events), (DoneStatus::Completed, None), "{events:?}");
    let next = tokio::time::timeout(Duration::from_millis(400), run.stream.next()).await;
    assert!(next.is_err(), "the run stays open between turns: {next:?}");
    assert!(alive(pid(&run.pidfile)), "the agent process stays warm");
}

const QUOTA: &[&str] = &[
    "HTTP 429 RESOURCE_EXHAUSTED (QUOTA_EXHAUSTED)",
    "quotaResetDelay: 1h13m47s",
    "quotaResetTimeStamp: 2026-12-19T18:21:55Z",
    "Error 429, Message: Individual quota reached for gemini-4-neon-high. Resets in 1h13m47s.",
];

/// Hit #2: nothing answered the prompt.
#[tokio::test]
async fn a_silent_turn_agy_ended_on_a_429_fails_and_retires_the_process() {
    let mut run = start("quota-at-start", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    let error = assert_failed_and_retired(run, &events, QUOTA).await;
    assert!(!error.contains("local_connection.py"), "{error}");
}

/// Hit #1: the agent acted, then the run ended on the limit with no reply
/// after its tool call.
#[tokio::test]
async fn a_turn_agy_ended_on_a_429_after_its_tool_calls_fails_and_retires_the_process() {
    let mut run = start("quota-after-tool", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolResult { .. })), "{events:?}");
    assert_failed_and_retired(run, &events, QUOTA).await;
}

#[tokio::test]
async fn a_silent_turn_agy_ended_on_a_503_fails_as_the_outage() {
    let mut run = start("outage-at-start", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &events, &["HTTP 503 UNAVAILABLE", "The service is currently unavailable."]).await;
}

/// A persistent process: a turn that answers, then one agy ends on the
/// limit with no reply, fails.
#[tokio::test]
async fn a_later_turn_of_a_warm_process_fails_on_its_own_429() {
    let mut run = start("answer", None, &[]).await.unwrap();
    let first = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &first).await;
    run.steer.send(SteerMessage::text("scenario:quota-at-start")).await.unwrap();
    let second = until_done(&mut run.stream).await;
    assert_failed_and_retired(run, &second, QUOTA).await;
}

/// No false positives: agy's passing retry, a tool quoting the words, and
/// a turn that answered after the line all complete; and the line of one
/// turn never fails a later silent turn of the same process.
#[tokio::test]
async fn retried_quoted_or_answered_errors_never_fail_a_turn() {
    for scenario in ["retry-then-answer", "tool-output-quotes-it", "quota-then-answer"] {
        let mut run = start(scenario, None, &[]).await.unwrap();
        let events = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &events).await;
        // The next prompt clears what this turn's stderr said.
        run.steer.send(SteerMessage::text("scenario:quiet")).await.unwrap();
        let next = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &next).await;
    }
}

/// A silent turn with nothing on stderr stays completed, as before.
#[tokio::test]
async fn a_silent_turn_with_nothing_on_stderr_stays_completed() {
    let mut run = start("quiet", None, &[]).await.unwrap();
    let events = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &events).await;
}

/// M4: the prompt's response races agy's stderr lines with no pause
/// between them: the turn still fails on the 429 (the bounded grace an
/// unanswered `end_turn` waits for a line behind its response).
#[tokio::test]
async fn a_429_racing_the_prompts_response_still_fails_the_turn() {
    for _ in 0..5 {
        let mut run = start("quota-no-sleep", None, &[]).await.unwrap();
        let events = until_done(&mut run.stream).await;
        assert_failed_and_retired(run, &events, QUOTA).await;
    }
}

/// Waits for the fixture to have the first prompt in hand (it writes its
/// pid then), so a steer preempts it rather than riding it.
async fn prompt_taken(run: &Run) {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !std::fs::read_to_string(&run.pidfile).is_ok_and(|pid| !pid.trim().is_empty()) {
        assert!(std::time::Instant::now() < deadline, "the fixture never took the prompt");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // Its stderr lines (if any) a moment ahead of our cancel.
    tokio::time::sleep(Duration::from_millis(400)).await;
}

fn steered(events: &[AgentEvent]) -> usize {
    events.iter().filter(|e| matches!(e, AgentEvent::Steered { .. })).count()
}

fn text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Step 3 P1-1: a steer's preempt makes agy log the run our cancel ended
/// as `Agent run failed: …`, in words that say it was cancelled (the MCP
/// start it aborted) or in words that never do, and settle the prompt
/// `cancelled`. That is our own cancel, no provider error, at a silent
/// start or after a tool call: the steer continues in the same warm
/// process, with no Error and no Errored Done.
#[tokio::test]
async fn a_steer_preempt_agy_logs_as_a_failed_run_continues_with_the_steer() {
    for scenario in ["preempt-silent", "preempt-after-tool"] {
        for says in ["mcp", "plain"] {
            let mut run = start(&format!("{scenario} cancel-says:{says}"), None, &[]).await.unwrap();
            prompt_taken(&run).await;
            let first = pid(&run.pidfile);
            run.steer.send(SteerMessage::text("steer-one")).await.unwrap();
            let events = until_done(&mut run.stream).await;
            assert!(errors(&events).is_empty(), "{scenario} {says}: {events:?}");
            assert_eq!(done(&events), (DoneStatus::Completed, None), "{scenario} {says}: {events:?}");
            assert_eq!(steered(&events), 1, "{scenario} {says}: {events:?}");
            assert!(text(&events).ends_with("All done."), "{scenario} {says}: {events:?}");
            assert_completed_and_warm(&mut run, &events).await;
            assert_eq!(pid(&run.pidfile), first, "{scenario} {says}: the same process");
        }
    }
}

/// Step 3 P1-1: a genuine 429 agy logged before the steer's preempt (or
/// one racing it, after our cancel) still fails the turn the preempt cut,
/// as the limit it was: the steer never goes into that process, stays
/// unconfirmed for the engine, and the process is retired.
#[tokio::test]
async fn a_429_before_or_racing_a_steer_preempt_fails_the_cut_turn() {
    for scenario in ["preempt-after-429", "preempt-silent cancel-says:429"] {
        let mut run = start(scenario, None, &[]).await.unwrap();
        prompt_taken(&run).await;
        run.steer.send(SteerMessage::text("steer-one")).await.unwrap();
        let events = until_done(&mut run.stream).await;
        assert_eq!(steered(&events), 0, "{scenario}: the steer stays unconfirmed: {events:?}");
        assert!(!text(&events).contains("All done."), "{scenario}: {events:?}");
        assert_failed_and_retired(run, &events, QUOTA).await;
    }
}
