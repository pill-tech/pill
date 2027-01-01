//! Fine-grained folder access, end to end through the hub: a thread's file
//! tools on one of the owner's machines reach only the folders the member
//! gave it there, while folders are listed anywhere so it finds the one to
//! ask for. A path outside is refused before the machine is asked, in words
//! that say what to do; inside, the machine is told the folders too. With
//! every folder allowed (the default) each order is as it was. A machine
//! from before the policy is never sent a read, a search or a write that it
//! would not hold to the folders.
//!
//! Run with `cargo test -p pill-hub --test files folder_access::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::node_files::{FileMkdirReply, FindHit, HitKind, JumpStatus, PathJump, RecentFile};
use pill_proto::wire::{
    FileKind, FileMkdirResult, FilePiece, FilesFound, FolderEntry, FolderPage, HubFrame, NodeFrame, RecentFilesPage, SearchEnd, SearchFound, VolumesPage, WriteAuthority, FILES_AGENT_READS_FEATURE,
    FILES_AGENT_WRITES_FEATURE, FILES_FOLDER_POLICY_FEATURE, FILES_REVEAL_FEATURE, FILES_V2_FEATURE, FILE_WRITE_FEATURE,
};
use pill_proto::{Actor, IdGen, NodeId, ThreadId};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const KEY: &str = "the-key-the-studio-was-given";
const OLD_KEY: &str = "the-key-the-old-box-was-given";
const BEFORE: [&str; 5] = ["durable_steer", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE, FILES_AGENT_READS_FEATURE, FILES_V2_FEATURE];

struct World {
    _scratch: Scratch,
    hub: Hub,
    project: String,
    worker: ThreadId,
    studio: StandIn,
    studio_id: NodeId,
    old: StandIn,
    member: Client,
    owner: pill_proto::MemberId,
}

/// A hub with `studio` (this build's) and `old box` (one from before the
/// policy) connected; a project that sends `/srv/film` and `~/cuts`; a
/// thread of it the member let use `/srv/luts`.
async fn world(name: &str) -> World {
    world_offering(name, "folder_access_policy").await
}

/// [`world`], its hub offering the parts of the app `features` names.
async fn world_offering(name: &str, features: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(T0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.features_override = Some(features.into());
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let (studio_id, old_id): (NodeId, NodeId) = (IdGen::new().id(1), IdGen::new().id(2));
    member.done("node.pair", json!({ "id": studio_id, "name": "studio", "public_key": pill_hub::keys::digest(KEY) }));
    member.done("node.pair", json!({ "id": old_id, "name": "old box", "public_key": pill_hub::keys::digest(OLD_KEY) }));
    let project = member.created("project.create", json!({ "name": "Film" }));
    member.done("project.set_sent", json!({ "project": project, "sent": { "folders": ["/srv/film", "~/cuts"] } }));
    // In the project's workhorse role: one with none is a talk with its Hive.
    member.harness("a-harness");
    let role = hub
        .record
        .read(|store| store.all::<pill_proto::Role>())
        .await
        .unwrap()
        .into_iter()
        .find(|role| role.project_role == Some(pill_proto::ProjectRole::Workhorse) && matches!(&role.scope, pill_proto::Scope::Project { project: of } if of.as_str() == project))
        .expect("the project's workhorse role")
        .id;
    member.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "project": project, "title": "Cut the trailer", "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let worker = match hub.record.apply(pill_proto::Envelope::new("the-worker", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the thread is made").output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    member.done("thread.allow_paths", json!({ "thread": worker, "paths": ["/srv/luts"] }));
    let address = format!("ws://{}", hub.node_address());
    let mut now = BEFORE.to_vec();
    now.extend([FILES_FOLDER_POLICY_FEATURE, FILES_REVEAL_FEATURE]);
    let mut up = Vec::new();
    let mut before = BEFORE.to_vec();
    before.push(FILES_REVEAL_FEATURE);
    for (id, key, says) in [(&studio_id, KEY, &now[..]), (&old_id, OLD_KEY, &before[..])] {
        up.push(match StandIn::hello_full(&address, id.as_str(), key, None, false, says).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        });
        said_connected(&hub, id).await;
    }
    let (old, studio) = (up.pop().unwrap(), up.pop().unwrap());
    World { _scratch: scratch, hub, project, worker: ThreadId::parse(&worker).unwrap(), studio, studio_id, old, member, owner }
}

type Call = tokio::task::JoinHandle<Result<Value, String>>;

/// One read of `actor`'s, done on its own task.
fn read(world: &World, actor: Actor, name: &'static str, args: Value) -> Call {
    let (way, record, files) = (world.hub.way.clone(), world.hub.record.clone(), world.hub.nodes.files());
    tokio::spawn(async move { files.agent_read(&record, Some(&way), &actor, name, args).await })
}

fn write(world: &World, tool: &'static str, args: Value) -> Call {
    let (way, thread) = (world.hub.way.clone(), world.worker.clone());
    tokio::spawn(async move {
        match pill_hub::file_write::call(&way, &thread, tool, &args).await {
            (_, Some(why)) => Err(why),
            (said, None) => Ok(serde_json::from_str(&said).expect("an answer in JSON")),
        }
    })
}

fn me(world: &World) -> Actor {
    Actor::Thread { thread: world.worker.clone() }
}

