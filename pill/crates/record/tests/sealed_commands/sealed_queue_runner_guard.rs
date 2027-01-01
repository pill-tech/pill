//! A place in the queue, and a hold on a resource, are kept behind sealed
//! walls both ways (`#8442` L-B; `itm_01M9MPBG9GVAG0V1SRPN7DYF6F`).
//!
//! `queue.run_next`, `queue.move`, `queue.cancel`, `resource.take` and
//! `resource.give_back` are anyone's commands, and each names who waits or
//! holds (`who`, `by`). From a thread, that runner must be a thread or a
//! job it sees: one across a wall in either direction (open to sealed,
//! sealed to open, one sealed compartment to another), any other runner a
//! straddler names, a conversation the assistant holds from it (the
//! owner's, a contact's), or a job whose thread is gone, reads word for
//! word as a ghost (no thread, no job), whether it waits in the queue or
//! not, so no thread runs, moves or cancels another wall's wait, nor
//! learns whether one is queued there. A seen runner's entry that waits
//! for room the thread does not see reads as no entry, word for word as
//! one never queued. Nothing changes on a refusal. Its own wait, and its
//! own job's, every thread controls, a straddler too. Another's it controls
//! only where it manages that thread (`run::may_manage_thread`): one it
//! started, any of its project's for its Hive, any it sees for work outside
//! projects. A sibling's wait is refused, in the same words whether or not
//! one is queued there.
//!
//! Every command here is written as a tool call is (`name` and `args`), so
//! the file reads the same against a record from before the fix.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_queue_runner_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_RESOURCE: &str = "res_01JD0000000000000000000000";
const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_JOB: &str = "job_01JD0000000000000000000000";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// Refused as a row of `kind` that is not there, naming the id it was
/// given, word for word as `missing` is for the other id.
fn hidden_as(kind: RowKind, kept: &Rejected, kept_id: &str, missing: &Rejected, missing_id: &str, what: &str) {
    let (Rejected::NotFound { row: kept_row }, Rejected::NotFound { row: missing_row }) = (kept, missing) else {
        panic!("{what}: refused as {kept:?} and {missing:?}, not both as nothing");
    };
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (kind, kept_id), "{what}: {kept:?}");
    assert_eq!((missing_row.kind, missing_row.id.as_str()), (kind, missing_id), "{what}: {missing:?}");
    assert_eq!(
        format!("{kept} | {kept:?} | {}", serde_json::to_string(kept).unwrap()).replace(kept_id, "<id>"),
        format!("{missing} | {missing:?} | {}", serde_json::to_string(missing).unwrap()).replace(missing_id, "<id>"),
        "{what}: what the caller may not see and what is not there read apart"
    );
}

/// What a refusal could have changed: every resource, queue entry, thread
/// and job.
fn snapshot(w: &World) -> String {
    let rows = (
        serde_json::to_value(w.store.all::<Resource>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<QueueEntry>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Thread>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Job>().unwrap()).unwrap(),
    );
    serde_json::to_string(&rows).unwrap()
}

/// `kept` and `gone` refused alike by `by`, as no row of `kind`; nothing is
/// recorded either way.
#[allow(clippy::too_many_arguments)]
fn refused_alike(w: &mut World, by: &Actor, kept: Command, gone: Command, kind: RowKind, kept_id: &str, gone_id: &str, what: &str) {
    let before = snapshot(w);
    let refused = w.refused(by.clone(), kept);
    let missing = w.refused(by.clone(), gone);
    hidden_as(kind, &refused, kept_id, &missing, gone_id, what);
    for name in ["Client", "Spring launch", "Rival", "vault", "plotter"] {
        assert!(!format!("{refused} {refused:?}").contains(name), "{what}: names {name}: {refused}");
    }
    assert_eq!(snapshot(w), before, "{what}: nothing was recorded");
}

fn compartments(of: &[&CompartmentId]) -> Value {
    json!({ "projects": { "kind": "compartments", "compartments": of }, "threads": { "kind": "none" } })
}

fn only(projects: &[&ProjectId]) -> Value {
    json!({ "projects": { "kind": "only", "projects": projects }, "threads": { "kind": "none" } })
}

fn everywhere() -> Value {
    json!({})
}

fn resource(w: &mut World, name: &str, at_once: u32, reach: Value) -> ResourceId {
    made(&w.ok(w.member(), command("resource.add", json!({ "name": name, "at_once": at_once, "reach": reach }))))
}

fn by_thread(thread: &str) -> Value {
    json!({ "kind": "thread", "thread": thread })
}

fn by_job(job: &str) -> Value {
    json!({ "kind": "job", "job": job })
}

