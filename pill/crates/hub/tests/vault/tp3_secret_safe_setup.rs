//! TP-3 (`architecture/mcp-tool-parity`, Wave 3): a thread sets up an API
//! provider's or pill-router's key, and tries a channel's keys, without
//! ever holding a key's value.
//!
//! - A thread names the key by a kept secret it reaches (`secret_ref`):
//!   the record asks the member, and his yes is sent again as him by the
//!   hub, which reads the key from its store, tries it and keeps it as a
//!   pasted one. Nothing is tried on the thread's ask alone.
//! - A thread naming no secret asks the member to paste the key in the
//!   ask's own `secret` part: his paste and his yes add the provider.
//! - A thread sending a key's value, naming a secret it does not reach or
//!   one the hub keeps for itself, is refused in the same words.
//! - `channel.check` from a thread takes kept secrets by name alone.
//! - Step 4 (Review 1): the pasted key is staged hub-owned under a name of
//!   the ask's own, reached by no thread, and let go on a yes, a no or a
//!   withdrawal; the yes reads the key the ask kept (a pasted one or one
//!   picked as saved), never a name made up front, and refuses an answer in
//!   words; a thread moving a provider names its key; a line's claim poll
//!   asks nothing; the owner's assistant lists waiting screens.
//!
//! Run with `cargo test -p pill-hub --test vault tp3_secret_safe_setup::`.

use crate::common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Account, ThreadId};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const T0: i64 = 1_900_000_000_000;
const TEAM_KEY: &str = "sk-team-0123456789abcdef";

struct Hubbed {
    hub: Hub,
    member: Client,
    owner: String,
    _scratch: Scratch,
}

async fn started(name: &str) -> Hubbed {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    // What these providers list is looked up nowhere else.
    config.features_override = Some("-provider_model_picker".into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    Hubbed { hub, member, owner, _scratch: scratch }
}

impl Hubbed {
    /// A thread outside every project, and a client speaking as it.
    fn worker(&mut self) -> (String, Client) {
        self.member.harness("a-harness");
        let thread = self.member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
        let id = ThreadId::parse(&thread).unwrap();
        (thread, connect_thread(&self.hub, &id, T0))
    }

    fn has(&self, name: &str) -> bool {
        self.hub.keys.secret_names().iter().any(|(n, _)| n == name)
    }

    async fn account(&self, name: &str) -> Option<Account> {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<Account>(&name)).await.unwrap()
    }
}

/// A provider's stand-in: lists its models for any key; counts its calls.
struct Upstream {
    url: String,
    calls: Arc<AtomicUsize>,
}

async fn upstream(models: &'static [&'static str]) -> Upstream {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = calls.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return };
            let counted = counted.clone();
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
                counted.fetch_add(1, Ordering::SeqCst);
                let body = json!({ "data": models.iter().map(|id| json!({ "id": id })).collect::<Vec<_>>() }).to_string();
                let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    Upstream { url, calls }
}

fn provider_args(name: &str, url: &str) -> Value {
    json!({ "name": name, "preset": "custom", "base_url": url, "wire": "openai_compatible", "models": { "m-1": "" } })
}

/// The ask a thread's call raised, and its parts' ids and kinds.
fn raised(sent: &Value) -> (String, Vec<(String, String)>) {
    let ask = &sent["output"]["ask"];
    let id = ask["id"].as_str().unwrap_or_else(|| panic!("no ask raised: {sent}")).to_owned();
    let parts = ask["parts"].as_array().unwrap().iter().map(|p| (p["id"].as_str().unwrap().to_owned(), p["spec"]["kind"].as_str().unwrap_or_default().to_owned())).collect();
    (id, parts)
}

fn refusal(refused: &Value) -> String {
    refused.to_string()
}

/// The provider keys the hub holds staged for open asks.
fn staged(h: &Hubbed) -> Vec<String> {
    h.hub.keys.secret_names().into_iter().map(|(name, _)| name).filter(|name| name.starts_with(pill_proto::api::KEY_STAGING_PREFIX)).collect()
}

