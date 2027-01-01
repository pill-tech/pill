//! Why a thread's last turn failed may name the machine, the place or the
//! sandbox provider it ran at. The record repeats it to a parent and to a
//! project's Hive only as each may be told it, and never on what threads of
//! any project read: an item taken back, its events.
//!
//! Run with `cargo test -p pill-record --test walls turn_reason_sight::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::targets::ExecTarget;
use pill_proto::*;
use serde_json::json;

const MAC: &str = "SECRET Office Mac";
const FULL: &str = "its disk is full";
const UNTOLD: &str = "it ran, or was to run, where this thread is not told of";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// Two open projects, and a machine kept for the second alone.
struct Two {
    w: World,
    launch: ProjectId,
    office: ProjectId,
    mac: NodeId,
    /// The record's file.
    path: std::path::PathBuf,
}

fn two(name: &str) -> Two {
    let dir = std::env::temp_dir().join(format!("pill-turn-reason-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let mac: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: MAC.into(), public_key: format!("sha256:{}", "01".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&mac)).expect("its place").id;
    let [launch, office] = ["Launch", "Office"].map(|name| w.project(name));
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [office] }, "threads": { "kind": "none" } }, "force": true })));
    // Where the work of either runs.
    w.place("Anywhere", 8);
    w.ok(w.member(), command("place.update", json!({ "place": place, "name": "SECRET Office Place" })));
    Two { w, launch, office, mac, path }
}

/// The thread's turn, run and failed for `why`.
fn fails(w: &mut World, thread: &ThreadId, why: &str) -> Applied {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let turn = row(w, thread).turn;
    let failed = w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some(why.into()) })).unwrap();
    assert_eq!(row(w, thread).last_turn.unwrap().reason.as_deref(), Some(why), "kept whole on its thread");
    failed
}

/// A worker of `project` holding a claim on an item of it.
fn worker(w: &mut World, project: &ProjectId) -> (ThreadId, ItemId) {
    let outcome = w.outcome(project, "The work");
    let role = w.project_role(project, ProjectRole::Workhorse);
    let mut file = item_under(&outcome, "Draft it");
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = w.thread_in(project, &role, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    (worker, item)
}

/// What Hive was told by these events, starting with `head`.
fn hive_told(events: &[Event], head: &str) -> String {
    let told: Vec<&str> = events_of(events, EventKind::HiveTold).into_iter().filter_map(|event| event.detail["why"].as_str()).filter(|why| why.starts_with(head)).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    told[0].to_owned()
}

/// Every message waiting in any thread of `project`.
fn waiting(w: &World, project: &ProjectId) -> String {
    let threads = w.store.all::<Thread>().unwrap().into_iter().filter(|thread| thread.project.as_ref() == Some(project));
    threads.flat_map(|thread| thread.queued).map(|message| message.text).collect::<Vec<_>>().join("\n")
}

/// A worker that failed holding a claim, and the claim taken back from it
/// after: its project's Hive is told why where it is told of the machine the
/// words name, else that it is not told; the item and every event of the
/// claim say that it failed and never why, whoever may read them.
#[test]
fn a_dead_claims_reason_is_told_to_hive_as_it_may_be_told_and_never_on_the_item() {
    let Two { mut w, launch, office, .. } = two("dead-claim");
    let named = format!("{MAC} went away");
    for (project, told) in [(&office, true), (&launch, false)] {
        let (worker, item) = worker(&mut w, project);
        let failed = fails(&mut w, &worker, &named);
        let expected = if told { named.as_str() } else { UNTOLD };
        let at_once = hive_told(&failed.events, "A worker failed holding its claim");
        assert!(at_once.ends_with(&format!(": {expected}")), "{at_once}");

        w.pass(31 * MINUTE);
        let ticked = w.tick();
        let taken: Vec<&Event> = events_of(&ticked, EventKind::ItemClaimReclaimed).into_iter().filter(|event| event.row.id == item.as_str()).collect();
        assert_eq!(taken.len(), 1, "taken back");
        assert!(taken[0].detail["failed_ms"].is_i64() && taken[0].detail["failed_turn"].is_string(), "{}", taken[0].detail);
        let off = events_of(&ticked, EventKind::ItemAutoDispatchOff);
        for event in taken.iter().chain(&off) {
            assert!(!event.detail.to_string().contains("SECRET"), "{}", event.detail);
        }
        let fenced = w.item(&item).fenced.expect("fenced");
        assert_eq!((fenced.thread, fenced.why.as_str()), (worker, "reclaimed by the hub: its thread failed 31m00s ago"));
        let back = hive_told(&ticked, "A dead claim was taken back");
        assert!(back.ends_with(&format!("its thread failed 31m00s ago: {expected}")), "{back}");
        assert_eq!(waiting(&w, project).contains("SECRET"), told, "{}", waiting(&w, project));
    }
}

/// The schedule's check-in opens with the project's digest: why a claim's
/// thread failed is said there as the project's Hive may be told it.
#[test]
fn a_periodic_digest_says_why_a_claim_failed_as_hive_may_be_told_it() {
    let Two { mut w, launch, office, .. } = two("digest");
    let named = format!("{MAC} went away");
    for (project, told) in [(&office, true), (&launch, false)] {
        let (worker, _) = worker(&mut w, project);
        // Nothing but the digest says it from here.
        fails(&mut w, &worker, &named);
        let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|thread| thread.project.as_ref() == Some(project)).collect();
        for message in threads.iter().flat_map(|thread| thread.queued.iter().map(|message| (thread.id.clone(), message.id.clone()))) {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: message.0, message: message.1 }));
        }
        assert!(!waiting(&w, project).contains("SECRET"), "the premise");
        w.pass(12 * MINUTE);
        w.tick();
        let digest = waiting(&w, project);
        assert!(digest.contains("Failed claims") && digest.contains(if told { &named } else { UNTOLD }), "{digest}");
        assert_eq!(digest.contains("SECRET"), told, "{digest}");
    }
}

