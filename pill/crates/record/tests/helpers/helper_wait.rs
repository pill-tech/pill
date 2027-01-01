//! How a parent waits on its helpers (`itm_01M98045TV9FYK56RZMQFP1FAQ`).
//!
//! - As each ends (the default, `each`): a parent at rest is woken by the
//!   first helper that finishes or fails, told which, how and how many
//!   still run; one that ends while the woken turn runs is told to the
//!   next turn, never dropped; two that end while it waits for room are
//!   told in one message; a helper started and ended within a turn that
//!   never parked tells it nothing; a parent waiting for a resource takes
//!   the first answer once it has it, while others still run.
//! - Once all have (`all`, by `thread.wait_helpers` or `hub.helper_wanted`'s
//!   `wait_mode`): only the last wakes it, told of every answer; cancelling
//!   the last wakes it with the answers that waited.
//! - With no end (`indefinite`): the parked parent is never auto-settled nor
//!   archived as an idle or done check-in, however long it waits, and any
//!   helper of its own that ends wakes it, waited on by name or not;
//!   cleared, it is settled and archived as any thread is.
//! - An open ask keeps a helper waited on only when it blocks it: one that
//!   ends its turn with a non-blocking ask still open has settled. Under
//!   `wake_on_blocked`, its harness's own ask is a block too, though never
//!   marked blocking, while the turn that asked waits on it, or the
//!   background work that asked between turns. The line of one that settled
//!   names the asks it left open.
//! - A wait nothing will end (on one settled, archived or removed with its
//!   parent not told, or that never was its to wait on) is let go of on the
//!   next tick, or as the parent's own turn ends.
//! - One cut short and let go of its own last wait goes on, and is waited on,
//!   unless it was stopped or its claims were over since: it is told of then
//!   as stopped, never as finished.
//! - `thread.wait_helpers` is held to the rules of any command that changes
//!   a thread; a helper it names that the caller may not see reads as no
//!   thread, one that is no helper of it is refused.
//!
//! Run with `cargo test -p pill-record --test helpers helper_wait::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{SqliteStore, CHECK_IN_IDLE_GRACE};
use serde_json::{json, Value};

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn ended(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap()
}

fn failed(w: &mut World, thread: &ThreadId, why: &str) -> Applied {
    let turn = row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some(why.into()) })).unwrap()
}

fn helper(parent: &ThreadId, role: &RoleId, title: &str, wait_mode: Option<HelperWaitMode>) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: None,
        parent: parent.clone(),
        title: title.into(),
        role: Some(role.clone()),
        role_name: None,
        harness: None,
        model: None,
        item: None,
        no_queue: false,
        wait_mode,
        caller_in_vm: None,
        caller_node: None,
    })
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

fn wait_helpers(args: Value) -> Command {
    command("thread.wait_helpers", args)
}

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

/// The hub's told messages waiting in a thread's queue.
fn told(w: &World, of: &ThreadId) -> Vec<QueuedMessage> {
    row(w, of).queued.into_iter().filter(|m| m.id.starts_with("told:") && matches!(m.by, Actor::Hub)).collect()
}

/// The hub hands the running turn its message, as the runner does.
fn delivered(w: &mut World, thread: &ThreadId) {
    let took = row(w, thread).queued.first().expect("a message for the turn").id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: took })).unwrap();
}

fn queue_entry(w: &World, thread: &ThreadId) -> Option<QueueEntry> {
    w.store.find::<QueueEntry>(&Runner::Thread { thread: thread.clone() }.key()).unwrap()
}

struct Shop {
    w: World,
    /// A role with room for three helpers at once.
    scouts: RoleId,
    first: ThreadId,
    second: ThreadId,
}

/// One workhorse at a time, three scouts at a time, on a machine with room
/// for all.
fn shop() -> Shop {
    shop_in(World::new())
}

fn shop_in(mut w: World) -> Shop {
    w.place("The office machine", 8);
    let launch = w.project("Spring launch");
    let workhorse = w.role("workhorse", |role| role.at_once = Some(1));
    let scouts = w.role("scout", |role| role.at_once = Some(3));
    let first = w.thread_in(&launch, &workhorse, "The login fix");
    let second = w.thread_in(&launch, &workhorse, "The signup fix");
    Shop { w, scouts, first, second }
}

/// The login fix runs, ends its turn and hands work to two scouts, woken as
/// `mode` says (left out: as each ends).
fn parked_on_two(s: &mut Shop, mode: Option<HelperWaitMode>) -> (ThreadId, ThreadId) {
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", mode)).unwrap());
    let two: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The benchmark", None)).unwrap());
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()]);
    assert!(parent.helper_wait_armed, "handed over at rest, it awaits them");
    assert_eq!(parent.state, ThreadState::Warm);
    (one, two)
}

// ------------------------------------------------------------------- each

/// The first helper to finish wakes the parent at once, told how many still
/// run; the second, ending while the woken turn runs, is queued for the
/// next turn, never dropped.
#[test]
fn each_helper_wakes_its_parent_as_it_ends_and_none_is_dropped_mid_turn() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    s.w.pass(MINUTE);

    let a = ended(&mut s.w, &one);
    let over = events_of(&a.events, EventKind::ThreadHelperEnded);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].detail["remaining"], 1);
    assert_eq!(over[0].detail["how"], "completed");
    let resumed = events_of(&a.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "woken by the first, not the last");
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert_eq!(resumed[0].detail["remaining"], 1);
    assert_eq!(resumed[0].detail["started"], true);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert_eq!(parent.waits_on_helpers, vec![two.clone()]);
    assert!(parent.helper_wait_armed);
    // Its turn has something to run: the answer, as its message.
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1);
    assert_eq!(parent.queued[0].id, said[0].id, "the turn takes it");
    assert!(said[0].text.contains(one.as_str()) && said[0].text.contains("\u{201c}The audit\u{201d}"), "{}", said[0].text);
    assert!(said[0].text.contains("finished (1 helper still running)"), "{}", said[0].text);

    // The node has the message; the benchmark ends while the turn runs.
    delivered(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    let b = ended(&mut s.w, &two);
    assert_eq!(events_of(&b.events, EventKind::ThreadHelperEnded).len(), 1);
    assert!(events_of(&b.events, EventKind::ThreadResumeQueued).is_empty(), "it runs: no second resume");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1, "queued for its next turn: {:?}", parent.queued);
    assert!(said[0].text.contains(two.as_str()) && said[0].text.contains("\u{201c}The benchmark\u{201d} ({}) finished.".replace("{}", two.as_str()).as_str()), "{}", said[0].text);
    assert!(!said[0].text.contains("still running"), "{}", said[0].text);

    // Its turn ends with nothing left to wait on: it awaits no more, and
    // the answer still waits for its next turn.
    ended(&mut s.w, &s.first);
    let parent = row(&s.w, &s.first);
    assert!(!parent.helper_wait_armed);
    assert_eq!(told(&s.w, &s.first).len(), 1);
}

/// Two helpers that end while their parent waits for its role's room are
/// told in one message, taken by one turn.
#[test]
fn answers_that_come_while_the_parent_waits_for_room_are_told_together() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    // The workhorse's one slot is taken.
    assert_eq!(s.w.hub(wants(&s.second)).unwrap().output, Output::Started);
    s.w.pass(MINUTE);

    let a = ended(&mut s.w, &one);
    let resumed = events_of(&a.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["started"], false);
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Queued);
    assert!(queue_entry(&s.w, &s.first).unwrap().resuming, "ahead of new work");

    s.w.pass(MINUTE);
    let b = ended(&mut s.w, &two);
    assert_eq!(events_of(&b.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Queued);
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1, "one message: {said:?}");
    assert!(said[0].text.contains(one.as_str()) && said[0].text.contains(two.as_str()), "{}", said[0].text);
    assert_eq!(said[0].text.lines().filter(|line| line.starts_with("- ")).count(), 2, "{}", said[0].text);

    // The slot frees: one turn takes both.
    ended(&mut s.w, &s.second);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert_eq!(parent.queued.len(), 1);
    assert_eq!(parent.queued[0].id, said[0].id);
}

/// A helper that fails wakes its parent at once, saying it failed and why.
#[test]
fn a_failed_helper_wakes_its_parent_with_why() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    s.w.hub(wants(&one)).unwrap();
    s.w.pass(MINUTE);

    let a = failed(&mut s.w, &one, "the model refused:\n  quota spent");
    let over = events_of(&a.events, EventKind::ThreadHelperEnded);
    assert_eq!(over[0].detail["how"], "failed");
    let resumed = events_of(&a.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["how"], "failed");
    let said = told(&s.w, &s.first);
    let text = &said[0].text;
    assert!(text.contains(&format!("\u{201c}The audit\u{201d} ({one}) failed: the model refused: quota spent (1 helper still running). Check its thread")), "{text}");
    assert_eq!(text.lines().count(), 2, "one line for it, whatever its reason held: {text}");
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![two]);
}

/// A helper started and ended within a turn that never parked tells its
/// parent nothing: no resume, nothing queued.
#[test]
fn a_helper_within_a_running_turn_tells_its_parent_nothing() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let quick: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A quick look", None)).unwrap());
    assert!(!row(&s.w, &s.first).helper_wait_armed);
    let done = ended(&mut s.w, &quick);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty());
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());
    assert!(parent.queued.is_empty(), "{:?}", parent.queued);
    ended(&mut s.w, &s.first);
    assert!(!row(&s.w, &s.first).helper_wait_armed);
}

/// A parent at rest woken by something else (a member's message) while its
/// helpers work still hears of each: it awaits them across its turns.
#[test]
fn a_parent_running_for_another_reason_still_hears_of_its_helpers() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    s.w.ok(s.w.member(), Command::ThreadSend(ThreadText { thread: s.first.clone(), text: "How is it going?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    s.w.hub(wants(&s.first)).unwrap();
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
    delivered(&mut s.w, &s.first);
    ended(&mut s.w, &one);
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1);
    assert!(said[0].text.contains(one.as_str()));
}

fn resource_take(w: &mut World, thread: &ThreadId, resource: &ResourceId) -> Applied {
    w.ok(World::agent(thread), Command::ResourceTake(ResourceTake { resource: resource.clone(), by: None, lease: None, amount: None }))
}

fn give_back(w: &mut World, thread: &ThreadId, resource: &ResourceId) -> Applied {
    w.ok(World::agent(thread), Command::ResourceGiveBack(ResourceGiveBack { resource: resource.clone(), by: None }))
}

/// The login fix waits in the queue for the printer the signup fix holds,
/// with two scouts at work for it.
fn waiting_for_the_printer(s: &mut Shop, mode: Option<HelperWaitMode>) -> (ResourceId, ThreadId, ThreadId) {
    let printer = s.w.resource("The printer", 1);
    let other = s.w.thread_in(&row(&s.w, &s.first).project.unwrap(), &s.scouts, "Holds the printer");
    s.w.hub(wants(&other)).unwrap();
    assert_eq!(resource_take(&mut s.w, &other, &printer).output, Output::Started);
    s.w.hub(wants(&s.first)).unwrap();
    assert!(matches!(resource_take(&mut s.w, &s.first, &printer).output, Output::Queued { .. }));
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", mode)).unwrap());
    let two: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The benchmark", None)).unwrap());
    s.second = other;
    (printer, one, two)
}

/// Waiting for a resource as each helper ends: the first answer waits for
/// the resource, and the parent takes it once it has it, while the other
/// helper still runs.
#[test]
fn a_parent_waiting_for_a_resource_takes_the_first_answer_once_it_has_it() {
    let mut s = shop();
    let (printer, one, two) = waiting_for_the_printer(&mut s, None);
    s.w.pass(MINUTE);
    let a = ended(&mut s.w, &one);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "it waits for the printer");
    let said = told(&s.w, &s.first);
    assert!(said[0].text.contains("finished while you waited for \u{201c}The printer\u{201d} (1 helper still running)"), "{}", said[0].text);

    let holder = s.second.clone();
    let back = give_back(&mut s.w, &holder, &printer);
    let resumed = events_of(&back.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "resumed while the benchmark still runs");
    assert_eq!(resumed[0].detail["resource"], printer.as_str());
    assert!(queue_entry(&s.w, &s.first).is_none());
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert_eq!(parent.waits_on_helpers, vec![two]);
}

/// Waiting for all of them, a parent given its resource while a helper
/// still runs stays at rest.
#[test]
fn a_parent_waiting_for_all_and_a_resource_stays_at_rest_while_one_runs() {
    let mut s = shop();
    let (printer, one, two) = waiting_for_the_printer(&mut s, Some(HelperWaitMode::All));
    s.w.pass(MINUTE);
    ended(&mut s.w, &one);
    let holder = s.second.clone();
    let back = give_back(&mut s.w, &holder, &printer);
    assert!(events_of(&back.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Warm);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![two]);
}

// -------------------------------------------------------------------- all

/// Waiting for all, set by `thread.wait_helpers`: the first answer wakes
/// nothing, the last wakes the parent, told of both.
#[test]
fn waiting_for_all_only_the_last_wakes_the_parent_told_of_every_answer() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let set = s.w.ok(World::agent(&s.first), wait_helpers(json!({ "mode": "all" })));
    let said = events_of(&set.events, EventKind::ThreadHelperWaitSet);
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].detail["mode"], "all");
    assert_eq!(said[0].detail["helpers_count"], 2);
    s.w.pass(MINUTE);

    let a = ended(&mut s.w, &one);
    assert_eq!(events_of(&a.events, EventKind::ThreadHelperEnded).len(), 1);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(told(&s.w, &s.first).is_empty());
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Warm);

    s.w.pass(MINUTE);
    let b = ended(&mut s.w, &two);
    let resumed = events_of(&b.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["remaining"], 0);
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1);
    assert!(said[0].text.contains(one.as_str()) && said[0].text.contains(two.as_str()), "{}", said[0].text);
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
}

/// Waiting for all, set as the helper was asked for: cancelling the last
/// one waited on wakes the parent with the answer that waited.
#[test]
fn waiting_for_all_cancelling_the_last_wakes_the_parent_with_the_answer() {
    let mut s = shop();
    let launch = row(&s.w, &s.first).project.unwrap();
    let auditor = s.w.role("auditor", |role| role.at_once = Some(1));
    let busy = s.w.thread_in(&launch, &auditor, "The audit that runs");
    s.w.hub(wants(&busy)).unwrap();
    s.w.hub(wants(&s.first)).unwrap();
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", Some(HelperWaitMode::All))).unwrap());
    let queued = s.w.hub(helper(&s.first, &auditor, "The second audit", None)).unwrap();
    let Output::Queued { who: Runner::Thread { thread: two }, .. } = queued.output.clone() else { panic!("{:?}", queued.output) };
    assert_eq!(row(&s.w, &s.first).helper_wait_mode, HelperWaitMode::All);
    s.w.pass(MINUTE);
    let a = ended(&mut s.w, &one);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty());

    let cancelled = s.w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: two.clone() } })).unwrap();
    let resumed = events_of(&cancelled.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert_eq!(resumed[0].detail["cancelled"], two.as_str());
    let said = told(&s.w, &s.first);
    assert!(said[0].text.contains(one.as_str()), "{}", said[0].text);
    assert_ne!(row(&s.w, &s.first).state, ThreadState::Warm);
}

/// The same while the parent waits for a resource: the cancel tells it the
/// answer, which it takes once it has the resource.
#[test]
fn waiting_for_all_and_a_resource_a_cancel_tells_the_answer_for_later() {
    let mut s = shop();
    let launch = row(&s.w, &s.first).project.unwrap();
    let auditor = s.w.role("auditor", |role| role.at_once = Some(1));
    let busy = s.w.thread_in(&launch, &auditor, "The audit that runs");
    s.w.hub(wants(&busy)).unwrap();
    let printer = s.w.resource("The printer", 1);
    let holder = s.w.thread_in(&launch, &s.scouts, "Holds the printer");
    s.w.hub(wants(&holder)).unwrap();
    resource_take(&mut s.w, &holder, &printer);
    s.w.hub(wants(&s.first)).unwrap();
    resource_take(&mut s.w, &s.first, &printer);
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", Some(HelperWaitMode::All))).unwrap());
    let queued = s.w.hub(helper(&s.first, &auditor, "The second audit", None)).unwrap();
    let Output::Queued { who: Runner::Thread { thread: two }, .. } = queued.output.clone() else { panic!("{:?}", queued.output) };
    s.w.pass(MINUTE);
    ended(&mut s.w, &one);
    assert!(told(&s.w, &s.first).is_empty(), "waiting for all, nothing yet");

    let cancelled = s.w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: two } })).unwrap();
    assert!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).is_empty(), "it waits for the printer");
    let said = told(&s.w, &s.first);
    assert!(said[0].text.contains(one.as_str()) && said[0].text.contains("The printer"), "{}", said[0].text);

    let back = give_back(&mut s.w, &holder, &printer);
    assert_eq!(events_of(&back.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
}

// ------------------------------------------------------------- indefinite

/// Waiting with no end, a parent is woken by a helper of its own it never
/// named, one made with `thread.create`; the wait outlasts the turn.
#[test]
fn waiting_indefinitely_any_helper_of_its_own_wakes_the_parent() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let set = s.w.ok(World::agent(&s.first), wait_helpers(json!({ "indefinite": true })));
    assert_eq!(set.output, Output::Done);
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_wait_indefinite && parent.helper_wait_armed);
    ended(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).helper_wait_armed, "the wait outlasts the turn");

    let mut create = new_thread(None, "A side errand");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty(), "never named");
    s.w.hub(wants(&errand)).unwrap();
    s.w.pass(MINUTE);
    let done = ended(&mut s.w, &errand);
    let resumed = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", done.events);
    assert_eq!(resumed[0].detail["from"], errand.as_str());
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.helper_wait_indefinite, "still waiting with no end");
    assert!(told(&s.w, &s.first)[0].text.contains(errand.as_str()));

    // A failed one wakes it too, mid-turn as for its next turn.
    delivered(&mut s.w, &s.first);
    let mut create = new_thread(None, "Another errand");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let another: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    s.w.hub(wants(&another)).unwrap();
    failed(&mut s.w, &another, "it crashed");
    let said = told(&s.w, &s.first);
    assert!(said.iter().any(|m| m.text.contains(another.as_str()) && m.text.contains("failed: it crashed")), "{said:?}");

    // Settled, it waits no more.
    s.w.ok(s.w.member(), command("thread.archive", json!({ "thread": s.first })));
    let parent = row(&s.w, &s.first);
    assert!(!parent.helper_wait_indefinite && !parent.helper_wait_armed && parent.waits_on_helpers.is_empty());
}

/// A Home thread waiting with no end is never auto-settled, however long
/// it waits; cleared, it settles once quiet for the whole inactivity.
#[test]
fn waiting_indefinitely_keeps_a_thread_from_auto_settling_until_cleared() {
    let mut w = World::new();
    w.ok(w.member(), Command::WorkspaceSetAutoSettle(SetAutoSettle { after_ms: Some(HOUR) }));
    let waiting = w.thread(None, "Waits on its helpers");
    let control = w.thread(None, "Waits on nothing");
    w.ok(World::agent(&waiting), wait_helpers(json!({ "indefinite": true })));
    assert!(row(&w, &waiting).waits_on_helpers.is_empty());

    w.pass(7 * DAY);
    w.tick();
    assert_eq!(row(&w, &control).state, ThreadState::Archived, "the control settles");
    assert_ne!(row(&w, &waiting).state, ThreadState::Archived, "never settled while it waits");

    let cleared = w.ok(World::agent(&waiting), wait_helpers(json!({ "clear": true })));
    assert_eq!(events_of(&cleared.events, EventKind::ThreadHelperWaitSet)[0].detail["cleared"], true);
    let parent = row(&w, &waiting);
    assert!(!parent.helper_wait_indefinite && !parent.helper_wait_armed);
    assert_eq!(parent.helper_wait_mode, HelperWaitMode::Each);
    w.pass(HOUR - MINUTE);
    w.tick();
    assert_ne!(row(&w, &waiting).state, ThreadState::Archived, "a whole window from the clear");
    w.pass(2 * MINUTE);
    w.tick();
    assert_eq!(row(&w, &waiting).state, ThreadState::Archived);

    // `indefinite: false` ends it as `clear` does.
    let again = w.thread(None, "Waits again");
    w.ok(World::agent(&again), wait_helpers(json!({ "indefinite": true, "mode": "all" })));
    w.pass(3 * DAY);
    w.tick();
    assert_ne!(row(&w, &again).state, ThreadState::Archived);
    w.ok(World::agent(&again), wait_helpers(json!({ "indefinite": false })));
    assert_eq!(row(&w, &again).helper_wait_mode, HelperWaitMode::All, "the mode stays as it was");
    w.pass(HOUR + MINUTE);
    w.tick();
    assert_eq!(row(&w, &again).state, ThreadState::Archived);
}

fn check_ins() -> World {
    World::with(SqliteStore::in_memory().unwrap().with_check_in_sweep_ms(0))
}

/// The project's newest hidden check-in, opened by its schedule.
fn check_in(w: &mut World, project: &ProjectId) -> ThreadId {
    w.pass(10 * MINUTE);
    w.tick();
    w.store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub() && t.state != ThreadState::Archived)
        .max_by_key(|t| t.created_rev)
        .expect("a check-in is opened")
        .id
}

fn run_check_in(w: &mut World, id: &ThreadId) {
    assert_eq!(w.hub(wants(id)).unwrap().output, Output::Started);
    for message in row(w, id).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: id.clone(), message: message.id })).unwrap();
    }
}

fn busy_project(w: &mut World) -> ProjectId {
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    let mut file = item_under(&outcome, "Draft the release notes");
    file.holder = Some(Holder::Agent { role: Some(workhorse) });
    file.auto_dispatch = Some(false);
    w.file(World::agent(&hive), file);
    project
}

/// A hidden check-in waiting with no end is archived neither when its turn
/// ends cleanly nor once idle past its grace; cleared, it is.
#[test]
fn waiting_indefinitely_keeps_a_check_in_from_being_archived() {
    let mut w = check_ins();
    let launch = busy_project(&mut w);
    let id = check_in(&mut w, &launch);
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: launch.clone(), minutes: Some(0), skip_when_inactive: None }));
    run_check_in(&mut w, &id);
    w.ok(World::agent(&id), wait_helpers(json!({ "indefinite": true })));
    let turn = row(&w, &id).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: id.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
    assert_eq!(row(&w, &id).state, ThreadState::Warm, "a done check-in waiting with no end stays");

    w.pass(7 * DAY);
    w.tick();
    assert_eq!(row(&w, &id).state, ThreadState::Warm, "idle past its grace, it still waits");
    assert!(row(&w, &id).helper_wait_indefinite);

    w.ok(World::agent(&id), wait_helpers(json!({ "clear": true })));
    w.pass(CHECK_IN_IDLE_GRACE + MINUTE);
    w.tick();
    assert_eq!(row(&w, &id).state, ThreadState::Archived, "cleared, its grace past");
}

// ----------------------------------------------------------- the command

/// `thread.wait_helpers` names a thread's live helpers to wait on, once
/// each; a thread leaving out `thread` sets its own.
#[test]
fn naming_helpers_adds_them_once() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "An errand");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    s.w.hub(wants(&errand)).unwrap();
    let set = s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [errand, errand] })));
    assert_eq!(events_of(&set.events, EventKind::ThreadHelperWaitSet)[0].detail["helpers_count"], 1);
    s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "helpers": [errand] })));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
    assert!(parent.helper_wait_armed);

    // Parked on it, its end wakes the parent.
    ended(&mut s.w, &s.first);
    let done = ended(&mut s.w, &errand);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1);
}

