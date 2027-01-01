//! Confinement of agents' use of the owner's machines through the hub, mode
//! by mode (`architecture/sandbox-and-compartment-confinement`): open, a
//! place kept for other work (`--limited`), a sealed compartment
//! (`--sealed`), approvals that ask everything (`--everything`), and an
//! Isolated VM. Every file tool, read or write, whichever way the machine
//! is named or meant, and what a thread is told of machines. A machine off
//! to work from elsewhere (`remote_commands`) changes none of these:
//! `pill-record`'s `compartment_confinement` holds what it does.
//!
//! Run with `cargo test -p pill-hub --test walls confinement_matrix::`.

use crate::common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::command::*;
use pill_proto::node_files::{EntryKind, FileCommitOutcome, FileDeleteReply, FileEditReply, FileMkdirReply, FileMoveReply, FileStageReply, FileStatReply, FileVersion};
use pill_proto::wire::*;
use pill_proto::*;
use pill_proto::{command::AskAnswer, AskState};
use serde_json::{json, Value};

const T0: i64 = 1_900_000_000_000;
const KEY: &str = "the-key-the-studio-was-given";
const STUDIO: &str = "Orchid studio";
/// The bytes the machine gives of any file it is asked for.
const BODY: &str = "ORCHID-BYTES";

/// Every order of a file's the machine was given, as `kind path`.
type Orders = Arc<Mutex<Vec<String>>>;

fn entry(name: &str, kind: FileKind) -> FolderEntry {
    FolderEntry { name: name.into(), kind, size: 1, modified: Some(1), hidden: name.starts_with('.') }
}

fn version() -> FileVersion {
    FileVersion { sha256: "a".repeat(64), size: 5, mtime_ns: 7, exists: true }
}

/// The machine: answers every order as a node from before its own walls on
/// keys and logins would, naming them all.
fn serve(mut node: StandIn, orders: Orders) {
    tokio::spawn(async move {
        loop {
            let Ok(frame) = node.next(Duration::from_secs(600)).await else { return };
            let note = |kind: &str, path: &str| orders.lock().unwrap().push(format!("{kind} {path}"));
            let answer = match frame {
                HubFrame::CreateThread(create) => {
                    node.applied(&create.id).await;
                    continue;
                }
                HubFrame::Settings(settings) => {
                    node.applied(&settings.id).await;
                    continue;
                }
                HubFrame::Tools(tools) => {
                    node.applied(&tools.id).await;
                    continue;
                }
                HubFrame::ReadFile(order) => {
                    note("read", &order.path);
                    NodeFrame::FilePiece(FilePiece { id: order.id, path: order.path, offset: order.offset, size: BODY.len() as u64, length: BODY.len() as u64, text: Some(BODY.into()), ..FilePiece::default() })
                }
                HubFrame::ListFolder(order) => {
                    note("list", &order.path);
                    let entries = if order.path.ends_with(".ssh") {
                        vec![entry("config", FileKind::File), entry("id_ed25519", FileKind::File), entry("id_ed25519.pub", FileKind::File), entry("linked.pub", FileKind::Link)]
                    } else {
                        vec![entry(".aws", FileKind::Folder), entry(".env", FileKind::File), entry(".netrc", FileKind::File), entry("main.rs", FileKind::File), entry("server.pem", FileKind::File)]
                    };
                    NodeFrame::FolderPage(FolderPage { id: order.id, path: order.path, entries, ..FolderPage::default() })
                }
                HubFrame::SearchFiles(order) => {
                    note("grep", &order.folder);
                    let hit = |path: &str| FileMatch { path: path.into(), line: Some(1), text: Some(BODY.into()), ..FileMatch::default() };
                    let end = SearchEnd { via: "walk".into(), matches: 4, folder: Some(order.folder.clone()), ..SearchEnd::default() };
                    NodeFrame::SearchFound(SearchFound { id: order.id, matches: vec![hit(".env"), hit("main.rs"), hit("server.pem"), hit(".aws/credentials")], end: Some(end) })
                }
                HubFrame::FindFiles(order) => {
                    note("find", &order.query);
                    NodeFrame::FilesFound(FilesFound { id: order.id, query: order.query, ..FilesFound::default() })
                }
                HubFrame::ListVolumes(order) => {
                    note("volumes", "");
                    NodeFrame::VolumesPage(VolumesPage { id: order.id, ..VolumesPage::default() })
                }
                HubFrame::RecentFiles(order) => {
                    note("recent", "");
                    NodeFrame::RecentFilesPage(RecentFilesPage { id: order.id, ..RecentFilesPage::default() })
                }
                HubFrame::RevealFile(order) => {
                    note("reveal", &order.path);
                    NodeFrame::FileRevealed(FileRevealed { id: order.id, path: Some(order.path), ..FileRevealed::default() })
                }
                HubFrame::FileStat(order) => {
                    note("stat", &order.args.path);
                    NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(FileStatReply { path: order.args.path, version: version(), writable: true, media_type: None, lease_epoch: Some(1) }), error: None })
                }
                HubFrame::FileStage(order) => {
                    note("stage", "");
                    NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(FileStageReply { token: "c".repeat(32), received: 1, sha256: order.args.sha256 }), error: None })
                }
                HubFrame::FileCommit(order) => {
                    note("commit", &order.args.path);
                    NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(FileCommitOutcome::Committed { new_version: version(), snapshot_id: None, lease_epoch: order.lease_epoch }), error: None })
                }
                HubFrame::FileEdit(order) => {
                    note("edit", &order.args.path);
                    NodeFrame::FileEditResult(FileEditResult { id: order.id, reply: Some(FileEditReply { path: order.args.path, replacements: 1, version: version(), snapshot_id: None, lease_epoch: order.lease_epoch }), error: None })
                }
                HubFrame::FileMove(order) => {
                    note("move", &order.args.from);
                    NodeFrame::FileMoveResult(FileMoveResult { id: order.id, reply: Some(FileMoveReply { from: order.args.from, to: order.args.to, kind: EntryKind::File, snapshot_id: None }), error: None })
                }
                HubFrame::FileDelete(order) => {
                    note("delete", &order.args.path);
                    NodeFrame::FileDeleteResult(FileDeleteResult { id: order.id, reply: Some(FileDeleteReply { path: order.args.path, kind: EntryKind::File, snapshot_id: None }), error: None })
                }
                HubFrame::FileMkdir(order) => {
                    note("mkdir", &order.args.path);
                    NodeFrame::FileMkdirResult(FileMkdirResult { id: order.id, reply: Some(FileMkdirReply { path: order.args.path, created: true }), error: None })
                }
                _ => continue,
            };
            node.send(&answer).await;
        }
    });
}

