//! An agent reads files on any connected machine through the hub
//! (`files.list_on_node`, `files.read_from_node`, and the machine's
//! volumes, Quick Go-To and recent files: `files.volumes`, `files.find`,
//! `files.recent`), or on the hub's own
//! machine (`node: "hub"`): every machine is the owner's, so any path is
//! read at once, as a member's own read (`unrestricted`), and nothing is
//! asked. A contact's conversation reads none of it: refused before any
//! machine, or the hub's own disk, is looked at.
//!
//! Run with `cargo test -p pill-hub --test files node_files::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{FileKind, FilePiece, FolderEntry, FolderPage, HubFrame, NodeFrame};
use pill_proto::{Actor, ContactId, Envelope, IdGen, MemberId, NodeId, ThreadId};
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+15550100";
const GUESTS: &str = "Guests";

/// A client speaking as a thread, with the token the hub gave it.
fn as_thread(hub: &Hub, thread: &str, now: i64) -> Client {
    connect_thread(hub, &ThreadId::parse(thread).unwrap(), now)
}

/// A read done as the client, off the runtime: it waits on the node.
fn read_later(mut client: Client, name: &'static str, args: Value) -> tokio::task::JoinHandle<(Client, Value)> {
    tokio::task::spawn_blocking(move || {
        let answer = client.ask(json!({ "do": "read", "name": name, "args": args }));
        (client, answer)
    })
}

/// How many asks the record holds, of any thread.
fn asks(member: &mut Client) -> usize {
    member.get("rows", json!({ "kind": "ask" })).as_array().map_or(0, Vec::len)
}

fn listing_of(frame: &HubFrame) -> Option<pill_proto::wire::ListFolder> {
    if let HubFrame::ListFolder(order) = frame {
        Some(order.clone())
    } else {
        None
    }
}

fn read_of(frame: &HubFrame) -> Option<pill_proto::wire::ReadFile> {
    if let HubFrame::ReadFile(order) = frame {
        Some(order.clone())
    } else {
        None
    }
}

/// One listing asked as `client` and answered by the node: the order the
/// node got and the answer the client got. The node may not be counted
/// connected yet at first: asked again until it is.
async fn listed(node: &mut StandIn, mut client: Client, path: &str) -> (Client, pill_proto::wire::ListFolder, Value) {
    loop {
        let pending = read_later(client, "files.list_on_node", json!({ "node": "the edit suite", "path": path }));
        match tokio::time::timeout(Duration::from_secs(3), node.until("the listing", listing_of)).await {
            Ok(order) => {
                let entry = FolderEntry { name: "take-1.mov".into(), kind: FileKind::File, size: 4096, modified: Some(1), hidden: false };
                node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: order.path.clone(), entries: vec![entry], after: None, error: None, node: None, failure: Default::default(), truncated: None, folders_only: None, withheld: false })).await;
                let (back, answer) = pending.await.unwrap();
                return (back, order, answer);
            }
            Err(_) => client = pending.await.unwrap().0,
        }
    }
}

/// One read asked as `client` and answered by the node.
async fn read(node: &mut StandIn, client: Client, path: &str) -> (Client, pill_proto::wire::ReadFile, Value) {
    let pending = read_later(client, "files.read_from_node", json!({ "node": "the edit suite", "path": path, "length": 10_000_000 }));
    let order = node.until("the read", read_of).await;
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 5, text: Some("Wide.".into()), length: 5, ..FilePiece::default() })).await;
    let (back, answer) = pending.await.unwrap();
    (back, order, answer)
}

