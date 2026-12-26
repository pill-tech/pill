//! The ask a routine held too long raises (`wait::held_too_long`) is its
//! project's, never the workspace's (`itm_01M9ZYHYB6PA97FFQYCR53SR1C`;
//! `waves/active #18647` Minor, audited in `itm_01M9W24W9GYTPB13V9RZKCKW3Q`).
//!
//! Raised by the hub on no thread and no item, it used to be placed
//! nowhere (`project: None`): the workspace's, so every open thread read
//! a sealed project's routine name, the title of the sealed item it
//! waited on and the name of the sealed account or connection, and every
//! open `ask.raised` routine (and a sibling vault's) was set off by it.
//! Now it is raised in the routine's project (`ask::raise_checked_in`) and
//! kept there after every command (`derive::ask_place`), so only the
//! routine's own compartment (and the member) sees it.
//!
//! What the ask names is held to what the routine's own work is told of
//! (`wait::held_names`): an item behind a wall is said plainly. A resource
//! a routine waits on cannot be sealed under it (`reach.set` refuses).
//!
//! A workspace routine raises no such ask at all: with no project there
//! is no silence timeout to outlast (`wait::stuck_after`).
//!
//! Its words are fixed once raised, so a wall that moves after
//! (`project.set_compartment`, a compartment sealed, `item.move`) and
//! would have them read otherwise withdraws it, rewritten in the words it
//! would have now, and the next `hub.run_held` raises it again named
//! afresh (`wait::held_walls_moved`; `itm_01MA03ZVMJHG7KS54WP5N18WWF`).
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_held_routine_ask::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::{json, Value};

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";

const ROUTINE: &str = "Client A merger sweep";
const ITEM: &str = "Settle the Client A merger escrow";
const ACCOUNT: &str = "Client A ledger key";
const CONNECTION: &str = "Client A data room";

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn vault(w: &mut World, project: &ProjectId, name: &str) -> CompartmentId {
    let compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": name, "sealed": true }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": project, "compartment": compartment })));
    compartment
}

fn kept_for(compartment: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::nowhere() }
}

fn reach(w: &mut World, target: ReachTarget, reach: Reach) {
    w.ok(w.member(), Command::ReachSet(ReachSet { target, reach: Some(reach), force: true, inherit: false }));
}

fn connection(w: &mut World, name: &str) -> ConnectionId {
    made(&w.ok(
        w.member(),
        command("connection.make", json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "data-room" } })),
    ))
}

fn routine(w: &mut World, scope: Scope, name: &str, when: RoutineWhen) -> RoutineId {
    made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope,
            name: name.into(),
            note: String::new(),
            reads: None,
            when,
            does: RoutineDoes::turn("Sweep."),
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ))
}

fn in_project(project: &ProjectId) -> Scope {
    Scope::Project { project: project.clone() }
}

fn hourly() -> RoutineWhen {
    RoutineWhen::Every { interval: 60 * MINUTE }
}

fn wait_on(w: &mut World, routine: &RoutineId, on: WaitOn) {
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Routine { routine: routine.clone() }, on, why: "it works from there".into(), stuck_after: None }));
}

fn down(w: &mut World, of: Needs) {
    w.hub(Command::HubHealthChecked(HealthChecked { tier: None, error_kind: None, of, state: HealthState::Down, reason: "found down".into(), next_check_at: None })).unwrap();
}

fn silence(w: &mut World, project: &ProjectId) {
    w.ok(w.member(), Command::ProjectSetStuckIfSilent(ProjectSetStuckIfSilent { project: project.clone(), minutes: Some(30) }));
}

/// Held, then held again past the project's thirty minutes: the ask the
/// hub raised, and the seq of its `ask.raised`.
fn held_too_long(w: &mut World, routine: &RoutineId) -> (Ask, u64) {
    w.hub(Command::HubRunHeld(RunHeldBack { routine: routine.clone() })).unwrap();
    w.pass(31 * MINUTE);
    let applied = w.hub(Command::HubRunHeld(RunHeldBack { routine: routine.clone() })).unwrap();
    let raised = events_of(&applied.events, EventKind::AskRaised);
    assert_eq!(raised.len(), 1, "one ask: {:?}", applied.events);
    let row = w.store.find::<Routine>(routine.as_str()).unwrap().unwrap();
    let id = row.held.and_then(|h| h.ask).expect("the hub asks about a routine held too long");
    assert_eq!(raised[0].row.id, id.to_string(), "the ask the hold names");
    (w.ask(&id), raised[0].seq)
}

fn withdraw(ask: &AskId) -> Command {
    Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed".into() })
}

/// `by` is refused the ask word for word as one that is not there.
fn hidden_from(w: &mut World, by: &ThreadId, ask: &AskId, who: &str) {
    let ghost: AskId = GHOST_ASK.parse().unwrap();
    let kept = w.refused(World::agent(by), withdraw(ask));
    let missing = w.refused(World::agent(by), withdraw(&ghost));
    let (Rejected::NotFound { .. }, Rejected::NotFound { .. }) = (&kept, &missing) else {
        panic!("{who}: refused as {kept:?} and {missing:?}, not both as no ask");
    };
    assert_eq!(
        serde_json::to_string(&kept).unwrap().replace(ask.as_str(), "<id>"),
        serde_json::to_string(&missing).unwrap().replace(GHOST_ASK, "<id>"),
        "{who}: a hidden ask and one not there read apart"
    );
}

