#![cfg(feature = "native-fixture")]
use futures::StreamExt;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{CancellationToken, Harness, PiHarness, RunControls, SteerMessage};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};
fn harness() -> PiHarness {
    PiHarness::new()
        .with_executable(env!("CARGO_BIN_EXE_harness-pi-fixture"))
        // Never consult the developer's own Pi settings.
        .with_agent_dir(std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pi-rpc-agent"))
        .with_graces(Duration::from_millis(100), Duration::from_millis(100))
}
fn request(cwd: &std::path::Path, prompt: &str) -> RunRequest {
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
async fn collect(prompt: &str) -> Vec<AgentEvent> {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    drop(tx);
    let stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), prompt), c)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
        .await
        .unwrap()
}
#[tokio::test]
async fn terminal_contract_handles_normal_errors_retries_compaction_and_consumed_prompts() {
    for (prompt, status) in [
        ("hello", DoneStatus::Completed),
        ("error", DoneStatus::Errored),
        ("reject", DoneStatus::Errored),
        ("retry", DoneStatus::Completed),
        ("compact", DoneStatus::Completed),
        ("/noop", DoneStatus::Completed),
        ("handled", DoneStatus::Completed),
        ("crash", DoneStatus::Errored),
    ] {
        let events = collect(prompt).await;
        let dones: Vec<_> = events
            .iter()
            .filter_map(|e| {
                if let AgentEvent::Done { status, .. } = e {
                    Some(status)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(dones, vec![&status], "{prompt}: {events:?}");
        if prompt == "hello" {
            let text: String = events
                .iter()
                .filter_map(|e| {
                    if let AgentEvent::TextDelta { text } = e {
                        Some(text.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            assert_eq!(text, "reply:hello");
        }
    }
}

/// WS3 P1: a stream cut mid-reply that Pi retries by itself
/// (`auto_retry_start`): the reply is the retried answer alone, never
/// `PARTIAL-TRUNC` glued onto it, and the turn completes.
#[tokio::test]
async fn an_auto_retried_cut_stream_leaves_only_the_retried_answer() {
    let events = collect("partial-trunc").await;
    let dones: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, .. } => Some(*status),
            _ => None,
        })
        .collect();
    assert_eq!(dones, vec![DoneStatus::Completed], "{events:?}");
    assert!(events.contains(&AgentEvent::AttemptReset), "{events:?}");
    let mut parts = Vec::new();
    for event in &events {
        zeron_doc::fold_event_into_parts(&mut parts, event);
    }
    assert_eq!(
        parts,
        vec![zeron_doc::MessagePart::Text {
            id: "t0".into(),
            text: "reply:partial-trunc".into()
        }],
        "{events:?}"
    );
}

#[tokio::test]
async fn nested_agent_environment_is_not_inherited() {
    if std::env::var_os("CLAUDECODE").is_none() {
        // Re-run in a private environment; never mutate this process's env.
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "nested_agent_environment_is_not_inherited",
                "--nocapture",
            ])
            .env("CLAUDECODE", "1")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{output:?}"
        );
        return;
    }
    let text: String = collect("env")
        .await
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(text, "reply:env:false");
}

/// The host's folders of skills beside the working folder's
/// (`EXTRA_SKILL_DIRS_ENV`) reach Pi as `--skill`, each once, never a
/// bare job's; the mark itself never reaches Pi; and a change of them is
/// another launch, never adopted in place.
#[tokio::test]
async fn a_hosts_folders_of_skills_reach_pi_as_skill_flags_and_never_its_environment() {
    let text = |events: &[AgentEvent]| -> String {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    };
    let run = |request: RunRequest| async move {
        let (c, tx, _) = controls();
        drop(tx);
        let store = tempfile::tempdir().unwrap();
        let stream = harness().with_session_store(store.path().join("index")).run(request, c).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect::<Vec<AgentEvent>>()).await.unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let mut skilled = request(dir.path(), "skill-args");
    skilled.env.insert(zeron_harness::EXTRA_SKILL_DIRS_ENV.into(), "/data/threads/thr_1/.pill-skills/.pi/skills\nnot/whole\n/data/threads/thr_1/.pill-skills/.pi/skills".into());
    let events = run(skilled.clone()).await;
    assert!(text(&events).contains("skills:/data/threads/thr_1/.pill-skills/.pi/skills:mark:false"), "{events:?}");
    let events = run(request(dir.path(), "skill-args")).await;
    assert!(text(&events).contains("skills::mark:false"), "{events:?}");
    let mut bare = skilled.clone();
    bare.bare_system_prompt = Some("Answer briefly.".into());
    let events = run(bare).await;
    assert!(text(&events).contains("skills::mark:false"), "a bare job gets none: {events:?}");
    let pi = harness();
    let plain = request(dir.path(), "x");
    assert!(!pi.same_runtime(&plain, &skilled), "another launch");
    assert!(!pi.reconfigures_in_place(&plain, &skilled), "never adopted in place");
}

/// A conversation run loads the history repair extension; a host's bare
/// job, which has no history, never does.
#[tokio::test]
async fn the_history_repair_loads_for_conversations_and_never_for_bare_jobs() {
    let text = |events: &[AgentEvent]| -> String {
        events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect()
    };
    let conversation = collect("history-args").await;
    assert!(text(&conversation).contains("history:true"), "{conversation:?}");

    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    drop(tx);
    let mut bare = request(dir.path(), "history-args");
    bare.bare_system_prompt = Some("Answer briefly.".into());
    let stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(bare, c)
        .await
        .unwrap();
    let events: Vec<AgentEvent> =
        tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
            .await
            .unwrap();
    assert!(text(&events).contains("history:false"), "{events:?}");
}

#[tokio::test]
async fn resumes_the_same_session_after_process_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let h = harness().with_session_store(dir.path().join("index"));
    let mut id = None;
    for text in ["first", "second"] {
        let (c, tx, _) = controls();
        drop(tx);
        let mut req = request(dir.path(), text);
        req.resume = id.clone();
        let events: Vec<_> = tokio::time::timeout(
            Duration::from_secs(5),
            h.run(req, c).await.unwrap().collect(),
        )
        .await
        .unwrap();
        for event in events {
            if let AgentEvent::Done {
                session_id, status, ..
            } = event.unwrap()
            {
                assert_eq!(status, DoneStatus::Completed);
                if id.is_some() {
                    assert_eq!(id, session_id);
                }
                id = session_id;
            }
        }
    }
    assert!(id.is_some());
}