/// Bytes kept as a member's upload is (`attachment.upload`), carried into
/// `project` as a message there carries it: what the hub keeps of it, and
/// its path and its own folder (`<uploads>/<xx>/<sha>`), resolved.
fn kept_upload(data: &std::path::Path, bytes: &[u8], name: &str, project: Option<&str>) -> (pill_proto::AttachmentMeta, String, String) {
    let stores = pill_hub::attachments::Stores::under(data);
    let kept = pill_hub::attachments::keep_upload(&stores, bytes, Some(name), Some("text/plain"), 1_900_000_000_000).unwrap();
    if let Some(project) = project {
        pill_hub::attachments::carry(&stores.uploads, &kept.id, &project.parse().unwrap());
    }
    let path = std::fs::canonicalize(&kept.path).unwrap();
    let folder = path.parent().unwrap().to_string_lossy().into_owned();
    (kept, path.to_string_lossy().into_owned(), folder)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_agent_reads_any_path_on_any_node_at_once_and_nothing_is_asked() {
    const UNKNOWN: &str = "thr_01JD0000000000000000000002";
    let scratch = Scratch::new("node-files");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the edit suite", "public_key": pill_hub::keys::digest(key) }));
    let project = member.created("project.create", json!({ "name": "Film" }));
    // Hive's task names one folder; reading is not held to it.
    let thread = member.created("thread.create", json!({ "project": project, "title": "Cut the trailer", "paths": ["/srv/footage/trailer"] }));
    let other_project = member.created("project.create", json!({ "name": "Sound" }));
    let elsewhere = member.created("thread.create", json!({ "project": other_project, "title": "Mix the score" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let mut worker = as_thread(&hub, &thread, t0);
    let before = asks(&mut member);

    // Inside the task's paths and far past them, Pill's state and another
    // thread's folder included: each listed at once, as a member's own
    // read, held to no folder.
    for path in [
        "/srv/footage/trailer",
        "/mnt/archive",
        "/",
        "~",
        "~/.pill/node/threads",
        &format!("~/.pill/node/threads/{elsewhere}"),
        "/etc",
        "/Users/ana/Documents",
        "/Volumes/External",
    ] {
        let (back, order, answer) = listed(&mut node, worker, path).await;
        worker = back;
        assert!(order.unrestricted, "{path}: an owner's agent reads as the member does");
        assert!(order.within.is_empty(), "{path}: held to no folder: {:?}", order.within);
        assert_eq!(order.path, path);
        assert_eq!(answer["ok"], true, "{path}: {answer}");
        assert_eq!(answer["result"]["page"]["entries"][0]["name"], "take-1.mov", "{answer}");
        assert!(answer["result"]["asked"].is_null(), "{path}: nothing asked: {answer}");
    }

    // A file anywhere, a piece at a time, held to 256 KiB.
    for path in ["/srv/footage/trailer/notes.txt", "/etc/hosts", &format!("~/.pill/node/threads/{elsewhere}/notes.md"), "~/notes.txt"] {
        let (back, order, answer) = read(&mut node, worker, path).await;
        worker = back;
        assert!(order.unrestricted && order.within.is_empty(), "{path}: {order:?}");
        assert_eq!(order.thread, None);
        assert_eq!(order.length, Some(pill_proto::NODE_READ_MOST));
        assert_eq!(answer["result"]["piece"]["text"], "Wide.", "{answer}");
        assert_eq!(answer["result"]["node"], node_id.as_str(), "{answer}");
    }
    assert_eq!(asks(&mut member), before, "no ask was raised");

    // A thread's own folder the record has never held: refused at the hub
    // as a missing file, and the node is never asked.
    // So is Pill's own data by its shape: `.pill` itself, a hub's, a node's
    // beyond its threads' own folders.
    for path in [format!("~/.pill/node/threads/{UNKNOWN}"), format!("~/.pill/node/threads/{UNKNOWN}/notes.md"), "~/.pill".to_owned(), "~/.pill/hub/record.sqlite3".to_owned(), "~/.pill/node/homes/claude-code/s.jsonl".to_owned()] {
        for name in ["files.read_from_node", "files.list_on_node"] {
            let (back, refused) = read_later(worker, name, json!({ "node": "the edit suite", "path": path })).await.unwrap();
            worker = back;
            assert_eq!(refused["ok"], false, "{name} {path}: {refused}");
            assert_eq!(refused["error"], format!("{path}: No such file or directory"), "{refused}");
        }
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), node.until("no order", |frame| (listing_of(frame).is_some() || read_of(frame).is_some()).then_some(()))).await.is_err(), "the node is never asked");

    // What the node says of a path it can't read comes back as the error.
    let pending = read_later(worker, "files.read_from_node", json!({ "node": "the edit suite", "path": "/nope" }));
    let order = node.until("the read", read_of).await;
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some("/nope: No such file or directory".into()), ..FilePiece::default() })).await;
    let (back, missing) = pending.await.unwrap();
    worker = back;
    assert_eq!(missing["ok"], false, "{missing}");
    assert!(missing.to_string().contains("No such file"), "{missing}");

    // A path that climbs out, an empty one, or one of two lines: refused,
    // and the node is never asked.
    for bad in ["/srv/footage/trailer/../../etc", "", "  ", "/srv/a\n/etc/passwd", "~/../root"] {
        let (back, refused) = read_later(worker, "files.list_on_node", json!({ "node": "the edit suite", "path": bad })).await.unwrap();
        worker = back;
        assert_eq!(refused["ok"], false, "{bad:?}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), node.until("no listing", listing_of)).await.is_err(), "the node is never asked");

    // A machine nobody paired: said with the ones connected, and the hub.
    let (back, unknown) = read_later(worker, "files.list_on_node", json!({ "node": "the attic", "path": "/srv" })).await.unwrap();
    worker = back;
    let said = unknown.to_string();
    assert!(said.contains("the edit suite") && said.contains("hub"), "{said}");

    // A thread of another project, and the member, read the same way.
    let loose = as_thread(&hub, &elsewhere, t0);
    let (_, order, answer) = listed(&mut node, loose, "~/.ssh").await;
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    assert_eq!(answer["ok"], true, "{answer}");
    let as_member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let (_, order, answer) = listed(&mut node, as_member, "/").await;
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(asks(&mut member), before, "still nothing asked");
    drop(worker);
    node.close().await;
}

/// `node: "hub"` (any case) reads the files the hub keeps (its uploads),
/// read on the hub, no node asked, even with none connected; nothing else
/// of the hub's machine: its keys, its record, its quarantine, the
/// system's, or a link out of its uploads. A machine paired as `hub` is
/// read instead, and named once among the machines connected.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_reads_the_hubs_kept_files_by_naming_the_hub_and_nothing_else_of_it() {
    let scratch = Scratch::new("node-files-hub");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let project = member.created("project.create", json!({ "name": "Kitchen" }));
    let thread = member.created("thread.create", json!({ "project": project, "title": "Plan the menu" }));
    // Files the member uploaded, carried into the thread's project as a
    // message there carries them: each in its content's own folder.
    let (_, menu, kept_text) = kept_upload(&data, b"Soup, then bread.", "menu.txt", Some(&project));
    let (_, photo, _) = kept_upload(&data, &[0u8, 159, 146, 150, 1, 2], "photo.bin", Some(&project));
    let kept = std::path::PathBuf::from(&kept_text);
    let data_text = std::fs::canonicalize(&data).unwrap().to_string_lossy().into_owned();
    // What else the hub's folder holds: never read through `hub`.
    for (name, body) in [("master.key", "MASTER-SECRET"), ("keys.db", "KEYS-SECRET"), ("record.sqlite3", "RECORD-SECRET")] {
        if !data.join(name).exists() {
            std::fs::write(data.join(name), body).unwrap();
        }
    }
    std::fs::create_dir_all(data.join("quarantine").join("att_02")).unwrap();
    std::fs::write(data.join("quarantine").join("att_02").join("held.txt"), "HELD-SECRET").unwrap();
    let outside_dir = scratch.dir.join("elsewhere");
    std::fs::create_dir_all(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("plan.md"), "OUTSIDE-SECRET").unwrap();
    let mut worker = as_thread(&hub, &thread, t0);
    let before = asks(&mut member);
    let ask = |client: &mut Client, name: &str, node: &str, path: &str| client.ask(json!({ "do": "read", "name": name, "args": { "node": node, "path": path } }));

    let listed = ask(&mut worker, "files.list_on_node", "hub", &kept_text);
    assert_eq!(listed["ok"], true, "{listed}");
    assert_eq!(listed["result"]["node"], "hub", "{listed}");
    let names: Vec<&str> = listed["result"]["page"]["entries"].as_array().unwrap().iter().filter_map(|e| e["name"].as_str()).collect();
    assert_eq!(names, vec!["menu.txt"], "{listed}");
    for named in ["hub", "HUB", " Hub "] {
        let read = ask(&mut worker, "files.read_from_node", named, &menu);
        assert_eq!(read["ok"], true, "{named}: {read}");
        assert_eq!(read["result"]["node"], "hub", "{read}");
        assert_eq!(read["result"]["piece"]["text"], "Soup, then bread.", "{read}");
    }
    // A piece of it, from an offset.
    let piece = worker.ask(json!({ "do": "read", "name": "files.read_from_node", "args": { "node": "hub", "path": menu, "offset": 6, "length": 4 } }));
    assert_eq!(piece["result"]["piece"]["text"], "then", "{piece}");
    assert_eq!(piece["result"]["piece"]["size"], 17, "{piece}");
    // Bytes that are not text come back as base64.
    let binary = ask(&mut worker, "files.read_from_node", "hub", &photo);
    assert!(binary["result"]["piece"]["base64"].is_string(), "{binary}");
    // A folder is no file, a file no folder, a missing one is said, and a
    // path that is not full, or climbs, is refused.
    assert_eq!(ask(&mut worker, "files.read_from_node", "hub", &kept_text)["ok"], false);
    assert_eq!(ask(&mut worker, "files.list_on_node", "hub", &format!("{kept_text}/menu.txt"))["ok"], false);
    let missing = ask(&mut worker, "files.read_from_node", "hub", &format!("{kept_text}/gone.txt"));
    assert!(missing["error"].as_str().unwrap_or_default().contains("no such file"), "{missing}");
    let relative = ask(&mut worker, "files.read_from_node", "hub", "Cargo.toml");
    assert!(relative.to_string().contains("full path"), "{relative}");
    assert_eq!(ask(&mut worker, "files.read_from_node", "hub", &format!("{kept_text}/../{}/menu.txt", kept.file_name().unwrap().to_string_lossy()))["ok"], false);

    // The rest of the hub's machine: refused, never read, never said.
    let mut outside = vec![
        format!("{data_text}/master.key"),
        format!("{data_text}/keys.db"),
        format!("{data_text}/record.sqlite3"),
        format!("{data_text}/quarantine/att_02/held.txt"),
        format!("{data_text}/quarantine"),
        data_text.clone(),
        std::fs::canonicalize(outside_dir.join("plan.md")).unwrap().to_string_lossy().into_owned(),
        "/".into(),
        "~".into(),
    ];
    if cfg!(target_os = "linux") {
        outside.extend(["/proc/self/environ".to_owned(), "/proc/self/mem".to_owned()]);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(data.join("master.key"), kept.join("key.txt")).unwrap();
        std::os::unix::fs::symlink(&data, kept.join("up")).unwrap();
        outside.extend([format!("{kept_text}/key.txt"), format!("{kept_text}/up/master.key"), format!("{kept_text}/up")]);
    }
    for path in &outside {
        for name in ["files.read_from_node", "files.list_on_node"] {
            let said = ask(&mut worker, name, "hub", path);
            assert_eq!(said["ok"], false, "{name} {path}: {said}");
            let text = said.to_string();
            assert!(text.contains("is not inside the hub's kept files"), "{name} {path}: {said}");
            for secret in ["MASTER-SECRET", "KEYS-SECRET", "RECORD-SECRET", "HELD-SECRET", "OUTSIDE-SECRET", "PATH="] {
                assert!(!text.contains(secret), "{name} {path}: {said}");
            }
        }
    }

    // The member reads the hub's kept files too, any of them: one carried
    // nowhere, and the uploads folder itself.
    let mine = member.get("read", json!({ "name": "files.read_from_node", "args": { "node": "hub", "path": menu } }));
    assert_eq!(mine["piece"]["text"], "Soup, then bread.", "{mine}");
    let (_, loose, _) = kept_upload(&data, b"Carried nowhere.", "loose.txt", None);
    let mine = member.get("read", json!({ "name": "files.read_from_node", "args": { "node": "hub", "path": loose } }));
    assert_eq!(mine["piece"]["text"], "Carried nowhere.", "{mine}");
    let uploads = std::fs::canonicalize(data.join("uploads")).unwrap().to_string_lossy().into_owned();
    let all = member.get("read", json!({ "name": "files.list_on_node", "args": { "node": "hub", "path": uploads } }));
    assert!(all["page"]["entries"].as_array().is_some_and(|entries| entries.iter().any(|e| e["name"] == ".index")), "{all}");
    // A place named that the record does not have: refused, `hub` or not.
    let bogus = worker.ask(json!({ "do": "read", "name": "files.read_from_node", "args": { "node": "hub", "place": "plc_01JD0000000000000000000009", "path": menu } }));
    assert!(bogus.to_string().contains("there is no place"), "{bogus}");
    assert_eq!(asks(&mut member), before, "nothing asked");

    // A machine paired as `hub`: it is read, not the hub's kept files; and
    // an unknown machine's refusal names `hub` once, as that machine.
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-the-hub-named-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": "hub", "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let answer = loop {
        let pending = read_later(worker, "files.list_on_node", json!({ "node": "hub", "path": "/srv" }));
        match tokio::time::timeout(Duration::from_secs(3), node.until("the listing", listing_of)).await {
            Ok(order) => {
                assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
                node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: order.path.clone(), entries: Vec::new(), after: None, error: None, node: None, failure: Default::default(), truncated: None, folders_only: None, withheld: false })).await;
                let (client, answer) = pending.await.unwrap();
                worker = client;
                break answer;
            }
            Err(_) => worker = pending.await.unwrap().0,
        }
    };
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["result"]["node"], node_id.as_str(), "the paired machine answered: {answer}");
    let unknown = ask(&mut worker, "files.list_on_node", "the attic", "/srv");
    let why = unknown["error"].as_str().unwrap_or_default().to_owned();
    assert!(why.contains("connected: hub"), "{unknown}");
    assert_eq!(why.matches("hub").count(), 1, "named once: {why}");
    node.close().await;
}

