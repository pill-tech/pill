//! Codex fault matrix, against `tests/fixtures/fake-codex-faults.sh`.
//!
//! - The API-only model refused on a ChatGPT account (`The 'gpt-6.1-terra'
//!   model is not supported when using Codex with a ChatGPT account.`): the
//!   turn fails in those words, the words read as permanent (no transient
//!   retry, no "Log in", no limit), and the next turn on the same app-server
//!   runs clean (no poisoning).
//! - 512 KiB of reply text with emoji, ANSI escapes, an unmatched quote,
//!   NUL, bytes that are not UTF-8 and a stray non-JSON line.
//! - A wedged app-server: stdout closed while the process, its stderr and a
//!   grandchild holding stderr stay alive. The run must end promptly with
//!   the stderr diagnostic, and reap the whole tree.
//! - The pill.dev gateway's own-token 401 (Codex 0.167.1 ignores
//!   `x-should-retry: false` and runs all its reconnects): `no_token`,
//!   `unknown_token` and `thread_ended` end the turn on attempt 1 in the
//!   gateway's words and retire the app-server before retry 2; `turn_closed`
//!   is let retry and served (B50); a stop or an interrupt racing it ends
//!   the turn Interrupted.
//! - pill-router's empty-completion 502 (Codex 0.178.0 ignores
//!   `x-should-retry: false` and would send the same request 30 times): the
//!   turn is interrupted on attempt 1 and ends Errored in the router's
//!   words, the app-server staying for the next turn; one deaf to the
//!   interrupt is retired at the stop deadline; a child's turn is
//!   interrupted and settles Errored; a 502 of anything else is let retry.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{
    CancellationToken, CodexHarness, Harness, HarnessError, RunControls, SteerMessage, TurnControl,
};
use zeron_proto::run_errors::{is_terminal_upstream_empty_completion, provider_problem};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

type Events = BoxStream<'static, Result<AgentEvent, HarnessError>>;

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-codex-faults.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> CodexHarness {
    with_graces(Duration::from_millis(100), Duration::from_millis(300))
}

/// The fixture, with the given interrupt and kill graces.
fn with_graces(interrupt: Duration, kill: Duration) -> CodexHarness {
    CodexHarness::new()
        .with_executable(fixture_path())
        .with_graces(interrupt, kill)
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
    token: CancellationToken,
    turn: TurnControl,
    dir: tempfile::TempDir,
}

async fn start(scenario: &str) -> Run {
    start_on(harness(), scenario).await
}

async fn start_on(harness: CodexHarness, scenario: &str) -> Run {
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
        .run(
            request(&format!("scenario:{scenario}"), dir.path()),
            controls,
        )
        .await
        .expect("run starts");
    Run {
        stream,
        steer,
        token,
        turn,
        dir,
    }
}

async fn until_done(stream: &mut Events, within: Duration) -> Vec<AgentEvent> {
    tokio::time::timeout(within, async {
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

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done { status, error, .. }) => (*status, error.clone()),
        other => panic!("no Done: {other:?}"),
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

fn read_pid(path: &Path) -> Option<i32> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists. A zombie still
    // answers, so a reaped child must also be waited for by its parent.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn gone_within(pid: i32, within: Duration) -> bool {
    let until = Instant::now() + within;
    while alive(pid) && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    !alive(pid)
}

const CHATGPT_REFUSAL: &str =
    "The 'gpt-6.1-terra' model is not supported when using Codex with a ChatGPT account.";

/// The live failure that hit four QA threads at once: the turn fails in the
/// provider's own words, which every classifier reads as permanent, and the
/// app-server takes the next turn cleanly.
#[tokio::test]
async fn an_api_only_model_on_a_chatgpt_account_fails_permanently_without_poisoning() {
    let mut run = start("chatgpt-model").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(
        error.contains(CHATGPT_REFUSAL),
        "the provider's words are kept: {error}"
    );
    assert!(text(&events).is_empty(), "{events:?}");
    // Not a sign-in, not a limit: no "Log in" offered.
    assert_eq!(provider_problem(&error), None, "{error}");
    // Not Google's transient invalid-argument either.
    assert!(!zeron_proto::is_invalid_argument_error(&error), "{error}");
    // No poisoning: the same app-server answers the next turn in full.
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    run.steer
        .send(SteerMessage::text("scenario:plain"))
        .await
        .unwrap();
    let next = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&next), (DoneStatus::Completed, None), "{next:?}");
    assert_eq!(text(&next), "ok:2");
    assert!(alive(pid), "the app-server stays warm");
}

