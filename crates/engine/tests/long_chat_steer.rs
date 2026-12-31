//! A send on a long chat nobody shows reads none of its transcript whole
//! (B81 follow-up 2). A Run drained from the command log notes a provider
//! switch (the chat's latest seam, its last reply) and writes the user's
//! message (deduped by id), and its turn starts by gathering the images
//! the chat already shows; a Steer writes its message too, parked or
//! live. On a chat nobody shows each whole read is whole, held under the
//! doc's change lock while the chat's writers wait: ~100-150 ms on a
//! ~49 MB chat. Each lookup now comes from the doc's entry index.
//!
//! Measured here on a real engine: the drained Run, a steer to the parked
//! runtime and a steer into the live turn each land without one entry
//! read through the transcript read, and the lookups they make cost a
//! fraction of the whole read they replaced (printed with `--nocapture`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use futures::StreamExt;
use futures::stream::BoxStream;
use tokio::sync::mpsc;

use zeron_doc::{
    MessagePart, MessageRole, MessageStatus, SessionCommandPayload, SessionCommandStatus,
    SessionMessageEntry,
};
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{Harness, HarnessError, RunControls};
use zeron_proto::{
    AgentEvent, DoneStatus, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode,
};

const CHAT: &str = "chat-long-steer";
/// Entries already in the chat, and each one's text: a few MB, long enough
/// that a whole read stands well apart from the index's lookups.
const ENTRIES: usize = 2_000;
const TEXT_BYTES: usize = 1_500;

#[derive(Default)]
struct Ledger {
    /// Every prompt the agent read, in order.
    read: Mutex<Vec<String>>,
    /// Ends the turn in progress.
    release: tokio::sync::Notify,
}

/// One persistent agent process per `run()`, reading steers at step
/// boundaries: each prompt's turn stays open until released, then the
/// runtime parks for the next one.
struct ParkAgent {
    ledger: Arc<Ledger>,
}

#[async_trait]
impl Harness for ParkAgent {
    fn id(&self) -> HarnessId {
        HarnessId::Mock
    }
    fn display_name(&self) -> &str {
        "Park agent"
    }
    fn supports_steering(&self) -> bool {
        true
    }
    fn steering_mode(&self) -> SteeringMode {
        SteeringMode::StepBoundary
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        &[ReasoningLevel::Medium]
    }
    fn deterministic_turn_end(&self) -> bool {
        true
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        Ok(vec![])
    }
    async fn run(
        &self,
        request: RunRequest,
        mut controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        let ledger = self.ledger.clone();
        let (tx, rx) = mpsc::channel::<Result<AgentEvent, HarnessError>>(64);
        tokio::spawn(async move {
            let send = |event: AgentEvent| {
                let tx = tx.clone();
                async move { tx.send(Ok(event)).await.is_ok() }
            };
            let _ = send(AgentEvent::SessionStarted {
                harness: HarnessId::Mock,
                model: "park".into(),
                tools: vec![],
                cwd: request.cwd.clone(),
                session_id: "provider-session".into(),
                assistant_message_id: "a0".into(),
            })
            .await;
            let mut next = Some(request.prompt.clone());
            loop {
                let prompt = match next.take() {
                    Some(prompt) => prompt,
                    None => tokio::select! {
                        _ = controls.interrupt.cancelled() => return,
                        steer = controls.steering.recv() => {
                            let Some(steer) = steer else { return };
                            if !send(AgentEvent::Steered {
                                assistant_message_id: None,
                                next_assistant_message_id: None,
                                message_id: None,
                            })
                            .await
                            {
                                return;
                            }
                            steer.prompt
                        }
                    },
                };
                ledger.read.lock().unwrap().push(prompt.clone());
                let _ = send(AgentEvent::TextDelta {
                    text: format!("on it: {prompt}"),
                })
                .await;
                tokio::select! {
                    _ = controls.interrupt.cancelled() => return,
                    _ = ledger.release.notified() => {}
                }
                let done = AgentEvent::Done {
                    status: DoneStatus::Completed,
                    result: None,
                    error: None,
                    session_id: Some("provider-session".into()),
                };
                if !send(done).await {
                    return;
                }
            }
        });
        Ok(
            futures::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (e, rx)) })
                .boxed(),
        )
    }
}