/// Answers the machine's one look at its volumes, for its home folder.
async fn says_home(node: &mut StandIn) {
    let HubFrame::ListVolumes(order) = node.until("its volumes", |f| matches!(f, HubFrame::ListVolumes(_)).then(|| f.clone())).await else { unreachable!() };
    node.send(&NodeFrame::VolumesPage(VolumesPage { id: order.id, os: "macos".into(), home: "/Users/ana".into(), ..VolumesPage::default() })).await;
}

/// Nothing about a file was asked of the machine for a while.
async fn nothing_asked(node: &mut StandIn) {
    let until = tokio::time::Instant::now() + Duration::from_millis(400);
    while let Ok(frame) = node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
        assert!(
            !matches!(frame, HubFrame::ReadFile(_) | HubFrame::RevealFile(_) | HubFrame::ListFolder(_) | HubFrame::SearchFiles(_) | HubFrame::FileStat(_) | HubFrame::FileStage(_) | HubFrame::FileCommit(_) | HubFrame::FileEdit(_) | HubFrame::FileMkdir(_) | HubFrame::FileMove(_) | HubFrame::FileDelete(_)),
            "the machine was asked {frame:?}"
        );
    }
}

fn entry(name: &str, kind: FileKind) -> FolderEntry {
    FolderEntry { name: name.into(), kind, size: 1, modified: None, hidden: false }
}

/// Refused in words that say where, what is allowed, and how to ask.
fn says_how(why: &str) {
    for said in ["is not inside a folder this thread is allowed", "studio", "/srv/film", "`files_list_on_node`", "`thread_allow_paths`"] {
        assert!(why.contains(said), "{said}: {why}");
    }
    assert!(!why.contains("`project_set_sent`"), "no tool of a worker's: {why}");
}

/// Every folder allowed, as a workspace starts: each order is the one it
/// was, held to no folder; and the machine is not asked for its home.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_every_folder_allowed_nothing_changes() {
    let mut w = world("folders-all").await;
    let pending = read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": "/srv/elsewhere/a.md" }));
    let order = w.studio.until("the read", |f| if let HubFrame::ReadFile(o) = f { Some(o.clone()) } else { None }).await;
    assert!(order.unrestricted && order.within.is_empty() && order.thread.is_none(), "{order:?}");
    w.studio.send(&NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, size: 1, length: 1, text: Some("a".into()), ..FilePiece::default() })).await;
    pending.await.unwrap().unwrap();
    let pending = read(&w, me(&w), "files.list_on_node", json!({ "node": "studio", "path": "/srv/elsewhere" }));
    let order = w.studio.until("the listing", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
    assert!(order.unrestricted && !order.folders_only && order.thread.is_none(), "{order:?}");
    w.studio.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: order.path, entries: vec![entry("a.md", FileKind::File)], ..FolderPage::default() })).await;
    let said = pending.await.unwrap().unwrap();
    assert!(said.get("folders_only").is_none() && said["page"]["entries"].as_array().unwrap().len() == 1, "{said}");
    let pending = write(&w, "files_mkdir_on_node", json!({ "node": "studio", "path": "/srv/elsewhere/new" }));
    let order = w.studio.until("the folder", |f| if let HubFrame::FileMkdir(o) = f { Some(o.clone()) } else { None }).await;
    assert_eq!(order.authority, WriteAuthority::agent(vec![w.worker.to_string()]));
    w.studio.send(&NodeFrame::FileMkdirResult(FileMkdirResult { id: order.id, reply: Some(FileMkdirReply { path: "/srv/elsewhere/new".into(), created: true }), error: None })).await;
    pending.await.unwrap().unwrap();
}

/// Reads and searches: outside the folders refused at once, inside sent
/// with the folders and the walls; a path as the machine writes it matches
/// a folder under `~`; the member's own reads are held to nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fine_grained_thread_reads_and_searches_only_its_folders() {
    let mut w = world("folders-read").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let refused = read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": "/srv/private/plan.md" }));
    says_home(&mut w.studio).await;
    says_how(&refused.await.unwrap().unwrap_err());
    says_how(&read(&w, me(&w), "files.grep", json!({ "node": "studio", "path": "/srv", "query": "x" })).await.unwrap().unwrap_err());
    nothing_asked(&mut w.studio).await;

    let roots = ["/srv/film", "~/cuts", "/srv/luts"];
    for path in ["/srv/film/a.md", "/srv/luts/look.cube", "~/cuts/one.mov", "/Users/ana/cuts/one.mov"] {
        let pending = read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": path }));
        let order = w.studio.until("the read", |f| if let HubFrame::ReadFile(o) = f { Some(o.clone()) } else { None }).await;
        assert!(!order.unrestricted, "{order:?}");
        assert_eq!((order.path.as_str(), order.within.iter().map(String::as_str).collect::<Vec<_>>(), order.thread.as_ref()), (path, roots.to_vec(), Some(&w.worker)));
        assert_eq!(order.allowed_threads.as_deref(), Some(&[w.worker.to_string()][..]), "the walls hold as well");
        // The machine finds a link in it that leads out.
        w.studio.send(&NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, error: Some(format!("{path} is not inside a place this request may read")), ..FilePiece::default() })).await;
        says_how(&pending.await.unwrap().unwrap_err());
    }
    let pending = read(&w, me(&w), "files.grep", json!({ "node": "studio", "path": "/srv/film", "query": "take" }));
    let order = w.studio.until("the search", |f| if let HubFrame::SearchFiles(o) = f { Some(o.clone()) } else { None }).await;
    assert!(!order.unrestricted && order.within == roots && order.thread.as_ref() == Some(&w.worker) && order.allowed_threads.is_some(), "{order:?}");
    w.studio.send(&NodeFrame::SearchFound(SearchFound { id: order.id, matches: Vec::new(), end: Some(SearchEnd { via: "walk".into(), ..SearchEnd::default() }) })).await;
    pending.await.unwrap().unwrap();

    let member = Actor::Member { member: w.owner.clone() };
    let pending = read(&w, member, "files.read_from_node", json!({ "node": "studio", "path": "/srv/private/plan.md" }));
    let order = w.studio.until("the member's read", |f| if let HubFrame::ReadFile(o) = f { Some(o.clone()) } else { None }).await;
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    w.studio.send(&NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, size: 1, length: 1, text: Some("a".into()), ..FilePiece::default() })).await;
    pending.await.unwrap().unwrap();
}

