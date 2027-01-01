//! No new worker is started on an item that still waits on something
//! open, and no thread but the Hive thread placing an item mid-turn starts
//! a worker on it or hands it on meanwhile: `thread.create {claim_item}`
//! refuses an item with open waits (an item, a hold, a time, an event), as
//! a dispatch pass does (`item.claim` stays a thread's own call, but for
//! an item held for a member's go, which no thread claims for itself), and
//! `thread.create {claim_item}`, `item.hold`, `item.batch` (`hold`,
//! `dispatch`), `item.wait`, `wait.add`, `wait.remove`, `hold.set`, a
//! thread's `hold.release`, a Hive thread's `item.park` and its own
//! `item.claim` refuse an item another running Hive thread is placing
//! (`placing_active`), whose reservation no rival's act takes over. The
//! refusal changes nothing: no thread is made, no event told, the record's
//! revision kept.
//!
//! What stays open: a thread claiming a waiting item for itself, the live
//! claim holder renewing (or re-claiming) after it added a wait, a member
//! naming the live holder, the Hive thread that is placing the item and
//! its helpers, a worker claiming for itself, and a member. Once
//! the wait resolves or is removed, or the placing thread's turn ends, the
//! claim or hand-on goes through. A caller kept from the item by a sealed
//! wall is told it is not there, word for word as for a missing one.
//!
//! `itm_01MA7REC8RPW0J7QCYB7N39QSD` (`bugs/triage #32493`).
//!
//! Run with `cargo test -p pill-record --test claims claim_waits_and_placing::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::RecordStore;

const WAITING: &str = "the item waits on something still open; resolve or remove its open waits before claiming it";
/// Said after the placing thread's id: every caller here sees it.
const PLACING: &str = "is placing this item right now; do not retry this turn — claim a different item";
const GO: &str = "the item is held waiting for a member's go; wait for the hold to be released before claiming it";
const YOUR_GO: &str = "this item is held waiting for your go; release the hold first before claiming it";
const GHOST_ITEM: &str = "itm_01JD0000000000000000000000";

// ------------------------------------------------------------ helpers

fn thread_row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn thread_count(w: &World) -> usize {
    w.store.all::<Thread>().unwrap().len()
}

fn claimer(w: &World, item: &ItemId) -> Option<ThreadId> {
    w.item(item).claim.map(|c| c.thread)
}

fn snapshot(w: &World, item: &ItemId) -> serde_json::Value {
    serde_json::to_value(w.item(item)).unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

/// Starts a thread's turn: it runs, or waits for room (a sealed project's
/// turn waits for a place), which `placing_active` counts alike.
fn run(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Place the work".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let started = w.hub(wants(thread)).unwrap();
    assert!(matches!(started.output, Output::Started | Output::Queued { .. }), "{:?}", started.output);
    for message in thread_row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
    assert!(matches!(thread_row(w, thread).state, ThreadState::Running | ThreadState::Queued), "the premise: it runs");
}

fn end(w: &mut World, thread: &ThreadId) {
    let turn = thread_row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert!(!matches!(thread_row(w, thread).state, ThreadState::Running | ThreadState::Queued), "the premise: its turn ended");
}

/// A project, its outcome, its workhorse role and its Hive role.
fn launch(w: &mut World) -> (ProjectId, OutcomeId, RoleId, RoleId) {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.project_role(&project, ProjectRole::Hive);
    (project, outcome, workhorse, hive)
}

/// An item the member files for the workhorse that the hub leaves alone
/// (`auto_dispatch: false`), with these waits.
fn filed(w: &mut World, outcome: &OutcomeId, title: &str, workhorse: &RoleId, waits: Vec<WaitOn>) -> ItemId {
    let mut file = item_under(outcome, title);
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    file.auto_dispatch = Some(false);
    file.waits_on = waits.into_iter().map(|on| NewWait { on, stuck_after: None, when: None, on_skip: Default::default() }).collect();
    let by = w.member();
    let (item, _) = w.file(by, file);
    assert_eq!(claimer(w, &item), None, "the premise: unclaimed");
    item
}

fn start_on(project: &ProjectId, role: &RoleId, item: &ItemId, title: &str) -> Command {
    let mut create = new_thread(Some(project), title);
    create.role = Some(role.clone());
    create.claim_item = Some(item.clone());
    Command::ThreadCreate(create)
}

fn claim_cmd(item: &ItemId, thread: Option<&ThreadId>) -> Command {
    Command::ItemClaim(ItemClaim { item: item.clone(), thread: thread.cloned(), lease: HOUR })
}

fn hold_cmd(item: &ItemId, holder: Holder, auto_dispatch: Option<bool>) -> Command {
    Command::ItemHold(ItemHold { retention_sources: Default::default(), clear_target: false, target: None, item: item.clone(), holder, note: Some("Next".into()), epoch: None, auto_dispatch, handoff: None, handoff_post: None })
}

fn wait_add(item: &ItemId, on: WaitOn) -> Command {
    Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on, why: "after that".into(), stuck_after: None })
}

fn wait_remove(item: &ItemId, on: WaitOn) -> Command {
    Command::WaitRemove(WaitRemove { waiter: Waiter::Item { item: item.clone() }, on })
}

fn conflict_says(refused: &Rejected, words: &str, what: &str) {
    assert!(matches!(refused, Rejected::Conflict { .. }), "{what}: refused as {refused:?}, not as a conflict");
    assert!(refused.to_string().contains(words), "{what}: {refused} does not say `{words}`");
}

/// Sends a command that must be refused as a conflict saying `words`, and
/// checks it changed nothing: the item, the threads and the revision. One
/// held back by a placing thread is told which.
fn refused_cleanly(w: &mut World, actor: Actor, command: Command, item: &ItemId, words: &str, what: &str) {
    let (before, threads, rev) = (snapshot(w, item), thread_count(w), w.store.revision());
    let refused = w.refused(actor, command);
    conflict_says(&refused, words, what);
    if words == PLACING {
        let placing = w.item(item).placing.expect("the premise: a thread is placing it");
        conflict_says(&refused, &format!("{placing} {PLACING}"), what);
        // Nobody is woken when the placing ends, so it never says to wait.
        conflict_says(&refused, "do not retry this turn", what);
        assert!(!refused.to_string().contains("wait for"), "{what}: {refused} says to wait");
    }
    assert_eq!(snapshot(w, item), before, "{what}: the item is as it was");
    assert_eq!(thread_count(w), threads, "{what}: no thread was made");
    assert_eq!(w.store.revision(), rev, "{what}: nothing was written");
}