/// What `thread.wait_helpers` refuses: nothing to say, `clear` with more,
/// a thread that is not a helper of the target, an archived helper, an
/// archived target, a caller that names no thread.
#[test]
fn the_command_refuses_what_makes_no_sense() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "An errand");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    let me = World::agent(&s.first);
    let before = serde_json::to_value(row(&s.w, &s.first)).unwrap();
    for (what, args) in [
        ("nothing", json!({})),
        ("clear and indefinite", json!({ "clear": true, "indefinite": true })),
        ("clear and helpers", json!({ "clear": true, "helpers": [errand] })),
        ("not its helper", json!({ "helpers": [s.second] })),
    ] {
        let refused = s.w.refused(me.clone(), wait_helpers(args));
        assert!(matches!(refused, Rejected::Invalid { .. }), "{what}: {refused:?}");
    }
    assert!(matches!(s.w.refused(s.w.member(), wait_helpers(json!({ "indefinite": true }))), Rejected::Invalid { .. }), "the member names the thread");
    let ghost: ThreadId = "thr_01JD0000000000000000000000".parse().unwrap();
    let gone = s.w.refused(me.clone(), wait_helpers(json!({ "helpers": [ghost] })));
    assert!(matches!(&gone, Rejected::NotFound { row } if row.kind == RowKind::Thread), "{gone:?}");
    assert_eq!(serde_json::to_value(row(&s.w, &s.first)).unwrap(), before, "nothing changed");

    s.w.ok(me.clone(), command("thread.archive", json!({ "thread": errand })));
    let refused = s.w.refused(me.clone(), wait_helpers(json!({ "helpers": [errand] })));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    s.w.ok(s.w.member(), command("thread.archive", json!({ "thread": s.second })));
    let refused = s.w.refused(s.w.member(), wait_helpers(json!({ "thread": s.second, "indefinite": true })));
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    let refused = s.w.refused(Actor::Outside { name: "Zapier".into() }, wait_helpers(json!({ "thread": s.first, "indefinite": true })));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
}

/// A sibling may not set how a thread waits; a helper of a sealed thread,
/// named from outside its compartment, reads as no thread, word for word
/// as an id that names none.
#[test]
fn the_command_is_held_to_who_manages_and_who_sees() {
    let mut w = World::new();
    let sealed_compartment: CompartmentId = made(&w.ok(w.member(), command("compartment.create", json!({ "name": "A", "sealed": true }))));
    let client = w.project("Client A");
    w.ok(w.member(), command("project.set_compartment", json!({ "project": client, "compartment": sealed_compartment })));
    let launch = w.project("Spring launch");
    let mine = w.thread(Some(&launch), "Print quotes");
    let sibling = w.thread(Some(&launch), "Book the venue");
    let sealed = w.thread(Some(&client), "Client A plans");
    let mut create = new_thread(Some(&client), "Client A, the numbers");
    create.parent = Some(ThreadParent { thread: sealed.clone(), parent_as: ParentAs::Helper });
    let sealed_helper: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    w.hub(wants(&sealed_helper)).unwrap();

    let refused = w.refused(World::agent(&sibling), wait_helpers(json!({ "thread": mine, "indefinite": true })));
    assert!(matches!(refused, Rejected::NotAllowed { .. }), "{refused:?}");
    let refused = w.refused(World::agent(&mine), wait_helpers(json!({ "thread": sealed, "indefinite": true })));
    let gone = w.refused(World::agent(&mine), wait_helpers(json!({ "thread": "thr_01JD0000000000000000000000", "indefinite": true })));
    assert_eq!(format!("{refused:?}").replace(sealed.as_str(), "<id>"), format!("{gone:?}").replace("thr_01JD0000000000000000000000", "<id>"));
    assert!(matches!(refused, Rejected::NotFound { .. }), "{refused:?}");

    let hidden = w.refused(World::agent(&mine), wait_helpers(json!({ "helpers": [sealed_helper] })));
    let gone = w.refused(World::agent(&mine), wait_helpers(json!({ "helpers": ["thr_01JD0000000000000000000000"] })));
    assert!(matches!(hidden, Rejected::NotFound { .. }), "{hidden:?}");
    assert_eq!(format!("{hidden} | {hidden:?}").replace(sealed_helper.as_str(), "<id>"), format!("{gone} | {gone:?}").replace("thr_01JD0000000000000000000000", "<id>"));
    assert!(!row(&w, &mine).helper_wait_indefinite && row(&w, &mine).waits_on_helpers.is_empty());
    assert!(!row(&w, &sealed).helper_wait_indefinite);

    // Its own Hive and the sealed thread itself set it.
    let hive = w.hive(&launch);
    w.ok(World::agent(&hive), wait_helpers(json!({ "thread": mine, "mode": "all" })));
    assert_eq!(row(&w, &mine).helper_wait_mode, HelperWaitMode::All);
    w.ok(World::agent(&sealed), wait_helpers(json!({ "helpers": [sealed_helper] })));
    assert_eq!(row(&w, &sealed).waits_on_helpers, vec![sealed_helper]);
}

/// A row written before these fields read as the defaults, and the
/// defaults are never written.
#[test]
fn old_rows_read_as_waiting_on_each_with_no_end() {
    let mut w = World::new();
    let t = w.thread(None, "Old");
    let body = serde_json::to_value(row(&w, &t)).unwrap();
    for field in ["helper_wait_mode", "helper_wait_indefinite", "helper_wait_armed", "helper_answers_pending", "helper_of_turn"] {
        assert!(body.get(field).is_none(), "{field} written at its default: {body}");
    }
    let back: Thread = serde_json::from_value(body).unwrap();
    assert_eq!(back.helper_wait_mode, HelperWaitMode::Each);
    assert!(!back.helper_wait_indefinite && !back.helper_wait_armed);
    assert!(back.helper_answers_pending.is_empty() && back.helper_of_turn.is_none());
    w.ok(World::agent(&t), wait_helpers(json!({ "mode": "all", "indefinite": true })));
    let body = serde_json::to_value(row(&w, &t)).unwrap();
    assert_eq!(body["helper_wait_mode"], "all");
    assert_eq!(body["helper_wait_indefinite"], true);
    assert_eq!(body["helper_wait_armed"], true);
}

// ------------------------------------------- Step 4: audited regressions

/// A later task for the helper `id` of `parent`, woken as `wait_mode` says.
fn again(parent: &ThreadId, id: &ThreadId, wait_mode: Option<HelperWaitMode>) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: Some(id.clone()),
        parent: parent.clone(),
        title: "Again".into(),
        role: None,
        role_name: None,
        harness: None,
        model: None,
        item: None,
        no_queue: false,
        wait_mode,
        caller_in_vm: None,
        caller_node: None,
    })
}

/// A member's message wakes the parent, whose turn takes it.
fn member_wakes(s: &mut Shop) {
    s.w.ok(s.w.member(), Command::ThreadSend(ThreadText { thread: s.first.clone(), text: "How is it going?".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    s.w.hub(wants(&s.first)).unwrap();
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
    delivered(&mut s.w, &s.first);
}

/// Whether any told message names every one of `ids` (joined or apart).
fn told_of(w: &World, of: &ThreadId, ids: &[&ThreadId]) -> bool {
    let said: String = told(w, of).into_iter().map(|m| m.text).collect::<Vec<_>>().join("\n");
    ids.iter().all(|id| said.contains(id.as_str()))
}

/// A helper made by `thread.create` under the parent, running.
fn errand(s: &mut Shop, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let id: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    s.w.hub(wants(&id)).unwrap();
    id
}

/// P2-1 A: waiting for all, the first answer is kept across a turn a
/// member's message woke; the last, ending mid-turn, is told with it.
#[test]
fn waiting_for_all_an_answer_outlasts_a_member_turn_and_is_told_with_the_last_mid_turn() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);
    member_wakes(&mut s);
    assert!(told(&s.w, &s.first).is_empty());
    ended(&mut s.w, &two);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// P2-1 B: the same, with the member's turn over before the last ends: the
/// last wakes it, told of both.
#[test]
fn waiting_for_all_an_answer_outlasts_a_member_turn_and_wakes_with_the_last() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    ended(&mut s.w, &one);
    member_wakes(&mut s);
    ended(&mut s.w, &s.first);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);
    let done = ended(&mut s.w, &two);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.helper_answers_pending.is_empty());
}

/// P2-1: switching from `all` to `each` tells the kept answer at once,
/// never stranding it behind the helper still at work.
#[test]
fn switching_from_all_to_each_tells_the_kept_answer_at_once() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    ended(&mut s.w, &one);
    let set = s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "mode": "each" })));
    let resumed = events_of(&set.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", set.events);
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert_eq!(resumed[0].detail["remaining"], 1);
    assert!(told_of(&s.w, &s.first, &[&one]));
    assert!(!told_of(&s.w, &s.first, &[&two]));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.helper_answers_pending.is_empty());

    // Mid-turn, a switch queues it for the next turn instead.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    ended(&mut s.w, &one);
    member_wakes(&mut s);
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "mode": "each" })));
    assert!(told_of(&s.w, &s.first, &[&one]));
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// P2-1: cancelling the last helper waited on, after a turn in between,
/// still tells the kept answer.
#[test]
fn waiting_for_all_a_cancel_after_a_turn_in_between_tells_the_kept_answer() {
    let mut s = shop();
    let launch = row(&s.w, &s.first).project.unwrap();
    let auditor = s.w.role("auditor", |role| role.at_once = Some(1));
    let busy = s.w.thread_in(&launch, &auditor, "The audit that runs");
    s.w.hub(wants(&busy)).unwrap();
    s.w.hub(wants(&s.first)).unwrap();
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", Some(HelperWaitMode::All))).unwrap());
    let queued = s.w.hub(helper(&s.first, &auditor, "The second audit", None)).unwrap();
    let Output::Queued { who: Runner::Thread { thread: two }, .. } = queued.output.clone() else { panic!("{:?}", queued.output) };
    ended(&mut s.w, &one);
    member_wakes(&mut s);
    ended(&mut s.w, &s.first);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);

    let cancelled = s.w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: two.clone() } })).unwrap();
    let resumed = events_of(&cancelled.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", cancelled.events);
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert_eq!(resumed[0].detail["cancelled"], two.as_str());
    assert!(told_of(&s.w, &s.first, &[&one]));
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// P2-1: the same cancel while a turn runs queues the kept answer for the
/// next turn.
#[test]
fn waiting_for_all_a_cancel_mid_turn_queues_the_kept_answer() {
    let mut s = shop();
    let launch = row(&s.w, &s.first).project.unwrap();
    let auditor = s.w.role("auditor", |role| role.at_once = Some(1));
    let busy = s.w.thread_in(&launch, &auditor, "The audit that runs");
    s.w.hub(wants(&busy)).unwrap();
    s.w.hub(wants(&s.first)).unwrap();
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", Some(HelperWaitMode::All))).unwrap());
    let queued = s.w.hub(helper(&s.first, &auditor, "The second audit", None)).unwrap();
    let Output::Queued { who: Runner::Thread { thread: two }, .. } = queued.output.clone() else { panic!("{:?}", queued.output) };
    ended(&mut s.w, &one);
    member_wakes(&mut s);
    s.w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: two } })).unwrap();
    assert!(told_of(&s.w, &s.first, &[&one]));
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// P2-2: only a helper at work is waited on by name: one that never
/// started is refused, one whose turn is over is reported at once; `clear` lets go of those no longer
/// at work.
#[test]
fn naming_a_helper_not_at_work_is_refused() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "Not yet started");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let idle: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    let refused = s.w.refused(World::agent(&s.first), wait_helpers(json!({ "helpers": [idle] })));
    assert!(matches!(&refused, Rejected::Conflict { .. }), "{refused:?}");
    assert!(format!("{refused}").contains("not running or queued"), "{refused}");

    // One that already finished is no conflict (HC-O1): it ended before
    // the wait was set, and is reported at once.
    let done = errand(&mut s, "Done already");
    ended(&mut s.w, &done);
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [done] })));
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
    assert!(told_of(&s.w, &s.first, &[&done]), "{:?}", told(&s.w, &s.first));
}

/// P2-2 and M1: `clear` lets go of helpers no longer at work, and while one
/// it waits on still runs it stays armed: that one's end mid-turn is told.
#[test]
fn clear_lets_go_of_idle_helpers_and_stays_armed_for_one_at_work() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let live = errand(&mut s, "Still at work");
    let gone = errand(&mut s, "Settled meanwhile");
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [live, gone], "indefinite": true })));
    // Its turn stopped, it is at work no more, and still named.
    let turn = row(&s.w, &gone).turn;
    s.w.hub(Command::HubTurnEnd(TurnEnd { thread: gone.clone(), turn, how: HowEnded::Interrupted, reason: Some("stopped".into()) })).unwrap();
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![live.clone(), gone.clone()]);

    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "clear": true })));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![live.clone()]);
    assert!(!parent.helper_wait_indefinite);
    assert!(parent.helper_wait_armed, "a helper it waits on still runs");

    ended(&mut s.w, &live);
    assert!(told_of(&s.w, &s.first, &[&live]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty());

    // With nothing left at work, `clear` disarms it.
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "clear": true })));
    assert!(!row(&s.w, &s.first).helper_wait_armed);
}

/// P2-3: in a turn a helper woke while another still runs, a helper asked
/// for and ended within that turn (a synchronous subagent) tells it
/// nothing; the one still at work is told as before.
#[test]
fn a_subagent_within_an_armed_turn_tells_its_parent_nothing() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
    delivered(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).helper_wait_armed);
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A quick look", None)).unwrap());
    assert_eq!(row(&s.w, &sub).helper_of_turn, row(&s.w, &s.first).turn);
    let done = ended(&mut s.w, &sub);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    assert!(row(&s.w, &sub).helper_of_turn.is_none(), "cleared as its turn ended");

    ended(&mut s.w, &two);
    assert!(told_of(&s.w, &s.first, &[&two]));
}

/// P2-3: waiting with no end, a subagent asked for in the running turn
/// (new, or again) and ended within it tells the parent nothing.
#[test]
fn a_subagent_within_an_indefinite_turn_tells_its_parent_nothing() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "indefinite": true })));
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A quick look", None)).unwrap());
    let done = ended(&mut s.w, &sub);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));

    // Asked again in the same turn, the same.
    s.w.hub(again(&s.first, &sub, None)).unwrap();
    assert_eq!(row(&s.w, &sub).state, ThreadState::Running);
    assert_eq!(row(&s.w, &sub).helper_of_turn, row(&s.w, &s.first).turn);
    ended(&mut s.w, &sub);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
}

/// P2-3: a helper asked for in a turn that ends after it is told, at rest
/// and in the next turn alike.
#[test]
fn a_helper_that_outlives_the_turn_it_was_asked_in_is_told() {
    // At rest: it wakes the parent.
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "indefinite": true })));
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A long look", None)).unwrap());
    ended(&mut s.w, &s.first);
    let done = ended(&mut s.w, &sub);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_of(&s.w, &s.first, &[&sub]));

    // Asked again in that woken turn, it ends during the turn after.
    delivered(&mut s.w, &s.first);
    s.w.hub(again(&s.first, &sub, None)).unwrap();
    ended(&mut s.w, &s.first);
    member_wakes(&mut s);
    ended(&mut s.w, &sub);
    assert!(told_of(&s.w, &s.first, &[&sub]), "{:?}", told(&s.w, &s.first));

    // A new one, not waiting with no end: parked on it, its turn T+1.
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A long look", None)).unwrap());
    ended(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).helper_wait_armed);
    member_wakes(&mut s);
    ended(&mut s.w, &sub);
    assert!(told_of(&s.w, &s.first, &[&sub]), "{:?}", told(&s.w, &s.first));
}

/// P2-3: a subagent the parent names in `thread.wait_helpers` is told even
/// when it ends within the turn it was asked for in.
#[test]
fn a_subagent_named_to_wait_on_is_told_within_its_turn() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A named look", None)).unwrap());
    assert!(row(&s.w, &sub).helper_of_turn.is_some());
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [sub] })));
    assert!(row(&s.w, &sub).helper_of_turn.is_none());
    ended(&mut s.w, &sub);
    assert!(told_of(&s.w, &s.first, &[&sub]), "{:?}", told(&s.w, &s.first));
}

/// `wait_mode` given with a later task sets how the parent is woken.
#[test]
fn wait_mode_applies_on_a_later_task() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    ended(&mut s.w, &one);
    delivered(&mut s.w, &s.first);
    assert_eq!(row(&s.w, &s.first).helper_wait_mode, HelperWaitMode::Each);
    s.w.hub(again(&s.first, &one, Some(HelperWaitMode::All))).unwrap();
    assert_eq!(row(&s.w, &s.first).helper_wait_mode, HelperWaitMode::All);
}

/// Waiting for all, a helper that failed is told with why, beside the one
/// that finished last.
#[test]
fn waiting_for_all_a_failed_helper_is_told_with_the_rest() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    failed(&mut s.w, &one, "it crashed");
    assert!(told(&s.w, &s.first).is_empty());
    ended(&mut s.w, &two);
    let said: String = told(&s.w, &s.first).into_iter().map(|m| m.text).collect::<Vec<_>>().join("\n");
    assert!(said.contains(one.as_str()) && said.contains("failed: it crashed"), "{said}");
    assert!(said.contains(two.as_str()) && said.contains("finished"), "{said}");
}

// ------------------------------------------ Extra Round 1: re-asked helpers

/// P2-1 (each): a helper asked again in the turn it woke, whose second task
/// outlives that turn, is waited on as a new one: the parent is held from
/// settling while it runs and woken as it ends. Asked again while the
/// parent is at rest, it is parked on it at once.
#[test]
fn waiting_on_each_a_helper_asked_again_wakes_the_parent_as_it_ends() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let sub: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "A long look", None)).unwrap());
    ended(&mut s.w, &s.first);
    ended(&mut s.w, &sub);
    assert!(told_of(&s.w, &s.first, &[&sub]));
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
    delivered(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());

    // Asked again within the woken turn; the turn ends before it does.
    s.w.hub(again(&s.first, &sub, None)).unwrap();
    assert_eq!(row(&s.w, &sub).state, ThreadState::Running);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![sub.clone()], "waited on again");
    ended(&mut s.w, &s.first);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert!(parent.helper_wait_armed, "parked on it across the turn");
    assert_eq!(parent.waits_on_helpers, vec![sub.clone()], "held from settling while it runs");

    s.w.pass(MINUTE);
    let done = ended(&mut s.w, &sub);
    let resumed = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", done.events);
    assert_eq!(resumed[0].detail["from"], sub.as_str());
    assert!(told_of(&s.w, &s.first, &[&sub]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());

    // Its turn over with nothing left, it awaits nothing; asked again at
    // rest, it is parked on the helper at once.
    delivered(&mut s.w, &s.first);
    ended(&mut s.w, &s.first);
    assert!(!row(&s.w, &s.first).helper_wait_armed);
    s.w.hub(again(&s.first, &sub, None)).unwrap();
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_wait_armed, "parked on it at rest");
    assert_eq!(parent.waits_on_helpers, vec![sub.clone()]);
    let done = ended(&mut s.w, &sub);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", done.events);
}

/// P2-1 (all): waiting on two, the first's answer is kept; the parent,
/// woken by a member, asks it again and the task outlives its turn. The
/// second ending meanwhile wakes nothing; the first's new end wakes it,
/// told of both answers.
#[test]
fn waiting_for_all_a_helper_asked_again_is_waited_on_with_the_rest() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);

    member_wakes(&mut s);
    s.w.hub(again(&s.first, &one, None)).unwrap();
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_answers_pending.is_empty(), "overtaken by the new task's answer");
    assert_eq!(parent.waits_on_helpers, vec![two.clone(), one.clone()]);
    ended(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).helper_wait_armed);

    s.w.pass(MINUTE);
    let b = ended(&mut s.w, &two);
    assert!(events_of(&b.events, EventKind::ThreadResumeQueued).is_empty(), "the first still runs");
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert_eq!(parent.waits_on_helpers, vec![one.clone()]);
    assert_eq!(parent.helper_answers_pending, vec![two.clone()]);

    s.w.pass(MINUTE);
    let a = ended(&mut s.w, &one);
    let resumed = events_of(&a.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", a.events);
    assert_eq!(resumed[0].detail["remaining"], 0);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.helper_answers_pending.is_empty() && parent.waits_on_helpers.is_empty());
}

// ------------------------------- Sealed wall (Review 1 `#15164` residual)

const VAULT_TITLE: &str = "Vault ledger";

/// A thread under the open parent `s.first` (`parent_as`: its helper, or
/// one handed off from it) that the member made in a sealed project,
/// running on a place of the vault's own.
fn sealed_under(s: &mut Shop, parent_as: ParentAs) -> ThreadId {
    let compartment: CompartmentId = made(&s.w.ok(s.w.member(), command("compartment.create", json!({ "name": "Vault's", "sealed": true }))));
    let vault = s.w.project("Vault");
    s.w.ok(s.w.member(), command("project.set_compartment", json!({ "project": vault, "compartment": compartment })));
    let mut create = new_thread(Some(&vault), VAULT_TITLE);
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as });
    if parent_as != ParentAs::Helper {
        create.origin = Some(ThreadOrigin::Thread { thread: s.first.clone() });
    }
    let sealed: ThreadId = made(&s.w.ok(s.w.member(), Command::ThreadCreate(create)));
    // A place that names both sides it straddles (a place's default reach
    // is never sealed, and a straddler's every side must be covered).
    let launch = row(&s.w, &s.first).project.expect("the parent's project");
    let place = s.w.place("The vault machine", 2);
    s.w.ok(
        s.w.member(),
        Command::ReachSet(ReachSet {
            target: ReachTarget::Place { place },
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![vault.clone(), launch] }, ..Reach::nowhere() }),
            force: true,
            inherit: false,
        }),
    );
    assert_eq!(s.w.hub(wants(&sealed)).unwrap().output, Output::Started, "the premise: it runs");
    sealed
}

/// A straddler: a helper of the open parent `s.first` that the member
/// made in a sealed project ([`sealed_under`]), and named in the parent's
/// wait by the member (`args`: how, and any more of its own to wait on).
fn straddler(s: &mut Shop, args: Value) -> ThreadId {
    let sealed = sealed_under(s, ParentAs::Helper);
    let mut args = args;
    args["thread"] = json!(s.first);
    args["helpers"].as_array_mut().expect("helpers").push(json!(sealed));
    s.w.ok(s.w.member(), wait_helpers(args));
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "the premise: it is waited on");
    sealed
}

/// Nothing told to the parent names the sealed helper: not its id, nor
/// its title.
fn never_named(w: &World, parent: &ThreadId, sealed: &ThreadId) {
    for message in row(w, parent).queued {
        assert!(!message.text.contains(sealed.as_str()) && !message.text.contains(VAULT_TITLE), "{}", message.text);
    }
}