/// GAP (origin/main): nothing refuses an API-only model for a ChatGPT
/// sign-in before dispatch; the request reaches Codex and fails on the wire
/// (above). The harness passes the model through as asked: pinned here so a
/// pre-dispatch gate (hub or harness) shows up as a deliberate change.
#[tokio::test]
async fn gap_the_api_only_model_is_dispatched_to_a_chatgpt_account() {
    let mut run = start("chatgpt-model").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::SessionStarted { .. })),
        "the turn was dispatched: {events:?}"
    );
}

#[tokio::test]
async fn large_and_binary_unsafe_output_keeps_the_framing_whole() {
    let mut run = start("big-output").await;
    let events = until_done(&mut run.stream, Duration::from_secs(20)).await;
    assert_eq!(
        done(&events).0,
        DoneStatus::Completed,
        "{:?}",
        events.last()
    );
    let all = text(&events);
    assert_eq!(all.bytes().filter(|b| *b == b'x').count(), 524_288);
    assert!(all.contains("\u{1f9ea} \u{1b}[31mred\u{1b}[0m \"unmatched \u{0} \u{7}|"));
    assert!(
        all.contains("bad:\u{fffd}\u{fffd}:end"),
        "{}",
        tail(&all, 60)
    );
    run.steer
        .send(SteerMessage::text("scenario:plain"))
        .await
        .unwrap();
    let next = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&next).0, DoneStatus::Completed, "{next:?}");
    assert_eq!(text(&next), "ok:2");
}

