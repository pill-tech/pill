//! An item closed, dropped or skipped by rule: its hidden worker lets go of
//! what other threads reported on it and no turn took yet, so a coordinator
//! that closes its item never takes turn after turn on its old backlog
//! (seen live: 67 messages, 403 KiB, all from before the close). What means
//! more than a report, and what comes after, stays.
//!
//! Run with `cargo test -p pill-record --test hive settled_item_backlog::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{CheckInRetention, SqliteStore, CHECK_IN_IDLE_GRACE, TOLD};

const SETTLED: &str = "its item was closed or dropped";

struct Desk {
    w: World,
    project: ProjectId,
    outcome: OutcomeId,
    peer: ThreadId,
}

fn desk() -> Desk {
    desk_in(World::new())
}

/// A desk whose hub sweeps its idle hidden workers at every tick.
fn sweeping_desk() -> Desk {
    let keep = CheckInRetention { idle_grace: Some(CHECK_IN_IDLE_GRACE), kept_for: None, kept_most: None, at_most: 25 };
    desk_in(World::with(SqliteStore::in_memory().unwrap().with_check_in_sweep_ms(0).with_check_in_retention(keep)))
}

fn desk_in(mut w: World) -> Desk {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let peer = w.thread(Some(&project), "Writer");
    Desk { w, project, outcome, peer }
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn send(to: &ThreadId, text: &str) -> Command {
    Command::ThreadSend(ThreadText { thread: to.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None })
}

fn drop_it(item: &ItemId) -> Command {
    Command::ItemDrop(ItemNote { item: item.clone(), note: "Not needed".into(), retention_sources: Default::default() })
}

fn close(item: &ItemId, result: Option<&str>) -> Command {
    Command::ItemClose(ItemClose { item: item.clone(), proof: ProofOf::Manual { note: "Shipped".into() }, version: None, epoch: None, result: result.map(Into::into), tags: Vec::new(), retention_sources: Default::default() })
}

/// Starts a thread's turn and hands it what waits in its queue.
fn run(w: &mut World, thread: &ThreadId) {
    let started = w.hub(wants(thread)).unwrap();
    assert_eq!(started.output, Output::Started, "{:?}", started.output);
    for message in row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn end(w: &mut World, thread: &ThreadId) {
    let turn = row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

impl Desk {
    /// An item Hive places, and the hidden worker told of it.
    fn item(&mut self, title: &str) -> (ItemId, ThreadId) {
        let role = self.w.project_role(&self.project, ProjectRole::Workhorse);
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(role) });
        file.auto_dispatch = Some(false);
        let (item, _) = self.w.file(self.w.member(), file);
        let scope = ReactionScope::Item { item: item.clone() };
        let worker = self.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.origin.is_hidden_hub() && t.origin.hub_scope() == Some(&scope)).expect("its hidden worker").id;
        (item, worker)
    }

    fn reports(&mut self, to: &ThreadId, texts: &[&str]) {
        for text in texts {
            self.w.ok(World::agent(&self.peer), send(to, text));
        }
    }

    /// Hive's role runs one turn at a time.
    fn hive_runs_one(&mut self) {
        let hive = self.w.project_role(&self.project, ProjectRole::Hive);
        let one: Command = serde_json::from_value(serde_json::json!({ "name": "role.update", "args": { "role": hive, "at_once": 1 } })).unwrap();
        self.w.ok(self.w.member(), one);
    }

    /// An item whose first worker is archived, and the fresh one a late
    /// report to that one opened: it holds the report alone and never ran.
    fn reopened(&mut self, title: &str) -> (ItemId, ThreadId) {
        let (item, first) = self.item(title);
        run(&mut self.w, &first);
        end(&mut self.w, &first);
        assert_eq!(row(&self.w, &first).state, ThreadState::Archived, "the premise");
        let sent = self.w.ok(World::agent(&self.peer), send(&first, "A late report"));
        let fresh: ThreadId = events_of(&sent.events, EventKind::ThreadMessageQueued)[0].row.id.parse().unwrap();
        assert_ne!(fresh, first, "the premise");
        assert!(row(&self.w, &fresh).last_turn.is_none(), "the premise: it never ran");
        let waits = texts(&self.w, &fresh);
        assert!(waits.len() == 1 && waits[0].ends_with("A late report"), "the premise: {waits:?}");
        (item, fresh)
    }

    /// An item its running worker claims itself, held for no other role.
    fn claimed(&mut self, title: &str) -> (ItemId, ThreadId) {
        let (item, worker) = self.item(title);
        let held: Command = serde_json::from_value(serde_json::json!({ "name": "item.hold", "args": { "item": item, "holder": { "kind": "none" } } })).unwrap();
        self.w.ok(self.w.member(), held);
        run(&mut self.w, &worker);
        self.w.claim(&worker, &item, 60 * 60 * 1000).unwrap();
        (item, worker)
    }

    /// An item whose worker is at rest, a report left waiting for it.
    fn at_rest(&mut self, title: &str) -> (ItemId, ThreadId) {
        let (item, worker) = self.item(title);
        run(&mut self.w, &worker);
        self.reports(&worker, &["A late report"]);
        end(&mut self.w, &worker);
        let at = row(&self.w, &worker);
        assert_eq!((at.state, texts(&self.w, &worker)), (ThreadState::Warm, vec!["A late report".to_owned()]), "the premise");
        (item, worker)
    }
}

