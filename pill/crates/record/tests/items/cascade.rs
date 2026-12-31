//! Nothing outlives its owner: pausing a project holds its open asks and
//! its routines until it goes on again; archiving it, or removing a thread,
//! stops what it owns for good. Settling a thread withdraws the open asks
//! nobody acts on once it is settled, and stops nothing more. The
//! preflight read lists what would stop before it is done.
//!
//! Run with `cargo test -p pill-record --test items cascade::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::reads::{LifecycleAction, LifecyclePreflight, LifecycleTarget};
use pill_proto::*;

fn approval(title: &str) -> AskRaise {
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
        parts: vec![serde_json::from_value(PartKind::Approve.example()).expect("an example is a part")],
        together: false,
        brief: pill_proto::Brief { context: "A thread asks so its work can go on: this ask is a test fixture.".into(), ..Default::default() },
        blocks: Vec::new(),
    }
}

fn raised(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("raising gave {other:?}"),
    }
}

fn ask(w: &World, id: &AskId) -> Ask {
    w.store.find::<Ask>(id.as_str()).unwrap().unwrap()
}

fn routine(w: &World, id: &RoutineId) -> Routine {
    w.store.find::<Routine>(id.as_str()).unwrap().unwrap()
}

fn turning_in(scope: Scope, name: &str, thread: &ThreadId) -> Command {
    Command::RoutineCreate(RoutineCreate {
        id: None,
        scope,
        name: name.into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Every { interval: HOUR },
        does: RoutineDoes::Turn { text: "Look at the notes again".into(), thread: Some(thread.clone()), role: None, to: RoutineTarget::NewThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    })
}

fn preflight(w: &World, action: LifecycleAction, target: LifecycleTarget) -> pill_proto::reads::WhatStops {
    w.store.what_stops(&LifecyclePreflight { action, target }, &|_| true, &|_| true).unwrap()
}

fn ids(rows: &[pill_proto::reads::Stopping]) -> Vec<String> {
    rows.iter().map(|r| r.id.clone()).collect()
}

fn pause(project: &ProjectId) -> Command {
    Command::ProjectPause(ProjectPause { project: project.clone(), reason: "Waiting on the launch date".into(), keep: Keep::default() })
}

/// Paused, a project's open asks are held: still open, asked of nobody, so
/// the thread is not Needs you. Its routines hold too. Resumed, the asks
/// are asked again. The preflight says so before.
#[test]
fn a_pause_holds_asks_and_routines_until_it_resumes() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    // Hive's asks are the member's; a worker's go to Hive.
    let writer = w.hive(&launch);
    let open = raised(&w.ok(World::agent(&writer), Command::AskRaise(approval("Publish the notes"))));
    let tick: RoutineId = made(&w.ok(w.member(), turning_in(Scope::Project { project: launch.clone() }, "Nudge the notes", &writer)));
    let status = |w: &World| {
        let asks = w.store.all::<Ask>().unwrap();
        let row = w.store.find::<Thread>(writer.as_str()).unwrap().unwrap();
        thread_status(&row, asks.iter())
    };
    assert_eq!(status(&w), ThreadStatus::NeedsYou);

    let before = preflight(&w, LifecycleAction::Pause, LifecycleTarget::Project { project: launch.clone() });
    assert!(before.asks_held);
    assert_eq!(before.asks.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), [open.id.as_str()]);
    assert_eq!(before.routines.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Nudge the notes"]);

    w.ok(w.member(), pause(&launch));
    let held = ask(&w, &open.id);
    assert_eq!(held.state, AskState::Open);
    assert!(held.held.is_some());
    assert_ne!(status(&w), ThreadStatus::NeedsYou, "a held ask asks nobody");
    let refused = w.hub(Command::HubRunStarted(RunStart { id: None, routine: tick.clone(), asked: false, cause: None }));
    assert!(refused.is_err(), "a paused project's routine waits");
    assert_eq!(routine(&w, &tick).state, RoutineState::On, "held, not turned off");

    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    assert!(ask(&w, &open.id).held.is_none());
    assert_eq!(status(&w), ThreadStatus::NeedsYou);
}

/// Archived, a project's routines turn off and its open asks are withdrawn.
#[test]
fn archiving_a_project_stops_what_it_owns() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.thread(Some(&launch), "Write the notes");
    let open = raised(&w.ok(World::agent(&writer), Command::AskRaise(approval("Publish the notes"))));
    let tick: RoutineId = made(&w.ok(w.member(), turning_in(Scope::Project { project: launch.clone() }, "Nudge the notes", &writer)));
    let before = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Project { project: launch.clone() });
    assert!(!before.asks_held);
    assert!(before.asks.iter().any(|a| a.id == open.id.to_string()));
    assert!(before.threads.iter().any(|t| t.id == writer.to_string()));
    w.ok(w.member(), Command::ProjectArchive(OnProject { project: launch.clone() }));
    assert_eq!(ask(&w, &open.id).state, AskState::Withdrawn);
    assert_eq!(routine(&w, &tick).state, RoutineState::Off);
}

