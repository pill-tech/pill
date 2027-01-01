//! Sandbox jobs on a par with the provider's own CLI: a sandbox a job keeps
//! for a bounded time (`ttl_s`, eight hours at most) on a provider known to
//! end it then is kept unasked; the hub says which sandbox a job keeps and
//! when it is destroyed; that sandbox is run in again unasked by its owner
//! alone (its thread, its project's Hive, or the thread that took over the
//! item its thread held when its job kept it), never by another project's,
//! and never once destroyed; files a job brings back (`pull`) land unasked
//! only where a folder could be sent from.
//!
//! Run with `cargo test -p pill-record --test sandboxes sandbox_job_parity::`.

use crate::common;

use common::*;
use pill_proto::command::*;
use pill_proto::sandbox_jobs::{JobPlacement, JobPull, PlacementReason};
use pill_proto::*;
use pill_record::RecordStore;

fn boat(w: &mut World) -> SandboxProviderId {
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "boat.dev".into(), name: None, credential: Some("boat-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    provider_named(w, "boat.dev")
}

fn custom(w: &mut World, heavy: bool) -> SandboxProviderId {
    // As the hub adds one once its plugin described itself: its fields said.
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Custom, plugin: "/opt/pill-sandbox-lab".into(), name: Some("Lab".into()), credential: None, fields: Some(SandboxFields::default()), key: None, setup_url: None, tier: None, use_for_heavy_jobs: heavy, capabilities: None }));
    provider_named(w, "Lab")
}

fn provider_named(w: &World, name: &str) -> SandboxProviderId {
    let ws = w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap();
    ws.sandbox_providers.into_iter().find(|p| p.name == name).unwrap_or_else(|| panic!("no provider {name}")).id
}

fn in_sandbox(thread: &ThreadId, sandbox: JobSandbox) -> Command {
    Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: thread.clone(), command: "cargo test --locked".into(), place: None, sandbox: Some(sandbox), notify_on_end: None, node: None, folder: None, if_allowed: false })
}

fn kept_for(ttl: u32) -> JobSandbox {
    JobSandbox { keep: true, ttl_s: Some(ttl), ..JobSandbox::default() }
}

fn running(id: &str) -> JobSandbox {
    JobSandbox { sandbox: Some(id.into()), ..JobSandbox::default() }
}

/// How a thread's job start came out: `ran` (a job made, nothing asked),
/// or `asked`.
fn outcome(applied: &Applied) -> &'static str {
    match &applied.output {
        Output::Created { row } if row.kind == RowKind::Job => "ran",
        Output::Raised { .. } => "asked",
        other => panic!("neither ran nor asked: {other:?}"),
    }
}

fn job_of(applied: &Applied) -> JobId {
    match &applied.output {
        Output::Created { row } if row.kind == RowKind::Job => JobId::parse(&row.id).unwrap(),
        other => panic!("no job was made: {other:?}"),
    }
}

fn job(w: &World, id: &JobId) -> Job {
    w.store.find::<Job>(id.as_str()).unwrap().unwrap()
}

fn said(job: &JobId, state: JobState, provider: Option<&SandboxProviderId>, sandbox: Option<&str>, destroyed: bool) -> Command {
    Command::HubJobState(JobStateSet {
        job: job.clone(),
        state,
        exit_code: state.ended().then_some(0),
        reason: None,
        placement: provider.map(|p| JobPlacement { provider: p.clone(), reason: PlacementReason::Primary }),
        output_bytes: 0,
        output_tail: None,
        sandbox_id: sandbox.map(str::to_owned),
        sandbox_destroyed: destroyed,
    })
}

/// A job `by` starts that keeps a sandbox, which the hub then says it made
/// on `provider` as `sandbox`, and ends.
fn keeps(w: &mut World, by: &ThreadId, thread: &ThreadId, provider: &SandboxProviderId, sandbox: &str) -> JobId {
    let id = job_of(&w.ok(World::agent(by), in_sandbox(thread, kept_for(7_200))));
    w.hub(said(&id, JobState::Running, Some(provider), None, false)).unwrap();
    w.hub(said(&id, JobState::Running, None, Some(sandbox), false)).unwrap();
    w.hub(said(&id, JobState::Done, None, None, false)).unwrap();
    id
}

fn project(w: &mut World, name: &str) -> (ProjectId, ThreadId, ThreadId) {
    let p = w.project(name);
    let hive = w.hive(&p);
    let worker = w.thread(Some(&p), "Worker");
    (p, hive, worker)
}

/// A sandbox kept with a time to live of eight hours at most, on a
/// provider known to end it then, is kept unasked; with none, or past the
/// most, or where a provider it may fail over to is not known to end it,
/// it is still asked.
#[test]
fn a_sandbox_kept_for_a_bounded_time_on_a_provider_that_ends_it_is_kept_unasked() {
    let mut w = World::new();
    boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, kept_for(7_200)))), "ran");
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, kept_for(28_800)))), "ran");
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, JobSandbox { keep: true, ..JobSandbox::default() }))), "asked", "kept with no time to live");
    // Past the most, or under the job's own time: refused before anything is asked.
    for bad in [kept_for(28_801), kept_for(600), JobSandbox { ttl_s: Some(60), timeout_s: Some(61), ..JobSandbox::default() }] {
        let refused = w.store.apply(&Envelope::new(format!("c-{bad:?}"), World::agent(&hive), in_sandbox(&hive, bad.clone())), w.now);
        assert!(matches!(refused, Err(Rejected::Invalid { .. })), "{bad:?}: {refused:?}");
    }
    // A provider it may fail over to that the record does not know ends its
    // sandboxes: asked, so a failover never keeps one unbounded.
    custom(&mut w, true);
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, kept_for(7_200)))), "asked");
}

/// Background snapshots turned off never change whether a kept sandbox is
/// asked, and the ask says so, under what becomes of the sandbox, only
/// where the job turned them off on one it keeps.
#[test]
fn snapshots_off_change_no_asking_and_are_said_of_a_kept_sandbox_alone() {
    const OFF: &str = "Background snapshots off (stopping erases the sandbox)";
    let mut w = World::new();
    boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let off = |sandbox: JobSandbox| JobSandbox { snapshots: Some(false), ..sandbox };
    let ran = ran_job(&mut w, &hive, &hive, off(kept_for(7_200)));
    assert_eq!(ran.sandbox.and_then(|sandbox| sandbox.snapshots), Some(false), "kept for the hub to make it so");
    let unbounded = JobSandbox { keep: true, ..JobSandbox::default() };
    for (sandbox, said) in [(unbounded.clone(), false), (off(unbounded.clone()), true), (JobSandbox { snapshots: Some(true), ..unbounded }, false)] {
        let applied = w.ok(World::agent(&hive), in_sandbox(&hive, sandbox.clone()));
        let words = asked_words(&raised_ask(&applied));
        assert_eq!(words.lines().any(|line| line == OFF), said, "{sandbox:?}: {words}");
    }
    // One destroyed with its job goes without them anyway: nothing to say.
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let t = w.thread(None, "Build");
    let words = |w: &mut World, sandbox: JobSandbox| asked_words(&raised_ask(&w.ok(World::agent(&t), in_sandbox(&t, sandbox))));
    let once = words(&mut w, off(JobSandbox::default()));
    assert!(!once.contains("snapshots") && once.contains("Destroys the sandbox afterwards"), "{once}");
    let kept = words(&mut w, off(kept_for(5_400)));
    assert!(kept.contains(&format!("Keeps the sandbox afterwards, for up to 90 minutes from when it is made\n{OFF}\nStops after ")), "{kept}");
}

/// Narrows who may use `provider` to the work of `project` alone.
fn only_for(w: &mut World, provider: &SandboxProviderId, project: &ProjectId) {
    let set = ReachSet {
        target: ReachTarget::SandboxProvider { provider: provider.clone() },
        reach: Some(Reach { projects: ProjectReach::Only { projects: vec![project.clone()] }, ..Reach::nowhere() }),
        force: true,
        inherit: false,
    };
    w.ok(w.member(), Command::ReachSet(set));
}

/// #48850 m3: only the providers a job may run on bear on whether its kept
/// sandbox is bounded. One not known to end its sandboxes, whose reach
/// leaves the work out, never makes the job asked; the work it reaches is
/// still asked.
#[test]
fn a_provider_out_of_reach_never_makes_a_bounded_kept_sandbox_asked() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    let (ops, _, in_ops) = project(&mut w, "Ops");
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, kept_for(7_200)))), "asked", "the premise: Lab, in reach, is not known to end it");
    only_for(&mut w, &lab, &ops);
    for by in [&worker, &hive] {
        assert_eq!(outcome(&w.ok(World::agent(by), in_sandbox(&worker, kept_for(7_200)))), "ran", "{by}: boat.dev alone may run it");
    }
    assert_eq!(outcome(&w.ok(World::agent(&in_ops), in_sandbox(&in_ops, kept_for(7_200)))), "asked", "Lab still reaches Ops");
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox { keep: true, ..JobSandbox::default() }))), "asked", "kept with no time to live");
}

/// #48850 m2: a sandbox its owner kept on a provider whose reach was then
/// narrowed past the owner's work is refused, naming the sandbox alone,
/// to its thread, its project's Hive and the member alike, never asked;
/// reached again, it is run in as before.
#[test]
fn a_sandbox_kept_on_a_provider_no_longer_in_reach_is_refused_naming_it_alone() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, true);
    let (web, hive, worker) = project(&mut w, "Web");
    let (ops, _, _) = project(&mut w, "Ops");
    kept_on(&mut w, &worker, &lab, "sb-kept", JobState::Done);
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, running("sb-kept")))), "ran", "the premise: its own, in reach");
    only_for(&mut w, &lab, &ops);
    let (asks, jobs) = (w.store.all::<Ask>().unwrap().len(), w.store.all::<Job>().unwrap().len());
    for actor in [World::agent(&worker), World::agent(&hive), w.member()] {
        match w.send(actor.clone(), in_sandbox(&worker, running("sb-kept"))) {
            Err(Rejected::Conflict { reason, .. }) => {
                assert_eq!(reason, pill_proto::sandbox_jobs::kept_unreached("sb-kept"), "{actor:?}");
                assert!(!reason.contains("Lab") && !reason.contains(lab.as_str()), "{reason}");
            }
            other => panic!("{actor:?}: {other:?}"),
        }
    }
    assert_eq!((w.store.all::<Ask>().unwrap().len(), w.store.all::<Job>().unwrap().len()), (asks, jobs), "nothing asked, nothing run");
    only_for(&mut w, &lab, &web);
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, running("sb-kept")))), "ran");
}

#[test]
fn a_sandbox_kept_on_a_custom_provider_alone_is_still_asked() {
    let mut w = World::new();
    custom(&mut w, true);
    let (_, hive, _) = project(&mut w, "Web");
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, kept_for(3_600)))), "asked");
    // A sandbox destroyed once it ends is unasked there as anywhere.
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, JobSandbox { ttl_s: Some(3_600), ..JobSandbox::default() }))), "ran");
}

/// The hub says which sandbox a job keeps, once made; it never changes
/// after, and only a job that keeps one is said to; its destroying is said
/// while it runs, or after it ended, and nothing else of an ended job moves.
#[test]
fn the_hub_says_which_sandbox_a_job_keeps_and_when_it_is_destroyed() {
    let mut w = World::new();
    let on = boat(&mut w);
    let t = w.thread(None, "Build");
    let id = job_of(&w.ok(w.member(), in_sandbox(&t, kept_for(7_200))));
    let row = job(&w, &id);
    assert_eq!((row.sandbox_id.as_deref(), row.sandbox_destroyed), (None, false));
    w.hub(said(&id, JobState::Running, Some(&on), None, false)).unwrap();
    w.hub(said(&id, JobState::Running, None, Some("sb-kept"), false)).unwrap();
    assert_eq!(job(&w, &id).sandbox_id.as_deref(), Some("sb-kept"));
    assert!(job(&w, &id).keeps_sandbox(&on, "sb-kept"));
    // Said again with another: the first stands.
    w.hub(said(&id, JobState::Running, None, Some("sb-other"), false)).unwrap();
    assert_eq!(job(&w, &id).sandbox_id.as_deref(), Some("sb-kept"));
    w.hub(said(&id, JobState::Done, None, None, false)).unwrap();
    let ended = job(&w, &id);
    assert_eq!((ended.state, ended.exit_code, ended.sandbox_destroyed), (JobState::Done, Some(0), false));
    // Destroyed after it ended, whatever state the word carries: marked,
    // nothing else of it changes.
    let applied = w.hub(said(&id, JobState::Running, None, None, true)).unwrap();
    assert!(matches!(applied.output, Output::Done), "{:?}", applied.output);
    let gone = job(&w, &id);
    assert!(gone.sandbox_destroyed && !gone.keeps_sandbox(&on, "sb-kept") && gone.kept_sandbox(&on, "sb-kept"));
    assert_eq!((gone.state, gone.exit_code, gone.ended), (ended.state, ended.exit_code, ended.ended));
    // A job that keeps nothing is never said to keep one.
    let plain = job_of(&w.ok(w.member(), in_sandbox(&t, JobSandbox::default())));
    w.hub(said(&plain, JobState::Running, Some(&on), Some("sb-x"), false)).unwrap();
    assert_eq!(job(&w, &plain).sandbox_id, None);
    // Restarted while it ran: its kept sandbox is destroyed with it.
    let mid = job_of(&w.ok(w.member(), in_sandbox(&t, kept_for(7_200))));
    w.hub(said(&mid, JobState::Running, Some(&on), Some("sb-mid"), false)).unwrap();
    w.hub(said(&mid, JobState::Failed, None, None, true)).unwrap();
    assert!(job(&w, &mid).sandbox_destroyed);
    // A row an older hub wrote reads as keeping nothing.
    let text = serde_json::to_value(job(&w, &plain)).unwrap();
    assert!(text.get("sandbox_id").is_none() && text.get("sandbox_destroyed").is_none(), "{text}");
}

/// A sandbox a job kept is run in again unasked by its owner alone: the
/// thread whose job kept it, or its project's Hive for a job of the
/// project; never another project's Hive, a thread not its owner, one no
/// job kept, nor one destroyed.
#[test]
fn a_kept_sandbox_is_run_in_again_unasked_by_its_owner_alone() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, worker) = project(&mut w, "Web");
    let (_, other_hive, _) = project(&mut w, "Ops");
    // Hive's own, and one Hive kept for a worker under it.
    keeps(&mut w, &hive, &hive, &on, "sb-hive");
    let workers = keeps(&mut w, &hive, &worker, &on, "sb-worker");
    assert_eq!(job(&w, &workers).thread, worker);
    for sandbox in ["sb-hive", "sb-worker"] {
        assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, running(sandbox)))), "ran", "{sandbox}");
        assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&worker, running(sandbox)))), "ran", "{sandbox}: for a thread under it");
        // Another project's Hive: asked, never run.
        assert_eq!(outcome(&w.ok(World::agent(&other_hive), in_sandbox(&other_hive, running(sandbox)))), "asked", "{sandbox}");
    }
    // One no job kept, or kept on another provider than the job names.
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, running("sb-nobodys")))), "asked");
    let lab = custom(&mut w, false);
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, JobSandbox { provider: Some(lab), ..running("sb-hive") }))), "asked");
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, JobSandbox { provider: Some(on.clone()), ..running("sb-hive") }))), "ran");
    // Destroyed: never again. Its owner is told it is gone, never asked;
    // another project's Hive is told nothing of it, and asked as before.
    let hives = w.store.kept_sandbox_jobs("sb-hive").unwrap().remove(0).id;
    w.hub(said(&hives, JobState::Done, None, None, true)).unwrap();
    assert_eq!(tried_why(&mut w, &hive, running("sb-hive")), "refused: the sandbox `sb-hive` was already destroyed: run the job in a new sandbox");
    assert_eq!(outcome(&w.ok(World::agent(&other_hive), in_sandbox(&other_hive, running("sb-hive")))), "asked");
    assert_eq!(w.store.kept_sandbox_jobs("sb-hive").unwrap().len(), 1, "it is still found, destroyed");
    assert!(w.store.kept_sandbox_jobs("sb-nobodys").unwrap().is_empty());
}