fn texts(w: &World, thread: &ThreadId) -> Vec<String> {
    row(w, thread).queued.iter().map(|m| m.text.clone()).collect()
}

/// The messages of `thread` a change took off its queue as settled.
fn let_go(applied: &Applied, thread: &ThreadId) -> usize {
    events_of(&applied.events, EventKind::ThreadQueuedCancelled).iter().filter(|e| e.row.id == thread.as_str() && e.detail["why"] == SETTLED).count()
}

/// The incident: a coordinator closes its own item in a long turn, reports
/// waiting behind it. They go, and its turn's end archives it.
#[test]
fn a_worker_that_closes_its_item_takes_no_turn_on_its_backlog() {
    let mut d = desk();
    let (item, worker) = d.item("The photos");
    run(&mut d.w, &worker);
    d.reports(&worker, &["one", "two", "three"]);
    let closed = d.w.ok(World::agent(&worker), close(&item, None));
    assert_eq!(let_go(&closed, &worker), 3);
    assert_eq!(texts(&d.w, &worker), Vec::<String>::new());
    end(&mut d.w, &worker);
    assert_eq!(row(&d.w, &worker).state, ThreadState::Archived);
}

/// What is sent once the item is closed is read as ever.
#[test]
fn a_report_after_the_close_is_still_read() {
    let mut d = desk();
    let (item, worker) = d.item("The photos");
    run(&mut d.w, &worker);
    d.reports(&worker, &["before"]);
    d.w.ok(World::agent(&worker), close(&item, None));
    d.reports(&worker, &["after"]);
    end(&mut d.w, &worker);
    assert_ne!(row(&d.w, &worker).state, ThreadState::Archived);
    assert_eq!(texts(&d.w, &worker), ["after"]);
}

/// A member's message and the one a turn is taking stay, in order; the
/// reports between them go. (Each kind that stays: `hub`'s own tests.)
#[test]
fn a_members_message_and_the_one_being_taken_stay() {
    let mut d = desk();
    let (item, worker) = d.at_rest("The photos");
    let started = d.w.hub(wants(&worker)).unwrap();
    assert_eq!(started.output, Output::Started, "the premise: it may be taking the head");
    d.reports(&worker, &["stale one"]);
    d.w.ok(d.w.member(), send(&worker, "From the member"));
    d.reports(&worker, &["stale two"]);
    let closed = d.w.ok(World::agent(&worker), close(&item, None));
    assert_eq!(let_go(&closed, &worker), 2);
    assert_eq!(texts(&d.w, &worker), ["A late report", "From the member"]);
}

/// Closed by the member, the worker at rest: one turn for the close at
/// most, never one for the backlog.
#[test]
fn a_member_closing_it_leaves_only_the_word_of_the_close() {
    let mut d = desk();
    let (item, worker) = d.at_rest("The photos");
    let closed = d.w.ok(d.w.member(), close(&item, None));
    assert_eq!(let_go(&closed, &worker), 1);
    let at = row(&d.w, &worker);
    assert!(at.queued.iter().all(|m| m.id.starts_with(TOLD) && m.text.contains("Closed: The photos")), "{:?}", at.queued);
}

