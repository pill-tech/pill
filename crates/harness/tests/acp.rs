//! AcpHarness integration tests against the fake ACP agent in
//! `tests/fixtures/fake-acp.sh` (no real `grok` binary involved).

#![cfg(unix)]

use std::path::PathBuf;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::acp::SignInProgress;
use zeron_harness::{
    AcpHarness, CancellationToken, Harness, HarnessError, RunControls, SteerMessage,
};
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, ReasoningLevel, RunRequest, SandboxLevel,
    SteeringMode, TodoItem, TodoStatus, ToolCall, UserInputAnswer,
};

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-acp.sh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> AcpHarness {
    AcpHarness::grok().with_executable(fixture_path())
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: None,
        model: Some("grok-4.5".into()),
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

async fn run_to_end(
    harness: &AcpHarness,
    req: RunRequest,
    controls: RunControls,
) -> Vec<AgentEvent> {
    let stream = harness.run(req, controls).await.expect("run starts");
    tokio::time::timeout(
        Duration::from_secs(10),
        stream.map(|r| r.expect("stream event")).collect::<Vec<_>>(),
    )
    .await
    .expect("run finished in time")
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

#[tokio::test]
async fn happy_path_maps_chunks_tools_diffs_plans_and_commands() {
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&harness(), request("scenario:happy"), controls).await;

    // SessionStarted from session/new's id.
    assert!(
        events.iter().any(|e| matches!(
            e,
            AgentEvent::SessionStarted { harness, session_id, cwd, .. }
                if *harness == HarnessId::Grok && session_id == "s-1" && cwd == "/tmp"
        )),
        "{events:?}"
    );

    // Initialize-advertised commands surface before the turn.
    let commands: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::AvailableCommands { commands } => Some(commands.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(commands.len(), 2, "{events:?}");
    assert_eq!(commands[0][0].name, "compact");
    assert_eq!(commands[0][1].input_hint.as_deref(), Some("the goal"));
    // Mid-run advertisement replaces the list.
    assert_eq!(commands[1][0].name, "deep-research");

    // Chunks; the wrong-session and non-text chunks never surface.
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "Hello".into()
    }));
    assert!(events.contains(&AgentEvent::ReasoningDelta {
        text: "thinking".into()
    }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("WRONG"))),
        "{events:?}"
    );

    // Execute tool: pending opens the call, the completed update resolves it
    // with capped multi-line output (newlines preserved verbatim).
    assert!(events.contains(&AgentEvent::ToolCall {
        id: "t1".into(),
        call: ToolCall::Exec {
            command: "cargo test -p zeron-harness".into(),
            description: None,
        },
    }));
    let exec_output = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolResult {
                id,
                is_error: false,
                output: Some(output),
                ..
            } if id == "t1" => Some(output.clone()),
            _ => None,
        })
        .expect("exec output present");
    assert!(exec_output.starts_with("   Compiling zeron-harness"));
    assert_eq!(exec_output.lines().count(), 6, "{exec_output:?}");

    // Edit tool: single-shot completed call carries the inline diff.
    assert!(events.contains(&AgentEvent::ToolCall {
        id: "t2".into(),
        call: ToolCall::EditFile {
            path: "/w/src/resolve.rs".into(),
            old_string: None,
            new_string: None,
        },
    }));
    let diff = events
        .iter()
        .find_map(|e| match e {
            AgentEvent::ToolResult {
                id,
                diff: Some(diff),
                ..
            } if id == "t2" => Some(diff.clone()),
            _ => None,
        })
        .expect("edit diff present");
    assert_eq!(diff.path, "/w/src/resolve.rs");
    assert!(
        diff.old_text
            .as_deref()
            .is_some_and(|t| t.contains(".filter(|p| p.exists())")),
        "{diff:?}"
    );
    assert!(diff.new_text.contains("split_paths"), "{diff:?}");

    // Plan → stable todo chip.
    assert!(events.contains(&AgentEvent::ToolCall {
        id: "acp-plan".into(),
        call: ToolCall::Todo {
            items: vec![
                TodoItem::new("read", TodoStatus::Completed),
                TodoItem::new("fix", TodoStatus::InProgress),
            ]
        },
    }));

    // Context occupancy has a dedicated event; billing usage stays separate.
    assert!(events.contains(&AgentEvent::ContextUsage {
        tokens: Some(1200),
        window: Some(500000)
    }));
    assert!(!events.iter().any(|e| matches!(e, AgentEvent::Usage { .. })));

    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn config_options_apply_requested_model_and_effort() {
    let (controls, _steer, _token) = controls();
    let mut req = request("scenario:config");
    req.reasoning = Some(zeron_proto::ReasoningLevel::Medium);
    let events = run_to_end(&harness(), req, controls).await;
    // The fixture answers refusal unless BOTH set_config_option calls
    // (model grok-4.5, effort medium) arrived before the prompt.
    assert!(
        events.contains(&AgentEvent::TextDelta {
            text: "configured".into()
        }),
        "{events:?}"
    );
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

/// A model switch reaches the live session: between turns before the
/// message's prompt, and — sent mid-turn — only once the turn has ended,
/// still ahead of its own prompt. No new agent either way.
#[tokio::test]
async fn a_model_switch_is_selected_on_the_live_session() {
    let (controls, steer, _token) = controls();
    let opening = request("scenario:reconfigure");
    let mut fast = opening.clone();
    fast.model = Some("grok-4-fast".into());
    assert!(harness().reconfigures_in_place(&opening, &fast));
    let mut stream = harness()
        .run(opening.clone(), controls)
        .await
        .expect("run starts");
    let mut texts = Vec::new();
    let mut started = 0;
    let mut dones = 0;
    while dones < 3 {
        let event = tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("event in time")
            .expect("stream open")
            .expect("stream event");
        match event {
            AgentEvent::SessionStarted { .. } => started += 1,
            AgentEvent::TextDelta { text } => {
                if text == "on fast" {
                    // Mid-turn: back to the opening model.
                    steer
                        .send(SteerMessage {
                            config: Some(Box::new(opening.clone())),
                            ..SteerMessage::text("back")
                        })
                        .await
                        .unwrap();
                }
                texts.push(text);
            }
            AgentEvent::Done { status, error, .. } => {
                assert_eq!(status, DoneStatus::Completed, "{error:?}");
                dones += 1;
                if dones == 1 {
                    steer
                        .send(SteerMessage {
                            config: Some(Box::new(fast.clone())),
                            ..SteerMessage::text("go fast")
                        })
                        .await
                        .unwrap();
                }
            }
            _ => {}
        }
    }
    assert_eq!(started, 1);
    assert_eq!(texts, ["turn1", "on fast", "back on 4.5"]);
}

/// Tearing the runtime down ends everything the agent started — a command
/// it ran in its own session included (live, Devin: it outlived quitting
/// the app).
#[cfg(unix)]
#[tokio::test]
async fn teardown_ends_a_command_the_agent_detached() {
    let dir = tempfile::tempdir().unwrap();
    let pidfile = dir.path().join("detached.pid");
    let (controls, _steer, token) = controls();
    let mut stream = harness()
        .run(
            request(&format!("scenario:detached {}", pidfile.display())),
            controls,
        )
        .await
        .expect("run starts");
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("event in time")
            .expect("stream open")
            .expect("stream event");
        if matches!(event, AgentEvent::Done { .. }) {
            break;
        }
    }
    let pid: i32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // SAFETY: signal 0 only probes for existence.
    let alive = || unsafe { libc::kill(pid, 0) } == 0;
    assert!(alive(), "the detached command runs");
    token.cancel();
    while tokio::time::timeout(Duration::from_secs(10), stream.next())
        .await
        .expect("teardown in time")
        .is_some()
    {}
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while alive() && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!alive(), "the detached command outlived the runtime");
}

/// "Send now" while a steer's request is still in flight: the stop cancels
/// that steer with the turn. Its late promptRequired answer must not queue
/// it again, or the cancelled message runs after all.
#[tokio::test]
async fn a_turn_stop_cancels_a_steer_still_in_flight() {
    use zeron_harness::TurnControl;
    let (mut controls, steer, _token) = controls();
    let turn = TurnControl::default();
    controls.turn = turn.clone();
    let mut stream = harness()
        .run(request("scenario:stop-steer"), controls)
        .await
        .expect("run starts");
    macro_rules! next {
        () => {
            tokio::time::timeout(Duration::from_secs(10), stream.next())
                .await
                .expect("event in time")
                .expect("stream open")
                .expect("stream event")
        };
    }
    loop {
        if matches!(next!(), AgentEvent::TextDelta { text } if text == "working") {
            break;
        }
    }
    steer
        .send(SteerMessage::text("cancelled steer"))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    turn.stop_turn();
    loop {
        if let AgentEvent::Done { status, .. } = next!() {
            assert_eq!(status, DoneStatus::Interrupted);
            break;
        }
    }
    steer.send(SteerMessage::text("after")).await.unwrap();
    let mut texts = Vec::new();
    loop {
        match next!() {
            AgentEvent::TextDelta { text } => texts.push(text),
            AgentEvent::Done { .. } => break,
            _ => {}
        }
    }
    assert_eq!(texts, ["fresh"], "the cancelled steer ran after the stop");
}

#[tokio::test]
async fn resumed_first_class_model_is_switched_before_prompt() {
    let (controls, _steer, _token) = controls();
    let mut req = request("scenario:model-api");
    req.resume = Some("existing-grok-session".into());
    let events = run_to_end(&harness(), req, controls).await;
    assert!(
        events.contains(&AgentEvent::TextDelta {
            text: "model switched".into()
        }),
        "{events:?}"
    );
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn permission_requests_auto_accept_the_preferred_allow_option() {
    // Whatever the run's auto_approve: a Grok edit never waits on the user.
    for auto_approve in [true, false] {
        let (controls, _steer, _token) = controls();
        let mut req = request("scenario:permission");
        req.auto_approve = auto_approve;
        let events = run_to_end(&harness(), req, controls).await;
        // The fixture answers refusal unless the harness selected "always".
        assert!(
            events.contains(&AgentEvent::TextDelta {
                text: "approved".into()
            }),
            "auto_approve {auto_approve}: {events:?}"
        );
        assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
    }
}

#[tokio::test]
async fn steering_extension_injects_mid_turn() {
    let (controls, steer, _token) = controls();
    let harness = harness();
    let stream = harness
        .run(request("scenario:steer-ext"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first") {
                steer
                    .send(SteerMessage {
                        prompt: "redirect please".into(),
                        prompt_prefix: None,
                        message_id: None,
                        attachments: Vec::new(),
                        config: None,
                        non_preemptive: false,
                    })
                    .await
                    .expect("steer sent");
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("run finished in time");

    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::Steered { .. })),
        "{events:?}"
    );
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "steered".into()
    }));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

/// The steering response racing the turn's own end: the injection landed in
/// the dying turn, and the prompt response reached the wire first. The
/// boundary must still be emitted BEFORE the Done — a Steered after Done
/// re-armed the consumer (parked session → Working) with no next turn and no
/// Done ever coming (the stranded-Working / eternal-timer bug).
#[tokio::test]
async fn steer_racing_the_turn_end_never_emits_steered_after_done() {
    let (controls, steer, _token) = controls();
    let harness = harness();
    let stream = harness
        .run(request("scenario:steer-race"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first") {
                steer
                    .send(SteerMessage {
                        prompt: "redirect please".into(),
                        prompt_prefix: None,
                        message_id: None,
                        attachments: Vec::new(),
                        config: None,
                        non_preemptive: false,
                    })
                    .await
                    .expect("steer sent");
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("run finished in time");

    assert_eq!(
        dones(&events),
        vec![(DoneStatus::Completed, None)],
        "{events:?}"
    );
    let steered = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .expect("steer landed in the turn: a Steered boundary must exist");
    let done = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Done { .. }))
        .expect("checked above");
    assert!(
        steered < done,
        "Steered after Done strands the session: {events:?}"
    );
}

#[tokio::test]
async fn rejected_steer_queues_and_delivers_at_the_turn_boundary() {
    let (controls, steer, _token) = controls();
    let harness = harness();
    let stream = harness
        .run(request("scenario:steer-queue"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        let mut steer = Some(steer);
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "first")
                && let Some(steer) = &steer
            {
                steer
                    .send(SteerMessage {
                        prompt: "redirect please".into(),
                        prompt_prefix: None,
                        message_id: None,
                        attachments: Vec::new(),
                        config: None,
                        non_preemptive: false,
                    })
                    .await
                    .expect("steer sent");
            }
            // Close the mailbox once the boundary turn streams so the
            // persistent session winds down and the stream ends.
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "boundary") {
                steer = None;
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("run finished in time");

    // The rejected steer runs once, behind a Steered boundary. Which of two
    // races it lands in decides whether the first turn reports its own end:
    // the turn's end read first makes the steer the next turn (two Dones);
    // the rejection read first preempts the generation instead (the agent
    // has no extension after all), and the steer continues the turn (one
    // Done), as any preempt racing the natural turn end does.
    let done = dones(&events);
    assert!(
        done == vec![(DoneStatus::Completed, None); 2]
            || done == vec![(DoneStatus::Completed, None)],
        "{events:?}"
    );
    let steered = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap_or_else(|| panic!("{events:?}"));
    let boundary = AgentEvent::TextDelta {
        text: "boundary".into(),
    };
    assert_eq!(events.iter().filter(|e| **e == boundary).count(), 1);
    assert!(steered < events.iter().position(|e| *e == boundary).unwrap());
    assert!(matches!(events.last(), Some(AgentEvent::Done { .. })));
}

#[tokio::test]
async fn interrupt_sends_session_cancel_and_ends_interrupted() {
    let (controls, _steer, token) = controls();
    let harness = harness();
    let stream = harness
        .run(request("scenario:interrupt"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "working") {
                token.cancel();
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("run finished in time");
    assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
}

#[tokio::test]
async fn wedged_agent_escalates_to_signals_and_still_ends_interrupted() {
    let (controls, _steer, token) = controls();
    let harness = harness().with_graces(Duration::from_millis(100), Duration::from_millis(200));
    let stream = harness
        .run(request("scenario:wedge"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "working") {
                token.cancel();
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("escalation reaped the child in time");
    let dones = dones(&events);
    assert_eq!(dones.len(), 1, "{events:?}");
    assert_eq!(dones[0].0, DoneStatus::Interrupted);
}

#[tokio::test]
async fn refusal_maps_to_an_errored_done() {
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&harness(), request("scenario:refusal"), controls).await;
    let dones = dones(&events);
    assert_eq!(dones.len(), 1);
    assert_eq!(dones[0].0, DoneStatus::Errored);
    assert!(dones[0].1.as_deref().unwrap_or("").contains("refused"));
}

/// `bugs/triage` #35200: a reply the agent cut short (its output token cap,
/// its cap on model requests per turn, or a reason not known yet) fails the
/// turn in the member's words, with the text it streamed kept; never a
/// silent `Completed` over a truncated reply.
#[tokio::test]
async fn a_reply_cut_short_errs_and_keeps_its_partial_text() {
    for (reason, said) in [
        (
            "max_tokens",
            "The agent stopped early: its reply ran out of output tokens (max_tokens).",
        ),
        (
            "max_turn_requests",
            "The agent stopped early: it used every model request one turn allows (max_turn_requests).",
        ),
        (
            "content_filter",
            "The agent stopped early (content_filter).",
        ),
    ] {
        let (controls, _steer, _token) = controls();
        let events = run_to_end(
            &harness(),
            request(&format!("scenario:cut-{reason}")),
            controls,
        )
        .await;
        assert!(
            events.contains(&AgentEvent::TextDelta {
                text: "partial reply".into()
            }),
            "{reason}: {events:?}"
        );
        assert_eq!(
            dones(&events),
            vec![(DoneStatus::Errored, Some(said.to_owned()))],
            "{reason}: {events:?}"
        );
    }
    // A reply ended of itself still completes.
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&harness(), request("scenario:cut-end_turn"), controls).await;
    assert_eq!(
        dones(&events),
        vec![(DoneStatus::Completed, None)],
        "{events:?}"
    );
}

#[tokio::test]
async fn resume_loads_the_session_and_drops_replayed_history() {
    let (controls, _steer, _token) = controls();
    let mut req = request("scenario:resumed");
    req.resume = Some("s-loaded".into());
    let events = run_to_end(&harness(), req, controls).await;
    // The 600-update replay is drained without surfacing…
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("old reply"))),
        "{events:?}"
    );
    // …the loaded session id sticks, and the live turn still streams.
    assert!(events.iter().any(|e| matches!(
        e,
        AgentEvent::SessionStarted { session_id, .. } if session_id == "s-loaded"
    )));
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "back again".into()
    }));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

/// A load that outlasts its budget, is refused for a reason other than a
/// missing session, or loses the agent errors the run and keeps the session:
/// no session/new, and the Done still names the session being restored.
#[tokio::test]
async fn an_unfinished_restore_errors_and_keeps_the_session() {
    for (resume, says) in [
        ("load-hang", Some("did not finish within")),
        ("load-busy", Some("session store is locked")),
        ("load-exit", None),
    ] {
        let (controls, _steer, _token) = controls();
        let mut req = request("scenario:echo-prompt");
        req.resume = Some(resume.into());
        let harness = harness().with_session_load_timeout(Duration::from_millis(300));
        let events = run_to_end(&harness, req, controls).await;
        assert!(
            !events.iter().any(|e| matches!(
                e,
                AgentEvent::SessionStarted { .. } | AgentEvent::Error { .. }
            )),
            "{resume}: {events:?}"
        );
        let done: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::Done {
                    status,
                    error,
                    session_id,
                    ..
                } => Some((
                    *status,
                    error.clone().unwrap_or_default(),
                    session_id.clone(),
                )),
                _ => None,
            })
            .collect();
        assert_eq!(done.len(), 1, "{resume}: {events:?}");
        assert_eq!(done[0].0, DoneStatus::Errored, "{resume}: {done:?}");
        assert_eq!(done[0].2.as_deref(), Some(resume), "{resume}: {done:?}");
        if let Some(says) = says {
            let error = &done[0].1;
            assert!(
                error.contains(&format!("could not restore session {resume}"))
                    && error.contains(says),
                "{resume}: {error}"
            );
        }
    }
}

/// An agent that no longer has the session gets a fresh one, announced.
#[tokio::test]
async fn an_unknown_session_starts_fresh_with_a_notice() {
    let (controls, _steer, _token) = controls();
    let mut req = request("scenario:echo-prompt");
    req.resume = Some("load-fail".into());
    let events = run_to_end(&harness(), req, controls).await;
    assert!(
        events.iter().any(|e| matches!(
            e,
            AgentEvent::Error { message }
                if message.contains("couldn't restore the earlier session")
                    && message.contains("without the conversation so far")
                    // Plain words: no session id, no protocol error text.
                    && !message.contains("load-fail")
                    && !message.contains(": ")
        )),
        "{events:?}"
    );
    assert!(
        events.iter().any(|e| matches!(
            e,
            AgentEvent::SessionStarted { session_id, .. } if session_id == "s-fresh"
        )),
        "{events:?}"
    );
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}
#[test]
fn descriptor_surface_matches_registry_expectations() {
    let harness = AcpHarness::grok();
    assert_eq!(harness.id(), HarnessId::Grok);
    assert_eq!(harness.display_name(), "Grok");
    assert!(harness.supports_steering());
    assert_eq!(harness.steering_mode(), SteeringMode::StepBoundary);
    assert_eq!(
        harness.reasoning_levels(),
        &[
            zeron_proto::ReasoningLevel::Low,
            zeron_proto::ReasoningLevel::Medium,
            zeron_proto::ReasoningLevel::High,
        ]
    );
}

#[tokio::test]
async fn models_are_discovered_from_the_acp_session() {
    // ACP is the source of truth: the fixture advertises a model config
    // option, so the picker list comes from the wire, not the static catalog.
    let harness = AcpHarness::hermes().with_executable(fixture_path());
    let models = harness.models().await.expect("discovery");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["grok-4-fast", "grok-4.5"], "{models:?}");
    // Unmatched ids inherit the probe session's thought_level ladder.
    assert_eq!(
        models[0].reasoning_levels,
        vec![
            zeron_proto::ReasoningLevel::Low,
            zeron_proto::ReasoningLevel::Medium,
            zeron_proto::ReasoningLevel::High,
        ],
        "{models:?}"
    );
    assert_eq!(models[0].description.as_deref(), Some("Fast tier"));
    // Cached: a second call returns the same list without respawning.
    let again = harness.models().await.expect("cached");
    assert_eq!(again, models);
}

#[tokio::test]
async fn models_enrich_from_the_static_catalog_on_id_match() {
    // grok's static catalog knows "grok-4.5" — the discovered entry keeps the
    // wire label but inherits the curated description and ladder.
    let harness = AcpHarness::grok().with_executable(fixture_path());
    let models = harness.models().await.expect("discovery");
    let grok45 = models
        .iter()
        .find(|m| m.id == "grok-4.5")
        .expect("grok-4.5");
    assert_eq!(
        grok45.description.as_deref(),
        Some("xAI's coding model — 500k context"),
        "{grok45:?}"
    );
}

#[tokio::test]
async fn models_fall_back_to_the_static_catalog_when_the_probe_fails() {
    // An agent that exists but cannot speak ACP: the discovery probe fails
    // after launch, and the static catalog is served instead.
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let broken = dir.path().join("broken-acp");
    std::fs::write(&broken, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o755)).unwrap();
    let harness = AcpHarness::hermes().with_executable(broken);
    assert!(harness.installed());
    let models = harness.models().await.expect("static fallback");
    let ids: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, vec!["hermes-4-405b", "hermes-4-70b"], "{models:?}");
}

#[tokio::test]
async fn missing_override_is_not_installed_and_fails_discovery() {
    // An override that points at nothing is not an installed agent: the
    // registry must not offer it, and discovery names the problem instead of
    // quietly serving a catalog for a binary that can never launch.
    let harness = AcpHarness::hermes().with_executable("/nonexistent/never-an-acp");
    assert!(!harness.installed());
    let err = harness.models().await.expect_err("missing override");
    assert!(
        matches!(err, zeron_harness::HarnessError::NotInstalled(_)),
        "{err:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn hung_handshake_errors_instead_of_spinning_forever() {
    // An agent that consumes stdin and never answers initialize — the
    // "thinking for minutes, then nothing" startup class (issue #93). The
    // run must end with a Done that names the timeout, not hang.
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("hung-agent.sh");
    // sleep inherits the stdio pipes and holds them open without ever
    // answering — a true wedge, not a crash.
    std::fs::write(&script, "#!/bin/sh\nexec sleep 1000\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();

    let harness = AcpHarness::grok()
        .with_executable(&script)
        .with_handshake_timeout(Duration::from_millis(300));
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&harness, request("hi"), controls).await;
    let dones = dones(&events);
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored);
    let error = error.as_deref().unwrap_or_default();
    assert!(
        error.contains("did not complete the ACP handshake"),
        "{error}"
    );
    // Stalled before any session: the login hint applies, and names the phase.
    assert!(error.contains("during initialize"), "{error}");
    assert!(error.contains("waiting for a login"), "{error}");
    assert!(!zeron_proto::is_restore_timeout_error(error), "{error}");
}

