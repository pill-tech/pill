//! The live harness smoke gate (`.github/workflows/harness-smoke.yml`): every
//! built-in harness in `pill/packaging/harness-pins.json`, installed by
//! `pill/scripts/harness-smoke-install.sh` into `PILL_HARNESS_SMOKE_PREFIX`,
//! driven for real.
//!
//! - `live-openrouter`: the harness's handshake (ACP `initialize` +
//!   `session/new`, or the native driver's session) compared with its
//!   contract snapshot (`fixtures/contracts/<harness>.json`); every effort it
//!   advertises selected, read back on the wire (`currentValue`) where the
//!   protocol says it, and answered through zeron-harness on OpenRouter's
//!   plumbing model, the effort on the model request itself (a recording
//!   loopback proxy in front of OpenRouter) equal to the value the fixture
//!   pins for that level (`wire_efforts`; a clamp shows as `xhigh→max` in
//!   the table) and no model request refused upstream; then one turn
//!   resumed on the same session.
//! - `handshake-contract`: the pinned binary's live handshake compared with
//!   its snapshot and its model/effort plumbing checked, with no model call.
//!
//! Every harness is reported (none skipped); any failure fails the test.
//! The JSON report and the Markdown pass table go to
//! `PILL_HARNESS_SMOKE_REPORT_DIR` (`report.json`, `pass-table.md`).
//!
//! Spends OpenRouter credit, so it is ignored and refuses to run without
//! `PILL_HARNESS_SMOKE_LIVE=1`:
//!
//!   PILL_HARNESS_SMOKE_LIVE=1 OPENROUTER_API_KEY=… PILL_HARNESS_SMOKE_PREFIX=… \
//!     cargo test -p zeron-harness --test harness_smoke_live -- --ignored --nocapture
//!
//! The key never reaches a harness: each is given [`SENTINEL_KEY`], a
//! format-valid stand-in, and the recording proxy swaps it for the real
//! `OPENROUTER_API_KEY` in the headers and query of the request it forwards.
//! Nor is the key printed: every message this file writes passes through
//! [`Smoke::redact`], and the proxy records request bodies' model and effort
//! fields alone, never headers.
#![cfg(unix)]

#[path = "fixtures/contracts/shape.rs"]
mod shape;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::StreamExt;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{mpsc, oneshot};
use zeron_harness::acp::ANTIGRAVITY_CLI_ACP_ARGS;
use zeron_harness::acp::contract;
use zeron_harness::{
    AcpHarness, CancellationToken, ClaudeHarness, CodexHarness, CodexSecurityHarness, Harness,
    OpencodeHarness, PiHarness, RunControls,
};
use zeron_proto::{
    AccessMode, AgentEvent, DoneStatus, HarnessId, ReasoningLevel, RunRequest, SandboxLevel,
};

const TURN_TIMEOUT: Duration = Duration::from_secs(300);

/// What every third-party harness is given as its OpenRouter key: shaped as
/// one, worth nothing. [`proxy_one`] swaps it for the real key on the way
/// out, so the real key never sits in a harness's environment, config or
/// logs.
const SENTINEL_KEY: &str = "sk-or-v1-0000000000000000000000000000000000000000000000000000000000000000";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(180);

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

// ------------------------------------------------------------ the run

struct Smoke {
    pins: Value,
    pins_sha: String,
    bin: PathBuf,
    prefix: PathBuf,
    manifest: Value,
    key: String,
    mode: String,
    commit: String,
    prompt: String,
    proxy: Proxy,
    scratch: tempfile::TempDir,
    fixtures: PathBuf,
}

impl Smoke {
    fn redact(&self, text: &str) -> String {
        if self.key.len() >= 8 { text.replace(&self.key, "<redacted>") } else { text.to_owned() }
    }

    /// The key a harness is given: never the real one (see [`SENTINEL_KEY`]).
    fn harness_key(&self) -> String {
        SENTINEL_KEY.to_owned()
    }

    fn pin(&self, harness: &str) -> &Value {
        &self.pins["harnesses"][harness]
    }

    /// The harness's contract fixture; `Null` (and the harness failed by
    /// [`smoke_one`]) when there is none.
    fn fixture(&self, harness: &str) -> Result<Value, String> {
        let path = self.fixtures.join(format!("{harness}.json"));
        Ok(shape::Fixture::load(&path).map(|f| f.raw).unwrap_or(Value::Null))
    }

    /// With `PILL_HARNESS_SMOKE_CAPTURE=<dir>`, the live shapes are written
    /// there (`<label>.json`) to review into a fixture when a pin moves.
    fn capture(&self, label: &str, key: &str, value: &Value) {
        let Some(dir) = std::env::var_os("PILL_HARNESS_SMOKE_CAPTURE").map(PathBuf::from) else { return };
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{}.json", label.replace([' ', '/'], "-")));
        let mut doc: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}));
        doc[key] = value.clone();
        std::fs::write(&path, self.redact(&serde_json::to_string_pretty(&doc).unwrap())).unwrap();
    }

    /// A fresh home for one harness: HOME, the XDG dirs and TMPDIR inside
    /// the run's scratch folder, never the runner's own. Its env also asks
    /// zeron-harness's drivers ([`zeron_harness::SCRUB_ENV`], read by
    /// `apply_run_env`) to take this process's real `OPENROUTER_API_KEY` out
    /// of what their child inherits; a harness that needs the variable is
    /// given [`SENTINEL_KEY`] in it explicitly, which is set after the scrub.
    /// Children this file spawns itself start from `env_clear` and never see
    /// the mark ([`child_env`]).
    fn home(&self, name: &str) -> (PathBuf, BTreeMap<String, String>) {
        let home = self.scratch.path().join("homes").join(name);
        let _ = std::fs::remove_dir_all(&home);
        for dir in ["work", "tmp", ".config", ".local/share", ".local/state", ".cache"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let s = |p: &Path| p.display().to_string();
        let env = BTreeMap::from([
            ("HOME".to_owned(), s(&home)),
            ("XDG_CONFIG_HOME".to_owned(), s(&home.join(".config"))),
            ("XDG_DATA_HOME".to_owned(), s(&home.join(".local/share"))),
            ("XDG_STATE_HOME".to_owned(), s(&home.join(".local/state"))),
            ("XDG_CACHE_HOME".to_owned(), s(&home.join(".cache"))),
            ("TMPDIR".to_owned(), s(&home.join("tmp"))),
            ("DO_NOT_TRACK".to_owned(), "1".to_owned()),
            (zeron_harness::SCRUB_ENV.to_owned(), "OPENROUTER_API_KEY".to_owned()),
        ]);
        (home, env)
    }

    fn bin(&self, name: &str) -> PathBuf {
        self.bin.join(name)
    }

    fn plumbing_model(&self, harness: &str) -> Result<String, String> {
        self.pin(harness)["openrouter_model"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("{harness}: harness-pins.json names no openrouter_model"))
    }
}

#[derive(Default)]
struct Row {
    snapshot: String,
    efforts: Vec<Value>,
    /// Levels the driver offers that the smoke does not drive, and why.
    not_driven: Vec<String>,
    resume: String,
    notes: Vec<String>,
    failures: Vec<String>,
}

