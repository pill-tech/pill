//! Antigravity's bare standby ([`zeron_harness::BareStandby`]) against a
//! fake ACP server (`tests/fixtures/fake-agy-standby.py`): `initialize`,
//! `session/new` and the session's mode set when it opens, in the home the
//! host made for the job, no `session/prompt` until it is asked, and its
//! agent going with its one turn, or at once, dropped unasked or found dead,
//! its execution lease let go only after.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{AcpHarness, CancellationToken, ExecutionLease, Harness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

const SYSTEM: &str = "Clean up the dictated transcript.";

fn harness() -> AcpHarness {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-agy-standby.py");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    AcpHarness::antigravity()
        .with_executable(path)
        .with_graces(Duration::from_millis(50), Duration::from_millis(300))
        // Never queued behind other tests' agents.
        .with_startup_concurrency(None)
}

fn request(dir: &Path, bare: bool) -> RunRequest {
    let home = dir.join("home");
    std::fs::create_dir_all(home.join(".gemini")).unwrap();
    let mut env = std::collections::BTreeMap::new();
    for (name, file) in [("FAKE_AGY_PIDFILE", "pid"), ("FAKE_AGY_LOG", "methods"), ("FAKE_AGY_HOME", "home-seen")] {
        env.insert(name.to_owned(), dir.join(file).to_string_lossy().into_owned());
    }
    // The job's own home, as the host makes it.
    env.insert("HOME".to_owned(), home.to_string_lossy().into_owned());
    env.insert("GEMINI_HOME".to_owned(), home.join(".gemini").to_string_lossy().into_owned());
    RunRequest {
        mcp: None,
        prompt: String::new(),
        prompt_prefix: None,
        harness: None,
        model: None,
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: dir.to_string_lossy().into_owned(),
        sandbox: SandboxLevel::ReadOnly,
        auto_approve: false,
        access: Default::default(),
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env,
        bare_system_prompt: bare.then(|| SYSTEM.to_owned()),
        extra_mcp: Vec::new(),
    }
}

fn controls() -> RunControls {
    let (_steer_tx, steer_rx) = mpsc::channel(1);
    RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel::<Vec<UserInputAnswer>>();
            drop(tx);
            rx
        }),
        steering: steer_rx,
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    }
}

