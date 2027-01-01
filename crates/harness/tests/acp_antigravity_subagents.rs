//! Antigravity subagents through a whole run (`run_session`): a spawned
//! child's calls arrive on the parent's session under the child's
//! conversation id. They must be tagged under the child's spawn chip (named
//! from the brain transcript), and they keep the parent's turn alive:
//! agy_acp_server holds the parent's prompt open while its children run, so
//! the silence watchdog must not fire while a child streams, only once the
//! wire has been silent for the whole bound. The event stream must end
//! promptly at teardown with the child's transcript tail still live.
//!
//! Children that outlive the parent's turn are the runtime's background
//! agents: they hold its live and model work, a child finishing with the
//! parent parked wakes it in a turn of the harness's own without the model
//! work ever dipping, a message coming first carries the news instead, and
//! a prompt agy settles early while its Cascade runs on keeps the model
//! work held until the transcript says the Cascade settled. A child
//! finishing as a turn ends wakes the parent once it parks, unless the
//! parent answered after it. Every knob is set on the harness itself.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{AcpHarness, CancellationToken, Harness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, ToolCall};

const SILENCE_MS: u64 = 1000;
/// The wake's coalescing debounce here, well inside every test's bounds.
const WAKE_DEBOUNCE_MS: u64 = 400;
/// Where a message must come in first: a debounce no CI load outlasts.
const SLOW_DEBOUNCE_MS: u64 = 1800;
/// A turn the fake holds open 6 s without a word (`agy-wake-slow`) is
/// still working, not wedged: its silence bound outlasts that.
const SLOW_TURN_SILENCE_MS: u64 = 10_000;
/// The fake server's session id, and the child its `spawn-subagents`
/// prompt streams (20 calls, one every 0.2 s).
const SESSION: &str = "agy-1";
const CHILD: &str = "3b66c827f5cd911bb63dca61984985c7";
const CHILD_CALLS: usize = 20;
/// A Google sign-in link with its one-time token, and what is kept of it.
const SIGN_IN: &str = "https://accounts.google.com/v3/signin/continue?plt=SECRETTOKEN&authuser";
const SIGN_IN_CUT: &str = "https://accounts.google.com/v3/signin/continue";

fn harness(brain: &Path) -> AcpHarness {
    harness_with(brain, WAKE_DEBOUNCE_MS, SILENCE_MS)
}

/// The fake agy on `brain`, its wake debounce (`debounce_ms`) and turn
/// silence bound (`silence_ms`) set on the harness itself: no process env
/// is touched.
fn harness_with(brain: &Path, debounce_ms: u64, silence_ms: u64) -> AcpHarness {
    harness_full(brain, debounce_ms, silence_ms, None)
}

/// [`harness_with`], with how long a tailed child may stay silent, the
/// parent parked, before it is let go (`subagent_silence_ms`).
fn harness_full(brain: &Path, debounce_ms: u64, silence_ms: u64, subagent_silence_ms: Option<u64>) -> AcpHarness {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-antigravity-acp.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    AcpHarness::antigravity()
        .with_executable(path)
        .with_sessions_root(brain)
        .with_turn_silence(Some(Duration::from_millis(silence_ms)))
        .with_subagent_timing(
            Some(Duration::from_millis(debounce_ms)),
            subagent_silence_ms.map(Duration::from_millis),
        )
}

fn transcript(brain: &Path, conversation: &str, steps: &[Value]) {
    let dir = brain
        .join(conversation)
        .join(".system_generated")
        .join("logs");
    std::fs::create_dir_all(&dir).unwrap();
    let body: String = steps.iter().map(|s| format!("{s}\n")).collect();
    std::fs::write(dir.join("transcript_full.jsonl"), body).unwrap();
}

fn leaf(event: &AgentEvent) -> (Vec<&str>, &AgentEvent) {
    let mut chain = Vec::new();
    let mut leaf = event;
    while let AgentEvent::Subagent {
        parent_tool_use_id,
        event,
    } = leaf
    {
        chain.push(parent_tool_use_id.as_str());
        leaf = event;
    }
    (chain, leaf)
}