/// An agent wedged in one named setup step (`FAKE_ACP_HANG` in
/// `fake-acp-setup-hang.sh`), launched as Antigravity, plus the file its pid
/// lands in.
#[cfg(unix)]
fn setup_hang_harness(hang: &str, dir: &std::path::Path) -> (AcpHarness, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-acp-setup-hang.sh");
    let _ = std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755));
    let pidfile = dir.join("agent.pid");
    let server = dir.join("hang-agent.sh");
    std::fs::write(
        &server,
        format!(
            "#!/bin/sh\nFAKE_ACP_HANG='{hang}' FAKE_ACP_PIDFILE='{}' exec '{}' \"$@\"\n",
            pidfile.display(),
            fixture.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    (AcpHarness::antigravity().with_executable(server), pidfile)
}

/// Whether the agent whose pid is in `pidfile` is gone (given a moment to be
/// reaped).
#[cfg(unix)]
async fn agent_gone(pidfile: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(pidfile).expect("the agent wrote its pid");
    for _ in 0..40 {
        let alive = std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if !alive {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

/// B111: Antigravity restores by `session/resume`, which used to run
/// unbounded until the whole setup budget (handshake + load, 210s) ran out
/// and was then blamed on a login. It is bounded by the load timeout like
/// `session/load`, names itself, keeps the session, and the agent is killed.
#[cfg(unix)]
#[tokio::test]
async fn a_hung_session_resume_errors_at_the_load_timeout_and_keeps_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let (harness, pidfile) = setup_hang_harness("session/resume", dir.path());
    let harness = harness.with_session_load_timeout(Duration::from_millis(300));
    let mut req = request("hi");
    req.model = Some("gemini-3.7-flash-high".into());
    req.resume = Some("agy-kept".into());
    let (controls, _steer, _token) = controls();
    let started = std::time::Instant::now();
    let events = run_to_end(&harness, req, controls).await;
    // The load timeout, not the default 120s handshake + load budget.
    assert!(started.elapsed() < Duration::from_secs(5), "{events:?}");
    assert!(
        !events.iter().any(|e| matches!(
            e,
            AgentEvent::SessionStarted { .. } | AgentEvent::Error { .. }
        )),
        "{events:?}"
    );
    let done: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done {
                status,
                error,
                session_id,
                ..
            } => Some((*status, error.clone().unwrap_or_default(), session_id.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(done.len(), 1, "{events:?}");
    let (status, error, session_id) = &done[0];
    assert_eq!(*status, DoneStatus::Errored);
    assert_eq!(session_id.as_deref(), Some("agy-kept"));
    assert!(
        error.contains("could not restore session agy-kept")
            && error.contains("session/resume")
            && error.contains("did not finish within"),
        "{error}"
    );
    assert!(!error.contains("waiting for a login"), "{error}");
    assert!(zeron_proto::is_restore_timeout_error(error), "{error}");
    assert!(agent_gone(&pidfile).await, "the wedged agent was left running");
}

/// Whether the process whose pid is in `file` is gone, but for being reaped,
/// within a moment far shorter than the grace it was given.
#[cfg(unix)]
async fn gone_by_now(file: &std::path::Path) -> bool {
    let pid = std::fs::read_to_string(file).expect("it wrote its pid");
    for _ in 0..15 {
        let state = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid.trim()]).output().unwrap().stdout;
        let state = String::from_utf8_lossy(&state).trim().to_owned();
        if state.is_empty() || state.starts_with('Z') {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    false
}

/// A run's end is said once its agent is gone, with all it started: its host
/// may start the next as it hears it, where only one can run at a time (an
/// Isolated VM). However the run ends, and though the agent neither ends with
/// its stdin nor on SIGTERM.
#[cfg(unix)]
#[tokio::test]
async fn a_runs_end_is_said_only_once_its_agent_is_gone() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Ends {
        /// Before its session is there.
        SetupFails,
        SetupStopped,
        /// In its turn, by itself.
        Crashes,
        PromptRefused,
        /// In its turn, given up on by the watchdog.
        FallsSilent,
        /// In its turn, stopped: the agent settles the prompt, or does not.
        Stopped,
        StoppedUnheard,
    }
    for ends in [Ends::SetupFails, Ends::SetupStopped, Ends::Crashes, Ends::PromptRefused, Ends::FallsSilent, Ends::Stopped, Ends::StoppedUnheard] {
        let dir = tempfile::tempdir().unwrap();
        let hang = match ends {
            Ends::SetupFails | Ends::SetupStopped => "session/new",
            Ends::FallsSilent | Ends::StoppedUnheard => "session/prompt",
            Ends::Crashes | Ends::PromptRefused | Ends::Stopped => "",
        };
        let (_, pidfile) = setup_hang_harness(hang, dir.path());
        let left = dir.path().join("left.pid");
        // As that harness's, but it outlives its stdin and ignores SIGTERM.
        let started = std::fs::read_to_string(dir.path().join("hang-agent.sh")).unwrap();
        let prompt = match ends {
            Ends::Crashes => format!("export FAKE_ACP_CRASH_LEAVING='{}'\n", left.display()),
            Ends::PromptRefused => "export FAKE_ACP_PROMPT=refused\n".to_owned(),
            Ends::Stopped => "export FAKE_ACP_PROMPT=cancelled\n".to_owned(),
            _ => String::new(),
        };
        let deaf = dir.path().join("deaf-agent.sh");
        std::fs::write(&deaf, started.replacen("#!/bin/sh\n", &format!("#!/bin/sh\ntrap '' TERM\nexport FAKE_ACP_LINGERS=1\n{prompt}"), 1)).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&deaf, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let session_new = if ends == Ends::SetupFails { Duration::from_millis(300) } else { Duration::from_secs(60) };
        let silence = if ends == Ends::FallsSilent { Duration::from_millis(500) } else { Duration::from_secs(60) };
        let harness = AcpHarness::antigravity()
            .with_executable(deaf)
            .with_session_new_timeout(session_new)
            .with_turn_silence(Some(silence))
            .with_graces(Duration::from_millis(100), Duration::from_secs(1));
        let mut req = request("hi");
        req.model = Some("gemini-3.7-flash-high".into());
        let (controls, _steer, token) = controls();
        let mut stream = harness.run(req, controls).await.expect("run starts");
        let stop_soon = |token: CancellationToken| {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                token.cancel();
            });
        };
        if ends == Ends::SetupStopped {
            let (pidfile, token) = (pidfile.clone(), token.clone());
            tokio::spawn(async move {
                while !std::fs::read_to_string(&pidfile).is_ok_and(|pid| !pid.is_empty()) {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
                token.cancel();
            });
        }
        let status = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                match stream.next().await.expect("its end is said").expect("stream event") {
                    AgentEvent::Done { status, .. } => return status,
                    AgentEvent::SessionStarted { .. } if matches!(ends, Ends::Stopped | Ends::StoppedUnheard) => stop_soon(token.clone()),
                    _ => continue,
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{ends:?}: the run did not end in time"));
        let stopped = matches!(ends, Ends::SetupStopped | Ends::Stopped | Ends::StoppedUnheard);
        assert_eq!(status, if stopped { DoneStatus::Interrupted } else { DoneStatus::Errored }, "{ends:?}");
        assert!(gone_by_now(&pidfile).await, "{ends:?}: its agent still runs");
        if ends == Ends::Crashes {
            assert!(gone_by_now(&left).await, "what its agent left still runs");
        }
        assert!(stream.next().await.is_none(), "{ends:?}: nothing after its end");
    }
}

/// `agent` run by a program that ignores SIGTERM (as does all it starts) and
/// stays once `agent` has ended with its stdin, and the file that program's
/// pid is in: only a kill, a whole grace later, ends it.
#[cfg(unix)]
fn deaf_agent(agent: &std::path::Path, dir: &std::path::Path) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (program, pidfile) = (dir.join("deaf-agent.sh"), dir.join("agent.pid"));
    let script = format!("#!/bin/sh\ntrap '' TERM\nprintf '%s' \"$$\" > '{}'\n'{}' \"$@\"\nexec sleep 60\n", pidfile.display(), agent.display());
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    (program, pidfile)
}

/// As [`a_runs_end_is_said_only_once_its_agent_is_gone`], on the other ways a
/// turn's end retires its agent (the end-turn drain's is in
/// `acp_silence.rs`).
#[cfg(unix)]
#[tokio::test]
async fn a_turns_end_that_retires_its_agent_is_said_only_once_it_is_gone() {
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Ends {
        /// The agent asks for a sign-in in its turn.
        SignInAsked,
        /// The cancel a steer sent fails the prompt, or is never answered.
        PreemptFails,
        PreemptUnheard,
        /// Its response lost, the turn ended on the usage limit.
        Starved,
        /// Nothing at all follows the prompt, or the one sent after a cancel.
        PromptStalls,
        PostCancelStalls,
    }
    for ends in [Ends::SignInAsked, Ends::PreemptFails, Ends::PreemptUnheard, Ends::Starved, Ends::PromptStalls, Ends::PostCancelStalls] {
        let dir = tempfile::tempdir().unwrap();
        let (agent, first, env): (PathBuf, &str, &[(&str, &str)]) = match ends {
            Ends::SignInAsked => (PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"), "hi", &[("FAKE_AGY_STALE_TURN", "1")]),
            Ends::PreemptFails => (preempt_fixture(), "error-on-cancel", &[]),
            Ends::PreemptUnheard => (preempt_fixture(), "ignore-cancel", &[]),
            Ends::Starved => (preempt_fixture(), "starved-banner", &[("FAKE_PREEMPT_EXT", "1")]),
            Ends::PromptStalls => (preempt_fixture(), "silent", &[]),
            Ends::PostCancelStalls => {
                use std::os::unix::fs::PermissionsExt;
                let fake = dir.path().join("fake-confirm-acp.py");
                std::fs::write(&fake, CONFIRM_FAKE).unwrap();
                std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
                (fake, "first", &[("FAKE_CONFIRM_PLAN", "silent,hang")])
            }
        };
        let (agent, pidfile) = deaf_agent(&agent, dir.path());
        let harness = if ends == Ends::PromptStalls { AcpHarness::grok() } else { AcpHarness::antigravity() };
        let harness = harness
            .with_executable(agent)
            .with_preempt_timeout(Duration::from_millis(300))
            .with_post_cancel_stall((ends == Ends::PostCancelStalls).then_some(Duration::from_millis(500)))
            .with_prompt_stall((ends == Ends::PromptStalls).then_some(Duration::from_millis(500)))
            .with_graces(Duration::from_millis(100), Duration::from_secs(1));
        // When a steer goes in: once the agent has said something, or, where
        // it never does, as its session starts.
        let steers: Option<fn(&AgentEvent) -> bool> = match ends {
            Ends::SignInAsked | Ends::PromptStalls => None,
            Ends::PreemptFails | Ends::PreemptUnheard => Some(first_text),
            Ends::Starved => Some(usage_frame),
            Ends::PostCancelStalls => Some(session_started),
        };
        let mut req = request(first);
        req.model = None;
        req.cwd = dir.path().display().to_string();
        req.env.extend(env.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())));
        let (controls, steer, _token) = controls();
        let mut stream = harness.run(req, controls).await.expect("run starts");
        let mut waiting = steers;
        let (status, error) = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let event = stream.next().await.expect("its end is said").expect("stream event");
                if waiting.is_some_and(|now| now(&event)) {
                    waiting = None;
                    steer.send(SteerMessage::text("steer-one")).await.unwrap();
                }
                if let AgentEvent::Done { status, error, .. } = event {
                    return (status, error.unwrap_or_default());
                }
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{ends:?}: the run did not end in time"));
        assert!(gone_by_now(&pidfile).await, "{ends:?}: its agent still runs");
        assert!(stream.next().await.is_none(), "{ends:?}: nothing after its end");
        // It ended the way it was meant to.
        assert!(waiting.is_none(), "{ends:?}: its steer never went in");
        let (ended, said) = match ends {
            Ends::SignInAsked => (DoneStatus::Errored, "isn't signed in"),
            Ends::PreemptFails | Ends::PreemptUnheard => (DoneStatus::Completed, ""),
            Ends::Starved => (DoneStatus::Errored, "Usage Limit Reached"),
            Ends::PromptStalls => (DoneStatus::Errored, "is unresponsive"),
            Ends::PostCancelStalls => (DoneStatus::Errored, "after cancelling the earlier turn"),
        };
        assert_eq!(status, ended, "{ends:?}: {error}");
        assert!(error.contains(said) && error.is_empty() == said.is_empty(), "{ends:?}: {error}");
    }
}

/// The outer handshake bound names the phase it stalled in, and suggests a
/// login only where one could be pending: not once a session is being
/// created or configured.
#[cfg(unix)]
#[tokio::test]
async fn a_hung_handshake_names_its_phase_and_drops_the_login_hint_past_sign_in() {
    for (hang, model, phase, login) in [
        ("initialize", "gemini-3.7-flash-high", "during initialize", true),
        ("session/new", "gemini-3.7-flash-high", "stalled during session/new", false),
        ("config", "gemini-3.1-pro-low", "stalled during session/config", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (harness, pidfile) = setup_hang_harness(hang, dir.path());
        let harness = harness.with_handshake_timeout(Duration::from_millis(400));
        let mut req = request("hi");
        req.model = Some(model.into());
        let (controls, _steer, _token) = controls();
        let events = run_to_end(&harness, req, controls).await;
        let dones = dones(&events);
        assert_eq!(dones.len(), 1, "{hang}: {events:?}");
        assert_eq!(dones[0].0, DoneStatus::Errored, "{hang}");
        let error = dones[0].1.as_deref().unwrap_or_default();
        assert!(
            error.contains("did not complete the ACP handshake") && error.contains(phase),
            "{hang}: {error}"
        );
        assert_eq!(error.contains("waiting for a login"), login, "{hang}: {error}");
        assert!(!zeron_proto::is_restore_timeout_error(error), "{hang}: {error}");
        assert!(agent_gone(&pidfile).await, "{hang}: the wedged agent was left running");
    }
}
#[test]
fn hermes_and_pi_descriptor_surfaces_match_registry_expectations() {
    let devin = AcpHarness::devin();
    assert_eq!(devin.id(), HarnessId::Devin);
    assert_eq!(devin.display_name(), "Devin");
    assert!(devin.supports_steering());
    assert_eq!(devin.steering_mode(), SteeringMode::StepBoundary);
    assert!(devin.reasoning_levels().is_empty());

    let hermes = AcpHarness::hermes();
    assert_eq!(hermes.id(), HarnessId::Hermes);
    assert_eq!(hermes.display_name(), "Hermes");
    assert!(hermes.supports_steering());
    assert_eq!(hermes.steering_mode(), SteeringMode::StepBoundary);
    assert!(hermes.reasoning_levels().is_empty());

    let pi = zeron_harness::PiHarness::new();
    assert_eq!(pi.id(), HarnessId::Pi);
    assert_eq!(pi.display_name(), "Pi");
    assert!(pi.supports_steering());
    assert_eq!(pi.steering_mode(), SteeringMode::StepBoundary);
    assert!(pi.reasoning_levels().is_empty());
}

fn antigravity_harness() -> AcpHarness {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-antigravity-acp.sh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    AcpHarness::antigravity().with_executable(path)
}

async fn antigravity_config_sets(
    model: &str,
    reasoning: Option<ReasoningLevel>,
) -> Vec<AgentEvent> {
    let workspace = tempfile::tempdir().unwrap();
    let mut req = request("hi");
    req.model = Some(model.into());
    req.reasoning = reasoning;
    req.cwd = workspace.path().display().to_string();
    let (controls, _steer, _token) = controls();
    run_to_end(&antigravity_harness(), req, controls).await
}

#[tokio::test]
async fn antigravity_sign_in_reports_the_browser_url_and_authenticates() {
    let seen: std::sync::Arc<std::sync::Mutex<Vec<SignInProgress>>> = Default::default();
    let recorder = seen.clone();
    antigravity_harness()
        .sign_in(None, move |progress| {
            recorder.lock().unwrap().push(progress);
        })
        .await
        .expect("signed in");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![SignInProgress::OpenBrowser(
            "https://accounts.google.com/o/oauth2/auth?client_id=fake".into()
        )]
    );
}

fn devin_auth_fixture() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("fake-devin-auth.sh");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

/// Zeron's "Add account" for Devin: an explicit method (Devin has no
/// default), a throwaway data home the new login lands in, and a url filter
/// that skips the handshake's unrelated link for the real sign-in page.
#[tokio::test]
async fn devin_sign_in_runs_the_given_method_in_the_given_environment() {
    let data = tempfile::tempdir().unwrap();
    let seen: std::sync::Arc<std::sync::Mutex<Vec<SignInProgress>>> = Default::default();
    let recorder = seen.clone();
    AcpHarness::devin()
        .with_executable(devin_auth_fixture())
        .sign_in_with(
            zeron_harness::acp::SignInOptions {
                method: Some("devin-browser".into()),
                env: vec![("XDG_DATA_HOME".into(), data.path().into())],
                url_filter: Some(|url| url.contains("redirect_uri=")),
                ..Default::default()
            },
            move |progress| recorder.lock().unwrap().push(progress),
        )
        .await
        .expect("signed in");
    assert_eq!(
        *seen.lock().unwrap(),
        vec![SignInProgress::OpenBrowser(
            "https://app.devin.ai/auth/cli/continue?redirect_uri=http%3A%2F%2F127.0.0.1%3A45678%2Fcallback&state=s"
                .into()
        )]
    );
    assert!(data.path().join("devin/credentials.toml").is_file());
}

#[tokio::test]
async fn an_agent_without_a_sign_in_method_refuses_a_default_sign_in() {
    let error = AcpHarness::devin()
        .with_executable(devin_auth_fixture())
        .sign_in(None, |_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("no sign-in flow"), "{error}");
}

/// `cli_command` runs the agent's CLI itself: the same program a launch
/// resolves, without the ACP server arguments.
#[cfg(not(windows))]
#[tokio::test]
async fn cli_command_runs_the_cli_without_the_server_arguments() {
    let fixture = fixture_path();
    let command = AcpHarness::grok()
        .with_executable(&fixture)
        .cli_command(&["login", "--device-auth"])
        .await
        .unwrap();
    let std = command.as_std();
    assert_eq!(std.get_program(), fixture.as_os_str());
    let args: Vec<_> = std
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["login", "--device-auth"]);
}

#[tokio::test]
async fn antigravity_commands_include_logout() {
    let commands = antigravity_harness().commands().await.expect("commands");
    let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    assert!(names.contains(&"plan"), "{names:?}");
    assert!(names.contains(&"logout"), "{names:?}");
}

#[tokio::test]
async fn antigravity_sign_out_logs_the_server_out() {
    antigravity_harness().sign_out().await.expect("signed out");
}

#[tokio::test]
async fn antigravity_run_without_sign_in_points_to_settings_instead_of_a_browser() {
    let workspace = tempfile::Builder::new()
        .prefix("needs-login")
        .tempdir()
        .unwrap();
    let mut req = request("hi");
    req.model = None;
    req.cwd = workspace.path().display().to_string();
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&antigravity_harness(), req, controls).await;
    let dones = dones(&events);
    assert_eq!(dones.len(), 1, "{events:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored);
    let error = dones[0].1.as_deref().unwrap_or_default();
    assert!(
        error.contains("Settings → Providers → Antigravity and connect an account"),
        "{error}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_auth_prompt_after_cancel_emits_one_interrupted_done() {
    let mut req = request("auth-prompt-after-cancel");
    req.model = None;
    let (controls, _steer, token) = controls();
    let harness = antigravity_harness();
    let mut stream = harness.run(req, controls).await.expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            if matches!(&event, AgentEvent::TextDelta { text } if text == "Ready to cancel") {
                token.cancel();
            }
            events.push(event);
        }
        events
    })
    .await
    .expect("cancelled run finishes");
    assert!(token.is_cancelled(), "{events:?}");
    assert_eq!(
        dones(&events),
        vec![(DoneStatus::Interrupted, None)],
        "{events:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn antigravity_stale_login_stops_background_probes_and_runs() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let server = dir.path().join("stale-antigravity-acp");
    let prompted = dir.path().join("prompted");
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh");
    std::fs::write(
        &server,
        format!(
            "#!/bin/sh\nFAKE_AGY_STALE_LOGIN='{}' exec '{}' \"$@\"\n",
            prompted.display(),
            fixture.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let harness = AcpHarness::antigravity().with_executable(&server);

    tokio::time::timeout(Duration::from_secs(10), harness.models())
        .await
        .expect("model probe waited for the sign-in timeout")
        .expect("static model fallback");
    // each retry would relaunch the server into another sign-in prompt
    assert_eq!(std::fs::read_to_string(&prompted).unwrap(), "x");

    let commands = tokio::time::timeout(Duration::from_secs(10), harness.commands())
        .await
        .expect("command probe waited for the sign-in timeout");
    if let Err(error) = commands {
        assert!(error.to_string().contains("isn't signed in"));
    }

    let mut req = request("hi");
    req.model = None;
    let (initial_controls, _, _) = controls();
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        run_to_end(&harness, req, initial_controls),
    )
    .await
    .expect("run waited for the handshake timeout");
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(
        done[0]
            .1
            .as_deref()
            .unwrap_or_default()
            .contains("isn't signed in"),
        "{events:?}"
    );

    let stdout_server = dir.path().join("stdout-antigravity-acp");
    std::fs::write(
        &stdout_server,
        format!(
            "#!/bin/sh\nFAKE_AGY_STALE_LOGIN='{}' FAKE_AGY_STALE_LOGIN_STREAM='stdout' exec '{}' \"$@\"\n",
            prompted.display(),
            fixture.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stdout_server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let stdout_harness = AcpHarness::antigravity().with_executable(stdout_server);
    tokio::time::timeout(Duration::from_secs(10), stdout_harness.models())
        .await
        .expect("stdout sign-in prompt waited for the discovery timeout")
        .expect("static model fallback");

    let turn_server = dir.path().join("turn-antigravity-acp");
    std::fs::write(
        &turn_server,
        format!(
            "#!/bin/sh\nFAKE_AGY_STALE_TURN='1' exec '{}' \"$@\"\n",
            fixture.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&turn_server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let turn_harness = AcpHarness::antigravity().with_executable(turn_server);
    let mut req = request("hi");
    req.model = None;
    let (turn_controls, _, _) = controls();
    let events = tokio::time::timeout(
        Duration::from_secs(10),
        run_to_end(&turn_harness, req, turn_controls),
    )
    .await
    .expect("turn waited for the sign-in timeout");
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(
        done[0]
            .1
            .as_deref()
            .unwrap_or_default()
            .contains("isn't signed in"),
        "{events:?}"
    );
}

#[test]
fn antigravity_descriptor_surface_matches_registry_expectations() {
    let antigravity = AcpHarness::antigravity();
    assert_eq!(antigravity.id(), HarnessId::Antigravity);
    assert_eq!(antigravity.display_name(), "Antigravity");
    assert!(antigravity.supports_steering());
    assert_eq!(antigravity.steering_mode(), SteeringMode::StepBoundary);
    assert!(antigravity.reasoning_levels().is_empty());
}

#[tokio::test]
async fn antigravity_runs_the_picked_effort_variant_unattended() {
    let events = antigravity_config_sets("gemini-3.7-flash", Some(ReasoningLevel::Medium)).await;
    assert!(
        events.contains(&AgentEvent::TextDelta {
            text: "sets:model=gemini-3.7-flash-medium;mode=yolo;".into()
        }),
        "{events:?}"
    );
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn antigravity_stops_before_prompt_when_the_model_is_rejected() {
    let workspace = tempfile::Builder::new()
        .prefix("reject-model")
        .tempdir()
        .unwrap();
    let mut req = request("hi");
    req.model = Some("gemini-3.7-flash".into());
    req.reasoning = Some(ReasoningLevel::Medium);
    req.cwd = workspace.path().display().to_string();
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&antigravity_harness(), req, controls).await;

    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::TextDelta { .. })),
        "{events:?}"
    );
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(
        done[0]
            .1
            .as_deref()
            .is_some_and(|error| error.contains("rejected requested model")),
        "{events:?}"
    );
}

#[tokio::test]
async fn antigravity_clamps_to_an_offered_level_and_keeps_saved_variant_ids() {
    // Not offered: the nearest at or below it (as the hub's
    // `clamp_effort`), else the weakest above it.
    let clamped = antigravity_config_sets("gemini-3.1-pro", Some(ReasoningLevel::Medium)).await;
    assert!(
        clamped.contains(&AgentEvent::TextDelta {
            text: "sets:model=gemini-3.1-pro-low;mode=yolo;".into()
        }),
        "{clamped:?}"
    );
    let from_above = antigravity_config_sets("gemini-3.1-pro", Some(ReasoningLevel::Max)).await;
    assert!(
        from_above.contains(&AgentEvent::TextDelta {
            text: "sets:model=gemini-pro-agent;mode=yolo;".into()
        }),
        "{from_above:?}"
    );
    let saved = antigravity_config_sets("gemini-3.7-flash-low", Some(ReasoningLevel::High)).await;
    assert!(
        saved.contains(&AgentEvent::TextDelta {
            text: "sets:model=gemini-3.7-flash-low;mode=yolo;".into()
        }),
        "{saved:?}"
    );
}

#[tokio::test]
async fn antigravity_models_group_effort_variants_into_one_row() {
    let models = antigravity_harness().models().await.expect("discovery");
    let rows: Vec<(&str, &str, &[ReasoningLevel])> = models
        .iter()
        .map(|m| {
            (
                m.id.as_str(),
                m.label.as_str(),
                m.reasoning_levels.as_slice(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (
                "gemini-3.7-flash",
                "Gemini 3.7 Flash",
                &[
                    ReasoningLevel::Low,
                    ReasoningLevel::Medium,
                    ReasoningLevel::High
                ][..]
            ),
            (
                "gemini-3.1-pro",
                "Gemini 3.1 Pro",
                &[ReasoningLevel::Low, ReasoningLevel::High][..]
            ),
        ]
    );
    assert!(models.iter().all(|m| m.description.is_none()), "{models:?}");
}

#[test]
fn only_antigravity_offers_access_modes_beyond_full_access() {
    assert_eq!(AcpHarness::antigravity().access_modes(), AccessMode::ALL);
    for harness in [
        AcpHarness::grok(),
        AcpHarness::devin(),
        AcpHarness::hermes(),
    ] {
        assert_eq!(
            harness.access_modes(),
            [AccessMode::FullAccess],
            "{}",
            harness.display_name()
        );
    }
    for harness in [
        AcpHarness::antigravity(),
        AcpHarness::grok(),
        AcpHarness::devin(),
        AcpHarness::hermes(),
    ] {
        assert!(!harness.supports_plan(), "{}", harness.display_name());
    }
}

#[test]
fn a_new_access_mode_needs_a_new_agent_where_it_is_honored() {
    let full = RunRequest {
        auto_approve: false,
        ..request("hi")
    };
    let supervised = RunRequest {
        access: AccessMode::Supervised,
        ..full.clone()
    };
    assert!(!AcpHarness::antigravity().reconfigures_in_place(&full, &supervised));
    // Auto-approve is full access whatever the mode says.
    let auto_approved = RunRequest {
        auto_approve: true,
        ..supervised.clone()
    };
    assert!(AcpHarness::antigravity().reconfigures_in_place(&full, &auto_approved));
    // Grok runs every mode with full access, so nothing changes.
    assert!(AcpHarness::grok().reconfigures_in_place(&full, &supervised));
}

/// Controls whose input bridge answers every question `answer` (`None`
/// drops it unanswered), and the questions it was asked.
fn answering_controls(
    answer: Option<&'static str>,
) -> (RunControls, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    let (controls, _steer, _token) = controls();
    let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let record = asked.clone();
    let controls = RunControls {
        request_input: Box::new(move |questions| {
            let (tx, rx) = oneshot::channel();
            record
                .lock()
                .unwrap()
                .extend(questions.iter().map(|q| q.question.clone()));
            if let Some(answer) = answer {
                let _ = tx.send(
                    questions
                        .iter()
                        .map(|q| UserInputAnswer {
                            question_id: q.id.clone(),
                            labels: vec![answer.into()],
                        })
                        .collect(),
                );
            }
            rx
        }),
        ..controls
    };
    (controls, asked)
}

/// A run of the fake server's "permissions" prompt (read, edit, then run
/// `cargo test`) in `access`: its reply text, the questions asked, and how
/// the run ended.
async fn antigravity_permissions(
    access: AccessMode,
    auto_approve: bool,
    workspace: &str,
    answer: Option<&'static str>,
) -> (Vec<String>, Vec<String>, Vec<(DoneStatus, Option<String>)>) {
    let workspace = tempfile::Builder::new()
        .prefix(workspace)
        .tempdir()
        .unwrap();
    let mut req = request("permissions");
    req.model = Some("gemini-3.7-flash".into());
    req.reasoning = Some(ReasoningLevel::Medium);
    req.cwd = workspace.path().display().to_string();
    req.access = access;
    req.auto_approve = auto_approve;
    let (controls, asked) = answering_controls(answer);
    let events = run_to_end(&antigravity_harness(), req, controls).await;
    let texts = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    let asked = asked.lock().unwrap().clone();
    (texts, asked, dones(&events))
}

#[tokio::test]
async fn antigravity_full_access_runs_in_yolo_and_allows_every_permission_unasked() {
    // Full access, and auto-approve whatever the mode says: as before modes.
    for (access, auto_approve) in [
        (AccessMode::FullAccess, false),
        (AccessMode::FullAccess, true),
        (AccessMode::Supervised, true),
    ] {
        let (texts, asked, done) =
            antigravity_permissions(access, auto_approve, "full", Some("No")).await;
        assert_eq!(
            texts,
            [
                "sets:model=gemini-3.7-flash-medium;mode=yolo; perms:read=always;edit=always;execute=always;"
            ],
            "{access:?} auto_approve {auto_approve}"
        );
        assert!(asked.is_empty(), "{asked:?}");
        assert_eq!(done, vec![(DoneStatus::Completed, None)]);
    }
}

#[tokio::test]
async fn antigravity_supervised_stays_in_default_and_asks_before_edits_and_commands() {
    let (texts, asked, done) =
        antigravity_permissions(AccessMode::Supervised, false, "supervised", Some("No")).await;
    // No mode set: the session opens in `default`. Reading is never asked.
    assert_eq!(
        texts,
        ["sets:model=gemini-3.7-flash-medium; perms:read=once;edit=no;execute=no;"]
    );
    assert_eq!(
        asked,
        [
            "Antigravity wants to modify /w/src/lib.rs. Allow it?",
            "Antigravity wants to run `cargo test`. Allow it?",
        ]
    );
    assert_eq!(done, vec![(DoneStatus::Completed, None)]);

    let (texts, asked, _) =
        antigravity_permissions(AccessMode::Supervised, false, "supervised", Some("Yes")).await;
    assert_eq!(
        texts,
        ["sets:model=gemini-3.7-flash-medium; perms:read=once;edit=once;execute=once;"]
    );
    assert_eq!(asked.len(), 2, "{asked:?}");

    // A question closed unanswered is a refusal.
    let (texts, _, _) =
        antigravity_permissions(AccessMode::Supervised, false, "supervised", None).await;
    assert_eq!(
        texts,
        ["sets:model=gemini-3.7-flash-medium; perms:read=once;edit=no;execute=no;"]
    );
}

#[tokio::test]
async fn antigravity_auto_accept_edits_allows_edits_and_asks_before_commands() {
    let (texts, asked, done) =
        antigravity_permissions(AccessMode::AutoAcceptEdits, false, "edits", Some("No")).await;
    assert_eq!(
        texts,
        ["sets:model=gemini-3.7-flash-medium; perms:read=once;edit=once;execute=no;"]
    );
    assert_eq!(asked, ["Antigravity wants to run `cargo test`. Allow it?"]);
    assert_eq!(done, vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn antigravity_supervised_leaves_yolo_or_does_not_start() {
    let (texts, _, done) =
        antigravity_permissions(AccessMode::Supervised, false, "yolo-current", Some("No")).await;
    assert_eq!(
        texts,
        ["sets:model=gemini-3.7-flash-medium;mode=default; perms:read=once;edit=no;execute=no;"]
    );
    assert_eq!(done, vec![(DoneStatus::Completed, None)]);

    // Stuck in yolo, the run would never be asked anything.
    let (texts, asked, done) = antigravity_permissions(
        AccessMode::Supervised,
        false,
        "yolo-current-reject-mode-",
        Some("Yes"),
    )
    .await;
    assert!(texts.is_empty(), "{texts:?}");
    assert!(asked.is_empty(), "{asked:?}");
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(
        done[0]
            .1
            .as_deref()
            .is_some_and(|error| error.contains("rejected session mode")),
        "{done:?}"
    );
}

#[tokio::test]
async fn devin_spec_drives_the_shared_acp_wire() {
    let devin = AcpHarness::devin().with_executable(fixture_path());
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&devin, request("scenario:happy"), controls).await;
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::SessionStarted { harness, .. } if *harness == HarnessId::Devin
    )));
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "Hello".into()
    }));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn prompt_complete_extension_settles_a_hung_prompt_response() {
    // The grok field hang: `_x.ai/session/prompt_complete` fires (echoing
    // the minted _meta.promptId) but the session/prompt RPC never answers.
    let (controls, _steer, _token) = controls();
    let mut stream = harness()
        .run(request("scenario:prompt-complete-hang"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            let done = matches!(ev, AgentEvent::Done { .. });
            events.push(ev);
            if done {
                break;
            }
        }
        events
    })
    .await
    .expect("notification settled the turn despite the hung RPC");
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "pong".into()
    }));
    assert!(matches!(
        events.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
}

#[tokio::test]
async fn stale_prompt_complete_never_settles_a_newer_turn() {
    let (controls, _steer, _token) = controls();
    let mut stream = harness()
        .run(request("scenario:prompt-complete-stale"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(10), async {
        let mut events = Vec::new();
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            let done = matches!(ev, AgentEvent::Done { .. });
            events.push(ev);
            if done {
                break;
            }
        }
        events
    })
    .await
    .expect("real response settled the turn");
    // Exactly one Done, AFTER the real content — the stale/foreign
    // completions (emitted before the 1s pause) must not have settled first,
    // and must not have marked the turn Interrupted.
    let text = events
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "real answer"))
        .expect("real content precedes the settle");
    let done = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Done { .. }))
        .expect("done");
    assert!(text < done, "{events:?}");
    assert!(matches!(
        &events[done],
        AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        }
    ));
    // Grok-style `_meta` usage on the response is captured.
    assert!(events.contains(&AgentEvent::Usage {
        input_tokens: 9,
        output_tokens: 4,
        cache_read_tokens: None,
        cache_write_tokens: None,
        reasoning_tokens: None,
    }));
}

#[tokio::test]
async fn grok_subagent_lifecycle_tails_the_disk_transcript_into_tagged_events() {
    // The child session's chat_history.jsonl, one level under the sessions
    // root exactly like grok's `<root>/<urlencoded-cwd>/<session-id>/` layout
    // (entry shapes captured from a real 1.0.4 run).
    let tmp = tempfile::tempdir().unwrap();
    let child_dir = tmp.path().join("%2Ftmp").join("sub-1");
    std::fs::create_dir_all(&child_dir).unwrap();
    let history = child_dir.join("chat_history.jsonl");
    std::fs::write(
        &history,
        concat!(
            "{\"type\":\"system\",\"content\":\"You are a Grok Build subagent\"}\n",
            "{\"type\":\"user\",\"content\":[{\"type\":\"text\",\"text\":\"Count the files.\"}],\"prompt_index\":0}\n",
            "{\"type\":\"reasoning\",\"id\":\"rs-1\",\"summary\":[{\"type\":\"summary_text\",\"text\":\"Listing the directory.\"}],\"encrypted_content\":\"opaque\",\"status\":\"completed\"}\n",
            "{\"type\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"id\":\"call-1-0\",\"name\":\"run_terminal_command\",\"arguments\":\"{\\\"command\\\":\\\"ls\\\"}\"}],\"model_id\":\"grok-4.6-build\"}\n",
            "{\"type\":\"tool_result\",\"tool_call_id\":\"call-1-0\",\"content\":\"a.txt\\nb.txt\"}\n",
        ),
    )
    .unwrap();
    // A mid-run append: the tail must pick it up incrementally, before the
    // wire's subagent_finished lands (the fake agent sleeps 1.4s).
    let append_to = history.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(700)).await;
        use std::io::Write as _;
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(append_to)
            .unwrap();
        writeln!(
            f,
            "{{\"type\":\"assistant\",\"content\":\"two files\",\"model_id\":\"grok-4.6-build\"}}"
        )
        .unwrap();
    });

    let (controls, _steer, _token) = controls();
    let harness = harness().with_sessions_root(tmp.path());
    let events = run_to_end(&harness, request("scenario:subagent"), controls).await;

    // The spawn chip is named after the task, claude-driver parity.
    assert!(
        events.iter().any(|e| matches!(
            e,
            AgentEvent::ToolCall { id, call: ToolCall::Unknown { name, .. } }
                if id == "sp1" && name == "Agent: Count files"
        )),
        "{events:?}"
    );

    // Tagged transcript: every wrapped event attributes to the spawn chip,
    // and the disk entries surfaced in order — reasoning, the typed tool
    // call + result, the mid-run append — then the lifecycle Done.
    let tagged: Vec<&AgentEvent> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Subagent {
                parent_tool_use_id,
                event,
            } => {
                assert_eq!(parent_tool_use_id, "sp1", "{events:?}");
                Some(event.as_ref())
            }
            _ => None,
        })
        .collect();
    let pos = |pred: &dyn Fn(&AgentEvent) -> bool| tagged.iter().position(|e| pred(e));
    let reasoning = pos(&|e| {
        matches!(e, AgentEvent::ReasoningDelta { text } if text.starts_with("Listing the directory."))
    })
    .expect("reasoning entry tailed");
    let tool = pos(&|e| {
        matches!(
            e,
            AgentEvent::ToolCall { id, call: zeron_proto::ToolCall::Exec { command, .. } }
                if id == "call-1-0" && command == "ls"
        )
    })
    .expect("tool call typed from disk");
    let result = pos(&|e| {
        matches!(
            e,
            AgentEvent::ToolResult { id, is_error: false, output: Some(o), .. }
                if id == "call-1-0" && o.contains("a.txt")
        )
    })
    .expect("tool result tailed");
    let text =
        pos(&|e| matches!(e, AgentEvent::TextDelta { text } if text.starts_with("two files")))
            .expect("mid-run append tailed");
    let done = pos(&|e| {
        matches!(
            e,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        )
    })
    .expect("tagged done from subagent_finished");
    assert!(
        reasoning < tool && tool < result && result < text && text < done,
        "{tagged:?}"
    );
    // The nested spawned update (another parent session) bound nothing —
    // every wrapped event attributed to sp1 (the assert in the filter) — and
    // the parent's own turn settled cleanly with its single untagged Done.
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[cfg(unix)]
fn devin_fixture() -> (tempfile::TempDir, AcpHarness) {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("devin.py");
    std::fs::write(
        &script,
        r#"#!/usr/bin/env python3
import json, pathlib, sys, threading, time
root = pathlib.Path(__file__).parent

def emit(frame):
    print(json.dumps(dict(jsonrpc='2.0', **frame)), flush=True)

def config(model):
    return [{'id':'model', 'category':'model', 'type':'select',
             'currentValue':'gpt-old', 'options':[{'value':model, 'name':model}]}]

if sys.argv[1:] == ['models', 'list', '--format', 'json']:
    with (root / 'probes').open('a') as f: f.write('probe\n')
    state = (root / 'state').read_text()
    if state == 'hang': time.sleep(60)
    if state == 'error':
        print('account unavailable', file=sys.stderr)
        sys.exit(1)
    time.sleep(0.1)
    print(json.dumps({'families':[{'variants':[{'model_uid':state, 'label':state}]}]}))
    sys.exit(0)
assert sys.argv[1:] == ['acp'], sys.argv
selected = None

def refresh():
    # An unrelated session must not satisfy the requested-model wait.
    emit({'method':'session/update', 'params':{'sessionId':'other', 'update':{
        'sessionUpdate':'config_option_update', 'configOptions':config('gpt-new')}}})
    time.sleep(0.1)
    (root / 'refreshed').touch()
    emit({'method':'session/update', 'params':{'sessionId':'s-1', 'update':{
        'sessionUpdate':'config_option_update', 'configOptions':config('gpt-new')}}})

for line in sys.stdin:
    req = json.loads(line)
    method = req.get('method')
    result = {}
    if method == 'initialize': result = {'protocolVersion':1, 'agentCapabilities':{}}
    elif method == 'session/new':
        result = {'sessionId':'s-1', 'configOptions':config('gpt-old')}
    elif method == 'session/set_config_option':
        selected = req['params']['value']
        assert (root / 'refreshed').exists(), 'selected before own session refreshed'
        if (root / 'state').read_text() == 'reject':
            emit({'id':req['id'], 'error':{'code':-32602, 'message':'model unavailable'}})
            continue
        assert selected == 'gpt-new', selected
    elif method == 'session/prompt':
        (root / 'prompted').write_text(selected or 'default')
        result = {'stopReason':'end_turn'}
    early = (root / 'state').read_text() == 'early'
    if method == 'session/new' and early: refresh()
    emit({'id':req['id'], 'result':result})
    if method == 'session/new' and not early: threading.Thread(target=refresh, daemon=True).start()
    if method == 'session/prompt': break
"#,
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(dir.path().join("state"), "gpt-old").unwrap();
    let harness = AcpHarness::devin().with_executable(script);
    (dir, harness)
}

#[cfg(unix)]
#[tokio::test]
async fn devin_models_refresh_between_calls_and_coalesce_overlapping_probes() {
    let (dir, harness) = devin_fixture();
    let (first, overlap) = tokio::join!(harness.models(), harness.models());
    assert_eq!(first.unwrap()[0].id, "gpt-old");
    assert_eq!(overlap.unwrap()[0].id, "gpt-old");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("probes"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    std::fs::write(dir.path().join("state"), "gpt-new").unwrap();
    assert_eq!(harness.models().await.unwrap()[0].id, "gpt-new");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("probes"))
            .unwrap()
            .lines()
            .count(),
        2
    );
}

#[cfg(unix)]
#[tokio::test]
async fn devin_discovery_errors_and_timeouts_retain_last_good_then_recover() {
    let (dir, harness) = devin_fixture();
    let harness = harness.with_model_discovery_timeout(Duration::from_millis(500));
    assert_eq!(harness.models().await.unwrap()[0].id, "gpt-old");
    std::fs::write(dir.path().join("state"), "error").unwrap();
    assert_eq!(harness.models().await.unwrap()[0].id, "gpt-old");
    std::fs::write(dir.path().join("state"), "hang").unwrap();
    assert_eq!(harness.models().await.unwrap()[0].id, "gpt-old");
    std::fs::write(dir.path().join("state"), "gpt-new").unwrap();
    assert_eq!(harness.models().await.unwrap()[0].id, "gpt-new");
}

#[cfg(unix)]
#[tokio::test]
async fn devin_waits_for_refreshed_variant_before_prompting() {
    let (dir, harness) = devin_fixture();
    let (controls, _steer, _token) = controls();
    let mut req = request("Say hello");
    req.model = Some("gpt-new".into());
    let events = run_to_end(&harness, req, controls).await;
    assert_eq!(
        dones(&events),
        vec![(DoneStatus::Completed, None)],
        "{events:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("prompted")).unwrap(),
        "gpt-new"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn devin_rejected_model_never_prompts_with_a_different_model() {
    let (dir, harness) = devin_fixture();
    std::fs::write(dir.path().join("state"), "reject").unwrap();
    let (controls, _steer, _token) = controls();
    let mut req = request("Say hello");
    req.model = Some("gpt-new".into());
    let events = run_to_end(&harness, req, controls).await;
    assert!(
        dones(&events)
            .iter()
            .any(|(status, error)| *status == DoneStatus::Errored
                && error
                    .as_deref()
                    .is_some_and(|e| e.contains("model unavailable"))),
        "{events:?}"
    );
    assert!(!dir.path().join("prompted").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn devin_keeps_model_refresh_that_precedes_session_response() {
    let (dir, harness) = devin_fixture();
    std::fs::write(dir.path().join("state"), "early").unwrap();
    let (controls, _steer, _token) = controls();
    let mut req = request("Say hello");
    req.model = Some("gpt-new".into());
    let events = run_to_end(&harness, req, controls).await;
    assert_eq!(
        dones(&events),
        vec![(DoneStatus::Completed, None)],
        "{events:?}"
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("prompted")).unwrap(),
        "gpt-new"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn devin_missing_variant_is_bounded_and_never_prompts() {
    let (dir, harness) = devin_fixture();
    let harness = harness.with_handshake_timeout(Duration::from_millis(300));
    let (controls, _steer, _token) = controls();
    let mut req = request("Say hello");
    req.model = Some("gpt-missing".into());
    let events = run_to_end(&harness, req, controls).await;
    assert!(
        dones(&events)
            .iter()
            .any(|(status, _)| *status == DoneStatus::Errored),
        "{events:?}"
    );
    assert!(!dir.path().join("prompted").exists());
}

#[test]
fn antigravity_sign_in_preserves_relative_home_auth_in_a_separate_process() {
    let parent_cwd = tempfile::tempdir().unwrap();
    let child_home = tempfile::tempdir().unwrap();
    let gemini_home = child_home.path().join("relative-gemini-home");
    let settings = gemini_home.join("antigravity-acp");
    std::fs::create_dir_all(&settings).unwrap();
    std::fs::write(
        settings.join("settings.json"),
        r#"{"auth":{"type":"oauth-business"}}"#,
    )
    .unwrap();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "antigravity_auth_path_subprocess", "--nocapture"])
        .current_dir(parent_cwd.path())
        .env("HOME", child_home.path())
        .env("GEMINI_HOME", "relative-gemini-home")
        .env("ZERON_TEST_EXPECTED_GEMINI_HOME", &gemini_home)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[tokio::test]
async fn antigravity_auth_path_subprocess() {
    if std::env::var_os("ZERON_TEST_EXPECTED_GEMINI_HOME").is_none() {
        return;
    }
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fake-antigravity-auth-path.sh");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&fixture, std::fs::Permissions::from_mode(0o755)).unwrap();
    tokio::time::timeout(
        Duration::from_secs(5),
        AcpHarness::antigravity()
            .with_executable(fixture)
            .sign_in(None, |_| {}),
    )
    .await
    .expect("sign-in timed out")
    .expect("configured business sign-in");
}

#[tokio::test]
async fn antigravity_wedge_emits_one_interrupted_done() {
    let (controls, _steer, token) = controls();
    let harness = AcpHarness::antigravity().with_executable(fixture_path());
    let stream = harness
        .run(request("scenario:wedge"), controls)
        .await
        .expect("run starts");
    let events = tokio::time::timeout(Duration::from_secs(6), async move {
        let mut events = Vec::new();
        let mut stream = stream;
        while let Some(ev) = stream.next().await {
            let ev = ev.expect("stream event");
            if matches!(ev, AgentEvent::TextDelta { ref text } if text == "working") {
                token.cancel();
            }
            events.push(ev);
        }
        events
    })
    .await
    .expect("escalation reaped the child in time");
    let dones = dones(&events);
    assert_eq!(dones.len(), 1, "{events:?}");
    assert_eq!(dones[0].0, DoneStatus::Interrupted);
}

#[tokio::test]
async fn antigravity_load_and_prompt_auth_expiry_point_to_sign_in() {
    for resume in [false, true] {
        let workspace = tempfile::Builder::new()
            .prefix("prompt-auth")
            .tempdir()
            .unwrap();
        let mut req = request("hi");
        req.model = None;
        req.cwd = workspace.path().display().to_string();
        req.resume = resume.then(|| "expired-session".into());
        let (controls, _, _) = controls();
        let events = run_to_end(&antigravity_harness(), req, controls).await;
        let done = dones(&events);
        assert_eq!(done.len(), 1, "{events:?}");
        assert_eq!(done[0].0, DoneStatus::Errored);
        assert!(
            done[0]
                .1
                .as_deref()
                .unwrap()
                .contains("Settings → Providers → Antigravity and connect an account"),
            "{events:?}"
        );
    }
}

#[tokio::test]
async fn antigravity_empty_reply_completes_once() {
    let workspace = tempfile::Builder::new()
        .prefix("empty-reply")
        .tempdir()
        .unwrap();
    let mut req = request("hi");
    req.model = None;
    req.cwd = workspace.path().display().to_string();
    let (controls, _, _) = controls();
    let events = run_to_end(&antigravity_harness(), req, controls).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn antigravity_unknown_saved_model_fails_clearly() {
    let events = antigravity_config_sets("unknown-saved-model", None).await;
    let done = dones(&events);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(
        done[0]
            .1
            .as_deref()
            .unwrap()
            .contains("unknown-saved-model")
    );
}

#[tokio::test]
async fn antigravity_spawn_failure_returns_an_error_for_the_engine_to_surface() {
    let workspace = tempfile::tempdir().unwrap();
    let missing = workspace.path().join("missing-acp-server");
    let harness = AcpHarness::antigravity().with_executable(&missing);
    let (controls, _, _) = controls();
    let result = harness.run(request("hi"), controls).await;
    let Err(error) = result else {
        panic!("spawn failure must reach the engine");
    };
    assert!(error.to_string().contains("missing-acp-server"), "{error}");
}

fn lifecycle_fixture() -> AcpHarness {
    AcpHarness::hermes()
        .with_executable(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-lifecycle-acp.sh"),
        )
        .with_graces(Duration::from_millis(100), Duration::from_millis(150))
}

#[tokio::test]
async fn acp_crash_reports_status_and_stderr_once() {
    for (prompt, status, tail) in [
        ("crash", "exit code 23", "last stderr context"),
        ("signal-crash", "signal 9", "signal context"),
        (
            "inherited-pipe-crash",
            "exit code 25",
            "inherited pipe context",
        ),
    ] {
        let (controls, _steer, _) = controls();
        let events = run_to_end(&lifecycle_fixture(), request(prompt), controls).await;
        let done = dones(&events);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].0, DoneStatus::Errored);
        let error = done[0].1.as_deref().unwrap();
        assert!(error.contains(status) && error.contains(tail), "{error}");
    }
}

/// Only Antigravity's stderr is cut of Google sign-in links' queries: any
/// other ACP agent's crash message keeps those links whole in its stderr
/// tail, which is still secret-redacted (`redact_secrets`) for every ACP
/// harness.
#[tokio::test]
async fn non_antigravity_stderr_keeps_google_links_whole() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-lifecycle-acp.sh");
    let original = std::fs::read_to_string(fixture).unwrap();
    let modified = original.replace(
        "print(\"pi fatal: last stderr context\", ",
        "print(\"pi fatal: last stderr context https://accounts.google.com/v3/signin/continue?plt=KEPTTOKEN\", ",
    );
    assert_ne!(original, modified);
    let server = dir.path().join("server");
    std::fs::write(&server, modified).unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let harness = AcpHarness::hermes()
        .with_executable(&server)
        .with_graces(Duration::from_millis(100), Duration::from_millis(150));
    let (controls, _steer, _) = controls();
    let events = run_to_end(&harness, request("crash"), controls).await;
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    let error = done[0].1.as_deref().unwrap();
    assert!(
        error.contains("exit code 23")
            && error.contains("https://accounts.google.com/v3/signin/continue?plt=KEPTTOKEN"),
        "{error}"
    );
}

#[tokio::test]
async fn acp_idle_crash_then_load_preserves_session() {
    let (ctl, _steer, _) = controls();
    let events = run_to_end(&lifecycle_fixture(), request("idle-crash"), ctl).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
    let session = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::Done { session_id, .. } => session_id.clone(),
            _ => None,
        })
        .unwrap();
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("resumed");
    req.resume = Some(session);
    let events = run_to_end(&lifecycle_fixture(), req, ctl).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
    assert!(events.contains(&AgentEvent::TextDelta {
        text: "reply:resumed".into()
    }));
}