async fn pid(dir: &Path) -> i32 {
    for _ in 0..250 {
        if let Ok(pid) = std::fs::read_to_string(dir.join("pid"))
            && let Ok(pid) = pid.trim().parse()
        {
            return pid;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the fake agent never started");
}

fn running(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn methods(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("methods")).unwrap_or_default().lines().map(str::to_owned).collect()
}

async fn lease() -> (Arc<tokio::sync::RwLock<()>>, ExecutionLease) {
    let lock = Arc::new(tokio::sync::RwLock::new(()));
    let lease = Arc::new(lock.clone().read_owned().await);
    (lock, lease)
}

/// Waits for the lease to go; the agent is gone by then.
async fn lease_let_go_after(lock: &tokio::sync::RwLock<()>, pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        if lock.try_write().is_ok() {
            assert!(!running(pid), "the lease went while its agent still ran");
            return;
        }
        if std::time::Instant::now() > deadline {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("the lease was never let go");
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_standby_opens_its_session_in_the_jobs_home_and_prompts_once_when_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut standby = harness().open_bare(request(dir.path(), true)).await.expect("opens").expect("a bare job gets a standby");
    let (lock, lease) = lease().await;
    standby.hold_lease(lease);
    let pid = pid(dir.path()).await;
    assert!(standby.is_alive());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let opened = methods(dir.path());
    assert!(opened.starts_with(&["initialize".to_owned(), "session/new".to_owned()]), "{opened:?}");
    assert!(!opened.iter().any(|m| m == "session/prompt"), "no prompt before the ask: no tokens spent: {opened:?}");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("home-seen")).unwrap(),
        dir.path().join("home/.gemini").to_string_lossy(),
        "the agent runs in the home made for the job"
    );

    let stream = standby.ask("um the words".into(), controls()).await.expect("asked");
    let events: Vec<AgentEvent> = tokio::time::timeout(Duration::from_secs(10), stream.map(|e| e.expect("event")).collect())
        .await
        .expect("the turn ends");
    let text: String = events
        .iter()
        .filter_map(|e| match e {
            AgentEvent::TextDelta { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    // The input, framed with the system prompt (ACP has no field of its own).
    assert!(text.starts_with("echo:") && text.contains(SYSTEM) && text.ends_with("um the words"), "{text}");
    assert!(
        matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })),
        "the stream ends at its completed Done: {events:?}"
    );
    assert_eq!(methods(dir.path()).iter().filter(|m| *m == "session/prompt").count(), 1);
    // The fake stays up after its turn: only the run ending it ends it, and
    // the lease goes after.
    lease_let_go_after(&lock, pid).await;
}

#[tokio::test]
async fn a_standby_dropped_unasked_ends_its_agent_with_no_prompt_then_lets_its_lease_go() {
    let dir = tempfile::tempdir().unwrap();
    let mut standby = harness().open_bare(request(dir.path(), true)).await.unwrap().unwrap();
    let (lock, lease) = lease().await;
    standby.hold_lease(lease);
    let pid = pid(dir.path()).await;
    assert!(lock.try_write().is_err(), "held while it waits");
    drop(standby);
    lease_let_go_after(&lock, pid).await;
    assert!(!methods(dir.path()).iter().any(|m| m == "session/prompt"), "dropped before the ask: not one prompt");
}

#[tokio::test]
async fn a_standby_whose_agent_ended_or_reached_for_a_tool_is_dead_and_never_asked() {
    for after in ["exit", "tool"] {
        let dir = tempfile::tempdir().unwrap();
        let mut req = request(dir.path(), true);
        req.env.insert("FAKE_AGY_AFTER_NEW".into(), after.into());
        let mut standby = harness().open_bare(req).await.unwrap().unwrap();
        let (lock, lease) = lease().await;
        standby.hold_lease(lease);
        let pid = pid(dir.path()).await;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while standby.is_alive() {
            assert!(std::time::Instant::now() < deadline, "{after}: a dead standby still reads as alive");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let refused = match standby.ask("words".into(), controls()).await {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{after}: a dead standby was asked"),
        };
        assert!(refused.contains("already ended"), "{after}: {refused}");
        lease_let_go_after(&lock, pid).await;
        assert!(!methods(dir.path()).iter().any(|m| m == "session/prompt"), "{after}");
    }
}

/// A parked standby holds no startup slot: with one slot in all, a second
/// standby (or any run) opens while the first waits to be asked.
#[tokio::test]
async fn a_parked_standby_holds_no_startup_slot() {
    let harness = harness().with_startup_concurrency(Some(1));
    let (first_dir, second_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let first = harness.open_bare(request(first_dir.path(), true)).await.unwrap().expect("the first opens");
    let second = tokio::time::timeout(Duration::from_secs(10), harness.open_bare(request(second_dir.path(), true)))
        .await
        .expect("the second is not queued behind the parked first")
        .unwrap()
        .expect("the second opens");
    assert!(first.is_alive() && second.is_alive());
    let pids = (pid(first_dir.path()).await, pid(second_dir.path()).await);
    drop(first);
    drop(second);
    for pid in [pids.0, pids.1] {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while running(pid) {
            assert!(std::time::Instant::now() < deadline, "a dropped standby's agent stayed");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test]
async fn only_a_bare_system_job_on_antigravity_gets_a_standby() {
    let dir = tempfile::tempdir().unwrap();
    assert!(harness().open_bare(request(dir.path(), false)).await.unwrap().is_none());
    // Another ACP agent keeps built-in tools it cannot drop: none for it.
    let grok = AcpHarness::grok().with_executable("/nonexistent/never-an-acp");
    assert!(grok.open_bare(request(dir.path(), true)).await.unwrap().is_none());
    assert!(!dir.path().join("pid").exists(), "nothing was started for either");
}
