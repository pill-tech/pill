//! CB-3D: four general runtime and digest improvements to how a project's
//! Hive hears of its work.
//!
//! - An ask about one of the project's own items is told as that item's
//!   (`ReactionScope::Item`): it folds into the hidden worker the item's
//!   other news (`item_stuck`) reached, never a second, project-wide
//!   check-in racing it. With no item named, a worker the hub dispatched
//!   on an item asks as that item's. An item the project's work does not
//!   see (owed behind a sealed wall) never names the worker told.
//! - The check-in digest names the project's own playbooks, with their
//!   steps, by name then id, capped; 0 B while it keeps none.
//! - `project.set_check_in_policy` says which lanes already hold more
//!   claims than a limit just set, counting for a Hive caller only what it
//!   sees; `done` otherwise, as before.
//! - An outcome split between coordinators says so (`[split]`) and each
//!   coordinator's state; one coordinator is said as before.
//! - CB-3F: `outcome.hand_over` names the open Hive threads it leaves on
//!   the outcome (its prior keeper, any linked to it) that the caller
//!   sees, never one across a sealed wall, and a discussion the member
//!   started only to the member; `done` when it leaves none.
//! - CB-4: a project's thread files an item naming no project, outcome or
//!   owing thread in its own project (a straddler refused as not there, a
//!   thread outside every project still names one); and stalled claims
//!   the idle sweep takes back fold into the project's check-in, never a
//!   cold worker per item racing it.
//! - CB-4 Step 4: an assistant conversation the member moved into a
//!   project files nothing in it left implicit; a hidden Hive check-in
//!   handed an outcome is told to start a fresh Hive thread; and the
//!   check-in digest says a compact `rules` wiki page whole on every
//!   check-in, 0 B otherwise.
//! - CB-4 Step 4b: the `rules` line is said whole or not at all: a digest
//!   with no room for it whole leaves it out (`wiki_read` then), never
//!   cutting it to `+N more` nor crushing the other sections for it.
//!
//! `itm_01MAAYSXQVYTHC4BT3ZRZ3ANR2` (`waves/active #39698`),
//! `itm_01MACF27F2YZ38KMP1HRJG04Y0` (`waves/active #44095`),
//! `itm_01MA9NKS819EZ0YMH9MDQAFJQC` (`waves/active #45813`).
//!
//! Run with `cargo test -p pill-record --test check_in cb3d_check_in_runtime::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInDigest, DigestRulesPage, ReadGate, DIGEST_MOST_BYTES, RULES_INLINE_MOST_BYTES};
use serde_json::{json, Value};

const LEASE: Millis = 6 * HOUR;
const OUTCOME_HAND_OVER_NOTE: &str = "Keeper updated; metadata only. Other open Hive threads on this outcome stay open; notify them (`thread_send`) or archive them (`thread_archive`) if they should stop.";
const OVER_LIMIT_NOTE: &str = "Lane limits block new starts only; active claims over a limit stay claimed until they finish or are reclaimed. Where excess claims are stalled or conflicting, reclaim them (`item_batch` `reclaim`) and sequence their restart (`wait_add`) now to clear the lane; let healthy unblocked claims finish.";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

/// The project's live hidden Hive workers.
fn hive_workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .collect()
}

fn item_scope(item: &ItemId) -> ReactionScope {
    ReactionScope::Item { item: item.clone() }
}

/// The one `hive.told` a change brought: the thread told, whether it
/// opened, the scope it was told in, and the row it was told of.
fn told_in(applied: &Applied) -> (ThreadId, bool, ReactionScope, RowRef) {
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    let detail = &told[0].detail;
    (
        detail["thread"].as_str().unwrap().parse().unwrap(),
        detail["opened"].as_bool().unwrap(),
        serde_json::from_value(detail["scope"].clone()).unwrap(),
        told[0].row.clone(),
    )
}

/// An item under `outcome` held for `role` in `lanes`, never started by
/// the hub on its own.
fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId, lanes: &[&str]) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file.lanes = lanes.iter().map(|l| (*l).to_owned()).collect();
    file
}

/// A text question `thread` raises for Hive, about `item` if named.
fn question(thread: &ThreadId, item: Option<&ItemId>, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        id: None,
        item: item.cloned(),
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
        kept_media: Vec::new(),
        project: None,
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
    assert_eq!(w.item(item).claim.map(|c| c.thread), Some(by.clone()), "the premise: claimed");
}

/// A sealed project, with its own Hive.
fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    w.hive(&project);
    project
}

fn move_to(w: &mut World, thread: &ThreadId, project: &ProjectId) {
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(project.clone()) }));
    assert_eq!(thread_row(w, thread).project.as_ref(), Some(project), "moved");
}

/// An open item in `thread`'s project that `thread` owes (so under no
/// outcome), held for any agent, in `lanes`.
fn owed_by(w: &mut World, thread: &ThreadId, title: &str, lanes: &[&str]) -> ItemId {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), title);
    file.outcome = None;
    file.thread = Some(thread.clone());
    file.holder = Some(Holder::Agent { role: None });
    file.auto_dispatch = Some(false);
    file.lanes = lanes.iter().map(|l| (*l).to_owned()).collect();
    let (item, _) = w.file(w.member(), file);
    assert_eq!(w.item(&item).thread.as_ref(), Some(thread), "the premise: {title} is owed by its thread");
    item
}

/// A project with an outcome, its workhorse and its Hive discussion.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId, ThreadId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, outcome, workhorse, hive)
}

/// The digest as `project.check_in_state` reads it for the member.
fn read(w: &World, project: &ProjectId) -> (CheckInDigest, String) {
    let (digest, text) = w.store.check_in_digest(project, w.now, None, Some(&ReadGate::open())).unwrap();
    assert!(text.len() <= DIGEST_MOST_BYTES, "{} bytes", text.len());
    (digest, text)
}

/// The digest's line of one section, its label taken off.
fn section<'a>(digest: &'a str, label: &str) -> Option<&'a str> {
    digest.lines().find_map(|l| l.strip_prefix(&format!("  {label}: ")))
}

// ------------------------------------------------------ item-scoped asks

/// A worker says its item is stuck, then asks Hive about it: the ask folds
/// into the one hidden worker the stuck item opened, in that item's scope,
/// never a second, project-wide check-in racing it.
#[test]
fn an_ask_about_a_stuck_item_folds_into_that_items_worker() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    // Filed by Hive itself: it knows, so nothing is told yet.
    let (photos, _) = w.file(World::agent(&hive), held_for(&outcome, "The photos", &workhorse, &[]));
    let worker = w.thread(Some(&project), "Worker");
    w.claim(&worker, &photos, HOUR).unwrap();

    let stuck = w.ok(World::agent(&worker), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: photos.clone(), reason: "No photographer".into(), epoch: None }));
    let (first, opened, scope, _) = told_in(&stuck);
    assert!(opened, "the stuck item opened its worker");
    assert_eq!(scope, item_scope(&photos));
    assert_eq!(thread_row(&w, &first).origin.hub_scope(), Some(&item_scope(&photos)));

    let asked = w.ok(World::agent(&worker), question(&worker, Some(&photos), "Which photographer?"));
    let (told, opened, scope, about) = told_in(&asked);
    assert_eq!((&told, opened), (&first, false), "folded into the item's worker");
    assert_eq!(scope, item_scope(&photos));
    assert_eq!((about.kind, about.id.as_str()), (RowKind::Item, photos.as_str()));
    assert_eq!(raised(&asked).for_hive.as_ref(), Some(&first), "the ask is that worker's to answer");
    assert_eq!(hive_workers(&w, &project).iter().map(|t| &t.id).collect::<Vec<_>>(), [&first], "one worker, no second");
    assert!(project_row(&w, &project).check_in.is_none(), "never the project's check-in");
}

/// A worker the hub dispatched on an item asks with no item named: it asks
/// as that item's (its origin's scope), not the project's.
#[test]
fn a_dispatched_workers_ask_with_no_item_is_its_items() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut file = held_for(&outcome, "Write the press release", &workhorse, &[]);
    file.auto_dispatch = None;
    let (item, _) = w.file(w.member(), file);
    let worker = w.item(&item).claim.map(|c| c.thread).expect("the hub dispatched a worker");
    assert!(thread_row(&w, &worker).origin.is_dispatched_worker(), "the premise: a worker the hub started");
    assert_eq!(thread_row(&w, &worker).origin.hub_scope(), Some(&item_scope(&item)));

    let asked = w.ok(World::agent(&worker), question(&worker, None, "Which quote goes last?"));
    let (told, opened, scope, about) = told_in(&asked);
    assert!(opened);
    assert_eq!(scope, item_scope(&item));
    assert_eq!((about.kind, about.id.as_str()), (RowKind::Item, item.as_str()));
    assert_eq!(thread_row(&w, &told).origin.hub_scope(), Some(&item_scope(&item)));
    assert!(project_row(&w, &project).check_in.is_none(), "never the project's check-in");
}

