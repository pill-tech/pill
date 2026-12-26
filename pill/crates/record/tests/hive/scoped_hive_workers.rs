//! Scoped hidden Hive workers (HM-2): each hidden worker the hub opens
//! reacts to one scope, an item, an outcome or the project as a whole.
//! Events on one scope fold into that scope's worker; events on distinct
//! items and outcomes open workers side by side, never held behind another
//! scope's worker or its cooldown, as many as the Hive role's room lets
//! run. The project's own check-in (its schedule, a slot freed, work that
//! waited) keeps its scope and never blocks, nor is blocked by, the others.
//! Also the HM-1 residuals folded in: a missing thread never fails what
//! settles it (R2), a warm worker held only by an ask raised for it
//! archives once another Hive thread settles that ask (R3, #3250), and a
//! worker blocked on an ask never stalls its scope (R4).
//!
//! Run with `cargo test -p pill-record --test hive scoped_hive_workers::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CHECK_IN, CHECK_IN_LINE, EVENT_COALESCE_MS, DISPATCH_LINE, FAILED, REACT_LINE, SCOPED_FANOUT, TOLD};

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

/// The project's live hidden workers, oldest first.
fn workers(w: &World, project: &ProjectId) -> Vec<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all
}

fn item_scope(item: &ItemId) -> ReactionScope {
    ReactionScope::Item { item: item.clone() }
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

/// The one `hive.told` a change brought: the thread, and whether it opened.
fn told_in(applied: &Applied) -> (ThreadId, bool) {
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    (told[0].detail["thread"].as_str().unwrap().parse().unwrap(), told[0].detail["opened"].as_bool().unwrap())
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap()
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    // Hive places it: these tests are of Hive's dispatch, which hub-direct
    // dispatch (HM-3, `tests/hive/auto_dispatch.rs`) leaves to opted-out items.
    file.auto_dispatch = Some(false);
    file
}

/// The member files an item: the change and the item.
fn member_files(w: &mut World, file: ItemFile) -> (ItemId, Applied) {
    let applied = w.ok(w.member(), Command::ItemFile(file));
    match &applied.output {
        Output::Filed { item, .. } => (item.clone(), applied),
        other => panic!("filing gave {other:?}"),
    }
}

fn release(w: &mut World, thread: &ThreadId, item: &ItemId) -> Applied {
    w.ok(World::agent(thread), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }))
}

fn question(thread: &ThreadId, title: &str, blocking: bool) -> Command {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: None,
        thread: Some(thread.clone()),
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking,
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
    Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.clone(),
        part: "p1".into(),
        value: AnswerValue::Text { text: words.into() },
        through: "the thread".into(),
        note: String::new(),
        expect_rev: None,
    })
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
            text: None,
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
        }),
    );
}

/// A project with an outcome, its workhorse and a Hive discussion, nothing
/// waiting to be told.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId, ThreadId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    (project, outcome, workhorse, hive)
}

// ------------------------------------------------------------ serde

