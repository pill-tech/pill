//! A thread claims and renews only for itself, so it may leave `thread`
//! out of `item.claim`, `item.renew` and `item.file`'s `claim`: it is the
//! calling thread. Naming another thread is refused with the ways that do
//! put another thread on an item. A member or the hub names the thread.
//!
//! Run with `cargo test -p pill-record --test claims claim_for_self::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn claim(item: &ItemId, thread: Option<&ThreadId>) -> Command {
    Command::ItemClaim(ItemClaim { item: item.clone(), thread: thread.cloned(), lease: HOUR })
}

fn renew(item: &ItemId, thread: Option<&ThreadId>) -> Command {
    Command::ItemRenew(ItemClaim { item: item.clone(), thread: thread.cloned(), lease: 2 * HOUR })
}

/// A project with two threads and an open item any agent may pick up.
fn setup(w: &mut World) -> (ItemId, ThreadId, ThreadId) {
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "Writer");
    let other = w.thread(Some(&launch), "Other writer");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let (text, _) = w.file(w.member(), text);
    (text, writer, other)
}

/// Every message waiting in the project's threads taken, as a turn would,
/// so the next periodic check-in is not held back behind them.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

#[test]
fn a_thread_that_leaves_thread_out_claims_and_renews_for_itself() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);

    w.ok(World::agent(&writer), claim(&text, None));
    let held = w.item(&text).claim.expect("claimed");
    assert_eq!(held.thread, writer);
    assert_eq!(held.lease_until, w.now + HOUR);

    w.ok(World::agent(&writer), renew(&text, None));
    let renewed = w.item(&text).claim.expect("still claimed");
    assert_eq!(renewed.thread, writer);
    assert_eq!(renewed.lease_until, w.now + 2 * HOUR);
}

#[test]
fn a_thread_may_name_itself() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);

    w.ok(World::agent(&writer), claim(&text, Some(&writer)));
    assert_eq!(w.item(&text).claim.unwrap().thread, writer);
    w.ok(World::agent(&writer), renew(&text, Some(&writer)));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + 2 * HOUR);
}

#[test]
fn a_thread_naming_another_is_refused_with_the_ways_that_work() {
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);

    let refused = w.refused(World::agent(&writer), claim(&text, Some(&other)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let said = refused.to_string();
    // Shown only to a thread that named another: it leads with the ways
    // that put the other thread on the item, never with a self-claim.
    assert_eq!(
        said,
        format!("not allowed: a thread claims only for itself, not for {other}: start the worker with `claim_item` on `thread_create`, or let it claim the item; leaving `thread` out claims it for you")
    );
    assert!(w.item(&text).claim.is_none(), "nothing was claimed");

    // The other thread's claim is not renewed by a thread that is not its
    // helper, named or left out.
    w.ok(World::agent(&other), claim(&text, None));
    let refused = w.refused(World::agent(&writer), renew(&text, Some(&other)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&writer), renew(&text, None));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + HOUR);
}

/// A thread that names another thread to renew for, where no one else
/// holds the claim (the item is unclaimed, or the caller holds it), is told
/// to leave `thread` out; its holder still renews it that way.
#[test]
fn a_thread_naming_another_to_renew_for_is_told_to_leave_thread_out() {
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);
    let said = "not allowed: a thread renews its own claim (leave `thread` out), or its parent's as its helper";

    // (a) The item is not claimed: naming another thread is refused as such.
    let refused = w.refused(World::agent(&writer), renew(&text, Some(&other)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("leave `thread` out"), "{refused}");
    assert_eq!(refused.to_string(), said);
    assert!(w.item(&text).claim.is_none(), "nothing was claimed");

    // (b) The holder naming another thread is refused the same way, and
    // renews once it leaves `thread` out.
    w.ok(World::agent(&writer), claim(&text, None));
    let refused = w.refused(World::agent(&writer), renew(&text, Some(&other)));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert!(refused.to_string().contains("leave `thread` out"), "{refused}");
    assert_eq!(refused.to_string(), said);
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + HOUR);
    w.ok(World::agent(&writer), renew(&text, None));
    let renewed = w.item(&text).claim.expect("still claimed");
    assert_eq!(renewed.thread, writer);
    assert_eq!(renewed.lease_until, w.now + 2 * HOUR);
}

/// A thread that neither holds the claim nor helps its holder (a
/// coordinator keeping a worker's item alive, say) is refused once, with
/// the same words whether it names the holder, leaves `thread` out or
/// names another thread: no retry gets past it, so it is not sent round
/// from one refusal to the next.
#[test]
fn a_thread_renewing_a_claim_it_does_not_hold_is_refused_in_one_step() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "Writer");
    let other = w.thread(Some(&launch), "Other writer");
    let third = w.thread(Some(&launch), "Third writer");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let (text, _) = w.file(w.member(), text);
    w.ok(World::agent(&other), claim(&text, None));

    let said = format!(
        "not allowed: only {other}, which holds the claim, or its helper renews it; naming a thread or leaving `thread` out does not change that"
    );
    for named in [Some(&other), None, Some(&writer), Some(&third)] {
        let refused = w.refused(World::agent(&writer), renew(&text, named));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{named:?}: {refused:?}");
        assert_eq!(refused.to_string(), said, "{named:?}");
    }
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + HOUR);

    // The holder still renews its own claim.
    w.ok(World::agent(&other), renew(&text, None));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + 2 * HOUR);
}

/// An item nobody holds is refused as unclaimed to a thread renewing for
/// itself, as before.
#[test]
fn renewing_an_unclaimed_item_is_refused_as_unclaimed() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    let refused = w.refused(World::agent(&writer), renew(&text, None));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(refused.to_string(), "the item is not claimed");
}

#[test]
fn a_member_or_the_hub_names_the_thread() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);

    w.ok(w.member(), claim(&text, Some(&writer)));
    assert_eq!(w.item(&text).claim.unwrap().thread, writer);
    w.ok(w.member(), renew(&text, Some(&writer)));
    w.hub(renew(&text, Some(&writer))).unwrap();
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + 2 * HOUR);
}

