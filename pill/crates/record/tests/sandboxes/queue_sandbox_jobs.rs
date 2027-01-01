//! B122: `queue.run_next`, `queue.move` and `queue.cancel` of a job that
//! waits with no queue entry of its own. A sandbox job waits for a slot in
//! the hub's sandbox scheduler and a node job for its machine, never in the
//! record's queue, yet `job_output` says both are queued: the queue's
//! commands act on them as on any waiting job, or say plainly why not.
//!
//! - `queue.run_next` of a sandbox job is taken (`queue.run_next` on its
//!   job row; the hub then puts it first in its scheduler's line). Of a
//!   node job it is refused: nothing goes ahead of it to move past.
//! - `queue.cancel` of either stops it before it started, as `job.stop`.
//! - `queue.move` of either is refused, saying what it waits for and what
//!   to do instead.
//! - Refused, it is told as a conflict with the job's state (never as a
//!   malformed call), naming who may stop it as `job.stop` checks it.
//! - A job that runs or ended is no waiting job: refused as no entry.
//! - A cancel checks who may stop it as `job.stop` does.
//! - A job's wait in the queue is for a resource alone: `queue.move` takes
//!   it to another resource, never to a place, role, model or account.
//! - A job that ended waits for nothing and holds nothing: its queue entry
//!   and every hold (with a lease or none) go at its end when the member or
//!   the hub ended it, else on the hub's next tick, and `admit` grants it
//!   nothing meanwhile, nor does `resource.take` take anything for it. A
//!   job whose row is gone is let go of alike.
//! - A job not started yet whose queue entry waits for room the caller does
//!   not see reads word for word as one with no entry (`#8442` L-B): the
//!   commands act on its own wait, never on the hidden entry.
//!
//! Run with `cargo test -p pill-record --test sandboxes queue_sandbox_jobs::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::SqliteStore;

/// A project with a sandbox provider for its threads' jobs, and a thread.
fn world() -> (World, ThreadId) {
    let mut w = World::new();
    let ops = w.project("Ops");
    w.hive(&ops);
    provider(&mut w);
    let thread = w.thread(Some(&ops), "Builds");
    (w, thread)
}

/// A sandbox provider for every thread's heavy jobs.
fn provider(w: &mut World) {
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
            capabilities: Default::default(),
        }),
    );
}

/// A job the thread's agent starts itself: in a sandbox, or on its machine.
fn job(w: &mut World, thread: &ThreadId, sandbox: bool) -> JobId {
    let start = JobStart {
        secret_ask: None,
        secrets: Default::default(),
        id: None,
        thread: thread.clone(),
        command: "cargo nextest run".into(),
        place: None,
        sandbox: sandbox.then(JobSandbox::default),
        notify_on_end: None,
        node: None,
        folder: None,
        if_allowed: false,
    };
    let actor = if sandbox { World::agent(thread) } else { w.member() };
    let started = w.ok(actor, Command::JobStart(start));
    let job: JobId = made(&started);
    assert_eq!(job_row(w, &job).state, JobState::Queued, "it waits to start");
    job
}

fn job_row(w: &World, job: &JobId) -> Job {
    w.store.find::<Job>(job.as_str()).unwrap().unwrap()
}

fn runner(job: &JobId) -> Runner {
    Runner::Job { job: job.clone() }
}

fn run_next(job: &JobId) -> Command {
    Command::QueueRunNext(OnQueued { who: runner(job) })
}

fn cancel(job: &JobId) -> Command {
    Command::QueueCancel(OnQueued { who: runner(job) })
}

fn move_to_model(job: &JobId) -> Command {
    Command::QueueMove(QueueMove { who: runner(job), to: Capacity::Model { model: "claude-opus-5-5".into() } })
}

fn invalid_reason(rejected: Rejected) -> String {
    match rejected {
        Rejected::Invalid { reason } => reason,
        other => panic!("refused as invalid, not {other:?}"),
    }
}

/// A refusal of what the job's state allows not: a conflict, so a tool
/// call is told it without its whole input schema after it.
fn conflict_reason(rejected: Rejected) -> String {
    match rejected {
        Rejected::Conflict { reason } => reason,
        other => panic!("refused as a conflict, not {other:?}"),
    }
}