/// Folders are listed anywhere, so a thread finds one to ask for; its files
/// are not. The machine cuts them out; one from before cannot, and says a
/// file's name as where the next page goes on from: it is asked for nothing
/// outside the folders, and a page it says lies outside them is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn folders_are_listed_anywhere_and_files_only_where_allowed() {
    let mut w = world("folders-list").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let names = |said: &Value| said["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let mixed = || vec![entry(".ssh", FileKind::Folder), entry("a.md", FileKind::File), entry("link", FileKind::Link), entry("work", FileKind::Folder)];

    let pending = read(&w, me(&w), "files.list_on_node", json!({ "node": "studio", "path": "/" }));
    says_home(&mut w.studio).await;
    let order = w.studio.until("the listing", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
    assert!(order.folders_only && order.unrestricted && order.within == ["/srv/film", "~/cuts", "/srv/luts"] && order.thread.as_ref() == Some(&w.worker), "{order:?}");
    w.studio.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: "/".into(), entries: vec![entry("srv", FileKind::Folder)], folders_only: Some(true), ..FolderPage::default() })).await;
    let said = pending.await.unwrap().unwrap();
    assert_eq!((names(&said), &said["folders_only"]), (vec!["srv".to_owned()], &json!(true)));
    let pending = read(&w, me(&w), "files.list_on_node", json!({ "node": "studio", "path": "/srv/film" }));
    let order = w.studio.until("the listing", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
    w.studio.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: "/srv/film".into(), entries: vec![entry("a.md", FileKind::File)], folders_only: Some(false), ..FolderPage::default() })).await;
    let said = pending.await.unwrap().unwrap();
    assert!(names(&said) == ["a.md"] && said.get("folders_only").is_none(), "{said}");

    // One from before the policy.
    let refused = read(&w, me(&w), "files.list_on_node", json!({ "node": "old box", "path": "/data" }));
    says_home(&mut w.old).await;
    assert!(refused.await.unwrap().unwrap_err().contains("update pill.dev"));
    nothing_asked(&mut w.old).await;
    let pending = read(&w, me(&w), "files.list_on_node", json!({ "node": "old box", "path": "/srv/luts" }));
    let order = w.old.until("the listing", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
    w.old.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: "/data/luts".into(), entries: mixed(), after: Some("salaries.xlsx".into()), ..FolderPage::default() })).await;
    let why = pending.await.unwrap().unwrap_err();
    assert!(why.contains("update pill.dev") && !why.contains("salaries"), "a link out of the folder: {why}");
    let pending = read(&w, me(&w), "files.list_on_node", json!({ "node": "old box", "path": "/srv/film" }));
    let order = w.old.until("the listing", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
    w.old.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: "/srv/film".into(), entries: mixed(), ..FolderPage::default() })).await;
    assert_eq!(names(&pending.await.unwrap().unwrap()).len(), 4, "inside a folder it is allowed: everything");
}