/// As each ends: the sealed helper's end is never told to its open parent
/// nor wakes it; its wait on it still ends. An open helper's end still
/// wakes it, told of that one alone.
#[test]
fn a_sealed_helper_that_ends_is_never_named_to_its_open_parent() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    s.w.pass(MINUTE);

    let a = failed(&mut s.w, &sealed, "the vault key is wrong");
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", a.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()], "its wait on it is over");
    assert!(parent.helper_wait_armed, "it still awaits its own");

    let b = ended(&mut s.w, &one);
    assert_eq!(events_of(&b.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_of(&s.w, &s.first, &[&one]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
}

/// Waiting for all: the sealed answer kept for the last is dropped from
/// what the parent is told, the open answers are not.
#[test]
fn waiting_for_all_a_sealed_answer_is_never_told_with_the_last() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    s.w.pass(MINUTE);

    ended(&mut s.w, &sealed);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![sealed.clone()], "the premise: kept for the last");
    ended(&mut s.w, &one);
    assert!(told(&s.w, &s.first).is_empty());
    let c = ended(&mut s.w, &two);
    assert_eq!(events_of(&c.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// The last it waits on, a sealed helper's end leaves its parent at rest,
/// told nothing and awaiting nothing more.
#[test]
fn a_sealed_last_helper_leaves_its_parent_at_rest_awaiting_nothing() {
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    ended(&mut s.w, &s.first);
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    assert!(row(&s.w, &s.first).helper_wait_armed, "the premise: it awaits it");

    let a = ended(&mut s.w, &sealed);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", a.events);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert!(parent.queued.is_empty(), "{:?}", parent.queued);
    assert!(parent.waits_on_helpers.is_empty());
    assert!(!parent.helper_wait_armed, "it awaits nothing more");
}

/// Under `wake_on_blocked` and `timeout_ms`: a sealed helper's block wakes
/// nothing, as no parent waiting does; the timed-out status names only the
/// open helpers still at work.
#[test]
fn a_sealed_helper_is_never_named_by_a_block_or_a_timed_out_wait() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [one], "wake_on_blocked": true, "timeout_ms": 60_000 }));

    let note = DelegationNote::Blocked { thread: sealed.clone(), why: "it raised an ask".into() };
    let blocked = s.w.hub(Command::HubDelegation(Delegation { note })).unwrap();
    assert!(matches!(blocked.output, Output::Skipped { .. }), "{:?}", blocked.output);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    // An open one's block is still told.
    let note = DelegationNote::Blocked { thread: one.clone(), why: "it raised an ask".into() };
    assert_eq!(s.w.hub(Command::HubDelegation(Delegation { note })).unwrap().output, Output::Done);
    assert!(told_of(&s.w, &s.first, &[&one]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);

    s.w.pass(61_000);
    let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let said: String = row(&s.w, &s.first).queued.into_iter().map(|m| m.text).collect::<Vec<_>>().join("\n");
    assert!(said.contains("timed out") && said.contains(one.as_str()), "{said}");
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "still waited on");
}

// ------------------------- Sealed wall (Step 3 audit `#35458`, Step 4 fixes)

/// Its pending wake set, for an hour from now: work still out.
fn wakes_later(w: &mut World, thread: &ThreadId) {
    let due = w.now + HOUR;
    w.ok(World::agent(thread), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due), event: None }));
}

/// Its pending wake is cancelled, by the member: no turn comes of it.
fn wake_cancelled(w: &mut World) {
    let wake = w.store.all::<Wake>().unwrap().into_iter().find(|wake| wake.state == WakeState::Pending).expect("a pending wake").id;
    let me = w.member();
    w.ok(me, Command::WakeCancel(OnWake { wake }));
}

/// `thread` raises a blocking ask; its id.
fn blocking_ask(w: &mut World, thread: &ThreadId) -> AskId {
    raises_ask(w, thread, true)
}

/// `thread` raises an ask, one that blocks it or not; its id.
fn raises_ask(w: &mut World, thread: &ThreadId, blocking: bool) -> AskId {
    w.ok(
        World::agent(thread),
        command(
            "ask.raise",
            json!({
                "title": "Which branch to build",
                "context": "The build can run on either branch and the choice decides which fix ships first.",
                "blocking": blocking,
                "parts": [{ "kind": "choice", "question": "Which?", "options": [
                    { "id": "a", "label": "A", "consequence": "Builds A." },
                    { "id": "b", "label": "B", "consequence": "Builds B." }
                ] }]
            }),
        ),
    );
    w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.thread.as_ref() == Some(thread) && ask.state == AskState::Open && ask.blocking == blocking).expect("its ask").id
}

/// The hub's told messages waiting in a thread's queue, joined.
fn said(w: &World, of: &ThreadId) -> String {
    told(w, of).into_iter().map(|m| m.text).collect::<Vec<_>>().join("\n")
}

/// Review 1 P1: waiting for any one, a sealed helper ending first is no
/// first to settle: the wait on the open ones, its time out and its
/// options all stand, and the first open one to end still wakes it,
/// counting only the open ones it lets go.
#[test]
fn waiting_for_any_a_sealed_helper_ending_first_strands_no_open_helper() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [], "mode": "any", "timeout_ms": 600_000, "wake_on_blocked": true }));
    s.w.pass(MINUTE);

    let a = ended(&mut s.w, &sealed);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", a.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()], "the open ones are still waited on");
    assert!(parent.helper_wait_armed);
    assert!(parent.helper_wait_until.is_some(), "its time out stands");
    assert!(parent.helper_wake_on_blocked, "its options stand");

    let b = ended(&mut s.w, &one);
    assert_eq!(events_of(&b.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", b.events);
    assert!(told_of(&s.w, &s.first, &[&one]), "{:?}", told(&s.w, &s.first));
    let text = said(&s.w, &s.first);
    assert!(text.contains("(1 other still runs, no longer waited on)"), "{text}");
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
}

/// Minor #1: waiting for any one, an open helper's end lets go of the rest
/// and counts only those the parent may be told of: a sealed one still at
/// work is no phantom count.
#[test]
fn waiting_for_any_the_others_let_go_count_no_sealed_helper() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [], "mode": "any" }));
    s.w.pass(MINUTE);

    ended(&mut s.w, &one);
    let text = said(&s.w, &s.first);
    assert!(text.contains(one.as_str()) && text.contains("(1 other still runs, no longer waited on)"), "{text}");
    never_named(&s.w, &s.first, &sealed);
}

/// Review 1 P1: naming, waiting for any one, a sealed helper that already
/// settled beside an open one still at work: the sealed one is no first to
/// settle, so the open one stays waited on, and its end wakes the parent.
#[test]
fn waiting_for_any_naming_a_settled_sealed_helper_keeps_the_open_one_joined() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = sealed_under(&mut s, ParentAs::Helper);
    s.w.pass(MINUTE);
    ended(&mut s.w, &sealed);
    let last = row(&s.w, &sealed).last_turn.expect("it ran").turn;
    assert!(!row(&s.w, &s.first).helper_turns_told.contains(&last), "the premise: its end was never told");

    let set = s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "mode": "any", "helpers": [one, sealed] })));
    assert!(events_of(&set.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", set.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()], "the open one stays joined");
    assert!(parent.helper_wait_armed);
    assert_eq!(parent.state, ThreadState::Warm);

    let b = ended(&mut s.w, &one);
    assert_eq!(events_of(&b.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", b.events);
    assert!(told_of(&s.w, &s.first, &[&one]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
}

/// Naming, under `wake_on_blocked`, a sealed helper already blocked beside
/// an open one also blocked: only the open one's block is told, and only
/// its block is kept as told.
#[test]
fn naming_an_already_blocked_sealed_helper_tells_and_keeps_no_block() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    let sealed = sealed_under(&mut s, ParentAs::Helper);
    let hidden = blocking_ask(&mut s.w, &sealed);
    let open = blocking_ask(&mut s.w, &one);

    s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "helpers": [sealed, one], "wake_on_blocked": true })));
    let text = said(&s.w, &s.first);
    assert_eq!(text.matches("is blocked").count(), 1, "{text}");
    assert!(text.contains(one.as_str()) && text.contains(open.as_str()), "{text}");
    assert!(!text.contains(hidden.as_str()), "{text}");
    never_named(&s.w, &s.first, &sealed);
    assert_eq!(row(&s.w, &s.first).helper_blocks_told, vec![format!("ask:{open}")]);
}

/// A sealed helper ending while its parent's turn runs queues nothing of
/// it; answers that waited for it as the last of all are still told.
#[test]
fn a_sealed_helper_ending_mid_turn_queues_only_the_open_answers() {
    // As each ends: nothing at all.
    let mut s = shop();
    parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    member_wakes(&mut s);
    let a = ended(&mut s.w, &sealed);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", a.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));

    // Waiting for all, the last: the open answers kept for it are told.
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    ended(&mut s.w, &one);
    ended(&mut s.w, &two);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone(), two.clone()], "the premise: kept for the last");
    member_wakes(&mut s);
    let a = ended(&mut s.w, &sealed);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "it runs: {:?}", a.events);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// Cancelling the last helper waited on tells the answers that waited for
/// it, the sealed one's left out.
#[test]
fn a_cancel_tells_the_open_answer_kept_and_never_the_sealed_one() {
    let mut s = shop();
    let launch = row(&s.w, &s.first).project.unwrap();
    let auditor = s.w.role("auditor", |role| role.at_once = Some(1));
    let busy = s.w.thread_in(&launch, &auditor, "The audit that runs");
    s.w.hub(wants(&busy)).unwrap();
    s.w.hub(wants(&s.first)).unwrap();
    ended(&mut s.w, &s.first);
    let one: ThreadId = made(&s.w.hub(helper(&s.first, &s.scouts, "The audit", Some(HelperWaitMode::All))).unwrap());
    let queued = s.w.hub(helper(&s.first, &auditor, "The second audit", None)).unwrap();
    let Output::Queued { who: Runner::Thread { thread: two }, .. } = queued.output.clone() else { panic!("{:?}", queued.output) };
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    s.w.pass(MINUTE);
    ended(&mut s.w, &sealed);
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![sealed.clone(), one.clone()], "the premise: both kept");

    let cancelled = s.w.hub(Command::QueueCancel(OnQueued { who: Runner::Thread { thread: two.clone() } })).unwrap();
    let resumed = events_of(&cancelled.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", cancelled.events);
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert!(told_of(&s.w, &s.first, &[&one]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// A sealed thread handed off from the open parent, ending a turn blocked
/// on its ask with work still out under `wake_on_blocked`, stays joined:
/// its parent is neither woken nor told, and keeps no block as told. An
/// open one, the same, is told.
#[test]
fn a_sealed_delegated_thread_still_joined_and_blocked_tells_nothing() {
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    ended(&mut s.w, &s.first);
    let sealed = sealed_under(&mut s, ParentAs::Handoff);
    s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "helpers": [sealed], "wake_on_blocked": true })));
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "the premise: it is waited on");
    blocking_ask(&mut s.w, &sealed);

    let a = ended(&mut s.w, &sealed);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", a.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.contains(&sealed), "work still out: joined");
    assert!(parent.helper_blocks_told.is_empty(), "{:?}", parent.helper_blocks_told);
    assert_eq!(parent.state, ThreadState::Warm);
    never_named(&s.w, &s.first, &sealed);
}

/// A timed-out wait: a sealed helper archived meanwhile is let go without
/// a word (at once, as any archived helper is since #35201 P2-1), the open
/// ones still at work named.
#[test]
fn a_timed_out_wait_lets_go_of_an_archived_sealed_helper_unnamed() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [], "timeout_ms": 60_000 }));
    let archived = s.w.ok(s.w.member(), command("thread.archive", json!({ "thread": sealed })));
    assert!(events_of(&archived.events, EventKind::ThreadResumeQueued).is_empty(), "its going wakes nothing");
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "let go at once");
    never_named(&s.w, &s.first, &sealed);

    s.w.pass(61_000);
    let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let text = said(&s.w, &s.first);
    assert!(!text.contains("was archived"), "{text}");
    assert!(text.contains("timed out with 2 still not settled") && text.contains(one.as_str()) && text.contains(two.as_str()), "{text}");
    never_named(&s.w, &s.first, &sealed);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![one, two], "it is let go");
}

/// A timed-out wait for any one: a sealed thread that settled quietly is
/// let go untold, and is no first to settle: the open ones stay waited on.
#[test]
fn a_timed_out_wait_for_any_a_quietly_settled_sealed_thread_ends_nothing() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = sealed_under(&mut s, ParentAs::Handoff);
    s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "mode": "any", "helpers": [sealed], "timeout_ms": 60_000 })));
    wakes_later(&mut s.w, &sealed);
    ended(&mut s.w, &sealed);
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "the premise: work still out, joined");
    wake_cancelled(&mut s.w);

    s.w.pass(61_000);
    let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let text = said(&s.w, &s.first);
    assert!(!text.contains("finished"), "{text}");
    assert!(text.contains("timed out with 2 still not settled"), "{text}");
    never_named(&s.w, &s.first, &sealed);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one, two], "the open ones still waited on");
    assert!(parent.helper_wait_armed);
}

/// A timed-out wait for all, a sealed helper still at work beside an open
/// one: the kept open answer and the status count only the open one.
#[test]
fn a_timed_out_wait_counts_no_sealed_helper_still_at_work() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    let sealed = straddler(&mut s, json!({ "helpers": [], "timeout_ms": 60_000 }));
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()], "the premise: kept for the last");

    s.w.pass(61_000);
    let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let text = said(&s.w, &s.first);
    assert!(text.contains(one.as_str()) && text.contains("finished (1 helper still running)"), "{text}");
    assert!(text.contains("timed out with 1 still not settled") && text.contains(two.as_str()), "{text}");
    assert!(!text.contains("2 helpers still running"), "{text}");
    never_named(&s.w, &s.first, &sealed);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![two, sealed], "both still waited on");
}

// ------------------------------ Started by its parent: waited on at once

/// A helper `thread.create` makes under the running parent, with its task
/// (`first_message`): it starts at once, and its parent waits on it.
fn started_errand(s: &mut Shop, title: &str) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    create.first_message = Some(format!("Do {title}"));
    let id: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    assert_eq!(row(&s.w, &id).state, ThreadState::Running, "it runs on its task at once");
    delivered(&mut s.w, &id);
    id
}

/// The parent sends its own helper a task (`thread.send`).
fn tasks(s: &mut Shop, helper: &ThreadId, text: &str) -> Applied {
    s.w.ok(World::agent(&s.first), command("thread.send", json!({ "thread": helper, "text": text })))
}

/// The bug of `itm_01MA94V0ETHEN53YDCD8T5CVR3`: a helper its parent made
/// with `first_message` finished after the parent's turn ended, and the
/// parent was never told. Now it is waited on at once, and wakes it.
#[test]
fn a_helper_started_with_its_first_message_wakes_its_parent_when_it_ends() {
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    let errand = started_errand(&mut s, "The audit");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
    assert!(parent.helper_wait_armed, "awaited while its turn still runs");
    assert_eq!(parent.helper_wait_mode, HelperWaitMode::Each, "how it waits is left as it was");
    assert!(!parent.helper_wait_indefinite && !parent.helper_wake_on_blocked && parent.helper_wait_until.is_none());
    assert!(row(&s.w, &errand).helper_of_turn.is_none(), "it runs on its own, not within the parent's turn");

    ended(&mut s.w, &s.first);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert!(parent.helper_wait_armed, "parked on it");
    assert!(told(&s.w, &s.first).is_empty());

    s.w.pass(MINUTE);
    let done = ended(&mut s.w, &errand);
    assert_eq!(events_of(&done.events, EventKind::ThreadHelperEnded).len(), 1);
    let resumed = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", done.events);
    assert_eq!(resumed[0].detail["from"], errand.as_str());
    assert_eq!(resumed[0].detail["remaining"], 0);
    assert_eq!(resumed[0].detail["started"], true);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].text.contains(errand.as_str()) && said[0].text.contains("\u{201c}The audit\u{201d}"), "{}", said[0].text);
}

/// A fast helper that ends while its parent's turn still runs is told to
/// the parent's next turn, never dropped.
#[test]
fn a_helper_started_with_its_first_message_that_ends_mid_turn_is_told_never_dropped() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let errand = started_errand(&mut s, "The quick lookup");
    s.w.pass(MINUTE);
    let done = ended(&mut s.w, &errand);
    assert_eq!(events_of(&done.events, EventKind::ThreadHelperEnded).len(), 1);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty(), "its turn runs: no resume");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1, "queued for its next turn: {:?}", parent.queued);
    assert!(said[0].text.contains(errand.as_str()), "{}", said[0].text);

    // Its turn ends with nothing left to wait on; the answer still waits.
    ended(&mut s.w, &s.first);
    assert!(!row(&s.w, &s.first).helper_wait_armed);
    assert!(told(&s.w, &s.first).iter().any(|m| m.text.contains(errand.as_str())));
}

/// Made with no task, a helper is not waited on (nothing would start it);
/// the parent's `thread.send` that starts it is when it is waited on.
#[test]
fn a_helper_made_without_a_task_is_waited_on_once_its_parent_sends_one() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "The benchmark");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty(), "not started: not waited on");
    assert!(!parent.helper_wait_armed);

    tasks(&mut s, &errand, "Run the benchmark");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
    assert!(parent.helper_wait_armed);
    s.w.hub(wants(&errand)).unwrap();
    delivered(&mut s.w, &errand);

    ended(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    let done = ended(&mut s.w, &errand);
    let resumed = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", done.events);
    assert_eq!(resumed[0].detail["from"], errand.as_str());
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Running);
    assert!(told_of(&s.w, &s.first, &[&errand]));
}

/// Re-tasked by its parent after it ended, a helper is waited on again and
/// wakes the parent again with its new answer.
#[test]
fn a_helper_its_parent_re_tasks_wakes_it_again() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let errand = started_errand(&mut s, "The audit");
    ended(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    let first = ended(&mut s.w, &errand);
    assert_eq!(events_of(&first.events, EventKind::ThreadResumeQueued).len(), 1);
    delivered(&mut s.w, &s.first);
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());

    // The woken turn hands it more.
    tasks(&mut s, &errand, "Audit the second module too");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
    assert!(parent.helper_wait_armed);
    s.w.hub(wants(&errand)).unwrap();
    delivered(&mut s.w, &errand);
    ended(&mut s.w, &s.first);
    assert!(told(&s.w, &s.first).is_empty());

    s.w.pass(MINUTE);
    let second = ended(&mut s.w, &errand);
    let resumed = events_of(&second.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", second.events);
    assert_eq!(resumed[0].detail["from"], errand.as_str());
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.waits_on_helpers.is_empty());
    assert!(told_of(&s.w, &s.first, &[&errand]));
}

/// Waiting for all of two it started, then naming them: each is waited on
/// once, and only the last wakes it, told of both. An answer that waited
/// for the other is overtaken when the parent re-tasks that helper.
#[test]
fn helpers_started_with_their_first_message_join_a_wait_for_all_once() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let one = started_errand(&mut s, "The audit");
    let two = started_errand(&mut s, "The benchmark");
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![one.clone(), two.clone()]);
    let set = s.w.ok(World::agent(&s.first), wait_helpers(json!({ "mode": "all", "helpers": [one, two] })));
    let detail = &events_of(&set.events, EventKind::ThreadHelperWaitSet)[0].detail;
    assert_eq!(detail["helpers_count"], 2, "{detail}");
    assert_eq!(detail["mode"], "all");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()]);
    assert!(parent.helper_wait_armed);
    ended(&mut s.w, &s.first);

    s.w.pass(MINUTE);
    let a = ended(&mut s.w, &one);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty(), "the other still runs");
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);

    // The parent, woken by the member, re-tasks the first: its kept
    // answer is overtaken by the new task's.
    member_wakes(&mut s);
    tasks(&mut s, &one, "Audit the second module too");
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_answers_pending.is_empty(), "overtaken by the new task's answer");
    assert_eq!(parent.waits_on_helpers, vec![two.clone(), one.clone()]);
    assert_eq!(parent.helper_wait_mode, HelperWaitMode::All, "the mode stays");
    s.w.hub(wants(&one)).unwrap();
    delivered(&mut s.w, &one);
    ended(&mut s.w, &s.first);

    s.w.pass(MINUTE);
    let b = ended(&mut s.w, &two);
    assert!(events_of(&b.events, EventKind::ThreadResumeQueued).is_empty(), "the first runs again");
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![two.clone()]);

    s.w.pass(MINUTE);
    let c = ended(&mut s.w, &one);
    let resumed = events_of(&c.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", c.events);
    assert_eq!(resumed[0].detail["remaining"], 0);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(parent.helper_answers_pending.is_empty() && parent.waits_on_helpers.is_empty());
}

/// Only the parent's own message starts the wait: the member writing to
/// its helper leaves the parent as it was.
#[test]
fn a_message_from_anyone_but_the_parent_starts_no_wait() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "The benchmark");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    s.w.ok(s.w.member(), command("thread.send", json!({ "thread": errand, "text": "Run it on the big box" })));
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty() && !parent.helper_wait_armed);
}

// -------------------- Step 4: a helper that runs on its own, and its going

/// A helper the running parent makes with `thread.create`, with its task,
/// in `role`: queued when that role has no room.
fn made_with_task(s: &mut Shop, title: &str, parent_as: ParentAs) -> ThreadId {
    let mut create = new_thread(None, title);
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as });
    create.role = Some(s.scouts.clone());
    create.first_message = Some(format!("Do {title}"));
    made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)))
}

/// Runs a thread's next turn, its queued messages handed over, if it is
/// not running already.
fn runs_on(w: &mut World, thread: &ThreadId) {
    if row(w, thread).state != ThreadState::Running {
        assert_eq!(w.hub(wants(thread)).unwrap().output, Output::Started);
    }
    for message in row(w, thread).queued {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
    }
}

fn pending_wake(w: &World, thread: &ThreadId) -> WakeId {
    w.store
        .all::<Wake>()
        .unwrap()
        .into_iter()
        .find(|wake| wake.state == WakeState::Pending && wake.target == WakeTarget::Thread { thread: thread.clone() })
        .expect("its pending wake")
        .id
}

/// P1-1: a helper its parent started that ends its turn with work still
/// out (a wake) is not done: the parent is not woken, it is still waited
/// on, and that turn is not marked told. Since R2 of
/// `itm_01MA9EFKDDQANQZVBTVP4HY2J5`, its wake let go with no turn of its
/// own settles it: the parent is woken at once, told once.
#[test]
fn a_helper_its_parent_started_that_ends_with_work_out_stays_joined_until_it_settles() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let errand = started_errand(&mut s, "The build");
    ended(&mut s.w, &s.first);
    let due = s.w.now + HOUR;
    s.w.ok(World::agent(&errand), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: errand.clone() }, due_at: Some(due), event: None }));
    s.w.pass(MINUTE);
    let first = ended(&mut s.w, &errand);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "woken while its helper still waits: {:?}", first.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()], "still joined");
    let turn = row(&s.w, &errand).last_turn.expect("it ran").turn;
    assert!(!parent.helper_turns_told.contains(&turn), "its unsettled turn is not marked told");

    // Its wake let go, it has settled with nothing left out.
    let wake = pending_wake(&s.w, &errand);
    let cancelled = s.w.ok(World::agent(&errand), Command::WakeCancel(OnWake { wake }));
    assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", cancelled.events);
    assert!(row(&s.w, &s.first).helper_turns_told.contains(&turn), "its settled turn is told");
    let said: String = told(&s.w, &s.first).into_iter().map(|m| m.text).collect();
    assert_eq!(said.matches(errand.as_str()).count(), 1, "told once: {said}");
    assert!(said.contains("finished"), "{said}");
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
}

