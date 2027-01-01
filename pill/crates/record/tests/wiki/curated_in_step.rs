//! Memory's curated tier in step with the rows as a record is used, so
//! that opening it again need not check every document.
//!
//! - A document made from a row besides its own follows that one in the
//!   same change: a project's compartment, the name of the role a rule is
//!   for, and whose thread an answered ask or a decision is from. Only what
//!   changed is written: the names a document went by, what its enrichment
//!   gave and the edges between documents stay.
//! - What a change leaves is what a check of the whole index would
//!   ([`in_step`]).
//! - A record left in step is opened without that check. It is made where
//!   anything says the index may not be in step: no word of it
//!   (`curated_state`), another build's reading of the rows, events or
//!   documents it did not count, a trigger on its tables, a schema step
//!   run, or the member asking (`PILL_CURATED_RECONCILE=1`).
//!
//! - An index damaged on disk is put right by the next open: where the
//!   damage is seen by the look every open takes, or by a search or a
//!   change that failed on it since. A page of the file damaged under it
//!   never keeps the record from opening: its tables are left where they are
//!   under another name and made again beside them, or, where they cannot
//!   be, nothing is found in it and every other change is taken.
//! - One document's words lost keep no other from being found.
//!
//! Whether an open checked is told by a title planted in the index alone:
//! a check puts it right, and nothing else looks.
//!
//! Every name here is synthetic. Run with
//! `cargo test -p pill-record --test wiki curated_in_step::`.

use crate::common;

use std::path::{Path, PathBuf};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CuratedReach, CuratedState, RecordStore, SqliteStore, StoreError, CURATED_KINDS, CURRENT_SCHEMA_VERSION};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::json;

/// A record in a folder of its own, removed when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("pill-curated-step-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }

    fn record(&self) -> PathBuf {
        self.0.join("record.db")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn raw(path: &Path, sql: &str) {
    Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

/// Every document, byte for byte, by its id.
fn tier(path: &Path) -> Vec<(String, String)> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn
        .prepare(
            "SELECT d.doc_id, json_array(d.fts, d.kind, d.row_id, d.project_id, d.compartment_id, d.thread_id, d.contact_id, d.role_id, \
             d.audience, d.path, d.at, d.title, d.superseded_by, d.answered_by, f.title, f.heading, f.body, hex(f.alias)) \
             FROM curated_doc d LEFT JOIN curated_fts f ON f.rowid = d.fts ORDER BY d.doc_id",
        )
        .unwrap();
    let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    rows
}

fn column(path: &Path, doc: &str, column: &str) -> Option<String> {
    let conn = Connection::open(path).unwrap();
    conn.query_row(&format!("SELECT {column} FROM curated_doc WHERE doc_id = ?1"), [doc], |row| row.get::<_, Option<String>>(0)).optional().unwrap().flatten()
}

fn alias(path: &Path, doc: &str) -> String {
    let conn = Connection::open(path).unwrap();
    conn.query_row("SELECT f.alias FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1", [doc], |row| row.get(0)).unwrap()
}

/// `curated_state`, without its stamp: schema, revision, event, documents,
/// dirty.
fn state(path: &Path) -> (i64, i64, i64, i64, i64) {
    let conn = Connection::open(path).unwrap();
    conn.query_row("SELECT schema_version, last_rev, last_seq, doc_count, dirty FROM curated_state WHERE id = 1", [], |row| {
        Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?))
    })
    .unwrap()
}

/// What `curated_state` should say of the record as it is.
fn counted(path: &Path) -> (i64, i64, i64, i64, i64) {
    let conn = Connection::open(path).unwrap();
    let (rev, seq, docs) = conn
        .query_row("SELECT (SELECT MAX(rev) FROM events), (SELECT MAX(seq) FROM events), (SELECT count(*) FROM curated_doc)", [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap();
    (i64::from(CURRENT_SCHEMA_VERSION), rev, seq, docs, 0)
}

/// The record as it is, checked whole in a copy: nothing in it is
/// otherwise than the changes left it.
fn in_step(path: &Path, when: &str) {
    in_step_in(path, when, |copy| {
        Connection::open(path).unwrap().execute("VACUUM INTO ?1", [copy.to_str().unwrap()]).unwrap();
    });
}

/// [`in_step`] of a closed record, copied as a file: SQLite copies no
/// damaged page, and one may be left in it, in a table nothing reads.
fn in_step_closed(path: &Path, when: &str) {
    in_step_in(path, when, |copy| {
        folded(path);
        std::fs::copy(path, copy).unwrap();
    });
}

/// The closed record's log folded back into its file.
fn folded(path: &Path) {
    Connection::open(path).unwrap().query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
}

fn in_step_in(path: &Path, when: &str, copied: impl FnOnce(&Path)) {
    assert_eq!(state(path), counted(path), "{when}: what the record says of its index");
    let copy = Folder::new(&format!("copy-{}", when.replace(|c: char| !c.is_alphanumeric(), "-")));
    copied(&copy.record());
    raw(&copy.record(), "DROP TABLE curated_state");
    let before = tier(&copy.record());
    drop(SqliteStore::open(copy.record()).unwrap());
    assert_eq!(tier(&copy.record()), before, "{when}: a check of the whole index changes nothing");
}

const PLANTED: &str = "Planted in the index alone";

/// Plants a title in one document, with nothing `curated_state` counts
/// changed; whether the next open put it right.
fn checked_by_an_open(path: &Path, doc: &str) -> bool {
    let conn = Connection::open(path).unwrap();
    assert_eq!(conn.execute("UPDATE curated_doc SET title = ?2 WHERE doc_id = ?1", params![doc, PLANTED]).unwrap(), 1);
    drop(conn);
    drop(SqliteStore::open(path).unwrap());
    column(path, doc, "title").as_deref() != Some(PLANTED)
}

/// A page written, over the one there is where there is one: its document.
fn wiki(w: &mut World, project: &ProjectId, slug: &str, title: &str, body: &str) -> String {
    let there = w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == slug && p.project.as_ref() == Some(project)).map(|p| p.version);
    w.ok(w.member(), Command::WikiWrite(WikiWrite { project: Some(project.clone()), slug: slug.into(), title: Some(title.into()), summary: Some("A synthetic page".into()), body: body.into(), expected_version: there, change_summary: "Written".into(), ..Default::default() }));
    let page = w.store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == slug && p.project.as_ref() == Some(project)).unwrap();
    format!("wiki:{}", page.id)
}

fn enrich(store: &SqliteStore, newer: &str, phrase: &str, older: &[String]) {
    let source = store.curated_enrich_source(newer, 8).unwrap().unwrap();
    let done = store.curated_apply_enrichment(newer, &source.stamp, &[phrase.into()], older).unwrap();
    assert_eq!((done.aliases, done.superseded), (1, older.len()), "{done:?}");
}

/// An ask raised in `thread` and answered by the member: its document.
fn answered(w: &mut World, thread: &ThreadId, title: &str) -> String {
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).unwrap();
    part.id = Some("p1".into());
    let raise = Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![part],
        together: false,
        brief: Brief { context: format!("About {title}"), ..Default::default() },
        blocks: Vec::new(),
    });
    let ask: AskId = made(&w.ok(w.member(), raise));
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Text { text: "The north hide".into() }, through: "web".into(), note: String::new(), expect_rev: None }));
    format!("ask:{ask}")
}

fn compartment(w: &mut World, name: &str) -> CompartmentId {
    made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })))
}

fn wall(w: &mut World, project: &ProjectId, compartment: Option<&CompartmentId>) {
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: compartment.cloned() }));
}

/// A record with one page, closed; its path and the page's document.
fn left(name: &str) -> (Folder, PathBuf, String) {
    let folder = Folder::new(name);
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let page = wiki(&mut w, &alpha, "plover-roost", "Plover roost", "# Plover\nThe roost count.");
    drop(w);
    (folder, path, page)
}

// ------------------------------------------------- followed as it changes

#[test]
fn a_project_moved_between_compartments_takes_its_documents_with_it_at_once() {
    let folder = Folder::new("walls");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let (alpha, beta) = (w.project("Alpha"), w.project("Beta"));
    let old = wiki(&mut w, &alpha, "dunlin-old", "Dunlin draft", "# Dunlin\nThe old rack.");
    w.pass(MINUTE);
    let new = wiki(&mut w, &alpha, "dunlin", "Dunlin first name", "# Dunlin\nThe new rack.");
    wiki(&mut w, &alpha, "dunlin", "Dunlin hosting", "# Dunlin\nThe new rack.");
    let others = wiki(&mut w, &beta, "knot", "Knot count", "# Knot\nThe count.");
    enrich(&w.store, &new, "sandpiper colocation", std::slice::from_ref(&old));
    let (first, second) = (compartment(&mut w, "First"), compartment(&mut w, "Second"));

    // Everything of each document but its compartment, its place in the
    // index too: none is written again.
    let but_walls = |path: &Path| -> Vec<(String, Vec<serde_json::Value>)> {
        tier(path)
            .into_iter()
            .map(|(doc, all)| {
                let mut all: Vec<serde_json::Value> = serde_json::from_str(&all).unwrap();
                all.remove(4);
                (doc, all)
            })
            .collect()
    };
    let before = but_walls(&path);
    let gone_by = alias(&path, &new);
    assert!(gone_by.contains("Dunlin first name") && gone_by.contains("sandpiper colocation"), "the premise: a name it went by, and an enrichment: {gone_by:?}");
    let of_alpha = |path: &Path| -> Vec<Option<String>> {
        let conn = Connection::open(path).unwrap();
        let mut stmt = conn.prepare("SELECT DISTINCT compartment_id FROM curated_doc WHERE project_id = ?1").unwrap();
        let rows = stmt.query_map([alpha.as_str()], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        rows
    };
    // The store is never opened again in between.
    for (to, when) in [(Some(&first), "none to one"), (Some(&second), "one to another"), (None, "out of one"), (Some(&first), "and in again")] {
        wall(&mut w, &alpha, to);
        assert_eq!(of_alpha(&path), [to.map(|c| c.to_string())], "{when}: every document of it, at once");
        assert_eq!(but_walls(&path), before, "{when}: nothing else of any document changed");
        assert_eq!(column(&path, &others, "compartment_id"), None, "{when}: another project's stays where it is");
        assert_eq!(alias(&path, &new), gone_by, "{when}");
        assert_eq!(column(&path, &old, "superseded_by").as_deref(), Some(new.as_str()), "{when}: the edge is kept");
        in_step(&path, &format!("walls {when}"));
    }
}

#[test]
fn a_rule_for_a_role_is_found_by_the_name_the_role_has_now() {
    let folder = Folder::new("roles");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let role = w.role("Ruff counter", |r| r.scope = Scope::Project { project: alpha.clone() });
    let origin = Origin { member: w.owner.clone(), words: "Count at dawn".into(), at: w.now, said_in: None, thread: None };
    let rule: RuleId = made(&w.ok(
        w.member(),
        Command::RuleAdd(RuleAdd { id: None, scope: Scope::Project { project: alpha.clone() }, role: Some(role.clone()), text: "Count at dawn".into(), origin: Some(origin), kind: RuleKind::Way, private: false, answers: Vec::new(), replaces: Vec::new() }),
    ));
    let doc = format!("rule:{rule}");
    enrich(&w.store, &doc, "first light tally", &[]);
    assert!(alias(&path, &doc).starts_with("Ruff counter"), "the premise");

    w.ok(w.member(), command("role.update", json!({ "role": role, "name": "Reeve keeper" })));
    let now = alias(&path, &doc);
    assert!(now.starts_with("Reeve keeper") && !now.contains("Ruff counter"), "by its new name alone: {now:?}");
    assert!(now.contains("first light tally"), "its enrichment kept: {now:?}");
    in_step(&path, "role renamed");

    w.ok(w.member(), command("role.remove", json!({ "role": role })));
    let now = alias(&path, &doc);
    assert!(!now.contains("Reeve keeper") && now.contains("first light tally"), "by no role's name: {now:?}");
    in_step(&path, "role removed");
}

/// The owner's assistant thread, before he has a contact: what comes under
/// it is his by its chain of parents alone, on no row of its own.
fn assistants(w: &mut World) -> ThreadId {
    const LINE: &str = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: LINE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{LINE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(LINE.into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+1 555 0100".into() }),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread")
}

fn under(w: &mut World, parent: &ThreadId, title: &str, parent_as: ParentAs) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    create.origin = Some(ThreadOrigin::Thread { thread: parent.clone() });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

#[test]
fn an_answered_ask_is_for_whom_its_thread_is_now_however_that_is_told() {
    let folder = Folder::new("owners");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let mine = assistants(&mut w);
    let helper = under(&mut w, &mine, "Tides", ParentAs::Helper);
    let deeper = under(&mut w, &helper, "Tide tables", ParentAs::Helper);
    let home = w.thread(None, "Setting up");
    let (of_mine, of_helper, of_deeper, of_home) =
        (answered(&mut w, &mine, "Which hide?"), answered(&mut w, &helper, "Which tide?"), answered(&mut w, &deeper, "Which table?"), answered(&mut w, &home, "Which desk?"));
    let audience = |doc: &str| column(&path, doc, "audience").unwrap();
    for doc in [&of_mine, &of_helper, &of_deeper] {
        assert_eq!(audience(doc), "owner", "the premise: his own, told by its chain");
    }
    assert_eq!(audience(&of_home), "member");
    in_step(&path, "owners asked");

    // Moved into a project, the helper is work, and so is what is under it
    // by its chain alone, on a row that did not change.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: helper.clone(), project: Some(alpha.clone()) }));
    assert_eq!((audience(&of_helper), audience(&of_deeper)), ("member".into(), "member".into()));
    assert_eq!(audience(&of_mine), "owner");
    in_step(&path, "owners moved in");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: helper.clone(), project: None }));
    in_step(&path, "owners moved out");

    // Settled, his assistant thread is one he had, and another is made.
    w.ok(w.member(), Command::ThreadArchive(serde_json::from_value(json!({ "thread": mine })).unwrap()));
    assert_eq!(audience(&of_mine), "owner", "still his");
    in_step(&path, "owners settled");
    // Removed, with its helpers: each keeps whose it was.
    w.ok(w.member(), Command::ThreadRemove(ThreadRemove { thread: mine.clone(), only_if_empty: false }));
    assert_eq!(audience(&of_mine), "owner", "a removed thread keeps whose it was");
    assert_eq!(audience(&of_home), "member");
    in_step(&path, "owners removed");
}

