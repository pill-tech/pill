//! Handoffs between roles are helpers inside the thread.
//!
//! A workhorse hands its item to a reviewer as a helper under it, in the
//! same thread's tree. Handing over, it lets go of its slot; it keeps its
//! claim, which the helper renews. A helper with no room is queued, not
//! refused. Its answer wakes the parent, queued for its own role's room
//! ahead of new work, so started items finish before new ones begin. A
//! step limit counts a role's helper runs on an item.
//!
//! Run with `cargo test -p pill-record --test helpers helpers::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use proptest::prelude::*;

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted {
        thread: thread.clone(),
        person_waiting: false,
        move_up_only_if_queued: false,
    })
}

fn ended(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::HubTurnEnded(OnThread {
        thread: thread.clone(),
    }))
    .unwrap()
}

fn helper(parent: &ThreadId, role: &RoleId, item: Option<&ItemId>) -> Command {
    Command::HubHelperWanted(HelperWanted {
        id: None,
        parent: parent.clone(),
        title: "The review".into(),
        role: Some(role.clone()),
        role_name: None,
        harness: None,
        model: None,
        item: item.cloned(),
        no_queue: false,
        wait_mode: None,
    })
}

/// The parent waits for all its helpers before it is woken.
fn wait_for_all(w: &mut World, parent: &ThreadId) {
    w.ok(
        World::agent(parent),
        Command::ThreadWaitHelpers(ThreadWaitHelpers {
            thread: None,
            mode: Some(HelperWaitMode::All),
            indefinite: None,
            helpers: Vec::new(),
            clear: false,
            wake_on_blocked: false,
            timeout_ms: None,
        }),
    );
}

fn thread(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

struct Shop {
    w: World,
    reviewer: RoleId,
    first: ThreadId,
    second: ThreadId,
    third: ThreadId,
    item: ItemId,
}

/// One workhorse at a time, one reviewer at a time, on a machine with room
/// for all.
fn shop() -> Shop {
    let mut w = World::new();
    w.place("The office machine", 6);
    let launch = w.project("Spring launch");
    let workhorse = w.role("workhorse", |role| role.at_once = Some(1));
    let reviewer = w.role("reviewer", |role| role.at_once = Some(1));
    let first = w.thread_in(&launch, &workhorse, "The login fix");
    let second = w.thread_in(&launch, &workhorse, "The signup fix");
    let third = w.thread_in(&launch, &workhorse, "The pricing page");
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Fix the login"));
    Shop {
        w,
        reviewer,
        first,
        second,
        third,
        item,
    }
}

/// The login fix hands its item to a reviewer and ends its turn: its slot
/// goes to the signup fix at once. The reviewer renews the login fix's
/// claim. Its answer queues the login fix ahead of the pricing page, which
/// asked first, and the login fix resumes as the same thread.
#[test]
fn a_handoff_frees_the_slot_and_the_answer_resumes_the_same_thread_first() {
    let Shop {
        mut w,
        reviewer,
        first,
        second,
        third,
        item,
        ..
    } = shop();
    assert_eq!(w.hub(wants(&first)).unwrap().output, Output::Started);
    w.claim(&first, &item, 10 * MINUTE).unwrap();
    // Asked while it runs, the others wait for the workhorse's one slot.
    assert!(matches!(
        w.hub(wants(&second)).unwrap().output,
        Output::Queued { .. }
    ));

    // It hands over: its turn ends, and the helper starts under it. The
    // signup fix takes the freed slot.
    let over = ended(&mut w, &first);
    assert_eq!(events_of(&over.events, EventKind::TurnStarted).len(), 1);
    assert_eq!(thread(&w, &second).state, ThreadState::Running);
    let started = w.hub(helper(&first, &reviewer, Some(&item))).unwrap();
    let review: ThreadId = made(&started);
    assert_eq!(
        events_of(&started.events, EventKind::ThreadHelperStarted).len(),
        1
    );
    let row = thread(&w, &review);
    assert_eq!(
        row.parent,
        Some(ThreadParent {
            thread: first.clone(),
            parent_as: ParentAs::Helper,
        })
    );
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![review.clone()]);
    assert_eq!(w.item(&item).helper_runs, 1);
    // A moment later is no handover: the parent's harness starts nothing.
    w.pass(MINUTE);
    assert!(matches!(
        w.hub(helper(&first, &reviewer, None)).unwrap_err(),
        Rejected::Conflict { .. }
    ));

    // A helper that leaves `thread` out is told to name its parent.
    let refused = w.refused(
        World::agent(&review),
        Command::ItemRenew(ItemClaim {
            item: item.clone(),
            thread: None,
            lease: 10 * MINUTE,
        }),
    );
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    assert_eq!(
        refused.to_string(),
        format!("{first} holds the claim; a helper renews it by naming it in `thread`")
    );
    // The helper keeps the parent's claim alive; another thread may not.
    w.send(
        World::agent(&review),
        Command::ItemRenew(ItemClaim {
            item: item.clone(),
            thread: Some(first.clone()),
            lease: 10 * MINUTE,
        }),
    )
    .unwrap();
    assert!(matches!(
        w.refused(
            World::agent(&second),
            Command::ItemRenew(ItemClaim {
                item: item.clone(),
                thread: Some(first.clone()),
                lease: 10 * MINUTE,
            })
        ),
        Rejected::NotAllowed { .. }
    ));

    // New work asks before the answer comes back.
    assert!(matches!(
        w.hub(wants(&third)).unwrap().output,
        Output::Queued { .. }
    ));
    let answered = ended(&mut w, &review);
    assert_eq!(
        events_of(&answered.events, EventKind::ThreadHelperEnded).len(),
        1
    );
    assert_eq!(
        events_of(&answered.events, EventKind::ThreadResumeQueued).len(),
        1
    );
    assert!(thread(&w, &first).waits_on_helpers.is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Queued);
    let entry = w
        .store
        .find::<QueueEntry>(
            &Runner::Thread {
                thread: first.clone(),
            }
            .key(),
        )
        .unwrap()
        .unwrap();
    assert!(entry.resuming);

    // The slot frees: the login fix goes on before the pricing page.
    ended(&mut w, &second);
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
    assert_eq!(thread(&w, &third).state, ThreadState::Queued);
}

/// A reviewer with no room is queued, not refused, and starts when the
/// reviewer before it is done. The parent waits on both.
#[test]
fn a_helper_with_no_room_is_queued() {
    let Shop {
        mut w,
        reviewer,
        first,
        second,
        item,
        ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    ended(&mut w, &first);
    w.hub(wants(&second)).unwrap();
    let queued = w.hub(helper(&second, &reviewer, Some(&item))).unwrap();
    let Output::Queued {
        who: Runner::Thread { thread: two },
        waits_for,
        ..
    } = queued.output.clone()
    else {
        panic!("{:?}", queued.output)
    };
    assert_eq!(
        waits_for,
        Capacity::Role {
            role: reviewer.clone()
        }
    );
    assert_eq!(
        events_of(&queued.events, EventKind::ThreadHelperQueued).len(),
        1
    );
    assert_eq!(thread(&w, &two).state, ThreadState::Queued);
    assert_eq!(thread(&w, &second).waits_on_helpers, vec![two.clone()]);
    ended(&mut w, &one);
    assert_eq!(thread(&w, &two).state, ThreadState::Running);
}

/// One audit on the item: the second helper run on it is refused, naming
/// the limit.
#[test]
fn a_step_limit_counts_helper_runs() {
    let Shop {
        mut w,
        reviewer,
        first,
        ..
    } = shop();
    let launch = w
        .store
        .find::<Thread>(first.as_str())
        .unwrap()
        .unwrap()
        .project
        .unwrap();
    let outcome = w.outcome(&launch, "The audit");
    let mut audit = item_under(&outcome, "The escape audit");
    audit.max_runs = Some(1);
    let (audit, _) = w.file(w.member(), audit);
    w.hub(wants(&first)).unwrap();
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, Some(&audit))).unwrap());
    ended(&mut w, &one);
    let refused = w.hub(helper(&first, &reviewer, Some(&audit))).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }));
    assert!(refused.to_string().contains("at most 1"), "{refused}");
    assert_eq!(w.item(&audit).helper_runs, 1);
}

/// A helper that ends while its parent still runs wakes nothing; of two
/// helpers handed over to by a parent waiting for all of them, the first
/// to end leaves the parent waiting on the other, and the last wakes it.
/// (As each ends, the default, is in `tests/helpers/helper_wait.rs`.)
#[test]
fn waiting_for_all_only_the_last_helper_of_a_parent_at_rest_wakes_it() {
    let Shop {
        mut w,
        reviewer,
        first,
        ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    let early: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    let done = ended(&mut w, &early);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Running);

    ended(&mut w, &first);
    wait_for_all(&mut w, &first);
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    let queued = w.hub(helper(&first, &reviewer, None)).unwrap();
    let Output::Queued {
        who: Runner::Thread { thread: two },
        ..
    } = queued.output.clone()
    else {
        panic!("{:?}", queued.output)
    };
    let a = ended(&mut w, &one);
    assert_eq!(events_of(&a.events, EventKind::ThreadHelperEnded).len(), 1);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![two.clone()]);
    let b = ended(&mut w, &two);
    assert_eq!(events_of(&b.events, EventKind::ThreadResumeQueued).len(), 1);
}

fn cancel(w: &mut World, thread: &ThreadId) -> Applied {
    w.hub(Command::QueueCancel(OnQueued {
        who: Runner::Thread {
            thread: thread.clone(),
        },
    }))
    .unwrap()
}

fn queued_helper(applied: &Applied) -> ThreadId {
    match &applied.output {
        Output::Queued {
            who: Runner::Thread { thread },
            ..
        } => thread.clone(),
        other => panic!("{other:?}"),
    }
}

/// A role with room for one, and a thread of it running, so a helper in it
/// waits in the queue whatever else ends.
fn busy_auditor(w: &mut World, first: &ThreadId) -> RoleId {
    let launch = thread(w, first).project.unwrap();
    let auditor = w.role("auditor", |role| role.at_once = Some(1));
    let busy = w.thread_in(&launch, &auditor, "The audit that runs");
    w.hub(wants(&busy)).unwrap();
    auditor
}

/// B53: a helper taken out of the queue before it ran (its node gave up
/// waiting) is waited on no more. Left in its parent's list, it kept every
/// later helper's answer from waking the parent.
#[test]
fn a_cancelled_helper_is_waited_on_no_more() {
    let Shop {
        mut w,
        reviewer,
        first,
        second,
        ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    ended(&mut w, &first);
    w.hub(wants(&second)).unwrap();
    let two = queued_helper(&w.hub(helper(&second, &reviewer, None)).unwrap());
    assert_eq!(thread(&w, &second).waits_on_helpers, vec![two.clone()]);

    let cancelled = cancel(&mut w, &two);
    assert!(thread(&w, &second).waits_on_helpers.is_empty());
    assert_eq!(thread(&w, &two).state, ThreadState::Asleep);
    assert!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).is_empty(), "its parent still runs");

    // A later helper's answer wakes the parent as it should.
    ended(&mut w, &one);
    w.pass(MINUTE);
    let three: ThreadId = made(&w.hub(helper(&second, &reviewer, None)).unwrap());
    ended(&mut w, &second);
    assert_eq!(thread(&w, &second).waits_on_helpers, vec![three.clone()]);
    w.pass(MINUTE);
    let done = ended(&mut w, &three);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_ne!(thread(&w, &second).state, ThreadState::Warm);
}