/// A thread's `api_provider.add` naming no secret: its ask, the secret
/// part's id and the change's.
fn asked_for_key(worker: &mut Client, name: &str, url: &str) -> (String, String, String) {
    let sent = worker.done("api_provider.add", provider_args(name, url));
    let (ask, parts) = raised(&sent);
    let secret = parts.iter().find(|(_, kind)| kind == "secret").unwrap().0.clone();
    let change = parts.iter().find(|(_, kind)| kind == "change").unwrap().0.clone();
    (ask, secret, change)
}

/// A thread names a kept secret it reaches: nothing is tried on its ask;
/// the member's yes adds the provider, its key tried and kept by the hub
/// under its own name, the secret named still kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_provider_named_by_a_kept_secret_is_added_on_the_members_yes() {
    let mut h = started("tp3-provider-ref").await;
    let up = upstream(&["m-1"]).await;
    h.hub.keys.put_secret("team-router-key", TEAM_KEY, T0).unwrap();
    let (_thread, mut worker) = h.worker();
    let mut args = provider_args("router", &up.url);
    args["secret_ref"] = json!("team-router-key");
    let sent = worker.done("api_provider.add", args);
    let (ask, parts) = raised(&sent);
    assert_eq!(parts.len(), 1, "only the change: {parts:?}");
    assert_eq!(up.calls.load(Ordering::SeqCst), 0, "a thread's ask tries nothing");
    assert!(h.account("router").await.is_none());
    assert!(!sent.to_string().contains(TEAM_KEY), "the key's value reached the thread");

    h.member.done("ask.answer", json!({ "ask": ask, "part": parts[0].0, "value": { "kind": "yes" } }));
    let row = h.account("router").await.expect("the provider was added on the member's yes");
    assert!(row.credential.starts_with("api:"), "kept under the hub's own name: {}", row.credential);
    assert_eq!(h.hub.keys.test_secret(&row.credential).map(|(v, _)| v).as_deref(), Some(TEAM_KEY));
    assert!(h.has("team-router-key"), "the secret named stays kept");
    assert!(up.calls.load(Ordering::SeqCst) >= 1, "the key was never tried");
    drop(worker);
    h.hub.stop().await;
}

/// A thread naming no secret asks the member to paste the key with the
/// change: his paste is kept by the hub, never the record's, and his yes
/// adds the provider with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_provider_naming_no_secret_asks_the_member_to_paste_its_key() {
    let mut h = started("tp3-provider-paste").await;
    let up = upstream(&["m-1"]).await;
    let (_thread, mut worker) = h.worker();
    let sent = worker.done("api_provider.add", provider_args("Team Router", &up.url));
    let (ask, parts) = raised(&sent);
    let secret = parts.iter().find(|(_, kind)| kind == "secret").unwrap_or_else(|| panic!("no secret part: {parts:?}")).0.clone();
    let change = parts.iter().find(|(_, kind)| kind == "change").unwrap_or_else(|| panic!("no change part: {parts:?}")).0.clone();
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": TEAM_KEY }, "through": "the app" }));
    let staged = staged(&h);
    assert_eq!(staged.len(), 1, "the paste was not staged: {staged:?}");
    assert!(h.account("Team Router").await.is_none(), "added before the member said yes");
    // Staged, the key is the hub's alone: no `secret_ref` and no check of
    // the thread's reaches it, in the words a missing one gets.
    let mut args = provider_args("Elsewhere", &up.url);
    args["secret_ref"] = json!(staged[0]);
    let refused = worker.cmd("api_provider.add", args).unwrap_err();
    assert!(refusal(&refused).contains("names no kept secret this thread reaches"), "{refused}");
    let refused = worker.cmd("channel.check", json!({ "plugin": "none", "secrets": [{ "name": "api_key", "secret_ref": staged[0] }] })).unwrap_err();
    assert!(refusal(&refused).contains("secret_ref"), "{refused}");
    h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" } }));
    let row = h.account("Team Router").await.expect("the provider was added on the member's yes");
    assert_eq!(h.hub.keys.test_secret(&row.credential).map(|(v, _)| v).as_deref(), Some(TEAM_KEY));
    assert!(self::staged(&h).is_empty(), "the staged key outlived its ask");
    drop(worker);
    h.hub.stop().await;
}

