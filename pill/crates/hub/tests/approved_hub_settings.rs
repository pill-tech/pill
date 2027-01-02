//! A thread's change of a setting whose doing needs the hub besides the
//! record (`pill_proto::hub_finishes`), said yes to by the member: the hub
//! sends it again as him, through the same way in as his own, so nothing of
//! the hub's half is skipped. An API provider's key is tried (and a limit
//! it passes lifted), its models asked for, a sign-in called off (its flow
//! let go), and a removed account's own
//! secret let go. A batch of answers (`ask.answer_many`) that removes a
//! channel lets its secrets go as one answer does.
//!
//! A yes the record took as the hub stopped is finished at the next start:
//! a key tried, a called-off sign-in's flow let go (never the flow of a
//! sign-in started since). A yes refused as it is told is spent, never done
//! again at a later start over what changed since; a rollout is checked
//! against the hub's release channel as it is when the member says yes,
//! and the thread that asked for a yes refused is told it was not made. A
//! sign-in or a rollout told again under its first id is answered by its
//! first result, never refused by a check the hub would make of a new one.
//! A turn-off the record took as the hub stopped is used as done; one it
//! did not take tells the thread that asked it was not made, once.
//!
//! Run with `cargo test -p pill-hub --test approved_hub_settings`.

mod common;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Account, AccountState, Actor, Command, Envelope, SignIn, SignInState, ThreadId};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const MASTER: &str = "0101010101010101010101010101010101010101010101010101010101010101";
const T0: i64 = 1_900_000_000_000;
const QUICK: Duration = Duration::from_secs(30);
/// Well past any answer read by key alone, on the slowest runner; an
/// answer queued behind the held shared readers never comes in it.
const PROMPTLY: Duration = Duration::from_secs(5);

struct Hubbed {
    hub: Hub,
    member: Client,
    owner: String,
    _scratch: Scratch,
}

/// The release the hub runs here, and the one a rollout goes to.
const FROM: &str = "0.1.0";
const TO: &str = "0.2.0";

/// This binary's release mirror on disk (`file://`), named to every hub
/// once, before any starts (a hub reads it as it starts, and the
/// environment is the process's): no hub here looks for releases online.
fn mirror() -> &'static Path {
    static MIRROR: OnceLock<PathBuf> = OnceLock::new();
    MIRROR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("pill-approved-mirror-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("PILL_RELEASE_URL", format!("file://{}", dir.display()));
        std::env::set_var("PILL_RELEASE_GITHUB", "off");
        dir
    })
}

async fn started(name: &str) -> Hubbed {
    started_with(name, false).await
}

/// A hub; with `releases`, one running `FROM` that takes releases signed
/// by the test keys.
async fn started_with(name: &str, releases: bool) -> Hubbed {
    mirror();
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.master_key = Some(pill_hub::keys::Kek::from_hex(MASTER).unwrap());
    if releases {
        pill_release::keys::test::seed_trust(&data).unwrap();
        config.app_version = FROM.to_owned();
    }
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    Hubbed { hub, member, owner, _scratch: scratch }
}

impl Hubbed {
    fn actor(&self) -> Actor {
        serde_json::from_value(json!({ "kind": "member", "member": self.owner })).unwrap()
    }

    /// A member's command through the way in, as Settings sends it (a key
    /// pasted with it is taken out and kept by the hub).
    async fn feed(&self, id: &str, name: &str, args: Value) -> pill_proto::Applied {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.way.apply(Envelope::new(id.to_owned(), self.actor(), command)).await.unwrap_or_else(|err| panic!("{name}: {err}"))
    }

    /// A machine paired, for a rollout to update: this hub does not swap
    /// itself, and starts none with nothing in it.
    async fn with_a_machine(self) -> Hubbed {
        self.feed("pair-a-machine", "node.pair", json!({ "name": "Studio", "public_key": pill_hub::keys::digest("the studio machine's own key, long enough") })).await;
        self
    }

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

    /// The workspace's sandbox providers, as the record holds them now.
    async fn sandbox_providers(&self) -> Vec<pill_proto::SandboxProvider> {
        self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().expect("the workspace").sandbox_providers
    }

    async fn sign_in(&self, name: &str) -> Option<SignIn> {
        let name = name.to_owned();
        self.hub.record.read(move |store| store.find::<SignIn>(&name)).await.unwrap()
    }

