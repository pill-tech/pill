//! A parked item (`Later`) is never stuck there for good.
//!
//! `item.resume` brings one back to open early: the wakes only its park set
//! are cancelled, a wake that backs one of its open waits (a time or an
//! event) is kept, one for one, and it is placed as a fired wake's item is:
//! started by the hub, or, resumed by its project's Hive mid-turn,
//! reserved for that thread to claim in the same turn. A worker resumes
//! nothing (parking is the Hive's); another project's thread is refused as
//! another project's; a sealed project's item is not there, word for word
//! as an id that names none. `item.claim` on a parked item says to resume
//! it.
//!
//! `item.park` refuses the bare `ask.answered` and `job.ended`: parked on
//! either, the item came back only on some other ask's answer or job's end
//! its cleared claim once reached, so most likely never. Refused, the item
//! is left claimed, open and with no wake. The named forms park as before.
//!
//! An ask withdrawn by the record (its item dropped) cancels the wakes on
//! its answer: an item parked on that answer alone comes back open
//! (`ItemWoken`, `why: ask_withdrawn`) and Hive is told; one with another
//! wake left stays parked until that one.
//!
//! `item.park` on an item parked already replaces that park: the earlier
//! park's wakes are cancelled (`why: reparked`), so an earlier time or event
//! never brings it back (and starts it) before the park just set. The wakes
//! its open waits, a time hold and what it closes on need stay, one for one.
//! A re-park refused leaves the earlier park as it was. A parked item woken
//! by any wake lets go of its other park wakes (`why: woken`), so none of
//! them brings it back a second time.
//!
//! `itm_01MA7HK7W04W207F5CBWGVFR7E` (intake `itm_01MA7F8E1AFGZH41YFM5EAP80M`);
//! re-park: `itm_01MADFAJTE7NE3XDK1VE80W3DA`.
//!
//! Run with `cargo test -p pill-record --test items item_resume::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const SOMEDAY: Millis = 4_102_444_800_000;
const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";
const DEPLOYED: &str = "deploy.done";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn resume(item: &ItemId) -> Command {
    Command::ItemResume(OnItem { item: item.clone() })
}

fn park(item: &ItemId, until: Option<Millis>, event: Option<&str>, epoch: Option<u64>) -> Command {
    Command::ItemPark(ItemPark { item: item.clone(), until, event: event.map(str::to_owned), epoch })
}

/// A wake of the member's own on an item: a time, an event, or both.
fn wake_on(item: &ItemId, due_at: Option<Millis>, event: Option<&str>) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at, event: event.map(str::to_owned) })
}

/// [`wake_on`] under an id of its own: a second wake on the very time or
/// event of a pending one. With no id, the very same pending wake is set
/// once (`wake.set` gives it back).
fn another_wake_on(item: &ItemId, due_at: Option<Millis>, event: Option<&str>) -> Command {
    static SET: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = SET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let id: WakeId = format!("wak_01JD{n:022}").parse().expect("a wake id");
    Command::WakeSet(WakeSet { id: Some(id), target: WakeTarget::Item { item: item.clone() }, due_at, event: event.map(str::to_owned) })
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn claimer(w: &World, item: &ItemId) -> Option<ThreadId> {
    w.item(item).claim.map(|c| c.thread)
}

fn item_snapshot(w: &World, item: &ItemId) -> Value {
    serde_json::to_value(w.item(item)).unwrap()
}

/// Every wake in the record, as it is.
fn all_wakes(w: &World) -> Value {
    serde_json::to_value(w.store.all::<Wake>().unwrap()).unwrap()
}

/// Every wake set on an item, of any state.
fn wakes_on(w: &World, item: &ItemId) -> Vec<Wake> {
    let target = WakeTarget::Item { item: item.clone() };
    w.store.all::<Wake>().unwrap().into_iter().filter(|wake| wake.target == target).collect()
}

fn pending_on(w: &World, item: &ItemId) -> Vec<Wake> {
    wakes_on(w, item).into_iter().filter(|wake| wake.state == WakeState::Pending).collect()
}

fn started_in(events: &[Event], item: &ItemId) -> usize {
    events.iter().filter(|e| e.kind == EventKind::ItemDispatched && e.row.id == item.as_str()).count()
}

fn told_hive(events: &[Event], words: &str) -> bool {
    events_of(events, EventKind::HiveTold).iter().any(|e| e.detail["why"].as_str().is_some_and(|why| why.contains(words)))
}

fn woken(events: &[Event], item: &ItemId) -> Vec<Value> {
    events.iter().filter(|e| e.kind == EventKind::ItemWoken && e.row.id == item.as_str()).map(|e| e.detail.clone()).collect()
}

/// A project with an outcome and its workhorse.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    (project, outcome, workhorse)
}

/// An item held for `role`, parked by the member until a time far off,
/// never started before: filed while its project was paused, and parked
/// before the project resumed.
fn parked_for(w: &mut World, project: &ProjectId, outcome: &OutcomeId, role: &RoleId, title: &str) -> ItemId {
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let (item, _) = w.file(w.member(), held_for(outcome, title, role));
    assert_eq!(claimer(w, &item), None, "not started while paused");
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    assert_eq!(started_in(&resumed.events, &item), 0, "parked: not started as the project resumes");
    assert_eq!(w.item(&item).state, ItemState::Later);
    item
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// The project's Hive with a turn of its own running.
fn hive_turn(w: &mut World, project: &ProjectId) -> ThreadId {
    let hive = w.hive(project);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = w.hub(wants(&hive)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, &hive).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: hive.clone(), message: message.id })).unwrap();
    }
    hive
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

/// A sealed compartment holding one project.
fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": format!("{name}'s wall"), "sealed": true }))));
    let project = w.project(name);
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    project
}

