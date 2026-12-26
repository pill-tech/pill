//! The composer's prompt snippets (C12) and the drafts members have not
//! sent (C13).
//!
//! - Snippets: kept, changed and removed; their fields, slugs and room; who
//!   may touch which (the member, a project's thread, Home's, a sealed
//!   one, a contact's, a routine's, a view, an outside caller, a thread
//!   that only reads); an archived project's are read alone; and purged
//!   with a retention-bound integration's data.
//! - Drafts: the member's alone; kept whole, let go when emptied, cleared
//!   or moved; an older screen's write never put over a newer one's, nor
//!   bringing back one let go since; let go by the member's own message
//!   only where their composer says so, and with their thread; never told
//!   in an event nor left in a removed row, and their events let go in
//!   time; and holding their thread from auto-settle, Settle idle threads
//!   and being taken back as empty.
//!
//! Every name here is synthetic. Run with
//! `cargo test -p pill-record --test composer_sync`.

mod common;

use std::path::PathBuf;

use common::*;
use pill_proto::attach::{Anchor, DiffSide, Note, SendAttached};
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore as _, SqliteStore};

// --------------------------------------------------------------- snippets

fn snippet(project: Option<&ProjectId>, title: &str, slug: &str) -> SnippetSave {
    SnippetSave { project: project.cloned(), title: title.into(), slug: Some(slug.into()), body: format!("{title}: {{{{cursor}}}}"), ..Default::default() }
}

fn save(a: SnippetSave) -> Command {
    Command::SnippetSave(a)
}

fn remove(id: &SnippetId) -> Command {
    Command::SnippetRemove(SnippetRemove { id: id.clone() })
}

fn kept(w: &World, id: &SnippetId) -> Option<SnippetRow> {
    w.store.find::<SnippetRow>(id.as_str()).unwrap()
}

/// `id` given other words, by whoever sends it.
fn change(id: &SnippetId, title: &str) -> Command {
    save(SnippetSave { id: Some(id.clone()), title: title.into(), body: "Changed".into(), ..Default::default() })
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} wall"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(sealed) }));
    project
}

fn archive(w: &mut World, project: &ProjectId) {
    let command: Command = serde_json::from_value(serde_json::json!({ "name": "project.archive", "args": { "project": project } })).unwrap();
    w.ok(w.member(), command);
}

#[test]
fn a_snippet_is_kept_changed_and_removed() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let first = w.ok(member.clone(), save(snippet(Some(&launch), "  Weekly\n report ", " Weekly-Report ")));
    let id: SnippetId = made(&first);
    assert!(id.as_str().starts_with("snp_"));
    assert_eq!(events_of(&first.events, EventKind::SnippetSaved).len(), 1);
    let row = kept(&w, &id).unwrap();
    assert_eq!((row.title.as_str(), row.slug.as_str(), row.project.as_ref()), ("Weekly report", "weekly-report", Some(&launch)));
    assert_eq!((row.created_at, row.updated_at, &row.updated_by), (w.now, w.now, &member));

    // Changed: what it leaves out (its slug) stays, and it keeps when it
    // was made.
    let was = w.now;
    w.pass(MINUTE);
    assert_eq!(w.ok(member.clone(), change(&id, "Weekly note")).output, Output::Done);
    let row = kept(&w, &id).unwrap();
    assert_eq!((row.title.as_str(), row.slug.as_str(), row.body.as_str()), ("Weekly note", "weekly-report", "Changed"));
    assert_eq!((row.created_at, row.updated_at), (was, w.now));
    // Changed to what it is: nothing happens.
    let rev = w.store.revision();
    assert!(matches!(w.ok(member.clone(), change(&id, "Weekly note")).output, Output::Skipped { .. }));
    assert_eq!(w.store.revision(), rev);
    // Its slug let go, by an empty one.
    w.ok(member.clone(), save(SnippetSave { id: Some(id.clone()), slug: Some("".into()), title: "Weekly note".into(), body: "Changed".into(), ..Default::default() }));
    assert_eq!(kept(&w, &id).unwrap().slug, "");

    // It stays where it was saved.
    let other = w.project("Autumn launch");
    let moved = w.refused(member.clone(), save(SnippetSave { id: Some(id.clone()), project: Some(other), title: "Weekly note".into(), body: "x".into(), ..Default::default() }));
    assert!(matches!(moved, Rejected::Invalid { .. }), "{moved:?}");

    let gone = w.ok(member.clone(), remove(&id));
    assert_eq!(events_of(&gone.events, EventKind::SnippetRemoved).len(), 1);
    assert!(kept(&w, &id).is_none());
    let row = RowRef::new(RowKind::Snippet, id.as_str());
    assert!(w.store.changes_since(SyncCollection::Core, Revision::ZERO).unwrap().iter().any(|c| matches!(c, Change::Gone { row: gone, .. } if *gone == row)), "every screen is told");
    for command in [remove(&id), change(&id, "x")] {
        assert!(matches!(w.refused(member.clone(), command), Rejected::NotFound { .. }));
    }
}