    async fn recorded(&self, id: &str) -> bool {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.recorded(&id)).await.unwrap()
    }

    /// The lines `thread` was told that a change it asked for was not made.
    async fn told_not_made(&self, thread: &str) -> Vec<String> {
        let thread = thread.to_owned();
        let row = self.hub.record.read(move |store| store.find::<pill_proto::Thread>(&thread)).await.unwrap().expect("the thread");
        row.queued.iter().flat_map(|m| m.text.lines().map(str::to_owned).collect::<Vec<_>>()).filter(|l| l.contains("was not made")).collect()
    }

    /// The member says yes to the one part of `ask`: what his answer gave.
    fn yes(&mut self, ask: &str, part: &str) -> Value {
        self.member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }))
    }

    /// The yes the record holds for `ask`'s one part.
    fn answer(&mut self, ask: &str) -> Value {
        self.member.ask_row(ask)["parts"][0]["answer"].clone()
    }

    /// Why the yes to `ask` was used without being done, as the record's
    /// `ask.answer_used` says; `None` when it was used as done. Panics when
    /// it was never used.
    fn unapplied(&mut self, ask: &str) -> Option<String> {
        let events = self.member.events();
        let used = events.iter().find(|e| e["kind"] == "ask.answer_used" && e["row"]["id"] == ask).unwrap_or_else(|| panic!("the yes to {ask} was never used"));
        used["detail"]["unapplied"].as_str().map(str::to_owned)
    }

    /// The yes is used as changed, and written as a setting changed once.
    fn used_as_changed(&mut self, ask: &str) {
        let answer = self.answer(ask);
        assert!(!answer["used"].is_null(), "the yes was not used: {answer}");
        assert_eq!(self.unapplied(ask), None, "the yes was used as not done");
        let changed = self.member.events().iter().filter(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask).count();
        assert_eq!(changed, 1, "{ask} was written as changed {changed} times");
    }

    /// An API provider with its key pasted, not tried yet.
    async fn provider(&self, name: &str, url: &str) {
        self.feed(
            &format!("add-{name}"),
            "api_provider.add",
            json!({ "name": name, "preset": "custom", "base_url": url, "wire": "openai_compatible", "models": { "m-1": "" }, "verify": false, "key": format!("sk-{name}-0123456789abcdef") }),
        )
        .await;
    }

    /// A Claude subscription the hub holds and signs in itself.
    async fn claude(&self, name: &str) {
        self.feed(&format!("add-{name}"), "account.add", json!({ "name": name, "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "claude-x": "" } })).await;
    }

    /// Stops the hub and starts it again on the same folder, settled: the
    /// yeses it was stopped in the middle of are finished once it returns.
    async fn restarted(self) -> Hubbed {
        let Hubbed { hub, member, owner, _scratch } = self;
        let config = (*hub.config).clone();
        drop(member);
        hub.stop().await;
        let hub = Hub::start(config, Arc::new(ManualClock::at(T0))).await.unwrap();
        tokio::time::timeout(QUICK, hub.settle()).await.expect("the start's sweeps settled");
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        Hubbed { hub, member, owner, _scratch }
    }

    /// What a yes told as the hub stopped looks like in the record when
    /// the record did not take the change yet: the member's yes alone,
    /// not used.
    async fn yes_left(&mut self, ask: &str, part: &str) {
        let answer: Command = serde_json::from_value(json!({ "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).unwrap();
        self.hub.record.apply(Envelope::new(format!("left:{ask}"), self.actor(), answer)).await.unwrap();
        assert!(self.answer(ask)["used"].is_null(), "the yes was used before the hub finished it");
    }

    /// What a yes left when the hub stopped looks like in the record when
    /// the record took the change too: the member's yes, and the change
    /// itself applied as him under the id the hub finishes it under, with
    /// nothing of the hub's half done and the yes not used.
    async fn left_by_the_record(&mut self, ask: &str, part: &str) {
        self.yes_left(ask, part).await;
        let spec = self.member.ask_row(ask)["parts"][0]["spec"]["of"]["command"].clone();
        let inner: Command = serde_json::from_value(spec.clone()).unwrap_or_else(|err| panic!("{spec}: {err}"));
        let applied = self.hub.record.apply(Envelope::new(format!("setting-approved:{ask}:{part}"), self.actor(), inner)).await.unwrap();
        assert!(!applied.replayed, "{applied:?}");
        assert!(self.answer(ask)["used"].is_null(), "the yes was used before the hub finished it");
    }
}

/// A thread asks for `name`: the ask it raised, and its one part.
fn asked(worker: &mut Client, name: &str, args: Value) -> (String, String) {
    let sent = worker.done(name, args);
    let ask = &sent["output"]["ask"];
    let id = ask["id"].as_str().unwrap_or_else(|| panic!("`{name}` raised no ask: {sent}")).to_owned();
    let part = ask["parts"][0]["id"].as_str().unwrap().to_owned();
    (id, part)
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

/// An API provider held limited (and a model of it locked) after a 402:
/// a thread asks to test its key, the member says yes, and the key is
/// tried at the provider now, how it fared is kept, and the limit it
/// passed is lifted. The yes is used as changed. Before this fix this
/// yes ran the record's half alone: nothing was tried and the provider
/// stayed limited.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_key_test_tries_the_key_and_lifts_the_limit_it_passed() {
    let mut h = started("approved-api-test").await;
    let up = upstream(&["m-1", "m-2"]).await;
    h.provider("router", &up.url).await;
    for learned in [
        json!({ "account": "router", "learned": "limited", "until": T0 + 86_400_000, "cause": "the provider answered 402" }),
        json!({ "account": "router", "learned": "locked", "model": "m-1", "until": T0 + 86_400_000, "cause": "the provider answered 402" }),
    ] {
        let id = format!("learned-{}", learned["learned"].as_str().unwrap());
        let command: Command = serde_json::from_value(json!({ "name": "hub.account_learned", "args": learned })).unwrap();
        h.hub.record.hub(id, command).await.unwrap();
    }
    let row = h.account("router").await.unwrap();
    assert_eq!((row.state, row.locks.len()), (AccountState::Limited, 1));
    assert!(row.api.as_ref().unwrap().tested.is_none(), "not tried yet");

    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "api_provider.test", json!({ "name": "router" }));
    assert_eq!(up.calls.load(Ordering::SeqCst), 0, "a thread's ask tries nothing");
    h.yes(&ask, &part);

    assert!(up.calls.load(Ordering::SeqCst) >= 1, "the key was never tried at the provider");
    assert!(h.recorded(&format!("api-tested:setting-approved:{ask}:{part}")).await, "how the key fared was not told to the record");
    let row = h.account("router").await.unwrap();
    let tested = row.api.as_ref().and_then(|api| api.tested.clone()).expect("tested");
    assert!(tested.ok, "{tested:?}");
    assert_eq!(tested.at, T0);
    assert_eq!(row.state, AccountState::Ok, "the limit the key passed was not lifted");
    assert_eq!((row.cause, row.until), (None, None));
    assert!(row.locks.is_empty(), "{:?}", row.locks);
    h.used_as_changed(&ask);
    drop(worker);
    h.hub.stop().await;
}

/// A yes to a thread's `account.discover_models` asks the provider for its
/// models, and what it lists is kept as the account's discovery.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_discover_models_asks_the_provider() {
    let mut h = started("approved-discover").await;
    let up = upstream(&["m-1", "m-2", "m-3"]).await;
    h.provider("router", &up.url).await;
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.discover_models", json!({ "account": "router" }));
    assert_eq!(up.calls.load(Ordering::SeqCst), 0);
    h.yes(&ask, &part);
    let id = format!("api-models:setting-approved:{ask}:{part}");
    let by = std::time::Instant::now() + Duration::from_secs(20);
    let found = loop {
        if let Some(found) = h.account("router").await.unwrap().catalog.discovery.filter(|d| d.at == T0) {
            break found;
        }
        assert!(std::time::Instant::now() < by, "the models it lists were never kept");
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    assert!(found.ok && found.found == 3, "{found:?}");
    assert!(h.recorded(&id).await);
    assert!(up.calls.load(Ordering::SeqCst) >= 1);
    h.used_as_changed(&ask);
    drop(worker);
    h.hub.stop().await;
}

/// A yes to a thread's `account.cancel_sign_in` lets go of the flow the
/// hub kept for the sign-in under way, so its link is good no more. (A
/// thread's `account.sign_in` itself is never asked: the record starts it
/// and the hub gives every member its link on the thread's own call.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_call_to_cancel_a_sign_in_lets_its_flow_go() {
    let mut h = started("approved-cancel-sign-in").await;
    h.claude("Claude Max").await;
    let (_thread, mut worker) = h.worker();
    let started = worker.done("account.sign_in", json!({ "account": "Claude Max" }));
    assert_eq!(started["output"]["kind"], "sign_in_link", "{started}");
    assert!(h.has("signin:Claude Max"), "the flow, kept by the hub");
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Waiting);

    let (ask, part) = asked(&mut worker, "account.cancel_sign_in", json!({ "account": "Claude Max" }));
    assert!(h.has("signin:Claude Max"), "let go on the thread's ask alone");
    h.yes(&ask, &part);
    assert!(!h.has("signin:Claude Max"), "the flow of a sign-in called off was kept");
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Failed);
    h.used_as_changed(&ask);
    drop(worker);
    h.hub.stop().await;
}

/// A yes to a thread's removal of an API provider, by either command, lets
/// go of the key the hub kept for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_removal_of_a_provider_lets_its_key_go() {
    let mut h = started("approved-remove").await;
    let up = upstream(&["m-1"]).await;
    h.provider("router", &up.url).await;
    h.provider("spare", &up.url).await;
    assert!(h.has("api:router") && h.has("api:spare"));
    let (_thread, mut worker) = h.worker();
    for (name, args, account, secret) in [
        ("api_provider.remove", json!({ "name": "router" }), "router", "api:router"),
        ("account.remove", json!({ "account": "spare" }), "spare", "api:spare"),
    ] {
        let (ask, part) = asked(&mut worker, name, args);
        assert!(h.has(secret), "{name}: let go on the thread's ask alone");
        h.yes(&ask, &part);
        assert!(h.account(account).await.is_none(), "{name}: not removed");
        assert!(!h.has(secret), "{name}: the key of a removed provider was kept");
        h.used_as_changed(&ask);
    }
    drop(worker);
    h.hub.stop().await;
}

