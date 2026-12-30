//! A reading routine and the walls of sealed compartments, after it is
//! made (`#12146` P2-2).
//!
//! A routine's `reads.connection` was weighed against its scope's walls
//! only when it was made or changed. Now:
//!
//! - **Narrowing is refused, naming it.** A reach set on a connection (or
//!   on a line or thread its reach follows), a compartment sealed or
//!   unsealed, or a project moved between compartments, that would leave a
//!   routine newly reading through a connection kept for sealed work its
//!   own work is not covered by, is refused as a conflict naming the
//!   routine alone, as one that leaves out what waits on a resource is.
//!   A thread never moves a project itself, even on the member's turn: it
//!   is asked of him, and his refused yes names the routine to him alone.
//!   Nor does the owner's assistant thread answer it for him: a wall's
//!   change (a project's move, a compartment's seal) is the member's own to
//!   answer, by `ask.answer` and `ask.answer_many` alike. A reach set it may
//!   answer, told of no sealed row in its way.
//! - **A run never starts across a wall, nor is it turned on.**
//!   `run_started` (the hub's reader runs and `routine.run_now` alike) and
//!   turning a routine on or into test refuse it, in words naming no row,
//!   whoever made it; a thread turning one on is told no sealed row.
//! - **Open-side routines are kept.** A workspace routine over a line or a
//!   thread of open work (the owner's assistant's), and a sealed project's
//!   routine over a connection for everywhere, which carries nothing
//!   sealed in, are narrowed, run and turned on as before.
//!
//! `itm_01M9SZMSY0HW86NYQABNXV5K1Q`.
//!
//! Run with `cargo test -p pill-record --test sealed_routines sealed_routine_reads_reach::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn compartment_of(w: &mut World, name: &str, sealed: bool) -> CompartmentId {
    made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed })))
}

fn move_to(w: &mut World, project: &ProjectId, compartment: Option<&CompartmentId>) -> Result<Applied, Rejected> {
    w.send(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: compartment.cloned() }))
}

fn nowhere() -> Reach {
    Reach { projects: ProjectReach::None, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

fn everywhere() -> Reach {
    Reach { projects: ProjectReach::All, ..nowhere() }
}

fn only(project: &ProjectId) -> Reach {
    Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..nowhere() }
}

fn compartment(vault: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![vault.clone()] }, ..nowhere() }
}

fn by_line(line: &str) -> Reach {
    Reach { lines: vec![line.into()], ..nowhere() }
}

fn by_thread(thread: &ThreadId) -> Reach {
    Reach { threads: ThreadReach::Only { threads: vec![thread.clone()] }, ..nowhere() }
}

fn set_reach(w: &mut World, connection: &ConnectionId, reach: Reach) -> Result<Applied, Rejected> {
    w.send(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: connection.clone() }, reach: Some(reach), force: true }))
}

/// A reader connection that reads `inbox`, for `reach` (`None`: the
/// member's default), checked `ok` by the hub so a run may start.
fn connection(w: &mut World, reach: Option<Reach>, name: &str) -> ConnectionId {
    let id: ConnectionId = made(&w.ok(
        w.member(),
        Command::ConnectionMake(ConnectionMake {
            id: None,
            name: name.into(),
            reader: "blob:reader-1".into(),
            reader_text: None,
            runs_on: RunsOn::Kind { kind: "any".into() },
            declares: Declares { reads: vec![Readable { what: "inbox".into(), options: Vec::new() }], ..Declares::default() },
            credential: None,
            kind: None,
            backend: ConnectionBackend::Reader,
            summary: None,
            use_when: None,
            reach,
        }),
    ));
    w.hub(Command::HubConnectionChecked(ConnectionChecked { connection: id.clone(), version: 1, state: ConnectionState::Ok, reason: None })).unwrap();
    id
}

/// A routine the member makes in `scope`, filing what it reads through
/// `reader`, by hand. Made by the member, the scope's walls are not
/// weighed when it is made.
fn reading(w: &mut World, scope: Value, name: &str, reader: &ConnectionId) -> RoutineId {
    made(&w.ok(
        w.member(),
        command(
            "routine.create",
            json!({ "scope": scope, "name": name, "reads": { "connection": reader, "what": "inbox" }, "when": { "kind": "manual" }, "does": { "kind": "file" } }),
        ),
    ))
}

fn project_scope(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

fn workspace() -> Value {
    json!({ "kind": "workspace" })
}

fn start(w: &mut World, routine: &RoutineId) -> Result<Applied, Rejected> {
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None }))
}

fn runs_of(w: &World, routine: &RoutineId) -> usize {
    w.store.all::<Run>().unwrap().iter().filter(|run| &run.routine == routine).count()
}

