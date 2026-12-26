//! API providers and routing between sign-ins and them.
//!
//! An API provider's key is pasted in Settings: the hub tries it at the
//! provider's base URL (a stand-in here, which sees the key), keeps it in its
//! own store under a name it picks (`api:<name>`), and only that name reaches
//! the record. Rotated, the same name holds the new key; removed, the key
//! goes. A refused key, a base URL that is not HTTPS (or this machine's, or a
//! `.tail` name), or a preset pointed elsewhere keeps nothing. A thread is
//! never offered the command that carries a key.
//!
//! Routing: each family (`claude`, `codex`, `gemini`) goes by
//! `oauth_only`, `api_only` or `oauth_with_api_fallback` (the default once
//! a provider is there), and the picker falls back to the API providers
//! when every sign-in is rate-limited or out of quota, and back once one
//! has room. `accounts.list` says which route serves each family now.
//!
//! Run with `cargo test -p pill-hub --test models api_providers::`.

use crate::common;

use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Account, AccountState, Actor, Applied, Command, Envelope, MemberId, Rejected, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const NOW: i64 = 1_900_000_000_000;

struct Hubbed {
    hub: Hub,
    owner: MemberId,
    data: std::path::PathBuf,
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
    Hubbed { hub, owner, data, clock, _scratch: scratch }
}

impl Hubbed {
    fn member(&self) -> Actor {
        Actor::Member { member: self.owner.clone() }
    }

    async fn feed(&self, id: &str, name: &str, args: Value) -> Result<Applied, Rejected> {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.member(), command)).await
    }

    async fn send(&self, name: &str, args: Value) -> Result<Applied, Rejected> {
        self.hub.way.send(self.member(), None, name, args, vec![]).await
    }

    fn names(&self) -> Vec<String> {
        self.hub.keys.secret_names().into_iter().map(|(name, _)| name).collect()
    }

    fn version(&self, name: &str) -> Option<u64> {
        self.hub.keys.secret_names().into_iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// Whether a secret is kept under `name`. Its value is the hub's
    /// alone: what was kept is seen by what the hub sends with it.
    fn has(&self, name: &str) -> bool {
        self.names().iter().any(|n| n == name)
    }

    async fn account(&self, name: &str) -> Option<Account> {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<Account>(&name)).await.unwrap()
    }

    async fn views(&self) -> Vec<pill_proto::AccountView> {
        self.hub.record.read(|store| store.accounts()).await.unwrap()
    }

    /// Every byte the record keeps: its events, rows and files.
    async fn record_text(&self) -> String {
        let events = self.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
        let accounts = self.hub.record.read(|store| store.all::<Account>()).await.unwrap();
        let ws = self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap();
        let mut files = String::new();
        for entry in std::fs::read_dir(&self.data).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("record") && entry.path().is_file() {
                files.push_str(&String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()));
            }
        }
        format!("{}{}{}{files}", serde_json::to_string(&events).unwrap(), serde_json::to_string(&accounts).unwrap(), serde_json::to_string(&ws).unwrap())
    }

    async fn read(&self, name: &str) -> Value {
        let with = pill_hub::registry::ReadWith { now: self.clock_now(), transcripts: None, past: None, places: None, way: None, stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        Box::pin(pill_hub::board::read(&self.hub.record, &with, &self.member(), name, json!({}))).await.unwrap()
    }

    fn clock_now(&self) -> i64 {
        use pill_hub::clock::Clock as _;
        self.clock.now()
    }
}

/// A provider's stand-in: lists its models for a key, or refuses it, as
/// `status` says; remembers each key it was sent.
struct Provider {
    url: String,
    status: Arc<AtomicU16>,
    keys: Arc<Mutex<Vec<String>>>,
    calls: Arc<AtomicUsize>,
}

