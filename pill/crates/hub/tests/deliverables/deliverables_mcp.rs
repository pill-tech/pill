//! Agents co-editing deliverables through the hub's own tools
//! (`deliverable_inspect`, `deliverable_patch`, `deliverable_propose`,
//! `deliverable_diff`), and the wakes a person's committed edit and a
//! Pending Tray batch send to the deliverable's thread (DL-3A).
//!
//! The whole pipeline runs against bytes held in memory
//! (`deliverables::MemoryByteSource`) and leases set by hand
//! (`deliverables::MemoryLeases`): read as the thread through the record's
//! own `deliverables.get`, audited, patched, verified and diffed by
//! `pill_office`, then committed or proposed through the record.
//!
//! Run with `cargo test -p pill-hub --test deliverables deliverables_mcp::`.

use crate::common;

use std::io::{Cursor, Write};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::deliverables::{ActiveHumanLease, MemoryByteSource, MemoryLeases};
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::{Actor, Applied, Deliverable, DeliverableId, DeliverableRevision, DeliverableRevisionId, DeliverableSource, IdGen, MemberId, NodeId, Output, RevisionContentRef, RevisionState, Thread, ThreadId};
use pill_record::RecordStore as _;
use serde_json::{json, Value};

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

// ---------------------------------------------------------------- world

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Actor,
    node: NodeId,
    docs: String,
    writer: ThreadId,
    reader: ThreadId,
    sealed: ThreadId,
    bytes: Arc<MemoryByteSource>,
    leases: Arc<MemoryLeases>,
    sent: u64,
}

impl World {
    async fn send(&mut self, actor: &Actor, name: &str, args: Value) -> Result<Applied, pill_proto::Rejected> {
        self.sent += 1;
        Box::pin(self.hub.way.send(actor.clone(), Some(format!("dl3a-{}", self.sent)), name, args, Vec::new())).await
    }

    async fn done(&mut self, actor: &Actor, name: &str, args: Value) -> Applied {
        let member = actor.clone();
        self.send(&member, name, args.clone()).await.unwrap_or_else(|why| panic!("`{name}` {args} was refused: {why:?}"))
    }

    async fn created(&mut self, name: &str, args: Value) -> String {
        let member = self.member.clone();
        match self.done(&member, name, args).await.output {
            Output::Created { row } => row.id,
            other => panic!("`{name}` made no row: {other:?}"),
        }
    }

    /// A tool called as `thread`: its answer, or its refusal, as JSON.
    async fn call(&mut self, thread: &ThreadId, tool: &str, args: Value) -> Result<Value, Value> {
        self.sent += 1;
        let (content, error) = Box::pin(self.hub.tools.call_as_thread(thread, &format!("call-{}", self.sent), tool, args)).await;
        match error {
            None => Ok(serde_json::from_str(&content).unwrap_or(Value::String(content))),
            // An error about the arguments of a tool the thread is not
            // listed is told its schema after it, on a line of its own.
            Some(why) => {
                let refusal = why.split("\nThe input schema of").next().unwrap_or_default();
                Err(serde_json::from_str(refusal).unwrap_or(Value::String(why)))
            }
        }
    }

    async fn deliverable(&self, id: &DeliverableId) -> Deliverable {
        let id = id.clone();
        self.hub.record.read(move |store| store.find::<Deliverable>(id.as_str())).await.unwrap().expect("the deliverable")
    }

    async fn revision(&self, id: &str) -> DeliverableRevision {
        let id = id.to_owned();
        self.hub.record.read(move |store| store.find::<DeliverableRevision>(&id)).await.unwrap().expect("the revision")
    }

    async fn deliverable_project_of(&self, thread: &ThreadId) -> String {
        let id = thread.clone();
        let row = self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
        row.project.expect("a project's thread").to_string()
    }

    async fn queued(&self, thread: &ThreadId) -> Vec<String> {
        let id = thread.clone();
        let row = self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
        row.queued.into_iter().map(|message| message.text).collect()
    }

    /// The messages queued for `thread` that hold `marker`, once there are
    /// at least `least` (within ten seconds).
    async fn told(&self, thread: &ThreadId, marker: &str, least: usize) -> Vec<String> {
        for _ in 0..200 {
            let found: Vec<String> = self.queued(thread).await.into_iter().filter(|text| text.contains(marker)).collect();
            if found.len() >= least {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no message for {thread} holds {marker:?}: {:?}", self.queued(thread).await);
    }

    /// A deliverable of `docs` on the studio's `path`, its first revision
    /// committed by the member with `bytes`.
    async fn register(&mut self, name: &str, media_type: &str, path: &str, thread: Option<&ThreadId>, bytes: Vec<u8>) -> (DeliverableId, DeliverableRevisionId) {
        let source = DeliverableSource::Node { node: self.node.clone(), place: None, path: path.to_owned() };
        let member = self.member.clone();
        let docs = self.docs.clone();
        let mut args = json!({ "project": docs, "name": name, "media_type": media_type, "source": source });
        if let Some(thread) = thread {
            args["thread"] = json!(thread);
        }
        let id = match self.done(&member, "deliverable.register", args).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        };
        self.bytes.put_source(&source, bytes.clone());
        let first = self.commit_as_member(&id, &bytes, "v1", None, None).await;
        (id, first)
    }

    /// A revision a person committed by hand (`deliverable.commit_revision`
    /// on a node snapshot; the WOPI save-back is retired): the bytes kept as
    /// a snapshot, the live file set to hold them. The member's app commits
    /// an uploaded attachment instead, and only agent write-backs
    /// (`deliverable_patch` through `HubByteSource`) send the node
    /// `file.stage`/`file.commit` orders.
    async fn commit_as_member(&mut self, id: &DeliverableId, bytes: &[u8], snapshot: &str, head: Option<&DeliverableRevisionId>, change_set: Option<Value>) -> DeliverableRevisionId {
        self.commit_as_member_applied(id, bytes, snapshot, head, change_set).await.1
    }

    async fn commit_as_member_applied(&mut self, id: &DeliverableId, bytes: &[u8], snapshot: &str, head: Option<&DeliverableRevisionId>, change_set: Option<Value>) -> (Applied, DeliverableRevisionId) {
        self.commit_by_member(id, bytes, snapshot, head, change_set, false).await
    }

    /// A person's save kept for their next send (`hold_wake`), as Pill's
    /// own autosave commits it.
    async fn commit_held(&mut self, id: &DeliverableId, bytes: &[u8], snapshot: &str, head: &DeliverableRevisionId) -> DeliverableRevisionId {
        self.commit_by_member(id, bytes, snapshot, Some(head), None, true).await.1
    }

    async fn commit_by_member(&mut self, id: &DeliverableId, bytes: &[u8], snapshot: &str, head: Option<&DeliverableRevisionId>, change_set: Option<Value>, hold: bool) -> (Applied, DeliverableRevisionId) {
        let deliverable = self.deliverable(id).await;
        let DeliverableSource::Node { node, path, .. } = &deliverable.source else { panic!("a node file") };
        let content = RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.clone(), snapshot_id: Some(snapshot.to_owned()) };
        self.bytes.put_content(&content, bytes.to_vec());
        self.bytes.put_source(&deliverable.source, bytes.to_vec());
        let mut args = json!({ "deliverable": id, "content_ref": content, "sha256": pill_proto::sha256_hex(bytes), "byte_size": bytes.len(), "summary": format!("A person's edit ({snapshot})") });
        if let Some(head) = head {
            args["expect_head"] = json!(head);
        }
        if let Some(change_set) = change_set {
            args["change_set_summary"] = change_set;
        }
        if hold {
            args["hold_wake"] = json!(true);
        }
        let member = self.member.clone();
        let applied = self.done(&member, "deliverable.commit_revision", args).await;
        let revision = match &applied.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.clone(),
            other => panic!("{other:?}"),
        };
        (applied, revision)
    }
}

async fn world(name: &str) -> World {
    world_offering(name, None).await
}

/// A hub of the Stable track told `features` (`PILL_HUB_FEATURES`).
async fn world_offering(name: &str, features: Option<&str>) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.app_version = "0.1.1+abc123".into();
    config.features_override = features.map(str::to_owned);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Actor::Member { member: MemberId::parse(&owner).unwrap() };
    let bytes = MemoryByteSource::new();
    let leases = MemoryLeases::new();
    hub.tools.deliverables().set_byte_source(bytes.clone());
    hub.tools.deliverables().set_lease_lookup(leases.clone());
    let node: NodeId = IdGen::new().id(1);
    let mut w = World { _scratch: scratch, hub, member: member.clone(), node: node.clone(), docs: String::new(), writer: IdGen::new().id(2), reader: IdGen::new().id(3), sealed: IdGen::new().id(4), bytes, leases, sent: 0 };
    w.done(&member, "node.pair", json!({ "id": node, "name": "the studio", "public_key": pill_hub::keys::digest("a-node-key") })).await;
    w.done(&member, "harness.add", json!({ "name": "a-harness", "version": "1" })).await;
    w.docs = w.created("project.create", json!({ "name": "Docs" })).await;
    let client_a = w.created("project.create", json!({ "name": "Client A" })).await;
    let sealed = w.created("compartment.create", json!({ "name": "A", "sealed": true })).await;
    w.done(&member, "project.set_compartment", json!({ "project": client_a, "compartment": sealed })).await;
    let docs = w.docs.clone();
    w.writer = ThreadId::parse(&w.created("thread.create", json!({ "project": docs, "title": "Write the plan" })).await).unwrap();
    w.sealed = ThreadId::parse(&w.created("thread.create", json!({ "project": client_a, "title": "Client A work" })).await).unwrap();
    let reader_role = w.created("role.create", json!({ "scope": { "kind": "project", "project": docs }, "name": "Reader", "reads_only": true, "harness": "a-harness" })).await;
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Read the plan", "project": docs, "role": reader_role })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let made = w.hub.record.apply(pill_proto::Envelope::new("dl3a-reader", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap();
    w.reader = match made.output {
        Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    w
}

const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

// ---------------------------------------------------------------- tests

/// A pull request card's two tools (NI-W2) go with its part of the app: a
/// hub that does not say `feat:git_forges_pr_card` lists neither, finds
/// neither, and does neither called by name or through `tool_run`; one that
/// says it, as a Stable hub told nothing does, has both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_request_cards_tools_are_only_where_the_hub_offers_its_part() {
    let tools = pill_hub::integrations::git_forge::TOOLS;
    let calls = [(tools[0], json!({ "url": "not a pull request" })), (tools[1], json!({ "deliverable": "none" }))];

    let mut off = world_offering("w2-tools-off", Some("-git_forges_pr_card")).await;
    let writer = off.writer.clone();
    let mut on = world_offering("w2-tools-on", None).await;
    let on_writer = on.writer.clone();
    for (tool, args) in calls {
        let through = json!({ "name": tool, "args": args });
        for (name, given) in [(tool, args.clone()), ("tool_run", through)] {
            let why = off.call(&writer, name, given).await.expect_err("withheld").to_string();
            assert!(!why.contains("pull request") && !why.contains("card's deliverable id"), "{tool} by {name} did its work: {why}");
        }
        // Where it is offered the same call reaches the forge's own code.
        let why = on.call(&on_writer, tool, args).await.expect_err("names no pull request").to_string();
        assert!(why.contains("pull request") || why.contains("card's deliverable id"), "{tool}: {why}");
    }
    for (w, thread, there) in [(&mut off, &writer, false), (&mut on, &on_writer, true)] {
        let found = w.call(thread, "tool_find", json!({ "query": "pull request card snapshot refresh", "family": "integration" })).await.unwrap().to_string();
        for tool in tools {
            assert_eq!(found.contains(tool), there, "{tool}: {found}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_inspects_patches_and_proposes_through_the_preservation_gate() {
    let mut w = world("dl3a-pipeline").await;
    let writer = w.writer.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;

    // Inspected as the thread: the audit, the sheets 0-based, cells by A1.
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": plan, "range": "B2:B3" })).await.unwrap();
    assert_eq!((&seen["kind"], &seen["head_revision"], &seen["matches_head"]), (&json!("xlsx"), &json!(r1), &json!(true)), "{seen}");
    assert_eq!(seen["summary"]["sheets"][0]["name"], "Sales", "{seen}");
    assert_eq!(seen["summary"]["sheets"][0]["index"], 0, "{seen}");
    assert!(seen["audit"].get("entry_hashes").is_none(), "no entry hashes in an answer");
    assert_eq!(seen["range"]["cells"][0]["address"], "B2", "{seen}");
    assert_eq!(seen["range"]["cells"][0]["value"], json!({ "type": "number", "value": 100.0 }), "{seen}");

    // Another project's thread across a sealed wall: not there at all.
    let sealed = w.sealed.clone();
    let hidden = w.call(&sealed, "deliverable_inspect", json!({ "deliverable": plan })).await.unwrap_err();
    assert_eq!(hidden["code"], "not_found", "{hidden}");
    let hidden = w.call(&sealed, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!(hidden["code"], "not_found", "{hidden}");

    // A thread that only reads inspects, never edits.
    let reader = w.reader.clone();
    assert!(w.call(&reader, "deliverable_inspect", json!({ "deliverable": plan })).await.is_ok());
    let refused = w.call(&reader, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!(refused["code"], "read_only", "{refused}");
    let refused = w.call(&reader, "deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!(refused["code"], "read_only", "{refused}");

    // A stale base is refused with the head, never written over.
    let elsewhere: DeliverableRevisionId = IdGen::new().id(9);
    let stale = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": elsewhere, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!((&stale["code"], &stale["head_revision"]), (&json!("stale_revision"), &json!(r1)), "{stale}");

    // A precondition that no longer holds: nothing recorded, nothing written.
    let count = w.deliverable(&plan).await.revision_count;
    let failed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 99.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!((&failed["code"], &failed["patch_index"]), (&json!("precondition_failed"), &json!(0)), "{failed}");
    assert_eq!(w.deliverable(&plan).await.revision_count, count);
    // A patch for another kind of package, and an unknown field.
    let wrong = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": [{ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": "a", "new_text": "b" }], "summary": "x" })).await.unwrap_err();
    assert_eq!(wrong["code"], "invalid_arguments", "{wrong}");
    let typo = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_rev": r1, "patches": set_b2(5.0, 100.0), "summary": "x" })).await.unwrap_err();
    assert!(typo.to_string().contains("base_rev"), "{typo}");

    // A person holds an edit lease: proposed against the base, the live
    // file untouched.
    w.leases.hold(&plan, ActiveHumanLease { holder: "the owner in the editor".into(), since: 1, until: None });
    let proposed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["reason"], &proposed["head_revision"]), (&json!("proposed"), &json!("active_human_lease"), &json!(r1)), "{proposed}");
    assert_eq!(proposed["preservation"]["ok"], true, "{proposed}");
    let row = w.revision(proposed["revision_id"].as_str().unwrap()).await;
    assert_eq!((row.state, row.parents.clone()), (RevisionState::Proposed, vec![r1.clone()]));
    let RevisionContentRef::InlinePatch { patch_json } = &row.content_ref else { panic!("{:?}", row.content_ref) };
    let spec: Value = serde_json::from_str(patch_json).unwrap();
    assert_eq!((&spec["format"], &spec["base_revision"]), (&json!("pill-office-patch/1"), &json!(r1)));
    let change_set = row.change_set_summary.clone().expect("a change set");
    assert!(change_set.selectors.iter().any(|s| matches!(s, pill_proto::DeliverableSelector::Cells { sheet_name, range, .. } if sheet_name == "Sales" && range == "B2")), "{change_set:?}");
    assert_eq!(w.bytes.source_bytes(&w.deliverable(&plan).await.source).unwrap(), book, "the live file is never written under a lease");
    assert_eq!(w.bytes.writes(), 0);
    // Even with writes on, a lease proposes.
    w.bytes.set_writable(true);
    let again = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(6.0, 100.0), "summary": "North to six" })).await.unwrap();
    assert_eq!(again["reason"], "active_human_lease", "{again}");
    assert_eq!(w.bytes.writes(), 0);
    w.leases.release(&plan);

    // Asked only to propose, or with the dedicated tool: proposed too.
    let asked = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(7.0, 100.0), "summary": "Seven", "propose_only": true })).await.unwrap();
    assert_eq!((&asked["outcome"], &asked["reason"]), (&json!("proposed"), &json!("propose_only")), "{asked}");
    let dedicated = w.call(&writer, "deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(8.0, 100.0), "summary": "Eight" })).await.unwrap();
    assert_eq!((&dedicated["outcome"], &dedicated["reason"]), (&json!("proposed"), &json!("propose_only")), "{dedicated}");
    assert_eq!(w.revision(dedicated["revision_id"].as_str().unwrap()).await.parents, vec![r1.clone()], "a proposal names its base");
    // A source that cannot be written from here: proposed.
    w.bytes.set_writable(false);
    let unwritable = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(9.0, 100.0), "summary": "Nine" })).await.unwrap();
    assert_eq!(unwritable["reason"], "source_not_writable", "{unwritable}");
    assert_eq!(w.bytes.writes(), 0);

    // No lease, writes on: written back over the base's bytes and
    // committed naming the base.
    w.bytes.set_writable(true);
    let committed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let r2 = committed["revision_id"].as_str().unwrap().to_owned();
    assert_eq!(committed["head_revision"], json!(r2));
    let head = w.revision(&r2).await;
    assert_eq!((head.state, head.parents.clone(), head.actor.clone()), (RevisionState::Committed, vec![r1.clone()], Actor::Thread { thread: writer.clone() }));
    let live = w.bytes.source_bytes(&w.deliverable(&plan).await.source).unwrap();
    assert_eq!(pill_proto::sha256_hex(&live), head.sha256);
    assert_eq!(w.bytes.writes(), 1);
    let now = w.call(&writer, "deliverable_inspect", json!({ "deliverable": plan, "sheet": "Sales", "range": "B2" })).await.unwrap();
    assert_eq!(now["range"]["cells"][0]["value"], json!({ "type": "number", "value": 5.0 }), "{now}");
    // The old base is stale now.
    let stale = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(1.0, 5.0), "summary": "One" })).await.unwrap_err();
    assert_eq!((&stale["code"], &stale["head_revision"]), (&json!("stale_revision"), &json!(r2)), "{stale}");

    // Compared: the committed edit, and a proposal rebuilt from its base.
    let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": plan, "from_revision": r1 })).await.unwrap();
    assert_eq!((&diff["kind"], &diff["to_revision"]), (&json!("xlsx"), &json!(r2)), "{diff}");
    assert_eq!(diff["change_set"]["changes"][0]["cell"], "B2", "{diff}");
    let to_proposal = w.call(&writer, "deliverable_diff", json!({ "deliverable": plan, "from_revision": r1, "to_revision": dedicated["revision_id"] })).await.unwrap();
    assert_eq!(to_proposal["change_set"]["changes"][0]["after_value"], json!({ "type": "number", "value": 8.0 }), "{to_proposal}");
    let hidden = w.call(&sealed, "deliverable_diff", json!({ "deliverable": plan, "from_revision": r1 })).await.unwrap_err();
    assert_eq!(hidden["code"], "not_found", "{hidden}");

    w.hub.stop().await;
}

/// A kept inline patch whose patches do not read, committed as it came (the
/// record holds one only to its size and to being JSON), says so to whoever
/// reads its revision with what it quotes cut and made plain.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_inline_patch_that_does_not_read_is_said_short_and_plain() {
    let mut w = world("inline-patch-refused").await;
    let (writer, member) = (w.writer.clone(), w.member.clone());
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    for sent in ["x".repeat(100_000), "`\n\u{1b}\u{2028}".repeat(1_000)] {
        for (patches, says) in [
            (json!(sent), "invalid type: string \""),
            (json!([sent]), "[0]: "),
            (json!([{ "op": sent }]), "unknown variant `"),
            (json!([{ "op": "docx_delete_paragraph", "block_index": sent, "expect_text": "a" }]), "invalid type: string \""),
        ] {
            let patch_json = json!({ "format": "pill-office-patch/1", "base_revision": r1, "patches": patches }).to_string();
            let args = json!({
                "deliverable": plan, "state": "proposed", "parents": [r1],
                "content_ref": { "kind": "inline_patch", "patch_json": patch_json },
                "sha256": "a".repeat(64), "byte_size": 10, "summary": "Patches that do not read",
            });
            let bad = match w.done(&member, "deliverable.commit_revision", args).await.output {
                Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision,
                other => panic!("{other:?}"),
            };
            let refused = w.call(&writer, "deliverable_diff", json!({ "deliverable": plan, "from_revision": r1, "to_revision": bad })).await.unwrap_err();
            assert_eq!(refused["code"], "bytes_unavailable", "{refused}");
            let why = refused["message"].as_str().unwrap_or_else(|| panic!("no message: {refused}"));
            assert!(why.starts_with(&format!("revision {bad}'s inline patch holds no `pill-office-patch/1` patches: ")) && why.contains(says), "{why}");
            assert!(!why.contains(&sent) && !why.contains(['\n', '\u{1b}', '\u{2028}']), "{why}");
            // What serde expected is said whole: every operation, where one is unknown.
            assert!(why.chars().count() < 2_000, "{} characters", why.chars().count());
        }
    }
    w.hub.stop().await;
}

