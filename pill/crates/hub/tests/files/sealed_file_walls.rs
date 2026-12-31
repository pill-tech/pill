//! Sealed compartments' walls on files (`itm_01M9WR8QWEKNWAYCGWR1QKHRPP`):
//!
//! - N1-A: a thread reads any path on the owner's machines, but a thread's
//!   own folder in a node's state (`threads/<thread>`,
//!   `sandbox-packs/<thread>`) it does not see is refused at the hub, before
//!   any machine is asked, in the very words of one that was never there;
//!   the node is told which threads' folders it may reach
//!   (`allowed_threads`), and what a node from before answers is held to
//!   the walls again. The member's own read is held to nothing.
//! - N1-B: `node: "hub"` gives a thread only the kept files it may use, by
//!   their own folders: never the uploads folder, its index or lists, a
//!   two-letter folder, a file carried only across a wall, a contact's, nor
//!   a name another file of the same content was kept under for someone
//!   else; one not there is refused in the same words.
//! - N2: a kept file carried only into a sealed compartment's project is
//!   refused alike by `wiki.asset_upload`, `thread.send_attached` (a send to
//!   a thread across the wall tells nothing of where a file was carried),
//!   `ask.answer`, `ask.answer_many` and `sidebar_page.dataset_put` (an
//!   `attachment`), as one the hub does not keep, to a thread of work
//!   outside it and to the owner's assistant, by `channel.send` too; several ids are refused by the first named; one it
//!   may use is taken, and the member uses either.
//! - M8: `attachment.picture` and `attachment.file` read by a thread
//!   itself: a thread of work in a project only what was made or carried
//!   there; the owner's assistant and a thread outside projects never one
//!   carried only behind a wall; the member, naming the thread, the
//!   owner's still.
//! - Q5 (`itm_01MAA2DVNHYWDWHDH6TJWAR047`): a kept file is noted with the
//!   thread it was made in (a picture `render.image` drew, an ask's or a
//!   reply's media, a file read to send), and no thread that does not see
//!   that thread's work reads it by its id, whatever it was or was not
//!   carried into: a projectless helper's drawing behind a wall, an
//!   owner-tier conversation's media there, a note that is no thread's;
//!   one made in open work, or carried out by the member, still is.
//! - `itm_01MAM2AT8RFZFZZZHM20NTTYJ9`: a kept file (`pill-att://`) or a
//!   wiki's picture (`pill-wiki-asset://`) an ask names is held to the same
//!   walls as the ask is raised or updated, and one across a wall refused in
//!   the very words of one never kept; a sealed wiki's picture kept with its
//!   own thread's ask stays behind the wall. What an ask's words name is
//!   never what it shows: naming a file there first buys nothing; and one
//!   brought by its bare id is held as any other.
//!
//! Run with `cargo test -p pill-hub --test files sealed_file_walls::`.

use crate::common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::wire::{FileKind, FilePiece, FolderEntry, FolderPage, HubFrame, NodeFrame};
use pill_proto::*;
use serde_json::{json, Value};

const SENDBLUE: &str = "dev.pill.sendblue";
const T0: i64 = 1_900_000_000_000;
/// A thread's id the record has never held.
const UNKNOWN: &str = "thr_01JD0000000000000000000002";
const MACHINE: &str = "the edit suite";

struct World {
    _scratch: Scratch,
    data: PathBuf,
    hub: Hub,
    owner: MemberId,
    member: Client,
    open: String,
    client_a: String,
    worker: ThreadId,
    elsewhere: ThreadId,
    sealed: ThreadId,
    assistant: ThreadId,
    node: StandIn,
}

async fn apply(hub: &Hub, id: &str, actor: Actor, command: Command) -> Applied {
    hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
}

/// The owner's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
async fn owners_assistant(hub: &Hub, owner: &MemberId) -> ThreadId {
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
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    apply(hub, "line", Actor::Member { member: owner.clone() }, Command::ChannelAdd(line)).await;
    hub.record.read(|store| Ok(store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread"))).await.unwrap()
}

/// An open project with two threads of work, a sealed compartment's
/// project with one, the owner's assistant (who does not see behind the
/// wall), and a machine that answers as a node from before the walls.
async fn world(name: &str) -> World {
    world_saying(name, &["durable_steer"]).await
}

/// [`world`], its machine saying `features` in its hello.
async fn world_saying(name: &str, features: &[&str]) -> World {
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
    let key = "the-key-this-node-was-given";
    member.done("node.pair", json!({ "id": node_id, "name": MACHINE, "public_key": pill_hub::keys::digest(key) }));
    let open = member.created("project.create", json!({ "name": "Open" }));
    let client_a = member.created("project.create", json!({ "name": "Client A" }));
    let wall = member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    member.done("project.set_compartment", json!({ "project": client_a, "compartment": wall }));
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": open, "title": "Open work" }))).unwrap();
    let elsewhere = ThreadId::parse(&member.created("thread.create", json!({ "project": open, "title": "More open work" }))).unwrap();
    let sealed = ThreadId::parse(&member.created("thread.create", json!({ "project": client_a, "title": "Client A work" }))).unwrap();
    let assistant = owners_assistant(&hub, &owner).await;
    let node = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id.as_str(), key, None, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    // Not merely until its line takes frames: an agent's search asked
    // before what it said it does is noted is refused as of a machine from
    // before agent reads, and the machine is never sent it.
    said_connected(&hub, &node_id).await;
    World { _scratch: scratch, data, hub, owner, member, open, client_a, worker, elsewhere, sealed, assistant, node }
}

fn thread(of: &ThreadId) -> Actor {
    Actor::Thread { thread: of.clone() }
}

fn listing_of(frame: &HubFrame) -> Option<pill_proto::wire::ListFolder> {
    if let HubFrame::ListFolder(order) = frame { Some(order.clone()) } else { None }
}

fn read_of(frame: &HubFrame) -> Option<pill_proto::wire::ReadFile> {
    if let HubFrame::ReadFile(order) = frame { Some(order.clone()) } else { None }
}

/// That no order to list or read reached the machine since.
async fn nothing_asked(node: &mut StandIn, what: &str) {
    let asked = tokio::time::timeout(Duration::from_millis(400), node.until("no order", |frame| (listing_of(frame).is_some() || read_of(frame).is_some()).then_some(()))).await;
    assert!(asked.is_err(), "{what}: the machine is never asked");
}

/// Bytes kept as a member's upload is, carried into each of `projects`
/// as a message there carries it: what the hub keeps of it.
fn kept(data: &Path, bytes: &[u8], name: &str, projects: &[&str]) -> AttachmentMeta {
    let stores = pill_hub::attachments::Stores::under(data);
    let kept = pill_hub::attachments::keep_upload(&stores, bytes, Some(name), Some("text/plain"), T0).unwrap();
    for project in projects {
        pill_hub::attachments::carry(&stores.uploads, &kept.id, &project.parse().unwrap());
    }
    kept
}

/// A View the member publishes on `project`'s sidebar: its id.
fn view_on(member: &mut Client, project: &str) -> String {
    let html = "<main class=\"u-page\"><h2>Tasks</h2><div id=\"rows\"></div></main><script>pill.ready();</script>";
    let said = member.done("sidebar_page.upsert", json!({ "project": project, "slug": "tasks", "title": "Tasks", "html": html })).to_string();
    said.split("spg_").nth(1).map(|rest| format!("spg_{}", &rest[..26])).unwrap_or_else(|| panic!("no View in {said}"))
}

fn resolved(path: &str) -> String {
    std::fs::canonicalize(path).unwrap().to_string_lossy().into_owned()
}

/// N1-A: a sealed thread's own folder, anything inside it (a key folder
/// too), its packs, in any case and by any spelling of the path, is
/// refused to a thread of work outside the wall and to the owner's
/// assistant, read or listed, by `files.read_from_node`,
/// `files.list_on_node` and a path read to send or make a wiki's picture
/// of (`thread_file`), in the very words of a thread never there; no
/// machine is asked.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sealed_threads_folder_on_a_machine_is_refused_as_one_never_there() {
    let mut w = world("sealed-file-walls-refused").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    let sealed = w.sealed.to_string();
    let spellings = |of: &str| {
        vec![
            format!("~/.pill/node/threads/{of}"),
            format!("~/.pill/node/threads/{of}/secret.txt"),
            format!("/Users/ana/.pill/node/threads/{of}/.ssh/id_ed25519"),
            format!("/home/ana/.pill/node/sandbox-packs/{of}/pack.tar"),
            format!("file:///System/Volumes/Data/Users/ana/.pill/node/threads/{}/notes.md", of.to_lowercase()),
            format!("/srv/pill-data/THREADS/{of}/out.log"),
            format!("C:\\Users\\ana\\.pill\\node\\threads\\{of}\\notes.md"),
        ]
    };
    // Words said of a thread's folder, its id (in any case) put aside.
    let unnamed = |said: &str, id: &str| said.to_lowercase().replace(&id.to_lowercase(), "<thr>");
    for who in [&w.worker, &w.assistant] {
        let actor = thread(who);
        for (sealed_path, unknown_path) in spellings(&sealed).into_iter().zip(spellings(UNKNOWN)) {
            for name in ["files.read_from_node", "files.list_on_node", "files.grep"] {
                let read = |path: &str| {
                    let args = if name == "files.grep" { json!({ "node": MACHINE, "path": path, "query": "key" }) } else { json!({ "node": MACHINE, "path": path }) };
                    files.agent_read(&w.hub.record, Some(&w.hub.way), &actor, name, args)
                };
                let refused = read(&sealed_path).await.expect_err(&sealed_path);
                let never = read(&unknown_path).await.expect_err(&unknown_path);
                assert_eq!(refused, format!("{sealed_path}: No such file or directory"), "{who} {name}");
                assert_eq!(unnamed(&refused, &sealed), unnamed(&never, UNKNOWN), "{who} {name}: as one never there");
            }
            // A path read to send it, or to make a wiki's picture of it.
            let refused = files.thread_file(&w.hub.record, who, &sealed_path, false, 1 << 20).await.expect_err(&sealed_path);
            let never = files.thread_file(&w.hub.record, who, &unknown_path, false, 1 << 20).await.expect_err(&unknown_path);
            assert!(matches!(refused, pill_hub::files::FileError::Machine(_)), "{refused:?}");
            assert!(refused.to_string().ends_with(": No such file or directory"), "{refused}");
            assert_eq!(unnamed(&refused.to_string(), &sealed), unnamed(&never.to_string(), UNKNOWN), "{who}");
        }
    }
    nothing_asked(&mut w.node, "a sealed thread's folder").await;

    // The same through a thread's own tools, as its harness calls them.
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    for of in [sealed.as_str(), UNKNOWN] {
        let path = format!("~/.pill/node/threads/{of}/secret.png");
        let said = worker.ask(json!({ "do": "read", "name": "files.read_from_node", "args": { "node": MACHINE, "path": path } }));
        assert_eq!(said["error"], format!("{path}: No such file or directory"), "{said}");
        let made = worker.cmd("wiki.asset_upload", json!({ "path": path })).expect_err("a sealed picture");
        assert!(made.to_string().contains(&format!("{path}: No such file or directory")), "{made}");
    }
    nothing_asked(&mut w.node, "through its tools").await;
}

/// N1-A: what a thread may reach is named to the machine
/// (`allowed_threads`): the folders it names once seen, with its own; a
/// listing of a `threads` folder, every thread it sees; any other path,
/// its own alone. The member's read is held to nothing. What a node from
/// before answers is held to the walls again: a sealed thread's folder
/// left out of a listing, and a listing that resolved into one refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_machine_is_told_the_threads_a_read_may_reach_and_its_answer_is_held_again() {
    let mut w = world("sealed-file-walls-allowed").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    let (worker, elsewhere, sealed, assistant) = (w.worker.to_string(), w.elsewhere.to_string(), w.sealed.to_string(), w.assistant.to_string());
    let (worker_id, assistant_id, owner) = (w.worker.clone(), w.assistant.clone(), w.owner.clone());
    let (hub, node) = (&w.hub, &mut w.node);

    // A read: the order the machine is given, and the answer.
    macro_rules! read {
        ($who:expr, $path:expr) => {{
            let actor = $who;
            let path: String = $path;
            let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &actor, "files.read_from_node", json!({ "node": MACHINE, "path": path })), async {
                let order = node.until("the read", read_of).await;
                node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 5, text: Some("Wide.".into()), length: 5, ..FilePiece::default() })).await;
                order
            });
            (answer, order)
        }};
    }
    let (answer, order) = read!(thread(&worker_id), format!("~/.pill/node/threads/{elsewhere}/notes.md"));
    assert_eq!(answer.unwrap()["piece"]["text"], "Wide.");
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    assert_eq!(order.allowed_threads, Some(vec![elsewhere.clone(), worker.clone()]), "the folder it named, and its own");
    let (answer, order) = read!(thread(&assistant_id), format!("/Users/ana/.pill/node/threads/{worker}/notes.md"));
    assert!(answer.is_ok());
    assert_eq!(order.allowed_threads, Some(vec![worker.clone(), assistant.clone()]));
    let (answer, order) = read!(thread(&worker_id), "/etc/hosts".to_owned());
    assert!(answer.is_ok());
    assert_eq!(order.allowed_threads, Some(vec![worker.clone()]), "any other path: its own folder alone");
    let (answer, order) = read!(Actor::Member { member: owner.clone() }, format!("~/.pill/node/threads/{sealed}/secret.txt"));
    assert!(answer.is_ok(), "the member reads behind any wall");
    assert_eq!(order.allowed_threads, None, "the member's read is held to nothing");

    let as_worker = thread(&worker_id);
    // A listing of the `threads` folder: every thread it sees, and never
    // a sealed one, whatever a node from before answers.
    let entry = |name: &str, kind: FileKind| FolderEntry { name: name.into(), kind, size: 0, modified: Some(1), hidden: false };
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.list_on_node", json!({ "node": MACHINE, "path": "~/.pill/node/threads/" })), async {
        let order = node.until("the listing", listing_of).await;
        let mut entries = vec![entry(&worker, FileKind::Folder), entry(&elsewhere, FileKind::Folder), entry(&sealed, FileKind::Folder), entry(UNKNOWN, FileKind::Folder), entry("notes.txt", FileKind::File)];
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        let after = Some(sealed.clone());
        node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/Users/ana/.pill/node/threads".into(), entries, after, ..FolderPage::default() })).await;
        order
    });
    let allowed = order.allowed_threads.expect("threads named to the machine");
    assert!(allowed.contains(&worker) && allowed.contains(&elsewhere) && !allowed.contains(&sealed), "{allowed:?}");
    let answer = answer.unwrap();
    let mut names: Vec<String> = answer["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect();
    names.sort();
    let mut seen = vec![worker.clone(), elsewhere.clone(), "notes.txt".to_owned()];
    seen.sort();
    assert_eq!(names, seen, "{answer}");
    assert_ne!(answer["page"]["after"], json!(sealed), "never a sealed thread as where the next page starts: {answer}");

    // A link a node from before followed into a sealed thread's folder.
    let (answer, _) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.list_on_node", json!({ "node": MACHINE, "path": "/tmp/link" })), async {
        let order = node.until("the listing", listing_of).await;
        node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: format!("/Users/ana/.pill/node/threads/{sealed}"), entries: vec![entry("secret.txt", FileKind::File)], ..FolderPage::default() })).await;
    });
    assert_eq!(answer.unwrap_err(), "/tmp/link: No such file or directory");
}