/// Whose a routine's run is, and what is under it, is the routine's to say:
/// given to a contact once its run has ended, the asks of both are the
/// contact's, across the wall from the owner's own, and his again when it is
/// given back. No thread's row is written for it.
#[test]
fn a_routine_given_to_another_takes_the_asks_of_its_runs_with_it() {
    let folder = Folder::new("routine");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let mine = assistants(&mut w);
    let dana: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Dana Reyes".into(), addresses: Vec::new(), place: None, projects: Vec::new() })));
    let routine = |id: Option<&RoutineId>, owner: Option<&ContactId>| {
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: id.cloned(),
            name: "Tide reminder".into(),
            owner: owner.cloned(),
            line: "iMessage".into(),
            when: RoutineWhen::Manual,
            text: "Say when the tide turns".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        })
    };
    let tides: RoutineId = made(&w.ok(w.member(), routine(None, None)));
    let run: RunId = made(&w.hub(Command::HubRunStarted(RunStart { id: None, routine: tides.clone(), asked: false, cause: None })).unwrap());
    let ran: ThreadId = made(&w.ok(Actor::Routine { routine: tides.clone() }, Command::ThreadCreate(new_thread(None, "Tide reminder"))));
    let helper = under(&mut w, &ran, "Tide tables", ParentAs::Helper);
    let (of_run, of_helper, of_mine) = (answered(&mut w, &ran, "Which tide?"), answered(&mut w, &helper, "Which table?"), answered(&mut w, &mine, "Which hide?"));
    w.hub(Command::HubRunEnded(RunEnd { run, result: RunResult::Ok, counts: RunCounts::default(), summary: String::new(), error: None, items: Vec::new(), position: None })).unwrap();
    let whose = |doc: &str| (column(&path, doc, "audience").unwrap(), column(&path, doc, "contact_id"));
    let (his, danas) = (("owner".to_owned(), None), ("contact".to_owned(), Some(dana.to_string())));
    assert_eq!([whose(&of_run), whose(&of_helper), whose(&of_mine)], [his.clone(), his.clone(), his.clone()], "the premise: his, told by his routine");
    in_step(&path, "routine ran");

    let rows = |w: &World| [&ran, &helper].map(|t| w.store.find::<Thread>(t.as_str()).unwrap().unwrap());
    let before = rows(&w);
    for (owner, now, when) in [(Some(&dana), &danas, "given to a contact"), (None, &his, "given back"), (Some(&dana), &danas, "and to the contact again")] {
        w.ok(w.member(), routine(Some(&tides), owner));
        assert_eq!([&whose(&of_run), &whose(&of_helper)], [now, now], "{when}: its run's, and what is under it, at once");
        assert_eq!(whose(&of_mine), his, "{when}: his own stay his");
        assert_eq!(rows(&w), before, "{when}: the premise, no thread's row says it");
        in_step(&path, &format!("routine {when}"));
    }
}

/// Which thread is the owner's assistant's is the workspace's to say (as
/// whose a routine's run is, is the routine's: the test above): written
/// otherwise, by any command, the asks of the threads told by it follow.
#[test]
fn a_row_no_thread_owns_tells_whose_asks_are_as_well() {
    let folder = Folder::new("workspace");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let home = w.thread(None, "Setting up");
    let below = under(&mut w, &home, "Tides", ParentAs::Helper);
    let (of_home, of_below) = (answered(&mut w, &home, "Which desk?"), answered(&mut w, &below, "Which tide?"));
    let audience = |doc: &str| column(&path, doc, "audience").unwrap();
    assert_eq!((audience(&of_home), audience(&of_below)), ("member".into(), "member".into()));
    // An older record's chat with him, whose thread the hub takes for his
    // assistant thread as it starts (`move_personal_channel`).
    drop(w);
    let chat = json!({ "member": Connection::open(&path).unwrap().query_row("SELECT id FROM r_member", [], |row| row.get::<_, String>(0)).unwrap(),
        "provider": "sendblue", "address": "+1 555 0100", "key_ref": "sendblue/both", "thread": home, "state": "ok" });
    let conn = Connection::open(&path).unwrap();
    conn.execute("UPDATE r_workspace SET body = json_set(body, '$.personal_channel', json(?1))", [chat.to_string()]).unwrap();
    drop(conn);
    let mut store = SqliteStore::open(&path).unwrap();
    store.tick(START + HOUR).unwrap();
    assert_eq!(store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.as_ref(), Some(&home), "the premise: taken for his");
    assert_eq!((audience(&of_home), audience(&of_below)), ("owner".into(), "owner".into()), "his now, and what is under it");
    in_step(&path, "workspace");
}

/// A decision (schema 13) is in its project's compartment, and its audience
/// is its thread's: both follow, as do what supersedes it and its leaving
/// the index once retracted.
#[test]
fn a_decision_is_followed_through_its_project_its_thread_and_what_supersedes_it() {
    let folder = Folder::new("decisions");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let plan = w.thread(Some(&alpha), "Plan the count");
    let decided = |w: &mut World, title: &str, more: serde_json::Value| -> (DecisionId, String) {
        let mut args = json!({ "project": alpha, "title": title, "statement": format!("{title}, from the north hide"), "thread": plan });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        match w.ok(w.member(), command("decision.record", args)).output {
            Output::Decision { id, .. } => (id.clone(), format!("decision:{id}")),
            other => panic!("no decision: {other:?}"),
        }
    };
    let (first, of_first) = decided(&mut w, "Count at dawn", json!({}));
    in_step(&path, "decision recorded");
    let sealed = compartment(&mut w, "Sealed");
    wall(&mut w, &alpha, Some(&sealed));
    assert_eq!(column(&path, &of_first, "compartment_id"), Some(sealed.to_string()), "with its project, at once");
    in_step(&path, "decision walled");
    wall(&mut w, &alpha, None);

    let (second, of_second) = decided(&mut w, "Count at dusk", json!({ "supersedes": first }));
    assert_eq!(column(&path, &of_first, "superseded_by").as_deref(), Some(of_second.as_str()));
    assert!(alias(&path, &of_first).starts_with("decision superseded"), "{:?}", alias(&path, &of_first));
    in_step(&path, "decision superseded");

    w.ok(w.member(), command("decision.retract", json!({ "id": second })));
    assert_eq!(column(&path, &of_second, "title"), None, "a retracted one leaves the index");
    in_step(&path, "decision retracted");
    w.ok(w.member(), Command::ThreadRemove(ThreadRemove { thread: plan.clone(), only_if_empty: false }));
    assert_eq!(column(&path, &of_first, "audience").as_deref(), Some("project"), "its thread removed, whose it was stays");
    in_step(&path, "decision thread removed");
}

/// A contact the owner's assistant talks to on its line, trusted, and the
/// conversation it opened.
fn trusted(w: &mut World, place: &PlaceId, name: &str, phone: &str) -> (ContactId, Actor) {
    let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", from, "hi", 1))).unwrap();
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.state == RequestState::Waiting).expect("they ask to be let in").id;
    let contact: ContactId = made(&w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place.clone())),
            name: Some(name.into()),
            contact: None,
            confirm_preapproval: false,
            preapproval: None,
            messages: Vec::new(),
            change_access: false,
        }),
    ));
    let thread = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_id == contact)).expect("their conversation").id;
    (contact, World::agent(&thread))
}

/// A shared assistant note (schema 16) says in the index whom it is about,
/// who wrote it and what took its place, each from its own row alone: so
/// who reads it may change (a contact trusted less, blocked, walled off or
/// removed), and nothing of it is written or left behind. That is held as
/// it is read (`CircleReach`, `walled_contacts`).
#[test]
fn a_shared_note_is_followed_and_who_may_read_it_changes_nothing_of_it() {
    let folder = Folder::new("notes");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let mine = World::agent(&assistants(&mut w));
    let place = w.place("Guests", 8);
    let (tara, taras) = trusted(&mut w, &place, "Tara", "+1 555 0111");
    let (rae, raes) = trusted(&mut w, &place, "Rae", "+1 555 0133");
    let keep = |w: &mut World, by: &Actor, scope: AssistantNoteScope, about: Option<&ContactId>, title: &str, old: Option<&AssistantNoteId>| -> (AssistantNoteId, String) {
        let note = AssistantNoteWrite { scope, contact_id: about.cloned(), title: title.into(), body: format!("{title}, at the hide."), supersedes: old.cloned(), ..Default::default() };
        match w.ok(by.clone(), Command::AssistantNoteWrite(note)).output {
            Output::AssistantNote { id, .. } => (id.clone(), format!("assistant_note:{id}")),
            other => panic!("not a note: {other:?}"),
        }
    };
    let told = |doc: &str| ["audience", "path", "contact_id", "answered_by", "superseded_by"].map(|c| column(&path, doc, c));
    let said = |audience: &str, path: &str, about: Option<&ContactId>, by: Option<&ContactId>, next: Option<&str>| {
        [Some(audience.to_owned()), Some(path.to_owned()), about.map(ToString::to_string), Some(by.map_or("owner".to_owned(), ToString::to_string)), next.map(str::to_owned)]
    };

    let (own, of_own) = keep(&mut w, &mine, AssistantNoteScope::OwnerOnly, None, "Hide budget", None);
    let (_, of_about) = keep(&mut w, &mine, AssistantNoteScope::TrustedCircle, Some(&tara), "Tara counts", None);
    let (walk, of_walk) = keep(&mut w, &taras, AssistantNoteScope::TrustedCircle, None, "Walk Sunday", None);
    let (_, of_with) = keep(&mut w, &raes, AssistantNoteScope::WithOwner, None, "Rae's gift", None);
    assert_eq!(told(&of_own), said("owner", "owner_only", None, None, None));
    assert_eq!(told(&of_about), said("owner", "trusted_circle", Some(&tara), None, None));
    assert_eq!(told(&of_walk), said("owner", "trusted_circle", Some(&tara), Some(&tara), None), "about no one: whose conversation wrote it");
    assert_eq!(told(&of_with), said("owner", "with_owner", Some(&rae), Some(&rae), None));
    in_step(&path, "notes kept");

    // Another in its place; and one settled.
    let (_, of_next) = keep(&mut w, &taras, AssistantNoteScope::TrustedCircle, None, "Walk Monday", Some(&walk));
    assert_eq!(told(&of_walk), said("owner", "trusted_circle", Some(&tara), Some(&tara), Some(&of_next)));
    w.ok(mine.clone(), Command::AssistantNoteResolve(AssistantNoteResolve { id: own }));
    assert!(alias(&path, &of_own).starts_with("assistant note owner only settled"), "{:?}", alias(&path, &of_own));
    in_step(&path, "notes superseded and settled");

    // Who may read them, changed every way: not a byte of any moves.
    let notes = |path: &Path| tier(path).into_iter().filter(|(doc, _)| doc.starts_with("assistant_note:")).collect::<Vec<_>>();
    let before = notes(&path);
    let private = Capabilities { hive_mind: Some(AssistantHiveMindMode::TrustedCircle), private_from_contacts: true, ..Capabilities::preset(Tier::Trusted).unwrap() };
    w.ok(w.member(), Command::AssistantContactSetTier(ContactSetTier { contact: rae.clone(), access: AccessChoice { tier: Tier::Custom, caps: Some(private), seed: None } }));
    assert_eq!(notes(&path), before);
    in_step(&path, "notes private from contacts");
    w.ok(w.member(), Command::AssistantContactBlock(ContactBlock { contact: Some(rae.clone()), request: None }));
    assert_eq!(notes(&path), before);
    in_step(&path, "notes blocked");
    w.ok(w.member(), command("contact.remove", json!({ "contact": tara })));
    assert_eq!(notes(&path), before);
    in_step(&path, "notes contact removed");
    drop(w);
    assert!(!checked_by_an_open(&path, &of_next), "all of it followed: opened without a check");
}

