//! A lapsed lease is told to the turn running now and to nothing else
//! (`hub::notify_lease_lapsed`): the steer is only for that turn
//! (`ephemeral: true`), so one that misses it is dropped, never folded into
//! the thread's queue to start it again; and it is never queued itself,
//! whatever the thread was told before and has not read yet. A thread whose
//! turn failed is told nothing.
//!
//! `itm_01MAHFNB61B9JMZGFBWV3JJ7N3`. The hub's half of it (the race with a
//! turn's end) is `pill-hub`'s `tests/lease_lapse_no_wake.rs`.
//!
//! Run with `cargo test -p pill-record --test claims lease_lapse_turn_only::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{FAILED, FOLDED, TOLD};
use serde_json::json;

/// A project's worker holding `item` for `lease`, warm.
fn worker_on(w: &mut World, lease: Millis) -> (ThreadId, ItemId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let item = task(w, &outcome, &workhorse, "Count the files");
    let worker = w.thread_in(&project, &workhorse, "Worker");
    claim(w, &worker, &item, lease);
    (worker, item)
}

/// An item under `outcome` held for `role`, never started by the hub.
fn task(w: &mut World, outcome: &OutcomeId, role: &RoleId, title: &str) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(role.clone()) });
    file.auto_dispatch = Some(false);
    w.file(w.member(), file).0
}

fn claim(w: &mut World, by: &ThreadId, item: &ItemId, lease: Millis) {
    w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease }));
}