/// A thread outside any project, as the record takes it.
fn thread_create(project: Option<pill_proto::ProjectId>, title: &str) -> pill_proto::command::ThreadCreate {
    pill_proto::command::ThreadCreate {
        id: None,
        project,
        title: title.into(),
        ask: None,
        role: None,
        model: None,
        harness: None,
        place: None,
        origin: None,
        parent: None,
        outcomes: Vec::new(),
        short_desc: None,
        focus_paths: Vec::new(),
        target: None,
        anywhere: false,
        paths: Vec::new(),
        folder: None,
        effort: None,
        claim_item: None,
        worktree: None,
        claim_lease_ms: None,
        expected_holder_role: None,
        sandbox_image: None,
        first_message: None,
        speed: None,
        source: None,
        handoff: None,
        handoff_post: None,
    }
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: pill_proto::Command) -> pill_proto::Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

fn at(kind: &str, address: &str) -> pill_proto::ChannelAddress {
    pill_proto::ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The owner's line with the assistant on it, and the place contacts'
/// conversations run at.
async fn assistant_line(hub: &Hub, owner: &MemberId) -> pill_proto::PlaceId {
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
    let place = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: GUESTS.into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    match apply(hub, "place", me, Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A contact who wrote on the line, approved as Trusted, and their
/// conversation's thread.
async fn contact(hub: &Hub, owner: &MemberId, place: &pill_proto::PlaceId, name: &str, phone: &str) -> (ContactId, ThreadId) {
    use pill_proto::command::*;
    use pill_proto::*;
    apply(hub, &format!("hi-{phone}"), Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", phone), format!("hi it's {name}"), 1))).await;
    let from = phone.to_owned();
    let request = hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == from).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(place.clone())),
        name: Some(name.into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(hub, &format!("approve-{phone}"), Actor::Member { member: owner.clone() }, Command::AssistantContactApprove(approve)).await;
    let who = name.to_owned();
    hub.record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == who).unwrap().id;
            let thread = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id;
            Ok((contact, thread))
        })
        .await
        .unwrap()
}

