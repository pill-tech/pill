//! B96: agy_acp_server streams a model-API refusal (`400 INVALID_ARGUMENT`,
//! `Request contains an invalid argument.`) as ordinary reply text and ends
//! the turn `end_turn`. The ACP harness must end that turn Errored, with the
//! refusal in its error so the hub's transient-resume retries it, and retire
//! the process that refused it. A reply that only quotes or explains the
//! error, a refusal no retry changes, and any other agent saying the same
//! words must stay a completed turn on a warm process.
//!
//! B96 follow-up 4: agy streams any other execution error it gives up on
//! (`Agent execution error: could not find doneCh for checkpoint`) the
//! same way; a turn whose whole reply is that one line, with no tool call,
//! fails and retires the process too.
//!
//! B96 follow-up 6: the same for Google's passing `404 NOT_FOUND`, which
//! agy streams as `Requested entity was not found.`, on its own or after
//! tool calls. Prose about it, one naming a permanent cause, and another
//! agent saying it stay a completed turn on a warm process.
//!
//! B96 follow-up 9: the same for Google's refusal of a file or image part
//! it could not decode, which agy streams as `The provided file is
//! malformed or corrupted and could not be decoded.`, on its own or after a
//! tool call. Prose about it and another agent saying it stay completed.
//! Google's other wording of it, `Unable to process input: the file or
//! media data is empty, corrupted, or malformed.`, reads the same: alone,
//! after agy's own `read_file`, in pieces behind its warning sign, and on
//! its own last line below prose.
//!
//! B97: the same for agy's words for an MCP server that failed to start for
//! a passing reason (`The MCP server '<name>' failed to initialize: … EOF`,
//! `… connection reset by peer`). One that is not there or refuses the
//! sign-in fails the turn in words the hub never runs again; prose around
//! the words stays a completed turn.
//!
//! Swallowed-error follow-up: agy's `⚠ request failed (code 503): …`, its
//! MCP `context canceled`, and a bare refusal on its own last line below
//! the agent's prose fail the turn the same way.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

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

const REFUSED: &str = "Request contains an invalid argument.";

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-agy-refusal.sh");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn antigravity() -> AcpHarness {
    AcpHarness::antigravity().with_executable(fixture_path())
}

