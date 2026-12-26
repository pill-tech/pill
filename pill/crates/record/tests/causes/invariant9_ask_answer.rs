//! Invariant 9 and a member's answer to an ask of an item's hidden worker.
//!
//! An item a routine's run filed keeps that run's mark (`Item::from_routine`),
//! and what the hub tells Hive of it is told as the run's. The item's hidden
//! worker, opened on that word, is nobody's run itself (`from_routine_turn` is
//! none): it may claim the item, ask the member, and have the item wait on
//! the answer (`ask.answered:<ask>`) or park it on that. His answer is told
//! to it as his own word, for a turn of nobody's run:
//!
//! - The item's wait that same answer resolves is not told to it a second
//!   time, as the run's; archived since it asked, the worker that hears the
//!   answer in its place is not told it either.
//! - Parked, the item is nobody's as it comes back: that it woke is told as
//!   the run's, in a turn after his.
//! - Whatever else a routine's run has told to it waits in a message of its
//!   own, before or after his: neither takes the other's mark, nor his word.
//! - The run is never laundered by it: the item stays the run's, any other
//!   item the answer readies is told of as its own run's, and a routine's own
//!   thread is told his answer with none of his word.
//! - That an answer no longer holds (taken back, or undone by a later one) is
//!   the exception: it joins every message that still waits to tell the
//!   answer, whatever run either is, so no turn acts on it unheard. That
//!   message is the run's if either was, and carries none of his word.
//!
//! Run with `cargo test -p pill-record --test causes invariant9_ask_answer::`.

use crate::common;
use crate::invariant9_answer_part_cause::{brief_into, he_writes, imessage, on_the_briefs_turn, takes_all};

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::TOLD;
use serde_json::json;

const RESOLVED: &str = "A wait resolved: ";

fn command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// What the hub told `thread` that no turn took yet.
fn told(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    row(w, thread).queued.into_iter().filter(|m| matches!(m.by, Actor::Hub) && m.id.starts_with(TOLD)).collect()
}

/// The thread's next turn, started, and the message it takes handed over.
fn turns(w: &mut World, thread: &ThreadId) -> Thread {
    if row(w, thread).state != ThreadState::Running {
        w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false }));
    }
    let running = row(w, thread);
    assert_eq!(running.state, ThreadState::Running, "the premise: its turn runs");
    if let Some(took) = running.may_take().map(str::to_owned) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
    }
    running
}

fn ends(w: &mut World, thread: &ThreadId) {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap();
}

/// How the member is asked, and how he says yes to it.
#[derive(Clone, Copy, Debug)]
enum Asked {
    Choice,
    Approve,
}

impl Asked {
    fn part(self) -> serde_json::Value {
        match self {
            Asked::Choice => json!({ "id": "p1", "kind": "choice", "question": "Ship it now?", "options": [
                { "id": "ship_now", "label": "Ship it now", "consequence": "It goes out today." },
                { "id": "wait", "label": "Wait", "consequence": "It goes out on Monday." },
            ] }),
            Asked::Approve => {
                let mut part = PartKind::Approve.example();
                part["id"] = "p1".into();
                part
            }
        }
    }

    fn yes(self) -> serde_json::Value {
        match self {
            Asked::Choice => json!({ "kind": "chosen", "options": ["ship_now"] }),
            Asked::Approve => json!({ "kind": "yes" }),
        }
    }
}

/// `thread` asks the member.
fn asks(w: &mut World, thread: &ThreadId, how: Asked) -> AskId {
    asks_of(w, thread, TITLE, json!([how.part()]))
}

const TITLE: &str = "Ship the invites?";

/// `thread` asks the member himself (`to`: a worker's ask is Hive's else).
fn asks_of(w: &mut World, thread: &ThreadId, title: &str, parts: serde_json::Value) -> AskId {
    let Actor::Member { member } = w.member() else { panic!("the member") };
    let raise = command("ask.raise", json!({ "title": title, "to": member, "context": "The invites are ready to go out, and the thread needs a yes before it sends them.", "parts": parts }));
    match w.ok(World::agent(thread), raise).output {
        Output::Raised { ask } => ask.id.clone(),
        other => panic!("nothing asked: {other:?}"),
    }
}

fn says_yes(w: &mut World, ask: &AskId, how: Asked) -> Applied {
    let applied = w.ok(w.member(), command("ask.answer", json!({ "ask": ask, "part": "p1", "value": how.yes() })));
    assert_eq!(w.ask(ask).state, AskState::Answered, "the premise: answered");
    applied
}

/// `item` waits on the answers to `asks`. The hub sets a wake for each
/// (`hub::wakes_for_waits`), which resolves the wait as it fires; with it
/// `gone`, the wait stands alone, and the answer itself resolves it
/// (`hub::resolve_waits`).
fn waits_on_answers(w: &mut World, thread: &ThreadId, item: &ItemId, asks: &[&AskId], gone: bool) {
    let on = asks.iter().map(|ask| NewWait { on: WaitOn::Event { pattern: format!("ask.answered:{ask}") }, stuck_after: None, when: None, on_skip: Default::default() }).collect();
    w.ok(World::agent(thread), Command::ItemWait(ItemWait { item: item.clone(), on, replace: false }));
    if gone {
        let theirs = |wake: &Wake| wake.state == WakeState::Pending && wake.target == WakeTarget::Item { item: item.clone() };
        let wakes: Vec<Wake> = w.store.all::<Wake>().unwrap().into_iter().filter(theirs).collect();
        assert_eq!(wakes.len(), asks.len(), "the premise: a wake for each: {wakes:?}");
        for wake in wakes {
            w.ok(w.member(), Command::WakeCancel(OnWake { wake: wake.id }));
        }
    }
    assert_eq!(w.item(item).open_waits().count(), asks.len(), "the premise: it waits on each");
}

struct Lab {
    w: World,
    ops: ProjectId,
    outcome: OutcomeId,
    routine: RoutineId,
    /// The routine's own thread.
    run: ThreadId,
}

