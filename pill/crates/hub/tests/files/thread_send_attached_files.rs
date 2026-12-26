//! A thread sends another thread files by their paths where it runs
//! (`thread.send_attached` with `files`, inline `[[pill:file::<path>]]`
//! chips, or its own cloud sandbox's node): the hub reads each there and
//! keeps it, durably, so the receiving thread, which cannot read that
//! sandbox, is given each as a file the hub keeps (`att_…`), carried into
//! its project and read back by `files.read_from_node` with `node: "hub"`.
//! A file on a machine paired with the hub, and any the member names, stay
//! node files; a thread on a machine leaves what will not go (too large,
//! past what one message keeps) a node file, as before. Another thread's
//! sandbox is never read, nor the owner's machine in place of a sandbox
//! going away; a file that cannot be read whole refuses the message and
//! leaves nothing kept behind; a send told again is answered as it was,
//! nothing read again; a contact's conversation reads nothing. A plain
//! `thread.send` or `thread.steer` naming a file inline (#46708) goes the
//! same way, as the `thread.send_attached` it means.
//!
//! Run with `cargo test -p pill-hub --test files thread_send_attached_files::`.
//!
//! Unix only: its stand-in sandbox provider is a `/bin/sh` script.
#![cfg(unix)]

use crate::common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{Client, Greeted, Scratch, StandIn};
use pill_proto::attach::{FileRef, PromotedFile, SendAttached};
use pill_proto::wire::{FilePiece, HubFrame, NodeFrame, ReadFile};
use pill_proto::command::ThreadText;
use pill_proto::{Actor, AttachmentMeta, Command, Envelope, IdGen, MemberId, NodeId, Rejected, SandboxProviderId, Thread, ThreadId, ThreadState};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
/// Where the stand-in sandbox's thread works.
const WORKSPACE: &str = "/workspace";

// ------------------------------------------------------- a node's files

/// What a stand-in node (a sandbox's server, or a machine) holds, by path,
/// and what it was asked.
#[derive(Default)]
struct Disk {
    files: HashMap<String, Vec<u8>>,
    /// Paths it says are this large, never sending them whole.
    huge: HashMap<String, u64>,
    reads: Vec<ReadFile>,
}

/// The piece of `bytes` a read asks for, as a node gives it.
fn piece(order: &ReadFile, bytes: &[u8]) -> FilePiece {
    let from = (order.offset as usize).min(bytes.len());
    let to = (order.offset + order.length.unwrap_or(1 << 20)).min(bytes.len() as u64) as usize;
    FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: bytes.len() as u64, length: (to - from) as u64, base64: Some(pill_hub::pictures::base64_encode(&bytes[from..to])), ..FilePiece::default() }
}

/// The node: each file it holds read as a node reads it, one it does not
/// hold refused as missing.
fn serve(mut node: StandIn, disk: Arc<Mutex<Disk>>) {
    tokio::spawn(async move {
        loop {
            let Ok(frame) = node.next(Duration::from_secs(600)).await else { return };
            match frame {
                HubFrame::CreateThread(create) => node.applied(&create.id).await,
                HubFrame::Settings(settings) => node.applied(&settings.id).await,
                HubFrame::Tools(tools) => node.applied(&tools.id).await,
                HubFrame::ReadFile(order) => {
                    let (held, huge) = {
                        let mut disk = disk.lock().unwrap();
                        disk.reads.push(order.clone());
                        (disk.files.get(&order.path).cloned(), disk.huge.get(&order.path).copied())
                    };
                    let answer = match (held, huge) {
                        (_, Some(size)) => FilePiece { id: order.id.clone(), path: order.path.clone(), size, length: 1024, base64: Some(pill_hub::pictures::base64_encode(&[7u8; 1024])), ..FilePiece::default() },
                        (Some(bytes), None) if bytes.is_empty() => FilePiece { id: order.id.clone(), path: order.path.clone(), size: 0, ..FilePiece::default() },
                        (Some(bytes), None) => piece(&order, &bytes),
                        (None, None) => FilePiece { id: order.id.clone(), path: order.path.clone(), error: Some(format!("{}: no such file", order.path)), ..FilePiece::default() },
                    };
                    node.send(&NodeFrame::FilePiece(answer)).await;
                }
                _ => {}
            }
        }
    });
}

// ------------------------------------------------------------------ a hub

struct World {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    member: Client,
    owner: MemberId,
    project: String,
    provider: SandboxProviderId,
    /// Runs in a cloud sandbox of its own, reached over `link`.
    sender: ThreadId,
    link: NodeId,
    sandbox: Arc<Mutex<Disk>>,
    /// Another thread's sandbox, its link never connected here.
    other_link: NodeId,
    /// Takes the messages.
    receiver: ThreadId,
    /// A machine paired with the hub and connected, serving `machine`.
    suite: NodeId,
    machine: Arc<Mutex<Disk>>,
    suite_place: String,
    /// Runs at the suite's place: on a machine, in no sandbox.
    local: ThreadId,
}

/// A Pill Sandbox provider that runs nothing (`describe` alone): enough
/// for a binding to name one.
async fn lab(scratch: &Scratch, hub: &pill_hub::Hub, member: &mut Client) -> SandboxProviderId {
    let program = scratch.dir.join("pill-sandbox-lab");
    std::fs::write(&program, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Lab\",\"fields\":{}}'\n").unwrap();
    std::fs::set_permissions(&program, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Lab" }));
    let providers = hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.expect("the workspace").sandbox_providers)).await.unwrap();
    providers.into_iter().find(|p| p.name == "Lab").expect("the provider").id
}

fn bind(hub: &pill_hub::Hub, thread: &ThreadId, provider: &SandboxProviderId, link: &NodeId, state: pill_hub::sandbox_links::BindingState) {
    let binding = pill_hub::sandbox_links::Binding {
        thread: thread.clone(),
        provider: provider.clone(),
        sandbox_id: format!("sb-{thread}"),
        link: link.clone(),
        state,
        isolated: true,
        closed: false,
        fresh: false,
        workspace: WORKSPACE.to_owned(),
        inbound: String::new(),
        last_active_at: T0,
        created_at: T0,
        secret_key: format!("sandbox_thread:{thread}"),
    };
    hub.sandbox_links.put_binding_for_tests(&binding).unwrap();
}

