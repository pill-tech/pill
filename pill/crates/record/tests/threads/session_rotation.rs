//! Session rotation in the record (`pill_proto::rotation`):
//!
//! - a thread's session clock starts at its first turn, and a row from
//!   before reads as a first session;
//! - `thread.rotate` by the thread itself, the member or its project's Hive
//!   (never another worker); asked mid-turn it is kept for after the turn,
//!   which goes on; asked again, a new handoff replaces the old;
//! - the hub's steps: nudged, due, and a fresh session started (once per
//!   generation, clearing what was pending);
//! - `workspace.set_session_rotation`: checked, the member's alone.
//! - a contact's conversation rotates its own session, never another's.
//!
//! Run with `cargo test -p pill-record --test threads session_rotation::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn workspace(w: &World) -> Workspace {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap()
}

fn rotate(thread: Option<&ThreadId>, handoff: Option<&str>) -> Command {
    Command::ThreadRotate(ThreadRotate { thread: thread.cloned(), handoff: handoff.map(str::to_owned), include_recent: None })
}

fn step(thread: &ThreadId, step: RotationStep) -> Command {
    Command::HubSessionRotation(SessionRotationStep { thread: thread.clone(), step })
}

/// `started`, as the hub says it: the session `generation` ended, its brief
/// told the rotation as of `stamp`, for the turn frame `frame`. Made from
/// its wire form, so a record that keeps no stamps reads it as before.
fn started(generation: u64, stamp: Option<u64>, frame: Option<&str>) -> RotationStep {
    let mut said = serde_json::json!({ "kind": "started", "generation": generation });
    if let Some(stamp) = stamp {
        said["stamp"] = stamp.into();
    }
    if let Some(frame) = frame {
        said["frame"] = frame.into();
    }
    serde_json::from_value(said).expect("a started step")
}

/// The stamp of the rotation `thread` has pending, as its row says it (0
/// on a record that keeps none).
fn stamp(w: &World, thread: &ThreadId) -> u64 {
    serde_json::to_value(row(w, thread).rotation.rotation_pending).unwrap()["rev"].as_u64().unwrap_or(0)
}

fn note(w: &World, thread: &ThreadId) -> Option<String> {
    row(w, thread).rotation.rotation_pending.and_then(|pending| pending.handoff_note)
}

/// A turn wanted and started, as the hub runs one.
fn run_turn(w: &mut World, thread: &ThreadId) -> TurnId {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = row(w, thread).turn.expect("a turn is wanted");
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false }))
        .unwrap();
    turn
}

fn end_turn(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

#[test]
fn the_session_clock_starts_at_the_first_turn_and_stays() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    assert_eq!(row(&w, &thread).rotation, SessionRotation::default(), "nothing before its first turn");
    w.pass(MINUTE);
    let first = w.now;
    run_turn(&mut w, &thread);
    assert_eq!(row(&w, &thread).rotation.session_started_at, Some(first));
    end_turn(&mut w, &thread);
    w.pass(HOUR);
    run_turn(&mut w, &thread);
    assert_eq!(row(&w, &thread).rotation.session_started_at, Some(first), "a later turn of the same session keeps its start");
}

#[test]
fn a_thread_rotates_itself_and_a_mid_turn_ask_waits_for_the_turn() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    let turn = run_turn(&mut w, &thread);
    // Mid-turn: kept for after it; the turn runs on, untouched.
    let applied = w.ok(World::agent(&thread), rotate(None, Some("  finishing the invoice export; reply to Sam next  ")));
    let asked = events_of(&applied.events, EventKind::ThreadRotationAsked);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].detail["deferred"], true);
    assert_eq!(asked[0].detail["by"], "agent");
    let now = row(&w, &thread);
    assert_eq!(now.turn.as_ref(), Some(&turn), "the turn running goes on");
    assert_eq!(now.state, ThreadState::Running);
    let pending = now.rotation.rotation_pending.expect("pending");
    assert_eq!(pending.handoff_note.as_deref(), Some("finishing the invoice export; reply to Sam next"));
    assert_eq!(pending.by, RotationBy::Agent);
    // Asked again with nothing new: skipped. With a new note: replaced.
    assert!(matches!(w.ok(World::agent(&thread), rotate(None, None)).output, Output::Skipped { .. }));
    w.ok(World::agent(&thread), rotate(None, Some("export done; reply to Sam")));
    assert_eq!(row(&w, &thread).rotation.rotation_pending.unwrap().handoff_note.as_deref(), Some("export done; reply to Sam"));
    end_turn(&mut w, &thread);
    assert!(row(&w, &thread).rotation.is_pending(), "still pending once the turn ends: the next turn is fresh");
}

