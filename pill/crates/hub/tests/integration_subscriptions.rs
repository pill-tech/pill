//! Threads' live subscriptions to integrations' triggers
//! (`integration_subscribe`), and one watcher shared by everyone who listens
//! to the same trigger, end to end through a real hub and a stand-in node
//! that keeps the integrations.
//!
//! - One watcher runs on the node for routines and subscriptions alike, with
//!   no filter of its own; each gets the events its own filter matches, and
//!   none is lost to another's.
//! - What wakes a thread, what gathers into one message, and every way a
//!   subscription ends: its time, its events, its thread, its access, its
//!   trigger giving up.
//! - Who may make, end and see one, how many there may be, and a hub that
//!   does not offer them.
//!
//! Every name, address and number here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test integration_subscriptions`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{IntegrationAnswer, IntegrationOp, IntegrationResult, IntegrationRunOutput, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
use pill_proto::wire::{HubFrame, NodeFrame, RoutineWatchEventFrame, RoutineWatchSpec, RoutineWatchStateFrame, RoutineWatchSync, CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGER_SHARED_FEATURE, WIRE_FEATURES};
use pill_proto::{RoutineWatchReport, Thread, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const OFFERED: &str = "integration_subscriptions";

/// The bundled manifests every hub in this file reads, as they are.
fn plugins() -> &'static PathBuf {
    static PLUGINS: OnceLock<PathBuf> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pill-isb-plugins-{}", std::process::id()));
        // Each named whole, so the merge train plans this test for a change to
        // any of them (`RUNTIME_READS`).
        for (id, from) in [
            ("github", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/github/pill-plugin.json")),
            ("wacli", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/wacli/pill-plugin.json")),
            ("uber", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/uber/pill-plugin.json")),
            ("agent-browser", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/agent-browser/pill-plugin.json")),
            ("notion", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/notion/pill-plugin.json")),
            ("jira", concat!(env!("CARGO_MANIFEST_DIR"), "/../../plugins/integrations/jira/pill-plugin.json")),
        ] {
            let to = root.join("integrations").join(id);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(from, to.join("pill-plugin.json")).unwrap();
        }
        // As many whose words a query for GitHub matches as the whole catalog
        // has, and none of them named by it. Each says little and has no
        // trigger, so a listing of them all is still told whole.
        for n in 1..=3 {
            let mut other: Value = serde_json::from_str(&std::fs::read_to_string(root.join("integrations/jira/pill-plugin.json")).unwrap()).unwrap();
            (other["id"], other["name"]) = (json!(format!("dev.pill.github-helper-{n}")), json!(format!("Helper {n} for GitHub")));
            other["agent_hints"]["recommend_when"] = json!("Use for work on GitHub.");
            other.as_object_mut().unwrap().retain(|key, _| !key.starts_with("triggers"));
            let to = root.join("integrations").join(format!("github-helper-{n}"));
            std::fs::create_dir_all(&to).unwrap();
            std::fs::write(to.join("pill-plugin.json"), other.to_string()).unwrap();
        }
        // SAFETY (edition 2021: safe): set once, before any hub of this
        // process reads its catalog.
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        root
    })
}

struct World {
    scratch: Scratch,
    hub: Hub,
    member: Client,
    owner: String,
    clock: Arc<ManualClock>,
    studio: StandIn,
    studio_id: String,
    calls: u64,
    /// Lines said so far: each is its own.
    said: u64,
}

fn config(data: &Path, offered: bool) -> Config {
    let mut config = Config::at(data);
    config.tick_ms = 50;
    config.features_override = (!offered).then(|| format!("-{OFFERED}"));
    config
}

/// A machine that runs triggers and shares them, but for the features `less`.
async fn studio(hub: &Hub, id: &str, less: &[&str]) -> StandIn {
    let mut features: Vec<&str> = WIRE_FEATURES.iter().copied().chain([CAP_ROUTINE_SCRIPTS, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).collect();
    features.retain(|f| !less.contains(f));
    match StandIn::hello_full(&format!("ws://{}", hub.node_address()), id, "the-key-of-the-studio", None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

impl World {
    async fn open(name: &str) -> World {
        Self::open_as(name, true, &[]).await
    }

    async fn open_as(name: &str, offered: bool, less: &[&str]) -> World {
        plugins();
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let config = config(&data, offered);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config, clock.clone()).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        member.harness("a-harness");
        let studio_id = "nod_01JD0000000000000000000001".to_owned();
        member.done("node.pair", json!({ "id": studio_id, "name": "studio", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
        let studio = studio(&hub, &studio_id, less).await;
        World { scratch, hub, member, owner, clock, studio, studio_id, calls: 0, said: 0 }
    }

    /// Keeps `integration` on the studio, a profile of it signed in and given
    /// to Personal & Home; the profile's id.
    async fn connect(&mut self, integration: &str, slug: &str) -> String {
        self.member.done("integration.connect", json!({ "integration_id": integration, "default_node": self.studio_id }));
        let profile = self.member.created("integration.profile_add", json!({ "integration_id": integration, "name": slug, "slug": slug, "account_label": "an account", "capability_tier": "standard" }));
        signed_in(&self.hub, &profile).await;
        self.give(json!({ "kind": "home" }), integration, Some("standard"));
        profile
    }

    fn give(&mut self, place: Value, integration: &str, tier: Option<&str>) {
        let mut args = json!({ "place": place, "integration_id": integration, "all_profiles": tier.is_some(), "max_capability_tier": tier.unwrap_or("read_only") });
        if tier.is_none() {
            args["profiles"] = json!([]);
        }
        self.member.done("integration.set_access", args);
    }

    fn thread(&mut self, title: &str, more: Value) -> ThreadId {
        let mut args = json!({ "title": title, "harness": "a-harness", "target": format!("node:{}", self.studio_id) });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ThreadId::parse(&self.member.created("thread.create", args)).unwrap()
    }

    /// A thread in a role of `project`'s, as the hub starts one.
    async fn worker(&mut self, project: &str, name: &str) -> ThreadId {
        let role = self.member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": name, "harness": "a-harness" }));
        let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": name, "project": project, "role": role, "harness": "a-harness", "target": format!("node:{}", self.studio_id) })).unwrap();
        create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
        let made = self.hub.record.apply(pill_proto::Envelope::new(format!("make-{name}"), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the thread is made");
        match made.output {
            pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        }
    }

    fn routine(&mut self, name: &str, when: Value) -> String {
        self.member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": name, "when": when, "does": { "kind": "turn", "text": "Look.", "model": "test-model-x", "harness": "a-harness" } }))
    }

    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => Err(why),
        }
    }

    async fn subscribe(&mut self, thread: &ThreadId, args: Value) -> String {
        let made = self.call(thread, "integration_subscribe", args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
        assert_eq!(made["status"], "active", "{made}");
        made["subscription_id"].as_str().unwrap().to_owned()
    }

    async fn live(&mut self, thread: &ThreadId) -> Vec<String> {
        let read = self.call(thread, "integration_subscriptions", json!({})).await.unwrap();
        assert_eq!(read["count"].as_u64().unwrap() as usize, read["subscriptions"].as_array().unwrap().len());
        read["subscriptions"].as_array().unwrap().iter().map(|s| s["subscription_id"].as_str().unwrap().to_owned()).collect()
    }

    /// The next sync the studio is sent that `wanted` picks something of.
    async fn sync<T>(&mut self, what: &str, mut wanted: impl FnMut(&RoutineWatchSync) -> Option<T>) -> T {
        self.studio.until(what, |frame| match frame {
            HubFrame::RoutineWatchSync(sync) => wanted(sync),
            _ => None,
        })
        .await
    }

    async fn one_watch(&mut self, what: &str, mut wanted: impl FnMut(&RoutineWatchSpec) -> bool) -> RoutineWatchSpec {
        self.sync(what, |sync| match sync.watches.as_slice() {
            [one] if wanted(one) => Some(one.clone()),
            _ => None,
        })
        .await
    }

    async fn no_watch(&mut self, what: &str) {
        self.sync(what, |sync| sync.watches.is_empty().then_some(())).await;
    }

    /// The studio says these events of `spec`'s trigger, in one frame.
    async fn say(&mut self, spec: &RoutineWatchSpec, events: &[(&str, Value)]) {
        self.said += 1;
        let run = spec.integration.as_ref().expect("an integration's trigger");
        let payloads = events
            .iter()
            .map(|(id, payload)| {
                let mut payload = payload.clone();
                payload["id"] = json!(id);
                pill_proto::normalize_trigger_event(&run.integration_id, &run.profile_id, &run.trigger_id, None, Some("id"), payload, T0).line_keeping(&run.keep_fields)
            })
            .collect();
        let frame = RoutineWatchEventFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: 1, seq: self.said, at: T0, payloads, dropped: 0 };
        self.studio.send(&NodeFrame::RoutineWatchEvent(frame)).await;
    }

    async fn stands(&mut self, spec: &RoutineWatchSpec, report: RoutineWatchReport) {
        let parked = matches!(report, RoutineWatchReport::Failed { parked: true, .. });
        let frame = RoutineWatchStateFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: 1, report, parked, capacity_limit: false, pid: None, at: T0 };
        self.studio.send(&NodeFrame::RoutineWatchState(frame)).await;
    }

    async fn row(&self, thread: &ThreadId) -> Thread {
        let id = thread.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread")
    }

    /// The messages a thread was told by its subscriptions, in order: those
    /// that wait in its queue (the one its turn took stays there until its
    /// node says so), then those steered into the turn that runs. One steered
    /// and put back in the queue is told once.
    async fn told(&mut self, thread: &ThreadId) -> Vec<String> {
        self.hub.settle().await;
        let steered = self.member.events().into_iter().filter(|e| e["kind"] == "thread.steered" && e["row"]["id"] == thread.as_str()).filter_map(|e| e["detail"]["text"].as_str().map(str::to_owned));
        let mut told: Vec<String> = Vec::new();
        for text in self.row(thread).await.queued.into_iter().map(|message| message.text).chain(steered) {
            if text.starts_with("[Integration ") && !told.contains(&text) {
                told.push(text);
            }
        }
        told
    }

    /// How many events a live subscription has taken, whatever became of its
    /// messages.
    async fn taken(&mut self, thread: &ThreadId) -> u64 {
        let read = self.call(thread, "integration_subscriptions", json!({})).await.unwrap();
        read["subscriptions"][0]["event_count"].as_u64().unwrap_or_else(|| panic!("a live one: {read}"))
    }

    async fn told_of(&mut self, thread: &ThreadId, n: usize) -> Vec<String> {
        let by = Instant::now() + Duration::from_secs(20);
        loop {
            let told = self.told(thread).await;
            if told.len() >= n {
                assert_eq!(told.len(), n, "{told:#?}");
                return told;
            }
            if Instant::now() >= by {
                let row = self.row(thread).await;
                panic!("{n} messages waited for: {told:#?}\nits thread is {:?}, in turn {:?}; its subscriptions: {}", row.state, row.turn, self.call(thread, "integration_subscriptions", json!({})).await.unwrap_or_default());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn never_told_more(&mut self, thread: &ThreadId, n: usize) {
        tokio::time::sleep(Duration::from_millis(600)).await;
        let told = self.told(thread).await;
        assert_eq!(told.len(), n, "{told:#?}");
    }

    fn rows(&mut self, kind: &str) -> Vec<Value> {
        self.member.get("rows", json!({ "kind": kind })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).collect()
    }

    /// The ids of the events routine `id`'s runs were set off by.
    async fn set_off(&mut self, id: &str, n: usize) -> Vec<String> {
        let by = Instant::now() + Duration::from_secs(20);
        loop {
            self.hub.settle().await;
            let ids: Vec<String> = self.rows("run").into_iter().filter(|run| run["routine"] == id).flat_map(|run| run["trigger"]["payloads"].as_array().cloned().unwrap_or_default()).flat_map(|text| text.as_str().unwrap().lines().map(str::to_owned).collect::<Vec<_>>()).map(|line| serde_json::from_str::<Value>(&line).unwrap()["item_id"].as_str().unwrap().to_owned()).collect();
            if ids.len() >= n {
                return ids;
            }
            assert!(Instant::now() < by, "{n} events waited for: {ids:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    fn watch_state(&mut self, routine: &str) -> String {
        let row = self.rows("routine").into_iter().find(|r| r["id"] == routine).expect("the routine");
        row["watch"]["status"]["state"].as_str().unwrap_or_default().to_owned()
    }

    async fn stands_as(&mut self, routine: &str, state: &str) {
        let by = Instant::now() + Duration::from_secs(20);
        while self.watch_state(routine) != state {
            assert!(Instant::now() < by, "{routine} is {}, not {state}", self.watch_state(routine));
            self.hub.settle().await;
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// How a routine's watcher stands, whole, and how often that was said.
    fn standing(&mut self, routine: &str) -> (Value, usize) {
        let row = self.rows("routine").into_iter().find(|r| r["id"] == routine).expect("the routine");
        (row["watch"]["status"].clone(), events_of(&self.member.events(), "routine.watch_changed", routine).len())
    }

    /// The studio is told nothing of what it runs: no watcher starts, stops
    /// or changes, and nothing kept is forgotten.
    async fn untouched(&mut self, what: &str) {
        let until = Instant::now() + Duration::from_millis(500);
        while let Ok(frame) = self.studio.next(until.saturating_duration_since(Instant::now())).await {
            assert!(!matches!(&frame, HubFrame::RoutineWatchSync(_)), "{what}: {frame:?}");
            assert!(!matches!(&frame, HubFrame::Integration(order) if matches!(order.op, IntegrationOp::TriggerStateClear { .. })), "{what}: {frame:?}");
        }
    }
}

/// What a message is of (its second line), and the ids of the events in it.
fn read(message: &str) -> (Value, Vec<String>) {
    let lines: Vec<&str> = message.lines().collect();
    let events: Vec<Value> = serde_json::from_str(lines[4]).unwrap_or_else(|err| panic!("{err}: {message}"));
    (serde_json::from_str(lines[1]).unwrap(), events.iter().map(|e| e["id"].as_str().unwrap().to_owned()).collect())
}

fn by(field: &str, value: &str) -> Value {
    json!({ "clauses": [{ "field": field, "op": "eq", "value": value }] })
}

fn prs(filter: Option<Value>) -> Value {
    let mut when = json!({ "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": "prs.opened", "debounce_ms": 1000 });
    if let Some(filter) = filter {
        when["match_filter"] = filter;
    }
    when
}

fn pr(author: &str) -> Value {
    json!({ "author": { "login": author }, "title": "A change", "state": "open" })
}

// ------------------------------------------------------------ one for all

/// One watcher on the node for two routines and a thread, each with a filter
/// of its own (or none): none is told another's events, and none misses its
/// own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_watcher_serves_routines_and_subscriptions_and_no_filter_costs_another_an_event() {
    let mut w = World::open("isb-shared").await;
    w.connect("github", "work").await;
    let octo = w.routine("Octo's", prs(Some(by("author.login", "octo"))));
    let alone = w.one_watch("the routine's trigger alone", |s| s.routine.as_str() == octo).await;
    let run = alone.integration.clone().unwrap();
    assert!(run.match_filter.is_some() && !run.needs_trigger_shared_feature(), "alone it goes as it always has: {run:?}");
    w.stands(&alone, RoutineWatchReport::Running { node: w.studio_id.parse().unwrap(), started_at: T0 }).await;
    w.stands_as(&octo, "running").await;

    let thread = w.thread("Waits on Ada", json!({}));
    let id = w.subscribe(&thread, json!({ "integration": "github", "trigger": "prs.opened", "filter": by("author.login", "ada"), "debounce_ms": 0 })).await;
    let shared = w.one_watch("the one watcher, shared", |s| s.integration.as_ref().is_some_and(|r| r.shared)).await;
    let run = shared.integration.clone().unwrap();
    assert_eq!(shared.routine.as_str(), octo, "under the id its node already keeps its place for");
    assert_eq!((run.match_filter.clone(), run.adopt.len(), run.require_jid_resolve, run.poll_interval_secs), (None, 0, false, 60));
    assert!(run.keep_fields.contains(&"author.login".to_owned()), "what a filter may read is kept of an event too long to say: {run:?}");
    assert_eq!(run.profile_id, "work");
    w.stands(&shared, RoutineWatchReport::Running { node: w.studio_id.parse().unwrap(), started_at: T0 }).await;

    // Another routine, with no filter: the same watcher, untouched, and its
    // row says it runs.
    let all = w.routine("Everyone's", prs(None));
    w.stands_as(&all, "running").await;
    w.say(&shared, &[("1", pr("octo")), ("2", pr("ada")), ("3", pr("eve"))]).await;
    assert_eq!(w.set_off(&octo, 1).await, ["1"]);
    assert_eq!(w.set_off(&all, 3).await, ["1", "2", "3"]);
    let told = w.told_of(&thread, 1).await;
    let (about, ids) = read(&told[0]);
    assert_eq!((ids, about["subscription_id"].as_str()), (vec!["2".to_owned()], Some(id.as_str())));
    assert!(told[0].starts_with("[Integration event — github · prs.opened]\n"), "{}", told[0]);

    // What its node said last before it was shared is of the same trigger:
    // noted as seen there, it would be said by nobody else.
    w.say(&alone, &[("4", pr("ada"))]).await;
    assert_eq!(read(&w.told_of(&thread, 2).await[1]).1, ["4"]);
    assert_eq!(w.taken(&thread).await, 2, "taken once each, Ada's alone");
    // One too long for a line keeps what the filter reads.
    let long = |author: &str| json!({ "author": { "login": author }, "title": "x".repeat(70_000) });
    w.say(&shared, &[("5", long("eve")), ("6", long("ada"))]).await;
    let told = w.told_of(&thread, 3).await;
    assert_eq!(read(&told[2]).1, ["6"]);
    assert!(told[2].contains("\"payload_cut\":true") && told[2].len() < 20_000);

    // The routine it ran under is gone: it goes on under the other's id, its
    // node handing over what it kept, never told to forget it.
    w.member.done("routine.remove", json!({ "routine": octo }));
    let next = w.one_watch("the watcher under the other routine", |s| s.routine.as_str() == all).await;
    let from = next.integration.as_ref().unwrap().adopt.clone();
    assert_eq!(from.iter().map(|from| (from.routine.as_str(), from.profile_id.as_str())).collect::<Vec<_>>(), [(octo.as_str(), "work")], "what it goes on from");
    w.say(&next, &[("7", pr("ada"))]).await;
    assert_eq!(read(&w.told_of(&thread, 4).await[3]).1, ["7"]);
    assert_eq!(w.taken(&thread).await, 4, "2, 4, 6 and 7: none twice, none missed");
    let until = Instant::now() + Duration::from_millis(500);
    while let Ok(frame) = w.studio.next(until.saturating_duration_since(Instant::now())).await {
        assert!(!matches!(&frame, HubFrame::Integration(order) if order.op == IntegrationOp::TriggerStateClear { routine: octo.clone() }), "forgotten before it was handed over");
    }

    // The subscription ended: the routine left is alone again, from where the
    // shared one was.
    w.call(&thread, "integration_unsubscribe", json!({ "subscription_id": id })).await.unwrap();
    let left = w.one_watch("the last routine alone", |s| s.integration.as_ref().is_some_and(|r| !r.shared)).await;
    assert_eq!(left.routine.as_str(), all);
    assert_eq!(left.integration.unwrap().adopt, from);
}

/// A routine changed in what its node is not told of (how long it gathers,
/// whether it does, its filter) while it shares a trigger: the watcher runs on
/// untouched, and its row says so again. The one beside it is told nothing,
/// and events still reach them both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_changed_beside_another_still_says_its_shared_watcher_runs() {
    let mut w = World::open("isb-changed").await;
    w.connect("github", "work").await;
    let (one, two) = (w.routine("One", prs(None)), w.routine("Two", prs(None)));
    let shared = w.one_watch("the one watcher, for them both", |s| s.integration.as_ref().unwrap().shared).await;
    w.stands(&shared, RoutineWatchReport::Running { node: w.studio_id.parse().unwrap(), started_at: T0 }).await;
    for routine in [&one, &two] {
        w.stands_as(routine, "running").await;
    }
    w.hub.settle().await;
    // What joining it had its node forget is over.
    while w.studio.next(Duration::from_millis(300)).await.is_ok() {}

    let with = |field: &str, value: Value| {
        let mut when = prs(None);
        when[field] = value;
        when
    };
    // The one whose id it runs under, and the other.
    for (changed, beside) in [(&two, &one), (&one, &two)] {
        for (what, when) in [("how long", with("debounce_ms", json!(5_000))), ("whether", with("coalesce", json!(false))), ("its filter", prs(Some(by("author.login", "ada"))))] {
            let (before, other) = (w.standing(changed), w.standing(beside));
            assert_eq!(before.0, json!({ "state": "running", "node": w.studio_id, "started_at": T0 }), "the premise");
            w.member.done("routine.update", json!({ "routine": changed, "when": when }));
            w.stands_as(changed, "running").await;
            w.hub.settle().await;
            assert_eq!(w.standing(changed), (before.0, before.1 + 1), "{what}: as it runs, said once");
            assert_eq!(w.standing(beside), other, "{what}: nothing is said of the other");
        }
    }
    w.untouched("each change").await;

    w.member.done("routine.update", json!({ "routine": two, "when": prs(None) }));
    w.stands_as(&two, "running").await;
    w.say(&shared, &[("1", pr("ada")), ("2", pr("eve"))]).await;
    assert_eq!(w.set_off(&one, 1).await, ["1"], "by the filter it has now");
    assert_eq!(w.set_off(&two, 2).await, ["1", "2"]);
}

/// The same for a shared trigger in trouble: the routine waits again, for what
/// it waited for, though a failure beside a subscription is never its own; and
/// nothing more is said to the subscription.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_routine_changed_while_its_shared_watcher_is_in_trouble_waits_again() {
    let mut w = World::open("isb-changed-waits").await;
    w.connect("github", "work").await;
    let routine = w.routine("One", prs(None));
    w.one_watch("the routine's alone", |s| s.routine.as_str() == routine).await;
    let thread = w.thread("Waits on Ada", json!({}));
    let id = w.subscribe(&thread, json!({ "integration": "github", "trigger": "prs.opened", "filter": by("author.login", "ada"), "debounce_ms": 0 })).await;
    let shared = w.one_watch("shared", |s| s.integration.as_ref().unwrap().shared).await;
    let node: pill_proto::NodeId = w.studio_id.parse().unwrap();
    // The subscription as the hub keeps it, whole.
    let kept = |w: &World| -> String {
        let conn = rusqlite::Connection::open(w.scratch.dir.join("hub/integration_subscriptions.sqlite")).unwrap();
        conn.query_row("SELECT body FROM subscriptions WHERE id = ?1", [&id], |row| row.get(0)).unwrap()
    };
    for (n, report) in [
        RoutineWatchReport::Waiting { node: Some(node.clone()), reason: "no room for it yet".into() },
        RoutineWatchReport::Failed { node: node.clone(), error: "the network is down".into(), parked: false },
    ]
    .into_iter()
    .enumerate()
    {
        let why = if n == 0 { "no room for it yet" } else { "the network is down" };
        w.stands(&shared, report).await;
        let by = Instant::now() + Duration::from_secs(20);
        while w.standing(&routine).0["reason"] != why {
            assert!(Instant::now() < by, "{why}: {}", w.standing(&routine).0);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        w.hub.settle().await;
        let (before, subscription) = (w.standing(&routine), kept(&w));
        assert_eq!(before.0["state"], "waiting", "the premise");
        assert!(subscription.contains(why), "the premise: {subscription}");
        let mut when = prs(None);
        when["debounce_ms"] = json!(5_000 + n);
        w.member.done("routine.update", json!({ "routine": routine, "when": when }));
        w.stands_as(&routine, "waiting").await;
        w.hub.settle().await;
        assert_eq!(w.standing(&routine), (before.0, before.1 + 1), "{why}: said again, once");
        assert_eq!(kept(&w), subscription, "{why}: nothing more is said to the subscription");
    }
    w.untouched("each change").await;
    w.never_told_more(&thread, 0).await;
    assert_eq!(w.live(&thread).await, [id]);
}

/// A machine that cannot share a trigger runs each routine's by itself, as it
/// did, and takes no subscription.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_machine_runs_each_routine_by_itself_and_takes_no_subscription() {
    let mut w = World::open_as("isb-older", true, &[INTEGRATION_TRIGGER_SHARED_FEATURE]).await;
    w.connect("github", "work").await;
    let (a, b) = (w.routine("A", prs(None)), w.routine("B", prs(None)));
    let sync = w.sync("both, apart", |sync| (sync.watches.len() == 2).then(|| sync.clone())).await;
    assert!(sync.watches.iter().all(|s| [&a, &b].iter().any(|id| s.routine.as_str() == *id) && !s.integration.as_ref().unwrap().needs_trigger_shared_feature()));
    let thread = w.thread("Waits", json!({}));
    let refused = w.call(&thread, "integration_subscribe", json!({ "integration": "github", "trigger": "prs.opened" })).await.unwrap_err();
    assert!(refused.contains("before live subscriptions: update it"), "{refused}");
    assert!(w.live(&thread).await.is_empty());
}

// --------------------------------------------------------- what they are for

/// One WhatsApp chat: its messages wake the thread, another chat's never do,
/// and its node is told a filter reads who a message is from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waits_on_one_whatsapp_chat() {
    let mut w = World::open("isb-wacli").await;
    let profile = w.connect("wacli", "me").await;
    let thread = w.thread("Talks to the florist", json!({}));
    // Its manifest names no command a read-only call may run, so no thread
    // given only that listens through one either.
    w.give(json!({ "kind": "home" }), "wacli", Some("read_only"));
    let refused = w.call(&thread, "integration_subscribe", json!({ "integration": "wacli", "trigger": "messages.new" })).await.unwrap_err();
    assert!(refused.contains("read-only") && refused.contains("integration_request_access"), "{refused}");
    w.give(json!({ "kind": "home" }), "wacli", Some("standard"));
    let made = w.call(&thread, "integration_subscribe", json!({ "integration": "wacli", "profile": "ME", "trigger": "messages.new", "filter": by("chat_jid", "15550100@s.whatsapp.net"), "note": "Answer the florist", "debounce_ms": 0 })).await.unwrap();
    for (field, said) in [("integration", json!("wacli")), ("profile", json!("me")), ("trigger", json!("messages.new")), ("debounce_ms", json!(0)), ("max_events", Value::Null), ("expires_at", json!(T0 + 7_200_000)), ("params", json!({}))] {
        assert_eq!(made[field], said, "{field}: {made}");
    }
    let spec = w.one_watch("the chat's watcher", |_| true).await;
    let run = spec.integration.clone().unwrap();
    assert!(run.shared && run.match_filter.is_none() && run.require_jid_resolve, "{run:?}");
    assert!(!spec.routine.as_str().contains(&profile) && run.cursor_epoch.starts_with("shared@"), "never what one long ended had read to: {run:?}");
    let message = |chat: &str, text: &str| json!({ "chat_jid": chat, "text": text });
    w.say(&spec, &[("m1", message("15550199@s.whatsapp.net", "hello")), ("m2", message("15550100@s.whatsapp.net", "the roses are in"))]).await;
    w.say(&spec, &[("m3", message("15550199@s.whatsapp.net", "are you there"))]).await;
    let told = w.told_of(&thread, 1).await;
    assert_eq!(read(&told[0]).1, ["m2"]);
    assert!(told[0].contains("the roses are in") && told[0].contains("Answer the florist") && !told[0].contains("hello"), "{}", told[0]);
    w.never_told_more(&thread, 1).await;
    let read = w.call(&thread, "integration_subscriptions", json!({})).await.unwrap();
    assert_eq!((&read["subscriptions"][0]["event_count"], &read["subscriptions"][0]["last_event_at"]), (&json!(1), &json!(T0)));
}

/// A chat's trigger passes on what its owner sends too. A thread that waits for
/// one reply with the filter `integration_subscribe` shows is told the reply,
/// never its own message, sent first; without it, its own message ends the
/// wait. A reply that does not say whose it is (Telegram marks only the
/// member's own) is told as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_for_one_reply_is_not_ended_by_the_message_it_answers() {
    let mut w = World::open("isb-reply").await;
    w.connect("wacli", "me").await;
    let chat = "15550100@s.whatsapp.net";
    // The very example the tool shows, on a chat.
    let shown = pill_hub::integrations::subscriptions::specs().remove(0).input["properties"]["filter"]["description"].as_str().unwrap().to_owned();
    // A field's description past its cap is cut without a word.
    assert!(shown.ends_with("}`. `op` also: in, contains, prefix."), "whole, its other ops too: {shown}");
    let theirs = |chat: &str| {
        let mut filter: Value = serde_json::from_str(shown.split('`').nth(1).unwrap()).unwrap();
        filter["clauses"][0]["value"] = json!(chat);
        assert_eq!(filter, json!({ "clauses": [{ "field": "chat_jid", "op": "eq", "value": chat }, { "field": "is_from_me", "op": "not_eq", "value": true }] }));
        filter
    };
    let waits = |filter: Value| json!({ "integration": "wacli", "trigger": "messages.new", "filter": filter, "max_events": 1, "debounce_ms": 0 });
    let (thread, unfiltered) = (w.thread("Waits for the courier", json!({})), w.thread("Waits for anything", json!({})));
    let (unmarked, elsewhere) = (w.thread("Waits where a reply is unmarked", json!({})), "15550199@s.whatsapp.net");
    w.subscribe(&thread, waits(theirs(chat))).await;
    w.subscribe(&unfiltered, waits(by("chat_jid", chat))).await;
    w.subscribe(&unmarked, waits(theirs(elsewhere))).await;
    let spec = w.one_watch("the chat's watcher", |_| true).await;
    let message = |mine: bool, text: &str| json!({ "chat_jid": chat, "is_from_me": mine, "text": text });

    w.say(&spec, &[("m1", message(true, "When will it arrive?"))]).await;
    let told = w.told_of(&unfiltered, 1).await;
    let (about, ids) = read(&told[0]);
    assert_eq!((ids, &about["status"]), (vec!["m1".to_owned()], &json!("completed")), "its own message ends it");
    w.never_told_more(&thread, 0).await;
    assert_eq!((w.live(&thread).await.len(), w.taken(&thread).await), (1, 0), "it still waits");

    w.say(&spec, &[("m2", message(false, "In ten minutes"))]).await;
    let told = w.told_of(&thread, 1).await;
    let (about, ids) = read(&told[0]);
    assert_eq!((ids, &about["status"]), (vec!["m2".to_owned()], &json!("completed")));
    assert!(told[0].contains("In ten minutes") && !told[0].contains("When will it arrive?"), "{}", told[0]);
    assert!(w.live(&thread).await.is_empty());
    w.never_told_more(&unfiltered, 1).await;

    // Marked only when it is the member's own.
    w.say(&spec, &[("m3", json!({ "chat_jid": elsewhere, "is_from_me": true, "text": "Are you near?" }))]).await;
    w.never_told_more(&unmarked, 0).await;
    w.say(&spec, &[("m4", json!({ "chat_jid": elsewhere, "text": "At the door" }))]).await;
    let told = w.told_of(&unmarked, 1).await;
    let (about, ids) = read(&told[0]);
    assert_eq!((ids, &about["status"]), (vec!["m4".to_owned()], &json!("completed")));
    assert!(told[0].contains("At the door"), "{}", told[0]);
}

/// Uber's ride is only for something that ends by itself: a thread may wait
/// on it, and a routine still may not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waits_on_a_ride_no_routine_may_poll() {
    let mut w = World::open("isb-uber").await;
    w.connect("uber", "me").await;
    // The least grant there is: its manifest names the ride's status among
    // what a read-only call may run.
    w.give(json!({ "kind": "home" }), "uber", Some("read_only"));
    let refused = w.member.cmd("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Rides", "when": { "kind": "integration_trigger", "integration_id": "uber", "profile_id": "me", "trigger_id": "rides.status_changed" }, "does": { "kind": "turn", "text": "Look." } })).expect_err("never a routine's");
    assert!(refused.to_string().contains("only for a live subscription"), "{refused}");
    let thread = w.thread("Meets the car", json!({}));
    w.subscribe(&thread, json!({ "integration": "uber", "trigger": "rides.status_changed", "filter": by("current.state", "arrived"), "max_events": 1 })).await;
    let spec = w.one_watch("the ride's poll", |_| true).await;
    let run = spec.integration.clone().unwrap();
    assert!(run.diff_fields.contains(&"state".to_owned()) && run.poll_interval_secs == 15, "{run:?}");
    assert!(!run.run.proxied, "its session is under the person's home and its key in their Keychain, which the sandbox denies: {run:?}");
    let change = |state: &str| json!({ "change": "changed", "current": { "state": state }, "changed_fields": ["state"] });
    w.say(&spec, &[("r1", change("en_route"))]).await;
    w.say(&spec, &[("r2", change("arrived"))]).await;
    let told = w.told_of(&thread, 1).await;
    assert_eq!((read(&told[0]).1, read(&told[0]).0["status"].clone()), (vec!["r2".to_owned()], json!("completed")));
    w.no_watch("the poll stops once nobody waits on the ride").await;
}

/// Where the thread that waits is changes nothing of how a trigger runs: one
/// on another machine wakes on the same poll, which runs on the Mac as its
/// own runs do, its words the manifest's alone. What that thread runs itself,
/// words of its own, is held in the Mac's sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_elsewhere_waits_on_an_unconfined_trigger_and_its_own_calls_stay_confined() {
    let mut w = World::open("isb-uber-elsewhere").await;
    w.connect("uber", "me").await;
    let laptop_id = "nod_01JD0000000000000000000002";
    w.member.done("node.pair", json!({ "id": laptop_id, "name": "laptop", "public_key": pill_hub::keys::digest("the-key-of-the-laptop") }));
    let Greeted::Welcomed(_laptop, _) = StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), laptop_id, "the-key-of-the-laptop", None, false, WIRE_FEATURES).await else { panic!("the laptop is not welcomed") };
    let thread = w.thread("Meets the car from afar", json!({ "target": format!("node:{laptop_id}") }));

    w.subscribe(&thread, json!({ "integration": "uber", "trigger": "rides.status_changed" })).await;
    let trigger = w.one_watch("the ride's poll, on the studio", |_| true).await.integration.unwrap().run;
    assert!(!trigger.proxied, "as the studio's own runs do: {trigger:?}");
    assert!(trigger.argv.ends_with(&["rides", "status", "--json"].map(String::from)), "the manifest's words alone: {trigger:?}");

    let asked = json!({ "integration": "uber", "args": ["rides", "status", "--json"] });
    let call = Box::pin(w.hub.tools.call_as_thread(&thread, "call-from-the-laptop", "integration_exec", asked));
    let studio = &mut w.studio;
    let answered = async {
        let order = studio.until("the call, on the studio", |frame| match frame {
            HubFrame::Integration(order) if matches!(order.op, IntegrationOp::Exec { .. }) => Some(order.clone()),
            _ => None,
        })
        .await;
        let ran = IntegrationRunOutput { exit_code: Some(0), stdout: "{}".into(), ..IntegrationRunOutput::default() };
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(ran) })).await;
        order
    };
    let ((_, error), order) = tokio::join!(call, answered);
    assert_eq!(error, None);
    let IntegrationOp::Exec { run, .. } = &order.op else { panic!("{:?}", order.op) };
    assert!(run.proxied, "the same words, called from another machine: {run:?}");
}

