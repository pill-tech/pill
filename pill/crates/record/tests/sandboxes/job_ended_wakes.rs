//! A job's end wakes what waits on it, once, without polling (Token
//! Efficiency Fix 1).
//!
//! A thread's own job, and one started on a yes, wakes the thread that
//! asked for it once when it ends (`notify_on_end`, on by default for
//! them; a member's Play or terminal job is off unless asked); `false`
//! opts out. It is told in one `job-ended:` message, never steered into a
//! running turn: how it ended, its exit code (`none` when it has none),
//! `output_bytes` and `next`, why, and for a failure the last of what it
//! printed, cut on a character boundary and fenced. Every terminal state
//! wakes it, a job that never started too (#11179: a pre-create
//! `queued -> failed`, with no `job.started`, no placement and no exit
//! code, says why).
//!
//! `job.ended` (the waiter's own jobs) and `job.ended:<job>` are events
//! only the hub fires: a report naming one is refused, as is an item that
//! would close on one. A wake or wait on `job.ended:<job>` fires when the
//! job ends, at once when it has ended already, and on the tick for one a
//! paused project held; one out of reach or sight is refused word for word
//! as an unknown job. A thread is told once per job, however many of its
//! wakes fire, and jobs that end close together fold into one message;
//! reading an ended job's output (`hub.job_observed`) takes it out of that
//! message, and the message goes once no job is left in it.
//!
//! Run with `cargo test -p pill-record --test sandboxes job_ended_wakes::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, JOB_ENDED_MSG};

fn heavy_provider(w: &mut World) {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
}

/// A project with its Hive and a worker, and the heavy-jobs sandbox.
fn project(w: &mut World, name: &str) -> (ProjectId, ThreadId) {
    if w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().is_none_or(|ws| ws.sandbox_providers.is_empty()) {
        heavy_provider(w);
    }
    let p = w.project(name);
    w.hive(&p);
    let worker = w.thread(Some(&p), &format!("{name} worker"));
    (p, worker)
}

fn start(thread: &ThreadId, command: &str, sandbox: Option<JobSandbox>, notify_on_end: Option<bool>) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: command.into(), place: None, sandbox, notify_on_end, node: None, folder: None, if_allowed: false })
}

/// A job a thread's agent starts itself in a new sandbox: unasked.
/// Each its own command: the very same one again while the first is queued
/// or running would be that job (a retry), not another.
fn own_job(w: &mut World, thread: &ThreadId, notify_on_end: Option<bool>) -> JobId {
    static STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = STARTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    made(&w.ok(World::agent(thread), start(thread, &format!("cargo test --locked -- run{n}"), Some(JobSandbox::default()), notify_on_end)))
}

/// A job the member starts on a thread's machine (a Play or the terminal).
fn members_job(w: &mut World, thread: &ThreadId, notify_on_end: Option<bool>) -> JobId {
    made(&w.ok(w.member(), start(thread, "ls", None, notify_on_end)))
}

/// A job `asker` asks the member for on another thread: his yes starts it,
/// and its end wakes the asker.
fn asked_for(w: &mut World, asker: &ThreadId, on: &ThreadId) -> JobId {
    let raised = w.ok(World::agent(asker), start(on, "cargo test", None, None));
    let Output::Raised { ask } = &raised.output else { panic!("asked of the member: {:?}", raised.output) };
    let ask = (**ask).clone();
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    let kept = match &w.ask(&ask.id).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), Command::JobStart(kept));
    made(&w.store.apply(&envelope, w.now).unwrap())
}

fn set(job: &JobId, state: JobState, exit_code: Option<i32>, reason: Option<&str>, output_bytes: u64, output_tail: Option<&str>) -> Command {
    Command::HubJobState(JobStateSet { job: job.clone(), state, exit_code, reason: reason.map(str::to_owned), placement: None, output_bytes, output_tail: output_tail.map(str::to_owned), sandbox_id: None, sandbox_destroyed: false })
}

fn ends(w: &mut World, job: &JobId, state: JobState, exit_code: Option<i32>, reason: Option<&str>, output_bytes: u64, tail: Option<&str>) -> Applied {
    w.hub(set(job, state, exit_code, reason, output_bytes, tail)).unwrap()
}

fn runs(w: &mut World, job: &JobId) {
    w.hub(set(job, JobState::Running, None, None, 0, None)).unwrap();
}

fn job(w: &World, id: &JobId) -> Job {
    w.store.find::<Job>(id.as_str()).unwrap().unwrap()
}

fn thread_row(w: &World, thread: &ThreadId) -> Thread {
    w.store.find::<Thread>(thread.as_str()).unwrap().unwrap()
}

/// The `job-ended:` messages waiting in a thread's queue.
fn ended_msgs(w: &World, thread: &ThreadId) -> Vec<QueuedMessage> {
    thread_row(w, thread).queued.into_iter().filter(|m| m.id.starts_with(JOB_ENDED_MSG) && matches!(m.by, Actor::Hub)).collect()
}

/// Every job a thread's `job-ended:` messages tell, in order.
fn told_jobs(w: &World, thread: &ThreadId) -> Vec<JobId> {
    ended_msgs(w, thread).into_iter().flat_map(|m| m.job_ended.into_iter().map(|e| e.job)).collect()
}

fn wake_set(target: WakeTarget, event: &str) -> Command {
    Command::WakeSet(WakeSet { id: None, target, due_at: None, event: Some(event.into()) })
}

fn on_thread(thread: &ThreadId) -> WakeTarget {
    WakeTarget::Thread { thread: thread.clone() }
}

fn on_item(item: &ItemId) -> WakeTarget {
    WakeTarget::Item { item: item.clone() }
}

fn named(job: &JobId) -> String {
    format!("job.ended:{job}")
}

fn wake(w: &World, id: &WakeId) -> Wake {
    w.store.find::<Wake>(id.as_str()).unwrap().unwrap()
}

fn observe(w: &mut World, job: &JobId, thread: &ThreadId) -> Applied {
    w.hub(Command::HubJobObserved(JobObserved { job: job.clone(), thread: thread.clone(), turn: None })).unwrap()
}

fn invalid_reason(r: &Rejected) -> String {
    match r {
        Rejected::Invalid { reason } => reason.clone(),
        other => panic!("not refused as invalid: {other:?}"),
    }
}

/// An item of the project, owed by nobody, open.
fn item_in(w: &mut World, project: &ProjectId, title: &str) -> ItemId {
    let o = w.outcome(project, &format!("{title} outcome"));
    let (item, _) = w.file(w.member(), item_under(&o, title));
    item
}

// ----------------------------------------------------------- who is told

/// A thread's own job and one started on a yes wake it by default; the
/// member's Play does not, unless asked; `false` opts out.
#[test]
fn a_threads_job_wakes_it_once_and_a_members_play_does_not_unless_asked() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");

    let own = own_job(&mut w, &worker, None);
    let row = job(&w, &own);
    assert!(row.notify_on_end, "a thread's own job wakes it by default");
    assert_eq!(row.notify_thread.as_ref(), Some(&worker));

    let quiet = own_job(&mut w, &worker, Some(false));
    assert!(!job(&w, &quiet).notify_on_end, "`false` opts out");

    let play = members_job(&mut w, &worker, None);
    assert!(!job(&w, &play).notify_on_end, "a member's Play is fire and forget");
    let asked = members_job(&mut w, &worker, Some(true));
    assert!(job(&w, &asked).notify_on_end, "unless he asks");
    assert_eq!(job(&w, &asked).notify_thread.as_ref(), Some(&worker), "it wakes the thread it runs for");

    runs(&mut w, &own);
    ends(&mut w, &own, JobState::Done, Some(0), None, 42, None);
    let msgs = ended_msgs(&w, &worker);
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    let entry = &msgs[0].job_ended[0];
    assert_eq!((entry.state, entry.exit_code, entry.output_bytes), (JobState::Done, Some(0), 42));
    let text = &msgs[0].text;
    assert!(text.contains(own.as_str()) && text.contains("done") && text.contains("exit_code 0") && text.contains("output_bytes 42") && text.contains("next 42"), "{text}");
    assert!(text.contains("`job_output`") && text.contains("No need to wait or poll") && text.contains("`next` is the end offset"), "{text}");
    // A thread's default read is its newest bytes: never steered to the oldest.
    assert!(text.contains("`job_output` with no `after` gives its newest 6 KiB") && text.contains("`after: N` reads forward from N") && !text.contains("from `0`"), "{text}");
    assert_eq!(msgs[0].from_routine, None);
    assert_eq!(job(&w, &own).notified_threads, vec![worker.clone()]);

    // Ended again (a replay, a second end), or the tick: never told twice.
    let again = w.hub(set(&own, JobState::Failed, Some(1), None, 0, None)).unwrap();
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
    w.tick();
    assert_eq!(told_jobs(&w, &worker), vec![own.clone()]);

    // Opted out, and the member's Play: nothing told.
    ends(&mut w, &quiet, JobState::Done, Some(0), None, 1, None);
    ends(&mut w, &play, JobState::Done, Some(0), None, 1, None);
    assert_eq!(told_jobs(&w, &worker), vec![own.clone()], "opted out and the Play wake nobody");
    // Asked: told.
    ends(&mut w, &asked, JobState::Done, Some(0), None, 1, None);
    assert_eq!(told_jobs(&w, &worker), vec![own, asked]);
}

/// #11179: a job that fails before it was ever sent anywhere (no
/// `job.started`, no placement, no exit code, nothing printed) wakes its
/// thread once, saying why.
#[test]
fn an_early_queued_to_failed_wakes_its_thread_once_with_why() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let early = own_job(&mut w, &worker, None);
    assert_eq!(job(&w, &early).state, JobState::Queued);
    let why = "The folder could not be sent: the machine did not answer";
    let ended = ends(&mut w, &early, JobState::Failed, None, Some(why), 0, None);
    assert!(events_of(&ended.events, EventKind::JobStarted).is_empty(), "it never started");
    let row = job(&w, &early);
    assert_eq!((row.exit_code, row.output_bytes, row.placement.is_none()), (None, 0, true));

    let msgs = ended_msgs(&w, &worker);
    assert_eq!(msgs.len(), 1, "{msgs:?}");
    let entry = &msgs[0].job_ended[0];
    assert_eq!(entry.reason.as_deref(), Some(why));
    let text = &msgs[0].text;
    assert!(text.contains("failed") && text.contains("exit_code none") && text.contains("output_bytes 0") && text.contains("next 0"), "{text}");
    assert!(text.contains(&format!("reason: {why}")), "{text}");
    w.tick();
    assert_eq!(told_jobs(&w, &worker), vec![early]);
}

/// Every way a job ends wakes it: done, failed with its tail (bounded, on
/// a character boundary, fenced past any backticks it printed), stopped
/// while queued or running, and failed by a hub restart.
#[test]
fn every_terminal_state_wakes_and_a_failure_carries_a_bounded_tail() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");

    let failed = own_job(&mut w, &worker, None);
    runs(&mut w, &failed);
    // 4,000 two-byte characters then a fence of its own: over the ceiling.
    let printed = format!("{}\n```\nerror[E0308]: mismatched types\n````", "é".repeat(4_000));
    ends(&mut w, &failed, JobState::Failed, Some(101), None, 9_000, Some(&printed));
    let tail = job(&w, &failed).output_tail.expect("a failure keeps its tail");
    assert!(tail.len() <= JOB_ENDED_TAIL_BYTES && tail.len() > JOB_ENDED_TAIL_BYTES - 2, "{}", tail.len());
    assert!(printed.ends_with(&tail) && tail.ends_with("````"), "the newest bytes are kept");
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains("exit_code 101") && text.contains("failure tail"), "{text}");
    assert!(text.contains("\n`````\n"), "the fence is longer than anything it printed: {text}");

    // A success carries no tail, whatever the hub sent.
    let done = own_job(&mut w, &worker, None);
    ends(&mut w, &done, JobState::Done, Some(0), None, 5, Some("fine"));
    assert_eq!(job(&w, &done).output_tail, None);

    // Stopped while queued (`job.stop`), and while running.
    let queued = own_job(&mut w, &worker, None);
    // Stopped by the member (not by the thread itself, which is never
    // woken for its own stop).
    w.ok(w.member(), Command::JobStop(OnJob { job: queued.clone() }));
    assert_eq!(job(&w, &queued).state, JobState::Stopped);
    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 10, None);

    // Failed as the hub restarted.
    let restarted = own_job(&mut w, &worker, None);
    runs(&mut w, &restarted);
    ends(&mut w, &restarted, JobState::Failed, None, Some("The hub restarted while it ran"), 0, None);

    let told = told_jobs(&w, &worker);
    assert_eq!(told, vec![failed, done, queued.clone(), running.clone(), restarted.clone()], "each told once, folded in one message");
    assert_eq!(ended_msgs(&w, &worker).len(), 1, "jobs that end while one waits join it");
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.starts_with("Jobs ended."), "{text}");
    assert!(text.contains(&format!("`{queued}` stopped")) && text.contains("reason: stopped before it started"), "{text}");
    assert!(text.contains(&format!("`{restarted}` failed")) && text.contains("reason: The hub restarted while it ran"), "{text}");
}

