//! An ask's event sets off only a routine whose own work sees the whole
//! ask, what its parts and merged drafts name included (`#14557` P2-4,
//! `#11459` P2-1).
//!
//! `whose_row` places an ask by its project, its thread, its item and the
//! thread that raised it. A sign-in the record raises when a sealed
//! compartment's account needs signing in again
//! (`account::raise_connect_ask`) names none of them, so it was placed as
//! outside every project, which every routine may see: an `on: ask.raised`
//! routine of open work, or of another sealed compartment, was set off,
//! and the hub handed it the ask's title and the event's detail, both
//! naming the sealed account. The same held for a member's sign-in, a
//! setting an open thread asked to change that names a project sealed
//! since, and a draft that closes a sealed item once sent, on every event
//! about the ask (`ask.raised`, `ask.withdrawn`, `ask.answered`, ...).
//!
//! The record's gate (`routine::event_in_reach`, for an ask
//! `routine::ask_in_reach`) now places an ask by everything it names
//! (`routine::whose_ask`, over `setting::parts_named`, the one extractor
//! `ask_sealed_for` reads too): each merged draft's thread and item, each
//! item a draft closes once sent, each project and thread a setting names,
//! so sides on two walls are kept apart. And every resource its setting
//! and sign-in parts name (an account, a place, a connection, a Git
//! account, a line) must be one the routine's work is told of
//! (`setting::reach_seen`), both ways across a sealed wall: one kept for a
//! sealed compartment sets off only a routine whose work it covers, and
//! one open work may use sets off no sealed compartment's routine, wherever
//! the ask is placed. A sign-in's account or connection that is gone (the
//! account removed before its sign-in's `ask.withdrawn`) fails closed: the
//! ask sets off no routine at all. A setting's resource that is gone is no
//! wall. A refused routine reads it as no event at all, so the hub's
//! payload never reaches it.
//!
//! An ask naming any side (its project, its thread, its item, the thread
//! that raised it, a merged draft's, a project or thread its setting names)
//! is placed by those sides first: an open thread's ask, or one on an item
//! in no project owed by nobody, never sets off a sealed compartment's
//! routine, even once a resource it names is kept for that compartment.
//! One naming no side is the workspace's open work, setting off the open
//! routines alone (`Whose::Outside`, never a sealed compartment's), unless
//! a resource it names is kept for a sealed compartment: then it is placed
//! by that resource alone (the record's own sign-in for a sealed account).
//!
//! What a routine is set off by, its own run sees, and so does a thread of
//! its work (`Viewer::sees_ask`, read by every command that names an ask by
//! its id): a member's ask on a sealed helper's item, and a sign-in placed
//! by a sealed resource alone, are seen by the sealed compartment's work
//! the resource covers, never by open work, another compartment's, or a
//! straddler. Before, sight read every ask in no project raised by no
//! thread as the workspace's, so the sealed routine set off by such an ask
//! could not then name it. An ask whose item is gone, in no project, is
//! seen and set off by nobody but the member.
//!
//! `itm_01M9W24W9GYTPB13V9RZKCKW3Q`; `itm_01M9ZYHZ8NNRKSF1R73Y8ETNDE`
//! (`waves/active #20129`).
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_ask_routine_reach::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Seals `projects` in one new sealed compartment named `name`.
fn seal(w: &mut World, projects: &[&ProjectId], name: &str) -> CompartmentId {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: name.into(), sealed: true })));
    for project in projects {
        w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: (*project).clone(), compartment: Some(vault.clone()) }));
    }
    vault
}

/// An account kept for `reach`.
fn account_kept(w: &mut World, name: &str, reach: Reach) {
    w.account(name);
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: name.into() }, reach: Some(reach), force: true, inherit: false }));
}

fn reach_compartment(compartment: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::nowhere() }
}

/// An open project (Spring launch), and two sealed ones in sibling
/// compartments (Client A in Clients, Client B in Others), with an account
/// kept for Clients and one kept for everywhere; a thread of Spring launch,
/// one of Client A, and a straddler (a Spring launch helper under a Client
/// A thread, made before the walls went up).
struct Walls {
    w: World,
    launch: ProjectId,
    client_a: ProjectId,
    client_b: ProjectId,
    clients: CompartmentId,
    others: CompartmentId,
    launch_worker: ThreadId,
    client_worker: ThreadId,
    straddler: ThreadId,
}

const SEALED_KEY: &str = "Client A key";
const SHARED_KEY: &str = "Shared key";

fn walls() -> Walls {
    walls_in(World::new())
}

fn walls_in(mut w: World) -> Walls {
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    let launch_worker = w.thread(Some(&launch), "Print the flyers");
    let client_worker = w.thread(Some(&client_a), "Review clause 9");
    let straddler = helper_of(&mut w, &client_worker, Some(&launch), "Spring launch, from Client A");
    let clients = seal(&mut w, &[&client_a], "Clients");
    let others = seal(&mut w, &[&client_b], "Others");
    account_kept(&mut w, SEALED_KEY, reach_compartment(&clients));
    account_kept(&mut w, SHARED_KEY, Reach::everywhere());
    Walls { w, launch, client_a, client_b, clients, others, launch_worker, client_worker, straddler }
}

/// A helper of `root`, started by the member, in `project` or outside any.
fn helper_of(w: &mut World, root: &ThreadId, project: Option<&ProjectId>, title: &str) -> ThreadId {
    let mut create = new_thread(project, title);
    create.parent = Some(ThreadParent { thread: root.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(w.member(), Command::ThreadCreate(create)))
}

/// Where a routine is: the workspace's, or a project's.
#[derive(Clone, Copy)]
enum At<'a> {
    Workspace,
    Project(&'a ProjectId, &'static str),
}

impl At<'_> {
    fn scope(&self) -> Scope {
        match self {
            At::Workspace => Scope::Workspace,
            At::Project(project, _) => Scope::Project { project: (*project).clone() },
        }
    }

    fn name(&self) -> &'static str {
        match self {
            At::Workspace => "the workspace",
            At::Project(_, name) => name,
        }
    }
}

