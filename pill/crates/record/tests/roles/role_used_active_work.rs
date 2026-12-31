//! What a role's `at_once` counts between turns (`hub::role_used`): a
//! worker whose turn ended well and that still holds an open claim keeps
//! its slot while its work goes on without a turn (a live job, background
//! work, a helper at work) and while its queue is about to wake it, so
//! nothing is started over the role's room meanwhile. One idle with its
//! claim takes no slot: it is a stalled claim.
//!
//! 1. Each kind of active work takes one slot, in the digest's roles, its
//!    free slots and its words, and is never a stalled claim.
//! 2. A thread takes one slot, whatever it claims and whatever it does.
//! 3. The hub's own dispatch, `item.batch` and the capacity digest all
//!    keep to that count.
//! 4. The turn its job wakes a worker for never waits for the slot the
//!    worker holds itself.
//! 5. Active work that ends with no turn to follow frees its slot, which is
//!    filled at once.
//! 6. A worker its queue is about to wake keeps its slot whatever starts a
//!    dispatch meanwhile; what waits in it to rest keeps none.
//!
//! `itm_01MAJQ2QFWXHPETA1TGD6ANGY8` (`waves/active #61475`).
//!
//! Run with `cargo test -p pill-record --test roles role_used_active_work::`.

use crate::common;

use std::path::PathBuf;

use common::*;
use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, SqliteStore, EVENT_COALESCE_MS};
use serde_json::{json, Value};

// ----------------------------------------------------------------- setup

struct Scene {
    w: World,
    project: ProjectId,
    hive: ThreadId,
    outcome: OutcomeId,
    workhorse: RoleId,
}

fn command(name: &str, args: Value) -> Command {
    serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn scene_in(mut w: World, at_once: u32) -> Scene {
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
            capabilities: None,
        }),
    );
    let project = w.project("Spring launch");
    let outcome = w.outcome(&project, "The work");
    let workhorse = w.project_role(&project, ProjectRole::Workhorse);
    let hive = w.hive(&project);
    let mut s = Scene { w, project, hive, outcome, workhorse };
    s.set_at_once(at_once);
    s
}

/// A project whose workhorse runs `at_once` threads at most.
fn scene(at_once: u32) -> Scene {
    scene_in(World::new(), at_once)
}

/// A scene kept in a file, so a test may write a row as the hub would;
/// the folder goes with the test.
struct Filed {
    s: Scene,
    dir: PathBuf,
}