/// Of two helpers handed over to by a parent waiting for all of them, one
/// ends while the other waits in the queue: the answer waits for the
/// other. Cancelled, the other leaves that answer to wake the parent.
#[test]
fn cancelling_the_last_helper_waited_on_wakes_the_parent_with_the_answer_that_waited() {
    let Shop {
        mut w,
        reviewer,
        first,
        ..
    } = shop();
    let auditor = busy_auditor(&mut w, &first);
    w.hub(wants(&first)).unwrap();
    ended(&mut w, &first);
    wait_for_all(&mut w, &first);
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    let two = queued_helper(&w.hub(helper(&first, &auditor, None)).unwrap());
    w.pass(MINUTE);
    let a = ended(&mut w, &one);
    assert!(events_of(&a.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![two.clone()]);
    assert_eq!(thread(&w, &two).state, ThreadState::Queued, "its role is still full");

    let cancelled = cancel(&mut w, &two);
    assert!(thread(&w, &first).waits_on_helpers.is_empty());
    let resumed = events_of(&cancelled.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["from"], one.as_str());
    assert_ne!(thread(&w, &first).state, ThreadState::Warm);
    // Its turn has the answer to run.
    assert!(told(&w, &first).contains(one.as_str()));
}

/// With no answer waiting, cancelling the only helper waited on leaves the
/// parent at rest: nothing came back to wake it with.
#[test]
fn a_cancelled_helper_with_no_answer_waiting_leaves_its_parent_at_rest() {
    let Shop { mut w, first, .. } = shop();
    let auditor = busy_auditor(&mut w, &first);
    w.hub(wants(&first)).unwrap();
    ended(&mut w, &first);
    let two = queued_helper(&w.hub(helper(&first, &auditor, None)).unwrap());
    let cancelled = cancel(&mut w, &two);
    assert!(thread(&w, &first).waits_on_helpers.is_empty());
    assert!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
}

fn take(w: &mut World, thread: &ThreadId, resource: &ResourceId) -> Applied {
    w.ok(
        World::agent(thread),
        Command::ResourceTake(ResourceTake {
            resource: resource.clone(),
            by: None,
            lease: None,
            amount: None,
        }),
    )
}

fn give_back(w: &mut World, thread: &ThreadId, resource: &ResourceId) -> Applied {
    w.ok(
        World::agent(thread),
        Command::ResourceGiveBack(ResourceGiveBack {
            resource: resource.clone(),
            by: None,
        }),
    )
}

fn entry(w: &World, thread: &ThreadId) -> Option<QueueEntry> {
    w.store
        .find::<QueueEntry>(
            &Runner::Thread {
                thread: thread.clone(),
            }
            .key(),
        )
        .unwrap()
}

fn waits_for(w: &World, thread: &ThreadId) -> Option<Capacity> {
    entry(w, thread).map(|entry| entry.waits_for)
}

/// What a thread was told, waiting in its queue: each line of the hub's
/// messages to it.
fn told(w: &World, of: &ThreadId) -> String {
    thread(w, of)
        .queued
        .iter()
        .filter(|message| message.id.starts_with("told:"))
        .map(|message| message.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The login fix asked for the printer while it ran, and the pricing page
/// holds it: the login fix rests, waiting in the queue for the printer. A
/// reviewer works for it from there.
fn waiting_for_the_printer(
    w: &mut World,
    first: &ThreadId,
    third: &ThreadId,
    reviewer: &RoleId,
) -> (ResourceId, ThreadId) {
    let printer = w.resource("The printer", 1);
    assert_eq!(take(w, third, &printer).output, Output::Started);
    w.hub(wants(first)).unwrap();
    assert!(matches!(take(w, first, &printer).output, Output::Queued { .. }));
    ended(w, first);
    let printing = Some(Capacity::Resource {
        resource: printer.clone(),
    });
    assert_eq!(waits_for(w, first), printing);
    let one: ThreadId = made(&w.hub(helper(first, reviewer, None)).unwrap());
    (printer, one)
}

/// The answer it was told of, waiting in its queue for the turn its
/// resource lets it take.
fn told_of(w: &World, parent: &ThreadId, helper: &ThreadId) {
    let told = told(w, parent);
    assert!(told.contains(helper.as_str()), "{told}");
    assert!(told.contains("\u{201c}The review\u{201d}"), "{told}");
    assert!(told.contains("\u{201c}The printer\u{201d}"), "{told}");
}

/// B53 follow-up: a parent waiting in the queue for a resource can want no
/// turn until it has it. Cancelling the last helper it waited on, with
/// another's answer back, was refused on the parent's wait. The cancel goes
/// through; the parent is told of the answer, and its turn takes that once
/// it has the resource.
#[test]
fn cancelling_a_helper_of_a_parent_waiting_for_a_resource_wakes_it_once_it_has_it() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let auditor = busy_auditor(&mut w, &first);
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    let two = queued_helper(&w.hub(helper(&first, &auditor, None)).unwrap());
    w.pass(MINUTE);
    ended(&mut w, &one);
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![two.clone()]);

    let cancelled = cancel(&mut w, &two);
    assert!(thread(&w, &first).waits_on_helpers.is_empty());
    assert_eq!(thread(&w, &two).state, ThreadState::Asleep);
    assert!(
        events_of(&cancelled.events, EventKind::ThreadResumeQueued).is_empty(),
        "it waits for the printer"
    );
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
    assert!(matches!(waits_for(&w, &first), Some(Capacity::Resource { .. })));
    told_of(&w, &first, &one);

    let back = give_back(&mut w, &third, &printer);
    let resumed = events_of(&back.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["resource"], printer.as_str());
    assert_eq!(resumed[0].detail["started"], true);
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
    // The turn takes what it was told: the answer is its message.
    assert!(thread(&w, &first).queued[0].text.contains(one.as_str()));
}

/// The same wait on a helper's own end: the helper's turn ends cleanly (it
/// was refused on its parent's wait), and the parent's turn takes the
/// answer once the parent has the resource.
#[test]
fn a_helper_answer_for_a_parent_waiting_for_a_resource_waits_for_the_resource() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    w.pass(MINUTE);

    let done = ended(&mut w, &one);
    assert_eq!(events_of(&done.events, EventKind::ThreadHelperEnded).len(), 1);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(thread(&w, &first).waits_on_helpers.is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
    told_of(&w, &first, &one);

    let back = give_back(&mut w, &third, &printer);
    assert_eq!(events_of(&back.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_eq!(events_of(&back.events, EventKind::TurnStarted).len(), 1);
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
    assert_eq!(waits_for(&w, &first), None);
}

/// A parent whose own wait for the resource is cancelled takes the answer
/// it was told of at once.
#[test]
fn cancelling_a_parents_wait_for_a_resource_wakes_it_with_the_answer_that_waited() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    w.pass(MINUTE);
    ended(&mut w, &one);

    let cancelled = cancel(&mut w, &first);
    let resumed = events_of(&cancelled.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["resource"], printer.as_str());
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
}

/// Moved off the resource it waited for, a parent's wait is over: it
/// takes the answer it was told of.
#[test]
fn moving_a_parents_wait_off_its_resource_wakes_it_with_the_answer_that_waited() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let (_, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    w.pass(MINUTE);
    ended(&mut w, &one);
    let role = thread(&w, &first).role.unwrap();

    let moved = w
        .hub(Command::QueueMove(QueueMove {
            who: Runner::Thread {
                thread: first.clone(),
            },
            to: Capacity::Role { role },
        }))
        .unwrap();
    assert_eq!(events_of(&moved.events, EventKind::QueueCancelled).len(), 1);
    assert_eq!(events_of(&moved.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
}

/// With nothing come for it, a parent given the resource it waited for
/// stays at rest, while it still waits on a helper too.
#[test]
fn a_resource_given_with_no_answer_waiting_leaves_its_thread_at_rest() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);

    let back = give_back(&mut w, &third, &printer);
    assert_eq!(events_of(&back.events, EventKind::QueueAdmitted).len(), 1);
    assert!(events_of(&back.events, EventKind::ThreadResumeQueued).is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![one.clone()]);
    assert_eq!(waits_for(&w, &first), None);
}

/// A thread with no helper at all, given the resource it waited for at
/// rest, takes no turn: nothing came for it.
#[test]
fn a_thread_with_no_helper_given_its_resource_stays_at_rest() {
    let Shop {
        mut w,
        second,
        third,
        ..
    } = shop();
    let printer = w.resource("The printer", 1);
    take(&mut w, &third, &printer);
    w.hub(wants(&second)).unwrap();
    take(&mut w, &second, &printer);
    ended(&mut w, &second);

    let back = give_back(&mut w, &third, &printer);
    assert_eq!(events_of(&back.events, EventKind::QueueAdmitted).len(), 1);
    assert!(events_of(&back.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(events_of(&back.events, EventKind::TurnStarted).is_empty());
    assert_eq!(thread(&w, &second).state, ThreadState::Warm);
}

/// A parent its helper's answer woke already, and that later waits for a
/// resource, is not woken again when it has it: the answer was taken.
#[test]
fn a_parent_woken_before_its_resource_wait_is_not_woken_again() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let printer = w.resource("The printer", 1);
    take(&mut w, &third, &printer);
    w.hub(wants(&first)).unwrap();
    ended(&mut w, &first);
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    w.pass(MINUTE);
    let done = ended(&mut w, &one);
    assert_eq!(events_of(&done.events, EventKind::ThreadResumeQueued).len(), 1);
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
    // The woken turn takes the answer it was told of, as the hub hands it
    // to its node.
    let took = thread(&w, &first).queued[0].clone();
    assert!(took.id.starts_with("told:") && took.text.contains(one.as_str()), "{took:?}");
    w.hub(Command::HubQueuedSent(QueuedOne {
        thread: first.clone(),
        message: took.id,
    }))
    .unwrap();
    // The woken turn asks for the printer and ends waiting for it.
    take(&mut w, &first, &printer);
    w.pass(MINUTE);
    ended(&mut w, &first);
    w.pass(MINUTE);

    let back = give_back(&mut w, &third, &printer);
    assert_eq!(events_of(&back.events, EventKind::QueueAdmitted).len(), 1);
    assert!(events_of(&back.events, EventKind::ThreadResumeQueued).is_empty());
    assert!(events_of(&back.events, EventKind::TurnStarted).is_empty());
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
}

/// The resource a parent waited for is gone: its wait is over, and it
/// takes the answer it was told of. (The project is paused while the
/// printer is given back, so it is not given to the parent, then removed.)
#[test]
fn a_resource_gone_wakes_a_parent_with_the_answer_that_waited() {
    let Shop {
        mut w,
        reviewer,
        first,
        third,
        ..
    } = shop();
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    w.pass(MINUTE);
    ended(&mut w, &one);
    let launch = thread(&w, &first).project.unwrap();
    w.ok(
        w.member(),
        Command::ProjectPause(ProjectPause {
            project: launch.clone(),
            reason: "Waiting on the launch date".into(),
            keep: Keep::default(),
        }),
    );
    give_back(&mut w, &third, &printer);
    assert!(matches!(waits_for(&w, &first), Some(Capacity::Resource { .. })), "paused, it is given nothing");
    w.ok(
        w.member(),
        Command::ResourceRemove(OnResource {
            resource: printer.clone(),
        }),
    );

    let resumed = w.ok(w.member(), Command::ProjectResume(OnProject { project: launch }));
    let gone = events_of(&resumed.events, EventKind::QueueCancelled);
    assert_eq!(gone.len(), 1);
    assert_eq!(gone[0].detail["why"], "the resource is gone");
    let woken = events_of(&resumed.events, EventKind::ThreadResumeQueued);
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].detail["resource"], printer.as_str());
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
}

/// A parent whose wait is over with no room in its role waits in the
/// queue for the role, ahead of new work, with the answer it was told of.
#[test]
fn a_deferred_answer_with_no_room_waits_ahead_of_new_work() {
    let Shop {
        mut w,
        reviewer,
        first,
        second,
        third,
        ..
    } = shop();
    let (printer, one) = waiting_for_the_printer(&mut w, &first, &third, &reviewer);
    w.pass(MINUTE);
    ended(&mut w, &one);
    // The workhorse's one slot is taken.
    assert_eq!(w.hub(wants(&second)).unwrap().output, Output::Started);

    let back = give_back(&mut w, &third, &printer);
    let resumed = events_of(&back.events, EventKind::ThreadResumeQueued);
    assert_eq!(resumed.len(), 1);
    assert_eq!(resumed[0].detail["started"], false);
    assert_eq!(thread(&w, &first).state, ThreadState::Queued);
    let entry = entry(&w, &first).unwrap();
    assert!(entry.resuming);
    assert!(matches!(entry.waits_for, Capacity::Role { .. }), "{:?}", entry.waits_for);
}

/// A turn cut short while its thread waits in the queue for a resource
/// ends cleanly: the cut is not refused, no turn is wanted while it waits,
/// and what waits in its queue then runs once it has the resource.
#[test]
fn a_turn_cut_while_waiting_for_a_resource_goes_on_once_it_has_it() {
    let Shop {
        mut w,
        first,
        third,
        ..
    } = shop();
    let printer = w.resource("The printer", 1);
    take(&mut w, &third, &printer);
    w.hub(wants(&first)).unwrap();
    take(&mut w, &first, &printer);
    let turn = thread(&w, &first).turn.unwrap();

    let cut = w
        .hub(Command::HubTurnCut(TurnCut {
            thread: first.clone(),
            turn,
            reason: "its node went down under it".into(),
        }))
        .unwrap();
    assert!(
        matches!(&cut.output, Output::Queued { waits_for: Capacity::Resource { resource }, .. } if *resource == printer),
        "{:?}",
        cut.output
    );
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);
    assert!(events_of(&cut.events, EventKind::TurnStarted).is_empty());
    // The hub keeps the carry-on in its queue meanwhile.
    w.hub(Command::HubSteerFolded(SteerFolded {
        front: true,
        ..SteerFolded::plain(first.clone(), "Carry on.".into(), Actor::Hub, Vec::new(), None)
    }))
    .unwrap();
    assert_eq!(thread(&w, &first).state, ThreadState::Warm);

    let back = give_back(&mut w, &third, &printer);
    assert_eq!(events_of(&back.events, EventKind::TurnStarted).len(), 1);
    assert!(events_of(&back.events, EventKind::ThreadResumeQueued).is_empty(), "no answer: not a resume");
    assert_eq!(thread(&w, &first).state, ThreadState::Running);
    assert_eq!(thread(&w, &first).queued[0].text, "Carry on.");
}