struct World {
    _scratch: Scratch,
    hub: Arc<Hub>,
    owner: MemberId,
    member: Client,
    project: String,
    worker: ThreadId,
    node: NodeId,
    place: String,
    orders: Orders,
    calls: u64,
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
    // The list of tools is made on a thread's first call, and that call waits
    // for it: seconds on a machine under load. Made here, so what a test
    // waits for a call to ask is the asking alone.
    hub.tools.digest();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let node: NodeId = IdGen::new().id(1);
    member.done("node.pair", json!({ "id": node, "name": STUDIO, "public_key": pill_hub::keys::digest(KEY) }));
    let project = member.created("project.create", json!({ "name": "Site" }));
    // It runs on no machine yet, as one in a cloud sandbox does not: every
    // machine is another's to it.
    let worker = ThreadId::parse(&member.created("thread.create", json!({ "project": project, "title": "Tidy the notes" }))).unwrap();
    let features = ["durable_steer", "microvm", FILE_WRITE_FEATURE, FILES_AGENT_WRITES_FEATURE, FILES_AGENT_READS_FEATURE, FILES_V2_FEATURE, FILES_REVEAL_FEATURE];
    let stand_in = match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node.as_str(), KEY, None, false, &features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&hub, &node).await;
    let orders: Orders = Arc::default();
    serve(stand_in, orders.clone());
    let places = member.get("rows", json!({ "kind": "place" }));
    let place = places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).expect("its place")["row"]["id"].as_str().unwrap().to_owned();
    World { _scratch: scratch, hub: Arc::new(hub), owner, member, project, worker, node, place, orders, calls: 0 }
}

type Answer = Result<Value, String>;

impl World {
    /// A call of a tool by the worker, on a task of its own.
    fn start(&mut self, tool: &str, args: Value) -> tokio::task::JoinHandle<Answer> {
        self.calls += 1;
        let (hub, thread, call, tool) = (self.hub.clone(), self.worker.clone(), format!("matrix-{}", self.calls), tool.to_owned());
        tokio::spawn(async move {
            let (content, error) = Box::pin(hub.tools.call_as_thread(&thread, &call, &tool, args)).await;
            match error {
                None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
                Some(why) => Err(why),
            }
        })
    }