/// A node paired with the hub and connected, serving its own disk.
async fn connected(hub: &pill_hub::Hub, member: &mut Client, name: &str, key: &str) -> (NodeId, Arc<Mutex<Disk>>) {
    let node: NodeId = IdGen::new().id(T0);
    member.done("node.pair", json!({ "id": node, "name": name, "public_key": pill_hub::keys::digest(key) }));
    let stand_in = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node.as_str(), key, None, false, &["durable_steer"]).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    common::said_connected(hub, &node).await;
    let disk = Arc::new(Mutex::new(Disk::default()));
    serve(stand_in, disk.clone());
    (node, disk)
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let provider = lab(&scratch, &hub, &mut member).await;
    // The sandbox's server, reached over its link; and a machine of the
    // owner's.
    let (link, sandbox) = connected(&hub, &mut member, "sb-server", "the-key-of-the-box").await;
    let (suite, machine) = connected(&hub, &mut member, "the suite", "the-suite's-key").await;
    let places = member.get("rows", json!({ "kind": "place" }));
    let suite_place = places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(suite.as_str())).expect("the suite's place")["row"]["id"].as_str().unwrap().to_owned();
    let project = member.created("project.create", json!({ "name": "Shots" }));
    let sender = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Take the screenshots" }))).unwrap();
    let other = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Another sandbox" }))).unwrap();
    let receiver = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Review the screenshots" }))).unwrap();
    let local = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Cut on the suite", "place": suite_place }))).unwrap();
    use pill_hub::sandbox_links::BindingState::Running;
    bind(&hub, &sender, &provider, &link, Running);
    let other_link: NodeId = IdGen::new().id(T0);
    bind(&hub, &other, &provider, &other_link, Running);
    World { _scratch: scratch, hub, member, owner, project, provider, sender, link, sandbox, other_link, receiver, suite, machine, suite_place, local }
}

impl World {
    fn put(&self, path: &str, bytes: &[u8]) {
        self.sandbox.lock().unwrap().files.insert(path.to_owned(), bytes.to_vec());
    }

    fn put_on_machine(&self, path: &str, bytes: &[u8]) {
        self.machine.lock().unwrap().files.insert(path.to_owned(), bytes.to_vec());
    }

    fn reads(&self) -> usize {
        self.sandbox.lock().unwrap().reads.len()
    }

    fn machine_reads(&self) -> usize {
        self.machine.lock().unwrap().reads.len()
    }

    /// `thread.send_attached` as `from`, under `id`, to the receiver.
    async fn send_as(&self, from: &ThreadId, id: &str, args: Value) -> Result<pill_proto::Applied, Rejected> {
        let mut args = args;
        args["thread"] = json!(self.receiver);
        let send: SendAttached = serde_json::from_value(args).expect("a message");
        self.hub.way.apply(Envelope::new(id, Actor::Thread { thread: from.clone() }, Command::ThreadSendAttached(send))).await
    }

    /// As the sandbox's thread.
    async fn send(&self, id: &str, args: Value) -> Result<pill_proto::Applied, Rejected> {
        self.send_as(&self.sender, id, args).await
    }

    /// A plain `thread.send` (or, with `steer`, `thread.steer`) of `text` as
    /// `from`, under `id`, to `to`: words alone, any file named inline.
    async fn plain_as(&self, from: &ThreadId, id: &str, to: &ThreadId, steer: bool, text: &str) -> Result<pill_proto::Applied, Rejected> {
        let words = ThreadText { thread: to.clone(), text: text.to_owned(), mentions: Vec::new(), execution_target: None, draft: None };
        let command = if steer { Command::ThreadSteer(words) } else { Command::ThreadSend(words) };
        self.hub.way.apply(Envelope::new(id, Actor::Thread { thread: from.clone() }, command)).await
    }

    /// Whether a kept file is kept durably: no `.made` or `.upload` mark,
    /// so never pruned or let go as unsent.
    fn durable(&self, id: &pill_proto::AttachmentId) -> bool {
        let index = self.stores().uploads.join(".index");
        ["made", "upload"].iter().all(|mark| !index.join(format!("{id}.{mark}")).exists())
    }

    fn stores(&self) -> pill_hub::attachments::Stores {
        pill_hub::attachments::Stores::under(&self.hub.config.data)
    }

    /// How many files the hub keeps, by id.
    fn kept(&self) -> usize {
        let Ok(entries) = std::fs::read_dir(self.stores().uploads.join(".index")) else { return 0 };
        entries.flatten().filter(|entry| entry.file_name().to_string_lossy().ends_with(".json")).count()
    }

    async fn row(&self, thread: &ThreadId) -> Thread {
        let id = thread.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread")
    }

    /// The receiving thread's last message waiting, and how many wait.
    async fn last_message(&self) -> (pill_proto::QueuedMessage, usize) {
        let row = self.row(&self.receiver).await;
        (row.queued.last().cloned().expect("a message waiting"), row.queued.len())
    }

    async fn waiting(&self) -> usize {
        self.row(&self.receiver).await.queued.len()
    }

    fn carried(&self, id: &pill_proto::AttachmentId) -> bool {
        pill_hub::attachments::carried_into(&self.stores().uploads, id, &pill_proto::ProjectId::parse(&self.project).unwrap())
    }

    /// A kept file read back as the receiving thread, `node: "hub"`.
    async fn read_as_receiver(&self, meta: &AttachmentMeta) -> Result<Value, String> {
        let files = self.hub.way.files().expect("the hub reads files").clone();
        let path = std::fs::canonicalize(&meta.path).map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| meta.path.clone());
        files.agent_read(&self.hub.record, Some(&self.hub.way), &Actor::Thread { thread: self.receiver.clone() }, "files.read_from_node", json!({ "node": "hub", "path": path })).await
    }
}

