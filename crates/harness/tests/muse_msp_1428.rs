#![cfg(unix)]
//! The Muse driver against Muse Code 1.4.28's MSP v1 surface, on the stand-in
//! `muse serve` (fixtures/muse/fake-muse.py): the handshake, a retried model
//! attempt, typed turn errors, the session lifecycle notifications, queued
//! prompts Muse reclaims, background calls, resume refusals, and a host whose
//! pipes outlive it or close while it lives.
use futures::StreamExt;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, MuseHarness, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, ReasoningLevel, RunRequest, SandboxLevel, ToolCall,
};

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/muse")
}

/// The fake as `muse`, run in place beside the catalog it serves (git keeps
/// it executable). Never a per-test copy: exec'ing a just-written file races
/// another test thread's fork() still holding its write fd (Linux ETXTBSY).
fn harness() -> MuseHarness {
    MuseHarness::new()
        .with_executable(fixtures().join("fake-muse.py"))
        .with_graces(Duration::from_millis(500), Duration::from_millis(500))
}

fn request(dir: &Path, scenario: &str, prompt: &str) -> RunRequest {
    let work = dir.join("work");
    std::fs::create_dir_all(&work).unwrap();
    RunRequest {
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: AccessMode::Supervised,
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        bare_system_prompt: None,
        env: [
            (
                "MUSE_FAKE_SCENARIO".to_string(),
                fixtures()
                    .join(format!("{scenario}.ndjson"))
                    .display()
                    .to_string(),
            ),
            ("MUSE_FAKE_LOG".to_string(), dir.display().to_string()),
        ]
        .into_iter()
        .collect(),
        extra_mcp: Vec::new(),
    }
}

struct Controls {
    steer: mpsc::Sender<SteerMessage>,
    turn: TurnControl,
    _interrupt: CancellationToken,
}

fn controls() -> (RunControls, Controls) {
    let (steer, steering) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering,
            interrupt: interrupt.clone(),
            request_input: Box::new(|_| {
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(Vec::new());
                rx
            }),
            turn: turn.clone(),
        },
        Controls {
            steer,
            turn,
            _interrupt: interrupt,
        },
    )
}

type Events = futures::stream::BoxStream<'static, Result<AgentEvent, zeron_harness::HarnessError>>;

async fn turn(stream: &mut Events) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(20), stream.next())
            .await
            .expect("turn timed out")
            .expect("stream ended before Done")
            .unwrap();
        let done = matches!(event, AgentEvent::Done { .. });
        events.push(event);
        if done {
            return events;
        }
    }
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done {
            status,
            error,
            session_id,
            ..
        }) => (*status, error.clone(), session_id.clone()),
        other => panic!("turn did not end with Done: {other:?}"),
    }
}

fn texts(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn notes(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn log(dir: &Path, name: &str) -> Vec<Value> {
    std::fs::read_to_string(dir.join(name))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn sent<'a>(frames: &'a [Value], method: &str) -> Vec<&'a Value> {
    frames.iter().filter(|f| f["method"] == method).collect()
}

fn position(frames: &[Value], method: &str, nth: usize) -> usize {
    frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f["method"] == method)
        .nth(nth)
        .unwrap_or_else(|| panic!("{method} #{nth} was not sent"))
        .0
}

/// The stream ends once steering closes and the runtime is idle.
async fn ends(mut stream: Events, controls: Controls) {
    drop(controls.steer);
    let rest = tokio::time::timeout(Duration::from_secs(10), async {
        let mut rest = Vec::new();
        while let Some(event) = stream.next().await {
            rest.push(event.unwrap());
        }
        rest
    })
    .await
    .expect("runtime did not shut down");
    assert!(rest.is_empty(), "unexpected events after the last turn: {rest:?}");
}

/// Whether process `pid` still runs (a zombie waiting on its reaper does not).
fn alive(pid: i64) -> bool {
    match std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
    {
        Ok(out) => {
            let stat = String::from_utf8_lossy(&out.stdout);
            let stat = stat.trim();
            !stat.is_empty() && !stat.starts_with('Z')
        }
        Err(_) => std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|s| s.success()),
    }
}