/// Quick Go-To finds folders anywhere and files where allowed, counting
/// only what it says; recent files are its folders' and its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_is_found_and_what_is_recent_is_held_to_the_folders() {
    let mut w = world("folders-find").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let hit = |path: &str, kind: HitKind| FindHit { path: path.into(), name: path.rsplit('/').next().unwrap().into(), kind, ..FindHit::default() };
    let pending = read(&w, me(&w), "files.find", json!({ "node": "studio", "query": "plan", "limit": 3 }));
    says_home(&mut w.studio).await;
    let order = w.studio.until("the find", |f| if let HubFrame::FindFiles(o) = f { Some(o.clone()) } else { None }).await;
    assert_eq!(order.limit, Some(pill_proto::FIND_LIMIT_MOST), "asked for more, so what is left out crowds none out");
    let hits = vec![hit("/srv/private/plan.md", HitKind::File), hit("/srv/plans", HitKind::Folder), hit("/srv/film/plan.md", HitKind::File), hit("/Users/ana/cuts/plan.mov", HitKind::File), hit("/Users/ana/plan.txt", HitKind::File)];
    w.studio.send(&NodeFrame::FilesFound(FilesFound { id: order.id, query: "plan".into(), hits, total_matched: 940, ..FilesFound::default() })).await;
    let said = pending.await.unwrap().unwrap();
    let paths: Vec<&str> = said["hits"].as_array().unwrap().iter().map(|h| h["path"].as_str().unwrap()).collect();
    assert_eq!((paths, said["total_matched"].as_u64()), (vec!["/srv/plans", "/srv/film/plan.md", "/Users/ana/cuts/plan.mov"], Some(3)), "how many lie outside is not said");

    let pending = read(&w, me(&w), "files.recent", json!({ "node": "studio" }));
    let order = w.studio.until("the recent files", |f| if let HubFrame::RecentFiles(o) = f { Some(o.clone()) } else { None }).await;
    assert_eq!(order.threads, Some(vec![w.worker.to_string()]), "its own folder alone");
    // Its own folder is the one the machine says a file lies in: never one
    // that only looks it (a backup of Pill's state, a folder named so).
    let (looks, own) = (format!("/srv/private/threads/{}/x", w.worker), format!("/opt/node-state/threads/{}/x", w.worker));
    let recent = |path: &str, thread: Option<&ThreadId>| RecentFile { path: path.into(), name: "x".into(), thread_id: thread.map(ToString::to_string), ..RecentFile::default() };
    w.studio.send(&NodeFrame::RecentFilesPage(RecentFilesPage { id: order.id, files: vec![recent("/srv/private/x", None), recent("/srv/luts/x", None), recent(&looks, None), recent(&own, Some(&w.worker))], ..RecentFilesPage::default() })).await;
    let said = pending.await.unwrap().unwrap();
    assert_eq!(said["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect::<Vec<_>>(), ["/srv/luts/x", own.as_str()]);

    let packs = format!("/srv/private/sandbox-packs/{}/plan.tgz", w.worker);
    let pending = read(&w, me(&w), "files.find", json!({ "node": "studio", "query": looks }));
    let order = w.studio.until("the find", |f| if let HubFrame::FindFiles(o) = f { Some(o.clone()) } else { None }).await;
    let jump = PathJump { path: looks.clone(), status: JumpStatus::Found, kind: Some(HitKind::File), thread_id: None, permission_kind: None, permission_subject: None, hint: None };
    let hits = vec![hit(&looks, HitKind::File), hit(&packs, HitKind::File), FindHit { thread_id: Some(w.worker.to_string()), ..hit(&own, HitKind::File) }];
    w.studio.send(&NodeFrame::FilesFound(FilesFound { id: order.id, query: looks.clone(), hits, total_matched: 3, path_jump: Some(jump), ..FilesFound::default() })).await;
    let said = pending.await.unwrap().unwrap();
    assert_eq!((said["hits"].as_array().unwrap().iter().map(|h| h["path"].as_str().unwrap()).collect::<Vec<_>>(), &said["path_jump"]), (vec![own.as_str()], &Value::Null));
}

/// Every write is refused outside the folders before the machine is asked,
/// a move at either end; inside, the machine is told the folders. One from
/// before the policy is sent no read, search or write at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writes_are_held_to_the_folders_and_a_machine_from_before_is_never_asked() {
    let mut w = world("folders-write").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let first = write(&w, "files_write_on_node", json!({ "node": "studio", "path": "/srv/private/a.md", "content": "x", "create_parents": true }));
    says_home(&mut w.studio).await;
    says_how(&first.await.unwrap().unwrap_err());
    for (tool, args) in [
        ("files_edit_on_node", json!({ "node": "studio", "path": "/srv/private/a.md", "old_text": "a", "new_text": "b" })),
        ("files_move_on_node", json!({ "node": "studio", "from": "/srv/film/a.md", "to": "/srv/private/a.md" })),
        ("files_move_on_node", json!({ "node": "studio", "from": "/srv/private/a.md", "to": "/srv/film/a.md" })),
        ("files_delete_on_node", json!({ "node": "studio", "path": "/srv/private/a.md" })),
        ("files_mkdir_on_node", json!({ "node": "studio", "path": "/srv/private/new" })),
    ] {
        says_how(&write(&w, tool, args).await.unwrap().unwrap_err());
    }
    nothing_asked(&mut w.studio).await;
    let pending = write(&w, "files_mkdir_on_node", json!({ "node": "studio", "path": "/srv/film/new" }));
    let order = w.studio.until("the folder", |f| if let HubFrame::FileMkdir(o) = f { Some(o.clone()) } else { None }).await;
    let held = WriteAuthority::Agent { allowed_threads: vec![w.worker.to_string()], roots: Some(vec!["/srv/film".into(), "~/cuts".into(), "/srv/luts".into()]), thread: Some(w.worker.clone()) };
    assert_eq!(order.authority, held);
    let why = pill_proto::wire::FileWriteFailure { message: format!("/srv/film/new is never written: it {}", pill_proto::node_files::OUTSIDE_ALLOWED), ..Default::default() };
    w.studio.send(&NodeFrame::FileMkdirResult(FileMkdirResult { id: order.id, reply: None, error: Some(why) })).await;
    let why = pending.await.unwrap().unwrap_err();
    assert!(why.contains("`thread_allow_paths`"), "the machine's word that a link leads out says how to ask too: {why}");

    let first = write(&w, "files_mkdir_on_node", json!({ "node": "old box", "path": "/srv/film/new" }));
    says_home(&mut w.old).await;
    assert!(first.await.unwrap().unwrap_err().contains("update pill.dev"));
    for (name, args) in [("files.read_from_node", json!({ "node": "old box", "path": "/srv/film/a.md" })), ("files.grep", json!({ "node": "old box", "path": "/srv/film", "query": "x" }))] {
        assert!(read(&w, me(&w), name, args).await.unwrap().unwrap_err().contains("update pill.dev"), "{name}");
    }
    nothing_asked(&mut w.old).await;
}

