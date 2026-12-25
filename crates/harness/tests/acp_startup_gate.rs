//! The ACP startup gate and per-phase setup budgets
//! (`zeron_harness::acp::startup_gate`): at most N agents of a kind run
//! their setup at once, the wait for a slot counts toward no handshake
//! budget, the slot is released before prompting, an interrupt while
//! waiting spawns nothing, each setup phase has its own budget and names
//! itself when it runs out, and model discovery probes queue for the same
//! slots (timing out as a catalog timeout, never spawning past the bound).
//!
//! A budget a phase must beat leaves it well over a second of slack, the
//! fake agent's `sh` + `python3` cold start included, so a loaded parallel
//! `cargo test` does not flake them. (A discovery probe's own is shorter: the
//! catalog tries a probe that ran out again.)
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    AcpHarness, CancellationToken, CatalogFailure, CatalogFailureCode, Harness, HarnessError,
    RunControls, SteerMessage,
};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

/// A fake Antigravity ACP server. Every agent launch appends its pid to
/// `<state>/spawns`; a `--version` check (the model catalog's) answers and
/// exits without counting as one. `initialize` and `session/prompt` mark
/// themselves busy in `<state>` while they run (sleeping `FAKE_INIT_S` /
/// `FAKE_PROMPT_S`) and log how many were busy at once to
/// `<state>/peak-<kind>`;
/// `session/new` and `session/set_config_option` sleep `FAKE_NEW_S` /
/// `FAKE_CONFIG_S`. The method `FAKE_HANG` names is never answered. While
/// `<state>/hold-init` exists, `initialize` waits for it to go before it
/// answers.
const FAKE_AGENT: &str = r#"
import glob, json, os, sys, time

if "--version" in sys.argv[1:]:
    print("fake-antigravity 0.0.0")
    sys.exit(0)

state = os.environ["FAKE_STATE"]
hang = os.environ.get("FAKE_HANG", "")
pid = os.getpid()
with open(os.path.join(state, "spawns"), "a") as f:
    f.write(f"{pid}\n")

def seconds(name):
    return float(os.environ.get(name) or 0)

OPTIONS = [{
    "id": "model", "name": "Model", "category": "model", "type": "select",
    "currentValue": "gemini-3.7-flash-high",
    "options": [
        {"value": "gemini-3.7-flash-high", "name": "Gemini 3.7 Flash (High)"},
        {"value": "gemini-3.1-pro-low", "name": "Gemini 3.1 Pro (Low)"},
    ],
}]

def emit(frame):
    sys.stdout.write(json.dumps(frame) + "\n")
    sys.stdout.flush()

def peak(kind):
    n = len(glob.glob(os.path.join(state, f"busy-{kind}-*")))
    with open(os.path.join(state, f"peak-{kind}"), "a") as f:
        f.write(f"{n}\n")

def busy(kind, how_long):
    mark = os.path.join(state, f"busy-{kind}-{pid}")
    open(mark, "w").close()
    peak(kind)
    time.sleep(how_long)
    peak(kind)
    os.remove(mark)

for line in sys.stdin:
    try:
        frame = json.loads(line)
    except ValueError:
        continue
    if "id" not in frame or "method" not in frame:
        continue
    method, rid = frame["method"], frame["id"]
    if method == hang:
        continue
    if method == "initialize":
        while os.path.exists(os.path.join(state, "hold-init")):
            time.sleep(0.02)
        busy("init", seconds("FAKE_INIT_S"))
        emit({"id": rid, "result": {
            "protocolVersion": 1,
            "agentCapabilities": {"loadSession": True, "sessionCapabilities": {"resume": {}}},
            "authMethods": [],
        }})
    elif method in ("session/resume", "session/load"):
        emit({"id": rid, "result": {"configOptions": OPTIONS}})
    elif method == "session/new":
        time.sleep(seconds("FAKE_NEW_S"))
        emit({"id": rid, "result": {"sessionId": f"s-{pid}", "configOptions": OPTIONS}})
    elif method == "session/set_config_option":
        time.sleep(seconds("FAKE_CONFIG_S"))
        emit({"id": rid, "result": {"configOptions": OPTIONS}})
    elif method == "session/prompt":
        session = frame["params"]["sessionId"]
        busy("prompt", seconds("FAKE_PROMPT_S"))
        emit({"method": "session/update", "params": {"sessionId": session, "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "ok"},
        }}})
        emit({"id": rid, "result": {"stopReason": "end_turn"}})
    else:
        emit({"id": rid, "result": {}})