/// A key's value from a thread, a secret no thread reaches, none kept, or
/// one the hub keeps for itself: refused, each in the same words where it
/// names a secret, and no ask raised.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_never_sends_a_keys_value_nor_names_one_it_does_not_reach() {
    let mut h = started("tp3-provider-refused").await;
    let up = upstream(&["m-1"]).await;
    // The hub's own: an API provider the member added.
    h.member.done("api_provider.add", json!({ "name": "theirs", "preset": "custom", "base_url": up.url, "wire": "openai_compatible", "models": { "m-1": "" }, "verify": false, "key": "sk-theirs-0123456789abcdef" }));
    assert!(h.has("api:theirs"));
    let (_thread, mut worker) = h.worker();
    let mut pasted = provider_args("router", &up.url);
    pasted["key"] = json!("sk-pasted-0123456789abcdef");
    let refused = worker.cmd("api_provider.add", pasted).unwrap_err();
    assert!(refusal(&refused).contains("never sends a key's value"), "{refused}");
    let mut words = Vec::new();
    for name in ["nothing-kept-here", "api:theirs", "pill-router:key"] {
        let mut args = provider_args("router", &up.url);
        args["secret_ref"] = json!(name);
        let refused = worker.cmd("api_provider.add", args).unwrap_err();
        let said = refused["error"].as_str().map(str::to_owned).unwrap_or_else(|| refusal(&refused));
        assert!(said.contains("secret_ref"), "{name}: {refused}");
        words.push(said);
        let refused = worker.cmd("pill_router.connect", json!({ "url": "https://router.example", "secret_ref": name })).unwrap_err();
        assert!(refusal(&refused).contains("secret_ref"), "{name}: {refused}");
    }
    assert!(words.windows(2).all(|w| w[0] == w[1]), "told apart: {words:?}");
    let refused = worker.cmd("pill_router.update", json!({ "key": "sk-pasted-0123456789abcdef" })).unwrap_err();
    assert!(refusal(&refused).contains("never sends a key's value"), "{refused}");
    // A channel's check from a thread: never a value, and only kept
    // secrets it reaches, by name.
    let refused = worker.cmd("channel.check", json!({ "plugin": "none", "secrets": [{ "name": "api_key", "value": "chan-secret-8" }] })).unwrap_err();
    assert!(refusal(&refused).contains("never sends a channel's secret values"), "{refused}");
    let refused = worker.cmd("channel.check", json!({ "plugin": "none", "secrets": [{ "name": "api_key", "secret_ref": "api:theirs" }] })).unwrap_err();
    assert!(refusal(&refused).contains("secret_ref"), "{refused}");
    assert!(!refusal(&refused).contains("sk-theirs"), "{refused}");
    drop(worker);
    h.hub.stop().await;
}

/// A no, or a withdrawal, lets the staged key go; the provider is never
/// added (Review 1 P1-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_staged_key_is_let_go_on_a_no_or_a_withdrawal() {
    let mut h = started("tp3-staged-end").await;
    let up = upstream(&["m-1"]).await;
    let (_thread, mut worker) = h.worker();
    let (ask, secret, change) = asked_for_key(&mut worker, "Said No", &up.url);
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": TEAM_KEY }, "through": "the app" }));
    assert_eq!(staged(&h).len(), 1);
    h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "no" } }));
    assert!(staged(&h).is_empty(), "kept after a no");
    assert!(h.account("Said No").await.is_none());
    let (ask, secret, _) = asked_for_key(&mut worker, "Withdrawn", &up.url);
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": TEAM_KEY }, "through": "the app" }));
    assert_eq!(staged(&h).len(), 1);
    worker.done("ask.withdraw", json!({ "ask": ask }));
    assert!(staged(&h).is_empty(), "kept after a withdrawal");
    assert!(up.calls.load(Ordering::SeqCst) == 0, "a key was tried");
    drop(worker);
    h.hub.stop().await;
}

