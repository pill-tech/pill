//! An item's close fires what waits on it: pending wakes and open event
//! waits on `item.closed:<item>` (`itm_01MAPX6C6685JVBZP728MQ637W`).
//!
//! `wake.set`, `item.wait`, `wait.add`, `item.park` and `item.file` take the
//! name of an item the caller sees and whose close reaches the target: a
//! thread that sees it, never a contact's conversation; or another item
//! whose every side sees it. Any other item, one that is not there and the
//! target itself are refused alike, word for word, open, closed or dropped,
//! so nothing is learned of an item out of sight. The bare `item.closed` is
//! refused everywhere, as is reporting either name on a thing or filing an
//! item that closes on one.
//!
//! One set on an item closed already fires at once. One dropped is refused,
//! and a drop lets go of what waited: wakes cancelled (a park's time half
//! kept), waits resolved, each thread told once. So a helper whose wake it
//! was settles, and the parent waiting for it is woken. The one that dropped
//! it is told nothing, and keeps the time half of its own wake. What is left
//! of a wake or a park carries the routine's mark it was set with, never
//! that of who ended it (invariant 9); what a skip tells carries the mark of
//! whoever set it off.
//!
//! The tick settles what is left on an item that is over: a record from
//! before the hub fired these, or one a paused project held.
//!
//! Run with `cargo test -p pill-record --test items item_closed_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, TOLD};

const GHOST: &str = "itm_01JD0000000000000000000000";
const BARE: &str = "item.closed";
/// What a record from before is rewritten from ([`Kept::before`]).
const ORDINARY: &str = "venue.booked";

// ------------------------------------------------------------ fixtures

fn closed(item: &ItemId) -> String {
    format!("{BARE}:{item}")
}

fn on_thread(thread: &ThreadId) -> WakeTarget {
    WakeTarget::Thread { thread: thread.clone() }
}

fn on_item(item: &ItemId) -> WakeTarget {
    WakeTarget::Item { item: item.clone() }
}

fn set_wake(target: WakeTarget, due_at: Option<Millis>, event: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target, due_at, event: Some(event.into()) })
}

fn wake_on(w: &mut World, target: WakeTarget, event: &str) -> WakeId {
    made(&w.ok(w.member(), set_wake(target, None, event)))
}

fn on_event(event: &str) -> NewWait {
    NewWait { on: WaitOn::Event { pattern: event.into() }, stuck_after: None, when: None, on_skip: OnSkip::Satisfy }
}

fn wait_add(item: &ItemId, event: &str) -> Command {
    Command::WaitAdd(WaitAdd {
        retention_sources: Default::default(),
        waiter: Waiter::Item { item: item.clone() },
        on: WaitOn::Event { pattern: event.into() },
        why: "Goes on once the other is done.".into(),
        stuck_after: None,
    })
}

fn item_wait(item: &ItemId, event: &str) -> Command {
    Command::ItemWait(ItemWait { item: item.clone(), on: vec![on_event(event)], replace: false })
}

fn park(item: &ItemId, until: Option<Millis>, event: &str, epoch: Option<u64>) -> Command {
    Command::ItemPark(ItemPark { item: item.clone(), until, event: Some(event.into()), epoch })
}

fn drop_item(item: &ItemId) -> Command {
    Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: item.clone(), note: "Not needed after all".into() })
}

fn wake(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().expect("the wake is there")
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().expect("the thread is there")
}

fn pending_on(w: &World, target: &WakeTarget) -> Vec<Wake> {
    w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending && wk.target == *target).collect()
}

/// How the item's wait on the event was resolved; none while it is open.
fn resolved(w: &World, item: &ItemId, event: &str) -> Option<String> {
    let row = w.item(item);
    let wait = row.waits_on.iter().find(|wt| matches!(&wt.on, WaitOn::Event { pattern } if pattern == event)).expect("the wait is there");
    wait.resolved.as_ref().map(|r| r.how.clone())
}

/// The hub's messages waiting for `of` whose id starts with `stem`.
fn queued(w: &World, of: &ThreadId, stem: &str) -> Vec<String> {
    thread(w, of).queued.into_iter().filter(|m| m.id.starts_with(stem) && matches!(m.by, Actor::Hub)).map(|m| m.text).collect()
}

fn count(events: &[Event], kind: EventKind, id: &str) -> usize {
    events_of(events, kind).iter().filter(|e| e.row.id == id).count()
}

/// Every wake, item and thread, as the record holds them.
fn state(w: &World) -> serde_json::Value {
    serde_json::json!({
        "wakes": w.store.all::<Wake>().unwrap(),
        "items": w.store.all::<Item>().unwrap(),
        "threads": w.store.all::<Thread>().unwrap(),
    })
}

fn pause(w: &mut World, project: &ProjectId) {
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "The budget is under review.".into(), keep: Keep::default() }));
}

