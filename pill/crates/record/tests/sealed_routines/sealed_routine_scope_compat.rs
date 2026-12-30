//! A routine's scope and the walls of sealed compartments (`#9874` L3).
//!
//! A workspace's routine is open work: a thread with any side in a sealed
//! compartment (a sealed root's helper outside projects, a sealed
//! project's Hive or worker, a straddler in a project or outside any) never
//! proposes or makes one, whatever it names. And every row a routine a
//! thread sends names (the connection it reads, the outcome it files
//! under, the thread it turns in, where its runs go, the role it runs as,
//! the thread and role a failed script wakes, the place its threads run)
//! must sit on the routine scope's own side of every wall: a place must
//! reach the routine scope's work, and a connection must reach it or, for
//! open work, name nothing sealed (a line, a thread or a project of open
//! work is fine; a sealed line, a sealed thread or a sealed project
//! beside an open one is not). The thread's own sight is not enough. A
//! proposal is checked again on the member's yes, and a change is checked
//! with every field it keeps, so a project sealed, a reach narrowed or the
//! proposer moved behind a wall in between makes or changes nothing.
//!
//! Kept rows the thread does not see still read word for word as missing
//! ones: the new refusals only ever follow the guard's.
//!
//! `itm_01M9Q3TXZ5785EJEXTHD1VB2MY`.
//!
//! Run with `cargo test -p pill-record --test sealed_routines sealed_routine_scope_compat::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";
const GHOST_OUTCOME: &str = "out_01JD0000000000000000000000";
const GHOST_ROLE: &str = "rol_01JD0000000000000000000000";
const GHOST_PLACE: &str = "plc_01JD0000000000000000000000";
const GHOST_CONNECTION: &str = "con_01JD0000000000000000000000";

const SENDBLUE: &str = "dev.pill.sendblue";
const OWNER_PHONE: &str = "+1 555 0100";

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

fn at(kind: &str, address: &str) -> ChannelAddress {
    ChannelAddress { kind: kind.into(), address: address.into() }
}

/// The built-in iMessage line, the member's own, with his assistant on it.
fn imessage(w: &mut World) {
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
}

fn owners_assistant(w: &World) -> ThreadId {
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.expect("his assistant")
}

/// A helper of `root` outside any project, started by the member.
fn helper_of(w: &mut World, root: &ThreadId, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

fn only(project: &ProjectId) -> Reach {
    Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

fn nowhere() -> Reach {
    Reach { projects: ProjectReach::None, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

fn by_line(line: &str) -> Reach {
    Reach { lines: vec![line.into()], ..nowhere() }
}

fn by_thread(thread: &ThreadId) -> Reach {
    Reach { threads: ThreadReach::Only { threads: vec![thread.clone()] }, ..nowhere() }
}

/// A line the member adds, kept for `reach`.
fn line(w: &mut World, name: &str, reach: Reach) {
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: name.into(), kind: "chat".into(), ..ChannelAdd::default() }));
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target: ReachTarget::Channel { channel: name.into() }, reach: Some(reach), force: false }));
}

/// The member narrows a connection's or a place's reach, in use or not.
fn narrow(w: &mut World, target: ReachTarget, reach: Reach) {
    w.ok(w.member(), Command::ReachSet(ReachSet { inherit: false, target, reach: Some(reach), force: true }));
}

fn compartment(vault: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![vault.clone()] }, threads: ThreadReach::None, lines: Vec::new(), except: Vec::new() }
}

/// A place for `reach` (`None`: the member's default reach).
fn place(w: &mut World, reach: Option<Reach>, name: &str) -> PlaceId {
    made(&w.ok(
        w.member(),
        Command::PlaceAdd(PlaceAdd {
            region: None,
            reach,
            kind: PlaceKind::Node,
            id: None,
            keeps_idle: None,
            updates: None,
            provider: String::new(),
            name: name.into(),
            location: Where::Here,
            at_once: 1,
            when_full: WhenFull::Queue,
        }),
    ))
}

/// A reader connection that reads `inbox`, for `reach` (`None`: the
/// member's default reach).
fn connection(w: &mut World, reach: Option<Reach>, name: &str) -> ConnectionId {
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
            reach,
        }),
    ))
}

fn project_scope(project: &ProjectId) -> Value {
    json!({ "kind": "project", "project": project })
}

fn workspace() -> Value {
    json!({ "kind": "workspace" })
}

fn argv() -> Value {
    json!({ "kind": "argv", "program": "true" })
}

