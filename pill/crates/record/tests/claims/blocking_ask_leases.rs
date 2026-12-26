//! A thread blocked on its own open ask (`blocking: true`) takes no turn, so
//! it cannot renew its claims, and nobody else may for it: the hub keeps
//! every one of them alive while the ask is open (`hub::lapse_leases`), and
//! gives each a whole default lease once the last such ask is answered or
//! withdrawn (`hub::top_up_unblocked_claims`). The keepalive is the hub's:
//! no word from the thread, so the claim's idle marks stay. The ask settling
//! is activity on them, so no idle sweep takes one back before the turn it
//! wakes starts. An ask that does not block keeps nothing, nor does one
//! raised after the lease ran out, nor a claim the thread's role no longer
//! picks up. A worker of the hub's whose turn failed holds no slot of its
//! role while its ask blocks it (`hub::claimed_active_in_role`).
//!
//! `itm_01MAQJHDA4TS0NEQDHZMM2WBM9` (`waves/active #73617`).
//!
//! Run with `cargo test -p pill-record --test claims blocking_ask_leases::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const LEASE: Millis = DEFAULT_ITEM_LEASE_MS;

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

struct Desk {
    w: World,
    project: ProjectId,
    role: RoleId,
    worker: ThreadId,
    /// The item the asks are about, and another its thread holds beside it.
    asked: ItemId,
    sibling: ItemId,
}

/// A worker holding two items, each for `lease`.
fn desk(lease: Millis) -> Desk {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let role = w.project_role(&project, ProjectRole::Workhorse);
    w.hive(&project);
    let worker = w.thread_in(&project, &role, "Worker");
    let mut claimed = |title: &str| {
        let mut file = item_under(&outcome, title);
        file.holder = Some(Holder::Agent { role: Some(role.clone()) });
        file.auto_dispatch = Some(false);
        let (item, _) = w.file(w.member(), file);
        w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease }));
        item
    };
    let asked = claimed("Print the flyers");
    let sibling = claimed("Print the posters");
    Desk { w, project, role, worker, asked, sibling }
}

impl Desk {
    fn items(&self) -> [ItemId; 2] {
        [self.asked.clone(), self.sibling.clone()]
    }

    /// An approval the worker asks the member about its first item.
    fn ask(&mut self, title: &str, blocking: bool) -> AskId {
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let Actor::Member { member } = self.w.member() else { panic!("the member") };
        let raised = self.w.ok(
            World::agent(&self.worker),
            command(
                "ask.raise",
                json!({
                    "item": self.asked, "thread": self.worker, "to": member, "title": title, "blocking": blocking, "parts": [part],
                    "context": "The printer waits on this before the kit goes out.",
                }),
            ),
        );
        let ask: AskId = made(&raised);
        let row = self.w.ask(&ask);
        assert_eq!((row.state, row.blocking, row.thread.as_ref()), (AskState::Open, blocking, Some(&self.worker)), "the premise");
        ask
    }