/// A machine with no sandbox pill can use holds no call from elsewhere, and
/// refuses it. A trigger that runs outside the sandbox asks for none, so a
/// thread on another machine still wakes on it there, until the owner turns
/// off Other machines and sandboxes: what the switch's caption says in
/// Settings (`othersCannot`). One that runs only held is refused too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_cannot_sandbox_refuses_a_call_from_elsewhere_and_still_runs_an_unconfined_trigger_for_it() {
    let mut w = World::open_as("isb-no-sandbox", true, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).await;
    w.connect("uber", "me").await;
    w.connect("github", "work").await;
    let laptop_id = "nod_01JD0000000000000000000002";
    w.member.done("node.pair", json!({ "id": laptop_id, "name": "laptop", "public_key": pill_hub::keys::digest("the-key-of-the-laptop") }));
    let Greeted::Welcomed(_laptop, _) = StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), laptop_id, "the-key-of-the-laptop", None, false, WIRE_FEATURES).await else { panic!("the laptop is not welcomed") };
    let thread = w.thread("Meets the car from afar", json!({ "target": format!("node:{laptop_id}") }));
    let connection = w.rows("integration_connection").into_iter().find(|c| c["integration_id"] == "uber").expect("its connection");
    assert_ne!(connection["proxy_allowed"], json!(false), "the owner's switch is on, as it is by default: {connection}");

    // Its own call is refused: the studio has no sandbox to hold it in.
    let refused = w.call(&thread, "integration_exec", json!({ "integration": "uber", "args": ["rides", "status", "--json"] })).await.expect_err("nothing holds it");
    assert!(refused.contains("cannot hold a call from another machine"), "{refused}");

    // The trigger's poll goes to the studio all the same, outside a sandbox,
    // and what it finds wakes the thread on the laptop.
    w.subscribe(&thread, json!({ "integration": "uber", "trigger": "rides.status_changed" })).await;
    let spec = w.one_watch("the ride's poll, on the studio", |_| true).await;
    assert!(!spec.integration.as_ref().unwrap().run.proxied, "{spec:?}");
    w.say(&spec, &[("r1", json!({ "change": "changed", "current": { "state": "arrived" }, "changed_fields": ["state"] }))]).await;
    assert_eq!(read(&w.told_of(&thread, 1).await[0]).1, ["r1"]);

    // One that runs only held is refused there, saying why.
    let refused = w.call(&thread, "integration_subscribe", json!({ "integration": "github", "trigger": "prs.opened" })).await.expect_err("nothing holds it");
    assert!(refused.contains("cannot hold an integration's run in its own sandbox"), "{refused}");

    // The owner's switch off ends it: then only threads on the studio may.
    w.member.done("integration.update", json!({ "connection": connection["id"], "proxy_allowed": false }));
    w.no_watch("no other machine may listen").await;
    let told = w.told_of(&thread, 2).await;
    assert!(told[1].starts_with("[Integration subscription ended — uber · rides.status_changed]") && told[1].contains("access_lost"), "{}", told[1]);
    let refused = w.call(&thread, "integration_subscribe", json!({ "integration": "uber", "trigger": "rides.status_changed" })).await.expect_err("turned off");
    assert!(refused.contains("turned off Other machines and sandboxes"), "{refused}");
}

