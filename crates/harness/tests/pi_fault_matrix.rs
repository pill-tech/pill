//! Pi fault matrix, against the native Pi RPC fixture
//! (`tests/fixtures/pi_rpc.rs`): the provider failures Pi reported live in
//! the harness reliability sweep, each a turn that must end Errored in the
//! provider's own words, on a process that stays warm and a session the next
//! message runs in; the 15 s state-query timeout; a provider overload burst
//! Pi retries itself; 512 KiB + binary-unsafe output; and a crash.

#![cfg(all(unix, feature = "native-fixture"))]

use futures::StreamExt;
use std::path::Path;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{
    CancellationToken, Harness, HarnessError, PiHarness, RunControls, SteerMessage,
};
use zeron_proto::run_errors::{ProviderProblem, provider_problem};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

fn harness() -> PiHarness {
    PiHarness::new()
        .with_executable(env!("CARGO_BIN_EXE_harness-pi-fixture"))
        .with_agent_dir(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pi-fault-agent"))
        .with_graces(Duration::from_millis(100), Duration::from_millis(100))
}

fn request(cwd: &Path, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: cwd.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        resume: None,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env: Default::default(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

fn controls() -> (RunControls, mpsc::Sender<SteerMessage>, CancellationToken) {
    let (tx, rx) = mpsc::channel(8);
    let token = CancellationToken::new();
    (
        RunControls {
            realtime: None,
            execution_lease: None,
            steering: rx,
            interrupt: token.clone(),
            request_input: Box::new(|_| {
                let (tx, rx) = oneshot::channel();
                let _ = tx.send(vec![]);
                rx
            }),
            turn: Default::default(),
        },
        tx,
        token,
    )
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

fn pid_in(dir: &Path) -> Option<i32> {
    std::fs::read_to_string(dir.join("pi.pid"))
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// One turn per prompt, each sent once the one before it ended, on one run;
/// the events of each turn, up to its Done. The run is dropped at the end.
async fn turns(dir: &Path, prompts: &[&str]) -> Vec<Vec<AgentEvent>> {
    let (c, tx, _token) = controls();
    let mut stream = harness()
        .with_session_store(dir.join("index"))
        .run(request(dir, prompts[0]), c)
        .await
        .unwrap();
    let mut out = vec![Vec::new()];
    let mut next = 1;
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            let done = matches!(event, AgentEvent::Done { .. });
            out.last_mut().unwrap().push(event);
            if done {
                if next == prompts.len() {
                    return;
                }
                tx.send(SteerMessage::text(prompts[next])).await.unwrap();
                next += 1;
                out.push(Vec::new());
            }
        }
    })
    .await
    .expect("every turn ends in time");
    out
}

fn done(events: &[AgentEvent]) -> (DoneStatus, Option<String>) {
    match events
        .iter()
        .rev()
        .find(|e| matches!(e, AgentEvent::Done { .. }))
    {
        Some(AgentEvent::Done { status, error, .. }) => (*status, error.clone()),
        _ => panic!("no Done: {events:?}"),
    }
}

/// The provider failures Pi reported live, as `stopReason: error` with the
/// provider's words: each turn ends Errored with those words kept whole, the
/// next message runs on the same warm process and answers in full (nothing
/// of the failure poisons it), and the classification the hub and the apps
/// read off the words is the right one.
#[tokio::test]
async fn provider_failures_end_the_turn_in_their_own_words_and_the_session_runs_on() {
    for (failure, problem) in [
        (
            "pill API error (400): \"Invalid assistant tool calls\"",
            None,
        ),
        ("Response incomplete without a provider reason", None),
        // The gateway's own `unknown_token` (a token the hub had not
        // registered yet, or its negative cache; see
        // gateway/tests/fault_matrix.rs for the window) is pill.dev's token,
        // not the provider's: never a provider sign-out, so the apps never
        // offer a "Log in" that would fix nothing.
        ("pill API error (401): unknown_token", None),
        // Since B50 the closed-seat race mostly comes back as `turn_closed`:
        // the gateway's own token too, never a provider sign-out.
        ("pill API error (401): turn_closed", None),
        ("pill API error (503): no_room", None),
        (
            "pill API error (429): Usage Limit Reached",
            Some(ProviderProblem::LimitReached),
        ),
        ("pill API error (502): ", None),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let all = turns(dir.path(), &[&format!("provider-error:{failure}"), "after"]).await;
        let (status, error) = done(&all[0]);
        assert_eq!(status, DoneStatus::Errored, "{failure}: {:?}", all[0]);
        let error = error.unwrap_or_default();
        assert!(error.contains(failure.trim_end()), "{failure} -> {error}");
        assert_eq!(provider_problem(&error), problem, "{failure} -> {error}");
        assert!(
            text(&all[0]).is_empty(),
            "{failure}: no reply text: {:?}",
            all[0]
        );
        // The session runs on, whole.
        let (status, error) = done(&all[1]);
        assert_eq!(
            status,
            DoneStatus::Completed,
            "{failure}: next turn {:?}",
            all[1]
        );
        assert_eq!(error, None);
        assert_eq!(text(&all[1]), "reply:after", "{failure}: {:?}", all[1]);
    }
}

/// A gateway's context-limit 400 in Pi's own words is not a turn that ends
/// Errored: Pi's overflow backstop (P1-G, `PiHarness`'s unrecognized-overflow
/// check) reads "context limits", compacts once and sends its continue
/// nudge, and the turn completes; the next message runs on the same session.
/// Pinned here in the shape Pi reports it (`pill API error (400): "…"`),
/// beside `pi_rpc.rs`'s test of the bare words.
#[tokio::test]
async fn a_context_limit_400_compacts_once_and_the_turn_completes() {
    let failure = "pill API error (400): \"Model rejected the request or context limits\"";
    let dir = tempfile::tempdir().unwrap();
    let all = turns(dir.path(), &[&format!("provider-error:{failure}"), "after"]).await;
    // Turn 1's text is not pinned: the fixture answers the nudge as
    // `reply:<scenario>:retry`, and names a scenario only for `overflow-*`
    // prompts.
    assert_eq!(done(&all[0]), (DoneStatus::Completed, None), "{:?}", all[0]);
    let compacts = std::fs::read_to_string(dir.path().join("compacts")).unwrap();
    assert_eq!(compacts.trim(), "1", "compacted once");
    let prompts = std::fs::read_to_string(dir.path().join("prompts.log")).unwrap();
    assert!(
        prompts.contains("The conversation was compacted"),
        "the continue nudge was sent: {prompts}"
    );
    let (status, error) = done(&all[1]);
    assert_eq!(status, DoneStatus::Completed, "{:?}", all[1]);
    assert_eq!(error, None);
    assert_eq!(text(&all[1]), "reply:after", "{:?}", all[1]);
}

/// A 503 `no_room` burst Pi retries itself (three failed attempts, then a
/// good one): the turn completes with the good answer, and none of the
/// failed attempts' words reach the turn as its error.
#[tokio::test]
async fn an_overload_burst_pi_retries_itself_completes() {
    let dir = tempfile::tempdir().unwrap();
    let all = turns(dir.path(), &["burst503"]).await;
    let (status, error) = done(&all[0]);
    assert_eq!(status, DoneStatus::Completed, "{:?}", all[0]);
    assert_eq!(error, None);
    assert!(text(&all[0]).ends_with("reply:burst503"), "{:?}", all[0]);
}

/// Pi stops answering state queries: after the 15 s bound the run fails
/// with the protocol error that names it (never hangs past it), and the Pi
/// process is not left behind.
#[tokio::test]
async fn an_unanswered_state_query_fails_the_run_at_its_bound_and_reaps_pi() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _tx, _token) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "fm-state-mute"), c)
        .await
        .unwrap();
    let began = Instant::now();
    let mut said = Vec::new();
    tokio::time::timeout(Duration::from_secs(25), async {
        while let Some(event) = stream.next().await {
            match event {
                Ok(AgentEvent::Done { status, error, .. }) => {
                    said.push(format!("{status:?}: {}", error.unwrap_or_default()));
                }
                Ok(AgentEvent::Error { message }) => said.push(message),
                Ok(_) => {}
                Err(HarnessError::Protocol(message)) => said.push(message),
                Err(other) => said.push(other.to_string()),
            }
        }
    })
    .await
    .expect("the run ends at the state-query bound, not later");
    let took = began.elapsed();
    assert!(
        took >= Duration::from_secs(14),
        "ended early: {took:?} {said:?}"
    );
    assert!(
        said.iter()
            .any(|s| s.contains("Pi did not answer a state query within 15s")),
        "{said:?}"
    );
    drop(stream);
    if let Some(pid) = pid_in(dir.path()) {
        let until = Instant::now() + Duration::from_secs(5);
        while alive(pid) && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!alive(pid), "the unanswering Pi is reaped");
    }
}

