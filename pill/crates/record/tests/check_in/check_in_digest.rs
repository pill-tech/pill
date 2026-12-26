//! Hive Check-In v2, Slice 2: what a project's periodic check-in opens
//! with (the hub-counted digest, bounded and in priority order), the
//! ledger Hive carries between check-ins (holds that expire unless renewed
//! with new words, commitments, asks waited on), and the scorecard the hub
//! keeps of each check-in turn.
//!
//! Run with `cargo nextest run -p pill-record --test check_in check_in_digest::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, ASKS_TO_REFRESH_LABEL, ASK_REFRESH_AGE_MS, CHECK_IN, CHECK_IN_LINE, DIGEST_HEAD, DIGEST_MOST_BYTES, EVENT_COALESCE_MS, TOLD, UNASKED_ON_MEMBER_LABEL};

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

/// The newest check-in of a project that is not archived.
fn check_in_thread(w: &World, project: &ProjectId) -> Thread {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN) && t.state != ThreadState::Archived)
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all.pop().expect("a check-in is opened")
}

/// The schedule's next check-in comes due (what waits in the project
/// taken first, so none is under way): its thread and the digest it is
/// told, before its standing line.
fn scheduled(w: &mut World, project: &ProjectId) -> (ThreadId, String) {
    drain(w, project);
    w.pass(10 * MINUTE);
    w.tick();
    let thread = check_in_thread(w, project);
    let message = thread.queued.iter().find(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).expect("the check-in is told");
    let text = message.text.strip_prefix("What happened:\n- ").expect("a told message");
    let (digest, standing) = text.rsplit_once("\n- ").expect("the digest, then the standing line");
    assert_eq!(standing, CHECK_IN_LINE, "{text}");
    assert!(digest.starts_with(DIGEST_HEAD), "{digest}");
    // Every line of it after the first is indented: never a told line of
    // its own, so nothing reacts to it or tells it on.
    assert!(digest.lines().skip(1).all(|l| l.starts_with("  ") && !l.starts_with("- ")), "{digest}");
    assert!(digest.len() <= DIGEST_MOST_BYTES, "{} bytes", digest.len());
    (thread.id, digest.to_owned())
}

/// The digest's line of one section, its label taken off.
fn section<'a>(digest: &'a str, label: &str) -> &'a str {
    digest
        .lines()
        .find_map(|l| l.strip_prefix(&format!("  {label}: ")))
        .unwrap_or_else(|| panic!("no `{label}` in {digest}"))
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file
}

fn ledger(project: Option<&ProjectId>) -> ProjectSetCheckInLedger {
    ProjectSetCheckInLedger { project: project.cloned(), ..Default::default() }
}

fn hold(item: &ItemId, reason: &str, recheck: &str) -> ProjectSetCheckInLedger {
    ProjectSetCheckInLedger {
        upsert_holds: Some(vec![CheckInHoldInput { item: item.clone(), reason: reason.into(), recheck_condition: recheck.into(), release_item: None, remaining_check_ins: (), updated_at: () }]),
        ..Default::default()
    }
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

fn raise(w: &mut World, by: &ThreadId, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    made(&w.ok(
        World::agent(by),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(by.clone()),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

fn yes(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

/// A launch project with an unlimited workhorse, its Hive and an outcome.
fn launch(w: &mut World) -> (ProjectId, ThreadId, OutcomeId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, hive, outcome, workhorse)
}

/// Ready items are named by their outcome's rank first: a higher outcome's
/// item comes before a lower one's, even when the lower one's own rank is
/// first. The same record gives the same digest.
#[test]
fn ready_items_go_by_outcome_rank_then_rank_and_the_digest_is_deterministic() {
    let mut w = World::new();
    let (project, hive, first, workhorse) = launch(&mut w);
    let second = w.outcome(&project, "The venue");
    let mut low = held_for(&second, "Book the venue", &workhorse);
    low.rank = Some(Rank::before(&Rank::first()));
    let (low, _) = w.file(World::agent(&hive), low);
    let (high, _) = w.file(World::agent(&hive), held_for(&first, "Write the release", &workhorse));
    assert!(w.item(&low).rank < w.item(&high).rank, "the lower outcome's item ranks first by itself");

    let (_, digest) = scheduled(&mut w, &project);
    let ready = section(&digest, "Ready, unclaimed, placeable first, roles with room in turn");
    let (at_high, at_low) = (ready.find(high.as_str()).unwrap(), ready.find(low.as_str()).unwrap());
    assert!(at_high < at_low, "the first outcome's item first: {ready}");
    assert!(ready.contains(&format!("Write the release `{high}` (outcome #1; workhorse; held_for_hive)")), "{ready}");
    assert!(ready.contains(&format!("Book the venue `{low}` (outcome #2; workhorse; held_for_hive)")), "{ready}");
    let roles = section(&digest, "Roles");
    assert!(roles.starts_with("workhorse 0/unlimited, 2 ready"), "{roles}");
    assert_eq!(section(&digest, "Since the last check-in"), "first digest: no delta");

    // Read again, unchanged: the same words.
    let (a, _) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let (b, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(a, b);
    assert_eq!(render_ready(&text), render_ready(&digest));
}

fn render_ready(digest: &str) -> String {
    section(digest, "Ready, unclaimed, placeable first, roles with room in turn").to_owned()
}

/// A large project's digest stays within its bytes: every list is cut
/// with `+N more`, never past the ceiling.
#[test]
fn a_large_project_digest_stays_within_its_bytes() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let long = "a very long title that goes on and on about the press kit and its many parts ".repeat(2);
    for i in 0..200 {
        w.file(World::agent(&hive), held_for(&outcome, &format!("{long} {i:03}"), &workhorse));
    }
    // Thirty claims whose threads run nothing: stalled.
    for i in 0..30 {
        let (item, _) = w.file(World::agent(&hive), held_for(&outcome, &format!("Claimed {i:02}"), &workhorse));
        let worker = w.thread_in(&project, &workhorse, &format!("Worker {i:02}"));
        w.claim(&worker, &item, 10 * HOUR).unwrap();
    }
    for i in 0..50 {
        let task = BoardTaskCreate { id: None, project: Some(project.clone()), channel: format!("queue/{}", i % 5), task: BoardTaskSpec { text: format!("Task {i}"), ..BoardTaskSpec::default() }, retention_sources: Vec::new() };
        w.ok(w.member(), Command::BoardTaskCreate(task));
    }
    let (_, digest) = scheduled(&mut w, &project);
    assert!(digest.len() <= DIGEST_MOST_BYTES, "{} bytes", digest.len());
    assert!(section(&digest, "Ready, unclaimed, placeable first, roles with room in turn").contains("more"), "{digest}");
    // Ten named at most, the rest counted: never fewer than twenty more.
    let stalled = section(&digest, "Stalled or warm claims, oldest idle first");
    let more: usize = stalled.rsplit_once("; +").and_then(|(_, n)| n.strip_suffix(" more")).and_then(|n| n.parse().ok()).unwrap_or_else(|| panic!("no `+N more`: {stalled}"));
    assert!(more >= 20 && stalled.matches("Claimed ").count() + more == 30, "{stalled}");
    assert!(section(&digest, "Board").starts_with("tasks 50 open, 0 claimed, 0 blocked"), "{digest}");
}

/// What changed since the last periodic check-in: closed items and asks
/// raised and answered are counted and named; a check-in after nothing
/// changed says none.
#[test]
fn the_delta_names_what_changed_since_the_last_check_in() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (done, _) = w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    w.file(World::agent(&hive), held_for(&outcome, "Lay out the pages", &workhorse));
    let (_, first) = scheduled(&mut w, &project);
    assert_eq!(section(&first, "Since the last check-in"), "first digest: no delta");

    w.close(&done, "written");
    let ask = raise(&mut w, &hive, "May we print?");
    let (_, second) = scheduled(&mut w, &project);
    let delta = section(&second, "Since the last check-in");
    assert!(delta.contains(&format!("1 closed or dropped (Write the copy `{done}`)")), "{delta}");
    assert!(delta.contains(&format!("1 asks raised (May we print? `{ask}`)")), "{delta}");
    assert!(delta.contains("0 asks answered"), "{delta}");
    assert!(section(&second, "Asks for the owner").contains(ask.as_str()), "{second}");

    w.ok(w.member(), yes(&ask));
    let (_, third) = scheduled(&mut w, &project);
    let delta = section(&third, "Since the last check-in");
    assert!(delta.starts_with("0 closed or dropped; 0 asks raised; 1 asks answered"), "{delta}");

    let (_, fourth) = scheduled(&mut w, &project);
    let delta = section(&fourth, "Since the last check-in");
    assert!(delta.starts_with("0 closed or dropped; 0 asks raised; 0 asks answered; 0 unblocked"), "{delta}");
}

/// A hold needs a reason and a recheck condition; it lasts two periodic
/// check-ins (2, 1, then expired), is never renewed in the same words, is
/// renewed for two more with new ones, and goes once its item is claimed.
/// Only the member or the project's own Hive keeps the ledger.
#[test]
fn a_hold_lives_two_check_ins_unless_renewed_with_new_words() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the kit", &workhorse));
    let hive_says = |cmd: ProjectSetCheckInLedger| Command::ProjectSetCheckInLedger(cmd);

    for (reason, recheck) in [("", "the proofs are back"), ("waiting on proofs", "   ")] {
        let refused = w.refused(World::agent(&hive), hive_says(hold(&item, reason, recheck)));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    }
    // A worker, or another project's Hive, keeps none of it.
    let worker = w.thread_in(&project, &workhorse, "A worker");
    assert!(matches!(w.refused(World::agent(&worker), hive_says(hold(&item, "proofs", "back"))), Rejected::NotAllowed { .. }));
    let other = w.project("Autumn launch");
    let other_hive = w.hive(&other);
    let mut theirs = hold(&item, "proofs", "back");
    theirs.project = Some(project.clone());
    let refused = w.refused(World::agent(&other_hive), hive_says(theirs));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "another project's Hive: {refused:?}");

    w.ok(World::agent(&hive), hive_says(hold(&item, "waiting on proofs", "the proofs are back")));
    assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, 2);
    // The same words again renew nothing, and refuse nothing either: the
    // hold is skipped, said so (Wave 5C).
    let same = w.ok(World::agent(&hive), hive_says(hold(&item, "waiting on proofs", "the proofs are back")));
    assert_eq!(same.output, Output::LedgerSet { adjusted: vec![], skipped: vec![LedgerSkipped { item: item.clone(), why: "same_words".into() }] });

    let (_, digest) = scheduled(&mut w, &project);
    assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, 1);
    assert!(section(&digest, "Ready, unclaimed, placeable first, roles with room in turn").contains("[HELD]"), "{digest}");
    assert!(section(&digest, "Held").contains("waiting on proofs") && section(&digest, "Held").contains("1 check-in left"), "{digest}");

    let (_, digest) = scheduled(&mut w, &project);
    assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, 0);
    assert!(section(&digest, "Held").contains("EXPIRED"), "{digest}");
    // Expired, the same words are skipped and renew nothing; new ones hold
    // it two more.
    let same = w.ok(World::agent(&hive), hive_says(hold(&item, "waiting on proofs", "the proofs are back")));
    assert!(matches!(&same.output, Output::LedgerSet { skipped, .. } if skipped[0].why == "same_words"), "{:?}", same.output);
    assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, 0);
    w.ok(World::agent(&hive), hive_says(hold(&item, "the printer is closed", "the printer opens on Monday")));
    assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, 2);

    // Claimed, the hold goes as the next check-in opens.
    w.claim(&worker, &item, HOUR).unwrap();
    scheduled(&mut w, &project);
    assert!(project_row(&w, &project).check_in_ledger.holds.is_empty());

    // An expired hold nobody renews is shown once, then gone.
    let (other_item, _) = w.file(World::agent(&hive), held_for(&outcome, "Ship the kit", &workhorse));
    w.ok(w.member(), hive_says(ProjectSetCheckInLedger { project: Some(project.clone()), ..hold(&other_item, "courier", "booked") }));
    for left in [1, 0] {
        scheduled(&mut w, &project);
        assert_eq!(project_row(&w, &project).check_in_ledger.holds[0].remaining_check_ins, left);
    }
    scheduled(&mut w, &project);
    assert!(project_row(&w, &project).check_in_ledger.holds.is_empty());
}

/// Hill-Climb Wave 5C: text past its bound is cut at a word and said in
/// `adjusted`, never refused; a hold on an item claimed or no longer open
/// is skipped and the rest of the call applied; holds let go of make room
/// before the 32-hold bound, and one past it is skipped, not the call.
#[test]
fn long_words_are_cut_and_holds_that_cannot_be_are_skipped() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (open, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the kit", &workhorse));
    let (claimed, _) = w.file(World::agent(&hive), held_for(&outcome, "Ship the kit", &workhorse));
    let worker = w.thread_in(&project, &workhorse, "A worker");
    w.claim(&worker, &claimed, HOUR).unwrap();
    let ask = raise(&mut w, &hive, "May we print?");

    let long = "the printer said it would call back once the proofs are checked ".repeat(5);
    let mut set = hold(&open, &long, "the proofs are back");
    set.upsert_holds.as_mut().unwrap().push(CheckInHoldInput { item: claimed.clone(), reason: "waiting".into(), recheck_condition: "later".into(), release_item: None, remaining_check_ins: (), updated_at: () });
    set.commitments = Some(vec!["Ship the kit by Friday".into(), long.clone()]);
    set.pending_asks = Some(vec![CheckInPendingAskInput { ask: ask.clone(), note: long.clone(), recorded_at: () }]);
    let done = w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(set));
    let Output::LedgerSet { adjusted, skipped } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(skipped, &[LedgerSkipped { item: claimed.clone(), why: "claimed".into() }]);
    let was = long.trim().chars().count();
    let paths: Vec<(&str, usize, usize)> = adjusted.iter().map(|a| (a.path.as_str(), a.was, a.now)).collect();
    assert_eq!(paths.iter().map(|(path, ..)| *path).collect::<Vec<_>>(), ["upsert_holds[0].reason", "commitments[1]", "pending_asks[0].note"], "{adjusted:?}");
    assert!(paths.iter().all(|(_, from, _)| *from == was), "{adjusted:?}");
    let kept = project_row(&w, &project).check_in_ledger;
    assert_eq!(kept.holds.len(), 1, "the claimed item is not held");
    let reason = &kept.holds[0].reason;
    assert!(reason.chars().count() <= CHECK_IN_HOLD_WORDS_MOST && reason.ends_with('…') && reason.starts_with("the printer said"), "{reason}");
    assert!(!reason.trim_end_matches('…').ends_with(' '), "cut at a word: {reason}");
    assert_eq!(adjusted[0].now, reason.chars().count());
    assert_eq!(kept.commitments[0], "Ship the kit by Friday");
    assert!(kept.commitments[1].chars().count() <= CHECK_IN_COMMITMENT_MOST && kept.commitments[1].ends_with('…'));
    assert!(kept.pending_asks[0].note.chars().count() <= CHECK_IN_ASK_NOTE_MOST && kept.pending_asks[0].note.ends_with('…'));

    // Closed, it is skipped too; nothing else in the call is lost.
    w.close(&open, "printed");
    let mut again = hold(&open, "the printer is closed", "it opens");
    again.commitments = Some(vec!["Ship on Monday".into()]);
    let done = w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(again));
    assert!(matches!(&done.output, Output::LedgerSet { skipped, adjusted } if adjusted.is_empty() && skipped[0].why == "not_open"), "{:?}", done.output);
    assert_eq!(project_row(&w, &project).check_in_ledger.commitments, ["Ship on Monday"]);

    // At the bound: holds let go of first make room; one past it is
    // skipped, the rest kept.
    let items: Vec<ItemId> = (0..=CHECK_IN_HOLDS_MOST).map(|n| w.file(World::agent(&hive), held_for(&outcome, &format!("Kit {n}"), &workhorse)).0).collect();
    let full = |items: &[ItemId]| ProjectSetCheckInLedger {
        upsert_holds: Some(items.iter().map(|item| CheckInHoldInput { item: item.clone(), reason: "the courier".into(), recheck_condition: "booked".into(), release_item: None, remaining_check_ins: (), updated_at: () }).collect()),
        ..ledger(None)
    };
    assert_eq!(items.iter().collect::<std::collections::HashSet<_>>().len(), items.len(), "each filed anew");
    // The closed item's hold, still in the ledger until a check-in opens,
    // is let go of first: it takes no room.
    let mut first = full(&items);
    first.remove_holds = Some(vec![open.clone()]);
    let done = w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(first));
    let Output::LedgerSet { skipped, .. } = &done.output else { panic!("{:?}", done.output) };
    assert_eq!(skipped, &[LedgerSkipped { item: items[CHECK_IN_HOLDS_MOST].clone(), why: format!("at_most_{CHECK_IN_HOLDS_MOST}_holds") }]);
    assert_eq!(project_row(&w, &project).check_in_ledger.holds.len(), CHECK_IN_HOLDS_MOST);
    let mut swap = full(&items[CHECK_IN_HOLDS_MOST..]);
    swap.remove_holds = Some(vec![items[0].clone()]);
    let done = w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(swap));
    assert_eq!(done.output, Output::Done);
    let holds = project_row(&w, &project).check_in_ledger.holds;
    assert_eq!(holds.len(), CHECK_IN_HOLDS_MOST);
    assert!(holds.iter().any(|h| h.item == items[CHECK_IN_HOLDS_MOST]) && !holds.iter().any(|h| h.item == items[0]));
}