/// A fresh routine at `at`, on `event`.
fn on_event(w: &mut World, at: At, event: &str, label: &str) -> RoutineId {
    let when = RoutineWhen::On { event: event.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let name = format!("{} on {event}: {label}", at.name());
    let create = RoutineCreate { id: None, scope: at.scope(), name, note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    made(&w.ok(w.member(), Command::RoutineCreate(create)))
}

/// The hub setting `routine` off by event `seq`, with a payload naming
/// `secret` as the hub's `parts_of` would (the ask's title and detail).
fn set_off(w: &mut World, routine: &RoutineId, event: &str, seq: u64, secret: &str) -> Result<Applied, Rejected> {
    let payload = serde_json::json!({ "event": event, "seq": seq, "title": format!("Sign in to `{secret}` again"), "detail": { "account": secret } }).to_string();
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine: routine.clone(),
        event: event.into(),
        payload: Some(payload),
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// Every routine at `runs` is set off by event `seq`; every one at
/// `refused` reads it as no event at all (`event_in_reach`), never some
/// other refusal, and is given nothing of it: no run, no payload kept.
fn check(w: &mut World, what: &str, event: &str, seq: u64, secret: &str, runs: &[At], refused: &[At]) {
    for at in runs {
        let routine = on_event(w, *at, event, what);
        let ran = set_off(w, &routine, event, seq, secret).unwrap_or_else(|e| panic!("{what}: {}'s routine is set off: {e:?}", at.name()));
        assert!(matches!(ran.output, Output::Created { .. }), "{what}: {}'s routine runs: {:?}", at.name(), ran.output);
    }
    for at in refused {
        let routine = on_event(w, *at, event, what);
        let result = set_off(w, &routine, event, seq, secret);
        let expected = format!("no event {seq} is in the record");
        assert!(
            matches!(&result, Err(Rejected::Invalid { reason }) if *reason == expected),
            "{what}: {}'s routine must read event {seq} as none, got {result:?}",
            at.name()
        );
        let row = w.store.find::<Routine>(routine.as_str()).unwrap().expect("the routine is there");
        assert!(row.running.is_none() && row.pending.is_none() && row.last_started.is_none(), "{what}: {}'s routine was given nothing", at.name());
        let kept = serde_json::to_string(&row).unwrap();
        assert!(!kept.contains(secret), "{what}: {}'s routine keeps `{secret}`:\n{kept}", at.name());
    }
}

/// The seq of the one event of `kind` about `ask` in `applied`.
fn seq_of(applied: &Applied, kind: EventKind, ask: &AskId) -> u64 {
    let found: Vec<&Event> = applied.events.iter().filter(|e| e.kind == kind && e.row.kind == RowKind::Ask && e.row.id == ask.as_str()).collect();
    assert_eq!(found.len(), 1, "one {kind:?} about {ask}: {:?}", applied.events);
    found[0].seq
}

fn raised_id(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

/// The open sign-in naming `account`.
fn sign_in_for(w: &World, account: &str) -> Ask {
    w.store
        .all::<Ask>()
        .unwrap()
        .into_iter()
        .find(|ask| ask.state == AskState::Open && ask.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(name), .. } if name == account)))
        .expect("an open sign-in")
}

/// The hub learns `account` needs signing in again: the record raises its
/// sign-in (`account::raise_connect_ask`). Returns the ask and the seq of
/// its `ask.raised`.
fn record_sign_in(w: &mut World, account: &str) -> (AskId, u64) {
    let applied = w.hub(Command::HubAccountLearned(AccountLearned { account: account.into(), learned: Learned::SignIn { cause: "token expired".into() } })).unwrap();
    let ask = sign_in_for(w, account);
    assert_eq!((&ask.project, &ask.thread, &ask.item), (&None, &None, &None), "the premise: the record's sign-in is in no project, on no thread or item");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask.id);
    let raised = applied.events.iter().find(|e| e.seq == seq).unwrap();
    assert_eq!(raised.detail["account"], account, "the premise: its detail names the account");
    (ask.id, seq)
}

fn connect_part(account: &str) -> NewPart {
    NewPart { id: None, spec: PartSpec::Connect { connection: None, account: Some(account.into()), integration_id: None, integration_profile: None }, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }
}

fn raise(item: Option<&ItemId>, title: &str, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
        deliverables: Vec::new(),
        retention_sources: Default::default(),
        kept_media: Vec::new(),
        project: None,
        id: None,
        item: item.cloned(),
        thread: None,
        to: None,
        title: title.into(),
        attachments: Vec::new(),
        blocking: false,
        gate: None,
        gates: Vec::new(),
        parts,
        together: false,
        brief: pill_proto::ask::Brief { context: "The nightly sync needs a fresh sign-in before tonight's run.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// An item in `project`, filed by the member.
fn item_in(w: &mut World, project: &ProjectId, title: &str) -> ItemId {
    let outcome = w.outcome(project, &format!("{title} outcome"));
    let member = w.member();
    w.file(member, item_under(&outcome, title)).0
}

/// The record's sign-in for a sealed compartment's account sets off no
/// routine outside that compartment: not the workspace's, not an open
/// project's, not a sibling sealed compartment's. The compartment's own
/// routine, whose work the account reaches, is set off. Withdrawn, the
/// same holds for `ask.withdrawn`.
#[test]
fn the_records_sign_in_for_a_sealed_account_sets_off_no_routine_across_the_wall() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let (ask, seq) = record_sign_in(&mut w, SEALED_KEY);
    let inside = [At::Project(&client_a, "Client A")];
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    check(&mut w, "the record's sealed sign-in raised", "ask.raised", seq, SEALED_KEY, &inside, &outside);

    // Withdrawn by the member: the same ask, the same wall.
    let withdrawn = w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
    let seq = seq_of(&withdrawn, EventKind::AskWithdrawn, &ask);
    check(&mut w, "the record's sealed sign-in withdrawn", "ask.withdrawn", seq, SEALED_KEY, &inside, &outside);
}

/// The record's sign-in for an account kept everywhere is outside every
/// project and names an account open work may use: it sets off the open
/// routines (the workspace's, an open project's), never a sealed
/// compartment's, whose work is told only of what covers it
/// (`setting::reach_seen`).
#[test]
fn the_records_sign_in_for_an_open_account_still_sets_off_open_routines() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let (_, seq) = record_sign_in(&mut w, SHARED_KEY);
    check(
        &mut w,
        "the record's open sign-in",
        "ask.raised",
        seq,
        SHARED_KEY,
        &[At::Workspace, At::Project(&launch, "Spring launch")],
        &[At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")],
    );
}

/// A member's sign-in naming the sealed account: in no project, it sets
/// off the compartment's routine alone; on an open project's item, no
/// routine at all (not that project's, which the account does not reach,
/// nor the compartment's, whose work the ask is not); on the sealed
/// project's own item, that project's routine alone, and its answer the
/// same.
#[test]
fn a_members_sign_in_naming_a_sealed_account_is_seen_inside_its_compartment_alone() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let every = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")];

    let applied = w.ok(w.member(), raise(None, "Sign in to the client key", vec![connect_part(SEALED_KEY)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    check(&mut w, "the member's sealed sign-in in no project", "ask.raised", seq, SEALED_KEY, &[At::Project(&client_a, "Client A")], &outside);

    let print = item_in(&mut w, &launch, "Print the flyers");
    let applied = w.ok(w.member(), raise(Some(&print), "Sign in to the client key", vec![connect_part(SEALED_KEY)]));
    let ask = raised_id(&applied);
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&launch), "the premise: on the open project's item");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    check(&mut w, "the member's sealed sign-in on an open item", "ask.raised", seq, SEALED_KEY, &[], &every);

    let clause = item_in(&mut w, &client_a, "Number clause 9");
    let applied = w.ok(w.member(), raise(Some(&clause), "Sign in to the client key", vec![connect_part(SEALED_KEY)]));
    let ask = raised_id(&applied);
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&client_a), "the premise: on the sealed project's item");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    check(&mut w, "the member's sealed sign-in on its own item", "ask.raised", seq, SEALED_KEY, &[At::Project(&client_a, "Client A")], &outside);

    let answered = w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), ask: ask.clone(), part: "p1".into(), value: AnswerValue::Given { kept: None, secret: None, saved: None, fresh: false, how_kept: None, replace: false, kept_for: None }, through: "the app".into(), note: String::new(), expect_rev: None, kept_files: Vec::new() }),
    );
    let seq = seq_of(&answered, EventKind::AskAnswered, &ask);
    check(&mut w, "the member's sealed sign-in answered", "ask.answered", seq, SEALED_KEY, &[At::Project(&client_a, "Client A")], &outside);
}

