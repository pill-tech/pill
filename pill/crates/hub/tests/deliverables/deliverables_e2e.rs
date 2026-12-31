//! Agents' deliverable edits end to end through a hub's own bytes
//! (Deliverable Layer DL-3B1): `deliverable_patch` with no person editing
//! writes back through `HubByteSource` as the calling thread (a kept
//! artifact's new bytes kept as a file of their own; a machine's file
//! through the thread's own editing lease, compared and set), commits the
//! new head, and the head streams at once;
//! a write whose revision is refused is put back (the kept file let go, the
//! machine's file restored), a save not committed is dropped on the
//! machine, and a write not the thread's to make is a structured refusal.
//! While a person edits it (an active human lease) an agent proposes; the
//! person accepts the inline patch, and the head (its bytes made from the
//! file's and checked against its hash) streams, nothing written to the
//! machine. An agent
//! patches on an accepted proposal (never written to the machine): the
//! file is compared against its own snapshot beneath it and written with
//! the accepted edit and the new one together. A person who opens it by
//! the time an agent's lease is taken holds it: proposed, nothing staged.
//!
//! Run with `cargo test -p pill-hub --test deliverables deliverables_e2e::`.

use crate::common;

use std::io::{Cursor, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use common::{said_connected, Client, Greeted, Scratch, StandIn};
use pill_hub::attachments::{keep_upload, Stores};
use pill_hub::deliverables::{ActiveHumanLease, BoxFut, ByteSourceError, DeliverableByteSource, HubByteSource, MemoryLeases, WrittenBack};
use pill_hub::way_in::WayIn;
use pill_proto::node_files::{FileCommitOutcome, FileStageReply, FileStatReply, FileVersion};
use pill_proto::wire::{FileCommitResult, FilePiece, FileRestoreResult, FileStageResult, FileStagesAborted, FileStatResult, HubFrame, NodeFrame, FILE_WRITE_FEATURE};
use pill_proto::{Actor, Deliverable, DeliverableRevision, IdGen, NodeId, RevisionContentRef, RevisionState, ThreadId};
use serde_json::{json, Value};
use sha2::Digest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const T0: i64 = 1_900_000_000_000;
const APP: &str = "https://app.test.example";
const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
const NODE_KEY: &str = "the-key-of-the-suite";
const PATH: &str = "/srv/finance/q3.xlsx";

// ------------------------------------------------------------- packages

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const PKG_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const DECL: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;

fn zip_of(parts: &[(&str, String)]) -> Vec<u8> {
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in parts {
        w.start_file(*name, zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated)).unwrap();
        w.write_all(data.as_bytes()).unwrap();
    }
    w.finish().unwrap().into_inner()
}