/// A hub thread's origin keeps its scope through a round trip; one written
/// before scopes reads as having none (the project's), and a row written
/// now still reads where `scope` is unknown (a rollback drops it).
#[test]
fn a_scope_survives_a_round_trip_and_older_rows_read_without_one() {
    let item: ItemId = "itm_01HZZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
    let origin = ThreadOrigin::Hub { why: CHECK_IN.into(), hidden: true, scope: Some(item_scope(&item)) };
    let json = serde_json::to_value(&origin).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "kind": "hub", "why": CHECK_IN, "hidden": true, "scope": { "kind": "item", "item": item.to_string() } })
    );
    let back: ThreadOrigin = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back, origin);
    assert_eq!(back.hub_scope(), Some(&item_scope(&item)));

    // From before scopes, and from before hidden check-ins.
    let old: ThreadOrigin = serde_json::from_value(serde_json::json!({ "kind": "hub", "why": CHECK_IN, "hidden": true })).unwrap();
    assert_eq!(old, ThreadOrigin::Hub { why: CHECK_IN.into(), hidden: true, scope: None });
    assert_eq!(old.hub_scope(), None);
    let older: ThreadOrigin = serde_json::from_value(serde_json::json!({ "kind": "hub", "why": "A wake" })).unwrap();
    assert_eq!(older, ThreadOrigin::Hub { why: "A wake".into(), hidden: false, scope: None });
    // A discussion is written as it was before scopes.
    assert_eq!(serde_json::to_value(&older).unwrap(), serde_json::json!({ "kind": "hub", "why": "A wake" }));

    // A build from before scopes reads a row written now, the scope aside.
    #[derive(serde::Deserialize, Debug, PartialEq)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    enum Before {
        Hub {
            why: String,
            #[serde(default)]
            hidden: bool,
        },
    }
    let rolled_back: Before = serde_json::from_value(json).unwrap();
    assert_eq!(rolled_back, Before::Hub { why: CHECK_IN.into(), hidden: true });

    for scope in [
        ReactionScope::Outcome { outcome: "out_01HZZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap() },
        ReactionScope::Project { project: "prj_01HZZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap() },
    ] {
        let back: ReactionScope = serde_json::from_value(serde_json::to_value(&scope).unwrap()).unwrap();
        assert_eq!(back, scope);
    }
    assert_eq!(ThreadOrigin::Thread { thread: "thr_01HZZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap() }.hub_scope(), None);
}

// ------------------------------------------------------------ fan-out

/// Five items filed ready, on five distinct items, open five workers at
/// once, while the project's own check-in runs: none waits behind it,
/// behind another item's worker, or behind a cooldown. Each is named for
/// its item and linked to its outcome; the project's check-in and its
/// pending mark are left as they were.
#[test]
fn five_items_fan_out_to_five_workers_at_once() {
    let mut w = World::new();
    let (launch, outcome, workhorse, hive) = launch(&mut w);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(&w, &launch).check_in.expect("the schedule opened a check-in");
    assert_eq!(thread_row(&w, &check_in).origin.hub_scope(), Some(&ReactionScope::Project { project: launch.clone() }));
    run(&mut w, &check_in);

    let mut opened = Vec::new();
    for n in 1..=5 {
        let (item, filed) = member_files(&mut w, held_for(&outcome, &format!("Task {n}"), &workhorse));
        let (thread, fresh) = told_in(&filed);
        assert!(fresh, "task {n} opened its own worker");
        let told = events_of(&filed.events, EventKind::HiveTold)[0];
        assert_eq!(told.detail["scope"], serde_json::json!({ "kind": "item", "item": item.to_string() }));
        let made = events_of(&filed.events, EventKind::ThreadCreated);
        assert_eq!(made[0].detail["scope"], serde_json::json!({ "kind": "item", "item": item.to_string() }));
        let row = thread_row(&w, &thread);
        assert_eq!(row.origin.hub_scope(), Some(&item_scope(&item)));
        assert!(row.origin.is_hidden_hub());
        assert_eq!(row.title, format!("Hive: Task {n}"));
        assert_eq!(row.outcomes, vec![outcome.clone()]);
        opened.push(thread);
    }
    let mut distinct = opened.clone();
    distinct.sort();
    distinct.dedup();
    assert_eq!(distinct.len(), 5, "five workers, one per task");
    assert_eq!(workers(&w, &launch).len(), 6, "five beside the running check-in");
    let project = project_row(&w, &launch);
    assert_eq!(project.check_in, Some(check_in.clone()), "the project's check-in is still its own");
    assert!(!project.dispatch_pending, "nothing waits for the check-in");

    // A worker that is done archives; the next task opens at once, no
    // cooldown between scopes.
    run(&mut w, &opened[0]);
    end(&mut w, &opened[0]);
    assert_eq!(thread_row(&w, &opened[0]).state, ThreadState::Archived);
    let (_, filed) = member_files(&mut w, held_for(&outcome, "Task 6", &workhorse));
    assert!(told_in(&filed).1, "opened at once");
}

/// The Hive role's room holds how many scoped workers fan out: up to its
/// `at_once`, each task its own; past it, what comes goes to the project's
/// check-in instead, which waits in the queue for room and starts as a slot
/// frees.
#[test]
fn the_hive_roles_room_holds_scoped_workers_running_at_once() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    set_hive_at_once(&mut w, &hive_role, 2);
    let mut filed = Vec::new();
    let opened: Vec<ThreadId> = (1..=3)
        .map(|n| {
            let (item, applied) = member_files(&mut w, held_for(&outcome, &format!("Task {n}"), &workhorse));
            filed.push(item);
            told_in(&applied).0
        })
        .collect();
    assert_eq!(thread_row(&w, &opened[0]).origin.hub_scope(), Some(&item_scope(&filed[0])));
    assert_eq!(thread_row(&w, &opened[1]).origin.hub_scope(), Some(&item_scope(&filed[1])));
    assert_eq!(thread_row(&w, &opened[2]).origin.hub_scope(), Some(&ReactionScope::Project { project: launch.clone() }), "no room for a third");
    assert_eq!(project_row(&w, &launch).check_in, Some(opened[2].clone()));
    run(&mut w, &opened[0]);
    run(&mut w, &opened[1]);
    let third = w.hub(wants(&opened[2])).unwrap();
    assert!(matches!(third.output, Output::Queued { .. }), "{:?}", third.output);
    let running = workers(&w, &launch).iter().filter(|t| t.state == ThreadState::Running).count();
    assert_eq!(running, 2);
    end(&mut w, &opened[0]);
    assert_eq!(thread_row(&w, &opened[0]).state, ThreadState::Archived);
    assert_eq!(thread_row(&w, &opened[2]).state, ThreadState::Running, "room freed: it starts");
}

/// With no `at_once` on the Hive role, workers fan out side by side up to
/// [`SCOPED_FANOUT`]; a burst past that (a plan filed at once) goes to the
/// project's check-in, which names what is ready, never one worker each.
#[test]
fn a_burst_past_the_fan_out_goes_to_the_projects_check_in() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let fan = SCOPED_FANOUT as usize;
    for n in 1..=fan + 5 {
        let (_, filed) = member_files(&mut w, held_for(&outcome, &format!("Task {n}"), &workhorse));
        if n <= fan + 1 {
            let (thread, opened) = told_in(&filed);
            assert!(opened, "task {n}");
            let scope = thread_row(&w, &thread).origin.hub_scope().cloned();
            if n <= fan {
                assert!(matches!(scope, Some(ReactionScope::Item { .. })), "task {n}: {scope:?}");
            } else {
                assert_eq!(scope, Some(ReactionScope::Project { project: launch.clone() }), "task {n}");
            }
        } else {
            // Folded into the project's check-in, waiting for its turn.
            assert!(events_of(&filed.events, EventKind::ThreadCreated).is_empty(), "task {n}");
        }
    }
    assert_eq!(workers(&w, &launch).len(), fan + 1, "one for each of the first, one check-in for the rest");
    let check_in = project_row(&w, &launch).check_in.unwrap();
    let lines = told_lines(&thread_row(&w, &check_in));
    assert!(lines.iter().any(|l| l.starts_with("Ready, unclaimed, with room:")), "{lines:?}");
    for n in fan + 1..=fan + 5 {
        assert!(lines.iter().any(|l| l.starts_with(&format!("Filed, and nobody has it: Task {n} "))), "task {n}: {lines:?}");
    }
    // A worker done frees room: the next task has its own again.
    let done = workers(&w, &launch)[0].id.clone();
    run(&mut w, &done);
    end(&mut w, &done);
    let (_, filed) = member_files(&mut w, held_for(&outcome, "One more", &workhorse));
    let (thread, opened) = told_in(&filed);
    assert!(opened && matches!(thread_row(&w, &thread).origin.hub_scope(), Some(ReactionScope::Item { .. })));
}

/// A worker whose turn failed keeps its message back at the head of its
/// queue (`failed-`) to try again, yet takes none of the Hive's room for
/// workers side by side: told nothing new, it is not under way, and the
/// next distinct task still has a worker of its own.
#[test]
fn a_worker_whose_turn_failed_frees_its_fan_out_room() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    set_hive_at_once(&mut w, &hive_role, 1);
    let (_, filed) = member_files(&mut w, held_for(&outcome, "Task 1", &workhorse));
    let (first, _) = told_in(&filed);
    let took = thread_row(&w, &first).queued[0].text.clone();
    run(&mut w, &first);
    let turn = thread_row(&w, &first).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: first.clone(), turn, how: HowEnded::Failed, reason: Some("the harness went away".into()) })).unwrap();
    // The runner puts the message its turn took back at the head, to try
    // again (as `hub.steer_folded` with `front` and `failed`).
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(first.clone(), took, Actor::Hub, Vec::new(), None) })).unwrap();
    let failed = thread_row(&w, &first);
    assert!(matches!(failed.state, ThreadState::Warm | ThreadState::Asleep), "{:?}", failed.state);
    assert!(failed.queued.first().is_some_and(|m| m.id.starts_with(FAILED)), "{:?}", failed.queued);
    assert!(told_lines(&failed).is_empty(), "nothing new told: {:?}", failed.queued);

    let (second, filed) = member_files(&mut w, held_for(&outcome, "Task 2", &workhorse));
    let (thread, opened) = told_in(&filed);
    assert!(opened && thread != first);
    assert_eq!(thread_row(&w, &thread).origin.hub_scope(), Some(&item_scope(&second)), "its own worker, not the project's check-in");
    assert!(project_row(&w, &launch).check_in.is_none());
}