/// A revision a thread commits by hand, by name or through `tool_run`, is
/// refused where its inline patch holds an operation no thread is offered,
/// which is named; nothing is written. One of offered ones alone goes in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_threads_inline_patch_of_an_operation_it_is_not_offered_is_refused_by_name() {
    let mut w = world("inline-patch-unoffered").await;
    let writer = w.writer.clone();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    let fine = set_b2(150.0, 100.0)[0].clone();
    let commit = |patches: Value| {
        let patch_json = json!({ "format": "pill-office-patch/1", "base_revision": r1, "patches": patches }).to_string();
        json!({
            "deliverable": plan, "state": "proposed", "parents": [r1],
            "content_ref": { "kind": "inline_patch", "patch_json": patch_json },
            "sha256": "a".repeat(64), "byte_size": 10, "summary": "By hand",
        })
    };
    for patch in [
        json!({ "op": "xlsx_set_cell_value", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 5 } }),
        json!({ "op": "pptx_replace_text_range", "slide_index": 0, "shape": { "id": 2 }, "paragraph_index": 0, "start": 0, "end": 0, "expect_text": "", "new_text": "x" }),
    ] {
        let args = commit(json!([fine, patch]));
        let says = format!("the inline patch: patch 1's `op` `{}` is not offered: it is one of xlsx_set_cell, ", patch["op"].as_str().unwrap());
        let by_name = w.call(&writer, "deliverable_commit_revision", args.clone()).await;
        let through = w.call(&writer, "tool_run", json!({ "name": "deliverable_commit_revision", "args": args })).await;
        for refused in [by_name.unwrap_err(), through.unwrap_err()] {
            assert_eq!(refused["code"], "invalid_arguments", "{refused}");
            assert!(refused["message"].as_str().is_some_and(|why| why.starts_with(&says)), "{refused}");
        }
        assert_eq!(w.deliverable(&plan).await.revision_count, 1, "nothing written");
    }
    w.call(&writer, "deliverable_commit_revision", commit(json!([fine]))).await.unwrap();
    assert_eq!(w.deliverable(&plan).await.revision_count, 2);
    w.hub.stop().await;
}

const DOCX: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.document";

/// A Word document whose first block reads `text`.
fn letter(text: &str) -> Vec<u8> {
    let patches = serde_json::from_value::<Vec<pill_office::OfficePatch>>(json!([{ "op": "docx_insert_paragraph_after", "text": text }])).unwrap();
    pill_office::apply_patches(&pill_office::blank_docx(), &patches).unwrap().bytes
}

/// What a paragraph holds, what a patch expected of it, and how a refusal
/// quotes each: whole where short, else its first 64 characters (an escape
/// as long as it is written, never split) and a `…`; or, where both begin
/// alike for longer than that, as many from just before they differ.
fn mismatched() -> [(String, String, String, String); 5] {
    let (x, y) = ("x".repeat(64), "y".repeat(64));
    let pay = "Pay within 30 days.".to_owned();
    // 17 characters each time, written out: three, and 9 of the fourth's.
    let odd = format!("{}…", r"`\n\u{1b}\u{2028}".repeat(3) + r"`\n\u{1b}");
    let late = |days: &str| format!("{}Pay within {days} days.{}", "é".repeat(1_000), "z".repeat(1_000));
    let differs = |days: &str| format!("…{}Pay within {days} days.{}…", "é".repeat(13), "z".repeat(31));
    [
        (late("30"), late("45"), differs("30"), differs("45")),
        (pay.clone(), "x".repeat(100_000), pay.clone(), format!("{x}…")),
        (pay.clone(), "`\n\u{1b}\u{2028}".repeat(1_000), pay.clone(), odd),
        ("y".repeat(100_000), pay.clone(), format!("{y}…"), pay),
        ("y".repeat(100_000), "x".repeat(100_000), format!("{y}…"), format!("{x}…")),
    ]
}

/// A kept inline patch that reads but does not apply says why in one short
/// line, however long the paragraph and the words it expected (a patch may
/// hold up to 256 KiB of them), whatever they hold, and quotes both.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_inline_patch_that_no_longer_applies_is_said_short_and_plain() {
    let mut w = world("inline-patch-unapplied").await;
    let (writer, member) = (w.writer.clone(), w.member.clone());
    for (at, (holds, expects, reads, expected)) in mismatched().into_iter().enumerate() {
        let (deal, r1) = w.register(&format!("Deal {at}.docx"), DOCX, &format!("/work/deal-{at}.docx"), Some(&writer), letter(&holds)).await;
        let patches = json!([{ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": expects, "new_text": "Pay now." }]);
        let patch_json = json!({ "format": "pill-office-patch/1", "base_revision": r1, "patches": patches }).to_string();
        let args = json!({
            "deliverable": deal, "state": "proposed", "parents": [r1],
            "content_ref": { "kind": "inline_patch", "patch_json": patch_json },
            "sha256": "a".repeat(64), "byte_size": 10, "summary": "A patch that does not apply",
        });
        let bad = match w.done(&member, "deliverable.commit_revision", args).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision,
            other => panic!("{other:?}"),
        };
        let refused = w.call(&writer, "deliverable_diff", json!({ "deliverable": deal, "from_revision": r1, "to_revision": bad })).await.unwrap_err();
        assert_eq!(refused["code"], "bytes_unavailable", "{refused}");
        let why = refused["message"].as_str().unwrap_or_else(|| panic!("no message: {refused}"));
        let said = why.strip_prefix(&format!("revision {bad}'s inline patch no longer applies: ")).unwrap_or_else(|| panic!("{why}"));
        assert_eq!(said, format!("patch 0: precondition failed: block 0 reads \"{reads}\", expected \"{expected}\""));
        assert!(said.chars().count() <= 256, "{said}");
    }
    w.hub.stop().await;
}

/// A thread's own patch refused for what the document holds is told why as
/// short, and both what is there and what it expected; nothing is recorded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_patch_refused_is_said_short_with_both_quotes() {
    let mut w = world("live-patch-refused").await;
    let writer = w.writer.clone();
    for (at, (holds, expects, reads, expected)) in mismatched().into_iter().enumerate() {
        let (deal, r1) = w.register(&format!("Deal {at}.docx"), DOCX, &format!("/work/deal-{at}.docx"), Some(&writer), letter(&holds)).await;
        for tool in ["deliverable_patch", "deliverable_propose"] {
            let patches = json!([{ "op": "docx_replace_paragraph", "block_index": 0, "expect_text": expects, "new_text": "Pay now." }]);
            let refused = w.call(&writer, tool, json!({ "deliverable": deal, "base_revision": r1, "patches": patches, "summary": "Pay now" })).await.unwrap_err();
            assert_eq!((&refused["code"], &refused["patch_index"]), (&json!("precondition_failed"), &json!(0)), "{refused}");
            assert_eq!(refused["message"], format!("patch 0: block 0 reads \"{reads}\", expected \"{expected}\""));
        }
        assert_eq!(w.deliverable(&deal).await.revision_count, 1);
    }
    // A reason that quotes the caller once is cut too.
    let (deal, r1) = w.register("Deal.docx", DOCX, "/work/deal.docx", Some(&writer), letter("Pay within 30 days.")).await;
    let patches = json!([{ "op": "docx_resolve_comment", "comment_id": "7".repeat(100_000), "resolved": true }]);
    let refused = w.call(&writer, "deliverable_patch", json!({ "deliverable": deal, "base_revision": r1, "patches": patches, "summary": "Resolved" })).await.unwrap_err();
    let why = refused["message"].as_str().unwrap_or_else(|| panic!("no message: {refused}"));
    assert!(refused["code"] == "target_not_found" && why.starts_with("patch 0: ") && why.ends_with('…'), "{refused}");
    assert_eq!(why.chars().count(), 257, "256 characters and the `…`: {why}");
    w.hub.stop().await;
}

/// A contract redlined end to end: an edit written as tracked changes, a
/// comment and its thread, read back with their places, then settled.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_redlines_and_comments_on_a_word_document() {
    let mut w = world("docx-redline").await;
    let writer = w.writer.clone();
    w.bytes.set_writable(true);
    let first = pill_office::apply_patches(
        &pill_office::blank_docx(),
        &serde_json::from_value::<Vec<pill_office::OfficePatch>>(json!([{ "op": "docx_insert_paragraph_after", "text": "Pay within 30 days." }])).unwrap(),
    )
    .unwrap()
    .bytes;
    let (deal, r1) = w.register("Deal.docx", DOCX, "/work/deal.docx", Some(&writer), first).await;

    let marked = w
        .call(
            &writer,
            "deliverable_patch",
            json!({ "deliverable": deal, "base_revision": r1, "summary": "45 days", "patches": [
                { "op": "docx_replace_text_range", "block_index": 0, "start": 11, "end": 13, "expect_text": "30", "new_text": "45", "track_changes": true, "author": "Counsel" },
                { "op": "docx_add_comment", "block_index": 0, "start": 0, "end": 3, "expect_text": "Pay", "author": "Counsel", "text": "By wire?" },
            ] }),
        )
        .await
        .unwrap();
    assert_eq!(marked["outcome"], "committed", "{marked}");
    let r2 = marked["revision_id"].clone();
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": deal })).await.unwrap();
    let doc = &seen["summary"];
    assert_eq!(doc["blocks"][0]["text"], "Pay within 45 days.", "{seen}");
    let said: Vec<_> = doc["tracked_changes"]["revisions"].as_array().unwrap().iter().map(|r| (r["kind"].as_str().unwrap(), r["text"].as_str().unwrap(), r["author"].as_str().unwrap(), r["location"]["char_offset"].as_u64().unwrap())).collect();
    assert_eq!(said, [("deletion", "30", "Counsel", 11), ("insertion", "45", "Counsel", 11)], "{seen}");
    // Dated by the hub, as neither patch was.
    for date in [&doc["tracked_changes"]["revisions"][0]["date"], &doc["comments"][0]["date"]] {
        let date = date.as_str().unwrap_or_default();
        assert!(date.len() == 20 && date.ends_with('Z'), "{seen}");
    }
    assert_eq!(doc["comments"][0]["anchor"]["quoted_text"], "Pay", "{seen}");

    // Refusals say what is wrong: a field, a change that is not there.
    let comment = doc["comments"][0]["id"].clone();
    let change = |patches: Value| json!({ "deliverable": deal, "base_revision": r2, "summary": "x", "patches": patches });
    let typo = w.call(&writer, "deliverable_patch", change(json!([{ "op": "docx_accept_revisions", "ids": ["1"] }]))).await.unwrap_err();
    assert!(typo.to_string().contains("it takes revision_ids, author, all"), "{typo}");
    let gone = w.call(&writer, "deliverable_patch", change(json!([{ "op": "docx_accept_revisions", "revision_ids": ["99"] }]))).await.unwrap_err();
    assert_eq!((&gone["code"], &gone["patch_index"]), (&json!("target_not_found"), &json!(0)), "{gone}");

    let proposed = w.call(&writer, "deliverable_propose", change(json!([{ "op": "docx_reject_revisions", "all": true }]))).await.unwrap();
    assert_eq!(proposed["outcome"], "proposed", "{proposed}");
    let settled = w
        .call(
            &writer,
            "deliverable_patch",
            change(json!([
                { "op": "docx_accept_revisions", "author": "Counsel" },
                { "op": "docx_reply_comment", "parent_comment_id": comment, "author": "Client", "text": "Yes." },
                { "op": "docx_resolve_comment", "comment_id": comment, "resolved": true },
                { "op": "docx_set_track_revisions", "enabled": true },
            ])),
        )
        .await
        .unwrap();
    assert_eq!(settled["outcome"], "committed", "{settled}");
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": deal })).await.unwrap();
    let doc = &seen["summary"];
    assert_eq!((&doc["tracked_changes"]["revisions"], &doc["tracked_changes"]["track_revisions_enabled"]), (&json!([]), &json!(true)), "{seen}");
    assert_eq!((&doc["comments"][0]["resolved"], &doc["comments"][1]["parent_id"]), (&json!(true), &comment), "{seen}");
    let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": deal, "from_revision": r2 })).await.unwrap();
    assert_eq!(diff["summary"], "1 comment added, 1 comment resolved", "{diff}");
    let kinds: Vec<_> = diff["change_set"]["changes"].as_array().unwrap().iter().map(|c| c["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["comment_added", "comment_updated", "tracked_changes_delta"], "{diff}");
    // The proposal rebuilds from its patches alone: the text from before.
    let back = w.call(&writer, "deliverable_diff", json!({ "deliverable": deal, "from_revision": r1, "to_revision": proposed["revision_id"] })).await.unwrap();
    assert_eq!(back["summary"], "1 comment added", "{back}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_text_deliverable_is_previewed_and_compared_by_lines_and_never_patched() {
    let mut w = world("dl3a-text").await;
    let writer = w.writer.clone();
    let (notes, t1) = w.register("notes.md", "text/markdown", "/work/notes.md", None, b"# Notes\nalpha\nbeta\n".to_vec()).await;
    let t2 = w.commit_as_member(&notes, b"# Notes\nalpha\nBETA\n", "v2", Some(&t1), None).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": notes })).await.unwrap();
    assert_eq!((&seen["kind"], &seen["summary"]["line_count"]), (&json!("text"), &json!(3)), "{seen}");
    assert_eq!(seen["summary"]["lines"][0], json!({ "line": 1, "text": "# Notes" }));
    let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": notes, "from_revision": t1, "to_revision": t2 })).await.unwrap();
    assert_eq!(diff["kind"], "text", "{diff}");
    assert_eq!(diff["lines"]["removed"], json!([{ "line": 3, "text": "beta" }]), "{diff}");
    assert_eq!(diff["lines"]["added"], json!([{ "line": 3, "text": "BETA" }]), "{diff}");
    let refused = w.call(&writer, "deliverable_patch", json!({ "deliverable": notes, "base_revision": t2, "patches": set_b2(1.0, 1.0), "summary": "x" })).await.unwrap_err();
    assert_eq!(refused["code"], "unsupported_kind", "{refused}");
    // The head kept as a snapshot whose file changed since: drift, with
    // no later revision to compare against. Its answer names no
    // `deliverable_commit_revision`: a worker's tool now, so this pins the
    // drift answer's own shape, not what a worker may call.
    let v2 = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: "/work/notes.md".into(), snapshot_id: Some("v2".into()) };
    w.bytes.put_content(&v2, b"changed".to_vec());
    let drift = w.call(&writer, "deliverable_diff", json!({ "deliverable": notes, "from_revision": t1, "to_revision": t2 })).await.unwrap_err();
    assert_eq!(drift["code"], "source_drift", "{drift}");
    assert!(!drift.to_string().contains("deliverable_commit_revision"), "{drift}");
    w.bytes.put_content(&v2, b"# Notes\nalpha\nBETA\n".to_vec());
    // A later revision that is the live file itself (no snapshot).
    let live = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: "/work/notes.md".into(), snapshot_id: None };
    let third = b"# Notes\nalpha\nBETA\ngamma\n";
    w.bytes.put_content(&live, third.to_vec());
    let member = w.member.clone();
    let t3 = match w.done(&member, "deliverable.commit_revision", json!({ "deliverable": notes, "content_ref": live, "sha256": pill_proto::sha256_hex(third), "byte_size": third.len(), "summary": "Gamma", "expect_head": t2 })).await.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision,
        other => panic!("{other:?}"),
    };
    // A past revision kept as a snapshot the hub cannot read whose file has
    // moved on: said as such, not as drift.
    w.bytes.put_content(&v2, b"changed".to_vec());
    let gone = w.call(&writer, "deliverable_diff", json!({ "deliverable": notes, "from_revision": t1, "to_revision": t2 })).await.unwrap_err();
    assert_eq!(gone["code"], "snapshot_unavailable", "{gone}");
    // The live file under the head changed since and not committed: drift.
    w.bytes.put_content(&live, b"edited elsewhere".to_vec());
    let drift = w.call(&writer, "deliverable_diff", json!({ "deliverable": notes, "from_revision": t1, "to_revision": t3 })).await.unwrap_err();
    assert_eq!(drift["code"], "source_drift", "{drift}");
    assert!(!drift.to_string().contains("deliverable_commit_revision"), "{drift}");
    w.hub.stop().await;
}

