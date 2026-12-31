//! An item held by someone outside, parked or armed with a wake to look at
//! it again, wakes its project's Hive the moment it comes back, however
//! quiet the project is: a time come, an event arrived, or let go of early
//! (`item.resume`, the ask or the item it was parked on gone).
//!
//! The hub starts nothing for it and never holds it for a Hive thread that
//! woke it. One that resumed it by hand knows; one whose other act woke it
//! (it closed what the item was parked on) was not told so, and another Hive
//! thread is. What a paused project, a wall, another holder, no project at
//! all or a project with no Hive role keeps quiet stays quiet.
//!
//! `itm_01MAWVAD9NRSYVRA90Q26SGR05` (`waves/active #82209`).
//!
//! Run with `cargo test -p pill-record --test items outside_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{ReadGate, SqliteStore, BESIDE_LINE};
use serde_json::{json, Value};

const TITLE: &str = "The caterer's quote";
const WOKEN: &str = "Woken: The caterer's quote";
const DEPLOYED: &str = "deploy.done";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn caterer() -> Holder {
    Holder::Outside { who: "The caterer".into() }
}

fn park(item: &ItemId, until: Option<Millis>, event: Option<&str>) -> Command {
    Command::ItemPark(ItemPark { item: item.clone(), until, event: event.map(str::to_owned), epoch: None })
}

fn wake_on(item: &ItemId, due_at: Option<Millis>, event: Option<&str>) -> Command {
    Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item: item.clone() }, due_at, event: event.map(str::to_owned) })
}

fn resume(item: &ItemId) -> Command {
    Command::ItemResume(OnItem { item: item.clone() })
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// A project with a Hive, nothing open in it (no outcome, no commitment)
/// and no check-in of its own on a beat.
fn quiet(w: &mut World) -> (ProjectId, ThreadId) {
    let project = w.project("Spring launch");
    let hive = w.hive(&project);
    w.ok(w.member(), command("project.set_hive_heartbeat", json!({ "project": project, "minutes": 0 })));
    (project, hive)
}

/// An item of `project`, under no outcome, held by `holder`; with no
/// project, one a thread outside projects owes.
fn held(w: &mut World, project: Option<&ProjectId>, holder: Holder) -> ItemId {
    let owing = project.is_none().then(|| w.thread(None, "Home"));
    let file = json!({ "project": project, "thread": owing, "title": TITLE, "holder": holder });
    let applied = w.ok(w.member(), command("item.file", file));
    match applied.output {
        Output::Filed { item, .. } => item,
        other => panic!("filing gave {other:?}"),
    }
}

/// Something else of `project` that nobody has, filed by the member.
fn menus(w: &mut World, project: &ProjectId) -> ItemId {
    let file = json!({ "project": project, "title": "Print the menus", "auto_dispatch": false });
    match w.ok(w.member(), command("item.file", file)).output {
        Output::Filed { item, .. } => item,
        other => panic!("filing gave {other:?}"),
    }
}

fn closed(item: &ItemId) -> String {
    format!("item.closed:{item}")
}

fn close(item: &ItemId) -> Command {
    command(
        "item.close",
        json!({ "item": item, "proof": { "kind": "manual", "note": "Done" } }),
    )
}

fn drop_it(item: &ItemId) -> Command {
    command(
        "item.drop",
        json!({ "item": item, "note": "Not needed after all" }),
    )
}

/// A worker's ask about `item`, which goes to its project's Hive: the ask,
/// and the Hive thread it is for.
fn asked_of_hive(w: &mut World, project: &ProjectId, item: &ItemId) -> (AskId, ThreadId) {
    let worker = w.thread(Some(project), "Write the menus");
    let raise = json!({
        "item": item, "title": "Matte or gloss?",
        "context": "The menus print on one of two stocks: this ask is a test fixture.",
        "parts": [{ "id": "p1", "kind": "choice", "question": "Which stock?", "options": [
            { "id": "matte", "label": "Matte", "consequence": "They print on matte." },
            { "id": "gloss", "label": "Gloss", "consequence": "They print on gloss." },
        ] }],
    });
    let ask: AskId = made(&w.ok(World::agent(&worker), command("ask.raise", raise)));
    let hive = w
        .ask(&ask)
        .for_hive
        .expect("the premise: a worker's ask goes to its Hive");
    (ask, hive)
}

/// What Hive was told of `item`: the thread told, and why.
fn told_of(events: &[Event], item: &ItemId) -> Vec<(ThreadId, String)> {
    events_of(events, EventKind::HiveTold)
        .into_iter()
        .filter(|e| e.row.id == item.as_str())
        .map(|e| (e.detail["thread"].as_str().unwrap().parse().unwrap(), e.detail["why"].as_str().unwrap().to_owned()))
        .collect()
}

fn fired(events: &[Event], item: &ItemId) -> usize {
    events.iter().filter(|e| e.kind == EventKind::WakeFired && e.detail["item"] == item.as_str()).count()
}

/// Hive was told once that `item` woke, in a hidden thread that has it to
/// read, and the item is open, still the caterer's, and started by nobody.
fn wakes_hive(w: &World, events: &[Event], item: &ItemId, case: &str) -> ThreadId {
    let told = told_of(events, item);
    assert_eq!(told.len(), 1, "{case}: told once: {told:?}");
    let (thread, why) = &told[0];
    assert_eq!(why, WOKEN, "{case}");
    let row = thread_row(w, thread);
    assert!(row.origin.is_hidden_hub(), "{case}: never in a discussion");
    assert!(row.queued.iter().any(|m| m.text.contains(WOKEN)), "{case}: {:?}", row.queued);
    let row = w.item(item);
    assert_eq!((row.state, &row.holder, row.claim.is_none()), (ItemState::Open, &caterer(), true), "{case}");
    assert!(events_of(events, EventKind::ItemDispatched).is_empty(), "{case}: nothing started");
    thread.clone()
}

/// Nothing says a word of `item` to anyone.
fn wakes_nobody(w: &World, events: &[Event], item: &ItemId, case: &str) {
    assert!(told_of(events, item).is_empty(), "{case}: {:?}", events_of(events, EventKind::HiveTold));
    let heard: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.title.contains(TITLE) || t.queued.iter().any(|m| m.text.contains(TITLE))).collect();
    assert!(heard.is_empty(), "{case}: {heard:?}");
    assert_eq!(w.item(item).placing, None, "{case}");
}

