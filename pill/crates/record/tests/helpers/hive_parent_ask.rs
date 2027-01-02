//! A Hive thread that starts a helper and waits to be woken when it is
//! blocked is told of the helper's ask for Hive once, by itself: the ask is
//! its (`for_hive`), no check-in is opened beside it, and neither the hub's
//! word of the block, the helper's end nor the wait set again tells it a
//! second time (`itm_01MAT8RZW3PCJBPAN5JW6BTNT0`, `bugs/triage #78529`).
//!
//! Where it may not take the ask (a routine's run's doing, a member's
//! discussion, a turn that waits on the helper itself, one that would not
//! read it soon, one kept off the machine a job is for, an ask it raised
//! itself), the ask goes to a hidden check-in as any other does, and
//! the parent is not woken on it: that is Hive's already. A parent that is
//! no Hive, and an ask only the member answers, wake as before.
//!
//! Run with `cargo test -p pill-record --test helpers hive_parent_ask::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use serde_json::json;

fn row(w: &World, id: &ThreadId) -> Thread {
    w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
}

fn wants(thread: &ThreadId) -> Command {
    Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })
}

fn json_command(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// The thread's turn takes the message at its queue's head (as the hub hands
/// it) and ends.
fn runs_through(w: &mut World, thread: &ThreadId) -> Applied {
    if let Some(head) = row(w, thread).queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
    w.hub(Command::HubTurnEnded(OnThread { thread: thread.clone() })).unwrap()
}

/// What the hub told a thread that no turn of its took yet.
fn told_text(w: &World, of: &ThreadId) -> String {
    row(w, of).queued.into_iter().filter(|m| m.id.starts_with("told:") && matches!(m.by, Actor::Hub)).map(|m| m.text).collect::<Vec<_>>().join("\n")
}

fn hidden_threads(w: &World, project: &ProjectId) -> Vec<ThreadId> {
    w.store.all::<Thread>().unwrap().into_iter().filter(|t| t.project.as_ref() == Some(project) && t.origin.is_hidden_hub()).map(|t| t.id).collect()
}

/// A project on a machine with room for all.
fn office() -> (World, ProjectId) {
    let mut w = World::new();
    w.place("The office machine", 12);
    let project = w.project("Spring launch");
    (w, project)
}

/// A hidden Hive thread the hub opened, on a turn of its own.
fn coordinator(w: &mut World, project: &ProjectId) -> ThreadId {
    let mut create = new_thread(Some(project), "Hive check-in");
    create.role = Some(w.project_role(project, ProjectRole::Hive));
    create.origin = Some(ThreadOrigin::Hub { why: "Hive check-in".into(), hidden: true, scope: None });
    let thread: ThreadId = made(&w.hub(Command::ThreadCreate(create)).expect("the hub opens a Hive thread"));
    assert_eq!(w.hub(wants(&thread)).unwrap().output, Output::Started);
    assert!(!row(w, &thread).members_discussion(), "the premise: no discussion of the member's");
    thread
}

/// `boss` starts a thread that runs at once, claiming `item` if given.
fn delegate(w: &mut World, boss: &ThreadId, item: Option<&ItemId>) -> ThreadId {
    let mut create = new_thread(None, "The builder");
    create.claim_item = item.cloned();
    create.first_message = Some("Build it.".into());
    let child: ThreadId = made(&w.ok(World::agent(boss), Command::ThreadCreate(create)));
    assert_eq!(row(w, &child).state, ThreadState::Running, "the premise: it runs");
    child
}

/// `boss` waits on `helpers`, woken on a block.
fn waits_on(w: &mut World, boss: &ThreadId, helpers: &[&ThreadId]) -> Applied {
    w.ok(
        World::agent(boss),
        Command::ThreadWaitHelpers(ThreadWaitHelpers {
            thread: None,
            mode: Some(HelperWaitMode::All),
            indefinite: None,
            helpers: helpers.iter().map(|id| (*id).clone()).collect(),
            clear: false,
            wake_on_blocked: true,
            timeout_ms: None,
        }),
    )
}

/// `thread` raises a blocking ask made of `part`: what the hub wrote.
fn raises(w: &mut World, thread: &ThreadId, item: Option<&ItemId>, part: serde_json::Value) -> (Ask, Applied) {
    let mut args = json!({
        "title": "Which branch to build",
        "context": "The build can run on either branch and the choice decides which fix ships first.",
        "blocking": true,
        "parts": [part]
    });
    if let Some(item) = item {
        args["item"] = json!(item);
    }
    let applied = w.ok(World::agent(thread), json_command("ask.raise", args));
    let Output::Raised { ask } = &applied.output else { panic!("no ask was raised: {:?}", applied.output) };
    (w.ask(&ask.id), applied)
}

/// A question Hive may answer.
fn choice() -> serde_json::Value {
    json!({ "kind": "choice", "question": "Which?", "options": [
        { "id": "a", "label": "A", "consequence": "Builds A." },
        { "id": "b", "label": "B", "consequence": "Builds B." }
    ] })
}

/// One only the member answers.
fn spend() -> serde_json::Value {
    let mut part = PartKind::Spend.example();
    part["id"] = "p1".into();
    part
}

/// The hub's word that `child` is blocked on `ask`, as its runner gives it.
fn hub_says_blocked(w: &mut World, child: &ThreadId, ask: &Ask) -> Applied {
    let note = DelegationNote::Blocked { thread: child.clone(), why: format!("it raised an ask (\u{201c}{}\u{201d}, {})", ask.title, ask.id) };
    w.hub(Command::HubDelegation(Delegation { note })).unwrap()
}

fn woken(applied: &Applied) -> usize {
    events_of(&applied.events, EventKind::ThreadResumeQueued).len()
}

/// Nothing tells `boss` of `ask` again: not the hub's word of the block, not
/// the child's turn ending blocked, not the wait set again. What it was told
/// and what it keeps as told stay as they are.
fn told_no_more(w: &mut World, boss: &ThreadId, child: &ThreadId, ask: &Ask, what: &str) {
    let before = (told_text(w, boss), row(w, boss).helper_blocks_told);
    let said = hub_says_blocked(w, child, ask);
    assert!(matches!(said.output, Output::Skipped { .. }), "{what}: {:?}", said.output);
    let over = runs_through(w, child);
    let again = waits_on(w, boss, &[child]);
    for (by, applied) in [("the hub's word", &said), ("its end", &over), ("the wait again", &again)] {
        assert_eq!(woken(applied), 0, "{what}: {by} wakes nothing");
    }
    assert_eq!((told_text(w, boss), row(w, boss).helper_blocks_told), before, "{what}: told nothing more");
    assert_eq!(row(w, boss).waits_on_helpers, vec![child.clone()], "{what}: still joined");
}

/// The ask went to a hidden check-in of its own, and `boss` was not told.
fn went_to_a_check_in(w: &mut World, project: &ProjectId, boss: &ThreadId, ask: &Ask, before: &[ThreadId], what: &str) -> ThreadId {
    let hive = ask.for_hive.clone().unwrap_or_else(|| panic!("{what}: for Hive"));
    assert_ne!(&hive, boss, "{what}: not the parent's");
    assert!(hidden_threads(w, project).contains(&hive) && !before.contains(&hive), "{what}: a check-in of its own");
    assert!(!told_text(w, boss).contains(ask.id.as_str()), "{what}: {}", told_text(w, boss));
    assert!(row(w, boss).helper_blocks_told.is_empty(), "{what}");
    hive
}

/// At rest or on a turn of its own, asked about an item or not: the ask is
/// the waiting Hive thread's, told of it and woken once, with no check-in
/// opened. Archived, its ask goes to another Hive thread.
#[test]
fn a_waiting_hive_thread_takes_its_helpers_ask_once() {
    for (at_rest, with_item) in [(true, false), (true, true), (false, false), (false, true)] {
        let what = format!("at rest: {at_rest}, about an item: {with_item}");
        let (mut w, project) = office();
        let item = with_item.then(|| {
            let outcome = w.outcome(&project, "The launch");
            w.file(w.member(), item_under(&outcome, "Write the release notes")).0
        });
        let boss = coordinator(&mut w, &project);
        let child = delegate(&mut w, &boss, item.as_ref());
        waits_on(&mut w, &boss, &[&child]);
        if at_rest {
            runs_through(&mut w, &boss);
            assert!(!matches!(row(&w, &boss).state, ThreadState::Running | ThreadState::Archived), "{what}: {:?}", row(&w, &boss).state);
        }
        let hidden = hidden_threads(&w, &project);

        let (ask, raised) = raises(&mut w, &child, item.as_ref(), choice());
        assert_eq!(ask.for_hive.as_ref(), Some(&boss), "{what}");
        assert_eq!(hidden_threads(&w, &project), hidden, "{what}: no check-in opened");
        let told = events_of(&raised.events, EventKind::HiveTold);
        assert_eq!(told.len(), 1, "{what}: {told:?}");
        assert_eq!((&told[0].detail["thread"], &told[0].detail["opened"]), (&json!(boss), &json!(false)), "{what}");
        assert_eq!(woken(&raised), usize::from(at_rest), "{what}: woken only at rest");
        assert_eq!(row(&w, &boss).state, ThreadState::Running, "{what}: on a turn, or given one");
        let said = told_text(&w, &boss);
        assert_eq!((said.matches(ask.id.as_str()).count(), said.matches("is blocked").count()), (1, 0), "{what}: {said}");
        assert!(said.contains(child.as_str()), "{what}: {said}");
        assert_eq!(row(&w, &boss).helper_blocks_told, vec![format!("ask:{}", ask.id)], "{what}");

        told_no_more(&mut w, &boss, &child, &ask, &what);

        let gone = w.ok(w.member(), Command::ThreadArchive(OnThread { thread: boss.clone() }));
        assert_eq!(events_of(&gone.events, EventKind::AskRerouted).len(), 1, "{what}");
        let after = w.ask(&ask.id);
        assert_eq!(after.state, AskState::Open, "{what}");
        let next = after.for_hive.unwrap_or_else(|| panic!("{what}: still Hive's"));
        assert_ne!(next, boss, "{what}");
        assert_ne!(row(&w, &next).state, ThreadState::Archived, "{what}");
    }
}

/// The waiting Hive thread answers the ask it was told of: the helper's.
#[test]
fn the_waiting_hive_thread_answers_it() {
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    let (ask, _) = raises(&mut w, &child, None, choice());
    let part = ask.parts[0].id.clone();
    w.ok(World::agent(&boss), json_command("ask.answer", json!({ "ask": ask.id, "part": part, "value": { "kind": "chosen", "options": ["a"] }, "through": "hive" })));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
}

/// Invariant 9: a routine's run's ask never reaches a Hive thread of
/// nobody's run. It goes to a check-in marked as that routine's, and nothing
/// tells the parent of it.
#[test]
fn a_routines_runs_ask_goes_to_a_check_in_of_its_own() {
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let child = delegate(&mut w, &boss, None);
    runs_through(&mut w, &child);
    // A thread a routine's run opened writes to it: the turn that takes that
    // is the run's.
    let routine: RoutineId = made(&w.ok(
        w.member(),
        json_command(
            "routine.create",
            json!({
                "scope": { "kind": "project", "project": project }, "name": "Morning sweep", "when": { "kind": "manual" },
                "does": { "kind": "turn", "text": "Hand the work on.", "to": { "kind": "same_thread" } }
            }),
        ),
    ));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: routine.clone() }));
    let of_the_run = |t: &Thread| matches!(&t.origin, ThreadOrigin::Routine { routine: by, .. } if *by == routine);
    let run = w.store.all::<Thread>().unwrap().into_iter().find(of_the_run).expect("the run's thread").id;
    w.ok(World::agent(&run), json_command("thread.send", json!({ "thread": child, "text": "Post the summary." })));
    if row(&w, &child).state != ThreadState::Running {
        w.hub(wants(&child)).unwrap();
    }
    assert_eq!(row(&w, &child).turn_routine.as_ref(), Some(&routine), "the premise: its turn is the routine's");
    assert_eq!(row(&w, &boss).turn_routine, None, "the premise: the parent's is nobody's");
    // Only what follows the wait counts.
    waits_on(&mut w, &boss, &[&child]);
    let before = hidden_threads(&w, &project);

    let (ask, raised) = raises(&mut w, &child, None, choice());
    let hive = went_to_a_check_in(&mut w, &project, &boss, &ask, &before, "a routine's run");
    assert_eq!(events_of(&raised.events, EventKind::HiveTold).len(), 1);
    let check_in = row(&w, &hive);
    assert!(check_in.turn_routine.as_ref() == Some(&routine) || check_in.queued.iter().any(|m| m.from_routine.as_ref() == Some(&routine)), "marked as the routine's: {check_in:?}");
    told_no_more(&mut w, &boss, &child, &ask, "a routine's run");
    assert!(row(&w, &boss).queued.iter().all(|m| m.from_routine.is_none()), "nothing of the routine's reaches it");
}