/// A member's Refresh, Approve or Merge of a pull request's card commits
/// its next revision as the member (`integrations::git_forge`), as does an
/// AppDrop build's: what the provider says, never an edit of theirs, so the
/// card's thread is not woken. A file they edit still wakes it, a file kept
/// from the same forge under another media type among them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_revision_of_a_published_card_wakes_nobody_and_a_file_they_edit_still_does() {
    let mut w = world("ni-w2-card-wakes").await;
    let (writer, member) = (w.writer.clone(), w.member.clone());
    // The thread keeps each card itself, as `integrations::git_forge` and
    // AppDrop do: a member registering one for it would tell the thread so
    // (stale work), and whether that came before the edits below was a race.
    let agent = Actor::Thread { thread: writer.clone() };
    let mut revisions = Vec::new();
    for (n, (provider, external_id, media_type)) in [
        ("github", "github.com/pill-tech/pill#4182", "application/vnd.pill.pull-request+json"),
        ("gitlab", "gitlab.com/group/sub/app#57", "application/vnd.pill.pull-request+json"),
        ("forgejo", "forge.example/tools/box#88", "application/vnd.pill.pull-request+json"),
        ("appdrop", "abcde12345", "application/vnd.pill.release+json"),
        ("github", "github.com/pill-tech/pill/README.md", "text/markdown"),
    ]
    .into_iter()
    .enumerate()
    {
        let source = DeliverableSource::Provider { provider: provider.into(), external_id: external_id.into(), url: None };
        let id = match w.done(&agent, "deliverable.register", json!({ "name": external_id, "media_type": media_type, "source": source })).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        };
        let content = json!({ "kind": "attachment", "attachment": kept(&w, format!("Version {n}").as_bytes()) });
        let applied = w.done(&member, "deliverable.commit_revision", json!({ "deliverable": id, "content_ref": content, "sha256": "a".repeat(64), "byte_size": 10, "summary": "As its provider says it" })).await;
        match &applied.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revisions.push((provider, media_type, revision.clone())),
            other => panic!("{other:?}"),
        }
    }
    // The forge's document, edited: told of. Waited for first, so the thread
    // has a message queued before a member registers the file below for it:
    // that registration then wakes nobody either.
    let (_, _, document) = revisions.pop().unwrap();
    w.told(&writer, document.as_str(), 1).await;
    // A file on a machine, edited last: told of too.
    let (_, edited) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    w.told(&writer, edited.as_str(), 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let queued = w.queued(&writer).await;
    for (provider, media_type, revision) in revisions {
        assert!(!queued.iter().any(|text| text.contains(revision.as_str())), "{provider} {media_type}: its thread was woken: {queued:?}");
    }
    assert_eq!(queued.len(), 2, "the two edits alone: {queued:?}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_persons_commit_and_a_sent_batch_wake_the_thread_once_each() {
    let mut w = world("dl3a-wakes").await;
    let writer = w.writer.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    // An agent's proposal against the first head, left open.
    let proposed = w.call(&writer, "deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "North to five" })).await.unwrap();
    let proposal = proposed["revision_id"].as_str().unwrap().to_owned();

    // A person commits an edit: one wake, with the change set, a pinned
    // reference and the proposal it leaves stale.
    let edited = pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B3", "value": { "type": "number", "value": 300.0 } })).unwrap()]).unwrap().bytes;
    let change_set = json!({ "headline": "Updated cell B3", "changed_count": 1, "selectors": [{ "kind": "cells", "sheet_name": "Sales", "range": "B3" }] });
    let (applied, r2) = w.commit_as_member_applied(&plan, &edited, "v2", Some(&r1), Some(change_set)).await;
    let marker = format!("→ {r2} (seq");
    let told = w.told(&writer, &marker, 1).await;
    let text = &told[0];
    assert!(text.contains("A person edited deliverable \"Plan.xlsx\""), "{text}");
    assert!(text.contains("Changes (1): Updated cell B3") && text.contains("- cells Sales!B3"), "{text}");
    assert!(text.contains(&format!("\"revision\":\"{r2}\"")) && text.contains(&format!("\"compare_from\":\"{r1}\"")), "pinned to the revision: {text}");
    assert!(text.contains(&format!("stale against the head (1): {proposal}")), "{text}");
    // Told again of the same events (a replay): never a second wake.
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &applied.events);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.queued(&writer).await.iter().filter(|text| text.contains(&marker)).count(), 1);

    // A person's commit that recorded no change set: worked out from the
    // two revisions' bytes.
    let edited_again = pill_office::apply_patches(&edited, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B2", "value": { "type": "number", "value": 1.0 } })).unwrap()]).unwrap().bytes;
    let r3 = w.commit_as_member(&plan, &edited_again, "v3", Some(&r2), None).await;
    let told = w.told(&writer, &format!("→ {r3} (seq"), 1).await;
    assert!(told[0].contains("- cells Sales!B2"), "{}", told[0]);

    // An agent's own commit wakes nobody.
    w.bytes.set_writable(true);
    let before = w.queued(&writer).await.len();
    let committed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(2.0, 1.0), "summary": "Two" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.queued(&writer).await.len(), before, "an agent's own edit is no person's");

    // The Pending Tray: three drafts sent together, one wake listing all.
    let member = w.member.clone();
    let mut notes = Vec::new();
    for (selector, body) in [
        (json!({ "kind": "cells", "sheet_name": "Sales", "range": "B2" }), "Why two?"),
        (json!({ "kind": "cells", "sheet_name": "Sales", "range": "A1:B3" }), "Add a total row"),
        (json!({ "kind": "whole" }), "Rename the file"),
    ] {
        let added = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": selector, "body": body })).await;
        match added.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => notes.push(note),
            other => panic!("{other:?}"),
        }
    }
    let sent = w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan })).await;
    let told = w.told(&writer, "notes on deliverable \"Plan.xlsx\"", 1).await;
    assert_eq!(told.len(), 1, "one wake for the batch: {told:?}");
    let text = &told[0];
    assert!(text.starts_with("3 notes"), "{text}");
    for note in &notes {
        assert!(text.contains(note.as_str()), "{note}: {text}");
    }
    assert!(text.contains("cells Sales!B2") && text.contains("cells Sales!A1:B3") && text.contains("the whole deliverable") && text.contains("[exact]"), "{text}");
    assert!(text.contains("Why two?") && text.contains("Add a total row") && text.contains("Rename the file"), "{text}");
    // Replayed: still one.
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &sent.events);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.queued(&writer).await.iter().filter(|text| text.contains("notes on deliverable \"Plan.xlsx\"")).count(), 1);

    // A note sent at once is a batch of one.
    w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Looks good", "send": true })).await;
    let told = w.told(&writer, "1 note on deliverable", 1).await;
    assert!(told[0].contains("Looks good"), "{}", told[0]);

    // An archived thread is woken no more.
    w.done(&member, "thread.archive", json!({ "thread": writer })).await;
    let head = w.deliverable(&plan).await.head_revision.unwrap();
    let final_bytes = w.bytes.source_bytes(&w.deliverable(&plan).await.source).unwrap();
    let r9 = w.commit_as_member(&plan, &final_bytes, "v9", Some(&head), None).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.queued(&writer).await.iter().any(|text| text.contains(r9.as_str())));

    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn held_saves_wake_nobody_until_one_send_carries_them_with_the_notes() {
    let mut w = world("un1-held-saves").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    let set = |bytes: &[u8], cell: &str, value: f64| pill_office::apply_patches(bytes, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": cell, "value": { "type": "number", "value": value } })).unwrap()]).unwrap().bytes;
    // r1's own (not held) wake lands first, so it is never worked out after r3 is the head and told that the head
    // has moved on since, to r3.
    w.told(&writer, r1.as_str(), 1).await;

    // Two autosaves, each held: the thread is told of neither alone.
    let v2 = set(&book, "B3", 300.0);
    let r2 = w.commit_held(&plan, &v2, "v2", &r1).await;
    let v3 = set(&v2, "B2", 7.0);
    let r3 = w.commit_held(&plan, &v3, "v3", &r2).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.queued(&writer).await.iter().any(|text| text.contains(r2.as_str()) || text.contains(r3.as_str())), "held saves wake nobody: {:?}", w.queued(&writer).await);
    assert_eq!(w.queued(&writer).await.iter().filter(|text| text.contains("A person edited deliverable")).count(), 1, "only r1's own wake: {:?}", w.queued(&writer).await);

    // Send updates to thread: the edits since r1 and the one draft, in ONE wake.
    let added = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Check the totals" })).await;
    let note = match added.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    let sent = w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [note], "edits_from": r1 })).await;
    let marker = format!("{r1} (seq 1) → {r3} (seq 3)");
    let told = w.told(&writer, &marker, 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    let text = &told[0];
    assert!(text.contains("A person edited deliverable \"Plan.xlsx\""), "{text}");
    assert!(text.contains("- cells Sales!B3") && text.contains("- cells Sales!B2"), "the change set across both saves: {text}");
    assert!(text.contains("1 note on deliverable") && text.contains("Check the totals") && text.contains(note.as_str()), "{text}");
    // Exactly one message names the batch's note: never a second turn for the notes alone.
    assert_eq!(w.queued(&writer).await.iter().filter(|text| text.contains(note.as_str())).count(), 1);
    // Replayed: still one.
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &sent.events);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.queued(&writer).await.iter().filter(|text| text.contains(&marker)).count(), 1);

    // Edits alone (no drafts named): one wake, no notes part.
    let v4 = set(&v3, "B3", 1.0);
    let r4 = w.commit_held(&plan, &v4, "v4", &r3).await;
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "edits_from": r3 })).await;
    let told = w.told(&writer, &format!("→ {r4} (seq 4)"), 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(!told[0].contains("note on deliverable"), "{}", told[0]);

    // Nothing edited since, nothing drafted: nothing to send.
    assert!(w.send(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "edits_from": r4 })).await.is_err());

    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_send_with_the_persons_own_words_wakes_the_thread_once_with_all_of_it() {
    let mut w = world("dl2c-steer-send").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    let v2 = pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B3", "value": { "type": "number", "value": 300.0 } })).unwrap()]).unwrap().bytes;
    let r2 = w.commit_held(&plan, &v2, "v2", &r1).await;
    let added = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Check the totals" })).await;
    let note = match added.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    let steer = "About cells Sales!B3: keep it at 300\nand say why";
    let sent = w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [note], "edits_from": r1, "text": steer })).await;
    let told = w.told(&writer, note.as_str(), 1).await;
    assert_eq!(told.len(), 1, "one message: {told:?}");
    let text = &told[0];
    assert!(text.starts_with("The person wrote with this send:\nAbout cells Sales!B3: keep it at 300\nand say why\n"), "the words first, as written: {text}");
    assert!(text.contains("A person edited deliverable \"Plan.xlsx\"") && text.contains(&format!("→ {r2} (seq 2)")), "{text}");
    assert!(text.contains("1 note on deliverable") && text.contains("Check the totals"), "{text}");
    assert!(text.contains("Answer each by its id"), "the instructions kept: {text}");
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.queued(&writer).await.iter().filter(|t| t.contains(note.as_str()) || t.contains("keep it at 300")).count(), 1, "never a second turn for the words alone");

    // Replayed: still one. Other words on the same batch are another send.
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &sent.events);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(w.queued(&writer).await.iter().filter(|t| t.contains(note.as_str())).count(), 1);
    let mut other = sent.events.clone();
    for event in other.iter_mut().filter(|e| e.kind == pill_proto::EventKind::DeliverableNotesSent) {
        event.detail["text"] = json!("Different words");
    }
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &other);
    let told = w.told(&writer, note.as_str(), 2).await;
    assert!(told.iter().any(|t| t.contains("Different words")), "{told:?}");

    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_persons_words_to_a_settled_thread_bring_it_back_and_wake_it_once() {
    let mut w = world("dl2c-settled-steer").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let (plan, _r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    w.done(&member, "thread.archive", json!({ "thread": writer })).await;
    let added = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Too long" })).await;
    let note = match added.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "text": "Tighten the intro" })).await;
    let told = w.told(&writer, note.as_str(), 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("The person wrote with this send:\nTighten the intro\n") && told[0].contains("Too long"), "{}", told[0]);
    let id = writer.clone();
    let row = w.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread");
    assert_ne!(row.state, pill_proto::ThreadState::Archived, "brought back by the send");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_commit_racing_the_send_is_never_told_of_as_the_person_s() {
    // `#19158` P2-2: the person's held saves, then the agent commits on top before they press Send.
    let mut w = world("un1-race").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    let set = |bytes: &[u8], cell: &str, value: f64| pill_office::apply_patches(bytes, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": cell, "value": { "type": "number", "value": value } })).unwrap()]).unwrap().bytes;
    let v2 = set(&book, "B3", 300.0);
    let r2 = w.commit_held(&plan, &v2, "v2", &r1).await;
    w.bytes.set_writable(true);
    let theirs = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r2, "patches": set_b2(2.0, 100.0), "summary": "Agent's own" })).await.unwrap();
    assert_eq!(theirs["outcome"], "committed", "{theirs}");
    let agent_rev = theirs["revision_id"].as_str().unwrap().to_owned();
    // Only a person sends edits: a thread asking is refused.
    assert!(w.send(&Actor::Thread { thread: writer.clone() }, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "edits_from": r1 })).await.is_err());
    // The person's send: their own range (r1 → r2), worded as their edit, the agent's change not mixed in.
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "edits_from": r1 })).await;
    let told = w.told(&writer, &format!("{r1} (seq 1) → {r2} (seq 2)"), 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    let text = &told[0];
    assert!(text.contains("A person edited deliverable"), "{text}");
    assert!(!text.contains("accepted a proposed edit"), "{text}");
    assert!(text.contains("- cells Sales!B3") && !text.contains("- cells Sales!B2"), "the person's change alone: {text}");
    assert!(text.contains(&format!("The head has moved on since, to {agent_rev}")), "{text}");
    w.hub.stop().await;
}

#[test]
fn the_hubs_deliverable_tools_are_offered_as_their_kind_reads_and_never_to_contacts() {
    use pill_hub::tools::{allowed, hub_tools, AssistantCaller, WORKER_TOOLS};
    let tools = hub_tools(None);
    for (name, reads) in [("deliverable_inspect", true), ("deliverable_patch", false), ("deliverable_propose", false), ("deliverable_diff", true), ("deliverable_commit", false), ("deliverable_save", false)] {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is offered"));
        assert_eq!(tool.reads, reads, "{name}");
        assert!(WORKER_TOOLS.contains(&name), "{name} is a worker's");
        for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }] {
            assert!(allowed(name, &caller), "{name}: {caller:?}");
        }
        assert!(!allowed(name, &AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into())), "{name}: a contact");
    }
    // A deliverable's lifecycle (DL-3P): registered, pinned on the notice
    // or ask that delivers it, and the record's reads of it, every owner's
    // tier's (the worker's by `WORKER_TOOLS`), never a contact's.
    let contact = AssistantCaller::Contact((pill_proto::Capabilities { auto_reply: true, public_lookups: true, memory: pill_proto::MemoryMode::ReadStore, run_tools: true, a2a_enabled: true, wiki: None, hive_mind: None, private_from_contacts: false }).into());
    for name in ["deliverable_register", "deliverable_pin", "deliverables_list", "deliverables_get", "deliverables_revisions", "deliverables_pins"] {
        assert!(WORKER_TOOLS.contains(&name), "{name} is a worker's");
        for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }, AssistantCaller::Worker { drafts_outward: true }] {
            assert!(allowed(name, &caller), "{name}: {caller:?}");
        }
        assert!(!allowed(name, &contact), "{name}: a contact");
    }
    // Held to what a hub's configuration names.
    let only = ["deliverable.inspect".to_owned()];
    assert_eq!(hub_tools(Some(&only)).iter().map(|tool| tool.name.as_str()).collect::<Vec<_>>(), ["deliverable_inspect"]);
    // The six (`pill_hub::deliverables::TOOLS`, the sixth `deliverable_save`),
    // and a cloud provider's four (DL-4): `deliverable.provider_*` are
    // deliverable tools too.
    let only = ["deliverable.*".to_owned()];
    let offered = hub_tools(Some(&only));
    let mut names: Vec<&str> = offered.iter().map(|tool| tool.name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "deliverable_commit",
            "deliverable_diff",
            "deliverable_inspect",
            "deliverable_patch",
            "deliverable_propose",
            "deliverable_provider_link",
            "deliverable_provider_purge",
            "deliverable_provider_status",
            "deliverable_provider_sync",
            "deliverable_save",
        ]
    );
    for (name, reads) in [("deliverable_provider_link", false), ("deliverable_provider_sync", false), ("deliverable_provider_status", true), ("deliverable_provider_purge", false)] {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("{name} is offered"));
        assert_eq!(tool.reads, reads, "{name}");
        assert!(WORKER_TOOLS.contains(&name), "{name} is a worker's");
        for caller in [AssistantCaller::Owner, AssistantCaller::Work, AssistantCaller::Hive, AssistantCaller::Worker { drafts_outward: false }] {
            assert!(allowed(name, &caller), "{name}: {caller:?}");
        }
        assert!(!allowed(name, &contact), "{name}: a contact");
    }
}

// ------------------------------------------------- the write seam, scripted

use std::collections::VecDeque;
use std::sync::Mutex;

use pill_hub::deliverables::{BoxFut, ByteSourceError, DeliverableByteSource, WrittenBack};

/// What one write-back does, in order: written as the bytes in memory are,
/// after something else happens first (a person's commit landing while the
/// write is under way), or refused.
enum Step {
    Write,
    After(Box<dyn FnOnce() -> BoxFut<'static, ()> + Send>),
    Refuse(ByteSourceError),
    /// Something else happens first, then the write is refused.
    RefuseAfter(Box<dyn FnOnce() -> BoxFut<'static, ()> + Send>, ByteSourceError),
}

/// Bytes in memory whose write-backs follow a script; once it runs out,
/// each writes as the bytes in memory do.
struct Scripted {
    inner: Arc<MemoryByteSource>,
    steps: Mutex<VecDeque<Step>>,
    /// By when the last write-back was told to have it staged.
    until: Mutex<Option<tokio::time::Instant>>,
}

impl Scripted {
    fn then(&self, step: Step) {
        self.steps.lock().unwrap().push_back(step);
    }
}

impl DeliverableByteSource for Scripted {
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
        *self.until.lock().unwrap() = Some(until);
        let step = self.steps.lock().unwrap().pop_front().unwrap_or(Step::Write);
        Box::pin(async move {
            match step {
                Step::Write => self.inner.write_back(actor, deliverable, bytes, expected_sha256, expected_external_version, until).await,
                Step::After(first) => {
                    let written = self.inner.write_back(actor, deliverable, bytes, expected_sha256, expected_external_version, until).await;
                    first().await;
                    written
                }
                Step::Refuse(why) => Err(why),
                Step::RefuseAfter(first, why) => {
                    first().await;
                    Err(why)
                }
            }
        })
    }
}

fn scripted(w: &World) -> Arc<Scripted> {
    let scripted = Arc::new(Scripted { inner: w.bytes.clone(), steps: Mutex::new(VecDeque::new()), until: Mutex::new(None) });
    w.hub.tools.deliverables().set_byte_source(scripted.clone());
    w.bytes.set_writable(true);
    scripted
}

/// A person's commit of `bytes` over `head`, to land while an agent's
/// write is under way.
fn persons_commit(w: &World, deliverable: &DeliverableId, head: &DeliverableRevisionId, bytes: &[u8], snapshot: &str) -> Box<dyn FnOnce() -> BoxFut<'static, ()> + Send> {
    let content = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: "/work/plan.xlsx".into(), snapshot_id: Some(snapshot.into()) };
    w.bytes.put_content(&content, bytes.to_vec());
    let args = json!({ "deliverable": deliverable, "content_ref": content, "sha256": pill_proto::sha256_hex(bytes), "byte_size": bytes.len(), "summary": "A person's save", "expect_head": head });
    let (way, member, id) = (w.hub.way.clone(), w.member.clone(), format!("dl3a-race-{snapshot}"));
    Box::new(move || Box::pin(async move {
        way.send(member, Some(id), "deliverable.commit_revision", args, Vec::new()).await.expect("the person's commit lands");
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_write_seam_rolls_back_proposes_under_a_late_lease_and_never_loops_on_drift() {
    let mut w = world("dl3a-seam").await;
    let writer = w.writer.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    let source = w.deliverable(&plan).await.source;
    let script = scripted(&w);

    // A person's commit lands while the agent's write is under way: the
    // agent's commit is refused, its bytes go back, and it is told so.
    let theirs = pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B3", "value": { "type": "number", "value": 7.0 } })).unwrap()]).unwrap().bytes;
    script.then(Step::After(persons_commit(&w, &plan, &r1, &theirs, "race-1")));
    let refused = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    let r2 = w.deliverable(&plan).await.head_revision.unwrap();
    assert_ne!(r2, r1);
    assert_eq!((&refused["code"], &refused["head_revision"], &refused["rollback"]), (&json!("stale_revision"), &json!(r2), &json!("rolled_back")), "{refused}");
    assert_eq!(refused["live_sha256"], json!(pill_proto::sha256_hex(&book)), "the base's bytes are back: {refused}");
    assert_eq!(w.bytes.source_bytes(&source).unwrap(), book);

    // The same race, and the bytes cannot go back: said, never hidden.
    w.bytes.put_source(&source, theirs.clone());
    script.then(Step::After(persons_commit(&w, &plan, &r2, &theirs, "race-2")));
    script.then(Step::Refuse(ByteSourceError::Conflict { current_sha256: Some("f".repeat(64)), message: "the file changed".into() }));
    let refused = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r2, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!((&refused["code"], &refused["rollback"], &refused["live_sha256"]), (&json!("stale_revision"), &json!("failed"), &json!("f".repeat(64))), "{refused}");
    let r3 = w.deliverable(&plan).await.head_revision.unwrap();
    w.bytes.put_source(&source, theirs.clone());

    // A person's lock found at write time: proposed, nothing written.
    let writes = w.bytes.writes();
    script.then(Step::Refuse(ByteSourceError::HumanLease(ActiveHumanLease { holder: "the owner in Excel".into(), since: 1, until: None })));
    let proposed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap();
    assert_eq!((&proposed["outcome"], &proposed["reason"], &proposed["lease"]["holder"]), (&json!("proposed"), &json!("active_human_lease"), &json!("the owner in Excel")), "{proposed}");
    assert_eq!(w.revision(proposed["revision_id"].as_str().unwrap()).await.parents, vec![r3.clone()]);
    assert_eq!(w.bytes.writes(), writes);
    assert!(proposed.get("change_set_summary").is_none(), "the change set is said once: {proposed}");
    assert!(proposed["headline"].is_string() && proposed["change_set"].is_object(), "{proposed}");

    // The file changed outside the record while the head stayed: drift,
    // with the head, never a stale base to retry.
    script.then(Step::Refuse(ByteSourceError::Conflict { current_sha256: Some("e".repeat(64)), message: "the file changed".into() }));
    let drift = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!((&drift["code"], &drift["head_revision"], &drift["current_sha256"]), (&json!("source_drift"), &json!(r3), &json!("e".repeat(64))), "{drift}");
    assert!(!drift.to_string().contains("deliverable_commit_revision"), "a drift answer names no commit tool, whoever may call it: {drift}");

    // Writes unwired though the source says it writes: proposed.
    script.then(Step::Refuse(ByteSourceError::WriteBackendUnavailable));
    let unwired = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap();
    assert_eq!((&unwired["outcome"], &unwired["reason"]), (&json!("proposed"), &json!("source_not_writable")), "{unwired}");

    // Its machine too slow to take it: told by when, counted from the
    // call's start, then nothing written or proposed, and to try again.
    script.then(Step::Refuse(ByteSourceError::Late));
    let (count, began) = (w.deliverable(&plan).await.revision_count, tokio::time::Instant::now());
    let late = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!((&late["code"], &late["retryable"]), (&json!("unavailable"), &json!(true)), "{late}");
    assert!(late["message"].as_str().is_some_and(|why| why.contains("this try wrote nothing") && why.contains("deliverable_propose")), "{late}");
    let until = script.until.lock().unwrap().expect("a write-back");
    let within = pill_hub::deliverables::STAGED_WITHIN;
    assert!(until >= began + within && until <= tokio::time::Instant::now() + within, "counted from the call's start");
    assert_eq!((w.deliverable(&plan).await.revision_count, w.bytes.writes()), (count, writes));

    // And a clean write: committed over the base.
    let committed = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r3, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let r4: DeliverableRevisionId = committed["revision_id"].as_str().unwrap().parse().unwrap();

    // A write refused as changed while a person's commit moved the head:
    // stale, with the new head, never drift.
    script.then(Step::RefuseAfter(persons_commit(&w, &plan, &r4, &theirs, "race-3"), ByteSourceError::Conflict { current_sha256: Some("d".repeat(64)), message: "the file changed".into() }));
    let stale = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r4, "patches": set_b2(6.0, 5.0), "summary": "Six" })).await.unwrap_err();
    let r5 = w.deliverable(&plan).await.head_revision.unwrap();
    assert_ne!(r5, r4);
    assert_eq!((&stale["code"], &stale["head_revision"], &stale["current_sha256"]), (&json!("stale_revision"), &json!(r5), &json!("d".repeat(64))), "{stale}");
    w.hub.stop().await;
}