/// An ask for several gates is found by each.
#[test]
fn an_ask_for_several_gates_is_found_by_each_of_them() {
    let folder = Folder::new("gates");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let thread = w.thread(Some(&alpha), "Count");
    let mut part: NewPart = serde_json::from_value(PartKind::Text.example()).unwrap();
    part.id = Some("p1".into());
    let raise = command("ask.raise", json!({ "thread": thread, "title": "Order the hide?", "blocking": false, "gates": ["outside", "irreversible"], "parts": [part], "brief": { "context": "A new hide." } }));
    let ask: AskId = made(&w.ok(w.member(), raise));
    let doc = format!("ask:{ask}");
    assert_eq!(column(&path, &doc, "title"), None, "an open ask is not indexed");
    w.ok(w.member(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": "Yes" }, "through": "web" })));
    let now = alias(&path, &doc);
    assert!(now.contains("outside") && now.contains("irreversible"), "{now:?}");
    in_step(&path, "gates");
}

/// An ask this build does not read, which an earlier one indexed, has an
/// address with a token in it cut as the hub starts, past the write every
/// other change makes: its document, made of it uncut, goes with it.
#[test]
fn an_ask_that_no_longer_reads_and_is_cut_at_a_start_leaves_the_index() {
    let folder = Folder::new("unread");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let thread = w.thread(Some(&alpha), "Count");
    let doc = answered(&mut w, &thread, "Which server?");
    drop(w);
    let id = doc.trim_start_matches("ask:");
    let spec = json!({ "kind": "of_another_build", "of": { "command": { "name": "node.set_mcp_servers", "args": { "servers": [{ "name": "hides", "target": "https://ops:Kestrel77@hides.example/mcp" }] } } } });
    let conn = Connection::open(&path).unwrap();
    assert_eq!(conn.execute("UPDATE r_ask SET body = json_set(body, '$.parts[0].spec', json(?2)) WHERE id = ?1", params![id, spec.to_string()]).unwrap(), 1);
    let kept = || conn.query_row("SELECT body FROM r_ask WHERE id = ?1", [id], |row| row.get::<_, String>(0)).unwrap();
    assert!(serde_json::from_str::<Ask>(&kept()).is_err() && kept().contains("Kestrel77"), "the premise: it does not read");

    let mut store = SqliteStore::open(&path).unwrap();
    assert!(column(&path, &doc, "title").is_some(), "the premise: opened without a check, its document is there");
    store.apply(&Envelope::new("start", Actor::Hub, Command::HubConnectionFound(ConnectionFound::default())), START + HOUR).unwrap();
    assert!(!kept().contains("Kestrel77"), "cut: {}", kept());
    assert_eq!(column(&path, &doc, "title"), None, "and its document gone");
    in_step(&path, "unread cut");
}

// ------------------------------------------------------ opened without it

#[test]
fn a_record_left_in_step_is_opened_without_a_check_of_every_document() {
    let (_folder, path, page) = left("clean");
    in_step(&path, "clean left");
    assert!(!checked_by_an_open(&path, &page), "opened again, nothing looked");

    // Used, by changes that write documents, take one out, are refused,
    // come several at once or change none, and by the hub's ticks: still
    // in step, and still opened without a look.
    let mut store = SqliteStore::open(&path).unwrap();
    let owner = store.all::<Member>().unwrap().remove(0).id;
    let actor = Actor::Member { member: owner };
    let alpha = store.all::<Project>().unwrap().remove(0).id;
    let write = |n: u32, archived: bool| {
        let args = if archived { json!({ "project": alpha, "slug": format!("tally-{n}") }) } else { json!({ "project": alpha, "slug": format!("tally-{n}"), "title": format!("Tally {n}"), "summary": "A synthetic page", "body": "# Tally" }) };
        Envelope::new(format!("w-{n}-{archived}"), actor.clone(), command(if archived { "wiki.archive" } else { "wiki.write" }, args))
    };
    let docs = state(&path).3;
    store.apply(&write(1, false), START + HOUR).unwrap();
    assert_eq!((state(&path), state(&path).3), (counted(&path), docs + 1));
    let several = store.apply_all(&[write(2, false), write(2, false), write(9, true), write(3, false)], START + HOUR);
    assert!(several[0].is_ok() && several[2].is_err() && several[3].is_ok(), "{several:?}");
    assert_eq!((state(&path), state(&path).3), (counted(&path), docs + 3), "a refused one leaves nothing behind");
    store.apply(&write(1, true), START + HOUR).unwrap();
    assert_eq!((state(&path), state(&path).3), (counted(&path), docs + 2));
    for n in 0..3 {
        store.tick(START + DAY + n * HOUR).unwrap();
        assert_eq!(state(&path), counted(&path), "tick {n}");
    }
    drop(store);
    assert_eq!(column(&path, &page, "title").as_deref(), Some(PLANTED), "the title planted is still there");
    assert!(!checked_by_an_open(&path, &page));
    raw(&path, "UPDATE curated_state SET dirty = 1");
    assert!(checked_by_an_open(&path, &page), "and a check would have put it right");
    in_step(&path, "clean used");
}

#[test]
fn whatever_says_the_index_may_not_be_in_step_has_every_document_checked() {
    // What an open may find, each made on a record left in step.
    let newer_event = "INSERT INTO events (seq, rev, at, actor, cause, kind, row_kind, row_id, detail) \
         SELECT seq + 1, rev + 1, at, actor, NULL, kind, row_kind, row_id, detail FROM events ORDER BY seq DESC LIMIT 1;";
    let cases: Vec<(&str, String)> = vec![
        ("no word of it, as a build before it left the record", "DROP TABLE curated_state;".into()),
        ("its one row gone", "DELETE FROM curated_state;".into()),
        ("said in another shape", "DROP TABLE curated_state; CREATE TABLE curated_state (id INTEGER PRIMARY KEY, stamp TEXT); INSERT INTO curated_state VALUES (1, 'x');".into()),
        ("another build's reading of the rows", "UPDATE curated_state SET stamp = 'derived=0;' || stamp;".into()),
        ("another schema's", "UPDATE curated_state SET schema_version = schema_version - 1;".into()),
        ("dirty", "UPDATE curated_state SET dirty = 1;".into()),
        ("an event a build before it wrote", newer_event.into()),
        ("a revision behind", "UPDATE curated_state SET last_rev = last_rev - 1;".into()),
        ("an event behind", "UPDATE curated_state SET last_seq = last_seq - 1;".into()),
        ("a document taken out", "DELETE FROM curated_doc WHERE doc_id = (SELECT max(doc_id) FROM curated_doc WHERE kind = 'role' OR path = 'rules');".into()),
        ("a document put in", "INSERT INTO curated_doc (doc_id, kind, row_id, audience, at, title) VALUES ('board:none', 'board', 'none', 'project', 1, 'Of no post');".into()),
        ("a trigger on its documents", "CREATE TRIGGER left_behind AFTER INSERT ON curated_doc BEGIN SELECT 1; END;".into()),
        ("a schema step to run", format!("PRAGMA user_version = {};", CURRENT_SCHEMA_VERSION - 1)),
    ];
    for (n, (what, sql)) in cases.into_iter().enumerate() {
        let (_folder, path, page) = left(&format!("guard-{n}"));
        assert!(!checked_by_an_open(&path, &page), "{what}: the premise, no check yet");
        raw(&path, &sql);
        assert!(checked_by_an_open(&path, &page), "{what}: checked");
        assert_eq!(state(&path), counted(&path), "{what}: and said to be in step after");
        if !what.contains("trigger") {
            assert!(!checked_by_an_open(&path, &page), "{what}: once");
            raw(&path, "UPDATE curated_state SET dirty = 1");
            assert!(checked_by_an_open(&path, &page));
            in_step(&path, &format!("guard {n}"));
        }
    }
}

/// A record this build left, used by one that knows nothing of
/// `curated_state` (rolled back to), then opened by this one again: what
/// that build changed and did not follow is put right, and what
/// enrichments gave is kept.
#[test]
fn a_record_used_by_a_build_before_it_is_checked_and_keeps_its_enrichment() {
    let folder = Folder::new("rollback");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let page = wiki(&mut w, &alpha, "plover-roost", "Plover roost", "# Plover\nThe roost count.");
    enrich(&w.store, &page, "ringed plover roost", &[]);
    let sealed = compartment(&mut w, "Sealed");
    let said = {
        let conn = Connection::open(&path).unwrap();
        conn.query_row("SELECT json_array(stamp, schema_version, last_rev, last_seq, doc_count, dirty) FROM curated_state", [], |row| row.get::<_, String>(0)).unwrap()
    };
    wall(&mut w, &alpha, Some(&sealed));
    drop(w);
    // As that build leaves it: the project walled off, its documents not,
    // and not a word of it.
    let conn = Connection::open(&path).unwrap();
    conn.execute("UPDATE curated_doc SET compartment_id = NULL", []).unwrap();
    conn.execute(
        "UPDATE curated_state SET stamp = ?1 ->> 0, schema_version = ?1 ->> 1, last_rev = ?1 ->> 2, last_seq = ?1 ->> 3, doc_count = ?1 ->> 4, dirty = ?1 ->> 5",
        [&said],
    )
    .unwrap();
    drop(conn);
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!(column(&path, &page, "compartment_id"), Some(sealed.to_string()));
    assert!(alias(&path, &page).contains("ringed plover roost"));
    in_step(&path, "rolled back and up");
}

/// A record whose index an earlier build redacted, one that knew no login
/// as people write it down, whether or not it kept `curated_state`: every
/// document is redacted as the rules are now at the first open, what
/// enrichments gave kept, and no open after it looks again.
#[test]
fn a_record_redacted_by_earlier_rules_is_redacted_again_once() {
    const LOGIN: &str = "Proxmox https://192.0.2.10:8006 - user: root@pam - pass: Kestrel77! - set up";
    let other_rules = format!("UPDATE curated_state SET stamp = replace(stamp, 'redacted={}', 'redacted=2-0123456789abcdef');", pill_record::redact::rules());
    for (n, left_by) in ["DROP TABLE curated_state;", other_rules.as_str()].into_iter().enumerate() {
        let folder = Folder::new(&format!("rules-{n}"));
        let path = folder.record();
        let mut w = World::with(SqliteStore::open(&path).unwrap());
        let alpha = w.project("Alpha");
        let page = wiki(&mut w, &alpha, "rack", "Rack", &format!("# Rack\n{LOGIN}"));
        enrich(&w.store, &page, "sandpiper colocation", &[]);
        drop(w);
        let words = || -> String {
            let conn = Connection::open(&path).unwrap();
            conn.query_row("SELECT f.body FROM curated_doc d JOIN curated_fts f ON f.rowid = d.fts WHERE d.doc_id = ?1", [&page], |row| row.get(0)).unwrap()
        };
        let redacted = words();
        assert!(!redacted.contains("Kestrel77") && redacted.contains("root@pam"), "the premise, as a write leaves it: {redacted}");
        let conn = Connection::open(&path).unwrap();
        conn.execute("UPDATE curated_fts SET body = ?2 WHERE rowid = (SELECT fts FROM curated_doc WHERE doc_id = ?1)", params![page, format!("# Rack\n{LOGIN}")]).unwrap();
        let stamp = || conn.query_row("SELECT stamp FROM curated_state", [], |row| row.get::<_, String>(0)).unwrap();
        let now = stamp();
        conn.execute_batch(left_by).unwrap();
        assert!(n == 0 || stamp() != now, "the premise: said by other rules");

        drop(SqliteStore::open(&path).unwrap());
        assert_eq!((words(), stamp()), (redacted, now), "redacted again, and said so");
        assert!(alias(&path, &page).contains("sandpiper colocation"), "its enrichment kept");
        assert!(!checked_by_an_open(&path, &page), "once");
    }
}

/// The record goes on past the revisions a rollback lost, so the next event
/// is not of the revision after the last: never taken as followed. The next
/// open checks once, and those after it need not.
#[test]
fn a_record_gone_on_past_a_rollback_is_checked_once() {
    let (_folder, path, page) = left("gap");
    let mut store = SqliteStore::open(&path).unwrap();
    let at = store.revision();
    store.record_rollback_rev_gap("r1", at, Revision(at.0 + 1_000), START + HOUR).unwrap();
    let actor = Actor::Member { member: store.all::<Member>().unwrap().remove(0).id };
    let alpha = store.all::<Project>().unwrap().remove(0).id;
    let write = |store: &mut SqliteStore, n: u32| {
        let args = json!({ "project": alpha, "slug": format!("tally-{n}"), "title": format!("Tally {n}"), "summary": "A synthetic page", "body": "# Tally" });
        store.apply(&Envelope::new(format!("w-{n}"), actor.clone(), command("wiki.write", args)), START + HOUR).unwrap().revision
    };
    assert_eq!(write(&mut store, 1), Revision(at.0 + 1_001), "the premise: past the lost ones");
    assert_eq!(state(&path).1, at.0 as i64, "not followed");
    drop(store);
    assert!(checked_by_an_open(&path, &page), "checked");
    let mut store = SqliteStore::open(&path).unwrap();
    write(&mut store, 2);
    assert_eq!(state(&path), counted(&path), "and followed again");
    drop(store);
    assert!(!checked_by_an_open(&path, &page), "once");
}

// ------------------------------------------------------ damaged on disk

/// What may read every document there is.
fn everything(store: &SqliteStore) -> CuratedReach {
    let projects: Vec<(ProjectId, Millis)> = store.all::<Project>().unwrap().into_iter().map(|p| (p.id, 0)).collect();
    let boards = projects.iter().map(|(p, since)| (p.clone(), *since, pill_record::ReadGate::open())).collect();
    CuratedReach { workspace: true, member: true, owner: true, projects, boards, thread_role: None, viewer_thread: None, circle: None, walled_contacts: Vec::new() }
}

/// Everything the curated tier finds by `words`, by its document.
fn found(store: &SqliteStore, words: &str) -> Result<Vec<String>, StoreError> {
    Ok(store.curated_search(&everything(store), words, CURATED_KINDS, None, None, 50)?.into_iter().map(|hit| format!("{}:{}", hit.kind, hit.row_id)).collect())
}

/// The documents read by their ids.
fn by_ids(store: &SqliteStore, ids: &[String]) -> Result<Vec<String>, StoreError> {
    Ok(store.curated_get_by_ids(&everything(store), ids, CURATED_KINDS, None, None)?.into_iter().map(|hit| format!("{}:{}", hit.kind, hit.row_id)).collect())
}

/// A page written by the owner to a store opened again.
fn page_written(store: &SqliteStore, slug: &str) -> Envelope {
    let actor = Actor::Member { member: store.all::<Member>().unwrap().remove(0).id };
    let alpha = store.all::<Project>().unwrap().into_iter().find(|p| p.name == "Alpha").unwrap().id;
    Envelope::new(format!("w-{slug}"), actor, command("wiki.write", json!({ "project": alpha, "slug": slug, "title": "Godwit tally", "summary": "A synthetic page", "body": "# Godwit" })))
}

/// A record of a few pages, one between the others, and another with an
/// enrichment; closed. Its path and the documents of the two.
fn several(name: &str) -> (Folder, PathBuf, [String; 2]) {
    several_of(name, 0)
}

/// [`several`], each page with `more` words than it needs.
fn several_of(name: &str, more: usize) -> (Folder, PathBuf, [String; 2]) {
    let more = "tide ".repeat(more);
    let folder = Folder::new(name);
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    wiki(&mut w, &alpha, "dunlin", "Dunlin count", &format!("# Dunlin\nThe count. {more}"));
    let page = wiki(&mut w, &alpha, "plover-roost", "Plover roost", &format!("# Plover\nThe roost count. {more}"));
    let enriched = wiki(&mut w, &alpha, "knot", "Knot count", &format!("# Knot\nThe count. {more}"));
    wiki(&mut w, &alpha, "curlew", "Curlew count", &format!("# Curlew\nThe count. {more}"));
    enrich(&w.store, &enriched, "sandpiper colocation", &[]);
    drop(w);
    let conn = Connection::open(&path).unwrap();
    let between: bool = conn.query_row("SELECT fts > (SELECT min(fts) FROM curated_doc) AND fts < (SELECT max(fts) FROM curated_doc) FROM curated_doc WHERE doc_id = ?1", [&page], |row| row.get(0)).unwrap();
    assert!(between, "the premise: neither the first document nor the last");
    (folder, path, [page, enriched])
}

/// The record opened is whole: its page is found, and another by what its
/// enrichment gave (where that is `kept`: it is in no row, so it goes with
/// the table that held it), a change is taken and found, and nothing is left
/// to put right.
fn whole(path: &Path, [page, enriched]: &[String; 2], kept: bool, what: &str) {
    let mut store = SqliteStore::open(path).unwrap();
    assert_eq!(found(&store, "plover").unwrap(), std::slice::from_ref(page), "{what}: found");
    assert_eq!(found(&store, "sandpiper").unwrap() == std::slice::from_ref(enriched), kept, "{what}: an enrichment kept");
    assert_eq!(state(path), counted(path), "{what}: said to be in step");
    let written = page_written(&store, "godwit");
    store.apply(&written, START + HOUR).unwrap_or_else(|why| panic!("{what}: a change is taken: {why}"));
    assert_eq!(found(&store, "godwit").unwrap().len(), 1, "{what}: and found");
    drop(store);
    assert!(!checked_by_an_open(path, page), "{what}: put right once, not at every open");
    raw(path, "UPDATE curated_state SET dirty = 1");
    drop(SqliteStore::open(path).unwrap());
    in_step_closed(path, what);
}

/// The document of the page at `slug`.
fn page_at(path: &Path, slug: &str) -> String {
    Connection::open(path).unwrap().query_row("SELECT doc_id FROM curated_doc WHERE kind = 'wiki' AND path = ?1", [slug], |row| row.get(0)).unwrap()
}

/// `read` by the store that writes, or by one that only reads, inside a
/// read of its own (which may fail as it ends, too).
fn read_by<T>(path: &Path, writer: &SqliteStore, reader: bool, read: impl Fn(&SqliteStore) -> Result<T, StoreError>) -> Result<T, StoreError> {
    if !reader {
        return read(writer);
    }
    let mut got = None;
    let _ = SqliteStore::open_reader(path).unwrap().snapshot(|store| got = Some(read(store)));
    got.expect("read")
}

const WRITER_AND_READER: [(&str, bool); 2] = [("the writer", false), ("a reader", true)];

/// One document's words lost, between the first and the last.
const ONE_LOST: &str = "DELETE FROM curated_fts_content WHERE id = (SELECT fts FROM curated_doc WHERE path = 'plover-roost');";
/// What a search finds documents by lost, every document's words still
/// there.
const INDEX_LOST: &str = "DELETE FROM curated_fts_data WHERE id > 10;";

/// Damage every open sees, before anything is asked of the index.
#[test]
fn an_index_with_a_table_gone_or_emptied_is_put_right_by_the_next_open() {
    for (n, (what, sql)) in [
        ("its words' table gone", "DROP TABLE curated_fts_content;"),
        ("its index's table emptied", "DELETE FROM curated_fts_data;"),
        ("its index's table gone", "DROP TABLE curated_fts_data;"),
        ("its settings' table gone", "DROP TABLE curated_fts_config;"),
        ("its words' and its settings' tables gone", "DROP TABLE curated_fts_content; DROP TABLE curated_fts_config;"),
        ("the first document's words lost", "DELETE FROM curated_fts_content WHERE id = (SELECT min(fts) FROM curated_doc);"),
        ("the last document's words lost", "DELETE FROM curated_fts_content WHERE id = (SELECT max(fts) FROM curated_doc);"),
    ]
    .into_iter()
    .enumerate()
    {
        let (_folder, path, pages) = several(&format!("seen-{n}"));
        raw(&path, sql);
        whole(&path, &pages, !sql.contains("DROP TABLE curated_fts_content"), what);
    }
}

/// Damage an open passes over: the search that fails on it says so, on the
/// connection that writes or on one that only reads (where the hub
/// searches), inside a read or not, and the next open puts it right.
#[test]
fn an_index_a_search_failed_on_is_put_right_by_the_next_open() {
    for (n, (what, sql)) in [
        ("its index's pages lost", INDEX_LOST),
        ("its lengths' table gone", "DROP TABLE curated_fts_docsize;"),
        ("its terms' table gone", "DROP TABLE curated_fts_idx;"),
    ]
    .into_iter()
    .enumerate()
    {
        for (by, reader) in WRITER_AND_READER {
            let what = format!("{what}, seen by {by}");
            let (_folder, path, pages) = several(&format!("searched-{n}-{reader}"));
            raw(&path, sql);
            let writer = SqliteStore::open(&path).unwrap();
            assert_eq!(state(&path), counted(&path), "{what}: the premise, passed over by an open");
            let searched = read_by(&path, &writer, reader, |store| found(store, "plover"));
            assert!(matches!(searched, Err(StoreError::Sql(_))), "{what}: {searched:?}");
            assert_eq!(state(&path).4, 1, "{what}: said");
            drop(writer);
            whole(&path, &pages, true, &what);
        }
    }
}

/// One document's words lost, among several a search finds: the others are
/// found all the same, that one is never given with no words, and the next
/// open is told, by either connection, and puts it right.
#[test]
fn a_search_finds_the_others_where_one_documents_words_are_gone() {
    for (by, reader) in WRITER_AND_READER {
        let (_folder, path, pages) = several(&format!("others-{reader}"));
        let page = &pages[0];
        let all = {
            let store = SqliteStore::open(&path).unwrap();
            found(&store, "count").unwrap()
        };
        assert!(all.len() == 4 && all.contains(page), "{by}: the premise: {all:?}");
        raw(&path, ONE_LOST);
        let writer = SqliteStore::open(&path).unwrap();
        assert_eq!(state(&path), counted(&path), "{by}: the premise, passed over by an open");
        let others: Vec<String> = all.iter().filter(|doc| *doc != page).cloned().collect();
        assert_eq!(read_by(&path, &writer, reader, |store| found(store, "count")).unwrap(), others, "{by}: the others, in their order");
        assert_eq!(state(&path).4, 1, "{by}: said");
        assert_eq!(read_by(&path, &writer, reader, |store| found(store, "plover")).unwrap(), Vec::<String>::new(), "{by}: itself never, with no words");
        assert_eq!(state(&path).4, 1, "{by}: still said");
        drop(writer);
        assert_eq!(found(&SqliteStore::open(&path).unwrap(), "count").unwrap(), all, "{by}: found again");
        whole(&path, &pages, true, by);
    }
}

/// The connection that writes, inside a read of its caller's: said on one of
/// its own, so the read stays one.
#[test]
fn damage_met_inside_a_read_of_the_writer_is_said_beside_it() {
    let (_folder, path, _) = several("inside");
    raw(&path, ONE_LOST);
    let writer = SqliteStore::open(&path).unwrap();
    let (first, said, second) = writer.snapshot(|store| (found(store, "count").unwrap(), state(&path).4, store.curated_doc_count().unwrap())).unwrap();
    assert_eq!((first.len(), second), (3, 5));
    assert_eq!(said, 1, "said, and kept, before the read is over: the read wrote nothing");
    assert_eq!(state(&path).4, 1, "and after it");
}

/// Documents whose words are gone take no place of one that has them,
/// however many are better matches than it.
#[test]
fn documents_with_no_words_take_no_place_in_what_a_search_gives() {
    let folder = Folder::new("places");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let there = wiki(&mut w, &alpha, "a-first", "Ringing log", "# Ringing\nOne whimbrel among many other birds.");
    for n in 0..20 {
        wiki(&mut w, &alpha, &format!("whimbrel-{n}"), &format!("Whimbrel {n}"), "# Whimbrel\nWhimbrel.");
    }
    wiki(&mut w, &alpha, "z-last", "Tide table", "# Tides\nHigh water.");
    drop(w);
    raw(&path, "DELETE FROM curated_fts_content WHERE id IN (SELECT fts FROM curated_doc WHERE path LIKE 'whimbrel-%');");
    let store = SqliteStore::open(&path).unwrap();
    let hits = store.curated_search(&everything(&store), "whimbrel", CURATED_KINDS, None, None, 1).unwrap();
    assert_eq!(hits.iter().map(|hit| format!("{}:{}", hit.kind, hit.row_id)).collect::<Vec<_>>(), [there]);
    assert_eq!(state(&path).4, 1);
}

/// The same however far on the one with its words is, a page of the search
/// at a time as all at once.
#[test]
fn a_search_reads_on_past_hundreds_of_documents_with_no_words() {
    let folder = Folder::new("places-far");
    let path = folder.record();
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let alpha = w.project("Alpha");
    let there = wiki(&mut w, &alpha, "a-first", "Ringing log", "# Ringing\nOne whimbrel among many other birds.");
    drop(w);
    // Better matches than it, more than a search once read again at most
    // (600), and none with its words; and one after them that has its own,
    // so the open, which reads the first and the last, finds none gone.
    raw(
        &path,
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 700) \
         INSERT INTO curated_fts (rowid, title, heading, body, alias) SELECT 100000 + i, 'Whimbrel', '', 'Whimbrel.', '' FROM n; \
         INSERT INTO curated_fts (rowid, title, heading, body, alias) VALUES (200000, 'Tide table', '', 'High water.', ''); \
         INSERT INTO curated_doc (fts, doc_id, kind, row_id, project_id, audience, path, at, title) \
         SELECT f.rowid, 'wiki:lost-' || f.rowid, 'wiki', 'lost-' || f.rowid, (SELECT project_id FROM curated_doc WHERE path = 'a-first'), 'project', 'lost-' || f.rowid, 1, f.title \
         FROM curated_fts f WHERE f.rowid > 100000; \
         DELETE FROM curated_fts_content WHERE id > 100000 AND id < 200000; \
         UPDATE curated_state SET doc_count = doc_count + 701 WHERE id = 1;",
    );
    let store = SqliteStore::open(&path).unwrap();
    let reach = everything(&store);
    let ids = |hits: &[pill_record::CuratedHit]| hits.iter().map(|hit| format!("{}:{}", hit.kind, hit.row_id)).collect::<Vec<_>>();
    let hits = store.curated_search(&reach, "whimbrel", CURATED_KINDS, None, None, 1).unwrap();
    assert_eq!(ids(&hits), std::slice::from_ref(&there));
    assert_eq!(state(&path).4, 1, "said");
    // Its first page gives none, and says there are more.
    let first = store.curated_search_page(&reach, "whimbrel", CURATED_KINDS, None, None, 0, 1).unwrap();
    assert!(first.found.is_empty() && first.next.is_some(), "{first:?}");
    let last = store.curated_search_page(&reach, "whimbrel", CURATED_KINDS, None, None, 700, 5).unwrap();
    assert_eq!((ids(&last.found), last.next), (vec![there], None));
}

/// Documents read by their ids, one with its words gone: the others are
/// given in the order named, and the next open is told, by either
/// connection, and puts it right. One that is not there is no damage.
#[test]
fn a_document_read_by_its_id_whose_words_are_gone_is_put_right_by_the_next_open() {
    for (by, reader) in WRITER_AND_READER {
        let (_folder, path, pages) = several(&format!("by-id-{reader}"));
        let [page, other] = &pages;
        let third = page_at(&path, "curlew");
        raw(&path, ONE_LOST);
        let writer = SqliteStore::open(&path).unwrap();
        let read = |ids: &[String]| read_by(&path, &writer, reader, |store| by_ids(store, ids)).unwrap();
        assert_eq!(read(std::slice::from_ref(other)), std::slice::from_ref(other), "{by}: another is read");
        assert_eq!(read(&["wiki:wik_nothere".into()]), Vec::<String>::new(), "{by}: one not there is left out");
        assert_eq!(state(&path), counted(&path), "{by}: the premise, passed over by an open and by those");
        assert_eq!(read(&[third.clone(), page.clone(), other.clone()]), [third.clone(), other.clone()], "{by}: the others, as named");
        assert_eq!(state(&path).4, 1, "{by}: said");
        assert_eq!(read(&[other.clone(), page.clone(), third.clone()]), [other.clone(), third.clone()], "{by}: as named");
        drop(writer);
        assert_eq!(by_ids(&SqliteStore::open(&path).unwrap(), &pages).unwrap(), pages, "{by}: read again");
        whole(&path, &pages, true, by);
    }
}

/// An enrichment of a document whose words are gone, or that says one
/// supersedes it: never taken for a document that is not there. It fails,
/// leaves nothing of itself, and the next open is told and puts it right.
#[test]
fn an_enrichment_that_meets_a_document_with_no_words_says_so() {
    for (n, what) in ["read by the writer", "read by a reader", "written", "written of another"].into_iter().enumerate() {
        let (_folder, path, pages) = several(&format!("enriched-{n}"));
        let [page, other] = &pages;
        raw(&path, ONE_LOST);
        let store = SqliteStore::open(&path).unwrap();
        let stamp = store.curated_enrich_source(other, 0).unwrap().unwrap().stamp;
        assert!(store.curated_enrich_source("wiki:wik_nothere", 0).unwrap().is_none(), "{what}: one not there is none");
        assert_eq!(state(&path), counted(&path), "{what}: the premise, passed over by an open and by those");
        let phrase = ["turnstone ledger".to_owned()];
        let failed = match n {
            0 | 1 => read_by(&path, &store, n == 1, |store| store.curated_enrich_source(page, 8)).map(|_| ()),
            2 => store.curated_apply_enrichment(page, "any", &phrase, &[]).map(|_| ()),
            _ => store.curated_apply_enrichment(other, &stamp, &phrase, std::slice::from_ref(page)).map(|_| ()),
        };
        assert!(matches!(failed, Err(StoreError::Sql(_))), "{what}: {failed:?}");
        assert_eq!(state(&path).4, 1, "{what}: said");
        assert!(!alias(&path, other).contains("turnstone"), "{what}: nothing of it left");
        drop(store);
        whole(&path, &pages, true, what);
        // Taken once it is.
        let store = SqliteStore::open(&path).unwrap();
        enrich(&store, page, "turnstone ledger", &[]);
    }
}

/// Damages one page of the closed record's file, which `page_of` gives:
/// all of it zeroed, or half of it overwritten.
fn damage_page(path: &Path, page_of: &str, zeroed: bool) {
    let conn = Connection::open(path).unwrap();
    let page: u64 = conn.query_row(page_of, [], |row| row.get::<_, i64>(0)).unwrap() as u64;
    let size: u64 = conn.query_row("PRAGMA page_size", [], |row| row.get::<_, i64>(0)).unwrap() as u64;
    conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).unwrap();
    drop(conn);
    let mut bytes = std::fs::read(path).unwrap();
    let from = ((page - 1) * size) as usize;
    let (to, with) = if zeroed { (from + size as usize, 0) } else { (from + size as usize / 2, 0xff) };
    bytes[from..to].fill(with);
    std::fs::write(path, bytes).unwrap();
}

