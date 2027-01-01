//! Hive Check-In v2, Slice 3: lanes and `touches` with hot-lane WIP limits
//! (in the hub's own dispatch, in `item.batch` and in the digest), the
//! batch manager verb, the project's check-in policy, idle claims nudged
//! then taken back, and event-triggered micro check-ins.
//!
//! Run with `cargo nextest run -p pill-record --test check_in check_in_automation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CHECK_IN, DIGEST_HEAD, MICRO_CHECK_IN_LINE, MICRO_DIGEST_HEAD, MICRO_DIGEST_MOST_BYTES, NUDGE_HEAD, TOLD};
use serde_json::json;

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId, lanes: &[&str], touches: &[&str]) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.lanes = lanes.iter().map(|l| l.to_string()).collect();
    file.touches = touches.iter().map(|t| t.to_string()).collect();
    file
}

fn policy(w: &mut World, by: Actor, args: serde_json::Value) -> Result<Applied, Rejected> {
    w.send(by, command("project.set_check_in_policy", args))
}

fn batch(w: &mut World, by: Actor, args: serde_json::Value) -> (Vec<BatchResult>, u32, u32) {
    match w.ok(by, command("item.batch", args)).output {
        Output::Batched { results, succeeded, failed, attempted, .. } => {
            assert_eq!(attempted, succeeded + failed);
            (results, succeeded, failed)
        }
        other => panic!("a batch answered {other:?}"),
    }
}

fn code_of(results: &[BatchResult], item: &ItemId) -> Option<String> {
    let found = results.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} not in {results:?}"));
    if found.ok {
        assert!(found.code.is_none() && found.error.is_none(), "{found:?}");
    }
    found.code.clone()
}

/// A launch project: its Hive discussion, an outcome and its workhorse.
fn launch(w: &mut World) -> (ProjectId, ThreadId, OutcomeId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, hive, outcome, workhorse)
}

fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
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

/// The project's hidden check-ins, oldest first.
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

/// What the hub told a thread, all of it, waiting in its queue.
fn told(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The micro digest a check-in was told, whole.
fn micro_digest(w: &World, thread: &ThreadId) -> String {
    let text = told(w, thread);
    let at = text.find(MICRO_DIGEST_HEAD).unwrap_or_else(|| panic!("no micro digest in {text}"));
    let digest = &text[at..];
    let end = digest.find("\n- ").unwrap_or(digest.len());
    digest[..end].to_owned()
}

/// A worker thread of the workhorse that claims `item` for a day and two.
fn worker_claims(w: &mut World, project: &ProjectId, role: &RoleId, item: &ItemId) -> ThreadId {
    let worker = w.thread_in(project, role, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    worker
}

/// The most workers `role` runs at once, set by the member.
fn set_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: role.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(at_once),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
}

fn dispatched(applied: &Applied) -> Vec<String> {
    events_of(&applied.events, EventKind::ItemDispatched).iter().map(|e| e.row.id.clone()).collect()
}

// ------------------------------------------------------------- lanes, WIP

/// Two items of a WIP-1 lane never start together: the hub starts the
/// first and holds the second back until the first's claim ends, whatever
/// role room there is; an item of another lane starts beside it.
#[test]
fn a_wip_one_lane_starts_one_item_at_a_time() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "Hot/Runner": 1 } })).unwrap();
    assert_eq!(project_row(&w, &project).check_in_policy.lane_limits.get("hot/runner"), Some(&1), "lanes are kept lower case");
    let (first, _) = w.file(w.member(), held_for(&outcome, "Runner fix", &workhorse, &["hot/runner"], &[]));
    let (second, _) = w.file(w.member(), held_for(&outcome, "Runner refactor", &workhorse, &["HOT/runner"], &[]));
    let (other, _) = w.file(w.member(), held_for(&outcome, "Docs", &workhorse, &["docs"], &[]));
    assert_eq!(w.item(&second).lanes, vec!["hot/runner".to_owned()]);
    assert!(w.item(&first).claim.is_some(), "the first starts");
    assert!(w.item(&second).claim.is_none(), "the second waits on the full lane");
    assert!(w.item(&other).claim.is_some(), "another lane starts beside it");

    // The digest names the lane full; the held item is the hub's, not Hive's.
    let (_, state) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(state.starts_with(DIGEST_HEAD), "{state}");
    assert!(state.contains("  Lanes: hot/runner 1/1 FULL"), "{state}");

    // The first's worker closes it: the second starts at once.
    let worker = w.item(&first).claim.unwrap().thread;
    let closed = w.ok(World::agent(&worker), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: first.clone(), proof: ProofOf::Manual { note: "fixed".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
    assert_eq!(dispatched(&closed), vec![second.to_string()], "the lane's next starts as its room frees");
}

/// `touches` meet as paths do, against claimed items' paths and touches,
/// and hold the hub back; they read nothing (`paths` stays empty).
#[test]
fn touches_meet_paths_and_hold_the_hub_back() {
    let mut w = World::new();
    let (_, _, outcome, workhorse) = launch(&mut w);
    let (running, _) = w.file(w.member(), held_for(&outcome, "Runner", &workhorse, &[], &["crates/hub/src/runner/tools/exec.rs"]));
    assert!(w.item(&running).claim.is_some());
    assert!(w.item(&running).paths.is_empty(), "touches read nothing");
    let (meets, _) = w.file(w.member(), held_for(&outcome, "Runner tools", &workhorse, &[], &["crates/hub/src/runner/tools"]));
    let (apart, _) = w.file(w.member(), held_for(&outcome, "Record check-in", &workhorse, &[], &["crates/record/src/check_in.rs"]));
    assert!(w.item(&meets).claim.is_none(), "a touch that holds a claimed one's waits");
    assert!(w.item(&apart).claim.is_some(), "one apart starts");
}

/// No per-pass cap: one pass of the hub's starts every ready item with
/// room (well past the retired default of 8), bounded only by the role's
/// `at_once`, lane limits and overlaps; what is past them waits for room.
#[test]
fn one_pass_starts_every_ready_item_with_room() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "hot": 1 } })).unwrap();
    set_at_once(&mut w, &workhorse, 13);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "Venue moved".into(), keep: Keep::default() }));
    // Filed (so ranked) first: the lane's and the overlap's pairs meet
    // their bounds in the first pass, before the role's room runs out.
    let hot: Vec<ItemId> = (0..2).map(|n| w.file(w.member(), held_for(&outcome, &format!("Hot {n}"), &workhorse, &["hot"], &[])).0).collect();
    let (shared, _) = w.file(w.member(), held_for(&outcome, "Runner", &workhorse, &[], &["crates/hub/src/runner.rs"]));
    let (overlapping, _) = w.file(w.member(), held_for(&outcome, "Runner again", &workhorse, &[], &["crates/hub/src/runner.rs"]));
    let cool: Vec<ItemId> = (0..13).map(|n| w.file(w.member(), held_for(&outcome, &format!("Task {n}"), &workhorse, &[], &[])).0).collect();
    let all: Vec<&ItemId> = cool.iter().chain(&hot).chain([&shared, &overlapping]).collect();
    assert_eq!(all.len(), 17);
    assert!(all.iter().all(|i| w.item(i).claim.is_none()), "nothing starts while paused");
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    let started = dispatched(&resumed);
    assert_eq!(started.len(), 13, "the role's room, all in one pass: {started:?}");
    assert_eq!(hot.iter().filter(|i| w.item(i).claim.is_some()).count(), 1, "a WIP-1 lane starts one");
    assert!(w.item(&hot[0]).claim.is_some() && w.item(&hot[1]).claim.is_none());
    assert_eq!([&shared, &overlapping].iter().filter(|i| w.item(i).claim.is_some()).count(), 1, "two items that touch the same path never start together");
    assert!(w.item(&shared).claim.is_some() && w.item(&overlapping).claim.is_none());
    assert_eq!(cool.iter().filter(|i| w.item(i).claim.is_some()).count(), 11, "the role's room takes the rest");
    let waiting = all.iter().filter(|i| w.item(i).claim.is_none()).count();
    assert_eq!(waiting, 17 - 13, "the rest wait for room, not for a later pass");
    // More room: the next pass starts what has room now, the lane and the
    // overlap still bounding it.
    set_at_once(&mut w, &workhorse, 32);
    w.pass(11 * MINUTE);
    w.tick();
    assert_eq!(all.iter().filter(|i| w.item(i).claim.is_some()).count(), 15, "every item but the lane's second and the overlap's second");
    assert_eq!(hot.iter().filter(|i| w.item(i).claim.is_some()).count(), 1, "the WIP-1 lane still starts one");
    assert_eq!([&shared, &overlapping].iter().filter(|i| w.item(i).claim.is_some()).count(), 1, "the overlap still starts one");
    assert!(w.item(&hot[1]).claim.is_none() && w.item(&overlapping).claim.is_none());
    assert!(cool.iter().all(|i| w.item(i).claim.is_some()), "every cool item has room now");
}