/// A machine's file changed outside the record to the very bytes a thread
/// commits over the head: they are its next revision as the file is,
/// nothing written, never a head that "moved". One that did move while it
/// was made is still a stale base, with the head there now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bytes_the_file_already_holds_are_committed_on_the_head_they_were_sent_over() {
    let mut w = world("dl-drift-same-bytes").await;
    let writer = w.writer.clone();
    let book = workbook();
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), book.clone()).await;
    let source = w.deliverable(&plan).await.source;
    let script = scripted(&w);
    let edited = |value: f64| pill_office::apply_patches(&book, &[serde_json::from_value(json!({ "op": "xlsx_set_cell", "sheet": { "name": "Sales" }, "cell": "B3", "value": { "type": "number", "value": value } })).unwrap()]).unwrap().bytes;
    let commit = |bytes: &[u8], parent: &DeliverableRevisionId| json!({ "deliverable": plan, "bytes_base64": pill_hub::pictures::base64_encode(bytes), "parents": [parent], "summary": "Seven" });
    let holds = |bytes: &[u8]| ByteSourceError::Conflict { current_sha256: Some(pill_proto::sha256_hex(bytes)), message: "the file changed".into() };

    let (seven, writes) = (edited(7.0), w.bytes.writes());
    w.bytes.put_source(&source, seven.clone());
    script.then(Step::Refuse(holds(&seven)));
    let committed = w.call(&writer, "deliverable_commit", commit(&seven, &r1)).await.unwrap();
    assert_eq!(committed["outcome"], "committed", "{committed}");
    let r2 = w.deliverable(&plan).await.head_revision.unwrap();
    let row = w.revision(r2.as_str()).await;
    assert_ne!(r2, r1);
    assert_eq!((row.parents, &row.sha256), (vec![r1], &pill_proto::sha256_hex(&seven)));
    // Its snapshot is the file as it is; bytes in memory are told of it.
    w.bytes.put_content(&row.content_ref, seven.clone());
    assert_eq!(w.bytes.writes(), writes, "nothing is written over what the file holds already");

    // A person's commit moved the head meanwhile: stale, none of it kept.
    let eight = edited(8.0);
    script.then(Step::RefuseAfter(persons_commit(&w, &plan, &r2, &book, "moved"), holds(&eight)));
    let stale = w.call(&writer, "deliverable_commit", commit(&eight, &r2)).await.unwrap_err();
    let r3 = w.deliverable(&plan).await.head_revision.unwrap();
    assert_ne!(r3, r2);
    assert_eq!((&stale["code"], &stale["head_revision"]), (&json!("stale_revision"), &json!(r3)), "{stale}");
    w.hub.stop().await;
}

/// The tools a thread is offered of the deliverable families: listed, or
/// found with `tool_find` where its surface is tiered.
async fn deliverable_tools_of(w: &mut World, thread: &ThreadId) -> Vec<String> {
    let (_, list) = w.hub.tools.list_for(thread).await;
    let mut names: Vec<String> = list.iter().map(|tool| tool.name.clone()).filter(|name| name.starts_with("deliverable")).collect();
    if list.iter().any(|tool| tool.name == "tool_find") {
        // `tool_find` gives up to five a query: asked twice a family.
        for (family, query) in [("deliverable", "deliverable notes patch inspect"), ("deliverable", "register pin deliverable diff propose"), ("deliverable", "commit deliverable revision bytes text base64"), ("deliverables", "deliverable notes list get"), ("deliverables", "revisions pins deliverable")] {
            let found = w.call(thread, "tool_find", json!({ "query": query, "family": family })).await.unwrap();
            // Only the names of its hits (`matches[].name`): never a name
            // quoted in another hit's description or schema.
            let matches = found["matches"].as_array().unwrap_or_else(|| panic!("tool_find answers with its matches: {found}"));
            for name in matches.iter().filter_map(|hit| hit["name"].as_str()) {
                if name.starts_with("deliverable") && !names.iter().any(|n| n == name) {
                    names.push(name.to_owned());
                }
            }
        }
    }
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_and_its_helper_are_never_offered_what_writes_and_a_worker_answers_notes() {
    let mut w = world("dl3a-offers").await;
    let (writer, reader) = (w.writer.clone(), w.reader.clone());
    let writes = ["deliverable_note_update", "deliverable_patch", "deliverable_propose", "deliverable_register", "deliverable_pin", "deliverable_commit"];
    let reads = ["deliverable_inspect", "deliverable_diff", "deliverables_notes", "deliverables_list", "deliverables_get", "deliverables_revisions", "deliverables_pins"];

    let theirs = deliverable_tools_of(&mut w, &writer).await;
    for name in writes.iter().chain(&reads) {
        assert!(theirs.iter().any(|n| n == name), "a worker is offered {name}: {theirs:?}");
    }
    let readers = deliverable_tools_of(&mut w, &reader).await;
    for name in reads {
        assert!(readers.iter().any(|n| n == name), "a reader keeps {name}: {readers:?}");
    }
    for name in writes {
        assert!(!readers.iter().any(|n| n == name), "a reader is offered {name}: {readers:?}");
    }
    // A helper of the reader reads only, as its parent does.
    let docs = w.docs.clone();
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "Help the reader", "project": docs, "parent": { "thread": reader, "as": "helper" } })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a reader's helper".into(), hidden: false, scope: None });
    let helper = match w.hub.record.apply(pill_proto::Envelope::new("dl3a-helper", Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.unwrap().output {
        Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
        other => panic!("{other:?}"),
    };
    let helpers = deliverable_tools_of(&mut w, &helper).await;
    for name in writes {
        assert!(!helpers.iter().any(|n| n == name), "a reader's helper is offered {name}: {helpers:?}");
    }

    // A worker reads and answers the notes its wake tells it of.
    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    let member = w.member.clone();
    let note = match w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Tighten it", "send": true })).await.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    let notes = w.call(&writer, "deliverables_notes", json!({ "deliverable": plan })).await.unwrap();
    assert!(notes.to_string().contains(note.as_str()), "{notes}");
    w.call(&writer, "deliverable_note_update", json!({ "note": note, "reply": "Tightened in the next revision" })).await.unwrap();
    // The reader and its helper may not, however they call: by name, or
    // through `tool_run`. The note stays as the worker left it.
    let note_now = |w: &World| {
        let (record, id) = (w.hub.record.clone(), note.clone());
        async move { record.read(move |store| store.find::<pill_proto::DeliverableNote>(id.as_str())).await.unwrap().expect("the note") }
    };
    let before = note_now(&w).await;
    assert_eq!(before.replies.len(), 1);
    for thread in [&reader, &helper] {
        for (tool, args) in [
            ("deliverable_note_update", json!({ "note": note, "reply": "A reader's answer", "status": "resolved" })),
            ("deliverable_propose", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })),
            ("deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": set_b2(5.0, 100.0), "summary": "Five" })),
            ("deliverable_register", json!({ "deliverable": plan })),
            ("deliverable_commit", json!({ "deliverable": plan, "text": "A reader's bytes", "parents": [r1], "summary": "Five" })),
            ("deliverable_pin", json!({ "notice": "ntc_01JD0000000000000000000001", "deliverables": [{ "deliverable": plan, "revision": r1 }] })),
        ] {
            let direct = w.call(thread, tool, args.clone()).await.unwrap_err();
            assert_eq!(direct["code"], "read_only", "{thread} {tool} by name: {direct}");
            // Through `tool_run` too: the same structured refusal, never a
            // tool that is merely not listed.
            let via = w.call(thread, "tool_run", json!({ "name": tool, "args": args })).await.unwrap_err();
            assert_eq!(via["code"], "read_only", "{thread} {tool} through tool_run: {via}");
        }
    }
    let after = note_now(&w).await;
    assert_eq!((after.replies.len(), after.status, after.rev), (1, before.status, before.rev), "a reader changed the note");

    // It raises asks, but none that pins: an ask's `deliverables` would be a `deliverable_pin` it is refused. Said as
    // a list, as a harness's JSON string of one, or as anything but a list: nothing is raised.
    let asks = |w: &World| {
        let record = w.hub.record.clone();
        async move { record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap().len() }
    };
    let raising = |deliverables: Option<Value>| {
        let mut args = json!({
            "title": "Is the plan right?",
            "context": "I read the plan for the client and the totals on the second sheet look low. Say whether they should go up before it is sent.",
            "parts": [{ "kind": "text", "question": "Should the totals go up?" }],
        });
        if let Some(deliverables) = deliverables {
            args["deliverables"] = deliverables;
        }
        args
    };
    let pinning = json!([{ "deliverable": plan, "revision": r1 }]);
    let raised_before = asks(&w).await;
    for thread in [&reader, &helper] {
        for deliverables in [pinning.clone(), json!(pinning.to_string()), pinning[0].clone()] {
            let args = raising(Some(deliverables));
            let direct = w.call(thread, "ask_raise", args.clone()).await.unwrap_err();
            assert_eq!(direct["code"], "read_only", "{thread} {args}: {direct}");
            // Listed to every thread, so never run through `tool_run`: no way round.
            assert!(w.call(thread, "tool_run", json!({ "name": "ask_raise", "args": args })).await.is_err(), "{thread} {args}");
        }
    }
    assert_eq!(asks(&w).await, raised_before, "a reader's pinning ask was raised");
    w.call(&reader, "ask_raise", raising(Some(json!([])))).await.expect("an ask pinning nothing is a reader's to raise");
    w.call(&helper, "ask_raise", raising(None)).await.expect("so is one naming no `deliverables`");
    assert_eq!(asks(&w).await, raised_before + 2);
    // A worker's arrives with its file.
    w.call(&writer, "ask_raise", raising(Some(pinning))).await.expect("a worker's ask pins");
    let shown = w.hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap().into_iter().find(|ask| ask.pinned_deliverables_count == 1).expect("the worker's ask");
    assert_eq!((shown.raised.by, shown.pins_rev), (Actor::Thread { thread: writer.clone() }, shown.rev));
    assert_eq!(w.deliverable(&plan).await.revision_count, 1, "a reader proposed nothing");

    // A wake to the reader tells it how to look, never to write.
    w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "For the reader alone", "send": true, "thread": reader })).await;
    let told = w.told(&reader, "For the reader alone", 1).await;
    assert!(told[0].contains("This thread only reads") && !told[0].contains("deliverable_note_update") && !told[0].contains("deliverable_patch"), "{}", told[0]);
    w.hub.stop().await;
}

/// An OLE compound file holding an encrypted OOXML package.
fn encrypted_package() -> Vec<u8> {
    let mut bytes = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    bytes.extend(std::iter::repeat_n(0u8, 504));
    bytes.extend("EncryptedPackage".encode_utf16().flat_map(u16::to_le_bytes));
    bytes.extend(std::iter::repeat_n(0u8, 64));
    bytes
}

/// The plain workbook with an SVG image that names an external DTD.
fn workbook_with_dtd_image() -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(workbook())).unwrap();
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).unwrap();
        if name == "[Content_Types].xml" {
            data = String::from_utf8(data).unwrap().replace("<Default Extension=\"xml\"", "<Default Extension=\"svg\" ContentType=\"image/svg+xml\"/><Default Extension=\"xml\"").into_bytes();
        }
        w.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(&data).unwrap();
    }
    w.start_file("xl/media/image1.svg", zip::write::SimpleFileOptions::default()).unwrap();
    w.write_all(br#"<?xml version="1.0"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg xmlns="http://www.w3.org/2000/svg"/>"#).unwrap();
    w.finish().unwrap().into_inner()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn protected_packages_misspelled_fields_and_dtd_parts_are_said() {
    let mut w = world("dl3a-refusals").await;
    let writer = w.writer.clone();

    let (locked, l1) = w.register("Locked.xlsx", XLSX, "/work/locked.xlsx", Some(&writer), encrypted_package()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": locked })).await.unwrap();
    assert!(seen["warning"].as_str().is_some_and(|said| said.contains("encrypted")), "{seen}");
    let refused = w.call(&writer, "deliverable_patch", json!({ "deliverable": locked, "base_revision": l1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap_err();
    assert_eq!(refused["code"], "protected_package", "{refused}");

    let (plan, r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    let blind = w.call(&writer, "deliverable_patch", json!({ "deliverable": plan, "base_revision": r1, "patches": [{ "op": "xlsx_set_cell", "sheet": "Sales", "cell": "B2", "value": 5, "expected": { "value": 100 } }], "summary": "Five" })).await.unwrap_err();
    assert_eq!(blind["code"], "invalid_arguments", "{blind}");
    assert!(blind["message"].as_str().unwrap().contains("no field `expected`"), "{blind}");
    assert_eq!(w.deliverable(&plan).await.revision_count, 1, "nothing recorded");

    let (pictured, p1) = w.register("Pictured.xlsx", XLSX, "/work/pictured.xlsx", Some(&writer), workbook_with_dtd_image()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": pictured })).await.unwrap();
    assert!(seen["warning"].as_str().is_some_and(|said| said.contains("declares a DTD") && said.contains("xl/media/image1.svg")), "{seen}");
    let proposed = w.call(&writer, "deliverable_propose", json!({ "deliverable": pictured, "base_revision": p1, "patches": set_b2(5.0, 100.0), "summary": "Five" })).await.unwrap();
    assert!(proposed["warning"].as_str().is_some_and(|said| said.contains("xl/media/image1.svg")), "{proposed}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_batch_wakes_the_thread_it_was_sent_to_alone_and_never_across_a_sealed_wall() {
    let mut w = world("dl3a-wake-walls").await;
    let (writer, reader, sealed) = (w.writer.clone(), w.reader.clone(), w.sealed.clone());
    let (plan, _) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    w.told(&writer, "A person edited deliverable \"Plan.xlsx\"", 1).await;
    let member = w.member.clone();

    // Sent to another thread of the project: that thread is told, the
    // deliverable's own is not.
    w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "For the reader" })).await;
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "thread": reader })).await;
    let told = w.told(&reader, "For the reader", 1).await;
    assert!(told[0].starts_with("1 note on deliverable \"Plan.xlsx\"") && told[0].contains("came from a person's review"), "{}", told[0]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.queued(&writer).await.iter().any(|text| text.contains("For the reader")));

    // A sealed project's deliverable tells its own thread alone.
    let client_a = w.deliverable_project_of(&sealed).await;
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: "/client-a/brief.xlsx".into() };
    let secret = match w.done(&member, "deliverable.register", json!({ "project": client_a, "thread": sealed, "name": "Brief.xlsx", "media_type": XLSX, "source": source })).await.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
        other => panic!("{other:?}"),
    };
    w.bytes.put_source(&source, workbook());
    w.commit_as_member(&secret, &workbook(), "client-1", None, None).await;
    w.told(&sealed, "Brief.xlsx", 1).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    for thread in [&writer, &reader] {
        assert!(!w.queued(thread).await.iter().any(|text| text.contains("Brief.xlsx") || text.contains(secret.as_str())), "{thread} is told nothing across the wall");
    }
    // Nor can a thread there read it.
    let hidden = w.call(&writer, "deliverable_inspect", json!({ "deliverable": secret })).await.unwrap_err();
    assert_eq!(hidden["code"], "not_found", "{hidden}");
    w.hub.stop().await;
}

// ------------------------------------------------------- first revision