fn png(seed: u8) -> Vec<u8> {
    b"\x89PNG\r\n\x1a\n".iter().copied().chain((0..2048u32).map(|n| (n as u8).wrapping_mul(seed))).collect()
}

fn refused(applied: Result<pill_proto::Applied, Rejected>) -> String {
    match applied {
        Ok(done) => panic!("taken: {:?}", done.output),
        Err(why) => format!("{why:?} {why}"),
    }
}

/// The owner's iMessage line with the assistant on it, and Maya, a contact
/// who wrote on it: the owner's assistant thread and her conversation (as
/// `home_assistant_grant` makes them).
mod assistant {
    use pill_proto::command::*;
    use pill_proto::*;

    const SENDBLUE: &str = "dev.pill.sendblue";
    const OWNER_PHONE: &str = "+15550100";
    const MAYA_PHONE: &str = "+15550111";

    fn at(kind: &str, address: &str) -> ChannelAddress {
        ChannelAddress { kind: kind.into(), address: address.into() }
    }

    async fn apply(hub: &pill_hub::Hub, id: &str, actor: Actor, command: Command) -> Applied {
        hub.record.apply(Envelope::new(id, actor, command)).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"))
    }

    pub async fn threads(hub: &pill_hub::Hub, owner: &MemberId) -> (ThreadId, ThreadId) {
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
        let guests = PlaceAdd {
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
        let made = apply(hub, "place", me.clone(), Command::PlaceAdd(guests)).await;
        let Output::Created { row } = made.output else { panic!("no place made: {:?}", made.output) };
        let guests: PlaceId = row.id.parse().unwrap();
        apply(hub, "hi-maya", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", MAYA_PHONE), "hi it's Maya", 1))).await;
        apply(hub, "hi-owner", Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("phone", OWNER_PHONE), "Book the dentist", 2))).await;
        let request = hub.record.read(|store| Ok(store.all::<AssistantRequest>()?.into_iter().find(|r| r.from.address == MAYA_PHONE).unwrap().id)).await.unwrap();
        let approve = ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(guests)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        };
        apply(hub, "approve-maya", me, Command::AssistantContactApprove(approve)).await;
        hub.record
            .read(|store| {
                let owners = store.find::<Workspace>(WORKSPACE_KEY)?.unwrap().assistant_thread.expect("the owner's assistant thread");
                let maya = store.all::<Contact>()?.into_iter().find(|c| c.name == "Maya").unwrap().id;
                let hers = store.all::<Thread>()?.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == maya)).unwrap().id;
                Ok((owners, hers))
            })
            .await
            .unwrap()
    }
}

// ------------------------------------------------------------------ tests

/// The report's case: a sandbox thread sends three files (listed on no
/// node, inline, and on its own sandbox's node, renamed): each read once
/// over its link, kept durably (never one the owner's quota prunes), and
/// given to the receiver as a kept file, listed and inline, with no path on
/// a machine it cannot read; carried into the project, so the receiver
/// reads each back from the hub, byte for byte. Told again, the same
/// answer, nothing read or kept again; another message under that id is
/// refused as a reused id; two tries racing under one id keep one set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_files_go_as_kept_files_the_receiver_reads() {
    let w = world("send-attached-sandbox-files").await;
    let (shot, notes, log) = (png(3), b"# Notes\nAll green.\n".to_vec(), b"step 1 ok\nstep 2 ok\n".to_vec());
    w.put("/workspace/out/shot.png", &shot);
    w.put("/workspace/out/notes.md", &notes);
    w.put("/workspace/run.log", &log);
    let args = json!({
        "text": "Here [[pill:file::/workspace/out/notes.md]] are the results.",
        "files": [{ "path": "/workspace/out/shot.png" }, { "node": w.link, "path": "/workspace/run.log", "name": "Run log.txt" }],
    });
    let done = w.send("send-1", args.clone()).await.expect("taken");
    assert!(!done.replayed);
    assert_eq!(w.reads(), 3, "each file read once, over the sandbox's link");
    assert_eq!(w.machine_reads(), 0, "the owner's machine never asked");
    assert_eq!(w.kept(), 3);

    let (message, waiting) = w.last_message().await;
    let names: Vec<&str> = message.attachments.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names, vec!["shot.png", "Run log.txt", "notes.md"], "listed first, then inline, as named");
    let index = w.stores().uploads.join(".index");
    for (meta, bytes) in message.attachments.iter().zip([&shot, &log, &notes]) {
        assert_eq!(std::fs::read(&meta.path).unwrap(), *bytes, "{} kept byte for byte", meta.name);
        assert!(w.carried(&meta.id), "{} carried into the project", meta.name);
        for mark in ["made", "upload"] {
            assert!(!index.join(format!("{}.{mark}", meta.id)).exists(), "{} kept durably: no `.{mark}`, so never pruned or let go as unsent", meta.name);
        }
    }
    // The owner's quota pruned to nothing: what a waiting message carries stays.
    pill_hub::attachments::prune(&w.stores().uploads, &pill_hub::attachments::Sender::Work(None), &[]);
    assert!(message.attachments.iter().all(|meta| pill_hub::attachments::recall(&w.stores().uploads, &meta.id).is_some()));
    let [shot_meta, log_meta, notes_meta] = [&message.attachments[0], &message.attachments[1], &message.attachments[2]];
    assert!(message.text.contains(&format!("Here [file: notes.md ({})](pill-att://{}) are the results.", notes_meta.id, notes_meta.id)), "{}", message.text);
    assert!(message.text.contains(&format!("- The picture \u{201C}shot.png\u{201D} ({}), image/png, goes with this message.", shot_meta.id)), "{}", message.text);
    assert!(message.text.contains(&format!("\u{201C}Run log.txt\u{201D} ({})", log_meta.id)), "{}", message.text);
    for never in ["files_read_from_node", "pill-file://", "/workspace/"] {
        assert!(!message.text.contains(never), "no path on the sender's sandbox ({never}): {}", message.text);
    }

    // The receiver reads each back from the hub.
    let read = w.read_as_receiver(notes_meta).await.expect("the receiver reads it");
    assert_eq!(read["piece"]["text"], "# Notes\nAll green.\n", "{read}");
    assert!(w.read_as_receiver(shot_meta).await.is_ok());

    // Told again: answered as it was, nothing read or kept again.
    let again = w.send("send-1", args.clone()).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!((w.reads(), w.kept(), w.waiting().await), (3, 3, waiting));
    // Another message under that id: a reused id, nothing read or kept.
    let other = json!({ "text": "Others", "files": [{ "path": "/workspace/out/shot.png" }] });
    let why = w.send("send-1", other).await.expect_err("reused");
    assert!(matches!(why, Rejected::IdReused { .. }), "{why:?}");
    assert_eq!((w.reads(), w.kept()), (3, 3));

    // Two tries under one id at once: one taken, the other answered from
    // it; whatever the second kept is let go.
    let race = json!({ "text": "Once", "files": [{ "path": "/workspace/out/shot.png" }, { "path": "/workspace/run.log" }] });
    let (first, second) = tokio::join!(w.send("race", race.clone()), w.send("race", race));
    let (first, second) = (first.expect("taken"), second.expect("taken"));
    assert_eq!([first.replayed, second.replayed].iter().filter(|r| !**r).count(), 1, "one taken as new");
    assert_eq!(w.kept(), 5, "one set kept for it");
    assert_eq!(w.waiting().await, waiting + 1, "one message");
    w.hub.stop().await;
}

