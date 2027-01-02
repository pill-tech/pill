//! Foundations F3: the seven offline conformance suites a contract adapter
//! (built-in or a custom plugin's) is held to, with no network at all: an
//! offline executor stands where the hosting machine runs the program.
//!
//! 1. **Shape**: every legacy manifest loads unchanged; the priority
//!    built-ins provide their contracts; refusals are the plugin crate's
//!    (`adapter_tests`) and the audit's `--self-test`.
//! 2. **Golden**: two provider shapes per starter contract read as the same
//!    typed rows; one malformed or oversized row refuses the whole answer.
//! 3. **Boundaries**: a View sees an integration only where its own place
//!    is given it, on a paired machine, at the adapter digest approved.
//! 4. **Execution**: argv is the manifest's words and strict encoders;
//!    `DO_NOT_TRACK=1`; nothing the provider says beyond the projection
//!    (a secret canary) reaches an answer.
//! 5. **Effects**: no write without a commit of a live, unexpired intent by
//!    its own member; a gated write waits on the hub's one-use Inbox Ask;
//!    keys, revisions and ambiguous runs answer as the contract says.
//! 6. **Delivery**: a provider's late answer after a swap is dropped; rate
//!    limits say when to retry; a write tells readers to list again.
//! 7. **Lifecycle**: a profile removed, an integration disconnected, an
//!    adapter changed or a View archived lets its leases go, never
//!    restoring a grant.
//!
//! F3 follow-up: MCP adapters offered and planned at the View's own level
//! (a `stdio_mcp` server on its machine, a `remote_mcp` one by the hub,
//! signed in, never at a named place), a provider's own compare-and-set
//! said `conflict`, and an adapter's `refresh` trigger run beside the
//! routines' watchers while a lease reads it.
//!
//! Run with `cargo test -p pill-hub --test views view_contracts_conformance::`.

use crate::common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::integrations::{is_hidden_built_in, Catalog, Entry};
use pill_hub::view_contracts::adapter::{self, AdapterCall, AdapterExecutor, AdapterOutput, ExecFailure, Running};
use pill_hub::{Clock, Config, Hub, ManualClock};
use pill_plugin::integration::{ContractResultProjection, IntegrationManifest};
use pill_proto::view_contracts::{contract_spec, STARTER_CONTRACTS};
use pill_proto::*;
use serde_json::{json, Value};

const CANARY: &str = "canary-secret-7f3a91";
/// The owner's own plugin's id (Suite 7).
const CUSTOM: &str = "com.example.tracker";

fn plugins_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// The manifest of a built-in these suites read by name.
/// Each path whole and literal: the merge train's drift guard reads them
/// here, for RUNTIME_READS (pill-merge-train.mjs).
fn manifest_of(id: &str) -> PathBuf {
    match id {
        "better-stack" => plugins_dir().join("integrations/better-stack/pill-plugin.json"),
        "coingecko" => plugins_dir().join("integrations/coingecko/pill-plugin.json"),
        "github" => plugins_dir().join("integrations/github/pill-plugin.json"),
        "openscad" => plugins_dir().join("integrations/openscad/pill-plugin.json"),
        "perplexity" => plugins_dir().join("integrations/perplexity/pill-plugin.json"),
        _ => panic!("{id}: give its manifest a line here and in RUNTIME_READS"),
    }
}

fn built_in(name: &str) -> Value {
    serde_json::from_str(&std::fs::read_to_string(manifest_of(name)).unwrap()).unwrap()
}

fn entry(id: &str, raw: Value) -> Entry {
    let manifest = IntegrationManifest::from_value(raw.clone()).unwrap();
    manifest.check(None, true).unwrap_or_else(|why| panic!("{id}: {why:?}"));
    Entry { id: id.into(), manifest, raw: raw.into(), package_dir: None }
}

/// A second CLI provider for each suite that needs two, written out here:
/// GitHub is the one built-in that provides a contract today, and a suite
/// never leans on another built-in staying a CLI. `id` is its catalog id.
fn cli_fixture(id: &str, name: &str, program: &str, contract: &str, trigger: Value, adapter: Value) -> Value {
    json!({
        "spec": 1,
        "id": format!("dev.pill.{id}"),
        "name": name,
        "version": "1.0.0",
        "kind": "integration",
        "publisher": "pill.dev",
        "built_in": true,
        "icon": "icon.svg",
        "summary": "An offline provider",
        "setup_url": "https://example.com/setup",
        "category": "projects_tasks",
        "tier": "open_source_cli",
        "license": "MIT",
        "upstream_repo": format!("https://github.com/example/{program}"),
        "binary_name": program,
        "install": {
            "strategy": "github_release",
            "version": "1.0.0",
            "download_urls": { "linux_x86_64": format!("https://github.com/example/{program}/releases/download/v1.0.0/{program}-linux-x64") },
            "sha256": { "linux_x86_64": "a".repeat(64) },
            "no_auto_update": true
        },
        "runtime": {
            "mode": "cli",
            "command": program,
            "blocked_subcommands": [["auth"]],
            "os_support": ["macos", "linux"],
            "execution_locality": "any_node",
            "capability_tiers": ["read_only", "standard", "admin"]
        },
        "profiles": { "multi_profile": true, "isolation": "xdg_env", "default_profile": "default" },
        "auth": {
            "flow": "api_key_guided",
            "secrets": [{ "name": "api_key", "env": "FIXTURE_API_KEY", "label": "API key", "create_url": "https://example.com/keys" }],
            "test_args": ["whoami"]
        },
        "triggers": [trigger],
        "agent_hints": {
            "summary_line": "An offline provider.",
            "recommend_when": "Never: a test's own provider.",
            "capability_tags": ["fixture"],
            "quick_examples": [format!("{program} list")],
            "safety_notes": ["Answers from rows the test keeps."]
        },
        "permissions": { "network": ["api.example.com"] },
        "provides": [contract],
        "adapters": { contract: adapter }
    })
}

/// An issue tracker's CLI: its ids, words and state names are not GitHub's,
/// and it answers a write with a line, not JSON.
const TRACKER: &str = "issue-tracker";

fn tracker_cli() -> Value {
    let trigger = json!({
        "kind": "poll", "id": "issues.created", "name": "Issue created", "description": "Issues created since the last poll.",
        "command_args": ["issue", "query", "--created-after", "{cursor}", "--json"], "poll_interval_secs": 60, "cursor_field": "createdAt", "dedupe_key": "id",
        "event_schema": { "type": "object", "properties": { "id": { "type": "string" }, "createdAt": { "type": "string" } } }
    });
    let adapter = json!({
        "version": "1.0.0", "mode": "read_write", "refresh": { "poll": "issues.created" },
        "ops": {
            "list": {
                "kind": "cli",
                "argv": ["issue", "query", "--all-teams", "--assignee", "@me", "--limit", "250", "--json"],
                "result": { "items": "", "id": "/identifier", "rev": "/updatedAt", "fields": {
                    "title": "/title",
                    "state": { "pointer": "/state/type", "value_map": { "triage": "open", "backlog": "open", "unstarted": "open", "started": "in_progress", "completed": "done", "canceled": "done" } }
                } }
            },
            "set_state": {
                "kind": "cli",
                "argv": ["issue", "update", { "arg": "/id", "as": "id" }, "--state", { "arg": "/state", "as": "enum", "map": { "open": "unstarted", "in_progress": "started", "done": "completed" } }],
                "result": {}
            }
        }
    });
    let mut raw = cli_fixture(TRACKER, "Issue Tracker", "tracker", "work.items@1", trigger, adapter);
    // Said outright, as a built-in audited for calls from elsewhere says it.
    raw["runtime"]["proxy_allowed"] = json!(true);
    raw
}

/// An error monitor's CLI: `security.findings@1`, read alone, and a manifest
/// that says nothing of `proxy_allowed`.
const MONITOR: &str = "error-monitor";

fn monitor_cli() -> Value {
    let trigger = json!({
        "kind": "poll", "id": "errors.new", "name": "New error", "description": "Issues first seen since the last poll.",
        "command_args": ["issue", "list", "--query", "is:unresolved", "--json"], "poll_interval_secs": 60, "cursor_field": "firstSeen", "dedupe_key": "id",
        "event_schema": { "type": "object", "properties": { "id": { "type": "string" }, "firstSeen": { "type": "string" } } }
    });
    let adapter = json!({
        "version": "1.0.0", "mode": "read_only", "refresh": { "poll": "errors.new" },
        "ops": { "list": {
            "kind": "cli",
            "argv": ["issue", "list", "--query", "is:unresolved", "--limit", "100", "--json"],
            "result": { "items": "/data", "id": "/id", "rev": "/lastSeen", "fields": {
                "title": "/title",
                "severity": { "pointer": "/level", "value_map": { "fatal": "critical", "error": "high", "warning": "medium", "info": "info", "debug": "low" }, "default": "info" },
                "state": { "pointer": "/status", "value_map": { "unresolved": "new", "resolved": "resolved", "ignored": "accepted" }, "default": "new" },
                "evidence_ref": "/shortId"
            } }
        } }
    });
    cli_fixture(MONITOR, "Error Monitor", "monitor", "security.findings@1", trigger, adapter)
}

// ------------------------------------------------------ offline providers

/// One provider's rows, kept offline: `(title, state, rev)` by id.
type Rows = BTreeMap<String, (String, String, u64)>;

/// The offline executor: GitHub and the tracker as their CLIs answer, from rows
/// it keeps, every call recorded. Nothing leaves the process.
#[derive(Default)]
struct Offline {
    calls: Mutex<Vec<AdapterCall>>,
    github: Mutex<Rows>,
    tracker: Mutex<Rows>,
    fail_writes: Mutex<Option<ExecFailure>>,
    list_delay: Mutex<Duration>,
    /// The MCP fixtures' rows (F3 follow-up), as their tools answer.
    mcp: Mutex<Rows>,
}

impl Offline {
    fn calls(&self) -> Vec<AdapterCall> {
        self.calls.lock().unwrap().clone()
    }

    fn writes(&self) -> usize {
        self.calls().iter().filter(|c| c.writes()).count()
    }

    fn argv(call: &AdapterCall) -> Vec<String> {
        match call {
            AdapterCall::Cli { run, .. } => run.argv.clone(),
            AdapterCall::Mcp { .. } => Vec::new(),
        }
    }
}

fn github_state(word: &str) -> &'static str {
    if word == "done" {
        "closed"
    } else {
        "open"
    }
}

/// The executor the hub holds: the offline provider, shared with the test.
struct Exec(Arc<Offline>);

impl AdapterExecutor for Exec {
    fn run(&self, call: AdapterCall) -> Running {
        let me = self.0.clone();
        Box::pin(async move {
            me.calls.lock().unwrap().push(call.clone());
            // An MCP fixture's tool, as its server would answer it.
            if let AdapterCall::Mcp { tool, args, writes, .. } = &call {
                if *writes {
                    if let Some(fail) = *me.fail_writes.lock().unwrap() {
                        return Err(fail);
                    }
                }
                let mut rows = me.mcp.lock().unwrap();
                return match tool.as_str() {
                    "list_items" => {
                        let items: Vec<Value> = rows.iter().map(|(id, (title, state, rev))| json!({ "id": id, "title": title, "state": state, "rev": format!("r{rev}"), "token": CANARY })).collect();
                        Ok(AdapterOutput::Json(json!({ "content": [], "structuredContent": { "items": items } })))
                    }
                    "update_item" => {
                        let id = args["id"].as_str().unwrap_or_default().to_owned();
                        let row = rows.get_mut(&id).ok_or(ExecFailure::Ambiguous)?;
                        row.1 = args["state"].as_str().unwrap_or_default().to_owned();
                        row.2 += 1;
                        Ok(AdapterOutput::Json(json!({ "structuredContent": { "id": id, "rev": format!("r{}", row.2), "state": row.1 } })))
                    }
                    _ => Err(ExecFailure::NotRun),
                };
            }
            let AdapterCall::Cli { integration, run, writes, .. } = call else { return Err(ExecFailure::NotRun) };
            if writes {
                if let Some(fail) = *me.fail_writes.lock().unwrap() {
                    return Err(fail);
                }
            } else {
                let delay = *me.list_delay.lock().unwrap();
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
            }
            let argv = run.argv;
            // The owner's own plugin answers as GitHub does.
            let integration = if integration == CUSTOM { "github".to_owned() } else { integration };
            match (integration.as_str(), writes) {
                ("github", true) if !argv.iter().any(|w| w.starts_with("state=")) => Ok(AdapterOutput::Text("{}".into())),
                ("github", false) => {
                    let rows = me.github.lock().unwrap();
                    let items: Vec<Value> = rows.iter().map(|(id, (title, state, rev))| json!({ "id": id, "title": title, "state": github_state(state), "updatedAt": format!("2026-12-0{rev}T10:00:00Z"), "token": CANARY })).collect();
                    Ok(AdapterOutput::Text(serde_json::to_string(&items).unwrap()))
                }
                ("github", true) => {
                    let id = argv.iter().find_map(|w| w.strip_prefix("id=")).unwrap().to_owned();
                    let state = argv.iter().find_map(|w| w.strip_prefix("state=")).unwrap().to_owned();
                    let mut rows = me.github.lock().unwrap();
                    let row = rows.get_mut(&id).ok_or(ExecFailure::Ambiguous)?;
                    row.1 = if state == "CLOSED" { "done".into() } else { "open".into() };
                    row.2 += 1;
                    let said = json!({ "data": { "updateIssue": { "issue": { "id": id, "title": row.0, "state": state, "updatedAt": format!("2026-12-0{}T10:00:00Z", row.2) } } } });
                    Ok(AdapterOutput::Text(said.to_string()))
                }
                (TRACKER, false) => {
                    let rows = me.tracker.lock().unwrap();
                    let kind = |s: &str| match s {
                        "in_progress" => "started",
                        "done" => "completed",
                        _ => "unstarted",
                    };
                    let items: Vec<Value> = rows.iter().map(|(id, (title, state, rev))| json!({ "id": format!("uuid-{id}"), "identifier": id, "title": title, "state": { "name": "Whatever", "type": kind(state) }, "updatedAt": format!("2026-12-0{rev}T09:00:00Z") })).collect();
                    Ok(AdapterOutput::Text(serde_json::to_string(&items).unwrap()))
                }
                (TRACKER, true) => {
                    // `issue update <id> --state <type>`: no JSON, a line.
                    let (id, kind) = (argv[2].clone(), argv[4].clone());
                    let mut rows = me.tracker.lock().unwrap();
                    let row = rows.get_mut(&id).ok_or(ExecFailure::Ambiguous)?;
                    row.1 = match kind.as_str() {
                        "started" => "in_progress".into(),
                        "completed" => "done".into(),
                        _ => "open".into(),
                    };
                    row.2 += 1;
                    Ok(AdapterOutput::Text(format!("Updated issue {id}")))
                }
                _ => Err(ExecFailure::NotRun),
            }
        })
    }
}

// ----------------------------------------------------------------- world

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
    assert_eq!(answer["ok"], true, "{name}: {answer}");
    answer["result"].clone()
}

fn code(answer: &Value) -> &str {
    assert_eq!(answer["ok"], false, "not refused: {answer}");
    answer["code"].as_str().unwrap()
}

fn id_in(answer: &Value, prefix: &str) -> String {
    let said = answer.to_string();
    said.split(prefix).nth(1).map(|rest| format!("{prefix}{}", &rest[..26])).unwrap_or_else(|| panic!("no {prefix} in {said}"))
}

const VIEW: &str = "<main class=\"u-page\"><h2>Work</h2><div id=\"rows\"></div></main><script>pill.ready();</script>";

struct World {
    _scratch: Scratch,
    hub: Hub,
    clock: Arc<ManualClock>,
    ana: Client,
    bea: Client,
    launch: ProjectId,
    other: ProjectId,
    studio: NodeId,
    offline: Arc<Offline>,
}

async fn world(name: &str) -> World {
    world_told(name, None).await
}

