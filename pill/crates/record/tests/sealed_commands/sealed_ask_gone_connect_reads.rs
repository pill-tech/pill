//! A sign-in (`PartSpec::Connect`) whose account or connection is gone is
//! read by no thread: the read-side twin of what sets off a routine
//! (`routine::ask_in_reach`, `sealed_ask_routine_reach.rs`).
//!
//! `setting::named_sealed_for` (under `ask_sealed_for`, so
//! `Viewer::sees_ask`, and `ask_parts_sealed_for`, so the hub's reads
//! through `SqliteStore::asks_sealed_by_parts`) skipped a named account or
//! connection that was not there. Once the member removed a sealed
//! compartment's account (`account::remove_row` removes the row, then
//! withdraws its sign-in), the record's own sign-in for it (in no project,
//! raised by no thread, titled with the account's name) was the
//! workspace's, and so read by every open thread. A sign-in naming a gone
//! (or never-made) account or connection now fails closed: it is no ask to
//! any thread, word for word as a ghost, and every thread's parts check
//! holds it. The member still reads and acts on it. A setting's resource
//! that is gone is still no wall (a member's answered `account.remove`, a
//! thread's `reach.set` on a key removed since).
//!
//! `itm_01MA06NVP5MA52P4FPA9F8XRJT` (`#19782` read-side twin of P1-1).
//!
//! Run with `cargo test -p pill-record --test sealed_commands sealed_ask_gone_connect_reads::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;
use serde_json::{json, Value};

const GHOST_ASK: &str = "ask_01JD0000000000000000000000";
const SEALED_KEY: &str = "Client A key";
const SHARED_KEY: &str = "Shared key";

fn ghost() -> AskId {
    GHOST_ASK.parse().expect("a well-formed id")
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn only(project: &ProjectId) -> Reach {
    Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() }
}

fn reach_compartment(compartment: &CompartmentId) -> Reach {
    Reach { projects: ProjectReach::Compartments { compartments: vec![compartment.clone()] }, ..Reach::nowhere() }
}

/// An open project (Spring launch) and a sealed one (Client A in Clients),
/// a key kept for Clients and one kept for everywhere, and a thread of
/// each kind of work: Client A's, Spring launch's, and one outside
/// projects.
struct Story {
    w: World,
    launch: ProjectId,
    client_a: ThreadId,
    worker: ThreadId,
    outside: ThreadId,
}

fn story() -> Story {
    let mut w = World::new();
    let launch = w.project("Spring launch");
    let client_a = w.project("Client A");
    let clients: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: client_a.clone(), compartment: Some(clients.clone()) }));
    for (name, reach) in [(SEALED_KEY, reach_compartment(&clients)), (SHARED_KEY, Reach::everywhere())] {
        w.account(name);
        w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: name.into() }, reach: Some(reach), force: true, inherit: false }));
    }
    let client_a = w.thread(Some(&client_a), "The client brief");
    let worker = w.thread(Some(&launch), "The announcement");
    let outside = w.thread(None, "Errands");
    Story { w, launch, client_a, worker, outside }
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().expect("the thread")
}

/// Whether `thread`'s check of an ask's parts holds `ask` from it
/// (`ask_parts_sealed_for`, as the hub's reads ask it).
fn parts_hold(w: &World, thread: &ThreadId, ask: &AskId) -> bool {
    let row = w.ask(ask);
    w.store.asks_sealed_by_parts(&thread_row(w, thread), [&row]).unwrap().contains(ask)
}

fn starting(ask: &AskId) -> Command {
    let mut create = new_thread(None, "Follow the ask");
    create.ask = Some(ask.clone());
    Command::ThreadCreate(create)
}

fn nothing(refused: &Rejected) -> RowRef {
    match refused {
        Rejected::NotFound { row } => row.clone(),
        other => panic!("refused as {other:?}, not as nothing"),
    }
}

/// `by` naming `ask` in `thread.create` is refused word for word as for a
/// ghost (`Viewer::ask_seen`, so `Viewer::sees_ask`).
fn read_as_ghost(w: &mut World, by: &ThreadId, ask: &AskId, what: &str) {
    let gone = w.refused(World::agent(by), starting(&ghost()));
    let kept = w.refused(World::agent(by), starting(ask));
    let (kept_row, gone_row) = (nothing(&kept), nothing(&gone));
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Ask, ask.as_str()), "{what}: refused as another row");
    assert_eq!(gone_row.id, GHOST_ASK, "{what}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(ask.as_str(), "<id>"),
        format!("{gone} | {gone:?}").replace(GHOST_ASK, "<id>"),
        "{what}: a kept ask and a ghost read apart"
    );
}

