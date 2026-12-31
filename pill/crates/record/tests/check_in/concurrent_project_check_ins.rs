//! #27655: at most one project-wide dispatching Hive check-in at a time.
//! An agent's question while the project's check-in runs opens a side
//! worker told to answer that question alone (HM-1 R4), never one that
//! takes the check-in's place: the project's row keeps pointing at the
//! check-in under way, its pending mark and what it was shown are left as
//! they are, and every dispatch path (periodic, event, micro) coalesces
//! against it until it is done. A check-in under way that is full is never
//! doubled either: what else Hive is told, and an answer for an archived
//! check-in, go to it or wait for it, bounded: past the fold cap it is
//! told once that more came ([`MORE_TOLD_LINE`]), never a line apiece.
//!
//! Run with `cargo test -p pill-record --test check_in concurrent_project_check_ins::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, CHECK_IN, DISPATCH_LINE, EVENT_COALESCE_MS, MORE_TOLD_LINE, QUESTION_ONLY_LINE, REACT_LINE, TOLD};
use serde_json::json;

/// How many lines a check-in not yet taken up is told before more wakes
/// fold into it (`hub::MAX_FOLDED_LINES`).
const MAX_FOLDED_LINES: usize = 24;

/// A Hive turn for another agent calling on it (`reduce::run::AGENT_CALL`).
const AGENT_CALL: u8 = 2;

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The project's hidden workers of its own scope not archived: its
/// check-in and any question's side worker.
fn project_workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| {
            t.project.as_ref() == Some(project)
                && matches!(&t.origin, ThreadOrigin::Hub { why, hidden: true, .. } if why == CHECK_IN)
                && matches!(t.origin.hub_scope(), None | Some(ReactionScope::Project { .. }))
                && t.state != ThreadState::Archived
        })
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

/// Those of them under way (running, waiting for room, or told and not yet
/// taken up) that may sweep the project: any but the side workers named.
fn sweeps_but(w: &World, project: &ProjectId, side: &[ThreadId]) -> Vec<ThreadId> {
    project_workers(w, project)
        .into_iter()
        .filter(|t| !side.contains(&t.id))
        .filter(|t| matches!(t.state, ThreadState::Running | ThreadState::Queued) || !t.queued.is_empty())
        .map(|t| t.id)
        .collect()
}

fn sweeps(w: &World, project: &ProjectId) -> Vec<ThreadId> {
    sweeps_but(w, project, &[])
}

/// The lines the hub told a thread that no turn has taken yet.
fn told_lines(thread: &Thread) -> Vec<String> {
    thread
        .queued
        .iter()
        .filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub))
        .flat_map(|m| m.text.lines().filter_map(|l| l.strip_prefix("- ")).map(str::to_owned).collect::<Vec<_>>())
        .collect()
}

/// Every message waiting in the project's threads taken, as a turn would.
fn drain(w: &mut World, project: &ProjectId) {
    let threads: Vec<Thread> = w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project)).collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
        }
    }
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A thread's turn runs: what waits in it is handed over.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()) }))
        .unwrap()
}

/// The thread a change told Hive in, and whether it opened it.
fn told_in(applied: &Applied) -> (ThreadId, bool) {
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    (told[0].detail["thread"].as_str().unwrap().parse().unwrap(), told[0].detail["opened"].as_bool().unwrap())
}

fn question(thread: &ThreadId, title: &str) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        deliverables: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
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
    })
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn answer(ask: &AskId, words: &str) -> Command {
    Command::AskAnswer(serde_json::from_value(json!({ "ask": ask, "part": "p1", "value": { "kind": "text", "text": words }, "through": "the app", "note": "" })).expect("an answer"))
}

fn set_hive_at_once(w: &mut World, role: &RoleId, at_once: u32) {
    w.ok(
        w.member(),
        Command::RoleUpdate(RoleUpdate {
            stuck_if_silent: None,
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
            context_window: None,
            auto_compact_cold_over: None,
            auto_rotate_over: None,
            prompt_cache_ttl: None,
            source: None,
            text: None,
            clear: Vec::new(),
            auto_dispatch: None,
            reads_only: None,
            target: None,
            speed: None,
        }),
    );
}