// ------------------------------------------------------------ coalescing

/// Events on the same item fold into its one worker: waiting for its turn,
/// and while it runs (queued for its next turn, never steered). Bursts on
/// the same outcome fold into the outcome's. The project's schedule opens
/// a check-in of its own beside them, and a new item opens its worker while
/// that check-in runs.
#[test]
fn bursts_on_one_scope_fold_into_its_worker_and_the_schedule_stands_apart() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let worker = w.thread(Some(&launch), "Worker");
    let (photos, filed) = member_files(&mut w, held_for(&outcome, "The photos", &workhorse));
    let (scoped, _) = told_in(&filed);

    // Taken and let go of before its worker runs: the same worker.
    w.claim(&worker, &photos, HOUR).unwrap();
    let (again, fresh) = told_in(&release(&mut w, &worker, &photos));
    assert_eq!((again.clone(), fresh), (scoped.clone(), false));
    let lines = told_lines(&thread_row(&w, &scoped));
    assert!(lines.iter().any(|l| l.starts_with("Filed, and nobody has it: The photos")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("Let go of, and nobody has it: The photos")), "{lines:?}");
    assert_eq!(workers(&w, &launch).len(), 1);

    // While it runs: queued for its next turn, never steered into this one.
    run(&mut w, &scoped);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Running);
    w.claim(&worker, &photos, HOUR).unwrap();
    let let_go = release(&mut w, &worker, &photos);
    assert_eq!(told_in(&let_go), (scoped.clone(), false));
    assert!(events_of(&let_go.events, EventKind::ThreadSteered).is_empty(), "{:?}", let_go.events);
    let waiting = thread_row(&w, &scoped);
    let lines = told_lines(&waiting);
    assert!(lines.iter().any(|l| l.starts_with("Let go of")), "{lines:?}");
    assert!(lines.contains(&DISPATCH_LINE.to_owned()), "its next turn is told what to do: {lines:?}");
    assert_eq!(workers(&w, &launch).len(), 1);

    // The same outcome resumed twice: one worker for it.
    let park = |w: &mut World| w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: outcome.clone(), wake: None }));
    let resume = |w: &mut World| w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    member_files(&mut w, held_for(&outcome, "The copy", &workhorse));
    park(&mut w);
    let (for_outcome, fresh) = told_in(&resume(&mut w));
    assert!(fresh);
    assert_eq!(thread_row(&w, &for_outcome).origin.hub_scope(), Some(&ReactionScope::Outcome { outcome: outcome.clone() }));
    assert_eq!(thread_row(&w, &for_outcome).title, "Hive: The press kit");
    park(&mut w);
    // The same line waits for it already: nothing new is told, and no
    // `hive.told` says otherwise.
    let again = resume(&mut w);
    assert!(events_of(&again.events, EventKind::HiveTold).is_empty(), "{:?}", again.events);
    assert!(events_of(&again.events, EventKind::ThreadCreated).is_empty());
    let resumed = told_lines(&thread_row(&w, &for_outcome)).into_iter().filter(|l| l.starts_with("Resumed")).count();
    assert_eq!(resumed, 1, "the same line is said once");

    // The schedule: a check-in of the project's own, opened beside them.
    let before = workers(&w, &launch).len();
    w.pass(10 * MINUTE);
    let ticked = w.tick();
    let checked = events_of(&ticked, EventKind::ProjectHiveCheckedIn);
    assert_eq!(checked[0].detail["opened"], true, "{checked:?}");
    let check_in = project_row(&w, &launch).check_in.unwrap();
    assert!(![scoped.clone(), for_outcome.clone()].contains(&check_in));
    assert_eq!(thread_row(&w, &check_in).origin.hub_scope(), Some(&ReactionScope::Project { project: launch.clone() }));
    assert_eq!(workers(&w, &launch).len(), before + 1);
    // And while it runs, a new item still opens its own worker.
    run(&mut w, &check_in);
    let (_, filed) = member_files(&mut w, held_for(&outcome, "The venue", &workhorse));
    let (venue, fresh) = told_in(&filed);
    assert!(fresh && venue != check_in);
    assert!(!project_row(&w, &launch).dispatch_pending, "never marked to wait for the check-in");
}