/// A thread that takes over an item another thread let go (its claim
/// reclaimed after a failed resume, stopped, timed out or handed back)
/// runs again, unasked, in the sandbox that thread's job kept while it
/// held the item: a recovery dispatch can read what the failed thread left
/// without the member's yes. Never one kept after that claim ended, never
/// once it lets the item go itself, and never for a thread of the project
/// that did not take the item over.
#[test]
fn a_thread_that_takes_over_an_item_runs_in_the_sandbox_its_last_holder_kept_unasked() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (p, _hive, worker) = project(&mut w, "Web");
    let rescuer = w.thread(Some(&p), "Rescuer");
    let bystander = w.thread(Some(&p), "Bystander");
    let o = w.outcome(&p, "Live auth sweep");
    let item = match w.ok(w.member(), Command::ItemFile(item_under(&o, "Tier 3 sweep"))).output {
        Output::Filed { item, .. } => item,
        other => panic!("{other:?}"),
    };
    w.claim(&worker, &item, 600_000).unwrap();
    keeps(&mut w, &worker, &worker, &on, "sb-work");
    let read_only = |sandbox: &str| JobSandbox { upload: false, ..running(sandbox) };
    // Before it takes the item over: another thread's sandbox, asked.
    assert_eq!(outcome(&w.ok(World::agent(&rescuer), in_sandbox(&rescuer, read_only("sb-work")))), "asked");
    // The worker's claim ends; the rescuer claims the item.
    w.now += 1_000;
    w.ok(World::agent(&worker), Command::ItemRelease(ItemRelease { item: item.clone(), note: Some("resume failed".into()) }));
    w.now += 1_000;
    // Kept by the worker after its claim ended: not the item's.
    keeps(&mut w, &worker, &worker, &on, "sb-later");
    w.claim(&rescuer, &item, 600_000).unwrap();
    assert_eq!(outcome(&w.ok(World::agent(&rescuer), in_sandbox(&rescuer, read_only("sb-work")))), "ran", "named with no provider");
    assert_eq!(outcome(&w.ok(World::agent(&rescuer), in_sandbox(&rescuer, JobSandbox { provider: Some(on.clone()), ..read_only("sb-work") }))), "ran", "named on its provider");
    assert_eq!(outcome(&w.ok(World::agent(&rescuer), in_sandbox(&rescuer, read_only("sb-later")))), "asked", "kept after the claim ended");
    // A thread of the project that took nothing over: asked as before.
    assert_eq!(outcome(&w.ok(World::agent(&bystander), in_sandbox(&bystander, read_only("sb-work")))), "asked");
    // Its keeper still owns it.
    assert_eq!(outcome(&w.ok(World::agent(&worker), in_sandbox(&worker, read_only("sb-work")))), "ran");
    // The rescuer lets the item go: no longer its own.
    w.ok(World::agent(&rescuer), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
    assert_eq!(outcome(&w.ok(World::agent(&rescuer), in_sandbox(&rescuer, read_only("sb-work")))), "asked");
}

/// An item filed under a new outcome of `p`.
fn item_in(w: &mut World, p: &ProjectId, title: &str) -> ItemId {
    let o = w.outcome(p, title);
    match w.ok(w.member(), Command::ItemFile(item_under(&o, title))).output {
        Output::Filed { item, .. } => item,
        other => panic!("{other:?}"),
    }
}

fn release(w: &mut World, by: &ThreadId, item: &ItemId) {
    w.ok(World::agent(by), Command::ItemRelease(ItemRelease { item: item.clone(), note: None }));
}

/// Review 1 P2-1 and M2: only a sandbox its keeper kept while it held the
/// item, from its claim's start to its end, is taken over; one it kept
/// before it claimed the item (for other work, or none) stays its own,
/// and a successor whose own lease ran out (not yet swept) takes over
/// nothing.
#[test]
fn only_a_sandbox_kept_while_its_keeper_held_the_item_is_taken_over() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (p, _hive, worker) = project(&mut w, "Web");
    let rescuer = w.thread(Some(&p), "Rescuer");
    let item = item_in(&mut w, &p, "Live auth sweep");
    keeps(&mut w, &worker, &worker, &on, "sb-before");
    w.now += 1_000;
    w.claim(&worker, &item, 600_000).unwrap();
    w.now += 1_000;
    keeps(&mut w, &worker, &worker, &on, "sb-during");
    w.now += 1_000;
    release(&mut w, &worker, &item);
    w.now += 1_000;
    w.claim(&rescuer, &item, 600_000).unwrap();
    assert_eq!(tried_why(&mut w, &rescuer, running("sb-before")), "asked", "kept before its keeper claimed the item");
    assert_eq!(tried_why(&mut w, &rescuer, running("sb-during")), "ran");
    // Its own lease ran out, the sweep not yet come: nothing taken over.
    w.now += 600_001;
    assert_eq!(tried_why(&mut w, &rescuer, running("sb-during")), "asked", "a lapsed lease");
}

/// Review 1 M5: the thread that took the work over is told what its keeper
/// is told of the sandbox (short of time, being destroyed, or destroyed), refused rather
/// than asked; a thread that took nothing over is told nothing, and asked.
#[test]
fn a_thread_that_took_the_work_over_is_told_the_kept_sandboxs_time_and_end() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (p, _hive, worker) = project(&mut w, "Web");
    let (rescuer, bystander) = (w.thread(Some(&p), "Rescuer"), w.thread(Some(&p), "Bystander"));
    let item = item_in(&mut w, &p, "Live auth sweep");
    w.claim(&worker, &item, 600_000).unwrap();
    let keeper = keeps(&mut w, &worker, &worker, &on, "sb-work");
    release(&mut w, &worker, &item);
    w.claim(&rescuer, &item, 36_000_000).unwrap();
    // 3200 s of its 7200 s left: the default hour does not fit.
    w.now = job(&w, &keeper).started.unwrap() + 4_000_000;
    let why = tried_why(&mut w, &rescuer, running("sb-work"));
    assert!(why.starts_with("refused:") && why.contains("3200s"), "{why}");
    assert_eq!(tried_why(&mut w, &rescuer, JobSandbox { timeout_s: Some(1_800), ..running("sb-work") }), "ran");
    assert_eq!(tried_why(&mut w, &bystander, JobSandbox { timeout_s: Some(1_800), ..running("sb-work") }), "asked");
    // Its job ends first: a sandbox is not destroyed while one runs in it.
    let ran: Vec<Job> = w.store.all::<Job>().unwrap().into_iter().filter(|j| j.thread == rescuer).collect();
    assert_eq!(ran.len(), 1, "{ran:?}");
    w.hub(said(&ran[0].id, JobState::Running, Some(&on), None, false)).unwrap();
    w.hub(said(&ran[0].id, JobState::Done, None, None, false)).unwrap();
    // Being destroyed: a job that fits the time left is told so, never
    // asked (one that does not is told of the time first, as above).
    let fits = || JobSandbox { timeout_s: Some(1_800), ..running("sb-work") };
    let mark = |destroying: bool| Command::HubSandboxDestroying(SandboxDestroying { job: keeper.clone(), destroying });
    assert_eq!(w.hub(mark(true)).unwrap().output, Output::Done);
    assert_eq!(tried_why(&mut w, &rescuer, fits()), "refused: the sandbox `sb-work` is being destroyed (`sandbox_destroy`): run the job in a new sandbox");
    assert_eq!(tried_why(&mut w, &bystander, fits()), "asked");
    assert_eq!(w.hub(mark(false)).unwrap().output, Output::Done);
    // Destroyed: told so, never asked.
    w.hub(said(&keeper, JobState::Done, None, None, true)).unwrap();
    assert_eq!(tried_why(&mut w, &rescuer, running("sb-work")), "refused: the sandbox `sb-work` was already destroyed: run the job in a new sandbox");
    assert_eq!(tried_why(&mut w, &bystander, running("sb-work")), "asked");
}

/// Review 1 M5: a contact's conversation takes over no kept sandbox, even
/// holding the item its keeper let go.
#[test]
fn a_contacts_conversation_takes_over_no_kept_sandbox() {
    let dir = std::env::temp_dir().join(format!("pill-kept-contact-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    let on = boat(&mut w);
    let (p, _hive, worker) = project(&mut w, "Web");
    let rescuer = w.thread(Some(&p), "Rescuer");
    let item = item_in(&mut w, &p, "Live auth sweep");
    w.claim(&worker, &item, 600_000).unwrap();
    keeps(&mut w, &worker, &worker, &on, "sb-work");
    release(&mut w, &worker, &item);
    w.claim(&rescuer, &item, 600_000).unwrap();
    assert_eq!(tried_why(&mut w, &rescuer, running("sb-work")), "ran", "taken over, before it is a contact's conversation");
    let raw = rusqlite::Connection::open(&path).unwrap();
    let tag = r#"{"session_context":"message_assistant","contact_id":"ctc_01ARZ3NDEKTSV4RRFFQ69G5FA1","contact_name":"Maya","contact_tier":"trusted","line":"imessage"}"#;
    raw.execute("UPDATE r_thread SET body = json_set(body, '$.assistant', json(?)) WHERE id = ?", [tag, rescuer.as_str()]).unwrap();
    drop(raw);
    assert!(w.store.find::<Thread>(rescuer.as_str()).unwrap().unwrap().contact_conversation());
    // Asked, or refused outright: never run.
    if let Ok(applied) = w.store.apply(&Envelope::new(format!("contact-try-{}", rescuer), World::agent(&rescuer), in_sandbox(&rescuer, running("sb-work"))), w.now) {
        assert_ne!(outcome(&applied), "ran");
    }
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// How a thread's job start came out, refusals too: `ran`, `asked` or
/// `refused`.
fn tried(w: &mut World, by: &ThreadId, sandbox: JobSandbox) -> &'static str {
    let n = w.store.all::<Job>().unwrap().len() + w.store.all::<Ask>().unwrap().len();
    match w.store.apply(&Envelope::new(format!("try-{n}-{by}-{sandbox:?}"), World::agent(by), in_sandbox(by, sandbox)), w.now) {
        Ok(applied) => outcome(&applied),
        Err(Rejected::Invalid { .. }) => "refused",
        Err(other) => panic!("{other:?}"),
    }
}

/// P1-1: files a job brings back are written on the thread's machine, so
/// they land unasked only where the thread may write (as a save of a file
/// is held): its own folder in Pill's state, or the folder the member gave
/// it to work in, and folders inside. Anywhere else it only names or may
/// read is asked; where nothing is ever written, for anyone, is refused.
#[test]
fn a_pull_lands_unasked_only_where_its_thread_may_write() {
    let mut w = World::new();
    boat(&mut w);
    let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Build", "folder": "/srv/work/app" })).unwrap();
    let t = ThreadId::parse(&match w.ok(w.member(), Command::ThreadCreate(create)).output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    })
    .unwrap();
    let pull = |paths: &[&str], to: Option<&str>| JobSandbox { pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: to.map(str::to_owned) }), ..JobSandbox::default() };
    // Its folder, as given: unasked; so its own folder in Pill's state.
    assert_eq!(tried(&mut w, &t, pull(&["target/release/app"], None)), "ran");
    assert_eq!(tried(&mut w, &t, pull(&["dist"], Some("/srv/work/app/out"))), "ran");
    assert_eq!(tried(&mut w, &t, pull(&["dist"], Some(&format!("~/.pill/node/threads/{t}/out")))), "ran");
    // Folders it could send from, but never write: asked.
    for to in ["/srv/work/other", "/srv/data", "~/.codex"] {
        assert_eq!(tried(&mut w, &t, pull(&["config"], Some(to))), "asked", "{to}");
    }
    // Where a pull could run code on the machine: never unasked (asked, or
    // refused outright where nothing is ever written).
    for (to, path) in [("~/.config/git", "config"), ("~/.local/bin", "tool"), ("~/Library/LaunchAgents", "agent.plist"), ("/srv/work/app/.git/hooks", "pre-commit"), ("/opt/homebrew/bin", "tool"), ("~/.config/fish", "config.fish")] {
        assert_ne!(tried(&mut w, &t, pull(&[path], Some(to))), "ran", "{to}/{path}");
    }
    // Where nothing is ever written, the member's yes or not: refused.
    for (to, path) in [
        ("~/Library/LaunchAgents", "agent.plist"),
        ("/srv/work/app/.git/hooks", "pre-commit"),
        ("/srv/work/app", ".git/hooks/pre-commit"),
        ("/opt/homebrew/bin", "tool"),
        ("~/.config/fish", "config.fish"),
        ("/srv/work/app", ".zshrc"),
    ] {
        assert_eq!(tried(&mut w, &t, pull(&[path], Some(to))), "refused", "{to}/{path}");
    }
    // With no folder named, the folder it works in is held to the same.
    assert_eq!(tried(&mut w, &t, pull(&[".git/hooks/pre-commit"], None)), "refused");
    // Paths no sandbox could pull, or a folder never sent: refused.
    for bad in [pull(&["../etc"], None), pull(&["/etc/passwd"], None), pull(&[], None), pull(&["a"], Some("~/.ssh")), pull(&["a"], Some("/Volumes/External"))] {
        assert_eq!(tried(&mut w, &t, bad.clone()), "refused", "{bad:?}");
    }
}

/// A thread a Hive started in a folder it was not given (one it names
/// itself) writes nowhere unasked but its own folder in Pill's state.
#[test]
fn a_pull_of_a_thread_with_no_folder_given_lands_unasked_in_its_own_alone() {
    let mut w = World::new();
    boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let pull = |to: Option<&str>| JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: to.map(str::to_owned) }), ..JobSandbox::default() };
    // The Hive's discussion works in no folder: its own in Pill's state.
    assert_eq!(tried(&mut w, &hive, pull(None)), "ran");
    assert_eq!(tried(&mut w, &hive, pull(Some(&format!("~/.pill/node/threads/{hive}/out")))), "ran");
    assert_eq!(tried(&mut w, &hive, pull(Some("/srv/work/out"))), "asked");
}

