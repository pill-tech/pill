//! `#12889` P2-1 / P2-2: work whose chain of parents reaches one that is
//! not there, or runs past `ROOT_DEPTH`, is on an unknown wall: `reaching_of`
//! reads its root as sealed in no compartment, so `sealed_in` names nothing
//! for it, yet it is not open work. Every check that asked "is this work
//! open?" as `sealed_in(..).is_empty()` read it as open; each now asks
//! whether any side is sealed (`Reaching::sealed`, whose negation is
//! `pill_proto::is_open`, or `wall_of`), so such work:
//!
//! - never sees the workspace's own pages (`page::sees_page_on`);
//! - never applies a workspace setting on the member's own turn without
//!   asking (`setting`'s `workspace_ok`);
//! - is never told of an open compartment, nor of a sealed one it is
//!   only partly inside (`routine::reach_compartment_seen`);
//! - never asks for a `secret` it has no project to keep for, whatever
//!   `scope` it names (`ask::secret_parts_allowed`);
//! - is never an open Home thread the member may let read the assistant's
//!   conversations (`assistant::is_open_home_thread`).
//!
//! And no new thread is started past `ROOT_DEPTH` (`run::lineage_has_room`,
//! in `thread.create`, `hub.helper_wanted` and `thread.fork`), so a chain
//! the record makes now always keeps its real root; removed threads in the chain count, and
//! an unseen parent is still refused as one that is not there first. One
//! started under a chain that names a parent not there is behind the same
//! unknown wall, never open work.
//!
//! `itm_01M9TYFE547CJPEY3GAZ2W13RF` (`#13469`).
//!
//! Run with `cargo test -p pill-record --test walls unknown_wall_depth_cap::`.

use crate::common;

use std::path::PathBuf;

use common::*;
use pill_proto::attach::{RefKind, Reference, SendAttached};
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST: &str = "thr_01JD0000000000000000000000";
const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// A scratch folder, taken away (with everything in it) when dropped.
struct ScratchDir(PathBuf);

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A workspace on a file, so a test can write rows as an older or damaged
/// record may hold them. Fields drop in the order written: the folder goes
/// last, once the world has let go of the record (Windows removes no open
/// file).
struct Lab {
    w: World,
    path: PathBuf,
    _scratch: ScratchDir,
}

fn lab(label: &str) -> Lab {
    let dir = std::env::temp_dir().join(format!("pill-unknown-depth-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    Lab { w: World::with(pill_record::SqliteStore::open(&path).unwrap()), path, _scratch: ScratchDir(dir) }
}

/// The record's rows, for `reaching_of`, a removed thread read as it was.
struct Rows<'a>(&'a Lab);

impl ReachLookup for Rows<'_> {
    type Error = std::convert::Infallible;
    fn thread(&self, id: &ThreadId) -> Result<Option<Thread>, Self::Error> {
        Ok(self.0.any_row(id))
    }
    fn project(&self, id: &ProjectId) -> Result<Option<Project>, Self::Error> {
        Ok(self.0.w.store.find(id.as_str()).unwrap())
    }
    fn compartment(&self, id: &CompartmentId) -> Result<Option<Compartment>, Self::Error> {
        Ok(self.0.w.store.find(id.as_str()).unwrap())
    }
}

impl Lab {
    fn raw(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(&self.path).unwrap()
    }

