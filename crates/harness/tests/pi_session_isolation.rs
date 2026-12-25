#![cfg(feature = "native-fixture")]
//! Isolation guard: a Pi thread whose run names its own agent folder
//! (`PI_CODING_AGENT_DIR` in the run's env, as pill-node does for
//! `<node data>/homes/pi/agent`) keeps every file the driver writes there.
//! The host's `HOME` is NOT overridden by the run, so a driver that read the
//! host's own folder would write its session pointers into the person's
//! real `~/.pi/agent/zeron-sessions`.
//!
//! One test in its own binary: it points this process's `HOME` at a scratch
//! "real home", which no other test may see.
use futures::StreamExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::{CancellationToken, Harness, PiHarness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel};

fn controls() -> RunControls {
    let (_tx, rx) = mpsc::channel(8);
    RunControls {
        realtime: None,
        execution_lease: None,
        steering: rx,
        interrupt: CancellationToken::new(),
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(vec![]);
            rx
        }),
        turn: Default::default(),
    }
}

fn request(cwd: &Path, agent: &Path, prompt: &str, resume: Option<String>) -> RunRequest {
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
        resume,
        attachments: vec![],
        worktree: None,
        mcp: None,
        // The node's isolated home, and only it: no `HOME` of the run's.
        env: [(
            "PI_CODING_AGENT_DIR".to_owned(),
            agent.display().to_string(),
        )]
        .into(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

fn files_under(root: &Path) -> Vec<PathBuf> {
    let mut found = vec![];
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                dirs.push(path);
            } else {
                found.push(path);
            }
        }
    }
    found
}

#[tokio::test]
async fn pi_thread_turns_write_nothing_under_the_real_home_when_home_is_not_overridden() {
    let scratch = tempfile::tempdir().unwrap();
    let real_home = scratch.path().join("real-home");
    let isolated = scratch.path().join("node/homes/pi/agent");
    let cwd = scratch.path().join("project");
    for dir in [&real_home, &isolated, &cwd] {
        std::fs::create_dir_all(dir).unwrap();
    }
    // SAFETY: the only test in this binary, set before any thread of the
    // runtime reads the environment.
    unsafe {
        std::env::set_var("HOME", &real_home);
        std::env::set_var("USERPROFILE", &real_home);
        std::env::remove_var("PI_CODING_AGENT_DIR");
    }

    // As pill-node builds it: no agent folder or session store of its own.
    let harness = PiHarness::new()
        .with_executable(env!("CARGO_BIN_EXE_harness-pi-fixture"))
        .with_graces(Duration::from_millis(100), Duration::from_millis(100));

    let mut id = None;
    for prompt in ["first", "second"] {
        let events: Vec<AgentEvent> = tokio::time::timeout(
            Duration::from_secs(10),
            harness
                .run(request(&cwd, &isolated, prompt, id.clone()), controls())
                .await
                .unwrap()
                .map(Result::unwrap)
                .collect(),
        )
        .await
        .unwrap();
        // The second turn reopens the first's session through the pointer
        // the first wrote (its file sits in the working folder, which no
        // search covers): a lost pointer would be a fresh session and a
        // visible notice.
        assert!(
            !events.iter().any(|e| matches!(e, AgentEvent::Error { .. })),
            "{prompt}: {events:?}"
        );
        let done = events.iter().find_map(|e| match e {
            AgentEvent::Done {
                status, session_id, ..
            } => Some((*status, session_id.clone())),
            _ => None,
        });
        let (status, session) = done.expect("a Done event");
        assert_eq!(status, DoneStatus::Completed, "{prompt}: {events:?}");
        if id.is_some() {
            assert_eq!(session, id, "{prompt} resumed the same session");
        }
        id = session;
    }
    assert!(id.is_some());

    let leaked = files_under(&real_home.join(".pi"));
    assert!(
        leaked.is_empty(),
        "Pi turns wrote into the real home's ~/.pi: {leaked:?}"
    );
    assert!(
        !real_home.join(".pi").exists(),
        "no ~/.pi made in the real home"
    );
    let pointers = files_under(&isolated.join("zeron-sessions"));
    assert_eq!(
        pointers.len(),
        1,
        "the session's one pointer is in the isolated Pi home: {pointers:?}"
    );
}
