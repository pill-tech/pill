//! Accounts' models as a catalog: found at a subscription, or named by
//! hand, each on or off, with what it can do.
//!
//! - A subscription's models are what it lists (`hub.models_discovered`,
//!   which the hub's upkeep writes once it asks): indexed and on, the
//!   models Pill had for it before replaced. A member turns any of them
//!   off, sets what one can do, or adds one of their own; what is found
//!   again keeps all of that. A failed look keeps the models it has.
//! - An API provider's models are named by hand with what each can do;
//!   what it lists for its key is offered, off.
//! - `accounts.list` gives each account's catalog and where its models
//!   come from, and the model Naming and Memory run on (`auto_models`):
//!   the explicit map's where a subscription serves it, else the default
//!   model, at `low` for naming and the highest effort for memory;
//!   `providers.list` where each harness's and preset's come from.
//! - Only the hub writes what was found; a thread never changes a catalog.
//!
//! Run with `cargo test -p pill-hub --test models model_catalog::`.

use crate::common;

use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::ModelsDiscovered;
use pill_proto::{Account, AccountState, Actor, Applied, Command, Envelope, FoundModel, MemberId, Model, ModelSource, Rejected, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const NOW: i64 = 1_900_000_000_000;

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    clock: Arc<ManualClock>,
    _scratch: Scratch,
}

