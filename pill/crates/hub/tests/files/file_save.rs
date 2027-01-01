//! Files saved into a thread's own folder (`attachment_save`,
//! `files_save_from_node`, `wiki_asset_save`, `deliverable_save`): the bytes
//! go from the hub or a machine to the thread's folder as `file.stat`, `file.stage` (at most
//! 1 MiB a chunk) and `file.commit`, the thread answered with the path,
//! size and SHA-256 alone; a save refused is refused before anything of the
//! file is read, and one given up part way is dropped. And native MCP
//! pictures: `attachment_picture`, `wiki_asset_read`, and
//! `deliverable_inspect` of a picture, give a node that says `tool_result_images` its bytes beside the text,
//! never in it.
//!
//! Run with `cargo test -p pill-hub --test files file_save::`.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::{now_ms, Client, Greeted, Scratch, StandIn};
use pill_hub::attachments::{keep_upload, Stores};
use pill_hub::deliverables::{BoxFut, ByteSourceError, DeliverableByteSource, WrittenBack};
use pill_proto::node_files::{FileCommitOutcome, FileMkdirReply, FileStageReply, FileStatReply, FileVersion};
use pill_proto::wire::{FileCommitResult, FileMkdirResult, FilePiece, FileStageResult, FileStagesAborted, FileStatResult, HubFrame, NodeFrame, ToolCallFrame, ToolResult, WriteAuthority, FILE_WRITE_FEATURE, TOOL_RESULT_IMAGES_FEATURE};
use pill_proto::{IdGen, NodeId, ThreadId};
use serde_json::{json, Value};
use sha2::Digest;

pub(super) const T0: i64 = 1_900_000_000_000;
const NODE_KEY: &str = "the-key-of-the-suite";
pub(super) const FOLDER: &str = "/srv/finance";
pub(super) const SOURCE: &str = "/srv/footage/take-1.bin";

pub(super) fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn version(bytes: &[u8]) -> FileVersion {
    FileVersion { sha256: sha(bytes), size: bytes.len() as u64, mtime_ns: 1, exists: !bytes.is_empty() }
}

/// Bytes no text reading takes for text.
pub(super) fn binary(len: usize) -> Vec<u8> {
    (0..len).map(|n| ((n * 7 + 3) % 256) as u8).collect()
}

/// The machine: one file to read (`source`, at [`SOURCE`] or any path),
/// saves staged and committed into `saved`, every order counted.
#[derive(Default)]
pub(super) struct Machine {
    pub(super) source: Vec<u8>,
    /// The size its pieces say, when it lies about it.
    pub(super) says_size: Option<u64>,
    /// From its n-th read on (counted over every read it was asked), the
    /// size its pieces say instead: a file that changes size part way.
    pub(super) resizes: Option<(usize, u64)>,
    /// Run just before the last chunk staged is answered (taken once):
    /// something that changes while the file comes, before its commit.
    pub(super) before_last_staged: Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>>,
    pub(super) reads: Vec<pill_proto::wire::ReadFile>,
    pub(super) stats: Vec<pill_proto::wire::FileStatOrder>,
    pub(super) stages: Vec<pill_proto::wire::FileStageOrder>,
    pub(super) commits: Vec<pill_proto::wire::FileCommitOrder>,
    pub(super) aborts: usize,
    pub(super) mkdirs: Vec<pill_proto::wire::FileMkdirOrder>,
    /// The path it resolves every file it is asked the version of to.
    pub(super) resolves: Option<String>,
    pub(super) saved: std::collections::HashMap<String, Vec<u8>>,
}

pub(super) fn serve_machine(mut node: StandIn, machine: Arc<Mutex<Machine>>) {
    tokio::spawn(async move {
        let mut staged: Vec<u8> = Vec::new();
        loop {
            let Ok(frame) = node.next(Duration::from_secs(600)).await else { return };
            match frame {
                HubFrame::CreateThread(create) => node.applied(&create.id).await,
                HubFrame::Settings(settings) => node.applied(&settings.id).await,
                HubFrame::Tools(tools) => node.applied(&tools.id).await,
                HubFrame::ReadFile(order) => {
                    let (bytes, says) = {
                        let mut held = machine.lock().unwrap();
                        held.reads.push(order.clone());
                        let says = match held.resizes {
                            Some((from, size)) if held.reads.len() >= from => Some(size),
                            _ => held.says_size,
                        };
                        (held.source.clone(), says)
                    };
                    let from = (order.offset as usize).min(bytes.len());
                    let to = (order.offset + order.length.unwrap_or(1 << 20)).min(bytes.len() as u64) as usize;
                    let piece = FilePiece {
                        id: order.id.clone(),
                        path: order.path.clone(),
                        offset: order.offset,
                        size: says.unwrap_or(bytes.len() as u64),
                        length: (to - from) as u64,
                        base64: Some(pill_hub::pictures::base64_encode(&bytes[from..to])),
                        ..FilePiece::default()
                    };
                    node.send(&NodeFrame::FilePiece(piece)).await;
                }
                HubFrame::FileStat(order) => {
                    machine.lock().unwrap().stats.push(order.clone());
                    let path = machine.lock().unwrap().resolves.clone().unwrap_or_else(|| order.args.path.clone());
                    let held = machine.lock().unwrap().saved.get(&path).cloned().unwrap_or_default();
                    let reply = FileStatReply { path, version: version(&held), writable: true, media_type: None, lease_epoch: Some(2) };
                    node.send(&NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(reply), error: None })).await;
                }
                HubFrame::FileMkdir(order) => {
                    machine.lock().unwrap().mkdirs.push(order.clone());
                    node.send(&NodeFrame::FileMkdirResult(FileMkdirResult { id: order.id, reply: Some(FileMkdirReply { path: order.args.path, created: true }), error: None })).await;
                }
                HubFrame::FileStage(order) => {
                    if order.args.token.is_none() {
                        staged.clear();
                    }
                    staged.extend(pill_hub::pictures::base64_decode(&order.args.base64).unwrap());
                    machine.lock().unwrap().stages.push(order.clone());
                    // A last chunk's hash is checked, as a node checks it.
                    if let Some(want) = &order.args.sha256 {
                        assert_eq!(want, &sha(&staged), "the whole file's hash, said with its last chunk");
                    }
                    let hook = if order.args.last { machine.lock().unwrap().before_last_staged.take() } else { None };
                    if let Some(hook) = hook {
                        hook.await;
                    }
                    let reply = FileStageReply { token: "a".repeat(32), received: staged.len() as u64, sha256: order.args.sha256.clone() };
                    node.send(&NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(reply), error: None })).await;
                }
                HubFrame::FileCommit(order) => {
                    let outcome = {
                        let mut held = machine.lock().unwrap();
                        held.commits.push(order.clone());
                        let path = order.args.path.clone();
                        let current = version(held.saved.get(&path).map_or(&[][..], Vec::as_slice));
                        // As a node does: only over the version named.
                        if order.args.expected_version.as_ref().is_some_and(|expected| !expected.same_content(&current)) {
                            FileCommitOutcome::Conflict { current }
                        } else {
                            let replaced = held.saved.insert(path, staged.clone()).is_some();
                            let snapshot_id = (replaced && !order.args.without_snapshot).then(|| "1-0123456789ab".to_owned());
                            FileCommitOutcome::Committed { new_version: version(&staged), snapshot_id, lease_epoch: order.lease_epoch }
                        }
                    };
                    node.send(&NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(outcome), error: None })).await;
                }
                HubFrame::FileAbortStages(order) => {
                    machine.lock().unwrap().aborts += 1;
                    node.send(&NodeFrame::FileStagesAborted(FileStagesAborted { id: order.id, aborted: 1, error: None })).await;
                }
                _ => {}
            }
        }
    });
}

pub(super) struct World {
    pub(super) _scratch: Scratch,
    pub(super) hub: pill_hub::Hub,
    pub(super) member: Client,
    pub(super) owner: pill_proto::MemberId,
    pub(super) node: NodeId,
    pub(super) machine: Arc<Mutex<Machine>>,
    pub(super) docs: String,
    /// Works in [`FOLDER`] on the suite.
    pub(super) agent: ThreadId,
    /// Runs on no machine.
    pub(super) elsewhere: ThreadId,
    pub(super) calls: u64,
}

/// A picture kept in `project`'s wiki, uploaded by the member: its id.
fn asset_in(member: &mut Client, project: &str, bytes: &[u8], filename: &str) -> String {
    let made = member.done("wiki.asset_upload", json!({ "project": project, "data_base64": pill_hub::pictures::base64_encode(bytes), "filename": filename }));
    made["output"]["id"].as_str().unwrap().to_owned()
}

/// A real PNG of noise (it hardly compresses), `width` by `height`.
pub(super) fn noise_png(width: u32, height: u32) -> Vec<u8> {
    let mut state = 0x2545_F491_u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).unwrap();
    for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let [r, g, b, _] = state.to_le_bytes();
        *pixel = [r, g, b, 255];
    }
    pixmap.encode_png().unwrap()
}