impl Row {
    fn fail(&mut self, what: impl Into<String>) {
        self.failures.push(what.into());
    }
    fn check(&mut self, ok: bool, what: impl Into<String>) {
        if !ok {
            self.fail(what);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "live: installs harnesses and spends OpenRouter credit (PILL_HARNESS_SMOKE_LIVE=1, --ignored)"]
async fn live_harness_smoke() {
    assert_eq!(
        std::env::var("PILL_HARNESS_SMOKE_LIVE").as_deref(),
        Ok("1"),
        "the live harness smoke spends OpenRouter credit: set PILL_HARNESS_SMOKE_LIVE=1 to run it"
    );
    let root = repo_root();
    let pins_path = root.join("pill/packaging/harness-pins.json");
    let pins_bytes = std::fs::read(&pins_path).expect("pill/packaging/harness-pins.json");
    let pins: Value = serde_json::from_slice(&pins_bytes).expect("harness-pins.json is JSON");
    let pins_sha = {
        use sha2::Digest;
        format!("{:x}", sha2::Sha256::digest(&pins_bytes))
    };
    let key = std::env::var("OPENROUTER_API_KEY").unwrap_or_default();
    let prefix = PathBuf::from(
        std::env::var("PILL_HARNESS_SMOKE_PREFIX").expect("PILL_HARNESS_SMOKE_PREFIX: the installer's prefix"),
    );
    let manifest: Value = std::fs::read(prefix.join("manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(Value::Null);
    let mode = std::env::var("PILL_HARNESS_SMOKE_MODE").unwrap_or_else(|_| "pinned".into());
    let wanted = std::env::var("PILL_HARNESS_SMOKE_HARNESSES").unwrap_or_else(|_| "all".into());
    let commit = std::env::var("PILL_HARNESS_SMOKE_COMMIT").unwrap_or_default();
    // harness-smoke.yml runs the offline contracts first and says how they
    // ended; a local run that did not is "not run".
    let contracts = std::env::var("PILL_HARNESS_SMOKE_CONTRACTS").ok().filter(|c| !c.is_empty()).unwrap_or_else(|| "not run".into());
    let report_dir = std::env::var_os("PILL_HARNESS_SMOKE_REPORT_DIR").map(PathBuf::from);
    let names: Vec<String> = {
        let all: Vec<String> = pins["harnesses"].as_object().expect("harnesses").keys().cloned().collect();
        if wanted == "all" {
            all
        } else {
            let picked: Vec<String> = wanted.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
            for name in &picked {
                assert!(all.contains(name), "{name} is not in harness-pins.json");
            }
            picked
        }
    };
    let smoke = Smoke {
        prompt: pins["prompt"].as_str().unwrap_or("Reply with exactly OK and call no tools.").to_owned(),
        bin: prefix.join("bin"),
        proxy: Proxy::start(
            pins["openrouter"]["anthropic_base_url"].as_str().unwrap_or("https://openrouter.ai/api"),
            &key,
        )
        .await,
        scratch: tempfile::tempdir().unwrap(),
        fixtures: root.join("crates/harness/tests/fixtures/contracts"),
        pins,
        pins_sha,
        prefix,
        manifest,
        key,
        mode,
        commit,
    };
    eprintln!(
        "harness smoke: mode {}, {} harnesses, pins sha256 {}, commit {}",
        smoke.mode,
        names.len(),
        smoke.pins_sha,
        if smoke.commit.is_empty() { "(unset)" } else { smoke.commit.as_str() }
    );

    let mut rows = Vec::new();
    for name in &names {
        let started = Instant::now();
        let pin = smoke.pin(name).clone();
        let installed = &smoke.manifest["harnesses"][name];
        let version = installed["version"].as_str().map(str::to_owned);
        let mut row = Row::default();
        if smoke.key.is_empty() && pin["mode"] == "live-openrouter" {
            row.fail("OPENROUTER_API_KEY is not set: a live-openrouter harness cannot run");
        } else if installed["status"] != "installed" {
            row.fail(format!("not installed ({})", installed["status"].as_str().unwrap_or("missing from the install manifest")));
        } else if smoke.mode == "pinned" && version.as_deref() != pin["version"].as_str() {
            row.fail(format!("installed {version:?}, pinned {}", pin["version"]));
        } else {
            eprintln!("== {name} ({}) {}", pin["mode"].as_str().unwrap_or("?"), version.as_deref().unwrap_or("?"));
            let task = smoke_one(&smoke, name, &mut row);
            match tokio::time::timeout(Duration::from_secs(40 * 60), task).await {
                Ok(()) => {}
                Err(_) => row.fail("timed out after 40 minutes"),
            }
        }
        let status = if row.failures.is_empty() { "pass" } else { "fail" };
        for failure in &row.failures {
            eprintln!("   FAIL {name}: {}", smoke.redact(failure));
        }
        rows.push(json!({
            "harness": name,
            "version": version,
            "pinned_version": pin["version"],
            "mode": pin["mode"],
            "snapshot": row.snapshot,
            "efforts": row.efforts,
            "efforts_not_driven": row.not_driven,
            "resume": row.resume,
            "duration_ms": started.elapsed().as_millis() as u64,
            "status": status,
            "notes": row.notes.iter().map(|n| smoke.redact(n)).collect::<Vec<_>>(),
            "failures": row.failures.iter().map(|f| smoke.redact(f)).collect::<Vec<_>>(),
        }));
    }

    let overall = if !rows.is_empty() && rows.iter().all(|r| r["status"] == "pass") { "pass" } else { "fail" };
    let report = json!({
        "schema": 1,
        "commit": smoke.commit,
        "mode": smoke.mode,
        "pins_sha256": smoke.pins_sha,
        "contracts": contracts,
        "overall_status": overall,
        "harnesses": rows.iter().map(|r| (r["harness"].as_str().unwrap().to_owned(), r.clone())).collect::<Map<String, Value>>(),
    });
    let table = pass_table(&smoke, &rows, overall, &contracts);
    let report_text = smoke.redact(&serde_json::to_string_pretty(&report).unwrap());
    let table = smoke.redact(&table);
    match &report_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join("report.json"), &report_text).unwrap();
            std::fs::write(dir.join("pass-table.md"), &table).unwrap();
            eprintln!("harness smoke: report in {}", dir.display());
        }
        None => println!("{report_text}"),
    }
    println!("{table}");
    let failed: Vec<&str> = rows.iter().filter(|r| r["status"] != "pass").filter_map(|r| r["harness"].as_str()).collect();
    assert!(failed.is_empty(), "harness smoke failed for: {}", failed.join(", "));
    let _ = &smoke.prefix;
}

fn pass_table(smoke: &Smoke, rows: &[Value], overall: &str, contracts: &str) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "### Live harness smoke: {} ({} mode, {} harnesses)\n\n",
        overall.to_uppercase(),
        smoke.mode,
        rows.len()
    ));
    out.push_str("| Harness | Version | Mode | Snapshot | Efforts (level→wire) | Resume | Duration | Status |\n");
    out.push_str("| --- | --- | --- | --- | --- | --- | --- | --- |\n");
    for r in rows {
        let mut efforts = r["efforts"].as_array().map(|e| effort_cells(e)).unwrap_or_default();
        if let Some(undriven) = r["efforts_not_driven"].as_array().filter(|u| !u.is_empty()) {
            efforts.push_str(&format!(
                " · not driven: {}",
                undriven.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")
            ));
        }
        out.push_str(&format!(
            "| {} | {} | {} | {} | {} | {} | {:.1}s | {} |\n",
            r["harness"].as_str().unwrap_or("?"),
            r["version"].as_str().unwrap_or("not installed"),
            r["mode"].as_str().unwrap_or("?"),
            cell(&r["snapshot"]),
            efforts,
            cell(&r["resume"]),
            r["duration_ms"].as_u64().unwrap_or(0) as f64 / 1000.0,
            if r["status"] == "pass" { "**pass**" } else { "**FAIL**" },
        ));
    }
    let failing: Vec<String> = rows
        .iter()
        .filter(|r| r["status"] != "pass")
        .map(|r| {
            format!(
                "- **{}**: {}",
                r["harness"].as_str().unwrap_or("?"),
                r["failures"].as_array().map(|f| f.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("; ")).unwrap_or_default()
            )
        })
        .collect();
    if !failing.is_empty() {
        out.push_str("\nFailures:\n\n");
        out.push_str(&failing.join("\n"));
        out.push('\n');
    }
    out.push_str(&format!(
        "\noffline contracts `{contracts}` · pins sha256 `{}` · commit `{}`\n",
        smoke.pins_sha,
        if smoke.commit.is_empty() { "unset" } else { smoke.commit.as_str() }
    ));
    out
}

/// One harness's efforts as table cells: `level ✓`, or `level→wire ✓` where
/// the effort that went out on the model request is not the level's own name
/// (a clamp, or a variant id carrying its effort), so no clamp hides behind
/// a bare tick.
fn effort_cells(efforts: &[Value]) -> String {
    if efforts.is_empty() {
        return "none advertised".to_owned();
    }
    efforts
        .iter()
        .map(|e| {
            let level = e["level"].as_str().unwrap_or("?");
            let wire = e["wire"].as_str().filter(|w| *w != level).map(|w| format!("→{w}")).unwrap_or_default();
            format!("{level}{wire}{}", if e["status"] == "pass" { " ✓" } else { " ✗" })
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn cell(v: &Value) -> String {
    v.as_str().unwrap_or("").replace('|', "\\|").replace('\n', " ")
}

async fn smoke_one(s: &Smoke, name: &str, row: &mut Row) {
    if !s.fixtures.join(format!("{name}.json")).is_file() {
        row.fail(format!("no contract fixture crates/harness/tests/fixtures/contracts/{name}.json"));
    }
    let result = match name {
        "antigravity" => antigravity(s, row).await,
        "hermes" => hermes(s, row).await,
        "fx" | "grok" | "devin" => acp_handshake_only(s, name, row).await,
        "claude-code" | "codex" | "codex-security" | "opencode" | "pi" => native(s, name, row).await,
        "muse" => muse(s, row).await,
        "cursor" => cursor(s, row).await,
        other => Err(format!("no smoke driver for {other}: add one to harness_smoke_live.rs")),
    };
    if let Err(e) = result {
        row.fail(e);
    }
}

/// A harness's env for a child this file spawns itself (from `env_clear`):
/// everything but zeron-harness's driver marks, which only its drivers read.
fn child_env(env: &BTreeMap<String, String>) -> impl Iterator<Item = (&String, &String)> {
    env.iter().filter(|(k, _)| !zeron_harness::DRIVER_MARKS.contains(&k.as_str()))
}

// ------------------------------------------------------- ACP on the wire

/// A raw ACP client on a harness's real binary: the handshake and config
/// round trips the contract checks read (zeron-harness's own driver runs
/// the prompts).
struct Acp {
    child: tokio::process::Child,
    stdin: tokio::process::ChildStdin,
    incoming: mpsc::UnboundedReceiver<Value>,
    next: u64,
    stderr: Arc<Mutex<Vec<String>>>,
}

impl Acp {
    fn spawn(program: &Path, args: &[String], env: &BTreeMap<String, String>, cwd: &Path) -> Result<Self, String> {
        let mut cmd = tokio::process::Command::new(program);
        cmd.args(args)
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap_or_default())
            .env("LANG", "C.UTF-8")
            .envs(child_env(env))
            .current_dir(cwd)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| format!("spawning {}: {e}", program.display()))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr_pipe = child.stderr.take().unwrap();
        let (tx, incoming) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    let _ = tx.send(v);
                }
            }
        });
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let tail = stderr.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr_pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut t = tail.lock().unwrap();
                t.push(line.chars().take(300).collect());
                if t.len() > 20 {
                    t.remove(0);
                }
            }
        });
        Ok(Self { child, stdin, incoming, next: 0, stderr })
    }

    /// One request: `Ok(result)` or `Err(error object)`; a server request on
    /// the way is answered (permissions allowed, anything else refused).
    async fn request(&mut self, method: &str, params: Value, timeout: Duration) -> Result<Result<Value, Value>, String> {
        self.next += 1;
        let id = self.next;
        let line = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string() + "\n";
        self.stdin.write_all(line.as_bytes()).await.map_err(|e| format!("{method}: write: {e}"))?;
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            let msg = tokio::time::timeout_at(deadline, self.incoming.recv())
                .await
                .map_err(|_| format!("{method}: no answer in {}s (stderr: {:?})", timeout.as_secs(), self.stderr_tail()))?
                .ok_or_else(|| format!("{method}: the agent exited (stderr: {:?})", self.stderr_tail()))?;
            if msg.get("id") == Some(&json!(id)) && (msg.get("result").is_some() || msg.get("error").is_some()) {
                return Ok(match msg.get("error") {
                    Some(error) => Err(error.clone()),
                    None => Ok(msg["result"].clone()),
                });
            }
            if let (Some(server_id), Some(m)) = (msg.get("id"), msg.get("method").and_then(Value::as_str)) {
                let answer = if m == "session/request_permission" {
                    let option = msg["params"]["options"]
                        .as_array()
                        .and_then(|o| o.iter().find(|o| o["kind"].as_str().is_some_and(|k| k.starts_with("allow"))).or(o.first()))
                        .and_then(|o| o["optionId"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    json!({"jsonrpc": "2.0", "id": server_id, "result": {"outcome": {"outcome": "selected", "optionId": option}}})
                } else {
                    json!({"jsonrpc": "2.0", "id": server_id, "error": {"code": -32601, "message": "not supported by the smoke client"}})
                };
                let _ = self.stdin.write_all((answer.to_string() + "\n").as_bytes()).await;
            }
        }
    }

    fn stderr_tail(&self) -> Vec<String> {
        self.stderr.lock().unwrap().iter().rev().take(6).rev().cloned().collect()
    }

    async fn close(mut self) {
        let _ = self.child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await;
    }
}

