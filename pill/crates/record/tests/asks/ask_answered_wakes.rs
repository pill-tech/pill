//! An ask's answer fires what waits on it: pending wakes and open event
//! waits on `ask.answered` and on `ask.answered:<ask>`.
//!
//! An ask is answered once every required part is: a part's answer alone
//! (`ask.part_answered`) wakes nothing.
//!
//! The bare `ask.answered` is the waiter's own asks only: the thread that
//! asked, the item the ask is about, and an item the asking thread holds
//! the claim on. Another ask, even of the same project, never fires it.
//!
//! `ask.answered:<ask>` names the ask, so it reaches the ask's own thread and
//! item and any thread or item of the ask's projects (its item's, and its
//! asking thread's); an ask of no project reaches threads and items of no
//! project. Another project, so a sealed compartment the ask is not in, is
//! never reached: a wake or wait set there on it is refused, as is one on an
//! unknown or withdrawn ask. One set on an ask answered already fires at
//! once, and the tick fires any left on an answered ask. `item.park` is
//! checked once the parked item is written with its claim given up, so an
//! ask that reached the item only through that claim is refused.
//!
//! A wake fires once: a replayed answer, a later answer on an optional part,
//! or another ask's answer never fires it again.
//!
//! What an answer reaches must see the ask, and so must whoever sets the
//! wake or wait (#7465 L3): an ask raised in a conversation the assistant
//! holds from the target or the caller (the owner's, his assistant's
//! helpers', one about a contact's item), or behind a sealed wall, is
//! refused word for word as one that is not there, open, answered or
//! withdrawn alike, and its answer never wakes what does not see it.
//!
//! Run with `cargo test -p pill-record --test asks ask_answered_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn text_part(id: &str, required: bool) -> NewPart {
    let mut part = PartKind::Text.example();
    part["id"] = id.into();
    part["required"] = required.into();
    serde_json::from_value(part).expect("an example is a part")
}

fn raise_about(thread: Option<&ThreadId>, item: Option<&ItemId>, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: item.cloned(),
        thread: thread.cloned(),
        to: None,
        title: "Which venue for the launch?".into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: pill_proto::Brief {
            context: "A thread asks so its work can go on: this ask is a test fixture.".into(),
            ..Default::default()
        },
        blocks: Vec::new(),
    })
}

fn raise(thread: &ThreadId, parts: Vec<NewPart>) -> Command {
    raise_about(Some(thread), None, parts)
}

fn one_part(w: &mut World, thread: &ThreadId) -> AskId {
    made(&w.ok(w.member(), raise(thread, vec![text_part("p1", true)])))
}

fn answer(ask: &AskId, part: &str) -> Command {
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: part.into(),
        value: AnswerValue::Text {
            text: "The rooftop.".into(),
        },
        through: "web".into(),
        note: String::new(),
        expect_rev: None,
    })
}

fn specific(ask: &AskId) -> String {
    format!("ask.answered:{ask}")
}

const ANY: &str = "ask.answered";

fn set_wake(target: WakeTarget, event: &str) -> Command {
    Command::WakeSet(WakeSet {
        id: None,
        target,
        due_at: None,
        event: Some(event.into()),
    })
}

fn on_thread(thread: &ThreadId) -> WakeTarget {
    WakeTarget::Thread {
        thread: thread.clone(),
    }
}

fn on_item(item: &ItemId) -> WakeTarget {
    WakeTarget::Item { item: item.clone() }
}

fn wake_thread(w: &mut World, thread: &ThreadId, event: &str) -> WakeId {
    made(&w.ok(w.member(), set_wake(on_thread(thread), event)))
}

fn wake_item(w: &mut World, item: &ItemId, event: &str) -> WakeId {
    made(&w.ok(w.member(), set_wake(on_item(item), event)))
}

fn add_wait(item: &ItemId, event: &str) -> Command {
    Command::WaitAdd(WaitAdd {
        retention_sources: Default::default(),
        waiter: Waiter::Item { item: item.clone() },
        on: WaitOn::Event {
            pattern: event.into(),
        },
        why: "Goes on once the venue is picked.".into(),
        stuck_after: None,
    })
}

fn wait_on(w: &mut World, item: &ItemId, event: &str) -> Applied {
    w.ok(w.member(), add_wait(item, event))
}

fn wake(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().unwrap()
}

fn fired(w: &World, id: &WakeId) -> bool {
    wake(w, id).state == WakeState::Fired
}

fn pending(w: &World, id: &WakeId) -> bool {
    wake(w, id).state == WakeState::Pending
}

/// Whether the item still waits on the event.
fn waits(w: &World, item: &ItemId, event: &str) -> bool {
    w.item(item).open_waits().any(|wait| {
        matches!(&wait.on, WaitOn::Event { pattern } if pattern == event)
    })
}

/// How resolved, if it is: the item's wait on the event.
fn resolved_how(w: &World, item: &ItemId, event: &str) -> Option<String> {
    w.item(item)
        .waits_on
        .iter()
        .find(|wait| matches!(&wait.on, WaitOn::Event { pattern } if pattern == event))
        .and_then(|wait| wait.resolved.as_ref().map(|r| r.how.clone()))
}

/// The wake an item's event wait set.
fn wake_of_wait(w: &World, item: &ItemId, event: &str) -> Wake {
    w.store
        .all::<Wake>()
        .unwrap()
        .into_iter()
        .find(|wk| {
            wk.target == WakeTarget::Item { item: item.clone() } && wk.event.as_deref() == Some(event)
        })
        .expect("an event wait sets its wake")
}

fn fired_events_for(events: &[Event], id: &WakeId) -> usize {
    events_of(events, EventKind::WakeFired)
        .into_iter()
        .filter(|e| e.row.id == id.as_str())
        .count()
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(
        w.member(),
        Command::CompartmentCreate(CompartmentCreate {
            id: None,
            name: format!("{name}'s"),
            sealed: true,
        }),
    ));
    w.ok(
        w.member(),
        Command::ProjectSetCompartment(ProjectSetCompartment {
            project: project.clone(),
            compartment: Some(compartment),
        }),
    );
    project
}

fn is_invalid(rejected: &Rejected) -> bool {
    matches!(rejected, Rejected::Invalid { .. })
}

/// A one-part ask, answered: on the bare name, the asking thread and an
/// item it holds the claim on; on the ask's own name, a sibling thread and
/// items of its project. All fire at once, and their waits resolve.
#[test]
fn a_single_part_answer_fires_the_wakes_and_waits_on_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let sibling = w.thread(Some(&launch), "Printing the flyers");
    let (by_id, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    let (claimed, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    let (with_wake, _) = w.file(w.member(), item_under(&outcome, "Tell the press"));
    w.claim(&asker, &claimed, HOUR).unwrap();

    let ask = one_part(&mut w, &asker);
    let asker_any = wake_thread(&mut w, &asker, ANY);
    let asker_by_id = wake_thread(&mut w, &asker, &specific(&ask));
    let sibling_by_id = wake_thread(&mut w, &sibling, &specific(&ask));
    let item_by_id = wake_item(&mut w, &with_wake, &specific(&ask));
    wait_on(&mut w, &by_id, &specific(&ask));
    wait_on(&mut w, &claimed, ANY);
    assert!(waits(&w, &by_id, &specific(&ask)) && waits(&w, &claimed, ANY));

    let applied = w.ok(w.member(), answer(&ask, "p1"));
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1);
    assert_eq!(w.ask(&ask).state, AskState::Answered);

    for id in [&asker_any, &asker_by_id, &sibling_by_id, &item_by_id] {
        assert!(fired(&w, id), "{id} fires");
        assert_eq!(wake(&w, id).fired_at, Some(w.now));
        assert_eq!(fired_events_for(&applied.events, id), 1, "{id} fires once");
    }
    // The event that fired each is named on its `wake.fired`.
    let named = events_of(&applied.events, EventKind::WakeFired)
        .into_iter()
        .find(|e| e.row.id == sibling_by_id.as_str())
        .unwrap();
    assert_eq!(named.detail["event"], specific(&ask));
    assert_eq!(named.detail["thread"], sibling.as_str());

    assert_eq!(resolved_how(&w, &by_id, &specific(&ask)).as_deref(), Some("arrived"));
    assert_eq!(resolved_how(&w, &claimed, ANY).as_deref(), Some("arrived"));
    for item in [&by_id, &claimed, &with_wake] {
        let row = w.item(item);
        assert_eq!(row.open_waits().count(), 0, "{item} waits on nothing");
        assert_eq!(row.wake_due, None);
        assert_eq!(row.state, ItemState::Open);
    }
}