fn question(thread: &ThreadId, item: &ItemId, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    part["required"] = true.into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: Some(item.clone()),
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(part).unwrap()],
        together: false,
        brief: Brief { context: "A thread asks about its item so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

// ------------------------------------------------------------ item.resume

/// Resumed by the member: open again, its stuck word cleared, the wakes its
/// park and a wake of the member's own set cancelled (said so, `why:
/// resumed`), and the wakes its open waits need kept, one for one, even
/// where another wake is on the very same event. `ItemWoken` says it was
/// resumed.
#[test]
fn resume_brings_a_parked_item_back_and_keeps_the_wakes_its_waits_need() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let at = w.now + 30 * DAY;
    let mut filing = item_under(&outcome, "Ship the press kit");
    filing.waits_on = vec![
        NewWait { on: WaitOn::Time { at }, stuck_after: None, when: None, on_skip: Default::default() },
        NewWait { on: WaitOn::Event { pattern: DEPLOYED.into() }, stuck_after: None, when: None, on_skip: Default::default() },
    ];
    let (item, _) = w.file(w.member(), filing);
    assert_eq!(pending_on(&w, &item).len(), 2, "the premise: one wake per open wait");
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    w.ok(w.member(), another_wake_on(&item, None, Some(DEPLOYED)));
    assert_eq!(w.item(&item).state, ItemState::Later);
    assert_eq!(pending_on(&w, &item).len(), 4, "the premise: two waits' wakes, the park's and the member's own");

    let applied = w.ok(w.member(), resume(&item));
    assert_eq!(applied.output, Output::Done);
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Open);
    assert!(row.stuck.is_none());
    assert_eq!(row.wake_due, Some(at), "due when its own wait is");
    let mut kept: Vec<(Option<Millis>, Option<String>)> = pending_on(&w, &item).into_iter().map(|k| (k.due_at, k.event)).collect();
    kept.sort();
    assert_eq!(kept, vec![(None, Some(DEPLOYED.to_owned())), (Some(at), None)], "one wake per open wait, no more");
    let cancelled: Vec<&Event> = events_of(&applied.events, EventKind::WakeCancelled);
    assert_eq!(cancelled.len(), 2, "the park's wake and the member's own: {cancelled:?}");
    assert!(cancelled.iter().all(|e| e.detail["why"] == "resumed"), "{cancelled:?}");
    assert_eq!(woken(&applied.events, &item), vec![json!({ "resumed": true })]);
    assert_eq!(row.open_waits().count(), 2, "its waits stay open");
}

/// Only a parked item is resumed: an open, a closed and a dropped one are
/// refused, as they were.
#[test]
fn resume_refuses_what_is_not_parked() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let hive = w.hive(&project);
    let (open, _) = w.file(w.member(), item_under(&outcome, "Open"));
    let (closed, _) = w.file(w.member(), item_under(&outcome, "Closed"));
    w.close(&closed, "Done by hand");
    let (dropped, _) = w.file(w.member(), item_under(&outcome, "Dropped"));
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: dropped.clone(), note: "Not needed".into() }));
    for (what, item) in [("open", &open), ("closed", &closed), ("dropped", &dropped)] {
        for (who, by) in [("the member", w.member()), ("its Hive", World::agent(&hive))] {
            let (before, wakes) = (item_snapshot(&w, item), all_wakes(&w));
            let refused = w.refused(by, resume(item));
            assert!(matches!(refused, Rejected::Conflict { .. }), "{who}, {what}: {refused:?}");
            assert!(refused.to_string().contains("the item is not parked"), "{who}, {what}: {refused}");
            assert_eq!(item_snapshot(&w, item), before, "{who}, {what}: the item changed");
            assert_eq!(all_wakes(&w), wakes, "{who}, {what}: a wake changed");
        }
    }
}

/// Resumed by the member, an item held for a role the hub starts is started
/// at once, with no Hive turn.
#[test]
fn a_member_resume_starts_the_item_without_telling_hive() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    let item = parked_for(&mut w, &project, &outcome, &workhorse, "Draft the notes");
    let resumed = w.ok(w.member(), resume(&item));
    assert_eq!(started_in(&resumed.events, &item), 1, "started once as it was resumed");
    assert!(claimer(&w, &item).is_some());
    assert!(!told_hive(&resumed.events, "Woken"), "the hub started it: Hive is not told");
    assert!(pending_on(&w, &item).is_empty(), "the park's wake is gone");
}

/// Resumed by its project's Hive mid-turn, it is that thread's to place:
/// not started, nor told as woken; the Hive starts it in the same turn.
/// What it resumes and leaves starts as its turn ends.
#[test]
fn hive_resumes_mid_turn_and_places_it_in_the_same_turn() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    let placed = parked_for(&mut w, &project, &outcome, &workhorse, "Write the notes");
    let left = parked_for(&mut w, &project, &outcome, &workhorse, "Left for the hub");
    let hive = hive_turn(&mut w, &project);

    for item in [&placed, &left] {
        let resumed = w.ok(World::agent(&hive), resume(item));
        assert_eq!(started_in(&resumed.events, item), 0, "the hub leaves Hive's own resume to it");
        assert!(!told_hive(&resumed.events, "Woken"));
        assert_eq!(w.item(item).placing, Some(hive.clone()), "reserved for the Hive");
        assert_eq!(w.item(item).state, ItemState::Open);
    }
    let mut create = new_thread(Some(&project), "Write the notes");
    create.role = Some(workhorse.clone());
    create.claim_item = Some(placed.clone());
    let made_it: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    assert_eq!(claimer(&w, &placed), Some(made_it), "claimed in the same turn");

    let ended = end(&mut w, &hive);
    assert_eq!(started_in(&ended.events, &left), 1, "what it left starts as its turn ends");
}

/// A fired park wake is placed by its `WakeFired`, never a second time by
/// its `ItemWoken`.
#[test]
fn a_fired_park_starts_the_item_once() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let (item, _) = w.file(w.member(), held_for(&outcome, "After lunch", &workhorse));
    w.ok(w.member(), park(&item, Some(w.now + HOUR), None, None));
    w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    w.pass(2 * HOUR);
    let events = w.tick();
    assert_eq!(woken(&events, &item), vec![json!({})], "woken by its wake");
    assert_eq!(started_in(&events, &item), 1, "started once");
}

/// `item.claim` on a parked item says how to bring it back.
#[test]
fn claiming_a_parked_item_says_to_resume_it() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Print quotes");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the printer"));
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    let refused = w.claim(&worker, &item, HOUR).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains("the item is later") && said.contains("item_resume"), "{said}");
}

// ------------------------------------------------------------ guards

