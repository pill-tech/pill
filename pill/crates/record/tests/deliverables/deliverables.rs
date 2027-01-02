//! Deliverables, their revisions, notes anchored on them, and what notices
//! and asks pin (Deliverable Layer DL-1C).
//!
//! Run with `cargo test -p pill-record --test deliverables deliverables::`.

use crate::common;

use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{migrate_to, user_version, verify_schema, CheckInRetention, RecordStore, SqliteStore, CURRENT_SCHEMA_VERSION, MIGRATIONS};
use rusqlite::Connection;
use serde_json::{json, Value};

// ----------------------------------------------------------------- helpers

fn sha(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn artifact() -> DeliverableSource {
    DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }
}

fn register_in(w: &mut World, actor: Actor, project: Option<&ProjectId>, name: &str, source: DeliverableSource) -> Result<Applied, Rejected> {
    w.send(
        actor,
        Command::DeliverableRegister(DeliverableRegister {
            project: project.cloned(),
            name: Some(name.into()),
            media_type: Some("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".into()),
            source: Some(source),
            ..Default::default()
        }),
    )
}

fn deliverable_of(applied: &Applied) -> (DeliverableId, bool) {
    match &applied.output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, created, .. } } => (deliverable.clone(), *created),
        other => panic!("not a registration: {other:?}"),
    }
}

fn register(w: &mut World, project: Option<&ProjectId>, name: &str) -> DeliverableId {
    let member = w.member();
    deliverable_of(&register_in(w, member, project, name, artifact()).expect("registered")).0
}

fn commit_args(deliverable: &DeliverableId, n: u8, state: Option<RevisionState>, parents: Option<Vec<DeliverableRevisionId>>) -> DeliverableCommitRevision {
    DeliverableCommitRevision {
        deliverable: deliverable.clone(),
        state,
        parents,
        content_ref: RevisionContentRef::Attachment { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) },
        sha256: sha(n),
        byte_size: 1000 + n as u64,
        summary: format!("revision {n}"),
        change_set_summary: None,
        expect_head: None,
        external_version: None,
        hold_wake: false,
    }
}

fn revision_of(applied: &Applied) -> (DeliverableRevisionId, u64, RevisionState, Option<DeliverableRevisionId>) {
    match &applied.output {
        Output::Deliverable { deliverable: DeliverableOut::Revision { revision, seq, state, head_revision, .. } } => (revision.clone(), *seq, *state, head_revision.clone()),
        other => panic!("not a revision: {other:?}"),
    }
}

/// A commit on the head as it is read now (`expect_head`).
fn on_head(w: &World, deliverable: &DeliverableId, n: u8) -> DeliverableCommitRevision {
    DeliverableCommitRevision { expect_head: find(w, deliverable).head_revision, ..commit_args(deliverable, n, None, None) }
}

fn commit(w: &mut World, actor: Actor, deliverable: &DeliverableId, n: u8) -> DeliverableRevisionId {
    let args = on_head(w, deliverable, n);
    revision_of(&w.ok(actor, Command::DeliverableCommitRevision(args))).0
}

fn propose(w: &mut World, actor: Actor, deliverable: &DeliverableId, n: u8) -> DeliverableRevisionId {
    revision_of(&w.ok(actor, Command::DeliverableCommitRevision(commit_args(deliverable, n, Some(RevisionState::Proposed), None)))).0
}

fn find(w: &World, id: &DeliverableId) -> Deliverable {
    w.store.find::<Deliverable>(id.as_str()).unwrap().expect("the deliverable is there")
}

fn note_add(deliverable: &DeliverableId, selector: DeliverableSelector, body: &str, send: bool) -> Command {
    Command::DeliverableNoteAdd(DeliverableNoteAdd { deliverable: deliverable.clone(), revision: None, selector, body: body.into(), send, thread: None, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() })
}

fn note_of(applied: &Applied) -> DeliverableNoteId {
    match &applied.output {
        Output::Deliverable { deliverable: DeliverableOut::Note { note, .. } } => note.clone(),
        other => panic!("not a note: {other:?}"),
    }
}

fn note(w: &World, id: &DeliverableNoteId) -> DeliverableNote {
    w.store.find::<DeliverableNote>(id.as_str()).unwrap().expect("the note is there")
}

fn update(note: &DeliverableNoteId) -> DeliverableNoteUpdate {
    DeliverableNoteUpdate { note: note.clone(), body: None, status: None, remap: None, reply: None, voice: false, files: None, stored: Vec::new(), refs: None }
}

fn not_found(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::NotFound { .. })
}

fn every_selector() -> Vec<DeliverableSelector> {
    let rect = Some(NormalizedRect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 });
    vec![
        DeliverableSelector::Cells { sheet_id: Some("3".into()), sheet_name: "Q3 Forecast".into(), range: "C14:F18".into(), value_quote: Some("1,204".into()) },
        DeliverableSelector::Text { block_id: Some("p12".into()), exact: "net revenue".into(), prefix: Some("the ".into()), suffix: Some(" rose".into()), utf16_start: Some(40), utf16_end: Some(51) },
        DeliverableSelector::Slide { slide_id: Some("257".into()), slide_index: 4, shape_id: Some("title".into()), rect },
        DeliverableSelector::Page { page_index: 2, rect, text_quote: Some("Appendix".into()) },
        DeliverableSelector::Time { start_us: 1_500_000, end_us: Some(3_000_000), track_id: Some("vocals".into()), frame_index: None },
        DeliverableSelector::Geometry { x: 0.1, y: 0.1, w: 0.2, h: 0.3, label: Some("logo".into()) },
        DeliverableSelector::Model { mesh_path: Some("chassis/bracket".into()), world_pos: [0.5, 1.25, -3.0], normal: Some([0.0, 0.0, 1.0]), camera: Some([4.0, 4.0, 4.0, 0.0, 0.0, 0.0]) },
        DeliverableSelector::Dom { css_selector: "#pricing .tier:nth-child(2)".into(), xpath: None, text_quote: Some("Pro".into()) },
        DeliverableSelector::Code { path: Some("src/main.rs".into()), start_line: 10, end_line: 24, snippet_hash: Some("ab12".into()) },
        DeliverableSelector::Record { table: "orders".into(), primary_key: "INV-901".into(), column: Some("total".into()) },
        DeliverableSelector::Whole,
    ]
}

fn read(w: &World, actor: &Actor, name: &str, args: Value) -> Value {
    w.store.deliverables_read(actor, name, args).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn ids(value: &Value, list: &str) -> Vec<String> {
    value[list].as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-deliverables-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn raw(path: &Path) -> Connection {
    Connection::open(path).unwrap()
}

fn tables(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT name FROM sqlite_master WHERE type IN ('table', 'index') AND name LIKE 'r_deliverable%' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

// ------------------------------------------------------------------ schema

/// A new record is made at the current schema with the deliverables'
/// tables (added at schema 10); one written at schema 9 (before them), holding rows, page notes, a notice
/// and an ask, is brought up in place: every row kept, the new tables
/// empty beside them, and both end in one shape.
#[test]
fn a_new_record_and_one_brought_up_from_schema_9_have_the_deliverable_tables() {
    const { assert!(CURRENT_SCHEMA_VERSION >= 10, "deliverables are schema 10's") };
    let dir = folder("schema");
    let fresh_path = dir.join("fresh.db");
    drop(SqliteStore::open(&fresh_path).unwrap());
    let fresh = raw(&fresh_path);
    assert_eq!(user_version(&fresh).unwrap(), CURRENT_SCHEMA_VERSION);
    verify_schema(&fresh).unwrap();
    let shape = tables(&fresh);
    for want in [
        "r_deliverable",
        "r_deliverable_i0",
        "r_deliverable_i1",
        "r_deliverable_note",
        "r_deliverable_pin",
        "r_deliverable_revision",
        "r_deliverable_revision_seq",
    ] {
        assert!(shape.iter().any(|have| have == want), "{want} in {shape:?}");
    }

    // Written at schema 9, with rows of its own.
    let old_path = dir.join("v9.db");
    let mut old = raw(&old_path);
    assert_eq!(migrate_to(&mut old, 9, MIGRATIONS).unwrap(), 9);
    assert!(tables(&old).is_empty(), "no deliverable tables before schema 10");
    old.execute("INSERT INTO r_thing (id, rev, created_rev, gone, body, key) VALUES ('kept', 1, 1, 0, '{}', 'kept')", []).unwrap();
    old.execute("INSERT INTO r_note (id, rev, created_rev, gone, body) VALUES ('not_kept', 1, 1, 0, '{\"page\":\"x\"}')", []).unwrap();
    let before: i64 = old.query_row("SELECT (SELECT COUNT(*) FROM r_thing) + (SELECT COUNT(*) FROM r_note)", [], |row| row.get(0)).unwrap();
    drop(old);

    let store = SqliteStore::open(&old_path).unwrap();
    assert_eq!(store.schema_version().unwrap(), CURRENT_SCHEMA_VERSION);
    assert!(store.all::<Deliverable>().unwrap().is_empty());
    assert!(store.all::<DeliverableNote>().unwrap().is_empty());
    drop(store);
    let old = raw(&old_path);
    assert_eq!(user_version(&old).unwrap(), CURRENT_SCHEMA_VERSION);
    verify_schema(&old).unwrap();
    let after: i64 = old.query_row("SELECT (SELECT COUNT(*) FROM r_thing) + (SELECT COUNT(*) FROM r_note)", [], |row| row.get(0)).unwrap();
    assert_eq!(after, before, "every row kept");
    assert_eq!(tables(&old), shape, "brought up and made new end in one shape");
    drop(old);

    // The record brought up takes deliverables at once.
    let mut w = World::with(SqliteStore::in_memory().unwrap());
    let d = register(&mut w, None, "Q3 forecast");
    assert_eq!(find(&w, &d).revision_count, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------- register and lineage

#[test]
fn a_deliverable_is_registered_once_per_source_and_fetched_by_id() {
    let mut w = World::new();
    let p = w.project("Finance");
    let source = artifact();
    let member = w.member();
    let first = register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap();
    let (id, created) = deliverable_of(&first);
    assert!(created);
    assert_eq!(events_of(&first.events, EventKind::DeliverableRegistered).len(), 1);
    let again = register_in(&mut w, member.clone(), Some(&p), "renamed.xlsx", source.clone()).unwrap();
    assert_eq!(deliverable_of(&again), (id.clone(), false), "the same source in the same project is the same deliverable");
    assert!(again.events.is_empty(), "nothing written again");
    // In another project, the same source is another deliverable.
    let q = w.project("Ops");
    let other = deliverable_of(&register_in(&mut w, member.clone(), Some(&q), "Q3 forecast.xlsx", source).unwrap());
    assert!(other.1 && other.0 != id);
    // By its id alone.
    let fetched = w.ok(member.clone(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(id.clone()), ..Default::default() }));
    assert_eq!(deliverable_of(&fetched), (id.clone(), false));
    let row = find(&w, &id);
    assert_eq!((row.name.as_str(), row.project.as_ref(), row.head_revision.as_ref()), ("Q3 forecast.xlsx", Some(&p), None));
    assert_eq!(row.media_type, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");

    // What a new one lacks, and sources that are not there.
    let lacking = w.refused(member.clone(), Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: Some("x".into()), ..Default::default() }));
    assert!(matches!(lacking, Rejected::Invalid { .. }), "{lacking:?}");
    let bad_type = register_in(&mut w, member.clone(), Some(&p), "x", artifact()).map(|_| ());
    assert!(bad_type.is_ok());
    let wrong = w.refused(
        member.clone(),
        Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: Some("x".into()), media_type: Some("spreadsheet".into()), source: Some(artifact()), ..Default::default() }),
    );
    assert!(matches!(wrong, Rejected::Invalid { .. }), "{wrong:?}");
    let ghost_node = DeliverableSource::Node { node: NodeId::from_ulid(ulid::Ulid::new()), place: None, path: "/w/q3.xlsx".into() };
    let ghost = register_in(&mut w, member.clone(), Some(&p), "x", ghost_node).unwrap_err();
    assert!(matches!(&ghost, Rejected::NotFound { row } if row.kind == RowKind::Node), "{ghost:?}");
    let ghost_project = register_in(&mut w, member, Some(&ProjectId::from_ulid(ulid::Ulid::new())), "x", artifact()).unwrap_err();
    assert!(not_found(&ghost_project));
}

/// Revisions 1 -> 2 -> 3 move the head; a proposal leaves it where it is
/// until a person accepts it; a rejected one never moves it; a merge
/// supersedes a proposal the head moved past.
#[test]
fn committed_revisions_move_the_head_and_proposals_never_write_through() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let reviewer = World::agent(&w.thread(Some(&p), "Reviewer"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");

    let r1 = commit(&mut w, human.clone(), &d, 1);
    let r2 = commit(&mut w, human.clone(), &d, 2);
    let r3 = commit(&mut w, agent.clone(), &d, 3);
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&r3));
    let lineage: Vec<DeliverableRevision> = [&r1, &r2, &r3].iter().map(|r| w.store.find::<DeliverableRevision>(r.as_str()).unwrap().unwrap()).collect();
    assert_eq!(lineage.iter().map(|r| r.seq).collect::<Vec<_>>(), [1, 2, 3]);
    assert!(lineage[0].parents.is_empty());
    assert_eq!(lineage[1].parents, std::slice::from_ref(&r1));
    assert_eq!(lineage[2].parents, std::slice::from_ref(&r2));
    assert_eq!(lineage[2].actor, agent);

    // An agent proposes while a person edits: the head stays on rev 3.
    let applied = w.ok(agent.clone(), Command::DeliverableCommitRevision(commit_args(&d, 4, Some(RevisionState::Proposed), None)));
    assert_eq!(events_of(&applied.events, EventKind::DeliverableRevisionProposed).len(), 1);
    let (p4, seq, state, head) = revision_of(&applied);
    assert_eq!((seq, state, head.as_ref()), (4, RevisionState::Proposed, Some(&r3)));
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&r3), "a proposal never writes through");
    assert_eq!(find(&w, &d).revision_count, 4);
    let got = read(&w, &human, "deliverables.get", json!({ "deliverable": d }));
    assert_eq!(got["head"]["id"], r3.as_str());
    assert_eq!(ids(&got, "proposed"), [p4.as_str()]);
    assert_eq!(got["selector_fields"], SELECTOR_FIELDS, "each selector kind's fields, for an agent's tool");

    // Its own thread never accepts it; a person does, and the head moves.
    let own = w.refused(agent.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p4.clone(), decision: ProposalDecision::Accept, superseded_by: None }));
    assert!(matches!(own, Rejected::NotAllowed { .. }), "{own:?}");
    let accepted = w.ok(human.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p4.clone(), decision: ProposalDecision::Accept, superseded_by: None }));
    assert_eq!(revision_of(&accepted).2, RevisionState::Committed);
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&p4));
    let twice = w.refused(human.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p4.clone(), decision: ProposalDecision::Reject, superseded_by: None }));
    assert!(matches!(twice, Rejected::Conflict { .. }), "{twice:?}");

    // Rejected: the head stays.
    let p5 = propose(&mut w, agent.clone(), &d, 5);
    let rejected = w.ok(agent.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p5.clone(), decision: ProposalDecision::Reject, superseded_by: None }));
    assert_eq!(revision_of(&rejected).2, RevisionState::Rejected, "its proposer may take it back");
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&p4));

    // The head moves past a proposal: accepting it is refused, a merge
    // naming both is committed, and the proposal is superseded by it.
    let p6 = propose(&mut w, agent.clone(), &d, 6);
    let r7 = commit(&mut w, human.clone(), &d, 7);
    let stale = w.refused(reviewer.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p6.clone(), decision: ProposalDecision::Accept, superseded_by: None }));
    assert!(matches!(stale, Rejected::Conflict { .. }), "{stale:?}");
    let merge = revision_of(&w.ok(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 8, None, Some(vec![r7.clone(), p6.clone()]))))).0;
    let early = w.refused(human.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p6.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(r1.clone()) }));
    assert!(matches!(early, Rejected::Invalid { .. }), "superseded by a later revision alone: {early:?}");
    let superseded = w.ok(reviewer, Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p6.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(merge.clone()) }));
    assert_eq!(revision_of(&superseded).2, RevisionState::Superseded);
    let row = w.store.find::<DeliverableRevision>(p6.as_str()).unwrap().unwrap();
    assert_eq!(row.superseded_by.as_ref(), Some(&merge));
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&merge));

    // The whole lineage in order, and by state.
    let all = read(&w, &human, "deliverables.revisions", json!({ "deliverable": d }));
    assert_eq!(all["revisions"].as_array().unwrap().iter().map(|r| r["seq"].as_u64().unwrap()).collect::<Vec<_>>(), (1..=8).collect::<Vec<_>>());
    let newest = read(&w, &human, "deliverables.revisions", json!({ "deliverable": d, "limit": 2 }));
    assert_eq!(newest["revisions"].as_array().unwrap().iter().map(|r| r["seq"].as_u64().unwrap()).collect::<Vec<_>>(), [7, 8]);
    let rejected = read(&w, &human, "deliverables.revisions", json!({ "deliverable": d, "state": "rejected" }));
    assert_eq!(ids(&rejected, "revisions"), [p5.as_str()]);
}

#[test]
fn a_person_keeps_their_own_revision_over_a_proposal_a_thread_only_by_merging_it() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let reviewer = World::agent(&w.thread(Some(&p), "Reviewer"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, human.clone(), &d, 1);

    // An agent proposes; the person goes on editing, and keeps theirs.
    let p2 = propose(&mut w, agent.clone(), &d, 2);
    let r3 = commit(&mut w, human.clone(), &d, 3);
    let r3_row = w.store.find::<DeliverableRevision>(r3.as_str()).unwrap().unwrap();
    assert_eq!(r3_row.parents, std::slice::from_ref(&r1), "the person's revision never merged the proposal");
    let supersede = |by: &DeliverableRevisionId| Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p2.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(by.clone()) });

    // A thread never sets the proposal aside without merging it: neither
    // the one that proposed it nor another reviewing it.
    for thread in [agent.clone(), reviewer.clone()] {
        let refused = w.refused(thread, supersede(&r3));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
    assert_eq!(w.store.find::<DeliverableRevision>(p2.as_str()).unwrap().unwrap().state, RevisionState::Proposed);
    // An earlier revision never supersedes it, even the person's.
    let early = w.refused(human.clone(), supersede(&r1));
    assert!(matches!(early, Rejected::Invalid { .. }), "{early:?}");
    // A proposal never supersedes another.
    let p4 = propose(&mut w, agent.clone(), &d, 4);
    let by_proposal = w.refused(human.clone(), supersede(&p4));
    assert!(matches!(by_proposal, Rejected::Invalid { .. }), "{by_proposal:?}");

    // "Keep mine": the person supersedes it with their own later revision.
    let kept = w.ok(human.clone(), supersede(&r3));
    assert_eq!(revision_of(&kept).2, RevisionState::Superseded);
    let row = w.store.find::<DeliverableRevision>(p2.as_str()).unwrap().unwrap();
    assert_eq!((row.superseded_by.as_ref(), row.resolved_by.as_ref()), (Some(&r3), Some(&human)));
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&r3), "the head stays the person's");

    // A thread still supersedes by a merge that names it.
    let r5 = commit(&mut w, human.clone(), &d, 5);
    let merge = revision_of(&w.ok(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 6, None, Some(vec![r5.clone(), p4.clone()]))))).0;
    let merged = w.ok(reviewer, Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p4.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(merge.clone()) }));
    assert_eq!(revision_of(&merged).2, RevisionState::Superseded);
}

#[test]
fn a_commit_that_did_not_build_on_the_head_is_refused() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Deck");
    let r1 = commit(&mut w, human.clone(), &d, 1);
    let r2 = commit(&mut w, human.clone(), &d, 2);
    // Built on rev 1 while the head is rev 2.
    let behind = w.refused(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 3, None, Some(vec![r1.clone()]))));
    assert!(matches!(behind, Rejected::Conflict { .. }), "{behind:?}");
    // The head read before: refused once it moved.
    let cas = DeliverableCommitRevision { expect_head: Some(r1.clone()), ..commit_args(&d, 3, None, None) };
    assert!(matches!(w.refused(human.clone(), Command::DeliverableCommitRevision(cas)), Rejected::Conflict { .. }));
    let cas = DeliverableCommitRevision { expect_head: Some(r2.clone()), ..commit_args(&d, 3, None, None) };
    w.ok(human.clone(), Command::DeliverableCommitRevision(cas));
    // What a revision says is checked.
    let other = register(&mut w, None, "Other");
    let foreign = commit(&mut w, human.clone(), &other, 1);
    assert!(not_found(&w.refused(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 4, Some(RevisionState::Proposed), Some(vec![foreign]))))));
    for bad in [
        DeliverableCommitRevision { sha256: "nope".into(), ..on_head(&w, &d, 4) },
        DeliverableCommitRevision { summary: "  ".into(), ..on_head(&w, &d, 4) },
        DeliverableCommitRevision { state: Some(RevisionState::Rejected), ..on_head(&w, &d, 4) },
        DeliverableCommitRevision { content_ref: RevisionContentRef::InlinePatch { patch_json: "{not json".into() }, ..on_head(&w, &d, 4) },
        DeliverableCommitRevision {
            change_set_summary: Some(ChangeSetSummary { headline: "14 cells".into(), changed_count: 1, conflict_count: 2, selectors: Vec::new() }),
            ..on_head(&w, &d, 4)
        },
        DeliverableCommitRevision { byte_size: JS_MAX_SAFE_INT + 1, ..on_head(&w, &d, 4) },
    ] {
        let refused = w.refused(human.clone(), Command::DeliverableCommitRevision(bad));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
    // An inline patch and a change set summary are kept.
    let with = DeliverableCommitRevision {
        content_ref: RevisionContentRef::InlinePatch { patch_json: "{\"cells\":{\"C14\":42}}".into() },
        change_set_summary: Some(ChangeSetSummary { headline: "1 cell".into(), changed_count: 1, conflict_count: 0, selectors: vec![every_selector().remove(0)] }),
        sha256: sha(9).to_uppercase(),
        ..on_head(&w, &d, 9)
    };
    let kept = revision_of(&w.ok(human.clone(), Command::DeliverableCommitRevision(with))).0;
    let row = w.store.find::<DeliverableRevision>(kept.as_str()).unwrap().unwrap();
    assert_eq!(row.sha256, sha(9), "kept lowercase");
    assert_eq!(row.change_set_summary.unwrap().selectors.len(), 1);

    // Archived: no more revisions or notes until it is brought back.
    let archived = w.ok(human.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true }));
    assert_eq!(events_of(&archived.events, EventKind::DeliverableArchived).len(), 1);
    assert!(matches!(w.refused(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 10, None, None))), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(human.clone(), note_add(&d, DeliverableSelector::Whole, "x", false)), Rejected::Invalid { .. }));
    let listed = read(&w, &human, "deliverables.list", json!({}));
    assert_eq!(ids(&listed, "deliverables"), [other.as_str()], "an archived one is left out");
    let all = read(&w, &human, "deliverables.list", json!({ "include_archived": true }));
    assert_eq!(all["count"], 2);
    let again = w.ok(human.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true }));
    assert!(again.events.is_empty(), "archiving it again changes nothing");
    w.ok(human.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: false }));
    commit(&mut w, human, &d, 10);
}

// --------------------------------------------------------------------- notes

#[test]
fn a_note_is_anchored_by_every_selector_kind_and_a_bad_one_is_refused() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Everything");
    // No revision yet: nothing to anchor on.
    assert!(matches!(w.refused(human.clone(), note_add(&d, DeliverableSelector::Whole, "x", false)), Rejected::Invalid { .. }));
    let r1 = commit(&mut w, human.clone(), &d, 1);
    for selector in every_selector() {
        let kind = selector.kind();
        let applied = w.ok(human.clone(), note_add(&d, selector.clone(), &format!("about the {kind}"), true));
        let made = note(&w, &note_of(&applied));
        assert_eq!((made.selector, made.revision, made.batch_state, made.status, made.remap_state), (selector, r1.clone(), NoteBatchState::Sent, NoteStatus::Open, AnchorRemapState::Exact), "{kind}");
        let added = events_of(&applied.events, EventKind::DeliverableNoteAdded);
        assert_eq!(added[0].detail["selector"], kind);
    }
    let notes = read(&w, &human, "deliverables.notes", json!({ "deliverable": d }));
    assert_eq!(notes["notes"].as_array().unwrap().len(), SELECTOR_KINDS.len());

    for bad in [
        DeliverableSelector::Geometry { x: 0.8, y: 0.0, w: 0.4, h: 0.1, label: None },
        DeliverableSelector::Geometry { x: 0.0, y: 1.5, w: 0.0, h: 0.0, label: None },
        DeliverableSelector::Time { start_us: 9_000, end_us: Some(1_000), track_id: None, frame_index: None },
        DeliverableSelector::Code { path: None, start_line: 30, end_line: 12, snippet_hash: None },
        DeliverableSelector::Cells { sheet_id: None, sheet_name: "S".into(), range: "not a range".into(), value_quote: None },
        DeliverableSelector::Text { block_id: None, exact: "x".into(), prefix: None, suffix: None, utf16_start: Some(5), utf16_end: Some(1) },
        DeliverableSelector::Page { page_index: 0, rect: Some(NormalizedRect { x: 0.5, y: 0.5, w: 0.6, h: 0.1 }), text_quote: None },
    ] {
        let refused = w.refused(human.clone(), note_add(&d, bad.clone(), "bad", false));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad:?}: {refused:?}");
    }
    assert!(matches!(w.refused(human.clone(), note_add(&d, DeliverableSelector::Whole, " ", false)), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(human.clone(), note_add(&d, DeliverableSelector::Whole, "a\0b", false)), Rejected::Invalid { .. }));
    // A note is as long as the person makes it: many paragraphs past 25,000
    // characters are taken and kept whole.
    let long = (0..800).map(|n| format!("Paragraph {n}: what to change here.")).collect::<Vec<_>>().join("\n\n");
    assert!(long.chars().count() > 25_000);
    let added = w.ok(human, note_add(&d, DeliverableSelector::Whole, &long, false));
    assert_eq!(note(&w, &note_of(&added)).body, long, "kept whole");
}

/// A person's save kept for their next send says so on its row and event
/// (and only a person's). The edits a send carries are worked out by the
/// record: the sender's own held revisions, newest at or under the head,
/// back to the first that is not one (an agent's commit landing meanwhile
/// is passed over, never told of as theirs; a save that woke its thread
/// already, such as a provider pull, ends them), and only a person sends
/// them. Once returned, they are not offered again.
#[test]
fn held_saves_go_with_one_send_of_the_sender_s_own_edits() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent_thread = w.thread(Some(&p), "Forecast agent");
    let agent = World::agent(&agent_thread);
    let d = deliverable_of(
        &w.ok(
            agent.clone(),
            Command::DeliverableRegister(DeliverableRegister { name: Some("Q3.xlsx".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() }),
        ),
    )
    .0;
    let r1 = commit(&mut w, agent.clone(), &d, 1);
    let held = |w: &World, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { hold_wake: true, ..on_head(w, &d, n) });
    let saved = w.ok(human.clone(), held(&w, 2));
    let r2 = revision_of(&saved).0;
    assert_eq!(events_of(&saved.events, EventKind::DeliverableRevisionCommitted)[0].detail["held"], true);
    let r3 = revision_of(&w.ok(human.clone(), held(&w, 3))).0;
    let row = |w: &World, r: &DeliverableRevisionId| w.store.find::<DeliverableRevision>(r.as_str()).unwrap().unwrap();
    assert!(row(&w, &r2).held && row(&w, &r3).held, "held on the row");
    let held_of = |w: &World, who: &Actor| read(w, who, "deliverables.get", json!({ "deliverable": d }))["held_edits"].clone();
    assert_eq!(held_of(&w, &human), json!({ "from": r1, "from_seq": 1, "to": r3, "to_seq": 3, "revisions": [r2, r3] }));
    assert_eq!(held_of(&w, &agent), Value::Null, "a thread holds no edits");

    // An agent's commit races the send: never held, and passed over.
    let theirs = w.ok(agent.clone(), held(&w, 4));
    let r4 = revision_of(&theirs).0;
    assert!(events_of(&theirs.events, EventKind::DeliverableRevisionCommitted)[0].detail.get("held").is_none());
    assert!(!row(&w, &r4).held);
    assert_eq!(held_of(&w, &human)["to"], r3.as_str(), "the agent's newer commit is never told of as the person's");

    let send = |notes: Option<Vec<DeliverableNoteId>>, from: &DeliverableRevisionId| Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes, thread: None, edits_from: Some(from.clone()), text: None });
    // Only a person sends edits.
    assert!(matches!(w.refused(agent.clone(), send(Some(Vec::new()), &r1)), Rejected::NotAllowed { .. }));
    // The person's: exactly their range, to the head they saw (r4), one event.
    let sent = w.ok(human.clone(), send(Some(Vec::new()), &r1));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &sent.output else { panic!("{:?}", sent.output) };
    assert_eq!((batch.notes.len(), batch.edits_from.as_ref(), batch.edits_to.as_ref(), batch.head_revision.as_ref()), (0, Some(&r1), Some(&r3), Some(&r4)));
    let event = &events_of(&sent.events, EventKind::DeliverableNotesSent)[0];
    assert_eq!((event.detail["edits_from"].as_str(), event.detail["edits_to"].as_str()), (Some(r1.as_str()), Some(r3.as_str())));
    assert_eq!(event.detail["edits"], json!([r2, r3]));
    assert_eq!(event.detail["thread"], agent_thread.as_str());
    assert_eq!(find(&w, &d).edits_returned_through.as_ref(), Some(&r3));
    assert_eq!(held_of(&w, &human), Value::Null, "returned: not offered again");
    // Nothing held since, nothing drafted: refused, never an empty wake.
    assert!(matches!(w.refused(human.clone(), send(Some(Vec::new()), &r4)), Rejected::Invalid { .. }));

    // A held save, then one that woke its thread already (a provider pull, an
    // older app's save): only the held one is offered.
    let r5 = revision_of(&w.ok(human.clone(), held(&w, 5))).0;
    let r6 = commit(&mut w, human.clone(), &d, 6);
    assert!(!row(&w, &r6).held);
    assert_eq!(held_of(&w, &human), json!({ "from": r4, "from_seq": 4, "to": r5, "to_seq": 5, "revisions": [r5] }));
    // With a draft: both in the one batch.
    let n1 = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Check the totals", false)));
    let both = w.ok(human.clone(), send(Some(vec![n1.clone()]), &r4));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &both.output else { panic!() };
    assert_eq!((batch.notes.clone(), batch.edits_from.as_ref(), batch.edits_to.as_ref()), (vec![n1.clone()], Some(&r4), Some(&r5)));

    // A revision of another deliverable reads as not there; a proposal is no
    // place edits are sent from.
    let other = deliverable_of(&w.ok(agent.clone(), Command::DeliverableRegister(DeliverableRegister { name: Some("Q4.xlsx".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() }))).0;
    let theirs = commit(&mut w, agent.clone(), &other, 7);
    assert!(not_found(&w.refused(human.clone(), send(Some(Vec::new()), &theirs))));
    let proposal = propose(&mut w, agent.clone(), &d, 8);
    assert!(matches!(w.refused(human.clone(), send(Some(Vec::new()), &proposal)), Rejected::Invalid { .. }));
    // Without `edits_from`, an empty batch is refused as before.
    assert!(matches!(w.refused(human, Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: Some(Vec::new()), thread: None, edits_from: None, text: None })), Rejected::Invalid { .. }));
    let _ = r6;
}

/// An ask's answer returns the reviewer's held edits on each pinned file
/// with its notes (`return_edits`), whatever its verdict: one batch per
/// file, to the ask's thread, and only a person's.
#[test]
fn an_answer_returns_the_reviewer_s_held_edits() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let ask = raise(&mut w, &worker_thread);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(r1.clone()), compare_from: None, title: None, summary: None }] }));
    let held = |w: &World, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { hold_wake: true, ..on_head(w, &d, n) });
    let r2 = revision_of(&w.ok(human.clone(), held(&w, 2))).0;
    let r3 = revision_of(&w.ok(human.clone(), held(&w, 3))).0;
    let answer = |return_edits: bool| Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: Vec::new(), return_edits });
    // A request for changes (no revision approved) still carries them.
    let reviewed = w.ok(human.clone(), answer(true));
    let sent = events_of(&reviewed.events, EventKind::DeliverableNotesSent);
    assert_eq!(sent.len(), 1, "one batch for the file");
    assert_eq!((sent[0].detail["edits_from"].as_str(), sent[0].detail["edits_to"].as_str(), sent[0].detail["thread"].as_str()), (Some(r1.as_str()), Some(r3.as_str()), Some(worker_thread.as_str())));
    assert_eq!(sent[0].detail["edits"], json!([r2, r3]));
    assert_eq!(find(&w, &d).edits_returned_through.as_ref(), Some(&r3));
    // Answered again with nothing held since: no batch at all.
    assert!(events_of(&w.ok(human.clone(), answer(true)).events, EventKind::DeliverableNotesSent).is_empty());
}