/// A contact's conversation reads no file on any machine, nor on the hub:
/// refused before anything is looked at, through the tools' way and
/// straight at the read itself, whatever it names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_conversation_reads_no_file_on_any_machine_nor_the_hub() {
    let scratch = Scratch::new("node-files-contact");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    // The member's upload, carried into the shop's project below.
    let (kept, plan_path, secret_text) = kept_upload(&data, b"The owner's plan.", "plan.md", None);
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let place = assistant_line(&hub, &owner).await;
    let (maya, maya_thread) = contact(&hub, &owner, &place, "Maya", "+15550111").await;
    assert_eq!(hub.way.sender_of(&Actor::Thread { thread: maya_thread.clone() }).await, pill_hub::attachments::Sender::Contact(maya.to_string()));
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-guests-node-key";
    member.done("node.pair", json!({ "id": node_id, "name": GUESTS, "public_key": pill_hub::keys::digest(key) }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    let before = asks(&mut member);

    let files = hub.way.files().expect("the hub reads files on nodes").clone();
    let actor = Actor::Thread { thread: maya_thread.clone() };
    let mut socket = as_thread(&hub, maya_thread.as_str(), t0);
    for name in ["files.list_on_node", "files.read_from_node", "files.grep", "files.volumes", "files.find", "files.recent"] {
        for args in [
            json!({ "node": GUESTS, "path": "/srv/shared", "query": "plan" }),
            json!({ "node": GUESTS, "query": "/srv/shared/", "fresh": true }),
            json!({ "node": GUESTS, "scope": "all" }),
            json!({ "node": GUESTS, "path": "~/.ssh/id_ed25519" }),
            json!({ "path": "/etc/hosts" }),
            json!({ "place": place, "path": "~" }),
            json!({ "node": "hub", "path": secret_text }),
            json!({ "node": "hub", "path": plan_path }),
        ] {
            // At the read itself: refused, saying why in plain words.
            let refused = files.agent_read(&hub.record, Some(&hub.way), &actor, name, args.clone()).await.expect_err("a contact reads nothing");
            assert!(refused.contains("can't read files on the owner's machines"), "{name} {args}: {refused}");
            assert!(!refused.contains("Soup") && !refused.contains("plan"), "{refused}");
            // Through the tools' way, as the conversation would call it.
            let said = socket.ask(json!({ "do": "read", "name": name, "args": args }));
            assert_eq!(said["ok"], false, "{name} {args}: {said}");
            assert!(!said.to_string().contains("The owner's plan"), "{said}");
        }
    }
    // No order reached the node, and nothing was asked of the member.
    let asked = tokio::time::timeout(
        Duration::from_millis(500),
        node.until("no order", |frame| matches!(frame, HubFrame::ListFolder(_) | HubFrame::ReadFile(_) | HubFrame::ListVolumes(_) | HubFrame::FindFiles(_) | HubFrame::RecentFiles(_)).then_some(())),
    )
    .await;
    assert!(asked.is_err(), "the node is never asked for a contact");
    assert_eq!(asks(&mut member), before);

    // The owner's own threads still read: a thread of work, here.
    let project = member.created("project.create", json!({ "name": "Shop" }));
    pill_hub::attachments::carry(&data.join("uploads"), &kept.id, &project.parse().unwrap());
    let work = member.created("thread.create", json!({ "project": project, "title": "Restock" }));
    let mut worker = as_thread(&hub, &work, t0);
    let read = worker.ask(json!({ "do": "read", "name": "files.read_from_node", "args": { "node": "hub", "path": plan_path } }));
    assert_eq!(read["result"]["piece"]["text"], "The owner's plan.", "{read}");
    let plan = json!({ "node": "hub", "path": plan_path });
    let reads = |actor: Actor| {
        let (files, hub, plan) = (files.clone(), &hub, plan.clone());
        async move { files.agent_read(&hub.record, Some(&hub.way), &actor, "files.read_from_node", plan).await }
    };

    // A helper Maya's conversation starts is hers too: refused the same.
    let mut caps = pill_proto::Capabilities::preset(pill_proto::Tier::Trusted).unwrap();
    caps.run_tools = true;
    let access = pill_proto::AccessChoice { tier: pill_proto::Tier::Custom, caps: Some(caps), seed: None };
    apply(&hub, "maya-runs-tools", Actor::Member { member: owner.clone() }, pill_proto::Command::AssistantContactSetTier(pill_proto::assistant::ContactSetTier { contact: maya.clone(), access })).await;
    // Her harness's helper, as the hub starts one while her turn runs.
    let wanted = pill_proto::command::TurnWanted { thread: maya_thread.clone(), person_waiting: false, move_up_only_if_queued: false };
    apply(&hub, "maya-turn", Actor::Hub, pill_proto::Command::HubTurnWanted(wanted)).await;
    let helper_wanted = pill_proto::command::HelperWanted { id: None, parent: maya_thread.clone(), title: "Look it up".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    apply(&hub, "maya-helper", Actor::Hub, pill_proto::Command::HubHelperWanted(helper_wanted)).await;
    let parent = maya_thread.clone();
    let helper: ThreadId = hub
        .record
        .read(move |store| Ok(store.all::<pill_proto::Thread>()?.into_iter().find(|t| t.parent.as_ref().is_some_and(|p| p.thread == parent)).map(|t| t.id)))
        .await
        .unwrap()
        .expect("Maya's helper");
    assert!(matches!(hub.way.sender_of(&Actor::Thread { thread: helper.clone() }).await, pill_hub::attachments::Sender::Contact(_)), "the helper is Maya's");
    let refused = reads(Actor::Thread { thread: helper.clone() }).await.expect_err("a contact's helper reads nothing");
    assert!(refused.contains("can't read files on the owner's machines"), "{refused}");
    // A routine's run and an outside caller: refused.
    let routine: pill_proto::RoutineId = IdGen::new().id(7);
    for who in [Actor::Routine { routine }, Actor::Outside { name: "a-webhook".into() }] {
        let refused = reads(who.clone()).await.expect_err("only the member, the hub or a thread");
        assert!(refused.contains("only the member, the hub or a thread"), "{who:?}: {refused}");
    }

    // The owner's assistant, his project's Hive and a thread at Home read.
    let assistant = hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|w| w.assistant_thread))).await.unwrap().expect("the owner's assistant thread");
    let project_id = project.clone();
    let hive_role = hub
        .record
        .read(move |store| {
            Ok(store.all::<pill_proto::Role>()?.into_iter().find(|role| role.project_role == Some(pill_proto::ProjectRole::Hive) && matches!(&role.scope, pill_proto::Scope::Project { project } if project.as_str() == project_id)).map(|role| role.id))
        })
        .await
        .unwrap()
        .expect("the project's Hive role");
    // A thread the member starts in a project is its discussion with Hive.
    let hive: ThreadId = work.parse().unwrap();
    assert_eq!(member.thread(&work).0["role"], hive_role.as_str(), "the project's Hive");
    let home: ThreadId = match apply(&hub, "home", Actor::Member { member: owner.clone() }, pill_proto::Command::ThreadCreate(thread_create(None, "At home"))).await.output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    for (who, thread) in [("assistant", &assistant), ("hive", &hive), ("home", &home)] {
        assert!(!matches!(hub.way.sender_of(&Actor::Thread { thread: thread.clone() }).await, pill_hub::attachments::Sender::Contact(_)), "{who}");
        let read = reads(Actor::Thread { thread: thread.clone() }).await.unwrap_or_else(|why| panic!("{who}: {why}"));
        assert_eq!(read["piece"]["text"], "The owner's plan.", "{who}: {read}");
    }
    drop(socket);
    node.close().await;
    hub.stop().await;
}