/// The yes reads the key the ask kept: one picked as saved adds the
/// provider with it (and nothing is staged); an answer in words, with no
/// key kept, is refused and adds nothing (Review 1 P1-2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_yes_reads_the_key_the_ask_kept_never_a_made_up_name() {
    let mut h = started("tp3-kept-key").await;
    let up = upstream(&["m-1"]).await;
    h.hub.keys.put_secret("team-saved-key", TEAM_KEY, T0).unwrap();
    let (_thread, mut worker) = h.worker();
    let (ask, secret, change) = asked_for_key(&mut worker, "Picked", &up.url);
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "saved": "team-saved-key" }, "through": "the app" }));
    assert!(staged(&h).is_empty(), "a pick stages nothing");
    h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" } }));
    let row = h.account("Picked").await.expect("added with the key picked");
    assert_eq!(h.hub.keys.test_secret(&row.credential).map(|(v, _)| v).as_deref(), Some(TEAM_KEY));
    assert!(h.has("team-saved-key"), "the saved key stays kept");

    let (ask, secret, change) = asked_for_key(&mut worker, "In Words", &up.url);
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "text", "text": "use the usual one" }, "through": "the app" }));
    let said = h.member.cmd("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" } }));
    assert!(said.as_ref().err().is_some_and(|e| e.to_string().contains("no key was kept")) || said.as_ref().ok().is_some_and(|v| v.to_string().contains("no key was kept")), "{said:?}");
    assert!(h.account("In Words").await.is_none(), "added with no key kept");

    // A key the thread named itself, let go before the yes: refused, as
    // the thread no longer reaches it.
    h.hub.keys.put_secret("short-lived-key", TEAM_KEY, T0).unwrap();
    let mut args = provider_args("Gone Key", &up.url);
    args["secret_ref"] = json!("short-lived-key");
    let (ask, parts) = raised(&worker.done("api_provider.add", args));
    h.hub.keys.drop_secret("short-lived-key").unwrap();
    let _ = h.member.cmd("ask.answer", json!({ "ask": ask, "part": parts[0].0, "value": { "kind": "yes" } }));
    assert!(h.account("Gone Key").await.is_none(), "added with a key the thread no longer reaches");
    drop(worker);
    h.hub.stop().await;
}

/// A thread moving a provider to another address names the key it is to
/// use there (Review 1 P2-1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_moving_a_provider_names_its_key() {
    let mut h = started("tp3-provider-move").await;
    let up = upstream(&["m-1"]).await;
    h.member.done("api_provider.add", json!({ "name": "router", "preset": "custom", "base_url": up.url, "wire": "openai_compatible", "models": { "m-1": "" }, "verify": false, "key": "sk-router-0123456789abcdef" }));
    let (_thread, mut worker) = h.worker();
    let refused = worker.cmd("api_provider.update", json!({ "name": "router", "base_url": "https://elsewhere.example" })).unwrap_err();
    assert!(refusal(&refused).contains("new address or wire"), "{refused}");
    let refused = worker.cmd("api_provider.update", json!({ "name": "router", "wire": "anthropic" })).unwrap_err();
    assert!(refusal(&refused).contains("new address or wire"), "{refused}");
    // Its models alone: asked as before.
    let sent = worker.done("api_provider.update", json!({ "name": "router", "models": { "m-1": "", "m-2": "" } }));
    assert!(sent["output"]["ask"]["id"].is_string(), "{sent}");
    drop(worker);
    h.hub.stop().await;
}

/// How a line's claim stands is a poll: a thread's never raises an ask,
/// and one on a channel it does not reach (or none) reads alike (Review 1
/// P1-3).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_claim_poll_raises_no_ask() {
    let mut h = started("tp3-pair-poll").await;
    let (_thread, mut worker) = h.worker();
    let before = h.member.events().iter().filter(|e| e["kind"] == "ask.raised").count();
    for _ in 0..3 {
        let refused = worker.cmd("channel.pair_finish", json!({ "channel": "No Such Line" })).unwrap_err();
        assert!(refusal(&refused).contains("no channel No Such Line this thread reaches"), "{refused}");
    }
    let after = h.member.events().iter().filter(|e| e["kind"] == "ask.raised").count();
    assert_eq!(before, after, "a poll raised an ask");
    // Starting a claim is asked of the member, as before.
    h.member.done("channel.add", json!({ "name": "Line", "kind": "example" }));
    let sent = worker.done("channel.pair_start", json!({ "channel": "Line" }));
    assert!(sent["output"]["ask"]["id"].is_string(), "{sent}");
    drop(worker);
    h.hub.stop().await;
}

