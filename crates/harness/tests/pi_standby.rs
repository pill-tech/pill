//! Pi's bare standby ([`zeron_harness::BareStandby`]) against a fake
//! `pi --mode rpc` (`tests/fixtures/fake-pi-standby.py`): the process is
//! started and bootstrapped when it opens, its system prompt in a file of its
//! own and never on its arguments, no `prompt` line until it is asked, and
//! its process (and the prompt's file) go with its one turn, or at once,
//! dropped unasked, its execution lease let go only after.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, ExecutionLease, Harness, PiHarness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

const SYSTEM: &str = "Clean up the dictated transcript. Vocabulary: Zeronx, Pillbox.";

fn fixture_path() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("fake-pi-standby.py");
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
    }
    path
}

fn harness() -> PiHarness {
    PiHarness::new()
        .with_executable(fixture_path())
        // Never consult the developer's own Pi settings.
        .with_agent_dir(Path::new(env!("CARGO_TARGET_TMPDIR")).join("pi-standby-agent"))
        .with_graces(Duration::from_millis(50), Duration::from_millis(300))
}

fn request(dir: &Path, bare: bool) -> RunRequest {
    let mut env = std::collections::BTreeMap::new();
    for (name, file) in [("FAKE_PI_ARGV", "argv"), ("FAKE_PI_PIDFILE", "pid"), ("FAKE_PI_PROMPT_MARK", "prompt")] {
        env.insert(name.to_owned(), dir.join(file).to_string_lossy().into_owned());
    }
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
        if let Ok(pid) = std::fs::read_to_string(dir.join("pid")) {
            return pid.trim().parse().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the fake pi never started");
}

fn running(pid: i32) -> bool {
    // SAFETY: signal 0 only probes whether the pid exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

async fn gone(pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while running(pid) {
        if std::time::Instant::now() > deadline {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("the standby's pi outlived it");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The system prompt's file, as the fake was given it.
fn argv(dir: &Path) -> Vec<String> {
    serde_json::from_str(&std::fs::read_to_string(dir.join("argv")).unwrap()).unwrap()
}

fn system_file(args: &[String]) -> PathBuf {
    let at = args.iter().position(|a| a == "--system-prompt").expect("a system prompt");
    PathBuf::from(&args[at + 1])
}

/// A lease on a lock of the test's own, and the lock to see when it goes.
async fn lease() -> (Arc<tokio::sync::RwLock<()>>, ExecutionLease) {
    let lock = Arc::new(tokio::sync::RwLock::new(()));
    let lease = Arc::new(lock.clone().read_owned().await);
    (lock, lease)
}

/// Waits for the lease to go; the process is gone by then.
async fn lease_let_go_after(lock: &tokio::sync::RwLock<()>, pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        if lock.try_write().is_ok() {
            assert!(!running(pid), "the lease went while its process still ran");
            return;
        }
        assert!(std::time::Instant::now() < deadline, "the lease was never let go");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_standby_is_bootstrapped_with_its_prompt_off_argv_and_answers_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut standby = harness().open_bare(request(dir.path(), true)).await.expect("opens").expect("a bare job gets a standby");
    let (lock, lease) = lease().await;
    standby.hold_lease(lease);
    let pid = pid(dir.path()).await;
    assert!(standby.is_alive());
    // The prompt's words are in its file alone, never in the process's
    // arguments (which every local user reads).
    let args = argv(dir.path());
    assert!(!args.iter().any(|a| a.contains("Vocabulary") || a.contains("Zeronx")), "{args:?}");
    let file = system_file(&args);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), SYSTEM);
    for flag in ["--no-session", "--no-tools", "--no-extensions", "--no-skills", "--no-context-files", "--no-approve"] {
        assert!(args.iter().any(|a| a == flag), "{flag}: {args:?}");
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!dir.path().join("prompt").exists(), "no prompt line before the ask: no tokens spent");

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
    assert_eq!(text, format!("system:{SYSTEM}|reply:um the words"), "{events:?}");
    assert!(
        matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })),
        "the stream ends at its completed Done: {events:?}"
    );
    assert_eq!(std::fs::read_to_string(dir.path().join("prompt")).unwrap(), "um the words");
    // Its process, then its lease, then nothing left of its prompt's file:
    // the lease is looked at first, so one let go before the reap fails.
    lease_let_go_after(&lock, pid).await;
    gone(pid).await;
    assert!(!file.exists(), "the system prompt's file went with the run");
}