/// An answer returning edits passes over an archived pinned file whose held
/// edits are all it would carry (`#22245` n2): the answer goes, the rest is
/// returned, and that file's edits stay held. A draft on it is still refused.
#[test]
fn an_answer_skips_an_archived_file_s_held_edits_instead_of_refusing() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let live = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let gone = register(&mut w, Some(&p), "Q2 forecast.xlsx");
    let l1 = commit(&mut w, worker.clone(), &live, 1);
    let g1 = commit(&mut w, worker.clone(), &gone, 2);
    let ask = raise(&mut w, &worker_thread);
    let pin = |d: &DeliverableId, r: &DeliverableRevisionId| DeliverableRefBlock { deliverable: d.clone(), revision: Some(r.clone()), compare_from: None, title: None, summary: None };
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![pin(&live, &l1), pin(&gone, &g1)] }));
    let held = |w: &World, d: &DeliverableId, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { hold_wake: true, ..on_head(w, d, n) });
    let l2 = revision_of(&w.ok(human.clone(), held(&w, &live, 3))).0;
    let g2 = revision_of(&w.ok(human.clone(), held(&w, &gone, 4))).0;
    let draft_on_gone = note_of(&w.ok(human.clone(), note_add(&gone, DeliverableSelector::Whole, "Old totals", false)));
    w.ok(human.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: gone.clone(), archived: true }));

    let answer = |notes: Vec<DeliverableNoteId>| Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: notes, return_edits: true });
    // A draft attached on the archived file: refused, as before.
    assert!(matches!(w.refused(human.clone(), answer(vec![draft_on_gone])), Rejected::Invalid { .. }));
    // Edits alone on it: passed over, the live file's go.
    let reviewed = w.ok(human.clone(), answer(Vec::new()));
    let sent = events_of(&reviewed.events, EventKind::DeliverableNotesSent);
    assert_eq!(sent.len(), 1, "one batch, for the live file");
    assert_eq!((sent[0].detail["deliverable"].as_str(), sent[0].detail["edits_to"].as_str()), (Some(live.as_str()), Some(l2.as_str())));
    assert_eq!(find(&w, &gone).edits_returned_through, None, "the archived file's edits stay held");
    let held_on_gone = read(&w, &human, "deliverables.get", json!({ "deliverable": gone }))["held_edits"].clone();
    assert_eq!(held_on_gone["to"], g2.as_str());
}

/// `held_edits` offers one run at a time (`#22245` n6, documented on
/// `held_edits`): the newest contiguous run of the person's held saves.
/// Older held saves cut off from it by another's commit are never joined to
/// it, and once a newer run is returned the walk stops at that marker.
#[test]
fn held_edits_offer_the_newest_contiguous_run_alone() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    commit(&mut w, worker.clone(), &d, 1);
    let held = |w: &World, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { hold_wake: true, ..on_head(w, &d, n) });
    let r2 = revision_of(&w.ok(human.clone(), held(&w, 2))).0;
    let r3 = commit(&mut w, worker.clone(), &d, 3);
    let r4 = revision_of(&w.ok(human.clone(), held(&w, 4))).0;
    let held_of = |w: &World| read(w, &human, "deliverables.get", json!({ "deliverable": d }))["held_edits"].clone();
    assert_eq!(held_of(&w), json!({ "from": r3, "from_seq": 3, "to": r4, "to_seq": 4, "revisions": [r4] }), "the agent's commit ends the run");
    let send = Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: Some(Vec::new()), thread: None, edits_from: Some(r3.clone()), text: None });
    w.ok(human.clone(), send);
    assert_eq!(held_of(&w), Value::Null, "the marker ends the walk: the older run under it is not offered");
    assert!(w.store.find::<DeliverableRevision>(r2.as_str()).unwrap().unwrap().held);
}

/// `held_edits` reads lazily (`#22245` n7): the walk stops at its boundary
/// and never reads a revision under it, nor any revision's whole body.
#[test]
fn held_edits_stop_at_the_boundary_without_reading_older_revisions() {
    let dir = folder("held-lazy");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Finance");
    let human = w.member();
    let worker = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let old: Vec<DeliverableRevisionId> = (1..=5).map(|n| commit(&mut w, worker.clone(), &d, n)).collect();
    let held = |w: &World, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { hold_wake: true, ..on_head(w, &d, n) });
    let r6 = revision_of(&w.ok(human.clone(), held(&w, 6))).0;
    let r7 = revision_of(&w.ok(human.clone(), held(&w, 7))).0;
    // Every revision under the boundary (r5) is made unreadable: reading any
    // of them would fail the read. Still JSON, no revision's: the record
    // indexes what is inside a revision (`actor.thread`), so it takes no
    // body that is not JSON at all.
    let conn = raw(&path);
    for id in &old[..4] {
        assert_eq!(conn.execute("UPDATE r_deliverable_revision SET body = '{\"not\":\"a revision\"}' WHERE id = ?", [id.as_str()]).unwrap(), 1);
    }
    drop(conn);
    let got = read(&w, &human, "deliverables.get", json!({ "deliverable": d }));
    assert_eq!(got["held_edits"], json!({ "from": old[4], "from_seq": 5, "to": r7, "to_seq": 7, "revisions": [r6, r7] }));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Drafts collect in their author's pending tray, unseen by anyone else,
/// and go to the thread together; then they are resolved, reopened,
/// replied to and carried onto a later revision.
#[test]
fn drafts_are_sent_in_one_batch_and_notes_resolve_reopen_and_remap() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent_thread = w.thread(Some(&p), "Forecast agent");
    let agent = World::agent(&agent_thread);
    let d = deliverable_of(
        &w.ok(
            agent.clone(),
            Command::DeliverableRegister(DeliverableRegister { name: Some("Q3.xlsx".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() }),
        ),
    )
    .0;
    let row = find(&w, &d);
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(&p), Some(&agent_thread)), "a thread's own project and itself");
    let r1 = commit(&mut w, agent.clone(), &d, 1);

    let cells = DeliverableSelector::Cells { sheet_id: None, sheet_name: "Q3".into(), range: "C14".into(), value_quote: None };
    let n1 = note_of(&w.ok(human.clone(), note_add(&d, cells.clone(), "Wrong growth rate", false)));
    let n2 = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Use the new template", false)));
    let n3 = note_of(&w.ok(human.clone(), note_add(&d, cells.clone(), "Round to thousands", false)));
    assert_eq!(note(&w, &n1).batch_state, NoteBatchState::Draft);

    // A draft is its author's alone.
    let theirs = read(&w, &agent, "deliverables.notes", json!({ "deliverable": d }));
    assert!(theirs["notes"].as_array().unwrap().is_empty(), "{theirs}");
    assert_eq!(read(&w, &human, "deliverables.get", json!({ "deliverable": d }))["notes"]["drafts"], 3);
    assert_eq!(read(&w, &agent, "deliverables.get", json!({ "deliverable": d }))["notes"]["drafts"], 0);
    assert!(not_found(&w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("seen".into()), ..update(&n1) }))));
    // Not resolved or replied to before it is sent.
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Resolved), ..update(&n1) })), Rejected::Invalid { .. }));
    // Another's drafts are not sent by the agent; it has none of its own.
    assert!(matches!(w.refused(agent.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: None, thread: None, edits_from: None, text: None })), Rejected::Invalid { .. }));
    assert!(not_found(&w.refused(agent.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: Some(vec![n1.clone()]), thread: None, edits_from: None, text: None }))));

    // Two of them sent, then the last: each batch to the deliverable's thread.
    let first = w.ok(human.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: Some(vec![n2.clone(), n1.clone()]), thread: None, edits_from: None, text: None }));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &first.output else { panic!("{:?}", first.output) };
    assert_eq!(batch.notes, [n1.clone(), n2.clone()], "in the order they were written");
    assert_eq!((batch.thread.as_ref(), batch.head_revision.as_ref(), batch.summary.as_str()), (Some(&agent_thread), Some(&r1), "2 notes"));
    assert_eq!(batch.by_kind.get("cells"), Some(&1));
    assert_eq!(batch.by_kind.get("whole"), Some(&1));
    let sent = events_of(&first.events, EventKind::DeliverableNotesSent);
    assert_eq!(sent[0].detail["thread"], agent_thread.as_str());
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: Some(vec![n1.clone()]), thread: None, edits_from: None, text: None })), Rejected::Invalid { .. }));
    let rest = w.ok(human.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: None, thread: None, edits_from: None, text: None }));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(rest) } = &rest.output else { panic!() };
    assert_eq!((rest.notes.clone(), rest.summary.as_str()), (vec![n3.clone()], "1 note"));
    let n1_row = note(&w, &n1);
    assert_eq!((n1_row.batch_state, n1_row.thread.as_ref(), n1_row.sent_at), (NoteBatchState::Sent, Some(&agent_thread), Some(w.now)));
    let seen = read(&w, &agent, "deliverables.notes", json!({ "deliverable": d }));
    assert_eq!(ids(&seen, "notes"), [n1.as_str(), n2.as_str(), n3.as_str()]);

    // The agent replies and resolves; the person reopens. Only its author
    // rewrites a body.
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Fixed in the next revision".into()), ..update(&n1) }));
    let resolved = w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Resolved), ..update(&n1) }));
    assert_eq!(events_of(&resolved.events, EventKind::DeliverableNoteUpdated).len(), 1);
    let row = note(&w, &n1);
    assert_eq!((row.status, row.resolved_by.as_ref(), row.replies.len()), (NoteStatus::Resolved, Some(&agent), 1));
    let open = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "status": "open" }));
    assert_eq!(ids(&open, "notes"), [n2.as_str(), n3.as_str()]);
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Open), ..update(&n1) }));
    let row = note(&w, &n1);
    assert_eq!((row.status, row.resolved_at), (NoteStatus::Open, None));
    assert!(matches!(w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("mine now".into()), ..update(&n1) })), Rejected::NotAllowed { .. }));
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Wrong growth rate (8%, not 12%)".into()), ..update(&n1) }));
    let same = w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Wrong growth rate (8%, not 12%)".into()), ..update(&n1) }));
    assert!(same.events.is_empty(), "nothing new, nothing told");
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(update(&n1))), Rejected::Invalid { .. }));

    // A later revision: the anchor moves a row down; another is lost.
    let r2 = commit(&mut w, agent.clone(), &d, 2);
    let moved = DeliverableSelector::Cells { sheet_id: None, sheet_name: "Q3".into(), range: "C15".into(), value_quote: None };
    let remap = |state, revision: Option<&DeliverableRevisionId>, selector: Option<DeliverableSelector>| NoteRemap { state, revision: revision.cloned(), selector };
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { remap: Some(remap(AnchorRemapState::Mapped, Some(&r2), Some(moved.clone()))), ..update(&n1) }));
    let row = note(&w, &n1);
    assert_eq!((row.remap_state, row.remapped_revision.as_ref(), row.remapped_selector.as_ref(), &row.revision), (AnchorRemapState::Mapped, Some(&r2), Some(&moved), &r1));
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { remap: Some(remap(AnchorRemapState::Orphaned, Some(&r2), None)), ..update(&n3) }));
    assert_eq!(note(&w, &n3).remap_state, AnchorRemapState::Orphaned);
    for bad in [
        remap(AnchorRemapState::Mapped, Some(&r2), None),
        remap(AnchorRemapState::Mapped, Some(&r1), Some(moved.clone())),
        remap(AnchorRemapState::Orphaned, Some(&r2), Some(moved.clone())),
        remap(AnchorRemapState::Ambiguous, None, None),
    ] {
        let refused = w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { remap: Some(bad.clone()), ..update(&n2) }));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad:?}: {refused:?}");
    }
    let on_r1 = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "revision": r1 }));
    assert_eq!(on_r1["notes"].as_array().unwrap().len(), 3);
}

// ----------------------------------------------------------- who sees which

#[test]
fn a_projects_thread_sees_its_own_projects_deliverables_alone() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let mine = World::agent(&w.thread(Some(&p), "Worker"));
    let other = World::agent(&w.thread(Some(&q), "Elsewhere"));
    let outside = World::agent(&w.thread(None, "Home"));
    let d = register(&mut w, Some(&p), "Q3 forecast");
    let loose = register(&mut w, None, "Loose notes");
    commit(&mut w, mine.clone(), &d, 1);

    // Another project's thread: as if it were not there.
    assert!(not_found(&w.refused(other.clone(), Command::DeliverableCommitRevision(commit_args(&d, 2, None, None)))));
    assert!(not_found(&w.refused(other.clone(), note_add(&d, DeliverableSelector::Whole, "x", true))));
    assert!(not_found(&w.refused(other.clone(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(d.clone()), ..Default::default() }))));
    assert!(not_found(&w.refused(other.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true }))));
    assert!(not_found(&w.refused(mine.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: loose.clone(), archived: true }))), "work outside projects is not a project thread's");
    let err = w.store.deliverable_get(&other, &DeliverableGetArgs { deliverable: d.clone() }).unwrap_err();
    assert!(err.to_string().contains("not") || matches!(err, pill_record::StoreError::Refused(_)), "{err}");
    assert!(ids(&read(&w, &other, "deliverables.list", json!({})), "deliverables").is_empty());
    assert_eq!(ids(&read(&w, &mine, "deliverables.list", json!({})), "deliverables"), [d.as_str()]);
    // A thread naming another project is refused before it is looked up,
    // word for word as a project that is not there.
    let named = register_in(&mut w, mine.clone(), Some(&q), "x", artifact()).unwrap_err();
    let ghost = ProjectId::from_ulid(ulid::Ulid::new());
    let missing = register_in(&mut w, mine.clone(), Some(&ghost), "x", artifact()).unwrap_err();
    assert!(not_found(&named), "{named:?}");
    assert_eq!(named.to_string().replace(q.as_str(), "<id>"), missing.to_string().replace(ghost.as_str(), "<id>"));
    // The member sees all; a thread outside projects sees what its reach does.
    assert_eq!(read(&w, &w.member(), "deliverables.list", json!({}))["count"], 2);
    // A thread outside projects that is not the owner's own sees neither
    // a project's deliverable nor the owner's own outside projects.
    let seen_outside = ids(&read(&w, &outside, "deliverables.list", json!({})), "deliverables");
    assert!(seen_outside.is_empty(), "{seen_outside:?}");
    // A routine's run is refused outright.
    let routine = Actor::Routine { routine: RoutineId::from_ulid(ulid::Ulid::new()) };
    assert!(w.send(routine, Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true })).is_err());
}

#[test]
fn a_sealed_projects_deliverables_stay_behind_its_wall() {
    let mut w = World::new();
    let open = w.project("Open");
    let vault_project = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault_project.clone(), compartment: Some(vault) }));
    let sealed = register(&mut w, Some(&vault_project), "Secret plan");
    let outside = World::agent(&w.thread(None, "Home"));
    let open_thread = World::agent(&w.thread(Some(&open), "Open worker"));
    for actor in [outside.clone(), open_thread] {
        assert!(not_found(&w.refused(actor.clone(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(sealed.clone()), ..Default::default() }))));
        let listed = read(&w, &actor, "deliverables.list", json!({}));
        assert!(!ids(&listed, "deliverables").contains(&sealed.to_string()));
    }
    let named = register_in(&mut w, outside, Some(&vault_project), "x", artifact()).unwrap_err();
    assert!(not_found(&named), "a sealed project reads as none: {named:?}");
}

// ------------------------------------------------------- the list, paged

fn page_of(w: &mut World, project: Option<&ProjectId>, thread: Option<&ThreadId>, title: &str, kind: &str) -> String {
    let member = w.member();
    let page: PageId = made(&w.ok(
        member,
        Command::PageCreate(PageCreate {
            retention_sources: Default::default(),
            id: None,
            project: project.cloned(),
            thread: thread.cloned(),
            title: title.into(),
            kind: kind.into(),
            content: None,
            blob: format!("sha256:{}", sha(7)),
            inline: false,
        }),
    ));
    page.to_string()
}

/// Every id a list gives, read on a page at a time to its end, both kinds
/// in the one order; no page is over `limit`, and none is empty.
fn read_through(w: &World, actor: &Actor, args: Value, limit: usize) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..200 {
        let mut asked = args.clone();
        asked["limit"] = json!(limit);
        if let Some(cursor) = &cursor {
            asked["cursor"] = json!(cursor);
        }
        let got = read(w, actor, "deliverables.list", asked);
        let mut rows: Vec<(i64, String)> = Vec::new();
        for list in ["deliverables", "pages"] {
            for row in got[list].as_array().into_iter().flatten() {
                rows.push((row["updated_at"].as_i64().unwrap(), row["id"].as_str().unwrap().to_owned()));
            }
        }
        rows.sort_by(|a, b| b.cmp(a));
        assert!(!rows.is_empty() && rows.len() <= limit, "{got}");
        all.extend(rows.into_iter().map(|(_, id)| id));
        assert_eq!(got["more"] == json!(true), got["next_cursor"].is_string(), "{got}");
        cursor = got["next_cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            return all;
        }
    }
    panic!("the list never ends");
}

#[test]
fn the_list_reads_on_to_its_end_with_pages_in_one_order() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let human = w.member();
    let mut made_in_p: Vec<String> = Vec::new();
    // Three of each at one moment: ties are told apart by id alone.
    for n in 0..5 {
        for _ in 0..3 {
            made_in_p.push(register(&mut w, Some(&p), &format!("Forecast {n}.xlsx")).to_string());
            made_in_p.push(page_of(&mut w, Some(&p), None, &format!("Brief {n}"), "markdown"));
        }
        w.pass(MINUTE);
    }
    let elsewhere = page_of(&mut w, Some(&q), None, "Other brief", "markdown");
    let whole = read(&w, &human, "deliverables.list", json!({ "project": p, "include_pages": true, "limit": 500 }));
    assert_eq!((whole["more"].clone(), whole.get("next_cursor").is_none()), (json!(false), true));
    assert_eq!((whole["deliverables"].as_array().unwrap().len(), whole["pages"].as_array().unwrap().len()), (15, 15));
    let in_one = read_through(&w, &human, json!({ "project": p, "include_pages": true }), 500);
    for limit in [1, 4, 7, 29, 30] {
        assert_eq!(read_through(&w, &human, json!({ "project": p, "include_pages": true }), limit), in_one, "by {limit}");
    }
    let mut sorted = (in_one.clone(), made_in_p.clone());
    sorted.0.sort();
    sorted.1.sort();
    assert_eq!(sorted.0, sorted.1, "each once");
    // Every project's: the newest is the other project's.
    assert_eq!(read_through(&w, &human, json!({ "include_pages": true }), 4)[0], elsewhere);

    // As it was for a caller that asks for none of it: deliverables alone.
    let plain = read(&w, &human, "deliverables.list", json!({ "project": p }));
    assert_eq!((plain["count"].clone(), plain.get("pages")), (json!(15), None));

    // A new version moves a page to the top; what was read below stays put.
    let first = read(&w, &human, "deliverables.list", json!({ "project": p, "include_pages": true, "limit": 4 }));
    let (last, moved) = (in_one.last().unwrap().clone(), in_one.iter().rev().find(|id| id.starts_with("pag_")).unwrap().clone());
    w.ok(human.clone(), Command::PageAddVersion(PageAddVersion { retention_sources: Default::default(), page: moved.parse().unwrap(), content: None, blob: format!("sha256:{}", sha(8)) }));
    let top = read(&w, &human, "deliverables.list", json!({ "project": p, "include_pages": true, "limit": 1 }));
    assert_eq!((top["pages"][0]["id"].clone(), top["pages"][0]["version"].clone()), (json!(moved), json!(2)));
    let next = read(&w, &human, "deliverables.list", json!({ "project": p, "include_pages": true, "limit": 500, "cursor": first["next_cursor"] }));
    assert_eq!(next["deliverables"].as_array().unwrap().len() + next["pages"].as_array().unwrap().len(), 25, "26 less the one that moved up");
    assert!(last == moved || ids(&next, "deliverables").contains(&last));

    let refused = w.store.deliverables_read(&human, "deliverables.list", json!({ "cursor": "nonsense" })).unwrap_err();
    assert!(refused.to_string().contains("is not a cursor"), "{refused}");
}

/// What a refusal quotes of arguments no reader of the caller's own went
/// over is cut, and so is a name that is no read; one given is what says it.
#[test]
fn a_read_refused_for_its_arguments_is_said_short() {
    struct Mine;
    impl ReadArgs for Mine {
        type Error = String;
        fn read<T: serde::de::DeserializeOwned>(&mut self, args: Value) -> Result<T, String> {
            serde_json::from_value(args).map_err(|_| "mine".to_owned())
        }
    }
    let w = World::new();
    let human = w.member();
    let sent = "x\n\u{1b}\u{2028}".repeat(10_000);
    for name in ["deliverables.list", "deliverables.get", "deliverables.revisions", "deliverables.notes", "deliverables.pins"] {
        let args = json!({ "deliverable": sent, "kind": sent, "asks": sent });
        let refused = w.store.deliverables_read(&human, name, args.clone()).unwrap_err().to_string();
        assert!(refused.contains(&format!("the arguments of `{name}`: ")) && refused.chars().count() < 400, "{refused}");
        assert!(!refused.contains(['\n', '\u{1b}', '\u{2028}']), "{refused}");
        let mine = w.store.deliverables_read_with(&human, name, args, &mut Mine).unwrap_err().to_string();
        assert!(mine.ends_with(&format!("the arguments of `{name}`: mine")), "{mine}");
    }
    let none = w.store.deliverables_read(&human, &sent, json!({})).unwrap_err().to_string();
    assert!(none.ends_with("` is not a deliverables read") && none.chars().count() < 400 && !none.contains('\n'), "{none}");
}

#[test]
fn a_search_and_a_kind_reach_past_the_newest() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let old = register(&mut w, Some(&p), "Über Launch PLAN.md").to_string();
    let old_page = page_of(&mut w, Some(&p), None, "Launch plan, first cut", "markdown");
    let web = page_of(&mut w, Some(&p), None, "Launch board", "html");
    w.pass(MINUTE);
    for n in 0..40 {
        register(&mut w, Some(&p), &format!("filler {n}.csv"));
    }
    let look = |args: Value| {
        let got = read(&w, &human, "deliverables.list", args);
        let mut found = ids(&got, "deliverables");
        found.extend(ids(&got, "pages"));
        found.sort();
        found
    };
    let mut both = vec![old.clone(), old_page.clone()];
    both.sort();
    assert_eq!(look(json!({ "include_pages": true, "query": "  plan LAUNCH ", "limit": 5 })), both, "each word, in any order, case aside");
    assert_eq!(look(json!({ "include_pages": true, "query": "über" })), std::slice::from_ref(&old));
    assert!(look(json!({ "include_pages": true, "query": "nothing like it" })).is_empty());
    assert_eq!(look(json!({ "include_pages": true, "query": "  ", "limit": 500 })).len(), 43, "no words, no search");
    assert_eq!(look(json!({ "include_pages": true, "kind": "document" })), both);
    assert_eq!(look(json!({ "include_pages": true, "kind": "page" })), [web], "a web page, as a web file is");
    assert_eq!(look(json!({ "include_pages": true, "kind": "data", "limit": 500 })).len(), 40);
    assert!(look(json!({ "include_pages": true, "kind": "media" })).is_empty());
    // As long as a query may be, trimmed and counted in characters, never bytes; one more is refused.
    let longest = "ü".repeat(DELIVERABLES_QUERY_MAX);
    assert!(look(json!({ "include_pages": true, "query": format!("  {longest}\n") })).is_empty());
    let refused = w.store.deliverables_read(&human, "deliverables.list", json!({ "query": format!("{longest}ü") })).unwrap_err();
    assert!(refused.to_string().contains("500 characters at most"), "{refused}");
    // A page is on no machine and of no outcome.
    let of_outcome = read(&w, &human, "deliverables.list", json!({ "include_pages": true, "outcome": OutcomeId::from_ulid(ulid::Ulid::new()) }));
    assert_eq!((of_outcome["deliverables"].clone(), of_outcome["pages"].clone()), (json!([]), json!([])));
}

#[test]
fn the_list_gives_a_thread_only_the_pages_it_may_read() {
    let mut w = World::new();
    let open = w.project("Open");
    let other = w.project("Other");
    let shut = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: shut.clone(), compartment: Some(vault) }));
    let worker = w.thread(Some(&open), "Worker");
    let outside = World::agent(&w.thread(None, "Home"));
    let mine = page_of(&mut w, Some(&open), Some(&worker), "Mine", "markdown");
    let ours = page_of(&mut w, Some(&open), None, "Ours", "markdown");
    let theirs = page_of(&mut w, Some(&other), None, "Theirs", "markdown");
    let sealed = page_of(&mut w, Some(&shut), None, "Sealed", "markdown");
    let pages = |actor: &Actor, args: Value| {
        let mut found = ids(&read(&w, actor, "deliverables.list", args), "pages");
        found.sort();
        found
    };
    let sorted = |mut all: Vec<String>| {
        all.sort();
        all
    };
    let every = json!({ "include_pages": true });
    assert_eq!(pages(&w.member(), every.clone()), sorted(vec![mine.clone(), ours.clone(), theirs, sealed.clone()]));
    assert_eq!(pages(&World::agent(&worker), every.clone()), sorted(vec![mine.clone(), ours]), "its own project's alone");
    assert_eq!(pages(&World::agent(&worker), json!({ "include_pages": true, "thread": worker })), [mine]);
    // Outside projects: never past the sealed wall, searched for or not.
    assert!(!pages(&outside, every).contains(&sealed));
    assert!(pages(&outside, json!({ "include_pages": true, "query": "sealed" })).is_empty());
}

// ----------------------------------------------------- notices and asks pin

fn raise(w: &mut World, thread: &ThreadId) -> AskId {
    let command: Command = serde_json::from_value(json!({
        "name": "ask.raise",
        "args": {
            "title": "Approve the Q3 forecast?",
            "context": "The forecast agent finished the Q3 forecast spreadsheet. Approving lets it share the file with finance; changes send it back for another pass. I recommend reviewing the cells it changed first.",
            "parts": [{ "kind": "text", "question": "Anything to change?" }]
        }
    }))
    .unwrap();
    made(&w.ok(World::agent(thread), command))
}

#[test]
fn a_notice_and_an_ask_pin_a_revision_and_go_stale_when_the_head_moves() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let elsewhere = register(&mut w, None, "Loose");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let r2 = commit(&mut w, worker.clone(), &d, 2);

    // A notice the worker posts, pinned at the head and compared to rev 1.
    let notice: NoticeId = made(&w.ok(worker.clone(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Q3 forecast updated".into(), key: None, project: Some(p.clone()), thread: None, supersedes: Vec::new() })));
    let pinned = w.ok(
        worker.clone(),
        Command::DeliverablePinRefs(DeliverablePinRefs {
            notice: Some(notice.clone()),
            ask: None,
            deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: None, compare_from: Some(r1.clone()), title: Some("  Q3  ".into()), summary: Some(" ".into()) }],
        }),
    );
    assert_eq!(events_of(&pinned.events, EventKind::DeliverablePinned).len(), 1);
    let read_notice = read(&w, &human, "deliverables.pins", json!({ "notice": notice }));
    assert_eq!(read_notice["deliverables"][0]["revision"], r2.as_str(), "the head when pinned");
    assert_eq!(read_notice["deliverables"][0]["compare_from"], r1.as_str());
    assert_eq!(read_notice["deliverables"][0]["title"], "Q3");
    assert!(read_notice["deliverables"][0].get("summary").is_none());
    assert_eq!((read_notice["stale"].as_bool(), read_notice["opens_focus"].as_bool()), (Some(false), Some(true)), "a notice with a deliverable opens as a page");
    // The notice row carries no pins of its own: only how many, and when.
    let row = w.store.find::<Notice>(notice.as_str()).unwrap().unwrap();
    assert_eq!(serde_json::to_value(&row).unwrap().get("deliverables"), None);
    assert_eq!(row.pinned_deliverables_count, 1);
    // Pins are of its own project; never another's notice.
    let foreign = w.refused(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![DeliverableRefBlock { deliverable: elsewhere, revision: None, compare_from: None, title: None, summary: None }] }));
    assert!(not_found(&foreign) || matches!(foreign, Rejected::Invalid { .. }), "{foreign:?}");
    let someone = World::agent(&w.thread(Some(&p), "Someone else"));
    let not_theirs = w.refused(someone, Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: Vec::new() }));
    assert!(matches!(not_theirs, Rejected::NotAllowed { .. }), "{not_theirs:?}");

    // An ask the worker raises, pinned at rev 2.
    let ask = raise(&mut w, &worker_thread);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(r2.clone()), compare_from: None, title: None, summary: None }] }));
    let fresh = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!((fresh["stale"].as_bool(), fresh["deliverables"][0]["is_stale"].as_bool()), (Some(false), Some(false)));
    assert_eq!(fresh["deliverables"][0]["head_revision"], r2.as_str());

    // A newer committed revision lands: both go stale (the approval guard).
    let r3 = commit(&mut w, worker.clone(), &d, 3);
    let stale = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!((stale["stale"].as_bool(), stale["deliverables"][0]["head_revision"].as_str()), (Some(true), Some(r3.as_str())));
    assert_eq!(read(&w, &human, "deliverables.pins", json!({ "notice": notice }))["stale"], true);
    // A proposal does not move the head: nothing goes stale of it.
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: None, compare_from: None, title: None, summary: None }] }));
    propose(&mut w, worker.clone(), &d, 4);
    assert_eq!(read(&w, &human, "deliverables.pins", json!({ "ask": ask }))["stale"], false);

    // Nothing pinned, not there, and kept from the caller read alike.
    let ghost = AskId::from_ulid(ulid::Ulid::new());
    assert_eq!(read(&w, &human, "deliverables.pins", json!({ "ask": ghost }))["deliverables"], json!([]));
    let other_project = w.project("Legal");
    let stranger = World::agent(&w.thread(Some(&other_project), "Stranger"));
    assert_eq!(read(&w, &stranger, "deliverables.pins", json!({ "ask": ask }))["deliverables"], json!([]));
}

/// A pin writes its ask's or notice's row too (`pinned_deliverables_count`,
/// `pins_rev`), so sync pushes it to a client that has it open; unpinning
/// sets the count back to zero and still moves `pins_rev`. The count is
/// always written, zero too, so a client tells a known zero from a row an
/// older hub wrote (none at all).
#[test]
fn a_pin_counts_on_its_ask_and_notice_and_moves_their_pins_rev() {
    let mut w = World::new();
    let p = w.project("Finance");
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let e = register(&mut w, Some(&p), "Q3 notes.md");
    commit(&mut w, worker.clone(), &d, 1);
    commit(&mut w, worker.clone(), &e, 2);
    let block = |id: &DeliverableId| DeliverableRefBlock { deliverable: id.clone(), revision: None, compare_from: None, title: None, summary: None };

    // An ask: nothing pinned is a written zero (a known 0 to a client), and no pins' revision yet.
    let ask = raise(&mut w, &worker_thread);
    let before = w.ask(&ask);
    assert_eq!((before.pinned_deliverables_count, before.pins_rev), (0, Revision::ZERO));
    let body = serde_json::to_value(&before).unwrap();
    assert_eq!(body.get("pinned_deliverables_count"), Some(&json!(0)), "{body}");
    assert!(body.get("pins_rev").is_none(), "{body}");

    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![block(&d), block(&e)] }));
    let after = w.ask(&ask);
    assert_eq!(after.pinned_deliverables_count, 2);
    assert!(after.pins_rev > before.rev, "{:?} after {:?}", after.pins_rev, before.rev);
    assert_eq!(after.rev, after.pins_rev, "written with the pin, so sync pushes the row");

    // Unpinned: back to zero, and the pins' revision moves on.
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: Vec::new() }));
    let unpinned = w.ask(&ask);
    assert_eq!(unpinned.pinned_deliverables_count, 0);
    assert!(unpinned.pins_rev > after.pins_rev);
    let body = serde_json::to_value(&unpinned).unwrap();
    assert_eq!(body.get("pinned_deliverables_count"), Some(&json!(0)), "zero is written: {body}");
    assert_eq!(body["pins_rev"], json!(unpinned.pins_rev.0));

    // A notice alike.
    let notice: NoticeId = made(&w.ok(worker.clone(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Q3 forecast updated".into(), key: None, project: Some(p.clone()), thread: None, supersedes: Vec::new() })));
    let posted = w.store.find::<Notice>(notice.as_str()).unwrap().unwrap();
    assert_eq!((posted.pinned_deliverables_count, posted.pins_rev), (0, Revision::ZERO));
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![block(&d)] }));
    let row = w.store.find::<Notice>(notice.as_str()).unwrap().unwrap();
    assert_eq!(row.pinned_deliverables_count, 1);
    assert!(row.pins_rev > posted.rev);
    assert_eq!(row.rev, row.pins_rev);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: Vec::new() }));
    let cleared = w.store.find::<Notice>(notice.as_str()).unwrap().unwrap();
    assert_eq!(cleared.pinned_deliverables_count, 0);
    assert!(cleared.pins_rev > row.pins_rev);
}

fn block(id: &DeliverableId) -> DeliverableRefBlock {
    DeliverableRefBlock { deliverable: id.clone(), revision: None, compare_from: None, title: None, summary: None }
}

fn asking(title: &str, deliverables: Vec<DeliverableRefBlock>) -> Command {
    let mut command: Command = serde_json::from_value(json!({
        "name": "ask.raise",
        "args": {
            "title": title,
            "context": "The forecast agent finished the Q3 forecast spreadsheet. Approving lets it share the file with finance; changes send it back for another pass.",
            "parts": [{ "kind": "text", "question": "Anything to change?" }]
        }
    }))
    .unwrap();
    let Command::AskRaise(raise) = &mut command else { panic!("ask.raise") };
    raise.deliverables = deliverables;
    command
}

fn posting(text: &str, project: Option<&ProjectId>, thread: Option<&ThreadId>, supersedes: Vec<NoticeId>, deliverables: Vec<DeliverableRefBlock>) -> Command {
    Command::NoticePost(NoticePost { deliverables, links: Vec::new(), id: None, text: text.into(), key: None, project: project.cloned(), thread: thread.cloned(), supersedes })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not an ask raised: {other:?}"),
    }
}