fn lab() -> Lab {
    let mut w = World::new();
    let ops = w.project("Ops");
    let outcome = w.outcome(&ops, "Launch");
    w.hive(&ops);
    let does = RoutineDoes::Turn { text: "Hand the work on.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None };
    let create = RoutineCreate { id: None, scope: Scope::Project { project: ops.clone() }, name: "Sweep".into(), note: String::new(), reads: None, when: RoutineWhen::Manual, does, settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    let run = w.store.all::<Thread>().unwrap().into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine: of, .. } if *of == routine)).expect("its thread").id;
    Lab { w, ops, outcome, routine, run }
}

impl Lab {
    /// An item the routine's run files, and the item's own hidden worker,
    /// which the hub opened told of it as the run's: that turn, the run's,
    /// claims the item and still runs.
    fn worked_on(&mut self, title: &str) -> (ItemId, ThreadId) {
        turns(&mut self.w, &self.run.clone());
        let filed = self.w.ok(World::agent(&self.run), Command::ItemFile(item_under(&self.outcome, title)));
        let item = match filed.output {
            Output::Filed { item, .. } => item,
            other => panic!("filing gave {other:?}"),
        };
        ends(&mut self.w, &self.run.clone());
        assert_eq!(self.w.item(&item).from_routine.as_ref(), Some(&self.routine), "the premise: the run's item");
        let workers = self.workers(&item);
        assert_eq!(workers.len(), 1, "the premise: its own worker opened");
        let worker = workers[0].id.clone();
        assert_eq!(workers[0].from_routine_turn, None, "the premise: nobody's run itself");
        assert_eq!(turns(&mut self.w, &worker).turn_routine.as_ref(), Some(&self.routine), "the premise: told of it as the run's");
        self.w.claim(&worker, &item, 12 * HOUR).unwrap();
        (item, worker)
    }

    /// The live hidden workers of `item`.
    fn workers(&self, item: &ItemId) -> Vec<Thread> {
        let scope = ReactionScope::Item { item: item.clone() };
        self.w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.state != ThreadState::Archived && t.origin.hub_scope() == Some(&scope)).collect()
    }

    /// The messages anywhere that say a wait resolved.
    fn said_resolved(&self) -> Vec<(ThreadId, QueuedMessage)> {
        let threads = self.w.store.all::<Thread>().unwrap();
        threads.into_iter().flat_map(|t| t.queued.into_iter().map(move |m| (t.id.clone(), m))).filter(|(_, m)| m.text.contains(RESOLVED)).collect()
    }

    /// `message` is the run's, with nothing of the member's word.
    fn is_the_runs(&self, message: &QueuedMessage) {
        assert_eq!((message.from_routine.as_ref(), message.directed_by.as_ref()), (Some(&self.routine), None), "{message:?}");
    }
}

/// `message` is the member's own word, nobody's run's.
fn is_his_word(message: &QueuedMessage) {
    assert_eq!(message.from_routine, None, "{message:?}");
    assert!(message.directed_by.is_some(), "it carries his word: {message:?}");
}

/// The fault itself: the member's yes to the worker of a routine's item, the
/// item waiting on that very answer, starts a turn of nobody's run carrying
/// his word. It is told once: no second line, the run's, that a wait resolved.
#[test]
fn his_answer_to_the_worker_of_a_routines_item_is_never_the_routines_turn() {
    for (how, alone) in [(Asked::Choice, false), (Asked::Choice, true), (Asked::Approve, false), (Asked::Approve, true)] {
        let case = format!("{how:?}, the wait alone: {alone}");
        let mut lab = lab();
        let (item, worker) = lab.worked_on("Send the invites");
        let ask = asks(&mut lab.w, &worker, how);
        waits_on_answers(&mut lab.w, &worker, &item, &[&ask], alone);
        ends(&mut lab.w, &worker);
        assert!(told(&lab.w, &worker).is_empty(), "{case}: the premise: nothing waits");

        let answered = says_yes(&mut lab.w, &ask, how);
        assert_eq!(lab.w.item(&item).open_waits().count(), 0, "{case}: the wait resolved all the same");
        let waiting = told(&lab.w, &worker);
        assert_eq!(waiting.len(), 1, "{case}: told once: {waiting:?}");
        is_his_word(&waiting[0]);
        assert_eq!(row(&lab.w, &worker).queued.len(), 1, "{case}: and nothing else waits");
        assert!(lab.said_resolved().is_empty(), "{case}: {:?}", lab.said_resolved());
        assert_eq!(lab.workers(&item).len(), 1, "{case}: no worker opened beside it");
        assert!(events_of(&answered.events, EventKind::HiveTold).is_empty(), "{case}: {:?}", answered.events);

        let running = turns(&mut lab.w, &worker);
        assert_eq!(running.turn_routine, None, "{case}: nobody's run");
        assert!(running.directed_by.is_some(), "{case}: on his word");
        // Never laundered: the item is the run's still.
        assert_eq!(lab.w.item(&item).from_routine.as_ref(), Some(&lab.routine), "{case}");
    }
}

/// Answered while the worker's turn on the run's word still runs, his answer
/// is steered into it: that turn is the run's to its end and takes none of
/// his word, and no line of the run's is left for a turn after.
#[test]
fn his_answer_steered_into_the_routines_turn_never_frees_it() {
    for alone in [false, true] {
        let mut lab = lab();
        let (item, worker) = lab.worked_on("Send the invites");
        let ask = asks(&mut lab.w, &worker, Asked::Choice);
        waits_on_answers(&mut lab.w, &worker, &item, &[&ask], alone);

        let answered = says_yes(&mut lab.w, &ask, Asked::Choice);
        assert!(events_of(&answered.events, EventKind::ThreadSteered).iter().any(|e| e.row.id == worker.as_str()), "alone {alone}: {:?}", answered.events);
        assert!(told(&lab.w, &worker).is_empty() && lab.said_resolved().is_empty(), "alone {alone}: {:?}", row(&lab.w, &worker).queued);
        let running = row(&lab.w, &worker);
        assert_eq!((running.turn_routine.as_ref(), running.directed_by.as_ref()), (Some(&lab.routine), None), "alone {alone}: the run's turn still");
    }
}

