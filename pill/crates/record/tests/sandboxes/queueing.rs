//! Who goes first when there is no room: Hive's own pool, a role's queue in
//! the order of the project's outcomes, and the places' queue across every
//! project, first come, first served.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    })
}

fn ends(thread: &ThreadId) -> Command {
    Command::HubTurnEnded(OnThread {
        thread: thread.clone(),
    })
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn state(w: &World, id: &ThreadId) -> ThreadState {
    row(w, id).state
}

fn entry(w: &World, id: &ThreadId) -> QueueEntry {
    let key = Runner::Thread { thread: id.clone() }.key();
    w.store
        .queue_order()
        .unwrap()
        .into_iter()
        .find(|e| e.who.key() == key)
        .unwrap_or_else(|| panic!("{id} is not in the queue"))
}

fn queued(w: &World) -> Vec<ThreadId> {
    w.store
        .queue_order()
        .unwrap()
        .into_iter()
        .filter_map(|e| match e.who {
            Runner::Thread { thread } => Some(thread),
            Runner::Job { .. } => None,
        })
        .collect()
}

fn update(role: &RoleId) -> RoleUpdate {
    RoleUpdate {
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
        at_once: None,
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
    }
}

fn says(w: &mut World, thread: &ThreadId, text: &str) {
    w.ok(
        w.member(),
        Command::ThreadSend(ThreadText {
            thread: thread.clone(),
            text: text.into(),
            mentions: Vec::new(),
            execution_target: None,
            draft: None,
        }),
    );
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
        parts: vec![serde_json::from_value(PartKind::Text.example()).unwrap()],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn one_place(w: &mut World, project: &ProjectId, place: &PlaceId) {
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: project.clone(),
            threads: Some(vec![PlaceSwitch {
                place: place.clone(),
                on: true,
            }]),
            jobs: None,
            job_box: None,
        }),
    );
}

/// The hidden worker a change told Hive in.
fn told_in(applied: &Applied) -> ThreadId {
    let told = events_of(&applied.events, EventKind::HiveTold);
    assert_eq!(told.len(), 1, "{:?}", applied.events);
    let id: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
    id
}

/// The project's current hidden check-in.
fn check_in(w: &World, project: &ProjectId) -> ThreadId {
    let id = w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in.expect("a check-in");
    assert!(row(w, &id).origin.is_hidden_hub());
    id
}

/// Hive runs one at once. A member talking with Hive is never kept waiting
/// for that room and takes none of it. What the hub tells Hive goes to a
/// hidden worker, never a discussion (HM-1): an agent's question waits for
/// Hive's room as an agent calling, in the project's check-in; an item that
/// is stuck is told to that task's worker (HM-2), which waits as
/// maintenance, ahead of the question.
#[test]
fn hive_runs_maintenance_before_questions_and_a_members_talk_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let mut one = update(&hive);
    one.at_once = Some(1);
    w.ok(w.member(), Command::RoleUpdate(one));
    let figures = w.outcome(&launch, "Figures collected");

    // The first discussion starts a worker; another discussion runs and
    // takes Hive's one room.
    let first = w.hive(&launch);
    let worker = w.thread(Some(&launch), "The figures");
    let busy = w.discussion(&launch, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);

    // The worker has a question: Hive is told in a hidden check-in, never
    // the discussion. That turn waits for Hive's room, as an agent calling.
    w.ok(World::agent(&worker), Command::AskRaise(question("Which quarter?")));
    assert!(row(&w, &first).queued.is_empty(), "{:?}", row(&w, &first).queued);
    let upkeep = check_in(&w, &launch);
    let told = row(&w, &upkeep).queued.last().cloned().unwrap();
    assert!(told.text.contains("A question from"), "{}", told.text);
    assert!(matches!(
        w.hub(wants(&upkeep)).unwrap().output,
        Output::Queued {
            waits_for: Capacity::Role { .. },
            ..
        }
    ));
    assert_eq!(entry(&w, &upkeep).priority, Some(2));

    // Later, an item is stuck: its task's worker hears of it, and stands
    // as maintenance, ahead of the question; no discussion is opened for it.
    w.pass(MINUTE);
    let (item, _) = w.file(w.member(), item_under(&figures, "March export"));
    let stuck = w.ok(
        w.member(),
        Command::ItemStuck(ItemStuck {
            retention_sources: Default::default(),
            item,
            reason: "The export is empty".into(),
            epoch: None,
        }),
    );
    let march = told_in(&stuck);
    assert_ne!(march, upkeep);
    assert_eq!(check_in(&w, &launch), upkeep);
    assert!(!w.store.all::<Thread>().unwrap().iter().any(|t| matches!(&t.origin, ThreadOrigin::Hub { hidden: false, .. })));
    assert!(matches!(w.hub(wants(&march)).unwrap().output, Output::Queued { .. }));
    assert_eq!(entry(&w, &march).priority, Some(1));
    assert_eq!(entry(&w, &upkeep).priority, Some(2));
    assert_eq!(queued(&w), vec![march.clone(), upkeep.clone()]);

    // The member talks with Hive meanwhile: that starts at once.
    let talk = w.discussion(&launch, "Ideas");
    says(&mut w, &talk, "What is left for the launch?");
    assert_eq!(w.hub(wants(&talk)).unwrap().output, Output::Started);
    assert_eq!(state(&w, &talk), ThreadState::Running);

    // The busy turn ends. The member's talk still runs, yet takes no room:
    // the maintenance starts, then the question.
    w.hub(ends(&busy)).unwrap();
    assert_eq!(state(&w, &march), ThreadState::Running);
    assert_eq!(state(&w, &upkeep), ThreadState::Queued);
    assert_eq!(state(&w, &talk), ThreadState::Running);
    w.hub(ends(&march)).unwrap();
    assert_eq!(state(&w, &upkeep), ThreadState::Running);
    assert!(queued(&w).is_empty());
}