fn go_on(w: &mut World, project: &ProjectId) {
    w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

/// A project with an item another waits for, one that waits, and a worker.
struct Launch {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    dep: ItemId,
    waiter: ItemId,
    worker: ThreadId,
}

fn launch_in(mut w: World) -> Launch {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The kit ships");
    let (dep, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (waiter, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let worker = w.thread(Some(&project), "Write the kit");
    Launch { w, project, outcome, dep, waiter, worker }
}

fn launch() -> Launch {
    launch_in(World::new())
}

/// A command built for an event name.
type Make = Box<dyn Fn(&World, &str) -> Command>;

/// Each of the five commands that set a wake or a wait on an event, on
/// `item` (or filing one like it under `outcome`), and `wake.set` on
/// `thread`.
fn every_way(thread: &ThreadId, item: &ItemId, outcome: &OutcomeId) -> Vec<(&'static str, Make)> {
    let (t, o) = (thread.clone(), outcome.clone());
    let (a, b, c, d) = (item.clone(), item.clone(), item.clone(), item.clone());
    vec![
        ("wake.set on a thread", Box::new(move |_, e| set_wake(on_thread(&t), None, e))),
        ("wake.set on an item", Box::new(move |_, e| set_wake(on_item(&a), None, e))),
        ("item.wait", Box::new(move |_, e| item_wait(&b, e))),
        ("wait.add", Box::new(move |_, e| wait_add(&c, e))),
        ("item.park", Box::new(move |w, e| park(&d, None, e, w.item(&d).claim.map(|held| held.epoch)))),
        ("item.file", Box::new(move |_, e| Command::ItemFile(ItemFile { waits_on: vec![on_event(e)], ..item_under(&o, &format!("Send it, on {e}")) }))),
    ]
}

/// A record in a file, with a second connection to write to it as a hub
/// from before `item.closed:<item>` was fired left it.
struct Kept {
    dir: std::path::PathBuf,
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Kept {
    fn new(name: &str) -> (Kept, World) {
        let dir = std::env::temp_dir().join(format!("pill-item-closed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let w = World::with(SqliteStore::open(dir.join("record.db")).unwrap());
        (Kept { dir }, w)
    }

    fn raw(&self) -> rusqlite::Connection {
        let raw = rusqlite::Connection::open(self.dir.join("record.db")).unwrap();
        raw.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        raw
    }

    /// Every wake and wait set on [`ORDINARY`] is on `event` instead: what
    /// `wake.set` and the rest took before they checked it.
    fn before(&self, event: &str) {
        let raw = self.raw();
        let wakes = raw.execute("UPDATE r_wake SET event = ?1, body = json_set(body, '$.event', ?1) WHERE event = ?2", [event, ORDINARY]).unwrap();
        assert!(wakes > 0, "the premise: a wake was set");
        raw.execute("UPDATE wait_edge SET on_id = ?1 WHERE on_kind = 'event' AND on_id = ?2", [event, ORDINARY]).unwrap();
        raw.execute("UPDATE r_item SET body = replace(body, ?2, ?1) WHERE instr(body, ?2) > 0", [event, ORDINARY]).unwrap();
    }
}

// ------------------------------------------------------------ the close

/// A close fires each pending wake on it and resolves each wait, once: a
/// thread hears it once however many of its wakes fired, and nothing fires
/// again on the tick or when the item closes a second time.
#[test]
fn a_close_fires_the_wakes_and_waits_on_it_once() {
    let Launch { mut w, project, outcome, dep, waiter, worker } = launch();
    let event = closed(&dep);
    let (parked, _) = w.file(w.member(), item_under(&outcome, "Send the invoice"));
    let (other, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    let sibling = w.thread(Some(&project), "Print the flyers");
    let first = wake_on(&mut w, on_thread(&worker), &event);
    let timed: WakeId = made(&w.ok(w.member(), set_wake(on_thread(&worker), Some(START + DAY), &event)));
    let elsewhere = wake_on(&mut w, on_thread(&sibling), &closed(&other));
    w.ok(w.member(), wait_add(&waiter, &event));
    w.ok(w.member(), park(&parked, None, &event, None));
    assert_eq!(w.item(&parked).state, ItemState::Later);

    let done = w.close(&dep, "Printed.");
    for id in [&first, &timed] {
        assert_eq!(wake(&w, id).state, WakeState::Fired);
        assert_eq!(count(&done.events, EventKind::WakeFired, id.as_str()), 1);
    }
    let told = queued(&w, &worker, "wake:");
    assert_eq!(told.len(), 1, "one message for both wakes: {told:?}");
    assert_eq!(told[0].matches(&format!("the event `{event}` arrived")).count(), 2, "{told:?}");
    assert_eq!(resolved(&w, &waiter, &event).as_deref(), Some("arrived"));
    assert_eq!(w.item(&parked).state, ItemState::Open, "back from its park");
    assert_eq!(wake(&w, &elsewhere).state, WakeState::Pending, "another item's close is not this one's");

    let again = w.tick();
    assert!(events_of(&again, EventKind::WakeFired).is_empty(), "{again:?}");
    w.ok(w.member(), Command::ItemReopen(ItemNote { retention_sources: Default::default(), item: dep.clone(), note: "One more run".into() }));
    let again = w.close(&dep, "Printed again.");
    assert!(events_of(&again.events, EventKind::WakeFired).is_empty());
}

/// Set on an item closed already, by each command: fired at once, nothing
/// left pending.
#[test]
fn what_is_set_on_a_closed_item_fires_at_once() {
    let Launch { mut w, dep, outcome, worker, .. } = launch();
    w.close(&dep, "Printed.");
    let event = closed(&dep);

    let on_worker = w.ok(w.member(), set_wake(on_thread(&worker), None, &event));
    let id: WakeId = made(&on_worker);
    assert_eq!(wake(&w, &id).state, WakeState::Fired);
    assert_eq!(queued(&w, &worker, "wake:").len(), 1);

    let fresh = |w: &mut World, title: &str| w.file(w.member(), item_under(&outcome, title)).0;
    let woken = fresh(&mut w, "By a wake");
    let id = wake_on(&mut w, on_item(&woken), &event);
    assert_eq!(wake(&w, &id).state, WakeState::Fired);

    let waiting = fresh(&mut w, "By item.wait");
    w.ok(w.member(), item_wait(&waiting, &event));
    let added = fresh(&mut w, "By wait.add");
    w.ok(w.member(), wait_add(&added, &event));
    let (filed, _) = w.file(w.member(), ItemFile { waits_on: vec![on_event(&event)], ..item_under(&outcome, "By item.file") });
    for item in [&waiting, &added, &filed] {
        assert_eq!(resolved(&w, item, &event).as_deref(), Some("arrived"), "{}", w.item(item).title);
        assert!(pending_on(&w, &on_item(item)).is_empty(), "{}", w.item(item).title);
    }

    let parked = fresh(&mut w, "By item.park");
    w.ok(w.member(), park(&parked, Some(START + DAY), &event, None));
    assert_eq!(w.item(&parked).state, ItemState::Open, "back at once");
    assert!(pending_on(&w, &on_item(&parked)).is_empty(), "its time half goes with the park");
}

// ------------------------------------------------------------ refusals

/// The bare name is refused by every command that sets a wake or a wait,
/// with space around it too, and says how to name the item. So are the item
/// itself and a dropped one. Nothing is written.
#[test]
fn the_bare_name_the_item_itself_and_a_dropped_item_are_refused() {
    let Launch { mut w, dep, outcome, waiter, worker, .. } = launch();
    w.ok(w.member(), drop_item(&dep));
    let before = state(&w);
    for (what, make) in every_way(&worker, &waiter, &outcome) {
        for bare in [BARE, " item.closed ", "\titem.closed\n"] {
            let command = make(&w, bare);
            let refused = w.refused(w.member(), command);
            assert!(matches!(refused, Rejected::Invalid { .. }), "{what}, `{bare}`: {refused:?}");
            assert!(refused.to_string().contains("`item.closed:<item_id>`"), "{what}, `{bare}`: {refused}");
        }
        let command = make(&w, &closed(&dep));
        let refused = w.refused(w.member(), command);
        assert!(matches!(refused, Rejected::Conflict { .. }), "{what}: {refused:?}");
        assert!(refused.to_string().contains("was dropped and will never close"), "{what}: {refused}");
        // A name with space before it is no event anything would fire.
        let command = make(&w, &format!(" {}", closed(&waiter)));
        assert!(matches!(w.refused(w.member(), command), Rejected::Invalid { .. }), "{what}: a name kept with its space");
    }
    for (what, make) in every_way(&worker, &waiter, &outcome).into_iter().skip(1).take(4) {
        let command = make(&w, &closed(&waiter));
        let refused = w.refused(w.member(), command);
        assert!(refused.to_string().contains("names no item whose close reaches it"), "{what}, itself: {refused}");
    }
    assert_eq!(state(&w), before);
}

/// Only the hub fires these names: a report of one is refused, whether the
/// thing is there or not, and no item closes on one.
#[test]
fn no_report_names_them_and_no_item_closes_on_them() {
    let Launch { mut w, dep, outcome, worker, .. } = launch();
    let id = wake_on(&mut w, on_thread(&worker), &closed(&dep));
    for name in [BARE.to_owned(), closed(&dep), format!("{BARE}:")] {
        for by in [w.member(), World::agent(&worker), Actor::Hub] {
            let refused = w.refused(
                by.clone(),
                Command::ThingReport(ThingReport { thing: "thg_01JD0000000000000000000000".parse().unwrap(), state: None, version: None, event: Some(name.clone()), check: None }),
            );
            assert!(refused.to_string().contains("only the hub fires, when an item closes"), "{by:?}, `{name}`: {refused}");
        }
        let refused = w.refused(w.member(), Command::ItemFile(ItemFile { closes_on: ClosesOn::Event { pattern: name.clone() }, ..item_under(&outcome, "Close with it") }));
        assert!(matches!(refused, Rejected::Invalid { .. }), "`{name}`: {refused:?}");
        let said = refused.to_string();
        assert!(said.contains("item_wait") && said.contains("item.closed:<item_id>"), "`{name}`: {said}");
    }
    assert_eq!(wake(&w, &id).state, WakeState::Pending);
}

// ------------------------------------------------------------ walls

/// An item in a sealed compartment, open, closed or dropped, reads from
/// outside as one that is not there: to a worker setting anything of its
/// own on it, and to the member wiring open work to it. Nothing is written.
/// Inside the compartment it is waited on as any other.
#[test]
fn a_sealed_items_state_is_never_told_outside() {
    let Launch { mut w, outcome, waiter, worker, dep, .. } = launch();
    w.claim(&worker, &waiter, DAY).unwrap();
    let vault = sealed_project(&mut w, "Client A");
    let filings = w.outcome(&vault, "The filings");
    let sealed = |w: &mut World, title: &str| w.file(w.member(), item_under(&filings, title)).0;
    let (open, over, gone) = (sealed(&mut w, "Open"), sealed(&mut w, "Closed"), sealed(&mut w, "Dropped"));
    w.close(&over, "Filed.");
    w.ok(w.member(), drop_item(&gone));

    let before = state(&w);
    for (who, by) in [("its worker", World::agent(&worker)), ("the member", w.member())] {
        for (what, make) in every_way(&worker, &waiter, &outcome) {
            let command = make(&w, &format!("{BARE}:{GHOST}"));
            let ghost = w.refused(by.clone(), command);
            assert!(matches!(ghost, Rejected::Invalid { .. }), "{who}, {what}: {ghost:?}");
            for (how, item) in [("open", &open), ("closed", &over), ("dropped", &gone)] {
                let command = make(&w, &closed(item));
                let refused = w.refused(by.clone(), command);
                let read = |r: &Rejected, id: &str| format!("{r} | {r:?}").replace(id, "<item>");
                assert_eq!(read(&refused, item.as_str()), read(&ghost, GHOST), "{who}, {what}: the {how} item reads apart from one that is not there");
            }
        }
    }
    // Nor is open work waited on from inside.
    let inside = w.thread(Some(&vault), "Client A's books");
    let refused = w.refused(World::agent(&inside), set_wake(on_thread(&inside), None, &closed(&dep)));
    assert!(refused.to_string().contains("names no item whose close reaches it"), "{refused}");
    let after = state(&w);
    assert_eq!((&after["wakes"], &after["items"]), (&before["wakes"], &before["items"]));

    let id: WakeId = made(&w.ok(World::agent(&inside), set_wake(on_thread(&inside), None, &closed(&open))));
    w.close(&open, "Filed.");
    assert_eq!(wake(&w, &id).state, WakeState::Fired);
}

/// A wake or wait left across a wall (its project sealed since it was set)
/// is reached by neither the close nor the sweep, nor told of a drop.
#[test]
fn a_wall_raised_since_keeps_the_close_from_what_waited() {
    for dropped in [false, true] {
        let Launch { mut w, dep, project, .. } = launch();
        let other = w.project("The office move");
        let moves = w.outcome(&other, "The move");
        let (theirs, _) = w.file(w.member(), item_under(&moves, "Pack the desks"));
        let mover = w.thread(Some(&other), "Packing");
        let id = wake_on(&mut w, on_thread(&mover), &closed(&dep));
        w.ok(w.member(), wait_add(&theirs, &closed(&dep)));
        let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "The launch's".into(), sealed: true })));
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project, compartment: Some(compartment) }));

        let done = if dropped { w.ok(w.member(), drop_item(&dep)) } else { w.close(&dep, "Printed.") };
        let mut events = done.events;
        events.extend(w.tick());
        assert_eq!(wake(&w, &id).state, WakeState::Pending, "dropped: {dropped}");
        assert_eq!(resolved(&w, &theirs, &closed(&dep)), None, "dropped: {dropped}");
        assert!(thread(&w, &mover).queued.is_empty(), "dropped: {dropped}");
        assert!(!events.iter().any(|e| [mover.as_str(), theirs.as_str(), id.as_str()].contains(&e.row.id.as_str())), "dropped: {dropped}: {events:?}");
    }
}