#[tokio::test]
async fn acp_failed_load_announces_lost_context() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("fresh");
    req.resume = Some("missing".into());
    let events = run_to_end(&lifecycle_fixture(), req, ctl).await;
    assert!(events.iter().any(|e| matches!(e, AgentEvent::Error { message } if message.contains("without the conversation so far"))));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn acp_frames_and_model_effort_round_trip() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("frames");
    req.model = Some("mock/model".into());
    req.reasoning = Some(ReasoningLevel::Max);
    let events = run_to_end(&lifecycle_fixture(), req, ctl).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.len() == 1024 * 1024 + 17))
    );
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
    assert_eq!(
        lifecycle_fixture().models().await.unwrap()[0].id,
        "mock/model"
    );
}

#[tokio::test]
async fn acp_error_stop_reason_is_failed() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let events = run_to_end(&lifecycle_fixture(), request("error"), ctl).await;
    assert_eq!(dones(&events)[0].0, DoneStatus::Errored);
}

#[tokio::test]
async fn acp_interrupt_error_and_duplicate_terminal_settle_once() {
    let (ctl, _steer, token) = controls();
    let mut stream = lifecycle_fixture()
        .run(request("interrupt-error"), ctl)
        .await
        .unwrap();
    let events = tokio::time::timeout(Duration::from_secs(5), async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            if matches!(&event, AgentEvent::TextDelta { text } if text == "working") {
                token.cancel();
            }
            events.push(event);
        }
        events
    })
    .await
    .unwrap();
    assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
}

#[tokio::test]
async fn acp_interrupt_kills_tool_process_group() {
    let (ctl, _steer, token) = controls();
    let mut stream = lifecycle_fixture().run(request("tree"), ctl).await.unwrap();
    let mut tree_pids = Vec::new();
    let events = tokio::time::timeout(Duration::from_secs(5), async {
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            if let AgentEvent::TextDelta { text } = &event
                && let Some(pid) = text.strip_prefix("tree:")
            {
                tree_pids.push(pid.parse::<i32>().unwrap());
                token.cancel();
            }
            events.push(event);
        }
        events
    })
    .await
    .unwrap();
    assert_eq!(dones(&events), vec![(DoneStatus::Interrupted, None)]);
    assert_eq!(tree_pids.len(), 2);
    for pid in tree_pids {
        // A zombie awaiting the host reaper is dead; no tool may remain running.
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        assert!(
            stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z"),
            "{stat}"
        );
    }
}

#[tokio::test]
async fn acp_rejected_model_config_keeps_default_and_runs_prompt() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("config-rejected");
    req.model = Some("mock/reject".into());
    let events = run_to_end(&lifecycle_fixture(), req, ctl).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
    assert!(!events.iter().any(|e| matches!(e, AgentEvent::Error { .. })));
}

#[tokio::test]
async fn acp_dropping_stream_terminates_tool_tree() {
    let (ctl, _steer, _) = controls();
    let mut stream = lifecycle_fixture().run(request("tree"), ctl).await.unwrap();
    let mut pids = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while pids.len() < 2 {
            if let AgentEvent::TextDelta { text } = stream.next().await.unwrap().unwrap()
                && let Some(pid) = text.strip_prefix("tree:")
            {
                pids.push(pid.parse::<i32>().unwrap());
            }
        }
    })
    .await
    .unwrap();
    drop(stream);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if pids.iter().all(|pid| {
                let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z")
            }) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("consumer shutdown must terminate the tool tree");
}

#[tokio::test]
async fn antigravity_strips_echoed_background_task_wakeups_from_the_reply() {
    let workspace = tempfile::tempdir().unwrap();
    let mut req = request("echo-wakeup");
    req.model = None;
    req.cwd = workspace.path().display().to_string();
    let (controls, _steer, _token) = controls();
    let events = run_to_end(&antigravity_harness(), req, controls).await;

    let reply: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(reply, "Waiting for the build.\n\n\n\nThe build finished.");
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

fn robust_harness() -> AcpHarness {
    AcpHarness::grok().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
    )
}

#[tokio::test]
async fn noise_and_large_crlf_frame_preserve_the_complete_turn() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("frames");
    req.model = None;
    req.cwd = std::env::temp_dir().display().to_string();
    let events = run_to_end(&robust_harness(), req, ctl).await;
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "x".repeat(2 * 1024 * 1024));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn queued_updates_are_drained_before_completion_under_backpressure() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("burst");
    req.model = None;
    req.cwd = std::env::temp_dir().display().to_string();
    let mut stream = robust_harness().run(req, ctl).await.unwrap();
    // Fill both bounded queues before allowing the consumer to progress.
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut text = String::new();
    let mut completed = false;
    let mut done = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = stream.next().await {
            match event.unwrap() {
                AgentEvent::TextDelta { text: chunk } => {
                    assert!(!completed);
                    text.push_str(&chunk);
                }
                AgentEvent::AssistantMessageCompleted { .. } => completed = true,
                AgentEvent::Done { status, .. } => {
                    assert_eq!(status, DoneStatus::Completed);
                    assert_eq!(text, (0..300).map(|i| format!("{i},")).collect::<String>());
                    done += 1;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(completed);
    assert_eq!(done, 1);
}

#[tokio::test]
async fn foreign_notifications_and_permissions_cannot_affect_parent_turn() {
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("foreign");
    req.model = None;
    req.cwd = std::env::temp_dir().display().to_string();
    let events = run_to_end(&robust_harness(), req, ctl).await;
    let text: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "foreign permission rejected");
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

#[tokio::test]
async fn cancel_watchdog_ignores_late_settlement_for_all_acp_specs() {
    for adapter in [
        AcpHarness::grok(),
        AcpHarness::devin(),
        AcpHarness::antigravity(),
    ] {
        let adapter = adapter
            .with_executable(
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
            )
            .with_graces(Duration::from_millis(50), Duration::from_millis(50));
        for scenario in ["wedge", "late-settle"] {
            let (ctl, _steer, token) = controls();
            let mut req = request(scenario);
            req.model = None;
            req.cwd = std::env::temp_dir().display().to_string();
            let mut stream = adapter.run(req, ctl).await.unwrap();
            let mut events = Vec::new();
            tokio::time::timeout(Duration::from_secs(5), async {
                while let Some(event) = stream.next().await {
                    let event = event.unwrap();
                    if matches!(&event, AgentEvent::TextDelta { text } if text == "ready") {
                        token.cancel();
                    }
                    assert!(
                        !matches!(event, AgentEvent::Usage { .. }),
                        "late usage in {scenario}"
                    );
                    events.push(event);
                }
            })
            .await
            .unwrap();
            assert_eq!(
                dones(&events),
                vec![(DoneStatus::Interrupted, None)],
                "{scenario}"
            );
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dropping_idle_stream_reaps_warm_adapter() {
    let (ctl, _steer, _) = controls();
    let mut req = request("idle-pid");
    req.model = None;
    req.cwd = std::env::temp_dir().display().to_string();
    let adapter =
        robust_harness().with_graces(Duration::from_millis(50), Duration::from_millis(50));
    let mut stream = adapter.run(req, ctl).await.unwrap();
    let mut pid = None;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = stream.next().await {
            match event.unwrap() {
                AgentEvent::TextDelta { text } => pid = Some(text.parse::<u32>().unwrap()),
                AgentEvent::Done { .. } => break,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    let path = PathBuf::from(format!("/proc/{}", pid.unwrap()));
    assert!(path.exists(), "mailbox keeps the idle adapter warm");
    drop(stream);
    tokio::time::timeout(Duration::from_secs(2), async {
        while path.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("dropped consumer reaps the idle child");
}

#[tokio::test]
async fn antigravity_stdout_sign_in_and_sibling_environment_on_every_spawn() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let server = dir.path().join("server");
    let sibling = dir.path().join("localharness_external");
    std::fs::write(&sibling, "fixture").unwrap();
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh");
    let original = std::fs::read_to_string(fixture).unwrap();
    let modified = original.replace(
        "printf 'Sign in here: https://accounts.google.com/o/oauth2/auth?client_id=fake\\n' >&2",
        "printf 'Open the following link to authenticate the ACP server: https://accounts.google.com/o/oauth2/auth?client_id=fake\\n'",
    );
    assert_ne!(original, modified);
    let checks = format!(
        "[ \"$ANTIGRAVITY_HARNESS_PATH\" = '{}' ] || exit 3\n[ \"$PYTHONUNBUFFERED\" = 1 ] || exit 4\n",
        sibling.display(),
    );
    std::fs::write(
        &server,
        modified.replacen("#!/bin/sh\n", &format!("#!/bin/sh\n{checks}"), 1),
    )
    .unwrap();
    std::fs::set_permissions(&server, std::fs::Permissions::from_mode(0o755)).unwrap();
    let harness = AcpHarness::antigravity().with_executable(&server);
    let seen: std::sync::Arc<std::sync::Mutex<Vec<SignInProgress>>> = Default::default();
    let recorder = seen.clone();
    harness
        .sign_in(None, move |p| recorder.lock().unwrap().push(p))
        .await
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        vec![SignInProgress::OpenBrowser(
            "https://accounts.google.com/o/oauth2/auth?client_id=fake".into(),
        )]
    );
    harness.sign_out().await.unwrap();
    assert!(!harness.models().await.unwrap().is_empty());
    assert!(!harness.commands().await.unwrap().is_empty());
    let (ctl, _steer, _) = controls();
    let mut req = request("hello");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    assert_eq!(
        dones(&run_to_end(&harness, req, ctl).await),
        vec![(DoneStatus::Completed, None)]
    );
}

async fn acp_boundary_steer(scenario: &str, trigger_on_done: bool) {
    let adapter = AcpHarness::devin().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-robust-acp.py"),
    );
    let (ctl, steer, _) = controls();
    let mut steer = Some(steer);
    let mut req = request(scenario);
    req.model = None;
    req.cwd = std::env::temp_dir().display().to_string();
    let mut stream = adapter.run(req, ctl).await.unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            let trigger = if trigger_on_done {
                matches!(event, AgentEvent::Done { .. })
            } else {
                matches!(&event, AgentEvent::TextDelta { text } if text == "first")
            };
            if trigger && let Some(sender) = steer.take() {
                sender
                    .send(zeron_harness::SteerMessage {
                        prompt: "second".into(),
                        prompt_prefix: None,
                        message_id: None,
                        attachments: Vec::new(),
                        config: None,
                        non_preemptive: false,
                    })
                    .await
                    .unwrap();
            }
            events.push(event);
        }
    })
    .await
    .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, AgentEvent::TextDelta { text } if text == "second"))
            .count(),
        1
    );
    let second_text = events
        .iter()
        .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "second"))
        .unwrap();
    if trigger_on_done {
        // Idle between turns: the steer is simply the next turn.
        assert_eq!(dones(&events), vec![(DoneStatus::Completed, None); 2]);
        let first_done = events
            .iter()
            .position(|e| matches!(e, AgentEvent::Done { .. }))
            .unwrap();
        assert!(first_done < second_text);
    } else {
        // Mid-turn: the steer preempts (here the turn ended first anyway) and
        // continues the run behind a Steered boundary — one run, one Done.
        assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
        let steered = events
            .iter()
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .expect("steer boundary");
        assert!(steered < second_text);
    }
}

#[tokio::test]
async fn acp_without_steering_extension_queues_live_steer_once() {
    acp_boundary_steer("steer-live", false).await;
}

#[tokio::test]
async fn acp_without_steering_extension_dispatches_idle_steer_immediately() {
    acp_boundary_steer("steer-idle", true).await;
}

#[test]
fn antigravity_detection_and_missing_server_never_install() {
    use std::os::unix::fs::PermissionsExt;
    for scenario in [
        "cli-only",
        "partial",
        "server",
        "par",
        "exe",
        "override",
        "invalid-override",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let name = match scenario {
            "server" => "agy_acp_server",
            "par" => "agy_acp_server.par",
            "exe" => "agy_acp_server.exe",
            "override" => "custom-server",
            _ => "agy",
        };
        let exe = bin.join(name);
        std::fs::write(&exe, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let adapters = dir.path().join("adapters");
        if scenario == "partial" {
            let partial = adapters.join("antigravity-acp/1.5.2");
            std::fs::create_dir_all(&partial).unwrap();
            std::fs::write(partial.join("agy_acp_server.par"), "incomplete").unwrap();
        }
        let mut child = std::process::Command::new(std::env::current_exe().unwrap());
        child
            .args(["--exact", "antigravity_detection_subprocess", "--nocapture"])
            .env("HOME", dir.path())
            .env("PATH", &bin)
            .env("SHELL", "/nonexistent-shell")
            .env("ZERON_ADAPTERS_DIR", &adapters)
            .env("ZERON_TEST_DETECTION", scenario)
            .env_remove("ANTIGRAVITY_ACP_EXECUTABLE");
        if scenario == "override" {
            child.env("ANTIGRAVITY_ACP_EXECUTABLE", &exe);
        }
        if scenario == "invalid-override" {
            child.env("ANTIGRAVITY_ACP_EXECUTABLE", bin.join("missing"));
        }
        let output = child.output().unwrap();
        assert!(
            output.status.success(),
            "{scenario}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!adapters.join(".tmp-antigravity-acp-1.5.2").exists());
    }
}

#[tokio::test]
async fn antigravity_detection_subprocess() {
    let Ok(scenario) = std::env::var("ZERON_TEST_DETECTION") else {
        return;
    };
    let harness = AcpHarness::antigravity();
    let installed = matches!(scenario.as_str(), "server" | "par" | "exe" | "override");
    assert_eq!(harness.installed(), installed);
    if installed {
        assert!(harness.resolve_program(false).await.is_ok());
        return;
    }
    for block in [false, true] {
        assert!(matches!(
            harness.resolve_program(block).await,
            Err(HarnessError::NotInstalled(_))
        ));
    }
    assert!(matches!(
        harness.models().await,
        Err(HarnessError::NotInstalled(_))
    ));
    assert!(matches!(
        harness.commands().await,
        Err(HarnessError::NotInstalled(_))
    ));
    assert!(matches!(
        harness
            .sign_in(None, |_| panic!("no sign-in progress when missing"))
            .await,
        Err(HarnessError::NotInstalled(_))
    ));
    let (ctl, _, _) = controls();
    assert!(matches!(
        harness.run(request("hello"), ctl).await,
        Err(HarnessError::NotInstalled(_))
    ));
    let adapters = PathBuf::from(std::env::var_os("ZERON_ADAPTERS_DIR").unwrap());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        std::fs::read_dir(adapters)
            .map(|entries| entries
                .map(Result::unwrap)
                .all(|entry| entry.file_name() == "antigravity-acp"))
            .unwrap_or(true)
    );
}

#[tokio::test]
async fn mcp_injection_all_acp_harnesses_new_resume_and_fallback() {
    for harness in [
        AcpHarness::grok(),
        AcpHarness::devin(),
        AcpHarness::hermes(),
        AcpHarness::antigravity(),
    ] {
        let harness = harness.with_executable(fixture_path());
        for resume in [None, Some("mcp-loaded"), Some("load-fail")] {
            let mut req = request("scenario:mcp");
            req.model = None;
            req.resume = resume.map(str::to_owned);
            req.mcp = Some(zeron_proto::McpServer {
                name: "zeron".into(),
                command: "/path with spaces/zeron".into(),
                args: vec!["mcp".into()],
                env: [
                    ("ZERON_CHAT_ID".into(), "origin-chat".into()),
                    ("ZERON_IPC_PORT".into(), "27699".into()),
                ]
                .into(),
                ..Default::default()
            });
            let (controls, _steer, _token) = controls();
            let mut stream = harness.run(req, controls).await.unwrap();
            let events = tokio::time::timeout(Duration::from_secs(10), async {
                let mut events = Vec::new();
                while let Some(event) = stream.next().await {
                    let event = event.unwrap();
                    let done = matches!(event, AgentEvent::Done { .. });
                    events.push(event);
                    if done {
                        break;
                    }
                }
                events
            })
            .await
            .unwrap_or_else(|_| panic!("{:?} {resume:?} timed out", harness.id()));

            assert!(
                events.contains(&AgentEvent::TextDelta {
                    text: "mcp configured".into()
                }),
                "{:?} {resume:?}: {events:?}",
                harness.id()
            );
        }
    }
}

#[tokio::test]
async fn all_acp_harnesses_use_project_scoped_session_command_updates() {
    for h in [
        AcpHarness::devin(),
        AcpHarness::grok(),
        AcpHarness::hermes(),
        AcpHarness::antigravity(),
    ] {
        let h = h.with_executable(fixture_path());
        for name in ["project-a", "project-b"] {
            let cwd = tempfile::tempdir().unwrap();
            std::fs::write(cwd.path().join(".command-fixture"), name).unwrap();
            let commands = h
                .commands_for(&cwd.path().canonicalize().unwrap())
                .await
                .unwrap();
            assert_eq!(commands.len(), 1, "{:?}", h.id());
            assert_eq!(commands[0].name, name, "{:?}", h.id());
        }
    }
}

#[tokio::test]
async fn shared_acp_skills_require_explicit_native_command_classification() {
    use zeron_proto::invocation::{Invocation, harness_prompt};
    for h in [
        AcpHarness::devin(),
        AcpHarness::grok(),
        AcpHarness::hermes(),
        AcpHarness::antigravity(),
    ] {
        let h = h.with_executable(fixture_path());
        let cwd = tempfile::tempdir().unwrap();
        let skill_dir = cwd.path().join(".agents/skills/zeron-fixture-review");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(skill_dir.join("SKILL.md"), "---\nname: zeron-fixture-review\ndescription: Review changes\n---\nReview the changes.").unwrap();
        let command_name = "zeron-fixture-review";
        std::fs::write(cwd.path().join(".command-fixture"), command_name).unwrap();
        let skills = h
            .skills(&cwd.path().canonicalize().unwrap())
            .await
            .unwrap()
            .unwrap();
        let skill = skills
            .into_iter()
            .find(|s| s.name == "zeron-fixture-review")
            .unwrap();
        assert!(skill.command.is_none());
        let invocation = Invocation::Skill {
            name: skill.name,
            path: skill.path,
            command: skill.command,
        };
        assert_eq!(
            harness_prompt(&format!("{} inspect tests", invocation.link()), h.id()),
            format!("Use the skill {} inspect tests", invocation.prompt_text())
        );
    }
}

#[tokio::test]
async fn a_stopped_turn_keeps_the_agent_for_the_next_prompt() {
    use zeron_harness::TurnControl;
    let (mut controls, steer, _token) = controls();
    let turn = TurnControl::default();
    controls.turn = turn.clone();
    assert!(harness().stops_turn_in_place());
    let mut stream = harness()
        .run(request("scenario:stop-in-place"), controls)
        .await
        .expect("run starts");
    async fn next_event(
        stream: &mut futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
    ) -> Option<AgentEvent> {
        tokio::time::timeout(Duration::from_secs(10), stream.next())
            .await
            .expect("event in time")
            .map(|r| r.expect("stream event"))
    }
    loop {
        match next_event(&mut stream).await {
            Some(AgentEvent::TextDelta { text }) if text == "working" => break,
            Some(_) => {}
            None => panic!("stream ended before the turn streamed"),
        }
    }
    turn.stop_turn();
    loop {
        match next_event(&mut stream).await {
            Some(AgentEvent::Done { status, .. }) => {
                assert_eq!(status, DoneStatus::Interrupted);
                break;
            }
            Some(_) => {}
            None => panic!("a stopped turn must not end the agent's stream"),
        }
    }
    // Sent right after the stop: our own turn's tail is not an unowned
    // turn, so no second `session/cancel` precedes this prompt.
    steer.send(SteerMessage::text("carry on")).await.unwrap();
    let mut resumed = Vec::new();
    loop {
        match next_event(&mut stream).await {
            Some(done @ AgentEvent::Done { .. }) => {
                resumed.push(done);
                break;
            }
            Some(event) => resumed.push(event),
            None => panic!("stream ended before the next turn finished"),
        }
    }
    assert!(resumed.contains(&AgentEvent::TextDelta {
        text: "resumed".into()
    }));
    assert!(matches!(
        resumed.last(),
        Some(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    ));
    drop(steer);
    assert!(next_event(&mut stream).await.is_none());
}

#[tokio::test]
async fn fx_selects_models_and_enforces_policy_on_new_and_loaded_sessions() {
    let harness = AcpHarness::fx().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-fx.py"),
    );
    let models = harness.models().await.unwrap();
    assert_eq!(
        models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        vec!["model-a", "model-b"]
    );
    for resume in [None, Some("fx-session".to_string())] {
        let mut req = request("hello");
        req.model = Some("model-b".into());
        req.resume = resume;
        req.auto_approve = false;
        req.access = AccessMode::Supervised;
        let (control, sender, _) = controls();
        drop(sender);
        let events = run_to_end(&harness, req, control).await;
        assert!(events.iter().any(|e| matches!(
            e,
            AgentEvent::Done {
                status: DoneStatus::Completed,
                ..
            }
        )));
    }
}

#[tokio::test]
async fn fx_rejected_model_never_falls_back_to_another_model() {
    let harness = AcpHarness::fx().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-fx.py"),
    );
    let mut req = request("hello");
    req.model = Some("rejected-model".into());
    let (control, sender, _) = controls();
    drop(sender);
    let stream = harness.run(req, control).await.unwrap();
    let events = stream.collect::<Vec<_>>().await;
    assert!(events.iter().any(|event| matches!(
        event,
        Ok(AgentEvent::Done {
            status: DoneStatus::Errored,
            ..
        })
    )));
    assert!(!events.iter().any(|event| matches!(
        event,
        Ok(AgentEvent::Done {
            status: DoneStatus::Completed,
            ..
        })
    )));
}

#[tokio::test]
async fn fx_permissions_follow_zeron_access_mode() {
    for (access, answer, expected, question_count) in [
        (AccessMode::Supervised, Some("No"), "deny", 1),
        (AccessMode::Supervised, Some("Yes"), "allow", 1),
        (AccessMode::FullAccess, Some("No"), "allow", 0),
    ] {
        let harness = AcpHarness::fx().with_executable(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-fx.py"),
        );
        let mut req = request("permission");
        req.model = Some("model-b".into());
        req.auto_approve = false;
        req.access = access;
        let (control, asked) = answering_controls(answer);
        let events = run_to_end(&harness, req, control).await;
        assert_eq!(asked.lock().unwrap().len(), question_count);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, AgentEvent::TextDelta { text } if text == expected))
        );
    }
}

/// A capped Auto request must fail before executable resolution or spawn,
/// even when the selected agent only advertises full access.
#[tokio::test]
async fn auto_without_a_safe_fallback_refuses_before_launch() {
    let (_, capped, _) = zeron_proto::cap_access(
        (SandboxLevel::WorkspaceWrite, AccessMode::FullAccess),
        (SandboxLevel::WorkspaceWrite, AccessMode::Auto),
    );
    let req = RunRequest {
        auto_approve: false,
        access: capped,
        ..request("must not run")
    };
    for agent in [
        AcpHarness::grok(),
        AcpHarness::devin(),
        AcpHarness::hermes(),
    ] {
        let agent = agent.with_executable(PathBuf::from("/nonexistent/auto-must-not-launch"));
        assert!(!agent.reconfigures_in_place(&req, &req));
        let (controls, _sender, _token) = controls();
        match agent.run(req.clone(), controls).await {
            Err(HarnessError::Protocol(message)) => {
                assert!(message.contains("cannot run in Auto"), "{message}");
                assert!(
                    message.contains("explicitly select Full access"),
                    "{message}"
                );
            }
            Err(error) => panic!("access must be checked before launch: {error}"),
            Ok(_) => panic!("unsupported Auto started a run"),
        }
    }
    // Supported stricter fallbacks remain usable, and explicit full access
    // retains the legacy auto_approve behavior.
    let edits = RunRequest {
        access: AccessMode::AutoAcceptEdits,
        ..req.clone()
    };
    assert!(AcpHarness::antigravity().reconfigures_in_place(&req, &edits));
    let explicit = RunRequest {
        auto_approve: true,
        ..req
    };
    let full = RunRequest {
        auto_approve: false,
        access: AccessMode::FullAccess,
        ..explicit.clone()
    };
    assert!(AcpHarness::devin().reconfigures_in_place(&full, &explicit));
}

// ---------------------------------------------------------------------------
// Steer preemption (agents without a working `_session/steering` extension):
// `tests/fixtures/fake-preempt-acp.py`, whose log counts what each process
// received.
// ---------------------------------------------------------------------------

/// Committed executable (100755), so running the tests never dirties the
/// worktree.
fn preempt_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-preempt-acp.py")
}

fn registry_agent() -> AcpHarness {
    let agent = zeron_proto::RegistryAgent::new("example-agent").unwrap();
    AcpHarness::registry(agent, "Example")
}

struct PreemptRun {
    events: Vec<AgentEvent>,
    /// What the fake agent received, in order: `new`, `load`, `prompt`
    /// (with its text), `cancel` (with whether a tool was open), `steering`.
    log: Vec<serde_json::Value>,
    elapsed: Duration,
}

impl PreemptRun {
    fn received(&self, event: &str) -> Vec<&serde_json::Value> {
        self.log.iter().filter(|e| e["event"] == event).collect()
    }

    fn prompts(&self) -> Vec<String> {
        self.received("prompt")
            .iter()
            .map(|e| e["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn steered(&self) -> usize {
        self.events
            .iter()
            .filter(|e| matches!(e, AgentEvent::Steered { .. }))
            .count()
    }

    fn position(&self, pred: impl Fn(&AgentEvent) -> bool) -> Option<usize> {
        self.events.iter().position(pred)
    }
}

/// What a [`PreemptStage`] does once its trigger matches.
enum StageAct<'a> {
    /// Sends these steers, all at once, each with whether it is the
    /// system's ([`SteerMessage::non_preemptive`]).
    Steer(&'a [(&'a str, bool)]),
    /// Stops the turn ([`zeron_harness::TurnControl::stop_turn`]).
    Stop,
    /// Stops the turn, and again a moment later, the first stop still
    /// unanswered.
    StopTwice,
    /// Interrupts the run ([`RunControls::interrupt`]).
    Interrupt,
}

/// One stage of a [`staged_preempt_run`]: the event trigger, and what is
/// done at the first event it matches.
type PreemptStage<'a> = (&'a dyn Fn(&AgentEvent) -> bool, StageAct<'a>);

/// Runs `first` against the fake, sends `steers` (all at once) at the first
/// event `trigger` matches, then closes the mailbox and collects the run.
async fn preempt_run(
    harness: AcpHarness,
    first: &str,
    steers: &[&str],
    env: &[(&str, &str)],
    trigger: impl Fn(&AgentEvent) -> bool,
) -> PreemptRun {
    let steers: Vec<(&str, bool)> = steers.iter().map(|text| (*text, false)).collect();
    preempt_run_marked(harness, first, &steers, env, trigger).await
}

/// [`preempt_run`], each steer with whether it is the system's
/// ([`SteerMessage::non_preemptive`]).
async fn preempt_run_marked(
    harness: AcpHarness,
    first: &str,
    steers: &[(&str, bool)],
    env: &[(&str, &str)],
    trigger: impl Fn(&AgentEvent) -> bool,
) -> PreemptRun {
    staged_preempt_run(harness, first, &[(&trigger, StageAct::Steer(steers))], env).await
}

/// Runs `first` against the fake and acts on each stage at the first event
/// its trigger matches after the stage before it fired; the mailbox closes
/// with the last one, and the run is collected.
async fn staged_preempt_run(
    harness: AcpHarness,
    first: &str,
    stages: &[PreemptStage<'_>],
    env: &[(&str, &str)],
) -> PreemptRun {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received.jsonl");
    let (mut ctl, steer, token) = controls();
    let turn = zeron_harness::TurnControl::default();
    ctl.turn = turn.clone();
    let mut steer = Some(steer);
    let mut req = request(first);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env
        .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
    for (key, value) in env {
        req.env.insert((*key).into(), (*value).into());
    }
    let started = std::time::Instant::now();
    let mut stream = harness.run(req, ctl).await.expect("run starts");
    let mut events = Vec::new();
    let mut stage = 0;
    let finished = tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            if let Some((trigger, act)) = stages.get(stage)
                && trigger(&event)
                && let Some(sender) = steer.as_ref()
            {
                match act {
                    StageAct::Steer(steers) => {
                        for (text, non_preemptive) in *steers {
                            sender
                                .send(SteerMessage {
                                    non_preemptive: *non_preemptive,
                                    ..SteerMessage::text(*text)
                                })
                                .await
                                .unwrap();
                        }
                    }
                    StageAct::Stop => turn.stop_turn(),
                    StageAct::StopTwice => {
                        turn.stop_turn();
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        turn.stop_turn();
                    }
                    StageAct::Interrupt => token.cancel(),
                }
                stage += 1;
                if stage == stages.len() {
                    steer.take();
                }
            }
            events.push(event);
        }
    })
    .await;
    assert!(finished.is_ok(), "run never ended: {events:?}");
    assert_eq!(stage, stages.len(), "every stage fired: {events:?}");
    let elapsed = started.elapsed();
    let log = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    PreemptRun {
        events,
        log,
        elapsed,
    }
}

fn first_text(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::TextDelta { text } if text.starts_with("working"))
}

fn replied(run: &PreemptRun, text: &str) -> usize {
    let reply = format!("reply:{text}");
    run.events
        .iter()
        .filter(|e| matches!(e, AgentEvent::TextDelta { text } if *text == reply))
        .count()
}

/// Every ACP agent without the extension now steers mid-turn: the steer
/// cancels the generation, the prompt settles `cancelled`, and the steer
/// runs at once in the SAME session and process — one run, one Done, no
/// turn end in between.
#[tokio::test]
async fn a_mid_stream_steer_preempts_and_continues_the_same_session() {
    for harness in [
        AcpHarness::antigravity(),
        AcpHarness::hermes(),
        AcpHarness::fx(),
        AcpHarness::devin(),
        registry_agent(),
    ] {
        let id = harness.id();
        let run = preempt_run(
            harness.with_executable(preempt_fixture()),
            "stream",
            &["steer-one"],
            &[],
            first_text,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{id:?}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 1, "{id:?}");
        assert_eq!(replied(&run, "steer-one"), 1, "{id:?}: {:?}", run.events);
        let steered = run
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .unwrap();
        let reply = run
            .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "reply:steer-one"))
            .unwrap();
        assert!(steered < reply, "{id:?}");
        assert_eq!(run.received("cancel").len(), 1, "{id:?}");
        assert_eq!(run.prompts(), vec!["stream", "steer-one"], "{id:?}");
        assert_eq!(
            run.received("new").len(),
            1,
            "{id:?}: one process, one session"
        );
        assert!(run.received("load").is_empty(), "{id:?}");
        let pids: std::collections::HashSet<_> = run.log.iter().map(|e| e["pid"].clone()).collect();
        assert_eq!(pids.len(), 1, "{id:?}: never restarted");
    }
}

/// A system steer (`non_preemptive`) to an agent without the extension
/// never cancels the generation in progress: it waits for the turn's
/// natural end and runs then, in the same session and process.
#[tokio::test]
async fn a_non_preemptive_steer_waits_for_the_turns_natural_end() {
    for harness in [AcpHarness::antigravity(), AcpHarness::hermes(), registry_agent()] {
        let id = harness.id();
        let run = preempt_run_marked(
            harness.with_executable(preempt_fixture()),
            "stream",
            &[("system-note", true)],
            // About 1.5 s of "working", then the turn ends of itself.
            &[("FAKE_PREEMPT_STREAM_STEPS", "30")],
            first_text,
        )
        .await;
        assert!(
            run.received("cancel").is_empty(),
            "{id:?}: the generation was never cancelled for it: {:?}",
            run.log
        );
        assert_eq!(run.prompts(), vec!["stream", "system-note"], "{id:?}");
        assert_eq!(replied(&run, "system-note"), 1, "{id:?}: {:?}", run.events);
        assert_eq!(
            dones(&run.events).last(),
            Some(&(DoneStatus::Completed, None)),
            "{id:?}: {:?}",
            run.events
        );
        assert_eq!(run.received("new").len(), 1, "{id:?}: one process, one session");
    }
}

