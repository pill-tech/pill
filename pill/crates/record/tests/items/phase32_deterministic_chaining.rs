//! Phase 3.2: the hub moves work on by rule, with no Hive turn, wherever
//! the record already says what happens next.
//!
//! - A hold an item's close releases (`Releases::Item`) lets what it held
//!   start at once, and Hive is not told of the close as well.
//! - A check-in hold ended by an item's close (`release_item`) leaves the
//!   ledger at once, and its item is shown again (or started) right away;
//!   one across a wall is refused as a ghost is.
//! - A stalled claim the hub takes back is started again by the hub when
//!   it may, and Hive hears of it only when it is not; a dead claim is
//!   never started again and always told.
//! - A close carries a `result` and `tags`; a wait on an item may ask them
//!   of it (`when`), and say what a skip means (`on_skip`): a gate's
//!   optional steps are skipped by rule, and a join goes on once each
//!   branch is done or skipped.
//!
//! Run with `cargo test -p pill-record --test items phase32_deterministic_chaining::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";

// ----------------------------------------------------------------- setup

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

/// A project with an outcome, its Hive, its workhorse, and a reviewer, a
/// QA role and a merge role of its own.
struct Launch {
    project: ProjectId,
    outcome: OutcomeId,
    hive: ThreadId,
    workhorse: RoleId,
    reviewer: RoleId,
    qa: RoleId,
    merger: RoleId,
}

fn launch(w: &mut World) -> Launch {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    let scope = Scope::Project { project: project.clone() };
    let reviewer = w.role("Reviewer", |r| r.scope = scope.clone());
    let qa = w.role("Visual QA", |r| r.scope = scope.clone());
    let merger = w.role("Merger", |r| r.scope = scope);
    Launch { project, outcome, hive, workhorse, reviewer, qa, merger }
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId, auto: bool) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(auto);
    file
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A worker the hub started takes a turn on its item and renews its claim
/// for long (the hub's own lease is short, and would lapse before the idle
/// sweep takes it back), then goes quiet.
fn works_then_stalls(w: &mut World, worker: &ThreadId, item: &ItemId) {
    take_a_turn(w, worker, HowEnded::Completed);
    w.ok(World::agent(worker), Command::ItemRenew(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
}

/// Starts a thread's turn, hands it what waits in its queue, and ends it.
fn take_a_turn(w: &mut World, thread: &ThreadId, how: HowEnded) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    let turn = thread_row(w, thread).turn;
    let reason = (how == HowEnded::Failed).then(|| "the provider is down".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap();
}

/// A close by hand, with a result and tags.
fn close_with(item: &ItemId, note: &str, result: Option<&str>, tags: &[&str]) -> Command {
    Command::ItemClose(ItemClose {
        retention_sources: Default::default(),
        item: item.clone(),
        proof: ProofOf::Manual { note: note.into() },
        version: None,
        epoch: None,
        result: result.map(str::to_owned),
        tags: tags.iter().map(|t| t.to_string()).collect(),
    })
}

/// A worker closes the item it holds, a while after the last close (so no
/// burst of closes opens a micro check-in).
fn worker_closes(w: &mut World, worker: &ThreadId, item: &ItemId, note: &str, result: Option<&str>, tags: &[&str]) -> Applied {
    w.pass(CLOSE_BURST_GAP);
    w.ok(World::agent(worker), close_with(item, note, result, tags))
}

const CLOSE_BURST_GAP: Millis = 6 * MINUTE;

/// The change started no Hive turn: no Hive told, no hidden worker made.
fn no_hive_turn(applied: &Applied) {
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "Hive was told: {:?}", events_of(&applied.events, EventKind::HiveTold));
    for made in events_of(&applied.events, EventKind::ThreadCreated) {
        assert_ne!(made.detail["hidden"], true, "a hidden Hive worker was opened: {made:?}");
    }
}

/// What Hive was told about `item` among `events`.
fn told_about<'a>(events: &'a [Event], item: &ItemId) -> Vec<&'a Event> {
    events_of(events, EventKind::HiveTold).into_iter().filter(|e| e.row.id == item.as_str()).collect()
}

/// The worker a change started on `item`, if it started one.
fn dispatched(events: &[Event], item: &ItemId) -> Option<ThreadId> {
    let found: Vec<&Event> = events_of(events, EventKind::ItemDispatched).into_iter().filter(|e| e.row.id == item.as_str()).collect();
    assert!(found.len() <= 1, "dispatched more than once: {found:?}");
    found.first().map(|e| e.detail["thread"].as_str().unwrap().parse().unwrap())
}

fn dispatched_in(applied: &Applied, item: &ItemId) -> ThreadId {
    dispatched(&applied.events, item).unwrap_or_else(|| panic!("{item} was not started: {:?}", applied.events.iter().map(|e| e.kind).collect::<Vec<_>>()))
}

/// The first message the hub queued for a worker it started.
fn handoff(w: &World, thread: &ThreadId) -> String {
    let row = thread_row(w, thread);
    row.queued
        .iter()
        .find(|m| m.id.starts_with("dispatch:"))
        .map(|m| m.text.clone())
        .unwrap_or_else(|| panic!("no hand-off queued for {thread}: {:?}", row.queued))
}

fn skipped(w: &World, item: &ItemId) -> bool {
    let row = w.item(item);
    row.state == ItemState::Dropped && row.drop_note.as_deref().is_some_and(|n| n.starts_with("skipped: "))
}

fn skipped_in(applied: &Applied, item: &ItemId) -> bool {
    events_of(&applied.events, EventKind::ItemDropped).iter().any(|e| e.row.id == item.as_str() && e.detail["skipped"] == true)
}

/// Every message queued for any of the project's threads, joined.
fn all_told(w: &World, project: &ProjectId) -> String {
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project))
        .flat_map(|t| t.queued.into_iter().map(|m| m.text))
        .collect::<Vec<_>>()
        .join("\n")
}

fn ledger(by_project: Option<&ProjectId>, item: &ItemId, release: Option<&ItemId>) -> Command {
    Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
        project: by_project.cloned(),
        upsert_holds: Some(vec![CheckInHoldInput {
            item: item.clone(),
            reason: "Waits for the venue".into(),
            recheck_condition: "The venue item closes".into(),
            release_item: release.cloned(),
            remaining_check_ins: (),
            updated_at: (),
        }]),
        ..Default::default()
    })
}

// ------------------------------------------- Pillar A: holds released by a close