/// A caller that may not see a thread of the project (a contact's
/// conversation routed into it, read by a thread of work) is told nothing
/// of it: not the thread, not its asks, not its wakes, not a routine that
/// turns in it. A caller that sees everything is told it all, as before.
#[test]
fn a_thread_the_caller_may_not_see_is_never_named_in_what_stops() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.thread(Some(&launch), "Write the notes");
    let maya = w.thread(Some(&launch), "Maya");
    let ours = raised(&w.ok(World::agent(&writer), Command::AskRaise(approval("Publish the notes"))));
    let hers = raised(&w.ok(World::agent(&maya), Command::AskRaise(approval("Open the pelican gate"))));
    for thread in [&writer, &maya] {
        w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(w.now + DAY), event: None }));
    }
    let asked = LifecyclePreflight { action: LifecycleAction::Archive, target: LifecycleTarget::Project { project: launch.clone() } };

    let all = w.store.what_stops(&asked, &|_| true, &|_| true).unwrap();
    let ids = |rows: &[pill_proto::reads::Stopping]| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert!(ids(&all.threads).contains(&maya.to_string()), "{all:?}");
    assert!(ids(&all.asks).contains(&hers.id.to_string()), "{all:?}");
    assert_eq!(all.wakes, 2);

    let held = maya.clone();
    let sees_routine = |r: &Routine| r.does.named_thread().as_ref() != Some(&held);
    let sees_thread = |t: &ThreadId| t != &held;
    let seen = w.store.what_stops(&asked, &sees_routine, &sees_thread).unwrap();
    let threads = ids(&seen.threads);
    assert!(threads.contains(&writer.to_string()) && !threads.contains(&maya.to_string()), "{seen:?}");
    assert_eq!(threads.len(), all.threads.len() - 1, "only the held thread is left out: {seen:?}");
    assert_eq!(ids(&seen.asks), [ours.id.to_string()], "{seen:?}");
    assert_eq!(seen.wakes, 1, "a held thread's wake is not counted");
    let said = format!("{seen:?}");
    assert!(!said.contains("Maya") && !said.contains("pelican"), "{said}");

    // Paused, the same: a held thread's open ask is not named as held.
    let paused = w.store.what_stops(&LifecyclePreflight { action: LifecycleAction::Pause, ..asked }, &sees_routine, &sees_thread).unwrap();
    assert_eq!(ids(&paused.asks), [ours.id.to_string()], "{paused:?}");
}

/// Settling a thread is not pausing: a routine that starts turns in it
/// stays on. Its open asks nobody acts on once it is settled are withdrawn
/// with it, as its preflight says first; a proposal the record applies by
/// itself, and a hidden hub thread's asks, stay. Removing it stops the
/// routine for good.
#[test]
fn settling_stops_nothing_and_removing_stops_what_it_owned() {
    let mut w = World::new();
    let desk = w.thread(None, "The desk");
    let open = raised(&w.ok(World::agent(&desk), Command::AskRaise(approval("Send the summary"))));
    let tick: RoutineId = made(&w.ok(w.member(), turning_in(Scope::Workspace, "Morning summary", &desk)));

    let settling = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Thread { thread: desk.clone() });
    assert_eq!(ids(&settling.asks), [open.id.to_string()], "settling says it withdraws the ask: {settling:?}");
    assert!(settling.routines.is_empty(), "and stops no routine");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: desk.clone() }));
    assert_eq!(routine(&w, &tick).state, RoutineState::On, "settling is not pausing");
    assert_eq!(ask(&w, &open.id).state, AskState::Withdrawn);
    let refused = w.store.what_stops(&LifecyclePreflight { action: LifecycleAction::Pause, target: LifecycleTarget::Thread { thread: desk.clone() } }, &|_| true, &|_| true);
    assert!(refused.is_err(), "a thread is not paused");
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: desk.clone() }));
    assert_eq!(ask(&w, &open.id).state, AskState::Withdrawn, "restoring brings no ask back");

    let again = raised(&w.ok(World::agent(&desk), Command::AskRaise(approval("Send the summary again"))));
    let before = preflight(&w, LifecycleAction::Remove, LifecycleTarget::Thread { thread: desk.clone() });
    assert_eq!(before.routines.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Morning summary"]);
    assert_eq!(before.asks.len(), 1);
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: desk.clone() }.into()));
    assert_eq!(routine(&w, &tick).state, RoutineState::Off, "a routine with no thread to run in stops");
    assert_eq!(ask(&w, &again.id).state, AskState::Withdrawn);
}