/// A job started on the member's yes wakes the thread that asked for it.
#[test]
fn a_job_started_on_a_yes_wakes_the_thread_that_asked() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    let raised = w.ok(World::agent(&build), start(&build, "cargo test --locked", None, None));
    let Output::Raised { ask } = &raised.output else { panic!("asked of the member: {:?}", raised.output) };
    let ask = (**ask).clone();
    w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
    let kept = match &w.ask(&ask.id).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    };
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), w.member(), Command::JobStart(kept));
    let started = w.store.apply(&envelope, w.now).unwrap();
    let id: JobId = made(&started);
    let row = job(&w, &id);
    assert!(row.notify_on_end, "a job started on a yes wakes the asker");
    assert_eq!(row.notify_thread.as_ref(), Some(&build));
    ends(&mut w, &id, JobState::Failed, Some(2), None, 3, Some("boom"));
    assert_eq!(told_jobs(&w, &build), vec![id]);
}

/// A job asked for with `notify_on_end: false` is never promised a wake:
/// the yes still names its id and `job_output`.
#[test]
fn a_yes_to_a_job_that_opted_out_promises_no_wake() {
    let mut w = World::new();
    let build = w.thread(None, "Build");
    for (notify, promised) in [(Some(false), false), (None, true)] {
        let raised = w.ok(World::agent(&build), start(&build, "cargo test --locked", None, notify));
        let Output::Raised { ask } = &raised.output else { panic!("asked of the member: {:?}", raised.output) };
        let ask = (**ask).clone();
        w.ok(w.member(), Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }));
        let said: String = thread_row(&w, &build).queued.iter().map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
        let line = said.lines().rfind(|l| l.contains("so the job starts as")).unwrap_or_else(|| panic!("{said}")).to_owned();
        assert!(line.contains("`job_output`") && line.contains("job_"), "{line}");
        assert_eq!(line.contains("woken"), promised, "{notify:?}: {line}");
    }
}

// ------------------------------------------------------- wakes and waits

/// A wake or wait on `job.ended:<job>` fires when it ends, or at once when
/// it ended already; `item.file`, `item.wait` and `item.park` alike.
#[test]
fn wakes_and_waits_on_a_job_end_fire_before_and_after_it_ends() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let peer = w.thread(Some(&p), "Peer");
    let play = members_job(&mut w, &worker, None);

    // Set before it ends: pending, then fired with one message.
    let early: WakeId = made(&w.ok(World::agent(&peer), wake_set(on_thread(&peer), &named(&play))));
    assert_eq!(wake(&w, &early).state, WakeState::Pending);
    let waiting = item_in(&mut w, &p, "Ship once built");
    w.ok(w.member(), Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: waiting.clone() }, on: WaitOn::Event { pattern: named(&play) }, why: "after the build".into(), stuck_after: None }));
    runs(&mut w, &play);
    ends(&mut w, &play, JobState::Done, Some(0), None, 7, None);
    assert_eq!(wake(&w, &early).state, WakeState::Fired);
    assert_eq!(told_jobs(&w, &peer), vec![play.clone()]);
    assert!(told_jobs(&w, &worker).is_empty(), "the member's Play wakes only who waits on it");
    assert!(w.item(&waiting).waits_on.iter().all(|wait| !wait.open()), "the item's wait resolved");

    // Set after it ended: fired at once.
    let late_peer = w.thread(Some(&p), "Late peer");
    let late: WakeId = made(&w.ok(World::agent(&late_peer), wake_set(on_thread(&late_peer), &named(&play))));
    assert_eq!(wake(&w, &late).state, WakeState::Fired);
    assert_eq!(told_jobs(&w, &late_peer), vec![play.clone()]);

    let waits_late = item_in(&mut w, &p, "Waits late");
    w.ok(w.member(), Command::ItemWait(ItemWait { item: waits_late.clone(), on: vec![NewWait { on: WaitOn::Event { pattern: named(&play) }, stuck_after: None, when: None, on_skip: Default::default() }], replace: false }));
    assert!(w.item(&waits_late).waits_on.iter().all(|wait| !wait.open()), "item.wait on an ended job resolves at once");

    let o = w.outcome(&p, "Filed late");
    let filed = ItemFile { waits_on: vec![NewWait { on: WaitOn::Event { pattern: named(&play) }, stuck_after: None, when: None, on_skip: Default::default() }], ..item_under(&o, "Files late") };
    let (filed, _) = w.file(w.member(), filed);
    assert!(w.item(&filed).waits_on.iter().all(|wait| !wait.open()), "item.file waiting on an ended job resolves at once");

    let parked = item_in(&mut w, &p, "Parked");
    w.ok(w.member(), Command::ItemPark(ItemPark { item: parked.clone(), until: None, event: Some(named(&play)), epoch: None }));
    assert_eq!(w.item(&parked).state, ItemState::Open, "parked on an ended job, it is back at once");

    // An item's own wake set before the end fires with it.
    let second = members_job(&mut w, &worker, None);
    let item_wake = item_in(&mut w, &p, "Woken by a job");
    let iw: WakeId = made(&w.ok(w.member(), wake_set(on_item(&item_wake), &named(&second))));
    ends(&mut w, &second, JobState::Done, Some(0), None, 0, None);
    assert_eq!(wake(&w, &iw).state, WakeState::Fired);
}

/// An item its owner filed for itself, moved on once that thread is removed,
/// is its project's as any other: under an outcome it is owed by no thread,
/// and the worker that claims it parks it on its own job; under none, it goes
/// to the end of the project's unfiled ones.
#[test]
fn an_item_moved_on_from_a_removed_owner_waits_on_its_workers_job() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let outcome = w.outcome(&p, "The release");
    let owner = w.discussion(&p, "Planning");
    let filing = |thread: Option<&ThreadId>, title: &str| ItemFile { outcome: None, project: thread.is_none().then(|| p.clone()), thread: thread.cloned(), ..item_under(&outcome, title) };
    let (item, _) = w.file(w.member(), filing(Some(&owner), "Cut the build"));
    let (unfiled, _) = w.file(w.member(), filing(None, "Tidy the notes"));
    let (last, _) = w.file(w.member(), filing(None, "Tidy the drafts"));
    assert_eq!((w.item(&item).thread.as_ref(), w.item(&unfiled).thread.as_ref()), (Some(&owner), None), "the premise");
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: owner.clone() }.into()));

    let moving = |outcome: Option<&OutcomeId>| Command::ItemMove(ItemMove { item: item.clone(), outcome: outcome.cloned(), project: Some(p.clone()), rank: None });
    w.ok(w.member(), moving(None));
    assert!(w.item(&item).rank > w.item(&last).rank && w.item(&last).rank > w.item(&unfiled).rank, "at the end of the unfiled");
    w.ok(w.member(), moving(Some(&outcome)));
    let row = w.item(&item);
    assert_eq!((row.outcome.as_ref(), row.thread.as_ref()), (Some(&outcome), None), "owed by no thread");

    w.claim(&worker, &item, 60 * MINUTE).unwrap();
    let job = own_job(&mut w, &worker, Some(false));
    w.ok(World::agent(&worker), Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some(named(&job)), epoch: None }));
    assert_eq!(w.item(&item).state, ItemState::Later, "the premise: parked");
    ends(&mut w, &job, JobState::Done, Some(0), None, 0, None);
    assert_eq!(w.item(&item).state, ItemState::Open, "back as the job ends");
}

/// An item its owner filed for itself, in the project, under no outcome.
fn owed_by(w: &mut World, owner: &ThreadId, title: &str) -> ItemId {
    let project = thread_row(w, owner).project.expect("the premise: in a project");
    let outcome = w.outcome(&project, &format!("{title} outcome"));
    let (item, _) = w.file(w.member(), ItemFile { outcome: None, thread: Some(owner.clone()), ..item_under(&outcome, title) });
    item
}

fn removed(w: &mut World, thread: &ThreadId) {
    w.ok(w.member(), Command::ThreadRemove(OnThread { thread: thread.clone() }.into()));
    assert!(w.store.find::<Thread>(thread.as_str()).unwrap().is_none(), "the premise: gone");
}

fn wait_on(item: &ItemId, event: &str) -> Command {
    Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: WaitOn::Event { pattern: event.into() }, why: String::new(), stuck_after: None })
}

/// An item whose owner is removed is its project's where it stands, moved or
/// not: its wake and its wait on a job of the project, one set before the
/// owner went and one after, fire as the job ends. Claimed, it waits on any
/// job of the worker that claims it (the bare `job.ended`), which parks it on
/// one it names.
#[test]
fn an_item_whose_owner_is_gone_waits_on_its_projects_jobs() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let owner = w.discussion(&p, "Planning");
    let [waits, claimed] = ["Cut the build", "Tag the build"].map(|title| owed_by(&mut w, &owner, title));
    let build = own_job(&mut w, &worker, Some(false));
    w.ok(w.member(), wait_on(&waits, &named(&build)));
    removed(&mut w, &owner);
    assert_eq!(w.item(&waits).thread.as_ref(), Some(&owner), "the premise: still named by its row");

    let after: WakeId = made(&w.ok(w.member(), wake_set(on_item(&waits), &named(&build))));
    ends(&mut w, &build, JobState::Done, Some(0), None, 0, None);
    assert_eq!(wake(&w, &after).state, WakeState::Fired);
    assert!(w.item(&waits).waits_on.iter().all(|wait| !wait.open()), "the wait set before it went resolved");

    w.claim(&worker, &claimed, 60 * MINUTE).unwrap();
    w.ok(w.member(), wait_on(&claimed, "job.ended"));
    let bare = own_job(&mut w, &worker, Some(false));
    ends(&mut w, &bare, JobState::Done, Some(0), None, 0, None);
    assert!(w.item(&claimed).waits_on.iter().all(|wait| !wait.open()), "a job of the thread that claimed it is its own");
    let job = own_job(&mut w, &worker, Some(false));
    w.ok(World::agent(&worker), Command::ItemPark(ItemPark { item: claimed.clone(), until: None, event: Some(named(&job)), epoch: None }));
    assert_eq!(w.item(&claimed).state, ItemState::Later, "the premise: parked");
    ends(&mut w, &job, JobState::Done, Some(0), None, 0, None);
    assert_eq!(w.item(&claimed).state, ItemState::Open, "back as the job ends");
}

/// The bare `job.ended` is of the item's own jobs, and a thread that is gone
/// owes it none: a job it asked for in another thread, still running as it
/// went, is no more the item's than any of the project's.
#[test]
fn a_gone_owners_job_is_not_its_items_own() {
    for goes in [false, true] {
        let mut w = World::new();
        let (p, _) = project(&mut w, "Web");
        let owner = w.discussion(&p, "Planning");
        let mut create = new_thread(Some(&p), "Builds");
        create.parent = Some(ThreadParent { thread: owner.clone(), parent_as: ParentAs::Handoff });
        let handed: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        let item = owed_by(&mut w, &owner, "Cut the build");
        let build = asked_for(&mut w, &owner, &handed);
        assert_eq!((job(&w, &build).thread, job(&w, &build).notify_thread), (handed.clone(), Some(owner.clone())), "the premise: its end wakes the owner");
        w.ok(w.member(), wait_on(&item, "job.ended"));
        if goes {
            removed(&mut w, &owner);
            assert!(w.store.find::<Thread>(handed.as_str()).unwrap().is_some(), "the premise: the thread it runs in stays");
        }
        ends(&mut w, &build, JobState::Done, Some(0), None, 0, None);
        assert_eq!(w.item(&item).waits_on.iter().any(|wait| wait.open()), goes, "its owner gone: {goes}");
    }
}

/// One moved into a sealed project goes on naming its open owner
/// (`setting::removed_owner_keeps`), and is that project's all the same: the
/// jobs there reach it, and none from outside the wall does, its old
/// project's included.
#[test]
fn an_item_of_a_removed_owner_moved_behind_a_wall_waits_on_the_jobs_there_alone() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let owner = w.discussion(&p, "Planning");
    let item = owed_by(&mut w, &owner, "Cut the build");
    let vault = sealed_project(&mut w, "Vault");
    w.hive(&vault);
    let insider = w.thread(Some(&vault), "Insider");
    removed(&mut w, &owner);
    w.ok(w.member(), Command::ItemMove(ItemMove { item: item.clone(), outcome: None, project: Some(vault), rank: None }));
    assert_eq!(w.item(&item).thread.as_ref(), Some(&owner), "the premise: kept");

    let outside = own_job(&mut w, &worker, Some(false));
    let unknown: JobId = "job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
    let words = |w: &mut World, job: &JobId| invalid_reason(&w.refused(w.member(), wake_set(on_item(&item), &named(job)))).replace(job.as_str(), "<job>");
    assert_eq!(words(&mut w, &outside), words(&mut w, &unknown), "a job across the wall reads as none");

    let inside = own_job(&mut w, &insider, Some(false));
    let set: WakeId = made(&w.ok(w.member(), wake_set(on_item(&item), &named(&inside))));
    ends(&mut w, &inside, JobState::Done, Some(0), None, 0, None);
    assert_eq!(wake(&w, &set).state, WakeState::Fired);
}

/// Left to its open project, an item of a removed owner is reached no further
/// than any other there: not by another project's job, nor by a sealed one's,
/// though the owner was behind that very wall as it went.
#[test]
fn an_item_whose_owner_is_gone_is_reached_by_no_job_out_of_its_projects_sight() {
    let mut w = World::new();
    let (p, _) = project(&mut w, "Web");
    let (_, other) = project(&mut w, "Ops");
    let vault = sealed_project(&mut w, "Vault");
    w.hive(&vault);
    let insider = w.thread(Some(&vault), "Insider");
    let owner = w.discussion(&p, "Planning");
    let item = owed_by(&mut w, &owner, "Cut the build");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: owner.clone(), project: Some(vault) }));
    removed(&mut w, &owner);
    assert_eq!(w.item(&item).project.as_ref(), Some(&p), "the premise: its project's still");

    let unknown: JobId = "job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
    let words = |w: &mut World, job: &JobId| invalid_reason(&w.refused(w.member(), wake_set(on_item(&item), &named(job)))).replace(job.as_str(), "<job>");
    let none = words(&mut w, &unknown);
    for (whose, thread) in [("another project's", &other), ("the sealed project's", &insider)] {
        let job = own_job(&mut w, thread, Some(false));
        assert_eq!(words(&mut w, &job), none, "{whose} job reads as none");
    }
}

