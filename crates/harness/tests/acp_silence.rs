//! Mid-turn silence watchdog (`ZERON_ACP_TURN_SILENCE_MS`, B45): an ACP agent
//! that starts a turn and then goes totally silent — the agy_acp_server wedge
//! — must end the turn Errored with a visible reason and have its process
//! retired, instead of holding Working (and its slot) until someone stops it.
//! Silence while a command is open (within its cap), while a question waits on
//! the person, or between closely spaced stream updates must never trip it;
//! calls agy leaves unresolved or re-opens must not switch it off; and a stop
//! or interrupt in progress owns the turn's end. Own test binary: the env knob
//! is process-global.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    AcpHarness, CancellationToken, Harness, HarnessError, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::{
    AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer, UserInputQuestion,
};

const SILENCE_MS: u64 = 1000;
/// How long an open command may hold the watchdog: 3x the bound.
const HOLD_CAP_MS: u64 = 3 * SILENCE_MS;
/// What the watchdog's error and Done say, at this bound.
const ENDED: &str = "stopped responding for 1 s, so the turn was ended.";

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: set before any harness runs in this test process; every
        // test in this binary shares the one value.
        unsafe { std::env::set_var("ZERON_ACP_TURN_SILENCE_MS", SILENCE_MS.to_string()) };
    });
}

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-acp.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> AcpHarness {
    init_env();
    AcpHarness::grok().with_executable(fixture_path())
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

/// The test's ends of a run's controls.
struct Controls {
    _steer: mpsc::Sender<SteerMessage>,
    interrupt: CancellationToken,
    turn: TurnControl,
}

/// Controls whose input bridge answers every question with `label` after
/// `delay`: a person taking their time.
fn controls(label: &'static str, delay: Duration) -> (RunControls, Controls) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(move |questions: Vec<UserInputQuestion>| {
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
        interrupt: interrupt.clone(),
        turn: turn.clone(),
    };
    (
        controls,
        Controls {
            _steer: steer_tx,
            interrupt,
            turn,
        },
    )
}

async fn start(harness: AcpHarness, prompt: &str) -> (Events, Controls) {
    let (run, c) = controls("unused", Duration::ZERO);
    let stream = harness.run(request(prompt), run).await.expect("run starts");
    (stream, c)
}

/// Every event up to and including the turn's Done, each with when it
/// arrived.
async fn until_done(stream: &mut Events) -> Vec<(Instant, AgentEvent)> {
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let done = matches!(event, AgentEvent::Done { .. });
            events.push((Instant::now(), event));
            if done {
                break;
            }
        }
        events
    })
    .await
    .expect("the turn must settle")
}

/// Waits for the streamed text `marker`, returning when it arrived.
async fn until_text(stream: &mut Events, marker: &str) -> Instant {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match stream.next().await.map(|e| e.expect("stream event")) {
                Some(AgentEvent::TextDelta { text }) if text.contains(marker) => {
                    return Instant::now();
                }
                Some(_) => {}
                None => panic!("the stream ended before {marker:?}"),
            }
        }
    })
    .await
    .expect("the marker in time")
}

fn errors(events: &[(Instant, AgentEvent)]) -> Vec<String> {
    events
        .iter()
        .filter_map(|(_, e)| match e {
            AgentEvent::Error { message } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn done(events: &[(Instant, AgentEvent)]) -> (DoneStatus, Option<String>, Option<String>) {
    match events.last() {
        Some((
            _,
            AgentEvent::Done {
                status,
                error,
                session_id,
                ..
            },
        )) => (*status, error.clone(), session_id.clone()),
        other => panic!("the stream must end the turn with a Done, got {other:?}"),
    }
}

fn arrived(events: &[(Instant, AgentEvent)], pick: impl Fn(&AgentEvent) -> bool) -> Instant {
    events
        .iter()
        .find_map(|(at, e)| pick(e).then_some(*at))
        .unwrap_or_else(|| panic!("event not found in {events:?}"))
}

fn alive(pid: i32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The stream ends with nothing after its Done, and the fixture process
/// that wrote `pidfile` is gone.
async fn assert_retired(stream: Events, pidfile: &Path) {
    let rest = tokio::time::timeout(Duration::from_secs(10), stream.collect::<Vec<_>>())
        .await
        .expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid: i32 = std::fs::read_to_string(pidfile)
        .expect("the fixture recorded its pid")
        .trim()
        .parse()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while alive(pid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(pid), "the wedged agent process ({pid}) was retired");
}

/// The watchdog ended the turn: one visible error, an Errored Done that
/// keeps the session.
fn assert_watchdog_ended(events: &[(Instant, AgentEvent)]) {
    assert_watchdog_ended_saying(events, ENDED);
}

/// As [`assert_watchdog_ended`], with the error and Done saying `ended`.
fn assert_watchdog_ended_saying(events: &[(Instant, AgentEvent)], ended: &str) {
    let errors = errors(events);
    assert_eq!(errors.len(), 1, "one visible error: {events:?}");
    assert_eq!(
        errors[0],
        format!("Grok {ended} Your next message picks up where it left off.")
    );
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(format!("Grok {ended}").as_str()));
    // The engine reads this error back to retire a session that keeps
    // going silent (B76).
    assert!(error.as_deref().is_some_and(zeron_proto::is_turn_silence_error));
    // The session is kept: the next message restores it in a fresh process.
    assert_eq!(session_id.as_deref(), Some("s-1"));
}

async fn assert_completes_without_watchdog(prompt: &str, label: &'static str, delay: Duration) {
    let (run, _c) = controls(label, delay);
    let mut stream = harness()
        .run(request(prompt), run)
        .await
        .expect("run starts");
    let events = until_done(&mut stream).await;
    assert!(errors(&events).is_empty(), "no watchdog error: {events:?}");
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
}

/// A scenario whose silence nothing legitimate holds: the watchdog fires a
/// bound after `marker`'s event, well before any hold cap would run out.
async fn assert_fires_within_the_bound(prompt: &str, marker: impl Fn(&AgentEvent) -> bool) {
    let (mut stream, _c) = start(harness(), prompt).await;
    let events = until_done(&mut stream).await;
    assert_watchdog_ended(&events);
    let since = arrived(&events, marker);
    let (done_at, _) = events.last().unwrap();
    let waited = *done_at - since;
    assert!(
        waited < Duration::from_millis(HOLD_CAP_MS - 500),
        "nothing held the watchdog: fired {waited:?} after the marker"
    );
}

#[tokio::test]
async fn a_silent_mid_turn_hang_ends_the_turn_and_retires_the_process() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let started = Instant::now();
    let (mut stream, _c) = start(
        harness(),
        &format!("scenario:silent-hang {}", pidfile.display()),
    )
    .await;
    let events = until_done(&mut stream).await;
    let elapsed = started.elapsed();

    // The streamed text came through before the silence.
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e, AgentEvent::TextDelta { text } if text.contains("working"))),
        "{events:?}"
    );
    assert_watchdog_ended(&events);
    assert!(
        elapsed >= Duration::from_millis(SILENCE_MS),
        "fired only after the bound: {elapsed:?}"
    );
    assert_retired(stream, &pidfile).await;
}

