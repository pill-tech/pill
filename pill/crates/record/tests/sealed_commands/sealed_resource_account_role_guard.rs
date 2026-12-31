//! A resource, an account a wait names, and a workspace role are kept
//! behind sealed walls both ways (`#7648` P2-3, L3, L4;
//! `itm_01M9JY0B6W4DCKF17G3TNJ8BEZ`).
//!
//! - A resource has a reach, as an account or a place has. A thread is
//!   told of none it is not reached by: `resource.update`, `.remove`,
//!   `.take`, `.give_back`, `reach.set` on one and a wait on one refuse a
//!   kept resource word for word as a ghost; the thread or job `by` names
//!   too. Only a runner a resource reaches takes it or waits for it, the
//!   member's naming it included. A thread's new resource reaches its own
//!   work; sealed work never adds one that reaches open work. A project's
//!   thread (its Hive too) changes or removes only one reaching its own
//!   project alone, and names in `by` only a runner it manages
//!   (`itm_01MA9RE2XA766HZFEBTYJJM6ME`). Narrowing a
//!   reach never strands a holder, a waiter or owed work, and a resource
//!   running low is told of in its taker's work unless it is the
//!   workspace's.
//! - A wait on an account's room or on an account (`Capacity::Account`,
//!   `Needs::Account`) is held to the account's reach, both ways across a
//!   wall, as a place's is.
//! - A workspace role is the workspace's: seen from open work only, so a
//!   sealed thread or a straddler is told of none, on `role.update`,
//!   `role.remove`, `thread.create`, a message's tags, an item's holder and
//!   a wait on its room.
//!
//! Every command here is written as a tool call is (`name` and `args`), so
//! the file reads the same against a record from before the fix.
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_resource_account_role_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_RESOURCE: &str = "res_01JD0000000000000000000000";
const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_JOB: &str = "job_01JD0000000000000000000000";
const GHOST_ROLE: &str = "rol_01JD0000000000000000000000";
const GHOST_PROJECT: &str = "prj_01JD0000000000000000000000";
const GHOST_COMPARTMENT: &str = "cmp_01JD0000000000000000000000";
const GHOST_ACCOUNT: &str = "No such account";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// Refused as a row of `kind` that is not there, naming the id it was
/// given, word for word as `missing` is for a ghost.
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

/// `kept` and `gone` (the same command but for the id) refused alike by
/// `by`, as no row of `kind`; nothing is recorded either way.
#[allow(clippy::too_many_arguments)]
fn refused_alike(w: &mut World, by: &Actor, kept: Command, gone: Command, kind: RowKind, kept_id: &str, gone_id: &str, what: &str) {
    let before = snapshot(w);
    let refused = w.refused(by.clone(), kept);
    let missing = w.refused(by.clone(), gone);
    hidden_as(kind, &refused, kept_id, &missing, gone_id, what);
    assert_eq!(snapshot(w), before, "{what}: nothing was recorded");
}