fn batch(project: &ProjectId, action: BatchAction, items: Vec<ItemId>, role: Option<&RoleId>) -> Command {
    Command::ItemBatch(ItemBatch {
        retention_sources: Default::default(),
        project: Some(project.clone()),
        action,
        items,
        role: role.cloned(),
        lease_ms: None,
        reason: None,
        recheck_condition: None,
        auto_dispatch: None,
        note: None,
        prompt: None,
        target: None,
    })
}

/// The one result of a one-item batch.
fn batched(applied: &Applied) -> BatchResult {
    match &applied.output {
        Output::Batched { results, .. } => {
            assert_eq!(results.len(), 1, "{results:?}");
            results[0].clone()
        }
        other => panic!("a batch gave {other:?}"),
    }
}

fn ledger(w: &World, project: &ProjectId) -> serde_json::Value {
    serde_json::to_value(&w.store.find::<Project>(project.as_str()).unwrap().unwrap().check_in_ledger).unwrap()
}

fn item_wait(item: &ItemId, on: Vec<WaitOn>, replace: bool) -> Command {
    Command::ItemWait(ItemWait { item: item.clone(), on: on.into_iter().map(|on| NewWait { on, stuck_after: None, when: None, on_skip: Default::default() }).collect(), replace })
}

/// A Hive-role helper the placing thread starts under it.
fn helper_of(w: &mut World, project: &ProjectId, parent: &ThreadId, hive_role: &RoleId) -> ThreadId {
    let mut create = new_thread(Some(project), "Helps place");
    create.role = Some(hive_role.clone());
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    made(&w.ok(World::agent(parent), Command::ThreadCreate(create)))
}

// ------------------------------------------------------------ open waits

/// `thread.create {claim_item}` on an item that waits on another item, a
/// member's go, a time or an event is refused whole; once the wait resolves
/// or is removed, the same create starts its worker on it.
#[test]
fn a_new_worker_never_claims_an_item_that_still_waits() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let hive = w.hive(&project);
    let first = filed(&mut w, &outcome, "Draft the copy", &workhorse, Vec::new());

    // On an item.
    let after_item = filed(&mut w, &outcome, "Lay out the copy", &workhorse, vec![WaitOn::Item { item: first.clone() }]);
    refused_cleanly(&mut w, World::agent(&hive), start_on(&project, &workhorse, &after_item, "Lay out"), &after_item, WAITING, "waits on an item");
    w.close(&first, "Drafted.");
    assert!(w.item(&after_item).open_waits().next().is_none(), "the premise: resolved");
    let worker: ThreadId = made(&w.ok(World::agent(&hive), start_on(&project, &workhorse, &after_item, "Lay out")));
    assert_eq!(claimer(&w, &after_item), Some(worker));

    // On a member's go.
    let on_go = filed(&mut w, &outcome, "Send to print", &workhorse, Vec::new());
    let by = w.member();
    let go: HoldId = made(&w.ok(by, Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "waits for a go".into(), releases: Releases::Go { member: None }, items: vec![on_go.clone()] })));
    assert!(w.item(&on_go).open_waits().any(|x| x.on == WaitOn::Hold { hold: go.clone() }), "the premise: it waits on the go");
    refused_cleanly(&mut w, World::agent(&hive), start_on(&project, &workhorse, &on_go, "Print"), &on_go, WAITING, "waits on a member's go");
    let by = w.member();
    w.ok(by, Command::HoldRelease(OnHold { hold: go }));
    assert!(w.item(&on_go).open_waits().next().is_none(), "the premise: released");
    let worker: ThreadId = made(&w.ok(World::agent(&hive), start_on(&project, &workhorse, &on_go, "Print")));
    assert_eq!(claimer(&w, &on_go), Some(worker));

    // On a time.
    let at = w.now + HOUR;
    let on_time = filed(&mut w, &outcome, "Post the launch", &workhorse, vec![WaitOn::Time { at }]);
    refused_cleanly(&mut w, World::agent(&hive), start_on(&project, &workhorse, &on_time, "Post"), &on_time, WAITING, "waits on a time");
    w.pass(2 * HOUR);
    w.tick();
    assert!(w.item(&on_time).open_waits().next().is_none(), "the premise: its time came");
    let worker: ThreadId = made(&w.ok(World::agent(&hive), start_on(&project, &workhorse, &on_time, "Post")));
    assert_eq!(claimer(&w, &on_time), Some(worker));

    // On an event, removed by the member.
    let event = WaitOn::Event { pattern: "deploy.done".into() };
    let on_event = filed(&mut w, &outcome, "Announce", &workhorse, vec![event.clone()]);
    refused_cleanly(&mut w, World::agent(&hive), start_on(&project, &workhorse, &on_event, "Announce"), &on_event, WAITING, "waits on an event");
    let by = w.member();
    w.ok(by, wait_remove(&on_event, event));
    assert!(w.item(&on_event).open_waits().next().is_none(), "the premise: removed");
    let worker: ThreadId = made(&w.ok(World::agent(&hive), start_on(&project, &workhorse, &on_event, "Announce")));
    assert_eq!(claimer(&w, &on_event), Some(worker));
}