/// A thing linked to `item`, and `event` reported on it by the member.
fn report_on(w: &mut World, item: &ItemId, event: &str) -> Applied {
    let project = w.item(item).project;
    let thing: ThingId = made(&w.ok(w.member(), command("thing.upsert", json!({ "key": "deploys.example/launch", "kind": "deploy", "source": "ci", "project": project }))));
    w.ok(w.member(), Command::ThingLink(ThingLink { item: item.clone(), thing: thing.clone(), relation: String::new() }));
    w.ok(w.member(), Command::ThingReport(ThingReport { thing, state: None, version: None, event: Some(event.into()), check: None }))
}

/// `thread`'s turn, which reads all that waits for it, up to its end.
fn begin(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "the premise");
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId) -> Vec<Event> {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap().events
}

// ------------------------------------------------------------ a time

/// Parked until a time in a project with nothing else going on: Hive hears
/// of it on the tick that brings it back, not a day later.
#[test]
fn a_parked_outside_item_wakes_hive_at_its_time() {
    let mut w = World::new();
    let (project, _) = quiet(&mut w);
    let item = held(&mut w, Some(&project), caterer());
    w.ok(w.member(), park(&item, Some(w.now + HOUR), None));
    let early = w.tick();
    wakes_nobody(&w, &early, &item, "not due yet");

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert_eq!(fired(&ticked, &item), 1, "the premise");
    wakes_hive(&w, &ticked, &item, "due");
}

/// The note it was handed on with says what to look for, so it outlives the
/// last wait, as one on an item that is Hive's to place does not: Hive is
/// told it as the item wakes.
#[test]
fn an_outside_items_note_is_kept_and_told_as_its_wait_ends() {
    let mut w = World::new();
    let (project, _) = quiet(&mut w);
    let item = held(&mut w, Some(&project), caterer());
    let menus = menus(&mut w, &project);
    let note = "Ask them about the deposit";
    for (of, holder) in [
        (&item, json!({ "kind": "outside", "who": "The caterer" })),
        (&menus, json!({ "kind": "none" })),
    ] {
        w.ok(
            w.member(),
            command(
                "item.hold",
                json!({ "item": of, "holder": holder, "note": note, "auto_dispatch": false }),
            ),
        );
        w.ok(
            w.member(),
            command(
                "item.wait",
                json!({ "item": of, "on": [{ "on": { "kind": "time", "at": w.now + HOUR } }] }),
            ),
        );
        assert_eq!(
            w.item(of).held_note.as_deref(),
            Some(note),
            "the premise: noted, waiting"
        );
    }

    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    for of in [&item, &menus] {
        assert_eq!(
            (fired(&ticked, of), w.item(of).open_waits().count()),
            (1, 0),
            "the premise: its wait is over"
        );
    }
    let hears = wakes_hive(&w, &ticked, &item, "due");
    assert_eq!(w.item(&item).held_note.as_deref(), Some(note));
    let told = thread_row(&w, &hears).queued;
    assert!(
        told.iter()
            .any(|m| m.text.contains(&format!("held note: \"{note}\""))),
        "{told:?}"
    );
    assert_eq!(w.item(&menus).held_note, None, "Hive's to place: let go of");
}