/// An item parked behind a hold its blocker's close releases starts the
/// moment the blocker closes, by the hub, and Hive hears of neither.
#[test]
fn a_hold_released_by_a_close_starts_what_it_held_with_no_hive_turn() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (blocker, _) = w.file(w.member(), item_under(&l.outcome, "Book the venue"));
    let (next, _) = w.file(w.member(), item_under(&l.outcome, "Print the invites"));
    w.ok(
        w.member(),
        Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "Until the venue is booked".into(), releases: Releases::Item { item: blocker.clone() }, items: vec![next.clone()] }),
    );
    let handed = w.ok(
        w.member(),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), item: next.clone(), holder: Holder::Agent { role: Some(l.workhorse.clone()) }, note: None, epoch: None, auto_dispatch: Some(true), target: None, clear_target: false, handoff: None, handoff_post: None }),
    );
    assert_eq!(dispatched(&handed.events, &next), None, "it waits on the hold");

    let closed = w.close(&blocker, "Booked for May 3");
    no_hive_turn(&closed);
    let worker = dispatched_in(&closed, &next);
    assert_eq!(w.item(&next).claim.map(|c| c.thread), Some(worker));
    let wait = w.item(&next).waits_on.into_iter().find(|w| matches!(w.on, WaitOn::Hold { .. })).unwrap();
    assert_eq!(wait.resolved.map(|r| r.how).as_deref(), Some("released"));
}

/// A join waiting on two items hears nothing as the first closes (both
/// waits are the record's to end), and starts by rule as the second does.
#[test]
fn a_join_wakes_nobody_as_its_waits_resolve_one_by_one() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (a, _) = w.file(w.member(), item_under(&l.outcome, "Copy"));
    let (b, _) = w.file(w.member(), item_under(&l.outcome, "Photos"));
    let mut join = held_for(&l.outcome, "Lay out", &l.workhorse, true);
    join.waits_on = vec![waits_on_item(&a), waits_on_item(&b)];
    let (join, _) = w.file(w.member(), join);
    w.pass(CLOSE_BURST_GAP);
    let first = w.close(&a, "Written");
    no_hive_turn(&first);
    assert_eq!(dispatched(&first.events, &join), None);
    w.pass(CLOSE_BURST_GAP);
    let second = w.close(&b, "Shot");
    no_hive_turn(&second);
    dispatched_in(&second, &join);
}

// --------------------------------------- Pillar A: check-in holds ended by a close

/// A check-in hold with `release_item` ends as that item closes: the ledger
/// lets it go at once, and the held item, Hive's to place, is shown to Hive
/// right away rather than at the next periodic check-in.
#[test]
fn a_check_in_hold_ends_as_its_release_item_closes() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (blocker, _) = w.file(w.member(), item_under(&l.outcome, "Book the venue"));
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Print the invites", &l.workhorse, false));
    let (other, _) = w.file(w.member(), held_for(&l.outcome, "Order the flowers", &l.workhorse, false));
    w.ok(World::agent(&l.hive), ledger(None, &held, Some(&blocker)));
    w.ok(World::agent(&l.hive), ledger(None, &other, None));
    let holds = project_row(&w, &l.project).check_in_ledger.holds;
    assert_eq!(holds.iter().find(|h| h.item == held).and_then(|h| h.release_item.clone()), Some(blocker.clone()));

    // Renewed in new words with no `release_item`: the one set stays.
    w.ok(
        World::agent(&l.hive),
        Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
            upsert_holds: Some(vec![CheckInHoldInput { item: held.clone(), reason: "Waits for the venue, still".into(), recheck_condition: "The venue item closes".into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
            ..Default::default()
        }),
    );
    let holds = project_row(&w, &l.project).check_in_ledger.holds;
    assert_eq!(holds.iter().find(|h| h.item == held).and_then(|h| h.release_item.clone()), Some(blocker.clone()));

    let closed = w.close(&blocker, "Booked");
    let set = events_of(&closed.events, EventKind::ProjectCheckInLedgerSet);
    assert_eq!(set.len(), 1, "{set:?}");
    assert_eq!(set[0].detail["released_by"], blocker.as_str());
    let row = project_row(&w, &l.project);
    assert_eq!(row.check_in_ledger.holds.iter().map(|h| h.item.clone()).collect::<Vec<_>>(), vec![other.clone()], "only the hold it ends goes");
    assert!(!row.check_in_shown.contains(&held));
    assert!(all_told(&w, &l.project).contains(&format!("Hold ended as `{blocker}` closed: Print the invites (`{held}`)")), "{}", all_told(&w, &l.project));

    // A hold on an item that closes itself goes with it.
    w.pass(CLOSE_BURST_GAP);
    w.close(&other, "Ordered");
    assert!(project_row(&w, &l.project).check_in_ledger.holds.is_empty());
}

/// A drop ends no hold its `release_item` names: only a close does.
#[test]
fn a_dropped_release_item_ends_no_check_in_hold() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (blocker, _) = w.file(w.member(), item_under(&l.outcome, "Book the venue"));
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Print the invites", &l.workhorse, false));
    w.ok(w.member(), ledger(Some(&l.project), &held, Some(&blocker)));
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: blocker.clone(), note: "No venue this year".into() }));
    assert_eq!(project_row(&w, &l.project).check_in_ledger.holds.len(), 1);
}

/// A `release_item` a Hive does not see (across a sealed wall) is refused
/// word for word as one that is not there; one of another project it sees,
/// the held item itself, or one already closed, is refused in words.
#[test]
fn a_release_item_across_a_wall_is_refused_as_a_ghost() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Print the invites", &l.workhorse, false));
    let vault = w.project("Vault");
    let vault_outcome = w.outcome(&vault, "Secrets");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Sealed".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    let (sealed, _) = w.file(w.member(), item_under(&vault_outcome, "Rotate the keys"));

    let ghost: ItemId = GHOST_ITEM.parse().unwrap();
    let as_ghost = w.refused(World::agent(&l.hive), ledger(None, &held, Some(&ghost)));
    let as_sealed = w.refused(World::agent(&l.hive), ledger(None, &held, Some(&sealed)));
    assert!(matches!(&as_ghost, Rejected::NotFound { row } if row.id == GHOST_ITEM), "{as_ghost:?}");
    assert!(matches!(&as_sealed, Rejected::NotFound { row } if row.id == sealed.as_str()), "{as_sealed:?}");
    assert!(!format!("{as_sealed:?}").contains("Rotate"), "nothing of it is told: {as_sealed:?}");

    let elsewhere = w.project("Summer launch");
    let elsewhere_outcome = w.outcome(&elsewhere, "The site");
    let (theirs, _) = w.file(w.member(), item_under(&elsewhere_outcome, "Launch the site"));
    assert!(matches!(w.refused(w.member(), ledger(Some(&l.project), &held, Some(&theirs))), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), ledger(Some(&l.project), &held, Some(&held))), Rejected::Invalid { .. }));
    let (done, _) = w.file(w.member(), item_under(&l.outcome, "Already done"));
    w.close(&done, "Done");
    assert!(matches!(w.refused(w.member(), ledger(Some(&l.project), &held, Some(&done))), Rejected::Invalid { .. }));
    assert!(project_row(&w, &l.project).check_in_ledger.holds.is_empty(), "nothing was held");
}

