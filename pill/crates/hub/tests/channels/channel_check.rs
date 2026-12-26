//! `channel.check`: what was pasted for a channel, tried before any of it
//! is kept. The plugin runs on its own in a throwaway folder and says how
//! the channel would be; nothing is written to the record or the key store,
//! whether the check passes or fails, and the folder is gone after. A field
//! left blank, or keys another channel runs on, is said before any plugin
//! is started. Only the member checks: a thread never holds a raw key.
//!
//! Also: pairing a channel right after it is added waits for the hub to
//! start it, and the link shown says where it goes and when it runs out.
//!
//! Run with `cargo test -p pill-hub --test channels channel_check::`.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_plugin::manifest::Package;
use pill_proto::{Actor, Applied, Command, Envelope, MemberId, PluginSource, Rejected};
use pill_record::RecordStore as _;
use serde_json::{json, Value};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const PLUGIN: &str = "dev.example.channel";

/// The legacy webhook fixture, its webhook checked by a plain header, its
/// pairing a link given at once.
fn package(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join("example-channel");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let handlers = "const handlers = {\n  async pair_start() { return { show: { kind: \"code\", value: \"pill-amber-cove-krtv\", code: \"pill-amber-cove-krtv\", to: \"+15550000001\" } }; },\n";
    let patched = main.replacen("const handlers = {\n", handlers, 1);
    assert!(patched.contains("async pair_start"), "the fixture was patched");
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    manifest["features"] = json!(["pairing"]);
    // The legacy webhook fixture keeps nothing and starts nothing in a check, and says so.
    assert_eq!(manifest["capabilities"]["check_only"], true, "the fixture honours a check as shipped");
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

struct Hubbed {
    hub: Hub,
    clock: Arc<ManualClock>,
    owner: MemberId,
    data: PathBuf,
    scratch: Scratch,
}

impl Hubbed {
    async fn start(name: &str) -> Hubbed {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(1_900_000_000_000));
        let mut config = Config::at(&data);
        config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        Hubbed { hub, clock, owner, data, scratch }
    }

    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.member(), command)).await
    }

    async fn check(&self, id: &str, args: Value) -> Value {
        let applied = self.feed(id, "channel.check", args).await.unwrap_or_else(|why| panic!("checked: {why:?}"));
        assert!(applied.events.is_empty() && !applied.replayed, "{applied:?}");
        let said = serde_json::to_value(&applied.output).unwrap();
        assert_eq!(said["kind"], "channel_checked", "{said}");
        assert_eq!(said["ok"].as_bool().unwrap(), said.get("error_kind").is_none(), "ok exactly when there is no trouble: {said}");
        said
    }

    fn names(&self) -> Vec<String> {
        self.hub.keys.secret_names().into_iter().map(|(name, _)| name).collect()
    }

    /// What a check could keep: the channels, the key store's names, and
    /// any event a check's own command id caused. (The hub writes rows of
    /// its own in the background, so the revision is no measure.) With the
    /// record's rows, events and files as text, for a value never written.
    async fn kept(&self) -> (String, Vec<String>, Vec<String>, String) {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let channels = self.hub.record.read(|store| store.all::<pill_proto::Channel>()).await.unwrap();
        let caused: Vec<String> = events
            .iter()
            .filter_map(|event| serde_json::to_value(&event.cause).ok())
            .filter_map(|cause| cause["id"].as_str().map(str::to_owned))
            .filter(|id| id.starts_with("check-"))
            .collect();
        let mut files = String::new();
        for entry in std::fs::read_dir(&self.data).unwrap().flatten() {
            if entry.file_name().to_string_lossy().starts_with("record") && entry.path().is_file() {
                files.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
            }
        }
        let text = format!("{}{}{files}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&channels).unwrap());
        (serde_json::to_string(&channels).unwrap(), self.names(), caused, text)
    }
}

/// What a check could keep, without the record's whole text.
fn same(kept: &(String, Vec<String>, Vec<String>, String)) -> (String, Vec<String>, Vec<String>) {
    (kept.0.clone(), kept.1.clone(), kept.2.clone())
}