/// A dispatched worker whose item is no longer its own (reclaimed by
/// another thread, or dropped) asks with no item named: it asks as the
/// project's, never waking or opening that item's stale worker.
#[test]
fn a_dispatched_workers_ask_about_an_item_no_longer_its_own_is_the_projects() {
    for case in ["reclaimed", "dropped"] {
        let mut w = World::new();
        let (project, outcome, workhorse, _) = launch(&mut w);
        let mut file = held_for(&outcome, "Write the press release", &workhorse, &[]);
        file.auto_dispatch = None;
        let (item, _) = w.file(w.member(), file);
        let worker = w.item(&item).claim.map(|c| c.thread).expect("the hub dispatched a worker");
        assert_eq!(thread_row(&w, &worker).origin.hub_scope(), Some(&item_scope(&item)), "{case}: the premise");
        match case {
            "reclaimed" => {
                w.ok(World::agent(&worker), command("item.release", json!({ "item": item })));
                let other = w.thread_in(&project, &workhorse, "Other");
                w.claim(&other, &item, HOUR).unwrap();
                assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(other), "{case}: the premise");
            }
            _ => {
                w.ok(w.member(), command("item.drop", json!({ "item": item, "note": "No longer needed" })));
                assert!(!w.item(&item).state.owed(), "{case}: the premise");
            }
        }
        let before: Vec<ThreadId> = hive_workers(&w, &project).into_iter().filter(|t| t.origin.hub_scope() == Some(&item_scope(&item))).map(|t| t.id).collect();

        let asked = w.ok(World::agent(&worker), question(&worker, None, "Which quote goes last?"));
        let (told, _, scope, about) = told_in(&asked);
        assert_eq!(scope, ReactionScope::Project { project: project.clone() }, "{case}");
        assert_eq!((about.kind, about.id.as_str()), (RowKind::Thread, worker.as_str()), "{case}");
        assert!(!before.contains(&told), "{case}: never the item's stale worker");
        let after: Vec<ThreadId> = hive_workers(&w, &project).into_iter().filter(|t| t.origin.hub_scope() == Some(&item_scope(&item))).map(|t| t.id).collect();
        assert_eq!(after, before, "{case}: no worker opened for the item");
    }
}

/// A plain thread's ask about no item stays the project's, as before.
#[test]
fn an_ask_about_no_item_from_a_plain_thread_stays_the_projects() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Worker");
    let asked = w.ok(World::agent(&worker), question(&worker, None, "Which venue?"));
    let (_, _, scope, about) = told_in(&asked);
    assert_eq!(scope, ReactionScope::Project { project: project.clone() });
    assert_eq!((about.kind, about.id.as_str()), (RowKind::Thread, worker.as_str()));
}

/// An ask naming an item of the project owed behind a sealed wall never
/// names that item's worker. Filing the item before the wall may already
/// have opened a worker in its scope; no ask tells that one or opens
/// another. A thread naming the walled item is refused outright; the hub
/// raising it for that thread reaches `asked_item`'s wall
/// (`seen_by_project_work`) and is told as the thread's, the project's.
#[test]
fn an_ask_about_a_walled_item_never_names_its_scope() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let vault = sealed_project(&mut w, "Client A");
    let brief = w.discussion(&project, "Client brief");
    let walled = owed_by(&mut w, &brief, "Walled task", &[]);
    move_to(&mut w, &brief, &vault);
    assert_eq!(w.item(&walled).project.as_ref(), Some(&project), "the premise: still the project's");
    let worker = w.thread(Some(&project), "Worker");
    let walled_workers = |w: &World| -> Vec<ThreadId> {
        hive_workers(w, &project).into_iter().filter(|t| t.origin.hub_scope() == Some(&item_scope(&walled))).map(|t| t.id).collect()
    };
    let before = walled_workers(&w);

    // The thread itself: refused, nothing told.
    assert!(w.send(World::agent(&worker), question(&worker, Some(&walled), "What about that one?")).is_err(), "a thread naming a walled item is refused");
    assert_eq!(walled_workers(&w), before, "refused: no worker named for the walled item");

    // The hub for the thread: past the guard, to the wall in `asked_item`.
    let asked = w.hub(question(&worker, Some(&walled), "What about that one?")).expect("the hub raises it");
    let told = events_of(&asked.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", asked.events);
    assert_eq!(told[0].row.id, worker.as_str(), "told of the thread, never the walled item: {:?}", told[0]);
    assert_eq!(serde_json::from_value::<ReactionScope>(told[0].detail["scope"].clone()).unwrap(), ReactionScope::Project { project: project.clone() });
    let thread = told[0].detail["thread"].as_str().unwrap_or_default();
    assert!(before.iter().all(|t| t.as_str() != thread), "never the walled item's worker");
    assert_eq!(walled_workers(&w), before, "no worker named for the walled item");
}

// ------------------------------------------------------------- playbooks

fn playbook(w: &mut World, scope: Value, name: &str, steps: &[&str]) {
    let steps: Vec<Value> = steps.iter().map(|title| json!({ "title": title, "closes_on": { "kind": "manual" } })).collect();
    w.ok(w.member(), command("playbook.create", json!({ "scope": scope, "name": name, "steps": steps })));
}

/// With no playbook of its own (another project's aside), the digest says
/// nothing of playbooks, in words or JSON. With some, it names them by
/// name (case aside) then id, at most four, each with at most six steps.
#[test]
fn the_digest_names_the_projects_own_playbooks_and_is_silent_without_them() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let (digest, text) = read(&w, &project);
    assert!(digest.playbooks.is_empty() && digest.playbooks_count == 0, "{text}");
    assert!(!text.contains("Playbooks"), "{text}");
    // Its fields, not its words: the rules page the project is made with
    // is said whole and names `playbooks/`.
    let json = serde_json::to_value(&digest).unwrap();
    assert!(json.get("playbooks").is_none() && json.get("playbooks_count").is_none(), "{json}");

    let other = w.project("Other launch");
    playbook(&mut w, json!({ "kind": "project", "project": other }), "Their review", &["Look"]);
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.playbooks_count, 0, "another project's playbook is not ours: {text}");
    assert!(!text.contains("Playbooks"), "{text}");

    let ours = json!({ "kind": "project", "project": project });
    playbook(&mut w, ours.clone(), "gamma", &["Look"]);
    playbook(&mut w, ours.clone(), "beta", &["Ship"]);
    playbook(&mut w, ours.clone(), "Alpha", &["S1", "S2", "S3", "S4", "S5", "S6", "S7", "S8"]);
    playbook(&mut w, ours.clone(), "epsilon", &["Look"]);
    playbook(&mut w, ours, "Delta", &["Build", "Review"]);
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.playbooks_count, 5, "{text}");
    assert_eq!(digest.playbooks.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Alpha", "beta", "Delta", "epsilon"]);
    assert_eq!((digest.playbooks[0].steps.len(), digest.playbooks[0].more_steps), (6, 2));
    assert_eq!(
        section(&text, "Playbooks"),
        Some("Alpha (S1 -> S2 -> S3 -> S4 -> S5 -> S6 -> +2 more); beta (Ship); Delta (Build -> Review); epsilon (Look); +1 more"),
        "{text}"
    );
    // The same read twice says the same.
    assert_eq!(read(&w, &project).1, text);
}