/// `by` naming `ask` in `thread.create` is let through (it sees the ask).
fn seen_by(w: &mut World, by: &ThreadId, ask: &AskId, what: &str) {
    let made_for: ThreadId = made(&w.send(World::agent(by), starting(ask)).unwrap_or_else(|why| panic!("{what}: refused: {why:?}")));
    assert_eq!(thread_row(w, &made_for).ask.as_ref(), Some(ask), "{what}");
}

fn raised_id(applied: &Applied) -> AskId {
    match &applied.output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("no ask raised: {other:?}"),
    }
}

fn connect_to(connection: Option<&ConnectionId>, account: Option<&str>) -> NewPart {
    NewPart {
        id: None,
        spec: PartSpec::Connect { connection: connection.cloned(), account: account.map(Into::into), integration_id: None, integration_profile: None },
        required: true,
        recommended: None,
        on: None,
        blocks: Vec::new(),
        when: None,
    }
}

fn raise(title: &str, parts: Vec<NewPart>) -> Command {
    Command::AskRaise(AskRaise {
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
        parts,
        together: false,
        brief: pill_proto::ask::Brief { context: "The nightly sync needs a fresh sign-in before tonight's run.".into(), ..Default::default() },
        blocks: Vec::new(),
    })
}

/// A CLI connection, kept everywhere open.
fn shared_connection(w: &mut World, name: &str) -> ConnectionId {
    let made: ConnectionId = made(&w.ok(w.member(), command("connection.make", json!({ "name": name, "runs_on": { "on": "kind", "kind": "any" }, "backend": { "type": "cli", "program": "shared-tool" } }))));
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Connection { connection: made.clone() }, reach: Some(Reach::everywhere()), force: true, inherit: false }));
    made
}

/// P1-1's read-side twin: the record's sign-in for Client A's key, the key
/// then removed (its sign-in withdrawn with it). Before, its parts hold it
/// from open work and its compartment reads them; after, the gone key no
/// longer says whose it was, so it is no ask to any thread (the one
/// outside projects, which reads the workspace's asks, included) and every
/// thread's parts check holds it. The member still reads it.
#[test]
fn the_records_sign_in_for_a_removed_sealed_key_is_read_by_no_thread() {
    let Story { mut w, client_a, worker, outside, .. } = story();
    w.hub(Command::HubAccountLearned(AccountLearned { account: SEALED_KEY.into(), learned: Learned::SignIn { cause: "token expired".into() } })).unwrap();
    let ask = w
        .store
        .all::<Ask>()
        .unwrap()
        .into_iter()
        .find(|a| a.parts.iter().any(|p| matches!(&p.spec, PartSpec::Connect { account: Some(name), .. } if name == SEALED_KEY)))
        .expect("the record's sign-in")
        .id;
    assert_eq!((&w.ask(&ask).project, &w.ask(&ask).thread), (&None, &None), "the premise: the workspace's ask");
    assert!(w.ask(&ask).title.contains(SEALED_KEY), "the premise: its title names the sealed key");
    assert!(!parts_hold(&w, &client_a, &ask), "before: Client A's thread is told of its own key");
    for (who, by) in [("Spring launch's worker", &worker), ("the thread outside projects", &outside)] {
        assert!(parts_hold(&w, by, &ask), "before: {who}: the sealed key holds it");
        read_as_ghost(&mut w, by, &ask, &format!("before: {who}"));
    }

    w.ok(w.member(), Command::AccountRemove(OnAccount { account: SEALED_KEY.into() }));
    assert!(w.store.find::<Account>(SEALED_KEY).unwrap().is_none(), "the premise: the key is gone");
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "the premise: its sign-in is withdrawn with it");
    for (who, by) in [("Client A's thread", &client_a), ("Spring launch's worker", &worker), ("the thread outside projects", &outside)] {
        assert!(parts_hold(&w, by, &ask), "after: {who}: a gone key holds it");
        read_as_ghost(&mut w, by, &ask, &format!("after: {who}"));
    }
    // The member reads it still.
    let member = w.member();
    let followed: ThreadId = made(&w.ok(member, starting(&ask)));
    assert_eq!(thread_row(&w, &followed).ask.as_ref(), Some(&ask));
}