/// The bare name is the waiter's own asks: another ask of the same project
/// fires neither a sibling thread's wake nor an item nobody (or another
/// thread) holds. Only the asker's own do.
#[test]
fn the_bare_name_never_fires_for_another_threads_ask() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let guard = w.thread(Some(&launch), "Building the stage");
    let (unheld, _) = w.file(w.member(), item_under(&outcome, "Order the catering"));
    let (guarded, _) = w.file(w.member(), item_under(&outcome, "Build the stage"));
    w.claim(&guard, &guarded, HOUR).unwrap();

    // The guard waits on its own pending approval, by the bare name.
    let its_ask = one_part(&mut w, &guard);
    let guard_any = wake_thread(&mut w, &guard, ANY);
    wait_on(&mut w, &guarded, ANY);
    wait_on(&mut w, &unheld, ANY);
    let unheld_wake = wake_of_wait(&w, &unheld, ANY).id;
    let guarded_wake = wake_of_wait(&w, &guarded, ANY).id;

    // Another thread's ask in the same project, answered: nothing of the
    // guard's fires.
    let other = one_part(&mut w, &asker);
    let applied = w.ok(w.member(), answer(&other, "p1"));
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 1);
    assert!(events_of(&applied.events, EventKind::WakeFired).is_empty());
    assert!(events_of(&applied.events, EventKind::ItemWaitResolved).is_empty());
    for id in [&guard_any, &unheld_wake, &guarded_wake] {
        assert!(pending(&w, id), "{id} stays pending");
    }
    assert!(waits(&w, &guarded, ANY) && waits(&w, &unheld, ANY));

    // Its own ask, answered: its thread and the item it holds fire; the
    // item nobody holds still waits.
    w.ok(w.member(), answer(&its_ask, "p1"));
    assert!(fired(&w, &guard_any) && fired(&w, &guarded_wake));
    assert!(!waits(&w, &guarded, ANY));
    assert!(pending(&w, &unheld_wake));
    assert!(waits(&w, &unheld, ANY));
}

/// An event wait whose wake was cancelled by hand still resolves: the
/// open wait alone is unblocked by the answer.
#[test]
fn an_event_wait_without_its_wake_still_resolves() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    let ask = one_part(&mut w, &asker);
    wait_on(&mut w, &item, &specific(&ask));
    let its_wake = wake_of_wait(&w, &item, &specific(&ask));
    w.ok(
        w.member(),
        Command::WakeCancel(OnWake {
            wake: its_wake.id.clone(),
        }),
    );
    assert!(waits(&w, &item, &specific(&ask)));

    let applied = w.ok(w.member(), answer(&ask, "p1"));
    assert!(!waits(&w, &item, &specific(&ask)));
    let resolved = events_of(&applied.events, EventKind::ItemWaitResolved);
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].row.id, item.as_str());
    assert_eq!(resolved[0].detail["how"], "arrived");
    assert_eq!(resolved[0].detail["ready"], true);
    assert_eq!(wake(&w, &its_wake.id).state, WakeState::Cancelled);
}

/// A two-part ask: the first part's answer wakes nothing; the ask is
/// answered, and its wakes and waits fire, with the second.
#[test]
fn a_multi_part_ask_fires_only_once_every_required_part_is_answered() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let sibling = w.thread(Some(&launch), "Printing the flyers");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    let ask: AskId = made(&w.ok(
        w.member(),
        raise(&asker, vec![text_part("p1", true), text_part("p2", true), text_part("p3", false)]),
    ));
    let asker_any = wake_thread(&mut w, &asker, ANY);
    let sibling_by_id = wake_thread(&mut w, &sibling, &specific(&ask));
    wait_on(&mut w, &item, &specific(&ask));

    let first = w.ok(w.member(), answer(&ask, "p1"));
    assert_eq!(events_of(&first.events, EventKind::AskPartAnswered).len(), 1);
    assert!(events_of(&first.events, EventKind::AskAnswered).is_empty());
    assert!(events_of(&first.events, EventKind::WakeFired).is_empty());
    assert_eq!(w.ask(&ask).state, AskState::Open);
    assert!(pending(&w, &asker_any) && pending(&w, &sibling_by_id));
    assert!(waits(&w, &item, &specific(&ask)));

    let second = w.ok(w.member(), answer(&ask, "p2"));
    assert_eq!(events_of(&second.events, EventKind::AskAnswered).len(), 1);
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    assert!(fired(&w, &asker_any) && fired(&w, &sibling_by_id));
    assert!(!waits(&w, &item, &specific(&ask)));

    // The optional part, answered after: nothing fires again.
    let optional = w.ok(w.member(), answer(&ask, "p3"));
    assert!(events_of(&optional.events, EventKind::AskAnswered).is_empty());
    assert!(events_of(&optional.events, EventKind::WakeFired).is_empty());
}

/// An ask about its own item: the item's wakes and waits on either name
/// fire. One that closes on the answer is closed instead, its wakes
/// cancelled, not fired.
#[test]
fn an_asks_own_item_fires_and_one_that_closes_on_it_closes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let (own, _) = w.file(w.member(), item_under(&outcome, "Pick the venue"));
    let ask: AskId = made(&w.ok(w.member(), raise_about(Some(&asker), Some(&own), vec![text_part("p1", true)])));
    let own_any = wake_item(&mut w, &own, ANY);
    wait_on(&mut w, &own, &specific(&ask));
    w.ok(w.member(), answer(&ask, "p1"));
    assert!(fired(&w, &own_any));
    assert_eq!(resolved_how(&w, &own, &specific(&ask)).as_deref(), Some("arrived"));
    assert_eq!(w.item(&own).state, ItemState::Open);

    // An item that closes on its ask's answer.
    let mut closing = item_under(&outcome, "Confirm the venue");
    closing.closes_on = ClosesOn::Answer { ask: None };
    let (closes, _) = w.file(w.member(), closing);
    let ask: AskId = made(&w.ok(w.member(), raise_about(Some(&asker), Some(&closes), vec![text_part("p1", true)])));
    let by_id = wake_item(&mut w, &closes, &specific(&ask));
    let any = wake_item(&mut w, &closes, ANY);
    let applied = w.ok(w.member(), answer(&ask, "p1"));
    assert_eq!(w.item(&closes).state, ItemState::Closed);
    assert_eq!(w.ask(&ask).proved, vec![closes.clone()]);
    for id in [&by_id, &any] {
        assert_eq!(wake(&w, id).state, WakeState::Cancelled, "{id} is cancelled with its item");
        assert_eq!(fired_events_for(&applied.events, id), 0);
    }
}

/// A thread of one project asks about an item of another: the ask's own
/// name reaches both projects. A third project is refused, and so is a
/// sealed one; the bare name still reaches only the asker's own.
#[test]
fn an_ask_across_projects_reaches_both_and_no_other() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let fair = w.project("Autumn fair");
    let fair_outcome = w.outcome(&fair, "The fair");
    let third = w.project("Winter gala");
    let third_outcome = w.outcome(&third, "The gala");
    let vault = sealed_project(&mut w, "Client vault");
    let vault_outcome = w.outcome(&vault, "The client's work");

    let asker = w.thread(Some(&launch), "Booking the venue");
    let launch_peer = w.thread(Some(&launch), "Printing the flyers");
    let fair_peer = w.thread(Some(&fair), "Fair stalls");
    let third_peer = w.thread(Some(&third), "Gala seating");
    let sealed_peer = w.thread(Some(&vault), "Client's books");
    let (about, _) = w.file(w.member(), item_under(&fair_outcome, "Share the tents"));
    let (fair_item, _) = w.file(w.member(), item_under(&fair_outcome, "Rent the tents"));
    let (third_item, _) = w.file(w.member(), item_under(&third_outcome, "Seat the guests"));
    let (vault_item, _) = w.file(w.member(), item_under(&vault_outcome, "Close the books"));

    let ask: AskId = made(&w.ok(w.member(), raise_about(Some(&asker), Some(&about), vec![text_part("p1", true)])));
    // The asking thread's project, and the item's.
    let launch_by_id = wake_thread(&mut w, &launch_peer, &specific(&ask));
    let fair_by_id = wake_thread(&mut w, &fair_peer, &specific(&ask));
    wait_on(&mut w, &fair_item, &specific(&ask));
    // The bare name: another thread of either project is not the asker.
    let launch_any = wake_thread(&mut w, &launch_peer, ANY);
    let fair_any = wake_thread(&mut w, &fair_peer, ANY);

    // Neither a third project nor a sealed one may wait on it.
    for target in [on_thread(&third_peer), on_thread(&sealed_peer), on_item(&third_item), on_item(&vault_item)] {
        let refused = w.refused(w.member(), set_wake(target.clone(), &specific(&ask)));
        assert!(is_invalid(&refused), "{target:?}: {refused:?}");
    }
    for item in [&third_item, &vault_item] {
        let refused = w.refused(w.member(), add_wait(item, &specific(&ask)));
        assert!(is_invalid(&refused), "{item}: {refused:?}");
        assert_eq!(w.item(item).waits_on.len(), 0);
    }

    w.ok(w.member(), answer(&ask, "p1"));
    assert!(fired(&w, &launch_by_id) && fired(&w, &fair_by_id));
    assert!(!waits(&w, &fair_item, &specific(&ask)));
    assert!(pending(&w, &launch_any) && pending(&w, &fair_any));
}

/// An ask of no project: its own name reaches threads of no project, and
/// a project's thread may not wait on it; the bare name reaches only the
/// asker.
#[test]
fn an_ask_of_no_project_reaches_only_threads_of_no_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let in_project = w.thread(Some(&launch), "Booking the venue");
    let errand = w.thread(None, "A loose errand");
    let other = w.thread(None, "Another loose errand");
    let ask = one_part(&mut w, &errand);
    let errand_any = wake_thread(&mut w, &errand, ANY);
    let errand_by_id = wake_thread(&mut w, &errand, &specific(&ask));
    let other_by_id = wake_thread(&mut w, &other, &specific(&ask));
    let other_any = wake_thread(&mut w, &other, ANY);
    let refused = w.refused(w.member(), set_wake(on_thread(&in_project), &specific(&ask)));
    assert!(is_invalid(&refused), "{refused:?}");
    let project_any = wake_thread(&mut w, &in_project, ANY);

    w.ok(w.member(), answer(&ask, "p1"));
    assert!(fired(&w, &errand_any) && fired(&w, &errand_by_id) && fired(&w, &other_by_id));
    assert!(pending(&w, &other_any), "another thread's bare wake is not its ask");
    assert!(pending(&w, &project_any));
}