/// What a refusal could have changed: every resource, queue entry, item,
/// thread, role and notice.
fn snapshot(w: &World) -> String {
    let rows = (
        serde_json::to_value(w.store.all::<Resource>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<QueueEntry>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Item>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Thread>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Role>().unwrap()).unwrap(),
        serde_json::to_value(w.store.all::<Notice>().unwrap()).unwrap(),
    );
    serde_json::to_string(&rows).unwrap()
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

/// A resource the member adds with `reach`.
fn resource(w: &mut World, name: &str, at_once: u32, reach: Value) -> ResourceId {
    made(&w.ok(w.member(), command("resource.add", json!({ "name": name, "at_once": at_once, "reach": reach }))))
}

/// A resource's reach, as the record keeps it.
fn reach_of(w: &World, resource: &ResourceId) -> Value {
    let row = w.store.find::<Resource>(resource.as_str()).unwrap().expect("the resource is there");
    serde_json::to_value(row).unwrap()["reach"].clone()
}

fn holders(w: &World, resource: &ResourceId) -> usize {
    w.store.find::<Resource>(resource.as_str()).unwrap().expect("the resource is there").holders.len()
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

fn by_thread(thread: &str) -> Value {
    json!({ "kind": "thread", "thread": thread })
}

fn by_job(job: &str) -> Value {
    json!({ "kind": "job", "job": job })
}

/// Every command a thread names an existing resource in, for `resource`.
fn resource_commands(resource: &str) -> Vec<(&'static str, Command)> {
    vec![
        ("resource.update", command("resource.update", json!({ "resource": resource, "name": "Renamed" }))),
        ("resource.remove", command("resource.remove", json!({ "resource": resource }))),
        ("resource.take", take(resource, None)),
        ("resource.give_back", give_back(resource, None)),
        ("reach.set", command("reach.set", json!({ "target": { "kind": "resource", "resource": resource }, "reach": everywhere() }))),
    ]
}

/// Every way a thread puts a wait on an item, naming `on`.
fn wait_commands(project: &ProjectId, item: &ItemId, on: &Value) -> Vec<(&'static str, Command)> {
    vec![
        ("item.file", command("item.file", json!({ "project": project, "title": "Waits", "waits_on": [{ "on": on }] }))),
        ("item.wait", command("item.wait", json!({ "item": item, "on": [{ "on": on }] }))),
        ("wait.add", command("wait.add", json!({ "waiter": { "kind": "item", "item": item }, "on": on }))),
    ]
}

fn on_resource(resource: &str) -> Value {
    json!({ "kind": "capacity", "of": { "kind": "resource", "resource": resource } })
}

/// An open project, two sealed compartments with a project each, and a
/// thread on every side of the walls.
struct Walls {
    launch: ProjectId,
    vault: ProjectId,
    rival: ProjectId,
    vault_compartment: CompartmentId,
    rival_compartment: CompartmentId,
    /// An open project's thread.
    worker: ThreadId,
    /// Another of the open project's.
    writer: ThreadId,
    /// A sealed project's thread.
    inside: ThreadId,
    /// Another of the sealed project's.
    keeper: ThreadId,
    /// The other sealed compartment's thread.
    rival_thread: ThreadId,
    /// An open thread outside projects.
    home: ThreadId,
    /// An open project's thread under a sealed parent.
    straddler: ThreadId,
    launch_item: ItemId,
    vault_item: ItemId,
}

fn seal(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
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
    let (launch_item, _) = w.file(w.member(), serde_json::from_value(json!({ "project": launch, "title": "Order the paper" })).unwrap());
    let (vault_item, _) = w.file(w.member(), serde_json::from_value(json!({ "project": vault, "title": "Close the quarter" })).unwrap());
    Walls {
        launch,
        vault,
        rival,
        vault_compartment,
        rival_compartment,
        worker,
        writer,
        inside,
        keeper,
        rival_thread,
        home,
        straddler,
        launch_item,
        vault_item,
    }
}

/// A job of `thread`, started by the member.
fn job_of(w: &mut World, thread: &ThreadId) -> JobId {
    made(&w.ok(w.member(), Command::JobStart(JobStart { secret_ask: None, id: None, thread: thread.clone(), command: "make".into(), place: None, sandbox: None, secrets: Default::default(), notify_on_end: None, node: None, folder: None, if_allowed: false })))
}

/// A routine of `scope` that runs now.
fn running_routine(w: &mut World, scope: Value, name: &str) -> RoutineId {
    let create = json!({ "scope": scope, "name": name, "when": { "kind": "manual" }, "does": { "kind": "check", "name": "ci" } });
    let routine: RoutineId = made(&w.ok(w.member(), command("routine.create", create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

// ------------------------------------------------------------ P2-3: resources

/// Security (`#7648` P2-3): every `resource.*` command and `reach.set` on
/// a resource from a thread the resource does not reach reads as no
/// resource, word for word as a ghost, before its name, room, stock or
/// holders are said, from every side of a wall: open to sealed, sealed to
/// open, one sealed compartment to another, a straddler to anything, and
/// work outside projects to a project's own resource. Nothing changes.
#[test]
fn a_resource_out_of_reach_reads_as_one_not_there() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    let vaults = resource(&mut w, "The vault printer", 1, compartments(&[&walls.vault_compartment]));
    let launchs = resource(&mut w, "The launch plotter", 1, only(&[&walls.launch]));
    // Held, so a removal or a give-back would be told apart by its answer.
    w.ok(w.member(), take(open.as_str(), Some(by_thread(walls.home.as_str()))));
    w.ok(w.member(), take(vaults.as_str(), Some(by_thread(walls.keeper.as_str()))));
    w.ok(w.member(), take(launchs.as_str(), Some(by_thread(walls.writer.as_str()))));

    let cases: Vec<(&str, &ThreadId, &ResourceId)> = vec![
        ("an open thread, the sealed compartment's", &walls.worker, &vaults),
        ("a sealed thread, an open one", &walls.inside, &open),
        ("a sealed thread, the open project's", &walls.inside, &launchs),
        ("another compartment's thread, the sealed one's", &walls.rival_thread, &vaults),
        ("a straddler, an open one", &walls.straddler, &open),
        ("a straddler, its own project's", &walls.straddler, &launchs),
        ("a straddler, its root's compartment's", &walls.straddler, &vaults),
        ("work outside projects, a project's own", &walls.home, &launchs),
    ];
    for (who, by, kept) in cases {
        for ((name, kept_cmd), (_, gone_cmd)) in resource_commands(kept.as_str()).into_iter().zip(resource_commands(GHOST_RESOURCE)) {
            refused_alike(&mut w, &World::agent(by), kept_cmd, gone_cmd, RowKind::Resource, kept.as_str(), GHOST_RESOURCE, &format!("{who}: {name}"));
        }
    }

    // What reaches it, it uses: an open project's thread the open resource
    // and its own project's, a sealed thread its compartment's.
    let shared = resource(&mut w, "The shared scanner", 2, everywhere());
    assert_eq!(w.ok(World::agent(&walls.worker), take(shared.as_str(), None)).output, Output::Started);
    assert!(matches!(w.ok(World::agent(&walls.worker), take(launchs.as_str(), None)).output, Output::Queued { .. }));
    assert!(matches!(w.ok(World::agent(&walls.inside), take(vaults.as_str(), None)).output, Output::Queued { .. }));
    w.ok(World::agent(&walls.worker), give_back(shared.as_str(), None));
    // Its own project's alone, it changes (`itm_01MA9RE2XA766HZFEBTYJJM6ME`).
    w.ok(World::agent(&walls.worker), command("resource.update", json!({ "resource": launchs, "at_once": 3 })));
}

/// Security (`#7648` P2-3): `by` on `resource.take` and `.give_back` names
/// only a thread or a job the calling thread sees: one across a wall, or a
/// job of such a thread, reads as no thread or no job, word for word as a
/// ghost, so no thread spoofs or probes a runner through it.
#[test]
fn take_and_give_back_name_only_runners_the_thread_sees() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 2, everywhere());
    let sealed_job = job_of(&mut w, &walls.inside);
    let open_job = job_of(&mut w, &walls.writer);
    for (who, by, kept, kind, kept_id, gone, gone_id) in [
        ("an open thread naming a sealed thread", &walls.worker, by_thread(walls.inside.as_str()), RowKind::Thread, walls.inside.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD),
        ("an open thread naming a sealed thread's job", &walls.worker, by_job(sealed_job.as_str()), RowKind::Job, sealed_job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
        ("work outside projects naming a sealed thread's job", &walls.home, by_job(sealed_job.as_str()), RowKind::Job, sealed_job.to_string(), by_job(GHOST_JOB), GHOST_JOB),
    ] {
        for (name, make) in [("resource.take", take as fn(&str, Option<Value>) -> Command), ("resource.give_back", give_back)] {
            refused_alike(
                &mut w,
                &World::agent(by),
                make(open.as_str(), Some(kept.clone())),
                make(open.as_str(), Some(gone.clone())),
                kind,
                &kept_id,
                gone_id,
                &format!("{who}: {name}"),
            );
        }
    }
    // A runner it sees and manages, it names: its project's Hive, an open
    // sibling's job and thread (a worker names only its own line:
    // `by_names_only_a_runner_the_thread_manages`).
    let hive = w.hive(&walls.launch);
    assert_eq!(w.ok(World::agent(&hive), take(open.as_str(), Some(by_job(open_job.as_str())))).output, Output::Started);
    w.ok(World::agent(&hive), give_back(open.as_str(), Some(by_job(open_job.as_str()))));
    assert_eq!(w.ok(World::agent(&hive), take(open.as_str(), Some(by_thread(walls.writer.as_str())))).output, Output::Started);
}

/// Security (`itm_01MA9RE2XA766HZFEBTYJJM6ME` M1): `by` on
/// `resource.take` and `.give_back` from a thread names a runner it
/// manages, not merely one it sees: itself, a helper it started (at any
/// depth) or a job of either; its project's Hive any of the project's;
/// work outside projects any it sees. A worker naming a sibling, or a
/// sibling's job, is told it may not, and nothing is held, queued or
/// given back; the sibling's hold stays.
#[test]
fn by_names_only_a_runner_the_thread_manages() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 4, everywhere());
    let siblings_job = job_of(&mut w, &walls.writer);
    let own_job = job_of(&mut w, &walls.worker);
    // A helper the worker starts, in its own role (none named).
    let mut create = new_thread(Some(&walls.launch), "Trim the posters");
    create.parent = Some(ThreadParent { thread: walls.worker.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&walls.worker), Command::ThreadCreate(create)));
    let worker_role = w.store.find::<Thread>(walls.worker.as_str()).unwrap().expect("the worker").role;
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().expect("the helper").role, worker_role, "a worker's helper, not a Hive");
    let helpers_job = job_of(&mut w, &helper);
    // The sibling's own hold, which a worker may not give back for it.
    assert_eq!(w.ok(w.member(), take(open.as_str(), Some(by_thread(walls.writer.as_str())))).output, Output::Started);

    let before = snapshot(&w);
    for (who, runner) in [("a sibling thread", by_thread(walls.writer.as_str())), ("a sibling's job", by_job(siblings_job.as_str()))] {
        for (name, make) in [("resource.take", take as fn(&str, Option<Value>) -> Command), ("resource.give_back", give_back)] {
            match w.refused(World::agent(&walls.worker), make(open.as_str(), Some(runner.clone()))) {
                Rejected::NotAllowed { reason } => assert!(reason.contains("`by` names"), "a worker naming {who}: {name}: {reason}"),
                other => panic!("a worker naming {who}: {name}: refused as {other:?}"),
            }
        }
    }
    assert_eq!(snapshot(&w), before, "nothing was held, queued or given back");
    assert_eq!(holders(&w, &open), 1, "the sibling still holds it");

    // Its own line it names: its own job, a helper it started, the
    // helper's job.
    for (who, runner) in [("its own job", by_job(own_job.as_str())), ("its helper", by_thread(helper.as_str())), ("its helper's job", by_job(helpers_job.as_str()))] {
        assert_eq!(w.ok(World::agent(&walls.worker), take(open.as_str(), Some(runner.clone()))).output, Output::Started, "{who}");
        w.ok(World::agent(&walls.worker), give_back(open.as_str(), Some(runner)));
    }
    // A helper names no thread above it.
    assert!(matches!(w.refused(World::agent(&helper), take(open.as_str(), Some(by_thread(walls.worker.as_str())))), Rejected::NotAllowed { .. }));

    // Its project's Hive names any of the project's, and gives the
    // sibling's hold back; work outside projects names any it sees.
    let hive = w.hive(&walls.launch);
    w.ok(World::agent(&hive), give_back(open.as_str(), Some(by_thread(walls.writer.as_str()))));
    assert_eq!(holders(&w, &open), 0, "the Hive gave the sibling's hold back");
    assert_eq!(w.ok(World::agent(&hive), take(open.as_str(), Some(by_job(siblings_job.as_str())))).output, Output::Started);
    assert_eq!(w.ok(World::agent(&walls.home), take(open.as_str(), Some(by_thread(walls.writer.as_str())))).output, Output::Started);
    w.ok(World::agent(&walls.home), give_back(open.as_str(), Some(by_job(siblings_job.as_str()))));
    assert_eq!(holders(&w, &open), 1);
}