    /// Makes `parent` (a thread, or a ghost's id) the parent of `thread` in
    /// the rows themselves, past any check a command makes.
    fn link(&self, thread: &ThreadId, parent: &str, parent_as: ParentAs) {
        let parent_json = serde_json::to_string(&ThreadParent { thread: ThreadId::parse(parent).unwrap(), parent_as }).unwrap();
        let changed = self
            .raw()
            .execute("UPDATE r_thread SET body = json_set(body, '$.parent', json(?1)) WHERE id = ?2", [parent_json.as_str(), thread.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{thread} linked under {parent}");
    }

    /// Puts `thread` under a parent that is not there: its work is then on
    /// an unknown wall.
    fn orphan(&self, thread: &ThreadId) {
        self.link(thread, GHOST, ParentAs::Helper);
        let now = self.reaching(thread);
        assert!(unknown_wall(&now) && !is_open(&now), "the premise: {thread} is on an unknown wall");
    }

    /// Removes `thread`'s row as the hub's sweep removes a hidden worker:
    /// kept, as a gone row lineage still reads.
    fn soft_remove(&self, thread: &ThreadId) {
        let changed = self.raw().execute("UPDATE r_thread SET gone = 1 WHERE id = ?1", [thread.as_str()]).unwrap();
        assert_eq!(changed, 1, "{thread} removed");
        assert!(self.w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: {thread} reads as removed");
    }

    fn any_row(&self, thread: &ThreadId) -> Option<Thread> {
        let body: Option<String> = self
            .raw()
            .query_row("SELECT body FROM r_thread WHERE id = ?1", [thread.as_str()], |row| row.get(0))
            .ok();
        body.map(|body| serde_json::from_str(&body).unwrap())
    }

    fn row(&self, thread: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(thread.as_str()).unwrap().unwrap_or_else(|| panic!("{thread} is there"))
    }

    fn reaching(&self, thread: &ThreadId) -> Reaching {
        let row = self.any_row(thread).unwrap_or_else(|| panic!("{thread} is there"));
        let Ok(reaching) = reaching_of(&row, &Rows(self));
        reaching
    }

    /// A project sealed in a compartment of its own.
    fn sealed(&mut self, name: &str) -> (ProjectId, CompartmentId) {
        let project = self.w.project(name);
        let vault: CompartmentId = made(&self.w.ok(self.w.member(), command("compartment.create", json!({ "name": format!("{name} vault"), "sealed": true }))));
        self.w.ok(self.w.member(), command("project.set_compartment", json!({ "project": project, "compartment": vault })));
        (project, vault)
    }
}

fn create_under(parent: &ThreadId, parent_as: ParentAs, project: Option<&ProjectId>, title: &str) -> Command {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
    Command::ThreadCreate(create)
}

/// A helper the member starts under `parent`, outside projects.
fn under(w: &mut World, parent: &ThreadId, title: &str) -> ThreadId {
    made(&w.ok(w.member(), create_under(parent, ParentAs::Helper, None, title)))
}

/// `hops` helpers, each under the one before, the first under `root`, all
/// started by `thread.create`: the one at depth `d` is `chain[d - 1]`.
fn chain(w: &mut World, root: &ThreadId, hops: usize, label: &str) -> Vec<ThreadId> {
    let mut out: Vec<ThreadId> = Vec::with_capacity(hops);
    for depth in 1..=hops {
        let parent = out.last().unwrap_or(root).clone();
        out.push(under(w, &parent, &format!("{label} {depth}")));
    }
    out
}

fn thread_count(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

fn too_deep(refused: &Rejected, what: &str) {
    let why = format!("{ROOT_DEPTH} parents below its root");
    assert!(matches!(refused, Rejected::Invalid { reason } if reason.contains(&why)), "{what}: {refused:?}");
}

fn sent(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false })
}

/// A helper of `parent` in `role` (a thread with no role starts helpers
/// only in a role that only reads), or the helper `id` given a later task.
fn helper_wanted(parent: &ThreadId, id: Option<&ThreadId>, role: Option<&RoleId>) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: id.cloned(),
        parent: parent.clone(),
        title: "Look it up".into(),
        role: role.cloned(),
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

// ------------------------------------------------- P2-1: the depth cap

/// A thread may be started `ROOT_DEPTH` parents down, where its real root
/// is still found, and not one deeper, as a helper or a handoff.
#[test]
fn a_thread_may_be_started_root_depth_deep_and_no_deeper() {
    let mut l = lab("depth-cap");
    let root = l.w.thread(None, "Root");
    let threads = chain(&mut l.w, &root, ROOT_DEPTH, "Step");
    let deepest = threads.last().unwrap();
    let now = l.reaching(deepest);
    assert!(!unknown_wall(&now) && is_open(&now), "{ROOT_DEPTH} deep keeps its real root");
    assert_eq!(now.root.root.as_ref(), Some(&root));

    let before = thread_count(&l.w);
    for parent_as in [ParentAs::Helper, ParentAs::Handoff] {
        let refused = l.w.refused(l.w.member(), create_under(deepest, parent_as, None, "One too deep"));
        too_deep(&refused, &format!("{parent_as:?} {} deep", ROOT_DEPTH + 1));
    }
    assert_eq!(thread_count(&l.w), before, "a refused thread left a row");
}

/// A thread starting its own thread (`Actor::Thread`) is held to the same
/// cap: one `ROOT_DEPTH` deep is started, one deeper is refused for its
/// depth. (A thread with no role starts threads only in a role that only
/// reads.)
#[test]
fn a_thread_starts_its_own_thread_root_depth_deep_and_no_deeper() {
    let mut l = lab("depth-agent");
    let reader = l.w.role("reader", |role| role.reads_only = true);
    let root = l.w.thread(None, "Root");
    let threads = chain(&mut l.w, &root, ROOT_DEPTH - 1, "Step");
    let parent = threads.last().unwrap();
    let in_reader = |parent: &ThreadId, parent_as: ParentAs, title: &str| {
        let mut create = new_thread(None, title);
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as });
        create.role = Some(reader.clone());
        Command::ThreadCreate(create)
    };
    let deepest: ThreadId = made(&l.w.ok(World::agent(parent), in_reader(parent, ParentAs::Helper, "Its own, as deep as may be")));
    let row = l.row(&deepest);
    assert_eq!(row.parent.map(|p| p.thread).as_ref(), Some(parent), "started under the thread that asked");
    assert_eq!(l.reaching(&deepest).root.root.as_ref(), Some(&root), "{ROOT_DEPTH} deep keeps its real root");