/// Commitments and asks waited on are kept whole as given; an ask answered
/// is let go as the next check-in opens; bounds are held.
#[test]
fn commitments_and_tracked_asks_are_kept_and_pruned() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    let ask = raise(&mut w, &hive, "May we print?");
    let mut set = ledger(None);
    set.commitments = Some(vec!["Ship the kit by Friday".into()]);
    set.pending_asks = Some(vec![CheckInPendingAskInput { ask: ask.clone(), note: "the printer waits on it".into(), recorded_at: () }]);
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(set));
    let (_, digest) = scheduled(&mut w, &project);
    assert_eq!(section(&digest, "Commitments"), "Ship the kit by Friday");
    assert_eq!(section(&digest, "Waiting on asks"), format!("`{ask}` the printer waits on it"));

    w.ok(w.member(), yes(&ask));
    scheduled(&mut w, &project);
    let row = project_row(&w, &project);
    assert!(row.check_in_ledger.pending_asks.is_empty());
    assert_eq!(row.check_in_ledger.commitments, ["Ship the kit by Friday"]);

    let mut over = ledger(None);
    over.commitments = Some((0..=CHECK_IN_COMMITMENTS_MOST).map(|i| format!("c{i}")).collect());
    assert!(matches!(w.refused(World::agent(&hive), Command::ProjectSetCheckInLedger(over)), Rejected::Invalid { .. }));
    let mut cleared = ledger(None);
    cleared.commitments = Some(Vec::new());
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(cleared));
    assert!(project_row(&w, &project).check_in_ledger.commitments.is_empty());
}

/// A check-in turn's scorecard: what its thread placed, released, closed
/// and asked after it began is counted from the record; ten are kept, the
/// last three are told the next check-in; only the hub records one.
#[test]
fn a_check_in_turn_is_scored_and_the_last_ones_are_told() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), set_at_once(&workhorse, 3));
    let (place, _) = w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    let (close, _) = w.file(World::agent(&hive), held_for(&outcome, "Old item", &workhorse));
    let (check_in, _) = scheduled(&mut w, &project);
    let start_rev = w.store.revision().0;
    let started_at = w.now;

    // As the check-in: one placed (a worker started on it), one closed,
    // one ask raised.
    let mut worker = new_thread(Some(&project), "A worker");
    worker.role = Some(workhorse.clone());
    worker.claim_item = Some(place.clone());
    w.ok(World::agent(&check_in), Command::ThreadCreate(worker));
    assert!(w.item(&place).claim.is_some(), "placed");
    w.ok(World::agent(&check_in), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: close.clone(), proof: ProofOf::Manual { note: "done long ago".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
    raise(&mut w, &check_in, "May we print?");
    w.pass(3 * MINUTE);

    let scored = |thread: &ThreadId, outcome: &str| {
        Command::HubCheckInScored(CheckInScored {
            project: project.clone(),
            thread: thread.clone(),
            started_at,
            start_rev,
            tool_calls: 12,
            read_calls: 5,
            free_slots_before: 3,
            outcome: outcome.into(),
        })
    };
    // Never a member's or a thread's to record.
    w.refused(w.member(), scored(&check_in, "completed"));
    w.refused(World::agent(&hive), scored(&check_in, "completed"));
    // A thread that is not the project's check-in scores nothing.
    assert!(matches!(w.hub(scored(&hive, "completed")).unwrap().output, Output::Skipped { .. }));

    w.hub(scored(&check_in, "completed")).unwrap();
    let card = project_row(&w, &project).check_in_scorecards.pop().expect("scored");
    assert_eq!((card.tool_calls, card.read_calls, card.duration_ms), (12, 5, (3 * MINUTE) as u64));
    assert_eq!((card.dispatches, card.reclaims, card.closes, card.asks_raised), (1, 0, 1, 1));
    assert_eq!((card.free_slots_before, card.outcome.as_str()), (3, "completed"));
    assert!(w.hub(scored(&check_in, "sideways")).is_err());

    for _ in 0..11 {
        w.hub(scored(&check_in, "failed")).unwrap();
    }
    assert_eq!(project_row(&w, &project).check_in_scorecards.len(), CHECK_IN_SCORECARDS_KEPT);
    let (_, digest) = scheduled(&mut w, &project);
    let cards = section(&digest, "Last check-ins, newest first");
    assert_eq!(cards.matches(" calls (").count(), 3, "{cards}");
    assert!(cards.contains("12 calls (5 reads)"), "{cards}");
}

fn set_at_once(role: &RoleId, at_once: u32) -> Command {
    Command::RoleUpdate(RoleUpdate {
        role: role.clone(),
        name: None,
        model: None,
        harness: None,
        effort: None,
        fallbacks: None,
        picks_up: None,
        may_decide: None,
        may_use: None,
        drafts_outward: None,
        asks_first: None,
        at_once: Some(at_once),
        compact: None,
        text: None,
        stuck_if_silent: None,
        clear: Vec::new(),
        auto_dispatch: None,
        reads_only: None,
        target: None,
        context_window: None,
        auto_compact_cold_over: None,
        auto_rotate_over: None,
        prompt_cache_ttl: None,
        speed: None,
        source: None,
    })
}

/// The digest's sections name the project's own roles and channels and
/// nothing else: the board's `status=ready` threads by their channel, the
/// role room by each role's name, free slots summed over bounded roles.
#[test]
fn board_queues_and_role_room_are_the_projects_own() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), set_at_once(&workhorse, 4));
    w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    for (channel, n) in [("reviews/ready", 3), ("ship/queue", 1)] {
        for i in 0..n {
            let mut labels = std::collections::BTreeMap::new();
            labels.insert("status".to_owned(), "ready".to_owned());
            let post = BoardPostArgs { channel: Some(channel.into()), body: format!("PR {i}"), labels, ..BoardPostArgs::default() };
            w.ok(World::agent(&hive), Command::BoardPost(post));
        }
    }
    let (_, digest) = scheduled(&mut w, &project);
    let board = section(&digest, "Board");
    assert!(board.contains("`reviews/ready` 3 status=ready; `ship/queue` 1 status=ready"), "{board}");
    let roles = section(&digest, "Roles");
    assert!(roles.starts_with("workhorse 0/4 (4 free), 1 ready"), "{roles}");
    assert!(roles.ends_with(". Free slots: 4"), "{roles}");
    assert_eq!(w.store.check_in_free_slots(&project, w.now).unwrap(), 4);
}

// ------------------------------------------------------- Step 4 fix round

fn hold_to(item: &ItemId, holder: Holder, auto_dispatch: Option<bool>) -> Command {
    Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder, note: None, epoch: None, auto_dispatch, handoff: None, handoff_post: None })
}

fn scored_since(project: &ProjectId, thread: &ThreadId, start_rev: u64, started_at: Millis) -> Command {
    Command::HubCheckInScored(CheckInScored {
        project: project.clone(),
        thread: thread.clone(),
        started_at,
        start_rev,
        tool_calls: 0,
        read_calls: 0,
        free_slots_before: 0,
        outcome: "completed".into(),
    })
}

/// What a check-in placed is what it handed to a worker role the hub may
/// start (held or filed with `auto_dispatch` not false, or claimed for a
/// worker it started); a hold back to Hive, the member, a time or nobody,
/// or one with `auto_dispatch: false`, places nothing. A hold that took a
/// claim from another thread is a release, as letting go of one is.
#[test]
fn a_scorecard_counts_only_what_was_placed_with_a_worker_role_and_claims_taken_back() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let Actor::Member { member } = w.member() else { unreachable!("the member") };
    let ids: Vec<ItemId> = (0..7).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Item {i}"), &workhorse)).0).collect();
    // One a worker holds, for the check-in to take back.
    let worker = w.thread_in(&project, &workhorse, "A worker");
    w.claim(&worker, &ids[6], 10 * HOUR).unwrap();
    let (check_in, _) = scheduled(&mut w, &project);
    let (start_rev, started_at) = (w.store.revision().0, w.now);
    let by = World::agent(&check_in);

    // Placed: held for the worker role, `auto_dispatch` left as it was.
    w.ok(by.clone(), hold_to(&ids[0], Holder::Agent { role: Some(workhorse.clone()) }, None));
    // Not placed: held back from the hub, or to Hive, the member, a time
    // or nobody.
    w.ok(by.clone(), hold_to(&ids[1], Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    w.ok(by.clone(), hold_to(&ids[2], Holder::Agent { role: Some(hive_role.clone()) }, None));
    w.ok(by.clone(), hold_to(&ids[3], Holder::Member { member }, None));
    w.ok(by.clone(), hold_to(&ids[4], Holder::Time { until: w.now + DAY }, None));
    w.ok(by.clone(), hold_to(&ids[5], Holder::None, None));
    // Taken back from the worker that held it: released, placed nowhere.
    let taken = w.ok(by.clone(), hold_to(&ids[6], Holder::None, None));
    let held = events_of(&taken.events, EventKind::ItemHeld);
    assert_eq!(held[0].detail["cleared"]["thread"], worker.as_str(), "the hold says the claim it cleared");
    // Filed for the worker role: placed when the hub may start it.
    let mut placed = item_under(&outcome, "Filed for the role");
    placed.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    placed.auto_dispatch = Some(true);
    w.file(by.clone(), placed);
    w.file(by.clone(), held_for(&outcome, "Filed and held back", &workhorse));

    w.hub(scored_since(&project, &check_in, start_rev, started_at)).unwrap();
    let card = project_row(&w, &project).check_in_scorecards.pop().expect("scored");
    assert_eq!((card.dispatches, card.reclaims, card.closes, card.asks_raised), (2, 1, 0, 0), "{card:?}");
}

/// Unblocked is counted once, as the item's last wait is resolved: the
/// item written again later (another item filed behind it, reserved or
/// held back) is never unblocked again. Free slots say what they were as
/// the last check-in ended.
#[test]
fn the_delta_counts_unblocked_once_and_free_slots_against_the_last_check_in() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), set_at_once(&workhorse, 3));
    let (first, _) = w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    let mut then = held_for(&outcome, "Print the copy", &workhorse);
    then.waits_on = vec![waits_on_item(&first)];
    let (then, _) = w.file(World::agent(&hive), then);
    let (check_in, _) = scheduled(&mut w, &project);
    w.hub(scored_since(&project, &check_in, w.store.revision().0, w.now)).unwrap();

    w.close(&first, "written");
    w.ok(w.member(), set_at_once(&workhorse, 1));
    let (_, digest) = scheduled(&mut w, &project);
    let delta = section(&digest, "Since the last check-in");
    assert!(delta.contains(&format!("1 unblocked (Print the copy `{then}`)")), "{delta}");
    assert!(delta.contains("free slots 1 (was 3 as the last check-in ended)"), "{delta}");

    // Written again, ready long since: not unblocked again.
    let mut behind = held_for(&outcome, "Bind the copy", &workhorse);
    behind.waits_on = vec![waits_on_item(&then)];
    w.file(World::agent(&hive), behind);
    w.ok(World::agent(&hive), hold_to(&then, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    let (_, digest) = scheduled(&mut w, &project);
    let delta = section(&digest, "Since the last check-in");
    assert!(delta.contains("0 unblocked") && !delta.contains(then.as_str()), "{delta}");
}

/// Stale: an open item nobody has, untouched for 30 days and more, the
/// oldest first; one written lately is not. Due: an overdue board schedule
/// and a project routine that runs within the hour.
#[test]
fn stale_items_and_what_is_due_are_said() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (old, _) = w.file(World::agent(&hive), held_for(&outcome, "Reprint last year's kit", &workhorse));
    w.pass(31 * DAY);
    let (fresh, _) = w.file(World::agent(&hive), held_for(&outcome, "Print this year's kit", &workhorse));
    w.ok(World::agent(&hive), Command::BoardSchedule(BoardScheduleArgs { channel: Some("ops/notes".into()), body: "Post the weekly note".into(), in_secs: Some(60), ..BoardScheduleArgs::default() }));
    let routine = Command::RoutineCreate(RoutineCreate {
        id: None,
        scope: Scope::Project { project: project.clone() },
        name: "Weekly print run".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Every { interval: HOUR },
        does: RoutineDoes::Turn { text: "Look at the print queue".into(), thread: Some(hive.clone()), role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    });
    w.ok(w.member(), routine);
    w.pass(10 * MINUTE);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert_eq!(digest.stale.iter().map(|s| s.item.clone()).collect::<Vec<_>>(), std::slice::from_ref(&old), "{text}");
    assert!(!section(&text, "Stale, untouched 30+ days").contains(fresh.as_str()), "{text}");
    let due = section(&text, "Due");
    assert!(due.contains("board schedule in `ops/notes`") && due.contains("overdue"), "{due}");
    assert!(due.contains("routine Weekly print run `rtn_") && due.contains("due in"), "{due}");
}

/// Stalled claims go oldest idle first, idle counted from the later of
/// the claim and the thread's last doing: a thread made long ago that
/// claimed lately is not the idlest.
#[test]
fn stalled_claims_go_oldest_idle_first_from_their_claim() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let items: Vec<ItemId> = ["A", "B", "C"].iter().map(|t| w.file(World::agent(&hive), held_for(&outcome, t, &workhorse)).0).collect();
    let late = w.thread_in(&project, &workhorse, "Made first, claims second");
    w.pass(HOUR);
    let first = w.thread_in(&project, &workhorse, "Claims first");
    w.claim(&first, &items[0], 10 * DAY).unwrap();
    w.pass(HOUR);
    w.claim(&late, &items[1], 10 * DAY).unwrap();
    w.pass(HOUR);
    let last = w.thread_in(&project, &workhorse, "Claims last");
    w.claim(&last, &items[2], 10 * DAY).unwrap();
    w.pass(HOUR);

    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    let order: Vec<ItemId> = digest.stalled.iter().map(|s| s.item.clone()).collect();
    assert_eq!(order, items, "{text}");
    let stalled = section(&text, "Stalled or warm claims, oldest idle first");
    assert!(stalled.contains("idle 3h00m") && stalled.contains("idle 2h00m") && stalled.contains("idle 1h00m"), "{stalled}");
}