/// A helper asked for with `no_queue` (a node holds its parent's call, and
/// the parent holds room) is refused when there is no room, and leaves no
/// row and nothing for its parent to wait on.
#[test]
fn a_helper_that_will_not_wait_is_refused_with_no_room_and_leaves_nothing() {
    let Shop {
        mut w,
        reviewer,
        first,
        ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    let one: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    let threads = w.store.all::<Thread>().unwrap().len();
    let Command::HubHelperWanted(mut wanted) = helper(&first, &reviewer, None) else {
        unreachable!()
    };
    wanted.no_queue = true;
    let refused = w.hub(Command::HubHelperWanted(wanted)).unwrap_err();
    assert!(matches!(refused, Rejected::Full { .. }), "{refused:?}");
    assert!(refused.to_string().contains("reviewer"), "{refused}");
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "a refused helper leaves no row");
    assert_eq!(thread(&w, &first).waits_on_helpers, vec![one.clone()]);
    // With room, the same ask makes it.
    ended(&mut w, &one);
    let Command::HubHelperWanted(mut wanted) = helper(&first, &reviewer, None) else {
        unreachable!()
    };
    wanted.no_queue = true;
    let _: ThreadId = made(&w.hub(Command::HubHelperWanted(wanted)).unwrap());
}

/// A helper asked for while the hub is paused is refused for the hub, not
/// for its project, which is active: and it leaves no row.
#[test]
fn a_helper_asked_for_while_the_hub_is_paused_is_refused_for_the_hub() {
    let Shop {
        mut w,
        reviewer,
        first,
        ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    w.ok(w.member(), Command::WorkspacePauseHub(NoArgs {}));
    let threads = w.store.all::<Thread>().unwrap().len();
    let refused = w.hub(helper(&first, &reviewer, None)).unwrap_err();
    match &refused {
        Rejected::Full { reason, .. } => assert_eq!(reason, "the hub is paused"),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.store.all::<Thread>().unwrap().len(), threads, "a refused helper leaves no row");
}

/// Only a helper renews its parent's claim: a thread handed off from it
/// does not.
#[test]
fn a_handed_off_thread_does_not_renew_its_parents_claim() {
    let Shop {
        mut w, first, item, ..
    } = shop();
    w.hub(wants(&first)).unwrap();
    w.claim(&first, &item, 10 * MINUTE).unwrap();
    let launch = thread(&w, &first).project;
    let mut create = new_thread(launch.as_ref(), "Handed off");
    create.parent = Some(ThreadParent {
        thread: first.clone(),
        parent_as: ParentAs::Handoff,
    });
    let handed: ThreadId = made(&w.ok(World::agent(&first), Command::ThreadCreate(create)));
    assert!(matches!(
        w.refused(
            World::agent(&handed),
            Command::ItemRenew(ItemClaim {
                item: item.clone(),
                thread: Some(first.clone()),
                lease: 10 * MINUTE,
            })
        ),
        Rejected::NotAllowed { .. }
    ));
}

/// A helper whose role may not use its parent's place runs at a place its
/// role may use.
#[test]
fn a_helper_runs_where_its_role_may() {
    let mut w = World::new();
    let office = w.place("The office machine", 6);
    let laptop = w.place("The laptop", 6);
    let launch = w.project("Spring launch");
    let workhorse = w.role("workhorse", |role| {
        role.may_use.places = vec![office.clone(), laptop.clone()]
    });
    let reviewer = w.role("reviewer", |role| {
        role.may_use.places = vec![laptop.clone()]
    });
    // The parent is pinned to the office machine.
    let hive = w.hive(&launch);
    let mut create = new_thread(Some(&launch), "The login fix");
    create.role = Some(workhorse);
    create.place = Some(office.clone());
    let first: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    w.hub(wants(&first)).unwrap();
    assert_eq!(thread(&w, &first).place, Some(office));
    let review: ThreadId = made(&w.hub(helper(&first, &reviewer, None)).unwrap());
    assert_eq!(thread(&w, &review).place, Some(laptop));
}

fn only_for(w: &mut World, place: &PlaceId, project: &ProjectId) {
    w.ok(
        w.member(),
        Command::ReachSet(ReachSet {
            inherit: false,
            target: ReachTarget::Place { place: place.clone() },
            reach: Some(Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() }),
            force: false,
        }),
    );
}

fn cannot_start_notices(w: &World) -> usize {
    w.store.all::<Notice>().unwrap().iter().filter(|n| n.text.contains("cannot start")).count()
}

/// A helper whose role's places do not reach its work waits on its reach,
/// and is never told its role kept it out.
#[test]
fn a_helper_whose_roles_places_are_out_of_reach_waits_on_reach() {
    let mut w = World::new();
    let office = w.place("The office machine", 6);
    let laptop = w.place("The laptop", 6);
    let launch = w.project("Spring launch");
    let other = w.project("The office move");
    only_for(&mut w, &laptop, &other);
    let workhorse = w.role("workhorse", |role| role.may_use.places = vec![office.clone(), laptop.clone()]);
    let reviewer = w.role("reviewer", |role| role.may_use.places = vec![laptop.clone()]);
    // The parent runs at the office machine, which its helper's role may not use.
    let hive = w.hive(&launch);
    let mut create = new_thread(Some(&launch), "The login fix");
    create.role = Some(workhorse);
    create.place = Some(office.clone());
    let first: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    w.hub(wants(&first)).unwrap();
    assert_eq!(thread(&w, &first).place, Some(office));
    match w.hub(helper(&first, &reviewer, None)).unwrap().output {
        Output::Queued { waits_for, .. } => {
            assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}")
        }
        other => panic!("{other:?}"),
    }
}

