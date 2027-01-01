//! What a thread's tool call is told when the record refused it for what
//! stands already: a helper claiming the item its parent holds, and a job or
//! thread run next that left the queue.
//!
//! The record refuses both, so nothing of either is written: no holder,
//! lease, activity, event or revision moves. Only the answer changes here,
//! and only for the tool call itself: `thread_create` with `claim_item` is
//! another command, and is refused as it was.

use pill_proto::command::{ItemClaim, OnQueued};
use pill_proto::{Command, Item, Job, JobState, Rejected, RowKind, Runner, Thread, ThreadId, ThreadState};
use pill_record::{SqliteStore, StoreError};
use serde_json::{json, Value};

use crate::record::Record;

/// A call whose refusal may be answered by what stands.
pub(crate) enum Asked {
    Claim(ItemClaim),
    RunNext(OnQueued),
}

impl Asked {
    /// The call, if it is one of these; none for any other command, or
    /// arguments that do not read as it.
    pub(crate) fn of(command: &str, arguments: &Value) -> Option<Asked> {
        if !matches!(command, "item.claim" | "queue.run_next") {
            return None;
        }
        match crate::tool_args::command(command, arguments.clone()) {
            Ok(Command::ItemClaim(claim)) => Some(Asked::Claim(claim)),
            Ok(Command::QueueRunNext(on)) => Some(Asked::RunNext(on)),
            _ => None,
        }
    }

    /// What `caller` is told instead of `rejected`: an answer, or a refusal,
    /// `rejected` itself wherever nothing better may be said (a read that
    /// failed too).
    pub(crate) async fn settle(self, record: &Record, caller: &ThreadId, rejected: Rejected) -> Result<Value, Rejected> {
        let (thread, refused) = (caller.clone(), rejected.clone());
        let read = record.read_fast(move |store| self.stands(store, &thread, &refused)).await;
        match read {
            Ok(Some(told)) => told,
            _ => Err(rejected),
        }
    }

    fn stands(&self, store: &SqliteStore, caller: &ThreadId, rejected: &Rejected) -> Result<Option<Result<Value, Rejected>>, StoreError> {
        match (self, rejected) {
            (Asked::Claim(claim), Rejected::Conflict { reason }) => Ok(covered(store, caller, claim, reason)?.map(Ok)),
            // The queue's own word alone: a runner the record kept from the
            // caller is refused as no thread or no job, and stays so.
            (Asked::RunNext(on), Rejected::NotFound { row }) if row.kind == RowKind::QueueEntry && row.id == on.who.key() => left_the_queue(store, caller, &on.who),
            _ => Ok(None),
        }
    }
}

/// A helper's claim, for itself, of the item its parent holds the live claim
/// of: covered already. Whether it is one (its parent's, live, the item open)
/// the record decided, by the words it refused it in; any other conflict is
/// told as it is.
fn covered(store: &SqliteStore, caller: &ThreadId, claim: &ItemClaim, reason: &str) -> Result<Option<Value>, StoreError> {
    if claim.thread.as_ref().is_some_and(|named| named != caller) {
        return Ok(None);
    }
    let Some(held) = store.find::<Item>(claim.item.as_str())?.and_then(|item| item.claim) else { return Ok(None) };
    Ok(reason.starts_with(&pill_record::covered_by_parent(&held.thread)).then(|| json!({ "ok": true, "covered_by": held.thread })))
}