/// Outside the folders a call is refused with nothing asked of the member:
/// a project's `.env`, or a thread that asks before everything. Inside them
/// he is asked as ever, and a folder taken away while he was is one no more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_member_is_never_asked_of_a_path_outside_the_folders() {
    let mut w = world("folders-asked").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let asks = |w: &World| {
        let record = w.hub.record.clone();
        async move { record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap() }
    };
    let first = read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": "/srv/private/.env" }));
    says_home(&mut w.studio).await;
    says_how(&first.await.unwrap().unwrap_err());
    w.member.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));
    says_how(&read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": "/srv/private/a.md" })).await.unwrap().unwrap_err());
    says_how(&read(&w, me(&w), "files.grep", json!({ "node": "studio", "path": "/srv/private", "query": "x" })).await.unwrap().unwrap_err());
    says_how(&write(&w, "files_mkdir_on_node", json!({ "node": "studio", "path": "/srv/private/new" })).await.unwrap().unwrap_err());
    assert_eq!(asks(&w).await.len(), 0, "nothing outside is asked about");

    let pending = read(&w, me(&w), "files.read_from_node", json!({ "node": "studio", "path": "/srv/film/a.md" }));
    let until = tokio::time::Instant::now() + Duration::from_secs(10);
    let ask = loop {
        if let Some(ask) = asks(&w).await.pop() {
            break ask;
        }
        assert!(tokio::time::Instant::now() < until, "nothing was asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    assert!(ask.title.contains("/srv/film/a.md"), "{ask:?}");
    w.member.done("project.set_sent", json!({ "project": w.project, "sent": { "folders": ["~/cuts"] } }));
    w.member.done("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": "yes" }, "through": "the app" }));
    let why = pending.await.unwrap().unwrap_err();
    assert!(why.contains(pill_proto::node_files::OUTSIDE_ALLOWED), "{why}");
    nothing_asked(&mut w.studio).await;
}

/// A file is shown on the machine only from the folders the caller is
/// allowed there, and where a link in them leads is not said.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_is_shown_only_in_the_folders() {
    let mut w = world("folders-shown").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let home = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness", "paths": ["/srv/film"] }))).unwrap();
    let on = |w: &World, node: &str, path: &str| read(w, Actor::Thread { thread: home.clone() }, "files.reveal", json!({ "node": node, "path": path }));
    let shown = |w: &World, path: &str| on(w, "studio", path);
    let refused = shown(&w, "/srv/private/plan.md");
    says_home(&mut w.studio).await;
    let why = refused.await.unwrap().unwrap_err();
    assert!(why.contains(pill_proto::node_files::OUTSIDE_ALLOWED) && why.contains("`thread_allow_paths`"), "{why}");
    // An address of this same machine is the path it names; one of another
    // machine is no path here at all.
    for path in ["file:///srv/private/plan.md", "file://localhost/srv/private/plan.md", "file://LOCALHOST/srv/private/plan.md", "file://elsewhere/srv/film/a.md"] {
        let why = shown(&w, path).await.unwrap().unwrap_err();
        assert!(why.contains(pill_proto::node_files::OUTSIDE_ALLOWED), "{path}: {why}");
    }
    nothing_asked(&mut w.studio).await;
    let pending = shown(&w, "file://localhost/srv/film/a.md");
    let order = w.studio.until("the reveal", |f| if let HubFrame::RevealFile(o) = f { Some(o.clone()) } else { None }).await;
    let held = pill_proto::wire::RevealHeld { within: vec!["/srv/film".into()], thread: home.clone() };
    assert_eq!((order.path.as_str(), order.held.as_ref()), ("/srv/film/a.md", Some(&held)), "the machine is told the folders");
    // It finds a link in them that leads out, and shows nothing.
    w.studio.send(&NodeFrame::FileRevealed(pill_proto::wire::FileRevealed { id: order.id, path: None, error: Some("/srv/film/a.md is not inside a place this request may read".into()) })).await;
    let why = pending.await.unwrap().unwrap_err();
    assert!(why.contains(pill_proto::node_files::OUTSIDE_ALLOWED) && why.contains("`thread_allow_paths`"), "{why}");
    // One from before would show where the link leads: it is not asked.
    let refused = on(&w, "old box", "/srv/film/a.md");
    says_home(&mut w.old).await;
    assert!(refused.await.unwrap().unwrap_err().contains("update pill.dev"));
    nothing_asked(&mut w.old).await;
    for (leads, said) in [("/srv/film/a.md", "/srv/film/a.md"), ("/srv/private/plan.md", "/srv/film/a.md")] {
        let pending = shown(&w, "/srv/film/a.md");
        let order = w.studio.until("the reveal", |f| if let HubFrame::RevealFile(o) = f { Some(o.clone()) } else { None }).await;
        w.studio.send(&NodeFrame::FileRevealed(pill_proto::wire::FileRevealed { id: order.id, path: Some(leads.into()), error: None })).await;
        assert_eq!(pending.await.unwrap().unwrap()["path"], said);
    }
}