/// A routine the member makes in `scope`: a turn on a fresh thread, by
/// hand.
fn routine_in(w: &mut World, scope: Value, name: &str) -> RoutineId {
    made(&w.ok(w.member(), command("routine.create", json!({ "scope": scope, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up" } }))))
}

#[derive(Clone)]
enum Verb {
    Propose(Value),
    Create(Value),
    Update(RoutineId),
}

impl Verb {
    fn label(&self) -> &'static str {
        match self {
            Verb::Propose(_) => "routine.propose",
            Verb::Create(_) => "routine.create",
            Verb::Update(_) => "routine.update",
        }
    }

    /// The command, with `fields` laid over a manual turn (a change names
    /// only `fields`).
    fn send(&self, name: &str, fields: &Value) -> Command {
        let mut args = match self {
            Verb::Propose(scope) | Verb::Create(scope) => {
                json!({ "scope": scope, "name": name, "when": { "kind": "manual" }, "does": { "kind": "turn", "text": "Sum up" } })
            }
            Verb::Update(routine) => json!({ "routine": routine }),
        };
        for (k, v) in fields.as_object().expect("fields are an object") {
            args[k] = v.clone();
        }
        command(self.label(), args)
    }
}

// ------------------------------------------------------------ the fields

fn plain() -> Value {
    json!({})
}

fn reads(connection: &str) -> Value {
    json!({ "reads": { "connection": connection, "what": "inbox" }, "does": { "kind": "file" } })
}

fn files_under(reader: &str, outcome: &str) -> Value {
    json!({ "reads": { "connection": reader, "what": "inbox" }, "does": { "kind": "file", "outcome": outcome } })
}

fn turn_thread(thread: &str) -> Value {
    json!({ "does": { "kind": "turn", "text": "Sum up", "thread": thread } })
}

fn turn_role(role: &str) -> Value {
    json!({ "does": { "kind": "turn", "text": "Sum up", "role": role } })
}

fn to_thread(thread: &str) -> Value {
    json!({ "does": { "kind": "turn", "text": "Sum up", "to": { "kind": "thread", "thread": thread } } })
}

fn wakes_thread(thread: &str) -> Value {
    json!({ "does": { "kind": "script", "script": argv(), "on_error": { "prompt": "Look into it", "thread": thread } } })
}

fn wakes_role(role: &str) -> Value {
    json!({ "does": { "kind": "script", "script": argv(), "on_error": { "prompt": "Look into it", "role": role } } })
}

fn at_place(place: &str) -> Value {
    json!({ "settings": { "ends": { "kind": "never" }, "place": place } })
}

// ------------------------------------------------------------ the world

/// Client A and Client B in one sealed compartment (Clients), Rival in
/// another; Spring launch open.
struct Walls {
    w: World,
    client_a: ProjectId,
    client_b: ProjectId,
    launch: ProjectId,
    assistant: ThreadId,
    // Client A's rows.
    sealed: ThreadId,
    sealed_hive: ThreadId,
    sealed_worker: ThreadId,
    sealed_hive_role: RoleId,
    sealed_outcome: OutcomeId,
    sealed_reader: ConnectionId,
    sealed_place: PlaceId,
    clients_reader: ConnectionId,
    clients_place: PlaceId,
    sealed_root_helper: ThreadId,
    vault_routine: RoutineId,
    // Client B's rows.
    client_b_hive: ThreadId,
    client_b_reader: ConnectionId,
    client_b_place: PlaceId,
    // Across the walls.
    straddler: ThreadId,
    loose_straddler: ThreadId,
    // Rival's rows.
    rival_thread: ThreadId,
    rival_reader: ConnectionId,
    rival_place: PlaceId,
    // Spring launch's rows, and the workspace's.
    worker: ThreadId,
    hive_role: RoleId,
    open_outcome: OutcomeId,
    open_helper: ThreadId,
    open_reader: ConnectionId,
    open_place: PlaceId,
    launch_reader: ConnectionId,
    launch_place: PlaceId,
}

fn walls() -> Walls {
    let mut w = World::new();
    imessage(&mut w);
    let assistant = owners_assistant(&w);
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    let clients = seal(&mut w, &[&client_a, &client_b], "Clients");
    let rival = w.project("Rival");
    seal(&mut w, &[&rival], "Rival");
    let launch = w.project("Spring launch");

    let sealed = w.thread(Some(&client_a), "Clause review");
    let sealed_hive = w.hive(&client_a);
    let sealed_worker = w.thread(Some(&client_a), "Clause drafting");
    let sealed_hive_role = w.project_role(&client_a, ProjectRole::Hive);
    let sealed_outcome = w.outcome(&client_a, "Contracts");
    let sealed_reader = connection(&mut w, Some(only(&client_a)), "Vault inbox");
    let sealed_place = place(&mut w, Some(only(&client_a)), "Vault box");
    let clients_reader = connection(&mut w, Some(compartment(&clients)), "Clients inbox");
    let clients_place = place(&mut w, Some(compartment(&clients)), "Clients box");
    let sealed_root_helper = helper_of(&mut w, &sealed, "Clause notes");
    let vault_routine = routine_in(&mut w, project_scope(&client_a), "Vault sweep");

    let client_b_hive = w.hive(&client_b);
    let client_b_reader = connection(&mut w, Some(only(&client_b)), "Client B inbox");
    let client_b_place = place(&mut w, Some(only(&client_b)), "Client B box");

    // An open project's helper under a sealed root, and a helper outside
    // projects under it: both straddle the wall.
    let straddler = helper_of(&mut w, &sealed, "Launch notes");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: straddler.clone(), project: Some(launch.clone()) }));
    let loose_straddler = helper_of(&mut w, &straddler, "Launch scratch");

    let rival_thread = w.thread(Some(&rival), "Rival bid");
    let rival_reader = connection(&mut w, Some(only(&rival)), "Rival inbox");
    let rival_place = place(&mut w, Some(only(&rival)), "Rival box");

    let worker = w.thread(Some(&launch), "Print run");
    let hive_role = w.project_role(&launch, ProjectRole::Hive);
    let open_outcome = w.outcome(&launch, "Print");
    let open_helper = helper_of(&mut w, &worker, "Print notes");
    let open_reader = connection(&mut w, None, "Shared inbox");
    let open_place = place(&mut w, None, "Studio box");
    let launch_reader = connection(&mut w, Some(only(&launch)), "Launch inbox");
    let launch_place = place(&mut w, Some(only(&launch)), "Launch box");

    Walls {
        w,
        client_a,
        client_b,
        launch,
        assistant,
        sealed,
        sealed_hive,
        sealed_worker,
        sealed_hive_role,
        sealed_outcome,
        sealed_reader,
        sealed_place,
        clients_reader,
        clients_place,
        sealed_root_helper,
        vault_routine,
        client_b_hive,
        client_b_reader,
        client_b_place,
        straddler,
        loose_straddler,
        rival_thread,
        rival_reader,
        rival_place,
        worker,
        hive_role,
        open_outcome,
        open_helper,
        open_reader,
        open_place,
        launch_reader,
        launch_place,
    }
}

// ------------------------------------------------------------ checking

/// What a sent routine leaves behind: every routine, and how many asks.
fn trace(w: &World) -> (Value, usize) {
    (serde_json::to_value(w.store.all::<Routine>().unwrap()).unwrap(), w.store.all::<Ask>().unwrap().len())
}

#[derive(Clone, Copy, Debug)]
enum Want {
    NotAllowed,
    Invalid,
}

impl Want {
    fn holds(self, refused: &Rejected) -> bool {
        match self {
            Want::NotAllowed => matches!(refused, Rejected::NotAllowed { .. }),
            Want::Invalid => matches!(refused, Rejected::Invalid { .. }),
        }
    }
}

/// Sends `fields` as each verb from `by`; each must be refused as `want`
/// says, saying none of `secrets` (ids or names of kept rows) back, and
/// leaving nothing behind: no routine made or changed, no ask raised.
#[allow(clippy::too_many_arguments)]
fn refused_all(w: &mut World, failures: &mut Vec<String>, who: &str, by: &ThreadId, verbs: &[Verb], what: &str, fields: &Value, want: Want, secrets: &[String]) {
    for verb in verbs {
        let label = format!("{who}: {} — {what}", verb.label());
        let before = trace(w);
        let name = format!("Wall {}", failures.len() + w.store.all::<Ask>().unwrap().len() + 1);
        let sent = w.send(World::agent(by), verb.send(&name, fields));
        if trace(w) != before {
            failures.push(format!("{label}: a routine was made, changed or asked for"));
        }
        match sent {
            Err(refused) if want.holds(&refused) => {
                let words = format!("{refused} {refused:?}");
                for secret in secrets {
                    if words.contains(secret.as_str()) {
                        failures.push(format!("{label}: says `{secret}` back: {refused}"));
                    }
                }
            }
            Err(other) => failures.push(format!("{label}: refused, but not as {want:?}: {other} ({other:?})")),
            Ok(applied) => failures.push(format!("{label}: accepted: {:?}", applied.output)),
        }
    }
}

/// One row the thread does not see, named in a routine's field, beside a
/// ghost of its kind.
struct Unseen {
    what: &'static str,
    kept: String,
    ghost: &'static str,
    kind: RowKind,
    fields: fn(&str) -> Value,
}

fn unseen(what: &'static str, kept: impl ToString, ghost: &'static str, kind: RowKind, fields: fn(&str) -> Value) -> Unseen {
    Unseen { what, kept: kept.to_string(), ghost, kind, fields }
}

/// Each row the thread does not see reads word for word as a missing one
/// (refused as no row of its kind naming the id given), and nothing is
/// left behind: the scope's refusal never speaks first.
fn read_alike(w: &mut World, failures: &mut Vec<String>, who: &str, by: &ThreadId, verbs: &[Verb], cases: &[Unseen]) {
    for verb in verbs {
        for case in cases {
            let label = format!("{who}: {} — {}", verb.label(), case.what);
            let name = format!("Oracle {}", failures.len() + 1);
            let before = trace(w);
            let kept = w.send(World::agent(by), verb.send(&name, &(case.fields)(&case.kept)));
            let ghost = w.send(World::agent(by), verb.send(&name, &(case.fields)(case.ghost)));
            if trace(w) != before {
                failures.push(format!("{label}: a routine was made, changed or asked for"));
            }
            let (kept, ghost) = match (kept, ghost) {
                (Err(kept), Err(ghost)) => (kept, ghost),
                (kept, ghost) => {
                    failures.push(format!("{label}: accepted (kept: {:?} | ghost: {:?})", kept.map(|a| a.output), ghost.map(|a| a.output)));
                    continue;
                }
            };
            let mut wrong = Vec::new();
            for (refused, id) in [(&kept, case.kept.as_str()), (&ghost, case.ghost)] {
                match refused {
                    Rejected::NotFound { row } if row.kind == case.kind && row.id == id => {}
                    other => wrong.push(format!("{other} ({other:?})")),
                }
            }
            if !wrong.is_empty() {
                failures.push(format!("{label}: not refused as no {:?} naming the id given: {}", case.kind, wrong.join(" | ")));
                continue;
            }
            let kept_words = format!("{kept} | {kept:?}").replace(&case.kept, "<id>");
            let ghost_words = format!("{ghost} | {ghost:?}").replace(case.ghost, "<id>");
            if kept_words != ghost_words {
                failures.push(format!("{label}: reads apart: `{kept_words}` vs `{ghost_words}`"));
            }
        }
    }
}

fn assert_none(failures: Vec<String>) {
    assert!(failures.is_empty(), "{} case(s) cross a sealed wall:\n  {}", failures.len(), failures.join("\n  "));
}

fn accepted(w: &mut World, refused: &mut Vec<String>, who: &str, by: &Actor, verb: &Verb, what: &str, fields: &Value) {
    let name = format!("Fine {} {}", who, w.store.all::<Ask>().unwrap().len() + w.store.all::<Routine>().unwrap().len());
    match w.send(by.clone(), verb.send(&name, fields)) {
        Ok(applied) => {
            if !matches!(applied.output, Output::Raised { .. } | Output::Done | Output::Created { .. } | Output::Audited { .. }) {
                refused.push(format!("{who}: {} — {what}: not raised, made or changed: {:?}", verb.label(), applied.output));
            }
        }
        Err(e) => refused.push(format!("{who}: {} — {what}: {e} ({e:?})", verb.label())),
    }
}

fn raised(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

fn yes(ask: &AskId) -> Command {
    Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None })
}