/// `by` sees the ask: refused only as not its own to withdraw.
fn seen_by(w: &mut World, by: &ThreadId, ask: &AskId, who: &str) {
    let got = w.refused(World::agent(by), withdraw(ask));
    assert!(matches!(got, Rejected::NotAllowed { .. }), "{who}: should see the ask, refused as {got:?}");
}

fn on_ask_raised(w: &mut World, scope: Scope, n: usize) -> RoutineId {
    routine(w, scope, &format!("Watch asks {n}"), RoutineWhen::On { event: "ask.raised".into(), filter: None, debounce_ms: Some(1_000), coalesce: true })
}

/// Whether an `ask.raised` routine of `scope` is set off by event `seq`:
/// run, or refused as out of its reach (read as no such event).
fn sets_off(w: &mut World, scope: Scope, n: usize, seq: u64) -> bool {
    let watch = on_ask_raised(w, scope, n);
    let got = w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine: watch,
        event: "ask.raised".into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }));
    match got {
        Ok(applied) => {
            assert!(matches!(applied.output, Output::Created { .. }), "{:?}", applied.output);
            true
        }
        Err(Rejected::Invalid { reason }) if reason == format!("no event {seq} is in the record") => false,
        Err(other) => panic!("set off as {other:?}"),
    }
}

/// An open project, two sealed vaults, a thread on each side and one
/// outside projects.
struct Walls {
    launch: ProjectId,
    client_a: ProjectId,
    client_b: ProjectId,
    vault_a: CompartmentId,
    open_worker: ThreadId,
    home: ThreadId,
    client_a_worker: ThreadId,
    client_b_worker: ThreadId,
}

fn walls(w: &mut World) -> Walls {
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let client_b = w.project("Client B");
    let vault_a = vault(w, &client_a, "Vault A");
    vault(w, &client_b, "Vault B");
    for project in [&launch, &client_a, &client_b] {
        silence(w, project);
    }
    Walls {
        open_worker: w.thread(Some(&launch), "Print the posters"),
        home: w.thread(None, "Plan the week"),
        client_a_worker: w.thread(Some(&client_a), "Review the clauses"),
        client_b_worker: w.thread(Some(&client_b), "Client B's audit"),
        launch,
        client_a,
        client_b,
        vault_a,
    }
}

/// What a sealed routine waits on: an account and a connection kept for
/// Vault A, or an item of Client A.
#[derive(Clone, Copy, Debug)]
enum On {
    Account,
    Connection,
    Item,
}

/// Client A's routine, held on what `on` names past its silence: the ask
/// it raised and the seq of its `ask.raised`.
fn sealed_held(w: &mut World, walls: &Walls, on: On) -> (Ask, u64) {
    match on {
        On::Account => {
            w.account(ACCOUNT);
            reach(w, ReachTarget::Account { account: ACCOUNT.into() }, kept_for(&walls.vault_a));
            let sweep = routine(w, in_project(&walls.client_a), ROUTINE, hourly());
            let of = Needs::Account { account: ACCOUNT.into() };
            wait_on(w, &sweep, WaitOn::Needs { of: of.clone() });
            down(w, of);
            held_too_long(w, &sweep)
        }
        On::Connection => {
            let room = connection(w, CONNECTION);
            reach(w, ReachTarget::Connection { connection: room.clone() }, kept_for(&walls.vault_a));
            let sweep = routine(w, in_project(&walls.client_a), ROUTINE, hourly());
            let of = Needs::Connection { connection: room };
            wait_on(w, &sweep, WaitOn::Needs { of: of.clone() });
            down(w, of);
            held_too_long(w, &sweep)
        }
        On::Item => {
            let outcome = w.outcome(&walls.client_a, "The merger");
            let (item, _) = w.file(w.member(), item_under(&outcome, ITEM));
            let sweep = routine(w, in_project(&walls.client_a), ROUTINE, RoutineWhen::Manual);
            wait_on(w, &sweep, WaitOn::Item { item });
            held_too_long(w, &sweep)
        }
    }
}

