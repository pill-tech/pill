//! Claude Code's bare standby ([`zeron_harness::BareStandby`]): a host's
//! system job's process launched ahead of its input, against a fake CLI that
//! notes what it was given and every stdin line it read. Nothing reaches it
//! before the ask (so nothing reaches a model), the ask is its one turn, and
//! the process and its system prompt's file go with the turn, or at once
//! when the standby is dropped unasked.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::{mpsc, oneshot};

use zeron_harness::{CancellationToken, ClaudeHarness, Harness, RunControls};
use zeron_proto::{AgentEvent, DoneStatus, RunRequest, SandboxLevel, UserInputAnswer};

/// A CLI that notes its pid, arguments, system prompt (and the file it was
/// read from) and each stdin line it reads, answers the first user line with
/// one turn, then waits for more input as the real one does. With
/// `ZERON_TEST_STANDBY_EXIT=1` it ends at once, before reading anything.
const FAKE: &str = r#"#!/bin/sh
dir="$ZERON_TEST_STANDBY_DIR"
printf '%s' "$$" > "$dir/pid"
for a in "$@"; do printf '%s\n' "$a"; done > "$dir/args"
prev=''
for a in "$@"; do
  if [ "$prev" = "--system-prompt-file" ]; then printf '%s' "$a" > "$dir/system-file"; cat "$a" > "$dir/system"; fi
  prev=$a
done
printf '%s' "${CLAUDE_CODE_DISABLE_CLAUDE_MDS:-}" > "$dir/bare-env"
[ "$ZERON_TEST_STANDBY_EXIT" = "1" ] && exit 3
: > "$dir/started"
read -r first || { : > "$dir/eof"; exit 0; }
printf '%s\n' "$first" >> "$dir/stdin"
fid=$(printf '%s\n' "$first" | sed 's/.*"uuid":"\([^"]*\)".*/\1/')
printf '%s\n' "{\"type\":\"user\",\"parent_tool_use_id\":null,\"uuid\":\"$fid\",\"isReplay\":true,\"message\":{\"role\":\"user\",\"content\":\"x\"}}"
printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"clean words"}}}'
printf '%s\n' '{"type":"result","subtype":"success","result":"clean words","usage":{"input_tokens":1,"output_tokens":1},"session_id":"sess-standby"}'
while read -r more; do printf '%s\n' "$more" >> "$dir/stdin"; done
: > "$dir/eof"
"#;

struct Rig {
    dir: tempfile::TempDir,
    harness: ClaudeHarness,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("claude");
        std::fs::write(&exe, FAKE).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let harness = ClaudeHarness::new().with_executable(exe);
        Rig { dir, harness }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.at(name)).ok()
    }

    fn request(&self, bare: bool) -> RunRequest {
        let mut env = std::collections::BTreeMap::new();
        env.insert("ZERON_TEST_STANDBY_DIR".to_owned(), self.dir.path().to_string_lossy().into_owned());
        RunRequest {
            mcp: None,
            prompt: String::new(),
            prompt_prefix: None,
            harness: None,
            model: Some("claude-haiku-5-5".into()),
            reasoning: None,
            model_options: serde_json::Map::new(),
            cwd: String::new(),
            sandbox: SandboxLevel::ReadOnly,
            auto_approve: false,
            access: Default::default(),
            plan: false,
            attachments: Vec::new(),
            worktree: None,
            resume: None,
            env,
            bare_system_prompt: bare.then(|| "Clean up the dictated transcript.".to_owned()),
            extra_mcp: Vec::new(),
        }
    }

    async fn wait_for(&self, name: &str) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !self.at(name).exists() {
            assert!(std::time::Instant::now() < deadline, "the fake CLI never wrote {name}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    fn pid(&self) -> i32 {
        self.read("pid").unwrap().trim().parse().unwrap()
    }
}

/// Controls that refuse whatever is asked (a bare run asks nobody).
fn controls() -> (RunControls, CancellationToken) {
    let (_steer_tx, steer_rx) = mpsc::channel(1);
    let token = CancellationToken::new();
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel::<Vec<UserInputAnswer>>();
            drop(tx);
            rx
        }),
        steering: steer_rx,
        interrupt: token.clone(),
        turn: Default::default(),
    };
    (controls, token)
}