#[tokio::test]
async fn a_childs_calls_are_tagged_keep_the_parent_alive_and_teardown_is_prompt() {
    let brain = tempfile::tempdir().unwrap();
    transcript(
        brain.path(),
        SESSION,
        &[
            json!({"step_index": 4, "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "invoke_subagent", "args": {"Subagents": [
                {"Role": "Fixture Researcher", "TypeName": "self", "Model": "inherit", "Prompt": "Look around"}
            ]}}]}),
            json!({"step_index": 5, "type": "INVOKE_SUBAGENT", "status": "DONE",
                "content": format!("Created the following subagents:\n{{\n  \"conversationId\":  \"{CHILD}\"\n}}\n")}),
        ],
    );
    transcript(
        brain.path(),
        CHILD,
        &[
            json!({"step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": format!("<SYSTEM_MESSAGE>\n[Message] timestamp=t sender={SESSION} priority=P content=Look around\n</SYSTEM_MESSAGE>")}),
            // A Google sign-in link, one-time token and all, in the child's
            // own transcript: its tail sends it outside the banner gate.
            json!({"step_index": 1, "source": "MODEL", "type": "ERROR_MESSAGE", "status": "DONE",
            "error": format!("Verify your account: {SIGN_IN}")}),
        ],
    );

    let (_steer, steer_rx) = mpsc::channel(8);
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        steering: steer_rx,
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    };
    let workspace = tempfile::tempdir().unwrap();
    let request = RunRequest {
        mcp: None,
        prompt: "spawn-subagents".into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: workspace.path().display().to_string(),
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
    };
    let started = Instant::now();
    let stream = harness(brain.path())
        .run(request, controls)
        .await
        .expect("run starts");
    // Each event with when it arrived.
    let timed: Vec<(Instant, AgentEvent)> = tokio::time::timeout(
        Duration::from_secs(20),
        stream
            .map(|r| (Instant::now(), r.expect("stream event")))
            .collect::<Vec<_>>(),
    )
    .await
    .expect("the stream ended promptly at teardown, tails and all");
    let elapsed = started.elapsed();
    let events: Vec<AgentEvent> = timed.iter().map(|(_, e)| e.clone()).collect();

    let chip = format!("antigravity-subagent:{CHILD}");
    // The spawn chip, named from the brain transcript; the wrapper never
    // renders.
    let spawns: Vec<&ToolCall> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::ToolCall { id, call } if id == &chip => Some(call),
            _ => None,
        })
        .collect();
    assert_eq!(spawns.len(), 1, "{events:?}");
    assert!(spawns[0].is_subagent_spawn());
    assert!(
        matches!(spawns[0], ToolCall::Unknown { name, .. } if name == "Agent: Fixture Researcher")
    );
    assert!(
        events.iter().all(|e| !matches!(e,
            AgentEvent::ToolCall { id, .. } | AgentEvent::ToolResult { id, .. }
                if id.starts_with(CHILD) || id == "agy-1:5")),
        "no child call, and no wrapper, flat in the parent feed"
    );

    // The parent itself said nothing after the wrapper; its child's
    // streaming kept the turn alive, and only the silence after it tripped
    // the watchdog.
    let parent_done = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Done { .. }))
        .expect("the parent's turn ended");
    assert!(matches!(
        &events[parent_done],
        AgentEvent::Done {
            status: DoneStatus::Errored,
            error: Some(error),
            ..
        } if error.contains("stopped responding")
    ));
    let child_calls: Vec<usize> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            matches!(leaf(e), (chain, AgentEvent::ToolCall { id, .. })
                if chain == [chip.as_str()] && id.starts_with(CHILD))
        })
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        child_calls.len(),
        CHILD_CALLS,
        "every child call arrived, tagged ({elapsed:?})"
    );
    let last_child_call = *child_calls.last().unwrap();
    assert!(
        last_child_call < parent_done,
        "no watchdog end while the child streamed ({elapsed:?})"
    );
    let quiet = timed[parent_done].0 - timed[last_child_call].0;
    assert!(
        quiet >= Duration::from_millis(SILENCE_MS * 8 / 10)
            && quiet < Duration::from_millis(SILENCE_MS * 3),
        "the watchdog ended the turn one bound after the child's last frame, not {quiet:?}"
    );
    // The child's own transcript reached its doc through the tail.
    assert!(events.iter().any(|e| matches!(leaf(e),
        (chain, AgentEvent::UserMessage { text }) if chain == [chip.as_str()] && text == "Look around")));
    // The child's tail went out on the run's stream cut of the sign-in
    // link's query (the stream's one choke point, no relay task).
    assert!(events.iter().any(|e| matches!(leaf(e),
        (chain, AgentEvent::Error { message })
            if chain == [chip.as_str()] && message == &format!("Verify your account: {SIGN_IN_CUT}"))),
        "{events:?}");
    let all = format!("{events:?}");
    for said in ["plt=", "SECRETTOKEN", "authuser"] {
        assert!(!all.contains(said), "{said} in {all}");
    }
    // Teardown settled the still-running child before the parent's end, which
    // is said last, once the agent is gone.
    assert!(events[last_child_call..parent_done].iter().any(|e| matches!(leaf(e),
        (chain, AgentEvent::Done { .. }) if chain == [chip.as_str()])),
        "{events:?}");
    assert_eq!(parent_done, events.len() - 1, "{events:?}");
}

// ---------------------------------------------------------------------------
// Children outliving the parent's turn: background agents and wakes
// ---------------------------------------------------------------------------

/// A spawn chip named from the brain transcript for `CHILD`, and the child's
/// transcript opening on its parent's message.
fn spawned(brain: &Path) {
    transcript(
        brain,
        SESSION,
        &[
            json!({"step_index": 4, "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "invoke_subagent", "args": {"Subagents": [
                {"Role": "Fixture Researcher", "TypeName": "self", "Model": "inherit", "Prompt": "Look around"}
            ]}}]}),
            json!({"step_index": 5, "type": "INVOKE_SUBAGENT", "status": "DONE",
                "content": format!("Created the following subagents:\n{{\n  \"conversationId\":  \"{CHILD}\"\n}}\n")}),
        ],
    );
    transcript(
        brain,
        CHILD,
        &[
            json!({"step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": format!("<SYSTEM_MESSAGE>\n[Message] timestamp=t sender={SESSION} priority=P content=Look around\n</SYSTEM_MESSAGE>")}),
        ],
    );
}

/// The child reports to its parent and ends its turn.
fn child_reports(brain: &Path) {
    use std::io::Write as _;
    let path = brain
        .join(CHILD)
        .join(".system_generated")
        .join("logs")
        .join("transcript_full.jsonl");
    let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
    for step in [
        json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "send_message", "args": {"Message": "Found it.", "Recipient": SESSION}}]}),
        json!({"step_index": 2, "type": "PLANNER_RESPONSE", "status": "DONE", "content": "Reported."}),
    ] {
        writeln!(file, "{step}").unwrap();
    }
}

struct Live {
    stream: futures::stream::BoxStream<'static, Result<AgentEvent, zeron_harness::HarnessError>>,
    steer: mpsc::Sender<zeron_harness::SteerMessage>,
    turn: zeron_harness::TurnControl,
    interrupt: CancellationToken,
    _workspace: tempfile::TempDir,
}

async fn start(brain: &Path, prompt: &str, env: &[(&str, String)]) -> Live {
    start_on(harness(brain), prompt, env).await
}

