//! A thread's `routine.create` or `routine.update` asked of the member is
//! weighed again on his yes, as the thread that asked (`#9874` L3 P2-1).
//!
//! The record checks what a thread's routine names, and the scope it is
//! in, when the ask is raised (`setting::guard`, `routine::precheck`).
//! Walls may move while the ask is open: a project sealed, a connection's
//! reach narrowed, the asker moved behind a wall or left straddling one.
//! The member's yes (`setting::answered`) then runs the guard again as the
//! asking thread before anything is made or changed: what it would now
//! refuse closes the ask (the yes spent, the ask withdrawn), makes and
//! changes no routine, records no setting changed, and tells the thread
//! why in words that name no sealed row. A routine sealed away from the
//! asker and one removed read alike, to the ask's note and to the thread,
//! even when the sealed one was renamed since. An ask on its own side of
//! every wall is still applied on the yes.
//!
//! `itm_01M9SZMSHVMAEEH31H06PX6E4T`.
//!
//! Run with `cargo test -p pill-record --test sealed_routines sealed_routine_setting_answered::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const REFUSED_TOLD: &str = "Your change to a routine was not made:";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn seal(w: &mut World, projects: &[&ProjectId], name: &str) -> CompartmentId {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
    vault
}

fn compartment(vault: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![vault.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

/// A helper of `root`, started by the member outside any project.
fn helper_of(w: &mut World, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// A reader connection that reads `inbox`, kept for the member's default
/// reach.
fn connection(w: &mut World, name: &str) -> ConnectionId {
    made(&w.ok(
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
            reach: None,
        }),
    ))
}

/// A gate: a program, so a thread's routine with it (or a change to it) is
/// always asked of the member.
fn gate(program: &str) -> Value {
    serde_json::to_value(RoutineGate {
        script: RoutineScript::Argv { program: program.into(), args: Vec::new(), cwd: None },
        runs_on: RoutineRunsOn::ProjectDefault,
        timeout_ms: None,
        mode: GateMode::Output,
        env_keys: Vec::new(),
        env_secrets: Default::default(),
        integration_poll: None,
    })
    .expect("a gate serialises")
}

fn workspace() -> Value {
    json!({ "kind": "workspace" })
}

fn project_scope(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

/// A new routine by hand in `scope`, with `fields` laid over a turn; one
/// that starts turns is gated (a program), one that files is not (a gate
/// goes only before turns and scripts).
fn create(scope: Value, name: &str, fields: Value) -> Command {
    let mut args = json!({ "scope": scope, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up" } });
    for (k, v) in fields.as_object().expect("fields are an object") {
        args[k] = v.clone();
    }
    if args["does"]["kind"] == "turn" {
        args["gate"] = gate("/usr/local/bin/has-news");
    }
    command("routine.create", args)
}

/// A change to a routine's gate: a change to its programs.
fn new_gate(routine: &RoutineId) -> Command {
    command("routine.update", json!({ "routine": routine, "gate": gate("/usr/local/bin/has-anything") }))
}

/// A change to a routine's name alone: no program changed.
fn rename(routine: &RoutineId, name: &str) -> Command {
    command("routine.update", json!({ "routine": routine, "name": name }))
}

fn to_thread(thread: &ThreadId) -> Value {
    json!({ "does": { "kind": "turn", "text": "Sum up", "to": { "kind": "thread", "thread": thread } } })
}

fn reads(connection: &ConnectionId) -> Value {
    json!({ "reads": { "connection": connection, "what": "inbox" }, "does": { "kind": "file" } })
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

/// The thread asks; the ask must be raised.
fn ask(w: &mut World, by: &ThreadId, command: Command) -> AskId {
    raised(&w.ok(World::agent(by), command))
}

fn yes_to(w: &World, ask: &AskId) -> Command {
    let part = w.ask(ask).parts[0].id.clone();
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part, value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None, kept_files: Vec::new() })
}

/// The member's own routine, made by hand.
fn routine(w: &mut World, scope: Value, name: &str, fields: Value) -> RoutineId {
    made(&w.ok(w.member(), create(scope, name, fields)))
}

fn routines(w: &World) -> Value {
    serde_json::to_value(w.store.all::<Routine>().unwrap()).unwrap()
}

/// What the thread was told of its routine asks that could not be made.
fn told(w: &World, thread: &ThreadId) -> Vec<String> {
    w.store
        .find::<Thread>(thread.as_str())
        .unwrap()
        .map(|t| t.queued.into_iter().map(|m| m.text).filter(|t| t.starts_with(REFUSED_TOLD)).collect())
        .unwrap_or_default()
}

/// The member's yes to `ask`, which the record refuses as the thread that
/// asked: accepted, the ask closed with the yes spent, no routine made or
/// changed, no setting changed. Returns the ask's note and what the thread
/// was told (if it is still there to be told).
fn refused_on_yes(w: &mut World, ask: &AskId, asker: &ThreadId, what: &str) -> (String, Option<String>) {
    let before = routines(w);
    let told_before = told(w, asker).len();
    let yes = yes_to(w, ask);
    let applied = w.send(w.member(), yes).unwrap_or_else(|e| panic!("{what}: the yes is taken, and the ask closed: {e} ({e:?})"));
    for kind in [EventKind::SettingChanged, EventKind::RoutineCreated, EventKind::RoutineUpdated] {
        assert!(events_of(&applied.events, kind).is_empty(), "{what}: {kind:?} on a refused yes");
    }
    assert_eq!(routines(w), before, "{what}: no routine made or changed");
    let row = w.ask(ask);
    let withdrawn = row.withdrawn.clone().unwrap_or_else(|| panic!("{what}: the ask is closed, never left open on a yes"));
    assert!(row.parts[0].answer.as_ref().and_then(|a| a.used).is_some(), "{what}: the yes is spent");
    let now = told(w, asker);
    let told = (now.len() > told_before).then(|| now.last().cloned().unwrap());
    (withdrawn.note, told)
}

fn assert_silent(what: &str, words: &str, secrets: &[String]) {
    for secret in secrets {
        assert!(!words.contains(secret.as_str()), "{what}: says `{secret}` across the wall:\n{words}");
    }
}

/// An open project (Spring launch) with a worker and the worker's helper
/// outside projects (where a workspace routine may turn), a sealed one
/// (Client A, in the Clients compartment), and a Home thread outside
/// projects.
struct Walls {
    w: World,
    launch: ProjectId,
    client_a: ProjectId,
    clients: CompartmentId,
    helper: ThreadId,
    home: ThreadId,
}

fn walls() -> Walls {
    let mut w = World::new();
    let client_a = w.project("Client A");
    let clients = seal(&mut w, &[&client_a], "Clients");
    let launch = w.project("Spring launch");
    let worker = w.thread(Some(&launch), "Print run");
    let helper = helper_of(&mut w, &worker, "Print notes");
    let home = w.thread(None, "Setting up");
    Walls { w, launch, client_a, clients, helper, home }
}

/// Case 1: A workspace routine turning in an open project's thread, asked from
/// Home; the project sealed before the yes. Nothing is made, and nothing
/// names the project or its thread.
#[test]
fn a_new_workspace_routine_whose_thread_is_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let asked = ask(&mut s.w, &s.home.clone(), create(workspace(), "Print chaser", to_thread(&s.helper)));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, "thread sealed");
    let told = told.expect("the thread is told");
    let secrets = ["Spring launch".to_owned(), "Print run".to_owned(), "Print notes".to_owned(), "Launch vault".to_owned(), s.launch.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told, &secrets);
    assert!(!s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Print chaser"));
}

/// Case 2: A workspace routine reading a connection for everywhere, asked from
/// Home; the connection narrowed to a sealed compartment before the yes.
#[test]
fn a_new_workspace_routine_whose_connection_is_narrowed_before_the_yes_is_not_made() {
    let mut s = walls();
    let reader = connection(&mut s.w, "Morning inbox");
    let asked = ask(&mut s.w, &s.home.clone(), create(workspace(), "Inbox sweep", reads(&reader)));
    s.w.ok(s.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: reader.clone() }, reach: Some(compartment(&s.clients)), force: true }));
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, "connection narrowed");
    let secrets = ["Morning inbox".to_owned(), "Clients".to_owned(), "Client A".to_owned(), s.clients.to_string(), s.client_a.to_string()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told.expect("the thread is told"), &secrets);
}