// ------------------------------------------------------- how each one ends

/// Events that come together go as one message; one made for so many events
/// is told no more, and its watcher stops with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_burst_is_one_message_and_one_made_for_so_many_ends_with_the_last() {
    let mut w = World::open("isb-burst").await;
    w.connect("github", "work").await;
    let thread = w.thread("Waits", json!({}));
    let burst = w.subscribe(&thread, json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 700 })).await;
    let spec = w.one_watch("its watcher", |_| true).await;
    for n in 1..=5 {
        w.say(&spec, &[(&n.to_string(), pr("ada"))]).await;
    }
    let told = w.told_of(&thread, 1).await;
    assert_eq!(read(&told[0]).1, ["1", "2", "3", "4", "5"]);
    w.never_told_more(&thread, 1).await;
    w.call(&thread, "integration_unsubscribe", json!({ "subscription_id": burst })).await.unwrap();
    w.no_watch("nobody listens").await;

    let other = w.thread("Waits for two", json!({}));
    w.subscribe(&other, json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 60_000, "max_events": 2 })).await;
    let again = w.one_watch("a watcher of its own", |_| true).await;
    assert_ne!(again.integration.as_ref().unwrap().cursor_epoch, "", "{again:?}");
    w.say(&again, &[("6", pr("ada")), ("7", pr("ada")), ("8", pr("ada"))]).await;
    // The last it waits for goes at once, whatever its debounce.
    let told = w.told_of(&other, 1).await;
    let (about, ids) = read(&told[0]);
    assert_eq!((ids, &about["total_events"], &about["status"]), (vec!["6".to_owned(), "7".to_owned()], &json!(2), &json!("completed")));
    w.no_watch("it is over").await;
    assert!(w.live(&other).await.is_empty());
    w.say(&again, &[("9", pr("ada"))]).await;
    w.never_told_more(&other, 1).await;
}