/// An open project's thread asks to change a setting naming another open
/// project: open work across both, the workspace's alone. Once that
/// project is sealed while the ask is open, the ask sits on two walls and
/// sets off no routine at all: not the workspace's, nor either project's.
#[test]
fn a_setting_naming_a_project_sealed_since_sets_off_no_routine() {
    let Walls { mut w, launch, client_a, .. } = walls();
    let autumn = w.project("Autumn fair");
    let worker = w.thread(Some(&launch), "The announcement");
    let reach = Reach { projects: ProjectReach::Only { projects: vec![autumn.clone()] }, ..Reach::nowhere() };
    let applied = w.ok(World::agent(&worker), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: SHARED_KEY.into() }, reach: Some(reach), force: false, inherit: false }));
    let ask = raised_id(&applied);
    let row = w.ask(&ask);
    assert_eq!(row.project.as_ref(), Some(&launch), "the premise: filed under the open project");
    assert!(matches!(&row.parts[0].spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. }), "the premise: {:?}", row.parts[0].spec);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    check(&mut w, "before the wall", "ask.raised", seq, "the autumn fair reach", &[At::Workspace], &[At::Project(&launch, "Spring launch"), At::Project(&client_a, "Client A")]);

    seal(&mut w, &[&autumn], "Autumn's");
    let every = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&autumn, "Autumn fair"), At::Project(&client_a, "Client A")];
    check(&mut w, "a setting naming a project sealed since", "ask.raised", seq, "the autumn fair reach", &[], &every);
}

/// A draft on an open project's item that closes a sealed item once sent
/// (`Draft.then`) sets off no routine: not the open project's, whose item
/// it is on, nor the sealed project's, whose it is not.
#[test]
fn a_draft_closing_a_sealed_item_sets_off_no_routine() {
    let Walls { mut w, launch, client_a, .. } = walls();
    let print = item_in(&mut w, &launch, "Print the flyers");
    let clause = item_in(&mut w, &client_a, "Number clause 9");
    let draft = NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: "Robin".into(), text: "Hi".into(), quoted: String::new(), then: Some(clause.clone()), messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    };
    let applied = w.ok(w.member(), raise(Some(&print), "To send", vec![draft]));
    let ask = raised_id(&applied);
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&launch), "the premise: on the open project's item");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let every = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_a, "Client A")];
    check(&mut w, "a draft closing a sealed item", "ask.raised", seq, clause.as_str(), &[], &every);
}

/// An open project's own ask, naming nothing sealed, still sets off its
/// routine and the workspace's, never a sealed compartment's.
#[test]
fn an_open_projects_own_ask_still_sets_off_its_routines() {
    let Walls { mut w, launch, client_a, .. } = walls();
    let print = item_in(&mut w, &launch, "Print the flyers");
    let applied = w.ok(w.member(), raise(Some(&print), "Sign in to the shared key", vec![connect_part(SHARED_KEY)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    check(&mut w, "an open ask", "ask.raised", seq, "nothing sealed", &[At::Workspace, At::Project(&launch, "Spring launch")], &[At::Project(&client_a, "Client A")]);
}

// ------------------------------------------------------------------ helpers

/// The four routines' places of every test below: the workspace's, an
/// open project's, and the two sibling sealed compartments' projects.
fn every<'a>(launch: &'a ProjectId, client_a: &'a ProjectId, client_b: &'a ProjectId) -> [At<'a>; 4] {
    [At::Workspace, At::Project(launch, "Spring launch"), At::Project(client_a, "Client A"), At::Project(client_b, "Client B")]
}

/// The member keeps `target` for `reach` (`reach.set ... force`).
fn keep(w: &mut World, target: ReachTarget, reach: Reach) {
    w.ok(w.member(), Command::ReachSet(ReachSet { target, reach: Some(reach), force: true, inherit: false }));
}

/// A CLI connection, kept everywhere open.
fn connection(w: &mut World, name: &str) -> ConnectionId {
    let made: ConnectionId = made(&w.ok(w.member(), command("connection.make", json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } }))));
    keep(w, ReachTarget::Connection { connection: made.clone() }, Reach::everywhere());
    made
}

/// A sign-in part naming a connection, by no account.
fn connect_to(connection: &ConnectionId) -> NewPart {
    NewPart { id: None, spec: PartSpec::Connect { connection: Some(connection.clone()), account: None, integration_id: None, integration_profile: None }, required: true, recommended: None, on: None, blocks: Vec::new(), when: None }
}

/// The ask a thread's setting raised, and the seq of its `ask.raised`;
/// the setting must be asked of the member.
fn asked_by(w: &mut World, thread: &ThreadId, setting: Command, what: &str) -> (AskId, u64) {
    let applied = w.ok(World::agent(thread), setting);
    let ask = match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("{what}: the premise: asked of the member, got {other:?}"),
    };
    let row = w.ask(&ask);
    assert!(row.parts.iter().any(|p| matches!(&p.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. })), "{what}: the premise: a setting's part: {:?}", row.parts);
    (ask.clone(), seq_of(&applied, EventKind::AskRaised, &ask))
}

// ------------------------------------------------ P1-1: gone sign-in parts

/// The record's sign-in for a sealed compartment's account, the account
/// then removed (`account::remove_row` removes the row before it withdraws
/// the sign-in): its `ask.withdrawn` sets off no routine at all, the
/// compartment's own included, as a gone account no longer says whose it
/// was. The hub setting a routine off by the earlier `ask.raised` after
/// the removal is refused alike.
#[test]
fn a_sealed_sign_in_whose_account_is_removed_sets_off_no_routine() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let every = every(&launch, &client_a, &client_b);
    let (ask, raised) = record_sign_in(&mut w, SEALED_KEY);
    let removed = w.ok(w.member(), Command::AccountRemove(OnAccount { account: SEALED_KEY.into() }));
    assert!(w.store.find::<Account>(SEALED_KEY).unwrap().is_none(), "the premise: the account is gone");
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its sign-in is withdrawn with it");
    let withdrawn = seq_of(&removed, EventKind::AskWithdrawn, &ask);
    check(&mut w, "withdrawn as its account was removed", "ask.withdrawn", withdrawn, SEALED_KEY, &[], &every);
    check(&mut w, "raised, set off once its account was removed", "ask.raised", raised, SEALED_KEY, &[], &every);
}