/// A yes to a thread's removal of a sandbox provider: the record asks it
/// of the member and leaves its doing to the hub (`hub_finishes`), which
/// sends it again as him (`finish_held`), through the way in as his own
/// command. The provider goes, and with it the key the hub kept for it
/// alone. A secret the member kept under a name like the hub's stays,
/// even once the provider that alone named it is removed the same way:
/// named before and by no row after, only whose it is (`Keys::hub_owns`)
/// keeps it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_removal_of_a_sandbox_provider_lets_its_key_go() {
    let mut h = started("approved-sandbox-remove").await;
    h.hub.keys.put_secret("sandbox:mine", "member-sandbox-key-0123", 1).unwrap();
    h.feed("add-boat", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "key": "boat-key-pasted-0123" })).await;
    let boat = h.sandbox_providers().await.into_iter().next().expect("the provider");
    assert_eq!(boat.credential.as_deref(), Some("sandbox:boat.dev"));
    assert!(h.has("sandbox:boat.dev") && h.has("sandbox:mine"));
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "sandbox_provider.remove", json!({ "provider": boat.id }));
    assert!(h.has("sandbox:boat.dev"), "let go on the thread's ask alone");
    assert!(h.sandbox_providers().await.iter().any(|p| p.id == boat.id), "removed on the thread's ask alone");
    h.yes(&ask, &part);
    assert!(h.sandbox_providers().await.iter().all(|p| p.id != boat.id), "not removed");
    assert!(!h.has("sandbox:boat.dev"), "the key the hub kept for a removed provider was kept");
    assert!(h.has("sandbox:mine"), "a secret the member kept was let go");
    h.used_as_changed(&ask);

    // The provider again, on the member's own `sandbox:mine`: the only row
    // that names it. A thread's removal, said yes to, takes the row and so
    // the name; the member's secret is never dropped with it.
    h.feed("add-boat-mine", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "sandbox:mine" })).await;
    let mine = h.sandbox_providers().await.into_iter().find(|p| p.plugin == "boat.dev").expect("the provider again");
    assert_eq!(mine.credential.as_deref(), Some("sandbox:mine"), "on the member's own secret");
    let (ask, part) = asked(&mut worker, "sandbox_provider.remove", json!({ "provider": mine.id }));
    h.yes(&ask, &part);
    assert!(h.sandbox_providers().await.iter().all(|p| p.id != mine.id), "not removed");
    assert!(h.has("sandbox:mine"), "a secret the member kept was let go with the provider that alone named it");
    h.used_as_changed(&ask);
    drop(worker);
    h.hub.stop().await;
}

/// Answers given together (`ask.answer_many`) that remove a channel let go
/// of the secrets the hub kept for it, as one answer does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_of_answers_removing_a_channel_lets_its_secrets_go() {
    let mut h = started("approved-many").await;
    h.feed("add-chan", "channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "chan-token-0123456789" }] })).await;
    assert!(h.has("channel:old-line:token"));
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "channel.remove", json!({ "channel": "Old Line" }));
    h.member.done("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": part, "value": { "kind": "yes" } }] }));
    let left = h.hub.record.read(|store| store.all::<pill_proto::Channel>()).await.unwrap();
    assert!(left.iter().all(|c| c.name != "Old Line"), "not removed: {left:?}");
    assert!(!h.has("channel:old-line:token"), "the secret of a channel removed in a batch was kept");
    drop(worker);
    h.hub.stop().await;
}

/// A yes to a key test the record took as the hub stopped: the key is
/// tried at the next start, how it fared kept, and the yes used as changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_test_the_record_took_as_the_hub_stopped_is_tried_at_the_next_start() {
    let mut h = started("replay-api-test").await;
    let up = upstream(&["m-1"]).await;
    h.provider("router", &up.url).await;
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "api_provider.test", json!({ "name": "router" }));
    drop(worker);
    h.left_by_the_record(&ask, &part).await;
    assert_eq!(up.calls.load(Ordering::SeqCst), 0, "tried with the record alone");

    let mut h = h.restarted().await;
    assert!(up.calls.load(Ordering::SeqCst) >= 1, "the key was never tried");
    assert!(h.recorded(&format!("api-tested:setting-approved:{ask}:{part}")).await);
    assert!(h.account("router").await.unwrap().api.unwrap().tested.is_some_and(|t| t.ok));
    h.used_as_changed(&ask);
    h.hub.stop().await;
}

/// A yes to calling a sign-in off that the record took as the hub stopped:
/// the flow the hub kept for it goes at the next start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_called_off_sign_in_the_record_took_as_the_hub_stopped_loses_its_flow_at_the_next_start() {
    let mut h = started("replay-cancel-sign-in").await;
    h.claude("Claude Max").await;
    h.feed("start-1", "account.sign_in", json!({ "account": "Claude Max" })).await;
    assert!(h.has("signin:Claude Max"));
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.cancel_sign_in", json!({ "account": "Claude Max" }));
    drop(worker);
    h.left_by_the_record(&ask, &part).await;
    assert!(h.has("signin:Claude Max"), "let go with the record alone");
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Failed);

    let mut h = h.restarted().await;
    assert!(!h.has("signin:Claude Max"), "the flow of a sign-in called off was kept");
    h.used_as_changed(&ask);
    h.hub.stop().await;
}

/// A yes to calling a sign-in off that the record took as the hub stopped,
/// with a new sign-in of the same account started since: the next start
/// never lets go of the new one's flow, which is still waiting.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_called_off_sign_in_finished_at_a_start_keeps_the_flow_of_one_started_since() {
    let mut h = started("replay-cancel-newer-sign-in").await;
    h.claude("Claude Max").await;
    h.feed("start-1", "account.sign_in", json!({ "account": "Claude Max" })).await;
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.cancel_sign_in", json!({ "account": "Claude Max" }));
    drop(worker);
    h.left_by_the_record(&ask, &part).await;
    // Started again before the hub finished the yes.
    let again = h.feed("start-2", "account.sign_in", json!({ "account": "Claude Max" })).await;
    assert!(matches!(again.output, pill_proto::Output::SignInLink { .. }), "{:?}", again.output);
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Waiting);
    assert!(h.has("signin:Claude Max"));

    let mut h = h.restarted().await;
    assert!(h.has("signin:Claude Max"), "the flow of the sign-in started since was let go");
    assert_eq!(h.sign_in("Claude Max").await.unwrap().state, SignInState::Waiting);
    h.used_as_changed(&ask);
    h.hub.stop().await;
}