/// A thread given no folder (its task's paths read-only) brings files
/// back unasked into its own folder in Pill's state itself, named under
/// `~` or by the home's full name, `.` landing in it too, whatever folder
/// it sends; never another thread's, nor `threads`, nor a secret, a
/// shell's startup file or a hook inside its own.
#[test]
fn a_pull_lands_unasked_in_its_threads_own_folder_itself() {
    let mut w = World::new();
    boat(&mut w);
    let create: ThreadCreate = serde_json::from_value(serde_json::json!({ "title": "Stills", "paths": ["/srv/data"] })).unwrap();
    let t = ThreadId::parse(&match w.ok(w.member(), Command::ThreadCreate(create)).output {
        Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    })
    .unwrap();
    let other = w.thread(None, "Other");
    let job = |folder: Option<&str>, paths: &[&str], to: Option<&str>| JobSandbox { folder: folder.map(str::to_owned), pull: Some(JobPull { paths: paths.iter().map(|p| (*p).to_owned()).collect(), to: to.map(str::to_owned) }), ..JobSandbox::default() };
    let roots = [format!("/Users/ardud/.pill/node/threads/{t}"), format!("~/.pill/node/threads/{t}")];
    for root in &roots {
        for paths in [&["stills"][..], &["."][..], &["./"][..]] {
            assert_eq!(tried(&mut w, &t, job(Some("/srv/data/app"), paths, Some(root.as_str()))), "ran", "{root} {paths:?}");
            assert_eq!(tried(&mut w, &t, job(None, paths, Some(root.as_str()))), "ran", "{root} {paths:?}");
        }
        // The folder sent is its own folder itself: the pull lands there.
        assert_eq!(tried(&mut w, &t, job(Some(root.as_str()), &["."], None)), "ran", "{root}");
        // A secret, a shell's startup file or a hook inside it: refused.
        for path in [".ssh/id_ed25519", ".bashrc", ".git/hooks/pre-commit", ".z\u{17F}hrc"] {
            assert_eq!(tried(&mut w, &t, job(Some("/srv/data/app"), &[path], Some(root.as_str()))), "refused", "{root} {path}");
        }
    }
    // Another thread's own folder, or `threads`: refused, by a lookalike too.
    for to in [format!("~/.p\u{200B}ill/node/threads/{other}/out"), format!("~/.pill/node/thread\u{17F}/{other}/out"), format!("~/.p\u{200B}ill/node/threads/{t}/out"), format!("~/.pill/node/threads/{other}"), format!("/Users/ardud/.pill/node/threads/{other}/out"), "~/.pill/node/threads".into(), "~/.pill/node".into()] {
        assert_eq!(tried(&mut w, &t, job(Some("/srv/data/app"), &["."], Some(to.as_str()))), "refused", "{to}");
    }
    assert_eq!(tried(&mut w, &t, job(Some(format!("~/.pill/node/threads/{other}").as_str()), &["."], None)), "refused");
    // A folder only shaped like a node's, its own id in it: asked, as any
    // folder that is not its own.
    for lead in ["/Users/victim/.codex", "/Users/ana/Documents", "/srv/pill-hub-data/uploads"] {
        let to = format!("{lead}/local-node/data/threads/{t}");
        assert_eq!(tried(&mut w, &t, job(Some("/srv/data/app"), &["stills"], Some(to.as_str()))), "asked", "{to}");
    }
}

/// On a machine whose data lies elsewhere, a thread's own folder is where
/// that machine said it keeps them: a pull lands there unasked, as it does
/// in one under a home, and nowhere beside it.
#[test]
fn a_pull_lands_unasked_in_its_threads_own_folder_where_its_machine_keeps_it() {
    let mut w = World::new();
    boat(&mut w);
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
    let mut create = new_thread(None, "Stills");
    create.place = Some(place);
    let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let other = w.thread(None, "Other");
    let threads = "/var/lib/pill-hub/local-node/data/threads";
    let pull = |to: &str| JobSandbox { folder: Some("/srv/data/app".into()), pull: Some(JobPull { paths: vec!["stills".into()], to: Some(to.into()) }), ..JobSandbox::default() };
    let own = format!("{threads}/{t}");
    assert_eq!(tried(&mut w, &t, pull(&own)), "asked", "nothing said yet");
    let say = |w: &mut World, threads_dir: Option<&str>| w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "Linux".into(), sandbox: None, capacity: None, threads_dir: threads_dir.map(str::to_owned), home: None }));
    say(&mut w, Some(threads)).unwrap();
    for to in [own.clone(), format!("{own}/out")] {
        assert_eq!(tried(&mut w, &t, pull(&to)), "ran", "{to}");
    }
    let beside = format!("/srv/uploads{own}");
    assert_eq!(tried(&mut w, &t, pull(&beside)), "asked", "{beside}");
    // Another's there, by any name, or where they all lie: its machine
    // unpacks nothing in them, so no yes would land it. Refused, not asked.
    let others = [threads.to_owned(), format!("{threads}/{other}"), format!("{threads}/{other}/{t}"), format!("/var/lib/pill-hub/local-node/data/thread\u{17F}/{other}"), format!("/var/lib/pill-hub/.\u{200B}/local-node/data/threads/{other}")];
    for to in others.into_iter().chain([format!("{own}/../{other}"), format!("{own}/.ssh"), format!("{own}/.git/.\u{200B}/hooks")]) {
        assert_eq!(tried(&mut w, &t, pull(&to)), "refused", "{to}");
    }
    // The folder sent, where it names none: the same.
    let sent = |folder: String| JobSandbox { folder: Some(folder), pull: Some(JobPull { paths: vec!["stills".into()], to: None }), ..JobSandbox::default() };
    assert_eq!(tried(&mut w, &t, sent(format!("{own}/out"))), "ran");
    assert_eq!(tried(&mut w, &t, sent(format!("{threads}/{other}"))), "refused");
}

/// A pull that names no folder lands where its thread's machine runs it. A
/// thread that only reads shares the folder it was given: refused before
/// anything is asked where that is another thread's own in Pill's state,
/// whoever gave it, as its machine would refuse it once the job had run. One
/// that edits may run in a worktree of its own made from it, so its machine
/// says (`pill-node`'s `starter_folder_lineage`). Named, the folder is
/// refused to both; the thread's own lets it through.
#[test]
fn a_pull_naming_no_folder_is_refused_where_a_reader_works_in_anothers_own() {
    const NOT_ITS_OWN: &str = "is where threads' own folders are kept in Pill's state, and is not this thread's own by its plain name";
    let mut w = World::new();
    boat(&mut w);
    let parent = w.thread(None, "Parent");
    let here = |to: Option<&str>| JobSandbox { upload: false, ..pulls(None, to) };
    let refused = |w: &mut World, by: Actor, t: &ThreadId, sandbox: JobSandbox| {
        let asks = w.store.all::<Ask>().unwrap().len();
        match w.refused(by, in_sandbox(t, sandbox)) {
            Rejected::Invalid { reason } => assert!(reason.contains(NOT_ITS_OWN) && !reason.contains(parent.as_str()), "{reason}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "refused, never asked");
    };
    let reads = w.role("Reader", |role| role.reads_only = true);
    // Its starter's own folder, or one in it, as the starter gave it.
    for folder in [format!("~/.pill/node/threads/{parent}"), format!("/Users/ardud/.pill/node/threads/{parent}/tree"), format!("~/.pill/hub/local-node/data/threads/{parent}")] {
        let reader = at_home_as(&mut w, World::agent(&parent), Some(&reads), Some(&folder));
        let editor = at_home(&mut w, World::agent(&parent), Some(&folder));
        for child in [&reader, &editor] {
            assert_eq!(w.store.find::<Thread>(child.as_str()).unwrap().unwrap().folder.as_deref(), Some(folder.as_str()), "the premise");
        }
        for sandbox in [here(None), pulls(None, None)] {
            refused(&mut w, World::agent(&reader), &reader, sandbox.clone());
            // The member's word lands it there no more than the thread's.
            let member = w.member();
            refused(&mut w, member, &reader, sandbox.clone());
            assert_eq!(tried(&mut w, &editor, sandbox), "ran", "{folder}: one that edits");
        }
        for (child, only_reads) in [(&reader, true), (&editor, false)] {
            for sandbox in [here(Some(&folder)), pulls(None, Some(&folder)), pulls(Some(&folder), None)] {
                assert_eq!(tried(&mut w, child, sandbox), "refused", "{folder}, named");
            }
            assert_eq!(tried(&mut w, child, here(Some(&format!("~/.pill/node/threads/{child}")))), let_through(only_reads), "{folder}: its own, named");
        }
    }
    // By a lookalike, of its own folder too, no thread is given one to work
    // in, the member's word or not.
    let id = "thr_01JD0000000000000000000009";
    for folder in [format!("~/.p\u{200B}ill/node/threads/{parent}/out"), format!("~/.p\u{200B}ill/node/thread\u{17F}/{parent}/out"), format!("~/.p\u{200B}ill/node/threads/{id}/out")] {
        let mut create = new_thread(None, "Lookalike");
        create.id = Some(ThreadId::parse(id).unwrap());
        create.folder = Some(folder.clone());
        assert!(matches!(w.refused(w.member(), Command::ThreadCreate(create)), Rejected::Invalid { .. }), "{folder:?}");
    }
    // Its own folder in Pill's state, itself or one in it: as before.
    for (id, inside) in [("thr_01JD0000000000000000000011", ""), ("thr_01JD0000000000000000000012", "/repo")] {
        let mut create = new_thread(None, "Own");
        create.id = Some(ThreadId::parse(id).unwrap());
        create.folder = Some(format!("~/.pill/node/threads/{id}{inside}"));
        let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        assert_eq!(tried(&mut w, &t, here(None)), "ran", "{id}{inside}");
    }
}

/// A job that names no folder sends the one its thread's machine runs it
/// in, which the folder on its row does not say: a thread that edits, given
/// its starter's own, runs in a worktree of its own made from it. So it is
/// never refused for that folder here, whoever starts it: its machine
/// refuses to pack another's, before the job's command runs. One that only
/// reads shares the folder it was given: refused it, named or not, before
/// anything is asked. Named, the folder is refused to both.
#[test]
fn a_job_is_refused_anothers_own_folder_to_send_where_it_names_it_or_only_reads() {
    let mut w = World::new();
    boat(&mut w);
    let parent = w.thread(None, "Parent");
    let reads = w.role("Reader", |role| role.reads_only = true);
    for folder in [format!("~/.pill/node/threads/{parent}"), format!("/Users/ardud/.pill/node/threads/{parent}/tree"), format!("~/.pill/hub/local-node/data/threads/{parent}")] {
        for role in [None, Some(&reads)] {
            let child = at_home_as(&mut w, World::agent(&parent), role, Some(&folder));
            assert_eq!(w.store.find::<Thread>(child.as_str()).unwrap().unwrap().folder.as_deref(), Some(folder.as_str()), "the premise");
            let own = format!("~/.pill/node/threads/{child}");
            assert_eq!(tried(&mut w, &child, JobSandbox { upload: false, ..JobSandbox::default() }), "ran", "{folder}, {role:?}: none sent");
            let member = w.member();
            // Its pull landing in the thread's own folder is held no more
            // than one that brings nothing back.
            for sandbox in [JobSandbox::default(), pulls(None, Some(&own))] {
                if role.is_none() {
                    assert_eq!(tried(&mut w, &child, sandbox), "ran", "{folder}: none named");
                    continue;
                }
                let asks = w.store.all::<Ask>().unwrap().len();
                for by in [World::agent(&child), World::agent(&parent), member.clone()] {
                    match w.refused(by.clone(), in_sandbox(&child, sandbox.clone())) {
                        Rejected::Invalid { reason } => {
                            assert!(reason.contains("a thread that only reads sends") && reason.contains("nothing is sent from there") && reason.contains("`upload: false`"), "{folder}, {by:?}: {reason}");
                            assert!(!reason.contains(parent.as_str()) && !reason.contains("leave `sandbox.folder` out"), "names no path, nor the way it came: {reason}");
                        }
                        other => panic!("{folder}, {by:?}: {other:?}"),
                    }
                }
                assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "refused, never asked");
            }
            let asks = w.store.all::<Ask>().unwrap().len();
            for by in [World::agent(&child), World::agent(&parent), member] {
                for sandbox in [JobSandbox { folder: Some(folder.clone()), ..JobSandbox::default() }, pulls(Some(&folder), Some(&own))] {
                    let refused = w.refused(by.clone(), in_sandbox(&child, sandbox));
                    assert!(matches!(refused, Rejected::Invalid { .. }), "{folder}, {role:?}, {by:?}: {refused:?}");
                }
            }
            assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "refused, never asked");
            for named in [own.as_str(), "/srv/data/app"] {
                assert_eq!(tried(&mut w, &child, JobSandbox { folder: Some(named.into()), ..JobSandbox::default() }), "ran", "{folder}, {role:?}: {named} sent");
            }
        }
    }
    // Its own folder in Pill's state, itself or one in it, and none at all.
    for (id, inside) in [("thr_01JD0000000000000000000031", ""), ("thr_01JD0000000000000000000032", "/repo")] {
        let mut create = new_thread(None, "Own");
        create.id = Some(ThreadId::parse(id).unwrap());
        create.folder = Some(format!("~/.pill/node/threads/{id}{inside}"));
        let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
        assert_eq!(tried(&mut w, &t, JobSandbox::default()), "ran", "{id}{inside}");
    }
    assert_eq!(tried(&mut w, &parent, JobSandbox::default()), "ran", "no folder of its own given");
}

/// One started to edit the folder it was given itself (`worktree: false`) has
/// no worktree there, so its row does say where it runs: given another's own,
/// it is refused an unnamed folder to send or to land a pull in, as one that
/// only reads is, before anything is run or asked. Its own, named, is let
/// through, and so is any other folder it was given.
#[test]
fn one_that_edits_its_folder_itself_is_refused_an_unnamed_folder_of_anothers() {
    let mut w = World::new();
    boat(&mut w);
    let other = w.thread(None, "Other");
    let itself = |w: &mut World, folder: &str| -> ThreadId {
        let mut create = new_thread(None, "In place");
        create.folder = Some(folder.to_owned());
        create.worktree = Some(false);
        made(&w.ok(w.member(), Command::ThreadCreate(create)))
    };
    let back = JobSandbox { upload: false, ..pulls(None, None) };
    for folder in [format!("~/.pill/node/threads/{other}"), format!("/Users/ardud/.pill/node/threads/{other}/tree")] {
        let t = itself(&mut w, &folder);
        let said = tried_why(&mut w, &t, JobSandbox::default());
        assert!(said.contains("works in that folder itself") && said.contains("nothing is sent from there") && !said.contains(other.as_str()), "{said}");
        for sandbox in [back.clone(), pulls(None, None)] {
            assert_eq!(tried(&mut w, &t, sandbox), "refused", "{folder}");
        }
        let own = format!("~/.pill/node/threads/{t}");
        assert_eq!(tried(&mut w, &t, JobSandbox { upload: false, ..pulls(None, Some(&own)) }), "ran", "{folder}: its own, named");
    }
    let t = itself(&mut w, "/srv/data/app");
    for sandbox in [JobSandbox::default(), back] {
        assert_eq!(tried(&mut w, &t, sandbox), "ran", "a folder that is no thread's");
    }
}

