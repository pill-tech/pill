//! Routines set off by an integration's trigger, and gates that call an
//! integration before their filter script (Integrations Wave C), end to end
//! through a real hub and stand-in nodes.
//!
//! - A trigger runs on the node that keeps its profile, as the catalog's
//!   manifest plans it (held in that node's sandbox, its secrets by name
//!   alone), never a webhook; its events set the routine off under the
//!   trigger's own name, and the agent they wake runs wherever the routine
//!   says. It stops once its place loses the profile, starts its cursor
//!   afresh on a reset, and its node forgets its state once it is removed.
//! - What a manifest refuses (a trigger it does not have, a stream slowed
//!   by an interval, an MCP server's command, a filter script where it takes
//!   none) is refused before the record reads it.
//! - A gate's integration call runs on the node that keeps the profile;
//!   nothing it found skips the run with no script run and no agent woken,
//!   what it found goes to the filter script (on another node too, where
//!   the integration may be reached from there), and only what the filter
//!   prints wakes the agent. A failed call fails the run loudly.
//!
//! Every name, address and secret here is synthetic.
//!
//! Run with `cargo test -p pill-hub --test integration_triggers`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationOrder, IntegrationResult, IntegrationRunOutput, TriggerOrder, INTEGRATION_CUSTOM_PLUGINS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE,
    INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE,
};
use pill_proto::wire::{
    HubFrame, NodeFrame, RoutineScriptResultFrame, RoutineScriptRun, RoutineScriptStage, RoutineWatchEventFrame, RoutineWatchSpec, RoutineWatchStateFrame, RoutineWatchSync, CAP_ROUTINE_SCRIPTS,
    INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_TRIGGER_V2_FEATURE,
};
use pill_proto::{RoutineWatchReport, TriggerRunKind};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const NOT_GIVEN: &str = "this routine's place is not given that integration's profile";

/// The plugins every hub in this file reads (one catalog a process):
/// GitHub opted in for other machines, its `issues.created` handing its
/// events on whole; iMessage (a stream); Notion (a remote MCP server); and
/// `ledger`, GitHub's copy with one trigger of its own: a poll of a
/// newest-first list envelope, which no built-in ships today (Stripe's went
/// with its CLI).
fn plugins() -> &'static PathBuf {
    static PLUGINS: OnceLock<PathBuf> = OnceLock::new();
    PLUGINS.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("pill-wavec-plugins-{}", std::process::id()));
        // Each path whole and literal: the merge train's drift guard reads
        // them here, for RUNTIME_READS (pill-merge-train.mjs).
        for (id, from) in [
            ("github", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json")),
            ("imessage", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/imessage/pill-plugin.json")),
            ("notion", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/notion/pill-plugin.json")),
            ("ledger", Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/integrations/github/pill-plugin.json")),
        ] {
            let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from).unwrap()).unwrap();
            if id == "github" {
                manifest["runtime"]["proxy_allowed"] = json!(true);
                for trigger in manifest["triggers"].as_array_mut().unwrap() {
                    if trigger["id"] == "issues.created" {
                        trigger["filter_script_supported"] = json!(false);
                    }
                }
            }
            if id == "ledger" {
                manifest["id"] = json!("dev.pill.ledger");
                manifest["name"] = json!("Ledger");
                // GitHub's view adapters poll by its own triggers.
                manifest.as_object_mut().unwrap().remove("provides");
                manifest.as_object_mut().unwrap().remove("adapters");
                manifest["triggers"] = json!([{
                    "kind": "poll",
                    "id": "payments.succeeded",
                    "name": "Payment succeeded",
                    "description": "Events newer than the last one seen.",
                    "command_args": ["events", "list", "--type", "payment_intent.succeeded", "--ending-before", "{cursor}", "--limit", "100"],
                    "poll_interval_secs": 60,
                    "cursor_field": "id",
                    "dedupe_key": "id",
                    "items_path": "data",
                    "order": "newest_first",
                    "event_schema": { "type": "object", "properties": { "id": { "type": "string" } } }
                }, {
                    "kind": "poll",
                    "id": "payout.changed",
                    "name": "Payout changed",
                    "command_args": ["payouts", "get", "{param:payout}", "--json"],
                    "poll_interval_secs": 15,
                    "items_path": "result",
                    "diff_fields": ["status"],
                    "filter_fields": ["current.status"],
                    "params": { "payout": { "type": "string", "description": "The payout.", "required": true, "pattern": "po_[0-9]+" } }
                }, {
                    "kind": "poll",
                    "id": "balance.changed",
                    "name": "Balance changed",
                    "command_args": ["balance", "--json"],
                    "poll_interval_secs": 15,
                    "diff_fields": ["available"],
                    "subscription_only": true
                }]);
            }
            let to = root.join("integrations").join(id);
            std::fs::create_dir_all(&to).unwrap();
            std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
        }
        // SAFETY (edition 2021: safe): set once, before any hub of this
        // process reads its catalog.
        std::env::set_var("PILL_HUB_PLUGINS", &root);
        root
    })
}

struct Started {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    clock: Arc<ManualClock>,
}

async fn start(name: &str) -> Started {
    plugins();
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    Started { _scratch: scratch, hub, member, clock }
}

fn pair(started: &mut Started, n: u8, name: &str) -> (String, String) {
    let id = format!("nod_01JD00000000000000000000{n:02}");
    let key = format!("the-key-of-node-{n}");
    started.member.done("node.pair", json!({ "id": id, "name": name, "public_key": pill_hub::keys::digest(&key) }));
    (id, key)
}

/// A node that runs routines' programs, integrations and their triggers,
/// held in its own sandbox, its network included.
async fn host_node(started: &Started, id: &str, key: &str) -> StandIn {
    host_node_saying(started, id, key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).await
}

/// [`host_node`], saying `confines` of what it holds a call in.
async fn host_node_saying(started: &Started, id: &str, key: &str, confines: &[&str]) -> StandIn {
    let address = format!("ws://{}", started.hub.node_address());
    let mut features = vec!["durable_steer", CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE];
    features.extend_from_slice(confines);
    match StandIn::hello_full(&address, id, key, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// GitHub kept on `studio`, its `work` profile signed in (it starts
/// unchecked: as a check that passed would) and given to Personal & Home;
/// the profile's id.
async fn github_on(s: &mut Started, studio: &str) -> String {
    s.member.done("integration.connect", json!({ "integration_id": "github", "default_node": studio }));
    let work = s.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&s.hub, &work).await;
    give(s, Some("standard"));
    work
}

fn give(s: &mut Started, tier: Option<&str>) {
    let args = match tier {
        Some(tier) => json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": tier }),
        None => json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": false, "max_capability_tier": "read_only", "profiles": [] }),
    };
    s.member.done("integration.set_access", args);
}

fn trigger(trigger_id: &str) -> Value {
    json!({ "kind": "integration_trigger", "integration_id": "github", "profile_id": "work", "trigger_id": trigger_id, "debounce_ms": 1000 })
}

fn names(sync: &RoutineWatchSync, routine: &str) -> bool {
    sync.watches.iter().any(|w| w.routine.as_str() == routine)
}

async fn sync_where(node: &mut StandIn, what: &str, mut wanted: impl FnMut(&RoutineWatchSync) -> bool) -> RoutineWatchSync {
    node.until(what, |frame| match frame {
        HubFrame::RoutineWatchSync(sync) if wanted(sync) => Some(sync.clone()),
        _ => None,
    })
    .await
}

fn spec_in(sync: &RoutineWatchSync, routine: &str) -> RoutineWatchSpec {
    sync.watches.iter().find(|w| w.routine.as_str() == routine).cloned().expect("the routine's watcher")
}

async fn order(node: &mut StandIn) -> IntegrationOrder {
    node.until("an integration order", |frame| match frame {
        HubFrame::Integration(order) => Some(order.clone()),
        _ => None,
    })
    .await
}

async fn ran(node: &mut StandIn, order: &IntegrationOrder, exit_code: i32, stdout: &str, stderr: &str) {
    let out = IntegrationRunOutput { exit_code: Some(exit_code), stdout: stdout.into(), stdout_base64: None, stdout_spool: None, stdout_spool_error: None, stderr: stderr.into(), truncated: false, duration_ms: 30, live_view_url: None };
    node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id.clone(), result: IntegrationResult::Ran(out) })).await;
}