impl Filed {
    fn new(tag: &str, at_once: u32) -> Filed {
        let dir = std::env::temp_dir().join(format!("pill-role-used-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = scene_in(World::with(SqliteStore::open(dir.join("record.db")).unwrap()), at_once);
        Filed { s, dir }
    }

    /// A field of a thread's row, written as the hub keeps it.
    fn write_thread(&self, thread: &ThreadId, field: &str, value: Value) {
        let raw = rusqlite::Connection::open(self.dir.join("record.db")).unwrap();
        let written = raw
            .execute(&format!("UPDATE r_thread SET body = json_set(body, '$.{field}', json(?1)) WHERE id = ?2"), [value.to_string(), thread.as_str().to_owned()])
            .unwrap();
        assert_eq!(written, 1);
    }
}

impl Drop for Filed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Scene {
    fn set_at_once(&mut self, at_once: u32) {
        self.w.ok(self.w.member(), command("role.update", json!({ "role": self.workhorse, "at_once": at_once })));
    }

    fn thread(&self, id: &ThreadId) -> Thread {
        self.w.store.find::<Thread>(id.as_str()).unwrap().unwrap()
    }

    /// An item held for the workhorse; the hub's to start only when `auto`.
    fn task(&mut self, title: &str, auto: bool) -> (ItemId, Applied) {
        let mut file = item_under(&self.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(self.workhorse.clone()) });
        file.auto_dispatch = Some(auto);
        let applied = self.w.ok(self.w.member(), Command::ItemFile(file));
        match &applied.output {
            Output::Filed { item, .. } => (item.clone(), applied),
            other => panic!("filing gave {other:?}"),
        }
    }

    fn claim(&mut self, by: &ThreadId, item: &ItemId) {
        self.w.ok(World::agent(by), Command::ItemClaim(ItemClaim { item: item.clone(), thread: None, lease: 50 * HOUR }));
    }

    fn wants(&mut self, thread: &ThreadId) -> Output {
        self.w.hub(Command::HubTurnWanted(TurnWanted { thread: thread.clone(), person_waiting: false, move_up_only_if_queued: false })).unwrap().output
    }

    /// `thread`'s turn starts, taking what waits in its queue.
    fn run(&mut self, thread: &ThreadId) {
        assert_eq!(self.wants(thread), Output::Started);
        self.taken(thread);
    }

    /// What waits in `thread`'s queue, handed to its running turn.
    fn taken(&mut self, thread: &ThreadId) {
        for message in self.thread(thread).queued {
            self.w.hub(Command::HubQueuedSent(QueuedOne { thread: thread.clone(), message: message.id })).unwrap();
        }
    }

    fn end(&mut self, thread: &ThreadId) -> Applied {
        self.end_as(thread, HowEnded::Completed)
    }

    fn end_as(&mut self, thread: &ThreadId, how: HowEnded) -> Applied {
        let turn = self.thread(thread).turn;
        let reason = (how == HowEnded::Failed).then(|| "the harness refused".to_owned());
        self.w.hub(Command::HubTurnEnd(TurnEnd { thread: thread.clone(), turn, how, reason })).unwrap()
    }

    /// A worker a thread started in the workhorse, through a turn that went
    /// well, holding `title`'s claim: warm and idle.
    fn worker(&mut self, title: &str) -> (ThreadId, ItemId) {
        let mut create = new_thread(Some(&self.project), title);
        create.role = Some(self.workhorse.clone());
        let worker: ThreadId = made(&self.w.ok(World::agent(&self.hive), Command::ThreadCreate(create)));
        let (item, _) = self.task(title, false);
        self.claim(&worker, &item);
        self.run(&worker);
        self.end(&worker);
        let row = self.thread(&worker);
        assert!(matches!(row.origin, ThreadOrigin::Thread { .. }), "the premise: not the hub's own worker, {:?}", row.origin);
        assert_eq!((row.state, row.last_turn.map(|t| t.how)), (ThreadState::Warm, Some(HowEnded::Completed)), "the premise: warm, through a turn");
        assert!(row.queued.is_empty(), "the premise: nothing waits for it");
        (worker, item)
    }

    /// A job `thread` starts in a sandbox: live.
    fn job(&mut self, thread: &ThreadId, notify_on_end: bool) -> JobId {
        let start = Command::JobStart(JobStart {
            secret_ask: None,
            secrets: Default::default(),
            id: None,
            thread: thread.clone(),
            command: "cargo test --locked".into(),
            place: None,
            sandbox: Some(JobSandbox::default()),
            notify_on_end: Some(notify_on_end),
            node: None,
            folder: None,
            if_allowed: false,
        });
        let job: JobId = made(&self.w.ok(World::agent(thread), start));
        assert!(!self.w.store.find::<Job>(job.as_str()).unwrap().unwrap().state.ended(), "the premise: live");
        job
    }

    fn end_job(&mut self, job: &JobId) -> Applied {
        self.w
            .hub(Command::HubJobState(JobStateSet {
                job: job.clone(),
                state: JobState::Done,
                exit_code: Some(0),
                reason: None,
                placement: None,
                output_bytes: 1,
                output_tail: None,
                sandbox_id: None,
                sandbox_destroyed: false,
            }))
            .unwrap()
    }

    fn holds_work(&mut self, thread: &ThreadId, on: bool) -> Applied {
        self.w.hub(Command::HubThreadHoldsWork(ThreadHoldsWork { thread: thread.clone(), holds_work: on, drains: false, sandbox_provider: None, sandbox_workspace: None })).unwrap()
    }

    /// A helper `parent` starts, in `role` (else its parent's).
    fn helper(&mut self, parent: &ThreadId, role: Option<&RoleId>) -> ThreadId {
        let mut create = new_thread(Some(&self.project), "Look it up");
        create.role = role.cloned();
        create.parent = Some(ThreadParent { thread: parent.clone(), parent_as: ParentAs::Helper });
        made(&self.w.ok(World::agent(parent), Command::ThreadCreate(create)))
    }

    /// Another role of the project's, with no bound of its own.
    fn scout(&mut self) -> RoleId {
        let scope = Scope::Project { project: self.project.clone() };
        self.w.role("Scout", |r| r.scope = scope)
    }

    fn stalled(&self, item: &ItemId) -> bool {
        let (digest, _) = self.w.store.check_in_digest(&self.project, self.w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
        digest.stalled.iter().any(|s| s.item == *item)
    }

    /// The workhorse's slots taken, held to be the same in all the digest
    /// says of them: the role's room, the free slots and the words.
    fn used(&self) -> i64 {
        let (digest, text) = self.w.store.check_in_digest(&self.project, self.w.now, None, Some(&pill_record::ReadGate::open())).unwrap();
        let room = digest.roles.iter().find(|r| r.role == self.workhorse).unwrap_or_else(|| panic!("no workhorse in {text}"));
        let limit = i64::from(room.at_once.expect("bounded"));
        let free = (limit - room.active).max(0);
        assert_eq!(room.free, Some(free), "{text}");
        assert_eq!(i64::from(digest.free_slots), free, "{text}");
        assert_eq!(i64::from(self.w.store.check_in_free_slots(&self.project, self.w.now).unwrap()), free, "{text}");
        let roles = text.lines().find_map(|l| l.strip_prefix("  Roles: ")).unwrap_or_else(|| panic!("no Roles: {text}"));
        assert!(roles.contains(&format!("workhorse {}/{limit} ({free} free)", room.active)), "{roles}");
        room.active
    }

    fn claimer(&self, item: &ItemId) -> Option<ThreadId> {
        self.w.item(item).claim.map(|c| c.thread)
    }
}

/// The items a change started workers on, each with what set it off.
fn dispatched(applied: &Applied) -> Vec<(String, String)> {
    events_of(&applied.events, EventKind::ItemDispatched)
        .iter()
        .map(|e| (e.row.id.clone(), e.detail["trigger"].as_str().unwrap_or_default().to_owned()))
        .collect()
}

// ------------------------------------------- 1. each kind of active work

/// Asserts a warm claim holder takes no slot while idle, one while at work
/// (never a stalled claim then), whatever `at_work` puts it to.
fn takes_a_slot_at_work(s: &mut Scene, what: &str, at_work: impl FnOnce(&mut Scene, &ThreadId)) {
    let before = s.used();
    let (worker, item) = s.worker(what);
    assert_eq!(s.used(), before, "{what}: idle with its claim, no slot");
    assert!(s.stalled(&item), "{what}: idle with its claim is stalled");
    at_work(s, &worker);
    assert_eq!(s.thread(&worker).state, ThreadState::Warm, "{what}: the premise, no turn of it runs");
    assert_eq!(s.used(), before + 1, "{what}: at work, one slot");
    assert!(!s.stalled(&item), "{what}: at work is not stalled");
}

#[test]
fn a_warm_claim_holder_at_work_takes_a_slot_whatever_its_work() {
    let mut f = Filed::new("kinds", 9);
    let s = &mut f.s;
    takes_a_slot_at_work(s, "A job that wakes it", |s, t| {
        s.job(t, true);
    });
    takes_a_slot_at_work(s, "A job that does not", |s, t| {
        s.job(t, false);
    });
    takes_a_slot_at_work(s, "Background work", |s, t| {
        s.holds_work(t, true);
    });
    takes_a_slot_at_work(s, "A helper at work", |s, t| {
        let helper = s.helper(t, None);
        s.holds_work(&helper, true);
    });
    assert_eq!(s.used(), 4);

    // A wait on a peer's answer, should a row keep one between turns: a
    // turn's end clears it, so it is written here as no turn leaves it.
    let (worker, item) = s.worker("A peer's answer");
    let peer = s.w.thread_in(&s.project, &s.workhorse, "Peer");
    let until = s.w.now + DAY;
    assert_eq!(s.used(), 4, "the premise: idle, and the peer claims nothing");
    f.write_thread(&worker, "waiting_on", json!({ "question": "q1", "thread": peer, "until": until }));
    assert_eq!(f.s.used(), 5, "waiting on a peer, one slot");
    assert!(!f.s.stalled(&item));
}

/// A thread at work that claims nothing takes no slot between turns.
#[test]
fn a_thread_at_work_with_no_claim_takes_no_slot() {
    let mut s = scene(3);
    let idle = s.w.thread_in(&s.project, &s.workhorse, "No claim");
    s.run(&idle);
    s.end(&idle);
    s.job(&idle, true);
    s.holds_work(&idle, true);
    assert_eq!(s.used(), 0);
}

// ------------------------------------------------- 2. one slot a thread

#[test]
fn a_thread_takes_one_slot_whatever_it_claims_and_does() {
    let mut s = scene(6);
    // Several claims, a job and background work: one.
    let (worker, _) = s.worker("First");
    for title in ["Second", "Third"] {
        let (more, _) = s.task(title, false);
        s.claim(&worker, &more);
    }
    s.job(&worker, false);
    s.holds_work(&worker, true);
    assert_eq!(s.used(), 1, "three claims, two kinds of work, one slot");

    // Its turn running: counted as running, and not again.
    s.run(&worker);
    assert_eq!(s.thread(&worker).state, ThreadState::Running);
    assert_eq!(s.used(), 1, "running with a claim and a live job");
    s.end(&worker);
    assert_eq!(s.used(), 1, "and between turns again");

    // A worker the hub started and not yet through a turn, holding work.
    let (item, _) = s.task("The hub's", true);
    let started = s.claimer(&item).expect("the premise: the hub starts it");
    assert_eq!(s.used(), 2);
    s.holds_work(&started, true);
    assert_eq!(s.used(), 2, "starting and holding work, one slot");
}

/// A thread waiting for room with a claim and a live job counts as the one
/// waiting, and not again.
#[test]
fn a_thread_waiting_for_room_takes_one_slot() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Waits for room");
    s.job(&worker, false);
    let other = s.w.thread_in(&s.project, &s.workhorse, "Runs");
    s.run(&other);
    assert!(matches!(s.wants(&worker), Output::Queued { .. }), "the premise: the role is full");
    assert_eq!(s.thread(&worker).state, ThreadState::Queued);
    assert_eq!(s.used(), 2, "one running, one waiting: its claim and its job add none");
    // More room admits it at once: running now, still one of two.
    s.set_at_once(5);
    assert_eq!(s.thread(&worker).state, ThreadState::Running);
    assert_eq!(s.used(), 2);
}

// ------------------------------------------------------ 3. what keeps to it

/// Two workers waiting on their jobs fill a role of two: the hub starts
/// nothing, and Hive's batch is refused.
#[test]
fn a_role_full_of_waiting_workers_starts_nothing_more() {
    let mut s = scene(2);
    let (first, _) = s.worker("One");
    let (second, _) = s.worker("Two");
    let jobs = [s.job(&first, true), s.job(&second, true)];
    assert_eq!(s.used(), 2);

    let (auto, filed) = s.task("The hub's to start", true);
    assert_eq!(dispatched(&filed), vec![], "no room: it waits");
    assert_eq!(s.claimer(&auto), None);

    let (by_hand, _) = s.task("Hive's to place", false);
    let batch = command("item.batch", json!({ "project": s.project, "action": "dispatch", "items": [by_hand], "role": s.workhorse }));
    let Output::Batched { results, .. } = s.w.ok(World::agent(&s.hive), batch).output else { panic!("a batch answers its results") };
    assert_eq!(results[0].code.as_deref(), Some("role_full"), "{results:?}");
    assert!(results[0].error.as_deref().unwrap_or_default().contains("2/2"), "{results:?}");
    assert_eq!(s.claimer(&by_hand), None);

    // Room for one more: exactly one starts.
    s.set_at_once(3);
    assert!(s.claimer(&auto).is_some(), "started with the room given");
    assert_eq!(s.used(), 3);
    drop(jobs);
}

/// Past the cooldown, a turn's end in a role of two fires the capacity
/// digest only while both slots are free: not with two workers waiting on
/// their jobs.
#[test]
fn the_capacity_digest_counts_waiting_workers() {
    for waiting in [true, false] {
        let mut s = scene(2);
        let (first, _) = s.worker("One");
        let (second, _) = s.worker("Two");
        if waiting {
            s.job(&first, true);
            s.job(&second, true);
        }
        s.task("Hive's to place", false);
        // Started before the others wait, so its turn's end is all that is
        // weighed: `at_once` bounds turns, not claims.
        let passing = s.w.thread_in(&s.project, &s.workhorse, "Passing");
        // Nothing waits in a Hive worker's queue, and the cooldown is past.
        let threads: Vec<Thread> = s.w.store.all::<Thread>().unwrap();
        for thread in threads.iter().filter(|t| t.project.as_ref() == Some(&s.project)) {
            for message in &thread.queued {
                s.w.ok(s.w.member(), Command::ThreadQueuedCancel(QueuedOne { thread: thread.id.clone(), message: message.id.clone() }));
            }
        }
        s.w.pass(EVENT_COALESCE_MS * 2);
        s.run(&passing);
        let ended = s.end(&passing);
        let fired = events_of(&ended.events, EventKind::ProjectMicroCheckIn).iter().any(|e| e.detail["trigger"] == "capacity_freed");
        assert_eq!(fired, !waiting, "waiting on jobs: {waiting}");
    }
}

// ------------------------------------------------------- 4. no deadlock

/// In a role of one, the job's end wakes its worker, whose turn starts at
/// once; what waits for the role is not started in its place meanwhile.
#[test]
fn a_worker_its_job_wakes_starts_at_once_in_a_role_of_one() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Runs the suite");
    let job = s.job(&worker, true);
    let (next, _) = s.task("Next", true);
    assert_eq!(s.claimer(&next), None, "the premise: the role is full");