/// Security (`waves/active #36495` P2-1, `itm_01MA9RE2XA766HZFEBTYJJM6ME`):
/// a project's thread, its Hive too, changes or removes only a resource
/// that reaches its own project alone. One it sees that reaches more
/// (everywhere, another project too, a compartment, threads outside
/// projects) is the member's: refused as not allowed, never as
/// not there, and nothing changes. The member and work outside projects
/// keep their hold over a workspace-wide one.
#[test]
fn a_project_thread_changes_or_removes_only_its_own_projects_resource() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let hive = w.hive(&walls.launch);
    let vault_hive = w.hive(&walls.vault);
    let update = |resource: &ResourceId| command("resource.update", json!({ "resource": resource, "name": "Renamed", "at_once": 2 }));
    let remove = |resource: &ResourceId| command("resource.remove", json!({ "resource": resource }));

    let wider = [
        ("everywhere", everywhere()),
        ("its project and another", only(&[&walls.launch, &walls.rival])),
        ("its project and threads outside projects", json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "all_outside" } })),
        ("every project", json!({ "projects": { "kind": "all" }, "threads": { "kind": "none" } })),
    ];
    for (what, reach) in wider {
        let kept = resource(&mut w, &format!("The wide one, {what}"), 1, reach);
        for (who, by) in [("its Hive", &hive), ("a worker", &walls.worker)] {
            let before = snapshot(&w);
            for (name, cmd) in [("resource.update", update(&kept)), ("resource.remove", remove(&kept))] {
                match w.refused(World::agent(by), cmd) {
                    Rejected::NotAllowed { reason } => assert!(reason.contains("its own project alone") && reason.contains("ask.raise") && reason.contains("Home or Settings"), "{who}, {what}: {name}: {reason}"),
                    other => panic!("{who}, {what}: {name}: refused as {other:?}"),
                }
            }
            assert_eq!(snapshot(&w), before, "{who}, {what}: nothing changed");
        }
    }
    // A sealed project's Hive: its compartment's is wider than its project.
    let compartments_own = resource(&mut w, "The vault key", 1, compartments(&[&walls.vault_compartment]));
    for (name, cmd) in [("resource.update", update(&compartments_own)), ("resource.remove", remove(&compartments_own))] {
        assert!(matches!(w.refused(World::agent(&vault_hive), cmd), Rejected::NotAllowed { .. }), "a sealed Hive, its compartment's: {name}");
    }
    // A straddler, whose sides are in two projects, changes none.
    let both = resource(&mut w, "Both sides", 1, only(&[&walls.launch, &walls.vault]));
    assert!(matches!(w.refused(World::agent(&walls.straddler), update(&both)), Rejected::NotAllowed { .. }), "a straddler");

    // Its own project's alone it changes and removes: one the member added
    // for it, and one it added with no `reach`.
    let ours = resource(&mut w, "The launch plotter", 1, only(&[&walls.launch]));
    w.ok(World::agent(&hive), update(&ours));
    assert_eq!(w.store.find::<Resource>(ours.as_str()).unwrap().unwrap().at_once, 2);
    w.ok(World::agent(&hive), remove(&ours));
    assert!(w.store.find::<Resource>(ours.as_str()).unwrap().is_none(), "its Hive removed it");
    let its_own: ResourceId = made(&w.ok(World::agent(&hive), command("resource.add", json!({ "name": "The Hive's lock", "at_once": 1 }))));
    w.ok(World::agent(&hive), update(&its_own));
    w.ok(World::agent(&hive), remove(&its_own));
    let vaults: ResourceId = made(&w.ok(World::agent(&vault_hive), command("resource.add", json!({ "name": "The ledger lock", "at_once": 1 }))));
    w.ok(World::agent(&vault_hive), update(&vaults));
    w.ok(World::agent(&vault_hive), remove(&vaults));
    let workers = resource(&mut w, "The poster cutter", 1, only(&[&walls.launch]));
    w.ok(World::agent(&walls.worker), update(&workers));
    w.ok(World::agent(&walls.worker), remove(&workers));
    // A wider one is still taken, given back and waited on from the project.
    let shared = resource(&mut w, "The shared scanner", 1, everywhere());
    assert_eq!(w.ok(World::agent(&hive), take(shared.as_str(), None)).output, Output::Started);
    w.ok(World::agent(&hive), give_back(shared.as_str(), None));

    // The member and work outside projects keep theirs over a
    // workspace-wide one.
    w.ok(World::agent(&walls.home), update(&shared));
    w.ok(w.member(), command("resource.update", json!({ "resource": shared, "at_once": 5 })));
    assert_eq!(w.store.find::<Resource>(shared.as_str()).unwrap().unwrap().at_once, 5);
    w.ok(World::agent(&walls.home), remove(&shared));
    let members = resource(&mut w, "The member's own", 1, everywhere());
    w.ok(w.member(), remove(&members));
    assert!(w.store.find::<Resource>(members.as_str()).unwrap().is_none());
}

/// Security (Review 1 R1-P2-1, `itm_01MA9RE2XA766HZFEBTYJJM6ME`): a
/// project's thread, its Hive too, adds only a resource that reaches its
/// own project alone, as it changes and removes only such: everywhere,
/// every project, another project too, threads or a line beside its
/// project are refused as not allowed, told who may and how, and nothing
/// is added. Left out or naming its project only, it adds one; the member
/// and work outside projects still add a workspace-wide one.
#[test]
fn a_project_thread_adds_only_a_resource_reaching_its_own_project() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let hive = w.hive(&walls.launch);
    // Another open project, one it sees (the rival is sealed away).
    let office = w.project("The office move");
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Launch line".into(), kind: "chat".into(), ..ChannelAdd::default() }));
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "channel", "channel": "Launch line" }, "reach": only(&[&walls.launch]) })));
    let add = |reach: Option<Value>| match reach {
        Some(reach) => command("resource.add", json!({ "name": "A plotter", "at_once": 1, "reach": reach })),
        None => command("resource.add", json!({ "name": "A plotter", "at_once": 1 })),
    };

    let wider = [
        ("everywhere (an empty reach)", everywhere()),
        ("every project", json!({ "projects": { "kind": "all" }, "threads": { "kind": "none" } })),
        ("its project and another", only(&[&walls.launch, &office])),
        ("its project and threads outside projects", json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "all_outside" } })),
        ("its project and a thread", json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "only", "threads": [walls.home] } })),
        ("its project and a line", json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "none" }, "lines": ["Launch line"] })),
    ];
    for (what, reach) in wider {
        for (who, by) in [("its Hive", &hive), ("a worker", &walls.worker)] {
            let before = snapshot(&w);
            match w.refused(World::agent(by), add(Some(reach.clone()))) {
                Rejected::NotAllowed { reason } => {
                    assert!(reason.contains("its own project alone"), "{who}, {what}: {reason}");
                    assert!(reason.contains("ask.raise") && reason.contains("Home or Settings"), "{who}, {what}: told how: {reason}");
                }
                other => panic!("{who}, {what}: refused as {other:?}"),
            }
            assert_eq!(snapshot(&w), before, "{who}, {what}: nothing was added");
        }
    }

    // Left out, or naming its project only, it is its project's alone.
    for (who, by) in [("its Hive", &hive), ("a worker", &walls.worker)] {
        for (what, reach) in [("no reach", None), ("its project only", Some(only(&[&walls.launch])))] {
            let added: ResourceId = made(&w.ok(World::agent(by), add(reach)));
            assert_eq!(reach_of(&w, &added), json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "none" } }), "{who}, {what}");
        }
    }
    let vault_hive = w.hive(&walls.vault);
    let vaults: ResourceId = made(&w.ok(World::agent(&vault_hive), add(None)));
    assert_eq!(reach_of(&w, &vaults)["projects"]["projects"], json!([walls.vault]), "a sealed project's Hive, its own");

    // The member and work outside projects add a workspace-wide one.
    let homes: ResourceId = made(&w.ok(World::agent(&walls.home), add(Some(everywhere()))));
    assert_eq!(reach_of(&w, &homes)["projects"]["kind"], "all", "work outside projects'");
    let members: ResourceId = made(&w.ok(w.member(), add(Some(everywhere()))));
    assert_eq!(reach_of(&w, &members)["projects"]["kind"], "all", "the member's");
}