/// Case 3: A workspace routine asked from open work, then the asker moved into
/// a sealed project, or left straddling a wall (an open project's helper
/// whose root's project is sealed): a workspace routine is open work, so
/// neither yes makes one.
#[test]
fn a_new_workspace_routine_whose_asker_moved_behind_a_wall_is_not_made() {
    let mut s = walls();
    let mover = s.w.thread(None, "Moving out");
    let moved = ask(&mut s.w, &mover, create(workspace(), "Mover's sweep", json!({})));

    let side = s.w.project("Side desk");
    let root = s.w.thread(Some(&side), "Side root");
    let straddler = helper_of(&mut s.w, &root, "Launch notes");
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(s.launch.clone()) }));
    let straddled = ask(&mut s.w, &straddler, create(workspace(), "Straddler's sweep", json!({})));

    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: mover.clone(), project: Some(s.client_a.clone()) }));
    seal(&mut s.w, &[&side], "Side vault");

    let secrets = [
        "Client A".to_owned(),
        "Clients".to_owned(),
        "Side desk".to_owned(),
        "Side root".to_owned(),
        "Side vault".to_owned(),
        s.client_a.to_string(),
        s.clients.to_string(),
    ];
    for (asked, asker, what) in [(&moved, &mover, "asker moved into a sealed project"), (&straddled, &straddler, "asker left straddling")] {
        let (note, told) = refused_on_yes(&mut s.w, asked, asker, what);
        let told = told.expect("the thread is told");
        assert_silent(what, &note, &secrets);
        assert_silent(what, &told, &secrets);
    }
    assert!(s.w.store.all::<Routine>().unwrap().is_empty(), "no routine made");
}