#[tokio::test]
async fn an_open_tool_holds_the_watchdog_and_its_end_restarts_the_count() {
    let (mut stream, _c) = start(harness(), "scenario:tool-then-hang").await;
    let events = until_done(&mut stream).await;

    // The tool ran silently for longer than the bound without a trip...
    let call_at = arrived(
        &events,
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == "build"),
    );
    let result_at = arrived(
        &events,
        |e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "build"),
    );
    assert!(result_at - call_at > Duration::from_millis(SILENCE_MS));
    // ...and the silence after it counts from its end, not its start (the
    // fixture's tool runs 2 s).
    let (done_at, _) = events.last().unwrap();
    assert!(
        *done_at - call_at >= Duration::from_millis(2000 + SILENCE_MS / 2),
        "counted from the tool's end: {:?} after the call",
        *done_at - call_at
    );
    assert_watchdog_ended(&events);
}

/// A turn that keeps writing only bookkeeping (usage, empty chunks) after
/// its output never goes silent for the idle bound, but makes no progress:
/// the stalled tier (3x the bound by default) ends it and retires the
/// process.
#[tokio::test]
async fn a_keepalive_only_zombie_turn_is_ended_as_stalled() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let (mut stream, _c) = start(
        harness(),
        &format!("scenario:keepalive-zombie {}", pidfile.display()),
    )
    .await;
    let events = until_done(&mut stream).await;
    let worked_at = arrived(
        &events,
        |e| matches!(e, AgentEvent::TextDelta { text } if text.contains("working")),
    );
    // Keepalives kept the idle tier off...
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e, AgentEvent::Usage { .. } | AgentEvent::ContextUsage { .. })),
        "{events:?}"
    );
    assert_watchdog_ended_saying(&events, "stalled without progress for 3 s, so the turn was ended.");
    // ...until the stalled bound, counted from the last progress.
    let (done_at, _) = events.last().unwrap();
    let waited = *done_at - worked_at;
    assert!(
        waited >= Duration::from_millis(3 * SILENCE_MS - 200) && waited < Duration::from_millis(3 * SILENCE_MS + 1500),
        "fired at the stalled bound: {waited:?}"
    );
    assert_retired(stream, &pidfile).await;
}

/// A stalled bound set alone (no environment) wins over the derived one.
#[tokio::test]
async fn a_shorter_stalled_bound_ends_a_zombie_sooner() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let started = Instant::now();
    let (mut stream, _c) = start(
        harness().with_stalled_timeout(Some(Duration::from_millis(1500))),
        &format!("scenario:keepalive-zombie {}", pidfile.display()),
    )
    .await;
    let events = until_done(&mut stream).await;
    assert_watchdog_ended_saying(&events, "stalled without progress for 1.5 s, so the turn was ended.");
    assert!(started.elapsed() < Duration::from_millis(3 * SILENCE_MS), "{:?}", started.elapsed());
    assert_retired(stream, &pidfile).await;
}

/// Bookkeeping alone from the turn's start is no response.
#[tokio::test]
async fn keepalives_before_any_progress_still_say_the_agent_didnt_respond() {
    let (mut stream, _c) = start(harness(), "scenario:keepalive-before-progress").await;
    let events = until_done(&mut stream).await;
    assert_watchdog_ended_saying(&events, "didn't respond for 1 s, so the turn was ended.");
}

#[tokio::test]
async fn a_read_left_unresolved_never_holds_the_watchdog() {
    assert_fires_within_the_bound(
        "scenario:stale-read-then-hang",
        |e| matches!(e, AgentEvent::TextDelta { text } if text.contains("continuing")),
    )
    .await;
}

#[tokio::test]
async fn a_resolved_command_refreshed_by_shape_never_holds_again() {
    assert_fires_within_the_bound(
        "scenario:reopened-tool-then-hang",
        |e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "x1"),
    )
    .await;
}

#[tokio::test]
async fn a_prompt_with_no_progress_says_the_agent_didnt_respond() {
    let (mut stream, _c) = start(harness(), "scenario:no-progress-then-hang").await;
    let events = until_done(&mut stream).await;
    assert_watchdog_ended_saying(&events, "didn't respond for 1 s, so the turn was ended.");
    assert!(
        !events.iter().any(|(_, e)| matches!(
            e,
            AgentEvent::TextDelta { .. } | AgentEvent::ToolCall { .. }
        )),
        "nothing came back for the prompt: {events:?}"
    );
}

