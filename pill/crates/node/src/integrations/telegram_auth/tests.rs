//! The node's own Telegram sign-in, whole: the driver the node ships, run by
//! a stand-in for the install's Python on a stand-in Telethon
//! (`fake_telethon.py`), its events read, its prompts answered, its session
//! sealed, and a profile's server run on what was kept.

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pill_proto::integrations_exec::{IntegrationOp, IntegrationResult, IntegrationRunSpec, McpProbe, McpProbeTool, OwnerStep, OwnerStepParsed, OwnerStepPromptKind, OwnerStepSessionState, SecretString, TelegramAuthMode, TelegramAuthRun, TELEGRAM_API_HASH_ENV, TELEGRAM_API_ID_ENV, TELEGRAM_NO_DEFAULT_APP, TELEGRAM_SESSION_STRING_ENV};
use serde_json::{json, Value};

use super::super::local_import::note_wipe;
use super::super::{in_line, owner_step, read_secrets, Clipboard, Runner};
use super::{session_ok, App, PROFILE_REMOVED, SIGNED_OUT};

/// The member's own app, which only a pasted session string runs on.
const OWN_ID: &str = "12345";
const OWN_HASH: &str = "0123456789abcdef0123456789abcdef";
/// This node's own app, in a test ([`super::app_for`]).
const NODE_HASH: &str = "fedcba9876543210fedcba9876543210";
const PASSWORD: &str = "correct horse battery";
const PHONE: &str = "+1 (555) 555-0100";
const CODE: &str = "48151";
/// `fake_telethon.py`'s session.
const SESSION_START: &str = "1AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8g";

struct Bed {
    dir: PathBuf,
    runner: Runner,
}

impl Drop for Bed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn program(file: &Path, script: &str) {
    crate::test_files::write_executable(file, script);
}

impl Bed {
    /// A node with telegram-mcp installed as uv installs it, its Python a
    /// stand-in that runs the driver on `scenario`.
    fn new(name: &str, scenario: &Value) -> Bed {
        let dir = std::env::temp_dir().join(format!("pill-tg-{name}-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let dir = std::fs::canonicalize(dir).unwrap();
        let runner = Runner { data: dir.join("data"), path: std::ffi::OsString::from("/usr/bin:/bin:/usr/local/bin"), clipboard: Clipboard::Unavailable, mcp: None };
        let tool = runner.install_dir("dev.pill.telegram", "3.5.33").unwrap().join("tools/telegram-mcp");
        std::fs::create_dir_all(tool.join("bin")).unwrap();
        std::fs::write(tool.join("pyvenv.cfg"), "version_info = 3.12.3\n").unwrap();
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/integrations/telegram_auth/fake_telethon.py");
        let out = dir.display();
        program(
            &tool.join("bin/python"),
            &format!("#!/bin/sh\nenv > '{out}/env'\nprintf '%s\\n' \"$@\" > '{out}/args'\necho $$ > '{out}/pid'\nFAKE_TELEGRAM='{scenario}' FAKE_TELEGRAM_LOG='{out}/log' exec python3 \"$1\" \"$2\" \"$3\" '{}' \"$4\"\n", fake.display()),
        );
        // The server: `env` prints what it was given (the hash's first four
        // too, which name it and are no secret); else it answers MCP as
        // telegram-mcp does, `get_me` a user while it has a session.
        program(
            &tool.join("bin/telegram-mcp"),
            r#"#!/bin/sh
if [ "$1" = env ]; then echo "id=$TELEGRAM_API_ID hash=$TELEGRAM_API_HASH ($(printf %.4s "$TELEGRAM_API_HASH")) session=$TELEGRAM_SESSION_STRING"; exit 0; fi
while read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"t","version":"1"}}}' ;;
    *'"tools/list"'*) echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"get_me","inputSchema":{"type":"object"},"annotations":{"readOnlyHint":true}}]}}' ;;
    *'"tools/call"'*) if [ -n "$TELEGRAM_API_ID" ] && [ -n "$TELEGRAM_API_HASH" ] && [ -n "$TELEGRAM_SESSION_STRING" ]; then type=user; else type=none; fi
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"{\\"type\\": \\"%s\\"}"}]}}\n' "$id" "$type" ;;
  esac