/// Across Hive threads, what waits for Hive's room starts in order of what
/// it is for: the hub's maintenance (a check-in told an item is stuck)
/// before another agent calling on a discussion, though the agent's message
/// came first.
#[test]
fn maintenance_runs_before_an_agent_calling_on_a_discussion() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let mut one = update(&hive);
    one.at_once = Some(1);
    w.ok(w.member(), Command::RoleUpdate(one));
    let figures = w.outcome(&launch, "Figures collected");
    let first = w.hive(&launch);
    let worker = w.thread(Some(&launch), "The figures");
    let busy = w.discussion(&launch, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);

    // Another agent calls on the first discussion: it waits as an agent
    // calling.
    w.ok(
        World::agent(&worker),
        Command::ThreadSend(ThreadText { thread: first.clone(), text: "The March export is empty".into(), mentions: Vec::new(), execution_target: None, draft: None }),
    );
    assert!(matches!(w.hub(wants(&first)).unwrap().output, Output::Queued { waits_for: Capacity::Role { .. }, .. }));
    assert_eq!(entry(&w, &first).priority, Some(2));

    // Later, an item is stuck: maintenance, in a check-in, waits ahead of it.
    w.pass(MINUTE);
    let (item, _) = w.file(w.member(), item_under(&figures, "March export"));
    let stuck = w.ok(w.member(), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item, reason: "The export is empty".into(), epoch: None }));
    let upkeep = told_in(&stuck);
    assert!(matches!(w.hub(wants(&upkeep)).unwrap().output, Output::Queued { .. }));
    assert_eq!(entry(&w, &upkeep).priority, Some(1));
    assert_eq!(queued(&w), vec![upkeep.clone(), first.clone()]);

    // The busy turn ends: the maintenance starts, the agent's call waits.
    w.hub(ends(&busy)).unwrap();
    assert_eq!(state(&w, &upkeep), ThreadState::Running);
    assert_eq!(state(&w, &first), ThreadState::Queued);
    w.hub(ends(&upkeep)).unwrap();
    assert_eq!(state(&w, &first), ThreadState::Running);
    assert!(queued(&w).is_empty());
}

/// A check-in waiting for Hive with a question that is then told of
/// maintenance becomes maintenance: it stands with the plan's work. (The
/// stuck task comes to the project's check-in here because Hive's room for
/// side-by-side workers, one, is taken by another task's.)
#[test]
fn a_waiting_question_told_of_maintenance_stands_as_maintenance() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let mut one = update(&hive);
    one.at_once = Some(1);
    w.ok(w.member(), Command::RoleUpdate(one));
    let worker = w.thread(Some(&launch), "The figures");
    let busy = w.discussion(&launch, "Weekly tidy");
    w.hub(wants(&busy)).unwrap();
    w.ok(World::agent(&worker), Command::AskRaise(question("Which quarter?")));
    let first = check_in(&w, &launch);
    w.hub(wants(&first)).unwrap();
    assert_eq!(entry(&w, &first).priority, Some(2));

    // Another task's worker takes Hive's one room for workers side by side.
    let figures = w.outcome(&launch, "Figures");
    let other = w.ok(w.member(), Command::ItemFile(item_under(&figures, "April export")));
    assert_ne!(told_in(&other), first);
    // An item the worker owes is stuck: Hive is told in the same check-in.
    let mut owed = item_under(&figures, "March export");
    owed.outcome = None;
    owed.project = Some(launch.clone());
    owed.thread = Some(worker.clone());
    let (item, _) = w.file(w.member(), owed);
    w.ok(
        w.member(),
        Command::ItemStuck(ItemStuck {
            retention_sources: Default::default(),
            item,
            reason: "The export is empty".into(),
            epoch: None,
        }),
    );
    let told = row(&w, &first).queued.last().cloned().unwrap();
    assert!(told.text.contains("Stuck"), "{}", told.text);
    assert_eq!(entry(&w, &first).priority, Some(1));
}