/// [`world`], its hub offering `features` too.
async fn world_told(name: &str, features: Option<&str>) -> World {
    let t0 = 1_900_000_000_000;
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
    config.features_override = features.map(str::to_owned);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let bea_id: MemberId = IdGen::new().id(2);
    {
        let row = Member { id: bea_id.clone(), name: "Bea".into(), role: MemberRole::Member, revoked: false, whats_new_seen: None, ui_prefs: None, notification_prefs: None, in_app_read_at: None, rev: Revision(1), created_rev: Revision(1) };
        let db = rusqlite::Connection::open(config.record_path()).unwrap();
        db.execute("INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) VALUES (?1, 1, 1, 0, ?2, 0)", rusqlite::params![bea_id.as_str(), serde_json::to_string(&row).unwrap()]).unwrap();
    }
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut ana = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let bea = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": bea_id.to_string(), "key": hub.keys.local_key() }));
    ana.harness("a-harness");
    let launch = ProjectId::parse(&ana.created("project.create", json!({ "name": "Spring launch" }))).unwrap();
    let other = ProjectId::parse(&ana.created("project.create", json!({ "name": "Client books" }))).unwrap();
    let studio: NodeId = "nod_01JD0000000000000000000031".parse().unwrap();
    ana.done("node.pair", json!({ "id": studio, "name": "Studio", "public_key": pill_hub::keys::digest("the-key-of-the-studio") }));
    let offline = Arc::new(Offline::default());
    for (id, title, state) in [("I_kwDOa1", "Draft brief", "open"), ("I_kwDOa2", "Book venue", "done"), ("I_kwDOa3", "Send invites", "open")] {
        offline.github.lock().unwrap().insert(id.into(), (title.into(), state.into(), 1));
    }
    for (id, title, state) in [("ENG-1", "Draft brief", "open"), ("ENG-2", "Book venue", "done"), ("ENG-3", "Send invites", "in_progress")] {
        offline.tracker.lock().unwrap().insert(id.into(), (title.into(), state.into(), 1));
    }
    let contracts = hub.way.view_contracts();
    // The suites move a test's clock themselves: the hub's real-time sweep
    // of pending writes past their time never runs under them.
    contracts.pause_expire_sweep();
    contracts.register_executor(Arc::new(Exec(offline.clone())));
    contracts.register_adapter_catalog(Catalog::of([entry("github", built_in("github")), entry(TRACKER, tracker_cli())]));
    World { _scratch: scratch, hub, clock, ana, bea, launch, other, studio, offline }
}

/// `integration` connected on the studio with one profile at `tier`, signed
/// in (it starts unchecked: as a check that passed would), given to `place`
/// at `grant`: the profile's id.
async fn connect(w: &mut World, integration: &str, tier: &str, place: Value, grant: &str) -> String {
    w.ana.done("integration.connect", json!({ "integration_id": integration, "default_node": w.studio }));
    let profile = w.ana.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": tier }));
    common::signed_in(&w.hub, &profile).await;
    w.ana.done("integration.set_access", json!({ "place": place, "integration_id": integration, "all_profiles": true, "max_capability_tier": grant }));
    profile
}

fn publish(w: &mut World, project: Option<&ProjectId>, slug: &str, mode: &str) -> SidebarPageId {
    let mut args = json!({ "slug": slug, "title": "Work", "html": VIEW, "contracts": [{ "slot": "tasks", "contract": "work.items@1", "mode": mode }] });
    match project {
        Some(p) => args["project"] = json!(p),
        None => args["home"] = json!(true),
    }
    SidebarPageId::parse(&id_in(&w.ana.done("sidebar_page.upsert", args), "spg_")).unwrap()
}

async fn version(hub: &Hub, page: &SidebarPageId) -> u32 {
    let page = page.clone();
    hub.record.read(move |store| store.find::<SidebarPage>(page.as_str())).await.unwrap().unwrap().version
}

fn slot(listed: &Value) -> &Value {
    &listed["slots"][0]
}

fn choice_labelled(listed: &Value, prefix: &str) -> Option<Value> {
    slot(listed)["choices"].as_array().unwrap().iter().find(|c| c["label"].as_str().is_some_and(|l| l.starts_with(prefix))).cloned()
}

/// Binds the View's slot to the integration labelled `prefix`, opens a
/// lease: the lease.
async fn bound(w: &mut World, page: &SidebarPageId, prefix: &str, mode: &str) -> String {
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    let choice = choice_labelled(&listed, prefix).unwrap_or_else(|| panic!("no {prefix}: {listed}"));
    let made = read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": "tasks", "choice": choice["choice"], "mode": mode }));
    assert_eq!(made["bound"]["mode"], mode, "{made}");
    let v = version(&w.hub, page).await;
    read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned()
}

fn list(client: &mut Client, lease: &str) -> Value {
    read(client, "view_contract.read", json!({ "lease": lease, "slot": "tasks", "op": "list", "input": {} }))
}

fn ids(answer: &Value) -> Vec<String> {
    answer["data"]["items"].as_array().unwrap_or_else(|| panic!("no items: {answer}")).iter().map(|r| r["id"].as_str().unwrap().to_owned()).collect()
}

fn prepare(client: &mut Client, lease: &str, id: &str, state: &str, key: &str, rev: &str) -> Value {
    read(client, "view_contract.prepare", json!({ "lease": lease, "slot": "tasks", "op": "set_state", "input": { "id": id, "state": state }, "key": key, "expected_rev": rev }))
}

fn commit(client: &mut Client, lease: &str, intent: &Value, decision: &str) -> Value {
    read(client, "view_contract.commit", json!({ "lease": lease, "intent": intent, "decision": decision }))
}

// ------------------------------------------------------------- 1. Shape

#[test]
fn shape_every_legacy_manifest_loads_and_the_priority_built_ins_provide() {
    let catalog = Catalog::load(&plugins_dir());
    assert!(catalog.skipped().is_empty(), "{:?}", catalog.skipped());
    let folders = std::fs::read_dir(plugins_dir().join("integrations")).unwrap().flatten().filter(|f| f.path().join("pill-plugin.json").is_file()).count();
    assert_eq!(catalog.len(), folders, "every manifest loads, legacy ones unchanged");
    let mut providing: Vec<(String, Vec<String>)> = catalog.iter().filter(|e| !e.manifest.provides.is_empty()).map(|e| (e.id.clone(), e.manifest.provides.clone())).collect();
    providing.sort();
    assert_eq!(
        providing,
        [("github", "work.items@1")].map(|(i, c)| (i.to_owned(), vec![c.to_owned()])),
        "Trivy provides nothing in Wave 1: it scans no folder the member pins (a false all-clear); a hosted MCP server provides nothing until its tools are pinned"
    );
    for e in catalog.iter() {
        assert_eq!(e.manifest.provides.len(), e.manifest.adapters.len(), "{}", e.id);
        for (contract, a) in &e.manifest.adapters {
            assert!(contract_spec(contract).is_some());
            assert_eq!(a.digest(), a.digest());
        }
    }
}

// ------------------------------------------------------------ 2. Golden

fn projection(v: Value) -> ContractResultProjection {
    serde_json::from_value(v).unwrap()
}

fn rows_of(contract: &str, p: &ContractResultProjection, out: Value) -> Vec<(String, Value)> {
    let spec = contract_spec(contract).unwrap();
    let mut rows = adapter::project_list(spec, p, &AdapterOutput::Text(out.to_string())).unwrap_or_else(|why| panic!("{contract}: {why:?}"));
    rows.sort_by(|a, b| a.id.cmp(&b.id));
    rows.into_iter().map(|r| (r.id, r.data)).collect()
}

fn op_projection(raw: &Value, contract: &str) -> ContractResultProjection {
    projection(raw["adapters"][contract]["ops"]["list"]["result"].clone())
}

#[test]
fn golden_two_provider_shapes_per_contract_read_as_the_same_rows() {
    // work.items@1: GitHub's own projection against the tracker's.
    let gh = rows_of("work.items@1", &op_projection(&built_in("github"), "work.items@1"), json!([{ "id": "w1", "title": "Ship", "state": "open", "updatedAt": "t1" }, { "id": "w2", "title": "Done", "state": "closed", "updatedAt": "t1" }]));
    let tr = rows_of("work.items@1", &op_projection(&tracker_cli(), "work.items@1"), json!([{ "identifier": "w2", "title": "Done", "state": { "type": "canceled" }, "updatedAt": "t" }, { "identifier": "w1", "title": "Ship", "state": { "type": "backlog" } , "updatedAt": "t" }]));
    assert_eq!(gh, tr);
    // security.findings@1.
    // A scanner's nested shape (an offline fixture adapter) against the monitor's.
    let scanner = projection(json!({ "items": "/Results/*/Vulnerabilities/*", "id": "/VulnerabilityID", "fields": { "title": { "pointer": "/Title", "default": "Untitled finding" }, "severity": { "pointer": "/Severity", "value_map": { "CRITICAL": "critical", "HIGH": "high" }, "default": "info" }, "state": { "default": "new" } } }));
    let tv = rows_of("security.findings@1", &scanner, json!({ "Results": [{ "Vulnerabilities": [{ "VulnerabilityID": "1001", "Title": "Heap overflow", "Severity": "CRITICAL" }] }, { "Target": "clean" }] }));
    let mo = rows_of("security.findings@1", &op_projection(&monitor_cli(), "security.findings@1"), json!({ "data": [{ "id": "1001", "title": "Heap overflow", "level": "fatal", "status": "unresolved", "lastSeen": "t" }], "hasMore": false }));
    assert_eq!(tv, mo);
    // The other six: two shapes each, money in minor units, UTC, nulls.
    let pairs: Vec<(&str, Value, Value, Value, Value)> = vec![
        (
            "crm.pipeline@1",
            json!({ "items": "/deals", "id": "/id", "fields": { "title": "/name", "stage_id": "/stage", "amount_minor": "/cents", "currency": "/ccy" } }),
            json!({ "deals": [{ "id": 7, "name": "Acme", "stage": "s:won", "cents": 125000, "ccy": "EUR" }, { "id": 8, "name": "Beta", "stage": "s:lead" }] }),
            json!({ "items": "/data/*/attributes", "id": "/key", "fields": { "title": "/title", "stage_id": "/pipeline/stage", "amount_minor": { "pointer": "/value/minor" }, "currency": { "pointer": "/value/currency" } } }),
            json!({ "data": [{ "attributes": { "key": "7", "title": "Acme", "pipeline": { "stage": "s:won" }, "value": { "minor": "125000", "currency": "EUR" } } }, { "attributes": { "key": "8", "title": "Beta", "pipeline": { "stage": "s:lead" }, "value": null } }] }),
        ),
        (
            "accounting.ledger@1",
            json!({ "items": "", "id": "/id", "fields": { "posted_on": "/date", "account_ref": "/account", "amount_minor": "/amount", "currency": "/cur" } }),
            json!([{ "id": "e1", "date": "2026-12-01", "account": "acct:1", "amount": -1250, "cur": "EUR" }]),
            json!({ "items": "/Rows/Row", "id": "/Id", "fields": { "posted_on": "/TxnDate", "account_ref": "/Account/Ref", "amount_minor": "/AmountMinor", "currency": { "pointer": "/Ccy", "default": "EUR" } } }),
            json!({ "Rows": { "Row": [{ "Id": "e1", "TxnDate": "2026-12-01", "Account": { "Ref": "acct:1" }, "AmountMinor": "-1250" }] } }),
        ),
        (
            "storage.table@1",
            json!({ "items": "", "id": "/id", "fields": { "cells": "/cells" } }),
            json!([{ "id": "r1", "cells": { "a": 1, "b": "x" } }]),
            json!({ "items": "/records", "id": "/rid", "fields": { "cells": "/fields" } }),
            json!({ "records": [{ "rid": "r1", "fields": { "a": 1, "b": "x" } }] }),
        ),
        (
            "storage.kv@1",
            json!({ "items": "", "id": "/id", "fields": { "key": "/key", "value": "/value" } }),
            json!([{ "id": "k1", "key": "theme", "value": { "dark": true } }]),
            json!({ "items": "/entries", "id": "/name", "fields": { "key": "/label", "value": "/data" } }),
            json!({ "entries": [{ "name": "k1", "label": "theme", "data": { "dark": true } }] }),
        ),
        (
            "media.assets@1",
            json!({ "items": "", "id": "/id", "fields": { "title": "/name", "mime": "/mimeType", "preview_ref": "/thumb" } }),
            json!([{ "id": "f1", "name": "Logo", "mimeType": "image/png" }]),
            json!({ "items": "/files", "id": "/fileId", "fields": { "title": "/title", "mime": { "pointer": "/type", "value_map": { "PNG": "image/png" } } } }),
            json!({ "files": [{ "fileId": "f1", "title": "Logo", "type": "PNG" }] }),
        ),
        (
            "comms.inbox@1",
            json!({ "items": "", "id": "/id", "fields": { "subject": "/subject", "received_at": "/date", "state": { "pointer": "/seen", "value_map": { "true": "read", "false": "unread" } } } }),
            json!([{ "id": "m1", "subject": "Hi", "date": "2026-12-19T10:00:00Z", "seen": false }]),
            json!({ "items": "/messages", "id": "/uid", "fields": { "subject": "/headers/subject", "received_at": "/receivedUtc", "state": { "pointer": "/flags/state", "value_map": { "NEW": "unread" }, "default": "unread" } } }),
            json!({ "messages": [{ "uid": "m1", "headers": { "subject": "Hi" }, "receivedUtc": "2026-12-19T10:00:00Z", "flags": {} }] }),
        ),
    ];
    let mut covered = vec!["work.items@1", "security.findings@1"];
    for (contract, pa, a, pb, b) in pairs {
        let (ra, rb) = (rows_of(contract, &projection(pa), a), rows_of(contract, &projection(pb), b));
        assert_eq!(ra, rb, "{contract}");
        assert!(!ra.is_empty());
        covered.push(contract);
    }
    covered.sort();
    let mut all: Vec<&str> = STARTER_CONTRACTS.iter().map(|s| s.contract).collect();
    all.sort();
    assert_eq!(covered, all, "two shapes for every starter contract");
    // Money never as a float; a local time never as UTC; atomically refused.
    let spec = contract_spec("accounting.ledger@1").unwrap();
    let p = projection(json!({ "items": "", "id": "/id", "fields": { "posted_on": "/date", "account_ref": "/a", "amount_minor": "/amt", "currency": "/c" } }));
    for bad in [json!([{ "id": "e1", "date": "2026-12-01", "a": "x", "amt": 12.5, "c": "EUR" }, { "id": "e2", "date": "2026-12-01", "a": "x", "amt": 1, "c": "EUR" }]), json!([{ "id": "e1", "date": "01/12/2026", "a": "x", "amt": 1, "c": "EUR" }])] {
        assert!(adapter::project_list(spec, &p, &AdapterOutput::Text(bad.to_string())).is_err(), "{bad}");
    }
    let inbox = contract_spec("comms.inbox@1").unwrap();
    let p = projection(json!({ "items": "", "id": "/id", "fields": { "subject": "/s", "received_at": "/t", "state": { "default": "read" } } }));
    assert!(adapter::project_list(inbox, &p, &AdapterOutput::Text(json!([{ "id": "m", "s": "x", "t": "2026-12-19T10:00:00+01:00" }]).to_string())).is_err());
    // Oversized: one row past its bytes refuses the page.
    let kv = contract_spec("storage.kv@1").unwrap();
    let p = projection(json!({ "items": "", "id": "/id", "fields": { "key": "/k", "value": "/v" } }));
    let big = json!([{ "id": "a", "k": "x", "v": 1 }, { "id": "b", "k": "y", "v": "z".repeat(70 * 1024) }]);
    assert!(adapter::project_list(kv, &p, &AdapterOutput::Text(big.to_string())).is_err());
}

