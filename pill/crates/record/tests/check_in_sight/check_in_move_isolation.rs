//! A hidden hub thread (a project's check-in, or a hidden worker for one
//! item) is its project's own: `thread.move` never takes it out of its
//! project, to another (across a sealed wall too) or to Home, whoever asks.
//! Who may not see where it would go still reads `NotFound` first, so no
//! sealed project's existence reads any differently. A shown worker
//! (`hidden: false`) moves as any thread; a move within its project is no
//! change.
//!
//! A record kept from before (a check-in moved out while it still could)
//! never makes another project's thread the project's own: the project's
//! row may still name it (`check_in`), but its Hive is told, asked and
//! woken in a fresh check-in of its own, the moved one hears nothing more,
//! and a slot freed is never held back by what that one was shown. An
//! answer for such a check-in, archived since, opens a worker for the
//! project it is in now, for that project's scope.
//!
//! So too for an archived worker of an item moved to another project since:
//! an answer to its ask, and a message an agent writes to it, reach a
//! worker for its own project's scope, never one opened there for the
//! other project's item, and the project the item went to is told nothing.
//! A file such an answer handed, taken back, comes out of what waits on
//! whichever worker of the project it was told to: one of the item's own
//! scope, told while the item was still the project's, or the project's
//! check-in, told after it moved.
//!
//! `itm_01MA5YN0AGPT01MF25CCJ4PHW2` (`waves/active #28897`).
//!
//! Run with `cargo test -p pill-record --test check_in_sight check_in_move_isolation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, EVENT_COALESCE_MS};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const REFUSED: &str = "a Hive check-in stays in its project";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A scratch folder, removed when dropped.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world kept in a file, so a test may write a row as an older record
/// keeps it; its folder goes when the scratch is dropped.
fn file_world(tag: &str) -> (World, PathBuf, Scratch) {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pill-check-in-move-{tag}-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scratch = Scratch(dir.clone());
    let db = dir.join("record.db");
    let store = SqliteStore::open(&db).unwrap();
    (World::with(store), db, scratch)
}

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// `project` put behind a sealed wall, with a place of its own to run on
/// (and one for open work beside it).
fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault.clone()) }));
    let place = w.place("The vault machine", 16);
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() }),
            force: true,
        }),
    );
    w.place("The office machine", 16);
}

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
}

fn say(to: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: to.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

/// What each of a project's threads has waiting, and its row's check-in.
fn waiting_in(w: &World, project: &ProjectId) -> (Option<ThreadId>, Vec<(ThreadId, ThreadState, usize)>) {
    let mut threads: Vec<(ThreadId, ThreadState, usize)> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project))
        .map(|t| (t.id.clone(), t.state, t.queued.len()))
        .collect();
    threads.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
    (project_row(w, project).check_in, threads)
}

/// The one hidden worker of `project` other than `but` with something
/// waiting: one for the project's own scope, linked to no outcome.
fn told_for_project(w: &World, project: &ProjectId, but: &ThreadId) -> ThreadId {
    let told: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && &t.id != but && t.origin.is_hidden_hub() && !t.queued.is_empty()).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    let row = &told[0];
    assert!(row.origin.is_hidden_hub(), "{row:?}");
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: project.clone() }), "the project's own scope: {row:?}");
    assert!(row.outcomes.is_empty(), "linked to no outcome: {row:?}");
    row.id.clone()
}

fn moving(thread: &ThreadId, to: Option<&ProjectId>) -> Command {
    Command::ThreadMove(ThreadMove { thread: thread.clone(), project: to.cloned() })
}

