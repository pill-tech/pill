//! Hive check-in self-optimization: the efficiency marks Hive keeps in its
//! ledger (a bottleneck being diagnosed, proposed, applied, or declined by
//! the owner) so a fresh check-in never diagnoses one twice nor raises a
//! declined idea again, and the friction the digest counts on its own. A
//! healthy project's digest says neither: not a byte longer.
//!
//! And what a check-in costs the record's writer: a digest prepared beside
//! it says what one counted on it would, opens once, only while all it was
//! counted from stands; one that cannot be prepared opens without its
//! digest, never counted on the writer; and one tick weighs a few projects
//! at most, each in its turn.
//!
//! Run with `cargo nextest run -p pill-record --test check_in check_in_efficiency::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInRetention, RecordStore, SqliteStore, ASKS_TO_REFRESH_LABEL, CHECK_IN, EVENT_COALESCE_MS, CHECK_IN_LINE, DIGEST_HEAD, DIGEST_MOST_BYTES, TOLD};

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

/// The schedule's next check-in comes due: its thread and its digest.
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
    assert!(digest.lines().skip(1).all(|l| l.starts_with("  ") && !l.starts_with("- ")), "{digest}");
    assert!(digest.len() <= DIGEST_MOST_BYTES, "{} bytes", digest.len());
    (thread.id, digest.to_owned())
}

/// The digest's line of one section, its label taken off.
fn section<'a>(digest: &'a str, label: &str) -> &'a str {
    digest.lines().find_map(|l| l.strip_prefix(&format!("  {label}: "))).unwrap_or_else(|| panic!("no `{label}` in {digest}"))
}

fn project_row(w: &World, project: &ProjectId) -> Project {
    w.store.find::<Project>(project.as_str()).unwrap().unwrap()
}

/// A launch project with an unlimited workhorse, its Hive and one item
/// held for Hive, so its check-ins keep coming.
fn launch(w: &mut World) -> (ProjectId, ThreadId) {
    let (project, hive, _) = launch_with_role(w);
    (project, hive)
}

fn launch_with_role(w: &mut World) -> (ProjectId, ThreadId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    let mut file = item_under(&outcome, "Print the kit");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    w.file(World::agent(&hive), file);
    (project, hive, workhorse)
}

fn mark(key: &str, status: CheckInEfficiencyStatus, note: &str) -> CheckInEfficiencyMarkInput {
    CheckInEfficiencyMarkInput { key: key.into(), status, note: note.into(), expires_at: (), updated_at: () }
}

fn marks(project: Option<&ProjectId>, marks: Vec<CheckInEfficiencyMarkInput>) -> Command {
    Command::ProjectSetCheckInLedger(ProjectSetCheckInLedger { project: project.cloned(), efficiency_marks: Some(marks), ..Default::default() })
}

fn kept(w: &World, project: &ProjectId) -> Vec<(String, CheckInEfficiencyStatus, Option<Millis>)> {
    project_row(w, project).check_in_ledger.efficiency_marks.into_iter().map(|m| (m.key, m.status, m.expires_at)).collect()
}

fn keys(w: &World, project: &ProjectId) -> Vec<String> {
    kept(w, project).into_iter().map(|(key, ..)| key).collect()
}

/// The next scheduled check-in opens at `at` (its schedule passes ten
/// minutes first).
fn scheduled_at(w: &mut World, project: &ProjectId, at: Millis) -> String {
    w.pass(at - 10 * MINUTE - w.now);
    let (_, digest) = scheduled(w, project);
    assert_eq!(w.now, at);
    digest
}

/// A healthy project's digest names no friction and no efficiency marks:
/// neither line is there at all.
#[test]
fn check_in_digest_says_no_friction_and_no_marks_when_healthy() {
    let mut w = World::new();
    let (project, _) = launch(&mut w);
    for _ in 0..3 {
        let (_, digest) = scheduled(&mut w, &project);
        assert!(!digest.contains("Friction") && !digest.contains("Efficiency marks"), "{digest}");
    }
}

/// Investigating, proposed and applied marks last a day, three days and a
/// week, however many check-ins pass (ten in under two hours take none of
/// it), then go as the first check-in at or past that time opens; a
/// declined one never expires (30+ days). Active marks are said first with
/// their time left, declined ones by key alone.
#[test]
fn check_in_marks_last_their_time_and_a_declined_idea_never_expires() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let t0 = w.now;
    w.ok(
        World::agent(&hive),
        marks(
            None,
            vec![
                mark("skip-review", Declined, "the owner keeps every review"),
                mark("sandbox/queue-wait", Investigating, "jobs wait 40m for a sandbox"),
                mark("review.batching", Proposed, ""),
                mark("lane-split", Applied, "the hot lane is split"),
            ],
        ),
    );
    assert_eq!(
        kept(&w, &project),
        [
            ("skip-review".to_owned(), Declined, None),
            ("sandbox/queue-wait".to_owned(), Investigating, Some(t0 + DAY)),
            ("review.batching".to_owned(), Proposed, Some(t0 + 3 * DAY)),
            ("lane-split".to_owned(), Applied, Some(t0 + 7 * DAY)),
        ]
    );
    let (_, digest) = scheduled(&mut w, &project);
    assert_eq!(
        section(&digest, "Efficiency marks"),
        "sandbox/queue-wait (investigating, 24h left: jobs wait 40m for a sandbox); review.batching (proposed, 3d left); lane-split (applied, 7d left: the hot lane is split); skip-review (declined)"
    );
    for _ in 1..10 {
        scheduled(&mut w, &project);
    }
    assert!(w.now - t0 < 2 * HOUR);
    assert_eq!(keys(&w, &project), ["skip-review", "sandbox/queue-wait", "review.batching", "lane-split"], "ten check-ins take no time off");
    let digest = scheduled_at(&mut w, &project, t0 + DAY - HOUR);
    assert!(section(&digest, "Efficiency marks").contains("sandbox/queue-wait (investigating, 1h left"), "{digest}");
    scheduled_at(&mut w, &project, t0 + DAY);
    assert_eq!(keys(&w, &project), ["skip-review", "review.batching", "lane-split"], "investigating lasts a day");
    scheduled_at(&mut w, &project, t0 + 3 * DAY);
    assert_eq!(keys(&w, &project), ["skip-review", "lane-split"], "proposed lasts three");
    scheduled_at(&mut w, &project, t0 + 7 * DAY);
    assert_eq!(keys(&w, &project), ["skip-review"], "applied lasts a week");
    let digest = scheduled_at(&mut w, &project, t0 + 40 * DAY);
    assert_eq!(kept(&w, &project), [("skip-review".to_owned(), Declined, None)], "declined never expires");
    assert_eq!(section(&digest, "Efficiency marks"), "skip-review (declined)");
}