/// A worker resumes nothing, in its own project (parking is the Hive's) or
/// another open one (another project's); a sealed project's item is not
/// there, word for word as a missing id. Refused, the item and every wake
/// are as they were.
#[test]
fn a_worker_another_projects_thread_and_a_sealed_outsider_resume_nothing() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let hive = w.hive(&project);
    let worker = w.thread(Some(&project), "Print quotes");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    assert_eq!(thread_row(&w, &worker).role.as_ref(), Some(&workhorse), "the premise: a plain worker");
    let shop = w.project("The shop");
    let shop_hive = w.hive(&shop);
    let client = sealed_project(&mut w, "Client A");
    let client_outcome = w.outcome(&client, "Client A's audit");

    let (parked, _) = w.file(w.member(), item_under(&outcome, "Book the printer"));
    w.ok(World::agent(&hive), park(&parked, Some(SOMEDAY), None, None));
    for (who, by, says) in [
        ("its own worker", &worker, "a parked item is resumed by the project's Hive, not a worker"),
        ("another project's Hive", &shop_hive, "items of its own project only"),
    ] {
        let (before, wakes) = (item_snapshot(&w, &parked), all_wakes(&w));
        let refused = w.refused(World::agent(by), resume(&parked));
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains(says)), "{who}: {refused:?}");
        assert_eq!(item_snapshot(&w, &parked), before, "{who}: the item changed");
        assert_eq!(all_wakes(&w), wakes, "{who}: a wake changed");
    }

    let (sealed, _) = w.file(w.member(), item_under(&client_outcome, "Reconcile the ledger"));
    w.ok(w.member(), park(&sealed, Some(SOMEDAY), None, None));
    let (before, wakes) = (item_snapshot(&w, &sealed), all_wakes(&w));
    for (who, by) in [("a worker outside the wall", &worker), ("a Hive outside the wall", &hive)] {
        let refused = w.refused(World::agent(by), resume(&sealed));
        let ghost: ItemId = GHOST_ITEM.parse().unwrap();
        let gone = w.refused(World::agent(by), resume(&ghost));
        assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Item), "{who}: {refused:?}");
        assert_eq!(format!("{refused:?}").replace(sealed.as_str(), "<id>"), format!("{gone:?}").replace(GHOST_ITEM, "<id>"), "{who}");
        assert_eq!(refused.to_string().replace(sealed.as_str(), "<id>"), gone.to_string().replace(GHOST_ITEM, "<id>"), "{who}");
    }
    assert_eq!(item_snapshot(&w, &sealed), before, "the sealed item is as it was");
    assert_eq!(all_wakes(&w), wakes);

    // Its project's Hive and the member resume.
    assert_eq!(w.ok(World::agent(&hive), resume(&parked)).output, Output::Done);
    assert_eq!(w.item(&parked).state, ItemState::Open);
    assert_eq!(w.ok(w.member(), resume(&sealed)).output, Output::Done);
    assert_eq!(w.item(&sealed).state, ItemState::Open);
}

// ------------------------------------------------------------ item.park on bare names

/// The bare `ask.answered` and `job.ended` are refused before anything is
/// written: the item stays open, claimed by its holder, with no wake. The
/// named forms park as before.
#[test]
fn park_refuses_the_bare_ask_answered_and_job_ended() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Book the venue");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    w.claim(&worker, &item, HOUR).unwrap();
    let epoch = w.item(&item).claim.map(|c| c.epoch);

    for (bare, names) in [("ask.answered", "ask.answered:<ask_id>"), ("job.ended", "job.ended:<job_id>")] {
        for (who, by, epoch) in [("its holder", World::agent(&worker), epoch), ("the member", w.member(), None)] {
            let (before, wakes) = (item_snapshot(&w, &item), all_wakes(&w));
            let refused = w.refused(by, park(&item, None, Some(bare), epoch));
            assert!(matches!(refused, Rejected::Invalid { .. }), "{who}, `{bare}`: {refused:?}");
            assert!(refused.to_string().contains(names), "{who}, `{bare}`: {refused}");
            assert_eq!(item_snapshot(&w, &item), before, "{who}, `{bare}`: the item changed");
            assert_eq!(all_wakes(&w), wakes, "{who}, `{bare}`: a wake changed");
            // With a time too: still refused.
            let refused = w.refused(w.member(), park(&item, Some(SOMEDAY), Some(bare), None));
            assert!(matches!(refused, Rejected::Invalid { .. }), "{who}, `{bare}` and a time: {refused:?}");
        }
    }
    assert_eq!(w.item(&item).state, ItemState::Open);
    assert_eq!(claimer(&w, &item), Some(worker.clone()), "the claim is kept");

    // The named ask parks as before.
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &item, "Which venue?")));
    w.ok(World::agent(&worker), park(&item, None, Some(&format!("ask.answered:{ask}")), epoch));
    assert_eq!(w.item(&item).state, ItemState::Later);
    assert_eq!(pending_on(&w, &item).len(), 1);
}

// ------------------------------------------------------------ an ask withdrawn

/// An ask withdrawn as its item is dropped: an item parked on its answer
/// alone comes back open (`ItemWoken`, `why: ask_withdrawn`) and Hive is
/// told it woke; one parked on it with a wake of its own at a time stays
/// parked until the time, its due time recomputed.
#[test]
fn an_item_parked_on_a_withdrawn_asks_answer_alone_comes_back() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (alone, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let (timed, _) = w.file(w.member(), item_under(&outcome, "Pack the kit"));
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    let answered = format!("ask.answered:{ask}");
    w.ok(w.member(), park(&alone, None, Some(&answered), None));
    w.ok(w.member(), park(&timed, None, Some(&answered), None));
    w.ok(w.member(), wake_on(&timed, Some(SOMEDAY), None));
    for item in [&alone, &timed] {
        assert_eq!(w.item(item).state, ItemState::Later, "the premise");
    }

    let dropped = w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: asked_about.clone(), note: "Not needed after all".into() }));
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its ask goes with it");

    let row = w.item(&alone);
    assert_eq!(row.state, ItemState::Open, "parked on the answer alone: back");
    assert_eq!(row.wake_due, None);
    assert!(pending_on(&w, &alone).is_empty());
    assert_eq!(woken(&dropped.events, &alone), vec![json!({ "why": "ask_withdrawn", "ask": ask })]);
    assert!(told_hive(&dropped.events, "Woken: Ship the kit"), "Hive places it: {:?}", events_of(&dropped.events, EventKind::HiveTold));

    let row = w.item(&timed);
    assert_eq!(row.state, ItemState::Later, "another wake left: still parked");
    assert_eq!(row.wake_due, Some(SOMEDAY), "due when the time is");
    assert_eq!(pending_on(&w, &timed).len(), 1);
    assert!(woken(&dropped.events, &timed).is_empty());
}

// ------------------------------------------------------------ Step 4: kept wakes

fn hold_until(item: &ItemId, until: Millis) -> Command {
    command("item.hold", json!({ "item": item, "holder": { "kind": "time", "until": until } }))
}

/// A thing on the launch's wall, linked to `item`, and a report of `event`
/// on it, as the member.
fn report_on(w: &mut World, item: &ItemId, event: &str) -> Applied {
    let thing: ThingId = made(&w.ok(
        w.member(),
        Command::ThingUpsert(ThingUpsert { id: None, key: "deploys.example/launch".into(), kind: "deploy".into(), source: "ci".into(), title: None, url: None, state: None, version: None, project: None }),
    ));
    w.ok(w.member(), Command::ThingLink(ThingLink { item: item.clone(), thing: thing.clone(), relation: String::new() }));
    w.ok(w.member(), Command::ThingReport(ThingReport { thing, state: None, version: None, event: Some(event.into()), check: None }))
}