#[test]
fn a_policy_is_the_member_s_or_its_own_hive_s_and_bounded() {
    let mut w = World::new();
    let (project, hive, _, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Worker");
    let other = w.project("Autumn launch");
    let their_hive = w.hive(&other);
    let sealed = w.project("Client A");
    seal(&mut w, &sealed);
    assert!(matches!(policy(&mut w, World::agent(&worker), json!({ "nudge_idle_mins": 60 })), Err(Rejected::NotAllowed { .. })));
    assert!(matches!(policy(&mut w, World::agent(&their_hive), json!({ "project": project, "lane_limits": { "hot": 1 } })), Err(Rejected::NotAllowed { .. })));
    assert!(matches!(policy(&mut w, World::agent(&hive), json!({ "project": sealed, "nudge_idle_mins": 60 })), Err(Rejected::NotFound { .. })));
    for bad in [json!({ "nudge_idle_mins": 525_601 }), json!({ "lane_limits": { "a b": 1 } }), json!({ "lane_limits": { "a": 0 } }), json!({})] {
        assert!(matches!(policy(&mut w, World::agent(&hive), bad.clone()), Err(Rejected::Invalid { .. })), "{bad}");
    }
    let member = w.member();
    let set = policy(&mut w, member, json!({ "project": project, "nudge_idle_mins": 0, "micro_check_ins": false })).unwrap();
    assert_eq!(events_of(&set.events, EventKind::ProjectCheckInPolicySet)[0].detail["changed"], json!(["nudge_idle_mins", "micro_check_ins"]));
    let kept = project_row(&w, &project).check_in_policy;
    assert_eq!((kept.nudge_idle_mins, kept.micro_check_ins), (Some(0), false));
    assert!(kept.lane_limits.is_empty(), "nothing refused was kept");
}

/// `reactive_stale_work` (HM-9b follow-up): on by default and written as
/// nothing; set alone by the member or the project's own Hive, changing
/// only itself; set back on, the policy is its default again; refused to a
/// worker, another project's Hive and across a sealed wall.
#[test]
fn reactive_stale_work_is_on_by_default_and_set_like_the_rest_of_the_policy() {
    let fresh = CheckInPolicy::default();
    assert!(fresh.reactive_stale_work && fresh.is_default());
    assert_eq!(serde_json::to_value(&fresh).unwrap(), json!({}), "a default policy writes nothing");
    let read: CheckInPolicy = serde_json::from_value(json!({})).unwrap();
    assert!(read.reactive_stale_work, "a row from before reacts");
    let off: CheckInPolicy = serde_json::from_value(json!({ "reactive_stale_work": false })).unwrap();
    assert!(!off.reactive_stale_work && !off.is_default());
    assert_eq!(serde_json::to_value(&off).unwrap(), json!({ "reactive_stale_work": false }));

    let mut w = World::new();
    let (project, hive, _, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Worker");
    let other = w.project("Autumn launch");
    let their_hive = w.hive(&other);
    let sealed = w.project("Client A");
    seal(&mut w, &sealed);
    assert!(matches!(policy(&mut w, World::agent(&worker), json!({ "reactive_stale_work": false })), Err(Rejected::NotAllowed { .. })));
    assert!(matches!(policy(&mut w, World::agent(&their_hive), json!({ "project": project, "reactive_stale_work": false })), Err(Rejected::NotAllowed { .. })));
    assert!(matches!(policy(&mut w, World::agent(&hive), json!({ "project": sealed, "reactive_stale_work": false })), Err(Rejected::NotFound { .. })));
    assert!(project_row(&w, &project).check_in_policy.is_default(), "nothing refused was kept");

    // The member sets other fields; the Hive turns reactions off alone:
    // only that field changes.
    let member = w.member();
    policy(&mut w, member, json!({ "project": project, "nudge_idle_mins": 60, "micro_check_ins": false })).unwrap();
    let set = policy(&mut w, World::agent(&hive), json!({ "reactive_stale_work": false })).unwrap();
    let said = &events_of(&set.events, EventKind::ProjectCheckInPolicySet)[0].detail;
    assert_eq!(said["changed"], json!(["reactive_stale_work"]), "{said}");
    assert_eq!(said["policy"]["reactive_stale_work"], json!(false), "{said}");
    let kept = project_row(&w, &project).check_in_policy;
    assert_eq!((kept.reactive_stale_work, kept.nudge_idle_mins, kept.micro_check_ins), (false, Some(60), false));

    // A patch naming other fields leaves it as it is.
    policy(&mut w, World::agent(&hive), json!({ "micro_check_ins": true, "nudge_idle_mins": null })).unwrap();
    let kept = project_row(&w, &project).check_in_policy;
    assert!(!kept.reactive_stale_work && kept.micro_check_ins, "{kept:?}");

    // The member turns it back on, the rest kept.
    let member = w.member();
    let set = policy(&mut w, member, json!({ "project": project, "reactive_stale_work": true })).unwrap();
    assert_eq!(events_of(&set.events, EventKind::ProjectCheckInPolicySet)[0].detail["changed"], json!(["reactive_stale_work"]));
    let kept = project_row(&w, &project).check_in_policy;
    assert_eq!((kept.reactive_stale_work, kept.nudge_idle_mins), (true, Some(60)), "{kept:?}");

    // Off and on again, every other field its default: the default policy,
    // written as nothing.
    let member = w.member();
    policy(&mut w, member.clone(), json!({ "project": other, "reactive_stale_work": false })).unwrap();
    assert!(!project_row(&w, &other).check_in_policy.reactive_stale_work);
    policy(&mut w, member, json!({ "project": other, "reactive_stale_work": true })).unwrap();
    let back = project_row(&w, &other).check_in_policy;
    assert!(back.is_default(), "{back:?}");
    assert_eq!(serde_json::to_value(&back).unwrap(), json!({}));
}

/// `item.set_scope`: the member, the project's Hive or the claim's holder;
/// lanes checked, each list the whole of it.
#[test]
fn an_item_s_scope_is_set_by_its_holder_hive_or_member() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Runner", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let holder = worker_claims(&mut w, &project, &workhorse, &item);
    let bystander = w.thread_in(&project, &workhorse, "Bystander");
    let set = |lanes: serde_json::Value| command("item.set_scope", json!({ "item": item, "lanes": lanes, "touches": ["crates/hub/src/runner/mod.rs"] }));
    w.ok(World::agent(&holder), set(json!(["hot"])));
    w.ok(World::agent(&hive), set(json!(["hot", "Hot", "jobs"])));
    assert_eq!(w.item(&item).lanes, vec!["hot".to_owned(), "jobs".to_owned()]);
    assert_eq!(w.item(&item).touches, vec!["crates/hub/src/runner/mod.rs".to_owned()]);
    assert!(matches!(w.refused(World::agent(&bystander), set(json!(["x"]))), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(w.member(), set(json!(["no spaces"]))), Rejected::Invalid { .. }));
    w.ok(w.member(), command("item.set_scope", json!({ "item": item, "lanes": [] })));
    assert!(w.item(&item).lanes.is_empty() && !w.item(&item).touches.is_empty(), "a list left out is kept");
    // A sealed project's item is no item to a thread outside it.
    let sealed = w.project("Client A");
    let sealed_outcome = w.outcome(&sealed, "Client work");
    let (theirs, _) = w.file(w.member(), item_under(&sealed_outcome, "Their task"));
    seal(&mut w, &sealed);
    assert!(matches!(w.refused(World::agent(&hive), command("item.set_scope", json!({ "item": theirs, "lanes": ["x"] }))), Rejected::NotFound { .. }));
}

// ------------------------------------------------------------------ batch

/// `dispatch`: each ready item started in the role named, past the lane
/// limit, an overlap and the role's room refused by name, the refused left
/// as they were.
#[test]
fn a_batch_dispatch_keeps_lanes_and_role_room() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "hot": 1 } })).unwrap();
    set_at_once(&mut w, &workhorse, 2);
    let any = |w: &mut World, title: &str, lanes: &[&str], touches: &[&str]| {
        let mut file = item_under(&outcome, title);
        file.holder = Some(Holder::Agent { role: None });
        file.lanes = lanes.iter().map(|l| l.to_string()).collect();
        file.touches = touches.iter().map(|t| t.to_string()).collect();
        w.file(World::agent(&hive), file).0
    };
    let a = any(&mut w, "Hot one", &["hot"], &[]);
    let b = any(&mut w, "Hot two", &["hot"], &[]);
    let c = any(&mut w, "Cool one", &[], &["crates/hub/src/runner.rs"]);
    let c_overlap = any(&mut w, "Cool one again", &[], &["crates/hub/src/runner.rs"]);
    let d = any(&mut w, "Cool two", &[], &[]);
    let (results, ok, failed) =
        batch(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": [a, b, c, c_overlap, d, a], "role": workhorse, "prompt": "Ship it today." }));
    assert_eq!((ok, failed, results.len()), (2, 3, 5), "{results:?}");
    assert_eq!(code_of(&results, &a), None);
    assert_eq!(code_of(&results, &b).as_deref(), Some("lane_wip_full"));
    assert_eq!(code_of(&results, &c), None);
    assert_eq!(code_of(&results, &c_overlap).as_deref(), Some("path_overlap"));
    assert_eq!(code_of(&results, &d).as_deref(), Some("role_full"));
    let worker = results[0].thread.clone().unwrap();
    assert_eq!(w.item(&a).claim.unwrap().thread, worker);
    assert!(thread_row(&w, &worker).queued.iter().any(|m| m.text.contains("Ship it today.")), "the prompt follows the handoff");
    // Refused ones are as they were: held for any role, unclaimed.
    for id in [&b, &c_overlap, &d] {
        assert!(w.item(id).claim.is_none() && w.item(id).holder == Holder::Agent { role: None }, "{id}");
    }
    assert_eq!(w.item(&a).auto_dispatches, 0, "a batch start is not the hub's own");
    // A role that is not one of the project's workers is refused whole.
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    // Its Hive's is pointed at `hold` (Wave 8B); another project's Hive's,
    // or a role that is not there, reads as before.
    let refused = |w: &mut World, action: &str, role: &RoleId| match w.refused(World::agent(&hive), command("item.batch", json!({ "action": action, "items": [d], "role": role }))) {
        Rejected::Invalid { reason } => reason,
        other => panic!("{other:?}"),
    };
    let hint = refused(&mut w, "dispatch", &hive_role);
    assert!(hint.contains(hive_role.as_str()) && hint.contains("Hive role") && hint.contains("`action: \"hold\"`"), "{hint}");
    let other = w.project("Autumn launch");
    let theirs = w.project_role(&other, ProjectRole::Hive);
    for role in [theirs, "rol_01JD0000000000000000000009".parse().unwrap()] {
        assert_eq!(refused(&mut w, "dispatch", &role), format!("{role} is no role of this project that takes handed work (its Hive aside)"));
    }
    assert!(!refused(&mut w, "reclaim", &hive_role).contains("hold"), "the hint is a dispatch's alone");
}