    let ended = s.end_job(&job);
    assert!(!s.thread(&worker).queued.is_empty(), "the premise: its job's end is told");
    assert_eq!(dispatched(&ended), vec![], "the slot is the woken worker's");
    // Its job is over; what waits in its queue keeps the slot for the turn
    // that takes it, and that turn is not kept waiting by it.
    assert_eq!(s.used(), 1);
    assert_eq!(s.wants(&worker), Output::Started);
    assert_eq!(s.claimer(&next), None);
    assert_eq!(s.used(), 1);
    s.taken(&worker);

    // Its turn over with nothing under way, the slot is filled.
    let over = s.end(&worker);
    assert_eq!(dispatched(&over), vec![(next.to_string(), "slot_freed".to_owned())]);
}

/// A turn that starts while the job still runs is not held by it either.
#[test]
fn a_live_job_never_keeps_its_own_worker_waiting() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Asked meanwhile");
    s.job(&worker, true);
    assert_eq!(s.used(), 1);
    assert_eq!(s.wants(&worker), Output::Started);
}

// ----------------------------------------------- 5. a slot freed quietly

/// A job that wakes no one, and background work, end with no turn to
/// follow: the slot is free, what waits for it starts in the same change,
/// and the claim left behind is a stalled one.
#[test]
fn active_work_that_ends_quietly_frees_its_slot_at_once() {
    for (what, trigger) in [("job", "job_ended"), ("background work", "holds_work_cleared")] {
        let mut s = scene(1);
        let (worker, item) = s.worker("Holds the slot");
        let job = match what {
            "job" => Some(s.job(&worker, false)),
            _ => {
                s.holds_work(&worker, true);
                None
            }
        };
        let (next, filed) = s.task("Next", true);
        assert_eq!(dispatched(&filed), vec![], "{what}: the premise, the role is full");
        assert!(!s.stalled(&item), "{what}");

        let ended = match &job {
            Some(job) => s.end_job(job),
            None => s.holds_work(&worker, false),
        };
        assert_eq!(dispatched(&ended), vec![(next.to_string(), trigger.to_owned())], "{what}: started in the same change");
        assert_eq!(s.used(), 1, "{what}: the new worker's slot alone");
        assert_eq!(s.claimer(&item), Some(worker.clone()), "{what}: the claim is kept");
        assert!(s.stalled(&item), "{what}: and idle now");
    }
}