    fn answer(&mut self, ask: &AskId) -> Vec<Event> {
        let done = self.w.ok(self.w.member(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": AnswerValue::Yes, "through": "the app" })));
        assert_eq!(self.w.ask(ask).state, AskState::Answered);
        done.events
    }

    fn withdraw(&mut self, ask: &AskId) -> Vec<Event> {
        let done = self.w.ok(self.w.member(), command("ask.withdraw", json!({ "ask": ask, "note": "Not needed" })));
        assert_eq!(self.w.ask(ask).state, AskState::Withdrawn);
        done.events
    }

    fn claim(&self, item: &ItemId) -> Claim {
        self.w.item(item).claim.unwrap_or_else(|| panic!("{item} lost its claim"))
    }

    fn left(&self, item: &ItemId) -> Millis {
        self.claim(item).lease_until - self.w.now
    }

    /// Time passes, then the hub's tick: both claims stand, none lapsed.
    fn kept_after(&mut self, by: Millis, what: &str) -> Vec<Event> {
        let before = self.items().map(|item| self.claim(&item));
        self.w.pass(by);
        let events = self.w.tick();
        assert!(events_of(&events, EventKind::ItemLeaseLapsed).is_empty(), "{what}: lapsed");
        for (item, was) in self.items().iter().zip(before) {
            let now = self.claim(item);
            assert_eq!((&now.thread, now.epoch), (&was.thread, was.epoch), "{what}: the same claim");
            assert!(now.lease_until > self.w.now, "{what}: a live lease");
        }
        events
    }

    /// Time passes, then the hub's tick: both claims lapsed.
    fn lapsed_after(&mut self, by: Millis, what: &str) {
        self.w.pass(by);
        let events = self.w.tick();
        assert_eq!(events_of(&events, EventKind::ItemLeaseLapsed).len(), 2, "{what}: both lapse");
        assert_eq!(renewals(&events), 0, "{what}: neither is renewed");
        for item in self.items() {
            assert!(self.w.item(&item).claim.is_none(), "{what}: {item} is still claimed");
        }
    }
}

fn renewals(events: &[Event]) -> usize {
    events_of(events, EventKind::ItemRenewed).len()
}

/// Every renewal is the hub's own, whoever's change it came in, and no
/// routine's.
fn assert_the_hubs(events: &[Event], what: &str) {
    for event in events_of(events, EventKind::ItemRenewed) {
        assert_eq!(event.actor, Actor::Hub, "{what}: {event:?}");
        assert!(event.detail.get("routine").is_none(), "{what}: {event:?}");
    }
}

// --------------------------------------------------------- while it is open

/// Both claims, the one the ask is about and its sibling, are renewed to a
/// whole lease as they come within ten minutes of their end, tick after
/// tick, for hours; before that they are left alone.
#[test]
fn a_blocked_threads_claims_are_kept_tick_after_tick() {
    let mut d = desk(LEASE);
    d.ask("May we print?", true);
    let events = d.kept_after(LEASE - 10 * MINUTE - 1, "not near its end yet");
    assert_eq!(renewals(&events), 0, "left alone until ten minutes from its end");
    let events = d.kept_after(1, "ten minutes from its end");
    assert_eq!(renewals(&events), 2);
    assert_the_hubs(&events, "a tick");
    for item in d.items() {
        assert_eq!(d.left(&item), LEASE);
    }
    let mut renewed = 0;
    for n in 0..(4 * HOUR / (5 * MINUTE)) {
        renewed += renewals(&d.kept_after(5 * MINUTE, &format!("tick {n}")));
    }
    assert_eq!(renewed, 24, "each claim once every twenty minutes, never every tick");
}

/// One tick long after the lease's end (the hub was down, say): the ask was
/// open before it, so both claims stand.
#[test]
fn a_late_tick_keeps_the_claims_an_ask_blocked_before_their_end() {
    let mut d = desk(LEASE);
    d.ask("May we print?", true);
    let events = d.kept_after(4 * HOUR, "one late tick");
    assert_eq!(renewals(&events), 2);
    for item in d.items() {
        assert_eq!(d.left(&item), LEASE);
    }
}

/// The keepalive is no word from the thread: a claim nudged and counted
/// stalled before it asked stays so, idle since when it was. The answer
/// starts its idle clock again, and no more: it is still nudged and counted.
#[test]
fn the_keepalive_leaves_the_claims_idle_marks() {
    let mut d = desk(5 * HOUR);
    d.w.ok(
        d.w.member(),
        command("project.set_check_in_policy", json!({ "project": d.project, "nudge_idle_mins": 240, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 5 })),
    );
    d.w.pass(4 * HOUR + MINUTE);
    d.w.tick();
    assert!(d.claim(&d.asked).nudged_at.is_some(), "the premise: nudged");
    let ask = d.ask("May we print?", true);
    let marks = |d: &Desk| d.items().map(|item| d.claim(&item)).map(|c| (c.active_at, c.nudged_at, c.idle_check_ins));
    let before = marks(&d);
    assert_eq!(renewals(&d.kept_after(50 * MINUTE, "near its end")), 2);
    assert_eq!(marks(&d), before, "kept by a tick");
    d.w.pass(15 * MINUTE);
    assert_eq!(renewals(&d.answer(&ask)), 2);
    let now = d.w.now;
    assert_eq!(marks(&d), before.map(|(_, nudged_at, counted)| (Some(now), nudged_at, counted)), "answered");
}

// --------------------------------------------------------- once it is over

/// Answered or withdrawn, near the lease's end or past it with no tick
/// between: each claim has a whole lease to go on with, once, and lapses as
/// ever when the thread lets that one run out.
#[test]
fn a_settled_ask_leaves_a_whole_lease_that_then_lapses_as_ever() {
    for (settled, answered) in [("answered", true), ("withdrawn", false)] {
        for (when, wait) in [("early", 5 * MINUTE), ("near the end", LEASE - 1), ("past the end", 2 * HOUR)] {
            let what = format!("{settled} {when}");
            let mut d = desk(LEASE);
            let ask = d.ask("May we print?", true);
            d.w.pass(wait);
            let events = if answered { d.answer(&ask) } else { d.withdraw(&ask) };
            assert_eq!(renewals(&events), 2, "{what}");
            assert_the_hubs(&events, &what);
            for item in d.items() {
                assert_eq!(d.left(&item), LEASE, "{what}");
            }
            assert_eq!(renewals(&d.kept_after(LEASE - MINUTE, &what)), 0, "{what}: nothing keeps it now");
            d.lapsed_after(MINUTE, &what);
        }
    }
}

/// A lease longer than the default is never shortened, nor written again.
#[test]
fn a_longer_lease_is_left_as_it_is() {
    let mut d = desk(5 * HOUR);
    let until = d.claim(&d.asked).lease_until;
    let ask = d.ask("May we print?", true);
    assert_eq!(renewals(&d.kept_after(HOUR, "long to go")), 0);
    assert_eq!(renewals(&d.answer(&ask)), 0);
    assert_eq!(d.claim(&d.asked).lease_until, until);
}

/// Two open blocking asks: settling one tops nothing up and stops nothing,
/// and the claims are kept until the other settles too.
#[test]
fn claims_are_kept_until_the_last_blocking_ask_settles() {
    for first_settled in [0, 1] {
        let mut d = desk(LEASE);
        let print = d.ask("May we print?", true);
        d.w.pass(MINUTE);
        let post = d.ask("May we post them?", true);
        let (settled, open) = if first_settled == 0 { (print, post) } else { (post, print) };
        d.w.pass(MINUTE);
        assert_eq!(renewals(&d.answer(&settled)), 0, "still blocked by the other");
        assert_eq!(renewals(&d.kept_after(2 * HOUR, "one still open")), 2);
        d.w.pass(5 * MINUTE);
        assert_eq!(renewals(&d.withdraw(&open)), 2, "the last one settled");
        d.lapsed_after(LEASE, "neither open");
    }
}

/// One ask open before the lease's end and another raised after it, with no
/// tick between: blocked since the first, so the claims stand.
#[test]
fn a_later_ask_never_hides_that_an_earlier_one_blocked_in_time() {
    let mut d = desk(LEASE);
    d.ask("May we print?", true);
    d.w.pass(LEASE + MINUTE);
    d.ask("May we post them?", true);
    assert_eq!(renewals(&d.kept_after(0, "blocked since before the end")), 2);
}

// --------------------------------------------------------- what keeps nothing

/// An ask that does not block holds no turn back: its thread renews its own
/// claims, or they lapse; answering it tops nothing up.
#[test]
fn an_ask_that_does_not_block_keeps_nothing() {
    let mut d = desk(LEASE);
    d.ask("May we print?", false);
    d.lapsed_after(LEASE, "not blocking");

    let mut d = desk(LEASE);
    let ask = d.ask("May we print?", false);
    d.w.pass(LEASE - MINUTE);
    assert_eq!(renewals(&d.answer(&ask)), 0, "not blocking");
    d.lapsed_after(MINUTE, "not blocking, answered");
}

/// A lease that ran out before the ask was raised is not brought back, by a
/// tick or by the ask settling; one raised as it ran out is kept.
#[test]
fn a_lease_over_before_the_ask_is_never_brought_back() {
    let mut d = desk(LEASE);
    d.w.pass(LEASE + 1);
    d.ask("May we print?", true);
    d.lapsed_after(MINUTE, "raised too late");

    for answered in [true, false] {
        let mut d = desk(LEASE);
        d.w.pass(LEASE + 1);
        let ask = d.ask("May we print?", true);
        let events = if answered { d.answer(&ask) } else { d.withdraw(&ask) };
        assert_eq!(renewals(&events), 0, "raised too late, settled");
        d.lapsed_after(MINUTE, "raised too late, settled");
    }

    let mut d = desk(LEASE);
    d.w.pass(LEASE);
    d.ask("May we print?", true);
    assert_eq!(renewals(&d.kept_after(0, "raised at its very end")), 2);
}

/// A role that no longer picks the items up: the claims run to their lease
/// and no further, whether the ask stays open or settles.
#[test]
fn a_claim_its_role_no_longer_picks_up_runs_out() {
    let mut d = desk(LEASE);
    let ask = d.ask("May we print?", true);
    d.w.ok(d.w.member(), command("role.update", json!({ "role": d.role, "picks_up": { "closes_on": ["answer"] } })));
    assert_eq!(renewals(&d.kept_after(LEASE - MINUTE, "its lease still runs")), 0, "never renewed");
    d.lapsed_after(MINUTE, "its role lets it go");
    assert_eq!(d.w.ask(&ask).state, AskState::Open, "the premise: blocked all along");

    let mut d = desk(LEASE);
    let ask = d.ask("May we print?", true);
    d.w.ok(d.w.member(), command("role.update", json!({ "role": d.role, "picks_up": { "closes_on": ["answer"] } })));
    d.w.pass(LEASE - MINUTE);
    let before = d.items().map(|item| d.claim(&item));
    assert_eq!(renewals(&d.answer(&ask)), 0, "never topped up");
    assert_eq!(d.items().map(|item| d.claim(&item)), before, "nor active");
    d.lapsed_after(MINUTE, "its role lets it go, answered");
}

/// A claim given up while its thread is blocked stays given up: archived,
/// its thread's asks are withdrawn and nothing is renewed for it.
#[test]
fn an_archived_threads_claims_are_not_kept() {
    let mut d = desk(LEASE);
    let ask = d.ask("May we print?", true);
    let done = d.w.ok(d.w.member(), Command::ThreadArchive(OnThread { thread: d.worker.clone() }));
    assert_eq!(d.w.ask(&ask).state, AskState::Withdrawn, "the premise");
    assert_eq!(renewals(&done.events), 0);
    for item in d.items() {
        assert!(d.w.item(&item).claim.is_none(), "let go of with its thread");
    }
}

// ------------------------------------------- after a wait longer than a day

/// How the worker stood when it asked.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stood {
    Well,
    Nudged,
    Failed,
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A turn of `thread` starts.
fn runs(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
}

/// Its running turn ends `how`.
fn ends(w: &mut World, thread: &ThreadId, how: HowEnded) {
    let turn = row_of(w, thread).turn;
    let reason = (how == HowEnded::Failed).then(|| "the provider is overloaded".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap();
}

/// A thread that waited more than a day on its ask keeps its claims through
/// the idle sweep that runs before the turn the answer wakes: whatever lease
/// they had left, and whether it was well, nudged or failed when it asked.
#[test]
fn a_day_long_wait_is_never_swept_before_the_resumed_turn() {
    for stood in [Stood::Well, Stood::Nudged, Stood::Failed] {
        for lease in [5 * HOUR, 60 * HOUR] {
            for answered in [true, false] {
                let what = format!("{stood:?}, a lease of {}h, answered: {answered}", lease / HOUR);
                let mut d = desk(lease);
                if stood == Stood::Nudged {
                    d.w.pass(4 * HOUR + MINUTE);
                    d.w.tick();
                }
                if stood == Stood::Failed {
                    let worker = d.worker.clone();
                    runs(&mut d.w, &worker);
                }
                let ask = d.ask("May we print?", true);
                if stood == Stood::Failed {
                    let worker = d.worker.clone();
                    ends(&mut d.w, &worker, HowEnded::Failed);
                }
                assert_eq!(d.claim(&d.asked).nudged_at.is_some(), stood == Stood::Nudged, "{what}: the premise");
                for _ in 0..(25 * HOUR / (20 * MINUTE)) {
                    d.kept_after(20 * MINUTE, &what);
                }
                d.w.pass(5 * MINUTE);
                let events = if answered { d.answer(&ask) } else { d.withdraw(&ask) };
                assert_eq!(renewals(&events), if lease > 30 * HOUR { 0 } else { 2 }, "{what}: the premise: a long lease needs no more");
                assert!(!matches!(row_of(&d.w, &d.worker).state, ThreadState::Running | ThreadState::Queued), "{what}: the premise: no turn yet");
                // Each claim is swept a minute on, and still stands.
                let swept = d.kept_after(MINUTE, &what);
                assert!(events_of(&swept, EventKind::ItemClaimReclaimed).is_empty(), "{what}: taken back");
                for item in d.items() {
                    assert!(d.left(&item) >= LEASE - MINUTE, "{what}: a whole lease");
                }
                if stood == Stood::Failed {
                    // A short grace alone: with no turn since, a dead claim.
                    d.w.pass(5 * MINUTE);
                    let swept = d.w.tick();
                    assert_eq!(events_of(&swept, EventKind::ItemClaimReclaimed).len(), 2, "{what}: dead after all");
                }
            }
        }
    }
}

/// A claim counted stalled but never nudged (nudges are off) starts afresh
/// once the ask settles, as after any activity: its count is cleared too.
#[test]
fn a_settled_ask_clears_the_stalled_count_of_a_claim_not_nudged() {
    let mut d = desk(50 * HOUR);
    d.w.ok(
        d.w.member(),
        command("project.set_check_in_policy", json!({ "project": d.project, "nudge_idle_mins": 0, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 5 })),
    );
    d.w.pass(4 * HOUR + MINUTE);
    d.w.tick();
    let before = d.claim(&d.asked);
    assert!(before.nudged_at.is_none() && before.idle_check_ins > 0, "the premise: counted, not nudged: {before:?}");
    let ask = d.ask("May we print?", true);
    d.w.pass(MINUTE);
    d.answer(&ask);
    for item in d.items() {
        let claim = d.claim(&item);
        assert_eq!((claim.active_at, claim.idle_check_ins), (Some(d.w.now), 0), "{claim:?}");
    }
}

/// A thread outside projects whose item's project was sealed since no
/// longer sees it: the ask settling is no activity on that claim, though
/// its lease is kept as any other's.
#[test]
fn a_settled_ask_is_no_activity_on_a_claim_its_thread_no_longer_sees() {
    for sealed in [false, true] {
        let mut w = World::new();
        let project = w.project("Client A");
        let outcome = w.outcome(&project, "The work");
        let role = w.project_role(&project, ProjectRole::Workhorse);
        let worker = w.thread(None, "At home");
        let [asked, sibling] = ["Print the flyers", "Print the posters"].map(|title| {
            let mut file = item_under(&outcome, title);
            file.auto_dispatch = Some(false);
            let (item, _) = w.file(w.member(), file);
            w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: LEASE }));
            item
        });
        // Its ask names no item, so the wall leaves it as it is.
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let raise = json!({ "thread": worker, "title": "May we print?", "blocking": true, "parts": [part], "context": "The printer waits on this before the kit goes out." });
        let ask: AskId = made(&w.ok(World::agent(&worker), command("ask.raise", raise)));
        let mut d = Desk { w, project, role, worker, asked, sibling };
        if sealed {
            let vault: CompartmentId = made(&d.w.ok(d.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
            d.w.ok(d.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: d.project.clone(), compartment: Some(vault) }));
        }
        d.w.pass(MINUTE);
        let before = d.items().map(|item| d.claim(&item).active_at);
        assert_eq!(renewals(&d.answer(&ask)), 2, "sealed: {sealed}");
        let after = d.items().map(|item| d.claim(&item).active_at);
        assert_eq!(after, if sealed { before } else { [Some(d.w.now); 2] }, "sealed: {sealed}");
    }
}