/// What a Hive reads of its ledger it may send back as it is: marks, holds
/// and asks keep the times they had, whatever times are sent with them.
#[test]
fn a_ledger_sent_back_as_read_changes_no_time() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    let outcome = w.outcome(&project, "The press kit");
    let mut proofs = item_under(&outcome, "Print the proofs");
    proofs.auto_dispatch = Some(false);
    let (item, _) = w.file(w.member(), proofs);
    let set = |args: serde_json::Value| -> Command { serde_json::from_value(serde_json::json!({ "name": "project.set_check_in_ledger", "args": args })).unwrap() };
    let ledger = |w: &World| serde_json::to_value(&w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_ledger).unwrap();
    w.ok(
        World::agent(&hive),
        set(serde_json::json!({
            "upsert_holds": [{ "item": item, "reason": "the printer is shut", "recheck_condition": "it opens" }],
            "efficiency_marks": [{ "key": "lane-split", "status": "applied", "note": "the hot lane is split" }, { "key": "skip-review", "status": "declined" }],
        })),
    );
    let before = ledger(&w);
    w.pass(HOUR);
    let mut marks = before["efficiency_marks"].clone();
    w.ok(World::agent(&hive), set(serde_json::json!({ "upsert_holds": before["holds"], "efficiency_marks": marks })));
    let after = ledger(&w);
    assert_eq!((&after["holds"], &after["efficiency_marks"]), (&before["holds"], &before["efficiency_marks"]));

    // Times of the caller's own choosing are no more its to set.
    marks[0]["expires_at"] = serde_json::json!(w.now + 400 * DAY);
    marks[0]["updated_at"] = serde_json::json!("whenever");
    w.ok(World::agent(&hive), set(serde_json::json!({ "efficiency_marks": marks })));
    assert_eq!(ledger(&w)["efficiency_marks"], before["efficiency_marks"]);
    marks[0]["note"] = serde_json::json!("split in two");
    w.ok(World::agent(&hive), set(serde_json::json!({ "efficiency_marks": marks })));
    let changed = &ledger(&w)["efficiency_marks"][0];
    assert_eq!((&changed["expires_at"], &changed["updated_at"]), (&serde_json::json!(w.now + 7 * DAY), &serde_json::json!(w.now)), "new words: timed by the hub");
}

/// A Hive may neither reopen a declined idea nor clear it: `[]` clears the
/// rest. The member may do both. A mark sent again unchanged keeps its
/// time; a new status or note sets it afresh.
#[test]
fn check_in_declined_idea_stays_declined_for_hive_and_the_member_may_reopen_it() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let t0 = w.now;
    w.ok(World::agent(&hive), marks(None, vec![mark("skip-review", Declined, ""), mark("cache", Investigating, "cold")]));
    for again in [Investigating, Proposed, Applied] {
        let refused = w.refused(World::agent(&hive), marks(None, vec![mark("skip-review", again, "try again")]));
        assert!(matches!(refused, Rejected::Conflict { .. }), "{again:?}: {refused:?}");
    }
    // Declined again in new words is no reopening.
    w.ok(World::agent(&hive), marks(None, vec![mark("skip-review", Declined, "still no")]));
    // Sent again unchanged, a mark lasts no longer; changed, afresh.
    w.pass(HOUR);
    w.ok(World::agent(&hive), marks(None, vec![mark("cache", Investigating, "cold")]));
    assert_eq!(kept(&w, &project)[1], ("cache".to_owned(), Investigating, Some(t0 + DAY)));
    w.ok(World::agent(&hive), marks(None, vec![mark("cache", Investigating, "colder")]));
    assert_eq!(kept(&w, &project)[1], ("cache".to_owned(), Investigating, Some(t0 + HOUR + DAY)));
    // Expired but not yet pruned, the same words sent again set it afresh.
    w.pass(DAY);
    w.ok(World::agent(&hive), marks(None, vec![mark("cache", Investigating, "colder")]));
    assert_eq!(kept(&w, &project)[1], ("cache".to_owned(), Investigating, Some(t0 + HOUR + 2 * DAY)), "set afresh once expired");
    w.ok(World::agent(&hive), marks(None, vec![mark("cache", Proposed, "colder")]));
    assert_eq!(kept(&w, &project), [("skip-review".to_owned(), Declined, None), ("cache".to_owned(), Proposed, Some(t0 + HOUR + DAY + 3 * DAY))]);
    // A Hive's `[]` keeps the declined one.
    w.ok(World::agent(&hive), marks(None, Vec::new()));
    assert_eq!(kept(&w, &project), [("skip-review".to_owned(), Declined, None)]);
    // The member reopens it, or clears every mark.
    w.ok(w.member(), marks(Some(&project), vec![mark("skip-review", Proposed, "the owner asked again")]));
    assert_eq!(kept(&w, &project), [("skip-review".to_owned(), Proposed, Some(w.now + 3 * DAY))]);
    w.ok(w.member(), marks(Some(&project), vec![mark("skip-review", Declined, "")]));
    w.ok(w.member(), marks(Some(&project), Vec::new()));
    assert!(kept(&w, &project).is_empty());
    assert!(project_row(&w, &project).check_in_ledger.efficiency_marks.is_empty());
}