/// An item whose owner, there still, is across a sealed wall from its project
/// (moved behind one, or out of one) is reached by no job, the owner's own
/// included: what waited on one stays as it was, and one named now reads as a
/// job that is not there. The project's work sees the item, so its wake or
/// its wait going would tell of a job behind the wall. Owner and item on one
/// side, both go.
#[test]
fn an_item_whose_owner_is_across_a_wall_is_reached_by_no_job() {
    for (what, sealed_home, moves) in [("an open owner", false, false), ("a sealed owner", true, false), ("an owner moved behind a wall", false, true), ("an owner moved out of one", true, true)] {
        let mut w = World::new();
        let (web, _) = project(&mut w, "Web");
        let vault = sealed_project(&mut w, "Vault");
        w.hive(&vault);
        let (home, away) = if sealed_home { (&vault, &web) } else { (&web, &vault) };
        let owner = w.discussion(home, "Planning");
        let [bare, by_name] = ["Cut the build", "Tag the build"].map(|title| owed_by(&mut w, &owner, title));
        let build = own_job(&mut w, &owner, Some(false));
        w.ok(w.member(), wait_on(&bare, "job.ended"));
        w.ok(w.member(), wait_on(&by_name, &named(&build)));
        let set: WakeId = made(&w.ok(w.member(), wake_set(on_item(&by_name), &named(&build))));
        if moves {
            w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: owner.clone(), project: Some(away.clone()) }));
        }
        let row = w.item(&by_name);
        assert_eq!((row.project.as_ref(), row.thread.as_ref()), (Some(home), Some(&owner)), "{what}: the premise: its project's, owed by it");

        let unknown: JobId = "job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
        if moves {
            let words = |w: &mut World, job: &JobId| invalid_reason(&w.refused(w.member(), wake_set(on_item(&by_name), &named(job)))).replace(job.as_str(), "<job>");
            assert_eq!(words(&mut w, &build), words(&mut w, &unknown), "{what}: its job reads as none");
        }
        ends(&mut w, &build, JobState::Done, Some(0), None, 0, None);
        w.tick();
        let waits = |w: &World, item: &ItemId| w.item(item).waits_on.iter().any(|wait| wait.open());
        assert_eq!((waits(&w, &bare), waits(&w, &by_name)), (moves, moves), "{what}: still waiting, on any job of its own and on the one named");
        assert_eq!(wake(&w, &set).state, if moves { WakeState::Pending } else { WakeState::Fired }, "{what}: its wake");
    }
}

/// In no project, one whose owner is gone is nobody's: not even a job of the
/// thread that has it claimed reaches it.
#[test]
fn an_item_in_no_project_whose_owner_is_gone_is_reached_by_no_job() {
    let mut w = World::new();
    let (p, _) = project(&mut w, "Web");
    let outcome = w.outcome(&p, "The build");
    let [owner, worker] = ["Errands", "More errands"].map(|title| w.thread(None, title));
    let (item, _) = w.file(w.member(), ItemFile { outcome: None, thread: Some(owner.clone()), ..item_under(&outcome, "Cut the build") });
    w.claim(&worker, &item, 60 * MINUTE).unwrap();
    let job = own_job(&mut w, &worker, Some(false));
    let set: WakeId = made(&w.ok(w.member(), wake_set(on_item(&item), &named(&job))));
    removed(&mut w, &owner);
    let row = w.item(&item);
    assert_eq!((row.project.as_ref(), row.thread.as_ref(), row.claim.map(|claim| claim.thread)), (None, Some(&owner), Some(worker)), "the premise: claimed still");
    ends(&mut w, &job, JobState::Done, Some(0), None, 0, None);
    assert_eq!(wake(&w, &set).state, WakeState::Pending);
}

/// Told once per job however it is reached: its own end wake and an
/// explicit `job.ended:<job>` wake (and the bare `job.ended`), a replay,
/// and the tick.
#[test]
fn a_thread_is_told_once_however_many_of_its_wakes_fire() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let own = own_job(&mut w, &worker, None);
    let explicit: WakeId = made(&w.ok(World::agent(&worker), wake_set(on_thread(&worker), &named(&own))));
    let bare: WakeId = made(&w.ok(World::agent(&worker), wake_set(on_thread(&worker), "job.ended")));
    ends(&mut w, &own, JobState::Done, Some(0), None, 3, None);
    assert_eq!((wake(&w, &explicit).state, wake(&w, &bare).state), (WakeState::Fired, WakeState::Fired));
    assert_eq!(told_jobs(&w, &worker), vec![own.clone()]);
    assert!(!thread_row(&w, &worker).queued.iter().any(|m| m.id.starts_with("wake:")), "no wake message beside it");
    let _ = w.hub(set(&own, JobState::Done, Some(0), None, 3, None));
    w.tick();
    w.ok(World::agent(&worker), wake_set(on_thread(&worker), &named(&own)));
    assert_eq!(told_jobs(&w, &worker), vec![own], "still once");
}

/// A paused project holds the thread's wake: the job's end is told once it
/// runs again, on the tick.
#[test]
fn a_paused_project_holds_the_wake_until_it_resumes() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let own = own_job(&mut w, &worker, None);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "On hold".into(), keep: Keep::default() }));
    ends(&mut w, &own, JobState::Failed, None, Some("The machine went away"), 0, None);
    assert!(told_jobs(&w, &worker).is_empty(), "held while paused");
    let pending = w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending && wk.event.as_deref() == Some(named(&own).as_str())).count();
    assert_eq!(pending, 1, "one pending wake stands for it");
    w.tick();
    assert!(told_jobs(&w, &worker).is_empty(), "the tick holds it too");
    w.ok(w.member(), Command::ProjectResume(OnProject { project: p.clone() }));
    w.tick();
    assert_eq!(told_jobs(&w, &worker), vec![own.clone()]);
    w.tick();
    assert_eq!(told_jobs(&w, &worker), vec![own], "once");
}

// ------------------------------------------------- folding and reading

/// Jobs that end close together fold into one message; reading one's
/// output once it ended takes it out, and the message goes with the last.
/// Reading one that still runs takes nothing out.
#[test]
fn siblings_fold_into_one_message_and_reading_one_takes_it_out() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let jobs: Vec<JobId> = (0..3).map(|_| own_job(&mut w, &worker, None)).collect();

    // Read while it runs: nothing is let go.
    runs(&mut w, &jobs[1]);
    let early = observe(&mut w, &jobs[1], &worker);
    assert!(matches!(early.output, Output::Skipped { .. }), "{:?}", early.output);
    assert!(job(&w, &jobs[1]).notified_threads.is_empty());

    for job in &jobs {
        ends(&mut w, job, JobState::Done, Some(0), None, 1, None);
    }
    let msgs = ended_msgs(&w, &worker);
    assert_eq!(msgs.len(), 1, "one message for all three: {msgs:?}");
    assert_eq!(told_jobs(&w, &worker), jobs);

    observe(&mut w, &jobs[1], &worker);
    assert_eq!(told_jobs(&w, &worker), vec![jobs[0].clone(), jobs[2].clone()]);
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(!text.contains(jobs[1].as_str()) && text.contains(jobs[0].as_str()), "{text}");
    assert!(text.starts_with("Jobs ended."), "{text}");

    observe(&mut w, &jobs[0], &worker);
    let last = observe(&mut w, &jobs[2], &worker);
    assert!(ended_msgs(&w, &worker).is_empty(), "the message goes with its last job");
    assert_eq!(events_of(&last.events, EventKind::ThreadQueuedCancelled).len(), 1);
    // Read again: nothing more.
    let again = observe(&mut w, &jobs[2], &worker);
    assert!(matches!(again.output, Output::Skipped { .. }), "{:?}", again.output);
}

/// A thread that read an ended job's output before its wake was set is
/// never woken for it: its pending wake is let go.
#[test]
fn reading_an_ended_job_lets_its_pending_wake_go() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "On hold".into(), keep: Keep::default() }));
    let own = own_job(&mut w, &worker, None);
    ends(&mut w, &own, JobState::Done, Some(0), None, 0, None);
    observe(&mut w, &own, &worker);
    w.ok(w.member(), Command::ProjectResume(OnProject { project: p }));
    w.tick();
    assert!(told_jobs(&w, &worker).is_empty(), "it read it already");
    assert!(w.store.all::<Wake>().unwrap().iter().all(|wk| wk.state != WakeState::Pending));
}

// ------------------------------------------------------ reach and sight

/// `job.ended` and `job.ended:<job>` are the hub's alone: never reported,
/// never what an item closes on, never proof.
#[test]
fn job_end_events_are_never_reported_nor_closed_on() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let own = own_job(&mut w, &worker, None);
    let thing: ThingId = made(&w.ok(
        w.member(),
        Command::ThingUpsert(ThingUpsert { id: None, key: "pr-1".into(), kind: "pull_request".into(), source: "github".into(), title: Some("A PR".into()), url: None, state: Some("open".into()), version: None, project: None }),
    ));
    for event in ["job.ended".to_owned(), named(&own), "job.ended:".to_owned()] {
        let report = Command::ThingReport(ThingReport { thing: thing.clone(), state: None, version: None, event: Some(event.clone()), check: None });
        let why = invalid_reason(&w.refused(w.member(), report));
        assert!(why.contains("when a job ends"), "{why}");
        let o = w.outcome(&p, &format!("Closes on {event}"));
        let file = ItemFile { closes_on: ClosesOn::Event { pattern: event.clone() }, ..item_under(&o, "Never closes") };
        let why = invalid_reason(&w.refused(w.member(), Command::ItemFile(file)));
        assert!(why.contains("when a job ends"), "{why}");
    }
    // The ask's wording stays as it was.
    let report = Command::ThingReport(ThingReport { thing, state: None, version: None, event: Some("ask.answered".into()), check: None });
    assert!(invalid_reason(&w.refused(w.member(), report)).contains("when an ask is answered"));
    // Nothing woke.
    ends(&mut w, &own, JobState::Done, Some(0), None, 0, None);
    assert_eq!(told_jobs(&w, &worker), vec![own]);
}

/// Another project's job, or one behind a sealed wall, is refused word
/// for word as one that is not there; the bare `job.ended` fires for the
/// waiter's own jobs only.
#[test]
fn a_job_out_of_reach_is_refused_as_unknown_and_bare_is_own_only() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let (_, other) = project(&mut w, "Ops");
    let sealed = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: sealed.clone(), compartment: Some(compartment) }));
    w.hive(&sealed);
    let insider = w.thread(Some(&sealed), "Insider");

    let own = own_job(&mut w, &worker, None);
    let unknown: JobId = "job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
    let words = |w: &mut World, by: &ThreadId, job: &JobId| {
        let why = invalid_reason(&w.refused(World::agent(by), wake_set(on_thread(by), &named(job))));
        why.replace(job.as_str(), "<job>")
    };
    let as_unknown = words(&mut w, &other, &unknown);
    assert_eq!(words(&mut w, &other, &own), as_unknown, "another project's job reads as none");
    assert_eq!(words(&mut w, &insider, &own), as_unknown, "across a sealed wall too");
    let theirs = item_in(&mut w, &sealed, "Sealed item");
    let why = invalid_reason(&w.refused(w.member(), wake_set(on_item(&theirs), &named(&own))));
    assert!(why.contains("names no job whose end reaches it"), "{why}");

    // The bare name: the peer's wake never fires for the worker's job.
    let peer = w.thread(Some(&p), "Peer");
    let peers: WakeId = made(&w.ok(World::agent(&peer), wake_set(on_thread(&peer), "job.ended")));
    ends(&mut w, &own, JobState::Done, Some(0), None, 0, None);
    assert_eq!(wake(&w, &peers).state, WakeState::Pending);
    assert!(told_jobs(&w, &peer).is_empty());
    assert_eq!(told_jobs(&w, &worker), vec![own]);
}

