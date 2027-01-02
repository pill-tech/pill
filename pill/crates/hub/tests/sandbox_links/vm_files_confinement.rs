//! A thread in an Isolated VM reads, lists, searches and shows no file on
//! any of the owner's machines through the hub, its VM's own host included,
//! named or not: refused before any machine is asked, by every tool that
//! would. It still reads the uploads the hub keeps that it may use
//! (`node: "hub"`), and nothing else of the hub's machine. A file it sends
//! by its path is read inside its own folder alone. Its tool list and its
//! prompt say so. Nor does it do any step of the owner's integration setup,
//! or read, look up or change a harness's sign-in or updates on a machine.
//! Any other thread does each as before.
//!
//! Run with `cargo test -p pill-hub --test sandbox_links vm_files_confinement::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::integrations_exec::{
    IntegrationAnswer, IntegrationOp, IntegrationResult, INTEGRATION_CUSTOM_PLUGINS_FEATURE, INTEGRATION_EGRESS_CONFINEMENT_FEATURE, INTEGRATION_EXEC_FEATURE, INTEGRATION_OWNER_STEP_INPUT_FEATURE, INTEGRATION_OWNER_STEP_STREAM_FEATURE, INTEGRATION_PROFILES_V2_FEATURE,
    INTEGRATION_RUNTIME_V3_FEATURE, INTEGRATION_SANDBOX_FEATURE,
};
use pill_proto::vm::{VmDriverKind, VmReport, VmSettings};
use pill_proto::wire::{CAP_PAGE_ACTIONS, FilePiece, FoundFrame, HarnessSignInAction, HarnessSignInStateFrame, HarnessUpdatesAction, HarnessUpdatesState, HubFrame, NodeFrame, ReadFile, FILES_AGENT_READS_FEATURE, FILES_REVEAL_FEATURE, FILES_V2_FEATURE, HARNESS_SIGN_IN_FEATURE, HARNESS_UPDATES_FEATURE, HELPER_IN_VM_FEATURE};
use pill_proto::{Actor, Command, Envelope, IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const KEY: &str = "the-key-the-studio-was-given";
const REFUSED: &str = "in an isolated VM cannot read files on the owner's machines";

struct World {
    _scratch: Scratch,
    data: std::path::PathBuf,
    hub: Hub,
    member: Client,
    node: StandIn,
    node_id: NodeId,
    project: String,
    /// In the machine's VM by its own target.
    inside: ThreadId,
    /// In it by its project's (`locked`).
    inherits: ThreadId,
    /// On the machine.
    outside: ThreadId,
    /// Outside any project, in the VM: Home's tools.
    home: ThreadId,
}

/// The studio's line to `hub`, welcomed.
async fn line_of(hub: &Hub, node_id: &NodeId) -> StandIn {
    line_saying(hub, node_id, &[]).await
}

/// [`line_of`], its node saying `more` too.
async fn line_saying(hub: &Hub, node_id: &NodeId, more: &[&str]) -> StandIn {
    // It runs integrations, signs harnesses in and updates them too, so an
    // order for one would be sent to it.
    let mut features = vec![
        "durable_steer",
        "microvm",
        FILES_V2_FEATURE,
        FILES_AGENT_READS_FEATURE,
        FILES_REVEAL_FEATURE,
        INTEGRATION_EXEC_FEATURE,
        INTEGRATION_SANDBOX_FEATURE,
        INTEGRATION_EGRESS_CONFINEMENT_FEATURE,
        INTEGRATION_PROFILES_V2_FEATURE,
        INTEGRATION_RUNTIME_V3_FEATURE,
        INTEGRATION_CUSTOM_PLUGINS_FEATURE,
        INTEGRATION_OWNER_STEP_STREAM_FEATURE,
        INTEGRATION_OWNER_STEP_INPUT_FEATURE,
        HARNESS_SIGN_IN_FEATURE,
        HARNESS_UPDATES_FEATURE,
        CAP_PAGE_ACTIONS,
    ];
    features.extend(more);
    match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), KEY, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

impl World {
    /// The hub stopped and started again on what it kept, the studio
    /// connected to it again.
    async fn restart(self) -> World {
        let World { _scratch, data, hub, member, node, node_id, project, inside, inherits, outside, home } = self;
        let owner = hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap().remove(0).id;
        drop((member, node));
        hub.stop().await;
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        let hub = Hub::start(config, Arc::new(ManualClock::at(T0))).await.unwrap();
        let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        let node = line_of(&hub, &node_id).await;
        said_connected(&hub, &node_id).await;
        World { _scratch, data, hub, member, node, node_id, project, inside, inherits, outside, home }
    }
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let node_id: NodeId = IdGen::new().id(1);
    member.done("node.pair", json!({ "id": node_id, "name": "studio", "public_key": pill_hub::keys::digest(KEY) }));
    let mut node = line_of(&hub, &node_id).await;
    said_connected(&hub, &node_id).await;
    // The hub asks each machine it first sees what it has, by itself:
    // answered here, so any look after it is one a thread caused (one
    // asked while it was on would have joined it, unseen).
    let look = node.until("the hub's own look", |frame| if let HubFrame::LookAround(order) = frame { Some(order.id.clone()) } else { None }).await;
    node.send(&NodeFrame::Found(FoundFrame { id: look, ..FoundFrame::default() })).await;
    let report = VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() };
    let command = Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: node_id.clone(), report });
    hub.record.apply(Envelope::new("vm-reported", Actor::Hub, command)).await.unwrap();

    let vm = format!("vm:{node_id}");
    let project = member.created("project.create", json!({ "name": "Site" }));
    let locked = member.created("project.create", json!({ "name": "Locked down" }));
    member.done("project.set_target", json!({ "project": locked, "target": vm }));
    let mut thread = |args: Value| ThreadId::parse(&member.created("thread.create", args)).unwrap();
    let inside = thread(json!({ "project": project, "title": "In the VM", "target": vm }));
    let inherits = thread(json!({ "project": locked, "title": "In its project's VM" }));
    let outside = thread(json!({ "project": project, "title": "On the machine" }));
    let home = thread(json!({ "title": "Home, in the VM", "target": vm }));
    World { _scratch: scratch, data, hub, member, node, node_id, project, inside, inherits, outside, home }
}

fn read(client: &mut Client, name: &str, args: Value) -> Value {
    client.ask(json!({ "do": "read", "name": name, "args": args }))
}

/// A read by `thread` past its tools' own refusal, as the handler answers it:
/// refused there too.
async fn read_past_tools(w: &World, thread: &ThreadId, name: &str, args: Value) -> Result<Value, String> {
    let way = &w.hub.way;
    let with = pill_hub::registry::ReadWith { now: T0, transcripts: None, past: None, places: None, way: Some(way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
    Box::pin(pill_hub::board::read(&w.hub.record, &with, &Actor::Thread { thread: thread.clone() }, name, args)).await
}

/// Whether a frame has a machine look at, search or show files, run git, or
/// do anything of an integration's or of a harness's sign-in or updates.
fn of_files(frame: &HubFrame) -> bool {
    matches!(
        frame,
        HubFrame::ReadFile(_)
            | HubFrame::ListFolder(_)
            | HubFrame::SearchFiles(_)
            | HubFrame::FindFiles(_)
            | HubFrame::ListVolumes(_)
            | HubFrame::RecentFiles(_)
            | HubFrame::RevealFile(_)
            | HubFrame::ReadChanges(_)
            | HubFrame::ReadRewind(_)
            | HubFrame::DetectLocalSkills(_)
            | HubFrame::ReadMachineTelemetry(_)
            | HubFrame::GitBundleExport(_)
            | HubFrame::GitBundleCheckBase(_)
            | HubFrame::GitBundleApply(_)
            | HubFrame::LookAround(_)
            | HubFrame::CheckConnection(_)
            | HubFrame::PageActionRun(_)
            | HubFrame::VaultCardFill(_)
            | HubFrame::VaultLoginFill(_)
            | HubFrame::Integration(_)
            | HubFrame::HarnessSignIn(_)
            | HubFrame::HarnessUpdates(_)
    )
}

async fn nothing_asked(node: &mut StandIn) {
    let until = tokio::time::Instant::now() + Duration::from_millis(500);
    while let Ok(frame) = node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(!of_files(&frame), "the machine was asked {frame:?}");
    }
}

fn order_of(frame: &HubFrame) -> Option<ReadFile> {
    if let HubFrame::ReadFile(order) = frame { Some(order.clone()) } else { None }
}

fn said(order: &ReadFile, text: &str) -> NodeFrame {
    NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: text.len() as u64, length: text.len() as u64, text: Some(text.into()), ..FilePiece::default() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_reads_no_file_on_any_machine() {
    let mut w = world("vm-reads-nothing").await;
    let key = "/Users/me/.ssh/id_ed25519";
    let calls = [
        ("files.read_from_node", json!({ "path": key })),
        ("files.list_on_node", json!({ "path": "/Users/me/.ssh" })),
        ("files.grep", json!({ "path": "/Users/me", "query": "PRIVATE KEY" })),
        ("files.find", json!({ "query": "id_ed25519" })),
        ("files.volumes", json!({})),
        ("files.recent", json!({})),
        ("files.reveal", json!({ "path": key })),
    ];
    for thread in [&w.inside, &w.inherits, &w.home] {
        let mut client = connect_thread(&w.hub, thread, T0);
        for (name, args) in &calls {
            // Refused as a tool, in words of its own; showing a file is
            // Home's tool alone, so a project's thread is told that.
            let refused = match *name {
                "files.reveal" if thread != &w.home => "is not one of this thread's tools",
                "files.read_from_node" | "files.list_on_node" => REFUSED,
                _ => "is refused to a thread in an isolated VM",
            };
            // The machine by its name, by its id, and left out.
            for node in [Some("studio"), Some(w.node_id.as_str()), None] {
                let mut args = args.clone();
                if let Some(node) = node {
                    args["node"] = json!(node);
                }
                let past = read_past_tools(&w, thread, name, args.clone()).await.expect_err(name);
                assert!(past.contains(REFUSED), "{name} {node:?}: {past}");
                let answer = read(&mut client, name, args);
                assert_eq!(answer["ok"], false, "{name} {node:?}: {answer}");
                assert!(answer["error"].as_str().unwrap_or_default().contains(refused), "{name} {node:?}: {answer}");
            }
        }
    }
    nothing_asked(&mut w.node).await;

    // A thread on the machine reads it, as before.
    let mut client = connect_thread(&w.hub, &w.outside, T0);
    let pending = tokio::task::spawn_blocking(move || read(&mut client, "files.read_from_node", json!({ "node": "studio", "path": "/srv/a.txt" })));
    let order = w.node.until("the read", order_of).await;
    assert!(order.unrestricted, "{order:?}");
    w.node.send(&said(&order, "as ever")).await;
    let answer = pending.await.unwrap();
    assert_eq!(answer["result"]["piece"]["text"], "as ever", "{answer}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_reads_its_own_uploads_from_the_hub_and_nothing_past_them() {
    let mut w = world("vm-reads-uploads").await;
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let elsewhere = w.member.created("project.create", json!({ "name": "Elsewhere" }));
    let keep = |bytes: &[u8], name: &str, project: &str| {
        let kept = pill_hub::attachments::keep_upload(&stores, bytes, Some(name), Some("text/plain"), T0).unwrap();
        pill_hub::attachments::carry(&stores.uploads, &kept.id, &project.parse().unwrap());
        std::fs::canonicalize(&kept.path).unwrap()
    };
    let (mine, theirs) = (keep(b"The brief.", "brief.txt", &w.project), keep(b"Not yours.", "other.txt", &elsewhere));
    let mut client = connect_thread(&w.hub, &w.inside, T0);
    let hub = |path: &std::path::Path| json!({ "node": "hub", "path": path });

    let answer = read(&mut client, "files.read_from_node", hub(&mine));
    assert_eq!(answer["result"]["piece"]["text"], "The brief.", "{answer}");
    let answer = read(&mut client, "files.list_on_node", hub(mine.parent().unwrap()));
    assert_eq!(answer["result"]["page"]["entries"][0]["name"], "brief.txt", "{answer}");

    let data = std::fs::canonicalize(&w.data).unwrap();
    let uploads = std::fs::canonicalize(&stores.uploads).unwrap();
    let outside = vec![theirs.clone(), data.join("keys.db"), uploads.clone(), uploads.join(".index"), mine.join("../../../../keys.db"), "/etc/passwd".into(), "~/.ssh/id_ed25519".into()];
    #[cfg(unix)]
    let outside = {
        let link = mine.parent().unwrap().join("link.txt");
        std::os::unix::fs::symlink(&theirs, &link).unwrap();
        [outside, vec![link]].concat()
    };
    for path in &outside {
        for name in ["files.read_from_node", "files.list_on_node"] {
            let answer = read(&mut client, name, hub(path));
            assert_eq!(answer["ok"], false, "{name} {}: {answer}", path.display());
            assert!(!answer.to_string().contains("Not yours."), "{answer}");
        }
    }
    nothing_asked(&mut w.node).await;
}

/// What a thread sends by a path (`channel_send`'s attachments, an ask's
/// media, a reply's picture, a wiki picture) is read, from a VM, on its
/// VM's host and inside its own folder there alone: never on the machine or
/// in the folder its row names from before it was put in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_a_vm_thread_sends_by_its_path_is_held_to_its_own_folder() {
    let mut w = world("vm-sends-its-own").await;
    let elsewhere: NodeId = IdGen::new().id(9);
    // Each lived on another machine and in a project's folder before.
    for thread in [&w.inside, &w.inherits] {
        let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1, '$.folder', '/srv/site') WHERE id = ?2", [elsewhere.as_str(), thread.as_str()]).unwrap(), 1);
    }
    let send = |thread: &ThreadId, path: String| {
        let (files, record, thread) = (w.hub.nodes.files(), w.hub.record.clone(), thread.clone());
        tokio::spawn(async move { files.thread_file(&record, &thread, &path, false, 1 << 20).await.map(|(_, bytes)| bytes).map_err(|why| why.to_string()) })
    };
    let own = |thread: &ThreadId, file: &str| format!("/Users/me/.pill/node/threads/{thread}/{file}");
    for thread in [w.inside.clone(), w.inherits.clone()] {
        for path in ["/Users/me/.ssh/id_ed25519".to_owned(), "~/notes.txt".into(), "/srv/site/plan.md".into(), own(&w.outside, "a.png"), format!("{}/../../x", own(&thread, "a"))] {
            let why = send(&thread, path.clone()).await.unwrap().unwrap_err();
            assert!(why.contains("only from its own folder") || why.contains("climb out"), "{path}: {why}");
        }
    }
    nothing_asked(&mut w.node).await;
    for thread in [w.inside.clone(), w.inherits.clone()] {
        // In full: asked of its VM's host, held to the folder.
        let path = own(&thread, "a.png");
        let pending = send(&thread, path.clone());
        let order = w.node.until("the read", order_of).await;
        assert!(!order.unrestricted && order.within.is_empty() && order.thread.as_ref() == Some(&thread) && order.path == path, "{order:?}");
        w.node.send(&said(&order, "x")).await;
        assert_eq!(pending.await.unwrap(), Ok(b"x".to_vec()));
        // By its name alone: taken where the machine says it read it.
        for (read_at, taken) in [(own(&thread, "a.png"), true), ("/srv/site/a.png".to_owned(), false)] {
            let pending = send(&thread, "a.png".into());
            let order = w.node.until("the read", order_of).await;
            assert_eq!(order.path, "a.png");
            w.node.send(&said(&ReadFile { path: read_at, ..order }, "x")).await;
            assert_eq!(pending.await.unwrap().is_ok(), taken);
        }
    }
    // One set to run on the machine while its turn runs in the VM: its own
    // folder on the VM's host still, and nothing else there.
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    let moved = json!({ "node": w.node_id, "target": format!("node:{}", w.node_id), "turn_in_vm": true });
    raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [moved.to_string().as_str(), w.outside.as_str()]).unwrap();
    let why = send(&w.outside, "/Users/me/notes.txt".into()).await.unwrap().unwrap_err();
    assert!(why.contains("only from its own folder"), "{why}");
    let path = own(&w.outside, "a.png");
    let pending = send(&w.outside, path.clone());
    let order = w.node.until("the read", order_of).await;
    assert!(!order.unrestricted && order.path == path, "{order:?}");
    w.node.send(&said(&order, "x")).await;
    assert_eq!(pending.await.unwrap(), Ok(b"x".to_vec()));
    raw.execute("UPDATE r_thread SET body = json_remove(body, '$.turn_in_vm', '$.target') WHERE id = ?1", [w.outside.as_str()]).unwrap();
    // One on the machine sends any file there, as before.
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.node', ?1) WHERE id = ?2", [w.node_id.as_str(), w.outside.as_str()]).unwrap();
    let pending = send(&w.outside, "/Users/me/notes.txt".into());
    let order = w.node.until("the read", order_of).await;
    assert!(order.unrestricted, "{order:?}");
    w.node.send(&said(&order, "x")).await;
    assert!(pending.await.unwrap().is_ok());
}

