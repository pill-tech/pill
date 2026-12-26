//! `RunRequest::env` (host-resolved credentials on a Cloud device) reaches the
//! agent process each native driver spawns.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use zeron_harness::{AcpHarness, CancellationToken, ClaudeHarness, CodexHarness, Harness, MuseHarness, OpencodeHarness, PiHarness, RunControls};
use zeron_proto::{RunRequest, SandboxLevel, UserInputAnswer, UserInputQuestion};

/// A stand-in agent CLI: records the env it was started with into its cwd
/// (atomically, so the reader never sees a partial file) and exits.
fn env_dumper(dir: &Path) -> PathBuf {
    crate::executable_script(
        &dir.join("agent.sh"),
        "#!/bin/sh\nprintf 'CODEX_HOME=%s\\nGH_TOKEN=%s\\nANTHROPIC_API_KEY=%s\\n' \
         \"$CODEX_HOME\" \"$GH_TOKEN\" \"$ANTHROPIC_API_KEY\" > env.tmp\n\
         mv env.tmp env.txt\nexit 0\n",
    )
}

fn request(cwd: &Path) -> RunRequest {
    RunRequest {
        prompt: "hello".into(),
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
        attachments: Vec::new(),
        worktree: None,
        mcp: None,
        bare_system_prompt: None,
        env: [
            ("CODEX_HOME".to_string(), "/managed/codex-home".to_string()),
            ("GH_TOKEN".to_string(), "ghu_test".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "sk-ant-test".to_string()),
        ]
        .into_iter()
        .collect(),
        extra_mcp: Vec::new(),
    }
}

fn controls() -> RunControls {
    let (_steer_tx, steering) = mpsc::channel(1);
    RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_: Vec<UserInputQuestion>| {
            let (tx, rx) = oneshot::channel::<Vec<UserInputAnswer>>();
            let _ = tx.send(Vec::new());
            rx
        }),
        steering,
        interrupt: CancellationToken::new(),
        turn: Default::default(),
    }
}