/// A contact's conversation is told nothing of the workspace's items: a
/// wake on it is refused as for an item that is not there, and one a record
/// from before holds is not fired.
#[test]
fn a_contacts_conversation_is_never_reached() {
    let (kept, w) = Kept::new("contact");
    let Launch { mut w, dep, .. } = launch_in(w);
    let contact: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Noor".into(), addresses: Vec::new(), place: None, projects: Vec::new() })));
    let mut create = new_thread(None, "Noor on iMessage");
    create.origin = Some(ThreadOrigin::Channel { channel: "iMessage".into(), contact });
    let theirs: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let refused = w.refused(w.member(), set_wake(on_thread(&theirs), None, &closed(&dep)));
    let ghost = w.refused(w.member(), set_wake(on_thread(&theirs), None, &format!("{BARE}:{GHOST}")));
    assert_eq!(refused.to_string().replace(dep.as_str(), GHOST), ghost.to_string());

    let id = wake_on(&mut w, on_thread(&theirs), ORDINARY);
    kept.before(&closed(&dep));
    w.close(&dep, "Printed.");
    w.tick();
    assert_eq!(wake(&w, &id).state, WakeState::Pending);
    assert!(thread(&w, &theirs).queued.is_empty());
}

// ------------------------------------------------------------ a drop