#[test]
fn a_slug_is_one_snippets_in_its_place() {
    let mut w = World::new();
    let (launch, autumn) = (w.project("Spring launch"), w.project("Autumn launch"));
    let member = w.member();
    let home: SnippetId = made(&w.ok(member.clone(), save(snippet(None, "Weekly", "weekly"))));
    // The same slug in each project, and Home's once.
    let spring: SnippetId = made(&w.ok(member.clone(), save(snippet(Some(&launch), "Weekly", "weekly"))));
    w.ok(member.clone(), save(snippet(Some(&autumn), "Weekly", "weekly")));
    for place in [None, Some(&launch)] {
        let twice = w.refused(member.clone(), save(snippet(place, "Another", "WEEKLY")));
        assert!(matches!(twice, Rejected::Conflict { .. }), "{twice:?}");
    }
    // Two with no slug never collide; one is refused a slug taken, and
    // keeps its own.
    let plain: SnippetId = made(&w.ok(member.clone(), save(snippet(None, "Plain", ""))));
    w.ok(member.clone(), save(snippet(None, "Plain too", "")));
    let taken = w.refused(member.clone(), save(SnippetSave { id: Some(plain.clone()), slug: Some("weekly".into()), title: "Plain".into(), body: "x".into(), ..Default::default() }));
    assert!(matches!(taken, Rejected::Conflict { .. }), "{taken:?}");
    w.ok(member.clone(), save(SnippetSave { id: Some(home.clone()), slug: Some("weekly".into()), title: "Weekly too".into(), body: "x".into(), ..Default::default() }));
    // Removed, its slug is free again.
    w.ok(member.clone(), remove(&spring));
    w.ok(member.clone(), save(snippet(Some(&launch), "Weekly", "weekly")));

    for bad in ["model", "Snippet", "two words", "a_b", "-", "---", "-foo", "foo-", "a--b", &"x".repeat(33)] {
        assert!(matches!(w.refused(member.clone(), save(snippet(None, "T", bad))), Rejected::Invalid { .. }), "{bad}");
    }
    for (title, body) in [(" ".to_owned(), "x".to_owned()), ("x".repeat(81), "x".into()), ("T".into(), " \n".into()), ("T".into(), "x".repeat(SNIPPET_BODY_MOST + 1))] {
        let refused = w.refused(member.clone(), save(SnippetSave { title, body, ..Default::default() }));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
}

#[test]
fn a_place_and_the_workspace_keep_only_so_many() {
    let mut w = World::new();
    let member = w.member();
    let projects: Vec<ProjectId> = (0..4).map(|n| w.project(&format!("Project {n}"))).collect();
    let fill = |w: &mut World, place: Option<&ProjectId>| {
        for n in 0..SNIPPETS_PER_SCOPE_MOST {
            w.ok(w.member(), save(snippet(place, &format!("S {n}"), "")));
        }
    };
    fill(&mut w, None);
    assert!(matches!(w.refused(member.clone(), save(snippet(None, "One more", ""))), Rejected::Invalid { .. }), "Home is full");
    for project in &projects[..3] {
        fill(&mut w, Some(project));
    }
    let full = w.refused(member.clone(), save(snippet(Some(&projects[3]), "One more", "")));
    assert!(matches!(&full, Rejected::Invalid { reason } if reason.contains("workspace")), "{full:?}");
    // A change needs no room, and one removed makes some.
    let one = w.store.all::<SnippetRow>().unwrap().into_iter().find(|s| s.project.is_none()).unwrap().id;
    w.ok(member.clone(), change(&one, "Changed when full"));
    w.ok(member.clone(), remove(&one));
    w.ok(member, save(snippet(Some(&projects[3]), "One more", "")));
}

#[test]
fn a_projects_thread_keeps_its_own_projects_snippets_alone() {
    let mut w = World::new();
    let (launch, autumn) = (w.project("Spring launch"), w.project("Autumn launch"));
    let vault = sealed_project(&mut w, "Vault");
    let member = w.member();
    let homes: SnippetId = made(&w.ok(member.clone(), save(snippet(None, "Home's", "homes"))));
    let autumns: SnippetId = made(&w.ok(member.clone(), save(snippet(Some(&autumn), "Autumn's", "autumns"))));
    let vaults: SnippetId = made(&w.ok(member.clone(), save(snippet(Some(&vault), "Vault's", "vaults"))));
    let missing = SnippetId::parse("snp_01JD0000000000000000000099").unwrap();
    let worker = World::agent(&w.thread(Some(&launch), "Print run"));

    // Its own, with its project left out or named; changed and removed.
    let own: SnippetId = made(&w.ok(worker.clone(), save(snippet(None, "Print", "print"))));
    assert_eq!(kept(&w, &own).unwrap().project, Some(launch.clone()), "left out: its own project's, never Home's");
    assert_eq!(kept(&w, &own).unwrap().updated_by, worker);
    w.ok(worker.clone(), save(snippet(Some(&launch), "Print too", "print-too")));
    w.ok(worker.clone(), change(&own, "Print again"));

    // Another project, open, sealed or not there, is refused in one voice.
    let nowhere = ProjectId::parse("prj_01JD0000000000000000000098").unwrap();
    let said: Vec<Rejected> = [&autumn, &vault, &nowhere].iter().map(|p| w.refused(worker.clone(), save(snippet(Some(p), "T", "")))).collect();
    assert!(matches!(said[0], Rejected::NotAllowed { .. }) && said.iter().all(|r| *r == said[0]), "{said:?}");
    // And so is a snippet of one, or Home's: as one not there.
    for id in [&homes, &autumns, &vaults, &missing] {
        let row = RowRef::new(RowKind::Snippet, id.as_str());
        for command in [change(id, "Mine now"), remove(id)] {
            assert_eq!(w.refused(worker.clone(), command), Rejected::not_found(row.clone()), "{id}");
        }
    }
    for id in [&homes, &autumns, &vaults] {
        assert_eq!(kept(&w, id).unwrap().updated_by, member, "untouched");
    }

    // The sealed project's own thread keeps its own.
    let auditor = World::agent(&w.thread(Some(&vault), "Vault audit"));
    w.ok(auditor.clone(), change(&vaults, "Audit"));
    assert!(w.send(auditor, change(&own, "x")).is_err());
}

#[test]
fn a_thread_outside_projects_keeps_homes_and_those_of_the_projects_it_sees() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Vault");
    let member = w.member();
    let vaults: SnippetId = made(&w.ok(member.clone(), save(snippet(Some(&vault), "Vault's", "vaults"))));
    let home = World::agent(&w.thread(None, "Home"));
    let own: SnippetId = made(&w.ok(home.clone(), save(snippet(None, "Mine", "mine"))));
    assert_eq!(kept(&w, &own).unwrap().project, None);
    let theirs: SnippetId = made(&w.ok(home.clone(), save(snippet(Some(&launch), "Launch", "launch"))));
    w.ok(home.clone(), change(&theirs, "Launch note"));
    w.ok(home.clone(), remove(&theirs));

    // A sealed project, and a snippet of it, read as not there.
    let nowhere = ProjectId::parse("prj_01JD0000000000000000000098").unwrap();
    for project in [&vault, &nowhere] {
        assert_eq!(w.refused(home.clone(), save(snippet(Some(project), "T", ""))), Rejected::not_found(RowRef::new(RowKind::Project, project.as_str())));
    }
    for command in [change(&vaults, "x"), remove(&vaults)] {
        assert_eq!(w.refused(home.clone(), command), Rejected::not_found(RowRef::new(RowKind::Snippet, vaults.as_str())));
    }
}

#[test]
fn nobody_else_keeps_a_snippet_nor_a_thread_that_only_reads() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let id: SnippetId = made(&w.ok(member.clone(), save(snippet(None, "Home's", "homes"))));
    let reader = w.role("Reader", |role| role.reads_only = true);
    let reads = w.thread_in(&launch, &reader, "Reads alone");
    let contact = contacts_talk(&mut w);
    let callers = [
        ("a thread that only reads", World::agent(&reads)),
        ("a contact's conversation", World::agent(&contact)),
        ("a routine's run", Actor::Routine { routine: RoutineId::from_ulid(ulid::Ulid::new()) }),
        ("an outside caller", Actor::Outside { name: "someone".into() }),
        ("a view", Actor::Page { page: SidebarPageId::from_ulid(ulid::Ulid::new()), member: MemberId::from_ulid(ulid::Ulid::new()) }),
    ];
    for (what, caller) in callers {
        for command in [save(snippet(None, "T", "")), change(&id, "x"), remove(&id)] {
            assert!(w.send(caller.clone(), command).is_err(), "{what}");
        }
    }
    let refused = w.refused(World::agent(&reads), save(snippet(None, "T", "")));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&contact), remove(&id));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(w.store.all::<SnippetRow>().unwrap().len(), 1);
    assert_eq!(kept(&w, &id).unwrap().title, "Home's");
}