/// Past the byte budget the Playbooks line, the longest, gives up whole
/// entries from its end, counted in its `+N more`, never cut mid-entry.
#[test]
fn the_playbooks_line_sheds_whole_entries_under_the_byte_budget() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let ours = json!({ "kind": "project", "project": project });
    let long: Vec<String> = (1..=6).map(|n| format!("Step {n} {}", "x".repeat(60))).collect();
    let steps: Vec<&str> = long.iter().map(String::as_str).collect();
    for name in ["Alpha", "Beta", "Delta", "Epsilon", "Gamma"] {
        playbook(&mut w, ours.clone(), name, &steps);
    }
    let (digest, text) = read(&w, &project);
    let full: Vec<&str> = section(&text, "Playbooks").expect("said").split("; ").collect();
    assert_eq!((full.len(), full[4]), (5, "+1 more"), "{full:?}");

    // The hub's own lines push it about 1 KB past the budget.
    let pad = "q".repeat(590);
    let n = (DIGEST_MOST_BYTES + 1_000).saturating_sub(text.len()) / 593 + 1;
    let lines: Vec<&str> = std::iter::repeat_n(pad.as_str(), n).collect();
    let shed = pill_record::with_hub_lines(&digest, &lines);
    assert!(shed.len() <= DIGEST_MOST_BYTES, "{} bytes", shed.len());
    let kept: Vec<&str> = section(&shed, "Playbooks").expect("the line stays").split("; ").collect();
    let (named, more) = kept.split_at(kept.len() - 1);
    assert!(named.len() < 4, "it gave some up: {kept:?}");
    assert_eq!(named, &full[..named.len()], "whole entries, in order");
    assert_eq!(more, [format!("+{} more", 5 - named.len()).as_str()]);
}

// --------------------------------------------------- lane-limit feedback

fn set_policy(w: &mut World, by: Actor, args: Value) -> Output {
    w.ok(by, command("project.set_check_in_policy", args)).output
}

fn as_member(w: &mut World, args: Value) -> Output {
    let by = w.member();
    set_policy(w, by, args)
}

/// Limits no lane is over, or no limits named, answer `done` as before; a
/// limit some lane already holds more claims than says so, with those
/// items by id, and that the claims stay.
#[test]
fn a_lane_limit_below_its_active_claims_is_said() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut hot = Vec::new();
    for n in 1..=3 {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Hot {n}"), &workhorse, &["hot"]));
        let worker = w.thread_in(&project, &workhorse, &format!("Worker {n}"));
        claim(&mut w, &worker, &item);
        hot.push(item);
    }
    hot.sort();

    assert_eq!(as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 3, "cold": 1 } })), Output::Done);
    assert_eq!(as_member(&mut w, json!({ "project": project, "nudge_idle_mins": 30 })), Output::Done, "no limits named");

    let said = as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 2, "cold": 1 } }));
    assert_eq!(
        said,
        Output::CheckInPolicy { over_limit_lanes: vec![OverLimitLane { lane: "hot".into(), active: 3, limit: 2, items: hot.clone() }], note: OVER_LIMIT_NOTE.into() }
    );
    assert_eq!(project_row(&w, &project).check_in_policy.lane_limits.get("hot"), Some(&2), "the limit is set all the same");
    for item in &hot {
        assert!(w.item(item).claim.is_some(), "{item} stays claimed");
    }
    // Its wire form.
    let json = serde_json::to_value(&said).unwrap();
    assert_eq!(json["kind"], "check_in_policy");
    assert_eq!(json["over_limit_lanes"][0]["lane"], "hot");
    // The note tells the caller what to do now (CB-3E): reclaim or
    // sequence excess claims that are stalled or conflicting, and let
    // healthy unblocked ones finish, the limit itself blocking new starts
    // only.
    let note = json["note"].as_str().unwrap();
    assert!(note.starts_with("Lane limits block new starts only;") && note.contains("stay claimed until they finish or are reclaimed."), "{note}");
    assert!(note.contains("Where excess claims are stalled or conflicting, reclaim them (`item_batch` `reclaim`) and sequence their restart (`wait_add`) now to clear the lane;"), "{note}");
    assert!(note.ends_with("let healthy unblocked claims finish."), "never an order to reclaim healthy work: {note}");
}

/// Lane feedback counts as the limit is enforced (`hub::lane_wip_full`):
/// a claimed item owed behind a sealed wall takes no room, so it is
/// neither counted nor named, for Hive and the member alike, and a lane
/// over its limit only by it answers `done`.
#[test]
fn lane_feedback_never_counts_a_walled_claim() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let vault = sealed_project(&mut w, "Client A");
    let brief = w.discussion(&project, "Client brief");
    let worker = w.thread_in(&project, &workhorse, "Worker");
    let (ours, _) = w.file(w.member(), held_for(&outcome, "Our hot task", &workhorse, &["hot"]));
    let walled = owed_by(&mut w, &brief, "Walled hot task", &["hot"]);
    claim(&mut w, &worker, &ours);
    claim(&mut w, &worker, &walled);
    move_to(&mut w, &brief, &vault);
    assert_eq!(w.item(&walled).project.as_ref(), Some(&project), "the premise: still the project's");

    // Hive sees one claim in the lane: a limit of one is not over.
    assert_eq!(set_policy(&mut w, World::agent(&hive), json!({ "project": project, "lane_limits": { "hot": 1 } })), Output::Done);

    // Nor the member: the walled claim takes no room in the lane.
    assert_eq!(as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 1 } })), Output::Done);

    // A second visible claim puts Hive over too: only ours is named.
    let (second, _) = w.file(w.member(), held_for(&outcome, "Our other hot task", &workhorse, &["hot"]));
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "lane_limits": { "hot": 5 } })));
    claim(&mut w, &worker, &second);
    let said = set_policy(&mut w, World::agent(&hive), json!({ "project": project, "lane_limits": { "hot": 1 } }));
    let mut seen = vec![ours.clone(), second.clone()];
    seen.sort();
    assert_eq!(
        said,
        Output::CheckInPolicy { over_limit_lanes: vec![OverLimitLane { lane: "hot".into(), active: 2, limit: 1, items: seen }], note: OVER_LIMIT_NOTE.into() }
    );
    assert!(!serde_json::to_string(&said).unwrap().contains(walled.as_str()), "the walled item is never named");
    // The member is told the same two, never the walled one.
    w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "lane_limits": { "hot": 5 } })));
    assert_eq!(as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 1 } })), said);
}

/// An over-limit lane counts every claim but names at most 16 of them, by
/// id.
#[test]
fn an_over_limit_lane_names_at_most_sixteen_items_by_id() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut items = Vec::new();
    for n in 1..=17 {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Hot {n}"), &workhorse, &["hot"]));
        let worker = w.thread(Some(&project), &format!("Worker {n}"));
        claim(&mut w, &worker, &item);
        items.push(item);
    }
    items.sort();
    let said = as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 1 } }));
    let Output::CheckInPolicy { over_limit_lanes, .. } = &said else { panic!("{said:?}") };
    assert_eq!(over_limit_lanes.len(), 1, "{said:?}");
    let lane = &over_limit_lanes[0];
    assert_eq!((lane.active, lane.limit, lane.items.len()), (17, 1, 16));
    assert_eq!(lane.items, &items[..16], "the first 16 by id");
}

/// A claim in two limited lanes counts in both; empty limits answer
/// `done`.
#[test]
fn a_claim_in_two_limited_lanes_counts_in_both() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let mut both = Vec::new();
    for n in 1..=2 {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("Hot and cold {n}"), &workhorse, &["hot", "cold"]));
        let worker = w.thread(Some(&project), &format!("Worker {n}"));
        claim(&mut w, &worker, &item);
        both.push(item);
    }
    both.sort();
    assert_eq!(as_member(&mut w, json!({ "project": project, "lane_limits": {} })), Output::Done, "no limits");
    let said = as_member(&mut w, json!({ "project": project, "lane_limits": { "hot": 1, "cold": 1 } }));
    let lane = |name: &str| OverLimitLane { lane: name.into(), active: 2, limit: 1, items: both.clone() };
    assert_eq!(said, Output::CheckInPolicy { over_limit_lanes: vec![lane("cold"), lane("hot")], note: OVER_LIMIT_NOTE.into() });
}

// ------------------------------------------------------- split outcomes