/// `item.claim` stays a thread's own call on a waiting item (work queued
/// behind an overlap, or taken up before its wait resolves): it is never
/// refused for the wait. The live holder that added a wait claims it again
/// and renews it, and a member naming the live holder renews it too. A new
/// worker taking over a lapsed claim on a waiting item is refused.
#[test]
fn a_thread_still_claims_a_waiting_item_for_itself_but_no_new_worker_takes_it_over() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let hive = w.hive(&project);
    let worker = w.thread(Some(&project), "Writer");
    let event = WaitOn::Event { pattern: "copy.approved".into() };

    // Unclaimed and waiting on an event or an item: a thread claims it for
    // itself.
    let waiting = filed(&mut w, &outcome, "Polish the copy", &workhorse, vec![event.clone()]);
    w.claim(&worker, &waiting, HOUR).expect("a thread claims an item waiting on an event for itself");
    assert_eq!(claimer(&w, &waiting), Some(worker.clone()));
    let behind = filed(&mut w, &outcome, "Proof the copy", &workhorse, vec![WaitOn::Item { item: waiting.clone() }]);
    w.claim(&worker, &behind, HOUR).expect("a thread claims an item waiting on an item for itself");
    assert_eq!(claimer(&w, &behind), Some(worker.clone()));

    // Held live, then waiting: its holder keeps it.
    let held = filed(&mut w, &outcome, "Write the copy", &workhorse, Vec::new());
    w.claim(&worker, &held, HOUR).expect("the worker claims it");
    w.ok(World::agent(&worker), wait_add(&held, event.clone()));
    assert!(w.item(&held).open_waits().next().is_some(), "the premise: it waits");
    w.claim(&worker, &held, 2 * HOUR).expect("the live holder claims it again");
    w.renew(&worker, &held, 2 * HOUR).expect("the live holder renews it");
    let by = w.member();
    w.ok(by, claim_cmd(&held, Some(&worker)));
    assert_eq!(claimer(&w, &held), Some(worker.clone()));

    // Its lease lapses while it waits: no new worker takes it over.
    w.pass(3 * HOUR);
    refused_cleanly(&mut w, World::agent(&hive), start_on(&project, &workhorse, &held, "Take over"), &held, WAITING, "a new worker taking over a lapsed claim on a waiting item");
}

fn go_hold(w: &mut World, member: Option<MemberId>, item: &ItemId) -> HoldId {
    let by = w.member();
    made(&w.ok(by, Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "waits for a go".into(), releases: Releases::Go { member }, items: vec![item.clone()] })))
}

/// A thread never claims for itself an item held for a member's go, any
/// member's or a named one's, told so without naming the hold or the
/// member; once the member releases it, the claim goes through. Its live
/// holder keeps renewing it when a go hold is put on it mid-claim.
#[test]
fn a_thread_never_claims_an_item_held_for_a_members_go() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Writer");
    let owner = w.owner.clone();
    for (what, member) in [("any member's go", None), ("a named member's go", Some(owner))] {
        let item = filed(&mut w, &outcome, "Send to print", &workhorse, Vec::new());
        let go = go_hold(&mut w, member, &item);
        refused_cleanly(&mut w, World::agent(&worker), claim_cmd(&item, None), &item, GO, what);
        let refused = w.refused(World::agent(&worker), claim_cmd(&item, Some(&worker)));
        conflict_says(&refused, GO, what);
        assert!(!refused.to_string().contains(go.as_str()) && !refused.to_string().contains(w.owner.as_str()), "{what}: {refused} names the hold or the member");
        let by = w.member();
        w.ok(by, Command::HoldRelease(OnHold { hold: go }));
        w.claim(&worker, &item, HOUR).expect("claimed once the go is given");
        assert_eq!(claimer(&w, &item), Some(worker.clone()), "{what}");
    }

    // Held live, then put on a go hold: its holder keeps it.
    let held = filed(&mut w, &outcome, "Write the copy", &workhorse, Vec::new());
    w.claim(&worker, &held, HOUR).expect("the worker claims it");
    go_hold(&mut w, None, &held);
    assert!(w.item(&held).open_waits().next().is_some(), "the premise: it waits on the go");
    w.claim(&worker, &held, 2 * HOUR).expect("the live holder claims it again");
    w.renew(&worker, &held, 2 * HOUR).expect("the live holder renews it");
    assert_eq!(claimer(&w, &held), Some(worker));
}

