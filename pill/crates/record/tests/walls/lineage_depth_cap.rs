//! A thread's lineage stays within `ROOT_DEPTH` parents (#7831 L4).
//!
//! Every walk up a lineage stops `ROOT_DEPTH` parents up: `reaching_of`
//! (and so `wall_of`, `sees_thread`, whose work a thread is and the
//! setting guard), and the sweeps of the threads under one when a thread
//! moves or a project is sealed (`reach::parents`). A project-less helper
//! more than `ROOT_DEPTH` deep under a sealed root would have that wall
//! above every one of those walks. So:
//!
//! - no thread is started past `ROOT_DEPTH` parents, by the member, by a
//!   thread under itself, as a helper its harness asks for, or as the
//!   member's fork of one (`thread.fork`, its source's child): a thread
//!   exactly `ROOT_DEPTH` deep is started, one deeper is refused. Chains of
//!   hand-offs are what nest that deep by threads' own doing: a helper more
//!   than `HELPER_WALK_LIMIT` helpers deep already only reads, and starts
//!   no thread that writes, but a hand-off starts a fresh helper walk;
//! - one an older or damaged record holds deeper still fails closed: its
//!   root is unseen, so it is read across a wall (`Wall::Straddle`), sees
//!   no thread and is seen by none, the sealed root's own included.
//!
//! `itm_01M9K4VPQAKYM3WQFR3F5FWEEG` (`#7831` L4).
//!
//! Run with `cargo test -p pill-record --test walls lineage_depth_cap::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::ThreadsIndexArgs;
use pill_proto::*;
use std::path::PathBuf;

const TOO_DEEP: &str = "parents below its root";

/// The rows a reach reads, from the store as it is now.
struct Look<'a>(&'a World);

impl ReachLookup for Look<'_> {
    type Error = std::convert::Infallible;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
        Ok(self.0.store.find::<Thread>(id.as_str()).unwrap())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
        Ok(self.0.store.find::<Project>(id.as_str()).unwrap())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
        Ok(self.0.store.find::<Compartment>(id.as_str()).unwrap())
    }
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap_or_else(|| panic!("{thread} is there"))
}

fn depth(w: &World, thread: &ThreadId) -> Option<usize> {
    lineage_depth(&row(w, thread), &Look(w)).unwrap()
}

fn wall(w: &World, thread: &ThreadId) -> Wall {
    wall_of(&reaching_of(&row(w, thread), &Look(w)).unwrap())
}

fn threads(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

/// A project sealed in a compartment of its own.
fn sealed(w: &mut World, name: &str) -> (ProjectId, CompartmentId) {
    let project = w.project(name);
    let vault: CompartmentId = made(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name} vault"), sealed: true }),
    ));
    w.ok(
        w.member(),
        Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }),
    );
    (project, vault)
}

/// A project-less thread under `parent`, as `parent_as`.
fn as_of(parent: &ThreadId, parent_as: ParentAs, title: &str) -> Command {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    create.origin = Some(ThreadOrigin::Thread { thread: parent.clone() });
    Command::ThreadCreate(create)
}

/// A project-less thread under `parent`, as a helper of it.
fn under(parent: &ThreadId, title: &str) -> Command {
    as_of(parent, ParentAs::Helper, title)
}

/// `hops` project-less threads, each under the one before as `parent_as`,
/// the first under `root`, each started by the member: `chain[d - 1]` is
/// `d` parents deep.
fn chain(w: &mut World, root: &ThreadId, hops: usize, parent_as: ParentAs, label: &str) -> Vec<ThreadId> {
    let mut out: Vec<ThreadId> = Vec::with_capacity(hops);
    for d in 1..=hops {
        let parent = out.last().unwrap_or(root).clone();
        out.push(made(&w.ok(w.member(), as_of(&parent, parent_as, &format!("{label} {d}")))));
    }
    out
}