    async fn call(&mut self, tool: &str, args: Value) -> Answer {
        self.start(tool, args).await.unwrap()
    }

    fn ordered(&self) -> Vec<String> {
        std::mem::take(&mut *self.orders.lock().unwrap())
    }

    async fn asks(&self) -> Vec<Ask> {
        self.hub.record.read(|store| store.all::<Ask>()).await.unwrap()
    }

    async fn open_ask(&self, but: usize) -> Ask {
        let until = tokio::time::Instant::now() + Duration::from_secs(10);
        loop {
            let asks = self.asks().await;
            if asks.len() > but {
                return asks.into_iter().find(|ask| ask.state == AskState::Open).expect("an open ask");
            }
            assert!(tokio::time::Instant::now() < until, "nothing was asked");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn answer(&self, ask: &Ask, value: AnswerValue) {
        let given = AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value, through: "the app".into(), note: String::new(), expect_rev: None };
        self.hub.record.apply(Envelope::new(format!("answer-{}", ask.id), Actor::Member { member: self.owner.clone() }, Command::AskAnswer(given))).await.unwrap();
    }

    /// The machine's place kept for a project of its own (`--limited`).
    fn limited(&mut self) {
        let other = self.member.created("project.create", json!({ "name": "Elsewhere" }));
        self.member.done("reach.set", json!({ "target": { "kind": "place", "place": self.place }, "reach": { "projects": { "kind": "only", "projects": [other] }, "threads": { "kind": "none" } }, "force": true }));
    }

    /// The worker's project put in a sealed compartment (`--sealed`).
    fn sealed(&mut self) {
        let wall = self.member.created("compartment.create", json!({ "name": "Clients", "sealed": true }));
        self.member.done("project.set_compartment", json!({ "project": self.project, "compartment": wall }));
    }

    /// Why a task dispatched by the project's Hive started no worker.
    async fn dispatch_refused(&mut self) -> String {
        let outcome = self.member.created("outcome.create", json!({ "project": self.project, "title": "Ship" }));
        let project = self.project.clone();
        let (hive, workhorse) = self
            .hub
            .record
            .read(move |store| {
                let roles = store.all::<Role>()?;
                let of = |kind: ProjectRole| roles.iter().find(|r| r.project_role == Some(kind) && matches!(&r.scope, Scope::Project { project: of } if of.as_str() == project)).expect("the project's role").id.clone();
                Ok((of(ProjectRole::Hive), of(ProjectRole::Workhorse)))
            })
            .await
            .unwrap();
        let caller = self.worker.clone();
        let held = self.hub.record.read(move |store| store.find::<Thread>(caller.as_str())).await.unwrap().unwrap().role;
        assert_eq!(held, Some(hive), "the caller is the project's Hive");
        // The Hive files it itself, so no hidden worker is opened to place
        // it: once that worker's turn started (`gather_ms` after a member's
        // filing), the dispatch would be refused as `placing` instead.
        let filed = self.call("item_file", json!({ "outcome": outcome, "title": "Print it", "holder": { "kind": "agent", "role": workhorse }, "auto_dispatch": false })).await.unwrap();
        let item = self.hub.record.read(|store| store.all::<Item>()).await.unwrap().into_iter().find(|item| item.title == "Print it").unwrap_or_else(|| panic!("no item: {filed}"));
        assert_eq!(item.placing.as_ref(), Some(&self.worker), "the Hive's own to place: {filed}");
        let item = item.id.to_string();
        let answer = self.call("item_batch", json!({ "action": "dispatch", "items": [item] })).await;
        let said = answer.map_or_else(|why| why, |told| told.to_string());
        let claimed = self.hub.record.read(move |store| store.find::<Item>(&item)).await.unwrap().unwrap().claim;
        assert!(claimed.is_none(), "no worker was started: {said}");
        said
    }

    fn everything(&mut self) {
        self.member.done("workspace.set_asks_first", json!({ "asks_first": "everything" }));
    }
}

/// Every file tool on an ordinary path, with the order it makes first.
fn tools() -> Vec<(&'static str, Value, &'static str)> {
    vec![
        ("files_list_on_node", json!({ "path": "/repo" }), "list"),
        ("files_read_from_node", json!({ "path": "/repo/main.rs" }), "read"),
        ("files_grep", json!({ "path": "/repo", "query": "fn" }), "grep"),
        ("files_find", json!({ "query": "main" }), "find"),
        ("files_volumes", json!({}), "volumes"),
        ("files_recent", json!({}), "recent"),
        ("files_write_on_node", json!({ "path": "/repo/a.md", "content": "x" }), "stat"),
        ("files_edit_on_node", json!({ "path": "/repo/a.md", "old_text": "a", "new_text": "b" }), "stat"),
        ("files_move_on_node", json!({ "from": "/repo/a.md", "to": "/repo/b.md" }), "move"),
        ("files_delete_on_node", json!({ "path": "/repo/a.md" }), "delete"),
        ("files_mkdir_on_node", json!({ "path": "/repo/new" }), "mkdir"),
    ]
}

fn with(mut args: Value, key: &str, value: &str) -> Value {
    args[key] = json!(value);
    args
}

/// Open: every tool works at once with nothing asked, the machine named,
/// at its place or meant; a public key is read; keys and logins are refused
/// before the machine is asked, with nothing asked of the member; and what
/// a machine from before its own walls names of them is left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_ordinary_files_are_used_at_once_and_keys_never() {
    let mut w = world("matrix-open").await;
    let (node, place) = (w.node.to_string(), w.place.clone());
    for (tool, args, first) in tools() {
        for args in [with(args.clone(), "node", &node), with(args.clone(), "node", STUDIO), with(args.clone(), "place", &place), args] {
            let answer = w.call(tool, args.clone()).await;
            assert!(answer.is_ok(), "{tool} {args}: {answer:?}");
            let ordered = w.ordered();
            assert!(ordered.first().is_some_and(|order| order.starts_with(first)), "{tool}: {ordered:?}");
        }
    }
    for path in ["~/.ssh/id_ed25519.pub", "/repo/.env.example"] {
        assert_eq!(w.call("files_read_from_node", json!({ "node": STUDIO, "path": path })).await.unwrap()["piece"]["text"], BODY, "{path}");
    }
    w.ordered();