/// A yes to removing an account that is gone by the time it is told is
/// refused and spent: an account added again under that name is never
/// removed by it at a later start, and its key is kept. The record weighs
/// it again as the thread that asked before the hub is left its part
/// (`setting::answered`, #13348 N2): an account gone and one sealed away
/// read alike, so it is refused there, the ask closed and the thread told,
/// and the hub never finishes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_yes_to_a_removal_is_spent_and_never_removes_one_added_again() {
    let mut h = started("approved-stale-remove").await;
    let up = upstream(&["m-1"]).await;
    h.provider("k", &up.url).await;
    let (thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.remove", json!({ "account": "k" }));
    drop(worker);
    // The member removes it himself first.
    h.feed("rm-k", "api_provider.remove", json!({ "name": "k" })).await;
    assert!(h.account("k").await.is_none() && !h.has("api:k"));
    h.yes(&ask, &part);
    let answer = h.answer(&ask);
    assert!(!answer["used"].is_null(), "a refused yes was left to be done again: {answer}");
    assert_eq!(h.member.ask_row(&ask)["state"], "withdrawn", "the ask is closed, never left open on a refused yes");
    assert!(!h.member.events().iter().any(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask), "written as changed");
    // The thread that asked is told it was not made, never left to go on
    // as if it were.
    let told = h.told_not_made(&thread).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("`account.remove`") && told[0].contains("could no longer be done"), "{told:?}");

    // Added again under its name, then the hub starts again.
    h.feed(
        "add-k-again",
        "api_provider.add",
        json!({ "name": "k", "preset": "custom", "base_url": up.url, "wire": "openai_compatible", "models": { "m-1": "" }, "verify": false, "key": "sk-k-again-0123456789abcdef" }),
    )
    .await;
    assert!(h.has("api:k"));
    let mut h = h.restarted().await;
    h.hub.way.finish_interrupted().await;
    assert!(h.account("k").await.is_some(), "the account added again was removed by a spent yes");
    assert!(h.has("api:k"), "its key was let go");
    let changed = h.member.events().iter().filter(|e| e["kind"] == "setting.changed" && e["detail"]["ask"] == ask.as_str()).count();
    assert_eq!(changed, 0, "a refused yes was written as changed");
    assert_eq!(h.told_not_made(&thread).await.len(), 1, "the thread was told again at a later start");
    h.hub.stop().await;
}

/// An account, or an API provider, work in a sealed project still needs is
/// not removed on the member's yes to a thread outside it: he is told what
/// needs it, and the thread only that it was refused. So is every thread that
/// lists the Inbox's notices.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_removal_refused_names_what_needs_it_to_the_member_alone() {
    let mut h = started("approved-needed-remove").await;
    let up = upstream(&["m-1"]).await;
    h.provider("k", &up.url).await;
    let vault = h.member.created("project.create", json!({ "name": "Vault" }));
    let sealed = h.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    h.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let reach = json!({ "projects": { "kind": "compartments", "compartments": [sealed] } });
    h.member.done("reach.set", json!({ "target": { "kind": "account", "account": "k" }, "reach": reach, "force": true }));
    let on = json!({ "kind": "needs", "of": { "kind": "account", "account": "k" } });
    h.member.done("item.file", json!({ "project": vault, "title": "SECRET acquisition", "waits_on": [{ "on": on }] }));
    let (thread, mut worker) = h.worker();
    for (send, args) in [("account.remove", json!({ "account": "k" })), ("api_provider.remove", json!({ "name": "k" }))] {
        let (ask, part) = asked(&mut worker, send, args);
        let said = h.member.ask(json!({ "do": "command", "name": "ask.answer", "args": { "ask": ask, "part": part, "value": { "kind": "yes" } } })).to_string();
        assert!(said.contains("SECRET acquisition"), "{send}: the member is told what needs it: {said}");
        assert!(!h.answer(&ask)["used"].is_null(), "{send}: the yes is spent");
    }
    let told = h.told_not_made(&thread).await;
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|text| text.contains("it was refused") && !text.contains("SECRET")), "{told:?}");
    let notices = h.member.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(!notices.contains("SECRET"), "{notices}");
    assert!(h.account("k").await.is_some() && h.has("api:k"), "kept");
    h.hub.stop().await;
}

/// What the Inbox's notices say as an open thread lists them
/// (`record_rows` of `notices`).
fn notices_listed(worker: &mut Client) -> String {
    let listed = worker.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "notices" } }));
    assert_eq!(listed["ok"], true, "the thread lists the Inbox's notices: {listed}");
    listed.to_string()
}

/// What a notice of a refused `account.update` says, as every open thread
/// lists it: that it was refused, never why.
const UPDATE_REFUSED_NOTICE: &str = "could not be done: it was refused. Try it again from Settings to see why.";

/// A yes the owner's assistant gives to a thread's change of an account's
/// models, refused as the hub finishes it (its sign-in has listed its own
/// models since it was asked, and takes none named by hand): the notice
/// every open thread lists, the thread that asked and the assistant are told
/// only that it was refused. The member, sending the same change himself, is
/// told why.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_assistants_yes_refused_tells_no_thread_why() {
    let mut h = started("approved-assistant-refused").await;
    h.claude("Claude Max").await;
    let (_thread, mut worker) = h.worker();
    h.member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = h.member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    let assistant = workspace["row"]["assistant_thread"].as_str().unwrap_or_else(|| panic!("no assistant thread: {workspace}")).to_owned();
    let mut assistant = connect_thread(&h.hub, &ThreadId::parse(&assistant).unwrap(), T0);

    // Its models alone: an account added, or its key or address changed, is
    // never finished on the assistant's own yes.
    let change = json!({ "account": "Claude Max", "models": { "claude-x": "", "claude-y": "" } });
    let (ask, part) = asked(&mut worker, "account.update", change.clone());
    // Not an account gone: the record refuses that yes itself, and the hub
    // never finishes it.
    let listed: Command = serde_json::from_value(json!({ "name": "hub.models_discovered", "args": { "account": "Claude Max", "models": [{ "name": "claude-x" }] } })).unwrap();
    h.hub.record.hub("listed", listed).await.unwrap();
    let told = assistant.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } })).expect_err("done on the assistant's yes").to_string();
    let answer = h.answer(&ask);
    assert_eq!(answer["through"], "assistant", "{answer}");
    assert!(!answer["used"].is_null(), "the yes is spent: {answer}");

    // Why, as the member alone reads it: his own call.
    let why = "runs only the models its harness lists";
    let direct = h.member.cmd("account.update", change).expect_err("a model named by hand was added").to_string();
    assert!(direct.contains(why), "the member's own call is told why: {direct}");

    assert!(told.contains("could not be done: it was refused; the member can try it again from Settings to see why."), "the assistant: {told}");
    assert!(!told.contains(why), "the assistant was told why: {told}");
    let unapplied = h.unapplied(&ask).expect("the yes was used as done");
    assert_eq!(unapplied, "could not be done: it was refused", "the thread that asked");
    for (who, lister) in [("the thread that asked", &mut worker), ("the assistant", &mut assistant)] {
        let listed = notices_listed(lister);
        assert_eq!(listed.matches(UPDATE_REFUSED_NOTICE).count(), 1, "{who} lists the one notice: {listed}");
        assert!(!listed.contains(why), "{who} lists why: {listed}");
    }
    drop((worker, assistant));
    h.hub.stop().await;
}