fn grok() -> AcpHarness {
    AcpHarness::grok().with_executable(fixture_path())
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

/// A run and the test's ends of its controls (held, so the run stays up
/// for the next message).
struct Run {
    stream: Events,
    steer: mpsc::Sender<SteerMessage>,
    _interrupt: CancellationToken,
    turn: TurnControl,
    pidfile: PathBuf,
    _dir: tempfile::TempDir,
}

async fn start(harness: AcpHarness, scenario: &str) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("agent.pid");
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
    let prompt = format!("scenario:{scenario} pidfile:{}", pidfile.display());
    let stream = harness
        .run(request(&prompt, dir.path()), controls)
        .await
        .expect("run starts");
    Run {
        stream,
        steer: steer_tx,
        _interrupt: interrupt,
        turn,
        pidfile,
        _dir: dir,
    }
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

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>, Option<String>) {
    match events.last() {
        Some(AgentEvent::Done {
            status,
            error,
            session_id,
            ..
        }) => (*status, error.clone(), session_id.clone()),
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

fn text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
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
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The turn failed on agy's refusal: one visible error, an Errored Done
/// carrying `refusal` in words the hub retries and the engine counts, and
/// the session kept for that retry.
fn assert_refused(events: &[AgentEvent], refusal: &str) {
    let expected = format!("Antigravity ended the turn on a provider error: {refusal}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(zeron_proto::is_invalid_argument_error(&expected));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

/// agy's words for an MCP server whose transport cut out as it started,
/// as the fixture streams them, ending `cause`.
fn mcp_failed(cause: &str) -> String {
    format!(
        "The MCP server 'acme-logs' failed to initialize: calling \"initialize\": sending \"initialize\": rejected by transport: Post \"http://127.0.0.1:40999/mcp/acme-logs\": {cause}. Fix the MCP server, or remove it from your configuration and start a new session, to continue."
    )
}

/// The turn failed on an MCP server that failed to start (B97), as
/// [`assert_refused`] reads a refusal: in words the hub retries and the
/// engine counts toward retiring the session.
fn assert_mcp_refused(events: &[AgentEvent], said: &str) {
    assert_mcp_failed(events, said, true);
}

/// The turn failed on an MCP server that failed to start, for a passing
/// cause or not (`transient`), in words naming the server for the engine
/// ([`zeron_proto::mcp_init_failure_in_error`]); never an invalid argument.
fn assert_mcp_failed(events: &[AgentEvent], said: &str, transient: bool) {
    let expected = format!("Antigravity ended the turn on a provider error: {said}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert_eq!(zeron_proto::is_transient_mcp_init_error(&expected), transient, "{expected}");
    let failure = zeron_proto::mcp_init_failure_in_error(&expected).expect("names its server");
    assert_eq!(failure.transient, transient);
    assert!(!zeron_proto::is_invalid_argument_error(&expected));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

/// The stream ends with nothing after its Done, and the process is gone.
async fn assert_retired(run: Run) {
    let rest = tokio::time::timeout(Duration::from_secs(10), run.stream.collect::<Vec<_>>())
        .await
        .expect("the stream closes once the process is retired");
    assert!(rest.is_empty(), "nothing after the Done: {rest:?}");
    let pid = pid(&run.pidfile);
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while alive(pid) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        !alive(pid),
        "the refusing agent process ({pid}) was retired"
    );
}

/// The turn completed as an ordinary reply, and the process stays up for
/// the next message.
async fn assert_completed_and_warm(run: &mut Run, events: &[AgentEvent]) {
    assert_ended_and_warm(run, events, DoneStatus::Completed).await;
}

/// The turn ended `status` with no error, and the process stays up for the
/// next message.
async fn assert_ended_and_warm(run: &mut Run, events: &[AgentEvent], status: DoneStatus) {
    assert!(errors(events).is_empty(), "{events:?}");
    let (ended, error, session_id) = done(events);
    assert_eq!(ended, status, "{events:?}");
    assert_eq!(error, None);
    assert_eq!(session_id.as_deref(), Some("agy-1"));
    let next = tokio::time::timeout(Duration::from_millis(400), run.stream.next()).await;
    assert!(next.is_err(), "the run stays open between turns: {next:?}");
    assert!(alive(pid(&run.pidfile)), "the agent process stays warm");
}

#[tokio::test]
async fn a_refusal_streamed_as_the_whole_reply_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "refusal").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), REFUSED, "the reply text still shows as sent");
    assert_refused(&events, REFUSED);
    assert_retired(run).await;
}

#[tokio::test]
async fn a_refusal_after_tool_calls_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "tool-then-refusal").await;
    let events = until_done(&mut run.stream).await;
    // Prose before the tools, and the tool agy closes after the chunk, never
    // hide the refusal that ended the turn.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "b2")),
        "{events:?}"
    );
    assert_refused(
        &events,
        "Agent execution error: rpc error: code = InvalidArgument desc = Request contains an invalid argument.",
    );
    assert_retired(run).await;
}

#[tokio::test]
async fn prose_about_the_error_stays_a_completed_reply() {
    for scenario in ["prose", "quoted", "prefixed"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(
            text(&events).contains("Request contains an invalid argument"),
            "{scenario}"
        );
        assert_completed_and_warm(&mut run, &events).await;
    }
}

/// The turn failed on agy's bare execution error `said`: one visible error,
/// an Errored Done carrying it in words the hub runs again, and the session
/// kept for that retry.
fn assert_execution_failed(events: &[AgentEvent], said: &str) {
    let expected = zeron_proto::agent_execution_error("Antigravity", said);
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(zeron_proto::is_agent_execution_error(&expected));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

/// A refusal of the payload itself is agy's bare execution error too (B96
/// follow-up 4): the turn fails loudly and the process is retired, though
/// the error poisons no session (its words are permanent).
#[tokio::test]
async fn a_malformed_payload_refusal_fails_the_turn_but_poisons_nothing() {
    let said = "Agent execution error: Invalid JSON payload received. Unknown name \"mode\": Request contains an invalid argument.";
    let mut run = start(antigravity(), "payload").await;
    let events = until_done(&mut run.stream).await;
    assert_execution_failed(&events, said);
    let (_, error, _) = done(&events);
    let error = error.unwrap();
    assert!(!zeron_proto::is_invalid_argument_error(&error));
    assert!(!zeron_proto::is_poisoned_session_error(&error));
    assert_retired(run).await;
}

const DONE_CH: &str = "Agent execution error: could not find doneCh for checkpoint";

/// B96 follow-up 4: the incident's turn, agy's execution error as the
/// whole reply of a turn that ran no tool, fails and retires the process.
#[tokio::test]
async fn an_execution_error_streamed_as_the_whole_reply_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "done-ch").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), DONE_CH, "the reply text still shows as sent");
    assert_execution_failed(&events, DONE_CH);
    let (_, error, _) = done(&events);
    assert!(zeron_proto::is_poisoned_session_error(&error.unwrap()));
    assert_retired(run).await;
}