    let before = thread_count(&l.w);
    for parent_as in [ParentAs::Helper, ParentAs::Handoff] {
        let refused = l.w.refused(World::agent(&deepest), in_reader(&deepest, parent_as, "Its own, one too deep"));
        too_deep(&refused, &format!("{parent_as:?} {} deep, by its parent", ROOT_DEPTH + 1));
    }
    assert_eq!(thread_count(&l.w), before, "a refused thread left a row");
}

/// Removed threads (a hidden worker the hub swept, kept as a gone row) are
/// walked through, as `reaching_of` walks them: they make no room, and they
/// break no chain that fits.
#[test]
fn removed_threads_in_the_chain_count_and_break_nothing() {
    let mut l = lab("depth-gone");
    let root = l.w.thread(None, "Root");
    let threads = chain(&mut l.w, &root, ROOT_DEPTH, "Step");
    l.soft_remove(&threads[10]);
    l.soft_remove(&threads[ROOT_DEPTH - 2]);
    let refused = l.w.refused(l.w.member(), create_under(&threads[ROOT_DEPTH - 1], ParentAs::Helper, None, "Past the swept"));
    too_deep(&refused, "a swept worker in the chain");

    // A chain one shorter, with a swept worker in it, still takes one at
    // `ROOT_DEPTH`: the gone row is walked, never read as missing.
    let other = l.w.thread(None, "Other root");
    let short = chain(&mut l.w, &other, ROOT_DEPTH - 1, "Short");
    l.soft_remove(&short[5]);
    let fits: ThreadId = made(&l.w.ok(l.w.member(), create_under(short.last().unwrap(), ParentAs::Helper, None, "Fits")));
    assert_eq!(l.reaching(&fits).root.root.as_ref(), Some(&other), "it keeps its real root");
}

/// A chain that loops has no real root to keep: nothing new starts under
/// it. One that names a parent that is not there has none either: a thread
/// started under it is behind the same unknown wall (`wall_of` straddles,
/// never open), so nothing it holds becomes open work.
#[test]
fn nothing_starts_under_a_loop_and_a_broken_chain_keeps_its_unknown_wall() {
    let mut l = lab("depth-broken");
    let lost = l.w.thread(None, "Lost");
    l.orphan(&lost);
    let under_lost: ThreadId = made(&l.w.ok(l.w.member(), create_under(&lost, ParentAs::Helper, None, "Under the lost")));
    let now = l.reaching(&under_lost);
    assert!(unknown_wall(&now) && !is_open(&now), "a thread under a broken chain is open work: {now:?}");
    assert_eq!(wall_of(&now), Wall::Straddle);

    let a = l.w.thread(None, "Ring a");
    let b = under(&mut l.w, &a, "Ring b");
    l.link(&a, b.as_str(), ParentAs::Helper);
    let refused = l.w.refused(l.w.member(), create_under(&b, ParentAs::Helper, None, "Under the ring"));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.contains("loops")), "{refused:?}");
}