// -------------------------------------------------------- 3. Boundaries

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn boundaries_a_view_sees_an_integration_only_where_its_own_place_is_given_it() {
    let mut w = world("vc-conformance-boundaries").await;
    let launch = w.launch.clone();
    connect(&mut w, "github", "admin", json!({ "kind": "project", "project": launch }), "standard").await;
    let other = w.other.clone();
    let on_launch = publish(&mut w, Some(&launch), "work", "read_write");
    let on_other = publish(&mut w, Some(&other), "work", "read_write");
    let on_home = publish(&mut w, None, "work", "read_write");

    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": on_launch }));
    let gh = choice_labelled(&listed, "GitHub").expect("given to its project");
    assert_eq!(gh["modes"], json!(["read_only", "read_write"]), "{listed}");
    assert_eq!(gh["source"], "integration");
    assert!(!listed.to_string().contains("ipf_") || listed.to_string().contains("step_up"), "no profile id unless a step-up names it: {listed}");
    // One that provides the contract and is held back is never offered to
    // connect; one that is not held back is.
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", built_in("github")), entry("quickbooks", tracker_cli()), entry(TRACKER, tracker_cli())]));
    assert!(is_hidden_built_in("quickbooks"));
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": on_launch }));
    let connectable: Vec<&str> = slot(&listed)["connectable"].as_array().unwrap().iter().map(|c| c["integration"].as_str().unwrap()).collect();
    assert_eq!(connectable, [TRACKER], "the tracker provides the contract and serves nothing here yet");
    // Another project, and Home, are given nothing: no choice at all.
    for page in [&on_other, &on_home] {
        let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
        assert!(choice_labelled(&listed, "GitHub").is_none(), "{listed}");
    }
    // Another member who sees a Home View sees no integration Home is not
    // given, and none of Ana's bindings.
    let seen = read(&mut w.bea, "view_contract.bindings_list", json!({ "page": on_home }));
    assert!(choice_labelled(&seen, "GitHub").is_none() && slot(&seen)["bound"].is_null(), "{seen}");

    let lease = bound(&mut w, &on_launch, "GitHub", "read_write").await;
    assert_eq!(ids(&list(&mut w.ana, &lease)), ["I_kwDOa1", "I_kwDOa2", "I_kwDOa3"]);
    // A lease is its member's alone.
    let theirs = w.bea.ask(json!({ "do": "read", "name": "view_contract.read", "args": { "lease": lease, "slot": "tasks", "op": "list", "input": {} } }));
    assert_eq!(theirs["result"]["code"], "unavailable", "{theirs}");

    // The grant dropped to read-only: the slot reads, never writes.
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": w.launch }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "read_only" }));
    let lease = {
        let v = version(&w.hub, &on_launch).await;
        read(&mut w.ana, "view_contract.open", json!({ "page": on_launch, "version": v }))["lease"].as_str().unwrap().to_owned()
    };
    let before = w.offline.calls().len();
    assert_eq!(code(&prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", "2026-12-01T10:00:00Z")), "denied", "a tier drop never writes");
    assert_eq!(w.offline.writes(), 0);
    let _ = before;

    // Access taken away: zero data, zero runs.
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": w.launch }, "integration_id": "github", "all_profiles": false, "max_capability_tier": "read_only", "profiles": [] }));
    let runs = w.offline.calls().len();
    let lease = {
        let v = version(&w.hub, &on_launch).await;
        read(&mut w.ana, "view_contract.open", json!({ "page": on_launch, "version": v }))["lease"].as_str().unwrap().to_owned()
    };
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    assert_eq!(w.offline.calls().len(), runs, "nothing ran for a place given nothing");

    // Adapter digest drift: the slot reads unbound until bound again.
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": w.launch }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let lease = bound(&mut w, &on_launch, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);
    let mut drifted = built_in("github");
    drifted["adapters"]["work.items@1"]["version"] = json!("1.0.1");
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", drifted), entry(TRACKER, tracker_cli())]));
    let runs = w.offline.calls().len();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable", "the old lease reads nothing");
    let v = version(&w.hub, &on_launch).await;
    let opened = read(&mut w.ana, "view_contract.open", json!({ "page": on_launch, "version": v }));
    assert_eq!(opened["slots"][0]["bound"], false, "a changed adapter reads unbound: {opened}");
    assert_eq!(w.offline.calls().len(), runs);

    // The machine revoked: the integration serves nothing.
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", built_in("github")), entry(TRACKER, tracker_cli())]));
    let lease = bound(&mut w, &on_launch, "GitHub", "read_write").await;
    w.ana.done("node.revoke", json!({ "node": w.studio }));
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": on_launch }));
    assert!(choice_labelled(&listed, "GitHub").is_none(), "{listed}");
}

impl World {
    async fn hub_owner(&self) -> MemberId {
        self.hub.record.read(|store| Ok(store.all::<Member>()?.into_iter().find(|m| m.role == MemberRole::Owner).map(|m| m.id))).await.unwrap().unwrap()
    }
}

// --------------------------------------------------------- 4. Execution

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn execution_runs_the_manifests_words_alone_and_nothing_unprojected_crosses() {
    let mut w = world("vc-conformance-execution").await;
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let rows = list(&mut w.ana, &lease);
    assert!(!rows.to_string().contains(CANARY), "a key the projection does not name never crosses: {rows}");
    assert_eq!(rows["data"]["items"][1]["state"], "done");
    let calls = w.offline.calls();
    let AdapterCall::Cli { integration, host, run, writes, .. } = &calls[0] else { panic!("{calls:?}") };
    assert_eq!((integration.as_str(), host, *writes), ("github", &w.studio, false));
    assert_eq!(run.argv, ["search", "issues", "--assignee", "@me", "--limit", "500", "--json", "id,title,state,updatedAt"]);
    assert_eq!(run.env_defaults.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
    assert!(run.proxied, "a View is a caller from elsewhere: confined on the hosting machine");

    // A write's inputs reach their argv as single words, prefixed.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", "2026-12-01T10:00:00Z");
    assert_eq!((p["decision"].as_str(), p["before"]["state"].as_str(), p["after"]["state"].as_str()), (Some("host_confirm"), Some("open"), Some("done")), "{p}");
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!((done["ok"].clone(), done["data"]["state"].clone(), done["rev"].clone()), (json!(true), json!("done"), json!("2026-12-02T10:00:00Z")), "{done}");
    let argv = Offline::argv(w.offline.calls().iter().rev().find(|c| c.writes()).unwrap());
    assert_eq!(&argv[..2], ["api", "graphql"]);
    assert!(argv.contains(&"id=I_kwDOa1".to_owned()) && argv.contains(&"state=CLOSED".to_owned()), "{argv:?}");

    // Injection: refused before anything runs.
    let runs = w.offline.calls().len();
    for bad in ["--repo=evil", "a;rm -rf", "../../etc/passwd", "x\ny", "$(id)"] {
        let got = prepare(&mut w.ana, &lease, bad, "done", "k-bad", "2026-12-02T10:00:00Z");
        assert_eq!(code(&got), "invalid", "{bad}: {got}");
    }
    // A state the provider has no word for: refused, not guessed.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa3", "blocked", "k-blocked", "2026-12-01T10:00:00Z");
    assert_eq!(code(&p), "invalid", "refused at prepare, before any sheet or ask: {p}");
    assert_eq!(w.offline.writes(), 1, "no injected or unmappable write ran");
    assert!(w.offline.calls().len() >= runs);
}

// ----------------------------------------------------------- 5. Effects

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_no_write_without_a_live_confirmed_intent_and_gated_ones_wait_on_their_ask() {
    let mut w = world("vc-conformance-effects").await;
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";

    // `view_contract.write` never runs anything.
    let direct = read(&mut w.ana, "view_contract.write", json!({ "lease": lease, "slot": "tasks", "op": "set_state", "input": { "id": "I_kwDOa1", "state": "done" }, "key": "k0", "expected_rev": rev }));
    assert_eq!(direct, json!({ "ok": false, "code": "confirmation_required" }));
    // Forged, wrong member, wrong lease, cancelled, expired: zero writes.
    assert_eq!(code(&commit(&mut w.ana, &lease, &json!("vci_00000000000000000000000000000000"), "approve")), "denied");
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", rev);
    let theirs = w.bea.ask(json!({ "do": "read", "name": "view_contract.commit", "args": { "lease": lease, "intent": p["intent"], "decision": "approve" } }));
    assert_eq!(theirs["result"]["code"], "denied", "{theirs}");
    assert_eq!(code(&commit(&mut w.ana, "vcl_not_this_one", &p["intent"], "approve")), "denied");
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "cancel")), "denied");
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied", "cancelled: never taken");
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k2", rev);
    w.clock.advance(6 * 60 * 1000);
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied", "expired");
    assert_eq!(w.offline.writes(), 0);

    // One valid write; the same key and input answer as before, once.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k3", rev);
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied", "an intent runs once");
    let again = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k3", rev);
    assert_eq!((again["already_settled"].clone(), again["result"].clone()), (json!(true), done.clone()));
    assert_eq!(code(&prepare(&mut w.ana, &lease, "I_kwDOa1", "open", "k3", rev)), "conflict", "same key, another input");
    assert_eq!(code(&prepare(&mut w.ana, &lease, "I_kwDOa1", "open", "k4", rev)), "conflict", "a stale revision");
    assert_eq!(w.offline.writes(), 1);

    // Ambiguous: it may have run, so never said as not done.
    *w.offline.fail_writes.lock().unwrap() = Some(ExecFailure::Ambiguous);
    let p = prepare(&mut w.ana, &lease, "I_kwDOa3", "done", "k5", rev);
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "unknown_outcome");
    let replay = prepare(&mut w.ana, &lease, "I_kwDOa3", "done", "k5", rev);
    assert_eq!((replay["already_settled"].clone(), replay["result"]["code"].clone()), (json!(true), json!("unknown_outcome")), "never replayed blindly: {replay}");
    *w.offline.fail_writes.lock().unwrap() = None;

    // The workspace asks first: denied.
    w.ana.done("workspace.set_asks_first", json!({ "asks_first": "commands" }));
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&prepare(&mut w.ana, &lease, "I_kwDOa3", "open", "k6", "x")), "denied");
    w.ana.done("workspace.set_asks_first", json!({ "asks_first": "nothing" }));

    // A gated write: the hub's one-use Inbox Ask, answered yes by the member.
    let mut gated = built_in("github");
    gated["adapters"]["work.items@1"]["ops"]["set_state"]["effect_override"] = json!("external");
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", gated), entry(TRACKER, tracker_cli())]));
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let writes = w.offline.writes();
    let p = prepare(&mut w.ana, &lease, "I_kwDOa2", "open", "k7", "2026-12-01T10:00:00Z");
    assert_eq!((p["decision"].as_str(), p["effect"].as_str()), (Some("inbox_ask"), Some("external")), "{p}");
    let ask = p["ask"].as_str().unwrap().to_owned();
    let row = {
        let id = ask.clone();
        w.hub.record.read(move |store| store.find::<Ask>(&id)).await.unwrap().unwrap()
    };
    assert_eq!(row.raised.by, Actor::Hub, "raised by the hub itself");
    let waiting = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!((waiting["code"].clone(), waiting["pending"].clone()), (json!("confirmation_required"), json!(true)));
    assert_eq!(w.offline.writes(), writes, "nothing runs while it waits");
    w.ana.done("ask.answer", json!({ "ask": ask, "part": "confirm", "value": { "kind": "yes" } }));
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(w.offline.writes(), writes + 1);
    // Its Ask used once: a second commit runs nothing. It reads
    // `unknown_outcome`, never `denied`: an Inbox write once taken may have
    // been resumed and run from another device of the member's, so a commit
    // never says a write that ran was refused.
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "unknown_outcome", "the ask is used once");
    assert_eq!(w.offline.writes(), writes + 1);
    // Answered no: denied, nothing runs.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa2", "done", "k8", "2026-12-02T10:00:00Z");
    w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "no" } }));
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied");
    assert_eq!(w.offline.writes(), writes + 1);
}

// ---------------------------------------------------------- 6. Delivery

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delivery_a_late_answer_after_a_swap_is_dropped_and_rate_limits_say_when() {
    let mut w = world("vc-conformance-delivery").await;
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    connect(&mut w, TRACKER, "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;

    // Five reads at once: the lease's in-flight cap answers the rest.
    *w.offline.list_delay.lock().unwrap() = Duration::from_millis(800);
    let (socket, owner, key) = (w.hub.config.socket.clone(), w.hub_owner().await.to_string(), w.hub.keys.local_key().to_string());
    let reads: Vec<_> = (0..6)
        .map(|_| {
            let (socket, owner, key, lease) = (socket.clone(), owner.clone(), key.clone(), lease.clone());
            std::thread::spawn(move || {
                let mut c = Client::connect(&socket, json!({ "kind": "member", "member": owner, "key": key }));
                c.ask(json!({ "do": "read", "name": "view_contract.read", "args": { "lease": lease, "slot": "tasks", "op": "list", "input": {} } }))["result"].clone()
            })
        })
        .collect();
    let answers = tokio::task::spawn_blocking(move || reads.into_iter().map(|r| r.join().unwrap()).collect::<Vec<Value>>()).await.unwrap();
    assert!(answers.iter().any(|a| a["code"] == "rate_limited" && a["retry_after_ms"].as_u64().is_some()), "{answers:?}");

    // A read of GitHub held in flight while the slot is bound to the tracker.
    let held_lease = lease.clone();
    let (s2, o2, k2) = (socket.clone(), owner.clone(), key.clone());
    let late = std::thread::spawn(move || {
        let mut c = Client::connect(&s2, json!({ "kind": "member", "member": o2, "key": k2 }));
        c.ask(json!({ "do": "read", "name": "view_contract.read", "args": { "lease": held_lease, "slot": "tasks", "op": "list", "input": {} } }))["result"].clone()
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let tracker = bound(&mut w, &page, "Issue Tracker", "read_write").await;
    let late = tokio::task::spawn_blocking(move || late.join().unwrap()).await.unwrap();
    assert_eq!(late, json!({ "ok": false, "code": "unavailable", "lease_gone": true }), "never a stale row from the provider swapped out");
    *w.offline.list_delay.lock().unwrap() = Duration::ZERO;
    let rows = list(&mut w.ana, &tracker);
    assert_eq!(ids(&rows), ["ENG-1", "ENG-2", "ENG-3"]);
    assert_eq!(rows["data"]["items"][2]["state"], "in_progress");

    // A provider with no JSON answer to a write: the contract's own row,
    // and its rev unknown until listed again.
    let p = prepare(&mut w.ana, &tracker, "ENG-1", "done", "kl", "2026-12-01T09:00:00Z");
    let done = commit(&mut w.ana, &tracker, &p["intent"], "approve");
    assert_eq!((done["ok"].clone(), done["data"]["state"].clone()), (json!(true), json!("done")), "{done}");
    assert_eq!(list(&mut w.ana, &tracker)["data"]["items"][0]["rev"], "2026-12-02T09:00:00Z");
}

// --------------------------------------------------------- 7. Lifecycle

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lifecycle_removal_disconnect_and_archive_let_leases_go_and_restore_nothing() {
    let mut w = world("vc-conformance-lifecycle").await;
    let profile = connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);

    // The profile removed: the lease goes, and a new profile is not the old.
    w.ana.done("integration.profile_remove", json!({ "profile": profile }));
    let gone = list(&mut w.ana, &lease);
    assert_eq!((gone["code"].clone(), gone["lease_gone"].clone()), (json!("unavailable"), json!(true)), "{gone}");
    let signed = w.ana.created("integration.profile_add", json!({ "integration_id": "github", "name": "Work", "slug": "work", "account_label": "octo", "capability_tier": "admin" }));
    common::signed_in(&w.hub, &signed).await;
    let v = version(&w.hub, &page).await;
    let reopened = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }));
    let lease = reopened["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable", "a profile added again restores no binding");

    // Bound again, then disconnected: nothing serves it, nothing runs.
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);
    let connection = w.hub.record.read(|store| Ok(store.all::<IntegrationConnectionRow>()?.into_iter().find(|c| c.integration_id == "github").map(|c| c.id))).await.unwrap().unwrap();
    w.ana.done("integration.disconnect", json!({ "connection": connection }));
    let runs = w.offline.calls().len();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    assert_eq!(w.offline.calls().len(), runs);
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    let connectable: Vec<&str> = slot(&listed)["connectable"].as_array().unwrap().iter().map(|c| c["integration"].as_str().unwrap()).collect();
    assert!(connectable.contains(&"github"), "offered to connect again, never restored: {listed}");

    // Archived: its leases go.
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    w.ana.done("sidebar_page.archive", json!({ "page": page }));
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
}

/// A Git account moved onto the profile a View reads, its address on another
/// port: the profile is not checked yet there, so the lease goes. The place was
/// given the profile by name already, so the move changes no access and its own
/// event alone says it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lifecycle_a_git_account_moved_onto_the_profile_lets_its_lease_go() {
    let mut w = world("vc-conformance-git-moved").await;
    let profile = connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    w.ana.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard", "profiles": [{ "profile": profile, "max_capability_tier": "standard" }] }));
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);

    let before = w.hub.record.read(|store| store.last_seq()).await.unwrap();
    w.ana.done("git_account.add", json!({ "forge": "github", "host": "github.com", "base_url": "https://github.com:8443", "login": "octo", "sign_in": { "kind": "cli", "node": w.studio } }));
    let (moved, access) = w.hub.record.read(move |store| Ok((store.events_of_kind_after(EventKind::IntegrationGitMigrated, before, 10)?, store.events_of_kind_after(EventKind::IntegrationAccessSet, before, 10)?))).await.unwrap();
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!((&moved[0].detail["profile"], &moved[0].detail["onto_existing"], &moved[0].detail["changed"]), (&json!(profile), &json!(true), &json!(["git", "auth_state"])));
    assert!(access.is_empty(), "the premise: no access changed: {access:?}");

    let gone = list(&mut w.ana, &lease);
    assert_eq!((gone["code"].clone(), gone["lease_gone"].clone()), (json!("unavailable"), json!(true)), "{gone}");
}

// ------------------------------------------- 3. Boundaries (walls, more)

fn connection_of(hub_rows: Vec<IntegrationConnectionRow>, integration: &str) -> IntegrationConnectionId {
    hub_rows.into_iter().find(|c| c.integration_id == integration).map(|c| c.id).unwrap()
}

async fn connections(hub: &Hub) -> Vec<IntegrationConnectionRow> {
    hub.record.read(|store| store.all::<IntegrationConnectionRow>()).await.unwrap()
}