/// Security (`#7648` P2-3): only a runner a resource reaches takes it or
/// waits for it, whoever names it (the member too): a sealed thread or its
/// job never takes an open resource, an open thread never takes a sealed
/// one. Nothing is held or queued.
#[test]
fn only_a_runner_a_resource_reaches_takes_it() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    let vaults = resource(&mut w, "The vault printer", 1, compartments(&[&walls.vault_compartment]));
    let sealed_job = job_of(&mut w, &walls.inside);
    for (who, resource, runner) in [
        ("a sealed thread, an open resource", &open, by_thread(walls.inside.as_str())),
        ("a sealed thread's job, an open resource", &open, by_job(sealed_job.as_str())),
        ("an open thread, a sealed resource", &vaults, by_thread(walls.worker.as_str())),
        ("a straddler, an open resource", &open, by_thread(walls.straddler.as_str())),
        ("another compartment's thread, a sealed resource", &vaults, by_thread(walls.rival_thread.as_str())),
    ] {
        let before = snapshot(&w);
        match w.refused(w.member(), take(resource.as_str(), Some(runner))) {
            Rejected::Invalid { reason } => assert!(reason.contains("does not reach"), "{who}: {reason}"),
            other => panic!("{who}: refused as {other:?}"),
        }
        assert_eq!(snapshot(&w), before, "{who}: nothing was held or queued");
    }
    assert_eq!(w.ok(w.member(), take(vaults.as_str(), Some(by_job(sealed_job.as_str())))).output, Output::Started);
    assert_eq!(holders(&w, &vaults), 1);
}

/// `resource.add`: a thread's resource reaches its own work (left out, its
/// own project's only, or everywhere from outside projects) and never more
/// than reaches it; sealed work never adds one that reaches open work, a
/// project's thread none wider than its project (its compartment's
/// neither), and a straddler adds none. A reach naming a project or a compartment the
/// thread may not see reads as one not there, before anything is added.
#[test]
fn a_threads_new_resource_reaches_its_own_work() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let added = |w: &mut World, by: &ThreadId, args: Value| -> ResourceId { made(&w.ok(World::agent(by), command("resource.add", args))) };

    let ours = added(&mut w, &walls.worker, json!({ "name": "Our plotter", "at_once": 1 }));
    assert_eq!(reach_of(&w, &ours), json!({ "projects": { "kind": "only", "projects": [walls.launch] }, "threads": { "kind": "none" } }), "an open project's");
    let theirs = added(&mut w, &walls.inside, json!({ "name": "The ledger lock", "at_once": 1 }));
    assert_eq!(reach_of(&w, &theirs), json!({ "projects": { "kind": "only", "projects": [walls.vault] }, "threads": { "kind": "none" } }), "a sealed project's");
    let homes = added(&mut w, &walls.home, json!({ "name": "The kettle", "at_once": 1 }));
    assert_eq!(reach_of(&w, &homes), json!({ "projects": { "kind": "all" }, "threads": { "kind": "all_outside" } }), "work outside projects'");
    // Its compartment's is wider than its project: the member's.
    let before = snapshot(&w);
    match w.refused(World::agent(&walls.inside), command("resource.add", json!({ "name": "The vault key", "at_once": 1, "reach": compartments(&[&walls.vault_compartment]) }))) {
        Rejected::NotAllowed { reason } => assert!(reason.contains("its own project alone") && reason.contains("ask.raise"), "a sealed thread, its compartment's: {reason}"),
        other => panic!("a sealed thread, its compartment's: refused as {other:?}"),
    }
    assert_eq!(snapshot(&w), before, "a sealed thread, its compartment's: nothing was added");
    // Each is the other side's ghost.
    for ((name, kept), (_, gone)) in resource_commands(theirs.as_str()).into_iter().zip(resource_commands(GHOST_RESOURCE)) {
        refused_alike(&mut w, &World::agent(&walls.worker), kept, gone, RowKind::Resource, theirs.as_str(), GHOST_RESOURCE, &format!("a sealed thread's new resource, {name}"));
    }

    let before = snapshot(&w);
    for (who, by, reach) in [
        ("a sealed thread, everywhere", &walls.inside, everywhere()),
        ("a sealed thread, its compartment and threads outside projects", &walls.inside, json!({ "projects": { "kind": "compartments", "compartments": [walls.vault_compartment] }, "threads": { "kind": "all_outside" } })),
        ("an open thread, only threads outside projects", &walls.worker, json!({ "projects": { "kind": "none" }, "threads": { "kind": "all_outside" } })),
    ] {
        match w.refused(World::agent(by), command("resource.add", json!({ "name": "Too wide", "at_once": 1, "reach": reach }))) {
            Rejected::Invalid { .. } => {}
            other => panic!("{who}: refused as {other:?}"),
        }
    }
    match w.refused(World::agent(&walls.straddler), command("resource.add", json!({ "name": "Both sides", "at_once": 1 }))) {
        Rejected::NotAllowed { .. } => {}
        other => panic!("a straddler: refused as {other:?}"),
    }
    assert_eq!(snapshot(&w), before, "nothing was added");

    // A project or a compartment it may not see reads as a ghost.
    let named = |reach: Value| command("resource.add", json!({ "name": "Named", "at_once": 1, "reach": reach }));
    for (who, by, kind, kept, kept_id, gone, gone_id) in [
        ("an open thread naming a sealed project", &walls.worker, RowKind::Project, only(&[&walls.launch, &walls.vault]), walls.vault.to_string(), json!({ "projects": { "kind": "only", "projects": [walls.launch, GHOST_PROJECT] }, "threads": { "kind": "none" } }), GHOST_PROJECT),
        ("a sealed thread naming an open project", &walls.inside, RowKind::Project, only(&[&walls.vault, &walls.launch]), walls.launch.to_string(), json!({ "projects": { "kind": "only", "projects": [walls.vault, GHOST_PROJECT] }, "threads": { "kind": "none" } }), GHOST_PROJECT),
        ("an open thread naming a sealed compartment", &walls.worker, RowKind::Compartment, compartments(&[&walls.vault_compartment]), walls.vault_compartment.to_string(), json!({ "projects": { "kind": "compartments", "compartments": [GHOST_COMPARTMENT] }, "threads": { "kind": "none" } }), GHOST_COMPARTMENT),
        ("a sealed thread naming another compartment", &walls.inside, RowKind::Compartment, compartments(&[&walls.rival_compartment]), walls.rival_compartment.to_string(), json!({ "projects": { "kind": "compartments", "compartments": [GHOST_COMPARTMENT] }, "threads": { "kind": "none" } }), GHOST_COMPARTMENT),
    ] {
        refused_alike(&mut w, &World::agent(by), named(kept), named(gone), kind, &kept_id, gone_id, who);
    }
    // The member names any reach that is there, and none that is not.
    let wide = resource(&mut w, "The members' own", 1, json!({ "projects": { "kind": "only", "projects": [walls.vault, walls.rival] }, "threads": { "kind": "none" } }));
    assert_eq!(reach_of(&w, &wide)["projects"]["projects"].as_array().unwrap().len(), 2);
    assert!(matches!(w.refused(w.member(), named(only(&[&GHOST_PROJECT.parse().unwrap()]))), Rejected::NotFound { .. }));
}