/// The same where a machine said it keeps its threads' folders elsewhere: a
/// pull that names no folder, and a job that names none to send, are refused
/// only a thread that only reads, given another's there. Another's named is
/// refused to both, and their own never is.
#[test]
fn only_a_reader_is_refused_an_unnamed_folder_of_anothers_where_its_machine_keeps_them() {
    let mut w = World::new();
    boat(&mut w);
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
    let threads = "/var/lib/pill-hub/local-node/data/threads";
    let other = w.thread(None, "Other");
    let reads = w.role("Reader", |role| role.reads_only = true);
    // Each thread, whether it only reads, the folder it was given, and
    // whether that is another's.
    let mut children: Vec<(ThreadId, bool, String, bool)> = Vec::new();
    for (own, role) in [("thr_01JD0000000000000000000021", None), ("thr_01JD0000000000000000000022", Some(&reads))] {
        let cases = [
            (format!("{threads}/{own}/repo"), false),
            (format!("{threads}/{other}"), true),
            (format!("{threads}/{other}/tree"), true),
            (format!("/var/lib/pill-hub/local-node/data/thread\u{17F}/{other}/out"), true),
            (threads.to_owned(), true),
        ];
        for (i, (folder, anothers)) in cases.into_iter().enumerate() {
            let mut create = new_thread(None, "Stills");
            create.id = (i == 0).then(|| ThreadId::parse(own).unwrap());
            create.role = role.cloned();
            create.place = Some(place.clone());
            create.folder = Some(folder.clone());
            // A member names no role: the hub starts a thread in one, and
            // says where it comes from.
            let by = if role.is_some() {
                create.origin = Some(ThreadOrigin::Hub { why: "Dispatched".into(), hidden: false, scope: None });
                Actor::Hub
            } else {
                w.member()
            };
            children.push((made(&w.ok(by, Command::ThreadCreate(create))), role.is_some(), folder, anothers));
        }
    }
    let here = JobSandbox { upload: false, ..pulls(None, None) };
    for (t, only_reads, ..) in &children {
        assert_eq!(tried(&mut w, t, here.clone()), let_through(*only_reads), "nothing said yet");
    }
    w.hub(Command::HubNodeReported(NodeReported { node, os: "Linux".into(), sandbox: None, capacity: None, threads_dir: Some(threads.into()), home: None })).unwrap();
    for (t, only_reads, folder, anothers) in &children {
        let named = if *anothers { "refused" } else { let_through(*only_reads) };
        let unnamed = if *only_reads { named } else { "ran" };
        for sandbox in [here.clone(), pulls(None, None)] {
            assert_eq!(tried(&mut w, t, sandbox), unnamed, "{folder}, only reads: {only_reads}");
        }
        // One that brings nothing back runs, for one that only reads too.
        let sends_given = if *only_reads && *anothers { "refused" } else { "ran" };
        assert_eq!(tried(&mut w, t, JobSandbox::default()), sends_given, "{folder}, only reads: {only_reads}, nothing brought back");
        assert_eq!(tried(&mut w, t, JobSandbox { upload: false, ..JobSandbox::default() }), "ran", "{folder}, only reads: {only_reads}, nothing sent nor brought back");
        // Named, or sent whole, the folder it was given is no more its own.
        let sent = JobSandbox { folder: Some(folder.clone()), ..JobSandbox::default() };
        for sandbox in [JobSandbox { upload: false, ..pulls(None, Some(folder)) }, pulls(None, Some(folder)), pulls(Some(folder), None)] {
            assert_eq!(tried(&mut w, t, sandbox), named, "{folder}, only reads: {only_reads}, named");
        }
        assert_eq!(tried(&mut w, t, sent.clone()), if *anothers { "refused" } else { "ran" }, "{folder}, only reads: {only_reads}, named, nothing brought back");
        if *anothers {
            let said = tried_why(&mut w, t, sent);
            assert!(said.contains("nothing is sent from there") && said.contains("`sandbox.folder`") && said.contains("`upload: false`"), "{said}");
            assert!(!said.contains("works in)") && !said.contains(threads) && !said.contains(other.as_str()), "says what was named, and no path: {said}");
        }
    }
}

/// A project's own threads (its worker, its Hive) neither send nor pass on
/// another thread's folder where their machine said it keeps them, by any
/// name it goes, nor all of them at once; their own they do, and what
/// their line gave them there.
#[test]
fn a_projects_threads_never_send_or_pass_on_anothers_folder_where_their_machine_keeps_them() {
    let mut w = World::new();
    boat(&mut w);
    let (p, _, _) = project(&mut w, "Web");
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
    let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
    let other = w.thread(Some(&p), "Other");
    // Both on that machine: a discussion the member starts, with the
    // project's Hive, and the worker that Hive starts.
    let there = |title: &str| {
        let mut create = new_thread(Some(&p), title);
        create.place = Some(place.clone());
        create
    };
    let hive: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(there("Plan"))));
    let mut work = there("Build");
    work.role = Some(w.project_role(&p, ProjectRole::Workhorse));
    let worker: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(work)));
    let threads = "/private/var/lib/pill-hub/data/threads";
    let sends = |folder: &str| JobSandbox { folder: Some(folder.into()), ..JobSandbox::default() };
    let beside = [
        threads.to_owned(),
        format!("{threads}/{other}"),
        format!("{threads}/{other}/repo"),
        format!("/var/lib/pill-hub/data/threads/{other}"),
        format!("/System/Volumes/Data/private/var/lib/pill-hub/data/threads/{other}"),
        format!("/private/var/lib/pill-hub/data/Threads/{other}"),
    ];
    for t in [worker, hive] {
        let row = w.store.find::<Thread>(t.as_str()).unwrap().unwrap();
        assert!(row.project.is_some() && row.assistant.is_none(), "a project's own thread");
        let starts = |paths: &[String]| {
            let mut create = new_thread(Some(&p), "Child");
            create.paths = paths.to_vec();
            Command::ThreadCreate(create)
        };
        let _ = w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: "macOS 27".into(), sandbox: None, capacity: None, threads_dir: Some(threads.into()), home: None }));
        for folder in &beside {
            // Its machine would never pack it: refused, never asked.
            assert_eq!(tried(&mut w, &t, sends(folder)), "refused", "{folder}");
            match w.refused(World::agent(&t), starts(std::slice::from_ref(folder))) {
                Rejected::NotAllowed { reason } => assert!(reason.contains("only its own or a folder its line gave it is passed on"), "{folder}: {reason}"),
                other => panic!("{folder}: {other:?}"),
            }
        }
        let own = format!("{threads}/{t}");
        for folder in [own.clone(), format!("{own}/repo"), "/srv/data/app".into()] {
            assert_eq!(tried(&mut w, &t, sends(&folder)), "ran", "{folder}");
        }
        // Started with a folder in its starter's: given it, that alone.
        let given = format!("{own}/repo");
        let child: ThreadId = made(&w.ok(World::agent(&t), starts(std::slice::from_ref(&given))));
        assert_eq!(w.store.find::<Thread>(child.as_str()).unwrap().unwrap().paths, vec![given]);
        // A machine that no longer says holds none back by it.
        w.hub(Command::HubNodeReported(NodeReported { node: node.clone(), os: String::new(), sandbox: None, capacity: None, threads_dir: None, home: None })).unwrap();
        assert_eq!(w.store.find::<Node>(node.as_str()).unwrap().unwrap().threads_dir, None);
    }
}

/// The member is asked of a job's warm base, what it brings back and for
/// how long it keeps its sandbox, in words.
#[test]
fn a_jobs_ask_says_its_warm_base_what_it_brings_back_and_how_long_it_keeps_its_sandbox() {
    let mut w = World::new();
    boat(&mut w);
    // Asked, though kept for a bounded time: its approvals ask first.
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    let t = w.thread(None, "Build");
    let asked = JobSandbox { from: Some("rust-warm".into()), ttl_s: Some(5_400), keep: true, timeout_s: Some(90), folder: Some("/srv/app".into()), pull: Some(JobPull { paths: vec!["target/release/app".into(), "reports".into()], to: None }), ..JobSandbox::default() };
    let applied = w.ok(World::agent(&t), in_sandbox(&t, asked));
    let ask = match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("{other:?}"),
    };
    let after = match &ask.parts[0].spec {
        PartSpec::Change { after, .. } => after.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        after,
        "cargo test --locked\nRuns in a new boat.dev sandbox\nStarts from the warm base rust-warm\nSends /srv/app\nBrings back to /srv/app: \"target/release/app\", \"reports\"\nKeeps the sandbox afterwards, for up to 90 minutes from when it is made\nStops after 2 minutes"
    );
}

/// A job the member starts for `thread` that keeps a sandbox, which the
/// hub then says it made on `provider` as `sandbox`, and ends `state`
/// (a failure with exit code 1).
fn kept_on(w: &mut World, thread: &ThreadId, provider: &SandboxProviderId, sandbox: &str, state: JobState) -> JobId {
    let id = job_of(&w.ok(w.member(), in_sandbox(thread, kept_for(7_200))));
    w.hub(said(&id, JobState::Running, Some(provider), None, false)).unwrap();
    w.hub(said(&id, JobState::Running, None, Some(sandbox), false)).unwrap();
    let mut end = said(&id, state, None, None, false);
    if let Command::HubJobState(set) = &mut end {
        set.exit_code = Some(if state == JobState::Failed { 1 } else { 0 });
    }
    w.hub(end).unwrap();
    assert!(job(w, &id).keeps_sandbox(provider, sandbox));
    id
}

/// The job `by` starts for `thread`, which must run unasked: its row.
fn ran_job(w: &mut World, by: &ThreadId, thread: &ThreadId, sandbox: JobSandbox) -> Job {
    let applied = w.ok(World::agent(by), in_sandbox(thread, sandbox));
    assert_eq!(outcome(&applied), "ran");
    job(w, &job_of(&applied))
}

/// The ask a thread's job start raised.
fn raised_ask(applied: &Applied) -> Ask {
    match &applied.output {
        Output::Raised { ask } => (**ask).clone(),
        other => panic!("not asked: {other:?}"),
    }
}

/// What the member is asked of an ask's job, under its command.
fn asked_words(ask: &Ask) -> String {
    match &ask.parts[0].spec {
        PartSpec::Change { after, .. } => after.clone(),
        other => panic!("{other:?}"),
    }
}

/// The job kept in an ask's change.
fn asked_job(ask: &Ask) -> JobStart {
    match &ask.parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => match &**command {
            Command::JobStart(job) => job.clone(),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// The member's yes to an ask's job, then the hub's start of it as him.
fn member_approves(w: &mut World, ask: &Ask) -> Job {
    let applied = member_says_yes(w, ask).unwrap();
    job(w, &job_of(&applied))
}

/// The member's yes to `ask`, and how the job it starts came out.
fn member_says_yes(w: &mut World, ask: &Ask) -> Result<Applied, Rejected> {
    let member = w.member();
    w.ok(
        member.clone(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: ask.id.clone(), part: ask.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), member, Command::JobStart(asked_job(ask)));
    w.store.apply(&envelope, w.now)
}

/// A sandbox kept on a secondary heavy-job provider (an overflow) is run in
/// again unasked by its owner, the thread or its project's Hive, naming no
/// provider, though its job failed; the job is pinned to that provider.
#[test]
fn a_sandbox_kept_on_an_overflow_provider_is_run_in_again_unasked_and_pinned_there() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    let kept = kept_on(&mut w, &worker, &lab, "sb-overflow", JobState::Failed);
    assert_eq!((job(&w, &kept).state, job(&w, &kept).exit_code), (JobState::Failed, Some(1)));
    for by in [&worker, &hive] {
        let row = ran_job(&mut w, by, &worker, running("sb-overflow"));
        assert_eq!(row.sandbox.as_ref().and_then(|s| s.provider.clone()), Some(lab.clone()), "{by}");
    }
    let own = ran_job(&mut w, &hive, &hive, running("sb-overflow"));
    assert_eq!(own.sandbox.and_then(|s| s.provider), Some(lab));
}

/// A sandbox kept on a provider that takes no heavy jobs, listed first or
/// not, is found there all the same and the job pinned to it.
#[test]
fn a_sandbox_kept_on_a_provider_for_no_heavy_jobs_is_found_and_pinned_there() {
    for lab_first in [true, false] {
        let mut w = World::new();
        let lab = if lab_first {
            let lab = custom(&mut w, false);
            boat(&mut w);
            lab
        } else {
            boat(&mut w);
            custom(&mut w, false)
        };
        let (_, _, worker) = project(&mut w, "Web");
        kept_on(&mut w, &worker, &lab, "sb-light", JobState::Done);
        let row = ran_job(&mut w, &worker, &worker, running("sb-light"));
        assert_eq!(row.sandbox.and_then(|s| s.provider), Some(lab), "lab first: {lab_first}");
    }
}

/// One sandbox id the caller keeps on two providers is refused with no
/// provider named; naming one runs it there unasked.
#[test]
fn a_sandbox_kept_on_two_providers_must_name_its_provider() {
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    kept_on(&mut w, &worker, &boat_id, "sb-dup", JobState::Done);
    kept_on(&mut w, &worker, &lab, "sb-dup", JobState::Done);
    for by in [&worker, &hive] {
        let refused = w.send(World::agent(by), in_sandbox(&worker, running("sb-dup")));
        match refused {
            Err(Rejected::Conflict { reason, .. }) => assert!(reason.contains("kept on 2 providers"), "{reason}"),
            other => panic!("{by}: {other:?}"),
        }
    }
    let row = ran_job(&mut w, &worker, &worker, JobSandbox { provider: Some(lab.clone()), ..running("sb-dup") });
    assert_eq!(row.sandbox.and_then(|s| s.provider), Some(lab));
}

/// Another project's sandbox is never resolved for a caller: its job is
/// asked and its ask names no provider of theirs. Ids that collide across
/// projects resolve to the caller's own; a wrong provider named, or one
/// destroyed, is asked.
#[test]
fn a_kept_sandbox_resolves_within_its_owners_compartment_alone() {
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let lab = custom(&mut w, false);
    let (_, hive_a, worker_a) = project(&mut w, "Web");
    let (_, hive_b, worker_b) = project(&mut w, "Ops");
    kept_on(&mut w, &worker_a, &lab, "sb-overflow", JobState::Done);
    for by in [&worker_b, &hive_b] {
        let applied = w.ok(World::agent(by), in_sandbox(by, running("sb-overflow")));
        let words = asked_words(&raised_ask(&applied));
        assert!(words.contains("Runs in the boat.dev sandbox sb-overflow, already running") && !words.contains("Lab"), "{by}: {words}");
    }
    // The same id kept by each project, on another provider each.
    kept_on(&mut w, &worker_a, &boat_id, "sb-same", JobState::Done);
    kept_on(&mut w, &worker_b, &lab, "sb-same", JobState::Done);
    let a = ran_job(&mut w, &worker_a, &worker_a, running("sb-same"));
    assert_eq!(a.sandbox.and_then(|s| s.provider), Some(boat_id.clone()));
    let b = ran_job(&mut w, &hive_b, &worker_b, running("sb-same"));
    assert_eq!(b.sandbox.and_then(|s| s.provider), Some(lab.clone()));
    // Named on the wrong provider: asked.
    assert_eq!(outcome(&w.ok(World::agent(&worker_a), in_sandbox(&worker_a, JobSandbox { provider: Some(boat_id), ..running("sb-overflow") }))), "asked");
    assert_eq!(outcome(&w.ok(World::agent(&hive_a), in_sandbox(&worker_a, running("sb-overflow")))), "ran");
    // Destroyed: its owner is refused, saying so, never asked; another
    // project's thread is asked, never pinned, and told nothing of it.
    let kept = w.store.kept_sandbox_jobs("sb-overflow").unwrap().remove(0).id;
    w.hub(said(&kept, JobState::Done, None, None, true)).unwrap();
    let why = tried_why(&mut w, &worker_a, running("sb-overflow"));
    assert!(why.starts_with("refused:") && why.contains("already destroyed"), "{why}");
    let applied = w.ok(World::agent(&worker_b), in_sandbox(&worker_b, running("sb-overflow")));
    let ask = raised_ask(&applied);
    assert!(!asked_words(&ask).contains("Lab") && !asked_words(&ask).contains("destroyed"));
    assert_eq!(member_approves(&mut w, &ask).sandbox.and_then(|s| s.provider), None, "the yes to it is never pinned");
}

/// #39173: a sandbox its owner's job kept and Pill saw destroyed (by a hub
/// restart, its time to live, or a member) is refused to that owner (the
/// thread, or its project's Hive) and to the member saying it is gone,
/// rather than raised as an ask for a sandbox no one can run in. Another
/// project's thread learns nothing of it, refused or asked alike as for any
/// sandbox no job of its kept: no existence oracle across projects. A
/// provider named that it was never kept on is no refusal either.
#[test]
fn a_destroyed_kept_sandbox_is_refused_to_its_owner_and_never_told_to_another_project() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, worker) = project(&mut w, "Web");
    let (_, stranger_hive, stranger) = project(&mut w, "Ops");
    let keeper = keeps(&mut w, &hive, &worker, &on, "sb-gone");
    let lab = custom(&mut w, false);
    assert_eq!(tried_why(&mut w, &worker, running("sb-gone")), "ran", "the premise: kept live, run in unasked");
    w.hub(said(&keeper, JobState::Done, None, None, true)).unwrap();
    let gone = "refused: the sandbox `sb-gone` was already destroyed: run the job in a new sandbox";
    for by in [&worker, &hive] {
        assert_eq!(tried_why(&mut w, by, running("sb-gone")), gone, "{by}");
        assert_eq!(tried_why(&mut w, by, JobSandbox { provider: Some(on.clone()), ..running("sb-gone") }), gone, "{by}: named on its provider");
        assert_eq!(tried_why(&mut w, by, JobSandbox { provider: Some(lab.clone()), ..running("sb-gone") }), "asked", "{by}: never kept on that provider");
    }
    // The member's own word sees every keeper.
    let n = w.store.all::<Job>().unwrap().len();
    match w.store.apply(&Envelope::new(format!("member-{n}"), w.member(), in_sandbox(&worker, running("sb-gone"))), w.now) {
        Err(Rejected::Conflict { reason }) => assert!(reason.contains("already destroyed"), "{reason}"),
        other => panic!("not refused: {other:?}"),
    }
    // Another project's threads: as for any sandbox none of theirs kept.
    let nobodys = (tried_why(&mut w, &stranger, running("sb-nobodys")), tried_why(&mut w, &stranger_hive, running("sb-nobodys")));
    assert_eq!((tried_why(&mut w, &stranger, running("sb-gone")), tried_why(&mut w, &stranger_hive, running("sb-gone"))), nobodys);
    assert_eq!(nobodys, ("asked".to_owned(), "asked".to_owned()));
    // No job was made for any refusal.
    assert_eq!(w.store.all::<Job>().unwrap().iter().filter(|j| j.sandbox.as_ref().and_then(|s| s.sandbox.as_deref()) == Some("sb-gone") && j.thread == worker).count(), 1, "only the run before it was destroyed");
}

