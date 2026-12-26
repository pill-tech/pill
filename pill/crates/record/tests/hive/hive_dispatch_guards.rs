//! What keeps Hive from being woken for nothing, and from running out of
//! sight: a freed slot wakes Hive only for ready work its last check-in was
//! not shown, or left for want of room; work that waited for a check-in
//! gets one only while something is ready that it has not taken in; a
//! hidden worker that a lasting board watch or schedule, or a live routine
//! turning in it, keeps is shown (and its turn's end wakes nobody); and
//! what a thread is told of its asks after its hidden worker was archived
//! reaches a worker of the same scope (the project's live check-in, never
//! one beside it), in a project that may still run work, files taken back
//! with the answer included.
//!
//! Run with `cargo test -p pill-record --test hive hive_dispatch_guards::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, CHECK_IN, EVENT_COALESCE_MS, DISPATCH_LINE, TOLD};

fn project_row(w: &World, id: &ProjectId) -> Project {
    w.store.find::<Project>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The newest hidden check-in of a project that is not archived.
fn check_in_thread(w: &World, project: &ProjectId) -> Option<Thread> {
    let mut all: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| {
            t.project.as_ref() == Some(project)
                && matches!(&t.origin, ThreadOrigin::Hub { why, hidden: true, .. } if why == CHECK_IN)
                && t.state != ThreadState::Archived
        })
        .collect();
    all.sort_by_key(|t| t.created_rev);
    all.pop()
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
    let threads: Vec<Thread> = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project))
        .collect();
    for thread in threads {
        for message in &thread.queued {
            w.ok(
                w.member(),
                Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }),
            );
        }
    }
}

fn held_for(outcome: &OutcomeId, title: &str, role: &RoleId) -> ItemFile {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    // Hive places it: these tests are of Hive's dispatch, which hub-direct
    // dispatch (HM-3, `tests/hive/auto_dispatch.rs`) leaves to opted-out items.
    file.auto_dispatch = Some(false);
    file
}

fn set_at_once(role: &RoleId, at_once: Option<u32>) -> Command {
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
        at_once,
        compact: None,
        text: None,
        stuck_if_silent: None,
        clear: if at_once.is_none() { vec![RoleField::AtOnce] } else { Vec::new() },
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

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// A thread's turn runs: what waits in it is handed over, as the hub hands
/// it to the node.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

/// Ends the turn a thread runs.
fn end(w: &mut World, thread: &ThreadId, how: HowEnded) -> Applied {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd {
        thread: thread.clone(),
        turn,
        how,
        reason: (how != HowEnded::Completed).then(|| "it went wrong".to_owned()),
    }))
    .unwrap()
}

/// What Hive was told in check-ins opened by this change.
fn opened(events: &[Event]) -> Vec<&Event> {
    events_of(events, EventKind::HiveTold).into_iter().filter(|e| e.detail["check_in"] == true).collect()
}

fn set_check_in(project: &ProjectId, minutes: Option<u32>) -> Command {
    Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: project.clone(), minutes, skip_when_inactive: None })
}

/// Files an item, with the events filing it brought.
fn filed(w: &mut World, actor: Actor, file: ItemFile) -> (ItemId, Vec<Event>) {
    let applied = w.ok(actor, Command::ItemFile(file));
    match applied.output {
        Output::Filed { item, .. } => (item, applied.events),
        other => panic!("filing gave {other:?}"),
    }
}

fn sorted(mut ids: Vec<ItemId>) -> Vec<ItemId> {
    ids.sort();
    ids
}

/// A project with an outcome and one item held for its workhorse, filed by
/// its Hive (so nothing is woken for it), nothing waiting to be told.
fn busy(w: &mut World, name: &str) -> (ProjectId, OutcomeId, RoleId) {
    let project = w.project(name);
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    drain(w, &project);
    (project, outcome, workhorse)
}

/// The schedule's next check-in, opened and running.
fn running_check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = check_in_thread(w, project).expect("a check-in is opened").id;
    run(w, &check_in);
    check_in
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

/// A check-in that asked, archived by the member once its turn ended.
fn archived_asker(w: &mut World, project: &ProjectId, title: &str) -> (ThreadId, AskId) {
    let check_in = running_check_in(w, project);
    let ask = raise(w, &check_in, title);
    end(w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    assert_eq!(thread_row(w, &check_in).state, ThreadState::Archived);
    (check_in, ask)
}

// ------------------------------------------------------ freed slots

/// A worker's turn ends with room in its role, and all that is ready was
/// shown to the project's last check-in, which completed and left it ready
/// with room (Hive holds it back on purpose): nobody is woken. While that
/// check-in runs the project is only marked, and the mark is cleared once
/// it completes, with nothing opened. Ready work it was not shown wakes
/// Hive at once, told of it all.
#[test]
fn a_freed_slot_wakes_hive_only_for_work_its_last_check_in_was_not_shown() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(4)));
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    drain(&mut w, &launch);

    // The schedule's check-in is shown the notes, and keeps which.
    let check_in = running_check_in(&mut w, &launch);
    assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes.clone()]);

    // A slot freed while it runs: nobody now, the project marked (what it
    // does with the notes is not known until its turn ends).
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    assert!(project_row(&w, &launch).dispatch_pending);
    let done = end(&mut w, &check_in, HowEnded::Completed);
    assert_eq!(events_of(&done.events, EventKind::ThreadArchived).len(), 1, "it left the notes and went");
    assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes.clone()], "left ready with room");

    // After it, past the cooldown: the mark is cleared, nothing opened. The
    // tick says so, so the project's row is never ahead of the record.
    w.pass(EVENT_COALESCE_MS);
    let before = w.store.revision();
    let tick = w.tick();
    assert!(events_of(&tick, EventKind::ThreadCreated).is_empty());
    let row = project_row(&w, &launch);
    assert!(!row.dispatch_pending, "the mark is cleared");
    assert_eq!((row.rev, w.store.revision()), (before.next(), before.next()), "one revision, the record's: {tick:?}");
    let said = events_of(&tick, EventKind::ProjectHiveCheckedIn);
    assert_eq!(said.len(), 1, "{tick:?}");
    assert_eq!((&said[0].detail["passed"], &said[0].detail["opened"]), (&serde_json::json!("nothing new"), &serde_json::json!(false)));
    // Said once: the next tick writes nothing.
    assert!(w.tick().is_empty());
    assert_eq!(w.store.revision(), before.next());
    // Nor does a slot freed now wake anybody, nor a tick open one.
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty());

    // Work it was not shown: the next freed slot wakes Hive, told of both.
    let (photos, _) = w.file(World::agent(&hive), held_for(&outcome, "Shoot the photos", &workhorse));
    drain(&mut w, &launch);
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 2 ready, unclaimed items for it");
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, check_in);
    let lines = told_lines(&fresh).join("\n");
    assert!(lines.contains(&notes.to_string()) && lines.contains(&photos.to_string()), "{lines}");
    let mut shown = project_row(&w, &launch).check_in_shown;
    shown.sort();
    let mut both = vec![notes, photos];
    both.sort();
    assert_eq!(shown, both);
}

