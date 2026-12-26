//! A member edits a message he sent, and the thread runs again from it as a
//! new version: who may, what it stops, what it withdraws, and where each
//! version's pieces begin and end.
//!
//! Run with `cargo test -p pill-record --test deliverables edits::`.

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

    /// As [`Sent::say`], kept at `at`.
    fn say_at(&self, thread: &ThreadId, seq: u64, member: &MemberId, text: &str, at: Millis) {
        self.0.lock().unwrap().push((thread.clone(), seq, Said { member: member.clone(), text: text.into(), at: Some(at) }));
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

fn edit(thread: &ThreadId, message: u64, text: &str) -> Command {
    Command::ThreadEdit(ThreadEdit { thread: thread.clone(), message, text: text.into(), version: None })
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn started(thread: &ThreadId, turn: &TurnId, after: u64) -> Command {
    Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: Some(after), place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false })
}

fn question(title: &str) -> AskRaise {
    AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts: vec![serde_json::from_value(PartKind::Text.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

/// A thread may not edit the member's message, and a member edits only a
/// message he sent himself: a message another member sent is refused, and
/// nothing about the thread changes.
#[test]
fn only_the_member_who_sent_a_message_edits_it() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 3, &w.owner, "Draft the notes for 4.2");
    let someone_else = MemberId::parse("mem_01JD0000000000000000000009").unwrap();
    sent.say(&notes, 7, &someone_else, "Add the changelog too");
    let before = row(&w, &notes);

    let refused = w.refused(World::agent(&notes), edit(&notes, 3, "Draft the notes for 4.3"));
    assert!(matches!(refused, Rejected::MembersOnly { .. }), "{refused:?}");
    let refused = w.refused(w.member(), edit(&notes, 7, "Leave the changelog out"));
    assert!(refused.to_string().contains("only a message he sent"), "{refused}");
    // A piece no member sent is no message to edit.
    let refused = w.refused(w.member(), edit(&notes, 11, "Anything"));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");

    let after = row(&w, &notes);
    assert_eq!(after.versions, before.versions);
    assert_eq!(after.queued, before.queued);
}

/// Edited while a turn runs: the turn is asked to stop (its transcript stays
/// under the old version), the old version's open asks are withdrawn, and
/// Hive is told, since the thread holds a task of its project.
#[test]
fn an_edit_while_a_turn_runs_stops_it_withdraws_its_asks_and_tells_hive() {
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
    w.hub(started(&page, &turn, 0)).unwrap();
    assert_eq!(row(&w, &page).state, ThreadState::Running);
    let ask: AskId = match w.ok(World::agent(&page), Command::AskRaise(question("Which blue?"))).output {
        Output::Raised { ask } => ask.id,
        other => panic!("{other:?}"),
    };

    let edited = w.ok(w.member(), edit(&page, 2, "Use the green hero"));
    let stops = events_of(&edited.events, EventKind::ThreadInterruptAsked);
    assert_eq!(stops.len(), 1, "the running turn is asked to stop");
    assert_eq!(stops[0].detail["turn"], turn.to_string());
    let said = events_of(&edited.events, EventKind::ThreadEdited);
    assert_eq!(said[0].detail["version"], 2);
    assert_eq!(said[0].detail["parent"], 1);
    assert_eq!(said[0].detail["withdrawn"], 1);
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn);
    // Hive hears of it, in words: the thread by its title, no id.
    let told = events_of(&edited.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "Hive was told once");
    let why = told[0].detail["why"].as_str().unwrap();
    assert!(why.contains("Build the page") && why.contains("version 2"), "{why}");
    assert!(!why.contains(page.as_str()), "{why}");
    let hive: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
    assert!(row(&w, &hive).queued.iter().any(|m| m.text.contains("was edited")), "the Hive thread has the line waiting");

    let thread = row(&w, &page);
    assert_eq!(thread.versions.len(), 2);
    assert_eq!(thread.queued[0].text, "Use the green hero");
    let v2 = thread.versions.iter().find(|v| v.n == 2).unwrap();
    assert_eq!((v2.edited, v2.from, v2.until), (Some(2), None, None));
    // The item stays claimed: Hive keeps or closes it.
    assert!(w.item(&item).claim.as_ref().is_some_and(|c| c.thread == page));
}