// ------------------------------------------------------------ the tests

/// A sealed root's helper outside projects proposes and makes no
/// workspace routine: not a plain one, and not one naming any row of its
/// own compartment it sees. Each is refused as not its to make, and
/// nothing is asked or made. Before, every one was taken.
#[test]
fn a_sealed_roots_helper_never_proposes_or_makes_a_workspace_routine() {
    let mut s = walls();
    let by = s.sealed_root_helper.clone();
    let verbs = [Verb::Propose(workspace()), Verb::Create(workspace())];
    let reader = s.sealed_reader.to_string();
    let cases = [
        ("a plain turn", plain()),
        ("reading a sealed connection", reads(&reader)),
        ("filing under a sealed outcome", files_under(&reader, s.sealed_outcome.as_str())),
        ("turning in a sealed thread", turn_thread(s.sealed.as_str())),
        ("turning in itself", turn_thread(s.sealed_root_helper.as_str())),
        ("running as a sealed project's Hive", turn_role(s.sealed_hive_role.as_str())),
        ("its runs going to itself", to_thread(s.sealed_root_helper.as_str())),
        ("a failed script waking itself", wakes_thread(s.sealed_root_helper.as_str())),
        ("a failed script waking as a sealed project's Hive", wakes_role(s.sealed_hive_role.as_str())),
        ("its threads at a sealed place", at_place(s.sealed_place.as_str())),
    ];
    let secrets = vec!["Vault inbox".to_owned(), "Vault box".to_owned(), "Clause".to_owned(), s.client_a.to_string()];
    let mut failures = Vec::new();
    for (what, fields) in &cases {
        refused_all(&mut s.w, &mut failures, "sealed root's helper", &by, &verbs, what, fields, Want::NotAllowed, &secrets);
    }
    // What it does not see still reads as missing, never as not its to
    // make: an open project's thread, outcome and role, and Rival's
    // thread, connection and place.
    let unseen_rows = [
        unseen("turning in an open project's thread", &s.worker, GHOST_THREAD, RowKind::Thread, turn_thread),
        unseen("its runs going to an open project's helper", &s.open_helper, GHOST_THREAD, RowKind::Thread, to_thread),
        unseen("a failed script waking Rival's thread", &s.rival_thread, GHOST_THREAD, RowKind::Thread, wakes_thread),
        unseen("running as an open project's Hive", &s.hive_role, GHOST_ROLE, RowKind::Role, turn_role),
        unseen("reading Rival's connection", &s.rival_reader, GHOST_CONNECTION, RowKind::Connection, reads),
        unseen("its threads at Rival's place", &s.rival_place, GHOST_PLACE, RowKind::Place, at_place),
    ];
    read_alike(&mut s.w, &mut failures, "sealed root's helper", &by, &verbs, &unseen_rows);
    // An open outcome, filed under through its own compartment's reader.
    let open_outcome = s.open_outcome.to_string();
    let kept = s.w.send(World::agent(&by), Verb::Create(workspace()).send("Oracle outcome", &files_under(&reader, &open_outcome)));
    let ghost = s.w.send(World::agent(&by), Verb::Create(workspace()).send("Oracle outcome", &files_under(&reader, GHOST_OUTCOME)));
    match (kept, ghost) {
        (Err(Rejected::NotFound { row: k }), Err(Rejected::NotFound { row: g })) if k.kind == RowKind::Outcome && g.kind == RowKind::Outcome => {}
        (k, g) => failures.push(format!("an open outcome reads apart from a ghost: {:?} vs {:?}", k.map(|a| a.output), g.map(|a| a.output))),
    }
    assert_none(failures);
}