fn take(resource: &str, by: Option<Value>) -> Command {
    match by {
        Some(by) => command("resource.take", json!({ "resource": resource, "by": by })),
        None => command("resource.take", json!({ "resource": resource })),
    }
}

fn give_back(resource: &str, by: Option<Value>) -> Command {
    match by {
        Some(by) => command("resource.give_back", json!({ "resource": resource, "by": by })),
        None => command("resource.give_back", json!({ "resource": resource })),
    }
}

fn run_next(who: Value) -> Command {
    command("queue.run_next", json!({ "who": who }))
}

fn cancel(who: Value) -> Command {
    command("queue.cancel", json!({ "who": who }))
}

fn move_to(who: Value, resource: &str) -> Command {
    command("queue.move", json!({ "who": who, "to": { "kind": "resource", "resource": resource } }))
}

fn entry(w: &World, who: &Value) -> Option<QueueEntry> {
    let who: Runner = serde_json::from_value(who.clone()).unwrap();
    w.store.find::<QueueEntry>(&who.key()).unwrap()
}

/// An open project, two sealed compartments with a project each, a thread
/// on every side of the walls, and a queue on each side.
struct Walls {
    /// The open project.
    launch: ProjectId,
    rival_compartment: CompartmentId,
    /// An open project's thread, waiting for the open printer.
    worker: ThreadId,
    /// Another of the open project's, holding the open printer.
    writer: ThreadId,
    /// A sealed project's thread, waiting for the vault printer.
    inside: ThreadId,
    /// Another of the sealed project's, holding the vault printer.
    keeper: ThreadId,
    /// The other sealed compartment's thread.
    rival_thread: ThreadId,
    /// An open thread outside projects.
    home: ThreadId,
    /// An open project's thread under a sealed parent.
    straddler: ThreadId,
    /// A sealed thread's job, waiting for the vault printer.
    sealed_job: JobId,
    /// An open thread's job, waiting for the open printer.
    open_job: JobId,
    open: ResourceId,
    vaults: ResourceId,
}

fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
}

fn job_of(w: &mut World, thread: &ThreadId) -> JobId {
    made(&w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, secrets: Default::default(), notify_on_end: None, node: None, folder: None, if_allowed: false })))
}

fn walls(w: &mut World) -> Walls {
    let launch = w.project("Spring launch");
    let vault = w.project("Client books");
    let rival = w.project("Rival bid");
    let vault_compartment = seal(w, &vault, "Client");
    let rival_compartment = seal(w, &rival, "Rival");
    let worker = w.thread(Some(&launch), "Print the posters");
    let writer = w.thread(Some(&launch), "Write the copy");
    let inside = w.thread(Some(&vault), "Close the books");
    let keeper = w.thread(Some(&vault), "Keep the ledger");
    let rival_thread = w.thread(Some(&rival), "Price the bid");
    let home = w.thread(None, "Morning things");
    let mut create = new_thread(Some(&launch), "Straddles");
    create.parent = Some(ThreadParent { thread: inside.clone(), parent_as: ParentAs::Helper });
    let straddler: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let sealed_job = job_of(w, &inside);
    let open_job = job_of(w, &worker);
    let open = resource(w, "The shared printer", 1, everywhere());
    let vaults = resource(w, "The vault printer", 1, compartments(&[&vault_compartment]));
    // Each printer held, and three waiting on each side of the wall.
    w.ok(World::agent(&writer), take(open.as_str(), None));
    assert!(matches!(w.ok(World::agent(&worker), take(open.as_str(), None)).output, Output::Queued { .. }));
    assert!(matches!(w.ok(w.member(), take(open.as_str(), Some(by_job(open_job.as_str())))).output, Output::Queued { .. }));
    w.ok(World::agent(&keeper), take(vaults.as_str(), None));
    assert!(matches!(w.ok(World::agent(&inside), take(vaults.as_str(), None)).output, Output::Queued { .. }));
    assert!(matches!(w.ok(w.member(), take(vaults.as_str(), Some(by_job(sealed_job.as_str())))).output, Output::Queued { .. }));
    Walls { launch, rival_compartment, worker, writer, inside, keeper, rival_thread, home, straddler, sealed_job, open_job, open, vaults }
}

/// `queue.run_next`, `queue.cancel` and `queue.move` for `who`, the move
/// onto `to`.
fn queue_commands(who: &Value, to: &str) -> Vec<(&'static str, Command)> {
    vec![("queue.run_next", run_next(who.clone())), ("queue.cancel", cancel(who.clone())), ("queue.move", move_to(who.clone(), to))]
}

// ------------------------------------------------------- queue: who waits

