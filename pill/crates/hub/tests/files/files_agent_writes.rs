//! An agent's writes on the owner's machines through the hub
//! (`files_write_on_node`, `files_edit_on_node`, `files_move_on_node`,
//! `files_delete_on_node`, `files_mkdir_on_node`; `files_send_to_node`'s own
//! are in `file_send`): a thread of the owner's
//! changes a file on a connected machine at once, with no ask, as it reads
//! one; the node is told `WriteAuthority::Agent` with the threads' own
//! folders it may reach, the lease the hub minted and never one a caller
//! named; what lands is checked against the wiki's watched paths. A thread
//! that only reads or is archived, the hub's own machine, a path no one
//! writes, Pill's own state, a thread's own folder it does not see, a
//! machine from before agent writes and another project's Agent-Managed
//! server are refused before any machine is asked.
//!
//! Run with `cargo test -p pill-hub --test files files_agent_writes::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::node_files::{EntryKind, FileCommitOutcome, FileDeleteReply, FileEditReply, FileMkdirReply, FileMoveReply, FileStageReply, FileStatReply, FileVersion};
use pill_proto::wire::{
    FileCommitResult, FileDeleteResult, FileEditResult, FileMkdirResult, FileMoveResult, FileStageResult, FileStatResult, HubFrame, NodeFrame, WriteAuthority, FILES_AGENT_WRITES_FEATURE, FILE_WRITE_FEATURE,
};
use pill_proto::{Actor, IdGen, NodeId, ProjectId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const KEY: &str = "the-key-the-studio-was-given";
const OLD_KEY: &str = "the-key-the-old-box-was-given";

struct World {
    _scratch: Scratch,
    hub: Hub,
    owner: pill_proto::MemberId,
    project: String,
    worker: ThreadId,
    node: StandIn,
    node_id: NodeId,
    old_id: NodeId,
    member: Client,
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
    let old_id: NodeId = IdGen::new().id(2);
    member.done("node.pair", json!({ "id": node_id, "name": "studio", "public_key": pill_hub::keys::digest(KEY) }));
    member.done("node.pair", json!({ "id": old_id, "name": "old box", "public_key": pill_hub::keys::digest(OLD_KEY) }));
    let project = member.created("project.create", json!({ "name": "Site" }));
    let worker = member.created("thread.create", json!({ "project": project, "title": "Tidy the notes" }));
    let address = format!("ws://{}", hub.node_address());
    let node = match StandIn::hello_full(&address, node_id.as_str(), KEY, None, false, &["durable_steer", "microvm", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    // A machine from before agent writes: never asked to make one.
    let old = match StandIn::hello_full(&address, old_id.as_str(), OLD_KEY, None, false, &["durable_steer", FILE_WRITE_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    std::mem::forget(old);
    for node in [&node_id, &old_id] {
        said_connected(&hub, node).await;
    }
    World { _scratch: scratch, hub, owner, project, worker: ThreadId::parse(&worker).unwrap(), node, node_id, old_id, member }
}

/// One call of an agent write tool by `thread`, done on its own task.
fn call(world: &World, thread: &ThreadId, tool: &'static str, args: Value) -> tokio::task::JoinHandle<Result<Value, String>> {
    let (way, thread) = (world.hub.way.clone(), thread.clone());
    tokio::spawn(async move {
        let (content, error) = pill_hub::file_write::call(&way, &thread, tool, &args).await;
        match error {
            Some(why) => Err(why),
            None => Ok(serde_json::from_str(&content).expect("an answer in JSON")),
        }
    })
}

fn version(sha: char, size: u64) -> FileVersion {
    FileVersion { sha256: sha.to_string().repeat(64), size, mtime_ns: 7, exists: true }
}

/// Arguments `tool` takes, for any of them: a file sent names its source.
fn any_write(tool: &str) -> Value {
    match tool {
        "files_send_to_node" => json!({ "node": "studio", "path": "/srv/a.md", "from": "/srv/b.md" }),
        _ => json!({ "node": "studio", "path": "/srv/a.md", "from": "/srv/a.md", "to": "/srv/b.md", "content": "x", "old_text": "a", "new_text": "b" }),
    }
}

/// Whether a frame is one of a save's or an agent write's orders.
fn file_order(frame: &HubFrame) -> bool {
    matches!(frame, HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileEdit(_) | HubFrame::FileMkdir(_) | HubFrame::FileMove(_) | HubFrame::FileDelete(_))
}

/// Nothing of a file's was asked of the machine for a while.
async fn nothing_asked(node: &mut StandIn) {
    let until = tokio::time::Instant::now() + Duration::from_millis(400);
    while let Ok(frame) = node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(!file_order(&frame), "the machine was asked {frame:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_writes_edits_moves_deletes_and_makes_folders_on_a_machine_with_no_ask() {
    let mut world = world("agent-writes").await;
    let files = world.hub.nodes.files();
    let watch = files.watch_paths();
    watch.set_debounce(Duration::from_secs(3_600));
    let worker = world.worker.clone();
    let walled = WriteAuthority::agent(vec![worker.to_string()]);

    // Written whole: its folder made first, then a stat, a stage and a
    // commit under the hub's lease (one past what the machine says wrote it).
    let pending = call(&world, &worker, "files_write_on_node", json!({ "node": "studio", "path": "/srv/notes/plan.md", "content": "step one\n", "create_parents": true, "note": "first draft" }));
    let HubFrame::FileMkdir(mkdir) = world.node.until("the folder", |f| matches!(f, HubFrame::FileMkdir(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((mkdir.args.path.as_str(), mkdir.args.parents, &mkdir.authority, mkdir.actor.as_str()), ("/srv/notes", true, &walled, format!("thread:{worker}").as_str()));
    world.node.send(&NodeFrame::FileMkdirResult(FileMkdirResult { id: mkdir.id, reply: Some(FileMkdirReply { path: "/srv/notes".into(), created: true }), error: None })).await;
    let HubFrame::FileStat(stat) = world.node.until("the stat", |f| matches!(f, HubFrame::FileStat(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((stat.args.path.as_str(), &stat.authority), ("/srv/notes/plan.md", &walled));
    world.node.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id, reply: Some(FileStatReply { path: "/srv/notes/plan.md".into(), version: FileVersion::absent(), writable: true, media_type: None, lease_epoch: Some(41) }), error: None })).await;
    let HubFrame::FileStage(stage) = world.node.until("the stage", |f| matches!(f, HubFrame::FileStage(_)).then(|| f.clone())).await else { unreachable!() };
    assert!(stage.args.last && stage.args.sha256.is_some() && stage.authority == walled);
    world.node.send(&NodeFrame::FileStageResult(FileStageResult { id: stage.id, reply: Some(FileStageReply { token: "c".repeat(32), received: 9, sha256: stage.args.sha256.clone() }), error: None })).await;
    let HubFrame::FileCommit(commit) = world.node.until("the commit", |f| matches!(f, HubFrame::FileCommit(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((commit.lease_epoch, commit.args.lease_epoch, commit.args.expected_version.clone(), commit.args.note.as_deref()), (42, 42, None, Some("first draft")), "the hub's lease, past what wrote it");
    assert_eq!(commit.authority, walled);
    let new_version = version('a', 9);
    world.node.send(&NodeFrame::FileCommitResult(FileCommitResult { id: commit.id, outcome: Some(FileCommitOutcome::Committed { new_version: new_version.clone(), snapshot_id: None, lease_epoch: 42 }), error: None })).await;
    let wrote = pending.await.unwrap().expect("written");
    assert_eq!((wrote["path"].as_str(), wrote["bytes"].as_u64(), wrote["created"].as_bool(), wrote["sha256"].as_str()), (Some("/srv/notes/plan.md"), Some(9), Some(true), Some(new_version.sha256.as_str())), "{wrote}");
    assert_eq!(wrote["node"].as_str(), Some(world.node_id.as_str()));
    assert_eq!(watch.pending(), 1, "checked against the wiki's watched paths");

    // `create_only` over a file there: refused before anything is staged.
    let pending = call(&world, &worker, "files_write_on_node", json!({ "node": "studio", "path": "/srv/notes/plan.md", "content": "again", "create_only": true }));
    let HubFrame::FileStat(stat) = world.node.until("the stat", |f| matches!(f, HubFrame::FileStat(_)).then(|| f.clone())).await else { unreachable!() };
    world.node.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id, reply: Some(FileStatReply { path: "/srv/notes/plan.md".into(), version: new_version.clone(), writable: true, media_type: None, lease_epoch: Some(42) }), error: None })).await;
    assert!(pending.await.unwrap().unwrap_err().contains("there already"));

    // Edited in one go on the machine, under a newer lease.
    let pending = call(&world, &worker, "files_edit_on_node", json!({ "node": "studio", "path": "/srv/notes/plan.md", "old_text": "one", "new_text": "two" }));
    let HubFrame::FileStat(stat) = world.node.until("the stat", |f| matches!(f, HubFrame::FileStat(_)).then(|| f.clone())).await else { unreachable!() };
    world.node.send(&NodeFrame::FileStatResult(FileStatResult { id: stat.id, reply: Some(FileStatReply { path: "/srv/notes/plan.md".into(), version: new_version.clone(), writable: true, media_type: None, lease_epoch: Some(42) }), error: None })).await;
    let HubFrame::FileEdit(edit) = world.node.until("the edit", |f| matches!(f, HubFrame::FileEdit(_)).then(|| f.clone())).await else { unreachable!() };
    assert!(edit.lease_epoch > 42, "a lease past every one minted: {}", edit.lease_epoch);
    assert_eq!((edit.args.path.as_str(), edit.args.old_text.as_str(), edit.args.new_text.as_str(), &edit.authority), ("/srv/notes/plan.md", "one", "two", &walled));
    world.node.send(&NodeFrame::FileEditResult(FileEditResult { id: edit.id, reply: Some(FileEditReply { path: "/srv/notes/plan.md".into(), replacements: 1, version: version('b', 9), snapshot_id: Some("1-0123456789ab".into()), lease_epoch: edit.lease_epoch }), error: None })).await;
    let edited = pending.await.unwrap().expect("edited");
    assert_eq!((edited["replacements"].as_u64(), edited["snapshot_id"].as_str()), (Some(1), Some("1-0123456789ab")), "{edited}");

    // Moved, deleted and a folder made: each its own order, as asked.
    let pending = call(&world, &worker, "files_move_on_node", json!({ "node": "studio", "from": "/srv/notes/plan.md", "to": "/srv/done/plan.md", "overwrite": true, "create_parents": true }));
    let HubFrame::FileMove(moving) = world.node.until("the move", |f| matches!(f, HubFrame::FileMove(_)).then(|| f.clone())).await else { unreachable!() };
    assert!(moving.args.overwrite && moving.args.create_parents && moving.authority == walled);
    world.node.send(&NodeFrame::FileMoveResult(FileMoveResult { id: moving.id, reply: Some(FileMoveReply { from: "/srv/notes/plan.md".into(), to: "/srv/done/plan.md".into(), kind: EntryKind::File, snapshot_id: Some("2-0123456789ab".into()) }), error: None })).await;
    let moved = pending.await.unwrap().expect("moved");
    assert_eq!((moved["to"].as_str(), moved["kind"].as_str()), (Some("/srv/done/plan.md"), Some("file")));

    let pending = call(&world, &worker, "files_delete_on_node", json!({ "node": "studio", "path": "/srv/done/plan.md" }));
    let HubFrame::FileDelete(deleting) = world.node.until("the delete", |f| matches!(f, HubFrame::FileDelete(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!(deleting.args.note.as_deref(), Some("files_delete_on_node"));
    world.node.send(&NodeFrame::FileDeleteResult(FileDeleteResult { id: deleting.id, reply: Some(FileDeleteReply { path: "/srv/done/plan.md".into(), kind: EntryKind::File, snapshot_id: Some("3-0123456789ab".into()) }), error: None })).await;
    assert_eq!(pending.await.unwrap().expect("deleted")["snapshot_id"], "3-0123456789ab");

    let pending = call(&world, &worker, "files_mkdir_on_node", json!({ "node": "studio", "path": "~/notes/2027", "parents": false }));
    let HubFrame::FileMkdir(mkdir) = world.node.until("the folder", |f| matches!(f, HubFrame::FileMkdir(_)).then(|| f.clone())).await else { unreachable!() };
    assert_eq!((mkdir.args.path.as_str(), mkdir.args.parents), ("~/notes/2027", false));
    world.node.send(&NodeFrame::FileMkdirResult(FileMkdirResult { id: mkdir.id, reply: None, error: Some(pill_proto::wire::FileWriteFailure { message: "~/notes/2027: its folder is not there; say `parents` to make it too".into(), ..Default::default() }) })).await;
    assert!(pending.await.unwrap().unwrap_err().contains("parents"), "the machine's words, passed on");
    // Each path once in a burst: the plan where it was written, edited and
    // moved from, and where it was moved to and deleted.
    assert_eq!(watch.pending(), 2, "a write, an edit, a move and a delete each checked");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_may_never_be_written_is_refused_before_any_machine_is_asked() {
    let mut world = world("agent-writes-refused").await;
    let worker = world.worker.clone();
    let write = |path: &str| json!({ "node": "studio", "path": path, "content": "x" });

    // A path no one writes, a relative one, Pill's own data, a thread's own
    // folder it does not see, the hub's own machine.
    let unseen: ThreadId = IdGen::new().id(77);
    for (args, why) in [
        (write("~/.zshrc"), "never written"),
        (write("/srv/app/.git/hooks/pre-commit"), "never written"),
        (write("~/.ssh/authorized_keys"), "never written"),
        (write("notes/plan.md"), "full path"),
        (write("/Users/ana/.pill/node/store.db"), "never written"),
        (write(&format!("/Users/ana/.pill/node/threads/{unseen}/x.md")), "No such file"),
        (json!({ "node": "hub", "path": "/srv/a.md", "content": "x" }), "hub's own machine"),
        (json!({ "node": "studio", "path": "/srv/a.md" }), "`content`"),
        (json!({ "node": "studio", "path": "/srv/a.md", "content": "x", "base64": "eA==" }), "never both"),
        (json!({ "node": "studio", "path": "/srv/a.md", "content": "x", "expected_sha256": "nope" }), "64 hex"),
        // A secret's name, refused before any folder is made for it.
        (json!({ "node": "studio", "path": "/srv/newdir/.env", "content": "KEY=1", "create_parents": true }), "keys or logins"),
    ] {
        let why_said = call(&world, &worker, "files_write_on_node", args.clone()).await.unwrap().unwrap_err();
        assert!(why_said.contains(why), "{args}: {why_said}");
    }
    for (tool, args, why) in [
        ("files_edit_on_node", json!({ "node": "studio", "path": "/srv/a.md", "old_text": "x", "new_text": "x" }), "same"),
        ("files_move_on_node", json!({ "node": "studio", "from": "/srv/a.md", "to": "~/.bashrc" }), "never written"),
        ("files_delete_on_node", json!({ "node": "hub", "path": "/srv/a.md" }), "hub's own machine"),
        ("files_mkdir_on_node", json!({ "node": "studio", "path": "/etc/cron.d" }), "never written"),
    ] {
        let why_said = call(&world, &worker, tool, args.clone()).await.unwrap().unwrap_err();
        assert!(why_said.contains(why), "{tool} {args}: {why_said}");
    }
    // A machine from before agent writes is told to update.
    let why = call(&world, &worker, "files_write_on_node", json!({ "node": "old box", "path": "/srv/a.md", "content": "x" })).await.unwrap().unwrap_err();
    assert!(why.contains("update pill.dev"), "{why}");
    assert!(!world.hub.nodes.files().takes_agent_writes(&world.old_id) && world.hub.nodes.files().takes_agent_writes(&world.node_id));

    // A thread that only reads, and one archived, change nothing.
    world.member.harness("a-harness");
    let role = world.member.created("role.create", json!({ "scope": { "kind": "project", "project": world.project }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Read the notes", "project": world.project, "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let reader = match world.hub.record.apply(pill_proto::Envelope::new("agent-writes-reader", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    for tool in pill_hub::file_write::AGENT_WRITE_TOOLS {
        let args = any_write(tool);
        let why = call(&world, &reader, tool, args).await.unwrap().unwrap_err();
        assert!(why.contains("only reads"), "{tool}: {why}");
    }
    let archived = ThreadId::parse(&world.member.created("thread.create", json!({ "project": world.project, "title": "Done with" }))).unwrap();
    world.member.done("thread.archive", json!({ "thread": archived }));
    let why = call(&world, &archived, "files_write_on_node", write("/srv/a.md")).await.unwrap().unwrap_err();
    assert!(why.contains("archived"), "{why}");

    // A thread in an Isolated VM, and a contact's conversation, change
    // nothing on the owner's machines, whichever tool they call.
    use pill_proto::vm::{VmDriverKind, VmReport};
    world.node.send(&NodeFrame::Vm(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() })).await;
    let studio = world.node_id.clone();
    let until = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let places = world.member.get("read", json!({ "name": "places.list" }));
        let ready = places["machines"].as_array().is_some_and(|machines| machines.iter().any(|m| m["id"] == studio.as_str() && m["microvm"]["available"] == true));
        if ready {
            break;
        }
        assert!(std::time::Instant::now() < until, "the studio's VM never showed: {places}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let in_vm = ThreadId::parse(&world.member.created("thread.create", json!({ "project": world.project, "title": "Sealed away", "harness": "a-harness", "target": format!("vm:{}", world.node_id) }))).unwrap();
    let contact = a_contacts_thread(&world.hub, &world.owner).await;
    for (thread, why) in [(&in_vm, "isolated VM"), (&contact, "can't change files")] {
        for tool in pill_hub::file_write::AGENT_WRITE_TOOLS {
            let args = any_write(tool);
            let said = call(&world, thread, tool, args).await.unwrap().unwrap_err();
            assert!(said.contains(why), "{tool}: {said}");
        }
    }

    // Another project's Agent-Managed server is never written, nor named.
    let other: ProjectId = ProjectId::parse(&world.member.created("project.create", json!({ "name": "Elsewhere" }))).unwrap();
    world.hub.nodes.files().note_agent_managed(&world.node_id, Some(Some(other)));
    let why = call(&world, &worker, "files_write_on_node", json!({ "node": world.node_id.as_str(), "path": "/srv/a.md", "content": "x" })).await.unwrap().unwrap_err();
    assert!(why.contains("no machine is paired as that"), "{why}");
    world.hub.nodes.files().note_agent_managed(&world.node_id, None);

    nothing_asked(&mut world.node).await;
}

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";

async fn apply(hub: &Hub, id: &str, actor: Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(pill_proto::Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's line with the assistant on it, a place contacts' threads
/// run at, and a contact approved on it: their conversation's thread.
async fn a_contacts_thread(hub: &Hub, owner: &pill_proto::MemberId) -> ThreadId {
    use pill_proto::command::*;
    use pill_proto::*;
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    apply(hub, "plugin", Actor::Hub, Command::HubPluginBuiltIn(plugin)).await;
    let me = Actor::Member { member: owner.clone() };
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(at("phone", OWNER_PHONE)), ..ChannelAdd::default() };
    apply(hub, "line", me.clone(), Command::ChannelAdd(line)).await;
    let place = PlaceAdd { region: None, reach: None, kind: PlaceKind::Node, id: None, keeps_idle: None, updates: None, provider: String::new(), name: "Guests".into(), location: Where::Here, at_once: 4, when_full: WhenFull::Queue };
    let place: PlaceId = match apply(hub, "place", me, Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let phone = "+15550111";
    apply(hub, "hi", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), "hi it's Maya", 1))).await;
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == phone).unwrap().id)).await.unwrap();
    let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place)), name: Some("Maya".into()), contact: None, confirm_preapproval: false, preapproval: None, messages: Vec::new(), change_access: false };
    apply(hub, "approve", Actor::Member { member: owner.clone() }, Command::AssistantContactApprove(approve)).await;
    hub.record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}