/// The first page of a table or an index.
fn root_of(name: &str) -> String {
    format!("SELECT rootpage FROM sqlite_master WHERE name = '{name}'")
}

/// What was set aside of the index and could not be let go.
fn aside(path: &Path) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name GLOB 'curated_aside_*' ORDER BY name").unwrap();
    let names = stmt.query_map([], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    names
}

/// The tables the index is kept in, in the order of their names: those a
/// search finds documents by, and all of them.
const SEARCHED_BY: &[&str] = &["curated_fts_config", "curated_fts_data", "curated_fts_docsize", "curated_fts_idx"];
const ALL_OF_IT: &[&str] = &["curated_doc", "curated_fts_config", "curated_fts_content", "curated_fts_data", "curated_fts_docsize", "curated_fts_idx", "curated_state"];

/// What `tables` are named once set aside together, the `n`th time.
fn set_aside(n: u32, tables: &[&str]) -> Vec<String> {
    tables.iter().map(|table| format!("curated_aside_{n}_{table}")).collect()
}

/// A page of the file damaged under any table the index is kept in, which
/// SQLite can then neither clear nor drop, whether an open sees it or a
/// search fails on it first: the record opens, everything is found and
/// changed again, and what was set aside with the damaged table is left with
/// it, read by nothing: what a search finds documents by where the words are
/// whole, so what an enrichment gave is kept, and else all of it.
#[test]
fn a_damaged_page_of_the_index_is_made_again_beside_it() {
    // More rows than a page holds, so the table has pages under its root.
    const MANY: &str = "INSERT INTO curated_fts_docsize (id, sz) SELECT 1000 + value, x'01010101' FROM (WITH RECURSIVE n(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM n WHERE value < 3000) SELECT value FROM n);";
    let leaf = |table: &str, nth: usize| format!("SELECT pageno FROM dbstat WHERE name = '{table}' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET {nth}");
    // Whose page, its table, words more a page, SQL before, enrichment kept.
    let cases = [
        ("its words' first page", root_of("curated_fts_content"), "curated_fts_content", 0, "", false),
        ("the page over its words'", root_of("curated_fts_content"), "curated_fts_content", 600, "", false),
        ("a page amid its words", leaf("curated_fts_content", 1), "curated_fts_content", 600, "", false),
        ("its index's", root_of("curated_fts_data"), "curated_fts_data", 0, "", true),
        ("its terms'", root_of("curated_fts_idx"), "curated_fts_idx", 0, "", true),
        ("its lengths'", root_of("curated_fts_docsize"), "curated_fts_docsize", 0, "", true),
        ("a part of its lengths'", leaf("curated_fts_docsize", 0), "curated_fts_docsize", 0, MANY, true),
        ("its settings'", root_of("curated_fts_config"), "curated_fts_config", 0, "", true),
        ("its documents'", root_of("curated_doc"), "curated_doc", 0, "", false),
        ("its documents' ids'", root_of("sqlite_autoindex_curated_doc_1"), "curated_doc", 0, "", false),
        ("what says it is in step", root_of("curated_state"), "curated_state", 0, "", false),
    ];
    for (n, (what, page_of, table, more, sql, kept)) in cases.into_iter().enumerate() {
        for zeroed in [true, false] {
            let what = format!("{what}, zeroed: {zeroed}");
            let (_folder, path, pages) = several_of(&format!("page-{n}-{zeroed}"), more);
            raw(&path, sql);
            damage_page(&path, &page_of, zeroed);

            // Seen by this open, or passed over by it and met since.
            let store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{what}: the first open: {why}"));
            let seen = !aside(&path).is_empty();
            if !seen {
                let _ = found(&store, "plover");
            }
            drop(store);
            if !seen {
                raw(&path, "UPDATE curated_state SET dirty = 1");
            }
            whole(&path, &pages, kept, &what);
            let round = if kept { SEARCHED_BY } else { ALL_OF_IT };
            assert!(round.contains(&table), "{what}: the premise");
            assert_eq!(aside(&path), set_aside(1, round), "{what}: left together");
        }
    }
}