/// Every way to wait on a job out of reach (another project's, or behind
/// a sealed wall) is refused in the same words as a job that is not there:
/// `wake.set`, `wait.add`, `item.file`, `item.wait` and `item.park` alike;
/// and an outsider never names a sealed project's job.
#[test]
fn every_wait_on_a_job_out_of_reach_reads_as_an_unknown_job() {
    let mut w = World::new();
    let (web, worker) = project(&mut w, "Web");
    let (ops, _) = project(&mut w, "Ops");
    let vault = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    w.hive(&vault);
    let insider = w.thread(Some(&vault), "Insider");

    let job = own_job(&mut w, &worker, None);
    let sealed_job = own_job(&mut w, &insider, None);
    let unknown: JobId = "job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".parse().unwrap();
    let on_event = |job: &JobId| WaitOn::Event { pattern: named(job) };
    // Each way to wait, on an item of `project`, naming `job`.
    let ways = |w: &mut World, project: &ProjectId, job: &JobId| -> Vec<(&'static str, Command)> {
        let item = item_in(w, project, &format!("Waits on {job}"));
        let o = w.outcome(project, &format!("Files on {job}"));
        vec![
            ("wake.set", wake_set(on_item(&item), &named(job))),
            ("wait.add", Command::WaitAdd(WaitAdd { retention_sources: Default::default(), waiter: Waiter::Item { item: item.clone() }, on: on_event(job), why: String::new(), stuck_after: None })),
            ("item.file", Command::ItemFile(ItemFile { waits_on: vec![NewWait { on: on_event(job), stuck_after: None, when: None, on_skip: Default::default() }], ..item_under(&o, "Filed waiting") })),
            ("item.wait", Command::ItemWait(ItemWait { item: item.clone(), on: vec![NewWait { on: on_event(job), stuck_after: None, when: None, on_skip: Default::default() }], replace: false })),
            ("item.park", Command::ItemPark(ItemPark { item, until: None, event: Some(named(job)), epoch: None })),
        ]
    };
    let unknown_words: Vec<(&str, String)> = ways(&mut w, &web, &unknown)
        .into_iter()
        .map(|(name, command)| (name, invalid_reason(&w.refused(w.member(), command)).replace(unknown.as_str(), "<job>")))
        .collect();
    for (what, project, named_job) in [("another project's", &ops, &job), ("a sealed project's item", &vault, &job), ("a sealed project's job", &web, &sealed_job)] {
        for ((name, command), (_, expected)) in ways(&mut w, project, named_job).into_iter().zip(&unknown_words) {
            let why = invalid_reason(&w.refused(w.member(), command)).replace(named_job.as_str(), "<job>");
            assert_eq!(&why, expected, "{name} on {what} reads as an unknown job");
        }
    }
    // An outsider (the open project's worker) never names the sealed job,
    // even on its own thread.
    let outsider = invalid_reason(&w.refused(World::agent(&worker), wake_set(on_thread(&worker), &named(&sealed_job)))).replace(sealed_job.as_str(), "<job>");
    let as_unknown = invalid_reason(&w.refused(World::agent(&worker), wake_set(on_thread(&worker), &named(&unknown)))).replace(unknown.as_str(), "<job>");
    assert_eq!(outsider, as_unknown);
    // Nothing was left waiting by the refusals.
    ends(&mut w, &job, JobState::Done, Some(0), None, 0, None);
    assert_eq!(told_jobs(&w, &worker), vec![job]);
}

/// The thread a job's end wakes is told only while the end still reaches
/// it: a job a parent asked for its helper, the helper moved since behind
/// a sealed wall, wakes the parent no more (nor leaves a wake held for it).
#[test]
fn the_thread_a_job_wakes_is_not_told_across_a_sealed_wall_it_moved_behind() {
    let mut w = World::new();
    let parent = w.thread(None, "Lead");
    let helper = |w: &mut World, title: &str| -> ThreadId {
        let mut create = new_thread(None, title);
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        create.origin = Some(ThreadOrigin::Thread { thread: parent.clone() });
        made(&w.ok(w.member(), Command::ThreadCreate(create)))
    };
    let (moves, stays) = (helper(&mut w, "Moves"), helper(&mut w, "Stays"));
    let moved_job = asked_for(&mut w, &parent, &moves);
    let kept_job = asked_for(&mut w, &parent, &stays);
    assert_eq!(job(&w, &moved_job).notify_thread.as_ref(), Some(&parent), "its end wakes the thread that asked");
    assert_eq!(job(&w, &moved_job).thread, moves);

    let vault = w.project("Vault");
    let compartment: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Vault's".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(compartment) }));
    w.hive(&vault);
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: moves.clone(), project: Some(vault) }));

    ends(&mut w, &moved_job, JobState::Failed, Some(1), None, 4, Some("boom"));
    ends(&mut w, &kept_job, JobState::Done, Some(0), None, 0, None);
    assert_eq!(told_jobs(&w, &parent), vec![kept_job], "only the job still on its side of the wall");
    assert!(!job(&w, &moved_job).notified_threads.contains(&parent));
    w.tick();
    let held = w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending && wk.event.as_deref() == Some(named(&moved_job).as_str())).count();
    assert_eq!(held, 0, "no held wake for it either");
}

/// Within one message the newest failures' tails show whole, to 12 KiB in
/// all; an older one past it says to read it with `job_output`, from no
/// `after` (its newest bytes, where the failure is). Reading a
/// newer one gives an older one its tail back.
#[test]
fn a_messages_failure_tails_keep_to_its_budget_newest_first() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let jobs: Vec<JobId> = (0..4).map(|_| own_job(&mut w, &worker, None)).collect();
    for (i, job) in jobs.iter().enumerate() {
        let tail = format!("{}tail-of-{i}", "x".repeat(5_000));
        ends(&mut w, job, JobState::Failed, Some(1), None, 20_000, Some(&tail));
    }
    let text = ended_msgs(&w, &worker)[0].text.clone();
    let shown: Vec<bool> = (0..4).map(|i| text.contains(&format!("tail-of-{i}"))).collect();
    assert_eq!(shown, vec![false, false, true, true], "the newest two: {text}");
    assert_eq!(text.matches(&"x".repeat(5_000)).count(), 2, "two whole tails, within the budget");
    for job in &jobs[..2] {
        assert!(text.contains(&format!("failure tail omitted (message budget); call `job_output` for `{job}`\n")), "{text}");
    }
    // The tail is kept once, on the job: never in the thread's message row.
    assert!(serde_json::to_string(&ended_msgs(&w, &worker)[0].job_ended).unwrap().len() < 2_000);

    // The newest read: the next older one shows its tail again.
    observe(&mut w, &jobs[3], &worker);
    let text = ended_msgs(&w, &worker)[0].text.clone();
    let shown: Vec<bool> = (0..3).map(|i| text.contains(&format!("tail-of-{i}"))).collect();
    assert_eq!(shown, vec![false, true, true], "{text}");
    assert!(!text.contains(jobs[3].as_str()));
    assert!(text.contains(&format!("call `job_output` for `{}`\n", jobs[0])));
}

/// A thread that stops its own job is never woken for that stop, queued or
/// running; a stop by anyone else (the member, Hive) wakes it once.
#[test]
fn a_thread_is_not_woken_for_its_own_stop_but_is_for_anothers() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);

    let queued = own_job(&mut w, &worker, None);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: queued.clone() }));
    assert_eq!(job(&w, &queued).state, JobState::Stopped);
    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: running.clone() }));
    // Running, the stop is not its end yet: marked as the stopper, not
    // counted told until the node says how it ended.
    let row = job(&w, &running);
    assert!(row.self_stopped, "marked as stopped by its own");
    assert!(!row.notified_threads.contains(&worker), "not told before it ends");
    ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 3, None);
    assert!(told_jobs(&w, &worker).is_empty(), "never woken for its own stop");
    assert!(thread_row(&w, &worker).queued.is_empty(), "nothing at all queued for it");
    assert!(!job(&w, &running).notified_threads.contains(&worker), "not counted told: a wake of its own on it is still told");

    // The member's stop, and Hive's, wake it once each.
    let by_member = own_job(&mut w, &worker, None);
    w.ok(w.member(), Command::JobStop(OnJob { job: by_member.clone() }));
    let by_hive = own_job(&mut w, &worker, None);
    runs(&mut w, &by_hive);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: by_hive.clone() }));
    ends(&mut w, &by_hive, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(told_jobs(&w, &worker), vec![by_member, by_hive]);
}

/// R1: a thread stopping its own running job races the job's own end. An
/// end that reached the record first, or that the node reports as done or
/// failed though the stop was sent (it finished before the stop reached
/// it), is news to the thread: it is told how it really ended. Only an
/// end that is its stop (`Stopped`) is kept from it, and only as the
/// automatic wake: a wake of its own is told
/// ([`a_wake_a_thread_set_on_its_own_stopped_job_is_never_swallowed`]).
#[test]
fn a_running_job_its_thread_stopped_still_tells_an_end_that_came_first() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");

    // Done before the stop reached its node.
    let done = own_job(&mut w, &worker, None);
    runs(&mut w, &done);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: done.clone() }));
    ends(&mut w, &done, JobState::Done, Some(0), None, 12, None);
    assert_eq!(told_jobs(&w, &worker), vec![done.clone()], "a done end is told though it asked to stop it");
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains(&format!("`{done}` done")) && text.contains("exit_code 0"), "{text}");

    // Failed before the stop reached it: told with its tail.
    let failed = own_job(&mut w, &worker, None);
    runs(&mut w, &failed);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: failed.clone() }));
    ends(&mut w, &failed, JobState::Failed, Some(101), None, 40, Some("error: it broke"));
    assert_eq!(told_jobs(&w, &worker), vec![done.clone(), failed.clone()], "a failed end is told though it asked to stop it");
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains(&format!("`{failed}` failed")) && text.contains("error: it broke"), "{text}");

    // Stopped by its stop: told nothing, and nothing else is queued.
    let stopped = own_job(&mut w, &worker, None);
    runs(&mut w, &stopped);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: stopped.clone() }));
    let queue_before: Vec<String> = thread_row(&w, &worker).queued.iter().map(|m| m.id.clone()).collect();
    ends(&mut w, &stopped, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(told_jobs(&w, &worker), vec![done, failed], "never woken for its own stop");
    let queue_after: Vec<String> = thread_row(&w, &worker).queued.iter().map(|m| m.id.clone()).collect();
    assert_eq!(queue_after, queue_before, "nothing else queued for it either");
}

/// The thread's whole queue: each message's id, and the jobs a `job-ended:`
/// one tells (M2: a wake message beside it would show).
fn queue_of(w: &World, thread: &ThreadId) -> Vec<(String, Vec<JobId>)> {
    thread_row(w, thread).queued.into_iter().map(|m| (m.id, m.job_ended.into_iter().map(|e| e.job).collect())).collect()
}

/// One `job-ended:` message telling exactly these jobs, and nothing else.
fn told_only(w: &World, thread: &ThreadId, jobs: &[JobId]) {
    let queue = queue_of(w, thread);
    assert_eq!(queue.len(), 1, "one message and nothing beside it: {queue:?}");
    assert!(queue[0].0.starts_with(JOB_ENDED_MSG), "{queue:?}");
    assert_eq!(queue[0].1, jobs, "{queue:?}");
}

/// P2-1: only the automatic wake is kept from a thread for its own stop. A
/// wake it set itself on the job, before the stop landed or after, wakes
/// it once, as does a bare `job.ended` (never used up in silence); the job
/// is then counted told, so it is never told twice.
#[test]
fn a_wake_a_thread_set_on_its_own_stopped_job_is_never_swallowed() {
    let mut w = World::new();
    let (p, _) = project(&mut w, "Web");

    // Named, set before its stop lands: woken once when `Stopped` does.
    let before = w.thread(Some(&p), "Waits, then stops");
    let job_a = own_job(&mut w, &before, None);
    runs(&mut w, &job_a);
    w.ok(World::agent(&before), Command::JobStop(OnJob { job: job_a.clone() }));
    let early: WakeId = made(&w.ok(World::agent(&before), wake_set(on_thread(&before), &named(&job_a))));
    assert_eq!(wake(&w, &early).state, WakeState::Pending);
    ends(&mut w, &job_a, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(wake(&w, &early).state, WakeState::Fired);
    told_only(&w, &before, std::slice::from_ref(&job_a));
    assert!(job(&w, &job_a).notified_threads.contains(&before));
    // Said again, or the tick: still once.
    let _ = w.hub(set(&job_a, JobState::Stopped, None, Some("Stopped"), 0, None));
    w.tick();
    told_only(&w, &before, std::slice::from_ref(&job_a));

    // Named, set after `Stopped` landed: nothing until then, then once.
    let after = w.thread(Some(&p), "Stops, then waits");
    let job_b = own_job(&mut w, &after, None);
    runs(&mut w, &job_b);
    w.ok(World::agent(&after), Command::JobStop(OnJob { job: job_b.clone() }));
    ends(&mut w, &job_b, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert!(queue_of(&w, &after).is_empty(), "its own stop: nothing");
    let late: WakeId = made(&w.ok(World::agent(&after), wake_set(on_thread(&after), &named(&job_b))));
    assert_eq!(wake(&w, &late).state, WakeState::Fired);
    told_only(&w, &after, std::slice::from_ref(&job_b));
    w.ok(World::agent(&after), wake_set(on_thread(&after), &named(&job_b)));
    w.tick();
    told_only(&w, &after, std::slice::from_ref(&job_b));

    // Bare, with a second own job that wakes nobody when it ends: the
    // self-stopped end still wakes the thread, never using the wake up in
    // silence.
    let bare = w.thread(Some(&p), "Waits on any of its jobs");
    let stopped = own_job(&mut w, &bare, None);
    let quiet = own_job(&mut w, &bare, Some(false));
    runs(&mut w, &stopped);
    runs(&mut w, &quiet);
    let any: WakeId = made(&w.ok(World::agent(&bare), wake_set(on_thread(&bare), "job.ended")));
    w.ok(World::agent(&bare), Command::JobStop(OnJob { job: stopped.clone() }));
    ends(&mut w, &stopped, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(wake(&w, &any).state, WakeState::Fired);
    told_only(&w, &bare, std::slice::from_ref(&stopped));
    ends(&mut w, &quiet, JobState::Done, Some(0), None, 0, None);
    told_only(&w, &bare, std::slice::from_ref(&stopped));
}

/// M1: a self-stopped job ending while its project is paused. Ended by
/// that stop (`Stopped`), it leaves no held wake and tells nothing on
/// resume; ended first (`Done`), it is held and told once on resume.
#[test]
fn a_self_stopped_job_ending_while_paused_is_held_only_for_an_end_that_came_first() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let by_stop = own_job(&mut w, &worker, None);
    let first = own_job(&mut w, &worker, None);
    for job in [&by_stop, &first] {
        runs(&mut w, job);
        w.ok(World::agent(&worker), Command::JobStop(OnJob { job: job.clone() }));
    }
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "On hold".into(), keep: Keep::default() }));
    ends(&mut w, &by_stop, JobState::Stopped, None, Some("Stopped"), 0, None);
    ends(&mut w, &first, JobState::Done, Some(0), None, 5, None);
    let pending_on = |w: &World, job: &JobId| w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending && wk.event.as_deref() == Some(named(job).as_str())).count();
    assert_eq!(pending_on(&w, &by_stop), 0, "its own stop holds no wake");
    assert_eq!(pending_on(&w, &first), 1, "an end that came first is held");
    assert!(queue_of(&w, &worker).is_empty(), "held while paused");
    w.tick();
    assert!(queue_of(&w, &worker).is_empty(), "the tick holds it too");
    w.ok(w.member(), Command::ProjectResume(OnProject { project: p.clone() }));
    w.tick();
    told_only(&w, &worker, std::slice::from_ref(&first));
    w.tick();
    told_only(&w, &worker, std::slice::from_ref(&first));
}