#[test]
fn a_member_or_the_hub_leaving_thread_out_is_refused() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);

    for actor in [w.member(), Actor::Hub] {
        let refused = w.refused(actor.clone(), claim(&text, None));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
        assert_eq!(refused.to_string(), "name the thread to claim it for: `thread`");
    }
    assert!(w.item(&text).claim.is_none());

    w.ok(World::agent(&writer), claim(&text, None));
    for actor in [w.member(), Actor::Hub] {
        let refused = w.refused(actor.clone(), renew(&text, None));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
        assert_eq!(refused.to_string(), "name the thread to renew the claim of: `thread`");
    }
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + HOUR);
}

/// `item.file` with a `claim` that leaves `claim.thread` out claims it for
/// the thread filing it; from a member it must name it. Its refusals name
/// `claim.thread`, never the item's own `thread` (who it is owed by).
#[test]
fn filing_with_a_claim_and_no_thread_claims_for_the_filer() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "Writer");
    let other = w.thread(Some(&launch), "Other writer");

    let mut mine = item_under(&kit, "Write the release text");
    mine.holder = Some(Holder::Agent { role: None });
    mine.claim = Some(NewClaim { thread: None, lease: HOUR });
    let (mine, _) = w.file(World::agent(&writer), mine);
    assert_eq!(w.item(&mine).claim.unwrap().thread, writer);

    let mut theirs = item_under(&kit, "Write the launch post");
    theirs.holder = Some(Holder::Agent { role: None });
    theirs.claim = Some(NewClaim { thread: Some(other.clone()), lease: HOUR });
    let refused = w.refused(World::agent(&writer), Command::ItemFile(theirs.clone()));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(
        refused.to_string(),
        format!("not allowed: a thread claims only for itself, not for {other}: start the worker with `claim_item` on `thread_create`, or let it claim the item; leaving `claim.thread` out claims it for you")
    );

    theirs.claim = Some(NewClaim { thread: None, lease: HOUR });
    let refused = w.refused(w.member(), Command::ItemFile(theirs));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(refused.to_string(), "name the thread to claim it for: `claim.thread`");
}

/// B118: a tool call that leaves `lease` out of `item.claim` or
/// `item.renew` (decoded as the hub decodes it) gets a 30-minute lease
/// instead of failing to decode; a lease of nothing named is still refused.
#[test]
fn a_claim_or_renewal_that_leaves_the_lease_out_lasts_thirty_minutes() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    let decoded = |name: &str| -> Command {
        serde_json::from_value(serde_json::json!({ "name": name, "args": { "item": text } })).expect("decodes with no lease")
    };

    w.ok(World::agent(&writer), decoded("item.claim"));
    let held = w.item(&text).claim.expect("claimed");
    assert_eq!(held.thread, writer);
    assert_eq!(held.lease_until, w.now + 30 * MINUTE);

    w.pass(10 * MINUTE);
    w.ok(World::agent(&writer), decoded("item.renew"));
    assert_eq!(w.item(&text).claim.expect("still claimed").lease_until, w.now + 30 * MINUTE);

    let refused = w.refused(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 0 }));
    assert!(refused.to_string().contains("a lease lasts longer than nothing"), "{refused}");
}

/// B118 (P2-1): a renewal never shortens the lease it renews. A thread that
/// claimed for 2 hours and renews leaving `lease` out (30 minutes) keeps its
/// 2-hour end, and `ItemRenewed` says that end; a renewal naming more time
/// still moves it on.
#[test]
fn a_renewal_never_shortens_the_lease_it_renews() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 2 * HOUR }));
    let ends = w.now + 2 * HOUR;

    w.pass(10 * MINUTE);
    let no_lease: Command = serde_json::from_value(serde_json::json!({ "name": "item.renew", "args": { "item": text } })).expect("decodes with no lease");
    let applied = w.ok(World::agent(&writer), no_lease);
    assert_eq!(w.item(&text).claim.expect("still claimed").lease_until, ends, "kept, not cut to 30 minutes");
    let renewed = events_of(&applied.events, EventKind::ItemRenewed);
    assert_eq!(renewed.len(), 1);
    assert_eq!(renewed[0].detail["lease_until"], serde_json::json!(ends), "the event says the end the claim keeps");

    let applied = w.ok(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: MINUTE }));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, ends, "a short named lease does not cut it either");
    assert_eq!(events_of(&applied.events, EventKind::ItemRenewed)[0].detail["lease_until"], serde_json::json!(ends));

    w.ok(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: 3 * HOUR }));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + 3 * HOUR, "a longer one moves it on");
}

/// B118 follow-up: a member or the hub claiming again for the thread that
/// holds the live claim never shortens its lease either: it keeps the
/// later end, `ItemRenewed` says that end, and a longer lease moves it on.
/// It is a renewal, not a new claim: the epoch and `claimed_at` are kept
/// and no `ItemClaimed` is said.
#[test]
fn claiming_again_for_the_live_holder_never_shortens_its_lease() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    let for_writer = |lease| Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease });
    w.ok(w.member(), for_writer(2 * HOUR));
    let first = w.item(&text).claim.expect("claimed");
    let ends = w.now + 2 * HOUR;

    w.pass(10 * MINUTE);
    let applied = w.ok(w.member(), for_writer(MINUTE));
    let held = w.item(&text).claim.expect("still claimed");
    assert_eq!((held.thread.clone(), held.lease_until), (writer.clone(), ends), "kept, not cut to a minute");
    assert_eq!((held.epoch, held.claimed_at), (first.epoch, first.claimed_at), "the same claim");
    assert!(w.item(&text).past_claims.is_empty(), "no claim ended");
    assert!(events_of(&applied.events, EventKind::ItemClaimed).is_empty(), "{:?}", applied.events);
    let renewed = events_of(&applied.events, EventKind::ItemRenewed);
    assert_eq!(renewed.len(), 1);
    assert_eq!(renewed[0].detail["lease_until"], serde_json::json!(ends), "the event says the end the claim keeps");

    let applied = w.hub(for_writer(30 * MINUTE)).unwrap();
    assert_eq!(w.item(&text).claim.unwrap().lease_until, ends, "nor by the hub");
    assert!(events_of(&applied.events, EventKind::ItemClaimed).is_empty(), "{:?}", applied.events);
    assert_eq!(events_of(&applied.events, EventKind::ItemRenewed)[0].detail["lease_until"], serde_json::json!(ends));

    w.ok(w.member(), for_writer(3 * HOUR));
    let held = w.item(&text).claim.unwrap();
    assert_eq!(held.lease_until, w.now + 3 * HOUR, "a longer one moves it on");
    assert_eq!(held.epoch, first.epoch, "still the same claim");

    // A lapsed lease is not kept: claimed again after it, the lease runs
    // from now, as a new claim.
    w.pass(4 * HOUR);
    w.ok(w.member(), for_writer(MINUTE));
    let held = w.item(&text).claim.unwrap();
    assert_eq!(held.lease_until, w.now + MINUTE);
    assert!(held.epoch > first.epoch, "a new claim: {held:?}");
}