async fn script_run(node: &mut StandIn, routine: &str) -> RoutineScriptRun {
    node.until("a gate to run", |frame| match frame {
        HubFrame::RoutineScriptRun(run) if run.routine.as_str() == routine => Some(run.clone()),
        _ => None,
    })
    .await
}

fn gate_result(run: &RoutineScriptRun, stdout: &str) -> RoutineScriptResultFrame {
    let RoutineScriptStage::Gate { mode } = run.stage else { panic!("a gate") };
    RoutineScriptResultFrame {
        run: run.run.clone(),
        routine: run.routine.clone(),
        stage: run.stage,
        duration_ms: 40,
        exit_code: Some(0),
        timed_out: false,
        cancelled: false,
        stdout: stdout.into(),
        stderr: String::new(),
        gate: Some(pill_proto::evaluate_gate_result(mode, Some(0), false, stdout, "")),
        error: None,
    }
}

async fn nothing_like(node: &mut StandIn, what: &str, quiet: Duration, refused: impl Fn(&HubFrame) -> bool) {
    let until = Instant::now() + quiet;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(frame) => assert!(!refused(&frame), "{what}: {frame:?}"),
            Err(_) => return,
        }
    }
}

fn rows(member: &mut Client, kind: &str) -> Vec<Value> {
    member.get("rows", json!({ "kind": kind })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).collect()
}

fn routine(member: &mut Client, id: &str) -> Value {
    rows(member, "routine").into_iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("routine {id}"))
}

fn runs(member: &mut Client, id: &str) -> Vec<Value> {
    let mut all: Vec<Value> = rows(member, "run").into_iter().filter(|r| r["routine"] == id).collect();
    all.sort_by_key(|r| (r["started"].as_i64().unwrap_or_default(), r["id"].as_str().unwrap_or_default().to_owned()));
    all
}

async fn eventually<T>(hub: &Hub, what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let by = Instant::now() + Duration::from_secs(20);
    loop {
        hub.settle().await;
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < by, "{what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn inline(content: &str) -> Value {
    json!({ "kind": "inline", "interpreter": "python3", "content": content })
}

// ---------------------------------------------------------------- triggers

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trigger_runs_where_its_profile_is_kept_and_its_events_set_the_routine_off() {
    let mut s = start("wavec-trigger").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "New PRs",
            "when": trigger("prs.opened"),
            "does": { "kind": "turn", "text": "Review the new pull requests.", "model": "test-model-x", "harness": "a-harness" },
        }),
    );
    let sync = sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    let spec = spec_in(&sync, &id);
    let run = spec.integration.clone().expect("an integration trigger, not a script");
    assert!(spec.script.validate().is_err(), "the placeholder no node runs");
    assert_eq!((run.kind, run.trigger_id.as_str(), run.integration_id.as_str(), run.profile_id.as_str()), (TriggerRunKind::Poll, "prs.opened", "github", "work"));
    assert_eq!(run.poll_interval_secs, 60, "the manifest's");
    assert!(run.run.proxied, "held in the host's own sandbox");
    assert_eq!(run.run.allowed_hosts, ["github.com", "api.github.com", "uploads.github.com", "codeload.github.com", "*.githubusercontent.com", "*.blob.core.windows.net"].map(String::from).to_vec(), "its manifest's network alone");
    assert_eq!((run.run.program.as_str(), run.run.profile.as_str()), ("gh", "work"));
    assert!(run.run.argv.iter().any(|a| a.contains("{cursor}")), "filled on the node: {:?}", run.run.argv);
    assert_eq!((run.items_path.as_deref(), run.order), (None, TriggerOrder::OldestFirst), "a plain array or JSON lines, oldest first");
    let said = serde_json::to_value(&run).unwrap();
    assert!(said.get("items_path").is_none() && said.get("order").is_none(), "an older node reads it as before: {said}");
    assert_eq!(spec.debounce_ms, 1000);
    assert!(spec.env.is_empty(), "no secret's value travels: the profile's are the node's own");

    // A reset: the node is told to start its cursor afresh.
    s.member.done("routine.reset_position", json!({ "routine": id }));
    let sync = sync_where(&mut studio, "a reset trigger", |sync| sync.watches.iter().any(|w| w.integration.as_ref().is_some_and(|r| r.cursor_epoch.starts_with("reset@")))).await;
    let reset = spec_in(&sync, &id);
    assert_ne!(reset.fingerprint, spec.fingerprint, "a new start");
    let spec = reset;

    // An event: the routine goes, under the trigger's own name.
    let line = r#"{"integration_id":"github","profile_id":"work","event_type":"prs.opened","item_id":"https://github.com/o/r/pull/7","cursor":"2026-12-15T09:00:00Z","timestamp":1,"payload":{"number":7}}"#;
    let state = RoutineWatchStateFrame {
        routine: id.parse().unwrap(),
        fingerprint: spec.fingerprint.clone(),
        instance: 1,
        report: RoutineWatchReport::Running { node: studio_id.parse().unwrap(), started_at: T0 },
        parked: false,
        capacity_limit: false,
        pid: None,
        at: T0,
    };
    studio.send(&NodeFrame::RoutineWatchState(state)).await;
    let event = RoutineWatchEventFrame { routine: id.parse().unwrap(), fingerprint: spec.fingerprint.clone(), instance: 1, seq: 1, at: T0, payloads: vec![line.into()], dropped: 0 };
    studio.send(&NodeFrame::RoutineWatchEvent(event)).await;
    let went = eventually(&s.hub, "a run set off by the event", || runs(&mut s.member, &id).into_iter().next()).await;
    assert_eq!(went["trigger"]["event"], "prs.opened", "{went}");
    assert!(went["trigger"]["payloads"][0].as_str().unwrap().contains("pull/7"), "{went}");
    assert_eq!(routine(&mut s.member, &id)["watch"]["status"]["state"], "running");

    // Its place loses GitHub: the node stops it, and it waits, saying why;
    // the node's own word that it stopped never hides the reason.
    give(&mut s, None);
    sync_where(&mut studio, "the trigger stopped", |sync| !names(sync, &id)).await;
    let stopped = RoutineWatchStateFrame {
        routine: id.parse().unwrap(),
        fingerprint: spec.fingerprint.clone(),
        instance: 1,
        report: RoutineWatchReport::Stopped { reason: None },
        parked: false,
        capacity_limit: false,
        pid: None,
        at: T0,
    };
    studio.send(&NodeFrame::RoutineWatchState(stopped)).await;
    let why = eventually(&s.hub, "it waits, saying why", || {
        let row = routine(&mut s.member, &id);
        (row["watch"]["status"]["state"] == "waiting").then(|| row["watch"]["status"]["reason"].as_str().unwrap_or_default().to_owned())
    })
    .await;
    assert!(why.contains(NOT_GIVEN), "{why}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    s.hub.settle().await;
    let row = routine(&mut s.member, &id);
    assert_eq!(row["watch"]["status"]["state"], "waiting", "the node's stop never overwrites why: {row}");
}

