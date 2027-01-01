//! Triggers that poll an MCP server's tool (`mcp_poll`), end to end through a
//! real hub: a hosted (`remote_mcp`) server's, polled by the hub itself from a
//! server that stands in for it, and a `stdio_mcp` one's, sent to a stand-in
//! node that keeps the integration.
//!
//! - One poll for a routine and threads' subscriptions alike, each told what
//!   its own filter matches, and nothing sent to any machine.
//! - A bundle's `server_id` is the server that is called.
//! - Signed out, taken away or ended, it asks no more; a hub started again
//!   goes on from where it was. Signed out, a thread in a cloud sandbox is
//!   told what one on a machine is.
//! - A hub that does not offer them, and a machine from before them.
//!
//! How one poll is made, checked, renewed and read is `src/mcp_triggers.rs`'s
//! own tests, and `pill-node`'s.
//!
//! Every name, address and token here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test integration_mcp_triggers`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_hub::remote_mcp::{token_key, HttpRequest, HttpResponse, RemoteMcpTokenStore, Transport};
use pill_hub::{Config, Hub, SystemClock};
use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CIDRS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
use pill_proto::wire::{HubFrame, IntegrationTriggerRun, NodeFrame, RoutineWatchEventFrame, RoutineWatchSpec, CAP_ROUTINE_SCRIPTS, INTEGRATION_MCP_TRIGGERS_FEATURE, WIRE_FEATURES};
use pill_proto::{Thread, ThreadId, TriggerRunKind};
use serde_json::{json, Value};

const OFFERED: &str = "integration_subscriptions,integration_mcp_triggers";
const HOSTED: &str = "https://mcp.betterstack.com";
const DRIVE: &str = "https://drivemcp.googleapis.com/mcp/v1";
const TOKEN: &str = "at-hosted-0123456789abcdef";
/// A fixed header the hosted server's manifest has sent with every request.
const SPLIT: &str = "x-ex-split-writes";

/// The hosted server's trigger every listener here waits on: its newest
/// items, every five seconds (the least a manifest may say).
fn items_new(more: Value) -> Value {
    let mut trigger = json!({
        "kind": "mcp_poll", "id": "items.new", "name": "New item", "tool_name": "list_items", "tool_args": { "project": "{param:project}", "limit": 20 },
        "params": { "project": { "type": "string", "description": "Only this project's." } },
        "poll_interval_secs": 5, "items_path": "items", "order": "newest_first", "dedupe_key": "id", "filter_fields": ["author"]
    });
    trigger.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    trigger
}

/// Telegram as bundled; a hosted server made from Better Stack's manifest, and
/// a bundle from Google Workspace's (without the bound on what is kept).
fn plugins() {
    static PLUGINS: OnceLock<PathBuf> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        let read = |manifest: PathBuf| -> Value { serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap() };
        // Each path whole and literal: the merge train's drift guard reads
        // them here, for RUNTIME_READS (pill-merge-train.mjs).
        let telegram = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/telegram/pill-plugin.json"));
        let mut hosted = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/better-stack/pill-plugin.json"));
        hosted["id"] = json!("dev.pill.ex-hosted");
        hosted["name"] = json!("Ex Hosted");
        hosted["triggers"] = json!([items_new(json!({}))]);
        hosted["runtime"]["remote_mcp_headers"] = json!({ SPLIT: "true" });
        let mut bundle = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json"));
        bundle["id"] = json!("dev.pill.ex-bundle");
        bundle["name"] = json!("Ex Bundle");
        bundle["triggers"] = json!([items_new(json!({ "server_id": "drive" }))]);
        bundle["triggers_policy"] = json!("enabled");
        bundle.as_object_mut().unwrap().remove("retention");
        let root = std::env::temp_dir().join(format!("pill-imt-plugins-{}", std::process::id()));
        for (id, manifest) in [("telegram", telegram), ("ex-hosted", hosted), ("ex-bundle", bundle)] {
            let to = root.join("integrations").join(id);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
        }
        // SAFETY (edition 2021: safe): set once, before any hub of this
        // process reads its catalog.
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        root
    });
}

/// A hosted server that lists what it is told to, newest first.
#[derive(Default)]
struct Hosted {
    items: Mutex<Vec<Value>>,
    /// Every request's address and body, and whether it carried [`TOKEN`],
    /// and [`SPLIT`] where its manifest names it and nowhere else.
    seen: Mutex<Vec<(String, Value, bool)>>,
}