pub(super) const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 1 1\"><rect width=\"1\" height=\"1\"/></svg>";

/// `node` said its home folder is `home`.
pub(super) async fn said_home(hub: &pill_hub::Hub, node: &NodeId, home: &str) {
    let said = pill_proto::command::NodeReported { node: node.clone(), os: "macOS 27".into(), sandbox: None, capacity: None, threads_dir: None, home: Some(home.into()) };
    hub.record.hub(format!("home-said-{node}"), pill_proto::Command::HubNodeReported(said)).await.unwrap();
}

/// `node`'s place, once it said hello.
pub(super) fn place_of(member: &mut Client, node: &NodeId) -> Value {
    let places = member.get("rows", json!({ "kind": "place" }));
    places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).expect("its place")["row"]["id"].clone()
}

pub(super) async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let node: NodeId = IdGen::new().id(T0);
    member.done("node.pair", json!({ "id": node, "name": "the suite", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    let address = format!("ws://{}", hub.node_address());
    let stand_in = match StandIn::hello_full(&address, node.as_str(), NODE_KEY, None, false, &["durable_steer", FILE_WRITE_FEATURE]).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    for _ in 0..200 {
        if hub.nodes.outbox().connected(&node) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let machine = Arc::new(Mutex::new(Machine::default()));
    serve_machine(stand_in, machine.clone());
    let docs = member.created("project.create", json!({ "name": "Docs" }));
    let places = member.get("rows", json!({ "kind": "place" }));
    let suite = places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).expect("the suite's place")["row"]["id"].clone();
    let agent = member.created("thread.create", json!({ "project": docs, "title": "Gather the takes", "folder": FOLDER, "place": suite }));
    let elsewhere = member.created("thread.create", json!({ "project": docs, "title": "Look at the takes" }));
    let owner = pill_proto::MemberId::parse(&owner).unwrap();
    World { _scratch: scratch, hub, member, owner, node, machine, docs, agent: ThreadId::parse(&agent).unwrap(), elsewhere: ThreadId::parse(&elsewhere).unwrap(), calls: 0 }
}

impl World {
    pub(super) async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, String> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("save-call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => Err(why),
        }
    }

    /// A file kept and carried into the project, as one a message there
    /// carried: a thread of work there sends it.
    pub(super) fn keep(&self, bytes: &[u8], name: &str, mime: &str) -> pill_proto::AttachmentId {
        let stores = Stores::under(&self.hub.config.data);
        let id = keep_upload(&stores, bytes, Some(name), Some(mime), T0).unwrap().id;
        pill_hub::attachments::carry(&stores.uploads, &id, &self.docs.parse().unwrap());
        id
    }

    pub(super) fn orders(&self) -> (usize, usize, usize, usize) {
        let held = self.machine.lock().unwrap();
        (held.reads.len(), held.stats.len(), held.stages.len(), held.commits.len())
    }

    pub(super) fn aborts(&self) -> usize {
        self.machine.lock().unwrap().aborts
    }

    /// A kept file's deliverable in the project, registered by the member:
    /// its id.
    pub(super) fn artifact(&mut self, kept: &pill_proto::AttachmentId, name: &str) -> String {
        let made = self.member.done("deliverable.register", json!({ "project": self.docs, "name": name, "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": kept } }));
        made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned()
    }

    /// A picture kept in `project`'s wiki, uploaded by the member: its id.
    pub(super) fn asset(&mut self, project: &str, bytes: &[u8], filename: &str) -> String {
        asset_in(&mut self.member, project, bytes, filename)
    }

    /// Where the hub keeps a wiki picture of these bytes.
    pub(super) fn asset_file(&self, bytes: &[u8]) -> std::path::PathBuf {
        self.hub.config.data.join("wiki_assets").join(sha(bytes))
    }

    /// The suite's place.
    pub(super) fn suite(&mut self) -> Value {
        place_of(&mut self.member, &self.node)
    }

    pub(super) fn saved(&self, path: &str) -> Option<Vec<u8>> {
        self.machine.lock().unwrap().saved.get(path).cloned()
    }

    /// A thread of a role of its project's (one that only reads, or not),
    /// working in [`FOLDER`] on the suite: the role and the thread.
    pub(super) async fn in_role(&mut self, name: &str, reads_only: bool) -> (String, ThreadId) {
        let suite = self.suite();
        self.member.harness("a-harness");
        let role = self.member.created("role.create", json!({ "scope": { "kind": "project", "project": self.docs }, "name": name, "reads_only": reads_only, "harness": "a-harness" }));
        let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": format!("Work as {name}"), "project": self.docs, "role": role, "folder": FOLDER, "place": suite })).unwrap();
        create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
        let thread = match self.hub.record.apply(pill_proto::Envelope::new(format!("in-role-{name}"), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
            pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        (role, thread)
    }
}

/// A kept file of over 2 MiB is saved into the thread's folder in three
/// chunks of at most 1 MiB, its hash said with the last, committed under
/// the thread's own authority keeping what it replaced (a machine of the
/// owner's); the thread is answered with its path, size and SHA-256, never
/// its bytes. A file it may not send, or none, is refused as one not kept,
/// with nothing asked of the machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_file_is_saved_in_chunks_into_the_threads_folder() {
    let mut w = world("save-attachment").await;
    let bytes = binary((2 << 20) + 12_345);
    let id = w.keep(&bytes, "take.bin", "application/octet-stream");
    let agent = w.agent.clone();
    let saved = w.call(&agent, "attachment_save", json!({ "attachment": id, "to": "takes/take.bin" })).await.unwrap();
    let path = format!("{FOLDER}/takes/take.bin");
    assert_eq!(saved["path"], path.as_str(), "{saved}");
    assert_eq!(saved["bytes"], bytes.len() as u64);
    assert_eq!(saved["sha256"], sha(&bytes).as_str());
    assert_eq!(saved["attachment"], id.as_str());
    assert!(saved.get("bytes_b64").is_none() && !saved.to_string().contains(&pill_hub::pictures::base64_encode(&bytes[..64])), "never its bytes");
    assert_eq!(w.saved(&path).as_deref(), Some(bytes.as_slice()));
    {
        let held = w.machine.lock().unwrap();
        assert_eq!(held.stages.len(), 3, "three chunks of at most 1 MiB");
        assert!(held.stages.iter().all(|stage| pill_hub::pictures::base64_decode(&stage.args.base64).unwrap().len() as u64 <= pill_proto::node_files::STAGE_CHUNK_MOST));
        assert_eq!(held.stages.iter().filter(|stage| stage.args.last).count(), 1);
        let commit = held.commits.last().unwrap();
        assert!(!commit.args.without_snapshot, "a machine of the owner's keeps what it replaced");
        assert!(commit.args.expected_version.is_some(), "committed against the version it saw");
        assert_eq!(commit.actor, format!("thread:{agent}"));
        match &commit.authority {
            WriteAuthority::Scoped { roots, thread } => {
                assert_eq!((roots.as_slice(), thread.as_ref()), ([FOLDER.to_owned()].as_slice(), Some(&agent)));
            }
            other => panic!("the thread's own authority: {other:?}"),
        }
    }
    // Refused before the machine is asked: none kept by that id.
    let before = w.orders();
    let ghost: pill_proto::AttachmentId = IdGen::new().id(T0 + 9);
    let why = w.call(&agent, "attachment_save", json!({ "attachment": ghost, "to": "x.bin" })).await.unwrap_err();
    assert!(why.contains("no file is kept under that id"), "{why}");
    assert_eq!(w.orders(), before, "nothing asked of the machine");
    w.hub.stop().await;
}

/// A file on a machine of over 512 KiB (three pieces of 256 KiB) is staged
/// in one chunk of at most 1 MiB; an empty one is one empty last chunk. One
/// saved over itself is refused after its first piece, nothing staged; one
/// that says it is over 64 MiB is refused on its first piece, nothing
/// staged; one that changes size part way is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machines_file_is_saved_a_piece_at_a_time() {
    let mut w = world("save-from-node").await;
    let bytes = binary((512 << 10) + 4_321);
    w.machine.lock().unwrap().source = bytes.clone();
    let (agent, node) = (w.agent.clone(), w.node.clone());
    let saved = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "take-1.bin" })).await.unwrap();
    let path = format!("{FOLDER}/take-1.bin");
    assert_eq!((saved["path"].as_str(), saved["bytes"].as_u64(), saved["sha256"].as_str()), (Some(path.as_str()), Some(bytes.len() as u64), Some(sha(&bytes).as_str())), "{saved}");
    assert_eq!((saved["source_node"].as_str(), saved["source_path"].as_str()), (Some(node.as_str()), Some(SOURCE)));
    assert_eq!(w.saved(&path).as_deref(), Some(bytes.as_slice()));
    {
        let held = w.machine.lock().unwrap();
        assert_eq!(held.reads.len(), 3, "pieces of 256 KiB");
        assert!(held.reads.iter().all(|read| read.length == Some(pill_proto::NODE_READ_MOST)));
        assert_eq!(held.stages.len(), 1, "coalesced into one chunk");
    }

    // Empty: one empty last chunk.
    w.machine.lock().unwrap().source = Vec::new();
    let empty = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "empty.bin" })).await.unwrap();
    assert_eq!((empty["bytes"].as_u64(), empty["sha256"].as_str()), (Some(0), Some(sha(b"").as_str())), "{empty}");
    assert_eq!(w.machine.lock().unwrap().stages.last().map(|stage| (stage.args.base64.is_empty(), stage.args.last)), Some((true, true)));

    // Over itself, under `~` too once the machine said its home: refused
    // before anything is staged.
    w.machine.lock().unwrap().source = bytes.clone();
    said_home(&w.hub, &node, "/srv").await;
    let (_, _, stages, commits) = w.orders();
    for path in [format!("{FOLDER}/same.bin"), "~/finance/same.bin".to_owned()] {
        let why = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": path, "to": "same.bin" })).await.unwrap_err();
        assert!(why.contains("the file it would be saved from"), "{path}: {why}");
    }
    let (_, _, stages_after, commits_after) = w.orders();
    assert_eq!((stages_after, commits_after), (stages, commits), "nothing staged or committed");

    // Over 64 MiB, as its first piece says: nothing staged.
    w.machine.lock().unwrap().says_size = Some((64 << 20) + 1);
    let (_, _, stages, _) = w.orders();
    let why = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "huge.bin" })).await.unwrap_err();
    assert!(why.contains("at most 64 MiB"), "{why}");
    assert_eq!(w.orders().2, stages, "nothing staged");
    w.machine.lock().unwrap().says_size = None;

    // Its size changes part way, once its first chunk is staged (pieces
    // 1-4 the first chunk, 5-8 the second, read before the first is
    // staged; the ninth says another size): dropped, never committed.
    let long = binary(3 << 20);
    let ((reads, _, stages, commits), aborts) = (w.orders(), w.aborts());
    {
        let mut held = w.machine.lock().unwrap();
        held.source = long.clone();
        held.resizes = Some((reads + 9, long.len() as u64 + 1));
    }
    let why = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "changed.bin" })).await.unwrap_err();
    assert!(why.contains("the file changed while it was read"), "{why}");
    let ((reads_after, _, stages_after, commits_after), aborts_after) = (w.orders(), w.aborts());
    assert_eq!(reads_after - reads, 9, "read up to the piece that changed, no further");
    assert_eq!(stages_after - stages, 1, "its first chunk staged");
    assert_eq!((aborts_after - aborts, commits_after - commits), (1, 0), "dropped once, never committed");
    assert_eq!(w.saved(&format!("{FOLDER}/changed.bin")), None, "nothing saved");
    w.machine.lock().unwrap().resizes = None;
    w.hub.stop().await;
}