/// N1-B: `node: "hub"` gives a thread only the kept files it may use, by
/// their own folders, and refuses everything else among them in the same
/// words, whether there or not: the uploads folder, its index and lists,
/// a two-letter folder, a file carried only across a wall, a contact's,
/// and a name the same content was kept under for a project it does not
/// see. A preview of a file it may use is read too. The member reads all.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_hubs_kept_files_are_read_by_a_thread_only_where_it_may_use_them() {
    let mut w = world("sealed-file-walls-kept").await;
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let uploads = resolved(&stores.uploads.to_string_lossy());
    let open_file = kept(&w.data, b"Open notes.", "open.txt", &[&w.open]);
    let sealed_file = kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]);
    let theirs = pill_hub::attachments::keep_bytes(&stores, b"Dana's own.", Some("dana.txt"), &pill_hub::attachments::Sender::Contact("con_dana".into()), T0, pill_hub::attachments::UPLOAD_MOST).unwrap();
    // One content kept under two names, one each side of the wall.
    let same_open = kept(&w.data, b"The same bytes.", "open-name.txt", &[&w.open]);
    let same_sealed = kept(&w.data, b"The same bytes.", "sealed-name.txt", &[&w.client_a]);
    assert_eq!(same_open.sha256, same_sealed.sha256);
    // A preview of the open file, kept where its own content is.
    let preview_source = kept(&w.data, b"A preview of the notes.", "preview.txt", &[]);
    let mut with_preview = open_file.clone();
    with_preview.derivatives.push(Derivative { purpose: "preview".into(), mime: "text/plain".into(), sha256: preview_source.sha256.clone(), path: preview_source.path.clone(), size: preview_source.size });
    pill_hub::attachments::remember(&stores.uploads, &with_preview).unwrap();
    // The preview's bytes are listed under the original's id alone.
    for end in ["json", "owner", "upload"] {
        let _ = std::fs::remove_file(stores.uploads.join(".index").join(format!("{}.{end}", preview_source.id)));
    }
    let _ = std::fs::remove_file(stores.uploads.join(".refs").join(&preview_source.sha256).join(preview_source.id.as_str()));
    for internal in [".staging", ".incoming"] {
        std::fs::create_dir_all(stores.uploads.join(internal)).unwrap();
    }

    let ask = |who: Actor, name: &'static str, path: String| {
        let files = files.clone();
        let hub = &w.hub;
        async move { files.agent_read(&hub.record, Some(&hub.way), &who, name, json!({ "node": "hub", "path": path })).await }
    };
    let missing = |path: &str| format!("{path}: there is no such file among the hub's kept files");
    let folder_of = |path: &str| Path::new(&resolved(path)).parent().unwrap().to_string_lossy().into_owned();
    let shard = Path::new(&folder_of(&open_file.path)).parent().unwrap().to_string_lossy().into_owned();

    for (who, works) in [(thread(&w.worker), true), (thread(&w.assistant), false)] {
        // Its own: read, and its folder listed.
        let read = ask(who.clone(), "files.read_from_node", resolved(&open_file.path)).await.unwrap();
        assert_eq!(read["piece"]["text"], "Open notes.", "{who:?}");
        let listed = ask(who.clone(), "files.list_on_node", folder_of(&open_file.path)).await.unwrap();
        assert_eq!(listed["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].clone()).collect::<Vec<_>>(), vec![json!("open.txt")], "{who:?}");
        // Its preview, by its own folder too.
        let preview = ask(who.clone(), "files.read_from_node", resolved(&preview_source.path)).await.unwrap();
        assert_eq!(preview["piece"]["text"], "A preview of the notes.", "{who:?}");
        assert!(ask(who.clone(), "files.list_on_node", folder_of(&preview_source.path)).await.is_ok(), "{who:?}");
        // One content, two names: the one it may use alone.
        let listed = ask(who.clone(), "files.list_on_node", folder_of(&same_open.path)).await.unwrap();
        assert_eq!(listed["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].clone()).collect::<Vec<_>>(), vec![json!("open-name.txt")], "{who:?}: {listed}");
        assert!(ask(who.clone(), "files.read_from_node", resolved(&same_open.path)).await.is_ok());

        // Refused, in the same words, whether there or not.
        let mut refused_reads = vec![resolved(&sealed_file.path), resolved(&same_sealed.path), format!("{uploads}/.index/{}.json", open_file.id), format!("{}/gone.txt", folder_of(&open_file.path))];
        let mut refused_lists = vec![uploads.clone(), format!("{uploads}/.index"), format!("{uploads}/.refs"), format!("{uploads}/.staging"), format!("{uploads}/.incoming"), shard.clone(), folder_of(&sealed_file.path), format!("{uploads}/.refs/{}", open_file.sha256)];
        // A contact's file: never a thread of work's (the owner's
        // assistant uses any file of the owner's line, as a message would).
        if works {
            refused_reads.push(resolved(&theirs.path));
            refused_lists.push(folder_of(&theirs.path));
        }
        for path in refused_reads {
            assert_eq!(ask(who.clone(), "files.read_from_node", path.clone()).await.unwrap_err(), missing(&path), "{who:?} {path}");
        }
        for path in refused_lists {
            assert_eq!(ask(who.clone(), "files.list_on_node", path.clone()).await.unwrap_err(), missing(&path), "{who:?} {path}");
        }
    }

    // The member reads every one.
    let member = Actor::Member { member: w.owner.clone() };
    assert_eq!(ask(member.clone(), "files.read_from_node", resolved(&sealed_file.path)).await.unwrap()["piece"]["text"], "Client A's plan.");
    let both = ask(member.clone(), "files.list_on_node", folder_of(&same_open.path)).await.unwrap();
    assert_eq!(both["page"]["entries"].as_array().unwrap().len(), 2, "{both}");
    assert!(ask(member, "files.list_on_node", uploads.clone()).await.is_ok());
    nothing_asked(&mut w.node, "the hub's own kept files").await;
}

/// N2: a kept file carried only into a sealed compartment's project is
/// refused alike to a thread of work outside the wall and to the owner's
/// assistant, as one the hub does not keep, whatever it is used for: a
/// wiki's picture, a View's dataset, a message (one to a thread behind the
/// wall too), an answer; one carried into the open project is used. The
/// member uses either.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_file_carried_only_behind_a_wall_is_used_by_no_one_outside_it() {
    let mut w = world("sealed-file-walls-carries").await;
    let secret_meta = kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]);
    let open_meta = kept(&w.data, b"Open notes.", "notes.txt", &[&w.open]);
    let (secret, open) = (secret_meta.id.to_string(), open_meta.id.to_string());
    let unknown = format!("att_{}", "0".repeat(26));
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    let refused = |client: &mut Client, name: &str, args: Value, id: &str| -> String { client.cmd(name, args).expect_err(name).to_string().replace(id, "<att>") };

    // A wiki's picture: the worker's own project's wiki, the open
    // project's for the assistant.
    for (client, wiki) in [(&mut worker, json!({})), (&mut assistant, json!({ "project": w.open }))] {
        let with = |id: &str| {
            let mut args = wiki.clone();
            args["attachment"] = json!(id);
            args
        };
        assert_eq!(refused(client, "wiki.asset_upload", with(&secret), &secret), refused(client, "wiki.asset_upload", with(&unknown), &unknown), "a wiki's picture");
    }

    // A View's dataset, on the open project's View: both are JSON the View
    // would take, so the wall alone refuses the sealed one.
    let view = view_on(&mut w.member, &w.open);
    let sealed_rows = kept(&w.data, br#"{ "rows": ["Client A"] }"#, "plan.json", &[&w.client_a]).id.to_string();
    let open_rows = kept(&w.data, br#"{ "rows": ["Open"] }"#, "notes.json", &[&w.open]).id.to_string();
    for (client, name) in [(&mut worker, "workers"), (&mut assistant, "assistants")] {
        let fill = |id: &str| json!({ "page": view, "name": name, "attachment": id });
        let sealed_said = refused(client, "sidebar_page.dataset_put", fill(&sealed_rows), &sealed_rows);
        assert_eq!(sealed_said, refused(client, "sidebar_page.dataset_put", fill(&unknown), &unknown), "a View's dataset, {name}");
        assert!(sealed_said.contains("no file is kept under that id for you to use"), "{sealed_said}");
        client.done("sidebar_page.dataset_put", fill(&open_rows));
        let filled = w.member.ask(json!({ "do": "read", "name": "sidebar_page.dataset_get", "args": { "page": view, "name": name } })).to_string();
        assert!(filled.contains(r#"{"rows":["Open"]}"#), "{filled}");
    }

    // A message, to a thread of the open project; and the assistant's to
    // the thread behind the wall, which it does not see: the same words.
    for (works, to) in [(true, &w.elsewhere), (false, &w.elsewhere), (false, &w.sealed)] {
        let client = if works { &mut worker } else { &mut assistant };
        let send = |id: &str| json!({ "thread": to, "text": "The plan", "attachments": [id] });
        let sealed_said = refused(client, "thread.send_attached", send(&secret), &secret);
        assert_eq!(sealed_said, refused(client, "thread.send_attached", send(&unknown), &unknown), "a message to {to}");
        assert!(sealed_said.contains("no file `<att>` is kept on the hub"), "{sealed_said}");
    }

    // An answer: to an ask of the open project, and several at once.
    let raise = |member: &mut Client, on: &ThreadId| -> String {
        let asked = member.done("ask.raise", json!({ "thread": on, "title": "The plan", "brief": { "context": "The plan is needed as a file." }, "parts": [{ "id": "plan", "kind": "file", "question": "Upload the plan" }] }));
        asked["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("{asked}")).to_owned()
    };
    let asked = raise(&mut w.member, &w.elsewhere);
    for client in [&mut worker, &mut assistant] {
        let answer = |id: &str| json!({ "ask": asked, "part": "plan", "value": { "kind": "files", "files": [id] } });
        assert_eq!(refused(client, "ask.answer", answer(&secret), &secret), refused(client, "ask.answer", answer(&unknown), &unknown), "an answer's file");
        let noted = |id: &str| json!({ "ask": asked, "part": "plan", "value": { "kind": "files", "files": [open] }, "note_files": [id] });
        assert_eq!(refused(client, "ask.answer", noted(&secret), &secret), refused(client, "ask.answer", noted(&unknown), &unknown), "a note's file");
        let dismissed = |id: &str| json!({ "ask": asked, "note_files": [open, id] });
        assert_eq!(refused(client, "ask.withdraw", dismissed(&secret), &secret), refused(client, "ask.withdraw", dismissed(&unknown), &unknown), "a dismissal's file");
    }
    let many = |id: &str| json!({ "answers": [{ "ask": asked, "part": "plan", "value": { "kind": "files", "files": [id] } }] });
    assert_eq!(refused(&mut assistant, "ask.answer_many", many(&secret), &secret), refused(&mut assistant, "ask.answer_many", many(&unknown), &unknown), "answers at once");

    // A channel's send by a thread of work: refused as a file not kept.
    let channel_send = |client: &mut Client, id: &str| -> String {
        let said = client.cmd("channel.send", json!({ "channel": "imessage", "to": "member", "messages": ["The plan"], "attachments": [id] }));
        let said = match said {
            Ok(value) | Err(value) => value.to_string(),
        };
        said.replace(id, "<att>")
    };
    let sealed_said = channel_send(&mut worker, &secret);
    assert_eq!(sealed_said, channel_send(&mut worker, &unknown), "a channel's send");
    assert!(sealed_said.contains("<att> is not a file this hub keeps"), "{sealed_said}");

    // Two ids, the first behind the wall and the second gone, are refused
    // as two gone: by the first named (P2-1).
    let gone = format!("att_{}", "1".repeat(26));
    let pair = |first: &str, second: &str| json!({ "thread": w.elsewhere, "text": "Both", "attachments": [first, second] });
    let said = |client: &mut Client, first: &str, second: &str| client.cmd("thread.send_attached", pair(first, second)).expect_err("two ids").to_string().replace(first, "<first>").replace(second, "<second>");
    assert_eq!(said(&mut worker, &secret, &gone), said(&mut worker, &unknown, &gone), "the first named is refused, whatever the second");
    let asked_twice = raise(&mut w.member, &w.elsewhere);
    let answered = |client: &mut Client, first: &str, second: &str| {
        client.cmd("ask.answer", json!({ "ask": asked_twice, "part": "plan", "value": { "kind": "files", "files": [first, second] } })).expect_err("two ids").to_string().replace(first, "<first>").replace(second, "<second>")
    };
    assert_eq!(answered(&mut worker, &secret, &gone), answered(&mut worker, &unknown, &gone), "an answer's two ids");

    // One it may use is taken: the worker's own project's file, by a
    // message and by an answer; the member uses the sealed one too.
    let sent = worker.cmd("thread.send_attached", json!({ "thread": w.elsewhere, "text": "The notes", "attachments": [open] }));
    assert!(sent.is_ok(), "one carried into its own project: {sent:?}");
    // The record lets only the member or the Hive it was raised to answer
    // an ask: what matters here is that the file wall lets this one by.
    let answered_ok = worker.cmd("ask.answer", json!({ "ask": asked_twice, "part": "plan", "value": { "kind": "files", "files": [open] } }));
    let said = match &answered_ok {
        Ok(_) => String::new(),
        Err(why) => why.to_string(),
    };
    assert!(!said.contains("is kept on the hub"), "the file it may use is not what is refused: {said}");

    // And through `node: "hub"`: the worker reads the file carried into its
    // own project, not the sealed one; the member reads either.
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let read = |who: Actor, meta: &AttachmentMeta| {
        let (files, hub, path) = (files.clone(), &w.hub, resolved(&meta.path));
        async move { files.agent_read(&hub.record, Some(&hub.way), &who, "files.read_from_node", json!({ "node": "hub", "path": path })).await }
    };
    assert_eq!(read(thread(&w.worker), &open_meta).await.unwrap()["piece"]["text"], "Open notes.");
    assert!(read(thread(&w.worker), &secret_meta).await.is_err());
    let member = Actor::Member { member: w.owner.clone() };
    assert_eq!(read(member.clone(), &secret_meta).await.unwrap()["piece"]["text"], "Client A's plan.");
    assert_eq!(read(member, &open_meta).await.unwrap()["piece"]["text"], "Open notes.");
    // Last, as it carries the sealed file into the open project: the member
    // sends it and answers with it.
    w.member.done("thread.send_attached", json!({ "thread": w.elsewhere, "text": "The plan", "attachments": [secret] }));
    w.member.done("ask.answer", json!({ "ask": asked, "part": "plan", "value": { "kind": "files", "files": [secret] } }));
    nothing_asked(&mut w.node, "kept files").await;
}

/// N3.1: a helper working in its starter's `<W>/tree` reads there: a path
/// it names that is not absolute is in the tree, both for a file it sends
/// or makes a picture of (`thread_file`) and for the member's own read of
/// its file (`Files::read`); the machine is told the tree and the
/// starter's folder may be reached (`allowed_threads`), and a machine from
/// before is named the tree alone, never the starter's whole folder
/// (`<W>/notes.xlsx` beside the tree is not among what it may read).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_reads_in_its_starters_tree_and_no_further() {
    let mut w = world("sealed-file-walls-tree").await;
    let starter: ThreadId = IdGen::new().id(T0 + 20);
    let tree = format!("~/.pill/node/threads/{starter}/tree");
    w.member.created("thread.create", json!({ "id": starter, "project": w.open, "title": "Fix the forecast", "folder": tree }));
    let helper = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.open, "title": "Check the totals", "origin": { "kind": "thread", "thread": starter }, "folder": tree }))).unwrap();
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let (hub, node) = (&w.hub, &mut w.node);
    let (read, order) = tokio::join!(files.thread_file(&hub.record, &helper, "q3.xlsx", false, 1 << 20), answer_q3(&mut *node));
    assert_eq!(read.unwrap().1, b"Q3");
    assert_eq!(order.path, format!("{tree}/q3.xlsx"));
    let allowed = order.allowed_threads.expect("an agent's read is walled");
    assert!(allowed.contains(&starter.to_string()) && allowed.contains(&helper.to_string()), "{allowed:?}");
    let wanted = pill_proto::client::Wanted::File { node: None, place: None, project: None, path: "q3.xlsx".into(), offset: 0, length: None, thread: Some(helper.clone()) };
    let (read, order) = tokio::join!(files.read(&hub.record, wanted), answer_q3(&mut *node));
    assert!(read.is_ok(), "the member's read of the helper's file");
    assert_eq!(order.path, format!("{tree}/q3.xlsx"));
    assert!(order.within.contains(&tree), "the tree it works in: {:?}", order.within);
    assert!(!order.within.iter().any(|folder| *folder == format!("~/.pill/node/threads/{starter}")), "never its starter's whole folder: {:?}", order.within);
    assert!(!pill_proto::path_within(&format!("~/.pill/node/threads/{starter}/notes.xlsx"), &order.within), "{:?}", order.within);
}