/// A plugin of the owner's own updated in place: a routine set off its
/// trigger runs the new manifest's words at once, and waits, saying why,
/// once the trigger is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_updated_plugins_trigger_runs_as_its_new_manifest_says_or_waits() {
    const ID: &str = "com.example.weatherdesk";
    const FILE: &str = "/home/sam/weatherdesk/pill-plugin.json";
    let mut s = start("wavec-plugin-update").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_CUSTOM_PLUGINS_FEATURE]).await;
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(template).unwrap()).unwrap();
    manifest["id"] = json!(ID);
    let socket = s.hub.config.socket.clone();
    let who = json!({ "kind": "member", "member": rows(&mut s.member, "member")[0]["id"], "key": s.hub.keys.local_key() });
    // A command its machine is asked about, answered `manifest`.
    let step = |name: &'static str, args: Value| {
        let (socket, who) = (socket.clone(), who.clone());
        tokio::task::spawn_blocking(move || Client::connect(&socket, who).cmd(name, args))
    };
    let read = |manifest: &Value| IntegrationResult::PluginChecked { manifest_json: manifest.to_string(), canonical_file: FILE.into(), icon_svg: Some("<svg viewBox=\"0 0 16 16\"><circle cx=\"8\" cy=\"8\" r=\"6\"/></svg>".into()) };
    let asked = step("integration.plugin_add", json!({ "file": FILE, "node": studio_id }));
    let ordered = order(&mut studio).await;
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: ordered.id, result: read(&manifest) })).await;
    asked.await.unwrap().unwrap();
    s.member.done("integration.plugin_approve", json!({ "plugin": ID }));
    let work = s.member.created("integration.profile_add", json!({ "integration_id": ID, "name": "Work", "slug": "work", "capability_tier": "admin" }));
    common::signed_in(&s.hub, &work).await;
    s.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": ID, "all_profiles": true, "max_capability_tier": "standard" }));
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Failed deploys",
            "when": { "kind": "integration_trigger", "integration_id": ID, "profile_id": "work", "trigger_id": "deploys.failed" },
            "does": { "kind": "turn", "text": "Look.", "model": "test-model-x", "harness": "a-harness" },
        }),
    );
    let sync = sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    let was = spec_in(&sync, &id);
    let argv = |spec: &RoutineWatchSpec| spec.integration.as_ref().expect("an integration trigger").run.argv.clone();
    assert!(argv(&was).contains(&"--status".to_owned()), "{:?}", argv(&was));

    manifest["triggers"][0]["command_args"] = json!(["deploys", "watch", "--after={cursor}", "--json"]);
    // The record takes nothing (the hub is being copied for a move): refused,
    // and the one in force is the one it was.
    let in_force = |member: &mut Client| member.get("read", json!({ "name": "integration.catalog", "args": {} }))["plugins"][0].clone();
    let before = in_force(&mut s.member);
    s.hub.record.freeze(true).await;
    let asked = step("integration.plugin_update", json!({ "plugin": ID, "manifest_sha256": pill_hub::custom_plugins::sha256_of(&manifest.to_string()) }));
    let ordered = order(&mut studio).await;
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: ordered.id, result: read(&manifest) })).await;
    let refused = asked.await.unwrap().unwrap_err();
    assert!(refused.to_string().contains("being copied"), "{refused}");
    s.hub.record.freeze(false).await;
    assert_eq!(in_force(&mut s.member), before, "put back whole");

    let mut gone = manifest.clone();
    gone["triggers"] = json!([]);
    for now in [&manifest, &gone] {
        let asked = step("integration.plugin_update", json!({ "plugin": ID, "manifest_sha256": pill_hub::custom_plugins::sha256_of(&now.to_string()) }));
        let ordered = order(&mut studio).await;
        studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: ordered.id, result: read(now) })).await;
        let done = asked.await.unwrap().unwrap();
        assert!(done["output"]["changes"].as_array().is_some_and(|all| all.iter().any(|one| one["what"] == "triggers")), "{done}");
        if now == &manifest {
            let sync = sync_where(&mut studio, "the trigger as it is now", |sync| names(sync, &id) && argv(&spec_in(sync, &id)).contains(&"watch".to_owned())).await;
            assert_ne!(spec_in(&sync, &id).fingerprint, was.fingerprint, "started again");
        }
    }
    sync_where(&mut studio, "the trigger stopped", |sync| !names(sync, &id)).await;
    let why = eventually(&s.hub, "it waits, saying why", || {
        let row = routine(&mut s.member, &id);
        (row["watch"]["status"]["state"] == "waiting").then(|| row["watch"]["status"]["reason"].as_str().unwrap_or_default().to_owned())
    })
    .await;
    assert!(why.contains("deploys.failed"), "{why}");
}

/// `78981`: a profile removed while its machine was away, and one of the same
/// name added: that machine is sent no trigger of it until it says the removed
/// one's sign-in is wiped, or the first poll would go under that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trigger_waits_for_the_wipe_of_the_profile_that_had_its_name() {
    let mut s = start("wavec-wipe").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let old = github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "New PRs", "when": trigger("prs.opened"), "does": { "kind": "turn", "text": "Review them.", "model": "test-model-x", "harness": "a-harness" } }),
    );
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    drop(studio);
    let waits = |member: &mut Client, words: &str| {
        let row = routine(member, &id);
        (row["watch"]["status"]["state"] == "waiting" && row["watch"]["status"]["reason"].as_str().is_some_and(|why| why.contains(words))).then_some(())
    };
    eventually(&s.hub, "the studio away", || waits(&mut s.member, "is away")).await;
    s.member.done("integration.profile_remove", json!({ "profile": old }));
    let new = s.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "hex", "capability_tier": "admin" }));
    common::signed_in(&s.hub, &new).await;
    assert_ne!(old, new);

    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let wipe = IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: "work".into() };
    // Whatever it is told to run meanwhile, that trigger is not among it.
    let ordered = studio
        .until("the wipe", |frame| match frame {
            HubFrame::RoutineWatchSync(sync) => {
                assert!(!names(sync, &id), "sent before the wipe");
                None
            }
            HubFrame::Integration(order) if order.op == wipe => Some(order.clone()),
            _ => None,
        })
        .await;
    eventually(&s.hub, "it says what it waits for", || waits(&mut s.member, "a removed profile's sign-in is still on its machine")).await;
    nothing_like(&mut studio, "sent before the machine answered", Duration::from_millis(500), |frame| matches!(frame, HubFrame::RoutineWatchSync(sync) if names(sync, &id))).await;
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: ordered.id, result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None } })).await;
    let sync = sync_where(&mut studio, "the trigger, once it is wiped", |sync| names(sync, &id)).await;
    assert_eq!(spec_in(&sync, &id).integration.unwrap().run.profile, "work");
}

fn wipe_of(slug: &str) -> IntegrationOp {
    IntegrationOp::ProfileWipe { integration_id: "github".into(), profile: slug.into() }
}

async fn wipe_ordered(node: &mut StandIn, slug: &str) -> IntegrationOrder {
    let wipe = wipe_of(slug);
    node.until("the wipe", |frame| match frame {
        HubFrame::Integration(order) if order.op == wipe => Some(order.clone()),
        _ => None,
    })
    .await
}

async fn new_prs_routine(s: &mut Started) -> String {
    s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "New PRs", "when": trigger("prs.opened"), "does": { "kind": "turn", "text": "Review them.", "model": "test-model-x", "harness": "a-harness" } }),
    )
}

/// A machine a profile was used on by a trigger alone, and moved off since, is
/// wiped as that profile is removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_only_a_trigger_ran_on_is_wiped_of_the_profile_that_left_it() {
    let mut s = start("wavec-wipe-moved").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (attic_id, _) = pair(&mut s, 2, "attic");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let profile = github_on(&mut s, &studio_id).await;
    let id = new_prs_routine(&mut s).await;
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    // Straight to the record, past the way in that has a forge's wiped as it
    // is moved.
    let owner = s.hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.remove(0).id)).await.unwrap();
    let moved = serde_json::from_value(json!({ "name": "integration.profile_update", "args": { "profile": profile, "node": attic_id } })).unwrap();
    s.hub.record.apply(pill_proto::Envelope::new("move-unwiped", pill_proto::Actor::Member { member: owner }, moved)).await.unwrap();
    sync_where(&mut studio, "the trigger gone from it", |sync| !names(sync, &id)).await;
    s.member.done("integration.profile_remove", json!({ "profile": profile }));
    wipe_ordered(&mut studio, "work").await;
}