/// Claimed again for the thread that holds the live claim, by a member or
/// the hub, the claim is renewed, never replaced: its epoch and
/// `claimed_at` kept, `ItemRenewed` naming the thread and the end it keeps,
/// no `ItemClaimed`, and the claim touched as activity.
#[test]
fn a_member_or_the_hub_claiming_for_the_live_holder_renews_its_claim() {
    for by in ["member", "hub"] {
        let mut w = World::new();
        let (text, writer, _) = setup(&mut w);
        w.ok(World::agent(&writer), claim(&text, None));
        let first = w.item(&text).claim.expect("claimed");
        w.pass(10 * MINUTE);
        let again = Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: 2 * HOUR });
        let applied = if by == "hub" { w.hub(again).unwrap() } else { w.ok(w.member(), again) };
        assert!(events_of(&applied.events, EventKind::ItemClaimed).is_empty(), "{by}: {:?}", applied.events);
        let renewed = events_of(&applied.events, EventKind::ItemRenewed);
        assert_eq!(renewed.len(), 1, "{by}");
        assert_eq!(renewed[0].detail["thread"], serde_json::json!(writer), "{by}");
        assert_eq!(renewed[0].detail["lease_until"], serde_json::json!(w.now + 2 * HOUR), "{by}");
        let held = w.item(&text).claim.expect("still claimed");
        assert_eq!(held.thread, writer, "{by}");
        assert_eq!((held.epoch, held.claimed_at), (first.epoch, first.claimed_at), "{by}: the same claim");
        assert_eq!(held.lease_until, w.now + 2 * HOUR, "{by}: a longer lease moves it on");
        assert_eq!(held.active_at, Some(w.now), "{by}: a renewal is activity");
        assert!(w.item(&text).past_claims.is_empty(), "{by}: no claim ended");
    }
}

/// What a run of the live holder says of its item with the epoch it was
/// given still goes through after a member or the hub claimed the item
/// again for it: the holder never lost its claim, so it is not fenced off
/// as a stale run's.
#[test]
fn the_live_holders_fenced_commands_go_through_after_it_is_claimed_for_again() {
    type ByEpoch = fn(&ItemId, u64) -> Command;
    let commands: [(&str, ByEpoch); 4] = [
        ("item.stuck", |item, epoch| Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: item.clone(), reason: "Waiting on the photos".into(), epoch: Some(epoch) })),
        ("item.park", |item, epoch| Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some("photos.ready".into()), epoch: Some(epoch) })),
        ("item.hold", |item, epoch| {
            Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder: Holder::Agent { role: None }, note: Some("Over to you".into()), epoch: Some(epoch), auto_dispatch: None, handoff: None, handoff_post: None })
        }),
        ("item.close", |item, epoch| Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "Written".into() }, version: None, epoch: Some(epoch), result: None, tags: Vec::new() })),
    ];
    for by in ["member", "hub"] {
        for (name, command) in commands {
            let mut w = World::new();
            let (text, writer, _) = setup(&mut w);
            w.ok(World::agent(&writer), claim(&text, None));
            let epoch = w.item(&text).claim.expect("claimed").epoch;
            w.pass(MINUTE);
            let again = Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: HOUR });
            if by == "hub" {
                w.hub(again).unwrap();
            } else {
                w.ok(w.member(), again);
            }
            assert_eq!(w.item(&text).claim.expect("still claimed").epoch, epoch, "{by} {name}");
            if let Err(refused) = w.send(World::agent(&writer), command(&text, epoch)) {
                panic!("{name} after the {by} claimed again was refused: {refused}");
            }
        }
    }
}

/// Claimed again for the live holder, the item is claimed as a claim does:
/// its stuck note cleared, and its idle marks too (its nudge and its count
/// of check-ins it stalled through), as a renewal clears them, while the
/// claim stays the same one.
#[test]
fn claiming_for_the_live_holder_clears_its_stuck_note_and_idle_marks() {
    for by in ["member", "hub"] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let kit = w.outcome(&launch, "Press kit");
        let hive = w.hive(&launch);
        // Nudged at 4 hours idle, never taken back here.
        let policy: Command = serde_json::from_value(serde_json::json!({
            "name": "project.set_check_in_policy",
            "args": { "nudge_idle_mins": 240, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 5 },
        }))
        .expect("a policy");
        w.ok(World::agent(&hive), policy);
        let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
        let writer = w.thread_in(&launch, &workhorse, "Writer");
        let mut file = item_under(&kit, "Write the release text");
        file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
        file.auto_dispatch = Some(false);
        let (text, _) = w.file(w.member(), file);
        w.ok(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 50 * HOUR }));
        let first = w.item(&text).claim.expect("claimed");
        // Nudged while idle (a stuck item is not) and counted stalled
        // through a periodic check-in, then said to be stuck.
        w.pass(4 * HOUR + MINUTE);
        drain(&mut w, &launch);
        w.pass(10 * MINUTE);
        w.tick();
        let stalled = w.item(&text).claim.expect("still claimed");
        assert!(stalled.nudged_at.is_some() && stalled.idle_check_ins > 0, "{by}: the premise: nudged and counted stalled: {stalled:?}");
        w.ok(World::agent(&writer), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: text.clone(), reason: "Waiting on the photos".into(), epoch: Some(first.epoch) }));
        assert!(w.item(&text).stuck.is_some(), "{by}: stuck");
        let stuck = w.item(&text).claim.expect("still claimed");
        assert!(stuck.nudged_at.is_some() && stuck.idle_check_ins > 0, "{by}: still nudged and counted: {stuck:?}");

        let again = Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: HOUR });
        if by == "hub" {
            w.hub(again).unwrap();
        } else {
            w.ok(w.member(), again);
        }
        let item = w.item(&text);
        assert!(item.stuck.is_none(), "{by}: claiming again clears it: {:?}", item.stuck);
        assert!(item.past_claims.is_empty(), "{by}: no claim ended");
        let held = item.claim.expect("still claimed");
        assert_eq!((held.nudged_at, held.idle_check_ins, held.active_at), (None, 0, Some(w.now)), "{by}: {held:?}");
        assert_eq!((held.epoch, held.claimed_at), (first.epoch, first.claimed_at), "{by}: the same claim");
        assert_eq!(held.lease_until, first.lease_until, "{by}: never shortened");
    }
}