/// Two items held for a role with room for one: the check-in is told of
/// both, places one (its worker fills the role) and completes. The other
/// was left for want of room, not on purpose: the placed worker's turn
/// ending wakes Hive for it, with the schedule on or off.
#[test]
fn a_backlog_left_for_want_of_room_wakes_hive_as_the_slot_frees() {
    a_backlog_left_for_room(None);
}

#[test]
fn a_backlog_left_for_want_of_room_wakes_hive_with_the_schedule_off() {
    a_backlog_left_for_room(Some(0));
}

fn a_backlog_left_for_room(heartbeat: Option<u32>) {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    if heartbeat.is_some() {
        w.ok(w.member(), set_check_in(&launch, heartbeat));
    }
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let (photos, _) = w.file(World::agent(&hive), held_for(&outcome, "Shoot the photos", &workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    let placed = w.thread_in(&launch, &workhorse, "Notes worker");
    drain(&mut w, &launch);

    // A slot freed: one check-in, told of both.
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert_eq!(opened(&ended.events).len(), 1, "{:?}", ended.events);
    let check_in = check_in_thread(&w, &launch).expect("a check-in").id;
    assert_eq!(sorted(project_row(&w, &launch).check_in_shown), sorted(vec![notes.clone(), photos.clone()]));
    run(&mut w, &check_in);

    // It places the notes: their worker runs, and the role is full.
    w.claim(&placed, &notes, 60 * MINUTE).unwrap();
    assert_eq!(w.hub(wants(&placed)).unwrap().output, Output::Started);
    let done = end(&mut w, &check_in, HowEnded::Completed);
    assert_eq!(events_of(&done.events, EventKind::ThreadArchived).len(), 1);
    assert!(project_row(&w, &launch).check_in_shown.is_empty(), "the photos were left for want of room");

    // The notes' worker's turn ends: room for the photos, Hive woken.
    w.pass(EVENT_COALESCE_MS);
    let ended = end(&mut w, &placed, HowEnded::Completed);
    let told = opened(&ended.events);
    assert_eq!(told.len(), 1, "{:?}", ended.events);
    assert_eq!(told[0].detail["why"], "Room in `workhorse`: 1 ready, unclaimed item for it");
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, check_in);
    assert!(told_lines(&fresh).join("\n").contains(&photos.to_string()));
}

/// A worker's slot freed while the check-in runs marks the project. If the
/// check-in completes leaving what is ready there with room (held back on
/// purpose), the mark is cleared and nothing opens.
#[test]
fn a_slot_freed_while_a_check_in_runs_is_settled_by_its_completing() {
    slot_freed_while_a_check_in_runs(HowEnded::Completed);
}

/// The same, but the check-in's turn fails: it took nothing in, so the
/// trailing edge opens a check-in after the cooldown.
#[test]
fn a_slot_freed_while_a_check_in_runs_is_followed_up_if_it_fails() {
    slot_freed_while_a_check_in_runs(HowEnded::Failed);
}

fn slot_freed_while_a_check_in_runs(how: HowEnded) {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    drain(&mut w, &launch);

    let check_in = running_check_in(&mut w, &launch);
    assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes.clone()]);
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    assert!(project_row(&w, &launch).dispatch_pending, "marked while it runs");
    end(&mut w, &check_in, how);

    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    assert!(!project_row(&w, &launch).dispatch_pending);
    if how == HowEnded::Completed {
        assert_eq!(project_row(&w, &launch).check_in_shown, vec![notes]);
        assert!(events_of(&tick, EventKind::ThreadCreated).is_empty(), "{tick:?}");
    } else {
        assert_eq!(opened(&tick).len(), 1, "{tick:?}");
        let trailing = check_in_thread(&w, &launch).expect("a follow-up check-in");
        assert_ne!(trailing.id, check_in);
        assert!(told_lines(&trailing).join("\n").contains(&notes.to_string()));
    }
}