// ------------------------------------------------------------ turn one

/// A worker for one item hears where that item stands, a worker for one
/// outcome where the outcome stands, never the project's whole ready list;
/// the project's check-in hears that list as before.
#[test]
fn a_scoped_worker_is_told_where_its_scope_stands() {
    let mut w = World::new();
    let (launch, outcome, workhorse, hive) = launch(&mut w);
    // Ready work elsewhere in the project, that an item's worker never hears.
    let elsewhere = w.outcome(&launch, "The website");
    let (other, _) = w.file(World::agent(&hive), held_for(&elsewhere, "Write the landing page", &workhorse));

    let (photos, filed) = member_files(&mut w, held_for(&outcome, "The photos", &workhorse));
    let lines = told_lines(&thread_row(&w, &told_in(&filed).0));
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert_eq!(lines[0], format!("Filed, and nobody has it: The photos (`{photos}`)"));
    let focus = &lines[1];
    assert!(focus.starts_with(&format!("Task: The photos (`{photos}`): open; under The press kit (`{outcome}`); held for ")), "{focus}");
    assert!(focus.contains("unlimited") && focus.contains("unclaimed"), "the role's room and its claim: {focus}");
    assert!(!focus.contains(&other.to_string()), "{focus}");
    assert_eq!(lines[2], DISPATCH_LINE);
    assert!(!lines.iter().any(|l| l.starts_with("Ready, unclaimed, with room:")), "{lines:?}");

    // An outcome's worker: its own counts and its own ready items.
    let park = OutcomePark { outcome: outcome.clone(), wake: None };
    w.ok(w.member(), Command::OutcomePark(park));
    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    let lines = told_lines(&thread_row(&w, &told_in(&resumed).0));
    let focus = lines.iter().find(|l| l.starts_with("Outcome: ")).expect("where the outcome stands");
    assert!(focus.starts_with(&format!("Outcome: The press kit (`{outcome}`): open; 1 open, 0 stuck. Ready, unclaimed, with room: The photos (`{photos}`")), "{focus}");
    assert!(focus.contains("Free capacity:"), "{focus}");
    assert!(!focus.contains(&other.to_string()), "{focus}");
    assert_eq!(lines.last().unwrap(), DISPATCH_LINE);

    // The project's schedule: the whole ready list, then its standing line.
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = project_row(&w, &launch).check_in.unwrap();
    let lines = told_lines(&thread_row(&w, &check_in));
    assert!(lines[0].starts_with(pill_record::DIGEST_HEAD), "{lines:?}");
    // The digest's ready section, on its own indented line.
    let text: String = thread_row(&w, &check_in).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    let ready = text.lines().find(|l| l.starts_with("  Ready, unclaimed, placeable first, roles with room in turn: ")).expect("the ready section");
    assert!(ready.contains(&other.to_string()) && ready.contains(&photos.to_string()), "{ready}");
    assert_eq!(lines.last().unwrap(), CHECK_IN_LINE);
    assert_eq!(thread_row(&w, &check_in).title, CHECK_IN);
    assert!(thread_row(&w, &check_in).outcomes.is_empty());
}

/// What happened to an item told to Hive (it is stuck) opens that item's
/// worker, told what happened, where the item stands, and to react.
#[test]
fn what_happened_to_an_item_goes_to_its_worker_with_its_focus() {
    let mut w = World::new();
    let (launch, outcome, workhorse, hive) = launch(&mut w);
    let (photos, _) = w.file(World::agent(&hive), held_for(&outcome, "The photos", &workhorse));
    let worker = w.thread(Some(&launch), "Worker");
    w.claim(&worker, &photos, HOUR).unwrap();
    let stuck = w.ok(World::agent(&worker), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: photos.clone(), reason: "No photographer".into(), epoch: None }));
    let (thread, fresh) = told_in(&stuck);
    assert!(fresh);
    let row = thread_row(&w, &thread);
    assert_eq!(row.origin.hub_scope(), Some(&item_scope(&photos)));
    let lines = told_lines(&row);
    assert_eq!(lines[0], "Stuck: The photos");
    assert!(lines[1].contains(&format!("claimed by `{worker}`")) && lines[1].contains("stuck: No photographer"), "{lines:?}");
    assert_eq!(lines[2], REACT_LINE);
    assert!(project_row(&w, &launch).check_in.is_none(), "never the project's check-in");
}

// ------------------------------------------------------------ residuals

/// R4: a scope's worker blocked on an ask of its own never stalls its
/// scope: what comes next opens a fresh worker for it.
#[test]
fn a_worker_blocked_on_an_ask_never_stalls_its_scope() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let worker = w.thread(Some(&launch), "Worker");
    let (photos, filed) = member_files(&mut w, held_for(&outcome, "The photos", &workhorse));
    let (first, _) = told_in(&filed);
    run(&mut w, &first);
    w.ok(World::agent(&first), question(&first, "Which photographer?", true));
    end(&mut w, &first);
    assert_ne!(thread_row(&w, &first).state, ThreadState::Archived, "its ask keeps it");

    w.claim(&worker, &photos, HOUR).unwrap();
    let (next, fresh) = told_in(&release(&mut w, &worker, &photos));
    assert!(fresh && next != first, "a fresh worker for the same task");
    assert_eq!(thread_row(&w, &next).origin.hub_scope(), Some(&item_scope(&photos)));
}