/// A conflict whose words name the routine, and none of the routines
/// (`others`) it leaves where they were.
fn names_routine(what: &str, got: Result<Applied, Rejected>, routine: &RoutineId, others: &[&RoutineId], failures: &mut Vec<String>) {
    match got {
        Err(Rejected::Conflict { reason }) if reason.contains(routine.as_str()) => {
            for other in others.iter().filter(|other| **other != routine) {
                if reason.contains(other.as_str()) {
                    failures.push(format!("{what}: names {other}, which it does not leave across a wall: {reason}"));
                }
            }
        }
        Err(other) => failures.push(format!("{what}: refused, but not as a conflict naming {routine}: {other} ({other:?})")),
        Ok(applied) => failures.push(format!("{what}: went through: {:?}", applied.output)),
    }
}

fn went_through(what: &str, got: Result<Applied, Rejected>, failures: &mut Vec<String>) {
    if let Err(e) = got {
        failures.push(format!("{what}: refused: {e} ({e:?})"));
    }
}

fn assert_none(failures: Vec<String>) {
    assert!(failures.is_empty(), "{} failure(s):\n  {}", failures.len(), failures.join("\n  "));
}

/// The routine's connection, as the record keeps it.
fn reach_now(w: &World, connection: &ConnectionId) -> Reach {
    w.store.find::<Connection>(connection.as_str()).unwrap().expect("the connection").reach
}

/// `#12146` P2-2: a reach set on a connection that would leave a routine
/// reading it newly across a wall (a workspace routine's connection kept
/// for a sealed compartment or a sealed thread; a sealed project's
/// connection kept for another sealed project) is refused, naming the
/// routine, and the reach is as it was. Narrowing within open work (to an
/// open project, a line, a thread outside projects) and widening a sealed
/// project's connection to everywhere go through.
#[test]
fn a_reach_that_would_leave_a_reading_routine_across_a_wall_is_refused() {
    let mut w = World::new();
    let client_a = w.project("Client A");
    let rival = w.project("Rival");
    let clients = compartment_of(&mut w, "Clients", true);
    let rivals = compartment_of(&mut w, "Rivals", true);
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    move_to(&mut w, &rival, Some(&rivals)).unwrap();
    let launch = w.project("Spring launch");
    let sealed_thread = w.thread(Some(&client_a), "Clause review");
    let home = w.thread(None, "Errands");
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Team chat".into(), kind: "chat".into(), ..ChannelAdd::default() }));

    let shared = connection(&mut w, None, "Shared inbox");
    let sweep = reading(&mut w, workspace(), "Sweep", &shared);
    let vault = connection(&mut w, Some(only(&client_a)), "Vault inbox");
    let vault_sweep = reading(&mut w, project_scope(&client_a), "Vault sweep", &vault);

    let mut failures = Vec::new();
    for (what, reach) in [("to a sealed compartment", compartment(&clients)), ("to a sealed thread", by_thread(&sealed_thread)), ("to a sealed project", only(&client_a))] {
        let was = reach_now(&w, &shared);
        names_routine(&format!("a workspace routine's connection narrowed {what}"), set_reach(&mut w, &shared, reach), &sweep, &[&vault_sweep], &mut failures);
        if reach_now(&w, &shared) != was {
            failures.push(format!("narrowed {what}: the reach changed anyway"));
        }
    }
    for (what, reach) in [
        ("to an open project", only(&launch)),
        ("to an open line", by_line("Team chat")),
        ("to a thread outside projects", by_thread(&home)),
        ("to everywhere again", everywhere()),
    ] {
        went_through(&format!("a workspace routine's connection narrowed {what}"), set_reach(&mut w, &shared, reach), &mut failures);
    }

    went_through("a sealed project's connection widened to everywhere", set_reach(&mut w, &vault, everywhere()), &mut failures);
    names_routine("a sealed project's connection narrowed to another sealed project", set_reach(&mut w, &vault, only(&rival)), &vault_sweep, &[&sweep], &mut failures);
    assert_none(failures);
}