/// A parked outcome resumed with ready work only under one of its parts
/// (filed nowhere on it directly) wakes Hive at once, as work straight
/// under it would; a part still parked of its own keeps its work back.
#[test]
fn resuming_an_outcome_wakes_hive_for_ready_work_under_its_parts() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let part = w.part(&launch, Some(&outcome), "The photos");
    let deeper = w.part(&launch, Some(&part), "The cover shot");
    let still_parked = w.part(&launch, Some(&outcome), "The printed brochure");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let park = |id: &OutcomeId| Command::OutcomePark(OutcomePark { outcome: id.clone(), wake: None });
    w.ok(w.member(), park(&still_parked));
    w.ok(w.member(), park(&outcome));
    let (cover, _) = w.file(World::agent(&hive), held_for(&deeper, "Frame the cover", &workhorse));
    w.file(World::agent(&hive), held_for(&still_parked, "Lay out the brochure", &workhorse));
    drain(&mut w, &launch);

    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    let told = opened(&resumed.events);
    assert_eq!(told.len(), 1, "{:?}", resumed.events);
    let why = told[0].detail["why"].as_str().unwrap_or_default();
    assert!(why.starts_with("Resumed, with ready work") && why.contains(outcome.as_str()), "{why}");
    let lines = told_lines(&check_in_thread(&w, &launch).expect("a check-in is opened")).join("\n");
    assert!(lines.contains("Resumed, with ready work"), "{lines}");
    assert_eq!(w.item(&cover).claim, None, "Hive places it");
}

/// Resumed with ready work only under a part that stays parked: nobody is
/// woken.
#[test]
fn resuming_an_outcome_whose_only_work_sits_under_a_parked_part_wakes_nobody() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let still_parked = w.part(&launch, Some(&outcome), "The printed brochure");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    let park = |id: &OutcomeId| Command::OutcomePark(OutcomePark { outcome: id.clone(), wake: None });
    w.ok(w.member(), park(&still_parked));
    w.ok(w.member(), park(&outcome));
    w.file(World::agent(&hive), held_for(&still_parked, "Lay out the brochure", &workhorse));
    drain(&mut w, &launch);

    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: outcome.clone() }));
    assert!(opened(&resumed.events).is_empty(), "{:?}", resumed.events);
    assert!(check_in_thread(&w, &launch).is_none());
}

/// Work that came while a check-in ran is marked, and gets a check-in of
/// its own after it only while something is ready it has not taken in. A
/// worker running, an item it took meanwhile and a gated item whose ask is
/// open (it waits on the owner) are open work, not ready: the mark is
/// cleared and nothing opens. More room with only that gated item held for
/// the role marks nothing at all.
#[test]
fn work_that_waited_gets_a_check_in_only_for_what_hive_could_place() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    let hive = w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(1)));
    let mut gated = held_for(&outcome, "Publish the notes", &workhorse);
    gated.gate = vec!["outside".into()];
    let (publish, _) = w.file(World::agent(&hive), gated);
    raise_gate(&mut w, &hive, &publish);
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    drain(&mut w, &launch);
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);

    let first = running_check_in(&mut w, &launch);
    // More room while it runs, with only the gated item waiting on its ask
    // held for the role: no news, so nothing is marked.
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    assert!(opened(&raised.events).is_empty(), "{:?}", raised.events);
    assert!(!project_row(&w, &launch).dispatch_pending, "an item waiting on its ask is no news of room");
    // A slot freed while it runs, with work it has not taken in ready for
    // the role, is the project's: marked.
    let (notes, _) = w.file(World::agent(&hive), held_for(&outcome, "Draft the release notes", &workhorse));
    let second = w.thread_in(&launch, &workhorse, "Second worker");
    assert_eq!(w.hub(wants(&second)).unwrap().output, Output::Started);
    let freed = end(&mut w, &second, HowEnded::Completed);
    assert!(opened(&freed.events).is_empty(), "{:?}", freed.events);
    assert!(project_row(&w, &launch).dispatch_pending, "marked while it runs");
    // The worker takes it before the check-in ends: nothing Hive could
    // place is left of it.
    w.ok(World::agent(&worker), Command::ItemClaim(ItemClaim { item: notes, thread: None, lease: HOUR }));
    end(&mut w, &first, HowEnded::Completed);

    // Past the cooldown: only the gated item is ready, and the worker runs.
    w.pass(EVENT_COALESCE_MS);
    let tick = w.tick();
    assert!(events_of(&tick, EventKind::ThreadCreated).is_empty(), "{tick:?}");
    assert!(!project_row(&w, &launch).dispatch_pending, "the mark is cleared");
    // The schedule, due by then, turned off.
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    for _ in 0..3 {
        w.pass(EVENT_COALESCE_MS);
        assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty());
    }
}

/// A gated item filed while the hub is paused waits for it (marked). One
/// whose ask Hive has yet to raise is Hive's to ask about: once the hub
/// runs again it gets a check-in. One whose ask is open waits on the owner:
/// the mark is just cleared.
#[test]
fn a_gated_item_that_waited_for_the_hub_gets_a_check_in_until_its_ask_is_raised() {
    for asked in [false, true] {
        let mut w = World::new();
        let launch = w.project("Spring launch");
        let outcome = w.outcome(&launch, "The press kit");
        let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
        let hive = w.hive(&launch);
        drain(&mut w, &launch);
        w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
        let mut gated = held_for(&outcome, "Publish the notes", &workhorse);
        gated.gate = vec!["outside".into()];
        let member = w.member();
        let (publish, events) = filed(&mut w, member, gated);
        assert!(opened(&events).is_empty(), "{events:?}");
        assert!(project_row(&w, &launch).dispatch_pending, "it waits for the hub");
        if asked {
            raise_gate(&mut w, &hive, &publish);
        }
        drain(&mut w, &launch);

        let resumed = w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
        let mut events = resumed.events;
        events.extend(w.tick());
        assert!(!project_row(&w, &launch).dispatch_pending, "asked: {asked}");
        if asked {
            assert!(opened(&events).is_empty(), "{events:?}");
        } else {
            assert_eq!(opened(&events).len(), 1, "{events:?}");
            let check_in = check_in_thread(&w, &launch).expect("a check-in");
            assert!(told_lines(&check_in).join("\n").contains(&publish.to_string()));
        }
    }
}