done
"#,
        );
        std::fs::create_dir_all(runner.bin()).unwrap();
        std::os::unix::fs::symlink(tool.join("bin/telegram-mcp"), runner.bin().join("telegram-mcp")).unwrap();
        Bed { dir, runner }
    }

    fn file(&self, profile: &str) -> PathBuf {
        self.runner.secrets_file("telegram", profile).unwrap()
    }

    fn kept(&self, profile: &str) -> BTreeMap<String, String> {
        read_secrets(&self.file(profile)).unwrap()
    }

    fn keep(&self, profile: &str, name: &str, value: &str) {
        let mut kept = self.kept(profile);
        kept.insert(name.into(), value.into());
        self.runner.write_secrets(&self.file(profile), &kept).unwrap();
    }

    fn said(&self, what: &str) -> String {
        std::fs::read_to_string(self.dir.join(what)).unwrap_or_default()
    }

    async fn try_start(&self, run: &IntegrationRunSpec) -> Result<String, String> {
        let id = format!("ostep_{}", uuid::Uuid::new_v4().simple());
        match self.runner.answer(IntegrationOp::OwnerStepStart { session_id: id.clone(), run: run.clone(), step: OwnerStep::Login, timeout_ms: 60_000, stdin_pipe: false }).await {
            IntegrationResult::OwnerStepStarted { session_id } => {
                assert_eq!(session_id, id);
                Ok(id)
            }
            IntegrationResult::Refused { reason } => Err(reason),
            other => panic!("{other:?}"),
        }
    }

    async fn start(&self, run: &IntegrationRunSpec) -> Live<'_> {
        Live { bed: self, id: self.try_start(run).await.unwrap(), seq: 0, heard: String::new() }
    }

    async fn env_of(&self, run: &IntegrationRunSpec) -> Result<String, String> {
        match self.runner.answer(IntegrationOp::Exec { run: IntegrationRunSpec { argv: vec!["env".into()], ..run.clone() }, timeout_ms: 20_000, max_output_bytes: 64 * 1024, stdin: None, raw_stdout: false, ephemeral_secrets: Default::default(), input_files: Vec::new(), input_spool: None }).await {
            IntegrationResult::Ran(out) => Ok(out.stdout),
            IntegrationResult::Refused { reason } => Err(reason),
            other => panic!("{other:?}"),
        }
    }

    async fn get_me(&self, run: &IntegrationRunSpec) -> Result<(), String> {
        let mcp = Some(McpProbe { tool: Some(McpProbeTool { name: "get_me".into(), arguments: Default::default() }) });
        match self.runner.answer(IntegrationOp::Probe { run: run.clone(), timeout_ms: 20_000, cleanup_args: Vec::new(), http: None, mcp, expect_json: [("type".to_owned(), json!("user"))].into() }).await {
            IntegrationResult::Probed { ok: true, .. } => Ok(()),
            IntegrationResult::Probed { reason, .. } => Err(reason.unwrap_or_default()),
            other => panic!("{other:?}"),
        }
    }
}

/// What the server prints of what it was given, on the node's own app.
const ON_THE_NODES_APP: &str = "id=7654321 hash=[REDACTED] (fedc) session=[REDACTED]\n";

/// A profile that signs in by `mode`, as the hub plans it: no app named.
fn run(profile: &str, mode: TelegramAuthMode) -> IntegrationRunSpec {
    IntegrationRunSpec {
        integration_id: "telegram".into(),
        profile: profile.into(),
        program: "telegram-mcp".into(),
        secret_envs: vec![TELEGRAM_SESSION_STRING_ENV.into()],
        required_secret_envs: vec![TELEGRAM_SESSION_STRING_ENV.into()],
        telegram_auth: Some(TelegramAuthRun { mode }),
        ..IntegrationRunSpec::default()
    }
}

/// A live sign-in as its screen reads it, everything it was ever told kept.
struct Live<'a> {
    bed: &'a Bed,
    id: String,
    seq: u64,
    heard: String,
}