/// The same line after a tool call, or opening a reply that goes on to
/// explain it, stays an answer on a warm process; and another agent saying
/// it is never read as agy's.
#[tokio::test]
async fn an_execution_error_line_in_a_working_or_explaining_reply_completes() {
    for scenario in ["tool-then-done-ch", "explains-done-ch"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains(DONE_CH), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
    let mut run = start(grok(), "done-ch").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), DONE_CH);
    assert_completed_and_warm(&mut run, &events).await;
}

/// One process, two turns: the first runs a tool and then says the line
/// (an answer, the process kept warm); the second says the line alone and
/// fails, retiring the same process. The first turn's tool call never
/// carries over to mask the second's bare error.
#[tokio::test]
async fn a_tool_in_one_turn_never_hides_the_next_turns_execution_error() {
    let mut run = start(antigravity(), "tool-then-done-ch").await;
    let first = until_done(&mut run.stream).await;
    assert!(
        first.iter().any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "c1")),
        "{first:?}"
    );
    assert!(text(&first).contains(DONE_CH));
    assert_completed_and_warm(&mut run, &first).await;
    let pid_before = pid(&run.pidfile);

    run.steer
        .send(SteerMessage::text("scenario:done-ch"))
        .await
        .unwrap();
    let second = until_done(&mut run.stream).await;
    assert!(
        !second.iter().any(|e| matches!(e, AgentEvent::ToolCall { .. } | AgentEvent::ToolResult { .. })),
        "{second:?}"
    );
    assert_execution_failed(&second, DONE_CH);
    assert_eq!(pid(&run.pidfile), pid_before, "the same process ran both turns");
    assert_retired(run).await;
}

#[tokio::test]
async fn another_agent_saying_the_same_words_completes() {
    let mut run = start(grok(), "refusal").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), REFUSED);
    assert_completed_and_warm(&mut run, &events).await;
}

#[tokio::test]
async fn each_turn_is_read_on_its_own() {
    // An answer, then prose about the error: both complete on the one warm
    // process; then a turn whose reply is the refusal alone fails and
    // retires it, whatever the turns before it said.
    let mut run = start(antigravity(), "ok").await;
    let first = until_done(&mut run.stream).await;
    assert_eq!(text(&first), "All done.");
    assert_completed_and_warm(&mut run, &first).await;
    let pid_before = pid(&run.pidfile);

    run.steer
        .send(SteerMessage::text("scenario:prefixed"))
        .await
        .unwrap();
    let second = until_done(&mut run.stream).await;
    assert_completed_and_warm(&mut run, &second).await;

    run.steer
        .send(SteerMessage::text("scenario:refusal"))
        .await
        .unwrap();
    let third = until_done(&mut run.stream).await;
    assert_refused(&third, REFUSED);
    assert_eq!(
        pid(&run.pidfile),
        pid_before,
        "the same process ran all three"
    );
    assert_retired(run).await;
}

/// bugs #9139 / waves/active #9454 (Review 1 P1-1): a message to a warm
/// agy process is a steer whose `Steered` boundary waits for its reply's
/// first chunk. That chunk is read as the steer's reply, not the turn
/// before it: a refusal or an execution error that is the steer's whole
/// reply still fails the turn and retires the process.
#[tokio::test]
async fn a_steers_bare_refusal_or_execution_error_still_fails_the_turn() {
    for (scenario, said) in [("refusal", REFUSED), ("done-ch", DONE_CH)] {
        let mut run = start(antigravity(), "ok").await;
        let first = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &first).await;
        run.steer
            .send(SteerMessage::text(format!("scenario:{scenario}")))
            .await
            .unwrap();
        let second = until_done(&mut run.stream).await;
        let steered = second
            .iter()
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .unwrap_or_else(|| panic!("{scenario}: the steer is confirmed: {second:?}"));
        let reply = second
            .iter()
            .position(|e| matches!(e, AgentEvent::TextDelta { .. }))
            .unwrap_or_else(|| panic!("{scenario}: {second:?}"));
        assert!(steered < reply, "{scenario}: boundary first: {second:?}");
        assert_eq!(text(&second), said, "{scenario}");
        if scenario == "refusal" {
            assert_refused(&second, said);
        } else {
            assert_execution_failed(&second, said);
        }
        assert_retired(run).await;
    }
}