/// An item a Hive thread is placing mid-turn is not offered as ready to a
/// check-in opened meanwhile; once its turn ends, it is.
#[test]
fn an_item_hive_is_placing_mid_turn_is_not_offered_as_ready() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    let (item, _) = w.file(World::agent(&hive), held_for(&outcome, "Placed by Hive", &workhorse));
    assert_eq!(w.item(&item).placing, Some(hive.clone()), "reserved for the Hive thread");
    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(digest.ready.iter().all(|r| r.item != item), "{text}");

    let turn = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: hive.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    let (digest, text) = w.store.check_in_digest(&project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
    assert!(digest.ready.iter().any(|r| r.item == item), "{text}");
}

/// An expired hold tags its item no more (Held says EXPIRED); an item named
/// both to let go of and to hold in one call is refused.
#[test]
fn an_expired_hold_tags_nothing_and_one_item_is_never_let_go_and_held_at_once() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the kit", &workhorse));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&item, "waiting on proofs", "the proofs are back")));
    scheduled(&mut w, &project);
    let (_, digest) = scheduled(&mut w, &project);
    assert!(section(&digest, "Held").contains("EXPIRED"), "{digest}");
    assert!(!section(&digest, "Ready, unclaimed, placeable first, roles with room in turn").contains("[HELD"), "{digest}");

    let mut both = hold(&item, "the printer is closed", "the printer opens");
    both.remove_holds = Some(vec![item.clone()]);
    let refused = w.refused(World::agent(&hive), Command::ProjectSetCheckInLedger(both));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
}

const SENDBLUE: &str = "dev.pill.sendblue";

/// The member's iMessage line with his assistant on it: his assistant
/// thread, outside every project.
fn owners_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { audience: Audience::Groups, addresses: vec!["phone".into()], voices: false, ..Default::default() },
    }))
    .unwrap();
    let line = ChannelAdd {
        name: "imessage".into(),
        plugin: Some(SENDBLUE.into()),
        assistant: true,
        member_address: Some(ChannelAddress { kind: "phone".into(), address: "+15550100".into() }),
        ..ChannelAdd::default()
    };
    w.ok(w.member(), Command::ChannelAdd(line));
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant thread")
}

/// An ask the owner's assistant raised about a project's item is filed
/// under the project, but the project's work never sees the assistant's
/// conversations: the digest neither names nor counts it. The project's
/// own asks it does; read for a caller, only those whose asking thread the
/// caller sees.
#[test]
fn asks_the_projects_work_does_not_see_are_kept_out_of_the_digest() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let (item, _) = w.file(World::agent(&hive), held_for(&outcome, "Print the kit", &workhorse));
    let assistant = owners_assistant(&mut w);
    scheduled(&mut w, &project);

    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    let theirs: AskId = made(&w.ok(
        World::agent(&assistant),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: Some(assistant.clone()),
            to: None,
            title: "Book the private dinner?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "The owner's assistant asks: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    assert_eq!(w.ask(&theirs).project.as_ref(), Some(&project), "filed under the project");
    let ours = raise(&mut w, &hive, "May we print?");

    let (_, digest) = scheduled(&mut w, &project);
    assert!(!digest.contains(theirs.as_str()), "{digest}");
    assert!(section(&digest, "Since the last check-in").contains(&format!("1 asks raised (May we print? `{ours}`)")), "{digest}");
    assert!(section(&digest, "Asks for the owner").contains(ours.as_str()), "{digest}");

    // Read for a caller that does not see the Hive thread: neither.
    let hidden: &dyn Fn(&ThreadId) -> bool = &|thread: &ThreadId| thread != &hive;
    let (read, text) = w.store.check_in_digest(&project, w.now, Some(hidden), Some(&pill_record::ReadGate::open())).unwrap();
    assert!(!text.contains(ours.as_str()) && !text.contains(theirs.as_str()), "{text}");
    assert_eq!((read.asks_for_hive_count, read.member_asks_count), (0, 0));
}

/// An item held for the owner: in their On you, which notifies nobody.
fn for_owner(w: &World, outcome: &OutcomeId, title: &str) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Member { member: w.owner.clone() });
    file
}

/// An ask about `item` raised by `by`: the owner's when `by` is the
/// project's Hive, Hive's (`for_hive`) when it is one of its workers.
fn raise_on(w: &mut World, by: &ThreadId, item: &ItemId, title: &str) -> AskId {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    raise_with(w, by, Some(item), title, part)
}

/// A draft to send, as an ask's one part: to `recipient`, closing `then`
/// once sent.
fn draft(recipient: &str, then: Option<&ItemId>) -> serde_json::Value {
    let mut part = PartKind::Draft.example();
    part["id"] = "p1".into();
    part["recipient"] = recipient.into();
    if let Some(then) = then {
        part["then"] = then.to_string().into();
    }
    part
}

/// An ask of one part raised by `by`, about `item` if one is named.
fn raise_with(w: &mut World, by: &ThreadId, item: Option<&ItemId>, title: &str, part: serde_json::Value) -> AskId {
    raise_as(w, World::agent(by), Some(by), item, title, part)
}

/// An ask of one part raised by `actor` (from `thread`, if any), about
/// `item` if one is named.
fn raise_as(w: &mut World, actor: Actor, thread: Option<&ThreadId>, item: Option<&ItemId>, title: &str, part: serde_json::Value) -> AskId {
    made(&w.ok(
        actor,
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: item.cloned(),
            thread: thread.cloned(),
            to: None,
            title: title.into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ))
}

/// The project's digest as it stands, and its text.
fn digest_now(w: &World, project: &ProjectId) -> (pill_record::CheckInDigest, String) {
    w.store.check_in_digest(project, w.now, None, Some(&pill_record::ReadGate::open())).unwrap()
}

/// The items the digest names as left on the owner with no ask.
fn unasked(w: &World, project: &ProjectId) -> Vec<ItemId> {
    let (digest, text) = digest_now(w, project);
    let named: Vec<ItemId> = digest.unasked_on_member.iter().map(|u| u.item.clone()).collect();
    assert!(digest.unasked_on_member_count >= named.len() && (named.is_empty() == (digest.unasked_on_member_count == 0)), "{text}");
    match text.lines().find_map(|l| l.strip_prefix(&format!("  {UNASKED_ON_MEMBER_LABEL}: "))) {
        Some(line) => assert!(!named.is_empty() && named.iter().all(|item| line.contains(item.as_str())), "{text}"),
        // Never said while there is none: a clean digest is not a byte
        // longer, and its state names neither field.
        None => {
            assert!(named.is_empty() && !text.contains("On you"), "{text}");
            let state = serde_json::to_value(&digest).unwrap();
            assert!(state.get("unasked_on_member").is_none() && state.get("unasked_on_member_count").is_none(), "{state}");
        }
    }
    named
}

/// An agent that files an item for the owner, or puts one on them, leaves
/// it in On you, which notifies nobody: the digest names it until an ask
/// to the owner is open about it. An ask raised to Hive (`for_hive`) never
/// told the owner, so it does not count.
#[test]
fn an_item_an_agent_left_on_the_owner_with_no_ask_is_named_until_the_owner_is_asked() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");
    assert!(unasked(&w, &project).is_empty());

    // 1. Filed by an agent straight onto the owner, no ask: named.
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    assert_eq!(w.item(&sign).past_count, 0);
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign));
    let (_, text) = digest_now(&w, &project);
    assert!(text.contains(&format!("  {UNASKED_ON_MEMBER_LABEL}: Sign the print order `{sign}`")), "{text}");

    // 4. Only an ask raised to Hive about it: the owner is still not told.
    let to_hive = raise_on(&mut w, &worker, &sign, "Who signs the print order?");
    assert!(w.ask(&to_hive).for_hive.is_some(), "raised to Hive");
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign));

    // 3. An open ask to the owner about it: no longer named.
    let to_owner = raise_on(&mut w, &hive, &sign, "Sign the print order?");
    assert!(w.ask(&to_owner).for_hive.is_none(), "the owner's");
    assert!(unasked(&w, &project).is_empty());

    // That ask withdrawn, nothing tells the owner again: named again.
    w.ok(World::agent(&hive), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: to_owner.clone(), note: String::new() }));
    assert_eq!(unasked(&w, &project), [sign]);
}

/// Case 2: an item the owner filed for an agent, claimed and then handed
/// back onto them (`item_hold` with a member holder), with no ask: named,
/// even though the owner filed it.
#[test]
fn an_item_an_agent_handed_back_onto_the_owner_with_no_ask_is_named() {
    let mut w = World::new();
    let (project, _hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");
    let (proofs, _) = w.file(w.member(), held_for(&outcome, "Check the proofs", &workhorse));
    assert!(matches!(w.item(&proofs).sources[0].from, SourceOf::Member { .. }), "the owner's own");
    assert!(unasked(&w, &project).is_empty(), "held for an agent");
    w.claim(&worker, &proofs, 30 * MINUTE).unwrap();
    w.ok(
        World::agent(&worker),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: proofs.clone(), holder: Holder::Member { member: w.owner.clone() }, note: Some("needs the owner's eye".into()), epoch: None, auto_dispatch: None, handoff: None, handoff_post: None }),
    );
    assert!(w.item(&proofs).past_count > 0, "a claim on it ended");
    assert_eq!(unasked(&w, &project), [proofs]);
}

/// Cases 5 and 6: the owner's own to-do, filed for themselves and never
/// touched by an agent, is theirs, never a slip; and an item on the owner
/// that still waits on something open is blocked, not forgotten. Neither
/// is named, and the clean digest says nothing of it.
#[test]
fn the_owners_own_to_dos_and_items_still_waiting_are_never_named() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let own = for_owner(&w, &outcome, "Call the printer");
    let (own, _) = w.file(w.member(), own);
    let item = w.item(&own);
    assert!(matches!(item.holder, Holder::Member { .. }) && item.past_count == 0);
    assert!(unasked(&w, &project).is_empty());

    let (first, _) = w.file(World::agent(&hive), held_for(&outcome, "Lay out the kit", &workhorse));
    let mut blocked = for_owner(&w, &outcome, "Approve the layout");
    blocked.waits_on = vec![NewWait { on: WaitOn::Item { item: first.clone() }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (blocked, _) = w.file(World::agent(&hive), blocked);
    assert!(w.item(&blocked).open_waits().next().is_some(), "waits on the layout");
    assert!(unasked(&w, &project).is_empty());

    // Its wait cleared, nothing tells the owner: named.
    w.close(&first, "laid out");
    assert_eq!(unasked(&w, &project), [blocked]);
}

/// The items a digest read for `caller` names as left on the owner.
fn unasked_for(w: &World, project: &ProjectId, caller: &dyn Fn(&ThreadId) -> bool) -> Vec<ItemId> {
    let (digest, _) = w.store.check_in_digest(project, w.now, Some(caller), Some(&pill_record::ReadGate::open())).unwrap();
    digest.unasked_on_member.iter().map(|u| u.item.clone()).collect()
}

/// An ask the project's work does not see (the owner's assistant's, open
/// or answered), or one hidden from the caller the digest is read for,
/// never quiets the line: a hidden ask reads as if it were not there, so
/// the digest tells nothing of it.
#[test]
fn asks_the_projects_work_does_not_see_never_quiet_the_on_you_line() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    let assistant = owners_assistant(&mut w);

    let theirs = raise_on(&mut w, &assistant, &sign, "Book the private dinner?");
    let ask = w.ask(&theirs);
    assert!(ask.project.as_ref() == Some(&project) && ask.for_hive.is_none(), "filed under the project, to the owner");
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign), "open, unseen");
    w.ok(w.member(), yes(&theirs));
    assert_eq!(w.ask(&theirs).state, AskState::Answered);
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign), "answered, unseen");

    // Hive's own ask quiets it, open and answered; read for a caller that
    // does not see Hive's thread, neither does.
    let hidden: &dyn Fn(&ThreadId) -> bool = &|thread: &ThreadId| thread != &hive;
    let ours = raise_on(&mut w, &hive, &sign, "Sign the print order?");
    assert!(unasked(&w, &project).is_empty());
    assert_eq!(unasked_for(&w, &project, hidden), std::slice::from_ref(&sign));
    w.ok(w.member(), yes(&ours));
    assert!(unasked(&w, &project).is_empty());
    assert_eq!(unasked_for(&w, &project, hidden), [sign]);
}

/// Every item an ask to the owner names quiets the line: a draft merged
/// into another `To send` ask keeps its item only among the ask's merged
/// drafts, and a draft's `then` item lives in its part. (A Hive writes no
/// text that goes outside: the member's own drafts, raised from no thread.)
#[test]
fn a_merged_draft_and_a_drafts_then_item_count_as_asked() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let mut on_owner = Vec::new();
    for title in ["Reply to the printer", "Reply to the venue", "Thank the caterer"] {
        let file = for_owner(&w, &outcome, title);
        on_owner.push(w.file(World::agent(&hive), file).0);
    }
    let (first, second, third) = (&on_owner[0], &on_owner[1], &on_owner[2]);
    assert_eq!(unasked(&w, &project).len(), 3);

    let me = w.member();
    let into = raise_as(&mut w, me.clone(), None, Some(first), "Send to the supplier", draft("the supplier's account manager", None));
    raise_as(&mut w, me.clone(), None, Some(second), "Send to the supplier too", draft("the supplier's account manager", None));
    let merged = w.store.all::<Ask>().unwrap().into_iter().find(|a| a.merged.iter().any(|m| m.item.as_ref() == Some(second))).expect("the second draft merged");
    assert_eq!(merged.id, into, "into the first one's `To send` ask");
    assert_eq!(merged.item.as_ref(), Some(first));
    assert_eq!(unasked(&w, &project), std::slice::from_ref(third));

    // A draft to someone else whose sending closes the third item, the ask
    // itself about the first: the third is named only in its part.
    let then = raise_as(&mut w, me, None, Some(first), "Send the thanks", draft("the caterer", Some(third)));
    let ask = w.ask(&then);
    assert!(ask.id != into && ask.item.as_ref() == Some(first) && ask.merged.is_empty(), "its own ask: {ask:?}");
    assert!(unasked(&w, &project).is_empty());
}

/// An item the ledger holds now is Hive's known and not named; once the
/// hold has run out (no check-ins left), it is named again.
#[test]
fn an_item_the_ledger_holds_is_not_named_until_the_hold_runs_out() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    // Work under way, so the scheduled check-ins open.
    w.file(World::agent(&hive), held_for(&outcome, "Lay out the kit", &workhorse));
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign));

    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&sign, "the owner signs at the printer", "the printer opens")));
    assert!(unasked(&w, &project).is_empty(), "held now");
    scheduled(&mut w, &project);
    scheduled(&mut w, &project);
    let ledger = project_row(&w, &project).check_in_ledger;
    assert!(ledger.holds.iter().any(|h| h.item == sign && h.remaining_check_ins == 0), "{ledger:?}");
    assert_eq!(unasked(&w, &project), [sign], "the hold ran out");
}

/// An ask to the owner answered since the item last changed told them of
/// it (answering moves no item): not named again at every check-in. One
/// answered before an agent put the item on them never told them of that.
#[test]
fn an_answered_ask_quiets_the_line_only_when_newer_than_the_item() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");

    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    let asked = raise_on(&mut w, &hive, &sign, "Will you sign the print order?");
    w.ok(w.member(), yes(&asked));
    let (ask, item) = (w.ask(&asked), w.item(&sign));
    assert!(ask.state == AskState::Answered && item.state == ItemState::Open && ask.rev >= item.rev, "{:?} {:?}", ask.rev, item.rev);
    assert!(unasked(&w, &project).is_empty(), "answered since it last changed");

    let (proofs, _) = w.file(World::agent(&hive), held_for(&outcome, "Check the proofs", &workhorse));
    let earlier = raise_on(&mut w, &hive, &proofs, "May we print once the proofs are checked?");
    w.ok(w.member(), yes(&earlier));
    w.claim(&worker, &proofs, 30 * MINUTE).unwrap();
    w.ok(
        World::agent(&worker),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: proofs.clone(), holder: Holder::Member { member: w.owner.clone() }, note: None, epoch: None, auto_dispatch: None, handoff: None, handoff_post: None }),
    );
    assert!(w.item(&proofs).rev > w.ask(&earlier).rev, "put on the owner after the answer");
    assert_eq!(unasked(&w, &project), [proofs]);
}