/// HM-1: a member's discussion with Hive is never put an agent's question,
/// nor woken on one a check-in has.
#[test]
fn a_members_discussion_is_not_told_of_its_helpers_ask_for_hive() {
    let (mut w, project) = office();
    let boss = w.hive(&project);
    assert_eq!(w.hub(wants(&boss)).unwrap().output, Output::Started);
    assert!(row(&w, &boss).members_discussion(), "the premise");
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    let before = hidden_threads(&w, &project);
    let (ask, _) = raises(&mut w, &child, None, choice());
    went_to_a_check_in(&mut w, &project, &boss, &ask, &before, "a discussion");
    told_no_more(&mut w, &boss, &child, &ask, "a discussion");
}

/// A turn of the Hive thread's that waits on the helper itself would wait on
/// an answer only it gives: a check-in takes the ask. So for a helper its
/// harness asked for in that turn, and for a question it holds the turn on.
#[test]
fn a_hive_thread_whose_turn_waits_on_the_helper_is_not_given_its_ask() {
    // Its harness's own, never named in a wait.
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let other = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&other]);
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let wanted = HelperWanted { id: None, parent: boss.clone(), title: "The review".into(), role: Some(workhorse), role_name: None, harness: None, model: None, item: None, no_queue: false, wait_mode: None, caller_in_vm: None, caller_node: None };
    let child: ThreadId = made(&w.hub(Command::HubHelperWanted(wanted)).unwrap());
    let (up, helper) = (row(&w, &boss), row(&w, &child));
    assert!(up.turn.is_some() && helper.helper_of_turn == up.turn, "the premise: {:?}", helper.helper_of_turn);
    assert!(up.helper_wake_on_blocked && up.waits_on_helpers.contains(&child), "the premise: waited on");
    let before = hidden_threads(&w, &project);
    let (ask, _) = raises(&mut w, &child, None, choice());
    went_to_a_check_in(&mut w, &project, &boss, &ask, &before, "its harness's own helper");

    // One it asked a question, its turn held for the answer.
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    w.ok(World::agent(&boss), Command::ThreadAskPeer(ThreadAskPeer { thread: child.clone(), text: "How far are you?".into(), blocking: true, wait: None }));
    assert_eq!(row(&w, &boss).waiting_on.map(|wait| wait.thread), Some(child.clone()), "the premise: its turn waits");
    let before = hidden_threads(&w, &project);
    let (ask, _) = raises(&mut w, &child, None, choice());
    went_to_a_check_in(&mut w, &project, &boss, &ask, &before, "a question held on");
}