/// A member's sign-in naming a sealed compartment's connection by its id
/// sets off only the routine of the compartment it is kept for; the
/// connection removed, its events set off no routine at all.
#[test]
fn a_sign_in_naming_a_sealed_connection_fails_closed_once_it_is_gone() {
    let Walls { mut w, launch, client_a, client_b, clients, .. } = walls();
    let every = every(&launch, &client_a, &client_b);
    let tool = connection(&mut w, "Vault tool");
    keep(&mut w, ReachTarget::Connection { connection: tool.clone() }, reach_compartment(&clients));
    let applied = w.ok(w.member(), raise(None, "Sign in to the vault tool", vec![connect_to(&tool)]));
    let ask = raised_id(&applied);
    let raised = seq_of(&applied, EventKind::AskRaised, &ask);
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    check(&mut w, "a sealed connection's sign-in", "ask.raised", raised, tool.as_str(), &[At::Project(&client_a, "Client A")], &outside);

    let removed = w.ok(w.member(), Command::ConnectionRemove(ConnectionRemove { connection: tool.clone(), then: None }));
    assert!(w.store.find::<Connection>(tool.as_str()).unwrap().is_none(), "the premise: the connection is gone");
    check(&mut w, "a gone connection's sign-in raised", "ask.raised", raised, tool.as_str(), &[], &every);
    // Withdrawn with the connection, or by the member after it.
    let seq = if w.ask(&ask).state == AskState::Withdrawn {
        seq_of(&removed, EventKind::AskWithdrawn, &ask)
    } else {
        let withdrawn = w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
        seq_of(&withdrawn, EventKind::AskWithdrawn, &ask)
    };
    check(&mut w, "a gone connection's sign-in withdrawn", "ask.withdrawn", seq, tool.as_str(), &[], &every);
}

/// A setting's resource that is gone is no wall: an open thread's ask to
/// change the shared key's reach still sets off the workspace's routine
/// once the member removed the key.
#[test]
fn a_settings_gone_account_is_no_wall() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let autumn = w.project("Autumn fair");
    let worker = w.thread(Some(&launch), "The announcement");
    let reach = Reach { projects: ProjectReach::Only { projects: vec![autumn.clone()] }, ..Reach::nowhere() };
    let (_, seq) = asked_by(&mut w, &worker, Command::ReachSet(ReachSet { target: ReachTarget::Account { account: SHARED_KEY.into() }, reach: Some(reach), force: false, inherit: false }), "the shared key's reach");
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: SHARED_KEY.into() }));
    assert!(w.store.find::<Account>(SHARED_KEY).unwrap().is_none(), "the premise: the account is gone");
    let refused = [At::Project(&launch, "Spring launch"), At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")];
    check(&mut w, "a setting naming a gone account", "ask.raised", seq, "the autumn fair reach", &[At::Workspace], &refused);
}

// ---------------------------------- P2-1: a resource the routine is not told of

/// A member's sign-in on Client A's own item naming Client B's key, or the
/// shared key: Client A's routine sees where the ask is, but its work is
/// told of neither key (one another compartment keeps; one only open work
/// may use), so it is refused. No routine is set off.
#[test]
fn a_sealed_projects_own_ask_naming_a_key_it_is_not_told_of_sets_off_no_routine() {
    let Walls { mut w, launch, client_a, client_b, others, .. } = walls();
    let every = every(&launch, &client_a, &client_b);
    const OTHERS_KEY: &str = "Client B key";
    account_kept(&mut w, OTHERS_KEY, reach_compartment(&others));
    let clause = item_in(&mut w, &client_a, "Number clause 9");
    for (key, kept) in [(OTHERS_KEY, "kept for another compartment"), (SHARED_KEY, "kept for open work")] {
        let applied = w.ok(w.member(), raise(Some(&clause), "Sign in", vec![connect_part(key)]));
        let ask = raised_id(&applied);
        assert_eq!(w.ask(&ask).project.as_ref(), Some(&client_a), "{key}: the premise: on Client A's own item");
        let seq = seq_of(&applied, EventKind::AskRaised, &ask);
        check(&mut w, &format!("Client A's own sign-in naming a key {kept}"), "ask.raised", seq, key, &[], &every);
    }
}

/// A key kept for Client A alone (`Reach::Only`) sets off Client A's
/// routine, never one of another project in the same compartment.
#[test]
fn a_key_kept_for_one_sealed_project_sets_off_no_other_project_of_its_compartment() {
    let Walls { mut w, launch, client_a, client_b, clients, .. } = walls();
    let annex = w.project("Client A annex");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: annex.clone(), compartment: Some(clients) }));
    const ONLY_A_KEY: &str = "Client A's own key";
    account_kept(&mut w, ONLY_A_KEY, Reach { projects: ProjectReach::Only { projects: vec![client_a.clone()] }, ..Reach::nowhere() });
    let applied = w.ok(w.member(), raise(None, "Sign in", vec![connect_part(ONLY_A_KEY)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let refused = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&annex, "Client A annex"), At::Project(&client_b, "Client B")];
    check(&mut w, "a key kept for Client A alone", "ask.raised", seq, ONLY_A_KEY, &[At::Project(&client_a, "Client A")], &refused);
}

// ------------------------------- P2-2: every resource a setting names

/// An open thread's setting naming a resource sets off its project's and
/// the workspace's routines; once the resource is kept for a sealed
/// compartment, none at all: the ask is still placed on open work, and
/// only its resource is what the routines are not told of. Each case: a
/// connection's new version (`connection.update`), a role's `may_use`
/// connection and place, a project's repositories' Git account, and a
/// line's reach (`reach.set` on a channel).
#[test]
fn a_setting_naming_a_resource_sealed_since_sets_off_no_routine() {
    #[derive(Clone, Copy, Debug)]
    enum Case {
        ConnectionUpdate,
        RoleConnection,
        RolePlace,
        Repos,
        Line,
    }
    for case in [Case::ConnectionUpdate, Case::RoleConnection, Case::RolePlace, Case::Repos, Case::Line] {
        let what = format!("{case:?}");
        let Walls { mut w, launch, client_a, client_b, clients, .. } = walls();
        let every = every(&launch, &client_a, &client_b);
        let office = w.project("The office move");
        let hive = w.hive(&launch);
        let worker = w.thread(Some(&launch), "Wire the tool");
        let role = w.project_role(&launch, ProjectRole::Workhorse);
        let (setting, target, by, before): (Command, ReachTarget, ThreadId, Vec<At>) = match case {
            Case::ConnectionUpdate => {
                let tool = connection(&mut w, "Shared tool");
                let update = command("connection.update", json!({ "connection": tool, "backend": { "type": "cli", "program": "other-tool" } }));
                (update, ReachTarget::Connection { connection: tool }, worker.clone(), vec![At::Workspace, At::Project(&launch, "Spring launch")])
            }
            Case::RoleConnection => {
                let tool = connection(&mut w, "Shared tool");
                let update = command("role.update", json!({ "role": role, "may_use": { "places": [], "connections": [tool] } }));
                (update, ReachTarget::Connection { connection: tool }, hive.clone(), vec![At::Workspace, At::Project(&launch, "Spring launch")])
            }
            Case::RolePlace => {
                let place = w.place("Shared box", 4);
                keep(&mut w, ReachTarget::Place { place: place.clone() }, Reach::everywhere());
                let update = command("role.update", json!({ "role": role, "may_use": { "places": [place], "connections": [] } }));
                (update, ReachTarget::Place { place }, hive.clone(), vec![At::Workspace, At::Project(&launch, "Spring launch")])
            }
            Case::Repos => {
                let git_account: GitAccountId = made(&w.ok(
                    w.member(),
                    command("git_account.add", json!({ "forge": "github", "login": "shared", "sign_in": { "kind": "app", "secret_ref": "git:shared", "how": "token" } })),
                ));
                keep(&mut w, ReachTarget::GitAccount { git_account: git_account.clone() }, Reach::everywhere());
                let repos = Command::ProjectSetRepos(ProjectSetRepos { project: office.clone(), repos: vec![RepoLink { repo: "acme/office".into(), git_account: Some(git_account.clone()), profile: None, no_ai_attribution: false }] });
                // The hive's own project and the office's: open work across both.
                (repos, ReachTarget::GitAccount { git_account }, hive.clone(), vec![At::Workspace])
            }
            Case::Line => {
                w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "Side line".into(), kind: "telegram".into(), ..ChannelAdd::default() }));
                let line = ReachTarget::Channel { channel: "Side line".into() };
                let reach = Reach { projects: ProjectReach::Only { projects: vec![launch.clone()] }, ..Reach::nowhere() };
                (Command::ReachSet(ReachSet { target: line.clone(), reach: Some(reach), force: false, inherit: false }), line, worker.clone(), vec![At::Workspace, At::Project(&launch, "Spring launch")])
            }
        };
        let (_, seq) = asked_by(&mut w, &by, setting, &what);
        let refused: Vec<At> = every.iter().copied().filter(|at| !before.iter().any(|b| b.name() == at.name())).collect();
        check(&mut w, &format!("{what}, before the wall"), "ask.raised", seq, "the resource", &before, &refused);
        keep(&mut w, target, reach_compartment(&clients));
        check(&mut w, &format!("{what}, its resource sealed since"), "ask.raised", seq, "the resource", &[], &every);
    }
}