/// A test's own folder for its store, taken away when the test ends.
struct TempDb {
    dir: std::path::PathBuf,
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A store on disk, so a second member can be added to it: bound as
/// `let (db, w)`, the world is dropped before the folder.
fn on_disk() -> (TempDb, World) {
    let dir = std::env::temp_dir().join(format!("pill-claim-waits-{}-{}", std::process::id(), ulid::Ulid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let db = TempDb { dir };
    let w = World::with(pill_record::SqliteStore::open(db.dir.join("record.db")).expect("the store opens"));
    (db, w)
}

/// A member of the workspace who is not its owner.
fn add_member(w: &World, db: &TempDb, name: &str) -> MemberId {
    let id = MemberId::from_ulid(ulid::Ulid::new());
    let raw = rusqlite::Connection::open(db.dir.join("record.db")).unwrap();
    raw.execute(
        "INSERT INTO r_member (id, rev, created_rev, gone, body, revoked) \
         SELECT ?1, rev, created_rev, 0, json_set(body, '$.id', ?1, '$.role', 'member', '$.name', ?3), revoked FROM r_member WHERE id = ?2",
        rusqlite::params![id.as_str(), w.owner.as_str(), name],
    )
    .unwrap();
    assert_eq!(w.store.find::<Member>(id.as_str()).unwrap().map(|m| m.role), Some(MemberRole::Member), "the premise: {name} is a member");
    id
}

/// A member's `item.claim` naming a thread on an item held for a go that
/// member may give is told to release the hold first (a claim never
/// stands in for the go); a member whose go it is not, and a thread, are
/// told to wait, without naming the hold or the member. Released, the
/// member's claim goes through.
#[test]
fn a_member_who_may_give_the_go_is_told_to_release_the_hold_first() {
    let (db, mut w) = on_disk();
    let bob = add_member(&w, &db, "Bob");
    let (project, outcome, workhorse, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Writer");
    let owner = w.owner.clone();
    let as_owner = w.member();
    let as_bob = Actor::Member { member: bob.clone() };

    // Any member's go: the owner and Bob may each give it.
    let any = filed(&mut w, &outcome, "Send to print", &workhorse, Vec::new());
    let go = go_hold(&mut w, None, &any);
    for (who, actor) in [("the owner", as_owner.clone()), ("Bob", as_bob.clone())] {
        refused_cleanly(&mut w, actor, claim_cmd(&any, Some(&worker)), &any, YOUR_GO, &format!("{who} on any member's go"));
    }
    refused_cleanly(&mut w, World::agent(&worker), claim_cmd(&any, None), &any, GO, "a thread on any member's go");

    // The owner's go: the owner is told to release it, Bob to wait.
    let named = filed(&mut w, &outcome, "Sign the contract", &workhorse, Vec::new());
    let owners = go_hold(&mut w, Some(owner.clone()), &named);
    refused_cleanly(&mut w, as_owner.clone(), claim_cmd(&named, Some(&worker)), &named, YOUR_GO, "the owner on the owner's go");
    let refused = w.refused(as_bob, claim_cmd(&named, Some(&worker)));
    conflict_says(&refused, GO, "Bob on the owner's go");
    let said = refused.to_string();
    assert!(!said.contains(owners.as_str()) && !said.contains(owner.as_str()), "Bob on the owner's go: {said} names the hold or the member");
    assert_eq!(claimer(&w, &named), None);

    // Released: the member's claim goes through.
    w.ok(as_owner.clone(), Command::HoldRelease(OnHold { hold: go }));
    w.ok(as_owner.clone(), claim_cmd(&any, Some(&worker)));
    assert_eq!(claimer(&w, &any), Some(worker.clone()));
    w.ok(as_owner.clone(), Command::HoldRelease(OnHold { hold: owners }));
    w.ok(as_owner, claim_cmd(&named, Some(&worker)));
    assert_eq!(claimer(&w, &named), Some(worker));
}

/// `item.file {claim, waits_on}` still files a waiting item claimed.
#[test]
fn filing_a_waiting_item_claimed_is_unchanged() {
    let mut w = World::new();
    let (project, outcome, _, _) = launch(&mut w);
    let worker = w.thread(Some(&project), "Writer");
    let mut file = item_under(&outcome, "Track the review");
    file.waits_on = vec![NewWait { on: WaitOn::Event { pattern: "review.done".into() }, stuck_after: None, when: None, on_skip: Default::default() }];
    file.claim = Some(NewClaim { thread: None, lease: HOUR });
    let (item, _) = w.file(World::agent(&worker), file);
    assert_eq!(claimer(&w, &item), Some(worker));
    assert!(w.item(&item).open_waits().next().is_some());
}

// ------------------------------------------------------------ concurrent Hive threads

/// Two Hive threads run at once. One consolidates B behind A (a wait on A,
/// held on Hive with the hub off): the other neither hands B on nor starts
/// a worker on it.
#[test]
fn a_rival_hive_thread_never_takes_an_item_consolidated_mid_turn() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    assert_eq!(thread_row(&w, &h2).role.as_ref(), Some(&hive_role), "the premise: both are Hive");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let a = filed(&mut w, &outcome, "A", &workhorse, Vec::new());
    let b = filed(&mut w, &outcome, "B", &workhorse, Vec::new());

    w.ok(World::agent(&h1), wait_add(&b, WaitOn::Item { item: a.clone() }));
    w.ok(World::agent(&h1), hold_cmd(&b, Holder::Agent { role: Some(hive_role.clone()) }, Some(false)));
    assert_eq!(w.item(&b).placing, Some(h1.clone()), "the premise: H1 is placing B");

    refused_cleanly(&mut w, World::agent(&h2), hold_cmd(&b, Holder::Agent { role: Some(workhorse.clone()) }, None), &b, PLACING, "H2's item.hold");
    // Held for Hive now, so H2 starts it in Hive's role: past the role
    // check, its open wait refuses it.
    refused_cleanly(&mut w, World::agent(&h2), start_on(&project, &hive_role, &b, "B"), &b, WAITING, "H2's thread.create {claim_item}");
    assert_eq!(claimer(&w, &b), None);
    assert_eq!(w.item(&b).holder, Holder::Agent { role: Some(hive_role) }, "B is held as H1 left it");
}

/// Two Hive threads run at once and one hands an item on with no wait:
/// while it runs, the other neither hands it on nor starts a worker on it;
/// the placing thread itself, a worker claiming for itself and the member
/// go on; once the placing thread's turn ends, the other goes on too.
#[test]
fn only_the_placing_hive_thread_acts_on_an_item_until_its_turn_ends() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    let d = filed(&mut w, &outcome, "D", &workhorse, Vec::new());
    let e = filed(&mut w, &outcome, "E", &workhorse, Vec::new());
    let f = filed(&mut w, &outcome, "F", &workhorse, Vec::new());
    for item in [&c, &d, &e, &f] {
        w.ok(World::agent(&h1), hold_cmd(item, Holder::Agent { role: Some(workhorse.clone()) }, None));
        assert_eq!(w.item(item).placing, Some(h1.clone()), "the premise: H1 is placing it");
        assert!(w.item(item).open_waits().next().is_none(), "the premise: no waits");
    }

    // H2 is refused, cleanly.
    refused_cleanly(&mut w, World::agent(&h2), hold_cmd(&c, Holder::Agent { role: Some(workhorse.clone()) }, None), &c, PLACING, "H2's item.hold");
    refused_cleanly(&mut w, World::agent(&h2), start_on(&project, &workhorse, &c, "C"), &c, PLACING, "H2's thread.create {claim_item}");

    // H1 goes on.
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse.clone()) }, None));
    assert_eq!(w.item(&c).placing, Some(h1.clone()));
    // A worker claims for itself: never held back by H1's turn.
    let worker = w.thread(Some(&project), "Writer");
    w.claim(&worker, &f, HOUR).expect("a worker claims for itself");
    assert_eq!(claimer(&w, &f), Some(worker));
    // The member goes on.
    let by = w.member();
    w.ok(by, hold_cmd(&d, Holder::Agent { role: Some(workhorse.clone()) }, None));
    // H1 starts its own.
    let made_d: ThreadId = made(&w.ok(World::agent(&h1), start_on(&project, &workhorse, &d, "D")));
    assert_eq!(claimer(&w, &d), Some(made_d));

    // H1's turn ends: H2 goes on.
    end(&mut w, &h1);
    assert_eq!(claimer(&w, &c), None, "the premise: C left to place (the hub is off for it)");
    let made_c: ThreadId = made(&w.ok(World::agent(&h2), start_on(&project, &workhorse, &c, "C")));
    assert_eq!(claimer(&w, &c), Some(made_c));
    assert_eq!(claimer(&w, &e), None);
    w.ok(World::agent(&h2), hold_cmd(&e, Holder::Agent { role: Some(workhorse) }, Some(false)));
    assert_eq!(w.item(&e).placing, Some(h2), "H2 is placing it now");
}