/// A mark's key is `[a-z0-9._/-]`, 1 to 48 characters; its note cut
/// to 120; at most 16 active ones are kept. Only the member or the project's
/// own Hive keeps them.
#[test]
fn check_in_marks_are_bounded_and_kept_by_the_member_or_the_projects_hive_alone() {
    let mut w = World::new();
    let (project, hive, workhorse) = launch_with_role(&mut w);
    use CheckInEfficiencyStatus::*;
    for key in ["", "Has Caps", "spaces here", "emoji-✓", &"k".repeat(49)] {
        let refused = w.refused(World::agent(&hive), marks(None, vec![mark(key, Investigating, "")]));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{key:?}: {refused:?}");
    }
    w.ok(World::agent(&hive), marks(None, vec![mark(&"k".repeat(48), Investigating, &"n".repeat(120))]));
    let sixteen: Vec<_> = (1..16).map(|i| mark(&format!("m{i}"), Proposed, "")).collect();
    w.ok(World::agent(&hive), marks(None, sixteen));
    assert_eq!(kept(&w, &project).len(), CHECK_IN_EFFICIENCY_MARKS_MOST);
    let refused = w.refused(World::agent(&hive), marks(None, vec![mark("one-more", Proposed, "")]));
    match &refused {
        Rejected::Invalid { reason } => assert!(
            reason.contains("16 active efficiency marks: let some expire, or clear them (`[]` keeps declined ones) and mark again those still open") && !reason.contains("applied or declined"),
            "{reason}"
        ),
        other => panic!("{other:?}"),
    }
    // At the most, one already kept may still change.
    w.ok(World::agent(&hive), marks(None, vec![mark("m1", Applied, "")]));
    // Cleared (the declined ones kept), those still open are marked again.
    w.ok(World::agent(&hive), marks(None, vec![mark("skip-review", Declined, "")]));
    let refused = w.refused(World::agent(&hive), marks(None, vec![mark("one-more", Proposed, "")]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "a declined mark is apart from the 16: {refused:?}");
    w.ok(World::agent(&hive), marks(None, Vec::new()));
    assert_eq!(keys(&w, &project), ["skip-review"]);
    w.ok(World::agent(&hive), marks(None, vec![mark("m1", Applied, ""), mark("one-more", Proposed, "")]));
    assert_eq!(keys(&w, &project), ["skip-review", "m1", "one-more"]);
    // A worker keeps none of it.
    let worker = w.thread_in(&project, &workhorse, "A worker");
    let refused = w.refused(World::agent(&worker), marks(None, vec![mark("cache", Investigating, "")]));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
}

/// A mark's note over 120 characters (never bytes) is cut to fit and said
/// (`adjusted`, by its place in the call), never the call refused; at 120
/// it is kept whole, and none is no note. The same words again, whole or
/// as cut, change nothing.
#[test]
fn check_in_mark_notes_over_120_are_cut_and_said() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let notes = |w: &World| project_row(w, &project).check_in_ledger.efficiency_marks.into_iter().map(|m| m.note).collect::<Vec<_>>();
    let cut = |at: usize, was: usize, now: usize| LedgerAdjusted { path: format!("efficiency_marks[{at}].note"), was, now };

    // 120 characters of three bytes each fit; no note, or a blank one, is none.
    let whole = "待".repeat(120);
    let set = w.ok(World::agent(&hive), marks(None, vec![mark("whole", Proposed, &whole), mark("none", Proposed, ""), mark("blank", Declined, "  \n ")]));
    assert_eq!(set.output, Output::Done);
    assert_eq!(notes(&w), [whole.as_str(), "", ""]);

    // One unbroken run is cut between characters, words at the last whole
    // one: each by its own place, the one that fits not named.
    let words = "é12345 ".repeat(20);
    let long = || vec![mark("run", Investigating, &"待".repeat(121)), mark("fits", Applied, "split"), mark("words", Proposed, &words)];
    let set = w.ok(World::agent(&hive), marks(None, long()));
    let said = Output::LedgerSet { adjusted: vec![cut(0, 121, 120), cut(2, 139, 119)], skipped: vec![], pruned_holds: vec![] };
    assert_eq!(set.output, said);
    let kept_notes = notes(&w);
    assert_eq!(kept_notes[3..], [format!("{}…", "待".repeat(119)), "split".to_owned(), format!("{}…", ["é12345"; 17].join(" "))]);
    assert!(kept_notes.iter().all(|note| note.chars().count() <= CHECK_IN_EFFICIENCY_NOTE_MOST));

    // Sent again whole: cut the same, so no mark lasts longer for it. Sent
    // back as cut: nothing to cut.
    let before = kept(&w, &project);
    w.pass(HOUR);
    assert_eq!(w.ok(World::agent(&hive), marks(None, long())).output, said);
    assert_eq!((kept(&w, &project), notes(&w)), (before.clone(), kept_notes.clone()));
    let back = vec![mark("run", Investigating, &kept_notes[3]), mark("words", Proposed, &kept_notes[5])];
    assert_eq!(w.ok(World::agent(&hive), marks(None, back)).output, Output::Done);
    assert_eq!((kept(&w, &project), notes(&w)), (before.clone(), kept_notes.clone()));

    // A call refused for another mark keeps none of it.
    let refused = w.refused(World::agent(&hive), marks(None, vec![mark("late", Proposed, &words), mark("Bad Key", Proposed, "")]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    assert_eq!((kept(&w, &project), notes(&w)), (before, kept_notes));
}

/// A mark expired since the last check-in opened (not yet pruned there) is
/// pruned as a ledger write carrying `efficiency_marks` lands: it never
/// counts against the 16 active, so a Hive the digest shows below the cap
/// is never refused for it.
#[test]
fn check_in_expired_marks_never_count_against_the_cap_before_the_next_check_in() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let t0 = w.now;
    // Eight investigating (a day) and eight proposed (three days): the cap.
    let mut sixteen: Vec<_> = (1..=8).map(|i| mark(&format!("short{i}"), Investigating, "")).collect();
    sixteen.extend((1..=8).map(|i| mark(&format!("long{i}"), Proposed, "")));
    sixteen.push(mark("skip-review", Declined, ""));
    w.ok(World::agent(&hive), marks(None, sixteen));
    assert_eq!(kept(&w, &project).len(), CHECK_IN_EFFICIENCY_MARKS_MOST + 1);
    let refused = w.refused(World::agent(&hive), marks(None, vec![mark("one-more", Proposed, "")]));
    assert!(matches!(refused, Rejected::Invalid { .. }), "{refused:?}");
    // A day on, no check-in opened between: the eight investigating ones
    // have expired, unpruned. Eight new ones fit; a ninth past the cap does not.
    w.pass(DAY);
    assert_eq!(w.now, t0 + DAY);
    assert_eq!(kept(&w, &project).len(), CHECK_IN_EFFICIENCY_MARKS_MOST + 1, "not yet pruned");
    let nine: Vec<_> = (1..=9).map(|i| mark(&format!("new{i}"), Investigating, "")).collect();
    let refused = w.refused(World::agent(&hive), marks(None, nine));
    assert!(matches!(refused, Rejected::Invalid { .. }), "eight live and nine new is past 16: {refused:?}");
    assert_eq!(kept(&w, &project).len(), CHECK_IN_EFFICIENCY_MARKS_MOST + 1, "a refused write changes nothing");
    let eight: Vec<_> = (1..=8).map(|i| mark(&format!("new{i}"), Investigating, "")).collect();
    w.ok(World::agent(&hive), marks(None, eight));
    let now = keys(&w, &project);
    assert_eq!(now.len(), CHECK_IN_EFFICIENCY_MARKS_MOST + 1, "{now:?}");
    assert!(now.iter().all(|key| !key.starts_with("short")) && now.contains(&"skip-review".to_owned()), "expired ones pruned, the declined one kept: {now:?}");
    // Any write carrying `efficiency_marks` prunes them, one naming no mark
    // of theirs too.
    w.pass(2 * DAY);
    w.ok(World::agent(&hive), marks(None, vec![mark("skip-review", Declined, "")]));
    assert_eq!(keys(&w, &project), ["skip-review"], "the proposed and new ones expired");
}

/// Declined ideas are bounded apart from the active marks: sixteen of them
/// never keep a Hive from marking a new bottleneck, and past 32 the one
/// declined longest ago goes, each still never expiring.
#[test]
fn check_in_declined_marks_never_crowd_out_active_ones_and_the_oldest_goes_past_32() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let sixteen: Vec<_> = (1..=16).map(|i| mark(&format!("no{i}"), Declined, "")).collect();
    w.ok(World::agent(&hive), marks(None, sixteen));
    w.ok(World::agent(&hive), marks(None, vec![mark("cache", Investigating, "")]));
    for i in 17..=32 {
        w.pass(MINUTE);
        w.ok(World::agent(&hive), marks(None, vec![mark(&format!("no{i}"), Declined, "")]));
    }
    let declined = |w: &World| kept(w, &project).into_iter().filter(|(_, status, _)| *status == Declined).map(|(key, ..)| key).collect::<Vec<_>>();
    assert_eq!(declined(&w).len(), CHECK_IN_DECLINED_MARKS_MOST);
    // A 33rd: the oldest (`no1`..`no16` declined at once, the first of
    // them) goes; the active mark stays.
    w.pass(MINUTE);
    w.ok(World::agent(&hive), marks(None, vec![mark("no33", Declined, "")]));
    let now = declined(&w);
    assert_eq!(now.len(), CHECK_IN_DECLINED_MARKS_MOST);
    assert!(!now.contains(&"no1".to_owned()) && now.contains(&"no2".to_owned()) && now.contains(&"no33".to_owned()), "{now:?}");
    assert!(keys(&w, &project).contains(&"cache".to_owned()));
    // Declined again (new words, so newer), `no2` outlives `no3`.
    w.ok(World::agent(&hive), marks(None, vec![mark("no2", Declined, "asked twice")]));
    w.ok(World::agent(&hive), marks(None, vec![mark("no34", Declined, "")]));
    let now = declined(&w);
    assert!(now.contains(&"no2".to_owned()) && !now.contains(&"no3".to_owned()), "{now:?}");
}