/// An item dropped lets go of what waited on its close: each wake cancelled
/// once, each thread told once (never the one that dropped it, nor an
/// archived one), the wait resolved, a park's time half kept, and an item
/// parked on the close alone back open.
#[test]
fn a_drop_lets_go_of_what_waited_and_tells_each_thread_once() {
    let Launch { mut w, project, outcome, dep, waiter, worker } = launch();
    let event = closed(&dep);
    let hive = w.hive(&project);
    let left = w.thread(Some(&project), "Print the flyers");
    let fresh = |w: &mut World, title: &str| w.file(w.member(), item_under(&outcome, title)).0;
    let (alone, timed) = (fresh(&mut w, "Send the invoice"), fresh(&mut w, "Book the venue"));
    let until = START + DAY;
    let mut wakes = vec![
        wake_on(&mut w, on_thread(&worker), &event),
        made(&w.ok(w.member(), set_wake(on_thread(&worker), Some(until), &event))),
        wake_on(&mut w, on_thread(&hive), &event),
        wake_on(&mut w, on_thread(&left), &event),
    ];
    w.ok(w.member(), wait_add(&waiter, &event));
    w.ok(w.member(), park(&alone, None, &event, None));
    w.ok(w.member(), park(&timed, Some(until), &event, None));
    for item in [&waiter, &alone, &timed] {
        wakes.extend(pending_on(&w, &on_item(item)).into_iter().map(|wk| wk.id));
    }
    // Archived with its wake pending, as a record may hold it.
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: left.clone() }));

    let done = w.ok(World::agent(&hive), drop_item(&dep));
    for id in &wakes {
        assert_eq!(wake(&w, id).state, WakeState::Cancelled, "{:?}", wake(&w, id));
    }
    let said = events_of(&done.events, EventKind::WakeCancelled);
    assert!(said.iter().all(|e| e.detail["why"] == "dropped" && e.detail["item"] == dep.as_str()), "{said:?}");
    let told = queued(&w, &worker, TOLD);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].matches(&format!("({dep}) was dropped and will never close. Your wake on `{event}` was cancelled.")).count(), 1, "{told:?}");
    assert!(!queued(&w, &hive, TOLD).iter().any(|text| text.contains("was cancelled")), "the one that dropped it knows");
    assert!(queued(&w, &left, TOLD).is_empty(), "archived");

    assert_eq!(resolved(&w, &waiter, &event).as_deref(), Some("dropped"));
    let back = w.item(&alone);
    assert_eq!((back.state, back.wake_due), (ItemState::Open, None));
    let woken = events_of(&done.events, EventKind::ItemWoken);
    assert_eq!(woken.len(), 1, "{woken:?}");
    assert_eq!((woken[0].row.id.as_str(), &woken[0].detail["why"]), (alone.as_str(), &serde_json::json!("item_dropped")));

    let kept = pending_on(&w, &on_item(&timed));
    assert_eq!(kept.iter().map(|wk| (wk.due_at, wk.event.clone())).collect::<Vec<_>>(), vec![(Some(until), None)], "its time stands alone");
    assert_eq!((w.item(&timed).state, w.item(&timed).wake_due), (ItemState::Later, Some(until)));
    w.now = until;
    w.tick();
    assert_eq!(w.item(&timed).state, ItemState::Open);
}