/// Hive raises the ask a gated item waits on.
fn raise_gate(w: &mut World, hive: &ThreadId, item: &ItemId) {
    let mut part = PartKind::Approve.example();
    part["id"] = "p1".into();
    w.ok(
        World::agent(hive),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: Some(item.clone()),
            thread: None,
            to: None,
            title: "May the notes go out?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: Some("outside".into()),
            gates: Vec::new(),
            parts: vec![serde_json::from_value(part).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    );
}

// ------------------------------------------------------ lasting workers

/// A hidden check-in that a board watch for good or a repeating schedule
/// keeps past its turn is shown from then on: a discussion with Hive, no
/// longer a check-in, and never archived. One a one-shot watch keeps stays
/// hidden, as one an ask keeps does.
#[test]
fn a_hidden_check_in_a_lasting_watch_or_schedule_keeps_is_shown() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");

    let watching = running_check_in(&mut w, &launch);
    w.ok(
        World::agent(&watching),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }),
    );
    let ended = end(&mut w, &watching, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "it watches the board");
    let row = thread_row(&w, &watching);
    assert!(matches!(&row.origin, ThreadOrigin::Hub { hidden: false, scope: None, .. }), "{:?}", row.origin);
    assert!(!row.origin.is_dispatched_worker());

    // A watch that removes itself once it fires keeps it hidden.
    let once = running_check_in(&mut w, &launch);
    assert_ne!(once, watching, "the shown one is no check-in now");
    w.ok(
        World::agent(&once),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], once: true, ..BoardWatchArgs::default() }),
    );
    let ended = end(&mut w, &once, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "its watch keeps it");
    assert!(thread_row(&w, &once).origin.is_hidden_hub(), "a one-shot watch keeps it hidden");

    // A repeating schedule shows it, whatever became of its turn.
    let scheduling = running_check_in(&mut w, &launch);
    w.ok(
        World::agent(&scheduling),
        Command::BoardSchedule(BoardScheduleArgs {
            body: "Look again".into(),
            wake_only: true,
            in_secs: Some(3600),
            every: Some(3600),
            ..BoardScheduleArgs::default()
        }),
    );
    let ended = end(&mut w, &scheduling, HowEnded::Failed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty());
    assert!(!thread_row(&w, &scheduling).origin.is_hidden_hub(), "a schedule that repeats shows it");

    // A one-off schedule keeps it hidden.
    let later = running_check_in(&mut w, &launch);
    w.ok(
        World::agent(&later),
        Command::BoardSchedule(BoardScheduleArgs { body: "Look once".into(), wake_only: true, in_secs: Some(3600), ..BoardScheduleArgs::default() }),
    );
    end(&mut w, &later, HowEnded::Completed);
    assert!(thread_row(&w, &later).origin.is_hidden_hub(), "a one-off schedule keeps it hidden");
}

/// A hidden worker for one item is shown the same way, and is no longer a
/// worker for that item: its scope is cleared, so it is a discussion with
/// Hive, never the hub's own worker on the item. One whose watch ends with
/// the item stays hidden, as it ends by itself.
#[test]
fn a_hidden_worker_for_one_item_a_lasting_watch_keeps_is_shown_without_its_scope() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    let worker_for = |w: &mut World, title: &str| -> (ItemId, ThreadId) {
        let filed = w.ok(w.member(), Command::ItemFile(held_for(&outcome, title, &workhorse)));
        let Output::Filed { item, .. } = &filed.output else { panic!("filing gave {:?}", filed.output) };
        let told = events_of(&filed.events, EventKind::HiveTold);
        assert_eq!(told.len(), 1, "{:?}", filed.events);
        let thread: ThreadId = told[0].detail["thread"].as_str().unwrap().parse().unwrap();
        assert_eq!(thread_row(w, &thread).origin.hub_scope(), Some(&ReactionScope::Item { item: item.clone() }));
        (item.clone(), thread)
    };

    // A watch for good: shown, its scope cleared, linked to its outcome still.
    let (_, lasting) = worker_for(&mut w, "Draft the release notes");
    run(&mut w, &lasting);
    w.ok(
        World::agent(&lasting),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }),
    );
    let ended = end(&mut w, &lasting, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "it watches the board");
    let row = thread_row(&w, &lasting);
    assert!(matches!(&row.origin, ThreadOrigin::Hub { hidden: false, scope: None, .. }), "{:?}", row.origin);
    assert_eq!(row.origin.hub_scope(), None);
    assert!(!row.origin.is_dispatched_worker(), "never the hub's own worker on the item");
    assert_eq!(row.outcomes, vec![outcome.clone()]);

    // A watch that ends once its item closes keeps it hidden, for its item.
    let (photos, ending) = worker_for(&mut w, "Shoot the photos");
    run(&mut w, &ending);
    w.ok(
        World::agent(&ending),
        Command::BoardWatch(BoardWatchArgs {
            scope: Some("*".into()),
            on: vec![WatchOn::Post],
            until_closed: Some(RowRef::new(RowKind::Item, photos.to_string())),
            ..BoardWatchArgs::default()
        }),
    );
    let ended = end(&mut w, &ending, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "its watch keeps it");
    let row = thread_row(&w, &ending);
    assert!(row.origin.is_hidden_hub(), "a watch that ends with its item keeps it hidden");
    assert_eq!(row.origin.hub_scope(), Some(&ReactionScope::Item { item: photos }));
}

