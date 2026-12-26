//! Antigravity (ACP) fault matrix: the shapes live agy_acp_server turns were
//! seen to take on the night of the harness reliability sweep, each played by
//! `tests/fixtures/fake-agy-faults.sh`.
//!
//! - A final empty text chunk (`""`) followed by `end_turn` completes the turn
//!   at once: nothing waits for the 10-minute turn-silence watchdog after the
//!   last text (the trailing post-text hang).
//! - The same empty chunk with no prompt answer is ended by the watchdog,
//!   Errored, and the wedged process retired.
//! - Stray text after `end_turn` never leaks into the next turn.
//! - The B96 refusal is still read as a refusal with an empty chunk after it.
//! - agy's live quota banner (`Usage Limit Reached` ...) as reply text.
//! - A model the agent does not advertise is refused before any prompt.
//! - 512 KiB of reply text with emoji, ANSI escapes, an unmatched quote, NUL,
//!   a control char and bytes that are not UTF-8 keeps the framing whole.
//!
//! Own test binary: the watchdog bounds are process-global env knobs.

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

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

/// agy's quota banner as it arrives live: the title, a blank line, the body.
const USAGE_LIMIT_BANNER: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. Your limit will reset in 51 minutes, 9 seconds.";

/// The turn-silence and prompt-stall bounds every test here runs with.
const SILENCE_MS: u64 = 1000;

fn init_env() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: set before any harness runs in this test process; every
        // test in this binary shares the one value.
        unsafe {
            std::env::set_var("ZERON_ACP_TURN_SILENCE_MS", SILENCE_MS.to_string());
            std::env::set_var("ZERON_ACP_PROMPT_STALL_MS", SILENCE_MS.to_string());
        }
    });
}

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-agy-faults.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn antigravity() -> AcpHarness {
    init_env();
    AcpHarness::antigravity().with_executable(fixture_path())
}

fn request(prompt: &str, cwd: &Path) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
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
    _interrupt: CancellationToken,
    _turn: TurnControl,
    pidfile: PathBuf,
    dir: tempfile::TempDir,
}

fn controls() -> (
    RunControls,
    mpsc::Sender<SteerMessage>,
    CancellationToken,
    TurnControl,
) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
    let interrupt = CancellationToken::new();
    let turn = TurnControl::default();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_questions: Vec<UserInputQuestion>| {
            oneshot::channel::<Vec<UserInputAnswer>>().1
        }),
        steering: steer_rx,
        interrupt: interrupt.clone(),
        turn: turn.clone(),
    };
    (controls, steer_tx, interrupt, turn)
}

async fn start_with(
    harness: AcpHarness,
    scenario: &str,
    model: Option<&str>,
) -> Result<Run, HarnessError> {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
    let (controls, steer, interrupt, turn) = controls();
    let mut req = request(
        &format!("scenario:{scenario} pidfile:{}", pidfile.display()),
        dir.path(),
    );
    req.model = model.map(str::to_owned);
    let stream = harness.run(req, controls).await?;
    Ok(Run {
        stream,
        steer,
        _interrupt: interrupt,
        _turn: turn,
        pidfile,
        dir,
    })
}

async fn start(scenario: &str) -> Run {
    start_with(antigravity(), scenario, None)
        .await
        .expect("run starts")
}

/// Every event up to and including the turn's Done, with when it came.
async fn until_done(stream: &mut Events, within: Duration) -> Vec<(Instant, AgentEvent)> {
    tokio::time::timeout(within, async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let done = matches!(event, AgentEvent::Done { .. });
            events.push((Instant::now(), event));
            if done {
                return events;
            }
        }
        panic!("the stream ended before a Done: {events:?}");
    })
    .await
    .expect("the turn must settle in time")
}