impl Live<'_> {
    async fn poll(&mut self) -> (OwnerStepSessionState, OwnerStepParsed, Option<String>) {
        let answer = self.bed.runner.answer(IntegrationOp::OwnerStepPoll { session_id: self.id.clone(), after_seq: self.seq, wait_ms: 2_000 }).await;
        self.heard.push_str(&format!("{}{answer:?}", serde_json::to_string(&answer).unwrap()));
        match answer {
            IntegrationResult::OwnerStepEvents { state, seq, chunks, parsed, error, .. } => {
                assert!(chunks.is_empty(), "nothing the driver prints is a screen's: {chunks:?}");
                self.seq = seq;
                (state, parsed, error)
            }
            other => panic!("{other:?}"),
        }
    }

    async fn until(&mut self, what: &str, is: impl Fn(&OwnerStepParsed) -> bool) -> OwnerStepParsed {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            assert!(tokio::time::Instant::now() < deadline, "never came: {what}");
            let (state, parsed, error) = self.poll().await;
            if is(&parsed) {
                return parsed;
            }
            assert_eq!(state, OwnerStepSessionState::Running, "{what}: {error:?}");
        }
    }

    async fn asked(&mut self, kind: OwnerStepPromptKind, seq: u64) -> pill_proto::integrations_exec::OwnerStepPrompt {
        let parsed = self.until(kind.as_str(), |parsed| parsed.prompt.as_ref().is_some_and(|prompt| prompt.kind == kind && prompt.seq == seq)).await;
        assert_eq!(parsed.qr_data, None, "a prompt takes the QR's place");
        parsed.prompt.unwrap()
    }

    async fn answer(&mut self, kind: OwnerStepPromptKind, value: &str) -> Result<(), String> {
        let answer = self.bed.runner.answer(IntegrationOp::OwnerStepInput { session_id: self.id.clone(), kind, value: SecretString::new(value) }).await;
        self.heard.push_str(&format!("{}{answer:?}", serde_json::to_string(&answer).unwrap()));
        match answer {
            IntegrationResult::OwnerStepInputAccepted { session_id } => {
                assert_eq!(session_id, self.id);
                Ok(())
            }
            IntegrationResult::Refused { reason } => Err(reason),
            other => panic!("{other:?}"),
        }
    }

    async fn end(&mut self) -> (OwnerStepSessionState, String) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        loop {
            assert!(tokio::time::Instant::now() < deadline, "never ended");
            let (state, _, error) = self.poll().await;
            if state.is_terminal() {
                return (state, error.unwrap_or_default());
            }
        }
    }

    /// Signed in: the session sealed on this machine alone, and nothing
    /// secret anywhere else.
    async fn done(&mut self, profile: &str) {
        assert_eq!(self.end().await, (OwnerStepSessionState::Done, String::new()));
        let kept = self.bed.kept(profile);
        assert!(session_ok(&kept[TELEGRAM_SESSION_STRING_ENV]) && kept[TELEGRAM_SESSION_STRING_ENV].starts_with(SESSION_START), "sealed");
        assert_eq!(std::fs::metadata(self.bed.file(profile)).unwrap().permissions().mode() & 0o777, 0o600);
        self.leaks_nothing();
    }

    fn leaks_nothing(&self) {
        let secrets = [OWN_HASH, NODE_HASH, PASSWORD, PHONE, CODE, SESSION_START];
        for (place, text) in [("a screen's answers", &self.heard), ("the driver's arguments", &self.bed.said("args")), ("the driver's environment", &self.bed.said("env"))] {
            for secret in secrets {
                assert!(!text.contains(secret), "{place} hold {secret}");
            }
        }
        // On disk: the profile's sealed file, and nothing else, holds any
        // (the stand-in install, which holds the scenario, aside).
        let mut folders = vec![self.bed.runner.data.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                let kind = entry.file_type().unwrap();
                if kind.is_dir() {
                    if !path.ends_with("integrations/installs") {
                        folders.push(path);
                    }
                } else if kind.is_file() && !path.starts_with(self.bed.runner.data.join("integrations/secrets")) {
                    assert!(!matches!(path.extension().and_then(|e| e.to_str()), Some("session" | "env" | "pyc")), "{}", path.display());
                    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
                    assert!(secrets.iter().all(|secret| !text.contains(secret)), "{} holds a secret", path.display());
                }
            }
        }
        assert_eq!(std::fs::read_dir(self.bed.runner.data.join("integrations/runs")).unwrap().count(), 0, "its folder is gone");
    }
}