/// `ask.answer_many` answering two asks of one project: each ask's waiters
/// fire once, and the asker's bare wake once.
#[test]
fn answering_two_asks_at_once_fires_each_waiter_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let sibling = w.thread(Some(&launch), "Printing the flyers");
    let (claimed, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    w.claim(&asker, &claimed, HOUR).unwrap();
    let one = one_part(&mut w, &asker);
    let two = one_part(&mut w, &asker);
    let one_by_id = wake_thread(&mut w, &sibling, &specific(&one));
    let two_by_id = wake_thread(&mut w, &sibling, &specific(&two));
    let asker_any = wake_thread(&mut w, &asker, ANY);
    wait_on(&mut w, &claimed, ANY);
    let claimed_wake = wake_of_wait(&w, &claimed, ANY).id;

    let both = |ask: &AskId| OneAnswer {
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text {
            text: "The rooftop.".into(),
        },
        note: String::new(),
        expect_rev: None,
    };
    let applied = w.ok(
        w.member(),
        Command::AskAnswerMany(AskAnswerMany {
            retention_sources: Default::default(),
            kept_files: Vec::new(),
            answers: vec![both(&one), both(&two)],
            through: "web".into(),
        }),
    );
    assert_eq!(events_of(&applied.events, EventKind::AskAnswered).len(), 2);
    for id in [&one_by_id, &two_by_id, &asker_any, &claimed_wake] {
        assert!(fired(&w, id), "{id} fires");
        assert_eq!(fired_events_for(&applied.events, id), 1, "{id} fires once");
    }
    assert!(!waits(&w, &claimed, ANY));
    assert_eq!(events_of(&applied.events, EventKind::WakeFired).len(), 4);
}

/// A wake or wait set on an ask answered already fires at once; one on an
/// unknown ask, or one out of reach, is refused alike; one on a withdrawn
/// ask is refused.
#[test]
fn a_wake_or_wait_on_an_ask_answered_already_fires_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let sibling = w.thread(Some(&launch), "Printing the flyers");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    let ask = one_part(&mut w, &asker);
    w.ok(w.member(), answer(&ask, "p1"));

    let applied = wait_on(&mut w, &item, &specific(&ask));
    assert!(!waits(&w, &item, &specific(&ask)), "resolved at once");
    assert_eq!(resolved_how(&w, &item, &specific(&ask)).as_deref(), Some("arrived"));
    let its_wake = wake_of_wait(&w, &item, &specific(&ask));
    assert_eq!(its_wake.state, WakeState::Fired);
    assert_eq!(fired_events_for(&applied.events, &its_wake.id), 1);
    assert_eq!(w.item(&item).wake_due, None);

    let applied = w.ok(w.member(), set_wake(on_thread(&sibling), &specific(&ask)));
    let id: WakeId = made(&applied);
    assert!(fired(&w, &id));
    assert_eq!(fired_events_for(&applied.events, &id), 1);

    // An unknown ask, and one of another project, are refused alike.
    let unknown = "ask.answered:ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ";
    let refused = w.refused(w.member(), set_wake(on_thread(&sibling), unknown));
    assert!(is_invalid(&refused), "{refused:?}");
    let refused = w.refused(w.member(), add_wait(&item, unknown));
    assert!(is_invalid(&refused), "{refused:?}");
    let fair = w.project("Autumn fair");
    let elsewhere = w.thread(Some(&fair), "Fair stalls");
    let refused = w.refused(w.member(), set_wake(on_thread(&elsewhere), &specific(&ask)));
    assert!(is_invalid(&refused), "{refused:?}");

    // A withdrawn ask is never answered: refused, with why.
    let gone = one_part(&mut w, &asker);
    w.ok(
        w.member(),
        Command::AskWithdraw(AskWithdraw {
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            retention_sources: Default::default(),
            ask: gone.clone(),
            note: String::new(),
        }),
    );
    let refused = w.refused(w.member(), set_wake(on_thread(&sibling), &specific(&gone)));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let (other, _) = w.file(w.member(), item_under(&outcome, "Order the catering"));
    let refused = w.refused(w.member(), add_wait(&other, &specific(&gone)));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(w.item(&other).waits_on.len(), 0);

    // Any other event name is set as before, unchecked.
    wake_thread(&mut w, &sibling, "pr.merged");
}

fn item_wait(item: &ItemId, event: &str) -> Command {
    Command::ItemWait(ItemWait {
        item: item.clone(),
        on: vec![NewWait {
            on: WaitOn::Event {
                pattern: event.into(),
            },
            stuck_after: None,
            when: None,
            on_skip: Default::default(),
        }],
        replace: false,
    })
}

/// `item.wait`, the command a worker has, is checked as `wait.add` is: the
/// claimant's wait on an answered ask resolves at once; one on an unknown,
/// out-of-reach or withdrawn ask is refused and nothing is added.
#[test]
fn item_wait_checks_the_ask_and_fires_on_one_answered_already() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    w.claim(&asker, &item, HOUR).unwrap();
    let ask = one_part(&mut w, &asker);
    w.ok(w.member(), answer(&ask, "p1"));

    // The worker waits on its own answered ask, by its name and the bare one.
    let applied = w.ok(World::agent(&asker), item_wait(&item, &specific(&ask)));
    assert!(!waits(&w, &item, &specific(&ask)), "resolved at once");
    assert_eq!(resolved_how(&w, &item, &specific(&ask)).as_deref(), Some("arrived"));
    let its_wake = wake_of_wait(&w, &item, &specific(&ask));
    assert_eq!(its_wake.state, WakeState::Fired);
    assert_eq!(fired_events_for(&applied.events, &its_wake.id), 1);
    assert_eq!(w.item(&item).wake_due, None);

    // Refused, and nothing added: an unknown ask, one of another project,
    // and a withdrawn one.
    let before = w.item(&item).waits_on.len();
    let unknown = "ask.answered:ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ";
    let refused = w.refused(World::agent(&asker), item_wait(&item, unknown));
    assert!(is_invalid(&refused), "{refused:?}");
    let fair = w.project("Autumn fair");
    let elsewhere = w.thread(Some(&fair), "Fair stalls");
    let theirs = one_part(&mut w, &elsewhere);
    let refused = w.refused(World::agent(&asker), item_wait(&item, &specific(&theirs)));
    assert!(is_invalid(&refused), "{refused:?}");
    let gone = one_part(&mut w, &asker);
    w.ok(
        w.member(),
        Command::AskWithdraw(AskWithdraw {
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            retention_sources: Default::default(),
            ask: gone.clone(),
            note: String::new(),
        }),
    );
    let refused = w.refused(World::agent(&asker), item_wait(&item, &specific(&gone)));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(w.item(&item).waits_on.len(), before);

    // An open ask of its own: the wait stays open until it is answered.
    let open = one_part(&mut w, &asker);
    w.ok(World::agent(&asker), item_wait(&item, &specific(&open)));
    assert!(waits(&w, &item, &specific(&open)));
    w.ok(w.member(), answer(&open, "p1"));
    assert!(!waits(&w, &item, &specific(&open)));
}

/// An item filed already waiting on an answered ask has the wait resolved
/// as it is filed; one filed waiting on an ask out of its reach is refused
/// and not filed.
#[test]
fn item_file_checks_its_waits_on_asks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let ask = one_part(&mut w, &asker);
    w.ok(w.member(), answer(&ask, "p1"));

    let mut filing = item_under(&outcome, "Send the invites");
    filing.waits_on = vec![NewWait {
        on: WaitOn::Event {
            pattern: specific(&ask),
        },
        stuck_after: None,
        when: None,
        on_skip: Default::default(),
    }];
    let (item, _) = w.file(w.member(), filing);
    assert!(!waits(&w, &item, &specific(&ask)), "resolved as it is filed");
    assert_eq!(resolved_how(&w, &item, &specific(&ask)).as_deref(), Some("arrived"));
    assert_eq!(wake_of_wait(&w, &item, &specific(&ask)).state, WakeState::Fired);

    let fair = w.project("Autumn fair");
    let elsewhere = w.thread(Some(&fair), "Fair stalls");
    let theirs = one_part(&mut w, &elsewhere);
    let items = w.store.all::<Item>().unwrap().len();
    let mut filing = item_under(&outcome, "Order the catering");
    filing.waits_on = vec![NewWait {
        on: WaitOn::Event {
            pattern: specific(&theirs),
        },
        stuck_after: None,
        when: None,
        on_skip: Default::default(),
    }];
    let refused = w.refused(w.member(), Command::ItemFile(filing));
    assert!(is_invalid(&refused), "{refused:?}");
    assert_eq!(w.store.all::<Item>().unwrap().len(), items, "nothing is filed");
}

fn park(item: &ItemId, until: Option<Millis>, event: &str, epoch: Option<u64>) -> Command {
    Command::ItemPark(ItemPark {
        item: item.clone(),
        until,
        event: Some(event.into()),
        epoch,
    })
}

/// The epoch of the claim an item is under now.
fn epoch(w: &World, item: &ItemId) -> Option<u64> {
    w.item(item).claim.map(|claim| claim.epoch)
}