async fn gone(pid: i64) -> bool {
    for _ in 0..30 {
        if !alive(pid) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

/// The handshake names Pill and asks only for stable v1; the session's
/// standing effort is set; queries carry no `commandId`.
#[tokio::test]
async fn a_session_speaks_stable_v1_as_pill_and_sets_its_standing_effort() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "effort", "hi");
    request.reasoning = Some(ReasoningLevel::High);
    let (run, controls) = controls();
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let init = sent(&frames, "initialize")[0];
    assert_eq!(init["params"]["clientInfo"]["name"], "pill");
    assert_eq!(init["params"]["clientInfo"]["title"], "pill.dev");
    assert!(init["params"]["clientInfo"]["version"].is_string());
    // For `admitSessionMcpServers` alone, the one member not in stable v1.
    assert_eq!(init["params"]["capabilities"]["experimentalApi"], true);
    assert!(init["params"].get("commandId").is_none());
    let effort = sent(&frames, "session/setReasoningEffort");
    assert_eq!(effort.len(), 1, "{frames:?}");
    assert_eq!(effort[0]["params"]["reasoningEffort"], "high");
    assert!(effort[0]["params"]["commandId"].is_string());
    // Set before the first prompt, which also carries the turn's own tier.
    assert!(position(&frames, "session/setReasoningEffort", 0) < position(&frames, "turn/start", 0));
    assert_eq!(sent(&frames, "turn/start")[0]["params"]["reasoningEffort"], "high");
}

/// The title run's instructions ride `SessionConfig.developerPrompt`.
#[tokio::test]
async fn a_title_run_sends_its_instructions_as_the_developer_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls();
    let mut stream = harness
        .run_title(request(dir.path(), "simple", "fix the login bug"), run)
        .await
        .unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    let frames = log(dir.path(), "inbound.ndjson");
    let start = sent(&frames, "session/start")[0];
    assert_eq!(
        start["params"]["config"]["developerPrompt"],
        zeron_harness::TITLE_INSTRUCTIONS
    );
    assert!(start["params"]["config"].get("mcpServers").is_none());
    // Its workspace is not trusted, so there is nothing to keep out.
    assert!(start["params"]["config"].get("admitSessionMcpServers").is_none());
    assert_eq!(log(dir.path(), "launch.ndjson")[0]["env"]["MUSE_EXPERIMENTAL_SESSION_MCP_ADMISSION"], Value::Null);
    // No standing effort and no account surface on a title host either.
    assert!(sent(&frames, "session/setReasoningEffort").is_empty());
    assert_eq!(
        sent(&frames, "initialize")[0]["params"]["capabilities"]["experimentalApi"],
        false
    );
}

/// A model attempt Muse retries after streaming part of a reply takes that
/// part back (`AttemptReset`), and its late re-send never duplicates the
/// retried reply; `turn/foregroundCompleted` does not end the turn.
#[tokio::test]
async fn a_retried_model_attempt_takes_back_its_partial_reply() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "retry", "retry please"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(texts(&events), ["PARTIAL-TR", "Whole reply."], "{events:?}");
    let partial = events
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "PARTIAL-TR"))
        .unwrap();
    let resets: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, AgentEvent::AttemptReset))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(resets.len(), 1, "one reset for one abandoned attempt: {events:?}");
    let retried = events
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "Whole reply."))
        .unwrap();
    assert!(
        partial < resets[0] && resets[0] < retried,
        "the reset sits between the abandoned and the retried text: {events:?}"
    );
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
}