/// The lapse boundary, both sides: a millisecond before its lease ends,
/// claiming the item again for the same thread is still a renewal of the
/// live claim; at its end (`lease_until == now`, lapsed, as `item.renew`
/// reads it) it is a new claim, not a renewal: a later epoch, the lease
/// from now, and `ItemClaimed` with no thread taken over from.
#[test]
fn claiming_for_a_thread_whose_lease_lapsed_starts_a_new_claim() {
    for by in ["member", "hub"] {
        let mut w = World::new();
        let (text, writer, _) = setup(&mut w);
        w.ok(World::agent(&writer), claim(&text, None));
        let first = w.item(&text).claim.expect("claimed");
        let send = |w: &mut World, lease| {
            let again = Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease });
            if by == "hub" { w.hub(again).unwrap() } else { w.ok(w.member(), again) }
        };

        // A millisecond before it lapses: still live, so renewed. A
        // millisecond's lease keeps the claim's own end.
        w.pass(HOUR - 1);
        assert_eq!(first.lease_until, w.now + 1, "the premise: a millisecond left");
        let applied = send(&mut w, 1);
        assert!(events_of(&applied.events, EventKind::ItemClaimed).is_empty(), "{by}: {:?}", applied.events);
        assert_eq!(events_of(&applied.events, EventKind::ItemRenewed).len(), 1, "{by}");
        let held = w.item(&text).claim.expect("still claimed");
        assert_eq!((held.epoch, held.claimed_at, held.lease_until), (first.epoch, first.claimed_at, first.lease_until), "{by}: the same claim");

        // At its end, lapsed: a new claim.
        w.pass(1);
        assert_eq!(first.lease_until, w.now, "the premise: the lease ends now");
        let applied = send(&mut w, 2 * HOUR);
        assert!(events_of(&applied.events, EventKind::ItemRenewed).is_empty(), "{by}: {:?}", applied.events);
        let claimed = events_of(&applied.events, EventKind::ItemClaimed);
        assert_eq!(claimed.len(), 1, "{by}");
        assert_eq!(claimed[0].detail["thread"], serde_json::json!(writer), "{by}");
        assert_eq!(claimed[0].detail["lease_until"], serde_json::json!(w.now + 2 * HOUR), "{by}");
        assert_eq!(claimed[0].detail["took_over_from"], serde_json::Value::Null, "{by}");
        let held = w.item(&text).claim.expect("claimed again");
        assert!(held.epoch > first.epoch, "{by}: a new claim: {held:?}");
        assert_eq!((held.thread, held.lease_until, held.claimed_at), (writer.clone(), w.now + 2 * HOUR, Some(w.now)), "{by}");
        // The old run's epoch is over now.
        let stale = Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: text.clone(), reason: "Old run".into(), epoch: Some(first.epoch) });
        assert!(w.send(World::agent(&writer), stale).is_err(), "{by}: the lapsed claim's epoch is stale");
    }
}

/// Claimed again for the live holder, the claim's checks still hold: a bad
/// lease, a paused project and a role that no longer picks the item up are
/// each refused, and the claim is left as it was.
#[test]
fn claiming_for_the_live_holder_still_keeps_the_claims_checks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let writer = w.thread_in(&launch, &workhorse, "Writer");
    let mut file = item_under(&kit, "Write the release text");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    let (text, _) = w.file(w.member(), file);
    w.ok(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 10 * HOUR }));
    let held = w.item(&text).claim.expect("claimed");
    let for_writer = |lease| Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease });

    for actor in [w.member(), Actor::Hub] {
        let refused = w.refused(actor, for_writer(0));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
    assert_eq!(w.item(&text).claim.as_ref(), Some(&held), "a bad lease changes nothing");

    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold".into(), keep: Keep::default() }));
    for actor in [w.member(), Actor::Hub] {
        let refused = w.refused(actor, for_writer(HOUR));
        assert!(matches!(refused, Rejected::ProjectHeld { .. }), "{refused:?}");
    }
    assert_eq!(w.item(&text).claim.as_ref(), Some(&held), "a paused project changes nothing");
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));

    let revoke: Command = serde_json::from_value(serde_json::json!({
        "name": "role.update",
        "args": { "role": workhorse, "picks_up": { "closes_on": ["check"] } },
    }))
    .expect("a role's change");
    w.ok(w.member(), revoke);
    for actor in [w.member(), Actor::Hub] {
        let refused = w.refused(actor, for_writer(HOUR));
        assert!(matches!(refused, Rejected::RoleMayNot { .. }), "{refused:?}");
    }
    let after = w.item(&text).claim.expect("still claimed");
    assert_eq!((after.epoch, after.lease_until), (held.epoch, held.lease_until), "a role that no longer picks it up changes nothing");
}