fn integration_labels(listed: &Value) -> Vec<String> {
    slot(listed)["choices"].as_array().unwrap().iter().filter(|c| c["source"] == "integration").map(|c| c["label"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn boundaries_vaults_walls_allow_once_spoofs_and_the_owners_proxy_say() {
    let mut w = world("vc-conformance-walls").await;
    let mut catalog = vec![entry("github", built_in("github")), entry(TRACKER, tracker_cli()), entry(MONITOR, monitor_cli())];
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of(catalog.drain(..)));
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let home = publish(&mut w, None, "work", "read_write");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": home }));
    assert_eq!(integration_labels(&listed), ["GitHub \u{b7} Work"]);

    // A forged choice token, and Ana's token in Bea's hands: refused.
    let forged = w.ana.ask(json!({ "do": "read", "name": "view_contract.bind", "args": { "page": home, "slot": "tasks", "choice": "ch_000000000000000000000000", "mode": "read_only" } }));
    assert_eq!(forged["ok"], false, "{forged}");
    let anas = choice_labelled(&listed, "GitHub").unwrap()["choice"].clone();
    let borrowed = w.bea.ask(json!({ "do": "read", "name": "view_contract.bind", "args": { "page": home, "slot": "tasks", "choice": anas, "mode": "read_only" } }));
    assert_eq!(borrowed["ok"], false, "a choice is its member's alone: {borrowed}");
    // A thread is never the host: the typed port refuses it by name.
    let thread: ThreadId = w.ana.created("thread.create", json!({ "project": w.launch, "title": "An agent" })).parse().unwrap();
    let mut agent = connect_thread(&w.hub, &thread, 1_900_000_000_000);
    for name in ["view_contract.bindings_list", "view_contract.open", "view_contract.prepare", "view_contract.commit"] {
        let tried = agent.ask(json!({ "do": "read", "name": name, "args": { "page": home } }));
        assert_eq!(tried["ok"], false, "{name}: {tried}");
    }

    // The vault locked: nothing serves, nothing runs.
    let lease = bound(&mut w, &home, "GitHub", "read_write").await;
    let github = connection_of(connections(&w.hub).await, "github");
    w.ana.done("integration.update", json!({ "connection": github, "vault": { "state": "locked" } }));
    let runs = w.offline.calls().len();
    let v = version(&w.hub, &home).await;
    let lease_locked = read(&mut w.ana, "view_contract.open", json!({ "page": home, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&list(&mut w.ana, &lease_locked)), "unavailable");
    assert!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": home }))).is_empty());
    assert_eq!(w.offline.calls().len(), runs, "a locked vault runs nothing");
    let _ = lease;
    w.ana.done("integration.update", json!({ "connection": github, "vault": { "state": "unlocked" } }));
    assert_eq!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": home }))), ["GitHub \u{b7} Work"]);

    // m9 (1): a View bound on Home's grant and moved into a sealed
    // compartment's project fails closed: its lease goes (`unavailable`),
    // its slot reads unbound there, no integration is offered and nothing
    // runs. What this proves is the move: a move always unbinds and lets
    // its leases go (M-D), and Home's grant reaches no project's work,
    // sealed or not. The unsealed control right after ends the same; the
    // seal's own say is part (2)'s.
    let moving = publish(&mut w, None, "moving", "read_write");
    let lease = bound(&mut w, &moving, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true, "served on Home");
    let sealed: CompartmentId = w.ana.created("compartment.create", json!({ "name": "Client", "sealed": true })).parse().unwrap();
    w.ana.done("project.set_compartment", json!({ "project": w.other, "compartment": sealed }));
    w.ana.done("sidebar_page.update_meta", json!({ "page": moving, "project": w.other }));
    let runs = w.offline.calls().len();
    let gone = list(&mut w.ana, &lease);
    assert_eq!(code(&gone), "unavailable", "the old lease fails closed: {gone}");
    let v = version(&w.hub, &moving).await;
    let reopened = read(&mut w.ana, "view_contract.open", json!({ "page": moving, "version": v }));
    assert_eq!(reopened["slots"][0]["bound"], false, "the slot is unbound behind the wall: {reopened}");
    let behind = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": moving }));
    assert!(integration_labels(&behind).is_empty() && slot(&behind)["bound"].is_null(), "Home's grant never reaches the sealed project: {behind}");
    assert_eq!(w.offline.calls().len(), runs, "nothing ran across the wall");
    let other = w.other.clone();
    let walled = publish(&mut w, Some(&other), "work", "read_write");
    assert!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": walled }))).is_empty());
    // The unsealed control: moved into a project in no compartment, the
    // same outcome, so none of (1)'s refusals is the seal's.
    let open_place = ProjectId::parse(&w.ana.created("project.create", json!({ "name": "Open" }))).unwrap();
    let moving_open = publish(&mut w, None, "elsewhere", "read_write");
    let lease_open = bound(&mut w, &moving_open, "GitHub", "read_write").await;
    w.ana.done("sidebar_page.update_meta", json!({ "page": moving_open, "project": open_place }));
    assert_eq!(code(&list(&mut w.ana, &lease_open)), "unavailable", "unsealed: the old lease goes all the same");
    let open_listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": moving_open }));
    assert!(integration_labels(&open_listed).is_empty() && slot(&open_listed)["bound"].is_null(), "unsealed: Home's grant reaches no project either: {open_listed}");

    // m9 (2): the seal's own say. A project given GitHub of its own keeps
    // it once sealed and is served behind its wall (the one check here
    // that turns on the seal). Around it: a thread of another project
    // reads nothing of its store, refused as one not there (a thread
    // reads its own project's store alone, walls or not: the unsealed
    // `Open` project is refused alike), and a project given nothing sees
    // none of its grant.
    let vault = ProjectId::parse(&w.ana.created("project.create", json!({ "name": "Vault" }))).unwrap();
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": vault }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let in_vault = publish(&mut w, Some(&vault), "work", "read_write");
    assert_eq!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": in_vault }))), ["GitHub \u{b7} Work"], "its own grant, before the seal");
    w.ana.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    assert_eq!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": in_vault }))), ["GitHub \u{b7} Work"], "its own grant holds behind its own wall");
    let lease = bound(&mut w, &in_vault, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true, "served behind the wall");
    let across = agent.ask(json!({ "do": "read", "name": "sidebar_page.contract_store_list", "args": { "project": vault, "contract": "work.items@1" } }));
    assert_eq!(across["ok"], false, "a thread outside the wall: {across}");
    assert!(across.to_string().contains("does not exist"), "refused as not found, never as there: {across}");
    let unsealed = agent.ask(json!({ "do": "read", "name": "sidebar_page.contract_store_list", "args": { "project": open_place, "contract": "work.items@1" } }));
    assert!(unsealed["ok"] == false && unsealed.to_string().contains("does not exist"), "an unsealed other project's store is refused alike: {unsealed}");
    let own = agent.ask(json!({ "do": "read", "name": "sidebar_page.contract_store_list", "args": { "contract": "work.items@1" } }));
    assert_eq!(own["ok"], true, "its own project's store: {own}");
    let launch = w.launch.clone();
    let probe = publish(&mut w, Some(&launch), "probe", "read_write");
    assert!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": probe }))).is_empty(), "Launch is given nothing: the Vault's grant never reaches it");

    // An Allow once given to one of the project's threads: never a View's.
    let launch = w.launch.clone();
    let on_launch = publish(&mut w, Some(&launch), "work", "read_write");
    let asked: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.integration_request_access", "args": { "thread": thread, "integration_id": "github", "all_profiles": true, "requested_tier": "standard", "reason": "to read the tasks" } })).unwrap();
    let made = w.hub.record.hub("vc-allow-once-request", asked).await.unwrap();
    let request = match made.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    w.ana.done("integration.resolve_access_request", json!({ "request": request, "decision": "allow_once" }));
    assert!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": on_launch }))).is_empty(), "Allow once is a thread's, never a View's");

    // A connected integration is reachable from other machines by default
    // (#26009): a View (a caller from elsewhere) is given the monitor, whose
    // connection says nothing, and loses it only when the owner turns it
    // off there; it comes back when the owner turns it on again.
    connect(&mut w, MONITOR, "admin", json!({ "kind": "home" }), "standard").await;
    let findings = SidebarPageId::parse(&id_in(&w.ana.done("sidebar_page.upsert", json!({ "slug": "findings", "title": "Findings", "html": VIEW, "home": true, "contracts": [{ "slot": "tasks", "contract": "security.findings@1", "mode": "read_only" }] })), "spg_")).unwrap();
    let monitor_listed = |w: &mut World| read(&mut w.ana, "view_contract.bindings_list", json!({ "page": findings }));
    let listed = monitor_listed(&mut w);
    assert_eq!(integration_labels(&listed), ["Error Monitor \u{b7} Work"], "reachable by default: {listed}");
    assert!(slot(&listed)["connectable"].as_array().unwrap().is_empty(), "connected already: never offered to connect again: {listed}");
    let monitor = connection_of(connections(&w.hub).await, MONITOR);
    w.ana.done("integration.update", json!({ "connection": monitor, "proxy_allowed": false }));
    let listed = monitor_listed(&mut w);
    assert!(integration_labels(&listed).is_empty(), "the owner kept it to its machine: {listed}");
    assert!(slot(&listed)["connectable"].as_array().unwrap().is_empty(), "still connected: never offered to connect again: {listed}");
    w.ana.done("integration.update", json!({ "connection": monitor, "proxy_allowed": true }));
    assert_eq!(integration_labels(&monitor_listed(&mut w)), ["Error Monitor \u{b7} Work"], "turned on again");
    // And GitHub turned off for other machines by the owner: gone.
    w.ana.done("integration.update", json!({ "connection": github, "proxy_allowed": false }));
    assert!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": home }))).is_empty());
}

// ------------------------------------------- 4. Execution (paths, levels)

fn media_adapter(raw: &mut Value) {
    raw["provides"] = json!(["media.assets@1"]);
    raw["adapters"] = json!({ "media.assets@1": {
        "version": "1.0.0", "mode": "read_write",
        "ops": {
            "list": { "kind": "cli", "argv": ["search", "issues", "--assignee", "@me", "--limit", "500", "--json", "id,title,state,updatedAt"], "result": { "items": "", "id": "/id", "rev": "/updatedAt", "fields": { "title": "/title", "mime": { "default": "text/plain" } } } },
            "rename": { "kind": "cli", "argv": ["api", "graphql", "-f", { "arg": "/id", "as": "id", "prefix": "id=" }, "-f", { "arg": "/title", "as": "text" }], "result": {} }
        }
    } });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn execution_text_inputs_stay_in_the_run_folder_levels_clamp_and_mcp_waits() {
    let mut w = world("vc-conformance-paths").await;
    let mut media = built_in("github");
    media_adapter(&mut media);
    let mut mcp = built_in("perplexity");
    mcp["provides"] = json!(["work.items@1"]);
    mcp["adapters"] = json!({ "work.items@1": { "version": "1.0.0", "mode": "read_only", "ops": { "list": { "kind": "mcp", "server": "default", "tool": "search", "tool_schema_sha256": format!("sha256:{}", "a".repeat(64)), "result": { "items": "/items", "id": "/id", "fields": { "title": "/t", "state": { "default": "open" } } } } } } });
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", media), entry(TRACKER, tracker_cli()), entry("perplexity", mcp)]));
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let assets = SidebarPageId::parse(&id_in(&w.ana.done("sidebar_page.upsert", json!({ "slug": "assets", "title": "Assets", "html": VIEW, "home": true, "contracts": [{ "slot": "tasks", "contract": "media.assets@1", "mode": "read_write" }] })), "spg_")).unwrap();
    let lease = bound(&mut w, &assets, "GitHub", "read_write").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);
    let rename = |client: &mut Client, title: &str, key: &str| read(client, "view_contract.prepare", json!({ "lease": lease, "slot": "tasks", "op": "rename", "input": { "id": "I_kwDOa1", "title": title }, "key": key, "expected_rev": "2026-12-01T10:00:00Z" }));
    for (n, bad) in ["../../etc/passwd", "/etc/passwd", "${HOME:-/etc}/passwd", "fileb:///etc/hosts", "file:///dev/stdin"].iter().enumerate() {
        let got = rename(&mut w.ana, bad, &format!("k-path-{n}"));
        assert_eq!(code(&got), "invalid", "{bad}: {got}");
    }
    assert_eq!(w.offline.writes(), 0, "no path escaped to a run");
    let fine = rename(&mut w.ana, "Logo v2", "k-fine");
    assert_eq!(fine["decision"], "host_confirm", "{fine}");
    let done = commit(&mut w.ana, &lease, &fine["intent"], "approve");
    assert_eq!(done["ok"], true, "{done}");
    assert!(done.get("rev").is_none_or(Value::is_null), "no revision said: never an empty one: {done}");
    let AdapterCall::Cli { run, .. } = w.offline.calls().into_iter().rev().find(|c| c.writes()).unwrap() else { panic!() };
    assert!(run.proxied && run.argv.contains(&"Logo v2".to_owned()), "{:?}", run.argv);
    assert!(run.disallow_stdin, "given no standard input at any level, it may not name one");

    // F3 follow-up: an MCP-backed adapter not connected yet is offered to
    // connect (the hub runs MCP tools for Views now); never as a source.
    let work = publish(&mut w, None, "work", "read_write");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": work }));
    let connectable: Vec<&str> = slot(&listed)["connectable"].as_array().unwrap().iter().map(|c| c["integration"].as_str().unwrap()).collect();
    assert!(connectable.contains(&"perplexity"), "{listed}");
    let perplexity = label_of("perplexity", &built_in("perplexity"));
    assert!(choice_labelled(&listed, &perplexity).is_none(), "not connected: no source: {listed}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn execution_a_proxy_max_tier_holds_a_views_grant_down() {
    let mut w = world("vc-conformance-clamp").await;
    let mut held = built_in("github");
    held["runtime"]["proxy_max_tier"] = json!("read_only");
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", held)]));
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "admin").await;
    let page = publish(&mut w, None, "work", "read_write");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert_eq!(choice_labelled(&listed, "GitHub").unwrap()["modes"], json!(["read_only"]), "an admin grant, held to read-only from elsewhere: {listed}");
}

// ------------------------------------------ 5. Effects (whose yes counts)

fn gated(w: &World) {
    let mut gated = built_in("github");
    gated["adapters"]["work.items@1"]["ops"]["set_state"]["requires_ask"] = json!(true);
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", gated)]));
}

fn ask_state(member: &mut Client, ask: &Value) -> String {
    member.ask_row(ask.as_str().unwrap())["state"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_only_the_members_own_yes_runs_and_every_dead_ask_is_taken_back() {
    let mut w = world("vc-conformance-yes").await;
    gated(&w);
    w.ana.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = w.ana.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    let assistant: ThreadId = workspace["row"]["assistant_thread"].as_str().unwrap().parse().unwrap();
    let mut mine = connect_thread(&w.hub, &assistant, 1_900_000_000_000);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";

    // The owner's assistant says yes in his name: never his own yes.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", rev);
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    let answered = mine.cmd("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    if answered.is_ok() {
        assert_eq!(w.ana.ask_row(p["ask"].as_str().unwrap())["parts"][0]["answer"]["through"], "assistant");
    }
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied", "an assistant's yes runs nothing");
    // Another thread (a Hive's), and another member, may not answer it.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k2", rev);
    let thread: ThreadId = w.ana.created("thread.create", json!({ "project": w.launch, "title": "A hive" })).parse().unwrap();
    let mut other = connect_thread(&w.hub, &thread, 1_900_000_000_000);
    let _ = other.cmd("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    let _ = w.bea.cmd("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    let waiting = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert!(waiting["code"] == "confirmation_required" || waiting["code"] == "denied", "{waiting}");
    assert_eq!(w.offline.writes(), 0, "nobody's yes but Ana's own runs anything");

    // Superseded, cancelled and expired: each one's ask taken back.
    let first = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k3", rev);
    let second = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k4", rev);
    assert_eq!(ask_state(&mut w.ana, &first["ask"]), "withdrawn", "superseded");
    assert_eq!(code(&commit(&mut w.ana, &lease, &second["intent"], "cancel")), "denied");
    assert_eq!(ask_state(&mut w.ana, &second["ask"]), "withdrawn", "cancelled");
    let third = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k5", rev);
    w.clock.advance(6 * 60 * 1000);
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    let _ = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k6", rev);
    assert_eq!(ask_state(&mut w.ana, &third["ask"]), "withdrawn", "expired");

    // Ana's own yes: runs once, however many commits race for it.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k7", rev);
    w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    let (socket, owner, key) = (w.hub.config.socket.clone(), w.hub_owner().await.to_string(), w.hub.keys.local_key().to_string());
    let racers: Vec<_> = (0..4)
        .map(|_| {
            let (socket, owner, key, lease, intent) = (socket.clone(), owner.clone(), key.clone(), lease.clone(), p["intent"].clone());
            std::thread::spawn(move || {
                let mut c = Client::connect(&socket, json!({ "kind": "member", "member": owner, "key": key }));
                c.ask(json!({ "do": "read", "name": "view_contract.commit", "args": { "lease": lease, "intent": intent, "decision": "approve" } }))["result"].clone()
            })
        })
        .collect();
    let answers = tokio::task::spawn_blocking(move || racers.into_iter().map(|r| r.join().unwrap()).collect::<Vec<Value>>()).await.unwrap();
    assert_eq!(answers.iter().filter(|a| a["ok"] == true).count(), 1, "{answers:?}");
    assert_eq!(w.offline.writes(), 1, "one write");
}

fn open_again(w: &mut World, page: &SidebarPageId, v: u32) -> Value {
    read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))
}

/// The F3 follow-up: a write waiting on its Inbox Ask outlives its mount
/// (View → Inbox → back). The new lease is told it in `resume` (never its
/// Ask) and commits it once approved, every invariant checked again; one
/// that can never run is let go at the next open, its Ask taken back; an
/// explicit Cancel under the new lease lets it go at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_gated_write_survives_its_mount_and_resumes_under_a_new_lease() {
    let mut w = world("vc-conformance-resume").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let first = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";
    let p = prepare(&mut w.ana, &first, "I_kwDOa1", "done", "k1", rev);
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    // The mount goes (the phone's Dock switched to Inbox): its lease closed,
    // the write and its Ask kept.
    read(&mut w.ana, "view_contract.close", json!({ "lease": first }));
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "open");
    w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));

    // Back on the View: the new lease is told the write, as the sheet shows it.
    let v = version(&w.hub, &page).await;
    let opened = open_again(&mut w, &page, v);
    let lease = opened["lease"].as_str().unwrap().to_owned();
    let resume = opened["resume"].as_array().unwrap_or_else(|| panic!("no resume: {opened}"));
    assert_eq!(resume.len(), 1, "{opened}");
    let r = &resume[0];
    assert_eq!((r["intent"].clone(), r["slot"].as_str(), r["op"].as_str(), r["decision"].as_str()), (p["intent"].clone(), Some("tasks"), Some("set_state"), Some("inbox_ask")), "{r}");
    assert_eq!((r["before"]["id"].as_str(), r["after"]["state"].as_str()), (Some("I_kwDOa1"), Some("done")), "{r}");
    assert!(!r.to_string().contains("ask_"), "never its Ask: {r}");
    // Never another member's to run, under any lease.
    assert_eq!(code(&commit(&mut w.bea, &lease, &p["intent"], "approve")), "denied");
    assert_eq!(w.offline.writes(), 0);
    // Committed under the new lease: once.
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(w.offline.writes(), 1);
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "unknown_outcome", "once: never said refused");
    assert_eq!(w.offline.writes(), 1);
    let again = open_again(&mut w, &page, v);
    assert_eq!(again["resume"], json!([]), "taken: never resumed");
    let lease = again["lease"].as_str().unwrap().to_owned();

    // Explicit Cancel from the resumed sheet: let go at once, Ask taken back.
    let c = prepare(&mut w.ana, &lease, "I_kwDOa2", "open", "k2", rev);
    assert_eq!(c["decision"], "inbox_ask", "{c}");
    let other = open_again(&mut w, &page, v);
    let other_lease = other["lease"].as_str().unwrap().to_owned();
    assert_eq!(other["resume"].as_array().map(Vec::len), Some(1), "{other}");
    assert_eq!(code(&commit(&mut w.ana, &other_lease, &c["intent"], "cancel")), "denied");
    assert_eq!(ask_state(&mut w.ana, &c["ask"]), "withdrawn", "cancelled");

    // Bound again: it can never run, so the next open lets it go and takes
    // its Ask back, and nothing runs under the new binding.
    let s = prepare(&mut w.ana, &other_lease, "I_kwDOa3", "done", "k3", rev);
    assert_eq!(s["decision"], "inbox_ask", "{s}");
    w.ana.done("ask.answer", json!({ "ask": s["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    let rebound = bound(&mut w, &page, "GitHub", "read_write").await;
    assert_eq!(code(&commit(&mut w.ana, &rebound, &s["intent"], "approve")), "denied", "let go at the open");
    let after = open_again(&mut w, &page, v);
    assert_eq!(after["resume"], json!([]), "{after}");
    assert_eq!(w.offline.writes(), 1, "nothing ran under the new binding");
}

/// Whether `thread` reads the ask by its id through `record.rows`, the
/// read every thread may make: the read itself always answers.
fn ask_read_by(thread: &mut Client, ask: &Value) -> bool {
    let got = thread.ask(json!({ "do": "read", "name": "record.rows", "args": { "collection": "asks", "id": ask, "state": "all" } }));
    assert_eq!(got["ok"], true, "the read answers: {got}");
    got["result"]["rows"].as_array().unwrap_or_else(|| panic!("no rows: {got}")).iter().any(|row| row["id"] == *ask)
}

/// The hub's own record of an ask, and where the member's Inbox places it
/// (`derive::needs`): none once it no longer needs them.
async fn hub_ask(w: &World, ask: &Value) -> (Ask, Option<Option<ProjectId>>) {
    let id: AskId = ask.as_str().unwrap().parse().unwrap();
    let owner = w.hub_owner().await;
    w.hub
        .record
        .read(move |store| {
            use pill_record::RecordStore as _;
            let row = store.find::<Ask>(id.as_str())?.expect("the ask is kept");
            let need = store.needs(&owner)?.into_iter().find(|n| n.ask.id == id).map(|n| n.project);
            Ok((row, need))
        })
        .await
        .unwrap()
}

/// Extra Round 2 (`waves/active #43925`): a project View's gated write
/// raises its Ask in that View's project, so it is in that project's
/// Inbox, and, behind a sealed wall, never reaches a thread outside it
/// (the owner's assistant above all). Raised by the hub still, so its yes
/// runs the write once, the Ask kept in the project through approval,
/// resume and commit. A Home View's stays Home's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_project_views_gated_ask_is_kept_in_its_project_and_a_home_views_in_home() {
    let mut w = world("vc-conformance-project-ask").await;
    gated(&w);
    w.ana.done("channel.add", json!({ "name": "Line", "kind": "example", "assistant": true }));
    let workspace = w.ana.get("row", json!({ "kind": "workspace", "id": pill_proto::WORKSPACE_KEY }));
    let assistant: ThreadId = workspace["row"]["assistant_thread"].as_str().unwrap().parse().unwrap();
    let mut mine = connect_thread(&w.hub, &assistant, 1_900_000_000_000);
    let outsider: ThreadId = w.ana.created("thread.create", json!({ "project": w.launch, "title": "Outside the wall" })).parse().unwrap();
    let mut outside = connect_thread(&w.hub, &outsider, 1_900_000_000_000);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let vault = w.other.clone();
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": vault }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let sealed: CompartmentId = w.ana.created("compartment.create", json!({ "name": "Client", "sealed": true })).parse().unwrap();
    w.ana.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let page = publish(&mut w, Some(&vault), "work", "read_write");
    let first = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";

    let p = prepare(&mut w.ana, &first, "I_kwDOa1", "done", "k1", rev);
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    let (ask, need) = hub_ask(&w, &p["ask"]).await;
    assert_eq!(ask.project.as_ref(), Some(&vault), "the View's project's, never Personal & Home");
    assert!(matches!(ask.raised.by, Actor::Hub), "raised by the hub still: {:?}", ask.raised.by);
    assert_eq!((ask.thread.as_ref(), ask.item.as_ref(), ask.to.as_ref()), (None, None, Some(&w.hub_owner().await)));
    assert_eq!(need, Some(Some(vault.clone())), "in the project's Inbox");
    assert_eq!(w.ana.ask_row(p["ask"].as_str().unwrap())["project"], json!(vault));
    // Read as a thread reads asks (`record.rows`: `row` is no thread's
    // verb, so asking it would be refused whatever the wall said): the read
    // answers, the sealed project's ask is not in it. Its own thread reads
    // it the same way, so the read is one that would show it.
    for (who, thread) in [("the owner's assistant", &mut mine), ("another project's thread", &mut outside)] {
        assert!(!ask_read_by(thread, &p["ask"]), "{who} reads the sealed project's ask");
    }
    let insider: ThreadId = w.ana.created("thread.create", json!({ "project": vault, "title": "Inside the wall" })).parse().unwrap();
    let mut inside = connect_thread(&w.hub, &insider, 1_900_000_000_000);
    assert!(ask_read_by(&mut inside, &p["ask"]), "the sealed project's own thread reads its ask");

    // View → Inbox → yes → back: resumed and committed once, kept in the
    // project throughout.
    read(&mut w.ana, "view_contract.close", json!({ "lease": first }));
    w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    assert_eq!(hub_ask(&w, &p["ask"]).await.0.project.as_ref(), Some(&vault), "answered, still the project's");
    let v = version(&w.hub, &page).await;
    let opened = open_again(&mut w, &page, v);
    let lease = opened["lease"].as_str().unwrap().to_owned();
    assert_eq!(opened["resume"].as_array().map(Vec::len), Some(1), "{opened}");
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(w.offline.writes(), 1);
    let (ask, need) = hub_ask(&w, &p["ask"]).await;
    assert_eq!((ask.project.as_ref(), need), (Some(&vault), None), "committed: still the project's, out of the Inbox");

    // A Home View's gated write stays Home's.
    let home = publish(&mut w, None, "home-work", "read_write");
    let home_lease = bound(&mut w, &home, "GitHub", "read_write").await;
    let h = prepare(&mut w.ana, &home_lease, "I_kwDOa3", "done", "k2", rev);
    assert_eq!(h["decision"], "inbox_ask", "{h}");
    let (ask, need) = hub_ask(&w, &h["ask"]).await;
    assert_eq!((ask.project, need), (None, Some(None)), "a Home View's Ask is Home's");
}

/// F3 post-merge P2-1 (`waves/reviews #44305`): a project paused or
/// stopped holds its own agents' work, never the member's confirmation of
/// a write its View asked to make. One open when it pauses or stops, and
/// one raised while it waits, stays in the member's Inbox unheld,
/// answerable at once; the yes runs the write once. (A slot keeps one
/// pending write: each is committed before the next is prepared, so none
/// supersedes another.)
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_paused_or_stopped_projects_view_ask_is_never_held_from_the_member() {
    let mut w = world("vc-conformance-paused-project").await;
    gated(&w);
    w.offline.github.lock().unwrap().insert("I_kwDOa4".into(), ("Print posters".into(), "open".into(), 1));
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let launch = w.launch.clone();
    w.ana.done("integration.set_access", json!({ "place": { "kind": "project", "project": launch }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" }));
    let page = publish(&mut w, Some(&launch), "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";
    let mut writes = 0;
    let halts = [("project.pause", "project.resume", [("I_kwDOa1", "done", "k1"), ("I_kwDOa2", "open", "k2")]), ("project.stop", "project.start", [("I_kwDOa3", "done", "k3"), ("I_kwDOa4", "done", "k4")])];
    for (halt, again, [before, during]) in halts {
        // Open when the project halts.
        let open = prepare(&mut w.ana, &lease, before.0, before.1, before.2, rev);
        assert_eq!(open["decision"], "inbox_ask", "{halt}: {open}");
        w.ana.done(halt, json!({ "project": launch, "reason": "Waiting on the launch date" }));
        // Raised while it waits, after the open one ran.
        for (when, row) in [("open before", before), ("raised during", during)] {
            let p = if when == "open before" { open.clone() } else { prepare(&mut w.ana, &lease, row.0, row.1, row.2, rev) };
            assert_eq!(p["decision"], "inbox_ask", "{halt}, {when}: {p}");
            let (ask, need) = hub_ask(&w, &p["ask"]).await;
            assert_eq!((ask.state, ask.held, need), (AskState::Open, None, Some(Some(launch.clone()))), "{halt}, {when}: never held, in the project's Inbox");
            w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
            let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
            assert_eq!(done["ok"], true, "{halt}, {when}: {done}");
            writes += 1;
            assert_eq!(w.offline.writes(), writes, "{halt}, {when}: the member's yes ran it, once");
        }
        w.ana.done(again, json!({ "project": launch }));
    }
}

/// A write confirmed on the host's own sheet stays its lease's alone: never
/// resumed, never committed under another lease of the same View.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_host_confirmed_write_is_its_own_leases_alone() {
    let mut w = world("vc-conformance-host-lease").await;
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let first = bound(&mut w, &page, "GitHub", "read_write").await;
    let p = prepare(&mut w.ana, &first, "I_kwDOa1", "done", "k1", "2026-12-01T10:00:00Z");
    assert_eq!(p["decision"], "host_confirm", "{p}");
    let v = version(&w.hub, &page).await;
    let opened = open_again(&mut w, &page, v);
    assert_eq!(opened["resume"], json!([]), "a host-confirmed write is never resumed: {opened}");
    let second = opened["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&commit(&mut w.ana, &second, &p["intent"], "approve")), "denied");
    assert_eq!(code(&commit(&mut w.ana, &second, &p["intent"], "cancel")), "denied");
    assert_eq!(w.offline.writes(), 0);
    let done = commit(&mut w.ana, &first, &p["intent"], "approve");
    assert_eq!(done["ok"], true, "still its own lease's: {done}");
    assert_eq!(w.offline.writes(), 1);
}

/// The rows of the hub's own store, as a test tampers with them.
fn contracts_db(w: &World) -> rusqlite::Connection {
    rusqlite::Connection::open(w.hub.config.data.join("view_contracts.db")).unwrap()
}

/// P2-1: a write approved in Inbox and resumed on another device (another
/// lease of the member's on the View) ran there. The first device's Check
/// again is told `unknown_outcome`, never `denied`, and runs nothing;
/// another member's, or a lease on another View, is still `denied`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_gated_write_run_on_another_device_is_never_said_denied() {
    let mut w = world("vc-conformance-two-devices").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let elsewhere = publish(&mut w, None, "other", "read_write");
    let elsewhere_lease = bound(&mut w, &elsewhere, "GitHub", "read_write").await;
    let phone = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";
    let p = prepare(&mut w.ana, &phone, "I_kwDOa1", "done", "k1", rev);
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    w.ana.done("ask.answer", json!({ "ask": p["ask"], "part": "confirm", "value": { "kind": "yes" } }));
    // The desktop opens the View: told the write, and runs it.
    let v = version(&w.hub, &page).await;
    let desktop = open_again(&mut w, &page, v);
    assert_eq!(desktop["resume"].as_array().map(Vec::len), Some(1), "{desktop}");
    let desktop = desktop["lease"].as_str().unwrap().to_owned();
    assert_eq!(commit(&mut w.ana, &desktop, &p["intent"], "approve")["ok"], true);
    assert_eq!(w.offline.writes(), 1);
    // The phone, its lease still live, presses Check again.
    assert_eq!(code(&commit(&mut w.ana, &phone, &p["intent"], "approve")), "unknown_outcome", "it may be this very write: never denied");
    assert_eq!(code(&commit(&mut w.ana, &desktop, &p["intent"], "approve")), "unknown_outcome");
    assert_eq!(w.offline.writes(), 1, "nothing ran twice");
    // Another member, a lease on another View, or a cancel: denied.
    assert_eq!(code(&commit(&mut w.bea, &phone, &p["intent"], "approve")), "denied", "another member's");
    assert_eq!(code(&commit(&mut w.ana, &elsewhere_lease, &p["intent"], "approve")), "denied", "another View's lease");
    assert_eq!(code(&commit(&mut w.ana, &phone, &p["intent"], "cancel")), "denied");
    // A closed lease: denied.
    read(&mut w.ana, "view_contract.close", json!({ "lease": phone }));
    assert_eq!(code(&commit(&mut w.ana, &phone, &p["intent"], "approve")), "denied", "a closed lease");
    assert_eq!(w.offline.writes(), 1);

    // A host-confirmed write committed already stays `denied`.
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", built_in("github"))]));
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let h = prepare(&mut w.ana, &lease, "I_kwDOa2", "open", "k2", rev);
    assert_eq!(h["decision"], "host_confirm", "{h}");
    assert_eq!(commit(&mut w.ana, &lease, &h["intent"], "approve")["ok"], true);
    assert_eq!(code(&commit(&mut w.ana, &lease, &h["intent"], "approve")), "denied", "host-confirmed: its own lease's, once");
    assert_eq!(w.offline.writes(), 2);
}

/// A write waiting on its Inbox Ask is never committed, nor cancelled,
/// under a lease of another View of the member's or under a closed lease:
/// `denied`, its Ask left open. Its own lease closed, a commit is told the
/// lease is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_waiting_write_is_never_touched_from_another_view_or_a_closed_lease() {
    let mut w = world("vc-conformance-foreign-lease").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let elsewhere = publish(&mut w, None, "other", "read_write");
    let elsewhere_lease = bound(&mut w, &elsewhere, "GitHub", "read_write").await;
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", "2026-12-01T10:00:00Z");
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    assert_eq!(code(&commit(&mut w.ana, &elsewhere_lease, &p["intent"], "cancel")), "denied");
    assert_eq!(code(&commit(&mut w.ana, &elsewhere_lease, &p["intent"], "approve")), "denied");
    let v = version(&w.hub, &page).await;
    let gone = open_again(&mut w, &page, v)["lease"].as_str().unwrap().to_owned();
    read(&mut w.ana, "view_contract.close", json!({ "lease": gone }));
    assert_eq!(code(&commit(&mut w.ana, &gone, &p["intent"], "cancel")), "denied", "a closed lease");
    assert_eq!(code(&commit(&mut w.ana, &gone, &p["intent"], "approve")), "denied", "a closed lease");
    read(&mut w.ana, "view_contract.close", json!({ "lease": lease }));
    let own = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!((code(&own), own["lease_gone"].clone()), ("unavailable", json!(true)), "its own lease closed: {own}");
    assert_eq!(w.offline.writes(), 0, "nothing ran");
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "open", "its Ask never taken back");
    let again = open_again(&mut w, &page, v);
    assert_eq!(again["resume"].as_array().map(Vec::len), Some(1), "still waiting: {again}");
}

/// A write waiting on its Inbox Ask that can never run is let go at the
/// next open and its Ask taken back: the View at another version, or its
/// source's adapter or contract moved on (M5). One kept before its rows
/// were is left to its time, unshown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_waiting_write_that_can_never_run_is_let_go_at_the_next_open() {
    let mut w = world("vc-conformance-moved-on").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let page = publish(&mut w, None, "work", "read_write");
    let lease = bound(&mut w, &page, "GitHub", "read_write").await;
    let rev = "2026-12-01T10:00:00Z";
    let v = version(&w.hub, &page).await;

    // Its adapter's digest moved on (the binding still reads bound).
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k1", rev);
    assert_eq!(p["decision"], "inbox_ask", "{p}");
    contracts_db(&w).execute("UPDATE view_contract_intents SET body_json = json_set(body_json, '$.adapter', 'sha256:moved') WHERE intent_id = ?1", [p["intent"].as_str().unwrap()]).unwrap();
    let opened = open_again(&mut w, &page, v);
    assert_eq!(opened["resume"], json!([]), "{opened}");
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "withdrawn", "its Ask taken back");
    let lease = opened["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&commit(&mut w.ana, &lease, &p["intent"], "approve")), "denied", "let go");

    // Its contract's catalog moved on.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k2", rev);
    contracts_db(&w).execute("UPDATE view_contract_intents SET body_json = json_set(body_json, '$.catalog', 'sha256:moved') WHERE intent_id = ?1", [p["intent"].as_str().unwrap()]).unwrap();
    let opened = open_again(&mut w, &page, v);
    assert_eq!(opened["resume"], json!([]), "{opened}");
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "withdrawn");
    let lease = opened["lease"].as_str().unwrap().to_owned();

    // Kept before its rows were (no `before`/`after`): never shown, left to
    // its time, its Ask still open.
    let p = prepare(&mut w.ana, &lease, "I_kwDOa1", "done", "k3", rev);
    contracts_db(&w).execute("UPDATE view_contract_intents SET body_json = json_remove(body_json, '$.before', '$.after') WHERE intent_id = ?1", [p["intent"].as_str().unwrap()]).unwrap();
    let opened = open_again(&mut w, &page, v);
    assert_eq!(opened["resume"], json!([]), "{opened}");
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "open", "left to its time");
    let lease = opened["lease"].as_str().unwrap().to_owned();

    // The View published again (a new version, a new bundle): let go.
    let q = prepare(&mut w.ana, &lease, "I_kwDOa2", "open", "k4", rev);
    assert_eq!(q["decision"], "inbox_ask", "{q}");
    assert_eq!(ask_state(&mut w.ana, &p["ask"]), "withdrawn", "superseded by the slot's next write");
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "slug": "work", "title": "Work", "home": true, "html": format!("{VIEW}<!-- v2 -->"), "contracts": [{ "slot": "tasks", "contract": "work.items@1", "mode": "read_write" }] }));
    let v2 = version(&w.hub, &page).await;
    assert_ne!(v, v2);
    let opened = open_again(&mut w, &page, v2);
    assert_eq!(opened["resume"], json!([]), "{opened}");
    assert_eq!(ask_state(&mut w.ana, &q["ask"]), "withdrawn", "another version: let go");
    assert_eq!(w.offline.writes(), 0);
}