/// A parent is told why its helper failed only where it is told of the
/// machine: not where the words name one it is not told of, nor, itself in an
/// Isolated VM and so told of no bare machine, where the helper runs on one,
/// whatever the words. A parent told of it hears why.
#[test]
fn a_parent_is_told_why_its_helper_failed_only_as_it_may_be_told() {
    let Two { mut w, launch, office, mac, path } = two("parent");
    let named = format!("{MAC} went away");
    for (parents, in_vm, on, why, told) in [
        (&launch, false, None, named.as_str(), false),
        (&office, true, Some(&mac), FULL, false),
        (&launch, false, None, FULL, true),
        (&office, false, Some(&mac), named.as_str(), true),
    ] {
        let parent = w.thread(Some(parents), "Parent");
        let mut create = new_thread(Some(&office), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        create.target = on.map(|node| format!("node:{node}").parse().unwrap());
        let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
        if in_vm {
            let raw = rusqlite::Connection::open(&path).unwrap();
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.target', ?1) WHERE id = ?2", [format!("vm:{mac}").as_str(), parent.as_str()]).unwrap(), 1);
        }
        fails(&mut w, &helper, why);
        let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
        let expected = if told { why } else { UNTOLD };
        assert!(said.contains(&format!("({helper}) failed: {expected}. Check its thread")), "{why}, on {on:?}, its parent in a VM {in_vm}: {said}");
        assert_eq!(said.contains("SECRET"), told && why.contains("SECRET"), "{said}");
    }
}

const UNTOLD_RUN: &str = "it could not go through where it runs, which this thread is not told of";
const UNTOLD_WATCH: &str = "it cannot run where it is to run, which this thread is not told of";

/// A routine of `project` that runs when asked, or while it watches.
fn routine(w: &mut World, project: &ProjectId, when: RoutineWhen, does: RoutineDoes) -> RoutineId {
    let create = RoutineCreate { id: None, scope: Scope::Project { project: project.clone() }, name: "Night sweep".into(), note: String::new(), reads: None, when, does, settings: RoutineSettings::default(), gate: None };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

fn turning() -> RoutineDoes {
    RoutineDoes::Turn { text: "Look over the night.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None }
}

fn inline(content: &str) -> RoutineScript {
    RoutineScript::Inline { interpreter: "bash".into(), content: content.into() }
}

fn run_now(w: &mut World, routine: &RoutineId) -> Routine {
    w.pass(2 * MINUTE);
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    w.store.find::<Routine>(routine.as_str()).unwrap().unwrap()
}

/// The error kept on the routine's one run.
fn kept(w: &World, routine: &RoutineId) -> String {
    let runs: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|run| &run.routine == routine).collect();
    assert_eq!(runs.len(), 1, "{runs:?}");
    runs[0].error.clone().expect("it failed")
}

/// A routine of `project` whose turn failed for `why`.
fn turn_fails(w: &mut World, project: &ProjectId, why: &str) {
    let id = routine(w, project, RoutineWhen::Manual, turning());
    let thread = run_now(w, &id).last_thread.expect("the thread it turns in");
    fails(w, &thread, why);
    assert_eq!(kept(w, &id), format!("its turn failed: {why}"), "the premise: kept on its run as said");
}

/// A routine of `project` whose script, pinned to `node`, failed for `why`.
fn script_fails(w: &mut World, project: &ProjectId, node: &NodeId, why: &str) {
    let does = RoutineDoes::Script { script: inline("make backup"), runs_on: RoutineRunsOn::Node { node: node.clone() }, timeout_ms: None, env_keys: vec![], env_secrets: Default::default(), on_error: None };
    let id = routine(w, project, RoutineWhen::Manual, does);
    let run = run_now(w, &id).running.expect("a run waits on its script").run;
    w.hub(Command::HubRoutineScriptFinished(RoutineScriptFinished { run, exit_code: None, timed_out: false, duration_ms: 1_200, summary: None, error: Some(why.into()), node: None, infra: false })).unwrap();
    assert!(kept(w, &id).contains(why), "the premise: kept on its run as said: {}", kept(w, &id));
}

/// A routine of `project` whose watcher, pinned nowhere, went down for `why`
/// on `node`, for good (`crashed`) or to be started again.
fn watcher_fails(w: &mut World, project: &ProjectId, node: &NodeId, why: &str, crashed: bool) {
    let when = RoutineWhen::Watch(RoutineWatch { script: inline("tail -F app.log"), runs_on: RoutineRunsOn::ProjectDefault, debounce_ms: None, coalesce: true, env_keys: vec![], env_secrets: Default::default() });
    let id = routine(w, project, when, turning());
    w.hub(Command::HubRoutineWatchStateChanged(RoutineWatchStateChanged { routine: id.clone(), report: RoutineWatchReport::Failed { node: node.clone(), error: why.into(), parked: crashed } })).unwrap();
    let status = w.store.find::<Routine>(id.as_str()).unwrap().unwrap().watch.unwrap().status;
    let (RoutineWatchStatus::Crashed { last_error, .. } | RoutineWatchStatus::Backoff { last_error, .. }) = &status else { panic!("{status:?}") };
    assert_eq!((last_error.as_str(), matches!(status, RoutineWatchStatus::Crashed { .. })), (why, crashed), "the premise: kept as said");
}

/// What the next periodic check-in of `project` opens with, and nothing told
/// to its Hive before it. A worker's failed claim there is something to open
/// for.
fn digest(w: &mut World, project: &ProjectId) -> String {
    let (worker, _) = worker(w, project);
    fails(w, &worker, "it lost its way");
    for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|thread| thread.project.as_ref() == Some(project)) {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
    assert_eq!(waiting(w, project), "", "the premise");
    w.pass(12 * MINUTE);
    w.tick();
    let digest = waiting(w, project);
    assert!(digest.contains("Night sweep") && digest.contains("Failed claims"), "{digest}");
    digest
}

/// `machine` can run Isolated VMs.
fn vm_ready(w: &mut World, machine: &NodeId) {
    let report = pill_proto::vm::VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
    w.hub(Command::HubNodeVmReported(NodeVmReported { node: machine.clone(), report })).unwrap();
}

/// The digest says why a routine's run or its watcher failed as the project's
/// Hive may be told it as the check-in opens, whatever was kept as it failed:
/// not where the words name a machine it is not told of, though the routine
/// runs nowhere in particular; not where it runs on a bare machine and its
/// Hive in an Isolated VM; nor what the machine's reach no longer lets it be
/// told. A Hive told of the machine hears why.
#[test]
fn a_periodic_digest_says_why_a_routine_failed_as_hive_may_be_told_it() {
    let named = format!("{MAC} went away");
    for what in ["turn", "watcher crashed", "watcher backing off"] {
        for told in [true, false] {
            let Two { mut w, launch, office, .. } = two(&format!("routine-{}-{told}", what.replace(' ', "-")));
            let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
            let project = if told { &office } else { &launch };
            let untold = match what {
                "turn" => {
                    turn_fails(&mut w, project, &named);
                    UNTOLD_RUN
                }
                watcher => {
                    watcher_fails(&mut w, project, &shared, &named, watcher == "watcher crashed");
                    UNTOLD_WATCH
                }
            };
            let digest = digest(&mut w, project);
            assert!(digest.contains(if told { &named } else { untold }), "{what}: {digest}");
            assert_eq!(digest.contains("SECRET"), told, "{what}: {digest}");
        }
    }
}

#[test]
fn a_periodic_digest_tells_a_hive_in_a_vm_nothing_of_a_routine_on_a_bare_machine() {
    for in_vm in [false, true] {
        let Two { mut w, office, mac, .. } = two(&format!("routine-vm-{in_vm}"));
        if in_vm {
            vm_ready(&mut w, &mac);
            let hive = w.project_role(&office, ProjectRole::Hive);
            w.ok(w.member(), command("role.update", json!({ "role": hive, "target": format!("vm:{mac}") })));
        }
        script_fails(&mut w, &office, &mac, FULL);
        let digest = digest(&mut w, &office);
        assert_eq!((digest.contains(FULL), digest.contains(UNTOLD_RUN)), (!in_vm, in_vm), "{digest}");
    }
}

#[test]
fn a_periodic_digest_says_nothing_of_a_machine_kept_from_its_project_since() {
    let named = format!("{MAC} went away");
    for what in ["turn", "watcher"] {
        let Two { mut w, launch, office, mac, .. } = two(&format!("routine-narrowed-{what}"));
        if what == "turn" {
            turn_fails(&mut w, &office, &named);
        } else {
            watcher_fails(&mut w, &office, &mac, FULL, false);
        }
        let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&mac)).expect("its place").id;
        w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": { "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } }, "force": true })));
        let digest = digest(&mut w, &office);
        assert!(digest.contains(if what == "turn" { UNTOLD_RUN } else { UNTOLD_WATCH }), "{what}: {digest}");
        assert!(!digest.contains("SECRET") && !digest.contains(FULL), "{what}: {digest}");
    }
}

/// A check-in there to hear what is told may be kept in an Isolated VM of its
/// own, though its role runs in none: it is not told then why a turn on the
/// bare machine failed, though it may be told that machine's name.
#[test]
fn a_check_in_in_a_vm_of_its_own_is_told_of_no_bare_machine() {
    let Two { mut w, office, mac, path, .. } = two("check-in-vm");
    let on_mac = |w: &mut World| {
        let (thread, _) = worker(w, &office);
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(ExecTarget::Node { node: mac.clone() }), continue_with: None }));
        thread
    };
    let first = on_mac(&mut w);
    let told = hive_told(&fails(&mut w, &first, FULL).events, "A worker failed holding its claim");
    assert!(told.ends_with(&format!(": {FULL}")), "the premise: its role is told: {told}");
    let check_in = w.store.find::<Project>(office.as_str()).unwrap().unwrap().check_in.expect("the check-in told of it");
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.target', ?1) WHERE id = ?2", [format!("vm:{mac}").as_str(), check_in.as_str()]).unwrap(), 1);
    drop(raw);
    let second = on_mac(&mut w);
    let failed = fails(&mut w, &second, FULL);
    let told = events_of(&failed.events, EventKind::HiveTold);
    let told: Vec<&str> = told.iter().filter_map(|event| event.detail["why"].as_str()).filter(|why| why.contains(second.as_str())).collect();
    assert!(told.len() == 1 && told[0].ends_with(&format!(": {UNTOLD}")), "{told:?}");
    let waits: String = row(&w, &check_in).queued.iter().map(|message| message.text.as_str()).collect();
    assert!(waits.contains(told[0]), "told to that check-in: {waits}");
}

/// The same check-in while it runs blocked on an ask of its own: it is told
/// word for word for its next turn all the same (#27655), so it is weighed
/// by where it is kept, never by its role alone.
#[test]
fn a_blocked_check_in_in_a_vm_of_its_own_is_told_of_no_bare_machine() {
    let Two { mut w, office, mac, path, .. } = two("blocked-check-in-vm");
    let on_mac = |w: &mut World| {
        let (thread, _) = worker(w, &office);
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: thread.clone(), target: Some(ExecTarget::Node { node: mac.clone() }), continue_with: None }));
        thread
    };
    let first = on_mac(&mut w);
    fails(&mut w, &first, FULL);
    let check_in = w.store.find::<Project>(office.as_str()).unwrap().unwrap().check_in.expect("the check-in told of it");
    // It runs, what it was told taken, and blocks on an ask of its own.
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: check_in.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in row(&w, &check_in).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: check_in.clone(), message: message.id })).unwrap();
    }
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(&check_in),
        Command::AskRaise(AskRaise {
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            deliverables: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(check_in.clone()),
            to: None,
            title: "Which budget?".into(),
            attachments: Vec::new(),
            blocking: true,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let raw = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.target', ?1) WHERE id = ?2", [format!("vm:{mac}").as_str(), check_in.as_str()]).unwrap(), 1);
    drop(raw);
    assert_eq!(row(&w, &check_in).state, ThreadState::Running, "the premise");
    assert!(row(&w, &check_in).queued.is_empty(), "the premise: nothing waits in it");

    let second = on_mac(&mut w);
    let failed = fails(&mut w, &second, FULL);
    let told: Vec<&Event> = events_of(&failed.events, EventKind::HiveTold).into_iter().filter(|e| e.detail["why"].as_str().is_some_and(|why| why.contains(second.as_str()))).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].detail["thread"], check_in.as_str(), "told to that check-in");
    let waits: String = row(&w, &check_in).queued.iter().map(|message| message.text.as_str()).collect();
    assert!(waits.contains(UNTOLD) && !waits.contains(FULL), "{waits}");
}