/// `files.volumes`, `files.find` and `files.recent` go to the node and come
/// back as it said, for the member and an owner's thread alike; what the
/// node says of threads' own folders is held to what the caller sees: a
/// sealed compartment's threads, and threads the record does not have, are
/// dropped before the answer, and their projects' folders are never named
/// to the node for a thread outside them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn volumes_quick_go_to_and_recent_files_hold_threads_to_what_the_caller_sees() {
    use pill_proto::wire::{FilesFound, RecentFilesPage, VolumesPage};
    use pill_proto::{FindHit, HitKind, HitVia, PathJump, RecentEntry, RecentThread, Volume, VolumeKind};
    const UNKNOWN: &str = "thr_01JD0000000000000000000009";
    let scratch = Scratch::new("node-files-goto");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-this-node-was-given";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the edit suite", "public_key": pill_hub::keys::digest(key) }));
    let film = member.created("project.create", json!({ "name": "Film" }));
    let thread = member.created("thread.create", json!({ "project": film, "title": "Cut the trailer", "paths": ["/srv/footage/trailer"] }));
    let sibling = member.created("thread.create", json!({ "project": film, "title": "Grade the trailer" }));
    let client = member.created("project.create", json!({ "name": "Client A" }));
    let sealed = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client, "compartment": sealed }));
    let hidden = member.created("thread.create", json!({ "project": client, "title": "Client brief", "paths": ["/srv/client-a"] }));
    let mut node = welcomed_v2(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    let mut worker = as_thread(&hub, &thread, t0);
    let before = asks(&mut member);

    // The volumes: asked of the node, said back as it said them.
    let volumes_of = |frame: &HubFrame| if let HubFrame::ListVolumes(order) = frame { Some(order.clone()) } else { None };
    let answer = loop {
        let pending = read_later(worker, "files.volumes", json!({ "node": "the edit suite", "fresh": true }));
        match tokio::time::timeout(Duration::from_secs(3), node.until("the volumes", volumes_of)).await {
            Ok(order) => {
                assert!(order.fresh);
                let home = Volume { id: "vol:home".into(), name: "Home".into(), path: "/home/ana".into(), kind: VolumeKind::Home, ..Volume::default() };
                node.send(&NodeFrame::VolumesPage(VolumesPage { id: order.id.clone(), os: "linux".into(), home: "/home/ana".into(), volumes: vec![home], volumes_rev: 4, refreshed_at: t0, error: None })).await;
                let (back, answer) = pending.await.unwrap();
                worker = back;
                break answer;
            }
            Err(_) => worker = pending.await.unwrap().0,
        }
    };
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["result"]["volumes"][0]["id"], "vol:home", "{answer}");
    assert_eq!(answer["result"]["volumes_rev"], 4, "{answer}");
    assert_eq!(answer["result"]["node"], node_id.as_str(), "{answer}");

    // Quick Go-To: the limit held to its most, the projects' folders the
    // thread sees named for indexing, never a sealed one's.
    let hit = |name: &str, thread: Option<&str>| FindHit {
        path: format!("/w/{name}"),
        name: name.into(),
        parent: "/w".into(),
        kind: HitKind::File,
        thread_id: thread.map(str::to_owned),
        score: 9000,
        via: HitVia::Index,
        ..FindHit::default()
    };
    let hits = vec![hit("cut-plain.md", None), hit("cut-sibling.md", Some(sibling.as_str())), hit("cut-sealed.md", Some(hidden.as_str())), hit("cut-unknown.md", Some(UNKNOWN))];
    let finding = |frame: &HubFrame| if let HubFrame::FindFiles(order) = frame { Some(order.clone()) } else { None };
    let find = |client: Client, args: Value| read_later(client, "files.find", args);
    let pending = find(worker, json!({ "node": "the edit suite", "query": "cut", "limit": 999 }));
    let order = node.until("the search", finding).await;
    assert_eq!(order.limit, Some(pill_proto::FIND_LIMIT_MOST));
    assert!(order.roots.contains(&"/srv/footage/trailer".to_owned()), "{:?}", order.roots);
    assert!(!order.roots.iter().any(|root| root.contains("client-a")), "a sealed project's folder is never named: {:?}", order.roots);
    let jump = PathJump { path: format!("/home/ana/.pill/node/threads/{hidden}/brief.md"), status: pill_proto::JumpStatus::Found, kind: Some(HitKind::File), ..PathJump::default() };
    let counts: std::collections::BTreeMap<String, u64> = [(sibling.clone(), 1), (hidden.clone(), 1), (UNKNOWN.to_owned(), 1)].into_iter().collect();
    node.send(&NodeFrame::FilesFound(FilesFound { id: order.id.clone(), query: "cut".into(), hits: hits.clone(), total_matched: 4, thread_matches: counts.clone(), indexed_files: 10, indexed_at: Some(t0), path_jump: Some(jump), ..FilesFound::default() })).await;
    let (back, answer) = pending.await.unwrap();
    worker = back;
    assert_eq!(answer["ok"], true, "{answer}");
    let names: Vec<&str> = answer["result"]["hits"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert_eq!(names, vec!["cut-plain.md", "cut-sibling.md"], "{answer}");
    assert_eq!(answer["result"]["total_matched"], 2, "{answer}");
    assert_eq!(answer["result"]["indexed_at"], t0, "{answer}");
    // A path the query named inside the sealed thread's folder: as if not there.
    assert_eq!(answer["result"]["path_jump"]["status"], "not_found", "{answer}");
    assert!(answer["result"]["path_jump"]["kind"].is_null(), "{answer}");
    assert!(answer["result"].get("thread_matches").is_none(), "per-thread counts never leave the hub: {answer}");
    // A query of its own default limit; the project folders, named a moment
    // ago and unchanged, are not named again on each key typed.
    let pending = find(worker, json!({ "node": "the edit suite", "query": "x" }));
    let order = node.until("the search", finding).await;
    assert_eq!(order.limit, Some(pill_proto::FIND_LIMIT));
    assert!(order.roots.is_empty(), "{:?}", order.roots);
    node.send(&NodeFrame::FilesFound(FilesFound { id: order.id.clone(), ..FilesFound::default() })).await;
    worker = pending.await.unwrap().0;
    // A warm query (empty) names them again.
    let pending = find(worker, json!({ "node": "the edit suite", "query": "" }));
    let order = node.until("the warm search", finding).await;
    assert!(order.roots.contains(&"/srv/footage/trailer".to_owned()), "{:?}", order.roots);
    node.send(&NodeFrame::FilesFound(FilesFound { id: order.id.clone(), ..FilesFound::default() })).await;
    worker = pending.await.unwrap().0;
    // A path into a sealed thread's folder where the node keeps threads
    // elsewhere (its own data folder, a Windows path): held back by the
    // thread the node said it is in, whatever the path looks like.
    for path in [format!("/srv/pill-data/threads/{hidden}/brief.md"), format!("D:\\pill\\threads\\{hidden}\\brief.md")] {
        let pending = find(worker, json!({ "node": "the edit suite", "query": path, "kind": "folder" }));
        let order = node.until("the jump", finding).await;
        let jump = PathJump { path: path.clone(), status: pill_proto::JumpStatus::Found, kind: Some(HitKind::File), thread_id: Some(hidden.clone()), ..PathJump::default() };
        let mut held = hit("brief.md", Some(hidden.as_str()));
        held.via = HitVia::Path;
        let one: std::collections::BTreeMap<String, u64> = [(hidden.clone(), 1)].into_iter().collect();
        node.send(&NodeFrame::FilesFound(FilesFound { id: order.id.clone(), query: path.clone(), hits: vec![held], total_matched: 1, thread_matches: one, path_jump: Some(jump), ..FilesFound::default() })).await;
        let (back, answer) = pending.await.unwrap();
        worker = back;
        assert_eq!(answer["result"]["path_jump"]["status"], "not_found", "{path}: {answer}");
        assert!(answer["result"]["path_jump"]["kind"].is_null(), "{answer}");
        assert_eq!(answer["result"]["total_matched"], 0, "{answer}");
        assert!(answer["result"]["hits"].as_array().unwrap().is_empty(), "{answer}");
    }
    // A query of two lines, or a root that climbs out: refused, the node never asked.
    for bad in [json!({ "node": "the edit suite", "query": "a\nb" }), json!({ "node": "the edit suite", "query": "a", "root": "/srv/../etc" })] {
        let (back, refused) = find(worker, bad.clone()).await.unwrap();
        worker = back;
        assert_eq!(refused["ok"], false, "{bad}: {refused}");
    }
    assert!(tokio::time::timeout(Duration::from_millis(300), node.until("no search", finding)).await.is_err());

    // The member sees every thread: the sealed one's hit too, its folder named.
    let as_member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let pending = find(as_member, json!({ "node": "the edit suite", "query": "cut" }));
    let order = node.until("the member's search", finding).await;
    assert!(order.roots.contains(&"/srv/client-a".to_owned()), "{:?}", order.roots);
    node.send(&NodeFrame::FilesFound(FilesFound { id: order.id.clone(), query: "cut".into(), hits: hits.clone(), total_matched: 4, ..FilesFound::default() })).await;
    let (_, answer) = pending.await.unwrap();
    let names: Vec<&str> = answer["result"]["hits"].as_array().unwrap().iter().filter_map(|h| h["name"].as_str()).collect();
    assert!(names.contains(&"cut-sealed.md"), "{answer}");

    // Recent files: only the threads it sees are looked at; what the node
    // says of any other is dropped; each kept one said with its title and
    // project, the newest first, its entries held to `per_thread_limit`.
    let recent_of = |frame: &HubFrame| if let HubFrame::RecentFiles(order) = frame { Some(order.clone()) } else { None };
    let pending = read_later(worker, "files.recent", json!({ "node": "the edit suite", "per_thread_limit": 1, "limit": 500 }));
    let order = node.until("the recent files", recent_of).await;
    let only = order.threads.clone().expect("a thread's look names the threads it sees");
    assert!(only.contains(&thread) && only.contains(&sibling) && !only.contains(&hidden), "{only:?}");
    assert_eq!(order.per_thread_limit, Some(1));
    assert_eq!(order.limit, Some(pill_proto::RECENT_FILES_MOST));
    // The project folders go too, for the node to find their newest files.
    assert!(order.roots.contains(&"/srv/footage/trailer".to_owned()), "{:?}", order.roots);
    let entry = |name: &str, at: i64| RecentEntry { name: name.into(), path: format!("/t/{name}"), kind: HitKind::File, modified: Some(at), ..RecentEntry::default() };
    let group = |id: &str, at: i64| RecentThread { thread_id: id.into(), folder: format!("/t/{id}"), newest_at: Some(at), total_entries: 2, has_more: true, entries: vec![entry("a.md", at), entry("b.md", at - 1)], ..RecentThread::default() };
    let groups = vec![group(&thread, t0 - 10), group(&sibling, t0), group(&hidden, t0 + 5), group(UNKNOWN, t0 + 9)];
    let file = |name: &str, thread: Option<&str>| pill_proto::RecentFile { path: format!("/t/{name}"), name: name.into(), parent: "/t".into(), kind: HitKind::File, thread_id: thread.map(str::to_owned), modified: Some(t0), ..pill_proto::RecentFile::default() };
    let files = vec![file("plain.txt", None), file("mine.md", Some(thread.as_str())), file("sealed.md", Some(hidden.as_str())), file("lost.md", Some(UNKNOWN))];
    node.send(&NodeFrame::RecentFilesPage(RecentFilesPage { id: order.id.clone(), threads: groups, files, ms: 3, error: None })).await;
    let (back, answer) = pending.await.unwrap();
    worker = back;
    assert_eq!(answer["ok"], true, "{answer}");
    let threads = answer["result"]["threads"].as_array().unwrap();
    let ids: Vec<&str> = threads.iter().filter_map(|t| t["thread_id"].as_str()).collect();
    assert_eq!(ids, vec![sibling.as_str(), thread.as_str()], "{answer}");
    assert_eq!(threads[0]["thread_title"], "Grade the trailer", "{answer}");
    assert_eq!(threads[0]["project_name"], "Film", "{answer}");
    assert_eq!(threads[0]["project_id"], film.as_str(), "{answer}");
    assert_eq!(threads[0]["entries"].as_array().unwrap().len(), 1, "{answer}");
    assert!(!answer.to_string().contains(&hidden) && !answer.to_string().contains("Client brief"), "{answer}");
    // Its files: Home's, and those of the threads it sees; never a sealed one's.
    let said: Vec<&str> = answer["result"]["files"].as_array().unwrap().iter().filter_map(|f| f["name"].as_str()).collect();
    assert_eq!(said, vec!["plain.txt", "mine.md"], "{answer}");
    assert_eq!(asks(&mut member), before, "nothing asked");
    drop(worker);
    node.close().await;
}