/// A role runs one at once in a project. Its threads wait in the order of
/// their outcomes; the member puts the outcomes in another order, and the
/// waiting threads start in the new one.
#[test]
fn a_roles_queue_drains_in_the_order_of_its_outcomes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |role| role.at_once = Some(1));
    let a = w.outcome(&launch, "Figures collected");
    let b = w.outcome(&launch, "Press kit ready");
    let c = w.outcome(&launch, "Venue booked");
    let hive = w.hive(&launch);
    let start = |w: &mut World, title: &str, outcome: Option<&OutcomeId>| -> ThreadId {
        let mut create = new_thread(Some(&launch), title);
        create.role = Some(research.clone());
        create.outcomes = outcome.into_iter().cloned().collect();
        made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
    };
    let running = start(&mut w, "Already going", None);
    let ta = start(&mut w, "The figures", Some(&a));
    let tb = start(&mut w, "The press kit", Some(&b));
    let tc = start(&mut w, "The venue", Some(&c));
    assert_eq!(w.hub(wants(&running)).unwrap().output, Output::Started);
    for t in [&ta, &tb, &tc] {
        w.pass(MINUTE);
        assert!(matches!(
            w.hub(wants(t)).unwrap().output,
            Output::Queued {
                waits_for: Capacity::Role { .. },
                ..
            }
        ));
    }
    assert_eq!(queued(&w), vec![ta.clone(), tb.clone(), tc.clone()]);

    // Not siblings of one project: refused.
    let fair = w.project("Autumn fair");
    let stalls = w.outcome(&fair, "Stalls booked");
    w.refused(
        w.member(),
        Command::OutcomeReorder(OutcomeReorder {
            project: launch.clone(),
            order: vec![c.clone(), stalls],
        }),
    );
    w.refused(
        w.member(),
        Command::OutcomeReorder(OutcomeReorder {
            project: launch.clone(),
            order: vec![c.clone(), c.clone()],
        }),
    );

    // The venue first, then the figures, then the press kit.
    w.ok(
        w.member(),
        Command::OutcomeReorder(OutcomeReorder {
            project: launch.clone(),
            order: vec![c.clone(), a.clone(), b.clone()],
        }),
    );
    let rank = |w: &World, o: &OutcomeId| w.store.find::<Outcome>(o.as_str()).unwrap().unwrap().rank;
    assert!(rank(&w, &c) < rank(&w, &a) && rank(&w, &a) < rank(&w, &b));
    assert_eq!(entry(&w, &tc).outcome_rank, Some(rank(&w, &c)));
    assert_eq!(queued(&w), vec![tc.clone(), ta.clone(), tb.clone()]);

    // Room drains it in that order.
    w.hub(ends(&running)).unwrap();
    assert_eq!(state(&w, &tc), ThreadState::Running);
    assert_eq!(state(&w, &ta), ThreadState::Queued);
    w.hub(ends(&tc)).unwrap();
    assert_eq!(state(&w, &ta), ThreadState::Running);
    assert_eq!(state(&w, &tb), ThreadState::Queued);
    w.hub(ends(&ta)).unwrap();
    assert_eq!(state(&w, &tb), ThreadState::Running);
}

fn model(w: &mut World, name: &str) {
    w.account("the main account");
    w.runs_on("the main account");
    w.ok(
        w.member(),
        Command::ModelAdd(ModelAdd {
            name: name.into(),
            names: ModelNames::default(),
            efforts: Vec::new(),
            accounts: vec!["the main account".into()],
        }),
    );
}

fn found(w: &mut World, name: &str, state: ModelState) {
    w.hub(Command::HubModelState(ModelStateSet {
        model: name.into(),
        state,
    }))
    .expect("the hub records what it found");
}

/// One place runs one thread at once for two projects. Its queue is one
/// line, first come first served, not taken in turns by project; a thread
/// whose model is at its limit is passed over and keeps its place in line
/// until the model is back.
#[test]
fn the_places_queue_is_first_come_first_served_past_a_model_at_its_limit() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "careful");
    model(&mut w, "quick");
    let careful = w.role("careful work", |role| role.model = Some("careful".into()));
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    let fair = w.project("Autumn fair");
    one_place(&mut w, &launch, &office);
    one_place(&mut w, &fair, &office);

    let going = w.thread_in(&launch, &quick, "Already going");
    let first = w.thread_in(&launch, &careful, "The figures");
    let second = w.thread_in(&launch, &quick, "The press kit");
    let third = w.thread_in(&fair, &quick, "The stalls");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    for t in [&first, &second, &third] {
        w.pass(MINUTE);
        assert!(matches!(
            w.hub(wants(t)).unwrap().output,
            Output::Queued {
                waits_for: Capacity::Place { .. },
                ..
            }
        ));
    }
    // In the order they came, though the fair has waited for nothing yet.
    assert_eq!(queued(&w), vec![first.clone(), second.clone(), third.clone()]);

    // The careful model reaches its limit while its thread waits.
    found(&mut w, "careful", ModelState::Limited { until: None });

    // Room: the head cannot run, so the next in line takes it.
    w.hub(ends(&going)).unwrap();
    assert_eq!(state(&w, &first), ThreadState::Queued);
    assert_eq!(state(&w, &second), ThreadState::Running);
    assert_eq!(row(&w, &second).place, Some(office.clone()));
    w.hub(ends(&second)).unwrap();
    assert_eq!(state(&w, &first), ThreadState::Queued);
    assert_eq!(state(&w, &third), ThreadState::Running);

    // The model is back; the place is full, so it still waits, at the head.
    found(&mut w, "careful", ModelState::Up);
    assert_eq!(state(&w, &first), ThreadState::Queued);
    assert_eq!(queued(&w), vec![first.clone()]);
    w.hub(ends(&third)).unwrap();
    assert_eq!(state(&w, &first), ThreadState::Running);
}