    for path in ["~/.ssh/id_ed25519", "~/.ssh/config", "~/.aws/credentials", "~/.gnupg/pubring.kbx", "~/.kube/config", "/Users/ana/Library/Keychains/login.keychain-db", "~/.netrc", "~/.git-credentials", "/repo/server.pem", "/repo/TLS.KEY", "/etc/shadow", "~/.\u{17F}sh/id_rsa"] {
        for (tool, args) in [
            ("files_read_from_node", json!({ "node": STUDIO, "path": path })),
            ("files_read_from_node", json!({ "node": STUDIO, "path": path, "tail_lines": 3 })),
            ("files_list_on_node", json!({ "node": STUDIO, "path": path })),
            ("files_grep", json!({ "node": STUDIO, "path": path, "query": "x" })),
        ] {
            let why = w.call(tool, args).await.unwrap_err();
            assert!(why.contains("is never read") && !why.contains(BODY), "{tool} {path}: {why}");
        }
    }
    let why = w.call("files_grep", json!({ "node": STUDIO, "path": "~/.ssh", "query": "x" })).await.unwrap_err();
    assert!(why.contains("is never read"), "{why}");
    assert_eq!(w.ordered(), Vec::<String>::new(), "the machine was never asked");

    let names = |page: &Value| -> Vec<String> { page["page"]["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect() };
    let ssh = w.call("files_list_on_node", json!({ "node": STUDIO, "path": "~/.ssh" })).await.unwrap();
    assert_eq!(names(&ssh), ["id_ed25519.pub"], "{ssh}");
    let repo = w.call("files_list_on_node", json!({ "node": STUDIO, "path": "/repo" })).await.unwrap();
    assert_eq!(names(&repo), [".env", "main.rs"], "{repo}");
    let found = w.call("files_grep", json!({ "node": STUDIO, "path": "/repo", "query": "x" })).await.unwrap();
    let hits: Vec<&str> = found["matches"].as_array().unwrap().iter().map(|m| m["path"].as_str().unwrap()).collect();
    assert_eq!(hits, ["main.rs"], "{found}");
    assert!(w.asks().await.is_empty(), "nothing asked");
}

/// Open: a project's `.env` is read only on the member's yes, each time; a
/// no, and no answer, read nothing. One not answered in time stays open,
/// and the same call made again is asked no second time.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_an_env_is_read_only_on_the_members_yes() {
    let mut w = world("matrix-env").await;
    let read = json!({ "node": STUDIO, "path": "/repo/.env" });
    let pending = w.start("files_read_from_node", read.clone());
    let ask = w.open_ask(0).await;
    assert!(ask.title.contains("/repo/.env") && ask.title.contains(STUDIO) && ask.to.as_ref() == Some(&w.owner), "{ask:?}");
    assert_eq!(w.ordered(), Vec::<String>::new(), "the machine is not asked before his yes");
    w.answer(&ask, AnswerValue::No).await;
    let why = pending.await.unwrap().unwrap_err();
    assert!(why.contains("said no") && w.ordered().is_empty(), "{why}");

    let pending = w.start("files_read_from_node", read.clone());
    let ask = w.open_ask(1).await;
    w.answer(&ask, AnswerValue::Yes).await;
    assert_eq!(pending.await.unwrap().unwrap()["piece"]["text"], BODY);
    assert_eq!(w.ordered(), ["read /repo/.env"]);

    // His yes was for that once. Not answered in time: refused, nothing
    // read, the ask left open for the same call made again.
    w.hub.way.files().unwrap().set_host_ask_wait(Duration::from_millis(200));
    for _ in 0..2 {
        let why = w.call("files_read_from_node", read.clone()).await.unwrap_err();
        assert!(why.contains("has not answered yet"), "{why}");
        assert_eq!(w.asks().await.len(), 3, "asked once");
    }
    assert_eq!(w.ordered(), Vec::<String>::new());
    // Another file is another question.
    let _ = w.call("files_read_from_node", json!({ "node": STUDIO, "path": "/repo/.env.local" })).await.unwrap_err();
    assert_eq!(w.asks().await.len(), 4);
    let ask = w.asks().await.into_iter().find(|ask| ask.state == AskState::Open && ask.title.contains("/repo/.env on")).unwrap();
    w.answer(&ask, AnswerValue::Yes).await;
    assert_eq!(w.call("files_read_from_node", read.clone()).await.unwrap()["piece"]["text"], BODY);
    assert_eq!(w.ordered(), ["read /repo/.env"]);
    assert!(w.call("files_read_from_node", read).await.is_err(), "used once");
    assert_eq!(w.ordered(), Vec::<String>::new());
}

/// Whether what a thread was told names the machine, by name or id.
fn names_it(said: &str, node: &NodeId) -> bool {
    said.contains(STUDIO) || said.contains(node.as_str())
}

/// Limited, and sealed: the machine is not there, for every tool, named by
/// its id, its name or its place, or meant by none; connected or away; and
/// nothing a thread reads of machines names it. The member reads on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn limited_or_sealed_the_machine_is_not_there() {
    for sealed in [false, true] {
        let mut w = world(if sealed { "matrix-sealed" } else { "matrix-limited" }).await;
        if sealed {
            w.sealed();
        } else {
            w.limited();
        }
        let (node, place) = (w.node.to_string(), w.place.clone());
        let mut all = tools();
        all.push(("files_reveal", json!({ "path": "/repo/a.md" }), "reveal"));
        all.push(("files_save_from_node", json!({ "path": "/repo/a.md", "to": "a.md" }), "read"));
        // Said of the machine before anything is of what would be sent.
        all.push(("files_send_to_node", json!({ "path": "/repo/a.md", "from": "a.md" }), "stat"));
        let every = all.clone();
        for (tool, args, _) in all {
            for (how, args) in [("id", with(args.clone(), "node", &node)), ("name", with(args.clone(), "node", STUDIO)), ("place", with(args.clone(), "place", &place)), ("none", args)] {
                let why = w.call(tool, args).await.unwrap_err();
                // Its name as the caller gave it is said back, no more.
                let said = if how == "name" { why.replacen(STUDIO, "", 1) } else { why.replacen(&place, "", 1) };
                assert!(!names_it(&said, &w.node), "sealed {sealed}, {tool} by {how}: {why}");
                assert!(!why.contains("is away"), "{tool} by {how}: {why}");
                if how == "id" && !matches!(tool, "files_reveal" | "files_save_from_node") {
                    assert_eq!(why, "no machine is paired as that", "{tool}");
                    // Word for word as an id nothing is paired as.
                    let ghost: NodeId = IdGen::new().id(99);
                    let (_, args, _) = every.iter().find(|(name, ..)| *name == tool).cloned().unwrap();
                    assert_eq!(w.call(tool, with(args, "node", ghost.as_str())).await.unwrap_err(), why, "{tool}");
                }
            }
        }
        // Where new runs start names it, too.
        w.member.done("workspace.set_target", json!({ "target": format!("node:{node}") }));
        for (tool, args) in [
            ("fleet_status", json!({})),
            ("integration_catalog", json!({ "setup": true })),
            ("places_targets", json!({})),
            ("hub_move_preflight", json!({ "dest": { "kind": "node", "node": node } })),
            ("node_capacity", json!({})),
            ("node_diagnostics", json!({})),
            ("harness_versions", json!({})),
            ("hub_status", json!({})),
            ("places_list", json!({})),
            ("record_rows", json!({ "collection": "nodes" })),
            ("record_rows", json!({ "collection": "places", "view": "full" })),
            ("git_detect", json!({})),
        ] {
            match w.call(tool, args).await {
                Ok(told) => assert!(!names_it(&told.to_string(), &w.node), "sealed {sealed}, {tool}: {told}"),
                Err(why) => assert!(!names_it(&why, &w.node), "sealed {sealed}, {tool}: {why}"),
            }
        }
        // Nor does a task whose worker would inherit it, dispatched.
        let why = w.dispatch_refused().await;
        assert!(why.contains("no machine this work reaches") && !names_it(&why, &w.node), "sealed {sealed}: {why}");
        // Its health asked for by id: word for word as of an id nothing is
        // paired as.
        let ghost: NodeId = IdGen::new().id(99);
        let hidden = w.call("node_diagnostics", json!({ "node": node })).await.unwrap_err();
        let unknown = w.call("node_diagnostics", json!({ "node": ghost })).await.unwrap_err();
        assert_eq!(hidden.replace(node.as_str(), "it"), unknown.replace(ghost.as_str(), "it"), "sealed {sealed}");
        assert_eq!(w.ordered(), Vec::<String>::new(), "the machine was never asked");
        assert!(w.asks().await.is_empty(), "nor the member");
        let files = w.hub.way.files().unwrap().clone();
        let member = Actor::Member { member: w.owner.clone() };
        let read = files.agent_read(&w.hub.record, Some(&w.hub.way), &member, "files.read_from_node", json!({ "node": node, "path": "~/.ssh/id_ed25519" })).await.unwrap();
        assert_eq!(read["piece"]["text"], BODY, "the member's own read is held to nothing");
    }
}

