//! `#31673`: the hub's writer stalled at every turn's end on a busy record.
//! A role's hub workers not yet through a turn (`starting_in_role`, read
//! for every role's room, for every ready item) led with the threads and
//! read every hub worker the workspace ever had; every helper of the
//! workspace was read whenever a policy-exempt thread held a claim; and
//! what is ready, and the project's `Busy`, were read several times over
//! for one turn's end, one tick and one check-in's digest.
//!
//! What they count is unchanged: a hub worker holding several claims takes
//! one slot; a policy-exempt lead's claims hold work back exactly while a
//! writing helper is at work under it (running, queued, or holding work or
//! a turn waiting between turns: #42904), each lead weighed on its own in one pass
//! (an archived helper ends the chain below it; one behind a sealed wall
//! is looked under, and what is under it straddles the wall);
//! a slot freed within the cooldown, or beside a check-in under way, only
//! marks the project, and its trailing edge opens once with what is ready;
//! the digest's free slots and lanes are what they were. And a record the
//! size of a busy hub's ends a turn, ticks and reads its check-in state
//! well within a debug build's budget.
//!
//! Run with `cargo test -p pill-record --test writer_stall_regression`.

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, CHECK_IN, EVENT_COALESCE_MS, MICRO_DIGEST_HEAD, TOLD};
use rusqlite::types::Value as Sql;
use rusqlite::Connection;
use serde_json::{json, Value};

/// The most one turn's end, one tick, or one read of the check-in's state
/// may take on the busy record, in a debug build (the best of three). Far
/// under the stall (seconds a turn), with room for a loaded runner
/// (`cargo nextest --profile boat` runs many tests at once); what each
/// pass reads is held exactly by `hub::writer_stall_plan_tests`.
const BUDGET: Duration = Duration::from_millis(1_500);

/// What the hub tells a check-in opened for work that waited.
const PENDING: &str = "Work came while a check-in ran or just after one";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": at_once })));
}

fn set_policy(w: &mut World, project: &ProjectId, mut args: Value) {
    args["project"] = json!(project);
    w.ok(w.member(), command("project.set_check_in_policy", args));
}

/// An item held for `role`, touching `touches`, in `lanes`; the hub's to
/// start only when `auto`.
fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId, auto: bool, touches: &[&str], lanes: &[&str]) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(auto);
    file.touches = touches.iter().map(|t| t.to_string()).collect();
    file.lanes = lanes.iter().map(|l| l.to_string()).collect();
    file
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

/// A launch project: its Hive, an outcome and its workhorse.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    (project, outcome, workhorse)
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The project's check-ins, oldest first.
fn check_ins(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN))
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// What the hub told a thread, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// One turn of `thread`, started and ended as `how`.
fn turn(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    let turn = thread_row(w, thread).turn;
    let reason = (how == HowEnded::Failed).then(|| "the harness refused".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
}

/// A role's room as the check-in's digest counts it: `(active, free)`.
fn room(w: &World, project: &ProjectId, role: &RoleId) -> (i64, Option<i64>) {
    let (digest, _) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let room = digest.roles.iter().find(|r| r.role == *role).unwrap_or_else(|| panic!("{role} not in {:?}", digest.roles));
    (room.active, room.free)
}

/// What holds a ready item back, as the check-in's digest says.
fn conflict(w: &World, project: &ProjectId, item: &ItemId) -> Option<String> {
    let (digest, text) = w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not ready in {text}")).conflict.clone()
}

/// The member files an item: its id, and what the change did.
fn files(w: &mut World, file: ItemFile) -> (ItemId, Applied) {
    let applied = w.ok(w.member(), Command::ItemFile(file));
    match &applied.output {
        Output::Filed { item, .. } => (item.clone(), applied),
        other => panic!("filing gave {other:?}"),
    }
}

fn dispatched(applied: &Applied) -> Vec<String> {
    events_of(&applied.events, EventKind::ItemDispatched).iter().map(|e| e.row.id.clone()).collect()
}

// ------------------------------------------- (1) starting_in_role's count

/// A worker the hub started holds one slot of its role however many open
/// items it claims, until a turn of it ends well; a failed turn keeps it.
#[test]
fn a_hub_worker_holding_several_claims_takes_one_slot() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 3);
    let (first, filed) = files(&mut w, held_for(&outcome, "First", &workhorse, true, &[], &[]));
    assert_eq!(dispatched(&filed), vec![first.to_string()], "the premise: the hub starts it");
    let worker = w.item(&first).claim.unwrap().thread;
    assert_eq!(room(&w, &project, &workhorse), (1, Some(2)), "the started worker takes a slot");

    // Two more claims by the same worker, by hand: still one slot.
    for title in ["Second", "Third"] {
        let (more, _) = w.file(w.member(), held_for(&outcome, title, &workhorse, false, &[], &[]));
        claim(&mut w, &worker, &more);
    }
    assert_eq!(room(&w, &project, &workhorse), (1, Some(2)), "one worker, one slot, whatever it claims");
    assert_eq!(w.store.check_in_free_slots(&project, w.now).unwrap(), 2);

    // A failed turn keeps the slot while it holds its claims.
    turn(&mut w, &worker, HowEnded::Failed);
    assert_eq!(room(&w, &project, &workhorse), (1, Some(2)), "a failing worker keeps its room");

    // A turn that went well frees it.
    turn(&mut w, &worker, HowEnded::Completed);
    assert_eq!(room(&w, &project, &workhorse), (0, Some(3)), "through a turn: its room is free");
}