/// With nothing waiting for it, the slot is just free.
#[test]
fn a_slot_freed_with_nothing_waiting_is_free() {
    let mut s = scene(1);
    let (worker, item) = s.worker("Alone");
    let job = s.job(&worker, false);
    assert_eq!(s.used(), 1);
    assert_eq!(dispatched(&s.end_job(&job)), vec![]);
    assert_eq!(s.used(), 0);
    assert!(s.stalled(&item));
}

/// One of two kinds of work ending frees nothing while the other goes on.
#[test]
fn a_slot_is_held_until_the_last_of_the_work_ends() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Two at once");
    let job = s.job(&worker, false);
    s.holds_work(&worker, true);
    let (next, _) = s.task("Next", true);
    assert_eq!(dispatched(&s.end_job(&job)), vec![], "its background work goes on");
    assert_eq!(s.used(), 1);
    assert_eq!(dispatched(&s.holds_work(&worker, false)).len(), 1);
    assert!(s.claimer(&next).is_some());
}

/// A helper of another role, at work, holds its lead's slot in the lead's;
/// its work ending quietly, with nobody waiting on it, frees that slot.
#[test]
fn a_helpers_work_ending_quietly_frees_its_leads_slot() {
    let mut s = scene(1);
    let (lead, item) = s.worker("Leads");
    let scout = s.scout();
    let helper = s.helper(&lead, Some(&scout));
    s.holds_work(&helper, true);
    let (next, filed) = s.task("Next", true);
    assert_eq!(dispatched(&filed), vec![], "the premise: the lead's slot is held");
    let ended = s.holds_work(&helper, false);
    assert_eq!(dispatched(&ended), vec![(next.to_string(), "holds_work_cleared".to_owned())]);
    assert!(s.stalled(&item));
}