/// Declined at once (a tie), the digest says first the ones eviction keeps
/// longest: the first kept of a tie goes first past 32, so it is said last.
#[test]
fn check_in_declined_marks_tied_are_said_in_the_order_eviction_keeps_them() {
    let mut w = World::new();
    let (project, hive) = launch(&mut w);
    use CheckInEfficiencyStatus::*;
    let declined = |w: &World| kept(w, &project).into_iter().filter(|(_, status, _)| *status == Declined).map(|(key, ..)| key).collect::<Vec<_>>();
    w.ok(World::agent(&hive), marks(None, (1..=32).map(|i| mark(&format!("no{i}"), Declined, "")).collect()));
    let (_, digest) = scheduled(&mut w, &project);
    let said: Vec<String> = (25..=32).rev().map(|i| format!("no{i} (declined)")).collect();
    assert_eq!(section(&digest, "Efficiency marks"), format!("{}; +24 more", said.join("; ")));
    // A 33rd, newer: the first of the tie goes, the one the digest said last.
    w.pass(MINUTE);
    w.ok(World::agent(&hive), marks(None, vec![mark("no33", Declined, "")]));
    let now = declined(&w);
    assert_eq!(now.len(), CHECK_IN_DECLINED_MARKS_MOST);
    assert!(!now.contains(&"no1".to_owned()) && now.contains(&"no2".to_owned()), "{now:?}");
    let (_, digest) = scheduled(&mut w, &project);
    let said: Vec<String> = std::iter::once(33).chain((26..=32).rev()).map(|i| format!("no{i} (declined)")).collect();
    assert_eq!(section(&digest, "Efficiency marks"), format!("{}; +24 more", said.join("; ")));
}

/// Check-in turns that keep failing are friction the digest names on its
/// own, within its bytes.
#[test]
fn check_ins_failing_in_a_row_read_as_friction() {
    let mut w = World::new();
    let (project, _) = launch(&mut w);
    for outcome in ["failed", "interrupted"] {
        let (check_in, _) = scheduled(&mut w, &project);
        let (start_rev, started_at) = (w.store.revision().0, w.now);
        w.pass(MINUTE);
        w.hub(Command::HubCheckInScored(CheckInScored {
            project: project.clone(),
            thread: check_in,
            started_at,
            start_rev,
            end_rev: None,
            tool_calls: 3,
            read_calls: 2,
            free_slots_before: 0,
            outcome: outcome.into(),
        }))
        .unwrap();
    }
    let (_, digest) = scheduled(&mut w, &project);
    assert_eq!(section(&digest, "Friction"), "2 of the last 2 check-ins failed or were interrupted", "{digest}");
}

// --------------------------------------- what a check-in costs the writer

/// A record on disk whose check-ins are prepared beside the writer, and the
/// reader that prepares them.
struct Beside {
    dir: std::path::PathBuf,
    w: World,
    reader: SqliteStore,
}

impl Beside {
    fn new(name: &str) -> Beside {
        Beside::with(name, |store| store)
    }