/// P1-1: re-tasked while it runs, a helper's current turn ends with the
/// follow-up queued: it stays joined, and only the follow-up's turn wakes
/// the parent.
#[test]
fn a_helper_re_tasked_while_it_runs_wakes_its_parent_after_the_follow_up() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let errand = started_errand(&mut s, "The audit");
    tasks(&mut s, &errand, "Audit the second module too");
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()], "once");
    ended(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    let first = ended(&mut s.w, &errand);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "the follow-up waits: {:?}", first.events);
    assert!(told(&s.w, &s.first).is_empty());
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()]);

    runs_on(&mut s.w, &errand);
    s.w.pass(MINUTE);
    let second = ended(&mut s.w, &errand);
    assert_eq!(events_of(&second.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", second.events);
    assert!(told_of(&s.w, &s.first, &[&errand]));
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
}

/// P1-1: a helper that started a helper of its own stays joined while
/// that one runs; once its own wakes it and it settles, its parent is
/// woken once.
#[test]
fn a_helper_waiting_on_its_own_helper_stays_joined_until_it_settles() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let middle = started_errand(&mut s, "The survey");
    let mut create = new_thread(None, "The deep dive");
    create.parent = Some(ThreadParent { thread: middle.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    create.first_message = Some("Dig into the slow query".into());
    let deep: ThreadId = made(&s.w.ok(World::agent(&middle), Command::ThreadCreate(create)));
    assert_eq!(row(&s.w, &middle).waits_on_helpers, vec![deep.clone()]);
    runs_on(&mut s.w, &deep);
    ended(&mut s.w, &s.first);

    s.w.pass(MINUTE);
    let first = ended(&mut s.w, &middle);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "its own helper still runs: {:?}", first.events);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![middle.clone()]);

    s.w.pass(MINUTE);
    let below = ended(&mut s.w, &deep);
    let woke: Vec<&Event> = events_of(&below.events, EventKind::ThreadResumeQueued);
    assert_eq!(woke.len(), 1, "only the middle helper is woken: {:?}", below.events);
    assert_eq!(woke[0].row.id, middle.as_str());
    assert!(told(&s.w, &s.first).is_empty());

    runs_on(&mut s.w, &middle);
    s.w.pass(MINUTE);
    let settled = ended(&mut s.w, &middle);
    let woke = events_of(&settled.events, EventKind::ThreadResumeQueued);
    assert_eq!(woke.len(), 1, "{:?}", settled.events);
    assert_eq!(woke[0].row.id, s.first.as_str());
    let said: String = told(&s.w, &s.first).into_iter().map(|m| m.text).collect();
    assert_eq!(said.matches(middle.as_str()).count(), 1, "{said}");
}

/// P2-1: a helper its parent waits on that is archived, removed, or
/// stopped before its turn starts is waited on no more. Since R1/R3 of
/// `itm_01MA9EFKDDQANQZVBTVP4HY2J5`: the stopped one's task goes with its
/// turn (silently: its parent stopped it), and one archived or removed by
/// the member is told gone to the parent, which it wakes.
#[test]
fn a_helper_archived_removed_or_stopped_while_queued_is_waited_on_no_more() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let archived = started_errand(&mut s, "The audit");
    let removed = started_errand(&mut s, "The benchmark");
    let third = started_errand(&mut s, "The survey");
    // The scouts are full: the fourth waits in the queue.
    let queued = made_with_task(&mut s, "The lookup", ParentAs::Helper);
    assert_eq!(row(&s.w, &queued).state, ThreadState::Queued);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![archived.clone(), removed.clone(), third.clone(), queued.clone()]);
    ended(&mut s.w, &s.first);

    // Stopped before it starts (before a slot frees for it), by its parent.
    let stopped = s.w.ok(World::agent(&s.first), command("thread.interrupt", json!({ "thread": queued })));
    assert!(events_of(&stopped.events, EventKind::ThreadResumeQueued).is_empty(), "its parent stopped it: {:?}", stopped.events);
    assert_eq!(events_of(&stopped.events, EventKind::ThreadQueuedCancelled).len(), 1, "its task goes with its turn");
    let gone = row(&s.w, &queued);
    assert_ne!(gone.state, ThreadState::Queued);
    assert!(gone.queued.is_empty(), "nothing left for the hub to take up: {:?}", gone.queued);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![archived.clone(), removed.clone(), third.clone()], "stopped before it started");

    // Archived by the member: the parent at rest is woken, told so.
    let me = s.w.member();
    let woke = s.w.ok(me.clone(), command("thread.archive", json!({ "thread": archived })));
    assert_eq!(events_of(&woke.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", woke.events);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![removed.clone(), third.clone()], "archived");
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("\u{201c}The audit\u{201d} ({archived}) was archived; no longer waited on (2 still waited on).")), "{text}");

    // Removed by the member while the woken turn runs: told for it.
    delivered(&mut s.w, &s.first);
    s.w.ok(me, command("thread.remove", json!({ "thread": removed })));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![third.clone()], "removed");
    assert!(parent.helper_wait_armed, "it still awaits the one at work");
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("\u{201c}The benchmark\u{201d} ({removed}) was removed; no longer waited on (1 still waited on).")), "{text}");
    assert!(!text.contains(queued.as_str()), "the one its parent stopped is not told: {text}");

    // The last one's end is told to the running turn too.
    ended(&mut s.w, &third);
    assert!(told_of(&s.w, &s.first, &[&third]));
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
}

/// P2-1: a parent removed with its helpers, one answer of theirs waiting
/// for the other, is never woken by their going.
#[test]
fn removing_a_parent_waiting_for_all_wakes_nothing() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let one = started_errand(&mut s, "The audit");
    let two = started_errand(&mut s, "The benchmark");
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "mode": "all" })));
    ended(&mut s.w, &s.first);
    ended(&mut s.w, &one);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()]);

    let gone = s.w.ok(s.w.member(), command("thread.remove", json!({ "thread": s.first })));
    assert!(events_of(&gone.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", gone.events);
    for id in [&s.first, &one, &two] {
        assert!(s.w.store.find::<Thread>(id.as_str()).unwrap().is_none(), "{id} is removed");
    }
}

/// M3: a thread handed off with a first message is the parent's own no
/// more: it is not waited on.
#[test]
fn a_handoff_with_its_first_message_is_not_waited_on() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    made_with_task(&mut s, "The follow-up", ParentAs::Handoff);
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty() && !parent.helper_wait_armed, "{:?}", parent.waits_on_helpers);
}

/// M3: a task sent with `thread.send_attached` starts the wait as
/// `thread.send` does.
#[test]
fn a_task_sent_attached_starts_the_wait() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let mut create = new_thread(None, "The benchmark");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
    let attached = Command::ThreadSendAttached(pill_proto::attach::SendAttached {
        thread: errand.clone(),
        text: "Run the benchmark".into(),
        notes: Vec::new(),
        refs: Vec::new(),
        events: Vec::new(),
        steer: false,
        mentions: Vec::new(),
        attachments: Vec::new(),
        files: Vec::new(),
        stored: Vec::new(),
        promoted_files: Vec::new(),
        execution_target: None,
        draft: None,
    });
    s.w.ok(World::agent(&s.first), attached);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
    assert!(parent.helper_wait_armed);
}

/// A helper a hidden check-in starts with its task, in its project.
fn check_in_helper(w: &mut World, check_in: &ThreadId, project: &ProjectId) -> ThreadId {
    let mut create = new_thread(Some(project), "Draft the release notes");
    create.parent = Some(ThreadParent { thread: check_in.clone(), parent_as: ParentAs::Helper });
    create.role = Some(w.project_role(project, ProjectRole::Workhorse));
    create.first_message = Some("Draft the release notes".into());
    let helper: ThreadId = made(&w.ok(World::agent(check_in), Command::ThreadCreate(create)));
    assert_eq!(row(w, check_in).waits_on_helpers, vec![helper.clone()]);
    helper
}

fn check_in_completes(w: &mut World, id: &ThreadId) {
    let turn = row(w, id).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: id.clone(), turn, how: HowEnded::Completed, reason: None })).unwrap();
}

/// M3: a hidden check-in that started a helper with its task is woken by
/// its end; P2-1: one whose helper is archived mid-run is archived itself,
/// waiting on nothing.
#[test]
fn a_hidden_check_in_is_woken_by_its_helper_and_let_go_when_it_is_archived() {
    let mut w = check_ins();
    let launch = busy_project(&mut w);
    let id = check_in(&mut w, &launch);
    w.ok(w.member(), Command::ProjectSetHiveHeartbeat(ProjectSetHiveHeartbeat { project: launch.clone(), minutes: Some(0), skip_when_inactive: None }));
    run_check_in(&mut w, &id);
    let helper = check_in_helper(&mut w, &id, &launch);
    check_in_completes(&mut w, &id);
    assert_ne!(row(&w, &id).state, ThreadState::Archived, "it waits on its helper");
    runs_on(&mut w, &helper);
    w.pass(MINUTE);
    let done = ended(&mut w, &helper);
    let woke = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(woke.len(), 1, "{:?}", done.events);
    assert_eq!(woke[0].row.id, id.as_str());
    assert!(told_of(&w, &id, &[&helper]));

    // Its next helper archived mid-run lets it go.
    runs_on(&mut w, &id);
    let second = check_in_helper(&mut w, &id, &launch);
    check_in_completes(&mut w, &id);
    assert_ne!(row(&w, &id).state, ThreadState::Archived, "it waits on its helper");
    w.ok(w.member(), command("thread.archive", json!({ "thread": second })));
    let check_in = row(&w, &id);
    assert!(check_in.waits_on_helpers.is_empty(), "{:?}", check_in.waits_on_helpers);
    assert_eq!(check_in.state, ThreadState::Archived, "a done check-in waiting on nothing is archived");
    // R3: a hidden check-in is never told its helper went.
    assert!(!check_in.queued.iter().any(|m| m.text.contains("was archived")), "{:?}", check_in.queued);
}

// ------------- itm_01MA9EFKDDQANQZVBTVP4HY2J5: R1 queued stop, R2 nested, R3 gone

/// Three scouts at work under the running parent, the fourth waiting in
/// the queue for room with its task; the parent's turn ended.
fn queued_behind_three(s: &mut Shop) -> (ThreadId, ThreadId) {
    s.w.hub(wants(&s.first)).unwrap();
    let busy = started_errand(s, "The audit");
    started_errand(s, "The benchmark");
    started_errand(s, "The survey");
    let queued = made_with_task(s, "The lookup", ParentAs::Helper);
    assert_eq!(row(&s.w, &queued).state, ThreadState::Queued);
    ended(&mut s.w, &s.first);
    (busy, queued)
}

/// R1: a queued helper with its one task, stopped before it starts: the
/// task goes with the turn, its parent waits on it no more, and a slot
/// freeing later starts nothing for it.
#[test]
fn a_queued_helper_stopped_drops_its_task_and_stays_stopped() {
    let mut s = shop();
    let (busy, queued) = queued_behind_three(&mut s);
    let task = row(&s.w, &queued).queued[0].id.clone();
    let stopped = s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": queued })));
    let cancelled = events_of(&stopped.events, EventKind::ThreadQueuedCancelled);
    assert_eq!(cancelled.len(), 1, "{:?}", stopped.events);
    assert_eq!(cancelled[0].detail["message"], json!(task));
    let gone = row(&s.w, &queued);
    assert!(gone.queued.is_empty() && gone.turn.is_none() && gone.state == ThreadState::Warm, "{gone:?}");
    assert!(queue_entry(&s.w, &queued).is_none());
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&queued), "its parent waits on it no more");

    // A slot frees: nothing starts it.
    ended(&mut s.w, &busy);
    assert_ne!(row(&s.w, &queued).state, ThreadState::Running);
    assert!(row(&s.w, &queued).queued.is_empty());
}

/// R1: a queued helper with two tasks, stopped before it starts: only the
/// first goes; its parent still waits on it, and the second's turn, run
/// once there is room, is what wakes the parent.
#[test]
fn a_queued_helper_with_a_second_task_stopped_runs_the_second_and_wakes_its_parent() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    let busy = started_errand(&mut s, "The audit");
    started_errand(&mut s, "The benchmark");
    started_errand(&mut s, "The survey");
    let queued = made_with_task(&mut s, "The lookup", ParentAs::Helper);
    tasks(&mut s, &queued, "Then look up the second one");
    assert_eq!(row(&s.w, &queued).queued.len(), 2);
    ended(&mut s.w, &s.first);

    let first_task = row(&s.w, &queued).queued[0].id.clone();
    let stopped = s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": queued })));
    assert_eq!(events_of(&stopped.events, EventKind::ThreadQueuedCancelled)[0].detail["message"], json!(first_task));
    let left = row(&s.w, &queued);
    assert_eq!(left.queued.len(), 1, "the second task stays");
    assert!(left.queued[0].text.contains("second one"), "{:?}", left.queued);
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&queued), "still joined: its second task runs");

    // The hub takes the second up: it waits for room, and runs once a
    // slot frees.
    assert!(matches!(s.w.hub(wants(&queued)).unwrap().output, Output::Queued { .. }));
    ended(&mut s.w, &busy);
    assert_eq!(row(&s.w, &queued).state, ThreadState::Running, "admitted once there is room");
    delivered(&mut s.w, &queued);
    ended(&mut s.w, &queued);
    assert!(told_of(&s.w, &s.first, &[&queued]), "{}", said(&s.w, &s.first));
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&queued));
}

/// R1: a stopped turn whose head the hub put back (a failed start) or
/// folded back keeps it, for the hub's recovery to unwrap; once the hub
/// takes it out, or the parent cancels it, with nothing left to run, the
/// parent waits on it no more.
#[test]
fn a_stopped_turn_keeps_a_put_back_head_for_recovery_and_lets_go_once_it_leaves() {
    for failed in [true, false] {
        for by_hub in [true, false] {
            let mut s = shop();
            let (_, queued) = queued_behind_three(&mut s);
            let task = row(&s.w, &queued).queued[0].id.clone();
            s.w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed, ..SteerFolded::plain(queued.clone(), "What happened: it failed to start".into(), Actor::Hub, Vec::new(), None) })).unwrap();
            // Only the put-back head is left.
            s.w.ok(World::agent(&s.first), command("thread.queued_cancel", json!({ "thread": queued, "message": task })));
            let head = row(&s.w, &queued).queued[0].id.clone();
            assert!(head.starts_with(if failed { "failed-" } else { "folded-" }), "{head}");

            let stopped = s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": queued })));
            assert!(events_of(&stopped.events, EventKind::ThreadQueuedCancelled).is_empty(), "failed={failed}: the hub's own is kept");
            let kept = row(&s.w, &queued);
            assert_eq!(kept.queued.len(), 1, "failed={failed}");
            assert_eq!(kept.state, ThreadState::Warm);
            assert!(row(&s.w, &s.first).waits_on_helpers.contains(&queued), "failed={failed}: still to run");

            if by_hub {
                s.w.hub(Command::HubQueuedSent(QueuedOne { thread: queued.clone(), message: head })).unwrap();
            } else {
                s.w.ok(World::agent(&s.first), command("thread.queued_cancel", json!({ "thread": queued, "message": head })));
            }
            assert!(row(&s.w, &queued).queued.is_empty());
            assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&queued), "failed={failed} by_hub={by_hub}: nothing left to run it");
        }
    }
}

/// R2: a helper waiting on its own helper, which is stopped before it
/// starts, has nothing left out: it has settled, and its parent is woken.
#[test]
fn a_helper_whose_own_helper_is_stopped_settles_and_wakes_its_parent() {
    let mut s = shop();
    s.w.hub(wants(&s.first)).unwrap();
    // The middle helper runs in a role of its own: its turn ending frees
    // no scout's room for the one under it.
    let surveyors = s.w.role("surveyor", |role| role.at_once = Some(1));
    let mut create = new_thread(None, "The survey");
    create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
    create.role = Some(surveyors);
    create.first_message = Some("Do the survey".into());
    let middle: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
    assert_eq!(row(&s.w, &middle).state, ThreadState::Running);
    delivered(&mut s.w, &middle);
    started_errand(&mut s, "The audit");
    started_errand(&mut s, "The benchmark");
    started_errand(&mut s, "The lookup");
    let mut create = new_thread(None, "The deep dive");
    create.parent = Some(ThreadParent { thread: middle.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    create.first_message = Some("Dig into the slow query".into());
    let deep: ThreadId = made(&s.w.ok(World::agent(&middle), Command::ThreadCreate(create)));
    assert_eq!(row(&s.w, &deep).state, ThreadState::Queued, "the scouts are full");
    assert_eq!(row(&s.w, &middle).waits_on_helpers, vec![deep.clone()]);
    ended(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    let first = ended(&mut s.w, &middle);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "its own helper is still out");

    let stopped = s.w.ok(World::agent(&middle), command("thread.interrupt", json!({ "thread": deep })));
    let woke = events_of(&stopped.events, EventKind::ThreadResumeQueued);
    assert_eq!(woke.len(), 1, "{:?}", stopped.events);
    assert_eq!(woke[0].row.id, s.first.as_str());
    let text = said(&s.w, &s.first);
    assert_eq!(text.matches(middle.as_str()).count(), 1, "{text}");
    assert!(!text.contains(deep.as_str()), "{text}");
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&middle));
}

/// R3: a helper that archives itself wakes its parent, told so; one its
/// parent archives tells it nothing.
#[test]
fn a_helper_archived_by_itself_is_told_and_one_its_parent_archives_is_not() {
    let mut s = shop();
    let (_, two) = parked_on_two(&mut s, None);
    let own = s.w.ok(World::agent(&two), command("thread.archive", json!({ "thread": two })));
    assert_eq!(events_of(&own.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", own.events);
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("\u{201c}The benchmark\u{201d} ({two}) archived itself; no longer waited on (1 still waited on).")), "{text}");

    let mut s = shop();
    let (one2, _) = parked_on_two(&mut s, None);
    let by_parent = s.w.ok(World::agent(&s.first), command("thread.archive", json!({ "thread": one2 })));
    assert!(events_of(&by_parent.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", by_parent.events);
    assert!(told(&s.w, &s.first).is_empty());
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&one2));
}

/// R3: waiting for all, one archived while another is still waited on
/// wakes nothing; the last archived wakes it, told so.
#[test]
fn waiting_for_all_an_archived_helper_wakes_only_as_the_last() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    let me = s.w.member();
    let early = s.w.ok(me.clone(), command("thread.archive", json!({ "thread": one })));
    assert!(events_of(&early.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", early.events);
    assert!(told(&s.w, &s.first).is_empty());
    let last = s.w.ok(me, command("thread.archive", json!({ "thread": two })));
    assert_eq!(events_of(&last.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", last.events);
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("({two}) was archived; no longer waited on.")), "{text}");
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty() && !parent.helper_wait_armed, "{parent:?}");
}

/// R3: a sealed helper archived or removed is let go untold: its open
/// parent is neither woken nor named it.
#[test]
fn a_sealed_helper_archived_or_removed_is_never_named() {
    for remove in [false, true] {
        let mut s = shop();
        parked_on_two(&mut s, None);
        let sealed = straddler(&mut s, json!({ "helpers": [] }));
        let name = if remove { "thread.remove" } else { "thread.archive" };
        let gone = s.w.ok(s.w.member(), command(name, json!({ "thread": sealed })));
        assert!(events_of(&gone.events, EventKind::ThreadResumeQueued).is_empty(), "{name}: {:?}", gone.events);
        assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&sealed), "{name}");
        never_named(&s.w, &s.first, &sealed);
    }
}

// ------------- itm_01MA9EFKDDQANQZVBTVP4HY2J5 Step 4: P2-1, P2-2(b), M4

/// The thread's turn ended before it started, as the stop's events say.
fn stop_end<'a>(applied: &'a Applied, thread: &ThreadId) -> &'a Event {
    events_of(&applied.events, EventKind::TurnEnded).into_iter().find(|e| e.row.id == thread.as_str()).expect("its turn's end")
}

/// P2-1: a turn waiting for room for a helper's answer told to its parent
/// (`told:`), stopped: the answer stays at the head of its queue, never
/// lost, and the turn's end names it for the hub to hold.
#[test]
fn a_stopped_queued_turn_keeps_a_told_answer_at_its_head() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    // The workhorse's one room taken: the parent, woken, waits for it.
    assert_eq!(s.w.hub(wants(&s.second)).unwrap().output, Output::Started);
    ended(&mut s.w, &one);
    let waiting = row(&s.w, &s.first);
    assert_eq!(waiting.state, ThreadState::Queued);
    let head = waiting.queued[0].id.clone();
    assert!(head.starts_with("told:"), "{head}");

    let stopped = s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": s.first })));
    assert!(events_of(&stopped.events, EventKind::ThreadQueuedCancelled).is_empty(), "{:?}", stopped.events);
    assert_eq!(stop_end(&stopped, &s.first).detail["kept_notice"], json!(head));
    let after = row(&s.w, &s.first);
    assert_ne!(after.state, ThreadState::Queued);
    assert_eq!(after.queued[0].id, head, "kept");
    assert!(told_of(&s.w, &s.first, &[&one]));
}

/// P2-1 and P2-2(b): a helper whose job's end (`job-ended:`) waits for room
/// at the head of its queue, stopped: the notice stays (its end still waits
/// to be told), the turn's end names it, and its parent waits on it no
/// more: the hub holds the notice, so no turn of it comes by itself.
#[test]
fn a_stopped_helper_keeps_its_job_end_and_lets_its_parent_go() {
    let mut s = shop();
    s.w.ok(
        s.w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
    );
    s.w.hub(wants(&s.first)).unwrap();
    let build = started_errand(&mut s, "The build");
    started_errand(&mut s, "The audit");
    started_errand(&mut s, "The survey");
    let job: JobId = made(&s.w.ok(World::agent(&build), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: build.clone(), command: "make test".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false })));
    ended(&mut s.w, &s.first);
    s.w.pass(MINUTE);
    ended(&mut s.w, &build);
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&build), "its job is out: joined");
    // Its room taken by another scout.
    let lookup = made_with_task(&mut s, "The lookup", ParentAs::Helper);
    assert_eq!(row(&s.w, &lookup).state, ThreadState::Running);

    s.w.hub(Command::HubJobState(JobStateSet { job: job.clone(), state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap();
    // The hub asks a turn for what was queued: no room for it.
    assert!(matches!(s.w.hub(wants(&build)).unwrap().output, Output::Queued { .. }), "the scouts are full");
    let waiting = row(&s.w, &build);
    assert_eq!(waiting.state, ThreadState::Queued, "its job's end waits for room");
    let head = waiting.queued[0].id.clone();
    assert!(head.starts_with("job-ended:"), "{head}");
    let ended_job = s.w.store.find::<Job>(job.as_str()).unwrap().unwrap();

    let stopped = s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": build })));
    assert!(events_of(&stopped.events, EventKind::ThreadQueuedCancelled).is_empty(), "{:?}", stopped.events);
    assert_eq!(stop_end(&stopped, &build).detail["kept_notice"], json!(head));
    assert_eq!(row(&s.w, &build).queued[0].id, head, "kept");
    assert!(s.w.store.job_end_waits(&ended_job, &build).unwrap(), "its end still waits to be told");
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(&build), "its parent waits on it no more");
}

/// P2-1: a worker the hub started on an item, waiting for room with its
/// first message (`dispatch:`), stopped: that message is a task, and goes.
#[test]
fn a_stopped_queued_turn_drops_a_dispatched_task() {
    let mut w = World::new();
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The press kit");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let me = w.member();
    let update = |w: &mut World, at_once: u32| {
        w.ok(me.clone(), command("role.update", json!({ "role": workhorse, "at_once": at_once })));
    };
    update(&mut w, 2);
    let busy = w.thread_in(&project, &workhorse, "Busy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    let mut file = item_under(&outcome, "Write the press release");
    file.holder = Some(Holder::Agent { role: Some(workhorse.clone()) });
    let (item, _) = w.file(w.member(), file);
    let worker = w.item(&item).claim.expect("dispatched").thread;
    let head = row(&w, &worker).queued.first().map(|m| m.id.clone()).expect("its first message");
    assert!(head.starts_with("dispatch:"), "{head}");
    update(&mut w, 1);
    assert!(matches!(w.hub(wants(&worker)).unwrap().output, Output::Queued { .. }), "the role is full");

    let stopped = w.ok(w.member(), command("thread.interrupt", json!({ "thread": worker })));
    let dropped = events_of(&stopped.events, EventKind::ThreadQueuedCancelled);
    assert_eq!(dropped.len(), 1, "{:?}", stopped.events);
    assert_eq!(dropped[0].detail["message"], json!(head));
    assert!(stop_end(&stopped, &worker).detail.get("kept_notice").is_none());
    assert!(row(&w, &worker).queued.is_empty());
}

// ------------- itm_01MAAYBQVMADX7RQZ35X49AHTK: R1-R3 residuals

/// A Hive discussion running a Wiki review, waiting for room with its
/// prompt (`wiki-review:`), stopped: that prompt is a task the hub set, as
/// a dispatch is, and goes; it is never kept as a notice of the hub's.
#[test]
fn a_stopped_queued_turn_drops_a_wiki_review_prompt() {
    let mut w = World::new();
    // One machine with room for one thread, taken by a workhorse's turn.
    w.place("The office machine", 1);
    let project = w.project("Spring launch");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let busy = w.thread_in(&project, &workhorse, "Busy");
    assert_eq!(w.hub(wants(&busy)).unwrap().output, Output::Started);
    let review = match w.ok(w.member(), Command::WikiReviewStart(WikiReviewStart { project: Some(project.clone()), note: None })).output {
        Output::WikiReview { thread, .. } => thread,
        other => panic!("{other:?}"),
    };
    let head = row(&w, &review).queued.first().map(|m| m.id.clone()).expect("its prompt");
    assert!(head.starts_with("wiki-review:"), "{head}");
    assert!(matches!(row(&w, &review).queued[0].by, Actor::Hub), "the hub's");
    if row(&w, &review).state != ThreadState::Queued {
        let asked = w.hub(wants(&review)).unwrap().output;
        assert!(matches!(asked, Output::Queued { .. }), "the machine is full: {asked:?}");
    }
    assert_eq!(row(&w, &review).state, ThreadState::Queued);

    let stopped = w.ok(w.member(), command("thread.interrupt", json!({ "thread": review })));
    let dropped = events_of(&stopped.events, EventKind::ThreadQueuedCancelled);
    assert_eq!(dropped.len(), 1, "{:?}", stopped.events);
    assert_eq!(dropped[0].detail["message"], json!(head));
    assert!(stop_end(&stopped, &review).detail.get("kept_notice").is_none());
    assert!(row(&w, &review).queued.is_empty());
}

/// A helper's words queued again at the head of its queue by the hub, as
/// it does a let-go pickup's (a failed put-back, at the front), on `id`.
fn requeued_as(s: &mut Shop, helper: &ThreadId, id: String) -> Applied {
    let folded = Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(helper.clone(), "Then look up the second one".into(), Actor::Hub, Vec::new(), None) });
    let envelope = Envelope::new(id, Actor::Hub, folded);
    pill_record::RecordStore::apply(&mut s.w.store, &envelope, s.w.now).expect("queued again")
}