/// Security (`#8442` L-B): a thread's `queue.run_next`, `queue.cancel` and
/// `queue.move` name who waits only when the thread sees it. A waiting
/// thread or job across a wall either way, of another sealed compartment,
/// or any other runner a straddler names, reads word for word as a ghost
/// (no thread or no job), so no wait is run next, cancelled or moved
/// across a wall, and nothing tells a queued runner from a ghost. Every
/// entry stays.
#[test]
fn queue_commands_name_only_a_runner_the_thread_sees() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let thread = |id: &ThreadId| (by_thread(id.as_str()), RowKind::Thread, id.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD);
    let job = |id: &JobId| (by_job(id.as_str()), RowKind::Job, id.to_string(), by_job(GHOST_JOB), GHOST_JOB);
    let cases = vec![
        ("an open thread naming a sealed thread", &walls.worker, thread(&walls.inside), &walls.open),
        ("an open thread naming a sealed job", &walls.worker, job(&walls.sealed_job), &walls.open),
        ("work outside projects naming a sealed thread", &walls.home, thread(&walls.inside), &walls.open),
        ("work outside projects naming a sealed job", &walls.home, job(&walls.sealed_job), &walls.open),
        ("a sealed thread naming an open thread", &walls.inside, thread(&walls.worker), &walls.vaults),
        ("a sealed thread naming an open job", &walls.keeper, job(&walls.open_job), &walls.vaults),
        ("another compartment's thread naming a sealed thread", &walls.rival_thread, thread(&walls.inside), &walls.open),
        ("another compartment's thread naming a sealed job", &walls.rival_thread, job(&walls.sealed_job), &walls.open),
        ("a straddler naming its root's compartment's job", &walls.straddler, job(&walls.sealed_job), &walls.open),
        ("a straddler naming its own project's thread", &walls.straddler, thread(&walls.worker), &walls.open),
        ("a straddler naming its own project's job", &walls.straddler, job(&walls.open_job), &walls.open),
    ];
    for (who, by, (kept, kind, kept_id, gone, gone_id), to) in cases {
        assert!(entry(&w, &kept).is_some(), "{who}: the runner named waits in the queue");
        for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(&kept, to.as_str()).into_iter().zip(queue_commands(&gone, to.as_str())) {
            refused_alike(&mut w, &World::agent(by), kept_cmd, gone_cmd, kind, &kept_id, gone_id, &format!("{who}: {name}"));
        }
    }
    for who in [by_thread(walls.worker.as_str()), by_thread(walls.inside.as_str()), by_job(walls.sealed_job.as_str()), by_job(walls.open_job.as_str())] {
        let entry = entry(&w, &who).unwrap_or_else(|| panic!("{who}: still waits"));
        assert!(entry.run_next.is_none(), "{who}: never run next across a wall");
    }
}

/// Security (`#8442` L-B, existence oracle): a sealed thread that waits in
/// the queue and one that does not read alike from across the wall, so
/// whether sealed work is queued is never told.
#[test]
fn a_queued_runner_across_a_wall_reads_as_one_not_queued() {
    let mut w = World::new();
    let walls = walls(&mut w);
    assert!(entry(&w, &by_thread(walls.keeper.as_str())).is_none(), "the keeper holds, it does not wait");
    for (name, make) in [("queue.run_next", run_next as fn(Value) -> Command), ("queue.cancel", cancel)] {
        refused_alike(
            &mut w,
            &World::agent(&walls.worker),
            make(by_thread(walls.inside.as_str())),
            make(by_thread(walls.keeper.as_str())),
            RowKind::Thread,
            walls.inside.as_str(),
            walls.keeper.as_str(),
            &format!("an open thread, a queued sealed thread and an idle one: {name}"),
        );
    }
}

/// Security (`#8442` L-B): a runner the thread sees, but whose entry waits
/// for room the thread does not see (a resource kept for that runner's
/// project), reads as no entry, word for word as a seen runner that never
/// queued. The entry stays.
#[test]
fn an_entry_waiting_for_room_kept_from_the_thread_reads_as_none() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print the posters");
    let writer = w.thread(Some(&launch), "Write the copy");
    let home = w.thread(None, "Morning things");
    let plotter = resource(&mut w, "The launch plotter", 1, only(&[&launch]));
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    w.ok(World::agent(&writer), take(plotter.as_str(), None));
    assert!(matches!(w.ok(World::agent(&worker), take(plotter.as_str(), None)).output, Output::Queued { .. }));
    let waits = by_thread(worker.as_str());
    let idle = by_thread(writer.as_str());
    assert!(entry(&w, &idle).is_none(), "the writer holds, it does not wait");
    for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(&waits, open.as_str()).into_iter().zip(queue_commands(&idle, open.as_str())) {
        refused_alike(
            &mut w,
            &World::agent(&home),
            kept_cmd,
            gone_cmd,
            RowKind::QueueEntry,
            &format!("thread:{worker}"),
            &format!("thread:{writer}"),
            &format!("work outside projects, an open thread's wait for its project's plotter: {name}"),
        );
    }
    // And `to` is still checked first: a resource kept from the thread
    // reads as none, whichever entry is named.
    refused_alike(&mut w, &World::agent(&home), move_to(waits.clone(), plotter.as_str()), move_to(idle.clone(), plotter.as_str()), RowKind::Resource, plotter.as_str(), plotter.as_str(), "work outside projects moves onto the plotter");
    let entry = entry(&w, &waits).expect("the worker still waits");
    assert!(entry.run_next.is_none(), "never run next by work the plotter does not reach");
    assert_eq!(entry.waits_for, Capacity::Resource { resource: plotter }, "never moved");
}