fn question(thread: &ThreadId, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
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
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn answer(ask: &AskId, words: &str) -> Command {
    Command::AskAnswer(serde_json::from_value(json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": words }, "through": "the app", "note": "" })).expect("an answer"))
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    // Hive places it: hub-direct dispatch leaves opted-out items to Hive.
    file.auto_dispatch = Some(false);
    file
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A thread's turn runs: what waits in it is handed over.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()) })).unwrap()
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && t.state != ThreadState::Archived).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The threads Hive was told in by these events.
fn told_in(events: &[Event]) -> Vec<ThreadId> {
    events_of(events, EventKind::HiveTold).into_iter().map(|e| e.detail["thread"].as_str().unwrap().parse().unwrap()).collect()
}

/// The project's check-in, opened for a worker's question: the ask is
/// raised to it.
fn questioned_check_in(w: &mut World, project: &ProjectId, worker: &ThreadId) -> ThreadId {
    let ask = raised(&w.ok(World::agent(worker), question(worker, "Matte or gloss?")));
    let check_in = ask.for_hive.expect("a worker's question is Hive's");
    assert_eq!(project_row(w, project).check_in.as_ref(), Some(&check_in), "the premise: the project's check-in");
    let row = thread_row(w, &check_in);
    assert!(row.origin.is_hidden_hub(), "the premise: hidden");
    assert_eq!(row.project.as_ref(), Some(project));
    check_in
}

/// `thread` put in `to`, in `role`, as a record from before hidden
/// check-ins stayed in their project keeps it: its scope still names the
/// project it left.
fn moved_before(w: &World, db: &Path, thread: &ThreadId, to: &ProjectId, role: &RoleId, archived: bool) {
    let raw = rusqlite::Connection::open(db).unwrap();
    let state = if archived {
        "archived".to_owned()
    } else {
        serde_json::to_value(thread_row(w, thread).state).unwrap().as_str().unwrap().to_owned()
    };
    let written = raw
        .execute(
            "UPDATE r_thread SET project = ?1, role = ?2, state = ?3, \
             body = json_set(body, '$.project', ?1, '$.role', ?2, '$.state', ?3) WHERE id = ?4",
            [to.as_str(), role.as_str(), state.as_str(), thread.as_str()],
        )
        .unwrap();
    assert_eq!(written, 1);
    drop(raw);
    let row = thread_row(w, thread);
    assert_eq!(row.project.as_ref(), Some(to), "the premise: moved");
    assert!(row.origin.is_hidden_hub(), "the premise: still hidden");
}

/// `project`'s row naming `thread` as its check-in, as a record from
/// before hidden check-ins stayed in their project keeps it.
fn names_check_in(w: &World, db: &Path, project: &ProjectId, thread: &ThreadId) {
    let raw = rusqlite::Connection::open(db).unwrap();
    let written = raw.execute("UPDATE r_project SET body = json_set(body, '$.check_in', ?1) WHERE id = ?2", [thread.as_str(), project.as_str()]).unwrap();
    assert_eq!(written, 1);
    drop(raw);
    assert_eq!(project_row(w, project).check_in.as_ref(), Some(thread), "the premise: the row names it");
}

// ----------------------------------------------------------------- moves

/// The member moves a project's check-in to an open project, to a sealed
/// one and to Home: each is refused, the check-in stays where it is and
/// stays the project's. A move within its project is no change. A Hive
/// thread asking to move it into a sealed project it is outside of is
/// told there is no such project, as before: never that it would be
/// refused for being a check-in.
#[test]
fn a_hidden_check_in_never_moves_out_of_its_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let open = w.project("Open beside");
    let vault = w.project("Vault work");
    seal(&mut w, &vault);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    let check_in = questioned_check_in(&mut w, &launch, &worker);
    let before = thread_row(&w, &check_in);

    for to in [Some(&open), Some(&vault), None] {
        let refused = w.refused(w.member(), moving(&check_in, to));
        assert_eq!(refused, Rejected::Conflict { reason: REFUSED.into() }, "to {to:?}");
        let row = thread_row(&w, &check_in);
        assert_eq!(row.project.as_ref(), Some(&launch), "to {to:?}: it stays");
        assert_eq!(row.role, before.role, "to {to:?}: its role stays");
        assert_eq!(row.origin, before.origin, "to {to:?}");
        assert_eq!(project_row(&w, &launch).check_in.as_ref(), Some(&check_in), "to {to:?}: still the project's check-in");
    }

    // Within its project: no change, never refused.
    w.ok(w.member(), moving(&check_in, Some(&launch)));
    assert_eq!(thread_row(&w, &check_in).project.as_ref(), Some(&launch));

    // A Hive discussion of the project, outside the sealed wall: no such
    // project, read before anything of the thread it would move.
    let hive = w.hive(&launch);
    let refused = w.refused(World::agent(&hive), moving(&check_in, Some(&vault)));
    assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Project, vault.as_str()) });
    // Nor one that is not there at all, told alike.
    let nowhere: ProjectId = "prj_01M7MBR2M0000000000000000Z".parse().unwrap();
    let refused = w.refused(World::agent(&hive), moving(&check_in, Some(&nowhere)));
    assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Project, nowhere.as_str()) });
    assert_eq!(thread_row(&w, &check_in).project.as_ref(), Some(&launch));

    // Its project's Hive is still told in it.
    let applied = w.ok(World::agent(&worker), question(&worker, "Which venue?"));
    assert_eq!(raised(&applied).for_hive.as_ref(), Some(&check_in), "the project's check-in, still");
}