/// A sealed project's Hive and worker, and straddlers in a project and
/// outside any, make no workspace routine; a straddler outside projects
/// proposes none. What they do not see still reads as missing.
#[test]
fn sealed_and_straddling_threads_never_make_a_workspace_routine() {
    let mut s = walls();
    let secrets = vec!["Clause".to_owned()];
    let mut failures = Vec::new();
    let create = [Verb::Create(workspace())];
    for (who, by) in [
        ("sealed project's Hive", s.sealed_hive.clone()),
        ("sealed project's worker", s.sealed_worker.clone()),
        ("straddler in a project", s.straddler.clone()),
        ("straddler outside projects", s.loose_straddler.clone()),
    ] {
        refused_all(&mut s.w, &mut failures, who, &by, &create, "a plain turn", &plain(), Want::NotAllowed, &secrets);
    }
    let loose = s.loose_straddler.clone();
    refused_all(&mut s.w, &mut failures, "straddler outside projects", &loose, &[Verb::Propose(workspace())], "a plain turn", &plain(), Want::NotAllowed, &secrets);
    // Unseen rows still read as missing ones — under the symmetric wall
    // (#12197 L3), resources for everywhere do not cover sealed work and
    // read word for word as missing too.
    for (who, by) in [("sealed project's Hive", s.sealed_hive.clone()), ("sealed project's worker", s.sealed_worker.clone())] {
        read_alike(
            &mut s.w,
            &mut failures,
            who,
            &by,
            &create,
            &[
                unseen("turning in an open project's thread", &s.worker, GHOST_THREAD, RowKind::Thread, turn_thread),
                unseen("running as an open project's Hive", &s.hive_role, GHOST_ROLE, RowKind::Role, turn_role),
                unseen("reading Rival's connection", &s.rival_reader, GHOST_CONNECTION, RowKind::Connection, reads),
                unseen("its threads at Rival's place", &s.rival_place, GHOST_PLACE, RowKind::Place, at_place),
                unseen("reading a connection for everywhere", &s.open_reader, GHOST_CONNECTION, RowKind::Connection, reads),
                unseen("its threads at a place for everywhere", &s.open_place, GHOST_PLACE, RowKind::Place, at_place),
            ],
        );
    }
    for (who, by) in [("straddler in a project", s.straddler.clone()), ("straddler outside projects", s.loose_straddler.clone())] {
        let verbs: Vec<Verb> = if who.ends_with("outside projects") { vec![Verb::Propose(workspace()), Verb::Create(workspace())] } else { create.to_vec() };
        read_alike(
            &mut s.w,
            &mut failures,
            who,
            &by,
            &verbs,
            &[
                unseen("turning in a sealed thread", &s.sealed, GHOST_THREAD, RowKind::Thread, turn_thread),
                unseen("turning in an open project's thread", &s.worker, GHOST_THREAD, RowKind::Thread, turn_thread),
                unseen("its threads at Rival's place", &s.rival_place, GHOST_PLACE, RowKind::Place, at_place),
                unseen("reading a connection for everywhere", &s.open_reader, GHOST_CONNECTION, RowKind::Connection, reads),
                unseen("its threads at a place for everywhere", &s.open_place, GHOST_PLACE, RowKind::Place, at_place),
            ],
        );
    }
    assert_none(failures);
}

