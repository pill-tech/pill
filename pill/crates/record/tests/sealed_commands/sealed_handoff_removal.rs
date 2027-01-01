//! Removing a thread takes its helpers with it and leaves a thread handed
//! off from it standing alone, with no parent. A thread outside projects is
//! its nearest parent's work, so a handoff a sealed thread's helper starts
//! outside projects is the sealed compartment's work only through its
//! parent: left standing alone it would be open work, its transcript,
//! notices, pages and items with it. Such a handoff is removed with the
//! thread instead; one that stays sealed by a project of its own, and one
//! of open work, are kept as before.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_handoff_removal::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn row(w: &World, thread: &ThreadId) -> Option<Thread> {
    w.store.find::<Thread>(thread.as_str()).unwrap()
}

/// The record's rows, for `reaching_of`.
struct Rows<'a>(&'a World);

impl ReachLookup for Rows<'_> {
    type Error = std::convert::Infallible;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
        Ok(self.0.store.find(id.as_str()).unwrap())
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
        Ok(self.0.store.find(id.as_str()).unwrap())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
        Ok(self.0.store.find(id.as_str()).unwrap())
    }
}

fn sealed_compartments(w: &World, thread: &ThreadId) -> Vec<CompartmentId> {
    let thread = row(w, thread).expect("the thread is there");
    let Ok(reaching) = reaching_of(&thread, &Rows(w));
    sealed_in(&reaching).into_iter().collect()
}

fn under(w: &mut World, by: Actor, parent: &ThreadId, parent_as: ParentAs, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    made(&w.ok(by, Command::ThreadCreate(create)))
}

fn remove(thread: &ThreadId) -> Command {
    Command::ThreadRemove(OnThread { thread: thread.clone() }.into())
}

struct Work {
    sealed: CompartmentId,
    vault: ProjectId,
    launch: ProjectId,
    /// A thread of the sealed project.
    audit: ThreadId,
    /// Audit's helper outside projects.
    dig: ThreadId,
    /// What Dig handed off, outside projects: sealed only through Dig.
    carry: ThreadId,
    /// What Carry handed off in turn, outside projects.
    carry_on: ThreadId,
    /// Carry's helper, outside projects.
    fetch: ThreadId,
    /// What Audit handed off in its own sealed project.
    next: ThreadId,
    /// Open work outside projects, and what it handed off.
    home: ThreadId,
    errand: ThreadId,
}

fn work(w: &mut World) -> Work {
    let vault = w.project("Vault");
    let sealed: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Sealed", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": vault, "compartment": sealed })));
    let launch = w.project("Spring launch");
    let audit = w.thread(Some(&vault), "Audit");
    let dig = under(w, w.member(), &audit, ParentAs::Helper, None, "Dig");
    // The sealed helper hands off under itself, outside projects, as any
    // thread may: `create_thread` checks only that the parent is the caller.
    let carry = under(w, World::agent(&dig), &dig, ParentAs::Handoff, None, "Carry");
    let carry_on = under(w, World::agent(&carry), &carry, ParentAs::Handoff, None, "Carry on");
    let fetch = under(w, World::agent(&carry), &carry, ParentAs::Helper, None, "Fetch");
    let next = under(w, World::agent(&audit), &audit, ParentAs::Handoff, Some(&vault), "Next");
    let home = w.thread(None, "Home");
    let errand = under(w, World::agent(&home), &home, ParentAs::Handoff, None, "Errand");

    // The premise: Carry and Carry on are outside projects, and sealed only
    // through Dig and Audit.
    for (name, id) in [("Carry", &carry), ("Carry on", &carry_on)] {
        let t = row(w, id).unwrap();
        assert_eq!(t.project, None, "{name} is outside projects");
        assert_eq!(sealed_compartments(w, id), vec![sealed.clone()], "{name} is the sealed compartment's work");
    }
    assert_eq!(row(w, &dig).unwrap().project, None, "Dig is outside projects");
    assert_eq!(sealed_compartments(w, &next), vec![sealed.clone()]);
    assert!(sealed_compartments(w, &errand).is_empty());
    Work { sealed, vault, launch, audit, dig, carry, carry_on, fetch, next, home, errand }
}