// ------------------------------- (2) helpers under policy-exempt leads

/// A project with a workhorse and a Docs role its policy exempts.
fn with_docs() -> (World, ProjectId, OutcomeId, RoleId, RoleId) {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 16);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_at_once(&mut w, &docs, 16);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs] }));
    (w, project, outcome, workhorse, docs)
}

/// A helper under `parent`: the member's (a writing role of its own), or,
/// in `role`, started by `parent`.
fn helper_under(w: &mut World, project: &ProjectId, parent: &ThreadId, role: Option<&RoleId>, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let by = match role {
        Some(role) => {
            create.role = Some(role.clone());
            World::agent(parent)
        }
        None => w.member(),
    };
    made(&w.ok(by, Command::ThreadCreate(create)))
}

/// `thread` at work between turns: its harness holds background work, as
/// its node says, so a writing helper holds its lead's claim (#42904: an
/// idle one, its turn done and nothing waiting, holds nothing).
fn at_work(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let row = thread_row(w, thread);
    assert!(row.holds_work && row.state != ThreadState::Archived, "the premise: at work");
}

/// A writing helper under `parent`, at work ([`at_work`]).
fn writer_under(w: &mut World, project: &ProjectId, parent: &ThreadId, title: &str) -> ThreadId {
    let writer = helper_under(w, project, parent, None, title);
    at_work(w, &writer);
    writer
}