/// A worker waiting for room to run for its reports alone waits no more once
/// its item is dropped, and is archived; a thread anyone sees keeps its own.
#[test]
fn a_dropped_items_worker_waits_for_no_turn_and_a_shown_thread_keeps_its_own() {
    let mut d = desk();
    let (item, worker) = d.at_rest("The photos");
    let shown = d.w.thread(Some(&d.project), "Coordinator");
    d.reports(&shown, &["Kept"]);
    // Hive runs one at a time, and another of its workers runs.
    let (_, busy) = d.item("The copy");
    d.hive_runs_one();
    run(&mut d.w, &busy);
    d.w.hub(wants(&worker)).unwrap();
    assert_eq!(row(&d.w, &worker).state, ThreadState::Queued, "the premise: no room");
    let dropped = d.w.ok(d.w.member(), drop_it(&item));
    assert_eq!(let_go(&dropped, &worker), 1);
    assert!(events_of(&dropped.events, EventKind::QueueCancelled).iter().any(|e| e.row.id == format!("thread:{worker}")), "{:?}", dropped.events);
    assert_eq!(row(&d.w, &worker).state, ThreadState::Archived);
    assert_eq!(texts(&d.w, &shown), ["Kept"]);
}

/// Skipped by rule, as what it waited on closed another way.
#[test]
fn a_skipped_items_worker_lets_go_too() {
    let mut d = desk();
    let (review, _) = d.w.file(d.w.member(), item_under(&d.outcome, "Review"));
    let (fix, worker) = d.at_rest("Fix");
    let wait = NewWait { on: WaitOn::Item { item: review.clone() }, stuck_after: None, when: Some(WaitCondition { result_in: vec!["changes_requested".into()], ..Default::default() }), on_skip: OnSkip::Satisfy };
    d.w.ok(d.w.member(), Command::ItemWait(ItemWait { item: fix.clone(), on: vec![wait], replace: false }));
    let closed = d.w.ok(d.w.member(), close(&review, Some("approve")));
    assert_eq!(d.w.item(&fix).state, ItemState::Dropped, "the premise: skipped by rule");
    assert_eq!(let_go(&closed, &worker), 1);
}

/// A worker that never ran, its one report gone with its dropped item, is
/// archived at once: no turn's end or sweep would ever do it.
#[test]
fn a_worker_that_never_ran_is_archived_as_its_item_is_dropped() {
    let mut d = sweeping_desk();
    let (item, fresh) = d.reopened("The photos");
    let dropped = d.w.ok(d.w.member(), drop_it(&item));
    assert_eq!(let_go(&dropped, &fresh), 1);
    let at = row(&d.w, &fresh);
    assert_eq!((at.state, at.queued.len()), (ThreadState::Archived, 0));
}

/// So is one that waits for room to run, and its wait ends with it.
#[test]
fn a_worker_that_never_ran_and_waits_for_room_is_archived_too() {
    let mut d = sweeping_desk();
    let (item, fresh) = d.reopened("The photos");
    let (_, busy) = d.item("The copy");
    d.hive_runs_one();
    run(&mut d.w, &busy);
    d.w.hub(wants(&fresh)).unwrap();
    assert_eq!(row(&d.w, &fresh).state, ThreadState::Queued, "the premise: no room");
    let dropped = d.w.ok(d.w.member(), drop_it(&item));
    assert_eq!(let_go(&dropped, &fresh), 1);
    assert!(events_of(&dropped.events, EventKind::QueueCancelled).iter().any(|e| e.row.id == format!("thread:{fresh}")), "{:?}", dropped.events);
    assert_eq!(row(&d.w, &fresh).state, ThreadState::Archived);
}

/// And one whose item closes with a follow-up that starts by rule, so that
/// nobody is told of the close.
#[test]
fn a_worker_that_never_ran_is_archived_as_a_follow_up_starts_by_rule() {
    let mut d = sweeping_desk();
    let (item, fresh) = d.reopened("The photos");
    let role = d.w.project_role(&d.project, ProjectRole::Workhorse);
    let mut next = item_under(&d.outcome, "Publish");
    next.holder = Some(Holder::Agent { role: Some(role) });
    next.waits_on = vec![waits_on_item(&item)];
    d.w.file(d.w.member(), next);
    let closed = d.w.ok(d.w.member(), close(&item, None));
    assert_eq!(let_go(&closed, &fresh), 1);
    assert_eq!(row(&d.w, &fresh).state, ThreadState::Archived);
}