/// WS3 P1: a response stream cut mid-reply, which Codex retries by itself
/// (`error {willRetry: true}`, "Reconnecting… 1/5") and streams again
/// whole. The reply holds the finished command step and the retried answer,
/// never `PARTIAL-TRUNC1027`; the next turn runs clean.
#[tokio::test]
async fn a_cut_stream_codex_retries_leaves_only_the_retried_answer() {
    let mut run = start("partial-trunc-retried").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert!(events.contains(&AgentEvent::AttemptReset), "{events:?}");
    let mut parts = Vec::new();
    for event in &events {
        zeron_doc::fold_event_into_parts(&mut parts, event);
    }
    let reply: Vec<(&str, &str)> = parts
        .iter()
        .filter_map(|p| match p {
            zeron_doc::MessagePart::Text { text, .. } => Some(("text", text.as_str())),
            zeron_doc::MessagePart::Reasoning { text, .. } => Some(("reasoning", text.as_str())),
            zeron_doc::MessagePart::Tool { id, .. } => Some(("tool", id.as_str())),
            zeron_doc::MessagePart::Error { message, .. } => Some(("error", message.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        reply,
        vec![
            ("text", "Checking files...\n\n"),
            ("tool", "c-1"),
            ("text", "1027\n\n"),
        ]
    );
    run.steer
        .send(SteerMessage::text("scenario:plain"))
        .await
        .unwrap();
    let next = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&next).0, DoneStatus::Completed, "{next:?}");
    assert_eq!(text(&next), "ok:2");
}

/// A request refused at its start (after a compaction, before a word
/// streamed) and retried by Codex takes nothing back: the words before it
/// stay, and the compaction is said once, as a compaction, never as words
/// glued onto the reply.
#[tokio::test]
async fn a_retry_at_a_requests_start_keeps_what_came_before() {
    let mut run = start("compacted-then-retry").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert!(!events.contains(&AgentEvent::AttemptReset), "{events:?}");
    let mut parts = Vec::new();
    for event in &events {
        zeron_doc::fold_event_into_parts(&mut parts, event);
    }
    let shown: String = parts
        .iter()
        .filter_map(|p| match p {
            zeron_doc::MessagePart::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(shown.starts_with("Working.\n\n"), "{shown:?}");
    assert!(!shown.contains("Context compacted."), "{shown:?}");
    assert!(shown.contains("ok"), "{shown:?}");
    let compactions = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::Compacted { .. }))
        .count();
    assert_eq!(compactions, 1, "{events:?}");
}

/// The shown text of a turn's events, folded as the transcript stores them.
fn shown(events: &[AgentEvent]) -> String {
    let mut parts = Vec::new();
    for event in events {
        zeron_doc::fold_event_into_parts(&mut parts, event);
    }
    parts
        .iter()
        .filter_map(|p| match p {
            zeron_doc::MessagePart::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// P1-H residual P2-B: Plan mode's proposed plan starting mid-response is
/// the reply's own words, not an attempt boundary. A retry after it takes
/// the preamble streamed before it back, so the retried preamble never
/// reads glued to the first one.
#[tokio::test]
async fn a_retry_after_a_plan_starts_takes_its_preamble_back() {
    let mut run = start("plan-retried").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert!(events.contains(&AgentEvent::AttemptReset), "{events:?}");
    assert_eq!(shown(&events), "Drafting a plan.\n\n1. Read\n2. Fix\n\n");
}

/// A proposed plan that completed before the cut is what the request
/// streamed: Codex sends it again on its retry, shown once.
#[tokio::test]
async fn a_retry_after_a_plan_completes_shows_the_plan_once() {
    let mut run = start("plan-completed-retried").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert!(events.contains(&AgentEvent::AttemptReset), "{events:?}");
    assert_eq!(shown(&events), "1. Read\n\n");
}

/// The wedged child (OSS research vector 8): stdout hits EOF while the
/// app-server and a grandchild keep stderr open. The run ends promptly
/// (never waits for stderr to close) with exactly one Errored Done, and
/// reaps the process and its grandchild: zero orphans.
///
/// The fixture's stderr line (`app-server: lost stdout, still running`) is
/// written just after stdout closes, racing the harness noticing the EOF,
/// so whether it reaches the turn's error is not asserted.
#[tokio::test]
async fn a_wedged_app_server_with_stdout_closed_is_ended_and_reaped() {
    let mut run = start("stdout-eof").await;
    let began = Instant::now();
    let rest = tokio::time::timeout(Duration::from_secs(15), async {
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
    .expect("the run ends without waiting for stderr to close");
    let took = began.elapsed();
    assert!(took < Duration::from_secs(10), "took {took:?}");
    let dones: Vec<_> = rest
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(dones.len(), 1, "exactly one end: {rest:?}");
    assert_eq!(
        dones[0].0,
        DoneStatus::Errored,
        "a lost app-server never completes: {rest:?}"
    );
    let app = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(
        gone_within(app, Duration::from_secs(5)).await,
        "the app-server is reaped"
    );
    let grandchild = read_pid(&run.dir.path().join("grandchild.pid")).expect("grandchild pid");
    let reaped = gone_within(grandchild, Duration::from_secs(5)).await;
    if !reaped {
        // SAFETY: cleanup of the fixture's own sleeper.
        unsafe { libc::kill(grandchild, libc::SIGKILL) };
    }
    assert!(
        reaped,
        "the grandchild holding stderr is reaped with the group"
    );
}

/// The gateway's own-token refusals: (code, its words).
const GATEWAY_REFUSALS: [(&str, &str); 4] = [
    ("no_token", "pill.dev gateway: the request carries no token"),
    (
        "unknown_token",
        "pill.dev gateway: the token belongs to no thread",
    ),
    (
        "thread_ended",
        "pill.dev gateway: the token's thread has ended",
    ),
    (
        "turn_closed",
        "pill.dev gateway: the token's thread has no open turn",
    ),
];

/// How long after attempt 1 the fixture plays Codex's retry 2 (and marks
/// it in `retry.2`).
const RETRY_2_AFTER: Duration = Duration::from_secs(2);

/// Whether the stream ends (the run's teardown done) within `within`.
async fn ends_within(stream: &mut Events, within: Duration) -> Vec<AgentEvent> {
    tokio::time::timeout(within, async {
        let mut rest = Vec::new();
        while let Some(event) = stream.next().await {
            rest.push(event.expect("stream event"));
        }
        rest
    })
    .await
    .expect("the run ends once the gateway refused its token for good")
}

/// The gateway refusing its own token for good (`no_token`,
/// `unknown_token`, `thread_ended`): Codex says "Reconnecting... 1/5" with
/// `willRetry` and would run all its reconnects. The harness ends the turn on
/// that first notice, Errored in the gateway's words (never "run codex
/// login", no "Log in"), and retires the app-server, whose token is dead,
/// before retry 2 would have gone out.
#[tokio::test]
async fn a_terminal_gateway_token_401_ends_the_turn_at_once_and_retires_the_app_server() {
    for (code, words) in &GATEWAY_REFUSALS[..3] {
        let mut run = start(&format!("gateway-401:{code}")).await;
        // From the run's start, so spawning the fixture on a loaded box
        // does not count against retry 2's time.
        let began = Instant::now();
        let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
        let took = began.elapsed();
        assert!(took < RETRY_2_AFTER, "{code}: ended after {took:?}");
        let (status, error) = done(&events);
        assert_eq!(status, DoneStatus::Errored, "{code}: {events:?}");
        let error = error.expect("the turn says why");
        assert!(error.contains(words), "{code}: {error}");
        assert!(!error.contains("codex login"), "{code}: {error}");
        assert_eq!(provider_problem(&error), None, "{code}: {error}");
        assert!(text(&events).is_empty(), "{code}: {events:?}");
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, AgentEvent::Done { .. }))
                .count(),
            1,
            "{code}: {events:?}"
        );

        // The run ends, and the app-server is gone before retry 2.
        let rest = ends_within(&mut run.stream, RETRY_2_AFTER).await;
        assert!(
            !rest.iter().any(|e| matches!(e, AgentEvent::Done { .. })),
            "{code}: one end only: {rest:?}"
        );
        let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
        assert!(
            gone_within(pid, RETRY_2_AFTER.saturating_sub(began.elapsed())).await,
            "{code}: the app-server is retired before retry 2"
        );
        tokio::time::sleep(
            (RETRY_2_AFTER + Duration::from_millis(500)).saturating_sub(began.elapsed()),
        )
        .await;
        assert!(
            !run.dir.path().join("retry.2").exists(),
            "{code}: retry 2 never went out"
        );
    }
}

/// B50: `turn_closed` is a request racing its thread's turn opening. The
/// harness lets Codex retry it, and the retry is served: the turn
/// completes with the answer and the app-server stays.
#[tokio::test]
async fn a_turn_closed_401_is_let_retry_and_the_turn_completes() {
    let mut run = start("gateway-401:turn_closed").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert_eq!(text(&events), "served on retry");
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "a retry is progress, not an error: {events:?}"
    );
    assert!(run.dir.path().join("retry.2").exists(), "Codex retried");
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(alive(pid), "the app-server stays warm");
}

/// Codex's reconnects run out on a `turn_closed` 401 (the B50 race lasting
/// past them) and the turn ends `failed` on a bare 401 ("exceeded retry
/// limit", no details, no final notice). The turn ends Errored in the
/// gateway's words from the retried notices, never "run codex login": no
/// "Log in" offered, and the words still say `status 401`, which the hub
/// reads for its one-shot reseat (B50).
#[tokio::test]
async fn a_turn_closed_401_codex_gives_up_on_ends_in_the_gateways_words() {
    let (_, words) = GATEWAY_REFUSALS[3];
    let mut run = start("gateway-401-exhausted:turn_closed").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(error.contains(words), "{error}");
    assert!(!error.contains("codex login"), "{error}");
    assert_eq!(provider_problem(&error), None, "{error}");
    assert!(error.to_ascii_lowercase().contains("status 401"), "{error}");
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "said once, by the Done: {events:?}"
    );
}

/// A Stop, or the runtime's interrupt, racing a terminal gateway 401: the
/// turn ends Interrupted (never Errored), once, and the app-server is
/// retired before retry 2.
#[tokio::test]
async fn a_terminal_gateway_token_401_during_a_stop_ends_the_turn_interrupted() {
    for how in ["stop", "interrupt"] {
        // Long graces for the interrupt: the cancel's own escalation
        // (SIGTERM after the interrupt grace) cannot retire the app-server
        // before retry 2, so only the fast-abort can.
        let harness = match how {
            "stop" => harness(),
            _ => with_graces(Duration::from_secs(5), Duration::from_secs(1)),
        };
        let mut run = start_on(harness, "gateway-401-stopped:unknown_token").await;
        // The turn is under way once its first words arrive.
        tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = run.stream.next().await {
                if matches!(event.expect("stream event"), AgentEvent::TextDelta { .. }) {
                    return;
                }
            }
            panic!("{how}: the stream ended before the turn's words");
        })
        .await
        .expect("the turn starts");
        // The fixture answers the turn/interrupt with the 401: attempt 1.
        let refused = Instant::now();
        match how {
            "stop" => run.turn.stop_turn(),
            _ => run.token.cancel(),
        }
        let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
        assert_eq!(
            done(&events),
            (DoneStatus::Interrupted, None),
            "{how}: {events:?}"
        );
        let rest = ends_within(&mut run.stream, Duration::from_secs(5)).await;
        assert!(
            !rest.iter().any(|e| matches!(e, AgentEvent::Done { .. })),
            "{how}: one end only: {rest:?}"
        );
        let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
        assert!(
            gone_within(pid, Duration::from_secs(2)).await,
            "{how}: the app-server is retired"
        );
        tokio::time::sleep(
            (RETRY_2_AFTER + Duration::from_millis(500)).saturating_sub(refused.elapsed()),
        )
        .await;
        assert!(
            !run.dir.path().join("retry.2").exists(),
            "{how}: retry 2 never went out"
        );
    }
}