/// Session modes an agent offers on some hosts and not on others, so neither
/// having nor lacking one is drift. antigravity-cli offers `auto` only where
/// its terminal sandbox can run (unprivileged user namespaces on); Pill never
/// selects it.
fn optional_modes(label: &str) -> &'static [&'static str] {
    match label {
        "antigravity-cli" => &["auto"],
        _ => &[],
    }
}

/// [`shape::diff`] of two session shapes, leaving `label`'s
/// [`optional_modes`] out of both sides' mode select. All else is exact.
fn session_drift(label: &str, want: &Value, got: &Value) -> Vec<String> {
    let required = |session: &Value| {
        let mut session = session.clone();
        let options = session.get_mut("configOptions").and_then(Value::as_array_mut);
        for option in options.into_iter().flatten().filter(|o| o["category"] == "mode") {
            if let Some(values) = option.get_mut("values").and_then(Value::as_array_mut) {
                values.retain(|v| !v.as_str().is_some_and(|v| optional_modes(label).contains(&v)));
            }
        }
        session
    };
    shape::diff(&required(want), &required(got))
}

/// What the report says of `label`'s [`optional_modes`] in a live session
/// shape, as [`session_drift`] passes over them: `None` when it offers none.
fn optional_modes_note(label: &str, got: &Value) -> Option<String> {
    let options = got["configOptions"].as_array().into_iter().flatten().filter(|o| o["category"] == "mode");
    let values: Vec<&Value> = options.filter_map(|o| o["values"].as_array()).flatten().collect();
    let offered: Vec<&str> = optional_modes(label).iter().copied().filter(|m| values.iter().any(|v| *v == m)).collect();
    (!offered.is_empty()).then(|| format!("{label}: optional mode {} offered", offered.join(", ")))
}

#[test]
fn only_antigravity_clis_auto_mode_is_optional() {
    let path = repo_root().join("crates/harness/tests/fixtures/contracts/antigravity.json");
    let fixture = shape::Fixture::load(&path).unwrap().raw;
    let with = |session: &Value, category: &str, value: &str| {
        let mut session = session.clone();
        let option = session["configOptions"].as_array_mut().unwrap().iter_mut().find(|o| o["category"] == category).unwrap();
        option["values"].as_array_mut().unwrap().insert(1, json!(value));
        session
    };
    let cli = &fixture["companions"]["antigravity-cli"]["session_new"];
    let cli_auto = with(cli, "mode", "auto");

    // Offered or not, whichever of the two the fixture records.
    for (want, got) in [(cli, cli), (cli, &cli_auto), (&cli_auto, cli), (&cli_auto, &cli_auto)] {
        assert_eq!(session_drift("antigravity-cli", want, got), Vec::<String>::new());
    }

    // Any other mode added, gone or moved is still drift, `auto` there or not.
    for base in [cli, &cli_auto] {
        assert_eq!(session_drift("antigravity-cli", cli, &with(base, "mode", "yolo")).len(), 1);
        for change in [|v: &mut Vec<Value>| v.retain(|v| v != "plan"), |v: &mut Vec<Value>| v.reverse()] {
            let mut got = base.clone();
            let mode = got["configOptions"].as_array_mut().unwrap().iter_mut().find(|o| o["category"] == "mode").unwrap();
            change(mode["values"].as_array_mut().unwrap());
            assert_eq!(session_drift("antigravity-cli", cli, &got).len(), 1);
        }
    }

    // `auto` is optional as that agent's mode alone: not as its model, and
    // not for another agent.
    assert_eq!(session_drift("antigravity-cli", cli, &with(cli, "model", "auto")).len(), 1);
    let server = &fixture["session_new"];
    let server_auto = with(server, "mode", "auto");
    assert_eq!(session_drift("agy_acp_server", server, &server_auto).len(), 1);

    // The report says when it was offered, and only then.
    assert_eq!(optional_modes_note("antigravity-cli", &cli_auto).as_deref(), Some("antigravity-cli: optional mode auto offered"));
    for (label, got) in [("antigravity-cli", cli), ("antigravity-cli", &with(cli, "model", "auto")), ("agy_acp_server", &server_auto)] {
        assert_eq!(optional_modes_note(label, got), None);
    }
}

/// `initialize` and `session/new` on a raw client, each compared with the
/// fixture's (or its companion's) recorded shape. Returns the client and
/// the session response (`None` where the fixture records an error).
#[allow(clippy::too_many_arguments)]
async fn acp_contract(
    s: &Smoke,
    harness: HarnessId,
    program: &Path,
    args: &[String],
    env: &BTreeMap<String, String>,
    cwd: &Path,
    fixture: &Value,
    row: &mut Row,
    label: &str,
) -> Result<(Acp, Option<Value>), String> {
    let mut acp = Acp::spawn(program, args, env, cwd)?;
    let init = acp
        .request("initialize", contract::initialize_params(harness), HANDSHAKE_TIMEOUT)
        .await?
        .map_err(|e| format!("{label}: initialize refused: {}", s.redact(&e.to_string())))?;
    let mut drift = Vec::new();
    let got = shape::initialize_shape(&init);
    s.capture(label, "initialize", &got);
    s.capture(label, "initialize_raw", &init);
    drift.extend(shape::diff(&fixture["initialize"], &got).into_iter().map(|d| format!("initialize{d}")));
    if !fixture["init_model_state"].is_null() {
        let got = shape::init_model_state(&init);
        s.capture(label, "init_model_state", &got);
        drift.extend(shape::diff(&fixture["init_model_state"], &got).into_iter().map(|d| format!("init_model_state{d}")));
    }
    let new = acp
        .request("session/new", json!({"cwd": cwd.display().to_string(), "mcpServers": []}), HANDSHAKE_TIMEOUT)
        .await?;
    let session = match (new, fixture["session_new_error"].as_i64()) {
        (Ok(result), None) => {
            let got = shape::session_shape(&result);
            s.capture(label, "session_new", &got);
            s.capture(label, "session_new_raw", &result);
            row.notes.extend(optional_modes_note(label, &got));
            drift.extend(session_drift(label, &fixture["session_new"], &got).into_iter().map(|d| format!("session/new{d}")));
            Some(result)
        }
        (Err(error), Some(code)) => {
            s.capture(label, "session_new_error", &error["code"]);
            if error["code"].as_i64() != Some(code) {
                drift.push(format!("session/new: expected error {code}, got {}", s.redact(&error.to_string())));
            }
            None
        }
        (Ok(result), Some(code)) => {
            s.capture(label, "session_new", &shape::session_shape(&result));
            drift.push(format!("session/new: expected error {code} (no sign-in), but it answered"));
            None
        }
        (Err(error), None) => {
            s.capture(label, "session_new_error", &error["code"]);
            acp.close().await;
            return Err(format!("{label}: session/new refused: {}", s.redact(&error.to_string())));
        }
    };
    if drift.is_empty() {
        row.notes.push(format!("{label}: initialize + session/new match the snapshot"));
    } else {
        for d in &drift {
            row.fail(format!("{label} snapshot drift: {d}"));
        }
    }
    let verdict = if drift.is_empty() { "match".to_owned() } else { format!("DRIFT ({})", drift.len()) };
    row.snapshot = if row.snapshot.is_empty() { format!("{label}: {verdict}") } else { format!("{}; {label}: {verdict}", row.snapshot) };
    Ok((acp, session))
}

/// Selects `value` on `config_id` through the rules a run uses
/// (`config_option_sets`) and reads it back (`currentValue`). `session`
/// follows the agent: each answer's `configOptions` replace its own, so a
/// later call sees the value now current (never `session/new`'s), and going
/// back to the first value sends a set again.
async fn set_and_read_back(
    acp: &mut Acp,
    session: &mut Value,
    session_id: &str,
    config_id: &str,
    value: &str,
    model: Option<&str>,
    efforts: &[&'static str],
) -> Result<Value, String> {
    let sets = contract::config_option_sets(session, model, efforts, &Map::new(), AccessMode::FullAccess);
    let current = shape::current_value(session, config_id);
    let Some((_, payload)) = sets.into_iter().find(|(id, _)| id == config_id) else {
        if current.as_ref().and_then(Value::as_str) == Some(value) {
            return Ok(json!(value));
        }
        return Err(format!("config_option_sets picks nothing for {config_id}={value} (current {current:?})"));
    };
    let mut params = json!({"sessionId": session_id, "configId": config_id});
    for (k, v) in payload.as_object().unwrap() {
        params[k] = v.clone();
    }
    let answer = acp
        .request("session/set_config_option", params, Duration::from_secs(60))
        .await?
        .map_err(|e| format!("set_config_option {config_id}={value} refused: {e}"))?;
    if let Some(options) = answer.get("configOptions").filter(|o| o.is_array()) {
        session["configOptions"] = options.clone();
    }
    shape::current_value(&answer, config_id)
        .ok_or_else(|| format!("set_config_option {config_id}={value} answered no configOptions currentValue"))
}

fn effort_static(value: &str) -> &'static str {
    // config_option_sets takes the run's static effort ladder; any string
    // the agent offers is matched against it by value.
    Box::leak(value.to_owned().into_boxed_str())
}