async fn start_on(harness: AcpHarness, prompt: &str, env: &[(&str, String)]) -> Live {
    let (steer, steer_rx) = mpsc::channel(8);
    let turn = zeron_harness::TurnControl::default();
    let interrupt = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        steering: steer_rx,
        interrupt: interrupt.clone(),
        turn: turn.clone(),
    };
    let workspace = tempfile::tempdir().unwrap();
    let request = RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: workspace.path().display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: env.iter().map(|(k, v)| ((*k).to_owned(), v.clone())).collect(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    };
    let stream = harness.run(request, controls).await.expect("run starts");
    Live {
        stream,
        steer,
        turn,
        interrupt,
        _workspace: workspace,
    }
}

impl Live {
    /// The events up to the parent's next Done (a child's tagged Done is
    /// its own).
    async fn turn_events(&mut self) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(event) = self.stream.next().await {
                let event = event.expect("stream event");
                let done = matches!(event, AgentEvent::Done { .. });
                events.push(event);
                if done {
                    return;
                }
            }
            panic!("the stream ended before the turn did: {events:?}");
        })
        .await
        .expect("the turn ends");
        events
    }

    /// The events up to (and including) the first that `stop` takes.
    async fn until(&mut self, stop: impl Fn(&AgentEvent) -> bool) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        tokio::time::timeout(Duration::from_secs(30), async {
            while let Some(event) = self.stream.next().await {
                let event = event.expect("stream event");
                let hit = stop(&event);
                events.push(event);
                if hit {
                    return;
                }
            }
            panic!("the stream ended first: {events:?}");
        })
        .await
        .expect("it came");
        events
    }

    async fn send(&self, prompt: &str) {
        self.steer
            .send(zeron_harness::SteerMessage::text(prompt))
            .await
            .unwrap();
    }

    /// [`Self::send`], as a system steer (`non_preemptive`).
    async fn send_system(&self, prompt: &str) {
        self.steer
            .send(zeron_harness::SteerMessage {
                non_preemptive: true,
                ..zeron_harness::SteerMessage::text(prompt)
            })
            .await
            .unwrap();
    }

    fn waiting_on(&self) -> Vec<String> {
        self.turn.watch_waiting().borrow().iter().map(|w| w.id.clone()).collect()
    }

    /// Waits up to `within` for the runtime's model work to read `held`.
    async fn model_work_reads(&self, held: bool, within: Duration) -> bool {
        let until = Instant::now() + within;
        while Instant::now() < until {
            if self.turn.background_model_work() == held {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.turn.background_model_work() == held
    }
}

fn completed(events: &[AgentEvent]) -> bool {
    matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. }))
}

fn said(events: &[AgentEvent], text: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(e, AgentEvent::TextDelta { text: t } if t.contains(text)))
}

fn child_done(event: &AgentEvent) -> bool {
    let chip = format!("antigravity-subagent:{CHILD}");
    matches!(leaf(event), (chain, AgentEvent::Done { .. }) if chain == [chip.as_str()])
}

/// Bug 1: agy settles the parent's prompts while its child runs on. The
/// child holds the runtime's live and model work (waited on) across both
/// turns; when it reports with the parent parked, the parent is woken in a
/// turn of the harness's own (noted to the host once) that delivers the
/// report, and the model work never dips from the child's end to that
/// turn's.
#[tokio::test]
async fn a_parked_parent_wakes_on_its_finished_subagent_and_model_work_never_dips() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start(brain.path(), "agy-wake-spawn", &[]).await;
    let chip = format!("antigravity-subagent:{CHILD}");

    let first = live.turn_events().await;
    assert!(completed(&first), "{first:?}");
    assert!(first.iter().any(|e| matches!(e, AgentEvent::ToolCall { id, .. } if id == &chip)));
    assert!(live.turn.background_live(), "the child holds the runtime");
    assert!(live.turn.background_model_work(), "the child asks the model");
    assert_eq!(live.waiting_on(), [chip.as_str()], "and is waited on");

    // A message while it works: answered, the child still held.
    live.send("agy-wake-plain").await;
    let second = live.turn_events().await;
    assert!(completed(&second) && said(&second, "Noted."), "{second:?}");
    assert!(!said(&second, "Delivered"), "no wake while the child works");
    assert!(live.turn.background_live() && live.turn.background_model_work());

    // Every change of model work from here on, as its watchers see it.
    let mut model = live.turn.subscribe_model_work();
    model.borrow_and_update();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sampler = {
        let seen = seen.clone();
        tokio::spawn(async move {
            while model.changed().await.is_ok() {
                let now = *model.borrow_and_update();
                seen.lock().unwrap().push(now);
            }
        })
    };
    let wakes = live.turn.watch_wakes();
    let wakes_before = *wakes.borrow();

    child_reports(brain.path());
    let third = live.turn_events().await;
    let ended = third.iter().position(child_done).expect("the child settled");
    let delivered = third
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Delivered the helper report.")))
        .expect("the wake turn delivered the report");
    assert!(ended < delivered, "{third:?}");
    assert!(completed(&third), "{third:?}");
    assert_eq!(*wakes.borrow(), wakes_before + 1, "one wake noted to the host");

    tokio::time::sleep(Duration::from_millis(300)).await;
    sampler.abort();
    assert_eq!(
        *seen.lock().unwrap(),
        [false],
        "model work held from the child's end through the wake turn, let go only at its end"
    );
    assert!(!live.turn.background_live());
    assert!(live.waiting_on().is_empty());
}