/// P1-1: a hold until a time is not a park. Resumed, the item keeps its
/// holder and the hold's wake, which still fires at its time and lets the
/// item go on.
#[test]
fn resume_keeps_a_time_hold_and_its_wake() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&outcome, "After the call"));
    let until = w.now + HOUR;
    w.ok(w.member(), hold_until(&item, until));
    w.ok(w.member(), park(&item, None, Some(DEPLOYED), None));
    assert_eq!(pending_on(&w, &item).len(), 2, "the premise: the hold's wake and the park's");

    let resumed = w.ok(w.member(), resume(&item));
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Open);
    assert_eq!(row.holder, Holder::Time { until }, "resume undoes a park, never a hold");
    assert_eq!(row.wake_due, Some(until));
    let kept: Vec<(Option<Millis>, Option<String>)> = pending_on(&w, &item).into_iter().map(|k| (k.due_at, k.event)).collect();
    assert_eq!(kept, vec![(Some(until), None)], "only the park's wake goes");
    assert_eq!(events_of(&resumed.events, EventKind::WakeCancelled).len(), 1);

    w.pass(2 * HOUR);
    let fired = w.tick();
    assert!(fired.iter().any(|e| e.kind == EventKind::WakeFired && e.detail["item"] == item.as_str()), "the hold's wake fires");
    assert_eq!(w.item(&item).holder, Holder::None, "the hold ends at its time");
    assert!(told_hive(&fired, "Woken: After the call"), "and the item is placed: {:?}", events_of(&fired, EventKind::HiveTold));
}

/// P1-1: the event an item closes on is not a park. Resumed, its wake stays,
/// and the event still closes it.
#[test]
fn resume_keeps_the_wake_of_the_event_it_closes_on() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let mut filing = item_under(&outcome, "Ship it");
    filing.closes_on = ClosesOn::Event { pattern: DEPLOYED.into() };
    let (item, _) = w.file(w.member(), filing);
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    w.ok(w.member(), resume(&item));
    let kept: Vec<(Option<Millis>, Option<String>)> = pending_on(&w, &item).into_iter().map(|k| (k.due_at, k.event)).collect();
    assert_eq!(kept, vec![(None, Some(DEPLOYED.to_owned()))]);
    assert_eq!(w.item(&item).state, ItemState::Open);
    report_on(&mut w, &item, DEPLOYED);
    assert_eq!(w.item(&item).state, ItemState::Closed, "the event still closes it");
}

// ------------------------------------------------------------ Step 4: asks withdrawn

fn queued_texts(w: &World, thread: &ThreadId) -> Vec<String> {
    thread_row(w, thread).queued.into_iter().map(|m| m.text).collect()
}

fn withdraw(ask: &AskId, note: &str) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.into() })
}

/// P2-1: one park on both a time and an ask's answer, the ask withdrawn,
/// keeps the time: still parked until it, as a park on the time alone
/// would be.
#[test]
fn a_park_on_a_time_and_a_withdrawn_ask_keeps_the_time() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (parked, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    let until = w.now + DAY;
    w.ok(w.member(), park(&parked, Some(until), Some(&format!("ask.answered:{ask}")), None));
    assert_eq!(pending_on(&w, &parked).len(), 1, "the premise: one wake for both");

    let dropped = w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: asked_about.clone(), note: "Not needed after all".into() }));
    let row = w.item(&parked);
    assert_eq!(row.state, ItemState::Later, "still parked until the time");
    assert_eq!(row.wake_due, Some(until));
    let kept: Vec<(Option<Millis>, Option<String>)> = pending_on(&w, &parked).into_iter().map(|k| (k.due_at, k.event)).collect();
    assert_eq!(kept, vec![(Some(until), None)], "the time half stands on its own");
    assert!(woken(&dropped.events, &parked).is_empty());

    w.pass(2 * DAY);
    let fired = w.tick();
    assert_eq!(woken(&fired, &parked).len(), 1, "back at its time");
    assert_eq!(w.item(&parked).state, ItemState::Open);
}

/// The same park in a project archived, its asks withdrawn with it: the time
/// goes too. No wake stands in for the cancelled one, nothing is due, and
/// nothing comes back at the time.
#[test]
fn an_archived_projects_park_on_a_time_and_a_withdrawn_ask_keeps_no_time() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (parked, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    let until = w.now + DAY;
    w.ok(w.member(), park(&parked, Some(until), Some(&format!("ask.answered:{ask}")), None));
    assert_eq!(pending_on(&w, &parked).len(), 1, "the premise: one wake for both");

    let archived = w.ok(w.member(), Command::ProjectArchive(OnProject { project: project.clone() }));
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its asks go with it");
    let all = wakes_on(&w, &parked);
    assert_eq!(all.iter().map(|wake| wake.state).collect::<Vec<_>>(), [WakeState::Cancelled], "none added: {all:?}");
    assert_eq!(w.item(&parked).wake_due, None);
    assert!(woken(&archived.events, &parked).is_empty());

    w.pass(2 * DAY);
    let ticked = w.tick();
    assert!(woken(&ticked, &parked).is_empty(), "nothing fires at the time");
}

/// P2-2: an ask withdrawn by its own command lets go of what was parked on
/// its answer, quietly or with the member's note. A quiet withdrawal tells
/// no asker that had no wake on it. An item that also closes on an event
/// comes back with that wake kept.
#[test]
fn ask_withdraw_unparks_what_was_parked_on_its_answer() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    for (note, closes) in [("", false), ("Settled on the call.", true)] {
        let mut filing = item_under(&outcome, &format!("Ship the kit ({note:?})"));
        if closes {
            filing.closes_on = ClosesOn::Event { pattern: DEPLOYED.into() };
        }
        let (parked, _) = w.file(w.member(), filing);
        let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
        w.ok(w.member(), park(&parked, None, Some(&format!("ask.answered:{ask}")), None));
        assert_eq!(w.item(&parked).state, ItemState::Later, "the premise");
        let before = queued_texts(&w, &worker);

        let withdrawn = w.ok(w.member(), withdraw(&ask, note));
        let row = w.item(&parked);
        assert_eq!(row.state, ItemState::Open, "{note:?}: back");
        assert_eq!(woken(&withdrawn.events, &parked), vec![json!({ "why": "ask_withdrawn", "ask": ask })], "{note:?}");
        let kept: Vec<(Option<Millis>, Option<String>)> = pending_on(&w, &parked).into_iter().map(|k| (k.due_at, k.event)).collect();
        if closes {
            assert_eq!(kept, vec![(None, Some(DEPLOYED.to_owned()))], "{note:?}: the closes-on wake stays");
        } else {
            assert!(kept.is_empty(), "{note:?}: {kept:?}");
            assert_eq!(queued_texts(&w, &worker), before, "a quiet withdrawal tells an asker with no wake nothing");
        }
    }
}