/// The output of a `deliverable.register`: its id and the head said.
fn registered(applied: &Applied) -> (DeliverableId, Option<DeliverableRevisionId>) {
    match &applied.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, head_revision, .. } } => (deliverable.clone(), head_revision.clone()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_on_a_deliverable_with_no_revision_commits_its_first_from_its_bytes_and_a_late_save_builds_on_it() {
    let mut w = world("dl-p0-first-revision").await;
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let book = workbook();

    // Registered for a thread, titled for people, as agents deliver: no
    // revision yet, and registering commits none (a caller that commits its
    // own first revision keeps revision 1 as its own).
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: "/work/q1_operating_plan.xlsx".into() };
    w.bytes.put_source(&source, book.clone());
    let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": "Q1 Operating Plan (XLSX)", "media_type": XLSX, "source": source })).await.unwrap();
    let (plan, head) = registered(&made);
    assert_eq!(head, None);
    assert_eq!(w.deliverable(&plan).await.revision_count, 0);

    // A person's first note: its first revision is the hub's, of the file as
    // it is, and the note lands on it.
    let noted = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Tighten the forecast" })).await;
    assert!(matches!(&noted.output, Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { .. } }), "{:?}", noted.output);
    let r1 = w.deliverable(&plan).await.head_revision.expect("its first revision");
    let row = w.revision(r1.as_str()).await;
    assert_eq!((row.seq, row.state, &row.actor, row.summary.as_str()), (1, RevisionState::Committed, &Actor::Hub, pill_hub::deliverables::INITIAL_SUMMARY));
    assert_eq!((row.sha256.clone(), row.byte_size), (pill_proto::sha256_hex(&book), book.len() as u64));
    assert!(matches!(&row.content_ref, RevisionContentRef::NodeSnapshot { path, snapshot_id: None, .. } if path == "/work/q1_operating_plan.xlsx"), "{:?}", row.content_ref);
    // A second note: the same head, nothing more committed.
    w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "And the hiring line" })).await;
    assert_eq!(w.deliverable(&plan).await.revision_count, 1);
    // The hub's first revision is no person's edit: its thread is not woken.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!w.queued(&writer).await.iter().any(|text| text.contains("A person edited")), "{:?}", w.queued(&writer).await);

    // A save sent by an editor that read the file before it had a revision
    // (no head named) builds on that first revision; told again, answered
    // the same.
    let content = RevisionContentRef::NodeSnapshot { node: w.node.clone(), path: "/work/q1_operating_plan.xlsx".into(), snapshot_id: Some("saved".into()) };
    let save = json!({ "deliverable": plan, "content_ref": content, "sha256": pill_proto::sha256_hex(b"saved"), "byte_size": 5, "summary": "A person's save" });
    let first = Box::pin(w.hub.way.send(member.clone(), Some("dl-p0-late-save".into()), "deliverable.commit_revision", save.clone(), Vec::new())).await.unwrap();
    let r2 = match &first.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, head_revision, .. } } => {
            assert_eq!(head_revision.as_ref(), Some(revision));
            revision.clone()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(w.revision(r2.as_str()).await.parents, vec![r1.clone()]);
    let save_again = save.clone();
    let told_again = Box::pin(w.hub.way.send(member.clone(), Some("dl-p0-late-save".into()), "deliverable.commit_revision", save, Vec::new())).await.unwrap();
    assert_eq!(told_again.output, first.output, "told again, the same answer");
    assert_eq!(w.deliverable(&plan).await.revision_count, 2);
    // Past a person's revision, a commit naming no head is refused as before.
    let blind = json!({ "deliverable": plan, "content_ref": content, "sha256": pill_proto::sha256_hex(b"blind"), "byte_size": 5, "summary": "Blind" });
    assert!(matches!(w.send(&member, "deliverable.commit_revision", blind).await, Err(pill_proto::Rejected::Conflict { .. })));
    // Told again once more after a later revision landed on it (a shim's late retry): still the first answer, never
    // `IdReused`, and nothing more committed.
    let r3 = w.commit_as_member(&plan, b"later", "later", Some(&r2), None).await;
    assert_eq!(w.deliverable(&plan).await.head_revision.as_ref(), Some(&r3));
    let late = Box::pin(w.hub.way.send(member.clone(), Some("dl-p0-late-save".into()), "deliverable.commit_revision", save_again, Vec::new())).await;
    assert_eq!(late.map(|applied| applied.output), Ok(first.output.clone()), "a late retry is answered as the first");
    assert_eq!(w.deliverable(&plan).await.revision_count, 3);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_or_pin_on_a_deliverable_with_no_revision_commits_its_first_and_a_machine_away_refuses_nothing() {
    let mut w = world("dl-p0-note-pin").await;
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let book = workbook();

    // Registered while its machine is away: no revision yet, as any
    // deliverable registered without one.
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: "/work/launch.xlsx".into() };
    let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": "Launch Plan", "media_type": XLSX, "source": source })).await.unwrap();
    let (plan, head) = registered(&made);
    assert_eq!(head, None);
    assert_eq!(w.deliverable(&plan).await.revision_count, 0);

    // A note while it is still away: refused as before, in the record's words.
    let refused = w.send(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Too early" })).await.unwrap_err();
    assert!(format!("{refused:?}").contains("no revision yet"), "{refused:?}");

    // Back: a thread that only reads still gives it none.
    w.bytes.put_source(&source, book.clone());
    let reader = Actor::Thread { thread: w.reader.clone() };
    assert!(w.send(&reader, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "A reader's word" })).await.is_err());
    assert_eq!(w.deliverable(&plan).await.revision_count, 0);
    // The member's first note lands on its first revision.
    let noted = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Tighten the forecast" })).await;
    assert!(matches!(&noted.output, Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { .. } }), "{:?}", noted.output);
    let r1 = w.deliverable(&plan).await.head_revision.expect("its first revision");
    let row = w.revision(r1.as_str()).await;
    assert_eq!((row.seq, &row.actor, row.sha256.clone()), (1, &Actor::Hub, pill_proto::sha256_hex(&book)));

    // Another deliverable pinned on a notice at its head while it has none:
    // pinned at the first revision made for it.
    let artifact = DeliverableSource::Artifact { attachment: kept(&w, b"brief bytes") };
    let brief = match w.done(&member, "deliverable.register", json!({ "project": docs, "name": "Launch Brief (DOCX)", "media_type": "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "source": artifact })).await.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, head_revision: None, .. } } => deliverable,
        other => panic!("{other:?}"),
    };
    w.bytes.put_source(&artifact, b"brief bytes".to_vec());
    let notice = w.created("notice.post", json!({ "text": "The launch brief is ready", "project": docs })).await;
    w.done(&member, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": brief }] })).await;
    let first = w.deliverable(&brief).await.head_revision.expect("its first revision");
    assert!(matches!(w.revision(first.as_str()).await.content_ref, RevisionContentRef::Attachment { .. }));
    let pins = w.hub.record.read(move |store| store.deliverables_read(&member, "deliverables.pins", json!({ "notice": notice }))).await.unwrap();
    assert!(pins.to_string().contains(first.as_str()), "pinned at its first revision: {pins}");
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_pinning_its_delivery_gives_it_a_first_revision_that_steers_and_flags_nothing() {
    let mut w = world("dl-p0-agent-pin").await;
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let agent = Actor::Thread { thread: writer.clone() };
    let book = workbook();
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: "/work/board_pack.xlsx".into() };
    let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": "Board Pack (XLSX)", "media_type": XLSX, "source": source })).await.unwrap();
    let (pack, head) = registered(&made);
    assert_eq!(head, None);
    w.bytes.put_source(&source, book.clone());

    // As agents deliver: a notice of its own, then the file pinned at its head, by the thread itself.
    let posted = w.send(&agent, "notice.post", json!({ "text": "The board pack is ready", "project": docs })).await.unwrap();
    let notice = match posted.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    // Refused on its face (another's notice, a pin of one twice, more than a pin holds): nothing read, nothing committed.
    let mine = w.created("notice.post", json!({ "text": "The member's own", "project": docs })).await;
    assert!(w.send(&agent, "deliverable.pin", json!({ "notice": mine, "deliverables": [{ "deliverable": pack }] })).await.is_err());
    assert!(w.send(&agent, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": pack }, { "deliverable": pack }] })).await.is_err());
    let many: Vec<Value> = (0..13).map(|_| json!({ "deliverable": pack })).collect();
    assert!(w.send(&agent, "deliverable.pin", json!({ "notice": notice, "deliverables": many })).await.is_err());
    assert_eq!(w.deliverable(&pack).await.revision_count, 0, "nothing committed for a pin the record refuses");

    w.done(&agent, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": pack }] })).await;
    let r1 = w.deliverable(&pack).await.head_revision.expect("its first revision");
    let row = w.revision(r1.as_str()).await;
    assert_eq!((row.seq, &row.actor, row.sha256.clone()), (1, &Actor::Hub, pill_proto::sha256_hex(&book)));
    let reader = member.clone();
    let id = notice.clone();
    let pins = w.hub.record.read(move |store| store.deliverables_read(&reader, "deliverables.pins", json!({ "notice": id }))).await.unwrap();
    assert!(pins.to_string().contains(r1.as_str()), "pinned at its first revision: {pins}");

    // That revision is the hub's own, of the bytes registered: stale work reads no change in it, and watched paths
    // are not checked for it. A person's commit after it is a change, as before.
    let after = w.commit_as_member(&pack, b"edited", "edit-1", Some(&r1), None).await;
    let events = w.hub.record.read(|store| store.events_since(pill_proto::Revision::ZERO)).await.unwrap();
    let committed: Vec<&pill_proto::Event> = events.iter().filter(|e| e.kind == pill_proto::EventKind::DeliverableRevisionCommitted && e.detail["deliverable"] == json!(pack)).collect();
    assert_eq!(committed.len(), 2, "{committed:?}");
    let (first, second) = (committed[0].clone(), committed[1].clone());
    assert_eq!(first.detail["revision"], json!(r1));
    assert!(pill_hub::deliverables::is_initial_revision_event(&first));
    assert!(!pill_hub::deliverables::is_initial_revision_event(&second));
    // Watched paths (`WatchPaths::note_events`) pass the first by, and take the person's commit.
    assert_eq!(pill_hub::stale_work::watched_deliverable_change(&first), None);
    assert_eq!(pill_hub::stale_work::watched_deliverable_change(&second).as_ref(), Some(&pack));
    assert_eq!(second.detail["revision"], json!(after));
    let (none, some) = w.hub.record.read(move |store| Ok((pill_hub::stale_work::read_change(store, &first)?.is_none(), pill_hub::stale_work::read_change(store, &second)?.is_some()))).await.unwrap();
    assert!(none, "no stale-work change for the hub's first revision");
    assert!(some, "a person's commit is a change, as before");
    // Nothing told to the delivering thread for the first revision: what it hears is the member's registration on its
    // behalf (as before this change) and the person's edit after it, never the hub's "Initial version". The person's
    // edit is awaited, then a brief while more for anything told of the first revision.
    w.told(&writer, &format!("{} (seq 1) → ", r1.as_str()), 1).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let told = w.queued(&writer).await;
    let into_first = format!("→ {} ", r1.as_str());
    assert!(!told.iter().any(|text| text.contains("Initial version") || text.contains(&into_first)), "{told:?}");
    assert!(told.iter().filter(|text| text.contains("Stale work detected")).all(|text| text.contains("was registered")), "{told:?}");
    assert!(told.iter().any(|text| text.contains(&format!("{} (seq 1) → ", r1.as_str()))), "the person's edit is still told: {told:?}");
    w.hub.stop().await;
}

/// A deliverable of `docs` registered with no revision (as agents deliver), its bytes `bytes` at `path`.
async fn registered_bare(w: &mut World, name: &str, path: &str, bytes: Vec<u8>) -> (DeliverableId, DeliverableSource) {
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: path.to_owned() };
    let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": name, "media_type": XLSX, "source": source })).await.unwrap();
    let (id, head) = registered(&made);
    assert_eq!(head, None);
    w.bytes.put_source(&source, bytes);
    (id, source)
}

/// The deliverable's head, once it has one (within `within`).
async fn head_within(w: &World, id: &DeliverableId, within: Duration) -> Option<DeliverableRevisionId> {
    let until = tokio::time::Instant::now() + within;
    loop {
        if let Some(head) = w.deliverable(id).await.head_revision {
            return Some(head);
        }
        if tokio::time::Instant::now() >= until {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Bytes in memory whose source reads wait, per source, until a gate held
/// for it is let go: a slow file is as slow as the test says, never as slow
/// as a timer on a loaded machine happens to be.
struct GatedByteSource {
    inner: Arc<MemoryByteSource>,
    gates: Mutex<HashMap<String, tokio::sync::watch::Receiver<bool>>>,
    reads: AtomicUsize,
}

/// A held source's gate: its reads wait until it is let go (or dropped, so
/// a failed test never leaves a read waiting).
struct ReadGate(tokio::sync::watch::Sender<bool>);

impl ReadGate {
    fn release(self) {
        self.0.send_replace(true);
    }
}

impl GatedByteSource {
    fn install(w: &World) -> Arc<GatedByteSource> {
        let gated = Arc::new(GatedByteSource { inner: w.bytes.clone(), gates: Mutex::new(HashMap::new()), reads: AtomicUsize::new(0) });
        w.hub.tools.deliverables().set_byte_source(gated.clone());
        gated
    }

    /// Holds `source`'s reads until the gate is let go.
    fn hold(&self, source: &DeliverableSource) -> ReadGate {
        let (tx, rx) = tokio::sync::watch::channel(false);
        self.gates.lock().unwrap().insert(source.key(), rx);
        ReadGate(tx)
    }

    /// How many source reads were begun.
    fn reads(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

impl DeliverableByteSource for GatedByteSource {
    fn read_source<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        // Counted as it begins, before any wait.
        self.reads.fetch_add(1, Ordering::SeqCst);
        let gate = self.gates.lock().unwrap().get(&deliverable.source.key()).cloned();
        Box::pin(async move {
            if let Some(mut gate) = gate {
                // Let go, or its gate dropped: either way the read goes on.
                let _ = gate.wait_for(|&open| open).await;
            }
            self.inner.read_source(actor, deliverable).await
        })
    }
    fn read_content<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, content: &'a RevisionContentRef) -> BoxFut<'a, Result<Vec<u8>, ByteSourceError>> {
        self.inner.read_content(actor, deliverable, content)
    }
    fn can_write(&self, deliverable: &Deliverable) -> bool {
        self.inner.can_write(deliverable)
    }
    fn write_back<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, bytes: &'a [u8], expected_sha256: &'a str, expected_external_version: Option<&'a str>, until: tokio::time::Instant) -> BoxFut<'a, Result<WrittenBack, ByteSourceError>> {
        self.inner.write_back(actor, deliverable, bytes, expected_sha256, expected_external_version, until)
    }
    fn undo_write<'a>(&'a self, actor: &'a Actor, deliverable: &'a Deliverable, written: &'a WrittenBack, before: &'a [u8]) -> BoxFut<'a, Result<String, ByteSourceError>> {
        self.inner.undo_write(actor, deliverable, written, before)
    }
    fn needs_undo_bytes(&self) -> bool {
        self.inner.needs_undo_bytes()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_file_holds_a_note_for_the_budget_alone_and_gets_its_first_revision_when_its_bytes_come_in() {
    let mut w = world("dl-p0-slow-first").await;
    let member = w.member.clone();
    let budget = pill_hub::deliverables::INITIAL_BUDGET;
    let gated = GatedByteSource::install(&w);
    let (deck, source) = registered_bare(&mut w, "Big Deck (XLSX)", "/work/big_deck.xlsx", workbook()).await;
    // A large file on a slow link: its bytes come in only once the gate is let go, past one command's budget.
    let gate = gated.hold(&source);
    let note = json!({ "deliverable": deck, "selector": { "kind": "whole" }, "body": "Shorter, please" });

    // The first note waits the budget, no more, and is refused in the record's words (the client says them plainly).
    let reads = gated.reads();
    let began = tokio::time::Instant::now();
    let refused = w.send(&member, "deliverable.note_add", note.clone()).await.unwrap_err();
    let waited = began.elapsed();
    assert!(format!("{refused:?}").contains("no revision yet"), "{refused:?}");
    assert!(waited >= budget - Duration::from_millis(200) && waited < budget + Duration::from_secs(3), "held its lane {waited:?}");
    assert_eq!(gated.reads(), reads + 1);

    // Told again at once: the read under way has had its whole budget, so nothing waits for it, and it is never
    // read twice.
    let began = tokio::time::Instant::now();
    assert!(w.send(&member, "deliverable.note_add", note.clone()).await.is_err());
    assert!(began.elapsed() < budget / 2, "an instant retry: {:?}", began.elapsed());
    assert_eq!(gated.reads(), reads + 1, "one read under way, never a second");

    // The read was never given up: its revision lands when its bytes come in, off the command's lane.
    gate.release();
    let r1 = head_within(&w, &deck, Duration::from_secs(10)).await.expect("its first revision, once its bytes came in");
    let row = w.revision(r1.as_str()).await;
    assert_eq!((row.seq, &row.actor, row.summary.as_str()), (1, &Actor::Hub, pill_hub::deliverables::INITIAL_SUMMARY));
    w.done(&member, "deliverable.note_add", note).await;

    // A pin of a slow file and a quick one: both read at once, so the quick one never gets only what the slow one
    // left of the budget, and is pinned at its first revision.
    let (slow, slow_source) = registered_bare(&mut w, "Slow Book (XLSX)", "/work/slow_book.xlsx", workbook()).await;
    let slow_gate = gated.hold(&slow_source);
    let (quick, _) = registered_bare(&mut w, "Quick Book (XLSX)", "/work/quick_book.xlsx", b"quick".to_vec()).await;
    let docs = w.docs.clone();
    let notice = w.created("notice.post", json!({ "text": "Two books", "project": docs })).await;
    let began = tokio::time::Instant::now();
    w.done(&member, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": slow }, { "deliverable": quick }] })).await;
    assert!(began.elapsed() < budget + Duration::from_secs(3), "one budget for the whole pin: {:?}", began.elapsed());
    let quick_first = w.deliverable(&quick).await.head_revision.expect("the quick one's first revision");
    let pins = w.hub.record.read(move |store| store.deliverables_read(&member, "deliverables.pins", json!({ "notice": notice }))).await.unwrap();
    assert!(pins.to_string().contains(quick_first.as_str()), "pinned at its first revision: {pins}");
    assert!(w.deliverable(&slow).await.head_revision.is_none(), "the slow one has no revision while its bytes are held");
    slow_gate.release();
    assert!(head_within(&w, &slow, Duration::from_secs(8)).await.is_some(), "the slow one's revision lands later");
    w.hub.stop().await;
}

/// A notice posted or an ask raised with a file that has no revision yet
/// pins it at its first, made from its bytes first, as `deliverable.pin`
/// does; none is made for one the record refuses.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notice_and_an_ask_arrive_with_a_file_at_its_first_revision() {
    let mut w = world("dl-atomic-first").await;
    let (writer, docs, sealed) = (w.writer.clone(), w.docs.clone(), w.sealed.clone());
    let agent = Actor::Thread { thread: writer.clone() };
    let ask = |deliverables: Value| {
        json!({
            "title": "Is the pack right?",
            "context": "The board pack is ready for the client. Say whether it may be sent as it is, or what to change first.",
            "parts": [{ "kind": "text", "question": "Anything to change?" }],
            "deliverables": deliverables,
        })
    };
    let (pack, _) = registered_bare(&mut w, "Board Pack (XLSX)", "/work/board_pack.xlsx", workbook()).await;

    // Refused on its face (one twice, a comparison with nothing), or for its place (the file is no other project's): nothing read.
    let reads = w.bytes.reads();
    let nowhere: DeliverableRevisionId = IdGen::new().id(99);
    for refused in [json!([{ "deliverable": pack }, { "deliverable": pack }]), json!([{ "deliverable": pack, "compare_from": nowhere }])] {
        assert!(w.send(&agent, "notice.post", json!({ "text": "The board pack is ready", "project": docs, "deliverables": refused })).await.is_err(), "{refused}");
        assert!(w.send(&agent, "ask.raise", ask(refused.clone())).await.is_err(), "{refused}");
    }
    let member = w.member.clone();
    assert!(w.send(&member, "notice.post", json!({ "text": "For the other client", "thread": sealed, "deliverables": [{ "deliverable": pack }] })).await.is_err());
    assert_eq!((w.bytes.reads(), w.deliverable(&pack).await.revision_count), (reads, 0), "nothing read or committed for a command the record refuses");

    // Placed by its thread alone, as an agent may leave its project out.
    let posted = w.done(&agent, "notice.post", json!({ "text": "The board pack is ready", "thread": writer, "deliverables": [{ "deliverable": pack }] })).await;
    let Output::Created { row } = posted.output else { panic!("{:?}", posted.output) };
    let first = w.deliverable(&pack).await.head_revision.expect("its first revision");
    let on = |w: &World, key: String| {
        let record = w.hub.record.clone();
        async move { record.read(move |store| store.find::<pill_proto::DeliverablePin>(&key)).await.unwrap().expect("its pin").deliverables }
    };
    assert_eq!(on(&w, row.id).await[0].revision, Some(first));

    // Naming neither a project nor a thread: its poster's project, as the record places it.
    let (summary, _) = registered_bare(&mut w, "Summary (XLSX)", "/work/summary.xlsx", workbook()).await;
    let posted = w.done(&agent, "notice.post", json!({ "text": "The summary is ready", "deliverables": [{ "deliverable": summary }] })).await;
    let Output::Created { row } = posted.output else { panic!("{:?}", posted.output) };
    let first = w.deliverable(&summary).await.head_revision.expect("its first revision");
    assert_eq!(on(&w, row.id).await[0].revision, Some(first), "never pinned at no revision");

    // A helper outside projects, with a file of its own, of no project.
    let helper: ThreadId = w.created("thread.create", json!({ "title": "Check the numbers", "parent": { "thread": writer, "as": "helper" } })).await.parse().unwrap();
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: format!("~/.pill/node/threads/{helper}/numbers.xlsx") };
    let helper = Actor::Thread { thread: helper };
    let made = w.done(&helper, "deliverable.register", json!({ "name": "Numbers (XLSX)", "media_type": XLSX, "source": source })).await;
    let (numbers, head) = registered(&made);
    assert_eq!((head, w.deliverable(&numbers).await.project), (None, None), "the premise: no revision yet, of no project");
    w.bytes.put_source(&source, workbook());
    let posted = w.done(&helper, "notice.post", json!({ "text": "The numbers add up", "deliverables": [{ "deliverable": numbers }] })).await;
    let Output::Created { row } = posted.output else { panic!("{:?}", posted.output) };
    let first = w.deliverable(&numbers).await.head_revision.expect("its first revision");
    assert_eq!(on(&w, row.id).await[0].revision, Some(first), "a helper's own file too");

    let (deck, _) = registered_bare(&mut w, "Appendix (XLSX)", "/work/appendix.xlsx", workbook()).await;
    let raised = w.done(&agent, "ask.raise", ask(json!([{ "deliverable": deck }]))).await;
    let Output::Raised { ask } = raised.output else { panic!("{:?}", raised.output) };
    let first = w.deliverable(&deck).await.head_revision.expect("its first revision");
    assert_eq!((ask.pinned_deliverables_count, on(&w, ask.id.to_string()).await[0].revision.clone()), (1, Some(first)));
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_revisions_are_read_as_the_caller_and_never_made_for_a_command_the_record_refuses() {
    let mut w = world("dl-p0-first-as-caller").await;
    let (writer, member, docs, sealed) = (w.writer.clone(), w.member.clone(), w.docs.clone(), w.sealed.clone());
    let agent = Actor::Thread { thread: writer.clone() };
    let (pack, _) = registered_bare(&mut w, "Board Pack (XLSX)", "/work/board_pack.xlsx", workbook()).await;

    // Bytes the agent may not read: its pin of its own delivery gives the file no revision.
    w.bytes.refuse_reads_by(&agent);
    let posted = w.send(&agent, "notice.post", json!({ "text": "The board pack is ready", "project": docs })).await.unwrap();
    let notice = match posted.output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    w.done(&agent, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": pack }] })).await;
    assert_eq!(w.deliverable(&pack).await.revision_count, 0, "read as the agent, refused, nothing committed");

    // Refused on its face as the record would, so nothing is read for it: a note sent to a thread of another
    // project, and a pin comparing from a revision that is not its file's.
    let reads = w.bytes.reads();
    let to_sealed = json!({ "deliverable": pack, "selector": { "kind": "whole" }, "body": "For the other client", "send": true, "thread": sealed });
    assert!(w.send(&member, "deliverable.note_add", to_sealed).await.is_err());
    let nowhere: DeliverableRevisionId = IdGen::new().id(99);
    let mine = w.created("notice.post", json!({ "text": "The member's own", "project": docs })).await;
    assert!(w.send(&member, "deliverable.pin", json!({ "notice": mine, "deliverables": [{ "deliverable": pack, "compare_from": nowhere }] })).await.is_err());
    // A note whose words the record would not keep (a NUL in them).
    assert!(w.send(&member, "deliverable.note_add", json!({ "deliverable": pack, "selector": { "kind": "whole" }, "body": "before\u{0}after" })).await.is_err());
    assert_eq!(w.bytes.reads(), reads, "nothing read for a command the record refuses");
    assert_eq!(w.deliverable(&pack).await.revision_count, 0);

    // The member may read it: their pin gives it its first revision.
    w.done(&member, "deliverable.pin", json!({ "notice": mine, "deliverables": [{ "deliverable": pack }] })).await;
    let r1 = w.deliverable(&pack).await.head_revision.expect("its first revision");
    assert_eq!(w.revision(r1.as_str()).await.actor, Actor::Hub);
    w.hub.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_machine_that_hangs_fills_its_own_read_lane_and_never_holds_up_another_machines_or_the_hubs_first_revisions() {
    let mut w = world("dl-p0-initial-lanes").await;
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let budget = pill_hub::deliverables::INITIAL_BUDGET;

    // A second machine of this test's own, whose files never answer in time.
    let far: NodeId = IdGen::new().id(5);
    w.done(&member, "node.pair", json!({ "id": far, "name": "the far machine", "public_key": pill_hub::keys::digest("a-far-node-key") })).await;
    let mut hung = Vec::new();
    for i in 0..5 {
        let source = DeliverableSource::Node { node: far.clone(), place: None, path: format!("/work/hung-{i}.xlsx") };
        let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": format!("Hung {i} (XLSX)"), "media_type": XLSX, "source": source })).await.unwrap();
        let (id, head) = registered(&made);
        assert_eq!(head, None);
        w.bytes.put_source(&source, workbook());
        w.bytes.slow_source(&source, Duration::from_secs(60));
        hung.push(id);
    }

    // All five pinned at once: four of the far machine's reads begin, the fifth waits its turn; the pin waits one
    // budget and lands as before, with no revision for any of them.
    let reads = w.bytes.reads();
    let notice = w.created("notice.post", json!({ "text": "Five from far away", "project": docs })).await;
    let pins: Vec<Value> = hung.iter().map(|id| json!({ "deliverable": id })).collect();
    let began = tokio::time::Instant::now();
    w.done(&member, "deliverable.pin", json!({ "notice": notice, "deliverables": pins })).await;
    assert!(began.elapsed() < budget + Duration::from_millis(1500), "one budget for the whole pin: {:?}", began.elapsed());
    assert_eq!(w.bytes.reads(), reads + 4, "four of one machine's reads at once, the fifth waiting its turn");
    for id in &hung {
        assert_eq!(w.deliverable(id).await.revision_count, 0);
    }

    // The studio's file and a file the hub keeps are read at once all the same: never behind the far machine.
    let (near, _) = registered_bare(&mut w, "Near Book (XLSX)", "/work/near_book.xlsx", workbook()).await;
    let artifact = DeliverableSource::Artifact { attachment: kept(&w, b"a,b\n1,2\n") };
    let brief = match w.done(&member, "deliverable.register", json!({ "project": docs, "name": "Kept Brief (CSV)", "media_type": "text/csv", "source": artifact })).await.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, head_revision: None, .. } } => deliverable,
        other => panic!("{other:?}"),
    };
    w.bytes.put_source(&artifact, b"a,b\n1,2\n".to_vec());
    let notice = w.created("notice.post", json!({ "text": "Two from here", "project": docs })).await;
    let began = tokio::time::Instant::now();
    w.done(&member, "deliverable.pin", json!({ "notice": notice, "deliverables": [{ "deliverable": near }, { "deliverable": brief }] })).await;
    assert!(began.elapsed() < budget / 2, "never waited behind the far machine: {:?}", began.elapsed());
    let near_first = w.deliverable(&near).await.head_revision.expect("the studio's file's first revision");
    let brief_first = w.deliverable(&brief).await.head_revision.expect("the kept file's first revision");
    let pins = w.hub.record.read(move |store| store.deliverables_read(&member, "deliverables.pins", json!({ "notice": notice }))).await.unwrap();
    for first in [&near_first, &brief_first] {
        assert!(pins.to_string().contains(first.as_str()), "pinned at its first revision: {pins}");
    }
    assert_eq!(w.bytes.reads(), reads + 6, "the far machine's fifth still waits its turn");
    w.hub.stop().await;
}

/// #36396: a person's own reply on a note wakes the thread it was sent to,
/// once per reply; resolving or opening it again says nothing; the
/// thread's own reply wakes nobody; replies sent together (one reopening)
/// are told in one wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_persons_reply_wakes_the_thread_and_toggles_stay_silent() {
    let mut w = world("dl-threaded-replies").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let (plan, _r1) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    let added = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "Round the totals" })).await;
    let note = match added.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [note] })).await;
    let told = w.told(&writer, note.as_str(), 1).await;
    assert!(told[0].contains("deliverable_commit") && told[0].contains(&format!("`deliverable: \"{plan}\"`")), "{}", told[0]);

    // The thread's own reply wakes nobody.
    w.call(&writer, "deliverable_note_update", json!({ "note": note, "reply": "Which totals?" })).await.unwrap();
    // A person's reply: one wake, with the note and the reply.
    w.done(&member, "deliverable.note_update", json!({ "note": note, "reply": "Column D totals" })).await;
    let told = w.told(&writer, "Column D totals", 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("Round the totals") && told[0].contains(note.as_str()) && told[0].contains("deliverable_note_update"), "{}", told[0]);
    assert!(!told[0].contains("[reopened]"), "{}", told[0]);

    // Resolving and opening again: silent.
    let before = w.queued(&writer).await.len();
    w.done(&member, "deliverable.note_update", json!({ "note": note, "status": "resolved" })).await;
    w.done(&member, "deliverable.note_update", json!({ "note": note, "status": "open" })).await;
    w.done(&member, "deliverable.note_update", json!({ "note": note, "status": "resolved" })).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(w.queued(&writer).await.len(), before, "a toggle wakes nobody");
    assert!(!w.queued(&writer).await.iter().any(|t| t.contains("Which totals?")), "the thread's own reply never wakes it");

    // Replies sent together, one reopening the resolved note: one wake.
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "replies": [{ "note": note, "body": "Still off in row 9", "reopen": true }] })).await;
    let told = w.told(&writer, "Still off in row 9", 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("[reopened]") && told[0].contains("1 reply on notes of deliverable"), "{}", told[0]);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(w.queued(&writer).await.len(), before + 1, "the send's replies never wake twice");
    w.hub.stop().await;
}