#[test]
fn an_archived_projects_snippets_are_only_read() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let home = World::agent(&w.thread(None, "Home"));
    let id: SnippetId = made(&w.ok(member.clone(), save(snippet(Some(&launch), "Weekly", "weekly"))));
    archive(&mut w, &launch);
    for caller in [member.clone(), home] {
        for command in [save(snippet(Some(&launch), "T", "")), change(&id, "x"), remove(&id)] {
            let refused = w.refused(caller.clone(), command);
            assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
        }
    }
    assert!(kept(&w, &id).is_some(), "there to read still");
    let nowhere = ProjectId::parse("prj_01JD0000000000000000000098").unwrap();
    assert!(matches!(w.refused(member, save(snippet(Some(&nowhere), "T", ""))), Rejected::NotFound { .. }));
}

/// A snippet a thread wrote with a retention-bound integration's words goes
/// with them, its words scrubbed from the row it leaves: one changed since
/// by the member or another thread as much, for some of its words may
/// stand, and with either integration's of one written from two.
#[test]
fn a_snippet_goes_with_the_integrations_data_it_was_written_from() {
    const GWS: &str = "dev.pill.google-workspace";
    const OTHER: &str = "dev.pill.other-drive";
    let dir = folder("retention");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let worker = World::agent(&w.thread(Some(&launch), "Reads the drive"));
    let second = World::agent(&w.thread(Some(&launch), "Tidies up"));
    let from = |integration: &str| vec![RetentionSource { integration_id: integration.into(), profile_id: None, at: 5 }];
    let tainted = |title: &str| SnippetSave { retention_sources: from(GWS), ..snippet(None, title, "") };
    let keep = |w: &mut World, title: &str| -> SnippetId { made(&w.ok(worker.clone(), save(tainted(title)))) };
    let theirs = keep(&mut w, "Quokka figures");
    let members = keep(&mut w, "Rewritten by the member");
    let threads = keep(&mut w, "Rewritten by a thread");
    let both = keep(&mut w, "Written from two");
    let clean: SnippetId = made(&w.ok(worker.clone(), save(snippet(None, "Plain", ""))));
    w.ok(w.member(), change(&members, "Mine now"));
    w.ok(second.clone(), change(&threads, "Tidied"));
    w.ok(second, save(SnippetSave { id: Some(both.clone()), title: "Both".into(), body: "Both".into(), retention_sources: from(OTHER), ..Default::default() }));
    let sources = |w: &World, id: &SnippetId| kept(w, id).unwrap().retention_sources.into_iter().map(|s| s.integration_id).collect::<Vec<_>>();
    for id in [&members, &threads] {
        assert_eq!(sources(&w, id), [GWS], "a change never drops where its words came from");
    }
    assert_eq!(sources(&w, &both).len(), 2);

    let purge = Command::HubRetentionPurge(RetentionPurge { integration_id: GWS.into(), ..RetentionPurge::default() });
    let done = w.hub(purge).unwrap();
    for id in [&theirs, &members, &threads, &both] {
        assert!(kept(&w, id).is_none(), "{id}");
    }
    assert!(kept(&w, &clean).is_some());
    let detail = &events_of(&done.events, EventKind::RetentionPurged)[0].detail;
    assert_eq!(detail["snippets"].as_u64(), Some(4), "{detail}");
    drop(w);
    let conn = rusqlite::Connection::open(&path).unwrap();
    for id in [&theirs, &members, &threads, &both] {
        assert_eq!(words_left(&conn, id), ["", "", ""], "{id}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The words a snippet's row in the record's file holds, removed or not.
fn words_left(conn: &rusqlite::Connection, id: &SnippetId) -> Vec<String> {
    let body: String = conn.query_row("SELECT body FROM r_snippet WHERE id = ?1", [id.as_str()], |row| row.get(0)).unwrap();
    let row: serde_json::Value = serde_json::from_str(&body).unwrap();
    ["title", "slug", "body"].iter().map(|field| row[field].as_str().unwrap().to_owned()).collect()
}

/// One removed before its integration's data is purged leaves none of it
/// for the purge to miss.
#[test]
fn a_snippet_removed_leaves_no_words_behind() {
    const GWS: &str = "dev.pill.google-workspace";
    let dir = folder("snippet-scrub");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let worker = World::agent(&w.thread(None, "Reads the drive"));
    let source = RetentionSource { integration_id: GWS.into(), profile_id: None, at: 5 };
    let id: SnippetId = made(&w.ok(worker.clone(), save(SnippetSave { retention_sources: vec![source], body: "quokka-body".into(), ..snippet(None, "quokka-title", "quokka-slug") })));
    let gone = w.ok(worker, remove(&id));
    assert_eq!(events_of(&gone.events, EventKind::SnippetRemoved).len(), 1);
    w.hub(Command::HubRetentionPurge(RetentionPurge { integration_id: GWS.into(), ..RetentionPurge::default() })).unwrap();
    drop(w);
    let conn = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(words_left(&conn, &id), ["", "", ""]);
    let told: i64 = conn.query_row("SELECT COUNT(*) FROM events WHERE instr(detail, 'quokka') > 0", [], |row| row.get(0)).unwrap();
    assert_eq!(told, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

// ----------------------------------------------------------------- drafts

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pill-composer-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn draft(target: impl ToString, words: &str, at: Millis) -> ComposerDraftPut {
    ComposerDraftPut { target: target.to_string(), words: words.into(), client_updated_at: at, origin_device: Some("tab-1".into()), ..Default::default() }
}

fn put(a: ComposerDraftPut) -> Command {
    Command::ComposerDraftPut(a)
}

fn clear(target: impl ToString, at: Option<Millis>) -> Command {
    Command::ComposerDraftClear(ComposerDraftClear { target: target.to_string(), client_updated_at: at })
}

fn transfer(from: impl ToString, to: impl ToString, at: Millis) -> Command {
    Command::ComposerDraftTransfer(ComposerDraftTransfer { from: from.to_string(), to: to.to_string(), client_updated_at: at, origin_device: Some("tab-2".into()) })
}

fn drafts(w: &World) -> Vec<ComposerDraftRow> {
    w.store.all::<ComposerDraftRow>().unwrap()
}

fn words_in(w: &World, target: impl ToString) -> Option<String> {
    let target = target.to_string();
    drafts(w).into_iter().find(|d| d.target == target).map(|d| d.words)
}

fn skipped(applied: &Applied) -> Option<&str> {
    match &applied.output {
        Output::Skipped { reason } => Some(reason),
        _ => None,
    }
}

/// The draft a message says it was written in.
fn from_draft(target: impl ToString, at: Millis) -> Option<ClearComposerDraft> {
    Some(ClearComposerDraft { target: target.to_string(), client_updated_at: at })
}

fn text(thread: &ThreadId, text: &str, draft: Option<ClearComposerDraft>) -> ThreadText {
    ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft }
}

fn say(thread: &ThreadId, words: &str, draft: Option<ClearComposerDraft>) -> Command {
    Command::ThreadSend(text(thread, words, draft))
}

fn steer(thread: &ThreadId, words: &str, draft: Option<ClearComposerDraft>) -> Command {
    Command::ThreadSteer(text(thread, words, draft))
}

fn say_attached(thread: &ThreadId, text: &str, draft: Option<ClearComposerDraft>) -> Command {
    Command::ThreadSendAttached(SendAttached {
        thread: thread.clone(),
        text: text.into(),
        notes: vec![Note { anchor: Anchor::Diff { path: "src/app.ts".into(), line: 3, end_line: None, side: DiffSide::New, quote: None }, text: "Rename this".into(), voice: false }],
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft,
    })
}

#[test]
fn a_draft_is_kept_whole_and_let_go_when_it_is_emptied() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let thread = w.thread(Some(&launch), "Print run");
    let member = w.member();
    let whole = ComposerDraftPut {
        dictated: true,
        cites: vec![DraftCite { id: "c1".into(), excerpt: "Said".into(), comment: "Why?".into() }],
        notes: vec![DraftNote { id: "n1".into(), note: Note { anchor: Anchor::Diff { path: "src/app.ts".into(), line: 3, end_line: None, side: DiffSide::New, quote: None }, text: "Rename".into(), voice: true }, title: Some("app.ts".into()) }],
        refs: vec![DraftRef { kind: "thread".into(), id: thread.to_string(), title: "Print run".into() }],
        pastes: vec![DraftPaste { id: "p1".into(), text: "A long log".into(), at: 4 }],
        ..draft(&thread, "Half a tho", 10)
    };
    let applied = w.ok(member.clone(), put(whole.clone()));
    assert_eq!(applied.output, Output::Done);
    let said = serde_json::to_string(&applied.events).unwrap();
    for never in ["Half a tho", "Said", "Rename", "A long log"] {
        assert!(!said.contains(never), "an event tells of `{never}`: {said}");
    }
    let row = drafts(&w).remove(0);
    let Actor::Member { member: me } = &member else { unreachable!() };
    assert_eq!((row.id.as_str(), &row.member), (format!("{me}:{thread}").as_str(), me));
    assert_eq!((&row.words, row.dictated, &row.cites, &row.notes, &row.refs, &row.pastes), (&whole.words, true, &whole.cites, &whole.notes, &whole.refs, &whole.pastes));
    assert_eq!((row.updated_at, row.client_updated_at, row.origin_device.as_deref()), (w.now, 10, Some("tab-1")));
    // It is one of Open's rows, whatever its thread.
    assert!(w.store.changes_since(SyncCollection::Open, Revision::ZERO).unwrap().iter().any(|c| matches!(c, Change::Put { row: AnyRow::ComposerDraft(d) } if d.id == row.id)));

    // A new write is the whole of it: what it leaves out is gone.
    w.ok(member.clone(), put(draft(&thread, "Half a thought", 11)));
    let row = drafts(&w).remove(0);
    assert_eq!((row.words.as_str(), row.dictated, row.cites.len(), row.pastes.len()), ("Half a thought", false, 0, 0));

    // Emptied: gone, and told so; emptied again, nothing.
    let gone = w.ok(member.clone(), put(draft(&thread, " \n", 12)));
    assert_eq!(events_of(&gone.events, EventKind::ComposerDraftCleared).len(), 1);
    assert!(drafts(&w).is_empty());
    let marker = RowRef::new(RowKind::ComposerDraft, row.id);
    assert!(w.store.changes_since(SyncCollection::Open, Revision::ZERO).unwrap().iter().any(|c| matches!(c, Change::Gone { row, .. } if *row == marker)));
    assert!(skipped(&w.ok(member.clone(), put(draft(&thread, "", 12)))).is_some());
    // And written again under the same key.
    w.ok(member, put(draft(&thread, "Again", 14)));
    assert_eq!(words_in(&w, &thread).as_deref(), Some("Again"));
}

#[test]
fn an_older_screens_write_is_never_put_over_a_newer_one() {
    let mut w = World::new();
    let member = w.member();
    w.ok(member.clone(), put(draft("new:home", "Newer", 100)));
    let rev = w.store.revision();
    for late in [put(draft("new:home", "Older", 99)), put(draft("new:home", "", 99)), clear("new:home", Some(99))] {
        assert_eq!(skipped(&w.ok(member.clone(), late)), Some("stale"));
    }
    assert_eq!(w.store.revision(), rev, "nothing changed");
    assert_eq!(words_in(&w, "new:home").as_deref(), Some("Newer"));
    // At the same moment, the last to arrive stands.
    w.ok(member.clone(), put(draft("new:home", "Same moment", 100)));
    assert_eq!(words_in(&w, "new:home").as_deref(), Some("Same moment"));
    w.ok(member.clone(), clear("new:home", Some(100)));
    assert!(drafts(&w).is_empty());
    // With no time said, cleared whatever it holds; cleared again, nothing.
    w.ok(member.clone(), put(draft("new:home", "Far ahead", 9_000)));
    w.ok(member.clone(), clear("new:home", None));
    assert!(drafts(&w).is_empty());
    assert!(skipped(&w.ok(member, clear("new:home", None))).is_some());
}

/// Kept wherever the member's message may go: a settled thread's too, for
/// it brings the thread back, but none of an archived project's. One left
/// where none is kept any more is let go all the same, emptied or cleared.
#[test]
fn a_draft_is_kept_only_where_a_message_may_go() {
    let mut w = World::new();
    let (launch, shelved) = (w.project("Spring launch"), w.project("Shelved"));
    let member = w.member();
    let (settled, theirs, shut, gone) = (w.thread(None, "Settled"), w.thread(Some(&launch), "Settled too"), w.thread(Some(&shelved), "Put away"), w.thread(None, "Removed"));
    let new = format!("new:{shelved}");
    for target in [settled.to_string(), shut.to_string(), new.clone()] {
        w.ok(member.clone(), put(draft(&target, "Before", 1)));
    }
    for thread in [&settled, &theirs] {
        w.ok(member.clone(), Command::ThreadArchive(OnThread { thread: thread.clone() }));
    }
    archive(&mut w, &shelved);
    w.ok(member.clone(), Command::ThreadRemove(ThreadRemove { thread: gone.clone(), only_if_empty: false }));

    for thread in [&settled, &theirs] {
        assert_eq!(w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().state, ThreadState::Archived);
        w.ok(member.clone(), put(draft(thread, "Come back to this", 2)));
        assert_eq!(words_in(&w, thread).as_deref(), Some("Come back to this"));
        w.ok(member.clone(), clear(thread, Some(3)));
        assert_eq!(words_in(&w, thread), None);
    }
    for (target, what) in [("nowhere", "invalid"), ("new:", "invalid"), (gone.as_str(), "missing"), ("thr_01JD0000000000000000000097", "missing"), ("new:prj_01JD0000000000000000000097", "missing")] {
        let refused = w.refused(member.clone(), put(draft(target, "x", 2)));
        assert_eq!(matches!(refused, Rejected::Invalid { .. }), what == "invalid", "{target}: {refused:?}");
        assert_eq!(matches!(refused, Rejected::NotFound { .. }), what == "missing", "{target}: {refused:?}");
    }
    for target in [shut.to_string(), new.clone()] {
        assert!(matches!(w.refused(member.clone(), put(draft(&target, "x", 2))), Rejected::Conflict { .. }), "{target}");
        assert_eq!(words_in(&w, &target).as_deref(), Some("Before"), "refused, it stays as it was");
    }
    assert!(matches!(w.refused(member.clone(), put(draft("nowhere", "", 2))), Rejected::Invalid { .. }));
    assert_eq!(w.ok(member.clone(), put(draft(&shut, " ", 2))).output, Output::Done);
    assert_eq!(w.ok(member.clone(), clear(&new, Some(2))).output, Output::Done);
    w.ok(member, put(draft(&gone, "", 2)));
    assert!(drafts(&w).is_empty());
}

#[test]
fn a_draft_is_held_to_its_limits() {
    let mut w = World::new();
    let member = w.member();
    let base = draft("new:home", "x", 1);
    let long = |n: usize| "x".repeat(n);
    for (what, over) in [
        ("words", ComposerDraftPut { words: long(DRAFT_WORDS_MOST + 1), ..base.clone() }),
        ("cites", ComposerDraftPut { cites: vec![DraftCite::default(); DRAFT_CHIPS_MOST + 1], ..base.clone() }),
        ("pastes together", ComposerDraftPut { pastes: vec![DraftPaste { text: long(DRAFT_PASTES_MOST / 2 + 1), ..Default::default() }; 2], ..base.clone() }),
        ("origin", ComposerDraftPut { origin_device: Some(long(65)), ..base.clone() }),
        // Within every other limit, and too much in all.
        ("the row", ComposerDraftPut { cites: vec![DraftCite { excerpt: long(DRAFT_ROW_MOST / 16), ..Default::default() }; 20], ..base.clone() }),
    ] {
        assert!(matches!(w.refused(member.clone(), put(over)), Rejected::Invalid { .. }), "{what}");
    }
    assert!(drafts(&w).is_empty());

    // The most words and pastes there may be, with chips beside them.
    let half = DraftPaste { id: "p".into(), text: long(DRAFT_PASTES_MOST / 2), at: 1 };
    let cite = DraftCite { id: "c".into(), excerpt: long(1_000), comment: "Why?".into() };
    w.ok(member.clone(), put(ComposerDraftPut { words: long(DRAFT_WORDS_MOST), pastes: vec![half; 2], cites: vec![cite; DRAFT_CHIPS_MOST], ..base.clone() }));
    let base = draft("new:home", "x", 2);
    w.ok(member.clone(), put(base.clone()));

    // So many drafts and no more; one there already is still written, and
    // still moved.
    let launch = w.project("Spring launch");
    let there = format!("new:{launch}");
    let threads: Vec<ThreadId> = (1..DRAFTS_PER_MEMBER_MOST).map(|n| w.thread(None, &format!("T {n}"))).collect();
    for thread in &threads {
        w.ok(member.clone(), put(draft(thread, "x", 1)));
    }
    assert!(matches!(w.refused(member.clone(), put(draft(&there, "x", 1))), Rejected::Invalid { .. }));
    w.ok(member.clone(), put(draft(&threads[0], "y", 2)));
    w.ok(member, transfer("new:home", &there, 3));
    assert_eq!(drafts(&w).len() as i64, DRAFTS_PER_MEMBER_MOST);
}

#[test]
fn a_draft_moves_whole_to_a_composer_that_holds_none() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let there = format!("new:{launch}");
    let pastes = vec![DraftPaste { id: "p1".into(), text: "A log".into(), at: 4 }];
    w.ok(member.clone(), put(ComposerDraftPut { pastes: pastes.clone(), ..draft("new:home", "Plan it", 50) }));
    // Moved by a screen whose clock is behind: it is as new as it was.
    assert_eq!(w.ok(member.clone(), transfer("new:home", &there, 40)).output, Output::Done);
    let moved = drafts(&w);
    assert_eq!(moved.len(), 1, "one write takes it from there and puts it here");
    assert_eq!((moved[0].target.as_str(), moved[0].words.as_str(), &moved[0].pastes), (there.as_str(), "Plan it", &pastes));
    assert_eq!((moved[0].client_updated_at, moved[0].origin_device.as_deref()), (50, Some("tab-2")));

    // Never over another draft; nothing from where there is none.
    w.ok(member.clone(), put(draft("new:home", "Another", 60)));
    assert_eq!(skipped(&w.ok(member.clone(), transfer("new:home", &there, 61))), Some("destination_has_draft"));
    assert_eq!((words_in(&w, "new:home").as_deref(), words_in(&w, &there).as_deref()), (Some("Another"), Some("Plan it")));
    w.ok(member.clone(), clear("new:home", None));
    assert!(skipped(&w.ok(member.clone(), transfer("new:home", &there, 62))).is_some());
    assert!(matches!(w.refused(member.clone(), transfer(&there, &there, 63)), Rejected::Invalid { .. }));
    // A thread's own draft goes nowhere, and none is moved into one.
    let thread = w.thread(None, "Print run");
    w.ok(member.clone(), put(draft(&thread, "The thread's", 63)));
    for (from, to) in [(thread.to_string(), "new:home".to_owned()), (there.clone(), thread.to_string())] {
        assert!(matches!(w.refused(member.clone(), transfer(from, to, 64)), Rejected::Invalid { .. }));
    }
    assert_eq!((words_in(&w, &thread).as_deref(), words_in(&w, &there).as_deref()), (Some("The thread's"), Some("Plan it")));
    archive(&mut w, &launch);
    w.ok(member.clone(), put(draft("new:home", "Another", 64)));
    w.ok(member.clone(), clear(&there, None));
    assert!(matches!(w.refused(member, transfer("new:home", &there, 65)), Rejected::Conflict { .. }));
    assert_eq!(words_in(&w, "new:home").as_deref(), Some("Another"), "refused, it stays where it was");
}

/// Only the member's own screens: no thread (the owner's assistant's
/// neither), nor the hub, writes, clears or moves one.
#[test]
fn a_draft_is_the_members_alone() {
    let mut w = World::new();
    let thread = w.thread(None, "Print run");
    w.ok(w.member(), put(draft(&thread, "Private", 1)));
    let routine = Actor::Routine { routine: RoutineId::from_ulid(ulid::Ulid::new()) };
    for caller in [World::agent(&thread), Actor::Hub, routine, Actor::Outside { name: "someone".into() }] {
        for command in [put(draft(&thread, "Forged", 2)), clear(&thread, None), transfer(&thread, "new:home", 2)] {
            assert!(w.send(caller.clone(), command).is_err(), "{caller:?}");
        }
    }
    assert_eq!(words_in(&w, &thread).as_deref(), Some("Private"));
}

/// A failed `expect` answers with the rows it names, so one that names a
/// draft is its own member's alone: anyone else is refused before a row is
/// read, in the same words whether the draft is kept, was let go or never
/// was, and whatever revision is guessed.
#[test]
fn nobody_expects_another_members_draft() {
    let dir = folder("expect");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let ben = MemberId::from_ulid(ulid::Ulid::new());
    // No command makes a second member.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute(
            "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) \
             SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', 'Ben'), revoked FROM r_member WHERE id = ?2",
            rusqlite::params![ben.as_str(), w.owner.as_str()],
        )
        .unwrap();
    let (ann, ben) = (w.member(), Actor::Member { member: ben });
    let thread = w.thread(None, "Print run");
    w.ok(ann.clone(), put(draft(&thread, "quokka", 1)));
    w.ok(ann.clone(), put(draft("new:home", "quokka", 1)));
    w.ok(ann.clone(), clear("new:home", None));
    w.ok(ben.clone(), put(draft(&thread, "Ben's own", 1)));
    let row_of = |who: &Actor, target: &str| RowRef::new(RowKind::ComposerDraft, format!("{}:{target}", who.member().unwrap()));
    let (kept, let_go, never) = (row_of(&ann, thread.as_str()), row_of(&ann, "new:home"), row_of(&ann, "new:none"));
    let rev = w.store.find::<ComposerDraftRow>(&kept.id).unwrap().unwrap().rev;
    let own = row_of(&ben, thread.as_str());
    let own_rev = w.store.find::<ComposerDraftRow>(&own.id).unwrap().unwrap().rev;
    let rename = |title: &str| Command::ThreadRename(ThreadRename { thread: thread.clone(), title: title.into() });

    let at = w.store.revision();
    let routine = Actor::Routine { routine: RoutineId::from_ulid(ulid::Ulid::new()) };
    for caller in [ben.clone(), World::agent(&thread), routine, Actor::Outside { name: w.owner.to_string() }, Actor::Hub] {
        let mut told: Vec<Rejected> = Vec::new();
        for row in [&kept, &let_go, &never] {
            for guess in [Revision::ZERO, rev, Revision(rev.0 + 1)] {
                // Alone, and after a row of his own that has not moved, or has.
                for before in [None, Some(own_rev), Some(Revision::ZERO)] {
                    let mut envelope = w.envelope(caller.clone(), rename("Peek"));
                    if let Some(before) = before {
                        envelope = envelope.expecting(own.clone(), before);
                    }
                    told.push(w.store.apply(&envelope.expecting(row.clone(), guess), w.now).unwrap_err());
                }
            }
        }
        assert!(matches!(&told[0], Rejected::NotAllowed { .. }), "{caller:?}: {:?}", told[0]);
        assert!(told.iter().all(|one| *one == told[0]), "{caller:?}: told apart: {told:?}");
        let said = serde_json::to_string(&told).unwrap();
        assert!(!said.contains("quokka") && !said.contains(w.owner.as_str()), "{caller:?}: {said}");
    }
    assert_eq!(w.store.revision(), at, "nothing was done");

    // His own: held to it as any row, and given back where it moved.
    let envelope = w.envelope(ben.clone(), rename("Behind")).expecting(own.clone(), Revision::ZERO);
    match w.store.apply(&envelope, w.now).unwrap_err() {
        Rejected::Expect { current } => {
            assert_eq!((current.len(), &current[0].row, current[0].rev), (1, &own, own_rev));
            assert!(matches!(&current[0].now, Some(AnyRow::ComposerDraft(draft)) if draft.words == "Ben's own"), "{current:?}");
        }
        other => panic!("{other:?}"),
    }
    let envelope = w.envelope(ben, rename("In step")).expecting(own, own_rev);
    w.store.apply(&envelope, w.now).expect("his own, as he saw it");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A message lets a draft go only where the member's composer says it was
/// written in it: a thread's, or the new thread's its first message was.
#[test]
fn the_members_message_lets_the_draft_it_was_written_in_go() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let (thread, other) = (w.thread(None, "Print run"), w.thread(None, "Another"));
    let member = w.member();
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    type Way = fn(&ThreadId, &str, Option<ClearComposerDraft>) -> Command;
    let ways: [Way; 3] = [say, say_attached, steer];
    let mut at = 100;
    for way in ways {
        // From a thread's composer, or the first message a new one's.
        for target in [thread.to_string(), "new:home".to_owned(), format!("new:{launch}")] {
            at += 10;
            w.ok(member.clone(), put(draft(&target, "Sent", at)));
            w.ok(member.clone(), put(draft(&other, "Not yet", at)));
            let stays = |w: &World, why: &str| assert_eq!(words_in(w, &target).as_deref(), Some("Sent"), "{target}: {why}");

            // A message that names no draft (a view's event, a button's
            // words) touches none.
            let sent = w.ok(member.clone(), way(&thread, "Not from the composer", None));
            assert!(events_of(&sent.events, EventKind::ComposerDraftCleared).is_empty());
            stays(&w, "none was named");
            // One another thread sends, whatever it names, is no word of the
            // member's.
            w.ok(World::agent(&other), way(&thread, "From an agent", from_draft(&target, at + 5)));
            stays(&w, "an agent's");
            // Refused, for its words or for the draft it names, it changes
            // nothing.
            let rev = w.store.revision();
            assert!(w.send(member.clone(), way(&ThreadId::parse("thr_01JD0000000000000000000097").unwrap(), "x", from_draft(&target, at))).is_err());
            assert!(matches!(w.refused(member.clone(), way(&thread, "x", from_draft("nowhere", at))), Rejected::Invalid { .. }));
            assert_eq!(w.store.revision(), rev, "the message goes back with it");
            stays(&w, "refused");
            // Changed on another screen since it was sent, it stays.
            w.ok(member.clone(), way(&thread, "Sent", from_draft(&target, at - 1)));
            stays(&w, "newer than the message");

            // His own takes it in the same write.
            let sent = w.ok(member.clone(), way(&thread, "Sent", from_draft(&target, at)));
            assert_eq!(events_of(&sent.events, EventKind::ComposerDraftCleared).len(), 1);
            assert_eq!(words_in(&w, &target), None);
            assert_eq!(words_in(&w, &other).as_deref(), Some("Not yet"));
            // A write still on its way when it was sent brings nothing back.
            assert_eq!(skipped(&w.ok(member.clone(), put(draft(&target, "Sen", at - 1)))), Some("cleared"));
            assert_eq!(words_in(&w, &target), None);
        }
    }
    // What was typed since is a draft of its own.
    w.ok(member, put(draft(&thread, "And one more thing", at + 100)));
    assert_eq!(words_in(&w, &thread).as_deref(), Some("And one more thing"));
}

/// A write no later than when its draft was let go never brings it back,
/// however it went, and is told so apart from one merely older than the
/// draft kept; one later is kept.
#[test]
fn a_late_write_never_brings_back_a_draft_let_go() {
    // How it went, which composer it was in, and what was sent, the last at
    // 100.
    let cases = |thread: &ThreadId, there: &str| -> Vec<(&'static str, String, Vec<Command>)> {
        let (own, home) = (thread.to_string(), "new:home".to_owned());
        let kept = |target: &str| put(draft(target, "Kept", 80));
        vec![
            ("cleared, none kept yet", home.clone(), vec![clear(&home, Some(100))]),
            ("cleared", home.clone(), vec![kept(&home), clear(&home, Some(100))]),
            ("cleared again, later", home.clone(), vec![kept(&home), clear(&home, Some(81)), clear(&home, Some(100))]),
            ("emptied, none kept yet", home.clone(), vec![put(draft(&home, "", 100))]),
            ("emptied", home.clone(), vec![kept(&home), put(draft(&home, "", 100))]),
            ("sent, none kept yet", own.clone(), vec![say(thread, "Sent", from_draft(&own, 100))]),
            ("sent", own.clone(), vec![kept(&own), say(thread, "Sent", from_draft(&own, 100))]),
            ("moved", home.clone(), vec![kept(&home), transfer(&home, there, 100)]),
            ("a newer one cleared, whatever it held", home.clone(), vec![put(draft(&home, "Kept", 100)), clear(&home, None)]),
        ]
    };
    for n in 0..9 {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let thread = w.thread(None, "Print run");
        let member = w.member();
        let (how, target, commands) = cases(&thread, &format!("new:{launch}")).remove(n);
        for command in commands {
            let done = w.ok(member.clone(), command);
            assert!(skipped(&done).is_none(), "{how}: {:?}", done.output);
        }
        let rev = w.store.revision();
        for at in [90, 100] {
            assert_eq!(skipped(&w.ok(member.clone(), put(draft(&target, "Late", at)))), Some("cleared"), "{how}: {at}");
        }
        // Nor does letting it go again, earlier, move when it went.
        assert!(skipped(&w.ok(member.clone(), clear(&target, Some(50)))).is_some(), "{how}");
        assert_eq!((w.store.revision(), words_in(&w, &target)), (rev, None), "{how}: nothing changed");
        w.ok(member.clone(), put(draft(&target, "Typed since", 101)));
        assert_eq!(words_in(&w, &target).as_deref(), Some("Typed since"), "{how}");
        assert_eq!(skipped(&w.ok(member, put(draft(&target, "Late", 100)))), Some("stale"), "{how}: told apart from one let go");
    }
}

/// Nothing is moved where a draft was let go since.
#[test]
fn a_draft_never_moves_to_where_one_was_let_go_since() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let member = w.member();
    let there = format!("new:{launch}");
    w.ok(member.clone(), put(draft("new:home", "Plan it", 80)));
    w.ok(member.clone(), clear(&there, Some(100)));
    for at in [90, 100] {
        assert_eq!(skipped(&w.ok(member.clone(), transfer("new:home", &there, at))), Some("cleared"), "{at}");
    }
    assert_eq!((words_in(&w, "new:home").as_deref(), words_in(&w, &there)), (Some("Plan it"), None));
    assert_eq!(w.ok(member, transfer("new:home", &there, 101)).output, Output::Done);
    assert_eq!((words_in(&w, "new:home"), words_in(&w, &there).as_deref()), (None, Some("Plan it")));
}