/// A thread set to run in any sandbox ran in one of a provider its reader is
/// not told of: why it failed is not told, though the words name nothing. Nor
/// is it kept on a routine's run for work the provider no longer serves.
#[test]
fn a_turn_in_any_sandbox_is_weighed_by_the_provider_it_ran_in() {
    let Two { mut w, launch, office, .. } = two("sandbox");
    w.ok(w.member(), command("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/lab", "name": "SECRET Lab", "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } })));
    let lab = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[0].id.clone();
    let kept_for = |w: &mut World, project: &ProjectId| {
        w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": lab }, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } }, "force": true })));
    };
    kept_for(&mut w, &office);
    w.ok(w.member(), command("project.set_target", json!({ "project": office, "target": "sandbox:auto" })));
    // Its turn, begun in the provider's sandbox and not ended.
    let begins = |w: &mut World, thread: &ThreadId| {
        if row(w, thread).state != ThreadState::Running {
            w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        }
        let turn = row(w, thread).turn.expect("its turn");
        w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(lab.clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        let on = row(w, thread);
        assert_eq!((on.node.as_ref(), on.target.as_ref(), on.sandbox_provider.as_ref()), (None, None, Some(&lab)), "the premise: in its sandbox, set to none by name");
    };
    let ends = |w: &mut World, thread: &ThreadId| {
        let turn = row(w, thread).turn;
        w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some(FULL.into()) })).unwrap();
    };
    for (parents, told) in [(&launch, false), (&office, true)] {
        let parent = w.thread(Some(parents), "Parent");
        let mut create = new_thread(Some(&office), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
        begins(&mut w, &helper);
        ends(&mut w, &helper);
        let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
        assert!(said.contains(&format!("({helper}) failed: {}. Check its thread", if told { FULL } else { UNTOLD })), "told {told}: {said}");
    }

    let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
    let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
    begins(&mut w, &thread);
    kept_for(&mut w, &launch);
    ends(&mut w, &thread);
    let error = kept(&w, &id);
    assert!(error.starts_with("its turn failed: no such sandbox provider reaches this work") && !error.contains(FULL), "{error}");
}

/// Two sandbox providers that serve everyone, the first of a name to keep,
/// and `project` set to run in any sandbox.
fn in_any_sandbox(w: &mut World, project: &ProjectId) -> Vec<SandboxProviderId> {
    for (plugin, name) in [("/opt/lab", "SECRET Lab"), ("/opt/open", "Everyone's")] {
        w.ok(w.member(), command("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": name, "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } })));
    }
    w.ok(w.member(), command("project.set_target", json!({ "project": project, "target": "sandbox:auto" })));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().map(|provider| provider.id).collect()
}

/// A turn set to run in any sandbox that failed before it was in one: its
/// project's Hive is told why only where it is told of every provider the
/// turn may have been tried at. One kept for that thread alone may have been
/// it; one its work may not use withholds nothing.
#[test]
fn a_turn_in_no_sandbox_yet_is_weighed_by_a_provider_kept_for_its_thread() {
    for told in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("unstarted-kept-{told}"));
        let ids = in_any_sandbox(&mut w, &office);
        let (worker, _) = worker(&mut w, &office);
        let reach = if told {
            json!({ "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } })
        } else {
            json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker] } })
        };
        w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": ids[0] }, "reach": reach, "force": true })));
        let failed = fails(&mut w, &worker, FULL);
        assert_eq!(row(&w, &worker).sandbox_providers().count(), 0, "the premise: in none yet");
        let said = hive_told(&failed.events, "A worker failed holding its claim");
        assert!(said.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "told {told}: {said}");
    }
}

/// So too a helper's parent, whose work its helper's is as well: a provider
/// kept from either is none the helper may use, so it withholds nothing.
/// Where that leaves none, nothing says whose the words are: not told.
#[test]
fn a_turn_in_no_sandbox_yet_is_weighed_by_every_provider_its_work_may_use() {
    let Two { mut w, launch, office, .. } = two("unstarted");
    let ids = in_any_sandbox(&mut w, &office);
    // Both serve everyone; the first is kept for its project, then for the
    // other; then neither serves its project.
    for (kept_for, to_launch, to_office) in [(None, true, true), (Some((0, &office)), true, true), (Some((0, &launch)), true, true), (Some((1, &launch)), false, false)] {
        if let Some((provider, project)) = kept_for {
            w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": ids[provider] }, "reach": { "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } }, "force": true })));
        }
        for (parents, told) in [(&launch, to_launch), (&office, to_office)] {
            let parent = w.thread(Some(parents), "Parent");
            let mut create = new_thread(Some(&office), "Helper");
            create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
            let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
            w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
            fails(&mut w, &helper, FULL);
            assert_eq!(row(&w, &helper).sandbox_providers().count(), 0, "the premise: in none yet");
            let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
            assert!(said.contains(&format!("({helper}) failed: {}. Check its thread", if told { FULL } else { UNTOLD })), "{kept_for:?}, told {told}: {said}");
        }
    }
}

/// The sandbox provider, kept for whom `reach` says.
fn provider_kept(w: &mut World, provider: &SandboxProviderId, reach: serde_json::Value) {
    w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "sandbox_provider", "provider": provider }, "reach": reach, "force": true })));
}

fn for_project(project: &ProjectId) -> serde_json::Value {
    json!({ "projects": { "kind": "only", "projects": [project] }, "threads": { "kind": "none" } })
}

/// A turn of the thread's, run in a sandbox of `provider` and completed: it
/// lives there from then on.
fn ran_in(w: &mut World, thread: &ThreadId, provider: &SandboxProviderId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let turn = row(w, thread).turn;
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone().expect("its turn"), node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(provider.clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert_eq!(row(w, thread).sandbox_provider.as_ref(), Some(provider), "the premise: kept as its turn ended");
}

/// The provider a thread lives in says nothing of a later turn that never
/// started: that one is weighed by every provider it may have been tried at
/// too, as its project's Hive is told why it failed.
#[test]
fn a_later_turn_in_no_sandbox_yet_is_weighed_by_more_than_the_provider_an_earlier_one_ran_in() {
    for (case, told) in [("thread", false), ("elsewhere", true), ("everyone", true)] {
        let Two { mut w, launch, office, .. } = two(&format!("later-{case}"));
        let ids = in_any_sandbox(&mut w, &office);
        let (worker, _) = worker(&mut w, &office);
        match case {
            "thread" => provider_kept(&mut w, &ids[0], json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker] } })),
            "elsewhere" => provider_kept(&mut w, &ids[0], for_project(&launch)),
            _ => {}
        }
        ran_in(&mut w, &worker, &ids[1]);
        let failed = fails(&mut w, &worker, FULL);
        assert_eq!(row(&w, &worker).sandbox_provider.as_ref(), Some(&ids[1]), "the premise: the earlier turn's still");
        let said = hive_told(&failed.events, "A worker failed holding its claim");
        assert!(said.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "{case}: {said}");
    }
}

/// Nor is it told where its work may use no provider any more, to a parent
/// told of the one an earlier turn ran in.
#[test]
fn a_later_turn_no_provider_serves_is_told_to_none_by_the_one_an_earlier_one_ran_in() {
    let Two { mut w, launch, office, .. } = two("later-none");
    let ids = in_any_sandbox(&mut w, &office);
    let helpers = [&launch, &office].map(|parents| {
        let parent = w.thread(Some(parents), "Parent");
        let mut create = new_thread(Some(&office), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        ran_in(&mut w, &helper, &ids[1]);
        w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
        (parent, helper)
    });
    for provider in &ids {
        provider_kept(&mut w, provider, for_project(&launch));
    }
    for (parent, helper) in helpers {
        fails(&mut w, &helper, FULL);
        assert_eq!(row(&w, &helper).sandbox_provider.as_ref(), Some(&ids[1]), "the premise: the earlier turn's still");
        let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
        assert!(said.contains(&format!("({helper}) failed: {UNTOLD}. Check its thread")) && !said.contains(FULL), "{said}");
    }
}

/// A routine's turn that no provider serves any more as it fails: its run,
/// which every thread of the work reads, keeps that and never why, though an
/// earlier run's turn was in a sandbox.
#[test]
fn a_routines_turn_no_provider_serves_keeps_no_reason_on_its_run() {
    for ran_before in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("routine-none-{ran_before}"));
        let ids = in_any_sandbox(&mut w, &office);
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        if ran_before {
            let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
            ran_in(&mut w, &thread, &ids[1]);
        }
        let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        assert_eq!(row(&w, &thread).sandbox_provider.as_ref(), ran_before.then_some(&ids[1]), "the premise");
        for provider in &ids {
            provider_kept(&mut w, provider, for_project(&launch));
        }
        fails(&mut w, &thread, FULL);
        let errors: Vec<String> = w.store.all::<Run>().unwrap().into_iter().filter(|run| run.routine == id).filter_map(|run| run.error).collect();
        assert!(errors.len() == 1 && errors[0].starts_with("its turn failed: no such sandbox provider reaches this work") && !errors[0].contains(FULL), "ran before {ran_before}: {errors:?}");
    }
}

/// A contact's conversation is told of no place, one on no machine that
/// serves everyone too.
#[test]
fn a_contacts_conversation_is_told_of_no_place() {
    let Two { mut w, office, path, .. } = two("contact");
    for contact in [false, true] {
        let parent = w.thread(Some(&office), "Parent");
        let mut create = new_thread(Some(&office), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        let helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
        if contact {
            let tag = json!({ "session_context": "message_assistant", "contact_id": "ctc_01JD00000000000000000000ZZ", "contact_name": "A contact", "contact_tier": "trusted", "line": "iMessage" });
            let raw = rusqlite::Connection::open(&path).unwrap();
            assert_eq!(raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?1)) WHERE id = ?2", [tag.to_string().as_str(), parent.as_str()]).unwrap(), 1);
            assert!(row(&w, &parent).contact_conversation(), "the premise");
        }
        fails(&mut w, &helper, "Anywhere is full");
        let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
        assert!(said.contains(&format!("failed: {}. Check its thread", if contact { UNTOLD } else { "Anywhere is full" })), "contact {contact}: {said}");
    }
}

// --------------------------------- where the turn was tried, as it ended

/// Where the thread's last turn was tried, as it is kept.
fn tried(w: &World, thread: &ThreadId) -> Vec<ExecTarget> {
    row(w, thread).last_turn.expect("its last turn").tried
}

fn sandbox(provider: &SandboxProviderId) -> ExecTarget {
    ExecTarget::Sandbox { provider: provider.clone() }
}

fn project_runs_at(w: &mut World, project: &ProjectId, target: &ExecTarget) {
    w.ok(w.member(), command("project.set_target", json!({ "project": project, "target": target })));
}

fn provider_removed(w: &mut World, provider: &SandboxProviderId) {
    w.ok(w.member(), command("sandbox_provider.remove", json!({ "provider": provider })));
}

/// A parent in each of `parents`, waiting on nothing yet, and its helper in
/// `project`.
fn helped<const N: usize>(w: &mut World, parents: [&ProjectId; N], project: &ProjectId) -> [(ThreadId, ThreadId); N] {
    parents.map(|parents| {
        let parent = w.thread(Some(parents), "Parent");
        let mut create = new_thread(Some(project), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        (parent, made(&w.ok(w.member(), Command::ThreadCreate(create))))
    })
}

/// What the parent is told of its helper, done already, as it waits on it
/// only now.
fn reported(w: &mut World, (parent, helper): &(ThreadId, ThreadId)) -> String {
    assert!(row(w, parent).queued.is_empty(), "the premise: told nothing as it ended");
    w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "helpers": [helper] })));
    row(w, parent).queued.iter().map(|message| message.text.as_str()).collect()
}