/// A plain one-sheet workbook: `Sales`, B2 = 100, B3 = 250.
fn workbook() -> Vec<u8> {
    let sheet = format!(
        r#"{DECL}<worksheet xmlns="{MAIN}"><dimension ref="A1:B3"/><sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>Amount</t></is></c></row><row r="2"><c r="A2" t="inlineStr"><is><t>North</t></is></c><c r="B2"><v>100</v></c></row><row r="3"><c r="A3" t="inlineStr"><is><t>South</t></is></c><c r="B3"><v>250</v></c></row></sheetData></worksheet>"#
    );
    zip_of(&[
        (
            "[Content_Types].xml",
            format!(r#"{DECL}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/><Override PartName="/xl/sharedStrings.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml"/><Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/></Types>"#),
        ),
        ("_rels/.rels", format!(r#"{DECL}<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/officeDocument" Target="xl/workbook.xml"/></Relationships>"#)),
        ("xl/workbook.xml", format!(r#"{DECL}<workbook xmlns="{MAIN}" xmlns:r="{REL}"><sheets><sheet name="Sales" sheetId="1" r:id="rId1"/></sheets><calcPr calcId="191029"/></workbook>"#)),
        (
            "xl/_rels/workbook.xml.rels",
            format!(r#"{DECL}<Relationships xmlns="{PKG_REL}"><Relationship Id="rId1" Type="{REL}/worksheet" Target="worksheets/sheet1.xml"/><Relationship Id="rId2" Type="{REL}/sharedStrings" Target="sharedStrings.xml"/><Relationship Id="rId3" Type="{REL}/styles" Target="styles.xml"/></Relationships>"#),
        ),
        ("xl/worksheets/sheet1.xml", sheet),
        ("xl/sharedStrings.xml", format!(r#"{DECL}<sst xmlns="{MAIN}" count="1" uniqueCount="1"><si><t>Region</t></si></sst>"#)),
        ("xl/styles.xml", format!(r#"{DECL}<styleSheet xmlns="{MAIN}"><cellXfs count="1"><xf numFmtId="0"/></cellXfs></styleSheet>"#)),
    ])
}

fn set_b2(value: f64, expect: f64) -> Value {
    json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": value, "expect": { "value": expect } }])
}

/// B2 of a workbook's bytes, as `pill_office` reads it.
fn b2(bytes: &[u8]) -> Value {
    cell(bytes, "B2")
}

/// One cell of a workbook's bytes, as `pill_office` reads it.
fn cell(bytes: &[u8], at: &str) -> Value {
    let read = pill_office::read_range(bytes, &pill_office::SheetSelector::Index(0), at, 10).unwrap();
    serde_json::to_value(read).unwrap()["cells"][0]["value"].clone()
}

fn number(value: f64) -> Value {
    json!({ "type": "number", "value": value })
}

/// By when a write may be staged, as a call begun now has it.
fn in_time() -> tokio::time::Instant {
    tokio::time::Instant::now() + pill_hub::deliverables::STAGED_WITHIN
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn version(bytes: &[u8]) -> FileVersion {
    FileVersion { sha256: sha(bytes), size: bytes.len() as u64, mtime_ns: 1, exists: true }
}

// ------------------------------------------------------------------ a machine

/// What the stand-in machine was asked, and what it holds.
#[derive(Default)]
struct Machine {
    file: Vec<u8>,
    reads: Vec<pill_proto::wire::ReadFile>,
    stats: Vec<pill_proto::wire::FileStatOrder>,
    stages: usize,
    commits: Vec<pill_proto::wire::FileCommitOrder>,
    restores: Vec<pill_proto::wire::FileRestoreOrder>,
    aborts: Vec<String>,
    /// The next commit meets a change on the machine.
    conflict_next: bool,
    /// A machine that lies: each piece of its file as this makes it, not
    /// as [`honest_piece`] does.
    lie: Option<Lie>,
    /// A machine that reads a real file: each piece as a node reads it
    /// (`pill_files::read_at`), not from `file`.
    disk: Option<std::path::PathBuf>,
    /// A machine that holds an agent to the folders it may save in, as a
    /// node does: a stat outside its `roots` is refused.
    enforce_scope: bool,
}

/// How a lying machine makes the piece a read asks for.
type Lie = fn(&pill_proto::wire::ReadFile, &[u8]) -> FilePiece;

/// The piece of `bytes` a read asks for, as a node gives it.
fn honest_piece(order: &pill_proto::wire::ReadFile, bytes: &[u8]) -> FilePiece {
    let from = (order.offset as usize).min(bytes.len());
    let to = (order.offset + order.length.unwrap_or(1 << 20)).min(bytes.len() as u64) as usize;
    FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: bytes.len() as u64, length: (to - from) as u64, base64: Some(pill_hub::pictures::base64_encode(&bytes[from..to])), ..FilePiece::default() }
}

/// The machine: it serves its one file, says its version, stages saves,
/// commits one only if the version it is compared against is the file's
/// own (else a conflict), keeping what it replaced as a snapshot; a restore
/// puts a snapshot back while the file is still what it is compared with.
fn serve_machine(mut node: StandIn, machine: Arc<Mutex<Machine>>) {
    tokio::spawn(async move {
        let mut staged: Vec<u8> = Vec::new();
        let mut snapshots: std::collections::HashMap<String, Vec<u8>> = std::collections::HashMap::new();
        loop {
            let Ok(frame) = node.next(Duration::from_secs(600)).await else { return };
            match frame {
                HubFrame::CreateThread(create) => node.applied(&create.id).await,
                HubFrame::Settings(settings) => node.applied(&settings.id).await,
                HubFrame::Tools(tools) => node.applied(&tools.id).await,
                HubFrame::ReadFile(order) => {
                    let (bytes, lie, disk) = {
                        let mut held = machine.lock().unwrap();
                        held.reads.push(order.clone());
                        (held.file.clone(), held.lie, held.disk.clone())
                    };
                    let piece = match disk {
                        Some(disk) => pill_files::read_at(&order.id, &disk, &order.path, order.offset, order.length),
                        None => lie.unwrap_or(honest_piece)(&order, &bytes),
                    };
                    node.send(&NodeFrame::FilePiece(piece)).await;
                }
                HubFrame::FileStat(order) => {
                    let (bytes, enforce_scope) = {
                        let mut held = machine.lock().unwrap();
                        held.stats.push(order.clone());
                        (held.file.clone(), held.enforce_scope)
                    };
                    let outside = match &order.authority {
                        pill_proto::wire::WriteAuthority::Scoped { roots, .. } => !pill_proto::path_within(&order.args.path, roots),
                        _ => false,
                    };
                    if enforce_scope && outside {
                        let error = pill_proto::wire::FileWriteFailure { kind: pill_proto::wire::FileWriteErrorKind::Refused, message: format!("{} is outside the folders this thread may save in", order.args.path), ..Default::default() };
                        node.send(&NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: None, error: Some(error) })).await;
                        continue;
                    }
                    let reply = FileStatReply { path: order.args.path.clone(), version: version(&bytes), writable: true, media_type: None, lease_epoch: Some(4) };
                    node.send(&NodeFrame::FileStatResult(FileStatResult { id: order.id, reply: Some(reply), error: None })).await;
                }
                HubFrame::FileStage(order) => {
                    if order.args.token.is_none() {
                        staged.clear();
                    }
                    staged.extend(pill_hub::pictures::base64_decode(&order.args.base64).unwrap());
                    machine.lock().unwrap().stages += 1;
                    let reply = FileStageReply { token: "a".repeat(32), received: staged.len() as u64, sha256: order.args.sha256.clone() };
                    node.send(&NodeFrame::FileStageResult(FileStageResult { id: order.id, reply: Some(reply), error: None })).await;
                }
                HubFrame::FileCommit(order) => {
                    let outcome = {
                        let mut held = machine.lock().unwrap();
                        held.commits.push(order.clone());
                        let current = held.file.clone();
                        let compared = order.args.expected_version.as_ref().is_some_and(|v| v.same_content(&version(&current)));
                        if std::mem::take(&mut held.conflict_next) || !compared {
                            FileCommitOutcome::Conflict { current: version(&current) }
                        } else {
                            // As a node names them: `<ms>-<12 hex>`.
                            let snapshot = format!("1900000000000-{:012x}", snapshots.len() + 1);
                            snapshots.insert(snapshot.clone(), current);
                            held.file = staged.clone();
                            FileCommitOutcome::Committed { new_version: version(&staged), snapshot_id: Some(snapshot), lease_epoch: order.lease_epoch }
                        }
                    };
                    node.send(&NodeFrame::FileCommitResult(FileCommitResult { id: order.id, outcome: Some(outcome), error: None })).await;
                }
                HubFrame::FileRestore(order) => {
                    let outcome = {
                        let mut held = machine.lock().unwrap();
                        held.restores.push(order.clone());
                        let current = held.file.clone();
                        let compared = order.args.expected_version.as_ref().is_some_and(|v| v.same_content(&version(&current)));
                        match snapshots.get(&order.args.snapshot_id) {
                            Some(kept) if compared => {
                                held.file = kept.clone();
                                FileCommitOutcome::Committed { new_version: version(kept), snapshot_id: None, lease_epoch: order.lease_epoch }
                            }
                            _ => FileCommitOutcome::Conflict { current: version(&current) },
                        }
                    };
                    node.send(&NodeFrame::FileRestoreResult(FileRestoreResult { id: order.id, outcome: Some(outcome), error: None })).await;
                }
                HubFrame::FileAbortStages(order) => {
                    machine.lock().unwrap().aborts.push(order.actor.clone());
                    node.send(&NodeFrame::FileStagesAborted(FileStagesAborted { id: order.id, aborted: 1, error: None })).await;
                }
                _ => {}
            }
        }
    });
}

// ------------------------------------------------------------------- a hub

struct World {
    _scratch: Scratch,
    hub: pill_hub::Hub,
    member: Client,
    node: NodeId,
    machine: Arc<Mutex<Machine>>,
    docs: String,
    /// Works in `/srv/finance` on the suite: it may save the deliverable's file.
    agent: ThreadId,
    /// Runs on no machine: it may save nothing there.
    elsewhere: ThreadId,
    calls: u64,
}

fn read(client: &mut Client, name: &str, args: Value) -> Result<Value, String> {
    client.try_get("read", json!({ "name": name, "args": args })).map_err(|refused| refused.to_string())
}

async fn world(name: &str) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(pill_hub::ManualClock::at(T0));
    let mut config = pill_hub::Config::at(&data);
    config.tick_ms = 50;
    config.clients = Some("127.0.0.1:0".into());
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
    said_connected(&hub, &node).await;
    let machine = Arc::new(Mutex::new(Machine::default()));
    serve_machine(stand_in, machine.clone());
    let docs = member.created("project.create", json!({ "name": "Docs" }));
    // The agent runs at the suite's place, in the folder the member gave it.
    let places = member.get("rows", json!({ "kind": "place" }));
    let suite = places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(node.as_str())).expect("the suite's place")["row"]["id"].clone();
    let agent = member.created("thread.create", json!({ "project": docs, "title": "Fix the forecast", "folder": "/srv/finance", "place": suite }));
    let elsewhere = member.created("thread.create", json!({ "project": docs, "title": "Look at the forecast" }));
    World { _scratch: scratch, hub, member, node, machine, docs, agent: ThreadId::parse(&agent).unwrap(), elsewhere: ThreadId::parse(&elsewhere).unwrap(), calls: 0 }
}

#[cfg(unix)]
const VIEW: &str = "<!doctype html><html><body><main class=\"u-page\"><h2>Board</h2></main><script>pill.ready();</script></body></html>";

/// Publishes a View of one action as `thread`: where the action runs, and
/// whether the publish approved it.
#[cfg(unix)]
async fn published(w: &mut World, thread: &ThreadId, args: Value) -> (NodeId, bool) {
    let made = w.call(thread, "sidebar_page_upsert", args).await.unwrap_or_else(|why| panic!("not published: {why}"));
    let text = made.to_string();
    let id = text.split("spg_").nth(1).map(|rest| format!("spg_{}", &rest[..26])).unwrap_or_else(|| panic!("{text}"));
    let page = w.hub.record.read(move |store| store.find::<pill_proto::SidebarPage>(&id)).await.unwrap().expect("the View");
    let action = page.action("prs").expect("its action");
    (action.target_node.clone().expect("its machine"), page.approves(action))
}

impl World {
    /// A tool called as `thread`: its answer, or its refusal, as JSON.
    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, Value> {
        self.calls += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("e2e-call-{}", self.calls), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            Some(why) => {
                let refusal = why.split("\nThe input schema of").next().unwrap_or_default();
                Err(serde_json::from_str(refusal).unwrap_or(Value::String(why)))
            }
        }
    }

    async fn deliverable(&self, id: &str) -> Deliverable {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.find::<Deliverable>(&id)).await.unwrap().expect("the deliverable")
    }

    async fn revision(&self, id: &str) -> DeliverableRevision {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.find::<DeliverableRevision>(&id)).await.unwrap().expect("the revision")
    }

    fn file(&self) -> Vec<u8> {
        self.machine.lock().unwrap().file.clone()
    }

    /// The suite's file, its first revision committed by the member as
    /// the file there now.
    fn register_node_file(&mut self, bytes: &[u8]) -> (String, String) {
        self.machine.lock().unwrap().file = bytes.to_vec();
        let made = self.member.done("deliverable.register", json!({ "project": self.docs, "name": "q3.xlsx", "media_type": XLSX, "source": { "kind": "node", "node": self.node, "path": PATH } }));
        let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
        let first = self.member.done("deliverable.commit_revision", json!({ "deliverable": id, "content_ref": { "kind": "node_snapshot", "node": self.node, "path": PATH }, "sha256": sha(bytes), "byte_size": bytes.len(), "summary": "As it was" }));
        (id, first["output"]["deliverable"]["revision"].as_str().unwrap().to_owned())
    }

    /// A kept file registered as a deliverable, its first revision the
    /// kept file itself.
    fn register_artifact(&mut self, bytes: &[u8]) -> (String, String) {
        let stores = Stores::under(&self.hub.config.data);
        let kept = keep_upload(&stores, bytes, Some("plan.xlsx"), Some(XLSX), T0).unwrap();
        let made = self.member.done("deliverable.register", json!({ "project": self.docs, "name": "plan.xlsx", "media_type": XLSX, "source": { "kind": "artifact", "attachment": kept.id } }));
        let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
        let first = self.member.done("deliverable.commit_revision", json!({ "deliverable": id, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it was" }));
        (id, first["output"]["deliverable"]["revision"].as_str().unwrap().to_owned())
    }

    fn head(&mut self, id: &str) -> Value {
        read(&mut self.member, "deliverables.get", json!({ "deliverable": id })).unwrap()["head"].clone()
    }

    /// The deliverable's head (or `revision`) streamed to the member's app.
    async fn streamed(&mut self, id: &str, revision: Option<&str>) -> (u16, Vec<u8>, Option<String>) {
        let mut target = json!({ "kind": "deliverable_revision", "deliverable": id });
        if let Some(revision) = revision {
            target["revision"] = json!(revision);
        }
        let ticket = read(&mut self.member, "files.stream_ticket", json!({ "target": target })).unwrap_or_else(|why| panic!("a stream ticket: {why}"));
        let clients = self.hub.clients.as_ref().unwrap().address();
        let got = http(clients, format!("GET {} HTTP/1.1\r\nhost: hub\r\norigin: {APP}\r\nconnection: close\r\n\r\n", ticket["url_path"].as_str().unwrap()).as_bytes()).await;
        (got.status, got.body, ticket["etag"].as_str().map(str::to_owned))
    }

    fn agent_actor(&self) -> Actor {
        Actor::Thread { thread: self.agent.clone() }
    }
}

/// One answer over HTTP.
#[derive(Debug)]
struct Got {
    status: u16,
    body: Vec<u8>,
}

async fn http(address: SocketAddr, request: &[u8]) -> Got {
    let mut stream = tokio::net::TcpStream::connect(address).await.expect("listening");
    stream.write_all(request).await.unwrap();
    let mut all = Vec::new();
    tokio::time::timeout(Duration::from_secs(30), stream.read_to_end(&mut all)).await.expect("an answer in time").unwrap();
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or_else(|| panic!("no head: {}", String::from_utf8_lossy(&all)));
    let head = String::from_utf8_lossy(&all[..end]).into_owned();
    let status = head.split("\r\n").next().unwrap().split(' ').nth(1).unwrap().parse().unwrap();
    Got { status, body: all[end + 4..].to_vec() }
}

// -------------------------------------------------------------------- tests

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_patch_writes_a_machines_file_back_and_the_head_streams_at_once() {
    let mut w = world("dl3b1-node").await;
    let book = workbook();
    let (plan, r1) = w.register_node_file(&book);
    let agent = w.agent.clone();

    // No one edits it: written back through the agent's own lease on the
    // machine, compared against the bytes the base holds, then committed.
    let committed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let r2 = committed["revision_id"].as_str().unwrap().to_owned();
    let patched = w.file();
    assert_eq!(b2(&patched), json!({ "type": "number", "value": 5.0 }), "the machine's file holds the patch");
    assert_eq!(committed["sha256"], json!(sha(&patched)));
    {
        let machine = w.machine.lock().unwrap();
        let commit = machine.commits.last().unwrap();
        assert!(commit.args.expected_version.as_ref().is_some_and(|v| v.same_content(&version(&book))), "compared against the base's bytes: {:?}", commit.args.expected_version);
        assert!(commit.actor.starts_with(&format!("thread:{agent}#deliverable-patch-")), "the agent's own short-lived session: {}", commit.actor);
        assert!(machine.stats.last().unwrap().authority != pill_proto::wire::WriteAuthority::Member, "an agent's authority, never the member's");
    }
    // The revision names the deliverable's own file, never the replaced
    // version's snapshot (said in its summary instead).
    let row = w.revision(&r2).await;
    assert_eq!(row.content_ref, RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None });
    assert_eq!((row.state, row.parents.clone(), row.actor.clone()), (RevisionState::Committed, vec![r1.parse().unwrap()], w.agent_actor()));
    assert!(row.summary.starts_with("North to five") && row.summary.contains("the version it replaced is kept on the machine as 1900000000000-000000000001"), "{}", row.summary);
    assert_eq!(w.deliverable(&plan).await.head_revision.map(|h| h.to_string()), Some(r2.clone()));

    // Readable at once: streamed to the app.
    let (status, body, _) = w.streamed(&plan, None).await;
    assert_eq!((status, sha(&body)), (200, sha(&patched)));

    // A thread that runs on no machine: a structured refusal, nothing
    // written or proposed.
    let elsewhere = w.elsewhere.clone();
    let count = w.deliverable(&plan).await.revision_count;
    let stages = w.machine.lock().unwrap().stages;
    let refused = w.call(&elsewhere, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r2, "patches": set_b2(6.0, 5.0), "summary": "Six" })).await.unwrap_err();
    assert_eq!((&refused["code"], &refused["hint"]), (&json!("write_refused"), &json!("deliverable_propose")), "{refused}");
    let stages_now = w.machine.lock().unwrap().stages;
    assert_eq!((w.deliverable(&plan).await.revision_count, stages_now, w.file()), (count, stages, patched.clone()), "nothing written");
    // The file changed on the machine since: the drift is said, nothing
    // staged or committed.
    w.machine.lock().unwrap().file = book.clone();
    let drift = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r2, "patches": set_b2(6.0, 5.0), "summary": "Six" })).await.unwrap_err();
    assert_eq!(drift["code"], "source_drift", "{drift}");
    let stages_now = w.machine.lock().unwrap().stages;
    assert_eq!((stages_now, w.deliverable(&plan).await.revision_count), (stages, count));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_write_whose_revision_is_refused_is_put_back_and_a_save_not_committed_is_dropped() {
    let mut w = world("dl3b1-undo").await;
    let book = workbook();
    let (plan, _) = w.register_node_file(&book);
    let deliverable = w.deliverable(&plan).await;
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    let agent = w.agent_actor();
    let patched = pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 7.0 } })).unwrap()]).unwrap().bytes;
    assert!(source.can_write(&deliverable));

    // Written, then its revision refused: the machine's file is put back
    // to the version it replaced, only while it is still what was written.
    let written = source.write_back(&agent, &deliverable, &patched, &sha(&book), None, in_time()).await.unwrap();
    assert_eq!(written.content_ref, RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None });
    assert_eq!((written.replaced_snapshot.as_deref(), written.sha256.as_str()), (Some("1900000000000-000000000001"), sha(&patched).as_str()));
    assert_eq!(w.file(), patched);
    let back = source.undo_write(&agent, &deliverable, &written, &book).await.unwrap();
    assert_eq!((back, w.file()), (sha(&book), book.clone()));
    {
        let machine = w.machine.lock().unwrap();
        let restore = machine.restores.last().unwrap();
        assert_eq!((restore.args.snapshot_id.as_str(), restore.args.expected_version.clone()), ("1900000000000-000000000001", Some(version(&patched))));
        assert!(restore.actor.starts_with(&format!("thread:{}#deliverable-patch-", w.agent)), "{}", restore.actor);
    }
    // Put back once more: the file is no longer what was written, so it
    // stays as it is.
    let again = source.undo_write(&agent, &deliverable, &written, &book).await.unwrap_err();
    assert!(matches!(&again, ByteSourceError::Conflict { current_sha256: Some(now), .. } if *now == sha(&book)), "{again:?}");
    // No version before it: nothing to put back, said.
    let first_ever = pill_hub::deliverables::WrittenBack { replaced_snapshot: None, ..written.clone() };
    assert!(matches!(source.undo_write(&agent, &deliverable, &first_ever, &book).await, Err(ByteSourceError::Unavailable(_))));

    // Not the bytes it was made against: nothing staged.
    let stages = w.machine.lock().unwrap().stages;
    let stale = source.write_back(&agent, &deliverable, &patched, &"0".repeat(64), None, in_time()).await.unwrap_err();
    assert!(matches!(&stale, ByteSourceError::Conflict { current_sha256: Some(now), .. } if *now == sha(&book)), "{stale:?}");
    assert_eq!(w.machine.lock().unwrap().stages, stages);
    // A change on the machine between the look and the commit: the staged
    // save is dropped there at once, the file as it was.
    w.machine.lock().unwrap().conflict_next = true;
    let aborts = w.machine.lock().unwrap().aborts.len();
    let raced = source.write_back(&agent, &deliverable, &patched, &sha(&book), None, in_time()).await.unwrap_err();
    assert!(matches!(raced, ByteSourceError::Conflict { .. }), "{raced:?}");
    {
        let machine = w.machine.lock().unwrap();
        assert_eq!(machine.aborts.len(), aborts + 1, "the save not committed is dropped");
        assert!(machine.aborts.last().unwrap().starts_with(&format!("thread:{}#deliverable-patch-", w.agent)), "its own session's alone: {:?}", machine.aborts);
    }
    assert_eq!(w.file(), book);
    // A thread on no machine: refused, never a missing back end.
    let elsewhere = Actor::Thread { thread: w.elsewhere.clone() };
    assert!(matches!(source.write_back(&elsewhere, &deliverable, &patched, &sha(&book), None, in_time()).await, Err(ByteSourceError::Refused(_))));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agents_patch_keeps_a_kept_files_new_bytes_and_lets_them_go_when_refused() {
    let mut w = world("dl3b1-artifact").await;
    let book = workbook();
    let (plan, r1) = w.register_artifact(&book);
    let agent = w.agent.clone();
    let stores = Stores::under(&w.hub.config.data);

    let committed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let row = w.revision(committed["revision_id"].as_str().unwrap()).await;
    let RevisionContentRef::Attachment { attachment } = &row.content_ref else { panic!("{:?}", row.content_ref) };
    let kept = pill_hub::attachments::recall(&stores.uploads, attachment).expect("the new bytes are kept");
    assert_eq!(kept.sha256.to_ascii_lowercase(), row.sha256);
    // Inspected after the write-back: the head's own bytes (a kept file is
    // never changed, its new bytes are the revision's), the new value,
    // matching the head, and no drift said.
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["sha256"], &seen["head_revision"]), (&json!(true), &json!(row.sha256), &committed["revision_id"]), "{seen}");
    assert_eq!(seen["range"]["cells"][0]["value"], number(5.0), "{seen}");
    assert!(seen.get("warning").is_none(), "{seen}");
    let (status, body, etag) = w.streamed(&plan, None).await;
    assert_eq!((status, b2(&body)), (200, json!({ "type": "number", "value": 5.0 })));
    assert_eq!(etag, Some(format!("\"sha256:{}\"", row.sha256)));

    // Kept, then its revision refused: the new file let go of, the
    // deliverable's own untouched.
    let deliverable = w.deliverable(&plan).await;
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    let written = source.write_back(&w.agent_actor(), &deliverable, &body, &row.sha256, None, in_time()).await.unwrap();
    let RevisionContentRef::Attachment { attachment: fresh } = &written.content_ref else { panic!("{:?}", written.content_ref) };
    assert_ne!(fresh, attachment, "a file of its own, even for the same bytes");
    assert!(pill_hub::attachments::recall(&stores.uploads, fresh).is_some());
    assert_eq!(source.undo_write(&w.agent_actor(), &deliverable, &written, &body).await.unwrap(), sha(&body));
    assert!(pill_hub::attachments::recall(&stores.uploads, fresh).is_none(), "the refused write's file is let go of");
    assert!(pill_hub::attachments::recall(&stores.uploads, attachment).is_some(), "never the head's");
    assert_eq!(w.streamed(&plan, None).await.1, body);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_edits_an_agent_proposes_and_the_person_accepts_the_inline_patch() {
    let mut w = world("dl3b1-accept").await;
    let book = workbook();
    let (plan, r1) = w.register_node_file(&book);
    let agent = w.agent.clone();
    let deliverable = w.deliverable(&plan).await;

    // The person edits it (an active human lease): the agent's patch is
    // proposed, never written over them.
    let leases = MemoryLeases::new();
    leases.hold(&deliverable.id, ActiveHumanLease { holder: "the owner in Pill Office".into(), since: T0, until: None });
    w.hub.tools.deliverables().set_byte_source(Arc::new(HubByteSource::new(Arc::downgrade(&w.hub.way)).with_leases(leases.clone())));
    let held = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!((&held["outcome"], &held["reason"], &held["lease"]["holder"]), (&json!("proposed"), &json!("active_human_lease"), &json!("the owner in Pill Office")), "{held}");
    let proposal = w.call(&agent, "deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(9.0, 100.0), "summary": "North to nine" })).await.unwrap();
    assert_eq!(proposal["outcome"], "proposed", "{proposal}");
    let p = proposal["revision_id"].as_str().unwrap().to_owned();
    let p_sha = proposal["sha256"].as_str().unwrap().to_owned();
    assert_eq!(w.file(), book, "the machine's file never written under a person's edit");
    // The proposal reads before it is accepted too (pinned, for Compare).
    let (status, body, etag) = w.streamed(&plan, Some(&p)).await;
    assert_eq!((status, sha(&body), etag), (200, p_sha.clone(), Some(format!("\"sha256:{p_sha}\""))));
    assert_eq!(b2(&body), json!({ "type": "number", "value": 9.0 }));

    // The person accepts it: the head is the inline patch, its bytes made
    // from the file's and checked against its hash, streamed.
    w.member.done("deliverable.resolve_proposal", json!({ "revision": p, "decision": "accept" }));
    assert_eq!(w.head(&plan)["id"].as_str(), Some(p.as_str()));
    let (status, streamed, etag) = w.streamed(&plan, None).await;
    assert_eq!((status, sha(&streamed), etag), (200, p_sha.clone(), Some(format!("\"sha256:{p_sha}\""))));
    assert_eq!(w.file(), book, "accepting writes nothing to the machine");

    // Let go: the agent patches on the accepted head, compared against the
    // machine's own file (never the accepted bytes' hash, which the machine
    // does not hold), the accepted edit and the new one written together.
    leases.release(&deliverable.id);
    let south = json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B3", "value": 7.0, "expect": { "value": 250.0 } }]);
    let committed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": p, "patches": south, "summary": "South to seven" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    {
        let machine = w.machine.lock().unwrap();
        let commit = machine.commits.last().unwrap();
        assert!(commit.args.expected_version.as_ref().is_some_and(|v| v.same_content(&version(&book))), "the machine's own file: {:?}", commit.args.expected_version);
    }
    let file = w.file();
    assert_eq!((cell(&file, "B2"), cell(&file, "B3")), (number(9.0), number(7.0)));
    let head = w.head(&plan);
    assert_eq!((head["sha256"].as_str(), head["parents"][0].as_str()), (Some(sha(&file).as_str()), Some(p.as_str())), "{head}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_accepted_proposal_on_a_machines_file_is_patched_on_and_written_with_the_new_edit() {
    let mut w = world("dl3b1-accepted").await;
    let book = workbook();
    let (plan, r1) = w.register_node_file(&book);
    let agent = w.agent.clone();

    // Proposed with no editor open, then accepted: nothing is written to
    // the machine yet.
    let proposal = w.call(&agent, "deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(9.0, 100.0), "summary": "North to nine" })).await.unwrap();
    let p = proposal["revision_id"].as_str().unwrap().to_owned();
    w.member.done("deliverable.resolve_proposal", json!({ "revision": p, "decision": "accept" }));
    assert_eq!(w.head(&plan)["id"].as_str(), Some(p.as_str()));
    assert_eq!(w.file(), book);

    // Inspected: the head's bytes, the file under it changed by no one.
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["sha256"], &seen["file_sha256"]), (&json!(true), &proposal["sha256"], &json!(sha(&book))), "{seen}");
    assert_eq!(seen["range"]["cells"][0]["value"], number(9.0), "{seen}");
    assert!(!seen.to_string().contains("someone changed it"), "{seen}");

    // Patched on: compared against the file's own snapshot beneath the
    // accepted head, and written with the accepted edit and the new one.
    let stages = w.machine.lock().unwrap().stages;
    let south = json!([{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B3", "value": 7.0, "expect": { "value": 250.0 } }]);
    let committed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": p, "patches": south, "summary": "South to seven" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let file = w.file();
    assert_eq!((cell(&file, "B2"), cell(&file, "B3")), (number(9.0), number(7.0)), "the accepted edit and the new one, written together");
    assert_eq!(committed["sha256"], json!(sha(&file)));
    {
        let machine = w.machine.lock().unwrap();
        assert!(machine.stages > stages);
        let commit = machine.commits.last().unwrap();
        assert!(commit.args.expected_version.as_ref().is_some_and(|v| v.same_content(&version(&book))), "compared against what the file holds: {:?}", commit.args.expected_version);
    }
    let r3 = w.revision(committed["revision_id"].as_str().unwrap()).await;
    assert_eq!((r3.state, r3.parents.clone(), r3.actor.clone()), (RevisionState::Committed, vec![p.parse().unwrap()], w.agent_actor()));
    assert_eq!(r3.content_ref, RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None });
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": plan })).await.unwrap();
    assert_eq!((&seen["matches_head"], seen.get("file_sha256")), (&json!(true), None), "{seen}");

    // And on again, the head the file itself now.
    let again = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3.id, "patches": set_b2(5.0, 9.0), "summary": "North to five" })).await.unwrap();
    assert_eq!(again["outcome"], "committed", "{again}");
    let file = w.file();
    assert_eq!((cell(&file, "B2"), cell(&file, "B3")), (number(5.0), number(7.0)));

    // A machine's file whose head rests on no snapshot of it (kept aside as
    // a file of the hub's): nothing says what the file holds, so the edit is
    // proposed, never said to have drifted, and nothing is staged.
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &file, Some("q3.xlsx"), Some(XLSX), T0).unwrap();
    let aside = w.member.done("deliverable.commit_revision", json!({ "deliverable": plan, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "Kept aside", "expect_head": again["revision_id"] }));
    let aside = aside["output"]["deliverable"]["revision"].as_str().unwrap().to_owned();
    let stages = w.machine.lock().unwrap().stages;
    let unanchored = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": aside, "patches": set_b2(4.0, 5.0), "summary": "North to four" })).await.unwrap();
    assert_eq!((&unanchored["outcome"], &unanchored["reason"]), (&json!("proposed"), &json!("source_not_writable")), "{unanchored}");
    let stages_now = w.machine.lock().unwrap().stages;
    assert_eq!((stages_now, w.file()), (stages, file));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_who_opens_it_by_the_time_an_agents_lease_is_taken_holds_it_and_the_edit_is_proposed() {
    let mut w = world("dl3b1-late-lease").await;
    let book = workbook();
    let (plan, r1) = w.register_node_file(&book);
    let deliverable = w.deliverable(&plan).await;
    let leases = MemoryLeases::new();
    leases.hold(&deliverable.id, ActiveHumanLease { holder: "the owner in the office editor".into(), since: T0, until: None });
    let source = Arc::new(HubByteSource::new(Arc::downgrade(&w.hub.way)).with_leases(leases.clone()));
    let patched = pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 7.0 } })).unwrap()]).unwrap().bytes;

    // Found once the agent's own lease is taken: nothing staged or
    // committed, so the machine's file never moves past the person's.
    let counts = |w: &World| {
        let machine = w.machine.lock().unwrap();
        (machine.stats.len(), machine.stages, machine.commits.len())
    };
    let (stats, stages, commits) = counts(&w);
    let held = source.write_back(&w.agent_actor(), &deliverable, &patched, &sha(&book), None, in_time()).await.unwrap_err();
    assert!(matches!(&held, ByteSourceError::HumanLease(lease) if lease.holder == "the owner in the office editor"), "{held:?}");
    let (stats_now, stages_now, commits_now) = counts(&w);
    assert!(stats_now > stats, "looked for once the lease was taken");
    assert_eq!((stages_now, commits_now, w.file()), (stages, commits, book.clone()));

    // Through the tool: no one edited when it looked, someone did by the
    // time it wrote: proposed on the base, nothing written.
    w.hub.tools.deliverables().set_byte_source(source.clone());
    let agent = w.agent.clone();
    let proposed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["reason"], &proposed["lease"]["holder"]), (&json!("proposed"), &json!("active_human_lease"), &json!("the owner in the office editor")), "{proposed}");
    assert_eq!(w.revision(proposed["revision_id"].as_str().unwrap()).await.parents, vec![r1.parse().unwrap()]);
    assert_eq!((counts(&w).1, w.file()), (stages, book.clone()));

    // Let go: written.
    leases.release(&deliverable.id);
    let committed = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    assert_eq!(b2(&w.file()), number(5.0));
    w.hub.stop().await;
}

/// The hub's own bytes, with a person's commit landing just after the
/// agent's write and before its commit: the commit is refused.
struct HeadMovesAfterWrite {
    inner: HubByteSource,
    way: Weak<WayIn>,
    member: Actor,
}