/// A failed turn's typed `TurnError` with its `QuotaDetail`: the limit and
/// when it resets, in words pill reads a limit from.
#[tokio::test]
async fn a_quota_failure_says_its_limit_and_reset_time() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "turn-error", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert!(session.is_some());
    let error = error.unwrap();
    assert_eq!(
        error,
        "Muse hit its plan usage limit; it resets at 2026-12-11T12:00:00Z. Muse said: \
         You've reached your Muse limit"
    );
    assert_eq!(
        zeron_proto::run_errors::provider_problem(&error),
        Some(zeron_proto::run_errors::ProviderProblem::LimitReached)
    );
    ends(stream, controls).await;
}

/// Muse unloads the idle session (`session/closed`): the next prompt resumes
/// it before its `turn/start`, and a provider that cannot serve the model
/// (`session/modelRouteUnserved`) is said as a note.
#[tokio::test]
async fn a_closed_session_is_resumed_before_the_next_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "lifecycle", "one"), run)
        .await
        .unwrap();
    let first = turn(&mut stream).await;
    assert_eq!(texts(&first), ["One."]);
    assert_eq!(done(&first).0, DoneStatus::Completed);
    // Muse unloads the idle session right after the turn: let that land
    // before the next prompt (the order a real idle unload has).
    tokio::time::sleep(Duration::from_millis(300)).await;
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    let second = turn(&mut stream).await;
    assert!(
        second.iter().any(|e| matches!(e, AgentEvent::Steered { .. })),
        "{second:?}"
    );
    assert_eq!(texts(&second), ["Two."]);
    let said = notes(&second);
    assert_eq!(said.len(), 1, "{second:?}");
    assert!(said[0].contains("can't serve muse-spark-1.3"), "{}", said[0]);
    assert_eq!(done(&second).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let resume = position(&frames, "session/resume", 0);
    assert!(resume < position(&frames, "session/setApprovalMode", 0));
    assert!(resume < position(&frames, "turn/start", 1));
    assert_eq!(sent(&frames, "session/resume")[0]["params"]["excludeItems"], true);
}

/// Muse reports an unload while the next prompt's `turn/start` is still
/// unanswered: that turn is not ended for it; Muse's answer decides it.
#[tokio::test]
async fn an_unload_reported_before_a_prompts_answer_leaves_that_turn_to_muse() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "closed-race", "one"), run)
        .await
        .unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    let second = turn(&mut stream).await;
    assert!(notes(&second).is_empty(), "{second:?}");
    assert_eq!(texts(&second), ["Two."]);
    assert_eq!(done(&second), (DoneStatus::Completed, None, done(&second).2));
    ends(stream, controls).await;
}

/// The live view fails mid-turn: the turn ends in plain words (it would
/// otherwise wait forever for events that no longer arrive) and is stopped
/// in Muse.
#[tokio::test]
async fn a_lost_view_ends_the_turn_instead_of_hanging() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "view-lost", "go"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert!(session.is_some(), "the session is kept for the next message");
    assert!(error.unwrap().contains("lost this session's live events"));
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let turn_id = sent(&frames, "turn/start")[0]["params"]["commandId"].clone();
    assert_eq!(sent(&frames, "turn/interrupt")[0]["params"]["turnId"], turn_id);
}

/// A queued prompt Muse reclaims (`turn/unqueued`) is never confirmed as
/// delivered.
#[tokio::test]
async fn a_reclaimed_queued_prompt_is_never_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "unqueued", "first"), run)
        .await
        .unwrap();
    controls.steer.send(SteerMessage::text("second")).await.unwrap();
    let events = turn(&mut stream).await;
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Steered { .. })),
        "{events:?}"
    );
    assert_eq!(texts(&events), ["Only one."]);
    assert_eq!(done(&events).0, DoneStatus::Completed);
    ends(stream, controls).await;
}