/// The hub marking an answer used (`hub.answer_used`): a later write to
/// the answered ask.
fn answer_used(w: &mut World, ask: &AskId) {
    let used = w.hub(Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: "p1".into(), draft: None, spend: None, last_message: None, unapplied: None })).unwrap();
    assert!(matches!(used.output, Output::AnswerUsed), "{:?}", used.output);
}

/// An answer tells the owner of an item only as of when it was given: an
/// older answer, the item put on them by an agent after it, still names
/// the item once the hub has written the ask again (its answer used), so
/// the ask's own revision is past the item's. One answered after the item
/// last changed stays quiet through the same later write.
#[test]
fn a_later_write_to_an_answered_ask_never_quiets_an_item_put_on_the_owner_after_the_answer() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");

    // Answered, then parked on the owner, then the answer used.
    let (proofs, _) = w.file(World::agent(&hive), held_for(&outcome, "Check the proofs", &workhorse));
    let earlier = raise_on(&mut w, &hive, &proofs, "May we print once the proofs are checked?");
    w.ok(w.member(), yes(&earlier));
    let answered = w.ask(&earlier).rev;
    w.claim(&worker, &proofs, 30 * MINUTE).unwrap();
    w.ok(
        World::agent(&worker),
        Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: proofs.clone(), holder: Holder::Member { member: w.owner.clone() }, note: None, epoch: None, auto_dispatch: None, handoff: None, handoff_post: None }),
    );
    assert!(w.item(&proofs).rev > answered, "put on the owner after the answer");
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&proofs));
    answer_used(&mut w, &earlier);
    let (ask, item) = (w.ask(&earlier), w.item(&proofs));
    assert!(ask.state == AskState::Answered && ask.rev > item.rev, "the ask written after the park: {:?} {:?}", ask.rev, item.rev);
    assert_eq!(unasked(&w, &project), [proofs], "the answer is still older than the park");

    // Filed onto the owner, then answered, then the answer used: quiet.
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    let asked = raise_on(&mut w, &hive, &sign, "Will you sign the print order?");
    w.ok(w.member(), yes(&asked));
    assert!(w.ask(&asked).rev >= w.item(&sign).rev);
    answer_used(&mut w, &asked);
    assert!(w.ask(&asked).rev > w.item(&sign).rev);
    assert!(!unasked(&w, &project).contains(&sign), "answered since it last changed");
}

/// A contact's conversation, approved on the owner's assistant line.
fn contacts_conversation(w: &mut World, name: &str, phone: &str) -> ThreadId {
    let place = w.place("Guests", 4);
    let from = ChannelAddress { kind: "phone".into(), address: phone.into() };
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from.clone(), format!("hi it's {name}"), 10)));
    let request = w.store.all::<AssistantRequest>().unwrap().into_iter().find(|r| r.from.address == from.address).expect("a contact request").id;
    w.ok(
        w.member(),
        Command::AssistantContactApprove(ContactApprove {
            request,
            access: AccessChoice::preset(Tier::Trusted),
            runs_at: Some(RunsAt::Place(place)),
            name: Some(name.into()),
            contact: None,
            confirm_preapproval: false,
            messages: Vec::new(),
            change_access: false,
        }),
    );
    let theirs = |w: &World| {
        w.store.all::<Thread>().unwrap().into_iter().find(|t| t.contact_conversation() && t.assistant.as_ref().is_some_and(|tag| tag.contact_name == name))
    };
    if theirs(w).is_none() {
        w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", from, "are you there?", 11)));
    }
    theirs(w).unwrap_or_else(|| panic!("{name}'s conversation")).id
}

/// A sealed compartment holding a new project of its own.
fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let project = w.project(name);
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(compartment) }));
    project
}

/// An ask to the owner about `item`, raised by the member on `thread`, that
/// the project's work does not see: open and answered, it never quiets the
/// line, and the digest never names it among the asks for the owner.
fn unseen_ask_never_quiets(w: &mut World, project: &ProjectId, thread: &ThreadId, item: &ItemId, whose: &str) {
    let me = w.member();
    let ask = raise_as(w, me, Some(thread), Some(item), "Sign the print order?", {
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        part
    });
    let row = w.ask(&ask);
    assert!(row.project.as_ref() == Some(project) && row.for_hive.is_none() && row.thread.as_ref() == Some(thread), "{whose}: filed under the project, to the owner: {row:?}");
    let (digest, text) = digest_now(w, project);
    assert!(!digest.member_asks.iter().any(|a| a.ask == ask) && !text.contains(ask.as_str()), "{whose}, open: {text}");
    assert_eq!(unasked(w, project), std::slice::from_ref(item), "{whose}, open");
    w.ok(w.member(), yes(&ask));
    assert_eq!(w.ask(&ask).state, AskState::Answered, "{whose}");
    let (digest, text) = digest_now(w, project);
    assert!(!digest.member_asks.iter().any(|a| a.ask == ask) && !text.contains(ask.as_str()), "{whose}, answered: {text}");
    assert_eq!(unasked(w, project), std::slice::from_ref(item), "{whose}, answered");
}

/// An ask raised on a contact's conversation, which the project's work
/// never sees, about the project's item: open or answered, it neither
/// quiets the line nor is named for the owner.
#[test]
fn a_contacts_conversations_ask_never_quiets_the_on_you_line() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    owners_assistant(&mut w);
    let maya = contacts_conversation(&mut w, "Maya", "+15550111");
    unseen_ask_never_quiets(&mut w, &project, &maya, &sign, "a contact's conversation");
}

/// An ask raised on a thread behind a sealed wall, about an open project's
/// item: the project's work never sees across the wall, so open or
/// answered it neither quiets the line nor is named for the owner.
#[test]
fn a_sealed_walls_ask_never_quiets_the_on_you_line() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    let vault = sealed_project(&mut w, "Client A");
    let sealed = w.thread(Some(&vault), "Client A plans");
    unseen_ask_never_quiets(&mut w, &project, &sealed, &sign, "a sealed thread");
}

/// An ask raised to Hive and passed on to the owner (`ask.escalate`, which
/// clears `for_hive`) told them: no longer named. The line names at most
/// ten, by item id, and counts the rest.
#[test]
fn an_escalated_ask_counts_and_the_line_is_capped_in_id_order() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");
    let sign = for_owner(&w, &outcome, "Sign the print order");
    let (sign, _) = w.file(World::agent(&hive), sign);
    let to_hive = raise_on(&mut w, &worker, &sign, "Who signs the print order?");
    assert!(w.ask(&to_hive).for_hive.is_some());
    assert_eq!(unasked(&w, &project), std::slice::from_ref(&sign));
    w.ok(World::agent(&hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: to_hive.clone(), to: None, note: "Only the owner signs.".into() }));
    assert!(w.ask(&to_hive).for_hive.is_none() && w.ask(&to_hive).state == AskState::Open, "the owner's now");
    assert!(unasked(&w, &project).is_empty());

    let titles = [
        "Approve the logo", "Choose the venue", "Pick the caterer", "Sign the lease", "Confirm the date", "Book the photographer",
        "Approve the budget", "Choose the band", "Sign the insurance", "Pick the florist", "Confirm the guest list", "Approve the menu",
    ];
    let mut filed = Vec::new();
    for title in titles {
        let file = for_owner(&w, &outcome, title);
        filed.push(w.file(World::agent(&hive), file).0);
    }
    assert_eq!(filed.iter().collect::<std::collections::HashSet<_>>().len(), 12, "twelve items");
    filed.sort();
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.unasked_on_member_count, 12);
    let named: Vec<ItemId> = digest.unasked_on_member.iter().map(|u| u.item.clone()).collect();
    assert_eq!(named, filed[..10], "the first ten by id");
    let line = text.lines().find_map(|l| l.strip_prefix(&format!("  {UNASKED_ON_MEMBER_LABEL}: "))).expect("the line");
    assert!(line.ends_with("; +2 more"), "{line}");
}

// -------------------------------------- ready blind spot (actionable first)

/// The project's digest read as `project.check_in_state` pages it.
fn digest_paged(w: &World, project: &ProjectId, caller: Option<&dyn Fn(&ThreadId) -> bool>, asked: pill_proto::reads::CheckInStateArgs) -> (pill_record::CheckInDigest, String) {
    w.store.check_in_digest_filtered(project, w.now, caller, Some(&pill_record::ReadGate::open()), None, None, &asked, true).unwrap()
}

/// A role of the project, bounded to `at_once` (none: unbounded).
fn project_role_named(w: &mut World, project: &ProjectId, name: &str, at_once: Option<u32>) -> RoleId {
    let project = project.clone();
    w.role(name, move |r| {
        r.scope = Scope::Project { project };
        r.at_once = at_once;
    })
}

fn ids(digest: &pill_record::CheckInDigest) -> Vec<ItemId> {
    digest.ready.iter().map(|r| r.item.clone()).collect()
}

/// Placeable items come first, whatever their rank: items the ledger holds
/// and items an undecided overlap holds back follow them, and the counts
/// say how many of each there are. A held item is tagged `[HELD]` alone,
/// its reason said once, in the Held section.
#[test]
fn placeable_ready_items_come_before_held_ones_and_are_counted() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let mut held = Vec::new();
    for i in 0..3 {
        let (item, _) = w.file(World::agent(&hive), held_for(&outcome, &format!("Held first {i}"), &workhorse));
        w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&item, &format!("waiting on the printer {i}"), "the printer answers")));
        held.push(item);
    }
    let mut first = held_for(&outcome, "Overlapping one", &workhorse);
    first.things = vec![about("tracker.example/issue/7")];
    let (overlapped, _) = w.file(World::agent(&hive), first);
    let mut second = held_for(&outcome, "Overlapping two", &workhorse);
    second.things = vec![about("tracker.example/issue/7")];
    let (overlapping, _) = w.file(World::agent(&hive), second);
    assert!(w.item(&overlapping).overlaps.iter().any(|o| o.other == overlapped && o.decision == Decision::Undecided), "the premise: an undecided overlap");
    let mut free = Vec::new();
    for i in 0..2 {
        free.push(w.file(World::agent(&hive), held_for(&outcome, &format!("Free later {i}"), &workhorse)).0);
    }

    let (digest, text) = digest_now(&w, &project);
    let order = ids(&digest);
    let first_waiting = digest.ready.iter().position(|r| !r.actionable()).expect("some wait");
    assert!(digest.ready[first_waiting..].iter().all(|r| !r.actionable()), "placeable ones first: {text}");
    for item in &free {
        assert!(order.iter().position(|i| i == item).unwrap() < first_waiting, "{item} placeable, first: {text}");
    }
    for item in held.iter().chain([&overlapping]) {
        assert!(order.iter().position(|i| i == item).unwrap() >= first_waiting, "{item} waits, after: {text}");
    }
    assert_eq!(digest.ready_count, order.len());
    assert_eq!(digest.ready_actionable_count, digest.ready.iter().filter(|r| r.actionable()).count(), "{text}");
    assert_eq!(digest.ready_held_count, 3, "{text}");
    assert!(digest.ready_conflicted_count >= 1, "{text}");
    assert_eq!(digest.ready_actionable_count + digest.ready_held_count + digest.ready_conflicted_count, digest.ready_count, "none both held and in conflict here: {text}");

    let ready = section(&text, "Ready, unclaimed, placeable first, roles with room in turn");
    assert!(ready.contains(&format!("`{}` (outcome #1; workhorse; held_for_hive) [HELD]", held[0])), "{ready}");
    assert!(!ready.contains("[HELD:") && !ready.contains("waiting on the printer"), "the reason is said once, in Held: {ready}");
    assert!(section(&text, "Held").contains("waiting on the printer 0"), "{text}");
    let roles = section(&text, "Roles");
    assert!(roles.starts_with(&format!("workhorse 0/unlimited, {} ready ({} actionable)", digest.ready_count, digest.ready_actionable_count)), "{roles}");
}

/// The bounded roles with room take turns among the placeable items, the
/// role whose best item ranks first going first, so one role's backlog
/// never crowds another with room out; an unbounded role's placeable
/// items follow, then those held back.
#[test]
fn bounded_roles_with_room_take_turns_among_placeable_items() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let writer = project_role_named(&mut w, &project, "writer", None);
    let reviewer = project_role_named(&mut w, &project, "reviewer", Some(4));
    w.ok(w.member(), set_at_once(&workhorse, 4));
    let unbounded: Vec<ItemId> = (0..2).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Writer {i}"), &writer)).0).collect();
    let workhorse_items: Vec<ItemId> = (0..5).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Workhorse {i}"), &workhorse)).0).collect();
    let reviewer_items: Vec<ItemId> = (0..3).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Reviewer {i}"), &reviewer)).0).collect();
    let (held, _) = w.file(World::agent(&hive), held_for(&outcome, "Workhorse held", &workhorse));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&held, "after the launch", "the launch is out")));

    let (digest, text) = digest_now(&w, &project);
    let (wh, rv) = (&workhorse_items, &reviewer_items);
    // Each round: the bounded roles with room, then one of the rest (the
    // unbounded writer's); the workhorse's fifth is past its room of 4.
    let expected = vec![
        wh[0].clone(), rv[0].clone(), unbounded[0].clone(), wh[1].clone(), rv[1].clone(), unbounded[1].clone(), wh[2].clone(), rv[2].clone(), wh[3].clone(),
        wh[4].clone(), held.clone(),
    ];
    assert_eq!(ids(&digest), expected, "{text}");
    // The same record gives the same digest.
    assert_eq!(digest_now(&w, &project).1, text);
    let room = |name: &str| digest.roles.iter().find(|r| r.name == name).cloned().unwrap();
    assert_eq!((room("workhorse").ready, room("workhorse").actionable), (6, 5), "{text}");
    assert_eq!((room("reviewer").ready, room("reviewer").actionable), (3, 3), "{text}");
    assert_eq!((room("writer").ready, room("writer").actionable), (2, 2), "{text}");
    assert!(section(&text, "Roles").contains("reviewer 0/4 (4 free), 3 ready (3 actionable)"), "{text}");
}

/// However many placeable items the bounded roles with room hold (here
/// more than the digest keeps), the rest (an unbounded role's, and one
/// held for no role) each take a turn a round, so they stay in what the
/// digest keeps; a bounded role takes no more turns than its free room,
/// its items past that following the rounds. The order is the same for
/// the same record.
#[test]
fn the_rest_stay_in_view_beside_a_long_bounded_backlog() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let writer = project_role_named(&mut w, &project, "writer", None);
    let reviewer = project_role_named(&mut w, &project, "reviewer", Some(2));
    w.ok(w.member(), set_at_once(&workhorse, 30));
    let wh: Vec<ItemId> = (0..30).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Workhorse {i:02}"), &workhorse)).0).collect();
    let rv: Vec<ItemId> = (0..4).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Reviewer {i}"), &reviewer)).0).collect();
    let wr: Vec<ItemId> = (0..2).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Writer {i}"), &writer)).0).collect();
    let mut anyone = item_under(&outcome, "Anyone's");
    anyone.auto_dispatch = Some(false);
    let (anyone, _) = w.file(World::agent(&hive), anyone);

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready_count, 37, "{text}");
    assert_eq!(digest.ready.len(), 24, "{text}");
    let kept = ids(&digest);
    let expected_head = vec![
        wh[0].clone(), rv[0].clone(), wr[0].clone(), anyone.clone(),
        wh[1].clone(), rv[1].clone(), wr[1].clone(),
        wh[2].clone(),
        wh[3].clone(),
    ];
    assert_eq!(kept[..expected_head.len()].to_vec(), expected_head, "{text}");
    // Past its room of 2, the reviewer's other items wait behind the rounds.
    for item in &rv[2..] {
        assert!(!kept.contains(item), "{item} past its room: {text}");
    }
    let section = section(&text, "Ready, unclaimed, placeable first, roles with room in turn");
    for item in wr.iter().chain([&anyone]) {
        assert!(section.contains(item.as_str()), "{item} in view: {text}");
    }
    assert_eq!(digest_now(&w, &project).1, text, "the same record, the same digest");
}