/// What is weighed against the marker there is when the draft that moves was
/// last changed, not the clock of the screen that moves it, where that is
/// behind; and what each composer keeps never goes back from it.
#[test]
fn a_draft_changed_since_its_place_was_cleared_moves_there_by_a_slow_clock() {
    // The draft is changed at 100, and moved by a screen whose clock says 80.
    for (cleared, moves) in [(90, true), (99, true), (100, false), (110, false)] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let member = w.member();
        let there = format!("new:{launch}");
        w.ok(member.clone(), clear(&there, Some(cleared)));
        w.ok(member.clone(), put(draft("new:home", "Plan it", 100)));
        let done = w.ok(member.clone(), transfer("new:home", &there, 80));
        if !moves {
            assert_eq!(skipped(&done), Some("cleared"), "{cleared}");
            assert_eq!((words_in(&w, "new:home").as_deref(), words_in(&w, &there)), (Some("Plan it"), None), "{cleared}: left whole");
            continue;
        }
        assert_eq!(done.output, Output::Done, "{cleared}");
        assert_eq!((words_in(&w, "new:home"), words_in(&w, &there).as_deref()), (None, Some("Plan it")), "{cleared}");
        assert_eq!(drafts(&w)[0].client_updated_at, 100, "{cleared}: as new as its last change");
        // Where it was, nothing up to its last change is taken; later is.
        for at in [80, 100] {
            assert_eq!(skipped(&w.ok(member.clone(), put(draft("new:home", "Late", at)))), Some("cleared"), "{cleared}: {at}");
        }
        w.ok(member.clone(), put(draft("new:home", "Typed since", 101)));
        assert_eq!(words_in(&w, "new:home").as_deref(), Some("Typed since"), "{cleared}");
    }
}