/// A system steer sent between turns is simply the next turn: it starts at
/// once, with no cancel, and completes.
#[tokio::test]
async fn a_non_preemptive_steer_between_turns_starts_a_turn_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received.jsonl");
    let (ctl, steer, _token) = controls();
    let mut req = request("stream");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env.insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
    // About 0.5 s of "working", then the first turn ends of itself.
    req.env.insert("FAKE_PREEMPT_STREAM_STEPS".into(), "10".into());
    let mut stream = AcpHarness::antigravity()
        .with_executable(preempt_fixture())
        .run(req, ctl)
        .await
        .expect("run starts");
    async fn next_done(
        stream: &mut futures::stream::BoxStream<'static, Result<AgentEvent, HarnessError>>,
    ) -> Vec<AgentEvent> {
        tokio::time::timeout(Duration::from_secs(10), async {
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
        .expect("the turn ends in time")
    }
    let first = next_done(&mut stream).await;
    assert_eq!(dones(&first), vec![(DoneStatus::Completed, None)], "{first:?}");
    let sent_at = std::time::Instant::now();
    steer
        .send(SteerMessage {
            non_preemptive: true,
            ..SteerMessage::text("system-note")
        })
        .await
        .unwrap();
    let second = next_done(&mut stream).await;
    assert!(
        sent_at.elapsed() < Duration::from_secs(5),
        "started at once: {:?}",
        sent_at.elapsed()
    );
    assert_eq!(dones(&second), vec![(DoneStatus::Completed, None)], "{second:?}");
    assert!(
        second
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text == "reply:system-note")),
        "{second:?}"
    );
    drop(steer);
    let log: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let prompts: Vec<&str> = log
        .iter()
        .filter(|e| e["event"] == "prompt")
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(prompts, ["stream", "system-note"]);
    assert!(
        !log.iter().any(|e| e["event"] == "cancel"),
        "no cancel: {log:?}"
    );
}

/// A member's steer behind a waiting system steer still preempts at once,
/// carrying the system steer with it.
#[tokio::test]
async fn a_member_steer_behind_a_non_preemptive_one_still_preempts() {
    let run = preempt_run_marked(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "stream",
        &[("system-note", true), ("steer-one", false)],
        &[],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.received("cancel").len(), 1, "preempted at once");
    assert_eq!(run.prompts(), vec!["stream", "system-note\n\nsteer-one"]);
    assert!(
        run.elapsed < Duration::from_secs(8),
        "preempted at once, not at the turn's end: {:?}",
        run.elapsed
    );
}

/// A steer arriving while a tool runs never cancels the tool: the cancel
/// goes out the moment the tool closes, before the model writes its reply,
/// and the steer runs at once.
#[tokio::test]
async fn a_steer_during_a_tool_preempts_as_the_tool_closes() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "tool",
        &["steer-one"],
        &[],
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == "t1"),
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    let cancels = run.received("cancel");
    assert_eq!(cancels.len(), 1);
    assert_eq!(
        cancels[0]["toolOpen"], false,
        "the running tool was cancelled"
    );
    let tool_done = run
        .position(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id == "t1"))
        .expect("the tool finished");
    let steered = run
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap();
    assert!(tool_done < steered);
    assert_eq!(replied(&run, "steer-one"), 1);
    assert_eq!(run.prompts(), vec!["tool", "steer-one"]);
}

/// The calls `run` says opened for `id`, and how many results it said.
fn said_for(run: &PreemptRun, id: &str) -> (usize, usize) {
    let calls = run
        .events
        .iter()
        .filter(|e| matches!(e, AgentEvent::ToolCall { id: call, .. } if call == id))
        .count();
    let results = run
        .events
        .iter()
        .filter(|e| matches!(e, AgentEvent::ToolResult { id: result, .. } if result == id))
        .count();
    (calls, results)
}

/// Asserts the steer preempted the first prompt at once (one cancel, one
/// Done, the steer replied to) instead of waiting for its turn to end: the
/// fake's first prompt otherwise runs past the run's 15 s timeout.
fn preempted_at_once(run: &PreemptRun, first: &str) {
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{first}: {:?}",
        run.events
    );
    assert_eq!(run.received("cancel").len(), 1, "{first}");
    assert_eq!(run.prompts(), vec![first, "steer-one"], "{first}");
    assert_eq!(replied(run, "steer-one"), 1, "{first}: {:?}", run.events);
    assert!(
        run.elapsed < Duration::from_secs(8),
        "{first}: preempted at once, not at the turn's end: {:?}",
        run.elapsed
    );
}

/// B132: agy_acp_server 1.3.0 never says a `call_*` `view_file` completed
/// (a subagent's leaks onto the parent too). Each is resolved as it is
/// said, so a steer preempts at once instead of waiting 15 minutes for the
/// turn's end; the reads read as done, never failed.
#[tokio::test]
async fn b132_agy_unclosed_call_reads_never_hold_a_steer() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "agy-read",
        &["steer-one"],
        &[],
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == "call_101"),
    )
    .await;
    preempted_at_once(&run, "agy-read");
    for id in ["call_101", "call_102"] {
        assert_eq!(said_for(&run, id), (1, 1), "{id}: {:?}", run.events);
    }
    assert!(
        !run.events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { is_error: true, .. })),
        "no read reads as failed: {:?}",
        run.events
    );
}

/// B132: a command agy moved to the background stays open on the wire; once
/// the model speaks past it, a waiting steer preempts.
#[tokio::test]
async fn b132_agy_a_backgrounded_command_the_model_spoke_past_preempts() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "agy-background",
        &["steer-one"],
        &[],
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id.ends_with(":5")),
    )
    .await;
    preempted_at_once(&run, "agy-background");
    let steered = run
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap();
    let spoke = run.position(first_text).expect("the model spoke");
    assert!(spoke < steered, "{:?}", run.events);
}

/// B132 Review 1 P1-1 (journal `81aac840` seq 82-87): agy starts one
/// response's calls as they stream in, so commands A and B start, B returns,
/// then C starts and returns while A still runs in the foreground. A steer
/// waiting since A started never cancels it: the cancel goes out only once
/// A itself returns.
#[tokio::test]
async fn b132_agy_a_command_holds_a_steer_through_siblings_that_start_and_return() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "agy-parallel",
        &["steer-one"],
        &[],
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id.ends_with(":5")),
    )
    .await;
    preempted_at_once(&run, "agy-parallel");
    let cancels = run.received("cancel");
    assert_eq!(
        cancels[0]["toolOpen"], false,
        "the steer cancelled A while it ran: {:?}",
        run.log
    );
    let a_ended = run
        .log
        .iter()
        .position(|e| e["event"] == "tool-end")
        .expect("A ended");
    let cancelled = run.log.iter().position(|e| e["event"] == "cancel").unwrap();
    assert!(a_ended < cancelled, "{:?}", run.log);
    let a_done = run
        .position(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id.ends_with(":5")))
        .expect("A returned");
    let c_done = run
        .position(|e| matches!(e, AgentEvent::ToolResult { id, .. } if id.ends_with(":7")))
        .unwrap();
    let steered = run
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap();
    assert!(c_done < a_done && a_done < steered, "{:?}", run.events);
}

/// B132: a shape-only refresh agy sends after a call came back is dropped:
/// it neither opens the call again (a steer still preempts) nor reaches the
/// transcript as a call running again.
#[tokio::test]
async fn b132_agy_a_dangling_refresh_after_a_result_is_dropped() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "agy-dangling",
        &["steer-one"],
        &[],
        |e| matches!(e, AgentEvent::ToolResult { id, .. } if id.ends_with(":5")),
    )
    .await;
    preempted_at_once(&run, "agy-dangling");
    let id = "preempt-session:5";
    assert_eq!(said_for(&run, id), (1, 1), "{:?}", run.events);
    let last_call = run
        .events
        .iter()
        .rposition(|e| matches!(e, AgentEvent::ToolCall { id: call, .. } if call == id))
        .unwrap();
    let result = run
        .position(|e| matches!(e, AgentEvent::ToolResult { id: result, .. } if result == id))
        .unwrap();
    assert!(
        last_call < result,
        "no call after its result: {:?}",
        run.events
    );
}

/// A background command the agent reports `cancelled` (never `completed`)
/// closes at once, as a failure: a steer waiting on it preempts right then,
/// not at the turn's teardown. The fixture says nothing after the cancelled
/// status, so only that status can close the call.
#[tokio::test]
async fn a_cancelled_background_call_closes_and_lets_the_steer_preempt() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "cancelled-tool",
        &["abort"],
        &[],
        |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == "t1"),
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    let closed = run
        .position(|e| matches!(e, AgentEvent::ToolResult { id, is_error: true, .. } if id == "t1"))
        .expect("the cancelled call closed, as a failure");
    let steered = run
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap();
    assert!(closed < steered, "{:?}", run.events);
    let cancels = run.received("cancel");
    assert_eq!(cancels.len(), 1, "{:?}", run.log);
    assert_eq!(
        cancels[0]["toolOpen"], false,
        "the steer cancelled the call while it ran: {:?}",
        run.log
    );
    assert_eq!(replied(&run, "abort"), 1, "{:?}", run.events);
    assert_eq!(run.prompts(), vec!["cancelled-tool", "abort"]);
    assert!(
        run.elapsed < Duration::from_secs(8),
        "the steer waited for the turn's end: {:?}",
        run.elapsed
    );
}

/// Several steers waiting on one preempt go into the session as one prompt,
/// each confirmed by its own Steered boundary — never separate turns.
#[tokio::test]
async fn steers_waiting_on_one_preempt_are_joined() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "stream",
        &["steer-one", "steer-two"],
        &[],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 2);
    assert_eq!(run.received("cancel").len(), 1);
    assert_eq!(run.prompts(), vec!["stream", "steer-one\n\nsteer-two"]);
    assert_eq!(replied(&run, "steer-one\n\nsteer-two"), 1);
}

/// agy_acp_server 1.1.1's wedge: the agent ignores the preempting cancel and
/// never settles the prompt. Past the preempt deadline the turn closes clean
/// (no error) and the process is retired WITHOUT confirming the steers —
/// the engine's steer ledger re-dispatches them into the resumed session
/// (crates/engine/tests/steer_preempt_recovery.rs). Nothing hangs, nothing
/// is sent into the wedged process twice.
#[tokio::test]
async fn a_steer_whose_cancel_is_ignored_retires_the_process_unconfirmed() {
    for first in ["ignore-cancel", "tool-then-ignore"] {
        let trigger: fn(&AgentEvent) -> bool = if first == "ignore-cancel" {
            first_text
        } else {
            |e| matches!(e, AgentEvent::ToolCall { id, .. } if id == "t1")
        };
        let run = preempt_run(
            AcpHarness::antigravity()
                .with_executable(preempt_fixture())
                .with_preempt_timeout(Duration::from_millis(400)),
            first,
            &["steer-one", "steer-two"],
            &[],
            trigger,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{first}: {:?}",
            run.events
        );
        assert_eq!(
            run.steered(),
            0,
            "{first}: steers stay unconfirmed for the engine"
        );
        assert_eq!(replied(&run, "steer-one"), 0);
        assert_eq!(run.received("cancel").len(), 1, "{first}");
        assert_eq!(
            run.prompts(),
            vec![first],
            "{first}: nothing more into the wedge"
        );
        assert!(
            run.elapsed < Duration::from_secs(8),
            "{first}: {:?}",
            run.elapsed
        );
        assert!(
            !run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { .. })),
            "{first}"
        );
    }
}

/// A preempting cancel the agent answers with an error: what is left of the
/// session is unknown, so the steers go to a fresh process like a wedge —
/// unconfirmed, with a clean turn end and no error shown.
#[tokio::test]
async fn a_steer_whose_cancel_errors_the_prompt_retires_the_process_unconfirmed() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "error-on-cancel",
        &["steer-one"],
        &[],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0);
    assert_eq!(run.prompts(), vec!["error-on-cancel"]);
}

/// A media-limit refusal that answers a steer's preempting cancel is the
/// agent refusing the prompt's own input, not a failure the cancel caused:
/// the turn fails visibly in the member's words (never a silent clean close)
/// and the process is retired with the steers unconfirmed.
#[tokio::test]
async fn a_media_limit_refusal_under_a_steers_cancel_fails_the_turn_with_the_steers_unconfirmed() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "media-refusal-on-cancel",
        &["steer-one"],
        &[],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(
            DoneStatus::Errored,
            Some("An attached image is over the 20 MB limit for one image. Attach a smaller one.".to_owned())
        )],
        "{:?}",
        run.events
    );
    assert!(
        !run.events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { .. })),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0);
    assert_eq!(run.prompts(), vec!["media-refusal-on-cancel"]);
    assert_eq!(run.received("cancel").len(), 1);
}

fn usage_frame(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::ContextUsage { .. })
}

/// A steer's preempt that agy answers with its model-API refusal streamed as
/// the reply (B96), settling the prompt `cancelled` or with its own
/// `end_turn`, or answering the cancel with a JSON-RPC error (#43180 N1,
/// never a silent clean close that retires the process with the refusal
/// unseen): the turn fails on the refusal as it would with no steer (an
/// Error, then Done Errored) and the process is retired. The steer is
/// never sent into the process that refused; it stays unconfirmed for the
/// engine, which runs it in a fresh one.
#[tokio::test]
async fn a_refusal_read_at_a_preempt_fails_the_turn_and_sends_no_steer_into_it() {
    for settle in ["cancelled", "end_turn", "error"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &[("FAKE_PREEMPT_REFUSE_SETTLE", settle)],
            usage_frame,
        )
        .await;
        let refused = |e: &str| {
            e.starts_with("Antigravity ended the turn on a provider error")
                && e.contains("Request contains an invalid argument.")
        };
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{settle}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{settle}: {:?}", run.events);
        assert!(
            done[0].1.as_deref().is_some_and(refused),
            "{settle}: {done:?}"
        );
        assert!(
            run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { message } if refused(message))),
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{settle}: the steer stays unconfirmed");
        assert_eq!(replied(&run, "steer-one"), 0, "{settle}");
        assert_eq!(run.received("cancel").len(), 1, "{settle}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel"],
            "{settle}: nothing more into the process that refused"
        );
    }
}

/// #46456 M1: the two answers `refused_under_cancel_err` sets aside even
/// with agy's refusal streamed ahead of them, as each says more than the
/// streamed words. A media-limit refusal answering the steer's preempting
/// cancel fails the turn in the member's words (no Error for the refusal,
/// never retired clean). A sign-in error (-32000) answering it is retired
/// like any other cancel error where that is safe (a clean turn end, the
/// steer unconfirmed, the fresh process meeting the sign-in at setup), and
/// fails the turn on the sign-in error where it is not (no restore). Either
/// way the refusal's words are never the turn's error and the steer never
/// goes into the process that refused.
#[tokio::test]
async fn a_media_or_sign_in_answer_to_a_preempt_outranks_a_streamed_refusal() {
    let refused = |e: &str| e.contains("Request contains an invalid argument.");
    for (settle, no_restore) in [
        ("media", false),
        ("media", true),
        ("auth", false),
        ("auth", true),
    ] {
        let mut env = vec![("FAKE_PREEMPT_REFUSE_SETTLE", settle)];
        if no_restore {
            env.push(("FAKE_PREEMPT_NO_RESTORE", "1"));
        }
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &env,
            usage_frame,
        )
        .await;
        let case = format!("{settle} (no restore: {no_restore})");
        let done = dones(&run.events);
        match (settle, no_restore) {
            ("media", _) => assert_eq!(
                done,
                vec![(
                    DoneStatus::Errored,
                    Some(
                        "An attached image is over the 20 MB limit for one image. Attach a smaller one."
                            .to_owned()
                    )
                )],
                "{case}: {:?}",
                run.events
            ),
            ("auth", false) => assert_eq!(
                done,
                vec![(DoneStatus::Completed, None)],
                "{case}: retired clean: {:?}",
                run.events
            ),
            _ => assert_eq!(
                done,
                vec![(
                    DoneStatus::Errored,
                    Some(
                        "Antigravity isn't signed in. Open Settings → Providers → Antigravity and connect an account."
                            .to_owned()
                    )
                )],
                "{case}: fails on the sign-in error: {:?}",
                run.events
            ),
        }
        assert!(
            !done.iter().any(|(_, e)| e.as_deref().is_some_and(refused)),
            "{case}: the refusal is never the turn's error: {done:?}"
        );
        assert!(
            !run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { .. })),
            "{case}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{case}: the steer stays unconfirmed");
        assert_eq!(replied(&run, "steer-one"), 0, "{case}");
        assert_eq!(run.received("cancel").len(), 1, "{case}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel"],
            "{case}: nothing more into the process that refused"
        );
    }
}

/// agy streams its usage-limit banner (caught, kept out of the transcript)
/// and then never answers the steer's preempting cancel. Past the preempt
/// deadline the turn fails on the banner, as the prompt's response would
/// have said, so the hub hears of the exhausted grant and rotates it, rather
/// than a clean end that drops the banner unseen. The steer stays
/// unconfirmed and nothing more goes into the wedge.
#[tokio::test]
async fn a_banner_caught_before_an_unanswered_preempt_fails_the_turn_on_it() {
    let run = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(1000)),
        "banner-wedge",
        &["steer-one"],
        &[],
        usage_frame,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{:?}", run.events);
    assert!(
        done[0]
            .1
            .as_deref()
            .is_some_and(|e| e.starts_with("Usage Limit Reached")
                && e.ends_with("reset in 51 minutes, 9 seconds.")),
        "{done:?}"
    );
    assert!(
        !transcript_text(&run.events).contains("Usage Limit"),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0);
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(
        run.prompts(),
        vec!["banner-wedge"],
        "nothing more into the wedge"
    );
    assert!(run.elapsed < Duration::from_secs(8), "{:?}", run.elapsed);
}

/// agy's words for an MCP server whose start a `session/cancel` aborted
/// (#31717): what our own preempting cancel draws when it reaches
/// agy_acp_server while it is still starting the session's MCP servers.
const MCP_CANCELLED: &str = "The MCP server 'dia' failed to initialize: context canceled. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

/// The same words for a server that failed for a cause of its own.
const MCP_EOF: &str = "The MCP server 'dia' failed to initialize: EOF. Fix the MCP server, or remove it from your configuration and start a new session, to continue.";

/// Every pid the fake logged under: one process, or several.
fn pids(run: &PreemptRun) -> std::collections::BTreeSet<i64> {
    run.log.iter().filter_map(|e| e["pid"].as_i64()).collect()
}

/// #31717: a steer's preempt reaches agy while it is still starting the
/// session's MCP servers, and agy answers with the aborted start (`context
/// canceled`) as its reply, settling `cancelled` or `end_turn`. That is our
/// own cancel, not a broken server: the turn continues with the steer in
/// the same process (no Error, no MCP failure for the engine to cool a
/// healthy server down on, never retired), the caught words are never
/// shown, the steer is confirmed once, and no stray cancel is read into
/// the steer's prompt (it is answered, not sent again).
#[tokio::test]
async fn a_preempt_that_aborts_agys_mcp_start_continues_with_the_steer() {
    for settle in ["cancelled", "end_turn"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
            ],
            usage_frame,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{settle}: {:?}",
            run.events
        );
        assert!(
            !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "{settle}: {:?}",
            run.events
        );
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{settle}: the aborted start is never shown: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 1, "{settle}: {:?}", run.events);
        assert_eq!(run.received("cancel").len(), 1, "{settle}: {:?}", run.log);
        // agy had the first prompt (it wrote its aborted start for it), so
        // only the steer follows, once, into the same process.
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel", "steer-one"],
            "{settle}: {:?}",
            run.log
        );
        assert_eq!(replied(&run, "steer-one"), 1, "{settle}: {:?}", run.events);
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
        let steered = run
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .expect("steered");
        let reply = run
            .position(|e| matches!(e, AgentEvent::TextDelta { text } if text == "reply:steer-one"))
            .expect("reply");
        assert!(steered < reply, "{settle}: {:?}", run.events);
    }
}

/// Review 1 M3 (#55971): agy answers a steer's preempt with an execution
/// error that says only that its run was cancelled. That is our own cancel:
/// the turn neither fails nor retires the process, and goes on with the
/// steer.
#[tokio::test]
async fn a_preempt_that_cancels_agys_run_continues_with_the_steer() {
    for settle in ["cancelled", "end_turn"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                (
                    "FAKE_PREEMPT_REFUSAL",
                    "Agent execution error: context canceled",
                ),
            ],
            usage_frame,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{settle}: {:?}",
            run.events
        );
        assert!(
            !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 1, "{settle}: {:?}", run.events);
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel", "steer-one"],
            "{settle}: {:?}",
            run.log
        );
        assert_eq!(replied(&run, "steer-one"), 1, "{settle}: {:?}", run.events);
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
    }
}

/// Its contrast: an execution error with a cause of its own at a preempt
/// still fails the turn, and the steer stays unconfirmed for the engine.
#[tokio::test]
async fn an_execution_error_of_its_own_at_a_preempt_still_fails_the_turn() {
    let said = "Agent execution error: could not find doneCh for checkpoint";
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "refuse-after-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_REFUSE_SETTLE", "end_turn"),
            ("FAKE_PREEMPT_REFUSAL", said),
        ],
        usage_frame,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(
            DoneStatus::Errored,
            Some(zeron_proto::agent_execution_error("Antigravity", said))
        )],
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "{:?}", run.events);
    assert_eq!(run.prompts(), vec!["refuse-after-cancel"], "{:?}", run.log);
}

/// #31717 Step 4 (M3): agy took the preempting cancel in aborting its MCP
/// start, whatever stop reason it gave (`end_turn` here too), so it has no
/// cancel left over: the steer's prompt is never watched for a stray one.
/// An agent that then settles that prompt `cancelled` with no output (as
/// a spent stray cancel would look) has it read as the prompt's own end,
/// never sent once more: two prompts, not three.
#[tokio::test]
async fn a_preempt_that_aborts_agys_mcp_start_arms_no_stray_cancel_watch() {
    for settle in ["end_turn", "cancelled"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
                ("FAKE_PREEMPT_REFUSE_STRAY", "1"),
                ("FAKE_PREEMPT_STRAY", "cancelled"),
            ],
            usage_frame,
        )
        .await;
        assert_eq!(run.received("cancel").len(), 1, "{settle}: {:?}", run.log);
        assert_eq!(run.received("stray-spent").len(), 1, "{settle}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel", "steer-one"],
            "{settle}: the steer's prompt is never re-sent as spent on a stray cancel: {:?}",
            run.log
        );
        assert_eq!(replied(&run, "steer-one"), 0, "{settle}: {:?}", run.events);
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{settle}: one run, one Done: {:?}", run.events);
        let error = done[0].1.as_deref().unwrap_or_default();
        assert!(
            zeron_proto::mcp_init_failure_in_error(error).is_none(),
            "{settle}: no MCP start failure: {error}"
        );
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{settle}: the aborted start is never shown: {:?}",
            run.events
        );
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
    }
}

/// The contrast to the above: an MCP server that failed to start for a
/// cause of its own (`EOF`) at a preempt still fails the turn on it, as
/// with no steer (an Error, then Done Errored carrying the MCP failure for
/// the engine), and the steer never goes into the process that failed,
/// also where agy answers the cancel with an error (#43180 N1).
#[tokio::test]
async fn an_mcp_start_failure_of_its_own_at_a_preempt_still_fails_the_turn() {
    for settle in ["cancelled", "end_turn", "error"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                ("FAKE_PREEMPT_REFUSAL", MCP_EOF),
            ],
            usage_frame,
        )
        .await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{settle}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{settle}: {:?}", run.events);
        let error = done[0].1.as_deref().unwrap_or_default();
        assert_eq!(
            zeron_proto::mcp_init_failure_in_error(error).map(|f| f.server),
            Some("dia".into()),
            "{settle}: {error}"
        );
        assert!(!zeron_proto::is_cancelled_mcp_init_error(error), "{settle}: {error}");
        assert!(
            run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { message } if message == error)),
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{settle}: the steer stays unconfirmed");
        assert_eq!(replied(&run, "steer-one"), 0, "{settle}");
        assert_eq!(
            run.prompts(),
            vec!["refuse-after-cancel"],
            "{settle}: nothing more into the process that failed"
        );
    }
}

/// #43180 N1's contrast: agy answers a steer's preempt with its aborted
/// MCP start (`context canceled`) and then fails the prompt with an error
/// rather than settling it. The aborted start is still our own cancel's
/// doing, never read as the turn's refusal: no MCP start failure for the
/// engine to cool a healthy server down on, no Error, the caught words
/// never shown, and the steer stays unconfirmed with nothing more sent
/// into the process the cancel's error left unknown.
#[tokio::test]
async fn a_cancel_error_after_agys_aborted_mcp_start_reads_as_no_mcp_failure() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "refuse-after-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_REFUSE_SETTLE", "error"),
            ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
        ],
        usage_frame,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "one run, one Done: {:?}", run.events);
    let error = done[0].1.as_deref().unwrap_or_default();
    assert!(
        zeron_proto::mcp_init_failure_in_error(error).is_none(),
        "no MCP start failure: {error}"
    );
    // Retired clean, as `error-on-cancel` (#46456 M2): never the cancel's
    // raw `Internal error (code -32603)`.
    assert_eq!(
        done,
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        !run.events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { .. })),
        "{:?}",
        run.events
    );
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "the aborted start is never shown: {:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "the steer stays unconfirmed");
    assert_eq!(replied(&run, "steer-one"), 0);
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(run.prompts(), vec!["refuse-after-cancel"], "{:?}", run.log);
}

/// #31717: agy answers a steer's preempt with its aborted MCP start and
/// exits at once; the EOF arm and the turn arm race for it (as in
/// `an_exit_after_a_preempt_settles_never_loses_the_first_prompt_or_the_steers`),
/// so each case runs several rounds. Either way the turn never ends on an
/// MCP start failure (the engine would cool a healthy server down on it),
/// the caught words are never shown, and the steer stays unconfirmed for
/// the engine.
#[tokio::test]
async fn an_exit_after_a_preempt_that_aborts_agys_mcp_start_reads_as_no_mcp_failure() {
    // Behind a line break too (#55293 m2): caught trimmed, read trimmed. An
    // agent that cannot restore its session fails the turn on the exit
    // itself (`retire_safe!`), a read of the caught words of its own.
    let after_break = format!("\n{MCP_CANCELLED}");
    for round in 0..12 {
        for (settle, said, no_restore) in [
            ("cancelled", MCP_CANCELLED, "0"),
            ("end_turn", MCP_CANCELLED, "0"),
            ("cancelled", after_break.as_str(), "0"),
            ("cancelled", MCP_CANCELLED, "1"),
            ("cancelled", after_break.as_str(), "1"),
        ] {
            let run = preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "cancel-then-exit",
                &["steer-one"],
                &[
                    ("FAKE_PREEMPT_EXIT_SETTLE", settle),
                    ("FAKE_PREEMPT_EXIT_SAY", said),
                    ("FAKE_PREEMPT_NO_RESTORE", no_restore),
                ],
                usage_frame,
            )
            .await;
            let done = dones(&run.events);
            assert_eq!(done.len(), 1, "{settle} {round}: {:?}", run.events);
            if let Some(error) = done[0].1.as_deref() {
                assert!(
                    zeron_proto::mcp_init_failure_in_error(error).is_none()
                        && !zeron_proto::is_cancelled_mcp_init_error(error),
                    "{settle} {round}: {error}"
                );
            }
            assert!(
                !run.events.iter().any(|e| matches!(
                    e,
                    AgentEvent::Error { message }
                        if zeron_proto::mcp_init_failure_in_error(message).is_some()
                )),
                "{settle} {round}: {:?}",
                run.events
            );
            assert!(
                !transcript_text(&run.events).contains("failed to initialize"),
                "{settle} {round}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), 0, "{settle} {round}: {:?}", run.events);
            assert_eq!(replied(&run, "steer-one"), 0, "{settle} {round}");
            assert_eq!(run.received("exit").len(), 1, "{settle} {round}: {:?}", run.log);
        }
    }
}

/// #32736 M2: a steer's preempt reaches agy while it is still starting the
/// session's MCP servers; agy streams the aborted start (`context
/// canceled`) as its reply and then never settles the prompt. Past the
/// preempt deadline the turn closes clean (no Error, no MCP failure for
/// the engine), the caught words are never shown as its reply, and the
/// steer stays unconfirmed for the engine to resume in a fresh process.
#[tokio::test]
async fn a_wedge_after_a_preempt_aborts_agys_mcp_start_closes_clean_without_its_words() {
    let run = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(1000)),
        "refuse-wedge",
        &["steer-one"],
        &[("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED)],
        usage_frame,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{:?}",
        run.events
    );
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "the aborted start is never shown: {:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "the steer stays unconfirmed: {:?}", run.events);
    assert_eq!(replied(&run, "steer-one"), 0);
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(run.prompts(), vec!["refuse-wedge"], "nothing more into the wedge");
    assert!(run.elapsed < Duration::from_secs(8), "{:?}", run.elapsed);
}

/// #32736 M2 (D1 of #32736 kept): the wedged prompt is itself a steer's
/// (`steer-one`, carried after a first preempt), and a second steer's
/// preempt aborts agy's MCP start on it. agy took that prompt and answered
/// it, so `steer-one`'s boundary still goes out, while `steer-two` stays
/// unconfirmed; the aborted start's words are never shown, and the turn
/// closes clean.
#[tokio::test]
async fn a_wedge_after_a_preempt_aborts_agys_mcp_start_still_confirms_the_steer_it_carried() {
    let run = staged_preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(1000)),
        "stream",
        &[
            (&first_text, StageAct::Steer(&[("steer-one", false)])),
            (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
        ],
        &[
            ("FAKE_PREEMPT_SECOND", "refuse-wedge"),
            ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
        ],
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{:?}",
        run.events
    );
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "the aborted start is never shown: {:?}",
        run.events
    );
    assert_eq!(run.prompts(), vec!["stream", "steer-one"], "{:?}", run.log);
    assert_eq!(run.received("cancel").len(), 2, "{:?}", run.log);
    assert_eq!(
        run.steered(),
        1,
        "steer-one confirmed, steer-two left for the engine: {:?}",
        run.events
    );
    let steered = run
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .expect("steered");
    let done = run
        .position(|e| matches!(e, AgentEvent::Done { .. }))
        .expect("done");
    assert!(steered < done, "{:?}", run.events);
    assert_eq!(replied(&run, "steer-two"), 0);
}

/// The contrast to the above: a wedge after an MCP server that failed to
/// start for a cause of its own (`EOF`) still fails the turn on it (an
/// Error, then Done Errored carrying the MCP failure for the engine), its
/// words read as that failure rather than shown as the reply (as in the
/// turn arm), and the steer stays unconfirmed.
#[tokio::test]
async fn a_wedge_after_an_mcp_start_failure_of_its_own_at_a_preempt_still_fails_the_turn() {
    let run = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(1000)),
        "refuse-wedge",
        &["steer-one"],
        &[("FAKE_PREEMPT_REFUSAL", MCP_EOF)],
        usage_frame,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{:?}", run.events);
    let error = done[0].1.as_deref().unwrap_or_default();
    assert_eq!(
        zeron_proto::mcp_init_failure_in_error(error).map(|f| f.server),
        Some("dia".into()),
        "{error}"
    );
    assert!(!zeron_proto::is_cancelled_mcp_init_error(error), "{error}");
    assert!(
        run.events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { message } if message == error)),
        "{:?}",
        run.events
    );
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "the steer stays unconfirmed");
    assert_eq!(replied(&run, "steer-one"), 0);
    assert_eq!(run.prompts(), vec!["refuse-wedge"], "nothing more into the wedge");
}

/// #32736 M2.4: a wedge after agy's model-API refusal (no MCP words at all)
/// still fails the turn on it past the preempt deadline, as where the
/// prompt settles (`a_refusal_read_at_a_preempt_fails_the_turn_and_sends_no_steer_into_it`):
/// an Error, then Done Errored, the steer unconfirmed and nothing more sent
/// into the wedge.
#[tokio::test]
async fn a_wedge_after_a_refusal_at_a_preempt_still_fails_the_turn() {
    let run = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(1000)),
        "refuse-wedge",
        &["steer-one"],
        &[],
        usage_frame,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{:?}", run.events);
    let error = done[0].1.as_deref().unwrap_or_default();
    assert!(
        error.starts_with("Antigravity ended the turn on a provider error")
            && error.contains("Request contains an invalid argument."),
        "{error}"
    );
    assert!(
        run.events
            .iter()
            .any(|e| matches!(e, AgentEvent::Error { message } if message == error)),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "the steer stays unconfirmed");
    assert_eq!(replied(&run, "steer-one"), 0);
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(run.prompts(), vec!["refuse-wedge"], "nothing more into the wedge");
    assert!(run.elapsed < Duration::from_secs(8), "{:?}", run.elapsed);
}

/// #32736 M4: a steer's preempting cancel lands as the turn ends of itself
/// (`end_turn`), leaving a stray cancel, and agy spends it on the steer's
/// prompt aborting the session's MCP start: it answers with the aborted
/// start (`context canceled`) and settles `end_turn` or `cancelled`. That
/// prompt was spent on the stray cancel, not failed by a broken server: it
/// goes once more in the same process (no Error, no MCP failure, never
/// retired), the caught words are never shown, and only the real answer
/// confirms the steer.
#[tokio::test]
async fn a_stray_cancel_agy_spends_aborting_its_mcp_start_re_sends_the_prompt_once() {
    for settle in ["end_turn", "cancelled"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_STRAY", "say"),
                ("FAKE_PREEMPT_STRAY_SAY", MCP_CANCELLED),
                ("FAKE_PREEMPT_STRAY_SETTLE", settle),
            ],
            first_text,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{settle}: one run, one Done: {:?}",
            run.events
        );
        assert_eq!(run.received("cancel").len(), 1, "{settle}: {:?}", run.log);
        assert_eq!(run.received("stray-spent").len(), 1, "{settle}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one", "steer-one"],
            "{settle}: the spent prompt goes once more, nothing else"
        );
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{settle}: the aborted start is never shown: {:?}",
            run.events
        );
        steer_answered_once(&run.events, "steer-one", settle);
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
    }
}

/// agy_acp_server 1.5.2's answer to a prompt it spent a stray cancel on: its
/// cancel echo behind a blank line, with the prompt settled `cancelled`.
const AGY_STRAY: &str = "\n\nThe request was cancelled by the client.";

/// Two calls agy was allowed but never ran, by the bare hex ids its approvals
/// may carry.
const UNREPORTED: &str = "9f1c2e7ab04d4c55a1be63d0f2871c3e,03d7be5510f84a7f9c26e1a4b8d95f60";

/// The calls the first turn leaves open for the fixture to close on the
/// prompt after it: [`UNREPORTED`], or none where `closes` is `none`.
fn calls_closed_late(closes: &str) -> &'static str {
    if closes == "none" { "" } else { UNREPORTED }
}

/// Where a call closed late ([`calls_closed_late`]) shows its failure.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Closed {
    /// As the agent reports it, ahead of the steer's boundary.
    AheadOfTheSteer,
    /// After it, as the run ends: a spawn the cancel let go is kept unsaid till
    /// then (`AntigravityTracker::on_session_cancel`).
    AfterTheSteer,
}

/// Each call closed late ([`calls_closed_late`]) is failed once, where
/// `closed` says, and none of them confirms the steer. Closed `reshaped` or
/// as a `spawn`, the call comes again with its result: the shape the watch
/// must tell from a call of the prompt's own.
fn earlier_calls_closed_once(events: &[AgentEvent], closes: &str, closed: Closed, label: &str) {
    let steered = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Steered { .. }))
        .unwrap_or_else(|| panic!("{label}: never steered: {events:?}"));
    for call in calls_closed_late(closes)
        .split(',')
        .filter(|call| !call.is_empty())
    {
        let failed: Vec<usize> = events
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e, AgentEvent::ToolResult { id, is_error: true, .. } if id == call))
            .map(|(at, _)| at)
            .collect();
        assert_eq!(failed.len(), 1, "{label}: {call}: {events:?}");
        let shown = if failed[0] < steered {
            Closed::AheadOfTheSteer
        } else {
            Closed::AfterTheSteer
        };
        assert_eq!(shown, closed, "{label}: {call}: {events:?}");
        let said_with_it =
            matches!(&events[failed[0] - 1], AgentEvent::ToolCall { id, .. } if id == call);
        assert_eq!(said_with_it, closes != "bare", "{label}: {call}: {events:?}");
    }
}