/// What else would have a machine run git, or a program, or look at its own
/// disk for a thread in a VM is refused before the machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_has_no_machine_run_anything_for_it() {
    let mut w = world("vm-runs-nothing").await;
    for tool in ["branch_publish", "branch_fetch", "git_fetch"] {
        for thread in [&w.inside, &w.inherits] {
            let (_, error) = pill_hub::git_handoff::call(&w.hub.way, thread, tool, &json!({ "handoff": "gho_1", "branch": "main" })).await;
            assert!(error.as_deref().unwrap_or_default().contains("git would run outside the VM"), "{tool}: {error:?}");
        }
    }
    let mut client = connect_thread(&w.hub, &w.home, T0);
    let page = "spg_01JD0000000000000000000001";
    for (name, args) in [
        ("thread.changes", json!({ "thread": w.home })),
        ("thread.rewind_preview", json!({ "thread": w.home, "message_seq": 1 })),
        ("node.detect_local_skills", json!({ "node": w.node_id })),
        ("node.telemetry", json!({ "node": w.node_id })),
        ("git.detect", json!({})),
        ("git.verify", json!({ "forge": "github", "login": "octo", "sign_in": { "kind": "cli", "node": w.node_id, "program": "gh" } })),
        ("sidebar_page.action_preflight", json!({ "page": page })),
        ("memory.detect", json!({})),
        ("sidebar_page.action_run", json!({ "page": page, "action": "prs" })),
    ] {
        let past = read_past_tools(&w, &w.home, name, args.clone()).await.expect_err(name);
        assert!(past.contains("isolated VM"), "{name}: {past}");
        let answer = read(&mut client, name, args);
        assert!(answer["error"].as_str().unwrap_or_default().contains("isolated VM"), "{name}: {answer}");
    }
    // Sent as commands, past any tool's own refusal.
    for (name, args) in [
        ("secret.card_fill", json!({ "card": "TRAVEL_CARD", "field": "card_number", "node": w.node_id, "target": "T1", "selector": "#cc" })),
        ("secret.login_fill", json!({ "login": "SHOP", "field": "password", "node": w.node_id, "target": "T1", "selector": "#pw" })),
    ] {
        let refused = w.hub.way.send(Actor::Thread { thread: w.home.clone() }, None, name, args, vec![]).await.expect_err(name);
        assert!(refused.to_string().contains("in an isolated VM fills no card or login"), "{name}: {refused}");
    }
    // Every tool held from it, called by its name though never listed.
    for tool in pill_hub::tools::VM_HELD {
        let (content, error) = w.hub.tools.call_as_thread(&w.home, &format!("held-{tool}"), tool, json!({})).await;
        assert!(content.is_empty() && error.as_deref().unwrap_or_default().contains("isolated VM"), "{tool}: {content} {error:?}");
    }
    nothing_asked(&mut w.node).await;
    // The same check of a Git account, out of the VM, does ask the machine:
    // what was not seen above would have been.
    w.member.done("thread.set_target", json!({ "thread": w.home, "target": format!("node:{}", w.node_id) }));
    let (record, way, home, node_id) = (w.hub.record.clone(), w.hub.way.clone(), w.home.clone(), w.node_id.clone());
    let asked = tokio::spawn(async move {
        let with = pill_hub::registry::ReadWith { now: T0, transcripts: None, past: None, places: None, way: Some(way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
        let args = json!({ "forge": "github", "login": "octo", "sign_in": { "kind": "cli", "node": node_id, "program": "gh" } });
        Box::pin(pill_hub::board::read(&record, &with, &Actor::Thread { thread: home }, "git.verify", args)).await
    });
    let look = w.node.until("the look of a check out of the VM", |frame| if let HubFrame::LookAround(order) = frame { Some(order.id.clone()) } else { None }).await;
    w.node.send(&NodeFrame::Found(FoundFrame { id: look, ..FoundFrame::default() })).await;
    assert!(asked.await.unwrap().is_ok());
}

/// A View's action runs a program on one of the owner's machines: no thread
/// kept off them runs one or has one checked, however its row says it is
/// kept (an Isolated VM, a cloud sandbox of its own or a provider's pool, an
/// Agent-Managed server, or through the thread it helps), its target set to
/// the machine since or not. A thread on the machine may, as may the member.
/// What else is held from an Isolated VM alone is held from no sandbox: the
/// owner's integration setup is held from a VM's thread, an Agent-Managed
/// server's and whoever helps either, never from a cloud sandbox's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_kept_thread_runs_or_checks_a_views_action() {
    use pill_hub::integrations::{setup_thread_owner, SETUP_CONTAINED_REFUSED, SETUP_VM_REFUSED};
    use pill_hub::sidebar_page_actions::{CONTAINED_RUN, READS_ONLY_RUN, VM_RUN};
    let mut w = world("vm-view-actions").await;
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let patch = |table: &str, id: &str, with: Value| {
        assert_eq!(raw.execute(&format!("UPDATE {table} SET body = json_patch(body, ?1) WHERE id = ?2"), [with.to_string().as_str(), id]).unwrap(), 1, "{table} {id}");
    };
    // A provider's pool sandbox, and an Agent-Managed server.
    let provider = "sbx_01JD0000000000000000000001";
    let mut joined = |name: &str, n: &str| w.member.created("node.pair", json!({ "name": name, "public_key": format!("sha256:{}", n.repeat(32)) }));
    let (pool, server) = (joined("bt-1f2e", "4d"), joined("staging", "5e"));
    patch("r_node", &pool, json!({ "sandbox": provider }));
    patch("r_node", &server, json!({ "agent_managed": { "integration_id": "hetzner-cloud", "integration_name": "Hetzner Cloud", "profile_id": "ipf_01M9A5T4XQ0S44Q5BAK8ENDVZC", "label": "Staging", "created_at": T0 } }));

    let node_id = w.node_id.clone();
    let on_machine = format!("node:{node_id}");
    let running = |more: Value| {
        let mut row = json!({ "state": "running", "running_since": T0, "target": on_machine });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    };
    let project = w.project.clone();
    let mut n = 0;
    let mut thread = |w: &mut World, with: Value| {
        n += 1;
        let made = w.member.created("thread.create", json!({ "project": project, "title": format!("Thread {n}") }));
        patch("r_thread", &made, with);
        ThreadId::parse(&made).unwrap()
    };
    let helps = |parent: &ThreadId| running(json!({ "parent": { "thread": parent, "as": "helper" }, "turn_unsaid": true }));

    let vm = w.inside.clone();
    let vm_turn = thread(&mut w, running(json!({ "node": node_id, "turn_in_vm": true })));
    let boxed = thread(&mut w, json!({ "target": "sandbox:auto" }));
    let lives_boxed = thread(&mut w, running(json!({ "sandbox_provider": provider })));
    let legacy = thread(&mut w, running(json!({ "turn_in_sandbox": true })));
    let legacy_whose = thread(&mut w, running(json!({ "turn_sandbox_provider": provider })));
    let turn = "trn_01JD0000000000000000000001";
    let raced = thread(&mut w, running(json!({ "turn": turn, "turn_off_machines": turn })));
    let pooled = thread(&mut w, running(json!({ "node": pool })));
    let served = thread(&mut w, running(json!({ "node": server })));
    let to_server = thread(&mut w, json!({ "target": format!("node:{server}") }));
    // Each with why it sets up no integration of the owner's either, if it
    // does not: a cloud sandbox's thread does, by its own row or whom it helps.
    let (in_vm, as_vm, in_cloud) = (Some(SETUP_VM_REFUSED), Some(SETUP_CONTAINED_REFUSED), None);
    let mut kept = vec![("in a VM", vm.clone(), VM_RUN, in_vm), ("a VM's turn, set to the machine since", vm_turn.clone(), VM_RUN, in_vm)];
    for (what, by, why, setup) in [
        ("a VM's", &vm, VM_RUN, in_vm),
        ("a moved VM turn's", &vm_turn, VM_RUN, in_vm),
        ("a sandbox's", &legacy, CONTAINED_RUN, in_cloud),
        ("a server's", &served, CONTAINED_RUN, as_vm),
        ("a pool's", &pooled, CONTAINED_RUN, in_cloud),
    ] {
        let helper = thread(&mut w, helps(by));
        kept.push((what, thread(&mut w, helps(&helper)), why, setup));
        kept.push((what, helper, why, setup));
    }
    let gone = ThreadId::parse("thr_01JD0000000000000000000001").unwrap();
    // Held as in a VM, where whoever runs it is not known.
    kept.push(("whom it helps is not there", thread(&mut w, helps(&gone)), VM_RUN, in_vm));
    let ring = thread(&mut w, json!({}));
    patch("r_thread", ring.as_str(), helps(&ring));
    for (what, id, setup) in [
        ("set to a sandbox", &boxed, in_cloud),
        ("living in a sandbox", &lives_boxed, in_cloud),
        ("in a sandbox, a row from before", &legacy, in_cloud),
        ("in a sandbox, its provider alone said", &legacy_whose, in_cloud),
        ("placed in a sandbox as it was moved", &raced, in_cloud),
        ("in a provider's pool", &pooled, in_cloud),
        ("on an Agent-Managed server", &served, as_vm),
        ("set to an Agent-Managed server", &to_server, as_vm),
    ] {
        kept.push((what, id.clone(), CONTAINED_RUN, setup));
    }
    let page = "spg_01JD0000000000000000000001";
    let calls = [("sidebar_page.action_run", json!({ "page": page, "action": "prs" })), ("sidebar_page.action_preflight", json!({ "page": page }))];
    for (what, id, why, setup) in &kept {
        for (name, args) in &calls {
            assert_eq!(read_past_tools(&w, id, name, args.clone()).await.expect_err(name), *why, "{what}: {name}");
        }
        let owner = setup_thread_owner(&w.hub.way, id).await;
        match setup {
            Some(refused) => assert_eq!(owner, Err((*refused).to_owned()), "{what}"),
            None => assert!(matches!(owner, Ok(Actor::Member { .. })), "{what}: {owner:?}"),
        }
    }
    // One that helps itself reads as one that only reads, and so runs none
    // for that; it may have one checked no more than any kept thread.
    for ((name, args), why) in calls.iter().zip([READS_ONLY_RUN, VM_RUN]) {
        assert_eq!(read_past_tools(&w, &ring, name, args.clone()).await.expect_err(name), why, "helps itself: {name}");
    }
    assert_eq!(setup_thread_owner(&w.hub.way, &ring).await, Err(SETUP_VM_REFUSED.to_owned()), "helps itself");
    for (name, args) in &calls {
        assert!(read_past_tools(&w, &gone, name, args.clone()).await.expect_err(name).contains("the record does not have"), "{name}");
    }

    // On the machine, its row naming it or not yet, and a helper beside one:
    // past the wall, to be told there is no such page. The member too.
    let bare = thread(&mut w, running(json!({ "node": node_id })));
    let beside = thread(&mut w, helps(&bare));
    let bare_reads = [w.outside.clone(), bare, beside];
    for id in &bare_reads {
        for (name, args) in &calls {
            let why = read_past_tools(&w, id, name, args.clone()).await.expect_err(name);
            assert!(why != VM_RUN && why != CONTAINED_RUN && why.contains(page), "{id}: {name}: {why}");
        }
        let setup = setup_thread_owner(&w.hub.way, id).await;
        assert!(matches!(setup, Ok(Actor::Member { .. })), "{id}: {setup:?}");
    }
    for (name, args) in &calls {
        let answer = read(&mut w.member, name, args.clone());
        assert!(answer["error"].as_str().unwrap_or_default().contains(page), "{name}: {answer}");
    }

    // The reads held from a VM alone: a sandbox's thread is held from none of
    // them by this, and a VM's turn is, whatever it was set to since.
    for (id, held) in [(&legacy, false), (&served, false), (&vm_turn, true)] {
        let answer = read_past_tools(&w, id, "thread.rewind_preview", json!({ "thread": id, "message_seq": 1 })).await;
        assert_eq!(answer.as_ref().is_err_and(|why| why.contains("isolated VM")), held, "{id}: {answer:?}");
    }
    nothing_asked(&mut w.node).await;
}