/// Room for several at once lets in several in one pass, each weighed
/// against those let in just before it: never more than the place runs at
/// once, nor than a role does, and each left waiting says what it lacks.
#[test]
fn one_pass_lets_in_no_more_than_there_is_room_for() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let many = w.role("many at once", |role| role.model = Some("quick".into()));
    let few = w.role("two at once", |role| (role.model, role.at_once) = (Some("quick".into()), Some(2)));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);

    let going = w.thread_in(&launch, &many, "Already going");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    let mut waiting = Vec::new();
    for (n, role) in [&few, &few, &few, &many, &many].into_iter().enumerate() {
        w.pass(MINUTE);
        let thread = w.thread_in(&launch, role, &format!("Waiting {n}"));
        assert!(matches!(w.hub(wants(&thread)).unwrap().output, Output::Queued { .. }));
        waiting.push(thread);
    }

    // Three more may run: two of the role that runs two, not its third, and
    // the first of the others. The last finds the place full.
    let update: PlaceUpdate = serde_json::from_value(serde_json::json!({ "place": office, "at_once": 4 })).unwrap();
    w.ok(w.member(), Command::PlaceUpdate(update));
    let states: Vec<ThreadState> = waiting.iter().map(|t| state(&w, t)).collect();
    use ThreadState::{Queued, Running};
    assert_eq!(states, [Running, Running, Queued, Running, Queued]);
    let why = |t: &ThreadId| entry(&w, t).why.unwrap_or_default();
    assert!(why(&waiting[2]).contains("two at once"), "{}", why(&waiting[2]));
    assert!(why(&waiting[4]).contains("The office machine"), "{}", why(&waiting[4]));
}

/// A thread linked to a part of an outcome stands where that outcome
/// stands: the member drags the top-level outcomes, and the threads on
/// their parts move with them.
#[test]
fn a_thread_on_a_part_moves_with_the_outcome_it_is_part_of() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |role| role.at_once = Some(1));
    let a = w.outcome(&launch, "Figures collected");
    let b = w.outcome(&launch, "Press kit ready");
    let a_part = w.part(&launch, Some(&a), "March export");
    let b_part = w.part(&launch, Some(&b), "Photos chosen");
    let hive = w.hive(&launch);
    let start = |w: &mut World, title: &str, outcome: Option<&OutcomeId>| -> ThreadId {
        let mut create = new_thread(Some(&launch), title);
        create.role = Some(research.clone());
        create.outcomes = outcome.into_iter().cloned().collect();
        made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
    };
    let running = start(&mut w, "Already going", None);
    let ta = start(&mut w, "The export", Some(&a_part));
    let tb = start(&mut w, "The photos", Some(&b_part));
    assert_eq!(w.hub(wants(&running)).unwrap().output, Output::Started);
    for t in [&ta, &tb] {
        w.pass(MINUTE);
        w.hub(wants(t)).unwrap();
    }
    assert_eq!(queued(&w), vec![ta.clone(), tb.clone()]);

    // The press kit first: the photos, a part of it, go first too.
    w.ok(
        w.member(),
        Command::OutcomeReorder(OutcomeReorder {
            project: launch.clone(),
            order: vec![b.clone(), a.clone()],
        }),
    );
    let rank = |w: &World, o: &OutcomeId| w.store.find::<Outcome>(o.as_str()).unwrap().unwrap().rank;
    assert_eq!(entry(&w, &tb).outcome_rank, Some(rank(&w, &b)));
    assert_eq!(queued(&w), vec![tb.clone(), ta.clone()]);
    w.hub(ends(&running)).unwrap();
    assert_eq!(state(&w, &tb), ThreadState::Running);
    assert_eq!(state(&w, &ta), ThreadState::Queued);
}