#[tokio::test]
async fn unrestorable_session_starts_fresh_with_a_visible_notice() {
    // The engine resumes a chat's stored id on every dispatch, so a hard error
    // here would leave the chat unusable for good.
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    drop(tx);
    let mut req = request(dir.path(), "hello");
    req.resume = Some("missing-session".into());
    let events: Vec<_> = tokio::time::timeout(
        Duration::from_secs(5),
        harness()
            .with_session_store(dir.path().join("index"))
            .run(req, c)
            .await
            .unwrap()
            .map(Result::unwrap)
            .collect(),
    )
    .await
    .unwrap();
    // The note says what happened to the reply in plain words: no session id
    // and none of the store's error text (both stay in the log).
    let notices: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Error { message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        [
            "Pi couldn't restore the earlier session, so this reply starts a new one without the conversation so far"
        ],
        "{events:?}"
    );
    // Said before SessionStarted: pill shows only such an error as a note.
    let notice = events
        .iter()
        .position(|e| matches!(e, AgentEvent::Error { .. }))
        .unwrap();
    let started = events
        .iter()
        .position(|e| matches!(e, AgentEvent::SessionStarted { .. }))
        .unwrap();
    assert!(notice < started, "{events:?}");
    let done: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done {
                status, session_id, ..
            } => Some((*status, session_id.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        done,
        vec![(DoneStatus::Completed, Some("pi-fixture-session".into()))]
    );
}

#[tokio::test]
async fn steers_confirm_on_consumption_and_interrupt_is_terminal_once() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, token) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "slow"), c)
        .await
        .unwrap();
    tx.send(SteerMessage {
        prompt: "redirect".into(),
        prompt_prefix: None,
        message_id: Some("user-id".into()),
        attachments: Vec::new(),
        config: None,
        non_preemptive: false,
    })
    .await
    .unwrap();
    let mut confirmed = 0;
    let mut done = vec![];
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = stream.next().await {
            match event.unwrap() {
                AgentEvent::Steered {
                    next_assistant_message_id,
                    ..
                } => {
                    assert_ne!(next_assistant_message_id.as_deref(), Some("user-id"));
                    confirmed += 1;
                    token.cancel();
                }
                AgentEvent::Done { status, .. } => done.push(status),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(confirmed, 1);
    assert_eq!(done, vec![DoneStatus::Interrupted]);
}
#[tokio::test]
async fn idle_mailbox_starts_another_turn_without_restarting_process() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "first"), c)
        .await
        .unwrap();
    let mut sender = Some(tx);
    let mut done = 0;
    let mut confirmed = 0;
    tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(event) = stream.next().await {
            match event.unwrap() {
                AgentEvent::Done { status, .. } => {
                    assert_eq!(status, DoneStatus::Completed);
                    done += 1;
                    if let Some(tx) = sender.take() {
                        tx.send(SteerMessage {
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
                }
                AgentEvent::Steered { .. } => confirmed += 1,
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(done, 2);
    assert_eq!(confirmed, 1);
}

#[tokio::test]
async fn steering_mode_is_selected_only_while_unconfigured() {
    for configured in [None, Some("one-at-a-time"), Some("all")] {
        let dir = tempfile::tempdir().unwrap();
        let agent = dir.path().join("agent");
        std::fs::create_dir_all(&agent).unwrap();
        if let Some(mode) = configured {
            std::fs::write(
                agent.join("settings.json"),
                serde_json::json!({ "steeringMode": mode }).to_string(),
            )
            .unwrap();
        }
        let (c, tx, _) = controls();
        drop(tx);
        let stream = harness()
            .with_agent_dir(&agent)
            .with_session_store(dir.path().join("index"))
            .run(request(dir.path(), "hello"), c)
            .await
            .unwrap();
        let events: Vec<_> =
            tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
                .await
                .unwrap();
        assert!(
            events.iter().any(
                |e| matches!(e, AgentEvent::Done { status, .. } if *status == DoneStatus::Completed)
            ),
            "{events:?}"
        );
        // Pi persists set_steering_mode globally: an explicit choice must survive.
        assert_eq!(
            std::fs::read_to_string(dir.path().join("steering-mode")).ok(),
            configured.is_none().then(|| "all".to_string()),
            "{configured:?}"
        );
    }
}

#[tokio::test]
async fn discovers_model_specific_thinking_and_extension_commands() {
    let h = harness();
    let models = h.models().await.unwrap();
    assert_eq!(models[0].id, "mock/mock");
    assert_eq!(
        models[0].reasoning_levels,
        vec![
            zeron_proto::ReasoningLevel::Low,
            zeron_proto::ReasoningLevel::Medium,
            zeron_proto::ReasoningLevel::High
        ]
    );
    assert_eq!(models[0].options[0].id, "pi_thinking");
    let dir = tempfile::tempdir().unwrap();
    let commands = h.commands_for(dir.path()).await.unwrap();
    for expected in ["noop", "skill:probe", "compact", "session"] {
        assert!(commands.iter().any(|c| c.name == expected));
    }
    let skills = h.skills(dir.path()).await.unwrap().unwrap();
    assert!(skills.iter().any(|s| s.name == "probe"));
}
#[tokio::test]
async fn rpc_control_commands_finish_without_waiting_for_agent_settled() {
    for command in [
        "/compact",
        "/session",
        "/name Test",
        "/autocompact off",
        "/steering all",
    ] {
        let events = collect(command).await;
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(
                    e,
                    AgentEvent::Done {
                        status: DoneStatus::Completed,
                        ..
                    }
                ))
                .count(),
            1,
            "{command}: {events:?}"
        );
    }
}

#[tokio::test]
async fn extension_dialogs_roundtrip_without_autoaccepting_and_preserve_editor_text() {
    for (method, label, key, expected) in [
        (
            "select",
            Some("second"),
            "value",
            serde_json::json!("second"),
        ),
        ("select", None, "cancelled", serde_json::json!(true)),
        ("confirm", Some("No"), "confirmed", serde_json::json!(false)),
        (
            "input",
            Some("custom"),
            "value",
            serde_json::json!("custom"),
        ),
        (
            "editor",
            Some("  first\nsecond\n"),
            "value",
            serde_json::json!("  first\nsecond\n"),
        ),
        ("editor", Some(""), "value", serde_json::json!("")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (mut c, tx, _) = controls();
        drop(tx);
        c.request_input = Box::new(move |questions| {
            assert_eq!(questions.len(), 1);
            assert_eq!(questions[0].multiline, method == "editor");
            assert_eq!(questions[0].prefill.as_deref(), Some("initial\nvalue"));
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(
                label
                    .map(|l| {
                        vec![zeron_proto::UserInputAnswer {
                            question_id: questions[0].id.clone(),
                            labels: vec![l.into()],
                        }]
                    })
                    .unwrap_or_default(),
            );
            rx
        });
        let events: Vec<_> = tokio::time::timeout(
            Duration::from_secs(5),
            harness()
                .with_session_store(dir.path().join("index"))
                .run(request(dir.path(), &format!("/dialog {method}")), c)
                .await
                .unwrap()
                .map(Result::unwrap)
                .collect(),
        )
        .await
        .unwrap();
        let reply = events
            .iter()
            .find_map(|e| match e {
                AgentEvent::TextDelta { text } => {
                    serde_json::from_str::<serde_json::Value>(text.trim()).ok()
                }
                _ => None,
            })
            .expect("dialog reply notification");
        assert_eq!(reply[key], expected, "{events:?}");
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(
                    e,
                    AgentEvent::Done {
                        status: DoneStatus::Completed,
                        ..
                    }
                ))
                .count(),
            1
        );
    }
}

async fn wait_for_queued_steers(dir: &std::path::Path, expected: &[String]) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let queued = std::fs::read(dir.join("pending-steers.json"))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Vec<String>>(&bytes).ok());
            if queued.as_deref() == Some(expected) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the entire burst must reach Pi before the blocked model step finishes");
}