/// A connection or place the thread sees but that does not reach the
/// routine scope's work is refused, naming neither: a place kept for an
/// open project, in a workspace routine; one for everywhere (which never
/// reaches into a sealed compartment), in a sealed project's routine; one
/// kept for Client B, in Client A's routine, though both sit in one
/// compartment. Nothing is asked or made. Before, each was taken.
#[test]
fn a_resource_that_does_not_reach_the_routines_scope_is_refused() {
    let mut s = walls();
    let mut failures = Vec::new();
    let both = [Verb::Propose(workspace()), Verb::Create(workspace())];
    let home = s.w.thread(None, "Errands");
    let launch_only = vec!["Launch inbox".to_owned(), "Launch box".to_owned(), s.launch.to_string()];
    refused_all(&mut s.w, &mut failures, "home", &home, &both, "its threads at a place kept for an open project", &at_place(s.launch_place.as_str()), Want::Invalid, &launch_only);

    let sealed_hive = s.sealed_hive.clone();
    let scope = project_scope(&s.client_a);
    let verbs = [Verb::Propose(scope.clone()), Verb::Create(scope.clone()), Verb::Update(s.vault_routine.clone())];
    // Under the symmetric wall (#12197 L3), a sealed thread does not see
    // resources for everywhere (they read word for word as missing).
    read_alike(
        &mut s.w,
        &mut failures,
        "sealed Hive",
        &sealed_hive,
        &verbs,
        &[unseen("its threads at a place for everywhere", &s.open_place, GHOST_PLACE, RowKind::Place, at_place)],
    );
    // A routine keeps what it does: a filing routine to change.
    let filing: RoutineId = made(&s.w.ok(
        s.w.member(),
        command("routine.create", json!({ "scope": scope, "name": "Vault filing", "when": { "kind": "manual" }, "reads": { "connection": s.sealed_reader, "what": "inbox" }, "does": { "kind": "file" } })),
    ));
    let verbs = [Verb::Propose(scope.clone()), Verb::Create(scope.clone()), Verb::Update(filing.clone())];
    read_alike(
        &mut s.w,
        &mut failures,
        "sealed Hive",
        &sealed_hive,
        &verbs,
        &[unseen("reading a connection for everywhere", &s.open_reader, GHOST_CONNECTION, RowKind::Connection, reads)],
    );

    // Client B's Hive, making Client A's routine with Client B's own.
    let client_b_hive = s.client_b_hive.clone();
    let client_b = vec!["Client B inbox".to_owned(), "Client B box".to_owned(), s.client_b.to_string()];
    refused_all(&mut s.w, &mut failures, "Client B's Hive", &client_b_hive, &[Verb::Create(scope.clone())], "reading a connection kept for Client B", &reads(s.client_b_reader.as_str()), Want::Invalid, &client_b);
    refused_all(&mut s.w, &mut failures, "Client B's Hive", &client_b_hive, &[Verb::Create(scope.clone())], "its threads at a place kept for Client B", &at_place(s.client_b_place.as_str()), Want::Invalid, &client_b);
    assert_none(failures);
}

/// What a proposal names is checked again on the member's yes: an open
/// project sealed in between (its outcome, thread, helper and role now
/// behind a wall), or a connection or place for everywhere narrowed to
/// that project, makes nothing; nor does a proposer moved into a sealed
/// project. Before, each yes made the routine.
#[test]
fn a_yes_to_a_proposal_checks_the_walls_again() {
    let mut s = walls();
    let home = s.w.thread(None, "Setting up");
    let stay_reader = connection(&mut s.w, None, "Steady inbox");
    let toctou_reader = connection(&mut s.w, None, "Morning inbox");
    let toctou_place = place(&mut s.w, None, "Morning box");
    let worker = s.worker.to_string();
    let helper = s.open_helper.to_string();
    let role = s.hive_role.to_string();
    let cases: Vec<(&str, Value, Want)> = vec![
        ("filing under the outcome", files_under(stay_reader.as_str(), s.open_outcome.as_str()), Want::Invalid),
        ("turning in the project's thread", turn_thread(&worker), Want::Invalid),
        ("its runs going to the project's helper", to_thread(&helper), Want::Invalid),
        ("a failed script waking the project's helper", wakes_thread(&helper), Want::Invalid),
        ("running as the project's Hive", turn_role(&role), Want::Invalid),
        ("a failed script waking as the project's Hive", wakes_role(&role), Want::Invalid),
        ("reading a connection narrowed to the project", reads(toctou_reader.as_str()), Want::Invalid),
        ("its threads at a place narrowed to the project", at_place(toctou_place.as_str()), Want::Invalid),
    ];
    let mut asks = Vec::new();
    for (n, (what, fields, want)) in cases.into_iter().enumerate() {
        let applied = s.w.ok(World::agent(&home), Verb::Propose(workspace()).send(&format!("Proposal {n}"), &fields));
        asks.push((what, raised(&applied), want));
    }
    // The proposer moved behind a wall.
    let mover = s.w.thread(None, "Moving out");
    let applied = s.w.ok(World::agent(&mover), Verb::Propose(workspace()).send("Mover's proposal", &plain()));
    asks.push(("its proposer moved into a sealed project", raised(&applied), Want::NotAllowed));

    // Now the walls move.
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");
    for target in [ReachTarget::Connection { connection: toctou_reader.clone() }, ReachTarget::Place { place: toctou_place.clone() }] {
        s.w.ok(s.w.member(), Command::ReachSet(ReachSet { inherit: false, target, reach: Some(only(&s.launch)), force: true }));
    }
    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: mover.clone(), project: Some(s.client_a.clone()) }));

    let mut failures = Vec::new();
    for (what, ask, want) in asks {
        let before = s.w.store.all::<Routine>().unwrap().len();
        match s.w.send(s.w.member(), yes(&ask)) {
            Err(refused) if want.holds(&refused) => {}
            Err(other) => failures.push(format!("{what}: refused, but not as {want:?}: {other} ({other:?})")),
            Ok(applied) => failures.push(format!("{what}: the yes went through: {:?}", applied.output)),
        }
        if s.w.store.all::<Routine>().unwrap().len() != before {
            failures.push(format!("{what}: a routine was made"));
        }
    }
    assert_none(failures);
}