/// A message coming in as the child finishes carries the news itself: it
/// runs as the next turn, no wake turn of the harness's own is sent on top,
/// and the model work is held until that turn opens.
#[tokio::test]
async fn a_message_coming_as_the_subagent_finishes_supersedes_the_wake() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(harness_with(brain.path(), SLOW_DEBOUNCE_MS, SILENCE_MS), "agy-wake-spawn", &[]).await;
    assert!(completed(&live.turn_events().await));
    let wakes = live.turn.watch_wakes();
    let wakes_before = *wakes.borrow();

    child_reports(brain.path());
    let settled = live.until(child_done).await;
    assert!(!settled.iter().any(|e| matches!(e, AgentEvent::Done { .. })), "{settled:?}");
    assert!(live.turn.background_model_work(), "held for the parent");
    live.send("agy-wake-plain").await;
    let next = live.turn_events().await;
    assert!(completed(&next) && said(&next, "Noted."), "{next:?}");
    assert!(!said(&next, "Delivered"), "{next:?}");

    // Well past the debounce: nothing more comes, and no wake was noted.
    let more = tokio::time::timeout(Duration::from_millis(SLOW_DEBOUNCE_MS * 2), live.stream.next()).await;
    assert!(more.is_err(), "no wake turn: {more:?}");
    assert_eq!(*wakes.borrow(), wakes_before);
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await);
}

/// Bug 2: agy settles a prompt at once with nothing said while its Cascade
/// runs on (its transcript shows the prompt taken and tools called). The
/// model work is held before that turn's Done goes out and stays held
/// until the transcript says the Cascade settled; a message coming
/// meanwhile waits for it rather than cancel it, then runs as a turn.
#[tokio::test]
async fn an_early_settled_prompt_holds_model_work_until_the_cascade_settles() {
    let brain = tempfile::tempdir().unwrap();
    let log = brain
        .path()
        .join(SESSION)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    let mut live = start(
        brain.path(),
        "agy-early-settle",
        &[("FAKE_AGY_TRANSCRIPT", log.display().to_string())],
    )
    .await;
    let first = live.turn_events().await;
    let settled_at = Instant::now();
    assert!(completed(&first), "{first:?}");
    assert!(!first.iter().any(|e| matches!(e, AgentEvent::TextDelta { .. })), "nothing said");
    assert!(
        live.turn.background_model_work(),
        "held before the turn's Done went out"
    );
    assert!(!live.turn.background_live(), "no task or subagent");

    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(live.turn.background_model_work(), "the Cascade runs on");

    // A message now waits for the Cascade, then runs as its own turn.
    live.send("agy-wake-plain").await;
    let next = live.turn_events().await;
    assert!(completed(&next) && said(&next, "Noted."), "{next:?}");
    assert!(
        settled_at.elapsed() >= Duration::from_millis(2000),
        "sent only once the Cascade settled ({:?})",
        settled_at.elapsed()
    );
    assert!(live.model_work_reads(false, Duration::from_secs(3)).await, "let go once it settled");
}

/// A system steer held for a self-continued turn on the wire
/// (`quiet_steer_at`) is handed to the Cascade hold when the wire goes quiet
/// with the parent Cascade still at work: sent only once the Cascade
/// settles, never prompted into it, and never cancelling it.
#[tokio::test]
async fn a_system_steer_held_for_the_wire_waits_for_the_cascade_too() {
    let brain = tempfile::tempdir().unwrap();
    let log = brain
        .path()
        .join(SESSION)
        .join(".system_generated")
        .join("logs")
        .join("transcript.jsonl");
    // The Cascade's hold is capped from the turn-silence bound: a slow
    // one outlasts the 6 s Cascade.
    let mut live = start_on(
        harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS),
        "agy-early-settle-busy",
        &[("FAKE_AGY_TRANSCRIPT", log.display().to_string())],
    )
    .await;
    let first = live.turn_events().await;
    let settled_at = Instant::now();
    assert!(completed(&first), "{first:?}");

    // The agent carries on on the wire from 0.6 s to about 1.6 s; the
    // Cascade settles at 6 s. Steered as the wire runs: held for it, then,
    // the wire quiet (about 4.6 s), for the Cascade.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    live.send_system("agy-wake-plain").await;
    let next = live.turn_events().await;
    assert!(completed(&next) && said(&next, "Noted."), "{next:?}");
    assert!(
        settled_at.elapsed() >= Duration::from_millis(5500),
        "sent only once the Cascade settled, not as the wire went quiet ({:?})",
        settled_at.elapsed()
    );
    assert!(
        !next.iter().chain(&first).any(|e| matches!(
            e,
            AgentEvent::Done {
                status: DoneStatus::Interrupted,
                ..
            }
        )),
        "nothing was cancelled: {next:?}"
    );
}

/// P2-1: a child finishing while a turn is still open, the parent saying
/// nothing after it before the turn ends, may have reached the Cascade only
/// as it ended: once the turn parks, the parent wakes on it, the model work
/// held from before that turn's Done through the wake turn.
#[tokio::test]
async fn a_subagent_finishing_as_a_silent_turn_ends_wakes_the_parent() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(
        harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS),
        "agy-wake-spawn",
        &[],
    )
    .await;
    assert!(completed(&live.turn_events().await));
    let wakes = live.turn.watch_wakes();
    let wakes_before = *wakes.borrow();

    live.send("agy-wake-slow").await;
    live.until(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Working on it."))).await;
    child_reports(brain.path());
    let rest = live.turn_events().await;
    assert!(rest.iter().any(child_done), "the child settled within the turn: {rest:?}");
    assert!(completed(&rest), "{rest:?}");
    assert!(live.turn.background_model_work(), "held before the turn's Done went out");
    let woke = live.turn_events().await;
    assert!(said(&woke, "Delivered the helper report."), "{woke:?}");
    assert!(completed(&woke));
    assert_eq!(*wakes.borrow(), wakes_before + 1);
}