/// P2-2: a thread's wake on the answer is cancelled on any withdrawal, and
/// that thread told once; an archived thread's ask taken back with it
/// unparks what was parked on its answer.
#[test]
fn every_withdrawal_cancels_the_wakes_on_its_answer() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let sibling = w.thread(Some(&project), "Print the flyers");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (parked, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    let answered = format!("ask.answered:{ask}");
    w.ok(w.member(), park(&parked, None, Some(&answered), None));
    let siblings: WakeId = made(&w.ok(
        w.member(),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: sibling.clone() }, due_at: None, event: Some(answered.clone()) }),
    ));

    w.ok(w.member(), command("thread.archive", json!({ "thread": worker })));
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its ask goes with it");
    assert_eq!(w.store.find::<Wake>(siblings.as_str()).unwrap().unwrap().state, WakeState::Cancelled);
    let told: Vec<String> = queued_texts(&w, &sibling).into_iter().filter(|t| t.contains("was withdrawn")).collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("was cancelled"), "{told:?}");
    assert_eq!(w.item(&parked).state, ItemState::Open, "unparked");
}

/// M3: an item both waiting on and parked on a withdrawn ask has its wait
/// resolved, comes back open, and Hive is told once.
#[test]
fn an_item_waiting_and_parked_on_a_withdrawn_ask_is_placed_once() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let ask: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    let answered = format!("ask.answered:{ask}");
    let mut filing = item_under(&outcome, "Ship the kit");
    filing.waits_on = vec![NewWait { on: WaitOn::Event { pattern: answered.clone() }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (both, _) = w.file(w.member(), filing);
    w.ok(w.member(), park(&both, None, Some(&answered), None));

    let withdrawn = w.ok(w.member(), withdraw(&ask, ""));
    let row = w.item(&both);
    assert_eq!(row.state, ItemState::Open);
    assert!(row.stuck.is_none());
    assert_eq!(row.open_waits().count(), 0, "its wait resolved");
    let told: Vec<&Event> = events_of(&withdrawn.events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.detail["why"].as_str().is_some_and(|why| why.contains("Ship the kit")))
        .collect();
    assert_eq!(told.len(), 1, "Hive told once: {told:?}");
}

// ------------------------------------------------------------ Step 4: who and where

/// P2-3: resumed in a paused project, the item is open and its park's wakes
/// gone, but nobody is woken for it.
#[test]
fn resume_in_a_paused_project_wakes_nobody() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&outcome, "Draft the notes"));
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let resumed = w.ok(w.member(), resume(&item));
    assert_eq!(w.item(&item).state, ItemState::Open);
    assert!(pending_on(&w, &item).is_empty());
    assert!(events_of(&resumed.events, EventKind::HiveTold).is_empty(), "{:?}", events_of(&resumed.events, EventKind::HiveTold));
    assert_eq!(started_in(&resumed.events, &item), 0);
}

const OWNER_PHONE: &str = "+15550100";
const SENDBLUE: &str = "dev.pill.sendblue";

/// The owner's conversation with the assistant, on an iMessage line.
fn owners_assistant(w: &mut World) -> ThreadId {
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(SENDBLUE.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner))
        .expect("the owner's conversation")
        .id
}

/// A thread outside projects (Home) and the owner's assistant resume.
#[test]
fn home_and_the_owners_assistant_resume() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let home = w.thread(None, "Setting up");
    let assistant = owners_assistant(&mut w);
    for (who, by) in [("Home", &home), ("the owner's assistant", &assistant)] {
        let (item, _) = w.file(w.member(), item_under(&outcome, &format!("For {who}")));
        w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
        let resumed = w.send(World::agent(by), resume(&item));
        assert!(matches!(resumed, Ok(ref applied) if applied.output == Output::Done), "{who}: {resumed:?}");
        assert_eq!(w.item(&item).state, ItemState::Open, "{who}");
    }
}

/// M4: the bare names with whitespace around them are refused too.
#[test]
fn park_refuses_the_bare_names_with_whitespace() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    for bare in ["ask.answered ", " job.ended", "\task.answered\n"] {
        let refused = w.refused(w.member(), park(&item, None, Some(bare), None));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{bare:?}: {refused:?}");
    }
    assert_eq!(w.item(&item).state, ItemState::Open);
    assert!(pending_on(&w, &item).is_empty());
}

// ------------------------------------------------------------ a re-park replaces the park

/// Every pending wake of an item, as its time and event, in order.
fn kept(w: &World, item: &ItemId) -> Vec<(Option<Millis>, Option<String>)> {
    let mut kept: Vec<(Option<Millis>, Option<String>)> = pending_on(w, item).into_iter().map(|k| (k.due_at, k.event)).collect();
    kept.sort();
    kept
}

/// The wakes a change cancelled, by id, for `why`.
fn cancelled_for(events: &[Event], why: &str) -> Vec<String> {
    events_of(events, EventKind::WakeCancelled).into_iter().filter(|e| e.detail["why"] == why).map(|e| e.row.id.clone()).collect()
}

/// The wakes of `item` that fired in a change.
fn fired_on(events: &[Event], item: &ItemId) -> usize {
    events_of(events, EventKind::WakeFired).into_iter().filter(|e| e.detail["item"] == item.as_str()).count()
}

/// `event` reported on a thing of its own linked to `item`, as the member.
fn report_event(w: &mut World, item: &ItemId, event: &str) -> Applied {
    let thing: ThingId = made(&w.ok(
        w.member(),
        Command::ThingUpsert(ThingUpsert { id: None, key: format!("deploys.example/{event}"), kind: "deploy".into(), source: "ci".into(), title: None, url: None, state: None, version: None, project: None }),
    ));
    w.ok(w.member(), Command::ThingLink(ThingLink { item: item.clone(), thing: thing.clone(), relation: String::new() }));
    w.ok(w.member(), Command::ThingReport(ThingReport { thing, state: None, version: None, event: Some(event.into()), check: None }))
}

/// An item held for the workhorse, the hub's to start (`auto_dispatch`),
/// filed while its project is paused so it is not started yet. The project
/// is resumed by [`go_on`] once the item is parked.
fn held_while_paused(w: &mut World, title: &str) -> (ProjectId, ItemId) {
    let (project, outcome, workhorse) = launch(w);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let mut filing = held_for(&outcome, title, &workhorse);
    filing.auto_dispatch = Some(true);
    let (item, _) = w.file(w.member(), filing);
    assert_eq!(claimer(w, &item), None, "the premise: not started while paused");
    (project, item)
}

fn go_on(w: &mut World, project: &ProjectId, item: &ItemId) {
    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    assert_eq!(started_in(&resumed.events, item), 0, "parked: not started as the project resumes");
    assert_eq!(w.item(item).state, ItemState::Later);
}