/// Its time out, its thread archived: ended without a word but what it had
/// gathered. Its access taken back, its profile signed out, its trigger given
/// up on: ended, its thread told why, and nothing after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscription_ends_with_its_time_its_thread_its_access_and_its_trigger() {
    let mut w = World::open("isb-ends").await;
    let profile = w.connect("github", "work").await;
    let ask = json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 60_000 });

    let timed = w.thread("Timed", json!({}));
    let mut short = ask.clone();
    short["ttl_secs"] = json!(60);
    w.subscribe(&timed, short).await;
    let spec = w.one_watch("the timed one's", |_| true).await;
    w.say(&spec, &[("1", pr("ada"))]).await;
    w.never_told_more(&timed, 0).await;
    w.clock.advance(61_000);
    w.no_watch("its time is out").await;
    let told = w.told_of(&timed, 1).await;
    assert_eq!((read(&told[0]).1, read(&told[0]).0["status"].clone()), (vec!["1".to_owned()], json!("expired")), "what gathered is still told");
    assert!(w.live(&timed).await.is_empty());

    let closed = w.thread("Closed", json!({}));
    w.subscribe(&closed, ask.clone()).await;
    let spec = w.one_watch("the closed one's", |_| true).await;
    w.say(&spec, &[("2", pr("ada"))]).await;
    w.hub.settle().await;
    w.member.done("thread.archive", json!({ "thread": closed }));
    w.no_watch("its thread is archived").await;
    w.never_told_more(&closed, 0).await;

    for (what, title) in [("access", "Ungiven"), ("sign-in", "Signed out")] {
        let thread = w.thread(title, json!({}));
        w.subscribe(&thread, ask.clone()).await;
        let spec = w.one_watch(what, |_| true).await;
        w.say(&spec, &[("3", pr("ada"))]).await;
        w.hub.settle().await;
        if what == "access" {
            w.give(json!({ "kind": "home" }), "github", None);
        } else {
            let checked = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), pill_proto::ProfileAuthState::Expired, None));
            w.hub.record.hub("signed-out".to_owned(), checked).await.unwrap();
        }
        w.no_watch(what).await;
        let told = w.told_of(&thread, 1).await;
        assert!(told[0].starts_with("[Integration subscription ended — github · prs.opened]") && told[0].contains("access_lost") && !told[0].contains("\"3\""), "{what}: {}", told[0]);
        // Given still, it is told what the owner puts right; taken back, not.
        let says = |part: &str| told[0].contains(part);
        assert_eq!((says("its sign-in expired"), says("no access request needed"), says("may no longer use that profile of GitHub")), if what == "access" { (false, false, true) } else { (true, true, false) }, "{what}: {}", told[0]);
        assert!(w.live(&thread).await.is_empty());
        w.give(json!({ "kind": "home" }), "github", Some("standard"));
        signed_in_again(&w, &profile, title).await;
    }

    let failed = w.thread("Failed", json!({}));
    w.subscribe(&failed, ask).await;
    let spec = w.one_watch("the failing one's", |_| true).await;
    let node: pill_proto::NodeId = w.studio_id.parse().unwrap();
    w.stands(&spec, RoutineWatchReport::Failed { node: node.clone(), error: "gh: not found".into(), parked: false }).await;
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        let read = w.call(&failed, "integration_subscriptions", json!({})).await.unwrap();
        if read["subscriptions"][0]["waiting"] == "gh: not found" {
            break;
        }
        assert!(Instant::now() < by, "it is tried again, saying why it waits: {read}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    w.stands(&spec, RoutineWatchReport::Failed { node, error: "gave up: gh: not found".into(), parked: true }).await;
    let told = w.told_of(&failed, 1).await;
    assert!(told[0].contains("\"failed\"") && told[0].contains("gave up: gh: not found"), "{}", told[0]);
    w.no_watch("its node gave up").await;
}