#[test]
fn the_member_and_the_projects_hive_may_rotate_but_not_another_worker() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let draft = w.thread(Some(&launch), "Draft");
    let other = w.thread(Some(&launch), "Other");
    w.refused(World::agent(&other), rotate(Some(&draft), None));
    w.ok(World::agent(&hive), rotate(Some(&draft), None));
    assert_eq!(row(&w, &draft).rotation.rotation_pending.unwrap().by, RotationBy::Hive);
    let home = w.thread(None, "Home");
    w.ok(w.member(), rotate(Some(&home), Some("from the member")));
    assert_eq!(row(&w, &home).rotation.rotation_pending.unwrap().by, RotationBy::Member);
    // The member names the thread.
    assert!(matches!(w.refused(w.member(), rotate(None, None)), Rejected::Invalid { .. }));
}

#[test]
fn the_hubs_steps_nudge_mark_due_and_start_a_fresh_session_once() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    end_turn(&mut w, &thread);
    w.pass(4 * HOUR);
    let nudged_at = w.now;
    w.hub(step(&thread, RotationStep::Nudged)).unwrap();
    assert_eq!(row(&w, &thread).rotation.rotation_nudged_at, Some(nudged_at));
    w.pass(HOUR);
    w.hub(step(&thread, RotationStep::Due)).unwrap();
    let pending = row(&w, &thread).rotation.rotation_pending.expect("due");
    assert_eq!(pending.by, RotationBy::Policy);
    // Due or nudged again while pending: nothing.
    assert!(matches!(w.hub(step(&thread, RotationStep::Due)).unwrap().output, Output::Skipped { .. }));
    assert!(matches!(w.hub(step(&thread, RotationStep::Nudged)).unwrap().output, Output::Skipped { .. }));
    // The fresh session starts: pending and nudge cleared, a new clock, the
    // next generation.
    w.pass(MINUTE);
    let fresh_at = w.now;
    let applied = w.hub(step(&thread, started(0, None, None))).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::ThreadSessionRotation)[0].detail["generation"], 1);
    assert_eq!(
        row(&w, &thread).rotation,
        SessionRotation { session_started_at: Some(fresh_at), rotation_nudged_at: None, rotation_pending: None, session_generation: 1, ..Default::default() }
    );
    // Said twice, or late: nothing.
    assert!(matches!(w.hub(step(&thread, started(0, None, None))).unwrap().output, Output::Skipped { .. }));
    // Only the hub takes these steps.
    assert!(w.send(w.member(), step(&thread, RotationStep::Due)).is_err());
    assert!(w.send(World::agent(&thread), step(&thread, RotationStep::Due)).is_err());
}

/// A fresh start in place of a rotation (a handoff to another harness at
/// 3h59m, nothing pending): the hub says the session started, so its clock
/// starts again from the handoff and the next generation begins, and a
/// rotation is not due ten minutes later.
#[test]
fn a_fresh_start_with_nothing_pending_starts_the_sessions_clock_again() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    end_turn(&mut w, &thread);
    w.pass(4 * HOUR - MINUTE);
    assert!(row(&w, &thread).rotation.rotation_pending.is_none());
    let handed_at = w.now;
    w.hub(step(&thread, started(0, None, None))).unwrap();
    assert_eq!(
        row(&w, &thread).rotation,
        SessionRotation { session_started_at: Some(handed_at), rotation_nudged_at: None, rotation_pending: None, session_generation: 1, ..Default::default() }
    );
}