/// pill-router's words for its empty-completion 502.
const ROUTER_EMPTY: &str = "upstream returned an empty completion on 2 targets; not trying further targets";

/// pill-router's empty-completion 502, which Codex would retry into 30
/// times: the harness interrupts the turn on attempt 1 (never retiring the
/// app-server, whose token is fine), and the turn ends Errored in the
/// router's words, which the hub reads as no retry's to mend. The same
/// app-server answers the next turn.
#[tokio::test]
async fn a_router_empty_completion_502_interrupts_the_turn_and_keeps_the_app_server() {
    let mut run = start("router-502").await;
    let began = Instant::now();
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert!(began.elapsed() < RETRY_2_AFTER, "ended after {:?}", began.elapsed());
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(error.contains(ROUTER_EMPTY), "{error}");
    assert!(is_terminal_upstream_empty_completion(&error), "{error}");
    assert_eq!(provider_problem(&error), None, "{error}");
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "said once, by the Done: {events:?}"
    );
    let interrupt = std::fs::read_to_string(run.dir.path().join("interrupted.1"))
        .expect("the turn was interrupted");
    assert!(interrupt.contains("\"t-1\""), "{interrupt}");
    // The app-server lives on and takes the next turn in full.
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(alive(pid), "the app-server stays warm");
    run.steer
        .send(SteerMessage::text("scenario:plain"))
        .await
        .unwrap();
    let next = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&next), (DoneStatus::Completed, None), "{next:?}");
    assert_eq!(text(&next), "ok:2");
    assert!(alive(pid), "the same app-server answered");
}

