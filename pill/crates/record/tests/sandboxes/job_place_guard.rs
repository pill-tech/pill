//! A job's `place` never moves a command off its thread's own machine
//! (bugs/triage #37444): a job without `sandbox` runs only where its thread
//! runs, so one naming a place the thread does not run at is refused before
//! anyone is asked, never asked of the member with that place's name and
//! then run elsewhere. A sandbox job names no place at all. A thread that
//! has run nowhere yet is taken (the hub checks again where it runs).
//!
//! Run with `cargo test -p pill-record --test sandboxes job_place_guard::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;

fn pair(w: &mut World, name: &str, n: u8) -> NodeId {
    made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", format!("{n:02x}").repeat(32)) })))
}

/// The place made with a paired machine.
fn place_of(w: &World, node: &NodeId) -> PlaceId {
    w.store.all::<Place>().unwrap().into_iter().find(|p| p.node.as_ref() == Some(node)).expect("a paired machine has its place").id
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// A custom sandbox provider whose sandboxes run threads.
fn provider(w: &mut World, name: &str) -> SandboxProviderId {
    w.ok(
        w.member(),
        Command::SandboxProviderAdd(SandboxProviderAdd {
            kind: SandboxKind::Custom,
            plugin: format!("/opt/{name}"),
            name: Some(name.into()),
            credential: None,
            fields: Some(SandboxFields::default()),
            capabilities: Some(SandboxCapabilities { endpoint: true, resume: true, isolated: true, closed_inbound: None, endpoint_revoke: false, ..Default::default() }),
            key: None,
            setup_url: None,
            tier: None,
            use_for_heavy_jobs: false,
        }),
    );
    w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.into_iter().find(|p| p.name == name).expect("the provider added").id
}

/// Its first turn: on `node`, at `place`, or (neither) in a cloud sandbox
/// of `cloud`'s.
fn turn(w: &mut World, thread: &ThreadId, node: Option<&NodeId>, place: Option<&PlaceId>, cloud: Option<&SandboxProviderId>) {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let turn = thread_row(w, thread).turn.unwrap();
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: node.cloned(), harness: None, model: None, after: None, place: place.cloned(), message: None, sandbox_provider: cloud.cloned(), sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn), how: HowEnded::Completed, reason: None })).unwrap();
}

fn job(thread: &ThreadId, place: Option<&PlaceId>, sandbox: Option<JobSandbox>) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "make release".into(), place: place.cloned(), sandbox, notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn asks(w: &World) -> usize {
    w.store.all::<Ask>().unwrap().len()
}

fn jobs(w: &World) -> usize {
    w.store.all::<Job>().unwrap().len()
}

/// Refused as `Conflict` saying `why`, by the thread (before it is asked of
/// the member) and by the member's own word, with nobody asked and no job
/// made; the place's name never said.
fn refused_up_front(w: &mut World, thread: &ThreadId, place: &PlaceId, why: &str) {
    let name = w.store.find::<Place>(place.as_str()).unwrap().unwrap().name;
    let (before, made) = (asks(w), jobs(w));
    for by in [World::agent(thread), w.member()] {
        let refused = w.refused(by, job(thread, Some(place), None));
        match &refused {
            Rejected::Conflict { reason } => {
                assert_eq!(reason, why);
                assert!(!reason.contains(&name), "the place's name is never said: {reason}");
            }
            other => panic!("refused as a conflict: {other:?}"),
        }
    }
    assert_eq!(asks(w), before, "nobody was asked");
    assert_eq!(jobs(w), made, "no job was made");
}

const IN_SANDBOX: &str = "A non-sandbox job runs only on its thread's own machine; this thread runs in a cloud sandbox, not at that place. Start a thread at that place (`thread_create` with `place`/`target`), leave out `place` (it runs in this sandbox), or run with `sandbox: {}` and no `place`.";
const ELSEWHERE: &str = "A non-sandbox job runs only on its thread's own machine; this thread is at another place. Start a thread at that place (`thread_create` with `place`/`target`) instead.";
const OTHER_MACHINE: &str = "A non-sandbox job runs only on its thread's own machine; this thread is on another machine than that place. Start a thread at that place (`thread_create` with `place`/`target`) instead.";

/// The report: a thread in a cloud sandbox (`sandbox:auto`) names the
/// MacBook's place. Refused before the member is asked; so too a thread
/// set to run in a sandbox that has not run yet, and one pinned to a
/// provider.
#[test]
fn a_cloud_sandbox_threads_job_naming_a_place_is_refused_before_anyone_is_asked() {
    let mut w = World::new();
    let cloud = provider(&mut w, "Cloud");
    let mac = pair(&mut w, "MacBook Pro", 1);
    let mac_place = place_of(&w, &mac);
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: Some("sandbox:auto".parse().unwrap()) }));
    // It has run in its sandbox: its provider kept between turns.
    let ran = w.thread(None, "Router work");
    turn(&mut w, &ran, None, None, Some(&cloud));
    assert_eq!(thread_row(&w, &ran).sandbox_provider, Some(cloud.clone()));
    refused_up_front(&mut w, &ran, &mac_place, IN_SANDBOX);
    // Not run yet, but every turn of it runs in a sandbox (`sandbox:auto`).
    let fresh = w.thread(None, "Not run yet");
    refused_up_front(&mut w, &fresh, &mac_place, IN_SANDBOX);
    // Its own target one provider.
    w.ok(w.member(), Command::WorkspaceSetTarget(SetTarget { target: None }));
    let pinned = w.thread(None, "On one provider");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: pinned.clone(), target: Some(ExecTarget::Sandbox { provider: cloud.clone() }), continue_with: None }));
    refused_up_front(&mut w, &pinned, &mac_place, IN_SANDBOX);
}

