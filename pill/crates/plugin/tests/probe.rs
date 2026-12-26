//! `Host::probe`: a channel's plugin run on its own to try what was pasted
//! (`channel.check`). It is configured `check_only` with the secrets in
//! memory and no webhook address, in a throwaway folder that is gone after,
//! whatever the answer; its process is ended; and nothing of the running
//! channels, or of the book, is touched.
//!
//! Run with `cargo test -p pill-plugin --test probe`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_plugin::host::{Host, Options, ProbeError, HOST_FOLDER};
use pill_plugin::protocol::HealthState;
use serde_json::{json, Value};

/// A plugin that says, in its health, what it was configured with; with
/// the setting `mute`, it never answers `health`.
fn prober(dir: &Path) -> PathBuf {
    let to = dir.join("prober");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(fixture("texter").join("icon.svg"), to.join("icon.svg")).unwrap();
    let manifest = json!({
        "spec": 2,
        "id": "dev.test.prober",
        "name": "A prober",
        "version": "0.1.0",
        "kind": "channel",
        "publisher": "tests",
        "icon": "icon.svg",
        "run": { "command": "node", "args": ["main.mjs"] },
        "capabilities": { "addresses": [{ "kind": "username", "pattern": "@[a-z0-9_]{2,20}", "example": "@someone" }], "audience": "contacts", "send": ["text"], "check_only": true },
        "auth": [{ "name": "token", "kind": "secret", "label": "Token" }],
        "permissions": {}
    });
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    let main = r#"
import { createInterface } from "node:readline";
import { writeFileSync, existsSync } from "node:fs";
let config = null;
const write = (message) => process.stdout.write(JSON.stringify(message) + "\n");
const handlers = {
  configure: async (params) => {
    config = params;
    if (params.settings?.slow) await new Promise((done) => setTimeout(done, params.settings.slow));
    writeFileSync(`${params.data_dir}/touched`, "x");
    return {};
  },
  health: async () => {
    if (config.settings?.mute) return new Promise(() => {});
    if (config.settings?.slow) await new Promise((done) => setTimeout(done, config.settings.slow));
    const said = { check_only: config.check_only === true, token: config.secrets?.token ?? null, webhook_url: config.webhook_url ?? null, home: process.env.HOME === config.data_dir, folder: existsSync(`${config.data_dir}/touched`) };
    return { state: config.secrets?.token ? "ok" : "needs_setup", reason: JSON.stringify(said), account_label: "@prober", lines: [{ address: "+15550000001", kind: "phone", shared: true, status: "active" }] };
  },
  stop: async () => (setImmediate(() => process.exit(0)), {}),
};
createInterface({ input: process.stdin }).on("line", async (line) => {
  const message = JSON.parse(line);
  if (message.id === undefined) return;
  const handler = handlers[message.method];
  if (!handler) return write({ jsonrpc: "2.0", id: message.id, error: { code: -32601, message: "not supported" } });
  try { write({ jsonrpc: "2.0", id: message.id, result: await handler(message.params ?? {}) }); }
  catch (err) { write({ jsonrpc: "2.0", id: message.id, error: { code: -32000, message: String(err.message ?? err) } }); }
}).on("close", () => process.exit(0));
"#;
    std::fs::write(to.join("main.mjs"), main).unwrap();
    to
}

/// The throwaway folders of the probes of a host whose channels are in
/// `data`, still on disk.
fn probe_folders(data: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(data.join(HOST_FOLDER)).into_iter().flatten().flatten().map(|entry| entry.path()).collect()
}