/// An unbounded role's long backlog ranked first never crowds the rest
/// out: each of the rest (that role, Hive's role, and the items held for
/// no role) takes its own turn a round beside the bounded roles with room,
/// so the role-less item and Hive's are in the first round of the 24 kept.
#[test]
fn each_of_the_rest_takes_its_own_turn_beside_a_long_unbounded_backlog() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let writer = project_role_named(&mut w, &project, "writer", None);
    w.ok(w.member(), set_at_once(&workhorse, 4));
    let wr: Vec<ItemId> = (0..30).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Writer {i:02}"), &writer)).0).collect();
    let wh: Vec<ItemId> = (0..2).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Workhorse {i}"), &workhorse)).0).collect();
    let mut anyone = item_under(&outcome, "Anyone's");
    anyone.auto_dispatch = Some(false);
    let (anyone, _) = w.file(World::agent(&hive), anyone);
    let (for_hive, _) = w.file(World::agent(&hive), held_for(&outcome, "Hive's own", &hive_role));

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready_count, 34, "{text}");
    assert_eq!(digest.ready.len(), 24, "{text}");
    let kept = ids(&digest);
    // Round 1: the bounded workhorse, then each of the rest in the order
    // its best item ranks (the writer's, the role-less, Hive's); round 2:
    // the workhorse's second beside the writer's; then the writer's alone.
    let expected_head = vec![wh[0].clone(), wr[0].clone(), anyone.clone(), for_hive.clone(), wh[1].clone(), wr[1].clone(), wr[2].clone()];
    assert_eq!(kept[..expected_head.len()].to_vec(), expected_head, "{text}");
    assert_eq!(kept[expected_head.len()..].to_vec(), wr[3..20].to_vec(), "{text}");
    let section = section(&text, "Ready, unclaimed, placeable first, roles with room in turn");
    for item in [&anyone, &for_hive] {
        assert!(section.contains(item.as_str()), "{item} in view: {text}");
    }
    assert_eq!(digest_now(&w, &project).1, text, "the same record, the same digest");
}

/// A hand-on to a role with a note, held back from the hub: what Hive
/// leaves on an item in review, in the merge queue or waiting on a
/// sign-off. No note clears the one it had.
fn hand_on(item: &ItemId, role: &RoleId, note: Option<&str>) -> Command {
    Command::ItemHold(ItemHold {
        retention_sources: Default::default(),
        clear_target: false,
        target: None,
        item: item.clone(),
        holder: Holder::Agent { role: Some(role.clone()) },
        note: note.map(str::to_owned),
        epoch: None,
        auto_dispatch: Some(false),
        handoff: None,
        handoff_post: None,
    })
}

/// Items Hive already placed somewhere (each handed on with a note) never
/// bury the ones nobody has looked at: with more of them under the first
/// outcome than the digest keeps, every un-noted item of a lower outcome
/// is named first, then the noted, then those held back. The counts say
/// how many of each, a role's as the digest's, and the ready line says how
/// many are noted.
#[test]
fn noted_items_follow_every_unplaced_one_and_are_counted_apart() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, first, workhorse) = launch(&mut w);
    let second = w.outcome(&project, "The venue");
    let noted: Vec<ItemId> = (0..30)
        .map(|i| {
            let (item, _) = w.file(World::agent(&hive), held_for(&first, &format!("Queued {i:02}"), &workhorse));
            w.ok(World::agent(&hive), hand_on(&item, &workhorse, Some("in the merge queue")));
            item
        })
        .collect();
    // Noted and held in the ledger: held, not noted.
    let (held, _) = w.file(World::agent(&hive), held_for(&first, "Held as well", &workhorse));
    w.ok(World::agent(&hive), hand_on(&held, &workhorse, Some("in review")));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&held, "the copy first", "the copy is in")));
    let free: Vec<ItemId> = (0..3).map(|i| w.file(World::agent(&hive), held_for(&second, &format!("Unplaced {i}"), &workhorse)).0).collect();

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready.len(), 24, "{text}");
    assert_eq!(ids(&digest), free.iter().chain(&noted[..21]).cloned().collect::<Vec<_>>(), "{text}");
    assert_eq!((digest.ready_count, digest.ready_actionable_count, digest.ready_noted_count, digest.ready_held_count), (34, 3, 30, 1), "{text}");
    let room = digest.roles.iter().find(|r| r.role == workhorse).unwrap();
    assert_eq!((room.ready, room.actionable), (34, 3), "a role's count as the digest's: {text}");
    let label = "Ready, unclaimed, placeable first, roles with room in turn";
    let line = section(&text, label);
    assert!(line.ends_with(" more (noted: 30 of 34 ready, after the placeable)"), "{line}");
    for item in &free {
        assert!(line.contains(item.as_str()), "{item} named: {line}");
    }

    // Paged: `actionable_only` leaves the noted out; without it they are
    // reached past the un-noted, the held last.
    let (page, text) = digest_paged(&w, &project, None, CheckInStateArgs { actionable_only: true, ..CheckInStateArgs::default() });
    assert_eq!(ids(&page), free, "{text}");
    assert_eq!(page.ready_page.clone().unwrap().ready_total_matching, 3, "{text}");
    assert_eq!(page.ready_noted_count, 30, "the whole digest's count: {text}");
    assert!(section(&text, label).ends_with(" (noted: 30 of 34 ready, after the placeable) [filtered: 3 of 34 ready match; from 0]"), "{text}");
    let (page, text) = digest_paged(&w, &project, None, CheckInStateArgs { ready_limit: Some(50), ready_offset: Some(3), ..CheckInStateArgs::default() });
    assert_eq!(ids(&page), noted.iter().chain([&held]).cloned().collect::<Vec<_>>(), "{text}");
    assert!(page.ready.iter().take(30).all(|r| r.noted_alone() && r.hold_note.as_deref() == Some("in the merge queue")), "{text}");

    // Handed on again with no note, one is unplaced again: its outcome's
    // rank puts it first.
    w.ok(World::agent(&hive), hand_on(&noted[7], &workhorse, None));
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready[0].item, noted[7], "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (4, 29), "{text}");
}

/// A worker's own hand-back ("Step 1 done, needs a review") is work whose
/// next step nobody has: noted or not, it stays placeable, held for Hive or
/// straight for a bounded role with the hub off. Handed on again by Hive
/// with a note, in the same millisecond even, it is noted and goes after
/// the un-noted; so does one whose claim Hive took back with a note.
#[test]
fn a_workers_hand_back_stays_placeable_until_hive_notes_it() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let reviewer = project_role_named(&mut w, &project, "reviewer", Some(2));
    let claimed = |w: &mut World, title: &str| {
        let (item, _) = w.file(World::agent(&hive), held_for(&outcome, title, &workhorse));
        let worker = w.thread_in(&project, &workhorse, title);
        w.claim(&worker, &item, 10 * HOUR).unwrap();
        (item, worker)
    };
    let (for_hive, worker) = claimed(&mut w, "Handed to Hive");
    w.ok(World::agent(&worker), hand_on(&for_hive, &hive_role, Some("Step 1 done, needs a review")));
    let (for_reviewer, worker) = claimed(&mut w, "Handed to the reviewer");
    w.ok(World::agent(&worker), hand_on(&for_reviewer, &reviewer, Some("Step 1 done: review it")));
    let (taken, _) = claimed(&mut w, "Taken back by Hive");
    w.ok(World::agent(&hive), hand_on(&taken, &reviewer, Some("parked for the merge")));
    let (plain, _) = w.file(World::agent(&hive), held_for(&outcome, "Unplaced", &workhorse));
    // Past the startup grace of the worker Hive was woken with to place it.
    w.pass(EVENT_COALESCE_MS);

    let actionable = |w: &World| {
        let (page, _) = digest_paged(w, &project, None, CheckInStateArgs { actionable_only: true, ..CheckInStateArgs::default() });
        ids(&page)
    };
    let reviews = |digest: &pill_record::CheckInDigest| digest.roles.iter().find(|r| r.role == reviewer).map(|r| (r.ready, r.actionable)).unwrap();
    let (digest, text) = digest_now(&w, &project);
    // The reviewer's turn first (it has room), then the rest by rank; the
    // one Hive took back is noted, though its claim ended as theirs did.
    assert_eq!(ids(&digest), [for_reviewer.clone(), for_hive.clone(), plain.clone(), taken.clone()], "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (3, 1), "{text}");
    assert_eq!(actionable(&w), [for_reviewer.clone(), for_hive.clone(), plain.clone()], "{text}");
    assert_eq!(reviews(&digest), (2, 1), "{text}");
    let row = digest.ready.iter().find(|r| r.item == for_hive).unwrap();
    assert_eq!(row.hold_note.as_deref(), Some("Step 1 done, needs a review"), "its words are said all the same: {text}");

    // Hive hands each on again with a note, no time gone by since the
    // digest or between them.
    w.ok(World::agent(&hive), hand_on(&for_reviewer, &reviewer, Some("review under way")));
    w.ok(World::agent(&hive), hand_on(&for_hive, &hive_role, Some("in the merge queue")));
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready[0].item, plain, "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (1, 3), "{text}");
    assert_eq!(actionable(&w), std::slice::from_ref(&plain), "{text}");
    assert_eq!(reviews(&digest), (2, 0), "{text}");

    // A hand-back and Hive's note on it in one millisecond: Hive's counts.
    let (at_once, worker) = claimed(&mut w, "Noted at once");
    w.ok(World::agent(&worker), hand_on(&at_once, &reviewer, Some("Step 4 done")));
    assert_eq!(digest_now(&w, &project).0.ready_actionable_count, 2);
    w.ok(World::agent(&hive), hand_on(&at_once, &reviewer, Some("in the merge queue")));
    let (digest, text) = digest_now(&w, &project);
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (1, 4), "{text}");
}

/// A worker's note is a worker's however it handed the item on: to its own
/// role, to no role, after its lease lapsed, or again to put its note
/// right. Each stays placeable, in its role's count too, until Hive hands
/// it on with a note of its own.
#[test]
fn a_workers_note_stays_placeable_however_it_was_handed_on() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let claimed = |w: &mut World, title: &str, lease: Millis| {
        let (item, _) = w.file(World::agent(&hive), held_for(&outcome, title, &workhorse));
        let worker = w.thread_in(&project, &workhorse, title);
        w.claim(&worker, &item, lease).unwrap();
        (item, worker)
    };
    let to_no_role = |item: &ItemId, note: &str| {
        let Command::ItemHold(mut hold) = hand_on(item, &workhorse, Some(note)) else { unreachable!() };
        hold.holder = Holder::Agent { role: None };
        Command::ItemHold(hold)
    };
    let (lapsed, late) = claimed(&mut w, "Its lease lapsed", HOUR);
    w.pass(2 * HOUR);
    w.tick();
    assert_eq!(w.item(&lapsed).past_claims.last().map(|c| c.ended_how), Some(ClaimEndReason::TimedOut), "the premise");
    w.ok(World::agent(&late), hand_on(&lapsed, &hive_role, Some("Step 1 done, needs a review")));
    let (own_role, worker) = claimed(&mut w, "Back to its own role", 10 * HOUR);
    w.ok(World::agent(&worker), hand_on(&own_role, &workhorse, Some("Half done: the tests are left")));
    let (no_role, worker) = claimed(&mut w, "To no role", 10 * HOUR);
    w.ok(World::agent(&worker), to_no_role(&no_role, "Step 1 done: anyone may review it"));
    let (twice, worker) = claimed(&mut w, "Handed on twice", 10 * HOUR);
    w.ok(World::agent(&worker), hand_on(&twice, &hive_role, Some("Step 1 done")));
    w.ok(World::agent(&worker), hand_on(&twice, &hive_role, Some("Step 1 done, needs a review")));
    // Past the startup grace of the worker Hive was woken with to place them.
    w.pass(EVENT_COALESCE_MS);

    let all = [&lapsed, &own_role, &no_role, &twice];
    let of_workhorse = |digest: &pill_record::CheckInDigest| digest.roles.iter().find(|r| r.role == workhorse).map(|r| (r.ready, r.actionable)).unwrap();
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.ready_count, all.len(), "{text}");
    for item in all {
        let row = digest.ready.iter().find(|r| r.item == *item).unwrap_or_else(|| panic!("{item} is ready: {text}"));
        assert!(row.actionable() && row.hold_note.is_some(), "{}: {text}", row.title);
    }
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (4, 0), "{text}");
    assert_eq!(of_workhorse(&digest), (1, 1), "{text}");

    // Hive's note on each, kept where it was: now it is placed.
    w.ok(World::agent(&hive), hand_on(&lapsed, &hive_role, Some("in the merge queue")));
    w.ok(World::agent(&hive), hand_on(&own_role, &workhorse, Some("after the release")));
    w.ok(World::agent(&hive), to_no_role(&no_role, "after the release"));
    w.ok(World::agent(&hive), hand_on(&twice, &hive_role, Some("in the merge queue")));
    let (digest, text) = digest_now(&w, &project);
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (0, 4), "{text}");
    assert_eq!(of_workhorse(&digest), (1, 0), "{text}");
}

/// Hive's note is Hive's even on an item it claimed itself and then handed
/// to another role, which reads as a hand-back from it: noted, never a
/// worker's. So is the member's.
#[test]
fn an_item_hive_claimed_and_handed_on_with_a_note_is_noted() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let (hives, _) = w.file(World::agent(&hive), held_for(&outcome, "Hive's own", &hive_role));
    w.claim(&hive, &hives, 10 * HOUR).unwrap();
    w.ok(World::agent(&hive), hand_on(&hives, &workhorse, Some("after the release")));
    let (members, _) = w.file(World::agent(&hive), held_for(&outcome, "The member's", &workhorse));
    w.ok(w.member(), hand_on(&members, &workhorse, Some("not before Monday")));
    let (plain, _) = w.file(World::agent(&hive), held_for(&outcome, "Unplaced", &workhorse));
    w.pass(EVENT_COALESCE_MS);

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(ids(&digest), [plain, hives.clone(), members], "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (1, 2), "{text}");
    let row = digest.ready.iter().find(|r| r.item == hives).unwrap();
    assert!(row.handed_back.is_some() && row.noted_alone(), "a hand-back, and Hive's: {text}");
}

/// Whose note it is outlives the thread that wrote it (a check-in's is
/// removed once it ages out): Hive's still says the item was placed, a
/// worker's still that it was not.
#[test]
fn a_note_is_its_writers_once_their_thread_is_removed() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let hive_role = w.project_role(&project, ProjectRole::Hive);
    let other_hive = w.discussion(&project, "Another Hive discussion");
    let (placed, _) = w.file(World::agent(&hive), held_for(&outcome, "Placed", &workhorse));
    w.ok(World::agent(&other_hive), hand_on(&placed, &workhorse, Some("in the merge queue")));
    let (done, _) = w.file(World::agent(&hive), held_for(&outcome, "Handed back", &workhorse));
    let worker = w.thread_in(&project, &workhorse, "Its worker");
    w.claim(&worker, &done, 10 * HOUR).unwrap();
    w.ok(World::agent(&worker), hand_on(&done, &hive_role, Some("Step 1 done, needs a review")));
    for thread in [&other_hive, &worker] {
        w.ok(w.member(), Command::ThreadRemove(OnThread { thread: thread.clone() }.into()));
        assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise");
    }
    w.pass(EVENT_COALESCE_MS);

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(ids(&digest), [done, placed], "{text}");
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (1, 1), "{text}");
}