/// A hidden worker for one item is its project's too: never moved out. One
/// shown since (a lasting watch keeps it) is a discussion like any other,
/// and moves.
#[test]
fn a_hidden_worker_for_one_item_never_moves_out_but_a_shown_one_does() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let open = w.project("Open beside");
    let vault = w.project("Vault work");
    seal(&mut w, &vault);
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    let worker_for = |w: &mut World, title: &str| -> (ItemId, ThreadId) {
        let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, title, &workhorse)));
        let Output::Filed { item, .. } = &filed.output else { panic!("filing gave {:?}", filed.output) };
        let told = told_in(&filed.events);
        assert_eq!(told.len(), 1, "{:?}", filed.events);
        assert_eq!(thread_row(w, &told[0]).origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "the premise: the item's worker");
        (item.clone(), told[0].clone())
    };

    let (_, scoped) = worker_for(&mut w, "Draft the release notes");
    let before = thread_row(&w, &scoped);
    for to in [Some(&open), Some(&vault), None] {
        let refused = w.refused(w.member(), moving(&scoped, to));
        assert_eq!(refused, Rejected::Conflict { reason: REFUSED.into() }, "to {to:?}");
        let row = thread_row(&w, &scoped);
        assert_eq!(row.project.as_ref(), Some(&launch), "to {to:?}: it stays");
        assert_eq!(row.origin, before.origin, "to {to:?}: still the item's worker");
        assert_eq!(row.outcomes, before.outcomes, "to {to:?}: its outcome links stay");
    }
    w.ok(w.member(), moving(&scoped, Some(&launch)));

    // Shown by a watch for good: moved as any thread, to an open project.
    let (_, lasting) = worker_for(&mut w, "Shoot the photos");
    run(&mut w, &lasting);
    w.ok(World::agent(&lasting), Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }));
    end(&mut w, &lasting, HowEnded::Completed);
    assert!(matches!(&thread_row(&w, &lasting).origin, ThreadOrigin::Hub { hidden: false, .. }), "the premise: shown");
    w.ok(w.member(), moving(&lasting, Some(&open)));
    let row = thread_row(&w, &lasting);
    assert_eq!(row.project.as_ref(), Some(&open), "a shown worker moves");
    assert_eq!(row.role, Some(w.project_role(&open, ProjectRole::Hive)), "a discussion with its new project's Hive");
    // And on to Home.
    w.ok(w.member(), moving(&lasting, None));
    assert_eq!(thread_row(&w, &lasting).project, None);
}

// ------------------------------------------------------- a record from before