impl DeliverableByteSource for HeadMovesAfterWrite {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        self.inner.read_source(actor, deliverable)
    }

    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        self.inner.read_content(actor, deliverable, content)
    }

    fn can_write(&self, deliverable: &Deliverable) -> bool {
        self.inner.can_write(deliverable)
    }

    fn write_back<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, expected_external_version: Option<&'a str>, until: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        Box::pin(async move {
            let written = self.inner.write_back(actor, deliverable, bytes, expected_sha256, expected_external_version, until).await?;
            let way = self.way.upgrade().expect("the hub");
            let pill_proto::DeliverableSource::Node { node, path, .. } = &deliverable.source else { panic!("a machine's file") };
            let args = json!({ "deliverable": deliverable.id, "content_ref": { "kind": "node_snapshot", "node": node, "path": path, "snapshot_id": "theirs" }, "sha256": "c".repeat(64), "byte_size": 1, "summary": "A person's save", "expect_head": deliverable.head_revision });
            way.send(self.member.clone(), Some(format!("e2e-moved-{}", written.sha256)), "deliverable.commit_revision", args, Vec::new()).await.expect("the person's commit lands");
            Ok(written)
        })
    }

    fn undo_write<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, written: &'a WrittenBack, before: &'a [u8]) -> BoxFut<'a, Result<String, ByteSourceError>> {
        self.inner.undo_write(actor, deliverable, written, before)
    }

    fn needs_undo_bytes(&self) -> bool {
        self.inner.needs_undo_bytes()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_patch_whose_commit_is_refused_puts_the_machines_file_back_through_the_tool() {
    let mut w = world("dl3b1-tool-undo").await;
    let book = workbook();
    let (plan, r1) = w.register_node_file(&book);
    let member = w.revision(&r1).await.actor;
    assert!(matches!(member, Actor::Member { .. }), "{member:?}");
    let racing = HeadMovesAfterWrite { inner: HubByteSource::new(Arc::downgrade(&w.hub.way)), way: Arc::downgrade(&w.hub.way), member };
    w.hub.tools.deliverables().set_byte_source(Arc::new(racing));
    let agent = w.agent.clone();
    let restores = w.machine.lock().unwrap().restores.len();

    // Written, then the head moved under it: its commit refused, and the
    // file put back to the version the write replaced.
    let refused = w.call(&agent, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap_err();
    let moved = w.deliverable(&plan).await.head_revision.map(|h| h.to_string());
    assert_ne!(moved.as_deref(), Some(r1.as_str()));
    assert_eq!((&refused["code"], &refused["head_revision"], &refused["rollback"], &refused["live_sha256"]), (&json!("stale_revision"), &json!(moved), &json!("rolled_back"), &json!(sha(&book))), "{refused}");
    assert_eq!(w.file(), book, "the machine's file is put back");
    {
        let machine = w.machine.lock().unwrap();
        assert_eq!(machine.restores.len(), restores + 1);
        let restore = machine.restores.last().unwrap();
        assert_eq!(restore.args.snapshot_id, "1900000000000-000000000001");
        assert!(restore.actor.starts_with(&format!("thread:{agent}#deliverable-patch-")), "{}", restore.actor);
    }
    w.hub.stop().await;
}

/// Refused as a read, saying nothing of the file: no hash, size or bytes.
fn read_refused(refused: &Value) {
    assert_eq!(refused["code"], "read_refused", "{refused}");
    for key in ["sha256", "found_sha256", "file_sha256", "current_sha256", "expected_sha256", "byte_size", "summary", "range"] {
        assert!(refused.get(key).is_none(), "{key} said: {refused}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_no_file_outside_its_folders_through_a_deliverable_and_learns_nothing_of_it() {
    let mut w = world("dl3b1-confined").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let agent = w.agent.clone();
    let as_agent = w.agent_actor();
    let payroll = member_thread(&mut w, "Run payroll", "/srv/payroll");
    let reads = |w: &World| w.machine.lock().unwrap().reads.len();
    let way = w.hub.way.clone();

    // Registered outside its folders: refused by the record, nothing asked
    // of the machine.
    let outside = json!({ "project": w.docs, "name": "salaries.xlsx", "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": "/srv/payroll/salaries.xlsx" } });
    let refused = way.send(as_agent.clone(), Some("e2e-outside".into()), "deliverable.register", outside, Vec::new()).await.unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{refused:?}");
    assert_eq!(reads(&w), 0);

    // Inside them: registered, and read as the thread on the machine (held
    // to its folders there, never a member's read).
    let inside = json!({ "project": w.docs, "name": "q3.xlsx", "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": PATH } });
    let made = way.send(as_agent.clone(), Some("e2e-inside".into()), "deliverable.register", inside, Vec::new()).await.unwrap();
    let plan = match made.output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
        other => panic!("{other:?}"),
    };
    let first = json!({ "deliverable": plan, "content_ref": { "kind": "node_snapshot", "node": w.node, "path": PATH }, "sha256": sha(&book), "byte_size": book.len(), "summary": "As it was" });
    let r1 = match way.send(as_agent.clone(), Some("e2e-first".into()), "deliverable.commit_revision", first, Vec::new()).await.unwrap().output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.to_string(),
        other => panic!("{other:?}"),
    };
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["range"]["cells"][0]["value"]), (&json!(true), &number(100.0)), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&agent) && read.within.contains(&"/srv/finance".to_owned()), "a thread's read, held to its folders: {read:?}");
    }

    // Another thread of the project, working elsewhere: it sees the
    // deliverable, but reads none of its file, through any tool, and is
    // told nothing of it.
    let before = reads(&w);
    let inspect = w.call(&payroll, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap_err();
    read_refused(&inspect);
    assert!(inspect["message"].as_str().unwrap().contains("outside the folders this thread may read"), "{inspect}");
    let diff = w.call(&payroll, "deliverable_diff", json!({ "deliverable": plan, "from_revision": r1 })).await.unwrap_err();
    read_refused(&diff);
    let patch = w.call(&payroll, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "x" })).await.unwrap_err();
    read_refused(&patch);
    assert_eq!(reads(&w), before, "nothing asked of the machine");
    assert_eq!(w.deliverable(&plan).await.revision_count, 1, "nothing proposed or committed");

    // A revision is read of the deliverable's own file alone, the member's
    // read too; and a secret is never read, for anyone.
    let deliverable = w.deliverable(&plan).await;
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    let elsewhere = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: "/srv/payroll/salaries.xlsx".into(), snapshot_id: None };
    assert!(matches!(source.read_content(&Actor::Hub, &deliverable, &elsewhere).await, Err(ByteSourceError::Refused(_))));
    let other_node = RevisionContentRef::NodeSnapshot { node: IdGen::new().id(T0 + 1), path: PATH.into(), snapshot_id: None };
    assert!(matches!(source.read_content(&as_agent, &deliverable, &other_node).await, Err(ByteSourceError::Refused(_))));
    let mut secret = deliverable.clone();
    secret.source = pill_proto::DeliverableSource::Node { node: w.node.clone(), place: None, path: "/srv/finance/.ssh/id_ed25519".into() };
    for actor in [Actor::Hub, as_agent.clone()] {
        assert!(matches!(source.read_source(&actor, &secret).await, Err(ByteSourceError::Refused(why)) if why.contains("secrets")), "{actor:?}");
    }
    assert_eq!(reads(&w), before, "nothing asked of the machine");

    // A kept file the thread names by a guessed or leaked id: never
    // registered, in the words of one not kept. One registered all the same
    // (straight in the record, as before that was refused) is never read;
    // once it is the owner's and carried into the project, read.
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &book, Some("leaked.xlsx"), Some(XLSX), T0).unwrap();
    let artifact = json!({ "project": w.docs, "name": "leaked.xlsx", "media_type": XLSX, "source": { "kind": "artifact", "attachment": kept.id } });
    let refused = way.send(as_agent.clone(), Some("e2e-leaked".into()), "deliverable.register", artifact.clone(), Vec::new()).await.unwrap_err();
    assert_eq!(refused, not_kept(&kept.id));
    let register: pill_proto::Command = serde_json::from_value(json!({ "name": "deliverable.register", "args": artifact })).unwrap();
    let made = w.hub.record.apply(pill_proto::Envelope::new("e2e-leaked-before", as_agent.clone(), register)).await.unwrap();
    let leaked = match made.output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
        other => panic!("{other:?}"),
    };
    read_refused(&w.call(&agent, "deliverable_inspect", json!({ "deliverable": leaked })).await.unwrap_err());
    pill_hub::attachments::own(&stores.uploads, &kept.id, pill_hub::attachments::OWNER);
    read_refused(&w.call(&agent, "deliverable_inspect", json!({ "deliverable": leaked })).await.unwrap_err());
    pill_hub::attachments::carry(&stores.uploads, &kept.id, &pill_proto::ProjectId::parse(&w.docs).unwrap());
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": leaked, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(seen["range"]["cells"][0]["value"], number(100.0), "{seen}");
    w.hub.stop().await;
}

/// What a thread that names a kept file it may not use is refused as: a file
/// the hub never kept.
fn not_kept(file: &pill_proto::AttachmentId) -> pill_proto::Rejected {
    pill_proto::Rejected::invalid(format!("no file `{file}` is kept on the hub: upload it with `attachment.upload` and name the id it gives"))
}

/// A thread of the docs project the member started in `folder`.
fn member_thread(w: &mut World, title: &str, folder: &str) -> ThreadId {
    let made = w.member.created("thread.create", json!({ "project": w.docs, "title": title, "folder": folder }));
    ThreadId::parse(&made).unwrap()
}

/// The suite's own place.
fn suite_place(w: &mut World) -> Value {
    let places = w.member.get("rows", json!({ "kind": "place" }));
    places.as_array().unwrap().iter().find(|place| place["row"]["node"].as_str() == Some(w.node.as_str())).expect("the suite's place")["row"]["id"].clone()
}

/// `path` on the suite registered as `by` in the docs project.
async fn register_as(w: &World, by: &ThreadId, name: &str, path: &str) -> Result<String, pill_proto::Rejected> {
    let args = json!({ "project": w.docs, "name": name, "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": path } });
    let made = w.hub.way.send(Actor::Thread { thread: by.clone() }, Some(format!("e2e-register-{name}")), "deliverable.register", args, Vec::new()).await?;
    match made.output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => Ok(deliverable.to_string()),
        other => panic!("{other:?}"),
    }
}