/// R2: words a stop kept, queued again under the record's own
/// `STOP_KEPT` (a durable hold keeps them from running by themselves), let
/// the parent waiting on the helper go; the same words a parked pickup's
/// expiry queued again with no hold (`expiry-kept:`) still run by
/// themselves once there is room, so the parent waits on.
#[test]
fn only_words_a_stop_kept_let_a_waiting_parent_go() {
    assert!(pill_record::STOP_KEPT.starts_with("requeue-failed:"), "a put-back of the hub's");
    for (prefix, lets_go) in [(pill_record::STOP_KEPT, true), ("requeue-failed:expiry-kept:", false)] {
        let mut s = shop();
        let (_, queued) = queued_behind_three(&mut s);
        tasks(&mut s, &queued, "Then look up the second one");
        // Stopped: its first task goes, the second waits at rest, and its
        // parent still waits on it.
        s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": queued })));
        let at_rest = row(&s.w, &queued);
        assert_eq!(at_rest.queued.len(), 1, "{prefix}: the second task stays");
        assert!(!matches!(at_rest.state, ThreadState::Running | ThreadState::Queued), "{prefix}: {at_rest:?}");
        assert!(row(&s.w, &s.first).waits_on_helpers.contains(&queued), "{prefix}: joined");

        requeued_as(&mut s, &queued, format!("{prefix}{queued}:again:7"));
        let requeued = row(&s.w, &queued);
        assert_eq!(requeued.queued.len(), 2, "{prefix}: queued again");
        assert!(requeued.queued[0].id.starts_with("failed-"), "{prefix}: at the head: {:?}", requeued.queued);
        assert_eq!(!row(&s.w, &s.first).waits_on_helpers.contains(&queued), lets_go, "{prefix}");
    }
}

/// M4: a helper archived beside a sealed one still at work: the count of
/// those still waited on leaves the sealed one out.
#[test]
fn the_count_still_waited_on_leaves_out_a_sealed_helper() {
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    assert_eq!(row(&s.w, &s.first).waits_on_helpers.len(), 3, "two open, one sealed");
    s.w.ok(s.w.member(), command("thread.archive", json!({ "thread": one })));
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("({one}) was archived; no longer waited on (1 still waited on).")), "{text}");
    never_named(&s.w, &s.first, &sealed);
}

// ------------- Sealed wall (follow-up `itm_01MA9JW4H917CDXAENY0NG44ZV`)

/// Waiting for all, a parent at rest whose last helper to end is sealed is
/// woken by the open answers that waited for it: from the last open one,
/// never from the sealed one.
#[test]
fn waiting_for_all_a_sealed_last_ender_wakes_its_parent_from_the_last_open_one() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    s.w.pass(MINUTE);
    ended(&mut s.w, &one);
    ended(&mut s.w, &two);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone(), two.clone()], "the premise: kept for the last");
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Warm, "the premise: at rest");

    let c = ended(&mut s.w, &sealed);
    let resumed = events_of(&c.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", c.events);
    assert_eq!(resumed[0].detail["from"], two.as_str(), "{:?}", resumed[0].detail);
    assert_eq!(resumed[0].detail["remaining"], 0, "{:?}", resumed[0].detail);
    assert!(resumed[0].detail.get("how").is_none(), "how the sealed one ended is never told: {:?}", resumed[0].detail);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    never_named(&s.w, &s.first, &sealed);
    assert!(row(&s.w, &s.first).helper_answers_pending.is_empty());
}

/// The one wake of `s.first` that `applied` made.
fn woken<'a>(s: &Shop, applied: &'a Applied) -> &'a Value {
    let resumed = events_of(&applied.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", applied.events);
    assert_eq!(resumed[0].row.id, s.first.as_str());
    &resumed[0].detail
}

/// Every event of a wait counts the helpers still waited on as its parent
/// may be told of them, the sealed one at work beside them left out: as the
/// wait is set, and whatever wakes the parent.
#[test]
fn no_wakes_event_counts_a_sealed_helper() {
    // The wait set, an open helper blocked already.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    let sealed = sealed_under(&mut s, ParentAs::Helper);
    blocking_ask(&mut s.w, &one);
    let set = s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "helpers": [sealed, one], "wake_on_blocked": true })));
    assert_eq!(row(&s.w, &s.first).waits_on_helpers.len(), 3, "the premise: two open, one sealed");
    assert_eq!(events_of(&set.events, EventKind::ThreadHelperWaitSet)[0].detail["helpers_count"], 2, "{:?}", set.events);
    assert_eq!((&woken(&s, &set)["blocked"], &woken(&s, &set)["remaining"]), (&json!(true), &json!(2)));

    // One archived.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    straddler(&mut s, json!({ "helpers": [] }));
    let gone = s.w.ok(s.w.member(), command("thread.archive", json!({ "thread": one })));
    assert_eq!((&woken(&s, &gone)["cancelled"], &woken(&s, &gone)["remaining"]), (&json!(one), &json!(1)));

    // One ended.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    straddler(&mut s, json!({ "helpers": [] }));
    let over = ended(&mut s.w, &one);
    assert_eq!(events_of(&over.events, EventKind::ThreadHelperEnded)[0].detail["remaining"], 1, "{:?}", over.events);
    assert_eq!((&woken(&s, &over)["how"], &woken(&s, &over)["remaining"]), (&json!("completed"), &json!(1)));

    // One failed, told at once though all are waited for.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    straddler(&mut s, json!({ "helpers": [], "wake_on_blocked": true }));
    let over = failed(&mut s.w, &one, "the build broke");
    assert_eq!(events_of(&over.events, EventKind::ThreadHelperEnded)[0].detail["remaining"], 1, "{:?}", over.events);
    assert_eq!((&woken(&s, &over)["blocked"], &woken(&s, &over)["remaining"]), (&json!(true), &json!(1)));

    // One that ended its turn blocked on an ask, still joined.
    let mut s = shop();
    let (one, _two) = parked_on_two(&mut s, None);
    straddler(&mut s, json!({ "helpers": [], "wake_on_blocked": true }));
    blocking_ask(&mut s.w, &one);
    let over = ended(&mut s.w, &one);
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(&one), "the premise: still joined");
    assert_eq!((&woken(&s, &over)["blocked"], &woken(&s, &over)["remaining"]), (&json!(true), &json!(2)));

    // The wait timed out.
    let mut s = shop();
    parked_on_two(&mut s, None);
    straddler(&mut s, json!({ "helpers": [], "timeout_ms": 60_000 }));
    let due = wait_times_out(&mut s.w, &s.first);
    assert_eq!((&woken(&s, &due)["timed_out"], &woken(&s, &due)["remaining"]), (&json!(true), &json!(2)));
}

/// Waiting for all no more, the parent is told at once of the answers kept
/// for the last: a sealed helper is counted neither among them nor, still at
/// work, among those waited on.
#[test]
fn a_wait_no_longer_for_all_never_counts_a_sealed_helper() {
    for mode in ["each", "any"] {
        for sealed_ends in [false, true] {
            let mut s = shop();
            let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
            let sealed = straddler(&mut s, json!({ "helpers": [] }));
            ended(&mut s.w, &one);
            if sealed_ends {
                ended(&mut s.w, &sealed);
            }
            let parent = row(&s.w, &s.first);
            assert_eq!((parent.helper_answers_pending.contains(&sealed), parent.waits_on_helpers.contains(&sealed)), (sealed_ends, !sealed_ends), "the premise");

            let set = s.w.ok(s.w.member(), wait_helpers(json!({ "thread": s.first, "mode": mode })));
            let said = &events_of(&set.events, EventKind::ThreadHelperWaitSet)[0].detail;
            assert_eq!((&said["helpers_count"], &said["settled_count"]), (&json!(1), &json!(1)), "{mode} {sealed_ends}: {said}");
            assert_eq!((&woken(&s, &set)["from"], &woken(&s, &set)["remaining"]), (&json!(one), &json!(1)), "{mode} {sealed_ends}");
            assert!(told_of(&s.w, &s.first, &[&one]) && !told_of(&s.w, &s.first, &[&two]), "{}", self::said(&s.w, &s.first));
            never_named(&s.w, &s.first, &sealed);
            no_event_names(&set.events, &sealed);
        }
    }
}

/// The timed-out wait as `thread`'s.
fn wait_times_out(w: &mut World, thread: &ThreadId) -> Applied {
    w.pass(61_000);
    w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: thread.clone() } })).unwrap()
}

/// M3 on `thread.remove`'s own path (`helper_cancelled`, `CancelNotice::Removed`):
/// a waited sealed helper removed is let go at once, untold (not even its
/// id) and waking nothing. Alone, the wait it armed is disarmed with no
/// time out left standing; beside an open one, the time out still stands
/// for that one alone and, when it comes, never names the sealed one. (An
/// open one removed is named: `a_helper_archived_removed_or_stopped_while_queued_is_waited_on_no_more`.)
#[test]
fn removing_a_waited_sealed_helper_lets_go_of_it_untold_and_leaves_no_time_out_of_its_own() {
    // Beside open ones still at work.
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    let sealed = straddler(&mut s, json!({ "helpers": [], "timeout_ms": 60_000 }));
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_wait_armed && parent.helper_wait_until.is_some(), "the premise: armed, with a time out: {parent:?}");
    let gone = s.w.ok(s.w.member(), command("thread.remove", json!({ "thread": sealed })));
    assert!(events_of(&gone.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", gone.events);
    assert!(s.w.store.find::<Thread>(sealed.as_str()).unwrap().is_none(), "the premise: removed");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()], "let go at once");
    assert!(parent.helper_wait_armed && parent.helper_wait_until.is_some(), "still awaiting the open ones");
    assert!(parent.queued.is_empty(), "{:?}", parent.queued);
    let due = wait_times_out(&mut s.w, &s.first);
    assert_eq!(due.output, Output::Done);
    let text = said(&s.w, &s.first);
    assert!(!text.contains("no longer exists"), "{text}");
    assert!(text.contains("timed out with 2 still not settled") && text.contains(one.as_str()) && text.contains(two.as_str()), "{text}");
    never_named(&s.w, &s.first, &sealed);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![one, two]);

    // The only one waited on: nothing told, nothing woken, the wait over.
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    ended(&mut s.w, &s.first);
    let sealed = straddler(&mut s, json!({ "helpers": [], "timeout_ms": 60_000 }));
    let parent = row(&s.w, &s.first);
    assert!(parent.helper_wait_armed && parent.helper_wait_until.is_some(), "the premise: armed, with a time out: {parent:?}");
    let gone = s.w.ok(s.w.member(), command("thread.remove", json!({ "thread": sealed })));
    assert!(events_of(&gone.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", gone.events);
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty(), "let go at once");
    assert!(!parent.helper_wait_armed, "it awaits nothing more");
    assert!(parent.helper_wait_until.is_none(), "no time out stands");
    assert!(parent.queued.is_empty(), "{:?}", parent.queued);
    assert_eq!(parent.state, ThreadState::Warm);
    let due = wait_times_out(&mut s.w, &s.first);
    assert!(matches!(due.output, Output::Skipped { .. }), "{:?}", due.output);
    assert!(events_of(&due.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", due.events);
    assert!(row(&s.w, &s.first).queued.is_empty());
}

// ------------------------------------------- a helper parked, then given up

/// Ends `thread`'s running turn for now (interrupted), as the hub does for
/// one whose message parks for its cloud sandbox: the turn.
fn parked_for_its_sandbox(w: &mut World, thread: &ThreadId) -> TurnId {
    cut_short(w, thread, "the sandbox said no hello in time")
}

/// Ends `thread`'s running turn as interrupted by the hub, for `why`: the
/// turn.
fn cut_short(w: &mut World, thread: &ThreadId, why: &str) -> TurnId {
    let turn = row(w, thread).turn.expect("a running turn");
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn.clone()), how: HowEnded::Interrupted, reason: Some(why.into()) })).unwrap();
    turn
}

fn given_up(w: &mut World, thread: &ThreadId, turn: &TurnId) -> Applied {
    w.hub(Command::HubTurnAbandoned(TurnAbandoned { thread: thread.clone(), turn: turn.clone(), reason: "its sandbox stayed away too long".into() })).unwrap()
}

fn skipped(applied: &Applied) -> bool {
    matches!(applied.output, Output::Skipped { .. })
}

/// #44807 P1-1: a helper whose turn ended for now, parked for its sandbox,
/// keeps its parent waiting, told nothing; given up past its time to live
/// (`hub.turn_abandoned`), it fails to its parent at once, with why. A
/// word for another turn, for one running, or told again changes nothing.
#[test]
fn a_helper_parked_for_its_sandbox_keeps_its_parent_until_it_is_given_up_as_failed() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    s.w.hub(wants(&one)).unwrap();
    // Running: never given up under it.
    let running = row(&s.w, &one).turn.expect("its turn");
    assert!(skipped(&given_up(&mut s.w, &one, &running)), "a running turn is never given up");
    s.w.pass(MINUTE);

    let cut = parked_for_its_sandbox(&mut s.w, &one);
    assert_eq!(cut, running);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![one.clone(), two.clone()], "still joined");
    assert!(told(&s.w, &s.first).is_empty(), "told nothing yet");
    assert_eq!(parent.state, ThreadState::Warm);

    // A word for another turn is skipped.
    let other: TurnId = IdGen::new().id(7);
    assert!(skipped(&given_up(&mut s.w, &one, &other)), "another turn");
    assert_eq!(row(&s.w, &one).last_turn.as_ref().map(|t| t.how), Some(HowEnded::Interrupted));

    s.w.pass(MINUTE);
    let a = given_up(&mut s.w, &one, &cut);
    assert_eq!(a.output, Output::Done);
    let ended = events_of(&a.events, EventKind::TurnEnded);
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].detail["how"], "failed");
    assert_eq!(ended[0].detail["turn"], cut.as_str());
    let over = events_of(&a.events, EventKind::ThreadHelperEnded);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].detail["how"], "failed");
    assert_eq!(events_of(&a.events, EventKind::ThreadResumeQueued).len(), 1, "its parent is woken");
    let last = row(&s.w, &one).last_turn.expect("its last turn");
    assert_eq!((last.turn.clone(), last.how, last.reason.as_deref()), (cut.clone(), HowEnded::Failed, Some("its sandbox stayed away too long")));
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![two]);
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1);
    assert!(said[0].text.contains(&format!("({one}) failed: its sandbox stayed away too long")), "{}", said[0].text);

    // Told again: already failed, nothing more.
    let again = given_up(&mut s.w, &one, &cut);
    assert!(skipped(&again), "already failed");
    assert!(again.events.is_empty(), "{:?}", again.events);
}

/// Waiting for all: a helper parked for its sandbox holds the others'
/// answers back as any still running does; given up, it is the last, and
/// the parent is woken told of every answer.
#[test]
fn waiting_for_all_a_parked_helper_given_up_lets_the_answers_go() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, Some(HelperWaitMode::All));
    s.w.hub(wants(&one)).unwrap();
    s.w.pass(MINUTE);
    let cut = parked_for_its_sandbox(&mut s.w, &one);
    let b = ended(&mut s.w, &two);
    assert!(events_of(&b.events, EventKind::ThreadResumeQueued).is_empty(), "the parked one is still waited on");
    assert!(told(&s.w, &s.first).is_empty());
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![one.clone()]);

    let a = given_up(&mut s.w, &one, &cut);
    assert_eq!(a.output, Output::Done);
    let resumed = events_of(&a.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["remaining"], 0);
    let said = told(&s.w, &s.first);
    assert_eq!(said.len(), 1);
    assert!(said[0].text.contains(one.as_str()) && said[0].text.contains(two.as_str()), "{}", said[0].text);
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty());
}

/// Given up is only ever a turn ended for now of a thread at rest: one
/// that completed, a thread waiting in the queue (a message come since the
/// hub read it), or one archived since, is skipped.
#[test]
fn only_a_turn_ended_for_now_of_a_thread_at_rest_is_given_up() {
    let mut s = shop();
    let (one, two) = parked_on_two(&mut s, None);
    s.w.hub(wants(&one)).unwrap();
    let done = row(&s.w, &one).turn.expect("its turn");
    ended(&mut s.w, &one);
    assert!(skipped(&given_up(&mut s.w, &one, &done)), "completed");
    assert_eq!(row(&s.w, &one).last_turn.map(|t| t.how), Some(HowEnded::Completed));

    s.w.hub(wants(&two)).unwrap();
    let cut = parked_for_its_sandbox(&mut s.w, &two);
    s.w.ok(s.w.member(), Command::ThreadArchive(OnThread { thread: two.clone() }));
    assert!(skipped(&given_up(&mut s.w, &two, &cut)), "archived");
    assert_eq!(row(&s.w, &two).last_turn.map(|t| t.how), Some(HowEnded::Interrupted));
    // An empty reason is refused.
    let refused = s.w.hub(Command::HubTurnAbandoned(TurnAbandoned { thread: two.clone(), turn: cut, reason: "  ".into() }));
    assert!(refused.is_err(), "{refused:?}");

    // Waiting in the queue: the login fix's turn ends for now, the signup
    // fix takes the one workhorse slot, and the login fix asking again
    // waits for it.
    let mut q = shop();
    q.w.hub(wants(&q.first)).unwrap();
    let first = q.first.clone();
    let waiting = parked_for_its_sandbox(&mut q.w, &first);
    assert_eq!(q.w.hub(wants(&q.second)).unwrap().output, Output::Started);
    q.w.hub(wants(&first)).unwrap();
    assert_eq!(row(&q.w, &first).state, ThreadState::Queued, "the premise: waits in the queue");
    let queued = given_up(&mut q.w, &first, &waiting);
    assert!(skipped(&queued) && events_of(&queued.events, EventKind::TurnEnded).is_empty(), "queued: {queued:?}");
    assert_eq!(row(&q.w, &first).last_turn.map(|t| t.how), Some(HowEnded::Interrupted));
}

// ------------------- A non-blocking ask left open (`itm_01MAZTME6EE1HXPD197DFJADJ4`)

fn ask_open(w: &World, ask: &AskId) -> bool {
    w.store.find::<Ask>(ask.as_str()).unwrap().unwrap().state == AskState::Open
}

/// The turn a helper last ended.
fn last_turn(w: &World, helper: &ThreadId) -> TurnId {
    row(w, helper).last_turn.expect("it ran").turn
}

/// The parent runs, hands work to a helper for each of `titles`, waits on
/// them as `args` says and ends its turn, parked on them.
fn parked_on_errands<const N: usize>(s: &mut Shop, titles: [&str; N], args: Value) -> [ThreadId; N] {
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    let errands = titles.map(|title| started_errand(s, title));
    s.w.ok(World::agent(&s.first), wait_helpers(args));
    ended(&mut s.w, &s.first);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert_eq!(parent.waits_on_helpers, errands.to_vec(), "the premise: parked on them");
    s.w.pass(MINUTE);
    errands
}

/// Its turn ended, `helper` was told to its parent as finished: waited on
/// no more, its turn marked told, the parent woken by it, once.
fn told_finished(s: &Shop, applied: &Applied, helper: &ThreadId) {
    let resumed = events_of(&applied.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", applied.events);
    assert_eq!(resumed[0].row.id, s.first.as_str());
    assert_eq!(resumed[0].detail["from"], helper.as_str());
    assert_eq!(resumed[0].detail["how"], "completed");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Running);
    assert!(!parent.waits_on_helpers.contains(helper), "{:?}", parent.waits_on_helpers);
    assert!(parent.helper_turns_told.contains(&last_turn(&s.w, helper)));
    let text = said(&s.w, &s.first);
    assert_eq!(text.matches(helper.as_str()).count(), 1, "told once: {text}");
    assert!(text.contains("finished") && !text.contains("is blocked"), "{text}");
}

/// The bug: a helper that raised a non-blocking ask and ended its turn was
/// never told of, its parent waiting until the ask was answered. It has
/// settled: waiting on each, its end wakes the parent at once.
#[test]
fn a_helper_that_ends_with_a_non_blocking_ask_open_wakes_its_parent() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
    let ask = raises_ask(&mut s.w, &errand, false);
    let done = ended(&mut s.w, &errand);
    told_finished(&s, &done, &errand);
    assert!(ask_open(&s.w, &ask), "the ask still waits for its answer");
}