/// The thread's turn, begun and not ended.
fn turn_wanted(w: &mut World, thread: &ThreadId) -> TurnId {
    if row(w, thread).state != ThreadState::Running {
        let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(started.output, Output::Started, "{:?}", started.output);
    }
    row(w, thread).turn.expect("its turn")
}

/// The thread's turn, cut short for now: it waits to go on.
fn parks(w: &mut World, thread: &ThreadId) -> TurnId {
    let turn = turn_wanted(w, thread);
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn.clone()), how: HowEnded::Interrupted, reason: Some("no sandbox yet".into()) })).unwrap();
    turn
}

fn given_up(w: &mut World, thread: &ThreadId, turn: TurnId, why: &str) -> Applied {
    let given = w.hub(Command::HubTurnAbandoned(TurnAbandoned { thread: thread.clone(), turn, reason: why.into() })).unwrap();
    assert_eq!(given.output, Output::Done);
    given
}

/// Why a turn failed that was tried at a provider removed since is told to
/// nobody else, where another provider goes on serving the work: nothing
/// says any more whom the one that is gone was kept for, and the words may
/// name it. So too where a list that named it keeps the rest. The thread
/// itself keeps its reason whole.
#[test]
fn why_a_turn_failed_is_not_told_once_a_provider_it_was_tried_at_is_removed() {
    const BOTH: &str = "SECRET Lab and Everyone's are both full";
    for listed in [false, true] {
        for removed in [false, true] {
            let Two { mut w, launch, office, .. } = two(&format!("removed-{listed}-{removed}"));
            let ids = in_any_sandbox(&mut w, &office);
            let list = ExecTarget::SandboxChain { providers: ids.clone() };
            if listed {
                project_runs_at(&mut w, &office, &list);
            }
            let pairs = helped(&mut w, [&launch, &office], &office);
            for (_, helper) in &pairs {
                fails(&mut w, helper, BOTH);
            }
            let at = if listed { vec![list.clone()] } else { ids.iter().map(sandbox).collect() };
            provider_kept(&mut w, &ids[0], for_project(&office));
            if removed {
                provider_removed(&mut w, &ids[0]);
                let target = w.store.find::<Project>(office.as_str()).unwrap().unwrap().target;
                assert_eq!(target, Some(if listed { sandbox(&ids[1]) } else { ExecTarget::SandboxAuto }), "the premise: the other still serves it");
            }
            for (pair, told) in pairs.iter().zip([false, !removed]) {
                assert_eq!(tried(&w, &pair.1), at, "listed {listed}, removed {removed}");
                let said = reported(&mut w, pair);
                let expected = if told { BOTH } else { UNTOLD };
                assert!(said.contains(&format!("({}) failed: {expected}", pair.1)), "listed {listed}, removed {removed}, told {told}: {said}");
                assert_eq!(said.contains("SECRET"), told, "{said}");
                assert_eq!(row(&w, &pair.1).last_turn.unwrap().reason.as_deref(), Some(BOTH), "whole on its thread");
            }
        }
    }
}

/// Why a turn failed stays told by where it was tried, wherever its thread
/// is set to run since: a parent told of the new target alone is not told
/// what went wrong at the old one, though the words name nothing. A parent
/// told of both is.
#[test]
fn why_a_turn_failed_is_told_by_where_it_was_tried_though_its_thread_is_moved_since() {
    for to_machine in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("moved-{to_machine}"));
        let ids = in_any_sandbox(&mut w, &office);
        let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        let pairs = helped(&mut w, [&launch, &office], &office);
        for (_, helper) in &pairs {
            fails(&mut w, helper, FULL);
        }
        provider_kept(&mut w, &ids[0], for_project(&office));
        project_runs_at(&mut w, &office, &if to_machine { ExecTarget::Node { node: shared } } else { sandbox(&ids[1]) });
        for (pair, told) in pairs.iter().zip([false, true]) {
            assert_eq!(tried(&w, &pair.1), [sandbox(&ids[0]), sandbox(&ids[1])]);
            let said = reported(&mut w, pair);
            assert!(said.contains(&format!("({}) failed: {}", pair.1, if told { FULL } else { UNTOLD })), "to a machine {to_machine}, told {told}: {said}");
            assert_eq!(said.contains(FULL), told, "{said}");
        }
    }
}

/// The same of a project's Hive, as the periodic digest opens and as the dead
/// claim is taken back, both after its project is set to run elsewhere.
#[test]
fn hive_is_told_why_a_claim_failed_by_where_it_was_tried_though_its_project_is_moved_since() {
    for told in [false, true] {
        for reclaimed in [false, true] {
            let Two { mut w, office, .. } = two(&format!("moved-hive-{told}-{reclaimed}"));
            let ids = in_any_sandbox(&mut w, &office);
            let (worker, _) = worker(&mut w, &office);
            let reach = if told { for_project(&office) } else { json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker] } }) };
            provider_kept(&mut w, &ids[0], reach);
            fails(&mut w, &worker, FULL);
            for thread in w.store.all::<Thread>().unwrap().into_iter().filter(|thread| thread.project.as_ref() == Some(&office)) {
                for message in &thread.queued {
                    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
                }
            }
            assert_eq!(waiting(&w, &office), "", "the premise");
            project_runs_at(&mut w, &office, &sandbox(&ids[1]));
            w.pass(if reclaimed { 31 } else { 12 } * MINUTE);
            let ticked = w.tick();
            if reclaimed {
                let back = hive_told(&ticked, "A dead claim was taken back");
                assert!(back.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "told {told}: {back}");
            }
            let hears = waiting(&w, &office);
            assert!(hears.contains(if told { FULL } else { UNTOLD }), "told {told}, reclaimed {reclaimed}: {hears}");
            assert_eq!(hears.contains(FULL), told, "reclaimed {reclaimed}: {hears}");
        }
    }
}

/// A turn that no provider served as it failed: nothing said whose the words
/// were then, so one that serves the work since tells them to nobody.
#[test]
fn a_turn_no_provider_served_is_told_to_none_though_one_serves_its_work_since() {
    let Two { mut w, launch, office, .. } = two("none-then-one");
    let ids = in_any_sandbox(&mut w, &office);
    for provider in &ids {
        provider_kept(&mut w, provider, for_project(&launch));
    }
    let pairs = helped(&mut w, [&launch, &office], &office);
    for (_, helper) in &pairs {
        fails(&mut w, helper, FULL);
    }
    provider_kept(&mut w, &ids[1], json!({}));
    for pair in &pairs {
        assert_eq!(tried(&w, &pair.1), [ExecTarget::SandboxAuto]);
        let said = reported(&mut w, pair);
        assert!(said.contains(&format!("({}) failed: {UNTOLD}", pair.1)) && !said.contains(FULL), "{said}");
    }
}

