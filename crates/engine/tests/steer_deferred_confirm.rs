//! Deferred steer confirmation end to end (bugs #9139, waves/active #9454),
//! through the engine against a real `AcpHarness` (Antigravity's spec) and
//! the fake ACP agent in `tests/fixtures/fake-confirm-acp.py`.
//!
//! - The 17:13:40Z repro: a first message is preempted before its first
//!   output by three steers, the prompt carrying them all wedges with no
//!   byte back, and a fourth steer arrives into the wedge. No steer is
//!   confirmed for the dead prompt; the post-cancel stall retires the
//!   process; the engine resumes the session in a fresh one with every
//!   steer, in order, each in the transcript once. A first message the hub
//!   handed over is the hub's to send again, never the engine's too.
//! - The forensic shape itself: the first message was the engine's own
//!   re-dispatch of an orphaned steer (the hub settled it long before), so
//!   the engine sends it back ahead of the steers that followed it, once.
//! - A steered prompt that answers confirms its steers: the ledger empties
//!   and nothing is re-dispatched.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use zeron_doc::MessageRole;
use zeron_engine::{EngineCore, HarnessRegistry};
use zeron_harness::AcpHarness;
use zeron_proto::{HarnessId, RunRequest, SandboxLevel, SessionStatus};

const CHAT: &str = "chat-steer-deferred-confirm";

struct Rig {
    core: EngineCore,
    log: PathBuf,
    dir: tempfile::TempDir,
}

/// The fake, launched through a wrapper that names its log and `env`: they
/// have to reach every process the engine starts, re-dispatches included.
fn rig(env: &[(&str, &str)], preempt_timeout: Duration, post_cancel_stall: Duration) -> Rig {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/fake-confirm-acp.py");
    let log = dir.path().join("received.jsonl");
    let wrapper = dir.path().join("fake-agy");
    let vars: String = env
        .iter()
        .map(|(key, value)| format!("{key}='{value}' "))
        .collect();
    std::fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nFAKE_CONFIRM_LOG='{}' {vars}\
             FAKE_CONFIRM_ECHO='The request was cancelled by the client.' \
             exec python3 '{}' \"$@\"\n",
            log.display(),
            fake.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let registry = HarnessRegistry::new();
    registry.register(Arc::new(
        AcpHarness::antigravity()
            .with_executable(wrapper)
            .with_preempt_timeout(preempt_timeout)
            .with_post_cancel_stall(Some(post_cancel_stall)),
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
    let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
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

/// Starts `first` and waits until its prompt reached the agent.
async fn started(rig: &Rig, first: &str) {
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
}

async fn steer(rig: &Rig, text: &str, id: &str) {
    rig.core
        .sessions
        .steer(CHAT, text, Some(id.into()))
        .await
        .unwrap();
}


/// The processes the fake ran, in the order they started (by pid).
fn pids(log: &[serde_json::Value]) -> Vec<serde_json::Value> {
    let mut seen = Vec::new();
    for e in log {
        if !seen.contains(&e["pid"]) {
            seen.push(e["pid"].clone());
        }
    }
    seen
}

/// The prompts one process received.
fn prompts_of(log: &[serde_json::Value], pid: &serde_json::Value) -> Vec<String> {
    of(log, "prompt")
        .iter()
        .filter(|e| e["pid"] == *pid)
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

/// `texts` each appear exactly once across `prompts`, in this order.
fn once_in_order(prompts: &[String], texts: &[&str]) {
    let joined = prompts.join("\n\n");
    let mut at = 0;
    for text in texts {
        assert_eq!(joined.matches(text).count(), 1, "{text} once: {prompts:?}");
        let found = joined[at..]
            .find(text)
            .unwrap_or_else(|| panic!("{text} out of order: {prompts:?}"));
        at += found + text.len();
    }
}

fn assert_each_once(rig: &Rig, ids: &[&str]) {
    let entries = transcript(rig);
    for id in ids {
        assert_eq!(
            entries.iter().filter(|e| e.id == *id).count(),
            1,
            "{id} shows once: {entries:?}"
        );
    }
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.role == MessageRole::User)
            .count(),
        ids.len(),
        "no duplicate user messages: {entries:?}"
    );
}


/// The 17:13:40Z wedge with a first message the hub handed over: the
/// steers come back in order in a fresh process; the first message does
/// not (the hub puts a turn that failed unanswered back itself: sending it
/// here too would run it twice).
#[tokio::test]
async fn a_wedge_after_a_preempt_redispatches_every_steer_in_order_but_not_the_hubs_message() {
    let rig = rig(
        &[("FAKE_CONFIRM_PLAN", "silent,hang"), ("FAKE_CONFIRM_SETTLE_MS", "400")],
        Duration::from_secs(5),
        Duration::from_millis(1500),
    );
    started(&rig, "skywards").await;
    steer(&rig, "negotiate", "m-2").await;
    steer(&rig, "get it to 1000", "m-3").await;
    steer(&rig, "sweep", "m-4").await;
    wait_for(|| prompts(&rig).len() == 2, "the steers' prompt").await;
    assert_eq!(
        prompts(&rig)[1],
        "skywards\n\nnegotiate\n\nget it to 1000\n\nsweep",
        "the unstarted first message rides with the steers"
    );
    // A fourth message into the wedge.
    steer(&rig, "later", "m-5").await;
    wait_for(
        || {
            of(&received(&rig), "load").len() == 1
                && status(&rig.core) == Some(SessionStatus::Idle)
        },
        "the session to resume in a fresh process and settle",
    )
    .await;
    // Settle: nothing more arrives (no duplicate re-dispatch).
    tokio::time::sleep(Duration::from_millis(700)).await;
    let log = received(&rig);
    let pids = pids(&log);
    assert_eq!(pids.len(), 2, "the wedged process was replaced: {log:?}");
    assert_eq!(of(&log, "load")[0]["sessionId"], "confirm-session", "the same session");
    let resumed = prompts_of(&log, &pids[1]);
    once_in_order(&resumed, &["negotiate", "get it to 1000", "sweep", "later"]);
    assert!(
        !resumed.iter().any(|p| p.contains("skywards")),
        "the hub's own message is the hub's to send again: {resumed:?}"
    );
    assert_each_once(&rig, &["m-1", "m-2", "m-3", "m-4", "m-5"]);
    assert!(
        transcript(&rig)
            .iter()
            .any(|e| e.role == MessageRole::Assistant && text_of(e).contains("reply:")),
        "the resumed session answered"
    );
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle), "never stranded");
    rig.core.sessions.shutdown().await;
}