/// A node from before the volumes, Quick Go-To and recent files is told
/// so at once: never asked, never waited on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_from_before_is_told_to_update_at_once_never_waited_on() {
    let scratch = Scratch::new("node-files-old");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let key = "the-key-of-an-old-node";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the old laptop", "public_key": pill_hub::keys::digest(key) }));
    // Said hello with none of the files reads' feature.
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), key).await;
    wait("the node, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));
    for (name, args) in [("files.volumes", json!({})), ("files.find", json!({ "query": "notes" })), ("files.recent", json!({}))] {
        let began = std::time::Instant::now();
        let said = member.ask(json!({ "do": "read", "name": name, "args": args }));
        assert_eq!(said["ok"], false, "{name}: {said}");
        assert!(said.to_string().contains("update this machine's pill.dev"), "{name}: {said}");
        assert!(began.elapsed() < Duration::from_secs(5), "{name}: told at once, not after the answer's time: {:?}", began.elapsed());
    }
    let asked = tokio::time::timeout(
        Duration::from_millis(300),
        node.until("no order", |frame| matches!(frame, HubFrame::ListVolumes(_) | HubFrame::FindFiles(_) | HubFrame::RecentFiles(_)).then_some(())),
    )
    .await;
    assert!(asked.is_err(), "the old node is never asked");
    node.close().await;
}

/// The reveal order the node gets for a pending read, or the read's own
/// answer said in the panic when the hub answered without asking it.
async fn reveal_order(node: &mut StandIn, pending: &mut tokio::task::JoinHandle<(Client, Value)>) -> pill_proto::wire::RevealFile {
    let reveal_of = |frame: &HubFrame| if let HubFrame::RevealFile(order) = frame { Some(order.clone()) } else { None };
    tokio::select! {
        order = node.until("the reveal", reveal_of) => order,
        done = &mut *pending => panic!("answered before the node was asked: {}", done.unwrap().1),
    }
}