/// Settling's preflight names exactly the asks settling withdraws: not a
/// hidden hub thread's, nor a proposal the record applies by itself.
#[test]
fn settlings_preflight_leaves_out_the_asks_that_stay() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let talk = w.discussion(&launch, "The press kit");
    let question = raised(&w.ok(World::agent(&talk), Command::AskRaise(approval("Send the press kit"))));
    let proposal: AskId = made(&w.ok(
        World::agent(&talk),
        Command::OutcomePropose(OutcomePropose { id: None, title: "Press kit ready".into(), statement: String::new() }),
    ));
    let settling = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Thread { thread: talk.clone() });
    assert_eq!(ids(&settling.asks), [question.id.to_string()], "the proposal stays: {settling:?}");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: talk.clone() }));
    assert_eq!(ask(&w, &question.id).state, AskState::Withdrawn);
    assert_eq!(ask(&w, &proposal).state, AskState::Open);

    let mut create = new_thread(Some(&launch), "Check-in");
    create.origin = Some(ThreadOrigin::Hub { why: "Check-in".into(), hidden: true, scope: None });
    let hidden: ThreadId = made(&w.hub(Command::ThreadCreate(create)).unwrap());
    let kept = raised(&w.ok(World::agent(&hidden), Command::AskRaise(approval("Place the ready work"))));
    let settling = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Thread { thread: hidden.clone() });
    assert!(settling.asks.is_empty(), "a hidden hub thread keeps its asks: {settling:?}");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: hidden.clone() }));
    assert_eq!(ask(&w, &kept.id).state, AskState::Open);
}

fn chat() -> Command {
    Command::ConnectionMake(ConnectionMake {
        id: None,
        name: "The team chat".into(),
        reader: "blob:reader-1".into(),
        runs_on: RunsOn::Kind { kind: "any".into() },
        declares: Declares { reads: vec![Readable { what: "#launch".into(), options: Vec::new() }], ..Declares::default() },
        credential: Some("team-chat".into()),
        kind: None,
        backend: ConnectionBackend::Reader,
        summary: None,
        use_when: None,
        reach: None,
        reader_text: None,
    })
}

fn sweep(name: &str, connection: &ConnectionId) -> Command {
    Command::RoutineCreate(RoutineCreate {
        id: None,
        scope: Scope::Workspace,
        name: name.into(),
        note: String::new(),
        reads: Some(Reads { connection: connection.clone(), what: "#launch".into() }),
        when: RoutineWhen::Every { interval: HOUR },
        does: RoutineDoes::File { outcome: None },
        settings: RoutineSettings::default(),
        gate: None,
    })
}

fn remove(connection: &ConnectionId, then: Option<RemoveThen>) -> Command {
    Command::ConnectionRemove(ConnectionRemove { connection: connection.clone(), then })
}

/// Removing a connection in use asks what becomes of its routines: purged,
/// they go; kept, they stay, off. Either way they stop.
#[test]
fn removing_a_connection_purges_or_keeps_its_routines() {
    let mut w = World::new();
    let one: ConnectionId = made(&w.ok(w.member(), chat()));
    let swept: RoutineId = made(&w.ok(w.member(), sweep("Sweep the chat", &one)));
    let before = preflight(&w, LifecycleAction::Remove, LifecycleTarget::Connection { connection: one.clone() });
    assert_eq!(before.routines.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Sweep the chat"]);
    let refused = w.refused(w.member(), remove(&one, None));
    assert!(refused.to_string().contains("Sweep the chat") && refused.to_string().contains("purge"), "{refused}");
    w.ok(w.member(), remove(&one, Some(RemoveThen::Keep)));
    assert_eq!(routine(&w, &swept).state, RoutineState::Off);
    assert!(w.store.find::<Connection>(one.as_str()).unwrap().is_none());

    let two: ConnectionId = made(&w.ok(w.member(), chat()));
    let gone: RoutineId = made(&w.ok(w.member(), sweep("Sweep it again", &two)));
    w.ok(w.member(), remove(&two, Some(RemoveThen::Purge)));
    assert!(w.store.find::<Routine>(gone.as_str()).unwrap().is_none());
}

/// An ask raised while its project is paused is held at once, like those
/// the pause held: it asks nobody, so its thread is not Needs you, and it
/// is asked again when the project resumes.
#[test]
fn an_ask_raised_in_a_paused_project_is_held_at_once() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.hive(&launch);
    w.ok(w.member(), pause(&launch));
    let late = raised(&w.ok(World::agent(&writer), Command::AskRaise(approval("Publish the notes"))));
    let held = ask(&w, &late.id);
    assert_eq!(held.state, AskState::Open);
    assert!(held.held.is_some(), "held from the moment it is raised");
    let status = |w: &World| {
        let asks = w.store.all::<Ask>().unwrap();
        let row = w.store.find::<Thread>(writer.as_str()).unwrap().unwrap();
        thread_status(&row, asks.iter())
    };
    assert_ne!(status(&w), ThreadStatus::NeedsYou, "a held ask asks nobody");
    w.ok(w.member(), Command::ProjectResume(OnProject { project: launch.clone() }));
    assert!(ask(&w, &late.id).held.is_none());
    assert_eq!(status(&w), ThreadStatus::NeedsYou);

    // Not paused: an ask is raised as it always was.
    let open = raised(&w.ok(World::agent(&writer), Command::AskRaise(approval("Send the summary"))));
    assert!(ask(&w, &open.id).held.is_none());
}