    fn with(name: &str, set: impl FnOnce(SqliteStore) -> SqliteStore) -> Beside {
        let dir = std::env::temp_dir().join(format!("pill-check-in-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("record.db");
        let store = set(SqliteStore::open(&path).unwrap().with_check_ins_prepared(std::time::Duration::from_secs(60)));
        let w = World::with(store);
        let reader = SqliteStore::open_reader(&path).unwrap();
        Beside { dir, w, reader }
    }

    /// The schedule's next check-in of `project` comes due: asked for, and
    /// nothing opened nor written of it yet.
    fn due(&mut self, project: &ProjectId) {
        drain(&mut self.w, project);
        self.w.pass(10 * MINUTE);
        let before = check_ins(&self.w, project).len();
        let events = self.w.tick();
        assert!(events_of(&events, EventKind::ProjectHiveCheckedIn).is_empty(), "the beat stays due");
        assert_eq!(check_ins(&self.w, project).len(), before, "nothing opens in the tick that finds it due");
        assert_eq!(self.w.store.take_check_ins_wanted(), vec![project.clone()], "it is asked for, once");
    }

    /// Prepares `project`'s check-in and offers it to the writer.
    fn prepare(&mut self, project: &ProjectId) {
        let prepared = self.reader.prepare_check_in(project, self.w.now).unwrap();
        assert!(prepared.is_some(), "one would open");
        self.w.store.offer_check_in(project.clone(), prepared);
    }

    fn done(self) {
        let dir = self.dir.clone();
        drop(self);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Every check-in the hub opened in a project, archived ones too.
fn check_ins(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN)).collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// What the hub told the project's newest check-in.
fn told_text(w: &World, project: &ProjectId) -> String {
    check_in_thread(w, project).queued.iter().filter(|m| m.id.starts_with(TOLD)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

/// A project's check-in due costs the writer no digest: while it is counted
/// on a reader the member's message is applied, and the check-in then opens
/// with exactly what one counted on the writer at that moment is told.
#[test]
fn heavy_check_in_does_not_block_member_send() {
    let mut b = Beside::new("send");
    let (project, hive, workhorse) = launch_with_role(&mut b.w);
    let outcome = b.w.outcome(&project, "The posters");
    // Work for the digest to say: ready items, a hold that counts down, a
    // claim idle long enough to be counted, and an efficiency mark.
    let mut items = Vec::new();
    for n in 0..30 {
        let mut file = item_under(&outcome, &format!("Poster {n}"));
        file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
        file.auto_dispatch = Some(false);
        items.push(b.w.file(b.w.member(), file).0);
    }
    let worker = b.w.thread_in(&project, &workhorse, "Worker");
    b.w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: items[0].clone(), thread: None, lease: 50 * HOUR }));
    b.w.ok(World::agent(&hive), marks(None, vec![mark("slow-builds", CheckInEfficiencyStatus::Investigating, "The builds queue")]));
    b.w.ok(
        World::agent(&hive),
        serde_json::from_value(serde_json::json!({ "name": "project.set_check_in_ledger", "args": { "upsert_holds": [{ "item": items[1], "reason": "Waits for the printer", "recheck_condition": "The printer answers" }] } })).unwrap(),
    );
    b.w.tick();
    b.w.pass(2 * HOUR);
    b.due(&project);

    // A twin of the record as it stands, whose own tick counts the digest.
    let twin = b.dir.join("twin.db");
    rusqlite::Connection::open(b.dir.join("record.db")).unwrap().execute("VACUUM INTO ?1", [twin.to_str().unwrap()]).unwrap();
    let mut inline = SqliteStore::open(&twin).unwrap();
    inline.tick(b.w.now).unwrap();

    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    // The digest counted and not yet opened: the writer is free.
    let sent = b.w.ok(b.w.member(), Command::ThreadRename(serde_json::from_value(serde_json::json!({ "thread": hive, "title": "Said meanwhile" })).unwrap()));
    b.w.store.offer_check_in(project.clone(), Some(prepared.clone()));
    let events = b.w.tick();
    let beats = events_of(&events, EventKind::ProjectHiveCheckedIn);
    assert_eq!(beats.len(), 1);
    assert_eq!(beats[0].detail["opened"], true, "{:?}", beats[0]);

    let here = told_text(&b.w, &project);
    assert!(here.contains(&prepared.told()[0]) && here.contains(DIGEST_HEAD), "{here}");
    let there = inline.all::<Thread>().unwrap().into_iter().filter(|t| matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN)).max_by_key(|t| t.created_rev).expect("the twin's opened");
    let there: String = there.queued.iter().filter(|m| m.id.starts_with(TOLD)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    assert_eq!(here, there, "word for word what the writer would have counted");
    // And the same is kept of it: the ledger counted down, the claim counted.
    let (ours, theirs) = (project_row(&b.w, &project), inline.find::<Project>(project.as_str()).unwrap().unwrap());
    assert_eq!(ours.check_in_ledger, theirs.check_in_ledger);
    assert_eq!(ours.check_in_shown, theirs.check_in_shown);
    let counted = |store: &SqliteStore| store.find::<Item>(items[0].as_str()).unwrap().unwrap().claim.map(|c| c.idle_check_ins);
    assert_eq!(counted(&b.w.store), counted(&inline));
    // The next one's delta runs from what this one read: what was written
    // meanwhile is in one of them.
    assert!(ours.last_check_in_rev.unwrap() < sent.revision, "{:?} {:?}", ours.last_check_in_rev, sent.revision);
    drop(inline);
    b.done();
}

/// A lead said to be at work by a check-in prepared beside the writer is
/// kept as that digest said it: its helper done before the check-in opened,
/// the next one still names it, settled.
#[test]
fn a_prepared_check_in_keeps_the_lead_it_said_was_at_work() {
    let row = |w: &World, thread: &ThreadId| w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    let mut b = Beside::new("at-work");
    let (project, _, _) = launch_with_role(&mut b.w);
    b.w.outcome(&project, "The posters");
    b.w.tick();
    let lead = b.w.discussion(&project, "Ledger");
    let mut create = new_thread(Some(&project), "Ledger's helper");
    create.parent = Some(ThreadParent { thread: lead.clone(), parent_as: ParentAs::Helper });
    let helper = made(&b.w.ok(b.w.member(), Command::ThreadCreate(create)));
    let send = |thread: &ThreadId, text: &str| Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None });
    b.w.ok(b.w.member(), send(&lead, "Ship the four items"));
    drain(&mut b.w, &project);
    b.w.ok(World::agent(&lead), send(&helper, "Take the first"));
    b.w.hub(Command::HubTurnWanted(TurnWanted { thread: helper.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    for message in row(&b.w, &helper).queued {
        b.w.hub(Command::HubQueuedSent(QueuedOne { thread: helper.clone(), message: message.id })).unwrap();
    }
    b.due(&project);
    b.prepare(&project);
    // Done after the digest was counted and before it was told.
    let turn = row(&b.w, &helper).turn;
    b.w.hub(Command::HubTurnEnd(TurnEnd { thread: helper.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    b.w.tick();
    let text = told_text(&b.w, &project);
    let named = format!("Ledger `{lead}`");
    assert!(text.contains(&format!("{named} (at work: helpers running)")), "as it was counted: {text}");
    assert_eq!(project_row(&b.w, &project).check_in_at_work, std::slice::from_ref(&lead));

    // Taken in, and the lead its helper's answer, then the next: settled
    // now, and said so.
    for thread in [check_in_thread(&b.w, &project).id, lead.clone()] {
        b.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
        for message in row(&b.w, &thread).queued {
            b.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
        }
        let turn = row(&b.w, &thread).turn;
        b.w.hub(Command::HubTurnEnd(TurnEnd { thread, turn, how: HowEnded::Completed, reason: None })).unwrap();
    }
    b.due(&project);
    b.prepare(&project);
    b.w.tick();
    let text = told_text(&b.w, &project);
    assert!(text.contains(&named) && !text.contains("(at work:"), "{text}");
    assert!(project_row(&b.w, &project).check_in_at_work.is_empty());
    b.done();
}

/// A check-in prepared opens only while all it was counted from stands: a
/// project paused opens none, one whose policy, ledger or wall changed is
/// prepared again, and says what is so then.
#[test]
fn check_in_preparation_revalidates_changed_project() {
    let mut b = Beside::new("revalidates");
    let (project, hive) = launch(&mut b.w);
    b.w.tick();

    // The ledger changed: prepared again, told the new one.
    b.due(&project);
    b.prepare(&project);
    let before = check_ins(&b.w, &project).len();
    b.w.ok(World::agent(&hive), marks(None, vec![mark("slow-builds", CheckInEfficiencyStatus::Proposed, "A second runner")]));
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before, "never told a ledger that is gone");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()], "asked for again");
    b.prepare(&project);
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1);
    assert!(told_text(&b.w, &project).contains("slow-builds"), "{}", told_text(&b.w, &project));

    // A wall moved: nothing counted before it is told.
    b.due(&project);
    b.prepare(&project);
    let before = check_ins(&b.w, &project).len();
    let vault: CompartmentId = made(&b.w.ok(b.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    b.w.ok(b.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before, "never told across a wall made since");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()]);
    b.prepare(&project);
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1);

    // Paused meanwhile: none opens, however many ticks pass.
    b.due(&project);
    b.prepare(&project);
    let before = check_ins(&b.w, &project).len();
    b.w.ok(b.w.member(), serde_json::from_value(serde_json::json!({ "name": "project.pause", "args": { "project": project, "reason": "On holiday" } })).unwrap());
    for _ in 0..3 {
        b.w.tick();
        b.w.pass(1_000);
    }
    assert_eq!(check_ins(&b.w, &project).len(), before, "a paused project is not woken");

    // One that never comes back is asked for again, and in the end opens
    // without its digest: no project waits for good.
    let (other, _) = launch(&mut b.w);
    b.w.tick();
    drain(&mut b.w, &other);
    b.w.pass(10 * MINUTE);
    let mut asked = 0;
    for _ in 0..10 {
        b.w.tick();
        let wanted = b.w.store.take_check_ins_wanted();
        asked += wanted.len();
        for project in wanted {
            b.w.store.offer_check_in(project, None);
        }
    }
    assert_eq!((asked, check_ins(&b.w, &other).len()), (5, 1), "five tries, then opened once without");
    b.done();
}

/// What makes a check-in prepared be for nothing.
#[derive(Clone, Copy, Debug)]
enum ForNothing {
    /// It could not be prepared.
    Unprepared,
    /// A thread is removed each time before it opens.
    Voided,
    /// It is not back while it is waited for.
    Late,
}

/// A check-in prepared for nothing five times opens on the next tick without
/// its digest, which the writer never counts: told what is ready, the asks
/// to refresh and its Horizon check, its beat, delta and retry kept as any
/// periodic check-in's are. The next one is prepared as ever.
#[test]
fn a_check_in_prepared_for_nothing_opens_without_a_digest_counted_on_the_writer() {
    for (name, how) in [("unprepared", ForNothing::Unprepared), ("voided", ForNothing::Voided), ("late", ForNothing::Late)] {
        let mut b = Beside::new(name);
        let (project, hive) = launch(&mut b.w);
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let raise = serde_json::json!({ "name": "ask.raise", "args": { "thread": hive, "title": "May we print?", "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." } });
        b.w.ok(World::agent(&hive), serde_json::from_value(raise).unwrap());
        let doomed: Vec<ThreadId> = (0..5).map(|n| b.w.discussion(&project, &format!("Notes {n}"))).collect();
        b.w.tick();
        // One opens as it should first: a Horizon check counts from it.
        b.due(&project);
        b.prepare(&project);
        b.w.tick();
        b.w.pass(pill_record::ASK_REFRESH_AGE_MS);
        b.due(&project);
        let before = check_ins(&b.w, &project).len();
        let mut events = Vec::new();
        for (n, thread) in doomed.into_iter().enumerate() {
            assert_eq!(check_ins(&b.w, &project).len(), before, "{how:?}: not before the fifth");
            match how {
                ForNothing::Unprepared => b.w.store.offer_check_in(project.clone(), None),
                ForNothing::Voided => {
                    b.prepare(&project);
                    b.w.ok(b.w.member(), Command::ThreadRemove(OnThread { thread }.into()));
                }
                ForNothing::Late => b.w.pass(MINUTE),
            }
            events = b.w.tick();
            let asked = b.w.store.take_check_ins_wanted();
            assert_eq!(asked.len(), usize::from(n < 4), "{how:?}: asked for five times in all, {n}");
        }
        let beats = events_of(&events, EventKind::ProjectHiveCheckedIn);
        assert_eq!((beats.len(), &beats[0].detail["opened"]), (1, &serde_json::json!(true)), "{how:?}: {beats:?}");
        assert_eq!(check_ins(&b.w, &project).len(), before + 1, "{how:?}");
        let text = told_text(&b.w, &project);
        assert!(!text.contains(DIGEST_HEAD), "{how:?}: no digest is counted on the writer: {text}");
        for said in ["Ready, unclaimed, with room: ", "Print the kit", ASKS_TO_REFRESH_LABEL, "May we print?", "Horizon check: due", CHECK_IN_LINE] {
            assert!(text.contains(said), "{how:?}: `{said}` is told: {text}");
        }
        let (row, opened) = (project_row(&b.w, &project), check_in_thread(&b.w, &project).id);
        assert_eq!((row.hive_beat_at, row.last_check_in_at), (Some(b.w.now), Some(b.w.now)), "{how:?}: its beat is taken");
        assert_eq!(row.periodic_pending.map(|pending| (pending.thread, pending.asks_to_refresh.len(), pending.horizon_due)), Some((opened, 1, true)), "{how:?}");
        assert_eq!(row.check_in_shown.len(), 1, "{how:?}");

        // Nothing of it is left: no second one opens, and the next beat's is
        // prepared and told its digest.
        assert!(events_of(&b.w.tick(), EventKind::ProjectHiveCheckedIn).is_empty(), "{how:?}");
        b.due(&project);
        b.prepare(&project);
        b.w.tick();
        assert_eq!(check_ins(&b.w, &project).len(), before + 2, "{how:?}");
        assert!(told_text(&b.w, &project).contains(DIGEST_HEAD), "{how:?}: {}", told_text(&b.w, &project));
        b.done();
    }
}

/// An event's check-in of the project's, opened as a worker's turn ends and
/// frees its slot for work that waits.
fn event_check_in(w: &mut World, project: &ProjectId, workhorse: &RoleId) -> ThreadId {
    let worker = w.thread_in(project, workhorse, "Worker");
    run(w, &worker);
    let before = check_ins(w, project).len();
    complete(w, &worker);
    assert_eq!(check_ins(w, project).len(), before + 1, "the premise: the freed slot wakes Hive");
    check_in_thread(w, project).id
}

/// The hub clearing away an old check-in of its own, whichever project's,
/// voids no check-in prepared meanwhile: it moved no wall. Any other thread
/// removed still does.
#[test]
fn a_hidden_worker_removed_voids_no_prepared_check_in() {
    // Every archived check-in goes on the next tick.
    let mut b = Beside::with("hidden-removed", |store| store.with_check_in_sweep_ms(0).with_check_in_retention(CheckInRetention { kept_most: Some(0), ..CheckInRetention::default() }));
    let (project, _) = launch(&mut b.w);
    let (other, _, workhorse) = launch_with_role(&mut b.w);
    b.w.ok(b.w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: other.clone(), minutes: Some(0), skip_when_inactive: None }));
    let notes = b.w.discussion(&other, "Old notes");
    b.w.tick();
    let old = event_check_in(&mut b.w, &other, &workhorse);
    run(&mut b.w, &old);
    b.due(&project);
    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap();
    complete(&mut b.w, &old);
    let removed = b.w.tick();
    let removed = events_of(&removed, EventKind::ThreadRemoved);
    assert_eq!((removed.len(), removed[0].row.id.as_str(), &removed[0].detail["hidden"]), (1, old.as_str(), &serde_json::json!(true)), "the premise: it is cleared away meanwhile");
    b.w.store.offer_check_in(project.clone(), prepared);
    let before = check_ins(&b.w, &project).len();
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1, "it opens as it was prepared");
    assert!(told_text(&b.w, &project).contains(DIGEST_HEAD));

    b.due(&project);
    b.prepare(&project);
    let gone = b.w.ok(b.w.member(), Command::ThreadRemove(OnThread { thread: notes }.into()));
    assert!(events_of(&gone.events, EventKind::ThreadRemoved)[0].detail.get("hidden").is_none(), "the premise");
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1, "a member's thread removed: prepared again");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()]);
    b.done();
}