/// A thread kept out by its role is told so; one whose role's places are
/// out of reach waits on its reach instead.
#[test]
fn a_role_is_named_as_the_reason_only_when_it_is() {
    let mut w = World::new();
    let office = w.place("The office machine", 6);
    let laptop = w.place("The laptop", 6);
    let launch = w.project("Spring launch");
    w.ok(
        w.member(),
        Command::ProjectSetPlaces(ProjectSetPlaces {
            project: launch.clone(),
            threads: Some(vec![PlaceSwitch { place: office.clone(), on: true }]),
            jobs: None,
            job_box: None,
        }),
    );
    let reviewer = w.role("reviewer", |role| role.may_use.places = vec![laptop.clone()]);
    // The project offers the office machine, and the role may use only the
    // laptop, which reaches it: the role is the reason.
    let kept = w.thread_in(&launch, &reviewer, "Review the page");
    match w.hub(wants(&kept)).unwrap().output {
        Output::Queued { waits_for, .. } => assert!(matches!(waits_for, Capacity::Role { .. }), "{waits_for:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(cannot_start_notices(&w), 1);
    // The laptop no longer reaches it: its reach is.
    let other = w.project("The office move");
    let out = w.thread_in(&other, &reviewer, "Review the move");
    only_for(&mut w, &laptop, &launch);
    match w.hub(wants(&out)).unwrap().output {
        Output::Queued { waits_for, .. } => {
            assert!(matches!(waits_for, Capacity::Reach { needs: ReachNeeds::Place, .. }), "{waits_for:?}")
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(cannot_start_notices(&w), 1, "no notice blames the role");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// In any queue, a parent coming back from its helper goes ahead of new
    /// work of the same kind, and otherwise the order stands.
    #[test]
    fn resuming_work_goes_ahead_of_new_work(
        entries in prop::collection::vec((any::<bool>(), any::<bool>(), 0i64..50), 1..12),
    ) {
        let list: Vec<QueueEntry> = entries
            .iter()
            .enumerate()
            .map(|(n, (resuming, person, at))| QueueEntry {
                who: Runner::Job { job: format!("job_{n:026}").parse().unwrap() },
                waits_for: Capacity::Place { place: "plc_00000000000000000000000000".parse().unwrap() },
                project: None,
                outcome_rank: None,
                priority: None,
                entered_at: *at,
                person_waiting: *person,
                run_next: None,
                lease: None,
                turn: None,
                resuming: *resuming,
                why: None,
                held: None,
                moved: false,
                stranded: Vec::new(),
                rev: Revision::ZERO,
                created_rev: Revision::ZERO,
            })
            .collect();
        let ordered = pill_record::order_queue(list.clone());
        prop_assert_eq!(ordered.len(), list.len());
        let rank = |e: &QueueEntry| (!e.person_waiting, !e.resuming);
        for pair in ordered.windows(2) {
            prop_assert!(rank(&pair[0]) <= rank(&pair[1]), "{:?}", pair);
            if rank(&pair[0]) == rank(&pair[1]) {
                prop_assert!(pair[0].entered_at <= pair[1].entered_at);
            }
        }
    }
}

// ------------------------------------------- HC-O1: atomic delegation & join

/// A project with room, a workhorse thread running, and an item it may
/// hand on.
struct Desk {
    w: World,
    boss: ThreadId,
    item: ItemId,
    outcome: OutcomeId,
}

fn desk() -> Desk {
    let mut w = World::new();
    w.place("The office machine", 8);
    let launch = w.project("Spring launch");
    let workhorse = w.role("workhorse", |role| role.at_once = Some(6));
    let boss = w.thread_in(&launch, &workhorse, "The coordinator");
    assert_eq!(w.hub(wants(&boss)).unwrap().output, Output::Started);
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the release notes"));
    Desk { w, boss, item, outcome }
}

/// `boss` delegates a worker with `thread.create`: optionally claiming
/// `item` and opening with `first`.
fn delegate(w: &mut World, boss: &ThreadId, title: &str, item: Option<&ItemId>, first: Option<&str>) -> Result<Applied, Rejected> {
    let mut create = new_thread(None, title);
    create.claim_item = item.cloned();
    create.first_message = first.map(str::to_owned);
    w.send(World::agent(boss), Command::ThreadCreate(create))
}

fn wait_on(w: &mut World, by: Actor, thread: Option<&ThreadId>, mode: HelperWaitMode, helpers: &[&ThreadId], wake_on_blocked: bool, timeout_ms: Option<Millis>) -> Result<Applied, Rejected> {
    w.send(
        by,
        Command::ThreadWaitHelpers(ThreadWaitHelpers {
            thread: thread.cloned(),
            mode: Some(mode),
            indefinite: None,
            helpers: helpers.iter().map(|id| (*id).clone()).collect(),
            clear: false,
            wake_on_blocked,
            timeout_ms,
        }),
    )
}

/// The thread's turn takes its message (as the hub hands it) and ends.
fn runs_through(w: &mut World, thread: &ThreadId) -> Applied {
    if let Some(head) = head_message(w, thread) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
    ended(w, thread)
}

fn head_message(w: &World, thread: &ThreadId) -> Option<String> {
    w.store.find::<Thread>(thread.as_str()).unwrap().and_then(|row| row.queued.first().map(|m| m.id.clone()))
}

/// The hub's told messages waiting in a thread's queue, joined.
fn told_text(w: &World, of: &ThreadId) -> String {
    thread(w, of).queued.into_iter().filter(|m| m.id.starts_with("told:") && matches!(m.by, Actor::Hub)).map(|m| m.text).collect::<Vec<_>>().join("\n")
}

fn threads_titled(w: &World, title: &str) -> usize {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.title == title).count()
}

#[test]
fn a_delegated_thread_with_a_first_message_claims_queues_and_starts_in_one_step() {
    let Desk { mut w, boss, item, .. } = desk();
    let applied = delegate(&mut w, &boss, "The writer", Some(&item), Some("Draft the notes from the merged work.")).unwrap();
    let worker: ThreadId = made(&applied);
    assert_eq!(events_of(&applied.events, EventKind::TurnStarted).len(), 1, "started in the same revision");
    let row = thread(&w, &worker);
    assert!(matches!(row.state, ThreadState::Running | ThreadState::Queued), "{:?}", row.state);
    assert_eq!(row.queued.first().map(|m| m.text.as_str()), Some("Draft the notes from the merged work."));
    assert_eq!(row.origin, ThreadOrigin::Thread { thread: boss.clone() });
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(worker));
}

#[test]
fn a_refused_claim_refuses_the_whole_create_and_queues_nothing() {
    let Desk { mut w, boss, item, .. } = desk();
    w.claim(&boss, &item, 10 * MINUTE).unwrap();
    let before = w.store.all::<Thread>().unwrap().len();
    assert!(delegate(&mut w, &boss, "The second writer", Some(&item), Some("Go.")).is_err());
    assert_eq!(w.store.all::<Thread>().unwrap().len(), before);
    assert_eq!(threads_titled(&w, "The second writer"), 0);
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(boss.clone()));
    // A blank first message is refused too, before anything is written.
    assert!(delegate(&mut w, &boss, "Blank", None, Some("   ")).is_err());
    assert_eq!(threads_titled(&w, "Blank"), 0);
}

/// P1-3: a thread that starts a claimed worker with no first message
/// sends its task itself: no brief is queued or run before it, so its
/// `thread_send` is the one opening. A member's gets a brief, from the hub.
#[test]
fn a_thread_sends_the_opening_itself_and_a_members_claim_opens_on_a_hub_brief() {
    let Desk { mut w, boss, item, outcome } = desk();
    let worker: ThreadId = made(&delegate(&mut w, &boss, "The writer", Some(&item), None).unwrap());
    let row = thread(&w, &worker);
    assert!(row.queued.is_empty() && row.turn.is_none(), "no brief ahead of the caller's task: {row:?}");
    assert_eq!(w.item(&item).claim.map(|c| c.thread), Some(worker.clone()));
    w.ok(World::agent(&boss), Command::ThreadSend(ThreadText { thread: worker.clone(), text: "Draft the notes from #123.".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    let row = thread(&w, &worker);
    assert_eq!(row.queued.len(), 1, "exactly one opening: {:?}", row.queued);
    assert_eq!(row.queued[0].text, "Draft the notes from #123.");
    assert!(matches!(row.queued[0].by, Actor::Thread { .. }));

    // The member's: a brief, said by the hub, never as the member's words.
    let (second, _) = w.file(w.member(), item_under(&outcome, "Translate the notes"));
    let launch = thread(&w, &boss).project.unwrap();
    let mut create = new_thread(Some(&launch), "Translation");
    create.claim_item = Some(second.clone());
    let made_by_member: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let row = thread(&w, &made_by_member);
    let opening = row.queued.first().expect("a brief");
    assert!(matches!(opening.by, Actor::Hub), "{:?}", opening.by);
    assert!(opening.text.starts_with(&format!("Claimed item {second}: Translate the notes")), "{}", opening.text);
    assert!(matches!(row.state, ThreadState::Running | ThreadState::Queued), "{:?}", row.state);
}

#[test]
fn waiting_on_a_delegated_thread_that_already_finished_reports_it_at_once() {
    for mode in [HelperWaitMode::All, HelperWaitMode::Any, HelperWaitMode::Each] {
        let Desk { mut w, boss, .. } = desk();
        let quick: ThreadId = made(&delegate(&mut w, &boss, "The quick one", None, Some("Check the spelling.")).unwrap());
        runs_through(&mut w, &quick);
        assert!(thread(&w, &quick).last_turn.is_some());
        // Not a conflict: it ended before the wait was set.
        wait_on(&mut w, World::agent(&boss), None, mode, &[&quick], false, None).unwrap_or_else(|err| panic!("{mode:?}: {err:?}"));
        let row = thread(&w, &boss);
        assert!(row.waits_on_helpers.is_empty(), "{mode:?}: {:?}", row.waits_on_helpers);
        let said = told_text(&w, &boss);
        assert!(said.contains(quick.as_str()) && said.contains("finished"), "{mode:?}: {said}");
    }
}

#[test]
fn a_thread_never_started_is_still_refused() {
    let Desk { mut w, boss, .. } = desk();
    let idle: ThreadId = made(&delegate(&mut w, &boss, "Never started", None, None).unwrap());
    let refused = wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&idle], false, None).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }) && format!("{refused}").contains("never run"), "{refused:?}");
}

/// Waiting for all, one already done and one still running: the done
/// one is kept and told with the last.
#[test]
fn waiting_for_all_with_one_done_and_one_running_tells_both_when_the_last_ends() {
    let Desk { mut w, boss, .. } = desk();
    let done: ThreadId = made(&delegate(&mut w, &boss, "Done", None, Some("Quick task.")).unwrap());
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    runs_through(&mut w, &done);
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&done, &slow], false, None).unwrap();
    let row = thread(&w, &boss);
    assert_eq!(row.waits_on_helpers, vec![slow.clone()]);
    assert_eq!(row.helper_answers_pending, vec![done.clone()]);
    assert!(told_text(&w, &boss).is_empty());
    let over = runs_through(&mut w, &slow);
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1);
    let said = told_text(&w, &boss);
    assert!(said.contains(done.as_str()) && said.contains(slow.as_str()), "{said}");
}