/// How what `who` names stands, once the queue has no entry of it for the
/// caller: running already, or a conflict naming its state. `None` (told as
/// no entry, word for word) for one the caller may not read, as its own
/// reads have it, for one not there, and for one that does wait: its entry
/// is for room kept from the caller, never told of here.
fn left_the_queue(store: &SqliteStore, caller: &ThreadId, who: &Runner) -> Result<Option<Result<Value, Rejected>>, StoreError> {
    let Some(caller) = store.find::<Thread>(caller.as_str())? else { return Ok(None) };
    let running = || Ok(Some(Ok(json!({ "ok": true, "already_running": true }))));
    match who {
        Runner::Job { job } => {
            let Some(row) = store.find::<Job>(job.as_str())? else { return Ok(None) };
            let sight = crate::reads::sight_among_bounded(store, &caller, [row.thread.clone()])?;
            if crate::reads::may_read_job_in(store, &sight, &row.thread, job)?.is_err() {
                return Ok(None);
            }
            let state = match row.state {
                JobState::Queued => return Ok(None),
                JobState::Running => return running(),
                JobState::Done => "done",
                JobState::Failed => "failed",
                JobState::Stopped => "stopped",
            };
            Ok(Some(Err(Rejected::conflict(format!("job {job} is already {state}, not queued")))))
        }
        Runner::Thread { thread } => {
            let Some(row) = store.find::<Thread>(thread.as_str())? else { return Ok(None) };
            if !crate::reads::sight_among_bounded(store, &caller, [thread.clone()])?.sees_thread(&row) {
                return Ok(None);
            }
            match row.state {
                ThreadState::Queued => Ok(None),
                ThreadState::Running => running(),
                state => Ok(Some(Err(Rejected::conflict(format!("thread {thread} is {}, not queued", state.as_str()))))),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::{Actor, Applied, Envelope, ItemId, Millis, Output, ProjectId, RowRef};
    use pill_record::RecordStore;

    const NOW: Millis = 1_800_000_000_000;
    const GHOST_JOB: &str = "job_01JD0000000000000000000000";
    const GHOST_THREAD: &str = "thr_01JD0000000000000000000000";

    struct World {
        store: SqliteStore,
        me: Actor,
        now: Millis,
        sent: u32,
    }

    fn agent(thread: &ThreadId) -> Actor {
        Actor::Thread { thread: thread.clone() }
    }

    fn made(applied: Applied) -> String {
        match applied.output {
            Output::Created { row } => row.id,
            Output::Filed { item, .. } => item.to_string(),
            other => panic!("made no row: {other:?}"),
        }
    }

    impl World {
        fn new() -> World {
            let mut store = SqliteStore::in_memory().unwrap();
            let member = store.init("A workspace", "Its owner", NOW).unwrap();
            World { store, me: Actor::Member { member }, now: NOW, sent: 0 }
        }

        fn send(&mut self, by: &Actor, name: &str, args: Value) -> Result<Applied, Rejected> {
            self.sent += 1;
            let command = crate::tool_args::command(name, args).unwrap_or_else(|err| panic!("{name}: {err}"));
            self.store.apply(&Envelope::new(format!("c{}", self.sent), by.clone(), command), self.now)
        }

        fn ok(&mut self, by: &Actor, name: &str, args: Value) -> Applied {
            self.send(by, name, args).unwrap_or_else(|why| panic!("{name}: {why:?}"))
        }

        /// A project, sealed in a compartment of its own when `sealed`.
        fn project(&mut self, name: &str, sealed: bool) -> ProjectId {
            let me = self.me.clone();
            let project = made(self.ok(&me, "project.create", json!({ "name": name })));
            if sealed {
                let vault = made(self.ok(&me, "compartment.create", json!({ "name": format!("{name} vault"), "sealed": true })));
                self.ok(&me, "project.set_compartment", json!({ "project": project, "compartment": vault }));
            }
            project.parse().unwrap()
        }

        fn thread(&mut self, project: &ProjectId, title: &str) -> ThreadId {
            let me = self.me.clone();
            made(self.ok(&me, "thread.create", json!({ "project": project, "title": title }))).parse().unwrap()
        }

        fn helper(&mut self, of: &ThreadId, project: &ProjectId, title: &str) -> ThreadId {
            made(self.ok(&agent(of), "thread.create", json!({ "project": project, "title": title, "parent": { "thread": of, "as": "helper" } }))).parse().unwrap()
        }

        fn job(&mut self, thread: &ThreadId, state: Option<&str>) -> String {
            let me = self.me.clone();
            let job = made(self.ok(&me, "job.start", json!({ "thread": thread, "command": "make check" })));
            let states: &[&str] = match state {
                None => &[],
                Some("running") => &["running"],
                Some(end) => &["running", end],
            };
            for state in states {
                self.ok(&Actor::Hub, "hub.job_state", json!({ "job": job, "state": state }));
            }
            job
        }

        /// Everything a claim could have moved.
        fn snapshot(&self, item: &ItemId) -> Value {
            json!([self.store.revision(), self.store.find::<Item>(item.as_str()).unwrap(), self.store.all::<Thread>().unwrap()])
        }

        /// The call as a tool's is answered: sent to the record, and what
        /// its refusal is answered by, beside the refusal itself.
        fn call(&mut self, caller: &ThreadId, name: &str, args: Value) -> (Rejected, Option<Result<Value, Rejected>>) {
            let refused = self.send(&agent(caller), name, args.clone()).expect_err("the record refuses it");
            let told = Asked::of(name, &args).and_then(|asked| asked.stands(&self.store, caller, &refused).unwrap());
            (refused, told)
        }
    }

    fn by_job(job: &str) -> Value {
        json!({ "who": { "kind": "job", "job": job } })
    }

    fn by_thread(thread: &str) -> Value {
        json!({ "who": { "kind": "thread", "thread": thread } })
    }

    /// A helper, at any depth, claiming its parent's item is told it is
    /// covered, and nothing moves; anyone else's refusal, a claim for
    /// another thread and `thread.create` with `claim_item` are as they
    /// were, and a lapsed claim is taken over as before.
    #[test]
    fn a_helpers_claim_of_its_parents_item_is_covered_and_moves_nothing() {
        let mut w = World::new();
        let me = w.me.clone();
        let project = w.project("Launch", false);
        let (parent, other) = (w.thread(&project, "Writer"), w.thread(&project, "Another"));
        let item: ItemId = made(w.ok(&me, "item.file", json!({ "project": project, "title": "Write the notes", "holder": { "kind": "agent" } }))).parse().unwrap();
        w.ok(&agent(&parent), "item.claim", json!({ "item": item, "lease": 600_000 }));
        let helper = w.helper(&parent, &project, "Review");
        let deeper = w.helper(&helper, &project, "Review the review");
        w.now += 60_000;

        let before = w.snapshot(&item);
        for caller in [&helper, &deeper] {
            for args in [json!({ "item": item }), json!({ "item": item, "lease": 3_600_000 }), json!({ "item": item, "thread": caller })] {
                let (_, told) = w.call(caller, "item.claim", args);
                assert_eq!(told, Some(Ok(json!({ "ok": true, "covered_by": parent }))));
            }
        }
        // For another thread: no claim of the helper's own to cover.
        let (refused, told) = w.call(&helper, "item.claim", json!({ "item": item, "thread": other }));
        assert_eq!(told, None, "{refused:?}");
        // No helper of its holder.
        let (refused, told) = w.call(&other, "item.claim", json!({ "item": item }));
        assert!(matches!(refused, Rejected::ClaimConflict { .. }) && told.is_none(), "{refused:?}");
        // The helper's own helper started on it.
        let (refused, told) = w.call(&helper, "thread.create", json!({ "project": project, "title": "Takes it", "claim_item": item }));
        assert!(matches!(&refused, Rejected::Conflict { reason } if reason.starts_with(&pill_record::covered_by_parent(&parent))) && told.is_none(), "{refused:?}");
        assert_eq!(w.snapshot(&item), before, "no holder, lease, activity, thread or revision moved");

        // Another conflict of the helper's own is told as it is.
        let parked = made(w.ok(&me, "item.file", json!({ "project": project, "title": "Later", "holder": { "kind": "agent" } })));
        w.ok(&agent(&parent), "item.claim", json!({ "item": parked }));
        w.ok(&agent(&parent), "item.close", json!({ "item": parked, "proof": { "kind": "manual", "note": "Done" } }));
        let (refused, told) = w.call(&helper, "item.claim", json!({ "item": parked }));
        assert!(matches!(refused, Rejected::Conflict { .. }) && told.is_none(), "{refused:?}");

        // Its lease lapsed: the helper takes it, as before.
        w.now += 600_000;
        w.ok(&agent(&helper), "item.claim", json!({ "item": item }));
        assert_eq!(w.store.find::<Item>(item.as_str()).unwrap().unwrap().claim.map(|claim| claim.thread), Some(helper));
    }

    /// A job or a thread the caller sees that waits no more is told by its
    /// state: running, as done already; anything else, as a conflict.
    #[test]
    fn what_left_the_queue_is_told_by_its_state() {
        let mut w = World::new();
        let me = w.me.clone();
        let project = w.project("Launch", false);
        let (caller, peer) = (w.thread(&project, "Caller"), w.thread(&project, "Peer"));
        let running = w.job(&peer, Some("running"));
        let revision = w.store.revision();
        let (_, told) = w.call(&caller, "queue.run_next", by_job(&running));
        assert_eq!(told, Some(Ok(json!({ "ok": true, "already_running": true }))));
        assert_eq!(w.store.revision(), revision, "nothing moved");
        for state in ["done", "failed", "stopped"] {
            let job = w.job(&peer, Some(state));
            let (_, told) = w.call(&caller, "queue.run_next", by_job(&job));
            assert_eq!(told, Some(Err(Rejected::conflict(format!("job {job} is already {state}, not queued")))));
        }

        let idle = w.store.find::<Thread>(peer.as_str()).unwrap().unwrap().state;
        let (_, told) = w.call(&caller, "queue.run_next", by_thread(peer.as_str()));
        assert_eq!(told, Some(Err(Rejected::conflict(format!("thread {peer} is {}, not queued", idle.as_str())))));
        w.ok(&me, "thread.archive", json!({ "thread": peer }));
        let (_, told) = w.call(&caller, "queue.run_next", by_thread(peer.as_str()));
        assert_eq!(told, Some(Err(Rejected::conflict(format!("thread {peer} is archived, not queued")))));
    }

    /// The sealed oracle: whatever the caller may not see, in any state, is
    /// refused word for word as what is not there, either way across the
    /// wall; and so it is even were the record to refuse it as the queue
    /// does. One that waits, or that the caller sees but may not read, is
    /// left as the record refused it.
    #[test]
    fn what_the_caller_may_not_see_reads_as_what_is_not_there() {
        let mut w = World::new();
        let (open, sealed) = (w.project("Launch", false), w.project("Client", true));
        let (outside, inside) = (w.thread(&open, "Outside"), w.thread(&sealed, "Inside"));
        for (caller, hidden) in [(&outside, &inside), (&inside, &outside)] {
            let mut kept: Vec<(Value, String, &str, Value)> = vec![(by_thread(hidden.as_str()), hidden.to_string(), GHOST_THREAD, by_thread(GHOST_THREAD))];
            for state in [None, Some("running"), Some("done"), Some("failed"), Some("stopped")] {
                let job = w.job(hidden, state);
                kept.push((by_job(&job), job, GHOST_JOB, by_job(GHOST_JOB)));
            }
            for (args, id, ghost, missing) in kept {
                let (refused, told) = w.call(caller, "queue.run_next", args.clone());
                assert_eq!(told, None, "{id}");
                let (none, told) = w.call(caller, "queue.run_next", missing);
                assert_eq!(told, None, "{ghost}");
                assert_eq!(crate::tools::refusal(&refused).replace(&id, "<id>"), crate::tools::refusal(&none).replace(ghost, "<id>"));
                let Some(Asked::RunNext(on)) = Asked::of("queue.run_next", &args) else { panic!("{args}") };
                let as_unqueued = Rejected::not_found(RowRef::new(RowKind::QueueEntry, on.who.key()));
                assert_eq!(Asked::RunNext(on).stands(&w.store, caller, &as_unqueued).unwrap(), None, "{id}: the caller's own sight holds it too");
            }
        }

        // Seen, but another project's to read; and one that waits.
        let other = w.project("Another", false);
        let peer = w.thread(&other, "Elsewhere");
        let theirs = w.job(&peer, Some("running"));
        let (_, told) = w.call(&outside, "queue.run_next", by_job(&theirs));
        assert_eq!(told, None, "no job this thread may read");
        let waits = w.job(&outside, None);
        let Some(Asked::RunNext(on)) = Asked::of("queue.run_next", &by_job(&waits)) else { panic!() };
        let unqueued = Rejected::not_found(RowRef::new(RowKind::QueueEntry, on.who.key()));
        assert_eq!(Asked::RunNext(on).stands(&w.store, &outside, &unqueued).unwrap(), None, "it waits: never said not to");
    }

    /// A thread the caller sees, queued for a resource kept from the caller,
    /// is refused by the record itself as no entry, and stays refused so,
    /// byte for byte: neither that it waits nor what for is told. So is one
    /// of another project's, as not its to run next, with no more said. Its
    /// project's Hive, which sees the resource, runs it next.
    #[test]
    fn a_seen_thread_queued_for_hidden_room_stays_refused_as_no_entry() {
        let mut w = World::new();
        let me = w.me.clone();
        let (launch, other) = (w.project("Launch", false), w.project("Another", false));
        let role = made(w.ok(&me, "role.create", json!({ "scope": { "kind": "project", "project": launch }, "name": "Printer", "at_once": 1 })));
        // A member names no role: the project's Hive starts its threads in one.
        let hive = agent(&w.thread(&launch, "Hive"));
        let printer = |w: &mut World, title: &str| -> ThreadId { made(w.ok(&hive, "thread.create", json!({ "project": launch, "title": title, "role": role }))).parse().unwrap() };
        let (busy, waiter) = (printer(&mut w, "Busy"), printer(&mut w, "Waiter"));
        for thread in [&busy, &waiter] {
            w.ok(&Actor::Hub, "hub.turn_wanted", json!({ "thread": thread }));
        }
        // Its turn waits for its role's room, then for the project's plotter.
        let plotter = made(w.ok(&me, "resource.add", json!({ "name": "The launch plotter", "at_once": 1, "reach": { "projects": { "kind": "only", "projects": [launch] }, "threads": { "kind": "none" } } })));
        w.ok(&agent(&busy), "resource.take", json!({ "resource": plotter }));
        w.ok(&me, "queue.move", json!({ "who": { "kind": "thread", "thread": waiter }, "to": { "kind": "resource", "resource": plotter } }));
        assert_eq!(w.store.find::<Thread>(waiter.as_str()).unwrap().unwrap().state, ThreadState::Queued, "the premise: it waits");

        let no_entry = Rejected::not_found(RowRef::new(RowKind::QueueEntry, Runner::Thread { thread: waiter.clone() }.key()));
        let outside: ThreadId = made(w.ok(&me, "thread.create", json!({ "title": "Outside projects" }))).parse().unwrap();
        let elsewhere = w.thread(&other, "Elsewhere");
        for (caller, manages) in [(outside, true), (elsewhere, false)] {
            let row = w.store.find::<Thread>(caller.as_str()).unwrap().unwrap();
            let sight = crate::reads::sight_among_bounded(&w.store, &row, [waiter.clone()]).unwrap();
            assert!(sight.sees_thread(&w.store.find::<Thread>(waiter.as_str()).unwrap().unwrap()), "the premise: it sees the thread");
            let revision = w.store.revision();
            let (refused, told) = w.call(&caller, "queue.run_next", by_thread(waiter.as_str()));
            assert_eq!(told, None, "nothing better is said");
            match manages {
                true => assert_eq!(crate::tools::refusal(&refused), crate::tools::refusal(&no_entry)),
                false => assert!(matches!(&refused, Rejected::NotAllowed { reason } if !reason.contains("plotter")), "{refused:?}"),
            }
            assert_eq!(w.store.revision(), revision, "nothing moved");
        }

        // The resource alone kept it from them.
        let discussion = w.thread(&launch, "Another discussion with Hive");
        assert_eq!(w.ok(&agent(&discussion), "queue.run_next", by_thread(waiter.as_str())).output, Output::Done);
    }

    /// Through the tool call itself: the answers are the call's whole
    /// content, a refusal its error, and a ghost's error is the record's.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn the_tool_call_is_answered_so() {
        let dir = std::env::temp_dir().join(format!("pill-hub-refused-calls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = std::sync::Arc::new(crate::ManualClock::at(NOW));
        let config = crate::Config::at(&dir);
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner };
        let make = async |by: &Actor, name: &str, args: Value| made(hub.way.send(by.clone(), None, name, args, vec![]).await.unwrap_or_else(|why| panic!("{name}: {why:?}")));
        let project = make(&me, "project.create", json!({ "name": "Launch" })).await;
        let parent: ThreadId = make(&me, "thread.create", json!({ "project": project, "title": "Writer" })).await.parse().unwrap();
        let helper: ThreadId = make(&agent(&parent), "thread.create", json!({ "project": project, "title": "Review", "parent": { "thread": parent, "as": "helper" } })).await.parse().unwrap();
        let item = make(&me, "item.file", json!({ "project": project, "title": "Write the notes", "holder": { "kind": "agent" }, "auto_dispatch": false })).await;
        let (_, error) = hub.tools.run_for_socket(&parent, false, "item.claim", json!({ "item": item }), "c1".into()).await;
        assert_eq!(error, None);
        let row = async || {
            let item = item.clone();
            hub.record.read(move |store| store.find::<Item>(&item)).await.unwrap().unwrap()
        };
        let before = row().await;

        let (said, error) = hub.tools.run_for_socket(&helper, false, "item.claim", json!({ "item": item }), "c2".into()).await;
        assert_eq!((serde_json::from_str::<Value>(&said).unwrap(), error), (json!({ "ok": true, "covered_by": parent }), None));
        assert_eq!(row().await, before, "the item as it was");

        // Offered to a thread outside projects (and a Hive), never a worker.
        let mut outside = Vec::new();
        for title in ["Caller", "Peer"] {
            let create = crate::tool_args::command("thread.create", json!({ "title": title })).unwrap();
            let id = made(hub.record.apply(Envelope::new(format!("refused-calls-{title}"), me.clone(), create)).await.unwrap());
            outside.push(ThreadId::parse(&id).unwrap());
        }
        let (caller, peer) = (&outside[0], &outside[1]);
        let (said, error) = hub.tools.run_for_socket(caller, false, "queue.run_next", by_thread(peer.as_str()), "c3".into()).await;
        assert!(said.is_empty() && error.as_deref().is_some_and(|why| why.starts_with(&format!("thread {peer} is ")) && why.contains(", not queued")), "{error:?}");
        let (said, error) = hub.tools.run_for_socket(caller, false, "queue.run_next", by_job(GHOST_JOB), "c4".into()).await;
        let missing = hub.way.send(agent(caller), None, "queue.run_next", by_job(GHOST_JOB), vec![]).await.unwrap_err();
        assert_eq!((said.as_str(), error), ("", Some(crate::tools::refusal(&missing))));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