/// A project with an outcome and one item ready for its workhorse, filed by
/// its Hive (so nothing is woken for it), nothing waiting to be told.
struct Launch {
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: ThreadId,
}

fn launch(w: &mut World) -> Launch {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    drain(w, &project);
    Launch { project, outcome, workhorse, hive }
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    file
}

/// The schedule's next check-in, opened (told, not yet taken up).
fn scheduled_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(w, project).check_in.expect("a check-in is opened");
    assert_eq!(sweeps(w, project), vec![check_in.clone()]);
    check_in
}

/// The schedule's next check-in, opened and running.
fn running_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    let check_in = scheduled_check_in(w, project);
    run(w, &check_in);
    check_in
}

/// `by`, which holds `item`, says it is stuck on it, for `reason`.
fn say_stuck(w: &mut World, by: &ThreadId, item: &ItemId, reason: &str) -> Applied {
    w.ok(World::agent(by), Command::ItemStuck(ItemStuck { item: item.clone(), reason: reason.into(), epoch: None, retention_sources: Default::default() }))
}

/// The Hive's room for side-by-side workers taken (its `at_once` 1, one
/// item's worker told and not yet taken up), so what comes about an item
/// goes to the project's check-in. Returns the item whose claim's thread
/// is stuck on it, and that thread.
fn take_the_slot(w: &mut World, l: &Launch, check_in: &ThreadId) -> (ItemId, ThreadId) {
    let hive_role = w.project_role(&l.project, ProjectRole::Hive);
    set_hive_at_once(w, &hive_role, 1);
    let (busy, _) = w.file(World::agent(&l.hive), held_for(&l.outcome, "Book the photographer", &l.workhorse));
    let (stuck, _) = w.file(World::agent(&l.hive), held_for(&l.outcome, "Print the banners", &l.workhorse));
    let one = w.thread_in(&l.project, &l.workhorse, "Photographer");
    let two = w.thread_in(&l.project, &l.workhorse, "Printer");
    w.claim(&one, &busy, HOUR).unwrap();
    w.claim(&two, &stuck, HOUR).unwrap();
    // The item's own worker takes the Hive's one slot.
    let (scoped, opened) = told_in(&say_stuck(w, &one, &busy, "Reason 0"));
    assert!(opened && &scoped != check_in);
    assert!(matches!(thread_row(w, &scoped).origin.hub_scope(), Some(ReactionScope::Item { .. })));
    (stuck, two)
}

/// [`take_the_slot`], then the project's check-in told until it is full,
/// each line coalescing into it.
fn fill(w: &mut World, l: &Launch, check_in: &ThreadId) -> (ItemId, ThreadId) {
    let (stuck, two) = take_the_slot(w, l, check_in);
    let mut n = 1;
    while told_lines(&thread_row(w, check_in)).len() < MAX_FOLDED_LINES {
        assert_eq!(told_in(&say_stuck(w, &two, &stuck, &format!("Reason {n}"))), (check_in.clone(), false), "line {n}");
        n += 1;
        assert!(n < 100, "the check-in never filled");
    }
    assert!(!project_row(w, &l.project).dispatch_pending, "everything was told so far");
    (stuck, two)
}

/// Where a thread waiting for room stands: what its turn is for.
fn priority_of(w: &World, thread: &ThreadId) -> Option<u8> {
    let key = Runner::Thread { thread: thread.clone() }.key();
    w.store.queue_order().unwrap().into_iter().find(|e| e.who.key() == key).unwrap_or_else(|| panic!("{thread} waits in the queue")).priority
}

// ------------------------------------------------------------ questions