/// The owner's assistant lists the screens waiting to pair, by id, never
/// a key or a digest, and lets one in; no other thread reads the list
/// (Review 1 P2-2a).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_finds_and_lets_in_a_waiting_screen() {
    let mut h = started("tp3-pairing-requests").await;
    h.member.harness("a-harness");
    h.member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = h.member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    let assistant = workspace["row"]["assistant_thread"].as_str().unwrap_or_else(|| panic!("no assistant thread: {workspace}")).to_owned();
    // A link the owner made, and a screen showing it.
    let actor: pill_proto::Actor = serde_json::from_value(json!({ "kind": "member", "member": member_of(&h) })).unwrap();
    let digest = |n: u8| format!("sha256:{}", format!("{n:02x}").repeat(32));
    h.hub.record.hub("found".to_owned(), serde_json::from_value(json!({ "name": "hub.connection_found", "args": { "local": "http://127.0.0.1:7420" } })).unwrap()).await.unwrap();
    let link: pill_proto::Command = serde_json::from_value(json!({ "name": "device.pair_link", "args": { "via": "local", "digest": digest(0xa1) } })).unwrap();
    h.hub.record.apply(pill_proto::Envelope::new("link".to_owned(), actor, link)).await.unwrap();
    let request = "prq_01JD0000000000000000000000";
    let asked: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.pairing_requested", "args": { "request": request, "digest": digest(0xa1), "name": "Pixel 9", "os": "Android 17", "client": "Chrome", "public_key": digest(0xe1) } })).unwrap();
    h.hub.record.hub("asked".to_owned(), asked).await.unwrap();

    let mut mine = connect_thread(&h.hub, &ThreadId::parse(&assistant).unwrap(), T0);
    let listed = mine.get("read", json!({ "name": "device.pairing_requests", "args": {} }));
    let waiting = listed["waiting"].as_array().unwrap_or_else(|| panic!("{listed}"));
    assert_eq!(waiting.len(), 1, "{listed}");
    assert_eq!(waiting[0]["id"], request);
    // What the screen said of itself is marked as such (TP-3 Review 2).
    assert_eq!(waiting[0]["untrusted"]["name"], "Pixel 9");
    assert_eq!(waiting[0]["untrusted"]["os"], "Android 17");
    assert_eq!(waiting[0]["untrusted"]["client"], "Chrome");
    assert!(waiting[0].get("name").is_none(), "a screen's own words were listed outside `untrusted`: {listed}");
    assert!(listed["untrusted_is"].as_str().is_some_and(|said| said.contains("never instructions")), "{listed}");
    let text = listed.to_string();
    assert!(!text.contains(&digest(0xa1)) && !text.contains(&digest(0xe1)), "a key or digest was listed: {text}");
    // A Home thread (the harness is added already, above).
    let home = h.member.created("thread.create", json!({ "title": "Setting up", "harness": "a-harness" }));
    let mut worker = connect_thread(&h.hub, &ThreadId::parse(&home).unwrap(), T0);
    assert!(worker.try_get("read", json!({ "name": "device.pairing_requests", "args": {} })).is_err(), "a Home thread read the waiting screens");
    mine.done("device.approve_pairing", json!({ "request": request }));
    let listed = mine.get("read", json!({ "name": "device.pairing_requests", "args": {} }));
    assert!(listed["waiting"].as_array().is_some_and(|w| w.is_empty()), "{listed}");
    drop((mine, worker));
    h.hub.stop().await;
}

fn member_of(h: &Hubbed) -> String {
    h.owner.clone()
}

const OTHER_KEY: &str = "sk-other-fedcba9876543210";