/// #57731 M2: the stray cancel met agy's Cascade still running on past the
/// turn's end, so the steer's prompt ends on it unread: agy streams its cancel
/// echo and settles `cancelled`. The echo is never shown and confirms no
/// steer; the prompt goes once more and its answer does. Settled `end_turn`,
/// the same words are an answer: shown, never sent again. So too where agy
/// fails calls of the turn before between the echo and the settle (#96268),
/// however it says so (#102688): the result alone, the call again with it, or
/// a spawn call held back until then.
#[tokio::test]
async fn a_stray_cancel_agy_echoes_on_the_next_prompt_re_sends_it_once() {
    for (settle, closes, sent_again) in [
        ("cancelled", "none", true),
        ("end_turn", "none", false),
        ("cancelled", "bare", true),
        ("end_turn", "bare", false),
        ("cancelled", "reshaped", true),
        ("end_turn", "reshaped", false),
        ("cancelled", "spawn", true),
        ("end_turn", "spawn", false),
    ] {
        let case = format!("{settle}, closes {closes}");
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_STRAY", "say"),
                ("FAKE_PREEMPT_STRAY_SAY", AGY_STRAY),
                ("FAKE_PREEMPT_STRAY_SETTLE", settle),
                ("FAKE_PREEMPT_STRAY_CLOSES", calls_closed_late(closes)),
                ("FAKE_PREEMPT_STRAY_CLOSES_HOW", closes),
            ],
            first_text,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{case}: {:?}",
            run.events
        );
        assert_eq!(run.received("cancel").len(), 1, "{case}: {:?}", run.log);
        assert_eq!(run.received("stray-spent").len(), 1, "{case}: {:?}", run.log);
        let shown = transcript_text(&run.events).matches(CANCEL_ECHO).count();
        if sent_again {
            assert_eq!(
                run.prompts(),
                vec!["idle-cancel", "steer-one", "steer-one"],
                "{case}: {:?}",
                run.log
            );
            assert_eq!(shown, 0, "{case}: {:?}", run.events);
            steer_answered_once(&run.events, "steer-one", &case);
        } else {
            assert_eq!(
                run.prompts(),
                vec!["idle-cancel", "steer-one"],
                "{case}: {:?}",
                run.log
            );
            assert_eq!(shown, 1, "{case}: {:?}", run.events);
            assert_eq!(run.steered(), 1, "{case}: {:?}", run.events);
        }
        earlier_calls_closed_once(&run.events, closes, Closed::AheadOfTheSteer, &case);
        assert_eq!(pids(&run).len(), 1, "{case}: never retired: {:?}", run.log);
    }
}

/// agy's words for a run a cancel ended, as its reply.
const RUN_CANCELLED: &str = "Agent execution error: context canceled";

/// #56225 m5: agy spends the stray cancel on the steer's prompt by ending its
/// run, and says only so (`Agent execution error: context canceled`), however
/// it settles. No failure of the turn's: the words are never shown and confirm
/// no steer, and the prompt goes once more in the same process.
#[tokio::test]
async fn a_stray_cancel_agy_spends_ending_its_run_re_sends_the_prompt_once() {
    for settle in ["end_turn", "cancelled"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_STRAY", "say"),
                ("FAKE_PREEMPT_STRAY_SAY", RUN_CANCELLED),
                ("FAKE_PREEMPT_STRAY_SETTLE", settle),
            ],
            first_text,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one", "steer-one"],
            "{settle}: {:?}",
            run.log
        );
        assert_eq!(run.received("stray-spent").len(), 1, "{settle}: {:?}", run.log);
        assert!(
            !transcript_text(&run.events).contains("execution error"),
            "{settle}: {:?}",
            run.events
        );
        steer_answered_once(&run.events, "steer-one", settle);
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
    }
}

/// #56225 m5 (bounded): the re-send is not watched. Its run cancelled again
/// is the failure it then is, never sent a third time. So is, on the watched
/// prompt, an execution error that names a cause of its own.
#[tokio::test]
async fn an_execution_error_no_stray_cancel_explains_still_fails_the_turn() {
    const BAD_GATEWAY: &str = "Agent execution error: model unreachable: Error 502, Message: Bad Gateway";
    for (said, times, prompts) in [
        (RUN_CANCELLED, "2", vec!["idle-cancel", "steer-one", "steer-one"]),
        (BAD_GATEWAY, "1", vec!["idle-cancel", "steer-one"]),
    ] {
        for settle in ["end_turn", "cancelled"] {
            let case = format!("{said} {settle}");
            let run = preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "idle-cancel",
                &["steer-one"],
                &[
                    ("FAKE_PREEMPT_STRAY", "say"),
                    ("FAKE_PREEMPT_STRAY_SAY", said),
                    ("FAKE_PREEMPT_STRAY_SETTLE", settle),
                    ("FAKE_PREEMPT_STRAY_TIMES", times),
                ],
                first_text,
            )
            .await;
            assert_eq!(run.prompts(), prompts, "{case}: {:?}", run.log);
            assert_eq!(
                dones(&run.events),
                vec![(
                    DoneStatus::Errored,
                    Some(zeron_proto::agent_execution_error("Antigravity", said))
                )],
                "{case}: {:?}",
                run.events
            );
        }
    }
}

/// #32736 M4 (stale run): the re-send keeps the message id the spent
/// attempt's caught words were read under. When the re-sent prompt settles
/// with no text at all, those words are never read as its reply: the turn
/// closes clean, its steer confirmed, with no MCP failure.
#[tokio::test]
async fn a_re_sent_prompt_never_fails_on_the_spent_attempts_mcp_words() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "idle-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_STRAY", "say"),
            ("FAKE_PREEMPT_STRAY_SAY", MCP_CANCELLED),
            ("FAKE_PREEMPT_RESENT_SILENT", "1"),
        ],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{:?}",
        run.events
    );
    assert_eq!(
        run.prompts(),
        vec!["idle-cancel", "steer-one", "steer-one"],
        "{:?}",
        run.log
    );
    assert_eq!(run.received("silent").len(), 1, "{:?}", run.log);
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 1, "{:?}", run.events);
    assert_eq!(pids(&run).len(), 1, "never retired: {:?}", run.log);
}

/// #32736 M4 (bounded): the re-send is not watched. When agy answers it
/// with an aborted MCP start too, it is read as the failure it then is
/// (#25814, as for any unwatched prompt), never sent a third time.
#[tokio::test]
async fn a_re_sent_prompt_whose_mcp_start_is_aborted_again_is_never_sent_a_third_time() {
    for settle in ["end_turn", "cancelled"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_STRAY", "say"),
                ("FAKE_PREEMPT_STRAY_SAY", MCP_CANCELLED),
                ("FAKE_PREEMPT_STRAY_SETTLE", settle),
                ("FAKE_PREEMPT_STRAY_TIMES", "2"),
            ],
            first_text,
        )
        .await;
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one", "steer-one"],
            "{settle}: one re-send, never more: {:?}",
            run.log
        );
        assert_eq!(
            run.received("stray-spent").len(),
            2,
            "{settle}: {:?}",
            run.log
        );
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{settle}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{settle}: {:?}", run.events);
        let error = done[0].1.as_deref().unwrap_or_default();
        assert!(
            zeron_proto::is_cancelled_mcp_init_error(error),
            "{settle}: {error}"
        );
        assert_eq!(run.steered(), 0, "{settle}: {:?}", run.events);
        assert_eq!(replied(&run, "steer-one"), 0, "{settle}");
    }
}

/// The contrast to the above: while the prompt after a stray cancel is
/// watched, an MCP server that failed to start for a cause of its own
/// (`EOF`) still fails the turn on it, and the prompt is never re-sent.
/// Settled `cancelled` too (#57416 M1): no one stopped the turn, so it never
/// ends as a stop's, which hid the failure and dropped the steer.
#[tokio::test]
async fn an_mcp_start_failure_of_its_own_after_a_stray_cancel_still_fails_the_turn() {
    for settle in ["end_turn", "cancelled"] {
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_STRAY", "say"),
                ("FAKE_PREEMPT_STRAY_SAY", MCP_EOF),
                ("FAKE_PREEMPT_STRAY_SETTLE", settle),
            ],
            first_text,
        )
        .await;
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one"],
            "{settle}: never re-sent: {:?}",
            run.log
        );
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{settle}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{settle}: {:?}", run.events);
        let error = done[0].1.as_deref().unwrap_or_default();
        assert_eq!(
            zeron_proto::mcp_init_failure_in_error(error).map(|f| f.server),
            Some("dia".into()),
            "{settle}: {error}"
        );
        assert!(
            !zeron_proto::is_cancelled_mcp_init_error(error),
            "{settle}: {error}"
        );
        assert!(
            run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { message } if message == error)),
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{settle}: {:?}", run.events);
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{settle}: {:?}",
            run.events
        );
    }
}

/// #32736 M4's exclusion for a preempt: `steer-one`'s prompt is watched
/// (it follows a stray cancel), and `steer-two` preempts it before agy
/// answers with its aborted MCP start (`context canceled`). That is the
/// preempt's doing, not the stray cancel's: the prompt is folded into the
/// steer's (`preempt_cancelled`), never sent once more by itself. The
/// preempted attempt's message closes ahead of the joined prompt, which M4's
/// re-send never does; both steers are confirmed by the one answer, in the
/// same process.
#[tokio::test]
async fn a_preempt_of_a_watched_prompt_folds_it_into_the_steer_and_never_re_sends_it() {
    for settle in ["cancelled", "end_turn"] {
        let run = staged_preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &[
                (&first_text, StageAct::Steer(&[("steer-one", false)])),
                (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
            ],
            &[
                ("FAKE_PREEMPT_STRAY", "keep"),
                ("FAKE_PREEMPT_SECOND", "refuse-after-cancel"),
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
            ],
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{settle}: one run, one Done: {:?}",
            run.events
        );
        assert!(
            !run.events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(run.received("cancel").len(), 2, "{settle}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one", "steer-one\n\nsteer-two"],
            "{settle}: folded into the steer's prompt, never alone: {:?}",
            run.log
        );
        let closed = run
            .events
            .iter()
            .filter(|e| matches!(e, AgentEvent::AssistantMessageCompleted { .. }))
            .count();
        assert_eq!(
            closed, 3,
            "{settle}: each prompt closes its message, the preempted one too: {:?}",
            run.events
        );
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{settle}: the aborted start is never shown: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 2, "{settle}: {:?}", run.events);
        assert_eq!(
            replied(&run, "steer-one\n\nsteer-two"),
            1,
            "{settle}: {:?}",
            run.events
        );
        assert_eq!(pids(&run).len(), 1, "{settle}: never retired: {:?}", run.log);
    }
}

/// #32736 M4's exclusion for a stop: the watched prompt is stopped before
/// agy answers with its aborted MCP start (`context canceled`), or settles
/// `cancelled` with no words at all. Settled `cancelled` with none, the
/// prompt is still watched and reads as spent on the stray cancel: only its
/// being stopped (`!stopping`) keeps it from going once more. The turn ends
/// stopped, with no Error, the aborted start is never shown, and the steer
/// the prompt carried is never confirmed.
#[tokio::test]
async fn a_stop_of_a_watched_prompt_never_re_sends_it() {
    for (settle, said) in [
        ("cancelled", ""),
        ("cancelled", MCP_CANCELLED),
        ("end_turn", MCP_CANCELLED),
    ] {
        let run = staged_preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "idle-cancel",
            &[
                (&first_text, StageAct::Steer(&[("steer-one", false)])),
                (&usage_frame, StageAct::Stop),
            ],
            &[
                ("FAKE_PREEMPT_STRAY", "keep"),
                ("FAKE_PREEMPT_SECOND", "refuse-after-cancel"),
                ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
                ("FAKE_PREEMPT_REFUSAL", said),
            ],
        )
        .await;
        let case = format!("{settle}, {said:?}");
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Interrupted, None)],
            "{case}: {:?}",
            run.events
        );
        assert!(
            !run.events
                .iter()
                .any(|e| matches!(e, AgentEvent::Error { .. })),
            "{case}: {:?}",
            run.events
        );
        assert_eq!(run.received("cancel").len(), 2, "{case}: {:?}", run.log);
        assert_eq!(
            run.prompts(),
            vec!["idle-cancel", "steer-one"],
            "{case}: a stopped prompt is never re-sent: {:?}",
            run.log
        );
        assert!(
            !transcript_text(&run.events).contains("failed to initialize"),
            "{case}: the aborted start is never shown: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{case}: {:?}", run.events);
        assert_eq!(replied(&run, "steer-one"), 0, "{case}: {:?}", run.events);
    }
}

/// Runs `mode` against agy's fake, stopping the turn (or interrupting the
/// run) before it says `said`; with bounds short enough for a wedge. Where agy
/// exits, `exit_first` has the run read the exit first (the EOF arm), else
/// either arm may win.
async fn stopped_mcp_start_run(
    mode: &str,
    exit_first: bool,
    interrupt: bool,
    settle: &str,
    said: &str,
) -> PreemptRun {
    let act = if interrupt {
        StageAct::Interrupt
    } else {
        StageAct::Stop
    };
    let mut harness = AcpHarness::antigravity()
        .with_executable(preempt_fixture())
        .with_stop_timeout(Duration::from_millis(1000))
        .with_graces(Duration::from_millis(1000), Duration::from_millis(500));
    if exit_first {
        harness = harness.with_exit_read_first();
    }
    staged_preempt_run(
        harness,
        mode,
        &[(&usage_frame, act)],
        &[
            ("FAKE_PREEMPT_REFUSE_SETTLE", settle),
            ("FAKE_PREEMPT_EXIT_SETTLE", settle),
            ("FAKE_PREEMPT_REFUSAL", said),
            ("FAKE_PREEMPT_EXIT_SAY", said),
        ],
    )
    .await
}

/// The rounds a stop's case runs, each saying whether the exit is read first:
/// one, but [`EXIT_ROUNDS`] where agy exits.
fn stop_rounds(mode: &str) -> &'static [bool] {
    if mode == "cancel-then-exit" {
        &EXIT_ROUNDS
    } else {
        &[false]
    }
}

/// #54819 N2: a turn stopped (or a run interrupted) while agy is starting
/// the session's MCP servers. The stop's own cancel aborted the start, so
/// agy's words for it (`context canceled`) are never shown as its reply,
/// however the prompt then ends: settled, settled as the agent exits, never
/// settled at all, or never settled by an agent that died (#55293 m1: no
/// crash, and no leak of the words). The turn ends stopped, once, with no Error. The EOF
/// arm and the turn arm race for an exit (as in
/// `an_exit_after_a_preempt_that_aborts_agys_mcp_start_reads_as_no_mcp_failure`),
/// so those cases run [`EXIT_ROUNDS`].
#[tokio::test]
async fn a_stop_during_agys_mcp_start_never_shows_the_aborted_start() {
    for interrupt in [false, true] {
        for (mode, settle) in [
            ("refuse-after-cancel", "cancelled"),
            ("refuse-after-cancel", "end_turn"),
            ("cancel-then-exit", "cancelled"),
            ("cancel-then-exit", "end_turn"),
            ("cancel-then-exit", "none"),
            ("refuse-wedge", ""),
        ] {
            for (round, &exit_first) in stop_rounds(mode).iter().enumerate() {
                let run =
                    stopped_mcp_start_run(mode, exit_first, interrupt, settle, MCP_CANCELLED).await;
                let case = format!("{mode} {settle} {round}, interrupt: {interrupt}");
                assert_eq!(
                    dones(&run.events),
                    vec![(DoneStatus::Interrupted, None)],
                    "{case}: {:?}",
                    run.events
                );
                assert!(
                    !run.events
                        .iter()
                        .any(|e| matches!(e, AgentEvent::Error { .. })),
                    "{case}: {:?}",
                    run.events
                );
                assert_eq!(
                    transcript_text(&run.events),
                    "",
                    "{case}: the aborted start is never shown: {:?}",
                    run.events
                );
                assert_eq!(run.received("cancel").len(), 1, "{case}: {:?}", run.log);
                assert_eq!(run.prompts(), vec![mode], "{case}: {:?}", run.log);
            }
        }
    }
}

/// The contrast to the above: a server that failed to start for a cause of
/// its own (`EOF`) is not the stop's doing. The turn still ends stopped with
/// no Error, so its words go out as the reply text they are, never dropped
/// unread. Settled as the agent exits, either arm may read it ([`EXIT_ROUNDS`]):
/// the EOF arm fails no turn a stop or an interrupt ended on them either
/// (#57731 M1).
#[tokio::test]
async fn a_stop_still_shows_an_mcp_start_that_failed_for_a_cause_of_its_own() {
    for interrupt in [false, true] {
        for (mode, settle) in [
            ("refuse-after-cancel", "cancelled"),
            ("refuse-after-cancel", "end_turn"),
            ("cancel-then-exit", "cancelled"),
            ("cancel-then-exit", "end_turn"),
            ("cancel-then-exit", "none"),
            ("refuse-wedge", ""),
        ] {
            for (round, &exit_first) in stop_rounds(mode).iter().enumerate() {
                let run = stopped_mcp_start_run(mode, exit_first, interrupt, settle, MCP_EOF).await;
                let case = format!("{mode} {settle} {round}, interrupt: {interrupt}");
                assert_eq!(
                    dones(&run.events),
                    vec![(DoneStatus::Interrupted, None)],
                    "{case}: {:?}",
                    run.events
                );
                assert!(
                    !run.events
                        .iter()
                        .any(|e| matches!(e, AgentEvent::Error { .. })),
                    "{case}: {:?}",
                    run.events
                );
                assert_eq!(
                    transcript_text(&run.events),
                    MCP_EOF,
                    "{case}: {:?}",
                    run.events
                );
            }
        }
    }
}

/// #55293 m1: a stopped prompt that carried a steer, its agent dying before
/// it settles. The turn ends stopped and the steer is never confirmed: the
/// engine drops it with the stop (or hands it back to a steer-now), where an
/// `Errored` end would have it sent again. With agy's words for the aborted
/// start or with none.
#[tokio::test]
async fn a_stopped_prompt_whose_agent_dies_leaves_its_steer_with_the_stop() {
    for said in ["", MCP_CANCELLED] {
        for round in 0..6 {
            let run = staged_preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "idle-cancel",
                &[
                    (&first_text, StageAct::Steer(&[("steer-one", false)])),
                    (&usage_frame, StageAct::Stop),
                ],
                &[
                    ("FAKE_PREEMPT_STRAY", "keep"),
                    ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
                    ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
                    ("FAKE_PREEMPT_EXIT_SAY", said),
                ],
            )
            .await;
            let case = format!("{said:?} {round}");
            assert_eq!(
                dones(&run.events),
                vec![(DoneStatus::Interrupted, None)],
                "{case}: {:?}",
                run.events
            );
            assert!(
                !transcript_text(&run.events).contains("failed to initialize"),
                "{case}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), 0, "{case}: {:?}", run.events);
            assert_eq!(
                run.prompts(),
                vec!["idle-cancel", "steer-one"],
                "{case}: {:?}",
                run.log
            );
            assert_eq!(run.received("exit").len(), 1, "{case}: {:?}", run.log);
        }
    }
}

fn stopped_done(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::Done {
            status: DoneStatus::Interrupted,
            ..
        }
    )
}

/// The exception to the below: the stopped prompt was itself watched for a
/// stray cancel, so two cancels reached agy and the aborted start took only
/// one. The other may be left over, so the next message's prompt is watched
/// and, spent on it, sent once more.
#[tokio::test]
async fn a_stop_of_a_watched_prompt_still_watches_the_next_one() {
    let run = staged_preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "idle-cancel",
        &[
            (&first_text, StageAct::Steer(&[("steer-one", false)])),
            (&usage_frame, StageAct::Stop),
            (&stopped_done, StageAct::Steer(&[("next", false)])),
        ],
        &[
            ("FAKE_PREEMPT_STRAY", "cancelled"),
            ("FAKE_PREEMPT_SECOND", "refuse-after-cancel"),
            ("FAKE_PREEMPT_REFUSE_SETTLE", "end_turn"),
            ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
        ],
    )
    .await;
    assert_eq!(
        run.prompts(),
        vec!["idle-cancel", "steer-one", "next", "next"],
        "{:?}",
        run.log
    );
    assert_eq!(run.received("cancel").len(), 2, "{:?}", run.log);
    assert_eq!(replied(&run, "next"), 1, "{:?}", run.events);
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "{:?}",
        run.events
    );
}

/// #55293 N2: as for a preempt
/// (`a_preempt_that_aborts_agys_mcp_start_arms_no_stray_cancel_watch`), agy
/// took the stop's cancel in aborting its MCP start, even where it settled
/// `end_turn`: the next message's prompt is never watched for a stray one,
/// so its own `cancelled` end is never read as a spent cancel and re-sent.
/// A stop the turn's own end beat still arms the watch.
#[tokio::test]
async fn a_stop_that_aborts_agys_mcp_start_arms_no_stray_cancel_watch() {
    for (said, prompts) in [
        (MCP_CANCELLED, vec!["refuse-after-cancel", "next"]),
        ("All done.", vec!["refuse-after-cancel", "next", "next"]),
    ] {
        let run = staged_preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            "refuse-after-cancel",
            &[
                (&usage_frame, StageAct::Stop),
                (&stopped_done, StageAct::Steer(&[("next", false)])),
            ],
            &[
                ("FAKE_PREEMPT_REFUSE_SETTLE", "end_turn"),
                ("FAKE_PREEMPT_REFUSAL", said),
                ("FAKE_PREEMPT_REFUSE_STRAY", "1"),
                ("FAKE_PREEMPT_STRAY", "cancelled"),
            ],
        )
        .await;
        assert_eq!(run.prompts(), prompts, "{said:?}: {:?}", run.log);
        assert_eq!(run.received("cancel").len(), 1, "{said:?}: {:?}", run.log);
        assert_eq!(run.received("stray-spent").len(), 1, "{said:?}: {:?}", run.log);
        assert_eq!(pids(&run).len(), 1, "{said:?}: never retired: {:?}", run.log);
    }
}

/// #55771 M1: a second stop while the first is still unanswered sends no
/// second `session/cancel`: agy took the one in aborting its MCP start, and
/// the next message's prompt goes out unwatched, with no spare cancel for agy
/// to spend on it.
#[tokio::test]
async fn a_second_stop_of_a_stopping_turn_sends_no_second_cancel() {
    let run = staged_preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "refuse-after-cancel",
        &[
            (&usage_frame, StageAct::StopTwice),
            (&stopped_done, StageAct::Steer(&[("next", false)])),
        ],
        &[
            ("FAKE_PREEMPT_SETTLE_MS", "500"),
            ("FAKE_PREEMPT_REFUSE_SETTLE", "end_turn"),
            ("FAKE_PREEMPT_REFUSAL", MCP_CANCELLED),
        ],
    )
    .await;
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(run.prompts(), vec!["refuse-after-cancel", "next"], "{:?}", run.log);
    assert_eq!(replied(&run, "next"), 1, "{:?}", run.events);
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Interrupted, None), (DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
}

/// #55771 M2: an agent's last words and the EOF that fails its prompt arrive
/// together, over two channels; whichever is read first, the words are
/// shown, and the turn fails as the crash it is. The turn arm wins about half
/// the rounds.
#[tokio::test]
async fn an_agents_last_words_before_a_crash_are_always_shown() {
    for round in 0..24 {
        let run = preempt_run(
            registry_agent().with_executable(preempt_fixture()),
            "cancel-then-exit",
            &["steer-one"],
            &[
                ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
                ("FAKE_PREEMPT_EXIT_SAY", "Out of memory."),
            ],
            usage_frame,
        )
        .await;
        assert_eq!(
            transcript_text(&run.events),
            "Out of memory.",
            "{round}: {:?}",
            run.events
        );
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{round}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{round}: {done:?}");
        assert_eq!(run.steered(), 0, "{round}: {:?}", run.events);
    }
}

/// The same race where the last frame is Grok's `prompt_complete`: the turn
/// had ended before its process went, and the EOF comes well within the
/// drain's cap, so it is never read as a crash. No
/// steer waits: one would go into the gone process where the turn's end is
/// read first, and fail there as a prompt of its own.
#[tokio::test]
async fn a_prompt_complete_read_with_the_exit_still_ends_the_turn_clean() {
    for round in 0..24 {
        let run = preempt_run(
            AcpHarness::grok().with_executable(preempt_fixture()),
            "cancel-then-exit",
            &[],
            &[("FAKE_PREEMPT_EXIT_SETTLE", "extension")],
            usage_frame,
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{round}: {:?}",
            run.events
        );
    }
}

/// The agent's stdin goes while its stdout stays open and still streams: the
/// write of the steer's `session/cancel` fails the prompt, and no EOF ever
/// comes. The turn stays open for the agent's last frames only up to the
/// drain's cap (`EXIT_DRAIN_TIMEOUT`), then fails as the crash it is. Nothing
/// else would end it: the preempt deadline is set past the test's own bound,
/// the frames keep coming, and the agent outlives the run unless ended.
#[tokio::test]
async fn a_lost_stdin_with_no_eof_ends_the_turn_at_the_drains_cap() {
    let run = preempt_run(
        registry_agent()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_secs(60)),
        "stdin-lost",
        &["steer-one"],
        &[],
        first_text,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{done:?}");
    let error = done[0].1.as_deref().unwrap_or_default();
    assert!(
        error.contains("exited unexpectedly (still running)"),
        "a crash, the process still there: {error}"
    );
    assert!(
        run.elapsed < Duration::from_secs(5),
        "ended by the cap: {:?}",
        run.elapsed
    );
    assert_eq!(run.steered(), 0, "{:?}", run.events);
    assert_eq!(run.prompts(), vec!["stdin-lost"], "{:?}", run.log);
    assert_eq!(run.received("stdin-lost").len(), 1, "{:?}", run.log);
    assert!(
        run.received("cancel").is_empty(),
        "never read: {:?}",
        run.log
    );
    assert!(
        run.received("exit").is_empty(),
        "never exited: {:?}",
        run.log
    );
}

/// #55771: a steer's preempt aborts agy's MCP start on a prompt that itself
/// carried a steer (`steer-one`), and agy dies without answering it. The
/// aborted start's words are never shown and confirm nothing: whether agy
/// took that prompt is its transcript's to say (it wrote none here), so
/// `steer-one` is left for the engine to send again, not silently lost. A
/// start that failed for a cause of its own still goes out as text, the
/// reply agy gave the prompt.
#[tokio::test]
async fn a_crash_after_a_preempt_aborts_agys_mcp_start_confirms_no_steer() {
    for (said, shown, rounds) in [(MCP_CANCELLED, false, 12), (MCP_EOF, true, 4)] {
        for round in 0..rounds {
            let run = staged_preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "stream",
                &[
                    (&first_text, StageAct::Steer(&[("steer-one", false)])),
                    (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
                ],
                &[
                    ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
                    ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
                    ("FAKE_PREEMPT_EXIT_SAY", said),
                ],
            )
            .await;
            let case = format!("{said:?} {round}");
            let done = dones(&run.events);
            assert_eq!(done.len(), 1, "{case}: {:?}", run.events);
            assert_eq!(done[0].0, DoneStatus::Errored, "{case}: {done:?}");
            assert_eq!(
                transcript_text(&run.events).contains("failed to initialize"),
                shown,
                "{case}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), usize::from(shown), "{case}: {:?}", run.events);
            assert_eq!(run.prompts(), vec!["stream", "steer-one"], "{case}: {:?}", run.log);
            assert_eq!(run.received("cancel").len(), 2, "{case}: {:?}", run.log);
            assert_eq!(run.received("exit").len(), 1, "{case}: {:?}", run.log);
        }
    }
}

/// The above where agy falls silent instead of dying, and cannot be retired
/// past the preempt deadline (it restores no session): the turn watchdog ends
/// the turn, by the same rule.
#[tokio::test]
async fn a_silence_after_a_preempt_aborts_agys_mcp_start_confirms_no_steer() {
    for (said, shown) in [(MCP_CANCELLED, false), (MCP_EOF, true)] {
        let run = staged_preempt_run(
            AcpHarness::antigravity()
                .with_executable(preempt_fixture())
                .with_preempt_timeout(Duration::from_millis(300))
                .with_turn_silence(Some(Duration::from_millis(1500))),
            "stream",
            &[
                (&first_text, StageAct::Steer(&[("steer-one", false)])),
                (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
            ],
            &[
                ("FAKE_PREEMPT_NO_RESTORE", "1"),
                ("FAKE_PREEMPT_SECOND", "refuse-wedge"),
                ("FAKE_PREEMPT_REFUSAL", said),
            ],
        )
        .await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{said:?}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{said:?}: {done:?}");
        let error = done[0].1.as_deref().unwrap_or_default();
        assert!(
            zeron_proto::is_turn_silence_error(error),
            "{said:?}: ended by the watchdog: {error}"
        );
        assert_eq!(
            transcript_text(&run.events).contains("failed to initialize"),
            shown,
            "{said:?}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), usize::from(shown), "{said:?}: {:?}", run.events);
        assert_eq!(run.prompts(), vec!["stream", "steer-one"], "{said:?}: {:?}", run.log);
    }
}

/// The same crash where the cancel that aborted agy's MCP start was left over
/// from the turn before (the first turn's own end beat the preempt): the
/// prompt it was spent on is watched for it, and its steer is confirmed by
/// the aborted start's words no more than under a preempt of its own.
#[tokio::test]
async fn a_crash_on_an_mcp_start_a_stray_cancel_aborted_confirms_no_steer() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "idle-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_STRAY", "keep"),
            ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
            ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
            ("FAKE_PREEMPT_EXIT_SAY", MCP_CANCELLED),
        ],
        first_text,
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{done:?}");
    assert!(
        !transcript_text(&run.events).contains("failed to initialize"),
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 0, "{:?}", run.events);
    assert_eq!(run.prompts(), vec!["idle-cancel", "steer-one"], "{:?}", run.log);
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
}

/// An execution error of agy's own whose last letter could open a link: the
/// banner gate holds that letter back, the watch the rest.
const RUN_REFUSED: &str = "Agent execution error: upstream refused the auth";

/// How a prompt agy never settles ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Unsettled {
    /// agy exits.
    Exit,
    /// It falls silent, until the turn watchdog.
    Silence,
    /// The turn is stopped, the stop never answered.
    Stop,
    /// The run is interrupted.
    Interrupt,
    /// A second steer preempts it, never answered.
    Preempt,
}

/// The prompt after a stray cancel (`steer-one`'s), answered with `said` by an
/// agy that never settles it, ended as `ends` says.
async fn unsettled_after_stray_cancel(ends: Unsettled, said: &str) -> PreemptRun {
    let steer_one: PreemptStage<'_> = (&first_text, StageAct::Steer(&[("steer-one", false)]));
    let mut stages = vec![steer_one];
    match ends {
        Unsettled::Exit | Unsettled::Silence => {}
        Unsettled::Stop => stages.push((&usage_frame, StageAct::Stop)),
        Unsettled::Interrupt => stages.push((&usage_frame, StageAct::Interrupt)),
        Unsettled::Preempt => stages.push((&usage_frame, StageAct::Steer(&[("steer-two", false)]))),
    }
    let mut harness = AcpHarness::antigravity()
        .with_executable(preempt_fixture())
        .with_preempt_timeout(Duration::from_millis(1000))
        .with_stop_timeout(Duration::from_millis(1000))
        .with_graces(Duration::from_millis(1000), Duration::from_millis(500));
    if ends == Unsettled::Silence {
        harness = harness.with_turn_silence(Some(Duration::from_millis(1500)));
    }
    let second = if ends == Unsettled::Exit { "cancel-then-exit" } else { "refuse-wedge" };
    let run = staged_preempt_run(
        harness,
        "idle-cancel",
        &stages,
        &[
            ("FAKE_PREEMPT_STRAY", "keep"),
            ("FAKE_PREEMPT_SECOND", second),
            ("FAKE_PREEMPT_EXIT_AT_ONCE", "1"),
            ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
            ("FAKE_PREEMPT_EXIT_SAY", said),
            ("FAKE_PREEMPT_REFUSAL", said),
        ],
    )
    .await;
    assert_eq!(run.prompts(), vec!["idle-cancel", "steer-one"], "{ends:?} {said:?}: {:?}", run.log);
    run
}

const UNSETTLED: [Unsettled; 5] = [
    Unsettled::Exit,
    Unsettled::Silence,
    Unsettled::Stop,
    Unsettled::Interrupt,
    Unsettled::Preempt,
];