/// What stays as it was: a plain thread outside projects, the owner's
/// assistant and an open project's helper outside projects propose and
/// make workspace routines with open rows; a sealed project's Hive
/// proposes, makes and changes its own project's routine with its own
/// project's rows and its compartment's; an open yes still makes the
/// routine; and the member, never guarded, makes a workspace routine
/// turning in a sealed root's helper.
#[test]
fn routines_on_their_own_side_of_every_wall_go_through() {
    let mut s = walls();
    let mut refused = Vec::new();
    let home = s.w.thread(None, "Errands");
    let reader = s.open_reader.to_string();
    let open_place = s.open_place.to_string();
    let both = [Verb::Propose(workspace()), Verb::Create(workspace())];
    for (who, by) in [("home", home.clone()), ("open project's helper", s.open_helper.clone())] {
        for verb in &both {
            for (what, fields) in [
                ("a plain turn", plain()),
                ("turning in itself", to_thread(by.as_str())),
                ("reading a connection for everywhere", reads(&reader)),
                ("its threads at a place for everywhere", at_place(&open_place)),
                ("filing under an open outcome", files_under(&reader, s.open_outcome.as_str())),
            ] {
                accepted(&mut s.w, &mut refused, who, &World::agent(&by), verb, what, &fields);
            }
        }
    }
    let assistant = s.assistant.clone();
    accepted(&mut s.w, &mut refused, "owner's assistant", &World::agent(&assistant), &Verb::Propose(workspace()), "turning in itself", &to_thread(assistant.as_str()));

    let hive = s.sealed_hive.clone();
    let scope = project_scope(&s.client_a);
    let filing: RoutineId = made(&s.w.ok(
        s.w.member(),
        command("routine.create", json!({ "scope": scope, "name": "Vault filing", "when": { "kind": "manual" }, "reads": { "connection": s.sealed_reader, "what": "inbox" }, "does": { "kind": "file" } })),
    ));
    let own = json!({ "does": { "kind": "turn", "text": "Sum up", "role": s.sealed_hive_role, "to": { "kind": "thread", "thread": hive } } });
    for (what, fields, routine) in [
        ("its own thread, as its Hive", own, s.vault_routine.clone()),
        ("its threads at its project's place", at_place(s.sealed_place.as_str()), s.vault_routine.clone()),
        ("its threads at its compartment's place", at_place(s.clients_place.as_str()), s.vault_routine.clone()),
        ("reading its project's connection", files_under(s.sealed_reader.as_str(), s.sealed_outcome.as_str()), filing.clone()),
        ("reading its compartment's connection", reads(s.clients_reader.as_str()), filing.clone()),
    ] {
        for verb in [Verb::Propose(scope.clone()), Verb::Create(scope.clone()), Verb::Update(routine)] {
            accepted(&mut s.w, &mut refused, "sealed Hive", &World::agent(&hive), &verb, what, &fields);
        }
    }

    // An open proposal, answered yes: made.
    let applied = s.w.ok(World::agent(&home), Verb::Propose(workspace()).send("Morning sweep", &files_under(&reader, s.open_outcome.as_str())));
    let ask = raised(&applied);
    s.w.ok(s.w.member(), yes(&ask));
    assert!(s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Morning sweep" && r.proposed_in.as_ref() == Some(&home)), "the yes made it");

    // The member.
    let member = s.w.member();
    let helper = s.sealed_root_helper.to_string();
    for (what, fields) in [("its runs going to a sealed root's helper", to_thread(&helper)), ("turning in a sealed thread", turn_thread(s.sealed.as_str()))] {
        accepted(&mut s.w, &mut refused, "member", &member, &Verb::Create(workspace()), what, &fields);
    }
    assert!(refused.is_empty(), "{} routine(s) on their own side of every wall were refused:\n  {}", refused.len(), refused.join("\n  "));
}

/// `#9874` L3, P2-3: a workspace routine is open work, and a connection
/// of open work it reads need not reach everywhere outside projects. A
/// Home thread and the owner's assistant propose (and the member says yes
/// to) a workspace routine reading a connection kept for the iMessage
/// line, for the owner's assistant alone, or for an open project; a Home
/// thread makes one too. Each is taken, as before the wall.
#[test]
fn a_workspace_routine_reads_connections_of_open_lines_threads_and_projects() {
    let mut s = walls();
    let home = s.w.thread(None, "Errands");
    let assistant = s.assistant.clone();
    let readers = [
        ("a connection for the iMessage line", connection(&mut s.w, Some(by_line("iMessage")), "Texts inbox")),
        ("a connection for the owner's assistant", connection(&mut s.w, Some(by_thread(&assistant)), "Assistant inbox")),
        ("a connection for an open project", s.launch_reader.clone()),
    ];
    let member = s.w.member();
    let mut refused = Vec::new();
    for (who, by) in [("home", home.clone()), ("owner's assistant", assistant.clone())] {
        for (n, (what, reader)) in readers.iter().enumerate() {
            let name = format!("Inbox sweep {who} {n}");
            let ask = match s.w.send(World::agent(&by), Verb::Propose(workspace()).send(&name, &reads(reader.as_str()))) {
                Ok(applied) => raised(&applied),
                Err(e) => {
                    refused.push(format!("{who}: routine.propose — {what}: {e} ({e:?})"));
                    continue;
                }
            };
            if let Err(e) = s.w.send(member.clone(), yes(&ask)) {
                refused.push(format!("{who}: the member's yes — {what}: {e} ({e:?})"));
                continue;
            }
            if !s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == name && r.scope == Scope::Workspace) {
                refused.push(format!("{who}: the member's yes — {what}: no routine made"));
            }
        }
    }
    for (what, reader) in &readers {
        accepted(&mut s.w, &mut refused, "home", &World::agent(&home), &Verb::Create(workspace()), what, &reads(reader.as_str()));
    }
    assert!(refused.is_empty(), "{} open workspace routine(s) were refused:\n  {}", refused.len(), refused.join("\n  "));
}