async fn signed_in_again(w: &World, profile: &str, once: &str) {
    let checked = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), pill_proto::ProfileAuthState::Ok, None));
    w.hub.record.hub(format!("signed-in-again:{once}"), checked).await.unwrap();
}

/// A hub that stops goes on with its subscriptions, and what one had gathered
/// is told, once, after it starts again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_goes_on_with_its_subscriptions_and_tells_what_gathered() {
    let mut w = World::open("isb-restart").await;
    w.connect("github", "work").await;
    let thread = w.thread("Waits", json!({}));
    let id = w.subscribe(&thread, json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 60_000 })).await;
    let before = w.one_watch("its watcher", |_| true).await;
    w.say(&before, &[("1", pr("ada"))]).await;
    w.never_told_more(&thread, 0).await;
    let World { scratch, hub, member, owner, clock, studio: node, studio_id, calls, said } = w;
    drop((member, node));
    hub.stop().await;
    let hub = Hub::start(config(&scratch.dir.join("hub"), true), clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let node = studio(&hub, &studio_id, &[]).await;
    let mut w = World { scratch, hub, member, owner, clock, studio: node, studio_id, calls, said };
    let after = w.one_watch("the same watcher again", |_| true).await;
    assert_eq!((&after.routine, &after.integration), (&before.routine, &before.integration), "from where its node was");
    assert_eq!(read(&w.told_of(&thread, 1).await[0]).1, ["1"]);
    w.never_told_more(&thread, 1).await;
    assert_eq!(w.live(&thread).await, [id]);
}