fn pinned_on(w: &World, subject: PinSubject) -> Option<DeliverablePin> {
    w.store.find::<DeliverablePin>(&subject.key()).unwrap()
}

/// An ask raised, or a notice posted, with its `deliverables` is one step:
/// the row says how many from its first write, its pin is there beside it,
/// at the same revision, and both events are of that step. So no client is
/// ever sent it without its files.
#[test]
fn an_ask_and_a_notice_arrive_with_their_deliverables_in_one_step() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let e = register(&mut w, Some(&p), "Q3 notes.md");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let r2 = commit(&mut w, worker.clone(), &d, 2);
    let proposed = propose(&mut w, worker.clone(), &e, 3);

    // The head, compared from the round before; and one with no head, at its newest proposal.
    let compared = DeliverableRefBlock { compare_from: Some(r1.clone()), title: Some("  Q3  ".into()), summary: Some(" ".into()), ..block(&d) };
    let applied = w.ok(worker.clone(), asking("Approve the Q3 forecast?", vec![compared, block(&e)]));
    let ask = raised(&applied);
    assert_eq!((ask.pinned_deliverables_count, ask.pins_rev), (2, ask.rev));
    assert_eq!(ask, w.ask(&ask.id), "answered as it is kept");
    assert_eq!((events_of(&applied.events, EventKind::AskRaised).len(), events_of(&applied.events, EventKind::DeliverablePinned).len()), (1, 1));
    let pin = pinned_on(&w, PinSubject::Ask { ask: ask.id.clone() }).expect("its pin");
    assert_eq!((pin.rev, pin.created_rev, &pin.project, &pin.pinned_by), (ask.rev, ask.rev, &Some(p.clone()), &worker));
    let shown: Vec<_> = pin.deliverables.iter().map(|b| (b.deliverable.clone(), b.revision.clone(), b.compare_from.clone(), b.title.as_deref(), b.summary.as_deref())).collect();
    assert_eq!(shown, vec![(d.clone(), Some(r2.clone()), Some(r1.clone()), Some("Q3"), None), (e.clone(), Some(proposed), None, None, None)]);

    // A notice naming its project, and one placed by its thread alone.
    for (project, thread) in [(Some(&p), None), (None, Some(&worker_thread))] {
        let applied = w.ok(worker.clone(), posting("Q3 forecast updated", project, thread, Vec::new(), vec![block(&d)]));
        let row = w.store.find::<Notice>(made::<NoticeId>(&applied).as_str()).unwrap().unwrap();
        assert_eq!((row.pinned_deliverables_count, row.pins_rev, row.created_rev), (1, row.rev, row.rev));
        assert_eq!((events_of(&applied.events, EventKind::NoticePosted).len(), events_of(&applied.events, EventKind::DeliverablePinned).len()), (1, 1));
        let pin = pinned_on(&w, PinSubject::Notice { notice: row.id.clone() }).expect("its pin");
        assert_eq!((pin.rev, &pin.project), (row.rev, &Some(p.clone())), "its thread's project when it names none");
        let read = read(&w, &human, "deliverables.pins", json!({ "notice": row.id }));
        assert_eq!((read["deliverables"][0]["revision"].as_str(), read["opens_focus"].as_bool()), (Some(r2.as_str()), Some(true)));
    }

    // None brought: as before, no pin and a known zero.
    let applied = w.ok(worker.clone(), asking("Anything else?", Vec::new()));
    let bare = raised(&applied);
    assert_eq!((bare.pinned_deliverables_count, bare.pins_rev), (0, Revision::ZERO));
    assert!(pinned_on(&w, PinSubject::Ask { ask: bare.id.clone() }).is_none() && events_of(&applied.events, EventKind::DeliverablePinned).is_empty());

    // A later version is still pinned with `deliverable.pin`.
    let r4 = commit(&mut w, worker.clone(), &d, 4);
    w.ok(worker, Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.id.clone()), deliverables: vec![block(&d)] }));
    let after = w.ask(&ask.id);
    assert_eq!((after.pinned_deliverables_count, after.pins_rev), (1, after.rev));
    assert!(after.pins_rev > ask.pins_rev);
    assert_eq!(pinned_on(&w, PinSubject::Ask { ask: ask.id }).unwrap().deliverables[0].revision, Some(r4));
}

/// A project's thread that posts a notice naming no project posts it in its
/// own, and so are the deliverables it brings: what `deliverable.pin` would
/// take on it once posted, and nothing of another project's or of none.
#[test]
fn a_notice_naming_no_project_brings_its_posters_projects_deliverables() {
    let mut w = World::new();
    let p = w.project("Finance");
    let legal = w.project("Legal");
    let worker = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let theirs = register(&mut w, Some(&legal), "Contract.docx");
    let loose = register(&mut w, None, "Scratch.md");
    for (n, file) in [&d, &theirs, &loose].into_iter().enumerate() {
        commit(&mut w, human.clone(), file, n as u8 + 1);
    }

    let applied = w.ok(worker.clone(), posting("Q3 forecast updated", None, None, Vec::new(), vec![block(&d)]));
    let row = w.store.find::<Notice>(made::<NoticeId>(&applied).as_str()).unwrap().unwrap();
    assert_eq!((&row.project, row.pinned_deliverables_count), (&Some(p), 1));
    let subject = PinSubject::Notice { notice: row.id.clone() };
    assert_eq!(pinned_on(&w, subject.clone()).expect("its pin").project, row.project, "one project, the notice's and its pins'");
    // Pinned again on it: the same project still.
    let again = |file: &DeliverableId| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(row.id.clone()), ask: None, deliverables: vec![block(file)] });
    w.ok(worker.clone(), again(&d));
    assert_eq!(pinned_on(&w, subject).unwrap().project, row.project);
    // One of another project, or of none, goes neither way.
    let notices = w.store.all::<Notice>().unwrap().len();
    for other in [&theirs, &loose] {
        let posted = w.refused(worker.clone(), posting("Another file", None, None, Vec::new(), vec![block(other)]));
        assert_eq!(posted, w.refused(worker.clone(), again(other)), "as `deliverable.pin`");
    }
    assert_eq!(w.store.all::<Notice>().unwrap().len(), notices, "nothing was posted");
}

/// A notice in no project, posted by a thread outside projects about a
/// project's thread, pins that project's deliverables and no others: its
/// pins go by the thread it is about, though lists file it by its poster.
#[test]
fn a_notice_in_no_project_pins_the_deliverables_of_the_thread_it_is_about() {
    let mut w = World::new();
    let p = w.project("Finance");
    let legal = w.project("Legal");
    let about = w.thread(Some(&p), "Forecast agent");
    let poster = World::agent(&w.thread(None, "Errands"));
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let theirs = register(&mut w, Some(&legal), "Contract.docx");
    let loose = register(&mut w, None, "Scratch.md");
    for (n, file) in [&d, &theirs, &loose].into_iter().enumerate() {
        commit(&mut w, human.clone(), file, n as u8 + 1);
    }

    let notice: NoticeId = made(&w.ok(poster, posting("The forecast is done", None, Some(&about), Vec::new(), Vec::new())));
    assert_eq!(w.store.find::<Notice>(notice.as_str()).unwrap().unwrap().project, None, "the premise: in no project");
    let pin = |file: &DeliverableId| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![block(file)] });
    // One of no project, as its poster is, is refused as another project's is.
    for file in [&theirs, &loose] {
        let refused = w.refused(human.clone(), pin(file));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("deliverables of its own project alone")), "{refused:?}");
    }
    w.ok(human, pin(&d));
    assert_eq!(pinned_on(&w, PinSubject::Notice { notice }).expect("its pin").project, Some(p));
}

/// A helper outside projects sees no project's deliverable, its parent's
/// neither, so a notice of its bringing one is refused as not there. Its own
/// file, of no project, it still delivers: that notice is in none. With no
/// files, its notice is in its parent's project, where the member pins that
/// project's alone.
#[test]
fn a_projectless_helpers_notice_brings_its_own_files_and_never_its_parents_projects() {
    let mut w = World::new();
    let p = w.project("Finance");
    let legal = w.project("Legal");
    let parent = w.thread(Some(&p), "Forecast agent");
    let mut create = new_thread(None, "Check the numbers");
    create.parent = Some(ThreadParent { thread: parent, parent_as: ParentAs::Helper });
    let helper = World::agent(&made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(create))));
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let theirs = register(&mut w, Some(&legal), "Contract.docx");
    for (n, file) in [&d, &theirs].into_iter().enumerate() {
        commit(&mut w, human.clone(), file, n as u8 + 1);
    }
    let own = registered_by(&mut w, helper.clone());
    let again = |notice: &NoticeId, file: &DeliverableId| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![block(file)] });
    let count = |w: &World| (w.store.all::<Notice>().unwrap().len(), w.store.all::<DeliverablePin>().unwrap().len());

    // Its own file: in no project, as the file is, and pinned again there.
    let applied = w.ok(helper.clone(), posting("The numbers add up", None, None, Vec::new(), vec![block(&own)]));
    let row = w.store.find::<Notice>(made::<NoticeId>(&applied).as_str()).unwrap().unwrap();
    assert_eq!((&row.project, row.pinned_deliverables_count), (&None, 1));
    w.ok(helper.clone(), again(&row.id, &own));
    let pin = pinned_on(&w, PinSubject::Notice { notice: row.id.clone() }).expect("its pin");
    assert_eq!((&pin.project, &pin.deliverables[0].deliverable), (&None, &own));

    // Its parent's project's, or another's: not there, for a post or a pin.
    let before = count(&w);
    for file in [&d, &theirs] {
        let posted = w.refused(helper.clone(), posting("Q3 forecast updated", None, None, Vec::new(), vec![block(file)]));
        assert!(not_found(&posted), "{posted:?}");
        assert_eq!(posted, w.refused(helper.clone(), again(&row.id, file)), "as `deliverable.pin`");
    }
    assert_eq!(count(&w), before, "nothing was posted or pinned");

    // With none, in its parent's project: the member pins that project's on it, and no other's.
    let plain: NoticeId = made(&w.ok(helper, posting("Nothing to change", None, None, Vec::new(), Vec::new())));
    assert_eq!(w.store.find::<Notice>(plain.as_str()).unwrap().unwrap().project, Some(p.clone()));
    w.ok(human.clone(), again(&plain, &d));
    assert_eq!(pinned_on(&w, PinSubject::Notice { notice: plain.clone() }).expect("its pin").project, Some(p));
    for file in [&theirs, &own] {
        let refused = w.refused(human.clone(), again(&plain, file));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("deliverables of its own project alone")), "{refused:?}");
    }
}

/// A helper outside projects that posts a plain notice, then pins its own
/// file on it, ends where bringing the file would have put it: the notice
/// and its pin in no project. Its own files alone do this, by itself alone,
/// and never on a notice whose project it named, one about a project's
/// thread, or one the member already pinned that project's files on.
#[test]
fn a_projectless_helpers_own_file_pinned_later_takes_its_plain_notice_out_of_the_project() {
    let mut w = World::new();
    let p = w.project("Finance");
    let parent = w.thread(Some(&p), "Forecast agent");
    let mut helper = || {
        let mut create = new_thread(None, "Check the numbers");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        World::agent(&made::<ThreadId>(&w.ok(w.member(), Command::ThreadCreate(create))))
    };
    let (helper, sibling) = (helper(), helper());
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    commit(&mut w, human.clone(), &d, 7);
    let own = registered_by(&mut w, helper.clone());
    let pin = |notice: &NoticeId, files: &[&DeliverableId]| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: files.iter().map(|f| block(f)).collect() });
    let project_of = |w: &World, notice: &NoticeId| w.store.find::<Notice>(notice.as_str()).unwrap().unwrap().project;
    let post = |w: &mut World, project: Option<&ProjectId>, thread: Option<&ThreadId>| made::<NoticeId>(&w.ok(helper.clone(), posting("Nothing to change", project, thread, Vec::new(), Vec::new())));
    let elsewhere = |refused: &Rejected| matches!(refused, Rejected::Invalid { reason } if reason.contains("deliverables of its own project alone"));

    let plain = post(&mut w, None, None);
    assert_eq!(project_of(&w, &plain), Some(p.clone()));
    // Not by another helper, nor by its parent; not with its parent's
    // project's file among them; and taking every pin off moves nothing.
    assert!(matches!(w.refused(sibling, pin(&plain, &[&own])), Rejected::NotAllowed { .. }));
    assert!(not_found(&w.refused(helper.clone(), pin(&plain, &[&own, &d]))));
    assert!(elsewhere(&w.refused(human.clone(), pin(&plain, &[&own]))));
    w.ok(helper.clone(), pin(&plain, &[]));
    assert_eq!(project_of(&w, &plain), Some(p.clone()));
    // Its own: both in no project, and pinned again there.
    for _ in 0..2 {
        w.ok(helper.clone(), pin(&plain, &[&own]));
        let row = w.store.find::<Notice>(plain.as_str()).unwrap().unwrap();
        assert_eq!((&row.project, row.pinned_deliverables_count, row.pins_rev), (&None, 1, row.rev));
        let kept = pinned_on(&w, PinSubject::Notice { notice: plain.clone() }).expect("its pin");
        assert_eq!((&kept.project, &kept.deliverables[0].deliverable), (&None, &own));
    }

    // Its project named, or about a thread of the project: it stays.
    for (project, thread) in [(Some(&p), None), (None, Some(&parent))] {
        let notice = post(&mut w, project, thread);
        assert!(elsewhere(&w.refused(helper.clone(), pin(&notice, &[&own]))));
        assert_eq!(project_of(&w, &notice), Some(p.clone()));
    }

    // The member's pin of the project's file is never replaced by it.
    let pinned = post(&mut w, None, None);
    w.ok(human, pin(&pinned, &[&d]));
    assert!(elsewhere(&w.refused(helper, pin(&pinned, &[&own]))));
    assert_eq!(project_of(&w, &pinned), Some(p));
    assert_eq!(pinned_on(&w, PinSubject::Notice { notice: pinned }).expect("the member's").deliverables[0].deliverable, d);
}

/// What a helper's plain notice is about, and where the helper is now, are
/// told as it pins. About a thread of no project (itself), the notice
/// leaves the project. About one that is gone, it stays: a check-in of the
/// project the hub swept, whose notices the helper still sees, or a thread
/// the member removed. Nor does a helper since moved into a project take it
/// out.
#[test]
fn a_helpers_plain_notice_stays_when_its_thread_is_gone_or_the_helper_is_in_a_project() {
    let keep = CheckInRetention { idle_grace: None, kept_for: Some(1), kept_most: None, at_most: 25 };
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_check_in_sweep_ms(0).with_check_in_retention(keep));
    let p = w.project("Finance");
    let parent = w.thread(Some(&p), "Forecast agent");
    let mut create = new_thread(None, "Check the numbers");
    create.parent = Some(ThreadParent { thread: parent, parent_as: ParentAs::Helper });
    let thread: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let helper = World::agent(&thread);
    let own = registered_by(&mut w, helper.clone());
    let mut create = new_thread(Some(&p), "Check-in");
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: None });
    let worker: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    let old = w.thread(Some(&p), "Old notes");

    let pin = |notice: &NoticeId| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![block(&own)] });
    let row = |w: &World, notice: &NoticeId| w.store.find::<Notice>(notice.as_str()).unwrap().unwrap();
    let leaves = |w: &World, notice: &NoticeId| w.store.notice_pin_leaves_project(&helper, &row(w, notice), &[block(&own)]).unwrap();
    let elsewhere = |refused: &Rejected| matches!(refused, Rejected::Invalid { reason } if reason.contains("deliverables of its own project alone"));
    let [on_itself, on_worker, on_old, on_none] = [Some(&thread), Some(&worker), Some(&old), None].map(|about| made::<NoticeId>(&w.ok(helper.clone(), posting("Nothing to change", None, about, Vec::new(), Vec::new()))));
    for notice in [&on_itself, &on_worker, &on_old, &on_none] {
        assert_eq!(row(&w, notice).project, Some(p.clone()), "the premise");
    }

    assert!(leaves(&w, &on_itself));
    w.ok(helper.clone(), pin(&on_itself));
    let left = row(&w, &on_itself);
    assert_eq!((&left.project, &left.thread, left.pinned_deliverables_count), (&None, &Some(thread.clone()), 1));
    assert_eq!(pinned_on(&w, PinSubject::Notice { notice: on_itself }).expect("its pin").project, None);

    // Both gone: the swept check-in's notice is still the helper's to pin
    // on, held to the project; the removed thread's is no notice to it.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    w.ok(w.member(), Command::ThreadRemove(ThreadRemove { thread: old.clone(), only_if_empty: false }));
    w.pass(10);
    w.tick();
    for gone in [&worker, &old] {
        assert!(w.store.find::<Thread>(gone.as_str()).unwrap().is_none(), "the premise: {gone} is gone");
    }
    assert!(!leaves(&w, &on_worker) && !leaves(&w, &on_old));
    assert!(elsewhere(&w.refused(helper.clone(), pin(&on_worker))));
    assert!(not_found(&w.refused(helper.clone(), pin(&on_old))));

    // Moved into a project, its file still of none.
    assert!(leaves(&w, &on_none));
    let q = w.project("Audit");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread, project: Some(q) }));
    assert_eq!(w.store.find::<Deliverable>(own.as_str()).unwrap().unwrap().project, None, "the premise");
    assert!(!leaves(&w, &on_none));
    w.refused(helper.clone(), pin(&on_none));
    for notice in [&on_worker, &on_old, &on_none] {
        assert_eq!(row(&w, notice).project, Some(p.clone()));
        assert!(pinned_on(&w, PinSubject::Notice { notice: notice.clone() }).is_none());
    }
}

/// One deliverable that may not be pinned refuses the whole ask or notice,
/// for each reason `deliverable.pin` refuses it: no ask, no notice, no pin,
/// nothing superseded withdrawn, and no Hive told or thread opened.
#[test]
fn a_deliverable_that_may_not_be_pinned_refuses_the_whole_ask_or_notice() {
    let mut w = World::new();
    let p = w.project("Finance");
    let legal = w.project("Legal");
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let theirs = register(&mut w, Some(&legal), "Contract.docx");
    let r1 = commit(&mut w, human.clone(), &d, 1);
    let their_r1 = commit(&mut w, human.clone(), &theirs, 2);
    let old: NoticeId = made(&w.ok(worker.clone(), posting("Q3 forecast started", Some(&p), None, Vec::new(), Vec::new())));
    // The premise: an ask of this worker's does tell its Hive.
    let told = raised(&w.ok(worker.clone(), asking("Which quarter?", vec![block(&d)])));
    assert!(told.for_hive.is_some(), "{told:?}");

    let many: Vec<DeliverableRefBlock> = (0..=DELIVERABLE_REFS_MOST).map(|n| block(&register(&mut w, Some(&p), &format!("File {n}.md")))).collect();
    let ghost = DeliverableId::from_ulid(ulid::Ulid::new());
    let bad: Vec<(&str, Vec<DeliverableRefBlock>)> = vec![
        ("not there", vec![block(&d), block(&ghost)]),
        ("another project's, unseen", vec![block(&d), block(&theirs)]),
        ("named twice", vec![block(&d), block(&d)]),
        ("more than twelve", many),
        ("another file's revision", vec![DeliverableRefBlock { revision: Some(their_r1), ..block(&d) }]),
        ("compared with itself", vec![DeliverableRefBlock { compare_from: Some(r1.clone()), ..block(&d) }]),
        ("a title too long", vec![DeliverableRefBlock { title: Some("x".repeat(5000)), ..block(&d) }]),
    ];
    let count = |w: &World| {
        (
            w.store.all::<Ask>().unwrap().len(),
            w.store.all::<Notice>().unwrap().into_iter().map(|n| (n.id, n.past)).collect::<Vec<_>>(),
            w.store.all::<DeliverablePin>().unwrap().len(),
            w.store.all::<Thread>().unwrap().len(),
            w.store.all::<Wake>().unwrap().len(),
        )
    };
    let before = count(&w);
    for (why, deliverables) in bad {
        let ask = w.refused(worker.clone(), asking("Approve the Q3 forecast?", deliverables.clone()));
        let notice = w.refused(worker.clone(), posting("Q3 forecast updated", Some(&p), None, vec![old.clone()], deliverables.clone()));
        assert_eq!(ask, notice, "{why}: one rule for both");
        assert!(not_found(&ask) || matches!(ask, Rejected::Invalid { .. }), "{why}: {ask:?}");
        // The very words a pin made after is refused with.
        let after = w.refused(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(old.clone()), ask: None, deliverables }));
        assert_eq!(after, notice, "{why}: as `deliverable.pin`");
        assert_eq!(count(&w), before, "{why}: nothing kept, withdrawn, told or opened");
    }
    // One of another project is refused though the member sees it.
    let refused = w.refused(human, posting("Q3 forecast updated", Some(&p), None, vec![old.clone()], vec![block(&theirs)]));
    assert!(matches!(&refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(count(&w), before);

    // The same notice with what may be pinned goes, and takes the old one away.
    w.ok(worker, posting("Q3 forecast updated", Some(&p), None, vec![old.clone()], vec![block(&d)]));
    assert!(w.store.find::<Notice>(old.as_str()).unwrap().unwrap().past);
}

/// Every deliverable of another project a pin names is said at once, in the
/// order sent, five at most and how many more, by id alone. One the caller
/// does not see is never among them: beside those it does, it still reads
/// as not there, word for word as one that never was. Nothing is pinned.
#[test]
fn a_refused_pin_names_each_deliverable_of_another_project() {
    let mut w = World::new();
    let p = w.project("Finance");
    let legal = w.project("Legal affairs");
    let worker = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let human = w.member();
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let theirs: Vec<DeliverableId> = (0..7).map(|n| register(&mut w, Some(&legal), &format!("Contract {n}.docx"))).collect();
    let notice: NoticeId = made(&w.ok(worker.clone(), posting("Q3 forecast started", Some(&p), None, Vec::new(), Vec::new())));
    let pin = |files: &[&DeliverableId]| Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: files.iter().map(|file| block(file)).collect() });
    let said = |ids: &[&DeliverableId], more: &str| format!("{}{more}: a notice or an ask pins deliverables of its own project alone", ids.iter().map(|id| id.as_str()).collect::<Vec<_>>().join(", "));
    let t: Vec<&DeliverableId> = theirs.iter().collect();

    for (sent, wanted) in [
        (vec![t[0]], said(&t[..1], "")),
        (vec![t[1], &d, t[0]], said(&[t[1], t[0]], "")),
        (t[..5].to_vec(), said(&t[..5], "")),
        ([&[&d][..], &t[..6]].concat(), said(&t[..5], " +1 more")),
        (t.clone(), said(&t[..5], " +2 more")),
    ] {
        let refused = w.refused(human.clone(), pin(&sent));
        assert!(matches!(&refused, Rejected::Invalid { reason } if *reason == wanted), "{refused:?}, not `{wanted}`");
        assert!(!refused.to_string().contains("Legal") && !refused.to_string().contains(legal.as_str()), "{refused}");
        assert!(w.store.all::<DeliverablePin>().unwrap().is_empty(), "nothing is pinned, the project's own neither");
    }

    // The worker sees none of the other project's: each reads as one that
    // never was, wherever it stands.
    let ghost = DeliverableId::from_ulid(ulid::Ulid::new());
    let as_one = |refused: &Rejected, id: &DeliverableId| format!("{refused} | {refused:?}").replace(id.as_str(), "<id>");
    for (kept, missing) in [(vec![t[0]], vec![&ghost]), (vec![&d, t[0]], vec![&d, &ghost])] {
        let (kept, missing) = (w.refused(worker.clone(), pin(&kept)), w.refused(worker.clone(), pin(&missing)));
        assert!(not_found(&kept), "{kept:?}");
        assert_eq!(as_one(&kept, t[0]), as_one(&missing, &ghost));
    }
    // One not there beside another project's the caller sees: not there.
    for sent in [vec![t[0], &ghost], vec![&ghost, t[0]]] {
        let refused = w.refused(human.clone(), pin(&sent));
        assert!(not_found(&refused) && !refused.to_string().contains(t[0].as_str()), "{refused:?}");
    }
    assert!(w.store.all::<DeliverablePin>().unwrap().is_empty());
}

/// A repeat of a notice's key is still dropped before its deliverables are
/// read, so a retry whose file has gone since is no error.
#[test]
fn a_repeated_notice_is_skipped_whatever_it_brings() {
    let mut w = World::new();
    let p = w.project("Finance");
    let worker = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let keyed = |deliverables: Vec<DeliverableRefBlock>| {
        let Command::NoticePost(post) = posting("Q3 forecast updated", Some(&p), None, Vec::new(), deliverables) else { panic!() };
        Command::NoticePost(NoticePost { key: Some("q3".into()), ..post })
    };
    w.ok(worker.clone(), keyed(vec![block(&d)]));
    let again = w.ok(worker, keyed(vec![block(&DeliverableId::from_ulid(ulid::Ulid::new()))]));
    assert!(matches!(again.output, Output::Skipped { .. }) && again.events.is_empty(), "{again:?}");
}

/// An answer taken at the ask's revision read before its files were pinned
/// is never refused as rewritten: the pin moves the ask's `rev` and
/// `pins_rev`, but `expect_rev` reads the part's own `updated_rev`.
#[test]
fn an_answer_read_before_a_pin_still_goes_through() {
    let mut w = World::new();
    let human = w.member();
    let worker_thread = w.thread(None, "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = registered_by(&mut w, worker.clone());
    let ask = raise_approval(&mut w, &worker_thread);
    assert!(w.ask(&ask).for_hive.is_none(), "the premise: the member's ask");
    let read_at = w.ask(&ask).rev;

    pin_on(&mut w, worker.clone(), &ask, &[&d]);
    let pinned = w.ask(&ask);
    assert!(pinned.rev > read_at && pinned.pins_rev > read_at, "the pin wrote the ask");

    let Command::AskAnswer(mut answer) = answer_through(&ask, AnswerValue::Yes, "the app") else { unreachable!() };
    answer.expect_rev = Some(read_at);
    w.ok(human.clone(), Command::AskAnswer(answer));
    let answered = w.ask(&ask);
    assert!(answered.parts[0].answer.is_some(), "answered: {:?}", answered.parts[0]);
    assert_eq!(answered.pinned_deliverables_count, 1, "the answer keeps the pin's count");
}

/// `itm_01MA9RE2XA766HZFEBTYJJM6ME` #4: an ask raised to Hive has its
/// review said by whoever may answer it, as `ask.answer` and `ask.escalate`
/// read it: the Hive thread it was raised to or any other Hive thread of
/// its project. Never the worker that asked, another worker, another
/// project's Hive, nor a Hive thread once the ask is the member's.
#[test]
fn any_hive_thread_of_the_asks_project_says_its_review() {
    let mut w = World::new();
    let p = w.project("Finance");
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let sibling = World::agent(&w.thread(Some(&p), "Budget agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let pin = |ask: &AskId| Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(r1.clone()), compare_from: None, title: None, summary: None }] });
    let review = |ask: &AskId| Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: Vec::new(), return_edits: false });
    let pinned_ask = |w: &mut World| -> AskId {
        let ask = raise(w, &worker_thread);
        w.ok(worker.clone(), pin(&ask));
        ask
    };
    let ask = pinned_ask(&mut w);
    let hive = w.ask(&ask).for_hive.clone().expect("raised to Hive");
    let coordinator = w.discussion(&p, "Coordinator");
    assert_ne!(coordinator, hive, "another Hive thread of the project");
    let legal = w.project("Legal");
    let legal_hive = w.hive(&legal);

    // Refused: the worker that asked, another worker, another project's Hive.
    for (who, by) in [("the worker that asked", worker.clone()), ("another worker", sibling.clone())] {
        let refused = w.refused(by, review(&ask));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}: {refused:?}");
    }
    let refused = w.refused(World::agent(&legal_hive), review(&ask));
    assert!(matches!(refused, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "another project's Hive: {refused:?}");

    // Another Hive thread of the ask's project says it, as it may answer it.
    let reviewed = w.ok(World::agent(&coordinator), review(&ask));
    assert_eq!(events_of(&reviewed.events, EventKind::DeliverableReviewAnswered).len(), 1);
    // And the Hive thread it was raised to, as before.
    let second = pinned_ask(&mut w);
    assert_eq!(w.ask(&second).for_hive.as_ref(), Some(&hive));
    w.ok(World::agent(&hive), review(&second));

    // Passed on to the member, it is the member's: no Hive thread says it.
    let members = pinned_ask(&mut w);
    w.ok(World::agent(&hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: members.clone(), to: None, note: "The member signs off.".into() }));
    assert_eq!(w.ask(&members).for_hive, None);
    for (who, by) in [("the Hive thread it was raised to", &hive), ("another Hive thread", &coordinator)] {
        let refused = w.refused(World::agent(by), review(&members));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{who}, a member's ask: {refused:?}");
    }
    w.ok(w.member(), review(&members));
}

/// Answering with edits and notes: the revision edited and the notes
/// attached are kept with the ask's pins, and the reviewer's drafts among
/// them are sent to the ask's thread.
#[test]
fn an_answer_carries_its_edited_revision_and_attached_notes() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let ask = raise(&mut w, &worker_thread);
    // Nothing pinned yet.
    let unpinned = w.refused(human.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: Vec::new(), return_edits: false }));
    assert!(matches!(unpinned, Rejected::Invalid { .. }), "{unpinned:?}");
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(r1.clone()), compare_from: None, title: None, summary: None }] }));

    // The reviewer edits in place (rev 2) and writes two notes, one sent.
    let edited = commit(&mut w, human.clone(), &d, 2);
    let draft = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Tighten the summary", false)));
    let sent_note = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Check C14", true)));
    let other = register(&mut w, Some(&p), "Unrelated");
    commit(&mut w, human.clone(), &other, 1);
    let unrelated = note_of(&w.ok(human.clone(), note_add(&other, DeliverableSelector::Whole, "x", true)));

    // Only the one answering: a member here; not the worker that asked.
    let by_worker = w.refused(worker.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: Some(edited.clone()), attached_note_ids: Vec::new(), return_edits: false }));
    assert!(matches!(by_worker, Rejected::NotAllowed { .. }), "{by_worker:?}");
    assert!(not_found(&w.refused(human.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: vec![unrelated], return_edits: false }))));
    assert!(matches!(
        w.refused(human.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: Some("p9".into()), edited_revision: None, attached_note_ids: Vec::new(), return_edits: false })),
        Rejected::Invalid { .. }
    ));

    let part = w.ask(&ask).parts[0].id.clone();
    let reviewed = w.ok(
        human.clone(),
        Command::DeliverableAnswerReview(DeliverableAnswerReview { replies: Vec::new(), ask: ask.clone(), part: Some(part.clone()), edited_revision: Some(edited.clone()), attached_note_ids: vec![draft.clone(), sent_note.clone(), draft.clone()], return_edits: false }),
    );
    let Output::Deliverable { deliverable: DeliverableOut::Reviewed { edited_revision, attached_note_ids, sent, .. } } = &reviewed.output else { panic!("{:?}", reviewed.output) };
    assert_eq!(edited_revision.as_ref(), Some(&edited));
    assert_eq!(attached_note_ids, &[draft.clone(), sent_note.clone()]);
    assert_eq!(sent, std::slice::from_ref(&draft), "its draft is sent with the answer");
    assert_eq!(events_of(&reviewed.events, EventKind::DeliverableReviewAnswered).len(), 1);
    assert_eq!(events_of(&reviewed.events, EventKind::DeliverableNotesSent).len(), 1);
    let draft_row = note(&w, &draft);
    assert_eq!((draft_row.batch_state, draft_row.thread.as_ref()), (NoteBatchState::Sent, Some(&worker_thread)), "to the ask's thread");

    let pins = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!(pins["answer"]["edited_revision"], edited.as_str());
    assert_eq!(pins["answer"]["part"], part.as_str());
    assert_eq!(pins["answer"]["attached_note_ids"], json!([draft, sent_note]));
    assert_eq!(pins["stale"], true, "the edit moved the head past the pinned revision");
    assert_eq!(pins["deliverables"][0]["moved_by"], serde_json::to_value(&human).unwrap(), "the reviewer's own edit, told apart");
    // The ask itself is answered the usual way, untouched by any of this.
    assert_eq!(w.ask(&ask).state, AskState::Open);
}

// ---------------------------------------------------------------- registry

#[test]
fn every_deliverable_command_and_read_is_in_the_registry_with_a_schema() {
    let commands = ["register", "commit_revision", "resolve_proposal", "note_add", "note_update", "note_send_batch", "note_discard", "archive", "promote", "pin", "answer_review"];
    let registry = pill_proto::command::registry();
    for verb in commands {
        let name = format!("deliverable.{verb}");
        let spec = registry.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name} is a command"));
        assert_eq!(spec.caller, Caller::Anyone, "{name}");
        assert_eq!(spec.args["type"], "object", "{name}");
        assert!(spec.description.ends_with('.'), "{name}");
    }
    let note_add = registry.iter().find(|spec| spec.name == "deliverable.note_add").unwrap();
    let required: Vec<&str> = note_add.args["required"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
    for field in ["deliverable", "selector", "body"] {
        assert!(required.contains(&field), "{field} in {required:?}");
    }
    let reads = pill_proto::reads();
    for name in ["deliverables.list", "deliverables.get", "deliverables.revisions", "deliverables.notes", "deliverables.pins"] {
        let spec = reads.iter().find(|spec| spec.name == name).unwrap_or_else(|| panic!("{name} is a read"));
        assert_eq!(spec.args["type"], "object", "{name}");
    }
    // A command read from JSON as an agent's tool sends it.
    let command: Command = serde_json::from_value(json!({
        "name": "deliverable.note_add",
        "args": { "deliverable": "del_01ARZ3NDEKTSV4RRFFQ69G5FAV", "selector": { "kind": "cells", "sheet_name": "Q3", "range": "C14:F18" }, "body": "Check these" }
    }))
    .unwrap();
    assert_eq!(command.name(), "deliverable.note_add");
    assert!(matches!(command, Command::DeliverableNoteAdd(DeliverableNoteAdd { send: false, .. })));
}