/// Two agents ask while the project's check-in runs: each question opens a
/// side worker told only to answer it, never the reaction's standing line;
/// the project's row keeps the running check-in, its pending mark and what
/// it was shown. Once the side workers are done and the check-in still
/// runs, periodic, event and micro dispatch all coalesce against it, and
/// once it ends one fresh check-in follows: never two side by side.
#[test]
fn questions_while_the_check_in_runs_open_side_workers_never_a_second_check_in() {
    let mut w = World::new();
    let l = launch(&mut w);
    let c1 = running_check_in(&mut w, &l.project);
    let before = project_row(&w, &l.project);
    assert_eq!(before.check_in, Some(c1.clone()));
    assert!(!before.check_in_shown.is_empty(), "the schedule's check-in was shown what is ready");

    let quotes = w.thread(Some(&l.project), "Print quotes");
    let venue = w.thread(Some(&l.project), "Venue scouting");
    let mut side = Vec::new();
    let mut asks = Vec::new();
    for (asker, title, said) in [(&quotes, "Matte or gloss?", "A question from Print quotes"), (&venue, "Which hall?", "A question from Venue scouting")] {
        let asked = w.ok(World::agent(asker), question(asker, title));
        let (q, opened) = told_in(&asked);
        assert!(opened && q != c1 && !side.contains(&q), "a side worker of its own");
        let ask = raised(&asked);
        assert_eq!(ask.for_hive, Some(q.clone()));
        let row = thread_row(&w, &q);
        assert!(row.origin.is_hidden_hub());
        assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: l.project.clone() }));
        let lines = told_lines(&row);
        assert_eq!(lines[..2], [said, QUESTION_ONLY_LINE], "{lines:?}");
        assert!(!lines.iter().any(|l| l == REACT_LINE || l == DISPATCH_LINE), "never a sweep: {lines:?}");
        assert!(!told_lines(&thread_row(&w, &c1)).iter().any(|l| l == said), "the running check-in is not told it");
        let now = project_row(&w, &l.project);
        assert_eq!(now.check_in, Some(c1.clone()), "the running check-in stays the project's");
        assert_eq!(now.dispatch_pending, before.dispatch_pending);
        assert_eq!(now.check_in_shown, before.check_in_shown);
        side.push(q);
        asks.push(ask.id);
    }
    assert_eq!(sweeps_but(&w, &l.project, &side), vec![c1.clone()], "one sweep");

    // Both side workers answer and are done; the check-in still runs.
    for (q, ask) in side.iter().zip(&asks) {
        run(&mut w, q);
        w.ok(World::agent(q), answer(ask, "Matte"));
        end(&mut w, q, HowEnded::Completed);
    }
    assert_eq!(thread_row(&w, &c1).state, ThreadState::Running);
    assert_eq!(project_row(&w, &l.project).check_in, Some(c1.clone()));

    // Periodic: counted into it, nothing opened beside it.
    w.pass(10 * MINUTE);
    let tick = w.tick();
    let beats = events_of(&tick, EventKind::ProjectHiveCheckedIn);
    assert_eq!(beats.len(), 1, "{tick:?}");
    assert_eq!(beats[0].detail["opened"], false, "{:?}", beats[0].detail);
    assert_eq!(beats[0].detail["coalesced"], "running", "{:?}", beats[0].detail);
    assert!(events_of(&tick, EventKind::HiveTold).iter().all(|e| e.detail["opened"] == false), "{tick:?}");
    assert_eq!(sweeps_but(&w, &l.project, &side), vec![c1.clone()]);
    // An event: a new task's own worker may open, never the project's.
    let (fresh, _) = w.file(w.member(), held_for(&l.outcome, "Order the banners", &l.workhorse));
    assert_eq!(sweeps_but(&w, &l.project, &side), vec![c1.clone()]);
    assert_eq!(project_row(&w, &l.project).check_in, Some(c1.clone()));
    // Micro: repeated sandbox failures wait for it.
    for n in 0..3 {
        let failed = w.hub(command(
            "hub.sandbox_job_failed",
            json!({ "project": l.project, "job": format!("job_01JD000000000000000000000{n}"), "queue": "Sandbox queue: total 4/4 (6 queued, longest wait 900s)" }),
        ));
        let failed = failed.unwrap();
        assert!(events_of(&failed.events, EventKind::ProjectMicroCheckIn).is_empty(), "{:?}", failed.events);
    }
    assert_eq!(sweeps_but(&w, &l.project, &side), vec![c1.clone()]);
    assert!(project_row(&w, &l.project).dispatch_pending, "what came waits for it");

    // Done: a single fresh check-in follows.
    end(&mut w, &c1, HowEnded::Completed);
    w.pass(EVENT_COALESCE_MS);
    w.tick();
    let after = project_row(&w, &l.project);
    let c2 = after.check_in.clone().expect("a check-in");
    assert_ne!(c2, c1);
    assert!(!after.dispatch_pending);
    assert_eq!(sweeps_but(&w, &l.project, &side), vec![c2.clone()], "one sweep at a time");
    assert!(told_lines(&thread_row(&w, &c2)).join("\n").contains(fresh.as_str()));
}