/// The Hive worker told of it has the item while it looks at it, and no
/// longer: left as it is, its turn's end wakes nobody again; parked again in
/// that turn, it wakes Hive afresh when it next comes back.
#[test]
fn what_the_worker_told_leaves_wakes_nobody_and_a_new_park_wakes_hive_again() {
    for reparked in [false, true] {
        let case = format!("parked again: {reparked}");
        let mut w = World::new();
        let (project, _) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        w.ok(w.member(), park(&item, Some(w.now + HOUR), None));
        w.pass(HOUR + MINUTE);
        let ticked = w.tick();
        let worker = wakes_hive(&w, &ticked, &item, &case);
        assert_eq!(w.item(&item).placing.as_ref(), Some(&worker), "{case}");

        begin(&mut w, &worker);
        if reparked {
            w.ok(World::agent(&worker), park(&item, Some(w.now + HOUR), None));
            assert_eq!(w.item(&item).placing, None, "{case}");
        }
        let mut after = end(&mut w, &worker);
        after.extend(w.tick());
        assert!(told_of(&after, &item).is_empty(), "{case}: {after:?}");
        assert_eq!(w.item(&item).placing, None, "{case}: nobody's once the turn is over");

        w.pass(HOUR + MINUTE);
        let later = w.tick();
        if reparked {
            wakes_hive(&w, &later, &item, &case);
        } else {
            assert!(told_of(&later, &item).is_empty(), "{case}: {later:?}");
        }
    }
}

/// Never parked, only a wake set on it: the same.
#[test]
fn a_wake_set_on_an_open_outside_item_wakes_hive_at_its_time() {
    let mut w = World::new();
    let (project, _) = quiet(&mut w);
    let item = held(&mut w, Some(&project), caterer());
    w.ok(w.member(), wake_on(&item, Some(w.now + HOUR), None));
    assert_eq!(w.item(&item).state, ItemState::Open, "the premise");
    w.pass(HOUR + MINUTE);
    let ticked = w.tick();
    assert_eq!(fired(&ticked, &item), 1, "the premise");
    wakes_hive(&w, &ticked, &item, "an open item");
}