/// A call Muse sends to the background ends its row, is held as background
/// work with its streamed output, and the person's stop reaches Muse as
/// `task/stop`.
#[tokio::test]
async fn a_background_call_is_held_and_stoppable() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "background", "start the server"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert!(events.iter().any(|e| matches!(e,
        AgentEvent::ToolCall { id, call: ToolCall::Exec { command, .. } } if id == "bg-1" && command == "npm run dev")));
    assert!(events.iter().any(|e| matches!(e,
        AgentEvent::ToolResult { id, is_error: false, exit_code: None, output: Some(o), .. }
            if id == "bg-1" && o == "Running in the background")));
    assert_eq!(done(&events).0, DoneStatus::Completed);
    let mut processes = controls.turn.watch_background_processes();
    let listed = processes.borrow().clone();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].id, "bg-1");
    assert_eq!(listed[0].command, "npm run dev");
    assert!(controls.turn.background_live());
    let turn_control = controls.turn.clone();
    let output = tokio::task::spawn_blocking(move || turn_control.background_output("bg-1"))
        .await
        .unwrap()
        .expect("its output is kept");
    assert!(output.text.contains("ready on :3000"), "{output:?}");
    assert!(controls.turn.stop_background_process("bg-1"));
    tokio::time::timeout(Duration::from_secs(10), async {
        while !processes.borrow().is_empty() {
            processes.changed().await.unwrap();
        }
    })
    .await
    .expect("the stopped call leaves the background");
    assert!(!controls.turn.background_live());
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let stop = sent(&frames, "task/stop");
    assert_eq!(stop.len(), 1);
    assert_eq!(stop[0]["params"]["taskId"], "bg-1");
    assert!(stop[0]["params"]["commandId"].is_string());
}

/// Muse Code 1.5.0 yields a `bash` past its `yield_time_ms` with no
/// `background` flag or `releaseCause` (live session 01a28923): rev 5 is
/// still in progress with `backgroundStatus: backgrounded` and the report
/// the model is given, naming the command by `work_id`, `session_id` and
/// `chunk_id`, never its item id; rev 6 carries its raw output; a
/// `backgroundTerminalCompletion` (`turnId: null`) ends it; rev 7 is a
/// terminal re-send with `backgroundStatus` still set. Held from its yield,
/// marked by the ids the model was shown (or by none: Muse calls the tool
/// with `{}`), the wait ends with the command, between turns or in one; a
/// later command reusing `session_id` 1 and `exec-1-1` inherits nothing.
#[tokio::test]
async fn a_yielded_command_is_waited_on_by_its_shown_ids_until_it_ends() {
    const WORK_1: &str = "work.v1.managed_bash.sha256.470433cec3d4ddae489572370aa5af7912f590e801a4658ce912d3bd1cbe6bfe";
    const PROBE_1: &str = "01a28923-f232-7de0-b0a6-d9da762c13c4";
    const PROBE_2: &str = "01a2892b-9dbe-7900-bf1c-524d8b1e7628";
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "yield", "run the probes"), run)
        .await
        .unwrap();
    let held_back = |events: &[AgentEvent], id: &str| {
        events.iter().any(|e| matches!(e,
            AgentEvent::ToolResult { id: row, is_error: false, output: Some(o), .. }
                if row == id && o == "Running in the background"))
    };
    let events = turn(&mut stream).await;
    assert!(held_back(&events, PROBE_1), "{events:?}");
    assert_eq!(done(&events).0, DoneStatus::Completed);
    let mut processes = controls.turn.watch_background_processes();
    let listed = |p: &tokio::sync::watch::Receiver<Vec<zeron_proto::BackgroundTask>>| {
        p.borrow().iter().map(|t| t.id.clone()).collect::<Vec<_>>()
    };
    assert_eq!(listed(&processes), [PROBE_1]);
    assert_eq!(processes.borrow()[0].command, "sleep 150 && echo M7B_MUSE_WAKE_OK");
    let waiting = controls.turn.watch_waiting();
    let ids = |w: &tokio::sync::watch::Receiver<Vec<zeron_proto::WaitingOn>>| {
        w.borrow().iter().map(|w| w.id.clone()).collect::<Vec<_>>()
    };
    assert!(ids(&waiting).is_empty(), "nothing is waited on until the agent says so");
    // The ids as the model passed them live: `[work_id, "1", "exec-1-1"]`.
    let marked = controls
        .turn
        .mark_awaited(&[WORK_1.into(), "1".into(), "exec-1-1".into(), "exec-9-9".into()], true)
        .unwrap();
    assert_eq!(marked.matched, [WORK_1, "1", "exec-1-1"]);
    assert_eq!(marked.unmatched, ["exec-9-9"]);
    assert_eq!(ids(&waiting), [PROBE_1]);

    // Probe 1 ends between turns: its wait with it. Muse wakes the agent,
    // which starts probe 2.
    let events = turn(&mut stream).await;
    assert!(held_back(&events, PROBE_2), "{events:?}");
    assert_eq!(listed(&processes), [PROBE_2]);
    assert!(ids(&waiting).is_empty(), "probe 2 reuses session 1 and exec-1-1: it inherits no mark");
    // Muse 1.5.0 calls the tool with `{}`: this turn's command is waited on.
    let marked = controls.turn.mark_awaited(&[], true).unwrap();
    assert_eq!(marked.matched, [PROBE_2]);
    assert_eq!(ids(&waiting), [PROBE_2]);

    // Probe 2 ends inside a turn of Muse's own: its wait with it, and its
    // terminal re-send holds nothing again.
    let events = turn(&mut stream).await;
    assert!(events.iter().any(|e| matches!(e,
        AgentEvent::ToolResult { is_error: false, exit_code: Some(0), output: Some(o), .. } if o == "M7B_MUSE_WAKE_2_OK")),
        "{events:?}");
    assert_eq!(done(&events).0, DoneStatus::Completed);
    tokio::time::timeout(Duration::from_secs(5), async {
        while !processes.borrow().is_empty() {
            processes.changed().await.unwrap();
        }
    })
    .await
    .expect("the commands' ends release them");
    assert!(ids(&waiting).is_empty(), "the waits end with their commands");
    assert!(!controls.turn.background_live());
    ends(stream, controls).await;
}