// ------------------------------------------------------ Step 4 fix round

fn assistant_line(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some("dev.pill.sendblue".into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.unwrap()
}

/// An agent that read the head, built new bytes and commits after a
/// person committed in between is refused, whether it names the head it
/// read or names none: a commit never lands over a change it did not see.
/// A misspelled field is refused, not ignored.
#[test]
fn a_commit_names_the_head_it_built_on_so_a_race_never_overwrites() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    // Before any head, nothing to name.
    w.ok(agent.clone(), Command::DeliverableCommitRevision(commit_args(&d, 1, None, None)));
    let read = find(&w, &d).head_revision.unwrap();
    // The person commits on the same head meanwhile.
    let theirs = commit(&mut w, human.clone(), &d, 2);
    let stale = w.refused(agent.clone(), Command::DeliverableCommitRevision(DeliverableCommitRevision { expect_head: Some(read.clone()), ..commit_args(&d, 3, None, None) }));
    assert!(matches!(stale, Rejected::Conflict { .. }), "{stale:?}");
    let blind = w.refused(agent.clone(), Command::DeliverableCommitRevision(commit_args(&d, 3, None, None)));
    assert!(matches!(&blind, Rejected::Conflict { reason } if reason.contains("expect_head")), "{blind:?}");
    assert_eq!(find(&w, &d).head_revision.as_ref(), Some(&theirs), "nothing landed over the person's change");
    // Proposing needs no head named: it never moves the head.
    let proposed = propose(&mut w, agent.clone(), &d, 4);
    let row = w.store.find::<DeliverableRevision>(proposed.as_str()).unwrap().unwrap();
    assert_eq!(row.parents, std::slice::from_ref(&theirs));
    // A misspelled field is refused as it is read.
    let typo = serde_json::from_value::<Command>(json!({
        "name": "deliverable.commit_revision",
        "args": { "deliverable": d, "content_ref": { "kind": "attachment", "attachment": "att_01ARZ3NDEKTSV4RRFFQ69G5FAV" }, "sha256": sha(5), "byte_size": 5, "summary": "x", "expect_hed": theirs }
    }));
    assert!(typo.is_err_and(|err| err.to_string().contains("expect_hed")));
}

/// A pinned proposal is fresh while the head is what it was proposed
/// against, and stale once the head moves past it; a committed pin names
/// who moved the head.
#[test]
fn a_pinned_proposal_goes_stale_only_when_the_head_moves_past_it() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    commit(&mut w, worker.clone(), &d, 1);
    let proposal = propose(&mut w, worker.clone(), &d, 2);
    let ask = raise(&mut w, &worker_thread);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(proposal.clone()), compare_from: None, title: None, summary: None }] }));
    let fresh = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!((fresh["stale"].as_bool(), fresh["deliverables"][0]["pinned_state"].as_str()), (Some(false), Some("proposed")), "{fresh}");
    assert_eq!(fresh["deliverables"][0]["moved_by"], serde_json::to_value(&worker).unwrap());
    commit(&mut w, human.clone(), &d, 3);
    let moved = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!(moved["stale"], true, "accepting it would now be refused");
    assert_eq!(moved["deliverables"][0]["moved_by"], serde_json::to_value(&human).unwrap());
}

/// Pins of many notices and asks are read at once, each as it would be
/// alone; one not there reads as nothing pinned.
#[test]
fn many_notices_and_asks_pins_are_read_in_one_go() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    commit(&mut w, worker.clone(), &d, 1);
    let notice: NoticeId = made(&w.ok(worker.clone(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Updated".into(), key: None, project: Some(p.clone()), thread: None, supersedes: Vec::new() })));
    let ask = raise(&mut w, &worker_thread);
    let block = || vec![DeliverableRefBlock { deliverable: d.clone(), revision: None, compare_from: None, title: None, summary: None }];
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: block() }));
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: block() }));
    let ghost = AskId::from_ulid(ulid::Ulid::new());
    let many = read(&w, &human, "deliverables.pins", json!({ "notices": [notice], "asks": [ask, ghost] }));
    let pins = many["pins"].as_array().unwrap();
    assert_eq!(pins.len(), 3);
    assert_eq!(pins[0]["subject"]["notice"], notice.as_str());
    assert_eq!(pins[1]["deliverables"][0]["deliverable"], d.as_str());
    assert_eq!(pins[2]["deliverables"], json!([]));
    let too_many: Vec<AskId> = (0..=PINS_READ_MOST).map(|_| AskId::from_ulid(ulid::Ulid::new())).collect();
    assert!(w.store.deliverables_read(&human, "deliverables.pins", json!({ "asks": too_many })).is_err());
    // The member re-pins a notice a thread pinned: its project stays the
    // notice's own.
    w.ok(human.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: block() }));
    let row = w.store.find::<DeliverablePin>(notice.as_str()).unwrap().unwrap();
    assert_eq!(row.project.as_ref(), Some(&p));
}

/// A notice pins several deliverables (Notice Focus draws each): read
/// alone and with other notices in one go, every one comes back in the
/// order pinned, and the notice opens as a page.
#[test]
fn a_notice_pins_several_deliverables_in_order_read_alone_and_in_a_batch() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let files: Vec<DeliverableId> = ["Q3 forecast.xlsx", "Board deck.pptx", "Notes.md"].iter().map(|name| register(&mut w, Some(&p), name)).collect();
    for d in &files {
        commit(&mut w, worker.clone(), d, 1);
    }
    let post = |text: &str| Command::NoticePost(NoticePost { deliverables: Vec::new(), id: None, text: text.into(), key: None, project: Some(p.clone()), thread: None, supersedes: Vec::new(), links: Vec::new() });
    let notice: NoticeId = made(&w.ok(worker.clone(), post("Q3 pack is ready")));
    let other: NoticeId = made(&w.ok(worker.clone(), post("Forecast alone")));
    // Pinned in an order of the worker's, not the order registered.
    let order = [files[2].clone(), files[0].clone(), files[1].clone()];
    let blocks: Vec<DeliverableRefBlock> = order.iter().map(|d| DeliverableRefBlock { deliverable: d.clone(), revision: None, compare_from: None, title: None, summary: None }).collect();
    let pinned = w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: blocks }));
    assert_eq!(events_of(&pinned.events, EventKind::DeliverablePinned).len(), 1);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(other.clone()), ask: None, deliverables: vec![DeliverableRefBlock { deliverable: files[0].clone(), revision: None, compare_from: None, title: None, summary: None }] }));
    let in_order = |list: &Value| list.as_array().unwrap().iter().map(|pin| pin["deliverable"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let want: Vec<String> = order.iter().map(|d| d.to_string()).collect();

    let alone = read(&w, &human, "deliverables.pins", json!({ "notice": notice }));
    assert_eq!(in_order(&alone["deliverables"]), want);
    assert_eq!(alone["opens_focus"], true);
    assert_eq!(alone["deliverables"][1]["name"], "Q3 forecast.xlsx");

    let batch = read(&w, &human, "deliverables.pins", json!({ "notices": [other, notice] }));
    let pins = batch["pins"].as_array().unwrap();
    assert_eq!(pins.len(), 2);
    assert_eq!(pins[0]["subject"]["notice"], other.as_str());
    assert_eq!(in_order(&pins[0]["deliverables"]), vec![files[0].to_string()]);
    assert_eq!(pins[1]["subject"]["notice"], notice.as_str());
    assert_eq!(in_order(&pins[1]["deliverables"]), want);

    // Twelve at most on one notice.
    let more: Vec<DeliverableRefBlock> = (0..=DELIVERABLE_REFS_MOST).map(|n| DeliverableRefBlock { deliverable: register(&mut w, Some(&p), &format!("File {n}.md")), revision: None, compare_from: None, title: None, summary: None }).collect();
    let refused = w.refused(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: more }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(in_order(&read(&w, &human, "deliverables.pins", json!({ "notice": notice }))["deliverables"]), want, "the refused pin changed nothing");
}

/// Outside projects, what the owner's own threads register is held from
/// work, as outward actions are; and only the owner's own threads outside
/// projects reach a project's deliverables from outside it.
#[test]
fn work_outside_projects_sees_its_own_and_never_the_owners_or_a_projects() {
    let mut w = World::new();
    let p = w.project("Finance");
    let mine = World::agent(&assistant_line(&mut w));
    let home = World::agent(&w.thread(None, "Weekend plans"));
    let other_home = World::agent(&w.thread(None, "Garden plans"));
    let source = artifact();
    let owners = deliverable_of(&register_in(&mut w, mine.clone(), None, "Tax return", source.clone()).unwrap()).0;
    let works = deliverable_of(&register_in(&mut w, home.clone(), None, "Garden plan", artifact()).unwrap()).0;
    assert_eq!((find(&w, &owners).scope, find(&w, &works).scope), (DeliverableScope::Owner, DeliverableScope::Work));
    // The same source registered by work is work's own, never the owner's.
    let (again, created) = deliverable_of(&register_in(&mut w, home.clone(), None, "Tax return", source).unwrap());
    assert!(created && again != owners);
    let project_one = register(&mut w, Some(&p), "Q3 forecast.xlsx");

    for actor in [&home, &other_home] {
        let listed = ids(&read(&w, actor, "deliverables.list", json!({})), "deliverables");
        assert!(listed.contains(&works.to_string()) && !listed.contains(&owners.to_string()) && !listed.contains(&project_one.to_string()), "{listed:?}");
        assert!(not_found(&w.refused(actor.clone(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(owners.clone()), ..Default::default() }))));
        assert!(not_found(&w.refused(actor.clone(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(project_one.clone()), ..Default::default() }))));
        assert!(not_found(&register_in(&mut w, actor.clone(), Some(&p), "x", artifact()).unwrap_err()), "no project is there for work outside projects");
    }
    // The owner's own thread and the member see all of it.
    for actor in [&mine, &w.member()] {
        let listed = ids(&read(&w, actor, "deliverables.list", json!({})), "deliverables");
        for id in [&owners, &works, &project_one] {
            assert!(listed.contains(&id.to_string()), "{actor:?}: {listed:?}");
        }
    }
    commit(&mut w, mine.clone(), &project_one, 1);
}

/// A straddler of the deliverable's own project (its root behind a sealed
/// wall) is named by no thread there: a deliverable's thread and a note's
/// read it as not there. A place is named only as its node's own.
#[test]
fn a_thread_across_a_wall_and_another_nodes_place_are_not_there() {
    let mut w = World::new();
    let open = w.project("Open");
    let vault_project = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault_project.clone(), compartment: Some(vault) }));
    let root = w.thread(Some(&vault_project), "Sealed root");
    let mut create = new_thread(Some(&open), "Straddler");
    create.parent = Some(ThreadParent { thread: root, parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let worker = World::agent(&w.thread(Some(&open), "Worker"));
    let ghost = ThreadId::from_ulid(ulid::Ulid::new());
    let named = |thread: &ThreadId| Command::DeliverableRegister(DeliverableRegister {
        name: Some("Plan".into()),
        media_type: Some("text/markdown".into()),
        source: Some(DeliverableSource::Artifact { attachment: AttachmentId::from_ulid(ulid::Ulid::new()) }),
        thread: Some(thread.clone()),
        ..Default::default()
    });
    let across = w.refused(worker.clone(), named(&straddler));
    let missing = w.refused(worker.clone(), named(&ghost));
    assert!(not_found(&across), "{across:?}");
    assert_eq!(across.to_string().replace(straddler.as_str(), "<id>"), missing.to_string().replace(ghost.as_str(), "<id>"));
    let d = deliverable_of(&register_in(&mut w, worker.clone(), None, "Plan", artifact()).unwrap()).0;
    commit(&mut w, worker.clone(), &d, 1);
    let sent_to = w.refused(worker.clone(), Command::DeliverableNoteAdd(DeliverableNoteAdd { deliverable: d.clone(), revision: None, selector: DeliverableSelector::Whole, body: "x".into(), send: true, thread: Some(straddler.clone()), voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() }));
    assert!(not_found(&sent_to), "{sent_to:?}");

    // A node's file, through another node's place.
    let studio: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
    let laptop: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Laptop".into(), public_key: format!("sha256:{}", "2b".repeat(32)) })));
    let place_of = |w: &World, node: &NodeId| w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).unwrap().id;
    let (studio_place, laptop_place) = (place_of(&w, &studio), place_of(&w, &laptop));
    let file = |place: &PlaceId| DeliverableSource::Node { node: studio.clone(), place: Some(place.clone()), path: "/work/q3.xlsx".into() };
    let member = w.member();
    let wrong = register_in(&mut w, member.clone(), None, "Q3", file(&laptop_place)).unwrap_err();
    assert!(matches!(&wrong, Rejected::NotFound { row } if row.kind == RowKind::Place), "{wrong:?}");
    register_in(&mut w, member, None, "Q3", file(&studio_place)).unwrap();
}

#[test]
fn a_providers_url_is_a_web_address() {
    let mut w = World::new();
    let member = w.member();
    let provider = |url: &str| DeliverableSource::Provider { provider: "Drive".into(), external_id: "doc-1".into(), url: Some(url.into()) };
    for bad in ["javascript:alert(1)", "data:text/html,<script>x</script>", "file:///etc/passwd", "https://exa mple.com", "https://a.example/\u{7}"] {
        let refused = register_in(&mut w, member.clone(), None, "Doc", provider(bad)).unwrap_err();
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bad}: {refused:?}");
    }
    register_in(&mut w, member, None, "Doc", provider("https://docs.example/d/doc-1")).unwrap();
}

/// A draft is its author's to discard, alone; a sent note is not; and one
/// author's pending tray holds 64 drafts on a deliverable at most.
#[test]
fn drafts_are_discarded_by_their_author_and_capped_per_author() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    commit(&mut w, human.clone(), &d, 1);
    let draft = note_of(&w.ok(agent.clone(), note_add(&d, DeliverableSelector::Whole, "Draft", false)));
    let sent = note_of(&w.ok(agent.clone(), note_add(&d, DeliverableSelector::Whole, "Sent", true)));
    assert!(not_found(&w.refused(human.clone(), Command::DeliverableNoteDiscard(DeliverableNoteDiscard { note: draft.clone() }))), "another's draft is not there");
    assert!(matches!(w.refused(agent.clone(), Command::DeliverableNoteDiscard(DeliverableNoteDiscard { note: sent })), Rejected::Invalid { .. }));
    let discarded = w.ok(agent.clone(), Command::DeliverableNoteDiscard(DeliverableNoteDiscard { note: draft.clone() }));
    assert_eq!(events_of(&discarded.events, EventKind::DeliverableNoteDiscarded).len(), 1);
    assert!(w.store.find::<DeliverableNote>(draft.as_str()).unwrap().is_none());
    let mut last = None;
    for n in 0..DRAFTS_PER_AUTHOR_MOST {
        last = Some(note_of(&w.ok(agent.clone(), note_add(&d, DeliverableSelector::Whole, &format!("Draft {n}"), false))));
    }
    assert!(matches!(w.refused(agent.clone(), note_add(&d, DeliverableSelector::Whole, "One too many", false)), Rejected::Invalid { .. }));
    w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Another author's", false));
    w.ok(agent.clone(), Command::DeliverableNoteDiscard(DeliverableNoteDiscard { note: last.unwrap() }));
    w.ok(agent, note_add(&d, DeliverableSelector::Whole, "Room again", false));
}

/// The proposer may supersede its own proposal by a merge that names it;
/// a committed revision that does not name it supersedes nothing.
#[test]
fn a_proposer_supersedes_its_own_proposal_by_a_merge_of_it() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, human.clone(), &d, 1);
    let proposal = propose(&mut w, agent.clone(), &d, 2);
    let r3 = commit(&mut w, human.clone(), &d, 3);
    let unrelated = w.refused(agent.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: proposal.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(r3.clone()) }));
    assert!(matches!(unrelated, Rejected::Invalid { .. }), "{unrelated:?}");
    let merge = revision_of(&w.ok(agent.clone(), Command::DeliverableCommitRevision(commit_args(&d, 4, None, Some(vec![r3, proposal.clone()]))))).0;
    let done = w.ok(agent.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: proposal.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(merge) }));
    assert_eq!(revision_of(&done).2, RevisionState::Superseded);
    // Accepting its own stays refused.
    let own = propose(&mut w, agent.clone(), &d, 5);
    let refused = w.refused(agent, Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: own.clone(), decision: ProposalDecision::Accept, superseded_by: None }));
    assert!(matches!(refused, Rejected::NotAllowed { .. }));
    // A person accepts it: the head moves, told as a commit.
    let accepted = w.ok(human, Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: own, decision: ProposalDecision::Accept, superseded_by: None }));
    assert_eq!(events_of(&accepted.events, EventKind::DeliverableRevisionCommitted).len(), 1);
    let _ = r1;
}

/// Reads are held to their pages: a deliverable's waiting proposals to the
/// newest 20 with how many there are, patches and change-set selectors
/// left out of lists, whole rows 10 at a time, replies with few notes.
#[test]
fn reads_are_held_to_their_pages() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Big");
    commit(&mut w, human.clone(), &d, 1);
    for n in 0..(PROPOSED_SHOWN_MOST as u8 + 2) {
        let args = DeliverableCommitRevision {
            state: Some(RevisionState::Proposed),
            content_ref: RevisionContentRef::InlinePatch { patch_json: format!("{{\"n\":{n}}}") },
            change_set_summary: Some(ChangeSetSummary { headline: "1 cell".into(), changed_count: 1, conflict_count: 0, selectors: vec![DeliverableSelector::Whole] }),
            ..commit_args(&d, n + 2, None, None)
        };
        w.ok(human.clone(), Command::DeliverableCommitRevision(args));
    }
    let got = read(&w, &human, "deliverables.get", json!({ "deliverable": d }));
    assert_eq!(got["proposed"].as_array().unwrap().len(), PROPOSED_SHOWN_MOST);
    assert_eq!(got["proposed_count"], PROPOSED_SHOWN_MOST + 2);
    assert_eq!(got["proposed"][0]["seq"], PROPOSED_SHOWN_MOST as u64 + 3, "newest first");
    assert_eq!(got["proposed"][0]["has_inline_patch"], true);
    assert!(got["proposed"][0]["content_ref"].get("patch_json").is_none() && got["proposed"][0]["change_set_summary"].get("selectors").is_none());
    assert!(w.store.deliverables_read(&human, "deliverables.revisions", json!({ "deliverable": d, "include_inline_patch": true })).is_err(), "whole rows ten at a time");
    let whole = read(&w, &human, "deliverables.revisions", json!({ "deliverable": d, "include_inline_patch": true, "limit": 2 }));
    assert!(whole["revisions"][1]["content_ref"]["patch_json"].is_string());
    let capped = read(&w, &human, "deliverables.revisions", json!({ "deliverable": d, "limit": 500 }));
    assert_eq!(capped["revisions"].as_array().unwrap().len(), 23.min(DELIVERABLE_PAGE_MOST as usize));
    let note = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Look", true)));
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Seen".into()), ..update(&note) }));
    let many = read(&w, &human, "deliverables.notes", json!({ "deliverable": d }));
    assert!(many["notes"][0].get("replies").is_none() && many["notes"][0]["reply_count"] == 1);
    let few = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "limit": 5 }));
    assert_eq!(few["notes"][0]["replies"][0]["body"], "Seen");
    let page = read(&w, &human, "deliverables.list", json!({ "limit": 1 }));
    assert_eq!((page["count"].as_u64(), page["more"].as_bool()), (Some(1), Some(false)));
}

/// A note sent at once is told as a batch of one.
#[test]
fn a_note_sent_at_once_is_told_as_sent() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Deck");
    commit(&mut w, human.clone(), &d, 1);
    let sent = w.ok(human, note_add(&d, DeliverableSelector::Whole, "Look", true));
    assert_eq!(events_of(&sent.events, EventKind::DeliverableNotesSent).len(), 1);
}

/// A thread of `project` the member started working in `folder` at
/// `node`'s own place.
fn working_in(w: &mut World, project: &ProjectId, title: &str, folder: &str, node: &NodeId) -> Actor {
    let mut create = new_thread(Some(project), title);
    create.folder = Some(folder.into());
    create.place = Some(place_of(w, node));
    World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(create))))
}

fn paired(w: &mut World, name: &str, key: &str) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })))
}

/// A node's own place.
fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a node's own place").id
}

/// A thread registers a machine's file only inside the folders it may
/// read there, never one that holds secrets; the member registers any.
/// Refused, nothing is recorded.
#[test]
fn a_thread_registers_a_machines_file_only_inside_the_folders_it_may_read() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "1a");
    let finance = working_in(&mut w, &p, "Fix the forecast", "/srv/finance", &studio);
    let file = |path: &str| DeliverableSource::Node { node: studio.clone(), place: None, path: path.into() };
    let count = |w: &World| w.store.all::<Deliverable>().unwrap().len();

    for (path, why) in [
        ("/srv/payroll/salaries.xlsx", "outside the folders"),
        ("/srv/financeX/q3.xlsx", "outside the folders"),
        ("/srv/finance/../payroll/salaries.xlsx", "`..`"),
        ("finance/q3.xlsx", "not a full path"),
        ("/srv/finance/.ssh/id_ed25519", "secrets"),
        ("/srv/finance/.\u{17F}sh/id_ed25519", "secrets"),
        ("/srv/finance/.g\u{200B}it/hooks/pre-commit", "secrets"),
        ("/srv/finance/.git/.\u{200B}/hooks/pre-commit", "secrets"),
        ("~/.p\u{200B}ill/hub/record.db", "secrets"),
        ("~/.p\u{200B}ill/node/threads/thr_01JD0000000000000000000002/q3.xlsx", "secrets"),
    ] {
        let before = count(&w);
        let refused = register_in(&mut w, finance.clone(), Some(&p), "Q3", file(path)).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{path}: {refused:?}");
        assert_eq!(count(&w), before, "{path}: nothing recorded");
    }
    // Its own folder's file: registered.
    let (mine, created) = deliverable_of(&register_in(&mut w, finance.clone(), Some(&p), "Q3", file("/srv/finance/q3.xlsx")).unwrap());
    assert!(created);
    // A thread with no folder may name none; the member any but a secret's
    // is the member's own (the hub never reads that one).
    let idle = World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(new_thread(Some(&p), "Idle")))));
    assert!(matches!(register_in(&mut w, idle, Some(&p), "Q3", file("/srv/finance/q3.xlsx")).unwrap_err(), Rejected::NotAllowed { .. }));
    let member = w.member();
    let (theirs, _) = deliverable_of(&register_in(&mut w, member, Some(&p), "Payroll", file("/srv/payroll/salaries.xlsx")).unwrap());
    assert_ne!(mine, theirs);
}

/// `deliverable.register` by its source alone: the one there already is
/// fetched without `name` or `media_type`; a new machine's file unnamed
/// goes by its file name; a path the thread may not read is refused before
/// it is looked up; anything else new says its `name` and `media_type`.
#[test]
fn a_deliverable_is_fetched_by_its_source_alone_and_a_machines_file_named_by_its_file() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "2b");
    let finance = working_in(&mut w, &p, "Fix the forecast", "/srv/finance", &studio);
    let file = |path: &str| DeliverableSource::Node { node: studio.clone(), place: None, path: path.into() };
    let xlsx = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
    let by = |source: DeliverableSource, name: Option<&str>, media_type: Option<&str>| {
        Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: name.map(Into::into), media_type: media_type.map(Into::into), source: Some(source), ..Default::default() })
    };
    let count = |w: &World| w.store.all::<Deliverable>().unwrap().len();

    // (a) One there already, fetched by its source alone.
    let member = w.member();
    let source = artifact();
    let (id, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap());
    let fetched = w.ok(member.clone(), by(source.clone(), None, None));
    assert_eq!(deliverable_of(&fetched), (id.clone(), false));
    assert!(fetched.events.is_empty(), "nothing written again");
    assert_eq!(deliverable_of(&w.ok(member.clone(), by(source, None, Some(xlsx)))), (id, false));

    // (b) A new machine's file unnamed: its file name, trailing slash or not.
    let (mine, created) = deliverable_of(&w.ok(finance.clone(), by(file("/srv/finance/q3.xlsx"), None, Some(xlsx))));
    assert!(created);
    assert_eq!(find(&w, &mine).name, "q3.xlsx");
    let (report, _) = deliverable_of(&w.ok(finance.clone(), by(file("/srv/finance/report/"), None, Some("text/html"))));
    assert_eq!(find(&w, &report).name, "report");
    // ... and fetched again by its source alone, by the thread or the member.
    assert_eq!(deliverable_of(&w.ok(finance.clone(), by(file("/srv/finance/q3.xlsx"), None, None))), (mine.clone(), false));
    assert_eq!(deliverable_of(&w.ok(member.clone(), by(file("/srv/finance/q3.xlsx"), None, None))), (mine, false));

    // (c) A path the thread may not read: refused before it is looked up,
    // even where the member registered it, so asking never probes it.
    let (theirs, _) = deliverable_of(&w.ok(member.clone(), by(file("/srv/payroll/salaries.xlsx"), Some("Payroll"), Some(xlsx))));
    for path in ["/srv/payroll/salaries.xlsx", "/srv/payroll/missing.xlsx", "/srv/finance/.ssh/id_ed25519"] {
        let before = count(&w);
        let refused = w.refused(finance.clone(), by(file(path), None, None));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if !reason.contains(theirs.as_str())), "{path}: {refused:?}");
        assert_eq!(count(&w), before, "{path}: nothing recorded");
    }

    // (d) Anything else new says its `name` and `media_type`.
    let before = count(&w);
    for (command, said) in [
        (by(artifact(), None, Some(xlsx)), "no name"),
        (by(file("/srv/finance/q4.xlsx"), None, None), "no media type"),
        (by(file("/srv/finance/q4.xlsx"), Some("Q4"), None), "named, no media type"),
        (by(file("/"), None, Some(xlsx)), "no file name to go by"),
        (Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: Some("Q4".into()), media_type: Some(xlsx.into()), ..Default::default() }), "no source"),
    ] {
        let refused = w.refused(member.clone(), command);
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("`name`, `media_type` and `source`")), "{said}: {refused:?}");
    }
    assert_eq!(count(&w), before, "nothing recorded");
}

/// A revision kept as a machine's snapshot names the deliverable's own
/// file alone: another machine's, another path, or any snapshot of a kept
/// file is refused, whoever commits it.
#[test]
fn a_machines_snapshot_is_of_the_deliverables_own_file_alone() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "1a");
    let laptop = paired(&mut w, "Laptop", "2b");
    let finance = working_in(&mut w, &p, "Fix the forecast", "/srv/finance", &studio);
    let member = w.member();
    let (d, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3", DeliverableSource::Node { node: studio.clone(), place: None, path: "/srv/finance/q3.xlsx".into() }).unwrap());
    let snapshot = |node: &NodeId, path: &str| RevisionContentRef::NodeSnapshot { node: node.clone(), path: path.into(), snapshot_id: None };
    let commit_of = |w: &World, content: RevisionContentRef, n: u8| Command::DeliverableCommitRevision(DeliverableCommitRevision { content_ref: content, ..on_head(w, &d, n) });

    for actor in [member.clone(), finance.clone()] {
        for (content, what) in [(snapshot(&studio, "/srv/payroll/salaries.xlsx"), "another path"), (snapshot(&laptop, "/srv/finance/q3.xlsx"), "another machine"), (snapshot(&studio, "/srv/finance/q3.xlsx.bak"), "a path it begins")] {
            let before = find(&w, &d).revision_count;
            let refused = w.refused(actor.clone(), commit_of(&w, content, 1));
            assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("deliverable's own file")), "{actor:?} {what}: {refused:?}");
            assert_eq!(find(&w, &d).revision_count, before, "{what}: nothing recorded");
        }
    }
    // Its own file, the path as registered (spaces aside): committed.
    let own = w.send(finance.clone(), commit_of(&w, snapshot(&studio, " /srv/finance/q3.xlsx "), 2)).expect("its own file");
    assert_eq!(revision_of(&own).3, Some(revision_of(&own).0));
    // A kept file's deliverable has no machine's snapshot at all.
    let kept = register(&mut w, Some(&p), "Plan");
    let refused = w.refused(member, Command::DeliverableCommitRevision(DeliverableCommitRevision { content_ref: snapshot(&studio, "/srv/finance/q3.xlsx"), ..commit_args(&kept, 3, None, None) }));
    assert!(matches!(&refused, Rejected::Invalid { .. }), "{refused:?}");
}

/// The folder a thread works in is a folder of the machine it runs on (or
/// its place's): a folder of the same name on another machine is not its.
/// Its task's paths are its own wherever they are.
#[test]
fn a_threads_working_folder_is_its_machines_alone() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "1a");
    let laptop = paired(&mut w, "Laptop", "2b");
    let finance = working_in(&mut w, &p, "Fix the forecast", "/srv/finance", &studio);
    let file = |node: &NodeId, path: &str| DeliverableSource::Node { node: node.clone(), place: None, path: path.into() };
    register_in(&mut w, finance.clone(), Some(&p), "Q3", file(&studio, "/srv/finance/q3.xlsx")).expect("on its own machine");
    let refused = register_in(&mut w, finance, Some(&p), "Q3", file(&laptop, "/srv/finance/q3.xlsx")).unwrap_err();
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{refused:?}");
    // A thread with no machine and no place works in a folder of none.
    let mut create = new_thread(Some(&p), "Nowhere yet");
    create.folder = Some("/srv/finance".into());
    let nowhere = World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(create))));
    assert!(matches!(register_in(&mut w, nowhere, Some(&p), "Q3", file(&studio, "/srv/finance/q3.xlsx")).unwrap_err(), Rejected::NotAllowed { .. }));
    // Its task's paths: on any machine.
    let mut create = new_thread(Some(&p), "Given the folder");
    create.paths = vec!["/srv/finance".into()];
    let given = World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(create))));
    register_in(&mut w, given.clone(), Some(&p), "Q3", file(&laptop, "/srv/finance/q3.xlsx")).expect("a task's path");
    // A Windows path's `\\` is read as `/`: still inside, or still not.
    register_in(&mut w, given.clone(), Some(&p), "Q4", file(&laptop, "/srv/finance\\q4.xlsx")).expect("inside, `\\` read as `/`");
    assert!(matches!(register_in(&mut w, given, Some(&p), "Q5", file(&laptop, "/srv/financeX\\q5.xlsx")).unwrap_err(), Rejected::NotAllowed { .. }));
}

/// A thread names a file in its own folder in Pill's state
/// (`~/.pill/node/threads/<thread>`), in its worktree there or not, as the
/// machine reads it for it: never another thread's, never a key inside its
/// own, never the rest of Pill's state.
#[test]
fn a_thread_registers_a_file_in_its_own_folder_in_pills_state_and_no_other_threads() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "1a");
    let place = place_of(&w, &studio);
    // Worktree: a thread that edits works in `<own>/tree`.
    let editor: ThreadId = IdGen::new().id(1_900_000_000_000);
    let mut create = new_thread(Some(&p), "Fix the forecast");
    create.id = Some(editor.clone());
    create.folder = Some(format!("/Users/ana/.pill/node/threads/{editor}/tree"));
    create.place = Some(place.clone());
    let editor_actor = World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(create))));
    // Folderless: it works in `<own>`.
    let mut create = new_thread(Some(&p), "Draft the plan");
    create.place = Some(place);
    let folderless: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let folderless_actor = World::agent(&folderless);
    let file = |path: String| DeliverableSource::Node { node: studio.clone(), place: None, path };
    let count = |w: &World| w.store.all::<Deliverable>().unwrap().len();

    register_in(&mut w, editor_actor.clone(), Some(&p), "Q3", file(format!("~/.pill/node/threads/{editor}/tree/q3.xlsx"))).expect("its worktree's file");
    register_in(&mut w, editor_actor.clone(), Some(&p), "Q3 again", file(format!("/Users/ana/.pill/node/threads/{editor}/tree/deep/q3.xlsx"))).expect("by its whole path");
    register_in(&mut w, folderless_actor.clone(), Some(&p), "Plan", file(format!("~/.pill/node/threads/{folderless}/plan.docx"))).expect("its own folder's file");

    for (by, path, why) in [
        (folderless_actor.clone(), format!("~/.pill/node/threads/{editor}/tree/q3.xlsx"), "outside the folders"),
        (editor_actor.clone(), format!("~/.pill/node/threads/{folderless}/plan.docx"), "outside the folders"),
        (editor_actor.clone(), format!("~/.pill/node/threads/{editor}/tree/.ssh/id"), "secrets"),
        (editor_actor.clone(), format!("/Users/ana/.pill/node/threads/{editor}/.aws/credentials"), "secrets"),
        (editor_actor.clone(), "~/.pill/node/keys.db".to_owned(), "secrets"),
        (editor_actor.clone(), format!("~/.pill/node/threads/{editor}/../{folderless}/plan.docx"), "`..`"),
    ] {
        let before = count(&w);
        let refused = register_in(&mut w, by, Some(&p), "Not its", file(path.clone())).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{path}: {refused:?}");
        assert_eq!(count(&w), before, "{path}: nothing recorded");
    }
}