/// A Home View of `slots` slots `t1..`, each bound to GitHub read-write,
/// and a lease on it.
async fn many_slots(w: &mut World, slug: &str, slots: usize) -> (SidebarPageId, String) {
    let declared: Vec<Value> = (1..=slots).map(|n| json!({ "slot": format!("t{n}"), "contract": "work.items@1", "mode": "read_write" })).collect();
    let page = SidebarPageId::parse(&id_in(&w.ana.done("sidebar_page.upsert", json!({ "slug": slug, "title": slug, "html": VIEW, "home": true, "contracts": declared })), "spg_")).unwrap();
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    for n in 1..=slots {
        let s = listed["slots"].as_array().unwrap().iter().find(|s| s["slot"] == format!("t{n}")).unwrap();
        let choice = s["choices"].as_array().unwrap().iter().find(|c| c["source"] == "integration").unwrap()["choice"].clone();
        read(&mut w.ana, "view_contract.bind", json!({ "page": page, "slot": format!("t{n}"), "choice": choice, "mode": "read_write" }));
    }
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    (page, lease)
}

fn prepare_on(client: &mut Client, lease: &str, slot: &str, key: &str) -> Value {
    read(client, "view_contract.prepare", json!({ "lease": lease, "slot": slot, "op": "set_state", "input": { "id": "I_kwDOa1", "state": "done" }, "key": key, "expected_rev": "2026-12-01T10:00:00Z" }))
}