/// The hub stopped between a forge's profile moved off a machine and that known
/// to be owed a wipe: started again, it asks the machine as that is on its line
/// again, with nothing of that name used there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_back_to_a_hub_that_stopped_as_a_forge_moved_is_wiped() {
    let mut s = start("wavec-wipe-cut-short").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (attic_id, _) = pair(&mut s, 2, "attic");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let profile = github_on(&mut s, &studio_id).await;
    let id = new_prs_routine(&mut s).await;
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    studio.close().await;
    // Straight to the record: nothing after the move is done.
    let owner = s.hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.remove(0).id)).await.unwrap();
    let moved = serde_json::from_value(json!({ "name": "integration.profile_update", "args": { "profile": profile, "node": attic_id } })).unwrap();
    s.hub.record.apply(pill_proto::Envelope::new("move-cut-short", pill_proto::Actor::Member { member: owner.clone() }, moved)).await.unwrap();

    let Started { _scratch, hub, member, clock } = s;
    drop(member);
    hub.stop().await;
    let mut config = Config::at(_scratch.dir.join("hub"));
    config.tick_ms = 50;
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let s = Started { _scratch, hub, member, clock };
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    wipe_ordered(&mut studio, "work").await;
}

/// A profile gone with no wipe reserved for it, which nothing knows is still to
/// be done: a trigger of the next one of its name finds it so, has it wiped, and
/// is sent only then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_trigger_has_what_an_unreserved_removal_left_wiped_first() {
    let mut s = start("wavec-wipe-unreserved").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let old = github_on(&mut s, &studio_id).await;
    let id = new_prs_routine(&mut s).await;
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    // Straight to the record, past the way in that reserves its wipe.
    let owner = s.hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.remove(0).id)).await.unwrap();
    let remove = serde_json::from_value(json!({ "name": "integration.profile_remove", "args": { "profile": old } })).unwrap();
    s.hub.record.apply(pill_proto::Envelope::new("remove-unreserved", pill_proto::Actor::Member { member: owner }, remove)).await.unwrap();
    sync_where(&mut studio, "the trigger gone from it", |sync| !names(sync, &id)).await;
    let new = s.member.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "hex", "capability_tier": "admin" }));
    common::signed_in(&s.hub, &new).await;
    let wipe = wipe_of("work");
    let ordered = studio
        .until("the wipe", |frame| match frame {
            HubFrame::RoutineWatchSync(sync) => {
                assert!(!names(sync, &id), "sent before the wipe");
                None
            }
            HubFrame::Integration(order) if order.op == wipe => Some(order.clone()),
            _ => None,
        })
        .await;
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: ordered.id, result: IntegrationResult::ProfileWiped { removed_secrets: true, removed_profile_dir: true, left: None } })).await;
    sync_where(&mut studio, "the trigger, once it is wiped", |sync| names(sync, &id)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_removed_trigger_routines_node_forgets_its_state() {
    let mut s = start("wavec-removed").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "New issues", "when": trigger("issues.created"), "does": { "kind": "turn", "text": "Triage them." } }),
    );
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    s.member.done("routine.remove", json!({ "routine": id }));
    let order = order(&mut studio).await;
    assert_eq!(order.op, IntegrationOp::TriggerStateClear { routine: id.clone() });
    studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::TriggerStateCleared { removed: 1 } })).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_manifest_refuses_is_refused_before_the_record_reads_it() {
    let mut s = start("wavec-refused").await;
    let (studio_id, _) = pair(&mut s, 1, "studio");
    github_on(&mut s, &studio_id).await;
    let gate = json!({ "script": inline("import sys; print(sys.stdin.read())") });
    let cases = [
        (trigger("prs.deleted"), None, "has no trigger `prs.deleted`"),
        (json!({ "kind": "integration_trigger", "integration_id": "imessage", "profile_id": "default", "trigger_id": "messages.new", "poll_interval_secs": 60 }), None, "is a stream"),
        (json!({ "kind": "integration_trigger", "integration_id": "notion", "profile_id": "default", "trigger_id": "pages.updated" }), None, "has no trigger `pages.updated`"),
        (trigger("issues.created"), Some(gate.clone()), "takes no filter script"),
        (json!({ "kind": "integration_trigger", "integration_id": "no-such-tool", "profile_id": "x", "trigger_id": "a.b" }), None, "no integration `no-such-tool`"),
    ];
    for (when, gate, said) in cases {
        let mut args = json!({ "scope": { "kind": "workspace" }, "name": "Refused", "when": when, "does": { "kind": "turn", "text": "Look." } });
        if let Some(gate) = gate {
            args["gate"] = gate;
        }
        let refused = s.member.cmd("routine.create", args).expect_err("refused");
        assert!(refused.to_string().contains(said), "{said}: {refused}");
    }
    // A filter where the trigger takes one is fine; a gate call that a
    // manifest blocks is not.
    s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "Filtered", "when": trigger("prs.opened"), "does": { "kind": "turn", "text": "Look." }, "gate": gate }),
    );
    let blocked = json!({ "script": inline("print(1)"), "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["auth", "token"] } });
    let refused = s.member.cmd("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Blocked", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look." }, "gate": blocked })).expect_err("refused");
    assert!(refused.to_string().contains("blocked"), "{refused}");
}

// ------------------------------------------------------ a gate's integration

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_calls_the_integration_first_and_only_what_its_filter_prints_wakes_an_agent() {
    let mut s = start("wavec-poll").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Ready PRs",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Review what is ready.", "model": "test-model-x", "harness": "a-harness" },
            "gate": {
                "script": inline("import json,sys\nprint(json.dumps([p for p in json.load(sys.stdin) if not p['isDraft']]) or '')"),
                "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["pr", "list", "--json", "number,isDraft"] },
            },
        }),
    );

    // Nothing found: skipped, no script run, nobody woken, no wake used.
    s.member.done("routine.run_now", json!({ "routine": id }));
    let call = order(&mut studio).await;
    let IntegrationOp::Exec { run, .. } = &call.op else { panic!("{:?}", call.op) };
    assert_eq!(run.argv, ["pr", "list", "--json", "number,isDraft"].map(String::from).to_vec());
    assert!(!run.proxied, "the gate runs on the machine that keeps it");
    ran(&mut studio, &call, 0, "", "").await;
    let skipped = eventually(&s.hub, "the run skipped", || runs(&mut s.member, &id).into_iter().find(|r| r["result"] == "skipped")).await;
    assert_eq!(skipped["outcome"]["reason"], "its integration call found nothing", "{skipped}");
    assert_eq!(routine(&mut s.member, &id)["runs"].as_u64().unwrap_or_default(), 0, "no wake used");
    nothing_like(&mut studio, "no gate script and no turn", Duration::from_millis(300), |f| matches!(f, HubFrame::RoutineScriptRun(_) | HubFrame::StartTurn(_))).await;

    // Found, filtered to nothing: skipped by the filter.
    s.clock.advance(61_000);
    s.member.done("routine.run_now", json!({ "routine": id }));
    let call = order(&mut studio).await;
    let found = r#"[{"number":7,"isDraft":true}]"#;
    ran(&mut studio, &call, 0, found, "").await;
    let gate = script_run(&mut studio, &id).await;
    assert_eq!(gate.given.as_deref(), Some(found), "the filter is given what the call printed");
    let integration = gate.integration.clone().expect("whose call it was");
    assert_eq!((integration.integration_id.as_str(), integration.profile_id.as_str()), ("github", "work"));
    studio.send(&NodeFrame::RoutineScriptResult(gate_result(&gate, ""))).await;
    eventually(&s.hub, "two skips", || (runs(&mut s.member, &id).iter().filter(|r| r["result"] == "skipped").count() == 2).then_some(())).await;

    // A failed call fails the run, loudly, at its gate.
    s.clock.advance(61_000);
    s.member.done("routine.run_now", json!({ "routine": id }));
    let call = order(&mut studio).await;
    ran(&mut studio, &call, 1, "", "HTTP 401: Bad credentials").await;
    let failed = eventually(&s.hub, "the run failed", || runs(&mut s.member, &id).into_iter().find(|r| r["result"] == "failed")).await;
    assert_eq!(failed["outcome"]["stage"], "gate", "{failed}");
    let said = failed["outcome"]["message"].as_str().unwrap();
    assert!(said.contains("its integration call exited with code 1") && said.contains("Bad credentials"), "{said}");

    // Found and kept by the filter: only what it printed goes on.
    s.clock.advance(61_000);
    s.member.done("routine.run_now", json!({ "routine": id }));
    let call = order(&mut studio).await;
    ran(&mut studio, &call, 0, r#"[{"number":7,"isDraft":true},{"number":8,"isDraft":false}]"#, "").await;
    let gate = script_run(&mut studio, &id).await;
    studio.send(&NodeFrame::RoutineScriptResult(gate_result(&gate, r#"[{"number":8,"isDraft":false}]"#))).await;
    let went = eventually(&s.hub, "the run went ahead", || runs(&mut s.member, &id).into_iter().find(|r| r["gate_output"].is_string())).await;
    assert_eq!(went["gate_output"], r#"[{"number":8,"isDraft":false}]"#, "{went}");

}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_on_another_node_is_given_a_call_held_in_the_hosts_sandbox() {
    let mut s = start("wavec-split").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (laptop_id, laptop_key) = pair(&mut s, 2, "laptop");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let mut laptop = host_node(&s, &laptop_id, &laptop_key).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Ready PRs",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Review what is ready." },
            "gate": {
                "script": inline("import sys; print(sys.stdin.read())"),
                "runs_on": { "kind": "node", "node": laptop_id },
                "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["pr", "list"] },
            },
        }),
    );
    s.member.done("routine.run_now", json!({ "routine": id }));
    let call = order(&mut studio).await;
    let IntegrationOp::Exec { run, .. } = &call.op else { panic!("{:?}", call.op) };
    assert!(run.proxied, "called for a gate on another machine: contained on the host");
    ran(&mut studio, &call, 0, "#8 Ready\n", "").await;
    let gate = script_run(&mut laptop, &id).await;
    assert_eq!(gate.given.as_deref(), Some("#8 Ready\n"));
    nothing_like(&mut studio, "the studio runs no gate", Duration::from_millis(300), |f| matches!(f, HubFrame::RoutineScriptRun(_))).await;

    // #19298: a gate elsewhere whose call names a host path fails at its
    // gate on the hub; the host is never sent it, and no gate script runs.
    let escaping = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Host file",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Read it." },
            "gate": {
                "script": inline("import sys; print(sys.stdin.read())"),
                "runs_on": { "kind": "node", "node": laptop_id },
                "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["api", "--input", "fileb:///etc/hosts"] },
            },
        }),
    );
    s.member.done("routine.run_now", json!({ "routine": escaping }));
    let failed = eventually(&s.hub, "the run failed at its gate", || runs(&mut s.member, &escaping).into_iter().find(|r| r["result"] == "failed")).await;
    assert_eq!(failed["outcome"]["stage"], "gate", "{failed}");
    let said = failed["outcome"]["message"].as_str().unwrap();
    assert!(said.contains("its integration call may not run") && said.contains("`fileb:///etc/hosts` names a path outside this run's own folder"), "{said}");
    nothing_like(&mut studio, "the host is sent no call", Duration::from_millis(300), |f| matches!(f, HubFrame::Integration(_))).await;
    nothing_like(&mut laptop, "the laptop runs no gate", Duration::from_millis(300), |f| matches!(f, HubFrame::RoutineScriptRun(_))).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_profile_stops_its_trigger_and_signing_in_starts_it_again() {
    let mut s = start("wavec-signin").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let work = github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "New PRs", "when": trigger("prs.opened"), "does": { "kind": "turn", "text": "Look." } }),
    );
    sync_where(&mut studio, "the trigger on the studio", |sync| names(sync, &id)).await;
    let checked = |state: pill_proto::ProfileAuthState| {
        pill_proto::Command::HubIntegrationProfileChecked(pill_proto::IntegrationProfileChecked::found(work.parse().unwrap(), state, None))
    };
    s.hub.record.hub("wavec-signed-out", checked(pill_proto::ProfileAuthState::Expired)).await.expect("signed out");
    sync_where(&mut studio, "the trigger stopped", |sync| !names(sync, &id)).await;
    eventually(&s.hub, "it waits", || (routine(&mut s.member, &id)["watch"]["status"]["state"] == "waiting").then_some(())).await;
    s.hub.record.hub("wavec-signed-in", checked(pill_proto::ProfileAuthState::Ok)).await.expect("signed in");
    sync_where(&mut studio, "the trigger started again", |sync| names(sync, &id)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_polls_envelope_and_newest_first_order_go_to_its_node_as_its_manifest_says() {
    let mut s = start("wavec-ledger").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    s.member.done("integration.connect", json!({ "integration_id": "ledger", "default_node": studio_id }));
    let signed = s.member.created("integration.profile_add", json!({ "integration_id": "ledger", "name": "Shop", "slug": "shop", "account_label": "acct_shop", "capability_tier": "read_only" }));
    common::signed_in(&s.hub, &signed).await;
    s.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "ledger", "all_profiles": true, "max_capability_tier": "read_only" }));
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Payments",
            "when": { "kind": "integration_trigger", "integration_id": "ledger", "profile_id": "shop", "trigger_id": "payments.succeeded", "debounce_ms": 1000 },
            "does": { "kind": "turn", "text": "Thank the new customers.", "model": "test-model-x", "harness": "a-harness" },
        }),
    );
    let sync = sync_where(&mut studio, "the ledger's poll on the studio", |sync| names(sync, &id)).await;
    let run = spec_in(&sync, &id).integration.expect("an integration trigger");
    assert_eq!((run.kind, run.trigger_id.as_str(), run.run.program.as_str()), (TriggerRunKind::Poll, "payments.succeeded", "gh"));
    assert_eq!((run.items_path.as_deref(), run.order), (Some("data"), TriggerOrder::NewestFirst), "the manifest's words, forwarded as they are");
    assert_eq!((run.cursor_field.as_deref(), run.dedupe_key.as_deref()), (Some("id"), Some("id")));
    assert!(run.run.argv.windows(2).any(|w| w[0] == "--ending-before" && w[1] == "{cursor}"), "{:?}", run.run.argv);
    let said = serde_json::to_value(&run).unwrap();
    assert_eq!((said["items_path"].as_str(), said["order"].as_str()), (Some("data"), Some("newest_first")), "{said}");
}