/// Another Muse client holding the stored session (`-32021`) keeps it for
/// the next message and says so in plain words.
#[tokio::test]
async fn a_session_in_use_elsewhere_is_kept_and_said_plainly() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "resume-in-use", "again");
    request.resume = Some("kept-session".into());
    let (run, controls) = controls();
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None);
    let error = error.unwrap();
    assert!(error.starts_with("Muse has this session open somewhere else"), "{error}");
    assert!(!error.contains("kept-session"));
    ends(stream, controls).await;
    assert!(sent(&log(dir.path(), "inbound.ndjson"), "session/start").is_empty());
}

/// A cursor-only refusal (`-32040` `viewTruncated`; this driver sends no
/// cursor) keeps the stored session and says why in plain words.
#[tokio::test]
async fn a_view_refusal_keeps_the_session_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut request = request(dir.path(), "resume-view", "again");
    request.resume = Some("old-session".into());
    let (run, controls) = controls();
    let mut stream = harness.run(request, run).await.unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(events.len(), 1, "{events:?}");
    let (status, error, session) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert_eq!(session, None, "the stored one is tried again next message");
    assert_eq!(
        error.as_deref(),
        Some(
            "Muse couldn't reopen the earlier session (view truncated), so this message wasn't \
             answered. The next message tries again"
        )
    );
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert_eq!(sent(&frames, "session/resume").len(), 1);
    assert!(sent(&frames, "session/start").is_empty());
}

/// A host whose stdout closes while it stays alive (wedged): the run ends
/// promptly with why, and the host is reaped.
#[tokio::test]
async fn a_wedged_host_whose_stdout_closed_is_ended_and_reaped() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "wedged-stdout", "go"), run)
        .await
        .unwrap();
    let began = Instant::now();
    let events = turn(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    assert!(error.unwrap().contains("stdout closed"));
    assert!(began.elapsed() < Duration::from_secs(8), "{:?}", began.elapsed());
    assert!(
        tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("the runtime ended")
            .is_none()
    );
    let pid = log(dir.path(), "launch.ndjson")[0]["pid"].as_i64().unwrap();
    assert!(gone(pid).await, "the wedged host {pid} was reaped");
}