// ------------------------------- P2-2: merged drafts and named threads

/// A raise of a draft to Dana for `thread`, by the member.
fn draft_for(thread: &ThreadId) -> Command {
    let draft = NewPart {
        id: None,
        spec: PartSpec::Draft { recipient: "Dana".into(), text: "The date is the 14th.".into(), quoted: String::new(), then: None, messages: Vec::new() },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    };
    match raise(None, "To send", vec![draft]) {
        Command::AskRaise(mut a) => {
            a.thread = Some(thread.clone());
            Command::AskRaise(a)
        }
        _ => unreachable!(),
    }
}

/// Two drafts to Dana, of two threads outside projects, merged into one
/// `To send` ask; the second thread then moved into a sealed project: the ask sits on two walls
/// (its own thread open, the merged draft's sealed) and sets off no
/// routine, not even the sealed project's.
#[test]
fn a_merged_draft_whose_thread_moved_behind_a_wall_sets_off_no_routine() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let every = every(&launch, &client_a, &client_b);
    // Both outside projects: drafts merge only within one project (none
    // here), and a thread with no project's role is the member's to move.
    let first = w.thread(None, "Plan the fair");
    let second = w.thread(None, "Write to Dana");
    let applied = w.ok(w.member(), draft_for(&first));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    w.ok(w.member(), draft_for(&second));
    let row = w.ask(&ask);
    assert_eq!(row.merged.len(), 2, "the premise: two drafts merged: {:?}", row.merged);
    assert!(row.merged.iter().any(|m| m.thread.as_ref() == Some(&second)), "the premise: the second thread's draft is in it");
    assert_ne!(row.thread.as_ref(), Some(&second), "the premise: the second thread is only a merged draft's");
    // Outside every project: open routines alone see it, never a sealed
    // compartment's.
    check(
        &mut w,
        "merged drafts, before the wall",
        "ask.raised",
        seq,
        "Dana",
        &[At::Workspace, At::Project(&launch, "Spring launch")],
        &[At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")],
    );

    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: second.clone(), project: Some(client_a.clone()) }));
    check(&mut w, "a merged draft's thread moved behind a wall", "ask.raised", seq, "Dana", &[], &every);
}

/// `thread.allow_paths` for another thread, asked of the member.
fn allow_paths_for(thread: &ThreadId) -> Command {
    Command::ThreadAllowPaths(ThreadAllowPaths { thread: Some(thread.clone()), paths: vec!["/mnt/archive".into()], node: None, why: Some("To read the archive".into()) })
}