/// A project whose row still names a check-in moved into a sealed project
/// (as a record from before keeps it) never treats that thread as its
/// own: a worker's question, a job its worker may not run itself (whose
/// Hive there would not decide it) and a filing each tell a fresh check-in
/// of the project's own, and the moved one is told nothing.
#[test]
fn a_check_in_kept_in_another_project_is_never_told_the_projects_work() {
    let (mut w, db, _scratch) = file_world("told");
    heavy_provider(&mut w);
    let launch = w.project("Spring launch");
    let vault = w.project("Vault work");
    seal(&mut w, &vault);
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: launch.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let careful = w.thread_in(&launch, &careful, "Careful");
    // The vault's Hive decides no job: it asks before commands.
    let vault_hive = w.project_role(&vault, ProjectRole::Hive);
    w.ok(w.member(), command("role.update", json!({ "role": vault_hive, "asks_first": "commands" })));

    // The project's check-in, still told and not taken up: the one the
    // project would tell next, were it still there.
    let moved = questioned_check_in(&mut w, &launch, &worker);
    assert!(!thread_row(&w, &moved).queued.is_empty(), "the premise: told, not yet taken up");
    moved_before(&w, &db, &moved, &vault, &vault_hive, false);
    assert_eq!(project_row(&w, &launch).check_in.as_ref(), Some(&moved), "the premise: the row still names it");
    let heard = thread_row(&w, &moved).queued;

    // Before each leg the row names the moved check-in again, as the record
    // from before keeps it, so no leg finds a check-in an earlier leg opened.

    // A job it may not run itself, first: asked of the project's own Hive,
    // which decides it, never through the vault's, which would not (told
    // there, `reduce/ask.rs` fails loudly: the pre-check and the Hive told
    // drifted apart).
    names_check_in(&w, &db, &launch, &moved);
    let job = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: careful.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let applied = w.ok(World::agent(&careful), job);
    let ask = raised(&applied);
    let hive_of = ask.for_hive.clone().or(ask.via.clone()).expect("Hive's");
    assert_ne!(hive_of, moved, "never the moved one: {ask:?}");
    assert_eq!(thread_row(&w, &hive_of).project.as_ref(), Some(&launch), "{ask:?}");
    assert_eq!(ask.for_hive.as_ref(), Some(&hive_of), "decided by the project's own Hive: {ask:?}");
    assert!(!told_in(&applied.events).contains(&moved), "{:?}", applied.events);

    // A worker's question: a fresh check-in of the project's own.
    names_check_in(&w, &db, &launch, &moved);
    let applied = w.ok(World::agent(&worker), question(&worker, "Which venue?"));
    let fresh = raised(&applied).for_hive.expect("Hive's");
    assert_ne!(fresh, moved, "never the moved one");
    let row = thread_row(&w, &fresh);
    assert!(row.origin.is_hidden_hub());
    assert_eq!(row.project.as_ref(), Some(&launch));
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: launch.clone() }));
    assert_eq!(project_row(&w, &launch).check_in.as_ref(), Some(&fresh), "the project's check-in now");
    assert!(!told_in(&applied.events).contains(&moved), "{:?}", applied.events);

    // A filing, past the cooldown: told in the project's own.
    names_check_in(&w, &db, &launch, &moved);
    w.pass(EVENT_COALESCE_MS + 1);
    let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, "Draft the release notes", &workhorse)));
    let told = told_in(&filed.events);
    assert!(!told.is_empty(), "Hive is told: {:?}", filed.events);
    for thread in &told {
        assert_ne!(thread, &moved);
        assert_eq!(thread_row(&w, thread).project.as_ref(), Some(&launch));
    }

    // The schedule's check-in is never held back by it either.
    names_check_in(&w, &db, &launch, &moved);
    w.pass(HOUR);
    let events = w.tick();
    assert!(!told_in(&events).contains(&moved), "{events:?}");

    assert_eq!(thread_row(&w, &moved).queued, heard, "the moved check-in heard nothing more");
    assert_eq!(thread_row(&w, &moved).project.as_ref(), Some(&vault));
}

/// A freed slot is held back only by what the project's own last check-in
/// was shown and left: once that check-in reads as moved out (a record
/// from before), the ready work wakes the project's Hive again.
#[test]
fn a_check_in_kept_in_another_project_never_holds_a_freed_slot_back() {
    let (mut w, db, _scratch) = file_world("shown");
    let launch = w.project("Spring launch");
    let vault = w.project("Vault work");
    seal(&mut w, &vault);
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), command("role.update", json!({ "role": workhorse, "at_once": 4 })));
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    drain(&mut w, &launch);

    // The schedule's check-in is shown the notes, and leaves them.
    w.pass(10 * MINUTE);
    w.tick();
    let shown = project_row(&w, &launch).check_in.expect("a check-in is opened");
    assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes.clone()], "the premise: shown");
    run(&mut w, &shown);
    end(&mut w, &shown, HowEnded::Completed);
    assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes.clone()], "the premise: left ready with room");
    w.pass(EVENT_COALESCE_MS);
    w.tick();

    // Its own: a freed slot wakes nobody.
    run(&mut w, &worker);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(told_in(&ended.events).is_empty(), "the premise: held back: {:?}", ended.events);

    // Read as moved into the vault: it took nothing in for this project.
    let vault_hive = w.project_role(&vault, ProjectRole::Hive);
    moved_before(&w, &db, &shown, &vault, &vault_hive, true);
    w.pass(EVENT_COALESCE_MS);
    run(&mut w, &worker);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    let told = told_in(&ended.events);
    assert!(!told.is_empty(), "the freed slot wakes Hive: {:?}", ended.events);
    for thread in &told {
        assert_ne!(thread, &shown);
        assert_eq!(thread_row(&w, thread).project.as_ref(), Some(&launch));
    }
}