/// A file on a machine paired with the hub stays a node file, read there
/// by its path, nothing read now; and the member's files on a node stay
/// node files whatever they name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paired_machines_file_and_the_members_stay_node_files() {
    let mut w = world("send-attached-paired-files").await;
    w.send("paired", json!({ "text": "On the suite", "files": [{ "node": w.suite, "path": "/srv/plan.txt" }] })).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert!(message.attachments.is_empty());
    assert!(message.text.contains(&format!("at /srv/plan.txt on the node {}. Read it with `files_read_from_node`.", w.suite)), "{}", message.text);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0));

    w.member.done("thread.send_attached", json!({ "thread": w.receiver, "text": "Mine", "files": [{ "path": "/workspace/out/shot.png" }] }));
    let (message, _) = w.last_message().await;
    assert!(message.attachments.is_empty());
    assert!(message.text.contains("at /workspace/out/shot.png. Read it with `files_read_from_node`."), "{}", message.text);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "nothing of the member's is read");
    w.hub.stop().await;
}

/// A sandbox thread's files fail closed, nothing left behind: its sandbox
/// going (its binding `Destroying`) is refused before anything is read,
/// never read on the owner's machine instead; another thread's sandbox is
/// never read; more files than one message keeps are refused before any is
/// read; a missing, empty or too large file, or one climbing out with
/// `..`, refuses the message and lets go of what it kept so far; a message
/// the record refuses (a reference not there) lets go of all it kept; one
/// to a thread not there and one to a thread behind a sealed wall are
/// refused alike, read alike, nothing kept: nothing tells them apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_file_that_cannot_go_refuses_the_message_and_nothing_is_left_kept() {
    use pill_hub::sandbox_links::BindingState::Destroying;
    let mut w = world("send-attached-fail-closed").await;
    w.put("/workspace/a.png", &png(5));
    w.put("/workspace/empty.txt", b"");
    w.sandbox.lock().unwrap().huge.insert("/workspace/big.mov".into(), 30 << 20);
    // The same paths on the owner's machine: never what is read instead.
    w.put_on_machine("/workspace/a.png", b"the owner's own");
    let waiting = w.waiting().await;

    // Its sandbox going: refused, nothing read anywhere. At the suite's
    // place, so with no sandbox in mind its file would be read there.
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.project, "title": "Boxed at the suite", "place": w.suite_place }))).unwrap();
    bind(&w.hub, &boxed, &w.provider, &w.link, Destroying);
    let why = refused(w.send_as(&boxed, "going", json!({ "text": "x", "files": [{ "path": "/workspace/a.png" }] })).await);
    assert!(why.contains("cloud sandbox") && why.contains("go with the message"), "{why}");
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "never read on the owner's machine");

    let why = refused(w.send("theirs", json!({ "text": "x", "files": [{ "path": "/workspace/a.png" }, { "node": w.other_link, "path": "/workspace/secret.txt" }] })).await);
    assert!(why.contains("cloud sandbox this thread does not run in"), "{why}");
    assert_eq!((w.reads(), w.kept()), (0, 0), "refused before anything is read");

    let many: Vec<Value> = (0..65).map(|n| json!({ "path": format!("/workspace/many/{n}.txt") })).collect();
    let why = refused(w.send("many", json!({ "text": "x", "files": many })).await);
    assert!(why.contains("at most 64 files"), "{why}");
    assert_eq!((w.reads(), w.kept()), (0, 0), "refused before any is read");

    for (id, path, said) in [("missing", "/workspace/gone.png", "no such file"), ("empty", "/workspace/empty.txt", "empty"), ("big", "/workspace/big.mov", "30 MiB"), ("climb", "/workspace/../etc/passwd", "climb")] {
        let why = refused(w.send(id, json!({ "text": "x", "files": [{ "path": "/workspace/a.png" }, { "path": path }] })).await);
        assert!(why.contains(said), "{id}: {why}");
        assert_eq!(w.kept(), 0, "{id}: what it kept first is let go");
    }

    // The record refuses it after the files were kept: a reference not there.
    let reads = w.reads();
    let why = refused(w.send("bad-ref", json!({ "text": "x", "refs": [{ "kind": "outcome", "id": "out_01JD0000000000000000000099" }], "files": [{ "path": "/workspace/a.png" }] })).await);
    assert!(!why.contains("IdReused"), "{why}");
    assert_eq!(w.reads(), reads + 1, "read and kept, then refused by the record");
    assert_eq!(w.kept(), 0, "and let go");

    // To a thread not there, and to one behind a sealed wall: the same
    // refusal, the same reads, nothing kept.
    let sealed_project = w.member.created("project.create", json!({ "name": "Client A" }));
    let wall = w.member.created("compartment.create", json!({ "name": "Client A's", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": sealed_project, "compartment": wall }));
    let sealed = w.member.created("thread.create", json!({ "project": sealed_project, "title": "Client A notes" }));
    let mut said = Vec::new();
    for (id, to) in [("nowhere", "thr_01JD0000000000000000000099".to_owned()), ("walled", sealed.clone())] {
        let before = w.reads();
        let send: SendAttached = serde_json::from_value(json!({ "thread": to, "text": "x", "files": [{ "path": "/workspace/a.png" }] })).unwrap();
        let why = w.hub.way.apply(Envelope::new(id, Actor::Thread { thread: w.sender.clone() }, Command::ThreadSendAttached(send))).await.expect_err(id);
        assert!(matches!(why, Rejected::NotFound { .. }), "{id}: {why:?}");
        said.push((format!("{why:?} {why}").replace(&to, "<thread>"), w.reads() - before));
        assert_eq!(w.kept(), 0, "{id}: nothing kept");
    }
    assert_eq!(said[0], said[1], "a missing thread and a walled one read alike");
    assert_eq!(said[0].1, 1, "read, then refused by the record");
    assert_eq!(w.waiting().await, waiting, "nothing reached the receiver");
    w.hub.stop().await;
}

/// A thread on a machine (no sandbox): what fits is kept, read on its
/// machine; what will not go (too large, past the files one message keeps)
/// is left a node file as before, the message taken; a file not there
/// still refuses it, nothing kept. It never names another's sandbox. A
/// helper run over its parent's sandbox link reads its files there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_threads_files_that_will_not_go_stay_node_files_and_a_helper_reads_its_parents_sandbox() {
    let mut w = world("send-attached-machine-files").await;
    w.put_on_machine("/srv/cut/notes.txt", b"cut at 01:20");
    w.machine.lock().unwrap().huge.insert("/srv/cut/master.mov".into(), 30 << 20);
    w.send_as(&w.local, "big", json!({ "text": "Both", "files": [{ "path": "/srv/cut/notes.txt" }, { "path": "/srv/cut/master.mov" }] })).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert_eq!(message.attachments.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["notes.txt"]);
    assert!(message.text.contains("at /srv/cut/master.mov. Read it with `files_read_from_node`."), "too large: left a node file: {}", message.text);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 2, 1), "read on its machine, never a sandbox");

    for n in 0..65 {
        w.put_on_machine(&format!("/srv/many/{n}.txt"), format!("file {n}").as_bytes());
    }
    let many: Vec<Value> = (0..65).map(|n| json!({ "path": format!("/srv/many/{n}.txt") })).collect();
    w.send_as(&w.local, "many", json!({ "text": "All", "files": many })).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert_eq!(message.attachments.len(), 64, "as many as one message keeps");
    assert!(message.text.contains("at /srv/many/64.txt. Read it with `files_read_from_node`."), "the rest left node files: {}", message.text);
    assert_eq!((w.machine_reads(), w.kept()), (2 + 64, 1 + 64), "the rest never read");

    let why = refused(w.send_as(&w.local, "gone", json!({ "text": "x", "files": [{ "path": "/srv/cut/notes.txt" }, { "path": "/srv/cut/gone.txt" }] })).await);
    assert!(why.contains("no such file"), "{why}");
    assert_eq!(w.kept(), 65, "what it kept first is let go");

    let why = refused(w.send_as(&w.local, "sandbox", json!({ "text": "x", "files": [{ "node": w.link, "path": "/workspace/a.png" }] })).await);
    assert!(why.contains("cloud sandbox this thread does not run in"), "{why}");

    // A helper over its parent's link: its files are read there.
    let helper = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.project, "title": "Helper" }))).unwrap();
    w.hub.sandbox_links.bind_helper(&helper, &w.link);
    w.put("/workspace/helper.txt", b"from the helper");
    let reads = w.machine_reads();
    w.send_as(&helper, "helper", json!({ "text": "Mine", "files": [{ "node": w.link, "path": "/workspace/helper.txt" }] })).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert_eq!(message.attachments.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["helper.txt"]);
    assert_eq!((w.reads(), w.machine_reads()), (1, reads), "over the parent's link");
    w.hub.stop().await;
}