/// `#12146` P2-2: sealing a compartment a workspace routine's connection
/// is kept for, moving an open project a workspace routine's connection is
/// kept for into a sealed compartment, or moving a sealed project out of
/// the compartment its routine's connection is kept for, is refused,
/// naming the routine; the compartment and the project stay as they were.
/// Moving a project whose routine reads its own project's connection is
/// not.
#[test]
fn a_seal_or_a_move_that_would_leave_a_reading_routine_across_a_wall_is_refused() {
    let mut w = World::new();
    let clients = compartment_of(&mut w, "Clients", true);
    let client_a = w.project("Client A");
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    let studio = compartment_of(&mut w, "Studio", false);
    let studio_work = w.project("Studio work");
    move_to(&mut w, &studio_work, Some(&studio)).unwrap();
    let launch = w.project("Spring launch");
    let print = w.project("Print run");

    let studio_inbox = connection(&mut w, Some(compartment(&studio)), "Studio inbox");
    let studio_sweep = reading(&mut w, workspace(), "Studio sweep", &studio_inbox);
    let launch_inbox = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let launch_sweep = reading(&mut w, workspace(), "Launch sweep", &launch_inbox);
    let clients_inbox = connection(&mut w, Some(compartment(&clients)), "Clients inbox");
    let client_sweep = reading(&mut w, project_scope(&client_a), "Client sweep", &clients_inbox);
    let print_inbox = connection(&mut w, Some(only(&print)), "Print inbox");
    let print_sweep = reading(&mut w, project_scope(&print), "Print sweep", &print_inbox);
    let all = [&studio_sweep, &launch_sweep, &client_sweep, &print_sweep];

    let mut failures = Vec::new();
    let seal = w.send(w.member(), Command::CompartmentUpdate(CompartmentUpdate { compartment: studio.clone(), name: None, sealed: Some(true) }));
    names_routine("sealing the compartment a workspace routine's connection is kept for", seal, &studio_sweep, &all, &mut failures);
    if w.store.find::<Compartment>(studio.as_str()).unwrap().expect("Studio").sealed {
        failures.push("Studio was sealed anyway".into());
    }

    names_routine("moving an open project a workspace routine reads into a sealed compartment", move_to(&mut w, &launch, Some(&clients)), &launch_sweep, &all, &mut failures);
    names_routine("moving a sealed project out of its routine connection's compartment", move_to(&mut w, &client_a, None), &client_sweep, &all, &mut failures);
    for (project, want) in [(&launch, None), (&client_a, Some(&clients))] {
        if w.store.find::<Project>(project.as_str()).unwrap().expect("the project").compartment.as_ref() != want {
            failures.push(format!("{project} moved anyway"));
        }
    }

    went_through("moving a project whose routine reads its own project's connection", move_to(&mut w, &print, Some(&clients)), &mut failures);
    assert_none(failures);
}

/// `#12146` P2-2: a routine already reading across a wall (the member's
/// own, made over a connection kept for a sealed compartment, which is not
/// weighed when he makes it) never starts a run, by the hub or asked for,
/// and is never turned on or into test: refused as a conflict in words
/// naming no row. Open-side routines still run: a workspace routine over
/// an open line or a thread outside projects, and a sealed project's
/// routine over a connection for everywhere.
#[test]
fn a_routine_reading_across_a_wall_never_runs_nor_is_turned_on() {
    let mut w = World::new();
    let clients = compartment_of(&mut w, "Clients", true);
    let client_a = w.project("Client A");
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    let home = w.thread(None, "Errands");
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Team chat".into(), kind: "chat".into(), ..ChannelAdd::default() }));

    let clients_inbox = connection(&mut w, Some(compartment(&clients)), "Clients inbox");
    let across = reading(&mut w, workspace(), "Morning filing", &clients_inbox);

    let secrets = ["Clients", "Client A", "Clients inbox", clients.as_str(), clients_inbox.as_str(), client_a.as_str()];
    let mut failures = Vec::new();
    let across_wall = |what: &str, got: Result<Applied, Rejected>, failures: &mut Vec<String>| match got {
        Err(Rejected::Conflict { reason }) => {
            if !reason.contains("kept for sealed work") {
                failures.push(format!("{what}: refused for another reason: {reason}"));
            }
            for secret in secrets {
                if reason.contains(secret) {
                    failures.push(format!("{what}: says `{secret}` back: {reason}"));
                }
            }
        }
        Err(other) => failures.push(format!("{what}: refused, but not as a conflict: {other} ({other:?})")),
        Ok(applied) => failures.push(format!("{what}: went through: {:?}", applied.output)),
    };
    across_wall("its run", start(&mut w, &across), &mut failures);
    if runs_of(&w, &across) != 0 {
        failures.push("a run was started".into());
    }
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: across.clone() }));
    across_wall("turning it on", w.send(w.member(), Command::RoutineTurnOn(OnRoutine { routine: across.clone() })), &mut failures);
    across_wall("turning it into test", w.send(w.member(), Command::RoutineTest(OnRoutine { routine: across.clone() })), &mut failures);
    across_wall("its run asked for, off", start(&mut w, &across), &mut failures);
    let state = w.store.find::<Routine>(across.as_str()).unwrap().expect("the routine").state;
    if state != RoutineState::Off {
        failures.push(format!("it is {state:?}, not off"));
    }

    // Open-side routines run, and are turned off and on again.
    let line_inbox = connection(&mut w, Some(by_line("Team chat")), "Chat inbox");
    let home_inbox = connection(&mut w, Some(by_thread(&home)), "Errands inbox");
    let shared = connection(&mut w, Some(everywhere()), "Shared inbox");
    for (what, routine) in [
        ("a workspace routine over an open line", reading(&mut w, workspace(), "Chat filing", &line_inbox)),
        ("a workspace routine over a thread outside projects", reading(&mut w, workspace(), "Errands filing", &home_inbox)),
        ("a sealed project's routine over a connection for everywhere", reading(&mut w, project_scope(&client_a), "Vault filing", &shared)),
    ] {
        went_through(&format!("{what}: its run"), start(&mut w, &routine), &mut failures);
        if runs_of(&w, &routine) != 1 {
            failures.push(format!("{what}: no run was started"));
        }
        went_through(&format!("{what}: turned off"), w.send(w.member(), Command::RoutineTurnOff(OnRoutine { routine: routine.clone() })), &mut failures);
        went_through(&format!("{what}: turned on"), w.send(w.member(), Command::RoutineTurnOn(OnRoutine { routine: routine.clone() })), &mut failures);
    }
    assert_none(failures);
}