fn used(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Take this on".into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

fn link(w: &mut World, thread: &ThreadId, outcome: &OutcomeId) {
    w.ok(w.member(), Command::ThreadLink(ThreadLink { thread: thread.clone(), outcome: outcome.clone(), on: true }));
}

/// One coordinator is said exactly as before; a second makes the outcome
/// a split, said so, each coordinator with its state beside its keeper
/// mark.
#[test]
fn a_split_outcome_says_so_and_each_coordinators_state() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    w.file(w.member(), held_for(&outcome, "Draft the outline", &workhorse, &[]));
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let lead = w.thread_in(&project, &hive_role, "Lead");
    used(&mut w, &lead);
    link(&mut w, &lead, &outcome);
    w.ok(w.member(), Command::OutcomeHandOver(OutcomeHandOver { outcome: outcome.clone(), to: lead.clone(), why: "it leads".into() }));
    let (digest, text) = read(&w, &project);
    assert_eq!(section(&text, "Active outcomes"), Some(format!("The press kit `{outcome}` (coordinator: Lead `{lead}` [keeper]; 1 open)").as_str()), "{text}");
    // Not split: no state, in words or JSON (0 B grown).
    let said = digest.active_outcomes.iter().find(|o| o.id == outcome).expect("named");
    assert!(said.coordinators[0].state.is_none(), "{said:?}");
    let json = serde_json::to_string(&digest).unwrap();
    assert!(!json.contains("\"state\""), "{json}");

    let other = w.thread_in(&project, &hive_role, "Other");
    used(&mut w, &other);
    link(&mut w, &other, &outcome);
    let (digest, text) = read(&w, &project);
    let state = |t: &ThreadId| thread_row(&w, t).state;
    let said = digest.active_outcomes.iter().find(|o| o.id == outcome).expect("named");
    assert_eq!(said.coordinators.iter().map(|c| (c.thread.clone(), c.state)).collect::<Vec<_>>(), [(lead.clone(), Some(state(&lead))), (other.clone(), Some(state(&other)))]);
    assert_eq!(
        section(&text, "Active outcomes"),
        Some(format!("The press kit `{outcome}` (2 coordinators [split]: Lead `{lead}` [keeper, {}], Other `{other}` [{}]; 1 open)", state(&lead).as_str(), state(&other).as_str()).as_str()),
        "{text}"
    );
}

// ------------------------------------------------- superseded on handover

fn hand_over(w: &mut World, by: Actor, outcome: &OutcomeId, to: &ThreadId) -> Output {
    w.ok(by, Command::OutcomeHandOver(OutcomeHandOver { outcome: outcome.clone(), to: to.clone(), why: "It runs this now.".into() })).output
}

fn member_hands(w: &mut World, outcome: &OutcomeId, to: &ThreadId) -> Output {
    let member = w.member();
    hand_over(w, member, outcome, to)
}

fn archive(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: thread.clone() }));
    assert_eq!(thread_row(w, thread).state, ThreadState::Archived, "the premise: archived");
}

fn handed(from: Option<&ThreadId>, to: &ThreadId, superseded: &[&ThreadId]) -> Output {
    let mut superseded_threads: Vec<ThreadId> = superseded.iter().map(|t| (*t).clone()).collect();
    superseded_threads.sort();
    Output::OutcomeHandedOver { from: from.cloned(), to: to.clone(), superseded_threads, note: OUTCOME_HAND_OVER_NOTE.into() }
}

/// A hidden Hive worker of `project`, opened by an item gone stuck under
/// an outcome of its own (`Chores`), filed by `hive` so only the stuck
/// item tells it.
fn hidden_hive(w: &mut World, project: &ProjectId, workhorse: &RoleId, hive: &ThreadId) -> ThreadId {
    let chores = w.outcome(project, "Chores");
    let (item, _) = w.file(World::agent(hive), held_for(&chores, "Sweep up", workhorse, &[]));
    let worker = w.thread(Some(project), "Sweeper");
    w.claim(&worker, &item, HOUR).unwrap();
    let stuck = w.ok(World::agent(&worker), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item, reason: "No broom".into(), epoch: None }));
    let (told, _, _, _) = told_in(&stuck);
    assert!(thread_row(w, &told).origin.is_hidden_hub(), "the premise: a hidden Hive worker");
    told
}

/// A first keeper, with no other Hive thread on the outcome, answers
/// `done` as before.
#[test]
fn a_first_handover_with_no_other_hive_thread_on_the_outcome_answers_done() {
    let mut w = World::new();
    let (_, outcome, _, hive) = launch(&mut w);
    assert_eq!(member_hands(&mut w, &outcome, &hive), Output::Done);
    assert_eq!(w.store.find::<Outcome>(outcome.as_str()).unwrap().unwrap().keeper.as_ref(), Some(&hive), "kept all the same");
}

/// Handing over leaves the prior keeper and every Hive thread linked to
/// the outcome open: it names them, by id, with the prior keeper and the
/// note saying what to do with them.
#[test]
fn a_handover_names_the_prior_keeper_and_linked_hive_threads_it_leaves_open() {
    let mut w = World::new();
    let (project, outcome, _, _) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let lead = w.thread_in(&project, &hive_role, "Lead");
    let other = w.thread_in(&project, &hive_role, "Other");
    let next = w.thread_in(&project, &hive_role, "Next");
    assert_eq!(member_hands(&mut w, &outcome, &lead), Output::Done, "nothing else on it yet");
    link(&mut w, &other, &outcome);

    let said = member_hands(&mut w, &outcome, &next);
    assert_eq!(said, handed(Some(&lead), &next, &[&lead, &other]));
    assert_eq!(w.store.find::<Outcome>(outcome.as_str()).unwrap().unwrap().keeper.as_ref(), Some(&next), "the keeper moves");
    for t in [&lead, &other] {
        assert_ne!(thread_row(&w, t).state, ThreadState::Archived, "{t} stays open: handing over stops nothing");
    }
    // Its wire form.
    let json = serde_json::to_value(&said).unwrap();
    assert_eq!(json["kind"], "outcome_handed_over");
    assert_eq!(json["from"], lead.as_str());
    assert_eq!(json["to"], next.as_str());
    assert_eq!(json["note"], OUTCOME_HAND_OVER_NOTE);
    let back: Output = serde_json::from_value(json).unwrap();
    assert_eq!(back, said);
}

/// Only open, visible Hive threads on this outcome are named: never an
/// archived one, a hidden Hive worker, a non-Hive worker, a Hive thread
/// on another outcome, the thread handed to, or the caller itself.
#[test]
fn a_handover_names_no_archived_hidden_worker_elsewhere_target_or_caller_thread() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let website = w.outcome(&project, "The website");
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let hidden = hidden_hive(&mut w, &project, &workhorse, &hive);
    assert_eq!(member_hands(&mut w, &outcome, &hive), Output::Done);
    let linked = w.thread_in(&project, &hive_role, "Linked");
    let gone = w.thread_in(&project, &hive_role, "Gone");
    let worker = w.thread(Some(&project), "Worker");
    let elsewhere = w.thread_in(&project, &hive_role, "Elsewhere");
    let next = w.thread_in(&project, &hive_role, "Next");
    for t in [&linked, &gone, &worker, &next, &hidden] {
        if !thread_row(&w, t).outcomes.contains(&outcome) {
            link(&mut w, t, &outcome);
        }
    }
    link(&mut w, &elsewhere, &website);
    archive(&mut w, &gone);

    // The keeper hands it on: itself and `next` are left out, as is all
    // but the one open Hive thread linked to it.
    let said = hand_over(&mut w, World::agent(&hive), &outcome, &next);
    assert_eq!(said, handed(Some(&hive), &next, &[&linked]));
    let text = serde_json::to_string(&said).unwrap();
    for t in [&gone, &worker, &elsewhere, &hidden] {
        assert!(!text.contains(t.as_str()), "{t} named: {text}");
    }
}

/// At most 16 superseded threads are named, the first by id.
#[test]
fn a_handover_names_at_most_sixteen_superseded_threads_by_id() {
    let mut w = World::new();
    let (project, outcome, _, hive) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let mut linked = Vec::new();
    for n in 1..=17 {
        let t = w.thread_in(&project, &hive_role, &format!("Coordinator {n}"));
        link(&mut w, &t, &outcome);
        linked.push(t);
    }
    linked.sort();
    let Output::OutcomeHandedOver { from, superseded_threads, .. } = member_hands(&mut w, &outcome, &hive) else { panic!("superseded threads are named") };
    assert_eq!(from, None, "no prior keeper");
    assert_eq!(superseded_threads, &linked[..16]);
}