fn alive(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_qr_refreshes_then_signs_in_on_the_nodes_own_app() {
    let bed = Bed::new("qr", &json!({ "qr": ["timeout", "timeout", "scan"], "noise": true }));
    let run = run("with-app", TelegramAuthMode::Qr);
    assert_eq!(bed.get_me(&run).await, Err(SIGNED_OUT.into()));
    let mut live = bed.start(&run).await;
    live.done("with-app").await;
    // Three QRs, each its own address: the last said is the third's.
    assert!(live.heard.contains("\"qr_seq\":3"), "{}", live.heard);
    let kept = bed.kept("with-app");
    assert_eq!(kept.keys().collect::<Vec<_>>(), [TELEGRAM_SESSION_STRING_ENV], "the node's app is never kept with a profile");
    // The server runs on the app and the session, and says neither back.
    assert_eq!(bed.get_me(&run).await, Ok(()));
    assert_eq!(bed.env_of(&run).await.unwrap(), ON_THE_NODES_APP);
    let args = bed.said("args");
    assert!(args.starts_with("-I\n-B\n-u\n") && args.lines().count() == 4, "{args}");
    let env = bed.said("env");
    for said in ["PYTHON_DOTENV_DISABLED=1", "PYTHONDONTWRITEBYTECODE=1", "PYTHONUNBUFFERED=1"] {
        assert!(env.lines().any(|line| line == said), "{env}");
    }
    assert!(!env.contains("TELEGRAM_"), "{env}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_qr_then_the_cloud_password_asked_again_when_wrong() {
    let bed = Bed::new("password", &json!({ "qr": ["password"], "password": PASSWORD, "hint": "my \u{202e}dog" }));
    let run = run("with-app", TelegramAuthMode::Qr);
    let mut live = bed.start(&run).await;
    let prompt = live.asked(OwnerStepPromptKind::Password, 1).await;
    assert_eq!((prompt.hint.as_deref(), prompt.error), (Some("my dog"), None));
    // Only what it asks for, whole, and once.
    assert!(live.answer(OwnerStepPromptKind::Code, CODE).await.unwrap_err().contains("not asking for that"));
    assert!(live.answer(OwnerStepPromptKind::Password, "two\nlines").await.unwrap_err().contains("one line"));
    live.answer(OwnerStepPromptKind::Password, "a wrong one").await.unwrap();
    let prompt = live.asked(OwnerStepPromptKind::Password, 2).await;
    assert!(prompt.error.unwrap().contains("not right"));
    live.answer(OwnerStepPromptKind::Password, PASSWORD).await.unwrap();
    assert!(live.answer(OwnerStepPromptKind::Password, PASSWORD).await.is_err(), "one answer a prompt");
    live.done("with-app").await;
    assert!(!live.heard.contains("a wrong one"));
    assert_eq!(bed.get_me(&run).await, Ok(()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_number_a_code_and_the_cloud_password() {
    let bed = Bed::new("phone", &json!({ "phone": "15555550100", "code": CODE, "password": PASSWORD, "delivery": "SentCodeTypeSms" }));
    let run = run("with-app-phone", TelegramAuthMode::Phone);
    let mut live = bed.start(&run).await;
    live.asked(OwnerStepPromptKind::Phone, 1).await;
    live.answer(OwnerStepPromptKind::Phone, "+15555550199").await.unwrap();
    assert!(live.asked(OwnerStepPromptKind::Phone, 2).await.error.unwrap().contains("country code"));
    live.answer(OwnerStepPromptKind::Phone, PHONE).await.unwrap();
    assert_eq!(live.asked(OwnerStepPromptKind::Code, 3).await.delivery.as_deref(), Some("Sent by SMS."));
    live.answer(OwnerStepPromptKind::Code, "00000").await.unwrap();
    assert!(live.asked(OwnerStepPromptKind::Code, 4).await.error.is_some());
    live.answer(OwnerStepPromptKind::Code, CODE).await.unwrap();
    live.asked(OwnerStepPromptKind::Password, 5).await;
    live.answer(OwnerStepPromptKind::Password, PASSWORD).await.unwrap();
    live.done("with-app-phone").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_telegram_refuses_ends_it_in_words_and_keeps_nothing() {
    let bed = Bed::new("flood", &json!({ "phone": "15555550100", "code": CODE, "raise": { "send": ["FloodWaitError", 290] } }));
    let run = run("with-app", TelegramAuthMode::Phone);
    let mut live = bed.start(&run).await;
    live.asked(OwnerStepPromptKind::Phone, 1).await;
    live.answer(OwnerStepPromptKind::Phone, PHONE).await.unwrap();
    assert_eq!(live.end().await, (OwnerStepSessionState::Failed, "Telegram asks you to wait 5 minutes before trying again.".into()));
    assert!(bed.kept("with-app").is_empty());
    live.leaks_nothing();
    assert!(live.answer(OwnerStepPromptKind::Phone, PHONE).await.unwrap_err().contains("start it again"));

    let bed = Bed::new("expired", &json!({ "qr": ["timeout"] }));
    let mut live = bed.start(&self::run("with-app", TelegramAuthMode::Qr)).await;
    assert_eq!(live.end().await.0, OwnerStepSessionState::Expired);
    assert!(bed.kept("with-app").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn called_off_it_ends_its_whole_group_and_keeps_nothing() {
    let bed = Bed::new("cancel", &json!({ "qr": ["hold"] }));
    let mut live = bed.start(&run("with-app", TelegramAuthMode::Qr)).await;
    let shown = live.until("a QR", |parsed| parsed.qr_data.is_some()).await;
    assert!(pill_proto::integrations_exec::telegram_login_url(shown.qr_data.as_deref().unwrap()));
    assert!(shown.expires_in_secs.is_some_and(|secs| (20..=30).contains(&secs)));
    let pid: i32 = bed.said("pid").trim().parse().unwrap();
    assert!(alive(pid));
    match bed.runner.answer(IntegrationOp::OwnerStepCancel { session_id: live.id.clone() }).await {
        IntegrationResult::OwnerStepCancelled { cancelled, .. } => assert!(cancelled),
        other => panic!("{other:?}"),
    }
    assert!(!alive(pid), "the driver is ended and reaped before the cancel answers");
    assert!(bed.kept("with-app").is_empty());
    live.leaks_nothing();
}

/// Its profile removed: ended as such, whether the removal's call-off or its
/// count alone reaches it, and nothing kept for a profile that is gone. One
/// whose turn to start comes after the removal never starts.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_removed_profiles_sign_in_ends_and_keeps_nothing() {
    let bed = Bed::new("removed", &json!({ "qr": ["hold"] }));
    let mut live = bed.start(&run("with-app", TelegramAuthMode::Qr)).await;
    live.until("a QR", |parsed| parsed.qr_data.is_some()).await;
    let wiped = bed.runner.answer(IntegrationOp::ProfileWipe { integration_id: "telegram".into(), profile: "with-app".into() }).await;
    assert!(matches!(wiped, IntegrationResult::ProfileWiped { .. }), "{wiped:?}");
    assert_eq!(live.end().await, (OwnerStepSessionState::Cancelled, PROFILE_REMOVED.into()));
    assert!(!bed.file("with-app").exists());

    let bed = Bed::new("removed-late", &json!({ "qr": ["password"], "password": PASSWORD }));
    let mut live = bed.start(&run("with-app", TelegramAuthMode::Qr)).await;
    live.asked(OwnerStepPromptKind::Password, 1).await;
    note_wipe(&bed.runner, "telegram", "with-app");
    live.answer(OwnerStepPromptKind::Password, PASSWORD).await.unwrap();
    assert_eq!(live.end().await, (OwnerStepSessionState::Cancelled, PROFILE_REMOVED.into()));
    assert!(!bed.file("with-app").exists());

    let lock = bed.runner.profile_lock("telegram", "with-app");
    let turn = lock.clone().lock_owned().await;
    let held = std::sync::Arc::strong_count(&lock);
    let run = run("with-app", TelegramAuthMode::Qr);
    let (refused, ()) = tokio::join!(bed.try_start(&run), async {
        in_line(&lock, held).await;
        note_wipe(&bed.runner, "telegram", "with-app");
        drop(turn);
    });
    assert_eq!(refused.unwrap_err(), PROFILE_REMOVED);
}

/// The driver's file is tried again before a sign-in is refused for it, off
/// Tokio: another first run may have it open (Windows).
#[tokio::test]
async fn a_driver_that_cannot_be_written_is_tried_again_off_tokio() {
    let bed = Bed::new("retry", &json!({}));
    std::fs::create_dir_all(bed.runner.data.join(super::super::DIR).join(super::super::uber_guard::RUNTIME).join(super::driver_name())).unwrap();
    let refused = super::super::uber_guard::retried_off_tokio(bed.try_start(&run("with-app", TelegramAuthMode::Qr))).await.unwrap_err();
    assert!(refused.starts_with("Telegram's sign-in could not be written"), "{refused}");
}

/// However the driver ends, its group is signalled before its leader is
/// reaped and never after: what it left behind goes with it, and the guard
/// holds no id the system may have given to another group by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn its_group_ends_while_its_id_is_its_own_and_is_never_signalled_after() {
    // (the driver, how long it is given): ended by itself with a helper left
    // behind; ended by itself while waited for; not ended in time.
    for (script, wait) in [("sleep 300 & echo $! > left; exit 0", 0), ("sleep 300 & echo $! > left; sleep 0.3; exit 0", 5_000), ("sleep 300 & echo $! > left; sleep 300", 100)] {
        let dir = std::env::temp_dir().join(format!("pill-tg-group-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut command = tokio::process::Command::new("sh");
        command.args(["-c", script]).current_dir(&dir).process_group(0).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut child = crate::process::with_spawn_lock(|| command.spawn()).unwrap();
        let leader = child.id().unwrap();
        let mut group = crate::connections::Ends::new(Some(leader));
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        let left = loop {
            assert!(std::time::Instant::now() < deadline, "{script}: never started");
            match std::fs::read_to_string(dir.join("left")).ok().and_then(|pid| pid.trim().parse::<i32>().ok()) {
                Some(pid) => break pid,
                None => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        };
        if wait == 0 {
            while !super::super::leader_ended(i32::try_from(leader).unwrap()) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        }
        super::finish_group(&mut child, &mut group, Duration::from_millis(wait)).await;
        assert_eq!(child.id(), None, "{script}: reaped");
        assert_eq!(group.pid(), None, "{script}: the guard signals nothing more");
        while running(left) {
            assert!(std::time::Instant::now() < deadline, "{script}: what it left still runs");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Whether `pid` runs: one ended that nothing has reaped (its parent gone,
/// in a container whose first process reaps none) does not.
fn running(pid: i32) -> bool {
    let ended = std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| stat.rsplit(") ").next().is_some_and(|rest| rest.starts_with('Z')));
    alive(pid) && !ended
}

/// The driver is trusted for nothing: whatever it says that is not one of
/// its events, whole, ends the sign-in, and is never quoted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_driver_that_says_anything_else_is_ended() {
    let long = "x".repeat(40_000);
    // Over the bound, though it is whole, ends in a line end and would read.
    let padded = format!("{{\"event\":\"error\",\"message\":\"SECRET-LINE\"{}}}\\n", " ".repeat(super::LINE_MOST));
    for (said, words) in [
        ("SECRET-LINE\\n", "may not"),
        ("{\"event\":\"SECRET-LINE\"}\\n", "may not"),
        ("{\"event\":\"qr\",\"url\":\"https://evil.example.com/SECRET-LINE\",\"expires_in\":30}\\n", "not Telegram"),
        ("{\"event\":\"session\",\"session_string\":\"SECRET-LINE\"}\\n", "no session"),
        (long.as_str(), "may not"),
        (padded.as_str(), "may not"),
        ("{\"event\":\"error\",\"message\":\" \\\\u001b[1m\\\\u202e \"}\\n", "stopped before"),
        ("", "stopped before"),
    ] {
        let bed = Bed::new("odd", &json!({}));
        let python = bed.runner.install_dir("dev.pill.telegram", "3.5.33").unwrap().join("tools/telegram-mcp/bin/python");
        program(&python, &format!("#!/bin/sh\nread -r asked\nprintf '{said}'\necho SECRET-LINE >&2\n"));
        let mut live = bed.start(&run("with-app", TelegramAuthMode::Qr)).await;
        let (state, error) = live.end().await;
        assert_eq!(state, OwnerStepSessionState::Failed, "{error}");
        assert!(error.contains(words), "{words}: {error}");
        assert!(!live.heard.contains("SECRET-LINE"));
        assert!(bed.kept("with-app").is_empty());
    }
}

/// Why the driver says it ended reaches a screen as one plain line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn why_it_ended_is_said_in_one_plain_line() {
    let bed = Bed::new("words", &json!({}));
    let python = bed.runner.install_dir("dev.pill.telegram", "3.5.33").unwrap().join("tools/telegram-mcp/bin/python");
    let said = bed.dir.join("said");
    std::fs::write(&said, format!("{}\n", json!({ "event": "error", "message": "\u{1b}[31mTelegram\u{202e} said\r\nno\u{0}.\u{1b}[0m" }))).unwrap();
    program(&python, &format!("#!/bin/sh\nread -r asked\ncat '{}'\n", said.display()));
    let mut live = bed.start(&run("with-app", TelegramAuthMode::Qr)).await;
    let (state, error) = live.end().await;
    assert_eq!(state, OwnerStepSessionState::Failed);
    assert!(error.starts_with("Telegram said") && error.contains("no") && !error.contains(|c: char| c.is_control() || c == '\u{202e}'), "{error:?}");
}

/// The node's app is the only one: what a profile was left with of another
/// (a pasted session's API ID and hash) is neither used nor in the way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_a_profile_keeps_is_never_what_it_signs_in_or_runs_on() {
    let bed = Bed::new("stray", &json!({ "qr": ["scan"] }));
    let mut run = run("with-app", TelegramAuthMode::Qr);
    run.profile_env.insert(TELEGRAM_API_ID_ENV.into(), OWN_ID.into());
    run.secret_envs.push(TELEGRAM_API_HASH_ENV.into());
    bed.keep("with-app", TELEGRAM_API_HASH_ENV, OWN_HASH);
    bed.start(&run).await.done("with-app").await;
    assert_eq!(bed.env_of(&run).await.unwrap(), ON_THE_NODES_APP);
    assert_eq!(bed.get_me(&run).await, Ok(()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_with_no_app_starts_nothing_and_runs_nothing() {
    let bed = Bed::new("apps", &json!({ "qr": ["scan"] }));
    let nodes = run("with-app", TelegramAuthMode::Qr);
    // It says how to go on, whether or not a session, or an app of the
    // member's, is kept from before.
    let mut none = run("no-app", TelegramAuthMode::Qr);
    assert_eq!(bed.try_start(&none).await, Err(TELEGRAM_NO_DEFAULT_APP.into()));
    none.profile_env.insert(TELEGRAM_API_ID_ENV.into(), OWN_ID.into());
    bed.keep("no-app", TELEGRAM_API_HASH_ENV, OWN_HASH);
    bed.keep("no-app", TELEGRAM_SESSION_STRING_ENV, &format!("1{}", "A".repeat(200)));
    assert_eq!(bed.try_start(&none).await, Err(TELEGRAM_NO_DEFAULT_APP.into()));
    assert_eq!(bed.env_of(&none).await, Err(TELEGRAM_NO_DEFAULT_APP.into()));
    assert_eq!(bed.get_me(&none).await, Err(TELEGRAM_NO_DEFAULT_APP.into()));
    // Another integration never gets this node's app, nor a sign-in.
    for other in [IntegrationRunSpec { integration_id: "github".into(), ..nodes.clone() }, IntegrationRunSpec { program: "sh2".into(), ..nodes.clone() }, IntegrationRunSpec { package_dir: Some("/tmp/x".into()), ..nodes.clone() }] {
        assert!(bed.try_start(&other).await.unwrap_err().contains("only Pill's own"), "{other:?}");
        assert!(super::lent_app(&other).is_err() && super::ready(&other, &BTreeMap::new()).is_err());
    }
    assert_eq!(bed.said("args"), "", "no driver ran");
    // Never as the one-shot step, whose screen could show no QR in time.
    let once = bed.runner.answer(IntegrationOp::OwnerStep { run: nodes, step: OwnerStep::Login, timeout_ms: 1_000, code: None }).await;
    assert!(matches!(once, IntegrationResult::Refused { reason } if reason.contains("live session")));
}

/// A profile from before (`auth.legacy_provider`): its pasted session string
/// and its own app, with nothing of this sign-in in its run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_profile_that_pasted_its_session_runs_as_it_did() {
    let bed = Bed::new("legacy", &json!({}));
    let secrets = vec![TELEGRAM_API_HASH_ENV.to_owned(), TELEGRAM_SESSION_STRING_ENV.to_owned()];
    let legacy = IntegrationRunSpec { telegram_auth: None, profile_env: [(TELEGRAM_API_ID_ENV.to_owned(), OWN_ID.to_owned())].into(), secret_envs: secrets.clone(), required_secret_envs: secrets, ..run("with-app-legacy", TelegramAuthMode::Qr) };
    assert!(bed.get_me(&legacy).await.unwrap_err().contains("missing required secret"));
    bed.keep("with-app-legacy", TELEGRAM_API_HASH_ENV, OWN_HASH);
    bed.keep("with-app-legacy", TELEGRAM_SESSION_STRING_ENV, &format!("1{}", "A".repeat(200)));
    assert_eq!(bed.get_me(&legacy).await, Ok(()));
    assert_eq!(bed.env_of(&legacy).await.unwrap(), format!("id={OWN_ID} hash=[REDACTED] (0123) session=[REDACTED]\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signing_out_forgets_the_session_alone_even_with_no_app() {
    let bed = Bed::new("out", &json!({}));
    for (profile, more) in [("with-app", true), ("no-app", false)] {
        let run = run(profile, TelegramAuthMode::Qr);
        if more {
            bed.keep(profile, TELEGRAM_API_HASH_ENV, OWN_HASH);
        }
        bed.keep(profile, TELEGRAM_SESSION_STRING_ENV, &format!("1{}", "A".repeat(200)));
        // Again when signed out already: nothing left to forget.
        for _ in 0..2 {
            match bed.runner.answer(IntegrationOp::OwnerStep { run: run.clone(), step: OwnerStep::Logout, timeout_ms: 1_000, code: None }).await {
                IntegrationResult::Ran(out) => assert_eq!(out.exit_code, Some(0)),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(bed.kept(profile).keys().map(String::as_str).collect::<Vec<_>>(), if more { vec![TELEGRAM_API_HASH_ENV] } else { vec![] });
        assert_eq!(bed.file(profile).exists(), more);
        if more {
            assert_eq!(bed.env_of(&run).await, Err(SIGNED_OUT.into()));
        }
    }
}

#[test]
fn an_answer_goes_only_to_a_session_that_asks() {
    let value = || SecretString::new("48151");
    assert!(matches!(owner_step::input("ostep_none", OwnerStepPromptKind::Code, value()), IntegrationResult::Refused { reason } if reason.contains("not running") && !reason.contains("48151")));
}

#[test]
fn the_nodes_app_is_whole_or_none_and_never_printed() {
    let app = |id: &str, hash: &str| Some(App { id: id.into(), hash: hash.into() });
    assert_eq!(App::resolve([Some(" 12345 "), Some(OWN_HASH)], [None, None]), app("12345", OWN_HASH));
    assert_eq!(App::resolve([None, None], [Some(OWN_ID), Some(OWN_HASH)]), app(OWN_ID, OWN_HASH), "a build without one takes its environment's");
    assert_eq!(App::resolve([Some("99999"), Some(NODE_HASH)], [Some(OWN_ID), Some(OWN_HASH)]), app("99999", NODE_HASH), "the built one first: nothing takes its place");
    // Half of one, an empty one or one that is not Telegram's is none: never
    // mixed with the other.
    for half in [[Some(OWN_ID), None], [None, Some(OWN_HASH)], [Some(""), Some("")], [Some("id"), Some(OWN_HASH)], [Some(OWN_ID), Some("0123")], [None, None]] {
        assert_eq!(App::resolve(half, [Some("99999"), Some(NODE_HASH)]), app("99999", NODE_HASH), "{half:?}");
        assert_eq!(App::resolve([Some("99999"), Some(NODE_HASH)], half), app("99999", NODE_HASH), "{half:?}");
        assert_eq!(App::resolve(half, [None, None]), None);
        assert_eq!(App::resolve([None, None], half), None);
    }
    assert!(!format!("{:?}", app(OWN_ID, OWN_HASH)).contains(OWN_HASH) && !format!("{:?}", app(OWN_ID, OWN_HASH)).contains(OWN_ID));
}

/// The driver's own tests, on the same stand-in, with the build's checks.
#[test]
fn the_drivers_own_tests_pass() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/integrations/telegram_auth/driver_test.py");
    let out = std::process::Command::new("python3").args(["-I", "-B"]).arg(tests).output().expect("python3 runs the driver's tests");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
