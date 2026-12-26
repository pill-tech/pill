//! A thread rewound to a member's message (Track 1A): who may, the version
//! it goes on as (nothing rewritten), what it stops and withdraws, the
//! words it gives back, and the first turn after it naming its message.
//!
//! Run with `cargo test -p pill-record --test threads rewinds::`.

use crate::common;

use std::sync::{Arc, Mutex};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{Said, SqliteStore, Transcripts};

/// The messages members sent, as a transcript would have them.
#[derive(Clone, Default)]
struct Sent(Arc<Mutex<Vec<(ThreadId, u64, Said)>>>);

impl Sent {
    fn say(&self, thread: &ThreadId, seq: u64, member: &MemberId, text: &str) {
        self.0.lock().unwrap().push((thread.clone(), seq, Said { member: member.clone(), text: text.into(), at: None }));
    }
}

impl Transcripts for Sent {
    fn message(&self, thread: &ThreadId, seq: u64) -> Option<Said> {
        self.0.lock().unwrap().iter().find(|(t, s, _)| t == thread && *s == seq).map(|(_, _, said)| said.clone())
    }
}

fn world(sent: &Sent) -> World {
    World::with(SqliteStore::in_memory().unwrap().with_transcripts(Box::new(sent.clone())))
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

fn rewind(thread: &ThreadId, message_seq: u64) -> ThreadRewind {
    ThreadRewind { thread: thread.clone(), message_seq, restore_files: false, confirm_conflicts: false, version: None, files: None, message_files: Vec::new(), held_at: None }
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn started(thread: &ThreadId, turn: &TurnId, after: u64, message: Option<&str>) -> Command {
    Command::HubTurnStarted(TurnStart {
        thread: thread.clone(),
        turn: turn.clone(),
        node: None,
        harness: None,
        model: None,
        after: Some(after),
        place: None,
        message: message.map(str::to_owned),
        sandbox_provider: None,
        sandbox_workspace: None,
        in_vm: false,
    })
}

/// The member, or the thread itself, rewinds it; another thread may not,
/// and a piece no member sent is no message to rewind to. Nothing changes
/// on a refusal.
#[test]
fn only_the_member_or_the_thread_itself_rewinds_it_and_only_to_a_members_message() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    let other = w.thread(None, "Someone else");
    sent.say(&notes, 3, &w.owner, "Draft the notes for 4.2");
    let before = row(&w, &notes);

    let refused = w.refused(World::agent(&other), Command::ThreadRewind(rewind(&notes, 3)));
    assert!(refused.to_string().contains("thread.rewind") || matches!(refused, Rejected::NotFound { .. } | Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(w.member(), Command::ThreadRewind(rewind(&notes, 9)));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!(row(&w, &notes).versions, before.versions);

    let done = w.ok(World::agent(&notes), Command::ThreadRewind(rewind(&notes, 3)));
    assert!(matches!(done.output, Output::ThreadRewound { version: 2, .. }), "{:?}", done.output);
}

/// A rewind is a new version that shows only what came before the message,
/// with no message of its own queued; the old version is kept whole. The
/// words rewound to come back, with what the node did to the files.
#[test]
fn a_rewind_is_a_version_showing_what_came_before_and_gives_the_words_back() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 1, &w.owner, "Draft the notes");
    sent.say(&notes, 5, &w.owner, "Now add the changelog");
    let files = RewoundFiles { has_git_checkpoints: true, restored: vec!["CHANGELOG.md".into()], safety_ref: Some("refs/pill/checkpoints/x/safety-1".into()), checkpoint_turns: 1, turns_without_checkpoints: 0 };
    let done = w.ok(w.member(), Command::ThreadRewind(ThreadRewind { restore_files: true, files: Some(files.clone()), ..rewind(&notes, 5) }));
    match &done.output {
        Output::ThreadRewound { thread, version, message_seq, text, has_git_checkpoints, restored, safety_ref, .. } => {
            assert_eq!((thread, *version, *message_seq), (&notes, 2, 5));
            assert_eq!(text, "Now add the changelog", "the words come back, to say again");
            assert!(*has_git_checkpoints);
            assert_eq!(restored, &files.restored);
            assert_eq!(safety_ref, &files.safety_ref);
        }
        other => panic!("{other:?}"),
    }
    let said = events_of(&done.events, EventKind::ThreadRewound);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["version"], 2);
    assert_eq!(said[0].detail["message_seq"], 5);
    assert_eq!(said[0].detail["restored"][0], "CHANGELOG.md");

    let thread = row(&w, &notes);
    assert!(thread.queued.is_empty(), "a rewind queues no message: the member says the next");
    let v2 = thread.versions.iter().find(|v| v.n == 2).unwrap();
    assert_eq!((v2.parent, v2.edited, v2.from, v2.message.as_deref()), (1, Some(5), None, None));
    assert!(ThreadVersion::shows(&thread.versions, 2, 4), "what came before the message");
    assert!(!ThreadVersion::shows(&thread.versions, 2, 5), "the message itself is set aside");
    assert!(!ThreadVersion::shows(&thread.versions, 2, 8));
    assert!(ThreadVersion::shows(&thread.versions, 1, 8), "the old version is kept whole");
}