/// The processes running in a package's folder, where a plugin runs. A
/// plugin writes nowhere a test could look, so it is found by where it is.
#[cfg(target_os = "linux")]
fn running_in(package: &Path) -> Vec<String> {
    let package = std::fs::canonicalize(package).unwrap();
    let there = |entry: &std::fs::DirEntry| std::fs::read_link(entry.path().join("cwd")).is_ok_and(|cwd| cwd == package);
    std::fs::read_dir("/proc").unwrap().flatten().filter(there).map(|entry| entry.file_name().to_string_lossy().into_owned()).collect()
}
#[cfg(not(target_os = "linux"))]
fn running_in(_package: &Path) -> Vec<String> {
    Vec::new()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_probe_runs_the_plugin_on_its_own_check_only_and_leaves_nothing_behind() {
    let data = scratch("probe");
    let package = prober(&data);
    let book = Arc::new(StandInBook::default());
    let host = Host::new(book.clone(), Options { built_in_programs: vec![programs()], ..Options::default() });
    let channel = spec("check", &package, &data);

    // Pasted: given in memory, check-only, no webhook address, its own
    // folder (and HOME); answered with what it found.
    let mut secrets = serde_json::Map::new();
    secrets.insert("token".into(), Value::String("probe-token-123".into()));
    let health = host.probe(channel.clone(), secrets).await.expect("probed");
    assert_eq!(health.state, HealthState::Ok);
    let said: Value = serde_json::from_str(health.reason.as_deref().unwrap()).unwrap();
    assert_eq!(said, json!({ "check_only": true, "token": "probe-token-123", "webhook_url": null, "home": true, "folder": true }));
    assert_eq!(health.account_label.as_deref(), Some("@prober"));
    assert_eq!((health.lines.len(), health.lines[0].shared, health.lines[0].status.as_deref()), (1, true, Some("active")));
    // Gone after: its folder, its process; nothing running, nothing in
    // the book, and the channel's own folder never made.
    assert!(probe_folders(&data).is_empty(), "{:?}", probe_folders(&data));
    until("the probed process ended", || running_in(&package).is_empty().then_some(())).await;
    assert!(host.running().is_empty());
    assert!(book.health().is_empty() && book.received().is_empty(), "the book is never told");
    assert!(!channel.data_dir.exists(), "the channel's own folder is never made");

    // Without the key: what it says, and nothing left either.
    let health = host.probe(channel.clone(), serde_json::Map::new()).await.expect("probed");
    assert_eq!(health.state, HealthState::NeedsSetup);
    assert!(probe_folders(&data).is_empty());

    // One that does not say it honours `check_only`: never started.
    let uncheckable = data.join("uncheckable");
    std::fs::create_dir_all(&uncheckable).unwrap();
    for file in ["icon.svg", "main.mjs"] {
        std::fs::copy(package.join(file), uncheckable.join(file)).unwrap();
    }
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(package.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["capabilities"].as_object_mut().unwrap().remove("check_only");
    std::fs::write(uncheckable.join("pill-plugin.json"), manifest.to_string()).unwrap();
    let refused = host.probe(spec("check", &uncheckable, &data), serde_json::Map::new()).await;
    assert!(matches!(refused, Err(ProbeError::NotCheckable)), "{refused:?}");
    assert!(running_in(&uncheckable).is_empty(), "never started");
    assert!(probe_folders(&data).is_empty());

    // One that never answers: timed out, its process ended and its folder
    // gone all the same.
    let mut mute = channel.clone();
    mute.settings = json!({ "mute": true });
    let started = tokio::time::Instant::now();
    let (refused, seen) = tokio::join!(host.probe(mute, serde_json::Map::new()), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        running_in(&package).len()
    });
    assert!(seen == 1 || !cfg!(target_os = "linux"), "seen while it runs: {seen}");
    assert!(matches!(refused, Err(ProbeError::TimedOut)), "{refused:?}");
    // One deadline for configure and health together, and no graceful stop
    // after it: about 15 s, never 15 s twice.
    assert!(started.elapsed() < Duration::from_secs(18), "one bound: {:?}", started.elapsed());
    assert!(probe_folders(&data).is_empty(), "{:?}", probe_folders(&data));
    until("every probed process ended", || running_in(&package).is_empty().then_some(())).await;

    // Slow at each step, each well within 15 s: one deadline for both, so
    // it times out at about 15 s, where a deadline each would answer.
    let mut slow = channel.clone();
    slow.settings = json!({ "slow": 10_000 });
    let started = tokio::time::Instant::now();
    let refused = host.probe(slow, serde_json::Map::new()).await;
    assert!(matches!(refused, Err(ProbeError::TimedOut)), "{refused:?}");
    assert!(started.elapsed() >= Duration::from_secs(14) && started.elapsed() < Duration::from_secs(18), "one shared deadline: {:?}", started.elapsed());
    assert!(probe_folders(&data).is_empty());

    // A program that is not there: said, and nothing left.
    let missing = data.join("missing");
    std::fs::create_dir_all(&missing).unwrap();
    std::fs::copy(package.join("icon.svg"), missing.join("icon.svg")).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(package.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["run"] = json!({ "command": "pill-no-such-program" });
    std::fs::write(missing.join("pill-plugin.json"), manifest.to_string()).unwrap();
    let refused = host.probe(spec("check", &missing, &data), serde_json::Map::new()).await;
    assert!(matches!(refused, Err(ProbeError::Spawn(_))), "{refused:?}");
    assert!(probe_folders(&data).is_empty());

    // The template as shipped (and so any channel made from it) says it
    // honours a check: started, answered, and nothing left behind.
    let template = pill_dir().join("plugins/template-channel");
    let mut secrets = serde_json::Map::new();
    secrets.insert("token".into(), Value::String("template-token-123".into()));
    let checked = spec("template-check", &template, &data);
    let health = host.probe(checked.clone(), secrets).await.expect("the template is checkable");
    assert_eq!(health.state, HealthState::Ok, "{health:?}");
    let health = host.probe(checked.clone(), serde_json::Map::new()).await.expect("the template is checkable");
    assert_eq!(health.state, HealthState::NeedsSetup, "{health:?}");
    assert!(probe_folders(&data).is_empty(), "{:?}", probe_folders(&data));
    assert!(!checked.data_dir.exists(), "the channel's own folder is never made");
    assert!(host.running().is_empty() && book.health().is_empty() && book.received().is_empty(), "nothing running, the book never told");
}

/// The webhook fixture, asking its `base_url` how the key is as a provider's
/// plugin does: a 403 is keys refused, whoever answered it. With the setting
/// `also`, it asks that address too (a host of its own, no setting of the
/// member's); with `early`, it asks at `configure` and fails there. While the
/// file the setting `says` names is there, its `health` is what that holds and
/// it asks no one; each health in the file `pushes` names it says by itself
/// (`health_changed`), in order.
fn asker(dir: &Path) -> PathBuf {
    let from = fixture("webhook-channel");
    let to = dir.join("asker");
    std::fs::create_dir_all(&to).unwrap();
    for file in ["icon.svg", "pill-plugin.json"] {
        std::fs::copy(from.join(file), to.join(file)).unwrap();
    }
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let ask = r#"
import { connect } from "node:net";
const held = (file) => { try { return JSON.parse(readFileSync(file, "utf8")); } catch { return null; } };
let said = false;
setInterval(() => {
  const file = config?.settings?.pushes;
  const pushed = file && !said && held(file);
  if (!pushed) return;
  said = true;
  for (const health of pushed) notify("health_changed", health);
}, 50);
// Spoken to the proxy as it is, answering at the first bytes back: no Node
// version's own rules on proxies and Host headers.
const get = (url) => new Promise((done) => {
  const proxy = new URL(process.env.HTTP_PROXY);
  const socket = connect(Number(proxy.port), proxy.hostname, () => socket.write(`GET ${url} HTTP/1.1\r\nHost: ${new URL(url).host}\r\nConnection: close\r\n\r\n`));
  socket.once("data", (head) => (done(Number(String(head).split(" ")[1])), socket.destroy()));
  socket.on("error", () => done(0));
});
const refused = async () => {
  for (const url of [config.settings?.base_url, config.settings?.also]) if (url && (await get(`${url}/me`)) === 403) return true;
  return false;
};
"#;
    let patched = main
        .replacen("let config = null;", &format!("{ask}let config = null;"), 1)
        .replacen("    config = params;\n", "    config = params;\n    if (config.settings?.early && (await refused())) throw new Failure(1002, \"the keys were refused\");\n", 1)
        .replacen("    return { state: \"ok\" };", "    const says = config.settings?.says && held(config.settings.says);\n    if (says) return says;\n    if (await refused()) return { state: \"needs_setup\", error_kind: \"auth_failed\", reason: \"the keys were refused\", detail: \"HTTP 403\" };\n    return { state: \"ok\" };", 1);
    assert!(patched.contains("settings?.early") && patched.contains("await refused()) return"), "the fixture was patched");
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    to
}

/// An address on this machine nobody approved. Nothing listens there: the
/// proxy answers for it.
const BLOCKED: &str = "http://127.0.0.1:9";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_address_the_plugin_may_not_reach_is_said_at_its_setting_never_as_refused_keys() {
    let data = scratch("probe-blocked");
    let package = asker(&data);
    let host = Host::new(Arc::new(StandInBook::default()), Options { built_in_programs: vec![programs()], ..Options::default() });
    let probe = |settings: Value| {
        let mut channel = spec("check", &package, &data);
        channel.settings = settings;
        let mut secrets = serde_json::Map::new();
        secrets.insert("token".into(), Value::String("probe-token-123".into()));
        host.probe(channel, secrets)
    };

    // The member's own address, refused at `health` or at `configure`: each
    // time, though the plugin answers the moment it reads the 403.
    for early in [false, true] {
        for _ in 0..5 {
            let health = probe(json!({ "base_url": BLOCKED, "early": early })).await.expect("probed");
            assert_eq!((health.state, health.error_kind.as_deref()), (HealthState::NeedsSetup, Some("invalid_settings")), "{health:?}");
            assert_eq!(health.invalid, vec!["base_url"]);
            assert_eq!(health.reason.as_deref(), Some("Pill blocks 127.0.0.1 for this plugin."));
            assert_eq!(health.detail.as_deref(), Some("Blocked by plugin permissions.network: 127.0.0.1"));
        }
    }

    // A host of the plugin's own: its fault, at no field, and still never
    // the keys'.
    for early in [false, true] {
        let health = probe(json!({ "also": BLOCKED, "early": early })).await.expect("probed");
        assert_eq!((health.state, health.error_kind.as_deref()), (HealthState::Failing, Some("plugin_failed")), "{health:?}");
        assert!(health.invalid.is_empty(), "{health:?}");
        assert_eq!(health.reason.as_deref(), Some("it tried to reach 127.0.0.1, which it may not"));
        assert!(health.detail.as_deref().unwrap_or_default().contains("the keys were refused"), "its own words are kept: {health:?}");
    }

    // Nothing blocked: as it said.
    let health = probe(json!({})).await.expect("probed");
    assert_eq!((health.state, health.error_kind), (HealthState::Ok, None));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_channel_on_a_blocked_address_keeps_saying_so() {
    let data = scratch("running-blocked");
    let package = asker(&data);
    let book = Arc::new(StandInBook::default());
    book.secrets.lock().unwrap().push(("kept".into(), "running-token-123".into()));
    let host = Host::new(book.clone(), Options { built_in_programs: vec![programs()], check_every: None, ..Options::default() });
    let mut channel = spec("line", &package, &data);
    channel.settings = json!({ "base_url": BLOCKED });
    channel.secrets = vec![("token".into(), "kept".into())];
    host.start(channel).await.expect("started");
    // Past the watch's own look at the refusals (every 500 ms), which says
    // less: never put over what the ask made of them.
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let healths = book.health();
    assert!(!healths.is_empty());
    for (_, health) in &healths {
        assert_eq!((health.state, health.error_kind.as_deref(), health.invalid.clone()), (HealthState::NeedsSetup, Some("invalid_settings"), vec!["base_url".to_owned()]), "{healths:?}");
    }
    assert_eq!(host.last_health("line").and_then(|health| health.error_kind).as_deref(), Some("invalid_settings"));
    host.stop("line").await;
}

/// [`asker`] running as `line` with these settings, its key kept.
async fn asking(name: &str, settings: impl FnOnce(&Path) -> Value) -> (Arc<Host>, Arc<StandInBook>, PathBuf) {
    let data = scratch(name);
    let package = asker(&data);
    let book = Arc::new(StandInBook::default());
    book.secret_is("kept", "running-token-123");
    let host = Host::new(book.clone(), Options { built_in_programs: vec![programs()], check_every: None, ..Options::default() });
    let mut channel = spec("line", &package, &data);
    // The files a test tells it things by: approved, as a member would.
    std::fs::create_dir_all(data.join("told")).unwrap();
    channel.approved.files.push(data.join("told").display().to_string());
    channel.settings = settings(&data);
    channel.secrets = vec![("token".into(), "kept".into())];
    host.start(channel).await.expect("started");
    (host, book, data)
}

/// Past the watch's own look at the refusals, every 500 ms.
const WATCHED: Duration = Duration::from_millis(1300);

/// `value` in `file`, whole at once: the plugin never reads half of it.
fn put(file: &Path, value: &Value) {
    let part = file.with_extension("part");
    std::fs::write(&part, value.to_string()).unwrap();
    std::fs::rename(part, file).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_host_refused_before_never_hides_keys_refused_now() {
    let (host, _book, data) = asking("refused-before", |data| json!({ "also": BLOCKED, "says": data.join("told/says.json") })).await;
    // Refused as it was first asked: that is what failed.
    assert_eq!(host.last_health("line").and_then(|health| health.error_kind).as_deref(), Some("plugin_failed"));
    tokio::time::sleep(WATCHED).await;
    // Asked again, it reaches for no one the proxy refuses, and its keys
    // are refused by its provider: said as it is, though the proxy still
    // keeps the host of before.
    put(&data.join("told/says.json"), &json!({ "state": "needs_setup", "error_kind": "auth_failed", "reason": "the provider refused these keys", "invalid": ["token"] }));
    let health = host.health("line").await.expect("asked");
    assert_eq!(host.refused("line"), vec!["127.0.0.1"], "still kept");
    assert_eq!((health.state, health.error_kind.as_deref(), health.reason.as_deref(), health.invalid.clone()), (HealthState::NeedsSetup, Some("auth_failed"), Some("the provider refused these keys"), vec!["token".to_owned()]), "{health:?}");
    host.stop("line").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_own_word_of_refused_keys_is_read_with_its_blocked_address() {
    let (host, book, data) = asking("refused-pushed", |data| json!({ "base_url": BLOCKED, "pushes": data.join("told/pushes.json") })).await;
    // The watch has had its look, so what follows is the plugin's word alone.
    tokio::time::sleep(WATCHED).await;
    // A word that it works first, so that the next is news whatever it says.
    put(
        &data.join("told/pushes.json"),
        &json!([
            { "state": "ok", "reason": "marker" },
            { "state": "needs_setup", "error_kind": "auth_failed", "reason": "the provider refused these keys", "invalid": ["token"] },
        ]),
    );
    let after = until("what it said after the marker", || {
        let healths = book.health();
        let marker = healths.iter().position(|(_, health)| health.reason.as_deref() == Some("marker"))?;
        healths.get(marker + 1).map(|(_, health)| health.clone())
    })
    .await;
    assert_eq!((after.state, after.error_kind.as_deref(), after.invalid.clone()), (HealthState::NeedsSetup, Some("invalid_settings"), vec!["base_url".to_owned()]), "{after:?}");
    host.stop("line").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_watch_never_puts_less_over_what_an_ask_made_of_a_refusal() {
    let (host, book, _data) = asking("refused-watched", |_| json!({ "also": BLOCKED })).await;
    tokio::time::sleep(WATCHED).await;
    let healths = book.health();
    assert!(!healths.is_empty());
    for (_, health) in &healths {
        assert_eq!((health.state, health.error_kind.as_deref()), (HealthState::Failing, Some("plugin_failed")), "{healths:?}");
    }
    assert_eq!(host.last_health("line").map(|health| health.state), Some(HealthState::Failing));
    host.stop("line").await;
}