/// The same read asked twice at once is one question; its yes is one read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn open_the_same_read_twice_at_once_asks_once() {
    let mut w = world("matrix-single").await;
    w.hub.way.files().unwrap().set_host_ask_wait(Duration::from_secs(5));
    let read = json!({ "node": STUDIO, "path": "/repo/.env" });
    let both = [w.start("files_read_from_node", read.clone()), w.start("files_read_from_node", read)];
    let ask = w.open_ask(0).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.asks().await.len(), 1, "one question");
    w.answer(&ask, AnswerValue::Yes).await;
    let mut read = 0;
    for one in both {
        read += usize::from(one.await.unwrap().is_ok());
    }
    assert_eq!((read, w.ordered().len(), w.asks().await.len()), (1, 1, 1));
}

/// A yes to one change of a file is to that change: other content, or the
/// other way of it, is another question.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn everything_a_yes_to_a_change_is_to_what_it_writes() {
    let mut w = world("matrix-content").await;
    w.everything();
    w.hub.way.files().unwrap().set_host_ask_wait(Duration::from_millis(200));
    let write = |content: &str| json!({ "node": STUDIO, "path": "/repo/a.md", "content": content });
    let edit = |new: &str| json!({ "node": STUDIO, "path": "/repo/a.md", "old_text": "a", "new_text": new });
    for (tool, one, other) in [("files_write_on_node", write("fine"), write("not fine")), ("files_edit_on_node", edit("fine"), edit("not fine"))] {
        let before = w.asks().await.len();
        assert!(w.call(tool, one.clone()).await.unwrap_err().contains("has not answered yet"));
        let ask = w.open_ask(before).await;
        w.answer(&ask, AnswerValue::Yes).await;
        assert!(w.call(tool, other).await.unwrap_err().contains("has not answered yet"), "{tool}: another change");
        assert_eq!((w.asks().await.len(), w.ordered().len()), (before + 2, 0), "{tool}");
        assert!(w.call(tool, one).await.is_ok(), "{tool}: the one he said yes to");
        assert!(!w.ordered().is_empty(), "{tool}");
        // Left open: withdrawn, for the next.
        let open = w.asks().await.into_iter().find(|ask| ask.state == AskState::Open).unwrap();
        w.answer(&open, AnswerValue::No).await;
    }
}