/// Case 4: A routine of an open project asked from Home; the project sealed
/// before the yes. Nothing is made in it, and its name is never told.
#[test]
fn a_new_routine_in_a_project_sealed_before_the_yes_is_not_made() {
    let mut s = walls();
    let asked = ask(&mut s.w, &s.home.clone(), create(project_scope(&s.launch), "Launch sweep", json!({})));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    let (note, told) = refused_on_yes(&mut s.w, &asked, &s.home, "project sealed");
    let secrets = ["Spring launch".to_owned(), "Launch vault".to_owned()];
    assert_silent("note", &note, &secrets);
    assert_silent("told", &told.expect("the thread is told"), &secrets);
    assert!(s.w.store.all::<Routine>().unwrap().is_empty());
}

/// Case 5: Changes asked from open work, then the walls move before the yes:
/// - a workspace routine's name change, the connection it keeps kept for
///   an open thread that is then moved into a sealed project (a reach
///   narrowed under a routine reading it is refused since `#12146` P2-2);
/// - a workspace routine's program change, its target thread's project
///   sealed;
/// - a workspace routine's program change, the asker left straddling;
/// - a routine of an open project, its name changed (no program) or its
///   program changed, the project sealed and the routine renamed since.
///
/// None is applied, and no sealed name (the routine's new one included)
/// is said.
#[test]
fn a_change_whose_walls_moved_before_the_yes_is_not_made() {
    let mut s = walls();
    let reader = connection(&mut s.w, "Morning inbox");
    let errands = s.w.thread(None, "Errands desk");
    let errands_only = Reach { projects: ProjectReach::None, threads: ThreadReach::Only { threads: vec![errands.clone()] }, lines: Vec::new(), except: Vec::new() };
    s.w.ok(s.w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Connection { connection: reader.clone() }, reach: Some(errands_only), force: true }));
    let filing = routine(&mut s.w, workspace(), "Morning filing", reads(&reader));
    let chaser = routine(&mut s.w, workspace(), "Print chaser", to_thread(&s.helper));
    let plain = routine(&mut s.w, workspace(), "Plain sweep", json!({}));
    let launch_scope = project_scope(&s.launch);
    let named = routine(&mut s.w, launch_scope.clone(), "Launch tidy", json!({}));
    let gated = routine(&mut s.w, launch_scope, "Launch sweep", json!({}));

    let side = s.w.project("Side desk");
    let root = s.w.thread(Some(&side), "Side root");
    let straddler = helper_of(&mut s.w, &root, "Launch notes");
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(s.launch.clone()) }));

    let home = s.home.clone();
    let asks = [
        ("kept connection narrowed", ask(&mut s.w, &home, rename(&filing, "Inbox filing")), home.clone()),
        ("target thread sealed", ask(&mut s.w, &home, new_gate(&chaser)), home.clone()),
        ("asker left straddling", ask(&mut s.w, &straddler, new_gate(&plain)), straddler.clone()),
        ("project sealed, name change", ask(&mut s.w, &home, rename(&named, "Launch tidy-up")), home.clone()),
        ("project sealed and routine renamed, program change", ask(&mut s.w, &home, new_gate(&gated)), home.clone()),
    ];

    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: errands.clone(), project: Some(s.client_a.clone()) }));
    seal(&mut s.w, &[&side], "Side vault");
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    for (routine, name) in [(&named, "Vault tidy"), (&gated, "Vault sweep")] {
        s.w.ok(s.w.member(), rename(routine, name));
    }

    let secrets = [
        "Morning inbox".to_owned(),
        "Errands desk".to_owned(),
        "Clients".to_owned(),
        "Client A".to_owned(),
        "Spring launch".to_owned(),
        "Print run".to_owned(),
        "Print notes".to_owned(),
        "Launch vault".to_owned(),
        "Side vault".to_owned(),
        "Side desk".to_owned(),
        "Side root".to_owned(),
        "Vault tidy".to_owned(),
        "Vault sweep".to_owned(),
        s.launch.to_string(),
        s.clients.to_string(),
    ];
    for (what, asked, asker) in &asks {
        let (note, told) = refused_on_yes(&mut s.w, asked, asker, what);
        assert_silent(what, &note, &secrets);
        let told = told.expect("the thread is told");
        assert_silent(what, &told, &secrets);
    }
    let row = |w: &World, id: &RoutineId| w.store.find::<Routine>(id.as_str()).unwrap().unwrap();
    assert_eq!(row(&s.w, &filing).name, "Morning filing", "the name is as it was");
    for id in [&chaser, &plain, &gated] {
        assert_eq!(row(&s.w, id).gate.map(|g| serde_json::to_value(g).unwrap()), Some(gate("/usr/local/bin/has-news")), "the gate is as it was");
    }
    assert_eq!(row(&s.w, &named).name, "Vault tidy", "the member's own rename stands");
}