/// Each turn is kept with where it was tried itself, never with where an
/// earlier one was; and one that completed with none, its row as it was
/// before any was kept.
#[test]
fn a_later_turn_keeps_nothing_of_where_an_earlier_one_was_tried() {
    let Two { mut w, office, .. } = two("not-sticky");
    let ids = in_any_sandbox(&mut w, &office);
    let (worker, _) = worker(&mut w, &office);
    provider_kept(&mut w, &ids[0], json!({ "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker] } }));
    let first = hive_told(&fails(&mut w, &worker, FULL).events, "A worker failed holding its claim");
    assert!(first.ends_with(&format!(": {UNTOLD}")), "{first}");
    assert_eq!(tried(&w, &worker), [sandbox(&ids[0]), sandbox(&ids[1])]);

    project_runs_at(&mut w, &office, &sandbox(&ids[1]));
    let second = hive_told(&fails(&mut w, &worker, FULL).events, "A worker failed holding its claim");
    assert_eq!(tried(&w, &worker), [sandbox(&ids[1])]);
    assert!(second.ends_with(&format!(": {FULL}")), "{second}");

    let turn = turn_wanted(&mut w, &worker);
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    assert_eq!(tried(&w, &worker), []);
    let kept = serde_json::to_value(row(&w, &worker).last_turn).unwrap();
    assert!(kept.get("tried").is_none(), "{kept}");
    // A row from before any was kept reads as one that says none.
    assert_eq!(serde_json::from_value::<TurnOver>(kept).unwrap().tried, []);
}

/// A turn that waited for its sandbox and is given up is kept with where it
/// was tried as it was cut, beside where it was to go on: neither a provider
/// removed nor a project moved while it waited tells why to who was not told
/// of the first, its parent or its routine's run.
#[test]
fn a_turn_given_up_keeps_where_it_was_tried_before_it_waited() {
    for (change, told) in [("nothing", true), ("removed", false), ("moved", false)] {
        let Two { mut w, launch, office, .. } = two(&format!("given-up-{change}"));
        let ids = in_any_sandbox(&mut w, &office);
        let [(parent, helper)] = helped(&mut w, [&office], &office);
        w.ok(w.member(), command("thread.wait_helpers", json!({ "thread": parent, "indefinite": true })));
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        let turning = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        let cut = [&helper, &turning].map(|thread| parks(&mut w, thread));
        for thread in [&helper, &turning] {
            assert_eq!(tried(&w, thread), [sandbox(&ids[0]), sandbox(&ids[1])], "as it was cut");
        }
        match change {
            "removed" => provider_removed(&mut w, &ids[0]),
            "moved" => {
                provider_kept(&mut w, &ids[0], for_project(&launch));
                project_runs_at(&mut w, &office, &sandbox(&ids[1]));
            }
            _ => {}
        }
        for (thread, turn) in [&helper, &turning].into_iter().zip(cut) {
            given_up(&mut w, thread, turn, FULL);
            assert_eq!(tried(&w, thread), [sandbox(&ids[0]), sandbox(&ids[1])], "{change}: as it is given up");
        }
        let said: String = row(&w, &parent).queued.iter().map(|message| message.text.as_str()).collect();
        assert!(said.contains(&format!("({helper}) failed: {}", if told { FULL } else { UNTOLD })), "{change}: {said}");
        let error = kept(&w, &id);
        assert_eq!(error == format!("its turn failed: {FULL}"), told, "{change}: {error}");
        assert!(told || error.starts_with("its turn failed: no such sandbox provider reaches this work"), "{change}: {error}");
    }
}

/// A turn ended by the hub, its node saying nothing (its thread archived, its
/// project stopped), is kept with the provider it was in too, which its row
/// says no more once it is over, though its thread was moved meanwhile. By
/// what says so alone: the provider the hub placed it in, its thread living in
/// none and the turn let in before where it started was kept; or, its sandbox
/// still starting, where it started.
#[test]
fn a_turn_the_hub_ends_keeps_the_provider_it_was_in() {
    for placed in [true, false] {
        for how in ["ended", "archived", "stopped"] {
            let case = format!("{how}, placed {placed}");
            let Two { mut w, office, path, .. } = two(&format!("gone-{how}-{placed}"));
            let ids = in_any_sandbox(&mut w, &office);
            let thread = w.thread(Some(&office), "Work");
            let turn = turn_wanted(&mut w, &thread);
            if placed {
                w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: Some(ids[0].clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
                let raw = rusqlite::Connection::open(&path).unwrap();
                assert_eq!(raw.execute("UPDATE r_thread SET body = json_remove(body, '$.sandbox_provider', '$.turn_tried') WHERE id = ?1", [thread.as_str()]).unwrap(), 1);
            }
            project_runs_at(&mut w, &office, &sandbox(&ids[1]));
            let runs = row(&w, &thread);
            let said = (runs.sandbox_provider, runs.turn_sandbox_provider, runs.turn_tried);
            let expected = if placed { (None, Some(ids[0].clone()), vec![]) } else { (None, None, vec![sandbox(&ids[0]), sandbox(&ids[1])]) };
            assert_eq!(said, expected, "{case}: the premise: one thing says where it was");
            match how {
                "ended" => drop(parks(&mut w, &thread)),
                "archived" => drop(w.ok(w.member(), command("thread.archive", json!({ "thread": thread })))),
                _ => drop(w.ok(w.member(), command("project.stop", json!({ "project": office, "reason": "a test" })))),
            }
            let over = row(&w, &thread);
            assert_eq!(over.last_turn.as_ref().map(|last| last.how), Some(HowEnded::Interrupted), "{case}: the premise");
            assert_eq!((over.turn_sandbox_provider.as_ref(), over.turn_tried.as_slice()), (None, [].as_slice()), "{case}: gone with the turn");
            let at = if placed { [&ids[1], &ids[0]] } else { [&ids[0], &ids[1]] };
            assert_eq!(tried(&w, &thread), at.map(sandbox), "{case}");
        }
    }
}

// ----------------------------- changed while its sandbox was still starting

/// The thread's turn, which runs already, failed for `why`. The hub never
/// said where it placed it (`hub.turn_started`): its sandbox never started.
fn fails_starting(w: &mut World, thread: &ThreadId, why: &str) {
    let before = row(w, thread);
    assert!(before.state == ThreadState::Running && !before.turn_in_sandbox && before.sandbox_providers().next().is_none(), "the premise: placed nowhere yet: {before:?}");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: before.turn, how: HowEnded::Failed, reason: Some(why.into()) })).unwrap();
}

/// A project moved while its worker's sandbox was still starting at the
/// provider it was set to, kept for that project alone since: the start goes
/// on there, so its words are of that one though they name nothing, and a
/// parent told of the new one alone is not told them. A parent told of both
/// is.
#[test]
fn why_a_turn_failed_is_told_by_where_it_was_starting_though_its_project_is_moved_meanwhile() {
    let Two { mut w, launch, office, .. } = two("moved-starting");
    let ids = in_any_sandbox(&mut w, &office);
    project_runs_at(&mut w, &office, &sandbox(&ids[0]));
    let pairs = helped(&mut w, [&launch, &office], &office);
    for (_, helper) in &pairs {
        turn_wanted(&mut w, helper);
        assert_eq!(row(&w, helper).turn_tried, [sandbox(&ids[0])], "kept as it starts");
    }
    provider_kept(&mut w, &ids[0], for_project(&office));
    project_runs_at(&mut w, &office, &sandbox(&ids[1]));
    for (pair, told) in pairs.iter().zip([false, true]) {
        fails_starting(&mut w, &pair.1, FULL);
        assert_eq!(tried(&w, &pair.1), [sandbox(&ids[0]), sandbox(&ids[1])]);
        assert_eq!(row(&w, &pair.1).turn_tried, [], "no turn runs");
        let said = reported(&mut w, pair);
        assert!(said.contains(&format!("({}) failed: {}", pair.1, if told { FULL } else { UNTOLD })), "told {told}: {said}");
        assert_eq!(said.contains(FULL), told, "{said}");
    }
}

/// A provider kept for one project, or removed, while it was being tried, and
/// the other failing after: the words name both, so they are told to whoever
/// is told of both alone, and of one that is gone to nobody else, whoever was
/// told of it while it was there. The thread keeps them whole.
#[test]
fn why_a_turn_failed_is_not_told_once_a_provider_is_removed_as_it_is_tried() {
    const BOTH: &str = "no sandbox provider could make this thread's sandbox: SECRET Lab: it was removed; Everyone's: it is full";
    for removed in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("removed-starting-{removed}"));
        let ids = in_any_sandbox(&mut w, &office);
        let pairs = helped(&mut w, [&launch, &office], &office);
        for (_, helper) in &pairs {
            turn_wanted(&mut w, helper);
        }
        provider_kept(&mut w, &ids[0], for_project(&office));
        if removed {
            provider_removed(&mut w, &ids[0]);
        }
        for (pair, told) in pairs.iter().zip([false, !removed]) {
            fails_starting(&mut w, &pair.1, BOTH);
            assert_eq!(tried(&w, &pair.1), [sandbox(&ids[0]), sandbox(&ids[1])], "removed {removed}");
            let said = reported(&mut w, pair);
            assert!(said.contains(&format!("({}) failed: {}", pair.1, if told { BOTH } else { UNTOLD })), "removed {removed}, told {told}: {said}");
            assert_eq!(said.contains("SECRET"), told, "{said}");
            assert_eq!(row(&w, &pair.1).last_turn.unwrap().reason.as_deref(), Some(BOTH), "whole on its thread");
        }
    }
}

/// However a turn comes to run, it is kept with where it may be tried as it
/// starts: wanted with room for it, let in from the queue (by where it runs
/// then, not where it was wanted), begun by its own node, or a helper's first.
/// Kept as it is while the turn runs, and gone as it ends; one that completed
/// keeps none of it.
#[test]
fn a_turn_keeps_where_it_may_be_tried_however_it_starts() {
    for start in ["wanted", "let in", "begun", "a helper's"] {
        let Two { mut w, office, .. } = two(&format!("starts-{}", start.replace([' ', '\''], "-")));
        let ids = in_any_sandbox(&mut w, &office);
        let [lab, open] = [0, 1].map(|n| sandbox(&ids[n]));
        project_runs_at(&mut w, &office, &lab);
        let mut thread = w.thread(Some(&office), "Work");
        assert_eq!(row(&w, &thread).turn_tried, [], "{start}: no turn yet");
        match start {
            "wanted" => drop(turn_wanted(&mut w, &thread)),
            "let in" => {
                project_runs_at(&mut w, &office, &open);
                w.ok(w.member(), command("project.pause", json!({ "project": office, "reason": "a test" })));
                w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
                let waits = row(&w, &thread);
                assert_eq!((waits.state, waits.turn_tried), (ThreadState::Queued, vec![]), "it waits");
                project_runs_at(&mut w, &office, &lab);
                w.ok(w.member(), command("project.resume", json!({ "project": office })));
            }
            "begun" => drop(w.hub(Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: None, sandbox_provider: Some(ids[0].clone()), sandbox_workspace: None, in_vm: false })).unwrap()),
            _ => {
                turn_wanted(&mut w, &thread);
                thread = made(&w.hub(Command::HubHelperWanted(HelperWanted { id: None, parent: thread.clone(), title: "Scout".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap());
            }
        }
        let runs = row(&w, &thread);
        assert_eq!((runs.state, runs.turn_tried.as_slice()), (ThreadState::Running, [lab.clone()].as_slice()), "{start}");
        project_runs_at(&mut w, &office, &open);
        assert_eq!(row(&w, &thread).turn_tried, [lab], "{start}: moved as it runs");
        w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: runs.turn, how: HowEnded::Completed, reason: None })).unwrap();
        let over = serde_json::to_value(row(&w, &thread)).unwrap();
        assert!(over.get("turn_tried").is_none() && over["last_turn"]["how"] == "completed" && over["last_turn"].get("tried").is_none(), "{start}: {over}");
    }
}

// ------------------------- kept with a routine's run, and with a taken claim

/// The routine's runs, the oldest first.
fn runs(w: &World, routine: &RoutineId) -> Vec<Run> {
    let mut runs: Vec<Run> = w.store.all::<Run>().unwrap().into_iter().filter(|run| &run.routine == routine).collect();
    runs.sort_by_key(|run| run.created_rev);
    runs
}

/// The hub says where it placed the thread's turn, which runs: in a sandbox of
/// `provider`, handing it the message that waits for it, if one does.
fn placed_in(w: &mut World, thread: &ThreadId, provider: &SandboxProviderId) {
    let runs = row(w, thread);
    let message = runs.may_take().map(str::to_owned);
    let turn = runs.turn.expect("its turn");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: None, harness: None, model: None, after: None, place: None, message, sandbox_provider: Some(provider.clone()), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
}

/// The thread's running turn, over: its message handed to its node first, as
/// the hub does, so that it waits for no later turn. What the end made.
fn over(w: &mut World, thread: &ThreadId, how: HowEnded, why: Option<&str>) -> Vec<Event> {
    let runs = row(w, thread);
    if let Some(took) = runs.may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: runs.turn, how, reason: why.map(str::to_owned) })).unwrap().events
}