/// An app-server deaf to the `turn/interrupt` sent on the router's 502:
/// the turn ends Errored in the router's words at the stop deadline, once,
/// and the wedged app-server is retired.
#[tokio::test]
async fn a_router_502_the_app_server_never_ends_settles_at_the_deadline() {
    let harness = harness().with_stop_deadline(Duration::from_millis(400));
    let mut run = start_on(harness, "router-502-wedged").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(error.contains(ROUTER_EMPTY), "{error}");
    assert!(
        run.dir.path().join("interrupt.seen").exists(),
        "the turn was asked to stop first"
    );
    let rest = ends_within(&mut run.stream, Duration::from_secs(5)).await;
    assert!(
        !rest.iter().any(|e| matches!(e, AgentEvent::Done { .. })),
        "one end only: {rest:?}"
    );
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(
        gone_within(pid, Duration::from_secs(3)).await,
        "the wedged app-server is retired"
    );
}

/// A 502 that is not the router's empty completion (a proxy's reset) may
/// mend: Codex is let retry, and the retry is served.
#[tokio::test]
async fn a_generic_502_is_let_retry() {
    let mut run = start("generic-502").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert_eq!(text(&events), "served on retry");
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "a retry is progress, not an error: {events:?}"
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(
        !run.dir.path().join("interrupt.seen").exists(),
        "never interrupted"
    );
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(alive(pid), "the app-server stays warm");
}