/// Case 6: The asking thread removed before the yes: its open asks go with it
/// (`thread.remove` withdraws them), so the member's yes is refused and
/// makes and changes nothing. Were one left open, the yes would weigh it
/// as a thread that is not there and lapse it: that backstop is pinned by
/// `setting::tests`, which reaches it by hand.
#[test]
fn a_change_whose_asker_is_gone_before_the_yes_is_not_made() {
    let mut s = walls();
    let gone = s.w.thread(None, "Short lived");
    let plain = routine(&mut s.w, workspace(), "Plain sweep", json!({}));
    let asks = [
        (ask(&mut s.w, &gone, create(workspace(), "Gone sweep", json!({}))), "removed, create"),
        (ask(&mut s.w, &gone, new_gate(&plain)), "removed, update"),
    ];
    s.w.ok(s.w.member(), Command::ThreadRemove(OnThread { thread: gone.clone() }.into()));
    let before = routines(&s.w);
    for (asked, what) in &asks {
        let yes = yes_to(&s.w, asked);
        assert!(s.w.send(s.w.member(), yes).is_err(), "{what}: the ask went with its thread, so the yes is refused");
        assert!(s.w.ask(asked).withdrawn.is_some(), "{what}: the ask is closed");
        assert_eq!(routines(&s.w), before, "{what}: no routine made or changed");
    }
}