/// The throwaway folders of a hub's probes still on disk.
fn probe_folders(data: &Path) -> Vec<PathBuf> {
    let probes = |entry: &std::fs::DirEntry| entry.file_name().to_string_lossy().starts_with("probe-");
    std::fs::read_dir(data.join(pill_plugin::host::HOST_FOLDER)).into_iter().flatten().flatten().filter(probes).map(|entry| entry.path()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_check_tries_what_was_pasted_and_keeps_nothing_whatever_it_finds() {
    let h = Hubbed::start("channel-check").await;
    let dir = package(&h.scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    h.feed("install", "plugin.install", serde_json::to_value(&install).unwrap()).await.expect("installed");
    let token = "check-token-0123456789";

    // A required field left blank: said before anything is started.
    let before = h.kept().await;
    let said = h.check("check-1", json!({ "plugin": PLUGIN })).await;
    assert_eq!((said["ok"].clone(), said["state"].clone(), said["error_kind"].clone(), said["missing"].clone()), (json!(false), json!("invalid"), json!("missing_fields"), json!(["token"])), "{said}");
    assert_eq!(same(&h.kept().await), same(&before), "a failed check keeps nothing");
    assert!(before.2.is_empty(), "no check's id caused anything");

    // Pasted: the plugin, run on its own, takes the key. Nothing kept,
    // nowhere, and its folder is gone.
    let said = h.check("check-2", json!({ "plugin": PLUGIN, "secrets": [{ "name": "token", "value": token }] })).await;
    assert_eq!((said["ok"].clone(), said["state"].clone()), (json!(true), json!("ok")), "{said}");
    let after = h.kept().await;
    assert_eq!(same(&after), same(&before), "a passed check keeps nothing");
    assert!(!after.3.contains(token), "the key is written nowhere");
    assert!(probe_folders(&h.data).is_empty(), "the probe's folder is gone: {:?}", probe_folders(&h.data));
    // Told again (the same id), it checks again: never a record's replay.
    let again = h.check("check-2", json!({ "plugin": PLUGIN, "secrets": [{ "name": "token", "value": token }] })).await;
    assert_eq!(again["ok"], true);
    assert_eq!(same(&h.kept().await), same(&before));

    // Kept for a channel, the same keys checked for a new one: the channel
    // already on them is named, and no plugin started on its keys.
    h.feed("add", "channel.add", json!({ "name": "Line A", "plugin": PLUGIN, "secrets": [{ "name": "token", "value": token }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    // The running line writes its own health as it likes: from here what
    // a check could keep is the key store's, and the key in the record.
    let names = h.names();
    let said = h.check("check-3", json!({ "plugin": PLUGIN, "secrets": [{ "name": "token", "value": token }] })).await;
    assert_eq!((said["ok"].clone(), said["error_kind"].clone(), said["conflict"].clone()), (json!(false), json!("conflict_in_use"), json!({ "kind": "channel", "channel": "Line A" })), "{said}");
    assert!(!said.to_string().contains(token), "the key is never said back");
    // Line A checking itself, its token left blank: its kept one is tried.
    let said = h.check("check-4", json!({ "plugin": PLUGIN, "channel": "Line A" })).await;
    assert_eq!((said["ok"].clone(), said["state"].clone()), (json!(true), json!("ok")), "{said}");
    assert_eq!(h.names(), names, "nothing kept for a channel's own check either");
    let kept = h.kept().await;
    assert!(!kept.3.contains(token), "the key is written nowhere");
    assert!(kept.2.is_empty(), "no check's id caused anything");

    // An unknown plugin, or channel: refused in words.
    assert!(matches!(h.feed("check-5", "channel.check", json!({ "plugin": "dev.example.none" })).await, Err(Rejected::Invalid { .. })));
    assert!(matches!(h.feed("check-6", "channel.check", json!({ "plugin": PLUGIN, "channel": "No such line" })).await, Err(Rejected::Invalid { .. })));

    // A thread the record does not know never checks (TP-3: a known one
    // checks kept secrets by `secret_ref` alone, never a raw key:
    // `tp3_secret_safe_setup`).
    let thread = Actor::Thread { thread: "thr_01ARZ3NDEKTSV4RRFFQ69G5FAV".parse().unwrap() };
    let command: Command = serde_json::from_value(json!({ "name": "channel.check", "args": { "plugin": PLUGIN } })).unwrap();
    let refused = h.hub.way.apply(Envelope::new("check-7".to_owned(), thread, command)).await;
    assert!(matches!(refused, Err(Rejected::MembersOnly { .. })), "{refused:?}");
    assert_eq!(h.names(), names);
    assert!(probe_folders(&h.data).is_empty(), "every probe's folder is gone: {:?}", probe_folders(&h.data));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_address_the_plugin_may_not_reach_is_said_at_its_field_never_as_refused_keys() {
    let h = Hubbed::start("channel-check-blocked").await;
    let dir = package(&h.scratch.dir);
    // As the built-in channels do: a 403 from its address reads as keys
    // refused.
    let main = std::fs::read_to_string(dir.join("main.mjs")).unwrap();
    let ask = concat!(
        "    const { connect } = await import(\"node:net\");\n",
        "    const proxy = new URL(process.env.HTTP_PROXY);\n",
        "    const url = config.settings?.base_url;\n",
        "    const status = url && (await new Promise((done) => { const socket = connect(Number(proxy.port), proxy.hostname, () => socket.write(`GET ${url}/me HTTP/1.1\\r\\nHost: ${new URL(url).host}\\r\\n\\r\\n`)); socket.once(\"data\", (head) => (done(Number(String(head).split(\" \")[1])), socket.destroy())); socket.on(\"error\", () => done(0)); }));\n",
        "    if (status === 403) return { state: \"needs_setup\", error_kind: \"auth_failed\", reason: \"the provider refused these keys\" };\n",
        "    return { state: \"ok\" };",
    );
    let patched = main.replacen("    return { state: \"ok\" };", ask, 1);
    assert_ne!(patched, main, "the fixture was patched");
    std::fs::write(dir.join("main.mjs"), patched).unwrap();
    install(&h, &dir).await;
    let secrets = json!([{ "name": "token", "value": "check-token-0123456789" }]);

    let said = h.check("check-1", json!({ "plugin": PLUGIN, "secrets": secrets, "settings": { "base_url": "http://127.0.0.1:9" } })).await;
    assert_eq!((said["ok"].clone(), said["error_kind"].clone(), said["invalid"].clone()), (json!(false), json!("invalid_settings"), json!(["base_url"])), "{said}");
    assert_eq!(said["reason"], "Pill blocks 127.0.0.1 for this plugin.", "{said}");
    assert_eq!(said["detail"], "Blocked by plugin permissions.network: 127.0.0.1", "{said}");

    // Left at its default: the check passes.
    let said = h.check("check-2", json!({ "plugin": PLUGIN, "secrets": secrets })).await;
    assert_eq!(said["ok"], true, "{said}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_missing_a_required_field_is_refused_before_its_secrets_are_kept() {
    let h = Hubbed::start("channel-required").await;
    let dir = package(&h.scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    h.feed("install", "plugin.install", serde_json::to_value(&install).unwrap()).await.expect("installed");
    let names = h.names();
    let refused = h.feed("add", "channel.add", json!({ "name": "Line", "plugin": PLUGIN, "secrets": [{ "name": "webhook", "value": "a-webhook-secret" }] })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("API token")), "{refused:?}");
    assert_eq!(h.names(), names, "the pasted webhook secret was never kept");
    // Given, it is added; a change that would drop it is refused.
    h.feed("add-2", "channel.add", json!({ "name": "Line", "plugin": PLUGIN, "setting_up": true, "secrets": [{ "name": "token", "value": "t-0123456789" }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    let refused = h.feed("update", "channel.update", json!({ "channel": "Line", "secrets": [{ "name": "webhook", "secret_ref": "channel:line:webhook" }] })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    // A new token pasted beside the kept webhook secret: taken.
    h.feed("update-2", "channel.update", json!({ "channel": "Line", "secrets": [{ "name": "token", "value": "t-new-0123456789" }, { "name": "webhook", "secret_ref": "channel:line:webhook" }] })).await.expect("updated");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pairing_right_after_a_channel_is_added_waits_for_it_to_start_and_says_when_it_runs_out() {
    let h = Hubbed::start("pair-after-add").await;
    let dir = package(&h.scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    h.feed("install", "plugin.install", serde_json::to_value(&install).unwrap()).await.expect("installed");
    h.feed("add", "channel.add", json!({ "name": "Line", "plugin": PLUGIN, "setting_up": true, "secrets": [{ "name": "token", "value": "t-0123456789" }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    // At once, before the hub has started it.
    let started = h.feed("pair", "channel.pair_start", json!({ "channel": "Line" })).await.unwrap_or_else(|why| panic!("pairing started: {why:?}"));
    let said = serde_json::to_value(&started.output).unwrap();
    assert_eq!((said["kind"].clone(), said["show"]["kind"].clone(), said["show"]["to"].clone()), (json!("channel_pairing"), json!("code"), json!("+15550000001")), "{said}");
    assert_eq!(said["show"]["ttl_ms"], 600_000, "{said}");
    assert_eq!(said["show"]["expires_at"], 1_900_000_000_000_i64 + 600_000, "{said}");
    // Cancelled: said so, never an error.
    let cancelled = h.feed("cancel", "channel.pair_cancel", json!({ "channel": "Line" })).await.expect("cancelled");
    let said = serde_json::to_value(&cancelled.output).unwrap();
    assert_eq!((said["paired"].clone(), said["state"].clone()), (json!(false), json!("cancelled")), "{said}");
    // Removed while being set up: always, and its pairing with it.
    h.feed("remove", "channel.remove", json!({ "channel": "Line" })).await.expect("removed");
}

/// An address on this machine that keeps the paths it is asked for: how a
/// plugin, which writes nowhere a test could look, says what it did.
struct Told {
    url: String,
    asked: Arc<std::sync::Mutex<Vec<String>>>,
}

impl Told {
    fn start() -> Told {
        use std::io::{BufRead, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let kept = asked.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut lines = std::io::BufReader::new(&stream).lines().map_while(Result::ok);
                let path = lines.next().and_then(|line| line.split(' ').nth(1).map(str::to_owned)).unwrap_or_default();
                for _ in lines.take_while(|line| !line.is_empty()) {}
                kept.lock().unwrap().push(path);
                let _ = (&stream).write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        Told { url, asked }
    }

    fn times(&self, path: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|asked| *asked == path).count()
    }
}

/// The legacy webhook fixture, its claim a phrase taken when `claim.json` is written to
/// its folder, and what it reads in written to `emit.json` there, as a
/// provider read again after a restart.
fn claiming(dir: &Path, id: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join(id);
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let handlers = concat!(
        "setInterval(() => { if (!config) return; const file = `${config.data_dir}/emit.json`; let said; try { said = JSON.parse(readFileSync(file, \"utf8\")); unlinkSync(file); } catch { return; } for (const one of said) notify(\"received\", { from: { kind: \"username\", address: one.from }, parts: [{ kind: \"text\", text: one.text }], at: Date.now(), id: one.id, conversation: { kind: \"direct\" }, event: \"message\" }); }, 100);\n",
        "const handlers = {\n",
        "  async pair_start() { return { show: { kind: \"code\", value: \"pill-amber-cove-krtv\", code: \"pill-amber-cove-krtv\" } }; },\n",
        "  async pair_finish() { const file = `${config.data_dir}/claim.json`; for (let i = 0; i < 100; i++) { try { const claim = JSON.parse(readFileSync(file, \"utf8\")); unlinkSync(file); return claim; } catch {} await new Promise((done) => setTimeout(done, 100)); } return { paired: false }; },\n",
    );
    // Each health is told to the address in the setting `tell` ([`Told`]):
    // at `/mark` when asked in a check, at `/ask` of a running channel.
    let marked = concat!(
        "  async health() {\n",
        "    if (config?.settings?.tell) {\n",
        "      const { connect } = await import(\"node:net\");\n",
        "      const [proxy, to] = [new URL(process.env.HTTP_PROXY), new URL(config.settings.tell)];\n",
        "      await new Promise((done) => { const socket = connect(Number(proxy.port), proxy.hostname, () => socket.write(`GET ${to.origin}/${config.check_only ? \"mark\" : \"ask\"} HTTP/1.1\\r\\nHost: ${to.host}\\r\\n\\r\\n`)); socket.once(\"data\", () => (done(), socket.destroy())); socket.on(\"error\", done); });\n",
        "    }\n",
    );
    let patched = main
        .replacen("import { createWriteStream,", "import { unlinkSync, createWriteStream,", 1)
        .replacen("const handlers = {\n", handlers, 1)
        .replacen("  async health() {\n", marked, 1);
    assert!(patched.contains("unlinkSync, createWriteStream") && patched.contains("emit.json") && patched.contains("settings.tell"), "the fixture was patched");
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    manifest["id"] = json!(id.replace('-', "."));
    manifest["name"] = json!(format!("Example ({id})"));
    manifest["features"] = json!(["pairing"]);
    manifest["permissions"]["network"].as_array_mut().unwrap().push(json!("127.0.0.1"));
    assert_eq!(manifest["capabilities"]["check_only"], true, "the fixture honours a check as shipped");
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

async fn install(h: &Hubbed, dir: &Path) {
    let install = pill_hub::channels::install_of(&Package::open(dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    h.feed(&format!("install-{}", install.id), "plugin.install", serde_json::to_value(&install).unwrap()).await.expect("installed");
}

/// A `dev.pill.*` plugin is pill's own: only the hub installs it.
async fn install_built_in(h: &Hubbed, dir: &Path) {
    let install = pill_hub::channels::install_of(&Package::open(dir).unwrap(), PluginSource::BuiltIn).unwrap();
    h.hub.record.apply(Envelope::new(format!("install-{}", install.id), Actor::Hub, Command::HubPluginBuiltIn(install))).await.expect("installed");
}

async fn channel_row(h: &Hubbed, name: &str) -> pill_proto::Channel {
    let name = name.to_owned();
    h.hub.record.read(move |store| store.find::<pill_proto::Channel>(&name)).await.unwrap().expect("the channel")
}

/// What reached the member's assistant thread, by its words.
async fn assistant_heard(h: &Hubbed) -> Vec<String> {
    let thread = h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().and_then(|ws| ws.assistant_thread);
    let Some(thread) = thread else { return Vec::new() };
    let row = h.hub.record.read(move |store| store.find::<pill_proto::Thread>(thread.as_str())).await.unwrap().unwrap();
    let events = h.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    let mut heard: Vec<String> = row.queued.iter().map(|queued| queued.text.clone()).collect();
    heard.extend(events.iter().filter(|event| event.kind == pill_proto::EventKind::ChannelReceived).map(|event| event.detail.to_string()));
    heard
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_used_claim_read_again_or_texted_twice_is_never_a_message_and_never_counted() {
    let h = Hubbed::start("claim-replay").await;
    let dir = claiming(&h.scratch.dir, "dev-example-claim");
    install(&h, &dir).await;
    h.feed("add", "channel.add", json!({ "name": "Line", "plugin": "dev.example.claim", "assistant": true, "setting_up": true, "secrets": [{ "name": "token", "value": "t-0123456789" }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    h.feed("pair", "channel.pair_start", json!({ "channel": "Line" })).await.expect("pairing started");
    let folder = std::fs::read_dir(h.data.join("channels")).unwrap().flatten().map(|entry| entry.path()).next().expect("the channel's folder");
    std::fs::write(folder.join("claim.json"), json!({ "paired": true, "member_address": { "kind": "username", "address": "@owner" } }).to_string()).unwrap();
    let mut paired = Value::Null;
    for n in 0..60 {
        let finished = h.feed(&format!("finish-{n}"), "channel.pair_finish", json!({ "channel": "Line" })).await.expect("finished");
        paired = serde_json::to_value(&finished.output).unwrap();
        if paired["paired"] == true {
            break;
        }
    }
    assert_eq!((paired["paired"].clone(), paired["state"].clone()), (json!(true), json!("paired")), "{paired}");
    assert_eq!(channel_row(&h, "Line").await.member_address.map(|at| at.address), Some("@owner".to_owned()));
    // The claim read again (a provider's re-read after a restart), the
    // phrase texted twice in other words, and then a real hello.
    let emit = json!([
        { "from": "@owner", "text": "pill-amber-cove-krtv", "id": "claim-again" },
        { "from": "@owner", "text": "  PILL amber cove KRTV! ", "id": "claim-twice" },
        { "from": "@owner", "text": "hello there", "id": "hello-1" }
    ]);
    std::fs::write(folder.join("emit.json"), emit.to_string()).unwrap();
    // The line holds a burst until it is quiet, by the hub's clock.
    let mut inbound = 0;
    for _ in 0..100 {
        let _ = h.clock.advance(1_000);
        inbound = channel_row(&h, "Line").await.traffic.inbound;
        if inbound > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    // Settle: anything still in flight lands first.
    for _ in 0..10 {
        let _ = h.clock.advance(1_000);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    let heard = assistant_heard(&h).await;
    assert!(heard.iter().any(|said| said.contains("hello there")), "the hello arrived: {heard:?}");
    assert!(!heard.iter().any(|said| said.to_lowercase().contains("amber")), "the claim never did: {heard:?}");
    assert_eq!((inbound, channel_row(&h, "Line").await.traffic.inbound), (1, 1), "only the hello is counted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_channel_moved_to_another_plugin_carries_none_of_the_old_ones_keys_or_settings() {
    let h = Hubbed::start("switch-keys").await;
    let (one, two) = (claiming(&h.scratch.dir, "dev-example-one"), claiming(&h.scratch.dir, "dev-example-two"));
    install(&h, &one).await;
    install(&h, &two).await;
    h.feed("add", "channel.add", json!({ "name": "Line", "plugin": "dev.example.one", "setting_up": true, "settings": { "base_url": "https://one.example.com" }, "secrets": [{ "name": "token", "value": "old-token-0123456789" }, { "name": "webhook", "value": "old-webhook-secret" }] })).await.expect("added");
    let old: Vec<String> = channel_row(&h, "Line").await.secrets.iter().map(|secret| secret.secret_ref.clone()).collect();
    assert!(old.iter().all(|name| h.names().contains(name)), "{old:?}");
    // Both plugins name their key `token`: moved without a new one, the
    // old plugin's is never carried over.
    let refused = h.feed("move-1", "channel.update", json!({ "channel": "Line", "plugin": "dev.example.two" })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("API token")), "{refused:?}");
    let refused = h.feed("move-2", "channel.update", json!({ "channel": "Line", "plugin": "dev.example.two", "secrets": [{ "name": "token" }, { "name": "webhook" }] })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "a blank name keeps nothing of the old plugin's: {refused:?}");
    assert_eq!(channel_row(&h, "Line").await.plugin.as_deref(), Some("dev.example.one"));
    // With its own keys: moved, the old settings gone, the old keys let go.
    h.feed("move-3", "channel.update", json!({ "channel": "Line", "plugin": "dev.example.two", "secrets": [{ "name": "token", "value": "new-token-0123456789" }, { "name": "webhook", "value": "new-webhook-secret" }] })).await.expect("moved");
    let row = channel_row(&h, "Line").await;
    assert_eq!(row.plugin.as_deref(), Some("dev.example.two"));
    assert!(row.settings.adapter.get("base_url").is_none(), "{:?}", row.settings);
    let names = h.names();
    assert!(row.secrets.iter().all(|secret| !old.contains(&secret.secret_ref) && names.contains(&secret.secret_ref)), "{:?} {old:?}", row.secrets);
    assert!(old.iter().all(|name| !names.contains(name)), "the old plugin's keys are let go: {names:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_running_one_reader_channel_checked_on_its_own_keys_is_answered_live_and_nothing_is_started() {
    let h = Hubbed::start("one-reader").await;
    // As WhatsApp: one reader a key, a second cuts the first off.
    let dir = claiming(&h.scratch.dir, "dev-pill-whatsapp");
    install_built_in(&h, &dir).await;
    let told = Told::start();
    let settings = json!({ "tell": told.url });
    h.feed("add", "channel.add", json!({ "name": "WA", "plugin": "dev.pill.whatsapp", "settings": settings, "secrets": [{ "name": "token", "value": "wa-token-0123456789" }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    // Running: it has said how it is.
    let needs = pill_proto::Needs::Channel { channel: "WA".into() }.key();
    for _ in 0..150 {
        let key = needs.clone();
        if h.hub.record.read(move |store| store.find::<pill_proto::Health>(&key)).await.unwrap().is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    let marked = || told.times("/mark");
    let asked = || told.times("/ask");
    // The health the hub kept of the channel: a write of its own each time
    // the running plugin is asked.
    let hub = &h.hub;
    let kept_health = || async move {
        let events = hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        events.iter().filter_map(|event| serde_json::to_value(&event.cause).ok()).filter(|cause| cause["id"].as_str().is_some_and(|id| id.starts_with("channel-health:WA:"))).count()
    };
    assert!(asked() >= 1, "its start asked it how it is");
    let (asks_before, kept_before) = (asked(), kept_health().await);
    // Its own kept key, and the same key pasted again, on the settings it
    // runs on (a trailing `/` or a default spelled out the same): answered
    // from the health it last said. No second reader started, the running
    // plugin not asked, and nothing written.
    let said = h.check("check-live-1", json!({ "plugin": "dev.pill.whatsapp", "channel": "WA", "settings": settings })).await;
    assert_eq!(said["ok"], true, "{said}");
    let said = h.check("check-live-2", json!({ "plugin": "dev.pill.whatsapp", "channel": "WA", "settings": settings, "secrets": [{ "name": "token", "value": "wa-token-0123456789" }] })).await;
    assert_eq!(said["ok"], true, "{said}");
    let mut spelled = settings.clone();
    spelled["base_url"] = json!("https://api.example.com/");
    let said = h.check("check-live-2b", json!({ "plugin": "dev.pill.whatsapp", "channel": "WA", "settings": spelled, "secrets": [{ "name": "token", "value": "wa-token-0123456789" }] })).await;
    assert_eq!(said["ok"], true, "{said}");
    assert_eq!(marked(), 0, "nothing was started on the live channel's key");
    assert_eq!(asked(), asks_before, "the running plugin was not asked");
    assert_eq!(kept_health().await, kept_before, "no health was written for the check");
    // The same key on another address is another channel: probed, as
    // ever, and the live one still not asked.
    let mut moved = settings.clone();
    moved["base_url"] = json!("https://staging.example.com");
    h.check("check-live-moved", json!({ "plugin": "dev.pill.whatsapp", "channel": "WA", "settings": moved, "secrets": [{ "name": "token", "value": "wa-token-0123456789" }] })).await;
    assert_eq!(marked(), 1, "a changed base_url is probed");
    assert_eq!(asked(), asks_before, "the running plugin was not asked");
    // Another key is tried on its own, as ever.
    h.check("check-live-3", json!({ "plugin": "dev.pill.whatsapp", "channel": "WA", "settings": settings, "secrets": [{ "name": "token", "value": "another-token-0123456789" }] })).await;
    assert_eq!(marked(), 2, "a new key is probed");
}

/// A thread's `channel.pair_start` is asked of the member; his yes is done
/// by the hub as him and answers him with the line's claim
/// (`channel_pairing`), which the thread is never handed (TP-3 Review 2:
/// the e2e of what Review 1 P1-3 tested in parts).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_threads_claim_is_started_on_the_members_yes_and_answers_him_alone() {
    let h = Hubbed::start("pair-on-yes").await;
    let dir = package(&h.scratch.dir);
    let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
    h.feed("install", "plugin.install", serde_json::to_value(&install).unwrap()).await.expect("installed");
    h.feed("add", "channel.add", json!({ "name": "Line", "plugin": PLUGIN, "setting_up": true, "secrets": [{ "name": "token", "value": "t-0123456789" }, { "name": "webhook", "value": "a-webhook-secret" }] })).await.expect("added");
    h.feed("harness", "harness.add", json!({ "name": "a-harness", "version": "1" })).await.expect("a harness");
    let created = h.feed("thread", "thread.create", json!({ "title": "Setting up the line", "harness": "a-harness" })).await.expect("a thread");
    let thread = match created.output {
        pill_proto::Output::Created { row } => pill_proto::ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let as_thread = Actor::Thread { thread: thread.clone() };
    let start: Command = serde_json::from_value(json!({ "name": "channel.pair_start", "args": { "channel": "Line" } })).unwrap();
    let raised = h.hub.way.apply(Envelope::new("thread-pair".to_owned(), as_thread.clone(), start)).await.expect("asked");
    let said = serde_json::to_value(&raised.output).unwrap();
    assert!(said["ask"]["id"].is_string(), "a thread's claim is asked of the member: {said}");
    assert!(!said.to_string().contains("pill-amber-cove-krtv"), "the thread was handed the claim: {said}");
    let ask = said["ask"]["id"].as_str().unwrap_or_else(|| panic!("{said}")).to_owned();
    let change = said["ask"]["parts"].as_array().unwrap().iter().find(|p| p["spec"]["kind"] == "change").unwrap_or_else(|| panic!("{said}"))["id"].as_str().unwrap().to_owned();
    // His yes: the hub starts the claim as him, and answers him with it.
    let yes = h.feed("yes", "ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" }, "through": "the app" })).await.unwrap_or_else(|why| panic!("the yes: {why:?}"));
    let said = serde_json::to_value(&yes.output).unwrap();
    assert_eq!((said["kind"].clone(), said["show"]["kind"].clone(), said["show"]["code"].clone()), (json!("channel_pairing"), json!("code"), json!("pill-amber-cove-krtv")), "{said}");
    h.feed("cancel", "channel.pair_cancel", json!({ "channel": "Line" })).await.expect("cancelled");
}