#[test]
fn a_trigger_that_reads_its_hosts_own_files_runs_unconfined_and_any_other_in_the_sandbox() {
    let catalog = pill_hub::integrations::Catalog::load(plugins());
    let imessage = catalog.get("imessage").expect("iMessage is read");
    let github = catalog.get("github").expect("GitHub is read");
    assert!(!pill_hub::integrations::trigger_confined(imessage), "it reads ~/Library/Messages on its own machine");
    assert!(pill_hub::integrations::trigger_confined(github), "network only: held in the sandbox");
}

/// The whole built-in catalog, as it ships.
fn built_in() -> pill_hub::integrations::Catalog {
    pill_hub::integrations::Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins"))
}

/// The built-in command-line tools whose triggers run outside the sandbox,
/// each for what its manifest says it needs of its host, and no other: one
/// added here is a tool audited to need it, one missing fails at every poll
/// (Uber's `EPERM` on its own state folder).
#[test]
fn only_the_built_ins_that_need_their_hosts_own_run_their_triggers_unconfined() {
    use pill_plugin::integration::{ExecutionLocality, RuntimeMode};
    let catalog = built_in();
    let clis = || catalog.iter().filter(|entry| entry.manifest.runtime.mode == RuntimeMode::Cli && !entry.manifest.triggers.is_empty());
    let mut unconfined: Vec<&str> = clis().filter(|entry| !pill_hub::integrations::trigger_confined(entry)).map(|entry| entry.id.as_str()).collect();
    unconfined.sort_unstable();
    assert_eq!(unconfined, ["apple-calendar", "apple-reminders", "comfyui", "imessage", "tailscale", "uber"]);
    for held in ["aws", "cloudflare", "emails", "github", "gitlab", "vercel", "wacli"] {
        let entry = clis().find(|entry| entry.id == held).unwrap_or_else(|| panic!("{held} has a trigger"));
        assert!(pill_hub::integrations::trigger_confined(entry), "{held}: network only, held in the sandbox");
    }
    // Each of the three things a manifest may say is enough by itself, and
    // with none of them it is held.
    let github = catalog.get("github").unwrap();
    let with = |change: &dyn Fn(&mut pill_plugin::integration::IntegrationManifest)| {
        let mut entry = github.clone();
        change(&mut entry.manifest);
        pill_hub::integrations::trigger_confined(&entry)
    };
    assert!(with(&|_| {}));
    assert!(!with(&|m| m.runtime.execution_locality = ExecutionLocality::MacosNodeOnly));
    assert!(!with(&|m| m.runtime.execution_locality = ExecutionLocality::LocalHostOnly));
    assert!(!with(&|m| m.permissions.files = vec!["~/.example".into()]));
    assert!(!with(&|m| m.permissions.os_permissions = vec![pill_plugin::integration::OsPermission::Calendars]));
}