async fn recorded_env(harness: &dyn Harness, dir: &Path) -> String {
    let run = harness.run(request(dir), controls()).await;
    let file = dir.join("env.txt");
    tokio::time::timeout(Duration::from_secs(10), async {
        while !file.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the agent process was spawned");
    drop(run);
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::read_to_string(file).unwrap()
}

#[tokio::test]
async fn codex_child_receives_the_run_env() {
    let dir = tempfile::tempdir().unwrap();
    let harness = CodexHarness::new()
        .with_executable(env_dumper(dir.path()))
        .with_graces(Duration::from_millis(20), Duration::from_millis(100));
    let env = recorded_env(&harness, dir.path()).await;
    assert!(env.contains("CODEX_HOME=/managed/codex-home"), "{env}");
    assert!(env.contains("GH_TOKEN=ghu_test"), "{env}");
}

#[tokio::test]
async fn claude_child_receives_the_run_env() {
    let dir = tempfile::tempdir().unwrap();
    let harness = ClaudeHarness::new()
        .with_executable(env_dumper(dir.path()))
        .with_graces(Duration::from_millis(20), Duration::from_millis(100));
    let env = recorded_env(&harness, dir.path()).await;
    assert!(env.contains("ANTHROPIC_API_KEY=sk-ant-test"), "{env}");
    assert!(env.contains("GH_TOKEN=ghu_test"), "{env}");
}

/// A stand-in that notes each of its runs in `ran`, by its arguments: but not one
/// that asks its version, as [`crate::executable_script`] does of each it makes.
fn records_its_runs(ran: &Path) -> String {
    format!("#!/bin/sh\n[ \"$1\" = --version ] || echo \"$*\" >> '{}'\nexit 0\n", ran.display())
}

/// The runs a stand-in of [`records_its_runs`] noted, once a whole line is
/// there: the shell makes the file before `echo` writes to it.
async fn recorded_runs(ran: &Path) -> String {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match std::fs::read_to_string(ran) {
                Ok(runs) if runs.ends_with('\n') => return runs,
                _ => tokio::time::sleep(Duration::from_millis(20)).await,
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{} was never written: its program was not started", ran.display()))
}

/// A run told its own program (Pill's, for a thread in an Isolated VM) is
/// started by it, never by the installed harness: not where that program is
/// gone either.
#[tokio::test]
async fn a_run_told_its_program_is_never_started_by_the_installed_one() {
    let dir = tempfile::tempdir().unwrap();
    let ran = |name: &str| dir.path().join(format!("{name}-ran"));
    let stub = |name: &str| crate::executable_script(&dir.path().join(name), &records_its_runs(&ran(name)));
    let (installed, own) = (stub("installed"), stub("own"));
    let graces = (Duration::from_millis(20), Duration::from_millis(100));
    let harnesses: [(&str, Box<dyn Harness>); 6] = [
        ("CLAUDE_CODE_EXECUTABLE", Box::new(ClaudeHarness::new().with_executable(installed.clone()).with_graces(graces.0, graces.1))),
        ("CODEX_EXECUTABLE", Box::new(CodexHarness::new().with_executable(installed.clone()).with_graces(graces.0, graces.1))),
        ("OPENCODE_EXECUTABLE", Box::new(OpencodeHarness::new().with_executable(installed.clone()))),
        ("PI_EXECUTABLE", Box::new(PiHarness::new().with_executable(installed.clone()))),
        ("MUSE_EXECUTABLE", Box::new(MuseHarness::new().with_executable(installed.clone()))),
        ("ANTIGRAVITY_ACP_EXECUTABLE", Box::new(AcpHarness::antigravity().with_executable(installed.clone()))),
    ];
    for (var, harness) in &harnesses {
        let told = |program: &Path| {
            let mut request = request(dir.path());
            request.env.insert((*var).to_owned(), program.display().to_string());
            request
        };
        let run = harness.run(told(&own), controls()).await;
        recorded_runs(&ran("own")).await;
        drop(run);
        std::fs::remove_file(ran("own")).unwrap();
        for gone in [dir.path().join("gone"), PathBuf::new()] {
            assert!(harness.run(told(&gone), controls()).await.is_err(), "{var}: {}", gone.display());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        let started = std::fs::read_to_string(ran("installed")).unwrap_or_default();
        assert_eq!(started, "", "{var}: the installed harness was started");
    }
}

/// An Antigravity run through a gateway is on google's CLI, whose program has
/// a variable of its own: the run's word on that is taken, and its word on
/// `agy_acp_server` is not mistaken for it.
#[tokio::test]
async fn an_antigravity_gateway_run_is_started_by_the_cli_its_run_names() {
    let dir = tempfile::tempdir().unwrap();
    let ran = |name: &str| dir.path().join(format!("{name}-ran"));
    let stub = |name: &str| crate::executable_script(&dir.path().join(name), &records_its_runs(&ran(name)));
    let (server, cli) = (stub("server"), stub("cli"));
    let mut request = request(dir.path());
    request.env.extend(
        [
            ("ANTIGRAVITY_ACP_EXECUTABLE", server.display().to_string()),
            (zeron_harness::acp::ANTIGRAVITY_CLI_EXECUTABLE_ENV, cli.display().to_string()),
            (zeron_harness::acp::ANTIGRAVITY_GATEWAY_WIRE, "openai".to_owned()),
            ("AGY_LLM_GATEWAY_URL", "http://127.0.0.1:9".to_owned()),
            ("AGY_LLM_GATEWAY_API_KEY", "stand-in".to_owned()),
            ("GEMINI_HOME", dir.path().join("home/.gemini").display().to_string()),
        ]
        .map(|(name, value)| (name.to_owned(), value)),
    );
    let run = AcpHarness::antigravity().run(request, controls()).await;
    let started = recorded_runs(&ran("cli")).await;
    drop(run);
    assert!(started.starts_with("acp "), "as a run of the CLI is: {started:?}");
    assert!(!ran("server").exists());
}