async fn row_until(hub: &Hub, thread: &ThreadId, what: &str, wanted: impl Fn(&pill_proto::Thread) -> bool) -> pill_proto::Thread {
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let id = thread.clone();
        let row = hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap();
        if wanted(&row) {
            return row;
        }
        assert!(tokio::time::Instant::now() < until, "waited for {what}: {row:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A thread of `project`'s, or of none, whose turn runs on the machine: in its
/// VM (`vm`) or not (`node`).
async fn running_at(w: &mut World, at: &str, project: Option<&str>) -> ThreadId {
    // Added by the first thread made so.
    let _ = w.member.cmd("harness.add", json!({ "name": "a-harness", "version": "1" }));
    let mut create = json!({ "title": "Moves out", "harness": "a-harness", "target": format!("{at}:{}", w.node_id) });
    if let Some(project) = project {
        create["project"] = json!(project);
    }
    let thread = ThreadId::parse(&w.member.created("thread.create", create)).unwrap();
    w.member.done("thread.send", json!({ "thread": thread, "text": "Go" }));
    let turn = w.node.until("its turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
    assert_eq!((&turn.thread, turn.isolated.is_some()), (&thread, at == "vm"), "the premise: where it is sent");
    w.node.applied(&turn.id).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, 1, started()))).await;
    row_until(&w.hub, &thread, "its turn there", |row| row.state == pill_proto::ThreadState::Running && !row.turn_unsaid && row.turn_in_vm == (at == "vm")).await;
    thread
}

/// [`running_at`], its turn over.
async fn ran_at(w: &mut World, at: &str, project: Option<&str>) -> ThreadId {
    let thread = running_at(w, at, project).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
    row_until(&w.hub, &thread, "its turn over", |row| row.state != pill_proto::ThreadState::Running && !row.turn_in_vm).await;
    thread
}

/// A thread whose turn ran in the VM, set to run on `then` since and at rest.
async fn moved_out_of_the_vm(w: &mut World, then: &NodeId) -> ThreadId {
    moved_out_of_the_vm_in(w, then, None).await
}

/// [`moved_out_of_the_vm`], a thread of `project`'s.
async fn moved_out_of_the_vm_in(w: &mut World, then: &NodeId, project: Option<&str>) -> ThreadId {
    let thread = ran_at(w, "vm", project).await;
    w.member.done("thread.set_target", json!({ "thread": thread, "target": format!("node:{then}") }));
    w.hub.settle().await;
    thread
}

/// `helper`'s row, as one `parent` started.
async fn helps_from_now(w: &World, helper: &ThreadId, parent: &ThreadId) {
    let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let under = json!({ "parent": { "thread": parent, "as": "helper" } });
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [under.to_string().as_str(), helper.as_str()]).unwrap(), 1);
    drop(raw);
    w.hub.settle().await;
}

/// `parent`'s harness asks to give `helper` a task: leave, no leave, or a wait
/// (`None`).
async fn asks_for(w: &mut World, parent: &ThreadId, helper: &ThreadId) -> Option<Result<(), String>> {
    asks_saying(w, parent, helper, None).await
}

/// [`asks_for`], the machine saying whether `parent` is in its VM.
async fn asks_saying(w: &mut World, parent: &ThreadId, helper: &ThreadId, in_vm: Option<bool>) -> Option<Result<(), String>> {
    let asked = pill_proto::wire::HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Moves out".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm };
    w.node.send(&NodeFrame::Helper(asked)).await;
    leave_of(w, helper).await
}

async fn leave_of(w: &mut World, helper: &ThreadId) -> Option<Result<(), String>> {
    w.node
        .until("its leave", |frame| match frame {
            HubFrame::HelperGranted(given) if &given.helper == helper => Some(Some(Ok(()))),
            HubFrame::HelperRefused(no) if &no.helper == helper => Some(Some(Err(no.reason.clone()))),
            HubFrame::HelperQueued(waits) if &waits.helper == helper => Some(None),
            _ => None,
        })
        .await
}

/// `thread` is held as one in a VM is, by its list, by every tool that acts on
/// a machine, and where each is done past them: nothing is asked of one. In a
/// project it is the Hive, made with no role: a tool that is no Hive's is not
/// its to call, in a VM or not. Outside one, branch handoffs are not.
async fn held_as_in_the_vm(w: &mut World, thread: &ThreadId, in_project: bool, what: &str) {
    let (_, list) = w.hub.tools.list_for(thread).await;
    for tool in pill_hub::tools::VM_HELD {
        assert!(!list.iter().any(|listed| listed.name == *tool), "{what}: {tool} is listed");
        let (content, error) = w.hub.tools.call_as_thread(thread, &format!("held-{what}-{tool}"), tool, json!({})).await;
        let its_own = !in_project || pill_hub::tools::allowed(tool, &pill_hub::tools::AssistantCaller::Hive);
        let why = if its_own { "isolated VM" } else { "is not one of this thread's tools" };
        assert!(content.is_empty() && error.as_deref().unwrap_or_default().contains(why), "{what}: {tool}: {content} {error:?}");
    }
    let key = "/Users/me/.ssh/id_ed25519";
    for node in ["studio", w.node_id.as_str()] {
        for (name, args) in [("files.read_from_node", json!({ "node": node, "path": key })), ("files.grep", json!({ "node": node, "path": "/Users/me", "query": "PRIVATE KEY" })), ("files.volumes", json!({ "node": node }))] {
            let past = read_past_tools(w, thread, name, args).await.expect_err(name);
            assert!(past.contains(REFUSED), "{what}: {name} on {node}: {past}");
        }
    }
    for tool in ["branch_publish", "branch_fetch", "git_fetch"].into_iter().filter(|_| in_project) {
        let (_, error) = pill_hub::git_handoff::call(&w.hub.way, thread, tool, &json!({ "handoff": "gho_1", "branch": "main" })).await;
        assert!(error.as_deref().unwrap_or_default().contains("git would run outside the VM"), "{what}: {tool}: {error:?}");
    }
    let fill = json!({ "login": "SHOP", "field": "password", "node": w.node_id, "target": "T1", "selector": "#pw" });
    let refused = w.hub.way.send(Actor::Thread { thread: thread.clone() }, None, "secret.login_fill", fill, vec![]).await.expect_err("a fill");
    assert!(refused.to_string().contains("in an isolated VM fills no card or login"), "{what}: {refused}");
    assert!(pill_hub::integrations::setup_thread_owner(&w.hub.way, thread).await.is_err(), "{what}: sets an integration up");
    nothing_asked(&mut w.node).await;
}

/// A thread left in the VM, set to run on the machine since, is held at rest as
/// one in the VM by everything it calls. Its next turn, on the machine, is
/// opened as one there, told of what the VM keeps from it, and once it is
/// placed there it is held from none of that.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_left_in_the_vm_is_held_at_rest_and_opened_on_the_machine() {
    for in_project in [false, true] {
        let mut w = world(&format!("vm-left-at-rest-{in_project}")).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let thread = moved_out_of_the_vm_in(&mut w, &mac, in_project.then_some(project.as_str())).await;
        held_as_in_the_vm(&mut w, &thread, in_project, "at rest").await;

        w.member.done("thread.send", json!({ "thread": thread, "text": "And then" }));
        let turn = w.node.until("its next turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
        assert!(turn.thread == thread && turn.isolated.is_none(), "the premise: sent to the machine itself");
        // A project's brief alone says where files are reached from.
        if in_project {
            let opening = turn.opening.expect("another opening than in the VM");
            let said = opening.rules.join("\n");
            assert!(said.contains("`files_read_from_node`") && !said.contains("You run in an Isolated VM"), "opened as in the VM: {said}");
        }
        w.node.applied(&turn.id).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&thread, 3, started()))).await;
        row_until(&w.hub, &thread, "its turn on the machine", |row| !row.turn_unsaid && row.turn_placed_in_vm.is_none()).await;
        // Refused for what they ask alone: found with `tool_find`, not listed.
        for tool in ["files_grep", "files_volumes"] {
            let (content, error) = w.hub.tools.call_as_thread(&thread, &format!("placed-{tool}"), tool, json!({ "node": "nowhere", "path": "/srv", "query": "x" })).await;
            let why = error.unwrap_or_default();
            assert!(!why.contains("isolated VM") && !why.contains("is not one of this thread's tools"), "{tool}, placed on the machine: {content} {why}");
        }
        let past = read_past_tools(&w, &thread, "files.read_from_node", json!({ "node": "nowhere", "path": "/srv/a.txt" })).await.expect_err("no such machine");
        assert!(!past.contains(REFUSED), "{past}");
    }
}