/// P2-1's other side: the parent answered after the child finished within
/// the turn, so the report was in it: no wake.
#[tokio::test]
async fn a_subagent_the_turn_answered_after_wakes_nothing() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(
        harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS),
        "agy-wake-spawn",
        &[],
    )
    .await;
    assert!(completed(&live.turn_events().await));
    let wakes = live.turn.watch_wakes();
    let wakes_before = *wakes.borrow();

    live.send("agy-wake-slow-talk").await;
    live.until(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Working on it."))).await;
    child_reports(brain.path());
    let rest = live.turn_events().await;
    assert!(rest.iter().any(child_done), "the child settled within the turn: {rest:?}");
    assert!(said(&rest, "Got its report."), "{rest:?}");
    assert!(completed(&rest));
    let more = tokio::time::timeout(Duration::from_millis(WAKE_DEBOUNCE_MS * 4), live.stream.next()).await;
    assert!(more.is_err(), "no wake turn: {more:?}");
    assert_eq!(*wakes.borrow(), wakes_before);
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await);
}

/// P1-R2: a child silent past its bound is let go only while the parent is
/// parked: under an open turn its silence is that turn's. Let go, it no
/// longer holds the runtime; its late report still reopens it, settles it
/// `Completed` and wakes the parent.
#[tokio::test]
async fn a_silent_subagent_is_let_go_only_while_parked_and_its_late_report_still_wakes() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(
        harness_full(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS, Some(3000)),
        "agy-wake-spawn",
        &[],
    )
    .await;
    assert!(completed(&live.turn_events().await));

    // A 6 s turn with the child silent throughout: never let go under it.
    live.send("agy-wake-slow").await;
    let slow = live.turn_events().await;
    assert!(completed(&slow), "{slow:?}");
    assert!(!slow.iter().any(child_done), "not let go under an open turn: {slow:?}");
    assert!(live.turn.background_model_work(), "still held as the turn ends");

    // Parked: let go within a poll, wakes nothing, holds nothing.
    let let_go = live.until(child_done).await;
    let chip = format!("antigravity-subagent:{CHILD}");
    assert!(
        matches!(leaf(let_go.last().unwrap()), (chain, AgentEvent::Done { status: DoneStatus::Interrupted, .. }) if chain == [chip.as_str()]),
        "{let_go:?}"
    );
    assert!(!let_go.iter().any(|e| matches!(e, AgentEvent::Done { .. })), "no turn: {let_go:?}");
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await);
    assert!(!live.turn.background_live());

    // Its report, late: reopened, settled Completed, and the parent wakes.
    child_reports(brain.path());
    let woke = live.turn_events().await;
    assert!(
        woke.iter().any(|e| matches!(leaf(e), (chain, AgentEvent::Done { status: DoneStatus::Completed, .. }) if chain == [chip.as_str()])),
        "{woke:?}"
    );
    assert!(said(&woke, "Delivered the helper report."), "{woke:?}");
    assert!(completed(&woke));
}

// ---------------------------------------------------------------------------
// A cancel of ours takes the parent's running subagents with it
// ---------------------------------------------------------------------------

fn child_interrupted(event: &AgentEvent) -> bool {
    let chip = format!("antigravity-subagent:{CHILD}");
    matches!(leaf(event), (chain, AgentEvent::Done { status: DoneStatus::Interrupted, .. }) if chain == [chip.as_str()])
}

impl Live {
    /// Every event within `window`, the stream still open after it.
    async fn quiet_for(&mut self, window: Duration) -> Vec<AgentEvent> {
        let mut events = Vec::new();
        let until = tokio::time::Instant::now() + window;
        while let Ok(Some(event)) = tokio::time::timeout_at(until, self.stream.next()).await {
            events.push(event.expect("stream event"));
        }
        events
    }
}

/// A held turn with a child at work: spawned, chip out, the child waited on.
async fn holding_with_a_child(prompt: &str) -> (tempfile::TempDir, Live) {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS), prompt, &[]).await;
    let chip = format!("antigravity-subagent:{CHILD}");
    live.until(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Spawned a helper."))).await;
    assert_eq!(live.waiting_on(), [chip.as_str()], "the child is waited on");
    (brain, live)
}

/// agy_acp_server 1.5.2 kills a running subagent with the prompt a member's
/// steer preempts. Its chip settles `Interrupted` with the cut turn, the
/// runtime stops waiting on it, and the steer's prompt tells the parent of
/// it (its id and transcript), once.
#[tokio::test]
async fn a_preempting_steer_settles_the_subagents_its_cancel_took_and_tells_the_parent() {
    let (_brain, mut live) = holding_with_a_child("agy-cancel-hold").await;

    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    let settled = next.iter().position(child_interrupted).expect("the child's chip settled");
    let told = next
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "Echo: told"))
        .unwrap_or_else(|| panic!("the steer's prompt told of the child: {next:?}"));
    assert!(settled < told, "{next:?}");
    assert!(completed(&next), "{next:?}");
    assert!(live.waiting_on().is_empty(), "nothing waited on");
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await, "no model work held");
    assert!(!live.turn.background_live());

    live.send("agy-cancel-echo").await;
    let again = live.turn_events().await;
    assert!(said(&again, "Echo: untold"), "told once: {again:?}");
    assert!(!again.iter().any(child_done), "{again:?}");
}

/// A member's stop does the same: the child settles with the stopped turn,
/// and the next prompt from idle tells the parent of it, once.
#[tokio::test]
async fn a_stop_settles_the_subagents_its_cancel_took_and_the_next_prompt_tells_once() {
    let (_brain, mut live) = holding_with_a_child("agy-cancel-hold").await;

    live.turn.stop_turn();
    let stopped = live.turn_events().await;
    assert!(stopped.iter().any(child_interrupted), "{stopped:?}");
    assert!(
        matches!(stopped.last(), Some(AgentEvent::Done { status: DoneStatus::Interrupted, .. })),
        "{stopped:?}"
    );
    assert!(live.waiting_on().is_empty());
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await);

    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    assert!(completed(&next) && said(&next, "Echo: told"), "{next:?}");
    live.send("agy-cancel-echo").await;
    let third = live.turn_events().await;
    assert!(completed(&third) && said(&third, "Echo: untold"), "{third:?}");
}