fn request(prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        env: Default::default(),
        bare_system_prompt: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: Some(HarnessId::Mock),
        model: Some("park-1".into()),
        reasoning: Some(ReasoningLevel::Medium),
        model_options: Default::default(),
        cwd: "/tmp".into(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: false,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        extra_mcp: Vec::new(),
    }
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The fastest of `runs` timings of `f`.
fn fastest(runs: usize, mut f: impl FnMut()) -> Duration {
    (0..runs)
        .map(|_| {
            let started = Instant::now();
            f();
            started.elapsed()
        })
        .min()
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_on_an_unwatched_long_chat_reads_no_entry_whole() {
    let ledger = Arc::new(Ledger::default());
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(ParkAgent {
        ledger: ledger.clone(),
    }));
    let dir = tempfile::tempdir().unwrap();
    let core = EngineCore::assemble(dir.path(), Arc::new(registry), HarnessId::Mock, None)
        .expect("engine core assembles");
    let handle = core.doc_host.open(CHAT).unwrap();
    let doc = handle.doc();
    let body = "words ".repeat(TEXT_BYTES / 6);
    for i in 0..ENTRIES {
        let role = if i % 2 == 0 {
            MessageRole::User
        } else {
            MessageRole::Assistant
        };
        let mut parts = vec![MessagePart::Text {
            id: format!("old-{i}-t"),
            text: body.clone(),
        }];
        // Now and then a screenshot a tool took.
        if i % 250 == 1 {
            parts.push(MessagePart::Image {
                id: format!("old-{i}-tool:image"),
                path: format!("/uploads/old-{i}.png"),
                name: format!("old-{i}.png"),
                mime_type: "image/png".into(),
            });
        }
        doc.push_message(&SessionMessageEntry {
            id: format!("old-{i}"),
            role,
            parts,
            created_at: i as i64,
            device_id: "earlier".into(),
            status: Some(MessageStatus::Complete),
            continuation_of: None,
            duration_ms: None,
            by_agent: false,
        })
        .unwrap();
    }
    // Nobody shows it: every transcript read is whole, and keeps nothing.
    doc.set_keep_read_cache(false);
    let read_ledger = || ledger.read.lock().unwrap().clone();
    let status = || core.sessions.session_status(CHAT).map(|s| s.status);

    // A Run, drained from the command log: the provider-switch note and
    // the user's message, then the dispatch.
    let before_all = doc.entries_read();
    let reads = before_all;
    let started = Instant::now();
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Run {
                request: request("first"),
                message_id: "m-run".into(),
            },
        )
        .unwrap();
    wait_for(
        || doc.has_entry("m-run").unwrap() && read_ledger() == ["first"],
        "the run's message and its turn",
    )
    .await;
    let run_landed = started.elapsed();
    assert_eq!(
        doc.entries_read(),
        reads,
        "the drained Run read no entry through the transcript read"
    );
    ledger.release.notify_one();
    wait_for(
        || status() == Some(SessionStatus::Idle),
        "the run's turn to end",
    )
    .await;

    // A steer to the parked runtime.
    let reads = doc.entries_read();
    let started = Instant::now();
    core.doc_host
        .queue_command(
            CHAT,
            SessionCommandPayload::Steer {
                prompt: "steer now".into(),
                prompt_prefix: None,
                message_id: Some("m-steer".into()),
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive: false,
                attachments: Vec::new(),
            },
        )
        .unwrap();
    wait_for(
        || doc.has_entry("m-steer").unwrap() && read_ledger().len() == 2,
        "the steer to be read",
    )
    .await;
    let steer_landed = started.elapsed();
    assert_eq!(
        doc.entries_read(),
        reads,
        "the parked steer read no entry through the transcript read"
    );

    // A steer into the live turn (still open), and the same message sent
    // again: one entry.
    let reads = doc.entries_read();
    let started = Instant::now();
    let live: Vec<String> = (0..2)
        .map(|_| {
            core.doc_host
                .queue_command(
                    CHAT,
                    SessionCommandPayload::Steer {
                        prompt: "and this".into(),
                        prompt_prefix: None,
                        message_id: Some("m-live".into()),
                        only_if_running: false,
                        keep_if_orphaned: false,
                        non_preemptive: false,
                        attachments: Vec::new(),
                    },
                )
                .unwrap()
        })
        .collect();
    wait_for(
        || doc.has_entry("m-live").unwrap(),
        "the live steer's message",
    )
    .await;
    let live_landed = started.elapsed();
    // Both sends drained (the second one's dedupe included), not just the
    // first one's message landed.
    wait_for(
        || {
            let commands = doc.read_commands().unwrap();
            live.iter().all(|id| {
                commands
                    .iter()
                    .any(|c| &c.id == id && c.status != SessionCommandStatus::Pending)
            })
        },
        "both live steers to leave Pending",
    )
    .await;
    assert_eq!(
        doc.entries_read(),
        reads,
        "the live steer read no entry through the transcript read"
    );
    assert_eq!(doc.entries_cached(), 0, "nothing of the transcript kept");
    for _ in 0..4 {
        ledger.release.notify_one();
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    wait_for(
        || read_ledger().iter().any(|p| p == "and this"),
        "the live steer to be read",
    )
    .await;

    let whole = doc.read_entries_whole().unwrap();
    for id in ["m-run", "m-steer", "m-live"] {
        assert_eq!(
            whole.iter().filter(|e| e.id == id).count(),
            1,
            "{id} is in the transcript once"
        );
    }
    assert!(whole.len() > ENTRIES);
    // The whole exchange, turn ends included: still not one entry read.
    assert_eq!(
        doc.entries_read(),
        before_all,
        "the run, the steers and their turns read no entry through the transcript read"
    );
    assert_eq!(doc.entries_cached(), 0, "nothing of the transcript kept");

    // What each send's lookups cost now, against the whole read each one
    // made before, on the same chat (index warm, as for every send after
    // the chat's first).
    let whole_read = fastest(5, || {
        doc.read_entries_whole().unwrap();
    });
    let dedupe = fastest(5, || {
        assert!(!doc.has_entry("never-sent").unwrap());
    });
    let switch_note = fastest(5, || {
        doc.read_latest_seam_entry().unwrap();
        doc.last_non_user_entry_id().unwrap();
        doc.unanswered_user_entries().unwrap();
    });
    let images = fastest(5, || {
        assert_eq!(doc.read_entries_with_images().unwrap().len(), ENTRIES / 250);
    });
    eprintln!(
        "long_chat_steer: {} entries; whole read {whole_read:?}; dedupe {dedupe:?}; \
         switch note {switch_note:?}; run's images {images:?}; run landed {run_landed:?}; parked steer {steer_landed:?}; \
         live steer {live_landed:?}",
        whole.len()
    );
    assert!(
        dedupe * 10 < whole_read,
        "the dedupe ({dedupe:?}) costs a fraction of a whole read ({whole_read:?})"
    );
    assert!(
        switch_note * 10 < whole_read,
        "the switch note's lookups ({switch_note:?}) cost a fraction of a whole read ({whole_read:?})"
    );
    assert!(
        images * 10 < whole_read,
        "a run's images ({images:?}) cost a fraction of a whole read ({whole_read:?})"
    );
    core.sessions.shutdown().await;
}