/// A lane limit lowered since the holder claimed never refuses claiming
/// again for the live holder: it starts nothing new. A new claim in that
/// lane is still held back.
#[test]
fn claiming_for_the_live_holder_skips_a_lane_limit_lowered_since() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let hive = w.hive(&launch);
    let writer = w.thread(Some(&launch), "Writer");
    let other = w.thread(Some(&launch), "Other writer");
    let third = w.thread(Some(&launch), "Third writer");
    let hot = |w: &mut World, title: &str| {
        let mut file = item_under(&kit, title);
        file.holder = Some(Holder::Agent { role: None });
        file.lanes = vec!["hot".into()];
        file.auto_dispatch = Some(false);
        w.file(w.member(), file).0
    };
    let (a, b, c) = (hot(&mut w, "Hot one"), hot(&mut w, "Hot two"), hot(&mut w, "Hot three"));
    w.ok(World::agent(&writer), claim(&a, None));
    w.ok(World::agent(&other), claim(&b, None));
    let held = w.item(&a).claim.expect("claimed");
    let policy: Command = serde_json::from_value(serde_json::json!({
        "name": "project.set_check_in_policy",
        "args": { "lane_limits": { "hot": 1 } },
    }))
    .expect("a policy");
    w.ok(World::agent(&hive), policy);
    // The premise: the lane is full for a new claim.
    let refused = w.refused(World::agent(&third), claim(&c, None));
    assert!(refused.to_string().contains("lane limit"), "{refused}");

    w.pass(MINUTE);
    for actor in [w.member(), Actor::Hub] {
        let applied = w.send(actor, Command::ItemClaim(ItemClaim { item: a.clone(), thread: Some(writer.clone()), lease: 2 * HOUR }));
        let applied = applied.unwrap_or_else(|refused| panic!("refused past a lowered lane limit: {refused}"));
        assert_eq!(events_of(&applied.events, EventKind::ItemRenewed).len(), 1);
    }
    let after = w.item(&a).claim.expect("still claimed");
    assert_eq!((after.thread, after.epoch), (writer, held.epoch), "the same claim");
    assert_eq!(after.lease_until, w.now + 2 * HOUR);
}

/// A routine's run does not claim items (it files them, posts and sets
/// wakes), so it cannot claim one again for the thread that holds it: it
/// is refused and the claim is left as it was.
#[test]
fn a_routine_claiming_for_the_live_holder_is_refused() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    let held = w.item(&text).claim.expect("claimed");
    let create = serde_json::json!({
        "scope": { "kind": "workspace" },
        "name": "Nightly",
        "when": { "kind": "manual" },
        "does": { "kind": "check", "name": "ci" },
    });
    let create: Command = serde_json::from_value(serde_json::json!({ "name": "routine.create", "args": create })).expect("a command");
    let routine: RoutineId = made(&w.ok(w.member(), create));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    w.pass(MINUTE);
    let refused = w.refused(Actor::Routine { routine }, Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: 2 * HOUR }));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    assert_eq!(w.item(&text).claim, Some(held), "the claim is untouched");
}

/// B118 follow-up: `item.file`'s `claim` leaving `lease` out (or `null`),
/// decoded as the hub decodes it, claims for 30 minutes.
#[test]
fn filing_with_a_claim_that_leaves_the_lease_out_lasts_thirty_minutes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "Writer");
    for (title, claim) in [("Write the release text", serde_json::json!({})), ("Write the launch post", serde_json::json!({ "lease": null }))] {
        let filed: Command = serde_json::from_value(serde_json::json!({
            "name": "item.file",
            "args": { "outcome": kit, "title": title, "holder": { "kind": "agent" }, "claim": claim },
        }))
        .expect("decodes with no lease");
        let Command::ItemFile(filed) = filed else { unreachable!() };
        let (item, _) = w.file(World::agent(&writer), filed);
        let held = w.item(&item).claim.expect("claimed");
        assert_eq!((held.thread, held.lease_until), (writer.clone(), w.now + 30 * MINUTE), "{title}");
    }
}

/// HM-3 (Wave 4): an item another thread holds the live claim of is
/// refused whole, as a claim conflict: the item, its holder, that the
/// holder idles (a thread made and not yet run) and was put on it by hand,
/// when its lease ends, and never to retry. Nothing changes.
#[test]
fn claiming_another_threads_live_claim_is_a_terminal_claim_conflict() {
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    let held = w.item(&text).claim.expect("claimed");
    let refused = w.refused(World::agent(&other), claim(&text, None));
    let Rejected::ClaimConflict { code, item, holder, holder_state, dispatched, lease_until, retry } = &refused else {
        panic!("not a claim conflict: {refused:?}");
    };
    assert_eq!(
        (*code, item, holder, *holder_state, *dispatched, *lease_until, *retry),
        (ClaimConflictCode::ClaimConflict, &text, &writer, ClaimHolderState::Idle, ClaimDispatch::Manual, held.lease_until, false)
    );
    let said = refused.to_string();
    assert!(said.contains("Do not retry; take another item or thread_ask_peer") && said.contains(writer.as_str()), "{said}");
    assert_eq!(w.item(&text).claim, Some(held), "the holder's claim is untouched");
    // Once the lease lapses, the item is the next claimant's, as before.
    w.pass(2 * HOUR);
    w.ok(World::agent(&other), claim(&text, None));
    assert_eq!(w.item(&text).claim.unwrap().thread, other);
}

/// The thread that holds the live claim claiming again keeps the same
/// claim: its epoch unchanged, its lease refreshed and never shortened,
/// and the change said as a renewal, not a new claim.
#[test]
fn the_holder_claiming_again_refreshes_its_lease_and_keeps_its_claim() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    let first = w.item(&text).claim.expect("claimed");
    w.pass(10 * MINUTE);
    let again = w.ok(World::agent(&writer), claim(&text, None));
    assert_eq!(again.output, Output::Done);
    assert!(events_of(&again.events, EventKind::ItemClaimed).is_empty(), "{:?}", again.events);
    assert_eq!(events_of(&again.events, EventKind::ItemRenewed).len(), 1);
    let now = w.item(&text).claim.expect("still claimed");
    assert_eq!((now.thread.clone(), now.epoch), (writer.clone(), first.epoch), "the same claim");
    assert_eq!(now.lease_until, w.now + HOUR, "refreshed from now");
    // A shorter lease than is left keeps the claim's own end.
    let short = Command::ItemClaim(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: MINUTE });
    w.ok(World::agent(&writer), short);
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + HOUR);
    // Its fenced commands with the first epoch still go through.
    w.ok(World::agent(&writer), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: text.clone(), reason: "Waiting on the photos".into(), epoch: Some(first.epoch) }));
}