/// Registers `thread`, so the threads index (which reads registrations
/// alone) has it to list or hold back.
fn register(w: &mut World, thread: &ThreadId, title: &str) {
    w.ok(
        w.member(),
        Command::ThreadRegister(ThreadRegister {
            thread: Some(thread.clone()),
            title: title.into(),
            short_desc: format!("{title}, kept past the walk."),
            focus_paths: Some(Vec::new()),
            lineage_note: None,
            reason: None,
            expect_revision: None,
        }),
    );
}

fn index_lists(w: &World, by: &Actor, thread: &ThreadId) -> bool {
    let args = ThreadsIndexArgs { all_projects: true, limit: 200, ..ThreadsIndexArgs::default() };
    let index = w.store.threads_index(by, &args, w.now).unwrap_or_else(|why| panic!("{by:?}'s index: {why}"));
    index.threads.iter().any(|e| &e.thread == thread)
}

fn too_deep(rejected: &Rejected, what: &str) {
    assert!(rejected.to_string().contains(TOO_DEEP), "{what}: refused for its depth, not another reason: {rejected} ({rejected:?})");
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn helper_of(parent: &ThreadId) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: None,
        parent: parent.clone(),
        title: "Look it up".into(),
        role: None,
        role_name: None,
        harness: None,
        model: None,
        item: None,
        no_queue: false,
        wait_mode: None,
        caller_in_vm: None,
        caller_node: None,
    })
}

/// Under a sealed project's thread, a project-less hand-off `ROOT_DEPTH`
/// deep is started and is wholly inside the vault. Under it nothing more
/// is started, by the member naming it as the parent or by the thread
/// starting a helper or a hand-off under itself; nor is anything started
/// under one `ROOT_DEPTH - 1` deep twice over, only once.
#[test]
fn no_thread_is_started_past_root_depth_under_a_sealed_root() {
    let mut w = World::new();
    let (vault_project, vault) = sealed(&mut w, "Ledger");
    let root = w.thread(Some(&vault_project), "Ledger root");
    let helpers = chain(&mut w, &root, ROOT_DEPTH, ParentAs::Handoff, "Ledger hand-off");
    let leaf = helpers.last().unwrap().clone();
    assert_eq!(depth(&w, &leaf), Some(ROOT_DEPTH), "the premise: exactly ROOT_DEPTH parents deep");
    assert_eq!(row(&w, &leaf).project, None, "the premise: outside every project");
    assert_eq!(wall(&w, &leaf), Wall::Sealed(vault.clone()), "ROOT_DEPTH deep, its sealed root is seen");

    let before = threads(&w);
    let by_member = w.refused(w.member(), under(&leaf, "One too deep"));
    too_deep(&by_member, "the member, under a thread ROOT_DEPTH deep");
    let by_itself = w.refused(World::agent(&leaf), under(&leaf, "One too deep"));
    too_deep(&by_itself, "a helper of the thread ROOT_DEPTH deep, by itself");
    let bare = {
        let mut create = new_thread(None, "One too deep");
        create.parent = Some(ThreadParent { thread: leaf.clone(), parent_as: ParentAs::Handoff });
        Command::ThreadCreate(create)
    };
    too_deep(&w.refused(World::agent(&leaf), bare), "a hand-off of the thread ROOT_DEPTH deep, by itself");
    assert_eq!(threads(&w), before, "nothing was started past ROOT_DEPTH");

    // One parent shallower: its helper is started, ROOT_DEPTH deep, and is
    // inside the vault too.
    let sibling: ThreadId = made(&w.ok(w.member(), under(&helpers[ROOT_DEPTH - 2], "Sibling")));
    assert_eq!(depth(&w, &sibling), Some(ROOT_DEPTH));
    assert_eq!(wall(&w, &sibling), Wall::Sealed(vault));
    too_deep(&w.refused(w.member(), under(&sibling, "Under the sibling")), "under the sibling");
}