/// `#12146` P2-2 (Review 1, Minor 7): a reach set on a line a workspace
/// routine's connection follows (its reach names the line, whose channel
/// it reads through) that keeps the line for a sealed compartment is
/// refused, naming that routine alone, and the line's reach is as it was.
/// Narrowing the line to open work goes through.
#[test]
fn a_lines_reach_that_would_leave_a_reading_routine_across_a_wall_is_refused() {
    let mut w = World::new();
    let clients = compartment_of(&mut w, "Clients", true);
    let client_a = w.project("Client A");
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    let launch = w.project("Spring launch");
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Team chat".into(), kind: "chat".into(), ..ChannelAdd::default() }));

    let chat_inbox = connection(&mut w, Some(by_line("Team chat")), "Chat inbox");
    let chat_filing = reading(&mut w, workspace(), "Chat filing", &chat_inbox);
    let launch_inbox = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let launch_sweep = reading(&mut w, workspace(), "Launch sweep", &launch_inbox);

    let line = |w: &mut World, reach: Reach| w.send(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Channel { channel: "Team chat".into() }, reach: Some(reach), force: true }));
    let line_reach = |w: &World| w.store.find::<Channel>("Team chat").unwrap().expect("the line").reach;
    let mut failures = Vec::new();
    let was = line_reach(&w);
    names_routine("the line a workspace routine's connection follows kept for a sealed compartment", line(&mut w, compartment(&clients)), &chat_filing, &[&launch_sweep], &mut failures);
    if line_reach(&w) != was {
        failures.push("the line's reach changed anyway".into());
    }
    went_through("the line kept for an open project", line(&mut w, only(&launch)), &mut failures);
    assert_none(failures);
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread")
}

/// A thread on a turn that took the member's own message: what it sends
/// that he may do himself is applied as him, unless always asked.
fn on_his_turn(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Keep going".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let wanted = Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false });
    assert_eq!(w.hub(wanted).unwrap().output, Output::Started, "{thread} starts at once");
    let row = thread_row(w, thread);
    assert!(matches!((&row.state, &row.turn_by), (ThreadState::Running, Some(Actor::Member { .. }))), "{row:?}");
}

/// Whatever of `words` says a secret back.
fn says(what: &str, words: &str, secrets: &[&str], failures: &mut Vec<String>) {
    for secret in secrets {
        if words.contains(secret) {
            failures.push(format!("{what}: says `{secret}` back:\n{words}"));
        }
    }
}