// ----------------------------------------------------- one zeron turn

struct Turn {
    text: String,
    status: Option<DoneStatus>,
    error: Option<String>,
    errors: Vec<String>,
    session_id: Option<String>,
    kinds: Vec<String>,
}

fn request(cwd: &Path, model: Option<String>, reasoning: Option<ReasoningLevel>, env: BTreeMap<String, String>, resume: Option<String>, prompt: &str) -> RunRequest {
    RunRequest {
        prompt: prompt.to_owned(),
        prompt_prefix: None,
        harness: None,
        model,
        reasoning,
        model_options: Default::default(),
        cwd: cwd.display().to_string(),
        sandbox: SandboxLevel::WorkspaceWrite,
        auto_approve: true,
        access: AccessMode::FullAccess,
        plan: false,
        resume,
        attachments: vec![],
        worktree: None,
        mcp: None,
        env,
        bare_system_prompt: None,
        extra_mcp: Vec::new(),
    }
}

async fn turn(harness: &dyn Harness, req: RunRequest) -> Turn {
    let (_steer, steering) = mpsc::channel(4);
    let controls = RunControls {
        realtime: None,
        execution_lease: None,
        steering,
        interrupt: CancellationToken::new(),
        request_input: Box::new(|_| {
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Vec::new());
            rx
        }),
        turn: Default::default(),
    };
    let mut out = Turn { text: String::new(), status: None, error: None, errors: Vec::new(), session_id: None, kinds: Vec::new() };
    let mut stream = match harness.run(req, controls).await {
        Ok(stream) => stream,
        Err(e) => {
            out.error = Some(format!("run refused: {e}"));
            return out;
        }
    };
    let read = async {
        while let Some(event) = stream.next().await {
            let event = match event {
                Ok(event) => event,
                Err(e) => {
                    out.errors.push(format!("stream error: {e}"));
                    continue;
                }
            };
            if let Some(kind) = serde_json::to_value(&event).ok().and_then(|v| v["type"].as_str().map(str::to_owned))
                && !out.kinds.contains(&kind)
            {
                out.kinds.push(kind);
            }
            match event {
                AgentEvent::SessionStarted { session_id, .. } => out.session_id = Some(session_id),
                AgentEvent::TextDelta { text } => out.text.push_str(&text),
                AgentEvent::Error { message } => out.errors.push(message),
                AgentEvent::Done { status, result, error, session_id } => {
                    out.status = Some(status);
                    if out.text.trim().is_empty()
                        && let Some(result) = result
                    {
                        out.text = result;
                    }
                    out.error = error;
                    if session_id.is_some() {
                        out.session_id = session_id;
                    }
                    break;
                }
                _ => {}
            }
        }
    };
    if tokio::time::timeout(TURN_TIMEOUT, read).await.is_err() {
        out.error = Some(format!("no Done in {}s", TURN_TIMEOUT.as_secs()));
    }
    drop(stream);
    out
}

/// One turn with the proxy's record of it: every model request the turn
/// made, and any OpenRouter refused (HTTP 4xx/5xx) or that did not carry
/// the sentinel key added to the turn's errors. A harness that turns an upstream refusal into its answer
/// (agy_acp_server ends `end_turn` with the error's JSON as text) must
/// never read as a completed turn.
async fn turn_via(s: &Smoke, harness: &dyn Harness, req: RunRequest) -> (Turn, Vec<Value>) {
    s.proxy.take();
    let mut t = turn(harness, req).await;
    let seen = s.proxy.take();
    t.errors.extend(upstream_errors(&seen));
    (t, seen)
}

/// The model requests OpenRouter refused, as `<path>: HTTP <status>`.
/// Also every model request (a POST: a metadata GET may carry no key) that
/// did not authenticate with [`SENTINEL_KEY`] (swapped by the proxy): a harness holding any other key
/// (the real one leaked to it, or one of its own) fails its turn.
fn upstream_errors(seen: &[Value]) -> Vec<String> {
    let model_requests = || seen.iter().filter(|r| !r["model"].is_null());
    model_requests()
        .filter(|r| r["status"].as_u64().is_none_or(|c| c >= 400))
        .map(|r| format!("{}: OpenRouter answered HTTP {}", r["path"].as_str().unwrap_or("?"), r["status"]))
        .chain(
            model_requests()
                .filter(|r| r["method"] == "POST" && r["key_swapped"] != true)
                .map(|r| format!("{}: the request did not carry the smoke's sentinel key (the proxy swapped nothing)", r["path"].as_str().unwrap_or("?"))),
        )
        .collect()
}

/// What a completed turn must be: `Completed`, non-empty text, no error
/// events (an upstream refusal among them, see [`turn_via`]).
fn turn_problem(t: &Turn) -> Option<String> {
    if t.status != Some(DoneStatus::Completed) {
        return Some(format!("ended {:?}: {}", t.status, t.error.clone().unwrap_or_default()));
    }
    if t.text.trim().is_empty() {
        return Some("answered no text".into());
    }
    if !t.errors.is_empty() {
        return Some(format!("error events: {}", t.errors.join(" | ")));
    }
    None
}

/// A resumed turn, as a person resumes a thread: after the last turn's
/// process has gone. A driver that keeps a writer lock until its process
/// exits (Codex's `thread already has an active writer`) is given one more
/// try after it has; [`Resumed::retried`] says so, and the pass table's
/// Resume cell shows it (a person resuming that fast would see the error).
struct Resumed {
    turn: Turn,
    retried: bool,
}

async fn resume_turn(s: &Smoke, harness: &dyn Harness, req: RunRequest, row: &mut Row) -> Resumed {
    tokio::time::sleep(Duration::from_secs(3)).await;
    let (first, _) = turn_via(s, harness, req.clone()).await;
    let busy = |t: &Turn| t.error.as_deref().is_some_and(|e| e.contains("active writer")) || t.errors.iter().any(|e| e.contains("active writer"));
    if !busy(&first) {
        return Resumed { turn: first, retried: false };
    }
    row.notes.push("resume: the last turn's process still held the session's writer lock (\"active writer\"); resumed again once it exited".into());
    tokio::time::sleep(Duration::from_secs(15)).await;
    Resumed { turn: turn_via(s, harness, req).await.0, retried: true }
}

/// The resumed turn: same session id, completed with text.
fn resume_verdict(row: &mut Row, first: &Option<String>, resumed: &Resumed) {
    let problem = turn_problem(&resumed.turn).or_else(|| match (first, &resumed.turn.session_id) {
        (Some(a), Some(b)) if a == b => None,
        (a, b) => Some(format!("resumed as session {b:?}, not {a:?} (a lost-session fallback)")),
    });
    let retry = if resumed.retried { " after an \"active writer\" retry" } else { "" };
    match problem {
        None => row.resume = format!("pass (same session{retry})"),
        Some(p) => {
            row.resume = format!("FAIL{retry}: {p}");
            row.fail(format!("resume{retry}: {p}"));
        }
    }
}

// --------------------------------------------------------- Antigravity

fn agy_env(s: &Smoke, home: &Path, base: &BTreeMap<String, String>, models: &str, tier: &str, wire: Option<&str>) -> BTreeMap<String, String> {
    let gemini = home.join(".gemini");
    std::fs::create_dir_all(gemini.join("antigravity-acp")).unwrap();
    std::fs::write(
        gemini.join("antigravity-acp/settings.json"),
        "{\"auth\":{\"type\":\"gateway\"},\"artifactReviewPolicy\":\"always-proceed\"}\n",
    )
    .unwrap();
    let mut env = base.clone();
    for (k, v) in [
        ("GEMINI_HOME", gemini.display().to_string()),
        ("AGY_ACP_FORCE_FILE_STORAGE", "1".into()),
        ("AGY_CLI_DISABLE_AUTO_UPDATE", "true".into()),
        ("SSH_CONNECTION", "127.0.0.1 0 127.0.0.1 0".into()),
        ("AGY_ACP_ENABLE_GATEWAY_AUTH", "1".into()),
        ("AGY_LLM_GATEWAY_URL", s.proxy.url.clone()),
        ("AGY_LLM_GATEWAY_API_KEY", s.harness_key()),
        ("AGY_LLM_GATEWAY_MODELS", models.into()),
        ("AGY_LLM_GATEWAY_TIER_PRO", tier.into()),
        ("AGY_LLM_GATEWAY_TIER_FLASH", tier.into()),
        ("AGY_LLM_GATEWAY_TIER_FLASH_LITE", tier.into()),
    ] {
        env.insert(k.to_owned(), v);
    }
    if let Some(wire) = wire {
        env.insert("AGY_LLM_GATEWAY_WIRE_PROTOCOL".into(), wire.into());
    }
    env
}