/// A Hive thread that would not read it soon is not given it: one whose last
/// turn failed, and one held by a blocking ask of its own.
#[test]
fn a_hive_thread_that_would_not_read_it_soon_is_not_given_its_ask() {
    for failed in [true, false] {
        let what = if failed { "its last turn failed" } else { "held by an ask of its own" };
        let (mut w, project) = office();
        let boss = coordinator(&mut w, &project);
        let child = delegate(&mut w, &boss, None);
        waits_on(&mut w, &boss, &[&child]);
        if failed {
            let turn = row(&w, &boss).turn;
            w.hub(Command::HubTurnEnd(TurnEnd { thread: boss.clone(), turn, how: HowEnded::Failed, reason: Some("the model went away".into()) })).unwrap();
            assert_eq!(row(&w, &boss).last_turn.map(|last| last.how), Some(HowEnded::Failed), "the premise");
        } else {
            raises(&mut w, &boss, None, spend());
        }
        let before = hidden_threads(&w, &project);
        let (ask, _) = raises(&mut w, &child, None, choice());
        went_to_a_check_in(&mut w, &project, &boss, &ask, &before, what);
    }
}

/// An ask only the member answers is no Hive's: a Hive thread waiting on the
/// helper is woken on it as blocked, once, as before.
#[test]
fn a_hive_thread_still_wakes_on_an_ask_only_the_member_answers() {
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    runs_through(&mut w, &boss);
    let (ask, raised) = raises(&mut w, &child, None, spend());
    assert_eq!(ask.for_hive, None);
    assert!(events_of(&raised.events, EventKind::HiveTold).is_empty());
    assert_eq!(woken(&hub_says_blocked(&mut w, &child, &ask)), 1);
    let said = told_text(&w, &boss);
    assert!(said.matches("is blocked").count() == 1 && said.contains(ask.id.as_str()), "{said}");
    assert_eq!(row(&w, &boss).helper_blocks_told, vec![format!("ask:{}", ask.id)]);
    told_no_more(&mut w, &boss, &child, &ask, "the member's ask");
}