/// Positive controls: a thread runs next and cancels its own wait, its own
/// job's, and a wait of work it manages on room it sees, on either side of
/// a wall: its project's Hive any of the project's, a thread one it
/// started, work outside projects any it sees; the member always may.
#[test]
fn a_thread_controls_waits_it_manages() {
    let mut w = World::new();
    let walls = walls(&mut w);
    // Its own wait and its own job's.
    for (by, who) in [(&walls.worker, by_thread(walls.worker.as_str())), (&walls.worker, by_job(walls.open_job.as_str())), (&walls.inside, by_thread(walls.inside.as_str()))] {
        assert_eq!(w.ok(World::agent(by), run_next(who.clone())).output, Output::Done, "{who}: run next by its own");
        assert!(entry(&w, &who).unwrap().run_next.is_some(), "{who}: run next");
    }
    // Its project's Hive, inside a sealed compartment.
    let vault = w.store.find::<Thread>(walls.inside.as_str()).unwrap().unwrap().project.expect("its project");
    let vault_hive = w.hive(&vault);
    let sealed_job = by_job(walls.sealed_job.as_str());
    assert_eq!(w.ok(World::agent(&vault_hive), run_next(sealed_job.clone())).output, Output::Done);
    w.ok(World::agent(&vault_hive), cancel(sealed_job.clone()));
    assert!(entry(&w, &sealed_job).is_none(), "a sealed project's Hive cancels its job's wait");
    // Its project's Hive in open work moves it; work outside projects
    // cancels it.
    let worker = by_thread(walls.worker.as_str());
    let spare = resource(&mut w, "The spare printer", 1, everywhere());
    w.ok(World::agent(&walls.home), take(spare.as_str(), None));
    let launch_hive = w.hive(&walls.launch);
    w.ok(World::agent(&launch_hive), move_to(worker.clone(), spare.as_str()));
    assert_eq!(entry(&w, &worker).unwrap().waits_for, Capacity::Resource { resource: spare.clone() }, "moved by its Hive");
    w.ok(World::agent(&walls.home), cancel(worker.clone()));
    assert!(entry(&w, &worker).is_none(), "cancelled by work outside projects");
    // A helper's, by the worker that started it, and its job's.
    let mut create = new_thread(Some(&walls.launch), "Checks the proofs");
    create.parent = Some(ThreadParent { thread: walls.writer.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&walls.writer), Command::ThreadCreate(create)));
    let helpers_job = job_of(&mut w, &helper);
    for who in [by_thread(helper.as_str()), by_job(helpers_job.as_str())] {
        assert!(matches!(w.ok(w.member(), take(spare.as_str(), Some(who.clone()))).output, Output::Queued { .. }), "the premise: {who} waits");
        w.ok(World::agent(&walls.writer), run_next(who.clone()));
        w.ok(World::agent(&walls.writer), move_to(who.clone(), walls.open.as_str()));
        w.ok(World::agent(&walls.writer), cancel(who.clone()));
        assert!(entry(&w, &who).is_none(), "{who}: cancelled by the thread that started it");
    }
    // The member reaches any wait.
    let inside = by_thread(walls.inside.as_str());
    w.ok(w.member(), cancel(inside.clone()));
    assert!(entry(&w, &inside).is_none(), "the member cancels a sealed wait");
}