fn wrapper(s: &Smoke, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = s.scratch.path().join(format!("{name}.sh"));
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

async fn antigravity(s: &Smoke, row: &mut Row) -> Result<(), String> {
    let fixture = s.fixture("antigravity")?;
    let pin = s.pin("antigravity");
    let plumbing = s.plumbing_model("antigravity")?;
    // The Google catalog models whose effort variants the gateway session
    // advertises (harness-pins.json effort_models): each variant's turn is
    // billed as that model, OpenRouter's google/<model> on the Gemini API
    // wire, not as the plumbing model (which serves every tier, and the CLI's
    // turns). gemini-4-hydrogen: neon's full ladder (low, medium, high,
    // extra_high) at half its price; effort_models_reason in the pins gives
    // the probe and the cost.
    let effort_models: Vec<String> = pin["effort_models"].as_array().map(|m| m.iter().filter_map(|m| m.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    let models = effort_models.iter().cloned().chain([plumbing.clone()]).collect::<Vec<_>>().join(",");
    let (home, base) = s.home("antigravity");
    let env = agy_env(s, &home, &base, &models, &plumbing, None);
    let cwd = home.join("work");
    let server = s.bin("agy_acp_server");
    let args: Vec<String> = contract::launch_args(HarnessId::Antigravity).unwrap_or_default().into_iter().map(str::to_owned).collect();

    // 1. agy_acp_server's contract, and each effort variant selected and
    // read back on the wire.
    let (mut acp, session) = acp_contract(s, HarnessId::Antigravity, &server, &args, &env, &cwd, &fixture, row, "agy_acp_server").await?;
    let mut session = session.ok_or("agy_acp_server: no session")?;
    let session_id = session["sessionId"].as_str().unwrap_or_default().to_owned();
    let variants: Vec<String> = fixture["efforts"]["values"].as_array().map(|v| v.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect()).unwrap_or_default();
    row.check(!variants.is_empty(), "the Antigravity fixture lists no effort variants to check");
    let mut verified = Vec::new();
    for variant in &variants {
        let mut entry = json!({"level": variant, "config_id": "model"});
        let picked = contract::validate_config_model_selection(&session, Some(variant), &Map::new())
            .map_err(|e| e.to_string())
            .and_then(|_| {
                // A saved id is the variant itself, never split on this shape.
                match contract::split_thinking_level_variant(&session, variant) {
                    None => Ok(()),
                    Some(split) => Err(format!("{variant} was split into {split:?} although the agent lists it")),
                }
            });
        let read_back = match picked {
            Err(e) => Err(e),
            Ok(()) => set_and_read_back(&mut acp, &mut session, &session_id, "model", variant, Some(variant), &[]).await,
        };
        match read_back {
            Ok(current) if current == json!(variant) => {
                entry["current_value"] = current;
                verified.push(variant.clone());
            }
            Ok(current) => {
                entry["current_value"] = current.clone();
                row.fail(format!("model={variant}: currentValue read back {current}"));
            }
            Err(e) => row.fail(format!("model={variant}: {e}")),
        }
        row.efforts.push(entry);
    }
    // The picker rows this session yields (effort variants folded by name).
    let rows: Vec<String> = contract::session_models(HarnessId::Antigravity, &session)
        .iter()
        .map(|m| format!("{} {:?}", m.id, m.reasoning_levels))
        .collect();
    row.notes.push(format!("agy_acp_server picker rows: {}", rows.join("; ")));
    acp.close().await;

    // 2. A turn at each verified variant through zeron-harness, the effort
    // seen on the model request; then the last session resumed.
    let harness = AcpHarness::antigravity().with_executable(wrapper(s, "agy-server", &format!("exec '{}' \"$@\"", server.display())));
    // Each variant's effort as the fixture pins it on the Gemini API wire
    // (generationConfig.thinkingConfig.thinkingLevel).
    let wire = WirePins::read(&fixture["efforts"], "wire_path", "wire");
    if let Err(e) = &wire {
        row.fail(format!("agy_acp_server: {e}"));
    }
    let mut last = None;
    for (i, variant) in variants.iter().enumerate() {
        let (t, seen) = turn_via(s, &harness, request(&cwd, Some(variant.clone()), None, env.clone(), None, &s.prompt)).await;
        let effort = efforts_seen(&seen);
        row.efforts[i]["turn"] = json!(turn_problem(&t).unwrap_or_else(|| "completed".into()));
        row.efforts[i]["request_effort"] = json!(effort);
        row.efforts[i]["request_models"] = json!(models_seen(&seen));
        row.efforts[i]["request_paths"] = json!(seen.iter().map(|r| format!("{} {}", r["path"].as_str().unwrap_or(""), r["keys"])).collect::<Vec<_>>());
        let mut ok = turn_problem(&t).is_none() && verified.contains(variant) && !seen.is_empty();
        if let Some(p) = turn_problem(&t) {
            row.fail(format!("turn at {variant}: {p}"));
        }
        if seen.is_empty() {
            row.fail(format!("turn at {variant}: no model request reached the gateway"));
        } else if let Ok(wire) = &wire {
            row.efforts[i]["expected_wire"] = json!(wire.want(variant).ok());
            let on_wire = wire.seen(&seen);
            row.efforts[i]["aux_wire"] = json!(on_wire.aux);
            match wire.check(&on_wire, variant) {
                Ok(got) => row.efforts[i]["wire"] = json!(got),
                Err(e) => {
                    row.fail(format!("turn at {variant}: {e}"));
                    ok = false;
                }
            }
        } else {
            ok = false;
        }
        row.efforts[i]["status"] = json!(if ok { "pass" } else { "fail" });
        last = t.session_id.clone().or(last);
    }
    distinct_efforts(row, "agy_acp_server");
    let resumed = resume_turn(s, &harness, request(&cwd, variants.last().cloned(), None, env.clone(), last.clone(), &s.prompt), row).await;
    resume_verdict(row, &last, &resumed);

    // 3. google's CLI, which Pill runs every API-provider (gateway) turn on:
    // its contract, a turn and a resume on OpenRouter's chat completions.
    let cli = s.bin("antigravity-cli");
    let companion = &fixture["companions"]["antigravity-cli"];
    let (cli_home, cli_base) = s.home("antigravity-cli");
    let cli_env = agy_env(s, &cli_home, &cli_base, &plumbing, &plumbing, Some("openai"));
    let cli_cwd = cli_home.join("work");
    let (acp, _) = acp_contract(s, HarnessId::Antigravity, &cli, &ANTIGRAVITY_CLI_ACP_ARGS.map(str::to_owned), &cli_env, &cli_cwd, companion, row, "antigravity-cli").await?;
    acp.close().await;
    let harness = AcpHarness::antigravity().with_executable(wrapper(s, "agy-cli", &format!("exec '{}' {}", cli.display(), ANTIGRAVITY_CLI_ACP_ARGS.join(" "))));
    let (t, seen) = turn_via(s, &harness, request(&cli_cwd, Some(plumbing.clone()), None, cli_env.clone(), None, &s.prompt)).await;
    if let Some(p) = turn_problem(&t) {
        row.fail(format!("antigravity-cli turn: {p}"));
    }
    row.check(!seen.is_empty(), "antigravity-cli turn: no model request reached the gateway");
    let resumed = resume_turn(s, &harness, request(&cli_cwd, Some(plumbing), None, cli_env, t.session_id.clone(), &s.prompt), row).await;
    let mut cli_row = Row::default();
    resume_verdict(&mut cli_row, &t.session_id, &resumed);
    row.resume = format!("{}; cli {}", row.resume, cli_row.resume);
    row.failures.extend(cli_row.failures.into_iter().map(|f| format!("antigravity-cli {f}")));
    Ok(())
}

// --------------------------------------------------------------- Hermes

async fn hermes(s: &Smoke, row: &mut Row) -> Result<(), String> {
    let fixture = s.fixture("hermes")?;
    let plumbing = s.plumbing_model("hermes")?;
    let (home, mut env) = s.home("hermes");
    let hermes_home = home.join(".hermes");
    std::fs::create_dir_all(&hermes_home).unwrap();
    std::fs::write(
        hermes_home.join("config.yaml"),
        format!("model:\n  provider: openrouter\n  default: {plumbing}\n  base_url: {}/v1\n", s.proxy.url),
    )
    .unwrap();
    env.insert("HERMES_HOME".into(), hermes_home.display().to_string());
    env.insert("OPENROUTER_BASE_URL".into(), format!("{}/v1", s.proxy.url));
    env.insert("OPENROUTER_API_KEY".into(), s.harness_key());
    let cwd = home.join("work");
    let program = s.bin("hermes");
    let args: Vec<String> = contract::launch_args(HarnessId::Hermes).unwrap_or_default().into_iter().map(str::to_owned).collect();
    let (acp, session) = acp_contract(s, HarnessId::Hermes, &program, &args, &env, &cwd, &fixture, row, "hermes").await?;
    acp.close().await;
    let session = session.ok_or("hermes: no session")?;
    let model = format!("openrouter:{plumbing}");
    match contract::first_class_model_change(&session, Some(&model)) {
        Ok(_) => row.notes.push(format!("{model} is advertised (session/set_model)")),
        Err(e) => row.fail(format!("first_class_model_change({model}): {e}")),
    }
    efforts_none(s, row, &session);
    let harness = AcpHarness::hermes().with_executable(program);
    let (t, seen) = turn_via(s, &harness, request(&cwd, Some(model.clone()), None, env.clone(), None, &s.prompt)).await;
    if let Some(p) = turn_problem(&t) {
        row.fail(format!("turn: {p}"));
    }
    row.check(models_seen(&seen).iter().any(|m| m.contains(&plumbing)), format!("turn: no request for {plumbing} reached OpenRouter (saw {:?})", models_seen(&seen)));
    let resumed = resume_turn(s, &harness, request(&cwd, Some(model), None, env, t.session_id.clone(), &s.prompt), row).await;
    resume_verdict(row, &t.session_id, &resumed);
    Ok(())
}

/// An agent that advertises no effort select: recorded, and the fixture
/// must agree.
fn efforts_none(_s: &Smoke, row: &mut Row, session: &Value) {
    if let Some((id, values)) = shape::effort_option(session) {
        row.fail(format!("the agent now advertises an effort select {id} {values:?}: add it to the contract and drive it"));
    }
}

// ---------------------------------------- handshake-contract ACP agents

async fn acp_handshake_only(s: &Smoke, name: &str, row: &mut Row) -> Result<(), String> {
    let id = HarnessId::from_slug(name).unwrap();
    let fixture = s.fixture(name)?;
    let (home, mut env) = s.home(name);
    if name == "fx" {
        // fx refuses initialize without a Vercel AI Gateway key; a dummy one
        // opens the handshake and is never used (no prompt is sent).
        env.insert("AI_GATEWAY_API_KEY".into(), "smoke-handshake-not-a-key".into());
    }
    let cwd = home.join("work");
    let program = s.bin(name);
    let args: Vec<String> = contract::launch_args(id).unwrap_or_default().into_iter().map(str::to_owned).collect();
    let (mut acp, session) = acp_contract(s, id, &program, &args, &env, &cwd, &fixture, row, name).await?;
    row.resume = "n/a (no model call)".into();
    if let Some(mut session) = session {
        let session_id = session["sessionId"].as_str().unwrap_or_default().to_owned();
        // Effort plumbing, no spend: each advertised level selected and read
        // back.
        if let Some((config_id, values)) = shape::effort_option(&session) {
            for value in values {
                let efforts = [effort_static(&value)];
                let mut entry = json!({"level": value, "config_id": config_id});
                match set_and_read_back(&mut acp, &mut session, &session_id, &config_id, &value, None, &efforts).await {
                    Ok(current) if current == json!(value) => {
                        entry["current_value"] = current;
                        entry["status"] = json!("pass");
                    }
                    Ok(current) => {
                        entry["current_value"] = current.clone();
                        entry["status"] = json!("fail");
                        row.fail(format!("{config_id}={value}: currentValue read back {current}"));
                    }
                    Err(e) => {
                        entry["status"] = json!("fail");
                        row.fail(format!("{config_id}={value}: {e}"));
                    }
                }
                row.efforts.push(entry);
            }
        }
        // A model the agent lists passes the selection rule a run uses
        // (validate_config_model_selection) and is selected and read back
        // with no model call; one it does not list is refused. Only fx can:
        // Devin lists no model without a sign-in (its model select is empty)
        // and Grok answers session/new only once signed in (-32000).
        if name == "fx" {
            match listed_model(&session) {
                None => row.fail("fx: session/new lists no model to select"),
                Some(model) => {
                    match contract::validate_config_model_selection(&session, Some(&model), &Map::new()) {
                        Ok(_) => match set_and_read_back(&mut acp, &mut session, &session_id, "model", &model, Some(&model), &[]).await {
                            Ok(current) if current == json!(model) => row.notes.push(format!("model {model}: listed, validated, selected and read back")),
                            Ok(current) => row.fail(format!("model={model}: currentValue read back {current}")),
                            Err(e) => row.fail(format!("model={model}: {e}")),
                        },
                        Err(e) => row.fail(format!("validate_config_model_selection refused the listed {model}: {e}")),
                    }
                    let bogus = "smoke/not-a-listed-model";
                    row.check(
                        contract::validate_config_model_selection(&session, Some(bogus), &Map::new()).is_err(),
                        format!("validate_config_model_selection took {bogus}, which fx does not list"),
                    );
                }
            }
        }
        // Full access picks the agent's no-prompts mode where it has one.
        let sets = contract::config_option_sets(&session, None, &[], &Map::new(), AccessMode::FullAccess);
        if let Some((config_id, payload)) = sets.iter().find(|(id, _)| contract_category(&session, id) == Some("mode")) {
            let value = payload["value"].as_str().unwrap_or_default().to_owned();
            match set_and_read_back(&mut acp, &mut session, &session_id, config_id, &value, None, &[]).await {
                Ok(current) if current == json!(value) => row.notes.push(format!("full access: mode {value} read back")),
                Ok(current) => row.fail(format!("full access mode {value}: read back {current}")),
                Err(e) => row.fail(format!("full access mode {value}: {e}")),
            }
        }
    } else if name == "grok" {
        // Grok answers session/new only once signed in; its catalog and
        // efforts come in initialize (checked in the snapshot).
        row.notes.push("session/new needs an xAI sign-in (-32000, as recorded); catalog + efforts checked from initialize".into());
    }
    acp.close().await;
    Ok(())
}

/// A model the session's model select lists other than its current one (so
/// selecting it sends a set), else its current one.
fn listed_model(session: &Value) -> Option<String> {
    let select = session["configOptions"].as_array()?.iter().find(|o| o["category"] == "model" && o["id"] == "model")?;
    let values: Vec<&str> = select["options"].as_array()?.iter().filter_map(|o| o["value"].as_str()).filter(|v| !v.is_empty()).collect();
    values.iter().find(|v| select["currentValue"].as_str() != Some(**v)).or(values.first()).map(|v| (*v).to_owned())
}

fn contract_category<'a>(session: &'a Value, id: &str) -> Option<&'a str> {
    session["configOptions"].as_array()?.iter().find(|o| o["id"] == id)?.get("category")?.as_str()
}

// ------------------------------------------------- native (zeron driver)

async fn native(s: &Smoke, name: &str, row: &mut Row) -> Result<(), String> {
    let fixture = s.fixture(name)?;
    let plumbing = s.plumbing_model(name)?;
    let (home, mut env) = s.home(name);
    let cwd = home.join("work");
    let proxy = s.proxy.url.clone();
    let (harness, model): (Box<dyn Harness>, String) = match name {
        "claude-code" => {
            let config = home.join(".claude");
            std::fs::create_dir_all(&config).unwrap();
            std::fs::write(config.join("settings.json"), "{\"autoMemoryEnabled\":false,\"disableClaudeAiConnectors\":true}\n").unwrap();
            for (k, v) in [
                ("CLAUDE_CONFIG_DIR", config.display().to_string()),
                ("ANTHROPIC_BASE_URL", proxy.clone()),
                ("ANTHROPIC_AUTH_TOKEN", s.harness_key()),
                ("ANTHROPIC_API_KEY", String::new()),
                ("ANTHROPIC_MODEL", plumbing.clone()),
                ("ANTHROPIC_DEFAULT_HAIKU_MODEL", plumbing.clone()),
                ("ANTHROPIC_DEFAULT_SONNET_MODEL", plumbing.clone()),
                ("ANTHROPIC_DEFAULT_OPUS_MODEL", plumbing.clone()),
                ("ANTHROPIC_SMALL_FAST_MODEL", plumbing.clone()),
                ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".into()),
                ("DISABLE_TELEMETRY", "1".into()),
                ("DISABLE_ERROR_REPORTING", "1".into()),
            ] {
                env.insert(k.into(), v);
            }
            (Box::new(ClaudeHarness::new().with_executable(s.bin("claude"))), plumbing.clone())
        }
        "codex" | "codex-security" => {
            let codex_home = home.join("codex");
            std::fs::create_dir_all(codex_home.join("state")).unwrap();
            std::fs::write(
                codex_home.join("config.toml"),
                format!(
                    "model_provider = \"pill\"\ncheck_for_update_on_startup = false\n\n[analytics]\nenabled = false\n\n[feedback]\nenabled = false\n\n[otel]\nexporter = \"none\"\n\n[model_providers.pill]\nname = \"OpenAI\"\nbase_url = \"{proxy}/v1\"\nenv_key = \"PILL_MODEL_KEY\"\nwire_api = \"responses\"\nrequires_openai_auth = false\nsupports_websockets = false\n"
                ),
            )
            .unwrap();
            env.insert("CODEX_HOME".into(), codex_home.display().to_string());
            env.insert("PILL_MODEL_KEY".into(), s.harness_key());
            if name == "codex" {
                (Box::new(CodexHarness::new().with_executable(s.bin("codex"))), plumbing.clone())
            } else {
                env.insert("CODEX_SECURITY_STATE_DIR".into(), codex_home.join("state").display().to_string());
                env.insert("CODEX_SECURITY_TELEMETRY".into(), "0".into());
                env.insert("CODEX_SECURITY_NO_UPDATE_NOTICE".into(), "1".into());
                let cli = std::fs::canonicalize(s.bin("codex-security")).map_err(|e| format!("codex-security: {e}"))?;
                let install = zeron_harness::codex_security::install::resolve_from_cli(&cli, std::env::consts::OS, std::env::consts::ARCH)
                    .map_err(|e| format!("codex-security install: {e}"))?;
                let data = s.scratch.path().join("node-data");
                std::fs::create_dir_all(&data).unwrap();
                (Box::new(CodexSecurityHarness::new().with_install(install).with_node_data(data)), plumbing.clone())
            }
        }
        "opencode" => {
            let config = home.join(".config/opencode/opencode.json");
            std::fs::create_dir_all(config.parent().unwrap()).unwrap();
            let body = json!({
                "$schema": "https://opencode.ai/config.json",
                "model": format!("smoke/{plumbing}"),
                "small_model": format!("smoke/{plumbing}"),
                "autoupdate": false,
                "share": "disabled",
                "provider": {"smoke": {
                    "name": "smoke",
                    "npm": "@ai-sdk/openai-compatible",
                    "options": {"baseURL": format!("{proxy}/v1"), "apiKey": "{env:PILL_MODEL_KEY}"},
                    "models": {plumbing.clone(): {"name": plumbing.clone()}}
                }}
            });
            std::fs::write(&config, body.to_string()).unwrap();
            env.insert("OPENCODE_CONFIG".into(), config.display().to_string());
            env.insert("PILL_MODEL_KEY".into(), s.harness_key());
            env.insert("OPENCODE_DISABLE_AUTOUPDATE".into(), "1".into());
            (Box::new(OpencodeHarness::new().with_executable(s.bin("opencode"))), format!("smoke/{plumbing}"))
        }
        "pi" => {
            let agent = home.join("agent");
            std::fs::create_dir_all(&agent).unwrap();
            std::fs::write(agent.join("settings.json"), "{\"retry\":{\"enabled\":false}}\n").unwrap();
            let models = json!({"providers": {"smoke": {
                "baseUrl": format!("{proxy}/v1"),
                "api": "openai-completions",
                "apiKey": "$PILL_MODEL_KEY",
                "models": [{"id": plumbing.clone(), "name": plumbing.clone(), "reasoning": true, "input": ["text"], "contextWindow": 1000000, "maxTokens": 16384}]
            }}});
            std::fs::write(agent.join("models.json"), models.to_string()).unwrap();
            env.insert("PI_CODING_AGENT_DIR".into(), agent.display().to_string());
            env.insert("PILL_MODEL_KEY".into(), s.harness_key());
            env.insert("PI_OFFLINE".into(), "1".into());
            env.insert("PI_TELEMETRY".into(), "0".into());
            env.insert("PI_SKIP_VERSION_CHECK".into(), "1".into());
            let harness = PiHarness::new()
                .with_executable(s.bin("pi"))
                .with_agent_dir(&agent)
                .with_session_store(home.join("pi-sessions"));
            (Box::new(harness), format!("smoke/{plumbing}"))
        }
        _ => unreachable!(),
    };

    // The contract a native driver keeps: the efforts the fixture lists for
    // the plumbing model are a subset of what the driver offers.
    let offered: Vec<String> = harness.reasoning_levels().iter().map(|l| serde_json::to_value(l).unwrap().as_str().unwrap().to_owned()).collect();
    // The fixture names the efforts to drive (the plumbing model's ladder);
    // with none yet (a capture run), every level the driver offers.
    let efforts: Vec<String> = match fixture["native"]["efforts"].as_array() {
        Some(e) => e.iter().filter_map(|e| e.as_str().map(str::to_owned)).collect(),
        None => offered.clone(),
    };
    s.capture(name, "reasoning_levels", &json!(offered));
    // Levels the driver offers that the smoke does not drive (Codex's ultra
    // and persistent on a model whose catalog lacks them): said in the table,
    // with the fixture's reason.
    row.not_driven = offered.iter().filter(|l| !efforts.contains(l)).cloned().collect();
    if !row.not_driven.is_empty() {
        row.notes.push(format!(
            "not driven: {} ({})",
            row.not_driven.join(", "),
            fixture["native"]["efforts_note"].as_str().unwrap_or("the fixture gives no reason")
        ));
    }
    let wire = WirePins::read(&fixture["native"], "wire_effort_path", "wire_efforts");
    if let Err(e) = &wire {
        row.fail(format!("{name}: {e}"));
    }
    let mut drift = Vec::new();
    drift.extend(shape::diff(&fixture["native"]["reasoning_levels"], &json!(offered)).into_iter().map(|d| format!("reasoning_levels{d}")));
    let mut kinds_seen: Vec<String> = Vec::new();
    let mut last = None;
    for effort in efforts.iter().map(Some).chain(if efforts.is_empty() { vec![None] } else { vec![] }) {
        let level: Option<ReasoningLevel> = effort.map(|e| serde_json::from_value(json!(e)).expect("a reasoning level"));
        let (t, seen) = turn_via(s, harness.as_ref(), request(&cwd, Some(model.clone()), level, env.clone(), None, &s.prompt)).await;
        let label = effort.cloned().unwrap_or_else(|| "default".into());
        let mut entry = json!({"level": label, "request_effort": efforts_seen(&seen), "request_models": models_seen(&seen)});
        let mut ok = true;
        if let Some(p) = turn_problem(&t) {
            row.fail(format!("turn at {label}: {p}"));
            ok = false;
        }
        if seen.is_empty() {
            row.fail(format!("turn at {label}: no model request reached OpenRouter"));
            ok = false;
        } else if let Some(level) = effort {
            match &wire {
                Ok(wire) => {
                    entry["expected_wire"] = json!(wire.want(level).ok());
                    let on_wire = wire.seen(&seen);
                    entry["aux_wire"] = json!(on_wire.aux);
                    match wire.check(&on_wire, level) {
                        Ok(got) => entry["wire"] = json!(got),
                        Err(e) => {
                            row.fail(format!("turn at {label}: {e}"));
                            ok = false;
                        }
                    }
                }
                Err(_) => ok = false,
            }
        }
        entry["status"] = json!(if ok { "pass" } else { "fail" });
        row.efforts.push(entry);
        for k in t.kinds {
            if !kinds_seen.contains(&k) {
                kinds_seen.push(k);
            }
        }
        last = t.session_id.or(last);
    }
    distinct_efforts(row, name);
    s.capture(name, "event_kinds", &json!(kinds_seen));
    // Every event kind the contract names was seen.
    for kind in fixture["native"]["event_kinds"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        if !kinds_seen.iter().any(|k| k == kind) {
            drift.push(format!("event kind {kind} never seen (saw {kinds_seen:?})"));
        }
    }
    row.snapshot = if drift.is_empty() { "match".into() } else { format!("DRIFT ({})", drift.len()) };
    for d in drift {
        row.fail(format!("snapshot drift: {d}"));
    }
    let resumed = resume_turn(s, harness.as_ref(), request(&cwd, Some(model), efforts.last().map(|e| serde_json::from_value(json!(e)).unwrap()), env, last.clone(), &s.prompt), row).await;
    resume_verdict(row, &last, &resumed);
    Ok(())
}

/// A fixture's pinned wire efforts: for each level, the exact value the
/// harness's model requests carry at `path` (a JSON pointer into a
/// request's recorded effort fields). A changed clamp (xhigh sent as high,
/// say) is drift to review, never a silent pass.
struct WirePins {
    path: String,
    levels: Map<String, Value>,
}

/// What a turn's model requests carried at a pin's path: the turn's own
/// steps' (the requests that carry `tools`, else the first request) and its
/// auxiliary requests' (no tools: a title, a summary), in order.
struct WireSeen {
    steps: Vec<String>,
    aux: Vec<String>,
}

impl WirePins {
    fn read(block: &Value, path_key: &str, levels_key: &str) -> Result<Self, String> {
        let path = block[path_key].as_str().filter(|p| p.starts_with('/')).ok_or_else(|| format!("the fixture names no {path_key}"))?.to_owned();
        let levels = block[levels_key].as_object().cloned().ok_or_else(|| format!("the fixture pins no {levels_key}"))?;
        Ok(Self { path, levels })
    }

    fn want(&self, level: &str) -> Result<&str, String> {
        self.levels.get(level).and_then(Value::as_str).ok_or_else(|| format!("the fixture pins no wire effort for {level}"))
    }

    fn seen(&self, seen: &[Value]) -> WireSeen {
        let requests: Vec<&Value> = seen.iter().filter(|r| !r["model"].is_null()).collect();
        let carries_tools = |r: &Value| r["keys"].as_array().is_some_and(|k| k.iter().any(|k| k == "tools"));
        let at = |r: &Value| {
            r["effort"].pointer(&self.path).filter(|v| !v.is_null()).map(|v| v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string())).unwrap_or_else(|| "none".into())
        };
        let any_step = requests.iter().any(|r| carries_tools(r));
        let mut out = WireSeen { steps: Vec::new(), aux: Vec::new() };
        for (i, r) in requests.iter().enumerate() {
            if carries_tools(r) || (!any_step && i == 0) {
                out.steps.push(at(r));
            } else {
                out.aux.push(at(r));
            }
        }
        out
    }

    /// A turn's model requests against the pin for `level`: every step of
    /// the turn must send exactly the pinned value. The value sent, or why
    /// not.
    fn check(&self, seen: &WireSeen, level: &str) -> Result<String, String> {
        let want = self.want(level)?;
        let Some(first) = seen.steps.first() else { return Err("no model request".into()) };
        match seen.steps.iter().find(|got| got.as_str() != want) {
            None => Ok(first.clone()),
            Some(got) => Err(format!("{level} went out as {got} at {} (the turn's steps sent {:?}), the fixture pins {want}", self.path, seen.steps)),
        }
    }
}