/// Rewound while a turn runs: the turn is asked to stop, and the first turn
/// after (for the member's next message) begins the version and names its
/// message, so a turn sent again for it forks as the first did.
#[test]
fn a_rewind_stops_the_running_turn_and_its_first_turn_names_its_message() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let page = w.thread(None, "Build the page");
    sent.say(&page, 2, &w.owner, "Use the blue hero");
    w.hub(wants(&page)).unwrap();
    let turn = row(&w, &page).turn.expect("a turn");
    w.hub(started(&page, &turn, 1, None)).unwrap();
    assert_eq!(row(&w, &page).state, ThreadState::Running);

    let done = w.ok(w.member(), Command::ThreadRewind(rewind(&page, 2)));
    let stops = events_of(&done.events, EventKind::ThreadInterruptAsked);
    assert_eq!(stops.len(), 1, "the running turn is asked to stop");
    assert_eq!(stops[0].detail["why"], "rewound");
    assert_eq!(events_of(&done.events, EventKind::ThreadRewound)[0].detail["stopped"], turn.to_string());

    // The turn ends; the member's next message starts the next turn.
    let ended: TurnEnd = serde_json::from_value(serde_json::json!({ "thread": page, "turn": turn, "how": "interrupted", "reason": "the thread was rewound" })).unwrap();
    w.hub(Command::HubTurnEnd(ended)).unwrap();
    w.hub(wants(&page)).unwrap();
    let next = row(&w, &page).turn.expect("the next turn");
    w.hub(started(&page, &next, 9, Some("msg_next"))).unwrap();
    let thread = row(&w, &page);
    let v1 = thread.versions.iter().find(|v| v.n == 1).unwrap();
    let v2 = thread.versions.iter().find(|v| v.n == 2).unwrap();
    assert_eq!((v1.from, v1.until), (Some(0), Some(9)));
    assert_eq!((v2.from, v2.message.as_deref()), (Some(10), Some("msg_next")));
    assert!(ThreadVersion::shows(&thread.versions, 2, 1));
    assert!(!ThreadVersion::shows(&thread.versions, 2, 2));
    assert!(ThreadVersion::shows(&thread.versions, 2, 10));
}

/// Rewound again before the rewound version ran: it is replaced, not
/// branched from.
#[test]
fn a_rewind_of_a_version_still_waiting_replaces_it() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 1, &w.owner, "Draft the notes");
    sent.say(&notes, 4, &w.owner, "Shorter");
    w.ok(w.member(), Command::ThreadRewind(rewind(&notes, 4)));
    w.ok(w.member(), Command::ThreadRewind(rewind(&notes, 1)));
    let thread = row(&w, &notes);
    assert_eq!(thread.versions.iter().map(|v| v.n).collect::<Vec<_>>(), vec![1, 3]);
    let v3 = thread.versions.iter().find(|v| v.n == 3).unwrap();
    assert_eq!((v3.parent, v3.edited), (1, Some(1)));
}