/// The hub's helper for a running thread: one `ROOT_DEPTH` deep is
/// started; one deeper is refused; a helper already there, however deep an
/// older record holds it, is still given a later task.
#[test]
fn a_new_helper_is_capped_and_a_helper_given_a_later_task_is_not() {
    let mut l = lab("depth-helper");
    l.w.place("The office machine", 200);
    let reader = l.w.role("reader", |role| role.reads_only = true);
    let root = l.w.thread(None, "Root");
    let threads = chain(&mut l.w, &root, ROOT_DEPTH, "Step");
    let (fits_under, deepest) = (&threads[ROOT_DEPTH - 2], &threads[ROOT_DEPTH - 1]);
    for parent in [fits_under, deepest] {
        assert_eq!(l.w.hub(wants(parent)).unwrap().output, Output::Started, "the premise: {parent} runs");
    }
    let helper: ThreadId = made(&l.w.hub(helper_wanted(fits_under, None, Some(&reader))).unwrap());
    assert_eq!(l.row(&helper).parent.map(|p| p.thread).as_ref(), Some(fits_under), "{ROOT_DEPTH} deep: started");

    let before = thread_count(&l.w);
    let refused = l.w.hub(helper_wanted(deepest, None, Some(&reader))).unwrap_err();
    too_deep(&refused, "a new helper past ROOT_DEPTH");
    assert_eq!(thread_count(&l.w), before, "a refused helper left a row");

    // One an older record holds past `ROOT_DEPTH`, in the role it was
    // started in: still its helper.
    let legacy = l.w.thread(None, "Legacy helper");
    l.link(&legacy, deepest.as_str(), ParentAs::Helper);
    let changed = l
        .raw()
        .execute("UPDATE r_thread SET body = json_set(body, '$.role', ?1), role = ?1 WHERE id = ?2", [reader.as_str(), legacy.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "the premise: the legacy helper is in the reader role");
    let again = l.w.hub(helper_wanted(deepest, Some(&legacy), None)).unwrap_or_else(|refused| panic!("a later task was refused: {refused:?}"));
    assert!(!matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

/// A routine's run is told an unseen parent is not there before anything
/// tells how deep it is: under a sealed thread's chain `ROOT_DEPTH` deep it
/// is refused word for word as under a ghost; under open work as deep it
/// is refused for its depth.
#[test]
fn a_routine_learns_no_depth_of_a_parent_it_does_not_see() {
    let mut l = lab("depth-oracle");
    let (vault, _) = l.sealed("Vault");
    let audit = l.w.thread(Some(&vault), "Audit");
    let sealed_chain = chain(&mut l.w, &audit, ROOT_DEPTH, "Sealed step");
    let home = l.w.thread(None, "Home");
    let open_chain = chain(&mut l.w, &home, ROOT_DEPTH, "Open step");
    let routine: RoutineId = made(&l.w.ok(
        l.w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Workspace,
            name: "Nightly".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::turn("Follow up on the night."),
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    l.w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let by = Actor::Routine { routine };

    let hidden = sealed_chain.last().unwrap();
    let kept = l.w.refused(by.clone(), create_under(hidden, ParentAs::Helper, None, "Follow up"));
    let ghost = l.w.refused(by.clone(), create_under(&ThreadId::parse(GHOST).unwrap(), ParentAs::Helper, None, "Follow up"));
    assert!(matches!(&kept, Rejected::NotFound { row } if row.id == hidden.as_str()), "{kept:?}");
    assert_eq!(format!("{kept:?}").replace(hidden.as_str(), "<id>"), format!("{ghost:?}").replace(GHOST, "<id>"), "an unseen parent and a ghost read apart");

    let refused = l.w.refused(by, create_under(open_chain.last().unwrap(), ParentAs::Helper, None, "Follow up"));
    too_deep(&refused, "a routine under open work past ROOT_DEPTH");
}

// --------------------------------- P2-2: every check of "is it open?"

/// A Home thread on its member's own turn: started from his message.
fn on_his_turn(w: &mut World, title: &str) -> ThreadId {
    let thread = w.thread(None, title);
    w.ok(w.member(), sent(&thread, "Set the workspace up"));
    w.ok(Actor::Hub, wants(&thread));
    thread
}

/// The workspace's own page (of no project and no thread, as an older
/// record may hold one) is never seen by work on an unknown wall: a note on
/// it is refused as on no page at all.
#[test]
fn the_workspaces_page_is_never_seen_from_an_unknown_wall() {
    let mut l = lab("page");
    let home = l.w.thread(None, "Home");
    let lost = l.w.thread(None, "Lost");
    let page: PageId = made(&l.w.ok(
        l.w.member(),
        Command::PageCreate(PageCreate {
            retention_sources: Default::default(),
            id: None,
            project: None,
            thread: Some(home.clone()),
            title: "house-rules.md".into(),
            kind: "markdown".into(),
            content: None,
            blob: format!("sha256:{}", "ab".repeat(32)),
            inline: false,
        }),
    ));
    let changed = l.raw().execute("UPDATE r_page SET body = json_set(body, '$.project', NULL, '$.thread', NULL) WHERE id = ?1", [page.as_str()]).unwrap();
    assert_eq!(changed, 1, "the page made the workspace's");
    let row: Page = l.w.store.find(page.as_str()).unwrap().unwrap();
    assert_eq!((row.project, row.thread), (None, None), "the premise: the workspace's own page");
    let note = |page: &PageId| {
        Command::NoteAdd(NoteAdd { retention_sources: Default::default(), id: None, page: page.clone(), version: None, anchor: String::new(), kind: NoteKind::Text, body: "Say who keeps it.".into() })
    };
    let open = l.w.send(World::agent(&home), note(&page));
    assert!(!matches!(open, Err(Rejected::NotFound { .. })), "the premise: an open Home thread sees it: {open:?}");

    l.orphan(&lost);
    let refused = l.w.refused(World::agent(&lost), note(&page));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Page && row.id == page.as_str()), "{refused:?}");
}

/// On his own turn, an open Home thread applies an ordinary workspace
/// setting itself; one on an unknown wall is asked, never applies it.
#[test]
fn a_workspace_setting_from_an_unknown_wall_is_asked_even_on_his_turn() {
    let mut l = lab("setting");
    let setup = on_his_turn(&mut l.w, "Setting up");
    let applied = l.w.ok(World::agent(&setup), command("workspace.set_timezone", json!({ "timezone": "Europe/Paris" })));
    assert!(!matches!(applied.output, Output::Raised { .. }), "the premise: applied at once: {:?}", applied.output);

    let lost = on_his_turn(&mut l.w, "Lost setup");
    l.orphan(&lost);
    let asked = l.w.ok(World::agent(&lost), command("workspace.set_timezone", json!({ "timezone": "Asia/Dubai" })));
    assert!(matches!(asked.output, Output::Raised { .. }), "applied from an unknown wall without asking: {:?}", asked.output);
    assert_eq!(l.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().timezone, "Europe/Paris", "the time zone moved");
}

/// A place a thread adds with a reach naming compartments: a sealed one
/// only from wholly inside it, an open one only from open work. Work on an
/// unknown wall (sealed in the vault and under a missing parent, or outside
/// projects under one) is told of neither, as of none there.
#[test]
fn a_reach_from_an_unknown_wall_names_no_compartment() {
    let mut l = lab("reach");
    let (vault, sealed) = l.sealed("Vault");
    let open: CompartmentId = made(&l.w.ok(l.w.member(), command("compartment.create", json!({ "name": "Open", "sealed": false }))));
    let place_naming = |compartment: &CompartmentId| {
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::default() }),
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: "A new machine".into(),
            location: Where::Here,
            at_once: 1,
            when_full: WhenFull::Queue,
        })
    };
    let told_none = |refused: Result<Applied, Rejected>, compartment: &CompartmentId, what: &str| {
        assert!(
            matches!(&refused, Err(Rejected::NotFound { row }) if row.kind == RowKind::Compartment && row.id == compartment.as_str()),
            "{what}: {refused:?}"
        );
    };
    let told = |sent: Result<Applied, Rejected>, what: &str| {
        assert!(!matches!(&sent, Err(Rejected::NotFound { row }) if row.kind == RowKind::Compartment), "the premise: {what}: {sent:?}");
    };
    let inside = l.w.thread(Some(&vault), "Inside");
    let home = l.w.thread(None, "Home");
    told(l.w.send(World::agent(&inside), place_naming(&sealed)), "wholly inside the vault names it");
    told(l.w.send(World::agent(&home), place_naming(&open)), "open work names the open compartment");

    let half = l.w.thread(Some(&vault), "Half inside");
    l.orphan(&half);
    assert_eq!(sealed_in(&l.reaching(&half)).into_iter().collect::<Vec<_>>(), vec![sealed.clone()], "the premise: sealed_in names the vault alone");
    told_none(l.w.send(World::agent(&half), place_naming(&sealed)), &sealed, "in the vault and on an unknown wall: the vault");
    told_none(l.w.send(World::agent(&half), place_naming(&open)), &open, "in the vault and on an unknown wall: the open one");
    let lost = l.w.thread(None, "Lost");
    l.orphan(&lost);
    told_none(l.w.send(World::agent(&lost), place_naming(&open)), &open, "outside projects on an unknown wall: the open one");
}