/// What ends by itself keeps a hidden check-in hidden: a watch that lasts
/// until an outcome closes, a schedule that repeats only so many times or
/// for so long. A lasting watch set in a turn cut short shows nothing yet:
/// the turn goes on.
#[test]
fn a_hidden_check_in_what_ends_by_itself_keeps_stays_hidden() {
    let mut w = World::new();
    let (launch, outcome, _) = busy(&mut w, "Spring launch");

    let until_closed = running_check_in(&mut w, &launch);
    w.ok(
        World::agent(&until_closed),
        Command::BoardWatch(BoardWatchArgs {
            scope: Some("*".into()),
            on: vec![WatchOn::Post],
            until_closed: Some(RowRef::new(RowKind::Outcome, outcome.as_str())),
            ..BoardWatchArgs::default()
        }),
    );
    let ended = end(&mut w, &until_closed, HowEnded::Completed);
    assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "its watch keeps it");
    assert!(thread_row(&w, &until_closed).origin.is_hidden_hub(), "it ends with the outcome");

    for (times, for_secs) in [(Some(3), None), (None, Some(4 * 3600))] {
        let bounded = running_check_in(&mut w, &launch);
        w.ok(
            World::agent(&bounded),
            Command::BoardSchedule(BoardScheduleArgs {
                body: "Look again".into(),
                wake_only: true,
                in_secs: Some(3600),
                every: Some(3600),
                times,
                for_secs,
                ..BoardScheduleArgs::default()
            }),
        );
        let ended = end(&mut w, &bounded, HowEnded::Completed);
        assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "its schedule keeps it");
        assert!(thread_row(&w, &bounded).origin.is_hidden_hub(), "it stops repeating by itself: {times:?} {for_secs:?}");
    }

    let cut = running_check_in(&mut w, &launch);
    w.ok(
        World::agent(&cut),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }),
    );
    end(&mut w, &cut, HowEnded::Interrupted);
    assert!(thread_row(&w, &cut).origin.is_hidden_hub(), "cut short, it goes on hidden");
}

/// A check-in that filed items for Hive to place and set a lasting watch is
/// shown as its turn ends: that end is still a check-in's own, so it wakes
/// no fresh one for those items, and what it was shown is forgotten.
#[test]
fn a_check_in_shown_as_its_turn_ends_wakes_nobody() {
    let mut w = World::new();
    let (launch, outcome, workhorse) = busy(&mut w, "Spring launch");
    let check_in = running_check_in(&mut w, &launch);
    assert!(!project_row(&w, &launch).check_in_shown.is_empty());
    w.file(World::agent(&check_in), held_for(&outcome, "Shoot the photos", &workhorse));
    w.ok(
        World::agent(&check_in),
        Command::BoardWatch(BoardWatchArgs { scope: Some("*".into()), on: vec![WatchOn::Post], ..BoardWatchArgs::default() }),
    );
    let ended = end(&mut w, &check_in, HowEnded::Completed);
    assert!(!thread_row(&w, &check_in).origin.is_hidden_hub(), "shown");
    let turn_ended = events_of(&ended.events, EventKind::TurnEnded);
    assert_eq!(turn_ended[0].detail["hidden"], true, "{turn_ended:?}");
    assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    assert!(events_of(&ended.events, EventKind::ThreadCreated).is_empty(), "{:?}", ended.events);
    assert!(project_row(&w, &launch).check_in_shown.is_empty());
}

/// A hidden check-in a live routine turns in (what `check_in_holds` keeps
/// it for) is shown as a turn of it completes or fails, as one a lasting
/// watch keeps is: what the routine runs there is never out of sight, and
/// that end wakes nobody. One cut short goes on hidden.
#[test]
fn a_hidden_check_in_a_live_routine_turns_in_is_shown() {
    for how in [HowEnded::Completed, HowEnded::Failed, HowEnded::Interrupted] {
        let mut w = World::new();
        let (launch, _, _) = busy(&mut w, "Spring launch");
        let check_in = running_check_in(&mut w, &launch);
        w.ok(
            w.member(),
            Command::RoutineCreate(RoutineCreate {
                id: None,
                scope: Scope::Project { project: launch.clone() },
                name: "Look over the night".into(),
                note: String::new(),
                reads: None,
                when: RoutineWhen::Manual,
                does: RoutineDoes::Turn {
                    text: "Look over the night.".into(),
                    thread: None,
                    role: None,
                    to: RoutineTarget::Thread { thread: check_in.clone() },
                    model: None,
                    harness: None,
                    effort: None,
                    speed: None,
                },
                settings: RoutineSettings::default(),
                gate: None,
            }),
        );
        let ended = end(&mut w, &check_in, how);
        let row = thread_row(&w, &check_in);
        assert_ne!(row.state, ThreadState::Archived, "{how:?}: the routine keeps it");
        assert!(events_of(&ended.events, EventKind::ThreadArchived).is_empty(), "{how:?}: {:?}", ended.events);
        assert_eq!(events_of(&ended.events, EventKind::TurnEnded)[0].detail["hidden"], true, "{how:?}");
        assert!(opened(&ended.events).is_empty(), "{how:?}: {:?}", ended.events);
        if how == HowEnded::Interrupted {
            assert!(row.origin.is_hidden_hub(), "cut short, it goes on hidden");
        } else {
            assert!(matches!(&row.origin, ThreadOrigin::Hub { hidden: false, scope: None, .. }), "{how:?}: {:?}", row.origin);
            assert!(!row.origin.is_dispatched_worker());
        }
    }
}

