//! Universal steering, end to end through the engine, against a real
//! `AcpHarness` (Antigravity's spec) and the fake ACP agent in
//! `crates/harness/tests/fixtures/fake-preempt-acp.py`.
//!
//! - An agent without a steering extension gets a mid-turn steer at once:
//!   the generation is cancelled and the steer continues the same session
//!   in the same process.
//! - agy_acp_server 1.1.1's wedge: the agent ignores the preempting cancel
//!   forever. Past the preempt deadline the process is retired with the
//!   steers unconfirmed, and the engine resumes the SAME session in a fresh
//!   process with them — joined into one turn, each message in the
//!   transcript once, the thread never left idle or wedged.
//! - An agent that dies on a stop's cancel: the member's Stop takes the
//!   waiting steers with it; a steer-now's stop has them sent again, once.
//! - An agent that spends a stray cancel on a steer's prompt and exits: the
//!   steer is sent again, once, in the same session.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::stream::BoxStream;
use zeron_doc::MessageRole;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::{AcpHarness, Harness, HarnessError, RunControls};
use zeron_proto::{
    AccessMode, AgentEvent, HarnessId, Model, ReasoningLevel, RunRequest, SandboxLevel,
    SessionStatus, SteeringMode,
};

const CHAT: &str = "chat-steer-preempt";

struct Rig {
    core: EngineCore,
    log: PathBuf,
    dir: tempfile::TempDir,
}

/// The fake, launched through a wrapper that names its log: the log has to
/// reach every process the engine starts, re-dispatches included.
fn rig(preempt_timeout: Duration) -> Rig {
    rig_of(preempt_timeout, |acp| Arc::new(acp))
}

/// [`rig`], the harness registered as `wrap` makes it.
fn rig_of(preempt_timeout: Duration, wrap: impl FnOnce(AcpHarness) -> Arc<dyn Harness>) -> Rig {
    rig_in(preempt_timeout, &[], wrap)
}

/// [`rig_of`], every process of the fake run with `env` (its
/// `FAKE_PREEMPT_*` switches, no `'` in them).
fn rig_in(
    preempt_timeout: Duration,
    env: &[(&str, &str)],
    wrap: impl FnOnce(AcpHarness) -> Arc<dyn Harness>,
) -> Rig {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../harness/tests/fixtures/fake-preempt-acp.py");
    let log = dir.path().join("received.jsonl");
    let wrapper = dir.path().join("fake-agy");
    let env: String = env
        .iter()
        .map(|(key, value)| format!("{key}='{value}' "))
        .collect();
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\n{env}FAKE_PREEMPT_LOG='{}' exec python3 '{}' \"$@\"\n",
            log.display(),
            fixture.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let registry = HarnessRegistry::new();
    registry.register(wrap(
        AcpHarness::antigravity()
            .with_executable(wrapper)
            .with_preempt_timeout(preempt_timeout),
    ));
    let core = EngineCore::assemble(
        &dir.path().join("engine"),
        Arc::new(registry),
        HarnessId::Antigravity,
        None,
    )
    .expect("engine core assembles");
    Rig { core, log, dir }
}

fn request(rig: &Rig, prompt: &str) -> RunRequest {
    RunRequest {
        mcp: None,
        env: Default::default(),
        bare_system_prompt: None,
        prompt: prompt.into(),
        prompt_prefix: None,
        harness: Some(HarnessId::Antigravity),
        model: None,
        reasoning: None,
        model_options: Default::default(),
        cwd: rig.dir.path().display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        extra_mcp: Vec::new(),
    }
}