/// The machine's answer to the next read: a file holding `Q3`.
async fn answer_q3(node: &mut StandIn) -> pill_proto::wire::ReadFile {
    let order = node.until("the read", read_of).await;
    node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 2, text: Some("Q3".into()), length: 2, ..FilePiece::default() })).await;
    order
}

/// Minor #7: a thread of work that straddles a sealed wall (a helper in the
/// open project of a thread behind it) sees no project's work, its own
/// included: a file carried into its own project is refused it, as one the
/// hub does not keep, where a thread of that project wholly on the open
/// side is given it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_straddling_a_wall_relays_no_file_of_its_own_project() {
    let mut w = world("sealed-file-walls-straddler").await;
    let open = kept(&w.data, b"Open notes.", "notes.txt", &[&w.open]).id.to_string();
    let unknown = format!("att_{}", "0".repeat(26));
    let straddler = ThreadId::parse(&{
        let mut member = Client::connect(&w.hub.config.socket, json!({ "kind": "member", "member": w.owner.to_string(), "key": w.hub.keys.local_key() }));
        member.created("thread.create", json!({ "project": w.open, "title": "Spring launch, from Client A", "parent": { "thread": w.sealed, "as": "helper" } }))
    })
    .unwrap();
    let straddles = {
        let id = straddler.clone();
        w.hub.record.read(move |store| store.straddles(&store.find::<Thread>(id.as_str())?.unwrap())).await.unwrap()
    };
    assert!(straddles, "the premise: it straddles the wall");
    let mut across = connect_thread(&w.hub, &straddler, T0);
    let send = |client: &mut Client, id: &str| client.cmd("thread.send_attached", json!({ "thread": w.elsewhere, "text": "The notes", "attachments": [id] }));
    let refused = send(&mut across, &open).expect_err("a straddler relays nothing").to_string().replace(&open, "<att>");
    let never = send(&mut across, &unknown).expect_err("not kept").to_string().replace(&unknown, "<att>");
    assert_eq!(refused, never, "refused as a file not kept");
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    assert!(send(&mut worker, &open).is_ok(), "a thread wholly on the open side is given it");

    // A file of the owner's carried nowhere: refused it too, by id and by
    // its path on the hub, in the words of one not there.
    let loose = kept(&w.data, b"Loose notes.", "loose.txt", &[]);
    let loose_id = loose.id.to_string();
    let refused = send(&mut across, &loose_id).expect_err("a straddler uses no kept file").to_string().replace(&loose_id, "<att>");
    assert_eq!(refused, never, "a loose file, by id");
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let path = resolved(&loose.path);
    let by_path = files.agent_read(&w.hub.record, Some(&w.hub.way), &thread(&straddler), "files.read_from_node", json!({ "node": "hub", "path": path })).await.expect_err("by its path");
    assert_eq!(by_path, format!("{path}: there is no such file among the hub's kept files"));

    // A View's dataset: it sees no View of its own project's either, so it
    // hears of the View alone, as one not there, in the same words whatever
    // file it names; the thread wholly on the open side fills it.
    let view = view_on(&mut w.member, &w.open);
    let [rows, sealed_rows] = [&w.open, &w.client_a].map(|project| kept(&w.data, br#"{ "rows": [1] }"#, "rows.json", &[project]).id.to_string());
    let fill = |client: &mut Client, page: &str, id: &str| client.cmd("sidebar_page.dataset_put", json!({ "page": page, "name": "rows", "attachment": id }));
    let mut hears = |page: &str, id: &str| fill(&mut across, page, id).expect_err("a straddler fills no View").to_string().replace(id, "<att>").replace(page, "<view>");
    let never = hears(&view, &unknown);
    for id in [&rows, &sealed_rows, &loose_id] {
        assert_eq!(hears(&view, id), never, "a View's dataset from {id}");
    }
    assert_eq!(hears("spg_01JD0000000000000000000002", &rows), never, "as a View never there");
    assert!(never.contains("not_found") && !never.contains("no file is kept"), "{never}");
    assert!(fill(&mut worker, &view, &rows).is_ok(), "a thread wholly on the open side fills it");
}

fn search_of(frame: &HubFrame) -> Option<pill_proto::wire::SearchFiles> {
    if let HubFrame::SearchFiles(order) = frame { Some(order.clone()) } else { None }
}

/// RF-1: an agent's search (`files.grep`) and deep listing are held to the
/// walls as its reads are: the machine is told the threads it may reach,
/// and whatever it answers of a sealed thread's folder or of Pill's own
/// data is left out here again. A machine from before agent reads is never
/// sent a search: it would search with no walls.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_search_and_deep_listing_are_held_to_the_walls() {
    let mut w = world_saying("sealed-file-walls-grep", &["durable_steer", pill_proto::wire::FILES_AGENT_READS_FEATURE]).await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    // The premise: the hub knows the machine takes agent reads, or the
    // search is refused at once and never sent it.
    assert!(files.takes_agent_reads(&w.node.node), "the machine is taken to answer agent reads");
    let (worker, elsewhere, sealed) = (w.worker.to_string(), w.elsewhere.to_string(), w.sealed.to_string());
    let as_worker = thread(&w.worker);
    let (hub, node) = (&w.hub, &mut w.node);

    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.grep", json!({ "node": MACHINE, "path": "~/.pill/node/threads", "query": "plan" })), async {
        let order = node.until("the search", search_of).await;
        let hit = |path: String| pill_proto::wire::FileMatch { path, line: Some(1), text: Some("the plan".into()), ..Default::default() };
        let matches = vec![hit(format!("{worker}/notes.md")), hit(format!("{sealed}/plan.md")), hit(format!("{elsewhere}/a.md"))];
        let end = pill_proto::wire::SearchEnd { via: "walk".into(), matches: 3, folder: Some("/Users/ana/.pill/node/threads".into()), ..Default::default() };
        node.send(&NodeFrame::SearchFound(pill_proto::wire::SearchFound { id: order.id.clone(), matches, end: Some(end) })).await;
        order
    });
    assert!(order.unrestricted && order.within.is_empty(), "{order:?}");
    let allowed = order.allowed_threads.expect("threads named to the machine");
    assert!(allowed.contains(&worker) && allowed.contains(&elsewhere) && !allowed.contains(&sealed), "{allowed:?}");
    let answer = answer.unwrap();
    let paths: Vec<&str> = answer["matches"].as_array().unwrap().iter().map(|m| m["path"].as_str().unwrap()).collect();
    assert_eq!(paths.len(), 2, "{answer}");
    assert!(!answer.to_string().contains(&sealed), "never a sealed thread's: {answer}");

    // Any other folder: its own thread's alone named; Pill's own data
    // answered by a machine is left out.
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.grep", json!({ "node": MACHINE, "path": "/Users/ana", "query": "x" })), async {
        let order = node.until("the search", search_of).await;
        let hit = |path: &str| pill_proto::wire::FileMatch { path: path.into(), ..Default::default() };
        let end = pill_proto::wire::SearchEnd { via: "walk".into(), folder: Some("/Users/ana".into()), ..Default::default() };
        node.send(&NodeFrame::SearchFound(pill_proto::wire::SearchFound { id: order.id.clone(), matches: vec![hit("src/x.rs"), hit(".pill/node/node.sqlite3"), hit(".pill/hub/keys.db")], end: Some(end) })).await;
        order
    });
    assert_eq!(order.allowed_threads, Some(vec![worker.clone()]));
    assert_eq!(answer.unwrap()["matches"].as_array().unwrap().len(), 1);

    // A deep listing: the same.
    let entry = |name: String| FolderEntry { name, kind: FileKind::File, size: 0, modified: Some(1), hidden: false };
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.list_on_node", json!({ "node": MACHINE, "path": "~/.pill/node/threads", "depth": 3 })), async {
        let order = node.until("the listing", listing_of).await;
        let entries = vec![entry(format!("{elsewhere}/a.md")), entry(format!("{sealed}/plan.md")), entry(format!("{worker}/notes.md"))];
        node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/Users/ana/.pill/node/threads".into(), entries, ..FolderPage::default() })).await;
        order
    });
    assert_eq!(order.depth, Some(3));
    let answer = answer.unwrap();
    assert_eq!(answer["page"]["entries"].as_array().unwrap().len(), 2, "{answer}");
    assert!(!answer.to_string().contains(&sealed), "{answer}");

    // A sealed thread's folder named outright: refused, no machine asked.
    let refused = files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.grep", json!({ "node": MACHINE, "path": format!("~/.pill/node/threads/{sealed}"), "query": "plan" })).await.unwrap_err();
    assert!(refused.ends_with("No such file or directory"), "{refused}");
    let asked = tokio::time::timeout(Duration::from_millis(400), node.until("no search", |frame| search_of(frame).map(|_| ()))).await;
    assert!(asked.is_err(), "the machine is never asked");
}