/// An answer for a check-in archived since, kept in another project than
/// the one its scope names (a record from before): the worker it opens is
/// for the project it is in now, for that project's scope, and the project
/// it left is told nothing.
#[test]
fn an_answer_for_a_check_in_kept_elsewhere_opens_one_for_where_it_is() {
    let (mut w, db, _scratch) = file_world("answer");
    let launch = w.project("Spring launch");
    let other = w.project("Other work");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    let check_in = questioned_check_in(&mut w, &launch, &worker);
    run(&mut w, &check_in);
    let ask = raised(&w.ok(World::agent(&check_in), question(&check_in, "Book the bigger venue?")));
    end(&mut w, &check_in, HowEnded::Completed);
    drain(&mut w, &launch);
    let other_hive = w.project_role(&other, ProjectRole::Hive);
    moved_before(&w, &db, &check_in, &other, &other_hive, true);
    assert_eq!(thread_row(&w, &check_in).origin.hub_scope(), Some(&ReactionScope::Project { project: launch.clone() }), "the premise: scoped to the project it left");
    let launch_before = project_row(&w, &launch).check_in;

    let answered = w.ok(w.member(), answer(&ask.id, "Yes, the bigger one"));
    let opened = events_of(&answered.events, EventKind::ThreadCreated);
    assert_eq!(opened.len(), 1, "{:?}", answered.events);
    let fresh = thread_row(&w, &opened[0].row.id.parse().unwrap());
    assert_ne!(fresh.id, check_in);
    assert!(fresh.origin.is_hidden_hub());
    assert_eq!(fresh.project.as_ref(), Some(&other));
    assert_eq!(fresh.origin.hub_scope(), Some(&ReactionScope::Project { project: other.clone() }), "its scope is the project it is in");
    assert_eq!(project_row(&w, &other).check_in.as_ref(), Some(&fresh.id));
    assert_eq!(project_row(&w, &launch).check_in, launch_before, "the project it left is untouched");
    assert!(
        w.store.all::<Thread>().unwrap().iter().all(|t| t.project.as_ref() != Some(&launch) || t.queued.is_empty()),
        "nothing of it waits in the project it left"
    );
}

/// An archived hidden worker of an item moved to another project since:
/// the answer to its ask, and a message a thread of its project writes to
/// it, each reach a worker for its own project's scope, linked to no
/// outcome, never one opened there for the other project's item; the
/// project the item went to is told nothing of either.
#[test]
fn an_archived_worker_of_an_item_moved_away_is_told_through_its_own_projects_scope() {
    let (mut w, db, _scratch) = file_world("item-moved");
    let launch = w.project("Spring launch");
    let other = w.project("Other work");
    let outcome = w.outcome(&launch, "The press kit");
    let elsewhere = w.outcome(&other, "Their work");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    w.hive(&other);
    let worker = w.thread_in(&launch, &workhorse, "Worker");

    // The item's hidden worker asks, ends its turn and is archived with
    // its ask still open (as a record keeps it: `thread.archive` would
    // withdraw it).
    let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, "Draft the release notes", &workhorse)));
    let Output::Filed { item, .. } = &filed.output else { panic!("filing gave {:?}", filed.output) };
    let item = item.clone();
    let told = told_in(&filed.events);
    assert_eq!(told.len(), 1, "{:?}", filed.events);
    let scoped = told[0].clone();
    assert_eq!(thread_row(&w, &scoped).origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "the premise: the item's worker");
    run(&mut w, &scoped);
    let ask = raised(&w.ok(World::agent(&scoped), question(&scoped, "Book the bigger venue?")));
    end(&mut w, &scoped, HowEnded::Completed);
    let role = thread_row(&w, &scoped).role.expect("the premise: in a role");
    moved_before(&w, &db, &scoped, &launch, &role, true);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Archived, "the premise: archived");

    // The item moves to the other project's outcome.
    w.ok(w.member(), command("item.move", json!({ "item": item, "outcome": elsewhere })));
    let item_row = w.store.find::<Item>(item.as_str()).unwrap().unwrap();
    assert_eq!(item_row.project.as_ref(), Some(&other), "the premise: moved");
    assert_eq!(thread_row(&w, &scoped).project.as_ref(), Some(&launch), "the premise: the worker stays");
    drain(&mut w, &launch);
    let other_before = waiting_in(&w, &other);

    // The answer: told through the project's own scope.
    w.ok(w.member(), answer(&ask.id, "Yes, the bigger one"));
    let live = told_for_project(&w, &launch, &scoped);
    assert_ne!(live, scoped);
    assert!(
        w.store.all::<Thread>().unwrap().iter().all(|t| t.project.as_ref() != Some(&launch) || t.id == scoped || t.origin.hub_scope() != Some(&ReactionScope::Item { item: item.clone() })),
        "no worker opened in the project for the moved item"
    );
    assert_eq!(waiting_in(&w, &other), other_before, "the project the item went to is told nothing");

    // A message a thread of the project writes to it: the same.
    drain(&mut w, &launch);
    let sent = w.ok(World::agent(&worker), say(&scoped, "Notes drafted."));
    let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
    assert_eq!(queued.len(), 1, "{:?}", sent.events);
    assert_eq!(queued[0].detail["rerouted_from"], json!(scoped.to_string()));
    let rerouted: ThreadId = queued[0].row.id.parse().unwrap();
    assert_eq!(told_for_project(&w, &launch, &scoped), rerouted);
    assert_eq!(waiting_in(&w, &other), other_before, "the project the item went to is told nothing");
}