#[tokio::test]
async fn steering_burst_reaches_one_model_step_and_confirms_each_message_on_consumption() {
    for cancel in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let (c, tx, token) = controls();
        let mut stream = harness()
            .with_session_store(dir.path().join("index"))
            .run(request(dir.path(), "burst-start"), c)
            .await
            .unwrap();
        let mut assistant = None;
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = stream.next().await {
                match event.unwrap() {
                    AgentEvent::SessionStarted {
                        assistant_message_id,
                        ..
                    } => assistant = Some(assistant_message_id),
                    AgentEvent::TextDelta { text } if text == "waiting" => return,
                    AgentEvent::Done { .. } => panic!("model step ended before release"),
                    _ => {}
                }
            }
            panic!("fixture did not start the blocked model step");
        })
        .await
        .unwrap();
        // Exceed the engine mailbox size and include duplicate text. Delivery
        // receipts must still be one per original message, in the original order.
        let prompts: Vec<_> = (0..40)
            .map(|i| {
                if i == 20 {
                    // A command name without '/' is still ordinary user text.
                    "noop".into()
                } else {
                    format!("redirect {}", i / 2)
                }
            })
            .collect();
        for (i, prompt) in prompts.iter().enumerate() {
            tx.send(SteerMessage {
                prompt: prompt.clone(),
                prompt_prefix: None,
                message_id: Some(format!("user-{i}")),
                attachments: Vec::new(),
                config: None,
                non_preemptive: false,
            })
            .await
            .unwrap();
        }
        drop(tx);
        wait_for_queued_steers(dir.path(), &prompts).await;
        assert!(
            tokio::time::timeout(Duration::from_millis(30), stream.next())
                .await
                .is_err(),
            "queue acceptance must not confirm consumption or finish the turn"
        );
        if cancel {
            token.cancel();
        } else {
            std::fs::write(dir.path().join("release-burst"), "").unwrap();
        }
        let mut confirms = 0;
        let mut named = Vec::new();
        let mut done = vec![];
        let mut text = String::new();
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = stream.next().await {
                match event.unwrap() {
                    AgentEvent::Steered {
                        assistant_message_id,
                        next_assistant_message_id,
                        message_id,
                    } => {
                        assert_eq!(assistant_message_id, assistant);
                        assert!(next_assistant_message_id.is_some());
                        assistant = next_assistant_message_id;
                        confirms += 1;
                        named.push(message_id);
                    }
                    AgentEvent::TextDelta { text: delta } => text.push_str(&delta),
                    AgentEvent::Done { status, .. } => done.push(status),
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        if cancel {
            assert_eq!(confirms, 0);
            assert_eq!(done, vec![DoneStatus::Interrupted]);
            assert!(!text.contains("redirect"), "{text}");
        } else {
            assert_eq!(confirms, prompts.len());
            // Follow-up 14B N1: each confirmation names its own steer, in order.
            let expected: Vec<Option<String>> = (0..prompts.len()).map(|i| Some(format!("user-{i}"))).collect();
            assert_eq!(named, expected);
            assert_eq!(done, vec![DoneStatus::Completed]);
            assert_eq!(
                text,
                format!("reply:burst-startreply:{}", prompts.join("\n"))
            );
        }
    }
}