/// Several policy-exempt leads weighed in one pass, each against its own
/// helpers only, one of them holding two claims: a writing helper two
/// links down under one holds that lead's claim alone; a read-only helper
/// with a writer under it, an exempt one with nothing under it, an
/// archived writer and an idle one hold nothing; and the lead with two
/// claims holds both or neither.
#[test]
fn each_exempt_lead_is_weighed_by_its_own_helpers_in_one_pass() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| {
        r.scope = scope;
        r.reads_only = true;
    });
    let trees = ["svc/alpha/src/lib.rs", "svc/beta/src/lib.rs", "svc/gamma/src/lib.rs", "svc/delta/src/lib.rs"];
    let leads: Vec<ThreadId> = (0..4).map(|n| w.thread_in(&project, &docs, &format!("Docs lead {n}"))).collect();
    for (lead, tree) in leads.iter().zip(trees) {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Document {tree}"), &docs, false, &[tree], &[]));
        claim(&mut w, lead, &item);
    }
    // The last lead holds a second claim, on a tree of its own.
    let (second, _) = w.file(w.member(), held_for(&outcome, "Document epsilon", &docs, false, &["svc/epsilon/src/lib.rs"], &[]));
    claim(&mut w, &leads[3], &second);

    // Lead 0: an exempt helper, a writer under it (two links down).
    let middle = helper_under(&mut w, &project, &leads[0], Some(&docs), "An exempt helper");
    writer_under(&mut w, &project, &middle, "A writer two down");
    // Lead 1: a read-only helper, a writer under it.
    let reading = helper_under(&mut w, &project, &leads[1], Some(&reviewer), "A reading helper");
    writer_under(&mut w, &project, &reading, "A writer under a reader");
    // Lead 2: an exempt helper alone, a writer archived, and a writer
    // idle (its turn done, nothing to bring it back), beside lead 0's and
    // lead 3's writers at work.
    helper_under(&mut w, &project, &leads[2], Some(&docs), "An exempt helper alone");
    let archived = writer_under(&mut w, &project, &leads[2], "A writer, archived");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: archived.clone() }));
    assert_eq!(thread_row(&w, &archived).state, ThreadState::Archived);
    let resting = helper_under(&mut w, &project, &leads[2], None, "A writer, idle");
    let row = thread_row(&w, &resting);
    assert!(matches!(row.state, ThreadState::Warm | ThreadState::Asleep) && !row.holds_work && row.queued.is_empty(), "the premise: idle");
    // Lead 3: none yet.

    let beside: Vec<ItemId> = ["svc/alpha/src/lib.rs", "svc/beta/src/lib.rs", "svc/gamma/src/lib.rs", "svc/delta/src/lib.rs", "svc/epsilon/src/lib.rs"]
        .iter()
        .map(|tree| w.file(w.member(), held_for(&outcome, &format!("Beside {tree}"), &workhorse, false, &[tree], &[])).0)
        .collect();
    // Past the startup grace of the items' own Hive workers (each item
    // filed opened one, told of it, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);
    let held = |w: &World| beside.iter().map(|item| conflict(w, &project, item).is_some()).collect::<Vec<_>>();
    assert_eq!(held(&w), vec![true, false, false, false, false], "only lead 0's writer holds, and only its lead's claim");
    assert!(conflict(&w, &project, &beside[0]).unwrap().contains("svc/alpha/src/lib.rs"), "{:?}", conflict(&w, &project, &beside[0]));

    // A writer under lead 3: both its claims hold, nothing else changes.
    writer_under(&mut w, &project, &leads[3], "A writer under lead 3");
    assert_eq!(held(&w), vec![true, false, false, true, true], "a lead with two claims holds both");
}

/// A lead's claim with an exempt helper under it, and a writer under
/// that: the writer holds the claim while the helper is live; the helper
/// archived ends the chain below it (helpers are read not archived), so
/// the writer, live and still its helper, holds nothing back.
#[test]
fn a_writer_under_an_archived_helper_never_holds_the_leads_claim() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let lead = w.thread_in(&project, &docs, "Docs lead");
    let (item, _) = w.file(w.member(), held_for(&outcome, "Document zeta", &docs, false, &["svc/zeta/src/lib.rs"], &[]));
    claim(&mut w, &lead, &item);
    let middle = helper_under(&mut w, &project, &lead, Some(&docs), "An exempt helper");
    let writer = writer_under(&mut w, &project, &middle, "A writer under it");
    let (beside, _) = w.file(w.member(), held_for(&outcome, "Beside zeta", &workhorse, false, &["svc/zeta/src/lib.rs"], &[]));
    // Past the startup grace of the items' own Hive workers (each item
    // filed opened one, told of it, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);
    let held = conflict(&w, &project, &beside);
    assert!(held.as_deref().is_some_and(|why| why.contains("svc/zeta/src/lib.rs")), "the premise: held while the writer works under a live helper, {held:?}");

    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: middle.clone() }));
    assert_eq!(thread_row(&w, &middle).state, ThreadState::Archived, "the premise: the helper archived");
    let below = thread_row(&w, &writer);
    assert!(below.state != ThreadState::Archived && below.holds_work, "the premise: the writer under it is not, and is still at work");
    assert_eq!(below.parent.map(|p| (p.thread, p.parent_as)), Some((middle.clone(), ParentAs::Helper)), "the premise: still its helper");
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(lead.clone()), "the premise: the lead still holds its claim");
    assert_eq!(conflict(&w, &project, &beside), None, "an archived helper cuts the chain: the lead's claim holds nothing back");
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
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Compartments { compartments: vec![vault] }, ..Reach::nowhere() }),
            force: true,
            inherit: false,
        }),
    );
    w.place("The office machine", 16);
}