/// A helper that ran on the machine itself, given a task by a thread in the VM
/// there: that one's harness runs it in the VM, so it is held as one in it by
/// everything it calls, though its own row names the machine: by the mark that
/// task left on it, and by whom it helps alone where a task from before that was
/// marked left none. By a thread on the machine, it is held from none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_of_the_machines_given_a_task_from_the_vm_is_held_in_it() {
    for (at, in_project) in [("vm", false), ("vm", true), ("node", true)] {
        let mut w = world(&format!("vm-helper-of-the-machine-{at}-{in_project}")).await;
        let project = w.project.clone();
        let project = in_project.then_some(project.as_str());
        let helper = ran_at(&mut w, "node", project).await;
        let parent = running_at(&mut w, at, project).await;
        helps_from_now(&w, &helper, &parent).await;
        assert_eq!(asks_for(&mut w, &parent, &helper).await, Some(Ok(())), "{at}");
        let row = row_until(&w.hub, &helper, "its run", |row| row.state == pill_proto::ThreadState::Running).await;
        assert!(!row.turn_in_vm && row.turn_node.is_none() && row.node.as_ref() == Some(&w.node_id), "{at}, the premise: its row names the machine: {row:?}");
        assert_eq!(row.turn_placed_in_vm.is_some(), at == "vm", "{at}: {row:?}");
        if at == "vm" {
            held_as_in_the_vm(&mut w, &helper, in_project, "given a task from the VM").await;
            let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_remove(body, '$.turn_placed_in_vm') WHERE id = ?1", [helper.as_str()]).unwrap(), 1);
            drop(raw);
            w.hub.settle().await;
            row_until(&w.hub, &helper, "its mark gone", |row| row.turn_placed_in_vm.is_none()).await;
            held_as_in_the_vm(&mut w, &helper, in_project, "by whom it helps alone").await;
        } else {
            let past = read_past_tools(&w, &helper, "files.read_from_node", json!({ "node": "nowhere", "path": "/srv/a.txt" })).await.expect_err("no such machine");
            assert!(!past.contains(REFUSED), "{past}");
        }
    }
}

/// A helper left in the VM, given a task while its project is on hold, waits;
/// let go of the queue, it is noted as sent to no VM where the thread it helps
/// is on the machine, and still as sent there where that one is in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_let_go_of_the_queue_is_out_of_the_vm_beside_a_parent_on_the_machine_alone() {
    for at in ["node", "vm"] {
        let mut w = world(&format!("vm-helper-queued-{at}")).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let sent_to_vm = |w: &World, thread: &ThreadId| w.hub.transcripts.view(thread).and_then(|view| view.sent_to_vm).map(|node| *node);
        let helper = ran_at(&mut w, "vm", Some(&project)).await;
        w.member.done("thread.set_target", json!({ "thread": helper, "target": format!("node:{mac}") }));
        let parent = running_at(&mut w, at, Some(&project)).await;
        helps_from_now(&w, &helper, &parent).await;
        assert_eq!(sent_to_vm(&w, &helper), Some(mac.clone()), "{at}, the premise");

        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_for(&mut w, &parent, &helper).await, None, "{at}: it waits");
        assert_eq!(sent_to_vm(&w, &helper), Some(mac.clone()), "{at}: while it waits, as it was");
        w.member.done("project.resume", json!({ "project": project }));
        assert_eq!(leave_of(&mut w, &helper).await, Some(Ok(())), "{at}: let go of");
        w.hub.settle().await;
        let in_vm = at == "vm";
        assert_eq!(sent_to_vm(&w, &helper), in_vm.then(|| mac.clone()), "{at}");
        let row = row_until(&w.hub, &helper, "its run", |row| row.state == pill_proto::ThreadState::Running).await;
        assert_eq!(row.turn_placed_in_vm.is_some(), in_vm, "{at}: {row:?}");
    }
}

/// A helper asked for beside a parent on the machine, which waits in the queue
/// while that parent is sent into the VM there, is noted as sent there too as it
/// is let go of, though asked for from outside one: what its node begins of it by
/// itself is taken for in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_let_go_of_the_queue_is_in_the_vm_its_parent_was_sent_to_since() {
    for says in [None, Some(false)] {
        let mut w = world(&format!("vm-parent-sent-since-{}", says.is_some())).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let helper = ran_at(&mut w, "node", Some(&project)).await;
        let parent = running_at(&mut w, "node", Some(&project)).await;
        helps_from_now(&w, &helper, &parent).await;
        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &helper, says).await, None, "{says:?}: it waits");
        let sent_to_vm = |w: &World| w.hub.transcripts.view(&helper).and_then(|view| view.sent_to_vm).map(|node| *node);
        assert_eq!(sent_to_vm(&w), None, "{says:?}: the premise");

        w.hub.transcripts.set(&parent, pill_hub::transcripts::Meta::SentToVm(Some(mac.clone())));
        w.member.done("project.resume", json!({ "project": project }));
        assert_eq!(leave_of(&mut w, &helper).await, Some(Ok(())), "{says:?}: let go of");
        w.hub.settle().await;
        assert_eq!(sent_to_vm(&w), Some(mac), "{says:?}");
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 3, started()))).await;
        row_until(&w.hub, &helper, "its run, in the VM", |row| row.turn_in_vm).await;
    }
}

/// A run asked for beside a parent on the machine, in a thread that is no helper
/// of its, which waits in the queue while that parent is sent into the VM there,
/// is refused as it is let go of: its turn is over, and it is noted as sent to no
/// VM. Its parent on the machine still, it is given leave as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_not_its_helper_let_go_of_the_queue_is_refused_its_parent_sent_to_the_vm_since() {
    for (says, sent) in [(None, true), (Some(false), true), (Some(false), false)] {
        let mut w = world(&format!("vm-other-sent-since-{}-{sent}", says.is_some())).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let other = ran_at(&mut w, "node", Some(&project)).await;
        let parent = running_at(&mut w, "node", Some(&project)).await;
        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &other, says).await, None, "{says:?}, {sent}: it waits");

        if sent {
            w.hub.transcripts.set(&parent, pill_hub::transcripts::Meta::SentToVm(Some(mac)));
        }
        w.member.done("project.resume", json!({ "project": project }));
        let answer = leave_of(&mut w, &other).await;
        w.hub.settle().await;
        let noted = w.hub.transcripts.view(&other).and_then(|view| view.sent_to_vm);
        assert!(noted.is_none(), "{says:?}, {sent}: {noted:?}");
        if sent {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{says:?}: {answer:?}");
            row_until(&w.hub, &other, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
        } else {
            assert_eq!(answer, Some(Ok(())), "{says:?}: as ever");
            row_until(&w.hub, &other, "its run", |row| row.state == pill_proto::ThreadState::Running).await;
        }
    }
}

/// So too where it is a thread that one helps that is sent into the VM while the
/// run waits: the hub's note of the one that asked says nothing of it, and the
/// record does, whatever its machine said as it asked. With nobody sent there, it
/// is given leave as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_not_its_helper_let_go_of_the_queue_is_refused_one_its_parent_helps_sent_to_the_vm_since() {
    for (says, sent) in [(None, true), (Some(false), true), (Some(false), false)] {
        let mut w = world(&format!("vm-other-top-sent-since-{}-{sent}", says.is_some())).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let project = w.project.clone();
        let other = ran_at(&mut w, "node", Some(&project)).await;
        // Its parent is run by the harness of the one it helps, placed by no
        // one: outside the project, which alone goes on hold.
        let top = running_at(&mut w, "node", None).await;
        let parent: ThreadId = IdGen::new().id(now_ms());
        assert_eq!(asks_saying(&mut w, &top, &parent, Some(false)).await, Some(Ok(())), "{says:?}, {sent}: the premise: a helper");
        w.node.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
        row_until(&w.hub, &parent, "its run", |row| row.state == pill_proto::ThreadState::Running && !row.turn_in_vm).await;
        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &other, says).await, None, "{says:?}, {sent}: it waits");

        if sent {
            w.node.send(&NodeFrame::Entry(mark_piece(&top, 2, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
            row_until(&w.hub, &top, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
            w.member.done("thread.set_target", json!({ "thread": top, "target": format!("vm:{}", w.node_id) }));
            w.member.done("thread.send", json!({ "thread": top, "text": "On, in the VM" }));
            let turn = w.node.until("its turn in the VM", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
            assert!(turn.thread == top && turn.isolated.is_some(), "the premise: sent to the VM");
            w.node.applied(&turn.id).await;
            w.node.send(&NodeFrame::Entry(mark_piece(&top, 3, started()))).await;
            row_until(&w.hub, &top, "its turn in the VM", |row| row.turn_in_vm).await;
        }
        let noted = w.hub.transcripts.view(&parent).and_then(|view| view.sent_to_vm);
        assert!(noted.is_none(), "{says:?}, {sent}: the premise: the hub notes nothing of the one that asked: {noted:?}");
        w.member.done("project.resume", json!({ "project": project }));
        let answer = leave_of(&mut w, &other).await;
        w.hub.settle().await;
        if sent {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{says:?}: {answer:?}");
            row_until(&w.hub, &other, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
        } else {
            assert_eq!(answer, Some(Ok(())), "{says:?}: as ever");
            row_until(&w.hub, &other, "its run", |row| row.state == pill_proto::ThreadState::Running).await;
        }
    }
}

/// A helper asked for from the VM by its machine's word alone, which is that
/// thread's helper no more by the time it is let go of the queue, a fork of it, a
/// thread handed off from it or another's helper, is refused, and noted as sent
/// to no VM. Its helper still, it is given leave there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_asked_for_from_the_vm_is_refused_once_let_go_of_the_queue_as_no_helper() {
    for link in ["helper", "fork", "handoff", "another's"] {
        let mut w = world(&format!("vm-helper-no-more-{}", link.replace('\'', ""))).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let helper = ran_at(&mut w, "node", Some(&project)).await;
        let parent = running_at(&mut w, "node", Some(&project)).await;
        helps_from_now(&w, &helper, &parent).await;
        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &helper, Some(true)).await, None, "{link}: it waits");
        let sent_to_vm = |w: &World, thread: &ThreadId| w.hub.transcripts.view(thread).and_then(|view| view.sent_to_vm).map(|node| *node);
        assert_eq!((sent_to_vm(&w, &parent), sent_to_vm(&w, &helper)), (None, None), "{link}: the premise: its machine's word alone");

        let under = if link == "another's" { json!({ "thread": w.outside, "as": "helper" }) } else { json!({ "thread": parent, "as": link }) };
        let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [json!({ "parent": under }).to_string().as_str(), helper.as_str()]).unwrap(), 1);
        drop(raw);
        w.hub.settle().await;
        w.member.done("project.resume", json!({ "project": project }));
        let answer = leave_of(&mut w, &helper).await;
        w.hub.settle().await;
        if link == "helper" {
            assert_eq!(answer, Some(Ok(())), "{link}: as ever");
            assert_eq!(sent_to_vm(&w, &helper), Some(mac), "{link}");
        } else {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{link}: {answer:?}");
            assert_eq!(sent_to_vm(&w, &helper), None, "{link}");
            row_until(&w.hub, &helper, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
        }
    }
}