/// An item the hub skips by rule is said `skipped`, and the thread whose
/// close set the skip off is told of its own wake: it dropped nothing.
#[test]
fn a_skip_tells_the_thread_whose_close_set_it_off() {
    let Launch { mut w, outcome, dep, waiter, worker, .. } = launch();
    let skips = NewWait { on_skip: OnSkip::Satisfy, when: Some(WaitCondition { result_in: vec!["changes_requested".into()], ..Default::default() }), ..waits_on_item(&dep) };
    let (fix, _) = w.file(w.member(), ItemFile { waits_on: vec![skips], ..item_under(&outcome, "Fix the kit") });
    let id: WakeId = made(&w.ok(w.member(), set_wake(on_thread(&worker), Some(START + DAY), &closed(&fix))));
    w.ok(w.member(), wait_add(&waiter, &closed(&fix)));
    approves(&mut w, &worker, &dep);
    assert_eq!(w.item(&fix).state, ItemState::Dropped, "the premise: skipped");
    assert_eq!(wake(&w, &id).state, WakeState::Cancelled);
    assert_eq!(resolved(&w, &waiter, &closed(&fix)).as_deref(), Some("skipped"));
    let told = queued(&w, &worker, TOLD);
    assert_eq!(told.iter().map(|text| text.matches(&format!("({fix}) was skipped and will never close")).count()).sum::<usize>(), 1, "{told:?}");
    assert!(pending_on(&w, &on_thread(&worker)).is_empty(), "told, so nothing of it is kept");
}

/// `by` claims `item` and closes it as `approve`.
fn approves(w: &mut World, by: &ThreadId, item: &ItemId) -> Applied {
    w.claim(by, item, DAY).unwrap();
    let epoch = w.item(item).claim.map(|held| held.epoch);
    w.ok(
        World::agent(by),
        Command::ItemClose(ItemClose {
            retention_sources: Default::default(),
            item: item.clone(),
            proof: ProofOf::Manual { note: "Read it.".into() },
            version: None,
            epoch,
            result: Some("approve".into()),
            tags: Vec::new(),
        }),
    )
}

/// An item that goes on only if `dep` closes as `changes_requested`.
fn fix_of(w: &mut World, outcome: &OutcomeId, dep: &ItemId) -> ItemId {
    let on = NewWait { when: Some(WaitCondition { result_in: vec!["changes_requested".into()], ..Default::default() }), ..waits_on_item(dep) };
    w.file(w.member(), ItemFile { waits_on: vec![on], ..item_under(outcome, "Fix the kit") }).0
}

/// A routine of the project and the thread its run turns in.
fn routine_thread(w: &mut World, project: &ProjectId) -> (RoutineId, ThreadId) {
    let routine: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: project.clone() },
            name: "Morning round".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Go over the kit.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    let its = w.store.all::<Thread>().unwrap().into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine: of, .. } if *of == routine));
    (routine, its.expect("its thread").id)
}

/// `asker`'s open ask, on `item` when one is given.
fn raise(w: &mut World, asker: &ThreadId, item: Option<&ItemId>) -> AskId {
    let args = serde_json::json!({
        "thread": asker,
        "item": item,
        "title": "Matte or gloss?",
        "context": "The kit is printed this week; the answer decides which stock is ordered.",
        "parts": [{ "id": "p1", "kind": "text", "question": "Which finish?" }],
    });
    made(&w.ok(World::agent(asker), serde_json::from_value(serde_json::json!({ "name": "ask.raise", "args": args })).unwrap()))
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw {
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        retention_sources: Default::default(),
        ask: ask.clone(),
        note: String::new(),
    })
}

/// An event that will never come once `dep` is dropped, or once an ask of
/// `asker`'s is withdrawn: its name, and the command that ends it so.
fn ends_by(w: &mut World, asker: &ThreadId, dep: &ItemId, dropped: bool) -> (String, Command) {
    if dropped {
        return (closed(dep), drop_item(dep));
    }
    let ask = raise(w, asker, None);
    (format!("ask.answered:{ask}"), withdraw(&ask))
}

/// Invariant 9: a skip a routine's run set off tells each thread as that
/// run's doing, of its wake on the skipped item and of its ask on it alike;
/// one a person's thread set off, as nobody's.
#[test]
fn a_skip_is_told_as_the_run_whose_close_set_it_off() {
    for by_routine in [true, false] {
        let Launch { mut w, project, outcome, dep, worker, .. } = launch();
        let fix = fix_of(&mut w, &outcome, &dep);
        let asker = w.thread(Some(&project), "Print the flyers");
        let ask = raise(&mut w, &asker, Some(&fix));
        let id = wake_on(&mut w, on_thread(&worker), &closed(&fix));
        let (mark, closer) = if by_routine {
            let (routine, its) = routine_thread(&mut w, &project);
            (Some(routine), its)
        } else {
            (None, w.thread(Some(&project), "Reviewing"))
        };
        approves(&mut w, &closer, &dep);
        assert_eq!((w.item(&fix).state, wake(&w, &id).state), (ItemState::Dropped, WakeState::Cancelled), "the premise: skipped");
        assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its ask went with it");
        for (who, says) in [(&worker, format!("({fix}) was skipped and will never close")), (&asker, format!("({ask}) was withdrawn"))] {
            let told: Vec<QueuedMessage> = thread(&w, who).queued.into_iter().filter(|m| m.text.contains(&says)).collect();
            assert_eq!(told.len(), 1, "routine {by_routine}, `{says}`: {told:?}");
            assert_eq!(told[0].from_routine, mark, "routine {by_routine}, `{says}`");
        }
    }
}