/// A sealed project's routine held on a sealed account, connection or
/// item: its ask is Client A's, stays Client A's after the next command,
/// is hidden from open work, work outside projects and Vault B word for
/// word as an ask that is not there, and is seen by Client A's own
/// thread; only Client A's `ask.raised` routine is set off by it. The
/// member still has it and answers it.
#[test]
fn a_sealed_routines_held_ask_is_kept_in_its_compartment() {
    for on in [On::Account, On::Connection, On::Item] {
        let mut w = World::new();
        let walls = walls(&mut w);
        let (ask, seq) = sealed_held(&mut w, &walls, on);
        assert_eq!((ask.project.as_ref(), ask.thread.as_ref(), ask.item.as_ref()), (Some(&walls.client_a), None, None), "{on:?}: placed in the routine's project");

        // Every open ask is placed again after a command that writes an
        // item (`hub::keep_asks`): it stays Client A's.
        let outcome = w.outcome(&walls.launch, "The posters");
        w.file(w.member(), item_under(&outcome, "Print the second run"));
        assert_eq!(w.ask(&ask.id).project.as_ref(), Some(&walls.client_a), "{on:?}: kept in its project after the next command");

        for (who, thread) in [("an open project's thread", &walls.open_worker), ("a thread outside projects", &walls.home), ("Vault B's thread", &walls.client_b_worker)] {
            hidden_from(&mut w, thread, &ask.id, &format!("{on:?}: {who}"));
        }
        seen_by(&mut w, &walls.client_a_worker, &ask.id, &format!("{on:?}: Client A's own thread"));

        let mut set_off = Vec::new();
        for (n, (name, scope)) in [
            ("workspace", Scope::Workspace),
            ("launch", in_project(&walls.launch)),
            ("client_a", in_project(&walls.client_a)),
            ("client_b", in_project(&walls.client_b)),
        ]
        .into_iter()
        .enumerate()
        {
            if sets_off(&mut w, scope, n, seq) {
                set_off.push(name);
            }
        }
        assert_eq!(set_off, vec!["client_a"], "{on:?}: only the routine's own compartment is set off by its held ask");

        // The member still has it, and turns the routine off.
        w.ok(
            w.member(),
            Command::AskAnswer(AskAnswer {
                retention_sources: Default::default(),
                note_files: Vec::new(),
                note_stored: Vec::new(),
                note_refs: Vec::new(),
                kept_files: Vec::new(),
                ask: ask.id.clone(),
                part: "p1".into(),
                value: AnswerValue::Chosen { options: vec!["off".into()] },
                through: "the app".into(),
                note: String::new(),
                expect_rev: None,
            }),
        );
        assert_eq!(w.ask(&ask.id).state, AskState::Answered, "{on:?}");
    }
}

/// Within its own compartment the ask names what it waits on as before:
/// the routine, the sealed item's title, the account or connection.
#[test]
fn a_sealed_routines_held_ask_names_its_own_waits() {
    for on in [On::Account, On::Item] {
        let mut w = World::new();
        let walls = walls(&mut w);
        let (ask, _) = sealed_held(&mut w, &walls, on);
        let body = serde_json::to_string(&ask).unwrap();
        assert!(body.contains(ROUTINE), "{on:?}: {body}");
        let named = match on {
            On::Item => ITEM,
            _ => ACCOUNT,
        };
        assert!(body.contains(named), "{on:?}: names {named}: {body}");
    }
}

/// An open project's routine pointed by the member at an item of a sealed
/// project raises its ask in its own project without naming the item: no
/// sealed title or id reaches the open threads that see it, and the sealed
/// project's own thread is held from the open project's ask.
#[test]
fn an_open_routines_held_ask_names_no_sealed_item() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let outcome = w.outcome(&walls.client_a, "The merger");
    let (item, _) = w.file(w.member(), item_under(&outcome, ITEM));
    let by_hand = routine(&mut w, in_project(&walls.launch), "Poster check", RoutineWhen::Manual);
    wait_on(&mut w, &by_hand, WaitOn::Item { item: item.clone() });
    let (ask, _) = held_too_long(&mut w, &by_hand);

    assert_eq!((ask.project.as_ref(), ask.thread.as_ref()), (Some(&walls.launch), None), "in the routine's own project");
    let body = serde_json::to_string(&ask).unwrap();
    for word in [ITEM.to_owned(), item.to_string()] {
        assert!(!body.contains(&word), "names {word}: {body}");
    }
    assert!(body.contains("an item") && body.contains("An item"), "said plainly: {body}");
    seen_by(&mut w, &walls.open_worker, &ask.id, "the open project's thread");
    hidden_from(&mut w, &walls.client_a_worker, &ask.id, "Client A's thread");
}

/// A resource an open routine waits on is never kept for a sealed
/// compartment under it (`reach.set` refuses while a routine uses it, even
/// forced), so no held ask can come to name one across the wall.
#[test]
fn a_resource_an_open_routine_waits_on_is_never_sealed_under_it() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let room = connection(&mut w, CONNECTION);
    reach(&mut w, ReachTarget::Connection { connection: room.clone() }, Reach::everywhere());
    let sweep = routine(&mut w, in_project(&walls.launch), "Poster sweep", hourly());
    wait_on(&mut w, &sweep, WaitOn::Needs { of: Needs::Connection { connection: room.clone() } });
    let refused = w.refused(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Connection { connection: room.clone() }, reach: Some(kept_for(&walls.vault_a)), force: true, inherit: false }));
    assert!(matches!(&refused, Rejected::Conflict { reason } if reason.contains("Poster sweep")), "{refused:?}");
}

/// A workspace routine held on what it needs raises no ask: with no
/// project there is no silence timeout to outlast, so nothing of what it
/// waits on is ever put to every open thread.
#[test]
fn a_workspace_routines_hold_raises_no_ask() {
    let mut w = World::new();
    walls(&mut w);
    let room = connection(&mut w, CONNECTION);
    reach(&mut w, ReachTarget::Connection { connection: room.clone() }, Reach::everywhere());
    let sweep = routine(&mut w, Scope::Workspace, "Workspace sweep", hourly());
    let of = Needs::Connection { connection: room };
    wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
    down(&mut w, of);
    w.hub(Command::HubRunHeld(RunHeldBack { routine: sweep.clone() })).unwrap();
    w.pass(3 * 24 * 60 * MINUTE);
    let applied = w.hub(Command::HubRunHeld(RunHeldBack { routine: sweep.clone() })).unwrap();
    assert!(events_of(&applied.events, EventKind::AskRaised).is_empty(), "{:?}", applied.events);
    let row = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap();
    assert_eq!(row.held.map(|h| (h.ticks, h.ask)), Some((2, None)));
}