/// A Hive thread waiting for Hive's room with what the hub told it: the
/// member writes to it, and it starts at once, his message first, since a
/// member talking with Hive never waits for Hive's room.
#[test]
fn a_member_writing_to_a_waiting_hive_thread_starts_it_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let mut one = update(&hive);
    one.at_once = Some(1);
    w.ok(w.member(), Command::RoleUpdate(one));
    let first = w.hive(&launch);
    let worker = w.thread(Some(&launch), "The figures");
    let busy = w.discussion(&launch, "Weekly tidy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    w.ok(World::agent(&worker), Command::AskRaise(question("Which quarter?")));
    assert!(matches!(
        w.hub(wants(&first)).unwrap().output,
        Output::Queued {
            waits_for: Capacity::Role { .. },
            ..
        }
    ));
    assert_eq!(state(&w, &first), ThreadState::Queued);

    says(&mut w, &first, "Leave the quarter to me; what else is open?");
    let now = row(&w, &first);
    assert_eq!(now.state, ThreadState::Running, "{now:?}");
    assert!(matches!(now.turn_by, Some(Actor::Member { .. })), "{now:?}");
    assert_eq!(now.queued.first().map(|m| m.text.as_str()), Some("Leave the quarter to me; what else is open?"));
    assert!(queued(&w).is_empty());
    // It took none of Hive's room: the busy turn still runs.
    assert_eq!(state(&w, &busy), ThreadState::Running);
}

/// The member's message weighs the thread it was written in alone: that one
/// starts where there is room for it, and otherwise waits on for what it
/// lacks, no longer for Hive's room. What another waits for is left as it
/// was.
#[test]
fn a_member_writing_to_a_waiting_hive_thread_weighs_it_alone() {
    let mut w = World::new();
    let office = w.place("The office machine", 3);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);
    let hive = w.project_role(&launch, ProjectRole::Hive);
    let mut one = update(&hive);
    one.at_once = Some(1);
    one.model = Some("quick".into());
    w.ok(w.member(), Command::RoleUpdate(one));
    let busy = w.discussion(&launch, "Weekly tidy");
    let worker = w.thread_in(&launch, &quick, "The figures");
    let [first, second, third] = ["Plans", "Press", "Venue"].map(|title| w.discussion(&launch, title));
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    for t in [&first, &second, &third] {
        w.pass(MINUTE);
        assert!(matches!(w.hub(wants(t)).unwrap().output, Output::Queued { waits_for: Capacity::Role { .. }, .. }));
    }
    let before = entry(&w, &first);

    // Room on the machine: the last in line starts at once.
    says(&mut w, &third, "Is the hall booked?");
    assert_eq!(state(&w, &third), ThreadState::Running);
    assert_eq!(queued(&w), vec![first.clone(), second.clone()]);

    // The machine full: it waits on, and says it is for the machine now.
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    says(&mut w, &second, "Who writes the release?");
    assert_eq!(state(&w, &second), ThreadState::Queued);
    assert_eq!(entry(&w, &second).why.as_deref(), Some("The office machine runs 3 at once, and that many are running"));
    assert_eq!(entry(&w, &first), before, "the other's own is not written");

    // Room there again: it starts, and the other still waits for Hive's.
    w.hub(ends(&worker)).unwrap();
    assert_eq!((state(&w, &second), state(&w, &first)), (ThreadState::Running, ThreadState::Queued));
    assert_eq!(entry(&w, &first), before);
}

/// A model held limited until a time is up again once the time has passed,
/// and what waited for it starts.
#[test]
fn a_model_limited_until_a_time_is_up_again_after_it() {
    let mut w = World::new();
    model(&mut w, "careful");
    let careful = w.role("careful work", |role| role.model = Some("careful".into()));
    let launch = w.project("Spring launch");
    let t = w.thread_in(&launch, &careful, "The figures");
    let until = w.now + MINUTE;
    found(&mut w, "careful", ModelState::Limited { until: Some(until) });
    assert!(matches!(
        w.hub(wants(&t)).unwrap().output,
        Output::Queued {
            waits_for: Capacity::Model { .. },
            ..
        }
    ));
    w.pass(MINUTE);
    w.tick();
    assert_eq!(w.store.find::<Model>("careful").unwrap().unwrap().state, ModelState::Up);
    assert_eq!(state(&w, &t), ThreadState::Running);
}

/// A turn asked for a person (a member's message its node began a turn
/// with while the place was full) enters the place's queue as one a person
/// waits for: ahead of work that waits for nobody, though it came later,
/// and already so when it enters, never moved up after. Asked again
/// without the person (a node that comes back asks again), it keeps its
/// standing.
#[test]
fn a_turn_asked_for_a_person_enters_the_places_queue_ahead_and_stays_there() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);

    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let talk = w.thread_in(&launch, &quick, "Talk");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.pass(MINUTE);
    assert!(matches!(w.hub(wants(&woken)).unwrap().output, Output::Queued { .. }));
    w.pass(MINUTE);
    let for_a_person = Command::HubTurnWanted(TurnWanted {
        thread: talk.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    });
    assert!(matches!(
        w.hub(for_a_person).unwrap().output,
        Output::Queued {
            waits_for: Capacity::Place { .. },
            ..
        }
    ));

    // It entered as one a person waits for: the entry was written once.
    let entered = entry(&w, &talk);
    assert!(entered.person_waiting, "{entered:?}");
    assert_eq!(entered.rev, entered.created_rev, "{entered:?}");
    assert_eq!(queued(&w), vec![talk.clone(), woken.clone()]);

    // Asked again for nobody: it is not moved down.
    assert!(matches!(w.hub(wants(&talk)).unwrap().output, Output::Queued { .. }));
    assert!(entry(&w, &talk).person_waiting);
    assert_eq!(queued(&w), vec![talk.clone(), woken.clone()]);

    // Room: the person's turn goes first.
    w.hub(ends(&going)).unwrap();
    assert_eq!(state(&w, &talk), ThreadState::Running);
    assert_eq!(state(&w, &woken), ThreadState::Queued);
}