/// Archived, a project also ends what its settled threads left behind:
/// their wakes. Their board watches are gone already: settling a thread
/// ends them at once (HM-1), and its preflight says so.
#[test]
fn archiving_a_project_ends_what_its_settled_threads_left() {
    use pill_proto::board::{BoardWatch, BoardWatchArgs};
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let done = w.thread(Some(&launch), "Settled work");
    w.ok(World::agent(&done), Command::BoardWatch(BoardWatchArgs { scope: Some("dev/".into()), ..BoardWatchArgs::default() }));
    w.ok(w.member(), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: done.clone() }, due_at: Some(w.now + DAY), event: None }));
    let settling = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Thread { thread: done.clone() });
    assert_eq!(settling.watches.len(), 1, "settling it ends its watch");
    assert_eq!(settling.wakes, 0, "and leaves its wakes");
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: done.clone() }));
    let watches = |w: &World| w.store.all::<BoardWatch>().unwrap();
    assert!(watches(&w).is_empty(), "settling ended its watch at once");
    let before = preflight(&w, LifecycleAction::Archive, LifecycleTarget::Project { project: launch.clone() });
    assert!(before.watches.is_empty());

    w.ok(w.member(), Command::ProjectArchive(OnProject { project: launch.clone() }));
    assert!(watches(&w).is_empty());
    let wakes: Vec<Wake> = w.store.all::<Wake>().unwrap().into_iter().filter(|k| matches!(&k.target, WakeTarget::Thread { thread } if thread == &done)).collect();
    assert!(!wakes.is_empty());
    assert!(wakes.iter().all(|k| k.state == WakeState::Cancelled), "{wakes:?}");
}


// ------------------------------------- an archived project runs no turn again

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn entry(w: &World, who: &Runner) -> Option<QueueEntry> {
    w.store.find::<QueueEntry>(&who.key()).unwrap()
}

fn runs(thread: &ThreadId) -> Runner {
    Runner::Thread { thread: thread.clone() }
}

fn say(thread: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn stop(project: &ProjectId) -> Command {
    Command::ProjectStop(ProjectPause { project: project.clone(), reason: "Not now".into(), keep: Keep::default() })
}

fn archive(project: &ProjectId) -> Command {
    Command::ProjectArchive(OnProject { project: project.clone() })
}

/// A project whose hidden Hive check-in was told it is due and has taken no
/// turn yet, and a worker of it with an open ask: archiving it withdraws
/// that ask, which has the queue weighed again in the same change.
fn checked_in_with_an_open_ask(w: &mut World) -> (ProjectId, ThreadId, ThreadId, AskId) {
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let hive = w.hive(&launch);
    let mut file = item_under(&outcome, "Draft the release notes");
    file.holder = Some(Holder::Agent { role: Some(w.project_role(&launch, ProjectRole::Workhorse)) });
    file.auto_dispatch = Some(false);
    w.file(World::agent(&hive), file);
    let writer = w.thread(Some(&launch), "Write the notes");
    let open = raised(&w.ok(World::agent(&hive), Command::AskRaise(approval("Publish the notes")))).id;
    w.pass(10 * MINUTE);
    w.tick();
    let check_in = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| t.project.as_ref() == Some(&launch) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .expect("a check-in is opened");
    assert!(check_in.queued.iter().any(|m| m.id.starts_with("told:")), "the premise: it was told it is due: {:?}", check_in.queued);
    (launch, check_in.id, writer, open)
}

fn job(thread: &ThreadId) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "print flyers".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

/// Archived for good: no turn started or let in by it, `thread` at rest
/// with no place in the queue, and nothing after (room, a tick, a turn
/// wanted) runs it.
fn runs_no_more(w: &mut World, applied: &Applied, thread_id: &ThreadId) {
    for kind in [EventKind::TurnStarted, EventKind::QueueAdmitted] {
        assert!(events_of(&applied.events, kind).is_empty(), "{kind:?}: {:?}", events_of(&applied.events, kind));
    }
    let refused = w.hub(wants(thread_id)).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("its project is archived"), "{refused}");
    w.pass(DAY);
    let later = w.tick();
    assert!(events_of(&later, EventKind::TurnStarted).is_empty(), "{later:?}");
    let row = thread(w, thread_id);
    assert_eq!((row.state, row.turn.as_ref()), (ThreadState::Parked, None));
    assert!(entry(w, &runs(thread_id)).is_none());
}