"#;

/// Per-phase sleeps (seconds) and the method never answered.
#[derive(Default)]
struct Fake {
    init: f64,
    new: f64,
    config: f64,
    prompt: f64,
    hang: &'static str,
}

/// The fake agent, launched as Antigravity, and its state directory.
fn fake_harness(fake: Fake) -> (AcpHarness, tempfile::TempDir) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("fake-agent.py");
    std::fs::write(&script, FAKE_AGENT).unwrap();
    let server = dir.path().join("fake-agent.sh");
    std::fs::write(
        &server,
        format!(
            "#!/bin/sh\nFAKE_STATE='{state}' FAKE_HANG='{hang}' FAKE_INIT_S='{init}' \
             FAKE_NEW_S='{new}' FAKE_CONFIG_S='{config}' FAKE_PROMPT_S='{prompt}' \
             exec python3 '{script}' \"$@\"\n",
            state = dir.path().display(),
            hang = fake.hang,
            init = fake.init,
            new = fake.new,
            config = fake.config,
            prompt = fake.prompt,
            script = script.display(),
        ),
    )
    .unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let harness = AcpHarness::antigravity()
        .with_executable(server)
        .with_graces(Duration::from_millis(100), Duration::from_millis(150));
    (harness, dir)
}

fn request(model: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: "hi".into(),
        prompt_prefix: None,
        harness: None,
        model: Some(model.into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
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

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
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
                    labels: vec!["Yes".into()],
                })
                .collect();
            let _ = tx.send(answers);
            rx
        }),
        steering: steer_rx,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, steer_tx, token)
}

/// The run's events up to and including its first `Done` (an ACP run stays
/// open between turns).
async fn until_done(
    mut stream: BoxStream<'static, Result<AgentEvent, HarnessError>>,
) -> Vec<AgentEvent> {
    let mut events = Vec::new();
    let read = async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let done = matches!(event, AgentEvent::Done { .. });
            events.push(event);
            if done {
                break;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(20), read)
        .await
        .expect("the run reached a Done in time");
    events
}