/// The forensic shape of bugs #9139: "skywards" was itself the engine's
/// re-dispatch of a steer orphaned by a retired process (the hub settled
/// it then). Its run is preempted before its first output by the next
/// steers and wedges: the engine sends it back ahead of them, in order,
/// and only once.
#[tokio::test]
async fn an_engine_redispatched_first_message_goes_back_ahead_of_its_steers_once() {
    let rig = rig(
        &[
            ("FAKE_CONFIRM_PLANS", "ignore|silent,hang|"),
            ("FAKE_CONFIRM_SETTLE_MS", "400"),
        ],
        Duration::from_millis(500),
        Duration::from_millis(1500),
    );
    started(&rig, "first").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The first process ignores this steer's cancel: retired past the
    // preempt deadline, the engine re-dispatches "skywards" itself.
    steer(&rig, "skywards", "m-2").await;
    wait_for(
        || {
            let log = received(&rig);
            pids(&log).len() >= 2 && prompts_of(&log, &pids(&log)[1]).len() == 1
        },
        "the engine's re-dispatch of the orphaned steer",
    )
    .await;
    assert_eq!(prompts(&rig)[1], "skywards");
    steer(&rig, "negotiate", "m-3").await;
    steer(&rig, "get it to 1000", "m-4").await;
    wait_for(
        || {
            let log = received(&rig);
            pids(&log).len() == 3 && status(&rig.core) == Some(SessionStatus::Idle)
        },
        "the wedge to be retired and the session resumed again",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let log = received(&rig);
    let pids = pids(&log);
    assert_eq!(pids.len(), 3, "{log:?}");
    assert_eq!(
        prompts_of(&log, &pids[1]),
        vec!["skywards", "skywards\n\nnegotiate\n\nget it to 1000"],
        "{log:?}"
    );
    once_in_order(
        &prompts_of(&log, &pids[2]),
        &["skywards", "negotiate", "get it to 1000"],
    );
    assert_each_once(&rig, &["m-1", "m-2", "m-3", "m-4"]);
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle), "never stranded");
    rig.core.sessions.shutdown().await;
}