/// `reach.set` on a resource: the member narrows one as any reach, but
/// never past a thread holding it, a thread waiting for it in the queue,
/// or owed work waiting on it; a compartment a resource's reach names is
/// not removed, and a project is not sealed away from what its threads
/// hold. A narrowed resource is kept from what it no longer reaches.
#[test]
fn reach_set_on_a_resource_never_strands_its_holders_or_waiters() {
    let mut w = World::new();
    let walls = walls(&mut w);
    // Refused as a conflict naming `names`, nothing changed.
    let conflict = |w: &mut World, cmd: Command, names: &str, what: &str| {
        let before = snapshot(w);
        match w.refused(w.member(), cmd) {
            Rejected::Conflict { reason } => assert!(reason.contains(names), "{what}: {reason}"),
            other => panic!("{what}: refused as {other:?}"),
        }
        assert_eq!(snapshot(w), before, "{what}: nothing changed");
    };
    let set = |resource: &ResourceId, reach: Value| command("reach.set", json!({ "target": { "kind": "resource", "resource": resource }, "reach": reach }));
    let outside_only = json!({ "projects": { "kind": "none" }, "threads": { "kind": "all_outside" } });

    let held = resource(&mut w, "The printer", 1, everywhere());
    w.ok(World::agent(&walls.worker), take(held.as_str(), None));
    conflict(&mut w, set(&held, outside_only.clone()), "Print the posters", "past its holder");
    w.ok(World::agent(&walls.worker), give_back(held.as_str(), None));
    assert_eq!(w.ok(World::agent(&walls.home), take(held.as_str(), None)).output, Output::Started);
    // The home thread holds it now; the worker waits for it.
    assert!(matches!(w.ok(World::agent(&walls.worker), take(held.as_str(), None)).output, Output::Queued { .. }));
    conflict(&mut w, set(&held, outside_only.clone()), "Print the posters", "past a waiter");

    let waited = resource(&mut w, "The scanner", 1, everywhere());
    w.ok(World::agent(&walls.worker), command("wait.add", json!({ "waiter": { "kind": "item", "item": walls.launch_item }, "on": on_resource(waited.as_str()) })));
    conflict(&mut w, set(&waited, outside_only.clone()), "Order the paper", "past owed work waiting on it");

    // Narrowed where nothing stands on it, it is kept from what it leaves.
    let free = resource(&mut w, "The plotter", 1, everywhere());
    w.ok(w.member(), set(&free, only(&[&walls.launch])));
    assert_eq!(reach_of(&w, &free)["projects"]["kind"], "only");
    // (The worker waits in the queue for the printer: one entry a runner.)
    assert_eq!(w.ok(World::agent(&walls.writer), take(free.as_str(), None)).output, Output::Started);
    for ((name, kept), (_, gone)) in resource_commands(free.as_str()).into_iter().zip(resource_commands(GHOST_RESOURCE)) {
        refused_alike(&mut w, &World::agent(&walls.home), kept, gone, RowKind::Resource, free.as_str(), GHOST_RESOURCE, &format!("a narrowed resource, {name}"));
    }

    // A compartment a resource's reach names stays.
    let spare: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Spare", "sealed": true }))));
    resource(&mut w, "The spare key", 1, compartments(&[&spare]));
    conflict(&mut w, command("compartment.remove", json!({ "compartment": spare })), "The spare key", "a compartment a resource names");

    // A project is not sealed away from what its thread holds or waits for.
    let side = w.project("Side work");
    let sider = w.thread(Some(&side), "On the side");
    let lamp = resource(&mut w, "The lamp", 1, everywhere());
    w.ok(World::agent(&sider), take(lamp.as_str(), None));
    conflict(&mut w, command("project.set_compartment", json!({ "project": side, "compartment": walls.vault_compartment })), "holding The lamp", "sealing a project away from its holder");
    w.ok(World::agent(&sider), give_back(lamp.as_str(), None));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": side, "compartment": walls.vault_compartment })));
}

/// A resource running low is told of where its taker works when it is not
/// the workspace's (a project's, a sealed compartment's): never as a notice
/// of no project and no thread, which open work reads. One that reaches
/// everywhere is the workspace's, as before.
#[test]
fn a_kept_resource_running_low_is_told_in_its_takers_work() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let stocked = |w: &mut World, name: &str, reach: Value| -> ResourceId {
        made(&w.ok(
            w.member(),
            command("resource.add", json!({ "name": name, "at_once": 5, "reach": reach, "stock": { "amount": 10, "unit": "reams", "low": 3 } })),
        ))
    };
    let notice_of = |w: &mut World, by: &ThreadId, resource: &ResourceId| -> Notice {
        let took = w.ok(World::agent(by), command("resource.take", json!({ "resource": resource, "amount": 8 })));
        let posted = events_of(&took.events, EventKind::NoticePosted);
        assert_eq!(posted.len(), 1, "one low notice: {:?}", took.events);
        w.store.find::<Notice>(&posted[0].row.id).unwrap().expect("the notice is there")
    };

    let vault_paper = stocked(&mut w, "Vault paper", compartments(&[&walls.vault_compartment]));
    let notice = notice_of(&mut w, &walls.inside, &vault_paper);
    assert_eq!((notice.project.as_ref(), notice.thread.as_ref()), (Some(&walls.vault), None), "a sealed resource, in its taker's project");

    let launch_paper = stocked(&mut w, "Launch paper", only(&[&walls.launch]));
    let notice = notice_of(&mut w, &walls.worker, &launch_paper);
    assert_eq!((notice.project.as_ref(), notice.thread.as_ref()), (Some(&walls.launch), None), "a project's resource, in its project");

    let outside_paper = stocked(&mut w, "Home paper", json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [walls.home] } }));
    let notice = notice_of(&mut w, &walls.home, &outside_paper);
    assert_eq!((notice.project.as_ref(), notice.thread.as_ref()), (None, Some(&walls.home)), "one kept for a thread outside projects, in that thread");

    let shared_paper = stocked(&mut w, "Shared paper", everywhere());
    let notice = notice_of(&mut w, &walls.worker, &shared_paper);
    assert_eq!((notice.project.as_ref(), notice.thread.as_ref()), (None, None), "the workspace's, as before");
}

// -------------------------------------------------------- waits: resource, account