/// Who may batch: the member and the project's own Hive; never a worker,
/// another project's Hive, or anyone outside a sealed project.
#[test]
fn a_batch_is_the_member_s_or_its_own_hive_s() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(w.member(), held_for(&outcome, "Task", &workhorse, &[], &[]));
    let worker = w.thread_in(&project, &workhorse, "Worker");
    let other = w.project("Autumn launch");
    let their_hive = w.hive(&other);
    let hold = |project: &ProjectId| command("item.batch", json!({ "project": project, "action": "hold", "items": [item] }));
    assert!(matches!(w.refused(World::agent(&worker), hold(&project)), Rejected::NotAllowed { .. }));
    assert!(matches!(w.refused(World::agent(&their_hive), hold(&project)), Rejected::NotAllowed { .. }));
    // Their own project: the item is none of theirs.
    let (results, _, _) = batch(&mut w, World::agent(&their_hive), json!({ "action": "hold", "items": [item] }));
    assert_eq!(code_of(&results, &item).as_deref(), Some("not_in_project"));
    let sealed = w.project("Client A");
    let sealed_outcome = w.outcome(&sealed, "Client work");
    let (theirs, _) = w.file(w.member(), item_under(&sealed_outcome, "Their task"));
    seal(&mut w, &sealed);
    assert!(matches!(w.refused(World::agent(&hive), hold(&sealed)), Rejected::NotFound { .. }));
    // Named in its own project's batch, a sealed item reads as a missing one.
    let (results, _, _) = batch(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [theirs, "itm_01JD0000000000000000000009"] }));
    assert!(results.iter().all(|r| r.code.as_deref() == Some("not_found")), "{results:?}");
    for bad in [json!({ "action": "hold", "items": [] }), json!({ "action": "dispatch", "items": [item], "reason": "x", "recheck_condition": "y" }), json!({ "action": "hold", "items": [item], "reason": "only a reason" })] {
        assert!(matches!(w.refused(World::agent(&hive), command("item.batch", bad.clone())), Rejected::Invalid { .. }), "{bad}");
    }
}

/// `reclaim`: an idle claim taken back and its thread fenced off; a
/// running one refused.
#[test]
fn a_batch_reclaim_fences_idle_claims_and_spares_running_ones() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Idle task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (idle, _) = w.file(w.member(), file.clone());
    let (busy, _) = w.file(w.member(), ItemFile { title: "Busy task".into(), ..file });
    let sleeper = worker_claims(&mut w, &project, &workhorse, &idle);
    let runner = worker_claims(&mut w, &project, &workhorse, &busy);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: runner.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "reclaim", "items": [idle, busy] }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(code_of(&results, &busy).as_deref(), Some("thread_running"));
    assert!(w.item(&busy).claim.is_some());
    let it = w.item(&idle);
    assert!(it.claim.is_none() && it.fenced.as_ref().is_some_and(|f| f.thread == sleeper) && !it.auto_dispatch, "{it:?}");
    // The fenced thread's word on it is refused.
    let late = w.refused(World::agent(&sleeper), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: idle.clone(), proof: ProofOf::Manual { note: "done".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
    assert!(matches!(late, Rejected::Conflict { .. }), "{late:?}");
    let (results, _, _) = batch(&mut w, World::agent(&hive), json!({ "action": "reclaim", "items": [idle] }));
    assert_eq!(code_of(&results, &idle).as_deref(), Some("not_claimed"));
}

/// `close_stale`: only an open, unclaimed, unblocked item in no outcome
/// untouched past the stale age; `hold`: the hub kept off it, the ledger
/// told why.
#[test]
fn a_batch_closes_only_stale_items_and_holds_into_the_ledger() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Old task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let loose = ItemFile { project: Some(project.clone()), outcome: None, ..file.clone() };
    let (old, _) = w.file(w.member(), loose.clone());
    let (claimed, _) = w.file(w.member(), ItemFile { title: "Old claimed".into(), ..file.clone() });
    worker_claims(&mut w, &project, &workhorse, &claimed);
    let (results, _, _) = batch(&mut w, World::agent(&hive), json!({ "action": "close_stale", "items": [old] }));
    assert_eq!(code_of(&results, &old).as_deref(), Some("not_stale"));
    w.pass(31 * DAY);
    let (fresh, _) = w.file(w.member(), ItemFile { title: "New task".into(), ..loose });
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "close_stale", "items": [old, claimed, fresh] }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(code_of(&results, &claimed).as_deref(), Some("claimed"));
    assert_eq!(code_of(&results, &fresh).as_deref(), Some("not_stale"));
    let closed = w.item(&old);
    assert_eq!(closed.state, ItemState::Closed);
    assert!(matches!(&closed.proof.unwrap().what, ProofOf::Manual { note } if note.contains("stale")));

    let (results, ok, _) = batch(
        &mut w,
        World::agent(&hive),
        json!({ "action": "hold", "items": [fresh, claimed], "reason": "waiting on the venue", "recheck_condition": "the venue confirms" }),
    );
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(code_of(&results, &claimed).as_deref(), Some("claimed"));
    let held = project_row(&w, &project).check_in_ledger.holds;
    assert_eq!(held.len(), 1);
    assert_eq!((held[0].item.clone(), held[0].remaining_check_ins), (fresh.clone(), 2));
    assert!(!w.item(&fresh).auto_dispatch);
}

/// A batch's answer whole: how many went through, and its `warnings`.
fn batch_warned(w: &mut World, by: Actor, args: serde_json::Value) -> (u32, Vec<String>) {
    match w.ok(by, command("item.batch", args)).output {
        Output::Batched { succeeded, warnings, .. } => (succeeded, warnings),
        other => panic!("a batch answered {other:?}"),
    }
}

/// A hold's words over 240 characters (never bytes) are cut to fit and
/// said, never the batch refused; at 240 they are kept whole. Empty words,
/// or one without the other, are refused still.
#[test]
fn a_batch_hold_cuts_overlong_words_and_says_so() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let held = |w: &World| {
        let holds = project_row(w, &project).check_in_ledger.holds;
        assert_eq!(holds.len(), 1, "{holds:?}");
        (holds[0].reason.clone(), holds[0].recheck_condition.clone())
    };

    // 240 characters of three bytes each fit: no byte count.
    let whole = "待".repeat(240);
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [item], "reason": whole, "recheck_condition": "the venue confirms" }));
    assert_eq!((ok, warnings), (1, Vec::new()));
    assert_eq!(held(&w), (whole, "the venue confirms".to_owned()));

    // One more, in one unbroken run: cut between characters.
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [item], "reason": "待".repeat(241), "recheck_condition": "the venue confirms" }));
    assert_eq!((ok, warnings), (1, vec!["`reason` cut from 241 to 240 characters (at most 240)".to_owned()]));
    assert_eq!(held(&w).0, format!("{}…", "待".repeat(239)));

    // Both over, in words: each cut at a word and each said.
    let long = "é1234 ".repeat(50);
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [item], "reason": long, "recheck_condition": long }));
    assert_eq!(ok, 1);
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    assert!(warnings[0].starts_with("`reason` cut from 299 to ") && warnings[1].starts_with("`recheck_condition` cut from 299 to "), "{warnings:?}");
    let (reason, recheck) = held(&w);
    assert!(reason.chars().count() <= CHECK_IN_HOLD_WORDS_MOST && reason.ends_with("é1234…"), "{reason}");
    assert_eq!(reason, recheck);

    // Its bound mid-word: cut back to the last whole word, short of 240.
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [item], "reason": "é12345 ".repeat(50), "recheck_condition": "the venue confirms" }));
    assert_eq!((ok, warnings), (1, vec!["`reason` cut from 349 to 238 characters (at most 240)".to_owned()]));
    let (reason, recheck) = held(&w);
    assert_eq!(reason, format!("{}…", ["é12345"; 34].join(" ")));

    for bad in [json!({ "reason": "  ", "recheck_condition": "y" }), json!({ "reason": "x".repeat(241) }), json!({ "recheck_condition": "y" })] {
        let mut args = json!({ "action": "hold", "items": [item] });
        args.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(matches!(w.refused(World::agent(&hive), command("item.batch", args)), Rejected::Invalid { .. }), "{bad}");
    }
    assert_eq!(held(&w), (reason, recheck), "a refused batch changes no hold");
}

