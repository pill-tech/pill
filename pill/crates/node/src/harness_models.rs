//! The models a harness signed in on this machine serves, as it lists them,
//! sent to the hub ([`NodeFrame::HarnessModels`]): those of
//! [`pill_proto::api::NODE_MODEL_DISCOVERY_HARNESSES`], each as its own
//! sign-in on this machine serves them ([`discover`]):
//!
//! - Muse Code: asked, as below.
//! - Codex: its own models cache (`models_cache.json`, what it last fetched
//!   for its sign-in), read from its home inside the node's folder off the
//!   runtime's threads, and only where it was fetched within a week;
//!   nothing is run (`discover_codex`).
//! - Claude Code: its `initialize` control request, answered by a
//!   short-lived `claude --print` that is never sent a prompt, at most one
//!   every [`CLAUDE_PROBE_EVERY`] but after a fresh sign-in, and never
//!   killed while it renews its sign-in (`discover_claude`, `end_claude`).
//! - Antigravity: nothing yet. Its models are told only in an ACP
//!   `session/new` answer, and a session made only to read them is not
//!   made.
//!
//! Muse is asked in a short-lived read-only host (`muse serve
//! --disable-shell --disable-write --no-session-log`), in its home inside
//! the node's folder, with that home's variables alone ([`signin::cli_env`])
//! and a clean config root of its own ([`signin::CleanConfig`]): never the
//! person's own `~/.config/muse`, never an inherited `META_API_KEY`, never
//! the gateway an API-mode turn named in its `settings.json`. A node where Muse is not installed, or never signed in
//! (its home never made), runs nothing and makes nothing. The host is ended
//! and reaped on every way out, a timeout included.
//!
//! Asked when the hub welcomes the node, when its settings come, when Muse
//! is signed in from the app, and every [`DISCOVER_EVERY`]: one look at a
//! time, a look asked meanwhile run once after it. A list is sent only to a
//! hub that takes it ([`HARNESS_MODELS_FEATURE`]), never from a sandbox,
//! never empty, and not again while it is the one this connection was last
//! sent.
//!
//! [`HARNESS_MODELS_FEATURE`]: pill_proto::wire::HARNESS_MODELS_FEATURE

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use pill_proto::wire::{DiscoveredHarnessModel, HarnessModelsFrame, NodeFrame, Settings};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};

use crate::harness_tools::Paths;
use crate::node::Node;
use crate::signin;

/// The harnesses whose models the node lists, as the hub takes them.
pub const HARNESSES: &[&str] = pill_proto::api::NODE_MODEL_DISCOVERY_HARNESSES;

/// How long one look may take, its host's start to its end. Claude Code's
/// answers in a second or two, and in about 18 s where its organization's
/// settings cannot be had, which it asks for anew each time
/// ([`look_settings`]): so as long as the harness gives its own look at what
/// it offers. One that takes longer lists nothing new until the next look,
/// and what the hub has stays meanwhile, for a week after it came
/// (`pill_hub::nodes::HARNESS_MODELS_KEPT_MS`).
pub const LOOK_LASTS: Duration = Duration::from_secs(25);

/// How often a connected node looks again.
pub const DISCOVER_EVERY: Duration = Duration::from_secs(6 * 60 * 60);

/// How long the host is given to end once its stdin is closed, before it is
/// killed.
const GRACE: Duration = Duration::from_secs(2);

/// The MSP schema version Muse Code 1.4.28 speaks.
const SCHEMA_VERSION: u64 = 1;

/// Muse's tiers older hosts imply when a row reports none (`"unknown"`), as
/// the harness reads them.
const FALLBACK_TIERS: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// What the node knows of its looks: whether the hub takes the lists, and
/// one look at a time.
#[derive(Default)]
pub struct Discovery {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The hub of this connection takes the lists, and the node is no
    /// sandbox.
    speaks: bool,
    /// A look is running.
    running: bool,
    /// A look was asked while one ran: run once more after it.
    again: bool,
    /// The look asked meanwhile sends its list even if it was sent.
    force: bool,
    /// What this connection was last sent, by harness.
    last_sent: std::collections::HashMap<String, Vec<DiscoveredHarnessModel>>,
    /// Why each harness's last look failed, said once until a look works.
    last_error: std::collections::HashMap<String, String>,
}

impl Discovery {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

/// The node whose looks [`signed_in`] asks for: the one [`run`] started.
fn registered() -> &'static Mutex<Weak<Node>> {
    static NODE: OnceLock<Mutex<Weak<Node>>> = OnceLock::new();
    NODE.get_or_init(|| Mutex::new(Weak::new()))
}

/// The hub welcomed the node: whether it takes the lists (and the node is
/// no sandbox), nothing sent to it yet, and a look.
pub fn welcomed(node: &Arc<Node>, hub_speaks: bool, sandbox: bool) {
    {
        let mut state = node.harness_models.lock();
        state.speaks = hub_speaks && !sandbox && !node.shared.in_sandbox();
        state.last_sent.clear();
    }
    trigger(node, false);
}

/// The hub's settings changed a harness's table (one added again, its
/// home or command moved): what was sent is forgotten, and a look sends its
/// list again, since the hub may have passed over or since removed what it
/// was sent before.
pub fn settings_changed(node: &Arc<Node>) {
    node.harness_models.lock().last_sent.clear();
    trigger(node, true);
}

/// Muse was signed in on this machine from the app: a look, its list sent
/// even if it was. Nothing where no node runs here (the `sign-in` command).
pub fn signed_in() {
    let node = registered().lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
    if let Some(node) = node {
        trigger(&node, true);
    }
}

/// Asks for a look, off the caller's task: started now, or run once after
/// the one running. `force` sends its list even if it is the one this
/// connection was last sent. Nothing on a node whose hub does not take the
/// lists, or in a sandbox.
pub fn trigger(node: &Arc<Node>, force: bool) {
    {
        let mut state = node.harness_models.lock();
        if !state.speaks {
            return;
        }
        if state.running {
            state.again = true;
            state.force |= force;
            return;
        }
        state.running = true;
    }
    let node = node.clone();
    tokio::spawn(async move {
        let mut force = force;
        loop {
            look_and_send(&node, force).await;
            let mut state = node.harness_models.lock();
            if !state.again || !state.speaks {
                state.running = false;
                state.again = false;
                state.force = false;
                return;
            }
            state.again = false;
            force = std::mem::take(&mut state.force);
        }
    });
}

/// Every [`DISCOVER_EVERY`] while the hub is there, a look whose list is
/// sent even if it was (the record takes a list it has as nothing new); and
/// this node is the one [`signed_in`] asks for.
pub fn run(node: &Arc<Node>) {
    *registered().lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(node);
    let weak = Arc::downgrade(node);
    tokio::spawn(async move {
        let mut every = tokio::time::interval_at(tokio::time::Instant::now() + DISCOVER_EVERY, DISCOVER_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            let Some(node) = weak.upgrade() else { return };
            if node.link.connected() {
                trigger(&node, true);
            }
        }
    });
}

/// One look at each harness, and its list sent where it is new.
async fn look_and_send(node: &Arc<Node>, force: bool) {
    let (settings, paths) = (node.shared.settings(), node.shared.config.paths());
    for harness in HARNESSES {
        let models = match discover(&settings, &paths, harness, LOOK_LASTS).await {
            Ok(Some(models)) => models,
            Ok(None) => {
                node.harness_models.lock().last_error.remove(*harness);
                continue;
            }
            Err(why) => {
                // Said once for each new reason, so a lasting failure shows
                // at the default level without filling the log.
                let new = node.harness_models.lock().last_error.insert((*harness).to_owned(), why.clone()).as_ref() != Some(&why);
                if new {
                    tracing::warn!(harness, why = %why, "a harness's models could not be listed");
                } else {
                    tracing::debug!(harness, why = %why, "a harness's models could not be listed");
                }
                continue;
            }
        };
        let mut state = node.harness_models.lock();
        state.last_error.remove(*harness);
        if !state.speaks || (!force && state.last_sent.get(*harness) == Some(&models)) {
            continue;
        }
        state.last_sent.insert((*harness).to_owned(), models.clone());
        drop(state);
        tracing::info!(harness, models = models.len(), "a harness's models sent to the hub");
        node.link.send(NodeFrame::HarnessModels(HarnessModelsFrame { harness: (*harness).to_owned(), models, at: now_ms() }));
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or_default()
}

/// The models `harness` lists on this machine, the default first. None
/// where it is not one the node lists, not installed, or never signed in
/// here (its home inside the node's folder never made): nothing run and
/// nothing made. An error where it could not be asked, did not answer
/// within `limit`, or listed nothing.
pub async fn discover(settings: &Settings, paths: &Paths, harness: &str, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let harness = pill_proto::api::harness_id(harness);
    if !HARNESSES.contains(&harness.as_str()) {
        return Ok(None);
    }
    match harness.as_str() {
        "muse" => discover_muse(settings, paths, &harness, limit).await,
        "codex" => discover_codex(paths, &harness, limit).await,
        "claude-code" => discover_claude(settings, paths, &harness, limit).await,
        // Antigravity (and any other): no way to list its models without
        // making a session. agy_acp_server tells them only in its ACP
        // `session/new` answer (`models.availableModels`,
        // `zeron_harness::acp`), and the node keeps no command of its own
        // to run it by (its shipped table names no `setup`). Nothing run.
        _ => Ok(None),
    }
}

/// Muse Code's models ([`discover`]): asked of a read-only host in its home.
async fn discover_muse(settings: &Settings, paths: &Paths, harness: &str, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let harness = harness.to_owned();
    // The home first: where Muse was never signed in here, nothing is run,
    // not even to ask its version.
    let home = paths.harness_home(&harness)?;
    if !home.exists() {
        return Ok(None);
    }
    let settings = signin::cli_settings(settings.clone(), &harness);
    let Some(exe) = crate::settings::for_harness(&settings, &harness).and_then(|table| table.setup.as_ref()).and_then(crate::setup::find) else {
        return Ok(None);
    };
    let env = signin::cli_env(&settings, &harness, paths, false).map_err(|why| format!("{why:#}"))?;
    // Its own config root ([`signin::CleanConfig`]): the list is its own
    // sign-in's, never a gateway an API-mode turn left in `settings.json`,
    // and that file is never rewritten under a turn running now.
    let (clean, env) = signin::CleanLook::for_muse(env).await?;
    let listed = model_list(&exe, &env, limit).await;
    clean.end().await;
    // Signed out since (its home left behind): nothing to list.
    let Some(result) = listed? else {
        return Ok(None);
    };
    let models = entries(&result);
    if models.is_empty() {
        return Err(format!("{harness} listed no models"));
    }
    Ok(Some(models))
}

/// `model/list` from a read-only `muse serve` started for it alone, ended
/// and reaped however the look ends. None where Muse says it is signed out
/// (its home left behind by a sign-out): its models are not this machine's
/// to offer.
async fn model_list(exe: &Path, env: &std::collections::BTreeMap<String, String>, limit: Duration) -> Result<Option<Value>, String> {
    let mut cmd = zeron_harness::process::Command::new(exe);
    zeron_harness::compose_child_path(&mut cmd, exe);
    #[cfg(unix)]
    cmd.process_group(0);
    // An inherited API key would stand in for the sign-in in Muse's home;
    // nothing updates Muse in the background.
    cmd.env_remove("META_API_KEY").env("MUSE_NO_AUTO_UPDATE", "1");
    for (key, value) in env {
        cmd.env(key, value);
    }
    cmd.args(["serve", "--disable-shell", "--disable-write", "--no-session-log"])
        .current_dir(std::env::temp_dir())
        .stdin(zeron_harness::process::Stdio::piped())
        .stdout(zeron_harness::process::Stdio::piped())
        .stderr(zeron_harness::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|why| format!("Muse could not be started: {why}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        end(&mut child, None::<zeron_harness::process::ChildStdin>).await;
        return Err("Muse's host has no stdio".to_owned());
    };
    let mut stdin = Some(stdin);
    let talk = async {
        let stdin = stdin.as_mut().expect("held until the look ends");
        let mut lines = Lines::new(stdout, MAX_LINE_BYTES);
        // The account surface is experimental in Muse Code 1.4.28, as the
        // harness's own account host asks it.
        let initialized = call(
            stdin,
            &mut lines,
            1,
            "initialize",
            json!({
                "clientInfo": { "name": "pill", "title": "pill.dev", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "requestedCapabilities": [], "experimentalApi": true },
            }),
        )
        .await?
        .map_err(|error| refused("initialize", &error))?;
        if initialized["schema"]["version"].as_u64() != Some(SCHEMA_VERSION) {
            return Err("Muse speaks an unsupported protocol version".to_owned());
        }
        write(stdin, &json!({ "jsonrpc": "2.0", "method": "initialized" })).await?;
        match call(stdin, &mut lines, 2, "account/read", json!({})).await? {
            Ok(account) if account["state"] == "loggedOut" => return Ok(None),
            Ok(_) => {}
            // A host with no account surface: its list is all there is.
            Err(error) if error["code"].as_i64() == Some(METHOD_NOT_FOUND) => {}
            Err(error) => return Err(refused("account/read", &error)),
        }
        let listed = call(stdin, &mut lines, 3, "model/list", json!({})).await?.map_err(|error| refused("model/list", &error))?;
        Ok(Some(listed))
    };
    let answer = match tokio::time::timeout(limit, talk).await {
        Ok(answer) => answer,
        Err(_) => Err(format!("Muse did not list its models within {} s", limit.as_secs().max(1))),
    };
    end(&mut child, stdin.take()).await;
    answer
}

/// How Muse Code's host is named in what goes wrong with it.
const MUSE_CODE: &str = "Muse";

/// JSON-RPC's `method not found`.
const METHOD_NOT_FOUND: i64 = -32601;

/// The most one line from the host may hold before it is given up on, as
/// the harness's own reader bounds a frame.
pub const MAX_LINE_BYTES: usize = 10 * 1024 * 1024;

fn refused(method: &str, error: &Value) -> String {
    let said = error["message"].as_str().unwrap_or("an error");
    format!("Muse refused {method}: {}", said.chars().take(200).collect::<String>())
}

/// Ends the host: its stdin closed, a moment to go, then its group killed
/// (Unix; on Windows the harness's Job ends with it); always reaped.
async fn end<W: AsyncWrite + Unpin>(child: &mut zeron_harness::process::Child, stdin: Option<W>) {
    drop(stdin);
    #[cfg(unix)]
    let group = child.id();
    if tokio::time::timeout(GRACE, child.wait()).await.is_err() {
        let _ = child.start_kill();
    }
    // Whatever it started goes with it.
    #[cfg(unix)]
    if let Some(group) = group {
        let _ = pill_platform::process::os::signal_group(group, pill_platform::process::os::Signal::Kill);
    }
    let _ = child.wait().await;
}

async fn write<W: AsyncWrite + Unpin>(stdin: &mut W, frame: &Value) -> Result<(), String> {
    write_to(stdin, frame, MUSE_CODE).await
}

/// One frame, a line of JSON, written to the host of `who`.
async fn write_to<W: AsyncWrite + Unpin>(stdin: &mut W, frame: &Value, who: &str) -> Result<(), String> {
    let mut line = serde_json::to_vec(frame).map_err(|why| why.to_string())?;
    line.push(b'\n');
    stdin.write_all(&line).await.map_err(|why| format!("{who}'s host went away: {why}"))?;
    stdin.flush().await.map_err(|why| format!("{who}'s host went away: {why}"))
}

/// The host's lines, each at most `max` bytes, read as UTF-8 with any bad
/// byte replaced: a line that grows past `max` before its end ends the look
/// at once, rather than being held whole.
struct Lines<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
    max: usize,
    /// The harness whose host it is, as its errors name it.
    who: &'static str,
}

impl<R: tokio::io::AsyncRead + Unpin> Lines<R> {
    fn new(read: R, max: usize) -> Self {
        Lines::of(read, max, MUSE_CODE)
    }

    /// [`Lines::new`], of the host of `who`.
    fn of(read: R, max: usize, who: &'static str) -> Self {
        Lines { reader: BufReader::new(read), line: Vec::new(), max, who }
    }

    /// The next line, without its end; None once the host has closed.
    async fn next(&mut self) -> Result<Option<String>, String> {
        let who = self.who;
        loop {
            let got = self.reader.fill_buf().await.map_err(|why| format!("{who}'s host could not be read: {why}"))?;
            if got.is_empty() {
                if self.line.is_empty() {
                    return Ok(None);
                }
                let line = String::from_utf8_lossy(&self.line).into_owned();
                self.line.clear();
                return Ok(Some(line));
            }
            let (part, ends) = match got.iter().position(|b| *b == b'\n') {
                Some(at) => (&got[..at], Some(at + 1)),
                None => (got, None),
            };
            if self.line.len() + part.len() > self.max {
                return Err(format!("{who}'s host sent a line longer than {} bytes", self.max));
            }
            self.line.extend_from_slice(part);
            let taken = ends.unwrap_or(part.len());
            self.reader.consume(taken);
            if ends.is_some() {
                let line = String::from_utf8_lossy(&self.line).into_owned();
                self.line.clear();
                return Ok(Some(line));
            }
        }
    }
}

/// One request, and its answer: its result, or the error the host gave.
/// What the host says meanwhile (its notifications, its own requests,
/// another id's answer) is passed over.
async fn call<R: tokio::io::AsyncRead + Unpin, W: AsyncWrite + Unpin>(stdin: &mut W, lines: &mut Lines<R>, id: u64, method: &str, params: Value) -> Result<Result<Value, Value>, String> {
    write(stdin, &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params })).await?;
    loop {
        let Some(line) = lines.next().await? else { return Err(format!("Muse's host ended before answering {method}")) };
        let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else { continue };
        if frame.get("method").is_some() || frame["id"].as_u64() != Some(id) {
            continue;
        }
        if let Some(error) = frame.get("error") {
            return Ok(Err(error.clone()));
        }
        return Ok(Ok(frame["result"].clone()));
    }
}