/// A helper the harness asks for is held to the same depth: under a
/// running thread `ROOT_DEPTH` deep it is refused, under one a parent
/// shallower it is started.
#[test]
fn a_helper_is_never_started_past_root_depth() {
    let mut w = World::new();
    w.place("The office machine", 4);
    let root = w.thread(None, "Errand root");
    let helpers = chain(&mut w, &root, ROOT_DEPTH, ParentAs::Handoff, "Errand");
    let (shallower, leaf) = (helpers[ROOT_DEPTH - 2].clone(), helpers[ROOT_DEPTH - 1].clone());
    for thread in [&shallower, &leaf] {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started, "the premise: {thread} runs");
    }
    let before = threads(&w);
    let refused = w.hub(helper_of(&leaf)).expect_err("no helper past ROOT_DEPTH");
    too_deep(&refused, "a helper of a thread ROOT_DEPTH deep");
    assert_eq!(threads(&w), before, "no helper was made");

    let helper: ThreadId = made(&w.hub(helper_of(&shallower)).expect("a helper ROOT_DEPTH deep is started"));
    assert_eq!(depth(&w, &helper), Some(ROOT_DEPTH));
    assert_eq!(row(&w, &helper).parent.map(|p| p.thread), Some(shallower));
}

fn fork_of(source: &ThreadId) -> Command {
    Command::ThreadFork(ThreadFork { thread: source.clone(), upto: None, version: None, title: None, id: None, copied: None })
}

/// The member's fork is its source's child, so it is held to the same
/// depth: a project-less thread `ROOT_DEPTH` deep under a sealed root is
/// not forked, where its fork's root and wall would be unseen; one a
/// parent shallower is, its fork still wholly inside the vault, and that
/// fork is not forked in turn.
#[test]
fn a_fork_is_never_made_past_root_depth() {
    let mut w = World::new();
    let (vault_project, vault) = sealed(&mut w, "Ledger");
    let root = w.thread(Some(&vault_project), "Ledger root");
    let steps = chain(&mut w, &root, ROOT_DEPTH, ParentAs::Handoff, "Ledger hand-off");
    let (shallower, leaf) = (&steps[ROOT_DEPTH - 2], &steps[ROOT_DEPTH - 1]);
    assert_eq!(depth(&w, leaf), Some(ROOT_DEPTH), "the premise: exactly ROOT_DEPTH parents deep");

    let before = threads(&w);
    too_deep(&w.refused(w.member(), fork_of(leaf)), "a fork of a thread ROOT_DEPTH deep");
    assert_eq!(threads(&w), before, "a refused fork left a row");

    let fork: ThreadId = made(&w.ok(w.member(), fork_of(shallower)));
    let made_as = row(&w, &fork).parent.expect("a fork is its source's child");
    assert_eq!((&made_as.thread, made_as.parent_as), (shallower, ParentAs::Fork));
    assert_eq!(depth(&w, &fork), Some(ROOT_DEPTH));
    assert_eq!(wall(&w, &fork), Wall::Sealed(vault), "ROOT_DEPTH deep, its sealed root is seen");
    too_deep(&w.refused(w.member(), fork_of(&fork)), "a fork of the fork");
    assert_eq!(threads(&w), before + 1, "only the fork that fits was made");
}

/// A store on disk, so its rows can be changed as an older or damaged
/// record may hold them.
fn on_disk(label: &str) -> (World, PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-lineage-depth-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// Makes `parent` the parent (and the origin) of `thread` in the rows
/// themselves, past any check a command makes.
fn link(w: &World, path: &PathBuf, thread: &ThreadId, parent: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let parent_json = serde_json::to_string(&ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper }).unwrap();
    let origin_json = serde_json::to_string(&ThreadOrigin::Thread { thread: parent.clone() }).unwrap();
    let changed = raw
        .execute(
            "UPDATE r_thread SET body = json_set(body, '$.parent', json(?1), '$.origin', json(?2)) WHERE id = ?3",
            [parent_json.as_str(), origin_json.as_str(), thread.as_str()],
        )
        .unwrap();
    assert_eq!(changed, 1, "{thread} reparented");
    drop(raw);
    assert_eq!(row(w, thread).parent.map(|p| p.thread), Some(parent.clone()), "the premise: {thread}'s parent is {parent}");
}