/// `#9874` L3, P2-3, the other side: a workspace routine never reads a
/// connection kept for sealed work. Proposed over connections for
/// everywhere, then narrowed before the member's yes to a line kept for a
/// sealed project, to a sealed root's helper, or to an open project and a
/// sealed one together, the yes makes nothing, refused as invalid in words
/// naming no sealed row, line or project. And a sealed project's routine
/// still never reads a connection of open work (the iMessage line's),
/// while one kept for its own project or compartment is still made on yes.
#[test]
fn a_workspace_routine_never_reads_a_connection_kept_for_sealed_work() {
    let mut s = walls();
    line(&mut s.w, "vault-line", only(&s.client_a));
    let home = s.w.thread(None, "Setting up");
    let on_line = connection(&mut s.w, None, "Line inbox");
    let on_helper = connection(&mut s.w, None, "Helper inbox");
    let shared = connection(&mut s.w, None, "Shared launch inbox");
    let cases = [
        ("a connection narrowed to a sealed line", &on_line, by_line("vault-line")),
        ("a connection narrowed to a sealed root's helper", &on_helper, by_thread(&s.sealed_root_helper)),
        (
            "a connection narrowed to an open project and a sealed one",
            &shared,
            Reach { projects: ProjectReach::Only { projects: vec![s.launch.clone(), s.client_a.clone()] }, ..nowhere() },
        ),
    ];
    let mut asks = Vec::new();
    for (n, (what, reader, _)) in cases.iter().enumerate() {
        let applied = s.w.ok(World::agent(&home), Verb::Propose(workspace()).send(&format!("Inbox sweep {n}"), &reads(reader.as_str())));
        asks.push((*what, raised(&applied)));
    }
    for (_, reader, reach) in &cases {
        narrow(&mut s.w, ReachTarget::Connection { connection: (*reader).clone() }, reach.clone());
    }
    let secrets = [
        "vault-line".to_owned(),
        "Clause".to_owned(),
        "Client A".to_owned(),
        "Clients".to_owned(),
        s.client_a.to_string(),
        s.sealed_root_helper.to_string(),
        s.sealed.to_string(),
    ];
    let mut failures = Vec::new();
    for (what, ask) in asks {
        let before = s.w.store.all::<Routine>().unwrap().len();
        match s.w.send(s.w.member(), yes(&ask)) {
            Err(refused @ Rejected::Invalid { .. }) => {
                let words = format!("{refused} {refused:?}");
                for secret in &secrets {
                    if words.contains(secret.as_str()) {
                        failures.push(format!("{what}: says `{secret}` back: {refused}"));
                    }
                }
            }
            Err(other) => failures.push(format!("{what}: refused, but not as Invalid: {other} ({other:?})")),
            Ok(applied) => failures.push(format!("{what}: the yes went through: {:?}", applied.output)),
        }
        if s.w.store.all::<Routine>().unwrap().len() != before {
            failures.push(format!("{what}: a routine was made"));
        }
    }

    // A sealed project's routine: a connection of open work is unseen by the
    // sealed Hive under the symmetric wall (#12197 L3, reading word for word
    // as missing); its own project's and compartment's are made on yes.
    let hive = s.sealed_hive.clone();
    let scope = project_scope(&s.client_a);
    let texts = connection(&mut s.w, Some(by_line("iMessage")), "Texts inbox");
    let verbs = [Verb::Propose(scope.clone()), Verb::Create(scope.clone())];
    read_alike(
        &mut s.w,
        &mut failures,
        "sealed Hive",
        &hive,
        &verbs,
        &[
            unseen("reading a connection for the iMessage line", &texts, GHOST_CONNECTION, RowKind::Connection, reads),
            unseen("reading a connection for everywhere", &s.open_reader, GHOST_CONNECTION, RowKind::Connection, reads),
        ],
    );
    for (n, (what, reader)) in [("its project's connection", s.sealed_reader.clone()), ("its compartment's connection", s.clients_reader.clone())].into_iter().enumerate() {
        let name = format!("Vault inbox sweep {n}");
        let applied = s.w.ok(World::agent(&hive), Verb::Propose(scope.clone()).send(&name, &reads(reader.as_str())));
        match s.w.send(s.w.member(), yes(&raised(&applied))) {
            Ok(_) if s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == name) => {}
            Ok(applied) => failures.push(format!("sealed Hive reading {what}: the yes made nothing: {:?}", applied.output)),
            Err(e) => failures.push(format!("sealed Hive reading {what}: the yes was refused: {e} ({e:?})")),
        }
    }
    assert_none(failures);
}