/// The report: an item the hub starts, parked until T1 and parked again
/// until T2, later. T1's wake is cancelled as the re-park is written
/// (`why: reparked`) and the item is due at T2. Past T1 it stays parked and
/// is not started; past T2 it comes back and is started once.
#[test]
fn a_repark_later_replaces_the_earlier_park_and_starts_the_item_once_at_its_time() {
    let mut w = World::new();
    let (project, item) = held_while_paused(&mut w, "Send the newsletter");
    let (t1, t2) = (w.now + HOUR, w.now + 3 * HOUR);
    w.ok(w.member(), park(&item, Some(t1), None, None));
    let first = pending_on(&w, &item);
    assert_eq!(first.len(), 1, "the premise: the first park's wake");

    let reparked = w.ok(w.member(), park(&item, Some(t2), None, None));
    assert_eq!(cancelled_for(&reparked.events, "reparked"), vec![first[0].id.to_string()], "T1's wake goes");
    assert_eq!(events_of(&reparked.events, EventKind::WakeCancelled).len(), 1);
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Later);
    assert_eq!(row.wake_due, Some(t2), "due at the new park's time");
    assert_eq!(kept(&w, &item), vec![(Some(t2), None)]);
    go_on(&mut w, &project, &item);

    w.pass(2 * HOUR);
    let past_t1 = w.tick();
    assert_eq!(fired_on(&past_t1, &item), 0, "nothing fires at T1");
    assert!(woken(&past_t1, &item).is_empty());
    assert_eq!(started_in(&past_t1, &item), 0, "not started before its park ends");
    assert_eq!(w.item(&item).state, ItemState::Later);
    assert_eq!(claimer(&w, &item), None);

    w.pass(2 * HOUR);
    let past_t2 = w.tick();
    assert_eq!(woken(&past_t2, &item), vec![json!({})], "back at T2");
    assert_eq!(started_in(&past_t2, &item), 1, "started once");
    assert!(claimer(&w, &item).is_some());
    assert!(pending_on(&w, &item).is_empty());
}

/// A re-park replaces the park whatever either was on: a time pulled
/// earlier, a time for an event, an event for a time, and a time and an
/// event together for another time. Only the new park brings it back.
#[test]
fn a_repark_replaces_the_park_across_times_and_events() {
    let (t1, t2) = (START + HOUR, START + 3 * HOUR);
    let fresh = |w: &mut World, title: &str| -> ItemId {
        let (_, outcome, _) = launch(w);
        w.file(w.member(), item_under(&outcome, title)).0
    };

    // A time pulled earlier: back at the new time, nothing left for the old.
    let mut w = World::new();
    let item = fresh(&mut w, "Earlier");
    w.ok(w.member(), park(&item, Some(t2), None, None));
    let reparked = w.ok(w.member(), park(&item, Some(t1), None, None));
    assert_eq!(cancelled_for(&reparked.events, "reparked").len(), 1, "earlier time");
    assert_eq!(w.item(&item).wake_due, Some(t1));
    w.pass(2 * HOUR);
    assert_eq!(woken(&w.tick(), &item).len(), 1, "earlier time: back at it");
    assert_eq!(w.item(&item).state, ItemState::Open);
    w.pass(2 * HOUR);
    assert_eq!(fired_on(&w.tick(), &item), 0, "earlier time: the old time never fires");

    // A time for an event: the time passes, the item stays parked until the event.
    let mut w = World::new();
    let item = fresh(&mut w, "Time for event");
    w.ok(w.member(), park(&item, Some(t1), None, None));
    w.ok(w.member(), park(&item, None, Some(DEPLOYED), None));
    assert_eq!(kept(&w, &item), vec![(None, Some(DEPLOYED.to_owned()))]);
    assert_eq!(w.item(&item).wake_due, None, "time for event: no time due");
    w.pass(2 * HOUR);
    assert_eq!(fired_on(&w.tick(), &item), 0, "time for event: the old time never fires");
    assert_eq!(w.item(&item).state, ItemState::Later);
    let reported = report_event(&mut w, &item, DEPLOYED);
    assert_eq!(woken(&reported.events, &item).len(), 1, "time for event: back on the event");
    assert_eq!(w.item(&item).state, ItemState::Open);

    // An event for a time: the event arrives, the item stays parked until the time.
    let mut w = World::new();
    let item = fresh(&mut w, "Event for time");
    w.ok(w.member(), park(&item, None, Some(DEPLOYED), None));
    w.ok(w.member(), park(&item, Some(t1), None, None));
    assert_eq!(kept(&w, &item), vec![(Some(t1), None)]);
    let reported = report_event(&mut w, &item, DEPLOYED);
    assert_eq!(fired_on(&reported.events, &item), 0, "event for time: the old event never fires");
    assert_eq!(w.item(&item).state, ItemState::Later);
    w.pass(2 * HOUR);
    assert_eq!(woken(&w.tick(), &item).len(), 1, "event for time: back at the time");
    assert_eq!(w.item(&item).state, ItemState::Open);

    // A time and an event together for a later time: neither old half fires.
    let mut w = World::new();
    let item = fresh(&mut w, "Both for time");
    w.ok(w.member(), park(&item, Some(t1), Some(DEPLOYED), None));
    let reparked = w.ok(w.member(), park(&item, Some(t2), None, None));
    assert_eq!(cancelled_for(&reparked.events, "reparked").len(), 1, "both for time: the one wake of both");
    assert_eq!(kept(&w, &item), vec![(Some(t2), None)]);
    assert_eq!(fired_on(&report_event(&mut w, &item, DEPLOYED).events, &item), 0, "both for time: the old event never fires");
    w.pass(2 * HOUR);
    assert_eq!(fired_on(&w.tick(), &item), 0, "both for time: the old time never fires");
    assert_eq!(w.item(&item).state, ItemState::Later);
    w.pass(2 * HOUR);
    assert_eq!(woken(&w.tick(), &item).len(), 1, "both for time: back at the new time");
}

/// A re-park cancels only the earlier park's wake: those of its open waits
/// on a time and an event, its hold until a time and the event it closes on
/// stay, one for one, and it is due at the soonest.
#[test]
fn a_repark_keeps_the_wakes_of_waits_a_time_hold_and_what_it_closes_on() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let (waited, held, t1, t2) = (w.now + 10 * DAY, w.now + 20 * DAY, w.now + 30 * DAY, w.now + 40 * DAY);
    let mut filing = item_under(&outcome, "Ship the press kit");
    filing.waits_on = vec![
        NewWait { on: WaitOn::Time { at: waited }, stuck_after: None, when: None, on_skip: Default::default() },
        NewWait { on: WaitOn::Event { pattern: "photos.arrived".into() }, stuck_after: None, when: None, on_skip: Default::default() },
    ];
    filing.closes_on = ClosesOn::Event { pattern: DEPLOYED.into() };
    let (item, _) = w.file(w.member(), filing);
    w.ok(w.member(), hold_until(&item, held));
    w.ok(w.member(), park(&item, Some(t1), None, None));
    let before = kept(&w, &item);
    assert_eq!(before.len(), 5, "the premise: two waits', the hold's, what it closes on and the park's: {before:?}");

    let reparked = w.ok(w.member(), park(&item, Some(t2), None, None));
    let cancelled = events_of(&reparked.events, EventKind::WakeCancelled);
    assert_eq!(cancelled.len(), 1, "only the park's wake: {cancelled:?}");
    assert_eq!(cancelled[0].detail["why"], "reparked");
    let row = w.item(&item);
    assert_eq!(row.wake_due, Some(waited), "due when its wait is");
    assert_eq!(row.holder, Holder::Time { until: held }, "the hold stays");
    assert_eq!(
        kept(&w, &item),
        vec![(None, Some(DEPLOYED.to_owned())), (None, Some("photos.arrived".to_owned())), (Some(waited), None), (Some(held), None), (Some(t2), None)],
        "every other wake stays, one for one"
    );
}