/// A worker runs next, moves and cancels no wait of a sibling's, nor of its
/// job's (`itm_01MADMVKYAJDDK1BCK49D2HGP7` N4): refused as not its own, as
/// `thread.interrupt` and `resource.take`'s `by` are, on either side of a
/// wall. In the same words for one that waits for room it sees, one that
/// waits for room kept from it and one that never queued, whatever a move
/// names as `to`, so a sibling learns nothing of its queue. Nor does a
/// helper its parent's, nor another project's Hive any. Nothing changes.
#[test]
fn a_worker_controls_no_siblings_wait() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let idler = w.thread(Some(&walls.launch), "Waits for nothing");
    let hidden = w.thread(Some(&walls.launch), "Plots the posters");
    let plotting = w.thread(Some(&walls.launch), "Plots the banners");
    // Kept for those three: the sibling that asks does not see it.
    let kept = resource(&mut w, "The plotter", 1, json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [plotting, hidden, walls.worker] } }));
    assert_eq!(w.ok(World::agent(&plotting), take(kept.as_str(), None)).output, Output::Started, "the premise: the plotter is held");
    assert!(matches!(w.ok(World::agent(&hidden), take(kept.as_str(), None)).output, Output::Queued { .. }), "the premise: it waits for the plotter");
    let mut create = new_thread(Some(&walls.launch), "Checks the posters");
    create.parent = Some(ThreadParent { thread: walls.worker.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&walls.worker), Command::ThreadCreate(create)));
    let other = w.project("Autumn launch");
    let others_hive = w.hive(&other);
    let cases = [
        ("a sibling's wait", &walls.writer, by_thread(walls.worker.as_str()), &walls.open),
        ("a sibling's job's wait", &walls.writer, by_job(walls.open_job.as_str()), &walls.open),
        ("a sibling's wait for room kept from it", &walls.writer, by_thread(hidden.as_str()), &walls.open),
        ("a sibling that never queued", &walls.writer, by_thread(idler.as_str()), &walls.open),
        ("a sibling's wait, onto room kept from it", &walls.writer, by_thread(walls.worker.as_str()), &kept),
        ("a sealed sibling's wait", &walls.keeper, by_thread(walls.inside.as_str()), &walls.vaults),
        ("a sealed sibling's job's wait", &walls.keeper, by_job(walls.sealed_job.as_str()), &walls.vaults),
        ("its parent's wait", &helper, by_thread(walls.worker.as_str()), &walls.open),
        ("another project's wait", &others_hive, by_thread(walls.worker.as_str()), &walls.open),
    ];
    let before = snapshot(&w);
    let mut words = std::collections::BTreeSet::new();
    for (what, by, who, to) in cases {
        for (name, cmd) in queue_commands(&who, to.as_str()) {
            match w.refused(World::agent(by), cmd) {
                Rejected::NotAllowed { reason } => words.insert(reason),
                other => panic!("{what}: {name}: {other:?}"),
            };
            assert_eq!(snapshot(&w), before, "{what}: {name}: nothing changed");
        }
    }
    assert_eq!(words.len(), 1, "told apart: {words:?}");
    assert!(words.iter().all(|reason| reason.starts_with("`who` names")), "{words:?}");
}