// ---------------------------------------------- Pillar A: stalled claims taken back

fn reclaim_after_an_hour(w: &mut World, project: &ProjectId) {
    w.ok(
        w.member(),
        command(
            "project.set_check_in_policy",
            json!({ "project": project, "nudge_idle_mins": 0, "reclaim_idle_mins": 60, "reclaim_after_check_ins": 0, "failed_reclaim_mins": 15 }),
        ),
    );
}

/// A stalled claim on an item the hub may start is taken back and started
/// again at once, by a fresh worker, with no Hive told; past the hub's
/// most starts, the next one taken back is told to Hive.
#[test]
fn a_stalled_claim_is_started_again_by_the_hub_and_told_only_past_its_starts() {
    let mut w = World::new();
    let l = launch(&mut w);
    reclaim_after_an_hour(&mut w, &l.project);
    let filed = w.ok(w.member(), Command::ItemFile(held_for(&l.outcome, "Draft the release", &l.workhorse, true)));
    let item: ItemId = match &filed.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("{other:?}"),
    };
    let mut worker = dispatched_in(&filed, &item);
    for start in 2..=MAX_AUTO_DISPATCHES {
        works_then_stalls(&mut w, &worker, &item);
        w.pass(2 * HOUR);
        let ticked = w.tick();
        assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).iter().filter(|e| e.row.id == item.as_str()).count(), 1);
        assert!(told_about(&ticked, &item).is_empty(), "start {start}: Hive is not told: {:?}", told_about(&ticked, &item));
        let next = dispatched(&ticked, &item).unwrap_or_else(|| panic!("start {start}: started again"));
        assert_ne!(next, worker, "a fresh worker");
        assert_eq!(w.item(&item).auto_dispatches, start);
        worker = next;
    }
    works_then_stalls(&mut w, &worker, &item);
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert_eq!(dispatched(&ticked, &item), None, "past its starts");
    let told = told_about(&ticked, &item);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].detail["why"].as_str().unwrap().starts_with("A stalled claim was taken back: Draft the release"), "{told:?}");
}

/// A stalled claim on an item the hub does not start is taken back and
/// told to Hive, as before.
#[test]
fn a_stalled_claim_the_hub_does_not_start_is_told_to_hive() {
    let mut w = World::new();
    let l = launch(&mut w);
    reclaim_after_an_hour(&mut w, &l.project);
    let (item, _) = w.file(w.member(), held_for(&l.outcome, "Slow task", &l.workhorse, false));
    let worker = w.thread_in(&l.project, &l.workhorse, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    w.pass(2 * HOUR);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemClaimReclaimed).len(), 1);
    assert_eq!(dispatched(&ticked, &item), None);
    assert_eq!(told_about(&ticked, &item).len(), 1);
    assert!(!w.item(&item).auto_dispatch);
}

/// A dead claim (its thread's last turn failed) is never started again,
/// however the item stands, and Hive is told.
#[test]
fn a_dead_claim_is_never_started_again() {
    let mut w = World::new();
    let l = launch(&mut w);
    reclaim_after_an_hour(&mut w, &l.project);
    let filed = w.ok(w.member(), Command::ItemFile(held_for(&l.outcome, "Draft the release", &l.workhorse, true)));
    let item: ItemId = match &filed.output {
        Output::Filed { item, .. } => item.clone(),
        other => panic!("{other:?}"),
    };
    let worker = dispatched_in(&filed, &item);
    take_a_turn(&mut w, &worker, HowEnded::Failed);
    w.pass(20 * MINUTE);
    let ticked = w.tick();
    let reclaimed = events_of(&ticked, EventKind::ItemClaimReclaimed);
    assert_eq!(reclaimed.len(), 1);
    assert!(reclaimed[0].detail.get("failed_ms").is_some());
    assert_eq!(dispatched(&ticked, &item), None);
    assert!(!w.item(&item).auto_dispatch);
    assert!(events_of(&ticked, EventKind::HiveTold).iter().any(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with("A dead claim was taken back"))));
}

// ------------------------------------------- Pillar B: conditional gate chaining

/// Gate steps, by place: 0 Implement; 1 Review 1 (after 0); 2 Visual QA
/// (after 0, only when it is tagged `ui`); 3 Fix (after 1, only when it
/// asked for changes); 4 Review 2 (after 3, skipped with it); 5 Merge
/// (after 1 to 4, a skipped branch counting as done).
fn gate_steps(l: &Launch) -> Vec<PlaybookStep> {
    let step = |title: &str, role: &RoleId| PlaybookStep {
        title: title.into(),
        role: Some(role.clone()),
        closes_on: ClosesOn::Manual,
        gate: Vec::new(),
        loops: false,
        waits_on: None,
        max_runs: None,
        side_by_side: Vec::new(),
        auto_dispatch: true,
        wait_rules: Vec::new(),
    };
    let rule = |step: usize, when: Option<WaitCondition>, on_skip: OnSkip| PlaybookWaitRule { step, when, on_skip };
    let tagged = |tag: &str| WaitCondition { has_tags: vec![tag.into()], ..Default::default() };
    let result = |r: &str| WaitCondition { result_in: vec![r.into()], ..Default::default() };
    vec![
        PlaybookStep { waits_on: Some(Vec::new()), ..step("Implement", &l.workhorse) },
        step("Review 1", &l.reviewer),
        PlaybookStep { wait_rules: vec![rule(0, Some(tagged("ui")), OnSkip::Satisfy)], ..step("Visual QA", &l.qa) },
        PlaybookStep { wait_rules: vec![rule(1, Some(result("changes_requested")), OnSkip::Satisfy)], ..step("Fix", &l.workhorse) },
        PlaybookStep { wait_rules: vec![rule(3, None, OnSkip::CascadeSkip)], ..step("Review 2", &l.reviewer) },
        PlaybookStep { waits_on: Some(vec![1, 2, 3, 4]), ..step("Merge", &l.merger) },
    ]
}