/// A lead waiting on that helper is resumed as the helper settles, in the
/// same change: the slot stays the lead's, never filled under it.
#[test]
fn a_helpers_end_that_wakes_its_lead_leaves_it_the_slot() {
    let mut s = scene(1);
    let (lead, _) = s.worker("Leads");
    let scout = s.scout();
    let helper = s.helper(&lead, Some(&scout));
    s.run(&lead);
    s.run(&helper);
    s.w.ok(World::agent(&lead), command("thread.wait_helpers", json!({ "helpers": [helper] })));
    s.end(&lead);
    let job = s.job(&helper, false);
    s.end(&helper);
    assert!(s.thread(&lead).waits_on_helpers.contains(&helper) && s.thread(&lead).queued.is_empty(), "the premise: still waiting, its helper's job runs");
    let (next, filed) = s.task("Next", true);
    assert_eq!(dispatched(&filed), vec![], "the premise: the lead's slot is held");

    let ended = s.end_job(&job);
    assert_eq!(s.thread(&lead).state, ThreadState::Running, "resumed as its helper settled");
    assert_eq!(dispatched(&ended), vec![], "the slot is the lead's");
    assert_eq!(s.claimer(&next), None);
    assert_eq!(s.used(), 1);
}

/// A Hive thread that stops a job mid-turn places what that frees itself:
/// the hub starts nothing under it, and its turn's end does.
#[test]
fn a_hive_turn_that_stops_a_job_places_the_freed_slot_itself() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Holds the slot");
    let job = s.job(&worker, false);
    let (next, _) = s.task("Next", true);
    let hive = s.hive.clone();
    s.run(&hive);
    let stopped = s.w.ok(World::agent(&hive), command("job.stop", json!({ "job": job })));
    assert!(s.w.store.find::<Job>(job.as_str()).unwrap().unwrap().state.ended(), "the premise: a job not yet started ends as it is stopped");
    assert_eq!(dispatched(&stopped), vec![]);
    assert_eq!(dispatched(&s.end(&hive)).len(), 1);
    assert!(s.claimer(&next).is_some());
}