/// `#12146` P2-2 (Review 1, P1-1): an open project's thread, on the
/// member's own turn, moving its project into a sealed compartment that
/// would leave a sealed project's routine reading across a wall is asked
/// of the member (`project.set_compartment` is of the hard floor), never
/// applied inline as him: nothing it is told (the command's answer, the
/// ask, its queue) names the sealed routine or its id. On his yes the
/// move is refused to him alone, naming the routine; the project stays
/// where it was, and the thread's ask and queue still say nothing of it.
#[test]
fn an_open_threads_move_of_its_project_is_asked_and_never_names_a_sealed_routine() {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let vault_work = w.project("Vault work");
    let vaults = compartment_of(&mut w, "Vaults", true);
    let rivals = compartment_of(&mut w, "Rivals", true);
    move_to(&mut w, &vault_work, Some(&vaults)).unwrap();
    let launch_inbox = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let vault_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep", &launch_inbox);
    let planner = w.thread(Some(&launch), "Launch plan");
    on_his_turn(&mut w, &planner);

    let secrets = ["Vault sweep", vault_sweep.as_str(), "Vault work", vault_work.as_str(), "Vaults", vaults.as_str()];
    let mut failures = Vec::new();
    let moved = Command::ProjectSetCompartment(ProjectSetCompartment { project: launch.clone(), compartment: Some(rivals.clone()) });
    let got = w.send(World::agent(&planner), moved);
    says("the thread's move, answered", &format!("{got:?}"), &secrets, &mut failures);
    let asked = match &got {
        Ok(Applied { output: Output::Raised { ask }, .. }) => ask.id.clone(),
        other => panic!("the move is asked of the member, never applied or refused inline: {other:?}"),
    };
    let in_rivals = |w: &World| w.store.find::<Project>(launch.as_str()).unwrap().expect("Spring launch").compartment == Some(rivals.clone());
    if in_rivals(&w) {
        failures.push("Spring launch moved before the member's yes".into());
    }
    let seen_by_thread = |w: &World| format!("{}\n{}", serde_json::to_string(&w.ask(&asked)).unwrap(), serde_json::to_string(&thread_row(w, &planner)).unwrap());
    says("the ask and the thread, once asked", &seen_by_thread(&w), &secrets, &mut failures);

    // His yes: refused to him, naming the routine; nothing written back.
    let part = w.ask(&asked).parts[0].id.clone();
    let yes = Command::AskAnswer(AskAnswer { ask: asked.clone(), part, value: AnswerValue::Yes, through: "the app".into(), note: String::new(), note_files: Vec::new(), note_refs: Vec::new(), note_stored: Vec::new(), expect_rev: None, kept_files: Vec::new(), retention_sources: Vec::new() });
    match w.send(w.member(), yes) {
        Err(Rejected::Conflict { reason }) if reason.contains(vault_sweep.as_str()) => {}
        Err(other) => failures.push(format!("the yes: refused, but not as a conflict naming the routine to the member: {other} ({other:?})")),
        Ok(applied) => failures.push(format!("the yes: went through: {:?}", applied.output)),
    }
    if in_rivals(&w) {
        failures.push("Spring launch moved on the yes".into());
    }
    says("the ask and the thread, after the yes", &seen_by_thread(&w), &secrets, &mut failures);
    assert_none(failures);
}

/// `#12146` P2-2 (Review 1, Minor 7): a Home thread, on the member's own
/// turn, turning on a workspace routine that reads across a wall is never
/// told a sealed row: whatever it is answered, and its queue, name neither
/// the connection, the compartment nor the project; the routine stays off.
#[test]
fn a_home_threads_turn_on_of_a_routine_across_a_wall_names_no_sealed_row() {
    let mut w = World::new();
    let clients = compartment_of(&mut w, "Clients", true);
    let client_a = w.project("Client A");
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    let clients_inbox = connection(&mut w, Some(compartment(&clients)), "Clients inbox");
    let across = reading(&mut w, workspace(), "Morning filing", &clients_inbox);
    w.ok(w.member(), Command::RoutineTurnOff(OnRoutine { routine: across.clone() }));
    let home = w.thread(None, "Errands");
    on_his_turn(&mut w, &home);

    let secrets = ["Clients", "Client A", "Clients inbox", clients.as_str(), clients_inbox.as_str(), client_a.as_str()];
    let mut failures = Vec::new();
    let got = w.send(World::agent(&home), Command::RoutineTurnOn(OnRoutine { routine: across.clone() }));
    says("turning it on, answered", &format!("{got:?}"), &secrets, &mut failures);
    says("the thread", &serde_json::to_string(&thread_row(&w, &home)).unwrap(), &secrets, &mut failures);
    if let Ok(Applied { output: Output::Raised { ask }, .. }) = &got {
        says("the ask", &serde_json::to_string(&w.ask(&ask.id)).unwrap(), &secrets, &mut failures);
    }
    let state = w.store.find::<Routine>(across.as_str()).unwrap().expect("the routine").state;
    if state != RoutineState::Off {
        failures.push(format!("it is {state:?}, not off"));
    }
    assert_none(failures);
}