/// The gate playbook made and filed (as another round, `repeat`) under the
/// outcome: its steps' items, in order.
fn file_gate(w: &mut World, l: &Launch) -> (PlaybookId, Vec<ItemId>, Applied) {
    let book: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate {
            id: None,
            scope: Scope::Project { project: l.project.clone() },
            name: "Gate".into(),
            guidance: "Review every diff; QA every UI change.".into(),
            steps: gate_steps(l),
        }),
    ));
    let filed = w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook: book.clone(), outcome: l.outcome.clone(), title: "Login".into(), repeat: true }));
    no_hive_turn(&filed);
    let filed_event = &events_of(&filed.events, EventKind::PlaybookFiled)[0];
    assert_eq!(filed_event.detail["repeat"], true);
    let steps: Vec<ItemId> = serde_json::from_value(filed_event.detail["items"].clone()).unwrap();
    assert_eq!(steps.len(), 6);
    (book, steps, filed)
}

/// The wait rules reach the items: Visual QA waits only on Implement, with
/// its condition; Review 2 skips with Fix.
#[test]
fn wait_rules_reach_the_filed_items() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (_, steps, _) = file_gate(&mut w, &l);
    let qa = w.item(&steps[2]);
    assert_eq!(qa.waits_on.len(), 1, "only on Implement: {:?}", qa.waits_on);
    assert_eq!(qa.waits_on[0].on, WaitOn::Item { item: steps[0].clone() });
    assert_eq!(qa.waits_on[0].when.as_ref().map(|c| c.has_tags.clone()), Some(vec!["ui".to_owned()]));
    let review2 = w.item(&steps[4]);
    assert_eq!(review2.waits_on.len(), 1);
    assert_eq!((review2.waits_on[0].on_skip, review2.waits_on[0].when.clone()), (OnSkip::CascadeSkip, None));
    let merge = w.item(&steps[5]);
    assert_eq!(merge.waits_on.len(), 4);
    assert!(merge.waits_on.iter().all(|w| w.when.is_none() && w.on_skip == OnSkip::Satisfy));
}

/// A clean change with no UI: QA, Fix and Review 2 are skipped by rule,
/// Review 1 and Merge started by the hub. No Hive turn end to end.
#[test]
fn a_clean_non_ui_pass_skips_its_optional_steps_with_no_hive_turn() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (_, steps, filed) = file_gate(&mut w, &l);
    let builder = dispatched_in(&filed, &steps[0]);

    let built = worker_closes(&mut w, &builder, &steps[0], "Branch wip/login at 4f2c9e1", None, &[]);
    no_hive_turn(&built);
    assert!(skipped_in(&built, &steps[2]) && skipped(&w, &steps[2]), "Visual QA skipped");
    let skip = events_of(&built.events, EventKind::ItemDropped).into_iter().find(|e| e.row.id == steps[2].as_str()).unwrap();
    assert_eq!(skip.actor, Actor::Hub, "the hub skips it, not the worker whose close it read");
    let reviewer = dispatched_in(&built, &steps[1]);
    assert_eq!(dispatched(&built.events, &steps[2]), None);

    let reviewed = worker_closes(&mut w, &reviewer, &steps[1], "Read the whole diff", Some("approve"), &[]);
    no_hive_turn(&reviewed);
    assert!(skipped(&w, &steps[3]) && skipped(&w, &steps[4]), "Fix and Review 2 skipped");
    let merger = dispatched_in(&reviewed, &steps[5]);
    let how: Vec<String> = w.item(&steps[5]).waits_on.iter().map(|w| w.resolved.clone().unwrap().how).collect();
    assert_eq!(how, ["closed", "skipped", "skipped", "skipped"]);

    let merged = worker_closes(&mut w, &merger, &steps[5], "Merged as 9a1b2c3", None, &[]);
    assert_eq!(w.item(&steps[5]).state, ItemState::Closed);
    assert!(events_of(&merged.events, EventKind::ItemDispatched).is_empty());
}

/// A clean UI change: Review 1 and Visual QA start side by side; Review 1
/// approving skips Fix and Review 2; Merge waits for QA, then starts.
#[test]
fn a_clean_ui_pass_runs_review_and_qa_side_by_side() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (_, steps, filed) = file_gate(&mut w, &l);
    let builder = dispatched_in(&filed, &steps[0]);

    let built = worker_closes(&mut w, &builder, &steps[0], "Branch wip/login at 4f2c9e1", None, &["UI"]);
    no_hive_turn(&built);
    assert_eq!(w.item(&steps[0]).proof.unwrap().tags, ["ui"], "tags are lowercased");
    let reviewer = dispatched_in(&built, &steps[1]);
    let qa = dispatched_in(&built, &steps[2]);

    let reviewed = worker_closes(&mut w, &reviewer, &steps[1], "Read the whole diff", Some("approve"), &[]);
    no_hive_turn(&reviewed);
    assert!(skipped(&w, &steps[3]) && skipped(&w, &steps[4]));
    assert_eq!(dispatched(&reviewed.events, &steps[5]), None, "Merge waits for QA");
    assert!(w.item(&steps[5]).claim.is_none());

    let checked = worker_closes(&mut w, &qa, &steps[2], "Screenshots at 3 sizes, dark and light", Some("pass"), &[]);
    no_hive_turn(&checked);
    dispatched_in(&checked, &steps[5]);
}