/// `files.reveal` goes only to a machine that said `files_reveal` (one
/// with a desktop): `files.volumes` says which (`can_reveal`, beside
/// `os`), a machine without it, the hub's own, one away and an ambiguous
/// call are refused at once, never waited on; the node's answer is said
/// back as it said it; a path not absolute is in the folder the thread
/// works in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_reveal_goes_only_to_a_machine_that_says_it_can_show_files() {
    use pill_proto::wire::{FileRevealed, RevealFile, VolumesPage};
    let scratch = Scratch::new("node-files-reveal");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut ids = IdGen::new();
    let (studio_id, server_id, laptop_id): (NodeId, NodeId, NodeId) = (ids.id(1), ids.id(2), ids.id(3));
    let (studio_key, server_key, laptop_key) = ("the-studio-key", "the-server-key", "the-laptop-key");
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": studio_id, "name": "the studio", "public_key": pill_hub::keys::digest(studio_key) }));
    member.done("node.pair", json!({ "id": server_id, "name": "the server", "public_key": pill_hub::keys::digest(server_key) }));
    member.done("node.pair", json!({ "id": laptop_id, "name": "the laptop", "public_key": pill_hub::keys::digest(laptop_key) }));
    let film = member.created("project.create", json!({ "name": "Film" }));
    let thread = member.created("thread.create", json!({ "project": film, "title": "Cut the trailer", "paths": ["/srv/footage"], "folder": "/srv/footage/trailer" }));
    let address = format!("ws://{}", hub.node_address());
    // A desktop that says it shows files, and a headless server that does not.
    let mut studio = match StandIn::hello_full(&address, studio_id.as_str(), studio_key, None, false, &["durable_steer", pill_proto::wire::FILES_V2_FEATURE, pill_proto::wire::FILES_REVEAL_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let mut server = welcomed_v2(&address, server_id.as_str(), server_key).await;
    wait("both connected", SOON, || {
        let nodes = member.get("nodes", json!({}));
        let connected = nodes["nodes"].as_array().map_or(0, |all| all.iter().filter(|n| n["connected"] == true).count());
        (connected == 2).then_some(())
    });

    // `files.volumes` says whether each can show files, beside its system.
    let volumes_of = |frame: &HubFrame| if let HubFrame::ListVolumes(order) = frame { Some(order.clone()) } else { None };
    for (node, name, os, can) in [(&mut studio, "the studio", "macos", true), (&mut server, "the server", "linux", false)] {
        let pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.volumes", json!({ "node": name }));
        let order = node.until("the volumes", volumes_of).await;
        node.send(&NodeFrame::VolumesPage(VolumesPage { id: order.id.clone(), os: os.into(), home: "/home/ana".into(), ..VolumesPage::default() })).await;
        let (_, answer) = pending.await.unwrap();
        assert_eq!(answer["ok"], true, "{name}: {answer}");
        assert_eq!(answer["result"]["os"], os, "{name}: {answer}");
        assert_eq!(answer["result"]["can_reveal"], can, "{name}: {answer}");
    }

    // Refused at once: a machine that never said it, the hub's own, one
    // away, none named with two connected, and a path with a new line.
    let refused = [
        (json!({ "node": "the server", "path": "/etc/hosts" }), "can't show files"),
        (json!({ "node": "hub", "path": "/tmp" }), "the hub's own machine"),
        (json!({ "node": "the laptop", "path": "/tmp" }), "the laptop is away"),
        (json!({ "path": "/tmp" }), "several machines are connected: choose the one to show it on"),
        (json!({ "node": "the studio", "path": "/tmp/a\nb" }), "control characters"),
        (json!({ "node": "the studio", "path": "/tmp/../etc" }), "climb out"),
        (json!({ "node": "the studio", "path": "/tmp", "thread": "thr_01JD0000000000000000000009" }), "no thread"),
    ];
    for (args, said) in refused {
        let began = std::time::Instant::now();
        let answer = member.ask(json!({ "do": "read", "name": "files.reveal", "args": args }));
        assert_eq!(answer["ok"], false, "{args}: {answer}");
        assert!(answer.to_string().contains(said), "{args}: {answer}");
        assert!(began.elapsed() < Duration::from_secs(5), "{args}: told at once: {:?}", began.elapsed());
    }
    let reveal_of = |frame: &HubFrame| if let HubFrame::RevealFile(order) = frame { Some(order.clone()) } else { None };
    let asked = tokio::time::timeout(Duration::from_millis(300), server.until("no reveal", reveal_of)).await;
    assert!(asked.is_err(), "the server is never asked to show a file");
    let asked = tokio::time::timeout(Duration::from_millis(300), studio.until("no reveal", reveal_of)).await;
    assert!(asked.is_err(), "a refused reveal never reaches the studio");

    // Shown: the node's answer said back, naming the machine.
    let mut pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.reveal", json!({ "node": "the studio", "path": "~/Movies/cut 1.mov" }));
    let order: RevealFile = reveal_order(&mut studio, &mut pending).await;
    assert_eq!(order.path, "~/Movies/cut 1.mov");
    studio.send(&NodeFrame::FileRevealed(FileRevealed { id: order.id.clone(), path: Some("/Users/ana/Movies/cut 1.mov".into()), error: None })).await;
    let (_, answer) = pending.await.unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["result"]["path"], "/Users/ana/Movies/cut 1.mov", "{answer}");
    assert_eq!(answer["result"]["node"], studio_id.as_str(), "{answer}");

    // Not shown: why, as the node said it.
    let mut pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.reveal", json!({ "node": "the studio", "path": "/gone.txt" }));
    let order = reveal_order(&mut studio, &mut pending).await;
    studio.send(&NodeFrame::FileRevealed(FileRevealed { id: order.id.clone(), path: None, error: Some("that path does not exist".into()) })).await;
    let (_, answer) = pending.await.unwrap();
    assert_eq!(answer["ok"], false, "{answer}");
    assert!(answer.to_string().contains("that path does not exist"), "{answer}");

    // Of a thread: a path not absolute is in the folder it works in.
    let mut pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.reveal", json!({ "node": "the studio", "thread": thread, "path": "exports/final.mov" }));
    let order = reveal_order(&mut studio, &mut pending).await;
    assert_eq!(order.path, "/srv/footage/trailer/exports/final.mov");
    assert_eq!(order.thread.as_ref().map(ThreadId::as_str), Some(thread.as_str()));
    studio.send(&NodeFrame::FileRevealed(FileRevealed { id: order.id.clone(), path: Some(order.path.clone()), error: None })).await;
    let (_, answer) = pending.await.unwrap();
    assert_eq!(answer["ok"], true, "{answer}");

    // Of a thread the record names no folder for: the path as named, with
    // its thread, so the node finds it in the thread's own folder there.
    let bare = member.created("thread.create", json!({ "project": film, "title": "Grade the trailer" }));
    let mut pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.reveal", json!({ "node": "the studio", "thread": bare, "path": "exports/final.mov" }));
    let order = reveal_order(&mut studio, &mut pending).await;
    assert_eq!(order.path, "exports/final.mov");
    assert_eq!(order.thread.as_ref().map(ThreadId::as_str), Some(bare.as_str()));
    studio.send(&NodeFrame::FileRevealed(FileRevealed { id: order.id.clone(), path: Some("/var/pill/threads/x/exports/final.mov".into()), error: None })).await;
    let (_, answer) = pending.await.unwrap();
    assert_eq!(answer["ok"], true, "{answer}");

    // A project's Hive and its worker are refused at the read itself,
    // whichever way they call: the reveal acts on the owner's screen, so it
    // is the owner's and Home's alone (`tools::HIVE_EXCLUDED`, TP-4 Review 1
    // P1-2), and never reaches the studio.
    let mut hive = as_thread(&hub, &thread, t0);
    let roles = member.get("rows", json!({ "kind": "role" }));
    let workhorse = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == film.as_str() && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .unwrap_or_else(|| panic!("no workhorse role: {roles}"))
        .to_owned();
    let helper = hive.created("thread.create", json!({ "project": film, "title": "Cut the teaser", "role": workhorse }));
    let worker = as_thread(&hub, &helper, t0);
    for (who, mut client) in [("the Hive", hive), ("a worker", worker)] {
        let began = std::time::Instant::now();
        let answer = client.ask(json!({ "do": "read", "name": "files.reveal", "args": { "node": "the studio", "path": "/tmp" } }));
        assert_eq!(answer["ok"], false, "{who}: {answer}");
        assert!(answer.to_string().contains("not one of this thread's tools"), "{who}: {answer}");
        assert!(began.elapsed() < Duration::from_secs(5), "{who} told at once: {:?}", began.elapsed());
        let asked = tokio::time::timeout(Duration::from_millis(300), studio.until("no reveal", reveal_of)).await;
        assert!(asked.is_err(), "{who}'s reveal never reaches the studio");
    }

    studio.close().await;
    server.close().await;
}