/// Parked on the answer, the item is let go of, and Hive's to place as it
/// comes back: that it woke is told to its worker as the run's, apart from
/// the member's answer, whose turn comes first and is nobody's run's.
#[test]
fn an_item_parked_on_his_answer_wakes_as_the_routines_in_a_turn_after_his() {
    let mut lab = lab();
    let (item, worker) = lab.worked_on("Send the invites");
    let ask = asks(&mut lab.w, &worker, Asked::Choice);
    let park = ItemPark { item: item.clone(), until: None, event: Some(format!("ask.answered:{ask}")), epoch: None };
    lab.w.ok(World::agent(&worker), Command::ItemPark(park));
    ends(&mut lab.w, &worker);

    says_yes(&mut lab.w, &ask, Asked::Choice);
    assert_eq!(lab.w.item(&item).state, ItemState::Open, "it came back");
    let waiting = told(&lab.w, &worker);
    assert_eq!(waiting.len(), 2, "a message each: {waiting:?}");
    is_his_word(&waiting[0]);
    assert!(!waiting[0].text.contains("Woken: "), "{}", waiting[0].text);
    lab.is_the_runs(&waiting[1]);
    assert!(waiting[1].text.contains("Woken: Send the invites"), "{}", waiting[1].text);
    let running = turns(&mut lab.w, &worker);
    assert_eq!((running.turn_routine.as_ref(), running.directed_by.is_some()), (None, true), "his first");
    ends(&mut lab.w, &worker);
    let running = turns(&mut lab.w, &worker);
    assert_eq!((running.turn_routine.as_ref(), running.directed_by.is_some()), (Some(&lab.routine), false), "then the run's");
}

/// The worker archived since it asked: a fresh worker of the item hears the
/// answer in its place, as nobody's run, whether that readies the item or it
/// waits on something else still. It is never told that the wait resolved;
/// that the item woke, let go of as its worker was archived, waits apart as
/// the run's. His direct word was to the thread that asked, and goes no
/// further.
#[test]
fn an_answer_for_an_archived_worker_opens_one_of_nobodys_run() {
    for (held, alone) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("held {held}, the wait alone: {alone}");
        let mut lab = lab();
        let (item, worker) = lab.worked_on("Send the invites");
        let ask = asks(&mut lab.w, &worker, Asked::Choice);
        waits_on_answers(&mut lab.w, &worker, &item, &[&ask], alone);
        ends(&mut lab.w, &worker);
        if held {
            let hold = HoldSet { retention_sources: Default::default(), id: None, reason: "Until the venue is booked".into(), releases: Releases::Go { member: None }, items: vec![item.clone()] };
            lab.w.ok(lab.w.member(), Command::HoldSet(hold));
        }
        lab.w.ok(lab.w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
        assert_eq!((row(&lab.w, &worker).state, lab.workers(&item).len()), (ThreadState::Archived, 0), "{case}: the premise");

        says_yes(&mut lab.w, &ask, Asked::Choice);
        let fresh = lab.workers(&item);
        assert_eq!(fresh.len(), 1, "{case}: one worker hears it");
        let fresh = &fresh[0].id;
        let waiting = told(&lab.w, fresh);
        assert!(waiting[0].text.contains(&format!("for an earlier check-in ({worker})")), "{case}: {}", waiting[0].text);
        assert!(!waiting[0].text.contains("Woken: "), "{case}: {}", waiting[0].text);
        assert_eq!((&waiting[0].from_routine, &waiting[0].directed_by), (&None, &None), "{case}: {:?}", waiting[0]);
        assert_eq!(waiting.len(), if alone { 1 } else { 2 }, "{case}: {waiting:?}");
        for message in &waiting[1..] {
            lab.is_the_runs(message);
            assert!(message.text.contains("Woken: Send the invites"), "{case}: {}", message.text);
        }
        assert!(lab.said_resolved().is_empty(), "{case}: {:?}", lab.said_resolved());
        assert_eq!(turns(&mut lab.w, fresh).turn_routine, None, "{case}: nobody's run");
        assert_eq!(lab.w.item(&item).from_routine.as_ref(), Some(&lab.routine), "{case}: the item is the run's still");
    }
}

/// His answer and a line of the run's wait apart in the item's worker,
/// whichever came first: his is nobody's run's and keeps his word, the line
/// is the run's, and each has a turn of its own.
#[test]
fn a_routines_line_and_his_answer_wait_apart_in_an_items_worker() {
    for his_first in [true, false] {
        let mut lab = lab();
        let (item, worker) = lab.worked_on("Send the invites");
        let own = asks(&mut lab.w, &worker, Asked::Choice);
        // Another thread's question, which the item waits on too: its answer
        // is told to that thread, and to the item's worker as the run's.
        let other = lab.w.hive(&lab.ops);
        let others = asks(&mut lab.w, &other, Asked::Choice);
        waits_on_answers(&mut lab.w, &worker, &item, &[&own, &others], true);
        ends(&mut lab.w, &worker);

        for ask in if his_first { [&own, &others] } else { [&others, &own] } {
            says_yes(&mut lab.w, ask, Asked::Choice);
        }
        let waiting = told(&lab.w, &worker);
        assert_eq!(waiting.len(), 2, "his first {his_first}: a message each: {waiting:?}");
        let (his, runs) = if his_first { (&waiting[0], &waiting[1]) } else { (&waiting[1], &waiting[0]) };
        is_his_word(his);
        assert!(!his.text.contains(RESOLVED), "his first {his_first}: {}", his.text);
        lab.is_the_runs(runs);
        assert!(runs.text.contains(RESOLVED), "his first {his_first}: {}", runs.text);

        for of_his in [his_first, !his_first] {
            let running = turns(&mut lab.w, &worker);
            assert_eq!(running.turn_routine.as_ref(), (!of_his).then_some(&lab.routine), "his first {his_first}");
            assert_eq!(running.directed_by.is_some(), of_his, "his first {his_first}: his word on his turn alone");
            ends(&mut lab.w, &worker);
        }
    }
}