/// A parent that is no Hive is woken on its helper's ask for Hive, as
/// before: the ask went to a check-in, and the parent hears it is blocked.
#[test]
fn a_parent_that_is_no_hive_still_wakes_on_an_ask_for_hive() {
    let (mut w, project) = office();
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let boss = w.thread_in(&project, &workhorse, "The lead");
    w.hub(wants(&boss)).unwrap();
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    runs_through(&mut w, &boss);
    let (ask, _) = raises(&mut w, &child, None, choice());
    assert!(ask.for_hive.as_ref().is_some_and(|hive| hive != &boss), "{:?}", ask.for_hive);
    assert_eq!(woken(&hub_says_blocked(&mut w, &child, &ask)), 1);
    let said = told_text(&w, &boss);
    assert!(said.matches("is blocked").count() == 1 && said.contains(ask.id.as_str()), "{said}");
}

/// `thread` asks to run a job in a new sandbox, which its own approvals ask
/// for first; `upload`: it sends the thread's folder from its machine.
fn asks_for_a_job(w: &mut World, thread: &ThreadId, upload: bool) -> Ask {
    let applied = w.ok(World::agent(thread), json_command("job.start", json!({ "thread": thread, "command": "cargo test --locked", "sandbox": { "upload": upload } })));
    let Output::Raised { ask } = &applied.output else { panic!("no ask was raised: {:?}", applied.output) };
    w.ask(&ask.id)
}