/// P2-1 (Wave 4): the holder claiming again is a claim as well as a
/// renewal: it clears the stuck note it left, as a first claim does, and
/// keeps the same claim. A bare renewal leaves the item stuck.
#[test]
fn the_holder_claiming_again_clears_its_stuck_note() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    let first = w.item(&text).claim.expect("claimed");
    let stuck = Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: text.clone(), reason: "Waiting on the photos".into(), epoch: None });
    w.ok(World::agent(&writer), stuck.clone());
    assert!(w.item(&text).stuck.is_some(), "stuck");
    w.ok(World::agent(&writer), renew(&text, None));
    assert!(w.item(&text).stuck.is_some(), "a heartbeat does not un-stick it");
    w.ok(World::agent(&writer), claim(&text, None));
    let item = w.item(&text);
    assert!(item.stuck.is_none(), "claiming again clears it: {:?}", item.stuck);
    assert_eq!(item.claim.map(|c| (c.thread, c.epoch)), Some((writer, first.epoch)), "the same claim");
}

/// P2-4 (Wave 4): a helper claiming its parent's item, which the parent
/// holds live, is told to work under its parent's claim and renew it
/// naming the parent, not that another thread holds the item.
#[test]
fn a_helper_claiming_its_parents_item_is_told_to_work_under_its_claim() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let writer = w.thread(Some(&launch), "Writer");
    let mut text = item_under(&kit, "Write the release text");
    text.holder = Some(Holder::Agent { role: None });
    let (text, _) = w.file(w.member(), text);
    w.ok(World::agent(&writer), claim(&text, None));
    let held = w.item(&text).claim.expect("claimed");
    let mut helper = new_thread(Some(&launch), "The review");
    helper.role = Some(w.project_role(&launch, ProjectRole::Workhorse));
    helper.parent = Some(ThreadParent { thread: writer.clone(), parent_as: ParentAs::Helper });
    let helper = made(&w.ok(World::agent(&writer), Command::ThreadCreate(helper)));

    let refused = w.refused(World::agent(&helper), claim(&text, None));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains(&format!("parent {writer} already holds the live claim")), "{said}");
    assert!(said.contains(&format!("`item_renew` naming `thread: {writer}`")), "{said}");
    assert_eq!(w.item(&text).claim, Some(held), "the parent's claim is untouched");
    // As it says: the helper renews its parent's claim by naming it.
    w.ok(World::agent(&helper), renew(&text, Some(&writer)));
}

// ------------------------------------- a renewal after its own claim ended

/// The words `item.renew` refuses with once `writer`'s own claim ended,
/// at `at`, `how` it ended.
fn ended(how: &str, at: Millis) -> String {
    format!("the item is not claimed (your previous claim {how} at {at}; reclaim with `item_claim` if you are resuming work)")
}

fn renew_refused(w: &mut World, item: &ItemId, thread: &ThreadId) -> Rejected {
    let refused = w.refused(World::agent(thread), renew(item, None));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    refused
}

/// Its own lease lapsed (`hub::lapse_leases`): a renewal says it timed
/// out, when, and that `item_claim` takes it back.
#[test]
fn renewing_after_ones_own_lease_lapsed_says_it_timed_out_and_how_to_reclaim() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(HOUR);
    w.tick();
    let lapsed_at = w.now;
    let item = w.item(&text);
    assert!(item.claim.is_none(), "the premise: its lease lapsed: {item:?}");
    let last = item.past_claims.last().expect("its ended claim");
    assert_eq!((last.thread.clone(), last.ended_how, last.ended_at), (writer.clone(), ClaimEndReason::TimedOut, lapsed_at));

    w.pass(MINUTE);
    let refused = renew_refused(&mut w, &text, &writer);
    assert_eq!(refused.to_string(), ended("timed out", lapsed_at));
    assert!(refused.to_string().contains("`item_claim`"));

    // Claiming again, as it says, works.
    w.ok(World::agent(&writer), claim(&text, None));
    assert_eq!(w.item(&text).claim.expect("claimed again").thread, writer);
}

/// Its claim was taken back (`item.batch` reclaim), its thread fenced off:
/// a renewal names the fence's reason and when, and `item_claim`.
#[test]
fn renewing_after_ones_claim_was_reclaimed_names_the_fence_and_how_to_reclaim() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    let project = w.item(&text).project.expect("its project");
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    let batch: Command = serde_json::from_value(serde_json::json!({
        "name": "item.batch",
        "args": { "project": project, "action": "reclaim", "items": [text], "note": "idle for a day" }
    }))
    .unwrap();
    match w.ok(w.member(), batch).output {
        Output::Batched { results, .. } => assert!(results.iter().all(|r| r.ok), "{results:?}"),
        other => panic!("a batch answered {other:?}"),
    }
    let reclaimed_at = w.now;
    let item = w.item(&text);
    let fenced = item.fenced.clone().expect("its thread fenced off");
    assert_eq!(fenced.thread, writer);
    assert_eq!(item.past_claims.last().map(|last| (last.ended_how, last.ended_at)), Some((ClaimEndReason::Stopped, reclaimed_at)));

    w.pass(MINUTE);
    let refused = renew_refused(&mut w, &text, &writer);
    assert_eq!(
        refused.to_string(),
        format!("the item is not claimed (your previous claim ended at {reclaimed_at}: {}; reclaim with `item_claim` if you are resuming work)", fenced.why)
    );
    assert!(refused.to_string().contains("idle for a day"), "{refused}");
}

/// Its claim was released (handed back): a renewal says so, when, and
/// that `item_claim` takes it back.
#[test]
fn renewing_after_releasing_ones_claim_says_it_was_released() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    w.ok(World::agent(&writer), Command::ItemRelease(ItemRelease { item: text.clone(), note: Some("handing over".into()) }));
    let released_at = w.now;
    assert_eq!(w.item(&text).past_claims.last().map(|last| last.ended_how), Some(ClaimEndReason::HandedBack));

    w.pass(MINUTE);
    let refused = renew_refused(&mut w, &text, &writer);
    assert_eq!(refused.to_string(), ended("was released", released_at));
}