/// A lead's claim with a writing helper under it, and a writer under that
/// helper in the lead's project. The helper moved behind a sealed wall
/// says nothing, and neither does the writer below it: a thread is seen
/// by every side of its chain (`reaching_of`: "a sealed thread in the
/// middle of a chain is never skipped"), so the writer, though in the
/// lead's project, straddles the wall and is not the project's work. The
/// walk still looks under the walled helper (one not seen is still looked
/// under), and finds no writer the work sees: the lead's claim holds
/// nothing back. The helper moved back, both are seen and hold it again.
#[test]
fn a_writer_under_a_helper_behind_a_sealed_wall_straddles_it_and_holds_nothing() {
    let (mut w, project, outcome, workhorse, docs) = with_docs();
    let sealed = w.project("Client A");
    seal(&mut w, &sealed);
    let lead = w.thread_in(&project, &docs, "Docs lead");
    let (item, _) = w.file(w.member(), held_for(&outcome, "Document eta", &docs, false, &["svc/eta/src/lib.rs"], &[]));
    claim(&mut w, &lead, &item);
    let walled = writer_under(&mut w, &project, &lead, "A writing helper");
    let writer = writer_under(&mut w, &project, &walled, "A writer under it");
    let (beside, _) = w.file(w.member(), held_for(&outcome, "Beside eta", &workhorse, false, &["svc/eta/src/lib.rs"], &[]));
    // Past the startup grace of the items' own Hive workers (each item
    // filed opened one, told of it, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);
    assert!(conflict(&w, &project, &beside).is_some(), "the premise: held while seen helpers write");

    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: walled.clone(), project: Some(sealed.clone()) }));
    let moved = thread_row(&w, &walled);
    assert_eq!(moved.project.as_ref(), Some(&sealed), "the premise: moved behind the wall");
    assert_eq!(moved.parent.map(|p| (p.thread, p.parent_as)), Some((lead.clone(), ParentAs::Helper)), "the premise: still the lead's helper");
    assert!(moved.state != ThreadState::Archived && moved.holds_work, "the premise: not archived, still at work");
    let below = thread_row(&w, &writer);
    assert_eq!(below.project.as_ref(), Some(&project), "the premise: the writer under it stays in the lead's project");
    assert_eq!(below.parent.map(|p| (p.thread, p.parent_as)), Some((walled.clone(), ParentAs::Helper)), "the premise: still under the walled helper");
    assert!(below.state != ThreadState::Archived && below.holds_work, "the premise: the writer is live, at work");
    assert_eq!(conflict(&w, &project, &beside), None, "behind the wall, the helper and the writer under it say nothing");

    // Back out from behind the wall: both seen, the lead's claim held.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: walled.clone(), project: Some(project.clone()) }));
    let held = conflict(&w, &project, &beside);
    assert!(held.as_deref().is_some_and(|why| why.contains("svc/eta/src/lib.rs")), "seen again, its writers hold the lead's claim: {held:?}");
}

// ------------------------------------- (3) a slot freed: cooldown, edge

/// A bounded workhorse with room, one item only Hive places waiting for
/// it, and a worker of the role: each of the worker's turns frees a slot.
fn capacity_scene() -> (World, ProjectId, RoleId, ItemId, ThreadId) {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 4);
    let (waiting, _) = w.file(w.member(), held_for(&outcome, "Hand-placed", &workhorse, false, &[], &[]));
    let worker = w.thread_in(&project, &workhorse, "Worker");
    (w, project, workhorse, waiting, worker)
}

/// The schedule's check-in opens: told the digest, naming what is ready
/// (read once, as the check-in opened).
fn scheduled(w: &mut World, project: &ProjectId, waiting: &ItemId) -> ThreadId {
    let before = check_ins(w, project).len();
    for _ in 0..3 {
        drain(w, project);
        w.pass(10 * MINUTE);
        w.tick();
        if check_ins(w, project).len() > before {
            break;
        }
    }
    let opened = check_ins(w, project).pop().expect("the schedule opens a check-in");
    let text = told(w, &opened.id);
    assert!(text.contains(waiting.as_str()), "the digest names what is ready: {text}");
    opened.id
}