/// A host that exits while a grandchild holds its pipes open: its last
/// stderr words are read within the bounded drain, the run's end never
/// waits on the grandchild, and the grandchild is reaped with the group.
#[tokio::test]
async fn a_crash_with_pipes_held_open_drains_stderr_boundedly() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "held-pipes", "go"), run)
        .await
        .unwrap();
    let began = Instant::now();
    let events = turn(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Errored);
    let error = error.unwrap();
    assert!(error.contains("Muse exited unexpectedly"), "{error}");
    assert!(error.contains("wedged its store"), "{error}");
    assert!(began.elapsed() < Duration::from_secs(8), "{:?}", began.elapsed());
    assert!(
        tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("the runtime ended")
            .is_none()
    );
    let holder = log(dir.path(), "holder.ndjson")[0]["pid"].as_i64().unwrap();
    assert!(gone(holder).await, "the pipe holder {holder} was reaped");
}

fn steer_with(dir: &Path, scenario: &str, prompt: &str, edit: impl FnOnce(&mut RunRequest)) -> SteerMessage {
    let mut next = request(dir, scenario, prompt);
    edit(&mut next);
    let mut steer = SteerMessage::text(prompt);
    steer.config = Some(Box::new(next));
    steer
}

fn efforts_set(frames: &[Value]) -> Vec<&str> {
    sent(frames, "session/setReasoningEffort")
        .iter()
        .map(|f| f["params"]["reasoningEffort"].as_str().unwrap())
        .collect()
}