/// A command agy never resolves holds the watchdog for its cap, no less
/// (later calls and text don't end it) and not much more.
async fn assert_fires_at_the_cap(prompt: &str, call_id: &str) {
    let (mut stream, _c) = start(harness(), prompt).await;
    let events = until_done(&mut stream).await;
    // The copy says how long it really went silent (the cap, to the second),
    // not the 1 s bound; a late timer may add a second on a loaded box.
    let said = errors(&events)
        .first()
        .and_then(|e| e.strip_prefix("Grok stopped responding for "))
        .and_then(|e| e.split_once(" s, so the turn was ended."))
        .and_then(|(secs, _)| secs.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("a watchdog error naming whole seconds: {events:?}"));
    assert!(
        (HOLD_CAP_MS / 1000..=HOLD_CAP_MS / 1000 + 1).contains(&said),
        "says the silence as it ran ({said} s), not the bound: {events:?}"
    );
    assert_watchdog_ended_saying(
        &events,
        &format!("stopped responding for {said} s, so the turn was ended."),
    );
    let call_at = arrived(
        &events,
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == call_id),
    );
    let (done_at, _) = events.last().unwrap();
    let waited = *done_at - call_at;
    // Past the bound alone (it held), but not much past its cap.
    assert!(
        waited >= Duration::from_millis(HOLD_CAP_MS - 500),
        "held for its cap: fired {waited:?} after the call"
    );
    assert!(
        waited < Duration::from_millis(HOLD_CAP_MS + SILENCE_MS),
        "released at its cap: fired {waited:?} after the call"
    );
}

#[tokio::test]
async fn a_command_never_resolved_holds_only_for_its_cap() {
    assert_fires_at_the_cap("scenario:exec-never-resolves", "hang").await;
}

#[tokio::test]
async fn a_command_abandoned_as_the_model_moves_on_holds_until_its_cap() {
    assert_fires_at_the_cap("scenario:stale-exec-moved-on-then-hang", "bg").await;
}

#[tokio::test]
async fn a_build_beside_side_calls_and_narration_keeps_holding() {
    assert_completes_without_watchdog("scenario:build-beside-side-calls", "unused", Duration::ZERO)
        .await;
}

#[tokio::test]
async fn a_command_beside_a_finished_read_keeps_holding() {
    assert_completes_without_watchdog("scenario:parallel-exec-holds", "unused", Duration::ZERO)
        .await;
}

#[tokio::test]
async fn a_long_open_tool_call_never_trips_the_watchdog() {
    assert_completes_without_watchdog("scenario:slow-tool", "unused", Duration::ZERO).await;
}

#[tokio::test]
async fn a_turn_streaming_in_short_gaps_never_trips_the_watchdog() {
    assert_completes_without_watchdog("scenario:steady-stream", "unused", Duration::ZERO).await;
}

#[tokio::test]
async fn a_question_waiting_on_the_person_never_trips_the_watchdog() {
    // The person takes over twice the bound to answer; the agent then
    // finishes at once.
    assert_completes_without_watchdog(
        "scenario:question",
        "Use tokio",
        Duration::from_millis(SILENCE_MS * 2 + 400),
    )
    .await;
}

/// A stop or interrupt issued before the bound owns the turn's end, even
/// when the wedged agent outlasts the bound ignoring it: Interrupted, no
/// watchdog error, the process retired.
async fn assert_wind_down_owns_the_end(harness: AcpHarness, by: impl FnOnce(&Controls)) {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let (mut stream, c) = start(
        harness,
        &format!("scenario:silent-hang {}", pidfile.display()),
    )
    .await;
    let worked_at = until_text(&mut stream, "working").await;
    by(&c);
    let events = until_done(&mut stream).await;
    let (status, _, _) = done(&events);
    assert_eq!(status, DoneStatus::Interrupted, "{events:?}");
    assert!(
        errors(&events)
            .iter()
            .all(|e| !e.contains("so the turn was ended")),
        "the watchdog stayed out of it: {events:?}"
    );
    // The wind-down outlasted the bound, so only its guard kept the
    // watchdog from firing.
    let (done_at, _) = events.last().unwrap();
    assert!(
        *done_at - worked_at > Duration::from_millis(SILENCE_MS),
        "the wind-down ran past the bound: {:?}",
        *done_at - worked_at
    );
    assert_retired(stream, &pidfile).await;
}

#[tokio::test]
async fn a_stop_in_progress_owns_the_turns_end() {
    assert_wind_down_owns_the_end(
        harness().with_stop_timeout(Duration::from_millis(1500)),
        |c| c.turn.stop_turn(),
    )
    .await;
}

#[tokio::test]
async fn an_interrupt_in_progress_owns_the_turns_end() {
    assert_wind_down_owns_the_end(
        harness().with_graces(Duration::from_millis(1500), Duration::from_millis(500)),
        |c| c.interrupt.cancel(),
    )
    .await;
}

// ---------------------------------------------------------------------------
// Antigravity's post-answer end-turn drain
// ---------------------------------------------------------------------------
//
// agy_acp_server can settle its final text-only `PLANNER_RESPONSE` in the
// session transcript and then never answer `session/prompt` (bba1eb6c): the
// turn settles once the drain passes with nothing stirring, and the wedged
// process is retired. Plain silence stays no turn boundary (#296): text on
// the wire without that transcript step still ends on the watchdog. The
// drain is shorter than the 1 s silence bound here, so whichever ends the
// turn says which path ran.

/// The tests' end-turn drain: well inside the 1 s silence bound.
const DRAIN_MS: u64 = 300;
const ANSWER: &str = "Here is the answer.";
const BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. \
                      Your limit will reset in 51 minutes, 9 seconds.";
const REFUSED: &str = "Request contains an invalid argument.";

/// A fake agy_acp_server (session `fresh`) keeping its transcript under
/// `@BRAIN@` and its pid in `@PIDFILE@`. Each prompt runs as the word it
/// carries; one that "hangs" never answers `session/prompt`.
const FAKE_AGY: &str = r#"#!/usr/bin/env python3
import json, os, sys, time
BRAIN = @BRAIN@
with open(@PIDFILE@, "w") as f:
    f.write(str(os.getpid()))
OPTIONS = [{"id":"model","name":"Model","category":"model","type":"select","currentValue":"gemini-4-neon-high","options":[{"value":"gemini-4-neon-high","name":"Gemini 4 Neon (High)"}]},{"id":"mode","name":"Session Mode","category":"mode","type":"select","currentValue":"default","options":[{"value":"default","name":"Default"},{"value":"yolo","name":"YOLO"}]}]
TRANSCRIPT = os.path.join(BRAIN, "fresh", ".system_generated", "logs", "transcript.jsonl")
INDEX = [200]
ANSWER = @ANSWER@
BANNER = @BANNER@
REFUSED = @REFUSED@
def step(kind, status, content, **extra):
    os.makedirs(os.path.dirname(TRANSCRIPT), exist_ok=True)
    INDEX[0] += 1
    record = {"step_index": INDEX[0], "source": "MODEL", "type": kind, "status": status, "created_at": "2026-12-17T04:39:34Z", "content": content}
    record.update(extra)
    with open(TRANSCRIPT, "a") as log:
        log.write(json.dumps(record) + "\n")