/// Stopped, a project holds what waits in its queue; archived from there,
/// that hold is no more, and the ask it withdraws has the queue weighed
/// again at once. The hidden check-in that waited is let go of, never run,
/// and what it was told goes with it.
#[test]
fn archiving_a_stopped_project_never_runs_its_waiting_check_in() {
    let mut w = World::new();
    let (launch, check_in, writer, open) = checked_in_with_an_open_ask(&mut w);
    // It waits for a turn, is parked by the stop, and is asked for again
    // while the project is stopped: held in the queue.
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    assert!(matches!(w.hub(wants(&check_in)).unwrap().output, Output::Queued { .. }));
    w.ok(w.member(), stop(&launch));
    assert_eq!(thread(&w, &check_in).state, ThreadState::Parked);
    w.ok(w.member(), Command::WorkspaceResumeHub(NoArgs {}));
    assert!(matches!(w.hub(wants(&check_in)).unwrap().output, Output::Queued { .. }));
    let held = entry(&w, &runs(&check_in)).expect("it waits");
    assert_eq!(held.held, Some(QueueHold::Project { project: launch.clone(), state: ProjectState::Stopped }));
    // A thread anyone may read keeps the message it never took.
    w.ok(w.member(), say(&writer, "Mention the new covers"));

    let applied = w.ok(w.member(), archive(&launch));
    assert_eq!(ask(&w, &open).state, AskState::Withdrawn, "the premise: an ask was withdrawn, so the queue was weighed");
    let cancelled = events_of(&applied.events, EventKind::QueueCancelled);
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert_eq!((cancelled[0].row.id.as_str(), &cancelled[0].detail["why"]), (runs(&check_in).key().as_str(), &serde_json::json!("its project was archived")));
    assert!(thread(&w, &check_in).queued.is_empty(), "nothing told to a check-in lingers");
    runs_no_more(&mut w, &applied, &check_in);
    assert_eq!(thread(&w, &writer).queued.len(), 1, "a message to a shown thread stays to be read");
}

/// Archived with no stop before it: a check-in waiting for room is let go
/// of the same, and room made later lets nothing of it in.
#[test]
fn archiving_a_project_lets_go_of_a_check_in_waiting_for_room() {
    let mut w = World::new();
    w.place("The office machine", 1);
    let other = w.project("Autumn launch");
    let elsewhere = w.thread(Some(&other), "Hold the room");
    let (launch, check_in, _, _) = checked_in_with_an_open_ask(&mut w);
    assert_eq!(w.hub(wants(&elsewhere)).unwrap().output, Output::Started);
    assert!(matches!(w.hub(wants(&check_in)).unwrap().output, Output::Queued { .. }), "the premise: no room for it");
    let applied = w.ok(w.member(), archive(&launch));
    assert_eq!(events_of(&applied.events, EventKind::QueueCancelled).len(), 1);
    assert_eq!(events_of(&applied.events, EventKind::ThreadParked).len(), 1);
    let ended = w.hub(Command::HubTurnEnded(OnThread { thread: elsewhere })).unwrap();
    assert!(events_of(&ended.events, EventKind::TurnStarted).is_empty(), "room lets nothing of an archived project in: {:?}", ended.events);
    assert!(thread(&w, &check_in).queued.is_empty());
    runs_no_more(&mut w, &applied, &check_in);
}