/// The hidden worker a wake opened for its item is no work the project's
/// schedule goes by, told, waiting for room or at work: a quiet project
/// whose beat is long due opens no check-in beside it, nor says one would
/// open. What that worker starts, or files for an agent, is: then one opens.
#[test]
fn an_outside_items_worker_never_wakes_the_projects_check_in_but_what_it_leaves_does() {
    for leaves in ["a worker at work", "an item for an agent"] {
        let mut w = World::new();
        let project = w.project("Spring launch");
        w.hive(&project);
        // Open, it would have a Horizon check said due a day on, were a
        // check-in to open then.
        w.outcome(&project, "Someday");
        let row = w.store.find::<Project>(project.as_str()).unwrap().unwrap();
        assert!(row.settings.hive_check_in_skip_when_inactive && row.settings.hive_heartbeat_mins.is_none(), "the premise: as every project starts");
        assert_eq!((row.hive_beat_at, row.last_check_in_at), (Some(START), None), "the premise");
        let horizon = |w: &World| w.store.check_in_digest(&project, w.now, None, Some(&ReadGate::open())).unwrap().0.horizon_check;
        let beats = |events: &[Event]| -> Vec<Value> { events_of(events, EventKind::ProjectHiveCheckedIn).into_iter().map(|e| e.detail.clone()).collect() };

        let items = [held(&mut w, Some(&project), caterer()), held(&mut w, Some(&project), caterer())];
        for item in &items {
            w.ok(w.member(), park(item, Some(START + DAY - HOUR), None));
        }
        w.now = START + DAY - HOUR;
        let ticked = w.tick();
        let [first, second] = items.each_ref().map(|item| wakes_hive(&w, &ticked, item, leaves));
        assert_ne!(first, second, "{leaves}: the premise: a worker each");
        assert_eq!(beats(&ticked), Vec::<Value>::new(), "{leaves}: only told");

        // One at work, one waiting for room.
        let role = w.project_role(&project, ProjectRole::Hive);
        w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": 1 })));
        begin(&mut w, &first);
        let waits = w.hub(Command::HubTurnWanted(TurnWanted { thread: second.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        assert!(matches!(waits.output, Output::Queued { .. }), "{leaves}: the premise: {:?}", waits.output);
        let threads = w.store.all::<Thread>().unwrap().len();
        for _ in 0..3 {
            w.pass(10 * MINUTE);
            let ticked = w.tick();
            assert_eq!(beats(&ticked), Vec::<Value>::new(), "{leaves}: at work and waiting");
        }
        assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "{leaves}: nothing opened");
        assert_eq!((thread_row(&w, &first).state, thread_row(&w, &second).state), (ThreadState::Running, ThreadState::Queued), "{leaves}: the premise");
        w.now = START + DAY;
        assert_eq!(horizon(&w), None, "{leaves}: no check-in would open");

        let workhorse = w.project_role(&project, ProjectRole::Workhorse);
        if leaves == "a worker at work" {
            let mut create = new_thread(Some(&project), "Chase the caterer");
            create.role = Some(workhorse);
            let started: ThreadId = made(&w.ok(World::agent(&first), Command::ThreadCreate(create)));
            assert!(!thread_row(&w, &started).origin.is_hidden_hub(), "the premise");
            begin(&mut w, &started);
        } else {
            let file = json!({ "project": project, "title": "Chase the caterer", "holder": { "kind": "agent", "role": workhorse }, "auto_dispatch": false });
            w.ok(World::agent(&first), command("item.file", file));
        }
        assert_eq!(horizon(&w), Some(DAY), "{leaves}: one would open now");
        let ticked = w.tick();
        let beat = beats(&ticked);
        assert_eq!(beat.len(), 1, "{leaves}: {ticked:?}");
        assert_eq!(beat[0]["opened"], true, "{leaves}: {beat:?}");
    }
}

// ------------------------------------------------------------ an event

/// An event arrived, whether the item was parked on it, had a wake set on
/// it, or waits on it: Hive is told once.
#[test]
fn an_event_wakes_hive_of_an_outside_item_once() {
    for how in ["parked", "wake set", "waits"] {
        let mut w = World::new();
        let (project, _) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        let on = match how {
            "parked" => park(&item, None, Some(DEPLOYED)),
            "wake set" => wake_on(&item, None, Some(DEPLOYED)),
            _ => Command::ItemWait(ItemWait {
                item: item.clone(),
                on: vec![NewWait { on: WaitOn::Event { pattern: DEPLOYED.into() }, stuck_after: None, when: None, on_skip: Default::default() }],
                replace: false,
            }),
        };
        w.ok(w.member(), on);
        let arrived = report_on(&mut w, &item, DEPLOYED);
        assert_eq!(fired(&arrived.events, &item), 1, "{how}: the premise");
        wakes_hive(&w, &arrived.events, &item, how);
        assert!(w.item(&item).open_waits().next().is_none(), "{how}");
    }
}

// ------------------------------------------------------------ let go early

/// Resumed by the member, Hive is told; resumed by its Hive mid-turn, that
/// thread knows: nobody is told and the item is not held for it.
#[test]
fn a_resumed_outside_item_wakes_hive_unless_hive_resumed_it() {
    for by_hive in [false, true] {
        let mut w = World::new();
        let (project, hive) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        w.ok(w.member(), park(&item, Some(w.now + DAY), None));
        let by = if by_hive { World::agent(&hive) } else { w.member() };
        let resumed = w.ok(by, resume(&item));
        assert_eq!(w.item(&item).state, ItemState::Open, "the premise");
        if by_hive {
            wakes_nobody(&w, &resumed.events, &item, "resumed by Hive");
        } else {
            wakes_hive(&w, &resumed.events, &item, "resumed by the member");
        }
    }
}

/// What it was parked on will never come (the item dropped, or an ask
/// withdrawn as its own item is dropped): it comes back, and Hive is told.
#[test]
fn an_outside_item_let_go_of_wakes_hive() {
    for on_ask in [false, true] {
        let mut w = World::new();
        let (project, _) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        let other = menus(&mut w, &project);
        let event = if on_ask {
            let worker = w.thread(Some(&project), "Write the menus");
            let mut part = PartKind::Text.example();
            part["id"] = "p1".into();
            part["required"] = true.into();
            let raised = w.ok(
                World::agent(&worker),
                command("ask.raise", json!({ "item": other, "thread": worker, "title": "Matte or gloss?", "context": "The menus print on one of two stocks: this ask is a test fixture.", "parts": [part] })),
            );
            format!("ask.answered:{}", made::<AskId>(&raised))
        } else {
            closed(&other)
        };
        w.ok(w.member(), park(&item, None, Some(&event)));
        let dropped = w.ok(w.member(), drop_it(&other));
        let back: Vec<&Value> = events_of(&dropped.events, EventKind::ItemWoken).into_iter().filter(|e| e.row.id == item.as_str()).map(|e| &e.detail["why"]).collect();
        let why = if on_ask { "ask_withdrawn" } else { "item_dropped" };
        assert_eq!(back, vec![why], "the premise");
        wakes_hive(&w, &dropped.events, &item, why);
    }
}

// ------------------------------------------------- a Hive thread's other act

/// A Hive thread's act on something else brings the item back: that thread
/// is not told so, and no turn's end would find the item, so another Hive
/// thread is told at once.
#[test]
fn a_hive_threads_act_on_something_else_wakes_hive_of_an_outside_item() {
    for act in [
        "closes",
        "closes what it waits on",
        "drops",
        "withdraws",
        "answers",
        "parks it too late",
    ] {
        let mut w = World::new();
        let (project, mut hive) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        let other = menus(&mut w, &project);
        let mut on = closed(&other);
        let acts = match act {
            "drops" => drop_it(&other),
            "withdraws" | "answers" => {
                let (ask, decides) = asked_of_hive(&mut w, &project, &other);
                on = format!("ask.answered:{ask}");
                hive = decides;
                if act == "answers" {
                    command(
                        "ask.answer",
                        json!({
                            "ask": ask,
                            "part": "p1",
                            "value": { "kind": "chosen", "options": ["matte"] },
                        }),
                    )
                } else {
                    command("ask.withdraw", json!({ "ask": ask, "note": "Not needed" }))
                }
            }
            "parks it too late" => {
                w.ok(w.member(), close(&other));
                park(&item, None, Some(&on))
            }
            _ => close(&other),
        };
        match act {
            "parks it too late" => {}
            "closes what it waits on" => {
                let wait = NewWait {
                    on: WaitOn::Event { pattern: on },
                    stuck_after: None,
                    when: None,
                    on_skip: Default::default(),
                };
                w.ok(
                    w.member(),
                    Command::ItemWait(ItemWait {
                        item: item.clone(),
                        on: vec![wait],
                        replace: false,
                    }),
                );
            }
            _ => {
                w.ok(w.member(), park(&item, None, Some(&on)));
                assert_eq!(w.item(&item).state, ItemState::Later, "{act}: the premise");
            }
        }
        let acted = w.ok(World::agent(&hive), acts);
        let heard = wakes_hive(&w, &acted.events, &item, act);
        assert_ne!(heard, hive, "{act}: never the thread that did it");
        assert_eq!(w.item(&item).placing.as_ref(), Some(&heard), "{act}");

        // Its turn over, nobody has the item, and nobody is told again.
        begin(&mut w, &heard);
        let mut after = end(&mut w, &heard);
        after.extend(w.tick());
        assert!(told_of(&after, &item).is_empty(), "{act}: {after:?}");
        assert_eq!(w.item(&item).placing, None, "{act}");
    }
}

/// The item's own worker, mid-turn, is the thread its news goes to: woken by
/// that worker's act, the item goes to a fresh worker beside it, never told
/// to nobody. The worker that acted keeps it while its turn runs if it had
/// it still, and the fresh one has it after.
#[test]
fn an_outside_item_its_own_worker_wakes_goes_to_a_fresh_worker() {
    for parked in [false, true] {
        let case = format!("parked {parked}");
        let mut w = World::new();
        let (project, _) = quiet(&mut w);
        let item = held(&mut w, Some(&project), caterer());
        let other = menus(&mut w, &project);
        w.ok(w.member(), park(&item, Some(w.now + DAY), None));
        let resumed = w.ok(w.member(), resume(&item));
        let worker = wakes_hive(&w, &resumed.events, &item, &case);
        begin(&mut w, &worker);
        let on = closed(&other);
        w.ok(
            World::agent(&worker),
            if parked {
                park(&item, None, Some(&on))
            } else {
                wake_on(&item, None, Some(&on))
            },
        );
        let had = (!parked).then_some(&worker);
        assert_eq!(w.item(&item).placing.as_ref(), had, "{case}: the premise");

        let acted = w.ok(World::agent(&worker), close(&other));
        let fresh = wakes_hive(&w, &acted.events, &item, &case);
        assert_ne!(fresh, worker, "{case}");
        assert_eq!(
            w.item(&item).placing.as_ref(),
            Some(had.unwrap_or(&fresh)),
            "{case}"
        );

        let mut after = end(&mut w, &worker);
        assert_eq!(
            w.item(&item).placing.as_ref(),
            Some(&fresh),
            "{case}: the fresh one's now"
        );
        begin(&mut w, &fresh);
        after.extend(end(&mut w, &fresh));
        after.extend(w.tick());
        assert!(told_of(&after, &item).is_empty(), "{case}: {after:?}");
        assert_eq!(
            w.item(&item).placing,
            None,
            "{case}: nobody's once both turns are over"
        );
    }
}

/// With no room for a worker of the item's own, its news goes to the
/// project's check-in: woken by that check-in's own act, it goes to a side
/// worker told to act on that alone, never told to nobody. The check-in
/// under way stays the project's (#27655).
#[test]
fn an_outside_item_the_projects_check_in_wakes_goes_to_a_side_worker() {
    let mut w = World::new();
    let (project, _) = quiet(&mut w);
    let role = w.project_role(&project, ProjectRole::Hive);
    w.ok(
        w.member(),
        command("role.update", json!({ "role": role, "at_once": 1 })),
    );
    let item = held(&mut w, Some(&project), caterer());
    let other = menus(&mut w, &project);
    w.ok(w.member(), park(&item, None, Some(&closed(&other))));
    // Two more of the caterer's come back: the one worker there is room for
    // is taken, and the project's check-in hears of the last.
    let mut told = Vec::new();
    for title in ["The caterer's van", "The caterer's staff"] {
        let file = json!({ "project": project, "title": title, "holder": caterer() });
        let Output::Filed { item: more, .. } = w.ok(w.member(), command("item.file", file)).output
        else {
            panic!("nothing filed")
        };
        w.ok(w.member(), park(&more, Some(w.now + DAY), None));
        told = told_of(&w.ok(w.member(), resume(&more)).events, &more);
    }
    let check_in = |w: &World| {
        w.store
            .find::<Project>(project.as_str())
            .unwrap()
            .unwrap()
            .check_in
    };
    let acting = check_in(&w).expect("the premise: a check-in of the project's");
    assert_eq!(
        told,
        vec![(acting.clone(), "Woken: The caterer's staff".to_owned())],
        "the premise"
    );
    begin(&mut w, &acting);

    let acted = w.ok(World::agent(&acting), close(&other));
    let fresh = wakes_hive(&w, &acted.events, &item, "no room");
    assert_ne!(fresh, acting);
    assert_eq!(
        check_in(&w).as_ref(),
        Some(&acting),
        "still the project's check-in"
    );
    let said = &thread_row(&w, &fresh).queued;
    assert!(said.iter().any(|m| m.text.contains(BESIDE_LINE)), "that alone: {said:?}");

    let mut after = end(&mut w, &acting);
    begin(&mut w, &fresh);
    after.extend(end(&mut w, &fresh));
    after.extend(w.tick());
    assert!(told_of(&after, &item).is_empty(), "{after:?}");
    assert_eq!(w.item(&item).placing, None);
}

/// The side worker told of it fails its turn before it took the word (a
/// provider's limit): the word goes on with the project's next check-in, at
/// once, not when the failed one is swept away hours later.
#[test]
fn what_a_failed_side_worker_was_told_goes_on_with_the_next_check_in() {
    let mut w = World::new();
    let (project, _) = quiet(&mut w);
    let role = w.project_role(&project, ProjectRole::Hive);
    w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": 1 })));
    let item = held(&mut w, Some(&project), caterer());
    let other = menus(&mut w, &project);
    w.ok(w.member(), park(&item, None, Some(&closed(&other))));
    let another = |w: &mut World, title: &str| {
        let file = json!({ "project": project, "title": title, "holder": caterer() });
        let Output::Filed { item: more, .. } = w.ok(w.member(), command("item.file", file)).output else { panic!("nothing filed") };
        w.ok(w.member(), park(&more, Some(w.now + DAY), None));
        w.ok(w.member(), resume(&more));
    };
    another(&mut w, "The caterer's van");
    another(&mut w, "The caterer's staff");
    let check_in = |w: &World| w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in;
    let acting = check_in(&w).expect("the premise: a check-in of the project's");
    begin(&mut w, &acting);
    let acted = w.ok(World::agent(&acting), close(&other));
    let side = wakes_hive(&w, &acted.events, &item, "no room");
    assert_ne!(side, acting);
    end(&mut w, &acting);

    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: side.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "the premise");
    let turn = thread_row(&w, &side).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: side.clone(), turn, how: HowEnded::Failed, reason: Some("usage limit reached".into()) })).unwrap();
    let holds = |w: &World, thread: &ThreadId| thread_row(w, thread).queued.iter().filter(|m| m.text.contains(WOKEN)).count();
    assert_eq!(holds(&w, &side), 1, "the premise: it waits there still");

    another(&mut w, "The caterer's cake");
    let next = check_in(&w).unwrap();
    assert!(next != acting && next != side, "the premise: a fresh check-in");
    assert_eq!(holds(&w, &next), 1, "told on to it, once: {:?}", thread_row(&w, &next).queued);
    assert_eq!(thread_row(&w, &side).state, ThreadState::Archived, "the failed one is retired");
}