// ------------------------------------------------------ asks of archived workers

/// An answer for an archived check-in, while the project's check-in is
/// live and may be told it: that one hears it, for its next turn. None
/// opens beside it, and it stays the project's check-in.
#[test]
fn an_answer_for_an_archived_check_in_goes_to_the_live_one() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, ask) = archived_asker(&mut w, &launch, "Book the bigger venue?");
    w.pass(10 * MINUTE);
    w.tick();
    let live = check_in_thread(&w, &launch).expect("the schedule's check-in").id;
    assert_ne!(live, first);

    let answered = w.ok(w.member(), yes(&ask));
    assert!(events_of(&answered.events, EventKind::ThreadCreated).is_empty(), "{:?}", answered.events);
    assert_eq!(project_row(&w, &launch).check_in, Some(live.clone()));
    let lines = told_lines(&thread_row(&w, &live));
    assert!(
        lines.iter().any(|l| l.starts_with(&format!("An answer came for an earlier check-in ({first}): ")) && l.contains("Book the bigger venue?")),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l == DISPATCH_LINE), "it says what to do already: {lines:?}");
}

/// An answer taken back after the check-in that asked was archived is never
/// dropped: a fresh check-in hears it, told what to do with it.
#[test]
fn an_answer_taken_back_for_an_archived_check_in_opens_a_fresh_one() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, ask) = answered_then_archived(&mut w, &launch);

    let taken = w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "p1".into() }));
    assert_eq!(events_of(&taken.events, EventKind::ThreadCreated).len(), 1, "{:?}", taken.events);
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, first);
    let lines = told_lines(&fresh);
    assert!(
        lines.iter().any(|l| l.starts_with(&format!("An answer was taken back for an earlier check-in ({first}): The member took back an answer"))),
        "{lines:?}"
    );
    assert_eq!(lines.last().map(String::as_str), Some(DISPATCH_LINE), "{lines:?}");
}

/// The same in a project archived since: no Hive works there to tell, and
/// nothing opens, for an answer (an optional part answered after the ask
/// was, as archiving the project withdraws an ask still open) or an answer
/// taken back.
#[test]
fn an_archived_project_opens_no_worker_for_an_archived_check_in() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let check_in = running_check_in(&mut w, &launch);
    let mut approve = PartKind::Approve.example();
    approve["id"] = "p1".into();
    let optional = serde_json::json!({ "id": "p2", "kind": "text", "required": false, "question": "Anything else?" });
    let ask: AskId = made(&w.ok(
        World::agent(&check_in),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
            project: None,
            id: None,
            item: None,
            thread: Some(check_in.clone()),
            to: None,
            title: "Book the bigger venue?".into(),
            attachments: Vec::new(),
            blocking: false,
            gate: None,
            gates: Vec::new(),
            parts: vec![serde_json::from_value(approve).unwrap(), serde_json::from_value(optional).unwrap()],
            together: false,
            brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
            blocks: Vec::new(),
        }),
    ));
    end(&mut w, &check_in, HowEnded::Completed);
    w.ok(w.member(), yes(&ask));
    run(&mut w, &check_in);
    end(&mut w, &check_in, HowEnded::Completed);
    if thread_row(&w, &check_in).state != ThreadState::Archived {
        w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    }
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: launch.clone() }));

    let more = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p2".into(),
            value: AnswerValue::Text { text: "Order the banners too".into() },
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
    assert!(events_of(&more.events, EventKind::ThreadCreated).is_empty(), "{:?}", more.events);
    let taken = w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "p1".into() }));
    assert!(events_of(&taken.events, EventKind::ThreadCreated).is_empty(), "{:?}", taken.events);
    assert!(check_in_thread(&w, &launch).is_none());
}

/// A file answered to an archived check-in goes, as a file, to the live
/// check-in or a fresh one. Taken back before that worker's turn takes it,
/// the file comes out of what waits there, beside the line saying so.
#[test]
fn a_file_taken_back_for_an_archived_check_in_is_never_handed_on() {
    for live in [true, false] {
        let mut w = World::new();
        let (launch, _, _) = busy(&mut w, "Spring launch");
        let (first, ask) = file_asker(&mut w, &launch);
        if live {
            w.pass(10 * MINUTE);
            w.tick();
        }
        let contract = contract();
        let value = AnswerValue::Files { files: vec![contract.id.clone()], stored: vec![StoredFile::from(&contract)] };
        w.ok(
            w.member(),
            Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: vec![contract.clone()], ask: ask.clone(), part: "p1".into(), value, through: "the app".into(), note: String::new(), expect_rev: None }),
        );
        let to = check_in_thread(&w, &launch).expect("a check-in told of it");
        assert_ne!(to.id, first);
        let files = |t: &Thread| t.queued.iter().flat_map(|m| m.attachments.iter().map(|a| a.id.clone())).collect::<Vec<_>>();
        assert_eq!(files(&to), vec![contract.id.clone()], "live: {live}");

        let taken = w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "p1".into() }));
        assert!(events_of(&taken.events, EventKind::ThreadCreated).is_empty(), "{:?}", taken.events);
        let after = thread_row(&w, &to.id);
        assert!(files(&after).is_empty(), "live: {live}: {:?}", after.queued);
        let lines = told_lines(&after);
        assert!(lines.iter().any(|l| l.starts_with(&format!("An answer was taken back for an earlier check-in ({first})"))), "{lines:?}");
    }
}