/// A wait for a resource ends with the project, a thread's or a job's: it
/// is never granted, now or when the resource is given back, and nothing of
/// the project takes one again.
#[test]
fn archiving_a_project_ends_its_waits_for_a_resource() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let other = w.project("Autumn launch");
    let printer = w.resource("The printer", 1);
    let holder = w.thread(Some(&other), "Print the posters");
    let waiter = w.thread(Some(&launch), "Print the flyers");
    let next = w.thread(Some(&other), "Print the cards");
    let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
    let take_for = |by: &Runner| Command::ResourceTake(ResourceTake { resource: printer.clone(), by: Some(by.clone()), lease: None, amount: None });
    let (theirs, later): (JobId, JobId) = (made(&w.ok(w.member(), job(&waiter))), made(&w.ok(w.member(), job(&waiter))));
    let (theirs, later) = (Runner::Job { job: theirs }, Runner::Job { job: later });
    assert_eq!(w.ok(World::agent(&holder), take()).output, Output::Started);
    assert!(matches!(w.ok(World::agent(&waiter), take()).output, Output::Queued { .. }));
    assert!(matches!(w.ok(w.member(), take_for(&theirs)).output, Output::Queued { .. }));
    w.ok(w.member(), say(&waiter, "Two hundred, please"));
    let hive = w.hive(&launch);
    raised(&w.ok(World::agent(&hive), Command::AskRaise(approval("Publish the notes"))));

    let applied = w.ok(w.member(), archive(&launch));
    let mut cancelled: Vec<String> = events_of(&applied.events, EventKind::QueueCancelled).iter().map(|e| e.row.id.clone()).collect();
    cancelled.sort();
    let mut waited = [runs(&waiter).key(), theirs.key()];
    waited.sort();
    assert_eq!(cancelled, waited, "the thread's and the job's, once each");
    assert!(events_of(&applied.events, EventKind::QueueCancelled).iter().all(|e| e.detail["why"] == "its project was archived"));
    assert!(events_of(&applied.events, EventKind::TurnStarted).is_empty(), "its wait over wants no turn for what it was sent");
    assert!(entry(&w, &runs(&waiter)).is_none() && entry(&w, &theirs).is_none());
    for refused in [w.refused(World::agent(&waiter), take()), w.refused(w.member(), take_for(&later))] {
        assert!(refused.to_string().contains("its project is archived"), "{refused}");
    }

    assert!(matches!(w.ok(World::agent(&next), take()).output, Output::Queued { .. }));
    w.ok(World::agent(&holder), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
    let holds: Vec<Runner> = w.store.find::<Resource>(printer.as_str()).unwrap().unwrap().holders.into_iter().map(|h| h.by).collect();
    assert_eq!(holds, [runs(&next)], "the next that may have it has it");
}

/// What a thread of an archived project holds is given back as it goes: it
/// takes no turn to do so itself, and without a lease nothing else would.
/// Another project's thread waiting for it has it in the same change, and
/// one of the archived project's own, waiting first, never does.
#[test]
fn archiving_a_project_gives_back_the_resources_its_threads_hold() {
    let mut w = World::new();
    let (launch, other) = (w.project("Spring launch"), w.project("Autumn launch"));
    let printer = w.resource("The printer", 1);
    let holder = w.thread(Some(&launch), "Print the posters");
    let own = w.thread(Some(&launch), "Print the flyers");
    let next = w.thread(Some(&other), "Print the cards");
    let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
    assert_eq!(w.ok(World::agent(&holder), take()).output, Output::Started);
    for waiter in [&own, &next] {
        assert!(matches!(w.ok(World::agent(waiter), take()).output, Output::Queued { .. }));
    }
    let applied = w.ok(w.member(), archive(&launch));
    let back = events_of(&applied.events, EventKind::ResourceGivenBack);
    assert_eq!(back.len(), 1);
    assert_eq!((&back[0].detail["by"], &back[0].detail["why"]), (&serde_json::json!(runs(&holder)), &serde_json::json!("its project was archived")));
    let holds: Vec<Runner> = w.store.find::<Resource>(printer.as_str()).unwrap().unwrap().holders.into_iter().map(|h| h.by).collect();
    assert_eq!(holds, [runs(&next)], "the live project's has it now");
    assert!(entry(&w, &runs(&next)).is_none());
}

/// A thread moved to a live project while it waited keeps its wait as the
/// project it left is archived, and has the resource once it is given back:
/// a discussion, and one of a role of the workspace's.
#[test]
fn a_thread_moved_out_of_a_project_keeps_its_wait_as_that_project_is_archived() {
    for discussion in [true, false] {
        let mut w = World::new();
        let (launch, other) = (w.project("Spring launch"), w.project("Autumn launch"));
        let printer = w.resource("The printer", 1);
        let holder = w.thread(None, "Print the posters");
        let waiter = if discussion {
            w.discussion(&launch, "Print the cards")
        } else {
            let printers = w.role("printer", |_| {});
            w.thread_in(&launch, &printers, "Print the cards")
        };
        let take = || Command::ResourceTake(ResourceTake { resource: printer.clone(), by: None, lease: None, amount: None });
        assert_eq!(w.ok(World::agent(&holder), take()).output, Output::Started);
        assert!(matches!(w.ok(World::agent(&waiter), take()).output, Output::Queued { .. }));
        w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: waiter.clone(), project: Some(other.clone()) }));

        let applied = w.ok(w.member(), archive(&launch));
        assert!(events_of(&applied.events, EventKind::QueueCancelled).is_empty(), "discussion: {discussion}");
        w.tick();
        assert!(entry(&w, &runs(&waiter)).is_some(), "it waits on, its project live (discussion: {discussion})");
        w.ok(World::agent(&holder), Command::ResourceGiveBack(ResourceGiveBack { resource: printer.clone(), by: None }));
        let holds: Vec<Runner> = w.store.find::<Resource>(printer.as_str()).unwrap().unwrap().holders.into_iter().map(|h| h.by).collect();
        assert_eq!(holds, [runs(&waiter)], "discussion: {discussion}");
        assert!(entry(&w, &runs(&waiter)).is_none());
    }
}