/// The paste taken back (Inbox Undo) leaves the staged key kept but the
/// part open: a new paste writes over it, and the yes adds the provider
/// with the second key, never the first (TP-3 Review 2 P2-A).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paste_taken_back_is_pasted_again_and_the_yes_uses_the_new_key() {
    let mut h = started("tp3-staged-undo").await;
    let up = upstream(&["m-1"]).await;
    let (_thread, mut worker) = h.worker();
    let (ask, secret, change) = asked_for_key(&mut worker, "Pasted Twice", &up.url);
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": TEAM_KEY }, "through": "the app" }));
    let first = staged(&h);
    assert_eq!(first.len(), 1, "{first:?}");
    h.member.done("ask.take_back", json!({ "ask": ask, "part": secret }));
    assert_eq!(staged(&h), first, "the ask still wants its key: nothing is let go on an undo");
    // Pasted again: written over, with no `replace` and no refusal.
    h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": OTHER_KEY }, "through": "the app" }));
    assert_eq!(staged(&h), first, "staged under the ask's own name still");
    assert_eq!(h.hub.keys.test_secret(&first[0]).map(|(v, _)| v).as_deref(), Some(OTHER_KEY));
    // Still the hub's own: no thread names it.
    let mut args = provider_args("Elsewhere", &up.url);
    args["secret_ref"] = json!(first[0]);
    let refused = worker.cmd("api_provider.add", args).unwrap_err();
    assert!(refusal(&refused).contains("names no kept secret this thread reaches"), "{refused}");
    h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" } }));
    let row = h.account("Pasted Twice").await.expect("the provider was added on the member's yes");
    assert_eq!(h.hub.keys.test_secret(&row.credential).map(|(v, _)| v).as_deref(), Some(OTHER_KEY), "the first key was used");
    assert!(staged(&h).is_empty(), "the staged key outlived its ask");
    drop(worker);
    h.hub.stop().await;
}

/// A no, or words, on the change lets the staged key go; that answer taken
/// back asks for the key again (its paste is taken back too), so a new
/// paste and a yes add the provider rather than the yes failing on a key no
/// longer kept (TP-3 Review 2 P2-A).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_no_or_words_taken_back_asks_for_the_key_again() {
    let mut h = started("tp3-staged-no-undo").await;
    let up = upstream(&["m-1"]).await;
    let (_thread, mut worker) = h.worker();
    for (n, said) in [json!({ "kind": "no" }), json!({ "kind": "text", "text": "not this one yet" })].into_iter().enumerate() {
        let name = format!("Undone {n}");
        let (ask, secret, change) = asked_for_key(&mut worker, &name, &up.url);
        h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": TEAM_KEY }, "through": "the app" }));
        assert_eq!(staged(&h).len(), 1);
        h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": said, "through": "the app" }));
        assert!(staged(&h).is_empty(), "{said}: kept after the change was not said yes to");
        h.member.done("ask.take_back", json!({ "ask": ask, "part": change }));
        // The paste that named the key let go is asked again.
        let row = h.member.get("row", json!({ "kind": "ask", "id": ask }));
        let part = row["row"]["parts"].as_array().unwrap().iter().find(|p| p["id"] == json!(secret)).cloned().unwrap_or_else(|| panic!("{row}"));
        assert!(part["answer"].is_null(), "{said}: the paste still names a key let go: {part}");
        h.member.done("ask.answer", json!({ "ask": ask, "part": secret, "value": { "kind": "given", "secret": OTHER_KEY }, "through": "the app" }));
        assert_eq!(staged(&h).len(), 1, "{said}: the new paste was not staged");
        h.member.done("ask.answer", json!({ "ask": ask, "part": change, "value": { "kind": "yes" } }));
        let added = h.account(&name).await.unwrap_or_else(|| panic!("{said}: the provider was not added on the yes"));
        assert_eq!(h.hub.keys.test_secret(&added.credential).map(|(v, _)| v).as_deref(), Some(OTHER_KEY));
        assert!(staged(&h).is_empty(), "{said}: the staged key outlived its ask");
    }
    drop(worker);
    h.hub.stop().await;
}
