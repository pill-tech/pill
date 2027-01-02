//! What waits on an ask's answer goes with the ask, however it is
//! withdrawn: each pending wake on `ask.answered:<ask>` is cancelled (said
//! `wake.cancelled`, once), each item waiting on it has that wait resolved
//! `withdrawn`, and nothing is left pending that the answer would have
//! resolved, so the hub's sweep settles a quiet thread whose wake it was.
//!
//! Who is told keeps to `ask.withdraw`'s own rule: a quiet withdrawal (the
//! asker's, its Hive's, the member's with no note) tells no thread that
//! asked; a member's dismissal with a note tells the asker once, with the
//! note, and never a second line for its wake. A thread that stopped for the
//! answer (`blocking`) is the exception: its ask withdrawn by another thread
//! (its Hive), it is told once, note or none, as only the answer would have
//! woken it. The member's dismissal with no note stays quiet there too, as
//! the app says it is. A thread that did not ask,
//! whose wake on the answer was cancelled, is told once. Settling a thread
//! (`thread.archive`) lets go of what waits on the asks it withdraws, its
//! own wakes included. The record's own withdrawals that tell the asker
//! (`item.drop`) tell it once and cancel each wake once. A thread whose
//! draft was merged into the ask is told by `ask.withdraw` alone (its
//! note, or nothing); on the record's withdrawals its cancelled wake is
//! told once. Archiving a project lets go of everything waiting on its
//! asks but tells nobody in it and opens nothing: it has no Hive to run.
//!
//! Run with `cargo test -p pill-record --test asks ask_withdraw_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;
use serde_json::json;

/// Longer than the record's auto-settle cadence.
const SWEEP: Millis = pill_record::DEFAULT_AUTO_SETTLE_SWEEP_MS + 1_000;

// ------------------------------------------------------------ fixtures

fn text_part() -> serde_json::Value {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    part["required"] = true.into();
    part
}

fn raise(w: &mut World, asker: &ThreadId, item: Option<&ItemId>, title: &str) -> AskId {
    raise_as(w, asker, item, title, false)
}

fn raise_as(w: &mut World, asker: &ThreadId, item: Option<&ItemId>, title: &str, blocking: bool) -> AskId {
    made(&w.ok(
        World::agent(asker),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: item.cloned(),
            thread: Some(asker.clone()),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(text_part()).unwrap()],
            together: false,
            brief: Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

fn withdraw(ask: &AskId, note: &str) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.into() })
}

fn wake_on(w: &mut World, target: WakeTarget, event: &str) -> WakeId {
    made(&w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target, due_at: None, event: Some(event.into()) })))
}

fn wake_row(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// Everything the hub told `thread` that no turn has taken yet.
fn told_to(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// The told lines (`- ...`) that name `ask`.
fn told_of(w: &World, thread: &ThreadId, ask: &AskId) -> Vec<String> {
    told_to(w, thread).lines().filter_map(|l| l.strip_prefix("- ")).filter(|l| l.contains(ask.as_str())).map(str::to_owned).collect()
}

/// What reached `thread` in `events` as a wake: a message queued for it or
/// a steer into its running turn.
fn woke(events: &[Event], thread: &ThreadId) -> usize {
    events.iter().filter(|e| matches!(e.kind, EventKind::ThreadMessageQueued | EventKind::ThreadSteered) && e.row.id == thread.as_str()).count()
}

fn cancelled_in(events: &[Event], wake: &WakeId) -> usize {
    events_of(events, EventKind::WakeCancelled).iter().filter(|e| e.row.id == wake.as_str()).count()
}

/// No wake on the ask's answer is left pending.
fn none_pending(w: &World, ask: &AskId) {
    let event = format!("ask.answered:{ask}");
    let pending: Vec<WakeId> = w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending && wk.event.as_deref() == Some(event.as_str())).map(|wk| wk.id).collect();
    assert!(pending.is_empty(), "left pending on a withdrawn ask: {pending:?}");
}

/// A worker's ask in a project, and what waits on its answer: the worker's
/// own wake, a sibling thread's wake, and another item's wait (with the
/// wake it sets).
struct Waiting {
    w: World,
    worker: ThreadId,
    sibling: ThreadId,
    hive: ThreadId,
    waiting: ItemId,
    ask: AskId,
    event: String,
    own: WakeId,
    siblings: WakeId,
    items: WakeId,
}

fn waiting_on_an_ask() -> Waiting {
    waiting_on(false)
}

fn waiting_on(blocking: bool) -> Waiting {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let (waiting, _) = w.file(w.member(), item_under(&outcome, "Ship the kit"));
    let worker = w.thread(Some(&launch), "Write the kit");
    let sibling = w.thread(Some(&launch), "Print the flyers");
    let hive = w.hive(&launch);
    let ask = raise_as(&mut w, &worker, Some(&item), "Matte or gloss?", blocking);
    let event = format!("ask.answered:{ask}");
    w.ok(
        w.member(),
        Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waiting.clone() }, on: WaitOn::Event { pattern: event.clone() }, why: "Ships once the finish is picked.".into(), stuck_after: None }),
    );
    let items = w.store.all::<Wake>().unwrap().into_iter().find(|wk| wk.target == WakeTarget::Item { item: waiting.clone() } && wk.event.as_deref() == Some(event.as_str())).expect("the wait's wake").id;
    let own = wake_on(&mut w, WakeTarget::Thread { thread: worker.clone() }, &event);
    let siblings = wake_on(&mut w, WakeTarget::Thread { thread: sibling.clone() }, &event);
    Waiting { w, worker, sibling, hive, waiting, ask, event, own, siblings, items }
}