/// Free slots beside items that are all noted are no idle capacity: there
/// is nothing left to place. The same items un-noted are.
#[test]
fn partial_idle_capacity_never_counts_noted_items() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    w.ok(w.member(), set_at_once(&workhorse, 12));
    let items: Vec<ItemId> = (0..6)
        .map(|i| {
            let (item, _) = w.file(World::agent(&hive), held_for(&outcome, &format!("Queued {i}"), &workhorse));
            w.ok(World::agent(&hive), hand_on(&item, &workhorse, Some("in review")));
            item
        })
        .collect();
    let (check_in, _) = scheduled(&mut w, &project);
    for _ in 0..2 {
        let (start_rev, started_at) = (w.store.revision().0, w.now);
        w.hub(scored_since(&project, &check_in, start_rev, started_at)).unwrap();
    }
    let cards = project_row(&w, &project).check_in_scorecards;
    assert!(cards.len() == 2 && cards.iter().all(|c| c.free_slots_after >= 10 && c.dispatches == 0), "the premise: {cards:?}");

    let (digest, text) = digest_now(&w, &project);
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (0, 6), "{text}");
    assert!(digest.friction.is_empty(), "{:?}", digest.friction);

    for item in &items {
        w.ok(World::agent(&hive), hand_on(item, &workhorse, None));
    }
    let (digest, text) = digest_now(&w, &project);
    assert_eq!((digest.ready_actionable_count, digest.ready_noted_count), (6, 0), "{text}");
    assert!(digest.friction.iter().any(|f| f.starts_with("partial idle capacity 2 check-ins running") && f.ends_with("6 actionable ready)")), "{:?}", digest.friction);
}

/// The noted follow in turns of their own, with the room the un-noted left:
/// a bounded role whose room those took has no turn left, so its noted
/// items come after those of a role with room, whichever ranks first.
#[test]
fn noted_items_take_turns_with_the_room_the_unnoted_left() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let reviewer = project_role_named(&mut w, &project, "reviewer", Some(3));
    w.ok(w.member(), set_at_once(&workhorse, 1));
    let file = |w: &mut World, title: &str, role: &RoleId, noted: bool| {
        let (item, _) = w.file(World::agent(&hive), held_for(&outcome, title, role));
        if noted {
            w.ok(World::agent(&hive), hand_on(&item, role, Some("in review")));
        }
        item
    };
    let wh_noted = file(&mut w, "Workhorse noted", &workhorse, true);
    let rv_noted: Vec<ItemId> = (0..3).map(|i| file(&mut w, &format!("Reviewer noted {i}"), &reviewer, true)).collect();
    let wh = file(&mut w, "Workhorse", &workhorse, false);
    let rv = file(&mut w, "Reviewer", &reviewer, false);

    let (digest, text) = digest_now(&w, &project);
    // The un-noted take the workhorse's one slot and one of the reviewer's
    // three; the noted then take the reviewer's other two, and what is past
    // either's room goes in rank order.
    let expected = [&wh, &rv, &rv_noted[0], &rv_noted[1], &wh_noted, &rv_noted[2]];
    assert_eq!(ids(&digest), expected.into_iter().cloned().collect::<Vec<_>>(), "{text}");
}

/// Work under a parked outcome, or under an open one beneath a parked
/// one, is neither ready nor counted in its role's room; resumed, it is.
#[test]
fn items_under_a_parked_outcome_are_not_ready_nor_counted() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let parked = w.outcome(&project, "Parked for now");
    let beneath = w.part(&project, Some(&parked), "Beneath the parked one");
    let (open_item, _) = w.file(World::agent(&hive), held_for(&outcome, "Open work", &workhorse));
    let (parked_item, _) = w.file(World::agent(&hive), held_for(&parked, "Parked work", &workhorse));
    let (beneath_item, _) = w.file(World::agent(&hive), held_for(&beneath, "Work beneath", &workhorse));
    let park = |id: &OutcomeId| serde_json::from_value::<Command>(serde_json::json!({ "name": "outcome.park", "args": { "outcome": id.as_str() } })).unwrap();
    w.ok(w.member(), park(&parked));

    let (digest, text) = digest_now(&w, &project);
    assert_eq!(ids(&digest), vec![open_item.clone()], "{text}");
    let room = digest.roles.iter().find(|r| r.role == workhorse).unwrap();
    assert_eq!((room.ready, room.actionable), (1, 1), "{text}");
    for item in [&parked_item, &beneath_item] {
        assert!(!text.contains(item.as_str()), "{item}: {text}");
    }
}

/// An outcome's chain counts as open to 31 outcomes deep, each read once
/// for every item under it: work 31 deep is ready, work one deeper is not,
/// whichever is read first; a part parked midway keeps all beneath it back.
#[test]
fn an_outcome_chain_is_open_to_31_deep_and_no_deeper() {
    let mut w = World::new();
    let (project, hive, root, workhorse) = launch(&mut w);
    let mut chain = vec![root.clone()];
    for depth in 2..=32 {
        let part = w.part(&project, chain.last(), &format!("Part {depth}"));
        chain.push(part);
    }
    let (at_31, _) = w.file(World::agent(&hive), held_for(&chain[30], "At 31 deep", &workhorse));
    let (at_32, _) = w.file(World::agent(&hive), held_for(&chain[31], "At 32 deep", &workhorse));
    let (at_2, _) = w.file(World::agent(&hive), held_for(&chain[1], "At 2 deep", &workhorse));
    let (digest, text) = digest_now(&w, &project);
    let kept = ids(&digest);
    assert!(kept.contains(&at_31) && kept.contains(&at_2), "{text}");
    assert!(!kept.contains(&at_32), "past 31 deep: {text}");

    let park = |id: &OutcomeId| serde_json::from_value::<Command>(serde_json::json!({ "name": "outcome.park", "args": { "outcome": id.as_str() } })).unwrap();
    w.ok(w.member(), park(&chain[10]));
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(ids(&digest), vec![at_2], "{text}");
}

/// Each role's actionable count is the placeable ready items held for it
/// as the digest names them: a ledger hold, an undecided overlap and a
/// Hive thread placing it mid-turn each hold one back.
#[test]
fn a_roles_actionable_count_matches_the_placeable_ready_items() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    // Filed by the member: no Hive check-in reserves them (one Hive files
    // is its to place while its turn runs); each item's own worker does,
    // only through its startup grace, waited out below.
    let (a, _) = w.file(w.member(), held_for(&outcome, "Plain one", &workhorse));
    let (b, _) = w.file(w.member(), held_for(&outcome, "Held one", &workhorse));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&b, "the venue first", "the venue is booked")));
    let mut first = held_for(&outcome, "Overlap first", &workhorse);
    first.things = vec![about("tracker.example/issue/9")];
    w.file(w.member(), first);
    let mut second = held_for(&outcome, "Overlap second", &workhorse);
    second.things = vec![about("tracker.example/issue/9")];
    w.file(w.member(), second);
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);

    let parity = |w: &World| {
        let (digest, text) = digest_now(w, &project);
        let room = digest.roles.iter().find(|r| r.role == workhorse).cloned().unwrap();
        let named = digest.ready.iter().filter(|r| r.role.as_deref() == Some("workhorse") && r.actionable()).count();
        assert_eq!(room.actionable as usize, named, "{text}");
        assert_eq!(digest.ready_actionable_count, named, "{text}");
        (room, digest, text)
    };
    let (room, digest, text) = parity(&w);
    assert_eq!(room.ready as usize, digest.ready_count, "{text}");
    assert!(room.actionable < room.ready && room.actionable >= 1, "{text}");
    assert!(digest.ready.iter().any(|r| r.item == a && r.actionable()), "{text}");

    // A Hive thread placing one mid-turn: counted ready in its room, not
    // placeable, and not offered.
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: hive.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: hive.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let (placing, _) = w.file(World::agent(&hive), held_for(&outcome, "Being placed", &workhorse));
    assert_eq!(w.item(&placing).placing, Some(hive.clone()), "the premise");
    let (after, digest, text) = parity(&w);
    assert!(digest.ready.iter().all(|r| r.item != placing), "{text}");
    assert_eq!((after.ready, after.actionable), (room.ready + 1, room.actionable), "{text}");
}

/// `project.check_in_state` pages the ready items: by a role of the
/// project (its id, or its name in any case), the placeable ones alone, an
/// offset and a limit (at most 50); a role of another project, or none,
/// matches nothing. Every other count is the whole digest's.
#[test]
fn the_check_in_state_pages_ready_items_by_role_and_actionable() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let reviewer = project_role_named(&mut w, &project, "Reviewer", Some(2));
    let workhorse_items: Vec<ItemId> = (0..30).map(|i| w.file(World::agent(&hive), held_for(&outcome, &format!("Workhorse {i:02}"), &workhorse)).0).collect();
    let (held, _) = w.file(World::agent(&hive), held_for(&outcome, "Reviewer held", &reviewer));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&held, "the copy first", "the copy is in")));
    let (review, _) = w.file(World::agent(&hive), held_for(&outcome, "Reviewer free", &reviewer));
    let other = w.project("Another launch");
    let theirs = project_role_named(&mut w, &other, "Reviewer two", Some(1));

    let (whole, _) = digest_now(&w, &project);
    assert_eq!(whole.ready.len(), 24, "24 kept at most");
    assert_eq!(whole.ready_count, 32);
    assert!(whole.ready_page.is_none());

    let asked = |role: Option<&str>, actionable_only: bool, limit: Option<u32>, offset: Option<u32>| CheckInStateArgs { project: None, role: role.map(str::to_owned), actionable_only, ready_limit: limit, ready_offset: offset };
    // By id, and by name in any case: the role's items alone.
    for by in [reviewer.as_str(), "reviewer", "REVIEWER"] {
        let (digest, text) = digest_paged(&w, &project, None, asked(Some(by), false, None, None));
        assert_eq!(ids(&digest), vec![review.clone(), held.clone()], "{by}: {text}");
        let page = digest.ready_page.clone().unwrap();
        assert_eq!((page.ready_total_matching, page.ready_offset, page.ready_limit, page.ready_has_more), (2, 0, 24, false), "{by}");
        assert_eq!(digest.ready_count, 32, "every other count is the whole digest's");
        assert_eq!(digest.roles, whole.roles);
        assert_eq!(digest.friction, whole.friction);
        assert!(!section(&text, "Ready, unclaimed, placeable first, roles with room in turn").contains("more"), "{text}");
    }
    let (digest, _) = digest_paged(&w, &project, None, asked(Some("reviewer"), true, None, None));
    assert_eq!(ids(&digest), vec![review.clone()]);
    // Another project's role, or none, is refused, naming the project's
    // own roles alone (never another project's).
    for by in [theirs.as_str(), "Reviewer two", "nobody"] {
        let refused = w.store.check_in_digest_filtered(&project, w.now, None, Some(&pill_record::ReadGate::open()), None, None, &asked(Some(by), false, None, None), true).expect_err(by);
        let said = refused.to_string();
        assert!(said.contains(&format!("no role `{by}` in this project")), "{by}: {said}");
        let own = said.split("its roles: ").nth(1).unwrap_or_else(|| panic!("the roles said: {said}"));
        assert!(own.contains("Reviewer") && own.contains("workhorse"), "the project's own roles: {said}");
        assert!(!own.contains("Reviewer two"), "never another project's role: {said}");
    }
    // A role of the project holding nothing ready: an empty page that
    // says it is filtered, beside every ready item counted.
    let writer = project_role_named(&mut w, &project, "Writer", None);
    let (digest, text) = digest_paged(&w, &project, None, asked(Some(writer.as_str()), false, None, None));
    assert!(digest.ready.is_empty() && digest.ready_count == 32, "{text}");
    assert_eq!(section(&text, "Ready, unclaimed, placeable first, roles with room in turn"), "none [filtered: 0 of 32 ready match; from 0]", "{text}");
    // Paged: the second page of ten, and a limit past 50 held to 50.
    let (digest, text) = digest_paged(&w, &project, None, asked(Some("workhorse"), true, Some(10), Some(10)));
    assert_eq!(ids(&digest), workhorse_items[10..20].to_vec(), "{text}");
    let page = digest.ready_page.clone().unwrap();
    assert_eq!((page.ready_total_matching, page.ready_offset, page.ready_limit, page.ready_has_more), (30, 10, 10, true));
    assert!(section(&text, "Ready, unclaimed, placeable first, roles with room in turn").ends_with("+10 more [filtered: 30 of 32 ready match; from 10]"), "the rest past the page, then the filter: {text}");
    let (digest, _) = digest_paged(&w, &project, None, asked(None, false, Some(500), None));
    assert_eq!(digest.ready.len(), 32);
    assert_eq!(digest.ready_page.unwrap().ready_limit, 50);
    let (digest, _) = digest_paged(&w, &project, None, asked(None, false, None, Some(40)));
    assert!(digest.ready.is_empty());
    assert!(!digest.ready_page.unwrap().ready_has_more);
    // A limit of 0 is held to 1: a page never stays empty with more to come.
    let (digest, _) = digest_paged(&w, &project, None, asked(None, false, Some(0), None));
    assert_eq!(digest.ready.len(), 1);
    let page = digest.ready_page.unwrap();
    assert_eq!((page.ready_limit, page.ready_has_more), (1, true));
    // Asked for nothing past the project, it is the digest itself: no page.
    let (digest, text) = digest_paged(&w, &project, None, CheckInStateArgs::default());
    assert!(digest.ready_page.is_none());
    assert_eq!(ids(&digest), ids(&whole));
    assert_eq!(text, digest_now(&w, &project).1);
}

/// A shared role of the workspace (not a built-in system job's) holding
/// ready work in the project is matched by its id and by its name in any
/// case, and listed when a name is refused; another project's role and
/// the workspace's built-in system roles are never matched nor listed.
#[test]
fn the_check_in_state_matches_a_shared_workspace_role_but_never_a_system_one() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let shared = w.role("Copy desk", |_| {});
    let (copy, _) = w.file(World::agent(&hive), held_for(&outcome, "Copy edit", &shared));
    w.file(World::agent(&hive), held_for(&outcome, "Workhorse work", &workhorse));
    let other = w.project("Another launch");
    let theirs = project_role_named(&mut w, &other, "Reviewer two", Some(1));
    let system: Vec<Role> = w.store.all::<Role>().unwrap().into_iter().filter(|r| r.built_in.is_some()).collect();
    assert!(!system.is_empty(), "the premise: the workspace has its system roles");

    let asked = |role: &str| CheckInStateArgs { role: Some(role.to_owned()), ..CheckInStateArgs::default() };
    for by in [shared.as_str(), "Copy desk", "copy DESK"] {
        let (digest, text) = digest_paged(&w, &project, None, asked(by));
        assert_eq!(ids(&digest), vec![copy.clone()], "{by}: {text}");
        assert_eq!(digest.ready_page.clone().unwrap().ready_total_matching, 1, "{by}");
    }
    let refuse = |by: &str| w.store.check_in_digest_filtered(&project, w.now, None, Some(&pill_record::ReadGate::open()), None, None, &asked(by), true).expect_err(by).to_string();
    let mut asked_for: Vec<String> = vec![theirs.to_string(), "Reviewer two".into()];
    for role in &system {
        asked_for.push(role.id.to_string());
        asked_for.push(role.name.clone());
    }
    for by in &asked_for {
        let said = refuse(by);
        assert!(said.contains(&format!("no role `{by}` in this project")), "{by}: {said}");
        let listed = said.split("its roles: ").nth(1).unwrap_or_else(|| panic!("the roles said: {said}"));
        let listed: Vec<&str> = listed.split(", ").collect();
        assert!(listed.contains(&"Copy desk") && listed.contains(&"workhorse"), "the shared and own roles: {said}");
        assert!(!listed.contains(&"Reviewer two"), "never another project's role: {said}");
        for role in &system {
            assert!(!listed.contains(&role.name.as_str()), "never a system role ({}): {said}", role.name);
        }
    }
}