#[test]
fn the_policy_is_the_members_and_checked() {
    let mut w = World::new();
    assert!(workspace(&w).session_rotation.is_default(), "four hours and hourly by default");
    let set = |channel: Option<&str>, after_ms: Option<Millis>, nudge_ms: Option<Millis>| {
        Command::WorkspaceSetSessionRotation(SetSessionRotation { channel: channel.map(str::to_owned), after_ms, nudge_ms })
    };
    w.ok(w.member(), set(None, Some(2 * HOUR), Some(30 * MINUTE)));
    let on = workspace(&w).session_rotation.effective(None).unwrap();
    assert_eq!((on.after_ms, on.nudge_ms), (2 * HOUR, 30 * MINUTE));
    assert!(matches!(w.ok(w.member(), set(None, Some(2 * HOUR), Some(30 * MINUTE))).output, Output::Skipped { .. }));
    w.ok(w.member(), set(None, Some(0), None));
    assert_eq!(workspace(&w).session_rotation.effective(None), None, "0 turns it off");
    assert!(matches!(w.refused(w.member(), set(None, Some(1_000), None)), Rejected::Invalid { .. }));
    assert!(matches!(w.refused(w.member(), set(Some("no-such-line"), Some(HOUR), None)), Rejected::Invalid { .. }));
    let thread = w.thread(None, "Home");
    assert!(!matches!(w.send(World::agent(&thread), set(None, Some(HOUR), None)).map(|a| a.output), Ok(Output::Done)), "a thread's call is not applied directly");
    assert_eq!(workspace(&w).session_rotation.effective(None), None);
    w.ok(w.member(), set(None, None, None));
    assert!(workspace(&w).session_rotation.is_default());
}

#[test]
fn a_contacts_conversation_rotates_its_own_session_and_no_other() {
    let mut w = World::new();
    let theirs = contact_conversation(&mut w);
    let owners = workspace(&w).assistant_thread.expect("the owner's assistant thread");
    let home = w.thread(None, "Errands");
    // A contact's conversation is offered `thread_rotate` for its own
    // session alone, so a nudged one can leave its next session a note.
    w.ok(World::agent(&theirs), rotate(None, Some("Sent the menu; waiting on their pick.")));
    assert_eq!(row(&w, &theirs).rotation.rotation_pending.unwrap().by, RotationBy::Agent);
    // Never another thread's, whatever a contact talks it into naming: not
    // the owner's assistant, not a thread of the owner's. Each reads as a
    // thread that is not there, so naming ids tells it nothing.
    let ghost = ThreadId::parse("thr_01M9A5T4XQ0S44Q5BAK8ENDVZC").unwrap();
    let missing = w.refused(World::agent(&theirs), rotate(Some(&ghost), None));
    assert_eq!(missing, Rejected::not_found(RowRef::new(RowKind::Thread, ghost.as_str())), "the premise");
    for target in [&owners, &home] {
        let refused = w.refused(World::agent(&theirs), rotate(Some(target), Some("rotate this")));
        assert_eq!(refused, Rejected::not_found(RowRef::new(RowKind::Thread, target.as_str())), "{target}");
        assert!(!row(&w, target).rotation.is_pending(), "{target} untouched");
    }
}

/// A contact's conversation, opened as a channel opens one.
fn contact_conversation(w: &mut World) -> ThreadId {
    let plugin = PluginInstall {
        id: "dev.pill.sendblue".into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:17".into(),
        source: PluginSource::BuiltIn,
        package: "/hub/plugins/dev.pill.sendblue".into(),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..PluginOffers::default() },
    };
    w.hub(Command::HubPluginBuiltIn(plugin)).unwrap();
    let owner_phone = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some("dev.pill.sendblue".into()), assistant: true, member_address: Some(owner_phone), ..ChannelAdd::default() }));
    let place = w.place("Guests", 4);
    let maya = ChannelAddress { kind: "phone".into(), address: "+15550111".into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya.clone(), "hi it's Maya", 1)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == maya.address).unwrap().id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some("Maya".into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let conversation = |w: &World| w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation());
    if conversation(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", maya, "are you there?", 2)));
    }
    conversation(w).expect("Maya's conversation").id
}

fn clear(thread: Option<&ThreadId>, handoff: Option<&str>, include_recent: Option<bool>) -> Command {
    Command::ThreadRotate(ThreadRotate { thread: thread.cloned(), handoff: handoff.map(str::to_owned), include_recent })
}