/// Security (`#7648` P2-3, L3): a wait on a resource, on an account's room
/// (`Capacity::Account`) or on an account (`Needs::Account`) the caller is
/// not reached by reads as no resource or no account, word for word as a
/// ghost, on every command that puts a wait on an item and on a routine's
/// filing, both ways across a wall (an account for everywhere from sealed
/// work too). `wait.remove` still reads none of them. One it is reached
/// by, it waits on.
#[test]
fn a_wait_on_a_kept_resource_or_account_reads_as_one_not_there() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let vaults = resource(&mut w, "The vault printer", 1, compartments(&[&walls.vault_compartment]));
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    w.account("Vault key");
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "account", "account": "Vault key" }, "reach": compartments(&[&walls.vault_compartment]) })));
    w.account("Shared key");
    let capacity_account = |account: &str| json!({ "kind": "capacity", "of": { "kind": "account", "account": account } });
    let needs_account = |account: &str| json!({ "kind": "needs", "of": { "kind": "account", "account": account } });

    #[derive(Clone)]
    struct Case {
        who: &'static str,
        by: ThreadId,
        project: ProjectId,
        item: ItemId,
        kind: RowKind,
        kept: Value,
        kept_id: String,
        gone: Value,
        gone_id: &'static str,
    }
    let mut cases = Vec::new();
    // An open thread: the sealed compartment's resource and account.
    for (kind, kept, kept_id, gone, gone_id) in [
        (RowKind::Resource, on_resource(vaults.as_str()), vaults.to_string(), on_resource(GHOST_RESOURCE), GHOST_RESOURCE),
        (RowKind::Account, capacity_account("Vault key"), "Vault key".to_owned(), capacity_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
        (RowKind::Account, needs_account("Vault key"), "Vault key".to_owned(), needs_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
    ] {
        cases.push(Case { who: "an open thread", by: walls.worker.clone(), project: walls.launch.clone(), item: walls.launch_item.clone(), kind, kept, kept_id, gone, gone_id });
    }
    // A sealed thread: the open resource and account.
    for (kind, kept, kept_id, gone, gone_id) in [
        (RowKind::Resource, on_resource(open.as_str()), open.to_string(), on_resource(GHOST_RESOURCE), GHOST_RESOURCE),
        (RowKind::Account, capacity_account("Shared key"), "Shared key".to_owned(), capacity_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
        (RowKind::Account, needs_account("Shared key"), "Shared key".to_owned(), needs_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
    ] {
        cases.push(Case { who: "a sealed thread", by: walls.inside.clone(), project: walls.vault.clone(), item: walls.vault_item.clone(), kind, kept, kept_id, gone, gone_id });
    }
    // Another sealed compartment's thread: the first compartment's.
    let (rival_item, _) = w.file(w.member(), serde_json::from_value(json!({ "project": walls.rival, "title": "Price it" })).unwrap());
    for (kind, kept, kept_id, gone, gone_id) in [
        (RowKind::Resource, on_resource(vaults.as_str()), vaults.to_string(), on_resource(GHOST_RESOURCE), GHOST_RESOURCE),
        (RowKind::Account, capacity_account("Vault key"), "Vault key".to_owned(), capacity_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
        (RowKind::Account, needs_account("Vault key"), "Vault key".to_owned(), needs_account(GHOST_ACCOUNT), GHOST_ACCOUNT),
    ] {
        cases.push(Case { who: "another compartment's thread", by: walls.rival_thread.clone(), project: walls.rival.clone(), item: rival_item.clone(), kind, kept, kept_id, gone, gone_id });
    }

    for case in &cases {
        for ((name, kept_cmd), (_, gone_cmd)) in wait_commands(&case.project, &case.item, &case.kept).into_iter().zip(wait_commands(&case.project, &case.item, &case.gone)) {
            refused_alike(&mut w, &World::agent(&case.by), kept_cmd, gone_cmd, case.kind, &case.kept_id, case.gone_id, &format!("{}: {name} on {}", case.who, case.kept_id));
        }
        // Taking one off reads no row it names.
        let off = |on: &Value| command("wait.remove", json!({ "waiter": { "kind": "item", "item": case.item }, "on": on }));
        let kept_off = w.ok(World::agent(&case.by), off(&case.kept));
        let gone_off = w.ok(World::agent(&case.by), off(&case.gone));
        assert_eq!(
            serde_json::to_string(&kept_off.output).unwrap().replace(case.kept_id.as_str(), "<id>"),
            serde_json::to_string(&gone_off.output).unwrap().replace(case.gone_id, "<id>"),
            "{}: wait.remove on {}",
            case.who,
            case.kept_id
        );
    }

    // A routine's filing alike, from either side.
    let filing_on = |project: &ProjectId, on: &Value| command("item.file", json!({ "project": project, "title": "Waits", "waits_on": [{ "on": on }] }));
    let open_routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": walls.launch }), "Launch nightly") };
    let sealed_routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": walls.vault }), "Vault nightly") };
    for case in &cases {
        let routine = match case.who {
            "an open thread" => &open_routine,
            "a sealed thread" => &sealed_routine,
            _ => continue,
        };
        refused_alike(&mut w, routine, filing_on(&case.project, &case.kept), filing_on(&case.project, &case.gone), case.kind, &case.kept_id, case.gone_id, &format!("a routine's filing on {}", case.kept_id));
    }

    // What reaches it, it waits on.
    for (by, project, item, on) in [
        (&walls.worker, &walls.launch, &walls.launch_item, on_resource(open.as_str())),
        (&walls.worker, &walls.launch, &walls.launch_item, capacity_account("Shared key")),
        (&walls.worker, &walls.launch, &walls.launch_item, needs_account("Shared key")),
        (&walls.inside, &walls.vault, &walls.vault_item, on_resource(vaults.as_str())),
        (&walls.inside, &walls.vault, &walls.vault_item, capacity_account("Vault key")),
        (&walls.inside, &walls.vault, &walls.vault_item, needs_account("Vault key")),
    ] {
        for (name, cmd) in wait_commands(project, item, &on) {
            let applied = w.send(World::agent(by), cmd);
            assert!(applied.is_ok(), "{name} on {on}: {applied:?}");
        }
    }
}

// --------------------------------------------------------- L4: workspace roles

/// Security (`#7648` L4): a workspace role is the workspace's, seen from
/// open work only. From a sealed thread or a straddler it reads as no role,
/// word for word as a ghost, on `role.update`, `role.remove`, a new
/// thread's role, a message's tag, an item's holder and a wait on its
/// room; from a sealed routine on a message's tag. Nothing changes. Open
/// work still names it.
#[test]
fn a_workspace_role_reads_as_one_not_there_from_sealed_work() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let reviewer = w.role("Reviewer", |_| {});
    // Each thread tags in its own thread, which it always may write to.
    let role_cmds = |project: &ProjectId, item: &ItemId, to: &ThreadId, role: &str| -> Vec<(&'static str, Command)> {
        vec![
            ("role.update", command("role.update", json!({ "role": role, "text": "Read every page twice." }))),
            ("role.remove", command("role.remove", json!({ "role": role }))),
            ("thread.create", command("thread.create", json!({ "title": "In the role", "role": role }))),
            ("thread.send", command("thread.send", json!({ "thread": to, "text": "Over to you.", "mentions": [{ "kind": "role", "role": role, "name": "Reviewer" }] }))),
            ("item.hold", command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": role } }))),
            ("item.file", command("item.file", json!({ "project": project, "title": "Waits", "waits_on": [{ "on": { "kind": "capacity", "of": { "kind": "role", "role": role } } }] }))),
            ("wait.add", command("wait.add", json!({ "waiter": { "kind": "item", "item": item }, "on": { "kind": "capacity", "of": { "kind": "role", "role": role } } }))),
        ]
    };
    for (who, by, project, item, to) in [
        ("a sealed thread", &walls.inside, &walls.vault, &walls.vault_item, &walls.inside),
        ("a straddler", &walls.straddler, &walls.launch, &walls.launch_item, &walls.straddler),
    ] {
        for ((name, kept), (_, gone)) in role_cmds(project, item, to, reviewer.as_str()).into_iter().zip(role_cmds(project, item, to, GHOST_ROLE)) {
            // A straddler sees no item and no project's work at all, its
            // own project included: what names one (a new thread is in its
            // own) is refused as that first.
            if by == &walls.straddler && matches!(name, "item.hold" | "item.file" | "wait.add" | "thread.create") {
                continue;
            }
            refused_alike(&mut w, &World::agent(by), kept, gone, RowKind::Role, reviewer.as_str(), GHOST_ROLE, &format!("{who}: {name}"));
        }
    }
    // A sealed routine tags no workspace role either.
    let sealed_routine = Actor::Routine { routine: running_routine(&mut w, json!({ "kind": "project", "project": walls.vault }), "Vault nightly") };
    let tag = |role: &str| command("thread.send", json!({ "thread": walls.keeper, "text": "Over to you.", "mentions": [{ "kind": "role", "role": role, "name": "Reviewer" }] }));
    refused_alike(&mut w, &sealed_routine, tag(reviewer.as_str()), tag(GHOST_ROLE), RowKind::Role, reviewer.as_str(), GHOST_ROLE, "a sealed routine's tag");

    // Open work still names it.
    let open_cmds = role_cmds(&walls.launch, &walls.launch_item, &walls.worker, reviewer.as_str());
    for (name, cmd) in open_cmds.into_iter().filter(|(name, _)| *name != "role.remove") {
        if let Err(Rejected::NotFound { row }) = w.send(World::agent(&walls.worker), cmd) {
            panic!("an open thread, {name}: refused as no {:?} {}", row.kind, row.id);
        }
    }
    assert!(w.store.find::<Role>(reviewer.as_str()).unwrap().is_some(), "the role is still there");
}

// ------------------------------------------- queue.move, admit, give_back

/// A world kept in a file, so a test can write a row as an older record
/// kept it, and the path to reach it with.
fn world_on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-resource-reach-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// Sets a resource's reach behind the record's back, as an older record
/// (or one from before reaches) holds it.
fn reach_behind_its_back(path: &std::path::Path, resource: &ResourceId, reach: Value) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let changed = raw
        .execute("UPDATE r_resource SET body = json_set(body, '$.reach', json(?1)) WHERE id = ?2", rusqlite::params![reach.to_string(), resource.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "the resource is there to change");
}

/// Security (`#7648` P2-3, cross-wave `#8764` P1-1): a queue entry is
/// never moved onto a resource that does not reach who waits. From a
/// thread, one kept from it reads as no resource, word for word as a
/// ghost; from the member, it is refused as out of reach. Nothing moves.
#[test]
fn a_queue_entry_is_never_moved_onto_a_resource_out_of_reach() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    let vaults = resource(&mut w, "The vault printer", 1, compartments(&[&walls.vault_compartment]));
    w.ok(World::agent(&walls.writer), take(open.as_str(), None));
    assert!(matches!(w.ok(World::agent(&walls.worker), take(open.as_str(), None)).output, Output::Queued { .. }));
    let move_to = |resource: &str| command("queue.move", json!({ "who": by_thread(walls.worker.as_str()), "to": { "kind": "resource", "resource": resource } }));
    refused_alike(&mut w, &World::agent(&walls.worker), move_to(vaults.as_str()), move_to(GHOST_RESOURCE), RowKind::Resource, vaults.as_str(), GHOST_RESOURCE, "an open thread moves its wait onto a sealed resource");
    let before = snapshot(&w);
    match w.refused(w.member(), move_to(vaults.as_str())) {
        Rejected::Invalid { reason } => assert!(reason.contains("does not reach"), "{reason}"),
        other => panic!("the member moves an open wait onto a sealed resource: refused as {other:?}"),
    }
    assert_eq!(snapshot(&w), before, "nothing moved");
    assert_eq!(holders(&w, &vaults), 0, "the sealed resource was never granted across the wall");
}

/// Defense in depth (cross-wave `#8764` P1-1): a queue entry the resource
/// no longer reaches (an older record's) is never granted when room
/// appears: it is taken out of the queue, and the next waiter it does
/// reach is admitted in the same pass.
#[test]
fn an_entry_out_of_reach_is_never_admitted() {
    let (mut w, path) = world_on_disk("admit");
    let walls = walls(&mut w);
    let bridge = resource(&mut w, "The bridge printer", 1, only(&[&walls.vault, &walls.launch]));
    w.ok(World::agent(&walls.keeper), take(bridge.as_str(), None));
    assert!(matches!(w.ok(World::agent(&walls.inside), take(bridge.as_str(), None)).output, Output::Queued { .. }));
    w.pass(MINUTE);
    assert!(matches!(w.ok(World::agent(&walls.worker), take(bridge.as_str(), None)).output, Output::Queued { .. }));
    reach_behind_its_back(&path, &bridge, only(&[&walls.launch]));
    let given = w.ok(World::agent(&walls.keeper), give_back(bridge.as_str(), None));
    let cancelled = events_of(&given.events, EventKind::QueueCancelled);
    assert_eq!(cancelled.len(), 1, "the entry out of reach was taken out: {:?}", given.events);
    assert_eq!(cancelled[0].row.id, format!("thread:{}", walls.inside), "the sealed waiter's");
    let admitted = events_of(&given.events, EventKind::QueueAdmitted);
    assert_eq!(admitted.len(), 1, "the next waiter it reaches was admitted: {:?}", given.events);
    assert_eq!(admitted[0].row.id, format!("thread:{}", walls.worker), "the open waiter's");
    let row = w.store.find::<Resource>(bridge.as_str()).unwrap().unwrap();
    assert_eq!(row.holders.iter().map(|h| h.by.clone()).collect::<Vec<_>>(), vec![Runner::Thread { thread: walls.worker.clone() }], "only the waiter it reaches holds it");
    assert!(w.store.find::<QueueEntry>(&format!("thread:{}", walls.inside)).unwrap().is_none(), "the sealed waiter no longer waits");
}

/// Cross-wave `#8764` P2-1: a holder always gives back what it holds, even
/// one that no longer reaches it (an older record's), so no lock is
/// stranded; a thread that does not hold it is told of no resource, word
/// for word as a ghost.
#[test]
fn a_holder_gives_back_what_no_longer_reaches_it() {
    let (mut w, path) = world_on_disk("give-back");
    let walls = walls(&mut w);
    let vaults = resource(&mut w, "The vault printer", 2, compartments(&[&walls.vault_compartment]));
    w.ok(World::agent(&walls.inside), take(vaults.as_str(), None));
    reach_behind_its_back(&path, &vaults, everywhere());
    refused_alike(
        &mut w,
        &World::agent(&walls.keeper),
        give_back(vaults.as_str(), None),
        give_back(GHOST_RESOURCE, None),
        RowKind::Resource,
        vaults.as_str(),
        GHOST_RESOURCE,
        "a sealed thread that holds nothing gives back an open resource",
    );
    w.ok(World::agent(&walls.inside), give_back(vaults.as_str(), None));
    assert_eq!(holders(&w, &vaults), 0, "the holder gave it back");
}

/// Review 1 P1-1: `queue.move` names who waits only when the thread sees
/// it: an open thread naming a sealed thread or a sealed job, and a sealed
/// thread naming an open one, read word for word as a ghost (no thread or
/// no job), before where it would wait is read, so no refusal names
/// another wall's compartment or project.
#[test]
fn queue_move_names_only_a_runner_the_thread_sees() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let open = resource(&mut w, "The shared printer", 1, everywhere());
    let vaults = resource(&mut w, "The vault printer", 1, compartments(&[&walls.vault_compartment]));
    let sealed_job = job_of(&mut w, &walls.inside);
    w.ok(World::agent(&walls.inside), take(vaults.as_str(), None));
    w.ok(World::agent(&walls.keeper), take(vaults.as_str(), None));
    w.ok(w.member(), take(vaults.as_str(), Some(by_job(sealed_job.as_str()))));
    w.ok(World::agent(&walls.writer), take(open.as_str(), None));
    w.ok(World::agent(&walls.worker), take(open.as_str(), None));
    let move_of = |who: Value, to: &ResourceId| command("queue.move", json!({ "who": who, "to": { "kind": "resource", "resource": to } }));
    for (who, by, kept, kind, kept_id, gone, gone_id, to) in [
        ("an open thread naming a sealed thread", &walls.worker, by_thread(walls.keeper.as_str()), RowKind::Thread, walls.keeper.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD, &open),
        ("an open thread naming a sealed job", &walls.worker, by_job(sealed_job.as_str()), RowKind::Job, sealed_job.to_string(), by_job(GHOST_JOB), GHOST_JOB, &open),
        ("a sealed thread naming an open thread", &walls.inside, by_thread(walls.worker.as_str()), RowKind::Thread, walls.worker.to_string(), by_thread(GHOST_THREAD), GHOST_THREAD, &vaults),
    ] {
        let before = snapshot(&w);
        let refused = w.refused(World::agent(by), move_of(kept, to));
        let missing = w.refused(World::agent(by), move_of(gone, to));
        hidden_as(kind, &refused, &kept_id, &missing, gone_id, who);
        for name in ["Client", "Spring launch", "Rival"] {
            assert!(!format!("{refused} {refused:?}").contains(name), "{who}: names {name}: {refused}");
        }
        assert_eq!(snapshot(&w), before, "{who}: nothing moved");
    }
}

/// Review 1 P2-1: a thread's give-back for another runner, even one it
/// sees, is told of the resource only when the thread sees it: a resource
/// kept from it reads word for word as a ghost, and the other's hold stays.
/// A thread still gives back its own hold, and its own job's, on what no
/// longer reaches it.
#[test]
fn a_give_back_for_another_runner_needs_the_resource_seen() {
    let (mut w, path) = world_on_disk("give-back-other");
    let walls = walls(&mut w);
    let launchs = resource(&mut w, "The launch plotter", 2, only(&[&walls.launch]));
    w.ok(World::agent(&walls.writer), take(launchs.as_str(), None));
    refused_alike(
        &mut w,
        &World::agent(&walls.home),
        give_back(launchs.as_str(), Some(by_thread(walls.writer.as_str()))),
        give_back(GHOST_RESOURCE, Some(by_thread(walls.writer.as_str()))),
        RowKind::Resource,
        launchs.as_str(),
        GHOST_RESOURCE,
        "work outside projects gives back an open project's hold",
    );
    assert_eq!(holders(&w, &launchs), 1, "the writer's hold stays");

    // A sealed thread's own hold and its own job's, on a resource an older
    // record left everywhere; never a sibling's.
    let vaults = resource(&mut w, "The vault printer", 3, compartments(&[&walls.vault_compartment]));
    let own_job = job_of(&mut w, &walls.inside);
    w.ok(World::agent(&walls.inside), take(vaults.as_str(), None));
    w.ok(w.member(), take(vaults.as_str(), Some(by_job(own_job.as_str()))));
    w.ok(World::agent(&walls.keeper), take(vaults.as_str(), None));
    reach_behind_its_back(&path, &vaults, everywhere());
    refused_alike(
        &mut w,
        &World::agent(&walls.inside),
        give_back(vaults.as_str(), Some(by_thread(walls.keeper.as_str()))),
        give_back(GHOST_RESOURCE, Some(by_thread(walls.keeper.as_str()))),
        RowKind::Resource,
        vaults.as_str(),
        GHOST_RESOURCE,
        "a sealed thread gives back its sibling's hold on an open resource",
    );
    w.ok(World::agent(&walls.inside), give_back(vaults.as_str(), Some(by_job(own_job.as_str()))));
    w.ok(World::agent(&walls.inside), give_back(vaults.as_str(), None));
    let row = w.store.find::<Resource>(vaults.as_str()).unwrap().unwrap();
    assert_eq!(row.holders.iter().map(|h| h.by.clone()).collect::<Vec<_>>(), vec![Runner::Thread { thread: walls.keeper.clone() }], "only the sibling's hold stays");
}

/// Review 1 P2-2: a thread is not moved behind a wall while it, a thread
/// under it, or a job of either holds a resource or waits for one that
/// would no longer reach it: refused, naming them, as sealing its project
/// would be. Once nothing stands on one, it moves.
#[test]
fn a_thread_moves_behind_a_wall_only_with_nothing_held_across_it() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let lamp = resource(&mut w, "The lamp", 1, everywhere());
    let move_into_vault = |thread: &ThreadId| command("thread.move", json!({ "thread": thread, "project": walls.vault }));
    let conflict = |w: &mut World, cmd: Command, names: &str, what: &str| {
        let before = snapshot(w);
        match w.refused(w.member(), cmd) {
            Rejected::Conflict { reason } => assert!(reason.contains(names), "{what}: {reason}"),
            other => panic!("{what}: refused as {other:?}"),
        }
        assert_eq!(snapshot(w), before, "{what}: nothing changed");
    };

    let mover = w.thread(None, "Notes to move");
    let job = job_of(&mut w, &mover);
    w.ok(w.member(), take(lamp.as_str(), Some(by_job(job.as_str()))));
    conflict(&mut w, move_into_vault(&mover), "holding The lamp", "its job holds an open resource");
    w.ok(w.member(), give_back(lamp.as_str(), Some(by_job(job.as_str()))));
    w.ok(w.member(), move_into_vault(&mover));
    assert_eq!(w.store.find::<Thread>(mover.as_str()).unwrap().unwrap().project.as_ref(), Some(&walls.vault), "it moved");

    let parent = w.thread(None, "Research to move");
    let mut create = new_thread(None, "A helper of it");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    let child: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.ok(World::agent(&walls.home), take(lamp.as_str(), None));
    assert!(matches!(w.ok(w.member(), take(lamp.as_str(), Some(by_thread(child.as_str())))).output, Output::Queued { .. }));
    conflict(&mut w, move_into_vault(&parent), "waiting for The lamp", "a thread under it waits for an open resource");
}

/// Review 1 P2-3: `reach.set` never narrows a place or an account past
/// owed work waiting on its room (`Capacity::{Place,Account}`), as it
/// never does past work that needs it.
#[test]
fn reach_set_never_strands_a_wait_on_a_place_or_an_accounts_room() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let office = w.place("The office machine", 2);
    w.account("Shared key");
    let outside_only = json!({ "projects": { "kind": "none" }, "threads": { "kind": "all_outside" } });
    for (what, on, target) in [
        ("a place's room", json!({ "kind": "capacity", "of": { "kind": "place", "place": office } }), json!({ "kind": "place", "place": office })),
        ("an account's room", json!({ "kind": "capacity", "of": { "kind": "account", "account": "Shared key" } }), json!({ "kind": "account", "account": "Shared key" })),
    ] {
        w.ok(w.member(), command("wait.add", json!({ "waiter": { "kind": "item", "item": walls.launch_item }, "on": on })));
        let before = snapshot(&w);
        match w.refused(w.member(), command("reach.set", json!({ "target": target, "reach": outside_only }))) {
            Rejected::Conflict { reason } => assert!(reason.contains("Order the paper"), "{what}: {reason}"),
            other => panic!("{what}: refused as {other:?}"),
        }
        assert_eq!(snapshot(&w), before, "{what}: nothing changed");
        w.ok(w.member(), command("wait.remove", json!({ "waiter": { "kind": "item", "item": walls.launch_item }, "on": on })));
    }
}