/// A sign-in naming a connection open work may use is read by open threads;
/// the connection removed (its sign-ins are left open), it is no ask to any
/// thread, the one that raised it included, and the member may still
/// withdraw it.
#[test]
fn a_sign_in_naming_a_removed_connection_is_read_by_no_thread() {
    let Story { mut w, launch, worker, outside, .. } = story();
    let tool = shared_connection(&mut w, "Shared tool");
    // One sign-in ask open at a time per connection: the member's names a
    // second shared tool, removed with the first.
    let other = shared_connection(&mut w, "Shared tool too");
    let peer = w.thread(Some(&launch), "The press kit");
    let theirs = raised_id(&w.ok(World::agent(&worker), raise("Sign in to the shared tool", vec![connect_to(Some(&tool), None)])));
    let members = raised_id(&w.ok(w.member(), raise("Sign in to the shared tool", vec![connect_to(Some(&other), None)])));
    assert_eq!(w.ask(&theirs).project.as_ref(), Some(&launch), "the premise: the worker's ask is Spring launch's");
    assert_eq!((&w.ask(&members).project, &w.ask(&members).thread), (&None, &None), "the premise: the member's is the workspace's");
    for (who, by, ask) in [("its peer", &peer, &theirs), ("the thread outside projects", &outside, &members), ("the worker", &worker, &members)] {
        assert!(!parts_hold(&w, by, ask), "before: {who}");
        seen_by(&mut w, by, ask, &format!("before: {who}"));
    }

    for gone in [&tool, &other] {
        w.ok(w.member(), Command::ConnectionRemove(ConnectionRemove { connection: gone.clone(), then: None }));
        assert!(w.store.find::<Connection>(gone.as_str()).unwrap().is_none(), "the premise: the connection is gone");
    }
    let checks = [("its peer", &peer, &theirs), ("the worker that raised it", &worker, &theirs), ("the thread outside projects", &outside, &members), ("the worker", &worker, &members)];
    for (who, by, ask) in checks {
        assert!(parts_hold(&w, by, ask), "after: {who}: a gone connection holds it");
        read_as_ghost(&mut w, by, ask, &format!("after: {who}"));
    }
    for ask in [&theirs, &members] {
        if w.ask(ask).state == AskState::Open {
            w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
        }
        assert_eq!(w.ask(ask).state, AskState::Withdrawn, "the member settles it");
    }
}

/// A sign-in naming an account no row has ever held fails closed alike:
/// the member's is no ask to any thread.
#[test]
fn a_sign_in_naming_an_account_that_never_was_is_read_by_no_thread() {
    let Story { mut w, client_a, worker, outside, .. } = story();
    let ask = raised_id(&w.ok(w.member(), raise("Sign in to the new key", vec![connect_to(None, Some("Never made"))])));
    for (who, by) in [("Client A's thread", &client_a), ("Spring launch's worker", &worker), ("the thread outside projects", &outside)] {
        assert!(parts_hold(&w, by, &ask), "{who}");
        read_as_ghost(&mut w, by, &ask, who);
    }
}

/// A setting's resource that is gone is still no wall: a worker's ask to
/// change the shared key's reach is read by its peer, before and after the
/// member removes the key.
#[test]
fn a_settings_gone_account_is_still_read() {
    let Story { mut w, launch, worker, .. } = story();
    let peer = w.thread(Some(&launch), "The press kit");
    let applied = w.ok(World::agent(&worker), Command::ReachSet(ReachSet { target: ReachTarget::Account { account: SHARED_KEY.into() }, reach: Some(only(&launch)), force: false, inherit: false }));
    let ask = raised_id(&applied);
    assert!(w.ask(&ask).parts.iter().any(|p| matches!(&p.spec, PartSpec::Change { of: Some(ChangeOf::Setting { .. }), .. })), "the premise: a setting's part");
    assert!(!parts_hold(&w, &peer, &ask), "before");
    seen_by(&mut w, &peer, &ask, "before");
    w.ok(w.member(), Command::AccountRemove(OnAccount { account: SHARED_KEY.into() }));
    assert!(w.store.find::<Account>(SHARED_KEY).unwrap().is_none(), "the premise: the key is gone");
    assert!(!parts_hold(&w, &peer, &ask), "after: a setting's gone key is no wall");
    seen_by(&mut w, &peer, &ask, "after");
}