/// Every wake set on an item, of any state.
fn wakes_on(w: &World, item: &ItemId) -> Vec<Wake> {
    let target = on_item(item);
    w.store.all::<Wake>().unwrap().into_iter().filter(|wake| wake.target == target).collect()
}

/// A park refused leaves the item as it was: still `Open`, still claimed
/// by `holder`, and with no wake set on it.
fn left_as_it_was(w: &World, item: &ItemId, holder: &ThreadId) {
    let row = w.item(item);
    assert_eq!(row.state, ItemState::Open);
    assert_eq!(row.claim.as_ref().map(|claim| &claim.thread), Some(holder), "the claim is kept");
    assert!(wakes_on(w, item).is_empty(), "no wake is left behind");
}

/// `item.park` on `ask.answered:<ask>` is checked as `item.wait` is: the
/// claimant's park on an unknown ask, one of another project or a
/// withdrawn one is refused and leaves the item claimed, open and with no
/// wake. Any other event name parks unchecked, as before.
#[test]
fn item_park_checks_the_ask_and_a_refusal_leaves_the_item_as_it_was() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    w.claim(&asker, &item, HOUR).unwrap();
    let held = epoch(&w, &item);

    let unknown = "ask.answered:ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ";
    let refused = w.refused(World::agent(&asker), park(&item, None, unknown, held));
    assert!(is_invalid(&refused), "{refused:?}");
    left_as_it_was(&w, &item, &asker);

    let fair = w.project("Autumn fair");
    let elsewhere = w.thread(Some(&fair), "Fair stalls");
    let theirs = one_part(&mut w, &elsewhere);
    let refused = w.refused(World::agent(&asker), park(&item, None, &specific(&theirs), held));
    assert!(is_invalid(&refused), "{refused:?}");
    left_as_it_was(&w, &item, &asker);

    let gone = one_part(&mut w, &asker);
    w.ok(
        w.member(),
        Command::AskWithdraw(AskWithdraw {
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            retention_sources: Default::default(),
            ask: gone.clone(),
            note: String::new(),
        }),
    );
    let refused = w.refused(World::agent(&asker), park(&item, None, &specific(&gone), held));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    left_as_it_was(&w, &item, &asker);

    // Any other event name is set as before, unchecked.
    w.ok(World::agent(&asker), park(&item, None, "photos.arrived", held));
    assert_eq!(w.item(&item).state, ItemState::Later);
    assert_eq!(wakes_on(&w, &item).len(), 1);
}

/// B109 follow-up, Review 1 P2-1: an ask reaches an item its asker holds
/// the claim on, but a park gives that claim up. A thread outside the
/// item's project (no role, so it may claim any item) that asks with no
/// item reaches the item only through its claim: its park on that ask,
/// open or answered, would never be fired, so it is refused and the item
/// is left claimed and open.
#[test]
fn item_park_on_an_ask_that_reached_only_through_the_cleared_claim_is_refused() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Shoot the venue"));
    let outsider = w.thread(None, "Freelance photographer");
    w.claim(&outsider, &item, HOUR).unwrap();
    let held = epoch(&w, &item);
    let ask = one_part(&mut w, &outsider);
    assert_eq!(w.ask(&ask).item, None, "the ask is not about the item");

    let refused = w.refused(World::agent(&outsider), park(&item, None, &specific(&ask), held));
    assert!(is_invalid(&refused), "open: {refused:?}");
    left_as_it_was(&w, &item, &outsider);

    w.ok(w.member(), answer(&ask, "p1"));
    let refused = w.refused(World::agent(&outsider), park(&item, None, &specific(&ask), held));
    assert!(is_invalid(&refused), "answered: {refused:?}");
    left_as_it_was(&w, &item, &outsider);
}

/// The worker's own path: the claimant names its claim (`epoch`) and parks
/// on its own ask. On an open ask the item is parked (claim given up, its
/// wake pending) and comes back when the ask is answered. On an ask
/// answered already, even with a time too, it comes back at once: its wake
/// fires once, in the parking command, and nothing is left due.
#[test]
fn a_claimant_parks_on_its_own_ask_and_comes_back_on_its_answer() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");

    let (invites, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    w.claim(&asker, &invites, HOUR).unwrap();
    let open = one_part(&mut w, &asker);
    w.ok(World::agent(&asker), park(&invites, None, &specific(&open), epoch(&w, &invites)));
    let parked = w.item(&invites);
    assert_eq!(parked.state, ItemState::Later);
    assert!(parked.claim.is_none(), "a park gives up the claim");
    let wakes = wakes_on(&w, &invites);
    assert_eq!(wakes.len(), 1);
    assert!(pending(&w, &wakes[0].id));
    w.ok(w.member(), answer(&open, "p1"));
    assert_eq!(w.item(&invites).state, ItemState::Open, "back on its answer");
    assert!(fired(&w, &wakes[0].id));

    let caterer = w.thread(Some(&launch), "Ordering the catering");
    let (catering, _) = w.file(w.member(), item_under(&outcome, "Order the catering"));
    w.claim(&caterer, &catering, HOUR).unwrap();
    let answered = one_part(&mut w, &caterer);
    w.ok(w.member(), answer(&answered, "p1"));
    let applied = w.ok(
        World::agent(&caterer),
        park(&catering, Some(w.now + DAY), &specific(&answered), epoch(&w, &catering)),
    );
    let row = w.item(&catering);
    assert_eq!(row.state, ItemState::Open, "back at once");
    assert_eq!(row.wake_due, None, "its time is not left due");
    let wakes = wakes_on(&w, &catering);
    assert_eq!(wakes.len(), 1);
    assert!(fired(&w, &wakes[0].id));
    assert_eq!(fired_events_for(&applied.events, &wakes[0].id), 1);
}

/// A wake left pending on an answered ask (its project was paused when
/// the answer came) fires on the first tick once the project resumes.
#[test]
fn the_tick_fires_a_wake_left_on_an_answered_ask() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    let ask = one_part(&mut w, &asker);
    let left = wake_item(&mut w, &item, &specific(&ask));
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: launch.clone(),
            reason: "The budget is under review.".into(),
            keep: Keep::default(),
        }),
    );
    w.ok(w.member(), answer(&ask, "p1"));
    assert_eq!(w.ask(&ask).state, AskState::Answered);
    assert!(pending(&w, &left), "held while the project is paused");
    w.tick();
    assert!(pending(&w, &left), "still held on a tick while paused");

    w.ok(
        w.member(),
        Command::ProjectResume(OnProject {
            project: launch.clone(),
        }),
    );
    let events = w.tick();
    assert!(fired(&w, &left));
    assert_eq!(fired_events_for(&events, &left), 1);
    // Fired once: the next tick finds nothing left.
    let events = w.tick();
    assert_eq!(fired_events_for(&events, &left), 0);
}

/// A replayed answer, and a later ask's answer, fire no wake twice.
#[test]
fn a_replay_or_a_later_answer_does_not_fire_a_wake_twice() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let sibling = w.thread(Some(&launch), "Printing the flyers");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Send the invites"));
    w.claim(&asker, &item, HOUR).unwrap();
    let ask = one_part(&mut w, &asker);
    let by_id = wake_thread(&mut w, &sibling, &specific(&ask));
    let by_any = wake_thread(&mut w, &asker, ANY);
    wait_on(&mut w, &item, ANY);

    let member = w.member();
    let envelope = w.envelope(member, answer(&ask, "p1"));
    let first = w.store.apply(&envelope, w.now).unwrap();
    assert!(!first.replayed);
    assert_eq!(fired_events_for(&first.events, &by_id), 1);
    assert_eq!(fired_events_for(&first.events, &by_any), 1);
    let fired_at = wake(&w, &by_any).fired_at;
    let resolved_at = w.item(&item).waits_on[0].resolved.clone();
    let wake_rev = wake(&w, &by_any).rev;

    // The same answer again is a replay: it hands back what the first did
    // and runs nothing, so no wake is written or fired anew.
    w.pass(MINUTE);
    let again = w.store.apply(&envelope, w.now).unwrap();
    assert!(again.replayed);
    assert_eq!(again.revision, first.revision);
    assert_eq!(again.events, first.events);
    assert_eq!(wake(&w, &by_any).fired_at, fired_at);
    assert_eq!(wake(&w, &by_any).rev, wake_rev);

    // Another ask of the same asker, answered: the wake that fired stays as
    // it fired, and the resolved wait as it resolved.
    let next = one_part(&mut w, &asker);
    let later = w.ok(w.member(), answer(&next, "p1"));
    assert_eq!(fired_events_for(&later.events, &by_any), 0);
    assert!(events_of(&later.events, EventKind::ItemWaitResolved).is_empty());
    assert_eq!(wake(&w, &by_any).fired_at, fired_at);
    assert_eq!(w.item(&item).waits_on[0].resolved, resolved_at);
    // The two thread wakes and the item wait's own wake: three, each once.
    assert_eq!(
        w.store.all::<Wake>().unwrap().iter().filter(|wk| wk.state == WakeState::Fired).count(),
        3
    );
}

// ------------------------------------------- held conversations' asks (#7465 L3)

const OWNER_PHONE: &str = "+15550100";
const SENDBLUE: &str = "dev.pill.sendblue";
const GHOST_ASK: &str = "ask_01M9ZZZZZZZZZZZZZZZZZZZZZZ";

/// The owner's conversation with his assistant and two contacts'
/// conversations (Maya's and Noor's), on an iMessage line.
struct Lines {
    owner: ThreadId,
    maya: ThreadId,
    noor: ThreadId,
}