/// A project-less helper an older record holds `ROOT_DEPTH + 1` parents
/// deep under a sealed root (and one deeper under it) never escapes the
/// wall: its root is unseen, so it is across a wall, sees none of the
/// open project's worker, a Home thread or the sealed root, and none of
/// them sees it, nor lists it in the threads index (which the member's
/// does, registered); nothing more is started under it. The helper `ROOT_DEPTH` deep above it stays inside
/// the vault, seen by the root alone.
#[test]
fn a_helper_an_older_record_holds_past_root_depth_fails_closed() {
    let (mut w, path) = on_disk("older");
    let (vault_project, vault) = sealed(&mut w, "Ledger");
    let root = w.thread(Some(&vault_project), "Ledger root");
    let open = w.project("Spring launch");
    let worker = w.thread(Some(&open), "Print run");
    let home = w.thread(None, "Setting up");
    let helpers = chain(&mut w, &root, ROOT_DEPTH, ParentAs::Helper, "Ledger helper");
    let leaf = helpers.last().unwrap().clone();
    let deep: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Older helper"))));
    link(&w, &path, &deep, &leaf);
    let deeper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(new_thread(None, "Older helper's helper"))));
    link(&w, &path, &deeper, &deep);
    register(&mut w, &deep, "Older helper");
    register(&mut w, &deeper, "Older helper's helper");

    assert_eq!(wall(&w, &leaf), Wall::Sealed(vault.clone()), "ROOT_DEPTH deep: inside the vault");
    for (thread, what) in [(&deep, "ROOT_DEPTH + 1 deep"), (&deeper, "ROOT_DEPTH + 2 deep")] {
        assert_eq!(row(&w, thread).project, None, "{what}: the premise: outside every project");
        assert_eq!(depth(&w, thread), None, "{what}: its root is past the walk");
        let reaching = reaching_of(&row(&w, thread), &Look(&w)).unwrap();
        assert!(reaching.sealed() && !reaching.covers(&Reach::everywhere()), "{what}: nothing reaches it: {reaching:?}");
        assert_eq!(wall(&w, thread), Wall::Straddle, "{what}: never open, never in the vault");
        // The positive control: registered, the member's index lists it,
        // so the index holding it back from the others can fail.
        assert!(index_lists(&w, &w.member(), thread), "{what}: the premise: the member's index lists it");
        for other in [&worker, &home, &root, &leaf] {
            assert!(w.store.sees_thread_ids(&World::agent(other), std::slice::from_ref(thread)).unwrap().is_empty(), "{what}: {other} sees it");
            assert!(!index_lists(&w, &World::agent(other), thread), "{what}: {other}'s index lists it");
        }
        let seen = w.store.sees_thread_ids(&World::agent(thread), &[worker.clone(), home.clone(), root.clone(), leaf.clone()]).unwrap();
        assert!(seen.is_empty(), "{what}: it sees {seen:?}");
        too_deep(&w.refused(w.member(), under(thread, "Further still")), &format!("{what}: under it"));
        too_deep(&w.refused(w.member(), fork_of(thread)), &format!("{what}: a fork of it"));
    }
    // The boundary: ROOT_DEPTH deep is seen by the vault's root, never by
    // open work.
    assert!(w.store.sees_thread_ids(&World::agent(&root), std::slice::from_ref(&leaf)).unwrap().contains(&leaf), "the root sees its helper ROOT_DEPTH deep");
    for other in [&worker, &home] {
        assert!(w.store.sees_thread_ids(&World::agent(other), std::slice::from_ref(&leaf)).unwrap().is_empty(), "{other} sees into the vault");
    }
}