/// Only the thread told the answer, of its own item, is spared the line:
/// another of the run's items waiting on the same answer is told of to its
/// own worker, as the run's.
#[test]
fn another_item_of_the_routines_waiting_on_the_answer_is_told_of_as_the_routines() {
    let mut lab = lab();
    let (item, worker) = lab.worked_on("Send the invites");
    let (next, next_worker) = lab.worked_on("Book the venue");
    let ask = asks(&mut lab.w, &worker, Asked::Choice);
    waits_on_answers(&mut lab.w, &worker, &item, &[&ask], true);
    waits_on_answers(&mut lab.w, &next_worker, &next, &[&ask], true);
    ends(&mut lab.w, &worker);
    ends(&mut lab.w, &next_worker);

    says_yes(&mut lab.w, &ask, Asked::Choice);
    let waiting = told(&lab.w, &worker);
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    is_his_word(&waiting[0]);
    let said = lab.said_resolved();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, next_worker, "the other item's own worker");
    assert!(said[0].1.text.contains("Book the venue"), "{}", said[0].1.text);
    lab.is_the_runs(&said[0].1);
    assert_eq!(turns(&mut lab.w, &next_worker).turn_routine.as_ref(), Some(&lab.routine), "invariant 9: that turn is the run's");
    for item in [&item, &next] {
        assert_eq!(lab.w.item(item).from_routine.as_ref(), Some(&lab.routine), "neither is laundered");
    }
}

/// A routine's own thread that asks is told his answer with none of his word,
/// and is that routine's thread still.
#[test]
fn a_routines_own_thread_is_never_freed_by_his_answer() {
    let mut lab = lab();
    let run = lab.run.clone();
    turns(&mut lab.w, &run);
    let ask = asks(&mut lab.w, &run, Asked::Approve);
    ends(&mut lab.w, &run);
    says_yes(&mut lab.w, &ask, Asked::Approve);
    let waiting = told(&lab.w, &run);
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0].directed_by, None, "{waiting:?}");
    let running = turns(&mut lab.w, &run);
    assert_eq!(running.directed_by, None);
    assert!(matches!(&running.origin, ThreadOrigin::Routine { routine, .. } if *routine == lab.routine), "{:?}", running.origin);
}

// ------------------------------------------- an answer that no longer holds

/// The kinds of thread that ask.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Asker {
    Discussion,
    Worker,
    CheckIn,
    OutcomesWorker,
    ItemsWorker,
}

const ASKERS: [Asker; 5] = [Asker::Discussion, Asker::Worker, Asker::CheckIn, Asker::OutcomesWorker, Asker::ItemsWorker];

impl Lab {
    /// An item ready for Hive to place, filed by `by`: work a check-in or
    /// the outcome's worker is opened for.
    fn ready(&mut self, by: Actor) {
        let workhorse = self.w.project_role(&self.ops, ProjectRole::Workhorse);
        self.w.file(by, ItemFile { holder: Some(Holder::Agent { role: Some(workhorse) }), auto_dispatch: Some(false), ..item_under(&self.outcome, "Draft the notes") });
    }

    /// A thread of `kind`, at rest with nothing waiting for it, that has
    /// asked the member `parts`.
    fn asked_by(&mut self, kind: Asker, parts: serde_json::Value) -> (ThreadId, AskId) {
        let hidden = |lab: &Lab, scope: ReactionScope| {
            let found = lab.w.store.all::<Thread>().unwrap().into_iter().find(|t| t.state != ThreadState::Archived && t.origin.hub_scope() == Some(&scope));
            found.unwrap_or_else(|| panic!("no worker of {scope:?}")).id
        };
        let thread = match kind {
            Asker::Discussion => self.w.discussion(&self.ops.clone(), "Press kit"),
            Asker::Worker => self.w.thread(Some(&self.ops.clone()), "Quotes"),
            Asker::CheckIn => {
                let hive = self.w.hive(&self.ops);
                self.ready(World::agent(&hive));
                self.w.pass(10 * MINUTE);
                self.w.tick();
                hidden(self, ReactionScope::Project { project: self.ops.clone() })
            }
            Asker::OutcomesWorker => {
                self.ready(self.w.member());
                self.w.ok(self.w.member(), Command::OutcomePark(OutcomePark { outcome: self.outcome.clone(), wake: None }));
                self.w.ok(self.w.member(), Command::OutcomeResume(OnOutcome { outcome: self.outcome.clone() }));
                hidden(self, ReactionScope::Outcome { outcome: self.outcome.clone() })
            }
            Asker::ItemsWorker => self.worked_on("Send the invites").1,
        };
        if !matches!(kind, Asker::Discussion | Asker::Worker) {
            turns(&mut self.w, &thread);
        }
        let ask = asks_of(&mut self.w, &thread, TITLE, parts);
        if row(&self.w, &thread).state == ThreadState::Running {
            ends(&mut self.w, &thread);
        }
        assert!(row(&self.w, &thread).queued.is_empty(), "{kind:?}: the premise: nothing waits: {:?}", row(&self.w, &thread).queued);
        (thread, ask)
    }

    /// His assistant thread, on a turn a routine's run started there: it and
    /// that routine.
    fn assistant_on_a_run(&mut self) -> (Actor, RoutineId) {
        imessage(&mut self.w);
        let mine = he_writes(&mut self.w, "hi");
        takes_all(&mut self.w, &mine);
        ends(&mut self.w, &mine);
        let brief = brief_into(&mut self.w, &mine);
        on_the_briefs_turn(&mut self.w, &brief, &mine);
        (World::agent(&mine), brief)
    }
}

