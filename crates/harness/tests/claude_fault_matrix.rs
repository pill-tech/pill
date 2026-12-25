//! Claude Code fault matrix, against `tests/fixtures/fake-claude-faults.sh`:
//! the stream-json a live CLI emits for each provider/gateway fault seen in
//! the harness reliability sweep.
//!
//! - An HTTP 200 policy refusal with no text (`stop_reason: "refusal"`, a
//!   `redacted_thinking` block, zero text deltas).
//! - A pill.dev gateway `401 unknown_token` (`the token belongs to no
//!   thread`) the CLI retries, in a run started without the gateway env
//!   (a direct run): read as a refused Anthropic sign-in. A chat started
//!   with the gateway env reads its retried 401s as the gateway's own
//!   (the B121 `run_through_gateway` tests below).
//! - A pill.dev gateway token 401 the CLI does not retry (the gateway says
//!   `x-should-retry: false`): the gateway's words, alone, end the turn.
//! - A 502 with an empty body, retried through and given up on: never an
//!   empty reply, never the 502 leaking into a good answer.
//! - 600 KiB of reply text with emoji, ANSI escapes, an unmatched quote, NUL,
//!   bytes that are not UTF-8 and a stray non-JSON line.
//! - The CLI SIGKILLed in the middle of a turn.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, ClaudeHarness, Harness, RunControls, SteerMessage};
use zeron_proto::run_errors::{ProviderProblem, provider_problem};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-claude-faults.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> ClaudeHarness {
    ClaudeHarness::new().with_executable(fixture_path())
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

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (steer_tx, steer_rx) = mpsc::channel(8);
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
        turn: Default::default(),
    };
    (controls, steer_tx, token)
}

/// Runs one scenario to the end of its stream, in a folder of its own.
async fn run(scenario: &str) -> (Vec<AgentEvent>, tempfile::TempDir, Duration) {
    let dir = tempfile::tempdir().unwrap();
    let (events, took) = run_in(&harness(), scenario, dir.path()).await;
    (events, dir, took)
}

/// Runs one scenario on `harness`, in `dir`, to the end of its stream.
async fn run_in(
    harness: &ClaudeHarness,
    scenario: &str,
    dir: &Path,
) -> (Vec<AgentEvent>, Duration) {
    let (controls, _steer, _token) = controls();
    let started = Instant::now();
    let stream = harness
        .run(request(&format!("scenario:{scenario}"), dir), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(
        Duration::from_secs(15),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("the run ends in time");
    (events, started.elapsed())
}

fn dones(events: &[AgentEvent]) -> Vec<(DoneStatus, Option<String>)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
            _ => None,
        })
        .collect()
}