/// The P2-2 regression: a question's side worker waiting for the Hive's
/// one room (its `at_once` 1, the check-in running in it) stands as an
/// agent calling on Hive, never as maintenance: its standing line
/// ([`QUESTION_ONLY_LINE`]) says what to do, not what the turn is for.
#[test]
fn a_questions_side_worker_waits_as_an_agents_call() {
    let mut w = World::new();
    let l = launch(&mut w);
    let hive_role = w.project_role(&l.project, ProjectRole::Hive);
    set_hive_at_once(&mut w, &hive_role, 1);
    let c1 = running_check_in(&mut w, &l.project);
    let quotes = w.thread(Some(&l.project), "Print quotes");
    let (q, opened) = told_in(&w.ok(World::agent(&quotes), question(&quotes, "Matte or gloss?")));
    assert!(opened && q != c1);
    assert_eq!(told_lines(&thread_row(&w, &q))[1], QUESTION_ONLY_LINE);
    let wanted = w.hub(wants(&q)).unwrap();
    assert!(matches!(wanted.output, Output::Queued { .. }), "the check-in holds the one room: {:?}", wanted.output);
    assert_eq!(priority_of(&w, &q), Some(AGENT_CALL));
    assert_eq!(project_row(&w, &l.project).check_in, Some(c1));
}

/// The project's check-in under way is full and not running (told, not yet
/// taken up): an agent's question still never waits on it (HM-1 R4), nor
/// is it doubled: a side worker opens, told only to answer that question,
/// and the project's row keeps the full one and what it was shown.
#[test]
fn a_question_while_the_check_in_is_full_opens_a_side_worker() {
    let mut w = World::new();
    let l = launch(&mut w);
    let c1 = scheduled_check_in(&mut w, &l.project);
    fill(&mut w, &l, &c1);
    let quotes = w.thread(Some(&l.project), "Print quotes");
    let before = project_row(&w, &l.project);
    let lines = told_lines(&thread_row(&w, &c1));
    assert_ne!(thread_row(&w, &c1).state, ThreadState::Running, "the premise: not yet taken up");

    let asked = w.ok(World::agent(&quotes), question(&quotes, "Matte or gloss?"));
    let (q, opened) = told_in(&asked);
    assert!(opened && q != c1, "a side worker of its own");
    assert_eq!(raised(&asked).for_hive, Some(q.clone()));
    let row = thread_row(&w, &q);
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Project { project: l.project.clone() }));
    let said = told_lines(&row);
    assert_eq!(said[..2], ["A question from Print quotes", QUESTION_ONLY_LINE], "{said:?}");
    assert!(!said.iter().any(|l| l == REACT_LINE || l == DISPATCH_LINE), "never a sweep: {said:?}");
    let now = project_row(&w, &l.project);
    assert_eq!(now.check_in, Some(c1.clone()), "the full check-in stays the project's");
    assert_eq!(now.check_in_shown, before.check_in_shown);
    assert_eq!(told_lines(&thread_row(&w, &c1)), lines, "the full one is told no more");
    assert_eq!(sweeps_but(&w, &l.project, &[q]), vec![c1]);
}