/// Review 1 asks for changes: Fix starts, told the review's result and
/// note; then Review 2; then Merge. QA was skipped (no UI).
#[test]
fn changes_requested_runs_fix_then_review_2_then_merge() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (_, steps, filed) = file_gate(&mut w, &l);
    let builder = dispatched_in(&filed, &steps[0]);
    let built = worker_closes(&mut w, &builder, &steps[0], "Branch wip/login at 4f2c9e1", None, &[]);
    let reviewer = dispatched_in(&built, &steps[1]);

    let note = "P1: the token is logged at hub.rs:812. Branch wip/login at 4f2c9e1; verify job_01MA0000000000000000000000";
    let reviewed = worker_closes(&mut w, &reviewer, &steps[1], note, Some("changes_requested"), &["security"]);
    no_hive_turn(&reviewed);
    let fixer = dispatched_in(&reviewed, &steps[3]);
    assert!(!skipped(&w, &steps[3]) && !skipped(&w, &steps[4]));
    let told = handoff(&w, &fixer);
    for words in ["Login: Review 1", note, "result `changes_requested`", "tags `security`"] {
        assert!(told.contains(words), "{words:?} in {told}");
    }

    let fixed = worker_closes(&mut w, &fixer, &steps[3], "Fixed; branch at 7d3e4f5", None, &[]);
    no_hive_turn(&fixed);
    let second = dispatched_in(&fixed, &steps[4]);
    assert_eq!(dispatched(&fixed.events, &steps[5]), None, "Merge waits for Review 2");

    let approved = worker_closes(&mut w, &second, &steps[4], "Fix verified", Some("approve"), &[]);
    no_hive_turn(&approved);
    dispatched_in(&approved, &steps[5]);
    let how: Vec<String> = w.item(&steps[5]).waits_on.iter().map(|w| w.resolved.clone().unwrap().how).collect();
    assert_eq!(how, ["closed", "skipped", "closed", "closed"]);
}

/// An item dropped by hand is no skip: what waits on it with
/// `cascade_skip` goes on as before (its wait resolved `dropped`).
#[test]
fn a_drop_by_hand_cascades_no_skip() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (up, _) = w.file(w.member(), item_under(&l.outcome, "Fix"));
    let mut after = held_for(&l.outcome, "Review 2", &l.reviewer, false);
    after.waits_on = vec![NewWait { on: WaitOn::Item { item: up.clone() }, stuck_after: None, when: None, on_skip: OnSkip::CascadeSkip }];
    let (after, _) = w.file(w.member(), after);
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: up.clone(), note: "Not needed".into() }));
    let row = w.item(&after);
    assert_eq!(row.state, ItemState::Open);
    assert_eq!(row.waits_on[0].resolved.as_ref().map(|r| r.how.as_str()), Some("dropped"));
}

// ------------------------------------------------- validation and compatibility

#[test]
fn a_condition_or_skip_rule_is_only_for_a_wait_on_an_item() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (up, _) = w.file(w.member(), item_under(&l.outcome, "Upstream"));
    let filing = |wait: NewWait| ItemFile { waits_on: vec![wait], ..item_under(&l.outcome, "Downstream") };
    let when = Some(WaitCondition { result_in: vec!["approve".into()], ..Default::default() });
    let on_time = NewWait { on: WaitOn::Time { at: w.now + HOUR }, stuck_after: None, when: when.clone(), on_skip: OnSkip::Satisfy };
    assert!(matches!(w.refused(w.member(), Command::ItemFile(filing(on_time))), Rejected::Invalid { .. }));
    let on_event = NewWait { on: WaitOn::Event { pattern: "deploy.done".into() }, stuck_after: None, when: None, on_skip: OnSkip::CascadeSkip };
    assert!(matches!(w.refused(w.member(), Command::ItemFile(filing(on_event))), Rejected::Invalid { .. }));
    let bad = NewWait { on: WaitOn::Item { item: up.clone() }, stuck_after: None, when: Some(WaitCondition { has_tags: vec!["no spaces".into()], ..Default::default() }), on_skip: OnSkip::Satisfy };
    assert!(matches!(w.refused(w.member(), Command::ItemFile(filing(bad))), Rejected::Invalid { .. }));
    // An empty condition asks nothing: none is kept.
    let empty = NewWait { on: WaitOn::Item { item: up.clone() }, stuck_after: None, when: Some(WaitCondition::default()), on_skip: OnSkip::Satisfy };
    let (down, _) = w.file(w.member(), filing(empty));
    assert_eq!(w.item(&down).waits_on[0].when, None);
    // Through `item.wait`, as an item is filed.
    let item_wait = |wait: NewWait| Command::ItemWait(ItemWait { item: down.clone(), on: vec![wait], replace: false });
    let on_time = NewWait { on: WaitOn::Time { at: w.now + HOUR }, stuck_after: None, when, on_skip: OnSkip::Satisfy };
    assert!(matches!(w.refused(w.member(), item_wait(on_time)), Rejected::Invalid { .. }));
}

#[test]
fn a_close_s_result_and_tags_are_tokens() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&l.outcome, "Review"));
    let long = "a".repeat(33);
    for (result, tags) in [
        (Some("Approve!"), vec![]),
        (Some(long.as_str()), vec![]),
        (Some(""), vec![]),
        (None, vec!["ok", "not ok"]),
    ] {
        let tags: Vec<&str> = tags;
        let refused = w.refused(w.member(), close_with(&item, "Done", result, &tags));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{result:?} {tags:?}: {refused:?}");
    }
    let many: Vec<String> = (0..17).map(|n| format!("t{n}")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    assert!(matches!(w.refused(w.member(), close_with(&item, "Done", None, &many)), Rejected::Invalid { .. }));
    let closed = w.ok(w.member(), close_with(&item, "Done", Some(" APPROVE "), &["ui", "UI", "needs-docs"]));
    let proof = w.item(&item).proof.unwrap();
    assert_eq!((proof.result.as_deref(), proof.tags.clone()), (Some("approve"), vec!["ui".to_owned(), "needs-docs".to_owned()]));
    let event = &events_of(&closed.events, EventKind::ItemClosed)[0];
    assert_eq!((event.detail["result"].clone(), event.detail["tags"].clone()), (json!("approve"), json!(["ui", "needs-docs"])));
}

#[test]
fn a_playbook_s_wait_rules_are_checked() {
    let mut w = World::new();
    let l = launch(&mut w);
    let create = |steps: Vec<PlaybookStep>| Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: l.project.clone() }, name: "Broken".into(), guidance: String::new(), steps });
    let mut steps = gate_steps(&l);
    steps[2].wait_rules[0].step = 2;
    assert!(matches!(w.refused(w.member(), create(steps)), Rejected::Invalid { .. }), "a rule on itself");
    let mut steps = gate_steps(&l);
    let again = steps[2].wait_rules[0].clone();
    steps[2].wait_rules.push(again);
    assert!(matches!(w.refused(w.member(), create(steps)), Rejected::Invalid { .. }), "two rules on one step");
    let mut steps = gate_steps(&l);
    steps[2].wait_rules[0].when = Some(WaitCondition { has_tags: vec!["Not/A/Token".into()], ..Default::default() });
    assert!(matches!(w.refused(w.member(), create(steps)), Rejected::Invalid { .. }), "a bad token");
}