/// A Hive helper of `root` (started by the member, no role named) in
/// `project`: under a root across a sealed wall, it straddles.
fn helper_of(w: &mut World, root: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
    let mut create = new_thread(Some(project), title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A Hive thread linked to the outcome that the caller does not see (a
/// straddler, under a root across a sealed wall) is never named to it:
/// with nothing else left on it, the handover answers `done`. The member,
/// who sees it, is told of it.
#[test]
fn a_linked_hive_thread_across_a_wall_is_never_named() {
    let mut w = World::new();
    let launch_project = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client A");
    let launch_hive = w.hive(&launch_project);
    let talk = w.discussion(&launch_project, "The budget");
    let vault_worker = w.thread(Some(&vault), "Clause review");
    let straddler = helper_of(&mut w, &vault_worker, &launch_project, "Spring launch, from Client A");
    let flyers = w.outcome(&launch_project, "Flyers");
    assert_eq!(member_hands(&mut w, &flyers, &launch_hive), Output::Done);
    link(&mut w, &straddler, &flyers);

    let said = hand_over(&mut w, World::agent(&launch_hive), &flyers, &talk);
    assert_eq!(said, Output::Done, "the straddler is never named across the wall");
    assert!(!serde_json::to_string(&said).unwrap().contains(straddler.as_str()));

    // The member sees it: named beside the prior keeper.
    assert_eq!(member_hands(&mut w, &flyers, &launch_hive), handed(Some(&talk), &launch_hive, &[&talk, &straddler]));
}

/// The same wall for a straddler no member started (so the member-origin
/// rule never drops it first): a seat-started Hive thread's own Hive
/// helper, its root moved behind a sealed wall, is unseen by the keeper
/// and never named to it, while the member is told of it.
#[test]
fn an_agent_started_hive_helper_across_a_wall_is_never_named() {
    let mut w = World::new();
    let launch_project = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client A");
    let launch_hive = w.hive(&launch_project);
    let hive_role = w.project_role(&launch_project, ProjectRole::Hive);
    let talk = w.discussion(&launch_project, "The budget");
    let lead = w.thread_in(&launch_project, &hive_role, "Lead");
    let mut create = new_thread(Some(&launch_project), "Spring launch, from the lead");
    create.role = Some(hive_role.clone());
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&lead), Command::ThreadCreate(create)));
    let flyers = w.outcome(&launch_project, "Flyers");
    assert_eq!(member_hands(&mut w, &flyers, &launch_hive), Output::Done);
    link(&mut w, &helper, &flyers);
    move_to(&mut w, &lead, &vault);

    // The premise: no member started it, it is still the launch's, and the
    // keeper does not see it (it sees its own discussion).
    let row = thread_row(&w, &helper);
    assert!(!matches!(row.origin, ThreadOrigin::Member { .. }), "{:?}", row.origin);
    assert_eq!(row.project.as_ref(), Some(&launch_project));
    assert_ne!(row.state, ThreadState::Archived);
    let seen = w.store.sees_thread_ids(&World::agent(&launch_hive), &[helper.clone(), talk.clone()]).unwrap();
    assert!(!seen.contains(&helper) && seen.contains(&talk), "{seen:?}");

    let said = hand_over(&mut w, World::agent(&launch_hive), &flyers, &talk);
    assert_eq!(said, Output::Done, "the helper is never named across the wall");
    assert!(!serde_json::to_string(&said).unwrap().contains(helper.as_str()));

    // The member sees it: named beside the prior keeper.
    assert_eq!(member_hands(&mut w, &flyers, &launch_hive), handed(Some(&talk), &launch_hive, &[&talk, &helper]));
}

/// A world kept in a file, so a test can write a row as an older record
/// kept it, and the path to reach it with.
fn world_on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-cb3f-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), path)
}

/// Records `keeper` as `outcome`'s keeper behind the record's back, as an
/// older record kept it (archiving a keeper forgets it today).
fn kept_behind_its_back(path: &std::path::Path, outcome: &OutcomeId, keeper: &ThreadId) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let changed = raw
        .execute("UPDATE r_outcome SET body = json_set(body, '$.keeper', ?1) WHERE id = ?2", rusqlite::params![keeper.as_str(), outcome.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "the outcome is there to change");
}

/// A prior keeper the caller does not see is never named as `from`, even
/// beside superseded threads it does see: the project's hidden Hive
/// worker hands over an outcome an archived straddler last kept, and is
/// told of its linked Hive coordinator only. One it sees is named.
#[test]
fn a_prior_keeper_across_a_wall_is_never_named() {
    let (mut w, path) = world_on_disk("prior-keeper");
    let launch_project = w.project("Spring launch");
    let workhorse = w.project_role(&launch_project, ProjectRole::Workhorse);
    let hive_role = w.project_role(&launch_project, ProjectRole::Hive);
    let vault = sealed_project(&mut w, "Client A");
    let launch_hive = w.hive(&launch_project);
    let talk = w.discussion(&launch_project, "The budget");
    let vault_worker = w.thread(Some(&vault), "Clause review");
    let straddler = helper_of(&mut w, &vault_worker, &launch_project, "Spring launch, from Client A");
    let seen = w.thread_in(&launch_project, &hive_role, "Seen");
    let coordinator = w.thread_in(&launch_project, &hive_role, "Coordinator");
    let check_in = hidden_hive(&mut w, &launch_project, &workhorse, &launch_hive);
    let posters = w.outcome(&launch_project, "Posters");
    let banners = w.outcome(&launch_project, "Banners");
    for outcome in [&posters, &banners] {
        link(&mut w, &coordinator, outcome);
    }
    archive(&mut w, &straddler);
    archive(&mut w, &seen);
    kept_behind_its_back(&path, &posters, &straddler);
    kept_behind_its_back(&path, &banners, &seen);

    let said = hand_over(&mut w, World::agent(&check_in), &posters, &talk);
    assert_eq!(said, handed(None, &talk, &[&coordinator]), "the unseen prior keeper is left out");
    assert!(!serde_json::to_string(&said).unwrap().contains(straddler.as_str()));
    // A prior keeper it sees is named, archived or not.
    assert_eq!(hand_over(&mut w, World::agent(&check_in), &banners, &talk), handed(Some(&seen), &talk, &[&coordinator]));
}

/// A discussion the member started is theirs to settle: linked to the
/// outcome (by `thread.link`, as an accepted proposal links its
/// discussion), it is never named to a keeper or the hidden check-in
/// handing the outcome over, only to the member.
#[test]
fn a_members_own_discussion_is_named_only_to_the_member() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let talk = w.discussion(&project, "Regional cutover");
    assert!(matches!(thread_row(&w, &talk).origin, ThreadOrigin::Member { .. }), "the premise: the member's own");
    let keeper = w.thread_in(&project, &hive_role, "Keeper");
    let next = w.thread_in(&project, &hive_role, "Next");
    let third = w.thread_in(&project, &hive_role, "Third");
    let check_in = hidden_hive(&mut w, &project, &workhorse, &hive);
    link(&mut w, &talk, &outcome);

    // The member is told of their own discussion.
    assert_eq!(member_hands(&mut w, &outcome, &keeper), handed(None, &keeper, &[&talk]));
    // Its keeper is not: with nothing else left on it, `done`.
    assert_eq!(hand_over(&mut w, World::agent(&keeper), &outcome, &next), Output::Done);
    // Nor the hidden check-in: only the seat-started prior keeper.
    let said = hand_over(&mut w, World::agent(&check_in), &outcome, &third);
    assert_eq!(said, handed(Some(&next), &third, &[&next]));
    assert!(!serde_json::to_string(&said).unwrap().contains(talk.as_str()), "{said:?}");
    // The member, handing it back, is told of it again.
    assert_eq!(member_hands(&mut w, &outcome, &keeper), handed(Some(&third), &keeper, &[&third, &talk]));
    assert_ne!(thread_row(&w, &talk).state, ThreadState::Archived, "never archived");
}

// ------------------------------------- CB-4: an item filed in a thread's own project

/// An item filed with no project, outcome or owing thread.
fn bare_item(title: &str) -> ItemFile {
    let mut file = item_under(&"out_01JD0000000000000000000000".parse().unwrap(), title);
    file.outcome = None;
    file
}

/// A project's thread files an item naming no project, outcome or owing
/// thread: it is in that thread's own project, owed by no thread.
#[test]
fn a_project_threads_bare_item_is_filed_in_its_own_project() {
    let mut w = World::new();
    let (project, _, _, hive) = launch(&mut w);
    let worker = w.thread(Some(&project), "Worker");
    for (by, title) in [(&worker, "Fix the flaky upload"), (&hive, "Rotate the press photos")] {
        let (item, _) = w.file(World::agent(by), bare_item(title));
        let row = w.item(&item);
        assert_eq!(row.project.as_ref(), Some(&project), "{by}: filed in its own project");
        assert_eq!(row.outcome, None);
        assert_eq!(row.thread, None, "{by}: owed by no thread");
    }
}