/// `#12146` P2-2: a sealed project's thread, on the member's own turn,
/// keeping a connection two sealed projects share for its own alone, which
/// would leave the other's routine reading across a wall, is asked of the
/// member: his word applies nothing outside its own project from sealed
/// work (`setting::direct_applies`). Nothing it is told (the command's
/// answer, the ask, its queue) names the routine, its project or its
/// compartment. On his yes the narrowing is refused to him alone, naming
/// the routine, as it is when he sends it himself; the reach is as it was.
/// A connection for everywhere, which reaches no sealed project, reads to
/// the thread as one not there, whatever reads through it. What a thread is
/// told where the refusal answers it is `reach.rs`'s own test.
#[test]
fn a_sealed_threads_narrowing_never_names_another_sealed_projects_routine() {
    let mut w = World::new();
    let client_a = w.project("Client A");
    let vault_work = w.project("Vault work");
    let clients = compartment_of(&mut w, "Clients", true);
    let vaults = compartment_of(&mut w, "Vaults", true);
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    move_to(&mut w, &vault_work, Some(&vaults)).unwrap();
    let both = Reach { projects: ProjectReach::Only { projects: vec![client_a.clone(), vault_work.clone()] }, ..nowhere() };
    let shared = connection(&mut w, Some(both), "Shared inbox");
    let vault_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep", &shared);
    let open = connection(&mut w, Some(everywhere()), "Open inbox");
    reading(&mut w, project_scope(&vault_work), "Vault sweep of the open inbox", &open);
    let clause = w.thread(Some(&client_a), "Clause review");
    // Somewhere a sealed project's thread may run.
    let desk = w.place("The desk machine", 8);
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Place { place: desk }, reach: Some(only(&client_a)), force: true }));
    on_his_turn(&mut w, &clause);

    let secrets = ["Vault sweep", vault_sweep.as_str(), "Vault work", vault_work.as_str(), "Vaults", vaults.as_str()];
    let mut failures = Vec::new();
    let was = reach_now(&w, &shared);
    let narrow = |connection: &ConnectionId| Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: connection.clone() }, reach: Some(only(&client_a)), force: true });
    match w.send(World::agent(&clause), narrow(&open)) {
        Err(Rejected::NotFound { row }) if row.id == open.as_str() => {}
        other => failures.push(format!("the thread's narrowing of one for everywhere: not refused as one not there: {other:?}")),
    }
    let got = w.send(World::agent(&clause), narrow(&shared));
    says("the thread's narrowing, answered", &format!("{got:?}"), &secrets, &mut failures);
    let asked = match &got {
        Ok(Applied { output: Output::Raised { ask }, .. }) => ask.id.clone(),
        other => panic!("the narrowing is asked of the member, never applied or refused inline: {other:?}"),
    };
    if reach_now(&w, &shared) != was {
        failures.push("the reach changed before the member's yes".into());
    }
    let seen_by_thread = |w: &World| format!("{}\n{}", serde_json::to_string(&w.ask(&asked)).unwrap(), serde_json::to_string(&thread_row(w, &clause)).unwrap());
    says("the ask and the thread, once asked", &seen_by_thread(&w), &secrets, &mut failures);

    members_yes_names(&mut w, &asked, &vault_sweep, &mut failures);
    says("the ask and the thread, after the yes", &seen_by_thread(&w), &secrets, &mut failures);
    names_routine("the member's own narrowing", w.send(w.member(), narrow(&shared)), &vault_sweep, &[], &mut failures);
    if reach_now(&w, &shared) != was {
        failures.push("the reach changed anyway".into());
    }
    assert_none(failures);
}

// ------------- the owner's assistant thread never answers a wall's change

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The member's iMessage line with his assistant on it, and his assistant
/// thread, opened by his first message there.
fn his_assistant(w: &mut World) -> ThreadId {
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: SENDBLUE.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: format!("sha256:{}", SENDBLUE.len()),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{SENDBLUE}"),
        permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
        offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
    }))
    .unwrap();
    w.ok(
        w.member(),
        Command::ChannelAdd(ChannelAdd {
            name: "iMessage".into(),
            plugin: Some(SENDBLUE.into()),
            assistant: true,
            member_address: Some(at("phone", OWNER_PHONE)),
            secrets: vec![
                SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
                SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
            ],
            ..ChannelAdd::default()
        }),
    );
    w.hub(Command::HubChannelReceived(ChannelReceived::text("iMessage", at("phone", OWNER_PHONE), "hi", 1))).unwrap();
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// What `thread` sends, raised as an ask of the member.
fn raised(w: &mut World, thread: &ThreadId, command: Command) -> AskId {
    match w.send(World::agent(thread), command) {
        Ok(Applied { output: Output::Raised { ask }, .. }) => ask.id,
        other => panic!("{thread}'s setting is asked of the member: {other:?}"),
    }
}

/// A yes to an ask's part, by one of the commands that give it.
type Answer = fn(&AskId, &str) -> Command;

fn yes(ask: &AskId, part: &str) -> Command {
    Command::AskAnswer(AskAnswer { ask: ask.clone(), part: part.into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), note_files: Vec::new(), note_refs: Vec::new(), note_stored: Vec::new(), expect_rev: None, kept_files: Vec::new(), retention_sources: Vec::new() })
}

fn yes_many(ask: &AskId, part: &str) -> Command {
    Command::AskAnswerMany(AskAnswerMany {
        answers: vec![OneAnswer { ask: ask.clone(), part: part.into(), value: AnswerValue::Yes, note: String::new(), note_files: Vec::new(), note_refs: Vec::new(), note_stored: Vec::new(), expect_rev: None }],
        through: "the app".into(),
        kept_files: Vec::new(),
        retention_sources: Vec::new(),
    })
}