/// Refused before any byte is read, any version asked or anything staged:
/// a thread on no machine, an archived thread, and paths that climb out,
/// name a folder, start under `~`, carry a control character or name a
/// folder no one saves in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_refused_reads_nothing_of_the_file() {
    let mut w = world("save-refused").await;
    w.machine.lock().unwrap().source = binary(1000);
    let (agent, elsewhere, node) = (w.agent.clone(), w.elsewhere.clone(), w.node.clone());
    let id = w.keep(&binary(3000), "take.bin", "application/octet-stream");
    let before = w.orders();
    let why = w.call(&elsewhere, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "a.bin" })).await.unwrap_err();
    assert!(why.contains("runs on no machine"), "{why}");
    let why = w.call(&elsewhere, "attachment_save", json!({ "attachment": id, "to": "a.bin" })).await.unwrap_err();
    assert!(why.contains("runs on no machine"), "{why}");
    for bad in ["../a.bin", "out/", "~/a.bin", "a\u{7}b", ".git/config", ""] {
        let why = w.call(&agent, "files_save_from_node", json!({ "node": node, "path": SOURCE, "to": bad })).await.unwrap_err();
        assert!(!why.is_empty(), "{bad:?}");
    }
    assert_eq!(w.orders(), before, "nothing read, asked or staged");
    // Archived: nothing saved.
    w.member.done("thread.archive", json!({ "thread": agent }));
    let why = w.call(&agent, "attachment_save", json!({ "attachment": id, "to": "a.bin" })).await.unwrap_err();
    assert!(!why.is_empty());
    assert_eq!(w.orders(), before, "nothing read, asked or staged");
    w.hub.stop().await;
}