/// A re-park refused (a bare name, an unknown or withdrawn ask, an unknown
/// job, another project's Hive) changes nothing: the earlier park's wake
/// stays pending, the item due as it was, and it comes back at that time.
#[test]
fn a_refused_repark_leaves_the_earlier_park_as_it_was() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let shop = w.project("The shop");
    let shop_hive = w.hive(&shop);
    let (item, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let (asked_about, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let gone: AskId = made(&w.ok(World::agent(&worker), question(&worker, &asked_about, "Matte or gloss?")));
    w.ok(w.member(), withdraw(&gone, ""));
    let t1 = w.now + HOUR;
    w.ok(w.member(), park(&item, Some(t1), None, None));
    assert_eq!(w.item(&item).wake_due, Some(t1), "the premise");

    let withdrawn = format!("ask.answered:{gone}");
    for (what, by, event) in [
        ("a bare ask.answered", w.member(), Some("ask.answered")),
        ("an unknown ask", w.member(), Some("ask.answered:ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ")),
        ("a withdrawn ask", w.member(), Some(withdrawn.as_str())),
        ("an unknown job", w.member(), Some("job.ended:job_01M9ZZZZZZZZZZZZZZZZZZZZZZ")),
        ("another project's Hive", World::agent(&shop_hive), None),
    ] {
        let (before, wakes) = (item_snapshot(&w, &item), all_wakes(&w));
        let refused = w.refused(by, park(&item, Some(t1 + DAY), event, None));
        assert!(!matches!(refused, Rejected::NotFound { .. }), "{what}: {refused:?}");
        assert_eq!(item_snapshot(&w, &item), before, "{what}: the item changed");
        assert_eq!(all_wakes(&w), wakes, "{what}: a wake changed");
    }
    assert_eq!(kept(&w, &item), vec![(Some(t1), None)]);

    w.pass(2 * HOUR);
    assert_eq!(woken(&w.tick(), &item).len(), 1, "back at the earlier park's time");
}

/// Re-parked on an ask answered already: the earlier park's wake goes and
/// the item is back at once, with nothing left due or pending.
#[test]
fn a_repark_on_an_answered_ask_lets_go_of_the_earlier_park() {
    let mut w = World::new();
    let (project, outcome, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Write the kit");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    // Raised by the member for the thread, about the item itself, so the
    // member answers it (a thread's own ask is Hive's to answer).
    let ask: AskId = made(&w.ok(w.member(), question(&worker, &item, "Matte or gloss?")));
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Text { text: "Matte.".into() },
            through: "web".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    let t1 = w.now + HOUR;
    w.ok(w.member(), park(&item, Some(t1), None, None));
    let first = pending_on(&w, &item);

    let reparked = w.ok(w.member(), park(&item, None, Some(&format!("ask.answered:{ask}")), None));
    assert_eq!(cancelled_for(&reparked.events, "reparked"), vec![first[0].id.to_string()]);
    assert_eq!(fired_on(&reparked.events, &item), 1, "the new park's wake fires at once");
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Open, "back at once");
    assert_eq!(row.wake_due, None);
    assert!(pending_on(&w, &item).is_empty());

    w.pass(2 * HOUR);
    assert_eq!(fired_on(&w.tick(), &item), 0, "the earlier park's time never fires");
}

/// A parked item woken by a wake other than its park's (one the member set
/// at an earlier time): its park is over, so the park's wake goes (`why:
/// woken`) and never brings it back, nor starts it, a second time.
#[test]
fn a_parked_item_woken_early_lets_go_of_its_park_wake() {
    let mut w = World::new();
    let (project, item) = held_while_paused(&mut w, "Send the newsletter");
    let (t1, t2) = (w.now + HOUR, w.now + 3 * HOUR);
    w.ok(w.member(), park(&item, Some(t2), None, None));
    let parks = pending_on(&w, &item);
    w.ok(w.member(), wake_on(&item, Some(t1), None));
    go_on(&mut w, &project, &item);

    w.pass(2 * HOUR);
    let at_t1 = w.tick();
    assert_eq!(woken(&at_t1, &item), vec![json!({})], "woken at T1");
    assert_eq!(started_in(&at_t1, &item), 1);
    assert_eq!(cancelled_for(&at_t1, "woken"), vec![parks[0].id.to_string()], "the park's wake goes");
    assert_eq!(w.item(&item).wake_due, None);
    assert!(pending_on(&w, &item).is_empty());

    w.pass(2 * HOUR);
    let at_t2 = w.tick();
    assert_eq!(fired_on(&at_t2, &item), 0, "nothing fires at T2");
    assert_eq!(started_in(&at_t2, &item), 0, "not started again");
}

/// Woken by the wake of its own open wait on an earlier time: the park's
/// wake goes as well, and the wait is resolved.
#[test]
fn a_parked_item_woken_by_its_wait_lets_go_of_its_park_wake() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let (waited, t2) = (w.now + HOUR, w.now + 3 * HOUR);
    let mut filing = item_under(&outcome, "Ship the press kit");
    filing.waits_on = vec![NewWait { on: WaitOn::Time { at: waited }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (item, _) = w.file(w.member(), filing);
    w.ok(w.member(), park(&item, Some(t2), None, None));
    assert_eq!(kept(&w, &item), vec![(Some(waited), None), (Some(t2), None)], "the premise");

    w.pass(2 * HOUR);
    let at_wait = w.tick();
    assert_eq!(woken(&at_wait, &item).len(), 1);
    assert_eq!(cancelled_for(&at_wait, "woken").len(), 1, "the park's wake goes");
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Open);
    assert_eq!(row.open_waits().count(), 0, "its wait resolved");
    assert_eq!(row.wake_due, None);
    assert!(pending_on(&w, &item).is_empty());

    w.pass(2 * HOUR);
    assert_eq!(fired_on(&w.tick(), &item), 0, "the park's time never fires");
}

/// Two of a parked item's wakes due in the same tick: the first wakes it
/// and cancels the other, which the tick, having listed it already, never
/// fires. One wake fires and the item is started once.
#[test]
fn two_wakes_due_in_one_tick_wake_and_start_a_parked_item_once() {
    let mut w = World::new();
    let (project, item) = held_while_paused(&mut w, "Send the newsletter");
    let t1 = w.now + HOUR;
    w.ok(w.member(), park(&item, Some(t1), None, None));
    w.ok(w.member(), another_wake_on(&item, Some(t1), None));
    assert_eq!(pending_on(&w, &item).len(), 2, "the premise");
    go_on(&mut w, &project, &item);

    w.pass(2 * HOUR);
    let events = w.tick();
    assert_eq!(fired_on(&events, &item), 1, "one wake fires");
    assert_eq!(cancelled_for(&events, "woken").len(), 1, "the other is cancelled");
    assert_eq!(woken(&events, &item), vec![json!({})]);
    assert_eq!(started_in(&events, &item), 1, "started once");
    let states: Vec<WakeState> = wakes_on(&w, &item).into_iter().map(|k| k.state).collect();
    assert!(states.contains(&WakeState::Fired) && states.contains(&WakeState::Cancelled), "{states:?}");
}

// ------------------------------------------------------------ Step 4: who re-parks

/// A parked item's wakes, and those of one held until a time, are its
/// project's Hive's: a worker of the project parks neither (re-parked, the
/// earlier park's wakes would go), and is refused with nothing changed. It
/// still parks open work of its own; the Hive and the member re-park.
#[test]
fn a_worker_parks_neither_a_parked_nor_a_time_held_item() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    let hive = w.hive(&project);
    let worker = w.thread(Some(&project), "Print quotes");
    assert_eq!(thread_row(&w, &worker).role.as_ref(), Some(&workhorse), "the premise: a plain worker");
    let (parked, _) = w.file(w.member(), item_under(&outcome, "Book the printer"));
    let t1 = w.now + HOUR;
    w.ok(World::agent(&hive), park(&parked, Some(t1), None, None));
    let (held, _) = w.file(w.member(), item_under(&outcome, "After the call"));
    w.ok(w.member(), hold_until(&held, w.now + DAY));
    w.ok(w.member(), wake_on(&held, Some(w.now + 2 * DAY), None));

    for (what, item) in [("parked", &parked), ("time-held", &held)] {
        for (until, event) in [(Some(SOMEDAY), None), (None, Some("never.comes"))] {
            let (before, wakes) = (item_snapshot(&w, item), all_wakes(&w));
            let refused = w.refused(World::agent(&worker), park(item, until, event, None));
            assert!(
                matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("parked by the project's Hive, not a worker")),
                "{what}: {refused:?}"
            );
            assert_eq!(item_snapshot(&w, item), before, "{what}: the item changed");
            assert_eq!(all_wakes(&w), wakes, "{what}: a wake changed");
        }
    }
    assert_eq!(kept(&w, &parked), vec![(Some(t1), None)], "the Hive's park stands");

    // Its own open work, claimed, it parks as before.
    let (own, _) = w.file(w.member(), item_under(&outcome, "Draft the quote"));
    w.claim(&worker, &own, HOUR).unwrap();
    let epoch = w.item(&own).claim.map(|c| c.epoch);
    w.ok(World::agent(&worker), park(&own, Some(SOMEDAY), None, epoch));
    assert_eq!(w.item(&own).state, ItemState::Later);

    // The Hive and the member re-park.
    let reparked = w.ok(World::agent(&hive), park(&parked, Some(t1 + DAY), None, None));
    assert_eq!(cancelled_for(&reparked.events, "reparked").len(), 1);
    w.ok(w.member(), park(&held, Some(SOMEDAY), None, None));
    assert_eq!(w.item(&held).state, ItemState::Later);
}