fn secret_json(scope: Option<&str>) -> Value {
    let mut part = json!({ "id": "token", "kind": "secret", "name": "LOST_TOKEN", "what": "A token the deploy runs with" });
    if let Some(scope) = scope {
        part["scope"] = scope.into();
    }
    part
}

fn secret_part(scope: Option<&str>) -> NewPart {
    serde_json::from_value(secret_json(scope)).expect("a secret part")
}

fn raise_secret(thread: &ThreadId, scope: Option<&str>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: "A token for the deploy".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![secret_part(scope)],
        together: false,
        brief: Brief { context: "The deploy needs a token and none is kept for it yet.".into(), ..Brief::default() },
        blocks: Vec::new(),
    })
}

/// Work outside projects on an unknown wall has no project to keep a new
/// secret for and is sealed: it asks for none, whatever `scope` it names
/// (never the workspace's). Open work outside projects still asks.
#[test]
fn work_on_an_unknown_wall_with_no_project_asks_for_no_secret() {
    let mut l = lab("secret");
    let home = l.w.thread(None, "Home");
    let asked = l.w.ok(World::agent(&home), raise_secret(&home, None));
    assert!(matches!(asked.output, Output::Raised { .. }), "the premise: open work asks: {:?}", asked.output);

    let lost = l.w.thread(None, "Lost");
    l.orphan(&lost);
    for scope in [Some("workspace"), None, Some("project")] {
        let refused = l.w.refused(World::agent(&lost), raise_secret(&lost, scope));
        assert!(matches!(&refused, Rejected::NotAllowed { .. }), "scope {scope:?}: {refused:?}");
    }
    let refused = l.w.refused(World::agent(&lost), raise_secret(&lost, Some("workspace")));
    assert!(refused.to_string().contains("never `workspace`"), "{refused}");
    let refused = l.w.refused(World::agent(&lost), raise_secret(&lost, None));
    assert!(refused.to_string().contains("needs a project to keep it for"), "{refused}");
}