/// A thread that never ran, let go of the queue and refused, is left with no
/// token, in `keys.db` or out of it: one is made only as leave is given.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_refused_as_it_is_let_go_of_the_queue_is_made_no_token() {
    for refused in [true, false] {
        let mut w = world(&format!("vm-refused-no-token-{refused}")).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let parent = running_at(&mut w, "node", Some(&project)).await;
        let other = ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": "Never ran", "harness": "a-harness", "target": format!("node:{mac}") }))).unwrap();
        let keys = w.data.join("keys.db");
        let kept = |thread: &ThreadId| {
            let raw = rusqlite::Connection::open(&keys).unwrap();
            raw.busy_timeout(Duration::from_secs(5)).unwrap();
            raw.query_row("SELECT count(*) FROM token WHERE thread = ?1", [thread.as_str()], |row| row.get::<_, i64>(0)).unwrap()
        };
        assert_eq!(kept(&parent), 1, "{refused}: the premise: one that ran has one");
        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &other, Some(false)).await, None, "{refused}: it waits");
        assert_eq!((kept(&other), w.hub.tokens.has(&other)), (0, false), "{refused}: none while it waits");

        if refused {
            w.hub.transcripts.set(&parent, pill_hub::transcripts::Meta::SentToVm(Some(mac)));
        }
        w.member.done("project.resume", json!({ "project": project }));
        let answer = leave_of(&mut w, &other).await;
        if refused {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{answer:?}");
            row_until(&w.hub, &other, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
        } else {
            assert_eq!(answer, Some(Ok(())), "as ever");
        }
        w.hub.settle().await;
        assert_eq!((kept(&other), w.hub.tokens.has(&other)), (i64::from(!refused), !refused), "{refused}: made as leave is given alone");
    }
}

/// A run started at once, never queued, is made a token only once it may have
/// leave too: a thread that is no helper of the one that asked, whom that one
/// helps in the VM by the time its turn has started, is refused, with no token
/// in `keys.db` or out of it. A token of its own from before stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_refused_leave_at_once_is_made_no_token() {
    for (sent, had) in [(true, false), (true, true), (false, false)] {
        let mut w = world(&format!("vm-refused-at-once-{sent}-{had}")).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let top = running_at(&mut w, "node", None).await;
        let parent: ThreadId = IdGen::new().id(now_ms());
        assert_eq!(asks_saying(&mut w, &top, &parent, Some(false)).await, Some(Ok(())), "{sent}, {had}: the premise: a helper");
        w.node.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
        row_until(&w.hub, &parent, "its run", |row| row.state == pill_proto::ThreadState::Running && !row.turn_in_vm).await;
        let other = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "Never ran", "harness": "a-harness", "target": format!("node:{}", w.node_id) }))).unwrap();
        w.hub.settle().await;
        let token = had.then(|| w.hub.tokens.for_thread(&other, now_ms()).unwrap());
        if sent {
            // As its turn starts: past what is asked before, and before its leave.
            let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
            raw.busy_timeout(Duration::from_secs(5)).unwrap();
            raw.execute_batch(&format!(
                "CREATE TRIGGER sent AFTER UPDATE ON r_thread WHEN NEW.id = '{other}' AND json_extract(NEW.body, '$.state') = 'running' \
                 BEGIN UPDATE r_thread SET body = json_set(body, '$.turn_placed_in_vm', json_extract(body, '$.turn')) WHERE id = '{top}'; END"
            ))
            .unwrap();
        }
        let answer = asks_saying(&mut w, &parent, &other, Some(false)).await;
        if sent {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{had}: {answer:?}");
            row_until(&w.hub, &other, "its turn over", |row| row.state != pill_proto::ThreadState::Running && row.last_turn.is_some()).await;
        } else {
            assert_eq!(answer, Some(Ok(())), "as ever");
        }
        w.hub.settle().await;
        let raw = rusqlite::Connection::open(w.data.join("keys.db")).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        let kept: i64 = raw.query_row("SELECT count(*) FROM token WHERE thread = ?1", [other.as_str()], |row| row.get(0)).unwrap();
        let has = had || !sent;
        assert_eq!((kept, w.hub.tokens.has(&other)), (i64::from(has), has), "{sent}, {had}: made as leave is given alone");
        if let Some(token) = token {
            assert_eq!(w.hub.tokens.for_thread(&other, now_ms()).unwrap(), token, "the one it had");
        }
    }
}

/// `keys.db` keeps no new token, as when its disk is full, until told otherwise.
fn no_tokens_made(data: &std::path::Path, none: bool) {
    let raw = rusqlite::Connection::open(data.join("keys.db")).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    raw.execute_batch(if none { "CREATE TRIGGER full BEFORE INSERT ON token BEGIN SELECT RAISE(ABORT, 'the disk is full'); END" } else { "DROP TRIGGER full" }).unwrap();
}

/// A helper let go of the queue whose token cannot be made is refused, its node
/// told why, its turn over, and nothing is noted of it: one that never ran is
/// made on no machine and sent to no VM, and one left in the VM is still noted as
/// sent there, though it would have run on the machine. Given leave once a token
/// can be made, each is noted as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_let_go_of_the_queue_whose_token_cannot_be_made_is_left_as_it_was() {
    for left_in_vm in [false, true] {
        let mut w = world(&format!("vm-no-token-made-{left_in_vm}")).await;
        w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        let (mac, project) = (w.node_id.clone(), w.project.clone());
        let on_mac = format!("node:{mac}");
        let helper = if left_in_vm {
            let helper = ran_at(&mut w, "vm", Some(&project)).await;
            w.member.done("thread.set_target", json!({ "thread": helper, "target": on_mac }));
            w.hub.tokens.forget(&helper).unwrap();
            helper
        } else {
            w.member.harness("a-harness");
            ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": "Never ran", "harness": "a-harness", "target": on_mac }))).unwrap()
        };
        let parent = running_at(&mut w, "node", Some(&project)).await;
        helps_from_now(&w, &helper, &parent).await;
        // Asked for from the VM, by its machine's word, it would be noted as sent
        // there; asked for outside it, one left there as sent to none.
        let says = Some(!left_in_vm);
        // Made there, on which machine, and in which one's VM.
        let noted = |w: &World| {
            let view = w.hub.transcripts.view(&helper).unwrap_or_default();
            (view.created, view.node, view.sent_to_vm.map(|node| *node))
        };
        let before = noted(&w);
        if left_in_vm {
            assert_eq!(before.2.as_ref(), Some(&mac), "the premise: sent to the VM there");
        } else {
            assert_eq!(before, (false, None, None), "the premise: it never ran");
        }

        w.member.done("project.pause", json!({ "project": project, "reason": "On hold" }));
        assert_eq!(asks_saying(&mut w, &parent, &helper, says).await, None, "{left_in_vm}: it waits");
        assert_eq!((noted(&w), w.hub.tokens.has(&helper)), (before.clone(), false), "{left_in_vm}: while it waits");
        no_tokens_made(&w.data, true);
        w.member.done("project.resume", json!({ "project": project }));
        let answer = leave_of(&mut w, &helper).await;
        assert!(matches!(&answer, Some(Err(why)) if why.contains("could not make its token") && why.contains("the disk is full")), "{left_in_vm}: {answer:?}");
        row_until(&w.hub, &helper, "its turn over", |row| row.state != pill_proto::ThreadState::Running).await;
        w.hub.settle().await;
        assert_eq!((noted(&w), w.hub.tokens.has(&helper)), (before, false), "{left_in_vm}: as it was");

        no_tokens_made(&w.data, false);
        assert_eq!(asks_saying(&mut w, &parent, &helper, says).await, Some(Ok(())), "{left_in_vm}: asked for again");
        w.hub.settle().await;
        assert_eq!((noted(&w), w.hub.tokens.has(&helper)), ((true, Some(mac.clone()), (!left_in_vm).then_some(mac)), true), "{left_in_vm}: as ever");
    }
}

/// A thread the record has in the VM, of which the hub kept no note that it sent
/// it there (from before it did, or its transcripts put back), starts nothing in a
/// thread that is no helper of its, whatever its machine says or leaves unsaid.
/// One on the machine, only set to run in the VM next, does where its machine says
/// it is in none, and not where nothing is said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_the_record_alone_has_in_the_vm_starts_nothing_in_a_thread_not_its_helper() {
    for (at, reads, says, starts) in [
        ("vm", true, Some(false), false),
        ("vm", true, None, false),
        ("vm", false, None, false),
        ("vm", false, Some(false), false),
        ("set to it", true, Some(false), true),
        ("set to it", true, None, false),
        ("set to it", false, Some(false), false),
        ("node", false, None, true),
    ] {
        let what = |when: &str| format!("{at}, reads {reads}, says {says:?}: {when}");
        let mut w = world(&format!("vm-record-alone-{}-{reads}-{}", at.replace(' ', "-"), says.is_some())).await;
        if reads {
            w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        }
        let other = ran_at(&mut w, "node", None).await;
        let parent = running_at(&mut w, if at == "vm" { "vm" } else { "node" }, None).await;
        if at == "set to it" {
            w.member.done("thread.set_target", json!({ "thread": parent, "target": format!("vm:{}", w.node_id) }));
        }
        w.hub.transcripts.set(&parent, pill_hub::transcripts::Meta::SentToVm(None));
        w.hub.settle().await;
        assert!(w.hub.transcripts.view(&parent).is_some_and(|view| view.sent_to_vm.is_none()), "{}", what("the premise: no note of it"));

        let before = row_until(&w.hub, &other, "it", |_| true).await;
        let answer = asks_saying(&mut w, &parent, &other, says).await;
        let after = row_until(&w.hub, &other, "it", |_| true).await;
        if starts {
            assert_eq!((answer, after.state), (Some(Ok(())), pill_proto::ThreadState::Running), "{}", what("as ever"));
        } else {
            assert!(matches!(&answer, Some(Err(why)) if why.contains("only in helpers of its own")), "{}: {answer:?}", what("refused"));
            assert_eq!((after.rev, after.state), (before.rev, before.state), "{}", what("nothing is written of it"));
        }
    }
}

/// Where `helper` is, as the record and the hub's own note have it: set to run in
/// a VM, marked as in one and for certain, and noted as sent to one.
async fn in_vm_as_said(w: &World, helper: &ThreadId) -> (bool, bool, bool, bool) {
    w.hub.settle().await;
    let row = row_until(&w.hub, helper, "it", |_| true).await;
    let vm = pill_proto::targets::ExecTarget::Vm { node: w.node_id.clone() };
    let sent = w.hub.transcripts.view(helper).and_then(|view| view.sent_to_vm);
    assert!(row.turn_vm_host.is_none() && sent.as_deref().is_none_or(|node| node == &w.node_id), "on another machine: {row:?} {sent:?}");
    (row.target == Some(vm), row.turn_placed_in_vm.is_some(), row.turn_vm_marked, sent.is_some())
}

/// The machine's word that a thread the hub sent to its VM is not in it is not
/// taken, nor is it missed where nothing is said: what that thread starts is in
/// the VM for certain, new or there already, and it starts nothing in a thread
/// that is no helper of its.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_word_takes_nothing_out_of_the_vm_the_hub_sent_it_to() {
    for (n, (reads, says)) in [(true, Some(false)), (true, Some(true)), (true, None), (false, None), (false, Some(false))].into_iter().enumerate() {
        let what = |when: &str| format!("reads {reads}, says {says:?}: {when}");
        let mut w = world(&format!("vm-word-not-taken-{n}")).await;
        if reads {
            w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        }
        let helper = ran_at(&mut w, "node", None).await;
        let other = ran_at(&mut w, "node", None).await;
        let parent = running_at(&mut w, "vm", None).await;
        helps_from_now(&w, &helper, &parent).await;

        let new: ThreadId = IdGen::new().id(now_ms());
        assert_eq!(asks_saying(&mut w, &parent, &new, says).await, Some(Ok(())), "{}", what("a new one"));
        assert_eq!(in_vm_as_said(&w, &new).await, (true, true, true, true), "{}", what("a new one"));
        assert_eq!(asks_saying(&mut w, &parent, &helper, says).await, Some(Ok(())), "{}", what("one there already"));
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, true, true, true), "{}", what("one there already"));

        let before = row_until(&w.hub, &other, "it", |_| true).await;
        let refused = asks_saying(&mut w, &parent, &other, says).await;
        assert!(matches!(&refused, Some(Err(why)) if why.contains("only in helpers of its own")), "{}: {refused:?}", what("no helper of its"));
        let after = row_until(&w.hub, &other, "it", |_| true).await;
        assert_eq!((after.rev, after.state), (before.rev, before.state), "{}", what("nothing is written of it"));

        // Its node begins the new one's run, which the hub sent nowhere.
        w.node.send(&NodeFrame::Entry(mark_piece(&new, 1, started()))).await;
        let row = row_until(&w.hub, &new, "its run", |row| row.turn_in_vm).await;
        assert_eq!(row.node.as_ref(), Some(&w.node_id), "{}", what("begun in the VM"));
    }
}