fn done(events: &[AgentEvent]) -> (DoneStatus, String) {
    events
        .iter()
        .find_map(|e| match e {
            AgentEvent::Done { status, error, .. } => {
                Some((*status, error.clone().unwrap_or_default()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no Done: {events:?}"))
}

fn started(events: &[AgentEvent]) -> bool {
    events
        .iter()
        .any(|e| matches!(e, AgentEvent::SessionStarted { .. }))
}

fn spawns(state: &Path) -> usize {
    std::fs::read_to_string(state.join("spawns"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// The most of `kind` the fake agents saw busy at once.
fn peak(state: &Path, kind: &str) -> usize {
    std::fs::read_to_string(state.join(format!("peak-{kind}")))
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.trim().parse::<usize>().ok())
        .max()
        .unwrap_or(0)
}

/// The seconds `error` says setup stalled in `phase` for.
fn stalled_secs(error: &str, phase: &str) -> f64 {
    let marker = format!("stalled during {phase} for ");
    let rest = &error[error.find(&marker).unwrap_or_else(|| panic!("{error}")) + marker.len()..];
    let end = rest.find('s').unwrap_or_else(|| panic!("{error}"));
    rest[..end].parse().unwrap_or_else(|_| panic!("{error}"))
}

fn state(dir: &tempfile::TempDir) -> PathBuf {
    dir.path().to_path_buf()
}

/// A burst of runs starts at most N at a time, every run succeeds although
/// the burst outlasts the handshake budget (the wait for a slot is not
/// handshake time), and the slot is given back before prompting: the
/// prompts overlap far past the bound.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_startup_burst_is_paced_and_every_run_succeeds() {
    let (harness, dir) = fake_harness(Fake {
        init: 0.6,
        prompt: 2.0,
        ..Fake::default()
    });
    let harness = Arc::new(
        harness
            .with_startup_concurrency(Some(2))
            .with_handshake_timeout(Duration::from_millis(2500)),
    );
    let began = Instant::now();
    let mut runs = Vec::new();
    let mut keep = Vec::new();
    for _ in 0..10 {
        let (controls, steer, token) = controls();
        keep.push((steer, token));
        let harness = harness.clone();
        runs.push(tokio::spawn(async move {
            let stream = harness
                .run(request("gemini-3.7-flash-high"), controls)
                .await
                .expect("run starts");
            until_done(stream).await
        }));
    }
    for run in runs {
        let events = run.await.unwrap();
        assert!(started(&events), "{events:?}");
        assert_eq!(
            done(&events),
            (DoneStatus::Completed, String::new()),
            "{events:?}"
        );
    }
    let state = state(&dir);
    assert_eq!(spawns(&state), 10);
    // Five rounds of two 600ms initializes: past the 2.5s handshake budget.
    assert!(
        began.elapsed() > Duration::from_millis(2500),
        "{:?}",
        began.elapsed()
    );
    let initializing = peak(&state, "init");
    assert!(
        (1..=2).contains(&initializing),
        "{initializing} initializing at once"
    );
    let prompting = peak(&state, "prompt");
    assert!(
        prompting > 2,
        "only {prompting} prompting at once: the slot was held"
    );
    for (_, token) in keep {
        token.cancel();
    }
}

/// A run interrupted while it waits for a slot ends Interrupted at once and
/// never spawns its agent; the slots held stay held, and free up for the
/// next run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupt_while_queued_ends_the_run_without_spawning() {
    let (harness, dir) = fake_harness(Fake {
        init: 3.0,
        ..Fake::default()
    });
    let harness = Arc::new(harness.with_startup_concurrency(Some(2)));
    let state = state(&dir);
    let mut holders = Vec::new();
    for _ in 0..2 {
        let (controls, steer, token) = controls();
        let stream = harness
            .run(request("gemini-3.7-flash-high"), controls)
            .await
            .expect("run starts");
        holders.push((stream, steer, token));
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while spawns(&state) < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(spawns(&state), 2);

    let (queued_controls, _steer, token) = controls();
    let queued = {
        let harness = harness.clone();
        tokio::spawn(async move {
            harness
                .run(request("gemini-3.7-flash-high"), queued_controls)
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!queued.is_finished(), "the third run waits for a slot");
    let interrupted = Instant::now();
    token.cancel();
    let stream = tokio::time::timeout(Duration::from_secs(2), queued)
        .await
        .expect("an interrupt ends the wait promptly")
        .unwrap()
        .expect("an interrupted run is a stream, not an error");
    let events = until_done(stream).await;
    assert!(
        interrupted.elapsed() < Duration::from_secs(1),
        "{:?}",
        interrupted.elapsed()
    );
    assert_eq!(done(&events).0, DoneStatus::Interrupted, "{events:?}");
    assert!(!started(&events), "{events:?}");
    assert_eq!(spawns(&state), 2, "the queued run spawned its agent");

    // The holders are interrupted mid-handshake; their slots free up.
    for (stream, _steer, token) in holders {
        token.cancel();
        assert_eq!(done(&until_done(stream).await).0, DoneStatus::Interrupted);
    }
    let (controls, _steer, token) = controls();
    let next = tokio::time::timeout(
        Duration::from_secs(2),
        harness.run(request("gemini-3.7-flash-high"), controls),
    )
    .await
    .expect("a freed slot is taken at once")
    .expect("run starts");
    token.cancel();
    drop(next);
}

/// Each setup phase has its own budget from its own start: a slow
/// initialize, session/new and configuration together outlast the handshake
/// budget, yet none outlasts its own, so the run starts (it used to fail
/// `stalled during session/config for 0s`).
#[tokio::test]
async fn slow_phases_each_within_their_own_budget_complete_setup() {
    let (harness, _dir) = fake_harness(Fake {
        init: 1.5,
        new: 1.5,
        config: 1.5,
        ..Fake::default()
    });
    let harness = harness
        .with_startup_concurrency(None)
        .with_handshake_timeout(Duration::from_secs(4))
        .with_session_new_timeout(Duration::from_secs(4))
        .with_session_config_timeout(Duration::from_secs(4));
    let (controls, _steer, token) = controls();
    let began = Instant::now();
    // The non-default model makes the run configure the session.
    let stream = harness
        .run(request("gemini-3.1-pro-low"), controls)
        .await
        .expect("run starts");
    let events = until_done(stream).await;
    // 4.5s of setup in all: past any one 4s budget.
    assert!(
        began.elapsed() > Duration::from_secs(4),
        "{:?}",
        began.elapsed()
    );
    assert!(started(&events), "{events:?}");
    assert_eq!(
        done(&events),
        (DoneStatus::Completed, String::new()),
        "{events:?}"
    );
    token.cancel();
}

/// The error of a run whose setup hangs in `hang`.
async fn hung_setup_error(fake: Fake, tune: impl FnOnce(AcpHarness) -> AcpHarness) -> String {
    hung_setup_error_with(fake, tune, None).await
}

async fn hung_setup_error_with(
    fake: Fake,
    tune: impl FnOnce(AcpHarness) -> AcpHarness,
    resume: Option<&str>,
) -> String {
    let (harness, _dir) = fake_harness(fake);
    let harness = tune(harness.with_startup_concurrency(None));
    let mut req = request("gemini-3.1-pro-low");
    req.resume = resume.map(str::to_owned);
    let (controls, _steer, _token) = controls();
    let stream = harness.run(req, controls).await.expect("run starts");
    let events = until_done(stream).await;
    assert!(!started(&events), "{events:?}");
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    error
}

#[tokio::test]
async fn a_hung_initialize_names_itself_and_suggests_a_login() {
    let error = hung_setup_error(
        Fake {
            hang: "initialize",
            ..Fake::default()
        },
        |h| h.with_handshake_timeout(Duration::from_millis(400)),
    )
    .await;
    assert!(
        error.contains("did not complete the ACP handshake within 0.4s during initialize"),
        "{error}"
    );
    assert!(error.contains("waiting for a login"), "{error}");
    assert!(!zeron_proto::is_restore_timeout_error(&error), "{error}");
}

/// A slow initialize before it no longer eats session/new's budget: the
/// stall is reported for session/new's own time, without a login hint.
#[tokio::test]
async fn a_hung_session_new_reports_its_own_budget_and_time() {
    let error = hung_setup_error(
        Fake {
            init: 0.7,
            hang: "session/new",
            ..Fake::default()
        },
        |h| {
            h.with_handshake_timeout(Duration::from_secs(4))
                .with_session_new_timeout(Duration::from_secs(5))
        },
    )
    .await;
    assert!(
        error.contains("did not complete the ACP handshake within 5s"),
        "{error}"
    );
    // Its own 5s: more than a shared 4s budget could ever leave it, and more
    // than 5s counted from before the 0.7s initialize would (`for 4s`).
    assert!(stalled_secs(&error, "session/new") >= 5.0, "{error}");
    assert!(
        !error.contains("for 0s") && !error.contains("for 0.0s"),
        "{error}"
    );
    assert!(!error.contains("waiting for a login"), "{error}");
    assert!(!zeron_proto::is_restore_timeout_error(&error), "{error}");
}

#[tokio::test]
async fn a_hung_session_config_reports_its_own_budget_and_time() {
    let error = hung_setup_error(
        Fake {
            init: 0.7,
            new: 0.5,
            hang: "session/set_config_option",
            ..Fake::default()
        },
        |h| {
            h.with_handshake_timeout(Duration::from_secs(4))
                .with_session_new_timeout(Duration::from_secs(4))
                .with_session_config_timeout(Duration::from_secs(5))
        },
    )
    .await;
    assert!(
        error.contains("did not complete the ACP handshake within 5s"),
        "{error}"
    );
    // Its own 5s: more than a shared 4s budget could ever leave it, and more
    // than 5s counted from before the phases ahead of it would (`for 3s`).
    assert!(stalled_secs(&error, "session/config") >= 5.0, "{error}");
    assert!(
        !error.contains("for 0s") && !error.contains("for 0.0s"),
        "{error}"
    );
    assert!(!error.contains("waiting for a login"), "{error}");
}

/// The restore keeps its own budget and its exact error, which the engine's
/// restore-timeout retry reads.
#[tokio::test]
async fn a_hung_session_resume_keeps_its_restore_error() {
    let error = hung_setup_error_with(
        Fake {
            hang: "session/resume",
            ..Fake::default()
        },
        |h| h.with_session_load_timeout(Duration::from_millis(300)),
        Some("agy-kept"),
    )
    .await;
    assert!(
        error.contains(
            "Antigravity could not restore session agy-kept; the next message tries again"
        ) && error.contains("session/resume: restoring the session did not finish within"),
        "{error}"
    );
    assert!(!error.contains("waiting for a login"), "{error}");
    assert!(zeron_proto::is_restore_timeout_error(&error), "{error}");
}

/// A shrunk handshake bound shrinks session/new's and configuration's with
/// it (older tests and callers rely on one short bound for all of setup).
#[tokio::test]
async fn a_short_handshake_bound_also_bounds_session_new() {
    let began = Instant::now();
    let error = hung_setup_error(
        Fake {
            hang: "session/new",
            ..Fake::default()
        },
        |h| h.with_handshake_timeout(Duration::from_secs(3)),
    )
    .await;
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert!(error.contains("within 3s"), "{error}");
    assert!(stalled_secs(&error, "session/new") >= 3.0, "{error}");
}

/// Model discovery probes take a startup slot like runs do: with the only
/// slot held by a run still initializing, a probe spawns nothing and times
/// out as a catalog timeout (so the picker keeps its static fallback), and
/// once the slot frees up the next probe spawns and succeeds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn model_discovery_waits_for_a_startup_slot() {
    let (harness, dir) = fake_harness(Fake::default());
    let state = state(&dir);
    let hold = state.join("hold-init");
    std::fs::write(&hold, b"").unwrap();
    let harness = harness
        .with_startup_concurrency(Some(1))
        .with_model_discovery_timeout(Duration::from_secs(1));

    // A run holds the only slot, initializing until `hold-init` goes.
    let (controls, _steer, token) = controls();
    let holder = harness
        .run(request("gemini-3.7-flash-high"), controls)
        .await
        .expect("run starts");
    let deadline = Instant::now() + Duration::from_secs(5);
    while spawns(&state) < 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(spawns(&state), 1);

    let error = match harness.model_catalog(true).await {
        Ok(catalog) => panic!("discovery ran past the held slot: {:?}", catalog.models),
        Err(error) => error,
    };
    assert_eq!(
        CatalogFailure::classify(&error),
        CatalogFailureCode::Timeout,
        "{error}"
    );
    // The last try's own words, or the catalog's: its bound over all three
    // tries leaves them a quarter second, which a loaded machine can use up.
    let said = error.to_string();
    assert!(
        said.contains("for a startup slot") || said.contains("Harness model discovery timed out"),
        "{error}"
    );
    assert_eq!(spawns(&state), 1, "a probe spawned past the bound");

    // The picker falls back to the static catalog instead of failing.
    let models = harness.models().await.expect("static fallback");
    assert!(!models.is_empty());
    assert_eq!(spawns(&state), 1, "a probe spawned past the bound");

    // The wait for a slot has the probe's own bound: command discovery has no
    // catalog bound around it to end the wait instead.
    let error = tokio::time::timeout(Duration::from_secs(10), harness.skills(dir.path()))
        .await
        .expect("a probe's wait for a slot is bounded")
        .expect_err("command discovery ran past the held slot");
    assert!(
        error
            .to_string()
            .contains("timed out waiting 1s for a startup slot"),
        "{error}"
    );
    assert_eq!(spawns(&state), 1, "a probe spawned past the bound");

    // Interrupt the holder; its slot frees up and the next probe runs.
    token.cancel();
    assert_eq!(done(&until_done(holder).await).0, DoneStatus::Interrupted);
    std::fs::remove_file(&hold).unwrap();
    let catalog = harness
        .model_catalog(true)
        .await
        .expect("a probe with a free slot succeeds");
    assert!(!catalog.models.is_empty());
    // One probe, or more where a slow start cost it a try.
    let spawned = spawns(&state);
    assert!((2..=4).contains(&spawned), "{spawned} spawned");
}