/// The turn's own end beat the preempting cancel (`end_turn`): the cancel
/// reached an idle session, so nothing settles at once (the usual cause is
/// a child that just finished, its tail not yet having read its end), and
/// the steer's prompt tells of nothing. agy_acp_server 1.5.2 still halted
/// the session with that cancel, children too: a child still open once a
/// slowest tail poll is past (`STRAY_CANCEL_RECHECK`, R3) was the cancel's.
/// Its chip settles `Interrupted` then, nothing is waited on, and the next
/// prompt tells the parent of it, once.
#[tokio::test]
async fn a_turn_ending_before_its_cancel_settles_a_still_open_subagent_only_at_the_recheck() {
    let (_brain, mut live) = holding_with_a_child("agy-cancel-hold-race").await;

    let cancelled_at = Instant::now();
    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    assert!(completed(&next) && said(&next, "Echo: untold"), "{next:?}");
    assert!(!next.iter().any(child_done), "{next:?}");

    let recheck = live.until(child_interrupted).await;
    assert!(
        cancelled_at.elapsed() >= Duration::from_secs(4),
        "settled only at the recheck ({:?}): {recheck:?}",
        cancelled_at.elapsed()
    );
    assert!(live.waiting_on().is_empty(), "nothing waited on");
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await, "no model work held");

    live.send("agy-cancel-echo").await;
    let told = live.turn_events().await;
    assert!(completed(&told) && said(&told, "Echo: told"), "{told:?}");
    live.send("agy-cancel-echo").await;
    let again = live.turn_events().await;
    assert!(completed(&again) && said(&again, "Echo: untold"), "told once: {again:?}");
}

/// The parent's own `start_subagent` call, shown as a call of its own.
fn spawn_call_shown(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::ToolCall { id, .. } | AgentEvent::ToolResult { id, .. } if id == "agy-1:5")
}

/// agy_acp_server 1.5.2 fails the `start_subagent` call a cancel cuts before
/// it settles the prompt. Its child's own traffic already gave it a chip:
/// that settles `Interrupted`, with no failed call beside it, on a steer's
/// preempt and on a stop.
#[tokio::test]
async fn a_spawn_call_the_cancel_failed_never_shows_beside_its_interrupted_child() {
    for stop in [false, true] {
        let (_brain, mut live) = holding_with_a_child("agy-cancel-hold-adopted").await;
        let mut events = Vec::new();
        if stop {
            live.turn.stop_turn();
            events.extend(live.turn_events().await);
        }
        live.send("agy-cancel-echo").await;
        events.extend(live.turn_events().await);
        assert!(events.iter().any(child_interrupted), "stop {stop}: {events:?}");
        assert!(!events.iter().any(spawn_call_shown), "stop {stop}: {events:?}");
        assert!(completed(&events) && said(&events, "Echo: told"), "stop {stop}: {events:?}");
        assert!(live.waiting_on().is_empty(), "stop {stop}");
    }
}

/// A held turn with its spawn call still open and nothing heard of a child:
/// the call itself is waited on.
async fn holding_a_spawn(
    brain: &tempfile::TempDir,
    prompt: &str,
    knobs: impl FnOnce(AcpHarness) -> AcpHarness,
) -> Live {
    let harness = harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS);
    let mut live = start_on(knobs(harness), prompt, &[]).await;
    live.until(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Spawned a helper."))).await;
    assert_eq!(live.waiting_on(), ["agy-1:5"], "the spawn call is waited on");
    live
}

/// The spawn call's own failure.
fn spawn_call_failed(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::ToolResult { id, is_error: true, .. } if id == "agy-1:5")
}

/// The same with the child spawned but nothing heard of it yet: its chip
/// goes out, settled `Interrupted`, in place of the failed call, and the
/// parent is told of it.
#[tokio::test]
async fn a_spawn_call_the_cancel_failed_still_gives_its_unheard_child_a_chip() {
    let brain = tempfile::tempdir().unwrap();
    let mut live = holding_a_spawn(&brain, "agy-cancel-hold-spawning", |h| h).await;
    spawned(brain.path());

    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    let chip = format!("antigravity-subagent:{CHILD}");
    let opened = next
        .iter()
        .position(|e| matches!(e, AgentEvent::ToolCall { id, .. } if *id == chip))
        .unwrap_or_else(|| panic!("the child's chip: {next:?}"));
    let settled = next.iter().position(child_interrupted).expect("the child's chip settled");
    assert!(opened < settled, "{next:?}");
    assert!(!next.iter().any(spawn_call_shown), "{next:?}");
    assert!(completed(&next) && said(&next, "Echo: told"), "{next:?}");
    assert!(live.waiting_on().is_empty());
}

/// Where the turn's own end beat the cancel, the spawn call's failure was
/// its own: still shown.
#[tokio::test]
async fn a_spawn_call_failing_as_the_turn_ends_before_the_cancel_still_shows() {
    let (_brain, mut live) = holding_with_a_child("agy-cancel-hold-adopted-race").await;
    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    assert!(
        next.iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, is_error: true, .. } if id == "agy-1:5")),
        "{next:?}"
    );
    assert!(completed(&next) && said(&next, "Echo: untold"), "{next:?}");
}