/// Review 1 P1-1: `item.batch {hold}` is `item.hold`'s twin. A rival Hive
/// thread's batch hold of an item H1 is placing is refused (`placing`)
/// before the ledger or the item changes: its holder, hub switch, note and
/// reservation stay H1's, and H2 still starts no worker on it. H1 is never
/// locked out.
#[test]
fn a_rival_hive_batch_hold_never_takes_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "the premise: H1 is placing C");

    let (before, threads, book) = (snapshot(&w, &c), thread_count(&w), ledger(&w, &project));
    let mut rival = batch(&project, BatchAction::Hold, vec![c.clone()], Some(&hive_role));
    if let Command::ItemBatch(b) = &mut rival {
        b.auto_dispatch = Some(true);
        b.reason = Some("Mine now".into());
        b.recheck_condition = Some("When H2 says".into());
        b.note = Some("H2's note".into());
    }
    let result = batched(&w.ok(World::agent(&h2), rival));
    assert!(!result.ok, "H2's batch hold: {result:?}");
    assert_eq!(result.code.as_deref(), Some("placing"), "{result:?}");
    assert_eq!(snapshot(&w, &c), before, "C is as H1 left it: holder, hub switch, note, reservation");
    assert_eq!(ledger(&w, &project), book, "the check-in ledger is as it was");
    assert_eq!(thread_count(&w), threads);
    assert_eq!(w.item(&c).placing, Some(h1.clone()));
    refused_cleanly(&mut w, World::agent(&h2), start_on(&project, &workhorse, &c, "C"), &c, PLACING, "H2's thread.create {claim_item} after its batch hold");

    // H1 is not locked out.
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()));
    let started: ThreadId = made(&w.ok(World::agent(&h1), start_on(&project, &workhorse, &c, "C")));
    assert_eq!(claimer(&w, &c), Some(started));
}

/// Review 1 P1-1 / Step 3 (c): while H1 places B behind A, a rival Hive
/// thread neither drops nor clears B's waits (`item.wait {replace}`,
/// `wait.remove`) nor adds one. And no rival's act on B takes over H1's
/// reservation: H2 closing A resolves B's wait, yet B stays H1's to place
/// and H2 starts no worker on it.
#[test]
fn a_rival_hive_never_touches_the_waits_or_reservation_of_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let a = filed(&mut w, &outcome, "A", &workhorse, Vec::new());
    let b = filed(&mut w, &outcome, "B", &workhorse, Vec::new());
    let on_a = WaitOn::Item { item: a.clone() };
    w.ok(World::agent(&h1), wait_add(&b, on_a.clone()));
    w.ok(World::agent(&h1), hold_cmd(&b, Holder::Agent { role: Some(hive_role.clone()) }, Some(false)));
    assert_eq!(w.item(&b).placing, Some(h1.clone()), "the premise: H1 is placing B");

    refused_cleanly(&mut w, World::agent(&h2), item_wait(&b, Vec::new(), true), &b, PLACING, "H2's item.wait {replace, on: []}");
    refused_cleanly(&mut w, World::agent(&h2), item_wait(&b, vec![WaitOn::Event { pattern: "copy.approved".into() }], false), &b, PLACING, "H2's item.wait adding a wait");
    refused_cleanly(&mut w, World::agent(&h2), wait_remove(&b, on_a.clone()), &b, PLACING, "H2's wait.remove");
    let open: Vec<WaitOn> = w.item(&b).open_waits().map(|w| w.on.clone()).collect();
    assert_eq!(open, vec![on_a.clone()], "B waits on A as H1 set it");

    // H2 closes A: B's wait resolves under H2's act, yet H1 keeps B.
    w.ok(
        World::agent(&h2),
        Command::ItemClose(ItemClose { retention_sources: Default::default(), item: a.clone(), proof: ProofOf::Manual { note: "Done".into() }, version: None, epoch: None, result: None, tags: Vec::new() }),
    );
    assert!(w.item(&b).open_waits().next().is_none(), "the premise: B's wait resolved");
    assert_eq!(w.item(&b).placing, Some(h1.clone()), "H2's act never takes over H1's reservation");
    refused_cleanly(&mut w, World::agent(&h2), start_on(&project, &hive_role, &b, "B"), &b, PLACING, "H2's thread.create {claim_item} once B is ready");

    // H1 goes on with its own waits.
    w.ok(World::agent(&h1), item_wait(&b, vec![WaitOn::Event { pattern: "copy.approved".into() }], true));
    assert_eq!(w.item(&b).placing, Some(h1));
}

