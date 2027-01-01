//! A thread whose wait for a turn was taken out of the queue
//! (`queue.cancel`) says when (`Thread::wait_cancelled_at`), while a message
//! from before that still waits and until a turn runs: what a device reads
//! to draw that message as queued, not as about to start, after a reload or
//! from another device.
//!
//! Run with `cargo test -p pill-record --test items wait_cancelled::`.

use crate::common;

use common::*;
use pill_proto::client::slim_thread;
use pill_proto::command::*;
use pill_proto::*;

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
}

fn wants(w: &mut World, thread: &ThreadId) -> Output {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
}

fn cancels(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::QueueCancel(OnQueued { who: Runner::Thread { thread: thread.clone() } }));
}

/// A machine for one turn at a time, taken; and a thread with a message
/// waiting for it.
fn waiting() -> (World, ThreadId, ThreadId) {
    let mut w = World::new();
    w.place("The machine", 1);
    let busy = w.thread(None, "Busy");
    says(&mut w, &busy, "Keep going");
    assert_eq!(wants(&mut w, &busy), Output::Started, "the premise: the machine is taken");
    let thread = w.thread(None, "Launch");
    says(&mut w, &thread, "Plan the launch");
    w.pass(10);
    assert!(matches!(wants(&mut w, &thread), Output::Queued { .. }), "the premise: it waits");
    assert_eq!(row(&w, &thread).wait_cancelled_at, None, "waiting is not cancelled");
    (w, busy, thread)
}

#[test]
fn a_cancelled_wait_is_said_while_what_it_waited_with_is_still_queued() {
    let (mut w, _, thread) = waiting();
    w.pass(1_000);
    cancels(&mut w, &thread);
    let r = row(&w, &thread);
    assert_eq!((r.state, r.queued.len()), (ThreadState::Asleep, 1), "at rest, its message still queued");
    assert_eq!(r.wait_cancelled_at, Some(w.now));
    assert!(r.queued[0].at <= w.now, "queued by then");
    let cancelled = w.now;
    // A list's cut of the row says it too: what a page just loaded reads first.
    let cut: serde_json::Value = serde_json::from_str(&slim_thread(&r)).unwrap();
    assert_eq!(cut["wait_cancelled_at"], serde_json::json!(cancelled));

    // One sent after it changes nothing of what it says of the first.
    w.pass(1_000);
    says(&mut w, &thread, "And the week after");
    let r = row(&w, &thread);
    assert_eq!(r.wait_cancelled_at, Some(cancelled));
    assert!(r.queued[1].at > cancelled, "not one it speaks of");

    // The first taken off the queue: nothing left that it speaks of.
    let first = r.queued[0].id.clone();
    w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.clone(), message: first }));
    let r = row(&w, &thread);
    assert_eq!((r.queued.len(), r.wait_cancelled_at), (1, None));
    assert!(serde_json::to_value(&r).unwrap().get("wait_cancelled_at").is_none(), "nothing said, nothing written");
    assert!(serde_json::from_str::<serde_json::Value>(&slim_thread(&r)).unwrap().get("wait_cancelled_at").is_none());
}

#[test]
fn a_turn_that_runs_ends_it() {
    let (mut w, busy, thread) = waiting();
    says(&mut w, &thread, "And the week after");
    w.pass(1_000);
    cancels(&mut w, &thread);
    assert!(row(&w, &thread).wait_cancelled_at.is_some());
    w.hub(Command::HubTurnEnded(OnThread { thread: busy })).unwrap();
    w.pass(1_000);
    assert_eq!(wants(&mut w, &thread), Output::Started);
    let r = row(&w, &thread);
    assert_eq!((r.state, r.queued.len(), r.wait_cancelled_at), (ThreadState::Running, 2, None));
    // Nor said again once that turn is over, the second next.
    let first = r.queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: first })).unwrap();
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
    assert_eq!(row(&w, &thread).wait_cancelled_at, None);
}

#[test]
fn a_cancelled_wait_with_nothing_queued_says_nothing() {
    let mut w = World::new();
    w.place("The machine", 1);
    let busy = w.thread(None, "Busy");
    says(&mut w, &busy, "Keep going");
    assert_eq!(wants(&mut w, &busy), Output::Started, "the premise: the machine is taken");
    let thread = w.thread(None, "Launch");
    assert!(matches!(wants(&mut w, &thread), Output::Queued { .. }), "the premise: it waits");
    let r = row(&w, &thread);
    assert_eq!((r.state, r.queued.len()), (ThreadState::Queued, 0), "the premise: with nothing queued");
    w.pass(1_000);
    cancels(&mut w, &thread);
    let r = row(&w, &thread);
    assert_eq!((r.state, r.wait_cancelled_at), (ThreadState::Asleep, None), "nothing rests there");
    // One sent after it is no cancelled wait's.
    says(&mut w, &thread, "Plan the launch");
    assert_eq!(row(&w, &thread).wait_cancelled_at, None);
}

#[test]
fn a_row_from_before_it_was_kept_reads_with_none() {
    let (mut w, _, thread) = waiting();
    cancels(&mut w, &thread);
    let mut json = serde_json::to_value(row(&w, &thread)).unwrap();
    assert!(json.as_object_mut().unwrap().remove("wait_cancelled_at").is_some());
    assert_eq!(serde_json::from_value::<Thread>(json).unwrap().wait_cancelled_at, None);
}

/// A channel's message says its provider's time, which may be ahead of the
/// hub's clock: it was queued before the cancel all the same, so the row
/// says so, by the hub's clock; and one that comes after it is not one the
/// cancel speaks of.
#[test]
fn a_channel_message_ahead_of_the_hubs_clock_is_one_from_before_the_cancel() {
    const AHEAD: Millis = 10 * MINUTE;
    let mut w = World::new();
    let machine = w.place("The machine", 1);
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into(), "email".into(), "group_id".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }));
    // Off, not taken: his conversation never waits for a machine's room.
    let off = PlaceUpdate { place: machine, name: None, kind: None, at_once: None, when_full: None, state: Some(PlaceState::Off), keeps_idle: None, updates: None, clear_keeps_idle: false, region: None };
    w.ok(w.member(), Command::PlaceUpdate(off));
    let sent = w.now + AHEAD;
    w.hub(Command::HubChannelReceived(ChannelReceived::text("imessage", owner.clone(), "What is on today?", sent))).unwrap();
    let thread = w.store.all::<Thread>().unwrap().into_iter().find(|t| t.queued.iter().any(|m| m.via.is_some())).expect("the owner's conversation").id;
    assert_eq!(row(&w, &thread).queued[0].at, sent, "the premise: the provider's time");
    assert!(matches!(wants(&mut w, &thread), Output::Queued { .. }), "the premise: it waits");
    w.pass(1_000);
    cancels(&mut w, &thread);
    let r = row(&w, &thread);
    assert_eq!((r.state, r.queued.len(), r.wait_cancelled_at), (ThreadState::Asleep, 1, Some(w.now)));
    assert!(r.queued[0].at <= w.now, "one from before it: {}", r.queued[0].at);

    // The next joins it, ahead of the hub's clock again: something new.
    w.pass(1_000);
    let sent = w.now + AHEAD;
    let came = w.hub(Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "And tomorrow?", sent))).unwrap();
    assert_eq!(events_of(&came.events, EventKind::ThreadMessageQueued).len(), 1);
    assert_eq!(row(&w, &thread).wait_cancelled_at, None, "nothing rests there");
}