fn completes(w: &mut World, thread: &ThreadId) {
    over(w, thread, HowEnded::Completed, None);
}

fn fails_for_good(w: &mut World, thread: &ThreadId) -> Vec<Event> {
    turn_wanted(w, thread);
    over(w, thread, HowEnded::Failed, Some(FULL))
}

/// The thread's row as `set` makes its body, written past the record.
fn written(path: &std::path::Path, thread: &ThreadId, set: &str, value: &str) {
    let raw = rusqlite::Connection::open(path).unwrap();
    assert_eq!(raw.execute(&format!("UPDATE r_thread SET body = json_set(body, '{set}', json(?1)) WHERE id = ?2"), [value, thread.as_str()]).unwrap(), 1);
}

/// A routine's run that failed at a provider keeps where it was tried: its
/// project moved off it, and its thread's own last turn one that went well
/// elsewhere, it is told by the provider it failed at, to a Hive told of that
/// one alone. A later run that goes well changes nothing of it, and keeps
/// nowhere itself.
#[test]
fn a_failed_run_is_told_by_where_it_was_tried_though_a_later_turn_ran_elsewhere() {
    for told in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("run-history-{told}"));
        let ids = in_any_sandbox(&mut w, &office);
        project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        fails_for_good(&mut w, &thread);
        assert_eq!(kept(&w, &id), format!("its turn failed: {FULL}"), "the premise: kept as said, its words naming nothing");
        assert_eq!(runs(&w, &id)[0].tried, [sandbox(&ids[0])]);

        project_runs_at(&mut w, &office, &sandbox(&ids[1]));
        provider_kept(&mut w, &ids[0], for_project(if told { &office } else { &launch }));
        // Another's turn in its thread, run where it is set to run now.
        ran_in(&mut w, &thread, &ids[1]);
        assert_eq!(tried(&w, &thread), [], "the premise: its thread says nothing of the first any more");
        let digest = digest(&mut w, &office);
        assert!(digest.contains(if told { FULL } else { UNTOLD_RUN }), "told {told}: {digest}");
        assert_eq!(digest.contains(FULL), told, "{digest}");

        assert_eq!(run_now(&mut w, &id).last_thread.as_ref(), Some(&thread), "the premise: in the same thread");
        turn_wanted(&mut w, &thread);
        placed_in(&mut w, &thread, &ids[1]);
        completes(&mut w, &thread);
        let [first, second] = runs(&w, &id).try_into().expect("two runs");
        assert_eq!((first.result, first.error, first.tried), (Some(RunResult::Failed), Some(format!("its turn failed: {FULL}")), vec![sandbox(&ids[0])]));
        assert!(second.result != Some(RunResult::Failed) && second.error.is_none() && second.tried.is_empty(), "{second:?}");
        assert!(serde_json::to_value(&second).unwrap().get("tried").is_none(), "a run that kept none reads as one from before");
    }
}

/// A run whose turn failed and then went well after all, its message put
/// back, keeps neither why nor where.
#[test]
fn a_run_that_recovers_keeps_nothing_of_where_it_failed() {
    let Two { mut w, office, .. } = two("run-recovers");
    let ids = in_any_sandbox(&mut w, &office);
    let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
    let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
    fails_for_good(&mut w, &thread);
    let [failed] = runs(&w, &id).try_into().expect("one run");
    assert_eq!((failed.result, failed.tried), (Some(RunResult::Failed), vec![sandbox(&ids[0]), sandbox(&ids[1])]));
    let put_back = SteerFolded { front: true, failed: true, ..SteerFolded::plain(thread.clone(), "Look over the night.".into(), Actor::Routine { routine: id.clone() }, Vec::new(), None) };
    w.hub(Command::HubSteerFolded(put_back)).unwrap();
    turn_wanted(&mut w, &thread);
    completes(&mut w, &thread);
    let [well] = runs(&w, &id).try_into().expect("one run still");
    assert_eq!((well.id, well.result, well.error, well.tried), (failed.id, Some(RunResult::Ok), None, vec![]));
}

/// A claim taken back is kept with where its thread was tried, whatever that
/// thread does next: handed on by the member, or taken back by the hub after its
/// turn failed. One taken over as its lease lapsed, said in the hub's own
/// fixed words, keeps nowhere.
#[test]
fn a_taken_claim_keeps_where_its_thread_was_tried() {
    for handed_on in [false, true] {
        let Two { mut w, office, .. } = two(&format!("fenced-{handed_on}"));
        let ids = in_any_sandbox(&mut w, &office);
        project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        let (worker, item) = worker(&mut w, &office);
        if handed_on {
            let hive = w.project_role(&office, ProjectRole::Hive);
            w.ok(w.member(), command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": hive }, "note": "its disk is full" })));
        } else {
            fails(&mut w, &worker, FULL);
            w.pass(31 * MINUTE);
            w.tick();
        }
        let fenced = w.item(&item).fenced.expect("fenced");
        assert_eq!((&fenced.thread, fenced.tried.as_slice()), (&worker, [sandbox(&ids[0])].as_slice()), "handed on {handed_on}: {fenced:?}");

        project_runs_at(&mut w, &office, &sandbox(&ids[1]));
        ran_in(&mut w, &worker, &ids[1]);
        assert_eq!(tried(&w, &worker), [], "the premise");
        assert_eq!(w.item(&item).fenced.expect("fenced still").tried, [sandbox(&ids[0])], "handed on {handed_on}");
    }
}

// --------------------------------------- where the hub says it placed a turn

/// The first turn of a thread moved off the provider it lived in. Until the
/// hub says where it placed that turn it may have been tried at either, so
/// who is not told of the first is not told why it failed. Once placed, it is
/// tried where it runs and nowhere else: its project's Hive, and its
/// routine's run, say why. Moved again as it runs, by both of those.
#[test]
fn the_first_turn_after_a_move_is_told_by_where_it_was_placed() {
    const CASES: [(&str, &[usize], bool); 3] = [("before it is placed", &[1, 0], false), ("once placed", &[1], true), ("moved after it is placed", &[1, 2], false)];
    for (case, at, told) in CASES {
        let Two { mut w, launch, office, .. } = two(&format!("first-after-{}", case.replace(' ', "-")));
        let mut ids = in_any_sandbox(&mut w, &office);
        w.ok(w.member(), command("sandbox_provider.add", json!({ "kind": "custom", "plugin": "/opt/third", "name": "SECRET Third", "fields": {}, "capabilities": { "endpoint": true, "resume": true, "isolated": true } })));
        ids.push(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers[2].id.clone());
        project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        let (worker, _) = worker(&mut w, &office);
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        let turning = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        for thread in [&worker, &turning] {
            turn_wanted(&mut w, thread);
            placed_in(&mut w, thread, &ids[0]);
            completes(&mut w, thread);
        }
        project_runs_at(&mut w, &office, &sandbox(&ids[1]));
        let moves = case == "moved after it is placed";
        provider_kept(&mut w, &ids[0], for_project(&launch));
        assert_eq!(run_now(&mut w, &id).last_thread.as_ref(), Some(&turning), "the premise: in the same thread");
        let expected: Vec<ExecTarget> = at.iter().map(|n| sandbox(&ids[*n])).collect();
        for thread in [&worker, &turning] {
            turn_wanted(&mut w, thread);
            assert_eq!(row(&w, thread).turn_tried, [sandbox(&ids[1]), sandbox(&ids[0])], "{case}: it lived in the first as this one was wanted");
            if case != "before it is placed" {
                placed_in(&mut w, thread, &ids[1]);
                assert_eq!(row(&w, thread).turn_tried, [sandbox(&ids[1])], "{case}: placed");
            }
        }
        if moves {
            project_runs_at(&mut w, &office, &sandbox(&ids[2]));
        }
        // Moved, its work is told of where it is set to run now and not of the
        // one it runs in; else one it never went near is kept from it.
        provider_kept(&mut w, &ids[if moves { 1 } else { 2 }], for_project(&launch));
        let mut events = Vec::new();
        for thread in [&worker, &turning] {
            events.push(over(&mut w, thread, HowEnded::Failed, Some(FULL)));
            let mut is = tried(&w, thread);
            assert!(expected.iter().all(|target| is.contains(target)), "{case}: {is:?}");
            is.retain(|target| !expected.contains(target));
            assert_eq!(is, [], "{case}: nowhere else");
        }
        let hive = hive_told(&events[0], "A worker failed holding its claim");
        assert!(hive.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "{case}: {hive}");
        let error = runs(&w, &id).pop().and_then(|run| run.error).expect("its second run failed");
        assert_eq!(error == format!("its turn failed: {FULL}"), told, "{case}: {error}");
        assert_eq!(error.contains(FULL), told, "{case}: {error}");
    }
}

/// A turn in the Isolated VM of another machine than its row names is tried in
/// that VM too: a parent not told of that machine is not told why it failed,
/// though the words name nothing. Where it is not known which machine's it is,
/// no parent is.
#[test]
fn a_turn_in_another_machines_vm_is_told_by_that_machine_too() {
    for known in [true, false] {
        let Two { mut w, launch, office, mac, path } = two(&format!("vm-host-{known}"));
        vm_ready(&mut w, &mac);
        let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        project_runs_at(&mut w, &office, &ExecTarget::Node { node: shared.clone() });
        let host = if known { PlacedVmHost::On(mac.clone()) } else { PlacedVmHost::Unknown };
        let pairs = helped(&mut w, [&launch, &office], &office);
        for (_, helper) in &pairs {
            turn_wanted(&mut w, helper);
            written(&path, helper, "$.node", &json!(shared).to_string());
            written(&path, helper, "$.turn_vm_host", &serde_json::to_string(&host).unwrap());
            w.hub(Command::HubTurnEnd(TurnEnd { thread: helper.clone(), turn: row(&w, helper).turn, how: HowEnded::Failed, reason: Some(FULL.into()) })).unwrap();
            let vm = if known { ExecTarget::Vm { node: mac.clone() } } else { ExecTarget::vm_not_known() };
            assert_eq!(tried(&w, helper), [ExecTarget::Node { node: shared.clone() }, vm], "known {known}");
        }
        for (pair, told) in pairs.iter().zip([false, known]) {
            let said = reported(&mut w, pair);
            assert!(said.contains(&format!("({}) failed: {}", pair.1, if told { FULL } else { UNTOLD })), "known {known}, told {told}: {said}");
            assert_eq!(said.contains(FULL), told, "{said}");
        }
    }
}

/// A turn its own harness begins over a sandbox's link, its thread having
/// lived on a machine. Where the thread may run in that provider's sandbox now
/// it has left the machine, which has room again; where it may not, its row
/// names the machine still and says that the turn is on none. Either way the
/// turn is tried at that provider; at the machine too only where its row still
/// names it.
#[test]
fn a_turn_begun_over_a_sandboxs_link_is_tried_at_its_provider_whatever_its_row_names() {
    for allowed in [true, false] {
        let Two { mut w, launch, office, .. } = two(&format!("link-{allowed}"));
        let ids = in_any_sandbox(&mut w, &office);
        let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&shared)).expect("its place").id;
        let on_box = ExecTarget::Node { node: shared.clone() };
        project_runs_at(&mut w, &office, &on_box);
        let pairs = helped(&mut w, [&launch, &launch, &office], &office);
        for (_, thread) in &pairs {
            let turn = turn_wanted(&mut w, thread);
            w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(shared.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
            completes(&mut w, thread);
        }
        if allowed {
            project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        }
        for (_, thread) in &pairs {
            assert_eq!(row(&w, thread).node.as_ref(), Some(&shared), "the premise: it lives there");
            w.hub(Command::HubTurnBegun(TurnBegun { thread: thread.clone(), person_waiting: false, node: None, sandbox_provider: Some(ids[0].clone()), sandbox_workspace: None, in_vm: false })).unwrap();
            let runs = row(&w, thread);
            assert_eq!((runs.state, &runs.turn_off_machines), (ThreadState::Running, &runs.turn), "allowed {allowed}: on no machine");
            if allowed {
                assert_eq!((&runs.node, &runs.place, runs.sandbox_provider.as_ref(), runs.turn_in_sandbox), (&None, &None, Some(&ids[0]), true));
                assert_eq!(runs.turn_tried, [sandbox(&ids[0])]);
            } else {
                assert_eq!((runs.node.as_ref(), &runs.sandbox_provider, runs.turn_in_sandbox), (Some(&shared), &None, false));
                assert_eq!(runs.turn_tried, [on_box.clone(), sandbox(&ids[0])]);
            }
        }
        let told_as = |pair: &(ThreadId, ThreadId), w: &mut World, told: bool, case: &str| {
            over(w, &pair.1, HowEnded::Failed, Some(FULL));
            let said = reported(w, pair);
            assert!(said.contains(&format!("({}) failed: {}", pair.1, if told { FULL } else { UNTOLD })), "allowed {allowed}, {case}: {said}");
            assert_eq!(said.contains(FULL), told, "allowed {allowed}, {case}: {said}");
        };
        provider_kept(&mut w, &ids[0], for_project(&office));
        told_as(&pairs[0], &mut w, false, "told of the machine, not of the provider");
        provider_kept(&mut w, &ids[0], json!({ "projects": { "kind": "only", "projects": [launch, office] }, "threads": { "kind": "none" } }));
        w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": for_project(&office), "force": true })));
        told_as(&pairs[1], &mut w, allowed, "told of the provider, not of the machine");
        told_as(&pairs[2], &mut w, true, "told of both");
    }
}