/// The refusal, its `end_turn` and the process's exit land together: the
/// prompt's response races the end of stdout, so the turn may close in the
/// turn arm or in the EOF-race arm (tokio's select picks among ready
/// branches at random). Either way it fails on the refusal. Run several
/// times so both arms are taken.
#[tokio::test]
async fn a_refusal_whose_process_exits_with_it_still_fails_the_turn() {
    for _ in 0..8 {
        let mut run = start(antigravity(), "refusal-exit").await;
        let events = until_done(&mut run.stream).await;
        assert_eq!(text(&events), REFUSED);
        assert_refused(&events, REFUSED);
        assert_retired(run).await;
    }
}

/// A Stop that lands while a refusal turn is still open owns the turn's
/// end: it ends stopped, never as a refusal, and the process stays up.
#[tokio::test]
async fn a_stop_during_a_refusal_ends_the_turn_stopped() {
    let mut run = start(antigravity(), "refusal-await-stop").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match run.stream.next().await.map(|e| e.expect("stream event")) {
                Some(AgentEvent::TextDelta { text }) if text.contains("invalid argument") => break,
                Some(_) => {}
                None => panic!("the stream ended before the refusal"),
            }
        }
    })
    .await
    .expect("the refusal streams");
    run.turn.stop_turn();
    let events = until_done(&mut run.stream).await;
    assert_ended_and_warm(&mut run, &events, DoneStatus::Interrupted).await;
}

// ── B97: an MCP server that failed to start, streamed as the reply ────────

#[tokio::test]
async fn an_mcp_server_cut_off_at_start_fails_the_turn_and_retires_the_process() {
    for (scenario, cause) in [
        ("mcp-eof", "EOF"),
        (
            "mcp-reset",
            "read tcp 127.0.0.1:52114->127.0.0.1:40999: read: connection reset by peer",
        ),
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        let said = mcp_failed(cause);
        assert_eq!(text(&events), "", "agy's words never reach the transcript");
        assert_mcp_refused(&events, &said);
        assert_retired(run).await;
    }
}

#[tokio::test]
async fn an_mcp_server_cut_off_after_tool_calls_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "tool-then-mcp-eof").await;
    let events = until_done(&mut run.stream).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "b1")),
        "{events:?}"
    );
    assert_mcp_refused(&events, &mcp_failed("EOF"));
    assert_eq!(text(&events), "Let me read the logs first.", "only the agent's own words show");
    assert_retired(run).await;
}

/// The MCP failure, its `end_turn` and the process's exit land together:
/// either arm that closes the turn fails it.
#[tokio::test]
async fn an_mcp_failure_whose_process_exits_with_it_still_fails_the_turn() {
    for _ in 0..8 {
        let mut run = start(antigravity(), "mcp-eof-exit").await;
        let events = until_done(&mut run.stream).await;
        assert_mcp_refused(&events, &mcp_failed("EOF"));
        assert_retired(run).await;
    }
}

/// An MCP server that refuses the sign-in, is not there, or that agy
/// refuses to start fails the turn too (never a completed reply), in words
/// that name the server and are no passing cause: the engine leaves an
/// optional one out and runs the turn again, and the hub never runs it
/// again as it is. agy's words never reach the transcript, split or whole.
#[tokio::test]
async fn a_permanent_mcp_failure_fails_the_turn_unshown() {
    for (scenario, said) in [
        ("mcp-unauthorized", mcp_failed("401 Unauthorized")),
        (
            "mcp-missing",
            "The MCP server 'acme-logs' failed to initialize: exec: \"acme-mcp\": executable file not found in $PATH. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".to_owned(),
        ),
        (
            "mcp-refused-split",
            "The MCP server 'me-rowan-dia' failed to initialize: refused: runs other programs or code. Fix the MCP server, or remove it from your configuration and start a new session, to continue.".to_owned(),
        ),
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert_eq!(text(&events), "", "{scenario}");
        assert_mcp_failed(&events, &said, false);
        assert_retired(run).await;
    }
}

/// redpill.25 verbatim: the SDK's bare `MCP load failed for <name>: …`, no
/// wrapper, slipped through as a completed reply. It fails the turn, names
/// its server, and is a passing cause (its session ended before it answered).
#[tokio::test]
async fn agys_bare_mcp_load_failure_fails_the_turn_unshown() {
    let mut run = start(antigravity(), "mcp-load-bare").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), "");
    let said = "MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered";
    assert_mcp_failed(&events, said, true);
    let error = done(&events).1.unwrap_or_default();
    assert_eq!(
        zeron_proto::mcp_init_failure_in_error(&error).map(|f| f.server).as_deref(),
        Some("me-rowan-flighty")
    );
    assert_retired(run).await;
}