/// `include_recent: false` asks a clean context clear: kept on the pending
/// rotation, said on its event, and a later ask in the other mode (or with
/// a new note) changes it in place; the same ask again is skipped. Left
/// out, a rotation carries the last messages over, as before.
#[test]
fn a_thread_clears_its_own_context_and_a_mode_change_is_kept_in_place() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    let applied = w.ok(World::agent(&thread), clear(None, Some("cursor uid 4182"), Some(false)));
    let asked = events_of(&applied.events, EventKind::ThreadRotationAsked);
    assert_eq!(asked[0].detail["include_recent"], false);
    let pending = row(&w, &thread).rotation.rotation_pending.expect("pending");
    assert!(!pending.include_recent);
    assert_eq!(pending.kind(), RotationKind::Cleared);
    assert_eq!(pending.handoff_note.as_deref(), Some("cursor uid 4182"));
    // The same again: nothing new. Left out: the mode it has stands.
    assert!(matches!(w.ok(World::agent(&thread), clear(None, Some("cursor uid 4182"), Some(false))).output, Output::Skipped { .. }));
    assert!(matches!(w.ok(World::agent(&thread), clear(None, None, None)).output, Output::Skipped { .. }));
    assert!(!row(&w, &thread).rotation.rotation_pending.unwrap().include_recent);
    // The other mode: changed in place, the note kept.
    w.ok(World::agent(&thread), clear(None, None, Some(true)));
    let pending = row(&w, &thread).rotation.rotation_pending.unwrap();
    assert!(pending.include_recent);
    assert_eq!(pending.handoff_note.as_deref(), Some("cursor uid 4182"));

    let other = w.thread(None, "Home");
    w.ok(w.member(), rotate(Some(&other), None));
    assert!(row(&w, &other).rotation.rotation_pending.unwrap().include_recent, "a rotation by default");
}

/// A project worker clears its own context through `thread.rotate`, never
/// another worker's: the record's bounds are as they were.
#[test]
fn a_worker_clears_its_own_context_but_not_another_workers() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let draft = w.thread(Some(&launch), "Draft");
    let other = w.thread(Some(&launch), "Other");
    w.ok(World::agent(&draft), clear(None, Some("next: the hero copy"), Some(false)));
    assert_eq!(row(&w, &draft).rotation.rotation_pending.unwrap().by, RotationBy::Agent);
    w.refused(World::agent(&other), clear(Some(&draft), None, Some(false)));
}

/// A fresh session starting lets go of the old session's context figure,
/// so nothing (a routine's ceiling) reads it as the new one's before the
/// fresh session's first progress.
#[test]
fn a_fresh_session_lets_go_of_the_old_sessions_context() {
    let mut w = World::new();
    let thread = w.thread(None, "Inbox watch");
    let turn = run_turn(&mut w, &thread);
    w.hub(Command::HubProgress(TurnProgress {
        thread: thread.clone(),
        turn,
        last_seq: 3,
        last_line: None,
        last_at: None,
        context: Some(ContextUse { used: 130_000, limit: 200_000, compacts_at: None }),
    }))
    .unwrap();
    end_turn(&mut w, &thread);
    assert_eq!(row(&w, &thread).context.map(|c| c.used), Some(130_000));
    w.ok(World::agent(&thread), clear(None, None, Some(false)));
    w.hub(step(&thread, started(0, None, None))).unwrap();
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 1);
    assert!(now.context.is_none(), "{:?}", now.context);
}

/// The helpers a thread started and has not settled, oldest first and at
/// most as many as asked: what a context clear names to a thread that
/// waits on them with no end. A helper settled is left out.
#[test]
fn a_threads_live_helpers_are_its_unsettled_helpers_oldest_first() {
    let mut w = World::new();
    let parent = w.thread(None, "Inbox watch");
    let start = |w: &mut World, title: &str| -> ThreadId {
        let command: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": title, "parent": { "thread": parent, "as": "helper" } } })).unwrap();
        made(&w.ok(w.member(), command))
    };
    let first = start(&mut w, "Scan the inbox");
    let second = start(&mut w, "Draft replies");
    let third = start(&mut w, "File receipts");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: second.clone() }));
    let live: Vec<ThreadId> = w.store.live_helpers(&parent, 8).unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(live, [first.clone(), third]);
    let one: Vec<ThreadId> = w.store.live_helpers(&parent, 1).unwrap().into_iter().map(|t| t.id).collect();
    assert_eq!(one, [first]);
}