/// A straddler (a project's thread under a root across a sealed wall)
/// files nothing in its project left implicit: refused as not there, the
/// wall kept.
#[test]
fn a_straddlers_bare_item_is_refused_as_not_found() {
    let mut w = World::new();
    let launch_project = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client A");
    w.hive(&launch_project);
    let vault_worker = w.thread(Some(&vault), "Clause review");
    let straddler = helper_of(&mut w, &vault_worker, &launch_project, "Spring launch, from Client A");
    assert_eq!(thread_row(&w, &straddler).project.as_ref(), Some(&launch_project), "the premise: in the launch");
    let before = w.store.all::<Item>().unwrap().len();
    let refused = w.refused(World::agent(&straddler), Command::ItemFile(bare_item("Leak it")));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Project && row.id == launch_project.as_str()), "{refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), before, "nothing filed");
}

/// A thread outside every project still names where its item goes.
#[test]
fn a_home_threads_bare_item_is_still_invalid() {
    let mut w = World::new();
    let errand = w.thread(None, "Errand");
    assert_eq!(thread_row(&w, &errand).project, None, "the premise: outside every project");
    let refused = w.refused(World::agent(&errand), Command::ItemFile(bare_item("Somewhere")));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    let refused = w.refused(w.member(), Command::ItemFile(bare_item("Somewhere")));
    assert!(matches!(refused, Rejected::Invalid { .. }), "the member names it too: {refused:?}");
}

// ------------------------------- CB-4: stalled claims fold into the project's check-in

fn reclaim_after_an_hour(w: &mut World, project: &ProjectId) {
    w.ok(
        w.member(),
        command(
            "project.set_check_in_policy",
            json!({ "project": project, "nudge_idle_mins": 0, "reclaim_idle_mins": 60, "reclaim_after_check_ins": 0, "failed_reclaim_mins": 15 }),
        ),
    );
}

/// The `hive.told` events a tick brought about stalled claims, by item.
fn told_stalled<'a>(events: &'a [Event], item: &ItemId) -> Vec<&'a Event> {
    events_of(events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.row.id == item.as_str() && e.detail["why"].as_str().is_some_and(|why| why.starts_with("A stalled claim was taken back")))
        .collect()
}

/// The project's live hidden Hive workers, by id.
fn worker_ids(w: &World, project: &ProjectId) -> Vec<ThreadId> {
    hive_workers(w, project).into_iter().map(|t| t.id).collect()
}

/// A claimed item the hub does not start, stalled: claimed by a fresh
/// worker, renewed for long, then left idle.
fn stalled_claim(w: &mut World, outcome: &OutcomeId, workhorse: &RoleId, project: &ProjectId, title: &str) -> ItemId {
    let (item, _) = w.file(w.member(), held_for(outcome, title, workhorse, &[]));
    let worker = w.thread(Some(project), &format!("{title} worker"));
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    item
}

/// Stalled claims the hub's idle sweep takes back are told to the
/// project's check-in, in the project's scope, never a cold worker per
/// item racing it: two taken back in one sweep fold into one check-in, and
/// one taken back later while that check-in is still open joins it.
/// `hive.told` still names each item.
#[test]
fn stalled_claims_fold_into_the_projects_check_in() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    reclaim_after_an_hour(&mut w, &project);
    let first = stalled_claim(&mut w, &outcome, &workhorse, &project, "Draft the release");
    let second = stalled_claim(&mut w, &outcome, &workhorse, &project, "Print the flyers");
    let before = worker_ids(&w, &project);
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 2, "the premise: both taken back");
    let mut threads = Vec::new();
    for item in [&first, &second] {
        let told = told_stalled(&ticked, item);
        assert_eq!(told.len(), 1, "{item}: {told:?}");
        assert_eq!(told[0].row.id, item.as_str(), "hive.told still names the item");
        assert_eq!(told[0].detail["scope"]["kind"], "project", "{:?}", told[0].detail);
        assert_eq!(told[0].detail["scope"]["project"], project.as_str());
        threads.push(told[0].detail["thread"].as_str().unwrap().parse::<ThreadId>().unwrap());
    }
    assert_eq!(threads[0], threads[1], "folded into one check-in");
    let check_in = threads[0].clone();
    assert_eq!(project_row(&w, &project).check_in.as_ref(), Some(&check_in), "the project's own check-in");
    let opened: Vec<ThreadId> = worker_ids(&w, &project).into_iter().filter(|id| !before.contains(id)).collect();
    assert!(opened.iter().all(|id| *id == check_in), "the sweep opens no worker but the project's check-in: {:?}; told: {:?}", opened.iter().map(|id| (id, thread_row(&w, id).origin)).collect::<Vec<_>>(), events_of(&ticked, EventKind::HiveTold));
    assert!(!matches!(thread_row(&w, &check_in).origin, ThreadOrigin::Hub { scope: Some(ReactionScope::Item { .. } | ReactionScope::Outcome { .. }), .. }), "{:?}", thread_row(&w, &check_in).origin);

    // Another stalls while that check-in is still open: it joins it.
    let third = stalled_claim(&mut w, &outcome, &workhorse, &project, "Book the venue");
    let before = worker_ids(&w, &project);
    w.pass(90 * MINUTE);
    let ticked = w.tick();
    let told = told_stalled(&ticked, &third);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].detail["scope"]["kind"], "project");
    assert_eq!(told[0].detail["thread"].as_str(), Some(check_in.as_str()), "the open check-in hears it");
    assert_eq!(told[0].detail["opened"], false, "never a second one opened");
    assert_eq!(project_row(&w, &project).check_in.as_ref(), Some(&check_in));
    let opened: Vec<ThreadId> = worker_ids(&w, &project).into_iter().filter(|id| !before.contains(id)).collect();
    assert!(opened.is_empty(), "no worker opened: {opened:?}");
}

// ------------------------------- CB-4 Step 4: bare filings, kept private or refused

/// A bare filing that names a Home thread as owing it stays out of every
/// project: the owing thread wins over the caller's own project.
#[test]
fn a_bare_item_owed_by_a_home_thread_stays_out_of_projects() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let errand = w.thread(None, "Errand");
    let worker = w.thread(Some(&project), "Worker");
    let member = w.member();
    for (by, title) in [(World::agent(&errand), "Book the courier"), (World::agent(&worker), "Pick up the prints"), (member, "Call the venue")] {
        let mut file = bare_item(title);
        file.thread = Some(errand.clone());
        file.holder = Some(Holder::Agent { role: None });
        file.auto_dispatch = Some(false);
        let (item, _) = w.file(by.clone(), file);
        let row = w.item(&item);
        assert_eq!(row.project, None, "{by:?}: out of every project");
        assert_eq!(row.thread.as_ref(), Some(&errand), "{by:?}: owed by the Home thread");
    }
}

/// A thread of an archived project files nothing there, its project left
/// implicit: refused as a conflict, nothing filed.
#[test]
fn a_bare_item_from_a_thread_of_an_archived_project_is_a_conflict() {
    let (mut w, path) = world_on_disk("archived-bare");
    let (project, _, _, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Worker");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw
        .execute("UPDATE r_project SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1", rusqlite::params![project.as_str()])
        .unwrap();
    assert_eq!(changed, 1);
    drop(raw);
    assert_eq!(project_row(&w, &project).state, ProjectState::Archived, "the premise: archived");
    assert_ne!(thread_row(&w, &worker).state, ThreadState::Archived, "the premise: its thread is still there");
    let before = w.store.all::<Item>().unwrap().len();
    let refused = w.refused(World::agent(&worker), Command::ItemFile(bare_item("Too late")));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("archived")), "{refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), before, "nothing filed");
}

/// The owner's assistant thread, made by his first message on his
/// assistant line (as `auto_settle` makes it).
fn owners_assistant(w: &mut World) -> ThreadId {
    const SENDBLUE: &str = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers {
            audience: Audience::Groups,
            addresses: ["phone", "email", "group_id"].iter().map(|k| (*k).to_owned()).collect(),
            voices: false,
            ..PluginOffers::default()
        },
    }))
    .unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "hi", 1)));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