/// After the state-query failure, the same session is resumed on a fresh Pi
/// and the next message answers.
#[tokio::test]
async fn the_session_resumes_on_a_fresh_pi_after_a_state_query_failure() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness().with_session_store(dir.path().join("index"));
    let (c, _tx, _token) = controls();
    let mut stream = h
        .run(request(dir.path(), "fm-state-mute"), c)
        .await
        .unwrap();
    let mut session = None;
    let _ = tokio::time::timeout(Duration::from_secs(25), async {
        while let Some(event) = stream.next().await {
            if let Ok(AgentEvent::SessionStarted { session_id, .. }) = &event {
                session = Some(session_id.clone());
            }
            if let Ok(AgentEvent::Done {
                session_id: Some(id),
                ..
            }) = &event
            {
                session = Some(id.clone());
            }
        }
    })
    .await;
    drop(stream);
    let first_pid = pid_in(dir.path());
    let session = session.expect("the first run named its session");
    let (c, _tx2, _token2) = controls();
    let mut req = request(dir.path(), "again");
    req.resume = Some(session.clone());
    let mut next = h.run(req, c).await.unwrap();
    let mut events = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(40), async {
        while let Some(event) = next.next().await {
            let done = matches!(event, Ok(AgentEvent::Done { .. }));
            events.push(event.map_err(|e| e.to_string()));
            if done {
                return;
            }
        }
    })
    .await;
    assert!(
        ended.is_ok(),
        "the resumed run never ended its turn: {events:?} (first pid {first_pid:?}, now {:?})",
        pid_in(dir.path())
    );
    let events: Vec<AgentEvent> = events.into_iter().map(|e| e.expect("event")).collect();
    let (status, _) = done(&events);
    assert_eq!(status, DoneStatus::Completed, "{events:?}");
    assert_eq!(
        text(&events).rsplit("reply:").next(),
        Some("again"),
        "{events:?}"
    );
}