/// The machine's word that a thread is in its VM is always taken, though the hub
/// sent it to none: a new helper is pinned to that machine's VM, and one there
/// already is held in it until a later task runs it on the bare machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_word_that_a_thread_is_in_its_vm_is_taken_until_a_later_task_outside() {
    for reads in [true, false] {
        let what = |when: &str| format!("reads {reads}: {when}");
        let mut w = world(&format!("vm-word-taken-{reads}")).await;
        if reads {
            w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        }
        let helper = ran_at(&mut w, "node", None).await;
        let parent = running_at(&mut w, "node", None).await;
        helps_from_now(&w, &helper, &parent).await;
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, false, false, false), "{}", what("the premise"));

        let new: ThreadId = IdGen::new().id(now_ms());
        assert_eq!(asks_saying(&mut w, &parent, &new, Some(true)).await, Some(Ok(())), "{}", what("a new one"));
        assert_eq!(in_vm_as_said(&w, &new).await, (true, true, true, true), "{}", what("a new one"));

        assert_eq!(asks_saying(&mut w, &parent, &helper, Some(true)).await, Some(Ok(())), "{}", what("one there already"));
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, true, true, true), "{}", what("one there already"));
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 3, started()))).await;
        row_until(&w.hub, &helper, "its run, in the VM", |row| row.turn_in_vm).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 4, ended(pill_proto::wire::TurnOutcome::Completed)))).await;
        row_until(&w.hub, &helper, "its run over", |row| row.state != pill_proto::ThreadState::Running && !row.turn_in_vm).await;

        assert_eq!(asks_saying(&mut w, &parent, &helper, Some(false)).await, Some(Ok(())), "{}", what("a later task"));
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, false, false, false), "{}", what("out of the VM"));
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 5, started()))).await;
        let until = tokio::time::Instant::now() + Duration::from_secs(20);
        while !w.hub.transcripts.view(&helper).is_some_and(|view| view.turn_open && view.started_seq == 5) {
            assert!(tokio::time::Instant::now() < until, "its start is written");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, false, false, false), "{}", what("begun on the machine"));
    }
}

/// A thread on the machine, only set to run in its VM next: its machine's word
/// that it is in none is taken from a node that reads the question, and what it
/// starts is marked as in no VM. From any other, or with nothing said, it is held
/// as in the VM, as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_word_that_a_thread_is_in_no_vm_is_taken_only_from_one_that_reads_the_question() {
    for (reads, says) in [(true, Some(false)), (true, None), (false, Some(false)), (false, None)] {
        let held = !(reads && says.is_some());
        let what = |when: &str| format!("reads {reads}, says {says:?}: {when}");
        let mut w = world(&format!("vm-word-bare-{reads}-{}", says.is_some())).await;
        if reads {
            w.node = line_saying(&w.hub, &w.node_id, &[HELPER_IN_VM_FEATURE]).await;
        }
        let helper = ran_at(&mut w, "node", None).await;
        let parent = running_at(&mut w, "node", None).await;
        helps_from_now(&w, &helper, &parent).await;
        w.member.done("thread.set_target", json!({ "thread": parent, "target": format!("vm:{}", w.node_id) }));

        let new: ThreadId = IdGen::new().id(now_ms());
        assert_eq!(asks_saying(&mut w, &parent, &new, says).await, Some(Ok(())), "{}", what("a new one"));
        assert_eq!(in_vm_as_said(&w, &new).await, (true, held, false, false), "{}", what("a new one"));
        assert_eq!(asks_saying(&mut w, &parent, &helper, says).await, Some(Ok(())), "{}", what("one there already"));
        assert_eq!(in_vm_as_said(&w, &helper).await, (false, held, false, false), "{}", what("one there already"));
    }
}

/// The VM's harness begins a turn by itself while the record already runs one
/// for a message that waits, not placed yet: the record is told the turn runs
/// in the VM, though the thread is set to run on the machine itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_a_vm_begins_ahead_of_the_one_wanted_is_said_to_run_there() {
    let mut w = world("vm-begins-ahead").await;
    let mac = w.node_id.clone();
    let thread = moved_out_of_the_vm(&mut w, &mac).await;
    let release = w.hub.pause_runner().await;
    w.member.done("thread.send", json!({ "thread": thread, "text": "And then" }));
    let want = Command::HubTurnWanted(pill_proto::command::TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false });
    w.hub.record.hub(format!("wanted-{thread}"), want).await.unwrap();
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, 3, started()))).await;
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while !w.hub.transcripts.view(&thread).is_some_and(|view| view.turn_open && view.started_seq == 3) {
        assert!(tokio::time::Instant::now() < until, "its start is written");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let row = row_until(&w.hub, &thread, "the turn wanted", |row| row.state == pill_proto::ThreadState::Running).await;
    assert!(row.turn_unsaid && !row.turn_in_vm, "the premise: running, placed nowhere yet: {row:?}");
    let _ = release.send(());
    let row = row_until(&w.hub, &thread, "where it runs", |row| !row.turn_unsaid).await;
    assert!(row.turn_in_vm && row.node.as_ref() == Some(&w.node_id), "{row:?}");
    assert!(row.turn_node.is_none(), "its node began it: the hub placed it nowhere: {row:?}");
    assert!(row.queued.iter().any(|queued| queued.text == "And then"), "what waited waits on: {:?}", row.queued);
    let kept = w.hub.record.read(move |store| store.thread_kept(&row)).await.unwrap();
    assert_eq!(kept, Some(pill_record::Kept::Vm));
}

/// A turn another machine begins, the thread moved there since, is that
/// machine's: never taken for one in the VM the thread left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_another_machine_begins_is_not_in_the_vm_its_thread_left() {
    let mut w = world("vm-left-for-another").await;
    let rack: NodeId = IdGen::new().id(2);
    let key = "the-key-the-rack-was-given";
    w.member.done("node.pair", json!({ "id": rack, "name": "rack", "public_key": pill_hub::keys::digest(key) }));
    let (mut other, _) = StandIn::welcomed(&format!("ws://{}", w.hub.node_address()), rack.as_str(), key).await;
    let thread = moved_out_of_the_vm(&mut w, &rack).await;
    w.hub.transcripts.set(&thread, pill_hub::transcripts::Meta::Node(rack.clone()));
    other.send(&NodeFrame::Entry(mark_piece(&thread, 3, started()))).await;
    let row = row_until(&w.hub, &thread, "the turn the rack began", |row| row.state == pill_proto::ThreadState::Running).await;
    assert_eq!((row.node.as_ref(), row.turn_in_vm), (Some(&rack), false), "{row:?}");
}

/// The hub started again after a turn in the VM, its thread set to run
/// elsewhere since and nothing left at work there: a turn the VM's harness
/// then begins by itself is said to run in the VM still, and one another
/// machine begins is not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_started_again_knows_a_turn_the_vm_begins_from_one_elsewhere() {
    let mut w = world("vm-begins-after-restart").await;
    let rack: NodeId = IdGen::new().id(2);
    let key = "the-key-the-rack-was-given";
    w.member.done("node.pair", json!({ "id": rack, "name": "rack", "public_key": pill_hub::keys::digest(key) }));
    let mac = w.node_id.clone();
    let stays = moved_out_of_the_vm(&mut w, &mac).await;
    let left = moved_out_of_the_vm(&mut w, &rack).await;
    w.hub.transcripts.set_durable(&left, pill_hub::transcripts::Meta::Node(rack.clone())).await;
    let mut w = w.restart().await;
    let (mut other, _) = StandIn::welcomed(&format!("ws://{}", w.hub.node_address()), rack.as_str(), key).await;
    for thread in [&stays, &left] {
        let id = thread.clone();
        let row = w.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().unwrap();
        assert!(!row.holds_work && !row.turn_in_vm && row.state != pill_proto::ThreadState::Running, "the premise: nothing on its row says the VM: {row:?}");
    }

    w.node.send(&NodeFrame::Entry(mark_piece(&stays, 3, started()))).await;
    let row = row_until(&w.hub, &stays, "the turn the VM began", |row| row.state == pill_proto::ThreadState::Running).await;
    assert_eq!((row.node.as_ref(), row.turn_in_vm), (Some(&mac), true), "{row:?}");
    let kept = w.hub.record.read(move |store| store.thread_kept(&row)).await.unwrap();
    assert_eq!(kept, Some(pill_record::Kept::Vm));

    other.send(&NodeFrame::Entry(mark_piece(&left, 3, started()))).await;
    let row = row_until(&w.hub, &left, "the turn the rack began", |row| row.state == pill_proto::ThreadState::Running).await;
    assert_eq!((row.node.as_ref(), row.turn_in_vm), (Some(&rack), false), "{row:?}");
}

/// An idle helper whose last turn ran in the VM, given a task by the thread it
/// helps. By one on the machine, its run is on the machine: the hub notes it
/// as sent to no VM, so its node begins the turn outside one, and the View it
/// publishes there approves its own action on that machine. By one in the VM,
/// it is there still, and so is what it publishes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_left_in_the_vm_is_out_of_it_once_given_a_task_on_the_machine_alone() {
    use pill_proto::wire::{HelperFrame, PageActionResult, ToolCallFrame};
    const PAGE: &str = "<!doctype html><html><head><style>.u-page{padding:16px;color:var(--u-text)}</style></head>\
<body><main class=\"u-page\"><h2>Release board</h2></main><script>pill.ready();</script></body></html>";
    for parent_in_vm in [false, true] {
        let what = format!("its parent in the VM: {parent_in_vm}");
        let mut w = world(&format!("vm-helper-again-{parent_in_vm}")).await;
        let mac = w.node_id.clone();
        let sent_to_vm = |w: &World, thread: &ThreadId| w.hub.transcripts.view(thread).and_then(|view| view.sent_to_vm).map(|node| *node);
        let helper = moved_out_of_the_vm(&mut w, &mac).await;

        // The thread it helps, its turn running.
        let at = if parent_in_vm { "vm" } else { "node" };
        let parent = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "Leads", "harness": "a-harness", "target": format!("{at}:{mac}") }))).unwrap();
        w.member.done("thread.send", json!({ "thread": parent, "text": "Go on" }));
        let turn = w.node.until("the parent's turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None }).await;
        assert_eq!((&turn.thread, turn.isolated.is_some()), (&parent, parent_in_vm), "{what}, the premise");
        w.node.applied(&turn.id).await;
        w.node.send(&NodeFrame::Entry(mark_piece(&parent, 1, started()))).await;
        row_until(&w.hub, &parent, "the parent's turn", |row| row.state == pill_proto::ThreadState::Running && !row.turn_unsaid).await;
        let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(5)).unwrap();
        let under = json!({ "parent": { "thread": parent, "as": "helper" } });
        assert_eq!(raw.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [under.to_string().as_str(), helper.as_str()]).unwrap(), 1);
        drop(raw);
        w.hub.settle().await;
        let before = row_until(&w.hub, &helper, "the helper", |_| true).await;
        assert!(before.turn.is_none() && before.turn_placed_in_vm.is_some(), "{what}, the premise: idle, left in the VM: {before:?}");
        assert_eq!(sent_to_vm(&w, &helper), Some(mac.clone()), "{what}, the premise");

        let asked = HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Moves out".into(), harness: "a-harness".into(), model: None, at: now_ms(), role: None, in_vm: None };
        w.node.send(&NodeFrame::Helper(asked)).await;
        let leave = w
            .node
            .until("its leave", |frame| match frame {
                HubFrame::HelperGranted(given) if given.helper == helper => Some(Ok(())),
                HubFrame::HelperRefused(no) if no.helper == helper => Some(Err(no.reason.clone())),
                HubFrame::HelperQueued(waits) if waits.helper == helper => Some(Err(waits.reason.clone())),
                _ => None,
            })
            .await;
        assert_eq!(leave, Ok(()), "{what}");
        assert_eq!(sent_to_vm(&w, &helper), parent_in_vm.then(|| mac.clone()), "{what}");

        // Its node begins the run.
        w.node.send(&NodeFrame::Entry(mark_piece(&helper, 3, started()))).await;
        let until = tokio::time::Instant::now() + Duration::from_secs(20);
        while !w.hub.transcripts.view(&helper).is_some_and(|view| view.turn_open && view.started_seq == 3) {
            assert!(tokio::time::Instant::now() < until, "{what}: its start is written");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        w.hub.settle().await;
        let row = row_until(&w.hub, &helper, "its run", |row| row.state == pill_proto::ThreadState::Running).await;
        assert_eq!((row.turn_in_vm, row.turn_placed_in_vm.is_some()), (parent_in_vm, parent_in_vm), "{what}: {row:?}");
        let kept = w.hub.record.read(move |store| store.thread_kept_with_helped(&row)).await.unwrap();
        assert_eq!(kept, parent_in_vm.then_some(pill_record::Kept::Vm), "{what}");

        // The View it publishes, by its harness's call.
        let args = json!({ "home": true, "slug": "board", "title": "Board", "html": PAGE, "actions": [{ "name": "prs", "script": "#!/bin/sh\ncat\n", "target_node": mac }] });
        w.node.send(&NodeFrame::ToolCall(ToolCallFrame { call: "c-view".into(), thread: helper.clone(), tool: "sidebar_page_upsert".into(), arguments: args, at: now_ms() })).await;
        let mut checked = false;
        let result = loop {
            let frame = w
                .node
                .until("the call's result", |frame| match frame {
                    HubFrame::PageActionRun(_) | HubFrame::ToolResult(_) => Some(frame.clone()),
                    _ => None,
                })
                .await;
            match frame {
                HubFrame::PageActionRun(order) => {
                    assert!(order.preflight, "{what}: only checked");
                    checked = true;
                    let ran = PageActionResult { id: order.id, ok: true, exit_code: Some(0), timed_out: false, stdout: "{}".into(), stdout_over: false, stderr_tail: String::new(), error: None, ms: 1, checks: Vec::new(), auth_updates: Vec::new() };
                    w.node.send(&NodeFrame::PageActionResult(ran)).await;
                }
                HubFrame::ToolResult(result) => break result,
                _ => unreachable!(),
            }
        };
        assert_eq!((result.call.as_str(), result.error.as_deref()), ("c-view", None), "{what}: {result:?}");
        let page = w.hub.record.read(|store| store.all::<pill_proto::SidebarPage>()).await.unwrap().into_iter().find(|page| page.slug == "board").expect("published");
        let approved = page.approves(&page.actions[0]);
        assert_eq!((checked, approved), (!parent_in_vm, !parent_in_vm), "{what}: checked on the machine, and approved there: {:?}", page.approved);
    }
}