/// Who may stop it, as `job.stop` checks it: never anyone.
fn says_who_stops(reason: &str) {
    assert!(reason.contains("the member, its thread, one over it or its project's Hive stops it with `queue_cancel` or `job_stop`"), "{reason}");
}

fn no_entry(rejected: &Rejected, job: &JobId) {
    assert_eq!(rejected, &Rejected::NotFound { row: RowRef::new(RowKind::QueueEntry, runner(job).key()) }, "refused as no entry");
}

#[test]
fn a_queued_sandbox_job_is_run_next_by_its_own_thread_and_the_member() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    for actor in [World::agent(&thread), w.member()] {
        let applied = w.ok(actor, run_next(&job));
        assert_eq!(applied.output, Output::Done);
        let said: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::QueueRunNext).collect();
        assert_eq!(said.len(), 1, "{:?}", applied.events);
        assert_eq!(said[0].row, RowRef::new(RowKind::Job, job.as_str()), "said of the job itself: it has no entry");
        assert_eq!(said[0].detail["sandbox"], serde_json::json!(true));
    }
    assert!(w.store.find::<QueueEntry>(&runner(&job).key()).unwrap().is_none(), "no entry is made for it");
    assert_eq!(job_row(&w, &job).state, JobState::Queued, "it still waits");
}

#[test]
fn a_queued_sandbox_job_cancelled_is_stopped_before_it_started() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    let applied = w.ok(World::agent(&thread), cancel(&job));
    assert_eq!(applied.output, Output::Done);
    assert!(applied.events.iter().any(|e| e.kind == EventKind::JobEnded && e.row == RowRef::new(RowKind::Job, job.as_str())), "{:?}", applied.events);
    let row = job_row(&w, &job);
    assert_eq!(row.state, JobState::Stopped);
    assert_eq!(row.log.as_deref(), Some("stopped before it started by its own thread"));
    assert_eq!(row.stopped_by, Some(World::agent(&thread)), "its own thread cancelled it");
    // Gone from its line: nothing is left to run next, move or cancel.
    no_entry(&w.refused(w.member(), run_next(&job)), &job);
    no_entry(&w.refused(w.member(), cancel(&job)), &job);
}

/// A cancel by the member or the project's Hive names who cancelled it, on
/// the row and in its `log`.
#[test]
fn a_queued_sandbox_job_cancelled_by_the_member_or_hive_says_who() {
    let (mut w, thread) = world();
    let project = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.expect("in a project");
    let hive = w.hive(&project);
    let handle = w.store.find::<Thread>(hive.as_str()).unwrap().unwrap().handle;
    assert!(!handle.is_empty(), "the premise: Hive has a handle");

    let by_member = job(&mut w, &thread, true);
    w.ok(w.member(), cancel(&by_member));
    let row = job_row(&w, &by_member);
    assert_eq!((row.state, row.stopped_by.clone()), (JobState::Stopped, Some(w.member())));
    assert_eq!(row.log.as_deref(), Some("stopped before it started by the member"));

    let by_hive = job(&mut w, &thread, true);
    w.ok(World::agent(&hive), cancel(&by_hive));
    let row = job_row(&w, &by_hive);
    assert_eq!((row.state, row.stopped_by.clone()), (JobState::Stopped, Some(World::agent(&hive))));
    assert_eq!(row.log, Some(format!("stopped before it started by thread {hive} ({handle})")));
}

#[test]
fn a_queued_sandbox_job_is_never_moved_and_is_told_what_to_do_instead() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    let reason = conflict_reason(w.refused(w.member(), move_to_model(&job)));
    assert!(reason.contains(job.as_str()) && reason.contains("sandbox slot"), "{reason}");
    assert!(reason.contains("`queue_run_next`"), "{reason}");
    says_who_stops(&reason);
    assert_eq!(job_row(&w, &job).state, JobState::Queued, "it still waits");
}