// ------------------------------------------- a file taken back after a move

/// A file as the hub keeps it.
fn kept(name: &str) -> AttachmentMeta {
    let id: AttachmentId = format!("att_{}", ulid::Ulid::new()).parse().unwrap();
    AttachmentMeta {
        id: id.clone(),
        sha256: "cd".repeat(32),
        size: 1_000,
        mime: "application/pdf".into(),
        declared_mime: None,
        name: name.into(),
        class: AttachmentClass::Pdf,
        dims: None,
        runs_at: None,
        path: format!("attachments/{id}/{name}"),
        derivatives: Vec::new(),
        pages: None,
        encrypted: false,
    }
}

/// An answer in words with `file` attached to its note, as the hub fills
/// it in.
fn answer_with(ask: &AskId, words: &str, file: &AttachmentMeta) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        ask: ask.clone(),
        part: "p1".into(),
        value: serde_json::from_value(json!({ "kind": "text", "text": words })).unwrap(),
        note: String::new(),
        through: "the app".into(),
        expect_rev: None,
        kept_files: vec![file.clone()],
        note_files: vec![file.id.clone()],
        note_stored: vec![StoredFile::from(file)],
        note_refs: Vec::new(),
    })
}

fn take_back(ask: &AskId) -> Command {
    Command::AskTakeBack(AskTakeBack { ask: ask.clone(), part: "p1".into() })
}

/// Whether `file` waits to be handed to `thread`.
fn handed(w: &World, thread: &ThreadId, file: &AttachmentMeta) -> bool {
    thread_row(w, thread).queued.iter().any(|m| m.attachments.iter().any(|a| a.id == file.id))
}

/// No thread of `project` has `file` waiting.
fn nowhere_in(w: &World, project: &ProjectId, file: &AttachmentMeta) -> bool {
    w.store.all::<Thread>().unwrap().iter().filter(|t| t.project.as_ref() == Some(project)).all(|t| !t.queued.iter().any(|m| m.attachments.iter().any(|a| a.id == file.id)))
}

/// An item's hidden worker of `launch`, archived with its ask still open
/// (as a record keeps it: `thread.archive` would withdraw it), and an
/// outcome of `other`'s the item may move to.
struct ArchivedAsking {
    launch: ProjectId,
    other: ProjectId,
    elsewhere: OutcomeId,
    item: ItemId,
    scoped: ThreadId,
    ask: Ask,
}