/// Parked by its project's stop, its item dropped meanwhile: left with
/// nothing to take a turn on, it goes with the sweep once its project goes
/// on, whether it never ran or was stopped mid-turn.
#[test]
fn a_worker_parked_by_a_stop_goes_once_its_project_goes_on() {
    let mut d = sweeping_desk();
    let (photos, never_ran) = d.reopened("The photos");
    let (copy, cut) = d.item("The copy");
    d.hive_runs_one();
    run(&mut d.w, &cut);
    d.reports(&cut, &["one", "two"]);
    d.w.hub(wants(&never_ran)).unwrap();
    assert_eq!(row(&d.w, &never_ran).state, ThreadState::Queued, "the premise: no room");
    d.w.ok(d.w.member(), Command::ProjectStop(ProjectPause { project: d.project.clone(), reason: "Not yet".into(), keep: Keep::default() }));
    for (item, worker, reports) in [(&photos, &never_ran, 1), (&copy, &cut, 2)] {
        let dropped = d.w.ok(d.w.member(), drop_it(item));
        assert_eq!(let_go(&dropped, worker), reports);
        let at = row(&d.w, worker);
        assert_eq!((at.state, at.queued.len()), (ThreadState::Parked, 0), "the premise: {:?}", at.queued);
    }
    d.w.pass(CHECK_IN_IDLE_GRACE);
    d.w.tick();
    for worker in [&never_ran, &cut] {
        assert_eq!(row(&d.w, worker).state, ThreadState::Parked, "its project is stopped");
    }

    d.w.ok(d.w.member(), Command::ProjectStart(OnProject { project: d.project.clone() }));
    let events = d.w.tick();
    for (worker, last) in [(&never_ran, "it never ran a turn"), (&cut, "its last turn interrupted")] {
        assert_eq!(row(&d.w, worker).state, ThreadState::Archived);
        let gone = events_of(&events, EventKind::ThreadArchived).into_iter().find(|e| e.row.id == worker.as_str()).expect("said");
        assert!(gone.detail["reason"].as_str().is_some_and(|why| why.contains(last)), "{:?}", gone.detail);
    }
}

/// Its own claim on the item it closes holds nothing back.
#[test]
fn a_worker_that_claims_the_item_it_closes_lets_go() {
    let mut d = desk();
    let (item, worker) = d.claimed("The photos");
    d.reports(&worker, &["one"]);
    let closed = d.w.ok(World::agent(&worker), close(&item, None));
    assert_eq!(let_go(&closed, &worker), 1);
    end(&mut d.w, &worker);
    assert_eq!(row(&d.w, &worker).state, ThreadState::Archived);
}

/// A worker that still claims another open item keeps what it was sent:
/// it may be about that one.
#[test]
fn a_worker_that_holds_another_item_keeps_its_reports() {
    let mut d = desk();
    let (item, worker) = d.item("The photos");
    run(&mut d.w, &worker);
    let (other, _) = d.w.file(d.w.member(), item_under(&d.outcome, "The captions"));
    d.w.claim(&worker, &other, 60 * 60 * 1000).unwrap();
    let asked = "The captions: two names are wrong, which spelling do you want?";
    d.reports(&worker, &[asked]);
    let closed = d.w.ok(World::agent(&worker), close(&item, None));
    assert_eq!(let_go(&closed, &worker), 0);
    end(&mut d.w, &worker);
    assert_eq!(d.w.item(&other).claim.map(|c| c.thread), Some(worker.clone()), "the premise: it still holds it");
    assert_eq!(texts(&d.w, &worker), [asked]);
}

/// A cut turn waiting for room to go on keeps its place, though the reports
/// behind it go and its carry-on is not in the queue yet.
#[test]
fn a_cut_turn_waiting_for_room_keeps_its_place() {
    let mut d = desk();
    let (item, worker) = d.item("The photos");
    let (_, busy) = d.item("The copy");
    run(&mut d.w, &worker);
    run(&mut d.w, &busy);
    d.reports(&worker, &["one"]);
    d.hive_runs_one();
    let turn = row(&d.w, &worker).turn.unwrap();
    d.w.hub(Command::HubTurnCut(TurnCut { thread: worker.clone(), turn, reason: "its node went down".into() })).unwrap();
    let waiting = row(&d.w, &worker);
    assert_eq!(waiting.state, ThreadState::Queued, "the premise: no room");
    let dropped = d.w.ok(d.w.member(), drop_it(&item));
    assert_eq!(let_go(&dropped, &worker), 1);
    let at = row(&d.w, &worker);
    assert_eq!((at.state, at.turn, at.queued.len()), (ThreadState::Queued, waiting.turn, 0));
    assert!(events_of(&dropped.events, EventKind::QueueCancelled).is_empty(), "{:?}", dropped.events);
}