/// A machine whose data lies elsewhere says where it keeps its threads'
/// folders: a thread that runs there names a file in its own, as it does
/// under a home. Never another thread's, one on another machine, one that
/// only looks like it, a key inside it, nor anything by a folder too broad
/// or secret to be a node's, which is never kept.
#[test]
fn a_thread_registers_a_file_in_its_own_folder_where_its_machine_keeps_it() {
    let mut w = World::new();
    let p = w.project("Finance");
    let studio = paired(&mut w, "Studio", "1a");
    let laptop = paired(&mut w, "Laptop", "2b");
    let place = place_of(&w, &studio);
    let mut create = new_thread(Some(&p), "Draft the plan");
    create.place = Some(place.clone());
    let me: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let mut create = new_thread(Some(&p), "Someone else's");
    create.place = Some(place);
    let other: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let actor = World::agent(&me);
    let file = |node: &NodeId, path: String| DeliverableSource::Node { node: node.clone(), place: None, path };
    let say = |w: &mut World, node: &NodeId, threads_dir: Option<&str>| {
        let _ = w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "Linux".into(), sandbox: None, capacity: None, threads_dir: threads_dir.map(str::to_owned), home: None }));
        w.store.find::<Node>(node.as_str()).unwrap().unwrap().threads_dir
    };
    let refused = |w: &mut World, by: &Actor, node: &NodeId, path: &str, why: &str| {
        let before = w.store.all::<Deliverable>().unwrap().len();
        let refused = register_in(w, by.clone(), Some(&p), "Not its", file(node, path.to_owned())).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(why)), "{path}: {refused:?}");
        assert_eq!(w.store.all::<Deliverable>().unwrap().len(), before, "{path}: nothing recorded");
    };

    for (n, threads) in ["/tmp/bench-x/hub-data/local-node/data/threads", "/var/lib/pill-hub/local-node/data/threads"].into_iter().enumerate() {
        let own = format!("{threads}/{me}/plan.docx");
        refused(&mut w, &actor, &studio, &own, "outside the folders");
        // Said by another machine: nothing of this one.
        assert_eq!(say(&mut w, &laptop, Some(threads)).as_deref(), Some(threads));
        refused(&mut w, &actor, &studio, &own, "outside the folders");
        assert_eq!(say(&mut w, &studio, Some(&format!("{threads}/"))).as_deref(), Some(threads), "kept in one form");
        register_in(&mut w, actor.clone(), Some(&p), &format!("Plan {n}"), file(&studio, own.clone())).expect("its own folder's file");
        register_in(&mut w, actor.clone(), Some(&p), &format!("Deep {n}"), file(&studio, format!("file://{threads}/{me}/tree/deep/q3.xlsx"))).expect("inside it");
        for (by, node, path, why) in [
            (World::agent(&other), &studio, own.clone(), "outside the folders"),
            (actor.clone(), &studio, format!("{threads}/{other}/plan.docx"), "outside the folders"),
            // The machine it runs on alone, whatever another one said.
            (actor.clone(), &laptop, own.clone(), "outside the folders"),
            (actor.clone(), &studio, format!("/srv/uploads{own}"), "outside the folders"),
            (actor.clone(), &studio, format!("{threads}/{me}x/plan.docx"), "outside the folders"),
            (actor.clone(), &studio, format!("{threads}/{me}/../{other}/plan.docx"), "`..`"),
            (actor.clone(), &studio, format!("{threads}/{me}/.ssh/id_ed25519"), "secrets"),
            (actor.clone(), &studio, format!("{threads}/{me}/tree/.aws/credentials"), "secrets"),
        ] {
            refused(&mut w, &by, node, &path, why);
        }
        // Said no more: none.
        assert_eq!(say(&mut w, &studio, None), None);
        refused(&mut w, &actor, &studio, &own, "outside the folders");
        say(&mut w, &laptop, None);
    }

    for bad in ["/", "/tmp", "/tmp/threads", "/var/lib/threads", "/home/ana/threads", "threads", "~/threads", "/srv/pill/../x/threads", "/srv/pill", "/home/ana/.ssh/threads", "/Volumes/Disk/threads"] {
        assert_eq!(say(&mut w, &studio, Some(bad)), None, "{bad} kept");
        let path = format!("{}/{me}/plan.docx", bad.trim_end_matches('/'));
        assert!(register_in(&mut w, actor.clone(), Some(&p), "Not its", file(&studio, path.clone())).is_err(), "{path}");
    }
}

/// A thread names a file of a thread it comes from only inside the folders
/// it may read: a helper working in its starter's worktree (`<W>/tree`)
/// names a file there, but nothing beside it in its starter's own folder;
/// a discussion the member starts from a thread across a sealed wall
/// names nothing of its origin's folder, which it was never given.
#[test]
fn a_thread_names_a_file_of_its_lines_folder_only_where_it_works_or_was_passed() {
    let mut w = World::new();
    let open = w.project("Open");
    let vault_project = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault_project.clone(), compartment: Some(vault) }));
    let studio = paired(&mut w, "Studio", "1a");
    let place = place_of(&w, &studio);
    let file = |path: String| DeliverableSource::Node { node: studio.clone(), place: None, path };
    let count = |w: &World| w.store.all::<Deliverable>().unwrap().len();

    // A starter in the open project, working in its worktree; its helper
    // works there too.
    let starter: ThreadId = IdGen::new().id(1_900_000_000_000);
    let mut create = new_thread(Some(&open), "Fix the forecast");
    create.id = Some(starter.clone());
    create.folder = Some(format!("~/.pill/node/threads/{starter}/tree"));
    create.place = Some(place.clone());
    w.ok(w.member(), Command::ThreadCreate(create));
    let mut create = new_thread(Some(&open), "Check the totals");
    create.origin = Some(ThreadOrigin::Thread { thread: starter.clone() });
    create.folder = Some(format!("~/.pill/node/threads/{starter}/tree"));
    create.place = Some(place);
    let helper = World::agent(&made(&w.ok(w.member(), Command::ThreadCreate(create))));
    register_in(&mut w, helper.clone(), Some(&open), "Q3", file(format!("~/.pill/node/threads/{starter}/tree/q3.xlsx"))).expect("the worktree it works in");
    for path in [format!("~/.pill/node/threads/{starter}/notes.md"), format!("~/.pill/node/threads/{starter}/other/q3.xlsx")] {
        let before = count(&w);
        let refused = register_in(&mut w, helper.clone(), Some(&open), "Beside", file(path.clone())).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{path}: {refused:?}");
        assert_eq!(count(&w), before, "{path}: nothing recorded");
    }
    // One its starter passed its whole folder to (`paths`): beside the
    // worktree too, as it was given.
    let mut create = new_thread(Some(&open), "Read the notes");
    create.paths = vec![format!("~/.pill/node/threads/{starter}")];
    let passed = World::agent(&made(&w.ok(World::agent(&starter), Command::ThreadCreate(create))));
    register_in(&mut w, passed, Some(&open), "Notes", file(format!("~/.pill/node/threads/{starter}/notes.md"))).expect("a folder it was passed");

    // A thread behind the sealed wall, and a discussion the member starts
    // in the open project from it: its origin's folder is not its.
    let sealed: ThreadId = IdGen::new().id(1_900_000_000_001);
    let mut create = new_thread(Some(&vault_project), "Close the books");
    create.id = Some(sealed.clone());
    create.folder = Some(format!("~/.pill/node/threads/{sealed}/tree"));
    w.ok(w.member(), Command::ThreadCreate(create));
    let opened = DiscussionCreate { project: open.clone(), title: "Ask about the books".into(), first_message: "What do the books say?".into(), mentions: Vec::new(), from_thread: Some(sealed.clone()) };
    let discussion: ThreadId = made(&w.ok(w.member(), Command::DiscussionCreate(opened)));
    let row = w.store.find::<Thread>(discussion.as_str()).unwrap().unwrap();
    assert_eq!(row.origin, ThreadOrigin::Thread { thread: sealed.clone() }, "the premise: it comes from the sealed thread");
    let discussion = World::agent(&discussion);
    for path in [format!("~/.pill/node/threads/{sealed}/tree/client.xlsx"), format!("/Users/ana/.pill/node/threads/{sealed}/notes.md")] {
        let before = count(&w);
        let refused = register_in(&mut w, discussion.clone(), Some(&open), "Client", file(path.clone())).unwrap_err();
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("outside the folders")), "{path}: {refused:?}");
        assert_eq!(count(&w), before, "{path}: nothing recorded");
    }
}

/// Notes past one page are read on, a page at a time, after the last one
/// read (`more`, `next_after`), in order and never twice.
#[test]
fn notes_past_a_page_are_read_on_after_the_last() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Long review");
    commit(&mut w, human.clone(), &d, 1);
    let total = DELIVERABLE_PAGE_MOST as usize + 23;
    for n in 0..total {
        w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, &format!("Note {n}"), true));
    }
    let mut seen: Vec<String> = Vec::new();
    let mut after: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut args = json!({ "deliverable": d, "limit": DELIVERABLE_PAGE_MOST });
        if let Some(after) = &after {
            args["after"] = json!(after);
        }
        let page = read(&w, &human, "deliverables.notes", args);
        let got = ids(&page, "notes");
        pages += 1;
        seen.extend(got.iter().map(|s| s.to_string()));
        if page["more"] != true {
            assert!(page.get("next_after").is_none(), "{page}");
            break;
        }
        assert_eq!(page["next_after"].as_str(), got.last().map(|s| s.as_str()));
        after = page["next_after"].as_str().map(str::to_owned);
    }
    assert_eq!(pages, 2);
    assert_eq!(seen.len(), total);
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted, seen, "oldest first, never twice");
    // A page exactly full says there is no more.
    let exact = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "limit": 23, "after": seen[DELIVERABLE_PAGE_MOST as usize - 1] }));
    assert_eq!((ids(&exact, "notes").len(), exact["more"].as_bool()), (23, Some(false)));
    // Drafts read alone, past the sent ones.
    let draft = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Mine", false)));
    let drafts = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "batch_state": "draft", "limit": DELIVERABLE_PAGE_MOST }));
    assert_eq!(ids(&drafts, "notes"), [draft.as_str()]);
}

/// The sender's own words go with a batch, told in its one event; blank
/// words read as none and too many are refused.
#[test]
fn a_batch_carries_the_senders_own_words_in_one_event() {
    let mut w = World::new();
    let human = w.member();
    let d = register(&mut w, None, "Plan");
    commit(&mut w, human.clone(), &d, 1);
    let send = |text: Option<&str>| Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: None, thread: None, edits_from: None, text: text.map(Into::into) });

    // Words alone are a plain steer (`thread.send`): a batch needs a draft.
    assert!(matches!(w.refused(human.clone(), send(Some("Tighten the intro"))), Rejected::Invalid { .. }));
    // Words of any length go whole: many paragraphs past 25,000 characters.
    w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Long words", false));
    let long = (0..900).map(|n| format!("Paragraph {n}: about the intro.")).collect::<Vec<_>>().join("\n\n");
    assert!(long.chars().count() > 25_000);
    let sent_long = w.ok(human.clone(), send(Some(&long)));
    assert_eq!(events_of(&sent_long.events, EventKind::DeliverableNotesSent)[0].detail["text"], long.as_str());
    w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Short words", false));
    let sent = w.ok(human.clone(), send(Some("  About the intro: tighten it  ")));
    let told = events_of(&sent.events, EventKind::DeliverableNotesSent);
    assert_eq!(told.len(), 1, "one event, one wake");
    assert_eq!(told[0].detail["text"], "About the intro: tighten it");

    w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Again", false));
    let blank = w.ok(human.clone(), send(Some("   ")));
    assert!(events_of(&blank.events, EventKind::DeliverableNotesSent)[0].detail.get("text").is_none(), "blank reads as none");
}

/// A machine's file is listed by its node and path: that file alone, of
/// what the caller sees.
#[test]
fn deliverables_are_listed_by_a_machines_file() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let member = w.member();
    let studio = paired(&mut w, "Studio", "3c");
    let laptop = paired(&mut w, "Laptop", "4d");
    let file = |node: &NodeId, path: &str| DeliverableSource::Node { node: node.clone(), place: None, path: path.into() };
    let (q3, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3", file(&studio, "/srv/finance/q3.xlsx")).unwrap());
    let (q4, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q4", file(&studio, "/srv/finance/q4.xlsx")).unwrap());
    let (elsewhere, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 copy", file(&laptop, "/srv/finance/q3.xlsx")).unwrap());
    let (legal, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&q), "Contract", file(&studio, "/srv/legal/q3.xlsx")).unwrap());
    register(&mut w, Some(&p), "Kept");

    fn listed_by(w: &World, actor: &Actor, args: Value) -> Vec<String> {
        let mut got = ids(&read(w, actor, "deliverables.list", args), "deliverables");
        got.sort();
        got
    }
    let listed = |actor: &Actor, args: Value| listed_by(&w, actor, args);
    let sorted = |mut v: Vec<&DeliverableId>| {
        v.sort();
        v.into_iter().map(|d| d.to_string()).collect::<Vec<_>>()
    };
    assert_eq!(listed(&member, json!({ "node": studio, "path": "/srv/finance/q3.xlsx" })), sorted(vec![&q3]));
    assert_eq!(listed(&member, json!({ "node": laptop, "path": "/srv/finance/q3.xlsx" })), sorted(vec![&elsewhere]));
    assert_eq!(listed(&member, json!({ "node": studio, "path": " /srv/finance/q3.xlsx " })), sorted(vec![&q3]), "trimmed as the source key is");
    assert!(listed(&member, json!({ "node": studio, "path": "/srv/finance/q3.xls" })).is_empty());
    assert!(listed(&member, json!({ "node": studio, "path": "finance/q3.xlsx" })).is_empty(), "a whole path, never its tail");
    assert_eq!(listed(&member, json!({ "node": studio })), sorted(vec![&q3, &q4, &legal]));
    assert!(w.store.deliverables_read(&member, "deliverables.list", json!({ "path": "/srv/finance/q3.xlsx" })).is_err(), "a path names its node");

    // Held to what the caller sees: another project's thread finds nothing.
    let finance = World::agent(&w.thread(Some(&p), "Forecast"));
    let lawyer = World::agent(&w.thread(Some(&q), "Lawyer"));
    let listed = |actor: &Actor, args: Value| listed_by(&w, actor, args);
    assert_eq!(listed(&finance, json!({ "node": studio, "path": "/srv/finance/q3.xlsx" })), sorted(vec![&q3]));
    assert!(listed(&lawyer, json!({ "node": studio, "path": "/srv/finance/q3.xlsx" })).is_empty());
    assert_eq!(listed(&lawyer, json!({ "node": studio })), sorted(vec![&legal]));

    // Archived: listed only when asked.
    w.ok(member.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: q3.clone(), archived: true }));
    let listed = |actor: &Actor, args: Value| listed_by(&w, actor, args);
    assert!(listed(&member, json!({ "node": studio, "path": "/srv/finance/q3.xlsx" })).is_empty());
    assert_eq!(listed(&member, json!({ "node": studio, "path": "/srv/finance/q3.xlsx", "include_archived": true })), sorted(vec![&q3]));
}

/// A person's batch (with their words) to a settled thread brings it back
/// in the same write, as their message would; a thread's own batch does not.
#[test]
fn a_persons_batch_to_a_settled_thread_brings_it_back() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let writer = w.thread(Some(&p), "Writer");
    let d = deliverable_of(
        &w.ok(
            World::agent(&writer),
            Command::DeliverableRegister(DeliverableRegister { name: Some("Plan.md".into()), media_type: Some("text/markdown".into()), source: Some(artifact()), ..Default::default() }),
        ),
    )
    .0;
    commit(&mut w, World::agent(&writer), &d, 1);
    w.ok(human.clone(), Command::ThreadArchive(OnThread { thread: writer.clone() }));
    let state = |w: &World| w.store.find::<Thread>(writer.as_str()).unwrap().unwrap().state;
    assert_eq!(state(&w), ThreadState::Archived);

    w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Too long", false));
    let sent = w.ok(human.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: None, thread: None, edits_from: None, text: Some("Tighten the intro".into()) }));
    assert_ne!(state(&w), ThreadState::Archived, "brought back");
    let kinds: Vec<EventKind> = sent.events.iter().map(|e| e.kind).collect();
    let back = kinds.iter().position(|k| *k == EventKind::ThreadUnarchived).expect("told it came back");
    let told = kinds.iter().position(|k| *k == EventKind::DeliverableNotesSent).expect("the batch told");
    assert!(back < told, "back before the batch is told: {kinds:?}");
    assert_eq!(events_of(&sent.events, EventKind::DeliverableNotesSent)[0].detail["text"], "Tighten the intro");

    // Settled again: an agent's own batch leaves it settled.
    w.ok(human.clone(), Command::ThreadArchive(OnThread { thread: writer.clone() }));
    let agent = World::agent(&w.thread(Some(&p), "Reviewer"));
    w.ok(agent.clone(), note_add(&d, DeliverableSelector::Whole, "Agent's note", false));
    w.ok(agent, Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { replies: Vec::new(), deliverable: d.clone(), notes: None, thread: Some(writer.clone()), edits_from: None, text: None }));
    assert_eq!(state(&w), ThreadState::Archived, "only a person brings it back");
}

/// A note, a reply or a draft's edit said aloud carries `voice` (never a
/// signature in its words): kept on the note and the reply, given back by
/// the notes read, and taken off when the body is rewritten by hand.
#[test]
fn a_dictated_note_reply_and_edit_keep_their_voice_flag() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent_thread = w.thread(Some(&p), "Forecast agent");
    let agent = World::agent(&agent_thread);
    let d = deliverable_of(
        &w.ok(
            agent.clone(),
            Command::DeliverableRegister(DeliverableRegister { name: Some("Q3.xlsx".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() }),
        ),
    )
    .0;
    commit(&mut w, agent.clone(), &d, 1);
    let spoken = |body: &str, send: bool| Command::DeliverableNoteAdd(DeliverableNoteAdd { deliverable: d.clone(), revision: None, selector: DeliverableSelector::Whole, body: body.into(), send, thread: None, voice: true, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });

    // A draft said aloud, then edited by hand: the mark goes; edited by voice again, it is back.
    let draft = note_of(&w.ok(human.clone(), spoken("make the header bolder", false)));
    assert!(note(&w, &draft).voice);
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Make the header bold".into()), ..update(&draft) }));
    assert!(!note(&w, &draft).voice, "rewritten by hand");
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Make the header bold and blue".into()), voice: true, ..update(&draft) }));
    assert!(note(&w, &draft).voice);
    // Only the flag changing is a change too: told once.
    let unmarked = w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Make the header bold and blue".into()), ..update(&draft) }));
    assert_eq!(events_of(&unmarked.events, EventKind::DeliverableNoteUpdated).len(), 1);
    assert!(!note(&w, &draft).voice);

    // A typed note has no flag at all in what is read; a spoken one says so.
    let typed = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Round to thousands", true)));
    let sent = note_of(&w.ok(human.clone(), spoken("check the growth rate", true)));
    let read_back = read(&w, &agent, "deliverables.notes", json!({ "deliverable": d }));
    let row = |id: &DeliverableNoteId| read_back["notes"].as_array().unwrap().iter().find(|n| n["id"] == id.as_str()).cloned().unwrap();
    assert_eq!(row(&sent)["voice"], true);
    assert!(row(&typed).get("voice").is_none(), "{}", row(&typed));
    assert_eq!(row(&sent)["body"], "check the growth rate", "the words alone");

    // A reply said aloud is marked; one typed is not.
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("actually eight percent".into()), voice: true, ..update(&sent) }));
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Fixed".into()), ..update(&sent) }));
    let replies = note(&w, &sent).replies;
    assert_eq!(replies.iter().map(|r| r.voice).collect::<Vec<_>>(), [true, false]);
    assert!(note(&w, &sent).voice, "a reply never changes the note's own mark");
    let few = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "limit": 5 }));
    let replied = few["notes"].as_array().unwrap().iter().find(|n| n["id"] == sent.as_str()).unwrap();
    assert_eq!(replied["replies"][0]["voice"], true);
    assert!(replied["replies"][1].get("voice").is_none());

    // The flag alone says nothing: it marks a body or a reply, one at a time.
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { voice: true, ..update(&sent) })), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Resolved), voice: true, ..update(&sent) })), Rejected::Invalid { .. }));
    let both = DeliverableNoteUpdate { body: Some("check the growth rate again".into()), reply: Some("and this".into()), voice: true, ..update(&sent) };
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(both)), Rejected::Invalid { .. }));

    // Only a person dictates: an agent's `voice` is refused on a note, a body and a reply, and nothing is written.
    let agents_note = Command::DeliverableNoteAdd(DeliverableNoteAdd { deliverable: d.clone(), revision: None, selector: DeliverableSelector::Whole, body: "from the agent".into(), send: true, thread: None, voice: true, files: Vec::new(), stored: Vec::new(), refs: Vec::new() });
    assert!(matches!(w.refused(agent.clone(), agents_note), Rejected::NotAllowed { .. }));
    let own = note_of(&w.ok(agent.clone(), note_add(&d, DeliverableSelector::Whole, "Agent's own", false)));
    assert!(matches!(w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Agent's own, again".into()), voice: true, ..update(&own) })), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("spoken?".into()), voice: true, ..update(&sent) })), Rejected::NotAllowed { .. }));
    assert_eq!((note(&w, &own).body.as_str(), note(&w, &sent).replies.len()), ("Agent's own", 2), "nothing written");
}

// ------------------------------------------- answers from a push notification

/// An approval a thread outside any project raises: the member's, in Inbox.
fn raise_approval(w: &mut World, thread: &ThreadId) -> AskId {
    raise_approval_titled(w, thread, "Share the Q3 forecast?")
}

/// [`raise_approval`] under its own title: the very same ask raised again
/// while the first is open is a retry of it (`ask.raise` gives the first
/// back), so two open at once differ.
fn raise_approval_titled(w: &mut World, thread: &ThreadId, title: &str) -> AskId {
    let command: Command = serde_json::from_value(json!({
        "name": "ask.raise",
        "args": {
            "title": title,
            "context": "The forecast agent finished the Q3 forecast spreadsheet. Approving shares the file with finance; declining keeps it here for another pass. I recommend reviewing the cells it changed first.",
            "parts": [{ "id": "p1", "kind": "approve", "action": "Share the forecast", "does": "Sends the file to finance.", "where": "finance", "undo": "Ask finance to delete it." }]
        }
    }))
    .unwrap();
    made(&w.ok(World::agent(thread), command))
}

/// A deliverable of no project, registered by the thread that works on it
/// (one outside any project sees its own alone) at its first revision.
fn registered_by(w: &mut World, worker: Actor) -> DeliverableId {
    let d = deliverable_of(&register_in(w, worker.clone(), None, "Q3 forecast.xlsx", artifact()).expect("registered")).0;
    commit(w, worker, &d, 1);
    d
}

fn pin_on(w: &mut World, by: Actor, ask: &AskId, deliverables: &[&DeliverableId]) {
    let deliverables = deliverables.iter().map(|d| DeliverableRefBlock { deliverable: (*d).clone(), revision: None, compare_from: None, title: None, summary: None }).collect();
    w.ok(by, Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables }));
}

fn answer_through(ask: &AskId, value: AnswerValue, through: &str) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value,
        through: through.into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn one_answer(ask: &AskId) -> OneAnswer {
    serde_json::from_value(json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" } })).unwrap()
}

const PINNED_PUSH_REFUSED: &str = "asks with pinned deliverables cannot be answered from a push notification: open the ask in Inbox to review the pinned files first";

fn refused_for_pins(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::PinnedPush { reason } if reason == PINNED_PUSH_REFUSED)
}

fn still_open(w: &World, ask: &AskId) {
    let row = w.ask(ask);
    assert_eq!(row.state, AskState::Open, "{ask} is still open");
    assert!(row.parts.iter().all(|p| p.answer.is_none()), "{ask} has no answer");
}

/// An ask showing pinned files is never answered from a push notification's
/// buttons, yes or no, however `push` is spelled; once its pins are cleared,
/// or through the app, it is answered as any other.
#[test]
fn an_ask_with_pinned_deliverables_is_never_answered_from_a_push_notification() {
    let mut w = World::new();
    let human = w.member();
    let worker_thread = w.thread(None, "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = registered_by(&mut w, worker.clone());

    let pinned = raise_approval(&mut w, &worker_thread);
    assert!(w.ask(&pinned).for_hive.is_none(), "the premise: the member's ask");
    pin_on(&mut w, worker.clone(), &pinned, &[&d]);
    for (value, through) in [(AnswerValue::Yes, "push"), (AnswerValue::No, "push"), (AnswerValue::Yes, " PUSH "), (AnswerValue::No, "Push")] {
        let refused = w.refused(human.clone(), answer_through(&pinned, value.clone(), through));
        assert!(refused_for_pins(&refused), "{value:?} through {through:?}: {refused:?}");
        still_open(&w, &pinned);
    }
    // Through the app, the pinned files in view: answered.
    w.ok(human.clone(), answer_through(&pinned, AnswerValue::Yes, "the app"));
    assert_eq!(w.ask(&pinned).state, AskState::Answered);

    // Nothing pinned: a push answers it.
    let unpinned = raise_approval(&mut w, &worker_thread);
    w.ok(human.clone(), answer_through(&unpinned, AnswerValue::Yes, "push"));
    assert_eq!(w.ask(&unpinned).state, AskState::Answered);

    // Pinned, then every pin cleared: a push answers it again.
    let cleared = raise_approval(&mut w, &worker_thread);
    pin_on(&mut w, worker.clone(), &cleared, &[&d]);
    assert!(refused_for_pins(&w.refused(human.clone(), answer_through(&cleared, AnswerValue::No, "push"))));
    pin_on(&mut w, worker.clone(), &cleared, &[]);
    w.ok(human.clone(), answer_through(&cleared, AnswerValue::No, "push"));
    assert_eq!(w.ask(&cleared).state, AskState::Answered);
}

/// An ask raised with its deliverables is refused a push's answer from the
/// moment it is raised: nothing is pinned after it, so no push can come
/// first.
#[test]
fn an_ask_raised_with_deliverables_is_never_answered_from_a_push_notification() {
    let mut w = World::new();
    let human = w.member();
    let worker = World::agent(&w.thread(None, "Forecast agent"));
    let d = registered_by(&mut w, worker.clone());
    let command: Command = serde_json::from_value(json!({
        "name": "ask.raise",
        "args": {
            "title": "Share the Q3 forecast?",
            "context": "The forecast agent finished the Q3 forecast spreadsheet. Approving shares the file with finance; declining keeps it here for another pass.",
            "parts": [{ "id": "p1", "kind": "approve", "action": "Share the forecast", "does": "Sends the file to finance.", "where": "finance", "undo": "Ask finance to delete it." }],
            "deliverables": [{ "deliverable": d }]
        }
    }))
    .unwrap();
    let ask = raised(&w.ok(worker, command));
    assert!(ask.for_hive.is_none(), "the premise: the member's ask");

    for value in [AnswerValue::Yes, AnswerValue::No] {
        let refused = w.refused(human.clone(), answer_through(&ask.id, value.clone(), "push"));
        assert!(refused_for_pins(&refused), "{value:?}: {refused:?}");
        still_open(&w, &ask.id);
    }
    w.ok(human, answer_through(&ask.id, AnswerValue::Yes, "the app"));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
}

/// A batch from a push notification holding one ask with pinned files is
/// refused whole: neither ask is answered.
#[test]
fn a_push_batch_holding_a_pinned_ask_is_refused_whole() {
    let mut w = World::new();
    let human = w.member();
    let worker_thread = w.thread(None, "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = registered_by(&mut w, worker.clone());
    let unpinned = raise_approval(&mut w, &worker_thread);
    let pinned = raise_approval_titled(&mut w, &worker_thread, "Share the Q4 forecast?");
    pin_on(&mut w, worker.clone(), &pinned, &[&d]);

    let batch = |through: &str| Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), answers: vec![one_answer(&unpinned), one_answer(&pinned)], through: through.into(), kept_files: Vec::new() });
    let refused = w.refused(human.clone(), batch("push"));
    assert!(refused_for_pins(&refused), "{refused:?}");
    still_open(&w, &unpinned);
    still_open(&w, &pinned);
    // The same batch through the app answers both.
    w.ok(human, batch("the app"));
    assert_eq!((w.ask(&unpinned).state, w.ask(&pinned).state), (AskState::Answered, AskState::Answered));
}

/// One who may not answer an ask at all is told so, never whether the ask
/// shows pinned files.
#[test]
fn one_who_may_not_answer_is_refused_before_pins_are_looked_at() {
    let mut w = World::new();
    let worker_thread = w.thread(None, "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = registered_by(&mut w, worker.clone());
    let pinned = raise_approval(&mut w, &worker_thread);
    pin_on(&mut w, worker.clone(), &pinned, &[&d]);

    let other = World::agent(&w.thread(None, "Someone else"));
    let refused = w.refused(other, answer_through(&pinned, AnswerValue::Yes, "push"));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.starts_with("member-only ask")), "{refused:?}");
    still_open(&w, &pinned);
}

// ------------------------------------------------- threaded notes (#36396)

/// A deliverable of an agent's thread with one committed revision, and a
/// person's note sent to it: (world, person, agent, its thread, the
/// deliverable, the note).
fn sent_note_world() -> (World, Actor, Actor, ThreadId, DeliverableId, DeliverableNoteId) {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent_thread = w.thread(Some(&p), "Forecast agent");
    let agent = World::agent(&agent_thread);
    let d = deliverable_of(
        &w.ok(
            agent.clone(),
            Command::DeliverableRegister(DeliverableRegister { name: Some("Q3.csv".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() }),
        ),
    )
    .0;
    commit(&mut w, agent.clone(), &d, 1);
    let n = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Round to thousands", true)));
    (w, human, agent, agent_thread, d, n)
}

fn batch_reply(note: &DeliverableNoteId, body: &str, reopen: bool) -> NoteBatchReply {
    NoteBatchReply { note: note.clone(), body: body.into(), voice: false, reopen, files: Vec::new(), stored: Vec::new(), refs: Vec::new() }
}

fn send_replies(deliverable: &DeliverableId, replies: Vec<NoteBatchReply>) -> Command {
    Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: deliverable.clone(), notes: Some(Vec::new()), thread: None, edits_from: None, text: None, replies })
}

/// Resolving stamps who and when; opening it again clears both, and each
/// change says what it was (`previous_status`, `resolved`, `reopened`).
#[test]
fn resolving_a_note_stamps_who_and_when_and_reopening_clears_them() {
    let (mut w, human, agent, _, _, n) = sent_note_world();
    let resolved = w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Done".into()), status: Some(NoteStatus::Resolved), ..update(&n) }));
    let row = note(&w, &n);
    assert_eq!((row.status, row.resolved_by.as_ref(), row.resolved_at), (NoteStatus::Resolved, Some(&agent), Some(w.now)));
    let told = &events_of(&resolved.events, EventKind::DeliverableNoteUpdated)[0];
    assert_eq!((told.detail["previous_status"].as_str(), told.detail["resolved"].as_bool(), told.detail["reopened"].as_bool()), (Some("open"), Some(true), Some(false)));
    assert_eq!((told.detail["replied"].as_bool(), told.detail["reply_index"].as_u64()), (Some(true), Some(0)));
    assert!(told.detail.get("batch").is_none(), "a reply of its own, outside a send");
    let reopened = w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Open), ..update(&n) }));
    let row = note(&w, &n);
    assert_eq!((row.status, row.resolved_by, row.resolved_at), (NoteStatus::Open, None, None));
    let told = &events_of(&reopened.events, EventKind::DeliverableNoteUpdated)[0];
    assert_eq!((told.detail["previous_status"].as_str(), told.detail["reopened"].as_bool(), told.detail["replied"].as_bool()), (Some("resolved"), Some(true), Some(false)));
    assert!(told.detail["reply_index"].is_null());
    // Stored without the marks once open: older builds read it alike.
    let stored = serde_json::to_value(note(&w, &n)).unwrap();
    assert!(stored.get("resolved_by").is_none() && stored.get("resolved_at").is_none(), "{stored}");
}