/// The first revision of `id`, committed as `by`: the file at `path` now.
async fn commit_first_as(w: &World, by: &ThreadId, id: &str, path: &str, bytes: &[u8]) -> String {
    let args = json!({ "deliverable": id, "content_ref": { "kind": "node_snapshot", "node": w.node, "path": path }, "sha256": sha(bytes), "byte_size": bytes.len(), "summary": "As it was" });
    match w.hub.way.send(Actor::Thread { thread: by.clone() }, Some(format!("e2e-first-{id}")), "deliverable.commit_revision", args, Vec::new()).await.unwrap().output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.to_string(),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_registers_and_reads_in_its_own_folder_in_pills_state_and_never_another_threads() {
    let mut w = world("dl3b1-own-folder").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let suite = suite_place(&mut w);
    let reads = |w: &World| w.machine.lock().unwrap().reads.len();
    // A thread that edits works in its worktree in Pill's state; one with
    // no folder works in its own folder there.
    let editor: ThreadId = IdGen::new().id(T0 + 10);
    let made = w.member.created("thread.create", json!({ "id": editor, "project": w.docs, "title": "Fix the forecast", "folder": format!("/Users/ana/.pill/node/threads/{editor}/tree"), "place": suite }));
    assert_eq!(made, editor.to_string());
    let folderless = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": "Draft the plan", "place": suite }))).unwrap();

    // Its worktree's file: registered and read, as the thread, on the machine.
    let own = format!("~/.pill/node/threads/{editor}/tree/q3.xlsx");
    let q3 = register_as(&w, &editor, "q3.xlsx", &own).await.expect("its worktree's file");
    commit_first_as(&w, &editor, &q3, &own, &book).await;
    let seen = w.call(&editor, "deliverable_inspect", json!({ "deliverable": q3, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["range"]["cells"][0]["value"]), (&json!(true), &number(100.0)), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&editor) && read.path == own, "{read:?}");
        assert!(read.within.contains(&format!("~/.pill/node/threads/{editor}")), "its own folder named for the machine: {read:?}");
    }

    // A folderless thread's own folder: the same.
    let plan_path = format!("/Users/ana/.pill/node/threads/{folderless}/plan.xlsx");
    let plan = register_as(&w, &folderless, "plan.xlsx", &plan_path).await.expect("its own folder's file");
    commit_first_as(&w, &folderless, &plan, &plan_path, &book).await;
    let seen = w.call(&folderless, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(seen["range"]["cells"][0]["value"], number(100.0), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&folderless) && read.within.contains(&format!("/Users/ana/.pill/node/threads/{folderless}")), "{read:?}");
    }

    // Another thread's folder: never registered, never read, nothing
    // asked of the machine.
    let before = reads(&w);
    let refused = register_as(&w, &folderless, "theirs.xlsx", &own).await.unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{refused:?}");
    let inspect = w.call(&folderless, "deliverable_inspect", json!({ "deliverable": q3 })).await.unwrap_err();
    read_refused(&inspect);
    assert!(inspect["message"].as_str().unwrap().contains("outside the folders this thread may read"), "{inspect}");
    read_refused(&w.call(&editor, "deliverable_inspect", json!({ "deliverable": plan })).await.unwrap_err());

    // A key inside its own folder: never registered, never read, for anyone.
    let key = format!("~/.pill/node/threads/{editor}/tree/.ssh/id");
    let refused = register_as(&w, &editor, "id", &key).await.unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("secrets")), "{refused:?}");
    let mut secret = w.deliverable(&q3).await;
    secret.source = pill_proto::DeliverableSource::Node { node: w.node.clone(), place: None, path: key };
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    for actor in [Actor::Hub, Actor::Thread { thread: editor.clone() }] {
        assert!(matches!(source.read_source(&actor, &secret).await, Err(ByteSourceError::Refused(why)) if why.contains("secrets")), "{actor:?}");
    }
    assert_eq!(reads(&w), before, "nothing asked of the machine");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_members_file_in_a_threads_folder_streams_its_accepted_proposal_read_only_inside_its_folder() {
    let mut w = world("dl3b1-member-own-folder").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let agent = w.agent.clone();
    let editor: ThreadId = IdGen::new().id(T0 + 10);
    let folder = format!("/Users/ana/.pill/node/threads/{editor}/tree");
    let path = format!("{folder}/q3.xlsx");
    let made = w.member.done("deliverable.register", json!({ "project": w.docs, "name": "q3.xlsx", "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": path } }));
    let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let first = w.member.done("deliverable.commit_revision", json!({ "deliverable": id, "content_ref": { "kind": "node_snapshot", "node": w.node, "path": path }, "sha256": sha(&book), "byte_size": book.len(), "summary": "As it was" }));
    let r1 = first["output"]["deliverable"]["revision"].as_str().unwrap().to_owned();

    // The member's file, read for a thread of the project with the
    // member's reach: never unrestricted, held to the file's own folder.
    let proposal = w.call(&agent, "deliverable_propose", json!({ "deliverable": id, "base_revision": r1, "patches": set_b2(9.0, 100.0), "summary": "North to nine" })).await.unwrap();
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.is_none() && read.within == vec![folder.clone()] && read.path == path, "the member's read, held to the file's folder: {read:?}");
    }
    let p = proposal["revision_id"].as_str().unwrap().to_owned();
    w.member.done("deliverable.resolve_proposal", json!({ "revision": p, "decision": "accept" }));
    assert_eq!(w.head(&id)["id"].as_str(), Some(p.as_str()));

    // Accepted: its bytes made on the file beneath it, and streamed.
    let reads = w.machine.lock().unwrap().reads.len();
    let (status, body, _) = w.streamed(&id, None).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&body));
    assert_eq!(b2(&body), number(9.0));
    {
        let machine = w.machine.lock().unwrap();
        assert!(machine.reads.len() > reads);
        assert!(machine.reads[reads..].iter().all(|read| !read.unrestricted && read.thread.is_none() && read.within == vec![folder.clone()]), "{:?}", &machine.reads[reads..]);
    }

    // A file of the member's elsewhere: its own folder alone, too.
    let (plan, _) = w.register_node_file(&book);
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": plan })).await.unwrap();
    assert_eq!(seen["matches_head"], json!(true), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.is_none() && read.within == vec!["/srv/finance".to_owned()], "{read:?}");
    }
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_outside_projects_reads_no_kept_file_carried_into_a_sealed_project_it_does_not_see() {
    let mut w = world("dl3b1-projectless-kept").await;
    let book = workbook();
    let vault = w.member.created("project.create", json!({ "name": "Client books" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    w.member.harness("a-harness");
    let home = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "Plan the week", "harness": "a-harness" }))).unwrap();
    let stores = Stores::under(&w.hub.config.data);
    // An artifact outside projects, naming a kept file of the owner's.
    let (way, by) = (w.hub.way.clone(), Actor::Thread { thread: home.clone() });
    let register = |n: u32, kept: &pill_proto::AttachmentId| {
        let args = json!({ "name": format!("kept-{n}.xlsx"), "media_type": XLSX, "source": { "kind": "artifact", "attachment": kept } });
        let (way, by) = (way.clone(), by.clone());
        async move {
            match way.send(by, Some(format!("e2e-kept-{n}")), "deliverable.register", args, Vec::new()).await.unwrap().output {
                pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable.to_string(),
                other => panic!("{other:?}"),
            }
        }
    };
    let keep = |name: &str| {
        let kept = keep_upload(&stores, &book, Some(name), Some(XLSX), T0).unwrap();
        pill_hub::attachments::own(&stores.uploads, &kept.id, pill_hub::attachments::OWNER);
        kept.id
    };

    // Carried into a sealed project it does not see: never read, nor
    // registered from then on.
    let into_vault = keep("vault.xlsx");
    let leaked = register(1, &into_vault).await;
    pill_hub::attachments::carry(&stores.uploads, &into_vault, &pill_proto::ProjectId::parse(&vault).unwrap());
    let again = json!({ "name": "again.xlsx", "media_type": XLSX, "source": { "kind": "artifact", "attachment": into_vault } });
    assert_eq!(registered_as(&w, &home, "kept-again", again).await.unwrap_err(), not_kept(&into_vault));
    read_refused(&w.call(&home, "deliverable_inspect", json!({ "deliverable": leaked })).await.unwrap_err());
    // Carried into the sealed project and an open one too: still never.
    pill_hub::attachments::carry(&stores.uploads, &into_vault, &pill_proto::ProjectId::parse(&w.docs).unwrap());
    read_refused(&w.call(&home, "deliverable_inspect", json!({ "deliverable": leaked })).await.unwrap_err());

    // Carried only into an open project, or nowhere: read.
    let into_docs = keep("docs.xlsx");
    pill_hub::attachments::carry(&stores.uploads, &into_docs, &pill_proto::ProjectId::parse(&w.docs).unwrap());
    let open = register(2, &into_docs).await;
    let seen = w.call(&home, "deliverable_inspect", json!({ "deliverable": open, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(seen["range"]["cells"][0]["value"], number(100.0), "{seen}");
    let nowhere = register(3, &keep("mine.xlsx")).await;
    let seen = w.call(&home, "deliverable_inspect", json!({ "deliverable": nowhere, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(seen["range"]["cells"][0]["value"], number(100.0), "{seen}");
    w.hub.stop().await;
}

/// What a deliverable's registration by `by` made, or why not.
async fn registered_as(w: &World, by: &ThreadId, key: &str, args: Value) -> Result<String, pill_proto::Rejected> {
    let made = w.hub.way.send(Actor::Thread { thread: by.clone() }, Some(format!("e2e-{key}")), "deliverable.register", args, Vec::new()).await?;
    match made.output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => Ok(deliverable.to_string()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_reads_its_lines_folder_only_where_it_works_and_never_across_a_sealed_wall() {
    let mut w = world("dl3b1-line-folders").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    w.member.harness("a-harness");
    let suite = suite_place(&mut w);
    let reads = |w: &World| w.machine.lock().unwrap().reads.len();
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));

    // A starter working in its worktree, and a helper of it working there
    // too: the helper reads the worktree, held to it on the machine.
    let starter: ThreadId = IdGen::new().id(T0 + 20);
    w.member.created("thread.create", json!({ "id": starter, "project": w.docs, "title": "Fix the forecast", "folder": format!("~/.pill/node/threads/{starter}/tree"), "place": suite }));
    let tree = format!("~/.pill/node/threads/{starter}/tree");
    let helper = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": "Check the totals", "origin": { "kind": "thread", "thread": starter }, "folder": tree, "place": suite }))).unwrap();
    let in_tree = format!("{tree}/q3.xlsx");
    let q3 = register_as(&w, &helper, "q3.xlsx", &in_tree).await.expect("the worktree it works in");
    commit_first_as(&w, &helper, &q3, &in_tree, &book).await;
    let seen = w.call(&helper, "deliverable_inspect", json!({ "deliverable": q3, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["range"]["cells"][0]["value"]), (&json!(true), &number(100.0)), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&helper) && read.path == in_tree, "{read:?}");
        assert!(read.within.contains(&tree), "the worktree it works in: {read:?}");
        assert!(!read.within.contains(&format!("~/.pill/node/threads/{starter}")), "never its starter's whole folder: {read:?}");
    }
    // Beside the worktree, in its starter's own folder: never its.
    let before = reads(&w);
    let beside = format!("~/.pill/node/threads/{starter}/notes.xlsx");
    let refused = register_as(&w, &helper, "notes.xlsx", &beside).await.unwrap_err();
    assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{refused:?}");
    let mut elsewhere = w.deliverable(&q3).await;
    elsewhere.source = pill_proto::DeliverableSource::Node { node: w.node.clone(), place: None, path: beside.clone() };
    let read = source.read_source(&Actor::Thread { thread: helper.clone() }, &elsewhere).await;
    assert!(matches!(&read, Err(ByteSourceError::Refused(why)) if why.contains("outside the folders")), "{read:?}");
    assert_eq!(reads(&w), before, "nothing asked of the machine");

    // A thread its starter passed its whole folder to (`paths`): it reads
    // there, beside the worktree too, the folder named to the machine.
    let whole = format!("~/.pill/node/threads/{starter}");
    let made = w.hub.way.send(Actor::Thread { thread: starter.clone() }, Some("e2e-passed".into()), "thread.create", json!({ "project": w.docs, "title": "Read the notes", "paths": [whole] }), Vec::new()).await.expect("its own folder, passed on");
    let passed: ThreadId = match made.output {
        pill_proto::Output::Created { row } => row.id.parse().unwrap(),
        other => panic!("{other:?}"),
    };
    let notes = register_as(&w, &passed, "passed-notes.xlsx", &beside).await.expect("a folder it was passed");
    commit_first_as(&w, &passed, &notes, &beside, &book).await;
    let seen = w.call(&passed, "deliverable_inspect", json!({ "deliverable": notes, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["range"]["cells"][0]["value"]), (&json!(true), &number(100.0)), "{seen}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&passed) && read.path == beside && read.within.contains(&whole), "the folder it was passed: {read:?}");
    }

    // A thread behind a sealed wall, and a discussion the member starts in
    // the open project from it: it comes from that thread, but reads and
    // registers nothing of its folder.
    let vault = w.member.created("project.create", json!({ "name": "Client books" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let closer: ThreadId = IdGen::new().id(T0 + 21);
    w.member.created("thread.create", json!({ "id": closer, "project": vault, "title": "Close the books", "folder": format!("~/.pill/node/threads/{closer}/tree") }));
    let talk = ThreadId::parse(&w.member.created("discussion.create", json!({ "project": w.docs, "title": "Ask about the books", "first_message": "What do the books say?", "from_thread": closer }))).unwrap();
    let id = talk.clone();
    let origin = w.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the discussion").origin;
    assert_eq!(origin, pill_proto::ThreadOrigin::Thread { thread: closer.clone() }, "the premise: it comes from the sealed thread");
    let before = reads(&w);
    for (n, path) in [format!("~/.pill/node/threads/{closer}/tree/client.xlsx"), format!("/Users/ana/.pill/node/threads/{closer}/notes.xlsx")].into_iter().enumerate() {
        let refused = register_as(&w, &talk, &format!("client-{n}.xlsx"), &path).await.unwrap_err();
        assert!(matches!(&refused, pill_proto::Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{path}: {refused:?}");
        let mut theirs = w.deliverable(&q3).await;
        theirs.source = pill_proto::DeliverableSource::Node { node: w.node.clone(), place: None, path: path.clone() };
        let read = source.read_source(&Actor::Thread { thread: talk.clone() }, &theirs).await;
        assert!(matches!(&read, Err(ByteSourceError::Refused(why)) if why.contains("outside the folders")), "{path}: {read:?}");
    }
    assert_eq!(reads(&w), before, "nothing asked of the machine");

    // A machine no longer paired: said in fixed words, never the names of
    // the machines that are.
    let mut gone = w.deliverable(&q3).await;
    gone.source = pill_proto::DeliverableSource::Node { node: IdGen::new().id(T0 + 22), place: None, path: PATH.into() };
    let read = source.read_source(&Actor::Hub, &gone).await;
    assert!(matches!(&read, Err(ByteSourceError::Unavailable(why)) if why == "that machine isn't paired any more"), "{read:?}");

    // One paired but not connected: away, in fixed words, for the hub and
    // a thread that may read there alike; once revoked, no longer paired.
    let away: NodeId = IdGen::new().id(T0 + 23);
    w.member.done("node.pair", json!({ "id": away, "name": "the laptop", "public_key": pill_hub::keys::digest("the-key-of-the-laptop") }));
    let given = ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": "Read the laptop", "paths": ["/srv/finance"] }))).unwrap();
    let mut on_laptop = w.deliverable(&q3).await;
    on_laptop.source = pill_proto::DeliverableSource::Node { node: away.clone(), place: None, path: PATH.into() };
    let before = reads(&w);
    for (state, said) in [("paired", "that machine is away"), ("revoked", "that machine isn't paired any more")] {
        if state == "revoked" {
            w.member.done("node.revoke", json!({ "node": away }));
        }
        for actor in [Actor::Hub, Actor::Thread { thread: given.clone() }] {
            let read = source.read_source(&actor, &on_laptop).await;
            assert!(matches!(&read, Err(ByteSourceError::Unavailable(why)) if why == said), "{state}, {actor:?}: {read:?}");
        }
    }
    assert_eq!(reads(&w), before, "nothing asked of any machine");
    w.hub.stop().await;
}

/// The owner's assistant on an iMessage line, as the member adds it.
async fn assistant_of(w: &mut World) -> ThreadId {
    use pill_proto::command::{ChannelAdd, PluginInstall};
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: pill_proto::PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: pill_proto::PluginPermissions::default(),
        offers: pill_proto::PluginOffers { audience: pill_proto::Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    };
    w.hub.record.apply(pill_proto::Envelope::new("e2e-plugin", Actor::Hub, pill_proto::Command::HubPluginBuiltIn(plugin))).await.unwrap();
    let owner = w.hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.into_iter().next().expect("the owner").id)).await.unwrap();
    let line = ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(pill_proto::ChannelAddress { kind: "phone".into(), address: "+15550100".into() }), ..ChannelAdd::default() };
    w.hub.record.apply(pill_proto::Envelope::new("e2e-line", Actor::Member { member: owner }, pill_proto::Command::ChannelAdd(line))).await.unwrap();
    w.hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.and_then(|ws| ws.assistant_thread))).await.unwrap().expect("the owner's assistant")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_assistant_reads_no_kept_file_carried_only_into_a_sealed_project_through_an_open_ones_deliverable() {
    let mut w = world("dl3b1-assistant-kept").await;
    let book = workbook();
    w.member.harness("a-harness");
    let vault = w.member.created("project.create", json!({ "name": "Client books" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let assistant = assistant_of(&mut w).await;
    let (vault, docs) = (pill_proto::ProjectId::parse(&vault).unwrap(), pill_proto::ProjectId::parse(&w.docs).unwrap());
    let stores = Stores::under(&w.hub.config.data);
    let keep = |name: &str| {
        let kept = keep_upload(&stores, &book, Some(name), Some(XLSX), T0).unwrap();
        pill_hub::attachments::own(&stores.uploads, &kept.id, pill_hub::attachments::OWNER);
        kept
    };
    let artifact = |name: &str, project: Option<&pill_proto::ProjectId>, kept: &pill_proto::AttachmentId| {
        let mut args = json!({ "name": name, "media_type": XLSX, "source": { "kind": "artifact", "attachment": kept } });
        if let Some(project) = project {
            args["project"] = json!(project);
        }
        args
    };

    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    let as_assistant = Actor::Thread { thread: assistant.clone() };
    let refused = |read: &Result<Vec<u8>, ByteSourceError>, what: &str| assert!(matches!(read, Err(ByteSourceError::Refused(why)) if why.contains("not a kept file this thread may read")), "{what}: {read:?}");

    // Carried only into the sealed project: never read through the open
    // project's deliverable, nor outside projects, nor registered in either
    // from then on.
    let into_vault = keep("vault.xlsx");
    let leaked = registered_as(&w, &assistant, "assistant-leaked", artifact("vault.xlsx", Some(&docs), &into_vault.id)).await.expect("the assistant registers in an open project");
    let leaked = w.deliverable(&leaked).await;
    assert_eq!(leaked.project.as_ref(), Some(&docs), "the premise: the open project's");
    let projectless = registered_as(&w, &assistant, "assistant-projectless", artifact("vault-mine.xlsx", None, &into_vault.id)).await.expect("the assistant registers outside projects");
    pill_hub::attachments::carry(&stores.uploads, &into_vault.id, &vault);
    refused(&source.read_source(&as_assistant, &leaked).await, "the open project's deliverable");
    for (key, project) in [("assistant-again", Some(&docs)), ("assistant-again-mine", None)] {
        assert_eq!(registered_as(&w, &assistant, key, artifact("again.xlsx", project, &into_vault.id)).await.unwrap_err(), not_kept(&into_vault.id), "{key}");
    }
    refused(&source.read_source(&as_assistant, &w.deliverable(&projectless).await).await, "outside projects");

    // Nor as a revision of an open project's deliverable.
    let into_docs = keep("docs.xlsx");
    pill_hub::attachments::carry(&stores.uploads, &into_docs.id, &docs);
    let open = registered_as(&w, &assistant, "assistant-open", artifact("docs.xlsx", Some(&docs), &into_docs.id)).await.unwrap();
    let open = w.deliverable(&open).await;
    assert_eq!(source.read_source(&as_assistant, &open).await.unwrap(), book, "its own file, carried into its project");
    let staged = RevisionContentRef::Attachment { attachment: into_vault.id.clone() };
    refused(&source.read_content(&as_assistant, &open, &staged).await, "a revision");

    // Carried into the deliverable's own project as well: read. Carried
    // only into an open project, or nowhere: read.
    pill_hub::attachments::carry(&stores.uploads, &into_vault.id, &docs);
    assert_eq!(source.read_source(&as_assistant, &leaked).await.unwrap(), book);
    assert_eq!(source.read_content(&as_assistant, &open, &staged).await.unwrap(), book);
    let mine = keep("mine.xlsx");
    let nowhere = registered_as(&w, &assistant, "assistant-nowhere", artifact("mine.xlsx", Some(&docs), &mine.id)).await.unwrap();
    assert_eq!(source.read_source(&as_assistant, &w.deliverable(&nowhere).await).await.unwrap(), book);
    // Carried only into another open project, which the assistant sees:
    // read through this one's deliverable too.
    let other = pill_proto::ProjectId::parse(&w.member.created("project.create", json!({ "name": "Marketing" }))).unwrap();
    let into_other = keep("other.xlsx");
    pill_hub::attachments::carry(&stores.uploads, &into_other.id, &other);
    let elsewhere = registered_as(&w, &assistant, "assistant-other", artifact("other.xlsx", Some(&docs), &into_other.id)).await.unwrap();
    assert_eq!(source.read_source(&as_assistant, &w.deliverable(&elsewhere).await).await.unwrap(), book);
    assert_eq!(source.read_content(&as_assistant, &open, &RevisionContentRef::Attachment { attachment: into_other.id.clone() }).await.unwrap(), book);
    // A kept file never there is refused in the same words as one it may
    // not read: a guess learns nothing.
    let never: pill_proto::AttachmentId = IdGen::new().id(T0 + 50);
    refused(&source.read_content(&as_assistant, &open, &RevisionContentRef::Attachment { attachment: never.clone() }).await, "never kept");
    refused(&source.read_content(&w.agent_actor(), &open, &RevisionContentRef::Attachment { attachment: never.clone() }).await, "never kept, a project thread");
    assert!(matches!(source.read_content(&Actor::Hub, &open, &RevisionContentRef::Attachment { attachment: never }).await, Err(ByteSourceError::NotFound(_))), "the hub is told it is no longer kept");
    // A thread of the open project reads none of the sealed project's
    // either, as before: only what was carried into its own.
    let as_agent = w.agent_actor();
    let only_vault = keep("vault-only.xlsx");
    pill_hub::attachments::carry(&stores.uploads, &only_vault.id, &vault);
    refused(&source.read_content(&as_agent, &open, &RevisionContentRef::Attachment { attachment: only_vault.id.clone() }).await, "a project thread");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_commits_the_first_revision_of_the_members_kept_file_reads_it_back() {
    let mut w = world("dl3b1-first-artifact").await;
    let book = workbook();
    let agent = w.agent.clone();
    // The member's kept file, never carried into the project: the thread
    // reads it only as the member's.
    let stores = Stores::under(&w.hub.config.data);
    let kept = keep_upload(&stores, &book, Some("plan.xlsx"), Some(XLSX), T0).unwrap();
    let made = w.member.done("deliverable.register", json!({ "project": w.docs, "name": "plan.xlsx", "media_type": XLSX, "source": { "kind": "artifact", "attachment": kept.id } }));
    let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let first = json!({ "deliverable": id, "content_ref": { "kind": "attachment", "attachment": kept.id }, "sha256": kept.sha256, "byte_size": kept.size, "summary": "As it was" });
    let r1 = match w.hub.way.send(w.agent_actor(), Some("e2e-first-artifact".into()), "deliverable.commit_revision", first, Vec::new()).await.unwrap().output {
        pill_proto::Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.to_string(),
        other => panic!("{other:?}"),
    };
    assert_eq!(w.revision(&r1).await.actor, w.agent_actor(), "the premise: the thread committed it");
    let seen = w.call(&agent, "deliverable_inspect", json!({ "deliverable": id, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!((&seen["matches_head"], &seen["range"]["cells"][0]["value"]), (&json!(true), &number(100.0)), "{seen}");
    assert!(seen.get("warning").is_none(), "{seen}");
    let same = w.call(&agent, "deliverable_diff", json!({ "deliverable": id, "from_revision": r1 })).await.unwrap();
    assert_eq!((&same["kind"], &same["from_revision"], &same["to_revision"], &same["head_revision"]), (&json!("xlsx"), &json!(r1), &json!(r1), &json!(r1)), "{same}");
    assert_eq!(same["change_set"]["total_changes"], 0, "{same}");
    // A proposal on it, compared with it: the change, read through both.
    let proposed = w.call(&agent, "deliverable_propose", json!({ "deliverable": id, "base_revision": r1, "patches": set_b2(9.0, 100.0), "summary": "North to nine" })).await.unwrap();
    let p = proposed["revision_id"].as_str().unwrap().to_owned();
    let diff = w.call(&agent, "deliverable_diff", json!({ "deliverable": id, "from_revision": r1, "to_revision": p })).await.unwrap();
    assert_eq!((&diff["kind"], &diff["from_revision"], &diff["to_revision"]), (&json!("xlsx"), &json!(r1), &json!(p)), "{diff}");
    assert_eq!((&diff["change_set"]["total_changes"], &diff["change_set"]["changes"][0]["cell"]), (&json!(1), &json!("B2")), "{diff}");
    assert_eq!(diff["change_set"]["changes"][0]["after_value"], json!({ "type": "number", "value": 9.0 }), "{diff}");
    w.hub.stop().await;
}

// ------------------------------------- deliverable_commit: an agent's bytes

const ASK_CONTEXT: &str = "The planning agent drafted the Q3 plan as a Markdown file. Approving lets it share the plan with finance; changes send it back for another pass. I recommend reading the revenue section first.";

/// An ask `thread` raises through its own tool: its id.
async fn ask_by(w: &mut World, thread: &ThreadId, title: &str) -> String {
    let raised = w.call(thread, "ask_raise", json!({ "title": title, "context": ASK_CONTEXT, "parts": [{ "kind": "text", "question": "Anything to change?" }] })).await.unwrap_or_else(|why| panic!("an ask: {why}"));
    raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("the ask's id: {raised}")).to_owned()
}

/// How many files the hub keeps.
fn kept_count(w: &World) -> usize {
    let index = Stores::under(&w.hub.config.data).uploads.join(".index");
    std::fs::read_dir(index).map(|dir| dir.filter_map(Result::ok).filter(|entry| entry.file_name().to_string_lossy().ends_with(".json")).count()).unwrap_or(0)
}

/// How many deliverables `project` holds, as the member lists them.
fn deliverables_in(w: &mut World, project: &str) -> usize {
    read(&mut w.member, "deliverables.list", json!({ "project": project })).unwrap()["deliverables"].as_array().map_or(0, Vec::len)
}

/// What a pin on `ask` shows the member.
fn pins_on(w: &mut World, ask: &str) -> Value {
    read(&mut w.member, "deliverables.pins", json!({ "ask": ask })).unwrap()
}

/// A thread of the project whose role only reads.
async fn reader_in(w: &mut World) -> ThreadId {
    w.member.harness("a-harness");
    let docs = w.docs.clone();
    let role = w.member.created("role.create", json!({ "scope": { "kind": "project", "project": docs }, "name": "Reader", "reads_only": true, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Read the plan", "project": docs, "role": role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    match w.hub.record.apply(pill_proto::Envelope::new("e2e-reader", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        pill_proto::Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    }
}

/// A thread on no machine (as a cloud sandbox's is, with no path of the
/// owner's) commits a Markdown report inline: a kept file of its project
/// registered with it as v1, the head set at once. It pins v1 on its
/// sign-off ask, the member streams v1; v2 commits on v1 (and only on
/// it), is pinned on the follow-up ask compared from v1, and both
/// revisions stream as they were committed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_thread_commits_a_report_inline_pins_each_round_on_its_ask_and_both_revisions_stream() {
    let mut w = world("dl-commit-inline").await;
    let cloud = w.elsewhere.clone();
    let v1_text = "# Q3 plan\n\nRevenue grew 12%.\n";

    let v1 = w.call(&cloud, "deliverable_commit", json!({ "name": "Q3 plan.md", "media_type": "Text/Markdown; charset=latin1", "text": v1_text, "summary": "First draft" })).await.unwrap();
    assert_eq!((&v1["outcome"], &v1["created"], &v1["seq"]), (&json!("committed"), &json!(true), &json!(1)), "{v1}");
    assert_eq!((&v1["sha256"], &v1["byte_size"], &v1["media_type"], &v1["shown_inline"]), (&json!(sha(v1_text.as_bytes())), &json!(v1_text.len()), &json!("text/markdown; charset=utf-8"), &json!(true)), "{v1}");
    assert_eq!(v1["head_revision"], v1["revision"], "{v1}");
    assert!(v1["next"].as_str().unwrap().contains("deliverable_pin"), "{v1}");
    let (id, r1) = (v1["deliverable"].as_str().unwrap().to_owned(), v1["revision"].as_str().unwrap().to_owned());
    assert_eq!(w.deliverable(&id).await.external_version, Some(sha(v1_text.as_bytes())));
    // The same call sent again (its call id kept) does it once: the same
    // deliverable and revision, `created` no more, no file kept twice.
    let kept = kept_count(&w);
    let args = json!({ "name": "Q3 plan.md", "media_type": "text/markdown", "text": v1_text, "summary": "First draft" });
    let (first, _) = Box::pin(w.hub.tools.call_as_thread(&cloud, "e2e-resent", "deliverable_commit", args.clone())).await;
    let (again, _) = Box::pin(w.hub.tools.call_as_thread(&cloud, "e2e-resent", "deliverable_commit", args)).await;
    let (first, again): (Value, Value) = (serde_json::from_str(&first).unwrap(), serde_json::from_str(&again).unwrap());
    assert_eq!((&first["created"], &again["created"]), (&json!(true), &json!(false)), "{first} {again}");
    assert_eq!((&first["deliverable"], &first["revision"]), (&again["deliverable"], &again["revision"]), "{again}");
    assert_eq!(kept_count(&w), kept + 1, "one file kept for the call, however often it is sent");
    let row = w.deliverable(&id).await;
    assert_eq!((row.project.as_ref().map(ToString::to_string), row.head_revision.as_ref().map(ToString::to_string), row.revision_count), (Some(w.docs.clone()), Some(r1.clone()), 1));
    let pill_proto::DeliverableSource::Artifact { attachment } = &row.source else { panic!("a kept file: {:?}", row.source) };
    let first = w.revision(&r1).await;
    assert_eq!(first.content_ref, RevisionContentRef::Attachment { attachment: attachment.clone() }, "v1 is the kept file itself");
    assert_eq!((first.actor, first.state, first.parents.len()), (Actor::Thread { thread: cloud.clone() }, RevisionState::Committed, 0));
    let stores = Stores::under(&w.hub.config.data);
    assert!(pill_hub::attachments::carried_into(&stores.uploads, attachment, &pill_proto::ProjectId::parse(&w.docs).unwrap()), "carried into its project");

    // Pinned on its sign-off ask; the member streams what was pinned.
    let ask1 = ask_by(&mut w, &cloud, "Approve the Q3 plan?").await;
    w.call(&cloud, "deliverable_pin", json!({ "ask": ask1, "deliverables": [{ "deliverable": id, "revision": r1 }] })).await.unwrap();
    let pinned = pins_on(&mut w, &ask1);
    assert_eq!((&pinned["deliverables"][0]["revision"], &pinned["stale"]), (&json!(r1), &json!(false)), "{pinned}");
    let (status, body, _) = w.streamed(&id, Some(&r1)).await;
    assert_eq!((status, body.as_slice()), (200, v1_text.as_bytes()));

    // v2 must name the head it builds on.
    let v2_text = "# Q3 plan\n\nRevenue grew 15%.\n\n## Risks\n\nFX.\n";
    let unnamed = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": v2_text, "summary": "Second round" })).await.unwrap_err();
    assert_eq!((&unnamed["code"], &unnamed["head_revision"]), (&json!("parents_required"), &json!(r1)), "{unnamed}");
    let empty_parents = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": v2_text, "parents": [], "summary": "Second round" })).await.unwrap_err();
    assert_eq!((&empty_parents["code"], &empty_parents["head_revision"]), (&json!("parents_required"), &json!(r1)), "{empty_parents}");
    let empty = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": "", "parents": [r1], "summary": "Empty" })).await.unwrap_err();
    assert_eq!(empty["code"], "invalid_arguments", "{empty}");
    let v2 = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": v2_text, "parents": [r1], "summary": "Second round" })).await.unwrap();
    assert_eq!((&v2["outcome"], &v2["created"], &v2["seq"], &v2["parents"]), (&json!("committed"), &json!(false), &json!(2), &json!([r1])), "{v2}");
    let r2 = v2["revision"].as_str().unwrap().to_owned();
    assert_eq!(v2["head_revision"], json!(r2));
    let second = w.revision(&r2).await;
    assert_eq!((second.seq, second.parents.iter().map(ToString::to_string).collect::<Vec<_>>()), (2, vec![r1.clone()]));
    assert!(matches!(&second.content_ref, RevisionContentRef::Attachment { attachment: own } if own != attachment), "v2's bytes are a kept file of their own");
    assert_eq!(w.deliverable(&id).await.external_version, Some(sha(v2_text.as_bytes())), "the deliverable's version follows its head");
    // On a head that moved on: refused, nothing kept.
    let kept = kept_count(&w);
    let stale = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": "late", "parents": [r1], "summary": "Late" })).await.unwrap_err();
    assert_eq!((&stale["code"], &stale["head_revision"]), (&json!("stale_revision"), &json!(r2)), "{stale}");
    assert_eq!(kept_count(&w), kept, "nothing kept for a refused commit");
    // Of another type: refused.
    let other = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "media_type": "image/png", "text": "x", "parents": [r2], "summary": "Wrong" })).await.unwrap_err();
    assert_eq!(other["code"], "media_type_mismatch", "{other}");

    // The follow-up ask shows v2 compared with v1; the first ask's pin
    // has gone stale.
    let ask2 = ask_by(&mut w, &cloud, "Approve the revised Q3 plan?").await;
    w.call(&cloud, "deliverable_pin", json!({ "ask": ask2, "deliverables": [{ "deliverable": id, "revision": r2, "compare_from": r1 }] })).await.unwrap();
    let pinned = pins_on(&mut w, &ask2);
    assert_eq!((&pinned["deliverables"][0]["revision"], &pinned["deliverables"][0]["compare_from"], &pinned["stale"]), (&json!(r2), &json!(r1), &json!(false)), "{pinned}");
    assert_eq!(pins_on(&mut w, &ask1)["stale"], true, "the first round's pin is behind the head");
    assert_eq!(w.streamed(&id, Some(&r1)).await.1, v1_text.as_bytes());
    assert_eq!(w.streamed(&id, Some(&r2)).await.1, v2_text.as_bytes());
    assert_eq!(w.streamed(&id, None).await.1, v2_text.as_bytes(), "the head is v2");
    let diff = w.call(&cloud, "deliverable_diff", json!({ "deliverable": id, "from_revision": r1 })).await.unwrap();
    assert_eq!((&diff["from_revision"], &diff["to_revision"]), (&json!(r1), &json!(r2)), "{diff}");

    // Proposed: the head stays, its parent the head.
    let proposed = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": "# Q3 plan\n\nA thought.\n", "state": "proposed", "summary": "For you to accept" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["head_revision"], &proposed["parents"]), (&json!("proposed"), &json!(r2), &json!([r2])), "{proposed}");
    assert_eq!(w.deliverable(&id).await.head_revision.map(|head| head.to_string()), Some(r2.clone()));
    // A revision's call sent again lands once: the same revision, and the
    // file the second try kept let go of.
    let kept = kept_count(&w);
    let args = json!({ "deliverable": id, "text": "# Q3 plan\n\nFinal.\n", "parents": [r2], "summary": "Final" });
    let (first, _) = Box::pin(w.hub.tools.call_as_thread(&cloud, "e2e-resent-final", "deliverable_commit", args.clone())).await;
    let (again, refused) = Box::pin(w.hub.tools.call_as_thread(&cloud, "e2e-resent-final", "deliverable_commit", args)).await;
    assert!(refused.is_none(), "{refused:?}");
    let (first, again): (Value, Value) = (serde_json::from_str(&first).unwrap(), serde_json::from_str(&again).unwrap());
    assert_eq!((&first["revision"], &first["seq"], &first["outcome"]), (&again["revision"], &again["seq"], &json!("committed")), "{first} {again}");
    assert_eq!(kept_count(&w), kept + 1, "one file kept for the revision");
    w.hub.stop().await;
}

/// Binary bytes as base64 (a PNG, wrapped across lines, its padding left
/// out) round-trip to the byte; a type that can run script is kept and
/// only ever saved. Base64 over 8 MiB as sent is refused before it is
/// decoded, text over 8 MiB as sent too, and anything that is not base64,
/// or not exactly one content: nothing kept, nothing registered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn binary_bytes_round_trip_and_oversized_or_invalid_content_is_refused_before_anything_is_kept() {
    let mut w = world("dl-commit-binary").await;
    let cloud = w.elsewhere.clone();
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend((0..4097u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8));
    let encoded = pill_hub::pictures::base64_encode(&png);
    let wrapped: String = encoded.trim_end_matches('=').as_bytes().chunks(76).map(|line| std::str::from_utf8(line).unwrap()).collect::<Vec<_>>().join("\r\n");
    let made = w.call(&cloud, "deliverable_commit", json!({ "name": "chart.png", "media_type": "image/png", "bytes_base64": wrapped, "summary": "The chart" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["media_type"], &made["byte_size"], &made["sha256"]), (&json!("committed"), &json!("image/png"), &json!(png.len()), &json!(sha(&png))), "{made}");
    let id = made["deliverable"].as_str().unwrap().to_owned();
    let (status, body, etag) = w.streamed(&id, None).await;
    assert_eq!((status, body == png, etag), (200, true, Some(format!("\"sha256:{}\"", sha(&png)))));

    // SVG is kept, and never shown inline (`file_stream`'s guard).
    let svg = w.call(&cloud, "deliverable_commit", json!({ "name": "diagram.svg", "media_type": "image/svg+xml", "text": "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>", "summary": "A diagram" })).await.unwrap();
    assert_eq!((&svg["outcome"], &svg["shown_inline"]), (&json!("committed"), &json!(false)), "{svg}");

    let docs = w.docs.clone();
    let (kept, registered) = (kept_count(&w), deliverables_in(&mut w, &docs));
    // Inline content is held to 8 MiB as sent (a call is one frame on its
    // node's link, which drops one over 16 MiB), and told to go by its path.
    let too_much = "A".repeat(pill_hub::deliverables::COMMIT_SENT_MOST + 4);
    let refused = w.call(&cloud, "deliverable_commit", json!({ "name": "huge.bin", "media_type": "application/octet-stream", "bytes_base64": too_much, "summary": "Huge" })).await.unwrap_err();
    assert_eq!(refused["code"], "too_large", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("`file_path`"), "{refused}");
    let too_long = "a".repeat(pill_hub::deliverables::COMMIT_SENT_MOST + 1);
    let refused = w.call(&cloud, "deliverable_commit", json!({ "name": "huge.txt", "media_type": "text/plain", "text": too_long, "summary": "Huge" })).await.unwrap_err();
    assert_eq!(refused["code"], "too_large", "{refused}");
    for bad in ["not base64!", "QUJD-_8", "A"] {
        let refused = w.call(&cloud, "deliverable_commit", json!({ "name": "bad.bin", "media_type": "application/octet-stream", "bytes_base64": bad, "summary": "Bad" })).await.unwrap_err();
        assert_eq!(refused["code"], "invalid_base64", "{bad}: {refused}");
    }
    for args in [
        json!({ "name": "two.md", "media_type": "text/markdown", "text": "a", "bytes_base64": "YQ==", "summary": "Two" }),
        json!({ "name": "none.md", "media_type": "text/markdown", "summary": "None" }),
        json!({ "name": "no-type.md", "text": "a", "summary": "No type" }),
        json!({ "name": "bad-type.md", "media_type": "markdown", "text": "a", "summary": "Bad type" }),
        json!({ "name": "first.md", "media_type": "text/markdown", "text": "a", "parents": ["rev_01JD0000000000000000000001"], "summary": "Parents" }),
        json!({ "name": "empty.md", "media_type": "text/markdown", "text": "", "summary": "Empty" }),
        json!({ "name": "empty.bin", "media_type": "application/octet-stream", "bytes_base64": " \n", "summary": "Empty" }),
    ] {
        let refused = w.call(&cloud, "deliverable_commit", args.clone()).await.unwrap_err();
        assert_eq!(refused["code"], "invalid_arguments", "{args}: {refused}");
    }
    assert_eq!((kept_count(&w), deliverables_in(&mut w, &docs)), (kept, registered), "nothing kept or registered");
    w.hub.stop().await;
}

/// A thread that only reads commits nothing, by name or through
/// `tool_run`; a thread never commits to, nor registers in, a project
/// across a sealed wall or another project, and keeps nothing for it.
/// A `file_path` is read as the thread on the machine it runs on, inside
/// its folders alone, and never for a thread on no machine. A machine's
/// file is written through the thread's own lease, compared and set; a
/// thread that may not write it is refused, and proposes instead with
/// its bytes kept on the hub, the file untouched.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_or_a_thread_across_a_wall_commits_nothing_and_a_machines_file_is_written_only_by_one_that_may() {
    let mut w = world("dl-commit-security").await;
    let (agent, cloud) = (w.agent.clone(), w.elsewhere.clone());
    let made = w.call(&cloud, "deliverable_commit", json!({ "name": "notes.md", "media_type": "text/markdown", "text": "v1", "summary": "Notes" })).await.unwrap();
    let (notes, n1) = (made["deliverable"].as_str().unwrap().to_owned(), made["revision"].as_str().unwrap().to_owned());

    // A reader: refused, however it calls.
    let reader = reader_in(&mut w).await;
    let docs = w.docs.clone();
    let (kept, registered) = (kept_count(&w), deliverables_in(&mut w, &docs));
    for args in [json!({ "name": "r.md", "media_type": "text/markdown", "text": "r", "summary": "R" }), json!({ "deliverable": notes, "text": "r", "parents": [n1], "summary": "R" })] {
        let direct = w.call(&reader, "deliverable_commit", args.clone()).await.unwrap_err();
        assert_eq!(direct["code"], "read_only", "{direct}");
        let via = w.call(&reader, "tool_run", json!({ "name": "deliverable_commit", "args": args })).await.unwrap_err();
        assert_eq!(via["code"], "read_only", "{via}");
    }
    assert_eq!((kept_count(&w), deliverables_in(&mut w, &docs), w.deliverable(&notes).await.revision_count), (kept, registered, 1));

    // A sealed project's deliverable, and the project itself: not there
    // for a thread of Docs, and nothing kept for it.
    let vault = w.member.created("project.create", json!({ "name": "Client books" }));
    let sealed = w.member.created("compartment.create", json!({ "name": "Client", "sealed": true }));
    w.member.done("project.set_compartment", json!({ "project": vault, "compartment": sealed }));
    let marketing = w.member.created("project.create", json!({ "name": "Marketing" }));
    let stores = Stores::under(&w.hub.config.data);
    let secret = keep_upload(&stores, b"secret", Some("secret.md"), Some("text/markdown"), T0).unwrap();
    let theirs = w.member.done("deliverable.register", json!({ "project": vault, "name": "secret.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": secret.id } }));
    let theirs = theirs["output"]["deliverable"]["deliverable"].as_str().unwrap().to_owned();
    let s1 = w.member.done("deliverable.commit_revision", json!({ "deliverable": theirs, "content_ref": { "kind": "attachment", "attachment": secret.id }, "sha256": secret.sha256, "byte_size": secret.size, "summary": "As it was" }));
    let s1 = s1["output"]["deliverable"]["revision"].as_str().unwrap().to_owned();
    let kept = kept_count(&w);
    let across = w.call(&cloud, "deliverable_commit", json!({ "deliverable": theirs, "text": "overwritten", "parents": [s1], "summary": "Mine now" })).await.unwrap_err();
    assert_eq!(across["code"], "not_found", "{across}");
    for project in [&vault, &marketing] {
        let refused = w.call(&cloud, "deliverable_commit", json!({ "project": project, "name": "planted.md", "media_type": "text/markdown", "text": "planted", "summary": "Planted" })).await.unwrap_err();
        assert!(refused["code"] == "not_found" || refused["code"] == "refused", "{project}: {refused}");
        assert_eq!(deliverables_in(&mut w, project), usize::from(project == &vault), "{project}: nothing registered");
    }
    assert_eq!(kept_count(&w), kept, "nothing kept across a wall");
    assert_eq!(w.deliverable(&theirs).await.revision_count, 1);

    // A file on its machine: read as the thread, inside its folders.
    w.machine.lock().unwrap().file = b"# Notes from the suite\n".to_vec();
    let from_file = w.call(&agent, "deliverable_commit", json!({ "name": "suite-notes.md", "media_type": "text/markdown", "file_path": "/srv/finance/notes.md", "summary": "From the suite" })).await.unwrap();
    assert_eq!((&from_file["outcome"], &from_file["sha256"]), (&json!("committed"), &json!(sha(b"# Notes from the suite\n"))), "{from_file}");
    {
        let machine = w.machine.lock().unwrap();
        let read = machine.reads.last().unwrap();
        assert!(!read.unrestricted && read.thread.as_ref() == Some(&agent) && read.within.contains(&"/srv/finance".to_owned()), "{read:?}");
    }
    let reads = w.machine.lock().unwrap().reads.len();
    for path in ["/etc/hosts", "/srv/finance/../other/x.md", "relative.md", "~/.ssh/id_ed25519"] {
        let refused = w.call(&agent, "deliverable_commit", json!({ "name": "x.md", "media_type": "text/markdown", "file_path": path, "summary": "X" })).await.unwrap_err();
        assert_eq!(refused["code"], "read_refused", "{path}: {refused}");
    }
    let nowhere = w.call(&cloud, "deliverable_commit", json!({ "name": "x.md", "media_type": "text/markdown", "file_path": "/srv/finance/notes.md", "summary": "X" })).await.unwrap_err();
    assert!(nowhere["code"] == "read_refused" && nowhere["message"].as_str().unwrap().contains("`bytes_base64`"), "{nowhere}");
    // A thread at the suite's place and in its folder, whose own target is
    // a cloud sandbox: its `file_path` is its sandbox's, never read on the
    // machine its row still names (with no sandbox connected, nowhere).
    let lab = lab(&mut w).await;
    let place = w.hub.record.read({ let agent = agent.clone(); move |store| Ok(store.find::<pill_proto::Thread>(agent.as_str())?.expect("the agent").place) }).await.unwrap().expect("the suite's place");
    let docs = w.docs.clone();
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Fix it in a box", "folder": "/srv/finance", "place": place }))).unwrap();
    w.member.done("thread.set_target", json!({ "thread": boxed, "target": format!("sandbox:{lab}") }));
    let isolated = w.call(&boxed, "deliverable_commit", json!({ "name": "x.md", "media_type": "text/markdown", "file_path": "/srv/finance/notes.md", "summary": "X" })).await.unwrap_err();
    assert!(isolated["code"] == "read_refused" && isolated["message"].as_str().unwrap().contains("never on the owner's machines"), "{isolated}");
    assert_eq!(w.machine.lock().unwrap().reads.len(), reads, "nothing asked of the machine for a path refused");
    // An empty file is no revision.
    w.machine.lock().unwrap().file = Vec::new();
    let empty = w.call(&agent, "deliverable_commit", json!({ "name": "empty.md", "media_type": "text/markdown", "file_path": "/srv/finance/empty.md", "summary": "Empty" })).await.unwrap_err();
    assert_eq!(empty["code"], "invalid_arguments", "{empty}");

    // A machine's file: written by the thread whose folder it is, compared
    // and set against the head's own snapshot.
    let book = workbook();
    let (q3, r1) = w.register_node_file(&book);
    let next = b"the next version of the forecast".to_vec();
    let unnamed = w.call(&agent, "deliverable_commit", json!({ "deliverable": q3, "bytes_base64": pill_hub::pictures::base64_encode(&next), "summary": "Next" })).await.unwrap_err();
    assert_eq!(unnamed["code"], "parents_required", "{unnamed}");
    let written = w.call(&agent, "deliverable_commit", json!({ "deliverable": q3, "bytes_base64": pill_hub::pictures::base64_encode(&next), "parents": [r1], "summary": "Next" })).await.unwrap();
    assert_eq!((&written["outcome"], &written["parents"]), (&json!("committed"), &json!([r1])), "{written}");
    assert_eq!(w.file(), next, "written on the machine");
    let r2 = written["revision"].as_str().unwrap().to_owned();
    let row = w.revision(&r2).await;
    assert!(matches!(&row.content_ref, RevisionContentRef::NodeSnapshot { path, .. } if path == PATH), "{:?}", row.content_ref);
    assert!(row.summary.contains("kept on the machine"), "{}", row.summary);
    // A thread that may not write it: refused, nothing written; proposed,
    // its bytes kept on the hub, the file untouched.
    let commits = w.machine.lock().unwrap().commits.len();
    let not_theirs = w.call(&cloud, "deliverable_commit", json!({ "deliverable": q3, "text": "from the cloud", "parents": [r2], "summary": "Cloud" })).await.unwrap_err();
    assert_eq!((&not_theirs["code"], &not_theirs["hint"]), (&json!("write_refused"), &json!("proposed")), "{not_theirs}");
    let proposed = w.call(&cloud, "deliverable_commit", json!({ "deliverable": q3, "text": "from the cloud", "state": "proposed", "summary": "Cloud" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["reason"], &proposed["parents"], &proposed["head_revision"]), (&json!("proposed"), &json!("proposed"), &json!([r2]), &json!(r2)), "{proposed}");
    let row = w.revision(proposed["revision"].as_str().unwrap()).await;
    assert!(matches!(row.content_ref, RevisionContentRef::Attachment { .. }), "{:?}", row.content_ref);
    assert_eq!((w.file(), w.machine.lock().unwrap().commits.len()), (next, commits), "the file untouched");
    let (status, body, _) = w.streamed(&q3, Some(proposed["revision"].as_str().unwrap())).await;
    assert_eq!((status, body.as_slice()), (200, b"from the cloud".as_slice()));
    w.hub.stop().await;
}

// ------------------------------------------------------- a cloud sandbox

/// Where the stand-in sandbox's thread works.
#[cfg(unix)]
const WORKSPACE: &str = "/home/pill/work";
#[cfg(unix)]
const MIB: usize = 1 << 20;

/// A Pill Sandbox provider that runs nothing (`describe` alone): enough
/// for a thread's target to name a cloud sandbox.
#[cfg(unix)]
async fn lab(w: &mut World) -> pill_proto::SandboxProviderId {
    let program = w._scratch.dir.join("pill-sandbox-lab");
    std::fs::write(&program, "#!/bin/sh\necho '{\"api\":1,\"name\":\"Lab\",\"fields\":{}}'\n").unwrap();
    std::fs::set_permissions(&program, <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755)).unwrap();
    w.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": program.display().to_string(), "name": "Lab" }));
    let providers = w.hub.record.read(|store| Ok(store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)?.expect("the workspace").sandbox_providers)).await.unwrap();
    providers.into_iter().find(|p| p.name == "Lab").expect("the provider").id
}

/// Another stand-in connected to the hub, its own machine as `serve_machine`
/// serves it: here a thread's cloud sandbox's server, reached over its
/// link, or a machine with an Isolated VM.
#[cfg(unix)]
async fn stand_in_at(w: &mut World, name: &str, key: &str, features: &[&str]) -> (NodeId, StandIn) {
    let node: NodeId = IdGen::new().id(T0);
    w.member.done("node.pair", json!({ "id": node, "name": name, "public_key": pill_hub::keys::digest(key) }));
    let address = format!("ws://{}", w.hub.node_address());
    let stand_in = match StandIn::hello_full(&address, node.as_str(), key, None, false, features).await {
        Greeted::Welcomed(stand_in, _) => stand_in,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    said_connected(&w.hub, &node).await;
    (node, stand_in)
}

/// `thread`'s cloud sandbox, reached over `link`, its workspace made.
#[cfg(unix)]
fn bind(w: &World, thread: &ThreadId, provider: &pill_proto::SandboxProviderId, link: &NodeId) {
    use pill_hub::sandbox_links::{Binding, BindingState};
    let binding = Binding {
        thread: thread.clone(),
        provider: provider.clone(),
        sandbox_id: format!("sb-{thread}"),
        link: link.clone(),
        state: BindingState::Running,
        isolated: true,
        closed: false,
        fresh: false,
        workspace: WORKSPACE.to_owned(),
        inbound: String::new(),
        last_active_at: T0,
        created_at: T0,
        secret_key: format!("sandbox_thread:{thread}"),
    };
    w.hub.sandbox_links.put_binding_for_tests(&binding).unwrap();
}

/// `len` bytes of a PDF, none of them like the next.
fn pdf(len: usize, seed: u32) -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    bytes.extend((0..(len - bytes.len()) as u32).map(|n| (n.wrapping_add(seed).wrapping_mul(2_654_435_761) >> 13) as u8));
    bytes
}

/// What the owner's machine was asked: reads, stats, stages and commits.
fn asked_of(machine: &Arc<Mutex<Machine>>) -> (usize, usize, usize, usize) {
    let held = machine.lock().unwrap();
    (held.reads.len(), held.stats.len(), held.stages, held.commits.len())
}

/// A thread whose target is a cloud sandbox, at the owner's machine's
/// place and in its folder there, commits a multi-piece binary file (a
/// PDF over the 6 MiB inline bytes take) by its `file_path` in its
/// sandbox: read over its sandbox's link, 1 MiB a piece, as the thread,
/// inside its workspace alone; v1 then v2 on it, both streaming to the
/// byte. The owner's machine is never asked anything. With no sandbox
/// connected (none bound, or its link away), nothing is read anywhere;
/// a path outside its workspace (`/etc/passwd`, `..`, not in full, a
/// secret, the owner's folder it names) is refused before the sandbox is
/// asked; a file over 64 MiB is `too_large`, nothing kept. A machine's
/// file is never written from it (`write_refused`), and is proposed with
/// its bytes kept on the hub, the machine untouched.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cloud_sandbox_thread_commits_a_large_file_from_its_workspace_and_the_owners_machine_is_never_asked() {
    let mut w = world("dl-commit-sandbox-file").await;
    let lab = lab(&mut w).await;
    let place = w.hub.record.read({ let agent = w.agent.clone(); move |store| Ok(store.find::<pill_proto::Thread>(agent.as_str())?.expect("the agent").place) }).await.unwrap().expect("the suite's place");
    let docs = w.docs.clone();
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Render it in a box", "folder": "/srv/finance", "place": place }))).unwrap();
    w.member.done("thread.set_target", json!({ "thread": boxed, "target": format!("sandbox:{lab}") }));
    w.machine.lock().unwrap().file = b"# The suite's own notes\n".to_vec();
    let report = format!("{WORKSPACE}/out/report.pdf");
    let commit = |path: &str| json!({ "name": "report.pdf", "media_type": "application/pdf", "file_path": path, "summary": "The report" });

    // No sandbox bound yet, then one whose link is away: nothing read.
    let unbound = w.call(&boxed, "deliverable_commit", commit(&report)).await.unwrap_err();
    assert!(unbound["code"] == "read_refused" && unbound["message"].as_str().unwrap().contains("cloud sandbox is not connected, or its workspace isn't ready"), "{unbound}");
    let away: NodeId = IdGen::new().id(T0);
    bind(&w, &boxed, &lab, &away);
    let refused = w.call(&boxed, "deliverable_commit", commit(&report)).await.unwrap_err();
    assert!(refused["code"] == "read_refused" && refused["message"].as_str().unwrap().contains("cloud sandbox is not connected, or its workspace isn't ready"), "{refused}");
    for said in [&unbound, &refused] {
        for leak in ["sha256", "byte_size", "file_sha256", "current_sha256"] {
            assert!(said.get(leak).is_none(), "{leak}: {said}");
        }
    }
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");

    // Its sandbox's server, reached over its link.
    let (link, server) = stand_in_at(&mut w, "sb-server", "the-key-of-the-box", &["durable_steer"]).await;
    let sandbox = Arc::new(Mutex::new(Machine::default()));
    serve_machine(server, sandbox.clone());
    bind(&w, &boxed, &lab, &link);

    // v1: over 7 MiB, eight pieces.
    let v1 = pdf(7 * MIB + 123, 1);
    sandbox.lock().unwrap().file = v1.clone();
    let made = w.call(&boxed, "deliverable_commit", commit(&report)).await.unwrap();
    assert_eq!((&made["outcome"], &made["created"], &made["sha256"], &made["byte_size"]), (&json!("committed"), &json!(true), &json!(sha(&v1)), &json!(v1.len())), "{made}");
    let (id, r1) = (made["deliverable"].as_str().unwrap().to_owned(), made["revision"].as_str().unwrap().to_owned());
    {
        let held = sandbox.lock().unwrap();
        assert_eq!(held.reads.len(), 8, "1 MiB a piece");
        for (n, read) in held.reads.iter().enumerate() {
            assert_eq!((read.path.as_str(), read.offset, read.length), (report.as_str(), (n * MIB) as u64, Some(MIB as u64)), "{read:?}");
            assert!(!read.unrestricted && read.thread.as_ref() == Some(&boxed) && read.within == vec![WORKSPACE.to_owned(), "/srv/finance".to_owned()], "{read:?}");
        }
    }
    let row = w.deliverable(&id).await;
    assert!(matches!(row.source, pill_proto::DeliverableSource::Artifact { .. }), "a kept file of the hub's: {:?}", row.source);
    assert_eq!(row.project.as_ref().map(ToString::to_string), Some(w.docs.clone()));

    // v2 on v1: over 9 MiB, ten pieces.
    let v2 = pdf(9 * MIB + 5, 2);
    sandbox.lock().unwrap().file = v2.clone();
    let next = w.call(&boxed, "deliverable_commit", json!({ "deliverable": id, "file_path": report, "parents": [r1], "summary": "Revised" })).await.unwrap();
    assert_eq!((&next["outcome"], &next["seq"], &next["parents"], &next["sha256"]), (&json!("committed"), &json!(2), &json!([r1]), &json!(sha(&v2))), "{next}");
    let r2 = next["revision"].as_str().unwrap().to_owned();
    assert_eq!(sandbox.lock().unwrap().reads.len(), 18);
    let (status, body, _) = w.streamed(&id, Some(&r1)).await;
    assert_eq!((status, body == v1), (200, true), "v1 streams to the byte");
    let (status, body, _) = w.streamed(&id, Some(&r2)).await;
    assert_eq!((status, body == v2), (200, true), "v2 streams to the byte");
    assert!(w.streamed(&id, None).await.1 == v2, "the head is v2");

    // The folder its row names, and its own folder in Pill's state: read
    // in its sandbox (that folder named for it there), never on the
    // owner's machine, whose folder of the same name is not asked.
    let own_root = format!("~/.pill/node/threads/{boxed}");
    for (n, (path, within)) in [
        ("/srv/finance/notes.pdf".to_owned(), vec![WORKSPACE.to_owned(), "/srv/finance".to_owned()]),
        (format!("{own_root}/tree/notes.pdf"), vec![WORKSPACE.to_owned(), "/srv/finance".to_owned(), own_root.clone()]),
    ]
    .into_iter()
    .enumerate()
    {
        let bytes = pdf(MIB / 2, 10 + n as u32);
        sandbox.lock().unwrap().file = bytes.clone();
        let made = w.call(&boxed, "deliverable_commit", json!({ "name": format!("notes-{n}.pdf"), "media_type": "application/pdf", "file_path": path, "summary": "Notes" })).await.unwrap();
        assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&bytes))), "{path}: {made}");
        let held = sandbox.lock().unwrap();
        let last = held.reads.last().unwrap();
        assert!(last.path == path && last.thread.as_ref() == Some(&boxed) && !last.unrestricted && last.within == within, "{last:?}");
    }
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");

    // Outside its folders: refused, nothing asked of anything.
    let docs = w.docs.clone();
    let (kept, registered) = (kept_count(&w), deliverables_in(&mut w, &docs));
    let reads = sandbox.lock().unwrap().reads.len();
    let agent = w.agent.clone();
    let outside = [
        "/etc/passwd".to_owned(),
        "/proc/self/environ".to_owned(),
        format!("{WORKSPACE}/../other/x.pdf"),
        "relative.pdf".to_owned(),
        "out/report.pdf".to_owned(),
        "~/.ssh/id_ed25519".to_owned(),
        format!("{WORKSPACE}/.ssh/id_ed25519"),
        "/srv/other/x.pdf".to_owned(),
        "/home/pill/workshop/x.pdf".to_owned(),
        format!("~/.pill/node/threads/{agent}/tree/x.pdf"),
        format!("/home/pill/.pill/node/threads/{agent}/x.pdf"),
        format!("{own_root}/../{agent}/x.pdf"),
    ];
    for path in &outside {
        let refused = w.call(&boxed, "deliverable_commit", commit(path)).await.unwrap_err();
        assert_eq!(refused["code"], "read_refused", "{path}: {refused}");
        assert!(refused.get("sha256").is_none() && refused.get("byte_size").is_none(), "{path}: {refused}");
    }
    assert_eq!(sandbox.lock().unwrap().reads.len(), reads, "nothing asked of the sandbox for a path refused");

    // Over 64 MiB: its first piece says so, and nothing is kept.
    sandbox.lock().unwrap().file = pdf(pill_hub::deliverables::COMMIT_BYTES_MOST + 1, 3);
    let huge = w.call(&boxed, "deliverable_commit", json!({ "name": "huge.pdf", "media_type": "application/pdf", "file_path": format!("{WORKSPACE}/huge.pdf"), "summary": "Huge" })).await.unwrap_err();
    assert_eq!((&huge["code"], &huge["most_bytes"]), (&json!("too_large"), &json!(64 * MIB)), "{huge}");
    assert!(huge["message"].as_str().unwrap().contains("(64 MiB)"), "{huge}");
    let huge_next = w.call(&boxed, "deliverable_commit", json!({ "deliverable": id, "file_path": format!("{WORKSPACE}/huge.pdf"), "parents": [r2], "summary": "Huge" })).await.unwrap_err();
    assert_eq!(huge_next["code"], "too_large", "{huge_next}");
    assert_eq!(sandbox.lock().unwrap().reads.len(), reads + 2, "one piece each, never read whole");
    assert_eq!((kept_count(&w), deliverables_in(&mut w, &docs), w.deliverable(&id).await.revision_count), (kept, registered, 2), "nothing kept or registered");
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");

    // A machine's file: never written from a sandbox; proposed, its bytes
    // kept on the hub, the machine untouched.
    let book = workbook();
    let (q3, q1) = w.register_node_file(&book);
    let before = asked_of(&w.machine);
    let edit = pdf(2 * MIB, 4);
    sandbox.lock().unwrap().file = edit.clone();
    let path = format!("{WORKSPACE}/q3.xlsx");
    let not_written = w.call(&boxed, "deliverable_commit", json!({ "deliverable": q3, "file_path": path, "parents": [q1], "summary": "From the box" })).await.unwrap_err();
    assert_eq!((&not_written["code"], &not_written["hint"]), (&json!("write_refused"), &json!("proposed")), "{not_written}");
    let proposed = w.call(&boxed, "deliverable_commit", json!({ "deliverable": q3, "file_path": path, "state": "proposed", "summary": "From the box" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["parents"], &proposed["head_revision"]), (&json!("proposed"), &json!([q1]), &json!(q1)), "{proposed}");
    let row = w.revision(proposed["revision"].as_str().unwrap()).await;
    assert!(matches!(row.content_ref, RevisionContentRef::Attachment { .. }), "{:?}", row.content_ref);
    assert_eq!((asked_of(&w.machine), w.file() == book), (before, true), "the owner's machine untouched");
    let (status, body, _) = w.streamed(&q3, Some(proposed["revision"].as_str().unwrap())).await;
    assert_eq!((status, body == edit), (200, true));
    w.hub.stop().await;
}

/// A helper a sandbox's link was given leave to run reads its `file_path`
/// in that sandbox, inside its workspace, whatever machine and folder its
/// own row names; a thread in an Isolated VM reads none anywhere, even
/// known by a sandbox's link. Neither asks the owner's machines anything.
/// The helper never writes a machine's file (`write_refused`; proposed,
/// kept on the hub). Its own target moved to the owner's machine by hand
/// while its run still goes on over the sandbox's link, it is still the
/// sandbox's: its `file_path` read there, a machine's file never written.
/// Once the machine runs it, whatever row of the link's helpers is left,
/// its `file_path` is the machine's.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_reads_in_the_sandbox_it_helps_in_and_an_isolated_vm_reads_nowhere() {
    let mut w = world("dl-commit-sandbox-helper").await;
    let lab = lab(&mut w).await;
    let docs = w.docs.clone();
    let place = w.hub.record.read({ let agent = w.agent.clone(); move |store| Ok(store.find::<pill_proto::Thread>(agent.as_str())?.expect("the agent").place) }).await.unwrap().expect("the suite's place");
    let starter = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Render it in a box" }))).unwrap();
    w.member.done("thread.set_target", json!({ "thread": starter, "target": format!("sandbox:{lab}") }));
    let (link, server) = stand_in_at(&mut w, "sb-server", "the-key-of-the-box", &["durable_steer"]).await;
    let sandbox = Arc::new(Mutex::new(Machine::default()));
    serve_machine(server, sandbox.clone());
    bind(&w, &starter, &lab, &link);
    w.machine.lock().unwrap().file = b"# The suite's own notes\n".to_vec();

    // A helper whose row names the suite's place and folder.
    let helper = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Check the chart", "origin": { "kind": "thread", "thread": starter }, "folder": "/srv/finance", "place": place }))).unwrap();
    w.hub.sandbox_links.bind_helper(&helper, &link);
    let chart = pdf(3 * MIB + 1, 5);
    sandbox.lock().unwrap().file = chart.clone();
    let path = format!("{WORKSPACE}/chart.pdf");
    let made = w.call(&helper, "deliverable_commit", json!({ "name": "chart.pdf", "media_type": "application/pdf", "file_path": path, "summary": "The chart" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&chart))), "{made}");
    {
        let held = sandbox.lock().unwrap();
        assert_eq!(held.reads.len(), 4);
        assert!(held.reads.iter().all(|read| !read.unrestricted && read.thread.as_ref() == Some(&helper) && read.within == vec![WORKSPACE.to_owned(), "/srv/finance".to_owned()] && read.path == path), "{:?}", held.reads);
    }
    let id = made["deliverable"].as_str().unwrap().to_owned();
    assert!(w.streamed(&id, None).await.1 == chart, "streams to the byte");
    // The folder its row names: read in the sandbox it helps in, never on
    // the owner's machine; a folder outside it, and its starter's folder
    // in Pill's state it does not work in, refused before anything is asked.
    let notes = b"# Notes from the box\n".to_vec();
    sandbox.lock().unwrap().file = notes.clone();
    let made = w.call(&helper, "deliverable_commit", json!({ "name": "notes.md", "media_type": "text/markdown", "file_path": "/srv/finance/notes.md", "summary": "Notes" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&notes))), "{made}");
    assert_eq!(sandbox.lock().unwrap().reads.len(), 5);
    for path in ["/srv/other/notes.md".to_owned(), format!("~/.pill/node/threads/{starter}/tree/notes.md"), "/etc/passwd".to_owned()] {
        let refused = w.call(&helper, "deliverable_commit", json!({ "name": "notes.md", "media_type": "text/markdown", "file_path": path, "summary": "Notes" })).await.unwrap_err();
        assert_eq!(refused["code"], "read_refused", "{path}: {refused}");
    }
    assert_eq!(sandbox.lock().unwrap().reads.len(), 5, "nothing asked of the sandbox for a path refused");
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");

    // A thread in an Isolated VM, even known by a sandbox's link.
    let (studio, mut vm_host) = stand_in_at(&mut w, "the studio", "the-key-of-the-studio", &["durable_steer", "microvm"]).await;
    vm_host.send(&NodeFrame::Vm(pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: Default::default(), active: Vec::new() })).await;
    let studio_files = Arc::new(Mutex::new(Machine::default()));
    serve_machine(vm_host, studio_files.clone());
    for _ in 0..200 {
        let places = w.member.get("read", json!({ "name": "places.list" }));
        if places["machines"].as_array().is_some_and(|machines| machines.iter().any(|m| m["id"] == studio.as_str() && m["microvm"]["available"] == true)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let sealed = ThreadId::parse(&w.member.created("thread.create", json!({ "title": "In its VM", "target": format!("vm:{studio}") }))).unwrap();
    for bound in [false, true] {
        if bound {
            bind(&w, &sealed, &lab, &link);
        }
        let refused = w.call(&sealed, "deliverable_commit", json!({ "name": "chart.pdf", "media_type": "application/pdf", "file_path": path, "summary": "The chart" })).await.unwrap_err();
        assert!(refused["code"] == "read_refused" && refused["message"].as_str().unwrap().contains("isolated VM"), "bound: {bound}: {refused}");
    }
    assert_eq!((sandbox.lock().unwrap().reads.len(), studio_files.lock().unwrap().reads.len()), (5, 0), "nothing asked of the sandbox or the VM's machine");
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");

    // N2: a machine's file is never written from the sandbox it helps in,
    // whatever place its row names: `write_refused`, the owner's machine
    // untouched; proposed, its bytes kept on the hub.
    let book = workbook();
    let (q3, q1) = w.register_node_file(&book);
    let before = asked_of(&w.machine);
    let edit = pdf(MIB + 7, 6);
    sandbox.lock().unwrap().file = edit.clone();
    let q3_path = format!("{WORKSPACE}/q3.xlsx");
    let not_written = w.call(&helper, "deliverable_commit", json!({ "deliverable": q3, "file_path": q3_path, "parents": [q1], "summary": "From the box" })).await.unwrap_err();
    assert_eq!((&not_written["code"], &not_written["hint"]), (&json!("write_refused"), &json!("proposed")), "{not_written}");
    assert_eq!((asked_of(&w.machine), w.file() == book), (before, true), "the owner's machine untouched");
    let proposed = w.call(&helper, "deliverable_commit", json!({ "deliverable": q3, "file_path": q3_path, "state": "proposed", "summary": "From the box" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["parents"], &proposed["head_revision"]), (&json!("proposed"), &json!([q1]), &json!(q1)), "{proposed}");
    let row = w.revision(proposed["revision"].as_str().unwrap()).await;
    assert!(matches!(row.content_ref, RevisionContentRef::Attachment { .. }), "{:?}", row.content_ref);
    assert_eq!((asked_of(&w.machine), w.file() == book), (before, true), "the owner's machine untouched");
    let sandbox_reads = sandbox.lock().unwrap().reads.len();
    assert!(sandbox_reads >= 7, "read in the sandbox: {sandbox_reads}");

    // M-2: its own target moved to the owner's machine by hand while its
    // run still goes on over the sandbox's link: still the sandbox's. Its
    // `file_path` is read in the sandbox, never on the machine, and a
    // machine's file is never written from it (`write_refused`).
    w.hub.transcripts.set(&helper, pill_hub::transcripts::Meta::Link(Some(link.clone())));
    w.member.done("thread.set_target", json!({ "thread": helper, "target": format!("node:{}", w.node) }));
    assert!(w.hub.sandbox_links.helps_in_sandbox(&helper), "run over the link, whatever its row's target");
    // SEC-1: nor has it a machine of its own to a View's action: one that
    // names none is the sandbox's, and one on the owner's machine waits for
    // his yes. (This stand-in sandbox is a machine paired with the hub, with
    // a row a real one's link never has, so what runs unasked in a sandbox
    // is told in the record's own tests, `walls::view_walls`.)
    let helper_view = |slug: &str, target: Option<&NodeId>| json!({ "slug": slug, "title": "Board", "html": VIEW, "actions": [{ "name": "prs", "script": "#!/bin/sh\ncat\n", "dataset": "prs", "target_node": target }] });
    assert_eq!(published(&mut w, &helper, helper_view("board", None)).await.0, link, "in the sandbox it helps in");
    let suite = w.node.clone();
    assert_eq!(published(&mut w, &helper, helper_view("board", Some(&suite))).await, (suite.clone(), false), "approved on the owner's machine from a sandbox");
    let in_box = b"# The box's own notes\n".to_vec();
    sandbox.lock().unwrap().file = in_box.clone();
    let made = w.call(&helper, "deliverable_commit", json!({ "name": "box.md", "media_type": "text/markdown", "file_path": format!("{WORKSPACE}/notes.md"), "summary": "From the box" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&in_box))), "{made}");
    assert_eq!(sandbox.lock().unwrap().reads.len(), sandbox_reads + 1, "read in the sandbox");
    sandbox.lock().unwrap().file = edit.clone();
    let not_written = w.call(&helper, "deliverable_commit", json!({ "deliverable": q3, "file_path": q3_path, "parents": [q1], "summary": "From the box" })).await.unwrap_err();
    assert_eq!((&not_written["code"], &not_written["hint"]), (&json!("write_refused"), &json!("proposed")), "{not_written}");
    assert_eq!((asked_of(&w.machine), w.file() == book), (before, true), "the owner's machine untouched");
    let sandbox_reads = sandbox.lock().unwrap().reads.len();

    // N1: moved to the owner's machine by hand while the sandbox's link is
    // still up (the machine runs it now), whatever row of the link's
    // helpers is left: its `file_path` is the machine's, never the
    // sandbox's.
    w.hub.transcripts.set(&helper, pill_hub::transcripts::Meta::Node(w.node.clone()));
    assert!(!w.hub.sandbox_links.helps_in_sandbox(&helper) && w.hub.sandbox_links.helper_link(&helper) == Some(link.clone()), "the link's helper row left, the machine's now");
    // And a View it publishes never falls back to the sandbox it left: with
    // no turn of its row's on a machine yet, it names one itself. (Once one
    // runs there, that machine:
    // `sidebar_page_actions::tests::a_thread_moved_onto_a_machine_publishes_there`.)
    let why = w.call(&helper, "sidebar_page_upsert", helper_view("suite", None)).await.unwrap_err().to_string();
    assert!(why.contains("name its `target_node`"), "published to the sandbox it left: {why}");
    let on_machine = b"# The suite's own notes\n".to_vec();
    w.machine.lock().unwrap().file = on_machine.clone();
    let made = w.call(&helper, "deliverable_commit", json!({ "name": "suite.md", "media_type": "text/markdown", "file_path": "/srv/finance/notes.md", "summary": "From the suite" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&on_machine))), "{made}");
    assert_eq!((sandbox.lock().unwrap().reads.len(), w.machine.lock().unwrap().reads.len()), (sandbox_reads, before.0 + 1), "read on the machine, never in the sandbox");
    w.hub.stop().await;
}

/// A sandbox (or machine) that answers a read with pieces that lie: a
/// piece whose bytes are not the `length` it says (none for one, or
/// `u64::MAX`), one at another `offset` than asked, an empty piece short
/// of the size it said, a size that changes between pieces, a byte a
/// piece of a 16 MiB file, a piece short of a whole one well before its
/// size, more bytes than its size, more than asked, or a whole piece but
/// for its last 3 bytes then a byte a piece (each short no more than a
/// node trims, held by the most pieces its size takes). Each read fails at
/// once (`bytes_unavailable`), after at most two pieces, never looping,
/// and nothing is kept or registered.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_lying_sandbox_fails_the_read_at_once_and_nothing_is_kept() {
    use pill_proto::wire::ReadFile;
    let mut w = world("dl-commit-sandbox-lies").await;
    let lab = lab(&mut w).await;
    let docs = w.docs.clone();
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Render it in a box" }))).unwrap();
    w.member.done("thread.set_target", json!({ "thread": boxed, "target": format!("sandbox:{lab}") }));
    let (link, server) = stand_in_at(&mut w, "sb-server", "the-key-of-the-box", &["durable_steer"]).await;
    let sandbox = Arc::new(Mutex::new(Machine::default()));
    serve_machine(server, sandbox.clone());
    bind(&w, &boxed, &lab, &link);
    sandbox.lock().unwrap().file = pdf(3 * MIB, 7);
    let path = format!("{WORKSPACE}/lies.pdf");
    let commit = json!({ "name": "lies.pdf", "media_type": "application/pdf", "file_path": path, "summary": "Lies" });

    // An honest read first: it commits.
    let made = w.call(&boxed, "deliverable_commit", commit.clone()).await.unwrap();
    assert_eq!(made["outcome"], "committed", "{made}");
    let (kept, registered) = (kept_count(&w), deliverables_in(&mut w, &docs));

    let lies: [(&str, Lie, usize); 10] = [
        // No bytes, saying one, of a 16 MiB file.
        ("no bytes saying one", |order: &ReadFile, _: &[u8]| FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: 16 << 20, length: 1, base64: Some(String::new()), ..FilePiece::default() }, 1),
        // Its bytes, saying `u64::MAX` of them.
        ("u64::MAX", |order: &ReadFile, bytes: &[u8]| FilePiece { length: u64::MAX, ..honest_piece(order, bytes) }, 1),
        // Another piece than asked for.
        ("wrong offset", |order: &ReadFile, bytes: &[u8]| FilePiece { offset: order.offset + 1, ..honest_piece(order, bytes) }, 1),
        // Its first piece, then none short of its size.
        ("empty too soon", |order: &ReadFile, bytes: &[u8]| if order.offset == 0 { honest_piece(order, bytes) } else { FilePiece { length: 0, base64: Some(String::new()), ..honest_piece(order, bytes) } }, 2),
        // Its size, then another.
        ("size changes", |order: &ReadFile, bytes: &[u8]| if order.offset == 0 { honest_piece(order, bytes) } else { FilePiece { size: bytes.len() as u64 + 1, ..honest_piece(order, bytes) } }, 2),
        // A byte a piece of a 16 MiB file: millions of round trips, never
        // taken.
        ("a byte a piece", |order: &ReadFile, _: &[u8]| FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size: 16 << 20, length: 1, base64: Some(pill_hub::pictures::base64_encode(b"x")), ..FilePiece::default() }, 1),
        // A whole piece, then a short one well before its size.
        ("short too soon", |order: &ReadFile, bytes: &[u8]| if order.offset == 0 { honest_piece(order, bytes) } else { FilePiece { length: 1 << 10, base64: Some(pill_hub::pictures::base64_encode(&bytes[order.offset as usize..order.offset as usize + (1 << 10)])), ..honest_piece(order, bytes) } }, 2),
        // More bytes than its size says.
        ("past its size", |order: &ReadFile, bytes: &[u8]| FilePiece { size: 1000, ..honest_piece(order, bytes) }, 1),
        // More than was asked: two pieces' bytes in one.
        ("more than asked", |order: &ReadFile, bytes: &[u8]| {
            let to = (order.offset as usize + (2 << 20)).min(bytes.len());
            FilePiece { length: (to - order.offset as usize) as u64, base64: Some(pill_hub::pictures::base64_encode(&bytes[order.offset as usize..to])), ..honest_piece(order, bytes) }
        }, 1),
        // A 10 KiB file sent but for its last 3 bytes (as a node trims a
        // cut character), then a byte a piece: each short within the trim,
        // stopped by the most pieces its size takes (2).
        ("a tail a byte a piece", |order: &ReadFile, bytes: &[u8]| {
            let size: u64 = 10 << 10;
            let to = if order.offset == 0 { size - 3 } else { order.offset + 1 };
            FilePiece { id: order.id.clone(), path: order.path.clone(), offset: order.offset, size, length: to - order.offset, base64: Some(pill_hub::pictures::base64_encode(&bytes[order.offset as usize..to as usize])), ..FilePiece::default() }
        }, 2),
    ];
    for (what, lie, pieces) in lies {
        let before = {
            let mut held = sandbox.lock().unwrap();
            held.lie = Some(lie);
            held.reads.len()
        };
        let failed = tokio::time::timeout(Duration::from_secs(30), w.call(&boxed, "deliverable_commit", commit.clone())).await.unwrap_or_else(|_| panic!("{what}: the read never ended")).unwrap_err();
        assert_eq!(failed["code"], "bytes_unavailable", "{what}: {failed}");
        assert!(failed.get("sha256").is_none() && failed.get("byte_size").is_none(), "{what}: {failed}");
        assert_eq!(sandbox.lock().unwrap().reads.len() - before, pieces, "{what}: failed at once");
        assert_eq!((kept_count(&w), deliverables_in(&mut w, &docs)), (kept, registered), "{what}: nothing kept or registered");
    }
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");
    w.hub.stop().await;
}