/// `auto_dispatch` on a `dispatch` or a `close_stale` is ignored, never
/// the batch refused: `true` is said, `false` is not. A `hold` and a
/// `reclaim` still act on it, with nothing to say.
#[test]
fn a_batch_ignores_auto_dispatch_where_it_means_nothing() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    // Room for the two dispatched, so one held for the hub stays unclaimed.
    set_at_once(&mut w, &workhorse, 2);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let filed = |w: &mut World, title: &str| w.file(w.member(), ItemFile { title: title.into(), ..file.clone() }).0;
    for (flag, said) in [(true, 1), (false, 0)] {
        let item = filed(&mut w, &format!("Dispatched {flag}"));
        let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": [item], "auto_dispatch": flag }));
        assert_eq!((ok, warnings.len()), (1, said), "{warnings:?}");
        assert!(warnings.iter().all(|line| line == "`auto_dispatch` ignored: it is for `hold` and `reclaim`, not `dispatch`"), "{warnings:?}");
        let row = w.item(&item);
        assert!(row.claim.is_some(), "started all the same");
        assert!(!row.auto_dispatch, "the ignored flag is not kept: {row:?}");
    }

    for flag in [true, false] {
        let held = filed(&mut w, &format!("Held {flag}"));
        let taken = filed(&mut w, &format!("Taken back {flag}"));
        worker_claims(&mut w, &project, &workhorse, &taken);
        for (action, item) in [("hold", &held), ("reclaim", &taken)] {
            let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": action, "items": [item], "auto_dispatch": flag }));
            assert_eq!((ok, warnings), (1, Vec::new()), "{action} {flag}");
            let row = w.item(item);
            assert!(row.claim.is_none() && row.auto_dispatch == flag, "{action} {flag}: {row:?}");
        }
    }

    let loose = ItemFile { project: Some(project.clone()), outcome: None, ..file.clone() };
    let stale = [true, false].map(|flag| w.file(w.member(), ItemFile { title: format!("Stale {flag}"), ..loose.clone() }).0);
    w.pass(31 * DAY);
    for (item, (flag, said)) in stale.iter().zip([(true, 1), (false, 0)]) {
        let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), json!({ "action": "close_stale", "items": [item], "auto_dispatch": flag }));
        assert_eq!((ok, warnings.len()), (1, said), "{warnings:?}");
        assert!(warnings.iter().all(|line| line.ends_with("not `close_stale`")), "{warnings:?}");
        assert_eq!(w.item(item).state, ItemState::Closed);
    }
}

/// A `hold` in the words an item is held in already (as cut to fit) goes
/// through and renews nothing, said once in `warnings` with the items it
/// is so for, as `project.set_check_in_ledger` skips them (`same_words`).
/// New words renew it, with nothing to say.
#[test]
fn a_batch_hold_in_the_same_words_renews_nothing_and_says_so() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let [one, two, new] = ["One", "Two", "New"].map(|title| w.file(w.member(), ItemFile { title: title.into(), ..file.clone() }).0);
    let hold = |items: &[&ItemId], reason: &str| json!({ "action": "hold", "items": items, "reason": reason, "recheck_condition": "the venue confirms" });
    let left = |w: &World, item: &ItemId| {
        let holds = project_row(w, &project).check_in_ledger.holds;
        let hold = holds.iter().find(|h| h.item == *item).unwrap_or_else(|| panic!("{item} not in {holds:?}"));
        (hold.remaining_check_ins, hold.updated_at)
    };
    let long = "é12345 ".repeat(50);
    let cut = "`reason` cut from 349 to 238 characters (at most 240)".to_owned();
    let held_at = w.now;
    assert_eq!(batch_warned(&mut w, World::agent(&hive), hold(&[&one, &two], &long)), (2, vec![cut.clone()]));

    // A check-in spends one of the two each hold lasts.
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    assert_eq!((left(&w, &one), left(&w, &two)), ((1, held_at), (1, held_at)));

    // Uncut or as cut, the same words: said for those two alone.
    let same = format!("same_words: `{one}`, `{two}` held already in these words: check-ins left not renewed (new words renew them)");
    assert_eq!(batch_warned(&mut w, World::agent(&hive), hold(&[&one, &new, &two], &long)), (3, vec![cut, same]));
    assert_eq!((left(&w, &one), left(&w, &two), left(&w, &new)), ((1, held_at), (1, held_at), (2, w.now)));
    let kept = project_row(&w, &project).check_in_ledger.holds[0].reason.clone();
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), hold(&[&one], &kept));
    assert!(ok == 1 && warnings.len() == 1 && warnings[0].starts_with(&format!("same_words: `{one}` held")), "never cut twice: {warnings:?}");

    // A refused item is not said to be held.
    worker_claims(&mut w, &project, &workhorse, &two);
    let (ok, warnings) = batch_warned(&mut w, World::agent(&hive), hold(&[&two], &kept));
    assert_eq!((ok, warnings), (0, Vec::new()));

    // New words renew it; no words name no hold.
    assert_eq!(batch_warned(&mut w, World::agent(&hive), hold(&[&one], "the printer is shut")), (1, Vec::new()));
    assert_eq!(left(&w, &one), (2, w.now));
    assert_eq!(batch_warned(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [one] })), (1, Vec::new()));
}

/// A call with something to warn of that is refused all the same changes
/// nothing: no item, no hold, no worker.
#[test]
fn a_refused_batch_changes_nothing_whatever_it_would_have_warned() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    w.ok(World::agent(&hive), command("item.batch", json!({ "action": "hold", "items": [item], "reason": "the courier", "recheck_condition": "it is booked" })));
    let (row, ledger) = (w.item(&item), project_row(&w, &project).check_in_ledger);
    w.pass(MINUTE);
    let long = "x".repeat(241);
    for bad in [
        json!({ "action": "hold", "reason": long, "recheck_condition": "  " }),
        json!({ "action": "hold", "reason": long, "recheck_condition": "the venue confirms", "note": "n".repeat(2_001) }),
        json!({ "action": "dispatch", "auto_dispatch": true, "note": "n".repeat(2_001) }),
        json!({ "action": "dispatch", "auto_dispatch": true, "lease_ms": 0 }),
        json!({ "action": "close_stale", "auto_dispatch": true, "role": workhorse }),
    ] {
        let mut args = bad.clone();
        args["items"] = json!([item]);
        assert!(matches!(w.refused(World::agent(&hive), command("item.batch", args)), Rejected::Invalid { .. }), "{bad}");
        assert_eq!(w.item(&item), row, "{bad}");
        assert_eq!(project_row(&w, &project).check_in_ledger, ledger, "{bad}");
    }
    let workers = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.role.as_ref() == Some(&workhorse)).count();
    assert_eq!(workers, 0, "no worker made for a refused batch");
}

/// A batch's `warnings` on the wire: left out when there are none, read as
/// none where an older hub says nothing of them, and kept whole otherwise.
#[test]
fn a_batch_s_warnings_are_left_out_when_there_are_none() {
    let answer = |warnings: &[&str]| Output::Batched {
        action: "hold".into(),
        attempted: 0,
        succeeded: 0,
        failed: 0,
        results: Vec::new(),
        warnings: warnings.iter().map(|w| w.to_string()).collect(),
    };
    let none = serde_json::to_value(answer(&[])).unwrap();
    assert!(none.get("warnings").is_none(), "{none}");
    assert_eq!(serde_json::from_value::<Output>(none).unwrap(), answer(&[]));
    let said = serde_json::to_value(answer(&["cut", "ignored"])).unwrap();
    assert_eq!(said["warnings"], json!(["cut", "ignored"]));
    assert_eq!(serde_json::from_value::<Output>(said).unwrap(), answer(&["cut", "ignored"]));
}

// ------------------------------------------------------------- idle claims

/// An idle claim's thread is nudged once past `nudge_idle_mins`, a renewal
/// clears it, and past `reclaim_idle_mins` the hub takes the claim back
/// and tells Hive.
#[test]
fn an_idle_claim_is_nudged_once_then_reclaimed() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Slow task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    w.pass(3 * HOUR);
    w.tick();
    assert!(w.item(&item).claim.unwrap().nudged_at.is_none(), "not yet");
    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimNudged).len(), 1);
    assert!(w.item(&item).claim.unwrap().nudged_at.is_some());
    assert!(told(&w, &worker).contains(NUDGE_HEAD), "{}", told(&w, &worker));
    drain(&mut w, &project);
    w.pass(MINUTE);
    assert!(events_of(&w.tick(), EventKind::ItemClaimNudged).is_empty(), "nudged once");
    w.ok(World::agent(&worker), Command::ItemRenew(ItemClaim { item: item.clone(), thread: None, lease: 30 * MINUTE }));
    let renewed = w.item(&item).claim.unwrap();
    assert!(renewed.nudged_at.is_none() && renewed.active_at == Some(w.now), "a renewal clears it and is activity: {renewed:?}");
    // Idle from the renewal on: a day after it, taken back.
    w.pass(24 * HOUR);
    let ticked = w.tick();
    let reclaimed = events_of(&ticked, EventKind::ItemClaimReclaimed);
    assert_eq!(reclaimed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(reclaimed[0].detail["thread"], worker.as_str());
    let it = w.item(&item);
    assert!(it.claim.is_none() && it.fenced.is_some_and(|f| f.thread == worker));
    assert!(!events_of(&ticked, EventKind::HiveTold).is_empty(), "Hive is told");
}