/// A search that fails on a damaged page amid the words says so itself, and
/// is an error: what else it would have found is not known.
#[test]
fn a_search_fails_on_a_damaged_page_of_the_words_and_the_next_open_makes_it_again() {
    let (_folder, path, pages) = several_of("amid", 600);
    damage_page(&path, "SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1", true);
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(state(&path), counted(&path), "the premise, passed over by an open");
    assert!(matches!(found(&store, "plover"), Err(StoreError::Sql(_))));
    assert_eq!(state(&path).4, 1, "said");
    drop(store);
    whole(&path, &pages, false, "amid");
}

/// The bytes of the file where `page_of` says, read or put back.
fn page_bytes(path: &Path, page_of: &str) -> (usize, Vec<u8>) {
    let conn = Connection::open(path).unwrap();
    let page: i64 = conn.query_row(page_of, [], |row| row.get(0)).unwrap();
    let size: i64 = conn.query_row("PRAGMA page_size", [], |row| row.get(0)).unwrap();
    drop(conn);
    folded(path);
    let from = ((page - 1) * size) as usize;
    (from, std::fs::read(path).unwrap()[from..from + size as usize].to_vec())
}

/// Nothing at all is given of the index: it is out of use.
fn nothing_given(store: &SqliteStore, docs: &[String], what: &str) {
    let reach = everything(store);
    let alpha = store.all::<Project>().unwrap().into_iter().find(|p| p.name == "Alpha").unwrap().id;
    assert_eq!(found(store, "count plover godwit").unwrap_or_else(|why| panic!("{what}: search: {why}")), Vec::<String>::new(), "{what}: search");
    assert_eq!(by_ids(store, docs).unwrap(), Vec::<String>::new(), "{what}: by ids");
    assert!(store.curated_catalogue(&reach, "count", CURATED_KINDS, 50, 50).unwrap().is_empty(), "{what}: catalogue");
    assert!(store.curated_superseded(&reach, CURATED_KINDS, 50).unwrap().is_empty(), "{what}: superseded");
    assert!(store.curated_superseded_for(&reach, docs, &[(alpha, "dunlin".into())]).unwrap().is_empty(), "{what}: superseded of those");
    assert_eq!(store.curated_enrich_source(&docs[0], 8).unwrap(), None, "{what}: to enrich");
    assert_eq!(store.curated_backfill_ids(CURATED_KINDS, &None, 50).unwrap(), (Vec::new(), None), "{what}: to go over");
    assert_eq!((store.curated_doc_count().unwrap(), store.curated_stats().unwrap().kinds.len()), (0, 0), "{what}: counted");
}

/// The index over the documents damaged, which SQLite can neither drop nor
/// rename: the record opens all the same, every time. Who may be given a
/// document was not checked, so none is, on any connection; every change is
/// taken, those that write a document too; and the first open that can makes
/// the index again from the rows as they are by then. What an enrichment
/// wrote goes with what was not followed meanwhile. None of these opens makes
/// again what a search finds documents by, for documents that do not stay.
#[test]
fn an_index_that_cannot_be_made_again_is_out_of_use_and_holds_nothing_up() {
    for zeroed in [true, false] {
        let folder = Folder::new(&format!("out-{zeroed}"));
        let path = folder.record();
        let mut w = World::with(SqliteStore::open(&path).unwrap());
        let alpha = w.project("Alpha");
        let old = wiki(&mut w, &alpha, "dunlin", "Dunlin count", "# Dunlin\nThe count.");
        w.pass(MINUTE);
        let new = wiki(&mut w, &alpha, "knot", "Knot count", "# Knot\nThe count.");
        let going = wiki(&mut w, &alpha, "plover-roost", "Plover roost", "# Plover\nThe roost count.");
        enrich(&w.store, &new, "sandpiper colocation", std::slice::from_ref(&old));
        let walls = compartment(&mut w, "Clients");
        drop(w);
        let docs = [old.clone(), new.clone(), going.clone()];
        let scope = root_of("curated_doc_scope");
        let (from, sound) = page_bytes(&path, &scope);
        damage_page(&path, &scope, zeroed);
        raw(&path, &format!("{INDEX_LOST} UPDATE curated_state SET dirty = 1"));
        let was = tier(&path);

        for open in ["the first open", "the next", "the one after"] {
            let what = format!("zeroed: {zeroed}: {open}");
            let mut store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{what}: {why}"));
            assert_eq!(state(&path).4, 1, "{what}: still to be put right");
            assert_eq!(aside(&path), Vec::<String>::new(), "{what}: nothing is set aside for nothing");
            nothing_given(&store, &docs, &what);
            nothing_given(&SqliteStore::open_reader(&path).unwrap(), &docs, &format!("{what}, a reader"));
            let slug = format!("godwit-{}", open.replace(' ', "-"));
            store.apply(&page_written(&store, &slug), START + HOUR).unwrap_or_else(|why| panic!("{what}: a page: {why}"));
            store.apply(&thread_made(&store, open), START + HOUR).unwrap_or_else(|why| panic!("{what}: a thread: {why}"));
            store.tick(START + HOUR).unwrap();
            assert!(store.curated_apply_enrichment(&new, "any", &["never kept".into()], &[]).unwrap().stale, "{what}: an enrichment is left out");
            nothing_given(&store, &docs, &format!("{what}, after changes"));
        }
        // Changed while out of use: walled off, and one page put away.
        let mut store = SqliteStore::open(&path).unwrap();
        let owner = Actor::Member { member: store.all::<Member>().unwrap().remove(0).id };
        let gone = store.all::<WikiPage>().unwrap().into_iter().find(|p| p.slug == "plover-roost").unwrap();
        store.apply(&Envelope::new("wall", owner.clone(), Command::ProjectSetCompartment(ProjectSetCompartment { project: alpha.clone(), compartment: Some(walls.clone()) })), START + HOUR).unwrap();
        store.apply(&Envelope::new("away", owner, command("wiki.archive", json!({ "project": alpha, "slug": gone.slug }))), START + HOUR).unwrap();
        nothing_given(&store, &docs, "walled off");
        drop(store);
        assert_eq!(tier(&path), was, "nothing of it was written meanwhile");
        let index: i64 = Connection::open(&path).unwrap().query_row("SELECT count(*) FROM curated_fts_data WHERE id > 10", [], |row| row.get(0)).unwrap();
        assert_eq!(index, 0, "nor made again, open after open");

        folded(&path);
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[from..from + sound.len()].copy_from_slice(&sound);
        std::fs::write(&path, bytes).unwrap();
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(state(&path), counted(&path), "in use again");
        assert_eq!(found(&store, "godwit").unwrap().len(), 3, "the pages written meanwhile");
        assert_eq!(found(&store, "plover").unwrap(), Vec::<String>::new(), "the one put away");
        assert_eq!(found(&store, "sandpiper").unwrap(), Vec::<String>::new(), "no enrichment");
        assert_eq!(column(&path, &old, "superseded_by"), None, "nor an edge one wrote");
        assert_eq!(column(&path, &new, "compartment_id"), Some(walls.to_string()), "behind its wall");
        drop(store);
        in_step(&path, &format!("in use again {zeroed}"));
    }
}

/// What says the index is out of use damaged as well: made again beside
/// itself, so it can say so.
#[test]
fn an_index_is_out_of_use_where_what_says_so_is_damaged_too() {
    let (_folder, path, pages) = several("out-state");
    damage_page(&path, &root_of("curated_doc_scope"), true);
    damage_page(&path, &root_of("curated_state"), true);
    for open in ["the first open", "the next"] {
        let mut store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{open}: {why}"));
        nothing_given(&store, &pages, open);
        store.apply(&page_written(&store, &format!("ruff-{}", open.len())), START + HOUR).unwrap();
        assert_eq!(state(&path).4, 1, "{open}: still to be put right");
        assert_eq!(aside(&path), ["curated_aside_1_curated_state"], "{open}: once");
    }
}

/// Tables are set aside so many times and no more: past that the index is
/// out of use, never the record. So it is whichever of its tables is
/// damaged, those FTS5 reads to say what columns it has among them, and with
/// one of its own tables or its index gone besides: an open that leaves the
/// index be does not look at its shape either.
#[test]
fn a_record_with_no_more_room_for_damaged_tables_opens_with_its_index_out_of_use() {
    let cases = [
        ("its words damaged", "", "curated_fts_content"),
        ("its index damaged", "", "curated_fts_data"),
        ("its terms damaged", "", "curated_fts_idx"),
        ("its lengths damaged", "", "curated_fts_docsize"),
        ("its settings damaged", "", "curated_fts_config"),
        ("its documents damaged", "", "curated_doc"),
        ("its documents gone", "DROP TABLE curated_doc;", "curated_fts_content"),
        ("the index over them gone", "DROP INDEX curated_doc_scope;", "curated_fts_data"),
        ("its words gone", "DROP TABLE curated_fts;", "curated_doc"),
    ];
    for (n, (what, gone, damaged)) in cases.into_iter().enumerate() {
        let (_folder, path, pages) = several(&format!("aside-most-{n}"));
        raw(&path, &(1..=8).map(|n| format!("CREATE TABLE curated_aside_{n}_curated_fts_content (id INTEGER PRIMARY KEY);")).collect::<String>());
        raw(&path, &format!("UPDATE curated_state SET dirty = 1; {gone}"));
        damage_page(&path, &root_of(damaged), true);
        for open in ["the first open", "the next"] {
            let what = format!("{what}: {open}");
            let mut store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{what}: {why}"));
            nothing_given(&store, &pages, &what);
            nothing_given(&SqliteStore::open_reader(&path).unwrap(), &pages, &format!("{what}, a reader"));
            store.apply(&page_written(&store, &format!("ruff-{}", open.len())), START + HOUR).unwrap_or_else(|why| panic!("{what}: a page: {why}"));
            assert_eq!(state(&path).4, 1, "{what}: still to be put right");
            assert_eq!(aside(&path).len(), 8, "{what}");
        }
        raw(&path, "DROP TABLE curated_aside_3_curated_fts_content;");
        let store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{what}: with room: {why}"));
        assert_eq!(found(&store, "godwit").unwrap().len(), 2, "{what}: made again");
        assert_eq!(state(&path), counted(&path), "{what}");
        let there: Vec<&str> = ALL_OF_IT.iter().copied().filter(|table| !gone.contains("TABLE curated_doc;") || *table != "curated_doc").filter(|table| !gone.contains("TABLE curated_fts;") || !table.starts_with("curated_fts")).collect();
        assert_eq!(aside(&path), set_aside(3, &there), "{what}: the other rounds let go");
    }
}