/// Review 1 P2-1: a rival Hive thread claiming for itself an item H1 is
/// placing is refused (a claim would clear H1's reservation and let it
/// hand the item on); a worker claiming for itself goes on; once H1's turn
/// ends, H2's claim goes through.
#[test]
fn a_rival_hive_never_claims_for_itself_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    let d = filed(&mut w, &outcome, "D", &workhorse, Vec::new());
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(hive_role) }, Some(false)));
    w.ok(World::agent(&h1), hold_cmd(&d, Holder::Agent { role: Some(workhorse) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "the premise: H1 is placing C");
    assert_eq!(w.item(&d).placing, Some(h1.clone()), "the premise: H1 is placing D");

    refused_cleanly(&mut w, World::agent(&h2), claim_cmd(&c, None), &c, PLACING, "H2's item.claim");
    let worker = w.thread(Some(&project), "Writer");
    w.claim(&worker, &d, HOUR).expect("a worker claims for itself");
    assert_eq!(claimer(&w, &d), Some(worker));

    end(&mut w, &h1);
    w.claim(&h2, &c, HOUR).expect("H2 claims once H1's turn ends");
    assert_eq!(claimer(&w, &c), Some(h2));
}

/// Step 3 M2: one answer across `thread.create`, `item.batch {dispatch}`
/// and `item.batch {hold}`. A helper of the placing thread goes on in a
/// batch as with `thread.create`; the member is never held back; a rival
/// Hive thread is refused in both.
#[test]
fn a_batch_lets_the_placing_threads_helper_and_the_member_through() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let items: Vec<ItemId> = ["C", "D", "E", "F"].iter().map(|t| filed(&mut w, &outcome, t, &workhorse, Vec::new())).collect();
    for item in &items {
        w.ok(World::agent(&h1), hold_cmd(item, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
        assert_eq!(w.item(item).placing, Some(h1.clone()), "the premise: H1 is placing it");
    }
    let (c, d, e, f) = (&items[0], &items[1], &items[2], &items[3]);
    let helper = helper_of(&mut w, &project, &h1, &hive_role);

    // A rival Hive thread: refused in both.
    for action in [BatchAction::Hold, BatchAction::Dispatch] {
        let before = snapshot(&w, c);
        let role = (action == BatchAction::Hold).then_some(&workhorse);
        let result = batched(&w.ok(World::agent(&h2), batch(&project, action, vec![c.clone()], role)));
        assert_eq!((result.ok, result.code.as_deref()), (false, Some("placing")), "H2's {action:?}: {result:?}");
        assert_eq!(snapshot(&w, c), before, "H2's {action:?} changed nothing");
    }

    // H1's helper: goes on in both.
    let held = batched(&w.ok(World::agent(&helper), batch(&project, BatchAction::Hold, vec![c.clone()], Some(&workhorse))));
    assert!(held.ok, "the helper's batch hold: {held:?}");
    let sent = batched(&w.ok(World::agent(&helper), batch(&project, BatchAction::Dispatch, vec![d.clone()], None)));
    assert!(sent.ok, "the helper's batch dispatch: {sent:?}");
    assert!(claimer(&w, d).is_some(), "the helper's dispatch started D");

    // The member: never held back.
    let by = w.member();
    let held = batched(&w.ok(by.clone(), batch(&project, BatchAction::Hold, vec![e.clone()], Some(&workhorse))));
    assert!(held.ok, "the member's batch hold: {held:?}");
    let sent = batched(&w.ok(by, batch(&project, BatchAction::Dispatch, vec![f.clone()], None)));
    assert!(sent.ok, "the member's batch dispatch: {sent:?}");
    assert!(claimer(&w, f).is_some(), "the member's dispatch started F");
}

fn hold_set(items: Vec<ItemId>, releases: Releases) -> Command {
    Command::HoldSet(HoldSet { retention_sources: Default::default(), id: None, reason: "Parked for now".into(), releases, items })
}

fn hold_count(w: &World) -> usize {
    w.store.all::<Hold>().unwrap().len()
}

fn hold_row(w: &World, hold: &HoldId) -> Hold {
    w.store.find::<Hold>(hold.as_str()).unwrap().unwrap()
}

fn open_waits(w: &World, item: &ItemId) -> Vec<WaitOn> {
    w.item(item).open_waits().map(|w| w.on.clone()).collect()
}

/// Review 2 m1 (#47410): `wait.add` is `item.wait`'s twin. A rival Hive
/// thread adding a wait to an item H1 is placing is refused, its waits as
/// H1 left them; H1 adds its own; once H1's turn ends, H2's goes through.
#[test]
fn a_rival_hive_never_adds_a_wait_to_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let a = filed(&mut w, &outcome, "A", &workhorse, Vec::new());
    let b = filed(&mut w, &outcome, "B", &workhorse, Vec::new());
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    w.ok(World::agent(&h1), hold_cmd(&b, Holder::Agent { role: Some(hive_role) }, Some(false)));
    assert_eq!(w.item(&b).placing, Some(h1.clone()), "the premise: H1 is placing B");

    let on_a = WaitOn::Item { item: a.clone() };
    let on_c = WaitOn::Item { item: c.clone() };
    refused_cleanly(&mut w, World::agent(&h2), wait_add(&b, on_a.clone()), &b, PLACING, "H2's wait.add on an item");
    refused_cleanly(&mut w, World::agent(&h2), wait_add(&b, WaitOn::Event { pattern: "copy.approved".into() }), &b, PLACING, "H2's wait.add on an event");
    assert!(w.item(&b).waits_on.is_empty(), "B's waits are as H1 left them");

    // H1 goes on.
    w.ok(World::agent(&h1), wait_add(&b, on_a.clone()));
    assert_eq!(open_waits(&w, &b), vec![on_a.clone()]);
    assert_eq!(w.item(&b).placing, Some(h1.clone()));
    // H2 adding one H1 set already is refused all the same, told nothing of it.
    refused_cleanly(&mut w, World::agent(&h2), wait_add(&b, on_a.clone()), &b, PLACING, "H2's wait.add of a wait B has");

    // H1's turn ends: H2 goes on.
    end(&mut w, &h1);
    w.ok(World::agent(&h2), wait_add(&b, on_c.clone()));
    assert_eq!(open_waits(&w, &b), vec![on_a, on_c]);
}

/// Review 2 m1 (#47410): `hold.set` parks an item behind a new wait. A
/// rival Hive thread parking an item H1 is placing is refused whole: no
/// hold is made and no item (H2's own among them) waits. H1,
/// its helper and the member go on; once H1's turn ends, H2 does too.
#[test]
fn a_rival_hive_never_parks_an_item_mid_placement_behind_a_hold() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let a = filed(&mut w, &outcome, "A", &workhorse, Vec::new());
    let free = filed(&mut w, &outcome, "Free", &workhorse, Vec::new());
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "the premise: H1 is placing C");
    // H2 places Free itself: only C, H1's, holds H2's hold back.
    w.ok(World::agent(&h2), hold_cmd(&free, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
    assert_eq!(w.item(&free).placing, Some(h2.clone()), "the premise: H2 is placing Free");

    let later = Releases::Time { at: w.now + DAY };
    let on_a = Releases::Item { item: a.clone() };
    for (what, releases) in [("on a time", later.clone()), ("on an item", on_a.clone())] {
        let (holds, free_before) = (hold_count(&w), snapshot(&w, &free));
        refused_cleanly(&mut w, World::agent(&h2), hold_set(vec![free.clone(), c.clone()], releases), &c, PLACING, &format!("H2's hold.set {what}"));
        assert_eq!(hold_count(&w), holds, "H2's hold.set {what}: no hold was made");
        assert_eq!(snapshot(&w, &free), free_before, "H2's hold.set {what}: Free, H2's own and checked first, waits on nothing new");
    }
    assert!(w.item(&c).waits_on.is_empty(), "C waits on nothing");

    // H1, its helper and the member go on.
    let by_h1: HoldId = made(&w.ok(World::agent(&h1), hold_set(vec![c.clone()], later.clone())));
    let helper = helper_of(&mut w, &project, &h1, &hive_role);
    let by_helper: HoldId = made(&w.ok(World::agent(&helper), hold_set(vec![c.clone()], on_a.clone())));
    let by = w.member();
    let by_member: HoldId = made(&w.ok(by, hold_set(vec![c.clone()], later.clone())));
    let held: Vec<WaitOn> = [&by_h1, &by_helper, &by_member].into_iter().map(|hold| WaitOn::Hold { hold: hold.clone() }).collect();
    assert_eq!(open_waits(&w, &c), held);
    assert_eq!(w.item(&c).placing, Some(h1.clone()));

    // H1's turn ends: H2 goes on.
    end(&mut w, &h1);
    let by_h2: HoldId = made(&w.ok(World::agent(&h2), hold_set(vec![free.clone(), c.clone()], later)));
    assert_eq!(open_waits(&w, &free), vec![WaitOn::Hold { hold: by_h2.clone() }]);
    assert!(open_waits(&w, &c).contains(&WaitOn::Hold { hold: by_h2 }));
}

/// Review 2 m2 (#47410): `hold.release` clears a wait as `wait.remove`
/// does. A rival Hive thread releasing a hold (on a time or an item) that
/// an item H1 is placing waits on is refused: the hold stays active and
/// the item waits on it still. H1 releases its own; once H1's turn ends,
/// H2's release goes through. A member releasing a hold for a go over an
/// item H1 is placing is never held back.
#[test]
fn a_rival_hive_never_releases_a_hold_on_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, _) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let a = filed(&mut w, &outcome, "A", &workhorse, Vec::new());
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    let by = w.member();
    let on_time: HoldId = made(&w.ok(by.clone(), hold_set(vec![c.clone()], Releases::Time { at: w.now + DAY })));
    let on_item: HoldId = made(&w.ok(by.clone(), hold_set(vec![c.clone()], Releases::Item { item: a.clone() })));
    let mine: HoldId = made(&w.ok(by.clone(), hold_set(vec![c.clone()], Releases::Time { at: w.now + DAY })));
    let go = go_hold(&mut w, None, &c);
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "the premise: H1 is placing C");

    for (what, hold) in [("on a time", &on_time), ("on an item", &on_item)] {
        refused_cleanly(&mut w, World::agent(&h2), Command::HoldRelease(OnHold { hold: hold.clone() }), &c, PLACING, &format!("H2's hold.release {what}"));
        assert_eq!(hold_row(&w, hold).state, HoldState::Active, "H2's hold.release {what}: the hold stays");
        assert!(open_waits(&w, &c).contains(&WaitOn::Hold { hold: hold.clone() }), "H2's hold.release {what}: C waits on it still");
    }

    // H1 releases one; the member gives the go.
    w.ok(World::agent(&h1), Command::HoldRelease(OnHold { hold: mine.clone() }));
    assert_eq!(hold_row(&w, &mine).state, HoldState::Released);
    w.ok(by, Command::HoldRelease(OnHold { hold: go.clone() }));
    assert_eq!(hold_row(&w, &go).state, HoldState::Released, "the member's go is never held back");
    assert_eq!(open_waits(&w, &c), vec![WaitOn::Hold { hold: on_time.clone() }, WaitOn::Hold { hold: on_item.clone() }]);
    assert_eq!(w.item(&c).placing, Some(h1.clone()));

    // H1's turn ends: H2 goes on.
    end(&mut w, &h1);
    for hold in [&on_time, &on_item] {
        w.ok(World::agent(&h2), Command::HoldRelease(OnHold { hold: hold.clone() }));
        assert_eq!(hold_row(&w, hold).state, HoldState::Released);
    }
    assert!(open_waits(&w, &c).is_empty(), "C waits on nothing now");
}