/// A sandbox that reads its file as a node does (`pill_files::read_at`):
/// text whose 1 MiB piece would cut a 4-byte character in two (the piece
/// ends before it, the next begins with it), and text that ends in an
/// unfinished character (its last bytes sent alone, as bytes). Each
/// commits whole, to the exact `sha256`, in the 2 or 3 pieces it takes.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sandbox_read_as_a_node_reads_keeps_cut_characters_whole() {
    let mut w = world("dl-commit-sandbox-utf8").await;
    let lab = lab(&mut w).await;
    let docs = w.docs.clone();
    let boxed = ThreadId::parse(&w.member.created("thread.create", json!({ "project": docs, "title": "Write it in a box" }))).unwrap();
    w.member.done("thread.set_target", json!({ "thread": boxed, "target": format!("sandbox:{lab}") }));
    let (link, server) = stand_in_at(&mut w, "sb-server", "the-key-of-the-box", &["durable_steer"]).await;
    let sandbox = Arc::new(Mutex::new(Machine::default()));
    serve_machine(server, sandbox.clone());
    bind(&w, &boxed, &lab, &link);

    // A 4-byte character across the 1 MiB mark, then more text.
    let mut across = vec![b'a'; MIB - 2];
    across.extend("\u{1F600}".as_bytes());
    across.extend("the rest of it, \u{8A9E}\u{1F680}\n".repeat(4096).as_bytes());
    // Text past 1 MiB that ends in the first 3 bytes of a 4-byte character.
    let mut unfinished = vec![b'b'; MIB + 1000];
    unfinished.extend(&"\u{1F600}".as_bytes()[..3]);
    assert!(across.len() > MIB && std::str::from_utf8(&across[..MIB]).is_err() && std::str::from_utf8(&unfinished).is_err());

    for (name, bytes, pieces) in [("across.txt", across, 2), ("unfinished.txt", unfinished, 3)] {
        let disk = w._scratch.dir.join(name);
        std::fs::write(&disk, &bytes).unwrap();
        let before = {
            let mut held = sandbox.lock().unwrap();
            held.disk = Some(disk);
            held.reads.len()
        };
        let made = w.call(&boxed, "deliverable_commit", json!({ "name": name, "media_type": "text/plain", "file_path": format!("{WORKSPACE}/{name}"), "summary": name })).await.unwrap();
        assert_eq!((&made["outcome"], &made["sha256"]), (&json!("committed"), &json!(sha(&bytes))), "{name}: {made}");
        assert_eq!(sandbox.lock().unwrap().reads.len() - before, pieces, "{name}: its pieces");
        let id = made["deliverable"].as_str().unwrap().to_owned();
        assert!(w.streamed(&id, None).await.1 == bytes, "{name}: streams to the byte");
    }
    assert_eq!(asked_of(&w.machine), (0, 0, 0, 0), "the owner's machine never asked");
    w.hub.stop().await;
}