/// The same on a stop, the spawn call not adopted yet, so waited on while
/// its failure was held: once shown, nothing is, and the parked runtime
/// holds no work (a phantom agent kept it from ever being reaped).
#[tokio::test]
async fn a_stop_the_turns_own_end_beat_leaves_no_failed_spawn_call_at_work() {
    let brain = tempfile::tempdir().unwrap();
    let mut live = holding_a_spawn(&brain, "agy-cancel-hold-spawning-race", |h| h).await;
    live.turn.stop_turn();
    let stopped = live.turn_events().await;
    assert!(stopped.iter().any(spawn_call_failed), "{stopped:?}");
    assert!(
        matches!(stopped.last(), Some(AgentEvent::Done { status: DoneStatus::Interrupted, .. })),
        "{stopped:?}"
    );
    assert!(live.waiting_on().is_empty(), "nothing at work: {:?}", live.waiting_on());
    assert!(!live.turn.background_model_work() && !live.turn.background_live());
}

/// The engine reads nothing past a turn's last Done, so what a cut spawn
/// call came to goes out ahead of it: its child's chip where one is on disk,
/// else its failure. On an interrupt the cancel ended, one the turn's own
/// end beat (always its failure), and one the agent exits right after (the
/// exit read first, so the EOF arm ends the turn).
#[tokio::test]
async fn an_interrupt_shows_what_a_cut_spawn_call_came_to_before_the_done() {
    for prompt in [
        "agy-cancel-hold-spawning",
        "agy-cancel-hold-spawning-race",
        "agy-cancel-hold-spawning-exit",
    ] {
        for on_disk in [false, true] {
            let brain = tempfile::tempdir().unwrap();
            let exits = prompt.ends_with("-exit");
            let mut live =
                holding_a_spawn(&brain, prompt, |h| if exits { h.with_exit_read_first() } else { h }).await;
            if on_disk {
                spawned(brain.path());
            }
            live.interrupt.cancel();
            let ended = live.turn_events().await;
            let case = format!("{prompt}, on disk {on_disk}: {ended:?}");
            assert!(
                matches!(ended.last(), Some(AgentEvent::Done { status: DoneStatus::Interrupted, .. })),
                "{case}"
            );
            let chip = on_disk && !prompt.ends_with("-race");
            assert_eq!(ended.iter().any(child_interrupted), chip, "{case}");
            assert_eq!(ended.iter().any(spawn_call_failed), !chip, "{case}");
            let late = live.quiet_for(Duration::from_secs(5)).await;
            assert!(!late.iter().any(spawn_call_shown), "said once: {late:?}");
            assert!(!late.iter().any(|e| matches!(e, AgentEvent::Done { .. })), "one Done: {late:?}");
        }
    }
}

/// The agent fails the spawn call a preempt cut and never settles the
/// prompt: the turn closed on the preempt's deadline shows the failure
/// ahead of its Done too.
#[tokio::test]
async fn a_preempt_never_answered_shows_the_cut_spawn_call_before_the_done() {
    let brain = tempfile::tempdir().unwrap();
    let mut live = holding_a_spawn(&brain, "agy-cancel-hold-spawning-wedge", |h| {
        h.with_preempt_timeout(Duration::from_millis(500))
    })
    .await;
    live.send("agy-cancel-echo").await;
    let ended = live.turn_events().await;
    assert!(ended.iter().any(spawn_call_failed), "{ended:?}");
    assert!(completed(&ended), "closed clean for the steer to resume: {ended:?}");
}

/// A preempt's cancel fails the spawn call, and the turn then ends some
/// other way than on the prompt's answer: the agent exits with it (the exit
/// read first), goes silent past the turn's bound, or asks to be signed in.
/// What the call came to is said ahead of the Done each time, a child on
/// disk settled as the cancel's (`Interrupted`), not as the turn's failure.
#[tokio::test]
async fn a_preempted_turn_ending_unanswered_shows_the_cut_spawn_call_before_the_done() {
    for (ending, status) in [
        ("exit", DoneStatus::Completed),
        ("wedge", DoneStatus::Errored),
        ("signin", DoneStatus::Errored),
    ] {
        for on_disk in [false, true] {
            let brain = tempfile::tempdir().unwrap();
            let prompt = format!("agy-cancel-hold-spawning-{ending}");
            let mut live = holding_a_spawn(&brain, &prompt, |h| match ending {
                "exit" => h.with_exit_read_first(),
                // The preempt's own deadline stays out of the watchdog's way.
                "wedge" => h
                    .with_preempt_timeout(Duration::from_secs(60))
                    .with_turn_silence(Some(Duration::from_secs(3))),
                _ => h.with_preempt_timeout(Duration::from_secs(60)),
            })
            .await;
            if on_disk {
                spawned(brain.path());
            }
            live.send("agy-cancel-echo").await;
            let ended = live.turn_events().await;
            let case = format!("{ending}, on disk {on_disk}: {ended:?}");
            let Some(AgentEvent::Done { status: got, error, .. }) = ended.last() else {
                panic!("{case}");
            };
            assert_eq!(*got, status, "{case}");
            let said = error.as_deref().unwrap_or_default();
            match ending {
                "exit" => assert!(error.is_none(), "{case}"),
                "wedge" => assert!(said.contains("stopped responding"), "the watchdog's end: {case}"),
                _ => assert!(said.contains("signed in"), "the sign-in's end: {case}"),
            }
            assert_eq!(ended.iter().any(child_interrupted), on_disk, "{case}");
            assert_eq!(ended.iter().filter(|e| child_done(e)).count(), usize::from(on_disk), "{case}");
            assert_eq!(ended.iter().any(spawn_call_failed), !on_disk, "{case}");
            let late = live.quiet_for(Duration::from_secs(2)).await;
            assert!(late.is_empty(), "nothing after the Done: {late:?}");
        }
    }
}