/// The owner's assistant's yes to `ask`, by `ask.answer` and by
/// `ask.answer_many`: each refused as not its to give, in words naming
/// none of `secrets`, and the ask still waits on the member.
fn assistants_yes_refused(w: &mut World, mine: &ThreadId, ask: &AskId, secrets: &[&str], failures: &mut Vec<String>) {
    let part = w.ask(ask).parts[0].id.clone();
    for (how, answer) in [("ask.answer", yes(ask, &part)), ("ask.answer_many", yes_many(ask, &part))] {
        let got = w.send(World::agent(mine), answer);
        says(&format!("the assistant's yes by {how}, answered"), &format!("{got:?}"), secrets, failures);
        match got {
            Err(Rejected::NotAllowed { reason }) if reason.contains("member's own") => {}
            Err(other) => failures.push(format!("the assistant's yes by {how}: refused, but not as the member's own to answer: {other} ({other:?})")),
            Ok(applied) => failures.push(format!("the assistant's yes by {how}: went through: {:?}", applied.output)),
        }
        let state = w.ask(ask).state;
        if state != AskState::Open {
            failures.push(format!("after the assistant's yes by {how}, the ask is {state:?}, not open"));
        }
    }
}

/// The member's own yes to `ask`: refused to him, naming `routine`.
fn members_yes_names(w: &mut World, ask: &AskId, routine: &RoutineId, failures: &mut Vec<String>) {
    let part = w.ask(ask).parts[0].id.clone();
    match w.send(w.member(), yes(ask, &part)) {
        Err(Rejected::Conflict { reason }) if reason.contains(routine.as_str()) => {}
        Err(other) => failures.push(format!("the member's yes: refused, but not as a conflict naming {routine}: {other} ({other:?})")),
        Ok(applied) => failures.push(format!("the member's yes: went through: {:?}", applied.output)),
    }
}

/// `#12146` P2-2 (Review 2, P1-R2-1): an open thread asking to move its
/// project into a sealed compartment, where a sealed project's routine
/// reads it: the owner's assistant thread's yes, by `ask.answer` or
/// `ask.answer_many`, is refused as the member's own to answer, in words
/// naming neither the sealed routine, its id, its project, its compartment
/// nor the compartment asked for, and nothing moves. The member's own yes
/// is still refused to him, naming the routine.
#[test]
fn the_owners_assistant_never_answers_a_projects_move_across_a_reading_routines_wall() {
    let mut w = World::new();
    let mine = his_assistant(&mut w);
    let launch = w.project("Spring launch");
    let vault_work = w.project("Vault work");
    let vaults = compartment_of(&mut w, "Vaults", true);
    let rivals = compartment_of(&mut w, "Rivals", true);
    move_to(&mut w, &vault_work, Some(&vaults)).unwrap();
    let launch_inbox = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let vault_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep", &launch_inbox);
    let planner = w.thread(Some(&launch), "Launch plan");

    let secrets = ["Vault sweep", vault_sweep.as_str(), "Vault work", vault_work.as_str(), "Vaults", vaults.as_str(), "Rivals", rivals.as_str()];
    let mut failures = Vec::new();
    let asked = raised(&mut w, &planner, Command::ProjectSetCompartment(ProjectSetCompartment { project: launch.clone(), compartment: Some(rivals.clone()) }));
    assistants_yes_refused(&mut w, &mine, &asked, &secrets, &mut failures);
    let compartment_now = |w: &World| w.store.find::<Project>(launch.as_str()).unwrap().expect("Spring launch").compartment;
    if compartment_now(&w).is_some() {
        failures.push("Spring launch moved on the assistant's yes".into());
    }

    members_yes_names(&mut w, &asked, &vault_sweep, &mut failures);
    if compartment_now(&w).is_some() {
        failures.push("Spring launch moved on the member's yes".into());
    }
    assert_none(failures);
}

/// `#12146` P2-2 (Review 2, P1-R2-1): an open thread asking to seal an
/// open compartment a sealed project's routine reads through: the owner's
/// assistant thread's yes, by `ask.answer` or `ask.answer_many`, is
/// refused as the member's own to answer, naming no sealed row, and the
/// compartment stays open. The member's own yes is still refused to him,
/// naming the routine.
#[test]
fn the_owners_assistant_never_answers_a_seal_across_a_reading_routines_wall() {
    let mut w = World::new();
    let mine = his_assistant(&mut w);
    let studio = compartment_of(&mut w, "Studio", false);
    let studio_work = w.project("Studio work");
    move_to(&mut w, &studio_work, Some(&studio)).unwrap();
    let vault_work = w.project("Vault work");
    let vaults = compartment_of(&mut w, "Vaults", true);
    move_to(&mut w, &vault_work, Some(&vaults)).unwrap();
    let studio_inbox = connection(&mut w, Some(compartment(&studio)), "Studio inbox");
    let vault_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep", &studio_inbox);
    let studio_thread = w.thread(Some(&studio_work), "Studio plan");

    let secrets = ["Vault sweep", vault_sweep.as_str(), "Vault work", vault_work.as_str(), "Vaults", vaults.as_str()];
    let mut failures = Vec::new();
    let asked = raised(&mut w, &studio_thread, Command::CompartmentUpdate(CompartmentUpdate { compartment: studio.clone(), name: None, sealed: Some(true) }));
    assistants_yes_refused(&mut w, &mine, &asked, &secrets, &mut failures);
    let sealed_now = |w: &World| w.store.find::<Compartment>(studio.as_str()).unwrap().expect("Studio").sealed;
    if sealed_now(&w) {
        failures.push("Studio was sealed on the assistant's yes".into());
    }

    members_yes_names(&mut w, &asked, &vault_sweep, &mut failures);
    if sealed_now(&w) {
        failures.push("Studio was sealed on the member's yes".into());
    }
    assert_none(failures);
}