/// `deliverable_save`: a kept file's deliverable at its head, a machine's
/// file live (never over itself), an earlier revision named, and never
/// another deliverable's revision.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deliverables_file_is_saved_live_or_at_a_revision() {
    let mut w = world("save-deliverable").await;
    let agent = w.agent.clone();
    // A kept file's deliverable, its first revision the file itself.
    let first = binary(70_000);
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &first, Some("plan.bin"), Some("application/octet-stream"), T0).unwrap();
    let made = w.member.done("deliverable.register", json!({ "project": w.docs, "name": "plan.bin", "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": kept.id } }));
    let artifact = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let rev = w.member.done("deliverable.commit_revision", json!({ "deliverable": artifact, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it was" }));
    let rev1 = rev["output"]["deliverable"]["revision"].as_str().unwrap().to_owned();
    let saved = w.call(&agent, "deliverable_save", json!({ "deliverable": artifact, "to": "plan.bin" })).await.unwrap();
    assert_eq!((saved["revision"].as_str(), saved["sha256"].as_str(), saved["bytes"].as_u64()), (Some(rev1.as_str()), Some(sha(&first).as_str()), Some(first.len() as u64)), "{saved}");
    assert_eq!(w.saved(&format!("{FOLDER}/plan.bin")).as_deref(), Some(first.as_slice()));
    let named = w.call(&agent, "deliverable_save", json!({ "deliverable": artifact, "revision": rev1, "to": "plan-v1.bin" })).await.unwrap();
    assert_eq!(named["sha256"], sha(&first).as_str());
    // A kept file's deliverable with no revision yet: its own file, a
    // chunk of at most 1 MiB at a time.
    let unheaded_bytes = binary((1 << 20) + 5);
    let unheaded_kept = w.keep(&unheaded_bytes, "draft.bin", "application/octet-stream");
    let unheaded = w.artifact(&unheaded_kept, "draft.bin");
    let stages = w.orders().2;
    let saved = w.call(&agent, "deliverable_save", json!({ "deliverable": unheaded, "to": "draft.bin" })).await.unwrap();
    assert_eq!((saved["revision"].clone(), saved["sha256"].as_str(), saved["bytes"].as_u64()), (Value::Null, Some(sha(&unheaded_bytes).as_str()), Some(unheaded_bytes.len() as u64)), "{saved}");
    assert_eq!(w.orders().2 - stages, 2, "two chunks");
    assert_eq!(w.saved(&format!("{FOLDER}/draft.bin")).as_deref(), Some(unheaded_bytes.as_slice()));

    // A machine's file: read live, as `files_read_from_node` reads it.
    let live = binary(300_000);
    w.machine.lock().unwrap().source = live.clone();
    let made = w.member.done("deliverable.register", json!({ "project": w.docs, "name": "take.bin", "media_type": "application/octet-stream", "source": { "kind": "node", "node": w.node, "path": SOURCE } }));
    let on_node = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let saved = w.call(&agent, "deliverable_save", json!({ "deliverable": on_node, "to": "take.bin" })).await.unwrap();
    assert_eq!((saved["revision"].clone(), saved["sha256"].as_str()), (Value::Null, Some(sha(&live).as_str())), "{saved}");
    assert_eq!(w.machine.lock().unwrap().reads.last().map(|read| read.path.clone()).as_deref(), Some(SOURCE));

    // Another deliverable's revision: not one of this one's, nothing asked.
    let before = w.orders();
    let why = w.call(&agent, "deliverable_save", json!({ "deliverable": on_node, "revision": rev1, "to": "x.bin" })).await.unwrap_err();
    assert!(why.contains("not_found") || why.contains("is not one of"), "{why}");
    assert_eq!(w.orders(), before);
    w.hub.stop().await;
}

/// Another project's deliverable, a sealed one's or not, is saved by no
/// thread of this one's: refused word for word as one that is not there,
/// before anything is asked of any machine.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_projects_deliverable_is_saved_as_one_not_there() {
    let mut w = world("save-deliverable-walls").await;
    let agent = w.agent.clone();
    let other = w.member.created("project.create", json!({ "name": "Other" }));
    let client_a = w.member.created("project.create", json!({ "name": "Client A" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    let kept = w.keep(&binary(3000), "plan.bin", "application/octet-stream");
    let mut asked = vec![format!("del_{}", "0".repeat(26))];
    for project in [&other, &client_a] {
        pill_hub::attachments::carry(&Stores::under(&w.hub.config.data).uploads, &kept, &project.parse().unwrap());
        let made = w.member.done("deliverable.register", json!({ "project": project, "name": "plan.bin", "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": kept } }));
        asked.push(made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned());
    }
    let before = (w.orders(), w.aborts());
    for deliverable in asked {
        let why = w.call(&agent, "deliverable_save", json!({ "deliverable": deliverable, "to": "plan.bin" })).await.unwrap_err();
        let said: Value = serde_json::from_str(&why).unwrap_or_else(|err| panic!("{err}: {why}"));
        assert_eq!(said, json!({ "code": "not_found", "message": format!("deliverable {deliverable} is not there") }));
    }
    assert_eq!((w.orders(), w.aborts()), before, "nothing read, asked, staged, committed or dropped");
    w.hub.stop().await;
}

/// A source that gives a file whole alone, as one not kept as a file is
/// read, each read held at a gate: how many began, and how many may end.
struct HeldReads {
    bytes: Vec<u8>,
    began: std::sync::atomic::AtomicUsize,
    gate: tokio::sync::Semaphore,
}

impl HeldReads {
    fn began(&self) -> usize {
        self.began.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Waits until `reads` began.
    async fn until_began(&self, reads: usize) {
        for _ in 0..400 {
            if self.began() >= reads {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("{} reads began, not {reads}", self.began());
    }
}

impl DeliverableByteSource for HeldReads {
    fn read_source<'a>(&'a self, _: &'a pill_proto::Actor, _: &'a pill_proto::Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async {
            self.began.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.gate.acquire().await.expect("never closed").forget();
            Ok(self.bytes.clone())
        })
    }

    fn read_content<'a>(&'a self, actor: &'a pill_proto::Actor, deliverable: &'a pill_proto::Deliverable, _: &'a pill_proto::RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        self.read_source(actor, deliverable)
    }

    fn can_write(&self, _: &pill_proto::Deliverable) -> bool {
        false
    }

    fn write_back<'a>(&'a self, _: &'a pill_proto::Actor, _: &'a pill_proto::Deliverable, _: &'a [u8], _: &'a str, _: Option<&'a str>, _: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        Box::pin(async { Err(ByteSourceError::WriteBackendUnavailable) })
    }
}

/// Of `deliverable_save`s whose file is held whole, four are under way at
/// once and no more: a fifth reads nothing and answers nothing while they
/// are, begins once one of them is done, and every one is saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fifth_save_of_a_file_held_whole_waits_for_one_to_finish() {
    /// `file_save::WHOLE_SAVES_MOST`, the hub's own.
    const AT_ONCE: usize = 4;
    let mut w = world("save-whole-permits").await;
    let bytes = binary(3000);
    let kept = w.keep(&bytes, "plan.bin", "application/octet-stream");
    let deliverable = w.artifact(&kept, "plan.bin");
    let source = Arc::new(HeldReads { bytes: bytes.clone(), began: Default::default(), gate: tokio::sync::Semaphore::new(0) });
    w.hub.tools.deliverables().set_byte_source(source.clone());

    let mut saves = tokio::task::JoinSet::new();
    let save = |n: usize| {
        let (tools, agent, args) = (w.hub.tools.clone(), w.agent.clone(), json!({ "deliverable": deliverable, "to": format!("plan-{n}.bin") }));
        async move { Box::pin(tools.call_as_thread(&agent, &format!("whole-save-{n}"), "deliverable_save", args)).await }
    };
    for n in 1..=AT_ONCE {
        saves.spawn(save(n));
    }
    source.until_began(AT_ONCE).await;
    // The fifth, its folder looked at (the last thing before its permit)
    // and then given time to go on were it let.
    let looked = w.orders().1;
    saves.spawn(save(AT_ONCE + 1));
    for _ in 0..400 {
        if w.orders().1 > looked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(w.orders().1 > looked, "the fifth asked where it lands");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(source.began(), AT_ONCE, "the fifth reads nothing while four are held");
    assert!(saves.try_join_next().is_none(), "none answered yet");
    assert_eq!(w.orders().2, 0, "nothing staged");

    // One let go is saved, and its permit lets the fifth in; then the rest,
    // one at a time (the stand-in keeps one file's chunks).
    for done in 1..=AT_ONCE + 1 {
        source.gate.add_permits(1);
        let (content, error) = tokio::time::timeout(Duration::from_secs(30), saves.join_next()).await.expect("one saved").unwrap().unwrap();
        assert_eq!(error, None, "{content}");
        if done == 1 {
            source.until_began(AT_ONCE + 1).await;
        }
    }
    assert_eq!(source.began(), AT_ONCE + 1, "each file read once");
    for n in 1..=AT_ONCE + 1 {
        assert!(w.saved(&format!("{FOLDER}/plan-{n}.bin")).as_deref() == Some(bytes.as_slice()), "save {n}");
    }
    w.hub.stop().await;
}

/// Every save a thread may not make, by each of the four tools, refused
/// before anything is asked of any machine: no file read, no version
/// asked, nothing staged, committed or dropped. Each refused in its own
/// words (`said`: `deliverable_save`'s, `attachment_save`'s,
/// `files_save_from_node`'s and `wiki_asset_save`'s).
async fn refused_by_every_save(w: &mut World, thread: &ThreadId, deliverable: &str, kept: &pill_proto::AttachmentId, asset: &str, said: [&str; 4]) {
    let node = w.node.clone();
    let before = (w.orders(), w.aborts());
    for ((tool, args), said) in [
        ("deliverable_save", json!({ "deliverable": deliverable, "to": "plan.bin" })),
        ("attachment_save", json!({ "attachment": kept, "to": "take.bin" })),
        ("files_save_from_node", json!({ "node": node, "path": SOURCE, "to": "take-1.bin" })),
        ("wiki_asset_save", json!({ "asset": asset, "to": "logo.svg" })),
    ]
    .into_iter()
    .zip(said)
    {
        let why = w.call(thread, tool, args).await.unwrap_err();
        assert!(!said.is_empty() && why.contains(said), "{tool}: {why}");
        assert_eq!((w.orders(), w.aborts()), before, "{tool}: nothing read, asked, staged, committed or dropped");
    }
}

/// A thread whose role only reads, and one in an Isolated VM, save
/// nothing by any of the four tools: refused before any byte is read,
/// each in its own words (a reader by what a save is to one that only
/// reads, a thread in an Isolated VM by where it runs, a deliverable of its
/// own project's included).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_or_a_thread_in_an_isolated_vm_saves_nothing() {
    /// Said by the one check every tool call passes (`Tools::dispatch`),
    /// before the tool itself looks at what it was given.
    const IN_VM: &str = "is refused to a thread in an isolated VM";
    use pill_hub::tools::SAVE_READS_ONLY_REFUSED;
    let mut w = world("save-reader-vm").await;
    w.machine.lock().unwrap().source = binary(4000);
    let kept = w.keep(&binary(3000), "take.bin", "application/octet-stream");
    let deliverable = w.artifact(&kept, "plan.bin");
    let docs = w.docs.clone();
    let logo = w.asset(&docs, SVG, "logo.svg");

    // Its role only reads: on the suite, in the folder, all the same.
    let (_, reader) = w.in_role("Reader", true).await;
    refused_by_every_save(&mut w, &reader, &deliverable, &kept, &logo, [SAVE_READS_ONLY_REFUSED; 4]).await;
    // It sees the picture it may not save.
    let seen = w.call(&reader, "wiki_asset_read", json!({ "asset": logo })).await.unwrap();
    assert_eq!((&seen["id"], &seen["media_type"]), (&json!(logo), &json!("image/svg+xml")), "{seen}");

    // In an Isolated VM on a machine that runs them: its project's runs go
    // there.
    let rack: NodeId = IdGen::new().id(T0 + 2);
    w.member.done("node.pair", json!({ "id": rack, "name": "the rack", "public_key": pill_hub::keys::digest("rack-key") }));
    let address = format!("ws://{}", w.hub.node_address());
    let Greeted::Welcomed(mut on_rack, _) = StandIn::hello_full(&address, rack.as_str(), "rack-key", None, false, &["durable_steer", "microvm", FILE_WRITE_FEATURE]).await else { panic!("not welcomed") };
    on_rack.send(&NodeFrame::Vm(pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() })).await;
    let mut ready = false;
    for _ in 0..200 {
        let places = w.member.get("read", json!({ "name": "places.list" }));
        if places["machines"].as_array().is_some_and(|machines| machines.iter().any(|m| m["id"] == rack.as_str() && m["microvm"]["available"] == true)) {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ready, "the rack's Isolated VM, said available");
    let rack_machine = Arc::new(Mutex::new(Machine::default()));
    serve_machine(on_rack, rack_machine.clone());
    let isolated = w.member.created("project.create", json!({ "name": "Isolated" }));
    w.member.done("project.set_target", json!({ "project": isolated, "target": format!("vm:{rack}") }));
    let in_vm = ThreadId::parse(&w.member.created("thread.create", json!({ "project": isolated, "title": "Cut the takes", "folder": FOLDER }))).unwrap();
    // Carried there too, and a deliverable of its own project's: refused
    // for where it runs, not for what it sees.
    pill_hub::attachments::carry(&Stores::under(&w.hub.config.data).uploads, &kept, &isolated.parse().unwrap());
    let made = w.member.done("deliverable.register", json!({ "project": isolated, "name": "cut.bin", "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": kept } }));
    let its_own = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    // Its own, which it may see: refused all the same.
    let its_logo = w.asset(&isolated, SVG, "cut.svg");
    refused_by_every_save(&mut w, &in_vm, &its_own, &kept, &its_logo, [IN_VM, IN_VM, IN_VM, IN_VM]).await;
    // Its project's picture it sees all the same: the hub's to give, no
    // machine's.
    let seen = w.call(&in_vm, "wiki_asset_read", json!({ "asset": its_logo })).await.unwrap();
    assert_eq!(seen["id"], json!(its_logo), "{seen}");
    // Another project's deliverable: the same words, so nothing says
    // whether it exists.
    let why = w.call(&in_vm, "deliverable_save", json!({ "deliverable": deliverable, "to": "plan.bin" })).await.unwrap_err();
    let own = w.call(&in_vm, "deliverable_save", json!({ "deliverable": its_own, "to": "plan.bin" })).await.unwrap_err();
    assert_eq!(why, "`deliverable_save` is refused to a thread in an isolated VM: it acts on a machine outside it. Ask your project's Hive (or the member)");
    assert_eq!(why, own);
    {
        let held = rack_machine.lock().unwrap();
        assert_eq!((held.reads.len(), held.stats.len(), held.stages.len(), held.commits.len(), held.aborts), (0, 0, 0, 0, 0), "nothing asked of the VM's machine");
    }
    w.hub.stop().await;
}