fn lines(w: &mut World) -> Lines {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: OWNER_PHONE.into() };
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(owner.clone()),
            ..ChannelAdd::default()
        }),
    );
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    let owner = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner))
        .expect("the owner's conversation")
        .id;
    let place = w.place("Guests", 4);
    let contact = |w: &mut World, name: &str, phone: &str, at: Millis| -> ThreadId {
        let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), format!("hi it's {name}"), at)));
        let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).unwrap().id;
        w.ok(
            w.member(),
            Command::AssistantContactApprove(ContactApprove {
                request,
                access: AccessChoice::preset(Tier::Trusted),
                runs_at: Some(RunsAt::Place(place.clone())),
                name: Some(name.into()),
                contact: None,
                confirm_preapproval: false,
                messages: Vec::new(),
                change_access: false,
            }),
        );
        let theirs = |w: &World| {
            w.store
                .all::<Thread>()
                .unwrap()
                .into_iter()
                .find(|t| t.contact_conversation() && t.assistant.as_ref().is_some_and(|tag| tag.contact_name == name))
        };
        if theirs(w).is_none() {
            w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "are you there?", at + 1)));
        }
        theirs(w).unwrap_or_else(|| panic!("{name}'s conversation")).id
    };
    let maya = contact(w, "Maya", "+15550111", 10);
    let noor = contact(w, "Noor", "+15550122", 20);
    Lines { owner, maya, noor }
}

/// A helper `parent` has, started by the member, in `project`.
fn helper_of(w: &mut World, parent: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// An item in no project owed by `thread`, held for agents.
fn owed_by(thread: &ThreadId, title: &str) -> ItemFile {
    ItemFile {
        retention_sources: Default::default(),
        target: None,
        id: None,
        project: None,
        outcome: None,
        thread: Some(thread.clone()),
        title: title.into(),
        body: String::new(),
        rank: None,
        holder: Some(Holder::Agent { role: None }),
        closes_on: ClosesOn::Manual,
        waits_on: Vec::new(),
        gate: Vec::new(),
        things: Vec::new(),
        source: None,
        claim: None,
        max_runs: None,
        place: None,
        paths: Vec::new(),
        repo: None,
        auto_dispatch: None,
        lanes: Vec::new(),
        touches: Vec::new(),
    }
}

/// `owed_by`, filed waiting on `event`.
fn owed_waiting(thread: &ThreadId, title: &str, event: &str) -> Command {
    let mut filing = owed_by(thread, title);
    filing.waits_on = vec![NewWait { on: WaitOn::Event { pattern: event.into() }, stuck_after: None, when: None, on_skip: Default::default() }];
    Command::ItemFile(filing)
}

/// One ask in each state a probe could tell apart: open, answered and
/// withdrawn, each raised by the member on `thread` or `item`.
struct Three {
    open: AskId,
    answered: AskId,
    withdrawn: AskId,
}

fn three(w: &mut World, thread: Option<&ThreadId>, item: Option<&ItemId>) -> Three {
    let one = |w: &mut World| -> AskId { made(&w.ok(w.member(), raise_about(thread, item, vec![text_part("p1", true)]))) };
    let (open, answered, withdrawn) = (one(w), one(w), one(w));
    w.ok(w.member(), answer(&answered, "p1"));
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: withdrawn.clone(), note: String::new() }));
    Three { open, answered, withdrawn }
}

/// Every wake and item, as the record holds them.
fn state(w: &World) -> serde_json::Value {
    serde_json::json!({
        "wakes": w.store.all::<Wake>().unwrap(),
        "items": w.store.all::<Item>().unwrap(),
    })
}

/// A command `make` builds for an event name.
type Make = Box<dyn Fn(&World, &str) -> Command>;

/// `make` on each of the three asks is refused word for word as on an ask
/// that is not there (the ask's id aside), and changes nothing: open,
/// answered and withdrawn read alike, so nothing is learned of the ask.
/// Returns the refusal, for its kind to be checked.
fn told_nothing(w: &mut World, what: &str, by: &Actor, asks: &Three, make: &Make) -> Rejected {
    let before = state(w);
    let command = make(w, &format!("ask.answered:{GHOST_ASK}"));
    let ghost = w.refused(by.clone(), command);
    let read = |r: &Rejected, id: &str| format!("{r} | {r:?}").replace(id, "<ask>");
    for (how, ask) in [("open", &asks.open), ("answered", &asks.answered), ("withdrawn", &asks.withdrawn)] {
        let command = make(w, &specific(ask));
        let refused = match w.send(by.clone(), command) {
            Ok(applied) => panic!("{what}, {how}: applied as {:?}", applied.output),
            Err(refused) => refused,
        };
        assert_eq!(read(&refused, ask.as_str()), read(&ghost, GHOST_ASK), "{what}: an {how} ask reads apart from one that is not there");
        assert_eq!(state(w), before, "{what}, {how}: the record changed");
    }
    ghost
}