/// RF-1: a machine from before agent reads is never sent a search or a deep
/// listing, whoever asks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_from_before_agent_reads_is_never_sent_a_search() {
    let mut w = world("sealed-file-walls-grep-older").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    for who in [thread(&w.worker), Actor::Member { member: w.owner.clone() }] {
        let refused = files.agent_read(&w.hub.record, Some(&w.hub.way), &who, "files.grep", json!({ "node": MACHINE, "path": "/srv", "query": "plan" })).await.unwrap_err();
        assert!(refused.contains("update pill.dev"), "{refused}");
        let refused = files.agent_read(&w.hub.record, Some(&w.hub.way), &who, "files.list_on_node", json!({ "node": MACHINE, "path": "/srv", "depth": 2 })).await.unwrap_err();
        assert!(refused.contains("update pill.dev"), "{refused}");
    }
    nothing_asked(&mut w.node, "an older machine").await;
    let asked = tokio::time::timeout(Duration::from_millis(400), w.node.until("no search", |frame| search_of(frame).map(|_| ()))).await;
    assert!(asked.is_err());
}

/// Walls depth-1: a listing one level deep a machine answers for a thread
/// is held to Pill's own data by its shape too, as a deep one is: `.pill`
/// in the home folder is left out and `after` is never it (the last name
/// kept instead; none kept, the listing said to be cut short). The
/// member's own listing shows it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_one_level_listing_of_home_leaves_pills_own_data_out() {
    let mut w = world("sealed-file-walls-depth1").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    let as_worker = thread(&w.worker);
    let owner = Actor::Member { member: w.owner.clone() };
    let (hub, node) = (&w.hub, &mut w.node);
    let entry = |name: &str, kind: FileKind| FolderEntry { name: name.into(), kind, size: 0, modified: Some(1), hidden: name.starts_with('.') };
    let names = |answer: &Value| answer["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    macro_rules! list {
        ($who:expr, $entries:expr, $after:expr) => {{
            let who: &Actor = $who;
            let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), who, "files.list_on_node", json!({ "node": MACHINE, "path": "~" })), async {
                let order = node.until("the listing", listing_of).await;
                let after: Option<&str> = $after;
                node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: "/Users/ana".into(), entries: $entries, after: after.map(str::to_owned), ..FolderPage::default() })).await;
                order
            });
            (answer.unwrap_or_else(|why| panic!("the listing: {why}")), order)
        }};
    }
    let home = || vec![entry(".pill", FileKind::Folder), entry(".profile", FileKind::File), entry("code", FileKind::Folder)];
    let (answer, order) = list!(&as_worker, home(), None);
    assert_eq!(order.depth.unwrap_or(1), 1, "{order:?}");
    assert_eq!(names(&answer), [".profile", "code"], "{answer}");
    let (answer, _) = list!(&owner, home(), None);
    assert_eq!(names(&answer), [".pill", ".profile", "code"], "the member's own: {answer}");

    // A page that ends on `.pill`: the next starts after the last kept.
    let page = || vec![entry(".cache", FileKind::Folder), entry(".pill", FileKind::Folder)];
    let (answer, _) = list!(&as_worker, page(), Some(".pill"));
    assert_eq!(names(&answer), [".cache"], "{answer}");
    assert_eq!(answer["page"]["after"], json!(".cache"), "{answer}");
    let (answer, _) = list!(&owner, page(), Some(".pill"));
    assert_eq!(answer["page"]["after"], json!(".pill"), "the member's own: {answer}");
    // A page of `.pill` alone: nothing named, and never as `after`.
    let (answer, _) = list!(&as_worker, vec![entry(".pill", FileKind::Folder)], Some(".pill"));
    assert_eq!(names(&answer), Vec::<String>::new(), "{answer}");
    assert!(!answer.to_string().contains(".pill"), "{answer}");
    assert_eq!(answer["page"]["truncated"], json!(true), "{answer}");

    // R3: a project worktree's own `.pill` folder is the user's, listed for
    // a thread; the home's, named by its path, is not.
    macro_rules! list_at {
        ($who:expr, $asked:expr, $resolved:expr) => {{
            let who: &Actor = $who;
            let (answer, _) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), who, "files.list_on_node", json!({ "node": MACHINE, "path": $asked })), async {
                let order = node.until("the listing", listing_of).await;
                node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: $resolved.into(), entries: home(), ..FolderPage::default() })).await;
            });
            answer.unwrap_or_else(|why| panic!("the listing of {}: {why}", $asked))
        }};
    }
    let answer = list_at!(&as_worker, "/Users/ana/work/repo", "/Users/ana/work/repo");
    assert_eq!(names(&answer), [".pill", ".profile", "code"], "a worktree's own .pill: {answer}");
    let answer = list_at!(&as_worker, "/Users/ana", "/Users/ana");
    assert_eq!(names(&answer), [".profile", "code"], "{answer}");
    let answer = list_at!(&as_worker, "~", "/Users/ana");
    assert_eq!(names(&answer), [".profile", "code"], "{answer}");
}

/// Walls depth-1: anything in a home folder's `.pill` (a log beside the
/// node's state, which a node from before the walls would read) is refused
/// to a thread before any machine is asked, in the words of a file never
/// there, whatever home the path names; the member's read goes to the
/// machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_in_a_homes_pill_folder_is_refused_before_any_machine_is_asked() {
    let mut w = world("sealed-file-walls-pill-log").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    for who in [&w.worker, &w.assistant] {
        for path in ["/Users/ana/.pill/node.log", "~/.pill/node.log", "/home/ana/.pill/config.toml", "C:\\Users\\ana\\.pill\\node.log"] {
            for name in ["files.read_from_node", "files.list_on_node", "files.grep"] {
                let args = if name == "files.grep" { json!({ "node": MACHINE, "path": path, "query": "key" }) } else { json!({ "node": MACHINE, "path": path }) };
                let refused = files.agent_read(&w.hub.record, Some(&w.hub.way), &thread(who), name, args).await.expect_err(path);
                assert_eq!(refused, format!("{path}: No such file or directory"), "{who} {name}");
            }
        }
    }
    nothing_asked(&mut w.node, "a file in the home folder's .pill").await;

    let owner = Actor::Member { member: w.owner.clone() };
    let (hub, node) = (&w.hub, &mut w.node);
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &owner, "files.read_from_node", json!({ "node": MACHINE, "path": "/Users/ana/.pill/node.log" })), async {
        let order = node.until("the read", read_of).await;
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 4, text: Some("log.".into()), length: 4, ..FilePiece::default() })).await;
        order
    });
    assert_eq!(answer.unwrap()["piece"]["text"], "log.", "the member reads it");
    assert_eq!(order.allowed_threads, None, "the member's read is held to nothing");
}

/// P1-1: the hub's own local node keeps its threads' own folders in the
/// hub's data (`<hub data>/local-node/data/{threads,sandbox-packs}`): a
/// thread reads and lists its own there, the machine told which threads'
/// folders it may reach, as on any node; a sealed thread's folder there,
/// the local node's key and its record are refused before any machine is
/// asked, in the words of a file never there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_local_nodes_threads_in_the_hubs_data_go_on_to_the_threads_walls() {
    let mut w = world("sealed-file-walls-local-node").await;
    let files = w.hub.way.files().expect("the hub reads files on nodes").clone();
    let (worker, sealed) = (w.worker.to_string(), w.sealed.to_string());
    let data = w.data.display().to_string();
    let threads = format!("{data}/local-node/data/threads");
    let as_worker = thread(&w.worker);

    // Refused by their shape, with no machine asked.
    for path in [format!("{threads}/{sealed}/notes.md"), format!("{data}/local-node/key"), format!("{data}/local-node/data/node.sqlite3"), format!("{data}/local-node/data"), format!("{data}/uploads/local-node/data/threads/{worker}/notes.md")] {
        for name in ["files.read_from_node", "files.list_on_node"] {
            let refused = files.agent_read(&w.hub.record, Some(&w.hub.way), &as_worker, name, json!({ "node": MACHINE, "path": path })).await.expect_err(&path);
            assert_eq!(refused, format!("{path}: No such file or directory"), "{name}");
        }
    }
    nothing_asked(&mut w.node, "the hub's data but the local node's threads").await;

    let (hub, node) = (&w.hub, &mut w.node);
    // Its own folder's file: the machine asked, told it may reach it.
    let path = format!("{threads}/{worker}/notes.md");
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.read_from_node", json!({ "node": MACHINE, "path": path })), async {
        let order = node.until("the read", read_of).await;
        node.send(&NodeFrame::FilePiece(FilePiece { id: order.id.clone(), path: order.path.clone(), size: 6, text: Some("Notes.".into()), length: 6, ..FilePiece::default() })).await;
        order
    });
    assert_eq!(answer.unwrap_or_else(|why| panic!("{path}: {why}"))["piece"]["text"], "Notes.");
    assert_eq!(order.allowed_threads, Some(vec![worker.clone()]), "{order:?}");

    // The `threads` folder: listed, every thread it sees, never a sealed one.
    let entry = |name: &str| FolderEntry { name: name.into(), kind: FileKind::Folder, size: 0, modified: Some(1), hidden: false };
    let (answer, order) = tokio::join!(files.agent_read(&hub.record, Some(&hub.way), &as_worker, "files.list_on_node", json!({ "node": MACHINE, "path": threads })), async {
        let order = node.until("the listing", listing_of).await;
        let mut entries = vec![entry(&worker), entry(&sealed)];
        entries.sort_by(|a, b| a.name.cmp(&b.name));
        node.send(&NodeFrame::FolderPage(FolderPage { id: order.id.clone(), path: threads.clone(), entries, ..FolderPage::default() })).await;
        order
    });
    let allowed = order.allowed_threads.expect("threads named to the machine");
    assert!(allowed.contains(&worker) && !allowed.contains(&sealed), "{allowed:?}");
    let answer = answer.unwrap_or_else(|why| panic!("{threads}: {why}"));
    let names: Vec<&str> = answer["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(names, [worker.as_str()], "{answer}");
}

/// Bytes kept as the owner's (a member's upload), carried into each of
/// `projects`: a picture this time, as its type is said by its bytes.
fn kept_picture(data: &Path, png: &[u8], name: &str, projects: &[&str]) -> AttachmentMeta {
    let stores = pill_hub::attachments::Stores::under(data);
    let kept = pill_hub::attachments::keep_upload(&stores, png, Some(name), Some("image/png"), T0).unwrap();
    for project in projects {
        pill_hub::attachments::carry(&stores.uploads, &kept.id, &project.parse().unwrap());
    }
    kept
}