/// A yes to a thread's change of an account's key, the key moved out of the
/// thread's reach since it asked (a sealed project's account holds it now),
/// is refused as the key is checked again: the member, answering himself, is
/// told why, and the thread that asked and the notice every open thread
/// lists say only that it was refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_no_longer_reached_is_told_to_the_member_alone() {
    let mut h = started("approved-key-recheck").await;
    for key in ["team-key", "next-key"] {
        h.hub.keys.put_secret(key, &format!("{key}-value-0123456789"), T0).unwrap();
    }
    let account = |name: &str, key: &str| json!({ "name": name, "kind": "key", "provider": "custom", "format": "messages", "address": "https://models.example/v1", "credential": key, "models": { "claude-x": "" } });
    h.member.done("account.add", account("Team Key", "team-key"));
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.update", json!({ "account": "Team Key", "credential": "next-key" }));

    // Since it asked, the key is a sealed project's account's alone.
    let vault = h.member.created("project.create", json!({ "name": "Vault" }));
    let sealed = h.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    h.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    h.member.done("account.add", account("Vault Key", "next-key"));
    h.member.done("reach.set", json!({ "target": { "kind": "account", "account": "Vault Key" }, "reach": { "projects": { "kind": "only", "projects": [vault] }, "threads": { "kind": "none" } } }));

    let why = "no longer one the thread that asked reaches";
    let said = h.member.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } })).expect_err("a key out of reach was set").to_string();
    assert!(said.contains(why), "the member, answering himself, is told why: {said}");
    assert!(!h.answer(&ask)["used"].is_null(), "the yes is spent");
    assert_eq!(h.account("Team Key").await.expect("the account").credential, "team-key", "its key is as it was");

    let unapplied = h.unapplied(&ask).expect("the yes was used as done");
    assert_eq!(unapplied, "could not be done: it was refused", "the thread that asked");
    let listed = notices_listed(&mut worker);
    assert_eq!(listed.matches(UPDATE_REFUSED_NOTICE).count(), 1, "the thread lists the one notice: {listed}");
    for leak in [why, "next-key", "Vault Key"] {
        assert!(!listed.contains(leak), "a notice the thread lists names {leak:?}: {listed}");
    }
    drop(worker);
    h.hub.stop().await;
}

/// A sign-in told again under the id the record took it by (its answer
/// lost as the hub stopped) is answered by the record's first result, even
/// when the hub would refuse it if it were new: its account now points at
/// an address its provider is never reached at. The shape the hub wrote
/// into it the first time (a code asked of a provider that offers none is
/// a paste) is written again, so the record matches it as the same
/// command and never refuses it as an id used for another.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_told_again_after_a_restart_is_answered_by_its_first_result() {
    let h = started("replay-sign-in").await;
    h.claude("Claude Max").await;
    let start = json!({ "account": "Claude Max", "shape": "device_code" });
    let first = h.feed("start-1", "account.sign_in", start.clone()).await;
    assert!(!first.replayed);
    assert_eq!(h.sign_in("Claude Max").await.unwrap().shape, pill_proto::SignInShape::Paste, "the shape the hub runs was not written");
    // The account moved, by the record alone, to an address its provider
    // is never reached at: a sign-in new now is refused before the record.
    let moved: Command = serde_json::from_value(json!({ "name": "account.update", "args": { "account": "Claude Max", "address": "https://elsewhere.example.com" } })).unwrap();
    h.hub.record.apply(Envelope::new("move-away".to_owned(), h.actor(), moved)).await.unwrap();
    let fresh: Command = serde_json::from_value(json!({ "name": "account.sign_in", "args": start })).unwrap();
    let refused = h.hub.way.apply(Envelope::new("start-fresh".to_owned(), h.actor(), fresh.clone())).await.expect_err("a sign-in to an address its provider is not reached at");
    assert!(refused.to_string().contains("is reached only at"), "{refused}");
    assert!(!h.recorded("start-fresh").await);

    let h = h.restarted().await;
    let again = h.hub.way.apply(Envelope::new("start-1".to_owned(), h.actor(), fresh)).await.unwrap_or_else(|err| panic!("a sign-in told again was refused: {err}"));
    assert!(again.replayed, "a sign-in told again was taken as new: {again:?}");
    assert_eq!(again.revision, first.revision);
    assert_eq!(h.sign_in("Claude Max").await.unwrap().shape, pill_proto::SignInShape::Paste);
    h.hub.stop().await;
}

/// A yes to turning the hub off that the record took as the hub stopped
/// (the hub stopped before it marked the yes used) was done: the next
/// start uses it as changed, never turns the hub off again, and never
/// tells the thread that asked it was not made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_off_the_record_took_as_the_hub_stopped_is_used_as_changed() {
    let mut h = started("replay-turn-off-taken").await;
    let (thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "workspace.turn_off_hub", json!({}));
    drop(worker);
    h.left_by_the_record(&ask, &part).await;

    let mut h = h.restarted().await;
    h.used_as_changed(&ask);
    let told = h.told_not_made(&thread).await;
    assert!(told.is_empty(), "a turn-off that was done was told as not made: {told:?}");
    h.hub.stop().await;
}

/// A yes to turning the hub off that came as it stopped, before the record
/// took the change: the next start never turns the hub off, uses the yes
/// as not done, and tells the thread that asked it was not made, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_off_said_as_the_hub_stopped_tells_its_thread_once() {
    let mut h = started("replay-turn-off-left").await;
    let (thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "workspace.turn_off_hub", json!({}));
    drop(worker);
    h.yes_left(&ask, &part).await;

    let mut h = h.restarted().await;
    let answer = h.answer(&ask);
    assert!(!answer["used"].is_null(), "the yes was left to be done again: {answer}");
    let why = h.unapplied(&ask);
    assert!(why.as_deref().is_some_and(|why| why.starts_with("was not done")), "{why:?}");
    let told = h.told_not_made(&thread).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("`workspace.turn_off_hub`") && told[0].contains("the member's yes was not done: it came as the hub stopped"), "{told:?}");

    let h = h.restarted().await;
    assert_eq!(h.told_not_made(&thread).await.len(), 1, "the thread was told again at a later start");
    h.hub.stop().await;
}

/// A yes to removing a subscription the hub holds the sign-in of lets go of
/// that sign-in (`account:<name>`), which the member kept and no cleanup
/// of the hub's own secrets would drop: the account's removal does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_removing_a_held_sign_in_lets_its_sign_in_go() {
    let mut h = started("approved-remove-held").await;
    let held = r#"{"pill_sign_in":1,"access":"held-access-token-0123456789"}"#;
    assert!(pill_hub::signed_in::Held::is_held(held));
    // Kept as a member's own secret (`put_secret`), never as one the hub
    // named, so only the account's removal may let it go.
    h.hub.keys.put_secret("account:Claude Held", held, T0).unwrap();
    h.feed(
        "add-held",
        "account.add",
        json!({ "name": "Claude Held", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "credential": "account:Claude Held", "models": { "claude-x": "" } }),
    )
    .await;
    assert_eq!(h.account("Claude Held").await.unwrap().credential, "account:Claude Held");
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "account.remove", json!({ "account": "Claude Held" }));
    assert!(h.has("account:Claude Held"), "let go on the thread's ask alone");
    h.yes(&ask, &part);
    assert!(h.account("Claude Held").await.is_none(), "not removed");
    assert!(!h.has("account:Claude Held"), "the sign-in of a removed account was kept");
    h.used_as_changed(&ask);
    drop(worker);
    h.hub.stop().await;
}