/// Each way a thread sets a wake or wait on an event, for itself and the
/// item `item` it owes (claimed by it, for the park): `wake.set` on each,
/// `item.wait`, `wait.add`, `item.park` and `item.file`.
fn every_way(thread: &ThreadId, item: &ItemId) -> Vec<(&'static str, Make)> {
    let (t, i) = (thread.clone(), item.clone());
    let mut ways: Vec<(&'static str, Make)> = Vec::new();
    let tt = t.clone();
    ways.push(("wake.set on the thread", Box::new(move |_, e| set_wake(on_thread(&tt), e))));
    let ii = i.clone();
    ways.push(("wake.set on its item", Box::new(move |_, e| set_wake(on_item(&ii), e))));
    let ii = i.clone();
    ways.push(("item.wait", Box::new(move |_, e| item_wait(&ii, e))));
    let ii = i.clone();
    ways.push(("wait.add", Box::new(move |_, e| add_wait(&ii, e))));
    let ii = i.clone();
    ways.push(("item.park", Box::new(move |w, e| park(&ii, None, e, epoch(w, &ii)))));
    ways.push(("item.file", Box::new(move |_, e| owed_waiting(&t, &format!("Send the plan, on {e}"), e))));
    ways
}

/// A thread outside projects with an item it owes and holds the claim on.
fn home_with_item(w: &mut World, title: &str) -> (ThreadId, ItemId) {
    let home = w.thread(None, title);
    let (item, _) = w.file(w.member(), owed_by(&home, &format!("{title}: its errand")));
    w.claim(&home, &item, DAY).unwrap();
    (home, item)
}

/// L3: a thread outside projects learns nothing of an ask raised in the
/// owner's conversation with his assistant, which is held from it: by
/// every way it sets a wake or a wait (on itself, and on, or filing, an
/// item it owes), an open, answered or withdrawn one is refused word for
/// word as one that is not there, and nothing is set.
#[test]
fn a_home_thread_learns_nothing_of_the_owners_assistants_asks() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let asks = three(&mut w, Some(&owner), None);
    let (home, item) = home_with_item(&mut w, "Setting up");
    for (what, make) in every_way(&home, &item) {
        let refused = told_nothing(&mut w, &format!("home -> owner's assistant, {what}"), &World::agent(&home), &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }
}

/// L3: so too for an ask of a helper of the owner's assistant (outside
/// projects), one about an item a contact's conversation owes (a contact's
/// conversation raises none itself), and one of a sealed project's
/// thread's helper outside projects (behind the compartment's wall).
#[test]
fn a_home_thread_learns_nothing_of_held_or_sealed_asks_outside_projects() {
    let mut w = World::new();
    let Lines { owner, maya, .. } = lines(&mut w);
    let assistants_helper = helper_of(&mut w, &owner, None, "Look up the flights");
    let (mayas, _) = w.file(w.member(), owed_by(&maya, "Maya's errand"));
    let vault = sealed_project(&mut w, "Client A");
    let sealed = w.thread(Some(&vault), "Client A plans");
    let sealed_helper = helper_of(&mut w, &sealed, None, "Client A's errand");
    let cases = [
        ("an assistant's helper's ask", three(&mut w, Some(&assistants_helper), None)),
        ("an ask about a contact's item", three(&mut w, None, Some(&mayas))),
        ("a sealed root's helper's ask", three(&mut w, Some(&sealed_helper), None)),
    ];
    let (home, item) = home_with_item(&mut w, "Setting up");
    for (whose, asks) in &cases {
        for (what, make) in every_way(&home, &item) {
            let refused = told_nothing(&mut w, &format!("home -> {whose}, {what}"), &World::agent(&home), asks, &make);
            assert!(is_invalid(&refused), "{whose}, {what}: {refused:?}");
        }
    }
}

/// L3: a contact's conversation learns nothing of another contact's ask
/// or of the owner's assistant's, waking itself on them.
#[test]
fn a_contacts_conversation_learns_nothing_of_anothers_asks() {
    let mut w = World::new();
    let Lines { owner, maya, noor } = lines(&mut w);
    let (mayas, _) = w.file(w.member(), owed_by(&maya, "Maya's errand"));
    let cases = [("Maya's", three(&mut w, None, Some(&mayas))), ("the owner's assistant's", three(&mut w, Some(&owner), None))];
    let n = noor.clone();
    let make: Make = Box::new(move |_, e| set_wake(on_thread(&n), e));
    for (whose, asks) in &cases {
        told_nothing(&mut w, &format!("Noor -> {whose} ask, wake.set"), &World::agent(&noor), asks, &make);
    }
}

/// L3: a project's worker learns nothing of the owner's assistant's asks
/// through an item of its project that the assistant holds the claim on
/// (which the asks reach): the caller must see the ask too. Nor by the
/// bare `ask.answered`, which names no ask and so checks no caller: set on
/// that item, it never fires on the assistant's answer, since an item no
/// thread owes is seen by its project's work only for the bare name
/// (`#9018` P2-1).
#[test]
fn a_worker_learns_nothing_of_the_assistants_asks_through_its_claim() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let worker = w.thread(Some(&launch), "Print quotes");
    let mut filing = item_under(&outcome, "Book the venue");
    filing.holder = Some(Holder::Agent { role: None });
    let (shared, _) = w.file(w.member(), filing);
    w.claim(&owner, &shared, DAY).unwrap();
    let asks = three(&mut w, Some(&owner), None);
    let ways: Vec<(&str, Make)> = vec![
        ("wake.set on the item", {
            let i = shared.clone();
            Box::new(move |_, e| set_wake(on_item(&i), e))
        }),
        ("item.wait", {
            let i = shared.clone();
            Box::new(move |_, e| item_wait(&i, e))
        }),
        ("wait.add", {
            let i = shared.clone();
            Box::new(move |_, e| add_wait(&i, e))
        }),
    ];
    for (what, make) in ways {
        let refused = told_nothing(&mut w, &format!("worker -> owner's assistant, {what}"), &World::agent(&worker), &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }

    // The bare name: set by the worker on the shared item, by `wake.set`
    // and `item.wait`, it is accepted (it names no ask) and stays pending
    // through the assistant's answer and the tick.
    let bare: WakeId = made(&w.ok(World::agent(&worker), set_wake(on_item(&shared), ANY)));
    w.ok(World::agent(&worker), item_wait(&shared, ANY));
    assert!(waits(&w, &shared, ANY), "the premise: the worker's bare wait is set");
    assert_eq!(w.item(&shared).claim.as_ref().map(|c| &c.thread), Some(&owner), "the premise: the assistant still holds the claim");
    let ask = one_part(&mut w, &owner);
    w.ok(w.member(), answer(&ask, "p1"));
    w.tick();
    assert!(pending(&w, &bare), "the assistant's answer woke the worker's bare wake on the shared item");
    assert!(waits(&w, &shared, ANY), "the assistant's answer resolved the worker's bare wait on the shared item");
    assert_eq!(resolved_how(&w, &shared, ANY), None);
}

/// A routine that runs now, of `scope`.
fn running_routine(w: &mut World, scope: serde_json::Value, name: &str) -> RoutineId {
    let create = serde_json::json!({
        "scope": scope,
        "name": name,
        "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    });
    let command = serde_json::from_value(serde_json::json!({ "name": "routine.create", "args": create })).expect("a command");
    let routine: RoutineId = made(&w.ok(w.member(), command));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// The owner's assistant's own routine on the iMessage line, that runs now.
fn owners_routine(w: &mut World, name: &str) -> RoutineId {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::AssistantRoutineUpsert(RoutineUpsert {
            routine: None,
            name: name.into(),
            owner: None,
            line: "imessage".into(),
            when: RoutineWhen::Manual,
            text: "Send the plan".into(),
            on: true,
            model: None,
            harness: None,
            effort: None,
            target: None,
            to: None,
            speed: None,
        }),
    ));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    routine
}

/// L3: a workspace routine, not the owner's assistant's, learns nothing of
/// his assistant's asks: waking a thread outside projects or filing an
/// item it owes, both of which the asks would otherwise reach.
#[test]
fn a_workspace_routine_learns_nothing_of_the_assistants_asks() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let asks = three(&mut w, Some(&owner), None);
    let home = w.thread(None, "Setting up");
    let routine = Actor::Routine { routine: running_routine(&mut w, serde_json::json!({ "kind": "workspace" }), "Workspace nightly") };
    let h = home.clone();
    let wake: Make = Box::new(move |_, e| set_wake(on_thread(&h), e));
    let h = home.clone();
    let file: Make = Box::new(move |_, e| owed_waiting(&h, &format!("Send the plan, on {e}"), e));
    for (what, make) in [("wake.set", wake), ("item.file", file)] {
        let refused = told_nothing(&mut w, &format!("workspace routine -> owner's assistant, {what}"), &routine, &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }
}

/// L3 (`#9018` P2-3): a workspace routine learns nothing of the owner's
/// assistant's asks through an open project's item the assistant holds
/// the claim on. The target sees the asks (the claimant raised them), so
/// it is the routine's own sight (`Viewer::routine`) alone that refuses,
/// word for word as an ask that is not there.
#[test]
fn a_workspace_routine_learns_nothing_of_the_assistants_asks_through_its_claim() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let mut filing = item_under(&outcome, "Book the venue");
    filing.holder = Some(Holder::Agent { role: None });
    let (shared, _) = w.file(w.member(), filing);
    w.claim(&owner, &shared, DAY).unwrap();
    let asks = three(&mut w, Some(&owner), None);
    let i = shared.clone();
    let make: Make = Box::new(move |_, e| set_wake(on_item(&i), e));
    // The premise: the member, held only to what the target sees, wires
    // the shared item to the assistant's open ask.
    let wire = make(&w, &specific(&asks.open));
    let premise = w.send(w.member(), wire);
    assert!(premise.is_ok(), "the premise: the shared item sees the assistant's ask: {premise:?}");
    let routine = Actor::Routine { routine: running_routine(&mut w, serde_json::json!({ "kind": "workspace" }), "Workspace nightly") };
    let refused = told_nothing(&mut w, "workspace routine -> owner's assistant, wake.set on the shared item", &routine, &asks, &make);
    assert!(is_invalid(&refused), "{refused:?}");
}

/// L3, the late side-channel. Filing an item to close on an ask's answer
/// is refused (`66ef82215`: only the hub fires that event), word for word
/// alike for the owner's assistant's open, answered and withdrawn asks and
/// for one that is not there, and nothing is filed. And an item from a
/// record before that refusal, owed by a thread outside projects and
/// closing on his assistant's ask (its own wake on it), is never woken by
/// the ask's answer, nor by the tick: what the answer reaches is what sees
/// the ask.
#[test]
fn an_item_closing_on_a_held_ask_is_never_woken_by_its_answer() {
    // A store on a file, so a row from before is written as it was kept.
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pill-held-ask-close-{}-{run}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut w = World::with(pill_record::SqliteStore::open(&path).expect("a store on a file opens"));
    let Lines { owner, .. } = lines(&mut w);
    let home = w.thread(None, "Setting up");

    // Filing to close on the ask's answer is refused, open, answered,
    // withdrawn and missing alike.
    let asks = three(&mut w, Some(&owner), None);
    let h = home.clone();
    let close_on: Make = Box::new(move |_, e| {
        let mut filing = owed_by(&h, "Know when he answers");
        filing.closes_on = ClosesOn::Event { pattern: e.into() };
        Command::ItemFile(filing)
    });
    let refused = told_nothing(&mut w, "home -> an item closing on the owner's assistant's ask", &World::agent(&home), &asks, &close_on);
    assert!(is_invalid(&refused), "{refused:?}");

    // A row from before: filed on another event, then written as it was
    // kept then (its `closes_on` and its own wake on the held ask's answer).
    let ask = one_part(&mut w, &owner);
    let event = specific(&ask);
    let mut filing = owed_by(&home, "Know when he answers");
    filing.closes_on = ClosesOn::Event { pattern: "venue.booked".into() };
    let (item, _) = w.file(World::agent(&home), filing);
    let raw = rusqlite::Connection::open(&path).expect("the store's file opens");
    raw.execute(
        "UPDATE r_item SET body = json_set(body, '$.closes_on.pattern', ?1) WHERE id = ?2",
        [event.as_str(), item.as_str()],
    )
    .expect("the item is rewritten");
    let rewritten = raw
        .execute(
            "UPDATE r_wake SET event = ?1, body = json_set(body, '$.event', ?1) WHERE target_id = ?2 AND event = 'venue.booked'",
            [event.as_str(), item.as_str()],
        )
        .expect("its wake is rewritten");
    assert_eq!(rewritten, 1, "the premise: the item's own wake on its event");
    drop(raw);
    assert_eq!(w.item(&item).closes_on, ClosesOn::Event { pattern: event.clone() }, "the premise: a row from before");
    let its_wake = wake_of_wait(&w, &item, &event).id;

    w.ok(w.member(), answer(&ask, "p1"));
    w.tick();
    w.pass(HOUR);
    w.tick();
    assert!(pending(&w, &its_wake), "the held ask's answer woke the home thread's item");
    assert_eq!(w.item(&item).state, ItemState::Open, "the item closed on a held ask");
    drop(w);
    let _ = std::fs::remove_file(&path);
}

/// L3: the member wiring a thread outside projects, or an item it owes, to
/// the owner's assistant's ask is refused as for an ask that is not there:
/// what the answer reaches must see the ask.
#[test]
fn the_member_wires_no_home_thread_or_item_to_a_held_ask() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let asks = three(&mut w, Some(&owner), None);
    let (home, item) = home_with_item(&mut w, "Setting up");
    let member = w.member();
    for (what, make) in every_way(&home, &item).into_iter().filter(|(what, _)| *what != "item.park") {
        let refused = told_nothing(&mut w, &format!("member -> home, owner's assistant, {what}"), &member, &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }
}

/// Whether every wake set on `event` fired, and there is one.
fn all_fired(w: &World, event: &str) -> bool {
    let on: Vec<Wake> = w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.event.as_deref() == Some(event)).collect();
    !on.is_empty() && on.iter().all(|wk| wk.state == WakeState::Fired)
}