/// Which mode holds: the project's word on that machine over its own, the
/// machine's and the workspace's; turned narrower, the next call is held.
/// What a thread named for itself opens nothing, nor does the folder a
/// cloud sandbox works in, on a machine that has one of the same name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_narrower_word_holds_and_a_thread_opens_nothing_for_itself() {
    let mut w = world("folders-mode").await;
    let studio = w.studio_id.clone();
    let outside = json!({ "node": "studio", "path": "/srv/private/plan.md" });
    async fn asked(w: &mut World, thread: &ThreadId, args: &Value) -> bool {
        let pending = read(w, Actor::Thread { thread: thread.clone() }, "files.read_from_node", args.clone());
        let until = tokio::time::Instant::now() + Duration::from_secs(5);
        while !pending.is_finished() {
            let left = until.saturating_duration_since(tokio::time::Instant::now()).min(Duration::from_millis(50));
            match w.studio.next(left).await {
                Ok(HubFrame::ListVolumes(order)) => w.studio.send(&NodeFrame::VolumesPage(VolumesPage { id: order.id, os: "macos".into(), home: "/Users/ana".into(), ..VolumesPage::default() })).await,
                Ok(HubFrame::ReadFile(order)) => {
                    w.studio.send(&NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, size: 1, length: 1, text: Some("a".into()), ..FilePiece::default() })).await;
                    pending.await.unwrap().unwrap();
                    return true;
                }
                _ => {}
            }
        }
        let why = pending.await.unwrap().unwrap_err();
        assert!(why.contains(pill_proto::node_files::OUTSIDE_ALLOWED), "{why}");
        false
    }
    let worker = w.worker.clone();
    let project = w.project.clone();
    for (name, args, reads) in [
        ("node.set_folder_access", json!({ "node": studio, "mode": "fine_grained" }), false),
        ("project.set_folder_access", json!({ "project": project, "mode": "all_folders" }), false),
        ("project.set_folder_access", json!({ "project": project, "node": studio, "mode": "all_folders" }), true),
        ("workspace.set_folder_access", json!({ "mode": "fine_grained" }), true),
        ("project.set_folder_access", json!({ "project": project, "node": studio }), false),
        ("node.set_folder_access", json!({ "node": studio, "mode": "all_folders" }), true),
        ("project.set_folder_access", json!({ "project": project, "mode": "fine_grained" }), false),
    ] {
        w.member.done(name, args.clone());
        assert_eq!(asked(&mut w, &worker, &outside).await, reads, "{name} {args}");
    }
    // A helper it starts with a folder of its own naming.
    let started: pill_proto::Command = serde_json::from_value(json!({ "name": "thread.create", "args": { "project": project, "title": "Look there", "paths": ["/srv/private"] } })).unwrap();
    let helper = match w.hub.record.apply(pill_proto::Envelope::new("self-named", me(&w), started)).await.unwrap().output {
        pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let id = helper.clone();
    let row = w.hub.record.read(move |store| Ok(store.find::<pill_proto::Thread>(id.as_str())?.unwrap())).await.unwrap();
    assert_eq!((row.paths, row.granted_paths), (vec!["/srv/private".to_owned()], Vec::<String>::new()), "the premise");
    assert!(!asked(&mut w, &helper, &outside).await, "a folder it named for itself is none it was given");
    // The member's yes is.
    w.member.done("thread.allow_paths", json!({ "thread": helper, "paths": ["/srv/private"], "node": studio }));
    assert!(asked(&mut w, &helper, &outside).await);
    // A thread that works in `/workspace`, on no machine of the owner's.
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": "In the cloud", "folder": "/workspace" }))).unwrap();
    assert!(!asked(&mut w, &boxed, &json!({ "node": "studio", "path": "/workspace/notes.md" })).await, "a sandbox's folder is never a machine's");
}

/// A Hive may ask for a folder for its whole project, and is told so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hive_is_told_it_may_ask_for_its_whole_project() {
    let mut w = world("folders-hive").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let hive = ThreadId::parse(&w.member.created("discussion.create", json!({ "project": w.project, "title": "Plan", "first_message": "What is next?" }))).unwrap();
    let refused = read(&w, Actor::Thread { thread: hive }, "files.read_from_node", json!({ "node": "studio", "path": "/srv/private/plan.md" }));
    says_home(&mut w.studio).await;
    let why = refused.await.unwrap().unwrap_err();
    assert!(why.contains("`thread_allow_paths`") && why.contains("`project_set_sent`"), "{why}");
}

/// Folder access is an agent's to ask for only on a hub whose app shows it:
/// elsewhere its yes would leave a setting with no screen to change it back
/// on. The member sets it either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_agent_asks_for_folder_access_on_a_hub_whose_app_hides_it() {
    for (features, offered) in [("none", false), ("folder_access_policy", true)] {
        let mut w = world_offering(&format!("folders-offered-{offered}"), features).await;
        assert_eq!(w.hub.way.offers_feature("folder_access_policy"), offered, "the premise");
        let home = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "At home", "harness": "a-harness" }))).unwrap();
        for (name, args) in [
            ("workspace.set_folder_access", json!({ "mode": "fine_grained" })),
            ("node.set_folder_access", json!({ "node": w.studio_id, "mode": "fine_grained" })),
            ("project.set_folder_access", json!({ "project": w.project, "mode": "fine_grained" })),
        ] {
            let ask: pill_proto::Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap();
            match w.hub.way.apply(pill_proto::Envelope::new(name, Actor::Thread { thread: home.clone() }, ask)).await {
                Ok(done) if offered => assert!(matches!(done.output, pill_proto::Output::Raised { .. }), "{name}: {done:?}"),
                Err(why) if !offered => assert!(why.to_string().contains("not on this hub yet"), "{name}: {why}"),
                other => panic!("{name}, offered {offered}: {other:?}"),
            }
            w.member.done(name, args);
        }
    }
}