/// Another thread's claim ended last (released, or reclaimed and fenced):
/// a renewal says only that it is not claimed, naming nothing of the
/// other thread's claim, as for an item never claimed.
#[test]
fn renewing_after_another_threads_claim_ended_says_only_not_claimed() {
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);
    // Its own claim, long gone, then another's after it.
    w.ok(World::agent(&writer), claim(&text, None));
    w.ok(World::agent(&writer), Command::ItemRelease(ItemRelease { item: text.clone(), note: None }));
    w.ok(World::agent(&other), claim(&text, None));
    w.pass(MINUTE);
    w.ok(World::agent(&other), Command::ItemRelease(ItemRelease { item: text.clone(), note: Some("not mine".into()) }));
    assert_eq!(renew_refused(&mut w, &text, &writer).to_string(), "the item is not claimed");

    // Another's claim taken back, that thread fenced off: still nothing of it.
    w.ok(World::agent(&other), claim(&text, None));
    let project = w.item(&text).project.expect("its project");
    let batch: Command = serde_json::from_value(serde_json::json!({
        "name": "item.batch",
        "args": { "project": project, "action": "reclaim", "items": [text], "note": "a secret reason" }
    }))
    .unwrap();
    w.ok(w.member(), batch);
    assert_eq!(w.item(&text).fenced.map(|f| f.thread), Some(other.clone()), "the premise: the other thread is fenced");
    let refused = renew_refused(&mut w, &text, &writer);
    assert_eq!(refused.to_string(), "the item is not claimed");
}

/// A two-hour claim outlives its thread's turns and a session rotation in
/// place: still held, its lease untouched, and renewed for four hours.
#[test]
fn a_two_hour_claim_survives_a_session_rotation_and_renews_for_four_hours() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 7_200_000 }));
    let first = w.item(&text).claim.expect("claimed");
    assert_eq!(first.lease_until, w.now + 7_200_000);

    let run_turn = |w: &mut World| {
        w.hub(Command::HubTurnWanted(TurnWanted { thread: writer.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        let turn = w.store.find::<Thread>(writer.as_str()).unwrap().unwrap().turn.expect("a turn is wanted");
        w.hub(Command::HubTurnStarted(TurnStart {
            thread: writer.clone(),
            turn,
            node: None,
            harness: None,
            model: None,
            after: None,
            place: None,
            message: None,
            sandbox_provider: None,
            sandbox_workspace: None,
            in_vm: false,
        }))
        .unwrap();
        w.pass(MINUTE);
        w.hub(Command::HubTurnEnded(OnThread { thread: writer.clone() })).unwrap();
    };
    run_turn(&mut w);
    w.pass(10 * MINUTE);
    w.tick();
    // It rotates its session in place, at rest, then runs on the fresh one.
    w.ok(World::agent(&writer), Command::ThreadRotate(ThreadRotate { thread: None, handoff: Some("Still on the release text.".into()), include_recent: None }));
    w.pass(MINUTE);
    run_turn(&mut w);
    // Resting well past the hub's old five-minute release, under its lease.
    w.pass(60 * MINUTE);
    w.tick();
    let held = w.item(&text).claim.expect("still claimed across the rotation");
    assert_eq!((held.thread.clone(), held.epoch, held.lease_until), (writer.clone(), first.epoch, first.lease_until), "the same claim, its lease untouched");

    let applied = w.ok(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: 14_400_000 }));
    assert_eq!(events_of(&applied.events, EventKind::ItemRenewed).len(), 1);
    let renewed = w.item(&text).claim.expect("renewed");
    assert_eq!((renewed.thread, renewed.epoch, renewed.lease_until), (writer, first.epoch, w.now + 14_400_000));
}

/// P2-2: the hub's `item.renew` (its keepalive of a claim whose thread
/// waits out a limit) only extends the lease: it is no word from the
/// holder, so the claim's nudge, stalled count and activity stay as they
/// were. The holder's own renewal still touches the claim.
#[test]
fn the_hubs_renewal_extends_the_lease_and_leaves_the_claims_idle_marks() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let kit = w.outcome(&launch, "Press kit");
    let hive = w.hive(&launch);
    // Nudged at 4 hours idle, never taken back here.
    let policy: Command = serde_json::from_value(serde_json::json!({
        "name": "project.set_check_in_policy",
        "args": { "nudge_idle_mins": 240, "reclaim_idle_mins": 0, "reclaim_after_check_ins": 5 },
    }))
    .expect("a policy");
    w.ok(World::agent(&hive), policy);
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let writer = w.thread_in(&launch, &workhorse, "Writer");
    let mut file = item_under(&kit, "Write the release text");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    let (text, _) = w.file(w.member(), file);
    w.ok(World::agent(&writer), Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease: 5 * HOUR }));
    let first = w.item(&text).claim.expect("claimed");
    w.pass(4 * HOUR + MINUTE);
    drain(&mut w, &launch);
    w.pass(10 * MINUTE);
    w.tick();
    let stalled = w.item(&text).claim.expect("still claimed");
    assert!(stalled.nudged_at.is_some() && stalled.idle_check_ins > 0, "the premise: nudged and counted stalled: {stalled:?}");

    // The hub's keepalive: lease extended, the same claim, its marks kept.
    w.hub(Command::ItemRenew(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: 2 * HOUR })).unwrap();
    let kept = w.item(&text).claim.expect("still claimed");
    assert_eq!((kept.epoch, kept.lease_until), (first.epoch, w.now + 2 * HOUR), "{kept:?}");
    assert_eq!((kept.nudged_at, kept.idle_check_ins, kept.active_at), (stalled.nudged_at, stalled.idle_check_ins, stalled.active_at), "the hub's renewal is no activity: {kept:?}");

    // The holder's own renewal is activity, as ever.
    w.pass(MINUTE);
    w.ok(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: 3 * HOUR }));
    let touched = w.item(&text).claim.expect("still claimed");
    assert_eq!((touched.nudged_at, touched.idle_check_ins, touched.active_at), (None, 0, Some(w.now)), "{touched:?}");
    assert_eq!((touched.epoch, touched.lease_until), (first.epoch, w.now + 3 * HOUR));
}

/// Its claim was let go unfenced when its thread was archived (`Stopped`)
/// on an item still open: a renewal says it was stopped, when, and that
/// `item_claim` takes it back.
#[test]
fn renewing_after_ones_claim_was_stopped_says_it_was_stopped() {
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: writer.clone() }));
    let stopped_at = w.now;
    let item = w.item(&text);
    assert_eq!(item.past_claims.last().map(|last| (last.ended_how, last.ended_at)), Some((ClaimEndReason::Stopped, stopped_at)), "{item:?}");
    assert!(item.fenced.is_none(), "the premise: let go unfenced: {:?}", item.fenced);
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: writer.clone() }));

    w.pass(MINUTE);
    let refused = renew_refused(&mut w, &text, &writer);
    assert_eq!(refused.to_string(), ended("was stopped", stopped_at));
}