fn answers(w: &mut World, by: &Actor, ask: &AskId, part: &str, value: serde_json::Value) {
    w.ok(by.clone(), command("ask.answer", json!({ "ask": ask, "part": part, "value": value })));
}

fn takes_back(w: &mut World, by: &Actor, ask: &AskId) -> Applied {
    w.ok(by.clone(), command("ask.take_back", json!({ "ask": ask, "part": "p1" })))
}

const BACK: &str = "The member took back an answer to your ask \u{201c}Ship the invites?\u{201d}";
const CHANGED: &str = "A new answer changed your ask \u{201c}Ship the invites?\u{201d}";

/// Whether `message` tells an answer to the ask.
fn tells_answer(message: &QueuedMessage) -> bool {
    ["your ask", "more of your ask"].iter().any(|what| message.text.contains(&format!("answered {what} \u{201c}{TITLE}\u{201d}:")))
}

/// Where the ask's answer waits in `thread`, `undone` is said after it, in
/// that very message; it is `routine`'s run's (or nobody's), and nothing that
/// waits carries his word. How many messages tell an answer.
fn undone_where_told(w: &World, thread: &ThreadId, undone: &str, routine: Option<&RoutineId>, case: &str) -> usize {
    let queued = row(w, thread).queued;
    assert!(queued.iter().all(|m| m.directed_by.is_none()), "{case}: his word is off them all: {queued:?}");
    let telling: Vec<&QueuedMessage> = queued.iter().filter(|m| tells_answer(m)).collect();
    assert!(!telling.is_empty(), "{case}: the premise: an answer waits: {queued:?}");
    for message in &telling {
        assert!(message.text.find(undone) > message.text.find("answered "), "{case}: and that it no longer holds, after it: {}", message.text);
        assert_eq!(message.from_routine.as_ref(), routine, "{case}: {message:?}");
    }
    assert!(queued.iter().all(|m| tells_answer(m) || !m.text.contains(undone)), "{case}: said nowhere else: {queued:?}");
    telling.len()
}

/// Answered as one run's (or his own), and taken back as another's before the
/// asker took it: one message says both, on every kind of thread. It is the
/// run's whichever of the two was, and carries none of his word.
#[test]
fn an_answer_taken_back_on_another_mark_is_undone_in_the_message_that_tells_it() {
    for kind in ASKERS {
        for his_answer in [true, false] {
            let case = format!("{kind:?}, his answer: {his_answer}");
            let mut lab = lab();
            let (thread, ask) = lab.asked_by(kind, json!([Asked::Choice.part()]));
            let (assistant, brief) = lab.assistant_on_a_run();
            let member = lab.w.member();
            let (gives, takes) = if his_answer { (&member, &assistant) } else { (&assistant, &member) };

            answers(&mut lab.w, gives, &ask, "p1", Asked::Choice.yes());
            let waiting = row(&lab.w, &thread).queued;
            assert_eq!(waiting.len(), 1, "{case}: the premise: {waiting:?}");
            assert_eq!((waiting[0].from_routine.as_ref(), waiting[0].directed_by.is_some()), ((!his_answer).then_some(&brief), his_answer), "{case}: the premise");

            takes_back(&mut lab.w, takes, &ask);
            assert_eq!(undone_where_told(&lab.w, &thread, BACK, Some(&brief), &case), 1, "{case}");
            assert_eq!(row(&lab.w, &thread).queued.len(), 1, "{case}: one turn hears both");

            let running = turns(&mut lab.w, &thread);
            assert_eq!((running.turn_routine.as_ref(), running.directed_by.as_ref()), (Some(&brief), None), "{case}: that turn is the run's, on nobody's word");
        }
    }
}

/// The same for answers a later one undid, on another mark: an optional part
/// answered late closes the branch an earlier answer was given on, or opens a
/// required follow-up, and so the ask again. What is told of the new answer
/// itself stays apart, as its own run's, after the one it changes.
#[test]
fn an_answer_changed_on_another_mark_is_undone_in_the_message_that_tells_it() {
    let late = json!({ "id": "p2", "kind": "text", "required": false, "question": "Anything else?" });
    let given = json!({ "answered": { "part": "p2" } });
    let closed = json!({ "id": "why", "kind": "text", "required": false, "question": "Why nothing else?", "when": { "not": given } });
    let opened = json!({ "id": "how", "kind": "text", "question": "How, then?", "when": given });
    let words = |text: &str| json!({ "kind": "text", "text": text });
    for kind in ASKERS {
        for (his_answer, reopens) in [(true, true), (true, false), (false, true), (false, false)] {
            let case = format!("{kind:?}, his answer: {his_answer}, open again: {reopens}");
            let mut lab = lab();
            let (thread, ask) = lab.asked_by(kind, json!([Asked::Choice.part(), late, if reopens { &opened } else { &closed }]));
            let (assistant, brief) = lab.assistant_on_a_run();
            let member = lab.w.member();
            let (gives, changes) = if his_answer { (&member, &assistant) } else { (&assistant, &member) };
            if !reopens {
                answers(&mut lab.w, gives, &ask, "why", words("It is all in hand"));
            }
            answers(&mut lab.w, gives, &ask, "p1", Asked::Choice.yes());
            assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "{case}: the premise");
            let waiting = row(&lab.w, &thread).queued;
            assert!(waiting.len() == 1 && tells_answer(&waiting[0]), "{case}: the premise: {waiting:?}");
            assert_eq!((waiting[0].from_routine.as_ref(), waiting[0].directed_by.is_some()), ((!his_answer).then_some(&brief), his_answer), "{case}: the premise");

            answers(&mut lab.w, changes, &ask, "p2", words("Order the banners"));
            assert_eq!(lab.w.ask(&ask).state, if reopens { AskState::Open } else { AskState::Answered }, "{case}: the premise");
            let queued = row(&lab.w, &thread).queued;
            assert!(queued.iter().all(|m| m.directed_by.is_none()), "{case}: {queued:?}");
            assert!(tells_answer(&queued[0]) && queued[0].text.find(CHANGED) > queued[0].text.find("answered "), "{case}: {}", queued[0].text);
            assert_eq!(queued[0].from_routine.as_ref(), Some(&brief), "{case}: {queued:?}");
            // His new answer, changing the run's, is nobody's run's still.
            let apart = !his_answer && !reopens;
            assert_eq!(queued.len(), if apart { 2 } else { 1 }, "{case}: {queued:?}");
            if apart {
                assert_eq!(queued[1].from_routine, None, "{case}: {queued:?}");
                assert!(tells_answer(&queued[1]) && !queued[1].text.contains(CHANGED), "{case}: {}", queued[1].text);
            }
            let running = turns(&mut lab.w, &thread);
            assert_eq!((running.turn_routine.as_ref(), running.directed_by.as_ref()), (Some(&brief), None), "{case}");
        }
    }
}