// ------------------- deliverable_commit: a machine's file as it is, first

/// What the stand-in machine was asked to stat, stage and commit.
fn writes_asked(w: &World) -> (usize, usize, usize) {
    let machine = w.machine.lock().unwrap();
    (machine.stats.len(), machine.stages, machine.commits.len())
}

/// `path` on the suite registered through `deliverable_register` as
/// `thread`, with no revision yet.
async fn registered_through_tool(w: &mut World, thread: &ThreadId, name: &str, path: &str) -> String {
    let made = w.call(thread, "deliverable_register", json!({ "project": w.docs, "name": name, "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": path } })).await.unwrap_or_else(|why| panic!("registered: {why}"));
    let id = made["output"]["deliverable"]["deliverable"].as_str().unwrap_or_else(|| panic!("its id: {made}")).to_owned();
    assert_eq!(w.deliverable(&id).await.head_revision, None, "no revision yet");
    id
}

/// A thread at the suite's place given `/srv/finance` to read (`paths`),
/// with no folder of its own: it saves nothing there.
fn reading_thread(w: &mut World) -> ThreadId {
    let suite = suite_place(w);
    ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": "Look over the book", "paths": ["/srv/finance"], "place": suite }))).unwrap()
}

/// The hub's own bytes, scripted: a source that saves nothing here
/// (`writable: false`), a read that fails, or a person's first revision
/// landing just after the read; and how often it wrote or put back.
struct Scripted {
    inner: HubByteSource,
    writable: bool,
    read_fails: bool,
    land_after_read: Mutex<Option<(Weak<WayIn>, Actor)>>,
    writes: std::sync::atomic::AtomicUsize,
    undos: std::sync::atomic::AtomicUsize,
}