/// M8 (#42331 P2-A, P2-B): `attachment.picture` and `attachment.file` read
/// by a thread itself, by its id. A thread of work in a project reads only
/// the owner's files made or carried there: never one carried to no
/// project, nor one carried only into another; one carried there and a
/// picture it drew are served. The owner's assistant and a thread outside
/// every project read the owner's, but never one carried only behind a
/// sealed wall they do not see. Each refusal is in the very words of an id
/// never kept. The member, naming the thread, still sees the owner's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_a_kept_file_by_its_id_only_where_it_may_use_it() {
    let mut w = world("sealed-file-walls-thread-reads").await;
    let other = w.member.created("project.create", json!({ "name": "Other" }));
    // A thread outside every project, kept as the record keeps one: this
    // workspace connects no harness, and the member's way in asks one of a
    // thread no project gives one to.
    let create: ThreadCreate = serde_json::from_value(json!({ "title": "Outside every project" })).unwrap();
    let made = apply(&w.hub, "outside-thread", Actor::Member { member: w.owner.clone() }, Command::ThreadCreate(create)).await;
    let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    let home: ThreadId = row.id.parse().unwrap();
    let png = pill_hub::visual_render::draw(&serde_json::from_value(json!({ "kind": "brief", "title": "Plan", "sections": [{ "heading": "Next", "bullets": ["Ship it"] }] })).unwrap()).unwrap().png;
    let uncarried = kept_picture(&w.data, &png, "passport.png", &[]).id.to_string();
    let others = kept_picture(&w.data, &png, "other.png", &[&other]).id.to_string();
    let opens = kept_picture(&w.data, &png, "open.png", &[&w.open]).id.to_string();
    let sealed = kept_picture(&w.data, &png, "client-a.png", &[&w.client_a]).id.to_string();
    let unknown = format!("att_{}", "0".repeat(26));

    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    let mut outside = connect_thread(&w.hub, &home, T0);
    // What a thread's own read of a kept file says: served (its type), or
    // the refusal with the id taken out.
    let read = |client: &mut Client, name: &str, id: &str| -> Result<Value, String> {
        let said = client.ask(json!({ "do": "read", "name": name, "args": { "attachment": id } }));
        if said["ok"] == true {
            Ok(said["result"].clone())
        } else {
            Err(said.to_string().replace(id, "<att>"))
        }
    };
    let refused_as_unknown = |client: &mut Client, who: &str, id: &str, why: &str| {
        for name in ["attachment.picture", "attachment.file"] {
            let refused = read(client, name, id).expect_err(&format!("{who} {name}: {why}"));
            assert_eq!(refused, read(client, name, &unknown).expect_err("never kept"), "{who} {name}: {why}, refused as one never kept");
        }
    };
    let served = |client: &mut Client, who: &str, id: &str, why: &str| {
        let picture = read(client, "attachment.picture", id).unwrap_or_else(|no| panic!("{who} picture: {why}: {no}"));
        assert_eq!(picture["media_type"], "image/png", "{who}: {why}");
        let file = read(client, "attachment.file", id).unwrap_or_else(|no| panic!("{who} file: {why}: {no}"));
        assert_eq!(file["size"], png.len(), "{who}: {why}");
    };

    // A thread of work in the open project.
    refused_as_unknown(&mut worker, "the worker", &uncarried, "the owner's, carried to no project");
    refused_as_unknown(&mut worker, "the worker", &others, "carried only into another project");
    refused_as_unknown(&mut worker, "the worker", &sealed, "carried only behind the wall");
    served(&mut worker, "the worker", &opens, "carried into its own project");
    let drawn = worker.ask(json!({ "do": "read", "name": "render.image", "args": { "kind": "table", "title": "Stock", "columns": [{ "label": "Item" }], "rows": [["Lamp"]] } }));
    assert_eq!(drawn["ok"], true, "{drawn}");
    let drawn = drawn["result"]["attachment_id"].as_str().expect("the drawn picture's id").to_owned();
    assert_eq!(read(&mut worker, "attachment.picture", &drawn).expect("its own drawing")["media_type"], "image/png");
    let mut elsewhere = connect_thread(&w.hub, &w.elsewhere, T0);
    assert!(read(&mut elsewhere, "attachment.picture", &drawn).is_ok(), "drawn in the open project: its other threads' too");

    // The owner's assistant and a thread outside every project: the
    // owner's own and the open project's, never one only behind the wall.
    for (client, who) in [(&mut assistant, "the owner's assistant"), (&mut outside, "a thread outside every project")] {
        served(client, who, &uncarried, "the owner's own");
        served(client, who, &opens, "carried into an open project");
        refused_as_unknown(client, who, &sealed, "carried only behind a wall it does not see");
    }

    // The member, naming the worker's thread, sees the owner's still.
    for id in [&uncarried, &others] {
        let shown = w.member.get("read", json!({ "name": "attachment.picture", "args": { "attachment": id, "thread": w.worker } }));
        assert_eq!(shown["media_type"], "image/png", "the member's own view");
    }
}

/// Q5 (`itm_01MAA2DVNHYWDWHDH6TJWAR047`): a kept file made behind a sealed
/// wall by a thread no carry follows is read by its id by no thread
/// outside the wall. A helper outside projects under the sealed thread
/// draws a picture (`render.image`, carried nowhere); an owner-tier
/// conversation's ask media is kept there as the owner's (carried
/// nowhere): the owner's assistant and a thread outside every project are
/// refused either, by `attachment.picture` and `attachment.file`, in the
/// very words of an id never kept, as they are one whose note names no
/// thread (fail closed). The member, naming any
/// thread, sees the owner's still; one made in open work is read as
/// before, and one the member carried out into the open project is read
/// by its threads as he sent it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_file_made_behind_a_wall_is_read_by_its_id_by_no_one_outside_it() {
    let mut w = world("sealed-file-walls-made-in").await;
    let member = Actor::Member { member: w.owner.clone() };
    let create = |title: &str, parent: Option<&ThreadId>| -> ThreadCreate {
        let mut args = json!({ "title": title });
        if let Some(parent) = parent {
            args["parent"] = json!({ "thread": parent, "as": "helper" });
        }
        serde_json::from_value(args).unwrap()
    };
    let thread_made = |applied: Applied| -> ThreadId {
        let Output::Created { row } = applied.output else { panic!("{:?}", applied.output) };
        row.id.parse().unwrap()
    };
    // A helper outside projects, under the sealed thread: behind its wall.
    let helper = thread_made(apply(&w.hub, "sealed-helper", member.clone(), Command::ThreadCreate(create("Crop Client A's shots", Some(&w.sealed)))).await);
    let home = thread_made(apply(&w.hub, "outside-thread", member.clone(), Command::ThreadCreate(create("Outside every project", None))).await);
    let unknown = format!("att_{}", "0".repeat(26));

    let mut helping = connect_thread(&w.hub, &helper, T0);
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    let mut outside = connect_thread(&w.hub, &home, T0);
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let read = |client: &mut Client, name: &str, id: &str| -> Result<Value, String> {
        let said = client.ask(json!({ "do": "read", "name": name, "args": { "attachment": id } }));
        if said["ok"] == true {
            Ok(said["result"].clone())
        } else {
            Err(said.to_string().replace(id, "<att>"))
        }
    };
    let refused_as_unknown = |client: &mut Client, who: &str, id: &str, why: &str| {
        for name in ["attachment.picture", "attachment.file"] {
            let refused = read(client, name, id).expect_err(&format!("{who} {name}: {why}"));
            assert_eq!(refused, read(client, name, &unknown).expect_err("never kept"), "{who} {name}: {why}, refused as one never kept");
        }
    };
    let served = |client: &mut Client, who: &str, id: &str, why: &str| {
        let picture = read(client, "attachment.picture", id).unwrap_or_else(|no| panic!("{who} picture: {why}: {no}"));
        assert_eq!(picture["media_type"], "image/png", "{who}: {why}");
        let file = read(client, "attachment.file", id).unwrap_or_else(|no| panic!("{who} file: {why}: {no}"));
        assert!(file["size"].as_u64().is_some_and(|size| size > 0), "{who}: {why}: {file}");
    };

    // The helper behind the wall draws: carried nowhere, noted as its own.
    let drawn = helping.ask(json!({ "do": "read", "name": "render.image", "args": { "kind": "table", "title": "Client A", "columns": [{ "label": "Item" }], "rows": [["Plan"]] } }));
    assert_eq!(drawn["ok"], true, "{drawn}");
    let drawn = drawn["result"]["attachment_id"].as_str().expect("the drawn picture's id").to_owned();
    let drawn_id = AttachmentId::parse(&drawn).unwrap();
    let stores = pill_hub::attachments::Stores::under(&w.data);
    assert!(pill_hub::attachments::carried_projects(&stores.uploads, &drawn_id).is_empty(), "a helper outside projects carries its drawing nowhere");
    assert_eq!(pill_hub::attachments::made_in(&stores.uploads, &drawn_id).as_deref(), Some(helper.as_str()), "noted as made in the helper");
    // A thread with a side behind the wall reads no kept file by its id at
    // all (the tool is refused it outright), its own drawing included.
    let own = read(&mut helping, "attachment.picture", &drawn).expect_err("a thread behind a wall reads no kept file by its id");
    assert!(own.contains("sealed compartment"), "{own}");

    // An owner-tier conversation's ask media behind the wall: the owner's,
    // carried nowhere, noted as made in the sealed thread. And one made in
    // the open project's work, for the open side to read as before.
    let png = pill_hub::visual_render::draw(&serde_json::from_value(json!({ "kind": "brief", "title": "Plan", "sections": [{ "heading": "Next", "bullets": ["Ship it"] }] })).unwrap()).unwrap().png;
    let keep = |made_in: &ThreadId, name: &str| -> String {
        let kept = pill_hub::attachments::keep_ask_bytes(&stores, &png, Some(name), Some("image/png"), &pill_hub::attachments::Sender::Owner, Some(made_in), T0, pill_hub::attachments::UPLOAD_MOST).unwrap();
        kept.id.to_string()
    };
    let sealed_media = keep(&w.sealed, "client-a-evidence.png");
    let open_media = keep(&w.worker, "open-evidence.png");
    // A note that names no thread: refused alike (fail closed).
    let garbled = keep(&w.worker, "garbled.png");
    std::fs::write(stores.uploads.join(".index").join(format!("{garbled}.made_in")), b"not a thread").unwrap();

    for (client, who) in [(&mut assistant, "the owner's assistant"), (&mut outside, "a thread outside every project")] {
        refused_as_unknown(client, who, &drawn, "drawn by a helper behind the wall, carried nowhere");
        refused_as_unknown(client, who, &sealed_media, "an owner-tier conversation's media behind the wall, carried nowhere");
        refused_as_unknown(client, who, &garbled, "a note that names no thread");
        served(client, who, &open_media, "made in open work");
    }

    // The member, naming any thread, sees the owner's still.
    for id in [&drawn, &sealed_media] {
        for on in [&w.assistant, &w.worker] {
            let shown = w.member.get("read", json!({ "name": "attachment.picture", "args": { "attachment": id, "thread": on } }));
            assert_eq!(shown["media_type"], "image/png", "the member's own view");
        }
    }

    // Carried out by the member into the open project: its threads read it
    // as he sent it.
    refused_as_unknown(&mut worker, "the worker", &sealed_media, "not carried into its project");
    w.member.done("thread.send_attached", json!({ "thread": w.elsewhere, "text": "The evidence", "attachments": [sealed_media] }));
    served(&mut worker, "the worker", &sealed_media, "carried into its own project by the member");
    nothing_asked(&mut w.node, "kept files").await;
}

// ------------------------------------------------- Q5 step 4: origin notes

/// A picture the hub drew, as bytes to keep.
fn a_png() -> Vec<u8> {
    pill_hub::visual_render::draw(&serde_json::from_value(json!({ "kind": "brief", "title": "Plan", "sections": [{ "heading": "Next", "bullets": ["Ship it"] }] })).unwrap()).unwrap().png
}

/// A file kept as an ask's media is, the owner's, carried nowhere, noted
/// as made in `made_in` (none: kept before origin notes were).
fn kept_in(data: &Path, name: &str, made_in: Option<&ThreadId>) -> AttachmentMeta {
    let stores = pill_hub::attachments::Stores::under(data);
    pill_hub::attachments::keep_ask_bytes(&stores, &a_png(), Some(name), Some("image/png"), &pill_hub::attachments::Sender::Owner, made_in, T0, pill_hub::attachments::UPLOAD_MOST).unwrap()
}

/// The thread made as the member makes it, with no harness: `parent` a
/// helper's.
async fn made_thread(w: &World, key: &str, title: &str, project: Option<&str>, parent: Option<&ThreadId>) -> ThreadId {
    let mut args = json!({ "title": title });
    if let Some(project) = project {
        args["project"] = json!(project);
    }
    if let Some(parent) = parent {
        args["parent"] = json!({ "thread": parent, "as": "helper" });
    }
    let made = apply(&w.hub, key, Actor::Member { member: w.owner.clone() }, Command::ThreadCreate(serde_json::from_value(args).unwrap())).await;
    let Output::Created { row } = made.output else { panic!("{:?}", made.output) };
    row.id.parse().unwrap()
}

/// What a thread's own read of a kept file by id says: served, or the
/// refusal with the id taken out.
fn read_as(client: &mut Client, name: &str, id: &str) -> Result<Value, String> {
    let said = client.ask(json!({ "do": "read", "name": name, "args": { "attachment": id } }));
    if said["ok"] == true {
        Ok(said["result"].clone())
    } else {
        Err(said.to_string().replace(id, "<att>"))
    }
}

/// An id the hub never kept.
fn never_kept() -> String {
    format!("att_{}", "0".repeat(26))
}