/// `#9874` L3: a project's routine whose runs go to a task is checked on
/// the member's yes against the task's own thread. A task of an open
/// project owed by its discussion, proposed by the project's Hive, then
/// its discussion moved into a sealed project before the yes: refused as
/// invalid, naming neither the thread, the task nor the sealed project.
/// (A discussion with the project's Hive owes it: moved, it is the
/// sealed project's discussion, its task still the open project's.)
/// A task whose thread stays open is still made.
#[test]
fn a_yes_refuses_a_task_whose_thread_is_across_a_wall() {
    let mut s = walls();
    let launch_hive = s.w.hive(&s.launch);
    let any_outcome = s.open_outcome.clone();
    let owed = |w: &mut World, launch: &ProjectId, title: &str| -> (ThreadId, ItemId) {
        let owner = w.discussion(launch, &format!("{title} desk"));
        let mut file = item_under(&any_outcome, title);
        file.outcome = None;
        file.project = Some(launch.clone());
        file.thread = Some(owner.clone());
        (owner, w.file(w.member(), file).0)
    };
    let launch = s.launch.clone();
    let (moving, moving_task) = owed(&mut s.w, &launch, "Print quotes");
    let (_, steady_task) = owed(&mut s.w, &launch, "Paper stock");
    let to_task = |item: &ItemId| json!({ "does": { "kind": "turn", "text": "Sum up", "to": { "kind": "task", "item": item } } });
    let scope = project_scope(&launch);
    let moving_ask = raised(&s.w.ok(World::agent(&launch_hive), Verb::Propose(scope.clone()).send("Quote chaser", &to_task(&moving_task))));
    let steady_ask = raised(&s.w.ok(World::agent(&launch_hive), Verb::Propose(scope.clone()).send("Stock chaser", &to_task(&steady_task))));

    s.w.ok(s.w.member(), Command::ThreadMove(ThreadMove { thread: moving.clone(), project: Some(s.client_a.clone()) }));

    let before = s.w.store.all::<Routine>().unwrap().len();
    match s.w.send(s.w.member(), yes(&moving_ask)) {
        Err(refused @ Rejected::Invalid { .. }) => {
            let words = format!("{refused} {refused:?}");
            for secret in ["Print quotes", "Clause", "Client A", moving.as_str(), moving_task.as_str(), s.client_a.as_str()] {
                assert!(!words.contains(secret), "the task's yes says `{secret}` back: {refused}");
            }
        }
        other => panic!("a task whose thread is across a wall is not refused as invalid: {:?}", other.map(|a| a.output)),
    }
    assert_eq!(s.w.store.all::<Routine>().unwrap().len(), before, "nothing is made");

    s.w.ok(s.w.member(), yes(&steady_ask));
    assert!(s.w.store.all::<Routine>().unwrap().iter().any(|r| r.name == "Stock chaser"), "a task whose thread stays open is made");
}

/// `#9874` L3: a change from a thread is weighed with every field it
/// keeps. The member makes workspace routines over open rows (a place, an
/// open project's outcome and Hive role) and, as only he may, over a
/// connection kept for a sealed compartment (a reach narrowed under a
/// routine reading it is refused since `#12146` P2-2); then the place is
/// narrowed to a sealed project, and the open project is sealed. A Home
/// thread renaming each,
/// naming nothing else, is refused as invalid in words naming no sealed
/// row, and nothing is asked; renaming one over open rows is still asked.
#[test]
fn a_change_keeping_a_field_behind_a_wall_is_refused() {
    let mut s = walls();
    let home = s.w.thread(None, "Errands");
    let clients = s.w.store.find::<Project>(s.client_a.as_str()).unwrap().and_then(|p| p.compartment).expect("Client A's compartment");
    let reader = connection(&mut s.w, Some(compartment(&clients)), "Morning inbox");
    let room = place(&mut s.w, None, "Morning box");
    let steady = s.open_reader.to_string();
    let member = s.w.member();
    let routine = |w: &mut World, name: &str, fields: Value| -> RoutineId { made(&w.ok(member.clone(), Verb::Create(workspace()).send(name, &fields))) };
    let cases = [
        ("keeping a connection kept for a sealed compartment", routine(&mut s.w, "Morning filing", reads(reader.as_str()))),
        ("keeping a place narrowed to a sealed project", routine(&mut s.w, "Morning turn", at_place(room.as_str()))),
        ("keeping an outcome of a project since sealed", routine(&mut s.w, "Print filing", files_under(&steady, s.open_outcome.as_str()))),
        ("keeping a role of a project since sealed", routine(&mut s.w, "Print turn", turn_role(s.hive_role.as_str()))),
    ];
    let control = routine(&mut s.w, "Steady filing", reads(&steady));

    narrow(&mut s.w, ReachTarget::Place { place: room.clone() }, only(&s.client_a));
    seal(&mut s.w, &[&s.launch.clone()], "Launch vault");

    let secrets = vec![
        "Morning inbox".to_owned(),
        "Morning box".to_owned(),
        "Spring launch".to_owned(),
        "Launch vault".to_owned(),
        "Clients".to_owned(),
        "Client A".to_owned(),
        reader.to_string(),
        room.to_string(),
        s.open_outcome.to_string(),
        s.hive_role.to_string(),
        s.launch.to_string(),
        s.client_a.to_string(),
    ];
    let mut failures = Vec::new();
    for (n, (what, routine)) in cases.into_iter().enumerate() {
        refused_all(&mut s.w, &mut failures, "home", &home, &[Verb::Update(routine)], what, &json!({ "name": format!("Renamed {n}") }), Want::Invalid, &secrets);
    }
    let mut refused = Vec::new();
    accepted(&mut s.w, &mut refused, "home", &World::agent(&home), &Verb::Update(control), "renaming one over open rows", &json!({ "name": "Renamed steady" }));
    failures.extend(refused);
    assert_none(failures);
}