// ------------------------------------------------------------- who and how many

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_its_thread_or_its_projects_hive_ends_one_and_a_thread_sees_its_own() {
    let mut w = World::open("isb-who").await;
    w.connect("github", "work").await;
    let (project, _) = w.member.project_with("Work", json!({ "harness": "a-harness" }));
    let (elsewhere, _) = w.member.project_with("Elsewhere", json!({ "harness": "a-harness" }));
    let place = json!({ "kind": "project", "project": project });
    let worker = w.worker(&project, "One").await;
    let peer = w.worker(&project, "Two").await;
    // One the owner starts in a project is a discussion with its Hive.
    let hive = w.thread("Hive", json!({ "project": project }));
    let stranger = w.thread("Stranger", json!({ "project": elsewhere }));
    let ask = json!({ "integration": "github", "trigger": "prs.opened" });
    // Its place holds no grant: refused in the words any use of it is.
    let refused = w.call(&worker, "integration_subscribe", ask.clone()).await.unwrap_err();
    assert!(refused.contains("integration_request_access"), "{refused}");
    w.give(place, "github", Some("standard"));
    let id = w.subscribe(&worker, ask.clone()).await;
    for thread in [&peer, &stranger] {
        let refused = w.call(thread, "integration_unsubscribe", json!({ "subscription_id": id })).await.unwrap_err();
        assert!(refused.contains("no live subscription"), "{refused}");
        assert!(w.live(thread).await.is_empty());
    }
    assert_eq!(w.live(&worker).await, std::slice::from_ref(&id));
    // What another waits on is its Hive's to read, and no peer's.
    let refused = w.call(&peer, "integration_subscriptions", json!({ "all_in_project": true })).await.unwrap_err();
    assert!(refused.contains("only the project's Hive"), "{refused}");
    let seen = w.call(&hive, "integration_subscriptions", json!({ "all_in_project": true })).await.unwrap();
    assert_eq!((seen["count"].as_u64(), seen["subscriptions"][0]["thread"].as_str()), (Some(1), Some(worker.as_str())), "{seen}");
    let seen = w.call(&stranger, "integration_subscriptions", json!({ "all_in_project": true })).await.unwrap();
    assert_eq!(seen["count"], 0, "another project's: {seen}");
    let home = w.thread("Home", json!({}));
    assert!(w.call(&home, "integration_subscriptions", json!({ "all_in_project": true })).await.unwrap_err().contains("in a project"));
    let ended = w.call(&hive, "integration_unsubscribe", json!({ "subscription_id": id })).await.unwrap();
    assert_eq!(ended["status"], "cancelled");
    assert!(w.live(&worker).await.is_empty());
    let mine = w.subscribe(&worker, ask).await;
    assert_eq!(w.call(&worker, "integration_unsubscribe", json!({ "subscription_id": mine })).await.unwrap()["status"], "cancelled");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_holds_sixteen_a_profile_sixty_four_and_what_is_asked_is_held_to_the_manifest() {
    let mut w = World::open("isb-caps").await;
    w.connect("github", "work").await;
    let ask = json!({ "integration": "github", "trigger": "prs.opened" });
    let threads: Vec<ThreadId> = (0..5).map(|n| w.thread(&format!("Thread {n}"), json!({}))).collect();
    for (extra, said) in [
        (json!({ "trigger": "prs.deleted" }), "has no trigger `prs.deleted`"),
        (json!({ "integration": "notion", "trigger": "pages.updated" }), "notion"),
        (json!({ "integration": "no-such" }), "no integration `no-such`"),
        (json!({ "profile": "home" }), "no profile"),
        (json!({ "params": { "host": "x" } }), "takes no parameter `host`"),
        (json!({ "params": { "repo": "octo" } }), "does not match"),
        (json!({ "params": { "repo": ["octo/app"] } }), "is a text"),
        (json!({ "filter": by("url", "x") }), "cannot be filtered on `url`"),
        (json!({ "filter": { "clauses": [] } }), "1 to 16 clauses"),
        (json!({ "ttl_secs": 59 }), "`ttl_secs` is 60 to 86400"),
        (json!({ "ttl_secs": 86_401 }), "`ttl_secs`"),
        (json!({ "debounce_ms": 60_001 }), "`debounce_ms` is 0 to 60000"),
        (json!({ "max_events": 0 }), "`max_events` is 1 to 10000"),
        (json!({ "note": "n".repeat(281) }), "280 characters"),
        (json!({ "every": 5 }), "every"),
    ] {
        let mut args = ask.clone();
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let refused = w.call(&threads[0], "integration_subscribe", args).await.unwrap_err();
        assert!(refused.to_lowercase().contains(&said.to_lowercase()), "{extra}: {refused}");
    }
    assert!(w.live(&threads[0]).await.is_empty(), "nothing refused is kept");
    for thread in &threads[..4] {
        for _ in 0..16 {
            w.subscribe(thread, ask.clone()).await;
        }
    }
    let refused = w.call(&threads[0], "integration_subscribe", ask.clone()).await.unwrap_err();
    assert!(refused.contains("holds 16 subscriptions"), "{refused}");
    let refused = w.call(&threads[4], "integration_subscribe", ask.clone()).await.unwrap_err();
    assert!(refused.contains("64 live subscriptions"), "{refused}");
    // All of them, one watcher.
    let one = w.one_watch("one watcher for all", |_| true).await;
    let first = w.live(&threads[0]).await.remove(0);
    w.call(&threads[0], "integration_unsubscribe", json!({ "subscription_id": first })).await.unwrap();
    w.subscribe(&threads[4], ask).await;
    let until = Instant::now() + Duration::from_millis(400);
    while let Ok(frame) = w.studio.next(until.saturating_duration_since(Instant::now())).await {
        assert!(!matches!(&frame, HubFrame::RoutineWatchSync(sync) if sync.watches != [one.clone()]), "who listens changes nothing on its node: {frame:?}");
    }
}

// ----------------------------------------- what is one's own, and no other's

/// `S2-P2-1`: a subscription asks more of WhatsApp's watcher than the routine
/// beside it did, and it fails for that. The subscription ends, saying why;
/// the routine is held to none of it, and goes on by itself as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_subscriptions_failure_never_turns_off_the_routine_beside_it() {
    let mut w = World::open("isb-beside").await;
    w.connect("wacli", "me").await;
    let routine = w.routine("Every message", json!({ "kind": "integration_trigger", "integration_id": "wacli", "profile_id": "me", "trigger_id": "messages.new" }));
    let alone = w.one_watch("the routine's", |_| true).await;
    assert!(!alone.integration.as_ref().unwrap().needs_trigger_shared_feature());
    let thread = w.thread("Talks to the florist", json!({}));
    w.subscribe(&thread, json!({ "integration": "wacli", "trigger": "messages.new", "filter": by("chat_jid", "15550100@s.whatsapp.net") })).await;
    let shared = w.one_watch("shared", |s| s.integration.as_ref().unwrap().shared).await;
    assert!(shared.integration.as_ref().unwrap().require_jid_resolve);
    let node: pill_proto::NodeId = w.studio_id.parse().unwrap();
    let failed = |parked: bool| RoutineWatchReport::Failed { node: node.clone(), error: "contacts resolve: store is locked".into(), parked };
    // More than a routine's own watcher may crash.
    for _ in 0..6 {
        w.stands(&shared, failed(false)).await;
    }
    w.stands_as(&routine, "waiting").await;
    w.stands(&shared, failed(true)).await;
    let told = w.told_of(&thread, 1).await;
    assert!(told[0].contains("\"failed\"") && told[0].contains("store is locked"), "{}", told[0]);
    let own = w.one_watch("the routine's again", |s| !s.integration.as_ref().unwrap().shared).await;
    assert_eq!((own.routine.as_str(), own.integration.as_ref().unwrap().require_jid_resolve), (routine.as_str(), false));
    let state = |w: &mut World| w.rows("routine").into_iter().find(|r| r["id"] == routine.as_str()).unwrap()["state"].clone();
    assert_eq!(state(&mut w), "on");
    w.stands(&own, RoutineWatchReport::Running { node: node.clone(), started_at: T0 }).await;
    w.stands_as(&routine, "running").await;
    // By itself, a failure is its own.
    w.stands(&own, failed(true)).await;
    w.stands_as(&routine, "crashed").await;
    assert_eq!(state(&mut w), "off");
}