/// A blank role (empty or only whitespace) asks for no role: alone it is
/// the plain digest, no page beside it; with `actionable_only` it pages
/// by that alone. A role is matched by its name however its spaces run,
/// and one naming no role is still refused.
#[test]
fn the_check_in_state_takes_a_blank_role_as_none_and_matches_names_by_their_words() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let lead = project_role_named(&mut w, &project, "Review   Lead", None);
    let (reviewed, _) = w.file(World::agent(&hive), held_for(&outcome, "Review the copy", &lead));
    let (free, _) = w.file(World::agent(&hive), held_for(&outcome, "Workhorse free", &workhorse));
    let (held, _) = w.file(World::agent(&hive), held_for(&outcome, "Workhorse held", &workhorse));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(hold(&held, "the copy first", "the copy is in")));

    let (whole, whole_text) = digest_now(&w, &project);
    assert!(whole.ready_page.is_none());
    for blank in ["", "  \t "] {
        let (digest, text) = digest_paged(&w, &project, None, CheckInStateArgs { role: Some(blank.into()), ..CheckInStateArgs::default() });
        assert!(digest.ready_page.is_none(), "{blank:?} alone is the plain digest: {text}");
        assert_eq!(text, whole_text, "{blank:?}");
        let (digest, text) = digest_paged(&w, &project, None, CheckInStateArgs { role: Some(blank.into()), actionable_only: true, ..CheckInStateArgs::default() });
        let mut placeable = ids(&digest);
        placeable.sort();
        let mut expected = vec![reviewed.clone(), free.clone()];
        expected.sort();
        assert_eq!(placeable, expected, "{blank:?} with actionable_only: {text}");
        assert_eq!(digest.ready_page.unwrap().ready_total_matching, 2, "{blank:?}");
    }
    for by in ["Review Lead", "review lead", "Review   Lead", " review\tLEAD "] {
        let (digest, text) = digest_paged(&w, &project, None, CheckInStateArgs { role: Some(by.into()), ..CheckInStateArgs::default() });
        assert_eq!(ids(&digest), vec![reviewed.clone()], "{by:?}: {text}");
    }
    let said = w
        .store
        .check_in_digest_filtered(&project, w.now, None, Some(&pill_record::ReadGate::open()), None, None, &CheckInStateArgs { role: Some("Review Leads".into()), ..CheckInStateArgs::default() }, true)
        .expect_err("no such role")
        .to_string();
    assert!(said.contains("no role `Review Leads` in this project; its roles: "), "{said}");
    assert!(said.contains("Review Lead") && said.contains("workhorse"), "{said}");
}

/// A page of ready items is held to what the digest sees: an item owed by
/// a thread the caller does not see is neither on the page nor counted
/// among those that match.
#[test]
fn a_paged_check_in_state_never_shows_or_counts_an_unseen_item() {
    use pill_proto::reads::CheckInStateArgs;
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "A worker");
    let (seen, _) = w.file(World::agent(&hive), held_for(&outcome, "Seen work", &workhorse));
    let mut file = held_for(&outcome, "Unseen work", &workhorse);
    file.outcome = None;
    file.thread = Some(worker.clone());
    let (unseen, _) = w.file(w.member(), file);
    assert_eq!(w.item(&unseen).thread.as_ref(), Some(&worker), "the premise");
    // Past the startup grace of the items' own Hive workers (filing one
    // opened or told one, `hub::Placers::being_placed`): Hive's to place.
    w.pass(EVENT_COALESCE_MS);
    let all = CheckInStateArgs { role: Some("workhorse".into()), ready_limit: Some(50), ..CheckInStateArgs::default() };

    let (digest, _) = digest_paged(&w, &project, None, all.clone());
    assert_eq!(digest.ready_page.unwrap().ready_total_matching, 2);
    let not_worker = |thread: &ThreadId| thread != &worker;
    let (digest, text) = digest_paged(&w, &project, Some(&not_worker), all);
    assert_eq!(ids(&digest), vec![seen], "{text}");
    assert_eq!(digest.ready_page.clone().unwrap().ready_total_matching, 1);
    assert!(!text.contains(unseen.as_str()) && !text.contains("Unseen work"), "{text}");
    assert_eq!(digest.roles.iter().find(|r| r.role == workhorse).unwrap().ready, 1, "{text}");
}

/// A hold's `release_item` is told as it stands on the `Held` line, only
/// when the digest sees it: still to come (`releases on`), closed (the hold
/// ends as the next check-in opens) or dropped (it never ends the hold). A
/// close the project's work did not see (behind a sealed wall then) ends
/// the hold once it is seen, as the next check-in opens; one still behind
/// the wall, or a drop, ends nothing, and neither is told.
#[test]
fn a_release_items_state_is_told_and_a_closed_one_ends_its_hold_at_the_next_check_in() {
    let mut w = World::new();
    let (project, _hive, outcome, workhorse) = launch(&mut w);
    // Discussions owe two of the release items, so they may be walled.
    let print = w.discussion(&project, "Print run");
    let legal = w.discussion(&project, "Legal review");
    let owed = |w: &mut World, by: &ThreadId, title: &str| -> ItemId {
        let mut file = item_under(&outcome, title);
        file.outcome = None;
        file.thread = Some(by.clone());
        w.file(w.member(), file).0
    };
    let (to_come, _) = w.file(w.member(), item_under(&outcome, "Book the venue"));
    let (dropped, _) = w.file(w.member(), item_under(&outcome, "Hire a band"));
    let walled = owed(&mut w, &print, "Order the paper stock");
    let sealed = owed(&mut w, &legal, "Clear the trademark");
    let mut held = Vec::new();
    for (title, release) in [("Print the invites", &to_come), ("Rehearse", &dropped), ("Print the kit", &walled), ("Publish the kit", &sealed)] {
        let (item, _) = w.file(w.member(), held_for(&outcome, title, &workhorse));
        w.ok(
            w.member(),
            Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger {
                project: Some(project.clone()),
                upsert_holds: Some(vec![CheckInHoldInput { item: item.clone(), reason: format!("{title} waits"), recheck_condition: "its release item closes".into(), release_item: Some(release.clone()), remaining_check_ins: (), updated_at: () }]),
                ..Default::default()
            }),
        );
        held.push(item);
    }
    let [on_to_come, on_dropped, on_walled, on_sealed] = <[ItemId; 4]>::try_from(held).unwrap();

    // Two of them walled, then closed there: the close ends no hold.
    let vault = w.project("Vault");
    for thread in [&print, &legal] {
        w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: thread.clone(), project: Some(vault.clone()) }));
    }
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Sealed".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    w.close(&walled, "Ordered");
    w.close(&sealed, "Cleared");
    w.ok(w.member(), Command::ItemDrop(ItemNote { retention_sources: Default::default(), item: dropped.clone(), note: "No band this year".into() }));
    assert_eq!(project_row(&w, &project).check_in_ledger.holds.len(), 4, "the premise: no close or drop ended a hold");

    let (digest, text) = digest_now(&w, &project);
    let line = section(&text, "Held");
    assert!(line.contains(&format!("; releases on `{to_come}`")), "{line}");
    assert!(line.contains(&format!(" [release item `{dropped}` dropped]")), "{line}");
    let json = serde_json::to_string(&digest).unwrap();
    for unseen in [&walled, &sealed] {
        assert!(!text.contains(unseen.as_str()) && !json.contains(unseen.as_str()), "{unseen} is told: {text}");
    }
    assert!(!json.contains("release_item_states"), "not on the wire: {json}");

    // The paper stock's thread back in the open: its close is seen, and
    // told as releasing the hold.
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: print.clone(), project: Some(project.clone()) }));
    let (_, text) = digest_now(&w, &project);
    let line = section(&text, "Held");
    assert!(line.contains(&format!(" [RELEASED: `{walled}` closed]")), "{line}");
    assert!(!text.contains(sealed.as_str()), "{text}");

    // The next check-in ends that hold, and only that one.
    let (_, told) = scheduled(&mut w, &project);
    let row = project_row(&w, &project);
    assert_eq!(row.check_in_ledger.holds.iter().map(|h| h.item.clone()).collect::<Vec<_>>(), [on_to_come.clone(), on_dropped.clone(), on_sealed.clone()]);
    assert_eq!(row.check_in_ledger.holds.iter().find(|h| h.item == on_sealed).and_then(|h| h.release_item.clone()), Some(sealed.clone()), "the row keeps the walled one");
    let line = section(&told, "Held");
    assert!(!line.contains(on_walled.as_str()) && !line.contains(walled.as_str()), "{line}");
    assert!(!told.contains(sealed.as_str()), "{told}");
    // Its item is offered again, held no more: shown by this check-in as
    // ready (the hold's own `check_in_shown` mark was let go as it ended:
    // `check_in::release_prune_tests`).
    let ready = section(&told, "Ready, unclaimed, placeable first, roles with room in turn");
    let entry = ready.split("; ").find(|e| e.contains(on_walled.as_str())).unwrap_or_else(|| panic!("{on_walled} is offered: {ready}"));
    assert!(!entry.contains("[HELD"), "{entry}");
    assert!(row.check_in_shown.contains(&on_walled), "shown by this check-in as ready: {:?}", row.check_in_shown);
}

/// A ledger call naming no field would change nothing: refused, naming
/// every field it could name, with nothing recorded. Who may keep the
/// ledger, and which projects a caller is kept from, are settled first, so
/// a stranger or a sealed project's outsider is refused just as it would
/// be with a field named. `[]` names a field (it clears it), and a call
/// naming `efficiency_marks` alone is a call.
#[test]
fn a_ledger_call_naming_no_field_is_refused_after_who_may_keep_it() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let marks = |w: &World| w.store.events_of_kinds(&RowRef::new(RowKind::Project, project.as_str()), &[EventKind::ProjectCheckInLedgerSet]).unwrap().len();
    let commit = |project: Option<&ProjectId>| ProjectSetCheckInLedger { commitments: Some(vec!["Ship it".into()]), ..ledger(project) };

    for (who, named) in [(World::agent(&hive), None), (World::agent(&hive), Some(&project)), (w.member(), Some(&project))] {
        let (rev, set) = (w.store.revision(), marks(&w));
        let refused = w.refused(who, Command::ProjectSetCheckInLedger(ledger(named)));
        let Rejected::Invalid { reason } = &refused else { panic!("{refused:?}") };
        for field in ["upsert_holds", "remove_holds", "commitments", "pending_asks", "efficiency_marks"] {
            assert!(reason.contains(&format!("`{field}`")), "{field} named: {reason}");
        }
        assert_eq!(w.store.revision(), rev, "nothing recorded");
        assert_eq!(marks(&w), set, "no ledger event");
    }
    assert!(project_row(&w, &project).check_in_ledger.is_empty(), "the ledger as it was");

    // Refused as a call naming a field would be: a worker, another
    // project's Hive, an outsider to a sealed project, a project that is
    // not.
    let worker = w.thread_in(&project, &workhorse, "A worker");
    let other = w.project("Autumn launch");
    let other_hive = w.hive(&other);
    let vault = w.project("Client A");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    let vault_hive = w.hive(&vault);
    let ghost: ProjectId = "prj_01JD0000000000000000000000".parse().unwrap();
    for (who, named, what) in [
        (World::agent(&worker), None, "a worker of the project"),
        (World::agent(&worker), Some(&project), "a worker naming the project"),
        (World::agent(&other_hive), Some(&project), "another project's Hive"),
        (World::agent(&other_hive), Some(&vault), "an outsider to a sealed project"),
        (World::agent(&vault_hive), Some(&project), "a sealed project's Hive naming another"),
        (World::agent(&hive), Some(&ghost), "a project that is not"),
        (w.member(), Some(&ghost), "the member naming a project that is not"),
    ] {
        let rev = w.store.revision();
        let empty = w.refused(who.clone(), Command::ProjectSetCheckInLedger(ledger(named)));
        let named_field = w.refused(who, Command::ProjectSetCheckInLedger(commit(named)));
        assert!(matches!(empty, Rejected::NotAllowed { .. } | Rejected::NotFound { .. }), "{what}: {empty:?}");
        assert_eq!(empty, named_field, "{what}: refused alike");
        assert_eq!(w.store.revision(), rev, "{what}: nothing recorded");
    }

    // `[]` names a field: every one clears, by the Hive and the member.
    w.file(World::agent(&hive), held_for(&outcome, "Write the copy", &workhorse));
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(commit(None)));
    assert_eq!(project_row(&w, &project).check_in_ledger.commitments, ["Ship it"]);
    let cleared = ProjectSetCheckInLedger {
        upsert_holds: Some(Vec::new()),
        remove_holds: Some(Vec::new()),
        commitments: Some(Vec::new()),
        pending_asks: Some(Vec::new()),
        efficiency_marks: Some(Vec::new()),
        ..ledger(None)
    };
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(cleared));
    assert!(project_row(&w, &project).check_in_ledger.commitments.is_empty());
    w.ok(w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { commitments: Some(Vec::new()), ..ledger(Some(&project)) }));

    // `efficiency_marks` alone is a call; `[]` of it alone clears them.
    let mark = CheckInEfficiencyMarkInput { key: "review.queue".into(), status: CheckInEfficiencyStatus::Applied, note: "one reviewer per three".into(), expires_at: (), updated_at: () };
    let set = marks(&w);
    w.ok(World::agent(&hive), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { efficiency_marks: Some(vec![mark]), ..ledger(None) }));
    assert_eq!(project_row(&w, &project).check_in_ledger.efficiency_marks.len(), 1);
    assert!(marks(&w) > set, "a ledger event");
    w.ok(w.member(), Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { efficiency_marks: Some(Vec::new()), ..ledger(Some(&project)) }));
    assert!(project_row(&w, &project).check_in_ledger.efficiency_marks.is_empty());
}

// ------------------------------------------------------- asks to refresh

/// The asks the digest names as due a refresh now, its row and its words
/// agreeing; none, and not a byte of either.
fn to_refresh(w: &World, project: &ProjectId) -> Vec<AskId> {
    let (digest, text) = digest_now(w, project);
    let named: Vec<AskId> = digest.asks_to_refresh.iter().map(|a| a.ask.clone()).collect();
    let line = text.lines().find_map(|l| l.strip_prefix(&format!("  {ASKS_TO_REFRESH_LABEL}: ")));
    match line {
        Some(line) => assert!(!named.is_empty() && named.iter().all(|ask| line.contains(ask.as_str())), "{text}"),
        None => {
            assert!(named.is_empty() && !text.contains("Asks to refresh"), "{text}");
            let state = serde_json::to_value(&digest).unwrap();
            assert!(state.get("asks_to_refresh").is_none() && state.get("asks_to_refresh_count").is_none(), "{state}");
        }
    }
    named
}

/// An ask the owner answered a part of is fresh from that answer.
#[test]
fn an_owners_answer_to_one_part_puts_off_an_asks_refresh() {
    let mut w = World::new();
    let (project, hive, ..) = launch(&mut w);
    let part = |id: &str| {
        let mut part = PartKind::Approve.example();
        part["id"] = id.into();
        part
    };
    let raise = serde_json::json!({ "name": "ask.raise", "args": { "thread": hive, "title": "May we print and ship?", "parts": [part("p1"), part("p2")], "context": "A thread asks so its work can go on: this ask is a test fixture." } });
    let ask: AskId = made(&w.ok(World::agent(&hive), serde_json::from_value(raise).unwrap()));
    let began = w.now;
    w.now = began + 11 * HOUR;
    w.ok(w.member(), yes(&ask));
    assert_eq!(w.ask(&ask).state, AskState::Open, "the premise: a part is still to answer");
    w.now = began + ASK_REFRESH_AGE_MS;
    assert!(to_refresh(&w, &project).is_empty(), "answered in part an hour ago");
    w.now = began + 11 * HOUR + ASK_REFRESH_AGE_MS - 1;
    assert!(to_refresh(&w, &project).is_empty(), "a moment before");
    w.now += 1;
    assert_eq!(to_refresh(&w, &project), [ask]);
}