/// Replies alone are a send: written in order, said in one
/// `deliverable.notes_sent` that names each by where it sits.
#[test]
fn a_reply_only_batch_is_sent_in_one_wake() {
    let (mut w, human, agent, agent_thread, d, n) = sent_note_world();
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Which column?".into()), ..update(&n) }));
    let sent = w.ok(human.clone(), send_replies(&d, vec![batch_reply(&n, "Column C", false), batch_reply(&n, "And D", false)]));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &sent.output else { panic!("{:?}", sent.output) };
    assert!(batch.notes.is_empty());
    assert_eq!((batch.replied_notes.clone(), batch.summary.as_str(), batch.thread.as_ref()), (vec![n.clone(), n.clone()], "2 replies", Some(&agent_thread)));
    let told = events_of(&sent.events, EventKind::DeliverableNotesSent);
    assert_eq!(told.len(), 1, "one wake");
    assert_eq!(told[0].detail["replies"], json!([{ "note": n, "reply_index": 1, "reopened": false }, { "note": n, "reply_index": 2, "reopened": false }]));
    let updated = events_of(&sent.events, EventKind::DeliverableNoteUpdated);
    assert_eq!(updated.len(), 2);
    assert!(updated.iter().all(|e| e.detail["batch"] == json!(true)), "a send's replies wake with the send alone");
    let row = note(&w, &n);
    assert_eq!(row.replies.iter().map(|r| r.body.as_str()).collect::<Vec<_>>(), ["Which column?", "Column C", "And D"]);
    assert_eq!(row.replies[1].author, human);
    // Nothing at all is still refused.
    assert!(matches!(w.refused(human.clone(), send_replies(&d, Vec::new())), Rejected::Invalid { .. }));
    // A blank reply, a draft, or another deliverable's note is refused.
    assert!(matches!(w.refused(human.clone(), send_replies(&d, vec![batch_reply(&n, "  ", false)])), Rejected::Invalid { .. }));
    let draft = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Later", false)));
    assert!(matches!(w.refused(human.clone(), send_replies(&d, vec![batch_reply(&draft, "x", false)])), Rejected::Invalid { .. }));
    let other = deliverable_of(&register_in(&mut w, agent.clone(), None, "Other", artifact()).expect("registered")).0;
    commit(&mut w, agent.clone(), &other, 1);
    let elsewhere = note_of(&w.ok(human.clone(), note_add(&other, DeliverableSelector::Whole, "x", true)));
    assert!(not_found(&w.refused(human.clone(), send_replies(&d, vec![batch_reply(&elsewhere, "x", false)]))));
    // Only a person marks a reply dictated.
    let spoken = NoteBatchReply { voice: true, ..batch_reply(&n, "said aloud", false) };
    assert!(matches!(w.refused(agent.clone(), send_replies(&d, vec![spoken])), Rejected::NotAllowed { .. }));
}

/// `reopen` opens a resolved note again in the same write as its reply,
/// clearing who resolved it; on an open note it changes nothing else.
#[test]
fn a_batch_reply_reopens_a_resolved_note_atomically() {
    let (mut w, human, agent, _, d, n) = sent_note_world();
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Rounded".into()), status: Some(NoteStatus::Resolved), ..update(&n) }));
    let draft = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Also the totals", false)));
    // A draft and a reply that reopens, together.
    let sent = w.ok(
        human.clone(),
        Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: d.clone(), notes: None, thread: None, edits_from: None, text: None, replies: vec![batch_reply(&n, "Not quite: row 9", true)] }),
    );
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &sent.output else { panic!() };
    assert_eq!((batch.notes.clone(), batch.summary.as_str()), (vec![draft.clone()], "1 note · 1 reply"));
    let told = events_of(&sent.events, EventKind::DeliverableNotesSent);
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].detail["replies"][0]["reopened"], true);
    let row = note(&w, &n);
    assert_eq!((row.status, row.resolved_by, row.resolved_at, row.replies.len()), (NoteStatus::Open, None, None, 2));
    let updated = &events_of(&sent.events, EventKind::DeliverableNoteUpdated)[0];
    assert_eq!((updated.detail["previous_status"].as_str(), updated.detail["reopened"].as_bool()), (Some("resolved"), Some(true)));
    // On an open note `reopen` is a reply and nothing more.
    let again = w.ok(human.clone(), send_replies(&d, vec![batch_reply(&n, "row 9, column C", true)]));
    assert_eq!(events_of(&again.events, EventKind::DeliverableNotesSent)[0].detail["replies"][0]["reopened"], false);
    assert_eq!(note(&w, &n).status, NoteStatus::Open);
}

/// A reply sent with a batch carries files and references as a reply of
/// its own does (`note_update`), and may then have no words: here it also
/// reopens the resolved note, all in one write. What the hub did not keep,
/// and a reference no thread of the note may see, refuse the whole send.
#[test]
fn a_batch_reply_of_attachments_alone_reopens_and_keeps_them() {
    let (mut w, human, agent, _, d, n) = sent_note_world();
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Rounded".into()), status: Some(NoteStatus::Resolved), ..update(&n) }));
    let project = find(&w, &d).project.expect("the agent's project");
    let ledger = w.thread(Some(&project), "Ledger");
    let shot = kept(7);
    let reply = NoteBatchReply { files: vec![shot.id.clone()], stored: vec![shot.clone()], refs: vec![thread_ref(&ledger)], ..batch_reply(&n, "", true) };
    let sent = w.ok(human.clone(), send_replies(&d, vec![reply.clone()]));
    let Output::Deliverable { deliverable: DeliverableOut::Batch(batch) } = &sent.output else { panic!("{:?}", sent.output) };
    assert_eq!(batch.replied_notes, vec![n.clone()]);
    let row = note(&w, &n);
    assert_eq!((row.status, row.resolved_by.as_ref()), (NoteStatus::Open, None), "reopened with the reply");
    let last = row.replies.last().expect("the reply");
    assert_eq!((last.body.as_str(), last.files.clone(), last.stored.clone()), ("", vec![shot.id.clone()], vec![shot.clone()]));
    assert_eq!(last.refs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [ledger.as_str()]);
    let told = &events_of(&sent.events, EventKind::DeliverableNoteUpdated)[0];
    assert_eq!((told.detail["attached"].as_bool(), told.detail["reopened"].as_bool(), told.detail["batch"].as_bool()), (Some(true), Some(true), Some(true)));
    // Nothing kept by the hub for a named file, or a stored file not named: refused, nothing written.
    let before = note(&w, &n).replies.len();
    let unkept = NoteBatchReply { stored: Vec::new(), ..reply.clone() };
    assert!(matches!(w.refused(human.clone(), send_replies(&d, vec![unkept])), Rejected::Invalid { .. }));
    let smuggled = NoteBatchReply { files: Vec::new(), refs: Vec::new(), ..reply.clone() };
    assert!(matches!(w.refused(human.clone(), send_replies(&d, vec![smuggled])), Rejected::Invalid { .. }));
    // Blank with nothing attached is still refused.
    assert!(matches!(w.refused(human.clone(), send_replies(&d, vec![batch_reply(&n, "  ", false)])), Rejected::Invalid { .. }));
    assert_eq!(note(&w, &n).replies.len(), before, "nothing written by a refused send");
}

/// An ask's answer carries replies on its pinned deliverables' notes in the
/// same one wake as that deliverable's drafts.
#[test]
fn an_answer_carries_replies_on_pinned_notes() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let ask = raise(&mut w, &worker_thread);
    w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(r1), compare_from: None, title: None, summary: None }] }));
    let n = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Check C14", true)));
    w.ok(worker.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Checked".into()), status: Some(NoteStatus::Resolved), ..update(&n) }));
    let other = register(&mut w, Some(&p), "Unpinned");
    commit(&mut w, human.clone(), &other, 1);
    let unpinned = note_of(&w.ok(human.clone(), note_add(&other, DeliverableSelector::Whole, "x", true)));
    let answer = |replies: Vec<NoteBatchReply>| Command::DeliverableAnswerReview(DeliverableAnswerReview { ask: ask.clone(), part: None, edited_revision: None, attached_note_ids: Vec::new(), return_edits: false, replies });
    assert!(not_found(&w.refused(human.clone(), answer(vec![batch_reply(&unpinned, "x", false)]))));
    let reviewed = w.ok(human.clone(), answer(vec![batch_reply(&n, "Still off by one", true)]));
    let told = events_of(&reviewed.events, EventKind::DeliverableNotesSent);
    assert_eq!(told.len(), 1, "one wake for the deliverable");
    assert_eq!(told[0].detail["replies"], json!([{ "note": n, "reply_index": 1, "reopened": true }]));
    assert_eq!(told[0].detail["thread"], worker_thread.as_str());
    assert_eq!(note(&w, &n).status, NoteStatus::Open);
}

/// A pin that names no revision on a deliverable with no head yet shows
/// its newest proposal; with a head, the head as ever.
#[test]
fn a_pin_without_a_revision_falls_back_to_the_newest_proposal() {
    let mut w = World::new();
    let p = w.project("Finance");
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let _older = propose(&mut w, worker.clone(), &d, 1);
    let newest = propose(&mut w, worker.clone(), &d, 2);
    assert!(find(&w, &d).head_revision.is_none());
    let ask = raise(&mut w, &worker_thread);
    let pin = |w: &mut World| w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: None, compare_from: None, title: None, summary: None }] }));
    let ask_rev = |w: &World| w.store.find::<Ask>(ask.as_str()).unwrap().expect("the ask").rev;
    let before = ask_rev(&w);
    pin(&mut w);
    let human = w.member();
    let pins = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!(pins["deliverables"][0]["revision"], newest.as_str(), "{pins}");
    // A pin moves its ask's row (#36396 P2-4): an open ask reads its pins again at once.
    let pinned_once = ask_rev(&w);
    assert!(pinned_once > before, "{before:?} -> {pinned_once:?}");
    let head = commit(&mut w, worker.clone(), &d, 3);
    pin(&mut w);
    let pins = read(&w, &human, "deliverables.pins", json!({ "ask": ask }));
    assert_eq!(pins["deliverables"][0]["revision"], head.as_str(), "{pins}");
    assert!(ask_rev(&w) > pinned_once, "pinned again: moved again");
    let state = w.store.find::<Ask>(ask.as_str()).unwrap().expect("the ask").state;
    assert_eq!(state, AskState::Open, "only its revision moves");
}

/// A pin made again on a notice moves the notice's row (#36396 P2-4), so an
/// open Notice Focus or Inbox card reads its pins again at once.
#[test]
fn a_pin_moves_its_notices_row() {
    let mut w = World::new();
    let p = w.project("Finance");
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let notice: NoticeId = made(&w.ok(worker.clone(), Command::NoticePost(NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: "Q3 forecast".into(), key: None, project: Some(p.clone()), thread: None, supersedes: Vec::new() })));
    let pin = |w: &mut World, revision: &DeliverableRevisionId| w.ok(worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: Some(notice.clone()), ask: None, deliverables: vec![DeliverableRefBlock { deliverable: d.clone(), revision: Some(revision.clone()), compare_from: None, title: None, summary: None }] }));
    let notice_row = |w: &World| w.store.find::<Notice>(notice.as_str()).unwrap().expect("the notice");
    let before = notice_row(&w);
    pin(&mut w, &r1);
    let once = notice_row(&w);
    assert!(once.rev > before.rev);
    let r2 = propose(&mut w, worker.clone(), &d, 2);
    pin(&mut w, &r2);
    let twice = notice_row(&w);
    assert!(twice.rev > once.rev, "a proposal pinned over the head moves it too");
    assert_eq!((twice.text.as_str(), twice.at), (before.text.as_str(), before.at), "nothing else of it moves");
}

/// `include_replies` gives whole threads on pages past ten (at most 50);
/// `note` reads one note's whole thread.
#[test]
fn notes_read_whole_threads_with_include_replies_or_note() {
    let (mut w, human, agent, _, d, first) = sent_note_world();
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("On it".into()), ..update(&first) }));
    for i in 0..11 {
        w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, &format!("note {i}"), true));
    }
    let page = read(&w, &human, "deliverables.notes", json!({ "deliverable": d }));
    assert_eq!(page["notes"].as_array().unwrap().len(), 12);
    assert!(page["notes"][0].get("replies").is_none(), "past ten, counts alone: {}", page["notes"][0]);
    assert_eq!(page["notes"][0]["reply_count"], 1);
    let whole = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "include_replies": true }));
    assert_eq!(whole["notes"].as_array().unwrap().len(), 12);
    assert_eq!(whole["notes"][0]["replies"][0]["body"], "On it");
    // Said back when honoured, so a client knows (an older hub ignores the
    // field and says nothing); a plain read never says it.
    assert_eq!(whole["include_replies"], true);
    assert!(page.get("include_replies").is_none(), "{page}");
    let capped = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "include_replies": true, "limit": 100 }));
    assert_eq!(capped["notes"].as_array().unwrap().len(), 12, "a page of at most 50 holds them all");
    let one = read(&w, &human, "deliverables.notes", json!({ "deliverable": d, "note": first, "limit": 50 }));
    assert_eq!(ids(&one, "notes"), [first.as_str()]);
    assert_eq!(one["notes"][0]["replies"][0]["body"], "On it");
}

/// Older events and rows, written before replies went with sends, read
/// alike: the new fields default and are left out when empty.
#[test]
fn threaded_note_fields_are_additive_on_the_wire() {
    let old_batch = json!({ "deliverable": DeliverableId::from_ulid(ulid::Ulid::new()), "notes": null });
    let parsed: DeliverableNoteSendBatch = serde_json::from_value(old_batch).unwrap();
    assert!(parsed.replies.is_empty());
    assert!(serde_json::to_value(&parsed).unwrap().get("replies").is_none());
    let args: DeliverableNotesArgs = serde_json::from_value(json!({ "deliverable": DeliverableId::from_ulid(ulid::Ulid::new()) })).unwrap();
    assert!(args.note.is_none() && !args.include_replies);
    let reply: NoteBatchReply = serde_json::from_value(json!({ "note": DeliverableNoteId::from_ulid(ulid::Ulid::new()), "body": "x" })).unwrap();
    assert!(!reply.voice && !reply.reopen);
    let said = serde_json::to_value(&reply).unwrap();
    assert!(said.get("voice").is_none() && said.get("reopen").is_none());
}

// ------------------------------------------------- outcome linking (register)

fn link(deliverable: &DeliverableId, outcome: &OutcomeId) -> Command {
    Command::DeliverableRegister(DeliverableRegister { deliverable: Some(deliverable.clone()), outcome: Some(outcome.clone()), ..Default::default() })
}

fn link_by_source(project: &ProjectId, source: &DeliverableSource, outcome: &OutcomeId) -> Command {
    Command::DeliverableRegister(DeliverableRegister { project: Some(project.clone()), source: Some(source.clone()), outcome: Some(outcome.clone()), ..Default::default() })
}

fn linked_of(applied: &Applied) -> (DeliverableId, bool, Option<OutcomeId>) {
    match &applied.output {
        Output::Deliverable { deliverable: DeliverableOut::Registered { deliverable, created, outcome, .. } } => (deliverable.clone(), *created, outcome.clone()),
        other => panic!("not a registration: {other:?}"),
    }
}

fn listed_under(w: &World, outcome: &OutcomeId) -> Vec<String> {
    ids(&read(w, &w.member(), "deliverables.list", json!({ "outcome": outcome, "include_archived": true })), "deliverables")
}

/// The one event a link or a move tells: a registration `linked` to
/// `outcome`, at the revision the row is written at.
fn told_linked(applied: &Applied, w: &World, d: &DeliverableId, outcome: &OutcomeId) {
    let told = events_of(&applied.events, EventKind::DeliverableRegistered);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    assert_eq!((&told[0].detail["linked"], &told[0].detail["outcome"]), (&json!(true), &json!(outcome)), "{:?}", told[0].detail);
    assert_eq!(applied.revision, find(w, d).rev, "the row is at the link's revision");
}

fn outcome_not_found(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::NotFound { row } if row.kind == RowKind::Outcome)
}

#[test]
fn a_deliverable_there_already_is_linked_to_an_outcome_by_its_id() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let before = find(&w, &d);
    assert_eq!(before.outcome, None);
    w.pass(MINUTE);
    let linked = w.ok(w.member(), link(&d, &out_a));
    assert_eq!(linked_of(&linked), (d.clone(), false, Some(out_a.clone())));
    told_linked(&linked, &w, &d, &out_a);
    let row = find(&w, &d);
    assert_eq!(row.outcome.as_ref(), Some(&out_a));
    assert!(row.rev > before.rev, "the link is written");
    assert_eq!(row.updated_at, before.updated_at, "it keeps its place among its thread's turns");
    let got = w.store.deliverable_get(&w.member(), &DeliverableGetArgs { deliverable: d.clone() }).unwrap();
    assert_eq!(got["deliverable"]["outcome"], json!(out_a));
    assert_eq!(listed_under(&w, &out_a), [d.as_str()]);
}

#[test]
fn a_deliverable_there_already_is_linked_to_an_outcome_by_its_source() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let source = artifact();
    let member = w.member();
    let (d, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap());
    // Neither `name` nor `media_type`: the source finds the one there.
    let linked = w.ok(member, link_by_source(&p, &source, &out_a));
    assert_eq!(linked_of(&linked), (d.clone(), false, Some(out_a.clone())));
    told_linked(&linked, &w, &d, &out_a);
    assert_eq!(listed_under(&w, &out_a), [d.as_str()]);
}

#[test]
fn linking_to_the_outcome_it_has_writes_nothing_even_archived() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let source = artifact();
    let member = w.member();
    let (d, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap());
    w.ok(member.clone(), link(&d, &out_a));
    let before = find(&w, &d);
    for command in [link(&d, &out_a), link_by_source(&p, &source, &out_a)] {
        let again = w.ok(member.clone(), command);
        assert_eq!(linked_of(&again), (d.clone(), false, Some(out_a.clone())));
        assert!(again.events.is_empty(), "{:?}", again.events);
        let row = find(&w, &d);
        assert_eq!((row.rev, row.updated_at), (before.rev, before.updated_at), "nothing written");
    }
    w.ok(member.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true }));
    let archived = find(&w, &d);
    for command in [link(&d, &out_a), link_by_source(&p, &source, &out_a)] {
        let again = w.ok(member.clone(), command);
        assert_eq!(linked_of(&again).2, Some(out_a.clone()));
        assert!(again.events.is_empty());
        assert_eq!(find(&w, &d).rev, archived.rev, "an archived one linked as it is writes nothing");
    }
}

#[test]
fn a_source_never_moves_a_deliverable_linked_elsewhere() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let out_b = w.outcome(&p, "Plan Q4");
    let source = artifact();
    let member = w.member();
    let (d, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap());
    w.ok(member.clone(), link(&d, &out_a));
    let before = find(&w, &d);
    let refused = w.refused(member, link_by_source(&p, &source, &out_b));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("leave `outcome` out to fetch it") && reason.contains("`deliverable_register` with `deliverable`")), "{refused:?}");
    let row = find(&w, &d);
    assert_eq!((row.outcome.as_ref(), row.rev), (Some(&out_a), before.rev));
}

#[test]
fn a_deliverable_named_by_its_id_moves_to_another_outcome() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let out_b = w.outcome(&p, "Plan Q4");
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    w.ok(w.member(), link(&d, &out_a));
    let before = find(&w, &d);
    w.pass(MINUTE);
    let moved = w.ok(w.member(), link(&d, &out_b));
    assert_eq!(linked_of(&moved), (d.clone(), false, Some(out_b.clone())));
    told_linked(&moved, &w, &d, &out_b);
    let row = find(&w, &d);
    assert_eq!(row.outcome.as_ref(), Some(&out_b));
    assert!(row.rev > before.rev, "the move is written, after the link's own revision");
    assert_eq!(row.updated_at, before.updated_at, "it keeps its place among its thread's turns");
    assert!(listed_under(&w, &out_a).is_empty());
    assert_eq!(listed_under(&w, &out_b), [d.as_str()]);
}

#[test]
fn an_unknown_another_projects_or_a_projectless_outcome_is_not_there() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let out_q = w.outcome(&q, "Contracts");
    let ghost = OutcomeId::from_ulid(ulid::Ulid::new());
    let source = artifact();
    let member = w.member();
    let (d, _) = deliverable_of(&register_in(&mut w, member.clone(), Some(&p), "Q3 forecast.xlsx", source.clone()).unwrap());
    let loose = register(&mut w, None, "Loose notes");
    let before = (find(&w, &d), find(&w, &loose));
    for outcome in [&ghost, &out_q] {
        assert!(outcome_not_found(&w.refused(member.clone(), link(&d, outcome))));
        assert!(outcome_not_found(&w.refused(member.clone(), link_by_source(&p, &source, outcome))));
        assert!(outcome_not_found(&w.refused(member.clone(), link(&loose, outcome))));
    }
    let out_p = w.outcome(&p, "Close Q3");
    assert!(outcome_not_found(&w.refused(member, link(&loose, &out_p))), "a deliverable outside projects has no outcome");
    assert_eq!((find(&w, &d), find(&w, &loose)), before, "nothing written");
}

#[test]
fn an_archived_deliverable_is_fetched_but_never_linked_anew() {
    let mut w = World::new();
    let p = w.project("Finance");
    let out_a = w.outcome(&p, "Close Q3");
    let out_b = w.outcome(&p, "Plan Q4");
    let unlinked = register(&mut w, Some(&p), "Unlinked.xlsx");
    let linked = register(&mut w, Some(&p), "Linked.xlsx");
    w.ok(w.member(), link(&linked, &out_a));
    for d in [&unlinked, &linked] {
        w.ok(w.member(), Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived: true }));
    }
    let refused = w.refused(w.member(), link(&unlinked, &out_b));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("archived")), "{refused:?}");
    let refused = w.refused(w.member(), link(&linked, &out_b));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("archived")), "{refused:?}");
    assert_eq!((find(&w, &unlinked).outcome, find(&w, &linked).outcome), (None, Some(out_a.clone())));
    let fetched = w.ok(w.member(), Command::DeliverableRegister(DeliverableRegister { deliverable: Some(linked.clone()), ..Default::default() }));
    assert_eq!(linked_of(&fetched), (linked.clone(), false, Some(out_a)));
    assert!(fetched.events.is_empty());
}

#[test]
fn a_deliverable_the_caller_may_not_see_is_not_there_whatever_outcome_it_names() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let out_q = w.outcome(&q, "Contracts");
    let elsewhere = World::agent(&w.thread(Some(&q), "Elsewhere"));
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let before = find(&w, &d);
    let refused = w.refused(elsewhere, link(&d, &out_q));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Deliverable), "{refused:?}");
    assert_eq!(find(&w, &d), before);
}

#[test]
fn a_projects_thread_links_its_own_deliverables_to_its_own_projects_outcomes_alone() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let out_a = w.outcome(&p, "Close Q3");
    let out_b = w.outcome(&p, "Plan Q4");
    let out_q = w.outcome(&q, "Contracts");
    let mine = World::agent(&w.thread(Some(&p), "Worker"));
    let source = artifact();
    // Registered by the thread itself, in its own project (left out).
    let (by_source, created) = deliverable_of(&register_in(&mut w, mine.clone(), None, "Q3 forecast.xlsx", source.clone()).unwrap());
    assert!(created);
    let by_id = register(&mut w, Some(&p), "Q4 plan.xlsx");

    // By its source, its project left out: its own.
    let linked = w.ok(mine.clone(), Command::DeliverableRegister(DeliverableRegister { source: Some(source.clone()), outcome: Some(out_a.clone()), ..Default::default() }));
    assert_eq!(linked_of(&linked), (by_source.clone(), false, Some(out_a.clone())));
    // By its id.
    let linked = w.ok(mine.clone(), link(&by_id, &out_b));
    assert_eq!(linked_of(&linked), (by_id.clone(), false, Some(out_b.clone())));
    assert_eq!((find(&w, &by_source).outcome, find(&w, &by_id).outcome), (Some(out_a.clone()), Some(out_b.clone())));

    // Another project's outcome reads as none, either way, and nothing moves.
    assert!(outcome_not_found(&w.refused(mine.clone(), link(&by_id, &out_q))));
    let by_source_again = Command::DeliverableRegister(DeliverableRegister { source: Some(source), outcome: Some(out_q.clone()), ..Default::default() });
    assert!(outcome_not_found(&w.refused(mine, by_source_again)));
    assert_eq!((find(&w, &by_source).outcome, find(&w, &by_id).outcome), (Some(out_a), Some(out_b)));
}

// ------------------------------------------ one file, written from many threads

/// A project with two of its threads, and an app build thread A made and
/// published its first revision of at `t1` (an AppDrop release: one
/// deliverable per source, kept as A's).
struct Shared {
    w: World,
    p: ProjectId,
    a: ThreadId,
    b: ThreadId,
    d: DeliverableId,
    r1: DeliverableRevisionId,
    t1: Millis,
}

fn app_build() -> DeliverableSource {
    DeliverableSource::Provider { provider: "appdrop".into(), external_id: "app_42".into(), url: None }
}

fn shared() -> Shared {
    let mut w = World::new();
    let p = w.project("Mobile");
    let a = w.thread(Some(&p), "Build A");
    let b = w.thread(Some(&p), "Build B");
    let (d, created) = deliverable_of(&register_in(&mut w, World::agent(&a), Some(&p), "Pill.ipa", app_build()).expect("registered"));
    assert!(created);
    w.pass(60_000);
    let t1 = w.now;
    let r1 = commit(&mut w, World::agent(&a), &d, 1);
    Shared { w, p, a, b, d, r1, t1 }
}

impl Shared {
    /// Thread B publishes onto the same source a minute on: the same
    /// deliverable, still A's.
    fn b_publishes(&mut self, n: u8) -> (DeliverableRevisionId, Millis) {
        self.w.pass(60_000);
        let (again, created) = deliverable_of(&register_in(&mut self.w, World::agent(&self.b), Some(&self.p), "Pill.ipa", app_build()).expect("registered"));
        assert_eq!((&again, created), (&self.d, false), "one deliverable per source");
        let at = self.w.now;
        (commit(&mut self.w, World::agent(&self.b), &self.d, n), at)
    }

    fn listed(&self, thread: &ThreadId) -> Value {
        read(&self.w, &self.w.member(), "deliverables.list", json!({ "thread": thread }))
    }

    /// What `thread` wrote of the file, as its list says.
    fn of(&self, thread: &ThreadId) -> Value {
        let listed = self.listed(thread);
        assert_eq!(ids(&listed, "deliverables"), [self.d.as_str()], "{listed}");
        listed["thread_revisions"][self.d.as_str()].clone()
    }
}

fn wrote(entry: &Value) -> (String, u64, String, Millis, u64, bool) {
    (
        entry["latest"]["id"].as_str().unwrap().to_owned(),
        entry["latest"]["seq"].as_u64().unwrap(),
        entry["latest"]["state"].as_str().unwrap().to_owned(),
        entry["earliest_at"].as_u64().unwrap() as Millis,
        entry["count"].as_u64().unwrap(),
        entry["other_thread_later"].as_bool().unwrap(),
    )
}

/// Thread B publishing a new build onto thread A's app: B's list holds the
/// file with B's build as its own (first and newest at B's time, nothing
/// after it); A's keeps the file with A's build, said to have another
/// thread's after it. The row itself is the same in both, and still A's.
#[test]
fn a_build_another_thread_publishes_is_listed_in_both_threads_each_with_its_own_revision() {
    let mut s = shared();
    let (r2, t2) = s.b_publishes(2);
    assert_eq!(wrote(&s.of(&s.b)), (r2.to_string(), 2, "committed".into(), t2, 1, false));
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, true));
    for thread in [&s.a, &s.b] {
        let row = &s.listed(thread)["deliverables"][0];
        assert_eq!(row["thread"], s.a.as_str(), "the file stays the thread's that made it");
        assert_eq!((row["head_revision"].as_str(), row["revision_count"].as_u64()), (Some(r2.as_str()), Some(2)));
        assert!(row.get("thread_revision").is_none(), "the row is the row, unchanged");
    }
    assert_eq!(s.of(&s.b)["latest"]["summary"], "revision 2");

    // B publishes again: B's first build stays its earliest, its newest is
    // the third; A's card is still on its own.
    let (r3, _) = s.b_publishes(3);
    assert_eq!(wrote(&s.of(&s.b)), (r3.to_string(), 3, "committed".into(), t2, 2, false));
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, true));
    assert_eq!(s.of(&s.b)["latest"]["parents"], json!([r2.as_str()]));
}

/// A, then B, then A again: A's newest is its second, with nothing after
/// it, and its first still its earliest; B's is pinned to its one build.
#[test]
fn ping_pong_between_two_threads_pins_only_the_one_written_over() {
    let mut s = shared();
    let (r2, _) = s.b_publishes(2);
    s.w.pass(60_000);
    let r3 = commit(&mut s.w, World::agent(&s.a), &s.d, 3);
    assert_eq!(wrote(&s.of(&s.a)), (r3.to_string(), 3, "committed".into(), s.t1, 2, false));
    let (latest, _, _, _, count, later) = wrote(&s.of(&s.b));
    assert_eq!((latest, count, later), (r2.to_string(), 1, true), "A wrote after B");
}

/// A person's edit after A's revision moves the file on in A as it always
/// has: never another thread's, so A's card is never held back for it. It
/// is in A's window: A's card is on it, A's own first its earliest.
#[test]
fn a_members_edit_never_pins_the_threads_card() {
    let mut s = shared();
    s.w.pass(60_000);
    let member = s.w.member();
    let r2 = commit(&mut s.w, member, &s.d, 2);
    assert_eq!(wrote(&s.of(&s.a)), (r2.to_string(), 2, "committed".into(), s.t1, 2, false));
    assert_eq!(find(&s.w, &s.d).revision_count, 2);
}

/// B's proposal on A's file, waiting and once turned down, is B's alone: A
/// stays on its own revision and B's newest is the proposal, as it stands.
#[test]
fn another_threads_proposal_never_takes_over_the_threads_card() {
    let mut s = shared();
    s.w.pass(60_000);
    let t2 = s.w.now;
    let p2 = propose(&mut s.w, World::agent(&s.b), &s.d, 2);
    assert_eq!(find(&s.w, &s.d).head_revision.as_ref(), Some(&s.r1), "a proposal leaves the head");
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, true));
    let b = s.of(&s.b);
    assert_eq!(wrote(&b), (p2.to_string(), 2, "proposed".into(), t2, 1, false));
    assert_eq!(b["latest"]["parents"], json!([s.r1.as_str()]), "its base, for a stale check");
    s.w.pass(60_000);
    let member = s.w.member();
    s.w.ok(member, Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p2.clone(), decision: ProposalDecision::Reject, superseded_by: None }));
    // Turned down, it never became the file: A follows the file again.
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, false));
    let b = s.of(&s.b);
    assert_eq!(wrote(&b), (p2.to_string(), 2, "rejected".into(), t2, 1, false));
    assert_eq!(b["latest"]["resolved_at"].as_u64(), Some(s.w.now as u64));
}

/// P2-1a: B's proposal holds A's card on A's revision only while it stands.
/// Once turned down, A's card is free again, and a person's edit after it
/// moves A's card on as any person's edit does.
#[test]
fn a_turned_down_proposal_of_another_thread_lets_the_threads_card_follow_the_file_again() {
    let mut s = shared();
    s.w.pass(60_000);
    let p2 = propose(&mut s.w, World::agent(&s.b), &s.d, 2);
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, true), "held while it stands");
    s.w.pass(60_000);
    let member = s.w.member();
    s.w.ok(member.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p2, decision: ProposalDecision::Reject, superseded_by: None }));
    assert_eq!(wrote(&s.of(&s.a)), (s.r1.to_string(), 1, "committed".into(), s.t1, 1, false));
    s.w.pass(60_000);
    let r3 = commit(&mut s.w, member, &s.d, 3);
    assert_eq!(wrote(&s.of(&s.a)), (r3.to_string(), 3, "committed".into(), s.t1, 2, false));
}

/// P2-1b: a person's edit made before another thread takes over stays in
/// A's card: A is held on the person's revision (never rolled back to its
/// own first), its first still its earliest.
#[test]
fn a_members_edit_before_another_thread_takes_over_is_never_rolled_back() {
    let mut s = shared();
    s.w.pass(60_000);
    let member = s.w.member();
    let r2 = commit(&mut s.w, member, &s.d, 2);
    let (r3, _) = s.b_publishes(3);
    assert_eq!(wrote(&s.of(&s.a)), (r2.to_string(), 2, "committed".into(), s.t1, 2, true));
    let (latest, seq, _, _, count, later) = wrote(&s.of(&s.b));
    assert_eq!((latest, seq, count, later), (r3.to_string(), 3, 1, false));
}

/// P2-1c: a thread whose only revision was turned down keeps it (its card
/// pins on its state), never another thread's head, nor a person's later
/// edit of the live file; A's card follows that edit.
#[test]
fn a_thread_whose_only_revision_was_turned_down_keeps_it() {
    let mut s = shared();
    s.w.pass(60_000);
    let t2 = s.w.now;
    let p2 = propose(&mut s.w, World::agent(&s.b), &s.d, 2);
    let member = s.w.member();
    s.w.ok(member.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p2.clone(), decision: ProposalDecision::Reject, superseded_by: None }));
    assert_eq!(wrote(&s.of(&s.b)), (p2.to_string(), 2, "rejected".into(), t2, 1, false));
    s.w.pass(60_000);
    let r3 = commit(&mut s.w, member, &s.d, 3);
    assert_eq!(wrote(&s.of(&s.b)), (p2.to_string(), 2, "rejected".into(), t2, 1, false), "never the live file's");
    assert_eq!(wrote(&s.of(&s.a)), (r3.to_string(), 3, "committed".into(), s.t1, 2, false));
}