/// A thread whose effort goes from `max` to none puts the session's standing
/// effort back to the model's own default (it is durable and has no unset),
/// before the prompt, which carries no tier of its own.
#[tokio::test]
async fn an_effort_dropped_to_none_goes_back_to_the_models_default() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut first = request(dir.path(), "effort-reset", "one");
    first.reasoning = Some(ReasoningLevel::Max);
    let (run, controls) = controls();
    let mut stream = harness.run(first, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    controls
        .steer
        .send(steer_with(dir.path(), "effort-reset", "two", |next| next.reasoning = None))
        .await
        .unwrap();
    let second = turn(&mut stream).await;
    assert_eq!(texts(&second), ["Two."]);
    assert_eq!(done(&second).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert_eq!(efforts_set(&frames), ["max", "medium"]);
    assert_eq!(sent(&frames, "model/list").len(), 1);
    assert!(sent(&frames, "model/list")[0]["params"].get("commandId").is_none());
    let reset = position(&frames, "session/setReasoningEffort", 1);
    assert!(position(&frames, "model/list", 0) < reset);
    assert!(reset < position(&frames, "turn/start", 1));
    assert!(sent(&frames, "turn/start")[1]["params"].get("reasoningEffort").is_none());
}

/// A resumed session run with no effort goes back to the model's default
/// (an earlier run may have left one), and a model switch with no effort
/// moves it to the new model's default; the catalog is read once.
#[tokio::test]
async fn a_resumed_session_and_a_model_switch_with_no_effort_take_the_models_default() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut first = request(dir.path(), "effort-resume-switch", "one");
    first.resume = Some("old-session".into());
    let (run, controls) = controls();
    let mut stream = harness.run(first, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    controls
        .steer
        .send(steer_with(dir.path(), "effort-resume-switch", "two", |next| {
            next.resume = Some("old-session".into());
            next.model = Some("muse-lite".into());
        }))
        .await
        .unwrap();
    let second = turn(&mut stream).await;
    assert_eq!(texts(&second), ["Two."]);
    assert_eq!(done(&second).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert_eq!(efforts_set(&frames), ["medium", "low"]);
    assert_eq!(sent(&frames, "model/list").len(), 1, "read once");
    assert_eq!(sent(&frames, "session/setModel")[0]["params"]["model"]["modelId"], "muse-lite");
    assert!(position(&frames, "session/setModel", 0) < position(&frames, "session/setReasoningEffort", 1));
}

/// A resumed session whose snapshot holds no standing effort has nothing to
/// reset: no catalog read, no `setReasoningEffort`.
#[tokio::test]
async fn a_resumed_session_with_no_standing_effort_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let mut first = request(dir.path(), "effort-resume-unset", "one");
    first.resume = Some("old-session".into());
    let (run, controls) = controls();
    let mut stream = harness.run(first, run).await.unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    assert!(sent(&frames, "model/list").is_empty());
    assert!(sent(&frames, "session/setReasoningEffort").is_empty());
}

/// A steer that crosses its turn's end (Muse ends the turn, then starts a
/// fresh one for the prompt): no confirmation on the ended turn, and the
/// fresh turn is the run's, streamed and ended. Also when its `turn/started`
/// comes before the prompt's answer.
#[tokio::test]
async fn a_steer_that_crosses_its_turns_end_gets_its_own_turn() {
    for scenario in ["steer-crosses-completion", "steer-crosses-started-first"] {
        let dir = tempfile::tempdir().unwrap();
        let harness = harness();
        let (run, controls) = controls();
        let mut stream = harness
            .run(request(dir.path(), scenario, "one"), run)
            .await
            .unwrap();
        controls.steer.send(SteerMessage::text("two")).await.unwrap();
        let first = turn(&mut stream).await;
        assert!(
            !first.iter().any(|e| matches!(e, AgentEvent::Steered { .. })),
            "{scenario}: the ended turn did not take the steer: {first:?}"
        );
        assert_eq!(texts(&first), ["One."], "{scenario}");
        let second = turn(&mut stream).await;
        assert!(
            second.iter().any(|e| matches!(e, AgentEvent::Steered { .. })),
            "{scenario}: {second:?}"
        );
        assert!(
            !second.iter().any(|e| matches!(e, AgentEvent::SessionStarted { .. })),
            "{scenario}: not a wake: {second:?}"
        );
        assert_eq!(texts(&second), ["Two."], "{scenario}");
        assert_eq!(done(&second).0, DoneStatus::Completed, "{scenario}");
        ends(stream, controls).await;
    }
}

/// A title run on a host whose skills fail to load says no note (any
/// `Error` would fail the title), and its title stands.
#[tokio::test]
async fn a_title_run_says_no_notes() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, _controls) = controls();
    let mut stream = harness
        .run_title(request(dir.path(), "title-notice", "fix the login bug"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert!(notes(&events).is_empty(), "{events:?}");
    assert_eq!(texts(&events), ["Fix the login bug"]);
    assert_eq!(done(&events), (DoneStatus::Completed, None, done(&events).2));
}

/// A background call whose end was lost in a `view/gap` is released once
/// `task/list` no longer lists it, so it stops holding the runtime.
#[tokio::test]
async fn a_background_call_lost_in_a_gap_is_reconciled_away() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "background-gap", "start the server"), run)
        .await
        .unwrap();
    let events = turn(&mut stream).await;
    assert_eq!(done(&events).0, DoneStatus::Completed);
    let mut processes = controls.turn.watch_background_processes();
    tokio::time::timeout(Duration::from_secs(10), async {
        while !processes.borrow().is_empty() {
            processes.changed().await.unwrap();
        }
    })
    .await
    .expect("the call Muse no longer lists leaves the background");
    assert!(!controls.turn.background_live());
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let list = sent(&frames, "task/list");
    assert_eq!(list.len(), 1);
    assert!(list[0]["params"].get("commandId").is_none());
}