#[test]
fn waiting_for_any_the_first_to_end_wakes_the_parent_and_ends_the_wait() {
    let Desk { mut w, boss, .. } = desk();
    let one: ThreadId = made(&delegate(&mut w, &boss, "One", None, Some("A.")).unwrap());
    let two: ThreadId = made(&delegate(&mut w, &boss, "Two", None, Some("B.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Any, &[&one, &two], false, None).unwrap();
    let over = runs_through(&mut w, &one);
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1);
    let row = thread(&w, &boss);
    assert!(row.waits_on_helpers.is_empty(), "{:?}", row.waits_on_helpers);
    let said = told_text(&w, &boss);
    assert!(said.contains(one.as_str()) && said.contains("1 other still runs, no longer waited on"), "{said}");
    assert!(said.contains("Your delegated thread"), "a thread it started is not called its helper: {said}");
    // The other ending later wakes nothing more.
    let later = runs_through(&mut w, &two);
    assert!(events_of(&later.events, EventKind::ThreadResumeQueued).is_empty());
}

#[test]
fn waking_on_a_block_wakes_a_parent_waiting_for_all_on_a_stuck_item_an_ask_and_a_failure() {
    let Desk { mut w, boss, outcome, .. } = desk();
    let (second, _) = w.file(w.member(), item_under(&outcome, "Translate the notes"));
    let stuck: ThreadId = made(&delegate(&mut w, &boss, "Stuck one", Some(&second), Some("Translate.")).unwrap());
    let asking: ThreadId = made(&delegate(&mut w, &boss, "Asking one", None, Some("Ask first.")).unwrap());
    let failing: ThreadId = made(&delegate(&mut w, &boss, "Failing one", None, Some("Try it.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&stuck, &asking, &failing], true, None).unwrap();

    w.ok(World::agent(&stuck), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: second.clone(), reason: "the glossary is missing".into(), epoch: None }));
    let said = told_text(&w, &boss);
    assert!(said.contains(stuck.as_str()) && said.contains("is blocked") && said.contains("the glossary is missing"), "{said}");
    assert_eq!(thread(&w, &boss).waits_on_helpers.len(), 3, "still waited on");

    let note = DelegationNote::Blocked { thread: asking.clone(), why: "it raised an ask".into() };
    assert_eq!(w.hub(Command::HubDelegation(Delegation { note })).unwrap().output, Output::Done);
    assert!(told_text(&w, &boss).contains(asking.as_str()));

    let turn = thread(&w, &failing).turn;
    let fail = w.hub(Command::HubTurnEnd(TurnEnd { thread: failing.clone(), turn, how: HowEnded::Failed, reason: Some("the build broke".into()) })).unwrap();
    assert!(!events_of(&fail.events, EventKind::ThreadResumeQueued).is_empty() || thread(&w, &boss).state == ThreadState::Running);
    let said = told_text(&w, &boss);
    assert!(said.contains(failing.as_str()) && said.contains("failed"), "{said}");

    // Without `wake_on_blocked`, a block is skipped.
    let Desk { mut w, boss, .. } = desk();
    let quiet: ThreadId = made(&delegate(&mut w, &boss, "Quiet", None, Some("Go.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&quiet], false, None).unwrap();
    let note = DelegationNote::Blocked { thread: quiet, why: "it raised an ask".into() };
    assert!(matches!(w.hub(Command::HubDelegation(Delegation { note })).unwrap().output, Output::Skipped { .. }));
}

#[test]
fn a_wait_that_times_out_wakes_the_parent_with_where_each_stands() {
    let Desk { mut w, boss, .. } = desk();
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&slow], false, Some(60_000)).unwrap();
    assert_eq!(thread(&w, &boss).helper_wait_until, Some(w.now + 60_000));
    let early = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    assert!(matches!(early.output, Output::Skipped { .. }), "{:?}", early.output);
    w.pass(61_000);
    let due = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let said = told_text(&w, &boss);
    assert!(said.contains("timed out") && said.contains(slow.as_str()), "{said}");
    let row = thread(&w, &boss);
    assert_eq!(row.helper_wait_until, None);
    assert_eq!(row.waits_on_helpers, vec![slow], "still waited on");
    // Out of range is refused.
    let me = w.member();
    assert!(wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[], false, Some(0)).is_err());
}

#[test]
fn a_report_carries_verified_settlement_facts_with_and_without_git() {
    // Not a Git project: files and closed items, no Git line.
    let Desk { mut w, boss, item, .. } = desk();
    let writer: ThreadId = made(&delegate(&mut w, &boss, "The writer", Some(&item), Some("Write.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&writer], false, None).unwrap();
    let turn = thread(&w, &writer).turn.expect("it runs");
    let facts = SettlementFacts { changed_files: vec!["notes/release.md".into()], ..Default::default() };
    w.hub(Command::HubDelegation(Delegation { note: DelegationNote::Settled { thread: writer.clone(), turn: turn.clone(), facts } })).unwrap();
    assert_eq!(thread(&w, &writer).settlement.and_then(|f| f.turn), Some(turn));
    w.ok(World::agent(&writer), Command::ItemClose(ItemClose { retention_sources: Default::default(), item: item.clone(), proof: ProofOf::Manual { note: "written".into() }, version: None, epoch: None, result: None, tags: Vec::new() }));
    runs_through(&mut w, &writer);
    let said = told_text(&w, &boss);
    assert!(said.contains("changed_files=[notes/release.md]"), "{said}");
    assert!(said.contains(&format!("closed_items=[{item}]")), "{said}");
    assert!(!said.contains("git:") && !said.contains("uncommitted"), "{said}");

    // A Git working folder with uncommitted edits: a clear warning.
    let Desk { mut w, boss, .. } = desk();
    let coder: ThreadId = made(&delegate(&mut w, &boss, "The coder", None, Some("Fix it.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&coder], false, None).unwrap();
    let turn = thread(&w, &coder).turn.expect("it runs");
    let git = GitSettlementFacts { branch: Some("wip/fix".into()), head_sha: Some("abc123".into()), dirty: true, untracked_count: 2 };
    let facts = SettlementFacts { changed_files: vec!["src/lib.rs".into()], git: Some(git), ..Default::default() };
    w.hub(Command::HubDelegation(Delegation { note: DelegationNote::Settled { thread: coder.clone(), turn, facts } })).unwrap();
    runs_through(&mut w, &coder);
    let said = told_text(&w, &boss);
    assert!(said.contains("git: branch=wip/fix, head=abc123, dirty=true, untracked=2"), "{said}");
    assert!(said.contains("Warning: working folder has uncommitted changes (branch=wip/fix, dirty=true, untracked=2)"), "{said}");
    // Facts for a turn that is not the thread's are skipped.
    let stale = DelegationNote::Settled { thread: coder.clone(), turn: TurnId::from_ulid(ulid::Ulid::from_parts(1, 1)), facts: SettlementFacts::default() };
    assert!(matches!(w.hub(Command::HubDelegation(Delegation { note: stale })).unwrap().output, Output::Skipped { .. }));
}

/// P2-1: naming a settled thread again never tells the parent of the same
/// turn twice, nor wakes it, and `any` never loops on it.
#[test]
fn naming_a_settled_thread_again_tells_nothing_new() {
    for mode in [HelperWaitMode::Each, HelperWaitMode::Any, HelperWaitMode::All] {
        let Desk { mut w, boss, .. } = desk();
        let done: ThreadId = made(&delegate(&mut w, &boss, "Done", None, Some("Quick.")).unwrap());
        let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long.")).unwrap());
        runs_through(&mut w, &done);
        wait_on(&mut w, World::agent(&boss), None, mode, &[&done], false, None).unwrap();
        let first = told_text(&w, &boss);
        assert!(first.contains(done.as_str()), "{mode:?}: {first}");
        wait_on(&mut w, World::agent(&boss), None, mode, &[&done, &slow], false, None).unwrap();
        let again = told_text(&w, &boss);
        assert_eq!(again.matches(done.as_str()).count(), first.matches(done.as_str()).count(), "{mode:?}: told twice: {again}");
        assert_eq!(thread(&w, &boss).waits_on_helpers, vec![slow.clone()], "{mode:?}: the running one is still joined");
    }
}

/// What sets a waiting thread up.
type SetUp = fn(&mut World, &ThreadId, &ProjectId);

/// P2-2: a thread between turns that still waits on something (a wake, a
/// board watch, a board schedule, a job, an open ask) is not settled: it is
/// joined, and its real end tells the parent.
#[test]
fn a_thread_between_turns_that_still_waits_is_joined_not_reported() {
    let cases: [(&str, SetUp); 5] = [
        ("a wake", |w, t, _| {
            w.ok(World::agent(t), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: t.clone() }, due_at: Some(w.now + HOUR), event: None }));
        }),
        ("a board watch", |w, t, p| {
            w.ok(World::agent(t), json_command("board.watch", serde_json::json!({ "project": p })));
        }),
        ("a board schedule", |w, t, p| {
            w.ok(World::agent(t), json_command("board.schedule", serde_json::json!({ "project": p, "body": "Check the verdict", "in": 600, "wake_only": true })));
        }),
        ("a job", |w, t, _| {
            w.ok(
                w.member(),
                Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
            );
            w.ok(World::agent(t), Command::JobStart(JobStart { secrets: Default::default(), id: None, thread: t.clone(), command: "make test".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end: None, node: None, folder: None }));
        }),
        ("an open ask", |w, t, _| {
            w.ok(
                World::agent(t),
                json_command(
                    "ask.raise",
                    serde_json::json!({
                        "title": "Which branch to build",
                        "context": "The build can run on either branch and the choice decides which fix ships first.",
                        "parts": [{ "kind": "choice", "question": "Which?", "options": [
                            { "id": "a", "label": "A", "consequence": "Builds A." },
                            { "id": "b", "label": "B", "consequence": "Builds B." }
                        ] }]
                    }),
                ),
            );
        }),
    ];
    for (what, set_up) in cases {
        let Desk { mut w, boss, .. } = desk();
        let project = thread(&w, &boss).project.unwrap();
        let child: ThreadId = made(&delegate(&mut w, &boss, "Waiting", None, Some("Start the build.")).unwrap());
        set_up(&mut w, &child, &project);
        runs_through(&mut w, &child);
        wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&child], false, None).unwrap_or_else(|err| panic!("{what}: {err:?}"));
        assert!(told_text(&w, &boss).is_empty(), "{what}: told finished while it still waits");
        assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()], "{what}: joined");
    }
}

/// P2-2: under `wake_on_blocked`, a thread already blocked when the wait
/// is set is told at once, and still waited on.
#[test]
fn a_thread_already_blocked_is_told_at_once_under_wake_on_blocked() {
    let Desk { mut w, boss, outcome, .. } = desk();
    let (second, _) = w.file(w.member(), item_under(&outcome, "Translate the notes"));
    let child: ThreadId = made(&delegate(&mut w, &boss, "Translator", Some(&second), Some("Translate.")).unwrap());
    w.ok(World::agent(&child), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: second.clone(), reason: "the glossary is missing".into(), epoch: None }));
    assert!(told_text(&w, &boss).is_empty(), "nobody waits yet");
    wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&child], true, None).unwrap();
    let said = told_text(&w, &boss);
    assert!(said.contains("is blocked") && said.contains("the glossary is missing"), "{said}");
    assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child]);
}

// ------------------------------------- HC-O1 FU: residuals R-1, R-3, M-2/4/8

fn clear_wait(w: &mut World, by: Actor, thread: Option<&ThreadId>) -> Result<Applied, Rejected> {
    w.send(
        by,
        Command::ThreadWaitHelpers(ThreadWaitHelpers { thread: thread.cloned(), mode: None, indefinite: None, helpers: Vec::new(), clear: true, wake_on_blocked: false, timeout_ms: None }),
    )
}

/// A thread at rest is given a message by the member, and its turn runs
/// through: it takes it and ends.
fn runs_again(w: &mut World, thread: &ThreadId, text: &str) -> Applied {
    starts_again(w, thread, text);
    runs_through(w, thread)
}

/// A thread at rest is given a message by the member, and its turn starts.
fn starts_again(w: &mut World, thread: &ThreadId, text: &str) {
    let row = self::thread(w, thread);
    if row.turn.is_none() && row.queued.is_empty() {
        let me = w.member();
        w.ok(me, Command::ThreadSend(ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None }));
    }
    if self::thread(w, thread).turn.is_none() {
        w.hub(wants(thread)).unwrap();
    }
}

/// The hub's probe of the turn `thread` runs: the files it changed.
fn settle_files(w: &mut World, thread: &ThreadId, files: &[&str]) {
    let turn = self::thread(w, thread).turn.expect("it runs");
    let facts = SettlementFacts { changed_files: files.iter().map(|file| (*file).to_owned()).collect(), ..Default::default() };
    w.hub(Command::HubDelegation(Delegation { note: DelegationNote::Settled { thread: thread.clone(), turn, facts } })).unwrap();
}

/// The thread sets itself a wake an hour on.
fn wakes_later(w: &mut World, thread: &ThreadId) {
    let due = w.now + HOUR;
    w.ok(World::agent(thread), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: thread.clone() }, due_at: Some(due), event: None }));
}

/// Its pending wake is cancelled, by the member: no turn comes of it.
fn wake_cancelled(w: &mut World) -> Applied {
    let wake = w.store.all::<Wake>().unwrap().into_iter().find(|wake| wake.state == WakeState::Pending).expect("a pending wake").id;
    let me = w.member();
    w.ok(me, Command::WakeCancel(OnWake { wake }))
}

fn blocking_ask(w: &mut World, thread: &ThreadId) -> AskId {
    w.ok(
        World::agent(thread),
        json_command(
            "ask.raise",
            serde_json::json!({
                "title": "Which branch to build",
                "context": "The build can run on either branch and the choice decides which fix ships first.",
                "blocking": true,
                "parts": [{ "kind": "choice", "question": "Which?", "options": [
                    { "id": "a", "label": "A", "consequence": "Builds A." },
                    { "id": "b", "label": "B", "consequence": "Builds B." }
                ] }]
            }),
        ),
    );
    w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.thread.as_ref() == Some(thread) && ask.state == AskState::Open).expect("its ask").id
}