/// An answer for a scoped worker archived since it asked opens a fresh
/// worker for the same scope, told the answer.
#[test]
fn an_answer_for_an_archived_scoped_worker_keeps_its_scope() {
    let mut w = World::new();
    let (launch, outcome, workhorse, _) = launch(&mut w);
    let (photos, filed) = member_files(&mut w, held_for(&outcome, "The photos", &workhorse));
    let (first, _) = told_in(&filed);
    run(&mut w, &first);
    let ask = raised(&w.ok(World::agent(&first), question(&first, "Which photographer?", false)));
    end(&mut w, &first);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));
    assert_eq!(thread_row(&w, &first).state, ThreadState::Archived);

    let answered = w.ok(w.member(), answer(&ask.id, "The local one"));
    let made = events_of(&answered.events, EventKind::ThreadCreated);
    assert_eq!(made.len(), 1, "{:?}", answered.events);
    let fresh: ThreadId = made[0].row.id.parse().unwrap();
    let row = thread_row(&w, &fresh);
    assert_eq!(row.origin.hub_scope(), Some(&item_scope(&photos)));
    assert_eq!(row.title, "Hive: The photos");
    let lines = told_lines(&row);
    assert!(lines[0].starts_with(&format!("An answer came for an earlier check-in ({first})")), "{lines:?}");
    assert!(project_row(&w, &launch).check_in.is_none(), "the project's check-in is not taken for it");
}

/// R3 (#3250): a warm hidden worker held open only by an ask raised for it
/// (a worker's question to Hive) is archived once another Hive thread
/// answers that ask, or the asker withdraws it.
#[test]
fn a_worker_held_only_by_an_ask_for_it_archives_once_that_ask_is_settled() {
    let mut w = World::new();
    let (launch, _, _, hive) = launch(&mut w);
    let worker = w.thread(Some(&launch), "Print quotes");

    for settle in ["answered", "withdrawn"] {
        let ask = raised(&w.ok(World::agent(&worker), question(&worker, &format!("Matte or gloss ({settle})?"), false)));
        let for_hive = ask.for_hive.clone().expect("raised to Hive");
        assert!(thread_row(&w, &for_hive).origin.is_hidden_hub());
        run(&mut w, &for_hive);
        end(&mut w, &for_hive);
        assert_eq!(thread_row(&w, &for_hive).state, ThreadState::Warm, "the open ask for it keeps it");

        let settled = match settle {
            "answered" => w.ok(World::agent(&hive), answer(&ask.id, "Matte")),
            _ => w.ok(World::agent(&worker), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.id.clone(), note: String::new() })),
        };
        assert_eq!(thread_row(&w, &for_hive).state, ThreadState::Archived, "{settle}: {:?}", settled.events);
        let archived = events_of(&settled.events, EventKind::ThreadArchived);
        assert!(archived.iter().any(|e| e.row.id == for_hive.to_string()), "{settle}");
    }
}

/// R2: an ask raised for a Hive thread removed since settles cleanly
/// (nothing fails looking for the thread), and a hidden worker with a peer
/// question of its own still out is kept, whatever else names it.
#[test]
fn a_missing_thread_never_fails_and_a_peer_question_still_keeps_a_worker() {
    let mut w = World::new();
    let (launch, outcome, workhorse, hive) = launch(&mut w);
    let worker = w.thread(Some(&launch), "Print quotes");
    let ask = raised(&w.ok(World::agent(&worker), question(&worker, "Matte or gloss?", false)));
    let for_hive = ask.for_hive.clone().unwrap();
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: for_hive.clone() }.into()));
    assert!(w.store.find::<Thread>(for_hive.as_str()).unwrap().is_none());
    w.ok(World::agent(&hive), answer(&ask.id, "Matte"));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);

    // A worker whose peer question is still out is kept at its turn's end.
    let (_, filed) = member_files(&mut w, held_for(&outcome, "The photos", &workhorse));
    let (scoped, _) = told_in(&filed);
    run(&mut w, &scoped);
    w.ok(
        World::agent(&scoped),
        Command::ThreadAskPeer(ThreadAskPeer { thread: worker.clone(), text: "Which printer did you pick?".into(), blocking: false, wait: None }),
    );
    end(&mut w, &scoped);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Warm, "its peer question keeps it");
    assert!(workers(&w, &launch).iter().any(|t| t.id == scoped));
}

// ------------------------------------------------------------ placing

/// A turn of a thread: started, handed what waits in its queue, ended `how`.
fn turn(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    run(w, thread);
    let turn = thread_row(w, thread).turn;
    let reason = (how == HowEnded::Failed).then(|| "the harness went away".to_owned());
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
}

/// The check-ins a change opened or told, with why.
fn woken(applied: &Applied) -> Vec<&Event> {
    events_of(&applied.events, EventKind::HiveTold)
}

/// The micro check-in a change opened, if any: its thread.
fn micro_opened(applied: &Applied) -> Option<ThreadId> {
    let micro = events_of(&applied.events, EventKind::ProjectMicroCheckIn);
    assert!(micro.len() <= 1, "{micro:?}");
    micro.first().map(|e| e.detail["thread"].as_str().unwrap().parse().unwrap())
}

/// Everything waiting in a thread's queue, as one text.
fn queued_text(w: &World, thread: &ThreadId) -> String {
    thread_row(w, thread).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n")
}

fn dispatch_one(project: &ProjectId, item: &ItemId) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action: BatchAction::Dispatch,
        items: vec![item.clone()],
        role: None,
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: None,
    })
}

fn batch_results(applied: &Applied) -> (u32, Vec<BatchResult>) {
    match &applied.output {
        Output::Batched { succeeded, results, .. } => (*succeeded, results.clone()),
        other => panic!("a batch gave {other:?}"),
    }
}