/// A queued turn's entry says why it waits, and what holds it back when
/// that is not a lack of room: its project, paused or stopped with it not
/// kept, or the hub. A thread its paused project keeps is not held: it
/// waits only for room, and its entry says so. The entry follows the
/// project and the hub as they pause and resume, and a queued thread's
/// status is queued, not running.
#[test]
fn a_queued_turn_says_why_it_waits_and_a_kept_one_is_not_held() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |role| role.at_once = Some(1));
    let figures = w.outcome(&launch, "Figures collected");
    let hive = w.hive(&launch);
    let start = |w: &mut World, title: &str, outcome: Option<&OutcomeId>| -> ThreadId {
        let mut create = new_thread(Some(&launch), title);
        create.role = Some(research.clone());
        create.outcomes = outcome.into_iter().cloned().collect();
        made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
    };
    let running = start(&mut w, "Already going", None);
    let kept = start(&mut w, "The figures", Some(&figures));
    let other = start(&mut w, "The press kit", None);
    let late = start(&mut w, "The venue", None);
    assert_eq!(w.hub(wants(&running)).unwrap().output, Output::Started);
    for t in [&kept, &other] {
        w.pass(MINUTE);
        assert!(matches!(
            w.hub(wants(t)).unwrap().output,
            Output::Queued { waits_for: Capacity::Role { .. }, .. }
        ));
    }
    let full = "the role `research` runs 1 at once, and that many are running";
    let says = |w: &World, t: &ThreadId| {
        let e = entry(w, t);
        (e.why, e.held)
    };
    let status = |w: &World, t: &ThreadId| thread_status(&row(w, t), std::iter::empty());
    assert_eq!(says(&w, &kept), (Some(full.into()), None));
    assert_eq!(says(&w, &other), (Some(full.into()), None));
    assert_eq!(status(&w, &kept), ThreadStatus::Queued, "a turn waiting with its id is not running");
    assert_eq!(status(&w, &running), ThreadStatus::Running);

    // Paused, keeping the figures: the press kit is held by its project,
    // the figures still wait only for the role.
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: launch.clone(),
            reason: "The figures are being audited.".into(),
            keep: Keep { outcomes: vec![figures.clone()], items: Vec::new(), routines: Vec::new() },
        }),
    );
    let paused = QueueHold::Project { project: launch.clone(), state: ProjectState::Paused };
    assert_eq!(says(&w, &kept), (Some(full.into()), None), "a kept thread is not held");
    assert_eq!(
        says(&w, &other),
        (Some("the project Spring launch is paused".into()), Some(paused.clone()))
    );

    // One that asks for a turn while it is paused is held from the start,
    // and its queued event says why.
    let asked = w.hub(wants(&late)).unwrap();
    assert_eq!(says(&w, &late), (Some("the project Spring launch is paused".into()), Some(paused)));
    let queued_event = events_of(&asked.events, EventKind::ThreadQueued);
    assert_eq!(queued_event[0].detail["why"], "the project Spring launch is paused");

    // Resumed: nothing holds them, and the role is still full.
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    for t in [&kept, &other, &late] {
        assert_eq!(says(&w, t), (Some(full.into()), None));
    }

    // The hub paused holds every turn, a kept one too; resumed, the first
    // in line starts when there is room.
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    for t in [&kept, &other, &late] {
        assert_eq!(
            says(&w, t),
            (Some("the hub is paused".into()), Some(QueueHold::Hub { state: HubState::Paused }))
        );
    }
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    assert_eq!(says(&w, &kept), (Some(full.into()), None));
    w.hub(ends(&running)).unwrap();
    assert_eq!(state(&w, &kept), ThreadState::Running);
    assert_eq!(status(&w, &kept), ThreadStatus::Running);
}