/// A held ask (its project paused) is asked of nobody: never due. Released,
/// it reaches the owner anew, and is due 12 hours on.
#[test]
fn a_held_ask_is_never_due_a_refresh() {
    let mut w = World::new();
    let (project, hive, ..) = launch(&mut w);
    let ask = raise(&mut w, &hive, "May we print?");
    w.pass(ASK_REFRESH_AGE_MS);
    assert_eq!(to_refresh(&w, &project), std::slice::from_ref(&ask), "the premise");
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: project.clone(), reason: "On hold".into(), keep: Keep::default() }));
    assert!(w.ask(&ask).held.is_some(), "the premise: held");
    assert!(to_refresh(&w, &project).is_empty());
    w.ok(w.member(), Command::ProjectResume(OnProject { project: project.clone() }));
    assert!(w.ask(&ask).held.is_none() && to_refresh(&w, &project).is_empty(), "just released");
    w.pass(ASK_REFRESH_AGE_MS);
    assert_eq!(to_refresh(&w, &project), [ask]);
}

/// An ask to the owner is due a refresh 12 hours after it was raised,
/// changed (`ask.update`) or reached the owner (`ask.escalate`), whichever
/// was last; one still Hive's to answer never is.
#[test]
fn an_ask_is_due_a_refresh_twelve_hours_after_it_was_last_fresh() {
    let mut w = World::new();
    let (project, hive, outcome, workhorse) = launch(&mut w);
    let worker = w.thread_in(&project, &workhorse, "Kit proofs");
    let sign = w.file(World::agent(&hive), for_owner(&w, &outcome, "Sign the print order")).0;
    let began = w.now;
    let changed = raise(&mut w, &hive, "May we print?");
    let to_hive = raise_on(&mut w, &worker, &sign, "Who signs the print order?");
    assert!(w.ask(&to_hive).for_hive.is_some(), "the premise: raised to Hive");
    w.pass(MINUTE);
    let plain = raise(&mut w, &hive, "May we ship?");

    w.now = began + 11 * HOUR;
    let update = AskUpdate { retention_sources: Default::default(), kept_media: Vec::new(), ask: changed.clone(), reason: "The printer moved.".into(), title: Some("May we print in Riga?".into()), brief: None, blocks: None, add_parts: Vec::new(), replace_parts: Vec::new(), remove_parts: Vec::new() };
    w.ok(World::agent(&hive), Command::AskUpdate(update));
    w.now = began + MINUTE + ASK_REFRESH_AGE_MS - 1;
    assert!(to_refresh(&w, &project).is_empty(), "a moment before");
    w.now += 1;
    assert_eq!(to_refresh(&w, &project), std::slice::from_ref(&plain), "one changed an hour ago is fresh, one Hive's is not the owner's");

    // Passed on to the owner at 20 hours: fresh to them then.
    w.now = began + 20 * HOUR;
    w.ok(World::agent(&hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: to_hive.clone(), to: None, note: "Only the owner signs.".into() }));
    assert_eq!(w.ask(&to_hive).surfaced_at, Some(w.now), "the premise");
    w.now = began + 11 * HOUR + ASK_REFRESH_AGE_MS;
    assert_eq!(to_refresh(&w, &project), [plain.clone(), changed.clone()], "the longest unrefreshed first");
    w.now = began + 20 * HOUR + ASK_REFRESH_AGE_MS;
    assert_eq!(to_refresh(&w, &project), [plain, changed, to_hive]);
}

/// Only asks a thread of the project raised are named: not one the member
/// raised (for a thread of it or none), one a thread of another project
/// raised about this one's item, a harness's own request, nor the hub's for
/// a payment provider. One the record raised for a thread's command (an
/// outcome proposed) is: Hive may withdraw it.
#[test]
fn an_ask_the_projects_hive_may_not_change_is_never_due_a_refresh() {
    let mut w = World::new();
    let (project, hive, outcome, _) = launch(&mut w);
    let item = w.file(World::agent(&hive), for_owner(&w, &outcome, "Sign the print order")).0;
    let other = w.project("Autumn fair");
    let theirs = w.hive(&other);
    let approve = || {
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        part
    };
    let member = w.member();
    let members = raise_as(&mut w, member.clone(), None, Some(&item), "Sign it today?", approve());
    let for_thread = raise_as(&mut w, member, Some(&hive), None, "Use the blue paper?", approve());
    let spend = serde_json::json!({
        "kind": "spend", "id": "p1", "vendor": "Example Shop", "item": "Order 42", "amount": 2500, "currency": "USD", "how_often": "once",
        "approval_url": "https://app.link.com/approve/lsrq_001", "spend_request_id": "lsrq_001", "integration_id": "stripe-link",
        "profile": "Personal", "profile_id": "ipf_01ARZ3NDEKTSV4RRFFQ69G5FA1", "payment_method": "Visa 4242", "approval_status": "pending_approval"
    });
    let provider = raise_as(&mut w, Actor::Hub, Some(&hive), None, "Approve 25.00 USD to Example Shop", spend);
    let elsewhere = raise_as(&mut w, World::agent(&theirs), Some(&theirs), Some(&item), "May the fair use the kit?", approve());
    // Raised to this project's Hive, as its item's; passed on to the owner.
    w.ok(World::agent(&hive), Command::AskEscalate(AskEscalate { retention_sources: Default::default(), ask: elsewhere.clone(), to: None, note: "Only the owner lends it.".into() }));
    let harness = raise_as(&mut w, Actor::Hub, Some(&hive), None, "Run the command?", approve());
    let ours = raise(&mut w, &hive, "May we print?");
    let proposed: AskId = made(&w.ok(World::agent(&hive), Command::OutcomePropose(OutcomePropose { id: None, title: "Posters are up".into(), statement: "Every poster is on a wall.".into() })));
    for ask in [&members, &for_thread, &provider, &elsewhere, &harness, &ours, &proposed] {
        assert_eq!(w.ask(ask).project.as_ref(), Some(&project), "the premise: filed under the project");
        assert!(w.ask(ask).for_hive.is_none(), "the premise: the owner's: {}", w.ask(ask).title);
    }
    assert_eq!(w.ask(&harness).from, AskFrom::Harness, "the premise");
    assert!(w.ask(&provider).from == AskFrom::Pill && w.ask(&provider).thread.as_ref() == Some(&hive), "the premise: Pill's, for a thread of the project");
    assert!(w.ask(&for_thread).thread.as_ref() == Some(&hive), "the premise");
    assert!(w.ask(&proposed).record_raised, "the premise");
    w.pass(ASK_REFRESH_AGE_MS);
    let (digest, text) = digest_now(&w, &project);
    assert_eq!(digest.member_asks_count, 7, "the premise: all seven are said open: {text}");
    let named = to_refresh(&w, &project);
    assert!(named.len() == 2 && named.contains(&ours) && named.contains(&proposed), "{named:?}: {text}");
}

/// `ask`'s title changed (`ask.update`).
fn retitle(ask: &AskId, title: &str) -> Command {
    Command::AskUpdate(AskUpdate { retention_sources: Default::default(), kept_media: Vec::new(), ask: ask.clone(), reason: "The facts moved.".into(), title: Some(title.into()), brief: None, blocks: None, add_parts: Vec::new(), replace_parts: Vec::new(), remove_parts: Vec::new() })
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw { ask: ask.clone(), note: "No longer needed.".into(), kept_files: Vec::new(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), retention_sources: Default::default() })
}

/// A thread's draft split back out of a merged `To send` ask is that
/// thread's ask still, whoever split it: due a refresh 12 hours after the
/// split, and changed by its thread or its project's Hive. So is one another
/// thread raised in its name. The member's own, raised for the very same
/// thread, stays the member's: never named, never an agent's to change.
#[test]
fn a_threads_draft_split_out_is_due_a_refresh_and_the_members_is_not() {
    let mut w = World::new();
    let (project, hive, ..) = launch(&mut w);
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&project, &press, "The announcement");
    let billing = w.thread_in(&project, &press, "The invoice");
    let mut helper = new_thread(Some(&project), "The receipt");
    helper.role = Some(press.clone());
    helper.parent = Some(ThreadParent { thread: billing.clone(), parent_as: ParentAs::Helper });
    let helper: ThreadId = made(&w.ok(World::agent(&billing), Command::ThreadCreate(helper)));
    let to_dana = || draft("Dana Reyes", None);

    let first = raise_as(&mut w, World::agent(&writer), Some(&writer), None, "Tell Dana the date", to_dana());
    w.pass(MINUTE);
    let me = w.member();
    for (actor, thread) in [(World::agent(&billing), &billing), (me.clone(), &billing), (World::agent(&billing), &helper)] {
        assert_eq!(raise_as(&mut w, actor, Some(thread), None, "Write to Dana", to_dana()), first, "the premise: merged");
    }
    let merged = w.ask(&first).merged;
    assert_eq!(merged.iter().map(|m| (m.thread.as_ref(), m.by_thread)).collect::<Vec<_>>(), [(Some(&writer), true), (Some(&billing), true), (Some(&billing), false), (Some(&helper), true)]);

    w.pass(HOUR);
    let split = w.ok(me.clone(), Command::AskSplit(AskSplit { ask: first.clone(), part: None }));
    let Output::Split { asks } = &split.output else { panic!("{:?}", split.output) };
    let [theirs, members, named_for] = &asks[..] else { panic!("{asks:?}") };
    for (ask, by) in [(theirs, World::agent(&billing)), (members, me.clone()), (named_for, World::agent(&helper))] {
        assert_eq!(w.ask(ask).raised, Stamp { by, at: w.now }, "raised as it was split out");
        assert_eq!(w.ask(ask).project.as_ref(), Some(&project), "the premise: the project's");
    }
    let by_me = |kind| events_of(&split.events, kind).iter().all(|e| e.actor == me);
    assert!(by_me(EventKind::AskSplit) && by_me(EventKind::AskRaised), "the history says who split it");

    w.pass(ASK_REFRESH_AGE_MS - 1);
    assert_eq!(to_refresh(&w, &project), std::slice::from_ref(&first), "last fresh as the last draft joined it");
    w.now += 1;
    let named = to_refresh(&w, &project);
    assert!(named.len() == 3 && [&first, theirs, named_for].iter().all(|ask| named.contains(ask)), "{named:?}");

    // What the digest names, its thread and Hive may change, and then it is fresh.
    w.ok(World::agent(&billing), retitle(theirs, "Send Dana the March invoice"));
    w.ok(World::agent(&hive), retitle(named_for, "Send Dana the March receipt"));
    assert_eq!(to_refresh(&w, &project), [first]);
    for agent in [&billing, &hive] {
        assert!(matches!(w.refused(World::agent(agent), retitle(members, "Mine now")), Rejected::NotAllowed { .. }), "the member's own");
    }
}

/// A draft the member raised first stays his when an agent's joins it, and
/// the agent's is the agent's once split out: each by who raised it, not by
/// who raised the ask they shared.
#[test]
fn an_agents_draft_split_from_the_members_ask_is_still_the_agents() {
    let mut w = World::new();
    let (project, ..) = launch(&mut w);
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&project, &press, "The announcement");
    let me = w.member();
    let first = raise_as(&mut w, me.clone(), Some(&writer), None, "Tell Dana the date", draft("Dana Reyes", None));
    w.pass(MINUTE);
    assert_eq!(raise_as(&mut w, World::agent(&writer), Some(&writer), None, "Tell Dana the hall", draft("Dana Reyes", None)), first, "the premise: merged");
    assert_eq!(w.ask(&first).merged.iter().map(|m| m.by_thread).collect::<Vec<_>>(), [false, true]);
    let split = w.ok(me.clone(), Command::AskSplit(AskSplit { ask: first.clone(), part: None }));
    let Output::Split { asks } = &split.output else { panic!("{:?}", split.output) };
    assert_eq!((w.ask(&first).raised.by, w.ask(&asks[0]).raised.by), (me, World::agent(&writer)));
    w.pass(ASK_REFRESH_AGE_MS);
    assert_eq!(to_refresh(&w, &project), asks[..]);
}

/// Split by the owner's assistant for him, each draft is whose it was all
/// the same: the agent's is named to refresh and an agent's to change; the
/// member's is his, never the assistant thread's, so it is neither. The
/// history says the assistant split them.
#[test]
fn drafts_the_owners_assistant_splits_stay_the_agents_and_the_members() {
    let mut w = World::new();
    let (project, hive, ..) = launch(&mut w);
    let assistant = owners_assistant(&mut w);
    let press = w.role("press", |role| role.drafts_outward = true);
    let writer = w.thread_in(&project, &press, "The announcement");
    let billing = w.thread_in(&project, &press, "The invoice");
    let me = w.member();
    let to_dana = || draft("Dana Reyes", None);
    let first = raise_as(&mut w, World::agent(&writer), Some(&writer), None, "Tell Dana the date", to_dana());
    w.pass(MINUTE);
    for actor in [World::agent(&billing), me.clone()] {
        assert_eq!(raise_as(&mut w, actor, Some(&billing), None, "Write to Dana", to_dana()), first, "the premise: merged");
    }
    assert_eq!(w.ask(&first).merged.iter().map(|m| m.by_thread).collect::<Vec<_>>(), [true, true, false], "the premise");

    let split = w.ok(World::agent(&assistant), Command::AskSplit(AskSplit { ask: first.clone(), part: None }));
    let Output::Split { asks } = &split.output else { panic!("{:?}", split.output) };
    let [agents, members] = &asks[..] else { panic!("{asks:?}") };
    assert_eq!(w.ask(agents).raised, Stamp { by: World::agent(&billing), at: w.now });
    assert_eq!(w.ask(members).raised, Stamp { by: me, at: w.now }, "the member's, never his assistant thread's");
    for (kind, count) in [(EventKind::AskSplit, 1), (EventKind::AskRaised, 2)] {
        let said = events_of(&split.events, kind);
        assert!(said.len() == count && said.iter().all(|e| e.actor == World::agent(&assistant)), "the history says who split it: {said:?}");
    }

    w.pass(ASK_REFRESH_AGE_MS);
    let named = to_refresh(&w, &project);
    assert!(named.len() == 2 && named.contains(&first) && named.contains(agents), "{named:?}");
    for agent in [&billing, &hive] {
        assert!(matches!(w.refused(World::agent(agent), retitle(members, "Mine now")), Rejected::NotAllowed { .. }), "the member's own");
        w.ok(World::agent(agent), retitle(agents, &format!("Send Dana the invoice, says {agent}")));
    }
    assert_eq!(to_refresh(&w, &project), [first]);
}

/// An ask to share a card, and one changed as often as an ask may be, are
/// named to refresh all the same: `ask.update` refuses both, but Hive still
/// leaves or withdraws them, so neither sits stale unseen.
#[test]
fn an_ask_past_changing_is_still_named_to_be_left_or_withdrawn() {
    let mut w = World::new();
    let (project, hive, ..) = launch(&mut w);
    let mut share = PartKind::Choice.example();
    share["id"] = pill_proto::cards::APPROVAL_PART.into();
    let card = raise_as(&mut w, World::agent(&hive), Some(&hive), None, "Share the launch card?", share);
    let worn = raise(&mut w, &hive, "May we print?");
    for n in 0..ASK_UPDATES_MOST {
        w.ok(World::agent(&hive), retitle(&worn, &format!("May we print {n} posters?")));
    }
    assert_eq!(w.ask(&worn).updates.len(), ASK_UPDATES_MOST, "the premise");
    assert!(to_refresh(&w, &project).is_empty(), "fresh");

    w.pass(ASK_REFRESH_AGE_MS);
    let named = to_refresh(&w, &project);
    assert!(named.len() == 2 && named.contains(&card) && named.contains(&worn), "{named:?}");
    let refused = w.refused(World::agent(&hive), retitle(&card, "Share it now?"));
    assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.contains("share a card")), "{refused:?}");
    let refused = w.refused(World::agent(&hive), retitle(&worn, "Once more?"));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("withdraw it and raise a new one")), "{refused:?}");
    assert_eq!(to_refresh(&w, &project).len(), 2, "a change refused freshens nothing");

    w.ok(World::agent(&hive), withdraw(&card));
    assert_eq!(to_refresh(&w, &project), std::slice::from_ref(&worn));
    w.ok(World::agent(&hive), withdraw(&worn));
    assert!(to_refresh(&w, &project).is_empty());
}