/// A bootstrap that fails fails the open, with its process ended and
/// reaped and its system prompt's file gone before the error is said.
#[tokio::test]
async fn a_failed_bootstrap_ends_its_pi_and_removes_its_prompt_file_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), true);
    req.env.insert("FAKE_PI_FAIL_BOOTSTRAP".into(), "1".into());
    let failed = match harness().open_bare(req).await {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a standby whose bootstrap failed opened"),
    };
    assert!(failed.contains("bootstrap refused"), "{failed}");
    let pid = pid(dir.path()).await;
    assert!(!running(pid), "the open said it failed while its pi still ran");
    let file = system_file(&argv(dir.path()));
    assert!(!file.exists() && !file.parent().unwrap().exists(), "its system prompt's file and folder are gone");
    assert!(!dir.path().join("prompt").exists());
}

#[tokio::test]
async fn a_standby_dropped_unasked_ends_its_pi_with_no_prompt_then_lets_its_lease_go() {
    let dir = tempfile::tempdir().unwrap();
    let mut standby = harness().open_bare(request(dir.path(), true)).await.unwrap().unwrap();
    let (lock, lease) = lease().await;
    standby.hold_lease(lease);
    let pid = pid(dir.path()).await;
    let file = system_file(&argv(dir.path()));
    assert!(lock.try_write().is_err(), "held while it waits");
    drop(standby);
    lease_let_go_after(&lock, pid).await;
    assert!(!dir.path().join("prompt").exists(), "dropped before the ask: not one prompt");
    assert!(!file.exists(), "its system prompt's file went with it");
}

#[tokio::test]
async fn a_standby_whose_pi_ended_on_its_own_is_dead_and_never_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), true);
    req.env.insert("FAKE_PI_EXIT_AFTER_STATE".into(), "1".into());
    let mut standby = harness().open_bare(req).await.unwrap().unwrap();
    let (lock, lease) = lease().await;
    standby.hold_lease(lease);
    let pid = pid(dir.path()).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while standby.is_alive() {
        assert!(std::time::Instant::now() < deadline, "an ended pi still reads as alive");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let refused = match standby.ask("words".into(), controls()).await {
        Err(e) => e.to_string(),
        Ok(_) => panic!("a dead standby was asked"),
    };
    assert!(refused.contains("already ended"), "{refused}");
    lease_let_go_after(&lock, pid).await;
    assert!(!dir.path().join("prompt").exists());
}

/// A cold bare run gives Pi its system prompt the same way: by its file's
/// path, never its words.
#[tokio::test]
async fn a_cold_bare_run_keeps_its_system_prompt_off_argv_too() {
    let dir = tempfile::tempdir().unwrap();
    let mut req = request(dir.path(), true);
    req.prompt = "cold words".into();
    let stream = harness().run(req, controls()).await.unwrap();
    let events: Vec<AgentEvent> = tokio::time::timeout(Duration::from_secs(10), stream.map(|e| e.expect("event")).collect())
        .await
        .expect("the run ends");
    assert!(
        events.iter().any(|e| matches!(e, AgentEvent::TextDelta { text } if text == &format!("system:{SYSTEM}|reply:cold words"))),
        "{events:?}"
    );
    let args = argv(dir.path());
    assert!(!args.iter().any(|a| a.contains("Vocabulary") || a.contains("Zeronx")), "{args:?}");
    let file = system_file(&args);
    gone(pid(dir.path()).await).await;
    // The file goes as the run's process is dropped, just after it is reaped.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while file.exists() {
        assert!(std::time::Instant::now() < deadline, "the cold run's system prompt file stayed");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn only_a_bare_system_job_gets_a_standby() {
    let dir = tempfile::tempdir().unwrap();
    assert!(harness().open_bare(request(dir.path(), false)).await.unwrap().is_none());
    assert!(!dir.path().join("pid").exists(), "nothing was started for it");
}