/// A straddler controls its own wait and its own job's, as every thread
/// does (`queued_room_seen` lets a thread's own runner pass): run next,
/// moved to another resource it sees, and cancelled. Any other runner it
/// names, its own project's included, still reads as a ghost.
#[test]
fn a_straddler_controls_its_own_wait_and_its_own_jobs() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let first = w.resource_for_every_wall("The straddler's printer", 1);
    let then = w.resource_for_every_wall("The straddler's second printer", 1);
    for held in [&first, &then] {
        assert_eq!(w.ok(World::agent(&walls.home), take(held.as_str(), None)).output, Output::Started);
    }
    let own_job = job_of(&mut w, &walls.straddler);
    let own = by_thread(walls.straddler.as_str());
    let job = by_job(own_job.as_str());
    for who in [&own, &job] {
        assert!(matches!(w.ok(w.member(), take(first.as_str(), Some(who.clone()))).output, Output::Queued { .. }), "{who}: waits");
    }
    let by = World::agent(&walls.straddler);
    for who in [&own, &job] {
        assert_eq!(w.ok(by.clone(), run_next(who.clone())).output, Output::Done, "{who}: run next by the straddler");
        assert!(entry(&w, who).unwrap().run_next.is_some(), "{who}: run next");
        assert_eq!(w.ok(by.clone(), move_to(who.clone(), then.as_str())).output, Output::Done, "{who}: moved by the straddler");
        assert_eq!(entry(&w, who).unwrap().waits_for, Capacity::Resource { resource: then.clone() }, "{who}: moved");
        assert_eq!(w.ok(by.clone(), cancel(who.clone())).output, Output::Done, "{who}: cancelled by the straddler");
        assert!(entry(&w, who).is_none(), "{who}: cancelled");
    }
    // Still refused on any other runner, its own project's included.
    for (what, kept, kind, kept_id, gone, gone_id) in [
        ("its project's thread", by_thread(walls.worker.as_str()), RowKind::Thread, walls.worker.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
        ("its project's job", by_job(walls.open_job.as_str()), RowKind::Job, walls.open_job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
    ] {
        for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(&kept, then.as_str()).into_iter().zip(queue_commands(&gone, then.as_str())) {
            refused_alike(&mut w, &by, kept_cmd, gone_cmd, kind, &kept_id, gone_id, &format!("a straddler naming {what}, after its own: {name}"));
        }
    }
}

// ------------------------------------------------- a real queued turn

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn state(w: &World, id: &ThreadId) -> ThreadState {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap().state
}

/// A turn the hub queued for an open project's role that runs one at once
/// (not a resource): a thread across a wall, either compartment or a
/// straddler, gets no thread for it, word for word as a ghost, and the
/// turn still waits, its entry untouched. Nor does a sibling of its
/// project, which sees it, run, move or cancel it. Its project's Hive runs
/// it next and cancels it; cancelled, it waits for nothing and sleeps.
#[test]
fn a_queued_turn_is_run_next_and_cancelled_only_from_its_own_side() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let launch = walls.launch.clone();
    let research = w.role("research", |role| {
        role.scope = Scope::Project { project: launch.clone() };
        role.at_once = Some(1);
    });
    let going = w.thread_in(&launch, &research, "Already going");
    let waiting = w.thread_in(&launch, &research, "The figures");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    let queued = w.hub(wants(&waiting)).unwrap().output;
    assert!(matches!(queued, Output::Queued { waits_for: Capacity::Role { .. }, .. }), "waits for the role's room: {queued:?}");
    assert_eq!(state(&w, &waiting), ThreadState::Queued);
    let who = by_thread(waiting.as_str());
    let before = entry(&w, &who).expect("its turn waits in the queue");
    assert_eq!(before.waits_for, Capacity::Role { role: research.clone() });

    let rivals = resource(&mut w, "The rival plotter", 1, compartments(&[&walls.rival_compartment]));
    for (what, by, to) in [("a sealed thread", &walls.inside, &walls.vaults), ("another compartment's thread", &walls.rival_thread, &rivals), ("a straddler", &walls.straddler, &walls.open)] {
        for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(&who, to.as_str()).into_iter().zip(queue_commands(&by_thread(GHOST_THREAD), to.as_str())) {
            refused_alike(&mut w, &World::agent(by), kept_cmd, gone_cmd, RowKind::Thread, waiting.as_str(), GHOST_THREAD, &format!("{what} on an open role's queued turn: {name}"));
        }
        assert_eq!(state(&w, &waiting), ThreadState::Queued, "{what}: the turn still waits");
        assert_eq!(entry(&w, &who).as_ref(), Some(&before), "{what}: its entry is untouched");
    }

    // A sibling of its project.
    for (name, cmd) in queue_commands(&who, walls.open.as_str()) {
        let refused = w.refused(World::agent(&walls.writer), cmd);
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "a sibling: {name}: {refused:?}");
        assert_eq!(state(&w, &waiting), ThreadState::Queued, "a sibling: {name}: the turn still waits");
        assert_eq!(entry(&w, &who).as_ref(), Some(&before), "a sibling: {name}: its entry is untouched");
    }

    // Its project's Hive.
    let hive = w.hive(&launch);
    assert_eq!(w.ok(World::agent(&hive), run_next(who.clone())).output, Output::Done, "its Hive runs it next");
    assert!(entry(&w, &who).unwrap().run_next.is_some(), "run next");
    assert_eq!(state(&w, &waiting), ThreadState::Queued, "still waits for the role's room");
    assert_eq!(w.ok(World::agent(&hive), cancel(who.clone())).output, Output::Done, "its Hive cancels it");
    assert!(entry(&w, &who).is_none(), "its entry is gone");
    assert_eq!(state(&w, &waiting), ThreadState::Asleep, "cancelled, it sleeps");
    assert_eq!(state(&w, &going), ThreadState::Running, "the running turn is left so");
}

// ------------------------------------- held conversations, gone threads

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

fn imessage(w: &mut World) {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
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
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
}