/// The race of #39655, set up: a bounded workhorse role, an item Hive
/// filed for it, and a workhorse thread that, mid-turn, claims the item and
/// lets it go. The item's own worker opens for it and reserves it.
struct Released {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    workhorse: RoleId,
    hive: ThreadId,
    item: ItemId,
    /// The workhorse thread, its turn running.
    worker: ThreadId,
    /// The item's own hidden Hive worker, not started yet.
    scoped: ThreadId,
}

fn released_to_its_worker() -> Released {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    set_hive_at_once(&mut w, &workhorse, 4);
    let (item, _) = w.file(World::agent(&hive), held_for(&outcome, "Shoot the photos", &workhorse));
    let worker = w.thread_in(&project, &workhorse, "Worker");
    w.claim(&worker, &item, HOUR).unwrap();
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let (scoped, fresh) = told_in(&release(&mut w, &worker, &item));
    assert!(fresh, "the item's own worker opens");
    assert_eq!(thread_row(&w, &scoped).origin.hub_scope(), Some(&item_scope(&item)));
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "reserved for the worker told of it");
    assert!(project_row(&w, &project).check_in.is_none());
    Released { w, project, outcome, workhorse, hive, item, worker, scoped }
}

/// (a) While an item's worker runs, the workhorse's turn ending (a slot
/// freed) wakes no check-in for that item, nor names it in a micro digest a
/// different item wakes; a racing dispatch of it by another Hive thread is
/// refused, while the worker itself places it.
#[test]
fn a_running_item_worker_keeps_its_item_from_a_racing_check_in() {
    let Released { mut w, project, outcome, workhorse, hive, item, worker, scoped } = released_to_its_worker();
    run(&mut w, &scoped);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Running);

    // 9s later the workhorse's turn ends: no check-in, no micro digest.
    w.pass(9_000);
    let ended = end(&mut w, &worker);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);
    assert_eq!(micro_opened(&ended), None);
    assert!(project_row(&w, &project).check_in.is_none());
    assert_eq!(workers(&w, &project).len(), 1, "only the item's worker");

    // Another item ready: the micro digest a freed slot sends names it,
    // never the one its worker is placing.
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    let told = woken(&ended);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it");
    let check_in = micro_opened(&ended).expect("the capacity digest rides the wake");
    let text = queued_text(&w, &check_in);
    assert!(text.contains(pill_record::MICRO_DIGEST_HEAD) && text.contains(notes.as_str()), "{text}");
    assert!(!text.contains(item.as_str()), "the item its worker places is not offered: {text}");

    // That check-in, running, may not dispatch it from under its worker.
    run(&mut w, &check_in);
    let (succeeded, results) = batch_results(&w.ok(World::agent(&check_in), dispatch_one(&project, &item)));
    assert_eq!(succeeded, 0);
    assert_eq!(results[0].code.as_deref(), Some("placing"), "{results:?}");
    assert!(w.item(&item).claim.is_none());
    // The worker itself places it.
    let (succeeded, results) = batch_results(&w.ok(World::agent(&scoped), dispatch_one(&project, &item)));
    assert_eq!(succeeded, 1, "{results:?}");
    assert!(w.item(&item).claim.is_some());
    assert_eq!(w.item(&item).placing, None);
}

/// (a) An item's worker that ends its turn leaving the item unclaimed lets
/// it go: the reservation clears, and the next freed slot wakes Hive for it.
#[test]
fn an_item_worker_that_leaves_its_item_unclaimed_lets_it_go() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    run(&mut w, &scoped);
    let ended = end(&mut w, &worker);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);

    let done = end(&mut w, &scoped);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Archived, "{:?}", done.events);
    assert_eq!(w.item(&item).placing, None, "its turn's end frees what it left");

    let ended = turn(&mut w, &worker, HowEnded::Completed);
    let told = woken(&ended);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it");
    let check_in = project_row(&w, &project).check_in.expect("a check-in for it");
    assert!(queued_text(&w, &check_in).contains(item.as_str()));
}

/// (b) Its worker told of it but not started yet: a slot freed at once
/// wakes nobody for it. If that worker never starts, past the cooldown a
/// freed slot wakes Hive for it again.
#[test]
fn an_item_worker_about_to_start_holds_its_item_for_a_cooldown() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    let state = thread_row(&w, &scoped).state;
    assert!(matches!(state, ThreadState::Asleep | ThreadState::Warm), "the premise: not started, {state:?}");

    w.pass(1_000);
    let ended = end(&mut w, &worker);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);
    assert_eq!(micro_opened(&ended), None);
    assert!(project_row(&w, &project).check_in.is_none());

    // It never started: the item is Hive's to place again.
    w.pass(EVENT_COALESCE_MS);
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    let told = woken(&ended);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it");
    let check_in = project_row(&w, &project).check_in.expect("a check-in for it");
    assert!(queued_text(&w, &check_in).contains(item.as_str()));
}

/// (c) An item's worker whose turn failed frees the item at once, and the
/// next freed slot wakes Hive for it.
#[test]
fn an_item_worker_whose_turn_failed_frees_its_item() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    turn(&mut w, &scoped, HowEnded::Failed);
    assert_eq!(w.item(&item).placing, None, "a failed turn places nothing");

    let ended = end(&mut w, &worker);
    assert_eq!(woken(&ended).len(), 1, "{:?}", ended.events);
    let check_in = project_row(&w, &project).check_in.expect("a check-in for it");
    assert!(queued_text(&w, &check_in).contains(item.as_str()));
}