/// `S2-P2-3`: one that can no longer be read is ended, its thread told; every
/// other, and every routine, runs on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_cannot_be_read_ends_alone_and_every_routine_still_runs() {
    let mut w = World::open("isb-unread").await;
    w.connect("github", "work").await;
    let (good, bad) = (w.thread("Good", json!({})), w.thread("Bad", json!({})));
    let kept = w.subscribe(&good, json!({ "integration": "github", "trigger": "prs.opened" })).await;
    let lost = w.subscribe(&bad, json!({ "integration": "github", "trigger": "prs.merged" })).await;
    w.sync("both", |sync| (sync.watches.len() == 2).then_some(())).await;
    rusqlite::Connection::open(w.scratch.dir.join("hub/integration_subscriptions.sqlite")).unwrap().execute("UPDATE subscriptions SET body = '{\"from\": \"a later version\"}' WHERE id = ?1", [&lost]).unwrap();
    let routine = w.routine("New issues", json!({ "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": "issues.created" }));
    let ran = w
        .sync("the routine, and the one that can be read", |sync| {
            let ran: Vec<String> = sync.watches.iter().map(|s| s.integration.as_ref().unwrap().trigger_id.clone()).collect();
            (sync.watches.iter().any(|s| s.routine.as_str() == routine)).then_some(ran)
        })
        .await;
    assert_eq!((ran.len(), ran.contains(&"prs.opened".to_owned()), ran.contains(&"prs.merged".to_owned())), (2, true, false), "{ran:?}");
    let told = w.told_of(&bad, 1).await;
    assert!(told[0].contains(&lost) && told[0].contains("subscribe again"), "{}", told[0]);
    assert_eq!(w.live(&good).await, [kept]);
}

/// `S2-P2-4`: a project's pause holds what its threads wait on, resuming takes
/// it up where it was, and archiving it is the end of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_projects_pause_holds_its_subscriptions_and_archiving_it_ends_them() {
    let mut w = World::open("isb-pause").await;
    w.connect("github", "work").await;
    let (project, _) = w.member.project_with("Work", json!({ "harness": "a-harness" }));
    w.give(json!({ "kind": "project", "project": project }), "github", Some("standard"));
    let worker = w.worker(&project, "One").await;
    let ask = json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 0 });
    let id = w.subscribe(&worker, ask.clone()).await;
    // Whether it listens, and what it waits for, as the hub keeps it.
    let kept = |w: &World| {
        let conn = rusqlite::Connection::open(w.scratch.dir.join("hub/integration_subscriptions.sqlite")).unwrap();
        let (active, body): (bool, String) = conn.query_row("SELECT active, body FROM subscriptions WHERE id = ?1", [&id], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
        (active, serde_json::from_str::<Value>(&body).unwrap()["waiting"].as_str().map(str::to_owned))
    };
    let before = w.one_watch("its watcher", |_| true).await;
    for (hold, go_on) in [("project.pause", "project.resume"), ("project.stop", "project.start")] {
        w.member.done(hold, json!({ "project": project, "reason": "Holiday" }));
        w.no_watch(hold).await;
        w.hub.settle().await;
        let (active, waiting) = kept(&w);
        assert_eq!((active, waiting.as_deref()), (true, Some("its project is paused")), "{hold}");
        // Held with its project, the thread itself calls nothing.
        w.call(&worker, "integration_subscribe", ask.clone()).await.unwrap_err();
        w.member.done(go_on, json!({ "project": project }));
        let after = w.one_watch(go_on, |_| true).await;
        assert_eq!((&after.routine, &after.integration), (&before.routine, &before.integration), "{go_on}: from where its node was");
    }
    w.member.done("project.archive", json!({ "project": project }));
    w.no_watch("its project is archived").await;
    w.hub.settle().await;
    assert!(!kept(&w).0);
}