#[test]
fn a_queued_node_job_is_cancelled_but_never_run_next_or_moved() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, false);
    for command in [run_next(&job), move_to_model(&job)] {
        let reason = conflict_reason(w.refused(w.member(), command));
        assert!(reason.contains("waits only for its machine") && !reason.contains("sandbox slot"), "{reason}");
        says_who_stops(&reason);
    }
    assert!(!w.ok(w.member(), cancel(&job)).events.iter().any(|e| e.kind == EventKind::QueueRunNext));
    assert_eq!(job_row(&w, &job).state, JobState::Stopped);
}

#[test]
fn a_job_that_runs_or_ended_is_no_waiting_job() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    let set = |state, exit_code| Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    w.hub(set(JobState::Running, None)).unwrap();
    for command in [run_next(&job), cancel(&job), move_to_model(&job)] {
        no_entry(&w.refused(w.member(), command), &job);
    }
    assert_eq!(job_row(&w, &job).state, JobState::Running, "a cancel never stops one that runs: `job_stop` does");
    w.hub(set(JobState::Done, Some(0))).unwrap();
    for command in [run_next(&job), cancel(&job), move_to_model(&job)] {
        no_entry(&w.refused(w.member(), command), &job);
    }
}

/// A cancel stops it as `job.stop` would: a thread of the same project,
/// which sees the job (it passes the wall), but is neither its thread, one
/// over it, nor its project's Hive, stops nothing, runs nothing next, and
/// is told whose it may.
#[test]
fn a_thread_that_does_not_answer_for_it_never_cancels_a_queued_sandbox_job() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    let project = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.expect("its project");
    let peer = w.thread(Some(&project), "Peer");
    for command in [cancel(&job), run_next(&job)] {
        let refused = w.refused(World::agent(&peer), command);
        assert!(matches!(&refused, Rejected::NotAllowed { reason } if reason.starts_with("`who` names")), "refused as one it does not manage: {refused:?}");
    }
    assert_eq!(job_row(&w, &job).run_next, None, "never run next");
    assert_eq!(job_row(&w, &job).state, JobState::Queued, "it still waits");
}

// --------------------------------------------- an entry behind a wall

fn tool(name: &str, args: serde_json::Value) -> Command {
    serde_json::from_value(serde_json::json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"))
}

/// What a command answered, with `job` and `thread` said as placeholders
/// and any other id (one minted for what it wrote) as `<id>`: its output
/// and every event it wrote (kind, row kind, row, detail), or its refusal
/// in every form it is told.
fn said(answer: Result<Applied, Rejected>, job: &JobId, thread: &ThreadId) -> String {
    let text = match answer {
        Ok(applied) => {
            let events: Vec<String> = applied.events.iter().map(|e| format!("{} {:?} {} {}", e.kind.as_str(), e.row.kind, e.row.id, e.detail)).collect();
            format!("ok {:?} [{}]", applied.output, events.join("; "))
        }
        Err(refused) => format!("no {refused} | {refused:?} | {}", serde_json::to_string(&refused).unwrap()),
    };
    ids_said(&text.replace(job.as_str(), "<job>").replace(thread.as_str(), "<thread>"))
}

/// Every id as `<id>`: a lowercase prefix, `_` and 26 Crockford characters
/// (`job_…`), or the 26 alone (a minted message's, `job-ended:…`).
fn ids_said(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let crockford = |c: &char| c.is_ascii_digit() || c.is_ascii_uppercase();
    let ulid_at = |at: usize| at + 26 <= chars.len() && chars[at..at + 26].iter().all(crockford) && chars.get(at + 26).is_none_or(|c| !c.is_ascii_alphanumeric());
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let starts = i == 0 || !chars[i - 1].is_ascii_alphanumeric();
        let prefix = chars[i..].iter().take_while(|c| c.is_ascii_lowercase()).count();
        let end = if !starts {
            None
        } else if (2..=4).contains(&prefix) && chars.get(i + prefix) == Some(&'_') && ulid_at(i + prefix + 1) {
            Some(i + prefix + 27)
        } else if ulid_at(i) {
            Some(i + 26)
        } else {
            None
        };
        match end {
            Some(end) => {
                out.push_str("<id>");
                i = end;
            }
            None => {
                out.push(chars[i]);
                i += 1;
            }
        }
    }
    out
}