/// Two messages wait in the item's worker, his answer and a line of the
/// routine's run, either first: that the answer was taken back is said in
/// the one that tells it, never in the other alone, though the other is of
/// the mark it was taken back on. The other is left as it was.
#[test]
fn an_answer_taken_back_is_undone_in_its_own_message_not_the_newest() {
    for his_first in [true, false] {
        for by_him in [true, false] {
            let case = format!("his first: {his_first}, taken back by him: {by_him}");
            let mut lab = lab();
            let (item, worker) = lab.worked_on("Send the invites");
            let own = asks(&mut lab.w, &worker, Asked::Choice);
            let other = lab.w.hive(&lab.ops);
            let others = asks_of(&mut lab.w, &other, "Book the bus?", json!([Asked::Choice.part()]));
            waits_on_answers(&mut lab.w, &worker, &item, &[&own, &others], true);
            ends(&mut lab.w, &worker);
            let (assistant, brief) = lab.assistant_on_a_run();
            for ask in if his_first { [&own, &others] } else { [&others, &own] } {
                says_yes(&mut lab.w, ask, Asked::Choice);
            }
            let before = told(&lab.w, &worker);
            assert_eq!(before.len(), 2, "{case}: the premise: {before:?}");
            let runs = before.iter().find(|m| !tells_answer(m)).expect("the run's line").clone();
            lab.is_the_runs(&runs);

            let by = if by_him { lab.w.member() } else { assistant };
            takes_back(&mut lab.w, &by, &own);
            assert_eq!(undone_where_told(&lab.w, &worker, BACK, (!by_him).then_some(&brief), &case), 1, "{case}");
            let after = told(&lab.w, &worker);
            assert_eq!(after.iter().map(|m| &m.id).collect::<Vec<_>>(), before.iter().map(|m| &m.id).collect::<Vec<_>>(), "{case}: no message more, in the same order");
            assert_eq!(after.iter().find(|m| m.id == runs.id), Some(&runs), "{case}: the run's line is as it was");
        }
    }
}

/// Answers to one ask that wait in two messages, one of them the run's: each
/// is undone where it waits.
#[test]
fn answers_waiting_apart_are_each_undone_where_they_wait() {
    for kind in ASKERS {
        let case = format!("{kind:?}");
        let mut lab = lab();
        let more = json!({ "id": "p2", "kind": "text", "required": false, "question": "Anything else?" });
        let (thread, ask) = lab.asked_by(kind, json!([Asked::Choice.part(), more]));
        let (assistant, brief) = lab.assistant_on_a_run();
        let member = lab.w.member();
        answers(&mut lab.w, &member, &ask, "p1", Asked::Choice.yes());
        answers(&mut lab.w, &assistant, &ask, "p2", json!({ "kind": "text", "text": "Order the banners" }));
        assert_eq!(row(&lab.w, &thread).queued.len(), 2, "{case}: the premise: a message each");

        takes_back(&mut lab.w, &member, &ask);
        let queued = row(&lab.w, &thread).queued;
        assert_eq!(queued.len(), 2, "{case}: {queued:?}");
        for message in &queued {
            assert!(tells_answer(message) && message.text.contains(BACK), "{case}: {}", message.text);
            assert_eq!(message.directed_by, None, "{case}: {message:?}");
        }
        assert_eq!((&queued[0].from_routine, queued[1].from_routine.as_ref()), (&None, Some(&brief)), "{case}: neither takes the other's mark");
    }
}

/// Answered anew once taken back, with a message of nobody's run waiting
/// ahead of the one that tells the answer undone: the new answer waits after
/// both, so what stands is what the thread hears last. The message ahead,
/// which tells no answer to that ask, keeps his word.
#[test]
fn an_answer_given_anew_never_waits_ahead_of_the_one_undone() {
    let mut lab = lab();
    let (thread, ask) = lab.asked_by(Asker::Discussion, json!([Asked::Choice.part()]));
    let bus = asks_of(&mut lab.w, &thread, "Book the bus?", json!([Asked::Choice.part()]));
    let (assistant, brief) = lab.assistant_on_a_run();
    let member = lab.w.member();
    says_yes(&mut lab.w, &bus, Asked::Choice);
    answers(&mut lab.w, &assistant, &ask, "p1", Asked::Choice.yes());
    takes_back(&mut lab.w, &member, &ask);
    answers(&mut lab.w, &member, &ask, "p1", Asked::Choice.yes());

    let queued = row(&lab.w, &thread).queued;
    assert_eq!(queued.len(), 3, "{queued:?}");
    is_his_word(&queued[0]);
    assert!(!tells_answer(&queued[0]) && !queued[0].text.contains(BACK), "{}", queued[0].text);
    assert!(tells_answer(&queued[1]) && queued[1].text.contains(BACK), "{}", queued[1].text);
    assert_eq!((queued[1].from_routine.as_ref(), &queued[1].directed_by), (Some(&brief), &None));
    assert!(tells_answer(&queued[2]) && !queued[2].text.contains(BACK), "{}", queued[2].text);
    is_his_word(&queued[2]);
}