/// agy's warning sign glued to its MCP words (`⚠The MCP server …`,
/// `⚠️MCP load failed for …`), the sign streamed on its own first, or glued
/// in one chunk: the turn fails unshown, no `TextDelta` released, and its
/// `Done.error` names the server
/// ([`zeron_proto::mcp_init_failure_in_error`]), so the engine's
/// optional-server skip sees it.
#[tokio::test]
async fn an_unspaced_signed_mcp_failure_fails_the_turn_unshown() {
    for (scenario, said, server) in [
        ("mcp-unspaced-sign", format!("\u{26a0}{}", mcp_failed("EOF")), "acme-logs"),
        (
            "mcp-load-unspaced-sign",
            "\u{26a0}\u{fe0f}MCP load failed for me-rowan-flighty: calling \"initialize\": this MCP server's session ended before it answered".to_owned(),
            "me-rowan-flighty",
        ),
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(
            !events.iter().any(|event| matches!(event, AgentEvent::TextDelta { .. })),
            "{scenario}: {events:?}"
        );
        assert_mcp_failed(&events, &said, true);
        let error = done(&events).1.unwrap_or_default();
        assert_eq!(
            zeron_proto::mcp_init_failure_in_error(&error).map(|f| f.server).as_deref(),
            Some(server),
            "{scenario}"
        );
        assert_retired(run).await;
    }
}

/// redpill.26 verbatim (#25814): Go's `context canceled` as agy fetched an
/// optional server's tools fails the turn unshown, a passing cause naming
/// `better-stack`, so the engine keeps it for one more try, then leaves it out.
#[tokio::test]
async fn agys_context_canceled_mcp_failure_fails_the_turn_as_a_passing_one() {
    let mut run = start(antigravity(), "mcp-context-canceled").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), "");
    let said = "The MCP server 'better-stack' failed to initialize: failed to get tools: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
    assert_mcp_failed(&events, said, true);
    let error = done(&events).1.unwrap_or_default();
    assert_eq!(
        zeron_proto::mcp_init_failure_in_error(&error).map(|f| f.server).as_deref(),
        Some("better-stack")
    );
    assert_retired(run).await;
}

/// #25324 Step 4 (P2-4): a Google sign-in link in agy's MCP words reaches
/// neither the turn's `Error` nor its `Done.error` with its query or
/// fragment (its one-time token); the turn still fails naming its server.
#[tokio::test]
async fn an_mcp_failure_never_carries_a_sign_in_token_into_the_error() {
    let mut run = start(antigravity(), "mcp-google-link").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), "");
    let error = done(&events).1.expect("the turn fails on it");
    assert_eq!(done(&events).0, DoneStatus::Errored, "{events:?}");
    assert_eq!(errors(&events), vec![error.clone()], "{events:?}");
    assert!(!error.contains("plt=") && !error.contains("SECRET") && !error.contains("#frag"), "{error}");
    assert!(error.contains("https://accounts.google.com/ServiceLogin"), "{error}");
    assert_eq!(
        zeron_proto::mcp_init_failure_in_error(&error).map(|f| f.server).as_deref(),
        Some("acme-logs")
    );
    assert_retired(run).await;
}

/// #25324 Step 4 (M1): agy's bare MCP words after the agent's own and a
/// thought are one run of reply text with them, no failure: the line the
/// gate held goes out, never dropped unread, and the turn completes.
#[tokio::test]
async fn mcp_words_after_a_thought_are_never_dropped() {
    let mut run = start(antigravity(), "mcp-after-thought").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), "Checking.MCP load failed for docs: read: EOF", "{events:?}");
    assert_completed_and_warm(&mut run, &events).await;
}

/// Prose around agy's words, or agy's words with the agent going on after
/// them on the next line, is the agent's own answer: shown whole, completed.
#[tokio::test]
async fn prose_about_an_mcp_failure_stays_a_completed_reply() {
    for (scenario, shown) in [
        ("mcp-prose", None),
        ("mcp-line-prose", Some("MCP load failed for docs: EOF\nso I restarted it and carried on.")),
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        let text = text(&events);
        match shown {
            Some(shown) => assert_eq!(text, shown, "{scenario}"),
            None => assert!(text.contains("failed to initialize"), "{scenario}: {text:?}"),
        }
        assert_completed_and_warm(&mut run, &events).await;
    }
}

/// agy's words for an MCP server whose `initialize` call's context was cut
/// (`context canceled`): a passing failure, unshown, run again on a fresh
/// process.
#[tokio::test]
async fn an_mcp_server_whose_initialize_was_cut_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "mcp-canceled").await;
    let events = until_done(&mut run.stream).await;
    let said = "The MCP server 'acme-logs' failed to initialize: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";
    assert_eq!(text(&events), "");
    assert_mcp_refused(&events, said);
    assert_retired(run).await;
}