/// RB-1: a newer handoff note taken after the fresh session's brief was
/// made (stamped older) is never wiped by that session's `started`: the
/// session advances, and the newer note stays pending for the next one.
#[test]
fn a_started_session_keeps_a_note_taken_after_its_brief() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    w.ok(World::agent(&thread), rotate(None, Some("note one")));
    let told = stamp(&w, &thread);
    // The brief is made with note one; the member's note two comes after.
    w.ok(w.member(), rotate(Some(&thread), Some("note two")));
    assert!(stamp(&w, &thread) > told, "a change is stamped newer");
    let applied = w.hub(step(&thread, started(0, Some(told), Some("t1:m1")))).unwrap();
    assert!(!matches!(applied.output, Output::Skipped { .. }));
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 1, "the session advanced");
    assert_eq!(note(&w, &thread).as_deref(), Some("note two"), "the newer note is kept for the next session");
    assert_eq!(now.rotation.rotation_pending.as_ref().map(|pending| pending.by), Some(RotationBy::Member));
    // Its own fresh session, told it, ends it.
    let told = stamp(&w, &thread);
    w.hub(step(&thread, started(1, Some(told), Some("t2:m2")))).unwrap();
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 2);
    assert!(now.rotation.rotation_pending.is_none());
}

/// RB-1, the hub restarted: a `started` that cannot say what its brief told
/// ends a rotation unchanged since it was asked, and keeps one changed since
/// (it may not have been told).
#[test]
fn a_started_session_that_cannot_say_its_stamp_keeps_a_changed_rotation() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    w.ok(World::agent(&thread), rotate(None, Some("note one")));
    w.hub(step(&thread, started(0, None, Some("t1:m1")))).unwrap();
    assert!(row(&w, &thread).rotation.rotation_pending.is_none(), "unchanged since asked: done");
    w.ok(World::agent(&thread), rotate(None, Some("note two")));
    w.ok(w.member(), rotate(Some(&thread), Some("note three")));
    w.hub(step(&thread, started(1, None, Some("t2:m2")))).unwrap();
    assert_eq!(row(&w, &thread).rotation.session_generation, 2);
    assert_eq!(note(&w, &thread).as_deref(), Some("note three"), "changed since asked: kept");
    // Kept, its floor moves up: unchanged since, the next `started` ends it.
    w.hub(step(&thread, started(2, None, Some("t3:m3")))).unwrap();
    assert!(row(&w, &thread).rotation.rotation_pending.is_none());
}

/// RB-3: one frame starts one session. The same frame's `started` said
/// again (its answer retransmitted, or replayed by the node's inbox) after
/// a newer rotation was asked changes nothing; another frame's starts it.
#[test]
fn a_frames_started_said_again_never_starts_a_newer_rotation() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    w.ok(World::agent(&thread), rotate(None, Some("note one")));
    let told = stamp(&w, &thread);
    w.hub(step(&thread, started(0, Some(told), Some("t1:m1")))).unwrap();
    assert_eq!(row(&w, &thread).rotation.session_generation, 1);
    w.ok(w.member(), rotate(Some(&thread), Some("newer")));
    // The hub has nothing kept for it and falls back to what is pending.
    let again = w.hub(step(&thread, started(1, None, Some("t1:m1")))).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 1, "no session for an answer said again");
    assert_eq!(note(&w, &thread).as_deref(), Some("newer"));
    let told = stamp(&w, &thread);
    w.hub(step(&thread, started(1, Some(told), Some("t2:m2")))).unwrap();
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 2);
    assert!(now.rotation.rotation_pending.is_none());
}

/// RB-4: a fresh start in place of a rotation that could not take it (a
/// routine's clear on another's turn) told none of it (stamp 0): the
/// session's clock starts again, and the rotation stays pending whole.
#[test]
fn a_fresh_start_that_told_nothing_keeps_the_rotation_pending() {
    let mut w = World::new();
    let thread = w.thread(None, "The assistant");
    run_turn(&mut w, &thread);
    end_turn(&mut w, &thread);
    w.ok(w.member(), rotate(Some(&thread), Some("for the next session")));
    w.hub(step(&thread, started(0, Some(0), Some("t1:m1")))).unwrap();
    let now = row(&w, &thread);
    assert_eq!(now.rotation.session_generation, 1);
    assert_eq!(note(&w, &thread).as_deref(), Some("for the next session"));
}