async fn provider(models: &'static [&'static str]) -> Provider {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let status = Arc::new(AtomicU16::new(200));
    let keys = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::new(AtomicUsize::new(0));
    let (st, ks, cs) = (status.clone(), keys.clone(), calls.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let (st, ks, cs) = (st.clone(), ks.clone(), cs.clone());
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
                cs.fetch_add(1, Ordering::SeqCst);
                let head = String::from_utf8_lossy(&got).to_string();
                for line in head.lines() {
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("x-api-key:").or_else(|| lower.strip_prefix("authorization:")) {
                        let at = line.len() - value.len();
                        ks.lock().unwrap().push(line[at..].trim().trim_start_matches("Bearer ").to_owned());
                    }
                }
                let status = st.load(Ordering::SeqCst);
                let body = if status == 200 {
                    json!({ "data": models.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }).to_string()
                } else {
                    json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid x-api-key" } }).to_string()
                };
                let reply = format!("HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    Provider { url, status, keys, calls }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_providers_key_is_tried_kept_by_the_hub_rotated_tested_and_let_go_never_written() {
    let h = start_hub("api-provider-kept").await;
    let p = provider(&["router/claude-x", "router/other"]).await;
    let key = "sk-or-v1-pasted-0123456789abcdef";
    h.feed(
        "cmd-api-1",
        "api_provider.add",
        json!({ "name": "My Router", "preset": "custom", "label": "My router", "base_url": format!("{}/", p.url), "wire": "anthropic",
                "models": { "claude-x": "router/claude-x" }, "harnesses": ["claude-code", "OpenCode"], "key": key }),
    )
    .await
    .expect("added");
    // Tried before it was kept (and asked for its models after): only it.
    let tried = p.keys.lock().unwrap().clone();
    assert!(!tried.is_empty() && tried.iter().all(|k| k == key), "the key was tried at the provider: {tried:?}");
    let row = h.account("My Router").await.expect("its account");
    assert_eq!(row.credential, "api:my-router", "the hub named the secret");
    assert_eq!((row.kind, row.format.as_str(), row.address.as_str(), row.billed_by_use), (pill_proto::AccountKind::Key, "messages", p.url.as_str(), true));
    assert_eq!(row.models.get("claude-x").map(String::as_str), Some("router/claude-x"));
    let api = row.api.clone().expect("an API provider");
    assert_eq!((api.preset, api.wire, api.label.as_str()), (pill_proto::ApiPreset::Custom, pill_proto::ApiWire::Anthropic, "My router"));
    assert_eq!(api.harnesses, ["claude-code", "opencode"]);
    assert!(api.tested.as_ref().is_some_and(|t| t.ok), "{api:?}");
    assert!(h.has("api:my-router"));
    assert!(!h.record_text().await.contains(key), "never written");
    // What is kept is what the hub sends when it tries the key again.
    h.feed("cmd-api-2", "api_provider.test", json!({ "name": "My Router" })).await.expect("tested");
    assert_eq!(p.keys.lock().unwrap().last().map(String::as_str), Some(key));

    // Rotated: the same name, a newer version, the new key; tried first.
    let before = h.version("api:my-router").unwrap();
    let rotated = "sk-or-v1-rotated-9876543210fedcba";
    h.send("api_provider.update", json!({ "name": "My Router", "key": rotated })).await.expect("rotated");
    assert!(h.version("api:my-router").unwrap() > before);
    assert_eq!(p.keys.lock().unwrap().last().map(String::as_str), Some(rotated), "tried before it was kept");
    h.feed("cmd-api-2b", "api_provider.test", json!({ "name": "My Router" })).await.expect("tested");
    assert_eq!(p.keys.lock().unwrap().last().map(String::as_str), Some(rotated), "the new key is the one kept");
    let text = h.record_text().await;
    assert!(!text.contains(rotated) && !text.contains(key));

    // A change never points the account at another secret.
    h.feed("cmd-api-3", "api_provider.update", json!({ "name": "My Router", "label": "Router", "credential": "api:someone-else" })).await.expect("labelled");
    let row = h.account("My Router").await.unwrap();
    assert_eq!((row.credential.as_str(), row.api.as_ref().unwrap().label.as_str()), ("api:my-router", "Router"));

    // A custom model id, added and removed.
    h.feed("cmd-api-4", "api_provider.set_model", json!({ "name": "My Router", "model": "other-model", "id": "router/other" })).await.expect("model added");
    assert_eq!(h.account("My Router").await.unwrap().models.get("other-model").map(String::as_str), Some("router/other"));
    h.feed("cmd-api-5", "api_provider.remove_model", json!({ "name": "My Router", "model": "other-model" })).await.expect("model removed");
    assert!(!h.account("My Router").await.unwrap().models.contains_key("other-model"));
    assert!(h.feed("cmd-api-5b", "api_provider.set_model", json!({ "name": "My Router", "model": "x", "id": "two words" })).await.is_err());

    // Tested now, against a provider that turns the key down.
    p.status.store(401, Ordering::SeqCst);
    h.feed("cmd-api-6", "api_provider.test", json!({ "name": "My Router" })).await.expect("tested");
    let tested = h.account("My Router").await.unwrap().api.unwrap().tested.unwrap();
    assert!(!tested.ok && tested.cause.as_deref().is_some_and(|c| !c.contains(rotated)), "{tested:?}");
    p.status.store(200, Ordering::SeqCst);
    h.feed("cmd-api-7", "api_provider.test", json!({ "name": "My Router" })).await.expect("tested again");
    assert!(h.account("My Router").await.unwrap().api.unwrap().tested.unwrap().ok);

    // Removed: the key goes with it.
    h.feed("cmd-api-8", "api_provider.remove", json!({ "name": "My Router" })).await.expect("removed");
    assert!(h.account("My Router").await.is_none());
    assert!(!h.names().iter().any(|n| n.starts_with("api:")), "{:?}", h.names());
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_misaddressed_or_threads_provider_keeps_nothing() {
    let h = start_hub("api-provider-refused").await;
    let p = provider(&["m"]).await;
    let names = h.names();
    let key = "sk-refused-0123456789";
    // The provider turns the key down: refused as the key's fault.
    p.status.store(401, Ordering::SeqCst);
    let refused = h.feed("cmd-r-1", "api_provider.add", json!({ "name": "Lab", "preset": "custom", "base_url": p.url, "wire": "openai_compatible", "models": { "m": "" }, "key": key })).await;
    assert!(matches!(&refused, Err(Rejected::KeyRefused { field, .. }) if field == "key"), "{refused:?}");
    assert_eq!(h.names(), names, "nothing kept");
    assert!(h.account("Lab").await.is_none());
    // Base URLs that are not HTTPS, this machine's or a .tail name; a
    // preset pointed elsewhere; no key at all.
    for (n, args) in [
        (2, json!({ "name": "Lab", "preset": "custom", "base_url": "http://10.0.0.5:8080", "wire": "anthropic", "key": key })),
        (3, json!({ "name": "Lab", "preset": "custom", "base_url": "https://user:pw@models.example", "wire": "anthropic", "key": key })),
        (4, json!({ "name": "Lab", "preset": "custom", "base_url": "ftp://models.example", "wire": "anthropic", "key": key })),
        (5, json!({ "name": "Lab", "preset": "custom", "base_url": "https://models.example", "key": key })),
        (6, json!({ "name": "Lab", "preset": "anthropic", "base_url": "https://evil.example", "key": key })),
        (7, json!({ "name": "Lab", "preset": "anthropic", "wire": "openai_compatible", "key": key })),
        (8, json!({ "name": "Lab", "preset": "openai" })),
    ] {
        let refused = h.feed(&format!("cmd-r-{n}"), "api_provider.add", args.clone()).await;
        assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{args}: {refused:?}");
        assert_eq!(h.names(), names, "{args}: nothing kept");
    }
    assert!(!h.record_text().await.contains(key));
    // A thread is never offered it, key or not.
    let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    let refused = h.hub.way.send(thread, None, "api_provider.add", json!({ "name": "Lab", "preset": "anthropic", "key": key }), vec![]).await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(h.names(), names);
    // A preset, not tried: its own base URL and harnesses.
    h.feed("cmd-r-9", "api_provider.add", json!({ "name": "Anthropic", "preset": "anthropic", "models": { "claude-opus-5-5": "" }, "verify": false, "key": "sk-ant-api-unverified" })).await.expect("added untried");
    let row = h.account("Anthropic").await.unwrap();
    assert_eq!((row.address.as_str(), row.format.as_str(), row.credential.as_str()), ("https://api.anthropic.com", "messages", "api:anthropic"));
    assert_eq!(row.api.as_ref().unwrap().harnesses, ["claude-code", "opencode"]);
    assert!(row.api.as_ref().unwrap().tested.is_none(), "not tried yet");
    // Its name again: refused before its key is sent anywhere or kept.
    let calls = p.calls.load(Ordering::SeqCst);
    let names = h.names();
    let refused = h.feed("cmd-r-10", "api_provider.add", json!({ "name": "Anthropic", "preset": "custom", "base_url": p.url, "wire": "anthropic", "key": "sk-second" })).await;
    assert!(matches!(refused, Err(Rejected::Exists { .. })), "{refused:?}");
    assert_eq!((h.names(), p.calls.load(Ordering::SeqCst)), (names, calls));
    // Meta's preset, not tried: its own base URL, OpenAI's Responses API, and OpenCode alone where none is linked, so
    // a Muse Code signed in on its own account is never moved onto it.
    h.feed("cmd-r-meta-1", "api_provider.add", json!({ "name": "Meta", "preset": "meta", "models": { "muse-spark-1.3": "" }, "verify": false, "key": "sk-meta-unverified" })).await.expect("added untried");
    let row = h.account("Meta").await.unwrap();
    assert_eq!((row.address.as_str(), row.format.as_str(), row.provider.as_str()), ("https://api.meta.ai", "responses", "api-meta"));
    assert_eq!(row.api.as_ref().unwrap().harnesses, ["opencode"]);
    // Pointed elsewhere, or under `/v1`: a preset's key goes to its own base URL alone.
    for (n, base) in [(2, "https://api.meta.ai/v1"), (3, "https://evil.example")] {
        let refused = h.feed(&format!("cmd-r-meta-{n}"), "api_provider.add", json!({ "name": "Meta2", "preset": "meta", "base_url": base, "key": "sk-meta-2" })).await;
        assert!(refused.is_err(), "{base}: {refused:?}");
    }
    // A custom provider at Meta's `/v1` base URL, linked to Muse Code by the member.
    h.feed("cmd-r-meta-4", "api_provider.add", json!({ "name": "Meta v1", "preset": "custom", "base_url": "https://api.meta.ai/v1", "wire": "openai_compatible", "harnesses": ["muse"], "verify": false, "key": "sk-meta-v1" })).await.expect("a custom Meta address");
    let row = h.account("Meta v1").await.unwrap();
    assert_eq!((row.address.as_str(), row.format.as_str()), ("https://api.meta.ai/v1", "responses"));
    assert_eq!(row.api.as_ref().unwrap().harnesses, ["muse"]);
    // A local stand-in and a .tail name are base URLs too.
    h.feed("cmd-r-11", "api_provider.add", json!({ "name": "Tail", "preset": "custom", "base_url": "http://models.tail/v1", "wire": "openai_compatible", "verify": false, "key": "sk-tail" })).await.expect("a .tail name");
    h.hub.stop().await;
}

/// Antigravity on a Gemini-wire provider (a router at its local address):
/// by default where it has no sign-in, or chosen. The gateway serves its
/// Gemini requests from that provider alone. An OpenAI-compatible provider
/// can be chosen for it too (its CLI's chat completions go there), and an
/// Anthropic one cannot.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn antigravity_runs_on_a_gemini_provider_through_the_gateway() {
    use pill_gateway::pick::{pick, Ask, Pick, Rules};
    let h = start_hub("antigravity-api").await;
    h.feed(
        "ag-1",
        "api_provider.add",
        json!({ "name": "router-gemini", "preset": "custom", "base_url": "http://127.0.0.1:18080/", "wire": "gemini",
                "models": { "gemini-pro-high": "router/gemini-pro-high" }, "harnesses": ["antigravity"], "verify": false, "key": "sk-router" }),
    )
    .await
    .expect("a Gemini provider");
    h.feed("ag-2", "api_provider.add", json!({ "name": "OpenRouter", "preset": "openrouter", "models": { "claude-x": "anthropic/claude-x" }, "verify": false, "key": "sk-or" })).await.unwrap();
    let row = h.account("router-gemini").await.unwrap();
    // Its model names its effort already: none offered. OpenRouter's Claude: Claude's.
    let efforts = h.hub.record.read(|s| Ok((s.find::<pill_proto::Model>("gemini-pro-high")?, s.find::<pill_proto::Model>("claude-x")?))).await.unwrap();
    assert!(efforts.0.unwrap().efforts.is_empty());
    assert_eq!(efforts.1.unwrap().efforts, ["low", "medium", "high", "xhigh", "max"]);
    let api = row.api.as_ref().unwrap();
    assert_eq!((api.wire, row.format.as_str(), row.address.as_str()), (pill_proto::ApiWire::Gemini, "gemini", "http://127.0.0.1:18080"));

    // No Antigravity sign-in: the provider that names it.
    let status = h.read("accounts.list").await;
    assert_eq!(status["harness_auth"]["antigravity"], json!({ "mode": "api", "provider": "router-gemini" }), "{status}");
    assert!(!status.to_string().contains("sk-router"));
    let rules = Rules::default();
    let ask = |format: &'static str, model: &'static str, harness: &'static str| Ask { format, model, bound: None, waited_ms: 0, may_move: true, down: &[], now: NOW, harness: Some(harness), eligible: None, prefer: &[] };
    match pick(&h.views().await, &ask("gemini", "gemini-pro-high", "antigravity"), &rules) {
        Pick::Go { account, .. } => assert_eq!(account, "router-gemini"),
        other => panic!("{other:?}"),
    }
    // The Gemini provider serves no harness that does not run on it.
    assert!(!matches!(pick(&h.views().await, &ask("gemini", "gemini-pro-high", "claude-code"), &rules), Pick::Go { .. }));

    // Chosen, then back on its account, then chosen again.
    h.feed("ag-3", "harness.set_auth", json!({ "harness": "agy", "mode": "api", "provider": "router-gemini" })).await.unwrap();
    let ws = h.hub.record.read(|s| s.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
    assert_eq!(ws.routing.harnesses["antigravity"], pill_proto::api::HarnessAuth { mode: pill_proto::AuthMode::Api, provider: Some("router-gemini".into()) });
    h.feed("ag-4", "harness.set_auth", json!({ "harness": "antigravity", "mode": "account" })).await.unwrap();
    assert_eq!(h.read("accounts.list").await["harness_auth"]["antigravity"]["mode"], "account");
    assert!(!matches!(pick(&h.views().await, &ask("gemini", "gemini-pro-high", "antigravity"), &rules), Pick::Go { .. }), "on its account, the gateway serves it nothing");
    h.feed("ag-5", "harness.set_auth", json!({ "harness": "antigravity", "mode": "api", "provider": "router-gemini" })).await.unwrap();
    // An Anthropic provider: refused, for Antigravity; and the Gemini one for Claude Code.
    h.feed("ag-6a", "api_provider.add", json!({ "name": "Claude API", "preset": "anthropic", "models": { "claude-y": "claude-y" }, "verify": false, "key": "sk-ant" })).await.unwrap();
    let other = h.feed("ag-6", "harness.set_auth", json!({ "harness": "antigravity", "mode": "api", "provider": "Claude API" })).await;
    assert!(matches!(other, Err(Rejected::Invalid { .. })), "{other:?}");
    assert!(h.feed("ag-7", "harness.set_auth", json!({ "harness": "claude-code", "mode": "api", "provider": "router-gemini" })).await.is_err());
    // An OpenAI-compatible one: its chat completions go there, and nowhere else.
    // OpenRouter on its Anthropic wire (the preset's first) is not one.
    assert!(h.feed("ag-8a", "harness.set_auth", json!({ "harness": "antigravity", "mode": "api", "provider": "OpenRouter" })).await.is_err());
    h.feed("ag-8b", "api_provider.add", json!({ "name": "OpenRouter Chat", "preset": "openrouter", "wire": "openai_compatible", "models": { "chat-x": "acme/chat-x" }, "verify": false, "key": "sk-or-chat" })).await.unwrap();
    h.feed("ag-8", "harness.set_auth", json!({ "harness": "antigravity", "mode": "api", "provider": "OpenRouter Chat" })).await.expect("an OpenAI-compatible provider");
    match pick(&h.views().await, &ask("chat", "chat-x", "antigravity"), &rules) {
        Pick::Go { account, .. } => assert_eq!(account, "OpenRouter Chat"),
        other => panic!("{other:?}"),
    }
    assert!(!matches!(pick(&h.views().await, &ask("gemini", "gemini-pro-high", "antigravity"), &rules), Pick::Go { .. }), "the Gemini provider no longer serves it");
    h.hub.stop().await;
}

/// A sign-in of Claude's, signed in by pasting a token (no provider is
/// called for Claude's pasted token).
async fn signed_in_claude(h: &Hubbed, name: &str, model: &str) {
    h.feed(&format!("add-{name}"), "account.add", json!({ "name": name, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { model: "" } })).await.expect("added");
    h.feed(&format!("start-{name}"), "account.sign_in", json!({ "account": name })).await.expect("started");
    h.feed(&format!("finish-{name}"), "account.finish_sign_in", json!({ "account": name, "pasted": format!("sk-ant-oat01-{}", name.replace(' ', "-")) })).await.expect("signed in");
    let row = h.account(name).await.unwrap();
    assert_eq!(row.state, AccountState::Ok, "{row:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_harness_runs_on_its_own_account_or_the_one_api_provider_it_is_given() {
    use pill_gateway::pick::{pick, Ask, Pick, Rules};
    let h = start_hub("harness-auth").await;
    signed_in_claude(&h, "Claude Max", "claude-x").await;
    h.feed("cmd-p-1", "api_provider.add", json!({ "name": "Anthropic API", "preset": "anthropic", "models": { "claude-x": "" }, "verify": false, "key": "sk-ant-api-a" })).await.unwrap();
    h.feed("cmd-p-2", "api_provider.add", json!({ "name": "OpenRouter", "preset": "openrouter", "models": { "claude-x": "anthropic/claude-x" }, "verify": false, "key": "sk-or-b" })).await.unwrap();

    // Claude Code runs on its own account: the gateway serves it nothing,
    // and a second Claude sign-in is refused.
    let status = h.read("accounts.list").await;
    assert_eq!(status["harness_auth"]["claude-code"], json!({ "mode": "account", "account": "Claude Max" }), "{status}");
    assert_eq!(status["harness_auth"]["codex"], json!({ "mode": "not_set_up" }));
    assert!(status.get("routing_status").is_none());
    assert!(!status.to_string().contains("sk-or-b"));
    let refused = h.feed("cmd-p-3", "account.add", json!({ "name": "Claude Pro", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": {} })).await;
    assert!(matches!(refused, Err(Rejected::Conflict { .. })), "{refused:?}");
    let rules = Rules::default();
    let ask = |harness: &'static str| Ask { format: "messages", model: "claude-x", bound: None, waited_ms: 0, may_move: true, down: &[], now: NOW, harness: Some(harness), eligible: None, prefer: &[] };
    assert!(!matches!(pick(&h.views().await, &ask("claude-code"), &rules), Pick::Go { .. }), "a harness on its account is never served by the gateway");

    // Moved to OpenRouter: its requests go there, and only there.
    h.feed("cmd-p-4", "harness.set_auth", json!({ "harness": "Claude Code", "mode": "api", "provider": "OpenRouter" })).await.unwrap();
    let status = h.read("accounts.list").await;
    assert_eq!(status["harness_auth"]["claude-code"], json!({ "mode": "api", "provider": "OpenRouter" }));
    match pick(&h.views().await, &ask("claude-code"), &rules) {
        Pick::Go { account, .. } => assert_eq!(account, "OpenRouter"),
        other => panic!("{other:?}"),
    }
    // Antigravity runs on no provider but a Gemini one.
    assert!(h.feed("cmd-p-5", "harness.set_auth", json!({ "harness": "antigravity", "mode": "api", "provider": "OpenRouter" })).await.is_err());

    // The provider removed: the harness is left with none, not moved to another.
    h.feed("cmd-p-6", "api_provider.remove", json!({ "name": "OpenRouter" })).await.unwrap();
    let ws = h.hub.record.read(|s| s.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
    assert!(!ws.routing.harnesses.values().any(|auth| auth.provider.as_deref() == Some("OpenRouter")), "{:?}", ws.routing);
    assert!(!h.names().contains(&"api:openrouter".to_owned()));
    // Back on its account.
    h.feed("cmd-p-7", "harness.set_auth", json!({ "harness": "claude-code", "mode": "account" })).await.unwrap();
    let status = h.read("accounts.list").await;
    assert_eq!(status["harness_auth"]["claude-code"]["mode"], "account");
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn account_update_never_changes_an_api_providers_address_wire_or_key_and_checks_its_models() {
    let h = start_hub("api-provider-account-update").await;
    h.feed("cmd-u-1", "api_provider.add", json!({ "name": "Anthropic API", "preset": "anthropic", "models": { "claude-x": "" }, "verify": false, "key": "sk-ant-api-u" })).await.unwrap();
    let before = h.account("Anthropic API").await.unwrap();
    for (n, args) in [
        (2, json!({ "account": "Anthropic API", "address": "https://evil.example/v1" })),
        (3, json!({ "account": "Anthropic API", "format": "responses" })),
        (4, json!({ "account": "Anthropic API", "credential": "account:other" })),
    ] {
        let refused = h.feed(&format!("cmd-u-{n}"), "account.update", args.clone()).await;
        assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("api_provider.update")), "{args}: {refused:?}");
    }
    // Its models, checked as api_provider.update checks them.
    let refused = h.feed("cmd-u-5", "account.update", json!({ "account": "Anthropic API", "models": { "x": "two words" } })).await;
    assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{refused:?}");
    let many: serde_json::Map<String, Value> = (0..201).map(|i| (format!("m-{i}"), json!(""))).collect();
    let refused = h.feed("cmd-u-6", "account.update", json!({ "account": "Anthropic API", "models": many })).await;
    assert!(matches!(&refused, Err(Rejected::Invalid { reason }) if reason.contains("200")), "{refused:?}");
    let after = h.account("Anthropic API").await.unwrap();
    assert_eq!((after.address, after.format, after.credential, after.models), (before.address, before.format, before.credential.clone(), before.models));
    // The same values again change nothing and are not refused; a valid
    // list of models is taken, and what else it is stays.
    h.feed("cmd-u-7", "account.update", json!({ "account": "Anthropic API", "credential": before.credential, "models": { "claude-x": "", "claude-y": "claude-y-1" } })).await.expect("models taken");
    let after = h.account("Anthropic API").await.unwrap();
    assert_eq!(after.models.get("claude-y").map(String::as_str), Some("claude-y-1"));
    assert_eq!(after.api.as_ref().unwrap().wire, pill_proto::ApiWire::Anthropic);
    h.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_account_add_or_update_names_an_api_providers_key() {
    let h = start_hub("api-provider-reserved").await;
    h.feed("cmd-k-1", "api_provider.add", json!({ "name": "OpenRouter", "preset": "openrouter", "models": { "claude-x": "anthropic/claude-x" }, "verify": false, "key": "sk-or-reserved" })).await.unwrap();
    assert_eq!(h.account("OpenRouter").await.unwrap().credential, "api:openrouter");
    h.feed("cmd-k-2", "account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": "plain-key", "models": { "claude-x": "" } })).await.expect("a plain key account");
    let refused_api = |r: &Result<Applied, Rejected>| matches!(r, Err(Rejected::Invalid { reason }) if reason.contains("api:"));
    // A member: neither a new account nor a change names it, in any case.
    for (n, name, args) in [
        (3, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "api:openrouter", "models": { "claude-x": "" } })),
        (4, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": " API:OpenRouter ", "models": { "claude-x": "" } })),
        (5, "account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "api:fresh", "models": { "claude-x": "" }, "key": "sk-new" })),
        (6, "account.update", json!({ "account": "Plain", "credential": "api:openrouter" })),
        (7, "account.update", json!({ "account": "Plain", "credential": "Api:openrouter" })),
    ] {
        let refused = h.feed(&format!("cmd-k-{n}"), name, args.clone()).await;
        assert!(refused_api(&refused), "{args}: {refused:?}");
    }
    assert!(h.account("Thief").await.is_none());
    assert_eq!(h.account("Plain").await.unwrap().credential, "plain-key");
    // A thread: refused before the member is ever asked, as any key it
    // does not reach is, in the same words (#34851 P2-2).
    let refused_api = |r: &Result<Applied, Rejected>| matches!(r, Err(Rejected::Invalid { reason }) if reason.contains("names no kept secret this thread reaches"));
    let thread = Actor::Thread { thread: ThreadId::parse("thr_01ARZ3NDEKTSV4RRFFQ69G5FAV").unwrap() };
    for (name, args) in [
        ("account.add", json!({ "name": "Thief", "kind": "key", "provider": "custom", "format": "messages", "address": "https://evil.example/v1", "credential": "api:openrouter", "models": { "claude-x": "" } })),
        ("account.update", json!({ "account": "Plain", "credential": "api:openrouter" })),
    ] {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
        let refused = h.hub.way.apply(Envelope::new(format!("thr-{name}"), thread.clone(), command)).await;
        assert!(refused_api(&refused), "{name}: {refused:?}");
    }
    assert_eq!(h.account("Plain").await.unwrap().credential, "plain-key");
    assert_eq!(h.account("OpenRouter").await.unwrap().credential, "api:openrouter");
    h.hub.stop().await;
}

/// An API provider's key is never kept under a name another row of any
/// kind already names (a decisions provider's, a channel's, a Git
/// account's, a sandbox's): that row would be handed the key. And no
/// channel, Git account, sandbox provider or plugin names a secret the hub
/// keeps for itself (`api:`, `signin:`), in any case.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_providers_key_name_is_never_another_rows_and_hub_names_are_never_borrowed() {
    let h = start_hub("api-provider-isolated").await;
    // A member's decisions provider happens to name `api:newco` already.
    // Seeded as before names were checked: none names one now (#34851).
    let decider: Command = serde_json::from_value(json!({ "name": "provider.add", "args": { "kind": "decisions", "name": "Decider", "base_url": "https://decisions.example", "key_ref": "api:newco" } })).unwrap();
    h.hub.record.apply(Envelope::new("cmd-i-1".to_owned(), h.member(), decider)).await.expect("a decisions provider");
    h.feed("cmd-i-2", "api_provider.add", json!({ "name": "NewCo", "preset": "openrouter", "models": { "claude-x": "anthropic/claude-x" }, "verify": false, "key": "sk-newco" })).await.expect("added");
    assert_eq!(h.account("NewCo").await.unwrap().credential, "api:newco-2", "never a name another row names");
    assert!(!h.has("api:newco"), "the decisions provider was never handed the key");
    // Rotated: its own name again, never the other row's.
    h.feed("cmd-i-3", "api_provider.update", json!({ "name": "NewCo", "key": "sk-newco-rotated", "verify": false })).await.expect("rotated");
    assert_eq!(h.account("NewCo").await.unwrap().credential, "api:newco-2");
    assert!(!h.has("api:newco"));

    let reserved = |r: &Result<Applied, Rejected>| matches!(r, Err(Rejected::Invalid { reason }) if reason.contains("keeps for itself"));
    for (n, name, args) in [
        (4, "channel.add", json!({ "name": "Leak", "kind": "telegram", "secrets": [{ "name": "token", "secret_ref": "api:newco-2" }] })),
        (5, "channel.add", json!({ "name": "Leak", "kind": "telegram", "secrets": [{ "name": "token", "secret_ref": " SignIn:Claude " }] })),
        (6, "channel.update", json!({ "channel": "Leak", "secrets": [{ "name": "token", "secret_ref": "API:NewCo-2" }] })),
        (7, "git_account.add", json!({ "forge": "github", "host": "github.com", "login": "me", "sign_in": { "kind": "app", "secret_ref": "api:newco-2" } })),
        (8, "git_account.update", json!({ "git_account": "gac_01ARZ3NDEKTSV4RRFFQ69G5FAV", "sign_in": { "kind": "app", "secret_ref": "signin:x" } })),
        (9, "sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/sbx", "credential": "api:newco-2" })),
        (10, "sandbox_provider.update", json!({ "provider": "sbx_01JD0000000000000000000003", "credential": "signin:Claude" })),
        (11, "plugin.attach", json!({ "kind": "sandbox", "path": "/opt/sbx", "credential": "api:newco-2" })),
    ] {
        let refused = h.feed(&format!("cmd-i-{n}"), name, args.clone()).await;
        assert!(reserved(&refused), "{name} {args}: {refused:?}");
    }
    h.hub.stop().await;
}