impl Waiting {
    /// Every wake on the answer cancelled once in `events`, the item's wait
    /// resolved `withdrawn`, and nothing left pending.
    fn let_go(&self, events: &[Event], what: &str) {
        for id in [&self.own, &self.siblings, &self.items] {
            assert_eq!(wake_row(&self.w, id).state, WakeState::Cancelled, "{what}: {id}");
            assert_eq!(cancelled_in(events, id), 1, "{what}: {id} said cancelled once");
        }
        let wait = self.w.item(&self.waiting).waits_on.into_iter().find(|wt| matches!(&wt.on, WaitOn::Event { pattern } if *pattern == self.event)).expect("the wait");
        assert_eq!(wait.resolved.as_ref().map(|r| r.how.as_str()), Some("withdrawn"), "{what}: {wait:?}");
        none_pending(&self.w, &self.ask);
    }

    /// The sibling, whose wake was cancelled, told once of it.
    fn sibling_told_once(&self, what: &str) {
        told_once_of_wake(&self.w, &self.sibling, &self.ask, what);
    }
}

/// The owner's assistant thread, by an iMessage channel the assistant
/// answers on: its id.
fn owners_assistant(w: &mut World) -> ThreadId {
    const SENDBLUE: &str = "dev.pill.sendblue";
    let plugin = PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:9009".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "imessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
            ..ChannelAdd::default()
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("the owner's assistant thread")
}

/// `thread` told once that `ask` was withdrawn and its wake on the answer
/// cancelled.
fn told_once_of_wake(w: &World, thread: &ThreadId, ask: &AskId, what: &str) {
    let text = told_to(w, thread);
    assert_eq!(text.matches(&format!("({ask}) was withdrawn")).count(), 1, "{what}: {text}");
    assert_eq!(text.matches(&format!("Your wake on `ask.answered:{ask}` was cancelled")).count(), 1, "{what}: {text}");
}

// -------------------------------------------------- ask.withdraw, quiet

/// A quiet withdrawal (by the asker, its Hive, or the member with no note)
/// lets go of every wake and wait on the answer, tells the asker nothing,
/// and tells the sibling whose wake it was once.
#[test]
fn a_quiet_withdrawal_lets_go_of_what_waits_and_tells_no_asker() {
    for who in ["the asker", "its Hive", "the member, no note"] {
        let mut s = waiting_on_an_ask();
        let by = match who {
            "the asker" => World::agent(&s.worker),
            "its Hive" => World::agent(&s.hive),
            _ => s.w.member(),
        };
        let before = (thread_row(&s.w, &s.worker).queued.len(), told_to(&s.w, &s.worker));
        let applied = s.w.ok(by, withdraw(&s.ask, ""));
        assert_eq!(s.w.ask(&s.ask).state, AskState::Withdrawn, "{who}");
        s.let_go(&applied.events, who);
        assert_eq!(woke(&applied.events, &s.worker), 0, "{who}: the asker is not woken: {:?}", applied.events);
        assert_eq!((thread_row(&s.w, &s.worker).queued.len(), told_to(&s.w, &s.worker)), before, "{who}: nothing told to the asker");
        s.sibling_told_once(who);
        assert_eq!(woke(&applied.events, &s.sibling), 1, "{who}: the sibling woken once");
    }
}