/// A kept sandbox the hub is destroying (`hub.sandbox_destroying`, marked
/// before its provider is asked) refuses a job in it to its owner (the
/// thread, or its project's Hive) and to the member, saying so. Another
/// project's thread learns nothing of it: its job is asked, as for any
/// sandbox no job of its kept (no existence oracle across projects). The
/// member's yes to such an ask weighs every keeper, so it is refused while
/// the mark holds, and runs once the mark is cleared.
#[test]
fn a_kept_sandbox_being_destroyed_is_refused_to_its_owner_and_never_told_to_another_project() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, worker) = project(&mut w, "Web");
    let (_, stranger_hive, stranger) = project(&mut w, "Ops");
    let keeper = keeps(&mut w, &hive, &worker, &on, "sb-going");
    let theirs = raised_ask(&w.ok(World::agent(&stranger), in_sandbox(&stranger, running("sb-going"))));
    let mark = |destroying: bool| Command::HubSandboxDestroying(SandboxDestroying { job: keeper.clone(), destroying });
    assert_eq!(w.hub(mark(true)).unwrap().output, Output::Done);
    let marked = "refused: the sandbox `sb-going` is being destroyed (`sandbox_destroy`): run the job in a new sandbox";
    for by in [&worker, &hive] {
        assert_eq!(tried_why(&mut w, by, running("sb-going")), marked, "{by}");
        assert_eq!(tried_why(&mut w, by, JobSandbox { provider: Some(on.clone()), ..running("sb-going") }), marked, "{by}: named on its provider");
    }
    // The member's own word sees every keeper.
    let n = w.store.all::<Job>().unwrap().len();
    match w.store.apply(&Envelope::new(format!("member-{n}"), w.member(), in_sandbox(&worker, running("sb-going"))), w.now) {
        Err(Rejected::Conflict { reason }) => assert!(reason.contains("is being destroyed"), "{reason}"),
        other => panic!("not refused: {other:?}"),
    }
    // Another project's threads: as for any sandbox none of theirs kept.
    let nobodys = (tried_why(&mut w, &stranger, running("sb-nobodys")), tried_why(&mut w, &stranger_hive, running("sb-nobodys")));
    assert_eq!((tried_why(&mut w, &stranger, running("sb-going")), tried_why(&mut w, &stranger_hive, running("sb-going"))), nobodys);
    assert_eq!(nobodys, ("asked".to_owned(), "asked".to_owned()));
    // The member's yes to that ask: refused while the mark holds.
    let member = w.member();
    w.ok(
        member.clone(),
        Command::AskAnswer(AskAnswer { retention_sources: Default::default(), note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask: theirs.id.clone(), part: theirs.parts[0].id.clone(), value: AnswerValue::Yes, through: "the app".into(), note: String::new(), expect_rev: None }),
    );
    let yes = Envelope::new(format!("setting-approved:{}:{}", theirs.id, theirs.parts[0].id), member, Command::JobStart(asked_job(&theirs)));
    match w.store.apply(&yes, w.now) {
        Err(Rejected::Conflict { reason }) => assert!(reason.contains("`sb-going` is being destroyed"), "{reason}"),
        other => panic!("a yes is never run in a sandbox being destroyed: {other:?}"),
    }
    // Cleared (its provider refused): its owner runs in it again.
    assert_eq!(w.hub(mark(false)).unwrap().output, Output::Done);
    assert_eq!(tried_why(&mut w, &worker, running("sb-going")), "ran");
}

/// An owner's ask of a job in its kept sandbox names the provider it is
/// kept on, and the member's yes runs it there; the member's own job
/// naming it is pinned there too. Another project's ask, said yes to, runs
/// where its ask said, never resolved to a provider it was not shown.
#[test]
fn an_ask_of_a_kept_sandbox_names_its_provider_and_the_yes_runs_it_there() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, false);
    let (_, _, worker) = project(&mut w, "Web");
    let (_, _, stranger) = project(&mut w, "Ops");
    kept_on(&mut w, &worker, &lab, "sb-overflow", JobState::Done);
    let pulled = JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: Some("/srv/out".into()) }), ..running("sb-overflow") };
    let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, pulled.clone())));
    let words = asked_words(&ask);
    assert!(words.contains("Runs in the Lab sandbox sb-overflow, already running"), "{words}");
    assert_eq!(asked_job(&ask).sandbox.and_then(|s| s.provider), None, "the ask keeps the job as asked");
    let row = member_approves(&mut w, &ask);
    assert_eq!(row.sandbox.and_then(|s| s.provider), Some(lab.clone()), "the yes runs it where the ask said");
    // Another project's thread, said yes to: as its ask said.
    let theirs = raised_ask(&w.ok(World::agent(&stranger), in_sandbox(&stranger, pulled)));
    assert!(!asked_words(&theirs).contains("Lab"));
    assert_eq!(member_approves(&mut w, &theirs).sandbox.and_then(|s| s.provider), None);
    // The member's own job: pinned where it is kept.
    let applied = w.ok(w.member(), in_sandbox(&worker, running("sb-overflow")));
    let mine = job(&w, &job_of(&applied));
    assert_eq!(mine.sandbox.and_then(|s| s.provider), Some(lab));
}

/// The asker's kept sandbox destroyed between its ask and the member's
/// yes: the yes runs unpinned (fail closed), never on the provider it was
/// kept on.
#[test]
fn a_yes_after_the_askers_kept_sandbox_is_destroyed_runs_unpinned() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, false);
    let (_, _, worker) = project(&mut w, "Web");
    let kept = kept_on(&mut w, &worker, &lab, "sb-overflow", JobState::Done);
    let pulled = JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: Some("/srv/out".into()) }), ..running("sb-overflow") };
    let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, pulled)));
    assert!(asked_words(&ask).contains("Runs in the Lab sandbox sb-overflow"), "the premise: asked there");
    w.hub(said(&kept, JobState::Done, None, None, true)).unwrap();
    assert_eq!(member_approves(&mut w, &ask).sandbox.and_then(|s| s.provider), None);
}

/// With several providers taking heavy jobs, a running sandbox no job the
/// caller sees kept, named with no provider, is on none of them for sure:
/// refused naming each in reach, never asked of the member as if it were on
/// the first. Another project's kept one is refused word for word as one
/// nobody kept. One the caller's own job kept is still found where it is;
/// naming a provider asks for that one.
#[test]
fn a_running_sandbox_nobody_kept_names_its_provider_where_several_take_heavy_jobs() {
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    let (_, stranger_hive, stranger) = project(&mut w, "Ops");
    let kept = kept_on(&mut w, &worker, &lab, "sb-overflow", JobState::Done);
    let which = format!("refused: several heavy-job sandbox providers have Linux sandboxes: name the sandbox's `provider` (boat.dev (`{boat_id}`), Lab (`{lab}`))");
    for by in [&worker, &hive, &stranger, &stranger_hive] {
        assert_eq!(tried_why(&mut w, by, running("bx-unkept")), which, "{by}");
    }
    for by in [&stranger, &stranger_hive] {
        assert_eq!(tried_why(&mut w, by, running("sb-overflow")), which, "{by}: as one nobody kept");
    }
    assert!(w.store.all::<Ask>().unwrap().is_empty(), "nothing is asked of the member");
    // Its owner's is found with no provider named.
    let row = ran_job(&mut w, &worker, &worker, running("sb-overflow"));
    assert_eq!(row.sandbox.and_then(|s| s.provider), Some(lab.clone()));
    // Named: asked for that one, and the yes runs it there.
    let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox { provider: Some(boat_id.clone()), ..running("bx-unkept") })));
    assert!(asked_words(&ask).contains("Runs in the boat.dev sandbox bx-unkept, already running"), "{}", asked_words(&ask));
    assert_eq!(member_approves(&mut w, &ask).sandbox.and_then(|s| s.provider), Some(boat_id));
    // Asked while it was kept, destroyed before the yes: the yes starts
    // nothing, and says it is gone, not to name its provider.
    let pulled = JobSandbox { pull: Some(JobPull { paths: vec!["out".into()], to: Some("/srv/out".into()) }), ..running("sb-overflow") };
    let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, pulled)));
    w.hub(said(&kept, JobState::Done, None, None, true)).unwrap();
    match member_says_yes(&mut w, &ask) {
        Err(Rejected::Conflict { reason }) => assert_eq!(reason, "the sandbox `sb-overflow` was already destroyed: run the job in a new sandbox"),
        other => panic!("not refused: {other:?}"),
    }
}

/// With several providers taking heavy jobs, a kept sandbox past its time to
/// live, named with no provider, is refused its owner for that time, never
/// told to name the provider of a sandbox that is gone; so is the member's
/// yes to a job asked while it was there. Another project's thread gets the
/// very words of an id nobody kept.
#[test]
fn a_kept_sandbox_past_its_time_to_live_is_refused_for_it_where_several_take_heavy_jobs() {
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    let (_, stranger_hive, stranger) = project(&mut w, "Ops");
    let keeper = kept_on(&mut w, &worker, &boat_id, "sb-ttl", JobState::Done);
    let lapsed = "the sandbox `sb-ttl` reached the time to live its job kept it for, and its provider ended it: run the job in a new sandbox";
    let which = format!("several heavy-job sandbox providers have Linux sandboxes: name the sandbox's `provider` (boat.dev (`{boat_id}`), Lab (`{lab}`))");
    // Asked while it is there, answered once it is not.
    let out = Some(JobPull { paths: vec!["out".into()], to: Some("/srv/out".into()) });
    let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, JobSandbox { pull: out, ..running("sb-ttl") })));
    w.now = job(&w, &keeper).sandbox_expires_at().expect("kept for a bounded time");
    let asks = w.store.all::<Ask>().unwrap().len();
    for by in [&worker, &hive] {
        assert_eq!(tried_why(&mut w, by, running("sb-ttl")), format!("refused: {lapsed}"), "{by}");
    }
    let named = JobSandbox { provider: Some(boat_id.clone()), ..running("sb-ttl") };
    assert_eq!(tried_why(&mut w, &worker, named), format!("refused: {lapsed}"), "its provider named: the same");
    for by in [&stranger, &stranger_hive] {
        assert_eq!(tried_why(&mut w, by, running("sb-ttl")), format!("refused: {which}"), "{by}: as one nobody kept");
        assert_eq!(tried_why(&mut w, by, running("sb-nobody")), format!("refused: {which}"), "{by}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing is asked of the member");
    match member_says_yes(&mut w, &ask) {
        Err(Rejected::Conflict { reason }) => assert_eq!(reason, lapsed),
        other => panic!("not refused: {other:?}"),
    }
}