fn row_of(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// `thread`'s queue, whole, as the record keeps it.
fn queue_of(w: &World, thread: &ThreadId) -> serde_json::Value {
    json!(row_of(w, thread).queued)
}

/// Starts a turn of `thread`: the message it takes stays queued until its
/// node has it (`hub.queued_sent`), as here.
fn runs(w: &mut World, thread: &ThreadId) -> TurnId {
    let started = w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    assert_eq!(started.output, Output::Started);
    row_of(w, thread).turn.expect("its running turn")
}

/// The one steer of `ticked` into `thread`'s `turn`: the lapse of `item`,
/// word for word, from the hub, and only for that turn.
fn assert_told_for_the_turn_alone(ticked: &[Event], thread: &ThreadId, turn: &TurnId, item: &ItemId, case: &str) {
    assert_eq!(events_of(ticked, EventKind::ItemLeaseLapsed).len(), 1, "{case}: the premise: the lease lapsed");
    let steered: Vec<&Event> = events_of(ticked, EventKind::ThreadSteered).into_iter().filter(|e| e.row.id == thread.as_str()).collect();
    assert_eq!(steered.len(), 1, "{case}: {steered:?}");
    let detail = &steered[0].detail;
    assert_eq!(detail["ephemeral"], true, "{case}: only for the turn that runs: {detail}");
    assert_eq!(detail["turn"], json!(turn), "{case}: {detail}");
    assert_eq!(detail["by"], json!(Actor::Hub), "{case}: {detail}");
    assert_eq!(detail["attached"], false, "{case}: {detail}");
    assert!(detail["message"].as_str().is_some_and(|id| id.starts_with(TOLD)), "{case}: {detail}");
    let said = format!(
        "What happened:\n- Lease lapsed: your lease on `{item}` (Count the files) lapsed and nobody holds it now. If you are still working on it, claim it again (`item_claim`) and keep renewing it; otherwise stop."
    );
    assert_eq!(detail["text"], said.as_str(), "{case}");
    assert!(events_of(ticked, EventKind::ThreadMessageQueued).iter().all(|e| e.row.id != thread.as_str()), "{case}: queued nothing");
}

/// A running turn is steered the lapse, for that turn alone.
#[test]
fn a_running_turn_is_told_of_the_lapse_for_itself_alone() {
    let mut w = World::new();
    let (worker, item) = worker_on(&mut w, 30 * MINUTE);
    let turn = runs(&mut w, &worker);
    w.pass(31 * MINUTE);
    let ticked = w.tick();
    assert_told_for_the_turn_alone(&ticked, &worker, &turn, &item, "nothing queued");
    assert_eq!(queue_of(&w, &worker), json!([]));
}

/// What the thread was told before and has not read yet (a told message, a
/// steer folded back, a message its failed turn put back) waits as it was:
/// the lapse neither joins it nor queues behind it, and is steered all the
/// same.
#[test]
fn a_lapse_is_never_queued_behind_what_the_thread_was_told_before() {
    for prefix in [TOLD, FOLDED, FAILED] {
        let mut w = World::new();
        let (worker, item) = worker_on(&mut w, 30 * MINUTE);
        match prefix {
            TOLD => told_before(&mut w, &worker),
            _ => {
                let failed = prefix == FAILED;
                let back = SteerFolded { front: failed, failed, ..SteerFolded::plain(worker.clone(), "What happened:\n- An answer came".into(), Actor::Hub, Vec::new(), None) };
                w.hub(Command::HubSteerFolded(back)).unwrap();
            }
        }
        let turn = runs(&mut w, &worker);
        let before = queue_of(&w, &worker);
        assert_eq!(before.as_array().map(Vec::len), Some(1), "{prefix}: the premise: one message waits: {before}");
        assert!(before[0]["id"].as_str().is_some_and(|id| id.starts_with(prefix)), "{prefix}: the premise: {before}");
        w.pass(31 * MINUTE);
        let ticked = w.tick();
        assert_told_for_the_turn_alone(&ticked, &worker, &turn, &item, prefix);
        assert_eq!(queue_of(&w, &worker), before, "{prefix}: its queue as it was");
    }
}

/// Queues `worker`, warm with a job of its own under way, a line it is told
/// ([`TOLD`]): another claim of its taken by the member.
fn told_before(w: &mut World, worker: &ThreadId) {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Integrated,
            plugin: "boat.dev".into(),
            name: None,
            credential: Some("boat-api-key".into()),
            fields: None,
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: true,
            capabilities: None,
        }),
    );
    w.ok(
        World::agent(worker),
        Command::JobStart(JobStart {
            secret_ask: None,
            secrets: Default::default(),
            id: None,
            thread: worker.clone(),
            command: "cargo test --locked".into(),
            place: None,
            sandbox: Some(JobSandbox::default()),
            notify_on_end: None,
            node: None,
            folder: None,
            if_allowed: false,
        }),
    );
    let project = row_of(w, worker).project.expect("its project");
    let outcome = w.outcome(&project, "More work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let taken = task(w, &outcome, &workhorse, "Count the folders");
    claim(w, worker, &taken, 50 * HOUR);
    let hold: Command = serde_json::from_value(json!({ "name": "item.hold", "args": { "item": taken, "holder": { "kind": "outside", "who": "Reviewer" } } })).unwrap();
    w.ok(w.member(), hold);
}

/// A thread whose turn failed is neither steered nor queued anything for a
/// lapse: it stays failed.
#[test]
fn a_failed_thread_is_told_nothing_of_a_lapse() {
    let mut w = World::new();
    let (worker, _) = worker_on(&mut w, 2 * MINUTE);
    let turn = runs(&mut w, &worker);
    w.hub(Command::HubTurnEnd(TurnEnd { thread: worker.clone(), turn: Some(turn), how: HowEnded::Failed, reason: Some("429 Too Many Requests".into()) })).unwrap();
    let before = row_of(&w, &worker);
    w.pass(3 * MINUTE);
    let ticked = w.tick();
    assert_eq!(events_of(&ticked, EventKind::ItemLeaseLapsed).len(), 1, "the premise: the lease lapsed");
    let told = [EventKind::ThreadSteered, EventKind::ThreadMessageQueued];
    assert!(ticked.iter().all(|e| !(told.contains(&e.kind) && e.row.id == worker.as_str())), "{ticked:?}");
    let after = row_of(&w, &worker);
    assert_eq!((after.state, &after.queued.len()), (before.state, &before.queued.len()));
}