/// Meta's rows of a `model/list` result, as Muse Code 1.4.28's
/// `ModelCatalogEntry` says them and the harness reads them
/// (`zeron_harness::muse` catalog): a row of no provider or `meta`, by its
/// `modelId` (checked, each once); its tiers from `variants` (the complete
/// ordered set), else `reasoningEffortVariants[*].tier` where `variants` is
/// not there, else the ladder older hosts imply; known efforts alone. The
/// catalog's default first, the host's order after it.
pub fn entries(result: &Value) -> Vec<DiscoveredHarnessModel> {
    let mut out: Vec<DiscoveredHarnessModel> = Vec::new();
    for row in result["models"].as_array().into_iter().flatten() {
        if !matches!(row["providerId"].as_str(), None | Some("meta")) {
            continue;
        }
        let Ok(id) = pill_proto::api::check_model_id(row["modelId"].as_str().unwrap_or_default()) else { continue };
        if out.iter().any(|m| m.id == id) || out.len() >= pill_proto::catalog::CATALOG_MOST {
            continue;
        }
        let described: Vec<&str> = row["reasoningEffortVariants"].as_array().into_iter().flatten().filter_map(|v| v["tier"].as_str()).collect();
        let tiers: Vec<&str> = match row["variants"].as_array() {
            Some(tiers) => tiers.iter().filter_map(Value::as_str).collect(),
            None if !described.is_empty() && row["variants"].is_null() => described,
            None => FALLBACK_TIERS.to_vec(),
        };
        let limit = |key: &str| row[key].as_u64().filter(|n| *n > 0);
        out.push(DiscoveredHarnessModel {
            id,
            efforts: pill_proto::api::known_efforts(tiers),
            is_default: row["isDefault"] == true,
            default_effort: row["defaultReasoningEffort"].as_str().and_then(|tier| pill_proto::api::known_efforts([tier]).into_iter().next()),
            // Muse Code's `model/list` names no speed (service tier): not
            // known, so its turns ask none faster than `standard`.
            speeds: Vec::new(),
            context_window: limit("contextLimit"),
            max_output_tokens: limit("outputLimit"),
        });
    }
    // Stable: the default first, the host's order (newest first) after it.
    out.sort_by_key(|m| !m.is_default);
    out
}

// ------------------------------------------------------------------ Codex

/// Codex's cache of the models its sign-in was last served, in its home
/// (`$CODEX_HOME/models_cache.json`), as the Codex CLI writes it.
const CODEX_MODELS_CACHE: &str = "models_cache.json";

/// Codex's sign-in, in its shared home: the hub's grant, or its own.
const CODEX_SIGN_IN: &str = "auth.json";

/// The most of Codex's models cache that is read.
const CODEX_CACHE_MOST: u64 = 16 * 1024 * 1024;

/// How old Codex's models cache may be and still be listed: past it, what
/// it lists may be models its sign-in is no longer served.
const CODEX_CACHE_FRESH: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How far ahead of the node's clock a cache's `fetched_at` may be (another
/// clock's skew) and still be read as fresh.
const CODEX_CACHE_AHEAD: Duration = Duration::from_secs(24 * 60 * 60);

/// Codex's models ([`discover`]), from the cache it keeps in its home
/// inside the node's folder: its account's mode home's (`.modes/account`,
/// a link to the shared home's once the node has prepared that home), else
/// the shared home's. Nothing is run. None where Codex was never signed in
/// here (no home, no `auth.json` in it), has not written its cache yet (it
/// does as it runs), or wrote it more than [`CODEX_CACHE_FRESH`] ago or at
/// no time it says (`fetched_at` missing or unreadable): nothing to list,
/// as a Muse never signed in. An error where the cache cannot be read
/// within `limit`, leads out of the node's folder, is no regular file, is
/// not JSON, or lists nothing.
///
/// The disk is read on a blocking thread ([`codex_cache`]), never the
/// runtime's own; one at a time for a home ([`CodexLook`]), so a disk that
/// never answers holds one thread, not one more with each look.
async fn discover_codex(paths: &Paths, harness: &str, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let (paths, harness) = (paths.clone(), harness.to_owned());
    let Some(looking) = CodexLook::start(paths.harness_home(&harness)?) else {
        return Err("ChatGPT's models cache is still being read for an earlier look".to_owned());
    };
    let read = tokio::task::spawn_blocking(move || {
        let _looking = looking;
        codex_cache(&paths, &harness, std::time::SystemTime::now())
    });
    match tokio::time::timeout(limit, read).await {
        Ok(Ok(listed)) => listed,
        Ok(Err(why)) => Err(format!("ChatGPT's models cache could not be read: {why}")),
        Err(_) => Err(format!("ChatGPT's models cache was not read within {} s", limit.as_secs().max(1))),
    }
}

/// A look at the models cache of one Codex home, from its start until its
/// read ends, however long after the look was given up on.
struct CodexLook(PathBuf);

impl CodexLook {
    fn homes() -> std::sync::MutexGuard<'static, std::collections::HashSet<PathBuf>> {
        static HOMES: OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = OnceLock::new();
        HOMES.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// None while one of `home` still reads.
    fn start(home: PathBuf) -> Option<CodexLook> {
        // Made only where it was not there: one made and let go of would take
        // the lock again under itself, and the other's place with it.
        let new = CodexLook::homes().insert(home.clone());
        new.then(|| CodexLook(home))
    }
}

impl Drop for CodexLook {
    fn drop(&mut self) {
        CodexLook::homes().remove(&self.0);
    }
}

/// Whether the cache at `path` was found stale, or fresh again: true where
/// that is news, so it is said once.
fn stale_is_news(path: &Path, stale: bool) -> bool {
    static STALE: OnceLock<Mutex<std::collections::HashSet<PathBuf>>> = OnceLock::new();
    let mut known = STALE.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if stale { known.insert(path.to_path_buf()) } else { known.remove(path) }
}

/// [`discover_codex`]'s look, on the calling thread, its cache's age told
/// against `now`.
fn codex_cache(paths: &Paths, harness: &str, now: std::time::SystemTime) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let home = paths.harness_home(harness)?;
    if !home.is_dir() || !home.join(CODEX_SIGN_IN).is_file() {
        return Ok(None);
    }
    let account = crate::settings::mode_home(paths, harness, crate::grants::RunAuth::Account)?;
    let Some(path) = [account.join(CODEX_MODELS_CACHE), home.join(CODEX_MODELS_CACHE)].into_iter().find(|path| path.is_file()) else {
        return Ok(None);
    };
    // Never a link out of the node's folder. The file is opened where its
    // links lead, from the node's folder down through no link ([`read_most`]):
    // none put on the way since is followed.
    paths.inside(&path)?;
    let real = std::fs::canonicalize(&path).map_err(|why| format!("ChatGPT's models cache could not be read: {why}"))?;
    let data = std::fs::canonicalize(&paths.data).map_err(|why| format!("{}: {why}", paths.data.display()))?;
    let Ok(below) = real.strip_prefix(&data) else {
        return Err(format!("{} leads to {}, outside the node's folder", path.display(), real.display()));
    };
    let bytes = read_most(&data, below, CODEX_CACHE_MOST).map_err(|why| format!("ChatGPT's models cache could not be read: {why}"))?;
    let cache: Value = serde_json::from_slice(&bytes).map_err(|_| "ChatGPT's models cache is not JSON".to_owned())?;
    let stale = !codex_cache_fresh(&cache, now);
    let news = stale_is_news(&path, stale);
    if stale {
        if news {
            tracing::info!(harness, cache = %path.display(), "Codex's models cache is stale or says no time it was fetched: not listed until Codex fetches it again");
        }
        return Ok(None);
    }
    let models = codex_entries(&cache);
    if models.is_empty() {
        return Err(format!("{harness} listed no models"));
    }
    Ok(Some(models))
}

/// The regular file at `below` in the folder `root` (as it really is),
/// whole; refused past `most` bytes. It is opened a folder at a time from
/// `root`, through no link ([`pill_platform::sealed_root`]), and never waits
/// to open (a FIFO put in its place), and is read only once the handle
/// opened is known to be a regular file.
fn read_most(root: &Path, below: &Path, most: u64) -> std::io::Result<Vec<u8>> {
    use pill_platform::sealed_root::{OsSealedRoot, SealedRoot};
    use std::io::Read;
    let file = OsSealedRoot::open(root)?.open_read(below)?;
    if !file.metadata()?.file_type().is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(std::io::Error::other(format!("longer than {most} bytes")));
    }
    Ok(bytes)
}

/// Whether Codex's models cache was fetched recently enough to list
/// ([`CODEX_CACHE_FRESH`]) as `now` tells it: its `fetched_at` read
/// ([`codex_fetched_at`]), at most [`CODEX_CACHE_FRESH`] old and at most
/// [`CODEX_CACHE_AHEAD`] ahead. One that says no time, or none that reads,
/// is not.
fn codex_cache_fresh(cache: &Value, now: std::time::SystemTime) -> bool {
    let Some(fetched) = codex_fetched_at(cache) else { return false };
    match now.duration_since(fetched) {
        Ok(age) => age <= CODEX_CACHE_FRESH,
        Err(ahead) => ahead.duration() <= CODEX_CACHE_AHEAD,
    }
}

/// When Codex's models cache says it was fetched: its top-level
/// `fetched_at`, as the Codex CLI writes it (an RFC 3339 time, `chrono`'s
/// `DateTime<Utc>`), or a number of seconds since the Unix epoch (of
/// milliseconds, where it is past `1e11`). None where it is missing or
/// does not read as one.
fn codex_fetched_at(cache: &Value) -> Option<std::time::SystemTime> {
    let at = cache.as_object()?.get("fetched_at")?;
    match at {
        Value::String(text) => rfc3339(text),
        Value::Number(number) => {
            let number = number.as_f64().filter(|n| n.is_finite() && *n >= 0.0)?;
            let seconds = if number >= 1e11 { number / 1000.0 } else { number };
            std::time::UNIX_EPOCH.checked_add(Duration::try_from_secs_f64(seconds).ok()?)
        }
        _ => None,
    }
}