async fn gone(pid: i32) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    // SAFETY: signal 0 only probes whether the pid exists.
    while unsafe { libc::kill(pid, 0) } == 0 {
        if std::time::Instant::now() > deadline {
            unsafe { libc::kill(pid, libc::SIGKILL) };
            panic!("the standby's CLI outlived it");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn file_gone(path: &Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while path.exists() {
        assert!(std::time::Instant::now() < deadline, "{} outlived the standby", path.display());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_standby_spends_nothing_until_asked_and_its_process_ends_with_its_one_turn() {
    let rig = Rig::new();
    let standby = rig.harness.open_bare(rig.request(true)).await.expect("opens").expect("a bare job gets a standby");
    rig.wait_for("started").await;
    // Started bare, its system prompt in a file of its own (0600), and the
    // bare run's environment.
    let args = rig.read("args").unwrap();
    let args: Vec<&str> = args.lines().collect();
    for want in ["--print", "--input-format", "stream-json", "--permission-mode", "dontAsk", "--disable-slash-commands", "--no-session-persistence"] {
        assert!(args.contains(&want), "{want} missing from {args:?}");
    }
    let tools = args.iter().position(|a| *a == "--tools").expect("--tools");
    assert_eq!(args[tools + 1], "", "every tool off");
    assert!(!args.iter().any(|a| a.starts_with("--resume") || *a == "--dangerously-skip-permissions" || *a == "--permission-prompt-tool"));
    assert_eq!(rig.read("system").unwrap(), "Clean up the dictated transcript.");
    let system_file = PathBuf::from(rig.read("system-file").unwrap());
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&system_file).unwrap().permissions().mode() & 0o777, 0o600);
    }
    assert_eq!(rig.read("bare-env").unwrap(), "1");
    // Waiting, nothing is written to it: no model request can have been made.
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(standby.is_alive());
    assert_eq!(rig.read("stdin"), None, "nothing written before the ask");
    assert!(!rig.at("eof").exists(), "its stdin held open");
    let pid = rig.pid();

    let (controls, _token) = controls();
    let stream = standby.ask("<transcript>um the words</transcript>".into(), controls).await.expect("asked");
    let events: Vec<AgentEvent> = tokio::time::timeout(Duration::from_secs(10), stream.map(|e| e.expect("event")).collect())
        .await
        .expect("the turn ends");
    assert!(events.contains(&AgentEvent::TextDelta { text: "clean words".into() }), "{events:?}");
    let dones: Vec<_> = events.iter().filter(|e| matches!(e, AgentEvent::Done { .. })).collect();
    assert_eq!(dones.len(), 1, "{events:?}");
    assert!(matches!(dones[0], AgentEvent::Done { status: DoneStatus::Completed, .. }), "{events:?}");
    assert!(matches!(events.last(), Some(AgentEvent::Done { .. })), "the stream ends at its Done: {events:?}");
    // Its one user line, the input as data: and nothing else.
    let stdin = rig.read("stdin").unwrap();
    let lines: Vec<&str> = stdin.lines().collect();
    assert_eq!(lines.len(), 1, "{stdin}");
    let line: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(line["type"], "user");
    assert_eq!(line["message"]["content"], "<transcript>um the words</transcript>");
    // Single use: its process and its system prompt's file go with the turn.
    gone(pid).await;
    file_gone(&system_file).await;
}

#[tokio::test]
async fn a_standby_dropped_unasked_is_ended_with_its_system_prompt_and_never_spoke_to_a_model() {
    let rig = Rig::new();
    let standby = rig.harness.open_bare(rig.request(true)).await.unwrap().unwrap();
    rig.wait_for("started").await;
    let pid = rig.pid();
    let system_file = PathBuf::from(rig.read("system-file").unwrap());
    assert!(system_file.exists());
    drop(standby);
    gone(pid).await;
    file_gone(&system_file).await;
    assert_eq!(rig.read("stdin"), None, "cancelled before the ask: not one line, not one token");
}

#[tokio::test]
async fn a_standby_whose_process_ended_on_its_own_is_dead_and_refuses_its_ask() {
    let rig = Rig::new();
    let mut request = rig.request(true);
    request.env.insert("ZERON_TEST_STANDBY_EXIT".into(), "1".into());
    let standby = rig.harness.open_bare(request).await.unwrap().unwrap();
    rig.wait_for("pid").await;
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    while standby.is_alive() {
        assert!(std::time::Instant::now() < deadline, "a standby whose CLI exited still says it is alive");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (controls, _token) = controls();
    assert!(standby.ask("words".into(), controls).await.is_err(), "the host runs it cold instead");
    assert_eq!(rig.read("stdin"), None);
}

#[tokio::test]
async fn only_a_bare_system_job_gets_a_standby() {
    let rig = Rig::new();
    assert!(rig.harness.open_bare(rig.request(false)).await.unwrap().is_none());
    // Nothing was started for it.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!rig.at("pid").exists());
}

#[tokio::test]
async fn each_standby_is_its_own_process_and_system_prompt() {
    let one = Rig::new();
    let two = Rig::new();
    let mut other = two.request(true);
    other.bare_system_prompt = Some("Another compartment's vocabulary.".into());
    let a = one.harness.open_bare(one.request(true)).await.unwrap().unwrap();
    let b = two.harness.open_bare(other).await.unwrap().unwrap();
    one.wait_for("started").await;
    two.wait_for("started").await;
    assert_ne!(one.pid(), two.pid());
    assert_ne!(one.read("system-file"), two.read("system-file"));
    assert_eq!(two.read("system").unwrap(), "Another compartment's vocabulary.");
    let (controls, _token) = controls();
    let events: Vec<_> = a.ask("first".into(), controls).await.unwrap().collect().await;
    assert!(events.iter().any(|e| matches!(e, Ok(AgentEvent::Done { .. }))));
    // The other never heard the first's input.
    assert_eq!(two.read("stdin"), None);
    drop(b);
    gone(two.pid()).await;
}