/// `#5282` Note 1: the member removes the sealed thread. Its helper goes,
/// and with it the handoff the helper started outside projects (and that
/// handoff's own), which would otherwise stand alone as open work. Audit's
/// handoff in the sealed project stays, still sealed.
#[test]
fn removing_a_sealed_thread_never_leaves_its_work_outside_projects_open() {
    let mut w = World::new();
    let Work { sealed, vault, audit, dig, carry, carry_on, fetch, next, home, errand, .. } = work(&mut w);

    let removed = w.ok(w.member(), remove(&audit));
    for (name, gone) in [("Audit", &audit), ("Dig", &dig), ("Carry", &carry), ("Carry on", &carry_on), ("Fetch", &fetch)] {
        assert!(row(&w, gone).is_none(), "{name} is still there once the sealed thread is removed");
    }
    let said = events_of(&removed.events, EventKind::ThreadRemoved);
    assert_eq!(said.len(), 5, "Audit, its helper, the two handoffs under it and Carry's helper: {said:?}");
    let why = |id: &ThreadId| {
        said.iter()
            .find(|e| e.row.id == id.as_str())
            .and_then(|e| e.detail["why"].as_str())
            .unwrap_or_else(|| panic!("no removal of {id}"))
            .to_owned()
    };
    assert_eq!(why(&carry), "the sealed work it was handed off from was removed");
    assert_eq!(why(&carry_on), "the sealed work it was handed off from was removed");
    // A helper of the removed handoff goes with it, as any helper does.
    assert_eq!(why(&fetch), "the thread that started it was removed");

    // Audit's own handoff, in the sealed project, stays, standing alone and
    // still sealed.
    let kept = row(&w, &next).expect("a handoff in a sealed project of its own stays");
    assert_eq!(kept.parent, None);
    assert_eq!(kept.project, Some(vault));
    assert_eq!(sealed_compartments(&w, &next), vec![sealed]);
    // Open work is untouched.
    assert!(row(&w, &home).is_some());
    assert_eq!(row(&w, &errand).unwrap().parent.map(|p| p.thread), Some(home));
}

/// The same when the member removes only the sealed thread's helper: what
/// it handed off outside projects goes with it, and nothing of the sealed
/// project does.
#[test]
fn removing_a_sealed_helper_takes_what_it_handed_off_outside_projects() {
    let mut w = World::new();
    let Work { audit, dig, carry, carry_on, fetch, next, .. } = work(&mut w);

    let removed = w.ok(w.member(), remove(&dig));
    assert_eq!(events_of(&removed.events, EventKind::ThreadRemoved).len(), 4, "Dig, Carry, Carry on and Fetch");
    for (name, gone) in [("Dig", &dig), ("Carry", &carry), ("Carry on", &carry_on), ("Fetch", &fetch)] {
        assert!(row(&w, gone).is_none(), "{name} is still there once the sealed helper is removed");
    }
    assert!(row(&w, &audit).is_some());
    assert_eq!(row(&w, &next).unwrap().parent.map(|p| p.thread), Some(audit));
}

/// What stays as before: a thread handed off from open work. A handoff the
/// member starts under a sealed thread into an open project straddles: alone
/// it would be open work, so it goes with the sealed thread.
#[test]
fn a_handoff_of_open_work_stays_as_its_own() {
    let mut w = World::new();
    let Work { audit, launch, home, errand, .. } = work(&mut w);
    let member = w.member();
    let bridge = under(&mut w, member, &audit, ParentAs::Handoff, Some(&launch), "Bridge");
    assert!(!sealed_compartments(&w, &bridge).is_empty(), "the premise: the bridge works under the sealed thread");

    w.ok(w.member(), remove(&home));
    let kept = row(&w, &errand).expect("a thread handed off from open work stays");
    assert_eq!(kept.parent, None);
    assert!(sealed_compartments(&w, &errand).is_empty());

    w.ok(w.member(), remove(&audit));
    assert!(row(&w, &bridge).is_none(), "a handoff under sealed work is open work once it stands alone in an open project");
}