/// A Hive thread `hive` naming `ask` in `ask.withdraw` is refused word for
/// word as for a ghost, and nothing changes.
fn hive_held_from(w: &mut World, hive: &ThreadId, ask: &AskId, what: &str) {
    let withdraw = |ask: &AskId| Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "No longer needed.".into() });
    let before = w.store.revision();
    let kept = w.refused(World::agent(hive), withdraw(ask));
    let gone = w.refused(World::agent(hive), withdraw(&ghost()));
    let (kept_row, gone_row) = (nothing(&kept), nothing(&gone));
    assert_eq!((kept_row.kind, kept_row.id.as_str()), (RowKind::Ask, ask.as_str()), "{what}: refused as another row");
    assert_eq!(gone_row.id, GHOST_ASK, "{what}");
    assert_eq!(
        format!("{kept} | {kept:?}").replace(ask.as_str(), "<id>"),
        format!("{gone} | {gone:?}").replace(GHOST_ASK, "<id>"),
        "{what}: a held ask and a ghost read apart"
    );
    assert_eq!(w.store.revision(), before, "{what}: nothing changed");
}

/// A worker's sign-in raised to its project's Hive (`for_hive`, a hidden
/// check-in), naming what `setup` makes: before, it is the Hive's, told of
/// what it names. The member then runs the command `setup` gives, which
/// takes that away; after, no thread sees the sign-in, so it is the
/// member's now (`ask::reroute_unseen`), never stranded with a Hive that
/// would find no ask there. The member still reads it, and settles it.
fn a_hive_held_sign_in_goes_to_the_member(what: &str, setup: impl FnOnce(&mut World) -> (NewPart, Command)) {
    let Story { mut w, launch, worker, .. } = story();
    let (part, remove) = setup(&mut w);
    let ask = raised_id(&w.ok(World::agent(&worker), raise("Sign in again", vec![part])));
    assert_eq!(w.ask(&ask).project.as_ref(), Some(&launch), "{what}: the premise: Spring launch's ask");
    let hive = w.ask(&ask).for_hive.clone().unwrap_or_else(|| panic!("{what}: the premise: raised to the Hive"));
    assert!(!parts_hold(&w, &hive, &ask), "{what}: before: the Hive is told of it");

    w.ok(w.member(), remove);
    let row = w.ask(&ask);
    assert_eq!(row.state, AskState::Open, "{what}: the premise: the worker's sign-in is left open");
    assert_eq!((row.for_hive.as_ref(), row.via.as_ref()), (None, None), "{what}: after: the member's, no Hive's");
    assert!(parts_hold(&w, &hive, &ask), "{what}: after: the gone target holds it from the Hive");
    // The check-in it alone held open may be let go (archived) with it;
    // while it is live, it reads the ask as a ghost, as does the project's
    // Hive discussion.
    if thread_row(&w, &hive).state != ThreadState::Archived {
        hive_held_from(&mut w, &hive, &ask, &format!("{what}: after: the Hive check-in"));
    }
    let discussion = w.hive(&launch);
    hive_held_from(&mut w, &discussion, &ask, &format!("{what}: after: the Hive discussion"));
    read_as_ghost(&mut w, &worker, &ask, &format!("{what}: after: the worker that raised it"));
    let member = w.member();
    let followed: ThreadId = made(&w.ok(member, starting(&ask)));
    assert_eq!(thread_row(&w, &followed).ask.as_ref(), Some(&ask), "{what}: the member reads it");
    w.ok(w.member(), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: String::new() }));
    assert_eq!(w.ask(&ask).state, AskState::Withdrawn, "{what}: the member settles it");
}

/// P2-1: `connection.remove` lets the Hive go of a worker's sign-in naming
/// the connection (`routine::connection_remove`).
#[test]
fn a_hive_held_sign_in_naming_a_removed_connection_goes_to_the_member() {
    a_hive_held_sign_in_goes_to_the_member("connection.remove", |w| {
        let tool = shared_connection(w, "Shared tool");
        (connect_to(Some(&tool), None), Command::ConnectionRemove(ConnectionRemove { connection: tool, then: None }))
    });
}

/// P2-1: `account.remove` lets the Hive go of a worker's sign-in naming the
/// account (`account::remove_row`, which withdraws only the record's own
/// sign-in for it).
#[test]
fn a_hive_held_sign_in_naming_a_removed_account_goes_to_the_member() {
    a_hive_held_sign_in_goes_to_the_member("account.remove", |_| {
        (connect_to(None, Some(SHARED_KEY)), Command::AccountRemove(OnAccount { account: SHARED_KEY.into() }))
    });
}