/// A quiet withdrawal by the asker of its own ask, with its own wake on the
/// answer and no timeout, no longer keeps the hub's sweep from settling it.
#[test]
fn a_quietly_withdrawn_asks_wake_no_longer_holds_the_sweep() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.discussion(&launch, "Writer");
    w.ok(w.member(), Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms: Some(HOUR) }));
    let ask = raise(&mut w, &worker, None, "Which way?");
    let wake: WakeId = made(&w.ok(
        World::agent(&worker),
        Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: worker.clone() }, due_at: None, event: Some(format!("ask.answered:{ask}")) }),
    ));

    w.now += 3 * HOUR;
    w.tick();
    assert_ne!(thread_row(&w, &worker).state, ThreadState::Archived, "held while its ask is open and its wake pending");

    let applied = w.ok(World::agent(&worker), withdraw(&ask, ""));
    assert_eq!(wake_row(&w, &wake).state, WakeState::Cancelled);
    assert_eq!(cancelled_in(&applied.events, &wake), 1);
    assert_eq!(told_to(&w, &worker), "", "its own cleanup tells it nothing");

    w.now += 3 * HOUR + SWEEP;
    let events = w.tick();
    assert_eq!(thread_row(&w, &worker).state, ThreadState::Archived, "settled once nothing of its own waits: {:?}", thread_row(&w, &worker).state);
    assert!(events_of(&events, EventKind::ThreadArchived).iter().any(|e| e.row.id == worker.as_str()));
    assert!(events_of(&events, EventKind::WakeCancelled).iter().all(|e| e.row.id != wake.as_str()), "never cancelled a second time");
}

// ------------------------------------------- ask.withdraw, with a note

/// A member's dismissal with a note cancels the wakes, tells the asker once
/// (the note, never a second line for its own wake), and the sibling once.
#[test]
fn a_dismissal_with_a_note_tells_the_asker_once() {
    let mut s = waiting_on_an_ask();
    let applied = s.w.ok(s.w.member(), withdraw(&s.ask, "Use the matte stock from last year.\nThe printer has it."));
    s.let_go(&applied.events, "dismissed");
    assert_eq!(woke(&applied.events, &s.worker), 1, "the asker woken once: {:?}", applied.events);
    let said = told_to(&s.w, &s.worker);
    assert_eq!(said.matches("The member dismissed your ask").count(), 1, "{said}");
    assert!(said.contains("Use the matte stock from last year."), "{said}");
    assert!(!said.contains("was withdrawn") && !said.contains("was cancelled"), "no second line for the asker: {said}");
    s.sibling_told_once("dismissed");
    assert!(told_of(&s.w, &s.sibling, &s.ask)[0].contains("Use the matte stock from last year."), "the sibling hears why");
    // A note of several lines stays one line of what it is told.
    let text = told_to(&s.w, &s.sibling);
    assert!(text.contains("last year.\n  The printer has it. Your wake on"), "{text}");
    assert!(!text.lines().any(|l| l.starts_with("The printer")), "{text}");
}

// --------------------------------------------- ask.withdraw, blocking

/// A blocking ask its Hive withdraws, with a note or none: the asker, which
/// stopped for the answer, is told once, of the ask and its own wake
/// together, with the note if there is one.
#[test]
fn a_blocking_ask_its_hive_withdraws_tells_its_asker_once() {
    for note in ["", "Settled on the call."] {
        let what = format!("{note:?}");
        let mut s = waiting_on(true);
        let applied = s.w.ok(World::agent(&s.hive), withdraw(&s.ask, note));
        s.let_go(&applied.events, &what);
        assert_eq!(woke(&applied.events, &s.worker), 1, "{what}: the asker woken once: {:?}", applied.events);
        told_once_of_wake(&s.w, &s.worker, &s.ask, &what);
        assert!(told_to(&s.w, &s.worker).contains(note), "{what}: {}", told_to(&s.w, &s.worker));
        s.sibling_told_once(&what);
    }
}