/// Files and references on a deliverable's comments (waves #38963), through
/// the hub: what the hub kept of each file is filled in by the hub, never
/// taken from the caller; files on a note or a reply are carried into the
/// deliverable's project, so the thread its wake tells reads them; the wake
/// names each file and reference, an attachment-only note with no words
/// after a colon, and says how to read the files after the reference. A
/// thread attaching a file kept only behind a sealed wall is refused as
/// one the hub does not keep.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notes_files_and_references_are_filled_carried_and_told() {
    let mut w = world("dl-note-attachments").await;
    let writer = w.writer.clone();
    let (plan, _) = w.register("Plan.xlsx", XLSX, "/work/plan.xlsx", Some(&writer), workbook()).await;
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let shot = pill_hub::attachments::keep_upload(&stores, b"\x89PNG\r\n\x1a\n not really", Some("shot.png"), Some("image/png"), 1_900_000_000_000).unwrap();
    let docs: pill_proto::ProjectId = w.docs.parse().unwrap();
    assert!(!pill_hub::attachments::carried_into(&stores.uploads, &shot.id, &docs));
    let member = w.member.clone();
    let docs_name = w.docs.clone();
    let forged = json!([{ "id": shot.id, "name": "evil.exe", "mime": "application/x-msdownload", "size": 1 }]);

    // The member's note of a file and a reference alone, sent at once: the
    // hub's record of the file, never the caller's `stored`.
    let note = match w
        .done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "", "send": true, "files": [shot.id], "stored": forged, "refs": [{ "kind": "project", "id": docs_name }] }))
        .await
        .output
    {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note,
        other => panic!("{other:?}"),
    };
    let row = {
        let id = note.clone();
        w.hub.record.read(move |store| store.find::<pill_proto::DeliverableNote>(id.as_str())).await.unwrap().expect("the note")
    };
    assert_eq!((row.body.as_str(), row.stored.len()), ("", 1));
    assert_eq!((row.stored[0].name.as_str(), row.stored[0].size), ("shot.png", shot.size), "the hub's own record of it");
    assert_eq!(row.refs.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["project"]);
    assert!(pill_hub::attachments::carried_into(&stores.uploads, &shot.id, &docs), "carried into the deliverable's project");

    // The wake: the file by name, type, size and id, the reference with what
    // reads it, no colon after the note's place, the reading line kept.
    let told = w.told(&writer, note.as_str(), 1).await;
    let text = &told[0];
    assert!(text.contains("   Attached 1 file: shot.png (image/png, ") && text.contains(shot.id.as_str()), "{text}");
    assert!(text.contains("Attached the project \u{201c}Docs\u{201d}"), "{text}");
    let line = text.lines().find(|l| l.starts_with(&format!("1. {note} at the whole deliverable"))).unwrap_or_else(|| panic!("{text}"));
    assert!(line.ends_with(')') && !line.contains("): "), "no words, no colon: {line}");
    assert!(text.contains(pill_hub::deliverables::ATTACHED_FILES_LINE), "{text}");
    assert!(text.find(pill_hub::deliverables::ATTACHED_FILES_LINE) > text.find("Pinned: "), "after the reference: {text}");

    // The thread told reads the file now that it was carried there.
    let read = w.call(&writer, "attachment_file", json!({ "attachment": shot.id })).await;
    assert!(read.is_ok(), "{read:?}");

    // A reply of a file alone, through the thread's own tool.
    let second = pill_hub::attachments::keep_upload(&stores, b"%PDF-1.4 plan", Some("plan.pdf"), Some("application/pdf"), 1_900_000_000_001).unwrap();
    pill_hub::attachments::carry(&stores.uploads, &second.id, &docs);
    w.call(&writer, "deliverable_note_update", json!({ "note": note, "reply": "", "files": [second.id] })).await.unwrap();
    // One kept only behind the sealed wall is refused to it, in the words of one not kept.
    let sealed_project = {
        let id = w.sealed.clone();
        w.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().unwrap().project.unwrap()
    };
    let behind = pill_hub::attachments::keep_upload(&stores, b"Client A only", Some("a.txt"), Some("text/plain"), 1_900_000_000_002).unwrap();
    pill_hub::attachments::carry(&stores.uploads, &behind.id, &sealed_project);
    let unknown = format!("att_{}", "0".repeat(26));
    let mut said = Vec::new();
    for id in [behind.id.to_string(), unknown] {
        let refused = w.call(&writer, "deliverable_note_update", json!({ "note": note, "reply": "", "files": [id.clone()] })).await.unwrap_err();
        said.push(refused.to_string().replace(&id, "<att>"));
    }
    assert_eq!(said[0], said[1], "{said:?}");
    let after = {
        let id = note.clone();
        w.hub.record.read(move |store| store.find::<pill_proto::DeliverableNote>(id.as_str())).await.unwrap().expect("the note")
    };
    assert_eq!(after.replies.len(), 1);
    assert_eq!(after.replies[0].stored.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["plan.pdf"]);
    w.hub.stop().await;
}

/// The wake's words for what a note carries (`attached_lines`): one line of
/// files, one per reference; a name or a title on one line whatever it
/// held; a file the hub no longer described said by its id.
#[test]
fn attached_lines_tell_files_and_references_on_lines_of_their_own() {
    let id: pill_proto::AttachmentId = IdGen::new().id(5);
    let gone: pill_proto::AttachmentId = IdGen::new().id(6);
    let stored = vec![pill_proto::StoredFile { id: id.clone(), name: "shot\n1.png".into(), mime: "image/png".into(), size: 2 * 1_048_576 }];
    let refs = vec![pill_proto::attach::Resolved { kind: "board_post".into(), id: "bpo_1".into(), title: "Ship\nit".into(), project: Some("prj_01JD0000000000000000000000".parse().unwrap()), project_name: Some("Pill".into()), read_with: vec!["board_read".into()], inline: false, notice: None }];
    let lines = pill_hub::deliverables::attached_lines(&[id.clone(), gone.clone()], &stored, &refs);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!(lines[0], format!("Attached 2 files: shot 1.png (image/png, 2.0 MB, {id}), `{gone}`"));
    assert_eq!(lines[1], "Attached the board post \u{201c}Ship it\u{201d} (bpo_1), in the project \u{201c}Pill\u{201d} (prj_01JD0000000000000000000000): read it with `board_read`");
    assert!(pill_hub::deliverables::attached_lines(&[], &[], &[]).is_empty());
    // A long name is cut to fit (#38963 Review 1 N3), its id kept whole.
    let long = vec![pill_proto::StoredFile { id: id.clone(), name: "n".repeat(5_000), mime: "image/png".into(), size: 1 }];
    let line = &pill_hub::deliverables::attached_lines(std::slice::from_ref(&id), &long, &[])[0];
    assert!(line.chars().count() < pill_hub::deliverables::WAKE_FILE_NAME_MOST + 120 && line.contains(id.as_str()) && line.contains('\u{2026}'), "{line}");
}

/// A person's first note on a file with no revision yet may be a file
/// alone, with no words (#38963 Review 1 P2-2): the hub still commits the
/// file's first revision from its bytes, and the note lands on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_attachment_only_first_note_commits_the_first_revision_and_lands_on_it() {
    let mut w = world("dl-note-attachment-first-revision").await;
    let (writer, member, docs) = (w.writer.clone(), w.member.clone(), w.docs.clone());
    let book = workbook();
    let source = DeliverableSource::Node { node: w.node.clone(), place: None, path: "/work/q2_plan.xlsx".into() };
    w.bytes.put_source(&source, book.clone());
    let made = w.send(&member, "deliverable.register", json!({ "project": docs, "thread": writer, "name": "Q2 Plan (XLSX)", "media_type": XLSX, "source": source })).await.unwrap();
    let (plan, head) = registered(&made);
    assert_eq!(head, None);
    let stores = pill_hub::attachments::Stores::under(&w.hub.config.data);
    let shot = pill_hub::attachments::keep_upload(&stores, b"\x89PNG\r\n\x1a\n not really", Some("shot.png"), Some("image/png"), 1_900_000_000_000).unwrap();
    let noted = w.done(&member, "deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "", "files": [shot.id] })).await;
    let note = match &noted.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Note { note, .. } } => note.clone(),
        other => panic!("{other:?}"),
    };
    let r1 = w.deliverable(&plan).await.head_revision.expect("its first revision");
    let row = w.revision(r1.as_str()).await;
    assert_eq!((row.seq, &row.actor, row.summary.as_str()), (1, &Actor::Hub, pill_hub::deliverables::INITIAL_SUMMARY));
    let kept = {
        let id = note.clone();
        w.hub.record.read(move |store| store.find::<pill_proto::DeliverableNote>(id.as_str())).await.unwrap().expect("the note")
    };
    assert_eq!((kept.revision, kept.body.as_str(), kept.files.clone()), (r1, "", vec![shot.id.clone()]));
    w.hub.stop().await;
}

// ------------------------------------------------------------- pictures

/// A real PNG of noise (it hardly compresses), `width` by `height`.
fn noise_png(width: u32, height: u32) -> Vec<u8> {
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

/// `png` with bytes after its end, which no reader looks at: `size` in all.
fn padded(mut png: Vec<u8>, size: usize) -> Vec<u8> {
    assert!(png.len() <= size);
    png.resize(size, 0);
    png
}

fn jpeg(width: u16, height: u16) -> Vec<u8> {
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
    b.extend_from_slice(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
    b.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&[3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
    b
}

fn gif(width: u16, height: u16) -> Vec<u8> {
    let mut b = b"GIF89a".to_vec();
    b.extend_from_slice(&width.to_le_bytes());
    b.extend_from_slice(&height.to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0x3B]);
    b
}

fn webp(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"RIFF\x16\0\0\0WEBPVP8X\x0A\0\0\0\x10\0\0\0".to_vec();
    b.extend_from_slice(&(width - 1).to_le_bytes()[..3]);
    b.extend_from_slice(&(height - 1).to_le_bytes()[..3]);
    b
}

/// The bytes an answer shows.
fn shown(answer: &Value) -> Vec<u8> {
    pill_hub::pictures::base64_decode(answer["bytes_b64"].as_str().unwrap_or_else(|| panic!("no picture: {answer}"))).unwrap()
}

/// A PNG, JPEG, GIF or WebP deliverable is shown whole when inspected, its
/// type and size read from its bytes and never cut as an answer's words
/// are, to a thread that only reads too; `max_px` makes a PNG smaller, and
/// says so of anything it cannot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspected_picture_is_shown_whole_or_made_smaller() {
    let mut w = world("inspect-pictures").await;
    let (writer, reader) = (w.writer.clone(), w.reader.clone());
    let png = noise_png(400, 300);
    assert!(png.len() * 4 / 3 > 2 * pill_hub::deliverables::ANSWER_BYTES_MOST, "past an answer's size: {} B", png.len());
    let (shot, head) = w.register("shot.png", "image/png", "/work/shot.png", Some(&writer), png.clone()).await;

    for thread in [&writer, &reader] {
        let seen = w.call(thread, "deliverable_inspect", json!({ "deliverable": shot })).await.unwrap();
        assert!(shown(&seen) == png, "whole, byte for byte");
        assert_eq!((&seen["kind"], &seen["media_type"], &seen["width"], &seen["height"]), (&json!("image"), &json!("image/png"), &json!(400), &json!(300)));
        assert_eq!((&seen["byte_size"], &seen["sha256"], &seen["head_revision"]), (&json!(png.len()), &json!(pill_proto::sha256_hex(&png)), &json!(head)));
        // Only one that may save is told to.
        assert_eq!(seen["hint"].as_str().is_some_and(|hint| hint.contains("deliverable_save")), thread == &writer);
        assert_eq!(seen.to_string().contains("deliverable_save"), thread == &writer);
        for field in ["truncated", "scaled", "shown_byte_size", "image_omitted", "warning"] {
            assert!(seen.get(field).is_none(), "`{field}`: {}", seen[field]);
        }
    }

    // Made smaller: its own size and hash still the deliverable's.
    let small = w.call(&reader, "deliverable_inspect", json!({ "deliverable": shot, "max_px": 100 })).await.unwrap();
    let bytes = shown(&small);
    assert_eq!(pill_files::sniff::image_dims(&bytes, "image/png"), Some((100, 75)));
    assert_eq!((&small["width"], &small["height"], &small["original_width"], &small["original_height"]), (&json!(100), &json!(75), &json!(400), &json!(300)));
    assert_eq!((&small["scaled"], &small["shown_byte_size"]), (&json!(true), &json!(bytes.len())));
    assert_eq!((&small["byte_size"], &small["sha256"]), (&json!(png.len()), &json!(pill_proto::sha256_hex(&png))));
    assert!(small.get("warning").is_none() && small.get("truncated").is_none(), "{}", small["warning"]);
    // Asked below the least, held to it; no smaller than asked already, as it is.
    let least = w.call(&writer, "deliverable_inspect", json!({ "deliverable": shot, "max_px": 1 })).await.unwrap();
    assert_eq!((&least["width"], &least["height"]), (&json!(16), &json!(12)));
    let same = w.call(&writer, "deliverable_inspect", json!({ "deliverable": shot, "max_px": 9000 })).await.unwrap();
    assert!(shown(&same) == png && same.get("scaled").is_none() && same.get("warning").is_none());

    // The other rasters: shown as they are, `max_px` said to be a PNG's.
    for (name, media, bytes, dims) in [("a.jpg", "image/jpeg", jpeg(640, 480), (640, 480)), ("a.gif", "image/gif", gif(320, 200), (320, 200)), ("a.webp", "image/webp", webp(500, 700), (500, 700))] {
        let (id, _) = w.register(name, media, &format!("/work/{name}"), None, bytes.clone()).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
        assert_eq!((&seen["kind"], &seen["media_type"], &seen["width"], &seen["height"]), (&json!("image"), &json!(media), &json!(dims.0), &json!(dims.1)), "{seen}");
        assert!(shown(&seen) == bytes && seen.get("warning").is_none(), "{seen}");
        let asked = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 64 })).await.unwrap();
        assert!(shown(&asked) == bytes && asked.get("scaled").is_none(), "{asked}");
        assert!(asked["warning"].as_str().unwrap().contains("`max_px` scales PNG images only"), "{asked}");
    }
    // Not pictures at all: the same said, the rest as ever.
    for (name, media, bytes, kind) in [("p.xlsx", XLSX, workbook(), "xlsx"), ("n.md", "text/markdown", b"# Notes\n".to_vec(), "text"), ("b.bin", "application/octet-stream", vec![0xC3, 0x28, 0, 1], "binary")] {
        let (id, _) = w.register(name, media, &format!("/work/{name}"), None, bytes).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 64 })).await.unwrap();
        assert_eq!(seen["kind"], kind, "{seen}");
        assert!(seen.get("bytes_b64").is_none() && seen["warning"].as_str().unwrap().contains("`max_px` scales PNG images only"), "{seen}");
        let plain = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
        assert!(!plain.to_string().contains("max_px"), "{plain}");
    }
    w.hub.stop().await;
}