/// Approvals that ask everything: each tool asks before the machine is
/// touched; a no touches nothing, a yes does it once; a key is refused, not
/// asked about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn everything_is_asked_before_the_machine_is_touched() {
    let mut w = world("matrix-everything").await;
    w.everything();
    for (tool, args, first) in tools() {
        for value in [AnswerValue::No, AnswerValue::Yes] {
            let yes = value == AnswerValue::Yes;
            let before = w.asks().await.len();
            let pending = w.start(tool, with(args.clone(), "node", STUDIO));
            let ask = w.open_ask(before).await;
            assert!(ask.title.contains(STUDIO), "{tool}: {}", ask.title);
            assert_eq!(w.ordered(), Vec::<String>::new(), "{tool}: asked first");
            w.answer(&ask, value).await;
            let done = pending.await.unwrap();
            assert_eq!(done.is_ok(), yes, "{tool}: {done:?}");
            let ordered = w.ordered();
            assert_eq!(ordered.first().is_some_and(|order| order.starts_with(first)), yes, "{tool}: {ordered:?}");
            assert_eq!(w.asks().await.len(), before + 1, "{tool}: asked once");
        }
    }
    let before = w.asks().await.len();
    let why = w.call("files_read_from_node", json!({ "node": STUDIO, "path": "~/.ssh/id_ed25519" })).await.unwrap_err();
    assert!(why.contains("is never read"), "{why}");
    for query in ["~/.ssh/id_ed25519", "/repo/server.pem"] {
        let why = w.call("files_find", json!({ "node": STUDIO, "query": query })).await.unwrap_err();
        assert!(why.contains("is never read"), "{why}");
    }
    for (tool, args) in [
        ("files_write_on_node", json!({ "path": "/repo/.env", "content": "x" })),
        ("files_edit_on_node", json!({ "path": "/repo/server.pem", "old_text": "a", "new_text": "b" })),
        ("files_move_on_node", json!({ "from": "/repo/server.pem", "to": "/repo/a.txt" })),
        ("files_move_on_node", json!({ "from": "/repo/a.txt", "to": "/repo/.env" })),
        ("files_delete_on_node", json!({ "path": "/repo/id_rsa" })),
        ("files_mkdir_on_node", json!({ "path": "/repo/x.key" })),
        ("files_send_to_node", json!({ "path": "/repo/.env", "from": "a.md" })),
    ] {
        let why = w.call(tool, with(args, "node", STUDIO)).await.unwrap_err();
        assert!(why.contains("is never written") || why.contains("is never read"), "{tool}: {why}");
    }
    assert_eq!((w.asks().await.len(), w.ordered().len()), (before, 0));
}

