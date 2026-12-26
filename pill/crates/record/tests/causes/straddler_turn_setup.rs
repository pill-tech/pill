//! A straddler (a thread with a parent whose reach crosses a sealed wall)
//! sees no project's work, its own included: what a turn starts with of
//! its own project is held back at the record too. Its wiki index
//! (`SqliteStore::wiki_turn_index`, which takes the thread), its `rules`
//! page (`SqliteStore::wiki_rules_inline`) and its memory note
//! (`SqliteStore::memory_note`) read as none, whichever side of the
//! wall its own project is on. Every thread that does not straddle (an
//! open root, a sealed root, and a helper wholly on one side) is told them
//! as before.
//!
//! `itm_01M9ZC7KDK3QRQ2XV2MZM076YS` (the residual of
//! `itm_01M9JS3MPA0CBFB9VS4W6P2QGB`).
//!
//! Run with `cargo test -p pill-record --test causes straddler_turn_setup::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

/// A sealed compartment holding `project`.
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

/// A helper of `root`, started by the member, in `project`.
fn helper_of(w: &mut World, root: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A project with a wiki page and memory filters, so a thread of it that
/// sees its own project is told both.
fn with_insides(w: &mut World, project: &ProjectId) {
    w.ok(
        w.member(),
        Command::WikiWrite(WikiWrite {
            project: Some(project.clone()),
            slug: "architecture".into(),
            title: Some("Architecture".into()),
            summary: Some("How the parts fit".into()),
            body: "The hub and its nodes.".into(),
            ..Default::default()
        }),
    );
    w.ok(w.member(), Command::ProjectSetMemoryFilters(ProjectSetMemoryFilters { project: project.clone(), default_excluded: Some(true), interests: None }));
}

struct Cast {
    /// Straddlers: (a) a sealed project's helper under an open root, (b) an
    /// open project's helper under a sealed root.
    straddlers: Vec<(&'static str, ThreadId)>,
    /// Threads that see their own project: an open root, a sealed root, and
    /// helpers wholly on one side of the wall (not roots, so the reach walk
    /// answers `false` rather than short-circuiting).
    controls: Vec<(&'static str, ThreadId)>,
}

fn cast(w: &mut World) -> Cast {
    let client_a = w.project("Client A");
    seal(w, &client_a);
    let launch = w.project("Spring launch");
    with_insides(w, &client_a);
    with_insides(w, &launch);
    let open_root = w.thread(Some(&launch), "Print run");
    let sealed_root = w.thread(Some(&client_a), "Clause review");
    let sealed_under_open = helper_of(w, &open_root, &client_a, "Client A, from the print run");
    let open_under_sealed = helper_of(w, &sealed_root, &launch, "Spring launch, from Client A");
    let open_under_open = helper_of(w, &open_root, &launch, "Proofs, from the print run");
    let sealed_under_sealed = helper_of(w, &sealed_root, &client_a, "Redlines, from the clause review");
    Cast {
        straddlers: vec![("(a) sealed project's helper under an open root", sealed_under_open), ("(b) open project's helper under a sealed root", open_under_sealed)],
        controls: vec![
            ("open root", open_root),
            ("sealed root", sealed_root),
            ("open helper under an open root", open_under_open),
            ("sealed helper under a sealed root", sealed_under_sealed),
        ],
    }
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A straddler is told no wiki index, no rules page and no memory note of
/// its own project; every thread that does not straddle is told them all.
#[test]
fn a_straddler_is_told_no_wiki_index_nor_memory_note_of_its_own_project() {
    let mut w = World::new();
    let cast = cast(&mut w);
    for (who, thread) in &cast.straddlers {
        let row = row(&w, thread);
        assert!(w.store.straddles(&row).unwrap(), "{who}: the premise, it straddles");
        assert_eq!(w.store.wiki_turn_index(&row, w.now).unwrap(), None, "{who}: no wiki index");
        assert_eq!(w.store.wiki_rules_inline(&row).unwrap(), None, "{who}: no rules page");
        assert_eq!(w.store.memory_note(thread).unwrap(), None, "{who}: no memory note");
    }
    for (who, thread) in &cast.controls {
        let row = row(&w, thread);
        assert!(!w.store.straddles(&row).unwrap(), "{who}: the premise, it does not straddle");
        let index = w.store.wiki_turn_index(&row, w.now).unwrap().unwrap_or_else(|| panic!("{who}: its own project's wiki index"));
        assert!(index.contains("- architecture ["), "{who}: {index}");
        let rules = w.store.wiki_rules_inline(&row).unwrap().unwrap_or_else(|| panic!("{who}: its own project's rules page"));
        assert!(rules.body.contains(WIKI_RULES_ASK_BEFORE), "{who}: {rules:?}");
        let note = w.store.memory_note(thread).unwrap().unwrap_or_else(|| panic!("{who}: its own project's memory note"));
        assert!(note.contains("filtered out of other projects' memory by default"), "{who}: {note}");
    }
}

/// A thread outside projects has no project's index to be told.
#[test]
fn a_thread_outside_projects_is_told_no_wiki_index() {
    let mut w = World::new();
    let loose = w.thread(None, "Loose");
    assert_eq!(w.store.wiki_turn_index(&row(&w, &loose), w.now).unwrap(), None);
    assert_eq!(w.store.wiki_rules_inline(&row(&w, &loose)).unwrap(), None);
}