/// Case 7: A routine sealed away from the asker (and renamed since) and one
/// removed read alike on the yes: the same note, and the same words to the
/// thread but for the routine's id, which it named itself.
#[test]
fn a_routine_sealed_away_and_one_removed_read_alike_on_the_yes() {
    let mut s = walls();
    let fair = s.w.project("Autumn fair");
    let sealed = routine(&mut s.w, project_scope(&s.launch), "Launch sweep", json!({}));
    let removed = routine(&mut s.w, project_scope(&fair), "Fair sweep", json!({}));
    let home = s.home.clone();
    let program = (ask(&mut s.w, &home, new_gate(&sealed)), ask(&mut s.w, &home, new_gate(&removed)), "program");
    let name = (ask(&mut s.w, &home, rename(&sealed, "Renamed")), ask(&mut s.w, &home, rename(&removed, "Renamed")), "name");
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    s.w.ok(s.w.member(), rename(&sealed, "Vault sweep"));
    s.w.ok(s.w.member(), Command::RoutineRemove(OnRoutine { routine: removed.clone() }));
    for (sealed_ask, removed_ask, label) in [program, name] {
        let (sealed_note, sealed_told) = refused_on_yes(&mut s.w, &sealed_ask, &home, &format!("{label}: sealed"));
        let (removed_note, removed_told) = refused_on_yes(&mut s.w, &removed_ask, &home, &format!("{label}: removed"));
        assert_eq!(sealed_note, removed_note, "{label}: the notes read apart");
        let sealed_told = sealed_told.expect("told").replace(sealed.as_str(), "<id>");
        let removed_told = removed_told.expect("told").replace(removed.as_str(), "<id>");
        assert_eq!(sealed_told, removed_told, "{label}: what the thread is told reads apart");
        for words in [&sealed_note, &sealed_told] {
            assert_silent(label, words, &["Vault sweep".to_owned(), "Launch sweep".to_owned(), "Spring launch".to_owned(), "Launch vault".to_owned()]);
        }
    }
}

/// Case 8: On its own side of every wall, a yes still applies: a new workspace
/// routine is made, and a change to an open project's routine (its
/// programs, and its name) is made, each with the yes spent and the
/// setting recorded as changed.
#[test]
fn an_ask_on_its_own_side_of_every_wall_is_applied_on_the_yes() {
    let mut s = walls();
    let home = s.home.clone();
    let launch_routine = routine(&mut s.w, project_scope(&s.launch), "Launch sweep", json!({}));
    let made_ask = ask(&mut s.w, &home, create(workspace(), "Print chaser", to_thread(&s.helper)));
    let gate_ask = ask(&mut s.w, &home, new_gate(&launch_routine));
    for (asked, what) in [(&made_ask, "create"), (&gate_ask, "program change")] {
        let yes = yes_to(&s.w, asked);
        let applied = s.w.ok(s.w.member(), yes);
        assert_eq!(events_of(&applied.events, EventKind::SettingChanged).len(), 1, "{what}: the setting changed");
        let row = s.w.ask(asked);
        assert!(row.withdrawn.is_none(), "{what}: not closed as lapsed");
        assert!(row.parts[0].answer.as_ref().and_then(|a| a.used).is_some(), "{what}: the yes is spent");
    }
    assert!(s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Print chaser" && r.scope == Scope::Workspace), "made on the yes");
    let row = s.w.store.find::<Routine>(launch_routine.as_str()).unwrap().unwrap();
    assert_eq!(row.gate.map(|g| serde_json::to_value(g).unwrap()), Some(gate("/usr/local/bin/has-anything")), "changed on the yes");
    let rename_ask = ask(&mut s.w, &home, rename(&launch_routine, "Launch tidy"));
    let yes = yes_to(&s.w, &rename_ask);
    let applied = s.w.ok(s.w.member(), yes);
    assert_eq!(events_of(&applied.events, EventKind::SettingChanged).len(), 1, "rename: the setting changed");
    assert_eq!(s.w.store.find::<Routine>(launch_routine.as_str()).unwrap().unwrap().name, "Launch tidy");
    assert!(told(&s.w, &home).is_empty(), "nothing told of a refusal");
}