/// Whether a sandbox job of the worker's that sends `folder` may pack it on
/// `node`: `out` as its row says whose word lets it out.
fn packs_as(w: &World, node: &NodeId, folder: &str, out: Value) -> tokio::task::JoinHandle<Result<(), String>> {
    let (record, files, node) = (w.hub.record.clone(), w.hub.nodes.files(), node.clone());
    let by = Actor::Thread { thread: w.worker.clone() };
    let id: pill_proto::JobId = IdGen::new().id(7);
    let job: pill_proto::Job = serde_json::from_value(json!({ "id": id, "thread": w.worker, "command": "ls", "sandbox": { "folder": folder }, "state": "queued", "by": by, "folder_out": out, "rev": 1, "created_rev": 1 })).unwrap();
    tokio::spawn(async move { files.upload_held(&record, &node, &job).await })
}

/// A sandbox job's folder named inside those its thread is allowed is
/// packed only when the machine says it truly lies there: not through a
/// link that leads out. One outside them is only where a member let it out
/// himself; one from before the policy packs none it can't look at; and
/// with every folder allowed nothing is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_packs_no_folder_that_leads_out_of_the_allowed_ones() {
    let mut w = world("folders-job").await;
    let old_id = w.hub.record.read(|store| store.all::<pill_proto::Node>()).await.unwrap().into_iter().find(|node| node.name == "old box").unwrap().id;
    let packs = |w: &World, node: &str, folder: &str| {
        packs_as(w, if node == "studio" { &w.studio_id } else { &old_id }, folder, json!({ "folder": folder, "asker": w.worker }))
    };
    packs(&w, "studio", "/srv/film/link").await.unwrap().unwrap();
    packs(&w, "studio", "/srv/private").await.unwrap().unwrap();
    nothing_asked(&mut w.studio).await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let mut first = true;
    for (folders_only, error, packed) in [(Some(false), None, true), (Some(true), None, false), (None, None, false), (None, Some("/srv/film/link is not a folder"), false)] {
        let pending = packs(&w, "studio", "/srv/film/link");
        if std::mem::take(&mut first) {
            says_home(&mut w.studio).await;
        }
        let order = w.studio.until("the look", |f| if let HubFrame::ListFolder(o) = f { Some(o.clone()) } else { None }).await;
        assert!(order.folders_only && order.path == "/srv/film/link" && order.within == ["/srv/film", "~/cuts", "/srv/luts"] && order.thread.as_ref() == Some(&w.worker), "{order:?}");
        w.studio.send(&NodeFrame::FolderPage(FolderPage { id: order.id, path: "/srv/private".into(), folders_only, error: error.map(str::to_owned), ..FolderPage::default() })).await;
        let said = pending.await.unwrap();
        assert_eq!(said.is_ok(), packed, "{folders_only:?} {error:?}: {said:?}");
        if let (Err(why), None) = (said, error) {
            assert!(why.contains("leads to a folder outside") && !why.contains("/srv/private"), "where it leads is not said: {why}");
        }
    }
    // Outside them as written, whatever they were as it was started: only
    // where a member let that very folder out himself.
    let private = |out: Value| packs_as(&w, &w.studio_id, "/srv/private", out);
    private(json!({ "folder": "/srv/private" })).await.unwrap().unwrap();
    for out in [json!({ "folder": "/srv/private", "asker": w.worker }), json!({ "folder": "/srv/film" }), Value::Null] {
        let why = private(out.clone()).await.unwrap().unwrap_err();
        assert!(why.contains("/srv/private on studio is not in the folders") && why.contains("start the job again"), "{out}: {why}");
    }
    nothing_asked(&mut w.studio).await;
    let pending = packs(&w, "old box", "/srv/film/link");
    says_home(&mut w.old).await;
    assert!(pending.await.unwrap().unwrap_err().contains("update pill.dev"));
    nothing_asked(&mut w.old).await;
}

/// Where a sandbox job of the worker's may land what it brings back, in
/// `lands_in` on `node`: `folder_in` as its row says a member let it land.
fn lands_as(w: &World, node: &NodeId, lands_in: Option<&str>, folder_in: Option<&str>) -> tokio::task::JoinHandle<Result<Vec<String>, String>> {
    lands_for(w, &w.worker, node, lands_in, folder_in, &["/srv/film", "/srv/private"])
}

/// [`lands_as`], for a job of `thread`'s, which may write in `roots`.
fn lands_for(w: &World, thread: &ThreadId, node: &NodeId, lands_in: Option<&str>, folder_in: Option<&str>, roots: &[&str]) -> tokio::task::JoinHandle<Result<Vec<String>, String>> {
    let (record, files, node, lands_in) = (w.hub.record.clone(), w.hub.nodes.files(), node.clone(), lands_in.map(str::to_owned));
    let by = Actor::Thread { thread: thread.clone() };
    let id: pill_proto::JobId = IdGen::new().id(8);
    let job: pill_proto::Job = serde_json::from_value(json!({ "id": id, "thread": thread, "command": "ls", "sandbox": { "upload": false, "pull": { "paths": ["dist"], "to": lands_in } }, "state": "running", "by": by, "folder_in": folder_in, "rev": 1, "created_rev": 1 })).unwrap();
    let roots: Vec<String> = roots.iter().map(|root| (*root).to_owned()).collect();
    tokio::spawn(async move { files.pull_held(&record, &node, &job, lands_in.as_deref(), &roots).await })
}