fn archived_asking(w: &mut World, db: &Path) -> ArchivedAsking {
    let launch = w.project("Spring launch");
    let other = w.project("Other work");
    let outcome = w.outcome(&launch, "The press kit");
    let elsewhere = w.outcome(&other, "Their work");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    w.hive(&other);
    let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, "Draft the release notes", &workhorse)));
    let Output::Filed { item, .. } = &filed.output else { panic!("filing gave {:?}", filed.output) };
    let item = item.clone();
    let told = told_in(&filed.events);
    assert_eq!(told.len(), 1, "{:?}", filed.events);
    let scoped = told[0].clone();
    assert_eq!(thread_row(w, &scoped).origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }), "the premise: the item's worker");
    run(w, &scoped);
    let ask = raised(&w.ok(World::agent(&scoped), question(&scoped, "Which venue?")));
    end(w, &scoped, HowEnded::Completed);
    let role = thread_row(w, &scoped).role.expect("the premise: in a role");
    moved_before(w, db, &scoped, &launch, &role, true);
    assert_eq!(thread_row(w, &scoped).state, ThreadState::Archived, "the premise: archived");
    ArchivedAsking { launch, other, elsewhere, item, scoped, ask }
}

fn move_item(w: &mut World, s: &ArchivedAsking) {
    w.ok(w.member(), command("item.move", json!({ "item": s.item, "outcome": s.elsewhere })));
    let item_row = w.store.find::<Item>(s.item.as_str()).unwrap().unwrap();
    assert_eq!(item_row.project.as_ref(), Some(&s.other), "the premise: moved");
    assert_eq!(thread_row(w, &s.scoped).project.as_ref(), Some(&s.launch), "the premise: the worker stays");
}

/// A file answered to an archived item worker while its item was still
/// the project's waits on a live worker of the item's scope there; the item
/// then moves to another project, the worker staying. The answer taken
/// back: the file comes out of what waits on that worker, never handed.
#[test]
fn a_file_taken_back_after_its_item_moved_comes_out_of_the_items_worker() {
    let (mut w, db, _scratch) = file_world("drop-told-before");
    let s = archived_asking(&mut w, &db);
    drain(&mut w, &s.launch);

    // Told while the item is still the project's: a worker of its scope.
    let file = kept("venue.pdf");
    w.ok(w.member(), answer_with(&s.ask.id, "The bigger one", &file));
    let live: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(&s.launch) && t.id != s.scoped && t.state != ThreadState::Archived && t.origin.hub_scope() == Some(&ReactionScope::Item { item: s.item.clone() }))
        .collect();
    assert_eq!(live.len(), 1, "the premise: one live worker of the item's: {live:?}");
    let live = live[0].id.clone();
    assert!(handed(&w, &live, &file), "the premise: the file waits on it");

    move_item(&mut w, &s);
    let row = thread_row(&w, &live);
    assert_eq!(row.project.as_ref(), Some(&s.launch), "the premise: it stays in the project");
    assert_ne!(row.state, ThreadState::Archived, "the premise: still live");
    assert!(handed(&w, &live, &file), "the premise: the file still waits on it");

    w.ok(w.member(), take_back(&s.ask.id));
    assert!(!handed(&w, &live, &file), "taken back, never handed: {:?}", thread_row(&w, &live).queued);
    assert!(nowhere_in(&w, &s.launch, &file), "nowhere in the project");
    assert!(nowhere_in(&w, &s.other, &file), "nor in the project the item went to");
}

/// The item moves to another project first; a file then answered to its
/// archived worker waits on the project's own check-in (`tell_ask_thread`
/// through the project's scope). The answer taken back: the file comes out
/// of what waits there.
#[test]
fn a_file_taken_back_after_it_was_told_through_the_projects_scope_comes_out_of_the_check_in() {
    let (mut w, db, _scratch) = file_world("drop-told-after");
    let s = archived_asking(&mut w, &db);
    move_item(&mut w, &s);
    drain(&mut w, &s.launch);
    let other_before = waiting_in(&w, &s.other);

    let file = kept("venue.pdf");
    w.ok(w.member(), answer_with(&s.ask.id, "The bigger one", &file));
    let check_in = told_for_project(&w, &s.launch, &s.scoped);
    assert_eq!(project_row(&w, &s.launch).check_in.as_ref(), Some(&check_in), "the premise: the project's check-in");
    assert!(handed(&w, &check_in, &file), "the premise: the file waits on it");
    assert_eq!(waiting_in(&w, &s.other), other_before, "the premise: the project the item went to is told nothing");

    w.ok(w.member(), take_back(&s.ask.id));
    assert!(!handed(&w, &check_in, &file), "taken back, never handed: {:?}", thread_row(&w, &check_in).queued);
    assert!(nowhere_in(&w, &s.launch, &file), "nowhere in the project");
    assert!(nowhere_in(&w, &s.other, &file), "nor in the project the item went to");
}