/// A screen whose clock runs far ahead holds the others back for the skew
/// allowed at most, never for good: by whichever way its time came.
#[test]
fn a_clock_far_ahead_never_shuts_the_other_screens_out() {
    const FAR: Millis = Millis::MAX;
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let thread = w.thread(None, "Print run");
    let member = w.member();
    let there = format!("new:{launch}");
    let at = |w: &World, target: &str| drafts(w).into_iter().find(|d| d.target == target).unwrap().client_updated_at;

    w.ok(member.clone(), put(draft("new:home", "Ahead", FAR)));
    assert_eq!(at(&w, "new:home"), w.now + DRAFT_SKEW_MOST);
    assert_eq!(skipped(&w.ok(member.clone(), put(draft("new:home", "In step", w.now)))), Some("stale"));
    w.ok(member.clone(), transfer("new:home", &there, FAR));
    assert_eq!(at(&w, &there), w.now + DRAFT_SKEW_MOST);
    w.ok(member.clone(), put(draft(&thread, "Sent", 1)));
    w.ok(member.clone(), say(&thread, "Sent", from_draft(&thread, FAR)));
    w.ok(member.clone(), clear(&there, Some(FAR)));
    // Each let go; within the skew, a screen in step is held back.
    let targets = ["new:home".to_owned(), there, thread.to_string()];
    for target in &targets {
        assert_eq!(skipped(&w.ok(member.clone(), put(draft(target, "In step", w.now)))), Some("cleared"), "{target}");
    }
    w.pass(DRAFT_SKEW_MOST + 1);
    for target in &targets {
        w.ok(member.clone(), put(draft(target, "In step", w.now)));
        assert_eq!(words_in(&w, target).as_deref(), Some("In step"), "{target}");
    }
}