/// Review 1 P2-4: a helper a harness starts from sealed work (or from a
/// straddler) is never in a workspace role: one named by its name reads as
/// a name that names no role, and one named by its id as no role, word for
/// word as a ghost, for a new helper and one given a later task. Open work
/// still starts one in it.
#[test]
fn a_sealed_parent_never_starts_a_helper_in_a_workspace_role() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let reviewer = w.role("Reviewer", |_| {});
    // A machine every wall may run on, so each parent runs.
    let office = w.place("The office machine", 6);
    let every_wall = json!({ "projects": { "kind": "only", "projects": [walls.launch, walls.vault, walls.rival] }, "threads": { "kind": "all_outside" } });
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": office }, "reach": every_wall, "force": true })));
    let running = |w: &mut World, thread: &ThreadId| {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let state = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().state;
        assert_eq!(state, ThreadState::Running, "{thread} runs");
    };
    let wanted = |parent: &ThreadId, id: Option<&ThreadId>, role: Option<&str>, name: Option<&str>| {
        Command::HubHelperWanted(HelperWanted {
            id: id.cloned(),
            parent: parent.clone(),
            title: "A look".into(),
            role: role.map(|r| r.parse().unwrap()),
            role_name: name.map(Into::into),
            harness: None,
            model: None,
            item: None,
            no_queue: false,
            wait_mode: None,
            caller_in_vm: None,
            caller_node: None,
        })
    };
    running(&mut w, &walls.inside);
    // A helper of it, given a later task below.
    let mut create = new_thread(None, "A look before");
    create.parent = Some(ThreadParent { thread: walls.inside.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    for (what, id) in [("a new helper", None), ("a helper's later task", Some(&helper))] {
        let before = snapshot(&w);
        let kept = w.hub(wanted(&walls.inside, id, None, Some("Reviewer"))).unwrap_err();
        let gone = w.hub(wanted(&walls.inside, id, None, Some("No such role"))).unwrap_err();
        assert_eq!(
            format!("{kept:?}").replace("Reviewer", "<name>"),
            format!("{gone:?}").replace("No such role", "<name>"),
            "{what}: a workspace role's name reads as one that names none"
        );
        assert!(matches!(kept, Rejected::Invalid { .. }), "{what}: {kept:?}");
        let kept = w.hub(wanted(&walls.inside, id, Some(reviewer.as_str()), None)).unwrap_err();
        let gone = w.hub(wanted(&walls.inside, id, Some(GHOST_ROLE), None)).unwrap_err();
        hidden_as(RowKind::Role, &kept, reviewer.as_str(), &gone, GHOST_ROLE, &format!("{what}: a workspace role's id"));
        assert_eq!(snapshot(&w), before, "{what}: nothing was started");
    }

    // Open work still starts one in it.
    running(&mut w, &walls.worker);
    let started = w.hub(wanted(&walls.worker, None, None, Some("Reviewer")));
    assert!(!matches!(&started, Err(Rejected::Invalid { reason }) if reason.contains("no role here is named")), "{started:?}");
}