/// The effort a harness put on its model requests must change with the
/// level it was given: the same request at every level means the effort
/// never reached the wire. A second guard beside [`WirePins::check`].
fn distinct_efforts(row: &mut Row, label: &str) {
    let seen: Vec<String> = row
        .efforts
        .iter()
        .filter(|e| e["status"] == "pass")
        .map(|e| e["request_effort"].to_string())
        .collect();
    if seen.len() > 1 && seen.iter().all(|e| e == &seen[0]) {
        row.fail(format!("{label}: every effort level sent the same request effort {}", seen[0]));
    }
}

// ----------------------------------------------------------------- Muse

async fn muse(s: &Smoke, row: &mut Row) -> Result<(), String> {
    let fixture = s.fixture("muse")?;
    let (home, mut env) = s.home("muse");
    env.insert("TBH_CREDENTIAL_BACKEND".into(), "file".into());
    env.insert("MUSE_NO_AUTO_UPDATE".into(), "1".into());
    env.insert("MUSE_WEB_SEARCH_MODE".into(), "off".into());
    let cwd = home.join("work");
    // Its ACP server (`muse acp`): the same binary and session host Pill
    // drives over MSP, with a protocol a contract can read without a login.
    let (acp, _) = acp_contract(s, HarnessId::Muse, &s.bin("muse"), &["acp".to_owned()], &env, &cwd, &fixture, row, "muse acp").await?;
    acp.close().await;
    // The MSP wire schema Pill's native driver speaks (exported offline
    // from the binary): its epoch, methods and notifications.
    let out_dir = s.scratch.path().join("msp-schema");
    let out = tokio::process::Command::new(s.bin("muse"))
        .args(["schema", "generate-json-schema", "--out"])
        .arg(&out_dir)
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .envs(child_env(&env))
        .current_dir(&cwd)
        .output()
        .await
        .map_err(|e| format!("muse schema: {e}"))?;
    let schema: Value = std::fs::read(out_dir.join("msp.schema.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or_else(|| format!("muse schema generate-json-schema wrote no msp.schema.json (exit {:?}; stderr {})", out.status.code(), String::from_utf8_lossy(&out.stderr).chars().take(300).collect::<String>()))?;
    let got = shape::msp_methods(&schema);
    s.capture("muse", "msp_methods", &got);
    let drift = shape::diff(&fixture["msp_methods"], &got);
    if drift.is_empty() {
        row.notes.push(format!("MSP schema: {} methods match", got["methods"].as_array().map_or(0, Vec::len)));
    } else {
        row.snapshot = format!("{}; MSP: DRIFT ({})", row.snapshot, drift.len());
        for d in drift {
            row.fail(format!("MSP schema drift: methods{d}"));
        }
    }
    row.resume = "n/a (no model call)".into();
    Ok(())
}

// --------------------------------------------------------------- Cursor

async fn cursor(s: &Smoke, row: &mut Row) -> Result<(), String> {
    let fixture = s.fixture("cursor")?;
    let sdk = s.prefix.join("cursor/cursor-sdk");
    // Its own home and none of the runner's environment (no OpenRouter key,
    // no real HOME): PATH alone, to find node.
    let (_home, env) = s.home("cursor");
    let out = tokio::process::Command::new("node")
        .args(["--input-type=module", "-e", "const m = await import('@cursor/sdk'); console.log(JSON.stringify(Object.keys(m).sort()));"])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("LANG", "C.UTF-8")
        .envs(child_env(&env))
        .current_dir(&sdk)
        .output()
        .await
        .map_err(|e| format!("node: {e}"))?;
    let exports: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("the pinned @cursor/sdk does not import ({e}): {}", String::from_utf8_lossy(&out.stderr)))?;
    s.capture("cursor", "exports", &exports);
    // The shim (crates/harness/src/cursor/shim.mjs) destructures these.
    let mut drift = Vec::new();
    for used in fixture["sdk"]["shim_imports"].as_array().into_iter().flatten() {
        if !exports.as_array().is_some_and(|e| e.contains(used)) {
            drift.push(format!("the SDK no longer exports {used}, which the shim imports"));
        }
    }
    drift.extend(shape::diff(&fixture["sdk"]["exports"], &exports).into_iter().map(|d| format!("exports{d}")));
    row.check(
        zeron_harness::CursorHarness::sdk_version() == fixture["version"].as_str().unwrap_or_default(),
        format!("CursorHarness pins @cursor/sdk@{}, the fixture {}", zeron_harness::CursorHarness::sdk_version(), fixture["version"]),
    );
    row.snapshot = if drift.is_empty() { "match".into() } else { format!("DRIFT ({})", drift.len()) };
    for d in drift {
        row.fail(format!("snapshot drift: {d}"));
    }
    row.resume = "n/a (no model call)".into();
    Ok(())
}

// --------------------------------------------------- recording proxy

/// A loopback HTTP proxy in front of OpenRouter. Each request is forwarded
/// as it came, [`SENTINEL_KEY`] swapped for the real key wherever it sits in
/// a header or the query (the harnesses never hold the real key), and
/// answered as OpenRouter answered; what it keeps of each is the path, the
/// model and the effort fields of its JSON body, the names of its body's
/// keys and whether the sentinel was swapped, never a header, a query or a
/// prompt.
#[derive(Clone)]
struct Proxy {
    url: String,
    seen: Arc<Mutex<Vec<Value>>>,
}

impl Proxy {
    async fn start(upstream: &str, key: &str) -> Proxy {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let upstream = upstream.trim_end_matches('/').to_owned();
        let client = reqwest::Client::builder().build().unwrap();
        let log = seen.clone();
        let key: Arc<str> = Arc::from(key);
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else { continue };
                let (client, upstream, log, key) = (client.clone(), upstream.clone(), log.clone(), key.clone());
                tokio::spawn(async move {
                    let _ = proxy_one(socket, &client, &upstream, &log, &key).await;
                });
            }
        });
        Proxy { url, seen }
    }

    fn take(&self) -> Vec<Value> {
        std::mem::take(&mut *self.seen.lock().unwrap())
    }
}