fn received(rig: &Rig) -> Vec<serde_json::Value> {
    std::fs::read_to_string(&rig.log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn of(log: &[serde_json::Value], event: &str) -> Vec<serde_json::Value> {
    log.iter()
        .filter(|e| e["event"] == event)
        .cloned()
        .collect()
}

fn prompts(rig: &Rig) -> Vec<String> {
    of(&received(rig), "prompt")
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

fn status(core: &EngineCore) -> Option<SessionStatus> {
    core.sessions.session_status(CHAT).map(|s| s.status)
}

async fn wait_for(mut predicate: impl FnMut() -> bool, what: &str) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while !predicate() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn transcript(rig: &Rig) -> Vec<zeron_doc::SessionMessageEntry> {
    rig.core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_entries()
        .unwrap()
}

fn text_of(entry: &zeron_doc::SessionMessageEntry) -> String {
    entry
        .parts
        .iter()
        .filter_map(|part| match part {
            zeron_doc::MessagePart::Text { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// Starts `first` and waits until the agent is streaming its reply.
async fn streaming(rig: &Rig, first: &str) {
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Antigravity,
            request(rig, first),
            Some("m-1".into()),
        )
        .await
        .unwrap();
    wait_for(
        || prompts(rig) == vec![first.to_owned()],
        "the first prompt to reach the agent",
    )
    .await;
    wait_for(
        || status(&rig.core) == Some(SessionStatus::Working),
        "the turn to be working",
    )
    .await;
    assert!(rig.core.sessions.steers_mid_turn(HarnessId::Antigravity));
    assert!(
        !rig.core.sessions.defers_to_turn_end(CHAT, None),
        "a steer is never held to the turn's end"
    );
    tokio::time::sleep(Duration::from_millis(150)).await;
}

#[tokio::test]
async fn a_steer_preempts_a_healthy_agent_in_the_same_process() {
    let rig = rig(Duration::from_secs(5));
    streaming(&rig, "stream").await;
    rig.core
        .sessions
        .steer(CHAT, "steer-one", Some("m-2".into()))
        .await
        .unwrap();
    wait_for(
        || prompts(&rig).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle),
        "the steer to run and the turn to park",
    )
    .await;
    let log = received(&rig);
    assert_eq!(prompts(&rig), vec!["stream", "steer-one"]);
    assert_eq!(of(&log, "cancel").len(), 1);
    assert_eq!(of(&log, "new").len(), 1);
    assert!(of(&log, "load").is_empty(), "no restart: {log:?}");
    let entries = transcript(&rig);
    for id in ["m-1", "m-2"] {
        assert_eq!(entries.iter().filter(|e| e.id == id).count(), 1, "{id}");
    }
    assert!(
        entries
            .iter()
            .any(|e| e.role == MessageRole::Assistant && text_of(e).contains("reply:steer-one")),
        "{entries:?}"
    );
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_steer_the_agent_ignores_resumes_the_session_in_a_fresh_process() {
    let rig = rig(Duration::from_millis(500));
    streaming(&rig, "ignore-cancel").await;
    // Two steers while the agent ignores the first one's cancel.
    rig.core
        .sessions
        .steer(CHAT, "steer-one", Some("m-2".into()))
        .await
        .unwrap();
    rig.core
        .sessions
        .steer(CHAT, "steer-two", Some("m-3".into()))
        .await
        .unwrap();
    wait_for(
        || prompts(&rig).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle),
        "the steers to run in a resumed session",
    )
    .await;
    // Settle: nothing more arrives (no duplicate re-dispatch).
    tokio::time::sleep(Duration::from_millis(500)).await;
    let log = received(&rig);
    assert_eq!(
        prompts(&rig),
        vec!["ignore-cancel", "steer-one\n\nsteer-two"],
        "the steers ran once, joined, after the wedged prompt: {log:?}"
    );
    assert_eq!(of(&log, "cancel").len(), 1, "{log:?}");
    assert_eq!(of(&log, "new").len(), 1, "{log:?}");
    let loads = of(&log, "load");
    assert_eq!(loads.len(), 1, "{log:?}");
    assert_eq!(loads[0]["sessionId"], "preempt-session", "the same session");
    let pids: std::collections::HashSet<_> = log.iter().map(|e| e["pid"].clone()).collect();
    assert_eq!(pids.len(), 2, "the wedged process was replaced: {log:?}");
    assert_eq!(
        status(&rig.core),
        Some(SessionStatus::Idle),
        "never stranded"
    );

    let entries = transcript(&rig);
    for id in ["m-1", "m-2", "m-3"] {
        assert_eq!(
            entries.iter().filter(|e| e.id == id).count(),
            1,
            "{id} shows once: {entries:?}"
        );
    }
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.role == MessageRole::User)
            .count(),
        3,
        "no duplicate user messages: {entries:?}"
    );
    assert!(
        entries.iter().any(|e| e.role == MessageRole::Assistant
            && text_of(e).contains("reply:steer-one\n\nsteer-two")),
        "the steer was answered: {entries:?}"
    );
    rig.core.sessions.shutdown().await;
}

/// A steer only into the running turn, as the node sends the hub's own
/// (`onlyIfRunning`), durable once taken (`keepIfOrphaned`) or not, through
/// the chat's command queue as the node's arrive.
fn steer_only_into_the_turn(
    rig: &Rig,
    prompt: &str,
    message_id: &str,
    keep_if_orphaned: bool,
) -> String {
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            zeron_doc::SessionCommandPayload::Steer {
                prompt: prompt.into(),
                prompt_prefix: None,
                message_id: Some(message_id.into()),
                only_if_running: true,
                keep_if_orphaned,
                non_preemptive: false,
                attachments: Vec::new(),
            },
        )
        .unwrap()
}

fn command_status(rig: &Rig, id: &str) -> Option<zeron_doc::SessionCommandStatus> {
    rig.core
        .doc_host
        .open(CHAT)
        .unwrap()
        .doc()
        .read_commands()
        .unwrap()
        .into_iter()
        .find(|c| c.id == id)
        .map(|c| c.status)
}

/// The 2026-12-18 incident: an ask is answered while the agent works, and
/// the hub's durable "Ask was answered" goes into the running turn only
/// (`onlyIfRunning`), the hub counting it delivered once taken. The agent
/// ignores the preempting cancel (agy_acp_server's wedge) and the runtime
/// is retired with the steer unconfirmed. Durable (`keepIfOrphaned`), it
/// resumes the same session in a fresh process and is answered once,
/// the thread never left failed. Before, it was dropped with the turn.
#[tokio::test]
async fn a_durable_steer_only_into_the_turn_survives_a_wedged_cancel() {
    let rig = rig(Duration::from_millis(500));
    streaming(&rig, "ignore-cancel").await;
    let command = steer_only_into_the_turn(&rig, "steer-one", "m-2", true);
    wait_for(
        || command_status(&rig, &command) == Some(zeron_doc::SessionCommandStatus::Applied),
        "the running turn to take the steer",
    )
    .await;
    wait_for(
        || prompts(&rig).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle),
        "the steer to run in a resumed session",
    )
    .await;
    // Settle: nothing more arrives (no duplicate re-dispatch).
    tokio::time::sleep(Duration::from_millis(500)).await;
    let log = received(&rig);
    assert_eq!(prompts(&rig), vec!["ignore-cancel", "steer-one"], "{log:?}");
    let loads = of(&log, "load");
    assert_eq!(loads.len(), 1, "{log:?}");
    assert_eq!(loads[0]["sessionId"], "preempt-session", "the same session");
    assert_eq!(
        status(&rig.core),
        Some(SessionStatus::Idle),
        "never left failed"
    );
    let entries = transcript(&rig);
    for id in ["m-1", "m-2"] {
        assert_eq!(
            entries.iter().filter(|e| e.id == id).count(),
            1,
            "{id} shows once: {entries:?}"
        );
    }
    assert!(
        entries
            .iter()
            .any(|e| e.role == MessageRole::Assistant && text_of(e).contains("reply:steer-one")),
        "the steer was answered: {entries:?}"
    );
    rig.core.sessions.shutdown().await;
}

/// As above for a steer only for its turn (a nudge, another thread's
/// question for the turn it was asked in, B112): taken, then dropped with
/// the wedged turn, never sent again as a turn of its own; the chat is not
/// left working.
#[tokio::test]
async fn a_steer_only_for_its_turn_is_dropped_with_a_wedged_cancel() {
    let rig = rig(Duration::from_millis(500));
    streaming(&rig, "ignore-cancel").await;
    let command = steer_only_into_the_turn(&rig, "nudge-one", "m-2", false);
    wait_for(
        || command_status(&rig, &command) == Some(zeron_doc::SessionCommandStatus::Applied),
        "the running turn to take the steer",
    )
    .await;
    wait_for(
        || !of(&received(&rig), "cancel").is_empty(),
        "the preempting cancel",
    )
    .await;
    wait_for(
        || status(&rig.core).is_some_and(|s| s != SessionStatus::Working),
        "the wedged turn to end",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let log = received(&rig);
    assert_eq!(
        prompts(&rig),
        vec!["ignore-cancel"],
        "never sent again: {log:?}"
    );
    assert!(of(&log, "load").is_empty(), "no turn of its own: {log:?}");
    assert_ne!(
        status(&rig.core),
        Some(SessionStatus::Working),
        "not left working"
    );
    rig.core.sessions.shutdown().await;
}

/// The ACP driver, opted in to stopping an open tool call for a steer
/// ([`Harness::steer_stops_tool`]). No ACP agent opts in today; the driver's
/// in-place stop is what a steer-now rests on once one does.
struct StopsToolForSteers(AcpHarness);

#[async_trait::async_trait]
impl Harness for StopsToolForSteers {
    fn id(&self) -> HarnessId {
        self.0.id()
    }
    fn display_name(&self) -> &str {
        self.0.display_name()
    }
    fn supports_steering(&self) -> bool {
        self.0.supports_steering()
    }
    fn steering_mode(&self) -> SteeringMode {
        self.0.steering_mode()
    }
    fn reasoning_levels(&self) -> &[ReasoningLevel] {
        self.0.reasoning_levels()
    }
    fn authoritative_prompt_end(&self) -> bool {
        self.0.authoritative_prompt_end()
    }
    fn stops_turn_in_place(&self) -> bool {
        self.0.stops_turn_in_place()
    }
    fn steer_stops_tool(&self) -> bool {
        true
    }
    fn same_runtime(&self, live: &RunRequest, next: &RunRequest) -> bool {
        self.0.same_runtime(live, next)
    }
    fn reconfigures_in_place(&self, live: &RunRequest, next: &RunRequest) -> bool {
        self.0.reconfigures_in_place(live, next)
    }
    fn access_modes(&self) -> &[AccessMode] {
        self.0.access_modes()
    }
    fn installed(&self) -> bool {
        self.0.installed()
    }
    async fn models(&self) -> Result<Vec<Model>, HarnessError> {
        self.0.models().await
    }
    async fn run(
        &self,
        request: RunRequest,
        controls: RunControls,
    ) -> Result<BoxStream<'static, Result<AgentEvent, HarnessError>>, HarnessError> {
        self.0.run(request, controls).await
    }
}

/// Starts a turn whose tool call stays open until a cancel, which the agent
/// dies on without ever answering the prompt.
async fn in_a_tool_it_dies_in(rig: &Rig) {
    streaming(rig, "tool-then-exit").await;
    wait_for(
        || !of(&received(rig), "tool-start").is_empty(),
        "the tool call to open",
    )
    .await;
}

fn steer_command(rig: &Rig, prompt: &str, message_id: &str, non_preemptive: bool) -> String {
    rig.core
        .doc_host
        .queue_command(
            CHAT,
            zeron_doc::SessionCommandPayload::Steer {
                prompt: prompt.into(),
                prompt_prefix: None,
                message_id: Some(message_id.into()),
                only_if_running: false,
                keep_if_orphaned: false,
                non_preemptive,
                attachments: Vec::new(),
            },
        )
        .unwrap()
}

/// #55771 M4: the member stops the turn and the agent dies on the stop's
/// cancel. The turn ends stopped, no crash: the steer waiting for it goes
/// with it and is never sent again, and the next message resumes the session
/// in a fresh process without it.
#[tokio::test]
async fn a_stop_the_agent_dies_on_drops_the_waiting_steer() {
    let rig = rig(Duration::from_secs(5));
    in_a_tool_it_dies_in(&rig).await;
    // Waits for the tool: no cancel for it yet.
    rig.core
        .sessions
        .steer(CHAT, "steer-one", Some("m-2".into()))
        .await
        .unwrap();
    assert!(of(&received(&rig), "cancel").is_empty());
    assert!(rig.core.sessions.stop_turn(CHAT).await.unwrap());
    wait_for(
        || status(&rig.core) == Some(SessionStatus::Idle),
        "the stopped turn to end idle, not errored",
    )
    .await;
    // Settle: nothing is sent again.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    let log = received(&rig);
    assert_eq!(prompts(&rig), vec!["tool-then-exit"], "{log:?}");
    assert_eq!(of(&log, "cancel").len(), 1, "{log:?}");
    assert_eq!(of(&log, "exit").len(), 1, "{log:?}");
    assert!(of(&log, "load").is_empty(), "{log:?}");
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle));

    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Antigravity,
            request(&rig, "next"),
            Some("m-3".into()),
        )
        .await
        .unwrap();
    wait_for(
        || prompts(&rig).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle),
        "the next message to run",
    )
    .await;
    let log = received(&rig);
    assert_eq!(prompts(&rig), vec!["tool-then-exit", "next"], "{log:?}");
    assert_eq!(of(&log, "load").len(), 1, "the same session: {log:?}");
    rig.core.sessions.shutdown().await;
}