/// `by` waits by `make` on a fresh open ask of `asker` (set, and fired by
/// its answer), on one answered already (fired at once), and on a
/// withdrawn one (refused as such). `ready` readies the item first.
fn waits_on_its_own(w: &mut World, what: &str, by: &Actor, asker: &ThreadId, make: &Make, ready: &dyn Fn(&mut World)) {
    let asks = three(w, Some(asker), None);
    ready(w);
    let command = make(w, &specific(&asks.open));
    let set = w.send(by.clone(), command);
    assert!(set.is_ok(), "{what}, open: {set:?}");
    assert!(!all_fired(w, &specific(&asks.open)), "{what}, open: fired before its answer");
    w.ok(w.member(), answer(&asks.open, "p1"));
    assert!(all_fired(w, &specific(&asks.open)), "{what}, open: not fired on its answer");
    ready(w);
    let command = make(w, &specific(&asks.answered));
    let set = w.send(by.clone(), command);
    assert!(set.is_ok(), "{what}, answered: {set:?}");
    assert!(all_fired(w, &specific(&asks.answered)), "{what}, answered: not fired at once");
    ready(w);
    let command = make(w, &specific(&asks.withdrawn));
    let refused = w.refused(by.clone(), command);
    assert!(matches!(refused, Rejected::Conflict { .. }), "{what}, withdrawn: {refused:?}");
}

/// The thread holds the claim on the item, taking it again when a park or
/// an answer gave it up.
fn claimed(thread: &ThreadId, item: &ItemId) -> impl Fn(&mut World) {
    let (t, i) = (thread.clone(), item.clone());
    move |w: &mut World| {
        if w.item(&i).claim.is_none() {
            w.claim(&t, &i, DAY).unwrap();
        }
    }
}

/// Still set as before: the owner's assistant on its own asks and its
/// helper's, by every way, on itself and an item it owes; its helper on
/// its asks; and a thread outside projects on another's.
#[test]
fn the_owners_assistant_and_its_helpers_still_wait_on_their_asks() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let helper = helper_of(&mut w, &owner, None, "Look up the flights");
    let (item, _) = w.file(w.member(), owed_by(&owner, "Plan the trip"));
    for (what, make) in every_way(&owner, &item) {
        let ready = claimed(&owner, &item);
        waits_on_its_own(&mut w, &format!("owner's assistant, own ask, {what}"), &World::agent(&owner), &owner, &make, &ready);
        waits_on_its_own(&mut w, &format!("owner's assistant, its helper's ask, {what}"), &World::agent(&owner), &helper, &make, &ready);
    }
    let h = helper.clone();
    let make: Make = Box::new(move |_, e| set_wake(on_thread(&h), e));
    waits_on_its_own(&mut w, "helper, the assistant's ask", &World::agent(&helper), &owner, &make, &|_| {});

    let (home, home_item) = home_with_item(&mut w, "Setting up");
    let other = w.thread(None, "Tidying up");
    for (what, make) in every_way(&home, &home_item) {
        let ready = claimed(&home, &home_item);
        waits_on_its_own(&mut w, &format!("home, another home's ask, {what}"), &World::agent(&home), &other, &make, &ready);
    }
}

/// Still set as before: the owner's assistant holding the claim on an open
/// project's item waits there on its own ask; the owner's assistant's own
/// routine wakes an item his assistant owes on its asks.
#[test]
fn the_assistant_on_a_claimed_item_and_its_routine_still_wait() {
    let mut w = World::new();
    let Lines { owner, .. } = lines(&mut w);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let mut filing = item_under(&outcome, "Book the venue");
    filing.holder = Some(Holder::Agent { role: None });
    let (shared, _) = w.file(w.member(), filing);
    let i = shared.clone();
    let make: Make = Box::new(move |_, e| item_wait(&i, e));
    let ready = claimed(&owner, &shared);
    waits_on_its_own(&mut w, "owner's assistant, its claimed project item, item.wait", &World::agent(&owner), &owner, &make, &ready);

    let routine = Actor::Routine { routine: owners_routine(&mut w, "My plan") };
    let (owed, _) = w.file(w.member(), owed_by(&owner, "Plan the trip"));
    let i = owed.clone();
    let make: Make = Box::new(move |_, e| set_wake(on_item(&i), e));
    waits_on_its_own(&mut w, "owner's routine, an item his assistant owes, wake.set", &routine, &owner, &make, &|_| {});
}

// ------------------------------- items left across a sealed wall (#8446)

/// A discussion of an open project (its Hive role is dropped as it leaves,
/// where a project role's thread could not move), holding the claim on
/// `item`, moved by the member into the sealed `vault`: the item stays in the open project,
/// across the wall from the thread that holds it (and, when it owes it,
/// from the thread that owes it). The premise is checked.
fn moved_behind_the_wall(w: &mut World, thread: &ThreadId, item: &ItemId, launch: &ProjectId, vault: &ProjectId) {
    w.claim(thread, item, DAY).unwrap();
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(vault.clone()) }));
    let row = w.item(item);
    assert_eq!(row.project.as_ref(), Some(launch), "the premise: the item stays in the open project");
    assert_eq!(row.claim.as_ref().map(|c| &c.thread), Some(thread), "the premise: the moved thread still holds its claim");
}

/// The ways the member wires an item to an ask by name.
fn item_ways(item: &ItemId) -> Vec<(&'static str, Make)> {
    let mut ways: Vec<(&'static str, Make)> = Vec::new();
    let i = item.clone();
    ways.push(("wake.set on the item", Box::new(move |_, e| set_wake(on_item(&i), e))));
    let i = item.clone();
    ways.push(("item.wait", Box::new(move |_, e| item_wait(&i, e))));
    let i = item.clone();
    ways.push(("wait.add", Box::new(move |_, e| add_wait(&i, e))));
    ways
}

/// `#8446` (1): an open project's item owed by a thread now behind a
/// sealed wall is seen by that thread only so long as the item's project
/// sees it. So its sealed asks, which the thread sees as its own and whose
/// claim it holds, are refused on the item word for word as asks that are
/// not there, and a bare `ask.answered` wake on the item never fires on
/// their answer.
#[test]
fn an_open_item_owed_by_a_thread_moved_behind_a_sealed_wall_learns_nothing_of_its_asks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let vault = sealed_project(&mut w, "Client A");
    let mover = w.discussion(&launch, "Print quotes");
    let (item, _) = w.file(w.member(), owed_by(&mover, "Print the posters"));
    moved_behind_the_wall(&mut w, &mover, &item, &launch, &vault);
    assert_eq!(w.item(&item).thread.as_ref(), Some(&mover), "the premise: the moved thread still owes the item");

    let bare = wake_item(&mut w, &item, ANY);
    let asks = three(&mut w, Some(&mover), None);
    let member = w.member();
    for (what, make) in item_ways(&item) {
        let refused = told_nothing(&mut w, &format!("member -> open item owed behind the wall, {what}"), &member, &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }
    let ask = one_part(&mut w, &mover);
    w.ok(w.member(), answer(&ask, "p1"));
    w.tick();
    assert!(pending(&w, &bare), "a sealed ask's answer woke an open project's item");
}

/// `#8446` (2): an open project's item owed by no thread, claimed by a
/// thread now behind a sealed wall, learns nothing of that thread's asks
/// through its claim, by name or bare.
#[test]
fn an_open_item_claimed_by_a_thread_moved_behind_a_sealed_wall_learns_nothing_of_its_asks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch");
    let vault = sealed_project(&mut w, "Client A");
    let mover = w.discussion(&launch, "Print quotes");
    let mut filing = item_under(&outcome, "Book the venue");
    filing.holder = Some(Holder::Agent { role: None });
    let (item, _) = w.file(w.member(), filing);
    moved_behind_the_wall(&mut w, &mover, &item, &launch, &vault);
    assert!(w.item(&item).thread.is_none(), "the premise: no thread owes the item");

    let bare = wake_item(&mut w, &item, ANY);
    let asks = three(&mut w, Some(&mover), None);
    let member = w.member();
    for (what, make) in item_ways(&item) {
        let refused = told_nothing(&mut w, &format!("member -> open item claimed behind the wall, {what}"), &member, &asks, &make);
        assert!(is_invalid(&refused), "{what}: {refused:?}");
    }
    let ask = one_part(&mut w, &mover);
    w.ok(w.member(), answer(&ask, "p1"));
    w.tick();
    assert!(pending(&w, &bare), "a sealed ask's answer woke an open project's item through its claim");
}

/// Still set as before, wholly inside a sealed compartment: a sealed
/// project's thread waits on its own asks on an item it owes there, and on
/// one of its project's it holds the claim on (both on the same side of
/// the wall).
#[test]
fn a_sealed_thread_still_waits_on_its_asks_on_its_own_projects_items() {
    let mut w = World::new();
    let vault = sealed_project(&mut w, "Client A");
    let outcome = w.outcome(&vault, "The filing");
    let sealed = w.thread(Some(&vault), "Client A plans");
    let (owed, _) = w.file(w.member(), owed_by(&sealed, "Draft the filing"));
    assert_eq!(w.item(&owed).project.as_ref(), Some(&vault), "the premise: the item it owes is in the sealed project");
    let mut filing = item_under(&outcome, "Send the filing");
    filing.holder = Some(Holder::Agent { role: None });
    let (claimed_only, _) = w.file(w.member(), filing);
    for (whose, item) in [("an item it owes", &owed), ("an item it holds the claim on", &claimed_only)] {
        for (what, make) in item_ways(item) {
            let ready = claimed(&sealed, item);
            waits_on_its_own(&mut w, &format!("sealed thread, {whose}, {what}"), &World::agent(&sealed), &sealed, &make, &ready);
        }
    }
}