/// A slot freed within the cooldown of the last check-in only marks the
/// project, with no micro digest fired; its trailing edge opens once, told
/// what is ready; and the next slot freed past the cooldown fires the
/// capacity micro digest with its wake, as before.
#[test]
fn a_slot_freed_in_the_cooldown_marks_the_project_and_its_edge_opens_once() {
    let (mut w, project, workhorse, waiting, worker) = capacity_scene();
    let check_in = scheduled(&mut w, &project, &waiting);
    // Its turn ends now, failed: the cooldown runs from it, and a failed
    // turn took nothing it was shown in (`shown_and_seen`).
    turn(&mut w, &check_in, HowEnded::Failed);
    drain(&mut w, &project);
    let key = format!("capacity:{workhorse}");
    let opened = check_ins(&w, &project).len();

    // Within the cooldown: marked, nothing fired, nothing opened.
    w.pass(EVENT_COALESCE_MS / 3);
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ProjectMicroCheckIn).is_empty(), "{:?}", ended.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(events_of(&ended.events, EventKind::HiveTold).is_empty());
    assert_eq!(check_ins(&w, &project).len(), opened, "none opens in the cooldown");
    let row = project_row(&w, &project);
    assert!(row.dispatch_pending, "the project is marked");
    assert!(!row.micro_check_in_marks.last_fired.contains_key(&key), "no capacity digest fired: {:?}", row.micro_check_in_marks.last_fired);

    // Its trailing edge, past the cooldown: one check-in, told the line
    // and what is ready.
    w.pass(EVENT_COALESCE_MS);
    w.tick();
    let after = check_ins(&w, &project);
    assert_eq!(after.len(), opened + 1, "the trailing edge opens one");
    let text = told(&w, &after.last().unwrap().id);
    assert!(text.contains(PENDING) && text.contains(waiting.as_str()), "{text}");
    assert!(!project_row(&w, &project).dispatch_pending, "the mark is cleared");
    w.tick();
    assert_eq!(check_ins(&w, &project).len(), opened + 1, "once");

    // Past the cooldown, none under way: the capacity digest rides the wake.
    drain(&mut w, &project);
    w.pass(EVENT_COALESCE_MS + 1_000);
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    let micro = events_of(&ended.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", ended.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], "capacity_freed");
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    let text = told(&w, &thread);
    assert!(text.contains(MICRO_DIGEST_HEAD) && text.contains(waiting.as_str()) && text.contains("Room in `"), "{text}");
    assert!(project_row(&w, &project).micro_check_in_marks.last_fired.contains_key(&key), "marked fired once told");
}

/// A slot freed while the check-in runs marks the project for after it,
/// and fires no capacity digest into a check-in that cannot hear it.
#[test]
fn a_slot_freed_beside_a_running_check_in_fires_nothing() {
    let (mut w, project, workhorse, waiting, worker) = capacity_scene();
    let check_in = scheduled(&mut w, &project, &waiting);
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: check_in.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started);
    assert_eq!(thread_row(&w, &check_in).state, ThreadState::Running, "the premise: the check-in runs");
    w.pass(EVENT_COALESCE_MS * 2);
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ProjectMicroCheckIn).is_empty());
    let row = project_row(&w, &project);
    assert!(row.dispatch_pending, "marked for after the running check-in");
    assert!(!row.micro_check_in_marks.last_fired.contains_key(&format!("capacity:{workhorse}")));
}

// --------------------------------------------- (4) the digest, read once