/// #55771 M4: a steer-now stops the turn for its open tool call, and the
/// agent dies on that stop's cancel. Neither the steer nor the system steer
/// waiting before it is lost or sent twice: both run in a fresh process, in
/// the same session. Whether the stop reads as settled or its run as gone is
/// a race, so it runs several rounds.
#[tokio::test]
async fn a_steer_now_the_agent_dies_on_sends_every_steer_again_once() {
    for round in 0..6 {
        let rig = rig_of(Duration::from_secs(5), |acp| {
            Arc::new(StopsToolForSteers(acp))
        });
        in_a_tool_it_dies_in(&rig).await;
        wait_for(
            || rig.core.sessions.steer_stops_tool(CHAT),
            "the engine to see the tool call open",
        )
        .await;
        // The system's never stops the tool: it waits in the ledger.
        let waiting = steer_command(&rig, "steer-one", "m-2", true);
        wait_for(
            || command_status(&rig, &waiting) == Some(zeron_doc::SessionCommandStatus::Applied),
            "the turn to take the system steer",
        )
        .await;
        assert!(of(&received(&rig), "cancel").is_empty(), "{round}");
        steer_command(&rig, "steer-two", "m-3", false);
        let sent = |text: &str| prompts(&rig).join("\n\n").matches(text).count();
        wait_for(
            || {
                sent("steer-one") > 0
                    && sent("steer-two") > 0
                    && status(&rig.core) == Some(SessionStatus::Idle)
            },
            "both steers to run",
        )
        .await;
        // Settle: nothing is sent a second time.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let log = received(&rig);
        assert_eq!(sent("steer-one"), 1, "{round}: {log:?}");
        assert_eq!(sent("steer-two"), 1, "{round}: {log:?}");
        assert_eq!(sent("tool-then-exit"), 1, "{round}: {log:?}");
        assert_eq!(of(&log, "cancel").len(), 1, "{round}: {log:?}");
        assert_eq!(of(&log, "exit").len(), 1, "{round}: {log:?}");
        assert_eq!(
            of(&log, "new").len(),
            1,
            "the same session: {round}: {log:?}"
        );
        let entries = transcript(&rig);
        for id in ["m-1", "m-2", "m-3"] {
            assert_eq!(
                entries.iter().filter(|e| e.id == id).count(),
                1,
                "{round}: {id} shows once: {entries:?}"
            );
        }
        rig.core.sessions.shutdown().await;
    }
}