fn plain(events: &[(Instant, AgentEvent)]) -> Vec<AgentEvent> {
    events.iter().map(|(_, e)| e.clone()).collect()
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done { status, error, .. }) => (*status, error.clone()),
        other => panic!("the turn must end with a Done, got {other:?}"),
    }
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
    std::fs::read_to_string(pidfile)
        .expect("the fixture recorded its pid")
        .trim()
        .parse()
        .unwrap()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn gone_within(pid: i32, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while alive(pid) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

fn calls(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("agy-calls.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The next message on a warm run, and its events up to its Done.
async fn next_turn(run: &mut Run, prompt: &str) -> Vec<AgentEvent> {
    run.steer
        .send(SteerMessage::text(prompt))
        .await
        .expect("the run takes the next message");
    plain(&until_done(&mut run.stream, Duration::from_secs(10)).await)
}

/// The trailing post-text hang: agy streams its last text, then an empty
/// chunk, then answers the prompt `end_turn`. The turn must complete at once
/// (well inside the watchdog's bound), with the text it streamed, and the
/// process must stay warm for the next message.
#[tokio::test]
async fn an_empty_final_chunk_then_end_turn_completes_without_waiting_on_the_watchdog() {
    let mut run = start("empty-final-end").await;
    let timed = until_done(&mut run.stream, Duration::from_secs(10)).await;
    let events = plain(&timed);
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(text(&events), "The answer is 42.");
    assert!(errors(&events).is_empty(), "{events:?}");
    // Last text to Done: no trailing wait anywhere near the watchdog.
    let last_text = timed
        .iter()
        .rev()
        .find(|(_, e)| matches!(e, AgentEvent::TextDelta { .. }))
        .map(|(at, _)| *at)
        .expect("a text delta");
    let done_at = timed.last().unwrap().0;
    assert!(
        done_at.duration_since(last_text) < Duration::from_millis(SILENCE_MS / 2),
        "Done came {:?} after the last text",
        done_at.duration_since(last_text)
    );
    // Warm: the next message runs on the same process.
    let pid = pid(&run.pidfile);
    let second = next_turn(&mut run, "scenario:plain").await;
    assert_eq!(done(&second).0, DoneStatus::Completed, "{second:?}");
    assert_eq!(text(&second), "All done.");
    assert!(alive(pid), "the process stays warm");
}

/// The same empty final chunk with no prompt answer: a real wedge. The
/// watchdog ends the turn Errored with its own words (never Completed, never
/// held for longer than its bound plus slack) and retires the process.
#[tokio::test]
async fn an_empty_final_chunk_with_no_prompt_answer_is_ended_by_the_watchdog() {
    let mut run = start("empty-final-stall").await;
    let began = Instant::now();
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    let elapsed = began.elapsed();
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the watchdog says why");
    assert!(zeron_proto::is_turn_silence_error(&error), "{error}");
    assert!(error.contains("Antigravity"), "{error}");
    assert_eq!(
        text(&events),
        "The answer is 42.",
        "the streamed text is kept"
    );
    assert!(
        elapsed >= Duration::from_millis(SILENCE_MS),
        "fired early: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(SILENCE_MS * 5),
        "fired late: {elapsed:?}"
    );
    let pid = pid(&run.pidfile);
    assert!(
        gone_within(pid, Duration::from_secs(5)).await,
        "the wedged process is retired"
    );
}

/// Total silence after the prompt (no update, no answer): the prompt-stall
/// watchdog ends the turn Errored instead of Working forever.
#[tokio::test]
async fn total_silence_after_the_prompt_is_ended_by_the_stall_watchdog() {
    let mut run = start("prompt-stall").await;
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert!(error.is_some(), "{events:?}");
    assert!(!errors(&events).is_empty(), "a visible error: {events:?}");
    assert!(text(&events).is_empty());
}

/// Stray text after `end_turn` (an empty chunk, then `STRAY_AFTER_END`)
/// never leaks into the next turn: that turn shows only its own text and
/// completes.
///
/// Where it goes instead is by design, and pinned as verified on boat: the
/// ACP loop drains a turn's own trailing frames (those already read with the
/// prompt's response) into that turn before its Done ("the drained tail and
/// the Done", `crates/harness/src/acp/mod.rs`), so text right after
/// `end_turn` ends the first turn's reply.
#[tokio::test]
async fn stray_text_after_end_turn_never_leaks_into_the_next_turn() {
    let mut run = start("end-then-late-stray").await;
    let first = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    assert_eq!(done(&first).0, DoneStatus::Completed, "{first:?}");
    // The first turn's own text, then (drained into it) the stray tail.
    assert_eq!(text(&first), "First turn.STRAY_AFTER_END", "{first:?}");
    let second = next_turn(&mut run, "scenario:plain").await;
    assert_eq!(done(&second).0, DoneStatus::Completed, "{second:?}");
    assert!(
        !text(&second).contains("STRAY_AFTER_END"),
        "the stray text leaked: {second:?}"
    );
    assert_eq!(text(&second), "All done.");
    assert!(errors(&second).is_empty(), "{second:?}");
}

/// B96 with an empty chunk after the refusal: still the refusal, still
/// Errored in the words the hub retries.
#[tokio::test]
async fn the_invalid_argument_refusal_with_an_empty_tail_is_still_a_refusal() {
    let mut run = start("refusal-empty-tail").await;
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("an error");
    assert!(zeron_proto::is_invalid_argument_error(&error), "{error}");
    assert!(!zeron_proto::is_turn_silence_error(&error), "{error}");
}

/// agy's live quota banner (its title, a blank line, "You have reached your
/// current quota ...") arrives as ordinary reply text and `end_turn`.
///
/// This test accepts both endings on purpose, so it stays green across the
/// fix landing: on origin/main the turn completes with the banner as its
/// reply (no limit, no failover, no retry); once the quota-banner fix
/// (itm_01M9DVTJ9CB5VVWPPDRFE8FT9T) lands it ends Errored as a limit. Either
/// way it must end promptly, never hang, never be Interrupted. The ignored
/// test below holds only the fixed behaviour.
#[tokio::test]
async fn usage_limit_banner_as_reply_text_is_characterized() {
    let mut run = start("usage-limit").await;
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    let (status, error) = done(&events);
    // Whatever the turn ends as, it must end promptly and never hang.
    match status {
        DoneStatus::Completed => {
            assert_eq!(text(&events), USAGE_LIMIT_BANNER, "{events:?}");
            assert_eq!(error, None);
        }
        DoneStatus::Errored => {
            let error = error.expect("an error");
            assert_eq!(
                zeron_proto::run_errors::provider_problem(&error),
                Some(zeron_proto::run_errors::ProviderProblem::LimitReached),
                "{error}"
            );
        }
        DoneStatus::Interrupted => panic!("nobody interrupted: {events:?}"),
    }
}

#[tokio::test]
#[ignore = "BUG: Antigravity 'Usage Limit Reached' banner completes as reply text (itm_01M9DVTJ9CB5VVWPPDRFE8FT9T)"]
async fn usage_limit_banner_as_reply_text_ends_the_turn_as_a_limit() {
    let mut run = start("usage-limit").await;
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(
        zeron_proto::run_errors::provider_problem(&error.unwrap()),
        Some(zeron_proto::run_errors::ProviderProblem::LimitReached)
    );
}

/// A model the agent does not advertise (a Claude model asked of
/// Antigravity) is refused before any prompt reaches the agent, with the
/// words that name it, and the agent is never told to use it.
#[tokio::test]
async fn a_model_the_agent_does_not_advertise_is_refused_before_any_prompt() {
    let outcome = start_with(antigravity(), "plain", Some("claude-opus-5-5")).await;
    let (message, dir) = match outcome {
        Err(error) => (error.to_string(), None),
        Ok(mut run) => {
            let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
            let (status, error) = done(&events);
            assert_eq!(status, DoneStatus::Errored, "{events:?}");
            assert!(text(&events).is_empty(), "no reply: {events:?}");
            (error.unwrap_or_default(), Some(run.dir))
        }
    };
    assert!(
        message.contains("agent does not advertise requested model claude-opus-5-5"),
        "{message}"
    );
    assert!(
        message.contains("gemini-4-neon-high"),
        "names what is available: {message}"
    );
    if let Some(dir) = dir {
        let calls = calls(dir.path());
        assert!(!calls.iter().any(|c| c == "session/prompt"), "{calls:?}");
        assert!(
            !calls.iter().any(|c| c.contains("claude-opus-5-5")),
            "{calls:?}"
        );
    }
}

/// An advertised model is selected and the turn runs.
#[tokio::test]
async fn an_advertised_model_is_selected_and_the_turn_runs() {
    let mut run = start_with(antigravity(), "plain", Some("gemini-3.7-flash-high"))
        .await
        .expect("run starts");
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(10)).await);
    assert_eq!(done(&events).0, DoneStatus::Completed, "{events:?}");
    let calls = calls(run.dir.path());
    assert!(calls.iter().any(|c| c == "session/prompt"), "{calls:?}");
    assert!(
        calls.iter().any(|c| c == "set:gemini-3.7-flash-high"),
        "the model was set: {calls:?}"
    );
}

/// 512 KiB of text in one frame, then emoji, ANSI escapes, an unmatched
/// quote, NUL and a control char, then raw bytes that are not UTF-8: every
/// byte of the first two arrives, the bad bytes become U+FFFD in their own
/// frame only, and the next turn on the same process is clean.
#[tokio::test]
async fn large_and_binary_unsafe_reply_text_keeps_the_framing_whole() {
    let mut run = start("big-output").await;
    let events = plain(&until_done(&mut run.stream, Duration::from_secs(20)).await);
    let (status, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{:?}", events.last());
    let all = text(&events);
    assert_eq!(
        all.bytes().filter(|b| *b == b'x').count(),
        524_288,
        "every x arrived"
    );
    assert!(
        all.contains("\u{1f9ea} \u{1b}[31mred\u{1b}[0m \"unmatched \u{0} \u{7}|"),
        "specials kept"
    );
    assert!(
        all.contains("bad:\u{fffd}\u{fffd}:end"),
        "bad bytes replaced, frame kept: {}",
        tail(&all, 80)
    );
    let next = next_turn(&mut run, "scenario:plain").await;
    assert_eq!(done(&next).0, DoneStatus::Completed, "{next:?}");
    assert_eq!(text(&next), "All done.");
}

/// The last `n` characters of `s`, cut on a character boundary.
fn tail(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect()
}