// ----------------------------------------------------------- invariant 9

/// A routine's run's job tells its end as that run's: the message says
/// whose it is, so the turn it starts sets off no routine.
#[test]
fn a_routines_job_end_is_told_as_that_routines_run() {
    let mut w = World::new();
    let (p, _) = project(&mut w, "Web");
    let maker: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: p.clone() },
            name: "Maker".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Build it.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let thread = w.store.all::<Thread>().unwrap().into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == &maker)).expect("its thread").id;
    let own = own_job(&mut w, &thread, None);
    assert_eq!(job(&w, &own).from_routine.as_ref(), Some(&maker));
    ends(&mut w, &own, JobState::Done, Some(0), None, 0, None);
    let msgs = ended_msgs(&w, &thread);
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0].from_routine.as_ref(), Some(&maker), "the routine's run's own");
}

/// Invariant 9: a routine's run's job's end never joins a clean
/// `job-ended:` message, nor takes the member's word off it: each waits as
/// its own, and later ends join the one of their kind.
#[test]
fn a_routines_job_end_waits_beside_a_clean_one_that_keeps_the_members_word() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let maker: RoutineId = made(&w.ok(
        w.member(),
        Command::RoutineCreate(RoutineCreate {
            id: None,
            scope: Scope::Project { project: p.clone() },
            name: "Maker".into(),
            note: String::new(),
            reads: None,
            when: RoutineWhen::Manual,
            does: RoutineDoes::Turn { text: "Build it.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
            settings: RoutineSettings::default(),
            gate: None,
        }),
    ));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let run = w.store.all::<Thread>().unwrap().into_iter().find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == &maker)).expect("its thread").id;
    let text = |thread: &ThreadId, text: &str| ThreadText { thread: thread.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None };
    // Two jobs on the member's word, then two once the run steered the turn.
    w.ok(w.member(), Command::ThreadSend(text(&worker, "Run the suites")));
    w.hub(Command::HubTurnWanted(TurnWanted { thread: worker.clone(), person_waiting: true, move_up_only_if_queued: false })).unwrap();
    let head = thread_row(&w, &worker).queued[0].id.clone();
    w.hub(Command::HubQueuedSent(QueuedOne { thread: worker.clone(), message: head })).unwrap();
    let his = [own_job(&mut w, &worker, None), own_job(&mut w, &worker, None)];
    assert!(his.iter().all(|id| job(&w, id).directed_by.is_some() && job(&w, id).from_routine.is_none()), "the premise: on his word");
    w.ok(World::agent(&run), Command::ThreadSteer(text(&worker, "And the lints")));
    let runs = [own_job(&mut w, &worker, None), own_job(&mut w, &worker, None)];
    assert!(runs.iter().all(|id| job(&w, id).from_routine.as_ref() == Some(&maker)), "the premise: the run's");

    for id in [&his[0], &runs[0], &his[1], &runs[1]] {
        ends(&mut w, id, JobState::Done, Some(0), None, 0, None);
    }
    let msgs = ended_msgs(&w, &worker);
    let jobs = |m: &QueuedMessage| m.job_ended.iter().map(|e| e.job.clone()).collect::<Vec<_>>();
    assert_eq!(msgs.len(), 2, "{msgs:?}");
    assert_eq!((jobs(&msgs[0]), &msgs[0].from_routine), (his.to_vec(), &None));
    assert!(msgs[0].directed_by.is_some(), "his word stays on his: {:?}", msgs[0]);
    assert_eq!((jobs(&msgs[1]), msgs[1].from_routine.as_ref(), &msgs[1].directed_by), (runs.to_vec(), Some(&maker), &None));
}

// ------------------------------------------------------- who stopped it

/// The stopper's words a `JobEnded` event of the job carries, if any.
fn ended_stopped_by(applied: &Applied, job: &JobId) -> Option<serde_json::Value> {
    let ended: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::JobEnded && e.row == RowRef::new(RowKind::Job, job.as_str())).collect();
    assert_eq!(ended.len(), 1, "one end: {:?}", applied.events);
    ended[0].detail.get("stopped_by").cloned()
}

/// Hive stopping a worker's running job is named on the row, in the
/// `JobEnded` event and in the `job-ended:` wake, by its id and handle: the
/// worker never reads another's stop as its sandbox failing.
#[test]
fn a_stop_by_hive_names_hive_on_the_row_the_event_and_the_wake() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);
    let handle = thread_row(&w, &hive).handle;
    assert!(!handle.trim().is_empty(), "the premise: Hive has a handle");
    let said = format!("Stopped by thread {hive} ({handle})");

    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: running.clone() }));
    let row = job(&w, &running);
    assert_eq!(row.stopped_by, Some(World::agent(&hive)), "recorded as the stop is asked");
    assert!(!row.self_stopped, "not its own stop");
    let applied = ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
    let row = job(&w, &running);
    assert_eq!(row.stopped_by, Some(World::agent(&hive)));
    assert_eq!(row.log.as_deref(), Some(said.as_str()));
    assert_eq!(ended_stopped_by(&applied, &running), Some(serde_json::json!(World::agent(&hive))));
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains(&format!("reason: {said}")), "{text}");

    // A job that ends with no stop carries no stopper in its event.
    let done = own_job(&mut w, &worker, None);
    runs(&mut w, &done);
    let applied = ends(&mut w, &done, JobState::Done, Some(0), None, 1, None);
    assert_eq!(ended_stopped_by(&applied, &done), None);
    assert_eq!(job(&w, &done).stopped_by, None);
}

/// A stopping thread with no handle (a row an older hub wrote) is named by
/// its id alone.
#[test]
fn a_stop_by_a_thread_with_no_handle_names_its_id_alone() {
    let dir = std::env::temp_dir().join(format!("pill-job-stop-no-handle-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("UPDATE r_thread SET body = json_remove(body, '$.handle') WHERE id = ?1", rusqlite::params![hive.as_str()])
        .unwrap();
    assert_eq!(thread_row(&w, &hive).handle, "", "the premise: no handle");

    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: running.clone() }));
    ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(job(&w, &running).log, Some(format!("Stopped by thread {hive}")));
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains(&format!("reason: Stopped by thread {hive}\n")) || text.ends_with(&format!("reason: Stopped by thread {hive}")), "{text}");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The member stopping a queued job and a running one is named as such.
#[test]
fn a_stop_by_the_member_says_so_queued_or_running() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");

    let queued = own_job(&mut w, &worker, None);
    let applied = w.ok(w.member(), Command::JobStop(OnJob { job: queued.clone() }));
    let row = job(&w, &queued);
    assert_eq!(row.state, JobState::Stopped);
    assert_eq!(row.stopped_by, Some(w.member()));
    assert_eq!(row.log.as_deref(), Some("stopped before it started by the member"));
    assert_eq!(ended_stopped_by(&applied, &queued), Some(serde_json::json!(w.member())));

    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    w.ok(w.member(), Command::JobStop(OnJob { job: running.clone() }));
    ends(&mut w, &running, JobState::Stopped, None, None, 0, None);
    let row = job(&w, &running);
    assert_eq!(row.stopped_by, Some(w.member()));
    assert_eq!(row.log.as_deref(), Some("Stopped by the member"), "no reason from the hub: still told who");
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains("reason: stopped before it started by the member") && text.contains("reason: Stopped by the member"), "{text}");
}

/// A second stop while the first is on its way leaves the first stopper.
#[test]
fn a_second_stop_never_overwrites_the_first_stopper() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);
    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: running.clone() }));
    w.ok(w.member(), Command::JobStop(OnJob { job: running.clone() }));
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: running.clone() }));
    let row = job(&w, &running);
    assert_eq!(row.stopped_by, Some(World::agent(&hive)), "the first stopper stays");
    assert!(row.self_stopped, "its own later stop still marks it");
    ends(&mut w, &running, JobState::Stopped, None, Some("stopped"), 0, None);
    let log = job(&w, &running).log.unwrap_or_default();
    assert!(log.starts_with(&format!("Stopped by thread {hive}")), "{log}");
}

/// An end that came before the stop reached the job (done, failed) was not
/// that stop: no stopper is kept, and its own reason is told.
#[test]
fn an_end_that_came_before_the_stop_clears_the_stopper() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);

    let done = own_job(&mut w, &worker, None);
    runs(&mut w, &done);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: done.clone() }));
    assert!(job(&w, &done).stopped_by.is_some(), "the premise: a stop was asked");
    let applied = ends(&mut w, &done, JobState::Done, Some(0), None, 4, None);
    let row = job(&w, &done);
    assert_eq!((row.stopped_by.clone(), row.log.clone()), (None, None));
    assert_eq!(ended_stopped_by(&applied, &done), None);

    let failed = own_job(&mut w, &worker, None);
    runs(&mut w, &failed);
    w.ok(w.member(), Command::JobStop(OnJob { job: failed.clone() }));
    let applied = ends(&mut w, &failed, JobState::Failed, Some(101), Some("tests failed"), 40, Some("error: it broke"));
    let row = job(&w, &failed);
    assert_eq!(row.stopped_by, None);
    assert_eq!(row.log.as_deref(), Some("tests failed"), "its own reason");
    assert_eq!(ended_stopped_by(&applied, &failed), None);

    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(!text.contains("Stopped by"), "{text}");
}

/// A stop's own reason from the hub, more than `Stopped`, is kept as it
/// is; `Stopped` with no stopper recorded stays `Stopped`.
#[test]
fn a_specific_stop_reason_is_kept_and_a_bare_stop_with_no_stopper_stays_bare() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);

    let specific = own_job(&mut w, &worker, None);
    runs(&mut w, &specific);
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: specific.clone() }));
    ends(&mut w, &specific, JobState::Stopped, None, Some("The sandbox was destroyed while it ran"), 0, None);
    let row = job(&w, &specific);
    assert_eq!(row.log.as_deref(), Some("The sandbox was destroyed while it ran"));
    assert_eq!(row.stopped_by, Some(World::agent(&hive)), "still told who asked");

    // Stopped with no `job.stop` recorded (the hub's own stop).
    let bare = own_job(&mut w, &worker, None);
    runs(&mut w, &bare);
    let applied = ends(&mut w, &bare, JobState::Stopped, None, Some("Stopped"), 0, None);
    let row = job(&w, &bare);
    assert_eq!((row.stopped_by.clone(), row.log.as_deref()), (None, Some("Stopped")));
    assert_eq!(ended_stopped_by(&applied, &bare), None);
}

/// A file-backed world, so a row can be written as an older hub, or a
/// caller no command reaches with, would leave it.
fn on_disk(name: &str) -> (World, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("pill-job-stop-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    (World::with(pill_record::SqliteStore::open(&path).unwrap()), dir)
}

/// Sets a running job's stopper straight on its row.
fn stopped_by_on_row(dir: &std::path::Path, job: &JobId, by: &Actor) {
    let by = serde_json::to_string(by).unwrap();
    let changed = rusqlite::Connection::open(dir.join("record.db"))
        .unwrap()
        .execute("UPDATE r_job SET body = json_set(body, '$.stopped_by', json(?1)) WHERE id = ?2", rusqlite::params![by, job.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "{job} is kept");
}

fn sealed_project(w: &mut World, name: &str) -> ProjectId {
    let p = w.project(name);
    seal(w, &p, name);
    p
}

/// Puts the project `p` in a sealed compartment of its own.
fn seal(w: &mut World, p: &ProjectId, name: &str) {
    let wall: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: format!("{name}'s"), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: p.clone(), compartment: Some(wall) }));
}

/// P2-1: a thread over the job's own thread that the job's thread does not
/// see (an open Home thread over a worker whose project was sealed after
/// the stop was asked) is never named in the job's `log`, its end's wake or
/// its `job.ended` event: "a thread over it". The row still keeps who it
/// was, for the member and the hub. Once the wall is up that thread stops
/// none of the worker's jobs, queued or running: each is no job to it.
#[test]
fn an_unseen_thread_over_it_is_not_named_in_its_log_or_wake() {
    let mut w = World::new();
    let books = w.project("Books");
    let home = w.thread(None, "Errands");
    let mut create = new_thread(Some(&books), "Ledger");
    create.parent = Some(ThreadParent { thread: home.clone(), parent_as: ParentAs::Handoff });
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));

    // The member's job on its machine, its end waking the worker: its stop
    // asked with no wall yet, its end in once there is one.
    let running = members_job(&mut w, &worker, Some(true));
    runs(&mut w, &running);
    w.ok(World::agent(&home), Command::JobStop(OnJob { job: running.clone() }));
    seal(&mut w, &books, "Books");
    let applied = ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
    let row = job(&w, &running);
    assert_eq!(row.stopped_by, Some(World::agent(&home)), "the row keeps who stopped it");
    assert_eq!(row.log.as_deref(), Some("Stopped by a thread over it"));
    // R2-1: the event's detail (what an `on: job.ended` routine is given)
    // names no stopper the job's thread does not see.
    assert_eq!(ended_stopped_by(&applied, &running), None, "an unseen stopper is left out of the event");
    let ended: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::JobEnded).collect();
    assert!(!ended[0].detail.to_string().contains(home.as_str()), "{}", ended[0].detail);
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(text.contains("reason: Stopped by a thread over it"), "{text}");
    assert!(!text.contains(home.as_str()), "the Home thread is never named to the worker: {text}");

    // Across the wall it stops none, and is told of none.
    for started in [false, true] {
        let walled = members_job(&mut w, &worker, Some(true));
        if started {
            runs(&mut w, &walled);
        }
        let was = job(&w, &walled);
        let refused = w.refused(World::agent(&home), Command::JobStop(OnJob { job: walled.clone() }));
        assert_eq!(refused, Rejected::NotFound { row: RowRef::new(RowKind::Job, walled.as_str()) }, "started: {started}");
        assert_eq!(job(&w, &walled), was, "left as it was, started: {started}");
    }
}