/// R-1: the parent waits first; the thread it started ends its first turn
/// with a wake still pending. It stays joined, its turn is not marked
/// told, and nothing is said; once its wake goes, with nothing left out,
/// it is reported once.
#[test]
fn a_delegated_thread_that_ends_a_turn_with_work_out_stays_joined_until_it_settles() {
    for mode in [HelperWaitMode::All, HelperWaitMode::Each, HelperWaitMode::Any] {
        let Desk { mut w, boss, .. } = desk();
        let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
        ended(&mut w, &boss);
        let me = w.member();
        wait_on(&mut w, me, Some(&boss), mode, &[&child], false, None).unwrap();
        w.ok(World::agent(&child), Command::WakeSet(WakeSet { id: None, target: WakeTarget::Thread { thread: child.clone() }, due_at: Some(w.now + HOUR), event: None }));
        let first = runs_through(&mut w, &child);
        assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "{mode:?}: woken while its child still waits");
        assert!(told_text(&w, &boss).is_empty(), "{mode:?}: told while its child still waits");
        let row = thread(&w, &boss);
        assert_eq!(row.waits_on_helpers, vec![child.clone()], "{mode:?}: still joined");
        let turn = thread(&w, &child).last_turn.expect("it ran").turn;
        assert!(!row.helper_turns_told.contains(&turn), "{mode:?}: its unsettled turn is not marked told");

        // Its wake let go with no turn of its own, nothing is left out: it
        // has settled, and is reported at once (R2 of
        // `itm_01MA9EFKDDQANQZVBTVP4HY2J5`).
        let wake = w.store.all::<Wake>().unwrap().into_iter().find(|wake| wake.state == WakeState::Pending).expect("its wake").id;
        let cancelled = w.ok(World::agent(&child), Command::WakeCancel(OnWake { wake }));
        assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "{mode:?}");
        assert!(thread(&w, &boss).helper_turns_told.contains(&turn), "{mode:?}: its settled turn is told");
        let said = told_text(&w, &boss);
        assert_eq!(said.matches(child.as_str()).count(), 1, "{mode:?}: told once: {said}");
        assert!(said.contains("finished"), "{mode:?}: {said}");
        assert!(thread(&w, &boss).waits_on_helpers.is_empty(), "{mode:?}");
    }
}

/// R-1 and R-3: waiting first under `wake_on_blocked`, a thread whose turn
/// ends blocked on its ask is told as blocked once, and still waited on;
/// the hub's word of the same ask and a wait set again tell nothing more;
/// once the ask is gone, its settled end is reported.
#[test]
fn a_turn_that_ends_blocked_is_told_once_and_its_settled_end_is_reported() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Asking one", None, Some("Ask first.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&child], true, None).unwrap();
    let ask = blocking_ask(&mut w, &child);
    runs_through(&mut w, &child);
    let said = told_text(&w, &boss);
    assert_eq!(said.matches("is blocked").count(), 1, "{said}");
    assert!(said.contains(child.as_str()) && said.contains(ask.as_str()) && !said.contains("finished"), "{said}");
    let row = thread(&w, &boss);
    assert_eq!(row.waits_on_helpers, vec![child.clone()], "still joined");
    assert!(row.helper_blocks_told.contains(&format!("ask:{ask}")), "{:?}", row.helper_blocks_told);

    let note = DelegationNote::Blocked { thread: child.clone(), why: format!("it raised an ask (\u{201c}Which branch to build\u{201d}, {ask})") };
    assert!(matches!(w.hub(Command::HubDelegation(Delegation { note })).unwrap().output, Output::Skipped { .. }), "the hub's word of the same ask wakes nothing");
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&child], true, None).unwrap();
    assert_eq!(told_text(&w, &boss).matches("is blocked").count(), 1, "a wait set again tells the same block nothing more");

    w.ok(me, json_command("ask.withdraw", serde_json::json!({ "ask": ask })));
    runs_again(&mut w, &child, "Pick A and build.");
    let said = told_text(&w, &boss);
    assert!(said.contains("finished"), "{said}");
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());
}

/// R-3: waiting again while a thread is still stuck on the same item wakes
/// nothing; a new word that it is stuck wakes once.
#[test]
fn waiting_again_on_the_same_block_wakes_nothing_and_a_new_block_wakes_once() {
    let Desk { mut w, boss, outcome, .. } = desk();
    let (second, _) = w.file(w.member(), item_under(&outcome, "Translate the notes"));
    let child: ThreadId = made(&delegate(&mut w, &boss, "Translator", Some(&second), Some("Translate.")).unwrap());
    w.ok(World::agent(&child), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: second.clone(), reason: "the glossary is missing".into(), epoch: None }));
    ended(&mut w, &boss);
    let me = w.member();
    let blocked = |w: &World| told_text(w, &boss).matches("is blocked").count();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&child], true, None).unwrap();
    assert_eq!(blocked(&w), 1);
    for mode in [HelperWaitMode::All, HelperWaitMode::Each] {
        let again = wait_on(&mut w, me.clone(), Some(&boss), mode, &[&child], true, None).unwrap();
        assert!(events_of(&again.events, EventKind::ThreadResumeQueued).is_empty(), "{mode:?}");
        assert_eq!(blocked(&w), 1, "{mode:?}: the same block is told once");
    }
    w.pass(1_000);
    w.ok(World::agent(&child), Command::ItemStuck(ItemStuck { retention_sources: Default::default(), item: second.clone(), reason: "the style guide is missing".into(), epoch: None }));
    assert_eq!(blocked(&w), 2, "a new word that it is stuck is a new block");
    assert!(told_text(&w, &boss).contains("the style guide is missing"));
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child], true, None).unwrap();
    assert_eq!(blocked(&w), 2);
    let told = thread(&w, &boss).helper_blocks_told;
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told.iter().all(|key| key.starts_with(&format!("stuck:{second}:"))), "{told:?}");
}

/// M-2: a snooze never runs a thread again: a finished thread that is
/// snoozed settles its parent's join, whether the wait came first or not.
#[test]
fn a_finished_thread_that_is_snoozed_settles_the_join() {
    // The wait first: its end is told.
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Sleeper", None, Some("Go.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&child], false, None).unwrap();
    w.ok(me.clone(), Command::ThreadSnooze(ThreadSnooze { thread: child.clone(), until: Some(w.now + HOUR) }));
    let over = runs_through(&mut w, &child);
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_text(&w, &boss).contains("finished"));
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());

    // Finished and snoozed before the wait: reported at once, never joined.
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Sleeper", None, Some("Go.")).unwrap());
    runs_through(&mut w, &child);
    let me = w.member();
    w.ok(me, Command::ThreadSnooze(ThreadSnooze { thread: child.clone(), until: Some(w.now + HOUR) }));
    wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&child], false, None).unwrap();
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());
    assert!(told_text(&w, &boss).contains("finished"));
}

/// M-4: a thread it started that never ran but holds a live claim on an
/// open item (the hub's watchdog starts it) is joined; its end is told.
/// One that never ran and holds nothing is still refused.
#[test]
fn an_unstarted_thread_holding_a_claim_is_joined() {
    let Desk { mut w, boss, item, .. } = desk();
    let worker: ThreadId = made(&delegate(&mut w, &boss, "The writer", Some(&item), None).unwrap());
    let row = thread(&w, &worker);
    assert!(row.last_turn.is_none() && row.turn.is_none() && row.queued.is_empty(), "never ran: {row:?}");
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&worker], false, None).unwrap();
    assert_eq!(thread(&w, &boss).waits_on_helpers, vec![worker.clone()]);
    let over = runs_again(&mut w, &worker, "Claimed item: write the notes.");
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1);
    assert!(told_text(&w, &boss).contains(worker.as_str()));

    let idle: ThreadId = made(&delegate(&mut w, &boss, "Holds nothing", None, None).unwrap());
    let refused = wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&idle], false, None).unwrap_err();
    assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
}

/// M-8: an answer that waited for the last of all is not lost to a
/// `clear`: naming that thread again reports it.
#[test]
fn clearing_a_wait_never_loses_an_answer_that_waited_for_the_last() {
    let Desk { mut w, boss, .. } = desk();
    let done: ThreadId = made(&delegate(&mut w, &boss, "Done", None, Some("Quick task.")).unwrap());
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&done, &slow], false, None).unwrap();
    runs_through(&mut w, &done);
    assert_eq!(thread(&w, &boss).helper_answers_pending, vec![done.clone()], "waits for the last");
    assert!(told_text(&w, &boss).is_empty());
    clear_wait(&mut w, me.clone(), Some(&boss)).unwrap();
    let row = thread(&w, &boss);
    assert!(row.helper_answers_pending.is_empty());
    let turn = thread(&w, &done).last_turn.expect("it ran").turn;
    assert!(!row.helper_turns_told.contains(&turn), "an answer never told is not marked told");
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&done], false, None).unwrap();
    let said = told_text(&w, &boss);
    assert!(said.contains(done.as_str()) && said.contains("finished"), "{said}");
}

// ------------------------------------------------ HC-O1 FU: Step 4 fixes

/// P2-2: a turn that ended with work still out was not told; what it
/// changed is told with the end that is, whether that last turn changed
/// files of its own (carried forward, in order, each once) or none (the
/// hub keeps no facts for it).
#[test]
fn the_report_of_a_later_turn_names_the_files_an_untold_turn_changed() {
    for last_changes in [false, true] {
        let Desk { mut w, boss, .. } = desk();
        let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Edit, then build.")).unwrap());
        ended(&mut w, &boss);
        let me = w.member();
        wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child], false, None).unwrap();
        settle_files(&mut w, &child, &["src/lib.rs", "docs/Final Draft.md"]);
        wakes_later(&mut w, &child);
        runs_through(&mut w, &child);
        assert!(told_text(&w, &boss).is_empty(), "{last_changes}: still joined");
        // Its next turn starts before its wake goes: no quiet settle in
        // between (that is reported at once, R2).
        starts_again(&mut w, &child, "Wrap up.");
        let _ = wake_cancelled(&mut w);
        if last_changes {
            settle_files(&mut w, &child, &["src/main.rs", "src/lib.rs"]);
        }
        runs_through(&mut w, &child);
        let said = told_text(&w, &boss);
        let files = if last_changes { "changed_files=[src/lib.rs, docs/Final Draft.md, src/main.rs]" } else { "changed_files=[src/lib.rs, docs/Final Draft.md]" };
        assert!(said.contains("finished") && said.contains(files), "{last_changes}: {said}");
    }

    // A turn its parent was told of is never carried into the next.
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Writer", None, Some("Write.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    settle_files(&mut w, &child, &["notes/one.md"]);
    runs_through(&mut w, &child);
    assert!(told_text(&w, &boss).contains("changed_files=[notes/one.md]"));
    starts_again(&mut w, &child, "One more thing.");
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    settle_files(&mut w, &child, &["notes/two.md"]);
    runs_through(&mut w, &child);
    let said = told_text(&w, &boss);
    assert_eq!(said.matches("notes/one.md").count(), 1, "{said}");
    assert!(said.contains("changed_files=[notes/two.md]"), "{said}");
}

/// P2-3, since R2 of `itm_01MA9EFKDDQANQZVBTVP4HY2J5`: a joined thread
/// whose work goes with no turn (its wake is cancelled) is reported at
/// once, and is waited on no more; waiting on it again tells nothing new.
#[test]
fn a_joined_thread_whose_work_goes_quietly_is_reported_at_once_and_never_again() {
    for mode in [HelperWaitMode::All, HelperWaitMode::Each] {
        let Desk { mut w, boss, .. } = desk();
        let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
        ended(&mut w, &boss);
        let me = w.member();
        wait_on(&mut w, me.clone(), Some(&boss), mode, &[&child], false, None).unwrap();
        wakes_later(&mut w, &child);
        runs_through(&mut w, &child);
        assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()], "{mode:?}");
        let cancelled = wake_cancelled(&mut w);
        assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "{mode:?}: woken at once");
        let again = wait_on(&mut w, me.clone(), Some(&boss), mode, &[&child], false, None).unwrap();
        assert!(events_of(&again.events, EventKind::ThreadResumeQueued).is_empty(), "{mode:?}: told already");
        let said = told_text(&w, &boss);
        assert_eq!(said.matches(child.as_str()).count(), 1, "{mode:?}: {said}");
        assert!(said.contains("finished"), "{mode:?}: {said}");
        let row = thread(&w, &boss);
        assert!(row.waits_on_helpers.is_empty() && row.helper_answers_pending.is_empty(), "{mode:?}: {row:?}");
        wait_on(&mut w, me, Some(&boss), mode, &[&child], false, None).unwrap();
        assert_eq!(told_text(&w, &boss).matches(child.as_str()).count(), 1, "{mode:?}: told once");
    }
}