/// That `client` is refused `id` by `attachment.picture` and
/// `attachment.file` in the very words of an id never kept.
fn refused_by_id(client: &mut Client, who: &str, id: &str, why: &str) {
    for name in ["attachment.picture", "attachment.file"] {
        let refused = read_as(client, name, id).expect_err(&format!("{who} {name}: {why}"));
        assert_eq!(refused, read_as(client, name, &never_kept()).expect_err("never kept"), "{who} {name}: {why}, refused as one never kept");
    }
}

/// That `client` is served `id` by `attachment.picture` and
/// `attachment.file`.
fn served_by_id(client: &mut Client, who: &str, id: &str, why: &str) {
    let picture = read_as(client, "attachment.picture", id).unwrap_or_else(|no| panic!("{who} picture: {why}: {no}"));
    assert_eq!(picture["media_type"], "image/png", "{who}: {why}");
    let file = read_as(client, "attachment.file", id).unwrap_or_else(|no| panic!("{who} file: {why}: {no}"));
    assert!(file["size"].as_u64().is_some_and(|size| size > 0), "{who}: {why}: {file}");
}

/// That the thread `who` relays nothing of `meta` (`thread.send_attached`
/// to `to`, `channel.send` by id, `files.read_from_node` on the hub by its
/// path), each refused as an id never kept is, and that nothing it tried
/// carried it anywhere.
async fn relays_nothing(w: &World, client: &mut Client, who: &ThreadId, to: &ThreadId, meta: &AttachmentMeta, why: &str) {
    let id = meta.id.to_string();
    let unknown = never_kept();
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let carried_before = pill_hub::attachments::carried_projects(&stores.uploads, &meta.id);
    let send = |client: &mut Client, id: &str| client.cmd("thread.send_attached", json!({ "thread": to, "text": "The file", "attachments": [id] })).expect_err("refused").to_string().replace(id, "<att>");
    assert_eq!(send(client, &id), send(client, &unknown), "{why}: a message's file");
    let channel_send = |client: &mut Client, id: &str| -> String {
        let said = client.cmd("channel.send", json!({ "channel": "imessage", "to": "member", "messages": ["The file"], "attachments": [id] }));
        match said {
            Ok(value) | Err(value) => value.to_string().replace(id, "<att>"),
        }
    };
    assert_eq!(channel_send(client, &id), channel_send(client, &unknown), "{why}: a channel's send by id");
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let read = files.agent_read(&w.hub.record, Some(&w.hub.way), &thread(who), "files.read_from_node", json!({ "node": "hub", "path": resolved(&meta.path) })).await;
    assert!(read.is_err(), "{why}: read by its path on the hub: {read:?}");
    assert_eq!(pill_hub::attachments::carried_projects(&stores.uploads, &meta.id), carried_before, "{why}: carried nowhere new");
}

/// Q5 P2-2: a thread of work that straddles a sealed wall keeps what it
/// draws in no project: noted as made in it, never carried into its own
/// open project as it is kept, so that project's threads (who read only
/// what was carried there) and the owner's assistant (who does not see
/// the straddler's work) are refused it by id, and relay none of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_straddlers_drawing_is_noted_and_never_carried_into_its_open_project() {
    let w = world("sealed-file-walls-straddler-keeps").await;
    let straddler = made_thread(&w, "straddler", "Spring launch, from Client A", Some(&w.open), Some(&w.sealed)).await;
    let straddles = {
        let id = straddler.clone();
        w.hub.record.read(move |store| store.straddles(&store.find::<Thread>(id.as_str())?.unwrap())).await.unwrap()
    };
    assert!(straddles, "the premise: it straddles the wall");
    let mut across = connect_thread(&w.hub, &straddler, T0);
    let drawn = across.ask(json!({ "do": "read", "name": "render.image", "args": { "kind": "table", "title": "Client A", "columns": [{ "label": "Item" }], "rows": [["Plan"]] } }));
    assert_eq!(drawn["ok"], true, "{drawn}");
    let drawn = drawn["result"]["attachment_id"].as_str().expect("the drawn picture's id").to_owned();
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let drawn_id = AttachmentId::parse(&drawn).unwrap();
    assert!(pill_hub::attachments::carried_projects(&stores.uploads, &drawn_id).is_empty(), "never carried into its open project as it is kept");
    assert_eq!(pill_hub::attachments::made_in(&stores.uploads, &drawn_id).as_deref(), Some(straddler.as_str()), "noted as made in the straddler");

    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    refused_by_id(&mut worker, "the open project's thread", &drawn, "a straddler's drawing, not carried there");
    refused_by_id(&mut assistant, "the owner's assistant", &drawn, "a straddler's drawing, made across the wall");
    let meta = pill_hub::attachments::recall(&stores.uploads, &drawn_id).expect("kept");
    relays_nothing(&w, &mut worker, &w.worker, &w.elsewhere, &meta, "the open project's thread").await;
    relays_nothing(&w, &mut assistant, &w.assistant, &w.elsewhere, &meta, "the owner's assistant").await;
}

/// Q5 P2-1, P2-3, P2-5, D1, D2: what an origin note holds, past
/// `attachment.*`.
///
/// - A channel's file is kept noted as made in no thread until the record
///   says where it landed: refused to every thread by id meanwhile. Landed
///   in a conversation behind the wall: the owner's assistant and open
///   projectless work are refused it by id and relay none of it (a
///   message's file, a channel's send by id, a read by its path), carried
///   nowhere. Landed in open work: served.
/// - A removed thread's origin stays behind the wall it stood behind.
/// - A note or a list of carries that cannot be read is refused like an id
///   never kept; a file with no note at all (kept before notes were) is
///   held by its carries alone, as before.
/// - D1: a carry settles the origin (a sealed-made file the member carried
///   into the open project is used by its threads and by the assistant; an
///   open-made file he carried into the sealed project is used behind the
///   wall), where an uncarried one is not used across the wall either way.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn origin_notes_hold_every_relay_fail_closed_and_yield_to_carries() {
    let mut w = world("sealed-file-walls-origin-notes").await;
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let home = made_thread(&w, "home", "Outside every project", None, None).await;
    let helper = made_thread(&w, "sealed-helper", "Crop Client A's shots", None, Some(&w.sealed)).await;
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    let mut outside = connect_thread(&w.hub, &home, T0);

    // A channel's file: kept under the placeholder, then landed.
    let landed = |name: &str| -> AttachmentMeta {
        let meta = pill_hub::attachments::keep_upload(&stores, &a_png(), Some(name), Some("image/png"), T0).unwrap();
        pill_hub::attachments::note_origin_pending(&stores.uploads, &meta.id).unwrap();
        meta
    };
    let pending = landed("pending.png");
    assert_eq!(pill_hub::attachments::made_in(&stores.uploads, &pending.id).as_deref(), Some(""), "the placeholder names no thread");
    for (client, who) in [(&mut assistant, "the owner's assistant"), (&mut outside, "open projectless work")] {
        refused_by_id(client, who, &pending.id.to_string(), "a channel's file the record put nowhere yet");
    }
    let into_sealed = landed("client-a-photo.png");
    pill_hub::attachments::note_made_in(&stores.uploads, &into_sealed.id, &w.sealed).unwrap();
    for (client, who, me) in [(&mut assistant, "the owner's assistant", w.assistant.clone()), (&mut outside, "open projectless work", home.clone())] {
        refused_by_id(client, who, &into_sealed.id.to_string(), "landed in a conversation behind the wall");
        relays_nothing(&w, client, &me, &w.elsewhere, &into_sealed, who).await;
    }
    let into_open = landed("open-photo.png");
    pill_hub::attachments::note_made_in(&stores.uploads, &into_open.id, &w.worker).unwrap();
    served_by_id(&mut assistant, "the owner's assistant", &into_open.id.to_string(), "landed in open work");
    served_by_id(&mut outside, "open projectless work", &into_open.id.to_string(), "landed in open work");

    // Removed origin threads stay where they stood (D2: as they stand now).
    let gone_sealed = made_thread(&w, "gone-sealed", "Client A, done", Some(&w.client_a), None).await;
    let gone_open = made_thread(&w, "gone-open", "Open, done", Some(&w.open), None).await;
    let of_gone_sealed = kept_in(&w.data, "gone-sealed.png", Some(&gone_sealed)).id.to_string();
    let of_gone_open = kept_in(&w.data, "gone-open.png", Some(&gone_open)).id.to_string();
    for gone in [&gone_sealed, &gone_open] {
        w.member.done("thread.remove", json!({ "thread": gone }));
    }
    refused_by_id(&mut assistant, "the owner's assistant", &of_gone_sealed, "made in a removed thread behind the wall");
    served_by_id(&mut assistant, "the owner's assistant", &of_gone_open, "made in a removed open thread");

    // Unreadable: a directory where the note is, a plain file where the
    // list of carries is. Both refused like an id never kept.
    let unreadable_note = kept_in(&w.data, "unreadable-note.png", Some(&w.worker));
    let note = stores.uploads.join(".index").join(format!("{}.made_in", unreadable_note.id));
    std::fs::remove_file(&note).unwrap();
    std::fs::create_dir(&note).unwrap();
    assert_eq!(pill_hub::attachments::made_in(&stores.uploads, &unreadable_note.id).as_deref(), Some(""), "an unreadable note names no thread");
    refused_by_id(&mut assistant, "the owner's assistant", &unreadable_note.id.to_string(), "an origin note that cannot be read");
    let unreadable_carries = kept(&w.data, b"Open notes.", "unreadable-carries.txt", &[&w.open]);
    let carries = stores.uploads.join(".index").join(format!("{}.carried", unreadable_carries.id));
    std::fs::remove_dir_all(&carries).unwrap();
    std::fs::write(&carries, b"").unwrap();
    assert_eq!(pill_hub::attachments::carried_projects(&stores.uploads, &unreadable_carries.id), vec![String::new()], "an unreadable list of carries names no project");
    let said = |client: &mut Client, id: &str| client.cmd("thread.send_attached", json!({ "thread": w.elsewhere, "text": "Notes", "attachments": [id] })).expect_err("refused").to_string().replace(id, "<att>");
    let unknown = never_kept();
    assert_eq!(said(&mut assistant, &unreadable_carries.id.to_string()), said(&mut assistant, &unknown), "a list of carries that cannot be read");

    // Kept before origin notes were: no note, its carries alone hold it.
    let legacy = kept_in(&w.data, "legacy.png", None).id.to_string();
    served_by_id(&mut assistant, "the owner's assistant", &legacy, "kept before origin notes were, carried nowhere");

    // D1 (a): made behind the wall, carried out by the member into the
    // open project: its threads and the assistant use it.
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let sealed_made = kept_in(&w.data, "sealed-made.png", Some(&w.sealed)).id.to_string();
    refused_by_id(&mut assistant, "the owner's assistant", &sealed_made, "made behind the wall, carried nowhere");
    w.member.done("thread.send_attached", json!({ "thread": w.elsewhere, "text": "From Client A", "attachments": [sealed_made] }));
    served_by_id(&mut worker, "the open project's thread", &sealed_made, "carried into its project by the member");
    served_by_id(&mut assistant, "the owner's assistant", &sealed_made, "carried into a project it sees by the member");

    // D1 (b): made in open work, used behind the wall only once the
    // member carried it there: by a thread wholly behind it, sending it on
    // within the compartment.
    let mut behind = connect_thread(&w.hub, &helper, T0);
    let open_made = kept_in(&w.data, "open-made.png", Some(&w.worker)).id.to_string();
    let relay = |client: &mut Client, id: &str| client.cmd("thread.send_attached", json!({ "thread": w.sealed, "text": "For Client A", "attachments": [id] }));
    let refused = relay(&mut behind, &open_made).expect_err("made in open work, carried nowhere").to_string().replace(&open_made, "<att>");
    assert_eq!(refused, relay(&mut behind, &unknown).expect_err("never kept").to_string().replace(&unknown, "<att>"), "refused as one never kept");
    w.member.done("thread.send_attached", json!({ "thread": w.sealed, "text": "For Client A", "attachments": [open_made] }));
    relay(&mut behind, &open_made).expect("carried into its compartment by the member: used there");
    nothing_asked(&mut w.node, "kept files").await;
}