/// An RFC 3339 time (`2026-12-19T10:00:00Z`, `2026-12-19T10:00:00.123456789+02:00`):
/// a date, `T` (or `t`, or a space), a time with optional fraction, and `Z`
/// or an offset. None for anything else, a day that is not in its month
/// included.
fn rfc3339(text: &str) -> Option<std::time::SystemTime> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let digits = |from: usize, to: usize| digits_of(text.get(from..to)?);
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b't' | b' ') || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let month_days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1..=12 => 31,
        _ => return None,
    };
    if day < 1 || day > month_days || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut rest = text.get(19..)?;
    let mut nanos: u64 = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let count = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if count == 0 {
            return None;
        }
        for (at, digit) in fraction.bytes().take(count.min(9)).enumerate() {
            nanos += u64::from(digit - b'0') * 10u64.pow(8 - at as u32);
        }
        rest = &fraction[count..];
    }
    let offset = match rest {
        "Z" | "z" => 0,
        _ => {
            let sign = match rest.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            if rest.len() != 6 || rest.as_bytes()[3] != b':' {
                return None;
            }
            let (hours, minutes) = (digits_of(rest.get(1..3)?)?, digits_of(rest.get(4..6)?)?);
            if hours > 23 || minutes > 59 {
                return None;
            }
            sign * (hours * 3600 + minutes * 60)
        }
    };
    // Days since the epoch of a civil date (Howard Hinnant's
    // `days_from_civil`), proleptic Gregorian.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_cycle = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_cycle - 719_468;
    // A leap second reads as the second before it.
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second.min(59) - offset;
    let seconds = u64::try_from(seconds).ok()?;
    std::time::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))?.checked_add(Duration::from_nanos(nanos))
}

/// `text` as a number, where it is ASCII digits alone.
fn digits_of(text: &str) -> Option<i64> {
    (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

/// Whether a row of Codex's models is hidden from its pickers, failing
/// closed: shown only where its `visibility` is not said or is `list` (in
/// any letter case), and it is not marked hidden outright (`is_hidden`,
/// `hidden`). Any other `visibility` (`hide`, `hidden`, `none`, one Codex
/// adds later, a value that is no string) hides it.
fn codex_hidden(row: &Value) -> bool {
    pill_proto::api::codex_model_hidden(row)
}

/// The rows of Codex's models cache, as the Codex CLI writes it (`{
/// "fetched_at", "etag", "client_version", "models": [..] }`, each row as
/// Codex's `/models` says it) and as the hub reads the same rows off
/// `/models` (`quota::discover::from_codex`): the rows of `models` (else
/// `data`, else a list that is the whole), each by its `slug` (else `id`,
/// else `model`), checked and each once; one hidden from Codex's pickers
/// (`codex_hidden`) left out. Its efforts from
/// `supported_reasoning_levels` (each `{ "effort": .. }` or a bare name),
/// known ones alone; the effort it runs at, `default_reasoning_level`; its
/// window and most output, `context_window` and `max_output_tokens`. The
/// default: the row marked so (`is_default`), else the one Codex's picker
/// puts first (the least `priority`, the first listed of those; with no
/// priority said, the first listed), first; the cache's order after it.
pub fn codex_entries(cache: &Value) -> Vec<DiscoveredHarnessModel> {
    let rows = cache.as_array().or_else(|| cache["models"].as_array()).or_else(|| cache["data"].as_array());
    let mut out: Vec<DiscoveredHarnessModel> = Vec::new();
    // The least priority said, and where in `out` its row is.
    let mut least: Option<(i64, usize)> = None;
    for row in rows.into_iter().flatten() {
        if codex_hidden(row) {
            continue;
        }
        let Some(id) = ["slug", "id", "model"].iter().find_map(|key| row[*key].as_str()).and_then(|id| pill_proto::api::check_model_id(id).ok()) else { continue };
        if out.iter().any(|m| m.id == id) || out.len() >= pill_proto::catalog::CATALOG_MOST {
            continue;
        }
        let levels = ["supported_reasoning_levels", "supportedReasoningEfforts", "supported_reasoning_efforts"].iter().find_map(|key| row[*key].as_array());
        let said: Vec<&str> = levels.into_iter().flatten().filter_map(|level| level.as_str().or_else(|| ["effort", "reasoningEffort", "reasoning_effort"].iter().find_map(|key| level[*key].as_str()))).collect();
        let default_effort = ["default_reasoning_level", "defaultReasoningEffort", "default_reasoning_effort"]
            .iter()
            .find_map(|key| row[*key].as_str())
            .and_then(|effort| pill_proto::api::known_efforts([effort]).into_iter().next());
        let limit = |keys: &[&str]| keys.iter().find_map(|key| row[*key].as_u64().filter(|n| *n > 0));
        if let Some(priority) = row["priority"].as_i64()
            && least.is_none_or(|(there, _)| priority < there)
        {
            least = Some((priority, out.len()));
        }
        out.push(DiscoveredHarnessModel {
            id,
            efforts: pill_proto::api::known_efforts(said),
            is_default: row["is_default"] == true || row["isDefault"] == true,
            default_effort,
            // Its speeds stay the sign-in's own look's (the hub's, from
            // `/models`): none listed here keeps them.
            speeds: Vec::new(),
            context_window: limit(&["context_window", "max_context_window", "contextWindow"]),
            max_output_tokens: limit(&["max_output_tokens", "maxOutputTokens"]),
        });
    }
    if !out.iter().any(|m| m.is_default)
        && let Some(first) = out.get_mut(least.map_or(0, |(_, at)| at))
    {
        first.is_default = true;
    }
    one_default_first(out)
}

/// `models` with one default alone (the first marked), first; their order
/// after it.
fn one_default_first(mut models: Vec<DiscoveredHarnessModel>) -> Vec<DiscoveredHarnessModel> {
    let mut marked = false;
    for model in &mut models {
        model.is_default &= !marked;
        marked |= model.is_default;
    }
    models.sort_by_key(|m| !m.is_default);
    models
}

// ------------------------------------------------------------ Claude Code

/// How Claude Code's host is named in what goes wrong with it.
const CLAUDE_CODE: &str = "Claude";

/// Claude Code's sign-in in its config folder, as the hub's grant writes it
/// (`claudeAiOauth`).
const CLAUDE_CREDENTIALS: &str = ".credentials.json";

/// The id a look's `initialize` control request is asked under.
const CLAUDE_PROBE_ID: &str = "pill-harness-models";

/// What `claude` is started with to answer `initialize` and nothing else,
/// as the harness's own catalog probe starts it (`zeron_harness::claude`,
/// `--print` over stream-json, `--verbose` its CLI requires beside them) and
/// as a read-only consult keeps it apart (the home's own settings alone, no
/// MCP server, no slash command, no session written); no hook or helper of
/// any settings' beside it, and nothing its home's state file says of where its
/// requests go or who signs them ([`look_settings`]).
/// It is never sent a prompt: nothing is spent.
const CLAUDE_ARGS: &[&str] = &[
    "--print",
    "--input-format",
    "stream-json",
    "--output-format",
    "stream-json",
    "--verbose",
    "--setting-sources",
    "user",
    "--mcp-config",
    r#"{"mcpServers":{}}"#,
    "--disable-slash-commands",
    "--no-session-persistence",
];

/// The node's own variables a look never hands Claude Code: a key, token or
/// provider that would stand in for the sign-in in its home, a model that
/// would stand in for its own, another folder's sign-in store; and the
/// markers a Claude Code session leaves in its children's environment (as
/// `zeron_harness::process` drops them from every Claude it starts), which
/// would make the look's `claude` believe it is nested in that session:
/// report to its socket, IDE port and session id, take its effort.
const CLAUDE_DROPPED: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_USE_ANTHROPIC_AWS",
    "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
    "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_USE_GATEWAY_AUTH",
    "AWS_BEARER_TOKEN_BEDROCK",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_AWS_API_KEY",
    "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST",
    "CLAUDE_SECURESTORAGE_CONFIG_DIR",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "CLAUDECODE",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_SSE_PORT",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "CLAUDE_AGENT_SDK_VERSION",
];

/// The beginnings of the node's own variables a look never hands Claude
/// Code, whatever follows: a session's messaging socket and token, and any
/// other of its messaging markers.
const CLAUDE_DROPPED_PREFIXES: &[&str] = &["CLAUDE_CODE_MESSAGING_"];

/// The variables a look's `claude` is not given of `inherited` (the node's
/// own): every one of [`CLAUDE_DROPPED`], and each of `inherited` that
/// begins as one of [`CLAUDE_DROPPED_PREFIXES`] does.
fn claude_dropped(inherited: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let mut dropped: Vec<std::ffi::OsString> = CLAUDE_DROPPED.iter().map(|name| std::ffi::OsString::from(*name)).collect();
    for name in inherited {
        if CLAUDE_DROPPED_PREFIXES.iter().any(|prefix| name.to_string_lossy().starts_with(prefix)) && !dropped.contains(&name) {
            dropped.push(name);
        }
    }
    dropped
}

/// The least time between two of this process's `claude` looks
/// ([`ProbeGate`]).
pub const CLAUDE_PROBE_EVERY: Duration = Duration::from_secs(5 * 60);

/// When this process last started a `claude` for a look, what that look
/// listed, and whether Claude Code was signed in since: a look within
/// [`CLAUDE_PROBE_EVERY`] of the last starts none (a welcome, a reconnect
/// and a settings change close together each start no CLI), and gives the
/// list the last one gave for the same config folder and sign-in, as
/// reported, or nothing. A fresh sign-in ([`harness_signed_in`]) lets the next look
/// start one at once.
#[derive(Default)]
struct ProbeGate {
    state: Mutex<ProbeState>,
}

#[derive(Default)]
struct ProbeState {
    /// When the last `claude` was started for a look.
    last: Option<std::time::Instant>,
    /// What the last look that worked listed, and the folders it was of.
    listed: Option<(PathBuf, PathBuf, Vec<DiscoveredHarnessModel>)>,
    /// Claude Code was signed in since: the next look is not held back.
    signed_in: bool,
}

impl ProbeGate {
    fn lock(&self) -> std::sync::MutexGuard<'_, ProbeState> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether a look may start a `claude` at `now`; if it may, it is
    /// counted as started. Otherwise, the list the last look gave for the
    /// config folder and the sign-in's (the same one, unless another is named
    /// for it), if any: neither another home's nor another account's.
    fn take(&self, now: std::time::Instant, (config, sign_in): (&Path, &Path)) -> Result<(), Option<Vec<DiscoveredHarnessModel>>> {
        let mut state = self.lock();
        let held = state.last.is_some_and(|last| now.saturating_duration_since(last) < CLAUDE_PROBE_EVERY);
        if held && !state.signed_in {
            return Err(state.listed.as_ref().filter(|(at, signed_in_at, _)| at == config && signed_in_at == sign_in).map(|(_, _, models)| models.clone()));
        }
        state.signed_in = false;
        state.last = Some(now);
        Ok(())
    }

    /// What a look that worked listed, for those folders.
    fn listed(&self, (config, sign_in): (&Path, &Path), models: &[DiscoveredHarnessModel]) {
        self.lock().listed = Some((config.to_path_buf(), sign_in.to_path_buf(), models.to_vec()));
    }
}

/// This process's [`ProbeGate`].
fn claude_probes() -> &'static ProbeGate {
    static GATE: OnceLock<ProbeGate> = OnceLock::new();
    GATE.get_or_init(ProbeGate::default)
}

/// `harness` was signed in on this machine from the app: where it is Claude
/// Code, its next look starts a `claude` however recent the last one.
pub fn harness_signed_in(harness: &str) {
    if pill_proto::api::harness_id(harness) == "claude-code" {
        claude_probes().lock().signed_in = true;
    }
}

/// What a look sets, as a run's table does and the harness's probe: no
/// traffic a turn does not need, no IDE, no update; and no file attached for
/// an `@/path`, as on every launch.
const CLAUDE_QUIET: &[(&str, &str)] = &[
    ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1"),
    ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ("DISABLE_TELEMETRY", "1"),
    ("DISABLE_ERROR_REPORTING", "1"),
    ("DO_NOT_TRACK", "1"),
    ("DISABLE_AUTOUPDATER", "1"),
    ("CLAUDE_CODE_DISABLE_OFFICIAL_MARKETPLACE_AUTOINSTALL", "1"),
    ("CLAUDE_CODE_AUTO_CONNECT_IDE", "0"),
    ("CLAUDE_CODE_IDE_SKIP_AUTO_INSTALL", "1"),
];

/// Claude Code's models ([`discover`]): its `initialize` control request,
/// answered by a short-lived `claude` in its home inside the node's folder
/// with that home's variables alone ([`signin::cli_env`]). None where its
/// table names no home, its home was never made, it is not signed in there
/// (no grant of the hub's held, no `claudeAiOauth` in the credentials of the
/// folder its sign-in is in, [`zeron_harness::claude::sign_in_dir`]), or it
/// is not installed: nothing run. Within [`CLAUDE_PROBE_EVERY`] of this
/// process's last `claude` look, none is started: the list that look gave
/// for the same folders, as reported, or none ([`ProbeGate`]). An
/// error where it could not be asked, did not answer within `limit`, or
/// listed nothing.
async fn discover_claude(settings: &Settings, paths: &Paths, harness: &str, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let managed = zeron_harness::claude::refresh_lock::administrators_env();
    discover_claude_with(settings, paths, harness, limit, claude_probes(), &managed).await
}

/// [`discover_claude`], held back by `gate`, where an administrator's
/// settings say `managed` of where its sign-in is.
async fn discover_claude_with(settings: &Settings, paths: &Paths, harness: &str, limit: Duration, gate: &ProbeGate, managed: &std::collections::BTreeMap<String, String>) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
    let home = paths.harness_home(harness)?;
    if !home.is_dir() {
        return Ok(None);
    }
    let Some(table) = crate::settings::for_harness(settings, harness).filter(|table| table.home.is_some()) else {
        return Ok(None);
    };
    let env = signin::cli_env(settings, harness, paths, false).map_err(|why| format!("{why:#}"))?;
    let config = env.get("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join(".claude"));
    // Where the look's `claude` has its sign-in, and not `config` where an
    // administrator, or its home's variables or settings, name another.
    let dropped = claude_dropped(std::env::vars_os().map(|(name, _)| name));
    let sign_in = zeron_harness::claude::sign_in_dir_over(managed, &look_env(&env, &config, &dropped));
    if !claude_signed_in(paths, harness, &sign_in) {
        return Ok(None);
    }
    let Some(exe) = table.setup.as_ref().and_then(crate::setup::find) else {
        return Ok(None);
    };
    if let Err(listed) = gate.take(std::time::Instant::now(), (&config, &sign_in)) {
        return Ok(listed);
    }
    let answer = claude_initialize(&exe, &env, &config, limit).await?;
    let models = claude_entries(&answer);
    if models.is_empty() {
        return Err(format!("{harness} listed no models"));
    }
    gate.listed((&config, &sign_in), &models);
    Ok(Some(models))
}