/// A prompt that reaches a session Muse unloaded (`-32024`
/// `sessionNotLoaded`) is sent again once the session is resumed, and
/// answered.
#[tokio::test]
async fn a_prompt_that_reaches_an_unloaded_session_is_sent_again() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut stream = harness
        .run(request(dir.path(), "closed-unloaded", "one"), run)
        .await
        .unwrap();
    assert_eq!(done(&turn(&mut stream).await).0, DoneStatus::Completed);
    controls.steer.send(SteerMessage::text("two")).await.unwrap();
    let second = turn(&mut stream).await;
    assert!(notes(&second).is_empty(), "{second:?}");
    assert!(second.iter().any(|e| matches!(e, AgentEvent::Steered { .. })), "{second:?}");
    assert_eq!(texts(&second), ["Two."]);
    assert_eq!(done(&second), (DoneStatus::Completed, None, done(&second).2));
    ends(stream, controls).await;
    let frames = log(dir.path(), "inbound.ndjson");
    let starts = sent(&frames, "turn/start");
    assert_eq!(starts.len(), 3);
    assert_eq!(starts[1]["params"]["input"], starts[2]["params"]["input"]);
    assert_ne!(starts[1]["params"]["commandId"], starts[2]["params"]["commandId"]);
    assert!(position(&frames, "session/resume", 0) < position(&frames, "turn/start", 2));
}

/// The model each `SessionStarted` names, in order.
fn started_models(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::SessionStarted { model, .. } => Some(model.as_str()),
            _ => None,
        })
        .collect()
}

/// Muse's own `default` names no model: a wake starts on the session's model
/// as Muse last said it (`session/modelChanged`, then `session/tokenUsage`),
/// never on `default` once one is known.
#[tokio::test]
async fn a_muse_wake_starts_on_the_sessions_model_never_its_default() {
    let dir = tempfile::tempdir().unwrap();
    let harness = harness();
    let (run, controls) = controls();
    let mut req = request(dir.path(), "wake-model", "go");
    req.model = Some("default".into());
    let mut stream = harness.run(req, run).await.unwrap();
    let first = turn(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed);
    assert_eq!(started_models(&first), ["default"], "nothing known yet");
    let wake = turn(&mut stream).await;
    assert_eq!(done(&wake).0, DoneStatus::Completed);
    assert_eq!(texts(&wake), ["woke once"]);
    assert_eq!(started_models(&wake), ["muse-wonder-1.0-contributor"], "{wake:?}");
    let usage = wake.iter().filter(|e| matches!(e, AgentEvent::Usage { .. })).count();
    assert_eq!(usage, 2, "a request naming `default` is still counted");
    let again = turn(&mut stream).await;
    assert_eq!(started_models(&again), ["muse-spark-1.3-contributor"], "{again:?}");
    ends(stream, controls).await;
}

/// A fresh session Muse opens on its `default`, or names no model for,
/// is put on the model the run asked for and starts on it; its wakes then
/// follow what Muse says of the session.
#[tokio::test]
async fn a_fresh_muse_session_on_its_default_starts_on_the_model_asked_for() {
    for scenario in ["wake-model-asked", "wake-model-unnamed"] {
        let dir = tempfile::tempdir().unwrap();
        let harness = harness();
        let (run, controls) = controls();
        let mut req = request(dir.path(), scenario, "go");
        req.model = Some("muse-spark-1.3".into());
        let mut stream = harness.run(req, run).await.unwrap();
        let first = turn(&mut stream).await;
        assert_eq!(done(&first).0, DoneStatus::Completed, "{scenario}");
        assert_eq!(started_models(&first), ["muse-spark-1.3"], "{scenario}: {first:?}");
        let wake = turn(&mut stream).await;
        assert_eq!(started_models(&wake), ["muse-wonder-1.0-contributor"], "{scenario}: {wake:?}");
        let again = turn(&mut stream).await;
        assert_eq!(started_models(&again), ["muse-spark-1.3-contributor"], "{scenario}: {again:?}");
        ends(stream, controls).await;
        let frames = log(dir.path(), "inbound.ndjson");
        let set = sent(&frames, "session/setModel");
        assert_eq!(set.len(), 1, "{scenario}: {frames:?}");
        assert_eq!(set[0]["params"]["model"]["modelId"], "muse-spark-1.3", "{scenario}");
    }
}