/// The ask of a sandbox kept for a bounded time says, on the line of what
/// becomes of it, which providers it may run on are not known to destroy it
/// when that time runs out (why it is asked at all), and which give no
/// previews; where every one does both, it reads as it always did.
#[test]
fn a_kept_sandboxs_ask_names_the_providers_that_may_not_end_it_or_preview_it() {
    const SIX_HOURS: &str = "Keeps the sandbox afterwards, for up to 6 hours from when it is made";
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let asked = |w: &mut World, sandbox: JobSandbox| {
        let words = asked_words(&raised_ask(&w.ok(World::agent(&hive), in_sandbox(&hive, sandbox))));
        words.lines().find(|line| line.starts_with("Keeps the sandbox")).unwrap_or_else(|| panic!("{words}")).to_owned()
    };
    let on = |provider: &SandboxProviderId| JobSandbox { provider: Some(provider.clone()), ..kept_for(21_600) };
    // boat.dev alone ends it: unasked.
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, kept_for(21_600)))), "ran");
    // A custom plugin and one that only stops its own among those it may
    // move to: asked, naming both, and never boat.dev.
    let lab = custom(&mut w, true);
    w.ok(w.member(), Command::SandboxProviderAdd(SandboxProviderAdd { kind: SandboxKind::Integrated, plugin: "daytona.io".into(), name: Some("Daytona".into()), credential: Some("daytona-api-key".into()), fields: None, key: None, setup_url: None, tier: None, use_for_heavy_jobs: true, capabilities: None }));
    let daytona = provider_named(&w, "Daytona");
    let previews = |w: &World, id: &SandboxProviderId| w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().sandbox_providers.iter().find(|p| &p.id == id).unwrap().supports_threads();
    assert!(previews(&w, &boat_id) && previews(&w, &daytona) && !previews(&w, &lab), "the premise");
    assert_eq!(asked(&mut w, kept_for(21_600)), format!("{SIX_HOURS}. Not known to destroy it then: Lab, Daytona. No previews on: Lab"));
    assert_eq!(asked(&mut w, on(&daytona)), format!("{SIX_HOURS}. Not known to destroy it then: Daytona"));
    // Pinned to the one that ends it: unasked again, whoever else is there.
    assert_eq!(outcome(&w.ok(World::agent(&hive), in_sandbox(&hive, on(&boat_id)))), "ran");
    // With no time to live there is none to miss: its previews alone.
    let unbounded = JobSandbox { ttl_s: None, ..on(&lab) };
    assert_eq!(asked(&mut w, unbounded), "Keeps the sandbox afterwards: it runs until it is destroyed, unless its provider ends it. No previews on: Lab");
    // One out of the work's reach is never named.
    let elsewhere = w.project("Elsewhere");
    only_for(&mut w, &lab, &elsewhere);
    assert_eq!(asked(&mut w, kept_for(21_600)), format!("{SIX_HOURS}. Not known to destroy it then: Daytona"));
}

/// The member's own message, taken by a turn of `thread`: what it does
/// next acts on his direct word (`Ctx::directed`).
fn his_turn(w: &mut World, thread: &ThreadId) {
    let member = w.member();
    w.ok(member, Command::ThreadSend(ThreadText { thread: thread.clone(), text: "Pull the build back".into(), mentions: Vec::new(), execution_target: None, draft: None }));
    w.ok(Actor::Hub, Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: true, move_up_only_if_queued: false }));
    let row = w.store.find::<Thread>(thread.as_str()).unwrap().unwrap();
    assert_eq!(row.state, ThreadState::Running, "the turn runs");
    if let Some(head) = row.queued.first().map(|m| m.id.clone()) {
        w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: head })).unwrap();
    }
}

/// A thread on the member's direct word, whose job would be asked else (it
/// is for a helper it started), starts it at once as him:
/// resolved as that thread, its own kept sandbox pinned to the provider it
/// is on; another compartment's never seen, so one id both keep resolves
/// to its own, and one only another keeps is asked, naming no provider of
/// theirs.
#[test]
fn a_job_on_the_members_direct_word_resolves_as_the_thread_it_acts_for() {
    let mut w = World::new();
    let boat_id = boat(&mut w);
    let lab = custom(&mut w, false);
    let (_, _, worker_a) = project(&mut w, "Web");
    let (_, _, worker_b) = project(&mut w, "Ops");
    kept_on(&mut w, &worker_a, &lab, "sb-overflow", JobState::Done);
    kept_on(&mut w, &worker_a, &lab, "sb-same", JobState::Done);
    kept_on(&mut w, &worker_b, &boat_id, "sb-same", JobState::Done);
    let helper = |w: &mut World, of: &ThreadId| -> ThreadId {
        let project = w.store.find::<Thread>(of.as_str()).unwrap().unwrap().project;
        made(&w.ok(World::agent(of), Command::ThreadCreate(new_thread(project.as_ref(), "Look there"))))
    };
    let (helper_a, helper_b) = (helper(&mut w, &worker_a), helper(&mut w, &worker_b));
    for (worker, helper, id) in [(&worker_a, &helper_a, "sb-overflow"), (&worker_b, &helper_b, "sb-same")] {
        assert_eq!(outcome(&w.ok(World::agent(worker), in_sandbox(helper, running(id)))), "asked", "the premise: asked on no word of his");
    }
    his_turn(&mut w, &worker_a);
    his_turn(&mut w, &worker_b);
    let own = ran_job(&mut w, &worker_a, &helper_a, running("sb-overflow"));
    assert!(own.directed_by.is_some(), "the premise: on his direct word");
    assert_eq!(own.sandbox.and_then(|s| s.provider), Some(lab.clone()));
    // An id both keep: each its own, never ambiguous as the member's own
    // word would find it.
    let a = ran_job(&mut w, &worker_a, &helper_a, running("sb-same"));
    assert_eq!(a.sandbox.and_then(|s| s.provider), Some(lab));
    let b = ran_job(&mut w, &worker_b, &helper_b, running("sb-same"));
    assert!(b.directed_by.is_some());
    assert_eq!(b.sandbox.and_then(|s| s.provider), Some(boat_id));
    // Another compartment's alone: asked, naming no provider of theirs.
    let ask = raised_ask(&w.ok(World::agent(&worker_b), in_sandbox(&helper_b, running("sb-overflow"))));
    assert!(!asked_words(&ask).contains("Lab"), "{}", asked_words(&ask));
}

/// How a thread's job start came out, a refusal's words too: `ran`,
/// `asked`, or `refused: <why>`.
fn tried_why(w: &mut World, by: &ThreadId, sandbox: JobSandbox) -> String {
    let n = w.store.all::<Job>().unwrap().len() + w.store.all::<Ask>().unwrap().len();
    match w.store.apply(&Envelope::new(format!("try-why-{n}-{by}-{sandbox:?}"), World::agent(by), in_sandbox(by, sandbox)), w.now) {
        Ok(applied) => outcome(&applied).to_owned(),
        Err(Rejected::Invalid { reason } | Rejected::Conflict { reason }) => format!("refused: {reason}"),
        Err(other) => panic!("{other:?}"),
    }
}

/// TEAR-W12-FU1 (P2-1, pinned by `sandbox-kept`'s strict token): a sandbox
/// a job kept for a bounded time is its provider's to end when that time
/// runs out, whatever the record was told, so once it has, no job of its
/// owner's runs in it unasked, nor at all: it is refused, saying so. It is
/// still found (to destroy, harmlessly), and still reads kept, not
/// destroyed.
#[test]
fn a_kept_sandbox_past_its_time_to_live_is_neither_owned_nor_run_in() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let keeper = keeps(&mut w, &hive, &hive, &on, "sb-ttl");
    // Kept for 7200 s from its start: the provider ends it then.
    let expires = job(&w, &keeper).started.unwrap() + 7_200_000;
    assert_eq!(tried_why(&mut w, &hive, running("sb-ttl")), "ran", "within its time to live");
    w.now = expires;
    assert!(job(&w, &keeper).keeps_sandbox(&on, "sb-ttl"), "the record was told nothing");
    let why = tried_why(&mut w, &hive, running("sb-ttl"));
    assert!(why.starts_with("refused:") && why.contains("time to live") && why.contains("ended it"), "{why}");
    let why = tried_why(&mut w, &hive, JobSandbox { provider: Some(on.clone()), ..running("sb-ttl") });
    assert!(why.starts_with("refused:"), "named on its provider too: {why}");
    assert_eq!(w.store.kept_sandbox_jobs("sb-ttl").unwrap().len(), 1, "still found, to destroy");
    assert!(!job(&w, &keeper).sandbox_destroyed);
}

/// TEAR-W12-FU1 (`reuse-outlived-ttl`, #32658): a job in a sandbox a job
/// kept for a bounded time needs its time out, and the time to bring files
/// back, within what is left of that time to live: else it is refused
/// (never run to be cut short by the provider, its work lost), saying what
/// is left and what to do. One that fits runs unasked as before.
#[test]
fn a_job_in_a_kept_sandbox_never_outlives_its_time_to_live() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let keeper = keeps(&mut w, &hive, &hive, &on, "sb-left");
    let started = job(&w, &keeper).started.unwrap();
    // 3200 s left: the default hour does not fit.
    w.now = started + 4_000_000;
    let why = tried_why(&mut w, &hive, running("sb-left"));
    assert!(why.starts_with("refused:") && why.contains("3200s") && why.contains("3600s") && why.contains("timeout_s"), "{why}");
    // Half an hour fits; with files to bring back (900 s more) it still does.
    assert_eq!(tried_why(&mut w, &hive, JobSandbox { timeout_s: Some(1_800), ..running("sb-left") }), "ran");
    let pull = Some(JobPull { paths: vec!["out".into()], to: None });
    assert_eq!(tried_why(&mut w, &hive, JobSandbox { timeout_s: Some(1_800), pull: pull.clone(), ..running("sb-left") }), "ran");
    // 2400 s and the pull's 900 s: past what is left.
    let why = tried_why(&mut w, &hive, JobSandbox { timeout_s: Some(2_400), pull, ..running("sb-left") });
    assert!(why.starts_with("refused:") && why.contains("bring files back"), "{why}");
}

/// TEAR-W12-FU1 (Review 1 P2-1a): the time left of a kept sandbox is its
/// owner's business alone. A thread of another project naming it, short of
/// time or past it, is never refused for it (nothing of the sandbox, nor of
/// its time, is told to it): its job is asked of the member, as before.
#[test]
fn a_kept_sandboxs_time_left_is_never_told_to_another_projects_thread() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let (_, stranger, _) = project(&mut w, "Ops");
    let keeper = keeps(&mut w, &hive, &hive, &on, "sb-wall");
    let expires = job(&w, &keeper).started.unwrap() + 7_200_000;
    // 1000 s left: short of the default hour.
    w.now = expires - 1_000_000;
    assert!(tried_why(&mut w, &hive, running("sb-wall")).starts_with("refused:"), "its owner is told");
    assert_eq!(tried_why(&mut w, &stranger, running("sb-wall")), "asked");
    assert_eq!(tried_why(&mut w, &stranger, JobSandbox { provider: Some(on.clone()), ..running("sb-wall") }), "asked");
    // Past it: the same.
    w.now = expires;
    assert!(tried_why(&mut w, &hive, running("sb-wall")).contains("ended it"));
    assert_eq!(tried_why(&mut w, &stranger, running("sb-wall")), "asked");
}

/// TEAR-W12-FU1 (Review 1 P2-1b): one sandbox name kept on two providers is
/// two sandboxes: a job is held to the time left of the one on the provider
/// it runs on (named, or resolved), never another's.
#[test]
fn only_the_kept_sandbox_on_the_provider_a_job_runs_on_bounds_it() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let short = keeps(&mut w, &hive, &hive, &on, "sb-two");
    // Lab added once that keeper ran on boat.dev alone (a keeper that may
    // fail over to a provider setting no time to live is asked).
    let lab = custom(&mut w, true);
    // The same name kept on Lab for eight hours, by the member for the
    // same thread.
    let long = job_of(&w.ok(w.member(), in_sandbox(&hive, JobSandbox { provider: Some(lab.clone()), ..kept_for(28_800) })));
    w.hub(said(&long, JobState::Running, Some(&lab), Some("sb-two"), false)).unwrap();
    assert!(job(&w, &long).keeps_sandbox(&lab, "sb-two"));
    // 1000 s left on boat.dev: the default hour does not fit there, and
    // fits on Lab, whatever the other keeper has left.
    let expires = job(&w, &short).started.unwrap() + 7_200_000;
    w.now = expires - 1_000_000;
    let why = tried_why(&mut w, &hive, JobSandbox { provider: Some(on.clone()), ..running("sb-two") });
    assert!(why.starts_with("refused:") && why.contains("1000s"), "{why}");
    let why = tried_why(&mut w, &hive, JobSandbox { provider: Some(lab.clone()), ..running("sb-two") });
    assert!(!why.starts_with("refused:"), "hours left on Lab: {why}");
    // Past it on boat.dev: named with no provider, it resolves to Lab
    // alone, and runs there.
    w.now = expires;
    assert!(tried_why(&mut w, &hive, JobSandbox { provider: Some(on.clone()), ..running("sb-two") }).contains("ended it"));
    assert_eq!(tried_why(&mut w, &hive, running("sb-two")), "ran");
}

/// TEAR-W12-FU1 (Review 1 m2): in a kept sandbox's last second its time is
/// said to be less than a second, never ended; once it has run out, ended.
#[test]
fn a_kept_sandboxs_last_second_is_said_as_such() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, hive, _) = project(&mut w, "Web");
    let keeper = keeps(&mut w, &hive, &hive, &on, "sb-last");
    let expires = job(&w, &keeper).started.unwrap() + 7_200_000;
    w.now = expires - 500;
    let kept = job(&w, &keeper);
    assert!(!kept.sandbox_lapsed(w.now) && kept.sandbox_remaining_ms(w.now) == Some(500) && kept.sandbox_remaining_ttl_s(w.now) == Some(0));
    let why = tried_why(&mut w, &hive, JobSandbox { timeout_s: Some(1), ..running("sb-last") });
    assert!(why.contains("less than 1s of its time to live left") && !why.contains("ended it"), "{why}");
    w.now = expires;
    assert!(job(&w, &keeper).sandbox_lapsed(w.now));
    let why = tried_why(&mut w, &hive, JobSandbox { timeout_s: Some(1), ..running("sb-last") });
    assert!(why.contains("ended it"), "{why}");
}

/// M10 (`itm_01MA78R1YXJGKCX5Q0598CSM15`): who owns a kept sandbox, and
/// which provider it is on, is read from the job that kept it alone, so
/// the record never lets go of that job while the sandbox is still there
/// (`job::RETIRED`), however many newer jobs its thread runs past the
/// newest it keeps (`JOBS_RETAINED`): its owner and its project's Hive
/// still run in it unasked, pinned to its provider. Once its time to live
/// ran out, or it is destroyed, it goes as any ended job does.
#[test]
fn a_kept_sandboxs_job_is_never_let_go_of_while_the_sandbox_is_there() {
    let mut w = World::new();
    boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, hive, worker) = project(&mut w, "Web");
    let ttl_keeper = kept_on(&mut w, &worker, &lab, "sb-long", JobState::Done);
    w.pass(1);
    let destroyed_keeper = kept_on(&mut w, &worker, &lab, "sb-gone", JobState::Done);
    w.pass(1);
    let done = |w: &mut World| {
        let id = job_of(&w.ok(w.member(), in_sandbox(&worker, JobSandbox::default())));
        w.hub(said(&id, JobState::Running, Some(&lab), None, false)).unwrap();
        w.hub(said(&id, JobState::Done, None, None, false)).unwrap();
        id
    };
    let plain = done(&mut w);
    w.hub(said(&destroyed_keeper, JobState::Done, None, None, true)).unwrap();
    // The thread runs well past the newest the record keeps of it: the
    // oldest eight are past it, and all but the one keeping its sandbox go.
    for _ in 0..(pill_record::JOBS_RETAINED + 5) {
        w.pass(1);
        done(&mut w);
    }
    let (retired, _) = w.store.retire_jobs_and_runs(w.now, 1_000).unwrap();
    assert_eq!(retired, 7, "the oldest ended jobs go");
    assert!(w.store.find::<Job>(plain.as_str()).unwrap().is_none(), "a job that keeps nothing goes");
    assert!(w.store.find::<Job>(destroyed_keeper.as_str()).unwrap().is_none(), "one whose sandbox is destroyed goes");
    assert!(job(&w, &ttl_keeper).keeps_sandbox(&lab, "sb-long"), "the one still keeping its sandbox stays");
    assert_eq!(w.store.kept_sandbox_jobs("sb-long").unwrap().len(), 1);
    for by in [&worker, &hive] {
        let row = ran_job(&mut w, by, &worker, running("sb-long"));
        assert_eq!(row.sandbox.and_then(|s| s.provider), Some(lab.clone()), "{by}: still owned, pinned where it is kept");
    }
    // Nothing more goes until its time to live runs out; then it does.
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 2, "only the two jobs just run push older ones out");
    assert!(w.store.find::<Job>(ttl_keeper.as_str()).unwrap().is_some());
    w.now = job(&w, &ttl_keeper).started.unwrap() + 7_200_000 - 1;
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 0, "its last millisecond: still there");
    w.now += 1;
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 1, "its time to live ran out");
    assert!(w.store.find::<Job>(ttl_keeper.as_str()).unwrap().is_none());
    assert!(w.store.kept_sandbox_jobs("sb-long").unwrap().is_empty());
}