/// Q5 P2-4: files kept before origin notes were are noted at the hub's
/// next start, once: an ask's media as made in its thread, a reply's
/// pictures as made in the thread that replied (as the transcripts list
/// them), and from then on read by id by no thread outside the wall; one
/// carried somewhere is left to its carries. A start after the pass is
/// marked done writes no note again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_kept_before_origin_notes_are_noted_once_at_start() {
    let mut w = world("sealed-file-walls-backfill").await;
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let marker = stores.uploads.join(".index").join(".made-in-backfilled.v1");
    assert!(marker.is_file(), "a hub's first start marks the pass done");
    // Kept as they were before notes: none.
    let ask_media = kept_in(&w.data, "evidence.png", None);
    let carried = kept_in(&w.data, "carried.png", None);
    pill_hub::attachments::carry(&stores.uploads, &carried.id, &w.open.parse().unwrap());
    let reply_media = kept_in(&w.data, "reply.png", None);
    let raised = w.member.done(
        "ask.raise",
        json!({
            "thread": w.sealed,
            "title": "The evidence",
            "brief": { "context": "Two files to look at." },
            "blocks": [{ "kind": "media", "src": format!("pill-att://{}", ask_media.id) }, { "kind": "media", "src": format!("pill-att://{}", carried.id) }],
            "parts": [{ "id": "plan", "kind": "file", "question": "Upload the plan" }]
        }),
    );
    assert!(raised["output"]["ask"]["id"].is_string(), "{raised}");
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    served_by_id(&mut assistant, "the owner's assistant", &ask_media.id.to_string(), "kept before notes, carried nowhere");
    drop(assistant);
    std::fs::remove_file(&marker).unwrap();
    let World { _scratch, data, hub, owner, member, sealed, assistant: assistant_thread, node, .. } = w;
    drop((member, node));
    hub.stop().await;
    // The reply's picture, as the transcripts list it.
    let raw = rusqlite::Connection::open(data.join("transcripts.db")).unwrap();
    raw.execute("INSERT INTO thread_kept_att (thread, att_id, created_at) VALUES (?1, ?2, ?3)", rusqlite::params![sealed.as_str(), reply_media.id.as_str(), T0]).unwrap();
    drop(raw);

    let start = || async {
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        Hub::start(config, Arc::new(ManualClock::at(T0))).await.unwrap()
    };
    let hub = start().await;
    assert!(marker.is_file(), "the pass, marked done");
    let made_in = |id: &AttachmentId| pill_hub::attachments::made_in(&stores.uploads, id);
    assert_eq!(made_in(&ask_media.id).as_deref(), Some(sealed.as_str()), "an ask's media, noted as made in its thread");
    assert_eq!(made_in(&reply_media.id).as_deref(), Some(sealed.as_str()), "a reply's picture, noted as made in the thread that replied");
    assert_eq!(made_in(&carried.id), None, "one carried somewhere is left to its carries");
    let mut assistant = connect_thread(&hub, &assistant_thread, T0);
    refused_by_id(&mut assistant, "the owner's assistant", &ask_media.id.to_string(), "an ask's media behind the wall, noted at start");
    refused_by_id(&mut assistant, "the owner's assistant", &reply_media.id.to_string(), "a reply's picture behind the wall, noted at start");
    drop(assistant);
    hub.stop().await;

    // Marked done: a later start writes no note again.
    std::fs::remove_file(stores.uploads.join(".index").join(format!("{}.made_in", reply_media.id))).unwrap();
    let hub = start().await;
    assert_eq!(made_in(&reply_media.id), None, "a steady start skips the pass");
    let _ = owner;
    hub.stop().await;
}

/// A contact who wrote on the owner's line ([`owners_assistant`]),
/// approved as Trusted and run at a place of the hub's: their
/// conversation's thread.
async fn a_contacts_conversation(w: &World, name: &str, phone: &str) -> ThreadId {
    let me = Actor::Member { member: w.owner.clone() };
    let place = PlaceAdd {
        region: None,
        reach: None,
        kind: PlaceKind::Node,
        id: None,
        keeps_idle: None,
        updates: None,
        provider: String::new(),
        name: "Guests".into(),
        location: Where::Here,
        at_once: 4,
        when_full: WhenFull::Queue,
    };
    let place: PlaceId = match apply(&w.hub, "guests-place", me.clone(), Command::PlaceAdd(place)).await.output {
        Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
    apply(&w.hub, &format!("hi-{phone}"), Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, format!("hi it's {name}"), 1))).await;
    let asked = phone.to_owned();
    let request = w.hub.record.read(move |store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == asked).unwrap().id)).await.unwrap();
    let approve = ContactApprove {
        request,
        access: AccessChoice::preset(Tier::Trusted),
        runs_at: Some(RunsAt::Place(place)),
        name: Some(name.into()),
        contact: None,
        confirm_preapproval: false,
        preapproval: None,
        messages: Vec::new(),
        change_access: false,
    };
    apply(&w.hub, &format!("approve-{phone}"), me, Command::AssistantContactApprove(approve)).await;
    let who = name.to_owned();
    w.hub
        .record
        .read(move |store| {
            let contact = store.all::<Contact>()?.into_iter().find(|c| c.name == who).unwrap().id;
            Ok(store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).unwrap().id)
        })
        .await
        .unwrap()
}

/// Hill-Climb 18A Review 1 M1 (`offers_attachment_file`): an upload's
/// bare name (`att_*`, `attachments/...`) named to `node: "hub"` points at
/// `attachment_file` only for a caller that may call that tool: a thread
/// of open work, one outside every project, the owner's assistant and the
/// member, read or listed, at the read itself and through the tools' way.
/// A thread with a side behind a sealed wall (its helper too) is never
/// told of it, in the same words otherwise, whatever is kept; a contact's
/// conversation and a thread the record does not hold read no file at
/// all, refused before the path is looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uploads_bare_name_points_at_attachment_file_only_for_a_caller_that_may_call_it() {
    let mut w = world("sealed-file-walls-attachment-file-hint").await;
    let files = w.hub.way.files().expect("the hub reads files").clone();
    let open_file = kept(&w.data, b"Open notes.", "open.txt", &[&w.open]);
    let sealed_file = kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]);
    let outside = made_thread(&w, "outside-thread", "Outside every project", None, None).await;
    let sealed_helper = made_thread(&w, "sealed-helper", "Client A's helper", None, Some(&w.sealed)).await;
    let contact = a_contacts_conversation(&w, "Maya", "+15550111").await;
    let unknown: ThreadId = UNKNOWN.parse().unwrap();

    let ask = |who: Actor, name: &'static str, path: String| {
        let files = files.clone();
        let hub = &w.hub;
        async move { files.agent_read(&hub.record, Some(&hub.way), &who, name, json!({ "node": "hub", "path": path })).await }
    };
    // Kept or not, open or behind the wall, by any spelling of its name.
    let never = format!("att_{}", "0".repeat(26));
    let bare = [
        open_file.id.to_string(),
        sealed_file.id.to_string(),
        never,
        format!("attachments/{}", open_file.id),
        format!("attachments/{}", sealed_file.id),
        format!("./{}", open_file.id),
        format!("file://{}", sealed_file.id),
        "attachments".to_owned(),
    ];
    let plain = |path: &str| format!("{path}: node \"hub\" reads an upload only by its full path: pass the full upload path as given in the message, not an att_* name or attachments/ path");
    let hinted = |path: &str| format!("{}; for an att_* name use `attachment_file`", plain(path));

    let offered = [("an open project's thread", thread(&w.worker)), ("a thread outside every project", thread(&outside)), ("the owner's assistant", thread(&w.assistant)), ("the member", Actor::Member { member: w.owner.clone() })];
    let withheld = [("a sealed compartment's thread", thread(&w.sealed)), ("a sealed thread's helper", thread(&sealed_helper))];
    for path in &bare {
        for name in ["files.read_from_node", "files.list_on_node"] {
            for (who, actor) in &offered {
                assert_eq!(ask(actor.clone(), name, path.clone()).await.unwrap_err(), hinted(path), "{who} {name} {path}");
            }
            for (who, actor) in &withheld {
                assert_eq!(ask(actor.clone(), name, path.clone()).await.unwrap_err(), plain(path), "{who} {name} {path}");
            }
            // A contact's conversation, and a thread the record does not
            // hold (read as no owner's), read no file at all: refused before
            // the path is looked at, never pointed at the tool.
            for (who, actor) in [("a contact's conversation", thread(&contact)), ("a thread the record does not hold", thread(&unknown))] {
                let refused = ask(actor, name, path.clone()).await.unwrap_err();
                assert!(refused.contains("can't read files on the owner's machines") && !refused.contains("attachment_file"), "{who} {name} {path}: {refused}");
            }
        }
    }
    // Anything else not full is told of no working folder, to any caller.
    for path in ["src/main.rs", "menu.txt"] {
        for (who, actor) in offered.iter().chain(withheld.iter()) {
            let why = ask(actor.clone(), "files.read_from_node", path.to_owned()).await.unwrap_err();
            assert!(why.contains("has no working directory") && !why.contains("attachment_file"), "{who} {path}: {why}");
        }
    }

    // Through the tools' way, as each thread would call it.
    let said = |client: &mut Client, name: &str, path: &str| client.ask(json!({ "do": "read", "name": name, "args": { "node": "hub", "path": path } })).to_string();
    let path = open_file.id.to_string();
    for (who, thread_id, offers) in [("an open project's thread", &w.worker, true), ("the owner's assistant", &w.assistant, true), ("a sealed compartment's thread", &w.sealed, false), ("a contact's conversation", &contact, false)] {
        let mut client = connect_thread(&w.hub, thread_id, T0);
        for name in ["files.read_from_node", "files.list_on_node"] {
            let answer = said(&mut client, name, &path);
            assert!(!answer.contains("Open notes."), "{who} {name}: {answer}");
            assert_eq!(answer.contains("use `attachment_file`"), offers, "{who} {name}: {answer}");
        }
    }
    nothing_asked(&mut w.node, "an upload's bare name").await;
}