/// (c) An item's worker blocked on an ask of its own is not about to place
/// anything, whatever waits in its queue: its turn's end frees the item.
#[test]
fn an_item_worker_blocked_on_an_ask_frees_its_item() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    run(&mut w, &scoped);
    end(&mut w, &worker);
    // Let go of again while it runs: told for its next turn.
    w.claim(&worker, &item, HOUR).unwrap();
    assert_eq!(told_in(&release(&mut w, &worker, &item)), (scoped.clone(), false));
    assert_eq!(w.item(&item).placing, Some(scoped.clone()));
    // It asks, blocking, and its turn ends.
    w.ok(World::agent(&scoped), question(&scoped, "Which photographer?", true));
    end(&mut w, &scoped);
    let row = thread_row(&w, &scoped);
    assert_ne!(row.state, ThreadState::Archived, "its ask keeps it");
    assert!(!told_lines(&row).is_empty(), "the premise: told, waiting for a turn");
    assert_eq!(w.item(&item).placing, None, "blocked, it places nothing");

    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert_eq!(woken(&ended).len(), 1, "{:?}", ended.events);
    let check_in = project_row(&w, &project).check_in.expect("a check-in for it");
    assert!(queued_text(&w, &check_in).contains(item.as_str()));
}

/// (d) Taken and let go of again while its worker runs turn 1: told for its
/// next turn, the item stays its worker's across turn 1's end (a freed slot
/// meanwhile wakes nobody for it), until turn 2 ends.
#[test]
fn an_item_released_again_mid_turn_stays_its_workers_into_the_next_turn() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    run(&mut w, &scoped);
    end(&mut w, &worker);
    w.claim(&worker, &item, HOUR).unwrap();
    assert_eq!(w.item(&item).placing, None, "a claim ends any reservation");
    assert_eq!(told_in(&release(&mut w, &worker, &item)), (scoped.clone(), false));
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "its running worker is told: reserved again");

    w.pass(5_000);
    end(&mut w, &scoped);
    assert_ne!(thread_row(&w, &scoped).state, ThreadState::Archived, "what it was told waits for it");
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "kept across turn 1's end");
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);
    assert!(project_row(&w, &project).check_in.is_none());

    // Turn 2 takes what it was told and ends: the item is free.
    run(&mut w, &scoped);
    assert_eq!(w.item(&item).placing, Some(scoped.clone()));
    end(&mut w, &scoped);
    assert_eq!(thread_row(&w, &scoped).state, ThreadState::Archived);
    assert_eq!(w.item(&item).placing, None, "freed at turn 2's end");
}

/// (d), turn 1 running on past the grace after the item is let go of
/// again: its end restarts the grace (`Placer::Starting` from the last
/// turn's end), so the item stays its worker's across the gap until turn 2
/// is wanted, and a freed slot in that gap wakes nobody for it.
#[test]
fn an_item_released_again_early_in_a_long_turn_stays_its_workers_into_the_next_turn() {
    let Released { mut w, project, item, worker, scoped, .. } = released_to_its_worker();
    run(&mut w, &scoped);
    end(&mut w, &worker);
    w.claim(&worker, &item, HOUR).unwrap();
    assert_eq!(told_in(&release(&mut w, &worker, &item)), (scoped.clone(), false));
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "its running worker is told: reserved again");

    // Turn 1 runs on well past the grace from that tell.
    w.pass(EVENT_COALESCE_MS + 5_000);
    end(&mut w, &scoped);
    assert_ne!(thread_row(&w, &scoped).state, ThreadState::Archived, "what it was told waits for it");
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "kept across turn 1's end");

    // A workhorse's turn ends in the gap before turn 2: nobody is woken.
    w.pass(1_000);
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);
    assert_eq!(micro_opened(&ended), None);
    assert!(project_row(&w, &project).check_in.is_none());

    // Turn 2 runs with the item still its worker's.
    run(&mut w, &scoped);
    assert_eq!(w.item(&item).placing, Some(scoped.clone()), "reserved through turn 2");
}

/// An item's own worker opened while a running check-in held the item was
/// refused it; the check-in's turn end hands it on to that worker (it is
/// about to place it), so a freed slot meanwhile wakes nobody for it.
#[test]
fn a_check_ins_turn_end_hands_its_item_to_the_items_own_worker() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive) = launch(&mut w);
    set_hive_at_once(&mut w, &workhorse, 4);
    let worker = w.thread_in(&project, &workhorse, "Worker");
    // A freed slot wakes a check-in for the notes; running, it places them.
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert_eq!(woken(&ended).len(), 1, "{:?}", ended.events);
    let check_in = project_row(&w, &project).check_in.expect("a check-in for the notes");
    run(&mut w, &check_in);
    let (succeeded, results) = batch_results(&w.ok(World::agent(&check_in), dispatch_one(&project, &notes)));
    assert_eq!(succeeded, 1, "{results:?}");

    // Mid-turn it files the invitations, waiting on the venue: its to place.
    let mut venue = item_under(&outcome, "Book the venue");
    venue.holder = Some(Holder::Member { member: w.owner.clone() });
    let (venue, _) = w.file(w.member(), venue);
    let mut invites = held_for(&outcome, "Send the invitations", &workhorse);
    invites.waits_on = vec![waits_on_item(&venue)];
    let (invites, _) = w.file(World::agent(&check_in), invites);
    assert_eq!(w.item(&invites).placing, Some(check_in.clone()), "the premise: filed mid-turn, the check-in's");

    // The venue is booked while it runs: the invitations' own worker opens,
    // refused the item the running check-in places.
    let booked = w.close(&venue, "Booked");
    let (scoped, opened) = told_in(&booked);
    assert!(opened, "{:?}", booked.events);
    assert_eq!(thread_row(&w, &scoped).origin.hub_scope(), Some(&item_scope(&invites)));
    assert_eq!(w.item(&invites).placing, Some(check_in.clone()), "never taken from a thread placing it now");

    // The check-in's turn ends leaving it unclaimed: its own worker has it.
    end(&mut w, &check_in);
    assert_eq!(w.item(&invites).placing, Some(scoped.clone()), "handed on to the worker about to place it");
    let ended = turn(&mut w, &worker, HowEnded::Completed);
    assert!(woken(&ended).is_empty(), "{:?}", ended.events);
    assert_eq!(micro_opened(&ended), None);
}