/// A Hive thread whose close set off a skip is told by no check-in of a
/// wait the skip resolved: it is the one acting. Set off by a worker, Hive
/// hears of it.
#[test]
fn a_skip_a_hive_thread_set_off_opens_no_check_in_for_the_waits_it_resolved() {
    for by_hive in [true, false] {
        let Launch { mut w, project, outcome, dep, waiter, worker } = launch();
        let hive = w.hive(&project);
        let fix = fix_of(&mut w, &outcome, &dep);
        w.ok(w.member(), wait_add(&waiter, &closed(&fix)));
        // Held besides, so the wait resolved leaves it not ready.
        let hold = HoldSet { retention_sources: Default::default(), id: None, reason: "Until the venue is booked".into(), releases: Releases::Go { member: None }, items: vec![waiter.clone()] };
        w.ok(w.member(), Command::HoldSet(hold));
        let done = approves(&mut w, if by_hive { &hive } else { &worker }, &dep);
        assert_eq!(resolved(&w, &waiter, &closed(&fix)).as_deref(), Some("skipped"), "the premise");
        let said = events_of(&done.events, EventKind::HiveTold).into_iter().filter(|e| e.detail["why"].as_str().is_some_and(|why| why.starts_with("A wait resolved"))).count();
        assert_eq!(said, usize::from(!by_hive), "by Hive {by_hive}: {:?}", done.events);
    }
}

/// Invariant 9: the time half kept of a wake, and an item back from a park,
/// are the doing of the routine's run that set them, whoever drops the item
/// or withdraws the ask; set by a person, they are nobody's, though a
/// routine's run is what ended it.
#[test]
fn what_is_left_of_a_wake_keeps_the_mark_of_who_set_it_alone() {
    for (set_by_run, ended_by_run, dropped) in (0..8).map(|n| (n & 1 == 0, n & 2 == 0, n & 4 == 0)) {
        let what = format!("set by a run {set_by_run}, ended by one {ended_by_run}, dropped {dropped}");
        let Launch { mut w, project, outcome, dep, waiter: timed, .. } = launch();
        let (parked, _) = w.file(w.member(), item_under(&outcome, "Send the invoice"));
        let (routine, its) = routine_thread(&mut w, &project);
        let (event, over) = ends_by(&mut w, &its, &dep, dropped);
        let who = |w: &World, run: bool| if run { World::agent(&its) } else { w.member() };
        let mark = set_by_run.then(|| routine.clone());

        let setter = who(&w, set_by_run);
        w.ok(setter.clone(), set_wake(on_item(&timed), Some(START + DAY), &event));
        w.ok(setter, park(&parked, None, &event, None));
        for item in [&timed, &parked] {
            assert_eq!(w.item(item).from_routine, None, "{what}: the premise: a person's item");
            assert_eq!(pending_on(&w, &on_item(item)).iter().map(|wk| wk.from_routine.clone()).collect::<Vec<_>>(), std::slice::from_ref(&mark), "{what}: the premise");
        }

        let done = w.ok(who(&w, ended_by_run), over);
        let kept = pending_on(&w, &on_item(&timed));
        assert_eq!(kept.iter().map(|wk| (wk.due_at, wk.event.clone(), wk.from_routine.clone())).collect::<Vec<_>>(), [(Some(START + DAY), None, mark.clone())], "{what}");
        assert_eq!((w.item(&parked).state, w.item(&parked).from_routine), (ItemState::Open, mark.clone()), "{what}");
        let woken = events_of(&done.events, EventKind::ItemWoken);
        assert_eq!(woken.len(), 1, "{what}: {woken:?}");
        assert_eq!(woken[0].detail.get("routine").cloned(), mark.as_ref().map(|m| serde_json::json!(m)), "{what}: {:?}", woken[0]);
    }
}