/// A subscription's run of a trigger that needs its host's own goes there
/// unconfined with every other check kept: the manifest's words, its
/// profile, its blocked words, and no parameter that names a host path.
#[test]
fn a_subscriptions_unconfined_trigger_keeps_every_other_check() {
    use pill_hub::integrations::{plan_subscription_trigger, RoutineUse};
    let catalog = built_in();
    let studio = "nod_01ARZ3NDEKTSV4RRFFQ69G5F01";
    let planned = |id: &str, trigger: &str, params: Value| {
        let entry = catalog.get(id).unwrap_or_else(|| panic!("{id} is built in"));
        let profile = json!({ "id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5F01", "integration_id": id, "name": "Personal", "slug": "personal", "created_at": 0, "updated_at": 0, "rev": 0, "created_rev": 0 });
        let used = RoutineUse {
            profile: Some(serde_json::from_value(profile).unwrap()),
            access: pill_proto::EffectiveIntegrationAccess {
                integration_id: id.into(),
                profile: None,
                capability_tier: pill_proto::CapabilityTier::ReadOnly,
                node_id: Some(studio.parse().unwrap()),
                via: pill_proto::IntegrationAccessVia::WholeIntegration,
            },
            owner_proxy: None,
        };
        let watch = serde_json::from_value(json!({ "integration_id": id, "profile_id": "personal", "trigger_id": trigger, "params": params })).unwrap();
        plan_subscription_trigger(entry, &watch, &used, "", |_| Some("macOS 27"))
    };
    let (host, ride) = planned("uber", "rides.status_changed", json!({})).expect("Uber's ride");
    assert_eq!(host.as_str(), studio);
    assert!(!ride.run.proxied, "its session and Keychain key are the Mac's own");
    assert_eq!(ride.run.argv, ["rides", "status", "--json"]);
    assert_eq!((ride.run.program.as_str(), ride.run.profile.as_str(), ride.run.prefix_args.as_slice()), ("uber", "personal", &["--profile".to_owned(), "personal".to_owned()][..]));
    assert!(ride.run.blocked_flags.iter().any(|rule| rule.flag == "--profile") && ride.run.blocked_subcommands.contains(&vec!["status".to_owned()]), "sent with it, for its machine to hold again");
    assert!(planned("uber", "rides.status_changed", json!({ "rider": "x" })).is_err(), "it takes no parameter");

    let (_, events) = planned("apple-calendar", "events.changed", json!({ "calendar": "Work" })).expect("a calendar's events");
    assert!(!events.run.proxied, "Calendars access is the Mac's own");
    for path in ["/etc/hosts", "~/Library/Calendars", "../../x", "$HOME/x"] {
        assert!(planned("apple-calendar", "events.changed", json!({ "calendar": path })).is_err(), "{path}: no one approved it, so it names no host path");
    }
    let (_, prs) = planned("github", "prs.opened", json!({ "repo": "octo/app" })).expect("a repository's pull requests");
    assert!(prs.run.proxied, "network only: held in the sandbox");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gates_call_is_held_to_its_places_runtime_scope_even_when_opted_in() {
    let mut s = start("wavec-scope").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (laptop_id, laptop_key) = pair(&mut s, 2, "laptop");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let _laptop = host_node(&s, &laptop_id, &laptop_key).await;
    github_on(&mut s, &studio_id).await;
    // Given to Personal & Home on the studio alone.
    let studio_only = json!({ "kind": "scoped", "nodes": { "kind": "specific", "nodes": [studio_id] }, "sandboxes": false, "vms": false });
    s.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard", "runtime": studio_only }));
    let gate = |node: &str| json!({ "script": inline("import sys; print(sys.stdin.read())"), "runs_on": { "kind": "node", "node": node }, "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["pr", "list"] } });
    // Pinned to the laptop: refused when made, with the same words as any
    // profile not given.
    let refused = s.member.cmd("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Elsewhere", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look." }, "gate": gate(&laptop_id) })).expect_err("refused");
    assert!(refused.to_string().contains(NOT_GIVEN), "{refused}");
    // Placed on the laptop when it runs (by the laptop's place, so the
    // record cannot know the node first): the hub refuses the call there,
    // and the studio is never asked.
    let laptop_place = rows(&mut s.member, "place").into_iter().find(|p| p["node"] == laptop_id.as_str()).and_then(|p| p["id"].as_str().map(str::to_owned)).expect("the laptop's place");
    let placed = s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "By place", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look." },
                "gate": { "script": inline("print(1)"), "runs_on": { "kind": "place", "place": laptop_place }, "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["pr", "list"] } } }),
    );
    s.member.done("routine.run_now", json!({ "routine": placed }));
    let failed = eventually(&s.hub, "the run failed at its gate", || runs(&mut s.member, &placed).into_iter().find(|r| r["result"] == "failed")).await;
    assert!(failed["outcome"]["message"].as_str().unwrap_or_default().contains(NOT_GIVEN), "{failed}");
    nothing_like(&mut studio, "the studio is never asked", Duration::from_millis(300), |f| matches!(f, HubFrame::Integration(_))).await;
    // Pinned to the studio, within the scope: its call is made there.
    let pinned = s.member.created(
        "routine.create",
        json!({ "scope": { "kind": "workspace" }, "name": "On the studio", "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Look." }, "gate": gate(&studio_id) }),
    );
    s.member.done("routine.run_now", json!({ "routine": pinned }));
    let call = order(&mut studio).await;
    assert!(matches!(call.op, IntegrationOp::Exec { .. }));
}

/// `#17089`: a trigger held in its host's sandbox waits on a host whose
/// pill.dev holds a call in its sandbox but not its network (from before
/// egress confinement), saying to update it; it is never sent there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_confined_trigger_waits_for_a_host_from_before_egress_confinement() {
    let mut s = start("wavec-no-egress").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE]).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "New PRs",
            "when": trigger("prs.opened"),
            "does": { "kind": "turn", "text": "Review the new pull requests.", "model": "test-model-x", "harness": "a-harness" },
        }),
    );
    let why = eventually(&s.hub, "it waits, saying why", || {
        let row = routine(&mut s.member, &id);
        (row["watch"]["status"]["state"] == "waiting").then(|| row["watch"]["status"]["reason"].as_str().unwrap_or_default().to_owned())
    })
    .await;
    assert!(why.contains("network egress confinement") && why.contains("update it"), "{why}");
    nothing_like(&mut studio, "the trigger is never sent there", Duration::from_millis(300), |f| matches!(f, HubFrame::RoutineWatchSync(sync) if names(sync, &id))).await;
}