/// The same with no wall between: the owner's assistant sees the project's
/// worker under it and stops its jobs, while the worker does not see it (his
/// conversation is held from work). A job stopped before it started ends at
/// once, said to be stopped by "a thread over it"; so is a running one.
#[test]
fn the_owners_assistant_over_a_worker_stops_its_jobs_and_is_not_named_to_it() {
    let mut w = World::new();
    let owner = owners_assistant(&mut w);
    let launch = w.project("Launch");
    let mut create = new_thread(Some(&launch), "Print run");
    create.parent = Some(ThreadParent { thread: owner.clone(), parent_as: ParentAs::Handoff });
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));

    let queued = members_job(&mut w, &worker, Some(true));
    let applied = w.ok(World::agent(&owner), Command::JobStop(OnJob { job: queued.clone() }));
    let row = job(&w, &queued);
    assert_eq!((row.state, row.stopped_by), (JobState::Stopped, Some(World::agent(&owner))), "the row keeps who stopped it");
    assert_eq!(row.log.as_deref(), Some("stopped before it started by a thread over it"));
    assert_eq!(ended_stopped_by(&applied, &queued), None, "an unseen stopper is left out of the event");

    let running = members_job(&mut w, &worker, Some(true));
    runs(&mut w, &running);
    w.ok(World::agent(&owner), Command::JobStop(OnJob { job: running.clone() }));
    let applied = ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(job(&w, &running).log.as_deref(), Some("Stopped by a thread over it"));
    assert_eq!(ended_stopped_by(&applied, &running), None, "an unseen stopper is left out of the event");

    assert_eq!(told_jobs(&w, &worker), [queued, running], "told of both ends");
    for message in ended_msgs(&w, &worker) {
        assert!(!message.text.contains(owner.as_str()), "never named to the worker: {}", message.text);
    }
}

/// The owner's own conversation with his assistant, begun by his message.
fn owners_assistant(w: &mut World) -> ThreadId {
    let plugin = "dev.pill.sendblue";
    w.hub(Command::HubPluginBuiltIn(PluginInstall {
        id: plugin.into(),
        name: "iMessage".into(),
        version: "1.0.0".into(),
        kind: "channel".into(),
        manifest_hash: "sha256:1".into(),
        source: PluginSource::BuiltIn,
        package: format!("/hub/plugins/{plugin}"),
        permissions: PluginPermissions::default(),
        offers: PluginOffers { addresses: vec!["phone".into()], ..PluginOffers::default() },
    }))
    .unwrap();
    let owner = ChannelAddress { kind: "phone".into(), address: "+15550100".into() };
    w.ok(w.member(), Command::ChannelAdd(ChannelAdd { name: "imessage".into(), plugin: Some(plugin.into()), assistant: true, member_address: Some(owner.clone()), ..ChannelAdd::default() }));
    w.ok(Actor::Hub, Command::HubChannelReceived(ChannelReceived::text("imessage", owner, "what's on today?", 1)));
    let threads = w.store.all::<Thread>().unwrap();
    threads.into_iter().find(|t| t.assistant.as_ref().is_some_and(|tag| tag.contact_tier == Tier::Owner)).expect("the owner's conversation").id
}

/// M1: a job whose end wakes another thread than its own (Hive started it
/// for a worker): the worker stopping it is named, never "its own thread",
/// which Hive, woken, would read as itself.
#[test]
fn a_stop_by_the_jobs_thread_is_named_when_its_end_wakes_another() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);
    let for_worker: JobId = made(&w.ok(World::agent(&hive), start(&worker, "cargo test --locked", Some(JobSandbox::default()), None)));
    let row = job(&w, &for_worker);
    assert_eq!((row.thread.clone(), row.notify_thread.clone()), (worker.clone(), Some(hive.clone())), "the premise: it wakes Hive");
    runs(&mut w, &for_worker);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: for_worker.clone() }));
    ends(&mut w, &for_worker, JobState::Stopped, None, Some("Stopped"), 0, None);
    let handle = thread_row(&w, &worker).handle;
    let said = format!("Stopped by thread {worker} ({handle})");
    assert_eq!(job(&w, &for_worker).log.as_deref(), Some(said.as_str()));
    let text = ended_msgs(&w, &hive)[0].text.clone();
    assert!(text.contains(&format!("reason: {said}")) && !text.contains("its own thread"), "{text}");

    // Its own job, woken itself: "its own thread" (queued, so it ends at once).
    let own = own_job(&mut w, &worker, None);
    w.ok(World::agent(&worker), Command::JobStop(OnJob { job: own.clone() }));
    assert_eq!(job(&w, &own).log.as_deref(), Some("stopped before it started by its own thread"));
}

/// A thread waits (`thread_live_wait`) on a job it started on another
/// thread, whose end wakes it, as on one of its own: queued, running and
/// while it stops it itself, until it ends. So does the thread it runs in,
/// and no other.
#[test]
fn a_thread_waits_on_a_job_of_anothers_whose_end_wakes_it() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let (hive, other) = (w.hive(&p), w.thread(Some(&p), "Other"));
    let waits = |w: &World, thread: &ThreadId| w.store.thread_live_wait(thread, None).unwrap();
    assert_eq!((waits(&w, &hive), waits(&w, &worker)), (None, None), "the premise: nothing to wait on");
    let started: JobId = made(&w.ok(World::agent(&hive), start(&worker, "cargo test --locked", Some(JobSandbox::default()), None)));
    let row = job(&w, &started);
    assert_eq!((&row.thread, row.notify_thread.as_ref()), (&worker, Some(&hive)), "the premise: it wakes Hive");
    assert_eq!((waits(&w, &hive), waits(&w, &worker), waits(&w, &other)), (Some("a job"), Some("a job"), None), "queued");
    runs(&mut w, &started);
    assert_eq!((waits(&w, &hive), waits(&w, &worker), waits(&w, &other)), (Some("a job"), Some("a job"), None), "running");
    w.ok(World::agent(&hive), Command::JobStop(OnJob { job: started.clone() }));
    assert!(job(&w, &started).self_stopped && job(&w, &started).state == JobState::Running, "the premise: its stop on its way");
    assert_eq!(waits(&w, &hive), Some("a job"), "it may yet end first, and wake it");
    ends(&mut w, &started, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!((waits(&w, &hive), waits(&w, &worker)), (None, None), "ended");
}

/// The hub, an outside caller and a routine are each said plainly; a
/// routine by its id only where the job's thread sees it.
#[test]
fn a_stop_by_the_hub_an_outside_caller_or_a_routine_is_said_so() {
    let (mut w, dir) = on_disk("phrasing");
    let (p, worker) = project(&mut w, "Web");
    let vault = sealed_project(&mut w, "Vault");
    let routine = |w: &mut World, project: &ProjectId, name: &str| -> RoutineId {
        made(&w.ok(
            w.member(),
            Command::RoutineCreate(RoutineCreate {
                id: None,
                scope: Scope::Project { project: project.clone() },
                name: name.into(),
                note: String::new(),
                reads: None,
                when: RoutineWhen::Manual,
                does: RoutineDoes::Turn { text: "Tidy up.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
                settings: RoutineSettings::default(),
                gate: None,
            }),
        ))
    };
    let seen = routine(&mut w, &p, "Tidy");
    let unseen = routine(&mut w, &vault, "Sweep");

    // The hub's own `job.stop`.
    let by_hub = own_job(&mut w, &worker, None);
    runs(&mut w, &by_hub);
    w.hub(Command::JobStop(OnJob { job: by_hub.clone() })).unwrap();
    assert_eq!(job(&w, &by_hub).stopped_by, Some(Actor::Hub));
    let applied = ends(&mut w, &by_hub, JobState::Stopped, None, Some("Stopped"), 0, None);
    assert_eq!(job(&w, &by_hub).log.as_deref(), Some("Stopped by the hub"));
    assert_eq!(ended_stopped_by(&applied, &by_hub), Some(serde_json::json!(Actor::Hub)));

    // Callers no command here reaches job.stop with, as a row keeps them.
    // Each with whether its `job.ended` event names it: an unseen routine
    // never (R2-1), though the row keeps it.
    for (by, said, in_event) in [
        (Actor::Outside { name: "ci".into() }, "Stopped by an external caller".to_owned(), true),
        (Actor::Routine { routine: seen.clone() }, format!("Stopped by routine {seen}"), true),
        (Actor::Routine { routine: unseen.clone() }, "Stopped by a routine".to_owned(), false),
    ] {
        let running = own_job(&mut w, &worker, None);
        runs(&mut w, &running);
        stopped_by_on_row(&dir, &running, &by);
        let applied = ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
        let row = job(&w, &running);
        assert_eq!(row.stopped_by.as_ref(), Some(&by));
        assert_eq!(row.log.as_deref(), Some(said.as_str()), "{by:?}");
        let told = ended_stopped_by(&applied, &running);
        assert_eq!(told, in_event.then(|| serde_json::json!(by)), "{by:?}");
    }
    let text = ended_msgs(&w, &worker)[0].text.clone();
    assert!(!text.contains(unseen.as_str()), "a routine past a sealed wall is never named: {text}");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Invariant 9's fallback for a stop an older hub recorded with no mark
/// (`stopped_by_routine: None`): its `Stopped` end is a run's doing by the
/// stopper's lasting lineage alone. A thread a routine opened, a helper
/// begun on a routine's turn and a routine itself never set an `on:
/// job.ended` routine off by it; a person's thread does.
#[test]
fn an_unmarked_stop_is_judged_by_the_stoppers_lineage() {
    let (mut w, dir) = on_disk("unmarked-stop");
    let (p, worker) = project(&mut w, "Web");
    let maker = RoutineCreate {
        id: None,
        scope: Scope::Project { project: p.clone() },
        name: "Maker".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::Turn { text: "Post the summary.".into(), thread: None, role: None, to: RoutineTarget::SameThread, model: None, harness: None, effort: None, speed: None },
        settings: RoutineSettings::default(),
        gate: None,
    };
    let maker: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(maker)));
    w.ok(w.member(), Command::RoutineRunNow(OnRoutine { routine: maker.clone() }));
    let opened = w
        .store
        .all::<Thread>()
        .unwrap()
        .into_iter()
        .find(|t| matches!(&t.origin, ThreadOrigin::Routine { routine, .. } if routine == &maker))
        .expect("the routine's own thread")
        .id;
    // A helper of a person's thread, begun on the routine's turn there, as
    // its row keeps it.
    let person = w.thread(Some(&p), "Web person");
    let helper = w.thread(Some(&p), "Web helper");
    let changed = rusqlite::Connection::open(dir.join("record.db"))
        .unwrap()
        .execute("UPDATE r_thread SET body = json_set(body, '$.from_routine_turn', ?1) WHERE id = ?2", rusqlite::params![maker.as_str(), helper.as_str()])
        .unwrap();
    assert_eq!(changed, 1, "{helper} is kept");
    assert_eq!(w.store.find::<Thread>(helper.as_str()).unwrap().unwrap().from_routine_turn.as_ref(), Some(&maker));

    for (by, sets_off, what) in [
        (World::agent(&opened), false, "a thread the routine opened"),
        (World::agent(&helper), false, "a helper begun on a routine's turn"),
        (Actor::Routine { routine: maker.clone() }, false, "a routine"),
        (World::agent(&person), true, "a person's thread"),
    ] {
        let running = own_job(&mut w, &worker, None);
        runs(&mut w, &running);
        stopped_by_on_row(&dir, &running, &by);
        let applied = ends(&mut w, &running, JobState::Stopped, None, Some("Stopped"), 0, None);
        let row = job(&w, &running);
        assert_eq!((row.state, row.stopped_by.as_ref(), row.stopped_by_routine.as_ref()), (JobState::Stopped, Some(&by), None), "{what}: the premise, an unmarked stop");
        let seq = applied.events.iter().find(|e| e.kind == EventKind::JobEnded).expect("its end").seq;
        match (on_event(&mut w, Scope::Project { project: p.clone() }, EventKind::JobEnded, seq), sets_off) {
            (Ok(ran), true) => assert!(matches!(ran.output, Output::Created { .. }), "{what}: {:?}", ran.output),
            (Err(Rejected::NotAllowed { .. }), false) => {}
            (other, _) => panic!("{what}: its `Stopped` end should {}set a routine off: {other:?}", if sets_off { "" } else { "never " }),
        }
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------- who asked for it (job.asked)

/// The one `JobAsked` event of the job: its detail and its actor.
fn asked_of(applied: &Applied, job: &JobId) -> (serde_json::Value, Actor) {
    let asked: Vec<&Event> = applied.events.iter().filter(|e| e.kind == EventKind::JobAsked && e.row == RowRef::new(RowKind::Job, job.as_str())).collect();
    assert_eq!(asked.len(), 1, "one ask: {:?}", applied.events);
    (asked[0].detail.clone(), asked[0].actor.clone())
}

/// A sealed project's worker under an open Home thread (a handoff).
fn home_over_sealed_worker(w: &mut World) -> (ProjectId, ThreadId, ThreadId) {
    heavy_provider(w);
    let books = sealed_project(w, "Books");
    let home = w.thread(None, "Errands");
    let mut create = new_thread(Some(&books), "Ledger");
    create.parent = Some(ThreadParent { thread: home.clone(), parent_as: ParentAs::Handoff });
    let worker: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    (books, home, worker)
}

/// A new routine of `scope` on `event`, set off by event `seq`.
fn on_event(w: &mut World, scope: Scope, event: EventKind, seq: u64) -> Result<Applied, Rejected> {
    let name = event.as_str();
    let n = w.store.all::<Routine>().unwrap().len();
    let when = RoutineWhen::On { event: name.into(), filter: None, debounce_ms: Some(1_000), coalesce: true };
    let create = RoutineCreate { id: None, scope, name: format!("Watch {name} {n}"), note: String::new(), reads: None, when, does: RoutineDoes::turn("Look."), settings: RoutineSettings::default(), gate: None };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRoutineTriggerEvent(RoutineTriggerEvent {
        routine,
        event: name.into(),
        payload: None,
        cause: Some(seq),
        origin_is_routine: false,
        channel: None,
        labels: Vec::new(),
        state: None,
        actor_kind: None,
    }))
}

/// An open Home thread over a sealed project's worker never starts a job
/// for it: the wall refuses it as no thread at all, before any job or
/// `job.asked` is made, so no asker the job's own thread does not see
/// reaches that event (its `by` is still left out should one ever, by
/// `actor_visible_to_job`). The worker's own job there names it, and sets
/// off the sealed project's `on: job.asked` routine.
#[test]
fn an_unseen_thread_over_it_never_asks_for_its_job() {
    let mut w = World::new();
    let (books, home, worker) = home_over_sealed_worker(&mut w);
    let before = w.store.all::<Job>().unwrap().len();
    let refused = w.refused(World::agent(&home), start(&worker, "cargo test --locked", Some(JobSandbox::default()), None));
    assert!(
        matches!(&refused, Rejected::NotFound { row } if row.kind == RowKind::Thread && row.id == worker.as_str()),
        "the Home thread is told of no such thread: {refused:?}"
    );
    assert_eq!(w.store.all::<Job>().unwrap().len(), before, "no job is made");

    let applied = w.ok(World::agent(&worker), start(&worker, "cargo test --locked", Some(JobSandbox::default()), None));
    let asked: JobId = made(&applied);
    let (detail, actor) = asked_of(&applied, &asked);
    assert_eq!(detail.get("by"), Some(&serde_json::json!(World::agent(&worker))), "{detail}");
    assert_eq!(actor, World::agent(&worker));
    assert!(!detail.to_string().contains(home.as_str()), "the Home thread is never named: {detail}");
    let seq = applied.events.iter().find(|e| e.kind == EventKind::JobAsked).unwrap().seq;
    match on_event(&mut w, Scope::Project { project: books }, EventKind::JobAsked, seq) {
        Ok(ran) => assert!(matches!(ran.output, Output::Created { .. }), "{:?}", ran.output),
        Err(refused) => panic!("the sealed project's routine is not set off: {refused:?}"),
    }
}

/// Whoever the job's own thread sees is named in its `job.asked`: Hive of
/// its project, the thread itself, and the member.
#[test]
fn a_seen_asker_is_named_in_its_job_asked() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let hive = w.hive(&p);
    for by in [World::agent(&hive), World::agent(&worker), w.member()] {
        let sandbox = matches!(by, Actor::Thread { .. }).then(JobSandbox::default);
        let applied = w.ok(by.clone(), start(&worker, "cargo test --locked", sandbox, None));
        let asked: JobId = made(&applied);
        let (detail, actor) = asked_of(&applied, &asked);
        assert_eq!(detail.get("by"), Some(&serde_json::json!(by)), "{by:?}: {detail}");
        assert_eq!(actor, by);
        assert_eq!(job(&w, &asked).by.as_ref(), Some(&by));
    }
}