#[tokio::test]
async fn handled_input_between_steers_keeps_its_own_delivery_receipt() {
    for handled in ["handled", "/noop"] {
        let dir = tempfile::tempdir().unwrap();
        let (c, tx, _) = controls();
        let mut stream = harness()
            .with_session_store(dir.path().join("index"))
            .run(request(dir.path(), "burst-start"), c)
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = stream.next().await {
                if matches!(event.unwrap(), AgentEvent::TextDelta { text } if text == "waiting") {
                    return;
                }
            }
            panic!("fixture did not reach the blocked model step");
        })
        .await
        .unwrap();
        for prompt in ["redirect first", handled, "redirect last"] {
            tx.send(SteerMessage {
                prompt: prompt.into(),
                prompt_prefix: None,
                message_id: None,
                attachments: Vec::new(),
                config: None,
                non_preemptive: false,
            })
            .await
            .unwrap();
        }
        drop(tx);
        wait_for_queued_steers(dir.path(), &["redirect first".into()]).await;
        std::fs::write(dir.path().join("release-burst"), "").unwrap();
        let mut receipts = 0;
        let mut text = String::new();
        let mut completions = 0;
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = stream.next().await {
                match event.unwrap() {
                    AgentEvent::Steered { .. } => receipts += 1,
                    AgentEvent::TextDelta { text: delta } => {
                        if delta.contains("redirect first") {
                            assert_eq!(
                                receipts, 1,
                                "handled input must not consume another message's receipt"
                            );
                        }
                        if delta.contains("redirect last") {
                            assert_eq!(receipts, 3);
                        }
                        text.push_str(&delta);
                    }
                    AgentEvent::Done { status, .. } => {
                        assert_eq!(status, DoneStatus::Completed);
                        completions += 1;
                    }
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(receipts, 3);
        assert!(completions >= 1);
        assert_eq!(
            text,
            "reply:burst-startreply:redirect firstreply:redirect last"
        );
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn crash_interrupt_and_consumer_drop_reap_descendants_even_with_inherited_pipes() {
    for scenario in ["inherited-pipe-crash", "interrupt", "drop"] {
        let dir = tempfile::tempdir().unwrap();
        let (c, tx, token) = controls();
        let prompt = if scenario == "inherited-pipe-crash" {
            scenario
        } else {
            "tree"
        };
        let mut stream = harness()
            .with_session_store(dir.path().join("index"))
            .run(request(dir.path(), prompt), c)
            .await
            .unwrap();
        let mut terminals = vec![];
        tokio::time::timeout(Duration::from_secs(5), async {
            while let Some(event) = stream.next().await {
                match event.unwrap() {
                    AgentEvent::TextDelta { text } if text == "tree ready" => {
                        if scenario == "drop" {
                            break;
                        }
                        token.cancel();
                    }
                    AgentEvent::Done { status, error, .. } => {
                        if scenario == "inherited-pipe-crash" {
                            assert!(error.unwrap().contains("inherited pipe diagnostic"));
                        }
                        terminals.push(status);
                    }
                    _ => {}
                }
            }
        })
        .await
        .unwrap();
        drop(stream);
        drop(tx);
        if scenario != "drop" {
            assert_eq!(
                terminals,
                vec![if scenario == "interrupt" {
                    DoneStatus::Interrupted
                } else {
                    DoneStatus::Errored
                }]
            );
        }
        for file in ["pi.pid", "tool.pid"] {
            let pid = std::fs::read_to_string(dir.path().join(file)).unwrap();
            tokio::time::timeout(Duration::from_secs(3), async {
                loop {
                    let stat =
                        std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
                    if stat.is_empty() || stat.split_whitespace().nth(2) == Some("Z") {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("owned descendant must be dead");
        }
    }
}

#[tokio::test]
async fn late_extension_notifications_do_not_reopen_completed_turns() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "late-notify"), c)
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while !matches!(
            stream.next().await.unwrap().unwrap(),
            AgentEvent::Done { .. }
        ) {}
    })
    .await
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_millis(150), stream.next())
            .await
            .is_err()
    );
    tx.send(SteerMessage {
        prompt: "next".into(),
        prompt_prefix: None,
        message_id: None,
        attachments: Vec::new(),
        config: None,
        non_preemptive: false,
    })
    .await
    .unwrap();
    drop(tx);
    let events: Vec<_> =
        tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
            .await
            .unwrap();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                AgentEvent::Done {
                    status: DoneStatus::Completed,
                    ..
                }
            ))
            .count(),
        1
    );
}