/// With no wake of its own on the answer, it is told of the ask alone.
#[test]
fn a_blocking_asker_with_no_wake_is_told_the_ask_went() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Write the kit");
    let hive = w.hive(&launch);
    let ask = raise_as(&mut w, &worker, None, "Matte or gloss?", true);
    let applied = w.ok(World::agent(&hive), withdraw(&ask, ""));
    assert_eq!(woke(&applied.events, &worker), 1, "{:?}", applied.events);
    let said = told_of(&w, &worker, &ask);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("was withdrawn") && !said[0].contains("was cancelled"), "{said:?}");
}

/// The asker withdrawing its own blocking ask is told nothing, nor is it
/// when the hub takes the ask back (nothing waits for it by then), nor when
/// the member dismisses it with no note (the app: "leave blank to dismiss
/// quietly"). What waited on the answer is let go all the same.
#[test]
fn a_blocking_ask_its_asker_the_hub_or_the_member_withdraws_quietly_wakes_no_asker() {
    for who in ["the asker", "the hub", "the member"] {
        let mut s = waiting_on(true);
        let by = match who {
            "the asker" => World::agent(&s.worker),
            "the hub" => Actor::Hub,
            _ => s.w.member(),
        };
        let applied = s.w.ok(by, withdraw(&s.ask, ""));
        s.let_go(&applied.events, who);
        assert_eq!(woke(&applied.events, &s.worker), 0, "{who}: {:?}", applied.events);
        assert!(told_of(&s.w, &s.worker, &s.ask).is_empty(), "{who}: {:?}", told_of(&s.w, &s.worker, &s.ask));
        s.sibling_told_once(who);
    }
}

/// The owner's assistant dismisses for the owner, so with no note it is as
/// quiet as the owner's own dismissal, though it is another thread than the
/// asker and the ask is a blocking one.
#[test]
fn a_blocking_ask_the_owners_assistant_dismisses_with_no_note_wakes_no_asker() {
    let mut s = waiting_on(true);
    let assistant = owners_assistant(&mut s.w);
    assert!(![&s.worker, &s.sibling, &s.hive].contains(&&assistant), "the premise: a thread of its own");
    let applied = s.w.ok(World::agent(&assistant), withdraw(&s.ask, ""));
    let what = "the owner's assistant";
    s.let_go(&applied.events, what);
    assert_eq!(woke(&applied.events, &s.worker), 0, "{what}: {:?}", applied.events);
    assert!(told_of(&s.w, &s.worker, &s.ask).is_empty(), "{what}: {:?}", told_of(&s.w, &s.worker, &s.ask));
    s.sibling_told_once(what);
}

/// The member's note to a blocking ask's asker is all it hears: once, with
/// no second line for the ask or its wake.
#[test]
fn a_blocking_ask_dismissed_with_a_note_is_told_once() {
    let mut s = waiting_on(true);
    let applied = s.w.ok(s.w.member(), withdraw(&s.ask, "Use the matte stock."));
    s.let_go(&applied.events, "dismissed");
    assert_eq!(woke(&applied.events, &s.worker), 1, "{:?}", applied.events);
    let said = told_to(&s.w, &s.worker);
    assert_eq!(said.matches("The member dismissed your ask").count(), 1, "{said}");
    assert!(!said.contains("was withdrawn") && !said.contains("was cancelled"), "{said}");
}

/// An item its asker holds, waiting on the answer and on something else:
/// its Hive withdrawing the ask quietly resolves that wait, and since the
/// item still waits, an asker that did not stop for the answer is not woken;
/// one that did is, once.
#[test]
fn an_asker_holding_an_item_that_still_waits_is_told_only_of_a_blocking_ask() {
    for blocking in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let outcome = w.outcome(&launch, "The kit ships");
        let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
        let worker = w.thread(Some(&launch), "Write the kit");
        let hive = w.hive(&launch);
        w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
        let other = raise(&mut w, &hive, None, "Which printer?");
        let ask = raise_as(&mut w, &worker, Some(&item), "Matte or gloss?", blocking);
        for on in [&ask, &other] {
            w.ok(
                w.member(),
                Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: format!("ask.answered:{on}") }, why: "Printed once both are picked.".into(), stuck_after: None }),
            );
        }

        let applied = w.ok(World::agent(&hive), withdraw(&ask, ""));
        let waits = w.item(&item).waits_on;
        assert_eq!(waits.iter().filter(|wt| wt.resolved.as_ref().is_some_and(|r| r.how == "withdrawn")).count(), 1, "blocking {blocking}: {waits:?}");
        assert_eq!(waits.iter().filter(|wt| wt.resolved.is_none()).count(), 1, "blocking {blocking}: still waits on the other: {waits:?}");
        assert_eq!(woke(&applied.events, &worker), usize::from(blocking), "blocking {blocking}: {:?}", applied.events);
        assert_eq!(told_of(&w, &worker, &ask).len(), usize::from(blocking), "blocking {blocking}: {}", told_to(&w, &worker));
    }
}