/// What a sandbox job brings back is weighed as it lands, whatever folder
/// access was as the job was started: once the owner holds the machine to
/// folders, only in those its thread is allowed, its own, or the very
/// folder a member let it land in himself; and no folder it may no longer
/// write counts. With every folder allowed it lands as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_in_flight_lands_nothing_outside_the_folders_allowed_since() {
    let mut w = world("folders-job-lands").await;
    let studio = w.studio_id.clone();
    let both = Ok(vec!["/srv/film".to_owned(), "/srv/private".to_owned()]);
    for lands_in in [Some("/srv/private/out"), Some("/srv/film"), None] {
        assert_eq!(lands_as(&w, &studio, lands_in, None).await.unwrap(), both, "every folder allowed: {lands_in:?}");
    }
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let still = Ok(vec!["/srv/film".to_owned()]);
    let pending = lands_as(&w, &studio, Some("/Users/ana/cuts/day-1"), None);
    says_home(&mut w.studio).await;
    assert_eq!(pending.await.unwrap(), still, "one under its home, told by the machine");
    let own = format!("~/.pill/node/threads/{}/out", w.worker);
    for lands_in in ["/srv/film", "/srv/film/day-1", "~/cuts", "/srv/luts", own.as_str()] {
        assert_eq!(lands_as(&w, &studio, Some(lands_in), None).await.unwrap(), still, "{lands_in}");
    }
    // The member's own word is for the folder he was asked about alone.
    assert_eq!(lands_as(&w, &studio, Some("/srv/private/out"), Some("/srv/private/out")).await.unwrap(), still, "let in by him");
    for (lands_in, folder_in) in [("/srv/private/out", None), ("/srv/private/out", Some("/srv/private")), ("/srv/private/out", Some("/srv/film")), ("/srv/filmed", None), ("/srv/film/../private", None)] {
        let why = lands_as(&w, &studio, Some(lands_in), folder_in).await.unwrap().unwrap_err();
        assert!(why.contains(&format!("{lands_in} on studio is not in the folders")) && why.contains("start the job again"), "{folder_in:?}: {why}");
    }
    nothing_asked(&mut w.studio).await;
    // Allowed since, it lands.
    w.member.done("thread.allow_paths", json!({ "thread": w.worker, "paths": ["/srv/private"], "node": studio }));
    assert_eq!(lands_as(&w, &studio, Some("/srv/private/out"), None).await.unwrap(), both);
}

/// With no folder named, files land where the thread works, weighed as it
/// stands now too: refused once that is allowed it no longer; and, for the
/// machine to weigh the folder it truly runs in, what lets the thread work
/// there is among the folders that count. One only the member let it land
/// in is not, so no link in its place leads anywhere.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_names_no_folder_lands_where_its_thread_may_still_work() {
    let mut w = world("folders-job-works-in").await;
    let studio = w.studio_id.clone();
    // Given its folder by the worker, no word of the member's: none it may
    // write.
    let helper = |w: &mut World, n: u64, folder: &str| {
        let create = serde_json::from_value(json!({ "project": w.project, "title": "Cut", "folder": folder, "origin": { "kind": "thread", "thread": w.worker } })).unwrap();
        let (record, id) = (w.hub.record.clone(), format!("helper-{n}"));
        async move {
            match record.apply(pill_proto::Envelope::new(id, Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the thread is made").output {
                pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
                other => panic!("{other:?}"),
            }
        }
    };
    let (film, private) = (helper(&mut w, 1, "/srv/film/day-1").await, helper(&mut w, 2, "/srv/private/day-1").await);
    let lands = |w: &World, thread: &ThreadId, folder_in: Option<&str>| lands_for(w, thread, &studio, None, folder_in, &[]);
    assert_eq!(lands(&w, &film, None).await.unwrap(), Ok(vec!["/srv/film/day-1".to_owned()]), "every folder allowed");
    assert_eq!(lands(&w, &private, None).await.unwrap(), Ok(vec!["/srv/private/day-1".to_owned()]), "every folder allowed");
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let pending = lands(&w, &film, None);
    says_home(&mut w.studio).await;
    assert_eq!(pending.await.unwrap(), Ok(vec!["/srv/film".to_owned()]), "the project's folder it lies in");
    for folder_in in [None, Some("/srv/private"), Some("/srv/film")] {
        let why = lands(&w, &private, folder_in).await.unwrap().unwrap_err();
        assert!(why.contains("/srv/private/day-1 on studio is not in the folders") && why.contains("start the job again"), "{folder_in:?}: {why}");
    }
    assert_eq!(lands(&w, &private, Some("/srv/private/day-1")).await.unwrap(), Ok(Vec::new()), "let in by him, that very folder alone");
    w.member.done("thread.allow_paths", json!({ "thread": private, "paths": ["/srv/private"], "node": studio }));
    assert_eq!(lands(&w, &private, None).await.unwrap(), Ok(vec!["/srv/private".to_owned()]), "allowed since");
    nothing_asked(&mut w.studio).await;
}

/// A machine gone as it is weighed is waited for, its home unknown: never a
/// refusal the job would end on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_lands_once_its_machine_is_back_to_be_weighed() {
    let mut w = world("folders-job-away").await;
    w.member.done("workspace.set_folder_access", json!({ "mode": "fine_grained" }));
    let away: NodeId = IdGen::new().id(3);
    w.member.done("node.pair", json!({ "id": away, "name": "laptop", "public_key": pill_hub::keys::digest("the-key-the-laptop-was-given") }));
    let why = lands_as(&w, &away, Some("/srv/private/out"), None).await.unwrap().unwrap_err();
    assert_eq!(why, pill_hub::files::MACHINE_WENT_AWAY);
}