/// Pausing or resuming a project weighs its own waiting threads alone, one
/// moved into it since it came to wait among them: every other's entry is
/// left as it was, and what it waits for with it. Resumed with room there,
/// the project's first in line starts.
#[test]
fn pausing_or_resuming_a_project_weighs_only_its_own_waiting_threads() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    let fair = w.project("Autumn fair");
    one_place(&mut w, &launch, &office);
    one_place(&mut w, &fair, &office);
    let going = w.thread_in(&fair, &quick, "Already going");
    let moved = w.thread_in(&fair, &quick, "The banners");
    let poster = w.thread_in(&launch, &quick, "The poster");
    let stalls = w.thread_in(&fair, &quick, "The stalls");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    for t in [&moved, &poster, &stalls] {
        w.pass(MINUTE);
        assert!(matches!(w.hub(wants(t)).unwrap().output, Output::Queued { .. }));
    }
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moved.clone(), project: Some(launch.clone()) }));

    let before = entry(&w, &stalls);
    let why = |w: &World, t: &ThreadId| entry(w, t).why.unwrap_or_default();
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let paused = QueueHold::Project { project: launch.clone(), state: ProjectState::Paused };
    for t in [&moved, &poster] {
        assert_eq!((why(&w, t).as_str(), entry(&w, t).held), ("the project Spring launch is paused", Some(paused.clone())));
    }
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    for t in [&moved, &poster] {
        assert_eq!((why(&w, t), entry(&w, t).held), (before.why.clone().unwrap(), None));
    }
    assert_eq!(entry(&w, &stalls), before, "the fair's own is not written");

    // Room comes while the launch is paused: the fair's takes it, though the
    // last in line, and the launch's first starts once the launch resumes
    // and there is room again.
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold".into(), keep: Keep::default() }));
    w.hub(ends(&going)).unwrap();
    assert_eq!(state(&w, &stalls), ThreadState::Running);
    w.hub(ends(&stalls)).unwrap();
    assert_eq!((state(&w, &moved), state(&w, &poster)), (ThreadState::Queued, ThreadState::Queued));
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch }));
    assert_eq!((state(&w, &moved), state(&w, &poster)), (ThreadState::Running, ThreadState::Queued));
}

/// A wait for a resource says what holds it while its project is paused,
/// and once the project resumes with the resource still taken, it waits
/// only for the resource again, and says so.
#[test]
fn a_resource_wait_held_by_its_paused_project_waits_only_for_the_resource_once_it_resumes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let printer = w.resource("The printer", 1);
    let holder = w.thread(Some(&launch), "Print the posters");
    let waiter = w.thread(Some(&launch), "Print the flyers");
    let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
    assert_eq!(w.ok(World::agent(&holder), take()).output, Output::Started);
    assert!(matches!(w.ok(World::agent(&waiter), take()).output, Output::Queued { .. }));
    let in_use = format!("{printer} is in use");
    let says = |w: &World| {
        let e = entry(w, &waiter);
        (e.why, e.held)
    };
    assert_eq!(says(&w), (Some(in_use.clone()), None));

    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold".into(), keep: Keep::default() }),
    );
    assert_eq!(
        says(&w),
        (
            Some("the project Spring launch is paused".into()),
            Some(QueueHold::Project { project: launch.clone(), state: ProjectState::Paused })
        )
    );
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    assert_eq!(says(&w), (Some(in_use), None), "nothing holds it once its project resumes");
}

/// A thread whose role may run only at places its project does not offer
/// waits for that to change, and its entry says so in words.
#[test]
fn a_thread_its_role_keeps_from_every_offered_place_says_so() {
    let mut w = World::new();
    let office = w.place("The office machine", 4);
    let laptop = w.place("The laptop", 4);
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &laptop);
    let research = w.role("research", |role| {
        role.may_use = MayUse { connections: Vec::new(), places: vec![office.clone()] }
    });
    let t = w.thread_in(&launch, &research, "The figures");
    assert!(matches!(
        w.hub(wants(&t)).unwrap().output,
        Output::Queued { waits_for: Capacity::Role { .. }, .. }
    ));
    let e = entry(&w, &t);
    assert_eq!(
        e.why.as_deref(),
        Some("the role `research` runs only at the places it names, and none of them is offered")
    );
    assert_eq!(e.held, None);
}

/// Stopping a paused project weighs its queue again: a thread the stop
/// keeps, held while the project was paused, now waits only for room, and
/// one it does not keep leaves the queue.
#[test]
fn stopping_a_paused_project_weighs_what_it_keeps_again() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let research = w.role("research", |role| role.at_once = Some(1));
    let figures = w.outcome(&launch, "Figures collected");
    let hive = w.hive(&launch);
    let start = |w: &mut World, title: &str, outcome: Option<&OutcomeId>| -> ThreadId {
        let mut create = new_thread(Some(&launch), title);
        create.role = Some(research.clone());
        create.outcomes = outcome.into_iter().cloned().collect();
        made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)))
    };
    let running = start(&mut w, "Already going", Some(&figures));
    let kept = start(&mut w, "The figures", Some(&figures));
    let other = start(&mut w, "The press kit", None);
    assert_eq!(w.hub(wants(&running)).unwrap().output, Output::Started);
    w.hub(wants(&kept)).unwrap();
    w.hub(wants(&other)).unwrap();
    let pause = |keep: Vec<OutcomeId>| ProjectPause {
        project: launch.clone(),
        reason: "The figures are being audited.".into(),
        keep: Keep { outcomes: keep, items: Vec::new(), routines: Vec::new() },
    };
    w.ok(w.member(), Command::ProjectPause(pause(Vec::new())));
    let paused = QueueHold::Project { project: launch.clone(), state: ProjectState::Paused };
    assert_eq!(entry(&w, &kept).held, Some(paused));

    w.ok(w.member(), Command::ProjectStop(pause(vec![figures.clone()])));
    let e = entry(&w, &kept);
    assert_eq!(
        (e.why.as_deref(), e.held),
        (Some("the role `research` runs 1 at once, and that many are running"), None),
        "kept by the stop, it waits only for room"
    );
    assert!(!queued(&w).contains(&other), "one the stop does not keep is parked, out of the queue");
    assert_eq!(state(&w, &other), ThreadState::Parked);
}