fn add_secret(ask: &AskId, scope: Option<&str>) -> Command {
    command("ask.update", json!({ "ask": ask, "reason": "The deploy needs a token too.", "add_parts": [secret_json(scope)] }))
}

/// An ask a thread raised, with a part that is no secret.
fn raise_plain(w: &mut World, thread: &ThreadId) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "go".into();
    made(&w.ok(
        World::agent(thread),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(thread.clone()),
            to: None,
            title: "Go ahead with the deploy?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).expect("an approve part")],
            together: false,
            brief: Brief { context: "The deploy is ready and waits for a yes.".into(), ..Brief::default() },
            blocks: Vec::new(),
        }),
    ))
}

/// A `secret` part added later (`ask.update`) to an ask whose asking
/// thread's row is gone altogether is on no known wall: refused, for the
/// workspace and with no `scope` alike (`ask_is_sealed` fails closed).
/// One whose sealed asker was removed (a gone row, read as it was) is
/// still behind its wall: never for the workspace, but kept for the
/// project its chain works for.
#[test]
fn a_secret_added_to_an_ask_of_a_gone_or_removed_sealed_asker_is_refused() {
    let mut l = lab("secret-update");
    // Its row gone altogether.
    let home = l.w.thread(None, "Home");
    let lost_ask = raise_plain(&mut l.w, &home);
    let changed = l.raw().execute("DELETE FROM r_thread WHERE id = ?1", [home.as_str()]).unwrap();
    assert_eq!(changed, 1, "the premise: the asker's row is gone");
    let refused = l.w.refused(l.w.member(), add_secret(&lost_ask, Some("workspace")));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("never `workspace`")), "a gone asker, for the workspace: {refused:?}");
    let refused = l.w.refused(l.w.member(), add_secret(&lost_ask, None));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("needs a project to keep it for")), "a gone asker, no scope: {refused:?}");

    // A sealed project's helper outside projects, removed (a gone row).
    let (vault, _) = l.sealed("Vault");
    let audit = l.w.thread(Some(&vault), "Audit");
    let dig = under(&mut l.w, &audit, "Dig");
    let dig_ask = raise_plain(&mut l.w, &dig);
    assert_eq!(l.w.ask(&dig_ask).project, None, "the premise: the ask is of no project of its own");
    l.soft_remove(&dig);
    let refused = l.w.refused(l.w.member(), add_secret(&dig_ask, Some("workspace")));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("never `workspace`")), "a removed sealed asker, for the workspace: {refused:?}");
    let kept = l.w.ok(l.w.member(), add_secret(&dig_ask, None));
    assert!(!matches!(kept.output, Output::Skipped { .. }), "{:?}", kept.output);
    assert!(l.w.ask(&dig_ask).parts.iter().any(|p| p.id == "token"), "a removed sealed asker, no scope: kept for its project");
}