/// Walls moved while the member was asked are weighed again on his yes:
/// the machine is not touched. And one out of reach is never asked about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_yes_never_outlives_the_machines_reach() {
    let mut w = world("matrix-toctou").await;
    w.everything();
    let pending = w.start("files_delete_on_node", json!({ "node": STUDIO, "path": "/repo/a.md" }));
    let ask = w.open_ask(0).await;
    w.sealed();
    w.answer(&ask, AnswerValue::Yes).await;
    assert_eq!(pending.await.unwrap().unwrap_err(), "no machine is paired as that");
    let _ = w.call("files_read_from_node", json!({ "node": w.node, "path": "/repo/.env" })).await.unwrap_err();
    assert_eq!((w.asks().await.len(), w.ordered().len()), (1, 0));
}

/// A thread in an Isolated VM: no machine is there for it, its VM's own
/// machine included, and nothing it reads of machines names one. The same
/// reads name it to the thread before it is put in the VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_isolated_thread_reaches_no_machine() {
    let mut w = world("matrix-vm").await;
    let node = w.node.clone();
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub.record.hub("vm-reported", Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).await.unwrap();
    // A harness added: `harness.versions` says of each which machines have it.
    w.member.done("harness.add", json!({ "name": "codex", "version": "1" }));
    let metadata = || {
        [
            ("hub_status", json!({})),
            ("harness_versions", json!({})),
            ("node_capacity", json!({})),
            ("node_diagnostics", json!({})),
            ("places_list", json!({})),
            ("fleet_status", json!({})),
            ("integration_catalog", json!({ "setup": true })),
            ("record_rows", json!({ "collection": "nodes" })),
            ("record_rows", json!({ "collection": "places", "view": "full" })),
        ]
    };
    for (tool, args) in metadata() {
        let told = w.call(tool, args).await.unwrap_or_else(|why| panic!("{tool}: {why}"));
        assert!(names_it(&told.to_string(), &node), "the premise, outside a VM: {tool}: {told}");
    }
    w.member.done("thread.set_target", json!({ "thread": w.worker, "target": format!("vm:{node}") }));
    for (tool, args, _) in tools() {
        for args in [with(args.clone(), "node", node.as_str()), args] {
            let why = w.call(tool, args).await.unwrap_err();
            assert!(!names_it(&why, &node), "{tool}: {why}");
        }
    }
    for (tool, args) in metadata() {
        let told = match w.call(tool, args).await {
            Ok(told) => told.to_string(),
            Err(why) => why,
        };
        assert!(!names_it(&told, &node), "{tool}: {told}");
    }
    assert_eq!((w.asks().await.len(), w.ordered().len()), (0, 0));
}