/// Waiting for all, the last to end with a non-blocking ask open lets the
/// answer kept for it go: both are told together.
#[test]
fn waiting_for_all_a_last_helper_with_a_non_blocking_ask_open_tells_every_answer() {
    let mut s = shop();
    let [one, two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
    let first = ended(&mut s.w, &one);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", first.events);
    assert_eq!(row(&s.w, &s.first).helper_answers_pending, vec![one.clone()], "the premise: kept for the last");

    let ask = raises_ask(&mut s.w, &two, false);
    s.w.pass(MINUTE);
    let last = ended(&mut s.w, &two);
    told_finished(&s, &last, &two);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert!(parent.waits_on_helpers.is_empty() && parent.helper_answers_pending.is_empty());
    assert!(ask_open(&s.w, &ask));
}

/// Waiting for all, one that ends first with a non-blocking ask open is an
/// answer kept for the last, as any is.
#[test]
fn waiting_for_all_a_first_helper_with_a_non_blocking_ask_open_is_kept_for_the_last() {
    let mut s = shop();
    let [one, two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
    raises_ask(&mut s.w, &one, false);
    let first = ended(&mut s.w, &one);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", first.events);
    let parent = row(&s.w, &s.first);
    assert_eq!((parent.waits_on_helpers, parent.helper_answers_pending), (vec![two.clone()], vec![one.clone()]));

    s.w.pass(MINUTE);
    let last = ended(&mut s.w, &two);
    told_finished(&s, &last, &two);
    assert!(told_of(&s.w, &s.first, &[&one, &two]), "{:?}", told(&s.w, &s.first));
}

/// Waiting for any one, the first to end with a non-blocking ask open is
/// the first to settle: it ends the wait on the rest.
#[test]
fn waiting_for_any_a_helper_with_a_non_blocking_ask_open_is_the_first_to_settle() {
    let mut s = shop();
    let [one, _two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "any" }));
    raises_ask(&mut s.w, &one, false);
    let done = ended(&mut s.w, &one);
    told_finished(&s, &done, &one);
    assert!(row(&s.w, &s.first).waits_on_helpers.is_empty(), "the wait is over");
    let text = said(&s.w, &s.first);
    assert!(text.contains("(1 other still runs, no longer waited on)"), "{text}");
}

/// A blocking ask still keeps its helper waited on: under
/// `wake_on_blocked` the parent is woken once, as blocked, and the helper
/// settles once the ask is withdrawn.
#[test]
fn a_helper_that_ends_with_a_blocking_ask_open_stays_joined_until_it_is_withdrawn() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each", "wake_on_blocked": true }));
    // Beside a non-blocking one, raised first: only the blocking one bears.
    let open = raises_ask(&mut s.w, &errand, false);
    let ask = blocking_ask(&mut s.w, &errand);
    let done = ended(&mut s.w, &errand);
    let resumed = events_of(&done.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", done.events);
    assert_eq!(resumed[0].detail["blocked"], true);
    assert!(events_of(&done.events, EventKind::ThreadHelperEnded).is_empty(), "{:?}", done.events);
    let text = said(&s.w, &s.first);
    assert!(text.contains("is blocked") && text.contains(ask.as_str()) && !text.contains(open.as_str()) && !text.contains("finished"), "{text}");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()], "still joined");
    assert!(!parent.helper_turns_told.contains(&last_turn(&s.w, &errand)));
    assert_eq!(parent.helper_blocks_told, vec![format!("ask:{ask}")]);

    // The parent takes that and rests again; the ask goes.
    delivered(&mut s.w, &s.first);
    ended(&mut s.w, &s.first);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()]);
    let gone = s.w.ok(World::agent(&errand), command("ask.withdraw", json!({ "ask": ask })));
    told_finished(&s, &gone, &errand);
    assert!(ask_open(&s.w, &open));
}

/// Answered, a blocking ask runs its helper again, and that turn's end is
/// the one told.
#[test]
fn a_helper_blocked_on_its_ask_is_told_after_the_turn_its_answer_starts() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
    let ask = blocking_ask(&mut s.w, &errand);
    let first = ended(&mut s.w, &errand);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", first.events);

    let answered = answers_ask(&mut s.w, &ask);
    assert!(events_of(&answered.events, EventKind::ThreadResumeQueued).iter().all(|e| e.row.id != s.first.as_str()), "{:?}", answered.events);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()], "joined until it has acted on it");
    runs_on(&mut s.w, &errand);
    s.w.pass(MINUTE);
    let second = ended(&mut s.w, &errand);
    told_finished(&s, &second, &errand);
}

/// The ask [`raises_ask`] raised is answered by whom it is for: its
/// project's Hive, or the member.
fn answers_ask(w: &mut World, ask: &AskId) -> Applied {
    let raised = w.store.find::<Ask>(ask.as_str()).unwrap().unwrap();
    let part = raised.parts[0].id.clone();
    let by = raised.for_hive.as_ref().map_or_else(|| w.member(), World::agent);
    w.ok(by, command("ask.answer", json!({ "ask": ask, "part": part, "value": { "kind": "chosen", "options": ["a"] }, "through": "web" })))
}

/// A pending wake beside the non-blocking ask still keeps the helper
/// waited on; the wake cancelled, it settles though the ask is open.
#[test]
fn a_non_blocking_ask_beside_a_pending_wake_settles_once_the_wake_goes() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The build"], json!({ "mode": "each" }));
    let ask = raises_ask(&mut s.w, &errand, false);
    wakes_later(&mut s.w, &errand);
    let first = ended(&mut s.w, &errand);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "its wake is to come: {:?}", first.events);
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![errand.clone()], "still joined");
    assert!(!parent.helper_turns_told.contains(&last_turn(&s.w, &errand)));

    let wake = pending_wake(&s.w, &errand);
    let cancelled = s.w.ok(World::agent(&errand), Command::WakeCancel(OnWake { wake }));
    told_finished(&s, &cancelled, &errand);
    assert!(ask_open(&s.w, &ask));
}

/// Named in a wait after it ended with a non-blocking ask open, a helper is
/// reported at once and never joined; one with a blocking ask is joined.
#[test]
fn naming_a_helper_done_with_a_non_blocking_ask_open_reports_it_at_once() {
    for blocking in [false, true] {
        let mut s = shop();
        assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
        // Set to work by the member, not its parent: no one waits on it.
        let mut create = new_thread(None, "The audit");
        create.parent = Some(ThreadParent { thread: s.first.clone(), parent_as: ParentAs::Helper });
        create.role = Some(s.scouts.clone());
        let errand: ThreadId = made(&s.w.ok(World::agent(&s.first), Command::ThreadCreate(create)));
        let me = s.w.member();
        s.w.ok(me, command("thread.send", json!({ "thread": errand, "text": "Audit it" })));
        runs_on(&mut s.w, &errand);
        assert!(row(&s.w, &s.first).waits_on_helpers.is_empty(), "the premise: not waited on");
        raises_ask(&mut s.w, &errand, blocking);
        ended(&mut s.w, &errand);
        assert!(told(&s.w, &s.first).is_empty());

        s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [errand] })));
        let parent = row(&s.w, &s.first);
        let text = said(&s.w, &s.first);
        if blocking {
            assert_eq!(parent.waits_on_helpers, vec![errand.clone()]);
            assert!(text.is_empty(), "{text}");
        } else {
            assert!(parent.waits_on_helpers.is_empty(), "never joined: {:?}", parent.waits_on_helpers);
            assert!(parent.helper_turns_told.contains(&last_turn(&s.w, &errand)));
            assert!(text.contains(errand.as_str()) && text.contains("finished"), "{text}");
        }
    }
}

/// The answer to a non-blocking ask, come after its helper settled, runs
/// the helper again; its parent, which waits on it no more, is not woken a
/// second time.
#[test]
fn an_answer_after_the_helper_settled_wakes_it_and_never_its_parent_again() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
    let ask = raises_ask(&mut s.w, &errand, false);
    let done = ended(&mut s.w, &errand);
    told_finished(&s, &done, &errand);
    delivered(&mut s.w, &s.first);
    ended(&mut s.w, &s.first);
    assert!(!row(&s.w, &s.first).helper_wait_indefinite, "the premise");

    answers_ask(&mut s.w, &ask);
    let helper = row(&s.w, &errand);
    assert!(helper.queued.iter().any(|m| m.text.contains("Which branch to build")), "told its answer: {:?}", helper.queued);
    runs_on(&mut s.w, &errand);
    s.w.pass(MINUTE);
    let again = ended(&mut s.w, &errand);
    assert!(events_of(&again.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", again.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    assert_eq!(row(&s.w, &s.first).state, ThreadState::Warm);
}

/// The ask of `thread`'s own harness, mid-turn: the hub raises it for the
/// thread, never marked blocking.
fn harness_asks(w: &mut World, thread: &ThreadId) -> AskId {
    hub_asks(w, thread, json!({ "kind": "text", "question": "It wants to run `make clean`. Allow it?" }))
}

/// The hub asks before `thread` uses a file on another machine, as its
/// files tools do: the call waits on it for [`ask::HOST_FILE_WAIT_MS`].
fn host_file_asks(w: &mut World, thread: &ThreadId) -> AskId {
    let part = json!({ "id": ask::HOST_FILE_PART, "kind": "approve", "action": "Read /srv/notes.txt on the office machine", "does": "It reads all of it.", "where": "The office machine", "undo": "This once" });
    hub_asks(w, thread, part)
}

fn hub_asks(w: &mut World, thread: &ThreadId, part: Value) -> AskId {
    let raised = w.hub(command("ask.raise", json!({ "thread": thread, "title": "Approve command", "blocking": false, "parts": [part] }))).unwrap();
    let Output::Raised { ask } = raised.output else { panic!("no ask was raised: {:?}", raised.output) };
    assert!(!ask.blocking && ask.state == AskState::Open && ask.from == AskFrom::Harness, "the premise: {ask:?}");
    assert_eq!(ask.turn, row(w, thread).turn, "the premise: raised in the turn it runs, if any");
    ask.id
}

/// Set under `wake_on_blocked` on a helper whose turn already stands still
/// on its harness's ask, the wait tells of it at once, and once: set again,
/// it tells nothing more. An ask the helper raised that does not block it
/// is never told.
#[test]
fn a_wait_set_on_a_helper_its_harness_holds_up_tells_of_that_ask_once() {
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    let errand = started_errand(&mut s, "The audit");
    let open = raises_ask(&mut s.w, &errand, false);
    let wait = || wait_helpers(json!({ "helpers": [errand], "wake_on_blocked": true }));
    s.w.ok(World::agent(&s.first), wait());
    assert!(told(&s.w, &s.first).is_empty(), "an ask that blocks nothing: {:?}", told(&s.w, &s.first));

    let asked = harness_asks(&mut s.w, &errand);
    for _ in 0..2 {
        s.w.ok(World::agent(&s.first), wait());
        let text = said(&s.w, &s.first);
        assert_eq!(text.matches("is blocked").count(), 1, "told once: {text}");
        assert!(text.contains(asked.as_str()) && !text.contains(open.as_str()), "{text}");
        let parent = row(&s.w, &s.first);
        assert_eq!(parent.helper_blocks_told, vec![format!("ask:{asked}")]);
        assert_eq!(parent.waits_on_helpers, vec![errand.clone()], "still waited on");
    }
}

/// The folder of a record kept on disk, removed with its test.
struct Folder(std::path::PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A helper at rest with nothing out but a non-blocking ask, still joined
/// because nothing told the record its other work went (its wake is gone
/// behind the record's back), as one joined before such an ask stopped
/// counting is: the wait's time out reports it finished and lets it go,
/// its ask left open, and the parent waits on the other alone.
#[test]
fn a_timed_out_wait_lets_go_of_a_helper_with_only_a_non_blocking_ask_open() {
    let folder = Folder(std::env::temp_dir().join(format!("pill-helper-wait-timed-out-ask-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("record.db");
    let mut s = shop_in(World::with(SqliteStore::open(&path).unwrap()));
    let [errand, slow] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all", "timeout_ms": 60_000 }));
    let ask = raises_ask(&mut s.w, &errand, false);
    wakes_later(&mut s.w, &errand);
    ended(&mut s.w, &errand);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let gone = conn.execute("UPDATE r_wake SET state = 'cancelled', body = json_set(body, '$.state', 'cancelled') WHERE state = 'pending'", []).unwrap();
    drop(conn);
    assert_eq!(gone, 1, "the premise: its wake went");
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone(), slow.clone()], "the premise: still joined");

    let due = wait_times_out(&mut s.w, &s.first);
    assert_eq!(due.output, Output::Done);
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("\u{201c}The audit\u{201d} ({errand}) finished")), "{text}");
    assert!(text.contains("timed out with 1 still not settled") && text.contains(slow.as_str()), "{text}");
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.waits_on_helpers, vec![slow.clone()], "waits on the other alone");
    assert!(parent.helper_turns_told.contains(&last_turn(&s.w, &errand)));
    assert!(ask_open(&s.w, &ask), "the ask still waits for its answer");
}

// ------------------- What an open ask says of its helper (`itm_01MB00HAM5JJ998AY5M7TD66E0`)

/// The line of a helper that settled names the asks it left open: none, one,
/// a few, and past five the first five and how many more. A failed one's
/// line names them too.
#[test]
fn a_settled_helpers_line_names_the_asks_it_left_open() {
    for (asks, fails) in [(0, false), (1, false), (2, false), (5, false), (6, false), (1, true)] {
        let mut s = shop();
        let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
        let mut open: Vec<AskId> = Vec::new();
        for _ in 0..asks {
            open.push(made(&s.w.ok(World::agent(&errand), asks_in_words(open.len()))));
            s.w.pass(1);
        }
        open.sort();
        if fails {
            failed(&mut s.w, &errand, "It broke");
        } else {
            ended(&mut s.w, &errand);
        }
        let ids: Vec<&str> = open.iter().map(AskId::as_str).collect();
        let want = match asks {
            0 => String::new(),
            1 => format!(" It still has an open ask ({}).", ids[0]),
            2 | 5 => format!(" It still has {asks} open asks ({}).", ids.join(", ")),
            _ => format!(" It still has 6 open asks ({}, +1 more).", ids[..5].join(", ")),
        };
        let text = said(&s.w, &s.first);
        let line = if fails { "failed: It broke. Check its thread and decide how to proceed." } else { "finished. Its answer is in its thread: go on with it." };
        assert!(text.ends_with(&format!("{line}{want}")), "{asks} open: {text}");
        assert_eq!(text.contains("It still has"), asks > 0, "{text}");
    }
}

/// The hub withdraws what its harness asked just after the turn ends, so
/// the line never names that ask; one for a machine's files stays open, and
/// is named.
#[test]
fn a_settled_helpers_line_leaves_out_what_its_harness_asked() {
    for fails in [false, true] {
        let mut s = shop();
        let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
        let prompt = harness_asks(&mut s.w, &errand);
        s.w.pass(1);
        let file = host_file_asks(&mut s.w, &errand);
        if fails {
            failed(&mut s.w, &errand, "It broke");
        } else {
            ended(&mut s.w, &errand);
        }
        assert!(ask_open(&s.w, &prompt) && ask_open(&s.w, &file), "the premise: neither withdrawn yet");
        let text = said(&s.w, &s.first);
        assert!(text.ends_with(&format!(" It still has an open ask ({file}).")) && !text.contains(prompt.as_str()), "{text}");
    }
}

/// An ask that blocks nothing, its words told apart by `n`.
fn asks_in_words(n: usize) -> Command {
    command(
        "ask.raise",
        json!({
            "title": format!("What to call part {n}"),
            "context": format!("Part {n} of the audit needs a name before it is published to the team."),
            "blocking": false,
            "parts": [{ "kind": "text", "question": format!("What is part {n} called?") }]
        }),
    )
}

/// A helper's turn ends with a wake to come and two asks of its harness
/// open, the first told already: the turn that waited on them is over (the
/// hub withdraws them next), so the second is no block to wake its parent.
#[test]
fn a_harness_ask_left_by_an_ended_turn_wakes_no_parent_as_a_block() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each", "wake_on_blocked": true }));
    let first = harness_asks(&mut s.w, &errand);
    let why = format!("it raised an ask ({first})");
    let note = DelegationNote::Blocked { thread: errand.clone(), why };
    assert_eq!(s.w.hub(Command::HubDelegation(Delegation { note })).unwrap().output, Output::Done);
    assert!(said(&s.w, &s.first).contains(first.as_str()), "the premise: told of the first");
    delivered(&mut s.w, &s.first);
    ended(&mut s.w, &s.first);

    let second = harness_asks(&mut s.w, &errand);
    wakes_later(&mut s.w, &errand);
    let over = ended(&mut s.w, &errand);
    assert!(ask_open(&s.w, &first) && ask_open(&s.w, &second), "the premise: neither withdrawn yet");
    assert!(events_of(&over.events, EventKind::ThreadResumeQueued).is_empty(), "{:?}", over.events);
    assert!(told(&s.w, &s.first).is_empty(), "{:?}", told(&s.w, &s.first));
    let parent = row(&s.w, &s.first);
    assert_eq!(parent.state, ThreadState::Warm);
    assert_eq!(parent.waits_on_helpers, vec![errand], "still joined: its wake is to come");
    assert_eq!(parent.helper_blocks_told, vec![format!("ask:{first}")]);
}

/// A call that asks to use a machine's files waits so long for its answer
/// and goes on without it: until then the ask holds its helper up, for a
/// wait set on it and a wait that times out alike; from then on, still open,
/// it does for neither.
#[test]
fn a_host_file_ask_holds_a_helper_up_only_while_its_call_waits() {
    for (waited, holds) in [(ask::HOST_FILE_WAIT_MS - 1, true), (ask::HOST_FILE_WAIT_MS, false)] {
        let mut s = shop();
        assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
        let errand = started_errand(&mut s, "The audit");
        let asked = host_file_asks(&mut s.w, &errand);
        s.w.pass(waited);
        s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [errand], "wake_on_blocked": true })));
        let text = said(&s.w, &s.first);
        assert_eq!(text.contains("is blocked") && text.contains(asked.as_str()), holds, "after {waited} ms: {text}");
        assert_eq!(text.is_empty(), !holds, "after {waited} ms: {text}");
        assert!(ask_open(&s.w, &asked));

        let status = timed_out_beside(waited, host_file_asks);
        assert_eq!(status.contains(" is running, blocked on an ask."), holds, "after {waited} ms: {status}");
        assert_eq!(status.contains(" is running."), !holds, "after {waited} ms: {status}");
    }
}

/// What a parent is told as its wait on a running helper times out, `waited`
/// ms after the helper's ask was raised by `asks`.
fn timed_out_beside(waited: i64, asks: impl FnOnce(&mut World, &ThreadId) -> AskId) -> String {
    let mut s = shop();
    assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
    let errand = started_errand(&mut s, "The audit");
    s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [errand], "timeout_ms": 60_000 })));
    s.w.pass(60_000 - waited);
    let asked = asks(&mut s.w, &errand);
    s.w.pass(waited);
    let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    assert!(ask_open(&s.w, &asked));
    let text = said(&s.w, &s.first);
    assert!(text.contains("timed out with 1 still not settled") && text.contains(errand.as_str()), "{text}");
    text
}

/// A wait that times out says a running helper is blocked while its harness
/// waits on an ask, however long, but not for an ask it raised that blocks
/// nothing. The harness's ask still keeps it from no turn: only a blocking
/// one does.
#[test]
fn a_timed_out_wait_says_a_helper_its_harness_holds_up_is_blocked() {
    let held = timed_out_beside(50_000, harness_asks);
    assert!(held.contains(" is running, blocked on an ask."), "{held}");
    let open = timed_out_beside(50_000, |w, errand| raises_ask(w, errand, false));
    assert!(open.contains(" is running.") && !open.contains("blocked on an ask"), "{open}");

    for blocking in [false, true] {
        let mut s = shop();
        let [errand] = parked_on_errands(&mut s, ["The audit"], json!({ "mode": "each" }));
        let asked = if blocking { blocking_ask(&mut s.w, &errand) } else { harness_asks(&mut s.w, &errand) };
        ended(&mut s.w, &errand);
        let me = s.w.member();
        s.w.ok(me, command("thread.send", json!({ "thread": errand, "text": "Go on" })));
        assert!(ask_open(&s.w, &asked), "the premise");
        let wanted = s.w.hub(wants(&errand)).unwrap().output;
        let runs = row(&s.w, &errand).state == ThreadState::Running;
        assert_eq!(runs, !blocking, "blocking {blocking}: {wanted:?}");
    }
}

/// Its harness asks between turns too, for work it holds in the background
/// (an agent of its own, say): while it holds that work the ask holds its
/// helper up, for a wait set on it, told once, and a wait that times out
/// alike. With that work gone it does for neither.
#[test]
fn a_harness_ask_raised_between_turns_holds_a_helper_up_while_it_holds_work() {
    for holds in [true, false] {
        let mut s = shop();
        assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
        let errand = started_errand(&mut s, "The audit");
        holds_work(&mut s.w, &errand, true);
        if !holds {
            // Still waited on once that work is gone.
            wakes_later(&mut s.w, &errand);
        }
        ended(&mut s.w, &errand);
        let asked = harness_asks(&mut s.w, &errand);
        assert_eq!(s.w.store.find::<Ask>(asked.as_str()).unwrap().unwrap().turn, None, "the premise: raised in no turn");
        if !holds {
            holds_work(&mut s.w, &errand, false);
        }
        let helper = row(&s.w, &errand);
        assert_eq!((helper.state, helper.turn, helper.holds_work), (ThreadState::Warm, None, holds), "the premise: at rest");
        assert!(told(&s.w, &s.first).is_empty(), "the premise: {:?}", told(&s.w, &s.first));

        for _ in 0..2 {
            s.w.ok(World::agent(&s.first), wait_helpers(json!({ "helpers": [errand], "wake_on_blocked": true, "timeout_ms": 60_000 })));
            let text = said(&s.w, &s.first);
            assert_eq!(text.matches("is blocked").count(), usize::from(holds), "told once, or never: {text}");
            assert_eq!(text.contains(asked.as_str()), holds, "{text}");
            assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()], "still waited on");
        }

        assert_eq!(wait_times_out(&mut s.w, &s.first).output, Output::Done);
        assert!(ask_open(&s.w, &asked));
        let text = said(&s.w, &s.first);
        assert_eq!(text.contains(" is warm, blocked on an ask."), holds, "{text}");
        assert_eq!(text.contains(" is warm."), !holds, "{text}");
    }
}

/// The hub says whether `thread`'s harness holds background work.
fn holds_work(w: &mut World, thread: &ThreadId, holds: bool) {
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: holds, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
}

/// An ask left open by a turn that is over holds up no later one: neither
/// its harness's, nor one for a machine's files raised a moment ago. One
/// raised in the turn that runs does.
#[test]
fn an_ask_of_an_earlier_turn_holds_up_no_later_one() {
    for asks in [harness_asks, host_file_asks] {
        let mut s = shop();
        assert_eq!(s.w.hub(wants(&s.first)).unwrap().output, Output::Started);
        let errand = started_errand(&mut s, "The audit");
        let stale = asks(&mut s.w, &errand);
        ended(&mut s.w, &errand);
        tasks(&mut s, &errand, "Audit the second module too");
        s.w.hub(wants(&errand)).unwrap();
        delivered(&mut s.w, &errand);
        let helper = row(&s.w, &errand);
        assert_eq!(helper.state, ThreadState::Running, "the premise: its second turn runs");
        let raised_in = s.w.store.find::<Ask>(stale.as_str()).unwrap().unwrap().turn;
        assert_eq!(raised_in, Some(last_turn(&s.w, &errand)), "the premise: raised in its first");
        assert_ne!(raised_in, helper.turn);

        let wait = || wait_helpers(json!({ "helpers": [errand], "wake_on_blocked": true, "timeout_ms": 5_000 }));
        s.w.ok(World::agent(&s.first), wait());
        let text = said(&s.w, &s.first);
        assert!(!text.contains("is blocked"), "{text}");
        assert!(row(&s.w, &s.first).helper_blocks_told.is_empty());

        s.w.pass(5_000);
        let due = s.w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: s.first.clone() } })).unwrap();
        assert_eq!(due.output, Output::Done);
        assert!(ask_open(&s.w, &stale), "the premise: still open");
        let text = said(&s.w, &s.first);
        assert!(text.contains(" is running.") && !text.contains("blocked on an ask"), "{text}");

        let fresh = harness_asks(&mut s.w, &errand);
        s.w.ok(World::agent(&s.first), wait());
        let text = said(&s.w, &s.first);
        assert_eq!(text.matches("is blocked").count(), 1, "{text}");
        assert_eq!(row(&s.w, &s.first).helper_blocks_told, vec![format!("ask:{fresh}")]);
    }
}