/// Writes a release of `version`, signed by the test keys, into the mirror
/// as the stable channel's newest: once in this process, whichever test asks
/// first, the others waiting until it is whole. The tests run side by side
/// over the one mirror, and a manifest written again is signed anew (it names
/// the second it was made), so a hub reading then could be given the manifest
/// of one writing with the signature of another.
fn publish(version: &str) {
    static PUBLISHED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    let mut published = PUBLISHED.lock().unwrap();
    if published.contains(version) {
        return;
    }
    let mirror = mirror();
    let name = pill_release::manifest::tarball_name(version, "linux", "x86_64");
    let dir = mirror.join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    let bytes = vec![7u8; 1024];
    std::fs::write(dir.join(&name), &bytes).unwrap();
    let now = common::now_ms() as u64 / 1000;
    let manifest = pill_release::Manifest {
        schema: 1,
        channel: "stable".into(),
        version: version.into(),
        manifest_seq: 3,
        published_at: now,
        expires_at: now + 30 * 86_400,
        root_version: 1,
        commit: "0".repeat(40),
        protocol_range: pill_release::ProtocolRange { min: 1, max: pill_proto::wire::WIRE_VERSION },
        min_node_version: FROM.into(),
        min_native_version: None,
        interrupts_threads: None,
        node_version: String::new(),
        schema_version: 0,
        notes: format!("{version} for the test"),
        installers: Default::default(),
        artifacts: vec![pill_release::Artifact {
            name: name.clone(),
            os: "linux".into(),
            arch: "x86_64".into(),
            kind: "cli".into(),
            sha256: pill_release::trust::hex(&{
                use sha2::Digest;
                <[u8; 32]>::from(sha2::Sha256::digest(&bytes))
            }),
            size: bytes.len() as u64,
            url: format!("file://{}", dir.join(&name).display()),
            mirrors: Vec::new(),
        }],
    };
    let text = manifest.render();
    let sig = pill_release::sshsig::sign_ed25519(&pill_release::keys::test::primary(), text.as_bytes(), pill_release::MANIFEST_NAMESPACE);
    std::fs::write(dir.join("manifest.json"), &text).unwrap();
    std::fs::write(dir.join("manifest.json.sig"), &sig).unwrap();
    std::fs::create_dir_all(mirror.join("channels")).unwrap();
    std::fs::write(mirror.join("channels/stable.json"), &text).unwrap();
    std::fs::write(mirror.join("channels/stable.json.sig"), &sig).unwrap();
    published.insert(version.to_owned());
}

/// A thread asks for a rollout of a verified release; before the member
/// says yes the workspace moves to another release track. His yes is
/// checked against the hub as it is then (`check_start`): refused, no
/// rollout starts, and the yes is spent, so no later start rolls it out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_rollout_is_checked_as_the_hub_is_when_it_is_said() {
    let mut h = started_with("approved-fleet", true).await.with_a_machine().await;
    publish(TO);
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "fleet.update_start", json!({ "version": TO, "include_hub": false }));
    drop(worker);
    h.feed("to-redpill", "workspace.set_release_channel", json!({ "release_channel": pill_proto::fleet::REDPILL_CHANNEL })).await;
    let refused = h.member.cmd("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
    assert!(refused.is_err(), "a rollout of another track's release was started: {refused:?}");
    let rollout = |h: &Hubbed| {
        let record = h.hub.record.clone();
        async move { record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().fleet }
    };
    assert!(rollout(&h).await.is_none(), "a rollout started");
    let answer = h.answer(&ask);
    assert!(!answer["used"].is_null(), "the refused yes was left to be done again: {answer}");
    assert!(h.unapplied(&ask).is_some(), "the refused yes was used as done");

    let h = h.restarted().await;
    h.hub.way.finish_interrupted().await;
    assert!(rollout(&h).await.is_none(), "a later start rolled it out");
    h.hub.stop().await;
}

/// The release the hub found and verified, as its look tells the record:
/// an update of the hub and its machines that interrupts no thread.
async fn offered(h: &Hubbed, version: &str) {
    let available = pill_proto::fleet::UpdateAvailable { version: version.into(), manifest_seq: 1, published_at: 1, notes: String::new(), checked_at: T0, interrupts_threads: false, updates_nodes: true, updates_hub: true };
    let checked = pill_proto::fleet::UpdateChecked { available: Some(available), running: FROM.into(), channel: Some(pill_proto::fleet::DEFAULT_CHANNEL.into()) };
    h.hub.record.hub(format!("offered-{version}"), Command::HubUpdateChecked(checked)).await.unwrap();
}