/// agy's request failure as the fixture streams it.
const REQFAIL: &str = "\u{26a0} request failed (code 503): {\"error\":{\"message\":\"every target failed; last error: rate_limit_error\",\"type\":\"overloaded_error\"}}";

/// The turn failed on agy's request failure: one visible error, an Errored
/// Done that keeps its status (a limit the hub waits out), no poisoned
/// session.
fn assert_request_failed(events: &[AgentEvent]) {
    let expected = format!("Antigravity ended the turn on a provider error: {REQFAIL}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(!zeron_proto::is_poisoned_session_error(&expected));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

#[tokio::test]
async fn a_request_failure_as_the_reply_or_below_prose_fails_the_turn_and_retires_the_process() {
    for scenario in ["reqfail", "prose-reqfail"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains(REQFAIL), "{scenario}: the reply text still shows as sent");
        assert_request_failed(&events);
        assert_retired(run).await;
    }
}

/// agy's bare refusal on its own last line below the agent's prose.
#[tokio::test]
async fn a_refusal_on_its_own_line_below_prose_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "prose-then-refusal").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), format!("I updated the config.\n{REFUSED}"));
    assert_refused(&events, REFUSED);
    assert_retired(run).await;
}

/// A request failure quoted in a code fence, with prose after it, is the
/// agent's answer; and another agent saying agy's words is never agy.
#[tokio::test]
async fn a_quoted_request_failure_or_another_agents_stays_a_completed_reply() {
    let mut run = start(antigravity(), "prose-quotes-reqfail").await;
    let events = until_done(&mut run.stream).await;
    assert!(text(&events).contains(REQFAIL));
    assert_completed_and_warm(&mut run, &events).await;
    for scenario in ["reqfail", "prose-reqfail", "prose-then-refusal", "mcp-canceled"] {
        let mut run = start(grok(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert_completed_and_warm(&mut run, &events).await;
    }
}

#[tokio::test]
async fn another_agent_saying_agys_mcp_words_completes() {
    let mut run = start(grok(), "mcp-eof").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), mcp_failed("EOF"));
    assert_completed_and_warm(&mut run, &events).await;
}

// ── B96 follow-up 6: Google's passing 404, streamed as the reply ─────────

const ENTITY: &str = "Requested entity was not found.";

/// The turn failed on Google's passing `404 NOT_FOUND`, as
/// [`assert_refused`] reads a refusal: one visible error, an Errored Done
/// in words the hub runs again and the engine counts toward retiring the
/// Antigravity session, and the session kept for that retry.
fn assert_entity_refused(events: &[AgentEvent]) {
    let expected = format!("Antigravity ended the turn on a provider error: {ENTITY}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(zeron_proto::is_entity_not_found_error(&expected));
    assert!(zeron_proto::is_poisoned_session_error(&expected));
    assert!(!zeron_proto::is_invalid_argument_error(&expected));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

#[tokio::test]
async fn an_entity_not_found_streamed_as_the_whole_reply_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "entity").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), ENTITY, "the reply text still shows as sent");
    assert_entity_refused(&events);
    assert_retired(run).await;
}

/// The incident's shape: the 404 right after a tool call and its result.
#[tokio::test]
async fn an_entity_not_found_after_a_tool_call_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "tool-then-entity").await;
    let events = until_done(&mut run.stream).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "e1")),
        "{events:?}"
    );
    assert_entity_refused(&events);
    assert_retired(run).await;
}

/// Prose quoting or explaining it, and a 404 naming a permanent cause, are
/// the agent's answer: completed, on a warm process.
#[tokio::test]
async fn prose_about_an_entity_not_found_or_a_permanent_one_stays_a_completed_reply() {
    for scenario in ["entity-prose", "entity-quoted", "entity-permanent"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(
            text(&events).contains("Requested entity was not found"),
            "{scenario}"
        );
        assert_completed_and_warm(&mut run, &events).await;
    }
}

/// Another agent saying the same words, alone or after a tool call, is
/// never read as agy's.
#[tokio::test]
async fn another_agent_saying_entity_not_found_completes() {
    for scenario in ["entity", "tool-then-entity"] {
        let mut run = start(grok(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).ends_with(ENTITY), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}

// ── B96 follow-up 9: Google's file-decode 400, streamed as the reply ─────

const FILE_DECODE: &str = "The provided file is malformed or corrupted and could not be decoded.";

/// The turn failed on Google's refusal of a file it could not decode, as
/// [`assert_entity_refused`] reads a 404: one visible error, an Errored
/// Done in words that retire Antigravity's session on the first strike,
/// and the session kept for the engine to retire.
fn assert_file_decode_refused(events: &[AgentEvent]) {
    let expected = format!("Antigravity ended the turn on a provider error: {FILE_DECODE}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(zeron_proto::is_file_decode_error(&expected));
    assert!(zeron_proto::is_first_strike_poisoned_error(
        zeron_proto::HarnessId::Antigravity,
        &expected
    ));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

#[tokio::test]
async fn a_file_decode_refusal_streamed_as_the_whole_reply_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "file-decode").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), FILE_DECODE, "the reply text still shows as sent");
    assert_file_decode_refused(&events);
    assert_retired(run).await;
}