/// A thread another screen has a draft in is not empty: a composer taking
/// back a thread it opened never takes the draft with it.
#[test]
fn a_thread_with_a_draft_is_not_taken_back_as_empty() {
    let mut w = World::new();
    let thread = w.thread(None, "Opened just now");
    let member = w.member();
    let take_back = Command::ThreadRemove(ThreadRemove { thread: thread.clone(), only_if_empty: true });
    w.ok(member.clone(), put(draft(&thread, "From the phone", 1)));
    assert!(matches!(w.refused(member.clone(), take_back.clone()), Rejected::Conflict { .. }));
    assert_eq!(words_in(&w, &thread).as_deref(), Some("From the phone"));
    w.ok(member.clone(), clear(&thread, None));
    w.ok(member, take_back);
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none());
}

/// What a draft let go leaves in the history goes in time, though the
/// record keeps every other removed row's: one kept still, and one let go
/// lately, keep theirs.
#[test]
fn a_draft_let_go_leaves_no_history_for_good() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let gone = w.project("Removed snippet's");
    let member = w.member();
    let Actor::Member { member: me } = member.clone() else { unreachable!() };
    let (live, late) = (format!("new:{launch}"), format!("new:{gone}"));
    for n in 0..40 {
        w.ok(member.clone(), put(draft("new:home", &format!("Word {n}"), n)));
        w.pass(MINUTE);
    }
    w.ok(member.clone(), put(draft(&live, "Kept", 1)));
    w.ok(member.clone(), clear("new:home", None));
    let id: SnippetId = made(&w.ok(member.clone(), save(snippet(None, "Weekly", ""))));
    w.ok(member.clone(), remove(&id));
    let told = |w: &World, target: &str| {
        let row = RowRef::new(RowKind::ComposerDraft, format!("{me}:{target}"));
        [EventKind::ComposerDraftKept, EventKind::ComposerDraftCleared].map(|kind| w.store.events_of(&row, kind).unwrap().len())
    };
    assert_eq!(told(&w, "new:home"), [40, 1]);
    // While a retry of it may still be answered, all of it stays.
    let retention = pill_record::Retention::default();
    w.pass(20 * DAY);
    w.ok(member.clone(), put(draft(&late, "Lately", 1)));
    w.ok(member.clone(), clear(&late, None));
    w.store.prune(&retention, w.now).unwrap();
    assert_eq!(told(&w, "new:home"), [40, 1]);
    w.pass(11 * DAY);
    w.ok(member, save(snippet(None, "Now", "")));
    let rev = w.store.revision();
    let pruned = w.store.prune(&retention, w.now).unwrap();
    assert_eq!((pruned.events, told(&w, "new:home")), (41, [0, 0]));
    assert_eq!((told(&w, &live), told(&w, &late)), ([1, 0], [1, 1]));
    let removed = RowRef::new(RowKind::Snippet, id.as_str());
    assert_eq!(w.store.events_of(&removed, EventKind::SnippetRemoved).unwrap().len(), 1, "no other row's goes");
    assert_eq!(w.store.revision(), rev);
}