/// A UTF-16 file with a byte order mark is read and compared as the text it
/// is, its encoding said; its size and hash stay the file's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn utf16_text_is_inspected_and_diffed_as_text() {
    let mut w = world("inspect-utf16").await;
    let writer = w.writer.clone();
    for (unit, encoding) in [(u16::to_le_bytes as fn(u16) -> [u8; 2], "utf-16le"), (u16::to_be_bytes, "utf-16be")] {
        let marked = |text: &str| -> Vec<u8> { std::iter::once(0xFEFF).chain(text.encode_utf16()).flat_map(unit).collect() };
        let (v1, v2) = (marked("started\r\né 🎬\r\n"), marked("started\r\ndone\r\n"));
        let (log, r1) = w.register("out.log", "text/plain", &format!("/work/{encoding}.log"), Some(&writer), v1.clone()).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": log })).await.unwrap();
        assert_eq!((&seen["kind"], &seen["encoding"]), (&json!("text"), &json!(encoding)), "{seen}");
        assert_eq!(seen["summary"], json!({ "line_count": 2, "lines": [{ "line": 1, "text": "started" }, { "line": 2, "text": "é 🎬" }], "truncated": false }));
        assert_eq!((&seen["byte_size"], &seen["sha256"]), (&json!(v1.len()), &json!(pill_proto::sha256_hex(&v1))));
        // Sent back as `text` it would be saved as UTF-8: said, with the ways to keep it.
        let warning = seen["warning"].as_str().unwrap_or_default();
        assert!([encoding, "`text` as utf-8", "`file_path`", "`bytes_base64`"].iter().all(|said| warning.contains(said)), "{seen}");
        // With it, that this thread cannot write the file.
        assert!(seen["write_note"].as_str().is_some_and(|note| warning.contains(note)), "{seen}");

        let r2 = w.commit_as_member(&log, &v2, &format!("{encoding}-v2"), Some(&r1), None).await;
        let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": log, "from_revision": r1, "to_revision": r2 })).await.unwrap();
        assert_eq!((&diff["kind"], &diff["lines"]["removed"], &diff["lines"]["added"]), (&json!("text"), &json!([{ "line": 2, "text": "é 🎬" }]), &json!([{ "line": 2, "text": "done" }])), "{diff}");

        // Two that differ in a stray last byte alone read the same, and are not.
        let [v3, v4] = (*b"ab").map(|stray| [&v2[..], &[stray]].concat());
        let r3 = w.commit_as_member(&log, &v3, &format!("{encoding}-v3"), Some(&r2), None).await;
        let r4 = w.commit_as_member(&log, &v4, &format!("{encoding}-v4"), Some(&r3), None).await;
        let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": log, "from_revision": r3, "to_revision": r4 })).await.unwrap();
        assert_eq!((&diff["summary"], &diff["from_size"], &diff["to_size"]), (&json!("No line changes; the bytes differ"), &json!(v3.len()), &json!(v4.len())), "{diff}");

        // Saved again as UTF-8, as a commit of its `text` does.
        let r5 = w.commit_as_member(&log, b"started\r\ndone\r\n", &format!("{encoding}-v5"), Some(&r4), None).await;
        let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": log, "from_revision": r2, "to_revision": r5 })).await.unwrap();
        assert_eq!((&diff["summary"], &diff["from_encoding"], &diff["to_encoding"]), (&json!(format!("No line changes; encoding changed from {encoding} to utf-8")), &json!(encoding), &json!("utf-8")), "{diff}");
    }
    // UTF-8 says no encoding and warns of none, as ever: only that this
    // thread cannot write the file.
    let (notes, n1) = w.register("n.md", "text/markdown", "/work/n.md", Some(&writer), b"# Notes\n".to_vec()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": notes })).await.unwrap();
    assert!(seen["kind"] == "text" && seen.get("encoding").is_none() && seen["warning"].is_string() && seen["warning"] == seen["write_note"], "{seen}");
    // Its ends of lines alone changed: said of UTF-8 too.
    let n2 = w.commit_as_member(&notes, b"# Notes\r\n", "notes-v2", Some(&n1), None).await;
    let diff = w.call(&writer, "deliverable_diff", json!({ "deliverable": notes, "from_revision": n1, "to_revision": n2 })).await.unwrap();
    assert_eq!((&diff["summary"], &diff["from_size"], &diff["to_size"]), (&json!("No line changes; the bytes differ"), &json!(8), &json!(9)), "{diff}");
    w.hub.stop().await;
}

/// What a deliverable is shown as is told by its bytes, never by the type
/// it was registered with: an SVG or any bytes labelled a PNG are no
/// picture, and a PNG labelled anything else is one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspected_picture_is_told_by_its_bytes_never_its_label() {
    let mut w = world("inspect-spoofed").await;
    let writer = w.writer.clone();
    for (name, bytes, kind) in [("x.png", b"<svg xmlns=\"http://www.w3.org/2000/svg\" onload=\"alert(1)\"/>".to_vec(), "text"), ("y.png", vec![0xDE, 0xAD, 0xBE, 0xEF, 0xFF], "binary")] {
        let (id, _) = w.register(name, "image/png", &format!("/work/{name}"), None, bytes).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
        assert_eq!(seen["kind"], kind, "{seen}");
        assert!(seen.get("bytes_b64").is_none() && seen.get("width").is_none(), "{seen}");
    }
    let png = noise_png(20, 10);
    for (n, label) in ["application/octet-stream", "image/jpeg", "image/svg+xml"].into_iter().enumerate() {
        let (id, _) = w.register("z", label, &format!("/work/z{n}"), None, png.clone()).await;
        let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
        assert_eq!((&seen["kind"], &seen["media_type"], &seen["width"]), (&json!("image"), &json!("image/png"), &json!(20)), "{label}: {seen}");
        assert!(shown(&seen) == png, "{label}");
    }
    w.hub.stop().await;
}

/// A picture too large for a result's frame is told of without its bytes,
/// with the ways to it: `max_px` for a PNG that scales, `deliverable_save`
/// for any, to a thread that may save. One of the most bytes shown is shown.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspected_picture_too_large_to_send_says_how_to_see_it() {
    use pill_hub::deliverables::INLINE_IMAGE_BYTES_MOST;
    let mut w = world("inspect-oversized").await;
    let (writer, reader) = (w.writer.clone(), w.reader.clone());
    let largest = padded(noise_png(400, 300), INLINE_IMAGE_BYTES_MOST);
    let (id, _) = w.register("largest.png", "image/png", "/work/largest.png", None, largest.clone()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert!(shown(&seen) == largest && seen.get("image_omitted").is_none());
    assert!(serde_json::to_string(&seen.to_string()).unwrap().len() < pill_hub::tools::MAX_TOOL_RESULT_FRAME_BYTES, "within the frame, its bytes in the text");

    let over = padded(noise_png(400, 300), INLINE_IMAGE_BYTES_MOST + 1);
    let (id, head) = w.register("over.png", "image/png", "/work/over.png", None, over.clone()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert!(seen.get("bytes_b64").is_none() && seen.get("truncated").is_none() && seen.get("hint").is_none(), "{seen}");
    assert_eq!((&seen["image_omitted"], &seen["kind"], &seen["media_type"], &seen["width"], &seen["height"]), (&json!(true), &json!("image"), &json!("image/png"), &json!(400), &json!(300)), "{seen}");
    assert_eq!((&seen["byte_size"], &seen["sha256"], &seen["head_revision"]), (&json!(over.len()), &json!(pill_proto::sha256_hex(&over)), &json!(head)), "{seen}");
    let warning = seen["warning"].as_str().unwrap();
    assert!(warning.contains("max_px") && warning.contains("deliverable_save"), "{warning}");
    // One that only reads is told of `max_px` alone.
    let read = w.call(&reader, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert!(read["warning"].as_str().unwrap().contains("max_px") && !read.to_string().contains("deliverable_save"), "{read}");
    // As it says: seen with `max_px`.
    let small = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 200 })).await.unwrap();
    assert_eq!(pill_files::sniff::image_dims(&shown(&small), "image/png"), Some((200, 150)));
    assert!(small.get("image_omitted").is_none() && small.get("warning").is_none(), "{}", small["warning"]);

    // A PNG that does not decode: `max_px` is not said again.
    let broken = padded(noise_png(400, 300)[..64].to_vec(), INLINE_IMAGE_BYTES_MOST + 1);
    let (id, _) = w.register("broken.png", "image/png", "/work/broken.png", None, broken).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 200 })).await.unwrap();
    assert_eq!(seen["image_omitted"], true, "{seen}");
    let warning = seen["warning"].as_str().unwrap();
    assert!(warning.contains("could not be scaled") && !warning.contains("ask a smaller one") && warning.contains("deliverable_save"), "{warning}");

    // A JPEG: saved, never `max_px`.
    let (id, _) = w.register("over.jpg", "image/jpeg", "/work/over.jpg", None, padded(jpeg(640, 480), INLINE_IMAGE_BYTES_MOST + 1)).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert_eq!((&seen["image_omitted"], &seen["media_type"], &seen["width"]), (&json!(true), &json!("image/jpeg"), &json!(640)), "{seen}");
    let warning = seen["warning"].as_str().unwrap();
    assert!(!warning.contains("max_px") && warning.contains("deliverable_save"), "{warning}");
    // One that only reads has no way to it, so is told of none.
    let read = w.call(&reader, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert!(read["warning"].as_str().unwrap().ends_with("shown here") && !read.to_string().contains("deliverable_save"), "{read}");

    // A PNG of more pixels than are made smaller: `max_px` is never said.
    let mut wide = noise_png(400, 300);
    wide[16..20].copy_from_slice(&6000_u32.to_be_bytes());
    wide[20..24].copy_from_slice(&6000_u32.to_be_bytes());
    let (id, _) = w.register("wide.png", "image/png", "/work/wide.png", None, padded(wide, INLINE_IMAGE_BYTES_MOST + 1)).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id })).await.unwrap();
    assert_eq!((&seen["image_omitted"], &seen["width"], &seen["height"]), (&json!(true), &json!(6000), &json!(6000)), "{seen}");
    let warning = seen["warning"].as_str().unwrap();
    assert!(!warning.contains("max_px") && warning.contains("deliverable_save"), "{warning}");
    w.hub.stop().await;
}

/// A PNG made smaller and still too large to send is told of as one not
/// shown: its own size, never one it was made into.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspected_picture_still_too_large_made_smaller_says_its_own_size() {
    let mut w = world("inspect-still-oversized").await;
    let writer = w.writer.clone();
    let png = noise_png(2100, 1200);
    let (id, _) = w.register("noise.png", "image/png", "/work/noise.png", None, png.clone()).await;
    let seen = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 2048 })).await.unwrap();
    assert_eq!((&seen["image_omitted"], &seen["width"], &seen["height"], &seen["byte_size"]), (&json!(true), &json!(2100), &json!(1200), &json!(png.len())), "{seen}");
    for field in ["bytes_b64", "scaled", "shown_byte_size", "original_width", "original_height", "hint", "truncated"] {
        assert!(seen.get(field).is_none(), "`{field}`: {}", seen[field]);
    }
    let warning = seen["warning"].as_str().unwrap();
    assert!(warning.contains("even made smaller to `max_px`") && warning.contains("ask a smaller one") && warning.contains("deliverable_save"), "{warning}");
    // As it says: a smaller one is shown.
    let small = w.call(&writer, "deliverable_inspect", json!({ "deliverable": id, "max_px": 210 })).await.unwrap();
    assert_eq!(pill_files::sniff::image_dims(&shown(&small), "image/png"), Some((210, 120)));
    assert!(small["scaled"] == true && small.get("warning").is_none(), "{}", small["warning"]);
    w.hub.stop().await;
}

/// A picture cut short before its size (still being written, say) is never
/// sent on as one: said, with no way offered that would do no better.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_inspected_picture_cut_short_is_not_shown() {
    let mut w = world("inspect-cut-short").await;
    let writer = w.writer.clone();
    for (name, media, bytes) in [("cut.png", "image/png", noise_png(40, 30)[..20].to_vec()), ("cut.jpg", "image/jpeg", jpeg(640, 480)[..22].to_vec())] {
        let (id, _) = w.register(name, media, &format!("/work/{name}"), None, bytes.clone()).await;
        for args in [json!({ "deliverable": id }), json!({ "deliverable": id, "max_px": 64 })] {
            let seen = w.call(&writer, "deliverable_inspect", args).await.unwrap();
            assert_eq!((&seen["image_omitted"], &seen["kind"], &seen["media_type"], &seen["byte_size"]), (&json!(true), &json!("image"), &json!(media), &json!(bytes.len())), "{seen}");
            for field in ["bytes_b64", "width", "height", "hint", "scaled"] {
                assert!(seen.get(field).is_none(), "`{field}`: {seen}");
            }
            let warning = seen["warning"].as_str().unwrap();
            assert!(warning.contains("cannot be read from its bytes") && !warning.contains("deliverable_save"), "{warning}");
        }
    }
    w.hub.stop().await;
}

// ------------------------------------------------- autosave squash cleanup

/// The member's uploads, kept as the hub keeps them (`attachments::keep_upload`).
fn uploads_of(w: &World) -> pill_hub::attachments::Stores {
    pill_hub::attachments::Stores::under(&w.hub.config.data)
}

fn kept(w: &World, bytes: &[u8]) -> pill_proto::AttachmentId {
    pill_hub::attachments::keep_upload(&uploads_of(w), bytes, Some("plan.md"), Some("text/markdown"), 1_900_000_000_000).unwrap().id
}

fn recalled(w: &World, attachment: &pill_proto::AttachmentId) -> Option<pill_proto::AttachmentMeta> {
    pill_hub::attachments::recall(&uploads_of(w).uploads, attachment)
}

/// A world reading and keeping a deliverable's bytes through the hub's own
/// byte source, so a squashed autosave's upload is let go of for real.
async fn hub_bytes_world(name: &str) -> World {
    let w = world(name).await;
    w.hub.tools.deliverables().set_byte_source(Arc::new(pill_hub::deliverables::HubByteSource::new(Arc::downgrade(&w.hub.way))));
    w
}

impl World {
    /// A kept-file deliverable of `docs` told to the writer, its first
    /// revision committed by the member on `bytes` (`att_1`).
    async fn register_kept(&mut self, name: &str, bytes: &[u8]) -> (DeliverableId, DeliverableRevisionId, pill_proto::AttachmentId) {
        let attachment = kept(self, bytes);
        let (member, docs, writer) = (self.member.clone(), self.docs.clone(), self.writer.clone());
        let args = json!({ "project": docs, "thread": writer, "name": name, "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": attachment } });
        let id = match self.done(&member, "deliverable.register", args).await.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Registered { deliverable, .. } } => deliverable,
            other => panic!("{other:?}"),
        };
        let (_, first) = self.commit_kept(&id, &attachment, bytes, None, "Uploaded", false).await;
        (id, first, attachment)
    }

    async fn commit_kept(&mut self, id: &DeliverableId, attachment: &pill_proto::AttachmentId, bytes: &[u8], head: Option<&DeliverableRevisionId>, summary: &str, hold: bool) -> (Applied, DeliverableRevisionId) {
        let mut args = json!({ "deliverable": id, "content_ref": { "kind": "attachment", "attachment": attachment }, "sha256": pill_proto::sha256_hex(bytes), "byte_size": bytes.len(), "summary": summary });
        if let Some(head) = head {
            args["expect_head"] = json!(head);
        }
        if hold {
            args["hold_wake"] = json!(true);
        }
        let member = self.member.clone();
        let applied = self.done(&member, "deliverable.commit_revision", args).await;
        let revision = match &applied.output {
            Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.clone(),
            other => panic!("{other:?}"),
        };
        (applied, revision)
    }

    /// Pill's autosave: the bytes uploaded, then committed held over `head`.
    async fn autosave(&mut self, id: &DeliverableId, bytes: &[u8], head: &DeliverableRevisionId) -> (pill_proto::AttachmentId, Applied, DeliverableRevisionId) {
        let attachment = kept(self, bytes);
        let (applied, revision) = self.commit_kept(id, &attachment, bytes, Some(head), "Edited in Pill", true).await;
        (attachment, applied, revision)
    }

    /// Waits (within ten seconds) for `attachment` to be let go of.
    async fn forgotten(&self, attachment: &pill_proto::AttachmentId) {
        for _ in 0..200 {
            if recalled(self, attachment).is_none() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("{attachment} is still kept");
    }
}