/// The check-in archived once the file waited in its own queue: taken back,
/// the file comes out of there too, so it is never handed on by a restore.
#[test]
fn a_file_taken_back_comes_out_of_an_archived_check_ins_own_queue() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, ask) = file_asker(&mut w, &launch);
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: first.clone() }));
    let contract = contract();
    let value = AnswerValue::Files { files: vec![contract.id.clone()], stored: vec![StoredFile::from(&contract)] };
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: vec![contract.clone()], ask: ask.clone(), part: "p1".into(), value, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let files = |w: &World| thread_row(w, &first).queued.iter().flat_map(|m| m.attachments.iter().map(|a| a.id.clone())).collect::<Vec<_>>();
    assert_eq!(files(&w), vec![contract.id.clone()], "the premise: it waits in its own queue");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: first.clone() }));

    w.ok(w.member(), Command::AskTakeBack(AskTakeBack { ask, part: "p1".into() }));
    let after = thread_row(&w, &first);
    assert!(files(&w).is_empty(), "{:?}", after.queued);
    assert!(told_lines(&after).iter().any(|l| l.starts_with("The member took back an answer")), "{:?}", after.queued);
}

/// A check-in that asked for a file, archived by the member once its turn
/// ended.
fn file_asker(w: &mut World, project: &ProjectId) -> (ThreadId, AskId) {
    let check_in = running_check_in(w, project);
    let part: NewPart = serde_json::from_value(serde_json::json!({"id": "p1", "kind": "file", "question": "Upload the venue contract"})).unwrap();
    let ask: AskId = made(&w.ok(
        World::agent(&check_in),
        Command::AskRaise(AskRaise {
            deliverables: Vec::new(),
            retention_sources: Default::default(),
            kept_media: Vec::new(),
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
    AttachmentMeta { pages: None, encrypted: false,
        id: "att_01ARZ3NDEKTSV4RRFFQ69G5FC3".parse().unwrap(),
        sha256: "cd".repeat(32),
        size: 4_096,
        mime: "application/pdf".into(),
        declared_mime: None,
        name: "contract.pdf".into(),
        class: AttachmentClass::Pdf,
        dims: None,
        runs_at: None,
        path: "attachments/contract.pdf".into(),
        derivatives: Vec::new(),
    }
}

/// In a paused project the answer is never dropped: a fresh check-in takes
/// it, and its turn waits until the project is resumed, as every thread's
/// does there.
#[test]
fn a_paused_project_holds_the_fresh_check_in_until_it_resumes() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, ask) = archived_asker(&mut w, &launch, "Book the bigger venue?");
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause { project: launch.clone(), reason: "On hold".into(), keep: Keep::default() }),
    );

    let answered = w.ok(w.member(), yes(&ask));
    assert_eq!(events_of(&answered.events, EventKind::ThreadCreated).len(), 1, "{:?}", answered.events);
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, first);
    assert!(told_lines(&fresh).iter().any(|l| l.contains("Book the bigger venue?")));
    let held = w.hub(wants(&fresh.id)).unwrap();
    assert!(matches!(held.output, Output::Queued { .. }), "paused: {:?}", held.output);
    assert_eq!(thread_row(&w, &fresh.id).state, ThreadState::Queued);

    // Resumed: it runs, now or as soon as it asks.
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    if thread_row(&w, &fresh.id).state != ThreadState::Running {
        let started = w.hub(wants(&fresh.id)).unwrap();
        assert_eq!(started.output, Output::Started, "{:?}", started.output);
    }
    assert_eq!(thread_row(&w, &fresh.id).state, ThreadState::Running);
}

/// Answers given together (`ask.answer_many`) to two asks of a check-in
/// archived since are never dropped: one fresh check-in hears both, in one
/// message, each said to be for the earlier one, told what to do once.
#[test]
fn answers_given_together_for_an_archived_check_in_reach_one_fresh_worker() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, venue, catering) = archived_with_two_asks(&mut w, &launch);

    let answered = w.ok(w.member(), answer_both(&venue, &catering));
    assert_eq!(answered.output, Output::Batch { answered: 2, left: 0, left_asks: Vec::new() });
    assert_eq!(events_of(&answered.events, EventKind::ThreadCreated).len(), 1, "{:?}", answered.events);
    let fresh = check_in_thread(&w, &launch).expect("a fresh check-in");
    assert_ne!(fresh.id, first);
    assert_eq!(project_row(&w, &launch).check_in, Some(fresh.id.clone()));
    let told: Vec<_> = fresh.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).collect();
    assert_eq!(told.len(), 1, "one message: {:?}", fresh.queued);
    let lines = told_lines(&fresh);
    let came = format!("An answer came for an earlier check-in ({first}): ");
    for title in ["Book the bigger venue?", "Order the catering?"] {
        assert!(lines.iter().any(|l| l.starts_with(&came) && l.contains(title)), "{title}: {lines:?}");
    }
    assert_eq!(lines.iter().filter(|l| *l == DISPATCH_LINE).count(), 1, "{lines:?}");
    assert_eq!(lines.last().map(String::as_str), Some(DISPATCH_LINE), "{lines:?}");
}