// ------------------------------------------------------------ full

/// The project's check-in under way is full (told and not yet taken up, or
/// running with as many lines waiting): what else Hive is told about the
/// project waits for it (pending), never opening a second check-in beside
/// it nor taking its place, and it is told once, and once only, that more
/// came ([`MORE_TOLD_LINE`]): bounded however many more come.
#[test]
fn a_full_check_in_under_way_is_told_once_that_more_came() {
    for running in [false, true] {
        let mut w = World::new();
        let l = launch(&mut w);
        let c1 = if running { running_check_in(&mut w, &l.project) } else { scheduled_check_in(&mut w, &l.project) };
        let (stuck, by) = fill(&mut w, &l, &c1);
        assert_eq!(thread_row(&w, &c1).state == ThreadState::Running, running, "the premise");
        let lines = told_lines(&thread_row(&w, &c1));
        assert!(lines.len() >= MAX_FOLDED_LINES, "full: {}", lines.len());

        for reason in ["Overflow one", "Overflow two", "Overflow three"] {
            let more = say_stuck(&mut w, &by, &stuck, reason);
            let told = events_of(&more.events, EventKind::HiveTold);
            assert_eq!(told.len(), 1, "{running} {reason}: {:?}", more.events);
            assert_eq!(told[0].detail["thread"], c1.as_str(), "{running} {reason}");
            assert_eq!(told[0].detail["opened"], false, "{running} {reason}");
            assert_eq!(told[0].detail["coalesced"], true, "{running} {reason}: {:?}", told[0].detail);
            assert!(events_of(&more.events, EventKind::ThreadCreated).is_empty(), "{running} {reason}: {:?}", more.events);
            let row = project_row(&w, &l.project);
            assert_eq!(row.check_in, Some(c1.clone()), "{running} {reason}");
            assert!(row.dispatch_pending, "{running} {reason}: a check-in follows once it is done");
            let now = told_lines(&thread_row(&w, &c1));
            assert_eq!(now.len(), lines.len() + 1, "{running} {reason}: one line more, once: {now:?}");
            assert_eq!(now[..lines.len()], lines[..], "{running} {reason}");
            assert_eq!(now.iter().filter(|l| *l == MORE_TOLD_LINE).count(), 1, "{running} {reason}: {now:?}");
        }
        assert_eq!(sweeps(&w, &l.project), vec![c1], "{running}");
    }
}