fn squashed_of(applied: &Applied) -> (Option<String>, Option<String>) {
    let event = applied.events.iter().find(|event| event.kind == pill_proto::EventKind::DeliverableRevisionCommitted).expect("a commit");
    (event.detail["squashed"].as_str().map(str::to_owned), event.detail["squashed_attachment"].as_str().map(str::to_owned))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn squashed_autosaves_let_go_of_their_uploads_and_one_send_tells_the_whole_run() {
    let mut w = hub_bytes_world("squash-cleanup").await;
    let writer = w.writer.clone();
    let member = w.member.clone();
    let (plan, r1, att1) = w.register_kept("Plan.md", b"# Plan\n").await;
    w.told(&writer, r1.as_str(), 1).await;
    let (att2, saved, r2) = w.autosave(&plan, b"# Plan\nB\n", &r1).await;
    assert_eq!(squashed_of(&saved), (None, None), "over the first revision: a slot of its own");
    let path2 = recalled(&w, &att2).expect("kept").path;
    let (att3, saved, r3) = w.autosave(&plan, b"# Plan\nC\n", &r2).await;
    assert_eq!(squashed_of(&saved), (Some(r2.to_string()), Some(att2.to_string())));
    let path3 = recalled(&w, &att3).expect("kept").path;
    let (att4, saved, r4) = w.autosave(&plan, b"# Plan\nD\n", &r3).await;
    assert_eq!(squashed_of(&saved), (Some(r3.to_string()), Some(att3.to_string())));
    w.forgotten(&att2).await;
    w.forgotten(&att3).await;
    assert!(!std::path::Path::new(&path2).exists() && !std::path::Path::new(&path3).exists(), "their bytes are gone from disk");
    let latest = recalled(&w, &att4).expect("the head's upload stays");
    assert_eq!(std::fs::read(&latest.path).unwrap(), b"# Plan\nD\n");
    assert!(recalled(&w, &att1).is_some(), "the baseline's stays");
    let row = w.revision(r4.as_str()).await;
    assert_eq!((row.seq, row.parents.clone()), (2, vec![r1.clone()]));

    // One send: r1 → the latest, in one wake.
    w.done(&member, "deliverable.note_send_batch", json!({ "deliverable": plan, "notes": [], "edits_from": r1 })).await;
    let told = w.told(&writer, &format!("{r1} (seq 1) → {r4} (seq 2)"), 1).await;
    assert_eq!(told.len(), 1, "{told:?}");
    w.hub.stop().await;
}

/// Undo back to the baseline: the squashed upload holds the baseline's very
/// bytes (one content, two ids). Letting it go never lets go of the
/// baseline's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_squashed_upload_sharing_the_baselines_bytes_leaves_them_kept() {
    let mut w = hub_bytes_world("squash-undo").await;
    let baseline = b"# Plan\nA\n";
    let (plan, r1, att1) = w.register_kept("Plan.md", baseline).await;
    let (att2, _, r2) = w.autosave(&plan, b"# Plan\nB\n", &r1).await;
    let (att3, _, r3) = w.autosave(&plan, baseline, &r2).await;
    assert_eq!(recalled(&w, &att3).unwrap().sha256, recalled(&w, &att1).unwrap().sha256, "the same bytes");
    let (att4, saved, _) = w.autosave(&plan, b"# Plan\nC\n", &r3).await;
    assert_eq!(squashed_of(&saved).1, Some(att3.to_string()));
    w.forgotten(&att2).await;
    w.forgotten(&att3).await;
    let first = recalled(&w, &att1).expect("the baseline is kept");
    assert_eq!(std::fs::read(&first.path).unwrap(), baseline, "its bytes too");
    assert!(recalled(&w, &att4).is_some());
    w.hub.stop().await;
}

/// A squashed save's upload another deliverable keeps (as its file, or as a
/// revision's), or one sent already, is never let go of. Checked for certain:
/// the three squashes are handed to one cleanup with a sentinel upload after
/// them that nothing keeps, and that cleanup looks at each in turn, so once
/// the sentinel is gone, the three were looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_squashed_upload_kept_elsewhere_or_sent_stays() {
    let mut w = hub_bytes_world("squash-kept").await;
    let member = w.member.clone();
    let docs = w.docs.clone();
    let (plan, r1, _) = w.register_kept("Plan.md", b"# Plan\n").await;
    // att2: another deliverable's own file.
    let (att2, _, r2) = w.autosave(&plan, b"# Plan\nB\n", &r1).await;
    w.done(&member, "deliverable.register", json!({ "project": docs, "name": "Copy.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": att2 } })).await;
    let (att3, over_att2, r3) = w.autosave(&plan, b"# Plan\nC\n", &r2).await;
    assert_eq!(squashed_of(&over_att2).1, Some(att2.to_string()));
    // att3: another deliverable's revision.
    let (other, o1, _) = w.register_kept("Other.md", b"# Other\n").await;
    w.commit_kept(&other, &att3, b"# Plan\nC\n", Some(&o1), "Uploaded revised file", false).await;
    let (att4, over_att3, r4) = w.autosave(&plan, b"# Plan\nD\n", &r3).await;
    assert_eq!(squashed_of(&over_att3).1, Some(att3.to_string()));
    // att4: sent already.
    pill_hub::attachments::sent(&uploads_of(&w).uploads, &att4);
    let (_, over_att4, _) = w.autosave(&plan, b"# Plan\nE\n", &r4).await;
    assert_eq!(squashed_of(&over_att4).1, Some(att4.to_string()));

    // One cleanup: the three squashes, then a sentinel nothing keeps.
    let commits = |applied: &Applied| applied.events.iter().filter(|event| event.kind == pill_proto::EventKind::DeliverableRevisionCommitted).cloned().collect::<Vec<_>>();
    let mut batch: Vec<pill_proto::Event> = [&over_att2, &over_att3, &over_att4].into_iter().flat_map(commits).collect();
    let sentinel = kept(&w, b"# Sentinel\n");
    let mut last = batch.last().expect("a squash").clone();
    last.detail["squashed_attachment"] = json!(sentinel);
    batch.push(last);
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &batch);
    w.forgotten(&sentinel).await;
    for (attachment, why) in [(&att2, "another deliverable's file"), (&att3, "another deliverable's revision"), (&att4, "sent")] {
        assert!(recalled(&w, attachment).is_some(), "{why}: kept");
    }
    w.hub.stop().await;
}

/// One cleanup of `attachments`, each as a squash that let it go (`like`: a
/// squash's own event). It looks at each in turn.
fn clean_up(w: &World, like: &Applied, attachments: &[&pill_proto::AttachmentId]) {
    let squash = like.events.iter().find(|event| event.kind == pill_proto::EventKind::DeliverableRevisionCommitted).expect("a squash");
    let batch: Vec<pill_proto::Event> = attachments
        .iter()
        .map(|attachment| {
            let mut event = squash.clone();
            event.detail["squashed_attachment"] = json!(attachment);
            event
        })
        .collect();
    pill_hub::deliverables::wake_on_events(&w.hub.record, w.hub.tools.deliverables(), &batch);
}

/// Cleans `attachment` up, and waits until it was looked at: a sentinel
/// nothing keeps goes after it, in the same cleanup.
async fn cleaned_up(w: &World, like: &Applied, attachment: &pill_proto::AttachmentId) {
    let sentinel = kept(w, b"# Sentinel\n");
    clean_up(w, like, &[attachment, &sentinel]);
    w.forgotten(&sentinel).await;
}

/// A squash's event, for [`clean_up`].
async fn a_squash(w: &mut World) -> Applied {
    let (plan, r1, _) = w.register_kept("Plan.md", b"# Plan\n").await;
    let (_, _, r2) = w.autosave(&plan, b"# Plan\nB\n", &r1).await;
    w.autosave(&plan, b"# Plan\nC\n", &r2).await.1
}

fn outward_draft(attachment: &pill_proto::AttachmentId) -> Value {
    json!({ "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "The plan", "body": "Hi Alex, the plan is attached.", "attachments": [{ "name": "plan.md", "attachment": attachment }] })
}

fn draft_ask(w: &World, attachment: &pill_proto::AttachmentId) -> Value {
    json!({
        "thread": w.writer, "title": "Approve before it goes out", "blocking": false, "parts": [outward_draft(attachment)],
        "context": "The plan is ready to go to the supplier; approving sends exactly the version shown here, declining sends nothing at all.",
    })
}

fn raised(applied: &Applied) -> pill_proto::AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{other:?}"),
    }
}

/// A cleanup that comes while a command naming the file is on its way to the
/// record (the writer held here, so the record does not say so yet) waits
/// for it, then finds the file in use: a registration outside projects and
/// in one, a revision committed directly, and an outward draft.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_never_races_a_command_naming_the_file() {
    cleanups_against_commands("squash-race", false).await;
}

/// The same with a write of the hub's own queued first: the writer's queue
/// is not empty before the command is even sent, so only the command itself
/// queued says its file is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cleanup_never_races_a_command_queued_behind_the_hubs_own_write() {
    cleanups_against_commands("squash-race-behind", true).await;
}

async fn cleanups_against_commands(world: &str, behind_another: bool) {
    let mut w = hub_bytes_world(world).await;
    let squash = a_squash(&mut w).await;
    let (other, o1, _) = w.register_kept("Other.md", b"# Other\n").await;
    let docs = w.docs.clone();
    for (n, what) in ["registered outside projects", "registered in a project", "committed", "drafted"].into_iter().enumerate() {
        let bytes = format!("# Shared {n}\n").into_bytes();
        let file = kept(&w, &bytes);
        let source = json!({ "kind": "artifact", "attachment": file });
        let (name, args) = match n {
            0 => ("deliverable.register", json!({ "name": "Mine.md", "media_type": "text/markdown", "source": source })),
            1 => ("deliverable.register", json!({ "project": docs, "name": "Copy.md", "media_type": "text/markdown", "source": source })),
            2 => {
                let content = json!({ "kind": "attachment", "attachment": file });
                ("deliverable.commit_revision", json!({ "deliverable": other, "content_ref": content, "sha256": pill_proto::sha256_hex(&bytes), "byte_size": bytes.len(), "summary": "Uploaded revised file", "expect_head": o1 }))
            }
            _ => ("ask.raise", draft_ask(&w, &file)),
        };

        // The writer held: the command reaches its queue and waits there.
        let (go, held) = std::sync::mpsc::channel::<()>();
        let (holding, held_now) = tokio::sync::oneshot::channel();
        let record = w.hub.record.clone();
        let writer = tokio::spawn(async move {
            record
                .maintain(move |_| {
                    let _ = holding.send(());
                    let _ = held.recv_timeout(Duration::from_secs(30));
                    Ok(())
                })
                .await
        });
        held_now.await.unwrap();
        if behind_another {
            let observed = pill_proto::command::JobObserved {
                job: pill_proto::JobId::parse("job_01JD0000000000000000000001").unwrap(),
                thread: ThreadId::parse("thr_01JD0000000000000000000001").unwrap(),
                turn: None,
            };
            w.hub.record.hub_detached(format!("unrelated-{n}"), pill_proto::Command::HubJobObserved(observed), "a read could not be noted");
            assert!(w.hub.record.write_queue_depth() > 0, "{what}: another write waits already");
        }
        // Waited for by its id: the hub may queue writes of its own.
        let id = format!("race-{n}");
        let queued = w.hub.record.wait_queued_for_tests(id.clone());
        let (way, member) = (w.hub.way.clone(), w.member.clone());
        let sent = tokio::spawn(async move { Box::pin(way.send(member, Some(id), name, args, Vec::new())).await });
        tokio::time::timeout(Duration::from_secs(10), queued).await.expect("the command waits for the writer").expect("the record stayed alive");

        clean_up(&w, &squash, &[&file]);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(recalled(&w, &file).is_some(), "{what}: let go of while the command was on its way");
        go.send(()).unwrap();
        writer.await.unwrap().unwrap();
        sent.await.unwrap().unwrap_or_else(|why| panic!("{what}: {why:?}"));
        cleaned_up(&w, &squash, &file).await;
        let meta = recalled(&w, &file).unwrap_or_else(|| panic!("{what}: kept"));
        assert_eq!(std::fs::read(&meta.path).unwrap(), bytes, "{what}: its bytes too");
    }
    w.hub.stop().await;
}

/// An outward draft's file is sent as its ask is taken, so it stays once
/// answered; one of an ask raised before that was noted stays while the
/// ask is open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_squashed_upload_an_outward_draft_attaches_stays() {
    let mut w = hub_bytes_world("squash-draft").await;
    let squash = a_squash(&mut w).await;
    let member = w.member.clone();
    let uploads = uploads_of(&w).uploads;

    let file = kept(&w, b"# Drafted\n");
    assert!(pill_hub::attachments::unsent_upload(&uploads, &file));
    let args = draft_ask(&w, &file);
    let ask = raised(&w.done(&member, "ask.raise", args).await);
    assert!(!pill_hub::attachments::unsent_upload(&uploads, &file), "sent, as its ask was raised");
    w.done(&member, "ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" })).await;
    cleaned_up(&w, &squash, &file).await;
    assert!(recalled(&w, &file).is_some(), "approved, not sent yet: kept");

    // Straight to the record, as one raised before the hub marked them.
    let older = kept(&w, b"# Drafted before\n");
    let command = pill_proto::Command::AskRaise(serde_json::from_value(draft_ask(&w, &older)).unwrap());
    let ask = raised(&w.hub.record.apply(pill_proto::Envelope::new("older-ask", member.clone(), command)).await.unwrap());
    assert!(pill_hub::attachments::unsent_upload(&uploads, &older));
    cleaned_up(&w, &squash, &older).await;
    assert!(recalled(&w, &older).is_some(), "the ask is open: kept");
    w.done(&member, "ask.withdraw", json!({ "ask": ask })).await;
    clean_up(&w, &squash, &[&older]);
    w.forgotten(&older).await;
    w.hub.stop().await;
}

/// A file a squash let go of is refused by whatever names it after, and the
/// autosave that named it first, told again, is answered as it was.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_squashed_file_is_refused_after_and_its_own_save_told_again_is_not() {
    let mut w = hub_bytes_world("squash-named-after").await;
    let member = w.member.clone();
    let (docs, writer) = (w.docs.clone(), w.writer.clone());
    let (plan, r1, base) = w.register_kept("Plan.md", b"# Plan\n").await;
    let gone = kept(&w, b"# Plan\nB\n");
    let content = json!({ "kind": "attachment", "attachment": gone });
    let save = json!({ "deliverable": plan, "content_ref": content, "sha256": pill_proto::sha256_hex(b"# Plan\nB\n"), "byte_size": 9, "summary": "Edited in Pill", "hold_wake": true, "expect_head": r1 });
    let first = Box::pin(w.hub.way.send(member.clone(), Some("the-save".into()), "deliverable.commit_revision", save.clone(), Vec::new())).await.unwrap();
    let r2 = match &first.output {
        Output::Deliverable { deliverable: pill_proto::DeliverableOut::Revision { revision, .. } } => revision.clone(),
        other => panic!("{other:?}"),
    };
    let ask = {
        let args = draft_ask(&w, &base);
        raised(&w.done(&member, "ask.raise", args).await)
    };
    w.autosave(&plan, b"# Plan\nC\n", &r2).await;
    w.forgotten(&gone).await;

    let again = Box::pin(w.hub.way.send(member.clone(), Some("the-save".into()), "deliverable.commit_revision", save, Vec::new())).await.expect("told again: answered as at first");
    assert!(again.replayed);
    assert_eq!(serde_json::to_value(&again.output).unwrap(), serde_json::to_value(&first.output).unwrap());

    let naming = [
        ("deliverable.register", json!({ "project": docs, "name": "Copy.md", "media_type": "text/markdown", "source": { "kind": "artifact", "attachment": gone } })),
        ("deliverable.commit_revision", json!({ "deliverable": plan, "content_ref": { "kind": "attachment", "attachment": gone }, "sha256": pill_proto::sha256_hex(b"# Plan\nB\n"), "byte_size": 9, "summary": "Uploaded revised file" })),
        ("ask.raise", draft_ask(&w, &gone)),
        ("ask.update", json!({ "ask": ask, "reason": "An earlier plan", "add_parts": [outward_draft(&gone)] })),
        ("thread.send_attached", json!({ "thread": writer, "text": "The plan", "attachments": [gone] })),
        ("deliverable.note_add", json!({ "deliverable": plan, "selector": { "kind": "whole" }, "body": "See this", "files": [gone] })),
    ];
    for (name, args) in naming {
        let refused = w.send(&member, name, args).await.expect_err(name).to_string();
        assert!(refused.contains(&format!("no file `{gone}` is kept on the hub")), "{name}: {refused}");
    }
    w.hub.stop().await;
}

/// The member's upload made a wiki's picture goes once kept as one, but not
/// while a deliverable's autosave or an open ask keeps it: the picture is
/// made all the same, and the file stays, whole. So does one refused as no
/// picture.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_made_a_wiki_picture_stays_while_something_keeps_it() {
    let mut w = hub_bytes_world("promoted-kept").await;
    let member = w.member.clone();
    let docs = w.docs.clone();
    let picture = |n: u32| noise_png(8 + n, 8);
    let upload = |w: &World, bytes: &[u8]| pill_hub::attachments::keep_upload(&uploads_of(w), bytes, Some("chart.png"), Some("image/png"), 1_900_000_000_000).unwrap().id;
    let promote = |file: &pill_proto::AttachmentId| json!({ "project": docs, "attachment": file, "alt": "The chart" });
    let (plan, r1, _) = w.register_kept("Plan.md", b"# Plan\n").await;

    // A live autosave's.
    let saved = upload(&w, &picture(1));
    w.commit_kept(&plan, &saved, &picture(1), Some(&r1), "Edited in Pill", true).await;
    // An open ask's, straight to the record: never marked sent.
    let asked = upload(&w, &picture(2));
    let command = pill_proto::Command::AskRaise(serde_json::from_value(draft_ask(&w, &asked)).unwrap());
    let ask = raised(&w.hub.record.apply(pill_proto::Envelope::new("picture-ask", member.clone(), command)).await.unwrap());
    for (file, bytes, why) in [(&saved, picture(1), "an autosave's"), (&asked, picture(2), "an open ask's")] {
        assert!(pill_hub::attachments::unsent_upload(&uploads_of(&w).uploads, file), "{why}: the premise, never sent");
        let made = w.done(&member, "wiki.asset_upload", promote(file)).await;
        assert!(matches!(made.output, Output::WikiAsset { .. }), "{why}: {:?}", made.output);
        let meta = recalled(&w, file).unwrap_or_else(|| panic!("{why}: let go of"));
        assert_eq!(std::fs::read(&meta.path).unwrap(), bytes, "{why}");
    }
    // One no picture under any name, an autosave's too: refused, and kept.
    let (text, _, _) = {
        let head = w.deliverable(&plan).await.head_revision.unwrap();
        w.autosave(&plan, b"# Plan\nB\n", &head).await
    };
    w.send(&member, "wiki.asset_upload", promote(&text)).await.unwrap_err();
    assert!(recalled(&w, &text).is_some(), "the head's file stays");

    // Nothing keeps it: gone once a picture; so is the ask's once withdrawn.
    let alone = upload(&w, &picture(3));
    let path = recalled(&w, &alone).unwrap().path;
    w.done(&member, "wiki.asset_upload", promote(&alone)).await;
    assert!(recalled(&w, &alone).is_none() && !std::path::Path::new(&path).exists(), "uploaded for the wiki alone: gone");
    w.done(&member, "ask.withdraw", json!({ "ask": ask })).await;
    w.done(&member, "wiki.asset_upload", promote(&asked)).await;
    assert!(recalled(&w, &asked).is_none(), "nothing open names it now");
    w.hub.stop().await;
}

/// What registering a new deliverable warned of (its project near the most
/// it keeps) is in `deliverable_commit`'s answer. The registration's answer
/// is given its warning in the record itself, not by 80,000 of them, and
/// read back by the same call sent again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_commit_tells_what_its_registration_warned_of() {
    let w = world("dl-cap-warning").await;
    let args = json!({ "name": "plan.md", "media_type": "text/markdown", "text": "# Plan\n", "summary": "First draft" });
    let send = || async {
        let (content, error) = Box::pin(w.hub.tools.call_as_thread(&w.writer, "near-cap", "deliverable_commit", args.clone())).await;
        assert_eq!(error, None);
        serde_json::from_str::<Value>(&content).unwrap()
    };
    let first = send().await;
    assert!(first["created"] == true && first.get("warnings").is_none(), "far from the most, nothing is warned: {first}");

    let warning = "project is at 80000/100000 active deliverables";
    let record = rusqlite::Connection::open(w.hub.config.record_path()).unwrap();
    record.busy_timeout(Duration::from_secs(10)).unwrap();
    let id = format!("deliverable-register:{}:near-cap", w.writer);
    let kept: String = record.query_row("SELECT output FROM commands WHERE id = ?", [&id], |row| row.get(0)).unwrap();
    let mut kept: Value = serde_json::from_str(&kept).unwrap();
    kept["deliverable"]["warning"] = json!(warning);
    assert_eq!(record.execute("UPDATE commands SET output = ? WHERE id = ?", [&kept.to_string(), &id]).unwrap(), 1);

    let again = send().await;
    assert_eq!((&again["deliverable"], &again["revision"]), (&first["deliverable"], &first["revision"]), "{again}");
    assert_eq!(again["warnings"], json!([warning]), "{again}");
    w.hub.stop().await;
}