/// A model or thinking switch reaches the live process before the message
/// it was sent with: no new process, no lost session.
#[tokio::test]
async fn a_model_switch_applies_to_the_live_process() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut opening = request(dir.path(), "which-model");
    opening.model = Some("mock/mock".into());
    let mut switched = opening.clone();
    switched.model = Some("mock/mock-2".into());
    switched.reasoning = Some(zeron_proto::ReasoningLevel::High);
    let driver = harness().with_session_store(dir.path().join("index"));
    assert!(driver.reconfigures_in_place(&opening, &switched));
    let mut stream = driver.run(opening, c).await.unwrap();
    let mut text = String::new();
    let mut dones = 0;
    let mut started = 0;
    while dones < 2 {
        let event = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        match event {
            AgentEvent::SessionStarted { .. } => started += 1,
            AgentEvent::TextDelta { text: delta } => text.push_str(&delta),
            AgentEvent::Done { .. } => {
                dones += 1;
                text.push('|');
                if dones == 1 {
                    tx.send(SteerMessage {
                        config: Some(Box::new(switched.clone())),
                        ..SteerMessage::text("which-model")
                    })
                    .await
                    .unwrap();
                }
            }
            _ => {}
        }
    }
    assert_eq!(started, 1);
    assert!(text.contains("reply:mock/medium|"), "{text}");
    assert!(text.contains("reply:mock-2/high|"), "{text}");
}

/// An effort Pi does not offer for the model is set to the nearest it does
/// before the first turn: down to the highest below, else up to the lowest
/// above, never to thinking off unless asked.
#[tokio::test]
async fn an_effort_pi_does_not_offer_is_clamped_before_the_first_turn() {
    for (reasoning, expected) in [
        (zeron_proto::ReasoningLevel::Max, "reply:mock/high"),
        (zeron_proto::ReasoningLevel::Minimal, "reply:mock/low"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let (c, tx, _) = controls();
        drop(tx);
        let mut opening = request(dir.path(), "which-model");
        opening.model = Some("mock/mock".into());
        opening.reasoning = Some(reasoning);
        let stream = harness()
            .with_session_store(dir.path().join("index"))
            .run(opening, c)
            .await
            .unwrap();
        let events: Vec<AgentEvent> =
            tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
                .await
                .unwrap();
        let text: String = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert!(text.contains(expected), "{reasoning:?}: {text}");
    }
}

#[tokio::test]
async fn compaction_after_the_settle_barrier_still_ends_the_turn() {
    let events = collect("compact-tail").await;
    let dones: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, .. } => Some(*status),
            _ => None,
        })
        .collect();
    assert_eq!(dones, [DoneStatus::Completed], "{events:?}");
}

/// Pi idle with input it never starts has no settle event coming: the turn
/// settles at the bound instead of staying Working.
#[tokio::test]
async fn idle_with_queued_input_settles_at_the_bound() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    drop(tx);
    let stream = harness()
        .with_idle_queue_timeout(Duration::from_millis(600))
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "stranded"), c)
        .await
        .unwrap();
    let events: Vec<_> =
        tokio::time::timeout(Duration::from_secs(5), stream.map(Result::unwrap).collect())
            .await
            .expect("the turn settled");
    let dones: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, .. } => Some(*status),
            _ => None,
        })
        .collect();
    assert_eq!(dones, [DoneStatus::Completed], "{events:?}");
}

#[tokio::test]
async fn extension_errors_and_stdout_noise_do_not_fail_the_turn() {
    for prompt in ["ext-error", "noise"] {
        let events = collect(prompt).await;
        let dones: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
                _ => None,
            })
            .collect();
        assert_eq!(
            dones,
            [(DoneStatus::Completed, None)],
            "{prompt}: {events:?}"
        );
        if prompt == "noise" {
            assert!(
                events.contains(&AgentEvent::TextDelta {
                    text: "cut \u{fffd}".into()
                }),
                "{events:?}"
            );
        } else {
            assert!(
                events.iter().any(
                    |e| matches!(e, AgentEvent::Error { message } if message.contains("handler threw"))
                ),
                "{events:?}"
            );
        }
    }
}

/// Pi refusing a steer fails that message, not the turn it was sent into.
#[tokio::test]
async fn a_rejected_steer_reports_and_the_turn_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "slow"), c)
        .await
        .unwrap();
    let mut events = vec![];
    while let Some(event) = tokio::time::timeout(Duration::from_secs(5), stream.next())
        .await
        .unwrap()
    {
        let event = event.unwrap();
        if matches!(&event, AgentEvent::SessionStarted { .. }) {
            tx.send(SteerMessage::text("reject")).await.unwrap();
        }
        let done = matches!(event, AgentEvent::Done { .. });
        events.push(event);
        if done {
            break;
        }
    }
    drop(tx);
    assert!(
        events.iter().any(
            |e| matches!(e, AgentEvent::Error { message } if message.contains("preflight rejected"))
        ),
        "{events:?}"
    );
    assert!(
        matches!(
            events.last(),
            Some(AgentEvent::Done {
                status: DoneStatus::Completed,
                error: None,
                ..
            })
        ),
        "{events:?}"
    );
    assert!(
        events.contains(&AgentEvent::TextDelta {
            text: "reply:".into()
        }),
        "{events:?}"
    );
}

/// The driver's continue nudge after its overflow compaction.
const NUDGE: &str = "The conversation was compacted because the last request went over the model's context limit. Continue where you left off; don't redo work that's already done.";
const OVERFLOW: &str = "Model rejected the request or context limits";