/// What waited in the queue followed the conversation set aside: none of it
/// runs in the rewound version, and the rewind says how many went. A thread
/// holding its project's task tells Hive, as an edit does.
#[test]
fn a_rewind_drops_what_waited_in_the_queue_and_tells_hive() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The launch page");
    let page = w.thread(Some(&launch), "Build the page");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Build the page"));
    w.claim(&page, &item, HOUR).expect("the thread claims its task");
    sent.say(&page, 2, &w.owner, "Use the blue hero");
    w.hub(wants(&page)).unwrap();
    let turn = row(&w, &page).turn.expect("a turn");
    w.hub(started(&page, &turn, 1, None)).unwrap();
    let queue: Command = serde_json::from_value(serde_json::json!({ "name": "thread.send", "args": { "thread": page, "text": "And make it bigger" } })).unwrap();
    w.ok(w.member(), queue);
    assert_eq!(row(&w, &page).queued.len(), 1, "a message waits behind the running turn");

    let done = w.ok(w.member(), Command::ThreadRewind(rewind(&page, 2)));
    assert!(row(&w, &page).queued.is_empty(), "the member's follow-up is set aside with the version");
    assert!(matches!(done.output, Output::ThreadRewound { dropped_queued: 1, .. }), "{:?}", done.output);
    assert_eq!(events_of(&done.events, EventKind::ThreadRewound)[0].detail["dropped_queued"], 1);
    let cancelled = events_of(&done.events, EventKind::ThreadQueuedCancelled);
    assert_eq!(cancelled.len(), 1, "taken off as a cancel takes it");
    let told = events_of(&done.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "Hive is told once");
    assert!(told[0].detail["why"].as_str().unwrap().contains("rewound"), "{:?}", told[0].detail);
}

/// What was sent once the rewind began (after the hub held the thread) is
/// kept for the rewound version, never set aside with the old one.
#[test]
fn a_rewind_keeps_what_was_sent_once_it_began() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 2, &w.owner, "Draft the notes");
    let queue: Command = serde_json::from_value(serde_json::json!({ "name": "thread.send", "args": { "thread": notes, "text": "Sent while it was rewound" } })).unwrap();
    w.ok(w.member(), queue);
    let queued = row(&w, &notes).queued.clone();
    assert_eq!(queued.len(), 1, "{queued:?}");
    let began = queued[0].at.saturating_sub(1);
    let done = w.ok(w.member(), Command::ThreadRewind(ThreadRewind { held_at: Some(began), ..rewind(&notes, 2) }));
    assert!(matches!(done.output, Output::ThreadRewound { dropped_queued: 0, .. }), "{:?}", done.output);
    assert_eq!(row(&w, &notes).queued.len(), 1, "kept for the rewound version");
    assert!(events_of(&done.events, EventKind::ThreadQueuedCancelled).is_empty());
}

/// GA-P1-1: what the hub asks before it does anything of a rewind
/// (`SqliteStore::may_rewind`) is the record's own answer to who may: the
/// same thread let through, and the same refusal word for word, whoever
/// asks. A thread across a sealed wall and one that is not there read alike.
#[test]
fn who_may_rewind_is_told_ahead_as_the_record_answers_it() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let (open, kept) = (w.project("Open"), w.project("Client A"));
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "A".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: kept.clone(), compartment: Some(compartment) }));
    let notes = w.thread(Some(&open), "Release notes");
    let beside = w.thread(Some(&open), "Beside it");
    let hive = w.hive(&open);
    let audit = w.thread(Some(&kept), "Client A audit");
    let missing: ThreadId = "thr_01M9XHG3RHWWYJYD7ST07SN777".parse().unwrap();
    sent.say(&notes, 3, &w.owner, "Draft the notes for 4.2");

    let outside = Actor::Outside { name: "a script".into() };
    for (actor, thread) in [
        (World::agent(&beside), &notes),
        (World::agent(&beside), &audit),
        (World::agent(&beside), &missing),
        (World::agent(&hive), &audit),
        (World::agent(&audit), &notes),
        (World::agent(&missing), &notes),
        (outside, &notes),
        (w.member(), &missing),
    ] {
        let command = Command::ThreadRewind(rewind(thread, 3));
        let ahead = w.store.may_rewind(&actor, &command).unwrap_err();
        assert_eq!(ahead, w.refused(actor.clone(), command), "{actor:?} on {thread}");
    }
    let told = |w: &World, thread: &ThreadId| w.store.may_rewind(&World::agent(&beside), &Command::ThreadRewind(rewind(thread, 3))).unwrap_err().to_string().replace(thread.as_str(), "<thread>");
    assert_eq!(told(&w, &audit), told(&w, &missing), "across a wall reads as not there");
    assert!(matches!(w.store.may_rewind(&World::agent(&beside), &Command::ThreadRewind(rewind(&notes, 3))), Err(Rejected::NotAllowed { .. })));

    for actor in [w.member(), World::agent(&notes), World::agent(&hive)] {
        let row = w.store.may_rewind(&actor, &Command::ThreadRewind(rewind(&notes, 3))).unwrap_or_else(|refused| panic!("{actor:?}: {refused}"));
        assert_eq!(row.id, notes);
        w.ok(actor, Command::ThreadRewind(rewind(&notes, 3)));
    }
}