const FAIR_ITEM: &str = "Book the autumn fair hall";
const SECOND_ROOM: &str = "Poster proofs room";

/// The hold raised again by the next `hub.run_held`, once its ask went:
/// past its silence already, so at once.
fn raised_again(w: &mut World, routine: &RoutineId) -> Ask {
    let applied = w.hub(Command::HubRunHeld(RunHeldBack { routine: routine.clone() })).unwrap();
    assert_eq!(events_of(&applied.events, EventKind::AskRaised).len(), 1, "raised again: {:?}", applied.events);
    let id = held_ask(w, routine).expect("the hold names its new ask");
    w.ask(&id)
}

fn held_ask(w: &World, routine: &RoutineId) -> Option<AskId> {
    w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().held.and_then(|h| h.ask)
}

/// A move of a wall nowhere near what the ask names: an unrelated open
/// project put in an open compartment.
fn unrelated_move(w: &mut World) {
    let elsewhere = w.project("Office move");
    let shelf: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Shelf", "sealed": false }))));
    w.ok(w.member(), command("project.set_compartment", json!({ "project": elsewhere, "compartment": shelf })));
}

/// How the wall moves after the ask was raised.
#[derive(Clone, Copy, Debug)]
enum Moved {
    /// The item's open project is put in sealed Vault A.
    ProjectIntoVault,
    /// The open compartment the item's project is in is sealed.
    CompartmentSealed,
    /// The item is moved into sealed Client A.
    ItemIntoVault,
}

/// An open routine's held ask names an item of another open project by
/// its title, as open work is told of it. A wall moved under the item
/// after (its project put behind a wall, its compartment sealed, or the
/// item moved behind one) withdraws the ask, as the record and not the
/// member, rewritten so it names the item no more; the hold forgets it,
/// and the next `hub.run_held` raises a fresh one that says it plainly.
/// A move that changes nothing it names leaves it open.
#[test]
fn a_held_ask_is_withdrawn_when_a_wall_moves_under_what_it_names() {
    for moved in [Moved::ProjectIntoVault, Moved::CompartmentSealed, Moved::ItemIntoVault] {
        let mut w = World::new();
        let walls = walls(&mut w);
        let fair = w.project("Autumn fair");
        let fairs: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "Fairs", "sealed": false }))));
        if matches!(moved, Moved::CompartmentSealed) {
            w.ok(w.member(), command("project.set_compartment", json!({ "project": fair, "compartment": fairs })));
        }
        let outcome = w.outcome(&fair, "The hall");
        let (item, _) = w.file(w.member(), item_under(&outcome, FAIR_ITEM));
        let check = routine(&mut w, in_project(&walls.launch), "Poster check", RoutineWhen::Manual);
        wait_on(&mut w, &check, WaitOn::Item { item: item.clone() });
        let (ask, _) = held_too_long(&mut w, &check);
        let body = serde_json::to_string(&ask).unwrap();
        assert!(body.contains(FAIR_ITEM), "{moved:?}: an open item is named to open work: {body}");

        unrelated_move(&mut w);
        assert_eq!(w.ask(&ask.id).state, AskState::Open, "{moved:?}: a wall moved elsewhere leaves it be");
        assert_eq!(held_ask(&w, &check).as_ref(), Some(&ask.id), "{moved:?}");

        match moved {
            Moved::ProjectIntoVault => {
                w.ok(w.member(), command("project.set_compartment", json!({ "project": fair, "compartment": walls.vault_a })));
            }
            Moved::CompartmentSealed => {
                w.ok(w.member(), command("compartment.update", json!({ "compartment": fairs, "sealed": true })));
            }
            Moved::ItemIntoVault => {
                w.ok(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(walls.client_a.clone()), rank: None }));
            }
        }

        let gone = w.ask(&ask.id);
        assert_eq!(gone.state, AskState::Withdrawn, "{moved:?}: withdrawn once it would name the item otherwise");
        assert_eq!(gone.withdrawn.as_ref().map(|w| &w.by), Some(&Actor::Hub), "{moved:?}: the record's doing, not the member's");
        let body = serde_json::to_string(&gone).unwrap();
        for word in [FAIR_ITEM.to_owned(), item.to_string()] {
            assert!(!body.contains(&word), "{moved:?}: the withdrawn ask still names {word}: {body}");
        }
        assert!(body.contains("an item") && body.contains("An item"), "{moved:?}: rewritten plainly: {body}");
        assert_eq!(held_ask(&w, &check), None, "{moved:?}: the hold forgets the ask");

        let fresh = raised_again(&mut w, &check);
        assert_ne!(fresh.id, ask.id, "{moved:?}");
        assert_eq!((fresh.project.as_ref(), fresh.state), (Some(&walls.launch), AskState::Open), "{moved:?}");
        let body = serde_json::to_string(&fresh).unwrap();
        for word in [FAIR_ITEM.to_owned(), item.to_string()] {
            assert!(!body.contains(&word), "{moved:?}: the fresh ask names {word}: {body}");
        }
        assert!(body.contains("an item"), "{moved:?}: {body}");
        seen_by(&mut w, &walls.open_worker, &fresh.id, &format!("{moved:?}: the open project's thread"));
        hidden_from(&mut w, &walls.client_a_worker, &fresh.id, &format!("{moved:?}: Client A's thread"));
    }
}