/// Security (`#8442` L-B, existence oracle), B122: a sandbox job not
/// started yet whose entry waits for room the caller does not see (a
/// plotter kept for two threads) and one that never queued read word for
/// word alike for `queue.run_next`, `queue.move` and `queue.cancel`, from a
/// thread that may not stop either and from their project's Hive, which
/// may stop both, neither seeing the plotter: each acts on
/// the job's own wait, and the hidden entry is never run next, moved or
/// cancelled. The job holds a hidden cutter too: the Hive's stop tells of
/// neither its hidden wait nor its hidden hold; the hub's next tick lets
/// both go, as its own act.
#[test]
fn a_queued_jobs_entry_waiting_for_room_kept_from_the_thread_reads_as_none() {
    let mut w = World::new();
    provider(&mut w);
    let launch = w.project("Spring launch");
    let hive = w.hive(&launch);
    let home = w.thread(None, "Morning things");
    let worker = w.thread(Some(&launch), "Print the posters");
    let writer = w.thread(Some(&launch), "Write the copy");
    // Kept for the two of them alone: neither their project's Hive (which
    // answers for both) nor work outside projects sees it.
    let plotter: ResourceId = made(&w.ok(
        w.member(),
        tool("resource.add", serde_json::json!({ "name": "The launch plotter", "at_once": 1, "reach": { "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker, writer] } } })),
    ));
    let open: ResourceId = made(&w.ok(w.member(), tool("resource.add", serde_json::json!({ "name": "The shared printer", "at_once": 1, "reach": {} }))));
    let cutter: ResourceId = made(&w.ok(
        w.member(),
        tool("resource.add", serde_json::json!({ "name": "The launch cutter", "at_once": 1, "reach": { "projects": { "kind": "none" }, "threads": { "kind": "only", "threads": [worker, writer] } } })),
    ));
    w.ok(World::agent(&writer), tool("resource.take", serde_json::json!({ "resource": plotter })));
    let queued = job(&mut w, &worker, true);
    let never = job(&mut w, &writer, true);
    let hold = tool("resource.take", serde_json::json!({ "resource": cutter, "by": { "kind": "job", "job": queued } }));
    assert_eq!(w.ok(w.member(), hold).output, Output::Started, "the job holds the cutter");
    let take = tool("resource.take", serde_json::json!({ "resource": plotter, "by": { "kind": "job", "job": queued } }));
    assert!(matches!(w.ok(w.member(), take).output, Output::Queued { .. }), "the job waits for the plotter too");
    let hidden = w.store.find::<QueueEntry>(&runner(&queued).key()).unwrap().expect("its entry");
    assert!(w.store.find::<QueueEntry>(&runner(&never).key()).unwrap().is_none());
    let to_open = |job: &JobId| tool("queue.move", serde_json::json!({ "who": { "kind": "job", "job": job }, "to": { "kind": "resource", "resource": open } }));
    let commands = |job: &JobId| vec![("queue.run_next", run_next(job)), ("queue.move", to_open(job)), ("queue.cancel", cancel(job))];
    for (caller, by) in [("work outside projects that answers for neither", &home), ("their project's Hive, which answers for both", &hive)] {
        for ((name, kept), (_, gone)) in commands(&queued).into_iter().zip(commands(&never)) {
            let kept = said(w.send(World::agent(by), kept), &queued, &worker);
            let gone = said(w.send(World::agent(by), gone), &never, &writer);
            assert_eq!(kept, gone, "{caller}: {name}: the hidden entry is told apart");
            assert!(!kept.contains("queue_entry") && !kept.contains("plotter"), "{caller}: {name}: {kept}");
        }
    }
    // The Hive stopped both; the hidden entry is as it was: its stop left
    // the ended job's wait to the hub, never told in the Hive's answer.
    assert_eq!((job_row(&w, &queued).state, job_row(&w, &never).state), (JobState::Stopped, JobState::Stopped));
    let after = w.store.find::<QueueEntry>(&runner(&queued).key()).unwrap().expect("its entry stays");
    assert_eq!(serde_json::to_value(&after).unwrap(), serde_json::to_value(&hidden).unwrap(), "never run next, moved or cancelled");
    assert_eq!(holders(&w, &cutter), vec![runner(&queued)], "its hidden hold too");
    // The hub's next tick lets the ended job's wait and hold go, as its own act.
    let ticked = w.tick();
    assert!(ticked.iter().any(|e| e.kind == EventKind::QueueCancelled && e.row == RowRef::new(RowKind::QueueEntry, runner(&queued).key()) && e.actor == Actor::Hub), "{ticked:?}");
    assert!(ticked.iter().any(|e| e.kind == EventKind::ResourceGivenBack && e.row.id == cutter.as_str() && e.actor == Actor::Hub), "{ticked:?}");
    assert!(w.store.find::<QueueEntry>(&runner(&queued).key()).unwrap().is_none(), "an ended job waits for nothing");
    assert!(holders(&w, &cutter).is_empty(), "and holds nothing");
}

// ------------------------------------- a job's waits and holds, ended

fn take_for(job: &JobId, resource: &ResourceId, lease: Option<Millis>) -> Command {
    Command::ResourceTake(ResourceTake { resource: resource.clone(), by: Some(runner(job)), lease, amount: None })
}

fn take(resource: &ResourceId) -> Command {
    Command::ResourceTake(ResourceTake { resource: resource.clone(), by: None, lease: None, amount: None })
}

fn give_back(resource: &ResourceId) -> Command {
    Command::ResourceGiveBack(ResourceGiveBack { resource: resource.clone(), by: None })
}

fn holders(w: &World, resource: &ResourceId) -> Vec<Runner> {
    w.store.find::<Resource>(resource.as_str()).unwrap().unwrap().holders.into_iter().map(|h| h.by).collect()
}

fn entry(w: &World, job: &JobId) -> Option<QueueEntry> {
    w.store.find::<QueueEntry>(&runner(job).key()).unwrap()
}

/// A job that waits for the printer another thread holds, and holds the
/// plotter with no lease and the key with one.
fn waiting_and_holding(w: &mut World, thread: &ThreadId) -> (JobId, ThreadId, [ResourceId; 3]) {
    let project = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.expect("its project");
    let other = w.thread(Some(&project), "Prints");
    let printer = w.resource("The printer", 1);
    let plotter = w.resource("The plotter", 1);
    let key = w.resource("The key", 1);
    w.ok(World::agent(&other), take(&printer));
    let job = job(w, thread, true);
    for (resource, lease) in [(&plotter, None), (&key, Some(3_600_000))] {
        assert_eq!(w.ok(w.member(), take_for(&job, resource, lease)).output, Output::Started);
    }
    assert!(matches!(w.ok(w.member(), take_for(&job, &printer, None)).output, Output::Queued { .. }), "it waits for the printer");
    assert!(entry(w, &job).is_some());
    (job, other, [printer, plotter, key])
}

/// PE-1 (`n1`): a job the hub ended (done) waits for nothing and holds
/// nothing from its end on: its entry goes, said so, and the plotter (held
/// with no lease) and the key (held with one) are given back. The printer,
/// given back, goes to nobody.
#[test]
fn a_job_the_hub_ended_is_let_go_of_its_wait_and_its_holds_at_once() {
    let (mut w, thread) = world();
    let (job, other, [printer, plotter, key]) = waiting_and_holding(&mut w, &thread);
    let set = |state, exit_code| Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false });
    w.hub(set(JobState::Running, None)).unwrap();
    let ended = w.hub(set(JobState::Done, Some(0))).unwrap();
    let cancelled: Vec<&Event> = ended.events.iter().filter(|e| e.kind == EventKind::QueueCancelled).collect();
    assert_eq!(cancelled.len(), 1, "{:?}", ended.events);
    assert_eq!(cancelled[0].row, RowRef::new(RowKind::QueueEntry, runner(&job).key()));
    assert_eq!(cancelled[0].detail["why"], "its job ended");
    for resource in [&plotter, &key] {
        assert!(ended.events.iter().any(|e| e.kind == EventKind::ResourceGivenBack && e.row.id == resource.as_str()), "{resource}: {:?}", ended.events);
        assert!(holders(&w, resource).is_empty(), "{resource}: given back, with a lease or none");
    }
    assert!(entry(&w, &job).is_none(), "an ended job waits for nothing");
    w.ok(World::agent(&other), give_back(&printer));
    assert!(holders(&w, &printer).is_empty(), "never granted to the ended job");
    // Nothing is left for the tick.
    let ticked = w.tick();
    assert!(!ticked.iter().any(|e| matches!(e.kind, EventKind::QueueCancelled | EventKind::ResourceGivenBack)), "{ticked:?}");
}

/// PE-1 (`n1`): a thread's own stop of its job answers with the stop alone
/// (what the job waited for or held may be behind a wall from a thread
/// that stops it), so its wait stays until the hub's next tick. Room made
/// meanwhile is never granted to it: the printer given back goes to
/// nobody. The tick lets the wait and both holds go, as the hub.
#[test]
fn a_job_its_thread_stopped_is_granted_nothing_and_let_go_of_on_the_hubs_tick() {
    let (mut w, thread) = world();
    let (job, other, [printer, plotter, key]) = waiting_and_holding(&mut w, &thread);
    let stopped = w.ok(World::agent(&thread), Command::JobStop(OnJob { job: job.clone() }));
    assert!(stopped.events.iter().any(|e| e.kind == EventKind::JobEnded), "{:?}", stopped.events);
    assert!(!stopped.events.iter().any(|e| matches!(e.kind, EventKind::QueueCancelled | EventKind::ResourceGivenBack)), "{:?}", stopped.events);
    assert!(entry(&w, &job).is_some(), "left for the hub");
    let given = w.ok(World::agent(&other), give_back(&printer));
    assert!(!given.events.iter().any(|e| e.kind == EventKind::QueueAdmitted), "{:?}", given.events);
    assert!(holders(&w, &printer).is_empty(), "never granted to the ended job");
    let ticked = w.tick();
    assert!(ticked.iter().any(|e| e.kind == EventKind::QueueCancelled && e.row == RowRef::new(RowKind::QueueEntry, runner(&job).key()) && e.actor == Actor::Hub), "{ticked:?}");
    for resource in [&plotter, &key] {
        assert!(ticked.iter().any(|e| e.kind == EventKind::ResourceGivenBack && e.row.id == resource.as_str()), "{resource}: {ticked:?}");
        assert!(holders(&w, resource).is_empty(), "{resource}: given back, with a lease or none");
    }
    assert!(entry(&w, &job).is_none());
    assert!(!w.tick().iter().any(|e| matches!(e.kind, EventKind::QueueCancelled | EventKind::ResourceGivenBack)), "once");
}

/// PE-2: the hub admits a job only to a resource, so its wait is moved to
/// another resource and never to a place, role, model or account, where it
/// would wait for ever. Refused, it still waits as it did.
#[test]
fn a_jobs_wait_in_the_queue_moves_only_to_another_resource() {
    let (mut w, thread) = world();
    let (job, _, [printer, plotter, _]) = waiting_and_holding(&mut w, &thread);
    let reason = invalid_reason(w.refused(w.member(), move_to_model(&job)));
    assert!(reason.contains(job.as_str()) && reason.contains("only for a resource"), "{reason}");
    assert_eq!(entry(&w, &job).unwrap().waits_for, Capacity::Resource { resource: printer.clone() }, "it still waits for the printer");
    let other = w.resource("The other printer", 1);
    w.ok(w.member(), Command::QueueMove(QueueMove { who: runner(&job), to: Capacity::Resource { resource: other.clone() } }));
    assert!(entry(&w, &job).is_none(), "the other printer had room: granted at once");
    assert_eq!(holders(&w, &other), vec![runner(&job)]);
    assert_eq!(holders(&w, &plotter), vec![runner(&job)]);
}

/// m2: the member's own stop lets the job's wait and holds go at once, in
/// its own answer (the member sees all of it): nothing is left for the
/// tick.
#[test]
fn a_job_the_member_stopped_is_let_go_of_in_the_members_own_answer() {
    let (mut w, thread) = world();
    let (job, _, [printer, plotter, key]) = waiting_and_holding(&mut w, &thread);
    let stopped = w.ok(w.member(), Command::JobStop(OnJob { job: job.clone() }));
    assert!(stopped.events.iter().any(|e| e.kind == EventKind::QueueCancelled && e.row == RowRef::new(RowKind::QueueEntry, runner(&job).key())), "{:?}", stopped.events);
    for resource in [&plotter, &key] {
        assert!(stopped.events.iter().any(|e| e.kind == EventKind::ResourceGivenBack && e.row.id == resource.as_str()), "{resource}: {:?}", stopped.events);
        assert!(holders(&w, resource).is_empty(), "{resource}");
    }
    assert!(entry(&w, &job).is_none());
    assert_eq!(holders(&w, &printer).len(), 1, "the printer stays with the thread that holds it");
    assert!(!w.tick().iter().any(|e| matches!(e.kind, EventKind::QueueCancelled | EventKind::ResourceGivenBack)), "nothing left for the tick");
}

/// m1: a job that ended takes nothing and waits for nothing: what it took,
/// nothing would ever give back.
#[test]
fn a_job_that_ended_takes_no_resource() {
    let (mut w, thread) = world();
    let job = job(&mut w, &thread, true);
    w.ok(w.member(), Command::JobStop(OnJob { job: job.clone() }));
    let free = w.resource("The free printer", 1);
    let busy = w.resource("The busy printer", 1);
    let project = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap().project.expect("its project");
    let other = w.thread(Some(&project), "Prints");
    w.ok(World::agent(&other), take(&busy));
    for (resource, lease) in [(&free, None), (&free, Some(60_000)), (&busy, None)] {
        assert_eq!(w.refused(w.member(), take_for(&job, resource, lease)), Rejected::Conflict { reason: "the job has ended".into() }, "{resource}");
    }
    assert!(holders(&w, &free).is_empty());
    assert!(entry(&w, &job).is_none(), "nor waits for one");
}

/// m4: a job whose row is gone (a record that lost it) is granted nothing
/// (`admit`) and is let go of on the hub's next tick, as one that ended.
#[test]
fn a_job_whose_row_is_gone_is_granted_nothing_and_let_go_of_on_the_hubs_tick() {
    let dir = std::env::temp_dir().join(format!("pill-queue-sandbox-jobs-{}-{}", std::process::id(), ulid::Ulid::new()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(SqliteStore::open(&path).unwrap());
    let ops = w.project("Ops");
    w.hive(&ops);
    provider(&mut w);
    let thread = w.thread(Some(&ops), "Builds");
    let (job, other, [printer, plotter, key]) = waiting_and_holding(&mut w, &thread);
    let raw = rusqlite::Connection::open(&path).unwrap();
    let gone = raw.execute(&format!("UPDATE r_{} SET gone = 1 WHERE id = ?1", RowKind::Job.as_str()), [job.as_str()]).unwrap();
    drop(raw);
    assert_eq!(gone, 1, "the premise: its row went");
    assert!(w.store.find::<Job>(job.as_str()).unwrap().is_none(), "the premise: no job row");
    let given = w.ok(World::agent(&other), give_back(&printer));
    assert!(!given.events.iter().any(|e| e.kind == EventKind::QueueAdmitted), "{:?}", given.events);
    assert!(holders(&w, &printer).is_empty(), "never granted to a job that is gone");
    let ticked = w.tick();
    assert!(ticked.iter().any(|e| e.kind == EventKind::QueueCancelled && e.row == RowRef::new(RowKind::QueueEntry, runner(&job).key())), "{ticked:?}");
    for resource in [&plotter, &key] {
        assert!(ticked.iter().any(|e| e.kind == EventKind::ResourceGivenBack && e.row.id == resource.as_str()), "{resource}: {ticked:?}");
        assert!(holders(&w, resource).is_empty(), "{resource}");
    }
    assert!(entry(&w, &job).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