fn park_cmd(item: &ItemId, until: Millis) -> Command {
    Command::ItemPark(ItemPark { item: item.clone(), until: Some(until), event: None, epoch: None })
}

/// Review 1 n1 (#49551): `item.park` clears the claim and the placing with
/// it, and `fence` lets a project's Hive through on an unclaimed item. A
/// rival Hive thread parking an item H1 is placing is refused, H1's
/// reservation intact; H1, its helper and the member park theirs; once
/// H1's turn ends, H2's park goes through.
#[test]
fn a_rival_hive_never_parks_an_item_mid_placement() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let items: Vec<ItemId> = ["C", "D", "E", "F"].iter().map(|t| filed(&mut w, &outcome, t, &workhorse, Vec::new())).collect();
    for item in &items {
        w.ok(World::agent(&h1), hold_cmd(item, Holder::Agent { role: Some(workhorse.clone()) }, Some(false)));
        assert_eq!(w.item(item).placing, Some(h1.clone()), "the premise: H1 is placing it");
    }
    let (c, d, e, f) = (&items[0], &items[1], &items[2], &items[3]);
    let later = w.now + DAY;

    refused_cleanly(&mut w, World::agent(&h2), park_cmd(c, later), c, PLACING, "H2's item.park");
    assert_eq!(w.item(c).placing, Some(h1.clone()), "H1's reservation is intact");
    assert_eq!(w.item(c).state, ItemState::Open, "C is not parked");

    // H1, its helper and the member go on.
    let helper = helper_of(&mut w, &project, &h1, &hive_role);
    w.ok(World::agent(&h1), park_cmd(d, later));
    w.ok(World::agent(&helper), park_cmd(e, later));
    let by = w.member();
    w.ok(by, park_cmd(f, later));
    for (who, item) in [("H1", d), ("H1's helper", e), ("the member", f)] {
        assert_eq!(w.item(item).state, ItemState::Later, "{who}'s park went through");
        assert_eq!(w.item(item).placing, None, "{who}'s park clears the placing");
    }

    // H1's turn ends: H2 goes on.
    end(&mut w, &h1);
    w.ok(World::agent(&h2), park_cmd(c, later));
    assert_eq!(w.item(c).state, ItemState::Later);
    assert_eq!(w.item(c).placing, None);
}