/// The Inbox Asks the hub raised that are open now.
async fn open_hub_asks(hub: &Hub) -> usize {
    hub.record.read(|store| Ok(store.all::<Ask>()?.into_iter().filter(|a| a.raised.by == Actor::Hub && a.state == AskState::Open).count())).await.unwrap()
}

/// Every Inbox Ask the hub ever raised, whatever became of it (withdrawn
/// ones included).
async fn all_hub_asks(hub: &Hub) -> usize {
    hub.record.read(|store| Ok(store.all::<Ask>()?.into_iter().filter(|a| a.raised.by == Actor::Hub).count())).await.unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_a_view_holds_at_most_three_writes_waiting_on_the_inbox() {
    let mut w = world("vc-conformance-cap").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let (page, lease) = many_slots(&mut w, "four", 4).await;
    let answers: Vec<Value> = (1..=3).map(|n| prepare_on(&mut w.ana, &lease, &format!("t{n}"), &format!("k{n}"))).collect();
    assert!(answers.iter().all(|a| a["decision"] == "inbox_ask"), "{answers:?}");
    // m3: a fourth slot is refused before the provider is read, and with
    // no `retry_after_ms`: a person clears this cap, not a moment's wait.
    let runs = w.offline.calls().len();
    let fourth = prepare_on(&mut w.ana, &lease, "t4", "k4");
    assert_eq!(fourth, json!({ "ok": false, "code": "rate_limited" }), "a fourth waits, told no time to retry");
    assert_eq!(w.offline.calls().len(), runs, "refused with zero provider reads");
    assert_eq!(open_hub_asks(&w.hub).await, 3, "no fourth Ask raised");
    // Prepared again on a slot that waits already: it takes that one's
    // place (never the cap's), the one it replaced taken back.
    let again = prepare_on(&mut w.ana, &lease, "t1", "k1-again");
    assert_eq!(again["decision"], "inbox_ask", "{again}");
    assert_eq!(ask_state(&mut w.ana, &answers[0]["ask"]), "withdrawn", "superseded");
    let owner = w.hub_owner().await;
    assert_eq!(w.hub.way.view_contracts().open_asks(&owner, &page, w.clock.now()), 3);
    assert_eq!(open_hub_asks(&w.hub).await, 3);
}

/// m3: prepares racing on more slots than the cap never leave more than
/// three writes waiting on an Inbox Ask, in the store or in the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_racing_prepares_never_raise_past_the_open_ask_cap() {
    let mut w = world("vc-conformance-cap-race").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let (page, _) = many_slots(&mut w, "six", 6).await;
    let v = version(&w.hub, &page).await;
    let (socket, owner, key) = (w.hub.config.socket.clone(), w.hub_owner().await.to_string(), w.hub.keys.local_key().to_string());
    // Each on a lease of its own (as six mounts), so no lease's in-flight
    // cap answers for the open-ask cap.
    let racers: Vec<_> = (1..=6)
        .map(|n| {
            let (socket, owner, key, page) = (socket.clone(), owner.clone(), key.clone(), page.clone());
            std::thread::spawn(move || {
                let mut c = Client::connect(&socket, json!({ "kind": "member", "member": owner, "key": key }));
                let lease = c.ask(json!({ "do": "read", "name": "view_contract.open", "args": { "page": page, "version": v } }))["result"]["lease"].as_str().unwrap().to_owned();
                c.ask(json!({ "do": "read", "name": "view_contract.prepare", "args": { "lease": lease, "slot": format!("t{n}"), "op": "set_state", "input": { "id": "I_kwDOa1", "state": "done" }, "key": format!("k{n}"), "expected_rev": "2026-12-01T10:00:00Z" } }))["result"].clone()
            })
        })
        .collect();
    let answers = tokio::task::spawn_blocking(move || racers.into_iter().map(|r| r.join().unwrap()).collect::<Vec<Value>>()).await.unwrap();
    let waiting = answers.iter().filter(|a| a["decision"] == "inbox_ask").count();
    let capped = answers.iter().filter(|a| a["code"] == "rate_limited" && a.get("retry_after_ms").is_none()).count();
    assert_eq!((waiting, capped), (3, 3), "{answers:?}");
    let owner = w.hub_owner().await;
    assert_eq!(w.hub.way.view_contracts().open_asks(&owner, &page, w.clock.now()), 3, "the store");
    assert_eq!(open_hub_asks(&w.hub).await, 3, "the record: three open");
    assert_eq!(all_hub_asks(&w.hub).await, 3, "the record: no Ask raised and then taken back, ever");
}

// ------------------------------------- 7. Lifecycle (plugins, moves, revert)

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lifecycle_an_owners_plugin_serves_once_approved_and_drift_moves_and_reverts_unbind() {
    let mut w = world("vc-conformance-plugin").await;
    let contracts = w.hub.way.view_contracts();
    contracts.clear_adapter_catalog();
    // The owner's own plugin: the template's, with GitHub's adapter.
    let template: Value = serde_json::from_str(&std::fs::read_to_string(plugins_dir().join("template-integration/pill-plugin.json")).unwrap()).unwrap();
    let mut raw = template.clone();
    raw["id"] = json!(CUSTOM);
    raw["name"] = json!("Tracker");
    raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["items", "list"]] });
    raw["provides"] = json!(["work.items@1"]);
    raw["adapters"] = json!({ "work.items@1": { "version": "1.0.0", "mode": "read_only", "ops": { "list": { "kind": "cli", "argv": ["items", "list", "--json"], "result": { "items": "", "id": "/id", "rev": "/updatedAt", "fields": { "title": "/title", "state": { "pointer": "/state", "value_map": { "open": "open", "closed": "done" } } } } } } } });
    let text = serde_json::to_string(&raw).unwrap();
    let plugins = w.hub.way.custom_plugins().clone();
    let studio = w.studio.clone();
    let stored = |text: &str, state| pill_hub::custom_plugins::StoredCustomPlugin {
        id: CUSTOM.into(),
        node: studio.clone(),
        file: "/plugins/tracker/pill-plugin.json".into(),
        state,
        from: "file".into(),
        written_by: None,
        manifest_sha256: pill_hub::custom_plugins::sha256_of(text),
        manifest_json: text.to_owned(),
        icon_svg: None,
        added_at: 1,
        approved_at: None,
    };
    plugins.add(stored(&text, pill_hub::custom_plugins::CustomPluginState::Test)).unwrap();
    let page = publish(&mut w, None, "work", "read_only");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert!(!listed.to_string().contains("Tracker"), "a plugin in test serves no View, nor is offered: {listed}");
    plugins.update(CUSTOM, |p| p.state = pill_hub::custom_plugins::CustomPluginState::Ok).unwrap();
    w.ana.done("integration.connect", json!({ "integration_id": CUSTOM, "default_node": w.studio }));
    let signed = w.ana.created("integration.profile_add", json!({ "integration_id": CUSTOM, "name": "Work", "slug": "work", "account_label": "me", "capability_tier": "read_only" }));
    common::signed_in(&w.hub, &signed).await;
    w.ana.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": CUSTOM, "all_profiles": true, "max_capability_tier": "read_only" }));
    let tracker = connection_of(connections(&w.hub).await, CUSTOM);
    w.ana.done("integration.update", json!({ "connection": tracker, "proxy_allowed": true }));
    let lease = bound(&mut w, &page, "Tracker", "read_only").await;
    assert_eq!(ids(&list(&mut w.ana, &lease)), ["I_kwDOa1", "I_kwDOa2", "I_kwDOa3"]);

    // Its adapter changed: what was approved no longer holds.
    let mut drifted = raw.clone();
    drifted["adapters"]["work.items@1"]["version"] = json!("1.1.0");
    let drifted = serde_json::to_string(&drifted).unwrap();
    plugins.update(CUSTOM, |p| {
        p.manifest_sha256 = pill_hub::custom_plugins::sha256_of(&drifted);
        p.manifest_json = drifted.clone();
    })
    .unwrap();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    let v = version(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["slots"][0]["bound"], false);

    // Bound again; archived and back: served again, the binding kept.
    let lease = bound(&mut w, &page, "Tracker", "read_only").await;
    w.ana.done("sidebar_page.archive", json!({ "page": page }));
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    w.ana.done("sidebar_page.unarchive", json!({ "page": page }));
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(list(&mut w.ana, &lease)["ok"], true, "unarchived: serves again");

    // Moved away and back: the binding let go, nothing restored.
    w.ana.done("sidebar_page.update_meta", json!({ "page": page, "project": w.launch }));
    w.ana.done("sidebar_page.update_meta", json!({ "page": page, "home": true }));
    let v = version(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["slots"][0]["bound"], false, "a move back binds nothing again");

    // Republished, then reverted to its first bundle: bound under the
    // second, the revert reads unbound.
    bound(&mut w, &page, "Tracker", "read_only").await;
    w.ana.done("sidebar_page.upsert", json!({ "page": page, "slug": "work", "title": "Work", "html": format!("{VIEW}<!-- v2 -->"), "home": true, "contracts": [{ "slot": "tasks", "contract": "work.items@1", "mode": "read_only" }] }));
    bound(&mut w, &page, "Tracker", "read_only").await;
    w.ana.done("sidebar_page.revert", json!({ "page": page, "version": 1 }));
    let v = version(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["slots"][0]["bound"], false, "reverted to another bundle: unbound");
}

// ------------------------------------------------- F3 follow-up: MCP, CAS

/// The pin every MCP fixture's tools are approved under.
fn pin() -> String {
    format!("sha256:{}", "a".repeat(64))
}

/// `base`'s manifest with a `work.items@1` adapter of MCP ops: its list
/// (`list_items`) and, read-write, its write (`update_item`, passing
/// `/expected_rev` and saying how its server refuses a stale one).
fn mcp_fixture(base: &str, mode: &str) -> Value {
    let mut m = built_in(base);
    m["provides"] = json!(["work.items@1"]);
    let mut ops = json!({ "list": { "kind": "mcp", "server": "default", "tool": "list_items", "tool_schema_sha256": pin(), "args": { "limit": { "arg": "/limit", "as": "int" } }, "result": { "items": "/items", "id": "/id", "rev": "/rev", "fields": { "title": "/title", "state": "/state" } } } });
    if mode == "read_write" {
        ops["set_state"] = json!({
            "kind": "mcp", "server": "default", "tool": "update_item", "tool_schema_sha256": pin(),
            "args": { "id": { "arg": "/id", "as": "id" }, "state": { "arg": "/state", "as": "enum" }, "rev": { "arg": "/expected_rev", "as": "cursor" } },
            "conflict": { "error_codes": [-32009], "text_contains": ["precondition failed"] },
            "result": { "id": "/id", "rev": "/rev", "fields": { "state": "/state" } }
        });
    }
    m["adapters"] = json!({ "work.items@1": { "version": "1.0.0", "mode": mode, "ops": ops } });
    m
}

fn label_of(id: &str, raw: &Value) -> String {
    entry(id, raw.clone()).manifest.display().to_owned()
}