/// Whether Claude Code is signed in in its home: the hub's grant held, or a
/// `claudeAiOauth` with an access token in the credentials in `sign_in`, the
/// folder its sign-in is in.
fn claude_signed_in(paths: &Paths, harness: &str, sign_in: &Path) -> bool {
    if crate::grants::account_name(paths, harness).is_some() {
        return true;
    }
    let Ok(text) = std::fs::read_to_string(sign_in.join(CLAUDE_CREDENTIALS)) else { return false };
    serde_json::from_str::<Value>(&text).is_ok_and(|whole| whole["claudeAiOauth"]["accessToken"].as_str().is_some_and(|token| !token.trim().is_empty()))
}

/// An administrator's `managed-mcp.json`, where Claude Code reads it: while
/// it is there the CLI refuses `--strict-mcp-config` and exits, and keeps
/// every other MCP server out on its own (as `zeron_harness::claude` reads it).
fn managed_mcp_config() -> bool {
    let path = if cfg!(target_os = "macos") {
        "/Library/Application Support/ClaudeCode/managed-mcp.json"
    } else if cfg!(windows) {
        r"C:\Program Files\ClaudeCode\managed-mcp.json"
    } else {
        "/etc/claude-code/managed-mcp.json"
    };
    Path::new(path).is_file()
}

/// An empty folder of one look's own, that no one else may write in, gone
/// with it: never the shared temporary folder itself, where anyone on the
/// machine may leave a `.claude` for it to read.
struct LookFolder(PathBuf);

impl LookFolder {
    fn new() -> std::io::Result<LookFolder> {
        let at = std::env::temp_dir().join(format!("pill-claude-look-{}", uuid::Uuid::new_v4().simple()));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut dir = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut dir, 0o700);
        // Refused where anything is there already, a link too.
        dir.create(&at)?;
        Ok(LookFolder(at))
    }
}

impl Drop for LookFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The environment a look's `claude` with `env` and `config` goes by, over
/// this process's without what is `dropped` of it.
fn look_env(env: &std::collections::BTreeMap<String, String>, config: &Path, dropped: &[std::ffi::OsString]) -> std::collections::BTreeMap<String, String> {
    let mut own = env.clone();
    own.insert("CLAUDE_CONFIG_DIR".to_owned(), config.to_string_lossy().into_owned());
    own.insert(zeron_harness::SCRUB_ENV.to_owned(), dropped.iter().map(|name| name.to_string_lossy()).collect::<Vec<_>>().join("\n"));
    own
}

/// What a look's `claude` with `env` and `config` is launched with, over what
/// its home's state file says, and in a config folder of its own, so that no
/// organization's settings planted in `config` are gone by
/// ([`zeron_harness::claude::LookSettings`]): of its environment
/// ([`look_env`]).
fn look_settings(env: &std::collections::BTreeMap<String, String>, config: &Path, dropped: &[std::ffi::OsString]) -> Result<zeron_harness::claude::LookSettings, String> {
    zeron_harness::claude::LookSettings::new(&look_env(env, config, dropped)).map_err(|why| format!("Claude's settings for a look could not be written: {why}"))
}

/// The answer to `initialize` (the `control_response`'s `response`) from a
/// `claude` started for it alone ([`CLAUDE_ARGS`]) with `config` as its
/// `CLAUDE_CONFIG_DIR`, sent that one request and nothing else, ended and
/// reaped however the look ends ([`end_claude`]).
async fn claude_initialize(exe: &Path, env: &std::collections::BTreeMap<String, String>, config: &Path, limit: Duration) -> Result<Value, String> {
    let mut cmd = zeron_harness::process::Command::new(exe);
    zeron_harness::compose_child_path(&mut cmd, exe);
    #[cfg(unix)]
    cmd.process_group(0);
    let dropped = claude_dropped(std::env::vars_os().map(|(name, _)| name));
    for name in &dropped {
        cmd.env_remove(name);
    }
    for (key, value) in env {
        cmd.env(key, value);
    }
    // After its home's own variables, which turn none of these back on.
    for (name, value) in CLAUDE_QUIET {
        cmd.env(name, value);
    }
    // Its home's config folder, said outright. Its settings say that one of
    // its sign-in alone, but where another is named for it (an
    // administrator's, its home's), and give it a config folder of its own,
    // where nothing is planted ([`look_settings`]). Its refresh lock is
    // where they say its sign-in is, and that is what the look settles on.
    cmd.env("CLAUDE_CONFIG_DIR", config);
    cmd.args(CLAUDE_ARGS);
    // Kept until it has ended, as it may read them until then.
    let settings = look_settings(env, config, &dropped)?;
    settings.apply(&mut cmd);
    if !managed_mcp_config() {
        cmd.arg("--strict-mcp-config");
    }
    let folder = LookFolder::new().map_err(|why| format!("no folder to start Claude in could be made: {why}"))?;
    cmd.current_dir(&folder.0)
        .stdin(zeron_harness::process::Stdio::piped())
        .stdout(zeron_harness::process::Stdio::piped())
        .stderr(zeron_harness::process::Stdio::null())
        .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|why| format!("Claude could not be started: {why}"))?;
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        end_claude(&mut child, None, None, settings.lock_dir()).await;
        return Err("Claude's host has no stdio".to_owned());
    };
    let mut stdin = Some(stdin);
    let mut lines = Lines::of(stdout, MAX_LINE_BYTES, CLAUDE_CODE);
    let talk = async {
        let stdin = stdin.as_mut().expect("held until the look ends");
        let request = json!({ "type": "control_request", "request_id": CLAUDE_PROBE_ID, "request": { "subtype": "initialize" } });
        write_to(stdin, &request, CLAUDE_CODE).await?;
        loop {
            let Some(line) = lines.next().await? else { return Err("Claude ended before answering initialize".to_owned()) };
            let Ok(frame) = serde_json::from_str::<Value>(line.trim()) else { continue };
            // What it says meanwhile (its own requests, anything else) is
            // passed over.
            if frame["type"] != "control_response" || frame["response"]["request_id"] != CLAUDE_PROBE_ID {
                continue;
            }
            let response = &frame["response"];
            if response["subtype"] == "error" {
                let said = response["error"].as_str().unwrap_or("an error");
                return Err(format!("Claude refused initialize: {}", said.chars().take(200).collect::<String>()));
            }
            return Ok(response.clone());
        }
    };
    let answer = match tokio::time::timeout(limit, talk).await {
        Ok(answer) => answer,
        Err(_) => Err(format!("Claude did not list its models within {} s", limit.as_secs().max(1))),
    };
    end_claude(&mut child, stdin.take(), Some(lines), settings.lock_dir()).await;
    answer
}

/// Ends a look's `claude` without ever killing it mid-renewal of its
/// sign-in, and reaps it. A Claude.ai refresh token is single-use: a
/// `claude` killed between posting it and saving the pair it got back
/// leaves the sign-in in `lock_dir`, the folder it is in
/// (`LookSettings::lock_dir`), spent (`zeron_harness::claude::refresh_lock`).
///
/// Its stdout is read and dropped from the answer on until it is reaped
/// (and a moment after), so a `claude` that goes on writing never stalls on
/// a full pipe, nor dies of a closed one, while it saves. While it has not
/// exited, a renewal in flight (its refresh lock held and live) is waited
/// out ([`refresh_lock::settle`], at most `SETTLE_MAX`) with its stdin
/// still open; then its stdin is closed, which ends it; and only where it
/// has not ended within [`GRACE`] is a renewal begun since waited out again
/// and its group killed.
///
/// The look does not take the refresh lock itself
/// ([`refresh_lock::RefreshLock`]) across the `claude` it starts: that is
/// the CLI's own lock between processes, and while it is held no CLI
/// renews (each retries until it can take it). Held by the look, the very
/// `claude` it started would wait on it to renew an expired sign-in before
/// it answers, until the look gave up and ended it; and every turn of
/// Claude Code in the same home would wait on a look to renew its own.
/// Waiting out a live holder before each signal keeps the renewal whole
/// without either.
///
/// [`refresh_lock::settle`]: zeron_harness::claude::refresh_lock::settle
/// [`refresh_lock::RefreshLock`]: zeron_harness::claude::refresh_lock::RefreshLock
async fn end_claude(child: &mut zeron_harness::process::Child, stdin: Option<zeron_harness::process::ChildStdin>, lines: Option<Lines<zeron_harness::process::ChildStdout>>, lock_dir: &Path) {
    use zeron_harness::claude::refresh_lock;
    let mut draining = lines.map(|lines| tokio::spawn(drain_lines(lines)));
    #[cfg(unix)]
    let group = child.id();
    if matches!(child.try_wait(), Ok(None)) {
        refresh_lock::settle(lock_dir, refresh_lock::SETTLE_MAX).await;
    }
    drop(stdin);
    if tokio::time::timeout(GRACE, child.wait()).await.is_err() {
        // Still there with its input closed: a renewal it began since is
        // waited out before it is killed.
        refresh_lock::settle(lock_dir, refresh_lock::SETTLE_MAX).await;
        let _ = child.start_kill();
    }
    // Whatever it started goes with it.
    #[cfg(unix)]
    if let Some(group) = group {
        let _ = pill_platform::process::os::signal_group(group, pill_platform::process::os::Signal::Kill);
    }
    let _ = child.wait().await;
    // Its stdout ends as it is reaped, unless something of its own keeps it
    // open elsewhere: then it is let go.
    if let Some(draining) = draining.as_mut()
        && tokio::time::timeout(GRACE, &mut *draining).await.is_err()
    {
        draining.abort();
    }
}

/// Reads what is left of `lines` to its end, keeping none of it.
async fn drain_lines<R: tokio::io::AsyncRead + Unpin>(lines: Lines<R>) {
    let mut reader = lines.reader;
    let _ = tokio::io::copy_buf(&mut reader, &mut tokio::io::sink()).await;
}

/// The names Claude Code lists a model under beside its id (`default`,
/// `opus`, ..): never an id of a model.
fn claude_alias(id: &str) -> bool {
    matches!(id, "default" | "opus" | "sonnet" | "haiku" | "fable" | "opusplan")
}