/// A turn the hub placed at one provider and, its project moved, at another
/// after may have failed at either: who is told of the second alone is not told
/// why, nor is it kept on its routine's run. Who is told of both is.
#[test]
fn a_turn_placed_again_elsewhere_is_told_by_each_place_it_was_placed() {
    for told in [false, true] {
        let Two { mut w, launch, office, .. } = two(&format!("placed-again-{told}"));
        let ids = in_any_sandbox(&mut w, &office);
        project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        let (worker, _) = worker(&mut w, &office);
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        let turning = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        for thread in [&worker, &turning] {
            turn_wanted(&mut w, thread);
            placed_in(&mut w, thread, &ids[0]);
            assert_eq!(row(&w, thread).turn_tried, [sandbox(&ids[0])], "as it is first placed");
        }
        project_runs_at(&mut w, &office, &sandbox(&ids[1]));
        provider_kept(&mut w, &ids[0], for_project(if told { &office } else { &launch }));
        let mut events = Vec::new();
        for thread in [&worker, &turning] {
            let turn = row(&w, thread).turn;
            placed_in(&mut w, thread, &ids[1]);
            let runs = row(&w, thread);
            assert_eq!((&runs.turn, runs.sandbox_provider.as_ref()), (&turn, Some(&ids[1])), "the premise: the same turn, its row naming the second alone");
            assert_eq!(runs.turn_tried, [sandbox(&ids[0]), sandbox(&ids[1])], "as it is placed again");
            events.push(over(&mut w, thread, HowEnded::Failed, Some(FULL)));
            assert_eq!(tried(&w, thread), [sandbox(&ids[0]), sandbox(&ids[1])], "told {told}");
        }
        let hive = hive_told(&events[0], "A worker failed holding its claim");
        assert!(hive.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "told {told}: {hive}");
        let [run] = runs(&w, &id).try_into().expect("one run");
        assert_eq!(run.tried, [sandbox(&ids[1]), sandbox(&ids[0])], "told {told}: where its thread runs now, then where its turn was tried");
        let error = run.error.expect("it failed");
        assert_eq!(error == format!("its turn failed: {FULL}"), told, "{error}");
        assert_eq!(error.contains(FULL), told, "{error}");
    }
}

/// A turn its harness began over the link of a sandbox its thread may not run
/// in, and the hub then places on the machine its row names, was in that sandbox
/// all the same: a parent told of the machine alone is not told why it failed.
#[test]
fn a_turn_placed_after_it_began_over_a_sandboxs_link_is_tried_there_still() {
    let Two { mut w, launch, office, .. } = two("link-then-placed");
    let ids = in_any_sandbox(&mut w, &office);
    let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
    let on_box = ExecTarget::Node { node: shared.clone() };
    project_runs_at(&mut w, &office, &on_box);
    provider_kept(&mut w, &ids[0], for_project(&office));
    let pairs = helped(&mut w, [&launch, &office], &office);
    for (pair, told) in pairs.iter().zip([false, true]) {
        let helper = &pair.1;
        let on_the_box = |w: &mut World, turn: TurnId| {
            w.hub(Command::HubTurnStarted(TurnStart { thread: helper.clone(), turn, node: Some(shared.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
        };
        let first = turn_wanted(&mut w, helper);
        on_the_box(&mut w, first);
        completes(&mut w, helper);
        w.hub(Command::HubTurnBegun(TurnBegun { thread: helper.clone(), person_waiting: false, node: None, sandbox_provider: Some(ids[0].clone()), sandbox_workspace: None, in_vm: false })).unwrap();
        let begun = row(&w, helper);
        assert_eq!((begun.node.as_ref(), &begun.sandbox_provider), (Some(&shared), &None), "the premise: its row does not say that sandbox");
        assert_eq!(begun.turn_tried, [on_box.clone(), sandbox(&ids[0])], "as it begins");
        on_the_box(&mut w, begun.turn.clone().expect("its turn"));
        let placed = row(&w, helper);
        assert_eq!((&placed.turn, &placed.turn_off_machines), (&begun.turn, &None), "the premise: the same turn, on the machine now");
        assert_eq!(placed.turn_tried, [on_box.clone(), sandbox(&ids[0])], "as it is placed");
        over(&mut w, helper, HowEnded::Failed, Some(FULL));
        assert_eq!(tried(&w, helper), [on_box.clone(), sandbox(&ids[0])]);
        let said = reported(&mut w, pair);
        assert!(said.contains(&format!("({helper}) failed: {}", if told { FULL } else { UNTOLD })), "told {told}: {said}");
        assert_eq!(said.contains(FULL), told, "{said}");
    }
}

/// A helper given its task by a parent in a machine's Isolated VM, which the hub
/// says only after that it placed on another machine: its row leaves it to its
/// parent to say that VM, and says it no more itself. It is tried in there all
/// the same, so its project's Hive is told why it failed only where it is told of
/// that machine too, not of the one its row names alone.
#[test]
fn a_helper_left_to_its_parents_vm_is_told_by_that_machine_too() {
    for told in [true, false] {
        let Two { mut w, launch, office, mac, .. } = two(&format!("line-vm-{told}"));
        vm_ready(&mut w, &mac);
        let shared: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Shared Box".into(), public_key: format!("sha256:{}", "02".repeat(32)) })));
        let [on_box, in_vm] = [ExecTarget::Node { node: shared.clone() }, ExecTarget::Vm { node: mac.clone() }];
        project_runs_at(&mut w, &office, &on_box);
        let parent = w.thread(Some(&office), "Parent");
        let mut create = new_thread(Some(&office), "Helper");
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        // Started by its parent, so in that one's role: one the member starts is
        // in Hive's, which its parent may give no task.
        let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)));
        let outcome = w.outcome(&office, "The work");
        let mut file = item_under(&outcome, "Draft it");
        file.auto_dispatch = Some(false);
        let (item, _) = w.file(w.member(), file);
        w.ok(w.member(), Command::ItemClaim(ItemClaim { item, thread: Some(helper.clone()), lease: 50 * HOUR }));

        let placed = |w: &mut World, thread: &ThreadId, node: &NodeId, in_vm: bool| {
            let turn = row(w, thread).turn.expect("its turn");
            w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm, node_begun: false })).unwrap();
        };
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(in_vm.clone()), continue_with: None }));
        turn_wanted(&mut w, &parent);
        placed(&mut w, &parent, &mac, true);
        w.hub(Command::HubHelperWanted(HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap();
        let asked = row(&w, &helper);
        assert!(asked.state == ThreadState::Running && asked.turn.is_some() && asked.turn_placed_in_vm == asked.turn && !asked.turn_vm_marked, "the premise: marked by its task alone: {asked:?}");
        assert_eq!(asked.turn_vm_host, Some(PlacedVmHost::On(mac.clone())), "the premise: in its parent's VM");

        placed(&mut w, &helper, &shared, false);
        let runs = row(&w, &helper);
        assert_eq!((&runs.turn, runs.node.as_ref(), &runs.turn_vm_host, &runs.turn_placed_in_vm), (&asked.turn, Some(&shared), &None, &None), "the premise: its row says that VM no more");
        assert_eq!(runs.turn_tried, [on_box.clone(), in_vm.clone()], "told {told}: as it is placed");
        if !told {
            // For its parent alone, which runs there yet, not its project's Hive.
            let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&mac)).expect("its place").id;
            let reach = json!({ "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "only", "threads": [parent] } });
            w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": reach, "force": true })));
        }
        assert!(row(&w, &parent).turn_in_vm, "the premise: its parent is in there yet");
        let failed = w.hub(Command::HubTurnEnd(TurnEnd { thread: helper.clone(), turn: runs.turn, how: HowEnded::Failed, reason: Some(FULL.into()) })).unwrap();
        assert_eq!(tried(&w, &helper), [on_box, in_vm], "told {told}");
        let hive = hive_told(&failed.events, "A worker failed holding its claim");
        assert!(hive.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "told {told}: {hive}");
    }
}

