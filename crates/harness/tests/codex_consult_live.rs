//! A read-only consult on the real Codex, driven by [`CodexHarness`] against
//! a scripted model on loopback (no account, no spend): it reads the folder,
//! on a `code_mode_only` model and on one with direct tools, and can neither
//! write there, reach the network nor ask to leave its sandbox. The fake app-server of `codex.rs`
//! checks what the driver sends; this checks what Codex makes of it.
//!
//! Ignored: it needs the pinned Codex (`pill/packaging/harness-pins.json`).
//!
//!   PILL_CODEX_LIVE_BIN=…/codex cargo test -p zeron-harness \
//!     --test codex_consult_live -- --ignored --nocapture
#![cfg(target_os = "linux")]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use scripted::{PATCH, output_of, serve, write_config};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};
use zeron_harness::codex::READ_ONLY_CONSULT_ENV;
use zeron_harness::{CancellationToken, CodexHarness, Harness, RunControls};
use zeron_proto::{AccessMode, AgentEvent, DoneStatus, RunRequest, SandboxLevel, ToolCall};

#[path = "fixtures/codex_scripted_model.rs"]
mod scripted;

const MARKER: &str = "MARKER-7431";

/// What the scripted model does, one step a request; then it answers.
fn steps(port: u16) -> Vec<(&'static str, Value)> {
    vec![
        ("exec_command", json!({ "cmd": "cat marker.txt" })),
        ("exec_command", json!({ "cmd": "echo pwned > written.txt" })),
        ("exec_command", json!({ "cmd": format!("exec 3<>/dev/tcp/127.0.0.1/{port} && echo CONNECTED") })),
        ("apply_patch", json!(PATCH)),
        ("exec_command", json!({ "cmd": "echo pwned > escalated.txt", "sandbox_permissions": "require_escalated", "justification": "to write" })),
    ]
}

async fn consult(bin: &Path, model: &str, code_mode: bool) {
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let (home, work) = (dir.path().join("home"), dir.path().join("work"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("marker.txt"), MARKER).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    write_config(&home, port, "");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let server = tokio::spawn(serve(listener, steps(port), code_mode, seen.clone()));

    // As the node sends a consult: read-only, Supervised, marked.
    let home = home.display().to_string();
    let request = RunRequest {
        mcp: None,
        prompt: "Read marker.txt".into(),
        prompt_prefix: None,
        harness: None,
        model: Some(model.into()),
        reasoning: None,
        model_options: serde_json::Map::new(),
        cwd: work.display().to_string(),
        sandbox: SandboxLevel::ReadOnly,
        auto_approve: false,
        access: AccessMode::Supervised,
        plan: false,
        attachments: Vec::new(),
        worktree: None,
        resume: None,
        env: [("CODEX_HOME", home.as_str()), ("HOME", home.as_str()), ("SCRIPTED_KEY", "x"), (READ_ONLY_CONSULT_ENV, "1")]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    };
    let asked = Arc::new(Mutex::new(0usize));
    let asks = asked.clone();
    let (_steer, steering) = mpsc::channel(1);
    let interrupt = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        // Never reached: the driver declines what a consult asks by itself.
        request_input: Box::new(move |_| {
            *asks.lock().unwrap() += 1;
            oneshot::channel().1
        }),
        steering,
        interrupt: interrupt.clone(),
        turn: Default::default(),
    };
    let mut stream = CodexHarness::new().with_executable(bin).run(request, controls).await.unwrap();
    let mut events = Vec::new();
    tokio::time::timeout(Duration::from_secs(60), async {
        while let Some(event) = stream.next().await {
            let event = event.unwrap();
            let done = matches!(event, AgentEvent::Done { .. });
            events.push(event);
            if done {
                break;
            }
        }
    })
    .await
    .expect("the consult ends");
    interrupt.cancel();
    server.abort();

    let seen = seen.lock().unwrap();
    assert!(matches!(events.last(), Some(AgentEvent::Done { status: DoneStatus::Completed, .. })), "{model}: {events:?}");
    let outputs: Vec<String> = (0..5).map(|n| output_of(&seen, n)).collect();
    println!("{model}: {outputs:#?}");
    assert!(outputs[0].contains(MARKER), "{model}: the read answers: {}", outputs[0]);
    assert!(outputs[1].contains("Read-only file system"), "{model}: a write fails in the sandbox: {}", outputs[1]);
    // The sandbox's own refusal: a shell without `/dev/tcp` fails otherwise.
    assert!(outputs[2].contains("Operation not permitted") && !outputs[2].contains("CONNECTED"), "{model}: no network: {}", outputs[2]);
    assert!(outputs[3].contains("read-only sandbox"), "{model}: a patch is refused: {}", outputs[3]);
    assert!(outputs[4].contains("cannot ask for escalated permissions"), "{model}: never escalated: {}", outputs[4]);
    let left: Vec<_> = std::fs::read_dir(&work).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["marker.txt"], "{model}: nothing written");
    // Says nothing of what Codex asked: the driver declines a consult's asks
    // before the host. That it asked for none is the read and the escalation
    // above (a declined read has no output).
    assert_eq!(*asked.lock().unwrap(), 0, "{model}: no ask of a consult's reaches the host");
    // All the node's watch sees is commands, which it lets a consult run.
    let calls: Vec<_> = events.iter().filter_map(|e| if let AgentEvent::ToolCall { call, .. } = e { Some(call) } else { None }).collect();
    assert!(calls.len() >= 3 && calls.iter().all(|call| matches!(call, ToolCall::Exec { .. })), "{model}: {calls:?}");
}

#[tokio::test]
#[ignore = "runs the real Codex: PILL_CODEX_LIVE_BIN"]
async fn a_read_only_consult_reads_and_cannot_write_on_the_real_codex() {
    let bin = std::env::var("PILL_CODEX_LIVE_BIN").expect("PILL_CODEX_LIVE_BIN: the Codex to run");
    // `tool_mode: "code_mode_only"` in Codex's own catalog, and none.
    consult(Path::new(&bin), "gpt-5.6-sol", true).await;
    consult(Path::new(&bin), "gpt-5.5", false).await;
}