/// The rollout the workspace holds, once one starts (within `QUICK`).
async fn started_rollout(h: &Hubbed) -> Option<pill_proto::fleet::FleetRollout> {
    let until = Instant::now() + QUICK;
    loop {
        let ws = h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
        if ws.fleet.is_some() || Instant::now() > until {
            return ws.fleet;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Auto-update turned on by the member, with a release already offered:
/// the hub starts its rollout by itself (the way in wakes the fleet).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn auto_update_turned_on_by_the_member_starts_the_release_offered() {
    let h = started_with("approved-auto-direct", true).await.with_a_machine().await;
    publish(TO);
    offered(&h, TO).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let ws = h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap();
    assert!(ws.fleet.is_none(), "started while auto-update was off");
    h.feed("auto-on", "workspace.set_auto_update", json!({ "auto_update": "all" })).await;
    let rollout = started_rollout(&h).await.expect("auto-update started no rollout");
    assert_eq!((rollout.target_version.as_str(), rollout.channel.as_str(), rollout.include_hub), (TO, "stable", true));
    h.hub.stop().await;
}

/// A thread asks to turn auto-update on: asked, never done by itself. The
/// member's yes is finished by the hub as his own (`hub_finishes`), and
/// the release offered rolls out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_to_a_threads_auto_update_is_finished_as_the_members_and_starts_the_release_offered() {
    let mut h = started_with("approved-auto-ask", true).await.with_a_machine().await;
    publish(TO);
    offered(&h, TO).await;
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "workspace.set_auto_update", json!({ "auto_update": "non_interrupting" }));
    drop(worker);
    let auto = |h: &Hubbed| {
        let record = h.hub.record.clone();
        async move { record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().auto_update }
    };
    assert_eq!(auto(&h).await, pill_proto::fleet::AutoUpdate::Off, "turned on without the member's yes");
    h.member.done("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "yes" } }));
    assert_eq!(auto(&h).await, pill_proto::fleet::AutoUpdate::NonInterrupting);
    assert!(h.unapplied(&ask).is_none(), "the yes was used without being done");
    let rollout = started_rollout(&h).await.expect("auto-update started no rollout");
    assert_eq!(rollout.target_version, TO);
    h.hub.stop().await;
}

/// A yes said in the thread (`thread.respond`) to a thread's removal of a
/// channel is finished as one in Settings is: the channel goes, and the
/// secrets the hub kept for it with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_said_in_the_thread_removing_a_channel_lets_its_secrets_go() {
    let mut h = started("approved-respond").await;
    h.feed("add-chan", "channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "chan-token-0123456789" }] })).await;
    assert!(h.has("channel:old-line:token"));
    let (thread, mut worker) = h.worker();
    let (ask, _part) = asked(&mut worker, "channel.remove", json!({ "channel": "Old Line" }));
    h.member.done("thread.respond", json!({ "thread": thread, "request": ask, "response": { "kind": "yes" } }));
    let left = h.hub.record.read(|store| store.all::<pill_proto::Channel>()).await.unwrap();
    assert!(left.iter().all(|c| c.name != "Old Line"), "not removed: {left:?}");
    assert!(!h.has("channel:old-line:token"), "the secret of a channel removed by a yes in the thread was kept");
    drop(worker);
    h.hub.stop().await;
}

/// One yes (`ask.answer`) to a thread's removal of a channel, the record
/// applying it inside the answer, lets go of the secret the hub kept for
/// it, as a batch and a yes in the thread do; a channel left in place
/// keeps its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_yes_removing_a_channel_lets_its_secrets_go() {
    let mut h = started("approved-one").await;
    h.feed("add-old", "channel.add", json!({ "name": "Old Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "chan-token-0123456789" }] })).await;
    h.feed("add-kept", "channel.add", json!({ "name": "Kept Line", "kind": "legacy", "secrets": [{ "name": "token", "value": "kept-token-0123456789" }] })).await;
    assert!(h.has("channel:old-line:token") && h.has("channel:kept-line:token"));
    let (_thread, mut worker) = h.worker();
    let (ask, part) = asked(&mut worker, "channel.remove", json!({ "channel": "Old Line" }));
    assert!(h.has("channel:old-line:token"), "let go on the thread's ask alone");
    h.yes(&ask, &part);
    let left = h.hub.record.read(|store| store.all::<pill_proto::Channel>()).await.unwrap();
    assert!(left.iter().all(|c| c.name != "Old Line"), "not removed: {left:?}");
    assert!(!h.has("channel:old-line:token"), "the secret of a channel removed by one yes was kept");
    assert!(h.has("channel:kept-line:token"), "the secret of a channel left in place was let go");
    drop(worker);
    h.hub.stop().await;
}

/// Lets the shared readers go however the test ends: a held reader that
/// never ends would hold the hub's stop, and the run, for ever.
struct Release(Arc<AtomicBool>);

impl Drop for Release {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// Every reader of the record's shared queue, held by a long read until
/// `let_go`; a shared read sent meanwhile waits behind them.
struct HeldReaders {
    release: Release,
    long: Vec<tokio::task::JoinHandle<()>>,
}

impl HeldReaders {
    /// Lets every held reader go and waits for each.
    async fn let_go(self) {
        drop(self.release);
        for read in self.long {
            read.await.unwrap();
        }
    }
}

/// Holds every shared reader of `h`'s record, and checks a shared read
/// then waits.
async fn hold_shared_readers(h: &Hubbed) -> HeldReaders {
    let record = h.hub.record.clone();
    let readers = record.readers();
    let held = Arc::new(AtomicBool::new(true));
    let release = Release(held.clone());
    let inside = Arc::new(AtomicUsize::new(0));
    let long: Vec<_> = (0..readers)
        .map(|_| {
            let (record, held, inside) = (record.clone(), held.clone(), inside.clone());
            tokio::spawn(async move {
                record
                    .read(move |_| {
                        inside.fetch_add(1, Ordering::SeqCst);
                        while held.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(())
                    })
                    .await
                    .unwrap()
            })
        })
        .collect();
    let until = Instant::now() + Duration::from_secs(10);
    while inside.load(Ordering::SeqCst) < readers && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(inside.load(Ordering::SeqCst), readers, "every shared reader held");
    assert!(tokio::time::timeout(Duration::from_millis(300), record.read(|_| Ok(()))).await.is_err(), "a shared read waits behind the held ones");
    HeldReaders { release, long }
}

/// An answer to an ask, one (`ask.answer`), a batch (`ask.answer_many`,
/// the member's or his assistant thread's) or a yes in the thread
/// (`thread.respond`), is applied while every reader of the record's
/// shared queue is held by a long read: it reads only by key
/// (`read_fast`), and an ask with no setting that may drop a secret never
/// reads every row that names one.
/// It used to queue behind those reads three times over, stalling a
/// member's answer for seconds on a busy hub.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_never_waits_behind_the_shared_readers() {
    let mut h = started("answer-fast").await;
    let (thread, mut worker) = h.worker();
    let raise = |worker: &mut Client, title: &str| -> String {
        let raised = worker.done(
            "ask.raise",
            json!({ "thread": thread, "title": title, "context": "The notes are written; the day picked puts them on the site.", "blocking": false, "parts": [{ "id": "day", "kind": "choice", "question": "Which day?", "required": true, "options": [{ "id": "a", "label": "Thursday", "consequence": "." }, { "id": "b", "label": "Friday", "consequence": "." }] }] }),
        );
        raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
    };
    let one = raise(&mut worker, "Ship the notes on which day?");
    let many = raise(&mut worker, "Post the update on which day?");
    let respond = raise(&mut worker, "Send the digest on which day?");
    let assisted = raise(&mut worker, "Close the poll on which day?");
    // An assistant line makes the owner's assistant thread, which answers
    // for him (`ask.answer_many` as a thread: the workspace read by key).
    h.member.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = h.member.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    let assistant = workspace["row"]["assistant_thread"].as_str().unwrap_or_else(|| panic!("no assistant thread: {workspace}")).to_owned();
    let assistant: Actor = serde_json::from_value(json!({ "kind": "thread", "thread": assistant })).unwrap();

    // Every shared reader held by a long read, and a shared read waiting.
    let held = hold_shared_readers(&h).await;

    // Every answer is applied meanwhile: the member's one, his batch, his
    // yes in the thread (`thread.respond`), and his assistant's batch.
    let answer = |id: &str, actor: Actor, name: &str, args: Value| {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        h.hub.way.apply(Envelope::new(id.to_owned(), actor, command))
    };
    let began = Instant::now();
    let one_done = tokio::time::timeout(PROMPTLY, answer("fast-one", h.actor(), "ask.answer", json!({ "ask": one, "part": "day", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }))).await;
    let one_took = began.elapsed();
    let began = Instant::now();
    let many_done = tokio::time::timeout(PROMPTLY, answer("fast-many", h.actor(), "ask.answer_many", json!({ "answers": [{ "ask": many, "part": "day", "value": { "kind": "chosen", "options": ["b"] } }], "through": "the app" }))).await;
    let many_took = began.elapsed();
    let began = Instant::now();
    let respond_done = tokio::time::timeout(PROMPTLY, answer("fast-respond", h.actor(), "thread.respond", json!({ "thread": thread, "request": respond, "response": { "kind": "chosen", "options": ["a"] } }))).await;
    let respond_took = began.elapsed();
    let began = Instant::now();
    let assisted_done = tokio::time::timeout(PROMPTLY, answer("fast-assisted", assistant, "ask.answer_many", json!({ "answers": [{ "ask": assisted, "part": "day", "value": { "kind": "chosen", "options": ["b"] } }] }))).await;
    let assisted_took = began.elapsed();
    held.let_go().await;
    let one_done = one_done.unwrap_or_else(|_| panic!("`ask.answer` waited behind the shared readers")).unwrap_or_else(|err| panic!("ask.answer: {err}"));
    let many_done = many_done.unwrap_or_else(|_| panic!("`ask.answer_many` waited behind the shared readers")).unwrap_or_else(|err| panic!("ask.answer_many: {err}"));
    let respond_done = respond_done.unwrap_or_else(|_| panic!("`thread.respond` waited behind the shared readers")).unwrap_or_else(|err| panic!("thread.respond: {err}"));
    let assisted_done = assisted_done.unwrap_or_else(|_| panic!("the assistant's `ask.answer_many` waited behind the shared readers")).unwrap_or_else(|err| panic!("the assistant's ask.answer_many: {err}"));
    eprintln!("ask.answer took {one_took:?}, ask.answer_many {many_took:?}, thread.respond {respond_took:?}, the assistant's ask.answer_many {assisted_took:?}, with every shared reader held");
    assert!(!one_done.replayed && !many_done.replayed && !respond_done.replayed && !assisted_done.replayed);
    assert_eq!(h.member.ask_row(&one)["parts"][0]["answer"]["value"]["options"], json!(["a"]), "the one answer was kept");
    assert_eq!(h.member.ask_row(&many)["parts"][0]["answer"]["value"]["options"], json!(["b"]), "the batch's answer was kept");
    assert_eq!(h.member.ask_row(&respond)["parts"][0]["answer"]["value"]["options"], json!(["a"]), "the answer in the thread was kept");
    let assisted_answer = h.member.ask_row(&assisted)["parts"][0]["answer"].clone();
    assert_eq!(assisted_answer["value"]["options"], json!(["b"]), "the assistant's answer was kept: {assisted_answer}");
    assert_eq!(assisted_answer["through"], "assistant", "{assisted_answer}");
    drop(worker);
    h.hub.stop().await;
}

/// `way_in.rs`'s `FAST_ANSWER_BATCH_MOST`: the most asks one answer's batch
/// reads on the point look-ups' readers.
const FAST_ANSWER_BATCH_MOST: usize = 64;

/// A batch of answers to at most `FAST_ANSWER_BATCH_MOST` asks reads them
/// on the point look-ups' readers, so it is applied while every shared
/// reader is held; one to more asks reads them on the shared readers
/// (`read_asks`), so it waits for them, then is applied whole. The two
/// batches differ by one ask and nothing else, so the wait is that read's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_past_the_fast_readers_most_reads_its_asks_on_the_shared_readers() {
    let mut h = started("answer-many-large").await;
    let (thread, mut worker) = h.worker();
    let mut raise = |title: String| -> String {
        let raised = worker.done(
            "ask.raise",
            json!({ "thread": thread, "title": title, "context": "The notes are written; the day picked puts them on the site.", "blocking": false, "parts": [{ "id": "day", "kind": "choice", "question": "Which day?", "required": true, "options": [{ "id": "a", "label": "Thursday", "consequence": "." }, { "id": "b", "label": "Friday", "consequence": "." }] }] }),
        );
        raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
    };
    let most: Vec<String> = (0..FAST_ANSWER_BATCH_MOST).map(|n| raise(format!("Ship note {n} on which day?"))).collect();
    let past: Vec<String> = (0..=FAST_ANSWER_BATCH_MOST).map(|n| raise(format!("Post update {n} on which day?"))).collect();
    let batch = |asks: &[String], option: &str| -> Command {
        let answers: Vec<Value> = asks.iter().map(|ask| json!({ "ask": ask, "part": "day", "value": { "kind": "chosen", "options": [option] } })).collect();
        serde_json::from_value(json!({ "name": "ask.answer_many", "args": { "answers": answers, "through": "the app" } })).unwrap()
    };

    let held = hold_shared_readers(&h).await;
    // At the most: read by key on the point look-ups' readers, applied now.
    let most_done = tokio::time::timeout(PROMPTLY, h.hub.way.apply(Envelope::new("many-at-most".to_owned(), h.actor(), batch(&most, "a"))))
        .await
        .unwrap_or_else(|_| panic!("a batch of {FAST_ANSWER_BATCH_MOST} asks waited behind the shared readers"))
        .unwrap_or_else(|err| panic!("ask.answer_many at the most: {err}"));
    // One past it: its asks are read on the shared readers, so it waits.
    let mut past_done = Box::pin(h.hub.way.apply(Envelope::new("many-past-most".to_owned(), h.actor(), batch(&past, "b"))));
    assert!(
        tokio::time::timeout(Duration::from_millis(500), &mut past_done).await.is_err(),
        "a batch of {} asks was applied with every shared reader held: it read on the point look-ups' readers",
        FAST_ANSWER_BATCH_MOST + 1
    );
    held.let_go().await;
    let past_done = tokio::time::timeout(QUICK, past_done).await.unwrap_or_else(|_| panic!("a batch past the most never finished")).unwrap_or_else(|err| panic!("ask.answer_many past the most: {err}"));

    assert!(!most_done.replayed && !past_done.replayed);
    for (asks, option) in [(&most, "a"), (&past, "b")] {
        for ask in asks {
            let answer = h.member.ask_row(ask)["parts"][0]["answer"].clone();
            assert_eq!(answer["value"]["options"], json!([option]), "{ask}: not kept: {answer}");
        }
    }
    drop(worker);
    h.hub.stop().await;
}

/// A rollout told again under the id the record took it by (its answer
/// lost as the hub stopped) is answered by the record's first result,
/// even when the hub would refuse it if it were new: the workspace moved
/// to another release track since, which never offers that release.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rollout_told_again_after_a_restart_is_answered_by_its_first_result() {
    let h = started_with("replay-rollout", true).await.with_a_machine().await;
    publish(TO);
    let start = json!({ "version": TO, "include_hub": false });
    let first = h.feed("roll-1", "fleet.update_start", start.clone()).await;
    assert!(!first.replayed);
    // Called off, so a rollout new now is checked again, and the track
    // moved: one new now is refused before the record.
    let _ = h.hub.way.apply(Envelope::new("roll-off".to_owned(), h.actor(), serde_json::from_value(json!({ "name": "fleet.update_cancel", "args": {} })).unwrap())).await;
    let state = h.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().fleet.map(|f| f.state);
    assert!(!matches!(state, Some(pill_proto::fleet::RolloutState::Rolling | pill_proto::fleet::RolloutState::Paused)), "{state:?}");
    h.feed("to-redpill", "workspace.set_release_channel", json!({ "release_channel": pill_proto::fleet::REDPILL_CHANNEL })).await;
    let fresh: Command = serde_json::from_value(json!({ "name": "fleet.update_start", "args": start })).unwrap();
    h.hub.way.apply(Envelope::new("roll-fresh".to_owned(), h.actor(), fresh.clone())).await.expect_err("a rollout of another track's release");
    assert!(!h.recorded("roll-fresh").await);

    let h = h.restarted().await;
    let again = h.hub.way.apply(Envelope::new("roll-1".to_owned(), h.actor(), fresh)).await.unwrap_or_else(|err| panic!("a rollout told again was refused: {err}"));
    assert!(again.replayed, "a rollout told again was taken as new: {again:?}");
    assert_eq!(again.revision, first.revision);
    h.hub.stop().await;
}