/// m4: one revision whose body is no revision's leaves that file with
/// nothing said of it, never the thread's whole list blank.
#[test]
fn an_unreadable_revision_blanks_only_its_own_file_in_a_threads_list() {
    let dir = folder("thread-revisions-unreadable");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let p = w.project("Mobile");
    let a = w.thread(Some(&p), "Build A");
    let (good, _) = deliverable_of(&register_in(&mut w, World::agent(&a), Some(&p), "Good.md", artifact()).expect("registered"));
    let (bad, _) = deliverable_of(&register_in(&mut w, World::agent(&a), Some(&p), "Bad.md", artifact()).expect("registered"));
    let kept = commit(&mut w, World::agent(&a), &good, 1);
    let broken = commit(&mut w, World::agent(&a), &bad, 1);
    // Still JSON with its actor (so the thread still finds it), no revision's.
    let conn = raw(&path);
    let changed = conn
        .execute("UPDATE r_deliverable_revision SET body = json_set('{\"not\":\"a revision\"}', '$.actor', json(json_extract(body, '$.actor'))) WHERE id = ?", [broken.as_str()])
        .unwrap();
    assert_eq!(changed, 1);
    drop(conn);
    let listed = read(&w, &w.member(), "deliverables.list", json!({ "thread": a }));
    let mut listed_ids = ids(&listed, "deliverables");
    listed_ids.sort();
    let mut want = vec![good.to_string(), bad.to_string()];
    want.sort();
    assert_eq!(listed_ids, want, "{listed}");
    assert_eq!(listed["thread_revisions"][good.as_str()]["latest"]["id"], kept.as_str());
    assert!(listed["thread_revisions"].get(bad.as_str()).is_none(), "{listed}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// m5: a thread-scoped list from one that sees nothing at all still says
/// what the thread wrote (nothing), in the shape every thread-scoped list has.
#[test]
fn a_thread_scoped_list_that_sees_nothing_still_says_its_thread_revisions() {
    let mut w = World::new();
    let open = w.project("Open");
    let vault_project = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault_project.clone(), compartment: Some(vault) }));
    let root = w.thread(Some(&vault_project), "Sealed root");
    let mut create = new_thread(Some(&open), "Straddler");
    create.parent = Some(ThreadParent { thread: root, parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    register(&mut w, Some(&open), "Plan.md");
    // A straddler sees no project at all: the early answer.
    let listed = read(&w, &World::agent(&straddler), "deliverables.list", json!({ "thread": straddler }));
    assert_eq!(listed, json!({ "deliverables": [], "count": 0, "more": false, "thread_revisions": {} }));
    let unthreaded = read(&w, &World::agent(&straddler), "deliverables.list", json!({}));
    assert_eq!(unthreaded, json!({ "deliverables": [], "count": 0, "more": false }));
}

/// A thread's list keeps every confinement it had: another project's
/// thread and one outside projects see none of it, an archived file only
/// when asked for, a file A made but never wrote is listed with nothing
/// said of it, and a list not by thread says nothing of threads at all.
#[test]
fn a_threads_list_keeps_its_walls_its_archive_and_its_shape() {
    let mut s = shared();
    let (_, _) = s.b_publishes(2);
    let q = s.w.project("Elsewhere");
    let other = World::agent(&s.w.thread(Some(&q), "Elsewhere"));
    let outside = World::agent(&s.w.thread(None, "Home"));
    for actor in [&other, &outside] {
        let listed = read(&s.w, actor, "deliverables.list", json!({ "thread": s.b }));
        assert!(ids(&listed, "deliverables").is_empty(), "{listed}");
        assert_eq!(listed["thread_revisions"], json!({}), "nothing said of a file out of sight");
    }
    // B's own thread sees it from inside the project.
    let from_b = read(&s.w, &World::agent(&s.b), "deliverables.list", json!({ "thread": s.b }));
    assert_eq!(ids(&from_b, "deliverables"), [s.d.as_str()]);

    // Made by A, never written: A's own, with no revision of A's to say.
    let (only_made, _) = deliverable_of(&register_in(&mut s.w, World::agent(&s.a), Some(&s.p), "Notes.md", artifact()).expect("registered"));
    let listed = s.listed(&s.a);
    assert!(ids(&listed, "deliverables").contains(&only_made.to_string()));
    assert!(listed["thread_revisions"].get(only_made.as_str()).is_none());
    assert!(ids(&s.listed(&s.b), "deliverables") == [s.d.as_str()], "never B's");

    let member = s.w.member();
    s.w.ok(member.clone(), Command::DeliverableArchive(DeliverableArchive { deliverable: s.d.clone(), archived: true }));
    let listed = s.listed(&s.b);
    assert!(ids(&listed, "deliverables").is_empty());
    assert_eq!(listed["thread_revisions"], json!({}));
    let with_archived = read(&s.w, &member, "deliverables.list", json!({ "thread": s.b, "include_archived": true }));
    assert_eq!(ids(&with_archived, "deliverables"), [s.d.as_str()]);
    assert!(with_archived["thread_revisions"][s.d.as_str()]["latest"]["id"].is_string());

    let unthreaded = read(&s.w, &member, "deliverables.list", json!({ "include_archived": true }));
    assert!(unthreaded.get("thread_revisions").is_none(), "{unthreaded}");
    assert_eq!(unthreaded["count"], 2);

    // A page: `limit` and `more` as before, `thread_revisions` for the page alone.
    let page = read(&s.w, &member, "deliverables.list", json!({ "thread": s.a, "include_archived": true, "limit": 1 }));
    assert_eq!((page["count"].as_u64(), page["more"].as_bool()), (Some(1), Some(true)));
    let keys: Vec<&String> = page["thread_revisions"].as_object().unwrap().keys().collect();
    assert!(keys.iter().all(|k| ids(&page, "deliverables").contains(k)), "{page}");
}

// ------------------------------------------------ files and references on notes

fn kept(n: u8) -> StoredFile {
    StoredFile { id: AttachmentId::from_ulid(ulid::Ulid::new()), name: format!("shot-{n}.png"), mime: "image/png".into(), size: 1000 + u64::from(n) }
}

fn thread_ref(thread: &ThreadId) -> pill_proto::attach::Reference {
    pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::Thread, id: thread.to_string() }
}

/// A note as the hub hands it on: the files it names with what the hub kept
/// of each (`way_in` fills `stored`), and the references.
fn attached_note(d: &DeliverableId, body: &str, send: bool, files: &[StoredFile], refs: Vec<pill_proto::attach::Reference>) -> Command {
    Command::DeliverableNoteAdd(DeliverableNoteAdd {
        deliverable: d.clone(),
        revision: None,
        selector: DeliverableSelector::Whole,
        body: body.into(),
        send,
        thread: None,
        voice: false,
        files: files.iter().map(|f| f.id.clone()).collect(),
        stored: files.to_vec(),
        refs,
    })
}

/// Files and references on a deliverable's notes and replies (owner intent
/// `add_both`, waves #38963): a note or a reply of attachments alone stands
/// with no words; nothing at all never does. Kept as the hub filled them,
/// within the Ask comment's bounds, none twice; a draft's own are its
/// author's to change, whole, and a sent note's never (a reply carries new
/// ones). The notes read gives them back.
#[test]
fn notes_and_replies_carry_files_and_references() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent_thread = w.thread(Some(&p), "Forecast agent");
    let agent = World::agent(&agent_thread);
    let other = w.thread(Some(&p), "Pricing");
    let d = deliverable_of(
        &w.ok(agent.clone(), Command::DeliverableRegister(DeliverableRegister { name: Some("Q3.xlsx".into()), media_type: Some("text/csv".into()), source: Some(artifact()), ..Default::default() })),
    )
    .0;
    commit(&mut w, agent.clone(), &d, 1);
    let (a, b) = (kept(1), kept(2));

    // Attachments alone: a note with no words, kept as "".
    let draft = note_of(&w.ok(human.clone(), attached_note(&d, "   ", false, std::slice::from_ref(&a), vec![thread_ref(&other)])));
    let row = note(&w, &draft);
    assert_eq!((row.body.as_str(), row.files.clone(), row.stored.clone()), ("", vec![a.id.clone()], vec![a.clone()]));
    assert_eq!(row.refs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [other.as_str()]);
    assert!(!row.voice);
    // Nothing at all: refused, as before.
    assert!(matches!(w.refused(human.clone(), attached_note(&d, "  ", false, &[], Vec::new())), Rejected::Invalid { .. }));

    // What the hub did not keep, or a caller's own `stored`, is refused; so are too many, and one twice.
    let unkept = Command::DeliverableNoteAdd(DeliverableNoteAdd { stored: Vec::new(), ..match attached_note(&d, "x", false, std::slice::from_ref(&a), Vec::new()) { Command::DeliverableNoteAdd(n) => n, _ => unreachable!() } });
    assert!(matches!(w.refused(human.clone(), unkept), Rejected::Invalid { .. }));
    let forged = Command::DeliverableNoteAdd(DeliverableNoteAdd { files: Vec::new(), ..match attached_note(&d, "x", false, std::slice::from_ref(&a), Vec::new()) { Command::DeliverableNoteAdd(n) => n, _ => unreachable!() } });
    assert!(matches!(w.refused(human.clone(), forged), Rejected::Invalid { .. }));
    let many: Vec<StoredFile> = (0..=pill_proto::ask::FILE_PART_MOST as u8).map(kept).collect();
    assert!(matches!(w.refused(human.clone(), attached_note(&d, "x", false, &many, Vec::new())), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(human.clone(), attached_note(&d, "x", false, &[a.clone(), a.clone()], Vec::new())), Rejected::Invalid { .. }));
    let refs: Vec<_> = (0..=pill_proto::attach::REFS_MOST).map(|n| thread_ref(&w.thread(Some(&p), &format!("T{n}")))).collect();
    assert!(matches!(w.refused(human.clone(), attached_note(&d, "x", false, &[], refs)), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(human.clone(), attached_note(&d, "x", false, &[], vec![thread_ref(&other), thread_ref(&other)])), Rejected::Invalid { .. }));

    // A draft's files, replaced whole; its references kept when not named.
    let edited = w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { files: Some(vec![b.id.clone()]), stored: vec![b.clone()], ..update(&draft) }));
    assert_eq!(events_of(&edited.events, EventKind::DeliverableNoteUpdated).len(), 1);
    let row = note(&w, &draft);
    assert_eq!((row.files.clone(), row.stored.clone(), row.refs.len()), (vec![b.id.clone()], vec![b.clone()], 1));
    // Every attachment taken off a draft with no words: refused (discard it instead); with words, taken.
    let bare = DeliverableNoteUpdate { files: Some(Vec::new()), refs: Some(Vec::new()), ..update(&draft) };
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(bare.clone())), Rejected::Invalid { .. }));
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Check these".into()), ..bare }));
    let row = note(&w, &draft);
    assert!(row.files.is_empty() && row.stored.is_empty() && row.refs.is_empty() && row.body == "Check these");
    // Someone else's draft is not theirs to see; a caller's `stored` with no `files` is refused.
    assert!(not_found(&w.refused(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { files: Some(vec![a.id.clone()]), stored: vec![a.clone()], ..update(&draft) }))));
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("x".into()), stored: vec![a.clone()], ..update(&draft) })), Rejected::Invalid { .. }));

    // A sent note's attachments never change: a reply carries new ones, words or not.
    let sent = note_of(&w.ok(human.clone(), attached_note(&d, "Totals look off", true, std::slice::from_ref(&a), Vec::new())));
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { files: Some(vec![b.id.clone()]), stored: vec![b.clone()], ..update(&sent) })), Rejected::Invalid { .. }));
    w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some(String::new()), files: Some(vec![b.id.clone()]), stored: vec![b.clone()], ..update(&sent) }));
    w.ok(agent.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("Fixed, see".into()), refs: Some(vec![thread_ref(&other)]), ..update(&sent) }));
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("  ".into()), ..update(&sent) })), Rejected::Invalid { .. }), "a blank reply with nothing attached");
    let both = DeliverableNoteUpdate { body: Some("again".into()), reply: Some("and".into()), refs: Some(vec![thread_ref(&other)]), ..update(&sent) };
    assert!(matches!(w.refused(human.clone(), Command::DeliverableNoteUpdate(both)), Rejected::Invalid { .. }));
    let replies = note(&w, &sent).replies;
    assert_eq!(replies.len(), 2);
    assert_eq!((replies[0].body.as_str(), replies[0].files.clone(), replies[0].stored.clone()), ("", vec![b.id.clone()], vec![b.clone()]));
    assert_eq!(replies[1].refs.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), [other.as_str()]);
    assert_eq!(note(&w, &sent).files, vec![a.id.clone()], "the note's own stay");

    // The notes read gives them back: the note's, and each reply's.
    let few = read(&w, &agent, "deliverables.notes", json!({ "deliverable": d, "limit": 5 }));
    let row = few["notes"].as_array().unwrap().iter().find(|n| n["id"] == sent.as_str()).unwrap().clone();
    assert_eq!(row["files"], json!([a.id]));
    assert_eq!(row["stored"][0]["name"], "shot-1.png");
    assert_eq!(row["replies"][0]["stored"][0]["name"], "shot-2.png");
    assert_eq!(row["replies"][1]["refs"][0]["id"], other.as_str());
    assert!(row["replies"][1].get("files").is_none(), "{row}");
}

/// A reference on a note is resolved as the thread told of it may see it:
/// one across a sealed compartment's wall reads as one that is not there,
/// in the same words, and nothing is written.
#[test]
fn a_note_never_carries_a_reference_across_a_sealed_wall() {
    let mut w = World::new();
    let open = w.project("Open");
    let vault_project = w.project("Vault");
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault_project.clone(), compartment: Some(vault) }));
    let sealed = w.thread(Some(&vault_project), "Sealed plans");
    let ghost = ThreadId::from_ulid(ulid::Ulid::new());
    let worker_thread = w.thread(Some(&open), "Worker");
    let worker = World::agent(&worker_thread);
    let d = deliverable_of(&register_in(&mut w, worker.clone(), None, "Plan", artifact()).unwrap()).0;
    commit(&mut w, worker.clone(), &d, 1);
    let sent = note_of(&w.ok(worker.clone(), note_add(&d, DeliverableSelector::Whole, "Plan", true)));
    for actor in [w.member(), worker.clone()] {
        let across = w.refused(actor.clone(), attached_note(&d, "see", false, &[], vec![thread_ref(&sealed)]));
        let missing = w.refused(actor.clone(), attached_note(&d, "see", false, &[], vec![thread_ref(&ghost)]));
        assert!(not_found(&across), "{actor:?}: {across:?}");
        assert_eq!(across.to_string().replace(sealed.as_str(), "<id>"), missing.to_string().replace(ghost.as_str(), "<id>"));
        let reply = w.refused(actor.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { reply: Some("see".into()), refs: Some(vec![thread_ref(&sealed)]), ..update(&sent) }));
        assert!(not_found(&reply), "{actor:?}: {reply:?}");
    }
    assert!(note(&w, &sent).replies.is_empty());
}

/// A draft's references are resolved again when it is sent (#38963 Review
/// 1 P2-1): a board message the deliverable's own thread reads goes on its
/// draft, but sending the draft to a thread of the project that may not
/// read that channel refuses the whole send as one not there, and nothing
/// is written; sent to the deliverable's own thread, it goes.
#[test]
fn a_drafts_references_are_resolved_again_for_the_thread_it_is_sent_to() {
    let mut w = World::new();
    let p = w.project("Launch");
    let human = w.member();
    let own = w.thread(Some(&p), "Launch agent");
    let other = w.thread(Some(&p), "Another agent");
    w.ok(human.clone(), Command::BoardGrantSet(BoardGrantSet { project: p.clone(), principal: GrantPrincipal::Threads, pattern: "ops/secret".into(), perms: Vec::new(), remove: false }));
    w.ok(human.clone(), Command::BoardGrantSet(BoardGrantSet { project: p.clone(), principal: GrantPrincipal::Thread { thread: own.clone() }, pattern: "ops/secret".into(), perms: vec![BoardPerm::Read, BoardPerm::Post], remove: false }));
    let posted = w.ok(World::agent(&own), Command::BoardPost(BoardPostArgs { project: Some(p.clone()), channel: Some("ops/secret".into()), body: "Hero crop options are in.".into(), ..BoardPostArgs::default() }));
    let Output::Board { board } = &posted.output else { panic!("{:?}", posted.output) };
    let post = w.store.board_post(&p, board.seq.expect("a seq")).unwrap().expect("the message").id;
    let d = deliverable_of(&w.ok(World::agent(&own), Command::DeliverableRegister(DeliverableRegister { name: Some("Plan".into()), media_type: Some("text/markdown".into()), source: Some(artifact()), ..Default::default() }))).0;
    commit(&mut w, World::agent(&own), &d, 1);
    let post_ref = pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::BoardPost, id: post.to_string() };
    let draft = note_of(&w.ok(human.clone(), attached_note(&d, "See the crops", false, &[], vec![post_ref])));
    assert_eq!(note(&w, &draft).refs.len(), 1, "the deliverable's own thread reads it");

    let to = |thread: &ThreadId| Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: d.clone(), notes: Some(vec![draft.clone()]), thread: Some(thread.clone()), edits_from: None, text: None, replies: Vec::new() });
    let refused = w.refused(human.clone(), to(&other));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.id == post.as_str()), "{refused:?}");
    assert!(!refused.to_string().contains("Hero crop"), "{refused}");
    let row = note(&w, &draft);
    assert_eq!((row.batch_state, row.thread.clone()), (NoteBatchState::Draft, None), "nothing written");

    w.ok(human.clone(), to(&own));
    let row = note(&w, &draft);
    assert_eq!((row.batch_state, row.thread.clone(), row.refs.len()), (NoteBatchState::Sent, Some(own.clone()), 1));
}

/// A reply sent with a batch has its references resolved as the thread the
/// batch tells may see them (#38963 with #36396), as a sent draft's are: a
/// board message only the deliverable's own thread reads, on a reply sent
/// to another thread of the project, refuses the whole send as one not
/// there and writes nothing; sent to the deliverable's own thread, it goes.
#[test]
fn a_batch_replys_references_are_resolved_for_the_thread_the_batch_tells() {
    let mut w = World::new();
    let p = w.project("Launch");
    let human = w.member();
    let own = w.thread(Some(&p), "Launch agent");
    let other = w.thread(Some(&p), "Another agent");
    w.ok(human.clone(), Command::BoardGrantSet(BoardGrantSet { project: p.clone(), principal: GrantPrincipal::Threads, pattern: "ops/secret".into(), perms: Vec::new(), remove: false }));
    w.ok(human.clone(), Command::BoardGrantSet(BoardGrantSet { project: p.clone(), principal: GrantPrincipal::Thread { thread: own.clone() }, pattern: "ops/secret".into(), perms: vec![BoardPerm::Read, BoardPerm::Post], remove: false }));
    let posted = w.ok(World::agent(&own), Command::BoardPost(BoardPostArgs { project: Some(p.clone()), channel: Some("ops/secret".into()), body: "Hero crop options are in.".into(), ..BoardPostArgs::default() }));
    let Output::Board { board } = &posted.output else { panic!("{:?}", posted.output) };
    let post = w.store.board_post(&p, board.seq.expect("a seq")).unwrap().expect("the message").id;
    let d = deliverable_of(&w.ok(World::agent(&own), Command::DeliverableRegister(DeliverableRegister { name: Some("Plan".into()), media_type: Some("text/markdown".into()), source: Some(artifact()), ..Default::default() }))).0;
    commit(&mut w, World::agent(&own), &d, 1);
    let sent = note_of(&w.ok(human.clone(), attached_note(&d, "Check the hero", true, &[], Vec::new())));
    let post_ref = pill_proto::attach::Reference { kind: pill_proto::attach::RefKind::BoardPost, id: post.to_string() };
    let reply = NoteBatchReply { refs: vec![post_ref], ..batch_reply(&sent, "See the crops", false) };
    let to = |thread: &ThreadId| Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: d.clone(), notes: Some(Vec::new()), thread: Some(thread.clone()), edits_from: None, text: None, replies: vec![reply.clone()] });

    let refused = w.refused(human.clone(), to(&other));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.id == post.as_str()), "{refused:?}");
    assert!(!refused.to_string().contains("Hero crop"), "{refused}");
    assert!(note(&w, &sent).replies.is_empty(), "nothing written");

    w.ok(human.clone(), to(&own));
    let row = note(&w, &sent);
    assert_eq!((row.replies.len(), row.replies[0].refs.len()), (1, 1));
}

// ------------------------------------------- NI-W7: working assets & promote

fn register_role(w: &mut World, actor: Actor, project: Option<&ProjectId>, name: &str, role: Option<DeliverableRole>, parent: Option<&DeliverableId>, render: Option<&str>) -> Result<Applied, Rejected> {
    w.send(
        actor,
        Command::DeliverableRegister(DeliverableRegister {
            project: project.cloned(),
            name: Some(name.into()),
            media_type: Some("audio/wav".into()),
            source: Some(artifact()),
            role,
            parent_deliverable: parent.cloned(),
            render_job_id: render.map(str::to_owned),
            ..Default::default()
        }),
    )
}

/// Working assets between the finals take no room on a page and move no
/// cursor: each page but the last is full, `more` and `next_cursor` say
/// what is left of what is listed, and nothing is skipped or read twice.
#[test]
fn a_paged_list_hides_the_working_assets_between_its_finals() {
    let mut w = World::new();
    let p = w.project("Film");
    let human = w.member();
    let film = register(&mut w, Some(&p), "Launch film.mp4");
    let (mut finals, mut assets) = (vec![film.to_string()], Vec::new());
    for n in 0..9 {
        // Runs of none to four of them, some at one moment with a final.
        for stem in 0..n % 5 {
            assets.push(deliverable_of(&register_role(&mut w, human.clone(), Some(&p), &format!("Stem {n}.{stem}.wav"), Some(DeliverableRole::WorkingAsset), Some(&film), None).unwrap()).0.to_string());
        }
        if n % 2 == 0 {
            w.pass(MINUTE);
        }
        finals.push(register(&mut w, Some(&p), &format!("Cut {n}.mp4")).to_string());
        finals.push(page_of(&mut w, Some(&p), None, &format!("Notes on cut {n}"), "markdown"));
        w.pass(MINUTE);
    }
    // The newest and so the first read are working assets.
    for stem in 0..3 {
        assets.push(deliverable_of(&register_role(&mut w, human.clone(), Some(&p), &format!("Last stem {stem}.wav"), Some(DeliverableRole::WorkingAsset), Some(&film), None).unwrap()).0.to_string());
    }
    let sorted = |mut all: Vec<String>| {
        all.sort();
        all
    };
    let every: Vec<String> = finals.iter().chain(&assets).cloned().collect();
    for scope in [json!({ "project": p }), json!({})] {
        for (extra, wanted) in [(json!({}), &finals), (json!({ "role": "final_deliverable" }), &finals), (json!({ "include_working_assets": true }), &every)] {
            let mut args = scope.clone();
            args["include_pages"] = json!(true);
            args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            let whole = read_through(&w, &human, args.clone(), 500);
            assert_eq!(sorted(whole.clone()), sorted(wanted.clone()), "{args}");
            for limit in [1, 2, 3, 5, 18, 19, 20] {
                assert_eq!(read_through(&w, &human, args.clone(), limit), whole, "{args} by {limit}");
                let mut asked = args.clone();
                asked["limit"] = json!(limit);
                let mut left = whole.len();
                loop {
                    let got = read(&w, &human, "deliverables.list", asked.clone());
                    let held = got["deliverables"].as_array().unwrap().len() + got["pages"].as_array().unwrap().len();
                    assert_eq!(held, left.min(limit), "{asked}: a full page while there are more");
                    left -= held;
                    assert_eq!((got["more"].clone(), got["next_cursor"].is_string()), (json!(left > 0), left > 0), "{asked}");
                    if left == 0 {
                        break;
                    }
                    asked["cursor"] = got["next_cursor"].clone();
                }
            }
        }
    }
}

/// Pages are listed beside final deliverables, whether the role is asked
/// for or only the default, and never as working assets or under another
/// deliverable, which no page is.
#[test]
fn pages_are_listed_with_finals_and_never_as_working_assets() {
    let mut w = World::new();
    let p = w.project("Film");
    let human = w.member();
    let film = register(&mut w, Some(&p), "Launch film.mp4");
    let stem = deliverable_of(&register_role(&mut w, human.clone(), Some(&p), "Whoosh stem.wav", Some(DeliverableRole::WorkingAsset), Some(&film), None).unwrap()).0;
    let notes = page_of(&mut w, Some(&p), None, "Film notes", "markdown");
    let look = |extra: Value| {
        let mut args = json!({ "project": p, "include_pages": true });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let got = read(&w, &human, "deliverables.list", args);
        assert_eq!((got["more"].clone(), got.get("next_cursor")), (json!(false), None), "{got}");
        (ids(&got, "deliverables"), ids(&got, "pages"))
    };
    let (film, stem) = (film.to_string(), stem.to_string());
    let both = (vec![film.clone()], vec![notes.clone()]);
    assert_eq!(look(json!({})), both);
    assert_eq!(look(json!({ "role": "final_deliverable" })), both, "the default, said");
    assert_eq!(look(json!({ "role": "working_asset" })), (vec![stem.clone()], vec![]));
    assert_eq!(look(json!({ "parent_deliverable": film })), (vec![stem.clone()], vec![]));
    assert_eq!(look(json!({ "parent_deliverable": film, "role": "final_deliverable" })), (vec![], vec![]), "none under it is final");
    let (mut all, pages) = look(json!({ "include_working_assets": true }));
    all.sort();
    let mut wanted = vec![film, stem];
    wanted.sort();
    assert_eq!((all, pages), (wanted, vec![notes]));
}

fn promote(deliverable: &DeliverableId, name: Option<&str>) -> Command {
    Command::DeliverablePromote(DeliverablePromote { deliverable: deliverable.clone(), name: name.map(str::to_owned) })
}

/// A working asset is kept with its parent and its render, left out of the
/// default list (the Deliverables rail and the More menu), listed when
/// asked for by role, by parent or with `include_working_assets`.
#[test]
fn deliverable_working_assets_are_left_out_of_the_default_list() {
    let mut w = World::new();
    let p = w.project("Studio");
    let worker = World::agent(&w.thread(Some(&p), "Worker"));
    let film = deliverable_of(&register_role(&mut w, worker.clone(), None, "Launch film.mp4", None, None, None).unwrap()).0;
    let stem_applied = register_role(&mut w, worker.clone(), None, "Whoosh stem.wav", Some(DeliverableRole::WorkingAsset), Some(&film), Some("rnd_01ARZ3NDEKTSV4RRFFQ69G5FA1")).unwrap();
    let registered = events_of(&stem_applied.events, EventKind::DeliverableRegistered);
    assert_eq!(registered.len(), 1);
    let stem = deliverable_of(&stem_applied).0;
    let row = find(&w, &stem);
    assert_eq!((row.role, row.parent_deliverable.as_ref(), row.render_job_id.as_deref()), (DeliverableRole::WorkingAsset, Some(&film), Some("rnd_01ARZ3NDEKTSV4RRFFQ69G5FA1")));
    // A final deliverable's body says no role at all: rows from before
    // read the same as rows after.
    let film_body = serde_json::to_value(find(&w, &film)).unwrap();
    assert!(film_body.get("role").is_none() && film_body.get("parent_deliverable").is_none(), "{film_body}");
    let stem_body = serde_json::to_value(&row).unwrap();
    assert_eq!(stem_body["role"], "working_asset");

    for actor in [worker.clone(), w.member()] {
        assert_eq!(ids(&read(&w, &actor, "deliverables.list", json!({})), "deliverables"), [film.as_str()], "working assets never clutter the default list");
        let all = ids(&read(&w, &actor, "deliverables.list", json!({ "include_working_assets": true })), "deliverables");
        assert_eq!(all.len(), 2, "{all:?}");
        assert_eq!(ids(&read(&w, &actor, "deliverables.list", json!({ "role": "working_asset" })), "deliverables"), [stem.as_str()]);
        assert_eq!(ids(&read(&w, &actor, "deliverables.list", json!({ "role": "final_deliverable" })), "deliverables"), [film.as_str()]);
        assert_eq!(ids(&read(&w, &actor, "deliverables.list", json!({ "parent_deliverable": film })), "deliverables"), [stem.as_str()]);
    }
    // A thread's own list, by thread, still leaves it out.
    let thread = match &worker { Actor::Thread { thread } => thread.clone(), _ => unreachable!() };
    assert_eq!(ids(&read(&w, &worker, "deliverables.list", json!({ "thread": thread })), "deliverables"), [film.as_str()]);
    // A bad render id is refused.
    let bad = register_role(&mut w, worker.clone(), None, "Bad.wav", Some(DeliverableRole::WorkingAsset), None, Some("del_nope")).unwrap_err();
    assert!(matches!(bad, Rejected::Invalid { .. }), "{bad:?}");
}

/// A parent is one the caller sees, of the same project: one across a
/// wall, of another project or not there reads as not there.
#[test]
fn deliverable_parent_must_be_seen_and_of_the_same_project() {
    let mut w = World::new();
    let p = w.project("Studio");
    let q = w.project("Elsewhere");
    let mine = World::agent(&w.thread(Some(&p), "Worker"));
    let theirs = register(&mut w, Some(&q), "Their film");
    let loose = register(&mut w, None, "Loose");
    let ghost = DeliverableId::from_ulid(ulid::Ulid::new());
    for parent in [&theirs, &loose, &ghost] {
        let refused = register_role(&mut w, mine.clone(), None, "Stem.wav", Some(DeliverableRole::WorkingAsset), Some(parent), None).unwrap_err();
        assert!(not_found(&refused), "{refused:?}");
    }
    // The member names a parent of another project than the asset's: refused too.
    let member = w.member();
    let crossed = register_role(&mut w, member, Some(&p), "Stem.wav", Some(DeliverableRole::WorkingAsset), Some(&theirs), None).unwrap_err();
    assert!(not_found(&crossed), "{crossed:?}");
}

/// `deliverable.promote` makes a working asset a final deliverable at once
/// (listed again), optionally renamed; promoting a final one again changes
/// nothing; an archived one and one out of sight are refused.
#[test]
fn deliverable_promote_lists_a_working_asset_and_is_idempotent() {
    let mut w = World::new();
    let p = w.project("Studio");
    let q = w.project("Elsewhere");
    let worker = World::agent(&w.thread(Some(&p), "Worker"));
    let other = World::agent(&w.thread(Some(&q), "Other"));
    let film = deliverable_of(&register_role(&mut w, worker.clone(), None, "Launch film.mp4", None, None, None).unwrap()).0;
    let stem = deliverable_of(&register_role(&mut w, worker.clone(), None, "Whoosh stem.wav", Some(DeliverableRole::WorkingAsset), Some(&film), None).unwrap()).0;

    assert!(not_found(&w.refused(other.clone(), promote(&stem, None))), "another project's thread reads it as not there");
    let renamed_badly = w.refused(worker.clone(), promote(&stem, Some(" ")));
    assert!(matches!(renamed_badly, Rejected::Invalid { .. }), "{renamed_badly:?}");

    let promoted = w.ok(worker.clone(), promote(&stem, Some("Whoosh SFX.wav")));
    assert_eq!(events_of(&promoted.events, EventKind::DeliverablePromoted).len(), 1);
    match &promoted.output {
        Output::Deliverable { deliverable: DeliverableOut::Promoted { deliverable, role, name, changed } } => {
            assert_eq!((deliverable, *role, name.as_str(), *changed), (&stem, DeliverableRole::FinalDeliverable, "Whoosh SFX.wav", true));
        }
        other => panic!("{other:?}"),
    }
    let row = find(&w, &stem);
    assert_eq!((row.role, row.name.as_str(), row.parent_deliverable.as_ref()), (DeliverableRole::FinalDeliverable, "Whoosh SFX.wav", Some(&film)), "the parent link is kept");
    let listed = ids(&read(&w, &worker, "deliverables.list", json!({})), "deliverables");
    assert!(listed.contains(&stem.to_string()) && listed.len() == 2, "{listed:?}");

    // Again: nothing written.
    let again = w.ok(worker.clone(), promote(&stem, None));
    assert!(again.events.is_empty(), "{:?}", again.events);
    assert!(matches!(again.output, Output::Deliverable { deliverable: DeliverableOut::Promoted { changed: false, .. } }));

    // Archived: refused until brought back.
    let stem2 = deliverable_of(&register_role(&mut w, worker.clone(), None, "Rain stem.wav", Some(DeliverableRole::WorkingAsset), Some(&film), None).unwrap()).0;
    w.ok(w.member(), Command::DeliverableArchive(DeliverableArchive { deliverable: stem2.clone(), archived: true }));
    let archived = w.refused(worker.clone(), promote(&stem2, None));
    assert!(matches!(archived, Rejected::Invalid { .. }), "{archived:?}");
    // A routine's run: refused outright.
    let routine = Actor::Routine { routine: RoutineId::from_ulid(ulid::Ulid::new()) };
    assert!(w.send(routine, promote(&stem, None)).is_err());
}

/// The schema stays where main has it (23 since read aloud's row): roles live in the body alone.
#[cfg(not(feature = "next-schema"))]
#[test]
fn deliverable_roles_need_no_schema_change() {
    assert_eq!(CURRENT_SCHEMA_VERSION, 23);
}

// ------------------------------------------------------- autosave squashing

/// What the app's autosave says of a person's edit in Pill.
const EDITED_IN_PILL: &str = "Edited in Pill";

/// A person's held autosave on the head as it is read now, under `summary`.
fn autosave(w: &World, d: &DeliverableId, n: u8, summary: &str) -> DeliverableCommitRevision {
    DeliverableCommitRevision { hold_wake: true, summary: summary.into(), ..on_head(w, d, n) }
}

fn revision_row(w: &World, r: &DeliverableRevisionId) -> Option<DeliverableRevision> {
    w.store.find::<DeliverableRevision>(r.as_str()).unwrap()
}

fn committed_detail(applied: &Applied) -> Value {
    events_of(&applied.events, EventKind::DeliverableRevisionCommitted)[0].detail.clone()
}

fn attachment_of(w: &World, r: &DeliverableRevisionId) -> AttachmentId {
    match revision_row(w, r).expect("the revision is there").content_ref {
        RevisionContentRef::Attachment { attachment } => attachment,
        other => panic!("not an attachment: {other:?}"),
    }
}