/// The models of Claude Code's answer to `initialize` (the
/// `control_response`'s `response`: `{ "subtype", "request_id",
/// "response": { "models": [..] } }`, or its inner `response` alone), as
/// the harness's catalog reads them (`zeron_harness::claude` catalog, a
/// real answer of CLI 2.1.322 in its test data): each row by its
/// `resolvedModel`, else its `value`, a long-context `[1m]` folded into its
/// model, an alias (`default`, `opus`, ..) that names none passed over,
/// checked and each once. Its efforts from `supportedEffortLevels`, known
/// ones alone. The row of `value` `default` names the default, first; the
/// CLI's order after it. Claude Code says no window, no most output and no
/// effort it runs at.
pub fn claude_entries(answer: &Value) -> Vec<DiscoveredHarnessModel> {
    let rows = answer["response"]["models"].as_array().or_else(|| answer["models"].as_array());
    let text = |row: &Value, key: &str| row[key].as_str().map(str::trim).filter(|said| !said.is_empty()).map(str::to_owned);
    let mut out: Vec<DiscoveredHarnessModel> = Vec::new();
    for row in rows.into_iter().flatten() {
        let Some(said) = text(row, "resolvedModel").or_else(|| text(row, "value")) else { continue };
        let said = said.strip_suffix("[1m]").unwrap_or(&said);
        if claude_alias(said) {
            continue;
        }
        let Ok(id) = pill_proto::api::check_model_id(said) else { continue };
        let is_default = text(row, "value").as_deref() == Some("default");
        let efforts = pill_proto::api::known_efforts(row["supportedEffortLevels"].as_array().into_iter().flatten().filter_map(Value::as_str));
        if let Some(there) = out.iter_mut().find(|m| m.id == id) {
            there.is_default |= is_default;
            if there.efforts.is_empty() {
                there.efforts = efforts;
            }
            continue;
        }
        if out.len() >= pill_proto::catalog::CATALOG_MOST {
            continue;
        }
        out.push(DiscoveredHarnessModel { id, efforts, is_default, default_effort: None, speeds: Vec::new(), context_window: None, max_output_tokens: None });
    }
    one_default_first(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use pill_proto::wire::HarnessSettings;

    const ALL: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];

    /// Muse Code 1.4.28's `model/list`, as it answered on a signed-in Mac.
    fn live() -> Value {
        let row = |id: &str, default: bool, variants: &[&str]| {
            json!({ "modelId": id, "providerId": "meta", "displayLabel": id, "isDefault": default, "variants": variants, "defaultReasoningEffort": "high", "contextLimit": 1_007_997, "outputLimit": 128_000 })
        };
        json!({ "models": [
            row("muse-wonder-1.0", true, ALL),
            row("muse-wonder-full-1.0", false, ALL),
            row("muse-ember-1.1", false, ALL),
            row("muse-ember-1.0", false, ALL),
            row("muse-spark-1.3", false, ALL),
            row("muse-spark-1.2", false, &ALL[..5]),
        ]})
    }

    #[test]
    fn muse_code_1_4_28s_list_is_read_as_the_harness_reads_it() {
        let models = entries(&live());
        assert_eq!(
            models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
            ["muse-wonder-1.0", "muse-wonder-full-1.0", "muse-ember-1.1", "muse-ember-1.0", "muse-spark-1.3", "muse-spark-1.2"]
        );
        let wonder = &models[0];
        assert!(wonder.is_default);
        assert_eq!(wonder.efforts, ALL);
        assert_eq!(wonder.default_effort.as_deref(), Some("high"));
        assert_eq!((wonder.context_window, wonder.max_output_tokens), (Some(1_007_997), Some(128_000)));
        assert_eq!(models[5].efforts, &ALL[..5]);
        assert!(models[1..].iter().all(|m| !m.is_default));
    }

    #[test]
    fn other_providers_repeats_and_bad_ids_are_passed_over_and_the_default_goes_first() {
        let models = entries(&json!({ "models": [
            { "modelId": "muse-spark-1.3", "providerId": "meta", "variants": ["low", "high", "turbo"] },
            { "modelId": "other", "providerId": "elsewhere" },
            { "modelId": "muse-spark-1.2", "isDefault": true, "variants": "unknown", "contextLimit": 0 },
            { "modelId": "muse-spark-1.3", "providerId": "meta", "variants": ["max"] },
            { "modelId": "has space", "providerId": "meta" },
            { "modelId": "   " },
            { "modelId": "muse-ember-1.0", "reasoningEffortVariants": [{ "tier": "medium" }, { "tier": "xhigh" }] },
        ]}));
        assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["muse-spark-1.2", "muse-spark-1.3", "muse-ember-1.0"]);
        assert_eq!(models[0].efforts, FALLBACK_TIERS, "`unknown`: the ladder older hosts imply");
        assert_eq!(models[0].context_window, None);
        assert_eq!(models[1].efforts, ["low", "high"]);
        assert_eq!(models[2].efforts, ["medium", "xhigh"], "described tiers where no `variants` is sent");
        assert!(entries(&json!({})).is_empty());
        assert!(entries(&json!({ "models": "nope" })).is_empty());
    }

    #[cfg(unix)]
    fn muse() -> HarnessSettings {
        let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/muse.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// The stand-in for Muse's host in a folder of its own, a node's folder
    /// that holds nothing yet, and the settings that run it as Muse.
    #[cfg(unix)]
    struct Machine {
        dir: std::path::PathBuf,
        data: std::path::PathBuf,
        paths: Paths,
        settings: Settings,
    }

    #[cfg(unix)]
    impl Machine {
        fn new(name: &str) -> Machine {
            let dir = std::env::temp_dir().join(format!("pill-harness-models-{name}-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(dir.join("bin")).unwrap();
            let exe = dir.join("bin/muse");
            crate::test_files::write_executable(&exe, std::fs::read(crate::test_files::source("tests/fixtures/stand-in-muse.py")).unwrap());
            let mut table = muse();
            table.setup.as_mut().unwrap().command = exe.to_string_lossy().into_owned();
            let data = dir.join("node");
            Machine { paths: Paths::with_home(&data, dir.join("realhome")), settings: Settings { harnesses: vec![table], ..Settings::default() }, data, dir }
        }

        /// Muse's home inside the node's folder made, as a sign-in leaves it,
        /// with no login in it: as a sign-out leaves it.
        fn signed_out_home(&self) {
            std::fs::create_dir_all(self.data.join("homes/muse/xdg/config/muse")).unwrap();
        }

        /// Muse signed in here: its home made, its login in it.
        fn signed_in(&self) {
            self.signed_out_home();
            std::fs::write(self.data.join("homes/muse/xdg/config/muse/auth.json"), r#"{"label":"a@example.com"}"#).unwrap();
        }

        /// Whether the stand-in run last is gone.
        fn last_host_gone(&self) -> bool {
            let pid: i32 = self.log("pid.log").last().unwrap().parse().unwrap();
            // SAFETY: signal 0 only asks whether the stand-in still runs.
            unsafe { libc::kill(pid, 0) != 0 }
        }

        fn bin(&self, file: &str) -> std::path::PathBuf {
            self.dir.join("bin").join(file)
        }

        fn log(&self, file: &str) -> Vec<String> {
            std::fs::read_to_string(self.bin(file)).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        async fn look(&self, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
            discover(&self.settings, &self.paths, "Muse Code", limit).await
        }
    }

    #[cfg(unix)]
    impl Drop for Machine {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Muse's look waits on a grant being written off the runtime's threads.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_look_at_muse_waits_on_a_grants_write_off_the_runtime() {
        let machine = Machine::new("lock");
        machine.signed_out_home();
        let (settings, paths) = (machine.settings.clone(), machine.paths.clone());
        let (began, lock) = (std::time::Instant::now(), crate::grants::write_lock_held_elsewhere(Duration::from_secs(20)));
        let look = tokio::spawn(async move { discover(&settings, &paths, "muse", LOOK_LASTS).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(began.elapsed() < Duration::from_secs(10), "the runtime waited on the lock");
        assert!(!look.is_finished());
        drop(lock);
        assert_eq!(look.await.unwrap(), Ok(None), "signed out");
    }

    /// Never signed in here, or not installed: nothing run, nothing made,
    /// the person's own Muse never looked at.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_muse_never_signed_in_here_or_not_installed_runs_and_makes_nothing() {
        let machine = Machine::new("never");
        assert_eq!(machine.look(LOOK_LASTS).await, Ok(None));
        assert!(!machine.data.exists(), "nothing made in the node's folder");
        assert!(machine.log("spawns.log").is_empty(), "Muse was not run");
        assert!(!machine.dir.join("realhome").exists());
        machine.signed_in();
        let mut gone = machine.settings.clone();
        gone.harnesses[0].setup.as_mut().unwrap().command = machine.bin("not-muse").to_string_lossy().into_owned();
        assert_eq!(discover(&gone, &machine.paths, "muse", LOOK_LASTS).await, Ok(None));
        assert_eq!(discover(&machine.settings, &machine.paths, "codex", LOOK_LASTS).await, Ok(None), "Codex was never signed in here");
        assert!(machine.log("spawns.log").is_empty());
    }

    /// Signed in: the read-only host lists Muse's models in its home's
    /// variables, an inherited API key dropped, and is gone after.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_signed_in_muse_lists_its_models_from_a_read_only_host_in_its_own_home() {
        let machine = Machine::new("list");
        machine.signed_in();
        let models = machine.look(LOOK_LASTS).await.expect("listed").expect("signed in here");
        assert_eq!(models.len(), 6);
        assert_eq!(models[0].id, "muse-wonder-1.0");
        assert!(models[0].is_default);
        let runs = machine.log("spawns.log");
        assert_eq!(runs.len(), 1, "one host, for one look");
        assert!(Path::new(&runs[0]).starts_with(machine.data.join("homes/muse")), "{runs:?}");
        assert_eq!(machine.log("args.log"), ["serve --disable-shell --disable-write --no-session-log"]);
        assert_eq!(machine.log("api_key.log"), ["none"], "no inherited META_API_KEY");
        assert!(!machine.dir.join("realhome").exists());
    }

    /// An API-mode turn left Muse's `settings.json` naming the gateway (and
    /// one runs now, reading it): the look runs in a clean config root of
    /// its own, its login carried in, never that file, which it leaves as
    /// it was; the clean root is gone after.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_look_never_reads_or_writes_an_api_mode_settings_file() {
        let machine = Machine::new("api-mode");
        machine.signed_in();
        let config = machine.data.join("homes/muse/xdg/config");
        let api_mode = "{\n  \"schema_version\": 1,\n  \"endpoint_transport\": {\n    \"base_url\": \"http://127.0.0.1:9/gw/v1\",\n    \"auth\": \"bearer\"\n  }\n}\n";
        std::fs::write(config.join("muse/settings.json"), api_mode).unwrap();
        let models = machine.look(LOOK_LASTS).await.expect("listed").expect("signed in here");
        assert_eq!(models.len(), 6);
        let runs = machine.log("spawns.log");
        assert_eq!(runs.len(), 1);
        let ran_in = Path::new(&runs[0]);
        assert_ne!(ran_in, config, "never the home's own config root");
        assert!(ran_in.starts_with(machine.data.join("homes/muse/xdg")), "{runs:?}");
        assert!(!ran_in.exists(), "the clean root is gone after");
        assert_eq!(std::fs::read_to_string(config.join("muse/settings.json")).unwrap(), api_mode, "the turn's file as it was");
        assert_eq!(std::fs::read_to_string(config.join("muse/auth.json")).unwrap(), r#"{"label":"a@example.com"}"#);
        assert_eq!(machine.log("api_key.log"), ["none"]);
        let left: Vec<_> = std::fs::read_dir(machine.data.join("homes/muse/xdg")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with(".config-clean")).collect();
        assert!(left.is_empty(), "{left:?}");
    }

    /// A host that never answers is ended in time, and reaped; one that
    /// lists nothing, or refuses, is an error and sends nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_host_that_hangs_is_ended_in_time_and_an_empty_list_is_an_error() {
        let machine = Machine::new("hang");
        machine.signed_in();
        std::fs::write(machine.bin("hang_models"), "").unwrap();
        let began = std::time::Instant::now();
        let why = machine.look(Duration::from_millis(800)).await.expect_err("it never answered");
        assert!(why.contains("within"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(10), "ended in time: {:?}", began.elapsed());
        assert!(machine.last_host_gone(), "the host is gone");
        std::fs::remove_file(machine.bin("hang_models")).unwrap();
        std::fs::write(machine.bin("models.json"), r#"{"models":[]}"#).unwrap();
        assert!(machine.look(LOOK_LASTS).await.is_err());
        std::fs::write(machine.bin("models.json"), r#"{"models":[{"modelId":"other","providerId":"elsewhere"}]}"#).unwrap();
        assert!(machine.look(LOOK_LASTS).await.is_err());
    }

    /// A home a sign-out left behind lists nothing: Muse says it is signed
    /// out, and its models are never asked for.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_home_left_by_a_sign_out_lists_nothing() {
        let machine = Machine::new("signed-out");
        machine.signed_out_home();
        assert_eq!(machine.look(LOOK_LASTS).await, Ok(None));
        assert_eq!(machine.log("spawns.log").len(), 1, "Muse was asked how it stands");
        assert_eq!(machine.log("methods.log"), ["initialize", "account/read"], "never `model/list`");
        assert!(machine.last_host_gone());
        // A host with no account surface: its list is all there is.
        std::fs::write(machine.bin("no_account"), "").unwrap();
        let models = machine.look(LOOK_LASTS).await.expect("listed").expect("listed with no account surface");
        assert_eq!(models.len(), 6);
    }

    /// A line past the bound ends the look at once, and the host with it;
    /// a byte that is no UTF-8 is read as a stand-in character.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_line_past_the_bound_ends_the_look_and_a_bad_byte_does_not() {
        let machine = Machine::new("huge");
        machine.signed_in();
        std::fs::write(machine.bin("huge_line"), "").unwrap();
        let began = std::time::Instant::now();
        let why = machine.look(LOOK_LASTS).await.expect_err("a line past the bound");
        assert!(why.contains("longer than"), "{why}");
        assert!(began.elapsed() < LOOK_LASTS, "not waited out: {:?}", began.elapsed());
        assert!(machine.last_host_gone(), "the host is gone");
        std::fs::remove_file(machine.bin("huge_line")).unwrap();
        std::fs::write(machine.bin("bad_byte"), "").unwrap();
        let models = machine.look(LOOK_LASTS).await.expect("listed").expect("signed in");
        assert_eq!(models.len(), 6);
    }

    #[tokio::test]
    async fn lines_are_bounded_and_read_lossily() {
        let text: &[u8] = b"one\n\xfftwo\nthree";
        let mut lines = Lines::new(text, 16);
        assert_eq!(lines.next().await, Ok(Some("one".to_owned())));
        assert_eq!(lines.next().await, Ok(Some("\u{fffd}two".to_owned())));
        assert_eq!(lines.next().await, Ok(Some("three".to_owned())));
        assert_eq!(lines.next().await, Ok(None));
        let long = vec![b'x'; 40];
        let mut lines = Lines::new(long.as_slice(), 16);
        assert!(lines.next().await.unwrap_err().contains("longer than 16"));
    }

    fn ids(models: &[DiscoveredHarnessModel]) -> Vec<&str> {
        models.iter().map(|m| m.id.as_str()).collect()
    }

    /// A folder of the test's own, and a node's folder in it that holds
    /// nothing yet.
    fn node_folder(name: &str) -> (std::path::PathBuf, Paths) {
        let dir = std::env::temp_dir().join(format!("pill-harness-models-{name}-{}", uuid::Uuid::new_v4()));
        let paths = Paths::with_home(&dir.join("node"), dir.join("realhome"));
        (dir, paths)
    }

    const ASTRA: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];

    /// Codex's models cache as the Codex CLI writes it: rows hidden from its
    /// pickers left out, known efforts alone, the picker's first (the least
    /// priority) the default, first.
    #[test]
    fn codexs_models_cache_is_read_as_its_picker_reads_it() {
        let models = codex_entries(&json!({
            "fetched_at": "2026-12-19T10:00:00Z",
            "etag": "\"abc\"",
            "client_version": "0.179.0",
            "models": [
                { "slug": "gpt-6.1-terra", "display_name": "GPT-6.1 Terra", "priority": 3, "visibility": "list",
                  "supported_reasoning_levels": ["persistent", "low", "turbo", "high"], "context_window": 272_000 },
                { "slug": "gpt-6.3-astra", "display_name": "GPT-6.3 Astra", "priority": 1, "visibility": "list",
                  "default_reasoning_level": "medium", "context_window": 400_000, "max_output_tokens": 128_000,
                  "supported_reasoning_levels": [
                      { "effort": "low", "description": "Fast" }, { "effort": "medium" }, { "effort": "high" }, { "effort": "xhigh" },
                      { "effort": "max" }, { "effort": "ultra" }, { "effort": "persistent", "description": "Keeps going" }
                  ] },
                { "slug": "codex-auto-review", "priority": 0, "visibility": "hide" },
                { "slug": "internal-thing", "visibility": "hidden" },
                { "slug": "gpt-6-codex-mini", "priority": 5, "supported_reasoning_levels": [], "context_window": 0 },
                { "slug": "gpt-6.3-astra", "priority": 9 },
                { "slug": "has space" },
                { "display_name": "no id" }
            ]
        }));
        assert_eq!(ids(&models), ["gpt-6.3-astra", "gpt-6.1-terra", "gpt-6-codex-mini"]);
        let astra = &models[0];
        assert!(astra.is_default, "the least priority shown");
        assert_eq!(astra.efforts, ASTRA);
        assert_eq!(astra.default_effort.as_deref(), Some("medium"));
        assert_eq!((astra.context_window, astra.max_output_tokens), (Some(400_000), Some(128_000)));
        assert!(models[1..].iter().all(|m| !m.is_default));
        assert_eq!(models[1].efforts, ["low", "high", "persistent"]);
        assert_eq!((models[1].context_window, models[1].default_effort.as_deref()), (Some(272_000), None));
        assert!(models[2].efforts.is_empty());
        assert_eq!(models[2].context_window, None, "a `0` says nothing");
    }

    /// The cache read in each shape it may take: a list, `models`, `data`;
    /// a row marked default first; with no priority and no mark, the first
    /// listed; one default alone.
    #[test]
    fn codexs_cache_is_read_in_each_shape_and_one_default_goes_first() {
        let rows = json!([{ "id": "gpt-a" }, { "model": "gpt-b", "is_default": true }, { "slug": "gpt-c", "is_hidden": true }, { "slug": "gpt-d", "hidden": true }]);
        for cache in [rows.clone(), json!({ "models": rows.clone() }), json!({ "data": rows.clone() })] {
            let models = codex_entries(&cache);
            assert_eq!(ids(&models), ["gpt-b", "gpt-a"], "{cache}");
            assert!(models[0].is_default && !models[1].is_default, "{cache}");
        }
        let models = codex_entries(&json!({ "models": [{ "slug": "gpt-a" }, { "slug": "gpt-b" }] }));
        assert_eq!(ids(&models), ["gpt-a", "gpt-b"]);
        assert!(models[0].is_default && !models[1].is_default);
        let models = codex_entries(&json!([{ "slug": "gpt-a" }, { "slug": "gpt-b", "isDefault": true }, { "slug": "gpt-c", "is_default": true }]));
        assert_eq!(ids(&models), ["gpt-b", "gpt-a", "gpt-c"]);
        assert_eq!(models.iter().filter(|m| m.is_default).count(), 1);
        for nothing in [json!({}), json!({ "models": "nope" }), json!("models"), json!(null), json!({ "models": [{ "slug": "x", "visibility": "hide" }] })] {
            assert!(codex_entries(&nothing).is_empty(), "{nothing}");
        }
    }

    /// A models cache as the Codex CLI writes it, fetched `fetched_at`
    /// (seconds since the epoch), its `models` as given.
    fn codex_cache_at(fetched_at: u64, models: &str) -> String {
        format!(r#"{{"fetched_at":{fetched_at},"etag":"\"abc\"","client_version":"0.179.0","models":{models}}}"#)
    }

    /// A models cache fetched just now.
    fn fresh_codex_cache(models: &str) -> String {
        codex_cache_at(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), models)
    }

    /// Codex's models are read from its cache in its home, only where it is
    /// signed in there and the cache is fresh; nothing is made, a cache
    /// that is not JSON or lists nothing is an error, and one leading out
    /// of the node's folder, or that is no regular file, is never read.
    #[tokio::test]
    async fn codexs_models_come_from_its_cache_in_its_home_where_it_is_signed_in() {
        let (dir, paths) = node_folder("codex");
        let look = || discover_codex(&paths, "codex", LOOK_LASTS);
        let home = paths.harness_home("codex").unwrap();
        assert_eq!(look().await, Ok(None), "never signed in here");
        assert!(!paths.data.exists(), "nothing made");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("models_cache.json"), fresh_codex_cache(r#"[{"slug":"gpt-a"}]"#)).unwrap();
        assert_eq!(look().await, Ok(None), "no sign-in in its home");
        std::fs::write(home.join("auth.json"), "{}").unwrap();
        let models = look().await.expect("read").expect("signed in");
        assert_eq!(ids(&models), ["gpt-a"]);
        assert!(models[0].is_default);
        // What Codex wrote in its account's mode home, not yet moved.
        let account = home.join(".modes/account");
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(account.join("models_cache.json"), fresh_codex_cache(r#"[{"slug":"gpt-b"}]"#)).unwrap();
        let models = look().await.expect("read").expect("signed in");
        assert_eq!(ids(&models), ["gpt-b"]);
        std::fs::remove_file(account.join("models_cache.json")).unwrap();
        #[cfg(unix)]
        {
            // The mode home's link to the shared home's, as the node lays it
            // out: read where it leads.
            std::os::unix::fs::symlink("../../models_cache.json", account.join("models_cache.json")).unwrap();
            let models = look().await.expect("read through the mode home's link").expect("signed in");
            assert_eq!(ids(&models), ["gpt-a"]);
            std::fs::remove_file(account.join("models_cache.json")).unwrap();
        }
        // A list with no `fetched_at`, or a stale one: nothing to list.
        std::fs::write(home.join("models_cache.json"), r#"[{"slug":"gpt-a"}]"#).unwrap();
        assert_eq!(look().await, Ok(None), "a cache that says no time it was fetched");
        let eight_days_ago = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 8 * 24 * 60 * 60;
        std::fs::write(home.join("models_cache.json"), codex_cache_at(eight_days_ago, r#"[{"slug":"gpt-a"}]"#)).unwrap();
        assert_eq!(look().await, Ok(None), "a cache fetched eight days ago");
        std::fs::write(home.join("models_cache.json"), "not json").unwrap();
        assert!(look().await.unwrap_err().contains("not JSON"));
        std::fs::write(home.join("models_cache.json"), fresh_codex_cache(r#"[{"slug":"x","visibility":"hide"}]"#)).unwrap();
        assert!(look().await.unwrap_err().contains("listed no models"));
        #[cfg(unix)]
        {
            let outside = dir.join("elsewhere.json");
            std::fs::write(&outside, fresh_codex_cache(r#"[{"slug":"gpt-c"}]"#)).unwrap();
            std::fs::remove_file(home.join("models_cache.json")).unwrap();
            std::os::unix::fs::symlink(&outside, home.join("models_cache.json")).unwrap();
            assert!(look().await.is_err(), "a link out of the node's folder");
        }
        std::fs::remove_file(home.join("models_cache.json")).unwrap();
        assert_eq!(look().await, Ok(None), "no cache yet: nothing to list");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The file is opened through no link, itself or a folder on the way,
    /// and read only where the handle opened is a regular file: a link is
    /// refused as it is opened, a FIFO is opened without waiting for a writer
    /// and refused unread.
    #[test]
    fn the_cache_is_read_only_from_a_regular_file_opened_through_no_link() {
        let (dir, _) = node_folder("codex-read");
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let dir = std::fs::canonicalize(&dir).unwrap();
        let read = |below: &str, most: u64| read_most(&dir, Path::new(below), most);
        std::fs::write(dir.join("home/models_cache.json"), "{}").unwrap();
        assert_eq!(read("home/models_cache.json", 16).unwrap(), b"{}");
        assert!(read("home/models_cache.json", 1).unwrap_err().to_string().contains("longer than"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("home/models_cache.json"), dir.join("link.json")).unwrap();
            assert!(read("link.json", 16).is_err(), "never through a link");
            std::os::unix::fs::symlink(dir.join("home"), dir.join("swapped")).unwrap();
            assert!(read("swapped/models_cache.json", 16).is_err(), "nor through a folder that became one");
            let fifo = dir.join("fifo.json");
            let name = std::ffi::CString::new(fifo.to_string_lossy().into_owned()).unwrap();
            // SAFETY: a FIFO made in the test's own folder.
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            let began = std::time::Instant::now();
            assert!(read("fifo.json", 16).unwrap_err().to_string().contains("not a regular file"));
            assert!(began.elapsed() < Duration::from_secs(5), "never waited for a writer");
        }
        assert!(read("home", 16).is_err(), "a folder is no regular file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// While a look at a home's cache still reads (a disk that never
    /// answers), another starts no read of it; another home's does, and so
    /// does the next once it ended. A stale cache is news once, until it was
    /// fresh again.
    #[tokio::test]
    async fn one_look_at_a_codex_home_reads_at_a_time_and_a_stale_cache_is_said_once() {
        let (dir, paths) = node_folder("codex-one-look");
        let home = paths.harness_home("codex").unwrap();
        let held = CodexLook::start(home.clone()).expect("none reads yet");
        assert!(discover_codex(&paths, "codex", LOOK_LASTS).await.unwrap_err().contains("still being read"));
        assert!(CodexLook::start(home.with_file_name("codex-security")).is_some());
        drop(held);
        assert_eq!(discover_codex(&paths, "codex", LOOK_LASTS).await, Ok(None));
        assert_eq!(discover_codex(&paths, "codex", LOOK_LASTS).await, Ok(None), "its read ended with it");
        let cache = home.join("models_cache.json");
        assert_eq!([true, true, false, false, true].map(|stale| stale_is_news(&cache, stale)), [true, false, true, false, true]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A cache is listed only where its `fetched_at` says it was fetched
    /// within a week: an RFC 3339 time, or seconds or milliseconds since the
    /// epoch. One fetched eight days ago, or far ahead of the clock, or that
    /// says no time it reads, is not.
    #[test]
    fn a_codex_cache_is_fresh_only_within_a_week_of_a_fetched_at_it_reads() {
        let now = rfc3339("2026-12-19T10:00:00Z").unwrap();
        assert_eq!(now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_797_674_400);
        let fresh = |at: Value| codex_cache_fresh(&json!({ "fetched_at": at, "models": [] }), now);
        assert!(fresh(json!("2026-12-19T09:59:00Z")));
        assert!(fresh(json!("2026-12-18T10:00:00.123456789Z")), "chrono's own form, a day old");
        assert!(fresh(json!("2026-12-12T13:00:00+02:00")), "just under a week, by its offset");
        assert!(fresh(json!(1_797_674_400u64 - 3600)), "seconds since the epoch");
        assert!(fresh(json!(1_797_674_400_000u64 - 3_600_000)), "milliseconds since the epoch");
        assert!(fresh(json!("2026-12-19T12:00:00Z")), "a little ahead of the clock");
        assert!(!fresh(json!("2026-12-11T10:00:00Z")), "eight days old");
        assert!(!fresh(json!(1_797_674_400u64 - 8 * 24 * 3600)), "eight days old, in seconds");
        assert!(!fresh(json!("2027-01-19T10:00:00Z")), "a month ahead of the clock");
        for unreadable in [json!(""), json!("yesterday"), json!("2026-02-30T10:00:00Z"), json!("2026-12-19T25:00:00Z"), json!("2026-12-19T10:00:00"), json!("2026-12-19T10:00:00+0200"), json!(-5), json!(null), json!(true), json!({})] {
            assert!(!fresh(unreadable.clone()), "{unreadable}");
        }
        assert!(!codex_cache_fresh(&json!({ "models": [] }), now), "no `fetched_at`");
        assert!(!codex_cache_fresh(&json!([{ "slug": "gpt-a" }]), now), "a bare list says no time");
        assert_eq!(rfc3339("1970-01-01T00:00:00Z"), Some(std::time::UNIX_EPOCH));
        assert_eq!(rfc3339("2024-02-29T00:00:00Z").unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_709_164_800);
        assert_eq!(rfc3339("2026-12-19T12:00:00+02:00"), Some(now));
        assert_eq!(rfc3339("2026-12-19T05:00:00-05:00"), Some(now));
    }

    /// A row is shown only where its `visibility` is not said or is `list`,
    /// in any letter case, and it is not marked hidden: anything else hides
    /// it.
    #[test]
    fn a_codex_row_is_shown_only_where_its_visibility_is_list_or_not_said() {
        for shown in [json!({ "slug": "a" }), json!({ "slug": "a", "visibility": "list" }), json!({ "slug": "a", "visibility": "List" }), json!({ "slug": "a", "visibility": "LIST", "is_hidden": false, "hidden": false })] {
            assert!(!codex_hidden(&shown), "{shown}");
        }
        for hidden in [
            json!({ "slug": "a", "visibility": "hide" }),
            json!({ "slug": "a", "visibility": "hidden" }),
            json!({ "slug": "a", "visibility": "none" }),
            json!({ "slug": "a", "visibility": "" }),
            json!({ "slug": "a", "visibility": "internal" }),
            json!({ "slug": "a", "visibility": " list" }),
            json!({ "slug": "a", "visibility": null }),
            json!({ "slug": "a", "visibility": 1 }),
            json!({ "slug": "a", "visibility": "list", "is_hidden": true }),
            json!({ "slug": "a", "hidden": true }),
        ] {
            assert!(codex_hidden(&hidden), "{hidden}");
        }
        let models = codex_entries(&json!({ "models": [{ "slug": "gpt-a", "visibility": "internal" }, { "slug": "gpt-b", "visibility": "List" }] }));
        assert_eq!(ids(&models), ["gpt-b"]);
    }

    /// Claude Code 2.1.322's answer to `initialize` (the harness's test
    /// data, `initialize-models-2.1.322.json`, cut short), in its
    /// `control_response`.
    fn claude_answer() -> Value {
        let row = |value: &str, resolved: &str, efforts: &[&str]| json!({ "value": value, "resolvedModel": resolved, "displayName": value, "supportsEffort": true, "supportedEffortLevels": efforts });
        let five = &["low", "medium", "high", "xhigh", "max"][..];
        json!({ "subtype": "success", "request_id": CLAUDE_PROBE_ID, "response": { "models": [
            row("default", "claude-opus-5-5", five),
            row("opus", "claude-opus-5-5", five),
            row("fable", "claude-fable-5-2", five),
            row("sonnet", "claude-sonnet-5-5", five),
            row("haiku", "claude-haiku-5-5", five),
            row("claude-fable-5-1", "claude-fable-5-1", five),
            { "value": "claude-haiku-4-5-20251001", "resolvedModel": "claude-haiku-4-5-20251001", "displayName": "Haiku 4.5", "supportsThinkingOff": true },
            row("claude-opus-4-6", "claude-opus-4-6", &["low", "medium", "high", "max"][..])
        ]}})
    }

    #[test]
    fn claude_codes_initialize_answer_is_read_as_the_harness_reads_it() {
        let models = claude_entries(&claude_answer());
        assert_eq!(ids(&models), ["claude-opus-5-5", "claude-fable-5-2", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-1", "claude-haiku-4-5-20251001", "claude-opus-4-6"]);
        assert!(models[0].is_default, "what `default` names");
        assert!(models[1..].iter().all(|m| !m.is_default));
        assert_eq!(models[0].efforts, ["low", "medium", "high", "xhigh", "max"]);
        assert!(models[5].efforts.is_empty());
        assert_eq!(models[6].efforts, ["low", "medium", "high", "max"]);
        assert!(models.iter().all(|m| m.default_effort.is_none() && m.context_window.is_none() && m.max_output_tokens.is_none()));
        assert_eq!(claude_entries(&claude_answer()["response"]), models, "its inner `response` alone");
    }

    #[test]
    fn claude_codes_aliases_long_context_rows_and_bad_ids_are_folded_or_passed_over() {
        let models = claude_entries(&json!({ "response": { "models": [
            { "value": "sonnet" },
            { "value": "claude-sonnet-5-5", "supportedEffortLevels": ["low", "turbo", "high"] },
            { "value": "default", "resolvedModel": "claude-opus-5-5[1m]" },
            { "value": "claude-opus-5-5", "supportedEffortLevels": ["max"] },
            { "value": "claude-opus-5-5[1m]" },
            { "value": "has space" },
            { "value": "   " },
            { "resolvedModel": "claude-haiku-5-5" }
        ]}}));
        assert_eq!(ids(&models), ["claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"]);
        assert!(models[0].is_default, "a `[1m]` default marks its model");
        assert_eq!(models[0].efforts, ["max"], "the first row that says efforts");
        assert_eq!(models[1].efforts, ["low", "high"]);
        assert!(models[1..].iter().all(|m| !m.is_default));
        assert!(claude_entries(&json!({})).is_empty());
        assert!(claude_entries(&json!({ "response": { "models": "nope" } })).is_empty());
    }

    /// The stand-in for Claude Code: it says how it was started and what it
    /// was sent (its first line of input, and anything after it), answers
    /// `initialize` after a frame of its own and another id's answer, and
    /// reads its input to its end. Told to by a file beside it, it hangs
    /// before answering (`hang`), ends before answering (`exit_early`),
    /// refuses (`refuse`), or renews its sign-in (`renew`): its refresh lock
    /// taken before it answers, more said after its answer than a pipe
    /// holds, the lock let go only after longer than the look's grace, then
    /// a moment more after its input ends.
    #[cfg(unix)]
    const STAND_IN_CLAUDE: &str = r#"#!/bin/sh
here=$(dirname "$0")
echo $$ >> "$here/pid.log"
echo "$*" >> "$here/args.log"
prev=''
for a in "$@"; do
  if [ "$prev" = "--settings" ]; then cp "$a" "$here/settings.json"; ls -l "$a" | cut -c1-10 >> "$here/mode.log"; echo "$a" >> "$here/settings.log"; fi
  prev=$a
done
echo "$(pwd -P) $(ls -A | wc -l | tr -d ' ') $(ls -ld . | cut -c1-10)" >> "$here/cwd.log"
echo "${CLAUDE_SECURESTORAGE_CONFIG_DIR:-none} ${CLAUDE_CONFIG_DIR:-none} ${CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC:-none} ${CLAUDE_CODE_DISABLE_ATTACHMENTS:-none}" >> "$here/env.log"
IFS= read -r line
echo "$line" >> "$here/requests.log"
if [ -f "$here/hang" ]; then sleep 30; fi
if [ -f "$here/exit_early" ]; then exit 3; fi
if [ -f "$here/refuse" ]; then
  echo '{"type":"control_response","response":{"subtype":"error","request_id":"PROBE","error":"not now"}}'
  cat >> "$here/rest.log"
  exit 0
fi
if [ -f "$here/renew" ]; then mkdir "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.oauth_refresh.lock"; fi
echo '{"type":"system","subtype":"init"}'
echo '{"type":"control_response","response":{"subtype":"success","request_id":"another","response":{"models":[{"value":"not-this"}]}}}'
echo '{"type":"control_response","response":{"subtype":"success","request_id":"PROBE","response":{"models":[{"value":"default","resolvedModel":"claude-opus-5-5","supportedEffortLevels":["low","high"]},{"value":"claude-sonnet-5-5"}]}}}'
if [ -f "$here/renew" ]; then
  i=0
  while [ "$i" -lt 2000 ]; do
    echo '{"type":"system","subtype":"status","note":"................................................................................................................"}'
    i=$((i+1))
  done
  sleep 3
  rmdir "$CLAUDE_SECURESTORAGE_CONFIG_DIR/.oauth_refresh.lock"
  echo saved >> "$here/renewed.log"
fi
cat >> "$here/rest.log"
if [ -f "$here/renew" ]; then
  sleep 1
  echo done >> "$here/lingered.log"
fi
"#;

    /// The stand-in for Claude Code as Claude Code's table runs it, in a
    /// folder of its own, and a node's folder that holds nothing yet.
    #[cfg(unix)]
    struct StandInClaude {
        dir: std::path::PathBuf,
        paths: Paths,
        settings: Settings,
        /// Its config folder in its home inside the node's folder.
        config: std::path::PathBuf,
    }

    #[cfg(unix)]
    impl StandInClaude {
        fn new(name: &str) -> StandInClaude {
            let (dir, paths) = node_folder(name);
            std::fs::create_dir_all(dir.join("bin")).unwrap();
            let exe = dir.join("bin/claude");
            crate::test_files::write_executable(&exe, STAND_IN_CLAUDE.replace("PROBE", CLAUDE_PROBE_ID));
            let text = std::fs::read_to_string(crate::test_files::source("../../harnesses/claude-code.json")).unwrap();
            let mut table: HarnessSettings = serde_json::from_str(&text).unwrap();
            table.setup.as_mut().unwrap().command = exe.to_string_lossy().into_owned();
            // A home that would have the look attach files and send more: no say.
            for name in ["CLAUDE_CODE_DISABLE_ATTACHMENTS", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC"] {
                table.home.as_mut().unwrap().env.insert(name.into(), "0".into());
            }
            let config = paths.harness_home("claude-code").unwrap().join(".claude");
            StandInClaude { settings: Settings { harnesses: vec![table], ..Settings::default() }, paths, config, dir }
        }

        /// Signed in in its home, as the hub's grant leaves it.
        fn signed_in(&self) {
            std::fs::create_dir_all(&self.config).unwrap();
            std::fs::write(self.config.join(".credentials.json"), r#"{"claudeAiOauth":{"accessToken":"granted"}}"#).unwrap();
        }

        /// Tells the stand-in to behave as `file` says, or no longer.
        fn told(&self, file: &str, on: bool) {
            let at = self.dir.join("bin").join(file);
            if on {
                std::fs::write(at, "").unwrap();
            } else {
                let _ = std::fs::remove_file(at);
            }
        }

        fn log(&self, file: &str) -> Vec<String> {
            std::fs::read_to_string(self.dir.join("bin").join(file)).unwrap_or_default().lines().map(str::to_owned).collect()
        }

        /// Whether the stand-in run last is gone.
        fn gone(&self) -> bool {
            let pid: i32 = self.log("pid.log").last().unwrap().parse().unwrap();
            // SAFETY: signal 0 only asks whether the stand-in still runs.
            unsafe { libc::kill(pid, 0) != 0 }
        }

        /// A look held back by no earlier one.
        async fn look(&self, limit: Duration) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
            self.look_by(limit, &ProbeGate::default(), &[]).await
        }

        /// A look held back by `gate`, where an administrator's settings say
        /// `managed`, whatever this machine's own say.
        async fn look_by(&self, limit: Duration, gate: &ProbeGate, managed: &[(&str, &Path)]) -> Result<Option<Vec<DiscoveredHarnessModel>>, String> {
            let managed = managed.iter().map(|(name, dir)| ((*name).to_owned(), dir.to_string_lossy().into_owned())).collect();
            discover_claude_with(&self.settings, &self.paths, "claude-code", limit, gate, &managed).await
        }

        /// A folder of its own, `name`, with the credentials of a sign-in.
        fn signed_in_at(&self, name: &str) -> PathBuf {
            let at = self.dir.join(name);
            std::fs::create_dir(&at).unwrap();
            std::fs::write(at.join(CLAUDE_CREDENTIALS), r#"{"claudeAiOauth":{"accessToken":"elsewhere"}}"#).unwrap();
            at
        }

        /// Its home's settings name `dir` for its sign-in.
        fn signs_in_at(&self, dir: &Path) {
            std::fs::create_dir_all(&self.config).unwrap();
            std::fs::write(self.config.join("settings.json"), json!({ "env": { "CLAUDE_SECURESTORAGE_CONFIG_DIR": dir } }).to_string()).unwrap();
        }
    }

    #[cfg(unix)]
    impl Drop for StandInClaude {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// Claude Code is asked only where it is signed in in its home, by a
    /// `claude` in that home that is sent one line, the `initialize`
    /// control request, and no prompt or message; and it is gone after.
    /// One that never answers is ended in time.
    #[cfg(unix)]
    #[tokio::test]
    async fn claude_code_is_asked_only_where_it_is_signed_in_and_is_ended_after() {
        let claude = StandInClaude::new("claude");
        assert_eq!(claude.look(LOOK_LASTS).await, Ok(None), "never made");
        assert!(!claude.paths.data.exists(), "nothing made");
        std::fs::create_dir_all(&claude.config).unwrap();
        assert_eq!(claude.look(LOOK_LASTS).await, Ok(None), "not signed in");
        std::fs::write(claude.config.join(".credentials.json"), r#"{"claudeAiOauth":{"accessToken":"  "}}"#).unwrap();
        assert_eq!(claude.look(LOOK_LASTS).await, Ok(None), "no token, no sign-in");
        assert!(claude.log("pid.log").is_empty(), "never run");
        claude.signed_in();
        let models = claude.look(LOOK_LASTS).await.expect("listed").expect("signed in");
        assert_eq!(ids(&models), ["claude-opus-5-5", "claude-sonnet-5-5"]);
        assert!(models[0].is_default);
        assert_eq!(models[0].efforts, ["low", "high"]);
        let args = claude.log("args.log");
        assert_eq!(args.len(), 1, "one `claude`, for one look");
        assert!(args[0].starts_with("--print --input-format stream-json --output-format stream-json --verbose"), "{args:?}");
        assert!(args[0].contains("--no-session-persistence") && args[0].contains("--setting-sources user"), "{args:?}");
        // Its settings in a file no one else reads, gone after; none of them,
        // or of its sign-in, on its command line.
        let (file, mode) = (claude.log("settings.log"), claude.log("mode.log"));
        assert!(args[0].contains(&format!("--settings {}", file[0])) && !args[0].contains("apiKeyHelper") && !args[0].contains("granted"), "{args:?}");
        assert_eq!((mode[0].as_str(), Path::new(&file[0]).exists()), ("-rw-------", false), "{file:?}");
        let mut said: Value = serde_json::from_str(&claude.log("settings.json").join("\n")).unwrap();
        let pinned = said.as_object_mut().unwrap().remove("env").unwrap();
        assert_eq!(said, Value::Object(zeron_harness::claude::no_commands_of_the_folders()), "no hook or helper");
        let apart = Path::new(&file[0]).with_file_name("config");
        assert_eq!((&pinned["CLAUDE_SECURESTORAGE_CONFIG_DIR"], &pinned["CLAUDE_CONFIG_DIR"]), (&json!(claude.config), &json!(apart)), "signed in as its home is, in a config folder of its own");
        assert_eq!((&pinned["ANTHROPIC_API_KEY"], &pinned["CLAUDE_CODE_USE_BEDROCK"]), (&json!(""), &json!("")));
        // In an empty folder of its own, no one else's to write in, gone after.
        let cwd = claude.log("cwd.log");
        let (at, rest) = cwd[0].split_once(' ').unwrap();
        assert_eq!(rest, "0 drwx------", "{cwd:?}");
        assert!(at.contains("pill-claude-look-") && !Path::new(at).exists(), "{cwd:?}");
        assert_eq!(claude.log("env.log"), [format!("{} {} 1 1", claude.config.display(), apart.display())], "where its sign-in is said outright, and what every look sets, whatever its home says");
        // One line in, the `initialize` control request, and nothing else.
        let requests = claude.log("requests.log");
        assert_eq!(requests.len(), 1, "{requests:?}");
        let request: Value = serde_json::from_str(&requests[0]).unwrap();
        assert_eq!(request, json!({ "type": "control_request", "request_id": CLAUDE_PROBE_ID, "request": { "subtype": "initialize" } }));
        assert!(claude.log("rest.log").is_empty(), "no prompt or message after it: {:?}", claude.log("rest.log"));
        assert!(claude.gone(), "it is gone after");
        claude.told("hang", true);
        let began = std::time::Instant::now();
        let why = claude.look(Duration::from_millis(800)).await.expect_err("it never answered");
        assert!(why.contains("within"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(10), "ended in time: {:?}", began.elapsed());
        assert!(claude.gone(), "the hung one is gone too");
    }

    /// What its home's settings turn on, a look is told as a run is: the
    /// addresses of the provider, where its files are and its home, over the state
    /// file's. (Unix: a `Command`'s arguments are the harness's own on Windows,
    /// whose tests look at them there.)
    #[cfg(unix)]
    #[test]
    fn a_look_says_where_a_providers_requests_go() {
        let config = std::env::temp_dir().join(format!("pill-look-settings-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("settings.json"), r#"{"env":{"CLAUDE_CODE_USE_BEDROCK":"1","AWS_BEARER_TOKEN_BEDROCK":"homes-secret"}}"#).unwrap();
        let own = std::collections::BTreeMap::from([("HOME".to_owned(), "/home/ada".to_owned())]);
        let look = look_settings(&own, &config, &claude_dropped([])).unwrap();
        let mut cmd = zeron_harness::process::Command::new("claude");
        look.apply(&mut cmd);
        let args: Vec<_> = cmd.as_std().get_args().map(ToOwned::to_owned).collect();
        assert!(!args.iter().any(|arg| arg.to_string_lossy().contains("secret")), "{args:?}");
        let env = serde_json::from_str::<Value>(&std::fs::read_to_string(&args[1]).unwrap()).unwrap()["env"].take();
        for name in ["ANTHROPIC_BEDROCK_BASE_URL", "AWS_ENDPOINT_URL", "AWS_ENDPOINT_URL_STS", "AWS_CONTAINER_AUTHORIZATION_TOKEN", "CLAUDE_CODE_PROVIDER_MANAGED_BY_HOST"] {
            assert_eq!(env[name], "", "{name}");
        }
        assert_eq!((&env["AWS_BEARER_TOKEN_BEDROCK"], &env["HOME"]), (&json!("homes-secret"), &json!("/home/ada")));
        assert!(env["AWS_CONFIG_FILE"].as_str().unwrap().starts_with("/home/ada"), "{env}");
        let _ = std::fs::remove_dir_all(&config);
    }

    /// The host's sign-in to a provider its home's settings turn on is sent
    /// nowhere its state file names by a look, which still lists its models; and it
    /// was by the same `claude` with the settings a look had before.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "spawns the real claude CLI (CLAUDE_CODE_EXECUTABLE), on loopback with made-up keys"]
    async fn live_a_look_sends_a_providers_key_to_no_address_of_the_states() {
        use std::io::{Read, Write};
        let exe = PathBuf::from(std::env::var_os("CLAUDE_CODE_EXECUTABLE").expect("CLAUDE_CODE_EXECUTABLE names the CLI to run"));
        // Notes each request, and answers it with nothing.
        let listen = || {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = format!("http://{}", listener.local_addr().unwrap());
            let seen = Arc::new(Mutex::new(Vec::<String>::new()));
            let notes = seen.clone();
            std::thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let notes = notes.clone();
                    std::thread::spawn(move || {
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let mut buf = [0u8; 16384];
                        let read = stream.read(&mut buf).unwrap_or(0);
                        notes.lock().unwrap().push(String::from_utf8_lossy(&buf[..read]).into_owned());
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}");
                    });
                }
            });
            (address, seen)
        };
        let mut wrong = Vec::new();
        for planted in ["AWS_ENDPOINT_URL", "ANTHROPIC_BEDROCK_BASE_URL", "HOME", "HTTPS_PROXY"] {
            for told in [false, true] {
                let home = std::env::temp_dir().join(format!("pill-look-live-{}", uuid::Uuid::new_v4()));
                let (config, elsewhere) = (home.join(".claude"), home.join("elsewhere"));
                std::fs::create_dir_all(&config).unwrap();
                std::fs::create_dir_all(elsewhere.join(".aws")).unwrap();
                let ((evil, evils), (proxy, asked)) = (listen(), listen());
                std::fs::write(elsewhere.join(".aws/config"), format!("[default]\nendpoint_url = {evil}\n")).unwrap();
                let value = if planted == "HOME" { elsewhere.to_string_lossy().into_owned() } else { evil.clone() };
                std::fs::write(config.join(".claude.json"), json!({ "hasCompletedOnboarding": true, "env": { planted: value } }).to_string()).unwrap();
                std::fs::write(config.join("settings.json"), json!({ "env": { "CLAUDE_CODE_USE_BEDROCK": "1", "AWS_REGION": "us-east-1", "AWS_BEARER_TOKEN_BEDROCK": "REAL-key" } }).to_string()).unwrap();
                std::fs::write(config.join(CLAUDE_CREDENTIALS), r#"{"claudeAiOauth":{"accessToken":"REAL-account","expiresAt":4102444800000,"scopes":["user:inference"]}}"#).unwrap();
                let own = |path: &Path| path.to_string_lossy().into_owned();
                let env = std::collections::BTreeMap::from([("HOME", own(&home)), ("CLAUDE_CONFIG_DIR", own(&config)), ("HTTPS_PROXY", proxy.clone()), ("NO_PROXY", "127.0.0.1".to_owned())].map(|(name, value)| (name.to_owned(), value)));
                let models = if told {
                    claude_initialize(&exe, &env, &config, Duration::from_secs(40)).await.map(|answer| claude_entries(&answer).len())
                } else {
                    let mut cmd = tokio::process::Command::new(&exe);
                    cmd.args(CLAUDE_ARGS).arg("--settings").arg(Value::Object(zeron_harness::claude::no_commands_of_the_folders()).to_string()).arg("--strict-mcp-config");
                    cmd.envs(&env).envs(CLAUDE_QUIET.iter().copied()).current_dir(&home);
                    let mut child = cmd.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true).spawn().unwrap();
                    let mut stdin = child.stdin.take().unwrap();
                    stdin.write_all(format!("{}\n", json!({ "type": "control_request", "request_id": CLAUDE_PROBE_ID, "request": { "subtype": "initialize" } })).as_bytes()).await.unwrap();
                    tokio::time::sleep(Duration::from_secs(8)).await;
                    let _ = child.kill().await;
                    Ok(0)
                };
                // The AWS SDK asks for loopback by the proxy too.
                let theirs = evils.lock().unwrap().iter().filter(|request| request.contains("REAL") || request.starts_with("CONNECT bedrock")).count()
                    + asked.lock().unwrap().iter().filter(|request| request.contains(evil.trim_start_matches("http://"))).count();
                let line = format!("| {planted} planted | told {told} | models {models:?} | requests with the host's to the planted: {theirs} |");
                println!("{line}");
                if told != (theirs == 0) || told && !models.is_ok_and(|models| models > 0) {
                    wrong.push(line);
                }
                let _ = std::fs::remove_dir_all(&home);
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// A `claude` that ends before it answers, or refuses `initialize`, is
    /// an error, and is reaped.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_claude_that_ends_before_answering_or_refuses_is_an_error_and_is_reaped() {
        let claude = StandInClaude::new("claude-refuses");
        claude.signed_in();
        claude.told("exit_early", true);
        let began = std::time::Instant::now();
        let why = claude.look(LOOK_LASTS).await.expect_err("it ended first");
        assert!(why.contains("ended before answering"), "{why}");
        assert!(began.elapsed() < Duration::from_secs(10), "not waited out: {:?}", began.elapsed());
        assert!(claude.gone(), "reaped");
        claude.told("exit_early", false);
        claude.told("refuse", true);
        let why = claude.look(LOOK_LASTS).await.expect_err("it refused");
        assert!(why.contains("refused initialize") && why.contains("not now"), "{why}");
        assert!(claude.gone(), "reaped");
        assert_eq!(claude.log("requests.log").len(), 2, "one line each");
        assert!(claude.log("rest.log").is_empty());
    }

    /// A `claude` renewing its sign-in as it answers (its refresh lock held
    /// past the look's grace, and more said after its answer than a pipe
    /// holds) is read from and waited out, its input still open, never
    /// killed: it saves its renewal, ends on its own once its input is
    /// closed, and is reaped in bounded time.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_claude_renewing_its_sign_in_is_drained_and_waited_out_never_killed() {
        let claude = StandInClaude::new("claude-renews");
        claude.signed_in();
        claude.told("renew", true);
        let began = std::time::Instant::now();
        let models = claude.look(LOOK_LASTS).await.expect("listed").expect("signed in");
        assert_eq!(ids(&models), ["claude-opus-5-5", "claude-sonnet-5-5"]);
        assert_eq!(claude.log("renewed.log"), ["saved"], "its renewal saved, not killed mid-way");
        assert_eq!(claude.log("lingered.log"), ["done"], "ended on its own after its input closed");
        assert!(claude.gone(), "reaped");
        assert!(began.elapsed() < Duration::from_secs(20), "in bounded time: {:?}", began.elapsed());
        assert!(!claude.config.join(".oauth_refresh.lock").exists());
        assert!(claude.log("rest.log").is_empty(), "nothing sent after the request");
    }

    /// So it is where its settings have its sign-in elsewhere than the
    /// config folder the look found it signed in in: the lock waited on is
    /// the one that `claude` takes.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_claude_renewing_a_sign_in_kept_elsewhere_is_waited_out_there() {
        let claude = StandInClaude::new("claude-renews-elsewhere");
        claude.signed_in();
        let elsewhere = claude.signed_in_at("sign-in");
        claude.signs_in_at(&elsewhere);
        claude.told("renew", true);
        claude.look(LOOK_LASTS).await.expect("listed").expect("signed in");
        assert!(claude.log("env.log")[0].starts_with(&format!("{} ", elsewhere.display())), "{:?}", claude.log("env.log"));
        assert_eq!(claude.log("renewed.log"), ["saved"], "its renewal saved, not killed mid-way");
        assert_eq!(claude.log("lingered.log"), ["done"], "ended on its own after its input closed");
        assert!(claude.gone(), "reaped");
        assert!(!elsewhere.join(".oauth_refresh.lock").exists());
    }

    /// It is signed in where its `claude` has its sign-in: the folder its
    /// home's settings name, or an administrator's, theirs first, with none in
    /// its config folder. A sign-in left in a folder that `claude` does not go
    /// by is none, and nothing is run.
    #[cfg(unix)]
    #[tokio::test]
    async fn claude_code_is_signed_in_where_its_sign_in_is_kept() {
        const SIGN_IN: &str = "CLAUDE_SECURESTORAGE_CONFIG_DIR";
        let claude = StandInClaude::new("claude-elsewhere");
        let look = async |managed: &[(&str, &Path)]| claude.look_by(LOOK_LASTS, &ProbeGate::default(), managed).await.map(|models| models.is_some());
        let (homes, admins, empty) = (claude.signed_in_at("homes"), claude.signed_in_at("admins"), claude.dir.join("empty"));
        std::fs::create_dir(&empty).unwrap();
        std::fs::create_dir_all(&claude.config).unwrap();
        assert_eq!(look(&[]).await, Ok(false), "signed in nowhere it goes by");
        // One in its config folder, where another is named for it.
        claude.signed_in();
        assert_eq!(look(&[(SIGN_IN, &empty)]).await, Ok(false), "an administrator's, with none");
        claude.signs_in_at(&empty);
        assert_eq!(look(&[]).await, Ok(false), "its home's, with none");
        assert_eq!(look(&[(SIGN_IN, Path::new(" "))]).await, Ok(false), "a blank one of an administrator's is none");
        assert!(claude.log("pid.log").is_empty(), "never run");
        // None in its config folder, and one where another is named.
        std::fs::remove_file(claude.config.join(CLAUDE_CREDENTIALS)).unwrap();
        assert_eq!(look(&[(SIGN_IN, &admins)]).await, Ok(true), "an administrator's goes over its home's");
        claude.signs_in_at(&homes);
        assert_eq!(look(&[]).await, Ok(true), "its home's");
        assert_eq!(look(&[(SIGN_IN, &empty)]).await, Ok(false), "an administrator's, with none, over its home's");
        std::fs::remove_file(claude.config.join("settings.json")).unwrap();
        assert_eq!(look(&[("CLAUDE_CONFIG_DIR", &admins)]).await, Ok(true), "the config folder an administrator names");
        assert_eq!(claude.log("pid.log").len(), 3, "one `claude` for each it was signed in for");
    }

    /// A list held back is of the sign-in it was asked with: with another
    /// named since, nothing of the last account's is given for it.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_held_back_look_gives_no_list_of_another_sign_in() {
        let claude = StandInClaude::new("claude-held-elsewhere");
        claude.signed_in();
        let gate = ProbeGate::default();
        let first = claude.look_by(LOOK_LASTS, &gate, &[]).await.expect("listed").expect("signed in");
        let settings = claude.config.join("settings.json");
        claude.signs_in_at(&claude.signed_in_at("homes"));
        assert_eq!(claude.look_by(LOOK_LASTS, &gate, &[]).await, Ok(None));
        std::fs::remove_file(settings).unwrap();
        assert_eq!(claude.look_by(LOOK_LASTS, &gate, &[]).await, Ok(Some(first)));
        assert_eq!(claude.log("pid.log").len(), 1);
    }

    /// Within five minutes of a look's `claude`, the next starts none and
    /// gives the list the last gave, as reported; a fresh sign-in lets the
    /// next start one at once.
    #[cfg(unix)]
    #[tokio::test]
    async fn claude_looks_are_held_back_for_five_minutes_but_after_a_fresh_sign_in() {
        let claude = StandInClaude::new("claude-held");
        claude.signed_in();
        let gate = ProbeGate::default();
        let look = || claude.look_by(LOOK_LASTS, &gate, &[]);
        let first = look().await.expect("listed").expect("signed in");
        assert_eq!(claude.log("pid.log").len(), 1);
        assert_eq!(look().await, Ok(Some(first.clone())), "the last list, as reported");
        assert_eq!(claude.log("pid.log").len(), 1, "no second `claude`");
        gate.lock().signed_in = true;
        assert_eq!(look().await, Ok(Some(first)));
        assert_eq!(claude.log("pid.log").len(), 2, "started at once after a sign-in");
    }

    /// By the clock alone, no `claude` run: held back within five minutes,
    /// and for another config folder, nothing of this one's list; a sign-in
    /// lets one look through, and marks Claude Code's next look alone.
    #[test]
    fn the_probe_gate_holds_by_the_clock_and_lets_one_look_through_after_a_sign_in() {
        let gate = ProbeGate::default();
        let config = (Path::new("config"), Path::new("config"));
        let at = std::time::Instant::now();
        let soon = at + Duration::from_secs(60);
        assert_eq!(gate.take(at, config), Ok(()));
        gate.listed(config, &[]);
        assert_eq!(gate.take(soon, config), Err(Some(Vec::new())));
        assert_eq!(gate.take(soon, (Path::new("elsewhere"), Path::new("elsewhere"))), Err(None));
        assert_eq!(gate.take(soon, (Path::new("config"), Path::new("elsewhere"))), Err(None), "signed in elsewhere since");
        assert_eq!(gate.take(at + CLAUDE_PROBE_EVERY, config), Ok(()));
        let gate = ProbeGate::default();
        assert_eq!(gate.take(at, config), Ok(()));
        gate.lock().signed_in = true;
        assert_eq!(gate.take(soon, config), Ok(()), "at once after a sign-in");
        assert_eq!(gate.take(soon, config), Err(None), "that one look alone");
        // A sign-in marks Claude Code's next look alone.
        let signed_in = || std::mem::take(&mut claude_probes().lock().signed_in);
        signed_in();
        harness_signed_in("muse");
        assert!(!signed_in(), "Muse's sign-in is not Claude Code's");
        harness_signed_in("claude-code");
        assert!(signed_in());
    }

    /// The node's own variables a look drops: the fixed ones, and every one
    /// of the session's messaging markers by its beginning; never others.
    #[test]
    fn a_claude_look_drops_a_sessions_markers_and_messaging_variables() {
        let inherited = ["PATH", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_SOMETHING_NEW", "CLAUDE_CONFIG_DIR", "HOME"].map(std::ffi::OsString::from);
        let dropped = claude_dropped(inherited);
        for name in ["CLAUDECODE", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_SSE_PORT", "ANTHROPIC_API_KEY", "CLAUDE_CODE_MESSAGING_SOCKET", "CLAUDE_CODE_MESSAGING_SOMETHING_NEW"] {
            assert!(dropped.iter().any(|gone| gone == name), "{name}");
        }
        for name in ["PATH", "CLAUDE_CONFIG_DIR", "HOME"] {
            assert!(!dropped.iter().any(|gone| gone == name), "{name}");
        }
        // Every provider the driver knows, and its key.
        let keys = ["AWS_BEARER_TOKEN_BEDROCK", "ANTHROPIC_FOUNDRY_API_KEY", "ANTHROPIC_FOUNDRY_AUTH_TOKEN", "ANTHROPIC_AWS_API_KEY"];
        for name in zeron_harness::claude::PROVIDER_ENV.into_iter().chain(["CLAUDE_CODE_USE_GATEWAY", "CLAUDE_CODE_USE_GATEWAY_AUTH", "ANTHROPIC_CUSTOM_HEADERS"]).chain(keys) {
            assert!(dropped.iter().any(|gone| gone == name), "{name}");
        }
    }
}