/// `#54761` n2: a trigger that polls the network waits on a Windows host
/// without its administrator setup, saying what it needs, one from before
/// that said it could included; it is never sent there. Set up, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_confined_trigger_waits_for_a_windows_hosts_setup() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_APPCONTAINER_FEATURE as CONTAINER, INTEGRATION_EGRESS_APPCONTAINER_PROXIED_FEATURE as PROXIED};
    let mut s = start("wavec-windows-setup").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[CONTAINER]).await;
    github_on(&mut s, &studio_id).await;
    let id = s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "New PRs",
            "when": trigger("prs.opened"),
            "does": { "kind": "turn", "text": "Review the new pull requests.", "model": "test-model-x", "harness": "a-harness" },
        }),
    );
    let waits = |member: &mut Client| {
        let row = routine(member, &id);
        let why = row["watch"]["status"]["reason"].as_str().unwrap_or_default().to_owned();
        (row["watch"]["status"]["state"] == "waiting" && why.contains("setup-windows-confinement")).then_some(())
    };
    eventually(&s.hub, "it waits for the setup", || waits(&mut s.member)).await;
    nothing_like(&mut studio, "the trigger is never sent there", Duration::from_millis(300), |f| matches!(f, HubFrame::RoutineWatchSync(sync) if names(sync, &id))).await;
    studio.close().await;
    // A Windows node from before: every word but the setup's.
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, CONTAINER]).await;
    nothing_like(&mut studio, "nor to one that says too much", Duration::from_millis(600), |f| matches!(f, HubFrame::RoutineWatchSync(sync) if names(sync, &id))).await;
    eventually(&s.hub, "it waits for the setup still", || waits(&mut s.member)).await;
    studio.close().await;
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, CONTAINER, PROXIED]).await;
    sync_where(&mut studio, "the trigger, once it is set up", |sync| names(sync, &id)).await;
}

/// A gate whose routine calls an integration on another machine: the gate
/// on the laptop, the integration kept on the studio.
fn gate_elsewhere(s: &mut Started, laptop_id: &str) -> String {
    s.member.created(
        "routine.create",
        json!({
            "scope": { "kind": "workspace" },
            "name": "Ready PRs",
            "when": { "kind": "manual" },
            "does": { "kind": "turn", "text": "Review what is ready." },
            "gate": {
                "script": inline("import sys; print(sys.stdin.read())"),
                "runs_on": { "kind": "node", "node": laptop_id },
                "integration_poll": { "integration_id": "github", "profile_id": "work", "args": ["pr", "list"] },
            },
        }),
    )
}

/// The routine's failures in a row, and whether it is on.
fn held(member: &mut Client, id: &str) -> (u64, String) {
    let row = routine(member, id);
    (row["failures"].as_u64().unwrap_or_default(), row["state"].as_str().unwrap_or_default().to_owned())
}

/// M6: a gate's integration call that never ran because the machine that
/// keeps it was away is its machine's failure (`infra`), never the
/// routine's: however often, it holds nothing against it and it stays on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_calls_machine_away_never_counts_against_its_routine() {
    let mut s = start("wavec-poll-away").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (laptop_id, laptop_key) = pair(&mut s, 2, "laptop");
    let studio = host_node(&s, &studio_id, &studio_key).await;
    let _laptop = host_node(&s, &laptop_id, &laptop_key).await;
    github_on(&mut s, &studio_id).await;
    let id = gate_elsewhere(&mut s, &laptop_id);
    studio.close().await;
    eventually(&s.hub, "the studio, away", || {
        let nodes = s.member.get("nodes", json!({}));
        nodes["nodes"].as_array().and_then(|all| all.iter().find(|n| n["id"] == studio_id.as_str())).filter(|n| n["connected"] == false).map(|_| ())
    })
    .await;
    for n in 1..=4usize {
        s.clock.advance(61_000);
        s.member.done("routine.run_now", json!({ "routine": id }));
        let failed = eventually(&s.hub, "the run failed at its gate", || {
            let all = runs(&mut s.member, &id);
            (all.iter().filter(|r| r["result"] == "failed").count() == n).then(|| all.last().cloned()).flatten()
        })
        .await;
        assert_eq!(failed["outcome"]["stage"], "gate", "{failed}");
        let said = failed["outcome"]["message"].as_str().unwrap();
        assert!(said.starts_with("its integration call did not run: ") && said.contains("away"), "{said}");
        assert_eq!(failed["infra"], true, "its machine's failure: {failed}");
        assert_eq!(held(&mut s.member, &id), (0, "on".to_owned()), "run {n}: nothing held against it");
    }
}

/// M6: a call the machine that keeps it refused, or that failed on its
/// own, is the routine's failure: it counts, and at three in a row turns
/// the routine off.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_calls_refusal_or_failure_counts_and_turns_it_off_at_three() {
    let mut s = start("wavec-poll-refused").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let (laptop_id, laptop_key) = pair(&mut s, 2, "laptop");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    let _laptop = host_node(&s, &laptop_id, &laptop_key).await;
    github_on(&mut s, &studio_id).await;
    let id = gate_elsewhere(&mut s, &laptop_id);
    for n in 1..=3usize {
        s.clock.advance(61_000);
        s.member.done("routine.run_now", json!({ "routine": id }));
        let call = order(&mut studio).await;
        if n == 2 {
            ran(&mut studio, &call, 4, "", "HTTP 401: Bad credentials").await;
        } else {
            let refused = IntegrationResult::Refused { reason: "this machine's pill.dev does not run that call".into() };
            studio.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: call.id.clone(), result: refused })).await;
        }
        let failed = eventually(&s.hub, "the run failed at its gate", || {
            let all = runs(&mut s.member, &id);
            (all.iter().filter(|r| r["result"] == "failed").count() == n).then(|| all.last().cloned()).flatten()
        })
        .await;
        let said = failed["outcome"]["message"].as_str().unwrap();
        let expected = if n == 2 { "its integration call exited with code 4" } else { "its integration call was refused" };
        assert!(said.contains(expected), "{said}");
        assert!(failed.get("infra").is_none_or(|infra| infra == false), "the routine's own: {failed}");
        assert_eq!(held(&mut s.member, &id), (n as u64, if n < 3 { "on" } else { "off" }.to_owned()), "run {n}");
    }
}

// ------------------------------------------------- Trigger Engine v2

fn narrowed(params: Value, clauses: Value) -> Value {
    let mut when = trigger("prs.opened");
    when["params"] = params;
    when["match_filter"] = json!({ "clauses": clauses });
    when
}

const OCTO: &str = r#"[{"field":"author.login","op":"eq","value":"octo"}]"#;