/// agy opened the damaged file itself: the refusal right after a tool call
/// and its result.
#[tokio::test]
async fn a_file_decode_refusal_after_a_tool_call_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "tool-then-file-decode").await;
    let events = until_done(&mut run.stream).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "f1")),
        "{events:?}"
    );
    assert_file_decode_refused(&events);
    assert_retired(run).await;
}

/// Prose quoting it is the agent's answer, and another agent saying the
/// same words is never read as agy's: completed, on a warm process.
#[tokio::test]
async fn prose_about_a_file_decode_refusal_or_another_agent_saying_it_completes() {
    let mut run = start(antigravity(), "file-decode-prose").await;
    let events = until_done(&mut run.stream).await;
    assert!(text(&events).contains("could not be decoded"));
    assert_completed_and_warm(&mut run, &events).await;
    for scenario in ["file-decode", "tool-then-file-decode"] {
        let mut run = start(grok(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).ends_with(FILE_DECODE), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}

// ── A reply Google's content safety filters blocked ─────────────────────

const CONTENT_BLOCKED: &str = "The response was blocked by content safety filters.";

/// The whole reply or after a tool call, a blocked reply fails the turn with
/// its own code, keeps the session and retires the process.
#[tokio::test]
async fn a_blocked_reply_fails_the_turn_as_content_blocked_and_retires_the_process() {
    for scenario in ["content-blocked", "tool-then-content-blocked"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).ends_with(CONTENT_BLOCKED), "the reply text still shows as sent: {scenario}");
        let expected = format!("content_blocked: Antigravity ended the turn on a provider error: {CONTENT_BLOCKED}");
        assert_eq!(errors(&events), vec![expected.clone()], "{scenario}: {events:?}");
        assert_eq!(done(&events), (DoneStatus::Errored, Some(expected), Some("agy-1".into())), "{scenario}");
        assert_retired(run).await;
    }
}