#[tokio::test]
async fn a_steered_prompt_that_answers_confirms_its_steers_once() {
    let rig = rig(
        &[("FAKE_CONFIRM_PLAN", "silent,thought"), ("FAKE_CONFIRM_SETTLE_MS", "200")],
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    started(&rig, "first").await;
    steer(&rig, "steer-one", "m-2").await;
    wait_for(
        || prompts(&rig).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle),
        "the steer to run and the turn to park",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let log = received(&rig);
    assert_eq!(
        prompts(&rig),
        vec!["first", "first\n\nsteer-one"],
        "confirmed once, never re-dispatched: {log:?}"
    );
    assert!(of(&log, "load").is_empty(), "no restart: {log:?}");
    assert_eq!(status(&rig.core), Some(SessionStatus::Idle));
    assert_each_once(&rig, &["m-1", "m-2"]);
    assert!(
        transcript(&rig).iter().any(|e| e.role == MessageRole::Assistant
            && text_of(e).contains("reply:first\n\nsteer-one")),
        "the steer was answered"
    );
    rig.core.sessions.shutdown().await;
}

/// Answers `first` and parks the session warm. (Not `started`: the first
/// turn answers at once, so `Working` may never be seen.)
async fn parked(rig: &Rig) {
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Antigravity,
            request(rig, "first"),
            Some("m-1".into()),
        )
        .await
        .unwrap();
    wait_for(
        || prompts(rig) == vec!["first".to_owned()] && status(&rig.core) == Some(SessionStatus::Idle),
        "the first turn to answer and park",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
}

/// The hub's next message to a warm session: a dispatch, routed into the
/// parked runtime as the opener of its next turn.
async fn dispatch_warm(rig: &Rig, text: &str, id: &str) {
    rig.core
        .sessions
        .dispatch(
            CHAT,
            HarnessId::Antigravity,
            request(rig, text),
            Some(id.into()),
        )
        .await
        .unwrap();
}

/// waves/active #9454 Review 2 P1: the hub's opener of a warm turn that
/// fails before any output (here agy's usage-limit banner) is the hub's to
/// send again (its failed turn end re-queues it). The engine leaves it be,
/// or it would run twice.
#[tokio::test]
async fn a_warm_turns_opener_that_fails_unanswered_is_left_to_the_hub() {
    let banner = "Usage Limit Reached\nYou have reached your current quota. Please try again later.";
    let rig = rig(
        &[("FAKE_CONFIRM_PLAN", "reply,quota"), ("FAKE_CONFIRM_BANNER", banner)],
        Duration::from_secs(5),
        Duration::from_secs(60),
    );
    parked(&rig).await;
    dispatch_warm(&rig, "skywards", "m-2").await;
    wait_for(
        || status(&rig.core) == Some(SessionStatus::Errored),
        "the warm turn to fail on the limit",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let log = received(&rig);
    assert_eq!(
        prompts(&rig),
        vec!["first", "skywards"],
        "the engine sent the hub's message no second time: {log:?}"
    );
    assert_eq!(pids(&log).len(), 1, "no fresh runtime: {log:?}");
    assert!(of(&log, "load").is_empty(), "{log:?}");
    assert_each_once(&rig, &["m-1", "m-2"]);
    rig.core.sessions.shutdown().await;
}

/// The same failure with a steer behind the opener (folded into the prompt
/// that wedged after the preempt): the steer is the engine's to send again,
/// the opener still the hub's.
#[tokio::test]
async fn a_failed_warm_turn_sends_back_its_steer_but_not_its_opener() {
    let rig = rig(
        &[
            ("FAKE_CONFIRM_PLAN", "reply,silent,hang"),
            ("FAKE_CONFIRM_SETTLE_MS", "300"),
        ],
        Duration::from_secs(5),
        Duration::from_millis(1500),
    );
    parked(&rig).await;
    dispatch_warm(&rig, "skywards", "m-2").await;
    wait_for(|| prompts(&rig).len() == 2, "the warm turn's prompt").await;
    steer(&rig, "negotiate", "m-3").await;
    wait_for(
        || {
            let log = received(&rig);
            pids(&log).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle)
        },
        "the wedge to be retired and the steer to run in a fresh runtime",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let log = received(&rig);
    let pids = pids(&log);
    assert_eq!(
        prompts_of(&log, &pids[0]),
        vec!["first", "skywards", "skywards\n\nnegotiate"],
        "the opener was routed into the warm runtime: {log:?}"
    );
    let resumed = prompts_of(&log, &pids[1]);
    once_in_order(&resumed, &["negotiate"]);
    assert!(
        !resumed.iter().any(|p| p.contains("skywards")),
        "the hub's opener is the hub's to send again: {resumed:?}"
    );
    assert_each_once(&rig, &["m-1", "m-2", "m-3"]);
    rig.core.sessions.shutdown().await;
}

/// A warm turn that ends clean without answering its opener (the agent
/// ignored the steer's cancel and was retired past the preempt deadline)
/// is no failed turn for the hub to re-queue: the engine sends the opener
/// back with the steer, once.
#[tokio::test]
async fn a_cleanly_retired_warm_turn_sends_back_its_opener_and_steer() {
    let rig = rig(
        &[("FAKE_CONFIRM_PLAN", "reply,hang")],
        Duration::from_millis(500),
        Duration::from_secs(60),
    );
    parked(&rig).await;
    dispatch_warm(&rig, "skywards", "m-2").await;
    wait_for(|| prompts(&rig).len() == 2, "the warm turn's prompt").await;
    steer(&rig, "negotiate", "m-3").await;
    wait_for(
        || {
            let log = received(&rig);
            pids(&log).len() == 2 && status(&rig.core) == Some(SessionStatus::Idle)
        },
        "the wedged runtime to be retired and the session resumed",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let log = received(&rig);
    let pids = pids(&log);
    assert_eq!(prompts_of(&log, &pids[0]), vec!["first", "skywards"], "{log:?}");
    once_in_order(&prompts_of(&log, &pids[1]), &["skywards", "negotiate"]);
    assert_each_once(&rig, &["m-1", "m-2", "m-3"]);
    rig.core.sessions.shutdown().await;
}