/// `#5844` P2-1: a handoff is kept or removed by compartment, never by
/// project. One the member starts under Audit in a project of a second
/// sealed compartment works in both; alone it would leave Audit's, so it
/// goes. One in another project of Audit's own compartment stays, still
/// sealed in it.
#[test]
fn a_handoff_into_another_sealed_compartment_goes_and_one_inside_its_own_stays() {
    let mut w = World::new();
    let Work { sealed, audit, .. } = work(&mut w);
    let ledger = w.project("Ledger");
    let other: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Other", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": ledger, "compartment": other })));
    let annex = w.project("Annex");
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": annex, "compartment": sealed })));
    let member = w.member();
    let cross = under(&mut w, member.clone(), &audit, ParentAs::Handoff, Some(&ledger), "Cross");
    let wing = under(&mut w, member, &audit, ParentAs::Handoff, Some(&annex), "Wing");

    // The premise: Cross works in both sealed compartments, Wing in Audit's
    // alone, from a project other than Audit's.
    let mut both = vec![sealed.clone(), other.clone()];
    both.sort();
    assert_eq!(sealed_compartments(&w, &cross), both, "Cross works in both sealed compartments");
    assert_eq!(sealed_compartments(&w, &wing), vec![sealed.clone()], "Wing works in Audit's compartment alone");
    assert_ne!(row(&w, &wing).unwrap().project, row(&w, &audit).unwrap().project, "Wing is in another project than Audit's");

    let removed = w.ok(w.member(), remove(&audit));
    let said = events_of(&removed.events, EventKind::ThreadRemoved);
    let why = said
        .iter()
        .find(|e| e.row.id == cross.as_str())
        .and_then(|e| e.detail["why"].as_str())
        .unwrap_or_else(|| panic!("Cross is not removed: {said:?}"));
    assert_eq!(why, "the sealed work it was handed off from was removed");
    assert!(row(&w, &cross).is_none(), "a handoff that would leave a sealed compartment it works in stays");
    assert!(said.iter().all(|e| e.row.id != wing.as_str()), "Wing is removed: {said:?}");
    let kept = row(&w, &wing).expect("a handoff inside its own sealed compartment stays");
    assert_eq!(kept.parent, None);
    assert_eq!(kept.project, Some(annex));
    assert_eq!(sealed_compartments(&w, &wing), vec![sealed]);
}

// ------------------------------------- `#12889` P2-1: an unknown wall goes

const GHOST: &str = "thr_01JD0000000000000000000000";

/// Why a handoff on an unknown wall goes with its parent: never called
/// sealed, since an open chain that is only too deep or broken is not.
const SEALED_GONE: &str = "the sealed work it was handed off from was removed";
const UNKNOWN_WALL_GONE: &str = "the thread it was handed off from was removed, and its wall could not be told";

/// A record's folder, removed once the test is done with it, however it
/// ends.
struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world on a file, so a test can write rows as an older or damaged
/// record may hold them, past any check a command makes. Its folder goes
/// when the `Scratch` does: bind it first, so it is dropped after the world
/// has let go of the record (Windows removes no open file).
fn on_file(label: &str) -> (Scratch, World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-sealed-handoff-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let world = World::with(pill_record::SqliteStore::open(&path).unwrap());
    (Scratch(dir), world, path)
}