/// #56225 m5: agy ends that prompt's run on the stray cancel, says only so and
/// never settles it. However the turn then ends, the words are no reply: never
/// shown, and they confirm no steer, so the engine sends `steer-one` again
/// (or drops it with a stop).
#[tokio::test]
async fn a_run_a_stray_cancel_ended_and_never_settled_confirms_no_steer() {
    for ends in UNSETTLED {
        let run = unsettled_after_stray_cancel(ends, RUN_CANCELLED).await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{ends:?}: {:?}", run.events);
        let (status, error) = &done[0];
        let expected = match ends {
            Unsettled::Exit | Unsettled::Silence => DoneStatus::Errored,
            Unsettled::Stop | Unsettled::Interrupt => DoneStatus::Interrupted,
            Unsettled::Preempt => DoneStatus::Completed,
        };
        assert_eq!(*status, expected, "{ends:?}: {done:?}");
        assert_eq!(error.is_some(), expected == DoneStatus::Errored, "{ends:?}: {done:?}");
        if ends == Unsettled::Silence {
            let error = error.as_deref().unwrap_or_default();
            assert!(zeron_proto::is_turn_silence_error(error), "by the watchdog: {error}");
        }
        assert!(
            !transcript_text(&run.events).contains("execution error"),
            "{ends:?}: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "{ends:?}: {:?}", run.events);
    }
}

/// The contrast to the above, on the same ways out: an execution error of
/// agy's own is shown whole, its held last letter never ahead of it. It fails
/// a preempted turn (scrambled, it once read as a clean end), and on a stop it
/// goes out within the message, confirming no steer.
#[tokio::test]
async fn an_execution_error_of_its_own_on_a_prompt_never_settled_is_shown_whole() {
    for ends in UNSETTLED {
        let run = unsettled_after_stray_cancel(ends, RUN_REFUSED).await;
        let shown = transcript_text(&run.events);
        assert!(shown.ends_with(RUN_REFUSED), "{ends:?}: {shown:?}");
        assert_eq!(shown.matches("execution error").count(), 1, "{ends:?}: {shown:?}");
        assert!(shown.trim_end_matches(RUN_REFUSED).ends_with("working "), "{ends:?}: {shown:?}");
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{ends:?}: {:?}", run.events);
        let stopped = matches!(ends, Unsettled::Stop | Unsettled::Interrupt);
        let status = if stopped { DoneStatus::Interrupted } else { DoneStatus::Errored };
        assert_eq!(done[0].0, status, "{ends:?}: {done:?}");
        if ends == Unsettled::Preempt {
            let error = zeron_proto::agent_execution_error("Antigravity", RUN_REFUSED);
            assert_eq!(done[0].1.as_deref(), Some(error.as_str()));
        }
        assert_eq!(run.steered(), usize::from(!stopped), "{ends:?}: {:?}", run.events);
        if ends == Unsettled::Stop {
            let last = |pred: fn(&AgentEvent) -> bool| run.events.iter().rposition(pred);
            let text = last(|e| matches!(e, AgentEvent::TextDelta { .. }));
            let end = last(|e| matches!(e, AgentEvent::AssistantMessageCompleted { .. }));
            assert!(text < end, "within its message: {:?}", run.events);
        }
    }
}

/// As the first of these, where a second steer preempts that prompt on an agy
/// that restores no session, and agy settles it `cancelled` as it exits: the
/// turn fails on the exit, the words dropped.
#[tokio::test]
async fn an_exit_that_cannot_be_resumed_drops_a_run_a_stray_cancel_ended() {
    let run = staged_preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_exit_read_first(),
        "idle-cancel",
        &[
            (&first_text, StageAct::Steer(&[("steer-one", false)])),
            (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
        ],
        &[
            ("FAKE_PREEMPT_NO_RESTORE", "1"),
            ("FAKE_PREEMPT_STRAY", "keep"),
            ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
            ("FAKE_PREEMPT_EXIT_SETTLE", "cancelled"),
            ("FAKE_PREEMPT_EXIT_SAY", RUN_CANCELLED),
        ],
    )
    .await;
    let done = dones(&run.events);
    assert_eq!(done.len(), 1, "{:?}", run.events);
    assert_eq!(done[0].0, DoneStatus::Errored, "{done:?}");
    assert!(!transcript_text(&run.events).contains("execution error"), "{:?}", run.events);
    assert_eq!(run.steered(), 0, "{:?}", run.events);
    assert_eq!(run.prompts(), vec!["idle-cancel", "steer-one"], "{:?}", run.log);
}

/// The same prompt where agy says no turn is running (its response lost): a
/// run the stray cancel ended was never answered, so the turn fails with its
/// steer unconfirmed, never closing clean over it. An error of agy's own
/// fails it too, shown whole, its steer left for the engine as on any refusal
/// there.
#[tokio::test]
async fn a_starved_prompt_a_stray_cancel_ended_never_confirms_its_steer() {
    for said in [RUN_CANCELLED, RUN_REFUSED] {
        let run = staged_preempt_run(
            AcpHarness::antigravity()
                .with_executable(preempt_fixture())
                .with_stop_timeout(Duration::from_millis(3000)),
            "idle-cancel",
            &[
                (&first_text, StageAct::Stop),
                (&stopped_done, StageAct::Steer(&[("steer-one", false)])),
                (&usage_frame, StageAct::Steer(&[("steer-two", false)])),
            ],
            &[
                ("FAKE_PREEMPT_EXT", "1"),
                ("FAKE_PREEMPT_STARVED", "1"),
                ("FAKE_PREEMPT_STRAY", "keep"),
                ("FAKE_PREEMPT_SECOND", "refuse-wedge"),
                ("FAKE_PREEMPT_EXIT_AT_ONCE", "1"),
                ("FAKE_PREEMPT_REFUSAL", said),
            ],
        )
        .await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 2, "{said:?}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Interrupted, "{said:?}: {done:?}");
        assert_eq!(done[1].0, DoneStatus::Errored, "{said:?}: {done:?}");
        assert_eq!(run.received("steering").len(), 1, "{said:?}: {:?}", run.log);
        let shown = transcript_text(&run.events);
        if said == RUN_CANCELLED {
            assert!(!shown.contains("execution error"), "{shown:?}");
        } else {
            assert!(shown.ends_with(RUN_REFUSED), "{shown:?}");
            let error = zeron_proto::agent_execution_error("Antigravity", said);
            assert_eq!(done[1].1.as_deref(), Some(error.as_str()));
        }
        assert_eq!(run.steered(), 0, "{said:?}: {:?}", run.events);
        assert_eq!(run.prompts(), vec!["idle-cancel", "steer-one"], "{said:?}: {:?}", run.log);
    }
}

/// The prompt after a stray cancel (the first turn's own end beat the steer's
/// preempt), answered with `say` and settled `settle` by an agent that exits at
/// once. The exit and the answer race over two channels: `exit_first` has the
/// run read the exit first (the EOF arm), else either may win. Returns the run
/// and its warnings.
async fn exit_after_stray_cancel(
    harness: AcpHarness,
    exit_first: bool,
    settle: &str,
    say: &str,
) -> (PreemptRun, Vec<String>) {
    let mut harness = harness.with_executable(preempt_fixture());
    if exit_first {
        harness = harness.with_exit_read_first();
    }
    let warnings = Warnings::default();
    let guard = tracing::subscriber::set_default(warnings.clone());
    let run = preempt_run(
        harness,
        "idle-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_STRAY", "keep"),
            ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
            ("FAKE_PREEMPT_EXIT_AT_ONCE", "1"),
            ("FAKE_PREEMPT_EXIT_SETTLE", settle),
            ("FAKE_PREEMPT_EXIT_SAY", say),
        ],
        first_text,
    )
    .await;
    drop(guard);
    let warnings = warnings.0.lock().unwrap().clone();
    let case = format!("{settle} {say:?} {exit_first}");
    assert_eq!(
        run.prompts(),
        vec!["idle-cancel", "steer-one"],
        "{case}: {:?}",
        run.log
    );
    assert_eq!(run.received("cancel").len(), 1, "{case}: {:?}", run.log);
    assert_eq!(run.received("exit").len(), 1, "{case}: {:?}", run.log);
    if exit_first {
        assert!(
            !warnings.iter().any(|w| w.contains(SENT_ONCE_MORE)),
            "{case}: the turn arm took the answer: {warnings:?}"
        );
    }
    (run, warnings)
}

/// What the turn arm logs as it sends a prompt spent on a stray cancel again.
const SENT_ONCE_MORE: &str = "sending that prompt once more";
/// What the EOF arm logs where such a prompt's process is gone.
const FAILED_ON_EXIT: &str = "exited after it spent a stray session/cancel";

/// Which arm reads the exit in each round: the EOF arm, forced, then chance.
const EXIT_ROUNDS: [bool; 5] = [true, true, false, false, false];

/// #56731 M7: that prompt, watched for the stray cancel, is answered with the
/// aborted MCP start and agy exits at once. Whichever arm reads it, no server
/// failed (the engine would cool a healthy one down) and the prompt was never
/// answered: the turn fails as the crash it is, its steer unconfirmed for the
/// engine to send again, whether agy settled `end_turn` or `cancelled`. A
/// start that failed for a cause of its own still fails the turn on it,
/// settled `cancelled` too (#57416 M1: read as a stop's end, the failure went
/// unseen and the steer was dropped).
#[tokio::test]
async fn an_exit_after_a_stray_cancel_aborts_agys_mcp_start_reads_as_no_mcp_failure() {
    for (round, exit_first) in EXIT_ROUNDS.into_iter().enumerate() {
        for (settle, said) in [
            ("end_turn", MCP_CANCELLED),
            ("cancelled", MCP_CANCELLED),
            ("end_turn", MCP_EOF),
            ("cancelled", MCP_EOF),
        ] {
            let (run, warnings) =
                exit_after_stray_cancel(AcpHarness::antigravity(), exit_first, settle, said).await;
            let case = format!("{settle} {said:?} {round}");
            let done = dones(&run.events);
            assert_eq!(done.len(), 1, "{case}: {:?}", run.events);
            assert_eq!(done[0].0, DoneStatus::Errored, "{case}: {done:?}");
            let error = done[0].1.as_deref().unwrap_or_default();
            let failed_server = zeron_proto::mcp_init_failure_in_error(error).map(|f| f.server);
            let mcp_errors = run
                .events
                .iter()
                .filter(|e| {
                    matches!(
                        e,
                        AgentEvent::Error { message }
                            if zeron_proto::mcp_init_failure_in_error(message).is_some()
                    )
                })
                .count();
            if said == MCP_CANCELLED {
                assert_eq!(failed_server, None, "{case}: {error}");
                assert!(error.contains("exited unexpectedly"), "{case}: {error}");
                assert_eq!(mcp_errors, 0, "{case}: {:?}", run.events);
                if exit_first {
                    let on_exit = warnings.iter().filter(|w| w.contains(FAILED_ON_EXIT));
                    assert_eq!(on_exit.count(), 1, "{case}: the EOF arm: {warnings:?}");
                }
            } else {
                assert_eq!(failed_server.as_deref(), Some("dia"), "{case}: {error}");
                assert_eq!(mcp_errors, 1, "{case}: {:?}", run.events);
            }
            assert!(
                !transcript_text(&run.events).contains("failed to initialize"),
                "{case}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), 0, "{case}: {:?}", run.events);
        }
    }
}

/// #57179 M3: any agent may spend the stray cancel on that prompt and exit at
/// once: Hermes answers "Stopped waiting…" (`end_turn`, which confirmed a
/// steer it never handled), agy streams its cancel echo and another says
/// nothing, both settling it `cancelled` (read as a stop, which dropped the
/// steer). Whichever arm reads it, the
/// turn fails as the crash it is, the steer unconfirmed, and the agent's
/// answer to the cancel is never shown.
#[tokio::test]
async fn an_exit_after_a_stray_cancel_is_spent_neither_confirms_nor_drops_the_steer() {
    for (round, exit_first) in EXIT_ROUNDS.into_iter().enumerate() {
        let agents: [fn() -> AcpHarness; 3] =
            [AcpHarness::hermes, registry_agent, AcpHarness::antigravity];
        for agent in agents {
            for (settle, said) in [
                ("end_turn", HERMES_STRAY),
                ("cancelled", HERMES_STRAY),
                ("cancelled", AGY_STRAY),
                ("end_turn", RUN_CANCELLED),
                ("cancelled", RUN_CANCELLED),
                ("cancelled", ""),
            ] {
                let case = format!("{:?} {settle} {said:?} {round}", agent().id());
                let (run, warnings) =
                    exit_after_stray_cancel(agent(), exit_first, settle, said).await;
                let done = dones(&run.events);
                assert_eq!(done.len(), 1, "{case}: {:?}", run.events);
                assert_eq!(done[0].0, DoneStatus::Errored, "{case}: {done:?}");
                let error = done[0].1.as_deref().unwrap_or_default();
                assert!(error.contains("exited unexpectedly"), "{case}: {error}");
                assert_eq!(run.steered(), 0, "{case}: {:?}", run.events);
                let shown = transcript_text(&run.events);
                assert!(
                    !shown.contains("Stopped waiting")
                        && !shown.contains(CANCEL_ECHO)
                        && !shown.contains(RUN_CANCELLED),
                    "{case}: {:?}",
                    run.events
                );
                if exit_first {
                    let on_exit = warnings.iter().filter(|w| w.contains(FAILED_ON_EXIT));
                    assert_eq!(on_exit.count(), 1, "{case}: the EOF arm: {warnings:?}");
                }
            }
        }
    }
}

/// The other side of it: a prompt watched for a stray cancel that the agent
/// did answer before it exited ends as it settled, its steer confirmed and
/// all its text shown, the start of a "Stopped waiting…" it turned out not to
/// be included.
#[tokio::test]
async fn an_exit_after_a_real_answer_to_a_watched_prompt_keeps_its_end() {
    let agents: [fn() -> AcpHarness; 2] = [AcpHarness::hermes, AcpHarness::antigravity];
    for agent in agents {
        for (settle, said, steered, status) in [
            ("end_turn", "done", 1, DoneStatus::Completed),
            ("end_turn", "Stopped", 1, DoneStatus::Completed),
            ("end_turn", "", 1, DoneStatus::Completed),
            ("cancelled", "done", 1, DoneStatus::Interrupted),
        ] {
            let case = format!("{:?} {settle} {said:?}", agent().id());
            let (run, warnings) = exit_after_stray_cancel(agent(), true, settle, said).await;
            assert_eq!(
                dones(&run.events),
                vec![(status, None)],
                "{case}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), steered, "{case}: {:?}", run.events);
            assert!(
                transcript_text(&run.events).ends_with(said),
                "{case}: {:?}",
                run.events
            );
            assert!(
                !warnings.iter().any(|w| w.contains(FAILED_ON_EXIT)),
                "{case}: {warnings:?}"
            );
        }
    }
}

/// #57416 M1, for a refusal that is no MCP start: agy's own words for it are
/// shown as they stream (and so confirm the steer), and the turn fails on them
/// whichever arm reads its end and however agy settled it, never ending as a
/// stop's with the error unseen.
#[tokio::test]
async fn an_exit_after_a_refusal_of_a_watched_prompt_fails_the_turn_on_it() {
    const REFUSED: &str = "Request contains an invalid argument.";
    for (round, exit_first) in EXIT_ROUNDS.into_iter().enumerate() {
        for settle in ["end_turn", "cancelled"] {
            let (run, _) =
                exit_after_stray_cancel(AcpHarness::antigravity(), exit_first, settle, REFUSED)
                    .await;
            let case = format!("{settle} {round}");
            let done = dones(&run.events);
            assert_eq!(done.len(), 1, "{case}: {:?}", run.events);
            assert_eq!(done[0].0, DoneStatus::Errored, "{case}: {done:?}");
            let error = done[0].1.as_deref().unwrap_or_default();
            assert!(error.contains(REFUSED), "{case}: {error}");
            let errors = run
                .events
                .iter()
                .filter(|e| matches!(e, AgentEvent::Error { message } if message == error));
            assert_eq!(errors.count(), 1, "{case}: {:?}", run.events);
            assert_eq!(run.steered(), 1, "{case}: {:?}", run.events);
        }
    }
}

/// #57416 M2: a real answer agy's text gate holds to the turn's end (it opens
/// as agy's words for a failed MCP start do) reaches the stray-cancel watch
/// only as the turn ends, and still ends it there: the prompt was answered,
/// so it is not spent on the cancel. It is shown once and confirms the steer,
/// and the turn ends as it settled: no crash (the EOF arm), and not sent once
/// more (the turn arm).
#[tokio::test]
async fn an_exit_after_an_answer_the_gate_held_is_not_spent_on_the_stray_cancel() {
    const HELD: &str = "The MCP server 'docs' is up again.";
    for (round, exit_first) in EXIT_ROUNDS.into_iter().enumerate() {
        for (settle, status) in [
            ("cancelled", DoneStatus::Interrupted),
            ("end_turn", DoneStatus::Completed),
        ] {
            let (run, warnings) =
                exit_after_stray_cancel(AcpHarness::antigravity(), exit_first, settle, HELD).await;
            let case = format!("{settle} {round}");
            assert_eq!(
                dones(&run.events),
                vec![(status, None)],
                "{case}: {:?}",
                run.events
            );
            assert_eq!(run.steered(), 1, "{case}: {:?}", run.events);
            assert_eq!(
                transcript_text(&run.events).matches(HELD).count(),
                1,
                "{case}: {:?}",
                run.events
            );
            assert!(
                !warnings
                    .iter()
                    .any(|w| w.contains(FAILED_ON_EXIT) || w.contains(SENT_ONCE_MORE)),
                "{case}: {warnings:?}"
            );
        }
    }
}

/// #57179 M2: agy logs the MCP start our cancel aborted on stderr too, and a
/// crash quotes its last stderr lines. Past a cancel of ours (a steer's
/// preempt, or a stray one the next prompt met) those words are left out, so
/// the engine reads no failed server off the crash. A server that failed for
/// a cause of its own is still named, and so is one where no cancel of ours
/// went out.
#[tokio::test]
async fn a_crash_names_no_mcp_server_our_cancel_aborted_on_stderr() {
    const ABORTED: [&str; 2] = [
        "MCP load failed for dia: calling \"initialize\": context canceled",
        "E1219 05:18:16.013000 4242 turn.go:108] Failed to append MCP servers from specs: MCP load failed for dia: failed to get tools: context canceled",
    ];
    const FAILED: &str = "MCP load failed for dia: calling \"initialize\": EOF";
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Cancel {
        Preempt,
        Stray,
        None,
    }
    for (cancel, stderr, names) in [
        (Cancel::Preempt, ABORTED[0], false),
        (Cancel::Preempt, ABORTED[1], false),
        (Cancel::Preempt, FAILED, true),
        (Cancel::Stray, ABORTED[0], false),
        (Cancel::Stray, ABORTED[1], false),
        (Cancel::Stray, FAILED, true),
        (Cancel::None, ABORTED[0], true),
        (Cancel::None, ABORTED[1], true),
    ] {
        let case = format!("{cancel:?} {stderr}");
        let mut env = vec![
            ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
            ("FAKE_PREEMPT_EXIT_CODE", "3"),
            ("FAKE_PREEMPT_EXIT_STDERR", stderr),
        ];
        let (first, steers): (&str, &[&str]) = match cancel {
            Cancel::Preempt => ("cancel-then-exit", &["steer-one"]),
            Cancel::Stray => {
                env.push(("FAKE_PREEMPT_STRAY", "keep"));
                env.push(("FAKE_PREEMPT_SECOND", "cancel-then-exit"));
                env.push(("FAKE_PREEMPT_EXIT_AT_ONCE", "1"));
                ("idle-cancel", &["steer-one"])
            }
            Cancel::None => {
                env.push(("FAKE_PREEMPT_EXIT_AT_ONCE", "1"));
                ("cancel-then-exit", &[])
            }
        };
        let run = preempt_run(
            AcpHarness::antigravity().with_executable(preempt_fixture()),
            first,
            steers,
            &env,
            |event| usage_frame(event) || first_text(event),
        )
        .await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "{case}: {:?}", run.events);
        assert_eq!(done[0].0, DoneStatus::Errored, "{case}: {done:?}");
        let error = done[0].1.as_deref().unwrap_or_default();
        assert!(error.contains("exited unexpectedly"), "{case}: {error}");
        assert!(error.contains("code 3"), "{case}: {error}");
        assert_eq!(
            zeron_proto::mcp_init_failure_in_error(error).map(|f| f.server),
            names.then(|| "dia".to_owned()),
            "{case}: {error}"
        );
        assert_eq!(error.contains("MCP load failed"), names, "{case}: {error}");
        assert_eq!(
            run.received("cancel").len(),
            usize::from(cancel != Cancel::None),
            "{case}: {:?}",
            run.log
        );
    }
}

/// Collects the fields of every warning logged on this thread.
#[derive(Clone, Default)]
struct Warnings(std::sync::Arc<std::sync::Mutex<Vec<String>>>);

impl tracing::Subscriber for Warnings {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        *metadata.level() <= tracing::Level::WARN
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Fields(String);
        impl tracing::field::Visit for Fields {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                self.0.push_str(&format!("{field}={value:?} "));
            }
        }
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        self.0.lock().unwrap().push(fields.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// #55771 M3: an agent that dies while its turn is stopped shows the member
/// no crash, so the warning says how it went: its exit status, however the
/// EOF raced it, and the last of its stderr, secrets redacted.
#[tokio::test]
async fn a_crash_during_a_stop_logs_its_cause() {
    for round in 0..6 {
        let warnings = Warnings::default();
        let guard = tracing::subscriber::set_default(warnings.clone());
        let run = staged_preempt_run(
            registry_agent().with_executable(preempt_fixture()),
            "cancel-then-exit",
            &[(&usage_frame, StageAct::Stop)],
            &[
                ("FAKE_PREEMPT_EXIT_SETTLE", "none"),
                ("FAKE_PREEMPT_EXIT_CODE", "3"),
                ("FAKE_PREEMPT_EXIT_STDERR", "lost the model, token ya29.s3cret-tok"),
            ],
        )
        .await;
        drop(guard);
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Interrupted, None)],
            "{round}: {:?}",
            run.events
        );
        let warnings = warnings.0.lock().unwrap().clone();
        let said: Vec<_> = warnings
            .iter()
            .filter(|w| w.contains("before it settled a stopped turn"))
            .collect();
        assert_eq!(said.len(), 1, "{round}: {warnings:?}");
        assert!(said[0].contains("code 3"), "{round}: {said:?}");
        assert!(said[0].contains("lost the model"), "{round}: {said:?}");
        assert!(!said[0].contains("s3cret"), "{round}: {said:?}");
    }
}

/// Runs `first` against the fake with its session setup held
/// `FAKE_PREEMPT_SETUP_MS`, sending `steers` as soon as the run is spawned:
/// they reach the mailbox while the session is still being set up, before
/// `SessionStarted`.
async fn setup_steer_run(
    harness: AcpHarness,
    first: &str,
    steers: Vec<SteerMessage>,
) -> PreemptRun {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received.jsonl");
    let (ctl, steer, _token) = controls();
    let mut req = request(first);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env
        .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
    req.env.insert("FAKE_PREEMPT_SETUP_MS".into(), "800".into());
    let started = std::time::Instant::now();
    let mut stream = harness.run(req, ctl).await.expect("run starts");
    for message in steers {
        steer.send(message).await.unwrap();
    }
    drop(steer);
    let mut events = Vec::new();
    let finished = tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(event) = stream.next().await {
            events.push(event.expect("stream event"));
        }
    })
    .await;
    assert!(finished.is_ok(), "run never ended: {events:?}");
    let elapsed = started.elapsed();
    let log = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    PreemptRun {
        events,
        log,
        elapsed,
    }
}

/// #31717: a steer that reaches the run while its session is still being
/// set up rides the run's first prompt, joined to it, rather than preempt
/// that prompt the moment it is sent (which, on agy, cancels the MCP
/// servers it is still starting). One prompt, no cancel, the steer's
/// boundary ahead of the reply, one clean Done.
#[tokio::test]
async fn a_steer_sent_during_setup_rides_the_first_prompt() {
    for harness in [AcpHarness::antigravity(), registry_agent()] {
        let id = harness.id();
        let run = setup_steer_run(
            harness.with_executable(preempt_fixture()),
            "first",
            vec![SteerMessage::text("steer-one")],
        )
        .await;
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{id:?}: {:?}",
            run.events
        );
        assert_eq!(run.prompts(), vec!["first\n\nsteer-one"], "{id:?}: {:?}", run.log);
        assert_eq!(run.received("cancel").len(), 0, "{id:?}: {:?}", run.log);
        assert_eq!(run.steered(), 1, "{id:?}: {:?}", run.events);
        assert_eq!(replied(&run, "first\n\nsteer-one"), 1, "{id:?}: {:?}", run.events);
        let started = run
            .position(|e| matches!(e, AgentEvent::SessionStarted { .. }))
            .expect("started");
        let steered = run
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .expect("steered");
        let reply = run
            .position(|e| matches!(e, AgentEvent::TextDelta { text } if text.starts_with("reply:")))
            .expect("reply");
        assert!(started < steered && steered < reply, "{id:?}: {:?}", run.events);
        assert!(run.elapsed < Duration::from_secs(8), "{id:?}: {:?}", run.elapsed);
    }
}

/// #31717: steers queued during setup keep their mailbox order across a
/// configuration change. The plain steer before it rides the first prompt;
/// the one carrying a configuration waits until the session is quiet and
/// runs as its own turn under it; the one after it waits behind it and
/// runs after it, never ahead.
#[tokio::test]
async fn setup_steers_keep_their_order_across_a_configuration_change() {
    let mut switched = request("steer-with-config");
    switched.model = None;
    let run = setup_steer_run(
        registry_agent().with_executable(preempt_fixture()),
        "first",
        vec![
            SteerMessage::text("steer-plain"),
            SteerMessage {
                config: Some(Box::new(switched)),
                ..SteerMessage::text("steer-with-config")
            },
            SteerMessage::text("steer-after-config"),
        ],
    )
    .await;
    assert!(
        dones(&run.events)
            .iter()
            .all(|(status, error)| *status == DoneStatus::Completed && error.is_none()),
        "{:?}",
        run.events
    );
    assert!(!dones(&run.events).is_empty(), "{:?}", run.events);
    assert_eq!(
        run.prompts(),
        vec!["first\n\nsteer-plain", "steer-with-config", "steer-after-config"],
        "{:?}",
        run.log
    );
    assert_eq!(replied(&run, "first\n\nsteer-plain"), 1, "{:?}", run.events);
    assert_eq!(replied(&run, "steer-with-config"), 1, "{:?}", run.events);
    assert_eq!(replied(&run, "steer-after-config"), 1, "{:?}", run.events);
    assert_eq!(pids(&run).len(), 1, "{:?}", run.log);
}

/// A steer's preempt that the agent settles `cancelled` and then exits on,
/// before anything else. The fake's answer and its exit land together, so
/// the unbiased select reads either first (the EOF arm or the turn arm, which
/// wins most rounds): each case runs 24 times, so the EOF arm is all but
/// certain to be taken. Antigravity drops a
/// prompt cancelled before its first output (its cancel echo, streamed
/// right before the settle, is no output), and the run's own first prompt
/// is in no steer ledger: retiring is not safe, so the turn fails as the
/// crash it is and never closes clean, which would silently lose that
/// prompt. Devin keeps such a prompt: the turn never reads `Interrupted`
/// (which drops the steers). Either way the steer stays unconfirmed for the
/// engine and nothing more is answered in the gone process.
#[tokio::test]
async fn an_exit_after_a_preempt_settles_never_loses_the_first_prompt_or_the_steers() {
    for round in 0..24 {
        // Live agy streams its cancel echo right before it settles
        // `cancelled`; the echo is no progress, so the first prompt is still
        // unstarted. Both shapes: with the echo and without.
        for (shape, env) in [
            ("no echo", &[][..]),
            ("echo", &[("FAKE_PREEMPT_ECHO", CANCEL_ECHO)][..]),
        ] {
            let run = preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "cancel-then-exit",
                &["steer-one"],
                env,
                usage_frame,
            )
            .await;
            let done = dones(&run.events);
            assert_eq!(
                done.len(),
                1,
                "antigravity {shape} {round}: {:?}",
                run.events
            );
            assert_eq!(
                done[0].0,
                DoneStatus::Errored,
                "antigravity {shape} {round}: the unstarted first prompt is not lost silently: {:?}",
                run.events
            );
            assert!(done[0].1.is_some(), "antigravity {shape} {round}: {done:?}");
            assert_eq!(run.steered(), 0, "antigravity {shape} {round}");
            assert_eq!(replied(&run, "steer-one"), 0, "antigravity {shape} {round}");
            assert_eq!(
                transcript_text(&run.events).matches(CANCEL_ECHO).count(),
                0,
                "antigravity {shape} {round}: the echo is never shown: {:?}",
                run.events
            );
            assert_eq!(
                run.received("cancel").len(),
                1,
                "antigravity {shape} {round}: {:?}",
                run.log
            );
            assert_eq!(
                run.received("exit").len(),
                1,
                "antigravity {shape} {round}: {:?}",
                run.log
            );
        }

        let run = preempt_run(
            AcpHarness::devin().with_executable(preempt_fixture()),
            "cancel-then-exit",
            &["steer-one"],
            &[],
            usage_frame,
        )
        .await;
        let done = dones(&run.events);
        assert_eq!(done.len(), 1, "devin {round}: {:?}", run.events);
        assert_ne!(
            done[0].0,
            DoneStatus::Interrupted,
            "devin {round}: no one stopped the turn: {:?}",
            run.events
        );
        assert_eq!(run.steered(), 0, "devin {round}");
        assert_eq!(replied(&run, "steer-one"), 0, "devin {round}");
        assert_eq!(
            run.received("exit").len(),
            1,
            "devin {round}: {:?}",
            run.log
        );
    }
}

/// A turn stop the agent answers by ending its turn (`end_turn`, its end
/// beating the cancel) and exiting at once still reads as stopped, in the
/// EOF arm as in the turn arm. So does one it exits on without ever
/// answering (`none`, #55293 m1), as one it never answers does: no crash.
#[tokio::test]
async fn a_stop_the_agent_exits_on_reads_as_stopped() {
    use zeron_harness::TurnControl;
    for settle in ["cancelled", "end_turn", "none"] {
        for round in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let log = dir.path().join("received.jsonl");
            let (mut ctl, steer, _token) = controls();
            drop(steer);
            let turn = TurnControl::default();
            ctl.turn = turn.clone();
            let mut req = request("cancel-then-exit");
            req.model = None;
            req.cwd = dir.path().display().to_string();
            req.env
                .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
            req.env
                .insert("FAKE_PREEMPT_EXIT_SETTLE".into(), settle.into());
            let harness = AcpHarness::antigravity().with_executable(preempt_fixture());
            let mut stream = harness.run(req, ctl).await.expect("run starts");
            let mut events = Vec::new();
            let mut stopped = false;
            let finished = tokio::time::timeout(Duration::from_secs(15), async {
                while let Some(event) = stream.next().await {
                    let event = event.expect("stream event");
                    if !stopped && usage_frame(&event) {
                        stopped = true;
                        turn.stop_turn();
                    }
                    events.push(event);
                }
            })
            .await;
            assert!(
                finished.is_ok(),
                "{settle} {round}: run never ended: {events:?}"
            );
            assert_eq!(
                dones(&events),
                vec![(DoneStatus::Interrupted, None)],
                "{settle} {round}: {events:?}"
            );
            let exits = std::fs::read_to_string(&log)
                .unwrap_or_default()
                .lines()
                .filter(|line| line.contains("\"exit\""))
                .count();
            assert_eq!(exits, 1, "{settle} {round}");
        }
    }
}

/// What Hermes answers a prompt it spends a stray `session/cancel` on.
const HERMES_STRAY: &str = "Stopped waiting for another Hermes process on this session.";

/// Asserts the steer's prompt went out after the idle cancel, was answered
/// `reply:<steer>` once and confirmed by exactly one `Steered`, ahead of
/// that reply, and that the agent's answer to the stray cancel never
/// reached the transcript.
fn steer_answered_once(events: &[AgentEvent], steer: &str, label: &str) {
    let reply = format!("reply:{steer}");
    let steered: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, AgentEvent::Steered { .. }))
        .map(|(at, _)| at)
        .collect();
    let replies: Vec<_> = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, AgentEvent::TextDelta { text } if *text == reply))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(steered.len(), 1, "{label}: {events:?}");
    assert_eq!(replies.len(), 1, "{label}: {events:?}");
    assert!(steered[0] < replies[0], "{label}: {events:?}");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains(HERMES_STRAY))),
        "{label}: {events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{label}: {events:?}"
    );
}

/// The idle-cancel race (Wave S1 Review 1 P2-3; Hermes live, 2026-12-09):
/// a steer's preempting cancel lands just as the turn finishes of itself.
/// The prompt settles `end_turn`; the run goes on with the steer behind its
/// boundary, as for any preempt. The agent kept the stray cancel and spends
/// it on that next prompt: it answers only "Stopped waiting for
/// another Hermes process on this session." (Hermes), fails it (Hermes
/// 0.20), or settles it `cancelled`. None of those confirms the steer. The
/// prompt goes once more, in the same process, and only its real answer
/// confirms the steer.
#[tokio::test]
async fn a_steer_whose_cancel_the_turns_end_beat_survives_the_agent_spending_it() {
    for stray in ["swallow", "error", "cancelled"] {
        for harness in [
            AcpHarness::hermes(),
            AcpHarness::fx(),
            AcpHarness::devin(),
            registry_agent(),
        ] {
            let id = harness.id();
            let label = format!("{id:?} {stray}");
            let run = preempt_run(
                harness.with_executable(preempt_fixture()),
                "idle-cancel",
                &["steer-one"],
                &[("FAKE_PREEMPT_STRAY", stray)],
                first_text,
            )
            .await;
            assert_eq!(
                dones(&run.events),
                vec![(DoneStatus::Completed, None)],
                "{label}: one run, one Done: {:?}",
                run.events
            );
            assert_eq!(run.received("cancel").len(), 1, "{label}");
            assert_eq!(
                run.received("stray-spent").len(),
                1,
                "{label}: {:?}",
                run.log
            );
            assert_eq!(
                run.prompts(),
                vec!["idle-cancel", "steer-one", "steer-one"],
                "{label}: the spent prompt goes once more, nothing else"
            );
            steer_answered_once(&run.events, "steer-one", &label);
            let pids: std::collections::HashSet<_> =
                run.log.iter().map(|e| e["pid"].clone()).collect();
            assert_eq!(pids.len(), 1, "{label}: never restarted");
        }
    }
}

/// The same race against an agent that drops the stray cancel: the steers
/// go once, confirmed by their answer. The prompt the turn answered showed
/// output, so it is never re-sent with them as an unstarted one.
#[tokio::test]
async fn a_steer_whose_cancel_the_turns_end_beat_never_re_sends_the_answered_prompt() {
    let run = preempt_run(
        AcpHarness::hermes().with_executable(preempt_fixture()),
        "idle-cancel",
        &["steer-one", "steer-two"],
        &[("FAKE_PREEMPT_STRAY", "keep")],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.prompts(), vec!["idle-cancel", "steer-one\n\nsteer-two"]);
    assert!(run.received("stray-spent").is_empty());
    assert_eq!(run.steered(), 2, "{:?}", run.events);
    assert_eq!(
        replied(&run, "steer-one\n\nsteer-two"),
        1,
        "{:?}",
        run.events
    );
}

/// A turn stop whose cancel the turn's own end beat leaves the same stray
/// cancel: the member's next message, which the agent spends it on, is
/// sent once more and confirmed only by its real answer.
#[tokio::test]
async fn the_message_after_a_stop_the_turns_end_beat_survives_the_agent_spending_it() {
    use zeron_harness::TurnControl;
    for stray in ["swallow", "error", "cancelled"] {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("received.jsonl");
        let (mut ctl, steer, _token) = controls();
        let turn = TurnControl::default();
        ctl.turn = turn.clone();
        let mut steer = Some(steer);
        let mut req = request("idle-cancel");
        req.model = None;
        req.cwd = dir.path().display().to_string();
        req.env
            .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
        req.env.insert("FAKE_PREEMPT_STRAY".into(), stray.into());
        let harness = AcpHarness::hermes().with_executable(preempt_fixture());
        let mut stream = harness.run(req, ctl).await.expect("run starts");
        let mut events = Vec::new();
        let mut stopped = false;
        let finished = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(event) = stream.next().await {
                let event = event.expect("stream event");
                if !stopped && first_text(&event) {
                    stopped = true;
                    turn.stop_turn();
                }
                let done = matches!(event, AgentEvent::Done { .. });
                events.push(event);
                if done {
                    match dones(&events).len() {
                        1 => {
                            steer
                                .as_ref()
                                .unwrap()
                                .send(SteerMessage {
                                    prompt: "next".into(),
                                    prompt_prefix: None,
                                    message_id: None,
                                    attachments: Vec::new(),
                                    config: None,
                                    non_preemptive: false,
                                })
                                .await
                                .unwrap();
                        }
                        _ => {
                            steer.take();
                        }
                    }
                }
            }
        })
        .await;
        assert!(finished.is_ok(), "{stray}: run never ended: {events:?}");
        let received: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let prompts: Vec<_> = received
            .iter()
            .filter(|e| e["event"] == "prompt")
            .map(|e| e["text"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            dones(&events),
            vec![
                (DoneStatus::Interrupted, None),
                (DoneStatus::Completed, None)
            ],
            "{stray}: {events:?}"
        );
        assert_eq!(prompts, vec!["idle-cancel", "next", "next"], "{stray}");
        assert_eq!(
            received
                .iter()
                .filter(|e| e["event"] == "stray-spent")
                .count(),
            1,
            "{stray}: {received:?}"
        );
        steer_answered_once(&events, "next", stray);
        let first_done = events
            .iter()
            .position(|e| matches!(e, AgentEvent::Done { .. }))
            .unwrap();
        let steered = events
            .iter()
            .position(|e| matches!(e, AgentEvent::Steered { .. }))
            .unwrap();
        assert!(first_done < steered, "{stray}: {events:?}");
    }
}