/// The digest's free slots are its roles' free room summed, as the
/// scorecard counts them; its lanes count the claimed items; what the hub
/// holds back beside claimed work is not offered; and a ready item names
/// what holds it back.
#[test]
fn the_digest_counts_slots_lanes_and_what_is_ready_as_before() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 5);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_at_once(&mut w, &docs, 3);
    set_policy(&mut w, &project, json!({ "lane_limits": { "hot": 1, "cold": 2 } }));
    // Claimed: one hot item (by a writer), one cold.
    let writer = w.thread_in(&project, &workhorse, "Writer");
    let (hot, _) = w.file(w.member(), held_for(&outcome, "Hot work", &workhorse, false, &["crates/hot/src/a.rs"], &["hot"]));
    claim(&mut w, &writer, &hot);
    let (cold, _) = w.file(w.member(), held_for(&outcome, "Cold work", &workhorse, false, &[], &["cold"]));
    claim(&mut w, &writer, &cold);
    // Ready: one beside the claimed paths, one in no lane, one for docs.
    let (beside, _) = w.file(w.member(), held_for(&outcome, "Beside hot", &workhorse, false, &["crates/hot/src/a.rs"], &[]));
    let (free, _) = w.file(w.member(), held_for(&outcome, "Free", &workhorse, false, &[], &[]));
    let (for_docs, _) = w.file(w.member(), held_for(&outcome, "For docs", &docs, false, &[], &[]));
    // The hub's own, held back beside the claimed paths: not offered.
    let (auto, filed) = files(&mut w, held_for(&outcome, "Hub's, beside hot", &workhorse, true, &["crates/hot/src/a.rs"], &[]));
    assert!(dispatched(&filed).is_empty(), "the premise: held back beside claimed work");
    // Past the startup grace of the items' own Hive workers (each item
    // filed opened one, told of it, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let summed: i64 = digest.roles.iter().filter_map(|r| r.free).sum();
    assert_eq!(i64::from(digest.free_slots), summed, "{text}");
    assert_eq!(digest.free_slots, w.store.check_in_free_slots(&project, w.now).unwrap(), "{text}");
    assert_eq!(digest.free_slots, 5 + 3, "{text}");
    let lanes: Vec<(String, u32, u32)> = digest.lanes.iter().map(|l| (l.lane.clone(), l.used, l.limit)).collect();
    assert_eq!(lanes, vec![("cold".to_owned(), 1, 2), ("hot".to_owned(), 1, 1)], "{text}");
    let ready: Vec<&ItemId> = digest.ready.iter().map(|r| &r.item).collect();
    for item in [&beside, &free, &for_docs] {
        assert!(ready.contains(&item), "{item} ready: {text}");
    }
    assert!(!ready.contains(&&auto), "the hub holds its own back: {text}");
    assert_eq!(digest.ready_count, 3, "{text}");
    assert!(conflict(&w, &project, &beside).is_some_and(|why| why.contains("crates/hot/src/a.rs")), "{text}");
    assert_eq!(conflict(&w, &project, &free), None);
}

// --------------------------------------------------- (5) a busy record

/// A test's folder, removed with everything in it when the test ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A typed id of `prefix`, the `n`th.
fn id(prefix: &str, n: u64) -> String {
    let scattered = (u128::from(n).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5bd1_e995) & ((1u128 << 80) - 1);
    format!("{prefix}{}", ulid::Ulid::from_parts(1_790_000_000_000 + n, scattered))
}

/// A copy of a row the record made, under a new id, with `body` fields and
/// `cols` columns set as given: every other column as the row had it.
fn clone_row(raw: &Connection, table: &str, from: &str, to: &str, body: &[(&str, Value)], cols: &[(&str, Sql)]) {
    let names: Vec<String> = raw
        .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let list = names.iter().map(|name| format!("\"{name}\"")).collect::<Vec<_>>().join(", ");
    let mut values: Vec<Sql> = raw
        .query_row(&format!("SELECT {list} FROM {table} WHERE id = ?"), [from], |row| (0..names.len()).map(|n| row.get::<_, Sql>(n)).collect())
        .unwrap();
    for (n, name) in names.iter().enumerate() {
        match name.as_str() {
            "id" => values[n] = Sql::Text(to.to_owned()),
            // A thread's board handle is its own: each copy gets one.
            "handle" => values[n] = Sql::Text(format!("copy-{to}")),
            "body" => {
                let Sql::Text(text) = &values[n] else { panic!("{table}: a body is text") };
                let mut parsed: Value = serde_json::from_str(text).unwrap();
                parsed["id"] = json!(to);
                if parsed.get("handle").is_some_and(|h| !h.is_null()) {
                    parsed["handle"] = json!(format!("copy-{to}"));
                }
                for (field, value) in body {
                    parsed[*field] = value.clone();
                }
                values[n] = Sql::Text(parsed.to_string());
            }
            other => {
                if let Some((_, value)) = cols.iter().find(|(col, _)| *col == other) {
                    values[n] = value.clone();
                }
            }
        }
    }
    let marks = vec!["?"; values.len()].join(", ");
    raw.prepare_cached(&format!("INSERT INTO {table} ({list}) VALUES ({marks})"))
        .unwrap()
        .execute(rusqlite::params_from_iter(values.iter()))
        .unwrap();
}