/// An ask names a kept file or a wiki's picture only where its sender reads
/// it: across a project's or a sealed compartment's wall, or from a
/// contact's conversation, it is refused in the very words of one the hub
/// never kept, raised or updated, and nothing is kept for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_ask_names_no_kept_file_or_wiki_picture_across_a_wall() {
    const CONTEXT: &str = "The landing page needs its hero picked before Friday's launch; each answer ships that one.";
    let mut w = world("sealed-file-walls-asks").await;
    let stores = pill_hub::attachments::Stores::under(&w.data);
    let png = pill_hub::pictures::base64_encode(&a_png());
    let other = w.member.created("project.create", json!({ "name": "Other" }));
    let outside = made_thread(&w, "outside-thread", "Outside every project", None, None).await;
    let helper = made_thread(&w, "sealed-helper", "Client A's helper", None, Some(&w.sealed)).await;
    let contact = a_contacts_conversation(&w, "Maya", "+15550111").await;
    let mut wiki = |project: &str, name: &str| -> String {
        let made = w.member.done("wiki.asset_upload", json!({ "project": project, "data_base64": png, "filename": name }));
        made["output"]["uri"].as_str().unwrap_or_else(|| panic!("{made}")).to_owned()
    };
    let (open_wiki, sealed_wiki, other_wiki) = (wiki(&w.open, "open.png"), wiki(&w.client_a, "client-a.png"), wiki(&other, "other.png"));
    let att = |meta: &AttachmentMeta| format!("pill-att://{}", meta.id);
    let open_file = att(&kept(&w.data, b"Open notes.", "open.txt", &[&w.open]));
    let sealed_file = att(&kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]));
    let other_file = att(&kept(&w.data, b"Other notes.", "other.txt", &[&other]));
    let sealed_made = att(&kept_in(&w.data, "sealed-made.png", Some(&w.sealed)));
    let (no_file, no_wiki) = (format!("pill-att://{}", never_kept()), format!("pill-wiki-asset://was_{}", "0".repeat(26)));

    let parts = || json!([{ "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "Ships." }, { "id": "b", "label": "B", "consequence": "Waits." }] }]);
    let raise = |at: &str| json!({ "title": "Look", "context": CONTEXT, "blocks": [{ "kind": "media", "src": at }], "parts": parts() });
    let index = stores.uploads.join(".index");
    let count = || std::fs::read_dir(&index).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".json")).count();
    // Refused by the hub's own words for one never kept.
    let refused = |client: &mut Client, who: &str, at: &str| {
        let never = if at.starts_with("pill-att://") { &no_file } else { &no_wiki };
        let before = count();
        let why = client.cmd("ask.raise", raise(at)).expect_err(&format!("{who}: {at}"))["error"].to_string().replace(at, "<at>");
        assert_eq!(why, client.cmd("ask.raise", raise(never)).expect_err("never kept")["error"].to_string().replace(never.as_str(), "<at>"), "{who}: {at}");
        assert!(why.contains("this ask may show"), "{who}: {why}");
        assert_eq!(count(), before, "{who}: nothing kept");
        why
    };

    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let mut assistant = connect_thread(&w.hub, &w.assistant, T0);
    let mut home = connect_thread(&w.hub, &outside, T0);
    let mut behind = connect_thread(&w.hub, &w.sealed, T0);
    let mut helping = connect_thread(&w.hub, &helper, T0);
    let mut maya = connect_thread(&w.hub, &contact, T0);

    // A thread of open work: its own project's, nothing else.
    for at in [&sealed_file, &other_file, &sealed_made, &sealed_wiki, &other_wiki] {
        refused(&mut worker, "the open project's thread", at);
    }
    for at in [&open_file, &open_wiki] {
        worker.done("ask.raise", raise(at));
    }
    // Updated: the same, whatever else its ask shows.
    let ask = worker.done("ask.raise", raise(&open_file))["output"]["ask"]["id"].as_str().unwrap().to_owned();
    let update = |at: &str| json!({ "ask": ask, "reason": "Another", "blocks": [{ "kind": "media", "src": open_file }, { "kind": "media", "src": at }] });
    for (at, never) in [(&sealed_file, &no_file), (&other_file, &no_file), (&sealed_wiki, &no_wiki), (&other_wiki, &no_wiki)] {
        let before = count();
        let why = worker.cmd("ask.update", update(at)).expect_err(at)["error"].to_string().replace(at.as_str(), "<at>");
        assert_eq!(why, worker.cmd("ask.update", update(never)).expect_err("never kept")["error"].to_string().replace(never.as_str(), "<at>"), "{at}");
        assert_eq!(count(), before);
    }
    worker.done("ask.update", update(&open_wiki));

    // The owner's assistant and a thread outside every project: any open
    // project's file, nothing behind the wall, and no project's wiki (they
    // read none).
    for (client, who) in [(&mut assistant, "the owner's assistant"), (&mut home, "a thread outside every project")] {
        for at in [&sealed_file, &sealed_made, &sealed_wiki, &open_wiki] {
            refused(client, who, at);
        }
        for at in [&open_file, &other_file] {
            client.done("ask.raise", raise(at));
        }
    }

    // Behind the wall: its own compartment's. Its wiki's picture kept with
    // its ask stays there, its own ask showing it still when updated.
    for at in [&open_file, &open_wiki, &other_wiki] {
        refused(&mut behind, "the sealed thread", at);
    }
    behind.done("ask.raise", raise(&sealed_file));
    let raised = behind.done("ask.raise", raise(&sealed_wiki))["output"]["ask"].clone();
    let own = raised["blocks"][0]["src"].as_str().unwrap().to_owned();
    let own_id = AttachmentId::parse(own.strip_prefix("pill-att://").unwrap()).unwrap();
    assert_eq!(pill_hub::attachments::carried_projects(&stores.uploads, &own_id), [w.client_a.clone()]);
    assert_eq!(pill_hub::attachments::made_in(&stores.uploads, &own_id).as_deref(), Some(w.sealed.as_str()));
    for (client, who) in [(&mut worker, "the open project's thread"), (&mut assistant, "the owner's assistant"), (&mut home, "a thread outside every project")] {
        refused_by_id(client, who, own_id.as_str(), "a sealed wiki's picture kept with an ask");
        refused(client, who, &own);
    }
    behind.done("ask.update", json!({ "ask": raised["id"], "reason": "Its plan too", "blocks": [{ "kind": "media", "src": own }, { "kind": "media", "src": sealed_file }] }));

    // A helper outside projects under the sealed thread, wholly behind the
    // wall: its compartment's files, as a message it sends there carries
    // them, and what it made itself; nothing from outside, and no wiki
    // (it is in no project). A contact's conversation: none of them.
    let own_made = att(&kept_in(&w.data, "helper-made.png", Some(&helper)));
    for at in [&sealed_file, &sealed_made, &own_made] {
        helping.done("ask.raise", raise(at));
    }
    for at in [&open_file, &other_file, &sealed_wiki, &open_wiki] {
        refused(&mut helping, "a sealed thread's helper", at);
    }
    for (client, who) in [(&mut worker, "the open project's thread"), (&mut assistant, "the owner's assistant"), (&mut home, "a thread outside every project")] {
        refused(client, who, &own_made);
    }
    for at in [&open_file, &sealed_file, &open_wiki, &sealed_wiki] {
        let before = count();
        let why = maya.cmd("ask.raise", raise(at)).expect_err("a contact's conversation").to_string();
        assert!(!why.contains("open.") && !why.contains("Client A"), "{why}");
        assert_eq!(count(), before);
    }

    // The member names any, a wiki's picture held to the wiki that keeps it
    // whatever thread the ask is on; but none a contact's conversation
    // would not be shown.
    let mut shown: Vec<String> = Vec::new();
    let mut on = |thread: &ThreadId, at: &str| {
        let mut args = raise(at);
        args["thread"] = json!(thread);
        w.member.cmd("ask.raise", args)
    };
    let raised = on(&w.sealed, &sealed_wiki).expect("the member's")["output"]["ask"].clone();
    let id = AttachmentId::parse(raised["blocks"][0]["src"].as_str().unwrap().strip_prefix("pill-att://").unwrap()).unwrap();
    assert_eq!(pill_hub::attachments::carried_projects(&stores.uploads, &id), [w.client_a.clone()]);
    refused_by_id(&mut worker, "the open project's thread", id.as_str(), "the member's ask behind the wall");
    on(&w.worker, &other_file).expect("the member shows any of the owner's in a thread of work");
    // On an open thread's ask, a sealed wiki's and another project's: the
    // member sees each there; no agent of that thread's side reads either.
    for (at, wiki_of) in [(&sealed_wiki, &w.client_a), (&other_wiki, &other)] {
        let raised = on(&w.worker, at).expect("the member's")["output"]["ask"].clone();
        let id = AttachmentId::parse(raised["blocks"][0]["src"].as_str().unwrap().strip_prefix("pill-att://").unwrap()).unwrap();
        assert_eq!(pill_hub::attachments::carried_projects(&stores.uploads, &id), std::slice::from_ref(wiki_of), "held to its own wiki's project");
        refused_by_id(&mut worker, "the open project's thread", id.as_str(), "another wiki's picture the member showed there");
        shown.push(id.to_string());
        if at == &sealed_wiki {
            refused_by_id(&mut assistant, "the owner's assistant", id.as_str(), "a sealed wiki's picture the member showed in an open thread");
            refused_by_id(&mut home, "a thread outside every project", id.as_str(), "a sealed wiki's picture the member showed in an open thread");
        }
    }
    for at in [&open_file, &sealed_file, &open_wiki, &sealed_wiki] {
        let before = count();
        let why = on(&contact, at).expect_err("never shown there")["error"].to_string();
        assert!(why.contains("this ask may show"), "{why}");
        assert_eq!(count(), before, "nothing kept for a contact's conversation");
    }
    for id in &shown {
        let picture = w.member.get("read", json!({ "name": "attachment.picture", "args": { "attachment": id, "thread": w.worker } }));
        assert_eq!(picture["media_type"], "image/png", "the member's own view, in the ask's thread");
    }
    nothing_asked(&mut w.node, "what the hub keeps").await;
}

/// A thread's own ask may go on showing what it shows, but only as a file:
/// a kept file named first in the ask's words (a title, its context, a
/// reason, a quote, code, a page, a change, a question, a link), none of
/// which is checked, is refused when the thread then shows it, in the very
/// words of one the hub never kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_an_asks_words_name_is_never_what_it_may_show() {
    const CONTEXT: &str = "The landing page needs its hero picked before Friday's launch; each answer ships that one.";
    let mut w = world("sealed-file-walls-ask-words").await;
    let other = w.member.created("project.create", json!({ "name": "Other" }));
    let sealed_file = kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]).id.to_string();
    let other_file = kept(&w.data, b"Other notes.", "other.txt", &[&other]).id.to_string();
    let sealed_made = kept_in(&w.data, "sealed-made.png", Some(&w.sealed)).id.to_string();
    let mut worker = connect_thread(&w.hub, &w.worker, T0);

    let choice = |question: &str| json!([{ "kind": "choice", "question": question, "options": [{ "id": "a", "label": "A", "consequence": "Ships." }, { "id": "b", "label": "B", "consequence": "Waits." }] }]);
    // An ask naming the file in one place of its words, by what it adds.
    let seeds = |at: &str| -> Vec<(&'static str, Value)> {
        let block = |block: Value| json!({ "blocks": [block] });
        vec![
            ("title", json!({ "title": format!("Look at {at}") })),
            ("context", json!({ "context": format!("{CONTEXT} See {at}.") })),
            ("question", json!({ "parts": choice(&format!("Is {at} right?")) })),
            ("quote", block(json!({ "kind": "quote", "text": at }))),
            ("code", block(json!({ "kind": "code", "text": at }))),
            ("diff", block(json!({ "kind": "diff", "path": "a.md", "before": "", "after": at }))),
            ("page", block(json!({ "kind": "html_view", "html": format!("<p>{at}</p>") }))),
            ("note", block(json!({ "kind": "link", "url": "https://example.com", "note": at }))),
            ("link", json!({ "attachments": [{ "kind": "link", "at": at, "title": "The plan" }] })),
        ]
    };
    // What the thread is told, showing the file on an ask that named it so.
    let mut told = |id: &str| -> Vec<(String, String)> {
        let at = format!("pill-att://{id}");
        let mut asks: Vec<(String, String)> = Vec::new();
        for (place, more) in seeds(&at) {
            let mut args = json!({ "title": "Look", "context": CONTEXT, "parts": choice("Which?") });
            args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            let ask = worker.done("ask.raise", args)["output"]["ask"].clone();
            assert!(ask.to_string().contains(&at), "{place}: named in its words: {ask}");
            asks.push((place.to_owned(), ask["id"].as_str().unwrap().to_owned()));
        }
        let plain = worker.done("ask.raise", json!({ "title": "Look", "context": CONTEXT, "parts": choice("Which?") }))["output"]["ask"]["id"].as_str().unwrap().to_owned();
        worker.done("ask.update", json!({ "ask": plain, "reason": format!("Now with {at}"), "title": "Look again" }));
        asks.push(("reason".into(), plain));
        let media = json!({ "kind": "media", "src": at });
        let mut part = choice("And this?");
        part[0]["id"] = json!("p9");
        part[0]["options"][0]["blocks"] = json!([media]);
        let mut said = Vec::new();
        for (place, ask) in asks {
            for (how, more) in [("blocks", json!([media])), ("add_parts", part.clone())] {
                let mut args = json!({ "ask": ask, "reason": "The plan itself" });
                args[how] = more;
                let why = worker.cmd("ask.update", args).expect_err(&format!("{place}, {how}: {id}"))["error"].to_string();
                assert!(why.contains("is not a file this hub keeps that this ask may show"), "{place}, {how}: {why}");
                said.push((format!("{place}, {how}"), why.replace(id, "<att>")));
            }
        }
        said
    };
    let never = told(&never_kept());
    assert_eq!(never.len(), 20);
    for id in [&sealed_file, &other_file, &sealed_made] {
        assert_eq!(told(id), never, "refused as one never kept");
    }
    nothing_asked(&mut w.node, "what an ask's words name").await;
}

/// A picture or a file an ask brings may name a kept file by its id alone,
/// as the app shows it: held to the walls as `pill-att://` is, and refused
/// in the words of one never kept, whoever raises it on whichever thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bare_kept_id_an_ask_brings_is_held_to_the_walls() {
    const CONTEXT: &str = "The landing page needs its hero picked before Friday's launch; each answer ships that one.";
    let mut w = world("sealed-file-walls-ask-bare").await;
    let contact = a_contacts_conversation(&w, "Maya", "+15550111").await;
    let open_file = kept(&w.data, b"Open notes.", "open.txt", &[&w.open]).id.to_string();
    let sealed_file = kept(&w.data, b"Client A's plan.", "plan.txt", &[&w.client_a]).id.to_string();
    let sealed_made = kept_in(&w.data, "sealed-made.png", Some(&w.sealed)).id.to_string();
    let raise = |on: &ThreadId, kind: &str, at: &str| {
        json!({ "thread": on, "title": "Look", "context": CONTEXT, "attachments": [{ "kind": kind, "at": at }], "parts": [{ "kind": "choice", "question": "Which?", "options": [{ "id": "a", "label": "A", "consequence": "Ships." }, { "id": "b", "label": "B", "consequence": "Waits." }] }] })
    };
    let refused = |client: &mut Client, who: &str, on: &ThreadId, id: &str| {
        for kind in ["picture", "file"] {
            let why = client.cmd("ask.raise", raise(on, kind, id)).expect_err(&format!("{who}, {kind}: {id}"))["error"].to_string().replace(id, "<att>");
            let never = never_kept();
            assert_eq!(why, client.cmd("ask.raise", raise(on, kind, &never)).expect_err("never kept")["error"].to_string().replace(&never, "<att>"), "{who}, {kind}");
            assert!(why.contains("<att> is not a file this hub keeps that this ask may show"), "{who}, {kind}: {why}");
        }
    };
    let mut worker = connect_thread(&w.hub, &w.worker, T0);
    let mut behind = connect_thread(&w.hub, &w.sealed, T0);
    let (own, elsewhere, sealed) = (w.worker.clone(), w.elsewhere.clone(), w.sealed.clone());
    for id in [&sealed_file, &sealed_made] {
        refused(&mut worker, "the open project's thread", &own, id);
        // On another thread of its project, whose paths the hub never reads.
        refused(&mut worker, "the open project's Hive, on another thread", &elsewhere, id);
    }
    refused(&mut behind, "the sealed thread", &sealed, &open_file);
    // The member's own, on a contact's conversation: never shown there.
    refused(&mut w.member, "the member, on a contact's conversation", &contact, &open_file);
    for kind in ["picture", "file"] {
        worker.done("ask.raise", raise(&own, kind, &open_file));
        worker.done("ask.raise", raise(&elsewhere, kind, &open_file));
        behind.done("ask.raise", raise(&sealed, kind, &sealed_file));
        w.member.done("ask.raise", raise(&own, kind, &sealed_file));
    }
    nothing_asked(&mut w.node, "a kept file's bare id").await;
}