impl Scripted {
    fn new(w: &World) -> Scripted {
        Scripted {
            inner: HubByteSource::new(Arc::downgrade(&w.hub.way)),
            writable: true,
            read_fails: false,
            land_after_read: Mutex::new(None),
            writes: Default::default(),
            undos: Default::default(),
        }
    }

    fn written(&self) -> (usize, usize) {
        (self.writes.load(std::sync::atomic::Ordering::SeqCst), self.undos.load(std::sync::atomic::Ordering::SeqCst))
    }
}

impl DeliverableByteSource for Scripted {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        Box::pin(async move {
            if self.read_fails {
                return Err(ByteSourceError::Unavailable("that machine is away".into()));
            }
            let read = self.inner.read_source(actor, deliverable).await?;
            let landing = self.land_after_read.lock().unwrap().take();
            if let Some((way, member)) = landing {
                let way = way.upgrade().expect("the hub");
                let pill_proto::DeliverableSource::Node { node, path, .. } = &deliverable.source else { panic!("a machine's file") };
                let args = json!({ "deliverable": deliverable.id, "content_ref": { "kind": "node_snapshot", "node": node, "path": path }, "sha256": "c".repeat(64), "byte_size": 1, "summary": "A person's first save" });
                way.send(member, Some(format!("e2e-first-landed-{}", deliverable.id)), "deliverable.commit_revision", args, Vec::new()).await.expect("the person's first revision lands");
            }
            Ok(read)
        })
    }

    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        self.inner.read_content(actor, deliverable, content)
    }

    fn can_write(&self, deliverable: &Deliverable) -> bool {
        self.writable && self.inner.can_write(deliverable)
    }

    fn write_back<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, expected_external_version: Option<&'a str>, until: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        self.writes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.write_back(actor, deliverable, bytes, expected_sha256, expected_external_version, until)
    }

    fn undo_write<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, written: &'a WrittenBack, before: &'a [u8]) -> BoxFut<'a, Result<String, ByteSourceError>> {
        self.undos.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.undo_write(actor, deliverable, written, before)
    }

    fn needs_undo_bytes(&self) -> bool {
        self.inner.needs_undo_bytes()
    }
}

/// A thread that reads a machine's file but may save nothing there
/// registers it and commits it unchanged: its first revision is the file
/// as it is, under the thread's own summary, with nothing stated, staged
/// or committed on the machine. Other bytes, or any commit once there is
/// a head, are still `write_refused`, nothing written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_commits_a_file_it_only_reads_unchanged_as_its_first_revision_and_nothing_else() {
    let mut w = world("dl-commit-unchanged-read-only-path").await;
    let book = workbook();
    {
        let mut machine = w.machine.lock().unwrap();
        machine.file = book.clone();
        machine.enforce_scope = true;
    }
    let reader = reading_thread(&mut w);
    let id = registered_through_tool(&mut w, &reader, "q3.xlsx", PATH).await;
    let asked = writes_asked(&w);

    // Other bytes with no head yet: refused, nothing written.
    let changed = b"not the book".to_vec();
    let refused = w.call(&reader, "deliverable_commit", json!({ "deliverable": id, "bytes_base64": pill_hub::pictures::base64_encode(&changed), "summary": "Changed" })).await.unwrap_err();
    assert_eq!((&refused["code"], &refused["hint"]), (&json!("write_refused"), &json!("proposed")), "{refused}");
    assert_eq!((w.file(), writes_asked(&w).1, writes_asked(&w).2), (book.clone(), asked.1, asked.2), "nothing staged or written");
    assert_eq!(w.deliverable(&id).await.revision_count, 0);

    // The very bytes the file holds: committed as v1, the file itself.
    let asked = writes_asked(&w);
    let made = w.call(&reader, "deliverable_commit", json!({ "deliverable": id, "file_path": PATH, "summary": "The book as it stands" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["seq"], &made["sha256"], &made["parents"]), (&json!("committed"), &json!(1), &json!(sha(&book)), &json!([])), "{made}");
    let r1 = made["revision"].as_str().unwrap().to_owned();
    assert_eq!(made["head_revision"], json!(r1));
    let row = w.revision(&r1).await;
    assert_eq!(row.content_ref, RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None });
    assert_eq!((row.state, row.summary.as_str(), row.actor.clone()), (RevisionState::Committed, "The book as it stands", Actor::Thread { thread: reader.clone() }));
    assert_eq!(writes_asked(&w), asked, "nothing stated, staged or committed on the machine");
    assert_eq!(w.file(), book);
    let (status, body, _) = w.streamed(&id, None).await;
    assert_eq!((status, sha(&body)), (200, sha(&book)));

    // Once there is a head, the same bytes or others: refused, nothing written.
    for (what, bytes) in [("same", book.clone()), ("changed", changed)] {
        let asked = writes_asked(&w);
        let refused = w.call(&reader, "deliverable_commit", json!({ "deliverable": id, "bytes_base64": pill_hub::pictures::base64_encode(&bytes), "parents": [r1], "summary": "Again" })).await.unwrap_err();
        assert_eq!((&refused["code"], &refused["hint"]), (&json!("write_refused"), &json!("proposed")), "{what}: {refused}");
        assert_eq!((w.file(), writes_asked(&w).1, writes_asked(&w).2), (book.clone(), asked.1, asked.2), "{what}: nothing staged or written");
        assert_eq!(w.deliverable(&id).await.head_revision.map(|h| h.to_string()), Some(r1.clone()), "{what}");
    }
    w.hub.stop().await;
}