/// Makes `parent` (a thread or a ghost's id) the parent of `thread`, as
/// `parent_as`, in the rows themselves.
fn link(w: &World, record: &std::path::Path, thread: &ThreadId, parent: &str, parent_as: ParentAs) {
    let raw = rusqlite::Connection::open(record).unwrap();
    let parent_id = ThreadId::parse(parent).unwrap();
    let parent_json = serde_json::to_string(&ThreadParent { thread: parent_id.clone(), parent_as }).unwrap();
    let changed = raw
        .execute("UPDATE r_thread SET body = json_set(body, '$.parent', json(?1)) WHERE id = ?2", [parent_json.as_str(), thread.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "{thread} linked under {parent}");
    drop(raw);
    assert_eq!(row(w, thread).unwrap().parent.map(|p| p.thread), Some(parent_id), "the premise: {thread} is under {parent}");
}

/// `hops` threads outside projects, each the parent of the next, the first
/// under `root`, linked in the rows: the last of them, `hops` below `root`.
fn linked_chain(w: &mut World, record: &std::path::Path, root: &ThreadId, hops: usize) -> ThreadId {
    let mut parent = root.clone();
    for depth in 1..=hops {
        let thread = w.thread(None, &format!("Step {depth}"));
        link(w, record, &thread, parent.as_str(), ParentAs::Helper);
        parent = thread;
    }
    parent
}

fn reaching_now(w: &World, thread: &ThreadId) -> Reaching {
    let Ok(reaching) = reaching_of(&row(w, thread).expect("the thread is there"), &Rows(w));
    reaching
}

/// `thread` was removed with its parent in `removed`, for `reason`.
fn removed_for(removed: &Applied, thread: &ThreadId, reason: &str, what: &str) {
    let said = events_of(&removed.events, EventKind::ThreadRemoved);
    let why = said
        .iter()
        .find(|e| e.row.id == thread.as_str())
        .and_then(|e| e.detail["why"].as_str())
        .unwrap_or_else(|| panic!("{what}: not removed with its parent: {said:?}"));
    assert_eq!(why, reason, "{what}");
}

/// A handoff outside projects more than `ROOT_DEPTH` parents below a
/// sealed thread, as an older record may hold it: `reaching_of` never finds
/// its root, so its work is on an unknown wall (sealed in no compartment
/// `sealed_in` names). Its whole lineage is walked on removal
/// (`run::sealed_through_lineage`): it is the sealed compartment's work, so
/// removing its parent removes it too, as sealed work, never leaving it
/// standing alone as open work.
#[test]
fn a_handoff_past_root_depth_under_a_sealed_thread_is_removed_never_left_open() {
    let (_scratch, mut w, record) = on_file("deep-open");
    let Work { audit, .. } = work(&mut w);
    let last = linked_chain(&mut w, &record, &audit, ROOT_DEPTH + 1);
    let carry = w.thread(None, "Carry far");
    link(&w, &record, &carry, last.as_str(), ParentAs::Handoff);
    let now = reaching_now(&w, &carry);
    assert!(sealed_in(&now).is_empty() && unknown_wall(&now) && !is_open(&now), "the premise: on an unknown wall, though sealed_in names none");

    let removed = w.ok(w.member(), remove(&last));
    assert!(row(&w, &carry).is_none(), "a handoff on an unknown wall stood alone as open work");
    removed_for(&removed, &carry, SEALED_GONE, "Carry far");
}

/// A handoff in a sealed project of its own whose chain of parents is
/// broken (one hard-deleted): which other wall it works behind is not
/// known, so it is not kept as its own project's alone once its parent
/// goes; it goes too, its wall said to be unknown, never called sealed.
/// One whose chain is whole but runs past `ROOT_DEPTH` is weighed by its
/// whole lineage (`run::sealed_through_lineage`): every compartment in it
/// is its own project's, so it stays, standing alone, still sealed.
#[test]
fn a_sealed_projects_handoff_under_a_missing_chain_goes_and_one_past_root_depth_is_weighed() {
    let (_scratch, mut w, record) = on_file("deep-sealed");
    let Work { sealed, vault, audit, .. } = work(&mut w);
    // Broken: its parent's own parent is not there.
    let middle = w.thread(None, "Middle");
    link(&w, &record, &middle, GHOST, ParentAs::Helper);
    let lost = w.thread(Some(&vault), "Lost");
    link(&w, &record, &lost, middle.as_str(), ParentAs::Handoff);
    // Too deep: past `ROOT_DEPTH` below Audit.
    let last = linked_chain(&mut w, &record, &audit, ROOT_DEPTH + 1);
    let far = w.thread(Some(&vault), "Far");
    link(&w, &record, &far, last.as_str(), ParentAs::Handoff);
    for (name, id) in [("Lost", &lost), ("Far", &far)] {
        let now = reaching_now(&w, id);
        assert_eq!(sealed_in(&now).into_iter().collect::<Vec<_>>(), vec![sealed.clone()], "the premise: {name} names its own compartment alone");
        assert!(unknown_wall(&now), "the premise: {name} also works on an unknown wall");
    }

    let removed = w.ok(w.member(), remove(&middle));
    assert!(row(&w, &lost).is_none(), "a sealed handoff under a broken chain was detached");
    removed_for(&removed, &lost, UNKNOWN_WALL_GONE, "Lost");
    w.ok(w.member(), remove(&last));
    let kept = row(&w, &far).expect("a handoff past ROOT_DEPTH, wholly in its own sealed compartment, was removed");
    assert_eq!(kept.parent, None, "Far stands alone");
    assert_eq!(sealed_compartments(&w, &far), vec![sealed.clone()], "Far is still its sealed project's own");
}

/// A handoff in a sealed project, more than `ROOT_DEPTH` parents below a
/// thread of another sealed compartment: `reaching_of` names its own
/// compartment alone, as for one wholly inside it, so only its whole
/// lineage (`run::sealed_through_lineage`) tells that it works in both.
/// Alone it would leave the far one, so it goes with its parent, as sealed
/// work; one beside it, wholly in the far compartment, stays.
#[test]
fn a_handoff_past_root_depth_into_another_sealed_compartment_goes() {
    let (_scratch, mut w, record) = on_file("deep-cross");
    let Work { sealed, vault, audit, .. } = work(&mut w);
    let ledger = w.project("Ledger");
    let other: CompartmentId = made(&w.ok(w.member(), command("compartment.create", serde_json::json!({ "name": "Other", "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", serde_json::json!({ "project": ledger, "compartment": other })));
    let last = linked_chain(&mut w, &record, &audit, ROOT_DEPTH + 1);
    let far = w.thread(Some(&vault), "Far");
    let far_2 = w.thread(Some(&ledger), "Far 2");
    for (name, id, own) in [("Far", &far, &sealed), ("Far 2", &far_2, &other)] {
        link(&w, &record, id, last.as_str(), ParentAs::Handoff);
        let now = reaching_now(&w, id);
        assert_eq!(sealed_in(&now).into_iter().collect::<Vec<_>>(), vec![own.clone()], "the premise: {name} names its own compartment alone");
        assert!(unknown_wall(&now), "the premise: {name} also works on an unknown wall");
    }

    let removed = w.ok(w.member(), remove(&last));
    assert!(row(&w, &far_2).is_none(), "a handoff that works in a far sealed compartment too was detached from it");
    removed_for(&removed, &far_2, SEALED_GONE, "Far 2");
    let kept = row(&w, &far).expect("a handoff wholly in the far compartment was removed");
    assert_eq!(kept.parent, None, "Far stands alone");
    assert_eq!(sealed_compartments(&w, &far), vec![sealed], "Far is still its sealed project's own");
}

/// What stays as before at the deepest a thread may be started: a handoff
/// of open work `ROOT_DEPTH` parents down stands alone, still open, and
/// one in Audit's sealed project stands alone in it, still sealed.
#[test]
fn a_handoff_at_root_depth_detaches_as_before() {
    let mut w = World::new();
    let Work { sealed, vault, audit, home, .. } = work(&mut w);
    let member = w.member();
    let mut open_parent = home.clone();
    let mut sealed_parent = audit.clone();
    for depth in 1..ROOT_DEPTH {
        open_parent = under(&mut w, member.clone(), &open_parent, ParentAs::Helper, None, &format!("Open step {depth}"));
        sealed_parent = under(&mut w, member.clone(), &sealed_parent, ParentAs::Helper, None, &format!("Sealed step {depth}"));
    }
    let errand = under(&mut w, member.clone(), &open_parent, ParentAs::Handoff, None, "Deep errand");
    let next = under(&mut w, member, &sealed_parent, ParentAs::Handoff, Some(&vault), "Deep next");
    for id in [&errand, &next] {
        let now = reaching_now(&w, id);
        assert!(!unknown_wall(&now), "the premise: {id} keeps its real root");
    }
    assert_eq!(reaching_now(&w, &errand).root.root.as_ref(), Some(&home), "the premise: the open errand's root is Home");
    assert_eq!(reaching_now(&w, &next).root.root.as_ref(), Some(&audit), "the premise: the sealed one's root is Audit");

    w.ok(w.member(), remove(&open_parent));
    let kept = row(&w, &errand).expect("an open handoff at ROOT_DEPTH stays");
    assert_eq!(kept.parent, None);
    assert!(is_open(&reaching_now(&w, &errand)));
    w.ok(w.member(), remove(&sealed_parent));
    let kept = row(&w, &next).expect("a sealed project's handoff at ROOT_DEPTH stays");
    assert_eq!((kept.parent, kept.project), (None, Some(vault)));
    assert_eq!(sealed_compartments(&w, &next), vec![sealed]);
}