/// A wait taken off while the hold goes on (and what it named then
/// removed) leaves the hold too (`held.on`, P2-2 of Review 1): the next
/// wall that moves withdraws the ask that named it, rewritten to name only
/// what it still waits on, and the fresh one names only that as well.
#[test]
fn a_held_ask_names_no_wait_taken_off() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let room = connection(&mut w, CONNECTION);
    let proofs = connection(&mut w, SECOND_ROOM);
    let sweep = routine(&mut w, in_project(&walls.launch), "Poster sweep", hourly());
    for of in [Needs::Connection { connection: room.clone() }, Needs::Connection { connection: proofs.clone() }] {
        reach(&mut w, ReachTarget::Connection { connection: of_connection(&of) }, Reach::everywhere());
        wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
        down(&mut w, of);
    }
    let (ask, _) = held_too_long(&mut w, &sweep);
    let gone_key = Needs::Connection { connection: proofs.clone() }.key();
    let kept_key = Needs::Connection { connection: room.clone() }.key();
    let body = serde_json::to_string(&ask).unwrap();
    assert!(body.contains(&gone_key) && body.contains(&kept_key), "both named at first: {body}");

    w.ok(w.member(), Command::WaitRemove(WaitRemove { waiter: Waiter::Routine { routine: sweep.clone() }, on: WaitOn::Needs { of: Needs::Connection { connection: proofs.clone() } } }));
    let row = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap();
    assert_eq!(row.held.as_ref().map(|h| h.on.clone()), Some(vec![WaitOn::Needs { of: Needs::Connection { connection: room.clone() } }]), "the hold no longer waits on it");
    w.ok(w.member(), Command::ConnectionRemove(ConnectionRemove { connection: proofs.clone(), then: None }));
    assert_eq!(w.ask(&ask.id).state, AskState::Open, "still held on the room");

    unrelated_move(&mut w);
    let gone = w.ask(&ask.id);
    assert_eq!(gone.state, AskState::Withdrawn);
    let body = serde_json::to_string(&gone).unwrap();
    assert!(!body.contains(&gone_key) && !body.contains(proofs.as_str()), "the wait taken off is named no more: {body}");
    assert!(body.contains(&kept_key) && !body.contains("something it needs"), "what it still needs is named as before: {body}");

    let fresh = raised_again(&mut w, &sweep);
    let body = serde_json::to_string(&fresh).unwrap();
    assert!(body.contains(&kept_key) && !body.contains(&gone_key) && !body.contains("something it needs"), "{body}");
}

fn of_connection(of: &Needs) -> ConnectionId {
    match of {
        Needs::Connection { connection } => connection.clone(),
        other => panic!("{other:?}"),
    }
}

/// An open project's held ask sets off its own project's `ask.raised`
/// routine and the workspace's, which see open work, and no other open
/// project's routine nor a sealed one's.
#[test]
fn an_open_routines_held_ask_sets_off_its_own_and_the_workspaces_routines() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let fair = w.project("Autumn fair");
    let room = connection(&mut w, CONNECTION);
    reach(&mut w, ReachTarget::Connection { connection: room.clone() }, Reach::everywhere());
    let sweep = routine(&mut w, in_project(&walls.launch), "Poster sweep", hourly());
    let of = Needs::Connection { connection: room };
    wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
    down(&mut w, of);
    let (ask, seq) = held_too_long(&mut w, &sweep);
    assert_eq!(ask.project.as_ref(), Some(&walls.launch));

    let mut set_off = Vec::new();
    for (n, (name, scope)) in [
        ("workspace", Scope::Workspace),
        ("launch", in_project(&walls.launch)),
        ("fair", in_project(&fair)),
        ("client_a", in_project(&walls.client_a)),
        ("client_b", in_project(&walls.client_b)),
    ]
    .into_iter()
    .enumerate()
    {
        if sets_off(&mut w, scope, n, seq) {
            set_off.push(name);
        }
    }
    assert_eq!(set_off, vec!["workspace", "launch"], "only its own project's and the workspace's routines are set off");
}

// --------------------------------------- Review 1 fix round (Step 4)
//
// `waves/active #21093`: a hold that ends takes its open ask back (P2-1);
// a wait taken off leaves the hold, so a reach set after cannot seal a
// name its ask still shows (P2-2); "something it needs" for a resource not
// seen or gone; an answered ask is left alone; a renamed routine is asked
// again; and the record's clock holds a run (`hub.run_held`, N1).

fn up(w: &mut World, of: Needs) {
    // A recovery takes two good checks in a row.
    for _ in 0..2 {
        w.hub(Command::HubHealthChecked(HealthChecked { tier: None, error_kind: None, of: of.clone(), state: HealthState::Good, reason: "found up".into(), next_check_at: None })).unwrap();
    }
}

fn answer(w: &mut World, ask: &AskId, option: &str) {
    w.ok(
        w.member(),
        Command::AskAnswer(AskAnswer {
            retention_sources: Default::default(),
            note_files: Vec::new(),
            note_stored: Vec::new(),
            note_refs: Vec::new(),
            kept_files: Vec::new(),
            ask: ask.clone(),
            part: "p1".into(),
            value: AnswerValue::Chosen { options: vec![option.into()] },
            through: "the app".into(),
            note: String::new(),
            expect_rev: None,
        }),
    );
}