async fn start_hub(name: &str) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(NOW));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    Hubbed { hub, owner, clock, _scratch: scratch }
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.member(), command)).await
    }

    async fn found(&self, id: &str, account: &str, models: &[FoundModel], error: Option<&str>) {
        let command = Command::HubModelsDiscovered(ModelsDiscovered { account: account.into(), models: models.to_vec(), error: error.map(str::to_owned), hidden: Vec::new() });
        self.hub.record.hub(id.to_owned(), command).await.expect("written");
    }

    async fn account(&self, name: &str) -> Account {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<Account>(&name)).await.unwrap().expect("the account")
    }

    async fn model(&self, name: &str) -> Option<Model> {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<Model>(&name)).await.unwrap()
    }

    async fn read(&self, name: &str) -> Value {
        use pill_hub::clock::Clock as _;
        let with = pill_hub::registry::ReadWith { now: self.clock.now(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        Box::pin(pill_hub::board::read(&self.hub.record, &with, &self.member(), name, json!({}))).await.unwrap()
    }

    fn names(&self) -> Vec<String> {
        self.hub.keys.secret_names().into_iter().map(|(name, _)| name).collect()
    }

    async fn record_text(&self) -> String {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let accounts = self.hub.record.read(|store| store.all::<Account>()).await.unwrap();
        format!("{}{}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&accounts).unwrap())
    }
}

fn found(name: &str) -> FoundModel {
    FoundModel { name: name.into(), id: name.into(), ..FoundModel::default() }
}

fn on(row: &Account) -> Vec<&str> {
    row.models.keys().map(String::as_str).collect()
}

/// Claude's sign-in, by pasting a token (no provider is called for it).
async fn signed_in_claude(h: &Hubbed, name: &str, model: &str) {
    h.feed(&format!("add-{name}"), "account.add", json!({ "name": name, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { model: "" } })).await.expect("added");
    h.feed(&format!("start-{name}"), "account.sign_in", json!({ "account": name })).await.expect("started");
    h.feed(&format!("finish-{name}"), "account.finish_sign_in", json!({ "account": name, "pasted": format!("sk-ant-oat01-{}", name.replace(' ', "-")) })).await.expect("signed in");
    assert_eq!(h.account(name).await.state, AccountState::Ok);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscriptions_models_are_indexed_toggled_given_caps_and_kept_when_found_again() {
    let h = start_hub("catalog-subscription").await;
    // Not signed in yet: nothing to ask with.
    h.feed("add-0", "account.add", json!({ "name": "Spare", "kind": "sign_in", "provider": "codex", "format": "", "address": "", "models": { "gpt-x": "" } })).await.unwrap();
    assert!(matches!(h.feed("disc-0", "account.discover_models", json!({ "account": "Spare" })).await, Err(Rejected::Invalid { .. })));
    signed_in_claude(&h, "Claude Max", "claude-old").await;
    // Asked: taken (with no gateway here, nothing is sent).
    h.feed("disc-1", "account.discover_models", json!({ "account": "Claude Max" })).await.expect("asked");

    // What the subscription lists replaces what Pill had: each on, each a
    // model of the workspace, with what it can do from its id.
    h.found("found-1", "Claude Max", &[found("claude-opus-5-5"), FoundModel { display_name: Some("Claude Haiku 5.5".into()), ..found("claude-haiku-5-5") }, found("claude-sonnet-5-5")], None).await;
    let row = h.account("Claude Max").await;
    assert_eq!(on(&row), ["claude-haiku-5-5", "claude-opus-5-5", "claude-sonnet-5-5"]);
    assert!(row.catalog.models.values().all(|m| m.source == ModelSource::Discovered && m.enabled));
    assert!(row.catalog.discovery.as_ref().is_some_and(|d| d.ok && d.found == 3 && d.at == NOW));
    let haiku = &row.catalog.models["claude-haiku-5-5"];
    assert_eq!((haiku.tier, haiku.caps.is_small_fast, haiku.caps.supports_tools, haiku.display_name.as_deref()), (pill_proto::ModelTier::Small, true, true, Some("Claude Haiku 5.5")));
    assert_eq!(row.catalog.models["claude-opus-5-5"].tier, pill_proto::ModelTier::Large);
    for model in ["claude-opus-5-5", "claude-haiku-5-5", "claude-sonnet-5-5"] {
        let served = h.model(model).await.expect("a model of the workspace");
        assert!(served.accounts.contains(&"Claude Max".to_owned()), "{served:?}");
    }

    // Turned off, and given what it can do, by hand.
    h.feed("off-1", "account.set_model", json!({ "account": "Claude Max", "model": "claude-opus-5-5", "enabled": false })).await.expect("off");
    assert!(!h.model("claude-opus-5-5").await.unwrap().accounts.contains(&"Claude Max".to_owned()));
    h.feed("caps-1", "account.set_model", json!({ "account": "Claude Max", "model": "claude-haiku-5-5", "caps": { "supports_vision": false, "context_window": 64000 } })).await.expect("caps");
    let row = h.account("Claude Max").await;
    assert_eq!(on(&row), ["claude-haiku-5-5", "claude-sonnet-5-5"]);
    let haiku = &row.catalog.models["claude-haiku-5-5"];
    assert!(haiku.caps_set && !haiku.caps.supports_vision && haiku.caps.context_window == Some(64_000));
    assert!(matches!(h.feed("caps-2", "account.set_model", json!({ "account": "Claude Max", "model": "claude-haiku-5-5", "caps": { "context_window": 1_000_000_000_000u64 } })).await, Err(Rejected::Invalid { .. })));
    assert!(matches!(h.feed("caps-3", "account.set_model", json!({ "account": "Claude Max", "model": "claude-haiku-5-5", "caps": { "max_output_tokens": 1_000_000_000_000u64 } })).await, Err(Rejected::Invalid { .. })));

    // Found again, with one new: what the member did stays, the new one is on.
    h.found("found-2", "Claude Max", &[found("claude-opus-5-5"), FoundModel { supports_vision: Some(true), ..found("claude-haiku-5-5") }, found("claude-fable-5-2"), found("claude-sonnet-5-5")], None).await;
    let row = h.account("Claude Max").await;
    assert_eq!(on(&row), ["claude-fable-5-2", "claude-haiku-5-5", "claude-sonnet-5-5"]);
    assert!(!row.catalog.models["claude-opus-5-5"].enabled && !row.catalog.models["claude-haiku-5-5"].caps.supports_vision);

    // One it lists is only turned off; none is added to it by hand: Claude
    // Code runs only the models it lists itself.
    assert!(matches!(h.feed("rm-1", "account.remove_model", json!({ "account": "Claude Max", "model": "claude-sonnet-5-5" })).await, Err(Rejected::Invalid { .. })));
    assert!(matches!(h.feed("mine-1", "account.set_model", json!({ "account": "Claude Max", "model": "my-opus", "id": "claude-opus-5-5", "caps": { "supports_tools": false } })).await, Err(Rejected::Invalid { .. })));
    assert!(!h.account("Claude Max").await.catalog.models.contains_key("my-opus"));
    assert!(matches!(h.feed("mine-2", "account.set_model", json!({ "account": "Claude Max", "model": "bad", "id": "two words" })).await, Err(Rejected::Invalid { .. })));

    // A failed look keeps the models, and says why.
    let before = on(&h.account("Claude Max").await).iter().map(|s| s.to_string()).collect::<Vec<_>>();
    h.found("found-3", "Claude Max", &[], Some("its models answered 503")).await;
    h.found("found-4", "Claude Max", &[], None).await;
    let row = h.account("Claude Max").await;
    assert_eq!(on(&row), before.iter().map(String::as_str).collect::<Vec<_>>());
    let discovery = row.catalog.discovery.clone().unwrap();
    assert!(!discovery.ok && discovery.cause.as_deref() == Some("it listed no models"), "{discovery:?}");

    // The read: each catalog, where its models come from, and the model
    // Naming and Memory run on: the map's, at the effort for each use.
    let read = h.read("accounts.list").await;
    let max = read["accounts"].as_array().unwrap().iter().find(|a| a["name"] == "Claude Max").unwrap().clone();
    assert_eq!(max["model_source"], "discovered");
    assert_eq!(max["catalog"]["models"]["claude-haiku-5-5"]["caps"]["is_small_fast"], true);
    assert_eq!(max["catalog"]["models"]["claude-opus-5-5"]["enabled"], false);
    let auto = read["auto_models"].clone();
    assert_eq!(auto["map"], json!({ "claude": "claude-haiku-5-5", "codex": "gpt-6-luna", "gemini": "gemini-4-hydrogen" }));
    assert_eq!(auto["efforts"], json!({ "naming": "low", "memory": "medium" }));
    // A sign-in is its harness's alone: Naming and Memory never run on it.
    assert!(auto["naming"]["claude"].is_null() && auto["memory"]["claude"].is_null(), "{auto}");
    // Nothing mapped is served for Codex or Gemini, and no default model: none.
    assert!(auto["naming"]["codex"].is_null() && auto["naming"]["fallback"].is_null(), "{auto}");
    // The workspace's default model is the fallback, never a guess.
    h.feed("def-1", "workspace.set_default_model", json!({ "model": "claude-sonnet-5-5" })).await.expect("default set");
    let auto = h.read("accounts.list").await["auto_models"].clone();
    assert_eq!((auto["naming"]["codex"]["source"].as_str(), auto["naming"]["codex"]["model"].as_str(), auto["naming"]["codex"]["effort"].as_str()), (Some("default"), Some("claude-sonnet-5-5"), Some("low")));
    assert_eq!(auto["memory"]["fallback"]["model"], "claude-sonnet-5-5");
    // The mapped model turned off: the default, though another small model is on.
    h.feed("off-2", "account.set_model", json!({ "account": "Claude Max", "model": "claude-haiku-5-5", "enabled": false })).await.unwrap();
    h.found("found-5", "Claude Max", &[found("claude-haiku-4-5"), found("claude-haiku-5-5"), found("claude-sonnet-5-5"), found("claude-opus-5-5"), found("claude-fable-5-2")], None).await;
    assert!(h.account("Claude Max").await.catalog.models["claude-haiku-4-5"].enabled);
    let auto = h.read("accounts.list").await["auto_models"].clone();
    assert_eq!((auto["naming"]["claude"]["source"].as_str(), auto["naming"]["claude"]["model"].as_str()), (Some("default"), Some("claude-sonnet-5-5")));

    // Only the hub writes what was found; a thread never changes a catalog.
    let written = h.feed("hub-1", "hub.models_discovered", json!({ "account": "Claude Max", "models": [{ "name": "evil" }] })).await;
    assert!(matches!(written, Err(Rejected::HubOnly { .. })), "{written:?}");
    let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    let asked = h.hub.way.send(thread, None, "account.set_model", json!({ "account": "Claude Max", "model": "claude-opus-5-5", "enabled": true }), vec![]).await;
    assert!(asked.as_ref().map_or(true, |a| !matches!(a.output, pill_proto::Output::Done)), "{asked:?}");
    assert!(!h.account("Claude Max").await.catalog.models["claude-opus-5-5"].enabled);
    // A key account of old lists nothing.
    h.feed("key-1", "account.add", json!({ "name": "Old Key", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example", "credential": "key-old", "models": { "m": "" } })).await.unwrap();
    assert!(matches!(h.feed("disc-2", "account.discover_models", json!({ "account": "Old Key" })).await, Err(Rejected::Invalid { .. })));
    h.hub.stop().await;
}

/// A provider's stand-in: lists `models` for any key.
async fn provider(models: &'static [&'static str]) -> (String, Arc<Mutex<Vec<String>>>, Arc<AtomicU16>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let keys = Arc::new(Mutex::new(Vec::new()));
    let status = Arc::new(AtomicU16::new(200));
    let (ks, st) = (keys.clone(), status.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let (ks, st) = (ks.clone(), st.clone());
            tokio::spawn(async move {
                let mut got = Vec::new();
                let mut buf = [0u8; 4096];
                while !String::from_utf8_lossy(&got).contains("\r\n\r\n") {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n]);
                }
                for line in String::from_utf8_lossy(&got).lines() {
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("authorization:") {
                        let at = line.len() - value.len();
                        ks.lock().unwrap().push(line[at..].trim().trim_start_matches("Bearer ").to_owned());
                    }
                }
                let status = st.load(Ordering::SeqCst);
                let body = json!({ "data": models.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }).to_string();
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    (url, keys, status)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_providers_models_carry_caps_and_what_it_lists_is_offered_off() {
    let h = start_hub("catalog-api").await;
    let (url, seen, _) = provider(&["lab/big", "lab/mini-fast", "lab/vision"]).await;
    let key = "sk-lab-pasted-0123456789abcdef";
    h.feed(
        "add-1",
        "api_provider.add",
        json!({ "name": "Lab", "preset": "custom", "base_url": url, "wire": "openai_compatible",
                "models": { "big": "lab/big" }, "caps": { "big": { "supports_tools": false, "context_window": 32000 } }, "harnesses": ["opencode", "pi"], "key": key }),
    )
    .await
    .expect("added");
    // Caps for a model it does not serve: refused.
    let refused = h.feed("add-2", "api_provider.add", json!({ "name": "Lab 2", "preset": "custom", "base_url": url, "wire": "openai_compatible", "models": { "big": "lab/big" }, "caps": { "other": { "supports_tools": false } }, "verify": false, "key": key })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    let row = h.account("Lab").await;
    let big = row.catalog.models["big"].clone();
    assert_eq!((big.source, big.enabled, big.caps_set, big.caps.supports_tools, big.caps.context_window), (ModelSource::Custom, true, true, false, Some(32_000)));

    // What it lists for its key, asked after the add: offered, off; the
    // model named by hand by its id is not listed twice.
    let by = std::time::Instant::now() + Duration::from_secs(15);
    let row = loop {
        let row = h.account("Lab").await;
        if row.catalog.discovery.is_some() {
            break row;
        }
        assert!(std::time::Instant::now() < by, "never asked: {:?}", row.catalog);
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert_eq!(row.catalog.models.keys().collect::<Vec<_>>(), ["big", "lab/mini-fast", "lab/vision"]);
    assert_eq!(on(&row), ["big"]);
    assert!(!row.catalog.models["lab/mini-fast"].enabled && row.catalog.models["lab/mini-fast"].caps.is_small_fast);
    assert!(seen.lock().unwrap().iter().all(|k| k == key));

    // Taken up, it is served; given caps through the provider's own command.
    h.feed("on-1", "account.set_model", json!({ "account": "Lab", "model": "lab/vision", "enabled": true })).await.expect("on");
    h.feed("set-1", "api_provider.set_model", json!({ "name": "Lab", "model": "lab/vision", "id": "lab/vision", "caps": { "supports_vision": true } })).await.expect("caps");
    let row = h.account("Lab").await;
    assert_eq!(on(&row), ["big", "lab/vision"]);
    assert!(row.catalog.models["lab/vision"].caps.supports_vision);
    assert!(h.model("lab/vision").await.is_some());
    // An offer can be taken away; asked again, it is offered again.
    h.feed("rm-1", "account.remove_model", json!({ "account": "Lab", "model": "lab/mini-fast" })).await.expect("removed");
    assert!(!h.account("Lab").await.catalog.models.contains_key("lab/mini-fast"));
    h.feed("disc-1", "account.discover_models", json!({ "account": "Lab" })).await.expect("asked");
    let by = std::time::Instant::now() + Duration::from_secs(15);
    while !h.account("Lab").await.catalog.models.contains_key("lab/mini-fast") {
        assert!(std::time::Instant::now() < by, "never offered again");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(!h.account("Lab").await.catalog.models["lab/mini-fast"].enabled);
    // A model named by hand leaves with its removal.
    h.feed("rm-2", "api_provider.remove_model", json!({ "name": "Lab", "model": "big" })).await.expect("removed");
    assert!(!h.account("Lab").await.catalog.models.contains_key("big"));

    // Reads: where models come from, for each preset and harness.
    let read = h.read("accounts.list").await;
    let lab = read["accounts"].as_array().unwrap().iter().find(|a| a["name"] == "Lab").unwrap().clone();
    assert_eq!(lab["model_source"], "custom");
    assert_eq!(lab["catalog"]["models"]["lab/vision"]["caps"]["supports_vision"], true);
    let providers = h.read("providers.list").await;
    assert_eq!(providers["harness_model_sources"]["opencode"], "custom");
    assert_eq!(providers["harness_model_sources"]["pi"], "custom");
    assert_eq!(providers["harness_model_sources"]["claude-code"], "discovered");
    assert_eq!(providers["harness_model_sources"]["antigravity"], "discovered");
    // Muse Code's Meta sign-in lists its models (`/muse-code/models`, asked
    // for by the hub with the minted key).
    assert_eq!(providers["harness_model_sources"]["muse"], "discovered");
    let claude = providers["providers"].as_array().unwrap().iter().find(|p| p["id"] == "claude").unwrap().clone();
    assert_eq!(claude["model_source"], "discovered");
    let muse = providers["providers"].as_array().unwrap().iter().find(|p| p["id"] == "muse").unwrap().clone();
    assert_eq!(muse["model_source"], "discovered");
    let anthropic = providers["api_presets"].as_array().unwrap().iter().find(|p| p["preset"] == "anthropic").unwrap().clone();
    assert_eq!(anthropic["model_source"], "custom");
    let haiku = anthropic["models"].as_array().unwrap().iter().find(|m| m["id"] == "claude-haiku-5-5").unwrap().clone();
    assert_eq!((haiku["caps"]["is_small_fast"].as_bool(), haiku["tier"].as_str()), (Some(true), Some("small")));

    // Never the key.
    assert!(!h.record_text().await.contains(key));
    assert!(h.names().iter().any(|n| n == "api:lab"));
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_model_is_added_by_hand_to_a_sign_in_and_a_providers_turned_off_keeps_its_caps() {
    let h = start_hub("catalog-custom-off").await;
    signed_in_claude(&h, "Claude Max", "claude-old").await;
    h.found("found-1", "Claude Max", &[found("claude-opus-5-5"), found("claude-haiku-5-5")], None).await;
    let caps = json!({ "supports_tools": false, "supports_reasoning": true, "supports_vision": true, "context_window": 123456, "is_small_fast": true });
    // Claude Code lists its own models: none is added to its sign-in by hand.
    assert!(matches!(h.feed("mine-1", "account.set_model", json!({ "account": "Claude Max", "model": "my-model", "id": "vendor/my-model-x", "caps": caps, "display_name": "Mine" })).await, Err(Rejected::Invalid { .. })));
    assert!(!h.account("Claude Max").await.catalog.models.contains_key("my-model"));

    // An API provider's model named by hand: the same.
    h.feed("api-1", "api_provider.add", json!({ "name": "Lab", "preset": "anthropic", "models": { "claude-x": "", "claude-y": "" }, "caps": { "claude-y": { "supports_vision": false, "context_window": 64000 } }, "verify": false, "key": "sk-ant-lab" })).await.expect("added");
    h.feed("api-off", "account.set_model", json!({ "account": "Lab", "model": "claude-y", "enabled": false })).await.expect("off");
    let lab = h.account("Lab").await;
    assert!(!lab.models.contains_key("claude-y"));
    let y = lab.catalog.models.get("claude-y").cloned().expect("kept");
    assert_eq!((y.enabled, y.caps.supports_vision, y.caps.context_window), (false, false, Some(64_000)));
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_providers_hand_added_model_turned_off_survives_a_siblings_removal_with_its_caps() {
    let h = start_hub("catalog-api-off-sibling").await;
    h.feed("api-1", "api_provider.add", json!({ "name": "Lab", "preset": "anthropic", "models": { "claude-x": "", "claude-z": "" }, "verify": false, "key": "sk-ant-lab" })).await.expect("added");
    let caps = json!({ "supports_tools": false, "supports_reasoning": true, "supports_vision": true, "context_window": 77777, "is_small_fast": true });
    h.feed("mine-1", "account.set_model", json!({ "account": "Lab", "model": "claude-mine", "id": "claude-mine-1", "caps": caps, "display_name": "Mine" })).await.expect("added by hand");
    let want = pill_proto::ModelCaps { supports_tools: false, supports_reasoning: true, supports_vision: true, context_window: Some(77_777), max_output_tokens: None, is_small_fast: true, ..Default::default() };
    h.feed("mine-off", "account.set_model", json!({ "account": "Lab", "model": "claude-mine", "enabled": false })).await.expect("off");
    let row = h.account("Lab").await;
    assert!(!row.models.contains_key("claude-mine"));
    assert!(!row.catalog.models["claude-mine"].enabled);

    // A sibling removed through the provider: the one turned off stays,
    // off, with all it can do.
    h.feed("rm-1", "api_provider.remove_model", json!({ "name": "Lab", "model": "claude-z" })).await.expect("removed");
    let row = h.account("Lab").await;
    assert!(!row.catalog.models.contains_key("claude-z"));
    assert_eq!(on(&row), ["claude-x"]);
    let kept = row.catalog.models.get("claude-mine").cloned().expect("survives a sibling's removal");
    assert_eq!(
        (kept.source, kept.enabled, kept.caps_set, kept.caps, kept.id.as_str(), kept.display_name.as_deref()),
        (ModelSource::Custom, false, true, want, "claude-mine-1", Some("Mine"))
    );

    // Back on: served with the caps it had.
    h.feed("mine-on", "account.set_model", json!({ "account": "Lab", "model": "claude-mine", "enabled": true })).await.expect("on");
    let row = h.account("Lab").await;
    assert_eq!(row.models.get("claude-mine").map(String::as_str), Some("claude-mine-1"));
    let back = &row.catalog.models["claude-mine"];
    assert_eq!((back.enabled, back.caps_set, back.caps), (true, true, want));
    h.hub.stop().await;
}

/// A member who sets only a model's limits, at the provider's add or on
/// the model later, says nothing of whether it reasons, sees or calls
/// tools: `GET /v1/models` leaves those unknown for a model of no known
/// family, and says `false` only where the member said it. An output
/// larger than the window given beside it is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn limits_set_by_hand_never_say_an_unknown_model_cannot_reason_or_see() {
    use pill_proto::GatewayModelCaps;
    let h = start_hub("catalog-limits-only").await;
    h.feed(
        "api-1",
        "api_provider.add",
        json!({ "name": "Lab", "preset": "custom", "base_url": "https://lab.invalid/v1", "wire": "openai_compatible",
                "models": { "ergo-next": "", "custom-v1": "lab/custom-v1", "plain": "lab/plain" },
                "caps": { "custom-v1": { "context_window": 131072 } }, "verify": false, "key": "sk-lab-limits" }),
    )
    .await
    .expect("added");
    h.feed("set-1", "account.set_model", json!({ "account": "Lab", "model": "ergo-next", "caps": { "max_output_tokens": 48000 } })).await.expect("set");
    h.feed("set-2", "account.set_model", json!({ "account": "Lab", "model": "lab-new", "id": "lab/new", "caps": { "context_window": 64000 } })).await.expect("added by hand");
    h.feed("set-3", "account.set_model", json!({ "account": "Lab", "model": "plain", "caps": { "supports_reasoning": false, "supports_vision": false, "supports_tools": false } })).await.expect("set");
    let row = h.account("Lab").await;
    assert!(["custom-v1", "ergo-next", "lab-new", "plain"].iter().all(|m| row.catalog.models[*m].caps_set));
    let caps = pill_hub::gateway::model_caps_of(&row, &std::collections::HashMap::new());
    assert_eq!(caps["custom-v1"], GatewayModelCaps { context_window: Some(131_072), ..Default::default() });
    assert_eq!(caps["lab-new"], GatewayModelCaps { context_window: Some(64_000), ..Default::default() });
    // `ergo` reasons by its id; nothing else said.
    assert_eq!(caps["ergo-next"], GatewayModelCaps { max_output_tokens: Some(48_000), supports_reasoning: Some(true), ..Default::default() });
    assert_eq!(caps["plain"], GatewayModelCaps { supports_reasoning: Some(false), supports_vision: Some(false), supports_tools: Some(false), ..Default::default() });

    // More output than its window: refused, on the model and at the add.
    let refused = h.feed("set-4", "account.set_model", json!({ "account": "Lab", "model": "plain", "caps": { "context_window": 8000, "max_output_tokens": 16000 } })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    let refused = h.feed("api-2", "api_provider.add", json!({ "name": "Lab 2", "preset": "custom", "base_url": "https://lab.invalid/v1", "wire": "openai_compatible", "models": { "m": "" }, "caps": { "m": { "context_window": 4096, "max_output_tokens": 8192 } }, "verify": false, "key": "sk-lab-limits" })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    // Equal, or one of them forgotten (0): taken.
    h.feed("set-5", "account.set_model", json!({ "account": "Lab", "model": "plain", "caps": { "context_window": 8000, "max_output_tokens": 8000 } })).await.expect("equal");
    h.feed("set-6", "account.set_model", json!({ "account": "Lab", "model": "plain", "caps": { "context_window": 0, "max_output_tokens": 16000 } })).await.expect("window forgotten");
    h.hub.stop().await;
}

/// Muse Code's ladder, as its older hosts imply it (the node's
/// `FALLBACK_TIERS`) and its family offers it.
const MUSE_LADDER: &[&str] = &["low", "medium", "high", "xhigh", "max"];
/// What a node's Muse Code reports for a model, `minimal` to `max`.
const NODE_LADDER: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];

impl Hubbed {
    /// A Muse Code sign-in held at the hub, and the harness added.
    async fn muse(&self) {
        self.feed("add-muse-harness", "harness.add", json!({ "name": "muse", "version": "1" })).await.expect("the harness added");
        self.feed("add-muse", "account.add", json!({ "name": "Muse", "kind": "sign_in", "provider": "muse", "format": "responses", "address": "https://api.meta.ai", "models": {} })).await.expect("added");
    }

    /// A node's Muse Code lists `models`, each at `efforts`.
    async fn node_lists(&self, id: &str, models: &[&str], efforts: &[&str]) {
        let models = models
            .iter()
            .map(|m| pill_proto::wire::DiscoveredHarnessModel { id: (*m).into(), efforts: efforts.iter().map(|e| (*e).to_owned()).collect(), ..Default::default() })
            .collect();
        let command = Command::HubHarnessModelsDiscovered(pill_proto::command::HarnessModelsDiscovered { harness: "muse".into(), models, keep_unlisted: false });
        self.hub.record.hub(id.to_owned(), command).await.expect("written");
    }
}

/// Muse Code's models found at the hub (`hub.models_discovered`) and listed
/// by a node's Muse Code (`hub.harness_models_discovered`), in either order:
/// the hub first, its family's whole ladder (`low` to `max`) stands, and
/// the node's list after it never takes the account's model over; the node
/// first, its own ladder (`minimal` to `max`) stands, and the hub's family
/// ladder after it never narrows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn muses_ladder_holds_whether_the_hub_or_a_node_lists_its_models_first() {
    // The hub first, a node after.
    let h = start_hub("muse-hub-first").await;
    h.muse().await;
    h.found("hub-first", "Muse", &[found("muse-wonder-1.0"), found("muse-spark-1.3")], None).await;
    for m in ["muse-wonder-1.0", "muse-spark-1.3"] {
        let row = h.model(m).await.unwrap_or_else(|| panic!("{m}"));
        assert_eq!(row.efforts, MUSE_LADDER, "{m}: its family's whole ladder, not `low` to `high`");
    }
    h.node_lists("node-second", &["muse-wonder-1.0", "muse-spark-1.3"], &["low"]).await;
    for m in ["muse-wonder-1.0", "muse-spark-1.3"] {
        assert_eq!(h.model(m).await.unwrap().efforts, MUSE_LADDER, "{m}: the node never takes the account's model over");
    }
    // Found again at the hub: still the whole ladder.
    h.found("hub-again", "Muse", &[found("muse-wonder-1.0"), found("muse-spark-1.3")], None).await;
    assert_eq!(h.model("muse-wonder-1.0").await.unwrap().efforts, MUSE_LADDER);
    drop(h);

    // A node first, the hub after.
    let h = start_hub("muse-node-first").await;
    h.muse().await;
    h.node_lists("node-first", &["muse-wonder-1.0"], NODE_LADDER).await;
    assert_eq!(h.model("muse-wonder-1.0").await.expect("listed by the node").efforts, NODE_LADDER);
    h.found("hub-second", "Muse", &[found("muse-wonder-1.0")], None).await;
    let wonder = h.model("muse-wonder-1.0").await.unwrap();
    assert_eq!(wonder.efforts, NODE_LADDER, "the node's own ladder stands: the hub's family ladder never narrows it");
    assert_eq!(h.account("Muse").await.models.keys().map(String::as_str).collect::<Vec<_>>(), ["muse-wonder-1.0"]);
}