/// The member attaching his assistant's thread to an open Home thread lets
/// it read it; attaching it to a Home thread on an unknown wall lets it read
/// nothing, and a grant already given stops counting once it is: it is no
/// open Home thread (`assistant::is_open_home_thread`).
#[test]
fn a_home_thread_on_an_unknown_wall_is_granted_nothing() {
    let mut l = lab("grant");
    l.w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    l.w.ok(
        l.w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() }),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    let mine = l.w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread");
    let attach = |to: &ThreadId| {
        Command::ThreadSendAttached(SendAttached {
            thread: to.clone(),
            text: "Have a look at this".into(),
            notes: Vec::new(),
            refs: vec![Reference { kind: RefKind::Thread, id: mine.to_string() }],
            events: Vec::new(),
            steer: false,
            mentions: Vec::new(),
            attachments: Vec::new(),
            files: Vec::new(),
            stored: Vec::new(),
            promoted_files: Vec::new(),
            execution_target: None,
            draft: None,
        })
    };
    let home = l.w.thread(None, "Home");
    l.w.ok(l.w.member(), attach(&home));
    assert_eq!(l.row(&home).granted_threads, vec![mine.clone()], "the premise: an open Home thread is granted it");
    assert!(l.w.store.recall_gate(&World::agent(&home), &mine).is_ok(), "the premise: and reads it");

    let lost = l.w.thread(None, "Lost");
    l.orphan(&lost);
    let _ = l.w.send(l.w.member(), attach(&lost));
    assert!(l.row(&lost).granted_threads.is_empty(), "a Home thread on an unknown wall was granted his assistant's thread");

    // Granted while open, then on an unknown wall: the grant counts for
    // nothing (`assistant_granted_to`, which the hub's reads take it from).
    assert_eq!(l.w.store.assistant_granted_to(&home).unwrap(), std::collections::HashSet::from([mine.clone()]), "the premise: the grant counts");
    l.orphan(&home);
    assert!(l.w.store.assistant_granted_to(&home).unwrap().is_empty(), "a grant still counted for a Home thread on an unknown wall");
    assert!(l.w.store.recall_gate(&World::agent(&home), &mine).is_err(), "a grant still read from an unknown wall");
}