/// The owner's side (his assistant thread, here in a sandbox) carries every
/// file its message names into the receiver's project, those it named by
/// id too; a contact's conversation reads nothing and keeps nothing, its
/// message refused by the record.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_side_carries_every_file_and_a_contacts_conversation_reads_nothing() {
    use pill_hub::sandbox_links::BindingState::Running;
    let mut w = world("send-attached-owner-contact").await;
    let (owners, maya) = assistant::threads(&w.hub, &w.owner).await;
    bind(&w.hub, &owners, &w.provider, &w.link, Running);
    w.put("/workspace/brief.txt", b"the brief");
    let up = w.member.done("attachment.upload", json!({ "data": pill_hub::pictures::base64_encode(b"%PDF-1.4 plan"), "name": "plan.pdf" }));
    let upload = pill_proto::AttachmentId::parse(up["output"]["id"].as_str().unwrap()).unwrap();
    let kept = w.kept();
    w.send_as(&owners, "owners", json!({ "text": "For you", "attachments": [upload], "files": [{ "path": "/workspace/brief.txt" }] })).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert_eq!(message.attachments.len(), 2);
    assert!(message.attachments.iter().all(|meta| w.carried(&meta.id)), "every file the owner's side sends is carried");
    assert_eq!(w.kept(), kept + 1);

    let reads = w.reads();
    let why = refused(w.send_as(&maya, "maya", json!({ "text": "x", "files": [{ "path": "/workspace/brief.txt" }] })).await);
    assert!(!why.contains("IdReused"), "{why}");
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (reads, 0, kept + 1), "nothing read or kept for a contact");
    w.hub.stop().await;
}