/// A busy-session cancel can reach an idle session too (Review 1 P2-3): a
/// late frame past the turn's own tail reads as a self-continued turn, so a
/// steer then cancels with no prompt in flight and flushes. The agent keeps
/// that stray cancel, and the steer's prompt after the flush is watched like
/// any other after one: spent on the cancel, it goes once more, and only its
/// real answer confirms the steer. So with agy, whose Cascade that cancel met
/// still running: it answers with its cancel echo (`say`, #57731 M2), then may
/// fail calls of the turn before (#96268).
#[tokio::test]
async fn a_steer_after_a_busy_session_cancel_survives_the_agent_spending_it() {
    for (stray, closes) in [
        ("swallow", "none"),
        ("error", "none"),
        ("cancelled", "none"),
        ("say", "none"),
        ("say", "bare"),
        ("say", "reshaped"),
        ("say", "spawn"),
    ] {
        let case = format!("{stray}, closes {closes}");
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("received.jsonl");
        let (ctl, steer, _token) = controls();
        let mut steer = Some(steer);
        let mut req = request("busy-cancel");
        req.model = None;
        req.cwd = dir.path().display().to_string();
        req.env
            .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
        req.env.insert("FAKE_PREEMPT_STRAY".into(), stray.into());
        req.env
            .insert("FAKE_PREEMPT_STRAY_SAY".into(), AGY_STRAY.into());
        req.env
            .insert("FAKE_PREEMPT_STRAY_SETTLE".into(), "cancelled".into());
        req.env.insert(
            "FAKE_PREEMPT_STRAY_CLOSES".into(),
            calls_closed_late(closes).into(),
        );
        req.env
            .insert("FAKE_PREEMPT_STRAY_CLOSES_HOW".into(), closes.into());
        let harness = if stray == "say" {
            AcpHarness::antigravity()
        } else {
            AcpHarness::hermes()
        }
        .with_executable(preempt_fixture());
        let mut stream = harness.run(req, ctl).await.expect("run starts");
        let mut events = Vec::new();
        let finished = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(event) = stream.next().await {
                let event = event.expect("stream event");
                // The first turn is over: steer just after its late frame
                // (0.7s on, past OWN_TAIL), well inside BUSY_RECENT.
                if matches!(event, AgentEvent::Done { .. })
                    && let Some(sender) = steer.take()
                {
                    tokio::spawn(async move {
                        tokio::time::sleep(Duration::from_millis(1100)).await;
                        sender.send(SteerMessage::text("steer-one")).await.unwrap();
                    });
                }
                events.push(event);
            }
        })
        .await;
        assert!(finished.is_ok(), "{case}: run never ended: {events:?}");
        let log: Vec<serde_json::Value> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let received = |name: &str| log.iter().filter(|e| e["event"] == name).count();
        assert_eq!(received("late-frame"), 1, "{case}: {log:?}");
        // No prompt was in flight: the one cancel is the busy-session one.
        assert_eq!(received("cancel"), 1, "{case}: {log:?}");
        assert_eq!(received("stray-spent"), 1, "{case}: {log:?}");
        let prompts: Vec<&str> = log
            .iter()
            .filter(|e| e["event"] == "prompt")
            .map(|e| e["text"].as_str().unwrap())
            .collect();
        assert_eq!(
            prompts,
            vec!["busy-cancel", "steer-one", "steer-one"],
            "{case}: the spent prompt goes once more, nothing else"
        );
        assert_eq!(
            dones(&events),
            vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
            "{case}: {events:?}"
        );
        assert!(
            !transcript_text(&events).contains(CANCEL_ECHO),
            "{case}: {events:?}"
        );
        // That cancel has no prompt to settle, so its flush lets a held spawn
        // go: the agent's late failure of it says nothing until teardown.
        let closed = if closes == "spawn" {
            Closed::AfterTheSteer
        } else {
            Closed::AheadOfTheSteer
        };
        earlier_calls_closed_once(&events, closes, closed, &case);
        steer_answered_once(&events, "steer-one", &case);
    }
}

/// An agent that advertises `_session/steering` but answers it
/// method-not-found is steered by preemption instead, at once.
#[tokio::test]
async fn an_unimplemented_steering_extension_falls_back_to_preemption() {
    let run = preempt_run(
        AcpHarness::hermes().with_executable(preempt_fixture()),
        "fake-ext",
        &["steer-one"],
        &[("FAKE_PREEMPT_EXT", "1")],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.received("steering").len(), 1);
    assert_eq!(run.received("cancel").len(), 1);
    assert_eq!(run.steered(), 1);
    assert_eq!(replied(&run, "steer-one"), 1);
    assert_eq!(run.prompts(), vec!["fake-ext", "steer-one"]);
}

/// Agents added from the ACP registry steer mid-turn like the built-in ones.
#[test]
fn registry_agents_steer_mid_turn() {
    let agent = zeron_proto::RegistryAgent::new("example-agent").unwrap();
    let harness = AcpHarness::registry(agent, "Example");
    assert!(harness.supports_steering());
    assert_eq!(harness.steering_mode(), SteeringMode::StepBoundary);
    assert_eq!(AcpHarness::fx().steering_mode(), SteeringMode::StepBoundary);
}

/// A steer before the prompt's first output: an agent that might drop the
/// cancelled prompt from its history gets it again with the steers, so the
/// person's first message is never silently lost. Devin keeps it (verified),
/// so only the steer goes.
#[tokio::test]
async fn a_steer_before_the_first_output_resends_the_prompt_where_it_might_be_dropped() {
    for (harness, resends) in [
        (AcpHarness::antigravity(), true),
        (AcpHarness::hermes(), true),
        (AcpHarness::fx(), true),
        (registry_agent(), true),
        (AcpHarness::devin(), false),
    ] {
        let id = harness.id();
        let run = preempt_run(
            harness.with_executable(preempt_fixture()),
            "silent",
            &["steer-one"],
            &[],
            |e| matches!(e, AgentEvent::SessionStarted { .. }),
        )
        .await;
        let second = if resends {
            "silent\n\nsteer-one"
        } else {
            "steer-one"
        };
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None)],
            "{id:?}: {:?}",
            run.events
        );
        assert_eq!(run.prompts(), vec!["silent", second], "{id:?}");
        assert_eq!(replied(&run, second), 1, "{id:?}: {:?}", run.events);
        assert_eq!(run.steered(), 1, "{id:?}");
    }
}

/// The cancel lands between steps and the agent still starts a command
/// that outlives the preempt deadline: the deadline holds while it runs, so
/// the command is never killed, and the steer runs in the same process once
/// the cancelled prompt settles.
#[tokio::test]
async fn a_tool_started_after_the_cancel_holds_the_preempt_deadline() {
    let run = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(300)),
        "tool-after-cancel",
        &["steer-one"],
        &[("FAKE_PREEMPT_TOOL_MS", "1200")],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        run.received("tool-end").iter().any(|e| e["id"] == "t2"),
        "the command ran to its end: {:?}",
        run.log
    );
    assert_eq!(run.prompts(), vec!["tool-after-cancel", "steer-one"]);
    assert_eq!(replied(&run, "steer-one"), 1);
    let pids: std::collections::HashSet<_> = run.log.iter().map(|e| e["pid"].clone()).collect();
    assert_eq!(pids.len(), 1, "never retired: {:?}", run.log);
}

/// The settle and the deadline, either side of each other: settled inside
/// the deadline, the steer runs in the same process; past it, the process
/// is retired with the steer unconfirmed (for the engine to resume).
#[tokio::test]
async fn a_settle_inside_the_deadline_keeps_the_process_and_one_past_it_retires() {
    let inside = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(900)),
        "slow-cancel",
        &["steer-one"],
        &[("FAKE_PREEMPT_SETTLE_MS", "300")],
        first_text,
    )
    .await;
    assert_eq!(dones(&inside.events), vec![(DoneStatus::Completed, None)]);
    assert_eq!(inside.steered(), 1);
    assert_eq!(inside.prompts(), vec!["slow-cancel", "steer-one"]);
    assert_eq!(replied(&inside, "steer-one"), 1);

    let past = preempt_run(
        AcpHarness::antigravity()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(300)),
        "slow-cancel",
        &["steer-one"],
        &[("FAKE_PREEMPT_SETTLE_MS", "1500")],
        first_text,
    )
    .await;
    assert_eq!(dones(&past.events), vec![(DoneStatus::Completed, None)]);
    assert_eq!(past.steered(), 0, "unconfirmed, for the engine to resume");
    assert_eq!(past.prompts(), vec!["slow-cancel"]);
}

/// An agent that advertises no way to restore a session is never retired
/// for a slow cancel (a fresh process would lose the conversation): the
/// steer waits for the prompt to settle and runs in the same process.
#[tokio::test]
async fn an_agent_without_a_restore_is_never_retired_for_a_slow_cancel() {
    let run = preempt_run(
        registry_agent()
            .with_executable(preempt_fixture())
            .with_preempt_timeout(Duration::from_millis(300)),
        "slow-cancel",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_SETTLE_MS", "1200"),
            ("FAKE_PREEMPT_NO_RESTORE", "1"),
        ],
        first_text,
    )
    .await;
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert_eq!(run.steered(), 1);
    assert_eq!(run.prompts(), vec!["slow-cancel", "steer-one"]);
    assert_eq!(replied(&run, "steer-one"), 1);
    let pids: std::collections::HashSet<_> = run.log.iter().map(|e| e["pid"].clone()).collect();
    assert_eq!(pids.len(), 1, "never retired: {:?}", run.log);
}

// ---------------------------------------------------------------------------
// Antigravity's cancel echo: agy_acp_server answers Pill's own
// `session/cancel` (steer preempt, turn stop, interrupt) by streaming "The
// request was cancelled by the client." as assistant text before it settles
// the prompt `cancelled`. It never reaches the transcript (`cancel_echo`).
// ---------------------------------------------------------------------------

const CANCEL_ECHO: &str = "The request was cancelled by the client.";

/// What a cancelled turn streamed: prose cut mid-sentence, then the echo
/// behind a blank line, as agy_acp_server 1.5.2 leads it.
fn cut_off_echo() -> String {
    format!("halfway through a sent\n\n{CANCEL_ECHO}\n")
}

/// The wire shape first seen live: the echo glued straight onto the cut
/// prose, with no separator.
fn glued_echo() -> String {
    format!("halfway through a sent{CANCEL_ECHO}")
}

/// A steer cutting into the prose: the prose before the echo stays, the echo
/// goes, glued on or behind a separator, whether it arrives whole or a few
/// characters at a time, and the steer's reply follows in the same session.
#[tokio::test]
async fn a_steer_drops_antigravitys_cancel_echo_and_keeps_the_prose_before_it() {
    for echo in [glued_echo(), cut_off_echo()] {
        for split in ["0", "1", "3", "7"] {
            let case = format!("split {split}, echo {echo:?}");
            let run = preempt_run(
                AcpHarness::antigravity().with_executable(preempt_fixture()),
                "stream",
                &["steer-one"],
                &[
                    ("FAKE_PREEMPT_ECHO", &echo),
                    ("FAKE_PREEMPT_ECHO_SPLIT", split),
                ],
                first_text,
            )
            .await;
            let text = transcript_text(&run.events);
            assert!(
                !text.contains("cancelled by the client"),
                "{case}: {text:?}"
            );
            assert!(
                text.contains("working halfway through a sentreply:steer-one"),
                "{case}: {text:?}"
            );
            assert_eq!(
                dones(&run.events),
                vec![(DoneStatus::Completed, None)],
                "{case}"
            );
            assert_eq!(run.steered(), 1, "{case}");
            assert_eq!(run.prompts(), vec!["stream", "steer-one"], "{case}");
            assert!(
                !run.events
                    .iter()
                    .any(|e| matches!(e, AgentEvent::Error { .. })),
                "{case}: {:?}",
                run.events
            );
        }
    }
}

/// A steer before the prompt's first output: the echo is all the cancelled
/// prompt said, which is no progress, so the prompt (which Antigravity drops)
/// still goes again with the steer.
#[tokio::test]
async fn a_cancel_echo_alone_is_no_progress_for_the_preempt_re_send() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "silent",
        &["steer-one"],
        &[
            ("FAKE_PREEMPT_ECHO", &format!("\n{CANCEL_ECHO}")),
            ("FAKE_PREEMPT_ECHO_SPLIT", "5"),
        ],
        |e| matches!(e, AgentEvent::SessionStarted { .. }),
    )
    .await;
    assert_eq!(
        run.prompts(),
        vec!["silent", "silent\n\nsteer-one"],
        "{:?}",
        run.events
    );
    assert_eq!(replied(&run, "silent\n\nsteer-one"), 1, "{:?}", run.events);
    assert_eq!(transcript_text(&run.events), "reply:silent\n\nsteer-one");
}

/// A steer's reply that quotes the phrase is a new, uncancelled turn: it
/// passes untouched.
#[tokio::test]
async fn the_turn_after_a_preempt_may_quote_the_cancel_echo() {
    let run = preempt_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        "stream",
        &[CANCEL_ECHO],
        &[("FAKE_PREEMPT_ECHO", CANCEL_ECHO)],
        first_text,
    )
    .await;
    assert_eq!(replied(&run, CANCEL_ECHO), 1, "{:?}", run.events);
    assert_eq!(
        transcript_text(&run.events).matches(CANCEL_ECHO).count(),
        1,
        "{:?}",
        run.events
    );
}

/// A turn no cancel touched passes the phrase through untouched.
#[tokio::test]
async fn an_uncancelled_antigravity_turn_quoting_the_cancel_echo_passes_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let (ctl, steer, _token) = controls();
    // No steers: the run ends with its turn.
    drop(steer);
    let mut req = request(CANCEL_ECHO);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    let events = run_to_end(
        &AcpHarness::antigravity().with_executable(preempt_fixture()),
        req,
        ctl,
    )
    .await;
    assert_eq!(transcript_text(&events), format!("reply:{CANCEL_ECHO}"));
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)]);
}

/// A steer into an unowned, self-continued turn (no prompt of Pill's in
/// flight) cancels it and flushes: the adapter has no prompt to echo that
/// cancel into, so the gate stays disarmed, and the queued prompt's reply,
/// which quotes the phrase, passes through whole.
#[tokio::test]
async fn a_busy_session_flush_never_arms_the_cancel_echo_gate() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received.jsonl");
    let (ctl, steer, _token) = controls();
    let mut steer = Some(steer);
    let mut req = request("self-continue");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env
        .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
    let harness = AcpHarness::antigravity().with_executable(preempt_fixture());
    let mut stream = harness.run(req, ctl).await.expect("run starts");
    let mut events = Vec::new();
    let finished = tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            // The first turn is over: steer once the agent has visibly
            // carried on by itself (its late frames start at 0.7s, past
            // OWN_TAIL, and keep coming until cancelled).
            if matches!(event, AgentEvent::Done { .. })
                && let Some(sender) = steer.take()
            {
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(1200)).await;
                    sender.send(SteerMessage::text(CANCEL_ECHO)).await.unwrap();
                });
            }
            events.push(event);
        }
    })
    .await;
    assert!(finished.is_ok(), "run never ended: {events:?}");
    let log: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let received = |name: &str| log.iter().filter(|e| e["event"] == name).count();
    // The busy-session flush ran: one cancel, which stopped the unowned
    // turn, then the steer as a fresh prompt.
    assert_eq!(received("cancel"), 1, "{log:?}");
    assert_eq!(received("self-continue-stopped"), 1, "{log:?}");
    let prompts: Vec<&str> = log
        .iter()
        .filter(|e| e["event"] == "prompt")
        .map(|e| e["text"].as_str().unwrap())
        .collect();
    assert_eq!(prompts, vec!["self-continue", CANCEL_ECHO], "{log:?}");
    let reply = format!("reply:{CANCEL_ECHO}");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if *text == reply)),
        "{events:?}"
    );
    let text = transcript_text(&events);
    assert!(text.ends_with(&reply), "{text:?}");
    assert_eq!(text.matches(CANCEL_ECHO).count(), 1, "{text:?}");
    assert!(
        dones(&events)
            .iter()
            .all(|done| *done == (DoneStatus::Completed, None)),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
        "{events:?}"
    );
}

/// Runs the fake's `self-continue` (a turn that ends, then an unowned,
/// self-continued turn on the wire from 0.7 s on) and sends `steers`, each
/// `(ms after the first Done, text, non_preemptive)`, then closes the
/// mailbox and collects the run.
async fn self_continue_run(
    harness: AcpHarness,
    steers: &[(u64, &str, bool)],
    env: &[(&str, &str)],
) -> PreemptRun {
    unowned_run(harness, "self-continue", steers, env, None).await
}

/// [`self_continue_run`] for the fake's `first` prompt, the turn stopped
/// `stop_at` ms after the first Done when given.
async fn unowned_run(
    harness: AcpHarness,
    first: &str,
    steers: &[(u64, &str, bool)],
    env: &[(&str, &str)],
    stop_at: Option<u64>,
) -> PreemptRun {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("received.jsonl");
    let (mut ctl, steer, _token) = controls();
    let turn = zeron_harness::TurnControl::default();
    ctl.turn = turn.clone();
    let mut steer = Some(steer);
    let mut req = request(first);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env
        .insert("FAKE_PREEMPT_LOG".into(), log.display().to_string());
    for (key, value) in env {
        req.env.insert((*key).into(), (*value).into());
    }
    let steers: Vec<(u64, String, bool)> = steers
        .iter()
        .map(|(at, text, non_preemptive)| (*at, (*text).to_owned(), *non_preemptive))
        .collect();
    let started = std::time::Instant::now();
    let mut stream = harness.run(req, ctl).await.expect("run starts");
    let mut events = Vec::new();
    let finished = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(event) = stream.next().await {
            let event = event.expect("stream event");
            if matches!(event, AgentEvent::Done { .. })
                && let Some(sender) = steer.take()
            {
                let steers = steers.clone();
                let turn = turn.clone();
                tokio::spawn(async move {
                    let done_at = tokio::time::Instant::now();
                    for (at, text, non_preemptive) in steers {
                        tokio::time::sleep_until(done_at + Duration::from_millis(at)).await;
                        sender
                            .send(SteerMessage {
                                non_preemptive,
                                ..SteerMessage::text(text)
                            })
                            .await
                            .unwrap();
                    }
                    if let Some(at) = stop_at {
                        tokio::time::sleep_until(done_at + Duration::from_millis(at)).await;
                        turn.stop_turn();
                        // The mailbox stays open a moment: a held steer the
                        // stop left behind would be sent in it.
                        tokio::time::sleep(Duration::from_millis(1500)).await;
                    }
                    drop(sender);
                });
            }
            events.push(event);
        }
    })
    .await;
    assert!(finished.is_ok(), "run never ended: {events:?}");
    let elapsed = started.elapsed();
    let log = std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    PreemptRun {
        events,
        log,
        elapsed,
    }
}

/// A system steer (`non_preemptive`) into an unowned, self-continued turn
/// never cancels it (that would cut the agent's own work, such as a
/// background wake): it is held until the wire goes quiet, however long past
/// the silent-call cap the wire stays live, then runs as a fresh prompt in
/// the same session and process.
#[tokio::test]
async fn a_non_preemptive_steer_waits_out_a_self_continued_turn() {
    for harness in [AcpHarness::antigravity(), AcpHarness::hermes()] {
        let id = harness.id();
        let run = self_continue_run(
            // A live wire is waited out past the silent-call cap, however
            // long it runs: never cancelled.
            harness
                .with_executable(preempt_fixture())
                .with_quiet_steer_timing(None, Some(Duration::from_millis(300))),
            // Steered 1.2 s on, while the agent carries on by itself (its
            // frames run from 0.7 s to about 3.2 s, then stop of themselves).
            &[(1200, "system-note", true)],
            &[("FAKE_PREEMPT_SELF_STEPS", "25")],
        )
        .await;
        assert!(
            run.received("cancel").is_empty(),
            "{id:?}: the self-continued turn was never cancelled: {:?}",
            run.log
        );
        assert!(
            run.received("self-continue-stopped").is_empty(),
            "{id:?}: {:?}",
            run.log
        );
        let ended = run
            .log
            .iter()
            .position(|e| e["event"] == "self-continue-ended")
            .expect("the self-continued turn ran to its own end");
        let prompted = run
            .log
            .iter()
            .position(|e| e["event"] == "prompt" && e["text"] == "system-note")
            .expect("the system steer was sent");
        assert!(
            ended < prompted,
            "{id:?}: sent only once the session went quiet: {:?}",
            run.log
        );
        assert_eq!(
            run.prompts(),
            vec!["self-continue", "system-note"],
            "{id:?}"
        );
        steer_answered_once(&run.events, "system-note", &format!("{id:?}"));
        assert_eq!(
            dones(&run.events),
            vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
            "{id:?}: {:?}",
            run.events
        );
        assert_eq!(
            run.received("new").len(),
            1,
            "{id:?}: one process, one session"
        );
    }
}

/// A member's steer behind a system steer held for a self-continued turn
/// cancels that turn at once (the busy-session cancel and flush), and the
/// flush carries both, as one prompt each confirmed by its own boundary.
#[tokio::test]
async fn a_member_steer_behind_a_held_system_steer_cancels_the_self_continued_turn() {
    let run = self_continue_run(
        AcpHarness::antigravity().with_executable(preempt_fixture()),
        // The agent carries on by itself for 10 s unless cancelled.
        &[(1200, "system-note", true), (1600, "steer-one", false)],
        &[],
    )
    .await;
    assert_eq!(run.received("cancel").len(), 1, "{:?}", run.log);
    assert_eq!(
        run.received("self-continue-stopped").len(),
        1,
        "{:?}",
        run.log
    );
    assert_eq!(
        run.prompts(),
        vec!["self-continue", "system-note\n\nsteer-one"],
        "{:?}",
        run.log
    );
    assert_eq!(
        run.steered(),
        2,
        "each steer its own boundary: {:?}",
        run.events
    );
    assert_eq!(
        replied(&run, "system-note\n\nsteer-one"),
        1,
        "{:?}",
        run.events
    );
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
    assert!(
        run.elapsed < Duration::from_secs(9),
        "cancelled at once, not waited out: {:?}",
        run.elapsed
    );
}

/// An open call on a silent wire (one the agent never says closed) holds
/// a system steer only until the silent-call cap: past it the steer is sent
/// with no cancel, as a fresh prompt the agent answers.
#[tokio::test]
async fn a_phantom_open_call_releases_held_system_steers_without_a_cancel() {
    let run = unowned_run(
        AcpHarness::hermes()
            .with_executable(preempt_fixture())
            .with_quiet_steer_timing(None, Some(Duration::from_millis(800))),
        "phantom-call",
        // The call opens 0.7 s on; the wire is silent from about 3.7 s.
        &[(1200, "system-note", true)],
        &[],
        None,
    )
    .await;
    assert_eq!(run.received("phantom-call").len(), 1, "{:?}", run.log);
    assert!(
        run.received("cancel").is_empty(),
        "never cancelled: {:?}",
        run.log
    );
    assert_eq!(run.prompts(), vec!["phantom-call", "system-note"]);
    steer_answered_once(&run.events, "system-note", "phantom");
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
}

/// Several system steers held behind one self-continued turn go as one
/// prompt once it is quiet, each confirmed by its own boundary, with no
/// cancel.
#[tokio::test]
async fn system_steers_held_together_go_as_one_prompt() {
    let run = self_continue_run(
        AcpHarness::hermes().with_executable(preempt_fixture()),
        &[(1200, "note-one", true), (1500, "note-two", true)],
        &[("FAKE_PREEMPT_SELF_STEPS", "15")],
    )
    .await;
    assert!(run.received("cancel").is_empty(), "{:?}", run.log);
    assert_eq!(run.prompts(), vec!["self-continue", "note-one\n\nnote-two"]);
    assert_eq!(run.steered(), 2, "{:?}", run.events);
    assert_eq!(replied(&run, "note-one\n\nnote-two"), 1, "{:?}", run.events);
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
}

/// A member's steer behind a hold once the session is quiet (the hold not
/// yet looked again) sends them all at once, joined, with no cancel: there
/// is no unowned turn left to cut.
#[tokio::test]
async fn a_member_steer_behind_a_hold_on_a_quiet_session_sends_them_all_without_a_cancel() {
    let run = self_continue_run(
        // The hold looks only every 5 s: steered 1.2 s on, it looks next at
        // 6.2 s, while the wire (frames to about 1.7 s) is quiet from about
        // 4.7 s. The member's steer at 5.4 s meets the quiet session.
        AcpHarness::hermes()
            .with_executable(preempt_fixture())
            .with_quiet_steer_timing(Some(Duration::from_secs(5)), None),
        &[(1200, "system-note", true), (5400, "steer-one", false)],
        &[("FAKE_PREEMPT_SELF_STEPS", "10")],
    )
    .await;
    assert!(run.received("cancel").is_empty(), "{:?}", run.log);
    assert_eq!(
        run.received("self-continue-ended").len(),
        1,
        "{:?}",
        run.log
    );
    assert_eq!(
        run.prompts(),
        vec!["self-continue", "system-note\n\nsteer-one"],
        "{:?}",
        run.log
    );
    assert_eq!(run.steered(), 2, "{:?}", run.events);
    assert_eq!(
        dones(&run.events),
        vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
        "{:?}",
        run.events
    );
}

/// A stop while system steers are held ends the turn Interrupted and drops
/// them: nothing is sent after it, and nothing is cancelled.
#[tokio::test]
async fn a_stop_during_a_hold_drops_the_held_steers() {
    let run = unowned_run(
        AcpHarness::hermes().with_executable(preempt_fixture()),
        "self-continue",
        &[(1200, "system-note", true)],
        &[("FAKE_PREEMPT_SELF_STEPS", "15")],
        Some(1600),
    )
    .await;
    assert_eq!(run.prompts(), vec!["self-continue"], "{:?}", run.log);
    assert!(run.received("cancel").is_empty(), "{:?}", run.log);
    assert_eq!(run.steered(), 0, "{:?}", run.events);
    assert_eq!(
        dones(&run.events),
        vec![
            (DoneStatus::Completed, None),
            (DoneStatus::Interrupted, None)
        ],
        "{:?}",
        run.events
    );
}

/// A turn stop and an interrupt send the same `session/cancel`: the echo
/// stays out of the transcript, the prose before it stays in, and the turn
/// ends Interrupted with no error.
#[tokio::test]
async fn a_stop_or_an_interrupt_drops_antigravitys_cancel_echo() {
    use zeron_harness::TurnControl;
    for interrupt in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (mut ctl, steer, token) = controls();
        let turn = TurnControl::default();
        ctl.turn = turn.clone();
        let mut req = request("stream");
        req.model = None;
        req.cwd = dir.path().display().to_string();
        req.env.insert("FAKE_PREEMPT_ECHO".into(), cut_off_echo());
        req.env.insert("FAKE_PREEMPT_ECHO_SPLIT".into(), "4".into());
        let harness = AcpHarness::antigravity().with_executable(preempt_fixture());
        let mut stream = harness.run(req, ctl).await.expect("run starts");
        let mut events = Vec::new();
        let mut cancelled = false;
        let finished = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = stream.next().await {
                let event = event.expect("stream event");
                let done = matches!(event, AgentEvent::Done { .. });
                if !cancelled && first_text(&event) {
                    cancelled = true;
                    if interrupt {
                        token.cancel();
                    } else {
                        turn.stop_turn();
                    }
                }
                events.push(event);
                if done {
                    break;
                }
            }
        })
        .await;
        drop(steer);
        assert!(
            finished.is_ok(),
            "interrupt {interrupt}: run never ended: {events:?}"
        );
        let text = transcript_text(&events);
        assert!(
            !text.contains("cancelled by the client"),
            "interrupt {interrupt}: {text:?}"
        );
        assert!(
            text.ends_with("working halfway through a sent"),
            "interrupt {interrupt}: {text:?}"
        );
        assert_eq!(
            dones(&events),
            vec![(DoneStatus::Interrupted, None)],
            "interrupt {interrupt}: {events:?}"
        );
        assert!(
            !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "interrupt {interrupt}: {events:?}"
        );
    }
}

/// Antigravity's usage-limit banner arrives as assistant text and an
/// `end_turn`: the turn must settle Errored with the banner (never Completed),
/// the banner must stay out of the transcript, and the adapter process must be
/// retired so the retry starts on a fresh grant — the stream ends even though
/// the steering mailbox is still open and agy itself stays up.
async fn antigravity_quota_run(prompt: &str) -> Vec<AgentEvent> {
    let dir = tempfile::tempdir().unwrap();
    let harness = AcpHarness::antigravity().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"),
    );
    let (ctl, _steer, _) = controls();
    let mut req = request(prompt);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    run_to_end(&harness, req, ctl).await
}

fn transcript_text(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn antigravity_quota_banner_single_chunk_errors_and_retires_the_adapter() {
    let events = antigravity_quota_run("quota-single").await;
    assert_eq!(
        dones(&events),
        vec![(
            DoneStatus::Errored,
            Some(
                "Usage Limit Reached\n\nYou have reached your current quota for this period. \
                 Your limit will reset in 51 minutes, 9 seconds."
                    .into()
            )
        )],
        "{events:?}"
    );
    assert!(!transcript_text(&events).contains("Usage Limit"), "{events:?}");
}

#[tokio::test]
async fn antigravity_quota_banner_split_after_tool_call_is_caught() {
    let events = antigravity_quota_run("quota-split").await;
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    let error = done[0].1.clone().unwrap();
    assert!(error.starts_with("Usage Limit Reached"), "{error}");
    assert!(error.ends_with("reset in 3 days, 59 minutes."), "{error}");
    // Prose before the tool call is kept; the banner is not.
    assert_eq!(transcript_text(&events), "Checking the repo.");
    assert!(events.iter().any(|e| matches!(e, AgentEvent::ToolCall { .. })));
}

/// Review 1 P2-5: the banner after output already streamed in the same
/// segment (pill-router's after-output mock) is caught too.
#[tokio::test]
async fn antigravity_quota_banner_after_streamed_output_is_caught() {
    let events = antigravity_quota_run("quota-after").await;
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored);
    assert!(done[0].1.as_deref().is_some_and(|e| e.ends_with("reset in 2 hours, 5 minutes.")), "{done:?}");
    assert_eq!(transcript_text(&events), "I will start by reading the files.\n");
}

/// itm_01M9Y8HBV7AP0F66M0SGPP9KF1: agy hitting the limit mid-turn appends
/// the banner straight onto the reply's text (no newline) and flushes the
/// open tool call as failed: the turn fails on the banner and the adapter is
/// retired, the text before it is kept and the banner is not.
#[tokio::test]
async fn antigravity_quota_banner_glued_onto_partial_output_is_caught() {
    let events = antigravity_quota_run("quota-glued").await;
    assert_eq!(
        dones(&events),
        vec![(
            DoneStatus::Errored,
            Some(
                "Usage Limit Reached\n\nYou have reached your current quota for this period. \
                 Your limit will reset in 4 minutes, 2 seconds."
                    .into()
            )
        )],
        "{events:?}"
    );
    assert_eq!(transcript_text(&events), "Checking the repo.Now running the tests.");
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AgentEvent::ToolResult { is_error: true, .. })),
        "the flushed call closes: {events:?}"
    );
}

/// Review 1 P2-1: a background child's call between the glued banner and
/// `end_turn` (agy streams children on the parent's session) must not
/// release the banner: the turn still fails on it and the child's call
/// stays tagged under its spawn chip.
#[tokio::test]
async fn antigravity_quota_banner_glued_before_a_child_frame_is_caught() {
    const SESSION: &str = "agy-1";
    const CHILD: &str = "3b66c827f5cd911bb63dca61984985c7";
    let brain = tempfile::tempdir().unwrap();
    let write = |conversation: &str, steps: &[serde_json::Value]| {
        let dir = brain.path().join(conversation).join(".system_generated").join("logs");
        std::fs::create_dir_all(&dir).unwrap();
        let body: String = steps.iter().map(|s| format!("{s}\n")).collect();
        std::fs::write(dir.join("transcript_full.jsonl"), body).unwrap();
    };
    write(
        SESSION,
        &[
            serde_json::json!({"step_index": 4, "type": "PLANNER_RESPONSE", "status": "DONE",
            "tool_calls": [{"name": "invoke_subagent", "args": {"Subagents": [
                {"Role": "Fixture Helper", "TypeName": "self", "Model": "inherit", "Prompt": "Help"}
            ]}}]}),
            serde_json::json!({"step_index": 5, "type": "INVOKE_SUBAGENT", "status": "DONE",
                "content": format!("Created the following subagents:\n{{\n  \"conversationId\":  \"{CHILD}\"\n}}\n")}),
        ],
    );
    write(
        CHILD,
        &[serde_json::json!({"step_index": 0, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "content": format!("<SYSTEM_MESSAGE>\n[Message] timestamp=t sender={SESSION} priority=P content=Help\n</SYSTEM_MESSAGE>")})],
    );
    let dir = tempfile::tempdir().unwrap();
    let harness = AcpHarness::antigravity()
        .with_executable(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"),
        )
        .with_sessions_root(brain.path());
    let (ctl, _steer, _) = controls();
    let mut req = request("quota-glued-child");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    let events = run_to_end(&harness, req, ctl).await;
    let done = dones(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(done[0].0, DoneStatus::Errored, "{events:?}");
    assert!(
        done[0].1.as_deref().is_some_and(|e| e.starts_with("Usage Limit Reached")
            && e.ends_with("reset in 7 minutes, 1 second.")),
        "{done:?}"
    );
    assert_eq!(transcript_text(&events), "Spawning a helper.Waiting on the helper.");
    // The child's call went out, tagged, while the banner stayed held.
    assert!(
        events.iter().any(|e| matches!(e,
            AgentEvent::Subagent { parent_tool_use_id, .. }
                if parent_tool_use_id == &format!("antigravity-subagent:{CHILD}"))),
        "{events:?}"
    );
}

#[tokio::test]
async fn antigravity_prose_glued_to_the_banner_that_goes_on_completes_normally() {
    let dir = tempfile::tempdir().unwrap();
    let harness = AcpHarness::antigravity().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"),
    );
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("quota-glued-prose");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    let events = run_to_end(&harness, req, ctl).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(
        transcript_text(&events),
        "It said:Usage Limit Reached\n\nYou have reached your current quota for this period.\n\nSo I waited for the reset."
    );
}

/// Review 1 R1: a turn stopped or interrupted while a glued banner is held
/// never fails on the usage limit, so the held text is the reply's own: it
/// goes out as prose (`flush_release`) instead of being caught and dropped,
/// and the turn ends Interrupted with no error.
#[tokio::test]
async fn antigravity_stop_or_interrupt_releases_a_held_glued_banner() {
    use zeron_harness::TurnControl;
    const HELD: &str = "Usage Limit Reached\n\nYou have reached your current quota for this period. \
                        Your limit will reset in 9 minutes.";
    for interrupt in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let harness = AcpHarness::antigravity().with_executable(
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"),
        );
        let (mut ctl, steer, token) = controls();
        let turn = TurnControl::default();
        ctl.turn = turn.clone();
        let mut req = request("quota-held");
        req.model = None;
        req.cwd = dir.path().display().to_string();
        let mut stream = harness.run(req, ctl).await.expect("run starts");
        let mut events = Vec::new();
        let mut cancelled = false;
        let finished = tokio::time::timeout(Duration::from_secs(10), async {
            while let Some(event) = stream.next().await {
                let event = event.expect("stream event");
                let done = matches!(event, AgentEvent::Done { .. });
                if !cancelled && matches!(&event, AgentEvent::TextDelta { text } if text.starts_with("Quoting")) {
                    cancelled = true;
                    if interrupt {
                        token.cancel();
                    } else {
                        turn.stop_turn();
                    }
                }
                events.push(event);
                if done {
                    break;
                }
            }
        })
        .await;
        drop(steer);
        assert!(finished.is_ok(), "interrupt {interrupt}: run never ended: {events:?}");
        assert_eq!(
            transcript_text(&events),
            format!("Quoting it:{HELD}"),
            "interrupt {interrupt}: {events:?}"
        );
        assert_eq!(
            dones(&events),
            vec![(DoneStatus::Interrupted, None)],
            "interrupt {interrupt}: {events:?}"
        );
        assert!(
            !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "interrupt {interrupt}: {events:?}"
        );
    }
}