/// A spawned child's turn retrying into the router's 502: the harness
/// interrupts the child's turn (not the parent's), the child settles
/// Errored in the router's words (never Interrupted), and the parent's
/// turn completes.
#[tokio::test]
async fn a_childs_router_502_interrupts_the_child_and_settles_it_errored() {
    let mut run = start("router-502-child").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert_eq!(text(&events), "parent ok");
    let interrupt = std::fs::read_to_string(run.dir.path().join("child-interrupt"))
        .expect("the child's turn was interrupted");
    assert!(interrupt.contains("\"th-c\""), "{interrupt}");
    assert!(interrupt.contains("\"ct-1\""), "{interrupt}");
    let child_done: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent { parent_tool_use_id, event } => match event.as_ref() {
                AgentEvent::Done { status, error, .. } => {
                    Some((parent_tool_use_id.as_str(), *status, error.clone()))
                }
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(child_done.len(), 1, "{events:?}");
    let (owner, status, error) = &child_done[0];
    assert_eq!(*owner, "spawn-c");
    assert_eq!(*status, DoneStatus::Errored, "{events:?}");
    let error = error.as_deref().expect("the child says why");
    assert!(error.contains(ROUTER_EMPTY), "{error}");
}

/// The `turn/interrupt`s the fixture was sent, a line each.
fn interrupts(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("interrupts.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// Waits for `path` to exist.
async fn appears_within(path: &Path, within: Duration) -> bool {
    let until = Instant::now() + within;
    while !path.exists() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    path.exists()
}

/// How many `Done`s the events hold.
fn dones(events: &[AgentEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, AgentEvent::Done { .. }))
        .count()
}

/// The same app-server takes the next turn in full.
async fn takes_the_next_turn(run: &mut Run, n: usize) {
    let pid = read_pid(&run.dir.path().join("codex.pid")).expect("pid");
    assert!(alive(pid), "the app-server stays warm");
    run.steer
        .send(SteerMessage::text("scenario:plain"))
        .await
        .unwrap();
    let next = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&next), (DoneStatus::Completed, None), "{next:?}");
    assert_eq!(text(&next), format!("ok:{n}"));
    assert!(alive(pid), "the same app-server answered");
}