/// Edited again before the version from the first edit ran: that version
/// is replaced, not branched from, and its queued message goes with it.
#[test]
fn an_edit_of_a_version_still_waiting_replaces_it() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 1, &w.owner, "Draft the notes");
    w.ok(w.member(), edit(&notes, 1, "Draft the notes for 4.2"));
    let waiting = row(&w, &notes);
    assert_eq!(waiting.versions.iter().map(|v| v.n).collect::<Vec<_>>(), vec![1, 2]);
    let first = waiting.versions[1].message.clone().unwrap();

    w.ok(w.member(), edit(&notes, 1, "Draft the notes for 4.3"));
    let thread = row(&w, &notes);
    let ns: Vec<u32> = thread.versions.iter().map(|v| v.n).collect();
    assert_eq!(ns, vec![1, 3], "the waiting version is gone, the new one is next");
    let v3 = thread.versions.iter().find(|v| v.n == 3).unwrap();
    assert_eq!(v3.parent, 1);
    assert_eq!(v3.text, "Draft the notes for 4.3");
    assert!(thread.queued.iter().all(|m| m.id != first), "the replaced version's message still waits");
    assert_eq!(thread.queued.iter().filter(|m| m.text.starts_with("Draft the notes for")).count(), 1);
}

/// The turn that starts a version sets where its pieces begin, and ends the
/// version that ran until then there; each version shows its own pieces and
/// its parent's up to the edited message.
#[test]
fn the_first_turn_of_a_version_sets_where_each_version_begins_and_ends() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 4, &w.owner, "Draft the notes");
    w.ok(w.member(), edit(&notes, 4, "Draft the notes for 4.2"));
    w.hub(wants(&notes)).unwrap();
    let turn = row(&w, &notes).turn.expect("a turn");
    // Ten pieces were stored before the new version's first turn.
    w.hub(started(&notes, &turn, 10)).unwrap();
    let thread = row(&w, &notes);
    let v1 = thread.versions.iter().find(|v| v.n == 1).unwrap();
    let v2 = thread.versions.iter().find(|v| v.n == 2).unwrap();
    assert_eq!((v1.from, v1.until), (Some(0), Some(10)));
    assert_eq!((v2.from, v2.until), (Some(11), None));
    assert!(ThreadVersion::shows(&thread.versions, 2, 3), "the pieces before the edited message");
    assert!(!ThreadVersion::shows(&thread.versions, 2, 4), "the edited message is the old version's");
    assert!(!ThreadVersion::shows(&thread.versions, 2, 7), "the old version's reply");
    assert!(ThreadVersion::shows(&thread.versions, 2, 12));
    assert!(ThreadVersion::shows(&thread.versions, 1, 7));
    assert!(!ThreadVersion::shows(&thread.versions, 1, 12));

    // A later turn of the same version moves nothing.
    w.hub(Command::HubTurnEnd(TurnEnd { thread: notes.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
    w.hub(wants(&notes)).unwrap();
    let next = row(&w, &notes).turn.expect("a turn");
    w.hub(started(&notes, &next, 20)).unwrap();
    let again = row(&w, &notes);
    assert_eq!(again.versions, thread.versions);
}

/// A member's turn cut short while it waited for a resource was kept as his
/// for the turn that carries it on; he edits the message it answered, and
/// the old version's cut turn is no longer carried on as his.
#[test]
fn an_edit_drops_what_a_cut_turn_of_the_old_version_kept() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let printer = w.resource("The printer", 1);
    let errands = w.thread(None, "Errands");
    w.ok(World::agent(&errands), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let notes = w.thread(None, "Release notes");
    sent.say(&notes, 2, &w.owner, "Draft the notes for 4.2");
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: notes.clone(), text: "Draft the notes for 4.2".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    assert_eq!(w.hub(wants(&notes)).unwrap().output, Output::Started);
    w.ok(World::agent(&notes), Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None }));
    let turn = row(&w, &notes).turn.expect("a turn");
    w.hub(Command::HubTurnCut(TurnCut { thread: notes.clone(), turn, reason: "its node went down".into() })).unwrap();
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, ..SteerFolded::plain(notes.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None) })).unwrap();
    assert!(row(&w, &notes).cut_for.is_some_and(|cut| cut.message.is_some()));

    w.ok(w.member(), edit(&notes, 2, "Draft the notes for 4.3"));
    assert!(row(&w, &notes).cut_for.is_none());
}

/// A decision the hub captured from the message at transcript piece
/// `source_seq` of `thread`.
fn captured(w: &mut World, project: &ProjectId, thread: &ThreadId, statement: &str, source_seq: Option<u64>) -> DecisionId {
    let mut args = serde_json::json!({ "project": project, "title": "Storage", "statement": statement, "thread": thread, "decided_by": "owner" });
    // `source_seq` is the hub's, never in a tool's schema: sent as the hub
    // sends it.
    let mut record: DecisionRecord = serde_json::from_value(args.take()).unwrap();
    record.source_seq = source_seq;
    match w.hub(Command::DecisionRecord(record)).unwrap().output {
        Output::Decision { id, .. } => id,
        other => panic!("{other:?}"),
    }
}

fn status(w: &World, id: &DecisionId) -> DecisionStatus {
    w.store.find::<DecisionRow>(id.as_str()).unwrap().unwrap().status
}