/// The same answers while the project's check-in is live and may be told
/// them: that one hears both, in one message, for its next turn. None opens
/// beside it, and it stays the project's check-in. (An archived project
/// has no open asks left to answer together: archiving it withdraws them;
/// what reaches its archived workers afterwards, an answer taken back, is
/// `an_archived_project_opens_no_worker_for_an_archived_check_in`.)
#[test]
fn answers_given_together_for_an_archived_check_in_go_to_the_live_one() {
    let mut w = World::new();
    let (launch, _, _) = busy(&mut w, "Spring launch");
    let (first, venue, catering) = archived_with_two_asks(&mut w, &launch);
    w.pass(10 * MINUTE);
    w.tick();
    let live = check_in_thread(&w, &launch).expect("the schedule's check-in").id;
    assert_ne!(live, first);

    let answered = w.ok(w.member(), answer_both(&venue, &catering));
    assert_eq!(answered.output, Output::Batch { answered: 2, left: 0, left_asks: Vec::new() });
    assert!(events_of(&answered.events, EventKind::ThreadCreated).is_empty(), "{:?}", answered.events);
    assert_eq!(project_row(&w, &launch).check_in, Some(live.clone()));
    let row = thread_row(&w, &live);
    let lines = told_lines(&row);
    let came = format!("An answer came for an earlier check-in ({first}): ");
    for title in ["Book the bigger venue?", "Order the catering?"] {
        assert!(lines.iter().any(|l| l.starts_with(&came) && l.contains(title)), "{title}: {lines:?}");
    }
    assert!(!lines.iter().any(|l| l == DISPATCH_LINE), "it says what to do already: {lines:?}");
    let told: Vec<_> = row.queued.iter().filter(|m| m.id.starts_with(TOLD) && matches!(m.by, Actor::Hub)).collect();
    assert_eq!(told.len(), 1, "one message: {:?}", row.queued);
}

/// A check-in that raised two asks, archived by the member once its turn
/// ended.
fn archived_with_two_asks(w: &mut World, project: &ProjectId) -> (ThreadId, AskId, AskId) {
    let check_in = running_check_in(w, project);
    let venue = raise(w, &check_in, "Book the bigger venue?");
    let catering = raise(w, &check_in, "Order the catering?");
    end(w, &check_in, HowEnded::Completed);
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: check_in.clone() }));
    assert_eq!(thread_row(w, &check_in).state, ThreadState::Archived);
    (check_in, venue, catering)
}

fn answer_both(first: &AskId, second: &AskId) -> Command {
    let one = |ask: &AskId| OneAnswer { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, note: String::new(), expect_rev: None };
    Command::AskAnswerMany(AskAnswerMany { retention_sources: Default::default(), kept_files: Vec::new(), answers: vec![one(first), one(second)], through: "the app".into() })
}

/// A check-in asks, takes the answer in its next turn and is archived; the
/// member archives nothing by hand.
fn answered_then_archived(w: &mut World, project: &ProjectId) -> (ThreadId, AskId) {
    let check_in = running_check_in(w, project);
    let ask = raise(w, &check_in, "Book the bigger venue?");
    end(w, &check_in, HowEnded::Completed);
    w.ok(w.member(), yes(&ask));
    run(w, &check_in);
    let ended = end(w, &check_in, HowEnded::Completed);
    assert_eq!(events_of(&ended.events, EventKind::ThreadArchived).len(), 1, "answered and taken: it goes");
    (check_in, ask)
}

/// Work under a parked outcome, or beneath one, waits for it to resume:
/// filing it, a freed slot, a raised limit and a claim let go wake nobody
/// for it. Resumed, its outcome wakes Hive, told of both.
#[test]
fn work_under_a_parked_outcome_wakes_hive_only_once_it_resumes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    w.ok(w.member(), set_check_in(&launch, Some(0)));
    let parked = w.outcome(&launch, "The autumn kit");
    let beneath = w.part(&launch, Some(&parked), "Its photos");
    let workhorse = w.project_role(&launch, ProjectRole::Workhorse);
    w.hive(&launch);
    w.ok(w.member(), set_at_once(&workhorse, Some(2)));
    w.ok(w.member(), Command::OutcomePark(OutcomePark { outcome: parked.clone(), wake: None }));
    let worker = w.thread_in(&launch, &workhorse, "Worker");
    let holder = w.thread_in(&launch, &workhorse, "Holder");
    drain(&mut w, &launch);

    // Filed: nobody woken.
    let member = w.member();
    let (direct, events) = filed(&mut w, member.clone(), held_for(&parked, "Write the autumn notes", &workhorse));
    assert!(opened(&events).is_empty(), "{events:?}");
    let (nested, events) = filed(&mut w, member, held_for(&beneath, "Pick the autumn photos", &workhorse));
    assert!(opened(&events).is_empty(), "{events:?}");
    assert!(check_in_thread(&w, &launch).is_none());
    w.pass(EVENT_COALESCE_MS);

    // A slot freed, past the cooldown: nobody.
    assert_eq!(w.hub(wants(&worker)).unwrap().output, Output::Started);
    let ended = end(&mut w, &worker, HowEnded::Completed);
    assert!(opened(&ended.events).is_empty(), "{:?}", ended.events);
    // More room in the role: nobody.
    let raised = w.ok(w.member(), set_at_once(&workhorse, Some(3)));
    assert!(opened(&raised.events).is_empty(), "{:?}", raised.events);
    // A claim on it let go: nobody.
    w.claim(&holder, &direct, 60 * MINUTE).unwrap();
    let let_go = w.ok(World::agent(&holder), Command::ItemRelease(ItemRelease { item: direct.clone(), note: None }));
    assert!(opened(&let_go.events).is_empty(), "{:?}", let_go.events);
    assert!(events_of(&w.tick(), EventKind::ThreadCreated).is_empty());
    assert!(check_in_thread(&w, &launch).is_none(), "no check-in for parked work");

    // Resumed: Hive is woken, told of both.
    w.pass(EVENT_COALESCE_MS);
    let resumed = w.ok(w.member(), Command::OutcomeResume(OnOutcome { outcome: parked.clone() }));
    assert_eq!(opened(&resumed.events).len(), 1, "{:?}", resumed.events);
    let lines = told_lines(&check_in_thread(&w, &launch).expect("a check-in")).join("\n");
    assert!(lines.contains(direct.as_str()) && lines.contains(nested.as_str()), "{lines}");
}