def final(text):
    step("PLANNER_RESPONSE", "DONE", text)
def out(frame):
    sys.stdout.write(json.dumps(frame) + "\n")
    sys.stdout.flush()
def update(u):
    out({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": "fresh", "update": u}})
def chunk(text):
    update({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}})
def respond(ident):
    out({"jsonrpc": "2.0", "id": ident, "result": {"stopReason": "end_turn"}})
def timer(task, seconds):
    step("GENERIC", "RUNNING", "Created At: 2026-12-17T08:00:00+04:00\nTool is running as a background task with task id: %s\nTask Description: Timer: %ds, Prompt: check the merge train\nTask logs are available at: file:///x/%s.log" % (task, seconds, task))
def fired(task):
    step("SYSTEM_MESSAGE", "DONE", "<SYSTEM_MESSAGE>\n[Message] timestamp=2026-12-17T08:04:00Z sender=%s priority=MESSAGE_PRIORITY_HIGH content=check the merge train\n</SYSTEM_MESSAGE>" % task)
asking = None
# A prompt held open for agy's own timer: a cancel settles it, as agy does.
waiting = None
for line in sys.stdin:
    frame = json.loads(line)
    method, ident, params = frame.get("method"), frame.get("id"), frame.get("params") or {}
    if method == "session/cancel" and waiting is not None:
        out({"jsonrpc": "2.0", "id": waiting, "result": {"stopReason": "cancelled"}})
        waiting = None
        continue
    if method is None:
        # The person's answer: the prompt that asked ends.
        if asking is not None and ident == 77:
            respond(asking)
            asking = None
        continue
    if ident is None:
        continue
    if method == "initialize":
        out({"jsonrpc": "2.0", "id": ident, "result": {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}, "authMethods": []}})
    elif method == "session/new":
        out({"jsonrpc": "2.0", "id": ident, "result": {"sessionId": "fresh", "configOptions": OPTIONS}})
    elif method == "session/set_config_option":
        out({"jsonrpc": "2.0", "id": ident, "result": {"configOptions": OPTIONS}})
    elif method == "session/prompt":
        said = json.dumps(params.get("prompt"))
        # A `_NO_UI` prompt writes no USER_INPUT step: nothing of its own
        # in the transcript says a new turn began.
        if "_NO_UI" not in said:
            step("USER_INPUT", "DONE", said)
        if "waited while your own schedule timer" in said:
            # The note said with a message that cut into a timer's wait.
            chunk("noted")
            respond(ident)
        elif "PLAIN" in said:
            # Answered, its final step written just after the response.
            chunk("ok")
            respond(ident)
            time.sleep(0.05)
            final("ok")
        elif "ANSWER_HANG" in said:
            chunk(ANSWER)
            time.sleep(0.05)
            final(ANSWER)
        elif "SILENT_FINAL_HANG" in said:
            final(ANSWER)
        elif "TEXT_HANG" in said:
            chunk(ANSWER)
        elif "CALLS_HANG" in said:
            chunk("Reading it.")
            step("PLANNER_RESPONSE", "DONE", "Reading it.", tool_calls=[{"name": "view_file", "args": {"AbsolutePath": "/w/x"}}])
        elif "CHECKPOINT_HANG" in said:
            chunk(ANSWER)
            final(ANSWER)
            time.sleep(0.15)
            step("CHECKPOINT", "DONE", "compacted")
        elif "COMPACT_MID" in said:
            # The context filled mid-turn: agy compacts (a finished
            # CHECKPOINT), fails another on quota, and goes on to answer.
            chunk("Working.")
            step("CHECKPOINT", "DONE", "Resuming from a compaction", source="SYSTEM")
            step("CHECKPOINT", "ERROR", "RESOURCE_EXHAUSTED", source="SYSTEM")
            time.sleep(0.05)
            chunk(" Done.")
            final("Working. Done.")
            respond(ident)
        elif "BANNER_HANG" in said:
            chunk(BANNER)
            final(BANNER)
        elif "REFUSAL_HANG" in said:
            chunk(REFUSED)
            final(REFUSED)
        elif "LONG_TIMER_HANG" in said:
            # A 90 min timer set in place of the host's wakes: agy keeps the
            # prompt open for it.
            chunk(ANSWER)
            timer("fresh/task-long", 5400)
            final(ANSWER)
            waiting = ident
        elif "MIXED_TIMER_HANG" in said:
            # A 90 min timer and a short one, which fires 1.5 s on.
            chunk(ANSWER)
            timer("fresh/task-long", 5400)
            timer("fresh/task-short", 240)
            final(ANSWER)
            time.sleep(1.5)
            fired("fresh/task-short")
            final(ANSWER)
        elif "LONG_TIMER_STALL" in said:
            # A 90 min timer, then a wedge: no final answer is ever settled.
            chunk(ANSWER)
            timer("fresh/task-long", 5400)
        elif "SILENT_TIMER_HANG" in said:
            # Settled in the transcript alone: a thought on the wire, no text.
            update({"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "hm"}})
            time.sleep(0.05)
            timer("fresh/task-short", 240)
            final(ANSWER)
            waiting = ident
        elif "TIMER_LEFT" in said:
            # Answered with its timer still set, its final step written just
            # after the response.
            chunk("ok")
            timer("fresh/task-short", 240)
            respond(ident)
            time.sleep(0.05)
            final("ok")
        elif "STREAMS_NO_UI" in said:
            # Text for longer than a transcript read is apart.
            for _ in range(12):
                chunk(".")
                time.sleep(0.25)
            respond(ident)
        elif "SHORT_TIMER_HANG" in said:
            chunk(ANSWER)
            timer("fresh/task-short", 240)
            final(ANSWER)
            waiting = ident
        elif "BG_GUARD" in said:
            chunk("Started the server.")
            step("RUN_COMMAND", "RUNNING", "Created At: 2026-12-17T08:00:00+04:00\nTool is running as a background task with task id: fresh/task-1\nTask Description: npm run dev\nTask logs are available at: file:///x/fresh/task-1.log")
            final("Started the server.")
            time.sleep(1.5)
            respond(ident)
        elif "TOOL_GUARD" in said:
            chunk("Building.")
            update({"sessionUpdate": "tool_call", "toolCallId": "build", "kind": "execute", "title": "cargo build", "status": "in_progress", "rawInput": {"command": "cargo build"}})
            time.sleep(0.1)
            final("Building.")
            time.sleep(1.5)
            respond(ident)
        elif "SUBAGENT_GUARD" in said:
            chunk("Spawning a helper.")
            update({"sessionUpdate": "tool_call", "toolCallId": "fresh:5", "title": "Running start_subagent", "kind": "other", "status": "in_progress", "rawInput": {}})
            time.sleep(0.05)
            final("Spawning a helper.")
            time.sleep(0.6)
            respond(ident)
        elif "QUESTION_GUARD" in said:
            chunk("One question first.")
            out({"jsonrpc": "2.0", "id": 77, "method": "session/request_permission", "params": {"sessionId": "fresh", "toolCall": {"toolCallId": "q1", "title": "Which async runtime should I use?"}, "options": [{"optionId": "opt-tokio", "name": "Use tokio"}, {"optionId": "opt-smol", "name": "Use smol"}]}})
            # The final answer lands after the question went out: only the
            # question waiting holds the drain off.
            time.sleep(0.05)
            final("One question first.")
            asking = ident
        else:
            chunk("ok")
            respond(ident)
    else:
        out({"jsonrpc": "2.0", "id": ident, "result": {}})
"#;

/// A run of the fake agy: its harness (drain `drain`), the pidfile its
/// process writes, and the folders it lives in.
struct Agy {
    harness: AcpHarness,
    pidfile: PathBuf,
    dir: tempfile::TempDir,
    _brain: tempfile::TempDir,
}

fn agy(drain: Option<Duration>) -> Agy {
    init_env();
    let dir = tempfile::tempdir().unwrap();
    let brain = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let quoted = |s: &str| serde_json::to_string(s).unwrap();
    let script = FAKE_AGY
        .replace("@BRAIN@", &quoted(&brain.path().display().to_string()))
        .replace("@PIDFILE@", &quoted(&pidfile.display().to_string()))
        .replace("@ANSWER@", &quoted(ANSWER))
        .replace("@BANNER@", &quoted(BANNER))
        .replace("@REFUSED@", &quoted(REFUSED));
    let exe = dir.path().join("fake-agy.py");
    std::fs::write(&exe, script).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let harness = AcpHarness::antigravity()
        .with_executable(exe)
        .with_sessions_root(brain.path())
        .with_end_turn_drain(drain);
    Agy {
        harness,
        pidfile,
        dir,
        _brain: brain,
    }
}

fn drained() -> Agy {
    agy(Some(Duration::from_millis(DRAIN_MS)))
}

impl Agy {
    fn request(&self, prompt: &str) -> RunRequest {
        let mut request = request(prompt);
        request.cwd = self.dir.path().display().to_string();
        request
    }

    async fn start(&self, prompt: &str, label: &'static str, delay: Duration) -> (Events, Controls) {
        let (run, c) = controls(label, delay);
        let stream = self
            .harness
            .run(self.request(prompt), run)
            .await
            .expect("run starts");
        (stream, c)
    }
}

fn texts(events: &[(Instant, AgentEvent)]) -> String {
    events
        .iter()
        .filter_map(|(_, e)| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn started_at(events: &[(Instant, AgentEvent)]) -> Instant {
    arrived(events, |e| matches!(e, AgentEvent::SessionStarted { .. }))
}

/// The drain ended the turn Completed: no error, the session kept, the
/// answer intact, `DRAIN_MS` or more after the answer and before the
/// silence bound.
fn assert_drained_completed(events: &[(Instant, AgentEvent)], answer: &str, min_wait: Duration) {
    assert!(errors(events).is_empty(), "no error: {events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(session_id.as_deref(), Some("fresh"), "the session is kept");
    assert_eq!(texts(events), answer, "the answer streamed intact");
    let answered_at = arrived(
        events,
        |e| matches!(e, AgentEvent::TextDelta { text } if text.contains(answer)),
    );
    let (done_at, _) = events.last().unwrap();
    let waited = *done_at - answered_at;
    assert!(waited >= min_wait, "the drain ran its course: {waited:?}");
    assert!(
        waited < Duration::from_millis(SILENCE_MS),
        "the drain, not the watchdog, ended it: {waited:?}"
    );
    assert!(
        events
            .iter()
            .any(|(_, e)| matches!(e, AgentEvent::AssistantMessageCompleted { .. })),
        "{events:?}"
    );
}

/// The silence watchdog ended an Antigravity turn (#296: the drain never
/// armed).
fn assert_agy_watchdog_ended(events: &[(Instant, AgentEvent)]) {
    assert_agy_watchdog_ended_saying(events, ENDED);
}

/// As [`assert_agy_watchdog_ended`], with the error and Done saying `ended`.
fn assert_agy_watchdog_ended_saying(events: &[(Instant, AgentEvent)], ended: &str) {
    let errors = errors(events);
    assert_eq!(
        errors,
        [format!("Antigravity {ended} Your next message picks up where it left off.")],
        "{events:?}"
    );
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(format!("Antigravity {ended}").as_str()));
    assert!(error.as_deref().is_some_and(zeron_proto::is_turn_silence_error));
    assert_eq!(session_id.as_deref(), Some("fresh"));
}

/// The guard held the drain off: the prompt's own response ended the turn
/// Completed, long past when the drain would have fired.
fn assert_held_until_the_response(events: &[(Instant, AgentEvent)], marker: &str, held: Duration) {
    assert!(errors(events).is_empty(), "no error: {events:?}");
    let (status, error, _) = done(events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    let answered_at = arrived(
        events,
        |e| matches!(e, AgentEvent::TextDelta { text } if text.contains(marker)),
    );
    let (done_at, _) = events.last().unwrap();
    assert!(
        *done_at - answered_at >= held,
        "held until the response: {:?}",
        *done_at - answered_at
    );
}

/// bba1eb6c: the answer streamed, the transcript settled it, and the prompt
/// never got its response. The turn settles Completed after the drain, well
/// ahead of the silence bound, and the wedged process is retired.
#[tokio::test]
async fn a_settled_answer_with_no_prompt_response_settles_after_the_drain_and_retires_the_process() {
    let agy = drained();
    let (mut stream, _c) = agy.start("ANSWER_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_drained_completed(&events, ANSWER, Duration::from_millis(DRAIN_MS));
    assert_retired(stream, &agy.pidfile).await;
}

/// As above, with a system steer (`non_preemptive`) waiting for the turn's
/// end: it never holds the drain off (the turn settles Completed, not on
/// the watchdog), never cancels the generation, and is never confirmed:
/// the process is retired and the engine sends it again.
#[tokio::test]
async fn a_waiting_system_steer_never_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, c) = agy.start("ANSWER_HANG", "unused", Duration::ZERO).await;
    let events = tokio::time::timeout(Duration::from_secs(20), async {
        let mut events = Vec::new();
        let mut steered = false;
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let first_text = matches!(&event, AgentEvent::TextDelta { text } if text.contains(ANSWER));
            let done = matches!(event, AgentEvent::Done { .. });
            events.push((Instant::now(), event));
            if first_text && !steered {
                steered = true;
                c._steer
                    .send(SteerMessage {
                        non_preemptive: true,
                        ..SteerMessage::text("a system note")
                    })
                    .await
                    .unwrap();
            }
            if done {
                break;
            }
        }
        events
    })
    .await
    .expect("the turn must settle");
    assert_drained_completed(&events, ANSWER, Duration::from_millis(DRAIN_MS));
    assert!(
        !events.iter().any(|(_, e)| matches!(e, AgentEvent::Steered { .. })),
        "the waiting steer stays unconfirmed: {events:?}"
    );
    assert_retired(stream, &agy.pidfile).await;
}

/// #296: text on the wire alone is no turn end. Without the transcript's
/// settled final answer the drain never arms: the watchdog ends the turn.
#[tokio::test]
async fn wire_text_without_a_settled_answer_still_ends_on_the_watchdog() {
    let agy = drained();
    let (mut stream, _c) = agy.start("TEXT_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_agy_watchdog_ended(&events);
    assert_retired(stream, &agy.pidfile).await;
}

/// A planner step that calls tools is no final answer, however it reads.
#[tokio::test]
async fn a_planner_step_with_tool_calls_never_arms_the_drain() {
    let agy = drained();
    let (mut stream, _c) = agy.start("CALLS_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_agy_watchdog_ended(&events);
}

/// With the drain off (`ZERON_ACP_END_TURN_DRAIN_MS=0` reads as `None`, see
/// the unit test of the override) the wedge is the watchdog's, as before.
#[tokio::test]
async fn with_the_drain_off_a_settled_answer_ends_on_the_watchdog() {
    let agy = agy(None);
    let (mut stream, _c) = agy.start("ANSWER_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_agy_watchdog_ended(&events);
}

/// agy compacting the session's context mid-turn (a finished `CHECKPOINT`
/// in its transcript) is said as one `Compacted` (trigger `auto`, no
/// figures) ahead of the turn's end, so the list marks it and the node tells
/// the model its tools again; a failed one is none, and the turn completes
/// as it would have.
#[tokio::test]
async fn a_finished_checkpoint_is_said_as_one_compaction() {
    let agy = drained();
    let (mut stream, _c) = agy.start("COMPACT_MID", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    let compactions: Vec<_> = events
        .iter()
        .filter(|(_, e)| matches!(e, AgentEvent::Compacted { .. }))
        .map(|(_, e)| e.clone())
        .collect();
    assert_eq!(
        compactions,
        [AgentEvent::Compacted {
            before_tokens: None,
            after_tokens: None,
            trigger: Some("auto".into())
        }],
        "{events:?}"
    );
    assert!(errors(&events).is_empty(), "{events:?}");
    let (status, error, session_id) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(session_id.as_deref(), Some("fresh"));
    assert_eq!(texts(&events), "Working. Done.");
}

/// agy's post-turn `CHECKPOINT` (compaction) restarts the drain instead of
/// ending or disarming it.
#[tokio::test]
async fn a_checkpoint_after_the_answer_restarts_the_drain() {
    let agy = drained();
    let (mut stream, _c) = agy.start("CHECKPOINT_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    // The CHECKPOINT lands 150 ms after the answer: the drain counts again
    // from there (less a read's slack), past where it would have fired.
    assert_drained_completed(&events, ANSWER, Duration::from_millis(150 + DRAIN_MS - 50));
    assert_retired(stream, &agy.pidfile).await;
}

/// A usage-limit banner the drain settles fails the turn on it, as the
/// prompt's response would have: Errored with the banner, none of it in the
/// transcript, before the watchdog (which would also say an error).
#[tokio::test]
async fn a_held_usage_banner_settled_by_the_drain_fails_the_turn_on_it() {
    let agy = drained();
    let (mut stream, _c) = agy.start("BANNER_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    let (status, error, session_id) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(BANNER));
    assert_eq!(session_id.as_deref(), Some("fresh"));
    assert!(!texts(&events).contains("Usage Limit"), "{events:?}");
    assert!(errors(&events).is_empty(), "the watchdog stayed out of it: {events:?}");
    let (done_at, _) = events.last().unwrap();
    assert!(*done_at - started_at(&events) < Duration::from_millis(SILENCE_MS + 500));
    assert_retired(stream, &agy.pidfile).await;
}

/// A refusal streamed as the reply and settled by the drain fails the turn
/// on it (B96), never Completed.
#[tokio::test]
async fn a_refusal_settled_by_the_drain_fails_the_turn() {
    let agy = drained();
    let (mut stream, _c) = agy.start("REFUSAL_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    let (status, error, _) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the refusal is the turn's error");
    assert!(error.contains(REFUSED), "{error}");
    assert!(!zeron_proto::is_turn_silence_error(&error), "{error}");
    assert_eq!(errors(&events), [error], "one visible error, the refusal's");
    assert_retired(stream, &agy.pidfile).await;
}

/// A background task the turn started (agy wakes the session when it
/// ends) holds the drain off.
#[tokio::test]
async fn a_running_background_task_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, _c) = agy.start("BG_GUARD", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_held_until_the_response(&events, "Started the server.", Duration::from_millis(1400));
}

/// An open tool call holds the drain off.
#[tokio::test]
async fn an_open_tool_call_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, _c) = agy.start("TOOL_GUARD", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_held_until_the_response(&events, "Building.", Duration::from_millis(1400));
}

/// A subagent spawn in flight holds the drain off: agy holds the parent's
/// prompt open while its children run.
#[tokio::test]
async fn a_subagent_spawn_in_flight_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, _c) = agy.start("SUBAGENT_GUARD", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_held_until_the_response(&events, "Spawning a helper.", Duration::from_millis(550));
}

/// A question waiting on the person holds the drain off; the answer ends
/// the turn.
#[tokio::test]
async fn a_question_waiting_on_the_person_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, _c) = agy
        .start("QUESTION_GUARD", "Use tokio", Duration::from_millis(1200))
        .await;
    let events = until_done(&mut stream).await;
    // The person answers 1.2 s in: the drain (0.3 s) never ended it first.
    assert_held_until_the_response(&events, "One question first.", Duration::from_millis(1100));
}

/// A steer that became the next prompt, on a turn the drain settles, is
/// confirmed end to end: its `Steered` boundary goes out ahead of the
/// Completed Done (whichever path sent it first: the answer's first text,
/// or the drain's clean settle).
#[tokio::test]
async fn a_steer_carried_into_a_drained_turn_is_confirmed_before_its_end() {
    let agy = drained();
    let (mut stream, c) = agy.start("PLAIN", "unused", Duration::ZERO).await;
    let first = until_done(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    c._steer.send(SteerMessage::text("ANSWER_HANG")).await.unwrap();
    let events = until_done(&mut stream).await;
    let steered = events
        .iter()
        .position(|(_, e)| matches!(e, AgentEvent::Steered { .. }))
        .unwrap_or_else(|| panic!("the steer is confirmed: {events:?}"));
    assert!(steered < events.len() - 1, "ahead of the Done");
    assert_drained_completed(&events, ANSWER, Duration::from_millis(DRAIN_MS));
    assert_retired(stream, &agy.pidfile).await;
}

/// The last turn's final answer, written after its response, is history to
/// the next turn: it never arms that turn's drain. The next prompt writes
/// no USER_INPUT step of its own, so only the read past the transcript as
/// the prompt goes out (`reset_end_turn!`) keeps that answer from arming
/// it.
#[tokio::test]
async fn a_previous_turns_settled_answer_never_arms_the_next_turn() {
    let agy = drained();
    let (mut stream, c) = agy.start("PLAIN", "unused", Duration::ZERO).await;
    let first = until_done(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    // The fake writes turn one's final step 50 ms after its response.
    tokio::time::sleep(Duration::from_millis(300)).await;
    c._steer.send(SteerMessage::text("TEXT_HANG_NO_UI")).await.unwrap();
    let events = until_done(&mut stream).await;
    assert_agy_watchdog_ended(&events);
}

/// #296, the wire's half: a settled final answer in the transcript with no
/// parent text on the wire this turn never arms the drain.
#[tokio::test]
async fn a_settled_answer_without_wire_text_still_ends_on_the_watchdog() {
    let agy = drained();
    let (mut stream, _c) = agy.start("SILENT_FINAL_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert!(texts(&events).is_empty(), "{events:?}");
    // Nothing came back on the wire: the watchdog's first-progress words.
    assert_agy_watchdog_ended_saying(&events, "didn't respond for 1 s, so the turn was ended.");
}

// ---------------------------------------------------------------------------
// agy's own `schedule` timers (bugs/triage #49548)
// ---------------------------------------------------------------------------
//
// A coordinator set agy's `schedule` timer (90 min, 3 h 30 min) in place of
// the hub's wakes. agy held the prompt open for it, the timer held the
// watchdog off for its 60 min cap, check-ins waited behind it, and then the
// turn ended as "stopped responding for 59 min 54 s".

/// A timer longer than any hold never holds the drain off: the turn ends
/// Completed at its answer, says the timer was dropped, and the process
/// is retired, rather than an hour on as a hang.
#[tokio::test]
async fn a_timer_past_the_hold_ends_the_turn_at_its_answer_saying_so() {
    let agy = drained();
    let (mut stream, _c) = agy.start("LONG_TIMER_HANG", "unused", Duration::ZERO).await;
    let events = until_done(&mut stream).await;
    assert_eq!(
        errors(&events),
        [
            "Antigravity set its own timer for 90 min, past the 59 min a turn can wait on one, \
             so the turn ended at its answer and the timer was dropped."
        ],
        "{events:?}"
    );
    let (status, error, session_id) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(session_id.as_deref(), Some("fresh"));
    assert_eq!(texts(&events), ANSWER);
    let (done_at, _) = events.last().unwrap();
    assert!(
        *done_at - started_at(&events) < Duration::from_millis(SILENCE_MS + 1500),
        "ended at the drain, not past a hold"
    );
    assert_retired(stream, &agy.pidfile).await;
}

/// A timer within the hold still holds the drain off: agy wakes the
/// session when it fires.
#[tokio::test]
async fn a_timer_within_the_hold_still_holds_the_drain_off() {
    let agy = drained();
    let (mut stream, _c) = agy
        .start("SHORT_TIMER_HANG", "unused", Duration::ZERO)
        .await;
    let held = tokio::time::timeout(
        Duration::from_millis(SILENCE_MS + 2 * DRAIN_MS + 500),
        until_done(&mut stream),
    )
    .await;
    assert!(held.is_err(), "no drain nor watchdog ended it: {held:?}");
}

/// A timer past the hold beside one within it: the drain and the watchdog
/// wait for the short one alone, and once it fired the turn ends at its
/// answer, the long one said dropped.
#[tokio::test]
async fn a_short_timer_beside_one_past_the_hold_holds_the_turn_until_it_fires() {
    let agy = drained();
    let (mut stream, _c) = agy
        .start("MIXED_TIMER_HANG", "unused", Duration::ZERO)
        .await;
    let events = until_done(&mut stream).await;
    let errors = errors(&events);
    assert_eq!(errors.len(), 1, "{events:?}");
    assert!(
        errors[0].contains("its own timer for 90 min, past the 59 min"),
        "{errors:?}"
    );
    assert_eq!(done(&events).0, DoneStatus::Completed, "{events:?}");
    assert_eq!(texts(&events), ANSWER);
    let (done_at, _) = events.last().unwrap();
    let answered_at = arrived(&events, |e| matches!(e, AgentEvent::TextDelta { .. }));
    assert!(
        *done_at - answered_at >= Duration::from_millis(1400 + DRAIN_MS),
        "held until the short timer fired: {:?}",
        *done_at - answered_at
    );
    assert_retired(stream, &agy.pidfile).await;
}

/// A timer past the hold keeps no silence: agy wedged behind one with no
/// answer settled ends on the watchdog's bound, not an hour on.
#[tokio::test]
async fn a_stall_behind_a_timer_past_the_hold_ends_on_the_watchdog() {
    let agy = drained();
    let (mut stream, _c) = agy
        .start("LONG_TIMER_STALL", "unused", Duration::ZERO)
        .await;
    let events = until_done(&mut stream).await;
    assert_agy_watchdog_ended(&events);
    assert_retired(stream, &agy.pidfile).await;
}

/// Sends a system steer (a check-in) at the first event `at` picks, and
/// reads on up to and including a Done, for `most` at the longest.
async fn check_in_at(
    stream: &mut Events,
    c: &Controls,
    at: impl Fn(&AgentEvent) -> bool,
    most: Duration,
) -> Vec<(Instant, AgentEvent)> {
    let mut events = Vec::new();
    let mut steered = false;
    let _ = tokio::time::timeout(most, async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let now = !steered && at(&event);
            let done = matches!(event, AgentEvent::Done { .. });
            events.push((Instant::now(), event));
            if now {
                steered = true;
                c._steer
                    .send(SteerMessage {
                        non_preemptive: true,
                        ..SteerMessage::text("hourly check-in")
                    })
                    .await
                    .unwrap();
            }
            if done {
                break;
            }
        }
    })
    .await;
    assert!(steered, "the check-in went out: {events:?}");
    events
}

/// A system steer waiting on a turn held open by agy's timer alone cuts
/// in: the prompt is cancelled, the steer goes out at once with a note of
/// why it waited, and the turn ends on its answer, not the timer's. The
/// same with the end-turn drain off.
#[tokio::test]
async fn a_system_steer_cuts_into_a_wait_on_agys_own_timer() {
    for agy in [drained(), agy(None)] {
        let (mut stream, c) = agy
            .start("SHORT_TIMER_HANG", "unused", Duration::ZERO)
            .await;
        let answered =
            |e: &AgentEvent| matches!(e, AgentEvent::TextDelta { text } if text.contains(ANSWER));
        let events = check_in_at(&mut stream, &c, answered, Duration::from_secs(20)).await;
        assert!(errors(&events).is_empty(), "{events:?}");
        let (status, error, session_id) = done(&events);
        assert_eq!(status, DoneStatus::Completed, "{events:?}");
        assert_eq!(error, None);
        assert_eq!(session_id.as_deref(), Some("fresh"));
        assert_eq!(
            texts(&events),
            format!("{ANSWER}noted"),
            "the steer, with its note, was answered"
        );
        assert!(
            events
                .iter()
                .any(|(_, e)| matches!(e, AgentEvent::Steered { .. })),
            "the steer is confirmed: {events:?}"
        );
    }
}

/// An answer settled in the transcript but never on the wire is no answer
/// to cut in behind, as it arms no drain: the steer waits.
#[tokio::test]
async fn a_system_steer_never_cuts_in_before_the_answer_is_on_the_wire() {
    let agy = drained();
    let (mut stream, c) = agy
        .start("SILENT_TIMER_HANG", "unused", Duration::ZERO)
        .await;
    let started = |e: &AgentEvent| matches!(e, AgentEvent::SessionStarted { .. });
    let events = check_in_at(
        &mut stream,
        &c,
        started,
        Duration::from_millis(3 * SILENCE_MS),
    )
    .await;
    assert!(
        texts(&events).is_empty(),
        "the steer was not sent: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|(_, e)| matches!(e, AgentEvent::Steered { .. } | AgentEvent::Done { .. })),
        "the turn is held for its timer: {events:?}"
    );
}

/// With the drain off too, the last turn's final answer, written after its
/// response, is history to the next turn: its timer still set, a system
/// steer never cuts into the new turn on it, but waits for its end. As in
/// `a_previous_turns_settled_answer_never_arms_the_next_turn`, only the
/// read as the prompt goes out keeps that answer out.
#[tokio::test]
async fn a_previous_turns_answer_never_lets_a_steer_cut_into_the_next_turn() {
    let agy = agy(None);
    let (mut stream, c) = agy.start("TIMER_LEFT", "unused", Duration::ZERO).await;
    let first = until_done(&mut stream).await;
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    c._steer
        .send(SteerMessage::text("STREAMS_NO_UI"))
        .await
        .unwrap();
    let streaming = |e: &AgentEvent| matches!(e, AgentEvent::TextDelta { .. });
    let events = check_in_at(&mut stream, &c, streaming, Duration::from_secs(20)).await;
    assert!(errors(&events).is_empty(), "{events:?}");
    assert_eq!(done(&events).0, DoneStatus::Completed, "{events:?}");
    let said = texts(&events);
    assert!(
        said.starts_with(&".".repeat(12)) && !said.contains("noted"),
        "the turn ran whole: {said}"
    );
}