/// 512 KiB of text, emoji, ANSI escapes, an unmatched quote, NUL and a
/// control char all arrive, and the next turn is clean.
#[tokio::test]
async fn large_and_binary_unsafe_output_keeps_the_framing_whole() {
    let dir = tempfile::tempdir().unwrap();
    let all = turns(dir.path(), &["big", "after"]).await;
    assert_eq!(
        done(&all[0]).0,
        DoneStatus::Completed,
        "{:?}",
        all[0].last()
    );
    let t = text(&all[0]);
    assert_eq!(t.bytes().filter(|b| *b == b'x').count(), 524_288);
    assert!(t.contains("\u{1f9ea} \u{1b}[31mred\u{1b}[0m \"unmatched \u{0} \u{7}|"));
    assert_eq!(done(&all[1]).0, DoneStatus::Completed, "{:?}", all[1]);
    assert_eq!(text(&all[1]), "reply:after");
}

/// A frame holding bytes that are not UTF-8 is read lossily, as every other
/// harness reads its lines: each bad byte becomes U+FFFD and the reply text
/// around it arrives.
#[tokio::test]
async fn a_frame_with_bytes_that_are_not_utf8_keeps_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let all = turns(dir.path(), &["big"]).await;
    let t = text(&all[0]);
    assert!(t.contains("bad:\u{fffd}\u{fffd}:end"), "{}", tail(&t, 60));
}

/// Pi exiting mid-turn ends the turn Errored with its diagnostic, and the
/// session resumes on a fresh process for the next run.
#[tokio::test]
async fn a_crash_mid_turn_errors_and_the_session_resumes_fresh() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness().with_session_store(dir.path().join("index"));
    let (c, tx, _) = controls();
    drop(tx);
    let crashed: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        h.run(request(dir.path(), "crash"), c)
            .await
            .unwrap()
            .map(|e| e.unwrap())
            .collect(),
    )
    .await
    .unwrap();
    let (status, error) = done(&crashed);
    assert_eq!(status, DoneStatus::Errored);
    assert!(error.unwrap_or_default().contains("mock crash diagnostic"));
    let session = crashed.iter().find_map(|e| match e {
        AgentEvent::Done { session_id, .. } => session_id.clone(),
        _ => None,
    });
    let (c, tx, _) = controls();
    drop(tx);
    let mut req = request(dir.path(), "recovered");
    req.resume = session;
    let events: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        h.run(req, c).await.unwrap().map(|e| e.unwrap()).collect(),
    )
    .await
    .unwrap();
    assert_eq!(done(&events).0, DoneStatus::Completed, "{events:?}");
    assert!(text(&events).ends_with("reply:recovered"), "{events:?}");
}

/// Model discovery that never answers fails closed at its 60 s bound: an
/// error, never an empty or guessed catalog, and the probe is reaped.
/// Slow (the bound is fixed): run with `--ignored slow_`.
#[tokio::test]
#[ignore = "slow: waits out Pi's fixed 60 s discovery bound"]
async fn slow_model_discovery_that_never_answers_fails_closed() {
    let agent = tempfile::tempdir().unwrap();
    std::fs::write(agent.path().join("mute-models"), "").unwrap();
    let h = PiHarness::new()
        .with_executable(env!("CARGO_BIN_EXE_harness-pi-fixture"))
        .with_agent_dir(agent.path())
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));
    let began = Instant::now();
    let result = tokio::time::timeout(Duration::from_secs(90), h.model_catalog(true))
        .await
        .expect("discovery ends at its bound");
    let took = began.elapsed();
    let error = result.expect_err("no catalog is made up");
    // Verified on boat: the model cache's own 65 s bound ends it
    // (`Harness model discovery timed out`) a moment before the probe's
    // 60 s one is seen (`Pi discovery timed out`): either way an error.
    assert!(error.to_string().contains("discovery timed out"), "{error}");
    assert!(
        took >= Duration::from_secs(55) && took < Duration::from_secs(80),
        "{took:?}"
    );
}

/// The last `n` characters of `s`, cut on a character boundary.
fn tail(s: &str, n: usize) -> String {
    let skip = s.chars().count().saturating_sub(n);
    s.chars().skip(skip).collect()
}