/// A thread that itself drops the item (or withdraws the ask) its own wake
/// is on is told nothing of it, and still wakes at the time it set. One that
/// settles itself, its ask going with it, leaves no wake behind.
#[test]
fn the_one_that_ends_it_keeps_its_own_time() {
    for dropped in [true, false] {
        let Launch { mut w, dep, worker, .. } = launch();
        let (event, over) = ends_by(&mut w, &worker, &dep, dropped);
        let until = START + DAY;
        let id: WakeId = made(&w.ok(World::agent(&worker), set_wake(on_thread(&worker), Some(until), &event)));
        w.ok(World::agent(&worker), over);
        assert_eq!(wake(&w, &id).state, WakeState::Cancelled, "dropped {dropped}");
        assert_eq!(pending_on(&w, &on_thread(&worker)).iter().map(|wk| (wk.due_at, wk.event.clone())).collect::<Vec<_>>(), [(Some(until), None)], "dropped {dropped}");
        assert!(thread(&w, &worker).queued.is_empty(), "dropped {dropped}: it knows");
        w.now = until;
        w.tick();
        assert_eq!(queued(&w, &worker, "wake:").len(), 1, "dropped {dropped}");
    }
    let Launch { mut w, dep, worker, .. } = launch();
    let (event, _) = ends_by(&mut w, &worker, &dep, false);
    w.ok(World::agent(&worker), set_wake(on_thread(&worker), Some(START + DAY), &event));
    w.ok(World::agent(&worker), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    assert_eq!(thread(&w, &worker).state, ThreadState::Archived);
    assert!(pending_on(&w, &on_thread(&worker)).is_empty());
}

// ------------------------------------------------------------ the thread at work on an item

/// An item's wake or wait on another's close wakes the thread that holds
/// it, once; a drop tells that thread its wake was cancelled, once, unless
/// the wake's time half still will wake it.
#[test]
fn the_thread_at_work_on_a_waiting_item_hears_the_close_and_the_drop() {
    for dropped in [false, true] {
        let Launch { mut w, outcome, dep, waiter, worker, .. } = launch();
        let event = closed(&dep);
        let (timed, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
        let other = w.thread(Some(&w.item(&dep).project.expect("a project")), "Booking");
        w.claim(&worker, &waiter, DAY).unwrap();
        w.claim(&other, &timed, DAY).unwrap();
        w.ok(World::agent(&worker), wait_add(&waiter, &event));
        w.ok(World::agent(&other), set_wake(on_item(&timed), Some(START + HOUR), &event));

        let done = if dropped { w.ok(w.member(), drop_item(&dep)) } else { w.close(&dep, "Printed.") };
        assert_eq!(resolved(&w, &waiter, &event).as_deref(), Some(if dropped { "dropped" } else { "arrived" }));
        let (woke, told) = (queued(&w, &worker, "wake:"), queued(&w, &worker, TOLD));
        if dropped {
            assert!(woke.is_empty(), "{woke:?}");
            assert_eq!(told.iter().map(|text| text.matches(&format!("Your wake on `{event}` was cancelled.")).count()).sum::<usize>(), 1, "{told:?}");
            assert!(thread(&w, &other).queued.is_empty(), "its time still comes");
            w.now = START + HOUR;
            w.tick();
            assert_eq!(queued(&w, &other, "wake:").len(), 1);
        } else {
            assert_eq!(woke.len(), 1, "{woke:?}");
            assert!(woke[0].contains(&format!("(for {waiter}): the event `{event}` arrived")), "{woke:?}");
            assert_eq!(queued(&w, &other, "wake:").len(), 1);
            assert_eq!(events_of(&done.events, EventKind::WakeFired).len(), 2);
        }
    }
}

/// A thread at work on a waiting item that does not see the item closed or
/// dropped hears nothing of it, though the waiting item's own work does:
/// here a contact's thread, which no item's close reaches.
#[test]
fn a_claimer_the_close_does_not_reach_hears_nothing() {
    for dropped in [false, true] {
        let Launch { mut w, dep, waiter, .. } = launch();
        let contact: ContactId = made(&w.ok(w.member(), Command::ContactAdd(ContactAdd { id: None, name: "Noor".into(), addresses: Vec::new(), place: None, projects: Vec::new() })));
        let mut create = new_thread(None, "Noor on iMessage");
        create.origin = Some(ThreadOrigin::Channel { channel: "iMessage".into(), contact });
        let theirs: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        w.ok(w.member(), Command::ItemClaim(ItemClaim { item: waiter.clone(), thread: Some(theirs.clone()), lease: DAY }));
        // The premise: it is the item's live claimer, told of its wakes.
        w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: on_item(&waiter), due_at: Some(START + MINUTE), event: None }));
        w.now = START + MINUTE;
        w.tick();
        assert_eq!(queued(&w, &theirs, "wake:").len(), 1);

        let id = wake_on(&mut w, on_item(&waiter), &closed(&dep));
        let before = thread(&w, &theirs).queued;
        if dropped {
            w.ok(w.member(), drop_item(&dep));
        } else {
            w.close(&dep, "Printed.");
        }
        assert_eq!(wake(&w, &id).state, if dropped { WakeState::Cancelled } else { WakeState::Fired });
        assert_eq!(thread(&w, &theirs).queued, before, "dropped: {dropped}");
    }
}

// ------------------------------------------------------------ helpers

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn ended(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap()
}

/// A turn of `of`'s taking the one message that waits for it, and its end.
fn takes_its_message(w: &mut World, of: &ThreadId) -> Applied {
    assert_eq!(thread(w, of).queued.len(), 1, "{:?}", thread(w, of).queued);
    if thread(w, of).state != ThreadState::Running {
        assert_eq!(w.hub(wants(of)).unwrap().output, Output::Started);
    }
    let message = thread(w, of).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: of.clone(), message })).unwrap();
    ended(w, of)
}

/// A coordinator at rest, waiting for all its helpers (one), and the
/// item the helper is about to wait on.
struct Joined {
    w: World,
    parent: ThreadId,
    helper: ThreadId,
    dep: ItemId,
}

fn joined(w: World) -> Joined {
    let Launch { mut w, project, dep, .. } = launch_in(w);
    w.place("The office machine", 8);
    let lead = w.role("lead", |role| role.at_once = Some(4));
    let scout = w.role("scout", |role| role.at_once = Some(4));
    let parent = w.thread_in(&project, &lead, "The kit's review");
    assert_eq!(w.hub(wants(&parent)).unwrap().output, Output::Started);
    ended(&mut w, &parent);
    let helper: ThreadId = made(
        &w.hub(Command::HubHelperWanted(HelperWanted {
            id: None,
            parent: parent.clone(),
            title: "The fix".into(),
            role: Some(scout),
            role_name: None,
            harness: None,
            model: None,
            item: None,
            no_queue: false,
            wait_mode: None,
        }))
        .unwrap(),
    );
    w.ok(
        World::agent(&parent),
        Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: None, mode: Some(HelperWaitMode::All), indefinite: None, helpers: Vec::new(), clear: false, wake_on_blocked: false, timeout_ms: None }),
    );
    assert_eq!(thread(&w, &helper).state, ThreadState::Running);
    Joined { w, parent, helper, dep }
}

impl Joined {
    /// The helper ends its turn with its wake still to come: it stays
    /// joined, and its parent asleep.
    fn parks(&mut self) {
        let parked = ended(&mut self.w, &self.helper);
        assert!(events_of(&parked.events, EventKind::ThreadResumeQueued).is_empty());
        assert_eq!(thread(&self.w, &self.parent).waits_on_helpers, vec![self.helper.clone()], "still joined");
    }

    /// The parent is waited on by nothing, and woken, once, in `events`.
    fn parent_woken(&self, events: &[Event], what: &str) {
        assert!(thread(&self.w, &self.parent).waits_on_helpers.is_empty(), "{what}: still joined");
        assert_eq!(count(events, EventKind::ThreadResumeQueued, self.parent.as_str()), 1, "{what}: {events:?}");
        let told = queued(&self.w, &self.parent, TOLD);
        assert!(told.iter().any(|text| text.contains(self.helper.as_str())), "{what}: {told:?}");
    }
}