/// An item no longer open (closed, dropped or parked for later) says so,
/// with how its own last claim ended, and never asks it to claim the item
/// again; another thread's last claim is never named.
#[test]
fn renewing_on_an_item_no_longer_open_says_its_state_and_never_to_reclaim() {
    // Closed by its holder: its claim finished.
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    w.ok(
        World::agent(&writer),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: text.clone(), proof: ProofOf::Manual { note: "sent".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
    let closed_at = w.now;
    assert_eq!(w.item(&text).past_claims.last().map(|last| last.ended_how), Some(ClaimEndReason::Finished));
    let refused = w.refused(World::agent(&writer), renew(&text, None));
    assert_eq!(refused.to_string(), format!("the item is closed (your previous claim finished at {closed_at})"));
    assert!(!refused.to_string().contains("item_claim"), "{refused}");
    let refused = w.refused(World::agent(&other), renew(&text, None));
    assert_eq!(refused.to_string(), "the item is closed", "another thread's claim is never named");

    // Dropped by the member while claimed.
    let mut w = World::new();
    let (text, writer, _) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: text.clone(), note: "No longer needed".into() }));
    let item = w.item(&text);
    assert_eq!(item.state, ItemState::Dropped);
    let last = item.past_claims.last().expect("its ended claim").clone();
    let refused = w.refused(World::agent(&writer), renew(&text, None));
    assert!(refused.to_string().starts_with("the item is dropped (your previous claim "), "{refused}");
    assert!(refused.to_string().ends_with(&format!(" at {})", last.ended_at)), "{refused}");
    assert!(!refused.to_string().contains("item_claim"), "{refused}");

    // Parked for later by its holder: said as a claim of it is refused,
    // "later (parked)" and who brings it back.
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);
    w.ok(World::agent(&writer), claim(&text, None));
    w.pass(MINUTE);
    w.ok(World::agent(&writer), Command::ItemPark(ItemPark { item: text.clone(), until: Some(w.now + HOUR), event: None, epoch: None }));
    let item = w.item(&text);
    assert_eq!(item.state, ItemState::Later);
    let last = item.past_claims.last().expect("its ended claim").clone();
    let brought_back = "its project's Hive or the member brings it back with `item_resume`";
    let refused = w.refused(World::agent(&writer), renew(&text, None)).to_string();
    assert!(refused.starts_with("the item is later (parked; your previous claim "), "{refused}");
    assert!(refused.ends_with(&format!(" at {}): {brought_back}", last.ended_at)), "{refused}");
    assert!(!refused.contains("item_claim"), "{refused}");
    let claim_refused = w.refused(World::agent(&other), claim(&text, None)).to_string();
    assert_eq!(claim_refused, format!("the item is later (parked): {brought_back}"));
    let refused = w.refused(World::agent(&other), renew(&text, None)).to_string();
    assert_eq!(refused, claim_refused, "another thread's renewal is told as its claim is, naming no one's claim");
}

/// No lease outlasts `MAX_ITEM_LEASE_MS` (72 hours): a longer one asked
/// for by a claim, a renewal, the holder claiming again or a filed item's
/// claim is cut to it, and a claim no one renews lapses then, Home or not
/// (no check-in needed). One past the end of time is still refused.
#[test]
fn no_lease_outlasts_the_longest_one() {
    assert_eq!(MAX_ITEM_LEASE_MS, 72 * HOUR);
    let mut w = World::new();
    let (text, writer, other) = setup(&mut w);

    // Claimed for a year: held for 72 hours.
    let year = 365 * 24 * HOUR;
    let long = |lease| Command::ItemClaim(ItemClaim { item: text.clone(), thread: None, lease });
    w.ok(World::agent(&writer), long(year));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + MAX_ITEM_LEASE_MS);
    // Exactly the longest: as asked.
    w.pass(HOUR);
    w.ok(World::agent(&writer), long(MAX_ITEM_LEASE_MS));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + MAX_ITEM_LEASE_MS);
    // Renewed for a year, by itself or the hub: 72 hours from now.
    w.pass(HOUR);
    w.ok(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: year }));
    assert_eq!(w.item(&text).claim.unwrap().lease_until, w.now + MAX_ITEM_LEASE_MS);
    w.pass(HOUR);
    w.ok(Actor::Hub, Command::ItemRenew(ItemClaim { item: text.clone(), thread: Some(writer.clone()), lease: year }));
    let held = w.item(&text).claim.unwrap();
    assert_eq!(held.lease_until, w.now + MAX_ITEM_LEASE_MS);
    // Past the end of time: refused, as before, the claim unchanged.
    let refused = w.refused(World::agent(&writer), Command::ItemRenew(ItemClaim { item: text.clone(), thread: None, lease: Millis::MAX }));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(w.item(&text).claim.unwrap(), held);

    // Never renewed again: it lapses at 72 hours and is the next one's.
    w.pass(MAX_ITEM_LEASE_MS - MINUTE);
    assert!(matches!(w.refused(World::agent(&other), claim(&text, None)), Rejected::ClaimConflict { .. }), "live up to its end");
    w.pass(MINUTE);
    w.ok(World::agent(&other), claim(&text, None));
    assert_eq!(w.item(&text).claim.unwrap().thread, other);

    // A filed item's claim for a year: 72 hours.
    let launch = w.project("Autumn launch");
    let kit = w.outcome(&launch, "Press kit");
    let filer = w.thread(Some(&launch), "Filer");
    let mut filed = item_under(&kit, "Write the autumn text");
    filed.holder = Some(Holder::Agent { role: None });
    filed.claim = Some(serde_json::from_value(serde_json::json!({ "lease": year })).expect("a claim"));
    let (item, _) = w.file(World::agent(&filer), filed);
    let held = w.item(&item).claim.expect("claimed");
    assert_eq!((held.thread, held.lease_until), (filer, w.now + MAX_ITEM_LEASE_MS));
}