/// The first `last` events of the record, each whole.
fn history(path: &Path, last: i64) -> Vec<String> {
    let conn = Connection::open(path).unwrap();
    let mut stmt = conn.prepare("SELECT json_array(seq, rev, at, actor, cause, kind, row_kind, row_id, detail) FROM events WHERE seq <= ?1 ORDER BY seq").unwrap();
    let rows = stmt.query_map([last], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap_or_else(|why| panic!("the history does not read: {why}"));
    rows
}

/// A record whose index's words have a page older than the rest of the file
/// (a write the disk lost): it names pages the words have since let go of,
/// which hold the record's history by now. The page `also` gives, if any, is
/// lost besides. Closed, its index in doubt; its path, the document of a page, and
/// its last event with all of them up to it.
fn an_old_page_among_the_words(name: &str, also: Option<&str>) -> (Folder, PathBuf, String, i64, Vec<String>) {
    // Rows of the index's words let go of again, and events in their place.
    const MORE: &str = "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 200) \
        INSERT INTO curated_fts_content (id, c0, c1, c2, c3) SELECT 1000 + v, 'Whimbrel', '', printf('%.1200c', 'w'), '' FROM n;";
    const EVENTS: &str = "DELETE FROM curated_fts_content WHERE id > 1000; \
        WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 3000) \
        INSERT INTO events SELECT e.seq + v, e.rev, e.at, e.actor, e.cause, e.kind, e.row_kind, e.row_id, e.detail FROM n, (SELECT * FROM events ORDER BY seq DESC LIMIT 1) e;";
    let leaves = |path: &Path, table: &str| -> Vec<i64> {
        let conn = Connection::open(path).unwrap();
        let mut stmt = conn.prepare("SELECT pageno FROM dbstat WHERE name = ?1 AND pagetype = 'leaf' ORDER BY path").unwrap();
        let pages = stmt.query_map([table], |row| row.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        pages
    };
    let (folder, path, [page, _]) = several_of(name, 600);
    raw(&path, MORE);
    let (from, stale) = page_bytes(&path, &root_of("curated_fts_content"));
    let named = leaves(&path, "curated_fts_content");
    raw(&path, EVENTS);
    let shared = leaves(&path, "events").iter().filter(|page| named.contains(page)).count();
    assert!(shared > 10, "the premise: pages the old one names are the history's: {shared}");
    let last = counted(&path).2;
    let was = history(&path, last);
    assert!(was.len() > 3000, "the premise");

    put_back(&path, also, from, &stale);
    (folder, path, page, last, was)
}

/// The closed record's index in doubt, the page `also` gives lost, if any,
/// and at `from` the `stale` page that was there once.
fn put_back(path: &Path, also: Option<&str>, from: usize, stale: &[u8]) {
    raw(path, "UPDATE curated_state SET dirty = 1");
    match also {
        Some(also) => damage_page(path, also, true),
        None => folded(path),
    }
    let mut bytes = std::fs::read(path).unwrap();
    assert_ne!(&bytes[from..from + stale.len()], stale, "the premise: the page changed since");
    bytes[from..from + stale.len()].copy_from_slice(stale);
    std::fs::write(path, bytes).unwrap();
}

/// [`an_old_page_among_the_words`], but it is the index over the documents
/// that has the old page; what it names is the history's by now (`taken`),
/// or free.
fn an_old_page_over_the_documents(name: &str, also: Option<&str>, taken: bool) -> (Folder, PathBuf, [String; 2], i64, Vec<String>) {
    let ask = |path: &Path, sql: &str| -> i64 { Connection::open(path).unwrap().query_row(sql, [], |row| row.get(0)).unwrap() };
    let (folder, path, pages) = several_of(name, 0);
    // So many that its first page names all the others, and not two that do.
    raw(&path, "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 1500) \
        INSERT INTO curated_doc (fts, doc_id, kind, row_id, audience, at, title) SELECT 100000 + v, 'x' || v, 'wiki', 'x', printf('%.60c', 'a') || v, v, 't' FROM n;");
    let (from, stale) = page_bytes(&path, &root_of("curated_doc_scope"));
    raw(&path, "DELETE FROM curated_doc WHERE fts > 100000;");
    if taken {
        raw(&path, "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 6000) \
            INSERT INTO events SELECT e.seq + v, e.rev, e.at, e.actor, e.cause, e.kind, e.row_kind, e.row_id, e.detail FROM n, (SELECT * FROM events ORDER BY seq DESC LIMIT 1) e;");
    }
    let last = counted(&path).2;
    let was = history(&path, last);
    put_back(&path, also, from, &stale);
    let shared = ask(&path, "SELECT count(*) FROM dbstat WHERE name = 'events' AND pageno IN (SELECT pageno FROM dbstat WHERE name = 'curated_doc_scope')");
    let free = ask(&path, "PRAGMA freelist_count");
    assert!(if taken { shared > 10 } else { shared == 0 && free > 10 }, "the premise: {shared} pages it names are the history's, {free} free");
    (folder, path, pages, last, was)
}

/// Opened twice, its index in doubt each time, with many changes after each:
/// `opened` finds each as it should be, and the history stays whole, what
/// the changes wrote to it as well.
fn history_kept_through_changes(path: &Path, last: i64, was: Vec<String>, opened: impl Fn(&SqliteStore, &str)) {
    let (mut last, mut was) = (last, was);
    for open in ["the first open", "the next"] {
        let mut store = SqliteStore::open(path).unwrap_or_else(|why| panic!("{open}: {why}"));
        opened(&store, open);
        history_kept(path, last, &was, open);
        let changes: Vec<Envelope> = (0..400).map(|n| thread_made(&store, &format!("{open} after {last}: {n}"))).collect();
        for done in store.apply_all(&changes, START + HOUR) {
            done.unwrap_or_else(|why| panic!("{open}: a change is taken: {why:?}"));
        }
        drop(store);
        history_kept(path, last, &was, &format!("{open}, after changes"));
        let before = last;
        last = counted(path).2;
        assert!(last >= before + 400, "{open}: the premise, as many events written");
        was = history(path, last);
        raw(path, "UPDATE curated_state SET dirty = 1");
    }
}

/// The history up to `last` is as it `was`, and SQLite finds nothing wrong.
fn history_kept(path: &Path, last: i64, was: &[String], what: &str) {
    assert!(history(path, last) == was, "{what}: the history is as it was");
    let said: String = Connection::open(path).unwrap().query_row("PRAGMA integrity_check('events')", [], |row| row.get(0)).unwrap();
    assert_eq!(said, "ok", "{what}");
}

/// A damaged table left in the record is never written to: what was written
/// or deleted through one with an old page would be the history's.
#[test]
fn a_damaged_table_that_names_pages_of_the_history_leaves_the_history_alone() {
    // Another of its own pages gone, so SQLite cannot drop it.
    let (_folder, path, page, last, was) = an_old_page_among_the_words("shared", Some("SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1"));
    for open in ["the first open", "the next"] {
        let mut store = SqliteStore::open(&path).unwrap_or_else(|why| panic!("{open}: {why}"));
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "{open}: left");
        assert_eq!(found(&store, "plover").unwrap(), std::slice::from_ref(&page), "{open}: made again beside it");
        store.apply(&page_written(&store, &format!("ruff-{}", open.len())), START + HOUR).unwrap_or_else(|why| panic!("{open}: a change is taken: {why}"));
        drop(store);
        history_kept(&path, last, &was, open);
        // Looked through by the next open as well.
        raw(&path, "UPDATE curated_state SET dirty = 1");
    }
}

/// Nor is it dropped where one set aside with it cannot be, though SQLite
/// would: the pages it names would be free, whole until something is written,
/// and written over by the changes that follow.
#[test]
fn a_table_that_names_pages_of_the_history_is_not_dropped_beside_a_damaged_one() {
    let (_folder, path, page, last, was) = an_old_page_among_the_words("beside", Some(&root_of("curated_doc")));
    history_kept_through_changes(&path, last, was, |store, open| {
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "{open}: left together");
        assert_eq!(found(store, "plover").unwrap(), std::slice::from_ref(&page), "{open}: made again beside them");
    });
}

/// Nor where nothing else is damaged, so SQLite would drop it as any other:
/// whether the open would write to it or make it again for its shape.
#[test]
fn a_table_that_names_pages_of_the_history_is_not_dropped_though_it_reads() {
    for (n, (what, sql)) in [("in doubt", ""), ("of another shape", "DROP INDEX curated_doc_scope;")].into_iter().enumerate() {
        let (_folder, path, page, last, was) = an_old_page_among_the_words(&format!("alone-{n}"), None);
        raw(&path, sql);
        history_kept_through_changes(&path, last, was, |store, open| {
            assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "{what}: {open}: left together");
            assert_eq!(found(store, "plover").unwrap(), std::slice::from_ref(&page), "{what}: {open}: made again beside them");
        });
    }
}

/// The index over the documents with such a page, which has to be dropped
/// for another to take its name: it is not, whatever else is damaged, and
/// whoever has the pages it names by now, or no one. The record opens with
/// the tier out of use.
#[test]
fn an_index_that_names_pages_of_the_history_is_not_dropped() {
    let cases = [("nothing else", None, true), ("the documents", Some("curated_doc"), true), ("the words", Some("curated_fts_content"), true), ("nothing else, and they are free", None, false)];
    for (n, (what, also, taken)) in cases.into_iter().enumerate() {
        let (_folder, path, pages, last, was) = an_old_page_over_the_documents(&format!("over-{n}"), also.map(root_of).as_deref(), taken);
        history_kept_through_changes(&path, last, was, |store, open| {
            nothing_given(store, &pages, &format!("{what}: {open}"));
            assert_eq!(aside(&path), Vec::<String>::new(), "{what}: {open}: nothing is set aside for nothing");
        });
    }
}

/// [`an_old_page_among_the_words`], but nobody has the pages it names by
/// now, so what is made again beside it is given them. The page is of a tree
/// of so many `levels`, with that many `rows` more in it.
fn an_old_page_that_names_free_ones(name: &str, rows: usize, levels: i64) -> (Folder, PathBuf, [String; 2], i64, Vec<String>) {
    let (folder, path, pages) = several_of(name, 600);
    raw(&path, &format!("WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < {rows}) \
        INSERT INTO curated_fts_content (id, c0, c1, c2, c3) SELECT 1000 + v, 'Whimbrel', '', printf('%.1200c', 'w'), '' FROM n;"));
    let deep: i64 = Connection::open(&path).unwrap().query_row("SELECT max(length(path) - length(replace(path, '/', ''))) FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf'", [], |row| row.get(0)).unwrap();
    assert_eq!(deep, levels, "the premise, how many levels the old one has");
    let (from, stale) = page_bytes(&path, &root_of("curated_fts_content"));
    raw(&path, "DELETE FROM curated_fts_content WHERE id > 1000;");
    let last = counted(&path).2;
    let was = history(&path, last);
    put_back(&path, None, from, &stale);
    (folder, path, pages, last, was)
}

/// How many pages the index has that a table set aside names as well.
fn shared_with_aside(path: &Path) -> i64 {
    const SHARED: &str = "SELECT count(DISTINCT pageno) FROM dbstat WHERE (name GLOB 'curated_fts_*' OR name GLOB 'curated_doc*') \
        AND pageno IN (SELECT pageno FROM dbstat WHERE name GLOB 'curated_aside_*')";
    Connection::open(path).unwrap().query_row(SHARED, [], |row| row.get(0)).unwrap()
}

/// A table set aside for an old page goes on naming pages the index made
/// again beside it was given: the index stays in use however often it is in
/// doubt, what is written to it and to the history goes to neither's harm,
/// and the one set aside is neither dropped nor joined by another.
#[test]
fn an_index_with_pages_a_table_set_aside_names_stays_in_use() {
    let (_folder, path, pages, last, was) = an_old_page_that_names_free_ones("inert", 200, 2);
    let first = SqliteStore::open(&path).unwrap();
    assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "the premise");
    drop(first);
    assert!(shared_with_aside(&path) > 5, "the premise: {}", shared_with_aside(&path));
    raw(&path, "UPDATE curated_state SET dirty = 1");
    history_kept_through_changes(&path, last, was, |store, open| {
        assert_eq!(state(&path).4, 0, "{open}: in step");
        assert_eq!(found(store, "plover").unwrap(), [pages[0].clone()], "{open}: found");
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "{open}: left as it was, and alone");
        assert_eq!(store.curated_health().state, CuratedState::InUse, "{open}");
    });

    // Made again whole, so all it had is dropped, and written over since.
    let last = counted(&path).2;
    let was = history(&path, last);
    raw(&path, "DROP INDEX curated_doc_scope;");
    history_kept_through_changes(&path, last, was, |store, open| {
        assert_eq!(found(store, "plover").unwrap(), [pages[0].clone()], "made again: {open}: found");
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "made again: {open}: left as it was, and alone");
    });
}

/// So it does where the old page names others that name pages in turn, and
/// one of those between is free by now: nobody goes on from that one.
#[test]
fn an_index_with_pages_an_old_tree_of_three_levels_names_stays_in_use() {
    let (_folder, path, pages, last, was) = an_old_page_that_names_free_ones("inert-deep", 3000, 3);
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "the premise");
    assert!(shared_with_aside(&path) > 0, "the premise, the index has pages the old one names");
    let conn = Connection::open(&path).unwrap();
    let said: String = conn.query_row("PRAGMA quick_check(2147483647)", [], |row| row.get(0)).unwrap();
    // Named by nothing else, and still not come to for the first time by it.
    let between: Vec<i64> = conn
        .prepare("SELECT pageno FROM dbstat WHERE name = 'curated_aside_1_curated_fts_content' AND pagetype = 'internal' AND path != '/' AND pageno NOT IN (SELECT pageno FROM dbstat WHERE name != 'curated_aside_1_curated_fts_content')")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(between.iter().any(|page| said.lines().any(|line| line.ends_with(&format!("2nd reference to page {page}")))), "the premise, one between is free: {between:?}");
    drop(conn);
    assert_eq!(SqliteStore::open_reader(&path).unwrap().curated_health().state, CuratedState::InUse, "the first open");
    raw(&path, "UPDATE curated_state SET dirty = 1");
    history_kept_through_changes(&path, last, was, |store, open| {
        assert_eq!(store.curated_health().state, CuratedState::InUse, "{open}");
        assert_eq!(state(&path).4, 0, "{open}: in step");
        assert_eq!(found(store, "plover").unwrap(), [pages[0].clone()], "{open}: found");
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "{open}: left as it was, and alone");
    });
}