/// The reported case: a helper parks on `item.closed:<item>`, the item
/// closes, the helper is woken and ends its turn, and the coordinator
/// waiting for all its helpers is woken. A dropped item ends the same way.
#[test]
fn a_helper_parked_on_an_item_settles_and_wakes_its_parent() {
    for dropped in [false, true] {
        let what = if dropped { "dropped" } else { "closed" };
        let mut j = joined(World::new());
        let set = set_wake(on_thread(&j.helper), None, &closed(&j.dep));
        let id: WakeId = made(&j.w.ok(World::agent(&j.helper), set));
        j.parks();
        let done = if dropped { j.w.ok(j.w.member(), drop_item(&j.dep)) } else { j.w.close(&j.dep, "Landed.") };
        assert_eq!(wake(&j.w, &id).state, if dropped { WakeState::Cancelled } else { WakeState::Fired });
        assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty(), "{what}: the helper still has a turn to take");
        let over = takes_its_message(&mut j.w, &j.helper);
        j.parent_woken(&over.events, what);
    }
}

// ------------------------------------------------------------ the tick

/// Wakes a hub from before left pending on an item closed, dropped or not
/// there are settled by the first tick, so a helper joined behind one
/// settles and its parent is woken: after a turn told why where there is
/// something to tell, at once where the item is not there.
#[test]
fn the_tick_heals_a_helper_wedged_behind_an_old_wake() {
    for what in ["closed", "dropped", "gone"] {
        let (kept, w) = Kept::new(&format!("wedged-{what}"));
        let mut j = joined(w);
        let set = set_wake(on_thread(&j.helper), None, ORDINARY);
        let id: WakeId = made(&j.w.ok(World::agent(&j.helper), set));
        j.parks();
        match what {
            "closed" => drop(j.w.close(&j.dep, "Landed.")),
            "dropped" => drop(j.w.ok(j.w.member(), drop_item(&j.dep))),
            _ => {}
        }
        kept.before(&if what == "gone" { format!("{BARE}:{GHOST}") } else { closed(&j.dep) });
        assert_eq!(wake(&j.w, &id).state, WakeState::Pending);

        let events = j.w.tick();
        let expected = if what == "closed" { WakeState::Fired } else { WakeState::Cancelled };
        assert_eq!(wake(&j.w, &id).state, expected, "{what}");
        if what == "gone" {
            j.parent_woken(&events, what);
        } else {
            let over = takes_its_message(&mut j.w, &j.helper);
            j.parent_woken(&over.events, what);
        }
        let again = j.w.tick();
        assert_eq!(count(&again, EventKind::WakeFired, id.as_str()) + count(&again, EventKind::WakeCancelled, id.as_str()), 0, "{what}: settled once");
    }
}

/// What an old record left waiting on an item that is not there: an item's
/// wait resolved `gone`, one parked on it back open, and a time half kept,
/// a thread's too, since nobody tells it.
#[test]
fn the_tick_lets_go_of_what_waits_on_no_item() {
    let (kept, w) = Kept::new("gone");
    let Launch { mut w, outcome, waiter, worker, .. } = launch_in(w);
    let until = START + DAY;
    let (alone, _) = w.file(w.member(), item_under(&outcome, "Send the invoice"));
    let (timed, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    w.ok(w.member(), wait_add(&waiter, ORDINARY));
    w.ok(w.member(), park(&alone, None, ORDINARY, None));
    w.ok(w.member(), park(&timed, Some(until), ORDINARY, None));
    let id: WakeId = made(&w.ok(w.member(), set_wake(on_thread(&worker), Some(until), ORDINARY)));
    let event = format!("{BARE}:{GHOST}");
    kept.before(&event);

    let events = w.tick();
    assert_eq!(wake(&w, &id).state, WakeState::Cancelled);
    let said = events_of(&events, EventKind::WakeCancelled);
    assert!(said.len() == 4 && said.iter().all(|e| e.detail["why"] == "item_gone"), "{said:?}");
    assert_eq!(resolved(&w, &waiter, &event).as_deref(), Some("gone"));
    assert_eq!(w.item(&alone).state, ItemState::Open);
    assert_eq!(w.item(&timed).state, ItemState::Later);
    for target in [on_item(&timed), on_thread(&worker)] {
        assert_eq!(pending_on(&w, &target).iter().map(|wk| (wk.due_at, wk.event.clone())).collect::<Vec<_>>(), vec![(Some(until), None)], "{target:?}");
    }
    assert!(thread(&w, &worker).queued.is_empty(), "not told, so its time is kept");
    w.now = until;
    w.tick();
    assert_eq!(queued(&w, &worker, "wake:").len(), 1);
    assert_eq!(w.item(&timed).state, ItemState::Open);
}

/// A paused project holds its wakes when the item closes; the first tick
/// once it goes on fires them, once.
#[test]
fn a_paused_projects_wakes_fire_when_it_goes_on() {
    let Launch { mut w, project, waiter, worker, .. } = launch();
    let elsewhere = w.project("The print shop");
    let jobs = w.outcome(&elsewhere, "The jobs");
    let (dep, _) = w.file(w.member(), item_under(&jobs, "Print the kit"));
    let on_worker = wake_on(&mut w, on_thread(&worker), &closed(&dep));
    let on_waiter = wake_on(&mut w, on_item(&waiter), &closed(&dep));
    pause(&mut w, &project);
    w.close(&dep, "Printed.");
    w.tick();
    for id in [&on_worker, &on_waiter] {
        assert_eq!(wake(&w, id).state, WakeState::Pending, "held while paused");
    }
    go_on(&mut w, &project);
    let events = w.tick();
    for id in [&on_worker, &on_waiter] {
        assert_eq!(wake(&w, id).state, WakeState::Fired);
        assert_eq!(count(&events, EventKind::WakeFired, id.as_str()), 1);
    }
    assert!(events_of(&w.tick(), EventKind::WakeFired).is_empty());
}