/// A thread that runs, holds background work or waits on the member's
/// answer is never idle: never nudged, never reclaimed.
#[test]
fn a_busy_or_waiting_claim_is_never_nudged() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let mut claimed = Vec::new();
    for n in 0..3 {
        let (item, _) = w.file(w.member(), ItemFile { title: format!("Task {n}"), ..file.clone() });
        claimed.push((item.clone(), worker_claims(&mut w, &project, &workhorse, &item)));
    }
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: claimed[0].1.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: claimed[1].1.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(&claimed[2].1),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(claimed[2].1.clone()),
            to: Some(w.owner.clone()),
            title: "May we print?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A worker asks the owner so its work can go on: a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    w.pass(25 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
}

/// Stalled through `reclaim_after_check_ins` periodic check-ins, a claim is
/// taken back however short its time idle; `0` turns each timer off.
#[test]
fn a_claim_stalled_through_two_check_ins_is_reclaimed() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "nudge_idle_mins": 0, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 2 })).unwrap();
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    worker_claims(&mut w, &project, &workhorse, &item);
    w.pass(4 * HOUR + MINUTE);
    for n in 1..=2 {
        drain(&mut w, &project);
        w.pass(10 * MINUTE);
        let ticked = w.tick();
        assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty(), "nudges are off");
        assert_eq!(w.item(&item).claim.map(|c| c.idle_check_ins), Some(n), "check-in {n}");
    }
    w.pass(MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1);
    assert!(w.item(&item).claim.is_none());
}

/// One whole turn of `thread`, taken and ended, saying nothing of any item.
fn take_a_turn(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

/// Before any nudge, a turn of the claim's thread is activity: idle from
/// that turn's end, its stalled count cleared.
#[test]
fn a_turn_before_the_nudge_is_activity() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    w.pass(3 * HOUR);
    take_a_turn(&mut w, &worker);
    let claim = w.item(&item).claim.unwrap();
    assert_eq!((claim.active_at, claim.nudged_at, claim.idle_check_ins), (Some(w.now), None, 0), "{claim:?}");
    w.pass(3 * HOUR);
    assert!(events_of(&w.tick(), EventKind::ItemClaimNudged).is_empty(), "idle from its turn, not its claim");
    w.pass(HOUR + MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1);
}

/// The nudge's own turn, and any turn after it, never restarts the idle
/// clock: the claim is nudged once, and still taken back a day after its
/// last activity before the nudge.
#[test]
fn the_nudge_s_own_turn_never_restarts_the_idle_clock() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    // Only the time idle takes it back here.
    policy(&mut w, World::agent(&hive), json!({ "reclaim_after_check_ins": 0 })).unwrap();
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let claimed = w.item(&item).claim.unwrap().claimed_at;
    w.pass(4 * HOUR + MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1);
    assert_eq!(w.item(&item).claim.unwrap().active_at, claimed, "frozen at its last activity before the nudge");
    // The worker takes the nudge as a turn, and says nothing of its item.
    take_a_turn(&mut w, &worker);
    let after = w.item(&item).claim.unwrap();
    assert!(after.nudged_at.is_some() && after.active_at == claimed, "{after:?}");
    // Four hours on: no second nudge, nothing taken back yet.
    w.pass(4 * HOUR + MINUTE);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty(), "nudged once");
    assert!(events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
    take_a_turn(&mut w, &worker);
    // A day after its last activity before the nudge: taken back.
    w.pass(16 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty());
    let reclaimed = events_of(&ticked, EventKind::ItemClaimReclaimed);
    assert_eq!(reclaimed.len(), 1, "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert!(reclaimed[0].detail["idle_ms"].as_i64().is_some_and(|ms| ms >= 24 * HOUR), "{}", reclaimed[0].detail);
    let it = w.item(&item);
    assert!(it.claim.is_none() && it.fenced.is_some_and(|f| f.thread == worker));
}

/// Nudged, a claim whose thread keeps taking turns (none a word on its
/// item) is still counted stalled at each periodic check-in, and taken
/// back after `reclaim_after_check_ins` of them.
#[test]
fn a_nudged_claim_whose_thread_takes_turns_is_reclaimed_after_two_check_ins() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    // Only the check-ins take it back here.
    policy(&mut w, World::agent(&hive), json!({ "reclaim_idle_mins": 0, "reclaim_after_check_ins": 2 })).unwrap();
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    w.pass(4 * HOUR + MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1);
    take_a_turn(&mut w, &worker);
    let mut reclaimed = None;
    for _ in 0..4 {
        drain(&mut w, &project);
        w.pass(10 * MINUTE);
        let ticked = w.tick();
        assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty(), "nudged once");
        if let Some(event) = events_of(&ticked, EventKind::ItemClaimReclaimed).first() {
            reclaimed = Some((*event).clone());
            break;
        }
        take_a_turn(&mut w, &worker);
        assert!(w.item(&item).claim.unwrap().nudged_at.is_some(), "a turn leaves the nudge");
    }
    let reclaimed = reclaimed.expect("taken back after its stalled check-ins");
    assert!(reclaimed.detail["idle_check_ins"].as_u64().is_some_and(|n| n >= 2), "{}", reclaimed.detail);
    assert!(w.item(&item).claim.is_none());
}

// ---------------------------------------------------------- micro check-ins

/// Three closes within five minutes open one micro check-in naming them
/// and what they unblocked, within its bytes; off, none opens.
#[test]
fn a_burst_of_closes_opens_one_micro_check_in() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Step", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let closing: Vec<ItemId> = (0..3).map(|n| w.file(w.member(), ItemFile { title: format!("Step {n}"), ..file.clone() }).0).collect();
    let mut after = ItemFile { title: "Launch the site".into(), ..file.clone() };
    after.waits_on = vec![waits_on_item(&closing[2])];
    let (unblocked, _) = w.file(w.member(), after);
    drain(&mut w, &project);
    w.pass(HOUR);
    let mut micro = Vec::new();
    for (n, item) in closing.iter().enumerate() {
        let closed = w.close(item, "done");
        let fired: Vec<Event> = events_of(&closed.events, EventKind::ProjectMicroCheckIn).into_iter().cloned().collect();
        assert_eq!(fired.len(), usize::from(n == 2), "close {n}");
        micro.extend(fired);
        w.pass(MINUTE);
    }
    assert_eq!(micro[0].detail["trigger"], "close_burst");
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(check_ins(&w, &project).iter().any(|t| t.id == thread), "a check-in of the project's");
    assert!(told(&w, &thread).contains(&format!("- {MICRO_CHECK_IN_LINE}")), "{}", told(&w, &thread));
    let digest = micro_digest(&w, &thread);
    assert!(digest.len() <= MICRO_DIGEST_MOST_BYTES, "{}", digest.len());
    for item in &closing {
        assert!(digest.contains(item.as_str()), "{digest}");
    }
    assert!(digest.contains("Newly unblocked") && digest.contains(unblocked.as_str()), "{digest}");
    assert!(project_row(&w, &project).micro_check_in_marks.recent_closes.is_empty(), "counted afresh");

    // Off: three more closes open nothing.
    policy(&mut w, World::agent(&hive), json!({ "micro_check_ins": false })).unwrap();
    for n in 0..3 {
        let (item, _) = w.file(w.member(), ItemFile { title: format!("Later {n}"), ..file.clone() });
        assert!(events_of(&w.close(&item, "done").events, EventKind::ProjectMicroCheckIn).is_empty());
    }
}

/// Three sandbox failures within fifteen minutes open one micro check-in
/// with the live queue, then none for fifteen minutes; the hub's alone.
#[test]
fn repeated_sandbox_failures_open_one_micro_check_in() {
    let mut w = World::new();
    let (project, hive, _, _) = launch(&mut w);
    let failed = |job: &str| command("hub.sandbox_job_failed", json!({ "project": project, "job": job, "queue": "Sandbox queue: total 4/4 (6 queued, longest wait 900s)" }));
    assert!(w.send(World::agent(&hive), failed("job_01JD0000000000000000000001")).is_err(), "the hub's alone");
    let mut opened = 0;
    for n in 0..5 {
        let applied = w.hub(failed(&format!("job_01JD000000000000000000000{n}"))).unwrap();
        opened += events_of(&applied.events, EventKind::ProjectMicroCheckIn).len();
        w.pass(MINUTE);
    }
    assert_eq!(opened, 1, "once, then quiet");
    let thread = check_ins(&w, &project).last().unwrap().id.clone();
    let digest = micro_digest(&w, &thread);
    assert!(digest.contains("3 sandbox jobs failed") && digest.contains("6 queued"), "{digest}");
    assert_eq!(project_row(&w, &project).recent_sandbox_failures.len(), 5);
    drain(&mut w, &project);
    w.pass(16 * MINUTE);
    for n in 5..8 {
        let applied = w.hub(failed(&format!("job_01JD000000000000000000000{n}"))).unwrap();
        opened += events_of(&applied.events, EventKind::ProjectMicroCheckIn).len();
    }
    assert_eq!(opened, 2, "again after the quiet");
    assert!(project_row(&w, &project).recent_sandbox_failures.len() <= SANDBOX_FAILURES_KEPT);
}