/// An open routine held on a connection past its silence: the routine,
/// what it waits on, and its ask.
fn open_held_on_a_connection(w: &mut World, walls: &Walls) -> (RoutineId, Needs, Ask) {
    let room = connection(w, CONNECTION);
    reach(w, ReachTarget::Connection { connection: room.clone() }, Reach::everywhere());
    let sweep = routine(w, in_project(&walls.launch), "Poster sweep", hourly());
    let of = Needs::Connection { connection: room };
    wait_on(w, &sweep, WaitOn::Needs { of: of.clone() });
    down(w, of.clone());
    let (ask, _) = held_too_long(w, &sweep);
    (sweep, of, ask)
}

#[derive(Clone, Copy, Debug)]
enum Ended {
    /// What it waits on comes back up: the hold is released.
    Recovered,
    /// Its last wait is taken off: the hold is released.
    WaitTakenOff,
    /// The routine is removed.
    Removed,
}

/// However a hold ends (released as what it waits on comes back or its
/// last wait is taken off, or its routine removed), the open ask it points
/// at is taken back by the record: never left open in Inbox asking of a
/// hold that is gone, where no wall that moves would reword it.
#[test]
fn a_hold_that_ends_takes_its_open_ask_back() {
    for ended in [Ended::Recovered, Ended::WaitTakenOff, Ended::Removed] {
        let mut w = World::new();
        let walls = walls(&mut w);
        let (sweep, of, ask) = open_held_on_a_connection(&mut w, &walls);
        match ended {
            Ended::Recovered => up(&mut w, of),
            Ended::WaitTakenOff => {
                w.ok(w.member(), Command::WaitRemove(WaitRemove { waiter: Waiter::Routine { routine: sweep.clone() }, on: WaitOn::Needs { of } }));
            }
            Ended::Removed => {
                w.ok(w.member(), command("routine.remove", json!({ "routine": sweep })));
            }
        }
        let gone = w.ask(&ask.id);
        assert_eq!(gone.state, AskState::Withdrawn, "{ended:?}: taken back");
        assert_eq!(gone.withdrawn.as_ref().map(|w| &w.by), Some(&Actor::Hub), "{ended:?}: the record's doing");
        if let Some(row) = w.store.find::<Routine>(sweep.as_str()).unwrap() {
            let held = row.held.expect("released, not gone");
            assert!(held.released.is_some() && held.ask.is_none(), "{ended:?}: {held:?}");
        }
    }
}

/// An ask the member already answered ("Keep it held") is left as it is
/// when the hold ends, and when a wall moves: the member said what becomes
/// of the hold.
#[test]
fn an_answered_held_ask_is_left_as_it_is() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let (_, of, ask) = open_held_on_a_connection(&mut w, &walls);
    answer(&mut w, &ask.id, "wait");
    unrelated_move(&mut w);
    assert_eq!(w.ask(&ask.id).state, AskState::Answered, "a wall moved");
    up(&mut w, of);
    assert_eq!(w.ask(&ask.id).state, AskState::Answered, "the hold released");
}

/// Held on two accounts, its ask names both; the wait on one is taken off,
/// and that account is then kept for sealed Vault A (`reach.set`, which a
/// wait still on it would refuse). The ask is withdrawn, rewritten without
/// the now-sealed account's name, and the fresh one never names it.
#[test]
fn a_wait_taken_off_then_sealed_is_named_no_more() {
    const KEPT: &str = "Ledger key X";
    const SEALED: &str = "Ledger key Y";
    let mut w = World::new();
    let walls = walls(&mut w);
    let sweep = routine(&mut w, in_project(&walls.launch), "Poster sweep", hourly());
    for name in [KEPT, SEALED] {
        w.account(name);
        reach(&mut w, ReachTarget::Account { account: name.into() }, Reach::everywhere());
        let of = Needs::Account { account: name.into() };
        wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
        down(&mut w, of);
    }
    let (ask, _) = held_too_long(&mut w, &sweep);
    assert!(serde_json::to_string(&ask).unwrap().contains(SEALED), "named while open");

    w.ok(w.member(), Command::WaitRemove(WaitRemove { waiter: Waiter::Routine { routine: sweep.clone() }, on: WaitOn::Needs { of: Needs::Account { account: SEALED.into() } } }));
    reach(&mut w, ReachTarget::Account { account: SEALED.into() }, kept_for(&walls.vault_a));

    let gone = w.ask(&ask.id);
    assert_eq!(gone.state, AskState::Withdrawn, "a reach set rewords it");
    let body = serde_json::to_string(&gone).unwrap();
    assert!(!body.contains(SEALED) && body.contains(KEPT), "{body}");
    let fresh = raised_again(&mut w, &sweep);
    let body = serde_json::to_string(&fresh).unwrap();
    assert!(!body.contains(SEALED) && body.contains(KEPT), "{body}");
}