/// The member's own assistant, opened by his first message on his line.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A contact's own conversation, opened by her first message.
fn contacts_conversation(w: &mut World) -> ThreadId {
    w.ok(
        w.member(),
        Command::ContactAdd(ContactAdd {
            id: None,
            name: "Dana".into(),
            addresses: vec![Address { channel: "iMessage".into(), address: "+1 555 0123".into(), kind: Some("phone".into()) }],
            place: None,
            projects: Vec::new(),
        }),
    );
    let applied = w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", "+1 555 0123"), "Hi, it's Dana", 2))).unwrap();
    let theirs: ThreadId = events_of(&applied.events, EventKind::ChannelReceived)[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(w.store.find::<Thread>(theirs.as_str()).unwrap().unwrap().contact_conversation(), "her own conversation");
    theirs
}

/// Security (`#8442` L-B, ported from `#8757`): the owner's assistant and
/// a contact's conversation are held from threads of work. Their waiting
/// turns, and their waiting jobs, read word for word as a ghost from work
/// outside projects and from an open project's worker, and every entry
/// stays as it was.
#[test]
fn a_held_conversation_waiting_reads_as_never_there() {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&mut w);
    let theirs = contacts_conversation(&mut w);
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Morning things");
    let worker = w.thread(Some(&launch), "Print the posters");
    let holder = w.thread(None, "Holds the printer");
    let printer = resource(&mut w, "The shared printer", 1, everywhere());
    let spare = resource(&mut w, "The spare printer", 1, everywhere());
    assert_eq!(w.ok(World::agent(&holder), take(printer.as_str(), None)).output, Output::Started);
    let mut held = Vec::new();
    for (what, thread) in [("the owner's assistant", &assistant), ("a contact's conversation", &theirs)] {
        let job = job_of(&mut w, thread);
        let runners = [
            ("turn", by_thread(thread.as_str()), RowKind::Thread, thread.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
            ("job", by_job(job.as_str()), RowKind::Job, job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
        ];
        for (runner, who, kind, id, ghost, ghost_id) in runners {
            assert!(matches!(w.ok(w.member(), take(printer.as_str(), Some(who.clone()))).output, Output::Queued { .. }), "{what}'s {runner} waits");
            held.push((format!("{what}'s {runner}"), who, kind, id, ghost, ghost_id));
        }
    }
    for (by_what, by) in [("work outside projects", &home), ("an open project's worker", &worker)] {
        for (what, kept, kind, kept_id, gone, gone_id) in &held {
            for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(kept, spare.as_str()).into_iter().zip(queue_commands(gone, spare.as_str())) {
                refused_alike(&mut w, &World::agent(by), kept_cmd, gone_cmd, *kind, kept_id, gone_id, &format!("{by_what} on {what}: {name}"));
            }
        }
    }
    for (what, kept, ..) in &held {
        let entry = entry(&w, kept).unwrap_or_else(|| panic!("{what}: still waits"));
        assert!(entry.run_next.is_none(), "{what}: never run next by work it is held from");
        assert_eq!(entry.waits_for, Capacity::Resource { resource: printer.clone() }, "{what}: never moved");
    }
}

/// Security (`#8442` L-B, ported from `#8757`): a job whose thread is gone,
/// though it still waits in the queue, is no job any thread reaches
/// (`Viewer::job_seen`): from work outside projects and from the gone
/// thread's own project it reads word for word as a ghost, and its entry
/// stays.
#[test]
fn a_waiting_job_that_is_gone_reads_as_never_there() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let home = w.thread(None, "Morning things");
    let worker = w.thread(Some(&launch), "Print the posters");
    let holder = w.thread(None, "Holds the printer");
    let gone_soon = w.thread(Some(&launch), "Proof the flyers");
    let printer = resource(&mut w, "The shared printer", 1, everywhere());
    let spare = resource(&mut w, "The spare printer", 1, everywhere());
    assert_eq!(w.ok(World::agent(&holder), take(printer.as_str(), None)).output, Output::Started);
    let orphan = job_of(&mut w, &gone_soon);
    let who = by_job(orphan.as_str());
    assert!(matches!(w.ok(w.member(), take(printer.as_str(), Some(who.clone()))).output, Output::Queued { .. }), "the job waits");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: gone_soon.clone() }.into()));
    assert!(w.store.find::<Thread>(gone_soon.as_str()).unwrap().is_none(), "its thread is gone");
    assert!(w.store.find::<Job>(orphan.as_str()).unwrap().is_some_and(|job| job.thread == gone_soon), "the job is still there");
    let before = entry(&w, &who).expect("and still waits");
    for (by_what, by) in [("work outside projects", &home), ("its gone thread's project's worker", &worker)] {
        for ((name, kept_cmd), (_, gone_cmd)) in queue_commands(&who, spare.as_str()).into_iter().zip(queue_commands(&by_job(GHOST_JOB), spare.as_str())) {
            refused_alike(&mut w, &World::agent(by), kept_cmd, gone_cmd, RowKind::Job, orphan.as_str(), GHOST_JOB, &format!("{by_what} on a job whose thread is gone: {name}"));
        }
    }
    assert_eq!(entry(&w, &who).as_ref(), Some(&before), "its entry is untouched");
}

// ------------------------------------------- resource.take, .give_back: by