/// One of the assistant's conversations the member moved into a project
/// is still held from work: its bare filing is never made the project's
/// work by default (it names `project` to file there), while a project's
/// own thread still files in its project.
#[test]
fn an_assistant_conversation_moved_into_a_project_files_nothing_there_by_default() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let mine = owners_assistant(&mut w);
    move_to(&mut w, &mine, &project);
    assert!(w.store.assistant_held_from_work().unwrap().contains(&mine), "the premise: held from work");
    let before = w.store.all::<Item>().unwrap().len();
    let refused = w.refused(World::agent(&mine), Command::ItemFile(bare_item("Private errand")));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), before, "nothing filed in the project");
    let worker = w.thread(Some(&project), "Worker");
    let (item, _) = w.file(World::agent(&worker), bare_item("Project work"));
    assert_eq!(w.item(&item).project.as_ref(), Some(&project), "a project's own thread still files there");
}

// ------------------------------- CB-4 Step 4: a hidden check-in keeps no outcome

/// Handing an outcome to a hidden Hive check-in is refused with what to do
/// instead: start a fresh Hive thread and hand it there.
#[test]
fn handing_an_outcome_to_a_hidden_check_in_says_to_start_a_fresh_hive_thread() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let hidden = hidden_hive(&mut w, &project, &workhorse, &hive);
    let member = w.member();
    let refused = w.refused(member, Command::OutcomeHandOver(OutcomeHandOver { outcome: outcome.clone(), to: hidden.clone(), why: "It runs this now.".into() }));
    match &refused {
        Rejected::Invalid { reason } => assert_eq!(reason, "a hidden Hive check-in keeps no outcome: start a fresh Hive thread with `thread_create` and hand it there"),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.store.find::<Outcome>(outcome.as_str()).unwrap().unwrap().keeper, None, "kept by none");
}

/// Hill-Climb #5a: a hidden check-in is in `threads_index` only once it
/// registers itself (the record never registers one), and is marked there
/// as what a handover refuses, so an agent picking a keeper from the index
/// can tell it apart. No other entry carries the key (0 B).
#[test]
fn the_index_marks_a_hidden_check_in_an_outcome_is_not_handed_to() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    let hidden = hidden_hive(&mut w, &project, &workhorse, &hive);
    let args: pill_proto::reads::ThreadsIndexArgs = serde_json::from_value(json!({ "project": project, "role": "hive" })).unwrap();
    let before = w.store.threads_index(&w.member(), &args, w.now).unwrap();
    assert!(before.threads.iter().all(|t| t.thread != hidden), "not registered by the record: {before:?}");
    for thread in [&hidden, &hive] {
        w.ok(World::agent(thread), command("thread.register", json!({ "title": "Coordinating", "short_desc": "Coordinating the press kit." })));
    }
    let index = w.store.threads_index(&w.member(), &args, w.now).unwrap();
    let marked = |id: &ThreadId| index.threads.iter().find(|t| &t.thread == id).unwrap_or_else(|| panic!("{id} is listed: {index:?}")).hidden_check_in;
    assert!(marked(&hidden), "{index:?}");
    assert!(!marked(&hive), "{index:?}");
    for entry in &index.threads {
        let said = serde_json::to_value(entry).unwrap();
        assert_eq!(said.get("hidden_check_in"), entry.hidden_check_in.then_some(&json!(true)), "{said}");
        // An entry from a hub that does not say it reads as unmarked.
        let mut old = said.clone();
        old.as_object_mut().unwrap().remove("hidden_check_in");
        assert!(!serde_json::from_value::<pill_proto::reads::IndexEntry>(old).unwrap().hidden_check_in);
    }
    // The marker says what the handover does: refused there, taken here.
    let member = w.member();
    let refused = w.refused(member, Command::OutcomeHandOver(OutcomeHandOver { outcome: outcome.clone(), to: hidden, why: "It runs this now.".into() }));
    assert!(matches!(&refused, Rejected::Invalid { reason } if reason.starts_with("a hidden Hive check-in keeps no outcome")), "{refused:?}");
    assert_eq!(member_hands(&mut w, &outcome, &hive), Output::Done);
}

// --------------------------- CB-4 Step 4: the rules page, said whole each time

/// The project's `rules` page as it stands.
fn rules_of(w: &World, project: &ProjectId) -> WikiPage {
    w.store.wiki_page_by_slug(project, "rules").unwrap().expect("every project has a rules page")
}

/// The member rewrites the project's `rules` page.
fn write_rules(w: &mut World, project: &ProjectId, body: &str) {
    let version = rules_of(w, project).version;
    let member = w.member();
    w.ok(
        member,
        Command::WikiWrite(WikiWrite { project: Some(project.clone()), slug: "rules".into(), body: body.into(), expected_version: Some(version), change_summary: "Rules changed".into(), ..Default::default() }),
    );
    assert_eq!(rules_of(w, project).version, version + 1, "the premise: written");
}

/// Marks a periodic check-in as opened now, behind the record's back: the
/// next digest counts what changed since this revision.
fn checked_in_at(path: &std::path::Path, project: &ProjectId, rev: Revision) {
    let raw = rusqlite::Connection::open(path).unwrap();
    let changed = raw.execute("UPDATE r_project SET body = json_set(body, '$.last_check_in_rev', ?1) WHERE id = ?2", rusqlite::params![rev.0 as i64, project.as_str()]).unwrap();
    assert_eq!(changed, 1);
}

const RULES_LABEL: &str = "  Rules (wiki `rules` v";

/// A project's first check-in is told its compact `rules` page whole, one
/// entry a line, so it never spends a turn on `wiki_read`.
#[test]
fn the_first_digest_says_a_compact_rules_page_whole() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    write_rules(&mut w, &project, "# Rules\n\n- Ship on Fridays only.\n\n- Never skip review.\n");
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page, Some(DigestRulesPage { version: 2, body: "# Rules\n\n- Ship on Fridays only.\n\n- Never skip review.".into() }));
    let line = text.lines().find(|line| line.starts_with(RULES_LABEL)).unwrap_or_else(|| panic!("{text}"));
    assert_eq!(line, "  Rules (wiki `rules` v2, loaded here; no `wiki_read` needed): # Rules; - Ship on Fridays only.; - Never skip review.");
    // The page the project is made with is said too.
    let mut fresh = World::new();
    let (other, _, _, _) = launch(&mut fresh);
    let seeded = rules_of(&fresh, &other);
    assert!(seeded.body.trim().len() <= RULES_INLINE_MOST_BYTES, "the premise: compact, {} B", seeded.body.len());
    let (digest, text) = read(&fresh, &other);
    assert_eq!(digest.rules_page.map(|page| page.body), Some(seeded.body.trim().to_owned()));
    assert!(text.contains("  Rules (wiki `rules` v1, loaded here; no `wiki_read` needed): # Rules; "), "{text}");
}

/// A repeat check-in, nothing written to the rules page since the last
/// one opened, is still told the compact page whole: a rule is never left
/// to memory. Past [`RULES_INLINE_MOST_BYTES`], empty or archived, the
/// page is left out on every check-in (0 B).
#[test]
fn a_repeat_digest_still_says_a_compact_rules_page_whole() {
    let (mut w, path) = world_on_disk("rules-repeat");
    let (project, _, _, _) = launch(&mut w);
    write_rules(&mut w, &project, "- Deploy only after review.");
    let page = rules_of(&w, &project);
    let whole = Some(DigestRulesPage { version: u64::from(page.version), body: "- Deploy only after review.".into() });
    let said = "  Rules (wiki `rules` v2, loaded here; no `wiki_read` needed): - Deploy only after review.";
    let (digest, first) = read(&w, &project);
    assert_eq!(digest.rules_page, whole);
    assert!(first.lines().any(|line| line == said), "{first}");
    // Checked in since the page was written: told it all the same.
    checked_in_at(&path, &project, page.rev);
    let (digest, text) = read(&w, &project);
    assert!(digest.delta.is_some(), "the premise: a repeat check-in");
    assert_eq!(digest.rules_page, whole);
    assert!(text.lines().any(|line| line == said), "{text}");
    assert!(w.store.check_in_digest_since(&project, Some(page.rev), w.now).unwrap().rules_page.is_some(), "since its revision too");

    // Past the limit: left out, on a repeat check-in too.
    write_rules(&mut w, &project, &"x".repeat(RULES_INLINE_MOST_BYTES + 1));
    checked_in_at(&path, &project, rules_of(&w, &project).rev);
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page, None);
    assert!(!text.contains("Rules (wiki"), "{text}");
    assert!(serde_json::to_value(&digest).unwrap().get("rules_page").is_none(), "0 B on the wire too");
    // Empty (whitespace alone), behind the record's back: left out.
    let raw = rusqlite::Connection::open(&path).unwrap();
    let changed = raw.execute("UPDATE r_wiki_page SET body = json_set(body, '$.body', ?1) WHERE id = ?2", rusqlite::params!["  \n\n ", page.id.as_str()]).unwrap();
    assert_eq!(changed, 1);
    assert!(rules_of(&w, &project).body.trim().is_empty(), "the premise: empty");
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page, None);
    assert!(!text.contains("Rules (wiki"), "{text}");
    // Compact again, then archived (which no command does to `rules`):
    // left out.
    write_rules(&mut w, &project, "- Deploy only after review.");
    assert!(read(&w, &project).0.rules_page.is_some(), "the premise: said while live");
    let changed = raw.execute("UPDATE r_wiki_page SET body = json_set(body, '$.archived', json('true')), archived = 1 WHERE id = ?1", [page.id.as_str()]).unwrap();
    assert_eq!(changed, 1);
    assert!(rules_of(&w, &project).archived, "the premise: archived");
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page, None);
    assert!(!text.contains("Rules (wiki"), "{text}");
}