/// The record holds what the hub fills to the message: a thread's alone,
/// each kept for a file the message names, once, and never one it also
/// names by id or another named file shares.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_record_takes_promoted_files_only_as_the_hub_fills_them() {
    let w = world("send-attached-record-checks").await;
    let stores = w.stores();
    let meta = pill_hub::attachments::keep_bytes(&stores, &png(9), Some("a.png"), &pill_hub::attachments::Sender::Work(None), T0, 25 << 20).unwrap();
    let named = FileRef { node: None, path: "/workspace/a.png".into(), name: String::new() };
    let second = FileRef { node: None, path: "/workspace/b.png".into(), name: String::new() };
    let with = |files: Vec<FileRef>, by_id: bool, promoted: Vec<PromotedFile>| {
        let mut send: SendAttached = serde_json::from_value(json!({ "thread": w.receiver, "text": "x" })).unwrap();
        send.files = files;
        if by_id {
            send.attachments = vec![meta.id.clone()];
            send.stored = vec![meta.clone()];
        }
        send.promoted_files = promoted;
        Command::ThreadSendAttached(send)
    };
    let as_thread = Actor::Thread { thread: w.sender.clone() };
    let as_member = Actor::Member { member: w.owner.clone() };
    let one = PromotedFile { file: named.clone(), meta: meta.clone() };
    let shared = PromotedFile { file: second.clone(), meta: meta.clone() };
    let cases = [
        ("by-member", as_member, with(vec![named.clone()], false, vec![one.clone()]), "promoted_files"),
        ("not-named", as_thread.clone(), with(Vec::new(), false, vec![one.clone()]), "promoted_files"),
        ("twice", as_thread.clone(), with(vec![named.clone()], false, vec![one.clone(), one.clone()]), "attached twice"),
        ("also-by-id", as_thread.clone(), with(vec![named.clone()], true, vec![one.clone()]), "attached twice"),
        ("one-id-two-files", as_thread.clone(), with(vec![named.clone(), second], false, vec![one.clone(), shared]), "attached twice"),
    ];
    for (id, actor, command, said) in cases {
        let why = w.hub.record.apply(Envelope::new(id, actor, command)).await.expect_err(id);
        assert!(format!("{why:?} {why}").contains(said), "{id}: {why:?}");
    }
    // As the hub fills it: taken, the file carried as a kept one.
    w.hub.record.apply(Envelope::new("filled", as_thread, with(vec![named], false, vec![one]))).await.expect("taken");
    let (message, _) = w.last_message().await;
    assert_eq!(message.attachments.iter().map(|m| m.id.clone()).collect::<Vec<_>>(), vec![meta.id.clone()]);
    w.hub.stop().await;
}

// ------------------------------------------- plain words naming files inline

/// #46708: a sandbox thread's plain `thread.send` naming its files inline
/// (on no node, and on its own sandbox's node) goes as the message that
/// carries them: each read once over its link and kept durably, carried
/// into the project, shown as the kept file it now is (no path on a machine
/// the receiver cannot read), and read back by the receiver from the hub.
/// Told again under its id, the same answer, nothing read or kept again
/// (`Command::as_sent`); other words, or a steer, under that id are refused
/// as a reused id, nothing read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_plain_send_naming_files_inline_carries_them_as_kept_files() {
    let w = world("plain-send-inline-files").await;
    let (shot, log) = (png(4), b"step 1 ok\nstep 2 ok\n".to_vec());
    w.put("/workspace/out/shot.png", &shot);
    w.put("/workspace/run.log", &log);
    let text = format!("Here [[pill:file::/workspace/out/shot.png]] and [[pill:file:{}:/workspace/run.log]] are the results.", w.link);
    let done = w.plain_as(&w.sender, "plain-1", &w.receiver, false, &text).await.expect("taken");
    assert!(!done.replayed);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (2, 0, 2), "each read once, over the sandbox's link");

    let (message, waiting) = w.last_message().await;
    assert_eq!(message.attachments.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), vec!["shot.png", "run.log"], "as named");
    for (meta, bytes) in message.attachments.iter().zip([&shot, &log]) {
        assert_eq!(std::fs::read(&meta.path).unwrap(), *bytes, "{} kept byte for byte", meta.name);
        assert!(w.carried(&meta.id), "{} carried into the project", meta.name);
        assert!(w.durable(&meta.id), "{} kept durably", meta.name);
    }
    let (shot_meta, log_meta) = (&message.attachments[0], &message.attachments[1]);
    assert!(message.text.contains(&format!("Here ![shot.png ({})](pill-att://{})", shot_meta.id, shot_meta.id)), "{}", message.text);
    assert!(message.text.contains(&format!("and [file: run.log ({})](pill-att://{}) are the results.", log_meta.id, log_meta.id)), "{}", message.text);
    for never in ["files_read_from_node", "pill-file://", "/workspace/", "[[pill:file:"] {
        assert!(!message.text.contains(never), "no path on the sender's sandbox ({never}): {}", message.text);
    }
    let read = w.read_as_receiver(log_meta).await.expect("the receiver reads it");
    assert_eq!(read["piece"]["text"], "step 1 ok\nstep 2 ok\n", "{read}");
    assert!(w.read_as_receiver(shot_meta).await.is_ok());

    // Told again: answered as it was, nothing read or kept again.
    let again = w.plain_as(&w.sender, "plain-1", &w.receiver, false, &text).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!((w.reads(), w.kept(), w.waiting().await), (2, 2, waiting));
    // Other words, or the same words steered, under that id: a reused id.
    for (steer, words) in [(false, "Other [[pill:file::/workspace/out/shot.png]]"), (true, text.as_str())] {
        let why = w.plain_as(&w.sender, "plain-1", &w.receiver, steer, words).await.expect_err("reused");
        assert!(matches!(why, Rejected::IdReused { .. }), "{steer}: {why:?}");
        assert_eq!((w.reads(), w.kept(), w.waiting().await), (2, 2, waiting), "{steer}: nothing read or kept");
    }
    w.hub.stop().await;
}