fn lineage(w: &World, who: &Actor, d: &DeliverableId) -> Vec<String> {
    ids(&read(w, who, "deliverables.revisions", json!({ "deliverable": d })), "revisions")
}

/// A project's file a worker committed first (`r1`), and a person's first
/// held autosave on it (`r2`, seq 2): where every squash case starts.
struct Squash {
    w: World,
    human: Actor,
    worker_thread: ThreadId,
    worker: Actor,
    d: DeliverableId,
    r1: DeliverableRevisionId,
    r2: DeliverableRevisionId,
}

fn squash_setup(path: Option<&Path>) -> Squash {
    let mut w = match path {
        Some(path) => World::with(SqliteStore::open(path).unwrap()),
        None => World::new(),
    };
    let p = w.project("Finance");
    let human = w.member();
    let worker_thread = w.thread(Some(&p), "Forecast agent");
    let worker = World::agent(&worker_thread);
    let d = register(&mut w, Some(&p), "Q3 forecast.xlsx");
    let r1 = commit(&mut w, worker.clone(), &d, 1);
    let first = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 2, EDITED_IN_PILL)));
    assert!(committed_detail(&first).get("squashed").is_none(), "the worker's commit is never squashed");
    let r2 = revision_of(&first).0;
    Squash { w, human, worker_thread, worker, d, r1, r2 }
}

/// A person's next autosave kept its own slot: `prev` stays, the new one is
/// the next seq, and nothing is said squashed.
fn kept_own_slot(s: &mut Squash, make: impl FnOnce(&World, &DeliverableId) -> DeliverableCommitRevision, prev: &DeliverableRevisionId) -> DeliverableRevisionId {
    let command = make(&s.w, &s.d);
    let before = find(&s.w, &s.d).revision_count;
    let saved = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(command));
    let (r, seq, ..) = revision_of(&saved);
    assert_eq!(seq, before + 1, "a slot of its own");
    let detail = committed_detail(&saved);
    assert!(detail.get("squashed").is_none() && detail.get("squashed_attachment").is_none(), "{detail}");
    assert!(revision_row(&s.w, prev).is_some(), "the revision before it stays");
    assert_eq!(find(&s.w, &s.d).revision_count, before + 1);
    r
}

/// Consecutive held autosaves of one summary replace the head each time: a
/// fresh id in the same slot on the same parents, the count unchanged, the
/// replaced save's upload named once for the hub to let go of.
#[test]
fn consecutive_held_autosaves_replace_the_head_in_one_slot() {
    let Squash { mut w, human, d, r1, r2, worker, .. } = squash_setup(None);
    let mut prev = r2.clone();
    for n in 3..=8 {
        let old_attachment = attachment_of(&w, &prev);
        let saved = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, n, EDITED_IN_PILL)));
        let (r, seq, state, head) = revision_of(&saved);
        assert_ne!(r, prev, "a fresh id each time");
        assert_eq!((seq, state, head.as_ref()), (2, RevisionState::Committed, Some(&r)));
        let row = revision_row(&w, &r).unwrap();
        assert_eq!((row.parents.clone(), row.held, row.sha256.clone()), (vec![r1.clone()], true, sha(n)), "on the parents it replaced, its own bytes");
        assert!(revision_row(&w, &prev).is_none(), "the replaced save is gone");
        let detail = committed_detail(&saved);
        assert_eq!(detail["squashed"], prev.as_str());
        assert_eq!(detail["squashed_attachment"], old_attachment.as_str());
        assert_eq!(detail["held"], true);
        assert_eq!(detail["seq"], 2);
        let row = find(&w, &d);
        assert_eq!((row.revision_count, row.head_revision.as_ref()), (2, Some(&r)));
        prev = r;
    }
    assert_eq!(lineage(&w, &human, &d), vec![r1.to_string(), prev.to_string()]);
    let held = read(&w, &human, "deliverables.get", json!({ "deliverable": d }))["held_edits"].clone();
    assert_eq!(held, json!({ "from": r1, "from_seq": 1, "to": prev, "to_seq": 2, "revisions": [prev] }));

    // The same bytes saved again (no change to keep): squashed, no upload to let go of.
    let same = DeliverableCommitRevision { content_ref: revision_row(&w, &prev).unwrap().content_ref, ..autosave(&w, &d, 8, EDITED_IN_PILL) };
    let saved = w.ok(human.clone(), Command::DeliverableCommitRevision(same));
    let detail = committed_detail(&saved);
    assert_eq!(detail["squashed"], prev.as_str());
    assert!(detail.get("squashed_attachment").is_none(), "{detail}");
    let latest = revision_of(&saved).0;

    // One send returns the whole run, r1 to the latest, in one wake.
    let sent = w.ok(human.clone(), Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: d.clone(), notes: Some(Vec::new()), thread: None, edits_from: Some(r1.clone()), text: None, replies: Vec::new() }));
    let event = &events_of(&sent.events, EventKind::DeliverableNotesSent)[0];
    assert_eq!((event.detail["edits_from"].as_str(), event.detail["edits_to"].as_str()), (Some(r1.as_str()), Some(latest.as_str())));
    assert_eq!(event.detail["edits"], json!([latest]));
    let _ = worker;
}

/// A craft editor's autosave (`Edited in <Label>`) squashes the same way,
/// and a save under another summary keeps its own slot.
#[test]
fn a_craft_editors_autosaves_squash_under_their_own_summary() {
    let mut s = squash_setup(None);
    let craft = "Edited in Excalidraw";
    let r2 = s.r2.clone();
    let c1 = kept_own_slot(&mut s, |w, d| autosave(w, d, 3, craft), &r2);
    let saved = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 4, craft)));
    let (c2, seq, ..) = revision_of(&saved);
    assert_eq!((seq, committed_detail(&saved)["squashed"].as_str()), (3, Some(c1.as_str())));
    assert_eq!(revision_row(&s.w, &c2).unwrap().parents, vec![s.r2.clone()]);
    assert_eq!(lineage(&s.w, &s.human, &s.d), vec![s.r1.to_string(), s.r2.to_string(), c2.to_string()]);
}

/// A squash takes no new slot, so it lands at the cap; any other commit
/// there is refused as before.
#[test]
fn a_squash_lands_at_the_revision_cap_and_an_append_there_is_refused() {
    let dir = folder("squash-cap");
    let path = dir.join("record.db");
    let mut s = squash_setup(Some(&path));
    // The file at its cap, its head in the last slot: set in the store,
    // rather than ten thousand commits.
    let conn = raw(&path);
    let most = REVISIONS_MOST as i64;
    assert_eq!(conn.execute("UPDATE r_deliverable SET body = json_set(body, '$.revision_count', ?) WHERE id = ?", rusqlite::params![most, s.d.as_str()]).unwrap(), 1);
    assert_eq!(conn.execute("UPDATE r_deliverable_revision SET seq = ?1, body = json_set(body, '$.seq', ?1) WHERE id = ?2", rusqlite::params![most, s.r2.as_str()]).unwrap(), 1);
    drop(conn);
    assert_eq!(find(&s.w, &s.d).revision_count, REVISIONS_MOST);
    let saved = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 3, EDITED_IN_PILL)));
    let (r3, seq, ..) = revision_of(&saved);
    assert_eq!(seq, REVISIONS_MOST);
    assert_eq!(committed_detail(&saved)["squashed"], s.r2.as_str());
    assert_eq!(find(&s.w, &s.d).revision_count, REVISIONS_MOST);
    // A named checkpoint, a worker's commit: each would take a new slot.
    let checkpoint = s.w.refused(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 4, "Checkpoint")));
    assert!(matches!(&checkpoint, Rejected::Invalid { .. }) && checkpoint.to_string().contains("at most"), "{checkpoint:?}");
    let theirs = s.w.refused(s.worker.clone(), Command::DeliverableCommitRevision(on_head(&s.w, &s.d, 5)));
    assert!(matches!(theirs, Rejected::Invalid { .. }), "{theirs:?}");
    assert_eq!(find(&s.w, &s.d).head_revision.as_ref(), Some(&r3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The replaced head's id is never reused: a tab still holding it is
/// refused, never silently written over (no ABA), and a worker's commit
/// landing first refuses the person's save as any race does.
#[test]
fn a_squash_mints_a_fresh_head_so_a_stale_tab_is_refused() {
    let mut s = squash_setup(None);
    let stale = s.r2.clone();
    let saved = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 3, EDITED_IN_PILL)));
    let r3 = revision_of(&saved).0;
    assert_ne!(r3, stale);
    let from_stale_tab = DeliverableCommitRevision { expect_head: Some(stale.clone()), ..autosave(&s.w, &s.d, 4, EDITED_IN_PILL) };
    assert!(matches!(s.w.refused(s.human.clone(), Command::DeliverableCommitRevision(from_stale_tab)), Rejected::Conflict { .. }));
    let on_stale_parent = DeliverableCommitRevision { expect_head: None, parents: Some(vec![stale]), ..autosave(&s.w, &s.d, 4, EDITED_IN_PILL) };
    assert!(s.w.send(s.human.clone(), Command::DeliverableCommitRevision(on_stale_parent)).is_err(), "the replaced id is no parent");
    // The worker commits first; the person's save built on r3 is refused.
    let person_saw = autosave(&s.w, &s.d, 5, EDITED_IN_PILL);
    let r4 = commit(&mut s.w, s.worker.clone(), &s.d, 6);
    assert!(matches!(s.w.refused(s.human.clone(), Command::DeliverableCommitRevision(person_saw)), Rejected::Conflict { .. }));
    assert_eq!(find(&s.w, &s.d).head_revision.as_ref(), Some(&r4));
    assert!(revision_row(&s.w, &r3).is_some(), "the worker built on it: it stays");
}

/// Returned to the thread (a send with the edits, or an answer returning
/// them): the next autosave starts a new slot.
#[test]
fn returned_edits_are_never_squashed() {
    let mut s = squash_setup(None);
    let send = Command::DeliverableNoteSendBatch(DeliverableNoteSendBatch { deliverable: s.d.clone(), notes: Some(Vec::new()), thread: None, edits_from: Some(s.r1.clone()), text: None, replies: Vec::new() });
    s.w.ok(s.human.clone(), send);
    assert_eq!(find(&s.w, &s.d).edits_returned_through.as_ref(), Some(&s.r2));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);

    let mut s = squash_setup(None);
    let ask = raise(&mut s.w, &s.worker_thread);
    let pin = DeliverableRefBlock { deliverable: s.d.clone(), revision: Some(s.r1.clone()), compare_from: None, title: None, summary: None };
    s.w.ok(s.worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![pin] }));
    let answered = s.w.ok(s.human.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { ask, part: None, edited_revision: None, attached_note_ids: Vec::new(), return_edits: true, replies: Vec::new() }));
    assert_eq!(events_of(&answered.events, EventKind::DeliverableNotesSent).len(), 1);
    assert_eq!(find(&s.w, &s.d).edits_returned_through.as_ref(), Some(&s.r2));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
}

/// A note anchored on the head (a draft or a sent one), or carried onto it,
/// keeps it: the next autosave starts a new slot.
#[test]
fn a_note_on_the_head_keeps_it_from_a_squash() {
    for send in [false, true] {
        let mut s = squash_setup(None);
        let n = note_of(&s.w.ok(s.human.clone(), note_add(&s.d, DeliverableSelector::Whole, "Check the totals", send)));
        assert_eq!(note(&s.w, &n).revision, s.r2);
        let r2 = s.r2.clone();
        kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
    }
    let mut s = squash_setup(None);
    let on_r1 = note_of(&s.w.ok(s.human.clone(), Command::DeliverableNoteAdd(DeliverableNoteAdd { revision: Some(s.r1.clone()), ..note_add_args(&s.d, "On the first") })));
    let remap = NoteRemap { state: AnchorRemapState::Mapped, revision: Some(s.r2.clone()), selector: Some(DeliverableSelector::Whole) };
    s.w.ok(s.worker.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { remap: Some(remap), ..update(&on_r1) }));
    assert_eq!(note(&s.w, &on_r1).remapped_revision.as_ref(), Some(&s.r2));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
}

fn note_add_args(d: &DeliverableId, body: &str) -> DeliverableNoteAdd {
    DeliverableNoteAdd { deliverable: d.clone(), revision: None, selector: DeliverableSelector::Whole, body: body.into(), send: true, thread: None, voice: false, files: Vec::new(), stored: Vec::new(), refs: Vec::new() }
}

/// A notice's or an ask's pin showing the head, comparing against it, or
/// an answer naming it as the edited revision keeps it.
#[test]
fn a_pin_naming_the_head_keeps_it_from_a_squash() {
    let block = |s: &Squash, revision: &DeliverableRevisionId, compare_from: Option<&DeliverableRevisionId>| DeliverableRefBlock { deliverable: s.d.clone(), revision: Some(revision.clone()), compare_from: compare_from.cloned(), title: None, summary: None };
    // Shown.
    let mut s = squash_setup(None);
    let ask = raise(&mut s.w, &s.worker_thread);
    let shown = block(&s, &s.r2, None);
    s.w.ok(s.worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask), deliverables: vec![shown] }));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
    // Compared against.
    let mut s = squash_setup(None);
    let ask = raise(&mut s.w, &s.worker_thread);
    let compared = block(&s, &s.r1, Some(&s.r2));
    s.w.ok(s.worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask), deliverables: vec![compared] }));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
    // Answered with.
    let mut s = squash_setup(None);
    let ask = raise(&mut s.w, &s.worker_thread);
    let on_r1 = block(&s, &s.r1, None);
    s.w.ok(s.worker.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![on_r1] }));
    s.w.ok(s.human.clone(), Command::DeliverableAnswerReview(DeliverableAnswerReview { ask, part: None, edited_revision: Some(s.r2.clone()), attached_note_ids: Vec::new(), return_edits: false, replies: Vec::new() }));
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
}

/// A proposal built on the head, or any later slot taken, keeps it.
#[test]
fn a_later_slot_keeps_the_head_from_a_squash() {
    let mut s = squash_setup(None);
    let proposal = propose(&mut s.w, s.worker.clone(), &s.d, 3);
    assert_eq!(revision_row(&s.w, &proposal).unwrap().parents, vec![s.r2.clone()]);
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, EDITED_IN_PILL), &r2);

    let mut s = squash_setup(None);
    let elsewhere = commit_args(&s.d, 3, Some(RevisionState::Proposed), Some(vec![s.r1.clone()]));
    s.w.ok(s.worker.clone(), Command::DeliverableCommitRevision(elsewhere));
    assert_eq!(find(&s.w, &s.d).revision_count, 3);
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, EDITED_IN_PILL), &r2);
}

/// An uploaded file, a named checkpoint, a change set, an external version
/// or a save that wakes its thread is a save of its own, and so is one over
/// any of them.
#[test]
fn a_save_that_is_not_a_plain_autosave_keeps_its_own_slot() {
    // An uploaded file, over an uploaded file.
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    let up = kept_own_slot(&mut s, |w, d| autosave(w, d, 3, "Uploaded revised file"), &r2);
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, "Uploaded revised file"), &up);
    // Another summary.
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    let named = kept_own_slot(&mut s, |w, d| autosave(w, d, 3, "Checkpoint"), &r2);
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, EDITED_IN_PILL), &named);
    // A change set, on the commit or on the head.
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    let change_set = Some(ChangeSetSummary { headline: "14 cells".into(), changed_count: 14, conflict_count: 0, selectors: Vec::new() });
    let with_set = kept_own_slot(&mut s, |w, d| DeliverableCommitRevision { change_set_summary: change_set, ..autosave(w, d, 3, EDITED_IN_PILL) }, &r2);
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, EDITED_IN_PILL), &with_set);
    // An external version.
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    kept_own_slot(&mut s, |w, d| DeliverableCommitRevision { external_version: Some("v7".into()), ..autosave(w, d, 3, EDITED_IN_PILL) }, &r2);
    // Not held: it wakes the thread now, and the next held one starts anew.
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    let woke = kept_own_slot(&mut s, |w, d| DeliverableCommitRevision { hold_wake: false, ..autosave(w, d, 3, EDITED_IN_PILL) }, &r2);
    assert!(!revision_row(&s.w, &woke).unwrap().held);
    kept_own_slot(&mut s, |w, d| autosave(w, d, 4, EDITED_IN_PILL), &woke);
}

/// A file's first revision is its baseline: a person's autosave over it,
/// held or not, never replaces it.
#[test]
fn a_files_first_revision_is_never_squashed() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let d = register(&mut w, Some(&p), "Notes.md");
    let first = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 1, EDITED_IN_PILL)));
    let (root, seq, ..) = revision_of(&first);
    assert_eq!(seq, 1);
    assert!(revision_row(&w, &root).unwrap().held);
    let second = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 2, EDITED_IN_PILL)));
    assert_eq!(revision_of(&second).1, 2);
    assert!(committed_detail(&second).get("squashed").is_none());
    assert!(revision_row(&w, &root).is_some());
    // From there on the person's autosaves replace the second.
    let third = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 3, EDITED_IN_PILL)));
    assert_eq!((revision_of(&third).1, committed_detail(&third)["squashed"].as_str()), (2, Some(revision_of(&second).0.as_str())));
}

/// A held autosave sent as an inline patch is a change against the head it
/// replaces: moved onto that head's parents it would replay against the
/// wrong base, so it keeps its own slot.
#[test]
fn an_inline_patch_is_never_squashed() {
    let mut s = squash_setup(None);
    let r2 = s.r2.clone();
    let patch = RevisionContentRef::InlinePatch { patch_json: r#"{"ops":[]}"#.into() };
    let p3 = kept_own_slot(&mut s, |w, d| DeliverableCommitRevision { content_ref: patch, ..autosave(w, d, 3, EDITED_IN_PILL) }, &r2);
    assert_eq!(revision_row(&s.w, &p3).unwrap().parents, vec![r2]);
}

/// A proposal the person set aside for their own held head ("Keep mine":
/// superseded by it, unmerged) names that head: the next autosave keeps it.
#[test]
fn a_head_that_superseded_a_proposal_is_never_squashed() {
    let mut s = squash_setup(None);
    let p3 = propose(&mut s.w, s.worker.clone(), &s.d, 3);
    let r4 = revision_of(&s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 4, EDITED_IN_PILL)))).0;
    assert_eq!(revision_row(&s.w, &r4).unwrap().seq, 4, "a later slot taken: its own");
    s.w.ok(s.human.clone(), Command::DeliverableResolveProposal(DeliverableResolveProposal { revision: p3.clone(), decision: ProposalDecision::Supersede, superseded_by: Some(r4.clone()) }));
    let row = revision_row(&s.w, &p3).unwrap();
    assert_eq!((row.state, row.superseded_by.as_ref(), row.parents.contains(&r4)), (RevisionState::Superseded, Some(&r4), false), "named by `superseded_by` alone");
    assert_eq!(find(&s.w, &s.d).revision_count, 4);
    kept_own_slot(&mut s, |w, d| autosave(w, d, 5, EDITED_IN_PILL), &r4);
}

/// A deliverable outside projects is pinned by an ask outside projects
/// (`project IS NULL`): that pin keeps the head it shows too.
#[test]
fn a_pin_outside_projects_keeps_the_head_from_a_squash() {
    let mut w = World::new();
    let human = w.member();
    let home_thread = w.thread(None, "Weekend plans");
    let home = World::agent(&home_thread);
    let d = deliverable_of(&register_in(&mut w, home.clone(), None, "Garden plan", artifact()).unwrap()).0;
    assert_eq!(find(&w, &d).project, None);
    commit(&mut w, home.clone(), &d, 1);
    let r2 = revision_of(&w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 2, EDITED_IN_PILL)))).0;
    let ask = raise(&mut w, &home_thread);
    let block = DeliverableRefBlock { deliverable: d.clone(), revision: Some(r2.clone()), compare_from: None, title: None, summary: None };
    w.ok(home.clone(), Command::DeliverablePinRefs(DeliverablePinRefs { notice: None, ask: Some(ask.clone()), deliverables: vec![block] }));
    let pin = w.store.find::<DeliverablePin>(ask.as_str()).unwrap().expect("the pin is there");
    assert_eq!(pin.project, None, "a pin outside projects");
    let saved = w.ok(human.clone(), Command::DeliverableCommitRevision(autosave(&w, &d, 3, EDITED_IN_PILL)));
    assert_eq!(revision_of(&saved).1, 3, "a slot of its own");
    assert!(committed_detail(&saved).get("squashed").is_none());
    assert!(revision_row(&w, &r2).is_some());
    // Past the pinned save, the run squashes again: the pin was what kept it.
    let r3 = revision_of(&saved).0;
    let again = w.ok(human, Command::DeliverableCommitRevision(autosave(&w, &d, 4, EDITED_IN_PILL)));
    assert_eq!(committed_detail(&again)["squashed"], r3.as_str());
}

/// An ask that shows the head itself (a pre-flight approval's document) or
/// its kept file (an outward draft's attachment) is answered on those very
/// bytes: the next autosave keeps it, once the ask is answered too. One that
/// names the deliverable alone keeps nothing.
#[test]
fn an_ask_showing_the_head_or_its_file_keeps_it_from_a_squash() {
    let raise_with = |s: &mut Squash, part: Value| -> AskId {
        // A role that drafts what goes outside, in the file's own project.
        let project = find(&s.w, &s.d).project.unwrap();
        let role = s.w.role("drafter", |r| {
            r.scope = Scope::Project { project: project.clone() };
            r.drafts_outward = true;
        });
        let drafter = s.w.thread_in(&project, &role, "Send the forecast");
        let args = json!({
            "thread": drafter, "title": "Approve before it goes out", "blocking": false, "parts": [part],
            "context": "The forecast is ready to go to finance; approving sends exactly the version shown here, declining sends nothing at all.",
        });
        made(&s.w.ok(World::agent(&drafter), Command::AskRaise(serde_json::from_value(args).unwrap())))
    };
    let preflight = |s: &Squash, revision: Option<&DeliverableRevisionId>| {
        json!({
            "kind": "preflight_approval", "category": "signature", "action": "Send the forecast to sign", "target": "Alex", "undo": "Void it",
            "deliverables": [{ "deliverable": s.d, "title": "Q3 forecast", "revision": revision }],
        })
    };
    let outward = |s: &Squash, attachment: Option<&AttachmentId>| {
        json!({
            "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "Q3 forecast", "body": "Hi Alex, the forecast is attached.",
            "attachments": [{ "name": "Q3 forecast.xlsx", "deliverable": s.d, "attachment": attachment }],
        })
    };
    for (file, answered) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut s = squash_setup(None);
        let r2 = s.r2.clone();
        let part = if file { outward(&s, Some(&attachment_of(&s.w, &r2))) } else { preflight(&s, Some(&r2)) };
        let ask = raise_with(&mut s, part);
        if answered {
            let yes = json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "through": "web" });
            s.w.ok(s.human.clone(), Command::AskAnswer(serde_json::from_value(yes).unwrap()));
        }
        let r3 = kept_own_slot(&mut s, |w, d| autosave(w, d, 3, EDITED_IN_PILL), &r2);
        // Past the revision shown, the run squashes again.
        let again = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 4, EDITED_IN_PILL)));
        assert_eq!(committed_detail(&again)["squashed"], r3.as_str());
        assert!(revision_row(&s.w, &r2).is_some());
    }
    for file in [false, true] {
        let mut s = squash_setup(None);
        let part = if file { outward(&s, None) } else { preflight(&s, None) };
        raise_with(&mut s, part);
        let saved = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 3, EDITED_IN_PILL)));
        assert_eq!(committed_detail(&saved)["squashed"], s.r2.as_str());
    }
}

/// An outward draft raised before the revision that reuses its file is not
/// among the asks a squash reads, so the squash lands and names the file;
/// the file is still kept while that ask is open, and no longer after.
#[test]
fn an_open_outward_draft_keeps_its_file_whenever_it_was_raised() {
    let mut s = squash_setup(None);
    let project = find(&s.w, &s.d).project.unwrap();
    let role = s.w.role("drafter", |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.drafts_outward = true;
    });
    let drafter = s.w.thread_in(&project, &role, "Send the forecast");
    let file = AttachmentId::from_ulid(ulid::Ulid::new());
    assert!(!s.w.store.attachment_referenced_by_deliverables(&file).unwrap());
    let args = json!({
        "thread": drafter, "title": "Approve before it goes out", "blocking": false,
        "context": "The forecast is ready to go to finance; approving sends exactly the version shown here, declining sends nothing at all.",
        "parts": [{
            "kind": "outward_draft", "channel": "email", "to": ["alex@supplier.example"], "subject": "Q3 forecast", "body": "Hi Alex, the forecast is attached.",
            "attachments": [{ "name": "Q3 forecast.xlsx", "attachment": file }],
        }],
    });
    let ask: AskId = made(&s.w.ok(World::agent(&drafter), Command::AskRaise(serde_json::from_value(args).unwrap())));
    assert!(s.w.store.attachment_referenced_by_deliverables(&file).unwrap(), "the open ask alone");

    let reuse = DeliverableCommitRevision { content_ref: RevisionContentRef::Attachment { attachment: file.clone() }, ..autosave(&s.w, &s.d, 3, EDITED_IN_PILL) };
    s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(reuse));
    let over = s.w.ok(s.human.clone(), Command::DeliverableCommitRevision(autosave(&s.w, &s.d, 4, EDITED_IN_PILL)));
    assert_eq!(committed_detail(&over)["squashed_attachment"], file.as_str(), "the ask is older than the save it squashed");
    assert!(s.w.store.attachment_referenced_by_deliverables(&file).unwrap(), "kept for the ask");

    s.w.ok(s.human.clone(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask, note: String::new() }));
    assert!(!s.w.store.attachment_referenced_by_deliverables(&file).unwrap(), "nothing open names it");
}

// ------------------------------------------------------- what changed since

/// What the feed is told changed among deliverables and pages after `rev`.
fn touched(w: &World, rev: Revision) -> Vec<DeliverablesTouched> {
    w.store.deliverables_touched(rev).unwrap()
}

/// Runs `change`, and says what it touched.
fn touches(w: &mut World, change: impl FnOnce(&mut World)) -> Vec<DeliverablesTouched> {
    let before = w.store.revision();
    change(w);
    assert!(w.store.revision() > before, "the change moved the record");
    let found = touched(w, before);
    assert!(touched(w, w.store.revision()).is_empty(), "nothing after it");
    found
}

fn one(project: Option<&ProjectId>, id: &DeliverableId) -> Vec<DeliverablesTouched> {
    vec![DeliverablesTouched { project: project.cloned(), deliverables: vec![id.clone()], pages: false, more: false }]
}

/// Everything that changes what a list of deliverables shows names the
/// deliverable once, under its project: itself, its revisions and its notes.
#[test]
fn every_change_to_a_deliverable_its_revisions_or_notes_names_it_under_its_project() {
    let mut w = World::new();
    let p = w.project("Finance");
    let human = w.member();
    let agent = World::agent(&w.thread(Some(&p), "Forecast agent"));
    let mut made = None;
    let found = touches(&mut w, |w| made = Some(register(w, Some(&p), "Q3 forecast.xlsx")));
    let d = made.unwrap();
    assert_eq!(found, one(Some(&p), &d), "registered");
    let named = one(Some(&p), &d);
    assert_eq!(touches(&mut w, |w| drop(commit(w, human.clone(), &d, 1))), named, "a revision committed");

    // A proposal moves no head, and turned down it moves nothing of the
    // deliverable itself.
    let mut proposal = None;
    assert_eq!(touches(&mut w, |w| proposal = Some(propose(w, agent.clone(), &d, 2))), named, "proposed");
    let decide = |revision: DeliverableRevisionId, decision, superseded_by| Command::DeliverableResolveProposal(DeliverableResolveProposal { revision, decision, superseded_by });
    let turned_down = proposal.take().unwrap();
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), decide(turned_down, ProposalDecision::Reject, None)))), named, "rejected");
    let accepted = propose(&mut w, agent.clone(), &d, 3);
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), decide(accepted, ProposalDecision::Accept, None)))), named, "accepted");
    let replaced = propose(&mut w, agent.clone(), &d, 4);
    let head = find(&w, &d).head_revision.unwrap();
    let merge = revision_of(&w.ok(human.clone(), Command::DeliverableCommitRevision(commit_args(&d, 5, None, Some(vec![head, replaced.clone()]))))).0;
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), decide(replaced, ProposalDecision::Supersede, Some(merge))))), named, "superseded");

    let mut made = None;
    assert_eq!(touches(&mut w, |w| made = Some(note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "Check this", false))))), named, "a note added");
    let draft = made.unwrap();
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { body: Some("Check that".into()), ..update(&draft) })))), named, "its words changed");
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), Command::DeliverableNoteDiscard(DeliverableNoteDiscard { note: draft.clone() })))), named, "discarded, though its row is gone");
    let sent = note_of(&w.ok(human.clone(), note_add(&d, DeliverableSelector::Whole, "And this", true)));
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), Command::DeliverableNoteUpdate(DeliverableNoteUpdate { status: Some(NoteStatus::Resolved), ..update(&sent) })))), named, "resolved");

    let archive = |archived| Command::DeliverableArchive(DeliverableArchive { deliverable: d.clone(), archived });
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), archive(true)))), named, "archived");
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), archive(false)))), named, "restored");

    let asset = Command::DeliverableRegister(DeliverableRegister { project: Some(p.clone()), name: Some("Stem.wav".into()), media_type: Some("audio/wav".into()), source: Some(artifact()), role: Some(DeliverableRole::WorkingAsset), parent_deliverable: Some(d.clone()), ..Default::default() });
    let asset = deliverable_of(&w.ok(human.clone(), asset)).0;
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), Command::DeliverablePromote(DeliverablePromote { deliverable: asset.clone(), name: None })))), one(Some(&p), &asset), "promoted");
}

/// Each place is told of once: outside projects first, then each project,
/// with its pages; other work names nothing.
#[test]
fn what_changed_is_told_by_place_with_pages_and_other_work_names_nothing() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let human = w.member();
    let before = w.store.revision();
    w.thread(Some(&p), "Forecast agent");
    assert!(touched(&w, before).is_empty(), "a thread is no deliverable");

    let page = |project: Option<&ProjectId>| vec![DeliverablesTouched { project: project.cloned(), deliverables: Vec::new(), pages: true, more: false }];
    let mut made = String::new();
    assert_eq!(touches(&mut w, |w| made = page_of(w, Some(&p), None, "Brief", "markdown")), page(Some(&p)));
    let version = Command::PageAddVersion(PageAddVersion { retention_sources: Default::default(), page: made.parse().unwrap(), content: None, blob: format!("sha256:{}", sha(8)) });
    assert_eq!(touches(&mut w, |w| drop(w.ok(human.clone(), version))), page(Some(&p)), "a new version of it");
    let own = w.thread(None, "Own work");
    assert_eq!(touches(&mut w, |w| drop(page_of(w, None, Some(&own), "Note to self", "markdown"))), page(None));

    let before = w.store.revision();
    let (a, b) = (register(&mut w, Some(&p), "A.xlsx"), register(&mut w, Some(&p), "B.xlsx"));
    commit(&mut w, human.clone(), &a, 1);
    let home = register(&mut w, None, "Home.xlsx");
    let legal = register(&mut w, Some(&q), "Contract.xlsx");
    page_of(&mut w, Some(&q), None, "Other brief", "markdown");
    let mut both = vec![a, b];
    both.sort();
    let mut projects = vec![
        DeliverablesTouched { project: Some(p), deliverables: both, pages: false, more: false },
        DeliverablesTouched { project: Some(q), deliverables: vec![legal], pages: true, more: false },
    ];
    projects.sort_by(|a, b| a.project.cmp(&b.project));
    projects.insert(0, DeliverablesTouched { project: None, deliverables: vec![home], pages: false, more: false });
    assert_eq!(touched(&w, before), projects);
}

/// A place names 64 at most; one more, and it says only that there are more,
/// while another place still names its own.
#[test]
fn a_place_past_its_most_names_none_and_says_there_are_more() {
    let mut w = World::new();
    let p = w.project("Finance");
    let q = w.project("Legal");
    let before = w.store.revision();
    let mut all: Vec<DeliverableId> = (0..DELIVERABLES_TOUCHED_MOST).map(|n| register(&mut w, Some(&p), &format!("Sheet {n}.xlsx"))).collect();
    all.sort();
    assert_eq!(touched(&w, before), [DeliverablesTouched { project: Some(p.clone()), deliverables: all, pages: false, more: false }], "as many as it may");
    register(&mut w, Some(&p), "One more.xlsx");
    page_of(&mut w, Some(&p), None, "Brief", "markdown");
    let legal = register(&mut w, Some(&q), "Contract.xlsx");
    let found = touched(&w, before);
    assert_eq!(found.len(), 2);
    assert!(found.contains(&DeliverablesTouched { project: Some(p), deliverables: Vec::new(), pages: true, more: true }), "{found:?}");
    assert!(found.contains(&one(Some(&q), &legal)[0]), "{found:?}");
}

/// What the sync feed reads after each batch while a list is on screen walks
/// each table's `rev` index (what changed), never a table or a temporary
/// B-tree.
#[test]
fn the_deliverables_touched_read_walks_the_rev_indexes() {
    let w = World::new();
    let sql = pill_record::deliverables_touched_sql().replace("?1", "41");
    let plan = w.store.explain(&sql).unwrap();
    for table in ["r_deliverable", "r_deliverable_revision", "r_deliverable_note", "r_page"] {
        assert!(plan.contains(&format!("{table}_rev (rev>?)")), "{table}: {plan}");
    }
    assert!(!plan.contains("SCAN"), "{plan}");
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}