/// `#12146` P2-2: a reach set is the owner's assistant thread's to answer
/// for him, as it is to send. Its yes to an open thread's goes through, by
/// `ask.answer` or `ask.answer_many`, and says nothing of a sealed routine
/// that reads there. One a sealed thread asks for, which would leave another
/// sealed project's routine reading across a wall, it does not see: its yes,
/// by either, is refused as to no ask at all, naming nothing sealed, the ask
/// still open and the reach as it was; the member's own yes is refused
/// naming the routine.
#[test]
fn the_owners_assistant_answers_a_reach_set_naming_no_sealed_row() {
    let mut w = World::new();
    let mine = his_assistant(&mut w);
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let vault_work = w.project("Vault work");
    let clients = compartment_of(&mut w, "Clients", true);
    let vaults = compartment_of(&mut w, "Vaults", true);
    move_to(&mut w, &client_a, Some(&clients)).unwrap();
    move_to(&mut w, &vault_work, Some(&vaults)).unwrap();
    let both = Reach { projects: ProjectReach::Only { projects: vec![client_a.clone(), vault_work.clone()] }, ..nowhere() };
    let shared = connection(&mut w, Some(both), "Shared inbox");
    let vault_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep", &shared);
    let launch_inbox = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let launch_sweep = reading(&mut w, project_scope(&vault_work), "Vault sweep of the launch", &launch_inbox);
    let clause = w.thread(Some(&client_a), "Clause review");
    let planner = w.thread(Some(&launch), "Launch plan");

    let set = |connection: &ConnectionId, reach: Reach| Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: connection.clone() }, reach: Some(reach), force: true });
    let rows = [shared.as_str(), vault_sweep.as_str(), launch_sweep.as_str(), vault_work.as_str(), vaults.as_str(), client_a.as_str(), clients.as_str()];
    let secrets: Vec<&str> = ["Shared inbox", "Vault sweep", "Vault work", "Vaults", "Client A", "Clients"].into_iter().chain(rows).collect();
    let answers: [(&str, Answer); 2] = [("ask.answer", yes), ("ask.answer_many", yes_many)];
    let mut failures = Vec::new();

    let was = reach_now(&w, &shared);
    let across = raised(&mut w, &clause, set(&shared, only(&client_a)));
    let part = w.ask(&across).parts[0].id.clone();
    for (how, answer) in answers {
        let got = w.send(World::agent(&mine), answer(&across, &part));
        says(&format!("the assistant's yes by {how}, answered"), &format!("{got:?}"), &secrets, &mut failures);
        match got {
            Err(Rejected::NotFound { row }) if row.id == across.as_str() => {}
            other => failures.push(format!("the assistant's yes by {how}: not refused as to no ask at all: {other:?}")),
        }
        if w.ask(&across).state != AskState::Open || reach_now(&w, &shared) != was {
            failures.push(format!("the assistant's refused yes by {how} changed the ask or the reach"));
        }
    }
    members_yes_names(&mut w, &across, &vault_sweep, &mut failures);

    for (how, answer) in answers {
        let widened = raised(&mut w, &planner, set(&launch_inbox, everywhere()));
        let part = w.ask(&widened).parts[0].id.clone();
        let got = w.send(World::agent(&mine), answer(&widened, &part));
        says(&format!("the assistant's yes to widening by {how}, answered"), &format!("{got:?}"), &secrets, &mut failures);
        went_through(&format!("the assistant's yes to widening by {how}"), got, &mut failures);
        if w.ask(&widened).state != AskState::Answered || reach_now(&w, &launch_inbox) != everywhere() {
            failures.push(format!("after the assistant's yes by {how}: the ask is {:?}, the reach {:?}", w.ask(&widened).state, reach_now(&w, &launch_inbox)));
        }
        went_through("the reach put back", set_reach(&mut w, &launch_inbox, only(&launch)), &mut failures);
    }
    assert_none(failures);
}