/// A claim left in an archived project lapses as any does, and opens no
/// check-in there to say so: it has no Hive to place the item.
#[test]
fn a_lease_lapsing_in_an_archived_project_opens_no_check_in() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let outcome = w.outcome(&launch, "The press kit");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Print the kit"));
    let worker = w.thread(Some(&launch), "Print the kit");
    w.claim(&worker, &item, HOUR).unwrap();
    w.ok(w.member(), archive(&launch));
    w.pass(2 * HOUR);
    let events = w.tick();
    assert_eq!(events_of(&events, EventKind::ItemLeaseLapsed).len(), 1, "the premise: it lapsed");
    assert!(events_of(&events, EventKind::ThreadCreated).is_empty() && events_of(&events, EventKind::HiveTold).is_empty(), "{events:?}");
}

/// What would have a thread of an archived project run is refused to whoever
/// asks, never taken and left with no answer.
#[test]
fn nothing_is_sent_or_asked_into_an_archived_project() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.thread(Some(&launch), "Write the notes");
    let outside = w.thread(None, "Errands");
    // A helper moved into the project from under a parent elsewhere.
    let (lead, scout) = (w.role("lead", |_| {}), w.role("scout", |_| {}));
    let other = w.project("Autumn launch");
    let parent = w.thread_in(&other, &lead, "Hand it over");
    let helper = |id: Option<ThreadId>| {
        Command::HubHelperWanted(HelperWanted {
            id,
            parent: parent.clone(),
            title: "The audit".into(),
            role: Some(scout.clone()),
            role_name: None,
            harness: None,
            model: None,
            item: None,
            no_queue: false,
            wait_mode: None,
            caller_in_vm: None,
            caller_node: None,
        })
    };
    w.hub(wants(&parent)).unwrap();
    let audit: ThreadId = made(&w.hub(helper(None)).unwrap());
    w.hub(Command::HubTurnEnded(OnThread { thread: audit.clone() })).unwrap();
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: audit.clone(), project: Some(launch.clone()) }));
    w.ok(w.member(), archive(&launch));
    let helped = [thread(&w, &parent), thread(&w, &audit)];
    let refused = w.hub(helper(Some(audit.clone()))).unwrap_err();
    assert!(refused.to_string().contains("its project is archived"), "asked again of its helper: {refused}");
    assert_eq!([thread(&w, &parent), thread(&w, &audit)], helped);

    let before = thread(&w, &writer);
    let edit = Command::ThreadEdit(ThreadEdit { thread: writer.clone(), message: 1, text: "Go on, then".into(), version: None });
    let wake = |due_at: Option<Millis>, event: Option<String>| Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: writer.clone() }, due_at, event });
    let question = Command::ThreadAskPeer(ThreadAskPeer { thread: writer.clone(), text: "Is it out?".into(), blocking: false, wait: None });
    let begun = Command::HubTurnBegun(TurnBegun { thread: writer.clone(), person_waiting: false, node: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false });
    for (by, command) in [(w.member(), say(&writer, "Go on")), (World::agent(&outside), say(&writer, "Go on")), (World::agent(&outside), question), (Actor::Hub, wants(&writer)), (Actor::Hub, begun), (w.member(), edit), (w.member(), job(&writer)), (w.member(), wake(Some(w.now + DAY), None)), (w.member(), wake(None, Some("kit.ready".into())))] {
        let refused = w.refused(by, command);
        assert!(matches!(refused, Rejected::Conflict { .. }) && refused.to_string().contains("its project is archived"), "{refused}");
        assert_eq!(thread(&w, &writer), before);
    }
    assert!(w.store.all::<Job>().unwrap().is_empty());
    assert!(w.store.all::<Wake>().unwrap().iter().all(|k| k.state != WakeState::Pending), "no wake waits for it");
}