/// A stop's cancel too: the agent fails the spawn call, then asks to be
/// signed in, which ends the turn before the stop's own deadline does.
#[tokio::test]
async fn a_stopped_turn_ending_on_a_sign_in_shows_the_cut_spawn_call_before_the_done() {
    for on_disk in [false, true] {
        let brain = tempfile::tempdir().unwrap();
        let mut live = holding_a_spawn(&brain, "agy-cancel-hold-spawning-signin", |h| {
            h.with_stop_timeout(Duration::from_secs(60))
        })
        .await;
        if on_disk {
            spawned(brain.path());
        }
        live.turn.stop_turn();
        let ended = live.turn_events().await;
        let case = format!("on disk {on_disk}: {ended:?}");
        let Some(AgentEvent::Done { status: DoneStatus::Errored, error: Some(error), .. }) = ended.last() else {
            panic!("{case}");
        };
        assert!(error.contains("signed in"), "the sign-in's end: {case}");
        assert_eq!(ended.iter().any(child_interrupted), on_disk, "{case}");
        assert_eq!(ended.iter().filter(|e| child_done(e)).count(), usize::from(on_disk), "{case}");
        assert_eq!(ended.iter().any(spawn_call_failed), !on_disk, "{case}");
        let late = live.quiet_for(Duration::from_secs(2)).await;
        assert!(late.is_empty(), "nothing after the Done: {late:?}");
    }
}

/// What a cut spawn call came to goes out after its turn's message closed,
/// ahead of the next prompt: never an act of that prompt's. Met by agy's
/// harness lost, the message fails its turn, unconfirmed and with none of
/// agy's words shown, so it is sent again; read as a reply, it was lost.
#[tokio::test]
async fn a_cut_spawn_call_never_makes_the_next_prompts_lost_harness_an_answer() {
    for stop in [false, true] {
        for on_disk in [false, true] {
            let brain = tempfile::tempdir().unwrap();
            let mut live = holding_a_spawn(&brain, "agy-cancel-hold-spawning", |h| h).await;
            if on_disk {
                spawned(brain.path());
            }
            let mut events = Vec::new();
            if stop {
                live.turn.stop_turn();
                events.extend(live.turn_events().await);
            }
            live.send("agy-lost-harness").await;
            events.extend(live.turn_events().await);
            let case = format!("stop {stop}, on disk {on_disk}: {events:?}");
            // The cut call was said, so there was something to misread.
            assert_eq!(events.iter().any(child_interrupted), on_disk, "{case}");
            assert_eq!(events.iter().any(spawn_call_failed), !on_disk, "{case}");
            assert!(!events.iter().any(|e| matches!(e, AgentEvent::Steered { .. })), "unconfirmed: {case}");
            assert!(!events.iter().any(|e| matches!(e, AgentEvent::TextDelta { .. })), "never shown: {case}");
            let Some(AgentEvent::Done { status: DoneStatus::Errored, error: Some(error), .. }) = events.last() else {
                panic!("the turn failed: {case}");
            };
            assert!(zeron_proto::is_connection_lost_error(error), "{case}");
            assert!(!error.contains("permission denied"), "its headline alone: {case}");
        }
    }
}

/// A system steer never preempts: it waits for the turn's end, and the
/// child it would have cancelled keeps running.
#[tokio::test]
async fn a_system_steer_neither_preempts_nor_settles_a_running_subagent() {
    let (_brain, mut live) = holding_with_a_child("agy-cancel-hold").await;
    let chip = format!("antigravity-subagent:{CHILD}");

    live.send_system("agy-cancel-echo").await;
    let quiet = live.quiet_for(Duration::from_millis(1500)).await;
    assert!(!quiet.iter().any(child_done), "{quiet:?}");
    assert!(!quiet.iter().any(|e| matches!(e, AgentEvent::Done { .. })), "the turn runs on: {quiet:?}");
    assert!(!said(&quiet, "Echo:"), "{quiet:?}");
    assert_eq!(live.waiting_on(), [chip.as_str()]);
}

/// The cancel of a self-continued turn (a member's steer while the agent
/// carries on on the wire by itself, no prompt of ours open) halts the whole
/// session on agy_acp_server 1.5.2, subagents included: the child settles
/// `Interrupted` as the cancel flushes, nothing is waited on, and the
/// flushed prompt tells the parent of it.
#[tokio::test]
async fn a_cancel_of_a_self_continued_turn_settles_its_subagents_and_the_flushed_prompt_tells() {
    let brain = tempfile::tempdir().unwrap();
    spawned(brain.path());
    let mut live = start_on(
        harness_with(brain.path(), WAKE_DEBOUNCE_MS, SLOW_TURN_SILENCE_MS),
        "agy-cancel-busy",
        &[],
    )
    .await;
    let chip = format!("antigravity-subagent:{CHILD}");
    let first = live.turn_events().await;
    assert!(completed(&first), "{first:?}");
    assert_eq!(live.waiting_on(), [chip.as_str()], "the child outlives the turn");

    // The agent carries on on the wire from 0.3 s on, until the cancel
    // halts it (the fixture holds it, so a slow runner never sees it end
    // first): past our own turn's tail (`OWN_TAIL`, 0.5 s) the session reads
    // busy, and the steer cancels the self-continued turn.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    live.send("agy-cancel-echo").await;
    let next = live.turn_events().await;
    let settled = next.iter().position(child_interrupted).expect("the child's chip settled");
    let told = next
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("Echo: told")))
        .unwrap_or_else(|| panic!("the flushed prompt told of the child: {next:?}"));
    assert!(settled < told, "{next:?}");
    assert!(completed(&next), "{next:?}");
    assert!(live.waiting_on().is_empty(), "nothing waited on");
    assert!(live.model_work_reads(false, Duration::from_secs(2)).await, "no model work held");
}