fn dones(events: &[AgentEvent]) -> Vec<(DoneStatus, Option<String>)> {
    events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::Done { status, error, .. } => Some((*status, error.clone())),
            _ => None,
        })
        .collect()
}

/// A run's events and terminals, and how long they took to arrive.
async fn settle_request(
    harness: PiHarness,
    dir: tempfile::TempDir,
    request: RunRequest,
) -> (Vec<AgentEvent>, Vec<(DoneStatus, Option<String>)>, Duration, tempfile::TempDir) {
    let (c, tx, _) = controls();
    drop(tx);
    let started = std::time::Instant::now();
    let stream = harness
        .with_session_store(dir.path().join("index"))
        .run(request, c)
        .await
        .unwrap();
    let events: Vec<_> =
        tokio::time::timeout(Duration::from_secs(20), stream.map(Result::unwrap).collect())
            .await
            .expect("the turn settled");
    let dones = dones(&events);
    (events, dones, started.elapsed(), dir)
}
async fn settle(
    harness: PiHarness,
    prompt: &str,
) -> (Vec<AgentEvent>, Vec<(DoneStatus, Option<String>)>, Duration, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let request = request(dir.path(), prompt);
    settle_request(harness, dir, request).await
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
async fn wait_for_file(path: std::path::PathBuf) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while !path.exists() {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .expect("the fixture reached the point");
}

/// Pi's answer to the barrier queued behind more than the silence bound of
/// streaming: every frame Pi sends restarts the bound, so the turn ends
/// normally instead of failing on a 'wedged' Pi that was only busy.
#[tokio::test]
async fn a_state_answer_behind_a_long_burst_of_streaming_does_not_time_out() {
    let (events, dones, _, _dir) = settle(
        harness().with_state_query_timeouts(Duration::from_secs(1), Duration::from_secs(20)),
        "state-burst",
    )
    .await;
    assert_eq!(dones, [(DoneStatus::Completed, None)], "{events:?}");
}

/// The answer is already queued (behind a backlog this loop was blocked
/// from reading by a slow consumer) when the deadline has long elapsed:
/// ready input is read before any deadline, so the answer wins.
#[tokio::test]
async fn a_queued_state_answer_wins_over_an_elapsed_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    drop(tx);
    let stream = harness()
        .with_state_query_timeouts(Duration::from_secs(1), Duration::from_secs(2))
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "state-backlog"), c)
        .await
        .unwrap();
    // Read nothing for longer than both bounds: the driver blocks on its
    // full event channel with Pi's answer queued behind the backlog.
    tokio::time::sleep(Duration::from_secs(3)).await;
    let events: Vec<_> =
        tokio::time::timeout(Duration::from_secs(10), stream.map(Result::unwrap).collect())
            .await
            .expect("the turn settled");
    assert_eq!(dones(&events), [(DoneStatus::Completed, None)], "{events:?}");
    let dots = events
        .iter()
        .filter(|e| matches!(e, AgentEvent::TextDelta { text } if text == "x"))
        .count();
    assert_eq!(dots, 300, "the whole backlog was read");
}

/// A Pi that says nothing at all still fails the turn at the silence bound.
#[tokio::test]
async fn a_silent_pi_still_times_out_at_the_silence_bound() {
    let (events, dones, elapsed, _dir) = settle(
        harness().with_state_query_timeouts(Duration::from_secs(1), Duration::from_secs(20)),
        "state-hang",
    )
    .await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored, "{events:?}");
    let error = error.as_deref().unwrap_or_default();
    assert!(error.contains("did not answer a state query within 1s (no output"), "{error}");
    assert!(elapsed < Duration::from_secs(8), "{elapsed:?}");
}

/// A Pi that streams forever and never answers hits the hard cap instead of
/// holding the turn Working forever.
#[tokio::test]
async fn a_noisy_pi_that_never_answers_hits_the_hard_cap() {
    let (events, dones, elapsed, _dir) = settle(
        harness().with_state_query_timeouts(Duration::from_secs(1), Duration::from_secs(3)),
        "state-noise",
    )
    .await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored, "{events:?}");
    let error = error.as_deref().unwrap_or_default();
    assert!(
        error.contains("did not answer a state query within 3s (it kept sending other output; hard cap)"),
        "{error}"
    );
    assert!(elapsed >= Duration::from_millis(2900), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(12), "{elapsed:?}");
}

/// Output with no gap at all still cannot hold the turn past the cap: ready
/// input is read first, but only so far once the cap has passed.
#[tokio::test]
async fn a_flooding_pi_that_never_answers_still_hits_the_hard_cap() {
    let (events, dones, elapsed, _dir) = settle(
        harness().with_state_query_timeouts(Duration::from_secs(1), Duration::from_secs(2)),
        "state-flood",
    )
    .await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored, "{events:?}");
    let error = error.as_deref().unwrap_or_default();
    assert!(error.contains("within 2s (it kept sending other output; hard cap)"), "{error}");
    assert!(elapsed >= Duration::from_millis(1900), "{elapsed:?}");
}

fn read_count(dir: &std::path::Path, file: &str) -> usize {
    std::fs::read_to_string(dir.join(file))
        .map(|s| s.trim().parse().unwrap())
        .unwrap_or(0)
}
fn lines(dir: &std::path::Path, file: &str) -> Vec<String> {
    std::fs::read_to_string(dir.join(file))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}