/// An open item's first park cancels a `wake.set` wake on it as well,
/// said so as `parked` (it was not parked before), never `reparked`.
#[test]
fn a_first_park_lets_go_of_a_wake_set_wake_as_parked() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let (item, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    w.ok(w.member(), wake_on(&item, Some(w.now + HOUR), None));
    let set = pending_on(&w, &item);
    assert_eq!(set.len(), 1, "the premise");

    let parked = w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    assert_eq!(cancelled_for(&parked.events, "parked"), vec![set[0].id.to_string()]);
    assert!(cancelled_for(&parked.events, "reparked").is_empty());
    assert_eq!(kept(&w, &item), vec![(Some(SOMEDAY), None)]);
}

/// Of two wakes on one time, one its wait set and one set by `wake.set`
/// after it, the older (the wait's) is kept as the park ends, and the
/// newer is the one let go.
#[test]
fn of_two_wakes_on_one_time_the_older_is_kept() {
    let mut w = World::new();
    let (_, outcome, _) = launch(&mut w);
    let at = w.now + 10 * DAY;
    let mut filing = item_under(&outcome, "Ship the press kit");
    filing.waits_on = vec![NewWait { on: WaitOn::Time { at }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (item, _) = w.file(w.member(), filing);
    let waits = pending_on(&w, &item);
    assert_eq!(waits.len(), 1, "the premise: the wait's wake");
    w.ok(w.member(), park(&item, Some(SOMEDAY), None, None));
    w.ok(w.member(), another_wake_on(&item, Some(at), None));

    let resumed = w.ok(w.member(), resume(&item));
    let left: Vec<String> = pending_on(&w, &item).into_iter().map(|k| k.id.to_string()).collect();
    assert_eq!(left, vec![waits[0].id.to_string()], "the wait's own wake is kept");
    assert_eq!(cancelled_for(&resumed.events, "resumed").len(), 2, "the park's and the newer one on the wait's time");
}

/// The event fan-out lists its wakes up front: a parked item with an open
/// wait on the event it is parked on has two wakes on it. The first to
/// fire wakes it and lets go of the other (`why: woken`), which is then
/// never fired: one wake fires, the wait is resolved, and it is started
/// once.
#[test]
fn an_event_that_two_wakes_of_a_parked_item_wait_on_fires_one_and_starts_it_once() {
    let mut w = World::new();
    let (project, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let mut filing = held_for(&outcome, "Ship once deployed", &workhorse);
    filing.auto_dispatch = Some(true);
    filing.waits_on = vec![NewWait { on: WaitOn::Event { pattern: DEPLOYED.into() }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (item, _) = w.file(w.member(), filing);
    w.ok(w.member(), park(&item, None, Some(DEPLOYED), None));
    assert_eq!(kept(&w, &item), vec![(None, Some(DEPLOYED.to_owned())), (None, Some(DEPLOYED.to_owned()))], "the premise: the wait's and the park's");
    go_on(&mut w, &project, &item);

    let reported = report_event(&mut w, &item, DEPLOYED);
    assert_eq!(fired_on(&reported.events, &item), 1, "one wake fires");
    assert_eq!(cancelled_for(&reported.events, "woken").len(), 1, "the other is let go");
    assert_eq!(woken(&reported.events, &item), vec![json!({})]);
    assert_eq!(started_in(&reported.events, &item), 1, "started once");
    let row = w.item(&item);
    assert_eq!(row.open_waits().count(), 0, "its wait resolved");
    assert!(pending_on(&w, &item).is_empty());
}