/// The project's check-in runs, blocked on an ask of its own, with room
/// left: what else Hive is told about the project is queued on it word for
/// word for its next turn (never coalesced), the project marked pending,
/// and never a second check-in beside it.
#[test]
fn a_running_check_in_blocked_on_its_own_ask_is_told_for_its_next_turn() {
    let mut w = World::new();
    let l = launch(&mut w);
    let c1 = running_check_in(&mut w, &l.project);
    let (stuck, by) = take_the_slot(&mut w, &l, &c1);
    let mut blocking = question(&c1, "Which budget?");
    if let Command::AskRaise(raise) = &mut blocking {
        raise.blocking = true;
    }
    w.ok(World::agent(&c1), blocking);
    assert_eq!(thread_row(&w, &c1).state, ThreadState::Running, "the premise: it runs");
    let before = told_lines(&thread_row(&w, &c1));
    assert!(before.len() < MAX_FOLDED_LINES, "the premise: room left");

    let more = say_stuck(&mut w, &by, &stuck, "Waiting on the printer");
    let told = events_of(&more.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", more.events);
    assert_eq!(told[0].detail["thread"], c1.as_str());
    assert_eq!(told[0].detail["opened"], false);
    assert!(told[0].detail.get("coalesced").is_none(), "told word for word: {:?}", told[0].detail);
    assert!(events_of(&more.events, EventKind::ThreadCreated).is_empty(), "{:?}", more.events);
    let now = told_lines(&thread_row(&w, &c1));
    assert!(now.len() > before.len(), "{now:?}");
    assert_eq!(now[..before.len()], before[..], "{now:?}");
    assert_eq!(now[before.len()], "Stuck: Print the banners", "told word for word: {now:?}");
    assert!(!now.iter().any(|l| l == MORE_TOLD_LINE), "{now:?}");
    let row = project_row(&w, &l.project);
    assert_eq!(row.check_in, Some(c1.clone()));
    assert!(row.dispatch_pending, "a check-in follows once it is done");
    assert_eq!(sweeps(&w, &l.project), vec![c1]);
}

/// An answer for an archived check-in of the project's while the check-in
/// under way is full goes to that one, with its files, never to a second
/// check-in beside it.
#[test]
fn an_answer_for_an_archived_check_in_goes_to_the_full_one_under_way() {
    let mut w = World::new();
    let l = launch(&mut w);
    let (first, ask) = file_asker(&mut w, &l.project);
    let c1 = scheduled_check_in(&mut w, &l.project);
    assert_ne!(c1, first);
    fill(&mut w, &l, &c1);

    let contract = contract();
    let value = AnswerValue::Files { files: vec![contract.id.clone()], stored: vec![StoredFile::from(&contract)] };
    let answered = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: vec![contract.clone()], ask, part: "p1".into(), value, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    assert!(events_of(&answered.events, EventKind::ThreadCreated).is_empty(), "{:?}", answered.events);
    assert_eq!(project_row(&w, &l.project).check_in, Some(c1.clone()));
    let row = thread_row(&w, &c1);
    let lines = told_lines(&row);
    assert!(lines.iter().any(|l| l.starts_with(&format!("An answer came for an earlier check-in ({first}): "))), "{lines:?}");
    assert!(!lines.iter().any(|l| l == DISPATCH_LINE), "it says what to do already: {lines:?}");
    let files: Vec<AttachmentId> = row.queued.iter().flat_map(|m| m.attachments.iter().map(|a| a.id.clone())).collect();
    assert_eq!(files, vec![contract.id]);
    assert_eq!(sweeps(&w, &l.project), vec![c1]);
}

/// A check-in that asked for a file, archived by the member once its turn
/// ended.
fn file_asker(w: &mut World, project: &ProjectId) -> (ThreadId, AskId) {
    let check_in = running_check_in(w, project);
    let part: NewPart = serde_json::from_value(json!({"id": "p1", "kind": "file", "question": "Upload the venue contract"})).unwrap();
    let ask: AskId = made(&w.ok(
        World::agent(&check_in),
        Command::AskRaise(AskRaise {
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            deliverables: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(check_in.clone()),
            to: None,
            title: "The venue contract".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![part],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    end(w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    (check_in, ask)
}

fn contract() -> AttachmentMeta {
    AttachmentMeta {
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FC3".parse().unwrap(),
        sha256: "cd".repeat(32),
        size: 4_096,
        mime: "application/pdf".into(),
        declared_mime: None,
        name: "contract.pdf".into(),
        class: AttachmentClass::Pdf,
        dims: None,
        pages: None,
        encrypted: false,
        runs_at: None,
        path: "attachments/contract.pdf".into(),
        derivatives: Vec::new(),
    }
}

// ------------------------------------------------------------ reroute

/// The project's last check-in, its turn ended and archived by the member.
fn archived_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    let check_in = running_check_in(w, project);
    end(w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    check_in
}

/// Another thread writes to an archived check-in of the project's while
/// the one under way may not be told (full and not yet taken up, or
/// running blocked on its own ask): its message goes to that one
/// (`hub::reroute_archived_check_in`), never to a second check-in opened
/// beside it nor in its place.
#[test]
fn a_message_to_an_archived_check_in_goes_to_the_one_under_way() {
    for blocked in [false, true] {
        let mut w = World::new();
        let l = launch(&mut w);
        let c0 = archived_check_in(&mut w, &l.project);
        let c1 = if blocked {
            let c1 = running_check_in(&mut w, &l.project);
            let mut blocking = question(&c1, "Which budget?");
            if let Command::AskRaise(raise) = &mut blocking {
                raise.blocking = true;
            }
            w.ok(World::agent(&c1), blocking);
            assert_eq!(thread_row(&w, &c1).state, ThreadState::Running, "the premise: it runs");
            c1
        } else {
            let c1 = scheduled_check_in(&mut w, &l.project);
            fill(&mut w, &l, &c1);
            c1
        };
        assert_ne!(c0, c1);
        let before = project_row(&w, &l.project);
        let notes = w.thread(Some(&l.project), "Notes");

        let sent = w.ok(World::agent(&notes), Command::ThreadSend(ThreadText { thread: c0.clone(), text: "Notes drafted.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
        assert!(events_of(&sent.events, EventKind::ThreadCreated).is_empty(), "blocked {blocked}: {:?}", sent.events);
        let queued = events_of(&sent.events, EventKind::ThreadMessageQueued);
        assert_eq!(queued.len(), 1, "blocked {blocked}: {:?}", sent.events);
        assert_eq!(queued[0].detail["rerouted_from"], json!(c0.to_string()), "blocked {blocked}");
        assert_eq!(queued[0].row.id, c1.to_string(), "blocked {blocked}: the one under way takes it");
        let after = project_row(&w, &l.project);
        assert_eq!(after.check_in, Some(c1.clone()), "blocked {blocked}: the one under way stays the project's");
        assert_eq!(after.dispatch_pending, before.dispatch_pending, "blocked {blocked}");
        assert_eq!(after.check_in_shown, before.check_in_shown, "blocked {blocked}");
        assert_eq!(sweeps(&w, &l.project), vec![c1], "blocked {blocked}");
    }
}

// ------------------------------------------------------------ its own claim

/// The running check-in, blocked on its own ask, holds the claim on an item
/// that waits on the member's go, with no room for one more worker side by
/// side. Once given, the check-in under way is the one that would hear what
/// Hive is told of it too, so it is told once, that its item is unblocked
/// (`hub::item_heard_by`), and no second check-in opens.
#[test]
fn a_blocked_check_in_under_way_hears_once_that_its_own_item_is_unblocked() {
    let mut w = World::new();
    let l = launch(&mut w);
    let c1 = running_check_in(&mut w, &l.project);
    take_the_slot(&mut w, &l, &c1);
    let hive_role = w.project_role(&l.project, ProjectRole::Hive);
    let (own, _) = w.file(World::agent(&l.hive), held_for(&l.outcome, "Settle the scope", &hive_role));
    w.claim(&c1, &own, HOUR).unwrap();
    let set = HoldSet { id: None, reason: "Waits on the venue".into(), releases: Releases::Go { member: None }, items: vec![own.clone()], retention_sources: Vec::new() };
    let go: HoldId = made(&w.ok(w.member(), Command::HoldSet(set)));
    assert_eq!(w.item(&own).open_waits().count(), 1, "the premise: it waits");
    let mut blocking = question(&c1, "Which budget?");
    if let Command::AskRaise(raise) = &mut blocking {
        raise.blocking = true;
    }
    w.ok(World::agent(&c1), blocking);
    let before = told_lines(&thread_row(&w, &c1));

    let released = w.ok(w.member(), Command::HoldRelease(OnHold { hold: go }));
    assert_eq!(w.item(&own).open_waits().count(), 0, "the premise: unblocked");
    let now = told_lines(&thread_row(&w, &c1));
    let of_it: Vec<&String> = now[before.len()..].iter().filter(|line| line.contains("Settle the scope")).collect();
    assert_eq!(of_it.len(), 1, "told once: {now:?}");
    assert!(of_it[0].starts_with("Unblocked: "), "{now:?}");
    assert!(events_of(&released.events, EventKind::HiveTold).is_empty(), "never as Hive's word too: {:?}", released.events);
    let threads = events_of(&released.events, EventKind::ThreadCreated);
    assert!(threads.is_empty(), "{:?}", released.events);
    assert_eq!(project_row(&w, &l.project).check_in, Some(c1.clone()));
    assert_eq!(sweeps(&w, &l.project), vec![c1]);
}