/// A thread on a machine whose pill.dev is from before saving files (no
/// `file_write`) saves nothing there by any of the four tools: refused
/// before anything is asked of it, or of the machine the file is on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_on_a_machine_from_before_saving_files_saves_nothing() {
    let mut w = world("save-legacy-machine").await;
    w.machine.lock().unwrap().source = binary(4000);
    let kept = w.keep(&binary(3000), "take.bin", "application/octet-stream");
    let deliverable = w.artifact(&kept, "plan.bin");
    let docs = w.docs.clone();
    let logo = w.asset(&docs, SVG, "logo.svg");
    let old: NodeId = IdGen::new().id(T0 + 1);
    w.member.done("node.pair", json!({ "id": old, "name": "the old one", "public_key": pill_hub::keys::digest("old-key") }));
    let address = format!("ws://{}", w.hub.node_address());
    let Greeted::Welcomed(stand_in, _) = StandIn::hello_full(&address, old.as_str(), "old-key", None, false, &["durable_steer"]).await else { panic!("not welcomed") };
    for _ in 0..200 {
        if w.hub.nodes.outbox().connected(&old) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let old_machine = Arc::new(Mutex::new(Machine::default()));
    serve_machine(stand_in, old_machine.clone());
    let place = place_of(&mut w.member, &old);
    let on_old = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": "Gather on the old one", "folder": FOLDER, "place": place }))).unwrap();
    refused_by_every_save(&mut w, &on_old, &deliverable, &kept, &logo, [pill_hub::file_save::MACHINE_OLD; 4]).await;
    {
        let held = old_machine.lock().unwrap();
        assert_eq!((held.reads.len(), held.stats.len(), held.stages.len(), held.commits.len(), held.aborts), (0, 0, 0, 0, 0), "nothing asked of the old one");
    }
    w.hub.stop().await;
}