/// A new ask for Hive the project's work sees opens a micro check-in naming
/// it and its item; once per ask.
#[test]
fn a_new_ask_for_hive_opens_a_micro_check_in() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Print the kit", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    drain(&mut w, &project);
    w.pass(HOUR);
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let raised = w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: Some(worker.clone()),
            to: None,
            title: "Which paper stock?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A worker asks Hive so its work can go on: a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    let Output::Raised { ask } = &raised.output else { panic!("{:?}", raised.output) };
    assert!(ask.for_hive.is_some(), "a worker's ask goes to Hive");
    let micro = events_of(&raised.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", raised.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], "ask_for_hive");
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert_eq!(ask.for_hive.as_ref(), Some(&thread), "told to the check-in the ask went to, never a second");
    let digest = micro_digest(&w, &thread);
    assert!(digest.contains(ask.id.as_str()) && digest.contains(item.as_str()) && digest.contains(worker.as_str()), "{digest}");
    assert!(told(&w, &thread).contains("A question from"), "beside the question's own line");
}

/// Much of a bounded role freed, with work only Hive places waiting for
/// it: a micro check-in names that work.
#[test]
fn capacity_freed_with_hive_held_work_opens_a_micro_check_in() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
            role: workhorse.clone(),
            name: None,
            model: None,
            harness: None,
            effort: None,
            fallbacks: None,
            picks_up: None,
            may_decide: None,
            may_use: None,
            drafts_outward: None,
            asks_first: None,
            at_once: Some(4),
            compact: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            speed: None,
            source: None,
        }),
    );
    let mut file = held_for(&outcome, "Hand-placed", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (waiting, _) = w.file(w.member(), file);
    let worker = w.thread_in(&project, &workhorse, "Worker");
    drain(&mut w, &project);
    w.pass(HOUR);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    let turn = thread_row(&w, &worker).turn;
    let ended = w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    let micro = events_of(&ended.events, EventKind::ProjectMicroCheckIn);
    assert_eq!(micro.len(), 1, "{:?}", ended.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(micro[0].detail["trigger"], "capacity_freed");
    let thread: ThreadId = micro[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(micro_digest(&w, &thread).contains(waiting.as_str()));
    assert_eq!(events_of(&ended.events, EventKind::HiveTold).len(), 1, "on the room line's own wake");
    assert!(told(&w, &thread).contains("Room in `"), "{}", told(&w, &thread));
}

/// Rows from before Slice 3 read as they were: no lanes, touches, policy
/// or claim times, every default.
#[test]
fn rows_from_before_read_with_every_default() {
    let item: Claim = serde_json::from_value(json!({ "thread": "thr_01JD0000000000000000000001", "lease_until": 5, "epoch": 3 })).unwrap();
    assert_eq!((item.claimed_at, item.nudged_at, item.idle_check_ins, item.active_at), (None, None, 0, None));
    let policy: CheckInPolicy = serde_json::from_value(json!({})).unwrap();
    assert!(policy.is_default() && policy.micro_check_ins);
    assert_eq!((policy.nudge_mins(), policy.reclaim_mins(), policy.reclaim_check_ins(), policy.stale_days()), (240, 1440, 2, 30));
    assert_eq!(serde_json::to_value(CheckInPolicy::default()).unwrap(), json!({}), "a default policy writes nothing");
    let claim = Claim::new("thr_01JD0000000000000000000001".parse().unwrap(), 5, 3, 1);
    let written = serde_json::to_value(&claim).unwrap();
    assert!(written.get("nudged_at").is_none() && written.get("idle_check_ins").is_none(), "{written}");
}

/// A policy stored before `max_dispatch_per_tick` was retired reads
/// cleanly, keeps the rest, and drops the stale key when written again.
#[test]
fn a_stored_policy_with_the_retired_dispatch_cap_reads_and_drops_it() {
    let stored: CheckInPolicy = serde_json::from_value(json!({ "max_dispatch_per_tick": 16, "lane_limits": { "hot": 1 } })).unwrap();
    assert_eq!(stored.lane_limits.get("hot"), Some(&1));
    assert!(!stored.is_default());
    let written = serde_json::to_value(&stored).unwrap();
    assert_eq!(written, json!({ "lane_limits": { "hot": 1 } }), "the retired key is not written back");
    // A whole project row as stored, its policy carrying the retired key.
    let mut w = World::new();
    let (project, hive, _, _) = launch(&mut w);
    let mut row = serde_json::to_value(project_row(&w, &project)).unwrap();
    row["check_in_policy"] = json!({ "max_dispatch_per_tick": 64, "nudge_idle_mins": 30 });
    let read: Project = serde_json::from_value(row).unwrap();
    assert_eq!(read.check_in_policy.nudge_idle_mins, Some(30));
    let rewritten = serde_json::to_value(&read).unwrap();
    assert_eq!(rewritten["check_in_policy"], json!({ "nudge_idle_mins": 30 }), "dropped on the next write");
    // A caller still sending it is refused as it is read, alone or beside
    // a field the policy has; one naming no field is refused by the record.
    for args in [json!({ "max_dispatch_per_tick": 16 }), json!({ "max_dispatch_per_tick": 16, "nudge_idle_mins": 30 })] {
        let why = serde_json::from_value::<Command>(json!({ "name": "project.set_check_in_policy", "args": args })).expect_err("a retired key").to_string();
        assert!(why.contains("unknown field `max_dispatch_per_tick`"), "{why}");
    }
    assert!(matches!(policy(&mut w, World::agent(&hive), json!({})), Err(Rejected::Invalid { .. })));
}

// ------------------------------------------------------------ fix round

/// `close_stale` closes only as `item.close` would by hand: never an item
/// that closes on an answer, an event or a check, never a step of an
/// outcome, and never one held by the member (or a time, someone outside,
/// the system) unless the member asks.
#[test]
fn close_stale_keeps_the_guards_of_a_close_by_hand() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let loose = |title: &str| ItemFile { project: Some(project.clone()), outcome: None, auto_dispatch: Some(false), ..item_under(&outcome, title) };
    let (answered, _) = w.file(w.member(), ItemFile { closes_on: ClosesOn::Answer { ask: None }, ..loose("Waits on an answer") });
    let (owners, _) = w.file(w.member(), ItemFile { holder: Some(Holder::Member { member: w.owner.clone() }), ..loose("The owner's own") });
    let (step, _) = w.file(w.member(), ItemFile { auto_dispatch: Some(false), ..item_under(&outcome, "A step of the plan") });
    let (plain, _) = w.file(w.member(), loose("Plain"));
    // No history that old yet: said so, not "touched within".
    let (results, _, _) = batch(&mut w, World::agent(&hive), json!({ "action": "close_stale", "items": [plain] }));
    let said = results[0].error.clone().unwrap_or_default();
    assert!(code_of(&results, &plain).as_deref() == Some("not_stale") && said.contains("history"), "{results:?}");
    w.pass(31 * DAY);
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "close_stale", "items": [answered, owners, step, plain] }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(code_of(&results, &answered).as_deref(), Some("closes_on_mismatch"));
    assert_eq!(code_of(&results, &owners).as_deref(), Some("held_elsewhere"));
    assert_eq!(code_of(&results, &step).as_deref(), Some("has_outcome"));
    assert_eq!(code_of(&results, &plain), None);
    for id in [&answered, &owners, &step] {
        assert_eq!(w.item(id).state, ItemState::Open, "{id}");
    }
    // The member may close one held elsewhere; the other two guards hold
    // for the member too.
    let member = w.member();
    let (results, ok, _) = batch(&mut w, member, json!({ "project": project, "action": "close_stale", "items": [owners, answered, step] }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(code_of(&results, &owners), None);
    assert_eq!(code_of(&results, &answered).as_deref(), Some("closes_on_mismatch"));
    assert_eq!(code_of(&results, &step).as_deref(), Some("has_outcome"));
}

/// The project's own Hive closing items (three and more in one turn) is
/// no news to it: no close-burst micro check-in, nothing counted.
#[test]
fn hive_s_own_closes_open_no_close_burst() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Step", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let items: Vec<ItemId> = (0..4).map(|n| w.file(w.member(), ItemFile { title: format!("Step {n}"), ..file.clone() }).0).collect();
    drain(&mut w, &project);
    w.pass(HOUR);
    for item in &items {
        let closed = w.ok(World::agent(&hive), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "merged".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
        assert!(events_of(&closed.events, EventKind::ProjectMicroCheckIn).is_empty(), "{item}");
    }
    assert!(project_row(&w, &project).micro_check_in_marks.recent_closes.is_empty(), "Hive's closes are not counted");
}

/// A claim on an item said to be stuck, or waiting on something still
/// open, waits on purpose: never nudged, counted stalled or taken back,
/// and its stuck reason stays.
#[test]
fn a_stuck_or_waiting_claim_is_left_to_its_thread() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (stuck, _) = w.file(w.member(), ItemFile { title: "Stuck".into(), ..file.clone() });
    let (waiting, _) = w.file(w.member(), ItemFile { title: "Waiting".into(), ..file.clone() });
    let (blocker, _) = w.file(w.member(), ItemFile { title: "Blocker".into(), ..file.clone() });
    let stuck_by = worker_claims(&mut w, &project, &workhorse, &stuck);
    worker_claims(&mut w, &project, &workhorse, &waiting);
    w.ok(World::agent(&stuck_by), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: stuck.clone(), reason: "The venue has not answered".into(), epoch: None }));
    w.ok(w.member(), Command::ItemWait(ItemWait { item: waiting.clone(), on: vec![waits_on_item(&blocker)], replace: false }));
    w.pass(4 * HOUR + MINUTE);
    let mut opened = 0;
    for _ in 0..3 {
        drain(&mut w, &project);
        w.pass(10 * MINUTE);
        let ticked = w.tick();
        assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
        opened = check_ins(&w, &project).len();
    }
    assert!(opened > 0, "periodic check-ins ran");
    w.pass(25 * HOUR);
    let ticked = w.tick();
    assert!(events_of(&ticked, EventKind::ItemClaimNudged).is_empty() && events_of(&ticked, EventKind::ItemClaimReclaimed).is_empty());
    for id in [&stuck, &waiting] {
        let claim = w.item(id).claim.unwrap_or_else(|| panic!("{id} keeps its claim"));
        assert!(claim.nudged_at.is_none() && claim.idle_check_ins == 0, "{id}: {claim:?}");
    }
    assert!(w.item(&stuck).stuck.is_some(), "its stuck reason stays");
}