/// The item's worker archived since it asked: the answer waits in the fresh
/// worker that hears it instead, and is undone there, with no other opened.
#[test]
fn an_answer_for_an_archived_worker_is_undone_where_it_was_told() {
    let mut lab = lab();
    let (item, worker) = lab.worked_on("Send the invites");
    let ask = asks(&mut lab.w, &worker, Asked::Choice);
    ends(&mut lab.w, &worker);
    lab.w.ok(lab.w.member(), Command::ThreadArchive(OnThread { thread: worker.clone() }));
    let (assistant, brief) = lab.assistant_on_a_run();
    says_yes(&mut lab.w, &ask, Asked::Choice);
    let hears: Vec<ThreadId> = lab.workers(&item).into_iter().filter(|t| t.queued.iter().any(tells_answer)).map(|t| t.id).collect();
    assert_eq!(hears.len(), 1, "the premise: one worker hears it");
    let workers = lab.workers(&item).len();

    let taken = takes_back(&mut lab.w, &assistant, &ask);
    assert!(events_of(&taken.events, EventKind::ThreadCreated).is_empty(), "{:?}", taken.events);
    assert_eq!(lab.workers(&item).len(), workers, "no worker opened beside it");
    assert_eq!(undone_where_told(&lab.w, &hears[0], BACK, Some(&brief), "archived"), 1);
    let said = row(&lab.w, &hears[0]).queued.into_iter().find(tells_answer).unwrap().text;
    assert!(said.contains(&format!("An answer was taken back for an earlier check-in ({worker}): {BACK}")), "{said}");
}

/// His answer steered into a turn that ended before it was read, and folded
/// back into the queue: undone there as in a message told.
#[test]
fn an_answer_folded_back_into_the_queue_is_undone_there() {
    let mut lab = lab();
    let thread = lab.w.discussion(&lab.ops.clone(), "Press kit");
    let ask = asks(&mut lab.w, &thread, Asked::Choice);
    turns(&mut lab.w, &thread);
    let answered = says_yes(&mut lab.w, &ask, Asked::Choice);
    let steered = events_of(&answered.events, EventKind::ThreadSteered);
    let text = steered.iter().find(|e| e.row.id == thread.as_str()).expect("the premise: steered").detail["text"].as_str().unwrap().to_owned();
    lab.w.hub(Command::HubSteerFolded(SteerFolded::plain(thread.clone(), text, Actor::Hub, Vec::new(), None))).unwrap();
    ends(&mut lab.w, &thread);
    let (assistant, brief) = lab.assistant_on_a_run();
    takes_back(&mut lab.w, &assistant, &ask);
    assert_eq!(undone_where_told(&lab.w, &thread, BACK, Some(&brief), "folded"), 1);
    assert_eq!(row(&lab.w, &thread).queued.len(), 1);
}

/// How an answer a turn took already comes to hold no longer: the ask is
/// open again either way.
#[derive(Clone, Copy, Debug)]
enum Undone {
    TakenBack,
    Changed,
}

/// The ask's parts for [`Undone::Changed`]: the choice, an optional part
/// answered late, and the required one that opens then.
fn reopened_by_a_late_answer() -> serde_json::Value {
    json!([
        Asked::Choice.part(),
        { "id": "p2", "kind": "text", "required": false, "question": "Anything else?" },
        { "id": "how", "kind": "text", "question": "How, then?", "when": { "answered": { "part": "p2" } } },
    ])
}

fn dismisses(w: &mut World, by: &Actor, ask: &AskId, note: &str) {
    w.ok(by.clone(), command("ask.withdraw", json!({ "ask": ask, "note": note })));
}

/// A turn took the answer already, so that it no longer holds waits alone,
/// on another mark than the message waiting ahead of it. What the member
/// says next, an answer or a dismissal with a note, is of that first
/// message's mark, and still waits after the word it follows: the thread
/// hears what stands last. The message ahead is left as it was.
#[test]
fn what_follows_an_undone_answer_never_waits_ahead_of_the_word_it_was_undone() {
    const NOTE: &str = "Use last year's list instead";
    for kind in ASKERS {
        for undone in [Undone::TakenBack, Undone::Changed] {
            for (his_ahead, dismissed) in [(true, false), (true, true), (false, false), (false, true)] {
                let case = format!("{kind:?}, {undone:?}, his ahead: {his_ahead}, dismissed: {dismissed}");
                let mut lab = lab();
                let (thread, ask) = lab.asked_by(kind, reopened_by_a_late_answer());
                let (assistant, brief) = lab.assistant_on_a_run();
                let member = lab.w.member();
                answers(&mut lab.w, &member, &ask, "p1", Asked::Choice.yes());
                turns(&mut lab.w, &thread);
                let bus = asks_of(&mut lab.w, &thread, "Book the bus?", json!([Asked::Choice.part()]));
                ends(&mut lab.w, &thread);
                assert!(row(&lab.w, &thread).queued.is_empty(), "{case}: the premise: its turn took the answer");

                let (ahead, undoes) = if his_ahead { (&member, &assistant) } else { (&assistant, &member) };
                answers(&mut lab.w, ahead, &bus, "p1", Asked::Choice.yes());
                let first = row(&lab.w, &thread).queued;
                assert_eq!(first.len(), 1, "{case}: the premise: {first:?}");
                let word = match undone {
                    Undone::TakenBack => {
                        takes_back(&mut lab.w, undoes, &ask);
                        BACK
                    }
                    Undone::Changed => {
                        answers(&mut lab.w, undoes, &ask, "p2", json!({ "kind": "text", "text": "Order the banners" }));
                        CHANGED
                    }
                };
                assert_eq!(lab.w.ask(&ask).state, AskState::Open, "{case}: the premise");
                let two = row(&lab.w, &thread).queued;
                assert!(two.len() == 2 && two[1].text.contains(word) && !tells_answer(&two[1]), "{case}: the premise: it waits alone: {two:?}");

                let follows = if dismissed {
                    dismisses(&mut lab.w, ahead, &ask, NOTE);
                    NOTE
                } else {
                    let (part, value) = match undone {
                        Undone::TakenBack => ("p1", Asked::Choice.yes()),
                        Undone::Changed => ("how", json!({ "kind": "text", "text": "By post" })),
                    };
                    answers(&mut lab.w, ahead, &ask, part, value);
                    assert_eq!(lab.w.ask(&ask).state, AskState::Answered, "{case}: the premise");
                    "answered your ask \u{201c}Ship the invites?\u{201d}:"
                };
                let queued = row(&lab.w, &thread).queued;
                assert_eq!(queued.len(), 3, "{case}: {queued:?}");
                assert_eq!(queued[..2], two[..], "{case}: what waited is as it was");
                assert!(queued[2].text.contains(follows) && !queued[2].text.contains(word), "{case}: {}", queued[2].text);
                assert_eq!(queued[2].from_routine.as_ref(), (!his_ahead).then_some(&brief), "{case}: its own run's");
                assert_eq!(queued[2].directed_by.is_some(), his_ahead && !dismissed, "{case}: his word goes with his answer alone");
            }
        }
    }
}