/// A rules page past [`RULES_INLINE_MOST_BYTES`] is left to `wiki_read`,
/// even on a first digest; one at the limit is said whole.
#[test]
fn a_long_rules_page_is_left_out_and_one_at_the_limit_is_said_whole() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    let line = "- Every release names its owner, its rollback and its checks first.\n";
    let at_most: String = line.repeat(RULES_INLINE_MOST_BYTES / line.len());
    let over = format!("{at_most}{}", "x".repeat(RULES_INLINE_MOST_BYTES + 1 - at_most.trim().len()));
    assert!(over.trim().len() > RULES_INLINE_MOST_BYTES && at_most.trim().len() <= RULES_INLINE_MOST_BYTES);
    write_rules(&mut w, &project, &over);
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page, None, "past the limit");
    assert!(!text.contains("Rules (wiki"), "{text}");

    write_rules(&mut w, &project, &at_most);
    let (digest, text) = read(&w, &project);
    assert_eq!(digest.rules_page.map(|page| page.body), Some(at_most.trim().to_owned()));
    let said = text.lines().find(|line| line.starts_with(RULES_LABEL)).unwrap_or_else(|| panic!("{text}"));
    assert!(!said.contains(" more"), "whole: {said}");
}

/// The rules page the over-budget tests say: a gate heading and its
/// bullets, every line of it an entry.
const RULES_WITH_GATES: &str = "# Rules\n\n## Ask before\n\n- Deploying to production.\n- Spending money.\n- Deleting data.\n\n## How we work\n\n- Ship small, reviewed changes.\n- Never skip review.\n- Record every process gap.";

/// The rules line as a digest with room says it: every line of the page
/// whole, in order, no `+N more`.
fn rules_line_whole(version: u32) -> String {
    let entries: Vec<&str> = RULES_WITH_GATES.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
    format!("  Rules (wiki `rules` v{version}, loaded here; no `wiki_read` needed): {}", entries.join("; "))
}

/// CB-4 Step 4b (Review 2 P2-A): with room, every line of the rules page is
/// said intact; a digest genuinely past [`DIGEST_MOST_BYTES`] (playbooks
/// and a long backlog crowding it) leaves the rules line out whole (the
/// check-in reads `rules` with `wiki_read`): never cut to `+N more`, never a
/// gate of `## Ask before` lost, and within its cap.
#[test]
fn a_digest_past_its_cap_leaves_the_rules_line_out_whole() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    write_rules(&mut w, &project, RULES_WITH_GATES);
    let version = rules_of(&w, &project).version;
    let (digest, text) = read(&w, &project);
    assert!(digest.rules_page.is_some(), "{text}");
    let whole = rules_line_whole(version);
    assert!(text.lines().any(|line| line == whole), "every rule intact with room:\n{whole}\n{text}");
    for rule in RULES_WITH_GATES.lines().map(str::trim).filter(|line| !line.is_empty()) {
        assert!(text.contains(rule), "{rule}: {text}");
    }

    // Playbooks and a long backlog push the digest past its cap.
    let ours = json!({ "kind": "project", "project": project });
    let long: Vec<String> = (1..=6).map(|n| format!("Step {n} {}", "x".repeat(60))).collect();
    let steps: Vec<&str> = long.iter().map(String::as_str).collect();
    for name in ["Alpha", "Beta", "Delta", "Epsilon", "Gamma"] {
        playbook(&mut w, ours.clone(), name, &steps);
    }
    let mut holds = Vec::new();
    for n in 0..60 {
        let (item, _) = w.file(w.member(), held_for(&outcome, &format!("A long backlog item about the spring launch press kit, number {n}"), &workhorse, &[]));
        if n < 10 {
            let reason = format!("hold {n}: waits on the printer's paper stock, the photographer's final selects and the legal review of every quoted claim in the kit");
            holds.push(CheckInHoldInput { item, reason, recheck_condition: "once the printer, the photographer and legal have each confirmed in writing on the launch board".into(), release_item: None, remaining_check_ins: (), updated_at: () });
        }
    }
    w.ok(w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { project: Some(project.clone()), upsert_holds: Some(holds), ..Default::default() }));
    let (digest, text) = read(&w, &project);
    assert!(text.len() <= DIGEST_MOST_BYTES, "{} B", text.len());
    assert!(digest.rules_page.is_some(), "the page is compact: kept in the JSON");
    assert_eq!(digest.ledger.holds.len(), 10, "the premise: held");
    // Genuinely over: even without the rules line, a section gave up
    // entries to fit (the Held line, every hold said whole with room,
    // names fewer than its ten, the rest counted in `+N more`).
    let held: Vec<&str> = section(&text, "Held").expect("the line stays").split("; until").collect();
    let named = held.len() - 1;
    assert!(named < 10 && text.lines().any(|line| line.starts_with("  Held: ") && line.ends_with(&format!("+{} more", 10 - named))), "the rest alone is past the cap: {named} named\n{text}");
    assert!(!text.contains("Rules (wiki"), "left out whole: {text}");
    assert!(!text.contains("## Ask before") && !text.contains("Deploying to production."), "no gate said cut: {text}");
}

/// A digest the rules line alone would push past its cap leaves it out,
/// and every other section is said exactly as it was with room: none is
/// crushed to make room for it.
#[test]
fn the_rules_line_never_crushes_other_sections_to_fit() {
    let mut w = World::new();
    let (project, _, _, _) = launch(&mut w);
    write_rules(&mut w, &project, RULES_WITH_GATES);
    let whole = rules_line_whole(rules_of(&w, &project).version);
    let (digest, text) = read(&w, &project);
    assert!(text.lines().any(|line| line == whole), "{text}");
    // The hub's own lines take all but half the rules line's room.
    let rules_room = 1 + whole.len();
    let rest = text.len() - rules_room;
    let take = DIGEST_MOST_BYTES - rest - rules_room / 2;
    // Each hub line costs its words, its two-space indent and its newline.
    let pad = "q".repeat(590);
    let mut lines: Vec<String> = std::iter::repeat_n(pad.clone(), take / 593).collect();
    let left = take % 593;
    if left > 3 {
        lines.push("r".repeat(left - 3));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let said = pill_record::with_hub_lines(&digest, &lines);
    assert!(said.len() <= DIGEST_MOST_BYTES, "{} B", said.len());
    assert!(!said.contains("Rules (wiki") && !said.contains("## Ask before"), "left out whole: {said}");
    let sections: Vec<&str> = text.lines().filter(|line| *line != whole).collect();
    assert_eq!(said.lines().take(sections.len()).collect::<Vec<_>>(), sections, "every other section as it was:\n{said}");
    // With room for it, the same hub lines a little shorter keep it whole.
    let shorter: Vec<&str> = lines.iter().map(|line| &line[..line.len().saturating_sub(rules_room)]).collect();
    let roomy = pill_record::with_hub_lines(&digest, &shorter);
    assert!(roomy.lines().any(|line| line == whole), "{roomy}");
}