/// #46708: a sandbox thread's plain `thread.steer` naming its file inline
/// goes into the running turn as the message that carries it: read once and
/// kept durably, carried into the project, the steer's event carrying it
/// and its words showing the kept file. Told again, the same answer;
/// other words under its id, a reused id. A steer into a thread no turn
/// runs in fails closed, and what was kept for it is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_threads_plain_steer_naming_a_file_inline_carries_it_into_the_running_turn() {
    let mut w = world("plain-steer-inline-file").await;
    w.member.harness("a-harness");
    // Threads the sandbox's thread started, so it may steer them.
    let (project, sender) = (w.project.clone(), w.sender.clone());
    let mut child = |title: &str| ThreadId::parse(&w.member.created("thread.create", json!({ "project": project, "title": title, "harness": "a-harness", "parent": { "thread": sender, "as": "helper" } }))).unwrap();
    let running = child("Runs the review");
    let idle = child("Waits its turn");
    w.member.done("thread.send", json!({ "thread": running, "text": "Review the screenshots" }));
    let wanted: Command = serde_json::from_value(json!({ "name": "hub.turn_wanted", "args": { "thread": running, "person_waiting": true } })).unwrap();
    let _ = w.hub.record.apply(Envelope::new("turn-wanted", Actor::Hub, wanted)).await;
    let mut state = w.row(&running).await.state;
    for _ in 0..200 {
        if state == ThreadState::Running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
        state = w.row(&running).await.state;
    }
    assert_eq!(state, ThreadState::Running, "its turn runs");

    let shot = png(6);
    w.put("/workspace/out/shot.png", &shot);
    let text = "Look at [[pill:file::/workspace/out/shot.png]] next";
    let done = w.plain_as(&w.sender, "steer-1", &running, true, text).await.expect("steered");
    assert!(!done.replayed);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (1, 0, 1), "read once, over the sandbox's link");
    let steers = |w: &mut World| w.member.events().into_iter().filter(|e| e["kind"] == "thread.steered").collect::<Vec<_>>();
    let steered = steers(&mut w);
    let detail = &steered.last().expect("the steer")["detail"];
    let id = pill_proto::AttachmentId::parse(detail["attachments"][0]["id"].as_str().unwrap_or_else(|| panic!("no file with the steer: {detail}"))).unwrap();
    let said = detail["text"].as_str().unwrap();
    assert!(said.starts_with(&format!("Look at ![shot.png ({id})](pill-att://{id}) next")), "{detail}");
    for never in ["pill-file://", "/workspace/", "[[pill:file:"] {
        assert!(!said.contains(never), "no path on the sender's sandbox ({never}): {said}");
    }
    let kept = pill_hub::attachments::recall(&w.stores().uploads, &id).expect("kept");
    assert_eq!(std::fs::read(&kept.path).unwrap(), shot, "kept byte for byte");
    assert!(w.carried(&id) && w.durable(&id), "carried into the project, kept durably");

    // Told again: answered as it was; other words under its id: reused.
    let again = w.plain_as(&w.sender, "steer-1", &running, true, text).await.expect("answered again");
    assert!(again.replayed);
    assert_eq!((w.reads(), w.kept(), steers(&mut w).len()), (1, 1, steered.len()), "nothing read, kept or steered again");
    let why = w.plain_as(&w.sender, "steer-1", &running, true, "Other [[pill:file::/workspace/out/shot.png]]").await.expect_err("reused");
    assert!(matches!(why, Rejected::IdReused { .. }), "{why:?}");
    assert_eq!((w.reads(), w.kept()), (1, 1));

    // Into a thread no turn runs in: refused, what was kept let go.
    w.put("/workspace/out/b.png", &png(7));
    let why = w.plain_as(&w.sender, "steer-idle", &idle, true, "See [[pill:file::/workspace/out/b.png]]").await.expect_err("no turn runs");
    assert!(matches!(why, Rejected::Conflict { .. }), "{why:?}");
    assert_eq!((w.reads(), w.kept()), (2, 1), "read and kept, then refused by the record, and let go");
    w.hub.stop().await;
}

/// #46708: a sandbox thread's plain `thread.send` naming a file that cannot
/// go fails closed, nothing left kept: one missing (what was kept first let
/// go), and one on another thread's sandbox (refused before anything is
/// read).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plain_send_naming_a_file_inline_that_cannot_go_refuses_and_nothing_is_left_kept() {
    let w = world("plain-send-fail-closed").await;
    w.put("/workspace/a.png", &png(5));
    let waiting = w.waiting().await;
    let why = refused(w.plain_as(&w.sender, "missing", &w.receiver, false, "[[pill:file::/workspace/a.png]] and [[pill:file::/workspace/gone.png]]").await);
    assert!(why.contains("no such file"), "{why}");
    assert_eq!(w.kept(), 0, "what it kept first is let go");
    let reads = w.reads();
    let theirs = format!("[[pill:file::/workspace/a.png]] and [[pill:file:{}:/workspace/secret.txt]]", w.other_link);
    let why = refused(w.plain_as(&w.sender, "theirs", &w.receiver, false, &theirs).await);
    assert!(why.contains("cloud sandbox this thread does not run in"), "{why}");
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (reads, 0, 0), "refused before anything is read");
    assert_eq!(w.waiting().await, waiting, "nothing reached the receiver");
    w.hub.stop().await;
}