/// A Stop arriving after the harness already interrupted the turn on the
/// router's 502: the person's stop owns the turn's end, Interrupted, once;
/// the app-server stays.
#[tokio::test]
async fn a_stop_after_the_router_abort_ends_the_turn_interrupted() {
    let mut run = start("router-502-stop").await;
    assert!(
        appears_within(&run.dir.path().join("interrupted.1"), Duration::from_secs(10)).await,
        "the abort's turn/interrupt went out"
    );
    run.turn.stop_turn();
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Interrupted, None), "{events:?}");
    assert_eq!(dones(&events), 1, "{events:?}");
    assert!(run.dir.path().join("stopped.1").exists(), "the stop's turn/interrupt went out");
    takes_the_next_turn(&mut run, 2).await;
}

/// The router's 502 arriving while a Stop is already in flight: no abort
/// of its own (one turn/interrupt, the stop's), and the turn ends
/// Interrupted.
#[tokio::test]
async fn a_router_502_during_a_stop_ends_the_turn_interrupted() {
    let mut run = start("router-502-stopped").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = run.stream.next().await {
            if matches!(event.expect("stream event"), AgentEvent::TextDelta { .. }) {
                return;
            }
        }
        panic!("the stream ended before the turn's words");
    })
    .await
    .expect("the turn starts");
    run.turn.stop_turn();
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Interrupted, None), "{events:?}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(interrupts(run.dir.path()).len(), 1, "the stop's alone: {:?}", interrupts(run.dir.path()));
    takes_the_next_turn(&mut run, 2).await;
}

/// The router's 502 before the app-server announced the turn: the
/// interrupt waits for `turn/started`, goes out once, and the turn ends
/// Errored in the router's words; the app-server stays.
#[tokio::test]
async fn a_router_502_before_the_turn_is_announced_interrupts_it_once_announced() {
    let mut run = start("router-502-early").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    let (status, error) = done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert!(error.as_deref().is_some_and(|e| e.contains(ROUTER_EMPTY)), "{error:?}");
    let sent = interrupts(run.dir.path());
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].contains("\"t-1\""), "{sent:?}");
    takes_the_next_turn(&mut run, 2).await;
}

/// A turn interrupted on the router's 502 that Codex ends with
/// `turn/failed` (a bare 502) or `turn/aborted`: Errored in the router's
/// words, and the app-server stays for the next turn.
#[tokio::test]
async fn a_router_502_turn_that_fails_or_aborts_settles_errored_and_keeps_the_app_server() {
    for scenario in ["router-502-failed", "router-502-aborted"] {
        let mut run = start(scenario).await;
        let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
        let (status, error) = done(&events);
        assert_eq!(status, DoneStatus::Errored, "{scenario}: {events:?}");
        let error = error.expect("the turn says why");
        assert!(error.contains(ROUTER_EMPTY), "{scenario}: {error}");
        assert!(is_terminal_upstream_empty_completion(&error), "{scenario}: {error}");
        assert_eq!(dones(&events), 1, "{scenario}: {events:?}");
        takes_the_next_turn(&mut run, 2).await;
    }
}

/// An answer that completed before the harness's turn/interrupt reached
/// Codex stands: Completed, never Errored.
#[tokio::test]
async fn an_answer_that_beat_the_router_abort_stands() {
    let mut run = start("router-502-completed").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    assert_eq!(text(&events), "served");
    takes_the_next_turn(&mut run, 2).await;
}

/// A child's router 502 naming no `turnId`: the child's turn last started
/// is the one interrupted, and it settles Errored.
#[tokio::test]
async fn a_childs_router_502_naming_no_turn_interrupts_the_turn_it_started() {
    let mut run = start("router-502-child-noturn").await;
    let events = until_done(&mut run.stream, Duration::from_secs(10)).await;
    assert_eq!(done(&events), (DoneStatus::Completed, None), "{events:?}");
    let interrupt = std::fs::read_to_string(run.dir.path().join("child-interrupt"))
        .expect("the child's turn was interrupted");
    assert!(interrupt.contains("\"th-c\"") && interrupt.contains("\"ct-1\""), "{interrupt}");
    let child = events.iter().find_map(|e| match e {
        AgentEvent::Subagent { event, .. } => match event.as_ref() {
            AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
            _ => None,
        },
        _ => None,
    });
    let (status, error) = child.expect("the child settled");
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert!(error.as_deref().is_some_and(|e| e.contains(ROUTER_EMPTY)), "{error:?}");
}