/// Wave HM-5 (P2-2): a decision captured from the edited message, or from a
/// later turn of the history the edit leaves, is retracted with the edit,
/// its curated document with it; one settled before that message stays.
#[test]
fn an_edit_retracts_the_decisions_its_old_message_settled() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let plan = w.discussion(&launch, "Storage");
    sent.say_at(&plan, 1, &w.owner, "Keep the files on disk for now.", w.now);
    let earlier = captured(&mut w, &launch, &plan, "Keep the files on disk", Some(1));
    w.pass(MINUTE);
    sent.say_at(&plan, 3, &w.owner, "From now on, use Postgres for storage.", w.now);
    w.pass(1_000);
    let postgres = captured(&mut w, &launch, &plan, "From now on, use Postgres for storage", Some(3));

    let edited = w.ok(w.member(), edit(&plan, 3, "Let's compare options first."));
    assert_eq!(status(&w, &postgres), DecisionStatus::Retracted, "settled by the edited message");
    assert_eq!(status(&w, &earlier), DecisionStatus::Active, "settled before it");
    let told = events_of(&edited.events, EventKind::DecisionRetracted);
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].detail["decision"], postgres.as_str());
    assert_eq!(events_of(&edited.events, EventKind::ThreadEdited)[0].detail["retracted"], 1);
    let hits = w.store.curated_search(&pill_record::CuratedReach { projects: vec![(launch.clone(), 0)], ..Default::default() }, "postgres storage", &["decision"], None, None, 10).unwrap();
    assert!(hits.iter().all(|hit| hit.row_id != postgres.as_str()), "out of the curated tier: {hits:?}");
}

/// Review 2's P1-1: a decision captured at a turn's end from its opening
/// message (piece 1) survives an edit of a message steered into that turn
/// (piece 2), though it was written after the steered one was sent.
#[test]
fn a_decision_from_a_turns_opening_survives_an_edit_of_a_message_steered_into_it() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let plan = w.discussion(&launch, "Storage");
    sent.say_at(&plan, 1, &w.owner, "From now on, use Postgres for storage.", w.now);
    w.pass(1_000);
    sent.say_at(&plan, 2, &w.owner, "Also add an index on user_id.", w.now);
    w.pass(5_000);
    // Captured at the turn's end, from the opening message.
    let postgres = captured(&mut w, &launch, &plan, "From now on, use Postgres for storage", Some(1));
    let edited = w.ok(w.member(), edit(&plan, 2, "Also add an index on email."));
    assert_eq!(status(&w, &postgres), DecisionStatus::Active, "its message is still in the new version");
    assert!(events_of(&edited.events, EventKind::DecisionRetracted).is_empty());
    assert_eq!(events_of(&edited.events, EventKind::ThreadEdited)[0].detail["retracted"], 0);
}

/// Review 2's P1-1: where in the transcript a decision was settled decides,
/// never the node's clock against the hub's. With the node's clock far
/// ahead, a decision from the edited message is retracted all the same;
/// with it far behind, one from an earlier message survives.
#[test]
fn an_edit_retracts_by_transcript_place_whatever_the_nodes_clock_says() {
    let sent = Sent::default();
    let mut w = world(&sent);
    let launch = w.project("Spring launch");
    let ahead = w.discussion(&launch, "Ahead");
    sent.say_at(&ahead, 1, &w.owner, "From now on, use Postgres for storage.", w.now + 3_600_000);
    let from_it = captured(&mut w, &launch, &ahead, "From now on, use Postgres for storage", Some(1));
    w.ok(w.member(), edit(&ahead, 1, "Let's compare options first."));
    assert_eq!(status(&w, &from_it), DecisionStatus::Retracted, "the node's clock ahead of the hub's");

    let behind = w.discussion(&launch, "Behind");
    sent.say_at(&behind, 1, &w.owner, "Decision: keep the files on disk.", w.now);
    let before = captured(&mut w, &launch, &behind, "Decision: keep the files on disk", Some(1));
    w.pass(MINUTE);
    sent.say_at(&behind, 3, &w.owner, "Also add an index on user_id.", w.now - 3_600_000);
    w.ok(w.member(), edit(&behind, 3, "Also add an index on email."));
    assert_eq!(status(&w, &before), DecisionStatus::Active, "the node's clock behind the hub's");

    // A decision with no place recorded falls back to when it was written.
    let legacy = w.discussion(&launch, "Legacy");
    sent.say_at(&legacy, 1, &w.owner, "From now on, use Postgres for storage.", w.now);
    w.pass(1_000);
    let unplaced = captured(&mut w, &launch, &legacy, "From now on, use Postgres for storage", None);
    w.ok(w.member(), edit(&legacy, 1, "Let's compare options first."));
    assert_eq!(status(&w, &unplaced), DecisionStatus::Retracted);
}