/// The best of three runs of `timed`, each after `setup` (not timed).
fn best_of_three(w: &mut World, what: &str, mut setup: impl FnMut(&mut World), mut timed: impl FnMut(&mut World)) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..3 {
        setup(w);
        let at = Instant::now();
        timed(w);
        best = best.min(at.elapsed());
    }
    eprintln!("{what}: best {best:?}");
    best
}

/// A record the size of a busy hub's: 2,000 hub workers of the workhorse
/// the hub started over time (most archived, the rest through a turn,
/// a few still holding claims), 300 ready items held for the bounded
/// workhorse that only Hive places, and 40 policy-exempt Docs leads each
/// holding a claim, half with a writing helper under them: of those 20,
/// five at work holding background work and five brought back by a job
/// of their own under way (each weighed for sight), and ten idle (read
/// past, with what brings an idle helper back read once a pass). A turn's
/// end, a tick and a read of the check-in's state each stay within
/// [`BUDGET`].
#[test]
fn a_busy_record_ends_a_turn_ticks_and_reads_its_check_in_within_budget() {
    let dir = std::env::temp_dir().join(format!("pill-writer-stall-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let _scratch = Scratch(dir.clone());
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let (project, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 60);
    let scope = Scope::Project { project: project.clone() };
    let docs = w.role("Docs", |r| r.scope = scope);
    set_at_once(&mut w, &docs, 64);
    set_policy(&mut w, &project, json!({ "path_conflict_exempt_roles": [docs] }));

    // The rows to copy: a hub worker holding its item, an item only Hive
    // places, a Docs lead holding an item, and a writing helper under it.
    let (started, filed) = files(&mut w, held_for(&outcome, "Started by the hub", &workhorse, true, &[], &[]));
    assert_eq!(dispatched(&filed), vec![started.to_string()], "the premise: the hub starts it");
    let hub_worker = w.item(&started).claim.unwrap().thread;
    let (waiting, _) = w.file(w.member(), held_for(&outcome, "Hand-placed", &workhorse, false, &[], &[]));
    let lead = w.thread_in(&project, &docs, "Docs lead");
    let (documented, _) = w.file(w.member(), held_for(&outcome, "Document it", &docs, false, &["svc/docs/src/lib.rs"], &[]));
    claim(&mut w, &lead, &documented);
    let helper = helper_under(&mut w, &project, &lead, None, "A writer under the lead");
    // A job under way, started in a turn of a thread of its own: the row
    // a writer's job is copied from.
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
    );
    let jobber = w.thread_in(&project, &workhorse, "Job runner");
    let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: jobber.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
    let start = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: jobber.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false });
    let job: JobId = made(&w.ok(World::agent(&jobber), start));
    assert!(matches!(w.store.find::<Job>(job.as_str()).unwrap().unwrap().state, JobState::Queued | JobState::Running), "the premise: under way");
    let its_turn = thread_row(&w, &jobber).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: jobber.clone(), turn: its_turn, how: HowEnded::Completed, reason: None })).unwrap();
    let worker = w.thread_in(&project, &workhorse, "Worker");
    // A turn of it, so its row says how a turn that went well is kept.
    turn(&mut w, &worker, HowEnded::Completed);
    drain(&mut w, &project);

    let raw = Connection::open(&path).unwrap();
    raw.execute_batch("BEGIN").unwrap();
    let claim_of = |item: &ItemId| -> Value {
        let body: String = raw.query_row("SELECT body FROM r_item WHERE id = ?", [item.as_str()], |r| r.get(0)).unwrap();
        serde_json::from_str::<Value>(&body).unwrap()["claim"].clone()
    };
    let (hub_claim, lead_claim) = (claim_of(&started), claim_of(&documented));
    let went_well: Value = {
        let body: String = raw.query_row("SELECT body FROM r_thread WHERE id = ?", [worker.as_str()], |r| r.get(0)).unwrap();
        serde_json::from_str::<Value>(&body).unwrap()["last_turn"].clone()
    };
    assert_eq!(went_well["how"], "completed", "the premise: {went_well}");
    let mut n = 0u64;
    let mut next = |prefix: &str| {
        n += 1;
        id(prefix, n)
    };
    for k in 0..2_000u64 {
        let thread = next("thr_");
        // Most archived; the rest asleep through a turn; every 100th still
        // holding a claim with no turn yet (it counts in the role's room).
        let (state, holds) = match k % 100 {
            0 => ("asleep", true),
            1..=9 => ("asleep", false),
            _ => ("archived", false),
        };
        let mut body = vec![("state", json!(state)), ("queued", json!([]))];
        if !holds {
            body.push(("last_turn", went_well.clone()));
        }
        clone_row(&raw, "r_thread", hub_worker.as_str(), &thread, &body, &[("state", Sql::Text(state.into()))]);
        if holds {
            let item = next("itm_");
            let mut claim = hub_claim.clone();
            claim["thread"] = json!(thread);
            clone_row(&raw, "r_item", started.as_str(), &item, &[("claim", claim)], &[("claim_thread", Sql::Text(thread.clone()))]);
        }
    }
    for _ in 0..300 {
        let item = next("itm_");
        clone_row(&raw, "r_item", waiting.as_str(), &item, &[], &[]);
    }
    for k in 0..40u64 {
        let copy = next("thr_");
        clone_row(&raw, "r_thread", lead.as_str(), &copy, &[("queued", json!([]))], &[]);
        let item = next("itm_");
        let mut claim = lead_claim.clone();
        claim["thread"] = json!(copy);
        clone_row(&raw, "r_item", documented.as_str(), &item, &[("claim", claim)], &[("claim_thread", Sql::Text(copy.clone()))]);
        if k % 2 == 0 {
            let under = next("thr_");
            // Of the 20 writers: one in four holding background work, one in
            // four with a job of its own under way, the rest idle.
            let mut body = vec![("parent", json!({ "thread": copy, "as": "helper" })), ("queued", json!([]))];
            match (k / 2) % 4 {
                0 => body.push(("holds_work", json!(true))),
                1 => {
                    let copied = next("job_");
                    clone_row(&raw, "r_job", job.as_str(), &copied, &[("thread", json!(under)), ("notify_thread", json!(under))], &[("thread", Sql::Text(under.clone()))]);
                }
                _ => {}
            }
            clone_row(&raw, "r_thread", helper.as_str(), &under, &body, &[]);
        }
    }
    raw.execute_batch("COMMIT").unwrap();
    drop(raw);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(digest.ready_count >= 300, "the premise: the hand-placed items are ready, {}: {text}", digest.ready_count);
    let (active, free) = room(&w, &project, &workhorse);
    assert_eq!(active, 1 + 20, "the premise: the original hub worker and the 20 copies holding claims, {active}");
    assert!(free.is_some_and(|f| f > 2), "the premise: room in the workhorse, {free:?}");

    // A turn's end in the bounded role with room and Hive's work waiting,
    // past the cooldown, none under way: it counts the room, the micro
    // digest and opens a check-in told what is ready.
    let ended = best_of_three(
        &mut w,
        "hub.turn_ended",
        |w| {
            drain(w, &project);
            w.pass(EVENT_COALESCE_MS + 1_000);
            let wanted = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
            assert_eq!(wanted.output, Output::Started, "{:?}", wanted.output);
        },
        |w| {
            let turn = thread_row(w, &worker).turn;
            w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
        },
    );
    // The hub's tick, a scheduled check-in coming due on it.
    let ticked = best_of_three(
        &mut w,
        "store.tick",
        |w| {
            drain(w, &project);
            w.pass(10 * MINUTE);
        },
        |w| {
            w.tick();
        },
    );
    let read = best_of_three(
        &mut w,
        "project.check_in_state",
        |_| {},
        |w| {
            w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
        },
    );
    assert!(ended < BUDGET, "a turn's end took {ended:?}");
    assert!(ticked < BUDGET, "a tick took {ticked:?}");
    assert!(read < BUDGET, "the check-in's state took {read:?}");
}