/// A trigger's parameters and filter go to its node, with what each
/// parameter is held to, for the node to check and fill; one with neither
/// goes as it always has, and one of another scope is another watcher.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_narrowed_trigger_goes_to_its_node_with_what_holds_it_and_a_plain_one_as_before() {
    let mut s = start("trigger-v2-scope").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_TRIGGER_V2_FEATURE]).await;
    github_on(&mut s, &studio_id).await;
    let turn = json!({ "kind": "turn", "text": "Review it.", "model": "test-model-x", "harness": "a-harness" });
    let plain = s.member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "All", "when": trigger("prs.opened"), "does": turn }));
    let clauses: Value = serde_json::from_str(OCTO).unwrap();
    let one = s.member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "One", "when": narrowed(json!({ "repo": "octo/app" }), clauses), "does": turn }));
    let sync = sync_where(&mut studio, "both triggers on the studio", |sync| names(sync, &plain) && names(sync, &one)).await;

    let run = spec_in(&sync, &plain).integration.unwrap();
    assert!(!run.needs_trigger_v2_feature());
    assert!(!run.run.argv.iter().any(|a| a == "--repo" || a.contains("{param:")), "the words it sets are left out: {:?}", run.run.argv);
    let said = serde_json::to_value(&run).unwrap();
    for field in ["params", "param_specs", "diff_fields", "match_filter"] {
        assert!(said.get(field).is_none(), "{field}: an older node reads the frame it always did: {said}");
    }

    let spec = spec_in(&sync, &one);
    let run = spec.integration.clone().unwrap();
    assert!(run.needs_trigger_v2_feature());
    assert!(run.run.argv.windows(2).any(|w| w[0] == "--repo" && w[1] == "{param:repo}"), "filled on the node: {:?}", run.run.argv);
    assert_eq!(run.params.get("repo").map(String::as_str), Some("octo/app"));
    let held = run.param_specs.get("repo").expect("what the node holds it to");
    assert!(held.pattern.is_some() && held.flag.as_deref() == Some("--repo") && held.description.is_empty(), "{held:?}");
    assert_eq!(run.match_filter.as_ref().map(|f| f.clauses[0].field.as_str()), Some("author.login"));

    // Kept so that a hub from before it would not run it wide.
    assert_eq!(routine(&mut s.member, &one)["when"]["trigger_id"], "prs.opened#narrowed");
    assert_eq!(routine(&mut s.member, &plain)["when"]["trigger_id"], "prs.opened");

    // Another repository: another watcher, so no late event of the first is
    // taken for its own.
    s.member.done("routine.update", json!({ "routine": one, "when": narrowed(json!({ "repo": "octo/other" }), serde_json::from_str(OCTO).unwrap()) }));
    let sync = sync_where(&mut studio, "the other repository", |sync| sync.watches.iter().any(|w| w.integration.as_ref().is_some_and(|r| r.params.get("repo").is_some_and(|v| v == "octo/other")))).await;
    assert_ne!(spec_in(&sync, &one).fingerprint, spec.fingerprint);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scope_the_manifest_does_not_allow_is_refused_when_the_routine_is_saved() {
    let mut s = start("trigger-v2-refused").await;
    let (studio_id, _) = pair(&mut s, 1, "studio");
    github_on(&mut s, &studio_id).await;
    let octo: Value = serde_json::from_str(OCTO).unwrap();
    for (when, said) in [
        (narrowed(json!({ "host": "x" }), octo.clone()), "takes no parameter `host`"),
        (narrowed(json!({ "repo": "octo" }), octo.clone()), "does not match"),
        (narrowed(json!({ "repo": "octo/app,evil/app" }), octo.clone()), "does not match"),
        (narrowed(json!({ "repo": "--hostname=evil.example" }), octo.clone()), "read as a flag"),
        (narrowed(json!({ "repo": "octo/app\n--web" }), octo), "control character"),
        (narrowed(json!({}), json!([{ "field": "url", "op": "eq", "value": "x" }])), "cannot be filtered on `url`"),
        (narrowed(json!({}), json!([])), "1 to 16 clauses"),
        // What an older hub leaves of a narrowed one.
        (trigger("prs.opened#narrowed"), "dropped the parameters and filter that narrowed its trigger `prs.opened`"),
        (json!({ "kind": "integration_trigger", "integration_id": "ledger", "profile_id": "shop", "trigger_id": "balance.changed" }), "only for a live subscription"),
        (json!({ "kind": "integration_trigger", "integration_id": "ledger", "profile_id": "shop", "trigger_id": "payout.changed" }), "needs the parameter `payout`"),
        (json!({ "kind": "integration_trigger", "integration_id": "ledger", "profile_id": "shop", "trigger_id": "payout.changed", "params": { "payout": "delete" } }), "does not match"),
    ] {
        let refused = s.member.cmd("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "Refused", "when": when, "does": { "kind": "turn", "text": "Look." } })).expect_err("refused");
        assert!(refused.to_string().contains(said), "{said}: {refused}");
    }
}

/// A machine from before `integration_trigger_v2` would pass every event
/// on, or run `{param:repo}` as it is: it is never sent such a trigger, and
/// still runs one that uses none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_narrowed_trigger_waits_for_a_machine_from_before_it_and_a_plain_one_still_runs_there() {
    let mut s = start("trigger-v2-older").await;
    let (studio_id, studio_key) = pair(&mut s, 1, "studio");
    let mut studio = host_node(&s, &studio_id, &studio_key).await;
    github_on(&mut s, &studio_id).await;
    s.member.done("integration.connect", json!({ "integration_id": "ledger", "default_node": studio_id }));
    let signed = s.member.created("integration.profile_add", json!({ "integration_id": "ledger", "name": "Shop", "slug": "shop", "account_label": "acct_shop", "capability_tier": "read_only" }));
    common::signed_in(&s.hub, &signed).await;
    s.member.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "ledger", "all_profiles": true, "max_capability_tier": "read_only" }));
    let turn = json!({ "kind": "turn", "text": "Look.", "model": "test-model-x", "harness": "a-harness" });
    let mut waiting = Vec::new();
    for (name, when) in [
        ("A parameter", { let mut w = trigger("prs.opened"); w["params"] = json!({ "repo": "octo/app" }); w }),
        ("A filter", { let mut w = trigger("prs.opened"); w["match_filter"] = json!({ "clauses": serde_json::from_str::<Value>(OCTO).unwrap() }); w }),
        ("A state", json!({ "kind": "integration_trigger", "integration_id": "ledger", "profile_id": "shop", "trigger_id": "payout.changed", "params": { "payout": "po_7" } })),
    ] {
        waiting.push(s.member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": name, "when": when, "does": turn })));
    }
    for id in &waiting {
        let why = eventually(&s.hub, "it waits, saying why", || {
            let row = routine(&mut s.member, id);
            (row["watch"]["status"]["state"] == "waiting").then(|| row["watch"]["status"]["reason"].as_str().unwrap_or_default().to_owned())
        })
        .await;
        assert!(why.contains("parameters, filters and state changes") && why.ends_with("update it"), "{why}");
    }
    let plain = s.member.created("routine.create", json!({ "scope": { "kind": "workspace" }, "name": "All", "when": trigger("prs.opened"), "does": turn }));
    let sync = sync_where(&mut studio, "the plain trigger", |sync| names(sync, &plain)).await;
    assert!(waiting.iter().all(|id| !names(&sync, id)), "never sent there");

    // Updated: all four run there.
    drop(studio);
    let mut studio = host_node_saying(&s, &studio_id, &studio_key, &[INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_TRIGGER_V2_FEATURE]).await;
    let sync = sync_where(&mut studio, "every trigger", |sync| names(sync, &plain) && waiting.iter().all(|id| names(sync, id))).await;
    let run = spec_in(&sync, &waiting[2]).integration.unwrap();
    assert_eq!((run.diff_fields, run.items_path.as_deref(), run.cursor_field), (vec!["status".to_owned()], Some("result"), None));
}