/// Where the ask was all its claimed item waited on, its Hive's withdrawal
/// unblocks the item too, and the asker is still told one thing, once: of a
/// blocking ask, that it went, with no line that its item is unblocked; of
/// any other, which goes quietly, that line alone.
#[test]
fn an_asker_whose_item_the_withdrawal_unblocks_is_told_one_thing_once() {
    for blocking in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let outcome = w.outcome(&launch, "The kit ships");
        let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
        let worker = w.thread(Some(&launch), "Write the kit");
        let hive = w.hive(&launch);
        w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
        let ask = raise_as(&mut w, &worker, Some(&item), "Matte or gloss?", blocking);
        w.ok(
            w.member(),
            Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, why: "Printed once it is picked.".into(), stuck_after: None }),
        );

        let applied = w.ok(World::agent(&hive), withdraw(&ask, ""));
        let row = w.item(&item);
        assert!(row.open_waits().next().is_none(), "blocking {blocking}: the premise: unblocked: {:?}", row.waits_on);
        assert_eq!(row.claim.as_ref().map(|c| &c.thread), Some(&worker), "blocking {blocking}: the premise: still claimed");
        assert_eq!(woke(&applied.events, &worker), 1, "blocking {blocking}: {:?}", applied.events);
        let said = told_to(&w, &worker);
        assert_eq!(told_of(&w, &worker, &ask).len(), usize::from(blocking), "blocking {blocking}: {said}");
        assert_eq!(said.matches("Unblocked: ").count(), usize::from(!blocking), "blocking {blocking}: {said}");
    }
}

// ---------------------------------------------------- thread.archive

/// Settling the asker withdraws its open ask and lets go of what waits on
/// it: its own wake, a live sibling's (told once), and another item's wait.
/// The archived asker is told nothing.
#[test]
fn archiving_the_asker_lets_go_of_what_waits_on_its_asks() {
    let mut s = waiting_on_an_ask();
    let applied = s.w.ok(s.w.member(), Command::ThreadArchive(OnThread { thread: s.worker.clone() }));
    assert_eq!(s.w.ask(&s.ask).state, AskState::Withdrawn);
    s.let_go(&applied.events, "archived");
    assert_eq!(thread_row(&s.w, &s.worker).state, ThreadState::Archived);
    assert_eq!(told_to(&s.w, &s.worker), "", "the archived asker is told nothing");
    assert_eq!(woke(&applied.events, &s.worker), 0);
    s.sibling_told_once("archived");
    assert!(told_of(&s.w, &s.sibling, &s.ask)[0].contains("its thread was archived"), "{:?}", told_of(&s.w, &s.sibling, &s.ask));
}

/// A thread settling its own thread (the Hive that started it) is never
/// told of its own doing; the sibling still is, once.
#[test]
fn the_one_settling_is_not_told() {
    let mut s = waiting_on_an_ask();
    let hive = s.hive.clone();
    let wake = wake_on(&mut s.w, WakeTarget::Thread { thread: hive.clone() }, &s.event.clone());
    let applied = s.w.ok(World::agent(&hive), Command::ThreadArchive(OnThread { thread: s.worker.clone() }));
    s.let_go(&applied.events, "settled by its Hive");
    assert_eq!(wake_row(&s.w, &wake).state, WakeState::Cancelled);
    assert!(told_of(&s.w, &hive, &s.ask).is_empty(), "{:?}", told_of(&s.w, &hive, &s.ask));
    s.sibling_told_once("settled by its Hive");
}

// ------------------------------------- the record's told withdrawals