fn prompts(dir: &std::path::Path) -> Vec<String> {
    lines(dir, "prompts.log")
}

/// An overflow wording Pi does not know: one compact, then the continue
/// nudge (not the opening prompt, and none of its attachments), recovered.
#[tokio::test]
async fn an_unrecognized_overflow_compacts_once_and_sends_the_continue_nudge_without_images() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("shot.png");
    std::fs::write(&png, TINY_PNG).unwrap();
    let mut request = request(dir.path(), "overflow-once");
    request.attachments = vec![png.display().to_string()];
    let (events, dones, _, dir) = settle_request(harness(), dir, request).await;
    assert_eq!(dones, [(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-once", NUDGE]);
    assert_eq!(lines(dir.path(), "prompt-images.log"), ["1", "0"], "the nudge inlines no image");
    assert!(text(&events).contains("reply:overflow-once:retry"), "{events:?}");
}

/// Still over after the one compact and retry: fails, once, keeping the
/// provider's words. Never a second compaction or retry.
#[tokio::test]
async fn an_overflow_that_survives_the_retry_fails_after_exactly_one_attempt() {
    let (events, dones, _, dir) = settle(harness(), "overflow-always").await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored);
    let error = error.as_deref().unwrap_or_default();
    assert!(error.contains(OVERFLOW), "{error}");
    assert!(error.contains("retrying once"), "{error}");
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-always", NUDGE]);
}

/// A retry that fails on something else (a full provider) reports that
/// error alone: no overflow words, so the hub can still hold and re-run it.
#[tokio::test]
async fn a_retry_failing_otherwise_reports_its_own_error_alone() {
    let (events, dones, _, dir) = settle(harness(), "overflow-then-503").await;
    assert_eq!(
        dones,
        [(
            DoneStatus::Errored,
            Some("503 no_room: the provider is at capacity".into())
        )],
        "{events:?}"
    );
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-then-503", NUDGE]);
}

/// Pi already compacted for this overflow on its own: no second compaction.
#[tokio::test]
async fn an_overflow_pi_already_compacted_for_is_not_compacted_again() {
    let (events, dones, _, dir) = settle(harness(), "overflow-auto").await;
    assert_eq!(dones, [(DoneStatus::Errored, Some(OVERFLOW.into()))], "{events:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 0);
    assert_eq!(prompts(dir.path()), ["overflow-auto"]);
}

/// A threshold compaction mid-turn, productive steps after it, then an
/// overflow Pi does not know: the earlier compaction no longer rules the
/// backstop out, so it compacts once and the turn recovers.
#[tokio::test]
async fn an_overflow_after_progress_past_a_threshold_compaction_gets_the_backstop() {
    let (events, dones, _, dir) = settle(harness(), "overflow-after-threshold").await;
    assert_eq!(dones, [(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-after-threshold", NUDGE]);
    assert!(
        text(&events).contains("reply:overflow-after-threshold:retry"),
        "{events:?}"
    );
}

/// An overflow on the very request after a threshold compaction, with no
/// step between: surfaced as it is, never compacted again or retried.
#[tokio::test]
async fn an_overflow_straight_after_a_threshold_compaction_is_surfaced() {
    let (events, dones, _, dir) = settle(harness(), "overflow-after-compaction").await;
    assert_eq!(
        dones,
        [(DoneStatus::Errored, Some(OVERFLOW.into()))],
        "{events:?}"
    );
    assert_eq!(read_count(dir.path(), "compacts"), 0);
    assert_eq!(prompts(dir.path()), ["overflow-after-compaction"]);
}

/// A retry that goes on productively and then outgrows the compacted
/// context again is a new overflow: a second backstop compacts and nudges,
/// and the turn recovers.
#[tokio::test]
async fn an_overflow_after_progress_past_a_retry_gets_a_second_backstop() {
    let (events, dones, _, dir) = settle(harness(), "overflow-twice").await;
    assert_eq!(dones, [(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 2);
    assert_eq!(prompts(dir.path()), ["overflow-twice", NUDGE, NUDGE]);
    let text = text(&events);
    assert!(
        text.contains("progress:overflow-twice:retry1"),
        "{events:?}"
    );
    assert!(text.contains("reply:overflow-twice:retry2"), "{events:?}");
}

/// A turn that keeps outgrowing its context after every backstop runs at
/// most three of them: the fourth overflow is surfaced as it is.
#[tokio::test]
async fn a_turn_runs_at_most_three_overflow_backstops() {
    let (events, dones, _, dir) = settle(harness(), "overflow-cap").await;
    assert_eq!(
        dones,
        [(DoneStatus::Errored, Some(OVERFLOW.into()))],
        "{events:?}"
    );
    assert_eq!(read_count(dir.path(), "compacts"), 3);
    assert_eq!(prompts(dir.path()), ["overflow-cap", NUDGE, NUDGE, NUDGE]);
    assert!(
        text(&events).contains("progress:overflow-cap:retry3"),
        "{events:?}"
    );
}

/// The backstop's compaction failing settles the turn with both errors and
/// no retry.
#[tokio::test]
async fn a_failed_backstop_compaction_reports_both_errors() {
    let (events, dones, _, dir) = settle(harness(), "overflow-compact-fails").await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored);
    let error = error.as_deref().unwrap_or_default();
    assert!(error.contains(OVERFLOW), "{error}");
    assert!(error.contains("Nothing to compact"), "{error}");
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-compact-fails"]);
}

/// A compaction that never answers ends the run at its bound, with the
/// overflow that started it, instead of leaving it Working.
#[tokio::test]
async fn a_wedged_backstop_compaction_ends_at_its_bound() {
    let (events, dones, elapsed, dir) = settle(
        harness().with_overflow_compact_timeout(Duration::from_secs(1)),
        "overflow-compact-hangs",
    )
    .await;
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Errored);
    let error = error.as_deref().unwrap_or_default();
    assert!(error.contains(OVERFLOW), "{error}");
    assert!(error.contains("did not finish within 1s"), "{error}");
    assert!(elapsed < Duration::from_secs(10), "{elapsed:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 1);
    assert_eq!(prompts(dir.path()), ["overflow-compact-hangs"]);
}

/// Stopped while the backstop compacts: its answer, read while the stop
/// drains, sends nothing more to Pi and rewrites no error.
#[tokio::test]
async fn an_interrupt_during_the_backstop_compaction_sends_no_retry() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, token) = controls();
    drop(tx);
    let stream = harness()
        // Long enough to read the compaction's answer while stopping.
        .with_graces(Duration::from_secs(2), Duration::from_millis(100))
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "overflow-compact-slow"), c)
        .await
        .unwrap();
    let collect = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(10), stream.map(Result::unwrap).collect::<Vec<_>>())
            .await
            .expect("the turn settled")
    });
    wait_for_file(dir.path().join("compacting")).await;
    token.cancel();
    let events = collect.await.unwrap();
    let dones = dones(&events);
    assert_eq!(dones.len(), 1, "{events:?}");
    let (status, error) = &dones[0];
    assert_eq!(*status, DoneStatus::Interrupted, "{events:?}");
    let error = error.as_deref().unwrap_or_default();
    assert!(!error.contains("recover"), "{error}");
    // Let anything written to Pi's stdin before its teardown land.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(prompts(dir.path()), ["overflow-compact-slow"]);
    assert_eq!(read_count(dir.path(), "compacts"), 1);
}