/// What is known of the index is told whatever its state, and to a reader:
/// in use, with what damage left behind, out of use, and not known where
/// what says so does not read.
#[test]
fn how_the_index_is_is_told_whatever_is_damaged() {
    let (_folder, path, _) = several("health");
    let told = |path: &Path| {
        let health = SqliteStore::open_reader(path).unwrap().curated_health();
        (health.state, health.in_doubt, health.set_aside_tables, health.set_aside_rounds)
    };
    assert_eq!(told(&path), (CuratedState::InUse, Some(false), Some(0), Some(0)));
    damage_page(&path, &root_of("curated_fts_content"), true);
    raw(&path, "UPDATE curated_state SET dirty = 1");
    assert_eq!(told(&path), (CuratedState::InUse, Some(true), Some(0), Some(0)));
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!(told(&path), (CuratedState::InUse, Some(false), Some(ALL_OF_IT.len()), Some(1)));

    damage_page(&path, &root_of("curated_doc_scope"), true);
    raw(&path, "UPDATE curated_state SET dirty = 1");
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.curated_health().state, CuratedState::OutOfUse);
    assert_eq!(serde_json::to_value(store.curated_health()).unwrap()["state"], "out_of_use");
    drop(store);
    assert_eq!(told(&path), (CuratedState::OutOfUse, Some(true), Some(ALL_OF_IT.len()), Some(1)));

    damage_page(&path, &root_of("curated_state"), true);
    assert_eq!(told(&path), (CuratedState::Unknown, None, Some(ALL_OF_IT.len()), Some(1)));
}

/// Copies the record as a hub that moves does.
fn copied(path: &Path, to: &Path) -> Result<(), String> {
    let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let premise = to.with_extension("premise");
    conn.execute("VACUUM INTO ?1", [premise.to_str().unwrap()]).expect_err("the premise, SQLite does not copy it");
    let _ = std::fs::remove_file(premise);
    pill_record::copy_database(&conn, to)
}

/// [`copied`], which has to be refused, and to write nothing to the record,
/// closed and its log folded back.
fn refused_unwritten(path: &Path, to: &Path, what: &str) -> String {
    let log = || std::fs::metadata(format!("{}-wal", path.display())).map_or(0, |log| log.len());
    assert_eq!(log(), 0, "{what}: the premise");
    let was = std::fs::read(path).unwrap();
    let why = copied(path, to).expect_err(what);
    assert!(std::fs::read(path).unwrap() == was && log() == 0, "{what}: nothing is written to the record: {why}");
    assert!(!to.exists(), "{what}: nothing is left");
    assert_eq!(why.lines().count(), 1, "{what}: the first problem alone: {why}");
    why
}

/// A record SQLite cannot copy for a damaged table of the index, set aside
/// or out of use, is copied as it is, what is in its log as well, into one
/// file that opens as the record does; and one with damage anywhere else
/// is not, whatever else is damaged.
#[test]
fn a_record_is_copied_past_damage_to_its_index_alone() {
    let leaf = |table: &str| format!("SELECT pageno FROM dbstat WHERE name = '{table}' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1");
    for (n, (what, page_of, in_use)) in [("set aside", leaf("curated_fts_content"), true), ("out of use", root_of("curated_doc_scope"), false)].into_iter().enumerate() {
        let (folder, path, pages) = several_of(&format!("copied-{n}"), 600);
        damage_page(&path, &page_of, true);
        raw(&path, "UPDATE curated_state SET dirty = 1");
        let mut store = SqliteStore::open(&path).unwrap();
        assert_eq!(aside(&path).is_empty(), !in_use, "{what}: the premise");
        // In the log alone, with the store open.
        store.apply(&page_written(&store, "ruff"), START + HOUR).unwrap();
        assert!(std::fs::metadata(format!("{}-wal", path.display())).unwrap().len() > 0, "{what}: the premise");
        let last = counted(&path).2;
        let to = folder.0.join("copy.db");
        copied(&path, &to).unwrap_or_else(|why| panic!("{what}: {why}"));
        let beside: Vec<_> = std::fs::read_dir(&folder.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|f| f.starts_with("copy.db")).collect();
        assert_eq!(beside, ["copy.db"], "{what}: one file");
        assert_eq!(std::fs::read(&to).unwrap()[18..20], [1, 1], "{what}: with no log");
        history_kept(&to, last, &history(&path, last), what);
        assert_eq!((aside(&to), state(&to)), (aside(&path), state(&path)), "{what}: as it is here");

        let mut there = SqliteStore::open(&to).unwrap();
        assert_eq!(there.all::<WikiPage>().unwrap(), store.all::<WikiPage>().unwrap(), "{what}");
        assert_eq!(there.curated_health().state, if in_use { CuratedState::InUse } else { CuratedState::OutOfUse }, "{what}");
        assert_eq!(found(&there, "plover").unwrap(), if in_use { vec![pages[0].clone()] } else { vec![] }, "{what}");
        there.apply(&page_written(&there, "dotterel"), START + HOUR).unwrap();
        drop((there, store));

        // The history, a row's table and an index of its own damaged too.
        folded(&path);
        let sound = std::fs::read(&path).unwrap();
        for lost in ["events", "r_wiki_page", "r_thread"] {
            std::fs::remove_file(&to).unwrap_or_default();
            std::fs::write(&path, &sound).unwrap();
            damage_page(&path, &format!("SELECT pageno FROM dbstat WHERE name = '{lost}' AND pagetype = 'leaf' ORDER BY path LIMIT 1"), true);
            let why = copied(&path, &to).expect_err(lost);
            assert!(why.contains(lost) && why.contains("put back a copy"), "{what}: {why}");
        }
    }
}