/// Review 1 m1 (#49551): only an item whose wait on the hold is still open
/// holds a rival's `hold.release` back. C's wait on X was removed before
/// H1 began placing C, so H2 releases X; and H1's helper releases a hold
/// (not for a go) on an item H1 is placing.
#[test]
fn a_hold_release_skips_a_cleared_wait_and_lets_the_placing_threads_helper_through() {
    let mut w = World::new();
    let (project, outcome, workhorse, hive_role) = launch(&mut w);
    let h1 = w.hive(&project);
    let h2 = w.discussion(&project, "Hive, too");
    run(&mut w, &h1);
    run(&mut w, &h2);
    let c = filed(&mut w, &outcome, "C", &workhorse, Vec::new());
    let by = w.member();
    let x: HoldId = made(&w.ok(by.clone(), hold_set(vec![c.clone()], Releases::Time { at: w.now + DAY })));
    let y: HoldId = made(&w.ok(by.clone(), hold_set(vec![c.clone()], Releases::Time { at: w.now + DAY })));
    let on_x = WaitOn::Hold { hold: x.clone() };
    let on_y = WaitOn::Hold { hold: y.clone() };
    w.ok(by, wait_remove(&c, on_x.clone()));
    assert_eq!(open_waits(&w, &c), vec![on_y.clone()], "the premise: C's wait on X is cleared");
    assert!(w.item(&c).waits_on.iter().any(|wait| wait.on == on_x), "the premise: C waited on X (the release's scan still finds C)");
    assert_eq!(hold_row(&w, &x).state, HoldState::Active, "the premise: X is still active");
    w.ok(World::agent(&h1), hold_cmd(&c, Holder::Agent { role: Some(workhorse) }, Some(false)));
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "the premise: H1 is placing C");

    // H2 releases X: C no longer waits on it.
    let released = w.ok(World::agent(&h2), Command::HoldRelease(OnHold { hold: x.clone() }));
    assert!(matches!(released.output, Output::Done), "{:?}", released.output);
    assert_eq!(hold_row(&w, &x).state, HoldState::Released, "H2's release of X went through");
    assert_eq!(w.item(&c).placing, Some(h1.clone()), "H1 still places C");

    // H2 is still kept from Y, which C waits on; H1's helper releases it.
    refused_cleanly(&mut w, World::agent(&h2), Command::HoldRelease(OnHold { hold: y.clone() }), &c, PLACING, "H2's hold.release of Y");
    let helper = helper_of(&mut w, &project, &h1, &hive_role);
    w.ok(World::agent(&helper), Command::HoldRelease(OnHold { hold: y.clone() }));
    assert_eq!(hold_row(&w, &y).state, HoldState::Released, "the helper's release of Y went through");
    assert!(open_waits(&w, &c).is_empty(), "C waits on nothing now");
    assert_eq!(w.item(&c).placing, Some(h1));
}

// ------------------------------------------------------------ sealed walls

fn seal(w: &mut World, project: &ProjectId) {
    let vault: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Clients".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: project.clone(), compartment: Some(vault) }));
}

fn reads_as_missing(kept: &Rejected, kept_id: &str, missing: &Rejected, what: &str) {
    for (refused, id) in [(kept, kept_id), (missing, GHOST_ITEM)] {
        match refused {
            Rejected::NotFound { row } => {
                assert_eq!(row.kind, RowKind::Item, "{what}: {refused:?}");
                assert_eq!(row.id, id, "{what}");
            }
            other => panic!("{what}: refused as {other:?}, not as no item"),
        }
    }
    assert_eq!(
        format!("{kept} | {kept:?}").replace(kept_id, "<id>"),
        format!("{missing} | {missing:?}").replace(GHOST_ITEM, "<id>"),
        "{what}: a sealed item and a missing one read apart"
    );
}

/// An item behind a sealed wall that waits and that its Hive is placing
/// reads to a thread outside as no item at all: neither the wait nor the
/// placing shows through.
#[test]
fn a_waiting_placed_item_behind_a_sealed_wall_reads_as_missing() {
    let mut w = World::new();
    let client = w.project("Client A");
    seal(&mut w, &client);
    let vault = w.outcome(&client, "Contracts");
    let workhorse = w.project_role(&client, ProjectRole::Workhorse);
    let secret = filed(&mut w, &vault, "Clause 9", &workhorse, vec![WaitOn::Event { pattern: "contract.signed".into() }]);
    let hive = w.hive(&client);
    run(&mut w, &hive);
    w.ok(World::agent(&hive), hold_cmd(&secret, Holder::Agent { role: Some(workhorse.clone()) }, None));
    assert_eq!(w.item(&secret).placing, Some(hive.clone()), "the premise: its Hive is placing it");
    let home = w.thread(None, "Setting up");
    let gone: ItemId = GHOST_ITEM.parse().unwrap();
    let start = |item: &ItemId| {
        let mut create = new_thread(None, "Look");
        create.claim_item = Some(item.clone());
        Command::ThreadCreate(create)
    };
    let before = (snapshot(&w, &secret), thread_count(&w));
    for (what, kept, missing) in [
        ("item.claim", claim_cmd(&secret, None), claim_cmd(&gone, None)),
        ("item.hold", hold_cmd(&secret, Holder::Agent { role: None }, None), hold_cmd(&gone, Holder::Agent { role: None }, None)),
        ("thread.create {claim_item}", start(&secret), start(&gone)),
    ] {
        let refused = w.refused(World::agent(&home), kept);
        let ghost = w.refused(World::agent(&home), missing);
        reads_as_missing(&refused, secret.as_str(), &ghost, what);
    }
    assert_eq!((snapshot(&w, &secret), thread_count(&w)), before, "the sealed item is as it was");
}