/// MCP adapters are offered where their place is given them and planned at
/// the View's own level: a `stdio_mcp` server's on the machine that keeps
/// it, a `remote_mcp` server's by the hub (no machine), its tool pinned;
/// a hosted server signed out, or one whose grant is held to named
/// machines, serves no View.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mcp_adapters_are_offered_signed_in_and_planned_at_the_views_level() {
    let mut w = world("vc-conf-mcp").await;
    let (stdio, open, signed) = (mcp_fixture("openscad", "read_write"), mcp_fixture("coingecko", "read_only"), mcp_fixture("better-stack", "read_only"));
    let (stdio_label, open_label, signed_label) = (label_of("openscad", &stdio), label_of("coingecko", &open), label_of("better-stack", &signed));
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", built_in("github")), entry("openscad", stdio), entry("coingecko", open), entry("better-stack", signed)]));
    for (id, title, state) in [("M-1", "Draft brief", "open"), ("M-2", "Book venue", "done")] {
        w.offline.mcp.lock().unwrap().insert(id.into(), (title.into(), state.into(), 1));
    }
    let launch = w.launch.clone();
    let place = json!({ "kind": "project", "project": launch });
    connect(&mut w, "openscad", "standard", place.clone(), "standard").await;
    connect(&mut w, "coingecko", "read_only", place.clone(), "read_only").await;
    connect(&mut w, "better-stack", "read_only", place.clone(), "read_only").await;
    let page = publish(&mut w, Some(&launch), "work", "read_write");

    // Offered: the stdio server and the open hosted one; never the hosted
    // one nobody signed in to (connected, so not offered to connect either).
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert!(choice_labelled(&listed, &stdio_label).is_some(), "{listed}");
    assert!(choice_labelled(&listed, &open_label).is_some(), "{listed}");
    assert!(choice_labelled(&listed, &signed_label).is_none(), "signed out: never offered: {listed}");
    assert!(!slot(&listed)["connectable"].to_string().contains("better-stack"), "{listed}");
    let modes = choice_labelled(&listed, &open_label).unwrap()["modes"].clone();
    assert_eq!(modes, json!(["read_only"]), "a read_only grant and adapter fill it read-only");

    // The stdio server, read-write: run on its machine at the View's level.
    let lease = bound(&mut w, &page, &stdio_label, "read_write").await;
    let rows = list(&mut w.ana, &lease);
    assert_eq!(ids(&rows), ["M-1", "M-2"]);
    assert!(!rows.to_string().contains(CANARY), "nothing unprojected crosses: {rows}");
    let calls = w.offline.calls();
    let Some(AdapterCall::Mcp { integration, host, tool, args, tool_schema_sha256, tier, writes, conflict, .. }) = calls.last() else { panic!("{calls:?}") };
    assert_eq!((integration.as_str(), host.as_ref(), tool.as_str(), tool_schema_sha256.clone(), *tier, *writes), ("openscad", Some(&w.studio), "list_items", pin(), CapabilityTier::Standard, false));
    assert_eq!((args.clone(), conflict.is_none()), (json!({ "limit": 500 }).as_object().unwrap().clone(), true), "a read carries no conflict matcher");
    let p = prepare(&mut w.ana, &lease, "M-1", "done", "m1", "r1");
    let done = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!((done["ok"].clone(), done["rev"].clone()), (json!(true), json!("r2")), "{done}");
    let calls = w.offline.calls();
    let Some(AdapterCall::Mcp { tool, args, writes, conflict, .. }) = calls.iter().rev().find(|c| c.writes()) else { panic!("{calls:?}") };
    assert_eq!((tool.as_str(), *writes, conflict.is_some()), ("update_item", true, true));
    assert_eq!(args.clone(), json!({ "id": "M-1", "state": "done", "rev": "r1" }).as_object().unwrap().clone());

    // The provider refuses its own compare-and-set: `conflict` (never an
    // unknown outcome), its rows read again, nothing of its words crossing.
    *w.offline.fail_writes.lock().unwrap() = Some(ExecFailure::Conflict);
    let lists = |w: &World| w.offline.calls().iter().filter(|c| !c.writes()).count();
    let p = prepare(&mut w.ana, &lease, "M-2", "open", "m2", "r1");
    let before = lists(&w);
    let lost = commit(&mut w.ana, &lease, &p["intent"], "approve");
    assert_eq!(code(&lost), "conflict", "{lost}");
    assert!(!lost.to_string().contains("precondition"), "{lost}");
    let replay = prepare(&mut w.ana, &lease, "M-2", "open", "m2", "r1");
    assert_eq!((replay["already_settled"].clone(), replay["result"]["code"].clone()), (json!(true), json!("conflict")), "{replay}");
    // Its snapshot let go: the next prepare reads the provider afresh.
    let after = lists(&w);
    let _ = prepare(&mut w.ana, &lease, "M-2", "open", "m3", "r1");
    assert!(lists(&w) > after && after > before, "read again after a lost compare-and-set ({before}, {after}, {})", lists(&w));
    *w.offline.fail_writes.lock().unwrap() = None;

    // The open hosted server: called by the hub, no machine, read-only.
    let lease = bound(&mut w, &page, &open_label, "read_only").await;
    assert_eq!(ids(&list(&mut w.ana, &lease)), ["M-1", "M-2"]);
    let calls = w.offline.calls();
    let Some(AdapterCall::Mcp { integration, host, tier, .. }) = calls.last() else { panic!("{calls:?}") };
    assert_eq!((integration.as_str(), host.clone(), *tier), ("coingecko", None, CapabilityTier::ReadOnly));

    // Its grant held to a named machine: a View's call runs at none, so
    // the hosted server serves none (the bound lease reads unavailable).
    w.ana.done("integration.set_access", json!({ "place": place, "integration_id": "coingecko", "all_profiles": true, "max_capability_tier": "read_only", "runtime": { "kind": "scoped", "nodes": { "kind": "specific", "nodes": [w.studio] } } }));
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert!(choice_labelled(&listed, &open_label).is_none(), "{listed}");
    let calls_before = w.offline.calls().len();
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    assert_eq!(w.offline.calls().len(), calls_before, "nothing ran");
}

// ------------------------------------- F3 follow-up: m1, m2, m7 (lifecycle)

/// As little of a device's line to the feed as a test needs.
struct Line {
    line: tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
}

impl Line {
    /// A device of Ana's paired and its line opened.
    async fn of_ana(w: &mut World) -> Line {
        let token = "a-token-for-anas-laptop";
        w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
        let address = w.hub.clients.as_ref().expect("listening for clients").address();
        Line::dial(address, token).await
    }

    async fn dial(address: std::net::SocketAddr, token: &str) -> Line {
        use futures_util::SinkExt;
        let (line, _) = tokio_tungstenite::connect_async(format!("ws://{address}")).await.expect("the feed's port");
        let mut line = Line { line };
        let hello: pill_proto::client::ClientFrame = serde_json::from_value(json!({ "t": "hello", "token": token })).unwrap();
        let bytes = pill_sync::codec::encode(&hello, pill_sync::codec::Packing::default()).to_vec();
        line.line.send(tokio_tungstenite::tungstenite::Message::Binary(bytes)).await.expect("the hello is sent");
        line.until("the welcome", |frame| matches!(frame, pill_proto::client::FeedFrame::Welcome(_)).then_some(())).await;
        line
    }

    async fn until<T>(&mut self, what: &str, mut wanted: impl FnMut(&pill_proto::client::FeedFrame) -> Option<T>) -> T {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        loop {
            let next = tokio::time::timeout(Duration::from_secs(20), self.line.next()).await.unwrap_or_else(|_| panic!("{what} in time"));
            let frame = match next {
                Some(Ok(Message::Binary(bytes))) => pill_sync::codec::decode::<pill_proto::client::FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's"),
                Some(Ok(_)) => continue,
                other => panic!("the line closed while waiting for {what}: {other:?}"),
            };
            if let Some(found) = wanted(&frame) {
                return found;
            }
        }
    }

    /// The next `reset` of `page`'s slot.
    async fn reset_of(&mut self, page: &SidebarPageId) -> pill_proto::client::ViewContractChanged {
        self.until("a View's slot reset", |frame| match frame {
            pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == pill_proto::view_contracts::ViewContractChange::Reset && &changed.page == page => Some(changed.clone()),
            _ => None,
        })
        .await
    }
}

/// `name` as Ana sends it from her paired device: once she has one, the
/// command line sets no integration up. Through the way in a device's
/// commands take, so no frame of its line is read past.
async fn from_her_device(w: &World, name: &str, args: Value) {
    let ana = w.hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap().into_iter().find(|member| member.role == pill_proto::MemberRole::Owner).expect("the owner").id;
    w.hub.way.send(pill_proto::Actor::Member { member: ana }, None, name, args, Vec::new()).await.unwrap_or_else(|why| panic!("`{name}`: {why}"));
}

/// The owner's own tracker plugin, kept approved (nothing connected).
fn add_tracker(w: &World) {
    w.hub.way.view_contracts().clear_adapter_catalog();
    let template: Value = serde_json::from_str(&std::fs::read_to_string(plugins_dir().join("template-integration/pill-plugin.json")).unwrap()).unwrap();
    let mut raw = template;
    raw["id"] = json!(CUSTOM);
    raw["name"] = json!("Tracker");
    raw["runtime"]["tier_subcommands"] = json!({ "read_only": [["items", "list"]] });
    raw["provides"] = json!(["work.items@1"]);
    raw["adapters"] = json!({ "work.items@1": { "version": "1.0.0", "mode": "read_only", "ops": { "list": { "kind": "cli", "argv": ["items", "list", "--json"], "result": { "items": "", "id": "/id", "rev": "/updatedAt", "fields": { "title": "/title", "state": { "pointer": "/state", "value_map": { "open": "open", "closed": "done" } } } } } } } });
    let text = serde_json::to_string(&raw).unwrap();
    w.hub
        .way
        .custom_plugins()
        .add(pill_hub::custom_plugins::StoredCustomPlugin {
            id: CUSTOM.into(),
            node: w.studio.clone(),
            file: "/plugins/tracker/pill-plugin.json".into(),
            state: pill_hub::custom_plugins::CustomPluginState::Ok,
            from: "file".into(),
            written_by: None,
            manifest_sha256: pill_hub::custom_plugins::sha256_of(&text),
            manifest_json: text,
            icon_svg: None,
            added_at: 1,
            approved_at: Some(1),
        })
        .unwrap();
}

/// The owner's own tracker plugin, approved, connected on the studio and
/// given to Home read-only.
async fn tracker(w: &mut World) {
    add_tracker(w);
    w.ana.done("integration.connect", json!({ "integration_id": CUSTOM, "default_node": w.studio }));
    let signed = w.ana.created("integration.profile_add", json!({ "integration_id": CUSTOM, "name": "Work", "slug": "work", "account_label": "me", "capability_tier": "read_only" }));
    common::signed_in(&w.hub, &signed).await;
    w.ana.done("integration.set_access", json!({ "place": { "kind": "home" }, "integration_id": CUSTOM, "all_profiles": true, "max_capability_tier": "read_only" }));
    let connection = connection_of(connections(&w.hub).await, CUSTOM);
    w.ana.done("integration.update", json!({ "connection": connection, "proxy_allowed": true }));
}

/// m1: the owner's own plugin changed or removed in place (no record
/// event says so): a lease on it goes at once, told `reset`, and fails
/// closed; nothing waits for a record event.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lifecycle_an_owners_plugin_changed_or_removed_lets_its_leases_go_at_once() {
    let mut w = world("vc-conformance-plugin-live").await;
    tracker(&mut w).await;
    let plugins = w.hub.way.custom_plugins().clone();
    let page = publish(&mut w, None, "work", "read_only");
    let lease = bound(&mut w, &page, "Tracker", "read_only").await;
    assert_eq!(ids(&list(&mut w.ana, &lease)), ["I_kwDOa1", "I_kwDOa2", "I_kwDOa3"]);
    let mut line = Line::of_ana(&mut w).await;
    let leases = w.hub.way.view_contracts().lease_count();

    // Changed in place, by the hub alone (no record command, so no record
    // event): the lease goes.
    plugins.update(CUSTOM, |p| p.approved_at = Some(2)).unwrap().expect("kept");
    let reset = line.reset_of(&page).await;
    assert_eq!(reset.slot, "tasks");
    assert_eq!(w.hub.way.view_contracts().lease_count(), leases - 1, "let go at once");
    assert_eq!(list(&mut w.ana, &lease), json!({ "ok": false, "code": "unavailable", "lease_gone": true }), "the old lease fails closed");
    // Its adapter unchanged: opened again, it serves.
    let v = version(&w.hub, &page).await;
    let lease = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);

    // Removed in place: the lease goes, opened again it reads unbound.
    plugins.remove(CUSTOM).unwrap().expect("kept");
    line.reset_of(&page).await;
    assert_eq!(list(&mut w.ana, &lease), json!({ "ok": false, "code": "unavailable", "lease_gone": true }));
    let v = version(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["slots"][0]["bound"], false, "gone: unbound");

    // Kept again (its connection, profile and access kept all along), then
    // removed by the owner's command (`integration.plugin_remove`): the same.
    add_tracker(&w);
    let lease = bound(&mut w, &page, "Tracker", "read_only").await;
    assert_eq!(list(&mut w.ana, &lease)["ok"], true);
    from_her_device(&w, "integration.plugin_remove", json!({ "plugin": CUSTOM })).await;
    line.reset_of(&page).await;
    assert_eq!(code(&list(&mut w.ana, &lease)), "unavailable");
    let v = version(&w.hub, &page).await;
    assert_eq!(read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["slots"][0]["bound"], false);
}

/// m2: a write waiting on an Inbox Ask past its time is let go and its
/// Ask taken back at a commit, at a close, and by the sweep alone, with
/// no prepare after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn effects_expired_asks_are_taken_back_at_commit_close_and_by_the_sweep() {
    let mut w = world("vc-conformance-expiry").await;
    gated(&w);
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    let (page, lease) = many_slots(&mut w, "three", 3).await;
    let contracts = w.hub.way.view_contracts().clone();
    assert_eq!(contracts.expire_asks(&w.hub.record, w.clock.now()).await, 0, "nothing past its time");

    // At a commit (of anything: here, an intent no one prepared).
    let first = prepare_on(&mut w.ana, &lease, "t1", "k1");
    assert_eq!(ask_state(&mut w.ana, &first["ask"]), "open");
    w.clock.advance(6 * 60 * 1000);
    assert_eq!(code(&commit(&mut w.ana, &lease, &json!("vci_00000000000000000000000000000000"), "approve")), "denied");
    assert_eq!(ask_state(&mut w.ana, &first["ask"]), "withdrawn", "taken back at a commit");

    // At a close (of any lease of the member's).
    let second = prepare_on(&mut w.ana, &lease, "t2", "k2");
    w.clock.advance(6 * 60 * 1000);
    let v = version(&w.hub, &page).await;
    let other = read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }))["lease"].as_str().unwrap().to_owned();
    assert_eq!(read(&mut w.ana, "view_contract.close", json!({ "lease": other }))["closed"], true);
    assert_eq!(ask_state(&mut w.ana, &second["ask"]), "withdrawn", "taken back at a close");

    // By the sweep alone: no prepare, commit or close.
    let third = prepare_on(&mut w.ana, &lease, "t3", "k3");
    w.clock.advance(6 * 60 * 1000);
    assert_eq!(ask_state(&mut w.ana, &third["ask"]), "open", "nothing ran yet");
    assert_eq!(contracts.expire_asks(&w.hub.record, w.clock.now()).await, 1, "one Ask taken back");
    assert_eq!(ask_state(&mut w.ana, &third["ask"]), "withdrawn", "taken back by the sweep");
    let owner = w.hub_owner().await;
    assert_eq!(contracts.open_asks(&owner, &page, w.clock.now()), 0);
    assert_eq!(contracts.expire_asks(&w.hub.record, w.clock.now()).await, 0, "once taken back, nothing more");
}

/// m7: an integration connected and switched off by the owner is neither a
/// source nor offered to connect; switched on again, it is a source again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn boundaries_a_connection_switched_off_is_neither_a_source_nor_offered_to_connect() {
    let mut w = world("vc-conformance-switched-off").await;
    w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("github", built_in("github"))]));
    let page = publish(&mut w, None, "work", "read_write");
    let listed = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    let connectable: Vec<&str> = slot(&listed)["connectable"].as_array().unwrap().iter().map(|c| c["integration"].as_str().unwrap()).collect();
    assert_eq!(connectable, ["github"], "never connected: offered to connect");
    connect(&mut w, "github", "admin", json!({ "kind": "home" }), "standard").await;
    assert_eq!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }))), ["GitHub \u{b7} Work"]);
    let github = connection_of(connections(&w.hub).await, "github");
    w.ana.done("integration.update", json!({ "connection": github, "enabled": false }));
    let off = read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }));
    assert!(integration_labels(&off).is_empty(), "switched off: no source: {off}");
    assert!(slot(&off)["connectable"].as_array().unwrap().is_empty(), "switched off: never offered to connect again: {off}");
    w.ana.done("integration.update", json!({ "connection": github, "enabled": true }));
    assert_eq!(integration_labels(&read(&mut w.ana, "view_contract.bindings_list", json!({ "page": page }))), ["GitHub \u{b7} Work"], "switched on again");
}

// ------------------------------------------- F3 follow-up: refresh watches

/// The refresh watch a sync carries, if it does: its id and fingerprint.
fn refresh_watch(sync: &pill_proto::wire::RoutineWatchSync, trigger: &str) -> Option<(String, String)> {
    sync.watches.iter().find(|w| w.integration.as_ref().is_some_and(|run| run.trigger_id == trigger && run.run.proxied)).map(|w| (w.routine.to_string(), w.fingerprint.clone()))
}