/// `repeat` files another round of the same playbook under an outcome
/// started from it; without it, as before, the outcome is started once.
/// Another playbook is refused either way.
#[test]
fn repeat_files_another_round_of_the_same_playbook_only() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (book, first, _) = file_gate(&mut w, &l);
    let once = Command::PlaybookFile(PlaybookFile { playbook: book.clone(), outcome: l.outcome.clone(), title: "Signup".into(), repeat: false });
    assert!(matches!(w.refused(w.member(), once), Rejected::Conflict { .. }));
    let again = w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook: book.clone(), outcome: l.outcome.clone(), title: "Signup".into(), repeat: true }));
    let second: Vec<ItemId> = serde_json::from_value(events_of(&again.events, EventKind::PlaybookFiled)[0].detail["items"].clone()).unwrap();
    assert_eq!(second.len(), 6);
    assert!(second.iter().all(|id| !first.contains(id)));
    assert_eq!(w.item(&second[0]).title, "Signup: Implement");
    let other: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: l.project.clone() }, name: "Other".into(), guidance: String::new(), steps: gate_steps(&l) }),
    ));
    let elsewhere = Command::PlaybookFile(PlaybookFile { playbook: other, outcome: l.outcome.clone(), title: String::new(), repeat: true });
    assert!(matches!(w.refused(w.member(), elsewhere), Rejected::Conflict { .. }));
}

/// Rows and commands written before these fields read as they did, and
/// write back without them.
#[test]
fn rows_written_before_read_and_write_as_before() {
    let wait: Wait = serde_json::from_value(json!({ "on": { "kind": "item", "item": GHOST_ITEM }, "resolved": null })).unwrap();
    assert_eq!((wait.when.clone(), wait.on_skip), (None, OnSkip::Satisfy));
    let written = serde_json::to_value(&wait).unwrap();
    assert!(written.get("when").is_none() && written.get("on_skip").is_none(), "{written}");

    let proof: Proof = serde_json::from_value(json!({ "what": { "kind": "manual", "note": "Done" }, "at": 1, "by": { "kind": "hub" } })).unwrap();
    assert_eq!((proof.result.clone(), proof.tags.clone()), (None, Vec::<String>::new()));
    let written = serde_json::to_value(&proof).unwrap();
    assert!(written.get("result").is_none() && written.get("tags").is_none(), "{written}");

    let hold: CheckInHold = serde_json::from_value(json!({ "item": GHOST_ITEM, "reason": "r", "recheck_condition": "c", "remaining_check_ins": 2, "updated_at": 1 })).unwrap();
    assert_eq!(hold.release_item, None);
    assert!(serde_json::to_value(&hold).unwrap().get("release_item").is_none());

    let step: PlaybookStep = serde_json::from_value(json!({ "title": "Build", "closes_on": { "kind": "manual" } })).unwrap();
    assert!(step.wait_rules.is_empty());
    assert!(serde_json::to_value(&step).unwrap().get("wait_rules").is_none());

    let close = command("item.close", json!({ "item": GHOST_ITEM, "proof": { "kind": "manual", "note": "Done" } }));
    let Command::ItemClose(close) = close else { panic!() };
    assert_eq!((close.result, close.tags), (None, Vec::new()));
    let close = command("item.close", json!({ "item": GHOST_ITEM, "proof": { "kind": "manual", "note": "Done" }, "result": null, "tags": null }));
    let Command::ItemClose(close) = close else { panic!() };
    assert_eq!((close.result, close.tags), (None, Vec::new()), "null reads as left out");
    let file = command("playbook.file", json!({ "playbook": "pbk_01JD0000000000000000000000", "outcome": "out_01JD0000000000000000000000", "repeat": null }));
    let Command::PlaybookFile(file) = file else { panic!() };
    assert!(!file.repeat);
    let wait: NewWait = serde_json::from_value(json!({ "on": { "kind": "item", "item": GHOST_ITEM }, "on_skip": null, "when": { "has_tags": null } })).unwrap();
    assert_eq!((wait.on_skip, wait.when), (OnSkip::Satisfy, Some(WaitCondition::default())));
}

// ------------------------------------------------------ Step 4 (Review 1 fixes)

/// P1-2: the check-in digest tells a kept hold's `release_item` only when
/// the project's work sees that item: one whose thread moved behind a
/// sealed wall is left out, the hold told without it.
#[test]
fn the_digest_tells_a_release_item_only_when_it_is_seen() {
    let mut w = World::new();
    let l = launch(&mut w);
    // A discussion: a thread with no role of the project's, free to move.
    let print = w.discussion(&l.project, "Print run");
    let mut owed = item_under(&l.outcome, "Order the paper stock");
    owed.outcome = None;
    owed.thread = Some(print.clone());
    let (walled, _) = w.file(w.member(), owed);
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Print the kit", &l.workhorse, false));
    w.ok(w.member(), ledger(Some(&l.project), &held, Some(&walled)));
    let (digest, _) = w.store.check_in_digest(&l.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(digest.ledger.holds.iter().find(|h| h.item == held).and_then(|h| h.release_item.clone()), Some(walled.clone()), "the premise: seen, told");

    let vault = w.project("Vault");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: print, project: Some(vault.clone()) }));
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Sealed".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault, compartment: Some(compartment) }));
    let (digest, text) = w.store.check_in_digest(&l.project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let hold = digest.ledger.holds.iter().find(|h| h.item == held).expect("the hold is still told");
    assert_eq!(hold.release_item, None);
    let json = serde_json::to_string(&digest).unwrap();
    assert!(!json.contains(walled.as_str()) && !text.contains(walled.as_str()), "{json}");
    assert_eq!(project_row(&w, &l.project).check_in_ledger.holds[0].release_item, Some(walled), "the row keeps it");
}