/// #46708: the member's plain `thread.send` naming a file inline goes as
/// the message that names it, a node file, nothing read or kept; a
/// contact's conversation's plain send stays words alone, nothing read or
/// kept, even in a sandbox whose file it names.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_and_a_contacts_plain_send_naming_a_file_inline_read_nothing() {
    use pill_hub::sandbox_links::BindingState::Running;
    let mut w = world("plain-send-member-contact").await;
    w.put("/workspace/out/shot.png", &png(8));
    w.member.done("thread.send", json!({ "thread": w.receiver, "text": "Mine [[pill:file::/workspace/out/shot.png]]" }));
    let (message, _) = w.last_message().await;
    assert!(message.attachments.is_empty(), "{:?}", message.attachments);
    assert!(message.text.contains("[file: shot.png (/workspace/out/shot.png)](pill-file://"), "a node file: {}", message.text);
    assert!(!message.text.contains("pill-att://"), "{}", message.text);
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "nothing of the member's is read");

    let (_owners, maya) = assistant::threads(&w.hub, &w.owner).await;
    // In the sandbox the file is in: were it read, it would be read there.
    bind(&w.hub, &maya, &w.provider, &w.link, Running);
    let words = "Look [[pill:file::/workspace/out/shot.png]]";
    // To its own conversation: taken, as the words it wrote.
    w.plain_as(&maya, "maya-own", &maya, false, words).await.expect("a contact writes in its own conversation");
    let row = w.row(&maya).await;
    let message = row.queued.last().expect("a message waiting");
    assert!(message.text.contains(words), "words alone, the chip untouched: {}", message.text);
    assert!(!message.text.contains("pill-file://") && !message.text.contains("pill-att://"), "never converted: {}", message.text);
    assert!(message.attachments.is_empty());
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "nothing read or kept for a contact");
    // To work it does not see: not there, as for any words, nothing read.
    let why = w.plain_as(&maya, "maya-out", &w.receiver, false, words).await.expect_err("not its to reach");
    assert!(matches!(why, Rejected::NotFound { .. }), "{why:?}");
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "nothing read or kept for a contact");
    w.hub.stop().await;
}

/// #46708 (Minor-3): a thread on a machine sends its file named inline as
/// a kept file: read once on its machine, kept durably, carried into the
/// project and shown as the kept file; one missing on its machine refuses
/// the message, and what it kept for it first is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_threads_plain_send_naming_a_file_inline_carries_it_as_a_kept_file() {
    let w = world("plain-send-machine-file").await;
    let notes = b"cut at 01:20".to_vec();
    w.put_on_machine("/srv/cut/notes.txt", &notes);
    w.plain_as(&w.local, "local", &w.receiver, false, "Notes [[pill:file::/srv/cut/notes.txt]] here").await.expect("taken");
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 1, 1), "read once on its machine, never a sandbox");
    let (message, waiting) = w.last_message().await;
    let [meta] = message.attachments.as_slice() else { panic!("one file: {:?}", message.attachments) };
    assert_eq!(meta.name, "notes.txt");
    assert_eq!(std::fs::read(&meta.path).unwrap(), notes, "kept byte for byte");
    assert!(w.carried(&meta.id) && w.durable(&meta.id), "carried into the project, kept durably");
    assert!(message.text.contains(&format!("Notes [file: notes.txt ({})](pill-att://{}) here", meta.id, meta.id)), "{}", message.text);
    assert!(!message.text.contains("pill-file://") && !message.text.contains("[[pill:file:"), "{}", message.text);

    let why = refused(w.plain_as(&w.local, "local-gone", &w.receiver, false, "[[pill:file::/srv/cut/notes.txt]] and [[pill:file::/srv/cut/gone.txt]]").await);
    assert!(why.contains("no such file"), "{why}");
    assert_eq!((w.reads(), w.kept(), w.waiting().await), (0, 1, waiting), "what it kept for it is let go, nothing sent");
    w.hub.stop().await;
}

/// #46708 (P2-1): a Sidebar Page sends `thread.send` as itself, never the
/// message that carries files (`SIDEBAR_PAGE_SENDS`): its words naming a
/// file inline are taken as words, the chip untouched, nothing read or
/// kept.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pages_plain_send_naming_a_file_inline_stays_words() {
    let w = world("plain-send-page").await;
    w.put("/workspace/shot.png", &png(9));
    w.put_on_machine("/a.png", &png(10));
    // A worker of the project publishes a View, pinned at once.
    let token = w.hub.tokens.for_thread(&w.local, T0).unwrap();
    let mut worker = Client::connect(&w.hub.config.socket, json!({ "kind": "thread", "token": token }));
    common::wait("the thread's token to be good", Duration::from_secs(10), || (worker.ask(json!({ "do": "read", "name": "hub.status", "args": {} }))["ok"] == true).then_some(()));
    let published = worker.ask(json!({ "do": "command", "name": "sidebar_page.upsert", "args": { "slug": "shots", "title": "Shots", "icon": "kanban", "html": PAGE } }));
    assert_eq!(published["ok"], true, "{published}");
    let said = published.to_string();
    let page = said.split("spg_").nth(1).map(|rest| format!("spg_{}", &rest[..26])).unwrap_or_else(|| panic!("no page in {said}"));
    let page = pill_proto::SidebarPageId::parse(&page).unwrap();

    let words = format!("See [[pill:file::/workspace/shot.png]] and [[pill:file:{}:/a.png]]", w.suite);
    let text = ThreadText { thread: w.receiver.clone(), text: words.clone(), mentions: Vec::new(), execution_target: None, draft: None };
    let by = Actor::Page { page: page.clone(), member: w.owner.clone() };
    w.hub.way.apply(Envelope::new("page-send", by, Command::ThreadSend(text))).await.expect("a page sends words");
    let (message, _) = w.last_message().await;
    assert!(matches!(&message.by, Actor::Page { page: from, .. } if from == &page), "{:?}", message.by);
    assert!(message.text.contains(&words), "the chips untouched: {}", message.text);
    assert!(!message.text.contains("pill-file://") && !message.text.contains("pill-att://"), "never converted: {}", message.text);
    assert!(message.attachments.is_empty());
    assert_eq!((w.reads(), w.machine_reads(), w.kept()), (0, 0, 0), "nothing read or kept for a page");
    w.hub.stop().await;
}

/// A View that passes the lint (as `sidebar_pages.rs` publishes).
const PAGE: &str = "<!doctype html><html><head><style>.u-page{padding:16px;color:var(--u-text)}.card{border-radius:12px}</style></head>\
<body><main class=\"u-page\"><h2>Shots</h2><div class=\"card\" id=\"rows\"></div></main>\
<script>const rows = await pill.call('wiki.index', {}); pill.ready();</script></body></html>";