/// A thread on one machine (run there, or set to run there) or at one
/// place names another machine's place: refused before anyone is asked.
#[test]
fn a_job_naming_another_machines_or_places_place_is_refused_before_anyone_is_asked() {
    let mut w = World::new();
    let a = pair(&mut w, "Studio Mac", 1);
    let b = pair(&mut w, "Build box", 2);
    let (place_a, place_b) = (place_of(&w, &a), place_of(&w, &b));
    // It ran on A: a turn on a machine puts it at that machine's place too.
    let on_a = w.thread(None, "On A");
    turn(&mut w, &on_a, Some(&a), None, None);
    let row = thread_row(&w, &on_a);
    assert_eq!((row.node, row.place), (Some(a.clone()), Some(place_a.clone())));
    refused_up_front(&mut w, &on_a, &place_b, ELSEWHERE);
    // Set to run on A, not run yet: held to A's machine by its target.
    let targeted = w.thread(None, "Set to A");
    w.ok(w.member(), Command::ThreadSetTarget(ThreadSetTarget { thread: targeted.clone(), target: Some(format!("node:{a}").parse().unwrap()), continue_with: None }));
    refused_up_front(&mut w, &targeted, &place_b, OTHER_MACHINE);
    // At A's place.
    let at_a = w.thread(None, "At A's place");
    turn(&mut w, &at_a, Some(&a), Some(&place_a), None);
    assert_eq!(thread_row(&w, &at_a).place, Some(place_a.clone()));
    refused_up_front(&mut w, &at_a, &place_b, ELSEWHERE);
    // Pinned to A's place, not run yet.
    let pinned = w.thread(None, "Pinned to A");
    w.ok(w.member(), Command::ThreadPinPlace(ThreadPinPlace { thread: pinned.clone(), place: Some(place_a.clone()) }));
    assert_eq!(thread_row(&w, &pinned).pinned_place, Some(place_a.clone()));
    refused_up_front(&mut w, &pinned, &place_b, ELSEWHERE);
}

/// A job naming its thread's own place is asked and started as before:
/// the thread's ask names the place, and the member's own word starts it.
/// A thread that has run nowhere yet is taken too (the hub checks again).
#[test]
fn a_job_naming_its_threads_own_place_is_asked_and_started_as_before() {
    let mut w = World::new();
    let a = pair(&mut w, "Studio Mac", 1);
    let place_a = place_of(&w, &a);
    let on_a = w.thread(None, "On A");
    turn(&mut w, &on_a, Some(&a), Some(&place_a), None);
    let raised = w.ok(World::agent(&on_a), job(&on_a, Some(&place_a), None));
    assert!(matches!(&raised.output, Output::Raised { .. }), "asked of the member: {:?}", raised.output);
    let made = w.ok(w.member(), job(&on_a, Some(&place_a), None));
    assert!(matches!(&made.output, Output::Created { row } if row.kind == RowKind::Job), "{:?}", made.output);
    // Run on A, at no place: its machine's place is its own.
    let node_only = w.thread(None, "On A, no place");
    turn(&mut w, &node_only, Some(&a), None, None);
    assert!(matches!(w.ok(w.member(), job(&node_only, Some(&place_a), None)).output, Output::Created { .. }));
    let fresh = w.thread(None, "Not run yet");
    assert!(matches!(w.ok(World::agent(&fresh), job(&fresh, Some(&place_a), None)).output, Output::Raised { .. }));
    assert!(matches!(w.ok(w.member(), job(&fresh, Some(&place_a), None)).output, Output::Created { .. }));
}

/// The member's own word: a place that is not there is not found; a
/// sandbox job naming any place is invalid, asked or not.
#[test]
fn a_place_not_there_or_beside_a_sandbox_is_refused() {
    let mut w = World::new();
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let a = pair(&mut w, "Studio Mac", 1);
    let place_a = place_of(&w, &a);
    let thread = w.thread(None, "Work");
    let gone: PlaceId = IdGen::new().id(5);
    let (before, made) = (asks(&w), jobs(&w));
    let refused = w.refused(w.member(), job(&thread, Some(&gone), None));
    assert!(matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Place && row.id == gone.as_str()), "{refused:?}");
    for by in [World::agent(&thread), w.member()] {
        let refused = w.refused(by, job(&thread, Some(&place_a), Some(JobSandbox::default())));
        assert!(matches!(&refused, Rejected::Invalid { reason } if reason == "`place` can't be set on a sandbox job: a sandbox job runs on a sandbox provider, not at a place"), "{refused:?}");
    }
    assert_eq!((asks(&w), jobs(&w)), (before, made), "nobody asked, no job made");
}