/// P2-1: a chain that ends in skips offers its outcome and tells Hive, as
/// a last close would.
#[test]
fn a_chain_ending_in_skips_offers_its_outcome_and_tells_hive() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (review, _) = w.file(w.member(), item_under(&l.outcome, "Review"));
    let mut fix = held_for(&l.outcome, "Fix", &l.workhorse, false);
    fix.waits_on = vec![NewWait { on: WaitOn::Item { item: review.clone() }, stuck_after: None, when: Some(WaitCondition { result_in: vec!["changes_requested".into()], ..Default::default() }), on_skip: OnSkip::Satisfy }];
    let (fix, _) = w.file(w.member(), fix);
    let mut again = held_for(&l.outcome, "Review again", &l.reviewer, false);
    again.waits_on = vec![NewWait { on: WaitOn::Item { item: fix.clone() }, stuck_after: None, when: None, on_skip: OnSkip::CascadeSkip }];
    let (again, _) = w.file(w.member(), again);

    let closed = w.ok(w.member(), close_with(&review, "Looks right", Some("approve"), &[]));
    assert!(skipped(&w, &fix) && skipped(&w, &again));
    let offered = events_of(&closed.events, EventKind::OutcomeOffered);
    assert_eq!(offered.len(), 1, "{offered:?}");
    assert_eq!(offered[0].row.id, l.outcome.as_str());
    let told = told_about(&closed.events, &again);
    assert_eq!(told.len(), 1, "{:?}", events_of(&closed.events, EventKind::HiveTold));
    assert!(told[0].detail["why"].as_str().unwrap().starts_with("Skipped, and nothing is left owed under its outcome: Review again"), "{told:?}");
}

/// P2-2: another round of a playbook (`repeat`) under an outcome offered
/// after the first makes it owed again, and offers it again as it ends.
#[test]
fn a_repeat_round_after_an_offered_one_is_offered_again() {
    let mut w = World::new();
    let l = launch(&mut w);
    let step = PlaybookStep {
        title: "Ship".into(),
        role: Some(l.workhorse.clone()),
        closes_on: ClosesOn::Manual,
        gate: Vec::new(),
        loops: false,
        waits_on: Some(Vec::new()),
        max_runs: None,
        side_by_side: Vec::new(),
        auto_dispatch: true,
        wait_rules: Vec::new(),
    };
    let book: PlaybookId = made(&w.ok(
        w.member(),
        Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: l.project.clone() }, name: "Ship it".into(), guidance: String::new(), steps: vec![step] }),
    ));
    let outcome_row = |w: &World| w.store.find::<Outcome>(l.outcome.as_str()).unwrap().unwrap();
    for round in ["One", "Two"] {
        let filed = w.ok(w.member(), Command::PlaybookFile(PlaybookFile { playbook: book.clone(), outcome: l.outcome.clone(), title: round.into(), repeat: true }));
        assert!(!outcome_row(&w).offered, "round {round}: owed again");
        let items: Vec<ItemId> = serde_json::from_value(events_of(&filed.events, EventKind::PlaybookFiled)[0].detail["items"].clone()).unwrap();
        let worker = dispatched_in(&filed, &items[0]);
        let closed = worker_closes(&mut w, &worker, &items[0], "Shipped", None, &[]);
        assert_eq!(events_of(&closed.events, EventKind::OutcomeOffered).len(), 1, "round {round}: offered");
        assert!(outcome_row(&w).offered);
    }
}

/// P2-3: a side-by-side step takes no wait rules, and no rule names one.
#[test]
fn wait_rules_and_side_by_side_steps_are_refused_together() {
    let mut w = World::new();
    let l = launch(&mut w);
    let create = |steps: Vec<PlaybookStep>| Command::PlaybookCreate(PlaybookCreate { id: None, scope: Scope::Project { project: l.project.clone() }, name: "Sides".into(), guidance: String::new(), steps });
    let base = gate_steps(&l);
    let sides = PlaybookStep { title: "Try".into(), role: None, side_by_side: vec![l.workhorse.clone(), l.reviewer.clone()], ..base[0].clone() };
    let ruled_sides = PlaybookStep { wait_rules: vec![PlaybookWaitRule { step: 0, when: None, on_skip: OnSkip::CascadeSkip }], waits_on: None, ..sides.clone() };
    let refused = w.refused(w.member(), create(vec![base[0].clone(), ruled_sides]));
    assert!(matches!(&refused, Rejected::Invalid { .. }), "{refused:?}");
    let after_sides = PlaybookStep { wait_rules: vec![PlaybookWaitRule { step: 0, when: Some(WaitCondition { result_in: vec!["approve".into()], ..Default::default() }), on_skip: OnSkip::Satisfy }], ..base[1].clone() };
    let refused = w.refused(w.member(), create(vec![sides.clone(), after_sides]));
    assert!(matches!(&refused, Rejected::Invalid { .. }), "{refused:?}");
    // Without rules, as before.
    w.ok(w.member(), create(vec![sides, base[1].clone()]));
}

/// P2-4: a claimed item whose last wait, a member's go, resolves still
/// tells Hive: only a hold an item's close releases goes on by rule.
#[test]
fn a_go_hold_resolving_on_a_claimed_item_still_tells_hive() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (item, _) = w.file(w.member(), held_for(&l.outcome, "Print the invites", &l.workhorse, false));
    let worker = w.thread_in(&l.project, &l.workhorse, "Worker");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    let hold: HoldId = made(&w.ok(w.member(), Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "Until the owner says go".into(), releases: Releases::Go { member: None }, items: vec![item.clone()] })));
    let released = w.ok(w.member(), Command::HoldRelease(OnHold { hold }));
    let told = told_about(&released.events, &item);
    assert_eq!(told.len(), 1, "{:?}", events_of(&released.events, EventKind::HiveTold));
    assert_eq!(told[0].detail["why"], "A wait resolved: Print the invites");
}

/// M3: a wait on an item it waits on already takes the condition given
/// now, never dropped for being there.
#[test]
fn a_second_wait_on_the_same_item_sets_its_condition() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (up, _) = w.file(w.member(), item_under(&l.outcome, "Review"));
    let mut down = item_under(&l.outcome, "Fix");
    down.waits_on = vec![waits_on_item(&up)];
    let (down, _) = w.file(w.member(), down);
    let when = WaitCondition { result_in: vec!["changes_requested".into()], ..Default::default() };
    let wait = NewWait { on: WaitOn::Item { item: up.clone() }, stuck_after: None, when: Some(when.clone()), on_skip: OnSkip::CascadeSkip };
    let set = w.ok(w.member(), Command::ItemWait(ItemWait { item: down.clone(), on: vec![wait], replace: false }));
    let row = w.item(&down);
    assert_eq!(row.waits_on.len(), 1, "still one wait: {:?}", row.waits_on);
    assert_eq!((row.waits_on[0].when.clone(), row.waits_on[0].on_skip), (Some(when), OnSkip::CascadeSkip));
    assert_eq!(events_of(&set.events, EventKind::ItemWaits)[0].detail["reconditioned"], json!([{ "kind": "item", "item": up }]));
}