/// Work held past a turn that failed ends: nothing starts in its place, as
/// nothing does as such a turn ends.
#[test]
fn work_ending_after_a_failed_turn_starts_nothing() {
    let mut s = scene(1);
    let (worker, item) = s.worker("Fails");
    s.run(&worker);
    s.holds_work(&worker, true);
    s.end_as(&worker, HowEnded::Failed);
    let (next, filed) = s.task("Next", true);
    assert_eq!(dispatched(&filed), vec![], "the premise: its background work holds the slot");
    assert_eq!(dispatched(&s.holds_work(&worker, false)), vec![], "a role that may be down takes no more");
    assert_eq!(s.claimer(&next), None);
    assert_eq!(s.used(), 0, "the slot is free all the same");
    assert!(s.stalled(&item));
}

// ------------------------------------------- 6. about to be woken, or not

/// What waits for the role is started only once the worker its job woke has
/// had its turn, which starts at once.
fn then_its_turn_comes_first(s: &mut Scene, worker: &ThreadId, next: &ItemId) {
    let row = s.thread(worker);
    assert!(matches!(row.state, ThreadState::Warm) && row.queued.first().is_some_and(|m| !m.job_ended.is_empty()), "the premise: warm, its job's end at the head of its queue: {row:?}");
    assert_eq!(s.claimer(next), None, "its slot is not given away");
    assert_eq!(s.used(), 1, "and is counted as its own");
    assert_eq!(s.wants(worker), Output::Started, "never kept waiting for the slot it holds");
    s.taken(worker);
    let over = s.end(worker);
    assert_eq!(dispatched(&over), vec![(next.to_string(), "slot_freed".to_owned())], "its turn over, the slot is filled");
    assert_eq!(s.used(), 1);
}

/// An item that waited on the very job is woken by its end, in the change
/// that wakes the worker: it does not take the worker's slot.
#[test]
fn an_item_the_jobs_end_readies_does_not_take_the_woken_workers_slot() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Runs the suite");
    let job = s.job(&worker, true);
    let mut file = item_under(&s.outcome, "After the suite");
    file.holder = Some(Holder::Agent { role: Some(s.workhorse.clone()) });
    file.auto_dispatch = Some(true);
    file.waits_on = vec![NewWait { on: WaitOn::Event { pattern: format!("job.ended:{job}") }, stuck_after: None, when: None, on_skip: Default::default() }];
    let (next, _) = s.w.file(s.w.member(), file);
    assert_eq!(s.w.item(&next).open_waits().count(), 1, "the premise: it waits on the job");

    let ended = s.end_job(&job);
    assert!(events_of(&ended.events, EventKind::WakeFired).iter().any(|e| e.detail["item"] == next.as_str()), "the premise: woken in the same change");
    assert_eq!(s.w.item(&next).open_waits().count(), 0, "the premise: and ready");
    assert_eq!(dispatched(&ended), vec![]);
    then_its_turn_comes_first(&mut s, &worker, &next);
}

/// So too an item whose wait on another resolves while the worker is about
/// to be woken.
#[test]
fn an_item_readied_meanwhile_does_not_take_the_woken_workers_slot() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Runs the suite");
    let (first, _) = s.task("First", false);
    let mut file = item_under(&s.outcome, "After the first");
    file.holder = Some(Holder::Agent { role: Some(s.workhorse.clone()) });
    file.auto_dispatch = Some(true);
    file.waits_on = vec![waits_on_item(&first)];
    let (next, _) = s.w.file(s.w.member(), file);
    let job = s.job(&worker, true);
    s.end_job(&job);
    let closed = s.w.close(&first, "Done.");
    assert!(events_of(&closed.events, EventKind::ItemWaitResolved).iter().any(|e| e.row.id == next.as_str()), "the premise: its wait resolved");
    assert_eq!(dispatched(&closed), vec![]);
    then_its_turn_comes_first(&mut s, &worker, &next);
}