/// A record on disk, for a test to write as one from before a guard held;
/// its folder is removed once the test is done with it.
struct OnDisk {
    path: std::path::PathBuf,
    dir: std::path::PathBuf,
}

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn on_disk(name: &str) -> (World, OnDisk) {
    let dir = std::env::temp_dir().join(format!("pill-sealed-held-ask-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), OnDisk { path, dir })
}

/// An open routine held on a connection its work is no longer told of, or
/// one gone, names it nowhere: "something it needs" (the `WaitOn::Needs`
/// branch of `wait::held_names`). No command reaches either while the wait
/// stands (`wait.add`, `reach.set` and every removal refuse), so the
/// record is written as one from before those guards would hold it: its
/// reach moved behind Vault A, or its row gone.
#[test]
fn what_a_routine_needs_that_its_work_is_not_told_of_is_said_plainly() {
    for gone in [false, true] {
        let (mut w, disk) = on_disk(if gone { "needs-gone" } else { "needs-unseen" });
        let walls = walls(&mut w);
        let room = connection(&mut w, CONNECTION);
        reach(&mut w, ReachTarget::Connection { connection: room.clone() }, Reach::everywhere());
        let sweep = routine(&mut w, in_project(&walls.launch), "Poster sweep", hourly());
        let of = Needs::Connection { connection: room.clone() };
        wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
        down(&mut w, of);
        let raw = rusqlite::Connection::open(&disk.path).unwrap();
        let changed = if gone {
            raw.execute("DELETE FROM r_connection WHERE id = ?", [room.as_str()]).unwrap()
        } else {
            let kept = serde_json::to_string(&kept_for(&walls.vault_a)).unwrap();
            raw.execute("UPDATE r_connection SET body = json_set(body, '$.reach', json(?1)) WHERE id = ?2", rusqlite::params![kept, room.as_str()]).unwrap()
        };
        assert_eq!(changed, 1, "gone {gone}: the connection is kept");
        let (ask, _) = held_too_long(&mut w, &sweep);
        let body = serde_json::to_string(&ask).unwrap();
        for word in [CONNECTION.to_owned(), room.to_string()] {
            assert!(!body.contains(&word), "gone {gone}: names {word}: {body}");
        }
        assert!(body.contains("something it needs") && body.contains("Something it needs"), "gone {gone}: said plainly: {body}");
        assert_eq!(ask.project.as_ref(), Some(&walls.launch), "gone {gone}");
    }
}

/// A routine renamed since its ask was raised is asked again under its new
/// name once a wall moves: the old name is read nowhere it would mislead.
#[test]
fn a_renamed_routine_is_asked_again_under_its_new_name() {
    let mut w = World::new();
    let walls = walls(&mut w);
    let (sweep, _, ask) = open_held_on_a_connection(&mut w, &walls);
    w.ok(w.member(), command("routine.update", json!({ "routine": sweep, "name": "Proofs sweep" })));
    unrelated_move(&mut w);
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn);
    let fresh = raised_again(&mut w, &sweep);
    assert!(fresh.title.contains("Proofs sweep"), "{}", fresh.title);
}

/// The record's own clock holds a run that falls due while a wait is open
/// (`hub.run_held`), never logging it missed: the hold counts its slots,
/// and once it outlasts the project's silence the hub asks the member, in
/// the routine's project. Back up, the hold is released and its ask taken
/// back; the next slot runs.
#[test]
fn the_clock_holds_a_run_due_while_a_wait_is_open() {
    let mut w = World::new();
    let walls = walls(&mut w);
    w.account(ACCOUNT);
    reach(&mut w, ReachTarget::Account { account: ACCOUNT.into() }, kept_for(&walls.vault_a));
    let sweep = routine(&mut w, in_project(&walls.client_a), ROUTINE, hourly());
    let of = Needs::Account { account: ACCOUNT.into() };
    wait_on(&mut w, &sweep, WaitOn::Needs { of: of.clone() });
    down(&mut w, of.clone());

    w.pass(60 * MINUTE);
    let first = w.tick();
    assert_eq!(events_of(&first, EventKind::RunHeld).len(), 1, "{first:?}");
    assert!(events_of(&first, EventKind::RunMissed).is_empty(), "held, not missed: {first:?}");
    let row = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap();
    assert_eq!(row.held.as_ref().map(|h| (h.ticks, h.ask.is_some())), Some((1, false)));

    w.pass(60 * MINUTE);
    let second = w.tick();
    assert!(events_of(&second, EventKind::RunMissed).is_empty(), "{second:?}");
    assert_eq!(events_of(&second, EventKind::AskRaised).len(), 1, "{second:?}");
    let held = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap().held.expect("still held");
    assert_eq!(held.ticks, 2);
    let ask = w.ask(&held.ask.clone().expect("asked once past its silence"));
    assert_eq!((ask.project.as_ref(), ask.thread.as_ref()), (Some(&walls.client_a), None));

    up(&mut w, of);
    assert_eq!(w.ask(&ask.id).state, AskState::Withdrawn, "released: its ask taken back");
    w.pass(60 * MINUTE);
    let third = w.tick();
    assert_eq!(events_of(&third, EventKind::RunStarted).len(), 1, "the next slot runs: {third:?}");
}

// ------------------------------------------------- Review 2 extra round

/// A reader routine of Spring launch held on an account past its silence:
/// the reader it reads through, the routine, and its open ask.
fn reader_held(w: &mut World, walls: &Walls) -> (ConnectionId, RoutineId, Ask) {
    let chat: ConnectionId = made(&w.ok(
        w.member(),
        command("connection.make", json!({ "name": "Team chat", "reader": "blob:reader-1", "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "reader" } })),
    ));
    let sweep: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: in_project(&walls.launch),
            name: "Chat sweep".into(),
            note: String::new(),
            reads: Some(Reads { connection: chat.clone(), what: "#launch".into() }),
            when: hourly(),
            does: RoutineDoes::File { outcome: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.account(ACCOUNT);
    reach(w, ReachTarget::Account { account: ACCOUNT.into() }, Reach::everywhere());
    let of = Needs::Account { account: ACCOUNT.into() };
    wait_on(w, &sweep, WaitOn::Needs { of: of.clone() });
    down(w, of);
    let (ask, _) = held_too_long(w, &sweep);
    (chat, sweep, ask)
}

fn taken_back(w: &World, ask: &AskId, how: &str) {
    let gone = w.ask(ask);
    assert_eq!(gone.state, AskState::Withdrawn, "{how}: taken back");
    assert_eq!(gone.withdrawn.as_ref().map(|w| &w.by), Some(&Actor::Hub), "{how}: the record's doing");
}

/// A routine dropped with the reader it reads through (`connection.remove`
/// with `then: purge`), or kept off (`then: keep`, `cascade::routine_off`),
/// takes its hold's open ask back with it.
#[test]
fn a_hold_dropped_with_its_routine_takes_its_open_ask_back() {
    for then in ["purge", "keep"] {
        let mut w = World::new();
        let walls = walls(&mut w);
        let (chat, sweep, ask) = reader_held(&mut w, &walls);
        w.ok(w.member(), command("connection.remove", json!({ "connection": chat, "then": then })));
        taken_back(&w, &ask.id, then);
        match w.store.find::<Routine>(sweep.as_str()).unwrap() {
            None => assert_eq!(then, "purge"),
            Some(row) => {
                assert_eq!((then, row.state), ("keep", RoutineState::Off));
                assert!(row.held.is_none(), "its hold dropped: {:?}", row.held);
            }
        }
    }
}

/// A released hold that still points at an open ask (written so before
/// holds took their asks back) takes it back when its run starts
/// (`hub.run_started`), and when it is held anew (`hub.run_held`).
#[test]
fn a_released_hold_still_pointing_at_an_open_ask_takes_it_back() {
    for again in [false, true] {
        let (mut w, disk) = on_disk(if again { "released-held-again" } else { "released-started" });
        let walls = walls(&mut w);
        let (sweep, _, ask) = open_held_on_a_connection(&mut w, &walls);
        let raw = rusqlite::Connection::open(&disk.path).unwrap();
        let edit = if again {
            // Released, its wait still open: held again on the next slot.
            "UPDATE r_routine SET body = json_set(body, '$.held.released', ?1) WHERE id = ?2"
        } else {
            // Released, its wait resolved: the next slot runs.
            "UPDATE r_routine SET body = json_set(json_set(body, '$.held.released', ?1), '$.waits_on[0].resolved', json_object('at', ?1, 'how', 'recovered')) WHERE id = ?2"
        };
        let changed = raw.execute(edit, rusqlite::params![1_i64, sweep.as_str()]).unwrap();
        assert_eq!(changed, 1, "again {again}: the routine is kept");
        let row = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap();
        assert_eq!(row.held.as_ref().map(|h| (h.released.is_some(), h.ask.as_ref())), Some((true, Some(&ask.id))), "again {again}");
        if again {
            w.hub(Command::HubRunHeld(RunHeldBack { routine: sweep.clone() })).unwrap();
            taken_back(&w, &ask.id, "held anew");
            let held = w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap().held.expect("held anew");
            assert!(held.released.is_none() && held.ask.is_none(), "{held:?}");
        } else {
            let started = w.hub(Command::HubRunStarted(RunStart { id: None, routine: sweep.clone(), asked: false, cause: None })).unwrap();
            assert!(matches!(started.output, Output::Created { .. }), "{:?}", started.output);
            taken_back(&w, &ask.id, "its run started");
            assert!(w.store.find::<Routine>(sweep.as_str()).unwrap().unwrap().held.is_none());
        }
    }
}

/// An item with no project sits on the wall of the thread that owes it: an
/// open routine's held ask names it by its title while that thread is open
/// work, and a `thread.move` into sealed Client A withdraws it, rewritten
/// so it names the item no more; the fresh ask says it plainly.
#[test]
fn a_held_ask_is_withdrawn_when_the_thread_owing_its_item_moves_behind_a_wall() {
    const LOOSE_ITEM: &str = "Draft the merger memo";
    let mut w = World::new();
    let walls = walls(&mut w);
    let unused = w.outcome(&walls.launch, "Unused");
    let (item, _) = w.file(w.member(), ItemFile { outcome: None, thread: Some(walls.home.clone()), title: LOOSE_ITEM.into(), ..item_under(&unused, "unused") });
    assert_eq!(w.item(&item).project, None, "an item in no project");
    let sweep = routine(&mut w, in_project(&walls.launch), "Memo sweep", RoutineWhen::Manual);
    wait_on(&mut w, &sweep, WaitOn::Item { item: item.clone() });
    let (ask, _) = held_too_long(&mut w, &sweep);
    assert!(serde_json::to_string(&ask).unwrap().contains(LOOSE_ITEM), "named while its thread is open work");

    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: walls.home.clone(), project: Some(walls.client_a.clone()) }));
    taken_back(&w, &ask.id, "its thread moved");
    let body = serde_json::to_string(&w.ask(&ask.id)).unwrap();
    assert!(!body.contains(LOOSE_ITEM) && !body.contains(item.as_str()), "{body}");
    let fresh = raised_again(&mut w, &sweep);
    let body = serde_json::to_string(&fresh).unwrap();
    assert!(!body.contains(LOOSE_ITEM) && body.contains("an item"), "{body}");
}