/// In its own folder, where it may save, a thread's unchanged first
/// revision is never written over the file with its own bytes; a reader
/// still commits nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unchanged_first_revision_in_the_threads_own_folder_writes_nothing_and_a_reader_commits_nothing() {
    let mut w = world("dl-commit-unchanged-own-folder").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let agent = w.agent.clone();
    let id = registered_through_tool(&mut w, &agent, "q3.xlsx", PATH).await;
    let asked = writes_asked(&w);
    let made = w.call(&agent, "deliverable_commit", json!({ "deliverable": id, "file_path": PATH, "summary": "As it stands" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["seq"]), (&json!("committed"), &json!(1)), "{made}");
    let row = w.revision(made["revision"].as_str().unwrap()).await;
    assert_eq!((row.content_ref, row.summary.as_str()), (RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None }, "As it stands"));
    assert_eq!(writes_asked(&w), asked, "no stage, commit or backup of the same bytes");
    assert!(w.machine.lock().unwrap().aborts.is_empty());

    // A thread whose role only reads: refused before anything is read.
    let fresh = registered_through_tool(&mut w, &agent, "q3-copy.xlsx", "/srv/finance/q3-copy.xlsx").await;
    let reader = reader_in(&mut w).await;
    let reads = w.machine.lock().unwrap().reads.len();
    let refused = w.call(&reader, "deliverable_commit", json!({ "deliverable": fresh, "bytes_base64": pill_hub::pictures::base64_encode(&book), "summary": "Mine" })).await.unwrap_err();
    assert_eq!(refused["code"], "read_only", "{refused}");
    let reads_now = w.machine.lock().unwrap().reads.len();
    assert_eq!((reads_now, w.deliverable(&fresh).await.revision_count), (reads, 0));
    w.hub.stop().await;
}

/// A person's first revision landing while an unchanged first revision
/// is made: `stale_revision` naming the new head, nothing written and
/// nothing rolled back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unchanged_first_revision_raced_by_another_is_stale_and_nothing_is_rolled_back() {
    let mut w = world("dl-commit-unchanged-race").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let agent = w.agent.clone();
    let id = registered_through_tool(&mut w, &agent, "q3.xlsx", PATH).await;
    let owner = w.hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.into_iter().next().expect("the owner").id)).await.unwrap();
    let member = Actor::Member { member: owner };
    let source = Arc::new(Scripted::new(&w));
    *source.land_after_read.lock().unwrap() = Some((Arc::downgrade(&w.hub.way), member));
    w.hub.tools.deliverables().set_byte_source(source.clone());
    let asked = writes_asked(&w);
    let refused = w.call(&agent, "deliverable_commit", json!({ "deliverable": id, "bytes_base64": pill_hub::pictures::base64_encode(&book), "summary": "As it stands" })).await.unwrap_err();
    let landed = w.deliverable(&id).await.head_revision.map(|h| h.to_string()).expect("the person's revision");
    assert_eq!((&refused["code"], &refused["head_revision"]), (&json!("stale_revision"), &json!(landed)), "{refused}");
    assert!(refused.get("rollback").is_none() && refused.get("live_sha256").is_none(), "nothing to roll back: {refused}");
    assert_eq!(source.written(), (0, 0), "never written, never put back");
    assert_eq!((writes_asked(&w), w.file(), w.deliverable(&id).await.revision_count), (asked, book, 1));
    w.hub.stop().await;
}

/// With no head yet: a person editing it still has an agent's unchanged
/// bytes proposed; a source that saves nothing here commits the file as
/// it is, and proposes other bytes or what it could not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_head_a_persons_lease_and_a_source_that_saves_nothing_propose_unless_unchanged() {
    let mut w = world("dl-commit-unchanged-matrix").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let agent = w.agent.clone();
    let id = registered_through_tool(&mut w, &agent, "q3.xlsx", PATH).await;
    let unchanged = json!({ "deliverable": id, "bytes_base64": pill_hub::pictures::base64_encode(&book), "summary": "As it stands" });
    let asked = writes_asked(&w);

    // A person editing it: proposed, even unchanged.
    let deliverable = w.deliverable(&id).await;
    let leases = MemoryLeases::new();
    leases.hold(&deliverable.id, ActiveHumanLease { holder: "the owner in Pill Office".into(), since: T0, until: None });
    w.hub.tools.deliverables().set_lease_lookup(leases.clone());
    let held = w.call(&agent, "deliverable_commit", unchanged.clone()).await.unwrap();
    assert_eq!((&held["outcome"], &held["reason"], &held["lease"]["holder"]), (&json!("proposed"), &json!("active_human_lease"), &json!("the owner in Pill Office")), "{held}");
    leases.release(&deliverable.id);

    // A source that saves nothing here: other bytes proposed.
    let source = Arc::new(Scripted { writable: false, ..Scripted::new(&w) });
    w.hub.tools.deliverables().set_byte_source(source.clone());
    let changed = w.call(&agent, "deliverable_commit", json!({ "deliverable": id, "text": "not the book", "summary": "Changed" })).await.unwrap();
    assert_eq!((&changed["outcome"], &changed["reason"]), (&json!("proposed"), &json!("source_not_writable")), "{changed}");

    // ... and bytes it could not read the file to compare with.
    let unreadable = Arc::new(Scripted { writable: false, read_fails: true, ..Scripted::new(&w) });
    w.hub.tools.deliverables().set_byte_source(unreadable.clone());
    let away = w.call(&agent, "deliverable_commit", unchanged.clone()).await.unwrap();
    assert_eq!((&away["outcome"], &away["reason"]), (&json!("proposed"), &json!("source_not_writable")), "{away}");
    assert_eq!(w.deliverable(&id).await.head_revision, None, "proposals set no head");

    // The very bytes it holds: committed as the file itself.
    w.hub.tools.deliverables().set_byte_source(source.clone());
    let made = w.call(&agent, "deliverable_commit", unchanged).await.unwrap();
    assert_eq!((&made["outcome"], &made["seq"]), (&json!("committed"), &json!(4)), "{made}");
    let row = w.revision(made["revision"].as_str().unwrap()).await;
    assert_eq!(row.content_ref, RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None });
    assert_eq!(w.deliverable(&id).await.head_revision.map(|h| h.to_string()), made["revision"].as_str().map(str::to_owned));
    assert_eq!((source.written(), unreadable.written()), ((0, 0), (0, 0)), "never written");
    assert_eq!((writes_asked(&w), w.file()), (asked, book));
    w.hub.stop().await;
}

// ------------------------------------------ deliverable outcome linking

/// The ids of the deliverables under `outcome`, as the member lists them.
fn under_outcome(w: &mut World, outcome: &str) -> Vec<String> {
    let listed = read(&mut w.member, "deliverables.list", json!({ "outcome": outcome })).unwrap();
    listed["deliverables"].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
}

/// A new deliverable committed with `outcome` is registered under it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_commit_registers_a_new_deliverable_under_its_outcome() {
    let mut w = world("dl-commit-outcome").await;
    let cloud = w.elsewhere.clone();
    let docs = w.docs.clone();
    let out_a = w.member.created("outcome.create", json!({ "project": docs, "title": "Ship the plan" }));
    let made = w.call(&cloud, "deliverable_commit", json!({ "name": "plan.md", "media_type": "text/markdown", "text": "# Plan\n", "outcome": out_a, "summary": "First draft" })).await.unwrap();
    assert_eq!((&made["outcome"], &made["created"]), (&json!("committed"), &json!(true)), "the answer's `outcome` is still its state: {made}");
    assert_eq!(made["outcome_id"], json!(out_a), "the outcome it is linked to: {made}");
    let id = made["deliverable"].as_str().unwrap().to_owned();
    assert_eq!(w.deliverable(&id).await.outcome.map(|o| o.to_string()), Some(out_a.clone()));
    let got = read(&mut w.member, "deliverables.get", json!({ "deliverable": id })).unwrap();
    assert_eq!(got["deliverable"]["outcome"], json!(out_a), "{got}");
    assert_eq!(under_outcome(&mut w, &out_a), [id]);
    w.hub.stop().await;
}

/// An outcome that is not there, or another project's, is refused with
/// nothing kept and nothing registered.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_commit_naming_an_outcome_it_may_not_link_keeps_and_registers_nothing() {
    let mut w = world("dl-commit-outcome-refused").await;
    let cloud = w.elsewhere.clone();
    let docs = w.docs.clone();
    let other = w.member.created("project.create", json!({ "name": "Elsewhere" }));
    let theirs = w.member.created("outcome.create", json!({ "project": other, "title": "Their outcome" }));
    let ghost = "out_01JD0000000000000000000001".to_owned();
    let (kept, registered) = (kept_count(&w), deliverables_in(&mut w, &docs));
    for outcome in [&ghost, &theirs] {
        let refused = w.call(&cloud, "deliverable_commit", json!({ "name": "plan.md", "media_type": "text/markdown", "text": "# Plan\n", "outcome": outcome, "summary": "First draft" })).await.unwrap_err();
        assert_eq!(refused["code"], "not_found", "{outcome}: {refused}");
    }
    assert_eq!((kept_count(&w), deliverables_in(&mut w, &docs)), (kept, registered), "nothing kept or registered");
    w.hub.stop().await;
}

/// `outcome` is a new deliverable's: a commit to one there already that
/// names it is refused, pointing at `deliverable_register`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_commit_to_a_deliverable_there_already_names_no_outcome() {
    let mut w = world("dl-commit-outcome-existing").await;
    let cloud = w.elsewhere.clone();
    let docs = w.docs.clone();
    let out_a = w.member.created("outcome.create", json!({ "project": docs, "title": "Ship the plan" }));
    let made = w.call(&cloud, "deliverable_commit", json!({ "name": "plan.md", "media_type": "text/markdown", "text": "v1", "summary": "First draft" })).await.unwrap();
    let (id, r1) = (made["deliverable"].as_str().unwrap().to_owned(), made["revision"].as_str().unwrap().to_owned());
    let kept = kept_count(&w);
    let refused = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "outcome": out_a, "text": "v2", "parents": [r1], "summary": "Second" })).await.unwrap_err();
    assert_eq!(refused["code"], "invalid_arguments", "{refused}");
    assert!(refused["message"].as_str().unwrap().contains("`deliverable_register`"), "{refused}");
    let row = w.deliverable(&id).await;
    assert_eq!((row.outcome, row.revision_count, kept_count(&w)), (None, 1, kept));
    w.hub.stop().await;
}

/// The reported round trip: committed with no outcome, then linked to one
/// through `deliverable_register`, it is listed under it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_committed_deliverable_is_linked_to_an_outcome_afterwards_through_register() {
    let mut w = world("dl-register-outcome").await;
    let cloud = w.elsewhere.clone();
    let docs = w.docs.clone();
    let out_a = w.member.created("outcome.create", json!({ "project": docs, "title": "Ship the plan" }));
    let made = w.call(&cloud, "deliverable_commit", json!({ "name": "plan.md", "media_type": "text/markdown", "text": "# Plan\n", "summary": "First draft" })).await.unwrap();
    assert!(made.get("outcome_id").is_none(), "linked to none: {made}");
    let (id, r1) = (made["deliverable"].as_str().unwrap().to_owned(), made["revision"].as_str().unwrap().to_owned());
    assert!(under_outcome(&mut w, &out_a).is_empty());
    let linked = w.call(&cloud, "deliverable_register", json!({ "deliverable": id, "outcome": out_a })).await.unwrap_or_else(|why| panic!("linked: {why}"));
    let answer = &linked["output"]["deliverable"];
    assert_eq!((&answer["deliverable"], &answer["created"], &answer["outcome"]), (&json!(id), &json!(false), &json!(out_a)), "{linked}");
    assert_eq!(under_outcome(&mut w, &out_a), std::slice::from_ref(&id));
    assert_eq!(w.deliverable(&id).await.outcome.map(|o| o.to_string()), Some(out_a.clone()));
    // Its next revision's answer says the outcome it is linked to now.
    let next = w.call(&cloud, "deliverable_commit", json!({ "deliverable": id, "text": "# Plan v2\n", "parents": [r1], "summary": "Second draft" })).await.unwrap();
    assert_eq!((&next["outcome"], &next["outcome_id"]), (&json!("committed"), &json!(out_a)), "{next}");
    w.hub.stop().await;
}

/// On a machine whose data lies elsewhere, a thread delivers and reads the
/// files of its own folder by where that machine said it keeps them:
/// through the tools, the machine asked to read it in that folder alone.
/// Never another thread's, never a key inside its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_delivers_files_of_its_own_folder_where_its_machine_keeps_it() {
    let mut w = world("dl-own-threads-dir").await;
    let book = workbook();
    w.machine.lock().unwrap().file = book.clone();
    let suite = suite_place(&mut w);
    let made = |w: &mut World, title: &str| ThreadId::parse(&w.member.created("thread.create", json!({ "project": w.docs, "title": title, "place": suite }))).unwrap();
    let (writer, other) = (made(&mut w, "Draft the plan"), made(&mut w, "Someone else's"));
    for (n, threads) in ["/tmp/bench-x/hub-data/local-node/data/threads", "/var/lib/pill-hub/local-node/data/threads"].into_iter().enumerate() {
        let source = |w: &World, path: &str| json!({ "project": w.docs, "name": "plan.xlsx", "media_type": XLSX, "source": { "kind": "node", "node": w.node, "path": path } });
        let own = format!("{threads}/{writer}/plan.xlsx");
        let args = source(&w, &own);
        let refused = w.call(&writer, "deliverable_register", args).await.unwrap_err();
        assert!(refused.to_string().contains("outside the folders"), "not said yet: {refused}");
        let commit = w.call(&writer, "deliverable_commit", json!({ "name": "Plan", "media_type": XLSX, "file_path": own, "summary": "First draft" })).await.unwrap_err();
        read_refused(&commit);

        let said = pill_proto::command::NodeReported { node: w.node.clone(), os: "Linux".into(), sandbox: None, capacity: None, threads_dir: Some(threads.into()), home: None };
        w.hub.record.hub(format!("e2e-threads-dir-{n}"), pill_proto::Command::HubNodeReported(said)).await.unwrap();
        let id = registered_through_tool(&mut w, &writer, "plan.xlsx", &own).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "sheet": "Sales", "range": "B2" })).await.unwrap();
        assert_eq!(seen["range"]["cells"][0]["value"], number(100.0), "{seen}");
        w.call(&writer, "deliverable_commit", json!({ "name": format!("Plan {n}"), "media_type": XLSX, "file_path": own, "summary": "First draft" })).await.expect("committed from its own folder");
        {
            let machine = w.machine.lock().unwrap();
            let read = machine.reads.last().unwrap();
            assert!(!read.unrestricted && read.thread.as_ref() == Some(&writer) && read.path == own, "{read:?}");
            assert!(read.within.contains(&format!("{threads}/{writer}")), "its own folder named for the machine: {read:?}");
            assert!(!read.within.iter().any(|folder| pill_proto::path_within(&format!("{threads}/{other}/x"), std::slice::from_ref(folder))), "no other thread's: {read:?}");
        }

        let before = w.machine.lock().unwrap().reads.len();
        read_refused(&w.call(&other, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap_err());
        for path in [format!("{threads}/{other}/plan.xlsx"), format!("{threads}/{writer}/../{other}/plan.xlsx"), format!("{threads}/{writer}/.ssh/id"), format!("{threads}/{writer}x/plan.xlsx"), format!("{threads}/plan.xlsx")] {
            let args = source(&w, &path);
            w.call(&writer, "deliverable_register", args).await.expect_err(&path);
            read_refused(&w.call(&writer, "deliverable_commit", json!({ "name": "Not its", "media_type": XLSX, "file_path": path, "summary": "x" })).await.unwrap_err());
        }
        assert_eq!(w.machine.lock().unwrap().reads.len(), before, "nothing asked of the machine");
    }
    w.hub.stop().await;
}

/// Registering a machine's file reads it only to remember what it held, so
/// one larger than is remembered is let go at its first piece: the answer
/// never waits on the whole of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_file_registered_is_not_read_whole() {
    let mut w = world("dl-register-large").await;
    let agent = w.agent.clone();
    for (n, (len, pieces)) in [(9 << 20, 1), (3 << 19, 2)].into_iter().enumerate() {
        w.machine.lock().unwrap().file = pdf(len, 1);
        let before = asked_of(&w.machine);
        registered_through_tool(&mut w, &agent, "q3.xlsx", &format!("/srv/finance/large-{n}.xlsx")).await;
        let after = asked_of(&w.machine);
        assert_eq!((after.0 - before.0, after.1, after.2, after.3), (pieces, before.1, before.2, before.3), "{len} bytes: its pieces read, and nothing else asked");
    }
    w.hub.stop().await;
}

/// SEC-3A H-1: a deliverable's file on a machine is read and written over by
/// the owner alone, though the deliverable is every member's to see: asked by
/// another, the machine is asked nothing. What the hub keeps of one is theirs
/// to open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_deliverables_file_on_a_machine_is_no_other_members_to_read_or_write() {
    let mut w = world("dl-other-member").await;
    let book = workbook();
    let (plan, revision) = w.register_node_file(&book);
    let (kept, _) = w.register_artifact(&book);
    let link = pill_proto::command::ReviewPairing { digest: Some(pill_hub::keys::digest("a reviewer link")), member: String::new(), days: 30, max_uses: 1 };
    w.hub.record.hub("a-second-member", pill_proto::Command::HubReviewPairing(link)).await.unwrap();
    let bea = w.hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap().into_iter().find(|row| row.role == pill_proto::MemberRole::Member).expect("a member who is no owner").id;
    let mut hers = Client::connect(&w.hub.config.socket, json!({ "kind": "member", "member": bea.to_string(), "key": w.hub.keys.local_key() }));
    let before = asked_of(&w.machine);
    let ticket = |id: &str, revision: Option<&str>| {
        let mut target = json!({ "kind": "deliverable_revision", "deliverable": id });
        if let Some(revision) = revision {
            target["revision"] = json!(revision);
        }
        json!({ "target": target })
    };

    for revision in [None, Some(revision.as_str())] {
        let refused = read(&mut hers, "files.stream_ticket", ticket(&plan, revision)).unwrap_err();
        assert!(refused.contains(pill_hub::registry::MACHINES_OWNER_ONLY), "{refused}");
    }
    let deliverable = w.deliverable(&plan).await;
    let source = HubByteSource::new(Arc::downgrade(&w.hub.way));
    let her = Actor::Member { member: bea };
    let content = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: PATH.into(), snapshot_id: None };
    for refused in [
        source.read_source(&her, &deliverable).await.map(drop),
        source.read_content(&her, &deliverable, &content).await.map(drop),
        source.write_back(&her, &deliverable, b"mine now", &sha(&book), None, in_time()).await.map(drop),
    ] {
        assert!(matches!(&refused, Err(ByteSourceError::Refused(why)) if why.contains("only the workspace's owner")), "{refused:?}");
    }
    assert_eq!((asked_of(&w.machine), w.file()), (before, book.clone()), "the machine was asked nothing");

    // Kept by the hub, it opens for her; and the owner reads the machine's.
    read(&mut hers, "files.stream_ticket", ticket(&kept, None)).expect("what the hub keeps");
    let owner = w.hub.record.read(|store| store.all::<pill_proto::Member>()).await.unwrap().into_iter().find(|row| row.role == pill_proto::MemberRole::Owner).unwrap().id;
    assert_eq!(source.read_source(&Actor::Member { member: owner }, &deliverable).await.unwrap(), book);
    assert_eq!(w.streamed(&plan, None).await.1, book);
    w.hub.stop().await;
}