/// A save that fails once its first chunks are staged is dropped on its
/// machine and never committed: a kept file's deliverable whose file no
/// longer holds the bytes its revision names (changed on the hub's disk
/// after it was committed) is staged a chunk at a time, its hash held to
/// the revision's just before the commit, and refused as an integrity
/// mismatch naming the record's hash alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_that_fails_after_it_is_staged_is_dropped_never_committed() {
    let mut w = world("save-post-stage").await;
    let agent = w.agent.clone();
    let first = binary((2 << 20) + 99);
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &first, Some("plan.bin"), Some("application/octet-stream"), T0).unwrap();
    let deliverable = w.artifact(&kept.id, "plan.bin");
    w.member.done("deliverable.commit_revision", json!({ "deliverable": deliverable, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it was" }));
    // Its kept file changed since: the same size, other bytes.
    let other: Vec<u8> = first.iter().map(|b| b.wrapping_add(1)).collect();
    std::fs::write(&kept.path, &other).unwrap();
    let before = w.orders();
    let why = w.call(&agent, "deliverable_save", json!({ "deliverable": deliverable, "to": "plan.bin" })).await.unwrap_err();
    assert!(why.contains("integrity_mismatch") && why.contains(&kept.sha256), "{why}");
    assert!(!why.contains(&sha(&other)), "the record's hash alone, never the file's: {why}");
    let (_, stats, stages, commits) = w.orders();
    assert_eq!(stats, before.1 + 1, "its version asked once");
    assert_eq!(stages - before.2, 3, "staged a chunk at a time, never held whole");
    assert_eq!((w.aborts(), commits - before.3), (1, 0), "dropped once, never committed");
    assert_eq!(w.saved(&format!("{FOLDER}/plan.bin")), None);
    w.hub.stop().await;
}

/// `wiki_asset_save`: a picture its project's wiki keeps, by its id or its
/// link, a PNG and an SVG alike, saved whole into the thread's folder, the
/// thread answered with what it is and where, never its bytes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_picture_is_saved_into_the_threads_folder() {
    let mut w = world("save-wiki-asset").await;
    let (agent, docs) = (w.agent.clone(), w.docs.clone());
    let png = noise_png(700, 700);
    let shot = w.asset(&docs, &png, "shot.png");
    let saved = w.call(&agent, "wiki_asset_save", json!({ "asset": shot, "to": "shots/shot.png" })).await.unwrap();
    let path = format!("{FOLDER}/shots/shot.png");
    assert_eq!(saved, json!({ "asset": shot, "uri": format!("pill-wiki-asset://{shot}"), "filename": "shot.png", "media_type": "image/png", "path": path, "bytes": png.len(), "sha256": sha(&png) }));
    assert_eq!(w.saved(&path).as_deref(), Some(png.as_slice()));
    {
        let held = w.machine.lock().unwrap();
        assert_eq!(held.stages.len(), png.len().div_ceil(pill_proto::node_files::STAGE_CHUNK_MOST as usize), "at most 1 MiB a chunk");
        assert!(held.stages.len() > 1 && held.reads.is_empty());
        match &held.commits.last().unwrap().authority {
            WriteAuthority::Scoped { roots, thread } => assert_eq!((roots.as_slice(), thread.as_ref()), ([FOLDER.to_owned()].as_slice(), Some(&agent))),
            other => panic!("the thread's own authority: {other:?}"),
        }
    }
    // An SVG by its link, its project named; by a worker of a role too.
    let logo = w.asset(&docs, SVG, "logo.svg");
    let (_, worker) = w.in_role("Designer", false).await;
    let saved = w.call(&worker, "wiki_asset_save", json!({ "asset": format!("pill-wiki-asset://{logo}"), "project": docs, "to": "logo.svg" })).await.unwrap();
    assert_eq!((&saved["asset"], &saved["media_type"], &saved["sha256"]), (&json!(logo), &json!("image/svg+xml"), &json!(sha(SVG))), "{saved}");
    assert_eq!(w.saved(&format!("{FOLDER}/logo.svg")).as_deref(), Some(SVG));
    // An argument it does not take is its shape's error.
    let why = w.call(&agent, "wiki_asset_save", json!({ "asset": logo, "to": "x.svg", "max_px": 64 })).await.unwrap_err();
    assert!(why.contains("max_px"), "{why}");
    w.hub.stop().await;
}

/// What a thread may not read of a wiki it may not save, refused before
/// anything is asked of its machine: another project's picture and a
/// sealed one's in the very words of one that is not there, their projects
/// named or not; a contact's wiki; and, for a contact's conversation, any
/// picture at all, by its tools and past them. `wiki_asset_read` holds each
/// the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_picture_out_of_reach_is_neither_seen_nor_saved() {
    let mut w = world("save-wiki-walls").await;
    let (agent, docs) = (w.agent.clone(), w.docs.clone());
    let logo = w.asset(&docs, SVG, "logo.svg");
    let other = w.member.created("project.create", json!({ "name": "Other" }));
    let client_a = w.member.created("project.create", json!({ "name": "Client A" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "A", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": client_a, "compartment": sealed }));
    // The very bytes its own wiki keeps, in each: still not its to read.
    let theirs = w.asset(&other, SVG, "theirs.svg");
    let secret = w.asset(&client_a, SVG, "secret.svg");
    let customer = w.member.created("contact.add", json!({ "name": "A customer" }));
    let nowhere = format!("was_{}", "0".repeat(26));
    let (before, aborts) = (w.orders(), w.aborts());
    for tool in ["wiki_asset_read", "wiki_asset_save"] {
        let args = |asset: &str, named: Option<(&str, &str)>| {
            let mut args = json!({ "asset": asset });
            if tool == "wiki_asset_save" {
                args["to"] = json!("out.svg");
            }
            if let Some((key, id)) = named {
                args[key] = json!(id);
            }
            args
        };
        let none = w.call(&agent, tool, args(&nowhere, None)).await.unwrap_err().replace(&nowhere, "<asset>");
        assert!(none.contains("keeps no asset"), "{tool}: {none}");
        for asset in [&theirs, &secret] {
            let why = w.call(&agent, tool, args(asset, None)).await.unwrap_err();
            assert_eq!(why.replace(asset.as_str(), "<asset>"), none, "{tool}: as one not there");
        }
        for (asset, project) in [(&theirs, &other), (&secret, &client_a)] {
            assert!(w.call(&agent, tool, args(asset, Some(("project", project.as_str())))).await.is_err(), "{tool}: another project's wiki named");
        }
        assert!(w.call(&agent, tool, args(&logo, Some(("contact", customer.as_str())))).await.is_err(), "{tool}: a contact's wiki named");
    }

    // A contact's conversation in the project, held by the Assistant (tagged)
    // or only opened by their channel (untagged): refused as one by its
    // tools, and past their list by what each does itself, its project's
    // picture and the contact's own alike.
    let made = w.member.done("wiki.asset_upload", json!({ "contact": customer, "data_base64": pill_hub::pictures::base64_encode(SVG), "filename": "hers.svg" }));
    let hers = made["output"]["id"].as_str().unwrap().to_owned();
    let suite = w.suite();
    for tagged in [true, false] {
        let chat = w.member.created("thread.create", json!({ "project": docs, "title": "Customer chat", "folder": FOLDER, "place": suite }));
        let key = chat.clone();
        let mut row = w.hub.record.read(move |store| store.find::<pill_proto::Thread>(&key)).await.unwrap().unwrap();
        row.origin = pill_proto::ThreadOrigin::Channel { channel: "WhatsApp".into(), contact: customer.parse().unwrap() };
        if tagged {
            row.assistant = Some(serde_json::from_value(json!({ "session_context": "message_assistant", "contact_id": customer, "contact_name": "A customer", "contact_tier": "trusted", "line": "WhatsApp" })).unwrap());
        }
        let raw = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
        raw.busy_timeout(Duration::from_secs(10)).unwrap();
        raw.execute("UPDATE r_thread SET body = ?2 WHERE id = ?1", rusqlite::params![chat, serde_json::to_string(&row).unwrap()]).unwrap();
        let chat = ThreadId::parse(&chat).unwrap();
        let actor = pill_proto::Actor::Thread { thread: chat.clone() };
        // The record itself would give it the contact's picture: only the
        // check of whose conversation it is stands between.
        let (who, asked) = (actor.clone(), pill_proto::WikiAssetReadArgs { asset: hers.clone(), ..Default::default() });
        let given = w.hub.record.read(move |store| store.wiki_asset(&who, &asked)).await.expect("the contact's own picture, by the record alone");
        assert_eq!(given.id.as_str(), hers);
        for (asset, named) in [(&hers, None), (&hers, Some(("contact", &customer))), (&logo, None), (&logo, Some(("project", &docs)))] {
            let mut read = json!({ "asset": asset });
            if let Some((key, id)) = named {
                read[key] = json!(id);
            }
            let mut save = read.clone();
            save["to"] = json!("out.svg");
            assert!(w.call(&chat, "wiki_asset_read", read.clone()).await.is_err(), "tagged {tagged}: {read}");
            assert!(w.call(&chat, "wiki_asset_save", save.clone()).await.is_err(), "tagged {tagged}: {save}");
            let (_, why, _) = Box::pin(pill_hub::file_save::call(&w.hub.way, &chat, "wiki_asset_save", &save)).await;
            assert_eq!(why.as_deref(), Some("`wiki.asset_save` is refused to a contact's conversation"), "tagged {tagged}: {save}");
            let with = pill_hub::registry::ReadWith { now: T0, transcripts: None, past: None, places: None, way: Some(w.hub.way.as_ref()), stores: None, decider: None, outbox: None, shown: pill_proto::Shown::Unsaid };
            let why = Box::pin(pill_hub::board::read(&w.hub.record, &with, &actor, "wiki.asset_read", read.clone())).await.unwrap_err();
            assert_eq!(why, "`wiki.asset_read` is refused to a contact's conversation", "tagged {tagged}: {read}");
        }
        // Nor any other save into its folder: a machine's file, which no
        // such check comes before, is refused by where it would land.
        let node = w.node.clone();
        let (_, why, _) = Box::pin(pill_hub::file_save::call(&w.hub.way, &chat, "files_save_from_node", &json!({ "node": node, "path": SOURCE, "to": "take.bin" }))).await;
        assert_eq!(why.as_deref(), Some("this conversation saves no files"), "tagged {tagged}");
    }
    assert_eq!((w.orders(), w.aborts()), (before, aborts), "nothing read, asked, staged, committed or dropped");
    w.hub.stop().await;
}

/// A wiki's picture whose file changed on the hub's disk is no longer
/// kept: other bytes of the same kind, one grown past the largest picture
/// kept, another kind's or none are neither shown (never as the picture the
/// record names) nor saved, and nothing is staged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_picture_changed_on_disk_is_neither_shown_nor_saved() {
    let mut w = world("save-wiki-corrupt").await;
    let (agent, docs) = (w.agent.clone(), w.docs.clone());
    let png = noise_png(700, 700);
    let shot = w.asset(&docs, &png, "shot.png");
    let file = w.asset_file(&png);
    let mut other = png.clone();
    let last = other.len() - 20;
    other[last] ^= 0xff;
    let mut grown = png.clone();
    grown.resize(pill_proto::WIKI_ASSET_RASTER_MOST as usize + 1, 0);
    let (before, aborts) = (w.orders(), w.aborts());
    let not_kept = format!("the picture of `{shot}` is no longer kept");
    for changed in [Some(other.as_slice()), Some(&grown), Some(b"<html>not a picture</html>"), None] {
        match changed {
            Some(bytes) => std::fs::write(&file, bytes).unwrap(),
            None => std::fs::remove_file(&file).unwrap(),
        }
        let size = changed.map(<[u8]>::len);
        for (tool, args) in [
            ("wiki_asset_save", json!({ "asset": shot, "to": "shot.png" })),
            ("wiki_asset_read", json!({ "asset": shot })),
            ("wiki_asset_read", json!({ "asset": shot, "max_px": 64 })),
        ] {
            assert_eq!(w.call(&agent, tool, args).await.unwrap_err(), not_kept, "{tool}, {size:?} bytes");
        }
    }
    let after = w.orders();
    assert_eq!((after.0, after.2, after.3, w.aborts()), (before.0, before.2, before.3, aborts), "nothing read, staged, committed or dropped");
    assert_eq!(w.saved(&format!("{FOLDER}/shot.png")), None);
    // As it was kept: saved again.
    std::fs::write(&file, &png).unwrap();
    assert_eq!(w.call(&agent, "wiki_asset_save", json!({ "asset": shot, "to": "shot.png" })).await.unwrap()["sha256"], json!(sha(&png)));
    w.hub.stop().await;
}

/// A thread whose role is made one that only reads while its file comes
/// saves nothing: let call the save, every chunk staged, its folder looked
/// at again just before the commit finds it a reader, and the stage is
/// dropped, never committed. Its next save is refused before anything is
/// read, as any reader's is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_made_a_reader_while_its_file_comes_saves_nothing() {
    let mut w = world("save-made-reader").await;
    let bytes = binary((1 << 20) + 777);
    let kept = w.keep(&bytes, "take.bin", "application/octet-stream");
    let (role, writer) = w.in_role("Cutter", false).await;
    // Its role writes: saved as the agent's would be.
    let saved = w.call(&writer, "attachment_save", json!({ "attachment": kept, "to": "first.bin" })).await.unwrap();
    assert_eq!(saved["sha256"], sha(&bytes).as_str(), "{saved}");

    // Made a reader as its last chunk is staged, before the commit.
    let (record, owner) = (w.hub.record.clone(), w.owner.clone());
    let update: pill_proto::command::RoleUpdate = serde_json::from_value(json!({ "role": role, "reads_only": true })).unwrap();
    w.machine.lock().unwrap().before_last_staged = Some(Box::pin(async move {
        record.apply(pill_proto::Envelope::new("made-reader", pill_proto::Actor::Member { member: owner }, pill_proto::Command::RoleUpdate(update))).await.expect("the role made one that only reads");
    }));
    let ((reads, stats, stages, commits), aborts) = (w.orders(), w.aborts());
    let why = w.call(&writer, "attachment_save", json!({ "attachment": kept, "to": "second.bin" })).await.unwrap_err();
    assert!(why.contains(pill_hub::file_save::READS_ONLY), "looked at again before the commit: {why}");
    assert!(w.machine.lock().unwrap().before_last_staged.is_none(), "made a reader mid-save");
    let ((reads_after, stats_after, stages_after, commits_after), aborts_after) = (w.orders(), w.aborts());
    assert_eq!((reads_after, stats_after - stats, stages_after - stages), (reads, 1, 2), "its version asked, both chunks staged");
    assert_eq!((aborts_after - aborts, commits_after - commits), (1, 0), "dropped once, never committed");
    assert_eq!(w.saved(&format!("{FOLDER}/second.bin")), None, "nothing saved");

    // A reader now: refused before anything is asked.
    let before = (w.orders(), w.aborts());
    let why = w.call(&writer, "attachment_save", json!({ "attachment": kept, "to": "third.bin" })).await.unwrap_err();
    assert_eq!(why, pill_hub::tools::SAVE_READS_ONLY_REFUSED);
    assert_eq!((w.orders(), w.aborts()), before, "nothing read, asked, staged, committed or dropped");
    w.hub.stop().await;
}

/// `files_save_from_node` from the hub's own kept files (`node: "hub"`),
/// read through the walls a thread's read of them is held to: one carried
/// into its project is saved, answered with the path as asked, never
/// where else the hub keeps it; one it may not use is refused, nothing
/// staged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_save_from_the_hubs_kept_files_names_the_path_as_asked() {
    let mut w = world("save-from-hub").await;
    let agent = w.agent.clone();
    let bytes = binary(300_000);
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &bytes, Some("take.bin"), Some("application/octet-stream"), T0).unwrap();
    pill_hub::attachments::carry(&stores.uploads, &kept.id, &w.docs.parse().unwrap());
    let asked = std::fs::canonicalize(&kept.path).unwrap().to_string_lossy().into_owned();
    let saved = w.call(&agent, "files_save_from_node", json!({ "node": "hub", "path": asked, "to": "take.bin" })).await.unwrap();
    let path = format!("{FOLDER}/take.bin");
    assert_eq!((saved["source_node"].as_str(), saved["source_path"].as_str()), (Some("hub"), Some(asked.as_str())), "{saved}");
    assert_eq!((saved["path"].as_str(), saved["sha256"].as_str()), (Some(path.as_str()), Some(sha(&bytes).as_str())), "{saved}");
    let data = std::fs::canonicalize(&w.hub.config.data).unwrap().to_string_lossy().into_owned();
    let mut rest = saved.clone();
    rest.as_object_mut().unwrap().remove("source_path");
    assert!(!rest.to_string().contains(&data), "no other path of the hub's: {saved}");
    assert_eq!(w.saved(&path).as_deref(), Some(bytes.as_slice()));
    assert_eq!(w.orders().0, 0, "read on the hub, nothing of a machine's");

    // One not carried into its project: refused as one not there.
    let walled = keep_upload(&stores, &binary(5000), Some("other.bin"), Some("application/octet-stream"), T0).unwrap();
    let elsewhere = std::fs::canonicalize(&walled.path).unwrap().to_string_lossy().into_owned();
    let ((reads, _, stages, commits), aborts) = (w.orders(), w.aborts());
    let why = w.call(&agent, "files_save_from_node", json!({ "node": "hub", "path": elsewhere, "to": "other.bin" })).await.unwrap_err();
    assert!(!why.is_empty());
    let ((reads_after, _, stages_after, commits_after), aborts_after) = (w.orders(), w.aborts());
    assert_eq!((reads_after, stages_after, commits_after, aborts_after), (reads, stages, commits, aborts), "nothing read of a machine's, staged, committed or dropped");
    assert_eq!(w.saved(&format!("{FOLDER}/other.bin")), None);
    w.hub.stop().await;
}