/// A draft let go, however it goes, leaves none of its words in the record.
#[test]
fn a_draft_let_go_leaves_no_words_behind() {
    let dir = folder("scrub");
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let launch = w.project("Spring launch");
    let member = w.member();
    let (sent, removed) = (w.thread(None, "Sent"), w.thread(None, "Removed"));
    let secret = |target: String| ComposerDraftPut { pastes: vec![DraftPaste { id: "p".into(), text: "quokka-paste".into(), at: 1 }], ..draft(target, "quokka-words", 1) };
    for target in [sent.to_string(), removed.to_string(), "new:home".into(), format!("new:{launch}")] {
        w.ok(member.clone(), put(secret(target)));
    }
    w.ok(member.clone(), say(&sent, "Sent", from_draft(&sent, 1)));
    w.ok(member.clone(), Command::ThreadRemove(serde_json::from_value(serde_json::json!({ "thread": removed })).unwrap()));
    assert_eq!(drafts(&w).len(), 2, "the removed thread's went with it");
    w.ok(member.clone(), clear("new:home", None));
    w.ok(member, put(draft(format!("new:{launch}"), "", 2)));
    assert!(drafts(&w).is_empty());
    drop(w);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let (markers, left): (i64, i64) = conn.query_row("SELECT COUNT(*), COALESCE(SUM(instr(body, 'quokka') > 0), 0) FROM r_composer_draft WHERE gone = 1", [], |row| Ok((row.get(0)?, row.get(1)?))).unwrap();
    assert_eq!((markers, left), (4, 0));
    let told: i64 = conn.query_row("SELECT COUNT(*) FROM events WHERE instr(detail, 'quokka') > 0", [], |row| row.get(0)).unwrap();
    assert_eq!(told, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A thread with a draft on another screen is settled neither by itself nor
/// by Settle idle threads, until the draft goes.
#[test]
fn a_thread_with_a_draft_is_never_settled_by_itself() {
    let mut w = World::new();
    let member = w.member();
    let (drafted, plain) = (w.thread(None, "Drafted"), w.thread(None, "Plain"));
    let state = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().state;
    w.ok(member.clone(), put(draft(&drafted, "Not yet", 1)));
    // A draft of a new thread holds none.
    w.ok(member.clone(), put(draft("new:home", "A new one", 1)));
    let idle = Command::ThreadsSettleIdle(ThreadsSettleIdle { project: None, exclude: Vec::new() });
    let settled = w.ok(member.clone(), idle.clone());
    assert!(matches!(&settled.output, Output::ThreadsSettled { threads, .. } if *threads == [plain.clone()]), "{:?}", settled.output);

    w.ok(member.clone(), Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms: Some(HOUR) }));
    w.pass(3 * HOUR);
    w.tick();
    assert_ne!(state(&w, &drafted), ThreadState::Archived, "held while the draft waits");
    w.ok(member, clear(&drafted, None));
    w.pass(pill_record::DEFAULT_AUTO_SETTLE_SWEEP_MS + 1_000);
    w.tick();
    assert_eq!(state(&w, &drafted), ThreadState::Archived);
}