// ------------------------------------------------------- its role's slots

/// Hive takes and ends a turn on whatever its threads were told, as the
/// runner has it: a check-in told of a failed worker holds back the hub's
/// own pass over what is ready until then.
fn hive_takes_its_turns(w: &mut World, hive: &RoleId) {
    let told: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.role.as_ref() == Some(hive) && matches!(t.state, ThreadState::Warm | ThreadState::Asleep) && !t.queued.is_empty())
        .collect();
    for thread in told {
        runs(w, &thread.id);
        for message in row_of(w, &thread.id).queued {
            w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.id.clone(), message: message.id })).unwrap();
        }
        ends(w, &thread.id, HowEnded::Completed);
    }
}

/// A worker the hub started, in a role that runs one at once, whose turn
/// ended with its blocking ask open: its claim is kept, and the next item
/// starts all the same, failed or not. Only that one: the role is full
/// again. A failed worker no ask blocks keeps its slot, as ever.
#[test]
fn a_blocked_worker_whose_turn_failed_holds_no_slot_of_its_role() {
    for (how, blocking) in [(HowEnded::Failed, true), (HowEnded::Completed, true), (HowEnded::Failed, false)] {
        let what = format!("{how:?}, blocking: {blocking}");
        let mut w = World::new();
        let project = w.project("Spring launch");
        let outcome = w.outcome(&project, "The work");
        let role = w.project_role(&project, ProjectRole::Workhorse);
        w.hive(&project);
        let hive = w.project_role(&project, ProjectRole::Hive);
        w.ok(w.member(), command("role.update", json!({ "role": role, "at_once": 1 })));
        // Only the lease or the ask ends a claim here.
        w.ok(w.member(), command("project.set_check_in_policy", json!({ "project": project, "nudge_idle_mins": 0, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 0, "failed_reclaim_mins": 0 })));
        let filed = ["First", "Second", "Third"].map(|title| {
            let mut file = item_under(&outcome, title);
            file.holder = Some(Holder::Agent { role: Some(role.clone()) });
            w.file(w.member(), file).0
        });
        let [first, second, third] = &filed;
        let worker = w.item(first).claim.expect("the premise: the hub started a worker on it").thread;
        let epoch = w.item(first).claim.unwrap().epoch;
        w.ok(World::agent(&worker), Command::ItemRenew(ItemClaim { item: first.clone(), thread: None, lease: if blocking { LEASE } else { 2 * HOUR } }));
        runs(&mut w, &worker);
        let mut d = Desk { w, project, role, worker: worker.clone(), asked: first.clone(), sibling: second.clone() };
        let ask = d.ask("May we print?", blocking);
        ends(&mut d.w, &worker, how);
        let mut w = d.w;

        let mut started = None;
        for n in 1..=60 {
            w.pass(MINUTE);
            w.tick();
            hive_takes_its_turns(&mut w, &hive);
            assert_eq!(w.item(first).claim.map(|c| (c.thread, c.epoch)), Some((worker.clone(), epoch)), "{what}: kept at minute {n}");
            if w.item(second).claim.is_some() {
                started = Some(n);
                break;
            }
        }
        assert_eq!(started.is_some(), blocking, "{what}: whether the next one starts: {started:?}");
        assert!(w.item(third).claim.is_none(), "{what}: one slot, one more worker");
        if !blocking {
            continue;
        }
        // Past the lease it had as it asked, still kept beside the other.
        let next = w.item(second).claim.unwrap().thread;
        assert_ne!(next, worker, "{what}");
        w.ok(World::agent(&next), Command::ItemRenew(ItemClaim { item: second.clone(), thread: None, lease: 10 * HOUR }));
        for _ in 0..12 {
            w.pass(10 * MINUTE);
            w.tick();
            hive_takes_its_turns(&mut w, &hive);
            assert!(w.item(third).claim.is_none(), "{what}: the role is full again");
        }
        assert_eq!(w.item(first).claim.map(|c| (c.thread, c.epoch)), Some((worker.clone(), epoch)), "{what}: kept beside it");
        assert_eq!(w.ask(&ask).state, AskState::Open, "{what}: the premise: blocked all along");
    }
}