/// A thread in a VM is listed no tool that reaches a machine, and the two
/// reads it keeps name the hub alone; a call of a held one is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_vm_threads_tools_reach_no_machine() {
    let w = world("vm-tools").await;
    let names = |list: &[pill_proto::wire::ToolSpec]| -> Vec<String> { list.iter().map(|tool| tool.name.clone()).collect() };
    let tools = &w.hub.tools;
    for thread in [&w.inside, &w.inherits, &w.home] {
        let (_, list) = tools.list_for(thread).await;
        let listed = names(&list);
        for held in pill_hub::tools::VM_HELD {
            assert!(!listed.iter().any(|name| name == held), "{held} is listed: {listed:?}");
        }
        for tool in list.iter().filter(|tool| tool.name == "files_read_from_node" || tool.name == "files_list_on_node") {
            assert!(tool.description.contains("node: \"hub\"") && tool.description.contains("Isolated VM"), "{}", tool.description);
            assert_eq!(tool.input["properties"]["node"]["enum"], json!(["hub"]), "{}", tool.input);
            assert!(tool.input["properties"].get("place").is_none(), "{}", tool.input);
        }
        let (_, error) = tools.call_as_thread(thread, "c1", "files_read_from_node", json!({ "node": "studio", "path": "/etc/passwd" })).await;
        assert!(error.as_deref().unwrap_or_default().contains(REFUSED), "{error:?}");
    }
    let (_, list) = tools.list_for(&w.outside).await;
    let kept = list.iter().find(|tool| tool.name == "files_read_from_node");
    assert!(kept.is_none_or(|tool| tool.description.contains("any connected machine")));
}

/// Every call of the owner's integration setup, each one a thread on the
/// machine would have looked at: kept on the machine (AWS, Your Browser),
/// and by the hub alone (Browser Use Cloud's key, Better Stack's sign-in).
fn setup_calls(node: &NodeId) -> Vec<(&'static str, Value)> {
    let aws = json!({ "integration_id": "aws", "profile_id": "work" });
    let with = |more: Value| {
        let mut args = aws.clone();
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let keyed = |more: Value| {
        let mut args = json!({ "integration_id": "browser-use-cloud", "profile_id": "work" });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        args
    };
    let file = "~/weatherdesk/pill-plugin.json";
    vec![
        ("integration_plugin_check", json!({ "node": node, "file": file })),
        ("integration_profile_test", aws.clone()),
        ("integration_profile_test", keyed(json!({}))),
        ("integration_profile_test", json!({ "integration_id": "better-stack", "profile_id": "work" })),
        ("integration_owner_step", with(json!({ "step": "probe" }))),
        ("integration_owner_step", with(json!({ "step": "login" }))),
        ("integration_owner_step", json!({ "integration_id": "aws", "node_id": node, "step": "open_privacy_pane" })),
        ("integration_owner_step_start", with(json!({ "step": "login" }))),
        ("integration_owner_step_poll", json!({ "session_id": "ostep_1" })),
        ("integration_owner_step_cancel", json!({ "session_id": "ostep_1" })),
        ("integration_owner_step_input", json!({ "session_id": "ostep_1", "kind": "code", "value": "12345" })),
        ("integration_extension_pair", json!({ "integration": "your-browser", "step": "poll" })),
        ("integration_extension_pair", json!({ "integration": "your-browser", "step": "open_store", "browser": "chrome" })),
        ("integration_remote_mcp_oauth_start", json!({ "integration_id": "better-stack", "profile_id": "work", "callback_origin": "https://hub.tail" })),
        ("integration_remote_mcp_oauth_poll", json!({ "flow_id": "rmo_1" })),
        ("integration_remote_mcp_oauth_cancel", json!({ "flow_id": "rmo_1" })),
        ("integration_profile_secrets_status", aws.clone()),
        ("integration_profile_secrets_status", keyed(json!({}))),
        ("integration_install", json!({ "integration_id": "github", "node_id": node })),
        ("integration_profile_secret_set", with(json!({ "field": "secret_access_key" }))),
        ("integration_profile_secret_set", keyed(json!({ "field": "api_key" }))),
        ("integration_profile_secret_clear", with(json!({ "keys": ["secret_access_key"] }))),
        ("integration_profile_secret_clear", keyed(json!({ "keys": ["api_key"] }))),
        ("integration_plugin_add", json!({ "file": file, "node": node })),
        ("integration_plugin_approve", json!({ "plugin": "me.weatherdesk" })),
        ("integration_plugin_remove", json!({ "plugin": "me.weatherdesk" })),
    ]
}

/// The machine is asked to open `path`, before a plugin's file is read there
/// for a thread or once it was, and does.
async fn looked_at(node: &mut StandIn, path: &str) {
    let order = node.until("a look at the plugin's file", |frame| if let HubFrame::ReadFile(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!(order.path, path);
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, size: 2, length: 1, text: Some("{".into()), ..FilePiece::default() })).await;
}

/// The setup steps the record asks the member about, as typed commands.
fn setup_command(tool: &str, args: &Value) -> Option<(&'static str, Command)> {
    let name = pill_proto::INTEGRATION_SETUP_ASKED.into_iter().find(|name| name.replacen('.', "_", 1) == tool)?;
    Some((name, serde_json::from_value(json!({ "name": name, "args": args })).unwrap()))
}

async fn asks(hub: &Hub) -> usize {
    hub.record.read(|store| Ok(store.all::<pill_proto::Ask>()?.len())).await.unwrap()
}

/// Tags a thread's row as a conversation of someone of `tier`, run where
/// `runs_at` says when it does.
fn talks_with(hub: &Hub, thread: &ThreadId, tier: &str, runs_at: Option<String>) {
    let raw = rusqlite::Connection::open(hub.config.record_path()).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD0000000000000000000001", "contact_name": "Eve", "contact_tier": tier, "line": "side" });
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1), '$.runs_at', ?2) WHERE id = ?3", rusqlite::params![tag.to_string(), runs_at, thread.as_str()]).unwrap(), 1);
}