fn the_done(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
    let all = dones(events);
    assert_eq!(all.len(), 1, "exactly one end: {events:?}");
    all[0].clone()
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

async fn gone_within(pidfile: &Path, within: Duration) -> bool {
    let Ok(pid) = std::fs::read_to_string(pidfile) else {
        return true;
    };
    let pid: i32 = pid.trim().parse().unwrap();
    let deadline = Instant::now() + within;
    // SAFETY: signal 0 only probes whether the pid exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if Instant::now() > deadline {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            return false;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    true
}

/// Whether the turn put anything in front of the person: reply text, a
/// visible error, or an error on its Done.
fn surfaced(events: &[AgentEvent]) -> bool {
    !text(events).trim().is_empty()
        || !errors(events).is_empty()
        || dones(events)
            .iter()
            .any(|(_, e)| e.as_deref().is_some_and(|e| !e.trim().is_empty()))
}

/// The content-free HTTP 200 refusal (pill-router RCA, scenario 1): the
/// turn ends promptly, with exactly one Done, no reply text, and never
/// Interrupted.
///
/// This test accepts Completed or Errored on purpose, so it stays green
/// across the fix landing. On origin/main the CLI's wire types read no
/// `stop_reason` (neither `MessageBody` nor `ResultFrame` in
/// `crates/harness/src/claude/wire.rs` has one), so the turn ends
/// `Completed` with nothing shown (verified on boat): the person sees a turn
/// that answered nothing, and the hub neither retries nor says why. Once the
/// refusal fix (P0-A) lands it ends surfaced. The ignored test below holds
/// only the fixed behaviour.
#[tokio::test]
async fn a_content_free_refusal_ends_promptly_with_no_reply_text() {
    let (events, _dir, took) = run("refusal-200").await;
    assert!(took < Duration::from_secs(5), "took {took:?}");
    let (status, _error) = the_done(&events);
    assert_ne!(status, DoneStatus::Interrupted, "{events:?}");
    assert!(
        text(&events).trim().is_empty(),
        "no text was streamed: {events:?}"
    );
}

#[tokio::test]
#[ignore = "BUG: Claude stop_reason=refusal with no text completes silently (no stop_reason on the wire types)"]
async fn a_content_free_refusal_is_surfaced_to_the_person() {
    let (events, _dir, _) = run("refusal-200").await;
    assert!(surfaced(&events), "the refusal is shown: {events:?}");
    let said = errors(&events).join(" ") + &the_done(&events).1.unwrap_or_default();
    assert!(said.to_lowercase().contains("refus"), "{said}");
}

/// The pill.dev gateway answering `401 unknown_token` (pill-router RCA,
/// scenario 2): the CLI reports only the status and `authentication_failed`
/// in its `api_retry` frames, so two in a row trip `SIGN_IN_REFUSALS` and
/// the turn fails fast (no 3.5-minute backoff) with the process retired.
///
/// This run is started without the gateway env (a direct run, or a harness
/// the node did not route through the gateway), so the harness cannot tell
/// the gateway's 401 from Anthropic's: the CLI's `api_retry` frames carry
/// only the status and `authentication_failed`. The failure is then worded
/// as an Anthropic sign-in ("Authentication failed — sign in to Claude
/// again"), which `provider_problem` turns into a "Log in" fix. The
/// fail-fast and retirement are right.
///
/// A chat started with the gateway env does know: since B121
/// (`Normalizer::set_gateway_auth`) it lets a retried 401 ride out a few
/// more retries and ends in the gateway's own words, no "Log in" offered
/// (`a_gateway_chat_rides_out_three_retried_401s`,
/// `a_gateway_chats_fourth_retried_401_fails_in_the_gateways_words`).
/// The gateway answers `unknown_token` with `x-should-retry: false`, so
/// Claude Code 2.1.319 no longer retries it at all (see
/// `a_gateway_token_401_the_cli_does_not_retry_fails_at_once_in_the_gateways_words`).
#[tokio::test]
async fn a_gateway_unknown_token_401_trips_the_sign_in_refusal_guard() {
    let (events, dir, took) = run("gateway-401-retry").await;
    assert!(
        took < Duration::from_secs(8),
        "failed fast, not after the CLI's backoff: {took:?}"
    );
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(
        error.starts_with("Authentication failed — sign in to Claude again"),
        "{error}"
    );
    // Today's attribution: a Claude sign-in problem.
    assert_eq!(
        provider_problem(&error),
        Some(ProviderProblem::SignedOut),
        "{error}"
    );
    assert!(
        gone_within(&dir.path().join("claude.pid"), Duration::from_secs(8)).await,
        "retired"
    );
}

/// The pill.dev gateway refusing its own token with `x-should-retry: false`
/// (`no_token`, `unknown_token`, `thread_ended`): Claude Code 2.1.319 makes
/// one request, no `api_retry`, and fails at once with a synthetic
/// `authentication_failed` message in the gateway's words. The turn ends
/// errored at once with those words alone: no "sign in to Claude again" in
/// front and no "Log in" offered. `turn_closed`, should the CLI give up on
/// it, reads the same.
#[tokio::test]
async fn a_gateway_token_401_the_cli_does_not_retry_fails_at_once_in_the_gateways_words() {
    for (code, words) in [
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
    ] {
        let (events, _dir, took) = run(&format!("gateway-401-fail:{code}")).await;
        assert!(took < Duration::from_secs(5), "{code}: took {took:?}");
        let (status, _error) = the_done(&events);
        assert_eq!(status, DoneStatus::Errored, "{code}: {events:?}");
        let shown = errors(&events);
        assert_eq!(
            shown,
            vec![format!("Failed to authenticate. API Error: 401 {words}")],
            "{code}: {events:?}"
        );
        assert!(!shown[0].contains("sign in to Claude again"), "{code}");
        assert_eq!(provider_problem(&shown[0]), None, "{code}");
        assert!(text(&events).is_empty(), "{code}: {events:?}");
    }
}

/// When the CLI gives up on the gateway's 401 itself, the gateway's own
/// words reach the turn's error, so the hub and the person can tell a
/// gateway refusal from Anthropic's.
#[tokio::test]
async fn a_gateway_401_the_cli_gives_up_on_keeps_the_gateways_words() {
    let (events, _dir, _) = run("gateway-401-result").await;
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let said = format!(
        "{} {}",
        errors(&events).join(" "),
        error.clone().unwrap_or_default()
    );
    assert!(
        said.contains("pill.dev gateway") || said.contains("unknown_token"),
        "the gateway's words are kept: {said}"
    );
}

/// Runs one scenario as a chat routed through the pill.dev gateway with its
/// own token (`pill/harnesses/claude-code.json`).
async fn run_through_gateway(scenario: &str) -> (Vec<AgentEvent>, tempfile::TempDir, Duration) {
    let dir = tempfile::tempdir().unwrap();
    let (controls, _steer, _token) = controls();
    let mut req = request(&format!("scenario:{scenario}"), dir.path());
    req.env
        .insert("ANTHROPIC_BASE_URL".into(), "http://127.0.0.1:9/gw".into());
    req.env
        .insert("ANTHROPIC_AUTH_TOKEN".into(), "pill-thread-token".into());
    let started = Instant::now();
    let stream = harness().run(req, controls).await.expect("run starts");
    let events = tokio::time::timeout(
        Duration::from_secs(15),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("the run ends in time");
    (events, dir, started.elapsed())
}

/// B121: a gateway chat's wake racing its turn's opening sees a few 401s
/// the CLI retries (`turn_closed`); past the two a Claude sign-in gets, the
/// call goes through and the turn completes, the process kept.
#[tokio::test]
async fn a_gateway_chat_rides_out_three_retried_401s() {
    let (events, _dir, _) = run_through_gateway("gw-token-401x3-ok").await;
    assert_eq!(the_done(&events).0, DoneStatus::Completed, "{events:?}");
    assert_eq!(text(&events), "admitted");
}

/// B121: a gateway chat's token refused at four retries in a row ends the
/// turn fast in the gateway's words — no "Log in" offered — still a 401 to
/// the hub, and the process is retired.
#[tokio::test]
async fn a_gateway_chats_fourth_retried_401_fails_in_the_gateways_words() {
    let (events, dir, took) = run_through_gateway("gw-token-401x4").await;
    assert!(took < Duration::from_secs(8), "failed fast: {took:?}");
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    let error = error.expect("the turn says why");
    assert!(
        error.starts_with("HTTP 401 — pill.dev gateway: the token was refused"),
        "{error}"
    );
    assert_eq!(provider_problem(&error), None, "{error}");
    // The hub's `signin_refused` reads the status only in the first
    // sentence (pill/crates/hub/src/runner/retry.rs, its `STATUS` words).
    let first = error.split(['\n', '.']).next().unwrap_or("");
    assert!(first.to_lowercase().contains("http 401"), "{error}");
    assert!(
        gone_within(&dir.path().join("claude.pid"), Duration::from_secs(8)).await,
        "retired"
    );
}

/// A single 401 the CLI renews through completes as usual.
#[tokio::test]
async fn one_401_the_cli_renews_through_completes() {
    let (events, _dir, _) = run("upstream-401-once").await;
    assert_eq!(the_done(&events).0, DoneStatus::Completed, "{events:?}");
    assert_eq!(text(&events), "renewed");
}

/// A 502 empty completion the CLI retries through: the answer that follows
/// is the turn's, whole, with no trace of the empty one (no context
/// poisoning: no empty assistant text, no error).
#[tokio::test]
async fn a_retried_502_empty_completion_never_poisons_the_answer() {
    let (events, _dir, _) = run("empty-502-retried").await;
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(text(&events), "real answer");
    assert!(errors(&events).is_empty(), "{events:?}");
}

/// The reply's parts as the doc folds the run's events: `(kind, text or id)`.
fn reply(events: &[AgentEvent]) -> Vec<(&'static str, String)> {
    let mut parts = Vec::new();
    for event in events {
        zeron_doc::fold_event_into_parts(&mut parts, event);
    }
    parts
        .into_iter()
        .filter_map(|p| match p {
            zeron_doc::MessagePart::Text { text, .. } => Some(("text", text)),
            zeron_doc::MessagePart::Reasoning { text, .. } => Some(("reasoning", text)),
            zeron_doc::MessagePart::Tool { id, .. } => Some(("tool", id)),
            zeron_doc::MessagePart::Error { message, .. } => Some(("error", message)),
            _ => None,
        })
        .collect()
}

/// WS3 P1: a stream cut mid-reply, which the CLI retries (`api_retry`) and
/// streams again whole. The reply is the retried answer alone, never
/// `PARTIAL-TRUNC1241`: the abandoned attempt's thinking and text go.
#[tokio::test]
async fn a_cut_stream_the_cli_retries_leaves_only_the_retried_answer() {
    let (events, _dir, _) = run("partial-trunc-retried").await;
    assert_eq!(
        the_done(&events),
        (DoneStatus::Completed, None),
        "{events:?}"
    );
    assert!(events.contains(&AgentEvent::AttemptReset), "{events:?}");
    assert_eq!(reply(&events), vec![("text", "1241".to_owned())]);
    assert!(errors(&events).is_empty(), "{events:?}");
}

/// The same cut after a finished step: the retry re-sends only the request
/// after the tool result, so the step's words, call and result stay.
#[tokio::test]
async fn a_cut_stream_the_cli_retries_keeps_the_finished_step() {
    let (events, _dir, _) = run("partial-trunc-after-tool").await;
    assert_eq!(the_done(&events).0, DoneStatus::Completed, "{events:?}");
    assert_eq!(
        reply(&events),
        vec![
            ("text", "Checking files...".to_owned()),
            ("tool", "toolu_read".to_owned()),
            ("text", "1241".to_owned()),
        ]
    );
}

/// The CLI giving up on 502 empty completions: Errored, with words, never
/// a blank (invisible) error and never Completed with nothing.
#[tokio::test]
async fn a_502_empty_completion_given_up_on_fails_with_words() {
    let (events, _dir, _) = run("empty-502-giveup").await;
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert!(
        error.as_deref().is_some_and(|e| !e.trim().is_empty()),
        "{events:?}"
    );
    assert!(text(&events).is_empty(), "{events:?}");
}

/// 600 KiB of text in one frame, then emoji, ANSI escapes, an unmatched
/// quote, NUL and a control char, then bytes that are not UTF-8, then a line
/// that is not JSON at all: every byte of the first two arrives, the bad
/// bytes become U+FFFD in their own frame only, and the turn completes.
#[tokio::test]
async fn large_and_binary_unsafe_stdout_keeps_the_framing_whole() {
    let (events, _dir, _) = run("large-stdout").await;
    let (status, _) = the_done(&events);
    assert_eq!(status, DoneStatus::Completed, "{:?}", events.last());
    let all = text(&events);
    assert_eq!(
        all.bytes().filter(|b| *b == b'x').count(),
        614_400,
        "every x arrived"
    );
    assert!(
        all.contains("\u{1f9ea} \u{1b}[31mred\u{1b}[0m \"unmatched \u{0} \u{7}|"),
        "specials kept"
    );
    assert!(
        all.contains("bad:\u{fffd}\u{fffd}:end"),
        "bad bytes replaced, frame kept"
    );
}

/// The CLI killed in the middle of a turn: the turn ends Errored with words
/// (never Completed, never hung waiting for a result that cannot come), and
/// what it had streamed is kept.
#[tokio::test]
async fn a_cli_killed_mid_turn_ends_the_turn_errored() {
    let (events, _dir, took) = run("crash-mid-turn").await;
    assert!(took < Duration::from_secs(10), "took {took:?}");
    let (status, error) = the_done(&events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert!(
        error.as_deref().is_some_and(|e| !e.trim().is_empty()),
        "{events:?}"
    );
    assert_eq!(text(&events), "partial ");
}

/// After a crash, the next run on the same harness, in the same folder,
/// completes: nothing of the killed process (its pid file, its folder, the
/// harness's own state) is left to wedge it.
#[tokio::test]
async fn the_next_run_on_the_same_harness_and_folder_after_a_crash_completes() {
    let dir = tempfile::tempdir().unwrap();
    let claude = harness();
    let (crashed, _) = run_in(&claude, "crash-mid-turn", dir.path()).await;
    assert_eq!(the_done(&crashed).0, DoneStatus::Errored, "{crashed:?}");
    let crashed_pid = std::fs::read_to_string(dir.path().join("claude.pid")).unwrap();
    let (events, _) = run_in(&claude, "plain", dir.path()).await;
    assert_eq!(the_done(&events).0, DoneStatus::Completed, "{events:?}");
    assert_eq!(text(&events), "All done.");
    let next_pid = std::fs::read_to_string(dir.path().join("claude.pid")).unwrap();
    assert_ne!(crashed_pid, next_pid, "a fresh process ran the next turn");
}