async fn proxy_one(socket: tokio::net::TcpStream, client: &reqwest::Client, upstream: &str, log: &Arc<Mutex<Vec<Value>>>, key: &str) -> std::io::Result<()> {
    let (read, mut write) = socket.into_split();
    let mut reader = BufReader::new(read);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next().map(str::to_owned), parts.next().map(str::to_owned)) else {
        return Ok(());
    };
    let mut headers = Vec::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h).await? == 0 {
            break;
        }
        let h = h.trim_end().to_owned();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
        }
    }
    let header = |name: &str| headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    let mut body = Vec::new();
    if header("transfer-encoding").is_some_and(|t| t.eq_ignore_ascii_case("chunked")) {
        loop {
            let mut size = String::new();
            reader.read_line(&mut size).await?;
            let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            if n == 0 {
                let mut end = String::new();
                reader.read_line(&mut end).await?;
                break;
            }
            let mut chunk = vec![0; n + 2];
            reader.read_exact(&mut chunk).await?;
            body.extend_from_slice(&chunk[..n]);
        }
    } else if let Some(n) = header("content-length").and_then(|n| n.parse::<usize>().ok()) {
        body.resize(n, 0);
        reader.read_exact(&mut body).await?;
    }
    let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    // OpenRouter's Gemini API endpoint takes thinkingLevel only in upper case
    // (MINIMAL..XHIGH; it answers 400 to the lower-case `high` agy_acp_server
    // 1.5.2 sends for its -high/-medium/-low variants, where Google's own API
    // takes either). The level is upper-cased on the way out; what is
    // recorded, and asserted, is what the harness sent.
    let mut forwarded = parsed.clone();
    let mut upcased = false;
    if path.starts_with("/v1beta/")
        && let Some(level) = forwarded.pointer_mut("/generationConfig/thinkingConfig/thinkingLevel")
        && let Some(text) = level.as_str().map(str::to_owned)
        && text != text.to_ascii_uppercase()
    {
        *level = Value::String(text.to_ascii_uppercase());
        upcased = true;
    }
    let body = if upcased { serde_json::to_vec(&forwarded).unwrap_or(body) } else { body };
    // The harness holds the sentinel alone; the real key goes on here.
    let swapped = path.contains(SENTINEL_KEY) || headers.iter().any(|(_, v)| v.contains(SENTINEL_KEY));
    let swap = |text: &str| if key.is_empty() { text.to_owned() } else { text.replace(SENTINEL_KEY, key) };
    let logged_path = path.split('?').next().unwrap_or("").to_owned();
    let mut entry = json!({
        "method": method,
        "path": logged_path,
        "key_swapped": swapped,
        "thinking_level_upcased": upcased,
        "model": parsed.get("model").cloned().or_else(|| model_in_path(&path).map(Value::String)).unwrap_or(Value::Null),
        "effort": effort_fields(&parsed),
        // Key names alone (never values): where a wire carries its effort.
        "keys": parsed.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()).unwrap_or_default(),
    });
    let mut req = client.request(reqwest::Method::from_bytes(method.as_bytes()).unwrap_or(reqwest::Method::POST), format!("{upstream}{}", swap(&path)));
    for (k, v) in &headers {
        if !matches!(k.as_str(), "host" | "content-length" | "transfer-encoding" | "connection" | "accept-encoding" | "proxy-connection" | "keep-alive") {
            req = req.header(k.as_str(), swap(v.as_str()));
        }
    }
    let response = match req.body(body).send().await {
        Ok(r) => r,
        Err(e) => {
            entry["status"] = json!(502);
            log.lock().unwrap().push(entry);
            let msg = format!("smoke proxy: upstream failed: {}", e.without_url());
            let reply = format!("HTTP/1.1 502 Bad Gateway\r\ncontent-type: text/plain\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{msg}", msg.len());
            write.write_all(reply.as_bytes()).await?;
            return Ok(());
        }
    };
    let status = response.status();
    // Its status alone (never its body): a refused model request fails the
    // turn (turn_via).
    entry["status"] = json!(status.as_u16());
    log.lock().unwrap().push(entry);
    let mut head = format!("HTTP/1.1 {} {}\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    for (k, v) in response.headers() {
        if !matches!(k.as_str(), "content-length" | "transfer-encoding" | "connection" | "content-encoding" | "keep-alive") {
            head.push_str(&format!("{}: {}\r\n", k, v.to_str().unwrap_or("")));
        }
    }
    head.push_str("transfer-encoding: chunked\r\nconnection: close\r\n\r\n");
    write.write_all(head.as_bytes()).await?;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let Ok(chunk) = chunk else { break };
        if chunk.is_empty() {
            continue;
        }
        write.write_all(format!("{:x}\r\n", chunk.len()).as_bytes()).await?;
        write.write_all(&chunk).await?;
        write.write_all(b"\r\n").await?;
        write.flush().await?;
    }
    write.write_all(b"0\r\n\r\n").await?;
    write.shutdown().await?;
    Ok(())
}