/// The smallest PNG there is: one transparent pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
];

async fn tool_call(node: &mut StandIn, n: &str, thread: &ThreadId, tool: &str, arguments: Value) -> ToolResult {
    node.send(&NodeFrame::ToolCall(ToolCallFrame { call: n.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })).await;
    node.until("the tool's result", |frame| match frame {
        HubFrame::ToolResult(result) if result.call == n => Some(result.clone()),
        _ => None,
    })
    .await
}

/// Sends a thread a message and takes the turn it starts on `node`.
async fn running(member: &mut Client, node: &mut StandIn, thread: &ThreadId) {
    member.done("thread.send", json!({ "thread": thread, "text": "Look at it" }));
    let turn = node
        .until("its turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(common::mark_piece(thread, 1, common::started()))).await;
    node.until("the start, acknowledged", |frame| common::acked(frame, thread, 1)).await;
}

/// A node that says `tool_result_images` gets `attachment_picture`'s bytes,
/// and those of a picture `deliverable_inspect` reads (for a thread that
/// only reads too), beside the text, by name (the full surface, where it is listed), the
/// text left without `bytes_b64`; a node from before gets the JSON as ever,
/// its bytes in it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_goes_beside_the_text_to_a_node_that_shows_it() {
    pictures_beside_the_text("save-native-images", true).await;
}

/// The same through `tool_run` (the tiered surface, where the picture tool
/// is found, not listed): the call is the tool it names, and so is its
/// answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_picture_through_tool_run_goes_beside_the_text_too() {
    pictures_beside_the_text("save-native-images-run", false).await;
}