/// One whose time runs out while its project is paused has nothing told of
/// what it gathered, and says so, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_that_runs_out_in_a_paused_project_says_so() {
    let mut w = World::open("isb-pause-out").await;
    w.connect("github", "work").await;
    let (project, _) = w.member.project_with("Work", json!({ "harness": "a-harness" }));
    w.give(json!({ "kind": "project", "project": project }), "github", Some("standard"));
    let worker = w.worker(&project, "One").await;
    w.subscribe(&worker, json!({ "integration": "github", "trigger": "prs.opened", "debounce_ms": 60_000, "ttl_secs": 60 })).await;
    let spec = w.one_watch("its watcher", |_| true).await;
    w.say(&spec, &[("1", pr("ada"))]).await;
    let by = Instant::now() + Duration::from_secs(20);
    while w.taken(&worker).await == 0 {
        assert!(Instant::now() < by, "the event is taken");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    w.member.done("project.pause", json!({ "project": project, "reason": "Holiday" }));
    w.no_watch("its project is paused").await;
    w.clock.advance(61_000);
    let told = w.told_of(&worker, 1).await;
    assert!(told[0].starts_with("[Integration subscription ended — github · prs.opened]") && told[0].contains("\"expired\"") && told[0].contains("its project is paused"), "{}", told[0]);
}

/// `R2-P2-1`: two routines on one trigger, the newer one's id kept since the
/// older was off for a while. Signed out and in again, it goes on under that
/// id, whose cursor its node has.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn routines_that_share_a_trigger_go_on_from_where_they_were_once_signed_in_again() {
    let mut w = World::open("isb-two").await;
    let profile = w.connect("github", "work").await;
    let mut both = [w.routine("One", prs(None)), w.routine("Two", prs(None))];
    both.sort();
    let [older, newer] = both;
    w.one_watch("under the older one's id", |s| s.routine.as_str() == older && s.integration.as_ref().unwrap().shared).await;
    w.member.done("routine.turn_off", json!({ "routine": older }));
    w.one_watch("under the newer one's", |s| s.routine.as_str() == newer).await;
    w.member.done("routine.turn_on", json!({ "routine": older }));
    let shared = w.one_watch("the same, for them both", |s| s.routine.as_str() == newer && s.integration.as_ref().unwrap().shared).await;
    w.stands(&shared, RoutineWatchReport::Running { node: w.studio_id.parse().unwrap(), started_at: T0 }).await;
    w.stands_as(&older, "running").await;
    let out = pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(profile.parse().unwrap(), pill_proto::ProfileAuthState::Expired, None));
    w.hub.record.hub("signed-out".to_owned(), out).await.unwrap();
    w.no_watch("signed out").await;
    signed_in_again(&w, &profile, "both").await;
    let back = w.one_watch("both again", |_| true).await;
    let run = back.integration.unwrap();
    assert_eq!((back.routine.as_str(), run.shared, run.cursor_epoch), (newer.as_str(), true, shared.integration.unwrap().cursor_epoch));
}

/// `S3-P2-4`: an integration that comes to bound what is kept of its data has
/// no live subscription from then on, whoever's access stands.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_integration_that_gains_a_limit_on_what_is_kept_loses_its_subscriptions() {
    use pill_hub::integrations::subscriptions::{standing, Standing};
    let mut w = World::open("isb-retention").await;
    let profile = w.connect("github", "work").await;
    let thread = w.thread("Waits", json!({}));
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/google-workspace/pill-plugin.json");
    let bounded = pill_plugin::integration::IntegrationManifest::from_json(&std::fs::read_to_string(bundled).unwrap()).unwrap().retention;
    assert!(bounded.is_some());
    let mut entry = pill_hub::integrations::catalog().get("github").expect("github").clone();
    for retention in [None, bounded] {
        let limits = retention.is_some();
        entry.manifest.retention = retention;
        let (entry, thread, profile) = (entry.clone(), thread.clone(), profile.clone());
        let stands = w.hub.record.read(move |store| standing(store, Some(&entry), &thread, "github", Some(&profile), T0)).await.unwrap();
        match (limits, stands) {
            (false, Standing::Given(_)) => {}
            (true, Standing::Lost(why)) => assert!(why.contains("bounds how long Pill keeps its data"), "{why}"),
            other => panic!("{other:?}"),
        }
    }
}

// --------------------------------------------------------------- the catalog

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_catalog_says_each_integrations_triggers() {
    let mut w = World::open("isb-catalog").await;
    let thread = w.thread("Looks", json!({}));
    let read = |listed: &Value, id: &str| listed["integrations"].as_array().unwrap().iter().find(|one| one["id"] == id).unwrap_or_else(|| panic!("{id}: {listed}")).clone();
    for id in ["uber", "wacli", "github"] {
        let manifest: Value = serde_json::from_str(&std::fs::read_to_string(plugins().join("integrations").join(id).join("pill-plugin.json")).unwrap()).unwrap();
        let listed = w.call(&thread, "integration_catalog", json!({ "query": id })).await.unwrap();
        let triggers = read(&listed, id)["triggers"].as_array().unwrap().clone();
        let declared = manifest["triggers"].as_array().unwrap();
        assert_eq!(triggers.len(), declared.len(), "{id}");
        for (said, declared) in triggers.iter().zip(declared) {
            for field in ["id", "name", "kind", "description", "poll_interval_secs"] {
                assert_eq!(said[field], declared[field], "{id}: {field}");
            }
            assert_eq!(said["filter_fields"], declared["filter_fields"], "{id}");
            assert_eq!(said["subscription_only"], declared.get("subscription_only").cloned().unwrap_or(json!(false)), "{id}");
            let names = |params: &Value| params.as_object().map(|p| p.keys().cloned().collect::<Vec<_>>()).unwrap_or_default();
            assert_eq!(names(&said["params"]), names(&declared["params"]), "{id}");
            assert!(said.get("command_args").is_none() && said.get("event_schema").is_none(), "what runs is no caller's business: {said}");
        }
    }
    // Named whole among more than a few its words match: its own in full, as
    // it is what was asked for.
    let several = w.call(&thread, "integration_catalog", json!({ "query": "GitHub" })).await.unwrap();
    assert!(several["total"].as_u64().unwrap() > 3, "{several}");
    let triggers = read(&several, "github")["triggers"].as_array().unwrap().clone();
    assert!(!triggers.is_empty() && triggers.iter().all(|one| one["filter_fields"].is_array() && one["params"].is_object()), "{triggers:?}");
    // A broad listing names them, and says no more of each.
    let listed = w.call(&thread, "integration_catalog", json!({})).await.unwrap();
    assert_eq!(read(&listed, "uber")["triggers"], json!([{ "id": "rides.status_changed", "name": "Ride status changed" }]));
    assert_eq!(read(&listed, "notion")["triggers"], json!([{ "id": "page.changed", "name": "A page edited" }]), "an MCP poll's too");
    assert!(read(&listed, "agent-browser").get("triggers").is_none(), "none there: {listed}");
}

/// A hub that does not offer them lists none of their tools, refuses a call
/// of one, says no trigger in its catalog, and shares no routine's watcher.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_does_not_offer_them_says_nothing_of_them_and_runs_routines_as_before() {
    let mut w = World::open_as("isb-off", false, &[]).await;
    w.connect("github", "work").await;
    assert!(!w.hub.way.offers_feature(OFFERED));
    let thread = w.thread("Looks", json!({}));
    for (tool, args) in [("integration_subscribe", json!({ "integration": "github", "trigger": "prs.opened" })), ("integration_unsubscribe", json!({ "subscription_id": "isb_x" })), ("integration_subscriptions", json!({}))] {
        let refused = w.call(&thread, tool, args).await.unwrap_err();
        assert!(refused.contains("not enabled on this hub"), "{tool}: {refused}");
    }
    let found = w.call(&thread, "tool_find", json!({ "query": "subscribe to an integration's events", "family": "integration" })).await.unwrap().to_string();
    assert!(!found.contains("integration_subscribe") && !found.contains("integration_subscriptions"), "{found}");
    let listed = w.call(&thread, "integration_catalog", json!({ "query": "github" })).await.unwrap();
    assert!(!listed.to_string().contains("\"triggers\""), "{listed}");
    w.routine("A", prs(None));
    w.routine("B", prs(None));
    w.sync("each by itself", |sync| (sync.watches.len() == 2 && sync.watches.iter().all(|s| !s.integration.as_ref().unwrap().needs_trigger_shared_feature())).then_some(())).await;

    let mut on = World::open("isb-on").await;
    let thread = on.thread("Looks", json!({}));
    let found = on.call(&thread, "tool_find", json!({ "query": "subscribe to an integration's events", "family": "integration" })).await.unwrap().to_string();
    assert!(found.contains("integration_subscribe"), "{found}");
}