/// M5: the same words with a new `release_item` change only that: the
/// hold lasts no longer for it, and the same words alone change nothing,
/// left out as `same_words` (Hill-Climb Wave 5C), never refused.
#[test]
fn a_new_release_item_alone_renews_nothing() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (a, _) = w.file(w.member(), item_under(&l.outcome, "Book the venue"));
    let (b, _) = w.file(w.member(), item_under(&l.outcome, "Book the caterer"));
    let (held, _) = w.file(w.member(), held_for(&l.outcome, "Print the invites", &l.workhorse, false));
    w.ok(w.member(), ledger(Some(&l.project), &held, Some(&a)));
    // One periodic check-in counts it down to 1.
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&l.project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
    w.pass(10 * MINUTE);
    w.tick();
    assert_eq!(project_row(&w, &l.project).check_in_ledger.holds[0].remaining_check_ins, 1, "the premise: counted down");
    w.ok(w.member(), ledger(Some(&l.project), &held, Some(&b)));
    let hold = project_row(&w, &l.project).check_in_ledger.holds[0].clone();
    assert_eq!((hold.release_item, hold.remaining_check_ins), (Some(b.clone()), 1));
    for release in [Some(&b), None] {
        let again = w.ok(w.member(), ledger(Some(&l.project), &held, release));
        assert_eq!(again.output, Output::LedgerSet { adjusted: vec![], skipped: vec![LedgerSkipped { item: held.clone(), why: "same_words".into() }] }, "{release:?}");
        let kept = project_row(&w, &l.project).check_in_ledger.holds[0].clone();
        assert_eq!((kept.release_item, kept.remaining_check_ins), (Some(b.clone()), 1), "renewed nothing: {release:?}");
    }
}

#[test]
fn a_dot_between_letters_or_digits_is_part_of_a_token() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (up, _) = w.file(w.member(), item_under(&l.outcome, "Release"));
    // Each of a wait's lists takes a dotted token, lowercased as it is kept.
    let when = WaitCondition {
        result_in: vec!["V6.2".into()],
        result_not_in: vec!["v1.2.3".into()],
        has_tags: vec!["Boat.Dev".into()],
        lacks_tags: vec!["1.5x".into()],
    };
    let wait = NewWait { on: WaitOn::Item { item: up.clone() }, stuck_after: None, when: Some(when), on_skip: OnSkip::Satisfy };
    let (down, _) = w.file(w.member(), ItemFile { waits_on: vec![wait], ..item_under(&l.outcome, "Announce") });
    let kept = w.item(&down).waits_on[0].when.clone().unwrap();
    assert_eq!(
        (kept.result_in, kept.result_not_in, kept.has_tags, kept.lacks_tags),
        (vec!["v6.2".to_owned()], vec!["v1.2.3".to_owned()], vec!["boat.dev".to_owned()], vec!["1.5x".to_owned()])
    );
    // A close carries them as its result and tags, and the wait reads them.
    w.ok(w.member(), close_with(&up, "Done", Some(" V6.2 "), &["boat.dev", "a.b.c", "v1.2.3"]));
    let proof = w.item(&up).proof.unwrap();
    assert_eq!(
        (proof.result.as_deref(), proof.tags.clone()),
        (Some("v6.2"), vec!["boat.dev".to_owned(), "a.b.c".to_owned(), "v1.2.3".to_owned()])
    );
    assert!(w.item(&down).waits_on.iter().all(|wait| wait.resolved.is_some()), "{:?}", w.item(&down).waits_on);
}

#[test]
fn a_dot_anywhere_but_between_letters_or_digits_is_refused() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&l.outcome, "Review"));
    let long = format!("v{}", ".1".repeat(16));
    let bad = [".v1", "v1.", "v1..2", "a._b", "a.-b", "a_.b", "a-.b", ".", "a b", "a#b", "a/b", "é.a", long.as_str()];
    for token in bad {
        let refused = w.refused(w.member(), close_with(&item, "Done", Some(token), &[]));
        assert!(matches!(refused, Rejected::Invalid { .. }), "result {token:?}: {refused:?}");
        let refused = w.refused(w.member(), close_with(&item, "Done", None, &[token]));
        assert!(matches!(refused, Rejected::Invalid { .. }), "tag {token:?}: {refused:?}");
        for (i, list) in ["result_in", "result_not_in", "has_tags", "lacks_tags"].into_iter().enumerate() {
            let mut when = WaitCondition::default();
            [&mut when.result_in, &mut when.result_not_in, &mut when.has_tags, &mut when.lacks_tags][i].push(token.into());
            let wait = NewWait { on: WaitOn::Item { item: item.clone() }, stuck_after: None, when: Some(when), on_skip: OnSkip::Satisfy };
            let filing = ItemFile { waits_on: vec![wait], ..item_under(&l.outcome, "Downstream") };
            let refused = w.refused(w.member(), Command::ItemFile(filing));
            assert!(matches!(refused, Rejected::Invalid { .. }), "{list} {token:?}: {refused:?}");
        }
    }
    let refused = w.refused(w.member(), close_with(&item, "Done", Some("a..b"), &[]));
    assert!(refused.to_string().contains("`.` between two of a-z or 0-9"), "{refused}");
    assert!(w.item(&item).state.owed(), "no refused close closed it");
}

#[test]
fn a_close_of_a_closed_item_is_still_refused_and_says_when() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&l.outcome, "Review"));
    w.ok(w.member(), close_with(&item, "Done", Some("approve"), &["ui"]));
    let before = w.item(&item).proof.unwrap();
    w.pass(2 * MINUTE);
    for (result, tags) in [(Some("approve"), vec!["ui"]), (Some("changes_requested"), vec!["v6.2"]), (None, vec![])] {
        let refused = w.refused(w.member(), close_with(&item, "Again", result, &tags));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
        assert_eq!(refused.to_string(), "the item is closed already: closed 2m ago by this caller; a close is never redone");
    }
    assert_eq!(w.item(&item).proof.unwrap(), before, "a repeat close changes nothing");
    // Another caller hears who closed it by kind, never by id.
    let worker = w.thread(Some(&l.project), "Someone else");
    let refused = w.refused(World::agent(&worker), close_with(&item, "Again", None, &[]));
    assert!(refused.to_string().contains("closed 2m ago by a member"), "{refused}");
}