/// Where the waiting Hive thread is itself kept.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kept {
    Nowhere,
    Sandbox,
    Vm,
}

/// A waiting Hive thread, `kept` apart from its role, and its helper on a
/// machine closed to remote commands, whose approvals ask before a job.
fn kept_coordinator(kept: Kept) -> (World, ProjectId, ThreadId, ThreadId) {
    let (mut w, project) = office();
    w.ok(w.member(), json_command("sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "boat-api-key", "use_for_heavy_jobs": true })));
    let mac = w.machine("MacBook Pro");
    let boss = coordinator(&mut w, &project);
    let careful = w.role("Careful", |r| {
        r.scope = Scope::Project { project: project.clone() };
        r.asks_first = Some(AsksFirst::Commands);
    });
    let mut create = new_thread(None, "The builder");
    create.role = Some(careful);
    create.first_message = Some("Build it.".into());
    let child: ThreadId = made(&w.ok(World::agent(&boss), Command::ThreadCreate(create)));
    let turn = row(&w, &child).turn.expect("the premise: it runs");
    w.hub(Command::HubTurnStarted(TurnStart { thread: child.clone(), turn, node: Some(mac.clone()), harness: None, model: None, after: None, place: None, message: None, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    assert_eq!(row(&w, &child).node.as_ref(), Some(&mac), "the premise: on the machine");
    // Closed only now: no thread starts a helper on a closed machine.
    w.ok(w.member(), Command::NodeRemoteCommandsConfigure(NodeRemoteCommandsConfigure { node: mac, enabled: false }));
    waits_on(&mut w, &boss, &[&child]);
    let target = match kept {
        Kept::Nowhere => None,
        Kept::Sandbox => Some(targets::ExecTarget::SandboxAuto),
        Kept::Vm => match w.isolated_vm() {
            RunsAt::Vm(node) => Some(targets::ExecTarget::Vm { node }),
            other => panic!("{other:?}"),
        },
    };
    if let Some(target) = target {
        w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: boss.clone(), target: Some(target), continue_with: None }));
    }
    (w, project, boss, child)
}

/// `hive` says yes to the job `ask` is for.
fn says_yes(w: &mut World, hive: &ThreadId, ask: &Ask) {
    let part = ask.parts[0].id.clone();
    w.ok(World::agent(hive), json_command("ask.answer", json!({ "ask": ask.id, "part": part, "value": { "kind": "yes" }, "through": "hive" })));
    assert_eq!(w.ask(&ask.id).state, AskState::Answered);
}

/// A Hive thread itself kept in a cloud sandbox or an Isolated VM, though its
/// role is not, may not start a job that touches its helper's machine
/// (`setting::hive_may_start`): the ask goes to a check-in that may, never to
/// one whose yes would be refused. One kept nowhere takes it, and its yes
/// stands.
#[test]
fn a_hive_thread_kept_off_the_machine_is_not_given_a_job_on_it() {
    for kept in [Kept::Sandbox, Kept::Vm] {
        let what = format!("{kept:?}");
        let (mut w, project, boss, child) = kept_coordinator(kept);
        let before = hidden_threads(&w, &project);
        let ask = asks_for_a_job(&mut w, &child, true);
        let hive = went_to_a_check_in(&mut w, &project, &boss, &ask, &before, &what);
        let said = hub_says_blocked(&mut w, &child, &ask);
        assert!(matches!(said.output, Output::Skipped { .. }) && woken(&said) == 0, "{what}: {:?}", said.output);
        says_yes(&mut w, &hive, &ask);
    }

    let (mut w, project, boss, child) = kept_coordinator(Kept::Nowhere);
    let before = hidden_threads(&w, &project);
    let ask = asks_for_a_job(&mut w, &child, true);
    assert_eq!(ask.for_hive.as_ref(), Some(&boss), "kept nowhere");
    assert_eq!(hidden_threads(&w, &project), before, "no check-in opened");
    says_yes(&mut w, &boss, &ask);
}

/// What touches no machine such a Hive thread still decides, so it is still
/// the one asked: a job in a cloud sandbox that sends nothing and brings
/// nothing back, and a question.
#[test]
fn a_hive_thread_kept_off_the_machine_still_takes_what_touches_none() {
    for kept in [Kept::Sandbox, Kept::Vm] {
        let (mut w, project, boss, child) = kept_coordinator(kept);
        let before = hidden_threads(&w, &project);
        let job = asks_for_a_job(&mut w, &child, false);
        assert_eq!(job.for_hive.as_ref(), Some(&boss), "{kept:?}: a job touching no machine");
        says_yes(&mut w, &boss, &job);
        let (question, _) = raises(&mut w, &child, None, choice());
        assert_eq!(question.for_hive.as_ref(), Some(&boss), "{kept:?}: a question");
        assert_eq!(hidden_threads(&w, &project), before, "{kept:?}: no check-in opened");
    }
}

/// An ask the waiting Hive thread itself raises on its helper is not put back
/// to it: nobody tells a thread what it does, so it would be kept as told of
/// an ask it never heard of. It goes to a check-in.
#[test]
fn an_ask_the_hive_thread_raises_on_its_helper_is_not_its_own_to_answer() {
    let (mut w, project) = office();
    let boss = coordinator(&mut w, &project);
    let child = delegate(&mut w, &boss, None);
    waits_on(&mut w, &boss, &[&child]);
    let before = hidden_threads(&w, &project);
    let raised = w.ok(
        World::agent(&boss),
        json_command("ask.raise", json!({ "thread": child, "title": "Which branch to build", "context": "The choice decides which fix ships first.", "blocking": true, "parts": [choice()] })),
    );
    let Output::Raised { ask } = &raised.output else { panic!("no ask was raised: {:?}", raised.output) };
    let ask = w.ask(&ask.id);
    assert_eq!(ask.thread.as_ref(), Some(&child), "the premise: on its helper");
    let hive = went_to_a_check_in(&mut w, &project, &boss, &ask, &before, "its own ask");
    let told = events_of(&raised.events, EventKind::HiveTold);
    assert!(told.len() == 1 && told[0].detail["thread"] == json!(hive), "only the check-in is told: {told:?}");
}