/// N3 (#42033): a sandbox kept with no time to live (`ttl_s: None`, the
/// member's own keep) never runs out, so the job that kept it stays
/// however many newer jobs its thread runs past the newest the record
/// keeps (`JOBS_RETAINED`) and however long after, until the hub says the
/// sandbox is destroyed; then it goes as any ended job does.
#[test]
fn a_sandbox_kept_with_no_time_to_live_keeps_its_job_until_destroyed() {
    let mut w = World::new();
    let on = boat(&mut w);
    let (_, _, worker) = project(&mut w, "Web");
    let keeper = job_of(&w.ok(w.member(), in_sandbox(&worker, JobSandbox { keep: true, ttl_s: None, ..JobSandbox::default() })));
    w.hub(said(&keeper, JobState::Running, Some(&on), None, false)).unwrap();
    w.hub(said(&keeper, JobState::Running, None, Some("sb-forever"), false)).unwrap();
    w.hub(said(&keeper, JobState::Done, None, None, false)).unwrap();
    assert!(job(&w, &keeper).sandbox.as_ref().is_some_and(|s| s.keep && s.ttl_s.is_none()), "the premise");
    assert!(job(&w, &keeper).keeps_sandbox(&on, "sb-forever"));
    for _ in 0..(pill_record::JOBS_RETAINED + 3) {
        w.pass(1);
        let id = job_of(&w.ok(w.member(), in_sandbox(&worker, JobSandbox::default())));
        w.hub(said(&id, JobState::Running, Some(&on), None, false)).unwrap();
        w.hub(said(&id, JobState::Done, None, None, false)).unwrap();
    }
    // A month on: no time to live to run out.
    w.pass(30 * 24 * 3_600_000);
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 3, "only the oldest plain jobs go");
    assert!(job(&w, &keeper).keeps_sandbox(&on, "sb-forever"), "still kept past JOBS_RETAINED");
    assert_eq!(w.store.kept_sandbox_jobs("sb-forever").unwrap().len(), 1);
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 0, "nothing more goes while it is there");
    // Destroyed: it goes.
    w.hub(said(&keeper, JobState::Done, None, None, true)).unwrap();
    assert!(job(&w, &keeper).sandbox_destroyed);
    assert_eq!(w.store.retire_jobs_and_runs(w.now, 1_000).unwrap().0, 1, "once destroyed, it goes");
    assert!(w.store.find::<Job>(keeper.as_str()).unwrap().is_none());
    assert!(w.store.kept_sandbox_jobs("sb-forever").unwrap().is_empty());
}

/// Why a job was asked first, as the record keeps it for the thread that
/// asked (`setting.asked`'s `why`, of that very ask).
fn why_asked(applied: &Applied) -> String {
    let ask = raised_ask(applied);
    let said = events_of(&applied.events, EventKind::SettingAsked);
    assert_eq!(said.len(), 1, "{:?}", applied.events);
    assert_eq!(said[0].detail["ask"], ask.id.as_str());
    said[0].detail["why"].as_str().unwrap_or_else(|| panic!("no reason kept: {}", said[0].detail)).to_owned()
}

/// Why `by`'s own job is asked first.
fn why(w: &mut World, by: &ThreadId, sandbox: JobSandbox) -> String {
    why_asked(&w.ok(World::agent(by), in_sandbox(by, sandbox)))
}

fn pulls(folder: Option<&str>, to: Option<&str>) -> JobSandbox {
    JobSandbox { folder: folder.map(str::to_owned), pull: Some(JobPull { paths: vec!["out".into()], to: to.map(str::to_owned) }), ..JobSandbox::default() }
}

/// How a job that pulls files back, and that nothing refuses, comes out: one
/// of a thread that only reads is always asked. (Its throwaway job that
/// pulls nothing back runs, as one of a thread that edits does.)
fn let_through(only_reads: bool) -> &'static str {
    if only_reads { "asked" } else { "ran" }
}

/// A thread `by` starts in `folder`, outside every project.
fn at_home(w: &mut World, by: Actor, folder: Option<&str>) -> ThreadId {
    at_home_as(w, by, None, folder)
}

/// [`at_home`], in `role`.
fn at_home_as(w: &mut World, by: Actor, role: Option<&RoleId>, folder: Option<&str>) -> ThreadId {
    let mut create = new_thread(None, "At home");
    create.role = role.cloned();
    create.folder = folder.map(str::to_owned);
    made(&w.ok(by, Command::ThreadCreate(create)))
}

const GUIDE: &str = "/Users/ardud/Documents/assistant/housekeeper-guide";

/// The owner's assistant gives a Home thread it starts its folder, as a
/// project's Hive gives its workers theirs: what the thread's jobs bring
/// back lands there unasked, and nowhere beside it. A thread that one
/// starts in turn is held to a folder inside.
#[test]
fn a_folder_the_owners_assistant_gives_a_home_thread_takes_its_pulls_unasked() {
    let mut w = World::new();
    boat(&mut w);
    crate::remote_commands::imessage(&mut w);
    let assistant = crate::remote_commands::owners_assistant(&mut w);
    let t = at_home(&mut w, World::agent(&assistant), Some(GUIDE));
    let (inside, sent) = (format!("{GUIDE}/build"), format!("{GUIDE}/site"));
    for sandbox in [pulls(None, None), pulls(None, Some(GUIDE)), pulls(None, Some(&inside)), pulls(Some(&sent), None)] {
        assert_eq!(tried(&mut w, &t, sandbox.clone()), "ran", "{sandbox:?}");
    }
    let said = why(&mut w, &t, pulls(None, Some("/tmp/out")));
    assert_eq!(said, format!("pull destination `/tmp/out` is outside this thread's unasked write roots (`~/.pill/node/threads/{t}`, working folder `{GUIDE}`)"));
    // Beside it, or only named like it: asked.
    for to in ["/Users/ardud/Documents/assistant", "/Users/ardud/Documents/assistant/housekeeper-guide-2"] {
        assert_eq!(tried(&mut w, &t, pulls(None, Some(to))), "asked", "{to}");
    }
    let deeper = at_home(&mut w, World::agent(&t), Some(&inside));
    assert_eq!(tried(&mut w, &deeper, pulls(None, None)), "ran", "inside its starter's");
    let apart = at_home(&mut w, World::agent(&t), Some("/srv/elsewhere"));
    assert_eq!(tried(&mut w, &apart, pulls(None, None)), "asked", "named by a thread that is not the assistant");
}

/// Fails closed: a Home thread another Home thread started in a folder of
/// its choosing, one with no folder, and one whose starter is the owner's
/// assistant no longer at home (moved into a project, open, or sealed as a
/// record from before that move was refused left it).
#[test]
fn a_folder_no_one_trusted_gave_a_home_thread_never_takes_its_pulls_unasked() {
    let dir = std::env::temp_dir().join(format!("pill-untrusted-pulls-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("record.db");
    let mut w = World::with(pill_record::SqliteStore::open(&path).unwrap());
    boat(&mut w);
    crate::remote_commands::imessage(&mut w);
    let assistant = crate::remote_commands::owners_assistant(&mut w);
    let own = |t: &ThreadId| format!("~/.pill/node/threads/{t}");

    let plain = w.thread(None, "Plain");
    let t = at_home(&mut w, World::agent(&plain), Some(GUIDE));
    let said = why(&mut w, &t, pulls(None, Some(&format!("{GUIDE}/build"))));
    let root = own(&t);
    assert_eq!(said, format!("pull destination `{GUIDE}/build` is outside this thread's unasked write roots (`{root}`; working folder `{GUIDE}` is not a trusted write root \u{2014} pass `pull.to: \"{root}\"` to land in this thread's own folder unasked)"));
    assert!(why(&mut w, &t, pulls(None, None)).starts_with("pull destination `the thread's folder` is outside"));
    assert_eq!(tried(&mut w, &t, pulls(None, Some(&root))), "ran", "as it was told");

    // No folder of its own: whoever started it.
    for by in [w.member(), World::agent(&assistant)] {
        let t = at_home(&mut w, by, None);
        let root = own(&t);
        let said = why(&mut w, &t, pulls(None, Some(GUIDE)));
        assert_eq!(said, format!("pull destination `{GUIDE}` is outside this thread's unasked write roots (`{root}`; this thread has no registered working folder \u{2014} pass `pull.to: \"{root}\"` to land in this thread's own folder unasked)"));
        assert_eq!(tried(&mut w, &t, pulls(None, Some(&root))), "ran", "as it was told");
    }

    // `~` is never taken for a home named in full: whose it is, no one said.
    let tilde = at_home(&mut w, World::agent(&assistant), Some("~/Documents/foo"));
    assert_eq!(tried(&mut w, &tilde, pulls(None, Some("~/Documents/foo/out"))), "ran", "the premise: trusted as named");
    let said = why(&mut w, &tilde, pulls(None, Some("/Users/ardud/Documents/foo")));
    assert!(said.contains("`/Users/ardud/Documents/foo` is outside") && said.contains("working folder `~/Documents/foo`)"), "{said}");

    // The assistant moved into a project, then into a sealed one (refused
    // now, so its wall is open on disk for the move alone): neither gives a
    // Home thread anything.
    let given = at_home(&mut w, World::agent(&assistant), Some(GUIDE));
    assert_eq!(tried(&mut w, &given, pulls(None, None)), "ran", "the premise: trusted while it is at home");
    let (open, vault) = (w.project("Office"), w.project("Vault"));
    let wall: CompartmentId = made(&w.ok(w.member(), Command::CompartmentCreate(CompartmentCreate { id: None, name: "Client A".into(), sealed: true })));
    w.ok(w.member(), Command::ProjectSetCompartment(ProjectSetCompartment { project: vault.clone(), compartment: Some(wall.clone()) }));
    let seal = |sealed: bool| {
        let raw = rusqlite::Connection::open(&path).unwrap();
        let changed = raw
            .execute("UPDATE r_compartment SET body = json_set(body, '$.sealed', json(?1)) WHERE id = ?2", rusqlite::params![sealed.to_string(), wall.as_str()])
            .unwrap();
        assert_eq!(changed, 1, "{wall} rewritten");
    };
    for project in [open, vault.clone()] {
        let moves = Command::ThreadMove(ThreadMove { thread: assistant.clone(), project: Some(project.clone()) });
        if project == vault {
            w.refused(w.member(), moves.clone());
            seal(false);
        }
        w.ok(w.member(), moves);
        seal(true);
        assert_eq!(w.store.find::<Workspace>(WORKSPACE_KEY).unwrap().unwrap().assistant_thread.as_ref(), Some(&assistant), "the premise: still the one named");
        let said = why(&mut w, &given, pulls(None, None));
        assert!(said.contains("is not a trusted write root"), "{said}");
        assert!(!said.contains("Office") && !said.contains("Vault") && !said.contains("Client A"), "{said}");
    }
    assert!(w.store.find::<Compartment>(wall.as_str()).unwrap().unwrap().sealed, "the premise: sealed");
    drop(w);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a machine says of where it keeps its threads' own folders is where
/// a thread is told to land instead.
#[test]
fn a_pulls_reason_names_the_threads_own_folder_where_its_machine_keeps_it() {
    let mut w = World::new();
    boat(&mut w);
    let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: format!("sha256:{}", "1a".repeat(32)) })));
    let mut create = new_thread(None, "Stills");
    create.place = Some(w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id);
    let t: ThreadId = made(&w.ok(w.member(), Command::ThreadCreate(create)));
    let threads = "/var/lib/pill-hub/local-node/data/threads";
    w.hub(Command::HubNodeReported(NodeReported { node, os: "Linux".into(), sandbox: None, capacity: None, threads_dir: Some(threads.into()), home: None })).unwrap();
    let said = why(&mut w, &t, pulls(None, Some("/srv/out")));
    assert!(said.contains(&format!("pass `pull.to: \"{threads}/{t}\"`")) && !said.contains("~/.pill"), "{said}");
    assert_eq!(tried(&mut w, &t, pulls(None, Some(&format!("{threads}/{t}")))), "ran", "as it was told");
}