/// A helper its parent's harness runs, moved to another machine as it runs: the
/// hub said nothing of where it ran before, so its first word of that turn, of the
/// machine it goes on at, lets go of nothing. Its project's Hive is told why it
/// failed only where it is told of the first machine too. So on a plain machine,
/// with a member's message waiting for it or not, or waited on by name (its row
/// then names no turn of its parent's), and beside a parent in an Isolated VM
/// before the hub has said anything of it.
#[test]
fn a_helper_its_parent_runs_keeps_where_it_was_when_moved_as_it_runs() {
    for (case, in_vm, message, named) in [("plain", false, false, false), ("plain-message", false, true, false), ("plain-named", false, false, true), ("vm", true, false, false)] {
        for told in [true, false] {
            let case = format!("{case}-{told}");
            let Two { mut w, launch, office, mac, .. } = two(&format!("helper-moved-{case}"));
            let [shared, host]: [NodeId; 2] = [("Shared Box", "02"), ("VM Box", "03")].map(|(name, key)| made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) }))));
            vm_ready(&mut w, &host);
            let [first, second] = [&mac, &shared].map(|node| ExecTarget::Node { node: node.clone() });
            project_runs_at(&mut w, &office, &first);
            let parent = w.thread(Some(&office), "Parent");
            let mut create = new_thread(Some(&office), "Helper");
            create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
            let helper: ThreadId = made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)));
            let outcome = w.outcome(&office, "The work");
            let mut file = item_under(&outcome, "Draft it");
            file.auto_dispatch = Some(false);
            let (item, _) = w.file(w.member(), file);
            w.ok(w.member(), Command::ItemClaim(ItemClaim { item, thread: Some(helper.clone()), lease: 50 * HOUR }));

            let placed = |w: &mut World, thread: &ThreadId, node: &NodeId, in_vm: bool| {
                let turn = row(w, thread).turn.expect("its turn");
                w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn, node: Some(node.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm, node_begun: false })).unwrap();
            };
            if in_vm {
                w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: parent.clone(), target: Some(ExecTarget::Vm { node: host.clone() }), continue_with: None }));
            }
            turn_wanted(&mut w, &parent);
            placed(&mut w, &parent, if in_vm { &host } else { &mac }, in_vm);
            if message {
                w.ok(w.member(), Command::ThreadSend(ThreadText { thread: helper.clone(), text: "And this".into(), mentions: Vec::new(), execution_target: None, draft: None }));
            }
            w.hub(Command::HubHelperWanted(HelperWanted { id: Some(helper.clone()), parent: parent.clone(), title: "Helps".into(), role: None, role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None })).unwrap();
            if named {
                w.ok(World::agent(&parent), command("thread.wait_helpers", json!({ "helpers": [helper] })));
            }
            let asked = row(&w, &helper);
            assert!(asked.state == ThreadState::Running && asked.turn_unsaid, "{case}: the premise: the hub said nothing of it: {asked:?}");
            assert_eq!((asked.turn_by.is_some(), asked.helper_of_turn.is_some(), asked.turn_placed_in_vm.is_some()), (message, !named, in_vm), "{case}: the premise: {asked:?}");
            assert!(asked.turn_tried.contains(&first) && !asked.turn_tried.contains(&second), "{case}: the premise: {:?}", asked.turn_tried);

            w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: helper.clone(), target: Some(second.clone()), continue_with: None }));
            placed(&mut w, &helper, &shared, false);
            let runs = row(&w, &helper);
            assert_eq!((&runs.turn, runs.node.as_ref(), runs.turn_unsaid), (&asked.turn, Some(&shared), false), "{case}: the premise: the same turn goes on there");
            assert!(asked.turn_tried.iter().chain([&second]).all(|at| runs.turn_tried.contains(at)), "{case}: {:?}", runs.turn_tried);
            if !told {
                let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&mac)).expect("its place").id;
                let reach = json!({ "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "only", "threads": [parent] } });
                w.ok(w.member(), command("reach.set", json!({ "target": { "kind": "place", "place": place }, "reach": reach, "force": true })));
            }
            let failed = over(&mut w, &helper, HowEnded::Failed, Some(FULL));
            let is = tried(&w, &helper);
            assert!(is.contains(&first) && is.contains(&second), "{case}: {is:?}");
            let hive = hive_told(&failed, "A worker failed holding its claim");
            assert!(hive.ends_with(&format!(": {}", if told { FULL } else { UNTOLD })), "{case}: {hive}");
        }
    }
}

/// A turn let in for a message, which the hub sends, of a thread moved since its
/// last one: where it is placed is all it is tried at. A helper's too, where no
/// turn of its parent's asked for it.
#[test]
fn a_turn_let_in_for_a_message_is_tried_only_where_it_is_placed() {
    for helps in [false, true] {
        let Two { mut w, office, .. } = two(&format!("sent-after-move-{helps}"));
        let ids = in_any_sandbox(&mut w, &office);
        project_runs_at(&mut w, &office, &sandbox(&ids[0]));
        let thread = if helps {
            let parent = w.thread(Some(&office), "Parent");
            let mut create = new_thread(Some(&office), "Helper");
            create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
            made(&w.ok(World::agent(&parent), Command::ThreadCreate(create)))
        } else {
            worker(&mut w, &office).0
        };
        turn_wanted(&mut w, &thread);
        placed_in(&mut w, &thread, &ids[0]);
        completes(&mut w, &thread);
        project_runs_at(&mut w, &office, &sandbox(&ids[1]));
        w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Go on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        turn_wanted(&mut w, &thread);
        let wanted = row(&w, &thread);
        assert!(wanted.turn_unsaid && matches!(wanted.turn_by, Some(Actor::Member { .. })) && wanted.helper_of_turn.is_none(), "helps {helps}: the premise: {wanted:?}");
        assert_eq!(wanted.turn_tried, [sandbox(&ids[1]), sandbox(&ids[0])], "helps {helps}: the premise: it lived in the first as this one was wanted");
        placed_in(&mut w, &thread, &ids[1]);
        assert_eq!(row(&w, &thread).turn_tried, [sandbox(&ids[1])], "helps {helps}: placed");
    }
}

/// A claim taken from a thread as its turn runs is kept with where that turn may
/// have been tried, though its project was moved since it started and nothing
/// else of its row says where: beside where it is set to run now.
#[test]
fn a_claim_taken_while_its_turn_runs_keeps_where_that_turn_is_tried() {
    let Two { mut w, office, .. } = two("fenced-running");
    let ids = in_any_sandbox(&mut w, &office);
    project_runs_at(&mut w, &office, &sandbox(&ids[0]));
    let (worker, item) = worker(&mut w, &office);
    turn_wanted(&mut w, &worker);
    project_runs_at(&mut w, &office, &sandbox(&ids[1]));
    let runs = row(&w, &worker);
    assert!(runs.state == ThreadState::Running && runs.sandbox_providers().next().is_none() && runs.last_turn.is_none(), "the premise: {runs:?}");
    assert_eq!(runs.turn_tried, [sandbox(&ids[0])], "the premise: this alone says the first");
    let hive = w.project_role(&office, ProjectRole::Hive);
    w.ok(w.member(), command("item.hold", json!({ "item": item, "holder": { "kind": "agent", "role": hive }, "note": FULL })));
    let fenced = w.item(&item).fenced.expect("fenced");
    assert_eq!((&fenced.thread, fenced.tried.as_slice()), (&worker, [sandbox(&ids[1]), sandbox(&ids[0])].as_slice()), "{fenced:?}");
}

/// A machine whose row is not there at all: what a routine's run keeps of its
/// turn says that no machine reaches the work, never the words, which may name
/// it. One that is there, and told to the work, keeps them.
#[test]
fn a_turn_on_a_machine_the_record_does_not_have_keeps_no_reason_on_its_run() {
    let Two { mut w, office, mac, path, .. } = two("missing-node");
    let absent = NodeId::parse("nod_01JD0000000000000000000098").unwrap();
    assert!(w.store.find::<Node>(absent.as_str()).unwrap().is_none(), "the premise");
    for (node, expected) in [(&mac, FULL), (&absent, "no machine this work reaches is set there")] {
        let id = routine(&mut w, &office, RoutineWhen::Manual, turning());
        let thread = run_now(&mut w, &id).last_thread.expect("the thread it turns in");
        let turn = turn_wanted(&mut w, &thread);
        written(&path, &thread, "$.target", &json!(format!("node:{node}")).to_string());
        w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some(FULL.into()) })).unwrap();
        assert_eq!(kept(&w, &id), format!("its turn failed: {expected}"));
        assert_eq!(runs(&w, &id)[0].tried, [ExecTarget::Node { node: node.clone() }], "where it was tried, for the member");
    }
}