/// The job ends while the worker's turn still runs: its end waits, and as
/// the turn ends the slot is the worker's for the turn that takes it.
#[test]
fn a_job_that_ends_mid_turn_keeps_the_slot_past_that_turn() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Runs the suite");
    s.run(&worker);
    let job = s.job(&worker, true);
    let (next, _) = s.task("Next", true);
    assert_eq!(dispatched(&s.end_job(&job)), vec![]);
    assert_eq!(s.thread(&worker).state, ThreadState::Running, "the premise: its turn runs on");
    let over = s.end(&worker);
    assert_eq!(dispatched(&over), vec![], "a turn's end frees no slot its next turn needs");
    then_its_turn_comes_first(&mut s, &worker, &next);
}

/// Before the turn is asked for (the hub gathers a job's end for a moment),
/// whatever else starts a dispatch finds the slot taken.
#[test]
fn nothing_filed_or_closed_meanwhile_takes_a_woken_workers_slot() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Runs the suite");
    let (aside, _) = s.task("Aside", false);
    let job = s.job(&worker, true);
    s.end_job(&job);
    s.w.pass(1_000);
    let (next, filed) = s.task("Next", true);
    assert_eq!(dispatched(&filed), vec![], "filed meanwhile");
    assert_eq!(dispatched(&s.w.close(&aside, "Not needed.")), vec![], "another closed meanwhile");
    then_its_turn_comes_first(&mut s, &worker, &next);
}

/// Behind a message put back after its turn failed, a job's end is not at
/// the head of the queue: it keeps no slot.
#[test]
fn a_message_put_back_after_a_failed_turn_keeps_no_slot() {
    let mut s = scene(1);
    let (worker, item) = s.worker("Put back");
    let job = s.job(&worker, true);
    let mut back = SteerFolded::plain(worker.clone(), "Go on".into(), Actor::Hub, Vec::new(), None);
    (back.front, back.failed) = (true, true);
    s.w.hub(Command::HubSteerFolded(back)).unwrap();
    let (next, _) = s.task("Next", true);
    assert_eq!(s.used(), 1, "the premise: its live job holds the slot");

    let ended = s.end_job(&job);
    let queued = s.thread(&worker).queued;
    assert!(queued.len() == 2 && queued[0].id.starts_with("failed-") && !queued[1].job_ended.is_empty(), "the premise: {queued:?}");
    assert_eq!(dispatched(&ended), vec![(next.to_string(), "job_ended".to_owned())]);
    assert_eq!(s.used(), 1, "the new worker's slot alone");
    assert!(s.stalled(&item));
}

/// A worker the hub's dispatch started keeps its slot once its first turn
/// failed before its opening was handed over, for as long as it holds its
/// claim (a role that cannot run never burns through its backlog), and
/// gives it back as that claim is taken.
#[test]
fn a_dispatched_worker_that_could_not_start_keeps_its_slot_until_its_claim_is_taken() {
    let mut s = scene(1);
    let (item, _) = s.task("Could not start", false);
    let (project, workhorse, hive) = (s.project.clone(), s.workhorse.clone(), s.hive.clone());
    s.w.ok(World::agent(&hive), command("item.batch", json!({ "project": project, "action": "dispatch", "items": [item], "role": workhorse })));
    let worker = s.claimer(&item).expect("started");
    assert_eq!(s.used(), 1, "its first turn still to come");
    assert_eq!(s.wants(&worker), Output::Started);
    s.end_as(&worker, HowEnded::Failed);
    let row = s.thread(&worker);
    assert!(row.queued.len() == 1 && row.queued[0].id.starts_with("dispatch:"), "the premise: never handed over: {:?}", row.queued);
    assert_eq!(s.used(), 1, "held while its failed claim lasts");
    s.w.ok(World::agent(&hive), command("item.batch", json!({ "project": project, "action": "reclaim", "items": [item] })));
    assert_eq!(s.claimer(&item), None, "the premise: taken back, for no one yet");
    assert_eq!(s.used(), 0, "given back with its claim");
}

/// What a cancelled wait for a turn leaves queued rests there: it keeps no
/// slot.
#[test]
fn a_message_left_by_a_cancelled_wait_keeps_no_slot() {
    let mut s = scene(1);
    let (worker, _) = s.worker("Cancelled");
    let job = s.job(&worker, true);
    let other = s.w.thread_in(&s.project, &s.workhorse, "Runs");
    s.run(&other);
    s.end_job(&job);
    s.w.pass(1_000);
    assert!(matches!(s.wants(&worker), Output::Queued { .. }), "the premise: the role is full");
    assert_eq!(s.used(), 2);
    s.w.ok(s.w.member(), Command::QueueCancel(OnQueued { who: Runner::Thread { thread: worker.clone() } }));
    let row = s.thread(&worker);
    assert!(row.state == ThreadState::Asleep && row.queued.len() == 1 && row.wait_cancelled_at.is_some_and(|at| row.queued[0].at <= at), "the premise: at rest, the message still queued: {row:?}");
    assert_eq!(s.used(), 1, "the running one alone");

    let (next, filed) = s.task("Next", true);
    assert_eq!(dispatched(&filed), vec![]);
    assert_eq!(dispatched(&s.end(&other)), vec![(next.to_string(), "slot_freed".to_owned())]);
}