/// `page` of the closed record's file, one of a tree, put on its list of free
/// ones as well.
fn listed_free(path: &Path, page: i64) {
    raw(path, "CREATE TABLE test_gone (v); INSERT INTO test_gone VALUES (zeroblob(20000)); DROP TABLE test_gone;");
    folded(path);
    let mut bytes = std::fs::read(path).unwrap();
    let number = |bytes: &[u8], at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    let size = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    // The first page of the list names the others: how many, then each.
    let list = (number(&bytes, 32) as usize - 1) * size;
    let (many, all) = (number(&bytes, list + 4), number(&bytes, 36));
    assert!((many as usize) < size / 4 - 2, "the premise, there is room on it");
    let end = list + 8 + many as usize * 4;
    for (at, number) in [(end, page as u32), (list + 4, many + 1), (36, all + 1)] {
        bytes[at..at + 4].copy_from_slice(&number.to_be_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// The room on a page of the closed record's file, which `page_of` gives, no
/// longer adds up, though all on it reads.
fn miscounted(path: &Path, page_of: &str) {
    let (from, was) = page_bytes(path, page_of);
    let mut bytes = std::fs::read(path).unwrap();
    bytes[from + 7] = was[7] + 1;
    std::fs::write(path, bytes).unwrap();
}

/// A leaf of SQLite's own list of the record's tables.
const LISTED_ON: &str = "SELECT pageno FROM dbstat WHERE name = 'sqlite_schema' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1";

/// A record in which SQLite's own list of its tables is damaged is not
/// copied, whatever is set aside, though all of them read by it: the first
/// change on the copy would write over a page of it that is free as well.
#[test]
fn a_record_whose_list_of_tables_is_damaged_is_not_copied() {
    let lost = "SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1";
    // One set aside for a page that does not read alone, and one that names
    // pages of the history besides.
    for shares in [false, true] {
        let (folder, path) = if shares {
            let (folder, path, ..) = an_old_page_among_the_words("listed-shared", Some(lost));
            (folder, path)
        } else {
            let (folder, path, _) = several_of("listed", 600);
            damage_page(&path, lost, true);
            raw(&path, "UPDATE curated_state SET dirty = 1");
            (folder, path)
        };
        drop(SqliteStore::open(&path).unwrap());
        assert_eq!(aside(&path), set_aside(1, ALL_OF_IT), "the premise");
        folded(&path);
        let to = folder.0.join("copy.db");
        copied(&path, &to).unwrap_or_else(|why| panic!("shares: {shares}: the premise: {why}"));
        std::fs::remove_file(&to).unwrap();
        let sound = std::fs::read(&path).unwrap();

        let page: i64 = Connection::open(&path).unwrap().query_row(LISTED_ON, [], |row| row.get(0)).unwrap();
        listed_free(&path, page);
        let why = copied(&path, &to).expect_err("one of its pages is free");
        assert!(why.contains(&format!("2nd reference to page {page}")) && why.contains("put back a copy"), "shares: {shares}: {why}");

        std::fs::write(&path, sound).unwrap();
        miscounted(&path, LISTED_ON);
        let why = copied(&path, &to).expect_err("one of its pages does not add up");
        assert!(why.contains("sqlite_schema") && why.contains("Fragmentation of") && why.contains("put back a copy"), "shares: {shares}: {why}");
        assert_eq!(why.lines().count(), 1, "shares: {shares}: the first problem alone: {why}");
        assert!(!to.exists(), "shares: {shares}: nothing is left");
    }
}

/// A record whose index is out of use for naming pages of the history is
/// copied, all of its history with it, and opens there as it does here. Not
/// where anything that is still written to is damaged besides; and an older
/// copy is never asked for where the index alone is.
#[test]
fn a_record_whose_index_out_of_use_names_the_historys_pages_is_copied() {
    let (folder, path, pages, last, was) = an_old_page_over_the_documents("copied-out", None, true);
    let to = folder.0.join("copy.db");
    // Before any open has seen it: it is in use, so a copy would write to it.
    raw(&path, "UPDATE curated_state SET dirty = 0");
    folded(&path);
    let why = copied(&path, &to).expect_err("in use");
    // Of two that name a page, it tells of either.
    let said = why.contains("curated_doc_scope") || why.contains(" is named twice, once by ");
    assert!(said && why.contains("all else is whole") && !why.contains("put back"), "{why}");
    assert_eq!(state(&path).4, 1, "the next open is told to look");

    let mut store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.curated_health().state, CuratedState::OutOfUse, "the premise");
    store.apply(&page_written(&store, "ruff"), START + HOUR).unwrap();
    copied(&path, &to).unwrap();
    let there = SqliteStore::open(&to).unwrap();
    assert_eq!(there.curated_health(), store.curated_health(), "as it is here");
    assert_eq!(there.all::<WikiPage>().unwrap(), store.all::<WikiPage>().unwrap());
    drop((there, store));
    let now = counted(&path).2;
    assert!(now > last, "the premise");
    history_kept(&to, now, &history(&path, now), "copied");
    history_kept(&to, last, &was, "copied");
    raw(&to, "UPDATE curated_state SET dirty = 1");
    history_kept_through_changes(&to, last, was, |store, open| {
        nothing_given(store, &pages, open);
        assert_eq!(store.curated_health().state, CuratedState::OutOfUse, "{open}");
    });

    folded(&path);
    let sound = std::fs::read(&path).unwrap();
    let leaf = |table: &str| format!("SELECT pageno FROM dbstat WHERE name = '{table}' AND pagetype = 'leaf' ORDER BY path LIMIT 1");
    let cases: [(&str, String, bool); 6] = [
        ("events", leaf("events"), true),
        ("r_wiki_page", leaf("r_wiki_page"), true),
        ("events", leaf("events"), false),
        ("sqlite_schema", LISTED_ON.to_owned(), false),
        // What says so, which is written to.
        ("curated_state", root_of("curated_state"), false),
        ("curated_state", root_of("curated_state"), true),
    ];
    for (named, page_of, zeroed) in cases {
        std::fs::write(&path, &sound).unwrap();
        if zeroed {
            damage_page(&path, &page_of, true);
        } else {
            miscounted(&path, &page_of);
        }
        let _ = std::fs::remove_file(&to);
        let why = refused_unwritten(&path, &to, &format!("{named}, zeroed: {zeroed}"));
        let state = named == "curated_state";
        assert!(why.contains(named) && why.contains(if state { "the history is whole" } else { "put back a copy" }), "{named}, zeroed: {zeroed}: {why}");
        assert_eq!(why.contains("start the hub"), state && zeroed, "{named}, zeroed: {zeroed}: {why}");
    }
}

/// A closed record whose index is in use, beside one set aside for damage
/// that SQLite cannot copy, which names pages of the history too where it
/// `shares`; its last event, with all of them up to it.
fn in_use_beside_damage(name: &str, shares: bool) -> (Folder, PathBuf, i64, Vec<String>) {
    let lost = "SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1";
    let (folder, path) = if shares {
        let (folder, path, ..) = an_old_page_among_the_words(name, Some(lost));
        (folder, path)
    } else {
        let (folder, path, _) = several_of(name, 600);
        damage_page(&path, lost, true);
        raw(&path, "UPDATE curated_state SET dirty = 1");
        (folder, path)
    };
    drop(SqliteStore::open(&path).unwrap());
    assert_eq!((aside(&path), state(&path)), (set_aside(1, ALL_OF_IT), counted(&path)), "the premise");
    folded(&path);
    let last = counted(&path).2;
    let was = history(&path, last);
    (folder, path, last, was)
}

/// A record whose index is in use is not copied where a page of it is free
/// as well, though each of its tables reads: the first changes on the copy
/// would have it the history's too. What to do is as told: the next open
/// makes the index again, and the record is copied. Where that open could not
/// be told to, it is not said that it would.
#[test]
fn a_record_whose_index_in_use_has_a_free_page_is_not_copied() {
    for shares in [false, true] {
        let (folder, path, last, was) = in_use_beside_damage(&format!("in-use-free-{shares}"), shares);
        let to = folder.0.join("copy.db");
        // So many that its first page is not its only one.
        raw(&path, "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 300) \
            INSERT INTO curated_doc (fts, doc_id, kind, row_id, audience, at, title) SELECT 100000 + v, 'x' || v, 'wiki', 'x', printf('%.60c', 'a') || v, v, 't' FROM n;");
        folded(&path);
        copied(&path, &to).unwrap_or_else(|why| panic!("shares: {shares}: the premise: {why}"));
        std::fs::remove_file(&to).unwrap();
        let page: i64 = Connection::open(&path).unwrap().query_row("SELECT pageno FROM dbstat WHERE name = 'curated_doc' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1", [], |row| row.get(0)).unwrap();
        listed_free(&path, page);

        let writing = Connection::open(&path).unwrap();
        writing.execute_batch("BEGIN IMMEDIATE").unwrap();
        let why = copied(&path, &to).expect_err("one of its pages is free");
        assert!(why.contains("could not be noted") && !why.contains("start the hub on this record again") && !why.contains("put back"), "shares: {shares}: {why}");
        writing.execute_batch("ROLLBACK").unwrap();
        drop(writing);
        assert_eq!(state(&path).4, 0, "shares: {shares}: the premise, it was not");

        // Told, and then known already.
        for _ in 0..2 {
            let why = copied(&path, &to).expect_err("one of its pages is free");
            assert!(why.contains(&format!("page {page}")) && why.contains("start the hub on this record again") && !why.contains("put back"), "shares: {shares}: {why}");
            assert_eq!(state(&path).4, 1, "shares: {shares}: the next open is told to look");
            assert!(!to.exists(), "shares: {shares}: nothing is left");
        }
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!((store.curated_health().state, state(&path).4), (CuratedState::InUse, 0), "shares: {shares}: made again");
        drop(store);
        copied(&path, &to).unwrap_or_else(|why| panic!("shares: {shares}: made again: {why}"));
        history_kept(&to, last, &was, &format!("shares: {shares}: copied"));
    }
}

/// Nor is it where what says how the index is is damaged, whatever it says.
/// It is not written to then. It is told as the one damaged, the history being
/// whole, and an older copy as the last resort; that the next open may help
/// only where it does not read, and there it does.
#[test]
fn a_record_whose_index_says_how_it_is_from_a_damaged_page_is_not_copied() {
    type Harm = fn(&Path);
    let harms: [(&str, Harm); 3] = [
        ("free", |path| listed_free(path, Connection::open(path).unwrap().query_row(&root_of("curated_state"), [], |row| row.get(0)).unwrap())),
        ("does not add up", |path| miscounted(path, &root_of("curated_state"))),
        ("does not read", |path| damage_page(path, &root_of("curated_state"), true)),
    ];
    for shares in [false, true] {
        let (folder, path, last, was) = in_use_beside_damage(&format!("in-use-state-{shares}"), shares);
        let to = folder.0.join("copy.db");
        let sound = std::fs::read(&path).unwrap();
        for (what, harm) in harms {
            let what = format!("shares: {shares}: {what}");
            std::fs::write(&path, &sound).unwrap();
            harm(&path);
            let why = refused_unwritten(&path, &to, &what);
            assert!(why.contains("since curated_state, ") && why.contains("the only damaged table outside that index, and the history is whole") && why.contains("Only as a last resort put back an older copy"), "{what}: {why}");
            assert_eq!(why.contains("start the hub on this record again"), what.ends_with("does not read"), "{what}: {why}");
            history_kept(&path, last, &was, &what);
        }
        // The last of them, as it is told to.
        let store = SqliteStore::open(&path).unwrap();
        assert_eq!(store.curated_health().state, CuratedState::InUse, "shares: {shares}: made again");
        drop(store);
        copied(&path, &to).unwrap_or_else(|why| panic!("shares: {shares}: made again: {why}"));
        history_kept(&to, last, &was, &format!("shares: {shares}: copied"));
        // The index damaged as well: it is not said to be whole.
        std::fs::remove_file(&to).unwrap();
        std::fs::write(&path, &sound).unwrap();
        damage_page(&path, &root_of("curated_doc_scope"), true);
        damage_page(&path, &root_of("curated_state"), true);
        let why = refused_unwritten(&path, &to, "both");
        assert!(why.contains("since curated_state, ") && why.contains("outside that index"), "shares: {shares}: {why}");
    }
}

/// Where what says how the index is has, for its own, a page of an index of
/// the history (as an old page of SQLite's list of tables would have it), it
/// reads as one that is in use: a copy is refused, and the history left alone.
#[test]
fn a_copy_refused_writes_nothing_through_a_page_of_the_history() {
    let (folder, path, last, was) = in_use_beside_damage("state-shared", true);
    let page: i64 = Connection::open(&path).unwrap().query_row("SELECT pageno FROM dbstat WHERE name = 'events_rev' AND pagetype = 'leaf' ORDER BY path LIMIT 1", [], |row| row.get(0)).unwrap();
    // The list has a table's first page between its names and its words, here
    // and where an older one of it was written.
    const NAMES: &[u8] = b"tablecurated_statecurated_state";
    let mut bytes = std::fs::read(&path).unwrap();
    for at in (NAMES.len()..bytes.len()).filter(|at| bytes[..*at].ends_with(NAMES)).collect::<Vec<_>>() {
        let wide = (1..=4).find(|wide| bytes[at + wide..].starts_with(b"CREATE TABLE")).unwrap();
        assert!(page < 1 << (8 * wide - 1), "the premise, {page} fits in {wide}");
        bytes[at..at + wide].copy_from_slice(&(page as u32).to_be_bytes()[4 - wide..]);
    }
    std::fs::write(&path, bytes).unwrap();
    let ask = |sql: &str| -> i64 { Connection::open(&path).unwrap().query_row(sql, [], |row| row.get(0)).unwrap() };
    assert_eq!((ask(&root_of("curated_state")), ask("SELECT dirty FROM curated_state WHERE id = 1")), (page, 0), "the premise");
    history_kept(&path, last, &was, "the premise");

    let why = refused_unwritten(&path, &folder.0.join("copy.db"), "shared");
    // Which of the two has it first is SQLite's to say; an open would write
    // through it, so never to start the hub.
    assert!(why.contains(&format!("page {page} is")) && (why.contains("put back a copy") || why.contains("since curated_state, ")) && !why.contains("start the hub"), "{why}");
    history_kept(&path, last, &was, "refused");
}

/// A copy is one file, whatever log another left beside it. Nothing that is there
/// is written over or taken away, whatever it is and however the record is: a
/// damaged database there, SQLite calls damaged as it does the record.
#[test]
fn a_copy_leaves_one_file_and_what_is_there_alone() {
    let (folder, sound, _) = several_of("copied-files", 600);
    let damaged = folder.0.join("damaged.db");
    folded(&sound);
    std::fs::copy(&sound, &damaged).unwrap();
    damage_page(&damaged, "SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1", true);
    raw(&damaged, "UPDATE curated_state SET dirty = 1");
    drop(SqliteStore::open(&damaged).unwrap());
    let mut database = std::fs::read(&sound).unwrap();
    database[100..4096].fill(0);
    let to = folder.0.join("copy.db");
    let left = || -> Vec<String> { std::fs::read_dir(&folder.0).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).filter(|f| f.starts_with("copy.db")).collect() };
    for path in [&sound, &damaged] {
        let what = path.display();
        let conn = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        for there in [b"".as_slice(), b"of another", &database] {
            std::fs::write(&to, there).unwrap();
            if there.len() > 100 {
                let said = conn.execute("VACUUM INTO ?1", [to.to_str().unwrap()]).unwrap_err();
                assert_eq!(said.sqlite_error_code(), Some(rusqlite::ErrorCode::DatabaseCorrupt), "{what}: the premise");
            }
            let why = pill_record::copy_database(&conn, &to).unwrap_err();
            assert!(why.contains("copy.db is there already"), "{what}: {why}");
            assert!(left() == ["copy.db"] && std::fs::read(&to).unwrap() == there, "{what}: left as it was");
        }
        std::fs::remove_file(&to).unwrap();
        for with in ["-wal", "-journal"] {
            std::fs::write(folder.0.join(format!("copy.db{with}")), "of another").unwrap();
        }
        pill_record::copy_database(&conn, &to).unwrap_or_else(|why| panic!("{what}: {why}"));
        assert_eq!(left(), ["copy.db"], "{what}");
        drop((conn, SqliteStore::open(&to).unwrap()));
        std::fs::remove_file(&to).unwrap();
    }
}

/// A record in which a table set aside names pages of the history by now is
/// copied whole, whether SQLite can read it as a table or not.
#[test]
fn a_record_is_copied_past_a_table_that_names_pages_of_the_history() {
    let (folder, path, page, last, was) = an_old_page_among_the_words("copied-shared", Some("SELECT pageno FROM dbstat WHERE name = 'curated_fts_content' AND pagetype = 'leaf' ORDER BY path LIMIT 1 OFFSET 1"));
    drop(SqliteStore::open(&path).unwrap());
    let to = folder.0.join("copy.db");
    copied(&path, &to).unwrap();
    history_kept(&to, last, &was, "copied");
    raw(&to, "UPDATE curated_state SET dirty = 1");
    history_kept_through_changes(&to, last, was, |store, open| {
        assert_eq!(found(store, "plover").unwrap(), std::slice::from_ref(&page), "{open}");
        assert_eq!(aside(&to), set_aside(1, ALL_OF_IT), "{open}");
    });
}

/// Damage done while the record is open: the change refused for it leaves
/// nothing of itself, and says so, sent alone or among others.
#[test]
fn an_index_a_change_failed_on_is_put_right_by_the_next_open() {
    for (n, (what, sql)) in [("its words' table gone", "DROP TABLE curated_fts_content;"), ("its index's table emptied", "DELETE FROM curated_fts_data;")].into_iter().enumerate() {
        for alone in [true, false] {
            let what = format!("{what}, alone: {alone}");
            let (_folder, path, pages) = several(&format!("changed-{n}-{alone}"));
            let mut store = SqliteStore::open(&path).unwrap();
            let left = state(&path);
            raw(&path, sql);
            let written = page_written(&store, "ruff");
            let refused = if alone { store.apply(&written, START + HOUR) } else { store.apply_all(&[written], START + HOUR).remove(0) };
            assert!(matches!(refused, Err(Rejected::Failed { .. })), "{what}: {refused:?}");
            assert_eq!(state(&path), (left.0, left.1, left.2, left.3, 1), "{what}: nothing of it left, and said");
            assert!(store.all::<WikiPage>().unwrap().iter().all(|p| p.slug != "ruff"), "{what}");
            drop(store);
            whole(&path, &pages, !sql.contains("DROP TABLE curated_fts_content"), &what);
        }
    }
}

/// A thread made by the owner of a store opened again.
fn thread_made(store: &SqliteStore, title: &str) -> Envelope {
    let member = Actor::Member { member: store.all::<Member>().unwrap().remove(0).id };
    Envelope::new(format!("t-{title}"), member, Command::ThreadCreate(new_thread(None, title)))
}

/// Several changes at once, one of them refused for the damage: said once
/// they are over, whether the others are kept or the commit fails on
/// something else, which undoes all that was written with them.
#[test]
fn damage_one_of_several_changes_failed_on_is_said_however_they_end() {
    // Refuses the commit, not the change: a row it holds back until then.
    const REFUSE: &str = "CREATE TABLE test_held (id INTEGER PRIMARY KEY); \
        CREATE TABLE test_holds (id INTEGER REFERENCES test_held (id) DEFERRABLE INITIALLY DEFERRED); \
        CREATE TRIGGER test_refuse AFTER INSERT ON events BEGIN INSERT INTO test_holds VALUES (1); END;";
    for kept in [true, false] {
        let what = format!("the others kept: {kept}");
        let (_folder, path, pages) = several(&format!("among-{kept}"));
        let mut store = SqliteStore::open(&path).unwrap();
        let left = state(&path);
        raw(&path, "DELETE FROM curated_fts_data;");
        if !kept {
            raw(&path, REFUSE);
        }
        let batch = [thread_made(&store, "before"), page_written(&store, "ruff"), thread_made(&store, "after")];
        let done = store.apply_all(&batch, START + HOUR);
        assert_eq!(done.iter().map(Result::is_ok).collect::<Vec<_>>(), [kept, false, kept], "{what}: {done:?}");
        if !kept {
            assert!(format!("{done:?}").contains("FOREIGN KEY"), "{what}: the premise, the commit failed on something else: {done:?}");
        }
        let threads = store.all::<Thread>().unwrap().iter().filter(|t| ["before", "after"].contains(&t.title.as_str())).count();
        assert_eq!(threads, if kept { 2 } else { 0 }, "{what}");
        assert!(store.all::<WikiPage>().unwrap().iter().all(|p| p.slug != "ruff"), "{what}");
        let now = state(&path);
        assert_eq!((now.3, now.4), (left.3, 1), "{what}: said");
        if !kept {
            assert_eq!((now.1, now.2), (left.1, left.2), "{what}: nothing of them left");
            raw(&path, "DROP TRIGGER test_refuse; DROP TABLE test_holds; DROP TABLE test_held;");
        }
        drop(store);
        whole(&path, &pages, true, &what);
    }
}

/// The same of a damaged page of the file, which the commit then fails on
/// too: none of the changes is kept, and it is said once they are undone.
#[test]
fn a_damaged_page_one_of_several_changes_failed_on_is_said() {
    for table in ["curated_fts_docsize", "curated_fts_idx"] {
        for zeroed in [true, false] {
            let what = format!("{table}, zeroed: {zeroed}");
            let (_folder, path, _) = several(&format!("among-page-{table}-{zeroed}"));
            damage_page(&path, &format!("SELECT rootpage FROM sqlite_master WHERE name = '{table}'"), zeroed);
            let mut store = SqliteStore::open(&path).unwrap();
            let left = state(&path);
            assert_eq!(left.4, 0, "{what}: the premise, passed over by an open");
            let batch = [thread_made(&store, "before"), page_written(&store, "ruff"), thread_made(&store, "after")];
            let done = store.apply_all(&batch, START + HOUR);
            assert!(done.len() == 3 && done.iter().all(|one| matches!(one, Err(Rejected::Failed { .. }))), "{what}: {done:?}");
            assert!(store.all::<Thread>().unwrap().iter().all(|t| !["before", "after"].contains(&t.title.as_str())), "{what}");
            assert!(store.all::<WikiPage>().unwrap().iter().all(|p| p.slug != "ruff"), "{what}");
            assert_eq!(state(&path), (left.0, left.1, left.2, left.3, 1), "{what}: nothing of them left, and said");
        }
    }
}

/// Run by the test below in a process of its own, so what it sets is seen
/// by no other test.
#[test]
#[ignore = "run by the_member_may_ask_for_a_check_on_every_open"]
fn opens_the_record_it_is_given() {
    if let Some(path) = std::env::var_os("PILL_TEST_RECORD") {
        drop(SqliteStore::open(PathBuf::from(path)).unwrap());
    }
}

#[test]
fn the_member_may_ask_for_a_check_on_every_open() {
    let (_folder, path, page) = left("asked");
    for (set, checked) in [(None, false), (Some("0"), false), (Some(""), false), (Some("1"), true)] {
        raw(&path, &format!("UPDATE curated_doc SET title = '{PLANTED}' WHERE doc_id = '{page}'"));
        let mut run = std::process::Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", "curated_in_step::opens_the_record_it_is_given", "--ignored"]).env("PILL_TEST_RECORD", &path).env_remove("PILL_CURATED_RECONCILE");
        if let Some(set) = set {
            run.env("PILL_CURATED_RECONCILE", set);
        }
        let ran = run.output().unwrap();
        assert!(ran.status.success() && String::from_utf8_lossy(&ran.stdout).contains("1 passed"), "{ran:?}");
        assert_eq!(column(&path, &page, "title").as_deref() != Some(PLANTED), checked, "{set:?}");
    }
}