// ------------------------------------------------------ a contact's thread

/// A trusted contact's conversation on a line.
fn contacts_talk(w: &mut World) -> ThreadId {
    const LINE: &str = "dev.pill.sendblue";
    let at = |address: &str| ChannelAddress { kind: "phone".into(), address: address.into() };
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: LINE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{LINE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    let line = ChannelAdd { name: "imessage".into(), plugin: Some(LINE.into()), assistant: true, member_address: Some(at("+15550100")), own_address: Some(at("+15550999")), ..ChannelAdd::default() };
    w.ok(w.member(), Command::ChannelAdd(line));
    let place = w.place("Guests", 2);
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", at("+15550111"), "hi", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.state == RequestState::Waiting).unwrap().id;
    let approve = ContactApprove { request, access: AccessChoice::preset(Tier::Trusted), runs_at: Some(RunsAt::Place(place)), name: Some("Tara".into()), contact: None, confirm_preapproval: false, messages: Vec::new(), change_access: false };
    let tara: ContactId = made(&w.ok(w.member(), Command::AssistantContactApprove(approve)));
    let theirs = |t: &Thread| matches!(&t.origin, ThreadOrigin::Channel { contact, .. } if *contact == tara) || t.assistant.as_ref().is_some_and(|tag| tag.contact_id == tara);
    w.store.all::<Thread>().unwrap().into_iter().find(theirs).expect("their conversation").id
}