/// A job of one role's worker whose end wakes a worker of another role: the
/// first role's slot is filled at once, the second's stays its worker's.
#[test]
fn a_jobs_end_frees_one_roles_slot_while_it_wakes_anothers_worker() {
    let mut s = scene(1);
    let scope = Scope::Project { project: s.project.clone() };
    let reviewer = s.w.role("Reviewer", |r| {
        r.scope = scope;
        r.at_once = Some(1);
    });
    let held_for = |s: &mut Scene, title: &str, role: &RoleId, auto: bool| -> ItemId {
        let mut file = item_under(&s.outcome, title);
        file.holder = Some(Holder::Agent { role: Some(role.clone()) });
        file.auto_dispatch = Some(auto);
        s.w.file(s.w.member(), file).0
    };
    // The reviewer leads; its helper is a workhorse with a claim of its own.
    let lead = s.w.thread_in(&s.project, &reviewer, "Leads");
    let review = held_for(&mut s, "Review", &reviewer, false);
    s.claim(&lead, &review);
    s.run(&lead);
    s.end(&lead);
    let workhorse = s.workhorse.clone();
    let helper = s.helper(&lead, Some(&workhorse));
    let build = held_for(&mut s, "Build", &workhorse, false);
    s.claim(&helper, &build);
    s.run(&helper);
    s.end(&helper);

    // The lead asks for a job on its helper; Hive's yes starts it, and its
    // end wakes the lead.
    let start = Command::JobStart(JobStart {
        secret_ask: None,
        secrets: Default::default(),
        id: None,
        thread: helper.clone(),
        command: "cargo test --locked".into(),
        place: None,
        sandbox: Some(JobSandbox::default()),
        notify_on_end: Some(true),
        node: None,
        folder: None,
        if_allowed: false,
    });
    let ask = match s.w.ok(World::agent(&lead), start).output {
        Output::Raised { ask } => ask,
        other => panic!("the premise: a job on another thread is asked, {other:?}"),
    };
    let yes = Command::AskAnswer(AskAnswer {
        retention_sources: Default::default(),
        note_files: Vec::new(),
        note_stored: Vec::new(),
        note_refs: Vec::new(),
        kept_files: Vec::new(),
        ask: ask.id.clone(),
        part: ask.parts[0].id.clone(),
        value: AnswerValue::Yes,
        through: "the app".into(),
        note: String::new(),
        expect_rev: None,
    });
    let hive = s.hive.clone();
    s.w.ok(World::agent(&hive), yes);
    let kept = match &s.w.ask(&ask.id).parts[0].spec {
        PartSpec::Change { of: Some(ChangeOf::Setting { command }), .. } => (**command).clone(),
        other => panic!("{other:?}"),
    };
    let envelope = Envelope::new(format!("setting-approved:{}:{}", ask.id, ask.parts[0].id), Actor::Hub, kept);
    let job: JobId = made(&s.w.store.apply(&envelope, s.w.now).unwrap());
    // The lead takes the word of Hive's yes in a turn, and rests again.
    s.run(&lead);
    s.end(&lead);
    assert!(s.thread(&lead).state == ThreadState::Warm && s.thread(&lead).queued.is_empty(), "the premise: at rest");
    let row = s.w.store.find::<Job>(job.as_str()).unwrap().unwrap();
    assert_eq!((&row.thread, row.notify_thread.as_ref()), (&helper, Some(&lead)), "the premise: its end wakes the other role's worker");

    let next_build = held_for(&mut s, "Next build", &workhorse, true);
    let next_review = held_for(&mut s, "Next review", &reviewer, true);
    assert_eq!((s.claimer(&next_build), s.claimer(&next_review)), (None, None), "the premise: both roles are full");

    let ended = s.end_job(&job);
    assert!(s.thread(&lead).queued.first().is_some_and(|m| !m.job_ended.is_empty()), "the premise: the lead is told");
    assert_eq!(dispatched(&ended), vec![(next_build.to_string(), "job_ended".to_owned())], "the build's slot is filled at once, the review's is not");
    assert_eq!(s.claimer(&next_review), None);
    assert_eq!(s.wants(&lead), Output::Started);
}