/// A full lane refuses a claim however it is made: `item.claim`, or a
/// worker started with `claim_item`; the item itself never counts against
/// its own lane.
#[test]
fn a_full_lane_refuses_every_claim_that_would_start_in_it() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "hot": 1 } })).unwrap();
    let mut file = held_for(&outcome, "Hot one", &workhorse, &["hot"], &[]);
    file.auto_dispatch = Some(false);
    let (first, _) = w.file(w.member(), file.clone());
    let (second, _) = w.file(w.member(), ItemFile { title: "Hot two".into(), ..file.clone() });
    let worker = worker_claims(&mut w, &project, &workhorse, &first);
    let other = w.thread_in(&project, &workhorse, "Other worker");
    let refused = w.refused(World::agent(&other), Command::ItemClaim(ItemClaim { item: second.clone(), thread: None, lease: HOUR }));
    assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains("lane `hot` full 1/1"), "{refused:?}");
    let mut start = new_thread(Some(&project), "A second hot worker");
    start.role = Some(workhorse.clone());
    start.claim_item = Some(second.clone());
    let refused = w.refused(World::agent(&hive), Command::ThreadCreate(start));
    assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains("lane `hot`"), "{refused:?}");
    assert!(w.item(&second).claim.is_none());
    // Filed with a claim into the full lane: refused whole, nothing filed.
    let items = w.store.all::<Item>().unwrap().len();
    let mut filed = ItemFile { title: "Hot three".into(), ..file.clone() };
    filed.claim = Some(NewClaim { thread: None, lease: HOUR });
    let refused = w.refused(World::agent(&other), Command::ItemFile(filed));
    assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains("lane `hot` full 1/1"), "{refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), items, "nothing filed");
    // Its own item again: never counted against itself.
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: first.clone(), thread: None, lease: 2 * HOUR }));
    // Raised to two, the second goes; lowered to one again with both
    // live, each thread's live claim of its own item is kept (it starts
    // nothing new), while a new claim in the lane is refused.
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "hot": 2 } })).unwrap();
    w.ok(World::agent(&other), Command::ItemClaim(ItemClaim { item: second.clone(), thread: None, lease: HOUR }));
    policy(&mut w, World::agent(&hive), json!({ "lane_limits": { "hot": 1 } })).unwrap();
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: first.clone(), thread: None, lease: 3 * HOUR }));
    w.ok(World::agent(&other), Command::ItemClaim(ItemClaim { item: second.clone(), thread: None, lease: 2 * HOUR }));
    let (third, _) = w.file(w.member(), ItemFile { title: "Hot four".into(), ..file.clone() });
    let late = w.thread_in(&project, &workhorse, "Late worker");
    let refused = w.refused(World::agent(&late), Command::ItemClaim(ItemClaim { item: third.clone(), thread: None, lease: HOUR }));
    assert!(matches!(&refused, Rejected::Conflict { .. }) && refused.to_string().contains("lane `hot` full 2/1"), "{refused:?}");
    // The lane free again, the claim goes.
    w.close(&first, "done");
    w.close(&second, "done");
    w.ok(World::agent(&late), Command::ItemClaim(ItemClaim { item: third.clone(), thread: None, lease: HOUR }));
}

/// The digest's stalled claims read the hub's own sweep clock: a nudged
/// claim whose thread took a turn since still says its frozen idle time,
/// and sorts ahead of a fresher claim.
#[test]
fn the_digest_reads_a_nudged_claim_s_frozen_idle_time() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "reclaim_after_check_ins": 0 })).unwrap();
    let mut file = held_for(&outcome, "Old task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (old, _) = w.file(w.member(), file.clone());
    let old_worker = worker_claims(&mut w, &project, &workhorse, &old);
    w.pass(4 * HOUR + MINUTE);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1);
    let (fresh, _) = w.file(w.member(), ItemFile { title: "Fresh task".into(), ..file });
    worker_claims(&mut w, &project, &workhorse, &fresh);
    w.pass(HOUR);
    // The nudged claim's thread takes a turn, saying nothing of its item.
    take_a_turn(&mut w, &old_worker);
    w.pass(MINUTE);
    let (digest, _) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let at = |id: &ItemId| digest.stalled.iter().position(|s| s.item == *id).unwrap_or_else(|| panic!("{id} in {:?}", digest.stalled));
    let nudged = &digest.stalled[at(&old)];
    assert!(nudged.nudged && nudged.idle_ms.is_some_and(|ms| ms >= 5 * HOUR + MINUTE), "{nudged:?}");
    assert!(at(&old) < at(&fresh), "nearest its reclaim first: {:?}", digest.stalled);
}

/// No per-turn cap: batches in one Hive turn start every item with room,
/// well past the retired default of 8, bounded only by the role's room.
#[test]
fn batches_in_one_turn_are_bounded_only_by_room() {
    let mut w = World::new();
    let (_, hive, outcome, workhorse) = launch(&mut w);
    set_at_once(&mut w, &workhorse, 9);
    let any = |w: &mut World, title: &str| {
        let mut file = item_under(&outcome, title);
        file.holder = Some(Holder::Agent { role: None });
        w.file(World::agent(&hive), file).0
    };
    let items: Vec<ItemId> = (0..10).map(|n| any(&mut w, &format!("Task {n}"))).collect();
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    assert!(thread_row(&w, &hive).running_since.is_some());
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": &items[..5], "role": workhorse }));
    assert_eq!(ok, 5, "{results:?}");
    w.pass(MINUTE);
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": &items[5..], "role": workhorse }));
    assert_eq!(ok, 4, "the turn's first batch counts against nothing but the role: {results:?}");
    assert_eq!(code_of(&results, &items[9]).as_deref(), Some("role_full"));
    assert_eq!(items.iter().filter(|i| w.item(i).claim.is_some()).count(), 9);
}

/// `reclaim` spares a thread holding background work (`thread_busy`).
#[test]
fn a_batch_reclaim_spares_a_thread_holding_background_work() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: worker.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "reclaim", "items": [item] }));
    assert_eq!(ok, 0, "{results:?}");
    assert_eq!(code_of(&results, &item).as_deref(), Some("thread_busy"));
    assert!(w.item(&item).claim.is_some_and(|c| c.thread == worker));
}

/// A batch's words and lease are checked whole, up front; `hold` may hand
/// an item back to the project's Hive; `dispatch` handing an item to
/// another role says so (`item.held`).
#[test]
fn a_batch_checks_its_words_and_hands_back_to_hive() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut file = item_under(&outcome, "Task");
    file.holder = Some(Holder::Agent { role: None });
    let (item, _) = w.file(World::agent(&hive), file.clone());
    for bad in [
        json!({ "action": "hold", "items": [item], "note": "n".repeat(2_001) }),
        json!({ "action": "dispatch", "items": [item], "role": workhorse, "prompt": "p".repeat(8_001) }),
        json!({ "action": "dispatch", "items": [item], "role": workhorse, "lease_ms": 0 }),
    ] {
        assert!(matches!(w.refused(World::agent(&hive), command("item.batch", bad.clone())), Rejected::Invalid { .. }), "{bad}");
    }
    let workers = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.role.as_ref() == Some(&workhorse)).count();
    assert_eq!(workers, 0, "no worker made for a refused batch");
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "hold", "items": [item], "role": hive_role }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(w.item(&item).holder, Holder::Agent { role: Some(hive_role.clone()) });
    let (other, _) = w.file(World::agent(&hive), ItemFile { title: "Another".into(), ..file });
    let dispatched = w.ok(World::agent(&hive), command("item.batch", json!({ "action": "dispatch", "items": [other], "role": workhorse })));
    let held = events_of(&dispatched.events, EventKind::ItemHeld);
    assert_eq!(held.len(), 1, "{:?}", dispatched.events.iter().map(|e| e.kind).collect::<Vec<_>>());
    assert_eq!(held[0].detail["batch"], true);
    assert!(w.item(&other).claim.is_some());
}