/// #57179 M3: the turn's own end beats a steer's preempting cancel, the agent
/// spends that stray cancel on the steer's prompt (settled `cancelled` with
/// nothing said, or answered only "Stopped waiting…") and exits, the exit read
/// first. The steer was never handled: it is neither dropped nor taken for
/// answered, and goes once more, in a fresh process of the same session.
#[tokio::test]
async fn a_steer_spent_on_a_stray_cancel_before_an_exit_is_sent_again_once() {
    const STOPPED_WAITING: &str = "Stopped waiting for another Hermes process on this session.";
    for (settle, say) in [("cancelled", ""), ("end_turn", STOPPED_WAITING)] {
        let rig = rig_in(
            Duration::from_secs(5),
            &[
                ("FAKE_PREEMPT_STRAY", "keep"),
                ("FAKE_PREEMPT_SECOND", "cancel-then-exit"),
                ("FAKE_PREEMPT_EXIT_AT_ONCE", "1"),
                ("FAKE_PREEMPT_EXIT_SETTLE", settle),
                ("FAKE_PREEMPT_EXIT_SAY", say),
            ],
            |acp| Arc::new(acp.with_exit_read_first()),
        );
        streaming(&rig, "idle-cancel").await;
        rig.core
            .sessions
            .steer(CHAT, "steer-one", Some("m-2".into()))
            .await
            .unwrap();
        wait_for(
            || prompts(&rig).len() == 3 && status(&rig.core) == Some(SessionStatus::Idle),
            "the steer to run again",
        )
        .await;
        // Settle: nothing is sent a third time.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let log = received(&rig);
        assert_eq!(
            prompts(&rig),
            vec!["idle-cancel", "steer-one", "steer-one"],
            "{settle}: {log:?}"
        );
        assert_eq!(of(&log, "cancel").len(), 1, "{settle}: {log:?}");
        assert_eq!(of(&log, "exit").len(), 1, "{settle}: {log:?}");
        assert_eq!(of(&log, "new").len(), 1, "{settle}: {log:?}");
        assert_eq!(of(&log, "load").len(), 1, "{settle}: {log:?}");
        let entries = transcript(&rig);
        for id in ["m-1", "m-2"] {
            assert_eq!(
                entries.iter().filter(|e| e.id == id).count(),
                1,
                "{settle}: {id} shows once: {entries:?}"
            );
        }
        let said: String = entries.iter().map(text_of).collect();
        assert_eq!(
            said.matches("reply:steer-one").count(),
            1,
            "{settle}: {said}"
        );
        assert!(!said.contains("Stopped waiting"), "{settle}: {said}");
        rig.core.sessions.shutdown().await;
    }
}