/// P2-3: a wait that times out after a joined thread's work went with no
/// turn reports it as settled and waits on it no more.
#[test]
fn a_timed_out_wait_reports_a_thread_that_settled_quietly_and_lets_it_go() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child, &slow], false, Some(60_000)).unwrap();
    wakes_later(&mut w, &child);
    runs_through(&mut w, &child);
    let _ = wake_cancelled(&mut w);
    w.pass(61_000);
    let due = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let said = told_text(&w, &boss);
    assert!(said.contains(child.as_str()) && said.contains("finished"), "{said}");
    assert!(said.contains("timed out with 1 still not settled") && said.contains(slow.as_str()), "{said}");
    let row = thread(&w, &boss);
    assert_eq!(row.waits_on_helpers, vec![slow.clone()], "only the one still at work stays joined");
    let turn = thread(&w, &child).last_turn.expect("it ran").turn;
    assert!(row.helper_turns_told.contains(&turn));

    // With none left at work, the wait is over.
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child], true, Some(60_000)).unwrap();
    wakes_later(&mut w, &child);
    runs_through(&mut w, &child);
    // R2: its quiet settle wakes the parent at once; nothing is left to
    // time out.
    let cancelled = wake_cancelled(&mut w);
    assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "woken at once");
    assert!(thread(&w, &boss).helper_wait_until.is_none(), "nothing left to time out");
    w.pass(61_000);
    w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    let said = told_text(&w, &boss);
    assert!(said.contains("finished") && !said.contains("still not settled"), "{said}");
    let row = thread(&w, &boss);
    assert!(row.waits_on_helpers.is_empty() && !row.helper_wake_on_blocked && row.helper_wait_until.is_none(), "{row:?}");
}

/// Minor 6: a never-ran thread is joined on its claim only where the hub's
/// watchdog would start it: not on an item that waits on another.
#[test]
fn an_unstarted_thread_is_joined_only_on_a_claim_the_watchdog_starts() {
    let Desk { mut w, boss, outcome, item } = desk();
    let first = ItemFile { waits_on: vec![NewWait { on: WaitOn::Item { item: item.clone() }, stuck_after: None, when: None, on_skip: OnSkip::default() }], ..item_under(&outcome, "Translate the notes") };
    let (waiting, _) = w.file(w.member(), first);
    assert!(!w.item(&waiting).waits_on.is_empty(), "it waits on the notes");
    // A claim on it may be refused outright; one that stands joins nothing.
    if let Ok(applied) = delegate(&mut w, &boss, "Translator", Some(&waiting), None) {
        let worker: ThreadId = made(&applied);
        assert_eq!(w.item(&waiting).claim.map(|claim| claim.thread), Some(worker.clone()));
        let refused = wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&worker], false, None).unwrap_err();
        assert!(matches!(refused, Rejected::Conflict { .. }), "{refused:?}");
    }
    // The same thread on a claim that waits on nothing is joined.
    let worker: ThreadId = made(&delegate(&mut w, &boss, "The writer", Some(&item), None).unwrap());
    wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&worker], false, None).unwrap();
    assert!(thread(&w, &boss).waits_on_helpers.contains(&worker));
}

/// FU2 P2-A, since #35201 Step 4 (P2-1): a thread it waits on that is
/// archived is let go at once, not left to the wait's timeout; one still
/// at work beside it is still timed out and named.
#[test]
fn a_thread_archived_while_waited_on_is_let_go_at_once_and_the_timeout_names_the_rest() {
    for mixed in [false, true] {
        let Desk { mut w, boss, .. } = desk();
        let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
        let slow: Option<ThreadId> = mixed.then(|| made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap()));
        ended(&mut w, &boss);
        let me = w.member();
        let waited: Vec<&ThreadId> = std::iter::once(&child).chain(slow.as_ref()).collect();
        wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &waited, false, Some(60_000)).unwrap();
        let archived = w.ok(me, Command::ThreadArchive(OnThread { thread: child.clone() }));
        // R3: the last one it waited on, archived by the member, wakes it
        // told so; one still at work beside it under `all` wakes nothing yet.
        let woke = events_of(&archived.events, EventKind::ThreadResumeQueued).len();
        assert_eq!(woke, usize::from(!mixed), "mixed={mixed}: {:?}", archived.events);
        let said = told_text(&w, &boss);
        assert_eq!(said.contains("was archived; no longer waited on"), !mixed, "mixed={mixed}: {said}");
        let row = thread(&w, &boss);
        assert!(!row.waits_on_helpers.contains(&child), "mixed={mixed}: archiving it lets go of the join: {row:?}");
        match &slow {
            Some(slow) => {
                assert_eq!(row.waits_on_helpers, vec![slow.clone()]);
                w.pass(61_000);
                let due = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
                assert_eq!(events_of(&due.events, EventKind::ThreadResumeQueued).len(), 1, "the parent is woken by the timeout");
                let said = told_text(&w, &boss);
                assert!(said.contains("timed out with 1 still not settled") && said.contains(slow.as_str()), "{said}");
                assert!(!said.contains(child.as_str()), "the archived one was let go already: {said}");
                assert_eq!(thread(&w, &boss).waits_on_helpers, vec![slow.clone()]);
            }
            None => assert!(row.waits_on_helpers.is_empty() && row.helper_wait_until.is_none(), "nothing left to time out: {row:?}"),
        }
    }
}

/// FU2 Minor 1, since R2 of `itm_01MA9EFKDDQANQZVBTVP4HY2J5`: waiting for
/// any one, a thread that settles quietly ends the wait at once (no longer
/// at its timeout): the rest are let go, and one ending later wakes
/// nothing more.
#[test]
fn a_wait_for_any_ends_at_once_on_one_that_settles_quietly() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Any, &[&child, &slow], false, Some(60_000)).unwrap();
    wakes_later(&mut w, &child);
    runs_through(&mut w, &child);
    assert!(thread(&w, &boss).waits_on_helpers.contains(&child), "work still out: joined");
    let cancelled = wake_cancelled(&mut w);
    assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "woken at once");
    w.pass(61_000);
    let due = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    assert!(matches!(due.output, Output::Skipped { .. }), "nothing left to time out: {:?}", due.output);
    let said = told_text(&w, &boss);
    assert!(said.contains(child.as_str()) && said.contains("finished"), "{said}");
    let row = thread(&w, &boss);
    assert!(row.waits_on_helpers.is_empty() && !row.helper_wait_armed && row.helper_wait_until.is_none(), "{row:?}");
    let later = runs_through(&mut w, &slow);
    assert!(events_of(&later.events, EventKind::ThreadResumeQueued).is_empty(), "no second first-to-settle wake");
}

/// FU2 P2-B: an item whose waits are all resolved waits on nothing: a
/// thread that never ran, holding its claim, is joined.
#[test]
fn an_unstarted_thread_is_joined_on_a_claim_whose_waits_are_all_resolved() {
    let Desk { mut w, boss, outcome, item } = desk();
    let first = ItemFile { waits_on: vec![NewWait { on: WaitOn::Item { item: item.clone() }, stuck_after: None, when: None, on_skip: OnSkip::default() }], ..item_under(&outcome, "Translate the notes") };
    let (waiting, _) = w.file(w.member(), first);
    let me = w.member();
    w.ok(me, Command::ItemWait(ItemWait { item: waiting.clone(), on: Vec::new(), replace: true }));
    let row = w.item(&waiting);
    assert!(!row.waits_on.is_empty() && row.open_waits().next().is_none(), "{:?}", row.waits_on);
    let worker: ThreadId = made(&delegate(&mut w, &boss, "Translator", Some(&waiting), None).unwrap());
    assert_eq!(w.item(&waiting).claim.map(|claim| claim.thread), Some(worker.clone()));
    wait_on(&mut w, World::agent(&boss), None, HelperWaitMode::All, &[&worker], false, None).unwrap();
    assert!(thread(&w, &boss).waits_on_helpers.contains(&worker));
}

// ------------- itm_01MA9EFKDDQANQZVBTVP4HY2J5 R2: work that goes quietly

/// What clears the last work a joined thread has out, with no turn of its
/// own: the command's result.
type Clear = fn(&mut World, &ThreadId) -> Applied;

/// The boat.dev provider a thread's jobs run on.
fn boat(w: &mut World) {
    let me = w.member();
    w.ok(
        me,
        Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: Default::default() }),
    );
}

/// `thread` starts a job; `notify_on_end` as given.
fn job_of(w: &mut World, thread: &ThreadId, notify_on_end: Option<bool>) -> JobId {
    made(&w.ok(World::agent(thread), Command::JobStart(JobStart { secrets: Default::default(), id: None, thread: thread.clone(), command: "make test".into(), place: None, sandbox: Some(JobSandbox::default()), notify_on_end, node: None, folder: None })))
}

/// The thread's only job ends, done.
fn job_done(w: &mut World, thread: &ThreadId) -> Applied {
    let job = w.store.all::<Job>().unwrap().into_iter().find(|job| job.thread == *thread).expect("its job").id;
    w.hub(Command::HubJobState(JobStateSet { job, state: JobState::Done, exit_code: Some(0), reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false })).unwrap()
}

/// R2: a joined thread whose last work goes with no turn of its own (its
/// work held let go, a job that tells it nothing ended, its wake
/// cancelled, its board watch removed, its board schedule cancelled, its
/// ask withdrawn) has settled: its parent at rest is woken at once, told
/// of its last turn once, and waits on it no more.
#[test]
fn a_joined_thread_whose_last_work_goes_quietly_wakes_its_parent_at_once() {
    let cases: [(&str, SetUp, Clear); 6] = [
        (
            "work held",
            |w, t, _| {
                w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
            },
            |w, t| w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: t.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap(),
        ),
        (
            "a job that tells it nothing",
            |w, t, _| {
                boat(w);
                job_of(w, t, Some(false));
            },
            job_done,
        ),
        (
            "a wake",
            |w, t, _| wakes_later(w, t),
            |w, _| wake_cancelled(w),
        ),
        (
            "a board watch",
            |w, t, p| {
                w.ok(World::agent(t), json_command("board.watch", serde_json::json!({ "project": p })));
            },
            |w, t| {
                let watch = w.store.all::<BoardWatch>().unwrap().into_iter().find(|watch| watch.thread == *t).expect("its watch").id;
                w.ok(World::agent(t), json_command("board.unwatch", serde_json::json!({ "watch": watch })))
            },
        ),
        (
            "a board schedule",
            |w, t, p| {
                w.ok(World::agent(t), json_command("board.schedule", serde_json::json!({ "project": p, "body": "Check the verdict", "in": 600, "wake_only": true })));
            },
            |w, t| {
                let schedule = w.store.all::<BoardSchedule>().unwrap().into_iter().find(|row| row.by == *t).expect("its schedule").id;
                w.ok(World::agent(t), json_command("board.schedule_cancel", serde_json::json!({ "schedule": schedule })))
            },
        ),
        (
            "an open ask",
            |w, t, _| {
                w.ok(
                    World::agent(t),
                    json_command(
                        "ask.raise",
                        serde_json::json!({
                            "title": "Which branch to build",
                            "context": "The build can run on either branch and the choice decides which fix ships first.",
                            "parts": [{ "kind": "choice", "question": "Which?", "options": [
                                { "id": "a", "label": "A", "consequence": "Builds A." },
                                { "id": "b", "label": "B", "consequence": "Builds B." }
                            ] }]
                        }),
                    ),
                );
            },
            |w, t| {
                let ask = w.store.all::<Ask>().unwrap().into_iter().find(|ask| ask.thread.as_ref() == Some(t) && ask.state == AskState::Open).expect("its ask").id;
                let me = w.member();
                w.ok(me, Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask, note: String::new() }))
            },
        ),
    ];
    for (what, set_up, clear) in cases {
        for mode in [HelperWaitMode::All, HelperWaitMode::Each] {
            let Desk { mut w, boss, .. } = desk();
            let project = thread(&w, &boss).project.unwrap();
            let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
            ended(&mut w, &boss);
            let me = w.member();
            wait_on(&mut w, me.clone(), Some(&boss), mode, &[&child], false, None).unwrap_or_else(|err| panic!("{what}: {err:?}"));
            set_up(&mut w, &child, &project);
            let first = runs_through(&mut w, &child);
            assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "{what} {mode:?}: work out, joined");
            assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()], "{what} {mode:?}");

            let cleared = clear(&mut w, &child);
            let woke = events_of(&cleared.events, EventKind::ThreadResumeQueued);
            assert_eq!(woke.len(), 1, "{what} {mode:?}: woken at once: {:?}", cleared.events);
            assert_eq!(woke[0].row.id, boss.as_str(), "{what} {mode:?}");
            let said = told_text(&w, &boss);
            assert_eq!(said.matches(child.as_str()).count(), 1, "{what} {mode:?}: {said}");
            assert!(said.contains("finished"), "{what} {mode:?}: {said}");
            let row = thread(&w, &boss);
            assert!(row.waits_on_helpers.is_empty(), "{what} {mode:?}: {row:?}");
            let turn = thread(&w, &child).last_turn.expect("it ran").turn;
            assert!(row.helper_turns_told.contains(&turn), "{what} {mode:?}");

            // Asking again tells nothing new.
            let again = wait_on(&mut w, me, Some(&boss), mode, &[&child], false, None).unwrap();
            assert!(events_of(&again.events, EventKind::ThreadResumeQueued).is_empty(), "{what} {mode:?}");
            assert_eq!(told_text(&w, &boss).matches(child.as_str()).count(), 1, "{what} {mode:?}: told once");
        }
    }
}