/// The Hive thread that owns the item hears that it woke, but not of its own
/// act: then a worker does.
#[test]
fn an_outside_item_its_owner_wakes_goes_to_a_worker() {
    for by_owner in [false, true] {
        let case = format!("by its owner: {by_owner}");
        let mut w = World::new();
        let (project, _) = quiet(&mut w);
        let role = w.project_role(&project, ProjectRole::Hive);
        let owner = w.thread_in(&project, &role, "Coord: the caterer");
        let file = json!({ "project": project, "title": TITLE, "holder": caterer() });
        let Output::Filed { item, .. } = w
            .ok(World::agent(&owner), command("item.file", file))
            .output
        else {
            panic!("{case}: nothing filed")
        };
        let other = menus(&mut w, &project);
        w.ok(w.member(), park(&item, None, Some(&closed(&other))));
        begin(&mut w, &owner);
        end(&mut w, &owner);
        let by = if by_owner {
            World::agent(&owner)
        } else {
            w.member()
        };
        let acted = w.ok(by, close(&other));
        let told = told_of(&acted.events, &item);
        assert_eq!(told.len(), 1, "{case}: {told:?}");
        assert_eq!(told[0].0 == owner, !by_owner, "{case}");
        assert!(
            thread_row(&w, &told[0].0)
                .queued
                .iter()
                .any(|m| m.text.contains(WOKEN)),
            "{case}: there to read"
        );
        if by_owner {
            wakes_hive(&w, &acted.events, &item, &case);
        }
    }
}