// ------------- Waits nothing will end (`itm_01MB11G3QSRHDE66V19T4YWX62`)

/// A shop whose record is on disk, so a test can leave in it what a build
/// before this one, or an end no event told, would have.
struct Kept {
    s: Shop,
    path: std::path::PathBuf,
    _folder: Folder,
}

fn kept(name: &str) -> Kept {
    let folder = Folder(std::env::temp_dir().join(format!("pill-helper-wait-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    std::fs::create_dir_all(&folder.0).unwrap();
    let path = folder.0.join("record.db");
    Kept { s: shop_in(World::with(SqliteStore::open(&path).unwrap())), path, _folder: folder }
}

impl Kept {
    /// One row changed behind the record's back.
    fn raw(&self, sql: &str, params: &[&str]) {
        let conn = rusqlite::Connection::open(&self.path).unwrap();
        assert_eq!(conn.execute(sql, rusqlite::params_from_iter(params)).unwrap(), 1, "the premise: {sql}");
    }

    fn set(&self, thread: &ThreadId, key: &str, value: Value) {
        self.raw(&format!("UPDATE r_thread SET body = json_set(body, '$.{key}', json(?1)) WHERE id = ?2"), &[&value.to_string(), thread.as_str()]);
    }

    /// `helper`'s turn ends and it has settled, its parent not told: what it
    /// still waited on went with no word of it, as an ask that does not block
    /// it stopped holding it as the hub was updated.
    fn settles_untold(&mut self, helper: &ThreadId) {
        wakes_later(&mut self.s.w, helper);
        ended(&mut self.s.w, helper);
        self.raw("UPDATE r_wake SET state = 'cancelled', body = json_set(body, '$.state', 'cancelled') WHERE state = 'pending' AND target_id = ?1", &[helper.as_str()]);
        assert!(row(&self.s.w, &self.s.first).waits_on_helpers.contains(helper), "the premise: still joined");
    }

    /// `helper` went, its parent not let go of it.
    fn goes_untold(&self, helper: &ThreadId, how: Went) {
        match how {
            Went::Archived => self.raw("UPDATE r_thread SET state = 'archived', body = json_set(body, '$.state', 'archived') WHERE id = ?1", &[helper.as_str()]),
            Went::Removed => self.raw("UPDATE r_thread SET gone = 1 WHERE id = ?1", &[helper.as_str()]),
            Went::Purged => self.raw("DELETE FROM r_thread WHERE id = ?1", &[helper.as_str()]),
        }
    }

    /// The hub's next tick, a second on.
    fn tick(&mut self) -> Vec<Event> {
        self.s.w.pass(1_000);
        self.s.w.tick()
    }

    /// A tick more changes nothing of the parent's and tells it nothing.
    fn settled_for_good(&mut self) {
        let before = row(&self.s.w, &self.s.first);
        let events = self.tick();
        assert!(events_of(&events, EventKind::ThreadResumeQueued).is_empty() && events_of(&events, EventKind::ThreadHelperEnded).is_empty(), "{events:?}");
        assert_eq!(row(&self.s.w, &self.s.first), before);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Went {
    Archived,
    Removed,
    Purged,
}

/// No event says a word of the sealed helper but those of its own row.
fn no_event_names(events: &[Event], sealed: &ThreadId) {
    assert!(!events.iter().any(|e| e.detail.to_string().contains(sealed.as_str())), "{events:?}");
}

/// Its wait over, with no trace of it.
fn waits_on_nothing(w: &World, parent: &ThreadId) {
    let parent = row(w, parent);
    assert!(parent.waits_on_helpers.is_empty() && parent.helper_answers_pending.is_empty() && parent.helper_answers_pending_directed.is_empty(), "{parent:?}");
    assert!(!parent.helper_wait_armed && !parent.helper_wake_on_blocked && parent.helper_wait_until.is_none(), "{parent:?}");
}

/// A parent left waiting for all, by a record from before a non-blocking ask
/// stopped holding its helper: the first tick tells it of every answer in one
/// wake, and a routine that skips while its last turn's work is open, which
/// skipped every slot over that wait, runs in the same tick. Nothing is told
/// or woken again.
#[test]
fn a_tick_lets_go_of_a_wait_a_record_kept_from_before() {
    let mut k = kept("from-before");
    let project = row(&k.s.w, &k.s.first).project.expect("its project");
    // A project's routine sends its turns to a discussion with its Hive.
    let first = k.s.w.discussion(&project, "The build");
    k.s.first = first.clone();
    let me = k.s.w.member();
    let routine: RoutineId = made(&k.s.w.ok(
        me,
        command(
            "routine.create",
            json!({
                "scope": { "kind": "project", "project": project },
                "name": "Look over the build",
                "when": { "kind": "every", "interval": 600_000 },
                "does": { "kind": "turn", "text": "Look over the build.", "to": { "kind": "thread", "thread": first } },
                "settings": { "ends": { "kind": "never" }, "skip_if_open": true },
            }),
        ),
    ));
    let next = |w: &World| w.store.find::<Routine>(routine.as_str()).unwrap().unwrap().next_at.expect("a next slot");
    k.s.w.now = next(&k.s.w);
    k.s.w.tick();
    runs_on(&mut k.s.w, &first);
    let one = started_errand(&mut k.s, "The audit");
    let two = started_errand(&mut k.s, "The benchmark");
    k.s.w.ok(World::agent(&first), wait_helpers(json!({ "mode": "all", "wake_on_blocked": true, "timeout_ms": 6 * HOUR })));
    ended(&mut k.s.w, &first);
    ended(&mut k.s.w, &one);
    let ask = raises_ask(&mut k.s.w, &two, false);
    k.settles_untold(&two);
    let parent = row(&k.s.w, &first);
    assert_eq!((&parent.waits_on_helpers, &parent.helper_answers_pending), (&vec![two.clone()], &vec![one.clone()]), "the premise");
    assert!(parent.state == ThreadState::Warm && parent.helper_wait_armed && parent.turn_routine.as_ref() == Some(&routine), "the premise: {parent:?}");

    k.s.w.now = next(&k.s.w);
    let events = k.s.w.tick();
    let resumed = events_of(&events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{events:?}");
    assert_eq!((resumed[0].row.id.as_str(), &resumed[0].detail["remaining"]), (first.as_str(), &json!(0)));
    assert!(told_of(&k.s.w, &first, &[&one, &two]), "{:?}", told(&k.s.w, &first));
    let text = said(&k.s.w, &first);
    for helper in [&one, &two] {
        assert_eq!(text.matches(helper.as_str()).count(), 1, "told once: {text}");
        assert!(row(&k.s.w, &first).helper_turns_told.contains(&last_turn(&k.s.w, helper)));
    }
    waits_on_nothing(&k.s.w, &first);
    assert!(ask_open(&k.s.w, &ask), "the ask still waits for its answer");
    assert_eq!(events_of(&events, EventKind::RunStarted).len(), 1, "its routine's slot is skipped no more: {events:?}");
    k.settled_for_good();
}

/// One told of already is let go untold: alone, its parent is not woken;
/// beside an answer that waited for it, that answer alone is told.
#[test]
fn a_tick_lets_go_of_a_helper_told_already_without_telling_it_again() {
    for beside in [false, true] {
        let mut k = kept(&format!("told-already-{beside}"));
        let first = k.s.first.clone();
        let [one, two] = parked_on_errands(&mut k.s, ["The audit", "The benchmark"], json!({ "mode": "all", "timeout_ms": HOUR }));
        ended(&mut k.s.w, &one);
        k.settles_untold(&two);
        k.set(&first, "helper_turns_told", json!([last_turn(&k.s.w, &one), last_turn(&k.s.w, &two)]));
        if !beside {
            k.set(&first, "helper_answers_pending", json!([]));
        }
        let events = k.tick();
        assert_eq!(events_of(&events, EventKind::ThreadResumeQueued).len(), usize::from(beside), "{events:?}");
        let text = said(&k.s.w, &first);
        assert!(!text.contains(two.as_str()), "told already: {text}");
        assert_eq!(text.matches(one.as_str()).count(), usize::from(beside), "{text}");
        waits_on_nothing(&k.s.w, &first);
        k.settled_for_good();
    }
}

/// A parent whose own turn ends rests on no helper settled already: it is
/// told as that turn ends, with no tick between. A turn cut short for now
/// leaves its waits be.
#[test]
fn a_turns_end_lets_go_of_a_helper_settled_already() {
    let mut k = kept("turns-end");
    let first = k.s.first.clone();
    let [one, two] = parked_on_errands(&mut k.s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
    ended(&mut k.s.w, &one);
    k.settles_untold(&two);
    member_wakes(&mut k.s);
    parked_for_its_sandbox(&mut k.s.w, &first);
    assert_eq!(row(&k.s.w, &first).waits_on_helpers, vec![two.clone()], "cut short, it goes on");
    assert_eq!(k.s.w.hub(wants(&first)).unwrap().output, Output::Started);

    let over = ended(&mut k.s.w, &first);
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", over.events);
    assert!(told_of(&k.s.w, &first, &[&one, &two]), "{:?}", told(&k.s.w, &first));
    assert_eq!(row(&k.s.w, &first).state, ThreadState::Running, "woken by them");
    waits_on_nothing(&k.s.w, &first);
    k.settled_for_good();
}

/// A helper that itself waited on what will never wake it settles as it is
/// let go of that, and its own parent hears of it.
#[test]
fn a_helper_let_go_of_a_stale_wait_settles_to_its_own_parent() {
    let mut k = kept("nested");
    let first = k.s.first.clone();
    let [middle] = parked_on_errands(&mut k.s, ["The survey"], json!({ "mode": "each" }));
    k.settles_untold(&middle);
    k.set(&middle, "waits_on_helpers", json!(["thr_01JD0000000000000000000077"]));
    k.set(&middle, "helper_wait_armed", json!(true));
    let mut resumed = 0;
    for _ in 0..2 {
        resumed += events_of(&k.tick(), EventKind::ThreadResumeQueued).len();
    }
    assert_eq!(resumed, 1, "its parent alone is woken, once");
    assert!(told_of(&k.s.w, &first, &[&middle]), "{:?}", told(&k.s.w, &first));
    waits_on_nothing(&k.s.w, &middle);
    waits_on_nothing(&k.s.w, &first);
}

/// What keeps a helper at rest from having settled, set while its turn runs.
type StillOut = fn(&mut Shop, &ThreadId);

/// A helper with anything still to run it stays waited on, whatever the
/// ticks: its parent is told nothing.
#[test]
fn a_tick_never_lets_go_of_a_helper_still_to_run() {
    let cases: [(&str, StillOut); 11] = [
        ("its turn runs", |_, _| {}),
        ("a task queued", |s, t| {
            tasks(s, t, "Then the second module");
            ended(&mut s.w, t);
        }),
        ("a blocking ask", |s, t| {
            blocking_ask(&mut s.w, t);
            ended(&mut s.w, t);
        }),
        ("a pending wake", |s, t| {
            wakes_later(&mut s.w, t);
            ended(&mut s.w, t);
        }),
        ("a job", |s, t| {
            s.w.ok(
                s.w.member(),
                Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
            );
            s.w.ok(World::agent(t), Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: t.clone(), command: "make test".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None, if_allowed: false }));
            ended(&mut s.w, t);
        }),
        ("work held in the background", |s, t| {
            holds_work(&mut s.w, t, true);
            ended(&mut s.w, t);
        }),
        ("a board watch", |s, t| {
            let project = row(&s.w, t).project;
            s.w.ok(World::agent(t), command("board.watch", json!({ "project": project })));
            ended(&mut s.w, t);
        }),
        ("a board schedule", |s, t| {
            let project = row(&s.w, t).project;
            s.w.ok(World::agent(t), command("board.schedule", json!({ "project": project, "body": "Check the verdict", "in": 600, "wake_only": true })));
            ended(&mut s.w, t);
        }),
        ("a wake on the item it is at work on", |s, t| {
            let project = row(&s.w, t).project.expect("its project");
            let outcome = s.w.outcome(&project, "The release");
            let (item, _) = s.w.file(s.w.member(), item_under(&outcome, "Write the notes"));
            s.w.claim(t, &item, 6 * HOUR).unwrap();
            let due = s.w.now + HOUR;
            s.w.ok(World::agent(t), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Item { item }, due_at: Some(due), event: None }));
            ended(&mut s.w, t);
        }),
        ("a helper of its own", |s, t| {
            let mut create = new_thread(None, "The deep dive");
            create.parent = Some(ThreadParent { thread: t.clone(), parent_as: ParentAs::Helper });
            create.role = Some(s.scouts.clone());
            create.first_message = Some("Dig into the slow query".into());
            let deep: ThreadId = made(&s.w.ok(World::agent(t), Command::ThreadCreate(create)));
            runs_on(&mut s.w, &deep);
            ended(&mut s.w, t);
        }),
        ("a turn cut short for now", |s, t| {
            parked_for_its_sandbox(&mut s.w, t);
        }),
    ];
    for (what, still_out) in cases {
        let mut s = shop();
        let [errand] = parked_on_errands(&mut s, ["The build"], json!({ "mode": "each" }));
        still_out(&mut s, &errand);
        for _ in 0..3 {
            s.w.pass(1_000);
            let events = s.w.tick();
            assert!(!events_of(&events, EventKind::ThreadHelperEnded).iter().any(|e| e.row.id == errand.as_str()), "{what}: {events:?}");
            assert!(!events_of(&events, EventKind::ThreadResumeQueued).iter().any(|e| e.row.id == s.first.as_str()), "{what}: {events:?}");
        }
        let parent = row(&s.w, &s.first);
        assert_eq!(parent.waits_on_helpers, vec![errand.clone()], "{what}");
        assert!(parent.helper_wait_armed && parent.queued.is_empty(), "{what}: {parent:?}");
    }

    // Waiting for room, never run yet.
    let mut s = shop();
    let (_, queued) = queued_behind_three(&mut s);
    let before = row(&s.w, &s.first).waits_on_helpers;
    s.w.pass(1_000);
    s.w.tick();
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, before);
    assert_eq!(row(&s.w, &queued).state, ThreadState::Queued);
}

/// A helper parked for its sandbox is at rest, its last turn ended for now:
/// ticks leave it waited on, and it is told failed once it is given up.
#[test]
fn a_helper_parked_for_its_sandbox_outlasts_ticks_until_it_is_given_up() {
    let mut s = shop();
    let [errand] = parked_on_errands(&mut s, ["The build"], json!({ "mode": "each" }));
    let cut = parked_for_its_sandbox(&mut s.w, &errand);
    for _ in 0..3 {
        s.w.pass(MINUTE);
        s.w.tick();
    }
    let a = given_up(&mut s.w, &errand, &cut);
    assert_eq!(events_of(&a.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", a.events);
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("({errand}) failed: its sandbox stayed away too long")), "{text}");
}

/// A helper that never ran is waited on while it holds a live claim the hub
/// starts it on; the claim lapsed, nothing will start it, and its parent
/// is let go of it with nothing told.
#[test]
fn a_tick_lets_go_of_a_helper_that_never_ran_once_its_claim_lapses() {
    let mut s = shop();
    let first = s.first.clone();
    s.w.hub(wants(&first)).unwrap();
    let (writer, item) = claims_and_never_runs(&mut s, &first);
    ended(&mut s.w, &first);
    s.w.pass(1_000);
    s.w.tick();
    assert_eq!(row(&s.w, &first).waits_on_helpers, vec![writer.clone()], "its claim is live");

    let events = claim_lapses(&mut s.w, &item);
    assert!(!events_of(&events, EventKind::ThreadResumeQueued).iter().any(|e| e.row.id == first.as_str()), "{events:?}");
    waits_on_nothing(&s.w, &first);
    assert!(!said(&s.w, &first).contains(writer.as_str()));
}

/// A helper of `parent`, whose turn runs, that holds a claim, never ran and
/// is waited on: it, and the item it claims.
fn claims_and_never_runs(s: &mut Shop, parent: &ThreadId) -> (ThreadId, ItemId) {
    let project = row(&s.w, parent).project.expect("its project");
    let outcome = s.w.outcome(&project, "The release");
    let (item, _) = s.w.file(s.w.member(), item_under(&outcome, "Write the notes"));
    let mut create = new_thread(None, "The writer");
    create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
    create.role = Some(s.scouts.clone());
    create.claim_item = Some(item.clone());
    let writer: ThreadId = made(&s.w.ok(World::agent(parent), Command::ThreadCreate(create)));
    s.w.ok(World::agent(parent), wait_helpers(json!({ "helpers": [writer] })));
    let never = row(&s.w, &writer);
    assert!(never.last_turn.is_none() && never.turn.is_none() && never.queued.is_empty(), "the premise: never ran: {never:?}");
    assert_eq!(row(&s.w, parent).waits_on_helpers, vec![writer.clone()], "the premise: waited on");
    (writer, item)
}

/// The claim on `item` lapses: the tick that finds it so, and the next.
fn claim_lapses(w: &mut World, item: &ItemId) -> Vec<Event> {
    w.now = w.item(item).claim.expect("its claim").lease_until + 1;
    let mut events = w.tick();
    w.pass(1_000);
    events.extend(w.tick());
    events
}

/// One that never ran and claims an item that waits on another first is
/// still to run: the hub starts it once that is over. It is waited on while
/// its claim is live, and let go of with nothing told once that lapsed.
#[test]
fn a_tick_keeps_a_helper_that_never_ran_while_its_claimed_item_waits() {
    let mut s = shop();
    let first = s.first.clone();
    s.w.hub(wants(&first)).unwrap();
    let (writer, item) = claims_and_never_runs(&mut s, &first);
    ended(&mut s.w, &first);
    let outcome = s.w.item(&item).outcome.expect("its outcome");
    let (step, _) = s.w.file(s.w.member(), item_under(&outcome, "Agree the wording"));
    s.w.ok(s.w.member(), Command::ItemWait(ItemWait { item: item.clone(), on: vec![waits_on_item(&step)], replace: false }));
    let claimed = s.w.item(&item);
    assert!(claimed.open_waits().next().is_some() && claimed.claim.is_some_and(|claim| claim.thread == writer), "the premise: claimed, and waiting");
    for _ in 0..3 {
        s.w.pass(1_000);
        s.w.tick();
        assert_eq!(row(&s.w, &first).waits_on_helpers, vec![writer.clone()], "its claim is live");
    }

    let events = claim_lapses(&mut s.w, &item);
    assert!(!events_of(&events, EventKind::ThreadResumeQueued).iter().any(|e| e.row.id == first.as_str()), "{events:?}");
    waits_on_nothing(&s.w, &first);
    assert!(!said(&s.w, &first).contains(writer.as_str()));
}

/// A helper parked for its sandbox that is let go of its own last wait has
/// not finished: its parent is told nothing of it, until it is given up, as
/// failed.
#[test]
fn a_parked_helper_let_go_of_its_own_wait_is_not_told_as_finished() {
    let mut s = shop();
    let first = s.first.clone();
    let [middle] = parked_on_errands(&mut s, ["The survey"], json!({ "mode": "each" }));
    let (_, item) = claims_and_never_runs(&mut s, &middle);
    let cut = parked_for_its_sandbox(&mut s.w, &middle);

    let events = claim_lapses(&mut s.w, &item);
    waits_on_nothing(&s.w, &middle);
    assert!(events_of(&events, EventKind::ThreadHelperEnded).is_empty() && events_of(&events, EventKind::ThreadResumeQueued).is_empty(), "{events:?}");
    let parent = row(&s.w, &first);
    assert_eq!(parent.waits_on_helpers, vec![middle.clone()], "it is still to go on");
    assert!(parent.helper_wait_armed && parent.queued.is_empty(), "{parent:?}");

    let a = given_up(&mut s.w, &middle, &cut);
    assert_eq!(events_of(&a.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", a.events);
    let text = said(&s.w, &first);
    assert!(text.contains(&format!("({middle}) failed: its sandbox stayed away too long")) && !text.contains("finished"), "{text}");
    waits_on_nothing(&s.w, &first);
}

/// `thread`'s running turn is stopped by the member, and ends so.
fn stopped(w: &mut World, thread: &ThreadId) -> Applied {
    w.ok(w.member(), command("thread.interrupt", json!({ "thread": thread })));
    let turn = row(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Interrupted, reason: Some("stopped".into()) })).unwrap()
}

/// `helper`, let go of its own last wait, is still to go on: `events` tell
/// of no end of it, and its parent waits on it, told nothing of it, until it
/// is given up, as failed.
fn still_waited_on_until_given_up(s: &mut Shop, helper: &ThreadId, cut: &TurnId, events: &[Event]) {
    waits_on_nothing(&s.w, helper);
    assert!(events_of(events, EventKind::ThreadHelperEnded).is_empty(), "{events:?}");
    assert!(row(&s.w, &s.first).waits_on_helpers.contains(helper), "it is still to go on");
    assert!(!told_of(&s.w, &s.first, &[helper]), "{}", said(&s.w, &s.first));
    given_up(&mut s.w, helper, cut);
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("({helper}) failed: its sandbox stayed away too long")), "{text}");
    assert!(!row(&s.w, &s.first).waits_on_helpers.contains(helper));
}

/// `helper`, let go of its own last wait or work with nothing to carry it
/// on, was told of at once in `events`: its parent is woken, once, by a line
/// that says it was stopped, never that it finished.
fn told_as_stopped(s: &Shop, helper: &ThreadId, events: &[Event]) {
    let resumed = events_of(events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{events:?}");
    assert_eq!((resumed[0].row.id.as_str(), &resumed[0].detail["from"], &resumed[0].detail["how"]), (s.first.as_str(), &json!(helper), &json!("interrupted")));
    let text = said(&s.w, &s.first);
    assert!(text.contains(&format!("({helper}) was stopped")) && !text.contains("finished"), "{text}");
    waits_on_nothing(&s.w, &s.first);
}

/// A helper stopped as it ran is not to go on: let go of its own last wait,
/// its parent is told at once that it was stopped.
#[test]
fn a_stopped_helper_let_go_of_its_own_wait_is_told_as_stopped() {
    let mut s = shop();
    let [middle] = parked_on_errands(&mut s, ["The survey"], json!({ "mode": "each" }));
    let (writer, item) = claims_and_never_runs(&mut s, &middle);
    stopped(&mut s.w, &middle);
    assert_eq!(row(&s.w, &middle).waits_on_helpers, vec![writer], "the premise: its own helper still out");
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![middle.clone()], "the premise: waited on");

    let events = claim_lapses(&mut s.w, &item);
    told_as_stopped(&s, &middle, &events);
}

/// A stop of an earlier turn, running or before it started, says nothing of
/// the last: a helper that ran again since and is parked for its sandbox is
/// still to go on.
#[test]
fn a_helper_stopped_once_then_parked_is_still_waited_on() {
    // Stopped as it ran.
    let mut s = shop();
    let [middle] = parked_on_errands(&mut s, ["The survey"], json!({ "mode": "each" }));
    stopped(&mut s.w, &middle);
    tasks(&mut s, &middle, "Survey the second module instead");
    runs_on(&mut s.w, &middle);
    let (_, item) = claims_and_never_runs(&mut s, &middle);
    let cut = parked_for_its_sandbox(&mut s.w, &middle);
    let events = claim_lapses(&mut s.w, &item);
    still_waited_on_until_given_up(&mut s, &middle, &cut, &events);

    // Stopped before it started.
    let mut s = shop();
    let (busy, queued) = queued_behind_three(&mut s);
    tasks(&mut s, &queued, "Then look up the second one");
    s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": queued })));
    assert!(row(&s.w, &queued).last_turn.is_none(), "the premise: it never ran");
    ended(&mut s.w, &busy);
    runs_on(&mut s.w, &queued);
    let (_, item) = claims_and_never_runs(&mut s, &queued);
    let cut = parked_for_its_sandbox(&mut s.w, &queued);
    let events = claim_lapses(&mut s.w, &item);
    still_waited_on_until_given_up(&mut s, &queued, &cut, &events);
}