/// R2: a job whose end tells its thread (`notify_on_end`, the default)
/// leaves it joined as it ends: the turn its end wakes is what its parent
/// hears of, once.
#[test]
fn a_job_that_tells_its_thread_keeps_it_joined_until_the_turn_it_wakes_ends() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    boat(&mut w);
    job_of(&mut w, &child, None);
    runs_through(&mut w, &child);
    assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()], "the job is out: joined");

    let done = job_done(&mut w, &child);
    assert!(events_of(&done.events, EventKind::ThreadResumeQueued).is_empty(), "the job's end wakes its thread, not the parent: {:?}", done.events);
    assert!(told_text(&w, &boss).is_empty());
    assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()], "still joined");
    let row = thread(&w, &child);
    assert!(row.turn.is_some() || !row.queued.is_empty(), "its job's end wakes it: {row:?}");

    if thread(&w, &child).turn.is_none() {
        w.hub(wants(&child)).unwrap();
    }
    let over = runs_through(&mut w, &child);
    assert_eq!(events_of(&over.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", over.events);
    let said = told_text(&w, &boss);
    assert_eq!(said.matches(child.as_str()).count(), 1, "{said}");
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());
}

/// R2: work that goes while the joined thread still has other work out
/// (a second wake) settles nothing: the parent hears nothing until the
/// last goes.
#[test]
fn work_going_while_other_work_is_out_settles_nothing() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    wakes_later(&mut w, &child);
    w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: child.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    runs_through(&mut w, &child);

    let first = wake_cancelled(&mut w);
    assert!(events_of(&first.events, EventKind::ThreadResumeQueued).is_empty(), "work still held: {:?}", first.events);
    assert_eq!(thread(&w, &boss).waits_on_helpers, vec![child.clone()]);
    let last = w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: child.clone(), holds_work: false, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
    assert_eq!(events_of(&last.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", last.events);
    assert!(told_text(&w, &boss).contains(child.as_str()));
}

// ------------- itm_01MA9EFKDDQANQZVBTVP4HY2J5 Step 4: P2-2(a), M3, M4

/// The thread's running turn takes its message and fails.
fn fails_through(w: &mut World, thread: &ThreadId) -> Applied {
    if let Some(head) = head_message(w, thread) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
    let turn = self::thread(w, thread).turn;
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how: HowEnded::Failed, reason: Some("The provider refused the request".into()) })).unwrap()
}

/// P2-2(a): a thread whose last turn was told already (a failure is told at
/// once), named again while work of its is still out, then settling with
/// no turn of its own: it is let go, never told twice, and the answers
/// that waited for it as the last are told; the parent never strands.
#[test]
fn a_told_thread_named_again_that_settles_quietly_is_let_go_with_the_answers_that_waited() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    let other: ThreadId = made(&delegate(&mut w, &boss, "Writer", None, Some("Write the notes.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::All, &[&child, &other], false, None).unwrap();
    wakes_later(&mut w, &child);
    fails_through(&mut w, &child);
    let turn = thread(&w, &child).last_turn.expect("it ran").turn;
    let row = thread(&w, &boss);
    assert!(row.helper_turns_told.contains(&turn), "a failure is told at once: {row:?}");
    assert_eq!(row.waits_on_helpers, vec![other.clone()]);

    // Named again with its wake still out: joined again.
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child], false, None).unwrap();
    assert!(thread(&w, &boss).waits_on_helpers.contains(&child), "joined again: work still out");
    runs_through(&mut w, &other);
    assert!(told_text(&w, &boss).is_empty(), "waiting for the last");

    let cancelled = wake_cancelled(&mut w);
    assert_eq!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", cancelled.events);
    let said = told_text(&w, &boss);
    assert_eq!(said.matches(child.as_str()).count(), 1, "told once: {said}");
    assert_eq!(said.matches(other.as_str()).count(), 1, "the answer that waited: {said}");
    let row = thread(&w, &boss);
    assert!(row.waits_on_helpers.is_empty() && row.helper_answers_pending.is_empty(), "{row:?}");
}

/// A folder of a test's own, removed as it is dropped, a failing test's
/// too: a test's record on disk never outlives it.
struct OnDisk(std::path::PathBuf);

impl Drop for OnDisk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A desk whose record is a file, so a test can change a row behind the
/// record's back; its folder goes with the [`OnDisk`] beside it.
fn desk_on_disk(name: &str) -> (Desk, std::path::PathBuf, OnDisk) {
    let dir = std::env::temp_dir().join(format!("pill-helpers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let on_disk = OnDisk(dir.clone());
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    w.place("The office machine", 8);
    let launch = w.project("Spring launch");
    let workhorse = w.role("workhorse", |role| role.at_once = Some(6));
    let boss = w.thread_in(&launch, &workhorse, "The coordinator");
    assert_eq!(w.hub(wants(&boss)).unwrap().output, Output::Started);
    let outcome = w.outcome(&launch, "The launch");
    let (item, _) = w.file(w.member(), item_under(&outcome, "Write the release notes"));
    (Desk { w, boss, item, outcome }, path, on_disk)
}

/// A desk on disk leaves nothing behind once its test is done.
#[test]
fn a_desk_on_disk_is_removed_with_its_test() {
    let (desk, path, on_disk) = desk_on_disk("removed");
    let dir = path.parent().expect("its folder").to_path_buf();
    assert!(path.exists(), "{}", path.display());
    drop(desk);
    drop(on_disk);
    assert!(!dir.exists(), "{}", dir.display());
}

/// M3: work that went with no event the record reacts to (its wake gone
/// behind its back) is still found at the wait's timeout: the thread is
/// reported as settled and waited on no more (`helper_wait_timed_out`'s
/// own check, kept as defense in depth).
#[test]
fn a_timed_out_wait_still_finds_a_thread_whose_work_went_unseen() {
    let (Desk { mut w, boss, .. }, path, _on_disk) = desk_on_disk("timed-out-unseen");
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    let slow: ThreadId = made(&delegate(&mut w, &boss, "Slow", None, Some("Long task.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::All, &[&child, &slow], false, Some(60_000)).unwrap();
    wakes_later(&mut w, &child);
    runs_through(&mut w, &child);
    assert!(thread(&w, &boss).waits_on_helpers.contains(&child), "work out: joined");
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute("UPDATE r_wake SET state = 'cancelled', body = json_set(body, '$.state', 'cancelled') WHERE state = 'pending'", []).unwrap();
    drop(conn);
    assert!(thread(&w, &boss).waits_on_helpers.contains(&child), "nothing told the record");

    w.pass(61_000);
    let due = w.hub(Command::HubDelegation(Delegation { note: DelegationNote::WaitTimedOut { thread: boss.clone() } })).unwrap();
    assert_eq!(due.output, Output::Done);
    let said = told_text(&w, &boss);
    assert!(said.contains(child.as_str()) && said.contains("finished"), "{said}");
    assert!(said.contains("timed out with 1 still not settled") && said.contains(slow.as_str()), "{said}");
    let row = thread(&w, &boss);
    assert_eq!(row.waits_on_helpers, vec![slow.clone()]);
    let turn = thread(&w, &child).last_turn.expect("it ran").turn;
    assert!(row.helper_turns_told.contains(&turn));
}

/// M4: a thread that ran, joined while a message the hub put back waits in
/// its queue at rest (no turn of its own to take it), settles once the hub
/// takes that message out: its last turn is told.
#[test]
fn a_thread_that_ran_settles_once_its_last_queued_message_leaves_at_rest() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me, Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    wakes_later(&mut w, &child);
    runs_through(&mut w, &child);
    w.hub(Command::HubSteerFolded(SteerFolded { front: true, failed: true, ..SteerFolded::plain(child.clone(), "What happened: it failed to start".into(), Actor::Hub, Vec::new(), None) })).unwrap();
    let row = thread(&w, &child);
    assert!(row.turn.is_none() && row.queued.len() == 1, "at rest, the put-back waiting: {row:?}");
    let cancelled = wake_cancelled(&mut w);
    assert!(events_of(&cancelled.events, EventKind::ThreadResumeQueued).is_empty(), "a message still waits: {:?}", cancelled.events);

    let head = head_message(&w, &child).unwrap();
    let sent = w.hub(Command::HubQueuedSent(QueuedOne { thread: child.clone(), message: head })).unwrap();
    assert_eq!(events_of(&sent.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", sent.events);
    assert!(told_text(&w, &boss).contains(child.as_str()));
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());
}

/// M4: a delegated thread the member removes wakes its parent at rest,
/// told so in a delegated thread's words.
#[test]
fn a_removed_delegated_thread_wakes_its_parent_at_rest() {
    let Desk { mut w, boss, .. } = desk();
    let child: ThreadId = made(&delegate(&mut w, &boss, "Builder", None, Some("Start the build.")).unwrap());
    ended(&mut w, &boss);
    let me = w.member();
    wait_on(&mut w, me.clone(), Some(&boss), HelperWaitMode::Each, &[&child], false, None).unwrap();
    let removed = w.ok(me, Command::ThreadRemove(OnThread { thread: child.clone() }.into()));
    assert_eq!(events_of(&removed.events, EventKind::ThreadResumeQueued).len(), 1, "{:?}", removed.events);
    let said = told_text(&w, &boss);
    assert!(said.contains(&format!("Your delegated thread \u{201c}Builder\u{201d} ({child}) was removed; no longer waited on.")), "{said}");
    assert!(thread(&w, &boss).waits_on_helpers.is_empty());
}

fn json_command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}