// ---------------------------------------------------- an archived asker's queue

fn archives(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadArchive(OnThread { thread: thread.clone() }));
}

fn restores(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadUnarchive(OnThread { thread: thread.clone() }));
    assert_ne!(row(w, thread).state, ThreadState::Archived, "the premise: restored");
}

/// Answered, archived before a turn took it, and taken back since: the
/// thread keeps its queue, so what waits there is undone there. Restored, its
/// turn hears both, on nobody's word, and is the run's if either was. A
/// hidden worker's live stand-in is told all the same.
#[test]
fn an_answer_undone_while_its_asker_is_archived_is_undone_in_its_own_queue() {
    for kind in ASKERS {
        for by_him in [true, false] {
            let case = format!("{kind:?}, taken back by him: {by_him}");
            let mut lab = lab();
            let (thread, ask) = lab.asked_by(kind, json!([Asked::Choice.part()]));
            let (assistant, brief) = lab.assistant_on_a_run();
            says_yes(&mut lab.w, &ask, Asked::Choice);
            let waiting = row(&lab.w, &thread).queued;
            assert!(waiting.len() == 1 && waiting[0].directed_by.is_some(), "{case}: the premise: {waiting:?}");
            archives(&mut lab.w, &thread);
            assert_eq!(row(&lab.w, &thread).queued, waiting, "{case}: the premise: its queue is kept");

            let by = if by_him { lab.w.member() } else { assistant };
            takes_back(&mut lab.w, &by, &ask);
            let runs = (!by_him).then_some(&brief);
            assert_eq!(undone_where_told(&lab.w, &thread, BACK, runs, &case), 1, "{case}");
            assert_eq!(row(&lab.w, &thread).queued.len(), 1, "{case}: said once");
            assert_eq!(row(&lab.w, &thread).state, ThreadState::Archived, "{case}: archived still");
            let earlier = format!("An answer was taken back for an earlier check-in ({thread}): {BACK}");
            let stand_ins = lab.w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.state != ThreadState::Archived && t.queued.iter().any(|m| m.text.contains(&earlier))).count();
            assert_eq!(stand_ins, usize::from(!matches!(kind, Asker::Discussion | Asker::Worker)), "{case}: a live worker hears a hidden one's");

            restores(&mut lab.w, &thread);
            let running = turns(&mut lab.w, &thread);
            assert_eq!((running.turn_routine.as_ref(), running.directed_by.as_ref()), (runs, None), "{case}: on nobody's word");
        }
    }
}

/// Answered anew while the thread is archived still: what waits there says to
/// wait for the next answer, so the thread hears that one too, after it, and
/// never waits for good. Restored, it acts on it as the hub's word. An
/// archived thread with nothing waiting is told nothing, as before.
#[test]
fn an_archived_asker_told_to_wait_for_an_answer_hears_the_next_one() {
    for kind in [Asker::Discussion, Asker::Worker] {
        for (by_him, took) in [(true, false), (false, false), (true, true)] {
            let case = format!("{kind:?}, taken back by him: {by_him}, a turn took it: {took}");
            let mut lab = lab();
            let (thread, ask) = lab.asked_by(kind, json!([Asked::Choice.part()]));
            let (assistant, brief) = lab.assistant_on_a_run();
            says_yes(&mut lab.w, &ask, Asked::Choice);
            if took {
                turns(&mut lab.w, &thread);
                ends(&mut lab.w, &thread);
            }
            archives(&mut lab.w, &thread);
            let by = if by_him { lab.w.member() } else { assistant };
            takes_back(&mut lab.w, &by, &ask);
            says_yes(&mut lab.w, &ask, Asked::Choice);

            let queued = row(&lab.w, &thread).queued;
            if took {
                assert!(queued.is_empty(), "{case}: {queued:?}");
                continue;
            }
            assert_eq!(queued.len(), if by_him { 1 } else { 2 }, "{case}: a message for each mark: {queued:?}");
            assert_eq!(queued[0].from_routine.as_ref(), (!by_him).then_some(&brief), "{case}");
            assert_eq!(queued.last().unwrap().from_routine, None, "{case}: his answer is nobody's run's");
            assert!(queued.iter().all(|m| m.directed_by.is_none()), "{case}: {queued:?}");
            let all = queued.iter().map(|m| m.text.as_str()).collect::<Vec<_>>().join("\n");
            assert_eq!((all.matches(BACK).count(), all.matches("answered your ask").count()), (1, 2), "{case}: {all}");
            assert!(all.rfind("answered your ask") > all.find(BACK), "{case}: the answer that stands comes last: {all}");
            assert_eq!(row(&lab.w, &thread).state, ThreadState::Archived, "{case}: archived still");
        }
    }
}