/// Live (ignored; needs a real Codex): the real app-server
/// (`PILL_LIVE_CODEX`, else `/usr/local/bin/codex`), on today's shipped
/// `config.toml` (`request_max_retries = 0`), against a stand-in gateway
/// that answers every request with pill-router's empty-completion 502 and
/// `x-should-retry: false`. The request goes out once (30 times on Codex
/// 0.178.0's own), and the turn ends Errored in the router's words.
///
///   cargo test -p zeron-harness --test codex_fault_matrix live_codex -- --ignored --nocapture
#[tokio::test]
#[ignore = "runs the real codex binary"]
async fn live_codex_sends_the_routers_empty_completion_once_and_settles_errored() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let exe = std::env::var("PILL_LIVE_CODEX").unwrap_or_else(|_| "/usr/local/bin/codex".into());
    assert!(Path::new(&exe).exists(), "no codex at {exe}");
    const BODY: &str = r#"{"error":{"message":"upstream returned an empty completion on 2 targets; not trying further targets (last: empty completion from upstream (stop_reason=end_turn, output_tokens=4)).","type":"upstream_error"}}"#;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let posts = Arc::new(AtomicUsize::new(0));
    let counted = posts.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut conn, _)) = listener.accept().await else { return };
            let counted = counted.clone();
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 8192];
                let head_end = loop {
                    let Ok(n) = conn.read(&mut buf).await else { return };
                    if n == 0 {
                        return;
                    }
                    got.extend_from_slice(&buf[..n]);
                    if let Some(at) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                        break at + 4;
                    }
                };
                let head = String::from_utf8_lossy(&got[..head_end]).to_ascii_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse().ok())
                    .unwrap_or(0);
                while got.len() < head_end + length {
                    let Ok(n) = conn.read(&mut buf).await else { return };
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                let answer = if head.starts_with("post") {
                    counted.fetch_add(1, Ordering::SeqCst);
                    format!(
                        "HTTP/1.1 502 Bad Gateway\r\ncontent-type: application/json\r\nx-should-retry: false\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{BODY}",
                        BODY.len()
                    )
                } else {
                    "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_owned()
                };
                let _ = conn.write_all(answer.as_bytes()).await;
                let _ = conn.shutdown().await;
            });
        }
    });

    let shipped: serde_json::Value =
        serde_json::from_str(include_str!("../../../pill/harnesses/codex.json")).unwrap();
    let config = shipped["files"][0]["body"].as_str().unwrap().replace("{address}", &address);
    assert!(config.contains("request_max_retries = 0\n"), "{config}");
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("codex-home");
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("config.toml"), config).unwrap();
    let mut req = request("say hi", dir.path());
    req.env.insert("CODEX_HOME".into(), home.display().to_string());
    req.env.insert("PILL_MODEL_KEY".into(), "sk-live-smoke".into());
    let (_steer, steer_rx) = mpsc::channel(8);
    let token = CancellationToken::new();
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
        turn: TurnControl::default(),
    };
    let began = Instant::now();
    let mut stream = CodexHarness::new()
        .with_executable(PathBuf::from(&exe))
        .run(req, controls)
        .await
        .expect("run starts");
    let events = until_done(&mut stream, Duration::from_secs(120)).await;
    let took = began.elapsed();
    // Anything Codex would still send goes out within its backoff.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let sent = posts.load(Ordering::SeqCst);
    let (status, error) = done(&events);
    println!("live codex: {sent} request(s); {status:?} after {took:?}: {error:?}");
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(error.contains(ROUTER_EMPTY), "{error}");
    assert_eq!(sent, 1, "the request went out once");
    token.cancel();
}

/// The last `n` characters of `s`, cut on a character boundary.
fn tail(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect()
}