async fn pictures_beside_the_text(name: &str, full: bool) {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(now_ms()));
    let mut config = pill_hub::Config::at(&data);
    if full {
        config.tool_surface = pill_hub::ToolSurfaces::all(pill_hub::ToolSurface::Full);
    }
    config.tick_ms = 50;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let (new_id, old_id): (NodeId, NodeId) = (IdGen::new().id(1), IdGen::new().id(2));
    member.done("node.pair", json!({ "id": new_id, "name": "the new one", "public_key": pill_hub::keys::digest("new-key") }));
    member.done("node.pair", json!({ "id": old_id, "name": "the old one", "public_key": pill_hub::keys::digest("old-key") }));
    let address = format!("ws://{}", hub.node_address());
    let Greeted::Welcomed(mut new_node, _) = StandIn::hello_full(&address, new_id.as_str(), "new-key", None, false, &["durable_steer", TOOL_RESULT_IMAGES_FEATURE]).await else { panic!("not welcomed") };
    let Greeted::Welcomed(mut old_node, _) = StandIn::hello_full(&address, old_id.as_str(), "old-key", None, false, &["durable_steer"]).await else { panic!("not welcomed") };
    let places = member.get("rows", json!({ "kind": "place" }));
    let place_of = |node: &NodeId| places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).expect("its place")["row"]["id"].clone();
    member.harness("a-harness");
    let (project, _) = member.project_with("Pictures", json!({ "harness": "a-harness" }));
    let on_new = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Look", "place": place_of(&new_id) }))).unwrap();
    let on_old = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Look too", "place": place_of(&old_id) }))).unwrap();
    // One that only reads, on the new one.
    let role = member.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Only look", "project": project, "role": role, "place": place_of(&new_id) })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let reader = match hub.record.apply(pill_proto::Envelope::new("pictures-reader", pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    // Each run by its node: a turn sent there.
    running(&mut member, &mut new_node, &on_new).await;
    running(&mut member, &mut new_node, &reader).await;
    running(&mut member, &mut old_node, &on_old).await;
    let stores = Stores::under(&hub.config.data);
    let picture = keep_upload(&stores, PIXEL, Some("pixel.png"), Some("image/png"), now_ms()).unwrap().id;
    // Carried into the project, as a message there carries it.
    pill_hub::attachments::carry(&stores.uploads, &picture, &project.parse().unwrap());
    let b64 = pill_hub::pictures::base64_encode(PIXEL);
    let (tool, args) = if full { ("attachment_picture", json!({ "attachment": picture })) } else { ("tool_run", json!({ "name": "attachment_picture", "args": { "attachment": picture } })) };

    let got = tool_call(&mut new_node, "p1", &on_new, tool, args.clone()).await;
    assert_eq!(got.error, None, "{got:?}");
    assert_eq!(got.images.len(), 1, "{got:?}");
    assert_eq!((got.images[0].media_type.as_str(), got.images[0].data.as_str()), ("image/png", b64.as_str()));
    let text: Value = serde_json::from_str(&got.content).unwrap();
    assert!(text.get("bytes_b64").is_none(), "{text}");
    assert_eq!(text["media_type"], "image/png");

    let got = tool_call(&mut old_node, "p2", &on_old, tool, args).await;
    assert_eq!(got.error, None, "{got:?}");
    assert!(got.images.is_empty(), "a node from before: {got:?}");
    let text: Value = serde_json::from_str(&got.content).unwrap();
    assert_eq!(text["bytes_b64"], b64.as_str());

    // The same picture as a deliverable, registered as no picture at all:
    // told by its bytes.
    let made = member.done("deliverable.register", json!({ "project": project, "name": "pixel.png", "media_type": "application/octet-stream", "source": { "kind": "artifact", "attachment": picture } }));
    let deliverable = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let inspect = json!({ "deliverable": deliverable });
    let (tool, args) = if full { ("deliverable_inspect", inspect) } else { ("tool_run", json!({ "name": "deliverable_inspect", "args": inspect })) };
    for (n, thread) in [("d1", &on_new), ("d2", &reader)] {
        let got = tool_call(&mut new_node, n, thread, tool, args.clone()).await;
        assert_eq!(got.error, None, "{got:?}");
        assert_eq!(got.images.len(), 1, "{got:?}");
        assert_eq!((got.images[0].media_type.as_str(), got.images[0].data.as_str()), ("image/png", b64.as_str()));
        let text: Value = serde_json::from_str(&got.content).unwrap();
        assert!(text.get("bytes_b64").is_none(), "{text}");
        assert_eq!((&text["deliverable"], &text["kind"], &text["media_type"], &text["width"]), (&json!(deliverable), &json!("image"), &json!("image/png"), &json!(1)), "{text}");
    }
    let got = tool_call(&mut old_node, "d3", &on_old, tool, args).await;
    assert_eq!(got.error, None, "{got:?}");
    assert!(got.images.is_empty(), "a node from before: {got:?}");
    let text: Value = serde_json::from_str(&got.content).unwrap();
    assert_eq!((&text["bytes_b64"], &text["kind"]), (&json!(b64), &json!("image")), "{text}");

    // Its project's wiki's pictures, seen by a thread that only reads too.
    let png = noise_png(300, 200);
    let shot = asset_in(&mut member, &project, &png, "shot.png");
    let run = |args: Value| if full { ("wiki_asset_read", args) } else { ("tool_run", json!({ "name": "wiki_asset_read", "args": args })) };
    let sent = |got: &ToolResult| -> (Value, Vec<u8>) {
        assert_eq!(got.error, None, "{got:?}");
        assert_eq!(got.images.len(), 1, "{}", got.content);
        let text: Value = serde_json::from_str(&got.content).unwrap();
        assert!(text.get("bytes_b64").is_none(), "{text}");
        assert_eq!(text["media_type"], got.images[0].media_type.as_str());
        (text, pill_hub::pictures::base64_decode(&got.images[0].data).unwrap())
    };
    for (n, thread) in [("w1", &on_new), ("w2", &reader)] {
        // Whole, as kept; and the same with a `max_px` it is within.
        for (k, args) in [json!({ "asset": shot }), json!({ "asset": format!("pill-wiki-asset://{shot}"), "max_px": 300 })].into_iter().enumerate() {
            let (tool, args) = run(args);
            let (text, bytes) = sent(&tool_call(&mut new_node, &format!("{n}-whole-{k}"), thread, tool, args).await);
            assert_eq!(bytes, png);
            assert_eq!((&text["id"], &text["size"], &text["sha256"], &text["immutable"]), (&json!(shot), &json!(png.len()), &json!(sha(&png)), &json!(true)), "{text}");
            assert!(text.get("thumbnail").is_none() && text.get("width").is_none(), "{text}");
        }
        // Made smaller: whole by default, or a square cut from its middle;
        // a size out of bounds held to them. Nothing said of the kept
        // file's bytes.
        for (k, (asked, size)) in [
            (json!({ "max_px": 64 }), (64, 43)),
            (json!({ "max_px": 64, "fit": "contain" }), (64, 43)),
            (json!({ "max_px": 64, "fit": "cover" }), (64, 64)),
            (json!({ "max_px": 1 }), (16, 11)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut args = asked.clone();
            args["asset"] = json!(shot);
            let (tool, args) = run(args);
            let (text, bytes) = sent(&tool_call(&mut new_node, &format!("{n}-small-{k}"), thread, tool, args).await);
            let small = resvg::tiny_skia::Pixmap::decode_png(&bytes).unwrap();
            assert_eq!((small.width(), small.height()), size, "{asked}");
            assert_eq!((&text["thumbnail"], &text["size"], &text["width"], &text["height"]), (&json!(true), &json!(bytes.len()), &json!(size.0), &json!(size.1)), "{asked}: {text}");
            assert!(text.get("immutable").is_none() && text.get("sha256").is_none(), "{asked}: {text}");
        }
    }
    // One not a PNG is as kept whatever `max_px`; an SVG is never an image
    // block, its bytes in the text.
    let jpeg = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00 a jpeg";
    let photo = asset_in(&mut member, &project, jpeg, "photo.jpg");
    let (tool, args) = run(json!({ "asset": photo, "max_px": 16 }));
    let (text, bytes) = sent(&tool_call(&mut new_node, "w3", &reader, tool, args).await);
    assert_eq!((bytes.as_slice(), &text["immutable"]), (jpeg.as_slice(), &json!(true)), "{text}");
    let logo = asset_in(&mut member, &project, SVG, "logo.svg");
    let (tool, args) = run(json!({ "asset": logo, "max_px": 16 }));
    let got = tool_call(&mut new_node, "w4", &reader, tool, args).await;
    assert!(got.error.is_none() && got.images.is_empty(), "{got:?}");
    let text: Value = serde_json::from_str(&got.content).unwrap();
    assert_eq!((&text["media_type"], &text["bytes_b64"], &text["immutable"]), (&json!("image/svg+xml"), &json!(pill_hub::pictures::base64_encode(SVG)), &json!(true)), "{text}");
    // A node from before: the bytes in the text as ever.
    let (tool, args) = run(json!({ "asset": shot }));
    let got = tool_call(&mut old_node, "w5", &on_old, tool, args).await;
    assert!(got.error.is_none() && got.images.is_empty(), "{got:?}");
    let text: Value = serde_json::from_str(&got.content).unwrap();
    assert_eq!(text["bytes_b64"], json!(pill_hub::pictures::base64_encode(&png)));
    hub.stop().await;
}

/// Approvals that ask everything: a file on another machine is asked for
/// once, whole, before that machine is asked; a no saves nothing. A
/// project's `.env` is asked for whatever the approvals; a key never is, and
/// is never saved. The thread's own machine asks nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_from_another_machine_is_asked_for_once() {
    const STUDIO_KEY: &str = "the-key-of-the-studio";
    let mut w = world("save-asked").await;
    let studio: NodeId = IdGen::new().id(T0 + 1);
    w.member.done("node.pair", json!({ "id": studio, "name": "the studio", "public_key": pill_hub::keys::digest(STUDIO_KEY) }));
    let stand_in = match StandIn::hello_full(&format!("ws://{}", w.hub.node_address()), studio.as_str(), STUDIO_KEY, None, false, &["durable_steer", FILE_WRITE_FEATURE]).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    common::said_connected(&w.hub, &studio).await;
    let bytes = binary((512 << 10) + 4_321);
    let far = Arc::new(Mutex::new(Machine { source: bytes.clone(), ..Machine::default() }));
    serve_machine(stand_in, far.clone());
    w.machine.lock().unwrap().source = bytes.clone();
    w.member.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));
    let agent = w.agent.clone();
    let asks = |w: &World| {
        let record = w.hub.record.clone();
        async move { record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap() }
    };
    // Its own machine: nothing asked.
    let own = w.node.clone();
    w.call(&agent, "files_save_from_node", json!({ "node": own, "path": SOURCE, "to": "own.bin" })).await.unwrap();
    assert!(asks(&w).await.is_empty());

    for (path, to, value, everything) in [(SOURCE, "no.bin", "no", true), (SOURCE, "yes.bin", "yes", true), ("/repo/.env", "env.txt", "yes", false)] {
        w.member.done("workspace.set_asks_first", json!({ "asks_first": if everything { "everything" } else { "nothing" } }));
        let before = asks(&w).await.len();
        let read = far.lock().unwrap().reads.len();
        let (tools, thread, args, call) = (w.hub.tools.clone(), agent.clone(), json!({ "node": studio, "path": path, "to": to }), format!("save-asked-{to}"));
        let pending = tokio::spawn(async move { Box::pin(tools.call_as_thread(&thread, &call, "files_save_from_node", args)).await });
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        let ask = loop {
            if let Some(ask) = asks(&w).await.into_iter().find(|ask| ask.state == pill_proto::AskState::Open) {
                break ask;
            }
            assert!(tokio::time::Instant::now() < until, "nothing was asked");
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(ask.title.contains(path) && ask.title.contains("the studio"), "{}", ask.title);
        assert_eq!(far.lock().unwrap().reads.len(), read, "the machine is not asked before his answer");
        w.member.done("ask.answer", json!({ "ask": ask.id, "part": ask.parts[0].id, "value": { "kind": value }, "through": "the app" }));
        let (_, error) = pending.await.unwrap();
        assert_eq!(error.is_none(), value == "yes", "{path}: {error:?}");
        assert_eq!(asks(&w).await.len(), before + 1, "asked once for all its pieces");
        assert_eq!(w.saved(&format!("{FOLDER}/{to}")).is_some(), value == "yes", "{to}");
        assert_eq!(far.lock().unwrap().reads.len() > read, value == "yes");
    }
    let read = far.lock().unwrap().reads.len();
    let why = w.call(&agent, "files_save_from_node", json!({ "node": studio, "path": "~/.ssh/id_ed25519", "to": "key.txt" })).await.unwrap_err();
    assert!(why.contains("is never read"), "{why}");
    assert_eq!((asks(&w).await.len(), far.lock().unwrap().reads.len()), (3, read));
    w.hub.stop().await;
}