/// What a job runs reaches its `job.asked` (and so the routines it sets
/// off, `on: job.asked`, whose turns are told the detail word for word) as
/// a thread reading the job is told it (the hub's `scrub_job`): the
/// command with the user part of every address in it cut, and never the
/// secrets it is given, not even by name. Its end's words reach
/// `job.ended` cut the same way. The row keeps the command as asked until
/// the job ends, for the hub runs it from there; then it is cut there too.
#[test]
fn its_job_asked_names_no_secret_nor_an_addresses_user_part() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let command = "git clone https://ana:s3cr3t-tok@git.example.com/books.git && cargo test --locked";
    let mut asked = start(&worker, command, None, None);
    if let Command::JobStart(start) = &mut asked {
        start.secrets.insert("GITHUB_TOKEN".into(), "github-deploy-token".into());
    }
    let applied = w.ok(w.member(), asked);
    let id: JobId = made(&applied);
    let (detail, _) = asked_of(&applied, &id);
    assert!(detail.get("secrets").is_none(), "no secrets, not even by name: {detail}");
    let said = detail.to_string();
    for kept in ["s3cr3t-tok", "ana:", "github-deploy-token", "GITHUB_TOKEN"] {
        assert!(!said.contains(kept), "{kept} is never said: {detail}");
    }
    let told = detail.get("command").and_then(|c| c.as_str()).expect("its command");
    assert!(told.contains("git.example.com/books.git") && told.contains("cargo test --locked"), "the rest is said: {told}");
    let row = job(&w, &id);
    assert_eq!(row.command, command, "the row keeps the command it runs");
    assert_eq!(row.secrets.get("GITHUB_TOKEN").map(String::as_str), Some("github-deploy-token"), "and the secrets it is given");

    runs(&mut w, &id);
    let ended = ends(&mut w, &id, JobState::Failed, Some(128), Some("fatal: could not read from https://ana:s3cr3t-tok@git.example.com/books.git"), 10, None);
    let end = ended.events.iter().find(|e| e.kind == EventKind::JobEnded).expect("its end");
    let reason = end.detail.get("reason").and_then(|r| r.as_str()).expect("its reason");
    assert!(!reason.contains("s3cr3t-tok") && reason.contains("git.example.com/books.git"), "{reason}");
    let row = job(&w, &id);
    assert_eq!(row.log.as_deref(), Some("fatal: could not read from https://***@git.example.com/books.git"), "its row is cut as it ends");
    assert_eq!(row.command, "git clone https://***@git.example.com/books.git && cargo test --locked");
}

// ------------------------------------------------------ who may stop it

/// A routine's run never stops a job (`job.stop` is not among what a run
/// may do), there or not.
#[test]
fn a_routine_never_stops_a_job() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let create = RoutineCreate {
        id: None,
        scope: Scope::Project { project: p.clone() },
        name: "Sweep".into(),
        note: String::new(),
        reads: None,
        when: RoutineWhen::Manual,
        does: RoutineDoes::turn("Look."),
        settings: RoutineSettings::default(),
        gate: None,
    };
    let routine: RoutineId = made(&w.ok(w.member(), Command::RoutineCreate(create)));
    w.hub(Command::HubRunStarted(RunStart { id: None, routine: routine.clone(), asked: true, cause: None })).unwrap();
    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    let missing = JobId::parse("job_01JD0000000000000000000099").unwrap();
    for target in [running.clone(), missing] {
        let refused = w.refused(Actor::Routine { routine: routine.clone() }, Command::JobStop(OnJob { job: target.clone() }));
        assert!(matches!(refused, Rejected::NotAllowed { .. }), "{target}: {refused:?}");
    }
    let row = job(&w, &running);
    assert_eq!((row.state, row.stopped_by, row.stopped_by_routine), (JobState::Running, None, None), "it runs on, no stop recorded");
}

/// An outside caller and a View never stop a job, and are refused alike
/// whether the job is there or not: no answer tells a job id is real.
#[test]
fn an_outside_caller_or_a_view_never_stops_a_job_there_or_not() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let publish = SidebarPageUpsert {
        project: Some(p.clone()),
        home: false,
        slug: Some("jobs".into()),
        title: Some("Jobs".into()),
        icon: Some("kanban".into()),
        bundle_sha256: format!("sha256:{:064x}", 7),
        ..Default::default()
    };
    let page = match w.ok(w.member(), Command::SidebarPageUpsert(publish)).output {
        Output::SidebarPage { id, .. } => id,
        other => panic!("not a page: {other:?}"),
    };
    let via_page = Actor::Page { page, member: w.owner.clone() };
    let outside = Actor::Outside { name: "ci".into() };

    let queued = own_job(&mut w, &worker, None);
    let running = own_job(&mut w, &worker, None);
    runs(&mut w, &running);
    let missing = JobId::parse("job_01JD0000000000000000000099").unwrap();
    for by in [outside, via_page] {
        let mut said = Vec::new();
        for target in [&queued, &running, &missing] {
            let refused = w.refused(by.clone(), Command::JobStop(OnJob { job: target.clone() }));
            assert!(matches!(refused, Rejected::NotAllowed { .. }), "{by:?} on {target}: {refused:?}");
            said.push(format!("{refused:?}"));
        }
        assert!(said.windows(2).all(|two| two[0] == two[1]), "the same answer, there or not: {said:?}");
    }
    assert_eq!(job(&w, &queued).state, JobState::Queued);
    assert_eq!(job(&w, &running).state, JobState::Running);
    assert_eq!(job(&w, &running).stopped_by, None);
}

/// Re-parked on a job ended already, an item parked until a time lets go
/// of that park (`why: reparked`) and is back at once: nothing is left due
/// or pending, and the earlier time never fires. Re-parked on an unknown
/// job, it is refused and the earlier park stays as it was.
#[test]
fn a_repark_on_an_ended_job_lets_go_of_the_earlier_park() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let play = members_job(&mut w, &worker, None);
    runs(&mut w, &play);
    ends(&mut w, &play, JobState::Done, Some(0), None, 0, None);
    let item = item_in(&mut w, &p, "Ship once built");
    let t1 = w.now + HOUR;
    w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: Some(t1), event: None, epoch: None }));
    let first: Vec<Wake> = w.store.all::<Wake>().unwrap().into_iter().filter(|k| k.target == on_item(&item) && k.state == WakeState::Pending).collect();
    assert_eq!(first.len(), 1, "the premise");

    let wakes = serde_json::to_value(w.store.all::<Wake>().unwrap()).unwrap();
    let refused = w.refused(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some("job.ended:job_01M9ZZZZZZZZZZZZZZZZZZZZZZ".into()), epoch: None }));
    assert!(invalid_reason(&refused).contains("names no job"), "{refused:?}");
    assert_eq!(serde_json::to_value(w.store.all::<Wake>().unwrap()).unwrap(), wakes, "refused: no wake changed");
    assert_eq!(w.item(&item).wake_due, Some(t1));

    let reparked = w.ok(w.member(), Command::ItemPark(ItemPark { item: item.clone(), until: None, event: Some(named(&play)), epoch: None }));
    let cancelled: Vec<&Event> = events_of(&reparked.events, EventKind::WakeCancelled);
    assert_eq!(cancelled.len(), 1, "{cancelled:?}");
    assert_eq!((cancelled[0].row.id.as_str(), &cancelled[0].detail["why"]), (first[0].id.as_str(), &serde_json::json!("reparked")));
    let row = w.item(&item);
    assert_eq!(row.state, ItemState::Open, "back at once");
    assert_eq!(row.wake_due, None);
    assert!(w.store.all::<Wake>().unwrap().into_iter().all(|k| k.target != on_item(&item) || k.state != WakeState::Pending), "nothing left pending");

    w.pass(2 * HOUR);
    let events = w.tick();
    assert!(!events.iter().any(|e| e.kind == EventKind::WakeFired && e.detail["item"] == item.as_str()), "the earlier time never fires");
}

// ------------------------------------------------------------- redaction