/// An item dropped withdraws its ask: each wake on the answer cancelled
/// once, the asker told once (of the ask and its wake together), the
/// sibling once, and the dropper nothing.
#[test]
fn dropping_the_item_cancels_each_wake_once_and_tells_each_once() {
    let mut s = waiting_on_an_ask();
    let item = s.w.ask(&s.ask).item.clone().expect("the ask's item");
    let hive = s.hive.clone();
    let applied = s.w.ok(World::agent(&hive), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item, note: "Not needed after all".into() }));
    s.let_go(&applied.events, "dropped");
    let said = told_of(&s.w, &s.worker, &s.ask);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("was withdrawn: its item was dropped") && said[0].contains("was cancelled"), "{said:?}");
    s.sibling_told_once("dropped");
    assert!(told_of(&s.w, &hive, &s.ask).is_empty(), "the dropper is not told");
    assert_eq!(events_of(&applied.events, EventKind::AskWithdrawn).len(), 1);
}

// ------------------------------------------------------ project.archive

/// Archiving a project lets go of what waits on its asks (each wake once,
/// the item's wait `withdrawn`) but tells nobody in it and opens nothing:
/// no thread created, nothing queued or steered into its threads, no Hive
/// told, its check-in as it was. It has no Hive to run a turn.
#[test]
fn archiving_the_project_lets_go_and_tells_nobody_in_it() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The kit ships");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let worker = w.thread(Some(&launch), "Write the kit");
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: HOUR }));
    let ask = raise(&mut w, &worker, Some(&item), "Matte or gloss?");
    let event = format!("ask.answered:{ask}");
    w.ok(
        w.member(),
        Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: event.clone() }, why: "Printed once the finish is picked.".into(), stuck_after: None }),
    );
    let items = w.store.all::<Wake>().unwrap().into_iter().find(|wk| wk.target == WakeTarget::Item { item: item.clone() } && wk.event.as_deref() == Some(event.as_str())).expect("the wait's wake").id;
    let sibling = w.thread(Some(&launch), "Print the flyers");
    let hive = w.hive(&launch);
    let siblings = wake_on(&mut w, WakeTarget::Thread { thread: sibling.clone() }, &event);
    let hives = wake_on(&mut w, WakeTarget::Thread { thread: hive.clone() }, &event);
    let project = |w: &World| w.store.find::<Project>(launch.as_str()).unwrap().unwrap();
    let check_in = project(&w).check_in;

    let applied = w.ok(w.member(), Command::ProjectArchive(OnProject { project: launch.clone() }));
    assert_eq!(project(&w).state, ProjectState::Archived);
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    for id in [&items, &siblings, &hives] {
        assert_eq!(wake_row(&w, id).state, WakeState::Cancelled, "{id}");
        assert_eq!(cancelled_in(&applied.events, id), 1, "{id} said cancelled once");
    }
    let wait = w.item(&item).waits_on.into_iter().find(|wt| matches!(&wt.on, WaitOn::Event { pattern } if *pattern == event)).expect("the wait");
    assert_eq!(wait.resolved.as_ref().map(|r| r.how.as_str()), Some("withdrawn"), "{wait:?}");
    none_pending(&w, &ask);

    assert!(events_of(&applied.events, EventKind::ThreadCreated).is_empty(), "nothing opened: {:?}", events_of(&applied.events, EventKind::ThreadCreated));
    assert!(events_of(&applied.events, EventKind::HiveTold).is_empty(), "no Hive told: {:?}", events_of(&applied.events, EventKind::HiveTold));
    let ours: Vec<String> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(&launch)).map(|t| t.id.to_string()).collect();
    let told: Vec<&Event> = applied.events.iter().filter(|e| matches!(e.kind, EventKind::ThreadMessageQueued | EventKind::ThreadSteered) && ours.contains(&e.row.id)).collect();
    assert!(told.is_empty(), "nothing queued or steered in the archived project: {told:?}");
    for thread in [&worker, &sibling, &hive] {
        assert!(told_of(&w, thread, &ask).is_empty(), "{thread}: {:?}", told_of(&w, thread, &ask));
    }
    assert_eq!(project(&w).check_in, check_in, "its check-in as it was");
}

// ------------------------------------------------------ a merged ask