/// The owner's integration setup is held from a thread in an Isolated VM at
/// each of three layers: it is offered none of its tools; a call of one is
/// refused before its arguments are read; and, past that, where the work is
/// done, before any machine is sent an order or the member is asked. A
/// contact pinned to the VM too, whatever its own target.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_sets_no_integration_up() {
    use pill_hub::integrations::{SETUP_REFUSED, SETUP_TOOLS, SETUP_VM_REFUSED};
    let mut w = world("vm-integration-setup").await;
    // Paused, so the hub itself has the machine install none of them: an
    // order seen below is one a thread caused.
    for integration in ["aws", "your-browser", "browser-use-cloud", "better-stack"] {
        w.member.done("integration.connect", json!({ "integration_id": integration, "default_node": w.node_id, "enabled": false }));
        if integration != "your-browser" {
            let tier = if integration == "browser-use-cloud" { "read_only" } else { "standard" };
            w.member.created("integration.profile_add", json!({ "integration_id": integration, "name": "Work", "slug": "work", "capability_tier": tier }));
        }
    }
    let machine = format!("node:{}", w.node_id);
    let vm = format!("vm:{}", w.node_id);
    // The owner's own assistant, in the VM; and a contact's conversation
    // pinned to it, though its own target is the machine.
    let owners = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "His assistant", "target": vm }))).unwrap();
    talks_with(&w.hub, &owners, "owner", None);
    let contact = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "Eve", "target": machine }))).unwrap();
    talks_with(&w.hub, &contact, "trusted", Some(vm));

    let calls = setup_calls(&w.node_id);
    let named: std::collections::BTreeSet<&str> = calls.iter().map(|(tool, _)| *tool).collect();
    assert_eq!(named.len(), 18, "every setup tool is called: {named:?}");
    let before = asks(&w.hub).await;
    let tools = &w.hub.tools;
    let found = |content: &str, tool: &str| -> bool {
        let found: Value = serde_json::from_str(content).unwrap_or_else(|err| panic!("{err}: {content}"));
        found["matches"].as_array().unwrap().iter().any(|one| one["name"] == tool)
    };
    for thread in [&w.home, &owners, &w.inside, &w.inherits, &contact] {
        // Offered, by its list or found, only what is not setup.
        let (_, list) = tools.list_for(thread).await;
        for tool in &named {
            assert!(!list.iter().any(|spec| spec.name == *tool), "{tool} is listed");
            if *thread != contact {
                let (content, error) = tools.call_as_thread(thread, &format!("find-{tool}"), "tool_find", json!({ "query": tool })).await;
                assert!(error.is_none() && !found(&content, tool), "{tool} is found: {content} {error:?}");
            }
        }
        // The tiers that have these tools at all: a project's threads and a
        // contact's are refused them whatever they run in.
        let has_them = *thread == w.home || *thread == owners;
        for (at, (tool, args)) in calls.iter().enumerate() {
            // By its name, through `tool_run`, and naming nothing: one answer.
            let mut said = Vec::new();
            for (how, name, args) in [("named", *tool, args.clone()), ("run", "tool_run", json!({ "name": tool, "args": args })), ("bare", *tool, json!({}))] {
                let (content, error) = tools.call_as_thread(thread, &format!("{how}-{at}"), name, args).await;
                assert!(content.is_empty() && error.is_some(), "{tool} {how}: {content} {error:?}");
                said.extend(error);
            }
            if has_them {
                assert!(said.iter().all(|why| *why == said[0] && why.contains(&format!("`{tool}` is refused to a thread in an isolated VM"))), "{tool}: {said:?}");
            }
            // Past the tools, where each is done.
            if SETUP_TOOLS.contains(tool) {
                let (content, error) = pill_hub::integrations::call(&w.hub.way, thread, tool, args).await;
                assert_eq!((content.as_str(), error.as_deref()), ("", Some(SETUP_VM_REFUSED)), "{tool} {args}");
            } else if let Some((name, mut command)) = setup_command(tool, args) {
                let refused = pill_hub::integrations::check_thread_setup_step(&w.hub.way, thread, &mut command).await.expect_err(tool);
                assert!(refused.to_string().contains(SETUP_VM_REFUSED), "{tool} {args}: {refused}");
                let refused = w.hub.way.send(Actor::Thread { thread: thread.clone() }, None, name, args.clone(), vec![]).await.expect_err(tool);
                assert!(*thread == contact || refused.to_string().contains(SETUP_VM_REFUSED), "{tool} {args}: {refused}");
            } else {
                let past = read_past_tools(&w, thread, pill_hub::integrations::SECRETS_STATUS_READ, args.clone()).await.expect_err(tool);
                // The read's own guard, by its name: the setup's refusal
                // below it says "isolated VM" too.
                assert!(past.starts_with("`integration.profile_secrets_status` is refused to a thread in an isolated VM"), "{tool} {args}: {past}");
                assert_eq!(pill_hub::integrations::secrets_status_for_thread(&w.hub.way, thread, args).await, Err(SETUP_VM_REFUSED.to_owned()), "{args}");
            }
        }
    }
    nothing_asked(&mut w.node).await;
    assert_eq!(asks(&w.hub).await, before, "the member was asked nothing");
    // A thread the record does not hold is let through by none of them.
    let nobody = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    assert_eq!(pill_hub::integrations::setup_thread_owner(&w.hub.way, &nobody).await, Err(SETUP_REFUSED.to_owned()));
    // A contact on the machine is refused as before, in the words it was.
    talks_with(&w.hub, &contact, "trusted", Some(machine.clone()));
    assert_eq!(pill_hub::integrations::setup_thread_owner(&w.hub.way, &contact).await, Err(SETUP_REFUSED.to_owned()));

    // Home's thread, out of the VM, sets integrations up as before: it finds
    // the tools, its asks pass their check and are raised, and its test has
    // the machine asked. What was not seen above would have been.
    w.member.done("thread.set_target", json!({ "thread": w.home, "target": machine }));
    assert!(matches!(pill_hub::integrations::setup_thread_owner(&w.hub.way, &w.home).await, Ok(Actor::Member { .. })));
    for tool in &named {
        let (content, error) = tools.call_as_thread(&w.home, &format!("out-{tool}"), "tool_find", json!({ "query": tool })).await;
        assert!(error.is_none() && found(&content, tool), "{tool} is not found: {content} {error:?}");
    }
    for (tool, args) in &calls {
        let Some((_, mut command)) = setup_command(tool, args) else { continue };
        let check = pill_hub::integrations::check_thread_setup_step(&w.hub.way, &w.home, &mut command);
        // A plugin to add is read on its machine as it is asked about.
        let checked = if *tool == "integration_plugin_add" {
            let reads = async {
                // Looked at first, held to the walls, and again where it led.
                looked_at(&mut w.node, args["file"].as_str().unwrap()).await;
                let order = w.node.until("the plugin's file read", |frame| if let HubFrame::Integration(order) = frame { Some(order.clone()) } else { None }).await;
                assert!(matches!(order.op, IntegrationOp::PluginCheck { .. }), "{:?}", order.op);
                let template = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/template-integration/pill-plugin.json");
                let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(template).unwrap()).unwrap();
                manifest["id"] = json!("me.weatherdesk");
                manifest.as_object_mut().unwrap().remove("icon");
                let result = IntegrationResult::PluginChecked { manifest_json: manifest.to_string(), canonical_file: "/home/sam/weatherdesk/pill-plugin.json".into(), icon_svg: None };
                w.node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result })).await;
                looked_at(&mut w.node, "/home/sam/weatherdesk/pill-plugin.json").await;
            };
            tokio::join!(check, reads).0
        } else {
            check.await
        };
        match *tool {
            // No such plugin is added: refused for that alone.
            "integration_plugin_approve" | "integration_plugin_remove" => assert!(checked.is_err_and(|why| !why.to_string().contains("isolated VM")), "{tool}"),
            _ => assert!(checked.is_ok(), "{tool} {args}: {checked:?}"),
        }
    }
    let (_, error) = tools.call_as_thread(&w.home, "out-poll", "integration_owner_step_poll", json!({ "session_id": "ostep_1" })).await;
    assert!(error.is_some_and(|why| !why.contains("isolated VM")), "refused for its session alone");
    let install = json!({ "integration_id": "github", "node_id": w.node_id });
    w.hub.way.send(Actor::Thread { thread: w.home.clone() }, None, "integration.install", install, vec![]).await.unwrap();
    assert_eq!(asks(&w.hub).await, before + 1, "out of the VM, the member is asked");
    let (hub_tools, home) = (w.hub.tools.clone(), w.home.clone());
    let tested = tokio::spawn(async move { hub_tools.call_as_thread(&home, "out-test", "integration_profile_test", json!({ "integration_id": "aws", "profile_id": "work" })).await });
    let order = w.node.until("the test's order", |frame| if let HubFrame::Integration(order) = frame { Some(order.clone()) } else { None }).await;
    assert!(matches!(order.op, IntegrationOp::Probe { .. }), "{:?}", order.op);
    w.node.send(&NodeFrame::IntegrationAnswer(IntegrationAnswer { id: order.id, result: IntegrationResult::Probed { found: true, ok: true, reason: None } })).await;
    let (content, error) = tested.await.unwrap();
    assert!(error.is_none() && content.contains("integration_tested"), "{content} {error:?}");
}

/// A harness's sign-in and its CLI's updates are held from a thread in an
/// Isolated VM at each of three layers, a read of how they stand and a look
/// for a release as much as a change: not offered; refused before its
/// arguments are read; and, past that, refused where it is done, before any
/// machine is asked or the member is. A contact pinned to the VM too. The
/// owner's sign-ins for Views, which the hub alone keeps, are still read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_in_a_vm_reaches_no_harness_sign_in_or_update() {
    use pill_hub::sign_in_tools::{self, HARNESS_SIGN_IN, HARNESS_UPDATES, SIDEBAR_PAGE_AUTH};
    let mut w = world("vm-harness-sign-in").await;
    let machine = format!("node:{}", w.node_id);
    let vm = format!("vm:{}", w.node_id);
    let owners = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "His assistant", "target": vm }))).unwrap();
    talks_with(&w.hub, &owners, "owner", None);
    let contact = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "Eve", "target": machine }))).unwrap();
    talks_with(&w.hub, &contact, "trusted", Some(vm));

    let on = |action: &str, harness: &str| json!({ "action": action, "harness": harness, "node": w.node_id });
    // Each with the command its change is sent as, past the tools.
    let calls: Vec<(&str, Value, Option<&str>)> = vec![
        (HARNESS_SIGN_IN, json!({ "action": "status", "harness": "muse" }), None),
        (HARNESS_SIGN_IN, on("status", "muse"), None),
        (HARNESS_SIGN_IN, on("start", "muse"), Some("harness.sign_in")),
        (HARNESS_SIGN_IN, on("cancel", "muse"), Some("harness.sign_in")),
        (HARNESS_SIGN_IN, on("logout", "muse"), Some("harness.sign_in")),
        (HARNESS_UPDATES, json!({ "action": "status", "harness": "codex" }), None),
        (HARNESS_UPDATES, json!({ "action": "check", "harness": "codex" }), None),
        (HARNESS_UPDATES, on("check", "codex"), None),
        (HARNESS_UPDATES, on("apply", "codex"), Some("harness.update")),
        (HARNESS_UPDATES, on("cancel", "codex"), Some("harness.update")),
    ];
    let before = asks(&w.hub).await;
    let tools = &w.hub.tools;
    for thread in [&w.home, &owners, &w.inside, &w.inherits, &contact] {
        let (_, list) = tools.list_for(thread).await;
        for tool in [HARNESS_SIGN_IN, HARNESS_UPDATES] {
            assert!(!list.iter().any(|spec| spec.name == tool), "{tool} is listed");
            if *thread != contact {
                let (content, error) = tools.call_as_thread(thread, &format!("find-{tool}"), "tool_find", json!({ "query": tool })).await;
                assert!(error.is_none() && !content.contains(&format!("\"name\":\"{tool}\"")), "{tool} is found: {content} {error:?}");
            }
        }
        // The tiers that have them at all.
        let has_them = *thread == w.home || *thread == owners;
        for (at, (tool, args, command)) in calls.iter().enumerate() {
            // By its name, through `tool_run`, and naming nothing: one answer.
            for (how, name, args) in [("named", *tool, args.clone()), ("run", "tool_run", json!({ "name": tool, "args": args })), ("bare", *tool, json!({}))] {
                let (content, error) = tools.call_as_thread(thread, &format!("{how}-{at}"), name, args).await;
                let why = error.unwrap_or_default();
                assert!(content.is_empty() && !why.is_empty(), "{tool} {how}: {content}");
                assert!(!has_them || why.contains(&format!("`{tool}` is refused to a thread in an isolated VM")), "{tool} {how}: {why}");
            }
            // Past the tools, where each is done, whatever its arguments.
            for args in [args.clone(), json!({})] {
                let (content, error) = sign_in_tools::call(&w.hub.way, thread, &format!("past-{at}"), tool, &args).await;
                let why = error.unwrap_or_default();
                assert!(content.is_empty() && why.starts_with(&format!("`{tool}` is refused to a thread in an isolated VM")), "{tool} {args}: {content} {why}");
            }
            // And its change, sent as a command.
            if let Some(name) = command {
                let refused = w.hub.way.send(Actor::Thread { thread: thread.clone() }, None, name, args.clone(), vec![]).await.expect_err(name);
                assert!(*thread == contact || refused.to_string().contains(&format!("`{name}` is refused to a thread in an isolated VM")), "{name} {args}: {refused}");
            }
        }
    }
    // One the record does not hold is let through by neither.
    let nobody = ThreadId::parse("thr_01JD0000000000000000000099").unwrap();
    for (tool, args, _) in &calls {
        let (content, error) = sign_in_tools::call(&w.hub.way, &nobody, "nobody", tool, args).await;
        assert!(content.is_empty() && error.is_some(), "{tool} {args}: {content}");
    }
    // What the hub alone keeps is still read, and asks no machine.
    for thread in [&w.home, &owners] {
        let (content, error) = tools.call_as_thread(thread, "views", SIDEBAR_PAGE_AUTH, json!({ "action": "status", "scope": "workspace", "provider": "github" })).await;
        assert!(error.is_none() && content.contains("\"status\""), "{content} {error:?}");
    }
    nothing_asked(&mut w.node).await;
    assert_eq!(asks(&w.hub).await, before, "the member was asked nothing");

    // Home's thread, out of the VM, does each as before: what was not seen
    // above would have been.
    w.member.done("thread.set_target", json!({ "thread": w.home, "target": machine }));
    let call = |id: &'static str, tool: &'static str, args: Value| {
        let (hub_tools, home) = (w.hub.tools.clone(), w.home.clone());
        tokio::spawn(async move { hub_tools.call_as_thread(&home, id, tool, args).await })
    };
    let looked = call("out-status", HARNESS_SIGN_IN, json!({ "action": "status", "harness": "muse" }));
    let order = w.node.until("the sign-in's look", |frame| if let HubFrame::HarnessSignIn(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!(order.action, HarnessSignInAction::Status);
    w.node.send(&NodeFrame::HarnessSignInState(HarnessSignInStateFrame { id: order.id, harness: order.harness, state: "signed_out".into(), ..HarnessSignInStateFrame::default() })).await;
    let (content, error) = looked.await.unwrap();
    assert!(error.is_none() && content.contains("signed_out"), "{content} {error:?}");
    let checked = call("out-check", HARNESS_UPDATES, json!({ "action": "check", "harness": "codex" }));
    let order = w.node.until("the update's look", |frame| if let HubFrame::HarnessUpdates(order) = frame { Some(order.clone()) } else { None }).await;
    assert_eq!(order.action, HarnessUpdatesAction::Check);
    w.node.send(&NodeFrame::HarnessUpdatesState(HarnessUpdatesState { id: order.id, harness: order.harness, state: "current".into(), ..HarnessUpdatesState::default() })).await;
    let (content, error) = checked.await.unwrap();
    assert!(error.is_none() && content.contains("current"), "{content} {error:?}");
    let (_, error) = call("out-apply", HARNESS_UPDATES, json!({ "action": "apply", "harness": "codex", "node": w.node_id })).await.unwrap();
    assert_eq!(error, None);
    assert_eq!(asks(&w.hub).await, before + 1, "out of the VM, the member is asked");
}