/// N2 (#42033): a `job-ended:` message tells the thread its job wakes, and
/// every thread with a wake on it, the job's command, why it ended and its
/// failure tail with the user part of every address in them cut, as a
/// reader of the job's row is told them (`scrub_job`): never a password
/// or token, in the message's text or the entry it keeps. An SSH user name
/// alone is said as it is.
#[test]
fn a_job_ended_message_never_repeats_an_addresss_user_part() {
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let peer = w.thread(Some(&p), "Peer");
    let command = "git clone https://bot:cmd-s3cret@git.example.com/org/repo.git && cargo test";
    let id = made(&w.ok(World::agent(&worker), start(&worker, command, Some(JobSandbox::default()), None)));
    w.ok(World::agent(&peer), wake_set(on_thread(&peer), &named(&id)));
    runs(&mut w, &id);
    let reason = "Could not fetch https://ci:why-s3cret@mirror.example.com/pkg";
    let tail = "fatal: unable to access 'https://deploy:tail-s3cret@git.example.com/org/repo.git/'\nssh://git@github.com/org/repo.git: denied\n";
    ends(&mut w, &id, JobState::Failed, Some(128), Some(reason), 900, Some(tail));

    for thread in [&worker, &peer] {
        let msgs = ended_msgs(&w, thread);
        assert_eq!(msgs.len(), 1, "{thread}: {msgs:?}");
        let text = &msgs[0].text;
        let kept = serde_json::to_string(&msgs[0].job_ended).unwrap();
        for secret in ["cmd-s3cret", "why-s3cret", "tail-s3cret", "bot:", "ci:", "deploy:"] {
            assert!(!text.contains(secret), "{thread}: the text says {secret}: {text}");
            assert!(!kept.contains(secret), "{thread}: the entry keeps {secret}: {kept}");
        }
        assert!(text.contains("git clone https://***@git.example.com/org/repo.git && cargo test"), "{text}");
        assert!(text.contains("reason: Could not fetch https://***@mirror.example.com/pkg"), "{text}");
        assert!(text.contains("fatal: unable to access 'https://***@git.example.com/org/repo.git/'"), "{text}");
        assert!(text.contains("ssh://git@github.com/org/repo.git: denied"), "an SSH user name alone is said: {text}");
        let cut = tail.replace("deploy:tail-s3cret@", "***@");
        assert!(text.contains(&format!("failure tail (last {} bytes)", cut.len())), "counted as its row keeps it: {text}");
    }
    // The job's own row, the one copy, has it cut once the job ended.
    let row = serde_json::to_string(&job(&w, &id)).unwrap();
    for secret in ["cmd-s3cret", "why-s3cret", "tail-s3cret"] {
        assert!(!row.contains(secret), "the row keeps {secret}: {row}");
    }
}

/// N2: a long command is cut before it is capped, so the cap never leaves
/// part of a password past what the cut finds (an `@` the cap took away).
#[test]
fn a_capped_command_never_shows_part_of_a_password() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    // The `@` lands past the 120 characters the message shows.
    let command = format!("{} https://bot:{}@git.example.com/r.git", "x".repeat(90), "p".repeat(60));
    let id = made(&w.ok(World::agent(&worker), start(&worker, &command, Some(JobSandbox::default()), None)));
    ends(&mut w, &id, JobState::Done, Some(0), None, 0, None);
    let msgs = ended_msgs(&w, &worker);
    let entry = &msgs[0].job_ended[0];
    assert!(!entry.command.contains("ppp") && !entry.command.contains("bot"), "{}", entry.command);
    assert!(entry.command.contains("https://***@git.ex"), "{}", entry.command);
    assert!(!msgs[0].text.contains("ppp"), "{}", msgs[0].text);
}

/// N2: cutting a tail's user parts can make it a few bytes longer
/// (`a@` is said `***@`), yet two whole tails always fit a message's
/// budget: each is kept to its ceiling once cut, its oldest bytes let go.
#[test]
fn two_whole_tails_still_fit_when_their_cut_makes_them_longer() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let jobs: Vec<JobId> = (0..2).map(|_| own_job(&mut w, &worker, None)).collect();
    for (i, job) in jobs.iter().enumerate() {
        let lead = format!("https://a@h/ tail-of-{i} ");
        let tail = format!("{lead}{}", "x".repeat(JOB_ENDED_TAIL_BYTES - lead.len()));
        assert_eq!(tail.len(), JOB_ENDED_TAIL_BYTES);
        ends(&mut w, job, JobState::Failed, Some(1), None, 20_000, Some(&tail));
    }
    let text = ended_msgs(&w, &worker)[0].text.clone();
    for i in 0..2 {
        assert!(text.contains(&format!("://***@h/ tail-of-{i} ")), "{text}");
    }
    assert!(!text.contains("//a@") && !text.contains("tail omitted"), "{text}");
    assert_eq!(text.matches(&format!("failure tail (last {JOB_ENDED_TAIL_BYTES} bytes)")).count(), 2, "{text}");
}

// ------------------------------------------------- the keys links carry

const HUB_ID: &str = "abcdefghijklmnopqrstuvwxyz234567";
const LINK_TOKEN: &str = "Q2FyZHNBcmVQdWJsaWNMaW5rAAAA-_BBBBCCCCDDDDEE";
const PREVIEW_KEY: &str = "pv-s3cr3t-key-01";

/// A command with a preview's key, a download link's token and an address's
/// password in it, and how it is told once cut.
fn keyed_command() -> (String, String) {
    let command = |key: &str, token: &str, user: &str| {
        format!("Q=\"_token={key}\"; curl \"https://p.example:7443/f?$Q&x=1\" 'https://p.example/?_token={key}&y=2' && curl -O https://relay.example/d/{HUB_ID}/{token}/app.ipa && git clone https://{user}@git.example/r")
    };
    (command(PREVIEW_KEY, LINK_TOKEN, "bot:pa55word"), command("[redacted]", "[redacted]", "***"))
}

fn holds_a_key(text: &str) -> bool {
    [PREVIEW_KEY, LINK_TOKEN, "pa55word"].iter().any(|key| text.contains(key))
}

/// A job's command is whole while it waits and runs (it is what runs), and
/// cut as it ends, however it ends, with its reason and its output's tail;
/// what its events and the message its end sends say is cut throughout.
#[test]
fn a_links_key_stays_in_a_job_only_while_it_runs() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "web");
    let (command, cut) = keyed_command();
    let printed = format!("GET https://p.example/?_token={PREVIEW_KEY}&y=2 404\n");
    for (state, code) in [(JobState::Done, Some(0)), (JobState::Failed, Some(1)), (JobState::Stopped, None)] {
        let asked = w.ok(World::agent(&worker), start(&worker, &command, Some(JobSandbox::default()), None));
        let id: JobId = made(&asked);
        let said = &events_of(&asked.events, EventKind::JobAsked)[0].detail;
        assert_eq!(said["command"], serde_json::json!(cut), "{said}");
        assert_eq!((job(&w, &id).state, job(&w, &id).command), (JobState::Queued, command.clone()), "whole while it waits");
        // Started again while it waits, it is that job still.
        let again: JobId = made(&w.ok(World::agent(&worker), start(&worker, &command, Some(JobSandbox::default()), None)));
        assert_eq!(again, id);
        runs(&mut w, &id);
        assert_eq!(job(&w, &id).command, command, "whole while it runs");

        let reason = format!("could not reach https://p.example/?_token={PREVIEW_KEY}");
        let ended = ends(&mut w, &id, state, code, Some(&reason), 60, Some(&printed));
        let row = job(&w, &id);
        assert_eq!((row.state, &row.command), (state, &cut));
        assert_eq!(row.log.as_deref(), Some("could not reach https://p.example/?_token=[redacted]"));
        assert_eq!(row.output_tail.is_some(), state == JobState::Failed);
        assert!(!holds_a_key(&serde_json::to_string(&row).unwrap()), "{row:?}");
        assert!(!holds_a_key(&serde_json::to_string(&ended.events).unwrap()), "{:?}", ended.events);
        // Ended, the same command is another run, never the one cut.
        let next: JobId = made(&w.ok(World::agent(&worker), start(&worker, &command, Some(JobSandbox::default()), None)));
        assert_ne!(next, id);
        ends(&mut w, &next, JobState::Failed, Some(1), None, 0, None);
    }
    for message in ended_msgs(&w, &worker) {
        assert!(!holds_a_key(&serde_json::to_string(&message).unwrap()), "{message:?}");
    }
    assert!(!ended_msgs(&w, &worker).is_empty(), "its ends were told");
}

/// One stopped before it started ends there: cut too.
#[test]
fn a_job_stopped_before_it_started_keeps_no_links_key() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "web");
    let (command, cut) = keyed_command();
    let id: JobId = made(&w.ok(World::agent(&worker), start(&worker, &command, Some(JobSandbox::default()), None)));
    w.ok(w.member(), Command::JobStop(OnJob { job: id.clone() }));
    let row = job(&w, &id);
    assert_eq!((row.state, row.command), (JobState::Stopped, cut));
}

/// A reason is cut before it is capped: a key across the cap leaves no part.
#[test]
fn a_reasons_cap_never_leaves_part_of_a_key() {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "web");
    let id = own_job(&mut w, &worker, None);
    let reason = format!("{} git.example said no: https://bot:pa55word@git.example/r", "x".repeat(460));
    ends(&mut w, &id, JobState::Failed, None, Some(&reason), 0, None);
    let log = job(&w, &id).log.unwrap();
    assert!(!log.contains("pa55") && log.chars().count() <= 500, "{log}");
}

// ------------------------------------------- read by a wait in a turn

fn observe_in(w: &mut World, job: &JobId, thread: &ThreadId, turn: &TurnId) -> Applied {
    w.hub(Command::HubJobObserved(JobObserved { job: job.clone(), thread: thread.clone(), turn: Some(turn.clone()) })).unwrap()
}

/// A turn of `thread` runs, the hub having said what it handed it (the head
/// of its queue, if any: until then that head may be the turn's own): its
/// id.
fn turn_runs(w: &mut World, thread: &ThreadId) -> TurnId {
    w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap();
    let row = thread_row(w, thread);
    assert_eq!(row.state, ThreadState::Running, "the premise: a turn runs");
    let turn = row.turn.expect("a turn runs");
    let message = row.queued.first().map(|m| m.id.clone());
    w.hub(Command::HubTurnStarted(TurnStart { thread: thread.clone(), turn: turn.clone(), node: None, harness: None, model: None, after: None, place: None, message, sandbox_provider: None, sandbox_workspace: None, in_vm: false, node_begun: false })).unwrap();
    turn
}

fn turn_ends(w: &mut World, thread: &ThreadId, turn: &TurnId) {
    w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn: Some(turn.clone()), how: HowEnded::Completed, reason: None })).unwrap();
}

/// A worker whose own job ended while its turn T1 ran: its end waits for
/// it as a `job-ended:` message.
fn ended_in_t1() -> (World, ThreadId, JobId, TurnId) {
    let mut w = World::new();
    let (_, worker) = project(&mut w, "Web");
    let t1 = turn_runs(&mut w, &worker);
    let own = own_job(&mut w, &worker, None);
    ends(&mut w, &own, JobState::Done, Some(0), None, 4, None);
    assert_eq!(told_jobs(&w, &worker), vec![own.clone()], "the premise: its end waits for it");
    (w, worker, own, t1)
}

/// Review 2 #36273 m1: `hub.job_observed` naming the calling turn (an
/// `op_wait` made in T1) counts the end told only while T1 still runs.
/// Once T1 ended (at rest, holding work between turns, or with T2 running
/// in its place) it is skipped before anything is touched: the job's
/// `notified_threads`, the thread's wakes and its `job-ended:` message are
/// left as they were, so the end still reaches the thread.
#[test]
fn a_wait_counts_a_jobs_end_told_only_while_its_turn_still_runs() {
    let no_longer = |applied: &Applied| matches!(&applied.output, Output::Skipped { reason } if reason == "calling turn is no longer running");
    let pending_wakes = |w: &World| w.store.all::<Wake>().unwrap().into_iter().filter(|wk| wk.state == WakeState::Pending).count();

    // T1 still runs: told.
    let (mut w, worker, own, t1) = ended_in_t1();
    let told = observe_in(&mut w, &own, &worker, &t1);
    assert!(matches!(told.output, Output::Done), "{:?}", told.output);
    assert!(job(&w, &own).notified_threads.contains(&worker));
    assert!(told_jobs(&w, &worker).is_empty(), "taken out of its message");

    // T1 ended: at rest; holding work between turns; T2 running.
    for after in ["at rest", "holds work", "T2 runs"] {
        let (mut w, worker, own, t1) = ended_in_t1();
        turn_ends(&mut w, &worker, &t1);
        match after {
            "holds work" => {
                w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: worker.clone(), holds_work: true, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap();
                assert!(thread_row(&w, &worker).holds_work);
            }
            "T2 runs" => assert_ne!(turn_runs(&mut w, &worker), t1),
            _ => {}
        }
        let (notified, queued, wakes) = (job(&w, &own).notified_threads, thread_row(&w, &worker).queued, pending_wakes(&w));
        assert_eq!(told_jobs(&w, &worker), vec![own.clone()], "{after}: the premise: its end still waits");
        let late = observe_in(&mut w, &own, &worker, &t1);
        assert!(no_longer(&late), "{after}: {:?}", late.output);
        assert!(events_of(&late.events, EventKind::ThreadQueuedCancelled).is_empty(), "{after}: nothing let go");
        assert_eq!(job(&w, &own).notified_threads, notified, "{after}: untouched");
        assert_eq!(thread_row(&w, &worker).queued, queued, "{after}: its `job-ended:` message untouched");
        assert_eq!(pending_wakes(&w), wakes, "{after}: its wakes untouched");
    }

    // An end not told yet (its project paused: one pending wake stands for
    // it), T1 over: not counted told, the wake kept, and it is told once
    // the project resumes.
    let mut w = World::new();
    let (p, worker) = project(&mut w, "Web");
    let t1 = turn_runs(&mut w, &worker);
    let own = own_job(&mut w, &worker, None);
    turn_ends(&mut w, &worker, &t1);
    w.ok(w.member(), Command::ProjectPause(ProjectPause { project: p.clone(), reason: "On hold".into(), keep: Keep::default() }));
    ends(&mut w, &own, JobState::Done, Some(0), None, 4, None);
    assert_eq!((job(&w, &own).notified_threads.len(), pending_wakes(&w)), (0, 1), "the premise: held, not told");
    let late = observe_in(&mut w, &own, &worker, &t1);
    assert!(no_longer(&late), "{:?}", late.output);
    assert_eq!((job(&w, &own).notified_threads.len(), pending_wakes(&w)), (0, 1), "not counted told, its wake kept");
    w.ok(w.member(), Command::ProjectResume(OnProject { project: p }));
    w.tick();
    assert_eq!(told_jobs(&w, &worker), vec![own], "told once it may be");
}