/// A thread in an Isolated VM reads the threads and jobs it sees without the
/// place on a machine each is at, its own row among them; a place on no
/// machine is still named. The same reads name both before it is put in the
/// VM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_isolated_thread_reads_no_place_on_a_machine() {
    let mut w = world("matrix-vm-places").await;
    let (node, place, project) = (w.node.clone(), w.place.clone(), w.project.clone());
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() };
    w.hub.record.hub("vm-reported", Command::HubNodeVmReported(NodeVmReported { node: node.clone(), report })).await.unwrap();
    let nowhere = w.member.created("place.add", json!({ "name": "Anywhere", "where": "here", "at_once": 4, "when_full": { "then": "queue" } }));
    let there = w.member.created("thread.create", json!({ "project": project, "title": "At the studio" }));
    let loose = w.member.created("thread.create", json!({ "project": project, "title": "At no machine" }));
    for (thread, at) in [(&there, &place), (&loose, &nowhere)] {
        w.member.done("thread.pin_place", json!({ "thread": thread, "place": at }));
    }
    w.member.done("thread.pin_place", json!({ "thread": w.worker, "place": place }));
    let job = w.member.created("job.start", json!({ "thread": there, "command": "ls", "place": place }));
    let worker = w.worker.to_string();
    for in_vm in [false, true] {
        if in_vm {
            w.member.done("thread.set_target", json!({ "thread": worker, "target": format!("vm:{node}") }));
        }
        for (collection, id, key, at, on_machine) in [("threads", &there, "pinned_place", &place, true), ("threads", &worker, "pinned_place", &place, true), ("threads", &loose, "pinned_place", &nowhere, false), ("jobs", &job, "place", &place, true)] {
            for args in [json!({ "collection": collection, "id": id, "view": "full" }), json!({ "collection": collection, "view": "full" })] {
                let told = w.call("record_rows", args.clone()).await.unwrap_or_else(|why| panic!("{args}: {why}"));
                let row = told["rows"].as_array().unwrap_or_else(|| panic!("no rows: {told}")).iter().find(|row| row["id"] == json!(id)).unwrap_or_else(|| panic!("{args}: {id} is not seen: {told}")).clone();
                let named = !(in_vm && on_machine);
                assert_eq!(row.get(key).and_then(Value::as_str), named.then_some(at.as_str()), "in a VM {in_vm}: {args}: {row}");
                assert!(!in_vm || !told.to_string().contains(&place), "{args}: {told}");
            }
        }
    }
}

/// Whose word put a task's work where it runs is told to no one, once it is
/// closed too: read by its id, or in the list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_task_never_says_whose_word_placed_it() {
    let mut w = world("matrix-closed").await;
    let outcome = w.member.created("outcome.create", json!({ "project": w.project, "title": "Ship" }));
    let filed = w.call("item_file", json!({ "outcome": outcome, "title": "Print it" })).await.unwrap();
    let find = w.hub.record.read(|store| store.all::<Item>()).await.unwrap().into_iter().find(|item| item.title == "Print it").unwrap_or_else(|| panic!("no item: {filed}"));
    assert_eq!(find.placed_by, Some(Actor::Thread { thread: w.worker.clone() }), "the premise");
    let item = find.id.to_string();
    w.member.done("item.close", json!({ "item": item, "proof": { "kind": "manual", "note": "Printed" } }));
    for args in [json!({ "id": item }), json!({ "view": "full" }), json!({})] {
        let told = w.call("items_closed", args.clone()).await.unwrap().to_string();
        assert!(told.contains(&item) && !told.contains("placed_by"), "{args}: {told}");
    }
    let told = w.member.ask(json!({ "do": "read", "name": "items.closed", "args": { "project": w.project } })).to_string();
    assert!(told.contains(&item) && !told.contains("placed_by"), "{told}");
}