// ------------------------------------------- the asker, told its answer once

fn wanted(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// The messages waiting in a thread's queue under a stem (`told:`, `wake:`).
fn queued_on(w: &World, thread: &ThreadId, stem: &str) -> Vec<QueuedMessage> {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued.into_iter().filter(|m| m.id.starts_with(stem)).collect()
}

/// What reached a thread under a stem in these events: each steer into its
/// turn and each message queued for it, by the text it said (a message
/// joined to one waiting says nothing here).
fn reached<'a>(events: &'a [Event], thread: &ThreadId, stem: &str) -> Vec<&'a Event> {
    events
        .iter()
        .filter(|e| matches!(e.kind, EventKind::ThreadSteered | EventKind::ThreadMessageQueued))
        .filter(|e| e.row.id == thread.as_str() && e.detail["message"].as_str().is_some_and(|m| m.starts_with(stem)))
        .collect()
}

/// The thread that asked is told its answer by the answer itself, in the
/// answerer's words: its wakes on the answer fire, and say nothing more.
/// Another thread's wakes on it, two of them, tell it once. So whether the
/// threads rest or their turns run. A wake set on the ask once answered
/// still tells the asker.
#[test]
fn the_asker_told_its_answer_has_its_wakes_fired_with_no_second_message() {
    for running in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let asker = w.thread(Some(&launch), "Booking the venue");
        let sibling = w.thread(Some(&launch), "Printing the flyers");
        let ask = one_part(&mut w, &asker);
        let asker_any = wake_thread(&mut w, &asker, ANY);
        let asker_by_id = wake_thread(&mut w, &asker, &specific(&ask));
        let first = wake_thread(&mut w, &sibling, &specific(&ask));
        // Due some day too: the very same wake again would be `first`.
        let second: WakeId = made(&w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: on_thread(&sibling), due_at: Some(w.now + 30 * DAY), event: Some(specific(&ask)) })));
        if running {
            for thread in [&asker, &sibling] {
                assert_eq!(turn_aside(w.hub(wanted(thread)).unwrap().output), Output::Started);
            }
        }

        let applied = w.ok(w.member(), answer(&ask, "p1"));
        assert_eq!(events_of(&applied.events, EventKind::WakeFired).len(), 4, "running {running}: {:?}", applied.events);
        for id in [&asker_any, &asker_by_id, &first, &second] {
            assert!(fired(&w, id), "{id} fires");
            assert_eq!(fired_events_for(&applied.events, id), 1, "{id} fires once");
        }

        // The asker: its answer, once, and no wake message beside it.
        let told = reached(&applied.events, &asker, "told:");
        let words = told.iter().any(|e| e.detail["text"].as_str().is_some_and(|t| t.contains("The rooftop.")))
            || queued_on(&w, &asker, "told:").iter().any(|m| m.text.contains("The rooftop."));
        assert!(words, "running {running}: the asker hears the answer: {:?}", applied.events);
        assert!(told.len() <= 1, "running {running}: {told:?}");
        if running {
            assert_eq!(events_of(&applied.events, EventKind::ThreadSteered).iter().filter(|e| e.row.id == asker.as_str()).count(), told.len());
        }
        assert!(reached(&applied.events, &asker, "wake:").is_empty(), "running {running}: a second message: {:?}", applied.events);
        assert!(queued_on(&w, &asker, "wake:").is_empty(), "running {running}");

        // The sibling: both wakes, in one message or one steer.
        let woke = reached(&applied.events, &sibling, "wake:");
        assert_eq!(woke.len(), 1, "running {running}: {:?}", applied.events);
        assert_eq!(woke[0].kind, if running { EventKind::ThreadSteered } else { EventKind::ThreadMessageQueued });
        let wakes = woke[0].detail["wakes"].as_array().expect("every wake it stands for").clone();
        assert_eq!(wakes.len(), 2, "{:?}", woke[0].detail);
        for id in [&first, &second] {
            assert!(wakes.contains(&serde_json::json!(id)), "{wakes:?}");
        }
        let waiting = queued_on(&w, &sibling, "wake:");
        if running {
            assert!(waiting.is_empty(), "{waiting:?}");
            let text = woke[0].detail["text"].as_str().unwrap();
            assert!(text.contains(&format!("Your wake {first} fired")) && text.contains(&format!("Your wake {second} fired")), "{text}");
        } else {
            assert_eq!(waiting.len(), 1, "{waiting:?}");
            assert_eq!(waiting[0].text.lines().count(), 2, "{}", waiting[0].text);
        }

        // Answered already: a wake set on it now fires at once, and tells.
        let set = w.ok(w.member(), set_wake(on_thread(&asker), &specific(&ask)));
        let late: WakeId = made(&set);
        assert!(fired(&w, &late));
        let woke = reached(&set.events, &asker, "wake:");
        assert_eq!(woke.len(), 1, "running {running}: {:?}", set.events);
        assert_eq!(woke[0].detail["wake"], late.as_str(), "{:?}", woke[0].detail);
    }
}

/// Positive control: a harness's own ask, answered in words its node hands
/// it, tells the thread nothing itself, so its wakes on the answer do, in
/// one message.
#[test]
fn an_asker_told_nothing_of_its_answer_still_hears_its_wakes_once() {
    let mut w = World::new();
    let asker = w.thread(None, "Cleaning the build");
    let ask: AskId = made(&w.hub(raise(&asker, vec![text_part("p1", true)])).unwrap());
    assert_eq!(w.ask(&ask).from, AskFrom::Harness);
    let any = wake_thread(&mut w, &asker, ANY);
    let by_id = wake_thread(&mut w, &asker, &specific(&ask));

    let applied = w.ok(w.member(), answer(&ask, "p1"));
    assert!(fired(&w, &any) && fired(&w, &by_id));
    assert!(reached(&applied.events, &asker, "told:").is_empty(), "its node hands it the answer: {:?}", applied.events);
    assert!(queued_on(&w, &asker, "told:").iter().all(|m| !m.text.contains("The rooftop.")));
    let woke = reached(&applied.events, &asker, "wake:");
    assert_eq!(woke.len(), 1, "{:?}", applied.events);
    let waiting = queued_on(&w, &asker, "wake:");
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    for id in [&any, &by_id] {
        assert!(waiting[0].text.contains(&format!("Your wake {id} fired")), "{}", waiting[0].text);
    }
}

/// The asker's answer joins a told message still waiting in its queue,
/// which says nothing of itself (`told_anyway`): its quiet wakes on the
/// answer say so of that message (`coalesced`), so a thread at rest, one
/// parked by a stop and started again too, is wanted on it. Still one told
/// message, both answers in it, and no wake message.
#[test]
fn an_answer_joining_a_told_message_still_waiting_says_so_for_its_quiet_wakes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let asker = w.thread(Some(&launch), "Booking the venue");
    let first = one_part(&mut w, &asker);
    let second = one_part(&mut w, &asker);
    let by_id = wake_thread(&mut w, &asker, &specific(&second));
    w.ok(w.member(), answer(&first, "p1"));
    let told = queued_on(&w, &asker, "told:");
    assert_eq!(told.len(), 1, "{told:?}");
    let told_id = told[0].id.clone();
    assert!(pending(&w, &by_id));

    // Parked by a stop, and started again: its told message kept.
    w.ok(w.member(), Command::ProjectStop(ProjectPause { project: launch.clone(), reason: "Stopped".into(), keep: Keep::default() }));
    w.ok(w.member(), Command::ProjectStart(OnProject { project: launch.clone() }));
    assert_eq!(queued_on(&w, &asker, "told:").len(), 1, "kept through the stop");

    let applied = w.ok(w.member(), answer(&second, "p1"));
    assert!(fired(&w, &by_id));
    assert_eq!(fired_events_for(&applied.events, &by_id), 1);
    let told = queued_on(&w, &asker, "told:");
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].id, told_id, "joined");
    assert_eq!(told[0].text.matches("The rooftop.").count(), 2, "both answers: {}", told[0].text);
    assert!(queued_on(&w, &asker, "wake:").is_empty(), "a wake message beside it");
    assert!(reached(&applied.events, &asker, "wake:").is_empty(), "{:?}", applied.events);
    let said: Vec<&Event> = events_of(&applied.events, EventKind::ThreadMessageQueued).into_iter().filter(|e| e.row.id == asker.as_str()).collect();
    assert_eq!(said.len(), 1, "{:?}", applied.events);
    assert_eq!(said[0].detail["coalesced"], true, "{:?}", said[0].detail);
    assert_eq!(said[0].detail["message"], told_id.as_str(), "{:?}", said[0].detail);
    assert_eq!(said[0].detail["wake"], by_id.as_str(), "{:?}", said[0].detail);
    assert!(events_of(&applied.events, EventKind::ThreadSteered).is_empty());
    assert_eq!(turn_aside(w.hub(wanted(&asker)).unwrap().output), Output::Started);
}