impl Hosted {
    fn put(&self, id: &str, author: &str) {
        self.items.lock().unwrap().insert(0, json!({ "id": id, "author": author, "text": format!("by {author}, {TOKEN}") }));
    }

    fn calls(&self) -> Vec<(String, Value)> {
        self.seen.lock().unwrap().iter().filter(|(_, body, _)| body["method"] == "tools/call").map(|(url, body, _)| (url.clone(), body["params"].clone())).collect()
    }

    /// Waits for `n` more calls of its tool.
    async fn called(&self, n: usize) {
        let from = self.calls().len();
        let by = Instant::now() + Duration::from_secs(60);
        while self.calls().len() < from + n {
            assert!(Instant::now() < by, "{n} more calls waited for");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

impl Transport for Hosted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, String> {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        self.seen.lock().unwrap().push((request.url.clone(), body.clone(), request.header("authorization") == Some(format!("Bearer {TOKEN}").as_str()) && request.header(SPLIT) == (request.url == HOSTED).then_some("true")));
        let result = match body["method"].as_str().unwrap_or_default() {
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
            "tools/list" => json!({ "tools": [{ "name": "list_items", "annotations": { "readOnlyHint": true } }] }),
            "tools/call" => json!({ "structuredContent": { "items": self.items.lock().unwrap().clone() }, "content": [] }),
            _ => return Ok(HttpResponse { status: 202, ..HttpResponse::default() }),
        };
        let said = json!({ "jsonrpc": "2.0", "id": body["id"], "result": result });
        Ok(HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: said.to_string().into_bytes() })
    }
}

struct World {
    scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: String,
    studio: StandIn,
    studio_id: String,
    hosted: Arc<Hosted>,
    calls: u64,
}

fn config(data: &Path, offered: &str) -> Config {
    let mut config = Config::at(data);
    config.tick_ms = 50;
    config.features_override = Some(offered.to_owned());
    config
}

async fn studio(hub: &Hub, id: &str, less: &[&str]) -> StandIn {
    let mut features: Vec<&str> = WIRE_FEATURES.iter().copied().chain([CAP_ROUTINE_SCRIPTS, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EGRESS_CIDRS_FEATURE]).collect();
    features.retain(|f| !less.contains(f));
    match StandIn::hello_full(&format!("ws://{}", hub.node_address()), id, "the-key-of-the-studio", None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

impl World {
    async fn open(name: &str) -> World {
        Self::open_as(name, OFFERED, &[]).await
    }

    async fn open_as(name: &str, offered: &str, less: &[&str]) -> World {
        plugins();
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let config = config(&data, offered);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", &SystemClock).unwrap().to_string();
        let hosted = Arc::new(Hosted::default());
        let hub = Hub::start(config, Arc::new(SystemClock)).await.unwrap();
        hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(hosted.clone());
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.harness("a-harness");
        let studio_id = "nod_01JD0000000000000000000001".to_owned();
        member.done("node.pair", json!({ "id": studio_id, "name": "studio", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
        let studio = studio(&hub, &studio_id, less).await;
        World { scratch, hub, member, owner, studio, studio_id, hosted, calls: 0 }
    }

    /// The hub stopped and started again on what it kept.
    async fn again(self) -> World {
        let World { scratch, hub, member, owner, studio: old, studio_id, hosted, calls } = self;
        drop((member, old));
        hub.stop().await;
        let hub = Hub::start(config(&scratch.dir.join("hub"), OFFERED), Arc::new(SystemClock)).await.unwrap();
        hub.way.mcp().unwrap().set_remote_transport(hosted.clone());
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        let studio = studio(&hub, &studio_id, &[]).await;
        World { scratch, hub, member, owner, studio, studio_id, hosted, calls }
    }

    /// `integration` signed in as `work` and given to Personal & Home; the
    /// profile's id. A hosted server's sign-in is kept for `resource`.
    async fn connect(&mut self, integration: &str, resource: Option<&[&str]>) -> String {
        let at = if resource.is_none() { json!({ "integration_id": integration, "default_node": self.studio_id }) } else { json!({ "integration_id": integration }) };
        self.member.done("integration.connect", at);
        let mut add = json!({ "integration_id": integration, "name": "work", "slug": "work", "account_label": "an account", "capability_tier": "standard" });
        if integration == "telegram" {
            add["provider"] = json!("telegram_login");
        }
        let profile = self.member.created("integration.profile_add", add);
        if let Some([first, rest @ ..]) = resource {
            let tokens = serde_json::from_value(json!({ "access_token": TOKEN, "expires_at_ms": 9_999_999_999_999_i64, "resource": first, "bundle_resources": rest })).unwrap();
            RemoteMcpTokenStore::new(self.hub.keys.clone()).save(&token_key(integration, Some(&profile)), &tokens, 1).unwrap();
        }
        signed_in(&self.hub, &profile).await;
        self.give(integration, Some("standard"));
        profile
    }

    fn give(&mut self, integration: &str, tier: Option<&str>) {
        let mut args = json!({ "place": { "kind": "home" }, "integration_id": integration, "all_profiles": tier.is_some(), "max_capability_tier": tier.unwrap_or("read_only") });
        if tier.is_none() {
            args["profiles"] = json!([]);
        }
        self.member.done("integration.set_access", args);
    }

    fn thread(&mut self, title: &str) -> ThreadId {
        ThreadId::parse(&self.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "target": format!("node:{}", self.studio_id) }))).unwrap()
    }

    /// A thread in a cloud sandbox of a provider whose sandboxes take no
    /// thread's turn: what it is told waits in its queue, and none is made.
    #[cfg(unix)]
    async fn sandboxed(&mut self, title: &str) -> ThreadId {
        let plugin = self.scratch.dir.join("pill-sandbox-jobs");
        std::fs::write(&plugin, "#!/bin/sh\ncase \"$1\" in describe) echo '{\"api\":1,\"name\":\"Jobs\",\"fields\":{}}' ;; *) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;; esac\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
        self.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Jobs" }));
        let workspace = self.hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().expect("the workspace");
        let provider = workspace.sandbox_providers.into_iter().find(|p| p.name == "Jobs").expect("the provider").id;
        let thread = ThreadId::parse(&self.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "target": format!("sandbox:{provider}") }))).unwrap();
        let id = thread.clone();
        let runs = self.hub.record.read(move |store| pill_hub::integrations::subscriptions::listens_from(store, &store.find::<Thread>(id.as_str())?.expect("the thread"))).await.unwrap();
        assert_eq!(runs, Some(pill_proto::EffectiveRuntime::Sandbox { provider }), "the premise");
        thread
    }

    fn routine(&mut self, name: &str, when: Value) -> Value {
        json!({ "scope": { "kind": "workspace" }, "name": name, "when": when, "does": { "kind": "turn", "text": "Look.", "model": "test-model-x", "harness": "a-harness" } })
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("call-{}-{}", std::process::id(), self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => Err(why),
        }
    }

    fn rows(&mut self, kind: &str) -> Vec<Value> {
        self.member.get("rows", json!({ "kind": kind })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).collect()
    }

    /// The ids of the events that set `routine` off, once there are `n`.
    async fn set_off(&mut self, routine: &str, n: usize) -> Vec<String> {
        let by = Instant::now() + Duration::from_secs(60);
        loop {
            self.hub.settle().await;
            let runs = self.rows("run");
            let lines = runs.iter().filter(|run| run["routine"] == routine).flat_map(|run| run["trigger"]["payloads"].as_array().cloned().unwrap_or_default()).flat_map(|text| text.as_str().unwrap().lines().map(str::to_owned).collect::<Vec<_>>());
            let ids: Vec<String> = lines
                .map(|line| {
                    assert!(!line.contains(TOKEN), "the sign-in never leaves the hub's own call: {line}");
                    serde_json::from_str::<Value>(&line).unwrap()["item_id"].as_str().unwrap().to_owned()
                })
                .collect();
            if ids.len() >= n {
                return ids;
            }
            assert!(Instant::now() < by, "{n} events waited for: {ids:?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// The ids of the events `thread` was told by its subscription, once
    /// there are `n`.
    async fn told(&mut self, thread: &ThreadId, n: usize) -> Vec<String> {
        let by = Instant::now() + Duration::from_secs(60);
        loop {
            self.hub.settle().await;
            let id = thread.clone();
            let row = self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
            let steered = self.member.events().into_iter().filter(|e| e["kind"] == "thread.steered" && e["row"]["id"] == thread.as_str()).filter_map(|e| e["detail"]["text"].as_str().map(str::to_owned));
            let mut texts: Vec<String> = Vec::new();
            for text in row.queued.into_iter().map(|message| message.text).chain(steered).filter(|text| text.starts_with("[Integration event")) {
                if !texts.contains(&text) {
                    texts.push(text);
                }
            }
            assert!(texts.iter().all(|text| !text.contains(TOKEN)));
            let ids: Vec<String> = texts.iter().flat_map(|text| serde_json::from_str::<Vec<Value>>(text.lines().nth(4).unwrap()).unwrap()).map(|event| event["id"].as_str().unwrap().to_owned()).collect();
            if ids.len() >= n {
                return ids;
            }
            assert!(Instant::now() < by, "{n} events waited for: {texts:#?}");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// What `thread` was told of its subscription that ended, once it was.
    #[cfg(unix)]
    async fn told_it_ended(&mut self, thread: &ThreadId) -> String {
        let by = Instant::now() + Duration::from_secs(60);
        loop {
            self.hub.settle().await;
            let id = thread.clone();
            let row = self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
            let steered = self.member.events().into_iter().filter(|e| e["kind"] == "thread.steered" && e["row"]["id"] == thread.as_str()).filter_map(|e| e["detail"]["text"].as_str().map(str::to_owned));
            let mut texts = row.queued.into_iter().map(|message| message.text).chain(steered);
            if let Some(text) = texts.find(|text| text.starts_with("[Integration subscription ended")) {
                return text;
            }
            assert!(Instant::now() < by, "{thread} is never told it ended");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    fn standing(&mut self, routine: &str) -> Value {
        self.rows("routine").into_iter().find(|r| r["id"] == routine).expect("the routine")["watch"]["status"].clone()
    }

    async fn stands(&mut self, routine: &str, state: &str) -> Value {
        let by = Instant::now() + Duration::from_secs(60);
        loop {
            let status = self.standing(routine);
            if status["state"] == state {
                return status;
            }
            assert!(Instant::now() < by, "{routine} is {status}, not {state}");
            self.hub.settle().await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Fails if the studio is sent a watcher within `quiet`.
    async fn studio_runs_nothing(&mut self, quiet: Duration) {
        let until = Instant::now() + quiet;
        while let Ok(frame) = self.studio.next(until.saturating_duration_since(Instant::now())).await {
            assert!(!matches!(&frame, HubFrame::RoutineWatchSync(sync) if !sync.watches.is_empty()), "a hosted server's trigger is no machine's: {frame:?}");
        }
    }

    async fn watch(&mut self, what: &str) -> RoutineWatchSpec {
        self.studio
            .until(what, |frame| match frame {
                HubFrame::RoutineWatchSync(sync) => sync.watches.first().cloned(),
                _ => None,
            })
            .await
    }
}

fn by_author(author: &str) -> Value {
    json!({ "clauses": [{ "field": "author", "op": "eq", "value": author }] })
}

fn on_items(integration: &str) -> Value {
    json!({ "kind": "integration_trigger", "integration_id": integration, "profile_id": "work", "trigger_id": "items.new", "debounce_ms": 1000 })
}

/// One poll of a hosted server, by the hub, for a routine and two threads:
/// each told what its filter matches, once. Each leaves without the others
/// missing anything; signed out, the hub asks no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_servers_tool_is_polled_once_for_everyone_who_listens() {
    let mut w = World::open("imt-hosted").await;
    let profile = w.connect("ex-hosted", Some(&[HOSTED])).await;
    w.hosted.put("1", "ada");
    let all = w.routine("Everyone's", on_items("ex-hosted"));
    let all = w.member.created("routine.create", all);
    let status = w.stands(&all, "running").await;
    assert_eq!(status["node"], pill_hub::integrations::HUB_TRIGGER_HOST);
    assert_eq!(w.hosted.calls()[0], (HOSTED.to_owned(), json!({ "name": "list_items", "arguments": { "limit": 20 } })), "a parameter not set is left out");

    let (ada, eve) = (w.thread("Waits on Ada"), w.thread("Waits on Eve"));
    let listing = w.call(&ada, "integration_catalog", json!({ "query": "ex-hosted" })).await.unwrap();
    assert!(listing.to_string().contains("\"kind\":\"mcp_poll\""), "{listing}");
    let mut subs = Vec::new();
    for (thread, author) in [(&ada, "ada"), (&eve, "eve")] {
        let made = w.call(thread, "integration_subscribe", json!({ "integration": "ex-hosted", "trigger": "items.new", "filter": by_author(author), "debounce_ms": 0 })).await.unwrap();
        assert_eq!((&made["status"], &made["waiting"]), (&json!("active"), &Value::Null), "{made}");
        subs.push(made["subscription_id"].as_str().unwrap().to_owned());
    }
    w.hosted.called(2).await;
    w.hosted.put("2", "eve");
    w.hosted.put("3", "ada");
    assert_eq!(w.set_off(&all, 2).await, ["2", "3"], "not what was there before");
    assert_eq!(w.told(&ada, 1).await, ["3"]);
    assert_eq!(w.told(&eve, 1).await, ["2"]);
    // One session's calls, five seconds apart, for all three.
    let from = w.hosted.calls().len();
    let began = Instant::now();
    w.hosted.called(3).await;
    assert!(began.elapsed() > Duration::from_secs(9) && w.hosted.calls().len() == from + 3);
    assert!(w.hosted.seen.lock().unwrap().iter().all(|(url, _, carried)| url == HOSTED && *carried), "its sign-in and its fixed header, only ever to its own server");
    w.studio_runs_nothing(Duration::from_millis(300)).await;

    // The routine goes, and one thread: the other goes on from there.
    w.member.done("routine.remove", json!({ "routine": all }));
    w.call(&eve, "integration_unsubscribe", json!({ "subscription_id": subs[1] })).await.unwrap();
    w.hosted.put("4", "ada");
    assert_eq!(w.told(&ada, 2).await, ["3", "4"]);

    // Signed out: the subscription ends, saying so, and nothing more is asked.
    let expired = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), pill_proto::ProfileAuthState::Expired, None));
    w.hub.record.hub("test-signed-out".to_owned(), expired).await.unwrap();
    let by = Instant::now() + Duration::from_secs(20);
    while w.call(&ada, "integration_subscriptions", json!({})).await.unwrap()["count"] != 0 {
        assert!(Instant::now() < by, "it ends");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let asked = w.hosted.calls().len();
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(w.hosted.calls().len(), asked);
}

/// A hosted server is called by the hub itself, from anywhere: signed out, a
/// thread in a cloud sandbox, which no machine keeps it for, is told what one
/// on a machine is, never that it could not be reached from there.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hosted_server_signed_out_is_said_the_same_to_a_thread_in_a_sandbox() {
    let mut w = World::open("imt-hosted-sandbox").await;
    let profile = w.connect("ex-hosted", Some(&[HOSTED])).await;
    let (on_machine, in_sandbox) = (w.thread("On a machine"), w.sandboxed("In a sandbox").await);
    for thread in [&on_machine, &in_sandbox] {
        let made = w.call(thread, "integration_subscribe", json!({ "integration": "ex-hosted", "trigger": "items.new", "debounce_ms": 0 })).await.unwrap();
        assert_eq!((&made["status"], &made["waiting"]), (&json!("active"), &Value::Null), "{made}");
    }
    let expired = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), pill_proto::ProfileAuthState::Expired, None));
    w.hub.record.hub("test-signed-out".to_owned(), expired).await.unwrap();
    let why = "ex-hosted is given to this thread but cannot run now: profile `work`: its sign-in expired; the owner signs it in again in Settings, Integrations. This thread already has access (no access request needed): subscribe again once the owner has fixed it, if you still wait on it";
    for (thread, place) in [(&on_machine, "on a machine"), (&in_sandbox, "in a sandbox")] {
        let told = w.told_it_ended(thread).await;
        let (head, rest) = told.split_once('\n').unwrap();
        let (about, said) = rest.split_once('\n').unwrap();
        assert_eq!(head, "[Integration subscription ended — ex-hosted · items.new]", "{place}");
        assert_eq!(serde_json::from_str::<Value>(about).unwrap()["status"], "access_lost", "{place}: {about}");
        assert_eq!(said, pill_proto::fenced_verbatim(why), "{place}");
    }
}

/// A bundle's trigger is asked of the server it names, under the bundle's one
/// sign-in; its access taken away stops it, and given again it goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bundles_trigger_is_asked_of_the_server_it_names() {
    let mut w = World::open("imt-bundle").await;
    w.connect("ex-bundle", Some(&["https://gmailmcp.googleapis.com/mcp/v1", DRIVE])).await;
    let mut when = on_items("ex-bundle");
    when["params"] = json!({ "project": "apollo" });
    let made = w.routine("Files", when);
    let files = w.member.created("routine.create", made);
    w.stands(&files, "running").await;
    assert_eq!(w.hosted.calls()[0], (DRIVE.to_owned(), json!({ "name": "list_items", "arguments": { "project": "apollo", "limit": 20 } })));
    assert!(w.hosted.seen.lock().unwrap().iter().all(|(url, _, carried)| url == DRIVE && *carried), "no other server of the bundle is asked");
    w.give("ex-bundle", None);
    w.stands(&files, "waiting").await;
    let asked = w.hosted.calls().len();
    w.hosted.put("1", "ada");
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(w.hosted.calls().len(), asked, "not given: not asked");
    // Google's Read-only level is held by the sign-in's scopes, and this one
    // proves none: a tool that only reads is refused all the same.
    w.give("ex-bundle", Some("read_only"));
    let refused = w.stands(&files, "backoff").await;
    assert!(refused["last_error"].as_str().unwrap().contains("not allowed at the read_only level"), "{refused}");
    assert_eq!(w.hosted.calls().len(), asked, "refused before it is called");
    w.give("ex-bundle", Some("standard"));
    assert_eq!(w.set_off(&files, 1).await, ["1"], "what came meanwhile, from where it was");
}

/// What the hub kept is there once it starts again: nothing said twice, and
/// what came while it was away is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_goes_on_from_where_it_was() {
    let mut w = World::open("imt-again").await;
    w.connect("ex-hosted", Some(&[HOSTED])).await;
    w.hosted.put("1", "ada");
    let made = w.routine("Everyone's", on_items("ex-hosted"));
    let all = w.member.created("routine.create", made);
    w.stands(&all, "running").await;
    w.hosted.put("2", "eve");
    assert_eq!(w.set_off(&all, 1).await, ["2"]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let kept = w.scratch.dir.join("hub/integration_triggers.db");
        assert_eq!(std::fs::metadata(kept).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let mut w = w.again().await;
    w.hosted.put("3", "ada");
    assert_eq!(w.set_off(&all, 2).await, ["2", "3"]);
    w.hosted.called(2).await;
    assert_eq!(w.set_off(&all, 2).await, ["2", "3"], "each once");
}

/// A `stdio_mcp` server's trigger goes to the machine that keeps it, as its
/// sessions are hosted there and with no word of anyone's, one for all who
/// ask for the same chat.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_local_servers_tool_is_polled_on_the_machine_that_keeps_it() {
    let mut w = World::open("imt-stdio").await;
    w.connect("telegram", None).await;
    let thread = w.thread("Waits on a chat");
    let ask = |chat: &str| json!({ "integration": "telegram", "trigger": "messages.new", "params": { "chat": chat, "topic": 7 }, "filter": { "clauses": [{ "field": "sender_id", "op": "eq", "value": 5 }] }, "debounce_ms": 0 });
    for bad in ["", "a b", "../x", "-rf"] {
        assert!(w.call(&thread, "integration_subscribe", ask(bad)).await.is_err(), "{bad:?}");
    }
    let mut unscoped = ask("1");
    unscoped["params"] = json!({});
    assert!(w.call(&thread, "integration_subscribe", unscoped).await.unwrap_err().contains("needs the parameter `chat`"));
    w.call(&thread, "integration_subscribe", ask("-1001234567890")).await.unwrap();
    let spec = w.watch("the chat's watcher").await;
    let run: IntegrationTriggerRun = spec.integration.clone().unwrap();
    assert_eq!((run.kind, run.run.program.as_str(), run.run.argv.len(), run.shared, run.match_filter.is_none()), (TriggerRunKind::McpPoll, "telegram-mcp", 0, true, true));
    let entry = pill_hub::integrations::catalog().get("telegram").unwrap();
    assert_eq!(run.run.proxied, pill_hub::integrations::mcp_confined(entry), "held as its sessions are");
    assert!(run.run.proxied && run.run.allowed_cidrs.iter().any(|range| range == "149.154.160.0/20"), "and reaching Telegram as they do: {:?}", run.run.allowed_cidrs);
    let call = run.mcp.clone().unwrap();
    assert_eq!((call.tool_name.as_str(), &call.tool_args["chat_id"], &run.params["chat"]), ("list_messages", &json!("{param:chat}"), &"-1001234567890".to_owned()), "its machine fills them, and checks them again");
    let line = |id: i64, sender: i64| pill_proto::normalize_trigger_event("telegram", &run.profile_id, "messages.new", None, Some("id"), json!({ "id": id, "sender_id": sender }), 1).line();
    let frame = RoutineWatchEventFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: 1, seq: 1, at: 1, payloads: vec![line(1, 4), line(2, 5)], dropped: 0 };
    w.studio.send(&NodeFrame::RoutineWatchEvent(frame)).await;
    assert_eq!(w.told(&thread, 1).await, ["2"], "its filter is read here");
    assert!(w.hosted.seen.lock().unwrap().is_empty());
}

/// A machine from before `mcp_poll` could not read one: it is never sent one,
/// and whoever asks is told to update it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_machine_is_never_sent_a_tools_poll() {
    let mut w = World::open_as("imt-older", OFFERED, &[INTEGRATION_MCP_TRIGGERS_FEATURE]).await;
    w.connect("telegram", None).await;
    let made = w.routine("Chats", json!({ "kind": "integration_trigger", "integration_id": "telegram", "profile_id": "work", "trigger_id": "messages.new", "params": { "chat": "1" } }));
    let chats = w.member.created("routine.create", made);
    let status = w.stands(&chats, "waiting").await;
    assert!(status["reason"].as_str().unwrap().contains("before triggers that poll an MCP server's tool: update it"), "{status}");
    let thread = w.thread("Waits");
    let refused = w.call(&thread, "integration_subscribe", json!({ "integration": "telegram", "trigger": "messages.new", "params": { "chat": "1" } })).await.unwrap_err();
    assert!(refused.contains("update it"), "{refused}");
    w.studio_runs_nothing(Duration::from_millis(500)).await;
}