/// A batch dispatch asking a lease past the longest (`MAX_ITEM_LEASE_MS`,
/// 72 hours) claims for the longest, never longer; within it, as asked.
#[test]
fn a_batch_dispatch_lease_past_the_longest_is_cut_to_it() {
    let mut w = World::new();
    let (_, hive, outcome, workhorse) = launch(&mut w);
    let mut file = item_under(&outcome, "Week-long task");
    file.holder = Some(Holder::Agent { role: None });
    let (long, _) = w.file(World::agent(&hive), file.clone());
    let (short, _) = w.file(World::agent(&hive), ItemFile { title: "Hour task".into(), ..file });
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": [long], "role": workhorse, "lease_ms": 7 * 24 * HOUR }));
    assert_eq!(ok, 1, "{results:?}");
    let claim = w.item(&long).claim.expect("claimed");
    assert_eq!(claim.lease_until, w.now + MAX_ITEM_LEASE_MS);
    let (results, ok, _) = batch(&mut w, World::agent(&hive), json!({ "action": "dispatch", "items": [short], "role": workhorse, "lease_ms": HOUR }));
    assert_eq!(ok, 1, "{results:?}");
    assert_eq!(w.item(&short).claim.expect("claimed").lease_until, w.now + HOUR);
}

/// A new ask's micro digest keeps no mark on the project's row.
#[test]
fn an_ask_s_micro_digest_marks_nothing_on_the_project() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Print the kit", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    drain(&mut w, &project);
    w.pass(HOUR);
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let raised = w.ok(
        World::agent(&worker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: Some(worker.clone()),
            to: None,
            title: "Which paper stock?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A worker asks Hive so its work can go on: a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
    assert_eq!(events_of(&raised.events, EventKind::ProjectMicroCheckIn).len(), 1);
    let marks = project_row(&w, &project).micro_check_in_marks.last_fired;
    assert!(marks.keys().all(|key| !key.starts_with("ask:")), "{marks:?}");
}

/// Idle claims are swept at most once a minute on the hub's tick, the
/// first tick at once.
#[test]
fn idle_claims_are_swept_at_most_once_a_minute() {
    const SECOND: Millis = 1_000;
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    worker_claims(&mut w, &project, &workhorse, &item);
    w.pass(4 * HOUR - 30 * SECOND);
    assert!(events_of(&w.tick(), EventKind::ItemClaimNudged).is_empty(), "swept, not idle long enough");
    w.pass(40 * SECOND);
    assert!(events_of(&w.tick(), EventKind::ItemClaimNudged).is_empty(), "too soon after the last sweep");
    w.pass(30 * SECOND);
    assert_eq!(events_of(&w.tick(), EventKind::ItemClaimNudged).len(), 1, "a minute on, swept again");
}

/// P1-1 (Wave 4): the holder claiming its own live claim again is a
/// renewal, so it is activity as `item_renew` is: its nudge and stalled
/// count cleared, active from now, the same claim, said as a renewal.
#[test]
fn the_holder_claiming_again_is_activity_as_a_renewal_is() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "nudge_idle_mins": 240, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 5 })).unwrap();
    let mut file = held_for(&outcome, "Task", &workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(&mut w, &project, &workhorse, &item);
    let first = w.item(&item).claim.unwrap();
    w.pass(4 * HOUR + MINUTE);
    drain(&mut w, &project);
    w.pass(10 * MINUTE);
    w.tick();
    let stalled = w.item(&item).claim.unwrap();
    assert!(stalled.nudged_at.is_some() && stalled.idle_check_ins > 0, "nudged and counted stalled: {stalled:?}");
    let again = w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 30 * MINUTE }));
    assert!(events_of(&again.events, EventKind::ItemClaimed).is_empty(), "{:?}", again.events);
    assert_eq!(events_of(&again.events, EventKind::ItemRenewed).len(), 1);
    let touched = w.item(&item).claim.unwrap();
    assert_eq!((touched.nudged_at, touched.idle_check_ins, touched.active_at), (None, 0, Some(w.now)), "{touched:?}");
    assert_eq!((touched.thread, touched.epoch), (worker, first.epoch), "the same claim");
}

// ------------------------------- failed-turn reclaim: the hand-off grace

/// A worker of the workhorse claims a new item (the hub never starts it
/// again by itself), and its turn fails while it holds background work
/// that runs on past the failure: `(item, worker)`.
fn fails_holding_work(w: &mut World, project: &ProjectId, outcome: &OutcomeId, workhorse: &RoleId, title: &str) -> (ItemId, ThreadId) {
    let mut file = held_for(outcome, title, workhorse, &[], &[]);
    file.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), file);
    let worker = worker_claims(w, project, workhorse, &item);
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: worker.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let turn = thread_row(w, &worker).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some("overloaded".into()) })).unwrap();
    let row = thread_row(w, &worker);
    assert!(row.holds_work && matches!(row.state, ThreadState::Warm | ThreadState::Asleep), "the premise: failed, holding work: {row:?}");
    (item, worker)
}

/// Its background work ends: `settle_after_at` starts afresh from now.
fn work_ends(w: &mut World, worker: &ThreadId) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: worker.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    let row = thread_row(w, worker);
    assert!(!row.holds_work && row.settle_after_at == Some(w.now), "the premise: a fresh window from now: {row:?}");
}

fn reclaimed(events: &[Event]) -> Vec<String> {
    events_of(events, EventKind::ItemClaimReclaimed).iter().map(|e| e.row.id.clone()).collect()
}

/// N1(a): a failed turn whose background work outlived
/// `failed_reclaim_mins` is not taken back as dead the moment that work
/// ends (in the seconds before the turn it ends in starts): a three-minute
/// hand-off grace from `settle_after_at` holds the fast reclaim off. With
/// no new turn once it is over, the claim is taken back as `TimedOut` and
/// Hive told, as any dead claim.
#[test]
fn a_failed_claim_whose_work_just_ended_waits_out_the_hand_off_grace() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let (item, worker) = fails_holding_work(&mut w, &project, &outcome, &workhorse, "Deploy the router");
    // Past `failed_reclaim_mins` (30) while it holds work: never idle.
    w.pass(40 * MINUTE);
    assert!(reclaimed(&w.tick()).is_empty(), "holding work, it is not idle");
    work_ends(&mut w, &worker);
    // One minute, then two, into the grace: kept.
    for by in [MINUTE, MINUTE] {
        w.pass(by);
        assert!(reclaimed(&w.tick()).is_empty(), "inside the grace: taken back");
        assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(worker.clone()), "inside the grace");
    }
    // Three minutes after its work ended, no new turn: taken back.
    w.pass(MINUTE);
    let ticked = w.tick();
    assert_eq!(reclaimed(&ticked), [item.to_string()], "{:?}", ticked.iter().map(|e| e.kind).collect::<Vec<_>>());
    let it = w.item(&item);
    assert!(it.claim.is_none() && !it.auto_dispatch, "{it:?}");
    assert_eq!(it.past_claims.last().map(|p| (p.thread.clone(), p.ended_how)), Some((worker, ClaimEndReason::TimedOut)));
    let told = events_of(&ticked, EventKind::HiveTold);
    assert!(told.iter().any(|e| e.detail["why"].as_str().is_some_and(|why| why.contains("A dead claim was taken back") && why.contains(item.as_str()))), "{told:?}");
}

/// No regression for a genuinely dead claim: one whose thread never had a
/// fresh window, and one whose window started long before the failure,
/// are both taken back at `failed_reclaim_mins`, no grace.
#[test]
fn a_failed_claim_with_no_fresh_window_is_taken_back_at_once() {
    let mut w = World::new();
    let (project, _, outcome, workhorse) = launch(&mut w);
    let mut ids = Vec::new();
    for (title, earlier_work) in [("Never held work", false), ("Held work long before", true)] {
        let mut file = held_for(&outcome, title, &workhorse, &[], &[]);
        file.auto_dispatch = Some(false);
        let (item, _) = w.file(w.member(), file);
        let worker = worker_claims(&mut w, &project, &workhorse, &item);
        if earlier_work {
            w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: worker.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
            work_ends(&mut w, &worker);
        } else {
            assert_eq!(thread_row(&w, &worker).settle_after_at, None, "the premise: no window started");
        }
        ids.push((item, worker));
    }
    w.pass(10 * MINUTE);
    for (_, worker) in &ids {
        let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert_eq!(started.output, Output::Started);
        let turn = thread_row(&w, worker).turn;
        w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn, how: HowEnded::Failed, reason: Some("overloaded".into()) })).unwrap();
    }
    w.pass(29 * MINUTE);
    assert!(reclaimed(&w.tick()).is_empty(), "not yet");
    w.pass(MINUTE);
    let mut got = reclaimed(&w.tick());
    got.sort();
    let mut want: Vec<String> = ids.iter().map(|(item, _)| item.to_string()).collect();
    want.sort();
    assert_eq!(got, want, "both at `failed_reclaim_mins`");
}

/// A short custom `failed_reclaim_mins` caps the hand-off grace: at two
/// minutes, the claim is taken back two minutes after the work ended, not
/// three.
#[test]
fn a_short_failed_reclaim_caps_the_hand_off_grace() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    policy(&mut w, World::agent(&hive), json!({ "failed_reclaim_mins": 2 })).unwrap();
    assert_eq!(project_row(&w, &project).check_in_policy.failed_reclaim_mins(), 2);
    let (item, worker) = fails_holding_work(&mut w, &project, &outcome, &workhorse, "Rotate the keys");
    w.pass(10 * MINUTE);
    assert!(reclaimed(&w.tick()).is_empty(), "holding work, it is not idle");
    work_ends(&mut w, &worker);
    w.pass(MINUTE);
    assert!(reclaimed(&w.tick()).is_empty(), "a minute into a two-minute grace");
    w.pass(MINUTE);
    assert_eq!(reclaimed(&w.tick()), [item.to_string()], "the grace is the policy's two minutes, not three");
}