/// A node in a cloud sandbox (its hello names a provider) never shows a
/// path, even when it says `files_reveal`: `files.volumes` says it can't,
/// and a reveal is refused at once, never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandboxed_node_never_shows_files_whatever_it_says() {
    use pill_proto::wire::VolumesPage;
    let scratch = Scratch::new("node-files-reveal-sandbox");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let box_id: NodeId = IdGen::new().id(1);
    let key = "the-box-key";
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": box_id, "name": "the box", "public_key": pill_hub::keys::digest(key) }));
    let address = format!("ws://{}", hub.node_address());
    let features = ["durable_steer", pill_proto::wire::FILES_V2_FEATURE, pill_proto::wire::FILES_REVEAL_FEATURE];
    let mut node = StandIn::welcomed_in_sandbox(&address, box_id.as_str(), key, &features, "sbx_01JD0000000000000000000001").await;
    wait("the box, connected", SOON, || (member.get("nodes", json!({}))["nodes"][0]["connected"] == true).then_some(()));

    let pending = read_later(Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() })), "files.volumes", json!({ "node": "the box" }));
    let order = node.until("the volumes", |frame| if let HubFrame::ListVolumes(order) = frame { Some(order.clone()) } else { None }).await;
    node.send(&NodeFrame::VolumesPage(VolumesPage { id: order.id.clone(), os: "macos".into(), home: "/Users/ana".into(), ..VolumesPage::default() })).await;
    let (_, answer) = pending.await.unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["result"]["can_reveal"], false, "{answer}");

    let began = std::time::Instant::now();
    let answer = member.ask(json!({ "do": "read", "name": "files.reveal", "args": { "node": "the box", "path": "/tmp" } }));
    assert_eq!(answer["ok"], false, "{answer}");
    assert!(answer.to_string().contains("can't show files"), "{answer}");
    assert!(began.elapsed() < Duration::from_secs(5), "told at once: {:?}", began.elapsed());
    let asked = tokio::time::timeout(Duration::from_millis(300), node.until("no reveal", |frame| matches!(frame, HubFrame::RevealFile(_)).then_some(()))).await;
    assert!(asked.is_err(), "a sandbox is never asked to show a file");
    node.close().await;
}

/// A stand-in node that says it answers the volumes, Quick Go-To and
/// recent files, welcomed.
async fn welcomed_v2(address: &str, node: &str, key: &str) -> StandIn {
    match StandIn::hello_full(address, node, key, None, false, &["durable_steer", pill_proto::wire::FILES_V2_FEATURE]).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// RF-1 P2-1: an agent's read naming no machine, with several connected,
/// goes to the one its project's work runs on; with none such (the
/// member's own, or a project that names none), to the one on the hub's own
/// machine; and with neither, it asks which.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_naming_no_machine_goes_where_the_work_runs_then_to_the_hubs_own() {
    let scratch = Scratch::new("node-files-default-machine");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let t0 = 1_900_000_000_000;
    let clock = Arc::new(ManualClock::at(t0));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let (studio, laptop): (NodeId, NodeId) = (IdGen::new().id(1), IdGen::new().id(2));
    member.done("node.pair", json!({ "id": studio, "name": "the edit suite", "public_key": pill_hub::keys::digest("studio-key") }));
    member.done("node.pair", json!({ "id": laptop, "name": "the laptop", "public_key": pill_hub::keys::digest("laptop-key") }));
    let film = member.created("project.create", json!({ "name": "Film" }));
    member.done("project.set_target", json!({ "project": film, "target": format!("node:{laptop}") }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": film, "title": "Cut the trailer" }))).unwrap();
    let address = format!("ws://{}", hub.node_address());
    let (mut on_studio, _) = StandIn::welcomed(&address, studio.as_str(), "studio-key").await;
    let (mut on_laptop, _) = StandIn::welcomed(&address, laptop.as_str(), "laptop-key").await;
    said_connected(&hub, &studio).await;
    said_connected(&hub, &laptop).await;
    let files = hub.way.files().expect("the hub reads files on nodes").clone();
    let piece = |order: &pill_proto::wire::ReadFile| NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 2, text: Some("ok".into()), length: 2, ..FilePiece::default() });

    // The project's thread: to the machine its project runs on.
    let as_worker = Actor::Thread { thread: worker.clone() };
    let (answer, ()) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.read_from_node", json!({ "path": "/srv/a.txt" })), async {
        let order = on_laptop.until("the read", read_of).await;
        on_laptop.send(&piece(&order)).await;
    });
    assert_eq!(answer.unwrap()["node"], laptop.as_str());

    // The member's own, with no machine of the hub's: which, it asks.
    let as_member = Actor::Member { member: owner.clone() };
    let why = files.agent_read(&hub.record, Some(&hub.way), &as_member, "files.read_from_node", json!({ "path": "/srv/a.txt" })).await.unwrap_err();
    assert!(why.contains("more than one machine"), "{why}");

    // The hub's own machine's, once there is one.
    hub.record.hub("local-node", pill_proto::Command::HubLocalNode(pill_proto::command::HubLocalNode { node: studio.clone() })).await.unwrap();
    let (answer, ()) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_member, "files.read_from_node", json!({ "path": "/srv/a.txt" })), async {
        let order = on_studio.until("the read", read_of).await;
        on_studio.send(&piece(&order)).await;
    });
    assert_eq!(answer.unwrap()["node"], studio.as_str());
}