/// A helper of `s.first`, running, that claims an item of its own: it, and
/// the item.
fn worker(s: &mut Shop) -> (ThreadId, ItemId) {
    let [worker] = parked_on_errands(s, ["The survey"], json!({ "mode": "each" }));
    let project = row(&s.w, &worker).project.expect("its project");
    let outcome = s.w.outcome(&project, "The survey's findings");
    let (own, _) = s.w.file(s.w.member(), item_under(&outcome, "Write them up"));
    s.w.claim(&worker, &own, 6 * HOUR).unwrap();
    (worker, own)
}

/// The claim on `item` is let go, for good.
fn claim_released(s: &mut Shop, item: &ItemId) {
    s.w.ok(s.w.member(), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
    assert!(s.w.item(item).claim.is_none(), "the premise: its claim is over");
}

/// A worker parked for its sandbox whose claim is over since is taken up no
/// more: let go of its own last wait, its parent is told at once.
#[test]
fn a_parked_worker_whose_last_claim_is_over_lets_its_parent_go() {
    let mut s = shop();
    let (worker, own) = worker(&mut s);
    let (_, item) = claims_and_never_runs(&mut s, &worker);
    parked_for_its_sandbox(&mut s.w, &worker);
    s.w.pass(MINUTE);
    claim_released(&mut s, &own);
    assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![worker.clone()], "the premise: its own helper still out");

    let events = claim_lapses(&mut s.w, &item);
    told_as_stopped(&s, &worker, &events);
}

/// A worker parked for its sandbox goes on while it holds a claim, and when
/// its claim was over before that turn was cut: the turn ran on without it.
#[test]
fn a_worker_parked_after_its_claim_was_over_is_still_waited_on() {
    for over_before in [true, false] {
        let mut s = shop();
        let (worker, own) = worker(&mut s);
        let (_, item) = claims_and_never_runs(&mut s, &worker);
        if over_before {
            claim_released(&mut s, &own);
        }
        s.w.pass(MINUTE);
        let cut = parked_for_its_sandbox(&mut s.w, &worker);
        let events = claim_lapses(&mut s.w, &item);
        assert_eq!(s.w.item(&own).claim.is_some(), !over_before, "the premise: held all along, or over before");
        still_waited_on_until_given_up(&mut s, &worker, &cut, &events);
    }
}

/// What keeps a helper at rest waited on ends with no turn of it.
type Clears = fn(&mut World, &ThreadId) -> Applied;

/// Work of its own a helper leaves out as its turn ends, and how it is over
/// with no turn of it.
fn background_work() -> [(&'static str, StillOut, Clears); 5] {
    [
        (
            "work held in the background",
            |s, t| holds_work(&mut s.w, t, true),
            |w, t| w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap(),
        ),
        (
            "a wake",
            |s, t| wakes_later(&mut s.w, t),
            |w, t| {
                let wake = pending_wake(w, t);
                w.ok(w.member(), Command::WakeCancel(OnWake { wake }))
            },
        ),
        (
            "a blocking ask",
            |s, t| {
                blocking_ask(&mut s.w, t);
            },
            |w, t| {
                let ask = w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.thread.as_ref() == Some(t) && ask.state == AskState::Open).expect("its ask").id;
                w.ok(World::agent(t), command("ask.withdraw", json!({ "ask": ask })))
            },
        ),
        (
            "a board watch",
            |s, t| {
                let project = row(&s.w, t).project;
                s.w.ok(World::agent(t), command("board.watch", json!({ "project": project })));
            },
            |w, t| {
                let watch = w.store.all::<BoardWatch>().unwrap().into_iter().find(|watch| watch.thread == *t).expect("its watch").id;
                w.ok(World::agent(t), command("board.unwatch", json!({ "watch": watch })))
            },
        ),
        (
            "a board schedule",
            |s, t| {
                let project = row(&s.w, t).project;
                s.w.ok(World::agent(t), command("board.schedule", json!({ "project": project, "body": "Check the verdict", "in": 600, "wake_only": true })));
            },
            |w, t| {
                let schedule = w.store.all::<BoardSchedule>().unwrap().into_iter().find(|row| row.by == *t).expect("its schedule").id;
                w.ok(World::agent(t), command("board.schedule_cancel", json!({ "schedule": schedule })))
            },
        ),
    ]
}

/// The record can't tell a helper the hub parked from one whose turn was
/// lost, and the hub carries on no lost one: with its work in the background
/// over, either lets its parent go at once, told it was stopped. Told early
/// of a parked one, the parent is never left waiting for good on a lost one.
#[test]
fn a_helper_cut_short_lets_its_parent_go_once_its_background_work_is_over() {
    for (what, still_out, clears) in background_work() {
        for why in ["the sandbox said no hello in time", "its node went away"] {
            let mut s = shop();
            let [errand] = parked_on_errands(&mut s, ["The build"], json!({ "mode": "each" }));
            still_out(&mut s, &errand);
            cut_short(&mut s.w, &errand, why);
            assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![errand.clone()], "{what}: the premise: waited on");

            let over = clears(&mut s.w, &errand);
            told_as_stopped(&s, &errand, &over.events);
        }
    }
}

/// A worker fenced off, its claim over before its turn was cut for it, is
/// carried on by nothing: with its work in the background over, its parent
/// is let go at once.
#[test]
fn a_worker_fenced_after_its_claim_was_over_lets_its_parent_go_once_its_background_work_is_over() {
    for (what, still_out, clears) in background_work() {
        let mut s = shop();
        let (worker, own) = worker(&mut s);
        still_out(&mut s, &worker);
        claim_released(&mut s, &own);
        s.w.pass(MINUTE);
        cut_short(&mut s.w, &worker, "its work was settled while it waited");
        assert_eq!(row(&s.w, &s.first).waits_on_helpers, vec![worker.clone()], "{what}: the premise: waited on");

        let over = clears(&mut s.w, &worker);
        told_as_stopped(&s, &worker, &over.events);
    }
}

/// Waiting for all, one helper done and its answer kept, the other cut short
/// and at rest: ticks alone leave the parent waiting on that one.
fn waits_on_the_one_cut_short(s: &mut Shop, done: &ThreadId, cut: &ThreadId) {
    for _ in 0..3 {
        s.w.pass(1_000);
        s.w.tick();
    }
    let helper = row(&s.w, cut);
    assert_eq!((helper.state, helper.last_turn.map(|last| last.how)), (ThreadState::Warm, Some(HowEnded::Interrupted)), "the premise: cut short, at rest");
    let parent = row(&s.w, &s.first);
    assert_eq!((&parent.waits_on_helpers, &parent.helper_answers_pending), (&vec![cut.clone()], &vec![done.clone()]), "the premise: its answer kept");
    assert!(told(&s.w, &s.first).is_empty(), "told nothing yet");
}

/// The parent waits no more and was told of both helpers, once: no tick
/// tells it again.
fn let_go_and_told_of_both(s: &mut Shop, done: &ThreadId, cut: &ThreadId) {
    waits_on_nothing(&s.w, &s.first);
    let text = said(&s.w, &s.first);
    for (helper, how) in [(done, "finished"), (cut, "was stopped")] {
        assert_eq!(text.matches(helper.as_str()).count(), 1, "{text}");
        assert!(text.contains(&format!("({helper}) {how}")), "{text}");
    }
    for _ in 0..3 {
        s.w.pass(1_000);
        let events = s.w.tick();
        assert!(events_of(&events, EventKind::ThreadHelperEnded).is_empty() && events_of(&events, EventKind::ThreadResumeQueued).is_empty(), "{events:?}");
    }
    assert_eq!(said(&s.w, &s.first), text);
    waits_on_nothing(&s.w, &s.first);
}

/// A helper parked for its sandbox whose queued task its parent takes back
/// has nothing left to run it: the parent is let go at once, and told the
/// answer that waited for it.
#[test]
fn a_parked_helper_whose_task_is_taken_back_lets_its_parent_go() {
    let mut s = shop();
    let first = s.first.clone();
    let [one, two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
    tasks(&mut s, &two, "Then the second module");
    let task = row(&s.w, &two).queued[0].id.clone();
    parked_for_its_sandbox(&mut s.w, &two);
    ended(&mut s.w, &one);
    waits_on_the_one_cut_short(&mut s, &one, &two);

    s.w.ok(World::agent(&first), command("thread.queued_cancel", json!({ "thread": two, "message": task })));
    let_go_and_told_of_both(&mut s, &one, &two);
}

/// A helper cut short, then stopped as it waited for room to go on, keeps
/// the message the hub put back: once the hub takes that out, its parent is
/// let go, and told the answer that waited for it.
#[test]
fn a_stopped_helper_that_ran_lets_its_parent_go_once_its_put_back_message_leaves() {
    let mut s = shop();
    let project = row(&s.w, &s.first).project.expect("its project");
    let [one, two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
    parked_for_its_sandbox(&mut s.w, &two);
    // The scouts' other rooms taken: the helper waits for one.
    for title in ["The survey", "The lookup"] {
        let scouts = s.scouts.clone();
        let busy = s.w.thread_in(&project, &scouts, title);
        assert_eq!(s.w.hub(wants(&busy)).unwrap().output, Output::Started);
    }
    s.w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(two.clone(), "What happened: it failed to start".into(), Actor::Hub, Vec::new(), None) })).unwrap();
    let head = row(&s.w, &two).queued[0].id.clone();
    s.w.hub(wants(&two)).unwrap();
    assert_eq!(row(&s.w, &two).state, ThreadState::Queued, "the premise: the scouts are full");
    s.w.ok(s.w.member(), command("thread.interrupt", json!({ "thread": two })));
    assert_eq!(row(&s.w, &two).queued[0].id, head, "the premise: the hub's own is kept");
    ended(&mut s.w, &one);
    waits_on_the_one_cut_short(&mut s, &one, &two);

    s.w.hub(Command::HubQueuedSent(QueuedOne { thread: two.clone(), message: head })).unwrap();
    let_go_and_told_of_both(&mut s, &one, &two);
}

/// A running helper stopped with work of its own still out holds its parent
/// until that work is over with no turn of it: the parent is let go then, and
/// told the answer that waited for it.
#[test]
fn a_stopped_helper_lets_its_parent_go_once_its_background_work_ends() {
    for by_wake in [false, true] {
        let mut s = shop();
        let [one, two] = parked_on_errands(&mut s, ["The audit", "The benchmark"], json!({ "mode": "all" }));
        if by_wake {
            wakes_later(&mut s.w, &two);
        } else {
            holds_work(&mut s.w, &two, true);
        }
        stopped(&mut s.w, &two);
        ended(&mut s.w, &one);
        waits_on_the_one_cut_short(&mut s, &one, &two);

        if by_wake {
            wake_cancelled(&mut s.w);
        } else {
            holds_work(&mut s.w, &two, false);
        }
        let_go_and_told_of_both(&mut s, &one, &two);
    }
}

/// One archived or removed with its parent never let go of it: the parent is
/// told so once, with the answers that waited for it. One of which no row is
/// left is let go unnamed, and those answers are told all the same.
#[test]
fn a_tick_lets_go_of_a_helper_that_went_untold() {
    for how in [Went::Archived, Went::Removed, Went::Purged] {
        for beside in [true, false] {
            let mut k = kept(&format!("went-{how:?}-{beside}"));
            let first = k.s.first.clone();
            let [one, two] = parked_on_errands(&mut k.s, ["The audit", "The benchmark"], json!({ "mode": "all", "timeout_ms": HOUR }));
            ended(&mut k.s.w, &one);
            ended(&mut k.s.w, &two);
            // Back to waiting on the second, its end never heard of.
            delivered(&mut k.s.w, &first);
            ended(&mut k.s.w, &first);
            k.set(&first, "waits_on_helpers", json!([two]));
            k.set(&first, "helper_answers_pending", if beside { json!([one]) } else { json!([]) });
            k.set(&first, "helper_wait_armed", json!(true));
            k.goes_untold(&two, how);

            let events = k.tick();
            let named = how != Went::Purged;
            assert_eq!(events_of(&events, EventKind::ThreadResumeQueued).len(), usize::from(named || beside), "{how:?} {beside}: {events:?}");
            let text = said(&k.s.w, &first);
            assert_eq!(text.contains(one.as_str()), beside, "{how:?}: {text}");
            assert_eq!(text.contains(two.as_str()), named, "{how:?}: {text}");
            match how {
                Went::Archived => assert!(text.contains(&format!("({two}) was archived; no longer waited on.")), "{text}"),
                Went::Removed => assert!(text.contains(&format!("({two}) was removed; no longer waited on.")), "{text}"),
                Went::Purged => assert!(!events.iter().any(|e| e.detail.to_string().contains(two.as_str())), "no event names it: {events:?}"),
            }
            waits_on_nothing(&k.s.w, &first);
            k.settled_for_good();
        }
    }
}

/// A sealed helper that settled or went is let go unnamed, waking nothing
/// itself: alone, its open parent rests awaiting nothing, no time out left;
/// the last of all, only the open answers that waited for it are told.
#[test]
fn a_tick_lets_go_of_a_sealed_helper_unnamed() {
    for how in [None, Some(Went::Archived), Some(Went::Removed), Some(Went::Purged)] {
        for beside in [false, true] {
            let mut k = kept(&format!("sealed-{how:?}-{beside}").replace(['(', ')'], "-"));
            let first = k.s.first.clone();
            let open = if beside {
                let (one, two) = parked_on_two(&mut k.s, Some(HelperWaitMode::All));
                vec![one, two]
            } else {
                assert_eq!(k.s.w.hub(wants(&first)).unwrap().output, Output::Started);
                ended(&mut k.s.w, &first);
                Vec::new()
            };
            let sealed = straddler(&mut k.s, json!({ "helpers": [], "timeout_ms": HOUR, "wake_on_blocked": true }));
            for helper in &open {
                ended(&mut k.s.w, helper);
            }
            match how {
                None => k.settles_untold(&sealed),
                Some(how) => k.goes_untold(&sealed, how),
            }
            let parent = row(&k.s.w, &first);
            assert_eq!((&parent.waits_on_helpers, &parent.helper_answers_pending), (&vec![sealed.clone()], &open), "{how:?}: the premise");

            let events = k.tick();
            assert_eq!(events_of(&events, EventKind::ThreadResumeQueued).len(), usize::from(beside), "{how:?} {beside}: {events:?}");
            never_named(&k.s.w, &first, &sealed);
            no_event_names(&events, &sealed);
            if beside {
                assert!(told_of(&k.s.w, &first, &open.iter().collect::<Vec<_>>()), "{how:?}: {:?}", told(&k.s.w, &first));
            } else {
                assert!(row(&k.s.w, &first).queued.is_empty(), "{how:?}");
                assert_eq!(row(&k.s.w, &first).state, ThreadState::Warm, "{how:?}");
            }
            waits_on_nothing(&k.s.w, &first);
            k.settled_for_good();
        }
    }
}

/// A sealed helper whose last turn was told already, the last waited on, is
/// let go with the open answers that waited for it: neither what its parent
/// is told nor the event of that wake names it.
#[test]
fn a_tick_lets_go_of_a_sealed_helper_told_already_unnamed() {
    let mut k = kept("sealed-told-already");
    let first = k.s.first.clone();
    let (one, two) = parked_on_two(&mut k.s, Some(HelperWaitMode::All));
    let sealed = straddler(&mut k.s, json!({ "helpers": [] }));
    ended(&mut k.s.w, &one);
    ended(&mut k.s.w, &two);
    k.settles_untold(&sealed);
    k.set(&first, "helper_turns_told", json!([last_turn(&k.s.w, &sealed)]));
    let parent = row(&k.s.w, &first);
    assert_eq!((&parent.waits_on_helpers, &parent.helper_answers_pending), (&vec![sealed.clone()], &vec![one.clone(), two.clone()]), "the premise");

    let events = k.tick();
    assert_eq!(events_of(&events, EventKind::ThreadResumeQueued).len(), 1, "{events:?}");
    assert!(events_of(&events, EventKind::ThreadHelperEnded).is_empty(), "told already: {events:?}");
    assert!(told_of(&k.s.w, &first, &[&one, &two]), "{:?}", told(&k.s.w, &first));
    never_named(&k.s.w, &first, &sealed);
    no_event_names(&events, &sealed);
    waits_on_nothing(&k.s.w, &first);
    k.settled_for_good();
}

/// A helper that waited on a sealed one alone settles as that one ends,
/// untold of it: its own parent hears of it at once, with no tick between.
#[test]
fn a_sealed_helpers_end_settles_the_helper_that_waited_on_it() {
    let mut s = shop();
    let top = s.first.clone();
    let [middle] = parked_on_errands(&mut s, ["The survey"], json!({ "mode": "each" }));
    s.first = middle.clone();
    let sealed = straddler(&mut s, json!({ "helpers": [] }));
    let rests = ended(&mut s.w, &middle);
    assert!(events_of(&rests.events, EventKind::ThreadResumeQueued).is_empty(), "its own helper is still out: {:?}", rests.events);

    let over = ended(&mut s.w, &sealed);
    let resumed = events_of(&over.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{:?}", over.events);
    assert_eq!((resumed[0].row.id.as_str(), &resumed[0].detail["from"]), (top.as_str(), &json!(middle)));
    assert!(told_of(&s.w, &top, &[&middle]), "{:?}", told(&s.w, &top));
    waits_on_nothing(&s.w, &middle);
    waits_on_nothing(&s.w, &top);
    never_named(&s.w, &top, &sealed);
    never_named(&s.w, &middle, &sealed);
    no_event_names(&over.events, &sealed);
}

/// Waiting for any one, a helper that settled is the first to settle though
/// one archived is named before it: its parent is woken once, by its answer.
/// A sealed one that settled is no first: the open one still at work is
/// waited on.
#[test]
fn a_tick_waiting_for_any_wakes_once_by_the_one_that_settled() {
    let mut k = kept("any-archived");
    let first = k.s.first.clone();
    let [archived, done] = parked_on_errands(&mut k.s, ["The audit", "The benchmark"], json!({ "mode": "any" }));
    k.settles_untold(&done);
    k.goes_untold(&archived, Went::Archived);
    let events = k.tick();
    let resumed = events_of(&events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1, "{events:?}");
    assert_eq!(resumed[0].detail["from"], done.as_str());
    let text = said(&k.s.w, &first);
    assert!(text.contains(done.as_str()) && !text.contains(archived.as_str()), "{text}");
    waits_on_nothing(&k.s.w, &first);
    k.settled_for_good();

    let mut k = kept("any-sealed");
    let first = k.s.first.clone();
    let (one, two) = parked_on_two(&mut k.s, None);
    let sealed = straddler(&mut k.s, json!({ "helpers": [], "mode": "any" }));
    k.settles_untold(&sealed);
    let events = k.tick();
    assert!(events_of(&events, EventKind::ThreadResumeQueued).is_empty(), "{events:?}");
    let parent = row(&k.s.w, &first);
    assert_eq!(parent.waits_on_helpers, vec![one, two], "the open ones are still waited on");
    assert!(parent.helper_wait_armed && parent.queued.is_empty(), "{parent:?}");
}

/// What a parent never should have waited on (itself, another's thread, one
/// that never ran with nothing to start it) is let go untold; an archived
/// parent's own waits are dropped, waking nothing.
#[test]
fn a_tick_drops_waits_that_were_never_its_own() {
    let mut k = kept("never-its-own");
    let first = k.s.first.clone();
    assert_eq!(k.s.w.hub(wants(&k.s.second)).unwrap().output, Output::Started);
    ended(&mut k.s.w, &k.s.second);
    assert_eq!(k.s.w.hub(wants(&first)).unwrap().output, Output::Started);
    let mut create = new_thread(None, "Never set to work");
    create.parent = Some(ThreadParent { thread: first.clone(), parent_as: ParentAs::Helper });
    let idle: ThreadId = made(&k.s.w.ok(World::agent(&first), Command::ThreadCreate(create)));
    ended(&mut k.s.w, &first);
    for (what, stale) in [("itself", &first), ("another's", &k.s.second.clone()), ("never ran", &idle)] {
        k.set(&first, "waits_on_helpers", json!([stale]));
        k.set(&first, "helper_wait_armed", json!(true));
        let events = k.tick();
        assert!(events_of(&events, EventKind::ThreadResumeQueued).is_empty(), "{what}: {events:?}");
        assert!(row(&k.s.w, &first).queued.is_empty(), "{what}");
        waits_on_nothing(&k.s.w, &first);
        k.settled_for_good();
    }

    k.set(&first, "waits_on_helpers", json!([idle]));
    k.set(&first, "helper_answers_pending", json!([k.s.second]));
    k.set(&first, "helper_wait_armed", json!(true));
    k.set(&first, "helper_wait_indefinite", json!(true));
    k.goes_untold(&first, Went::Archived);
    let events = k.tick();
    assert!(events_of(&events, EventKind::ThreadResumeQueued).is_empty(), "{events:?}");
    waits_on_nothing(&k.s.w, &first);
    let parent = row(&k.s.w, &first);
    assert!(parent.state == ThreadState::Archived && !parent.helper_wait_indefinite, "{parent:?}");
}

/// Another's thread is never a parent's to wait on, whatever it does: at
/// work, held up, cut short for now or archived, it is let go of on the tick
/// with nothing told, and goes on as it was.
#[test]
fn a_tick_drops_a_wait_on_anothers_thread_still_at_work() {
    let cases: [(&str, StillOut); 5] = [
        ("its turn runs", |_, _| {}),
        ("a blocking ask", |s, t| {
            blocking_ask(&mut s.w, t);
            ended(&mut s.w, t);
        }),
        ("a pending wake", |s, t| {
            wakes_later(&mut s.w, t);
            ended(&mut s.w, t);
        }),
        ("a turn cut short for now", |s, t| {
            parked_for_its_sandbox(&mut s.w, t);
        }),
        ("archived", |s, t| {
            ended(&mut s.w, t);
            s.w.ok(s.w.member(), Command::ThreadArchive(OnThread { thread: t.clone() }));
        }),
    ];
    for (n, (what, still_out)) in cases.into_iter().enumerate() {
        let mut k = kept(&format!("anothers-{n}"));
        let (first, other) = (k.s.first.clone(), k.s.second.clone());
        assert_eq!(k.s.w.hub(wants(&first)).unwrap().output, Output::Started);
        ended(&mut k.s.w, &first);
        assert_eq!(k.s.w.hub(wants(&other)).unwrap().output, Output::Started);
        still_out(&mut k.s, &other);
        k.set(&first, "waits_on_helpers", json!([other]));
        k.set(&first, "helper_wait_armed", json!(true));
        let before = row(&k.s.w, &other);

        let events = k.tick();
        assert!(events_of(&events, EventKind::ThreadResumeQueued).is_empty() && events_of(&events, EventKind::ThreadHelperEnded).is_empty(), "{what}: {events:?}");
        assert!(row(&k.s.w, &first).queued.is_empty(), "{what}");
        waits_on_nothing(&k.s.w, &first);
        assert_eq!(row(&k.s.w, &other), before, "{what}: it goes on as it was");
        k.settled_for_good();
    }
}