/// An adapter's `refresh` trigger runs on the machine that keeps its
/// profile while a lease reads it, once however many leases read it,
/// beside the routines' own watchers and never said to the record; each
/// event tells the leases to list again (nothing of it crossing), and the
/// last lease let go stops it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refresh_trigger_runs_while_a_lease_reads_it_and_tells_its_leases_to_list_again() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    use pill_proto::wire::{HubFrame, NodeFrame, RoutineWatchEventFrame, CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE};
    let mut w = world("vc-conf-refresh").await;
    let launch = w.launch.clone();
    connect(&mut w, "github", "admin", json!({ "kind": "project", "project": launch }), "standard").await;
    let address = format!("ws://{}", w.hub.node_address());
    let features = ["durable_steer", CAP_ROUTINE_SCRIPTS, INTEGRATION_TRIGGERS_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_PROFILES_V2_FEATURE, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE];
    let mut studio = match StandIn::hello_full(&address, w.studio.as_str(), "the-key-of-the-studio", None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    // Two Views and another machine, before a device is paired: the command
    // line publishes no View and lets no machine in after.
    let one = publish(&mut w, Some(&launch), "work", "read_only");
    let two = publish(&mut w, Some(&launch), "work-two", "read_only");
    let other = "nod_01JD0000000000000000000032";
    w.ana.done("node.pair", json!({ "id": other, "name": "Other", "public_key": pill_hub::keys::digest("the-key-of-the-other") }));
    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let feed = w.hub.clients.as_ref().expect("listening for clients").address();
    let mut line = Line::dial(feed, token).await;

    // Two Views read GitHub's profile: one watch of `issues.created` on the
    // studio, held in its sandbox.
    let first = bound(&mut w, &one, "GitHub", "read_only").await;
    let second = bound(&mut w, &two, "GitHub", "read_only").await;
    let (routine, fingerprint) = studio.until("the refresh watch", |f| if let HubFrame::RoutineWatchSync(sync) = f { refresh_watch(sync, "issues.created") } else { None }).await;
    assert_eq!(ids(&list(&mut w.ana, &first)).len(), 3);
    assert_eq!(ids(&list(&mut w.ana, &second)).len(), 3);
    let lists = w.offline.calls().len();

    // Its event: both Views told to list again, nothing of it said.
    studio.send(&NodeFrame::RoutineWatchEvent(RoutineWatchEventFrame { routine: routine.parse().unwrap(), fingerprint: fingerprint.clone(), instance: 1, seq: 1, at: 1_900_000_000_000, payloads: vec![json!({ "title": CANARY }).to_string()], dropped: 0 })).await;
    let mut told = std::collections::BTreeSet::new();
    while told.len() < 2 {
        let page = line
            .until("a slot told to list again", |frame| match frame {
                pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == pill_proto::view_contracts::ViewContractChange::Invalidate => Some(changed.page.clone()),
                _ => None,
            })
            .await;
        told.insert(page.to_string());
    }
    assert_eq!(told, [one.to_string(), two.to_string()].into_iter().collect());
    // Read afresh: the snapshot let go.
    w.offline.github.lock().unwrap().insert("I_kwDOa4".into(), ("New one".into(), "open".into(), 1));
    assert_eq!(ids(&list(&mut w.ana, &first)).len(), 4);
    assert!(w.offline.calls().len() > lists);
    // Never the record's: no routine, no run, no event carrying its words.
    let events = w.ana.events();
    assert!(!serde_json::to_string(&events).unwrap().contains(CANARY), "its payload never reaches the record");
    let runs = w.hub.record.read(|store| store.all::<Run>()).await.unwrap();
    assert!(runs.is_empty(), "no routine set off: {runs:?}");
    // Dropped, nothing told: the same line again, a line of another
    // fingerprint, and the right one from another machine.
    let event = |fingerprint: &str, seq: u64| NodeFrame::RoutineWatchEvent(RoutineWatchEventFrame { routine: routine.parse().unwrap(), fingerprint: fingerprint.to_owned(), instance: 1, seq, at: 1_900_000_000_000, payloads: vec![], dropped: 0 });
    studio.send(&event(&fingerprint, 1)).await;
    studio.send(&event("another-fingerprint", 2)).await;
    let mut stranger = match StandIn::hello_full(&address, other, "the-key-of-the-other", None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    stranger.send(&event(&fingerprint, 3)).await;
    line.quiet_of_invalidate(Duration::from_millis(800)).await;

    // The place's access let go (`integrations_moved`): its leases go, and
    // the watch with them.
    from_her_device(&w, "integration.set_access", json!({ "place": { "kind": "project", "project": launch }, "integration_id": "github", "all_profiles": false, "max_capability_tier": "read_only", "profiles": [] })).await;
    studio.until("the refresh watch stopped on access let go", |f| if let HubFrame::RoutineWatchSync(sync) = f { refresh_watch(sync, "issues.created").is_none().then_some(()) } else { None }).await;
    assert_eq!(code(&list(&mut w.ana, &first)), "unavailable");

    // Given again and read: it runs again. Its last lease let go: it stops.
    from_her_device(&w, "integration.set_access", json!({ "place": { "kind": "project", "project": launch }, "integration_id": "github", "all_profiles": true, "max_capability_tier": "standard" })).await;
    let v = version(&w.hub, &one).await;
    let again = read(&mut w.ana, "view_contract.open", json!({ "page": one, "version": v }))["lease"].as_str().unwrap().to_owned();
    studio.until("the refresh watch again", |f| if let HubFrame::RoutineWatchSync(sync) = f { refresh_watch(sync, "issues.created") } else { None }).await;
    read(&mut w.ana, "view_contract.close", json!({ "lease": again }));
    read(&mut w.ana, "view_contract.close", json!({ "lease": second }));
    studio.until("the refresh watch stopped", |f| if let HubFrame::RoutineWatchSync(sync) = f { refresh_watch(sync, "issues.created").is_none().then_some(()) } else { None }).await;
}

/// A refresh trigger is given no standard input, so one whose words name it
/// is never planned, at a level whose calls may be piped some too: the
/// adapter's other trigger runs in its place, and what its machine is told
/// says nothing of standard input, so its fingerprint stays as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refresh_trigger_naming_its_standard_input_is_never_planned() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    use pill_proto::wire::{HubFrame, CAP_ROUTINE_SCRIPTS, WIRE_FEATURES};
    // With the stream's words fine it is the one planned, before the poll.
    for (name, source, planned) in [("vc-conf-refresh-fine", "all", "issues.streamed"), ("vc-conf-refresh-stdin", "file:///dev/stdin", "issues.created")] {
        let mut w = world(name).await;
        let mut raw = tracker_cli();
        let mut stream = raw["triggers"][0].clone();
        for gone in ["poll_interval_secs", "cursor_field"] {
            stream.as_object_mut().unwrap().remove(gone);
        }
        stream["kind"] = json!("stream");
        stream["id"] = json!("issues.streamed");
        stream["command_args"] = json!(["issue", "watch", "--source", source, "--json"]);
        raw["triggers"].as_array_mut().unwrap().push(stream);
        raw["adapters"]["work.items@1"]["refresh"] = json!({ "stream": "issues.streamed", "poll": "issues.created" });
        w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry(TRACKER, raw)]));
        let launch = w.launch.clone();
        connect(&mut w, TRACKER, "standard", json!({ "kind": "project", "project": launch }), "standard").await;
        let features: Vec<&str> = WIRE_FEATURES.iter().copied().chain([CAP_ROUTINE_SCRIPTS, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).collect();
        let mut studio = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), w.studio.as_str(), "the-key-of-the-studio", None, false, &features).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        let page = publish(&mut w, Some(&launch), "work", "read_only");
        bound(&mut w, &page, "Issue Tracker", "read_only").await;
        let run = studio.until("a refresh watch", |f| if let HubFrame::RoutineWatchSync(sync) = f { sync.watches.iter().find_map(|watch| watch.integration.clone()) } else { None }).await;
        assert_eq!(run.trigger_id, planned, "{source}");
        assert!(run.run.proxied && !run.run.disallow_stdin, "{source}: {:?}", run.run);
    }
}

/// A View and a thread's live subscription on one trigger: one watcher,
/// under the View's own id; each event tells the View to list again, and the
/// thread of those its filter matches. Whoever leaves, the other goes on from
/// where it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_and_a_subscription_share_one_watcher_and_each_goes_on_without_the_other() {
    use pill_proto::integrations_exec::{INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_SANDBOX_FEATURE};
    use pill_proto::wire::{HubFrame, NodeFrame, RoutineWatchEventFrame, RoutineWatchSpec, CAP_ROUTINE_SCRIPTS, WIRE_FEATURES};
    let mut w = world_told("vc-conf-shared", Some("integration_subscriptions")).await;
    let launch = w.launch.clone();
    connect(&mut w, "github", "admin", json!({ "kind": "project", "project": launch }), "standard").await;
    let features: Vec<&str> = WIRE_FEATURES.iter().copied().chain([CAP_ROUTINE_SCRIPTS, INTEGRATION_SANDBOX_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE]).collect();
    let mut studio = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), w.studio.as_str(), "the-key-of-the-studio", None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let page = publish(&mut w, Some(&launch), "work", "read_only");
    let token = "a-token-for-anas-laptop";
    w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
    let feed = w.hub.clients.as_ref().expect("listening for clients").address();
    let mut line = Line::dial(feed, token).await;
    async fn watch(studio: &mut StandIn, what: &str, wanted: impl Fn(&RoutineWatchSpec) -> bool) -> RoutineWatchSpec {
        studio
            .until(what, |f| match f {
                HubFrame::RoutineWatchSync(sync) => match sync.watches.as_slice() {
                    [one] if wanted(one) => Some(one.clone()),
                    _ => None,
                },
                _ => None,
            })
            .await
    }
    async fn called(w: &World, thread: &ThreadId, call: &str, tool: &str, args: Value) -> Value {
        let (content, error) = Box::pin(w.hub.tools.call_as_thread(thread, call, tool, args)).await;
        assert_eq!(error, None, "{tool}");
        serde_json::from_str(&content).unwrap()
    }
    let shared = |spec: &RoutineWatchSpec| spec.integration.as_ref().unwrap().shared;
    let from = |spec: &RoutineWatchSpec| spec.integration.as_ref().unwrap().adopt.iter().map(|from| from.routine.clone()).collect::<Vec<_>>();

    let lease = bound(&mut w, &page, "GitHub", "read_only").await;
    let view = watch(&mut studio, "the View's own", |_| true).await;
    assert!(!shared(&view));
    let thread = ThreadId::parse(&w.ana.created("thread.create", json!({ "title": "Waits", "project": launch, "harness": "a-harness", "target": format!("node:{}", w.studio) }))).unwrap();
    let filter = json!({ "clauses": [{ "field": "author.login", "op": "eq", "value": "octo" }] });
    let made = called(&w, &thread, "c1", "integration_subscribe", json!({ "integration": "github", "trigger": "issues.created", "filter": filter })).await;
    let both = watch(&mut studio, "one for both", shared).await;
    assert_eq!(both.routine, view.routine, "under the View's own id");

    let event = |spec: &RoutineWatchSpec, seq: u64, author: &str| {
        let said = pill_proto::normalize_trigger_event("github", "work", "issues.created", None, Some("url"), json!({ "url": format!("u{seq}"), "title": CANARY, "author": { "login": author } }), 1);
        NodeFrame::RoutineWatchEvent(RoutineWatchEventFrame { routine: spec.routine.clone(), fingerprint: spec.fingerprint.clone(), instance: 1, seq, at: 1_900_000_000_000, payloads: vec![said.line()], dropped: 0 })
    };
    for (seq, author) in [(1, "eve"), (2, "octo")] {
        studio.send(&event(&both, seq, author)).await;
        line.until("the View told to list again", |frame| match frame {
            pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == pill_proto::view_contracts::ViewContractChange::Invalidate => Some(()),
            _ => None,
        })
        .await;
    }
    w.hub.settle().await;
    let taken = |read: &Value| read["subscriptions"][0]["event_count"].as_u64();
    assert_eq!(taken(&called(&w, &thread, "c2", "integration_subscriptions", json!({})).await), Some(1), "octo's alone");

    // The View closed: the subscription goes on from where it was.
    read(&mut w.ana, "view_contract.close", json!({ "lease": lease }));
    let left = watch(&mut studio, "the subscription's alone", |s| s.routine != view.routine).await;
    assert_eq!((shared(&left), from(&left)), (true, vec![view.routine.to_string()]));
    studio.send(&event(&left, 3, "octo")).await;
    // Opened again beside it, and then alone: its own id again.
    let v = version(&w.hub, &page).await;
    read(&mut w.ana, "view_contract.open", json!({ "page": page, "version": v }));
    w.hub.settle().await;
    assert_eq!(taken(&called(&w, &thread, "c3", "integration_subscriptions", json!({})).await), Some(2));
    called(&w, &thread, "c4", "integration_unsubscribe", json!({ "subscription_id": made["subscription_id"] })).await;
    let alone = watch(&mut studio, "the View's own again", |s| s.routine == view.routine).await;
    assert!(!shared(&alone) && from(&alone).last() == Some(&left.routine.to_string()), "{:?}", from(&alone));
}

/// A hosted server whose one tool lists what it is given.
struct HostedItems(Mutex<Vec<Value>>, std::sync::atomic::AtomicUsize);

impl pill_hub::remote_mcp::Transport for HostedItems {
    async fn send(&self, request: pill_hub::remote_mcp::HttpRequest) -> Result<pill_hub::remote_mcp::HttpResponse, String> {
        let body: Value = serde_json::from_slice(&request.body).unwrap_or_default();
        let result = match body["method"].as_str().unwrap_or_default() {
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": {} }),
            "tools/list" => json!({ "tools": [{ "name": "list_items", "annotations": { "readOnlyHint": true } }] }),
            "tools/call" => {
                self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                json!({ "structuredContent": { "items": self.0.lock().unwrap().clone() }, "content": [] })
            }
            _ => return Ok(pill_hub::remote_mcp::HttpResponse { status: 202, ..Default::default() }),
        };
        let said = json!({ "jsonrpc": "2.0", "id": body["id"], "result": result });
        Ok(pill_hub::remote_mcp::HttpResponse { status: 200, headers: vec![("content-type".into(), "application/json".into())], body: said.to_string().into_bytes() })
    }
}

/// A View filled from a hosted MCP server is told to list again by the hub's
/// own poll of it, while a lease reads it and no longer; nothing of what the
/// poll read reaches the View. Where the hub offers no such trigger, none runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_view_of_a_hosted_server_is_refreshed_by_the_hubs_own_poll() {
    use std::sync::atomic::Ordering;
    for (name, told) in [("vc-conf-hosted-poll", "integration_mcp_triggers"), ("vc-conf-hosted-none", "-integration_mcp_triggers")] {
        let offered = !told.starts_with('-');
        let mut w = world_told(name, Some(told)).await;
        let mut open = mcp_fixture("coingecko", "read_only");
        open["triggers"] = json!([{ "kind": "mcp_poll", "id": "items.changed", "name": "Items", "tool_name": "list_items", "poll_interval_secs": 5, "items_path": "items", "dedupe_key": "id", "diff_fields": ["state"] }]);
        open["triggers_policy"] = json!("enabled");
        open.as_object_mut().unwrap().remove("triggers_none_reason");
        open["adapters"]["work.items@1"]["refresh"] = json!({ "poll": "items.changed" });
        let label = label_of("coingecko", &open);
        w.hub.way.view_contracts().register_adapter_catalog(Catalog::of([entry("coingecko", open)]));
        let server = Arc::new(HostedItems(Mutex::new(vec![json!({ "id": "M-1", "state": "open", "note": CANARY })]), Default::default()));
        w.hub.way.mcp().expect("the hub's MCP servers").set_remote_transport(server.clone());
        let launch = w.launch.clone();
        connect(&mut w, "coingecko", "read_only", json!({ "kind": "project", "project": launch }), "read_only").await;
        // Before a device is paired: the local key publishes no View after.
        let page = publish(&mut w, Some(&launch), "work", "read_only");
        let token = "a-token-for-anas-laptop";
        w.ana.created("device.pair", json!({ "name": "Ana's laptop", "public_key": pill_hub::keys::digest(token) }));
        let feed = w.hub.clients.as_ref().expect("listening for clients").address();
        let mut line = Line::dial(feed, token).await;

        let lease = bound(&mut w, &page, &label, "read_only").await;
        if !offered {
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert_eq!(server.1.load(Ordering::SeqCst), 0);
            continue;
        }
        let by = std::time::Instant::now() + Duration::from_secs(30);
        while server.1.load(Ordering::SeqCst) == 0 {
            assert!(std::time::Instant::now() < by, "the hub polls it");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server.0.lock().unwrap()[0]["state"] = json!("done");
        line.until("the View told to list again", |frame| match frame {
            pill_proto::client::FeedFrame::ViewContractChanged(changed) if changed.kind == pill_proto::view_contracts::ViewContractChange::Invalidate => {
                assert!(!serde_json::to_string(changed).unwrap().contains(CANARY));
                Some(())
            }
            _ => None,
        })
        .await;
        read(&mut w.ana, "view_contract.close", json!({ "lease": lease }));
        tokio::time::sleep(Duration::from_secs(1)).await;
        let asked = server.1.load(Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(6)).await;
        assert_eq!(server.1.load(Ordering::SeqCst), asked, "nobody reads it: not asked");
    }
}

impl Line {
    /// No slot told to list again within `quiet`.
    async fn quiet_of_invalidate(&mut self, quiet: Duration) {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        let until = tokio::time::Instant::now() + quiet;
        loop {
            let Ok(next) = tokio::time::timeout_at(until, self.line.next()).await else { return };
            if let Some(Ok(Message::Binary(bytes))) = next {
                let frame = pill_sync::codec::decode::<pill_proto::client::FeedFrame>(&bytes, 64 << 20).expect("a frame of the feed's");
                if let pill_proto::client::FeedFrame::ViewContractChanged(changed) = frame {
                    assert_ne!(changed.kind, pill_proto::view_contracts::ViewContractChange::Invalidate, "a dropped line told a slot to list again: {changed:?}");
                }
            }
        }
    }
}