/// Nor is one from before a held server could reach a service by its
/// addresses: it would run Telegram's with no network, and say nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_cannot_reach_telegram_is_not_sent_its_poll() {
    let mut w = World::open_as("imt-cidrs", OFFERED, &[INTEGRATION_EGRESS_CIDRS_FEATURE]).await;
    w.connect("telegram", None).await;
    let made = w.routine("Chats", json!({ "kind": "integration_trigger", "integration_id": "telegram", "profile_id": "work", "trigger_id": "messages.new", "params": { "chat": "1" } }));
    let chats = w.member.created("routine.create", made);
    let status = w.stands(&chats, "waiting").await;
    assert!(status["reason"].as_str().unwrap().contains("by its addresses: update it"), "{status}");
    w.studio_runs_nothing(Duration::from_millis(500)).await;
}

/// A hub that does not offer them names none, refuses one to a thread and to
/// a routine alike, and polls nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_them_runs_none() {
    let mut w = World::open_as("imt-off", "integration_subscriptions,-integration_mcp_triggers", &[]).await;
    w.connect("ex-hosted", Some(&[HOSTED])).await;
    w.connect("telegram", None).await;
    let thread = w.thread("Waits");
    for (integration, trigger) in [("ex-hosted", "items.new"), ("telegram", "messages.new")] {
        let listing = w.call(&thread, "integration_catalog", json!({ "query": integration })).await.unwrap();
        assert!(!listing.to_string().contains("mcp_poll") && !listing.to_string().contains(trigger), "{listing}");
        let refused = w.call(&thread, "integration_subscribe", json!({ "integration": integration, "trigger": trigger })).await.unwrap_err();
        assert!(refused.contains("not enabled on this hub"), "{refused}");
        let when = json!({ "kind": "integration_trigger", "integration_id": integration, "profile_id": "work", "trigger_id": trigger });
        let made = w.routine("Refused", when);
        let refused = w.member.cmd("routine.create", made).expect_err("refused");
        assert!(format!("{refused:?}").contains("not enabled on this hub"), "{refused:?}");
    }
    w.studio_runs_nothing(Duration::from_millis(300)).await;
    assert!(w.hosted.seen.lock().unwrap().is_empty());
}