#[tokio::test]
async fn antigravity_prose_quoting_the_banner_completes_normally() {
    let dir = tempfile::tempdir().unwrap();
    let harness = AcpHarness::antigravity().with_executable(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-antigravity-acp.sh"),
    );
    // Drop the mailbox so the persistent session ends after its turn.
    let (ctl, steer, _) = controls();
    drop(steer);
    let mut req = request("quota-prose");
    req.model = None;
    req.cwd = dir.path().display().to_string();
    let events = run_to_end(&harness, req, ctl).await;
    assert_eq!(dones(&events), vec![(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(
        transcript_text(&events),
        "Usage of the quota API: when you see Usage Limit Reached\nYou have reached your current quota, wait."
    );
}

// ---------------------------------------------------------------------------
// Deferred steer confirmation (bugs #9139, waves/active #9454): a steer's
// `Steered` boundary retires it from the engine's at-least-once ledger, so
// it goes out only once the agent took the prompt carrying it (its first
// real output, or a clean settle). A prompt that wedges, errors or dies
// before either leaves its steers unconfirmed for the engine to re-dispatch.
// The fake agent is written by the test itself (`CONFIRM_FAKE`).
// ---------------------------------------------------------------------------

const CONFIRM_FAKE: &str = r##"#!/usr/bin/env python3
"""A fake ACP agent for deferred steer confirmation (bugs #9139). How it
answers each prompt of a process that loaded no session is given in order by
$FAKE_CONFIRM_PLAN (comma-separated); any later prompt, and every prompt of
a process that loaded one, answers "reply:<text>" and ends its turn.

  silent   nothing at all until cancelled, then settles `cancelled`
           ($FAKE_CONFIRM_SETTLE_MS later, after $FAKE_CONFIRM_ECHO if set)
  stream   streams "working " until cancelled, then settles as `silent`
  hang     nothing ever, and never settles (agy_acp_server's post-cancel wedge)
  empty    ends its turn at once with no output
  maxtokens  settles `max_tokens` at once with no output (a cut turn)
  partialmax streams "partial:<text>", then settles `max_tokens`
  thought  a thought, then 0.3s later its reply
  request  asks a permission, then 0.4s after the answer ends its turn
           with no output
  quota    streams $FAKE_CONFIRM_BANNER as its reply and ends its turn
  slow     nothing for 1s, then its reply
  reply    "reply:<text>"
  dispatch      its local model proxy's dispatch line on stderr, then
                $FAKE_CONFIRM_TTFT_MS (default 900) later its reply
  dispatchhang  the dispatch line on stderr, then nothing ever
  markersilent  the dispatch line on stderr, then as `silent`
  mcphang       its MCP manager's "still connecting after 1m0s:
                $FAKE_CONFIRM_MCP" line on stderr, then nothing ever
  mcpsilent     that line on stderr, then as `silent`
  mcpwedge      nothing ever; a cancel makes it say "MCP load failed for
                $FAKE_CONFIRM_MCP_FAILED: context canceled" on stderr 15ms
                later (agy cutting a server it was still starting)
  mcpfailsilent that "MCP load failed" line on stderr at once, then as
                `silent`

Every prompt, cancel and load is appended to $FAKE_CONFIRM_LOG as a JSON
line with the process id.
"""
import json
import os
import sys
import threading
import time

LOG = os.environ.get("FAKE_CONFIRM_LOG")
PLAN = [step for step in os.environ.get("FAKE_CONFIRM_PLAN", "").split(",") if step]
SETTLE_MS = int(os.environ.get("FAKE_CONFIRM_SETTLE_MS", "0"))
ECHO = os.environ.get("FAKE_CONFIRM_ECHO", "")
BANNER = os.environ.get("FAKE_CONFIRM_BANNER", "")
TTFT_MS = int(os.environ.get("FAKE_CONFIRM_TTFT_MS", "900"))
MCP = os.environ.get("FAKE_CONFIRM_MCP", "dia")
MCP_FAILED = os.environ.get("FAKE_CONFIRM_MCP_FAILED", "dia")
LOAD_FAILED = "E1219 05:18:16.013000 4242 turn.go:108] Failed to append MCP servers from specs: MCP load failed for " + MCP_FAILED + ": context canceled"
DISPATCH = "I1219 00:02:22.533236 6193885184 proxy_server.py:106] Proxy extracted model from path: gemini-4-neon-high"
lock = threading.Lock()
state = {"loaded": False, "prompts": 0, "cancelled": False}
answers = {}


def log(event, **fields):
    if not LOG:
        return
    with lock:
        with open(LOG, "a") as handle:
            handle.write(json.dumps({"pid": os.getpid(), "event": event, **fields}) + "\n")


def emit(frame):
    with lock:
        sys.stdout.write(json.dumps(frame) + "\n")
        sys.stdout.flush()


def chunk(session, text, kind="agent_message_chunk"):
    emit({"method": "session/update", "params": {"sessionId": session, "update": {
        "sessionUpdate": kind, "content": {"type": "text", "text": text}}}})


def settle(ident, reason):
    emit({"id": ident, "result": {"stopReason": reason}})


def until_cancelled(session, ident, stream):
    for _ in range(400):
        if state["cancelled"]:
            time.sleep(SETTLE_MS / 1000)
            if ECHO:
                chunk(session, ECHO)
            settle(ident, "cancelled")
            return
        if stream:
            chunk(session, "working ")
        time.sleep(0.05)
    settle(ident, "end_turn")


def say_stderr(line):
    sys.stderr.write(line + "\n")
    sys.stderr.flush()


def run(session, ident, how, text, n):
    if how in ("dispatch", "dispatchhang", "markersilent"):
        say_stderr(DISPATCH)
    if how in ("mcphang", "mcpsilent"):
        say_stderr("W1219 05:18:16.000000 4242 mcp_manager.go:212] MCP servers still connecting after 1m0s: " + MCP)
    if how == "mcpfailsilent":
        say_stderr(LOAD_FAILED)
    if how in ("silent", "markersilent", "mcpsilent", "mcpfailsilent"):
        until_cancelled(session, ident, False)
    elif how == "stream":
        until_cancelled(session, ident, True)
    elif how in ("hang", "dispatchhang", "mcphang", "mcpwedge"):
        return
    elif how == "dispatch":
        time.sleep(TTFT_MS / 1000)
        chunk(session, "reply:" + text)
        settle(ident, "end_turn")
    elif how == "empty":
        settle(ident, "end_turn")
    elif how == "maxtokens":
        settle(ident, "max_tokens")
    elif how == "partialmax":
        chunk(session, "partial:" + text)
        settle(ident, "max_tokens")
    elif how == "thought":
        chunk(session, "thinking", "agent_thought_chunk")
        time.sleep(0.3)
        chunk(session, "reply:" + text)
        settle(ident, "end_turn")
    elif how == "request":
        ask = 900 + n
        answered = threading.Event()
        answers[ask] = answered
        emit({"id": ask, "method": "session/request_permission", "params": {
            "sessionId": session, "toolCall": {"toolCallId": "perm-%d" % n},
            "options": [{"optionId": "once", "name": "Allow once", "kind": "allow_once"},
                        {"optionId": "no", "name": "Reject", "kind": "reject_once"}]}})
        answered.wait(10)
        log("answered", id=ask)
        time.sleep(0.4)
        settle(ident, "end_turn")
    elif how == "quota":
        chunk(session, BANNER)
        settle(ident, "end_turn")
    elif how == "slow":
        time.sleep(1.0)
        chunk(session, "reply:" + text)
        settle(ident, "end_turn")
    else:
        chunk(session, "reply:" + text)
        settle(ident, "end_turn")


for line in sys.stdin:
    frame = json.loads(line)
    method = frame.get("method")
    ident = frame.get("id")
    params = frame.get("params") or {}
    if method is None:
        if ident in answers:
            answers[ident].set()
        continue
    if method == "initialize":
        emit({"id": ident, "result": {"protocolVersion": 1, "agentCapabilities": {
            "loadSession": True, "sessionCapabilities": {"list": {}, "resume": {}}}}})
    elif method == "session/new":
        log("new")
        emit({"id": ident, "result": {"sessionId": "confirm-session"}})
    elif method in ("session/load", "session/resume"):
        state["loaded"] = True
        log("load", method=method, sessionId=params.get("sessionId"))
        emit({"id": ident, "result": {}})
    elif method == "session/cancel":
        log("cancel")
        state["cancelled"] = True
        if state.get("how") == "mcpwedge":
            threading.Timer(0.015, say_stderr, [LOAD_FAILED]).start()
    elif method in ("session/set_config_option", "session/set_mode", "session/set_model"):
        emit({"id": ident, "result": {}})
    elif method == "session/prompt":
        session = params.get("sessionId")
        text = "".join(block.get("text", "") for block in params.get("prompt", []))
        state["prompts"] += 1
        n = state["prompts"]
        state["cancelled"] = False
        how = PLAN[n - 1] if not state["loaded"] and n <= len(PLAN) else "reply"
        state["how"] = how
        log("prompt", text=text, how=how)
        threading.Thread(target=run, args=(session, ident, how, text, n), daemon=True).start()
    elif ident is not None:
        emit({"id": ident, "error": {"code": -32601, "message": "Method not found"}})
"##;

/// When a stage of steers goes in.
enum When {
    /// At the first event that matches.
    Event(fn(&AgentEvent) -> bool),
    /// Once the agent has received this many prompts.
    Prompts(usize),
    /// Once the run has ended this many turns.
    Dones(usize),
}

struct ConfirmRun {
    /// Every event, with when it arrived (from the run's start).
    events: Vec<(Duration, AgentEvent)>,
    log: Vec<serde_json::Value>,
    elapsed: Duration,
}

impl ConfirmRun {
    fn events(&self) -> Vec<AgentEvent> {
        self.events.iter().map(|(_, e)| e.clone()).collect()
    }

    fn prompts(&self) -> Vec<String> {
        self.log
            .iter()
            .filter(|e| e["event"] == "prompt")
            .map(|e| e["text"].as_str().unwrap().to_owned())
            .collect()
    }

    fn received(&self, event: &str) -> usize {
        self.log.iter().filter(|e| e["event"] == event).count()
    }

    fn steered(&self) -> Vec<usize> {
        self.positions(|e| matches!(e, AgentEvent::Steered { .. }))
    }

    fn positions(&self, pred: impl Fn(&AgentEvent) -> bool) -> Vec<usize> {
        self.events
            .iter()
            .enumerate()
            .filter(|(_, (_, e))| pred(e))
            .map(|(i, _)| i)
            .collect()
    }

    fn first(&self, pred: impl Fn(&AgentEvent) -> bool) -> usize {
        self.positions(pred)
            .first()
            .copied()
            .unwrap_or_else(|| panic!("no such event: {:?}", self.events()))
    }
}

fn read_log(path: &std::path::Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// Runs `first` against the fake (`plan` says how it answers each prompt),
/// sending each stage's steers when its moment comes; the mailbox closes
/// once the last stage is in.
async fn confirm_run(
    harness: impl FnOnce(PathBuf) -> AcpHarness,
    first: &str,
    plan: &str,
    env: &[(&str, &str)],
    stages: Vec<(When, Vec<&str>)>,
) -> ConfirmRun {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("fake-confirm-acp.py");
    std::fs::write(&fake, CONFIRM_FAKE).unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let log = dir.path().join("received.jsonl");
    let (ctl, steer, _token) = controls();
    let mut steer = Some(steer);
    let mut req = request(first);
    req.model = None;
    req.cwd = dir.path().display().to_string();
    req.env.insert("FAKE_CONFIRM_LOG".into(), log.display().to_string());
    req.env.insert("FAKE_CONFIRM_PLAN".into(), plan.into());
    for (key, value) in env {
        req.env.insert((*key).into(), (*value).into());
    }
    let mut stages: std::collections::VecDeque<_> = stages.into();
    let started = std::time::Instant::now();
    let mut stream = harness(fake).run(req, ctl).await.expect("run starts");
    let mut events: Vec<(Duration, AgentEvent)> = Vec::new();
    let mut tick = tokio::time::interval(Duration::from_millis(20));
    let finished = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let event = tokio::select! {
                event = stream.next() => match event {
                    Some(event) => Some(event.expect("stream event")),
                    None => break,
                },
                _ = tick.tick() => None,
            };
            if let Some(event) = &event {
                events.push((started.elapsed(), event.clone()));
            }
            while let Some((when, _)) = stages.front() {
                let due = match when {
                    When::Event(pred) => event.as_ref().is_some_and(pred),
                    When::Prompts(n) => {
                        read_log(&log).iter().filter(|e| e["event"] == "prompt").count() >= *n
                    }
                    When::Dones(n) => {
                        events
                            .iter()
                            .filter(|(_, e)| matches!(e, AgentEvent::Done { .. }))
                            .count()
                            >= *n
                    }
                };
                if !due {
                    break;
                }
                let (_, texts) = stages.pop_front().unwrap();
                let sender = steer.as_ref().expect("mailbox open");
                for text in texts {
                    sender
                        .send(SteerMessage {
                            prompt: text.into(),
                            prompt_prefix: None,
                            message_id: None,
                            attachments: Vec::new(),
                            config: None,
                            non_preemptive: false,
                        })
                        .await
                        .unwrap();
                }
                if stages.is_empty() {
                    steer = None;
                }
            }
        }
    })
    .await;
    assert!(
        finished.is_ok(),
        "run never ended: {:?}",
        events.iter().map(|(_, e)| e).collect::<Vec<_>>()
    );
    ConfirmRun {
        events,
        log: read_log(&log),
        elapsed: started.elapsed(),
    }
}

fn agy(fake: PathBuf) -> AcpHarness {
    AcpHarness::antigravity().with_executable(fake)
}

fn session_started(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::SessionStarted { .. })
}

fn working(event: &AgentEvent) -> bool {
    matches!(event, AgentEvent::TextDelta { text } if text.starts_with("working"))
}

const AGY_ECHO: &str = "The request was cancelled by the client.";

/// The 17:13:40Z repro (bugs #9139): the first prompt is preempted before
/// its first output by three steers, the prompt carrying them gets no byte
/// back (agy_acp_server wedged on the cancel), and a fourth steer arrives
/// into the wedge. No `Steered` is ever sent for the dead prompt: all four
/// steers stay in the engine's ledger. The wedge is bounded by the
/// post-cancel stall (not ten minutes of turn silence), the turn ends
/// Errored, and the process is retired.
#[tokio::test]
async fn a_prompt_wedged_after_a_preempt_confirms_none_of_its_steers() {
    let run = confirm_run(
        |fake| agy(fake).with_post_cancel_stall(Some(Duration::from_millis(1200))),
        "skywards",
        "silent,hang",
        &[("FAKE_CONFIRM_SETTLE_MS", "300"), ("FAKE_CONFIRM_ECHO", AGY_ECHO)],
        vec![
            (When::Event(session_started), vec!["negotiate", "get it to 1000"]),
            (When::Event(session_started), vec!["sweep"]),
            (When::Prompts(2), vec!["later"]),
        ],
    )
    .await;
    assert_eq!(run.steered(), Vec::<usize>::new(), "{:?}", run.events());
    let dones = dones(&run.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    let error = dones[0].1.clone().unwrap_or_default();
    // A process wedge, never a turn silence: Antigravity's session retires
    // after one of those, and this one must be resumed in a fresh process.
    assert!(!zeron_proto::is_turn_silence_error(&error), "{error}");
    assert!(error.contains("didn't respond"), "{error}");
    assert!(error.contains("after cancelling the earlier turn"), "{error}");
    assert_eq!(
        run.prompts(),
        vec!["skywards", "skywards\n\nnegotiate\n\nget it to 1000\n\nsweep"],
        "the wedged process got nothing more: {:?}",
        run.log
    );
    assert!(run.received("cancel") >= 2, "{:?}", run.log);
    assert!(
        run.elapsed < Duration::from_secs(8),
        "bounded by the post-cancel stall, not turn silence: {:?}",
        run.elapsed
    );
    assert!(
        !run.events()
            .iter()
            .any(|e| matches!(e, AgentEvent::TextDelta { text } if text.contains("cancelled by the client"))),
        "the cancel echo never reaches the transcript"
    );
}

/// The steers' boundaries go out strictly before the first real output of
/// the prompt carrying them (a thought here), and after the preempted
/// prompt closed: never at the prompt's launch.
#[tokio::test]
async fn steered_boundaries_go_out_just_before_the_first_output_of_their_prompt() {
    let run = confirm_run(
        agy,
        "first",
        "silent,thought",
        &[("FAKE_CONFIRM_SETTLE_MS", "200")],
        vec![(When::Event(session_started), vec!["steer-one", "steer-two"])],
    )
    .await;
    assert_eq!(
        dones(&run.events()),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events()
    );
    assert_eq!(run.prompts(), vec!["first", "first\n\nsteer-one\n\nsteer-two"]);
    let steered = run.steered();
    assert_eq!(steered.len(), 2, "{:?}", run.events());
    let closed = run.first(|e| matches!(e, AgentEvent::AssistantMessageCompleted { .. }));
    let thought = run.first(|e| matches!(e, AgentEvent::ReasoningDelta { .. }));
    assert!(closed < steered[0], "{:?}", run.events());
    assert_eq!(steered[1] + 1, thought, "{:?}", run.events());
}

/// A request from the agent (a permission here) is the prompt under way:
/// its steer is confirmed then, not only once the prompt settles.
#[tokio::test]
async fn a_request_from_the_agent_confirms_the_steer_of_its_prompt() {
    let run = confirm_run(
        agy,
        "first",
        "silent,request",
        &[],
        vec![(When::Event(session_started), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&run.events()),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        run.events()
    );
    assert_eq!(run.received("answered"), 1, "{:?}", run.log);
    let steered = run.steered();
    assert_eq!(steered.len(), 1, "{:?}", run.events());
    let done = run.first(|e| matches!(e, AgentEvent::Done { .. }));
    let (steered_at, done_at) = (run.events[steered[0]].0, run.events[done].0);
    assert!(
        done_at >= steered_at + Duration::from_millis(300),
        "confirmed at the request, not at the settle: {steered_at:?} vs {done_at:?}"
    );
}

/// A prompt that completes cleanly with no output at all still took its
/// steers: their boundaries go out ahead of the turn's end, so the ledger
/// retires them (after a preempt, and between turns alike).
#[tokio::test]
async fn a_steer_whose_prompt_completes_without_output_is_still_confirmed() {
    let preempted = confirm_run(
        agy,
        "first",
        "silent,empty",
        &[],
        vec![(When::Event(session_started), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&preempted.events()),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        preempted.events()
    );
    let steered = preempted.steered();
    assert_eq!(steered.len(), 1, "{:?}", preempted.events());
    let closes = preempted.positions(|e| matches!(e, AgentEvent::AssistantMessageCompleted { .. }));
    assert!(
        closes.len() == 2 && closes[0] < steered[0] && steered[0] < closes[1],
        "{:?}",
        preempted.events()
    );

    let between_turns = confirm_run(
        agy,
        "first",
        "reply,empty",
        &[],
        vec![(When::Dones(1), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&between_turns.events()),
        vec![(DoneStatus::Completed, None), (DoneStatus::Completed, None)],
        "{:?}",
        between_turns.events()
    );
    assert_eq!(between_turns.prompts(), vec!["first", "steer-one"]);
    let steered = between_turns.steered();
    let done_positions = between_turns.positions(|e| matches!(e, AgentEvent::Done { .. }));
    assert_eq!(steered.len(), 1, "{:?}", between_turns.events());
    assert!(
        done_positions[0] < steered[0] && steered[0] < done_positions[1],
        "{:?}",
        between_turns.events()
    );
}

/// `bugs/triage` #35200: a prompt carrying a steer that the agent cuts at
/// its output token cap before any output never settled clean, so no
/// `Steered` boundary goes out for it (after a preempt, and between turns
/// alike): the turn ends Errored and the steer stays unconfirmed in the
/// engine's ledger. Partial output did reach the member: it confirms the
/// steer as any first output does, and the turn still ends Errored, never
/// `Completed`.
#[tokio::test]
async fn a_steer_prompt_cut_at_max_tokens_errs_and_is_not_settled_clean() {
    let cut = (
        DoneStatus::Errored,
        Some(
            "The agent stopped early: its reply ran out of output tokens (max_tokens).".to_owned(),
        ),
    );
    let preempted = confirm_run(
        agy,
        "first",
        "silent,maxtokens",
        &[],
        vec![(When::Event(session_started), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&preempted.events()),
        vec![cut.clone()],
        "{:?}",
        preempted.events()
    );
    assert_eq!(
        preempted.steered(),
        Vec::<usize>::new(),
        "{:?}",
        preempted.events()
    );

    let between_turns = confirm_run(
        agy,
        "first",
        "reply,maxtokens",
        &[],
        vec![(When::Dones(1), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&between_turns.events()),
        vec![(DoneStatus::Completed, None), cut.clone()],
        "{:?}",
        between_turns.events()
    );
    assert_eq!(between_turns.prompts(), vec!["first", "steer-one"]);
    assert_eq!(
        between_turns.steered(),
        Vec::<usize>::new(),
        "{:?}",
        between_turns.events()
    );

    let partial = confirm_run(
        agy,
        "first",
        "reply,partialmax",
        &[],
        vec![(When::Dones(1), vec!["steer-one"])],
    )
    .await;
    assert_eq!(
        dones(&partial.events()),
        vec![(DoneStatus::Completed, None), cut],
        "{:?}",
        partial.events()
    );
    let text = partial
        .first(|e| matches!(e, AgentEvent::TextDelta { text } if text == "partial:steer-one"));
    let steered = partial.steered();
    assert_eq!(steered.len(), 1, "{:?}", partial.events());
    assert!(
        steered[0] < text,
        "confirmed by its output: {:?}",
        partial.events()
    );
}

/// A prompt carrying two steers is preempted again before its first output:
/// the next prompt carries all three, owing three boundaries. They go out
/// together once it answers, or not at all when it wedges (a cancel echo
/// in between confirms nothing).
#[tokio::test]
async fn steers_carried_over_a_second_preempt_are_confirmed_together_or_not_at_all() {
    let stages = || {
        vec![
            (When::Event(session_started), vec!["steer-one", "steer-two"]),
            (When::Prompts(2), vec!["steer-three"]),
        ]
    };
    let env = [("FAKE_CONFIRM_SETTLE_MS", "200"), ("FAKE_CONFIRM_ECHO", AGY_ECHO)];
    let answered = confirm_run(agy, "first", "silent,silent,reply", &env, stages()).await;
    assert_eq!(
        answered.prompts(),
        vec![
            "first",
            "first\n\nsteer-one\n\nsteer-two",
            "first\n\nsteer-one\n\nsteer-two\n\nsteer-three"
        ]
    );
    assert_eq!(
        dones(&answered.events()),
        vec![(DoneStatus::Completed, None)],
        "{:?}",
        answered.events()
    );
    let steered = answered.steered();
    let reply = answered.first(|e| matches!(e, AgentEvent::TextDelta { text } if text.starts_with("reply:")));
    assert_eq!(steered.len(), 3, "{:?}", answered.events());
    assert_eq!(steered, vec![reply - 3, reply - 2, reply - 1], "{:?}", answered.events());

    let wedged = confirm_run(
        |fake| agy(fake).with_post_cancel_stall(Some(Duration::from_millis(800))),
        "first",
        "silent,silent,hang",
        &env,
        stages(),
    )
    .await;
    assert_eq!(wedged.prompts().len(), 3, "{:?}", wedged.log);
    assert_eq!(wedged.steered(), Vec::<usize>::new(), "{:?}", wedged.events());
    assert_eq!(dones(&wedged.events())[0].0, DoneStatus::Errored);
}

/// The cancel echo agy streams as it settles a cancelled prompt, and its
/// usage-limit banner, both pass through the banner gate as no output: a
/// prompt whose only "reply" was either confirms none of its steers.
#[tokio::test]
async fn a_cancel_echo_or_a_usage_limit_banner_never_confirms_a_steer() {
    let echoed = confirm_run(
        |fake| agy(fake).with_post_cancel_stall(Some(Duration::from_millis(800))),
        "first",
        "stream,silent,hang",
        &[("FAKE_CONFIRM_ECHO", AGY_ECHO)],
        vec![
            (When::Event(working), vec!["steer-one"]),
            (When::Prompts(2), vec!["steer-two"]),
        ],
    )
    .await;
    // The second prompt (steer-one) never started: re-sent with steer-two.
    assert_eq!(
        echoed.prompts(),
        vec!["first", "steer-one", "steer-one\n\nsteer-two"],
        "{:?}",
        echoed.log
    );
    assert_eq!(echoed.steered(), Vec::<usize>::new(), "{:?}", echoed.events());
    assert_eq!(dones(&echoed.events())[0].0, DoneStatus::Errored);

    let banner = format!(
        "Usage Limit Reached\n{}. Please try again later.",
        "You have reached your current quota"
    );
    let limited = confirm_run(
        agy,
        "first",
        "silent,quota",
        &[("FAKE_CONFIRM_BANNER", banner.as_str())],
        vec![(When::Event(session_started), vec!["steer-one"])],
    )
    .await;
    assert_eq!(limited.steered(), Vec::<usize>::new(), "{:?}", limited.events());
    let dones = dones(&limited.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    assert!(
        zeron_proto::is_antigravity_quota_banner(dones[0].1.as_deref().unwrap_or_default()),
        "{dones:?}"
    );
}

/// `retire_safe!`: a preempted prompt made of steers only (the run's first
/// prompt already answered) is retired past the preempt deadline with its
/// steers unconfirmed: the ledger holds every one. One that still carries
/// the run's own first prompt, unstarted, is not (the ledger lacks it): it
/// waits, bounded by the post-cancel stall.
#[tokio::test]
async fn a_preempted_steer_prompt_retires_but_one_carrying_the_first_prompt_waits() {
    let ledger_backed = confirm_run(
        |fake| {
            agy(fake)
                .with_preempt_timeout(Duration::from_millis(300))
                .with_post_cancel_stall(None)
        },
        "first",
        "stream,hang",
        &[],
        vec![
            (When::Event(working), vec!["steer-one"]),
            (When::Prompts(2), vec!["steer-two"]),
        ],
    )
    .await;
    assert_eq!(ledger_backed.prompts(), vec!["first", "steer-one"], "{:?}", ledger_backed.log);
    assert_eq!(
        dones(&ledger_backed.events()),
        vec![(DoneStatus::Completed, None)],
        "retired clean, the steers left for the engine: {:?}",
        ledger_backed.events()
    );
    assert_eq!(ledger_backed.steered(), Vec::<usize>::new());
    assert!(
        ledger_backed.elapsed < Duration::from_secs(5),
        "{:?}",
        ledger_backed.elapsed
    );

    let unledgered = confirm_run(
        |fake| {
            agy(fake)
                .with_preempt_timeout(Duration::from_millis(300))
                .with_post_cancel_stall(Some(Duration::from_millis(1500)))
        },
        "first",
        "silent,hang",
        &[],
        vec![
            (When::Event(session_started), vec!["steer-one"]),
            (When::Prompts(2), vec!["steer-two"]),
        ],
    )
    .await;
    assert_eq!(unledgered.prompts(), vec!["first", "first\n\nsteer-one"], "{:?}", unledgered.log);
    let dones = dones(&unledgered.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "not retired at the preempt deadline: {dones:?}");
    assert_eq!(unledgered.steered(), Vec::<usize>::new());
    assert!(
        unledgered.elapsed >= Duration::from_millis(1400),
        "waited for the post-cancel stall: {:?}",
        unledgered.elapsed
    );
}

/// An ordinary Antigravity turn (no cancel before it) is never bounded by
/// the post-cancel stall, however short: a first prompt may think long.
#[tokio::test]
async fn a_prompt_sent_without_a_cancel_is_not_bounded_by_the_post_cancel_stall() {
    let run = confirm_run(
        |fake| agy(fake).with_post_cancel_stall(Some(Duration::from_millis(200))),
        "first",
        "slow",
        &[],
        vec![(When::Prompts(1), vec![])],
    )
    .await;
    // Silent for 1s, five times the bound, and answered all the same.
    assert!(run.elapsed >= Duration::from_secs(1), "{:?}", run.elapsed);
    let dones = dones(&run.events());
    assert_eq!(dones, vec![(DoneStatus::Completed, None)], "{:?}", run.events());
}

// ---------------------------------------------------------------------------
// #27193 / #29511: the post-cancel stall reads the child's own stderr. A
// model request its local proxy dispatched after the prompt went out
// disarms it (turn silence bounds the turn from there); an optional MCP
// server it said was still starting, with no model request, is named as the
// turn's MCP start failure instead of a generic stall.
// ---------------------------------------------------------------------------

/// A steer at the session's start preempts the first prompt; its prompt is
/// the one sent right after the cancel.
fn preempted_at_start() -> Vec<(When, Vec<&'static str>)> {
    vec![(When::Event(session_started), vec!["steer-one"])]
}

/// #27193: the post-cancel prompt's model request is in flight (the proxy's
/// dispatch line on stderr) and its first token comes three times past the
/// bound: the turn completes, never killed at the bound.
#[tokio::test]
async fn a_post_cancel_prompt_in_flight_at_the_model_proxy_survives_a_slow_first_token() {
    let run = confirm_run(
        |fake| {
            agy(fake)
                .with_post_cancel_stall(Some(Duration::from_millis(300)))
                .with_turn_silence(Some(Duration::from_secs(5)))
        },
        "first",
        "silent,dispatch",
        &[("FAKE_CONFIRM_SETTLE_MS", "100"), ("FAKE_CONFIRM_TTFT_MS", "900")],
        preempted_at_start(),
    )
    .await;
    assert_eq!(run.prompts(), vec!["first", "first\n\nsteer-one"], "{:?}", run.log);
    assert_eq!(dones(&run.events()), vec![(DoneStatus::Completed, None)], "{:?}", run.events());
    assert_eq!(run.steered().len(), 1, "{:?}", run.events());
}

/// #27193: no dispatch line after the post-cancel prompt went out, only one
/// from the cancelled prompt before it: still a wedge, ended at the bound.
#[tokio::test]
async fn a_post_cancel_wedge_is_still_ended_though_the_cancelled_prompt_reached_the_model() {
    let run = confirm_run(
        |fake| {
            agy(fake)
                .with_post_cancel_stall(Some(Duration::from_millis(500)))
                .with_turn_silence(Some(Duration::from_secs(10)))
        },
        "first",
        "markersilent,hang",
        &[("FAKE_CONFIRM_SETTLE_MS", "300")],
        preempted_at_start(),
    )
    .await;
    assert_eq!(run.prompts().len(), 2, "{:?}", run.log);
    let dones = dones(&run.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    let error = dones[0].1.clone().unwrap_or_default();
    assert!(error.contains("after cancelling the earlier turn"), "{error}");
    assert!(!zeron_proto::is_turn_silence_error(&error), "{error}");
    assert!(run.elapsed < Duration::from_secs(6), "bounded by the post-cancel stall: {:?}", run.elapsed);
}

/// #27193: a post-cancel prompt in flight at the model proxy that then never
/// answers is ended by turn silence, not left running.
#[tokio::test]
async fn a_post_cancel_prompt_past_the_model_proxy_is_still_bounded_by_turn_silence() {
    let run = confirm_run(
        |fake| {
            agy(fake)
                .with_post_cancel_stall(Some(Duration::from_millis(300)))
                .with_turn_silence(Some(Duration::from_millis(1500)))
        },
        "first",
        "silent,dispatchhang",
        &[("FAKE_CONFIRM_SETTLE_MS", "100")],
        preempted_at_start(),
    )
    .await;
    let dones = dones(&run.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    let error = dones[0].1.clone().unwrap_or_default();
    assert!(zeron_proto::is_turn_silence_error(&error), "ended by turn silence: {error}");
    assert!(run.elapsed >= Duration::from_millis(1500), "{:?}", run.elapsed);
}

/// #29511: the post-cancel prompt hangs with no model request while agy's
/// MCP manager says an optional server (`dia`) is still connecting: the
/// turn ends on that server's MCP start failure, said alike as its error
/// and its `Error`, so the engine leaves it out; Pill's own `pill` beside
/// it is never the one named.
#[tokio::test]
async fn a_post_cancel_stall_on_a_starting_optional_mcp_server_names_that_server() {
    let run = confirm_run(
        |fake| {
            agy(fake)
                .with_post_cancel_stall(Some(Duration::from_millis(500)))
                .with_turn_silence(Some(Duration::from_secs(10)))
        },
        "first",
        "silent,mcphang",
        &[("FAKE_CONFIRM_SETTLE_MS", "100"), ("FAKE_CONFIRM_MCP", "pill, dia")],
        preempted_at_start(),
    )
    .await;
    let dones = dones(&run.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    let error = dones[0].1.clone().unwrap_or_default();
    assert_eq!(error, "MCP load failed for dia: calling \"initialize\": this MCP server took too long to answer");
    let failure = zeron_proto::mcp_init_failure_in_error(&error).expect("read as an MCP start failure");
    assert_eq!(failure.server, "dia");
    let errors: Vec<String> = run
        .events()
        .into_iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(errors.last(), Some(&error), "said alike, as the engine holds it: {errors:?}");
    assert!(run.elapsed < Duration::from_secs(6), "{:?}", run.elapsed);
}

/// #29511 P2-4: agy names the server it was still starting only as the
/// watchdog's own cancel cuts it (`MCP load failed for dia: context
/// canceled`, milliseconds after): waited for, it is the one named.
#[tokio::test]
async fn a_post_cancel_stall_names_the_server_agy_cuts_on_the_cancel() {
    let run = confirm_run(
        |fake| {
            agy(fake)
                .with_post_cancel_stall(Some(Duration::from_millis(500)))
                .with_turn_silence(Some(Duration::from_secs(10)))
        },
        "first",
        "silent,mcpwedge",
        &[("FAKE_CONFIRM_SETTLE_MS", "100"), ("FAKE_CONFIRM_MCP_FAILED", "dia")],
        preempted_at_start(),
    )
    .await;
    let dones = dones(&run.events());
    assert_eq!(dones.len(), 1, "{dones:?}");
    assert_eq!(dones[0].0, DoneStatus::Errored, "{dones:?}");
    let error = dones[0].1.clone().unwrap_or_default();
    assert_eq!(error, "MCP load failed for dia: calling \"initialize\": this MCP server took too long to answer");
    assert!(run.received("cancel") >= 2, "the watchdog's own cancel went out: {:?}", run.log);
    assert!(run.elapsed < Duration::from_secs(6), "{:?}", run.elapsed);
}

/// #29511: only Pill's own servers still connecting or cut on the cancel,
/// or an optional one reported for the cancelled prompt before this one
/// went out (still connecting, or failed to load: a stale line, never this
/// prompt's), is no MCP stall of this prompt: the generic post-cancel stall
/// stands.
#[tokio::test]
async fn a_post_cancel_stall_names_no_core_server_nor_one_reported_before_its_prompt() {
    for (plan, mcp) in [
        ("silent,mcphang", "pill, zeron"),
        ("silent,mcpwedge", "pill"),
        ("mcpsilent,hang", "dia"),
        ("mcpfailsilent,hang", "dia"),
    ] {
        let run = confirm_run(
            |fake| {
                agy(fake)
                    .with_post_cancel_stall(Some(Duration::from_millis(500)))
                    .with_turn_silence(Some(Duration::from_secs(10)))
            },
            "first",
            plan,
            &[("FAKE_CONFIRM_SETTLE_MS", "300"), ("FAKE_CONFIRM_MCP", mcp), ("FAKE_CONFIRM_MCP_FAILED", mcp)],
            preempted_at_start(),
        )
        .await;
        let dones = dones(&run.events());
        assert_eq!(dones.len(), 1, "{plan}: {dones:?}");
        assert_eq!(dones[0].0, DoneStatus::Errored, "{plan}: {dones:?}");
        let error = dones[0].1.clone().unwrap_or_default();
        assert!(error.contains("after cancelling the earlier turn"), "{plan}: {error}");
        assert_eq!(zeron_proto::mcp_init_failure_in_error(&error), None, "{plan}: {error}");
    }
}