/// The model a Gemini-API request names in its path
/// (`/v1beta/models/<model>:streamGenerateContent`).
fn model_in_path(path: &str) -> Option<String> {
    let rest = path.split("/models/").nth(1)?;
    let model = rest.split([':', '?']).next()?;
    (!model.is_empty()).then(|| model.to_owned())
}

/// The effort a model request carries, in whichever wire's fields.
fn effort_fields(body: &Value) -> Value {
    let mut out = Map::new();
    for key in ["reasoning_effort", "reasoning", "thinking", "output_config", "effort", "thinking_config"] {
        if let Some(v) = body.get(key).filter(|v| !v.is_null()) {
            // `reasoning` on the Responses API also carries a summary mode.
            out.insert(key.to_owned(), v.clone());
        }
    }
    if let Some(v) = body.pointer("/generationConfig/thinkingConfig") {
        out.insert("generationConfig.thinkingConfig".into(), v.clone());
    }
    Value::Object(out)
}

fn efforts_seen(seen: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for e in seen.iter().filter(|r| !r["model"].is_null()).map(|r| r["effort"].clone()) {
        if !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

fn models_seen(seen: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in seen.iter().filter_map(|r| r["model"].as_str()) {
        if !out.iter().any(|o| o == m) {
            out.push(m.to_owned());
        }
    }
    out
}