// ------------------------------------------------------------ kept quiet

/// A project whose Hive role is gone has no Hive to tell: no thread with no
/// role is opened, and the item is held for none. So too of one an agent
/// holds that the hub may not start.
#[test]
fn an_item_of_a_project_with_no_hive_role_wakes_nobody() {
    for agents in [false, true] {
        for by_hand in [false, true] {
            let case = format!("an agent's {agents}, resumed by hand {by_hand}");
            let dir = std::env::temp_dir().join(format!(
                "pill-outside-wakes-{}-{}",
                std::process::id(),
                ulid::Ulid::new()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("record.db");
            let mut w = World::with(SqliteStore::open(&path).unwrap());
            let (project, _) = quiet(&mut w);
            let workhorse = w.project_role(&project, ProjectRole::Workhorse);
            let holder = if agents {
                Holder::Agent {
                    role: Some(workhorse),
                }
            } else {
                caterer()
            };
            let file = json!({
                "project": project,
                "title": TITLE,
                "holder": holder,
                "auto_dispatch": false,
            });
            let Output::Filed { item, .. } = w.ok(w.member(), command("item.file", file)).output
            else {
                panic!("{case}: nothing filed")
            };
            w.ok(w.member(), park(&item, Some(w.now + HOUR), None));
            // The Hive role removed, as no command does it (a project keeps
            // its Hive while it lasts): a record whose role went all the same.
            let hive = w.project_role(&project, ProjectRole::Hive);
            let raw = rusqlite::Connection::open(&path).unwrap();
            raw.execute("UPDATE r_role SET gone = 1 WHERE id = ?1", [hive.as_str()])
                .unwrap();
            drop(raw);
            assert!(
                w.store.find::<Role>(hive.as_str()).unwrap().is_none(),
                "{case}: the premise: no Hive role"
            );

            let threads = w.store.all::<Thread>().unwrap().len();
            w.pass(HOUR + MINUTE);
            let events = if by_hand {
                w.ok(w.member(), resume(&item)).events
            } else {
                w.tick()
            };
            assert_eq!(w.item(&item).state, ItemState::Open, "{case}: the premise");
            assert!(told_of(&events, &item).is_empty(), "{case}: {events:?}");
            assert_eq!(
                w.store.all::<Thread>().unwrap().len(),
                threads,
                "{case}: nothing opened"
            );
            assert_eq!(w.item(&item).placing, None, "{case}");
        }
    }
}

/// A paused or stopped project wakes nobody: its wake waits, and Hive is
/// told once the project goes on. Resumed by hand meanwhile, nobody is told.
#[test]
fn an_outside_item_of_a_held_project_wakes_hive_only_once_it_goes_on() {
    for stopped in [false, true] {
        for by_hand in [false, true] {
            let case = format!("stopped {stopped}, resumed by hand {by_hand}");
            let mut w = World::new();
            let (project, _) = quiet(&mut w);
            let item = held(&mut w, Some(&project), caterer());
            w.ok(w.member(), park(&item, Some(w.now + HOUR), None));
            let hold = ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() };
            w.ok(w.member(), if stopped { Command::ProjectStop(hold) } else { Command::ProjectPause(hold) });
            w.pass(HOUR + MINUTE);
            let quiet = if by_hand { w.ok(w.member(), resume(&item)).events } else { w.tick() };
            assert_eq!(fired(&quiet, &item), 0, "{case}");
            wakes_nobody(&w, &quiet, &item, &case);
            if by_hand {
                continue;
            }
            let on = OnProject { project };
            let mut after = w.ok(w.member(), if stopped { Command::ProjectStart(on) } else { Command::ProjectResume(on) }).events;
            after.extend(w.tick());
            wakes_hive(&w, &after, &item, &case);
        }
    }
}

/// An item owed by a helper whose parent moved behind a sealed wall is not
/// the project's work's to see: its wake says nothing of it, by title or
/// id. In sight, the same item wakes Hive.
#[test]
fn an_outside_item_out_of_the_projects_sight_wakes_nobody() {
    for walled in [false, true] {
        for by_hand in [false, true] {
            let case = format!("walled {walled}, resumed by hand {by_hand}");
            let mut w = World::new();
            let (project, _) = quiet(&mut w);
            let vault = w.project("Client A");
            let sealed: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
            w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(sealed) }));
            let lead = w.discussion(&project, "Lead");
            let mut create = new_thread(Some(&project), "Side helper");
            create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
            let helper: ThreadId = made(&w.ok(World::agent(&lead), Command::ThreadCreate(create)));
            let filed = w.ok(w.member(), command("item.file", json!({ "project": project, "thread": helper, "title": TITLE, "holder": caterer() })));
            let Output::Filed { item, .. } = filed.output else { panic!("filing gave {:?}", filed.output) };
            assert_eq!(w.item(&item).thread.as_ref(), Some(&helper), "{case}: the premise");
            w.ok(w.member(), park(&item, Some(w.now + HOUR), None));
            if walled {
                w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: lead, project: Some(vault) }));
                assert_eq!(thread_row(&w, &helper).project.as_ref(), Some(&project), "{case}: the premise: the helper straddles");
            }
            w.pass(HOUR + MINUTE);
            let events = if by_hand { w.ok(w.member(), resume(&item)).events } else { w.tick() };
            assert_eq!(w.item(&item).state, ItemState::Open, "{case}: the premise");
            if walled {
                wakes_nobody(&w, &events, &item, &case);
            } else {
                wakes_hive(&w, &events, &item, &case);
            }
        }
    }
}

/// Held by a member or a system, or in no project, an item's wake tells no
/// Hive, as ever.
#[test]
fn a_member_held_system_held_or_projectless_item_still_wakes_no_hive() {
    for case in ["member", "system", "projectless"] {
        for parked in [false, true] {
            let what = format!("{case}, parked {parked}");
            let mut w = World::new();
            let (project, _) = quiet(&mut w);
            let holder = match case {
                "member" => Holder::Member { member: w.owner.clone() },
                "system" => Holder::System { name: "backup".into() },
                _ => caterer(),
            };
            let item = held(&mut w, (case != "projectless").then_some(&project), holder.clone());
            let due = Some(w.now + HOUR);
            w.ok(w.member(), if parked { park(&item, due, None) } else { wake_on(&item, due, None) });
            w.pass(HOUR + MINUTE);
            let ticked = w.tick();
            assert_eq!(fired(&ticked, &item), 1, "{what}: the premise");
            assert_eq!(w.item(&item).holder, holder, "{what}");
            wakes_nobody(&w, &ticked, &item, &what);
        }
    }
}