/// A setting naming a thread (`thread_of`): inside one sealed project it
/// sets off that project's routine alone; from an open project's thread
/// naming a thread outside projects, its project's and the workspace's;
/// that thread moved into a sealed project since, it sits on two walls and sets
/// off none.
#[test]
fn a_setting_naming_a_thread_is_placed_by_that_thread_too() {
    let Walls { mut w, launch, client_a, client_b, .. } = walls();
    let every = every(&launch, &client_a, &client_b);

    let asker = w.thread(Some(&client_a), "Gather the clauses");
    let reader = w.thread(Some(&client_a), "Read the clauses");
    let (_, seq) = asked_by(&mut w, &asker, allow_paths_for(&reader), "inside one sealed project");
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    check(&mut w, "a setting naming a thread of its own sealed project", "ask.raised", seq, "/mnt/archive", &[At::Project(&client_a, "Client A")], &outside);

    let asker = w.thread(Some(&launch), "Gather the archive");
    // Outside projects (no project's role), so the member may move it.
    let reader = w.thread(None, "Read the archive");
    let (_, seq) = asked_by(&mut w, &asker, allow_paths_for(&reader), "inside the open project");
    check(&mut w, "a setting naming an open thread", "ask.raised", seq, "/mnt/archive", &[At::Workspace, At::Project(&launch, "Spring launch")], &[At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")]);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: reader.clone(), project: Some(client_a.clone()) }));
    check(&mut w, "a setting naming a thread moved behind a wall", "ask.raised", seq, "/mnt/archive", &[], &every);
}

// ------------------- #20129: open work outside projects, and sight agreeing

/// Who reads an ask: a routine's run, a thread of some project's work, or
/// the straddler.
#[derive(Clone, Copy)]
enum Who<'a> {
    Routine(At<'a>),
    Thread(&'a ThreadId, Option<&'a ProjectId>, &'static str),
    Straddler(&'a ThreadId),
}

impl Who<'_> {
    fn name(&self) -> String {
        match self {
            Who::Routine(at) => format!("{}'s routine", at.name()),
            Who::Thread(_, _, name) => format!("{name}'s thread"),
            Who::Straddler(_) => "the straddler".into(),
        }
    }
}

/// A routine at `at` that runs now, as its run acts.
fn running(w: &mut World, at: At, label: &str) -> Actor {
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let create = RoutineCreate {
        id: None,
        scope: at.scope(),
        name: format!("{} runs {n}: {label}", at.name()),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::turn("Look."),
        settings: RoutineSettings::default(),
        gate: None,
    };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    Actor::Routine { routine }
}

/// Whether `who` sees `ask` (`Viewer::sees_ask`), as every command naming
/// an ask by its id reads it (`Viewer::ask_seen`): a routine's run or a
/// thread starts a thread for it (`thread.create` with `ask`, checked by
/// `routine::may_act` or `setting::guard`, and by the reducer itself); the
/// straddler, which starts nothing in a project, withdraws it. One kept
/// from it is refused word for word as an ask that is not there.
fn seen_by(w: &mut World, who: Who, ask: &AskId, what: &str) -> bool {
    let hidden = |result: &Result<Applied, Rejected>| matches!(result, Err(Rejected::NotFound { row }) if row.kind == RowKind::Ask && row.id == ask.as_str());
    match who {
        Who::Straddler(thread) => {
            let result = w.send(World::agent(thread), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
            !hidden(&result)
        }
        Who::Routine(at) => {
            let by = running(w, at, what);
            let mut create = new_thread(match at {
                At::Workspace => None,
                At::Project(project, _) => Some(project),
            }, &format!("Work on {what}"));
            create.ask = Some(ask.clone());
            let result = w.send(by, Command::ThreadCreate(create));
            assert!(result.is_ok() || hidden(&result), "{what}: {} is refused otherwise than as no ask: {result:?}", who.name());
            result.is_ok()
        }
        Who::Thread(thread, project, _) => {
            let mut create = new_thread(project, &format!("Work on {what}"));
            create.ask = Some(ask.clone());
            let result = w.send(World::agent(thread), Command::ThreadCreate(create));
            assert!(result.is_ok() || hidden(&result), "{what}: {} is refused otherwise than as no ask: {result:?}", who.name());
            result.is_ok()
        }
    }
}

/// Every one in `sees` sees `ask`; every one in `hidden` finds no such ask.
fn sight(w: &mut World, what: &str, ask: &AskId, sees: &[Who], hidden: &[Who]) {
    let mut misses = Vec::new();
    for (who, want) in sees.iter().map(|w| (w, true)).chain(hidden.iter().map(|w| (w, false))) {
        if seen_by(w, *who, ask, what) != want {
            misses.push(format!("{what}: {} should {}", who.name(), if want { "see the ask" } else { "find no such ask" }));
        }
    }
    assert!(misses.is_empty(), "{} mismatches:\n{}", misses.len(), misses.join("\n"));
}

fn text_part() -> NewPart {
    let mut part = PartKind::Text.example();
    part["id"] = "p1".into();
    serde_json::from_value(part).unwrap()
}

/// An item `thread` owes, under no outcome and in no project.
fn owed_by(thread: &ThreadId, title: &str) -> ItemFile {
    ItemFile {
        retention_sources: Default::default(),
        id: None,
        project: None,
        outcome: None,
        thread: Some(thread.clone()),
        title: title.into(),
        body: String::new(),
        rank: None,
        holder: None,
        closes_on: ClosesOn::Manual,
        waits_on: Vec::new(),
        gate: Vec::new(),
        things: Vec::new(),
        source: None,
        claim: None,
        max_runs: None,
        place: None,
        paths: Vec::new(),
        repo: None,
        auto_dispatch: None,
        lanes: Vec::new(),
        touches: Vec::new(),
        target: None,
    }
}

/// A Client A thread's helper outside projects, and an item it owes: a
/// sealed helper's item, in no project.
fn sealed_helpers_item(w: &mut World, client_a: &ProjectId, title: &str) -> (ThreadId, ItemId) {
    let root = w.thread(Some(client_a), &format!("{title}: the filings"));
    let helper = helper_of(w, &root, None, &format!("{title}: errands"));
    let member = w.member();
    let (item, _) = w.file(member, owed_by(&helper, title));
    let row = w.store.find::<Item>(item.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (None, Some(&helper)), "the premise: a sealed helper's item, in no project");
    (helper, item)
}

/// 1. The member's plain ask (in no project, on no thread or item, naming
///    no resource) is the workspace's open work: it sets off the open
///    routines alone, never a sealed compartment's, and is seen from open
///    work alone, as the routines it sets off read it.
#[test]
fn a_members_plain_ask_is_open_work_set_off_and_seen_by_open_work_alone() {
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls();
    let applied = w.ok(w.member(), raise(None, "Book the van?", vec![text_part()]));
    let ask = raised_id(&applied);
    let row = w.ask(&ask);
    assert_eq!((&row.project, &row.thread, &row.item), (&None, &None, &None), "the premise: in no project, on no thread or item");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let open = [At::Workspace, At::Project(&launch, "Spring launch")];
    let sealed = [At::Project(&client_a, "Client A"), At::Project(&client_b, "Client B")];
    check(&mut w, "the member's plain ask", "ask.raised", seq, "the van", &open, &sealed);
    sight(
        &mut w,
        "the member's plain ask",
        &ask,
        &[Who::Routine(open[0]), Who::Routine(open[1]), Who::Thread(&launch_worker, Some(&launch), "Spring launch")],
        &[Who::Routine(sealed[0]), Who::Routine(sealed[1]), Who::Thread(&client_worker, Some(&client_a), "Client A"), Who::Straddler(&straddler)],
    );
}

/// 2. An open thread outside projects asks for a sign-in to the shared key:
///    open work, set off and seen by open work alone. Once the key is kept
///    for Client A's compartment, the ask is still placed on open work (its
///    thread), so Client A's routine is never set off by it, nor does Client
///    A's work see it, though the key is now Client A's; and open work is
///    told of no such key. Nobody but the member has it.
#[test]
fn an_open_threads_ask_whose_resource_is_sealed_since_reaches_nobody() {
    let Walls { mut w, launch, client_a, client_b, clients, launch_worker, client_worker, straddler, .. } = walls();
    let home = w.thread(None, "Errands");
    let applied = w.ok(World::agent(&home), raise(None, "Sign in to the shared key", vec![connect_part(SHARED_KEY)]));
    let ask = raised_id(&applied);
    let row = w.ask(&ask);
    assert_eq!((&row.project, row.thread.as_ref()), (&None, Some(&home)), "the premise: the open thread's own ask, in no project");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let every = every(&launch, &client_a, &client_b);
    check(&mut w, "an open thread's sign-in", "ask.raised", seq, SHARED_KEY, &every[..2], &every[2..]);

    keep(&mut w, ReachTarget::Account { account: SHARED_KEY.into() }, reach_compartment(&clients));
    check(&mut w, "an open thread's sign-in, its key sealed since", "ask.raised", seq, SHARED_KEY, &[], &every);
    sight(
        &mut w,
        "an open thread's sign-in, its key sealed since",
        &ask,
        &[],
        &[
            Who::Routine(every[0]),
            Who::Routine(every[1]),
            Who::Routine(every[2]),
            Who::Routine(every[3]),
            Who::Thread(&home, None, "the asking"),
            Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
            Who::Thread(&client_worker, Some(&client_a), "Client A"),
            Who::Straddler(&straddler),
        ],
    );
}

/// A store's file in the temp dir, removed (with SQLite's side files) once
/// the test ends, a failing one included.
struct TempDb(std::path::PathBuf);

impl TempDb {
    fn new(path: std::path::PathBuf) -> Self {
        let db = Self(path);
        db.remove();
        db
    }

    fn remove(&self) {
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut file = self.0.clone().into_os_string();
            file.push(suffix);
            let _ = std::fs::remove_file(file);
        }
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        self.remove();
    }
}

impl std::ops::Deref for TempDb {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for TempDb {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

/// A fresh store on a file, for rows written as an older record keeps them.
fn on_disk(label: &str) -> (World, TempDb) {
    static RUNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("pill-sealed-ask-{label}-{}-{run}.db", std::process::id()));
    let path = TempDb::new(path);
    (World::with(pill_record::SqliteStore::open(&path).expect("a store on a file opens")), path)
}

/// An item in no project owed by nobody, as a record from before every item
/// had a project or an owing thread keeps it: filed owed by a Home thread,
/// then its owner written out.
fn unowned_item(w: &mut World, path: &std::path::Path, title: &str) -> ItemId {
    let home = w.thread(None, &format!("{title}: errands"));
    let member = w.member();
    let (item, _) = w.file(member, owed_by(&home, title));
    let raw = rusqlite::Connection::open(path).expect("the store's file opens");
    let changed = raw.execute("UPDATE r_item SET thread = NULL, project = NULL, body = json_set(body, '$.thread', json('null'), '$.project', json('null')) WHERE id = ?1", [item.as_str()]).unwrap();
    assert_eq!(changed, 1, "the item is there to change");
    drop(raw);
    let row = w.store.find::<Item>(item.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (None, None), "the premise: in no project, owed by nobody");
    item
}

/// 3. The member's ask on an item in no project owed by nobody (an older
///    record's), naming Client A's key: the item is a side of its own, on
///    the open wall, so the ask sits on two walls (open work, a sealed
///    key). It sets off no routine, and nobody but the member sees it.
#[test]
fn an_ask_on_an_unowned_item_naming_a_sealed_key_reaches_nobody() {
    let (w, path) = on_disk("unowned-item");
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls_in(w);
    let item = unowned_item(&mut w, &path, "Book the van");
    let row = w.store.find::<Item>(item.as_str()).unwrap().unwrap();
    assert_eq!((row.project.as_ref(), row.thread.as_ref()), (None, None), "the premise: in no project, owed by nobody");
    let applied = w.ok(w.member(), raise(Some(&item), "Sign in to the client key", vec![connect_part(SEALED_KEY)]));
    let ask = raised_id(&applied);
    assert_eq!((&w.ask(&ask).project, &w.ask(&ask).thread), (&None, &None), "the premise: in no project, on no thread");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let every = every(&launch, &client_a, &client_b);
    check(&mut w, "an ask on an unowned item naming a sealed key", "ask.raised", seq, SEALED_KEY, &[], &every);
    sight(
        &mut w,
        "an ask on an unowned item naming a sealed key",
        &ask,
        &[],
        &[
            Who::Routine(every[0]),
            Who::Routine(every[1]),
            Who::Routine(every[2]),
            Who::Routine(every[3]),
            Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
            Who::Thread(&client_worker, Some(&client_a), "Client A"),
            Who::Straddler(&straddler),
        ],
    );
}

/// 4. The member's ask on a Client A helper's item (the helper and its item
///    in no project): Client A's work. It sets off Client A's routine alone,
///    and that routine's run, and a Client A thread, see it; open work,
///    Client B's and the straddler find no such ask. Before, sight read it
///    as the workspace's (in no project, raised by no thread), so the very
///    routine it set off could not name it.
#[test]
fn a_members_ask_on_a_sealed_helpers_item_is_set_off_and_seen_inside_its_compartment_alone() {
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls();
    let (_, item) = sealed_helpers_item(&mut w, &client_a, "Post Client A's filing");
    let applied = w.ok(w.member(), raise(Some(&item), "May the filing go?", vec![text_part()]));
    let ask = raised_id(&applied);
    assert_eq!((&w.ask(&ask).project, &w.ask(&ask).thread), (&None, &None), "the premise: in no project, on no thread");
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let inside = At::Project(&client_a, "Client A");
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    check(&mut w, "the member's ask on a sealed helper's item", "ask.raised", seq, "the filing", &[inside], &outside);
    sight(
        &mut w,
        "the member's ask on a sealed helper's item",
        &ask,
        &[Who::Routine(inside), Who::Thread(&client_worker, Some(&client_a), "Client A")],
        &[
            Who::Routine(outside[0]),
            Who::Routine(outside[1]),
            Who::Routine(outside[2]),
            Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
            Who::Straddler(&straddler),
        ],
    );
}

/// 5. A sign-in placed by a sealed resource alone (in no project, on no
///    thread or item): the record's own for Client A's key, the member's
///    for a key kept for Client A alone, and the member's for a connection
///    kept for Client A's compartment. Each sets off only the routines of
///    work the resource covers, and that work sees it, its routine's run
///    and its threads alike; open work, Client B's, another project of
///    Client A's compartment the key is not kept for, and the straddler
///    find no such ask.
#[test]
fn a_sign_in_placed_by_a_sealed_resource_alone_is_seen_by_the_work_it_covers() {
    let Walls { mut w, launch, client_a, client_b, clients, launch_worker, client_worker, straddler, .. } = walls();
    let annex = w.project("Client A annex");
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: annex.clone(), compartment: Some(clients.clone()) }));
    let annex_worker = w.thread(Some(&annex), "File the annex");
    let inside = At::Project(&client_a, "Client A");
    let at_annex = At::Project(&annex, "Client A annex");
    let outside = [At::Workspace, At::Project(&launch, "Spring launch"), At::Project(&client_b, "Client B")];
    let hidden_outside = [
        Who::Routine(outside[0]),
        Who::Routine(outside[1]),
        Who::Routine(outside[2]),
        Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
        Who::Straddler(&straddler),
    ];

    // The record's own sign-in for Client A's compartment's key: the
    // annex's work is covered too.
    let (ask, seq) = record_sign_in(&mut w, SEALED_KEY);
    check(&mut w, "the record's sealed sign-in", "ask.raised", seq, SEALED_KEY, &[inside, at_annex], &outside);
    sight(
        &mut w,
        "the record's sealed sign-in",
        &ask,
        &[Who::Routine(inside), Who::Thread(&client_worker, Some(&client_a), "Client A"), Who::Routine(at_annex), Who::Thread(&annex_worker, Some(&annex), "Client A annex")],
        &hidden_outside,
    );

    // A key kept for Client A alone: not the annex's.
    const ONLY_A_KEY: &str = "Client A's own key";
    account_kept(&mut w, ONLY_A_KEY, Reach { projects: ProjectReach::Only { projects: vec![client_a.clone()] }, ..Reach::nowhere() });
    let applied = w.ok(w.member(), raise(None, "Sign in", vec![connect_part(ONLY_A_KEY)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let refused: Vec<At> = outside.iter().copied().chain([at_annex]).collect();
    check(&mut w, "a key kept for Client A alone", "ask.raised", seq, ONLY_A_KEY, &[inside], &refused);
    let hidden: Vec<Who> = hidden_outside.iter().copied().chain([Who::Routine(at_annex), Who::Thread(&annex_worker, Some(&annex), "Client A annex")]).collect();
    sight(&mut w, "a key kept for Client A alone", &ask, &[Who::Routine(inside), Who::Thread(&client_worker, Some(&client_a), "Client A")], &hidden);

    // A connection kept for Client A's compartment, named by its id.
    let tool = connection(&mut w, "Vault tool");
    keep(&mut w, ReachTarget::Connection { connection: tool.clone() }, reach_compartment(&clients));
    let applied = w.ok(w.member(), raise(None, "Sign in to the vault tool", vec![connect_to(&tool)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    check(&mut w, "a sealed connection's sign-in", "ask.raised", seq, tool.as_str(), &[inside, at_annex], &outside);
    sight(
        &mut w,
        "a sealed connection's sign-in",
        &ask,
        &[Who::Routine(inside), Who::Thread(&client_worker, Some(&client_a), "Client A"), Who::Routine(at_annex), Who::Thread(&annex_worker, Some(&annex), "Client A annex")],
        &hidden_outside,
    );
}

/// 6. The member's sign-in naming Client A's key and the shared key both:
///    no work is told of both (open work of no sealed key, Client A's of no
///    key only open work may use). It sets off no routine, and nobody but
///    the member sees it.
#[test]
fn a_sign_in_naming_a_sealed_and_an_open_key_reaches_nobody() {
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls();
    let applied = w.ok(w.member(), raise(None, "Sign in to both keys", vec![connect_part(SEALED_KEY), connect_part(SHARED_KEY)]));
    let ask = raised_id(&applied);
    let seq = seq_of(&applied, EventKind::AskRaised, &ask);
    let every = every(&launch, &client_a, &client_b);
    check(&mut w, "a sign-in naming a sealed and an open key", "ask.raised", seq, SEALED_KEY, &[], &every);
    sight(
        &mut w,
        "a sign-in naming a sealed and an open key",
        &ask,
        &[],
        &[
            Who::Routine(every[0]),
            Who::Routine(every[1]),
            Who::Routine(every[2]),
            Who::Routine(every[3]),
            Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
            Who::Thread(&client_worker, Some(&client_a), "Client A"),
            Who::Straddler(&straddler),
        ],
    );
}

/// 7. The member's ask on a sealed helper's item, in no project, once the
///    item is gone (a record that lost its row), or once the helper owing
///    it is: it no longer says whose it was, and is never read as the
///    workspace's. It sets off no routine, and nobody but the member sees
///    it.
#[test]
fn an_ask_on_a_gone_sealed_helpers_item_fails_closed() {
    let (w, path) = on_disk("gone-item");
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls_in(w);
    let every = every(&launch, &client_a, &client_b);
    let (helper, item) = sealed_helpers_item(&mut w, &client_a, "Post Client A's filing");
    let applied = w.ok(w.member(), raise(Some(&item), "May the filing go?", vec![text_part()]));
    let on_item = raised_id(&applied);
    let item_seq = seq_of(&applied, EventKind::AskRaised, &on_item);
    let member = w.member();
    let (second, _) = w.file(member, owed_by(&helper, "Post Client A's second filing"));
    let applied = w.ok(w.member(), raise(Some(&second), "May the second filing go?", vec![text_part()]));
    let on_second = raised_id(&applied);
    let second_seq = seq_of(&applied, EventKind::AskRaised, &on_second);
    check(&mut w, "the premise: before anything is gone", "ask.raised", item_seq, "the filing", &[every[2]], &[every[0], every[1], every[3]]);

    let raw = rusqlite::Connection::open(&path).expect("the store's file opens");
    assert_eq!(raw.execute("DELETE FROM r_item WHERE id = ?", [item.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Item>(item.as_str()).unwrap().is_none(), "the premise: the item is gone");
    assert_eq!(w.ask(&on_item).project, None, "the premise: the ask is in no project");
    let nobody = [
        Who::Routine(every[0]),
        Who::Routine(every[1]),
        Who::Routine(every[2]),
        Who::Routine(every[3]),
        Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
        Who::Thread(&client_worker, Some(&client_a), "Client A"),
        Who::Straddler(&straddler),
    ];
    check(&mut w, "an ask on a gone sealed helper's item", "ask.raised", item_seq, "the filing", &[], &every);
    sight(&mut w, "an ask on a gone sealed helper's item", &on_item, &[], &nobody);

    let raw = rusqlite::Connection::open(&path).expect("the store's file opens");
    assert_eq!(raw.execute("DELETE FROM r_thread WHERE id = ?", [helper.as_str()]).unwrap(), 1);
    drop(raw);
    assert!(w.store.find::<Thread>(helper.as_str()).unwrap().is_none(), "the premise: the helper is gone");
    check(&mut w, "an ask on the item of a gone sealed helper", "ask.raised", second_seq, "the filing", &[], &every);
    sight(&mut w, "an ask on the item of a gone sealed helper", &on_second, &[], &nobody);
}

/// 8. A key kept for Spring launch and Client A both, the two sides of the
///    straddler, so the straddler's own work is told of it
///    (`setting::reach_seen`): the record's sign-in for it (in no project,
///    on no thread or item, raised by no thread) is placed by the key
///    alone. It sets off Spring launch's and Client A's routines, and their
///    runs and threads see it; the workspace's routine, Client B's and the
///    straddler find no such ask: a straddler sees no ask but its own
///    thread's, whatever covers it (`ask_sealed_for`). The straddler's own
///    sign-in for the same key, on its own thread, is its own: it sees it,
///    and nobody else's work does.
#[test]
fn a_sign_in_for_a_key_covering_a_straddler_is_still_kept_from_it_unless_its_own() {
    let Walls { mut w, launch, client_a, client_b, launch_worker, client_worker, straddler, .. } = walls();
    const BRIDGE_KEY: &str = "Launch and Client A key";
    account_kept(&mut w, BRIDGE_KEY, Reach { projects: ProjectReach::Only { projects: vec![launch.clone(), client_a.clone()] }, ..Reach::nowhere() });
    let every = every(&launch, &client_a, &client_b);
    let covered = [every[1], every[2]];
    let uncovered = [every[0], every[3]];

    let (ask, seq) = record_sign_in(&mut w, BRIDGE_KEY);
    check(&mut w, "the record's sign-in for a key covering the straddler", "ask.raised", seq, BRIDGE_KEY, &covered, &uncovered);
    sight(
        &mut w,
        "the record's sign-in for a key covering the straddler",
        &ask,
        &[Who::Routine(covered[0]), Who::Routine(covered[1]), Who::Thread(&launch_worker, Some(&launch), "Spring launch"), Who::Thread(&client_worker, Some(&client_a), "Client A")],
        &[Who::Routine(uncovered[0]), Who::Routine(uncovered[1]), Who::Straddler(&straddler)],
    );

    // The straddler's own sign-in for the same key, on its own thread.
    let applied = w.ok(World::agent(&straddler), raise(None, "Sign in to the bridge key", vec![connect_part(BRIDGE_KEY)]));
    let own = raised_id(&applied);
    let row = w.ask(&own);
    assert_eq!((&row.project, row.thread.as_ref()), (&None, Some(&straddler)), "the premise: the straddler's own ask, in no project");
    // Kept from everyone else first: the straddler's own sight withdraws it.
    sight(
        &mut w,
        "the straddler's own sign-in",
        &own,
        &[],
        &[
            Who::Routine(every[0]),
            Who::Routine(every[1]),
            Who::Routine(every[2]),
            Who::Routine(every[3]),
            Who::Thread(&launch_worker, Some(&launch), "Spring launch"),
            Who::Thread(&client_worker, Some(&client_a), "Client A"),
        ],
    );
    sight(&mut w, "the straddler's own sign-in", &own, &[Who::Straddler(&straddler)], &[]);
}