/// A move-up asked for a person, the hub's when it read a thread as
/// waiting (a member's message for it, or the start its node began).
fn moves_up(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: true,
        move_up_only_if_queued: true,
    })
}

fn cancel(w: &mut World, thread: &ThreadId) {
    w.hub(Command::QueueCancel(OnQueued {
        who: Runner::Thread {
            thread: thread.clone(),
        },
    }))
    .unwrap();
}

/// The hub reads a thread as waiting, and its wait is cancelled before the
/// move-up it sends lands: the move-up is refused, and the thread is left at
/// rest, neither queued again nor started, with room or without. Asked as
/// any other turn (no move-up only), the same thread would start.
#[test]
fn a_move_up_leaves_a_thread_whose_wait_was_cancelled_at_rest() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);

    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    assert!(matches!(w.hub(wants(&woken)).unwrap().output, Output::Queued { .. }));

    // Cancelled between the hub's read and its move-up, with no room.
    cancel(&mut w, &woken);
    assert_eq!(state(&w, &woken), ThreadState::Asleep);
    let refused = w.hub(moves_up(&woken)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(state(&w, &woken), ThreadState::Asleep);
    assert!(queued(&w).is_empty(), "not queued again");

    // With room: still not started.
    w.hub(ends(&going)).unwrap();
    let refused = w.hub(moves_up(&woken)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(state(&w, &woken), ThreadState::Asleep);
    assert!(queued(&w).is_empty());

    // What the flag holds back: asked plain, the same thread starts.
    let plain = Command::HubTurnWanted(TurnWanted {
        thread: woken.clone(),
        person_waiting: true,
        move_up_only_if_queued: false,
    });
    assert_eq!(w.hub(plain).unwrap().output, Output::Started);
}

/// A move-up of a thread that still waits moves it ahead of work nobody
/// waits for, and one of a thread already running leaves it running.
#[test]
fn a_move_up_still_moves_a_waiting_thread_ahead() {
    let mut w = World::new();
    let office = w.place("The office machine", 1);
    model(&mut w, "quick");
    let quick = w.role("quick work", |role| role.model = Some("quick".into()));
    let launch = w.project("Spring launch");
    one_place(&mut w, &launch, &office);

    let going = w.thread_in(&launch, &quick, "Already going");
    let woken = w.thread_in(&launch, &quick, "Woke itself");
    let talk = w.thread_in(&launch, &quick, "Talk");
    assert_eq!(w.hub(wants(&going)).unwrap().output, Output::Started);
    w.pass(MINUTE);
    assert!(matches!(w.hub(wants(&woken)).unwrap().output, Output::Queued { .. }));
    w.pass(MINUTE);
    assert!(matches!(w.hub(wants(&talk)).unwrap().output, Output::Queued { .. }));
    assert_eq!(queued(&w), vec![woken.clone(), talk.clone()]);

    let moved = w.hub(moves_up(&talk)).unwrap();
    assert!(
        matches!(moved.output, Output::Queued { waits_for: Capacity::Place { .. }, .. }),
        "{:?}",
        moved.output
    );
    assert_eq!(events_of(&moved.events, EventKind::QueueMoved).len(), 1);
    assert!(entry(&w, &talk).person_waiting);
    assert_eq!(queued(&w), vec![talk.clone(), woken.clone()]);

    // Running already: nothing to move, and it stays so.
    let running = w.hub(moves_up(&going)).unwrap();
    assert!(matches!(running.output, Output::Skipped { .. }), "{:?}", running.output);
    assert_eq!(state(&w, &going), ThreadState::Running);

    // Room: the person's turn goes first.
    w.hub(ends(&going)).unwrap();
    assert_eq!(state(&w, &talk), ThreadState::Running);
    assert_eq!(state(&w, &woken), ThreadState::Queued);
}

/// The flag is left out of a command when false, and a command written
/// before it existed reads as false: a start asked again after an upgrade is
/// the same command, replayed, not a new one.
#[test]
fn a_turn_wanted_without_the_flag_reads_and_writes_as_before() {
    let thread = ThreadId::parse("thr_01M9C0K53K2QDXSEJMS303A861").unwrap();
    let before = serde_json::json!({ "thread": thread, "person_waiting": true });
    let read: TurnWanted = serde_json::from_value(before.clone()).unwrap();
    assert!(!read.move_up_only_if_queued);
    assert_eq!(serde_json::to_value(&read).unwrap(), before);
    let up = TurnWanted {
        move_up_only_if_queued: true,
        ..read
    };
    assert_eq!(serde_json::to_value(&up).unwrap()["move_up_only_if_queued"], true);
}