/// An event's check-in scored while the periodic one is prepared changes the
/// project's scorecards alone: what was prepared opens.
#[test]
fn an_event_check_in_scored_voids_no_prepared_check_in() {
    let mut b = Beside::new("scored");
    let (project, _, workhorse) = launch_with_role(&mut b.w);
    b.w.tick();
    let event = event_check_in(&mut b.w, &project, &workhorse);
    let (start_rev, started_at) = (b.w.store.revision().0, b.w.now);
    run(&mut b.w, &event);
    complete(&mut b.w, &event);
    b.due(&project);
    b.prepare(&project);
    let (cards, before) = (project_row(&b.w, &project).check_in_scorecards.len(), check_ins(&b.w, &project).len());
    b.w.hub(Command::HubCheckInScored(CheckInScored {
        project: project.clone(),
        thread: event,
        started_at,
        start_rev,
        end_rev: None,
        tool_calls: 3,
        read_calls: 2,
        free_slots_before: 0,
        outcome: "completed".into(),
    }))
    .unwrap();
    assert_eq!(project_row(&b.w, &project).check_in_scorecards.len(), cards + 1, "the premise: it is scored");
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1, "it opens as it was prepared");
    assert!(told_text(&b.w, &project).contains(DIGEST_HEAD));
    b.done();
}

/// One tick weighs the projects it is let, and the next goes on from there:
/// each comes up in its turn, however many are due and whatever the first
/// of them costs.
#[test]
fn bounded_project_sweep_remains_fair() {
    let mut w = World::with(SqliteStore::in_memory().unwrap().with_check_ins_a_tick(2));
    let projects: Vec<ProjectId> = (0..7).map(|_| launch(&mut w).0).collect();
    // The beats of all seven begin.
    w.tick();
    for project in &projects {
        drain(&mut w, project);
    }
    w.pass(10 * MINUTE);
    let opened = |w: &World| projects.iter().map(|project| check_ins(w, project).len()).collect::<Vec<_>>();
    let start = opened(&w);
    let new = |w: &World| opened(w).iter().zip(&start).map(|(now, then)| now - then).collect::<Vec<_>>();
    let mut each_tick = Vec::new();
    for _ in 0..4 {
        let before: usize = new(&w).iter().sum();
        w.tick();
        w.pass(1_000);
        each_tick.push(new(&w).iter().sum::<usize>() - before);
    }
    assert_eq!(each_tick, vec![2, 2, 2, 1], "two a tick, none left out");
    assert_eq!(new(&w), vec![1; 7], "each once");
    // The first, due twelve times as often, never keeps the rest from theirs.
    for project in &projects {
        drain(&mut w, project);
        w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes: Some(if project == &projects[0] { 5 } else { 60 }), skip_when_inactive: None }));
    }
    let start = opened(&w);
    for _ in 0..13 {
        w.pass(5 * MINUTE);
        drain(&mut w, &projects[0]);
        w.tick();
        w.pass(1_000);
        w.tick();
        w.pass(1_000);
        w.tick();
    }
    let since: Vec<usize> = opened(&w).iter().zip(&start).map(|(now, then)| now - then).collect();
    assert!(since[0] >= 10, "{since:?}");
    assert!(since[1..].iter().all(|n| *n == 1), "each of the rest had its beat: {since:?}");
}