/// Each thing that holds a sandbox job says so in its own words, and tells
/// a thread nothing it may not know: a sandbox another project's job kept
/// reads as one no job kept, and a Hive's worker's folders are not named.
#[test]
fn an_asked_sandbox_job_says_what_held_it_and_nothing_of_others() {
    const KEPT: &str = "reusing this kept sandbox requires approval (it must be owned by this thread and timeout_s must fit within its remaining lifetime)";
    let mut w = World::new();
    let on = boat(&mut w);
    let (web, hive, worker) = project(&mut w, "Web");
    let (_, stranger, _) = project(&mut w, "Ops");

    assert_eq!(why(&mut w, &worker, JobSandbox { keep: true, ..JobSandbox::default() }), "keeping a sandbox without a bounded ttl_s requires approval");
    assert_eq!(tried(&mut w, &worker, kept_for(10_800)), "ran", "bounded, on boat.dev alone");

    keeps(&mut w, &hive, &hive, &on, "sb-theirs");
    let foreign = why(&mut w, &stranger, running("sb-theirs"));
    let never = why(&mut w, &stranger, running("sb-never"));
    assert_eq!((foreign.as_str(), never.as_str()), (KEPT, KEPT), "one no job kept reads the same");

    let by_a_starter = {
        let lead = w.thread(None, "Lead");
        let helper = at_home(&mut w, World::agent(&lead), None);
        why_asked(&w.ok(World::agent(&lead), in_sandbox(&helper, JobSandbox::default())))
    };
    assert_eq!(by_a_starter, "starting a sandbox job for another thread requires approval");

    let reader = w.role("Reader", |r| {
        r.scope = Scope::Project { project: web.clone() };
        r.reads_only = true;
    });
    let reads = w.thread_in(&web, &reader, "Reads");
    assert_eq!(tried(&mut w, &reads, JobSandbox::default()), "ran", "a throwaway of its own");
    assert_eq!(why(&mut w, &reads, pulls(None, None)), "a read-only thread runs unasked only its own sandbox job, in a new sandbox it does not keep, with no pull and no secrets");
    assert_eq!(why_asked(&w.ok(World::agent(&hive), in_sandbox(&reads, JobSandbox::default()))), "read-only threads require approval for sandbox jobs");

    assert_eq!(why(&mut w, &worker, JobSandbox { folder: Some("~/.codex".into()), ..JobSandbox::default() }), "uploading the requested folder is outside the folders this thread may send unasked");

    let mut create = new_thread(Some(&web), "Cut");
    create.role = Some(w.project_role(&web, ProjectRole::Workhorse));
    create.folder = Some("/srv/secret-cut".into());
    let cut: ThreadId = made(&w.ok(World::agent(&hive), Command::ThreadCreate(create)));
    let said = why_asked(&w.ok(World::agent(&hive), in_sandbox(&cut, pulls(None, Some("/srv/out")))));
    assert_eq!(said, "pull destination is outside the target thread's unasked write roots");

    // Bounded as it may be: what holds it is a provider it may run on.
    let lab = custom(&mut w, true);
    assert_eq!(why(&mut w, &worker, kept_for(10_800)), "keeping a sandbox requires approval because an eligible sandbox provider does not enforce automatic ttl_s expiry");
    // A provider kept for other work, named: refused or asked, never named
    // back.
    let ops = w.store.find::<Thread>(stranger.as_str()).unwrap().unwrap().project.unwrap();
    only_for(&mut w, &lab, &ops);
    let named = JobSandbox { provider: Some(lab.clone()), ..JobSandbox::default() };
    match w.send(World::agent(&worker), in_sandbox(&worker, named)) {
        Ok(applied) => {
            let said = why_asked(&applied);
            assert!(!said.contains("Lab") && !said.contains(lab.as_str()), "{said}");
        }
        Err(refused) => assert!(!refused.to_string().contains("Lab"), "{refused}"),
    }

    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    assert_eq!(why(&mut w, &worker, JobSandbox::default()), "this thread's approval policy requires asking before running sandbox jobs");
    // A job in no sandbox says its own reason.
    let plain = Command::JobStart(JobStart { secret_ask: None, secrets: Default::default(), id: None, thread: worker.clone(), command: "ls".into(), place: None, sandbox: None, notify_on_end: None, node: None, folder: None, if_allowed: false });
    let applied = w.ok(World::agent(&worker), plain);
    assert_eq!(why_asked(&applied), "approvals for this thread ask before running commands");
}

/// Told where else to land a pull only where that asks nothing more: a
/// thread whose approvals ask first would be asked again.
#[test]
fn a_pulls_reason_points_to_its_own_folder_only_where_that_runs_unasked() {
    let mut w = World::new();
    boat(&mut w);
    let plain = w.thread(None, "Plain");
    let named = at_home(&mut w, World::agent(&plain), Some(GUIDE));
    let bare = w.thread(None, "Bare");
    w.ok(w.member(), Command::WorkspaceSetAsksFirst(SetAsksFirst { asks_first: AsksFirst::Commands }));
    for (t, what) in [(&named, format!("working folder `{GUIDE}` is not a trusted write root")), (&bare, "this thread has no registered working folder".to_owned())] {
        let said = why(&mut w, t, pulls(None, Some("/srv/out")));
        assert_eq!(said, format!("pull destination `/srv/out` is outside this thread's unasked write roots (`~/.pill/node/threads/{t}`; {what})"));
        assert_eq!(why(&mut w, t, pulls(None, Some(&format!("~/.pill/node/threads/{t}")))), "this thread's approval policy requires asking before running sandbox jobs", "so it is not told it runs unasked");
    }
}

/// What the owner's assistant gave a Home thread never crosses into a
/// project: not by a discussion that thread starts there, which takes its
/// folder, nor by a thread it started that is moved there.
#[test]
fn a_folder_the_owners_assistant_gave_never_crosses_into_a_project() {
    let mut w = World::new();
    boat(&mut w);
    crate::remote_commands::imessage(&mut w);
    let assistant = crate::remote_commands::owners_assistant(&mut w);
    let p = w.project("Film");
    let b = at_home(&mut w, World::agent(&assistant), Some(GUIDE));
    let discuss = Command::DiscussionCreate(DiscussionCreate { project: p.clone(), title: "Cut".into(), first_message: "Which cut?".into(), from_thread: Some(b.clone()), mentions: Vec::new() });
    let talk: ThreadId = made(&w.ok(World::agent(&b), discuss));
    let child = at_home(&mut w, World::agent(&b), None);
    let folder = |w: &World, t: &ThreadId| w.store.find::<Thread>(t.as_str()).unwrap().unwrap().folder;
    for t in [&talk, &child] {
        assert_eq!(folder(&w, t).as_deref(), Some(GUIDE), "the premise: it takes its starter's folder");
    }
    assert_eq!(tried(&mut w, &child, pulls(None, None)), "ran", "the premise: trusted while at home");
    w.ok(w.member(), Command::ThreadMove(ThreadMove { thread: child.clone(), project: Some(p) }));
    for t in [&talk, &child] {
        for to in [None, Some(GUIDE)] {
            let said = why(&mut w, t, pulls(None, to));
            assert!(said.contains(&format!("working folder `{GUIDE}` is not a trusted write root")), "{said}");
        }
    }
    assert_eq!(tried(&mut w, &b, pulls(None, None)), "ran", "its starter, still at home");
}

/// Fine-grained folder access stays the member's to open: on a machine held
/// to folders, or on none yet where one is, what the owner's assistant alone
/// gave takes no pull and lets nothing out unasked. What the member gave
/// does, and so does a machine with every folder allowed.
#[test]
fn a_folder_the_owners_assistant_gave_is_none_on_a_fine_grained_machine() {
    let mut w = World::new();
    boat(&mut w);
    crate::remote_commands::imessage(&mut w);
    let assistant = crate::remote_commands::owners_assistant(&mut w);
    let mut pair = |name: &str, key: &str| -> (NodeId, PlaceId) {
        let node: NodeId = made(&w.ok(w.member(), Command::NodePair(NodePair { id: None, name: name.into(), public_key: format!("sha256:{}", key.repeat(32)) })));
        let place = w.store.all::<Place>().unwrap().into_iter().find(|place| place.node.as_ref() == Some(&node)).expect("its place").id;
        (node, place)
    };
    let ((studio, at_studio), (_, at_laptop)) = (pair("Studio", "1a"), pair("Laptop", "2b"));
    let start = |w: &mut World, by: Actor, place: Option<&PlaceId>| -> ThreadId {
        let mut create = new_thread(None, "Guide");
        create.folder = Some(GUIDE.into());
        create.place = place.cloned();
        made(&w.ok(by, Command::ThreadCreate(create)))
    };
    let by = World::agent(&assistant);
    let (held, open, anywhere) = (start(&mut w, by.clone(), Some(&at_studio)), start(&mut w, by.clone(), Some(&at_laptop)), start(&mut w, by, None));
    let me = w.member();
    let members = start(&mut w, me, Some(&at_studio));
    // Brings files back and sends nothing; sends a folder and brings
    // nothing back; sends the one it works in.
    let pull = || JobSandbox { upload: false, ..pulls(None, Some(GUIDE)) };
    let upload = || JobSandbox { folder: Some(format!("{GUIDE}/site")), ..JobSandbox::default() };
    for t in [&held, &open, &anywhere, &members] {
        for sandbox in [pull(), upload(), JobSandbox::default()] {
            assert_eq!(tried(&mut w, t, sandbox), "ran", "every folder allowed");
        }
    }
    w.ok(w.member(), Command::NodeSetFolderAccess(NodeSetFolderAccess { node: studio, mode: Some(FolderAccessMode::FineGrained) }));
    // Past where the same job is taken for a retry: each is a new one.
    w.pass(2 * MINUTE);
    let jobs = w.store.all::<Job>().unwrap().len();
    for t in [&held, &anywhere] {
        let said = why(&mut w, t, pull());
        assert!(said.contains(&format!("working folder `{GUIDE}` is not a trusted write root")), "{said}");
        for sandbox in [upload(), JobSandbox::default()] {
            assert_eq!(why(&mut w, t, sandbox), "uploading the requested folder is outside the folders this thread may send unasked");
        }
        assert_eq!(tried(&mut w, t, JobSandbox { upload: false, ..pulls(None, Some(&format!("~/.pill/node/threads/{t}"))) }), "ran", "its own folder still");
    }
    for t in [&open, &members] {
        for sandbox in [pull(), upload(), JobSandbox::default()] {
            assert_eq!(tried(&mut w, t, sandbox), "ran", "every folder there, or the member's to give");
        }
    }
    assert_eq!(w.store.all::<Job>().unwrap().len(), jobs + 8, "each a job of its own");
}

/// A sandbox job that names a place out of its work's reach is refused
/// before anything is asked, as one naming any place is: nothing of the
/// place, or of who it is kept for, is said.
#[test]
fn a_sandbox_job_at_a_place_out_of_reach_is_refused_and_told_nothing_of_it() {
    let mut w = World::new();
    boat(&mut w);
    let (_, _, worker) = project(&mut w, "Web");
    let (ops, _, _) = project(&mut w, "Ops");
    let (theirs, shared) = (w.place("Quiet room", 2), w.place("Shared room", 2));
    let reach = Reach { projects: ProjectReach::Only { projects: vec![ops] }, ..Reach::nowhere() };
    w.ok(w.member(), Command::ReachSet(ReachSet { target: ReachTarget::Place { place: theirs.clone() }, reach: Some(reach), force: true, inherit: false }));
    let asks = w.store.all::<Ask>().unwrap().len();
    for upload in [true, false] {
        let mut refusals = Vec::new();
        for place in [&theirs, &shared] {
            let Command::JobStart(mut job) = in_sandbox(&worker, JobSandbox { upload, ..JobSandbox::default() }) else { unreachable!() };
            job.place = Some(place.clone());
            refusals.push(w.refused(World::agent(&worker), Command::JobStart(job)).to_string());
        }
        assert_eq!(refusals[0], refusals[1], "one in reach reads the same");
        assert!(refusals[0].contains("`place` can't be set on a sandbox job") && !refusals[0].contains("Quiet room") && !refusals[0].contains("Ops"), "{refusals:?}");
    }
    assert_eq!(w.store.all::<Ask>().unwrap().len(), asks, "nothing was asked");
}

fn held_to(providers: &[&SandboxProviderId], sandbox: JobSandbox) -> JobSandbox {
    JobSandbox { providers: Some(providers.iter().map(|id| (*id).clone()).collect()), ..sandbox }
}

/// Only the providers a job lists bear on whether its kept sandbox is
/// bounded: one not listed that does not end its sandboxes never makes it
/// asked, and one listed does, taking heavy jobs or not.
#[test]
fn a_kept_sandbox_job_held_to_its_providers_is_asked_for_those_alone() {
    for lab_heavy in [true, false] {
        let mut w = World::new();
        let boat = boat(&mut w);
        let lab = custom(&mut w, lab_heavy);
        let (_, _, worker) = project(&mut w, "Web");
        assert_eq!(tried_why(&mut w, &worker, kept_for(7_200)), if lab_heavy { "asked" } else { "ran" }, "the premise: Lab is not known to end it");
        assert_eq!(tried_why(&mut w, &worker, held_to(&[&boat], kept_for(7_200))), "ran", "Lab heavy: {lab_heavy}");
        for listed in [&[&lab][..], &[&boat, &lab], &[&lab, &boat]] {
            assert_eq!(tried_why(&mut w, &worker, held_to(listed, kept_for(7_200))), "asked", "{listed:?}, Lab heavy: {lab_heavy}");
        }
        assert_eq!(tried_why(&mut w, &worker, held_to(&[&boat], JobSandbox { keep: true, ..JobSandbox::default() })), "asked", "kept with no time to live");
    }
}

/// The ask of a job held to its `providers` names those alone, in its
/// order; the job the yes starts is held to them still, pinned to none.
#[test]
fn a_sandbox_jobs_ask_names_its_providers_in_its_order() {
    let mut w = World::new();
    let boat = boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, _, worker) = project(&mut w, "Web");
    let kept = || JobSandbox { keep: true, ..JobSandbox::default() };
    for (listed, says) in [
        (vec![&lab, &boat], "Runs in a new Lab sandbox (or boat.dev if unavailable)"),
        (vec![&boat, &lab], "Runs in a new boat.dev sandbox (or Lab if unavailable)"),
        (vec![&lab], "Runs in a new Lab sandbox"),
    ] {
        let ask = raised_ask(&w.ok(World::agent(&worker), in_sandbox(&worker, held_to(&listed, kept()))));
        assert!(asked_words(&ask).lines().any(|line| line == says), "{says:?}: {}", asked_words(&ask));
        let sandbox = member_approves(&mut w, &ask).sandbox.unwrap();
        assert_eq!((sandbox.provider, sandbox.providers), (None, Some(listed.into_iter().cloned().collect())));
    }
}

/// A list the job may not be held to is refused as it is asked, never
/// asked of the member: beside a `provider` or a running `sandbox`, empty,
/// naming one twice or one not set up, or holding one its work does not
/// reach, said by its id alone.
#[test]
fn a_sandbox_job_with_providers_it_may_not_have_is_refused_unasked() {
    let mut w = World::new();
    let boat = boat(&mut w);
    let lab = custom(&mut w, true);
    let (_, _, worker) = project(&mut w, "Web");
    let (ops, _, in_ops) = project(&mut w, "Ops");
    kept_on(&mut w, &worker, &boat, "sb-kept", JobState::Done);
    let gone = SandboxProviderId::parse("sbx_01ARZ3NDEKTSV4RRFFQ69G5F01").unwrap();
    for (sandbox, says) in [
        (held_to(&[&boat], JobSandbox { provider: Some(boat.clone()), ..JobSandbox::default() }), "name `provider` or `providers`, not both".to_owned()),
        (held_to(&[&boat], running("sb-kept")), "a sandbox already running is on one provider: name `provider`, not `providers`".into()),
        (held_to(&[], JobSandbox::default()), "name at least one provider in `providers`, or leave it out".into()),
        (held_to(&[&boat, &boat], JobSandbox::default()), format!("`providers` names `{boat}` more than once")),
        (held_to(&[&boat, &gone], JobSandbox::default()), format!("no such sandbox provider `{gone}`: add it in Places first")),
    ] {
        assert_eq!(tried_why(&mut w, &worker, sandbox), format!("refused: {says}"));
    }
    only_for(&mut w, &lab, &ops);
    for listed in [&[&lab][..], &[&boat, &lab]] {
        for sandbox in [JobSandbox::default(), kept_for(7_200)] {
            assert_eq!(tried_why(&mut w, &worker, held_to(listed, sandbox)), format!("refused: {}", pill_proto::sandbox_jobs::job_unreached(&lab)), "{listed:?}");
        }
    }
    assert_eq!(tried_why(&mut w, &worker, held_to(&[&boat], JobSandbox::default())), "ran");
    assert_eq!(tried_why(&mut w, &in_ops, held_to(&[&lab, &boat], JobSandbox::default())), "ran", "Lab still reaches Ops");
}