/// A thread elsewhere that asked one of the project's is given its question
/// back, as when the project is stopped; one that waits on a thread of it
/// is told it is gone, and waits no more.
#[test]
fn those_who_wait_on_an_archived_project_elsewhere_are_let_go() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let writer = w.thread(Some(&launch), "Write the notes");
    let outside = w.thread(None, "Errands");
    w.hub(wants(&outside)).unwrap();
    let asked = w.ok(World::agent(&outside), Command::ThreadAskPeer(ThreadAskPeer { thread: writer.clone(), text: "Is it out?".into(), blocking: false, wait: None }));
    let Output::PeerAsked { question } = asked.output else { panic!("{:?}", asked.output) };
    let applied = w.ok(w.member(), archive(&launch));
    let back = events_of(&applied.events, EventKind::ThreadPeerUnanswered);
    assert_eq!(back.len(), 1);
    assert_eq!((back[0].row.id.as_str(), &back[0].detail["question"]), (outside.as_str(), &serde_json::json!(question)));
    let row = thread(&w, &writer);
    assert!(row.peer_questions.is_empty() && row.queued.is_empty(), "{row:?}");
}

/// A helper moved to another project, its parent's archived since: its turn
/// ends as any does, never refused for a parent that takes no turn. And a
/// parent whose helper's project is archived waits on it no more.
#[test]
fn an_archived_project_never_strands_a_parent_or_a_helper_elsewhere() {
    let helper_wanted = |parent: &ThreadId, role: &RoleId| {
        Command::HubHelperWanted(HelperWanted {
            id: None,
            parent: parent.clone(),
            title: "The audit".into(),
            role: Some(role.clone()),
            role_name: None,
            harness: None,
            model: None,
            item: None,
            no_queue: false,
            wait_mode: None,
            caller_in_vm: None,
            caller_node: None,
        })
    };
    let ended = |id: &ThreadId| Command::HubTurnEnded(OnThread { thread: id.clone() });
    // One scout at a time, handed work by a parent whose turn just ended.
    let handing_over = |w: &mut World, project: &ProjectId| -> (ThreadId, RoleId, ThreadId) {
        let lead = w.role("lead", |_| {});
        let scouts = w.role("scout", |role| role.at_once = Some(1));
        let parent = w.thread_in(project, &lead, "Write the notes");
        w.hub(wants(&parent)).unwrap();
        w.hub(ended(&parent)).unwrap();
        let helper = made(&w.hub(helper_wanted(&parent, &scouts)).unwrap());
        (parent, scouts, helper)
    };
    let moved = |id: &ThreadId, to: &ProjectId| Command::ThreadMove(ThreadMove { thread: id.clone(), project: Some(to.clone()) });

    // The parent's project archived, its helper still at work elsewhere.
    let mut w = World::new();
    let (launch, other) = (w.project("Spring launch"), w.project("Autumn launch"));
    let (parent, _, helper) = handing_over(&mut w, &launch);
    assert_eq!(thread(&w, &helper).state, ThreadState::Running, "the premise: it is at work");
    w.ok(w.member(), moved(&helper, &other));
    w.ok(w.member(), archive(&launch));
    let done = w.hub(ended(&helper)).expect("its turn ends");
    assert_ne!(thread(&w, &helper).state, ThreadState::Running);
    assert!(events_of(&done.events, EventKind::TurnStarted).is_empty());
    let parent = thread(&w, &parent);
    assert!(parent.queued.is_empty() && parent.waits_on_helpers.is_empty(), "{parent:?}");

    // The helper's project archived while the helper waits for room.
    let mut w = World::new();
    let (launch, other) = (w.project("Spring launch"), w.project("Autumn launch"));
    let (parent, scouts, _) = handing_over(&mut w, &other);
    let waiting = w.hub(helper_wanted(&parent, &scouts)).unwrap().output;
    let Output::Queued { who: Runner::Thread { thread: helper }, .. } = waiting else { panic!("the premise: no room for a second scout: {waiting:?}") };
    w.ok(w.member(), moved(&helper, &launch));
    assert!(thread(&w, &parent).waits_on_helpers.contains(&helper), "the premise: it is waited on across the move");
    let applied = w.ok(w.member(), archive(&launch));
    assert_eq!(events_of(&applied.events, EventKind::QueueCancelled).len(), 1);
    assert_eq!(thread(&w, &helper).state, ThreadState::Parked);
    let parent = thread(&w, &parent);
    assert!(!parent.waits_on_helpers.contains(&helper), "it waits on nothing that will never end");
    assert!(parent.queued.iter().any(|m| m.text.contains(helper.as_str()) && m.text.contains("no longer waited on")), "and is told so: {:?}", parent.queued);
}