/// Work that waits wakes its Hive once: a check-in prepared twice, offered
/// late or beside an event's own opens one, and the work that came
/// meanwhile is not lost.
#[test]
fn pending_dispatch_wakes_exactly_once() {
    let mut b = Beside::new("once");
    let (project, _, workhorse) = launch_with_role(&mut b.w);
    let outcome = b.w.outcome(&project, "The posters");
    b.w.tick();
    b.due(&project);
    let before = check_ins(&b.w, &project).len();
    let first = b.reader.prepare_check_in(&project, b.w.now).unwrap();
    b.w.store.offer_check_in(project.clone(), first.clone());
    b.w.store.offer_check_in(project.clone(), first.clone());
    let mut beats = 0;
    for _ in 0..4 {
        beats += events_of(&b.w.tick(), EventKind::ProjectHiveCheckedIn).len();
        // Offered again once it opened: nobody waits for it.
        b.w.store.offer_check_in(project.clone(), first.clone());
        b.w.pass(1_000);
    }
    assert_eq!((beats, check_ins(&b.w, &project).len()), (1, before + 1), "opened once");
    assert!(b.w.store.take_check_ins_wanted().is_empty());

    // An item filed while a check-in is being prepared: whoever opens first,
    // Hive hears of the item, and the late digest opens no second one.
    b.due(&project);
    let before = check_ins(&b.w, &project).len();
    let late = b.reader.prepare_check_in(&project, b.w.now).unwrap();
    let mut file = item_under(&outcome, "A late poster");
    file.holder = Some(Holder::Agent { role: Some(workhorse) });
    file.auto_dispatch = Some(false);
    b.w.file(b.w.member(), file);
    let woken = |w: &World| check_ins(w, &project).into_iter().skip(before).filter(|t| matches!(&t.origin, ThreadOrigin::Hub { scope: None | Some(ReactionScope::Project { .. }), .. })).count();
    b.w.store.offer_check_in(project.clone(), late);
    for _ in 0..4 {
        b.w.tick();
        b.w.pass(1_000);
    }
    assert_eq!(woken(&b.w), 1, "one check-in of the project's");
    let heard = check_ins(&b.w, &project).into_iter().skip(before).any(|t| t.queued.iter().any(|m| m.text.contains("A late poster")));
    assert!(heard, "the item that came meanwhile is told");
    b.done();
}

/// A thread's turn runs: what waits in it is handed over.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn complete(w: &mut World, thread: &ThreadId) {
    let turn = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

/// A worker's turn ends within the cooldown of the project's last check-in,
/// its role's one slot freed for work that waits, just as the next periodic
/// check-in is prepared: `told` before it was read (the digest names the
/// work), or after (it does not). Gives back what the prepared check-in was
/// told, and how many check-ins opened after it.
fn slot_freed_beside_a_prepared_check_in(name: &str, told: bool) -> (String, Vec<String>) {
    let mut b = Beside::new(name);
    let (project, _, workhorse) = launch_with_role(&mut b.w);
    b.w.ok(b.w.member(), serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": workhorse, "at_once": 1 } })).unwrap());
    let worker = b.w.thread_in(&project, &workhorse, "Worker");
    b.w.tick();
    // One check-in runs until just before the next beat, the worker's turn
    // beside it: its role full, "Print the kit" is offered to nobody.
    drain(&mut b.w, &project);
    run(&mut b.w, &worker);
    b.due(&project);
    b.prepare(&project);
    b.w.tick();
    let first = check_in_thread(&b.w, &project).id;
    assert!(!told_text(&b.w, &project).contains("Print the kit"), "the premise: its role is full: {}", told_text(&b.w, &project));
    run(&mut b.w, &first);
    b.w.pass(10 * MINUTE - 10_000);
    complete(&mut b.w, &first);
    b.w.pass(10_000);
    if told {
        complete(&mut b.w, &worker);
    }
    b.w.tick();
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()], "the next beat is due");
    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    if !told {
        complete(&mut b.w, &worker);
    }
    assert!(project_row(&b.w, &project).dispatch_pending, "the premise: within the cooldown, the freed slot marks the project");

    b.w.store.offer_check_in(project.clone(), Some(prepared));
    let before = check_ins(&b.w, &project).len();
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1, "the prepared check-in opens");
    let text = told_text(&b.w, &project);
    let second = check_in_thread(&b.w, &project).id;
    run(&mut b.w, &second);
    complete(&mut b.w, &second);
    // Past the cooldown, and on, short of the next beat.
    let mut after = Vec::new();
    for _ in 0..5 {
        b.w.pass(EVENT_COALESCE_MS);
        let had = check_ins(&b.w, &project).len();
        b.w.tick();
        if check_ins(&b.w, &project).len() > had {
            after.push(told_text(&b.w, &project));
            let opened = check_in_thread(&b.w, &project).id;
            run(&mut b.w, &opened);
            complete(&mut b.w, &opened);
        }
    }
    assert!(!project_row(&b.w, &project).dispatch_pending, "the mark is settled");
    b.done();
    (text, after)
}

/// A slot freed after a check-in was prepared, and before it opened, is not
/// lost with it: that check-in is not told of the work, so Hive is woken for
/// it once the cooldown is past, once. Freed before it was prepared, the
/// digest names the work, and nothing more wakes.
#[test]
fn a_dispatch_pending_beside_a_prepared_check_in_still_wakes_hive_once() {
    let (text, after) = slot_freed_beside_a_prepared_check_in("freed-after", false);
    assert!(!text.contains("Print the kit"), "the premise: prepared before the slot was free: {text}");
    assert_eq!(after.len(), 1, "woken for it, once: {after:?}");
    assert!(after[0].contains("Work came while a check-in ran or just after one") && after[0].contains("Print the kit"), "{}", after[0]);

    let (text, after) = slot_freed_beside_a_prepared_check_in("freed-before", true);
    assert!(text.contains("Print the kit"), "the premise: the digest names it: {text}");
    assert!(after.is_empty(), "told already: {after:?}");
}

/// A prepared check-in names an ask a thread of another project raised about
/// this project's work. That other project is sealed before it opens: the
/// row of the project checked in with never changes, only a wall does, and
/// the digest is prepared again without the ask.
#[test]
fn a_prepared_check_in_never_names_what_was_sealed_since() {
    let mut b = Beside::new("sealed-since");
    let (project, _) = launch(&mut b.w);
    let item = b.w.store.all::<Item>().unwrap().into_iter().find(|i| i.title == "Print the kit").unwrap().id;
    let elsewhere = b.w.project("The merger");
    let theirs = b.w.discussion(&elsewhere, "Merger terms");
    let ask: Command = serde_json::from_value(serde_json::json!({ "name": "ask.raise", "args": {
        "thread": theirs, "item": item, "title": "Print the merger notice too?",
        "context": "The printer has room for one more job this week, before the kit goes out.",
        "parts": [{ "kind": "approve", "action": "Print the notice", "does": "Prints it.", "where": "The printer", "undo": "Bin it." }],
    } }))
    .unwrap();
    b.w.ok(World::agent(&theirs), ask);
    b.w.tick();
    // The other project's own beat is not this test's.
    b.w.ok(b.w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: elsewhere.clone(), minutes: Some(0), skip_when_inactive: None }));

    b.due(&project);
    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    assert!(prepared.told()[0].contains("merger notice"), "the premise: the digest names the ask: {}", prepared.told()[0]);
    b.w.store.offer_check_in(project.clone(), Some(prepared));
    let (row, before) = (project_row(&b.w, &project), check_ins(&b.w, &project).len());
    let vault: CompartmentId = made(&b.w.ok(b.w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault".into(), sealed: true })));
    b.w.ok(b.w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: elsewhere, compartment: Some(vault) }));
    assert_eq!(project_row(&b.w, &project), row, "the premise: nothing of this project's row says so");
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before, "never told across a wall made since");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()], "prepared again");
    b.prepare(&project);
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1);
    assert!(!told_text(&b.w, &project).contains("merger"), "{}", told_text(&b.w, &project));
    b.done();
}