/// Two press threads' drafts merged into one ask (the writer's first), and
/// a wake on its answer for the billing thread, whose draft joined it.
struct Merged {
    w: World,
    writer: ThreadId,
    billing: ThreadId,
    ask: AskId,
    wake: WakeId,
}

fn merged_ask() -> Merged {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&launch, &press, "The announcement");
    let billing = w.thread_in(&launch, &press, "The invoice");
    let draft = |asker: &ThreadId, title: &str, text: &str| {
        Command::AskRaise(
            serde_json::from_value(json!({
                "thread": asker,
                "title": title,
                "context": "A press thread drafts a note to a customer; sending it tells her before Friday's launch.",
                "parts": [{ "kind": "draft", "recipient": "Dana Reyes", "text": text }],
            }))
            .expect("an ask"),
        )
    };
    let ask: AskId = made(&w.ok(World::agent(&writer), draft(&writer, "Tell Dana the date", "The launch is on the 4th.")));
    w.pass(MINUTE);
    let joined: AskId = made(&w.ok(World::agent(&billing), draft(&billing, "Send Dana the invoice", "Your invoice is attached.")));
    assert_eq!(joined, ask, "the premise: the drafts merged");
    assert_eq!(w.ask(&ask).thread.as_ref(), Some(&writer), "the premise: the writer's ask");
    assert!(w.ask(&ask).merged.iter().any(|m| m.thread.as_ref() == Some(&billing)), "the premise: billing merged in");
    let wake = wake_on(&mut w, WakeTarget::Thread { thread: billing.clone() }, &format!("ask.answered:{ask}"));
    Merged { w, writer, billing, ask, wake }
}

/// The writer settled withdraws the merged ask: billing's wake is
/// cancelled and billing told once, since settling tells no asker.
#[test]
fn a_merged_asker_is_told_when_the_first_asker_is_settled() {
    let mut m = merged_ask();
    let applied = m.w.ok(m.w.member(), Command::ThreadArchive(OnThread { thread: m.writer.clone() }));
    assert_eq!(m.w.ask(&m.ask).state, AskState::Withdrawn);
    assert_eq!(wake_row(&m.w, &m.wake).state, WakeState::Cancelled);
    assert_eq!(cancelled_in(&applied.events, &m.wake), 1);
    told_once_of_wake(&m.w, &m.billing, &m.ask, "settled");
    assert_eq!(woke(&applied.events, &m.billing), 1);
}

/// A rule answering the merged ask: the writer told once by the rule
/// (never a second line here), billing once of its cancelled wake.
#[test]
fn a_merged_asker_is_told_when_a_rule_answers_the_ask() {
    let mut m = merged_ask();
    let rule = Command::RuleAdd(RuleAdd {
        id: None,
        scope: Scope::Workspace,
        role: None,
        text: "Send customer notes as drafted.".into(),
        origin: None,
        kind: RuleKind::Way,
        private: false,
        answers: vec![m.ask.clone()],
        replaces: Vec::new(),
    });
    let applied = m.w.ok(m.w.member(), rule);
    assert_eq!(m.w.ask(&m.ask).state, AskState::Withdrawn);
    assert_eq!(cancelled_in(&applied.events, &m.wake), 1);
    told_once_of_wake(&m.w, &m.billing, &m.ask, "a rule");
    assert_eq!(woke(&applied.events, &m.writer), 1, "the writer told once, by the rule: {:?}", applied.events);
    assert!(!told_to(&m.w, &m.writer).contains("was withdrawn"), "{}", told_to(&m.w, &m.writer));
}

/// The member dismissing the merged ask with a note: billing hears the
/// note once, and no second line for its wake.
#[test]
fn a_merged_asker_hears_a_dismissal_once() {
    let mut m = merged_ask();
    let applied = m.w.ok(m.w.member(), withdraw(&m.ask, "We tell Dana in person."));
    assert_eq!(cancelled_in(&applied.events, &m.wake), 1);
    for asker in [&m.writer, &m.billing] {
        assert_eq!(woke(&applied.events, asker), 1, "{asker}: {:?}", applied.events);
        let text = told_to(&m.w, asker);
        assert_eq!(text.matches("The member dismissed your ask").count(), 1, "{text}");
        assert!(!text.contains("was withdrawn") && !text.contains("was cancelled"), "{text}");
    }
}