/// The hub's tells about an item (`hub::tell_hive_but`).
fn told_of<'a>(applied: &'a Applied, item: &ItemId) -> Vec<&'a Event> {
    events_of(&applied.events, EventKind::HiveTold).into_iter().filter(|e| e.row.kind == RowKind::Item && e.row.id == item.as_str()).collect()
}

/// Handed back to Hive with the hub on: the member files an item held for
/// Hive's role and a workhorse thread hands it on to that role again. The
/// hold clears any reservation; the item's tell is all that may make one.
fn handed_back_to_hive(w: &mut World, project: &ProjectId, outcome: &OutcomeId, workhorse: &RoleId, title: &str) -> (ItemId, ThreadId) {
    let hive_role = w.project_role(project, ProjectRole::Hive);
    let mut file = held_for(outcome, title, &hive_role);
    file.auto_dispatch = Some(true);
    let (item, _) = member_files(w, file);
    let worker = w.thread_in(project, workhorse, "Worker");
    let held = w.ok(
        World::agent(&worker),
        Command::ItemHold(ItemHold {
            retention_sources: Default::default(),
            item: item.clone(),
            holder: Holder::Agent { role: Some(hive_role) },
            note: Some("Handed on".into()),
            epoch: None,
            auto_dispatch: None,
            target: None,
            clear_target: false,
            handoff: None,
            handoff_post: None,
        }),
    );
    let told = told_of(&held, &item);
    assert_eq!(told.len(), 1, "told once: {:?}", held.events);
    assert!(told[0].detail["why"].as_str().unwrap().starts_with("Handed on, for Hive to place:"), "{told:?}");
    (item, told[0].detail["thread"].as_str().unwrap().parse().unwrap())
}

/// Hive told of an item (`hub::tell_hive_but`) reserves it for the item's
/// own worker it told; past the Hive's room for workers side by side, the
/// project's check-in hears it instead and reserves nothing.
#[test]
fn hive_told_of_an_item_reserves_it_for_its_own_worker_never_for_the_check_in() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let (item, told) = handed_back_to_hive(&mut w, &project, &outcome, &workhorse, "Back to Hive");
    assert_eq!(thread_row(&w, &told).origin.hub_scope(), Some(&item_scope(&item)));
    assert_eq!(w.item(&item).placing, Some(told), "reserved for the item's own worker told of it");

    // The Hive's room for workers side by side full: the project's check-in.
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    for n in 1..=SCOPED_FANOUT {
        member_files(&mut w, held_for(&outcome, &format!("Task {n}"), &workhorse));
    }
    let (item, told) = handed_back_to_hive(&mut w, &project, &outcome, &workhorse, "Past the fan-out");
    assert_eq!(thread_row(&w, &told).origin.hub_scope(), Some(&ReactionScope::Project { project: project.clone() }));
    assert_eq!(project_row(&w, &project).check_in, Some(told));
    assert_eq!(w.item(&item).placing, None, "never reserved once it fell back to the project's");
}

/// (e) An item waiting on two others, one of them done: still waiting, it
/// is never offered as ready, neither by a freed slot (its wake and micro
/// digest) nor by the scheduled check-in's digest.
#[test]
fn an_item_with_one_wait_left_is_never_ready() {
    for path in ["slot_freed", "schedule"] {
        let mut w = World::new();
        let (project, outcome, workhorse, hive) = launch(&mut w);
        set_hive_at_once(&mut w, &workhorse, 4);
        let mine = Holder::Member { member: w.owner.clone() };
        let mut venue = item_under(&outcome, "Book the venue");
        venue.holder = Some(mine.clone());
        let (venue, _) = w.file(w.member(), venue);
        let mut caterer = item_under(&outcome, "Sign the caterer");
        caterer.holder = Some(mine);
        let (caterer, _) = w.file(w.member(), caterer);
        let mut invites = held_for(&outcome, "Send the invitations", &workhorse);
        invites.waits_on = vec![waits_on_item(&venue), waits_on_item(&caterer)];
        let (invites, _) = w.file(World::agent(&hive), invites);
        let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
        w.close(&venue, "Booked");
        assert_eq!(w.item(&invites).open_waits().count(), 1, "{path}: one wait left");
        assert_eq!(w.status(&invites), Some(Status::Waiting), "{path}");
        assert!(project_row(&w, &project).check_in.is_none(), "{path}");

        let text = match path {
            "slot_freed" => {
                let worker = w.thread_in(&project, &workhorse, "Worker");
                let ended = turn(&mut w, &worker, HowEnded::Completed);
                let told = woken(&ended);
                assert_eq!(told.len(), 1, "{:?}", ended.events);
                assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it", "only the notes");
                queued_text(&w, &micro_opened(&ended).expect("the capacity digest rides the wake"))
            }
            _ => {
                w.pass(10 * MINUTE);
                w.tick();
                let check_in = project_row(&w, &project).check_in.expect("the schedule opened a check-in");
                let text = queued_text(&w, &check_in);
                text.lines()
                    .find(|l| l.starts_with("  Ready, unclaimed, placeable first, roles with room in turn: "))
                    .unwrap_or_else(|| panic!("the ready section: {text}"))
                    .to_owned()
            }
        };
        assert!(text.contains(notes.as_str()), "{path}: {text}");
        assert!(!text.contains(invites.as_str()), "{path}: still waiting, never ready: {text}");
    }
}