/// Security (`#8442` L-B): `by` on `resource.take` and `.give_back`, from
/// every side of a wall: a sealed thread naming open work, one sealed
/// compartment naming another's, and an open thread naming a sealed
/// thread, each reads word for word as a ghost, on a resource the caller
/// sees. Nothing is held or given back.
#[test]
#[allow(clippy::type_complexity)]
fn take_and_give_back_name_only_runners_the_thread_sees_from_every_side() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let rivals = resource(&mut w, "The rival plotter", 2, compartments(&[&walls.rival_compartment]));
    let wide = resource(&mut w, "The wide printer", 2, everywhere());
    let cases: Vec<(&str, &ThreadId, &ResourceId, Value, RowKind, String, Value, &str)> = vec![
        ("a sealed thread naming an open thread", &walls.inside, &walls.vaults, by_thread(walls.writer.as_str()), RowKind::Thread, walls.writer.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
        ("a sealed thread naming an open job", &walls.keeper, &walls.vaults, by_job(walls.open_job.as_str()), RowKind::Job, walls.open_job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
        ("another compartment naming a sealed thread", &walls.rival_thread, &rivals, by_thread(walls.keeper.as_str()), RowKind::Thread, walls.keeper.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
        ("another compartment naming a sealed job", &walls.rival_thread, &rivals, by_job(walls.sealed_job.as_str()), RowKind::Job, walls.sealed_job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
        ("an open thread naming a sealed holder", &walls.worker, &wide, by_thread(walls.keeper.as_str()), RowKind::Thread, walls.keeper.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
    ];
    for (who, by, on, kept, kind, kept_id, gone, gone_id) in cases {
        for (name, make) in [("resource.take", take as fn(&str, Option<Value>) -> Command), ("resource.give_back", give_back)] {
            refused_alike(&mut w, &World::agent(by), make(on.as_str(), Some(kept.clone())), make(on.as_str(), Some(gone.clone())), kind, &kept_id, gone_id, &format!("{who}: {name}"));
        }
    }
    // The keeper's hold on the vault printer is never given back from
    // outside, nor told apart from a ghost resource's.
    refused_alike(
        &mut w,
        &World::agent(&walls.worker),
        give_back(walls.vaults.as_str(), Some(by_thread(walls.writer.as_str()))),
        give_back(GHOST_RESOURCE, Some(by_thread(walls.writer.as_str()))),
        RowKind::Resource,
        walls.vaults.as_str(),
        GHOST_RESOURCE,
        "an open thread gives back the vault printer for a sibling",
    );
    let held = w.store.find::<Resource>(walls.vaults.as_str()).unwrap().unwrap();
    assert_eq!(held.holders.iter().map(|h| h.by.clone()).collect::<Vec<_>>(), vec![Runner::Thread { thread: walls.keeper.clone() }], "the keeper still holds it");

    // Positive controls: a sealed thread's own take, and each project's
    // Hive naming a sibling's job or thread on its side of the wall. A
    // worker naming a sibling it sees is told it may not, not that it is
    // not there (`itm_01MA9RE2XA766HZFEBTYJJM6ME` M1).
    assert_eq!(w.ok(World::agent(&walls.rival_thread), take(rivals.as_str(), None)).output, Output::Started);
    w.ok(World::agent(&walls.rival_thread), give_back(rivals.as_str(), None));
    let writers_job = job_of(&mut w, &walls.writer);
    assert!(matches!(w.refused(World::agent(&walls.worker), take(wide.as_str(), Some(by_job(writers_job.as_str())))), Rejected::NotAllowed { .. }), "a worker, a sibling's job");
    assert!(matches!(w.refused(World::agent(&walls.inside), give_back(walls.vaults.as_str(), Some(by_thread(walls.keeper.as_str())))), Rejected::NotAllowed { .. }), "a sealed worker, a sibling's hold");
    let launch_hive = w.hive(&walls.launch);
    assert_eq!(w.ok(World::agent(&launch_hive), take(wide.as_str(), Some(by_job(writers_job.as_str())))).output, Output::Started);
    w.ok(World::agent(&launch_hive), give_back(wide.as_str(), Some(by_job(writers_job.as_str()))));
    let vault = w.store.find::<Thread>(walls.inside.as_str()).unwrap().expect("the sealed thread").project.expect("in its project");
    let vault_hive = w.hive(&vault);
    w.ok(World::agent(&vault_hive), give_back(walls.vaults.as_str(), Some(by_thread(walls.keeper.as_str()))));
    assert!(w.store.find::<Resource>(walls.vaults.as_str()).unwrap().unwrap().holders.iter().all(|h| h.by != Runner::Thread { thread: walls.keeper.clone() }), "the sealed project's Hive gives back its compartment's hold");
}