/// Words wiped while a check-in is prepared are not told by it: a board
/// message deleted, or what a retention purge took. A message deleted on
/// another project's board changes nothing here.
#[test]
fn a_prepared_check_in_never_quotes_what_was_wiped_since() {
    let mut b = Beside::new("wiped-since");
    let (project, hive) = launch(&mut b.w);
    let other = b.w.project("Elsewhere");
    let theirs = b.w.hive(&other);
    b.w.ok(b.w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: other.clone(), minutes: Some(0), skip_when_inactive: None }));
    b.w.tick();
    let post = |b: &mut Beside, by: &ThreadId, body: &str| -> u64 {
        let args = BoardPostArgs { channel: Some("dev/hub".into()), body: body.into(), ..BoardPostArgs::default() };
        b.w.ok(World::agent(by), Command::BoardPost(args));
        b.w.store.all::<BoardPost>().unwrap().into_iter().find(|p| p.body == body).expect("posted").seq
    };
    let delete = |project: &ProjectId, seq: u64| Command::BoardDelete(BoardDelete { project: Some(project.clone()), seq, if_revision: None });

    let gone = post(&mut b, &hive, "The door code is 4711");
    let far = post(&mut b, &theirs, "Nothing to do with it");
    b.due(&project);
    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    assert!(prepared.told()[0].contains("4711"), "the premise: the digest quotes it: {}", prepared.told()[0]);
    b.w.store.offer_check_in(project.clone(), Some(prepared));
    let before = check_ins(&b.w, &project).len();
    b.w.ok(b.w.member(), delete(&project, gone));
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before, "never quoted once deleted");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()], "prepared again");
    b.prepare(&project);
    // Another board's message is not this digest's.
    b.w.ok(b.w.member(), delete(&other, far));
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1, "opened all the same");
    assert!(!told_text(&b.w, &project).contains("4711"), "{}", told_text(&b.w, &project));

    // A purge takes the words of an ask the digest names, and withdraws it.
    let ask: Command = serde_json::from_value(serde_json::json!({ "name": "ask.raise", "args": {
        "thread": hive, "title": "Answer Dana in Slack about the lease?",
        "context": "Dana asked in Slack whether the lease is signed; the launch waits on it.",
        "parts": [{ "kind": "approve", "action": "Answer Dana", "does": "Sends it.", "where": "Slack", "undo": "Delete it." }],
    } }))
    .unwrap();
    let Command::AskRaise(mut ask) = ask else { panic!("{ask:?}") };
    ask.retention_sources = vec![RetentionSource { integration_id: "slack".into(), profile_id: None, at: b.w.now }];
    b.w.ok(World::agent(&hive), Command::AskRaise(ask));
    b.due(&project);
    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    assert!(prepared.told()[0].contains("about the lease"), "the premise: the digest names the ask: {}", prepared.told()[0]);
    b.w.store.offer_check_in(project.clone(), Some(prepared));
    let before = check_ins(&b.w, &project).len();
    let purge = RetentionPurge { integration_id: "slack".into(), profile_id: None, before: None, threads: Vec::new(), integration_name: None };
    let purged = b.w.hub(Command::HubRetentionPurge(purge)).unwrap();
    assert_eq!(events_of(&purged.events, EventKind::RetentionPurged).len(), 1, "the premise: something was purged");
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before, "never told once purged");
    assert_eq!(b.w.store.take_check_ins_wanted(), vec![project.clone()], "prepared again");
    b.prepare(&project);
    b.w.tick();
    assert_eq!(check_ins(&b.w, &project).len(), before + 1);
    assert!(!told_text(&b.w, &project).contains("about the lease"), "{}", told_text(&b.w, &project));
    b.done();
}

/// Asks to refresh in a check-in prepared beside the writer: it names what
/// one counted on the writer names, word for word, and the same is kept of
/// it; one answered before it opened is not kept as named.
#[test]
fn a_prepared_check_in_names_and_keeps_the_asks_to_refresh_as_the_writer_does() {
    let mut b = Beside::new("refresh");
    let (project, hive, _) = launch_with_role(&mut b.w);
    b.w.outcome(&project, "The posters");
    let raise = |w: &mut World, title: &str| -> AskId {
        let mut part = PartKind::Approve.example();
        part["id"] = "p1".into();
        let raise = serde_json::json!({ "name": "ask.raise", "args": { "thread": hive, "title": title, "parts": [part], "context": "A thread asks so its work can go on: this ask is a test fixture." } });
        match w.ok(World::agent(&hive), serde_json::from_value(raise).unwrap()).output {
            Output::Created { row } => row.id.parse().unwrap(),
            Output::Raised { ask } => ask.id.clone(),
            other => panic!("{other:?}"),
        }
    };
    let (print, ship) = (raise(&mut b.w, "May we print?"), raise(&mut b.w, "May we ship?"));
    b.w.pass(pill_record::ASK_REFRESH_AGE_MS);
    b.due(&project);
    let twin = b.dir.join("twin.db");
    rusqlite::Connection::open(b.dir.join("record.db")).unwrap().execute("VACUUM INTO ?1", [twin.to_str().unwrap()]).unwrap();
    let mut inline = SqliteStore::open(&twin).unwrap();
    inline.tick(b.w.now).unwrap();

    let prepared = b.reader.prepare_check_in(&project, b.w.now).unwrap().expect("one would open");
    assert!(project_row(&b.w, &project).check_in_ask_refreshed_at.is_empty(), "nothing is kept until it opens");
    b.w.store.offer_check_in(project.clone(), Some(prepared));
    b.w.tick();
    let here = told_text(&b.w, &project);
    assert!(here.contains(pill_record::ASKS_TO_REFRESH_LABEL), "{here}");
    let there = inline.all::<Thread>().unwrap().into_iter().filter(|t| matches!(&t.origin, ThreadOrigin::Hub { why, .. } if why == CHECK_IN)).max_by_key(|t| t.created_rev).expect("the twin's opened");
    let there: String = there.queued.iter().filter(|m| m.id.starts_with(TOLD)).map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    assert_eq!(here, there, "word for word what the writer would have counted");
    let (ours, theirs) = (project_row(&b.w, &project), inline.find::<Project>(project.as_str()).unwrap().unwrap());
    assert_eq!(ours.check_in_ask_refreshed_at, theirs.check_in_ask_refreshed_at);
    assert_eq!(ours.check_in_ask_refreshed_at.keys().collect::<Vec<_>>(), [&print, &ship]);
    assert_eq!((ours.check_in_ask_refresh_at, theirs.check_in_ask_refresh_at), (Some(b.w.now), Some(b.w.now)));
    assert_eq!(ours.periodic_pending.unwrap().asks_to_refresh, theirs.periodic_pending.unwrap().asks_to_refresh);
    drop(inline);

    // Twelve hours on, one is answered between its count and its opening.
    b.w.pass(pill_record::ASK_REFRESH_AGE_MS);
    b.due(&project);
    b.prepare(&project);
    b.w.ok(b.w.member(), serde_json::from_value(serde_json::json!({ "name": "ask.answer", "args": { "ask": print, "part": "p1", "value": { "kind": "yes" }, "through": "the app", "note": "" } })).unwrap());
    b.w.tick();
    let row = project_row(&b.w, &project);
    assert_eq!(row.check_in_ask_refreshed_at.into_iter().collect::<Vec<_>>(), [(ship.clone(), b.w.now)]);
    assert_eq!(row.periodic_pending.unwrap().asks_to_refresh, [ship]);

    // More due than it names: said so, as the writer's own is.
    for n in 0..11 {
        raise(&mut b.w, &format!("May we post {n}?"));
    }
    b.w.pass(pill_record::ASK_REFRESH_AGE_MS);
    b.due(&project);
    b.prepare(&project);
    b.w.tick();
    let row = project_row(&b.w, &project);
    assert_eq!((row.periodic_pending.unwrap().asks_to_refresh.len(), row.check_in_ask_refresh_at), (10, None));
    b.done();
}