/// Prose quoting it is an answer, and another agent saying the same words is
/// never read as agy's: completed, on a warm process.
#[tokio::test]
async fn prose_about_a_blocked_reply_or_another_agent_saying_it_completes() {
    for (harness, scenario) in [(antigravity(), "content-blocked-prose"), (grok(), "content-blocked")] {
        let mut run = start(harness, scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains(CONTENT_BLOCKED), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}

/// agy's own words for a block, two lines, with a reason and without, alone
/// and after a tool call: the same failure, agy's words whole.
#[tokio::test]
async fn a_two_line_content_block_fails_the_turn_as_content_blocked() {
    const POLICY: &str = "Please provide a response that complies with content policies, or briefly explain to the user why you cannot help with this request.";
    for (scenario, why) in [
        ("output-blocked-prompt", ": The prompt is blocked due to safety."),
        ("output-blocked", "."),
        ("tool-then-output-blocked", "."),
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        let said = format!("Agent execution error: model output error: response blocked by content safety filters{why}\n{POLICY}");
        let expected = format!("content_blocked: Antigravity ended the turn on a provider error: {said}");
        assert_eq!(errors(&events), vec![expected.clone()], "{scenario}: {events:?}");
        assert_eq!(done(&events), (DoneStatus::Errored, Some(expected), Some("agy-1".into())), "{scenario}");
        assert_retired(run).await;
    }
    for (harness, scenario) in [(antigravity(), "output-blocked-prose"), (grok(), "output-blocked")] {
        let mut run = start(harness, scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains("response blocked by content safety filters"), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}

// ── A reply stream the gateway answered with an HTTP failure ────────────

/// The live `502` (CRLF headers, said twice), alone and after a tool call,
/// or part-way through the reply's prose, fails the turn in agy's words,
/// keeps the session and retires the process; prose after it, or another
/// agent saying it, completes.
#[tokio::test]
async fn an_invalid_stream_chunk_fails_the_turn_and_retires_the_process() {
    const ANSWER: &str = "iterateResponseStream: invalid stream chunk: HTTP/1.0 502 Bad Gateway\r\nServer: BaseHTTP/0.6 Python/3.14.8\r\nDate: Thu, 24 Dec 2026 07:14:47 GMT\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: 20";
    for scenario in ["stream-502", "tool-then-stream-502", "prose-then-stream-502"] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        let expected = format!("Antigravity ended the turn on a provider error: Agent execution error: {ANSWER}: {ANSWER}");
        assert_eq!(errors(&events), vec![expected.clone()], "{scenario}: {events:?}");
        assert_eq!(done(&events), (DoneStatus::Errored, Some(expected), Some("agy-1".into())), "{scenario}");
        assert_retired(run).await;
    }
    for (harness, scenario) in [(antigravity(), "stream-502-prose"), (grok(), "stream-502"), (grok(), "prose-then-stream-502")] {
        let mut run = start(harness, scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains("502 Bad Gateway"), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}

// ── Google's other file-decode wording, streamed as the reply ───────────

const MEDIA_DECODE: &str =
    "Unable to process input: the file or media data is empty, corrupted, or malformed.";

/// The turn failed on Google's media-decode refusal `said`: one visible
/// error, an Errored Done in words that retire Antigravity's session on
/// the first strike (never another harness's), and the session kept for
/// the engine to retire.
fn assert_media_decode_refused(events: &[AgentEvent], said: &str) {
    let expected = format!("Antigravity ended the turn on a provider error: {said}");
    assert_eq!(errors(events), vec![expected.clone()], "{events:?}");
    let (status, error, session_id) = done(events);
    assert_eq!(status, DoneStatus::Errored, "{events:?}");
    assert_eq!(error.as_deref(), Some(expected.as_str()));
    assert!(zeron_proto::is_file_decode_error(&expected));
    assert!(zeron_proto::is_first_strike_poisoned_error(
        zeron_proto::HarnessId::Antigravity,
        &expected
    ));
    assert!(!zeron_proto::is_first_strike_poisoned_error(
        zeron_proto::HarnessId::Grok,
        &expected
    ));
    assert_eq!(session_id.as_deref(), Some("agy-1"));
}

#[tokio::test]
async fn a_media_decode_refusal_streamed_as_the_whole_reply_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "media-decode").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(text(&events), MEDIA_DECODE, "the reply text still shows as sent");
    assert_media_decode_refused(&events, MEDIA_DECODE);
    assert_retired(run).await;
}

/// The live incident's shape: agy's own `read_file` opened an image, then
/// Google's refusal as the turn's last words.
#[tokio::test]
async fn a_media_decode_refusal_after_read_file_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "tool-then-media-decode").await;
    let events = until_done(&mut run.stream).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "r1")),
        "{events:?}"
    );
    assert_media_decode_refused(&events, MEDIA_DECODE);
    assert_retired(run).await;
}

/// Streamed in pieces behind agy's warning sign, without its full stop.
#[tokio::test]
async fn a_chunked_warned_media_decode_refusal_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "media-decode-chunked").await;
    let events = until_done(&mut run.stream).await;
    let said = "\u{26a0}\u{fe0f} Unable to process input: the file or media data is empty, corrupted, or malformed";
    assert_eq!(text(&events), said);
    assert_media_decode_refused(&events, said);
    assert_retired(run).await;
}

/// On its own last line below the agent's prose, no tool call between.
#[tokio::test]
async fn a_media_decode_refusal_on_its_own_line_below_prose_fails_the_turn_and_retires_the_process() {
    let mut run = start(antigravity(), "prose-then-media-decode").await;
    let events = until_done(&mut run.stream).await;
    assert_eq!(
        text(&events),
        format!("I opened the screenshots to compare them.\n{MEDIA_DECODE}")
    );
    assert_media_decode_refused(&events, MEDIA_DECODE);
    assert_retired(run).await;
}

/// Prose quoting or explaining it, a code fence, one naming a permanent
/// cause or a limit, and another agent saying the same words: completed,
/// on a warm process.
#[tokio::test]
async fn prose_about_a_media_decode_refusal_or_another_agent_saying_it_completes() {
    for scenario in [
        "media-decode-prose",
        "media-decode-quoted",
        "media-decode-explained",
        "media-decode-permanent",
        "media-decode-limited",
    ] {
        let mut run = start(antigravity(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains("the file or media data is empty"), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
    for scenario in [
        "media-decode",
        "tool-then-media-decode",
        "media-decode-chunked",
        "prose-then-media-decode",
    ] {
        let mut run = start(grok(), scenario).await;
        let events = until_done(&mut run.stream).await;
        assert!(text(&events).contains("the file or media data is empty"), "{scenario}");
        assert_completed_and_warm(&mut run, &events).await;
    }
}