/// A steer sent while the backstop compacts waits, then joins the retry run
/// (after the nudge) with its own receipt, in one turn.
#[tokio::test]
async fn a_steer_sent_during_the_backstop_compaction_joins_the_retry() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "overflow-steer"), c)
        .await
        .unwrap();
    let compacting = dir.path().join("compacting");
    let mut sender = Some(tx);
    let mut events = vec![];
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            tokio::select! {
                event = stream.next() => {
                    let Some(event) = event else { break };
                    let done = matches!(event, Ok(AgentEvent::Done { .. }));
                    events.push(event.unwrap());
                    if done {
                        break;
                    }
                }
                _ = tokio::time::sleep(Duration::from_millis(2)), if sender.is_some() && compacting.exists() => {
                    sender.take().unwrap().send(SteerMessage::text("steer-during-compaction")).await.unwrap();
                }
            }
        }
    })
    .await
    .expect("the turn settled");
    assert!(sender.is_none(), "the steer was sent mid-compaction");
    assert_eq!(dones(&events), [(DoneStatus::Completed, None)], "{events:?}");
    assert_eq!(
        prompts(dir.path()),
        ["overflow-steer", NUDGE, "steer-during-compaction"]
    );
    assert_eq!(
        events.iter().filter(|e| matches!(e, AgentEvent::Steered { .. })).count(),
        1,
        "{events:?}"
    );
    assert!(text(&events).contains("reply:steer-during-compaction"), "{events:?}");
}

/// With automatic compaction switched off (`/autocompact off`) the backstop
/// leaves the overflow alone.
#[tokio::test]
async fn an_overflow_with_autocompaction_off_is_not_compacted() {
    let dir = tempfile::tempdir().unwrap();
    let (c, tx, _) = controls();
    let mut stream = harness()
        .with_session_store(dir.path().join("index"))
        .run(request(dir.path(), "/autocompact off"), c)
        .await
        .unwrap();
    let mut sender = Some(tx);
    let mut events = vec![];
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            let done = matches!(event, AgentEvent::Done { .. });
            events.push(event);
            if done {
                match sender.take() {
                    Some(tx) => tx.send(SteerMessage::text("overflow-always")).await.unwrap(),
                    None => break,
                }
            }
        }
    })
    .await
    .expect("both turns settled");
    assert_eq!(
        dones(&events),
        [
            (DoneStatus::Completed, None),
            (DoneStatus::Errored, Some(OVERFLOW.into()))
        ],
        "{events:?}"
    );
    assert_eq!(read_count(dir.path(), "compacts"), 0);
    assert_eq!(prompts(dir.path()), ["overflow-always"]);
}

/// A bare system job (one prompt, nothing to compact) is left alone too.
#[tokio::test]
async fn a_bare_runs_overflow_is_not_compacted() {
    let dir = tempfile::tempdir().unwrap();
    let mut request = request(dir.path(), "overflow-always");
    request.bare_system_prompt = Some("You summarize evidence.".into());
    let (events, dones, _, dir) = settle_request(harness(), dir, request).await;
    assert_eq!(dones, [(DoneStatus::Errored, Some(OVERFLOW.into()))], "{events:?}");
    assert_eq!(read_count(dir.path(), "compacts"), 0);
    assert_eq!(prompts(dir.path()), ["overflow-always"]);
}

/// A real 1x1 grey PNG: inlined images must decode (B96 follow-up 9).
const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00\x3a\x7e\x9b\x55\x00\x00\x00\x0aIDAT\x78\x9c\x63\x60\x00\x00\x00\x02\x00\x01\x48\xaf\xa4\x71\x00\x00\x00\x00IEND\xae\x42\x60\x82";
