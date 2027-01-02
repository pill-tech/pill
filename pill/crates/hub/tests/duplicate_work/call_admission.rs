//! A busy hub says so at once (`hub_busy`), never by a node's thirty
//! seconds of silence; parked long polls never hold a short call out; a
//! read the hub may stop says where it stalled before the node gives up on
//! it, while a command is never cut short; and a change asked for again
//! under its idempotency key is made once.
//!
//! Run with `cargo test -p pill-hub --test duplicate_work call_admission::`.

use crate::common;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use common::*;
use pill_hub::tools::ToolLimits;
use pill_hub::{Config, Hub, ManualClock, ToolSurfaces};
use pill_proto::wire::{HubFrame, NodeFrame, ToolCallFrame, ToolResult};
use pill_proto::{NodeId, ThreadId};
use pill_record::RecordStore;
use serde_json::{json, Value};

/// The machine every hub here has, and the key it says hello with.
const NODE: &str = "nod_01JD0000000000000000000061";
const NODE_KEY: &str = "the-key-of-the-busy-node";

struct World {
    scratch: Scratch,
    clock: std::sync::Arc<ManualClock>,
    hub: Hub,
    member: Client,
    node: StandIn,
    project: String,
}

async fn start(name: &str) -> World {
    start_with(name, |_| {}).await
}

/// [`start`], its hub's settings changed by `tune` first.
async fn start_with(name: &str, tune: impl FnOnce(&mut Config)) -> World {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = std::sync::Arc::new(ManualClock::at(1_900_000_000_000));
    let mut config = Config::at(&data);
    config.tick_ms = 50;
    config.tool_surface = ToolSurfaces::default();
    tune(&mut config);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    member.harness("a-harness");
    let node_id = NodeId::parse(NODE).unwrap();
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    let (project, _) = member.project_with("Work", json!({ "harness": "a-harness" }));
    let node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), NODE, NODE_KEY, &["a-harness"]).await;
    World { scratch, clock, hub, member, node, project }
}

/// The hub stopped and started again on the same record, its member and its
/// node back: no answer it kept in memory is left, only what the record has.
async fn restarted(w: World) -> World {
    let World { scratch, clock, hub, member, node, project } = w;
    let owner = hub.record.read(|store| Ok(store.all::<pill_proto::Member>()?.remove(0).id)).await.unwrap();
    node.close().await;
    drop(member);
    let config = (*hub.config).clone();
    hub.stop().await;
    let hub = Hub::start(config, clock.clone()).await.unwrap();
    let member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
    let node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), NODE, NODE_KEY, &["a-harness"]).await;
    World { scratch, clock, hub, member, node, project }
}

/// A thread in the project's workhorse role, its turn under way.
async fn worker(w: &mut World, title: &str) -> ThreadId {
    worker_in(w, title, None).await
}

/// [`worker`], working in `folder` when one is given.
async fn worker_in(w: &mut World, title: &str, folder: Option<&str>) -> ThreadId {
    let roles = w.member.get("rows", json!({ "kind": "role" }));
    let role = roles
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["row"]["scope"]["project"] == w.project && row["row"]["project_role"] == "workhorse"))
        .and_then(|row| row["row"]["id"].as_str())
        .expect("the project's workhorse role")
        .to_owned();
    w.member.done("role.update", json!({ "role": role, "harness": "a-harness" }));
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": title, "project": w.project, "role": role })).unwrap();
    create.folder = folder.map(str::to_owned);
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "a role's work".into(), hidden: false, scope: None });
    let applied = w.hub.record.apply(pill_proto::Envelope::new(format!("make-{title}"), pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the thread is made");
    let thread = match applied.output {
        pill_proto::Output::Created { row } => row.id,
        other => panic!("{other:?}"),
    };
    begin(w, &thread).await
}

/// A thread at Home, in no project, working in `folder`, its turn under way:
/// one that may steer any thread of work, and write to the member on a line.
async fn at_home(w: &mut World, title: &str, folder: &str) -> ThreadId {
    let thread = w.member.created("thread.create", json!({ "title": title, "harness": "a-harness", "folder": folder }));
    begin(w, &thread).await
}

/// Sends `thread` its first message, and has the node take its turn.
async fn begin(w: &mut World, thread: &str) -> ThreadId {
    let id = thread_id(thread);
    w.member.done("thread.send", json!({ "thread": thread, "text": "Begin" }));
    let turn = w
        .node
        .until("the thread's turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == id => Some(turn.id.clone()),
            _ => None,
        })
        .await;
    w.node.applied(&turn).await;
    id
}

/// A read that waits on the shared readers: a parity read over a whole
/// collection, read with the caller's whole sight (`reads::sight`).
fn shared_read() -> Value {
    json!({ "collection": "projects" })
}

fn frame(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

/// The answers to `calls`, however they come in.
async fn answers(w: &mut World, calls: &[&str]) -> HashMap<String, ToolResult> {
    let mut got: HashMap<String, ToolResult> = HashMap::new();
    w.node
        .until("the calls' answers", |frame| {
            if let HubFrame::ToolResult(result) = frame {
                if calls.contains(&result.call.as_str()) {
                    got.insert(result.call.clone(), result.clone());
                }
            }
            (got.len() == calls.len()).then_some(())
        })
        .await;
    got
}

async fn call(w: &mut World, id: &str, thread: &ThreadId, tool: &str, arguments: Value) -> Result<Value, String> {
    w.node.send(&frame(id, thread, tool, arguments)).await;
    let result = answers(w, &[id]).await.remove(id).unwrap();
    match result.error {
        Some(why) => Err(why),
        None => Ok(serde_json::from_str(&result.content).unwrap_or_else(|_| json!(result.content))),
    }
}

/// Lets the readers it holds go, once opened (or dropped).
struct Gate {
    open: std::sync::Mutex<bool>,
    turned: std::sync::Condvar,
}

impl Gate {
    /// Waits until the gate is opened, at most thirty seconds.
    fn pass(&self) {
        let mut open = self.open.lock().unwrap();
        let until = Instant::now() + Duration::from_secs(30);
        while !*open {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            open = self.turned.wait_timeout(open, left).unwrap().0;
        }
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.turned.notify_all();
    }
}

/// Every reader of the record, held until [`Held::release`].
struct Held {
    gate: std::sync::Arc<Gate>,
    reads: Vec<tokio::task::JoinHandle<()>>,
}

impl Held {
    /// Lets every reader go and waits for their reads to end.
    async fn release(mut self) {
        self.gate.open();
        for read in std::mem::take(&mut self.reads) {
            read.await.unwrap();
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.gate.open();
    }
}

/// Every shared reader of the record held, each known to be inside its
/// read before this returns: a read on the shared queue (a parity read's
/// caller's whole sight, `reads::sight`, as `record_rows` of the projects
/// reads it; a channel's or a filtered board read) waits behind them until
/// they are let go. A call's own gate (who its thread is), the parity
/// reads' bounded paths (`reply_formats`, `page_read`, `job_output`, ...)
/// and the record's other short reads go on the fast readers
/// (`Record::read_fast`) and never wait here.
async fn hold_readers(w: &World) -> Held {
    let gate = std::sync::Arc::new(Gate { open: std::sync::Mutex::new(false), turned: std::sync::Condvar::new() });
    let (inside, mut entered) = tokio::sync::mpsc::unbounded_channel::<()>();
    let reads = (0..w.hub.record.readers())
        .map(|_| {
            let (record, gate, inside) = (w.hub.record.clone(), gate.clone(), inside.clone());
            tokio::spawn(async move {
                record
                    .read(move |_| {
                        let _ = inside.send(());
                        gate.pass();
                        Ok(())
                    })
                    .await
                    .unwrap();
            })
        })
        .collect();
    for _ in 0..w.hub.record.readers() {
        tokio::time::timeout(Duration::from_secs(10), entered.recv()).await.ok().flatten().expect("every reader held");
    }
    Held { gate, reads }
}

/// The record's one writer held, known to be inside the hold before this
/// returns: every command sent after waits behind it until it is let go.
async fn hold_writer(w: &World) -> Held {
    let gate = std::sync::Arc::new(Gate { open: std::sync::Mutex::new(false), turned: std::sync::Condvar::new() });
    let (inside, mut entered) = tokio::sync::mpsc::unbounded_channel::<()>();
    let (record, held) = (w.hub.record.clone(), gate.clone());
    let hold = tokio::spawn(async move {
        record
            .maintain(move |_| {
                let _ = inside.send(());
                held.pass();
                Ok(())
            })
            .await
            .unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), entered.recv()).await.ok().flatten().expect("the writer held");
    Held { gate, reads: vec![hold] }
}

/// Whether the job's end still waits on `thread`, and how many of its
/// waiting `job-ended:` messages name the job.
async fn end_waits(w: &World, job: &str, thread: &ThreadId) -> (bool, usize) {
    let (job, thread) = (job.to_owned(), thread.clone());
    w.hub
        .record
        .read(move |store| {
            let row = store.find::<pill_proto::Job>(&job)?.expect("the job");
            let waits = store.job_end_waits(&row, &thread)?;
            let queued = store.find::<pill_proto::Thread>(thread.as_str())?.map(|t| serde_json::to_value(&t).unwrap()["queued"].clone()).unwrap_or_default();
            let naming = queued
                .as_array()
                .map(|queued| {
                    queued
                        .iter()
                        .filter(|m| m["id"].as_str().unwrap_or_default().starts_with(pill_record::JOB_ENDED_MSG))
                        .filter(|m| m["job_ended"].as_array().is_some_and(|ended| ended.iter().any(|e| e["job"] == job.as_str())))
                        .count()
                })
                .unwrap_or(0);
            Ok((waits, naming))
        })
        .await
        .unwrap()
}

fn busy(why: &str) -> Value {
    let busy: Value = serde_json::from_str(why).unwrap_or_else(|_| panic!("not JSON: {why}"));
    assert_eq!(busy["error"], "hub_busy", "{why}");
    assert_eq!(busy["phase"], "queue_wait", "{why}");
    let after = busy["retry_after_ms"].as_u64().unwrap_or_else(|| panic!("{why}"));
    assert!((250..=2_000).contains(&after), "{why}");
    busy
}

/// With every short call's turn taken, another is told the hub is busy
/// within its acquire timeout, far inside the node's thirty seconds; the
/// refusal is not kept, so the same call sent again once a turn is free is
/// done. Nothing is left in flight.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_past_the_hubs_turns_is_told_busy_at_once_and_done_when_sent_again() {
    let mut w = start("busy-short").await;
    let thread = worker(&mut w, "Busy").await;
    w.hub.tools.set_limits(ToolLimits { max_short_in_flight: 2, acquire_timeout: Duration::from_millis(100), ..ToolLimits::default() });
    let held = hold_readers(&w).await;
    w.node.send(&frame("s1", &thread, "record_rows", shared_read())).await;
    w.node.send(&frame("s2", &thread, "record_rows", shared_read())).await;
    wait("both turns taken", Duration::from_secs(5), || (w.hub.tools.active_calls() == 2).then_some(()));

    let asked = Instant::now();
    let why = call(&mut w, "s3", &thread, "reply_formats", json!({})).await.unwrap_err();
    assert!(asked.elapsed() < Duration::from_secs(2), "told at once, not after a wait: {:?}", asked.elapsed());
    let busy = busy(&why);
    assert_eq!(busy["tool"], "reply_formats");
    assert!(busy["in_flight"].as_u64() >= Some(2), "{busy}");
    let log = w.hub.tools.call_log_for_tests();
    assert!(log.iter().any(|line| line.starts_with("pill-hub: hub_busy reason=short_pool tool=reply_formats") && line.contains("cap=2")), "{log:?}");

    held.release().await;
    let done = answers(&mut w, &["s1", "s2"]).await;
    assert!(done.values().all(|result| result.error.is_none()), "{done:?}");
    // The same call again: done, not answered from the refusal.
    let again = call(&mut w, "s3", &thread, "reply_formats", json!({})).await;
    assert!(again.is_ok(), "{again:?}");
    wait("nothing in flight", Duration::from_secs(5), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    w.node.close().await;
    w.hub.stop().await;
}

/// Each answer that says nothing of the call (busy, or a read that was late)
/// goes under an id of its own, with the thread as its second part; the real
/// answer to the same call goes under the call's. A node that takes each id
/// once never passes over the real one as the busy one again
/// (itm_01MAG1TKSCJ538VP4VX1DKNATX).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_or_late_answer_never_goes_under_the_id_of_the_real_one() {
    let mut w = start("busy-ids").await;
    let thread = worker(&mut w, "Busy ids").await;
    w.hub.tools.set_limits(ToolLimits { max_short_in_flight: 1, acquire_timeout: Duration::from_millis(100), ..ToolLimits::default() });
    let held = hold_readers(&w).await;
    w.node.send(&frame("s1", &thread, "record_rows", shared_read())).await;
    wait("the one turn taken", Duration::from_secs(5), || (w.hub.tools.active_calls() == 1).then_some(()));

    let own = format!("tool-result:{thread}:s2");
    let mut passing = Vec::new();
    for _ in 0..2 {
        w.node.send(&frame("s2", &thread, "record_rows", shared_read())).await;
        let result = answers(&mut w, &["s2"]).await.remove("s2").unwrap();
        busy(result.error.as_deref().expect("busy"));
        passing.push(result.id);
    }
    held.release().await;
    let first = answers(&mut w, &["s1"]).await.remove("s1").unwrap();
    assert_eq!((first.id, first.error), (format!("tool-result:{thread}:s1"), None));

    // Late on a read: the same.
    w.hub.tools.set_read_deadline(Duration::from_millis(300));
    let held = hold_readers(&w).await;
    w.node.send(&frame("s2", &thread, "record_rows", shared_read())).await;
    let late = answers(&mut w, &["s2"]).await.remove("s2").unwrap();
    assert!(late.error.as_deref().is_some_and(|why| why.starts_with("hub tool timeout after 300ms")), "{late:?}");
    passing.push(late.id);
    held.release().await;

    for id in &passing {
        let ulid = id.strip_prefix(&format!("{own}:transient:")).unwrap_or_else(|| panic!("{id}"));
        assert!(ulid.len() == 26 && ulid.chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
        assert_eq!(id.split(':').nth(1).and_then(|part| ThreadId::parse(part).ok()), Some(thread.clone()), "{id}");
    }
    assert_eq!(passing.iter().collect::<std::collections::HashSet<_>>().len(), 3, "each its own: {passing:?}");

    // The same call once the hub has room, and sent again after it is
    // answered (a reconnect): the call's own id both times.
    w.hub.tools.set_read_deadline(Duration::from_secs(20));
    for _ in 0..2 {
        w.node.send(&frame("s2", &thread, "record_rows", shared_read())).await;
        let result = answers(&mut w, &["s2"]).await.remove("s2").unwrap();
        assert_eq!((result.id.as_str(), &result.error), (own.as_str(), &None));
    }
    w.node.close().await;
    w.hub.stop().await;
}

/// Long polls parked to their cap hold no short call out: a short call is
/// done at once beside them, and only another long poll is told busy.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parked_long_polls_never_hold_a_short_call_out() {
    let mut w = start("busy-long").await;
    let thread = worker(&mut w, "Parked").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    w.hub.tools.set_limits(ToolLimits { max_short_in_flight: 1, max_long_poll_in_flight: 2, acquire_timeout: Duration::from_millis(100), ..ToolLimits::default() });
    let poll = || json!({ "channel": "chores/", "after": 1, "wait": 30 });
    w.node.send(&frame("l1", &thread, "board_read", poll())).await;
    w.node.send(&frame("l2", &thread, "board_read", poll())).await;
    wait("both polls parked", Duration::from_secs(5), || (w.hub.tools.active_calls() == 2).then_some(()));

    let asked = Instant::now();
    let short = call(&mut w, "s1", &thread, "reply_formats", json!({})).await;
    assert!(short.is_ok(), "{short:?}");
    assert!(asked.elapsed() < Duration::from_secs(2), "{:?}", asked.elapsed());
    let why = call(&mut w, "l3", &thread, "board_read", poll()).await.unwrap_err();
    assert_eq!(busy(&why)["tool"], "board_read");
    assert!(w.hub.tools.call_log_for_tests().iter().any(|line| line.starts_with("pill-hub: hub_busy reason=long_poll_pool tool=board_read")), "{:?}", w.hub.tools.call_log_for_tests());
    w.node.close().await;
    w.hub.stop().await;
}

/// A full queue of reads turns a call away at once, with the queue's
/// depth; the hub's own reads are never turned away, and are done once
/// the readers are free.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_read_queue_turns_calls_away_and_never_the_hubs_own_reads() {
    let mut w = start("busy-queue").await;
    let thread = worker(&mut w, "Queued").await;
    w.hub.tools.set_limits(ToolLimits { max_read_queue: 2, ..ToolLimits::default() });
    let held = hold_readers(&w).await;
    let own: Vec<_> = (0..3)
        .map(|_| {
            let record = w.hub.record.clone();
            tokio::spawn(async move { record.read(|store| Ok(store.revision())).await })
        })
        .collect();
    wait("the hub's reads queued", Duration::from_secs(5), || (w.hub.record.read_queue_depth() >= 3).then_some(()));

    let asked = Instant::now();
    let why = call(&mut w, "q1", &thread, "reply_formats", json!({})).await.unwrap_err();
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
    let depth = busy(&why)["queue_depth"].as_u64().unwrap_or_default();
    assert!(depth >= 3, "{why}");
    let log = w.hub.tools.call_log_for_tests();
    assert!(log.iter().any(|line| line.starts_with("pill-hub: hub_busy reason=read_queue tool=reply_formats") && line.contains("cap=2")), "{log:?}");
    held.release().await;
    for read in own {
        assert!(read.await.unwrap().is_ok(), "the hub's own reads are done");
    }
    // Every read waited for is counted out again.
    wait("the readers' queue drained", Duration::from_secs(10), || (w.hub.record.read_queue_depth() == 0).then_some(()));
    // The same call again, as a client retries a busy hub: done.
    let mut again = Err(String::new());
    for _ in 0..5 {
        again = call(&mut w, "q1", &thread, "reply_formats", json!({})).await;
        match &again {
            Err(why) if why.contains("hub_busy") => tokio::time::sleep(Duration::from_millis(busy(why)["retry_after_ms"].as_u64().unwrap_or(250))).await,
            _ => break,
        }
    }
    assert!(again.is_ok(), "{again:?}");
    w.node.close().await;
    w.hub.stop().await;
}

/// A read the hub may stop, stuck behind the record's readers past the
/// hub's deadline, answers where it stalled and where its time went, and
/// is logged as slow; a command stuck the same way is never cut short.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_past_the_hubs_deadline_says_where_it_stalled_and_a_command_is_never_cut_short() {
    let mut w = start("busy-deadline").await;
    let thread = worker(&mut w, "Stalled").await;
    w.hub.tools.set_read_deadline(Duration::from_millis(300));
    w.hub.tools.set_slow_call_ms(100);
    let held = hold_readers(&w).await;

    let asked = Instant::now();
    let why = call(&mut w, "r1", &thread, "record_rows", shared_read()).await.unwrap_err();
    assert!(asked.elapsed() < Duration::from_millis(1_500), "{:?}", asked.elapsed());
    assert!(why.starts_with("hub tool timeout after 300ms (phase=store_read_wait, queue_wait_ms="), "{why}");
    for part in ["store_ms=", "handler_ms=", "in_flight=", "tool=record_rows"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    let log = w.hub.tools.call_log_for_tests();
    let slow = log.iter().find(|line| line.contains("call=r1")).unwrap_or_else(|| panic!("{log:?}"));
    for part in ["slow tool call", "tool=record_rows", "phase=store_read_wait", "total_ms=", "queue_wait_ms=", "handler_ms=", "store_ms=", "in_flight=", "response_bytes=", "long_poll=false"] {
        assert!(slow.contains(part), "{part}: {slow}");
    }

    held.release().await;

    // A command behind the record's writer waits it out past the read
    // deadline, never cut short, and is done once it is let go.
    let writer = hold_writer(&w).await;
    w.node.send(&frame("w1", &thread, "board_post", json!({ "channel": "chores/todo", "body": "made after the stall" }))).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(w.hub.tools.in_flight_for_tests(), 1, "the command still waits, three deadlines on");
    // Not begun either: until the writer takes it, only its node's giving up
    // on it stops it (`a_command_given_up_while_it_waits_for_the_writer_is_never_done`).
    assert_eq!(w.hub.tools.started_for_tests(&thread, "w1"), Some(false), "a post waiting for the writer has not begun");
    writer.release().await;
    let posted = answers(&mut w, &["w1"]).await.remove("w1").unwrap();
    assert_eq!(posted.error, None, "{posted:?}");
    // Not kept: the same read again is done.
    assert!(call(&mut w, "r1", &thread, "record_rows", shared_read()).await.is_ok());
    w.node.close().await;
    w.hub.stop().await;
}

/// A thread reading a job that ended never waits for the record's writer:
/// with the writer held, `job_output` answers inside the read deadline and
/// the note that the end was seen waits in the writer's queue. Once the
/// writer is let go the note is made (the end no longer waits on the
/// thread, its `job-ended:` message gone), and a read after that queues
/// nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_an_ended_job_never_waits_for_the_writer_and_notes_the_read_once() {
    let mut w = start("busy-job-output").await;
    let thread = worker(&mut w, "Reads").await;
    // Started by the member, so no ask stands between; its end wakes the
    // thread all the same.
    let job = w.member.created("job.start", json!({ "thread": thread, "command": "echo built", "notify_on_end": true }));
    let end: pill_proto::Command = serde_json::from_value(json!({ "name": "hub.job_state", "args": { "job": job, "state": "done", "exit_code": 0 } })).unwrap();
    w.hub.record.hub("end-the-job", end).await.expect("the job ends");
    let (waits, naming) = end_waits(&w, &job, &thread).await;
    assert!(waits && naming == 1, "its end waits on the thread, one `job-ended:` message naming it: {waits} {naming}");
    w.hub.tools.set_read_deadline(Duration::from_millis(300));

    // (1) The writer held: the read answers at once, its note queued.
    let held = hold_writer(&w).await;
    let before = w.hub.record.write_queue_depth();
    let asked = Instant::now();
    let read = call(&mut w, "o1", &thread, "job_output", json!({ "job": job })).await.unwrap_or_else(|why| panic!("the read waited for the writer: {why}"));
    assert!(asked.elapsed() < Duration::from_millis(1_500), "{:?}", asked.elapsed());
    assert_eq!(read["job"], job.as_str(), "{read}");
    assert!(["done", "failed", "stopped"].contains(&read["state"].as_str().unwrap_or_default()), "{read}");
    assert!(w.hub.record.write_queue_depth() > before, "the read's note waits in the writer's queue");

    // (2) Let go, the note is made, behind the same queue: the end no
    // longer waits on the thread, and its message is gone.
    held.release().await;
    w.hub.record.maintain(|_| Ok(())).await.expect("every command before it is done");
    assert_eq!(end_waits(&w, &job, &thread).await, (false, 0), "the read took the end's wake back");

    // (3) Read again with the writer held: answered at once, nothing queued.
    let held = hold_writer(&w).await;
    let before = w.hub.record.write_queue_depth();
    let read = call(&mut w, "o2", &thread, "job_output", json!({ "job": job })).await.unwrap_or_else(|why| panic!("the second read waited for the writer: {why}"));
    assert_eq!(read["job"], job.as_str(), "{read}");
    assert_eq!(w.hub.record.write_queue_depth(), before, "a read of an end already seen queues no note");
    held.release().await;
    w.node.close().await;
    w.hub.stop().await;
}

/// One item read by its `id` answers at once while every shared reader is
/// held and more reads wait behind them (a burst's long ones), as
/// `reply_formats` does, with its project named or not; a list of the same
/// items waits its turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_item_by_its_id_never_waits_behind_the_shared_readers() {
    let mut w = start("busy-item-by-id").await;
    let thread = worker(&mut w, "Looks up").await;
    let filed = w.member.done("item.file", json!({ "project": w.project, "title": "Reword the sign-in error", "auto_dispatch": false }));
    let item = filed["output"]["item"].as_str().unwrap_or_else(|| panic!("no item in {filed}")).to_owned();
    let waiting = w.member.done("item.file", json!({ "project": w.project, "title": "Ship the sign-in page", "auto_dispatch": false, "waits_on": [{ "on": { "kind": "item", "item": item } }] }));
    assert!(waiting["output"]["item"].is_string(), "{waiting}");
    let one = json!({ "collection": "items", "id": item, "project": w.project });
    let before = call(&mut w, "i0", &thread, "record_rows", one.clone()).await.unwrap();
    assert_eq!((&before["total"], &before["rows"][0]["id"], &before["rows"][0]["behind"]), (&json!(1), &json!(item), &json!(1)), "{before}");

    w.hub.tools.set_read_deadline(Duration::from_millis(2_000));
    let held = hold_readers(&w).await;
    let list = json!({ "collection": "items", "project": w.project });
    w.node.send(&frame("list", &thread, "record_rows", list)).await;
    wait("the list, waiting for a reader", Duration::from_secs(10), || {
        w.hub.tools.in_flight_times_for_tests(&thread, "list").filter(|times| times.phase == pill_hub::record::CallPhase::StoreReadWait).map(|_| ())
    });
    for (id, args) in [("i1", one.clone()), ("i2", json!({ "collection": "items", "id": item }))] {
        let asked = Instant::now();
        let told = call(&mut w, id, &thread, "record_rows", args).await.unwrap_or_else(|why| panic!("{id}: {why}"));
        assert!(asked.elapsed() < Duration::from_millis(1_500), "{id}: {:?}", asked.elapsed());
        assert_eq!(told["rows"], before["rows"], "{id}");
    }
    held.release().await;
    w.node.close().await;
    w.hub.stop().await;
}

/// A change asked for again under its idempotency key, by another call, is
/// made once and says it was given back again; the same key for another
/// change is refused and changes nothing; a key that is not one is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_asked_again_under_its_key_is_made_once() {
    let mut w = start("idempotent").await;
    let thread = worker(&mut w, "Retries").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    let post = |body: &str, key: Value| json!({ "channel": "chores/todo", "body": body, "idempotency_key": key });

    let first = call(&mut w, "p1", &thread, "board_post", post("only once, please", json!("post-1"))).await.unwrap();
    assert!(first.get("replayed").is_none(), "a change made now says nothing more: {first}");
    let again = call(&mut w, "p2", &thread, "board_post", post("only once, please", json!("post-1"))).await.unwrap();
    assert_eq!(again["replayed"], json!(true), "{again}");
    assert_eq!(again["output"], first["output"]);
    assert_eq!(again["revision"], first["revision"]);
    // The same call sent again, as after a reconnect: its first answer.
    let resent = call(&mut w, "p1", &thread, "board_post", post("only once, please", json!("post-1"))).await.unwrap();
    assert_eq!(resent, first);
    let other = call(&mut w, "p3", &thread, "board_post", post("another change", json!("post-1"))).await.unwrap_err();
    assert!(other.contains("already used for a different command"), "{other}");
    let read = call(&mut w, "r1", &thread, "board_read", json!({ "channel": "chores/todo" })).await.unwrap().to_string();
    assert_eq!(read.matches("only once, please").count(), 1, "{read}");
    assert_eq!(read.matches("another change").count(), 0, "{read}");

    for (n, key) in [json!(""), json!(42), json!("k".repeat(129))].into_iter().enumerate() {
        let why = call(&mut w, &format!("bad-{n}"), &thread, "board_post", post("never made", key)).await.unwrap_err();
        assert!(why.contains("`idempotency_key` must be a non-empty string up to 128 characters"), "{why}");
    }
    let read = call(&mut w, "r2", &thread, "board_read", json!({ "channel": "chores/todo" })).await.unwrap().to_string();
    assert_eq!(read.matches("never made").count(), 0, "{read}");

    // An item filed twice under one key is one item.
    let project = w.project.clone();
    let item = |key: &str| json!({ "title": "Sweep the floor", "project": project, "idempotency_key": key });
    let filed = call(&mut w, "i1", &thread, "item_file", item("file-1")).await.unwrap();
    let again = call(&mut w, "i2", &thread, "item_file", item("file-1")).await.unwrap();
    assert_eq!(again["replayed"], json!(true), "{again}");
    assert_eq!(again["output"], filed["output"]);
    w.node.close().await;
    w.hub.stop().await;
}

/// A thread's blind retry of a `board_post` (its first call timed out),
/// sent with no idempotency key under another call id, is the message the
/// record kept: told `replayed: true` with a `note` saying so and the same
/// `seq`, never a second message. So too through `tool_run` (unwrapped to
/// `board_post`, as a tiered node sends it).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_board_post_under_another_call_id_is_the_same_message_said_so() {
    let mut w = start("retry-dedup").await;
    let thread = worker(&mut w, "Retries").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    let post = || json!({ "channel": "chores/todo", "body": "posted once, retried blind" });
    let seq = |answer: &Value| answer["output"]["board"]["seq"].as_u64().unwrap_or_else(|| panic!("no seq in {answer}"));

    let first = call(&mut w, "b1", &thread, "board_post", post()).await.unwrap();
    assert!(first.get("replayed").is_none() && first.get("note").is_none(), "a message posted now says nothing more: {first}");
    // Its retry, under another call id: the message kept, said so.
    let again = call(&mut w, "b2", &thread, "board_post", post()).await.unwrap();
    assert_eq!(again["replayed"], json!(true), "{again}");
    assert!(again["note"].as_str().is_some_and(|note| note.starts_with("Matched your identical message")), "{again}");
    assert_eq!(seq(&again), seq(&first), "{again}");
    // Through `tool_run`, under a third call id: the same.
    let run = call(&mut w, "b3", &thread, "tool_run", json!({ "name": "board_post", "args": post() })).await.unwrap();
    assert_eq!(run["replayed"], json!(true), "{run}");
    assert!(run["note"].as_str().is_some_and(|note| note.starts_with("Matched your identical message")), "{run}");
    assert_eq!(seq(&run), seq(&first), "{run}");

    let read = call(&mut w, "r1", &thread, "board_read", json!({ "channel": "chores/todo" })).await.unwrap().to_string();
    assert_eq!(read.matches("posted once, retried blind").count(), 1, "{read}");
    w.node.close().await;
    w.hub.stop().await;
}

/// An `ask_raise` like another thread's open ask is told of it
/// (`advisories`); its blind retry under another call id is the ask it
/// raised, said so, and looked up against nothing: no `advisories`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_ask_raise_is_the_same_ask_and_skips_the_collision_lookup() {
    // A debug build under load never drops the advisory waited for here.
    std::env::set_var("PILL_HUB_COLLISION_READ_MS", "10000");
    let mut w = start("retry-dedup-ask").await;
    let other = worker(&mut w, "Asked before").await;
    let thread = worker(&mut w, "Asks and retries").await;
    let ask = |title: &str, question: &str| {
        json!({ "title": title, "context": "Context for the member.", "blocking": false, "parts": [{ "id": "d", "kind": "choice", "question": question, "required": true, "options": [{ "id": "a", "label": "Yes", "consequence": "." }, { "id": "b", "label": "No", "consequence": "." }] }] })
    };
    let id = |answer: &Value| answer["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask in {answer}")).to_owned();
    let theirs = call(&mut w, "a0", &other, "ask_raise", ask("Rotate the gateway signing key", "Rotate the gateway signing key tonight?")).await.unwrap();

    let mine = || ask("Gateway signing key rotation", "Rotate the gateway signing key this week?");
    let first = call(&mut w, "a1", &thread, "ask_raise", mine()).await.unwrap();
    assert!(first.get("replayed").is_none(), "{first}");
    assert!(first["advisories"].as_array().is_some_and(|found| found.iter().any(|one| one["id"] == json!(id(&theirs)))), "the first raise is told of the ask like it: {first}");
    let again = call(&mut w, "a2", &thread, "ask_raise", mine()).await.unwrap();
    assert_eq!((id(&again), &again["replayed"]), (id(&first), &json!(true)), "{again}");
    assert!(again["note"].as_str().is_some_and(|note| note.starts_with("Matched your identical open ask")), "{again}");
    assert!(again.get("advisories").is_none(), "nothing new collides with an ask given back: {again}");
    w.node.close().await;
    w.hub.stop().await;
}

/// The messages waiting in `thread`'s queue and the questions open to it
/// that say `text`.
async fn waiting_there(w: &World, thread: &ThreadId, text: &'static str) -> (usize, usize) {
    let id = thread.clone();
    let row = w.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the thread");
    (row.queued.iter().filter(|m| m.text == text).count(), row.peer_questions.iter().filter(|q| q.text == text).count())
}

/// Whether `answer` says it gave back what its thread made already, its
/// `note` beginning with `said`.
fn said_again(answer: &Value, said: &str) -> bool {
    answer["replayed"] == json!(true) && answer["note"].as_str().is_some_and(|note| note.starts_with(said))
}

/// A thread's blind retry of a `thread_send` under another call id, its
/// message still waiting, is that message: told `replayed: true` with a
/// `note` naming it, and never queued twice. So too through `tool_run`.
/// Other words are a message of their own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_thread_send_is_the_same_message_said_so() {
    const TEXT: &str = "The kit is through: go ahead.";
    const SAID: &str = "Matched your identical message";
    let mut w = start("retry-dedup-send").await;
    let peer = worker(&mut w, "Prints the kit").await;
    let thread = worker(&mut w, "Sends and retries").await;
    let send = |text: &str| json!({ "thread": peer, "text": text });
    let id = |answer: &Value| answer["output"]["message"].as_str().unwrap_or_else(|| panic!("no message in {answer}")).to_owned();

    let first = call_ok(&mut w, "s1", &thread, "thread_send", send(TEXT)).await;
    assert!(first.get("replayed").is_none() && first.get("note").is_none(), "a message sent now says nothing more: {first}");
    let again = call_ok(&mut w, "s2", &thread, "thread_send", send(TEXT)).await;
    assert!(said_again(&again, SAID) && again["note"].as_str().unwrap().contains(&id(&first)), "{again}");
    assert_eq!(id(&again), id(&first), "{again}");
    let run = call_ok(&mut w, "s3", &thread, "tool_run", json!({ "name": "thread_send", "args": send(TEXT) })).await;
    assert!(said_again(&run, SAID), "{run}");
    assert_eq!(id(&run), id(&first), "{run}");
    assert_eq!(waiting_there(&w, &peer, TEXT).await, (1, 0));

    let other = call_ok(&mut w, "s4", &thread, "thread_send", send("Hold the kit.")).await;
    assert!(other.get("replayed").is_none() && other.get("note").is_none(), "{other}");
    assert_ne!(id(&other), id(&first), "{other}");
    w.node.close().await;
    w.hub.stop().await;
}

/// A thread's blind retry of a `thread_ask_peer` not blocking, under
/// another call id, is the question it asked, still open: the same `op`,
/// told `replayed: true` with a `note`, and asked once. A blocking question
/// asked again not blocking stops the turn's wait: that is no retry, and is
/// told as `stopped` alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_peer_question_is_the_same_question_said_so_and_a_stopped_wait_is_not() {
    const TEXT: &str = "Which paper does the kit go on?";
    const HELD: &str = "Is the press free tonight?";
    let mut w = start("retry-dedup-peer").await;
    let peer = worker(&mut w, "Runs the press").await;
    let thread = worker(&mut w, "Asks and retries").await;
    let ask = |text: &str, blocking: bool| json!({ "thread": peer, "text": text, "blocking": blocking });
    let id = |answer: &Value| answer["output"]["question"].as_str().unwrap_or_else(|| panic!("no question in {answer}")).to_owned();

    let first = call_ok(&mut w, "q1", &thread, "thread_ask_peer", ask(TEXT, false)).await;
    assert!(first.get("replayed").is_none() && first.get("note").is_none(), "a question asked now says nothing more: {first}");
    assert!(first["op"].is_string(), "{first}");
    let again = call_ok(&mut w, "q2", &thread, "thread_ask_peer", ask(TEXT, false)).await;
    assert!(said_again(&again, "Matched your identical open question") && again["note"].as_str().unwrap().contains(&id(&first)), "{again}");
    assert_eq!((id(&again), &again["op"]), (id(&first), &first["op"]), "{again}");
    assert_eq!(waiting_there(&w, &peer, TEXT).await.1, 1, "asked once");

    // Waited on by its turn, then asked again not blocking.
    w.node.send(&frame("q3", &thread, "thread_ask_peer", ask(HELD, true))).await;
    let asked = Instant::now();
    while waiting_there(&w, &peer, HELD).await.1 == 0 {
        assert!(asked.elapsed() < Duration::from_secs(10), "the blocking question was never asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    w.node.send(&frame("q4", &thread, "thread_ask_peer", ask(HELD, false))).await;
    let stopped = answers(&mut w, &["q4"]).await.remove("q4").unwrap();
    assert_eq!(stopped.error, None, "{stopped:?}");
    let stopped: Value = serde_json::from_str(&stopped.content).unwrap();
    assert_eq!(stopped["status"], json!("stopped"), "{stopped}");
    assert!(stopped.get("replayed").is_none() && stopped.get("note").is_none(), "its wait stopped: no retry: {stopped}");
    assert_eq!(waiting_there(&w, &peer, HELD).await.1, 1, "still open, and asked once");
    w.node.close().await;
    w.hub.stop().await;
}

/// An `item_file` like another thread's open item is told of it
/// (`advisories`); its blind retry under another call id is the item it
/// filed, said so, and looked up against nothing: no `advisories`, of
/// itself or any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_item_file_is_the_same_item_and_skips_the_collision_lookup() {
    // A debug build under load never drops the advisory waited for here.
    std::env::set_var("PILL_HUB_COLLISION_READ_MS", "10000");
    let mut w = start("retry-dedup-item").await;
    let other = worker(&mut w, "Filed before").await;
    let thread = worker(&mut w, "Files and retries").await;
    let project = w.project.clone();
    let item = |title: &str| json!({ "title": title, "project": project });
    let id = |answer: &Value| answer["output"]["item"].as_str().unwrap_or_else(|| panic!("no item in {answer}")).to_owned();
    let theirs = call_ok(&mut w, "i0", &other, "item_file", item("Rotate the gateway signing key")).await;

    let mine = || item("Gateway signing key rotation");
    let first = call_ok(&mut w, "i1", &thread, "item_file", mine()).await;
    assert!(first.get("replayed").is_none() && first.get("note").is_none(), "an item filed now says nothing more: {first}");
    assert!(first["advisories"].as_array().is_some_and(|found| found.iter().any(|one| one["id"] == json!(id(&theirs)))), "the first filing is told of the item like it: {first}");
    let again = call_ok(&mut w, "i2", &thread, "item_file", mine()).await;
    assert!(said_again(&again, "Matched your identical open item") && again["note"].as_str().unwrap().contains(&id(&first)), "{again}");
    assert_eq!(again["output"], first["output"], "{again}");
    assert!(again.get("advisories").is_none(), "nothing new collides with an item given back: {again}");
    let filed = w.hub.record.read(|store| store.all::<pill_proto::Item>()).await.unwrap();
    assert_eq!(filed.iter().filter(|item| item.title == "Gateway signing key rotation").count(), 1, "filed once");
    w.node.close().await;
    w.hub.stop().await;
}

/// A claim that waited in line and claimed on a later try, asked for again
/// under its key, is that claim given back, never a second one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_waiting_claim_asked_again_under_its_key_is_the_same_claim() {
    let mut w = start("idempotent-claim").await;
    let thread = worker(&mut w, "Claims").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    let claim = || json!({ "ready": "chores/", "wait": 20, "idempotency_key": "claim-1" });
    w.node.send(&frame("c1", &thread, "board_task_claim", claim())).await;
    // Its first try was made, and refused (nothing ready), before any task
    // is: the claim that follows is a later try under the same id.
    wait("the claim's first try, refused", Duration::from_secs(10), || w.hub.tools.in_flight_times_for_tests(&thread, "c1").filter(|times| times.writes >= 1).map(|_| ()));
    w.member.done("board.task_create", json!({ "project": w.project, "channel": "chores/todo", "text": "Sweep" }));
    w.member.done("board.task_create", json!({ "project": w.project, "channel": "chores/todo", "text": "Mop" }));
    let first = answers(&mut w, &["c1"]).await.remove("c1").unwrap();
    assert_eq!(first.error, None, "{first:?}");
    let first: Value = serde_json::from_str(&first.content).unwrap();
    let again = call(&mut w, "c2", &thread, "board_task_claim", claim()).await.unwrap();
    assert_eq!(again["replayed"], json!(true), "{again}");
    let seq = |answer: &Value| claim_seq(answer).unwrap_or_else(|| panic!("no claim in {answer}"));
    assert_eq!(seq(&again), seq(&first), "the same claim, not the other task");
    w.node.close().await;
    w.hub.stop().await;
}

/// The seq of the claim an answer holds, wherever it is in it.
fn claim_seq(value: &Value) -> Option<u64> {
    match value {
        Value::Object(map) => map.get("claim").and_then(|claim| claim.get("seq")).and_then(Value::as_u64).or_else(|| map.values().find_map(claim_seq)),
        Value::Array(items) => items.iter().find_map(claim_seq),
        _ => None,
    }
}

/// A task done under an idempotency key, asked again under the key by
/// another call (its answer lost), is that completion given back, though
/// the claim it was done under was let go: the hub fills in the same claim
/// again. The same key for another completion is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_done_under_its_key_and_asked_again_is_the_same_completion() {
    let mut w = start("idempotent-complete").await;
    let thread = worker(&mut w, "Completes").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    w.member.done("board.task_create", json!({ "project": w.project, "channel": "chores/todo", "text": "Sweep" }));
    let claimed = call(&mut w, "k0", &thread, "board_task_claim", json!({ "ready": "chores/" })).await.unwrap();
    let seq = claim_seq(&claimed).unwrap_or_else(|| panic!("no claim in {claimed}"));
    let complete = |text: &str| json!({ "seq": seq, "text": text, "idempotency_key": "done-1" });

    let first = call(&mut w, "f1", &thread, "board_task_complete", complete("swept")).await.unwrap();
    assert!(first.get("replayed").is_none(), "{first}");
    let again = call(&mut w, "f2", &thread, "board_task_complete", complete("swept")).await.unwrap();
    assert_eq!(again["replayed"], json!(true), "{again}");
    assert_eq!(again["output"], first["output"]);
    assert_eq!(again["revision"], first["revision"]);
    let other = call(&mut w, "f3", &thread, "board_task_complete", complete("mopped")).await.unwrap_err();
    assert!(other.contains("already used for a different command"), "{other}");
    w.node.close().await;
    w.hub.stop().await;
}

/// A long poll that waits by design, woken again and again, is never
/// logged as slow; one whose single read waited past the threshold is,
/// with where.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_poll_is_slow_only_when_one_of_its_waits_is() {
    let mut w = start("slow-poll").await;
    let thread = worker(&mut w, "Polls").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    w.hub.tools.set_slow_call_ms(300);

    // Two seconds on a quiet channel, woken by the tick and by writes.
    w.node.send(&frame("p1", &thread, "board_read", json!({ "channel": "chores/", "after": 1, "wait": 2 }))).await;
    for n in 0..5 {
        w.member.done("board.create_channel", json!({ "project": w.project, "path": format!("other/{n}") }));
    }
    let quiet = answers(&mut w, &["p1"]).await.remove("p1").unwrap();
    assert_eq!(quiet.error, None, "{quiet:?}");
    let log = w.hub.tools.call_log_for_tests();
    assert!(log.iter().all(|line| !line.contains("call=p1")), "a poll waiting by design is not slow: {log:?}");

    // One of its reads stuck behind the readers past the threshold.
    let held = hold_readers(&w).await;
    w.node.send(&frame("p2", &thread, "board_read", json!({ "channel": "chores/", "after": 1, "wait": 1 }))).await;
    wait("the poll's read, waiting for a reader", Duration::from_secs(10), || {
        w.hub.tools.in_flight_times_for_tests(&thread, "p2").filter(|times| times.phase == pill_hub::record::CallPhase::StoreReadWait).map(|_| ())
    });
    tokio::time::sleep(Duration::from_millis(500)).await;
    held.release().await;
    let stuck = answers(&mut w, &["p2"]).await.remove("p2").unwrap();
    assert_eq!(stuck.error, None, "{stuck:?}");
    let log = w.hub.tools.call_log_for_tests();
    let slow = log.iter().find(|line| line.contains("call=p2")).unwrap_or_else(|| panic!("{log:?}"));
    assert!(slow.contains("long_poll=true") && slow.contains("phase=store_read_wait"), "{slow}");
    w.node.close().await;
    w.hub.stop().await;
}

/// Full queues turn the threads' calls away, every command on a full
/// writer's queue and every call on a full readers' queue, while the hub's
/// own reads, writes and ticks are never turned away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_queues_turn_calls_away_and_never_the_hubs_own_work() {
    let mut w = start("busy-write").await;
    let thread = worker(&mut w, "Writes").await;
    w.hub.tools.set_limits(ToolLimits { max_write_queue: 0, ..ToolLimits::default() });
    let why = call(&mut w, "w1", &thread, "board_post", json!({ "channel": "chores/todo", "body": "never made" })).await.unwrap_err();
    assert_eq!(busy(&why)["tool"], "board_post");
    assert!(call(&mut w, "r1", &thread, "reply_formats", json!({})).await.is_ok(), "a read is let in");
    assert!(w.hub.tools.call_log_for_tests().iter().any(|line| line.starts_with("pill-hub: hub_busy reason=write_queue tool=board_post")));

    w.hub.tools.set_limits(ToolLimits { max_write_queue: 0, max_read_queue: 0, ..ToolLimits::default() });
    let why = call(&mut w, "r2", &thread, "reply_formats", json!({})).await.unwrap_err();
    assert_eq!(busy(&why)["tool"], "reply_formats");
    // The hub's own work goes on.
    assert!(w.hub.record.read(|store| Ok(store.revision())).await.is_ok());
    let mut create: pill_proto::command::ThreadCreate = serde_json::from_value(json!({ "title": "The hub's own", "project": w.project })).unwrap();
    create.origin = Some(pill_proto::ThreadOrigin::Hub { why: "its own work".into(), hidden: true, scope: None });
    let before = w.hub.record.revision();
    w.hub.record.apply(pill_proto::Envelope::new("the-hubs-own-write", pill_proto::Actor::Hub, pill_proto::Command::ThreadCreate(create))).await.expect("the hub's own write");
    assert_ne!(w.hub.record.revision(), before, "the hub's own write is committed");
    w.hub.record.tick();
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "members/own" }));
    w.hub.tools.set_limits(ToolLimits::default());
    assert!(call(&mut w, "w2", &thread, "board_post", json!({ "channel": "chores/todo", "body": "made" })).await.is_ok());
    w.node.close().await;
    w.hub.stop().await;
}

/// A read its node gives up on is stopped and lets go of everything it
/// held: its place in flight, its count and its turn, so the next call is
/// let in. A command given up on before it began its work (still waiting
/// for its turn while a read stuck behind the record's readers holds the
/// only one) is stopped the same way and never done: no
/// answer, nothing on the board. One given up on after it began is let
/// finish and answered. Each is logged with its tool and where it stood.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_call_given_up_by_its_node_lets_go_of_everything_and_says_where_it_stood() {
    let mut w = start("busy-cancel").await;
    let thread = worker(&mut w, "Cancels").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    // One short turn, and a call waits for it rather than being told busy:
    // set once, as `set_limits` makes new turns (a permit held now would
    // be of the old ones).
    w.hub.tools.set_limits(ToolLimits { max_short_in_flight: 1, acquire_timeout: Duration::from_secs(30), ..ToolLimits::default() });
    let cancel = |call: &str, thread: &ThreadId| NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: call.into(), thread: thread.clone() });
    let held = hold_readers(&w).await;
    w.node.send(&frame("r1", &thread, "record_rows", shared_read())).await;
    // Begun first, then waiting: its caller's look-up on the fast readers,
    // which may wait for a moment too, is over by the time it begins, so the
    // wait seen after is its read behind the held readers, and stays.
    wait("the read, begun and waiting for a reader", Duration::from_secs(10), || {
        (w.hub.tools.started_for_tests(&thread, "r1") == Some(true)).then_some(())?;
        w.hub.tools.in_flight_times_for_tests(&thread, "r1").filter(|times| times.phase == pill_hub::record::CallPhase::StoreReadWait).map(|_| ())
    });
    assert_eq!((w.hub.tools.in_flight_for_tests(), w.hub.tools.active_calls()), (1, 1), "the read alone, in flight");
    w.node.send(&cancel("r1", &thread)).await;
    wait("the read, stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    assert!(log.iter().any(|line| line.contains("call r1 is no longer waited for by its node: it is stopped (tool=record_rows phase=store_read_wait")), "{log:?}");

    // (a) A command given up on before it began: the one turn held by a
    // read stuck behind the same readers, it waits for that turn, and is
    // stopped where it stands, never sent to the record.
    w.node.send(&frame("r1b", &thread, "record_rows", shared_read())).await;
    wait("the read, begun and holding the one turn", Duration::from_secs(10), || (w.hub.tools.started_for_tests(&thread, "r1b") == Some(true)).then_some(()));
    w.node.send(&frame("w1", &thread, "board_post", json!({ "channel": "chores/todo", "body": "never-posted" }))).await;
    wait("the command, in flight", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 2 && w.hub.tools.active_calls() == 2).then_some(()));
    assert_eq!(w.hub.tools.started_for_tests(&thread, "w1"), Some(false), "waiting for its turn, it has not begun");
    w.node.send(&cancel("w1", &thread)).await;
    wait("the command, stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 1 && w.hub.tools.active_calls() == 1).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    assert!(log.iter().any(|line| line.contains("call w1 is no longer waited for by its node: not started yet, it is stopped and never done (tool=board_post")), "{log:?}");
    w.node.send(&cancel("r1b", &thread)).await;
    wait("the turn's read, stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    held.release().await;
    // The one turn is free again: the next call is let in, not told busy;
    // and `w1` is never answered, then or after.
    w.node.send(&frame("r2", &thread, "reply_formats", json!({}))).await;
    let r2 = w
        .node
        .until("the next call's answer", |frame| match frame {
            HubFrame::ToolResult(result) if result.call == "w1" => panic!("a command stopped before it began was answered: {result:?}"),
            HubFrame::ToolResult(result) if result.call == "r2" => Some(result.clone()),
            _ => None,
        })
        .await;
    assert_eq!(r2.error, None, "{r2:?}");
    let quiet_until = Instant::now() + Duration::from_secs(1);
    loop {
        let left = quiet_until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match w.node.next(left).await {
            Ok(HubFrame::ToolResult(result)) if result.call == "w1" => panic!("a command stopped before it began was answered: {result:?}"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    // Nothing of it is on the board; a post made now is (the read sees posts).
    assert!(call(&mut w, "w-control", &thread, "board_post", json!({ "channel": "chores/todo", "body": "control-post" })).await.is_ok());
    let board = call(&mut w, "r3", &thread, "board_read", json!({ "channel": "chores/todo", "view": "full" })).await.unwrap().to_string();
    assert!(board.contains("control-post"), "{board}");
    assert!(!board.contains("never-posted"), "a command stopped before it began was done: {board}");

    // (b) A command given up on after it began (a claim sent to the record,
    // waiting there for a task) is let finish, and answered.
    w.node.send(&frame("w2", &thread, "board_task_claim", json!({ "ready": "chores/", "wait": 60 }))).await;
    wait("the claim, begun and waiting", Duration::from_secs(10), || (w.hub.tools.started_for_tests(&thread, "w2") == Some(true)).then_some(()));
    w.node.send(&cancel("w2", &thread)).await;
    wait("the cancel, logged", Duration::from_secs(10), || {
        w.hub.tools.call_log_for_tests().iter().any(|line| line.contains("call w2 is no longer waited for by its node: a command, it is let finish (tool=board_task_claim")).then_some(())
    });
    assert_eq!(w.hub.tools.started_for_tests(&thread, "w2"), Some(true), "still in flight: never stopped midway");
    let seeded = w.member.done("board.task_create", json!({ "project": w.project, "channel": "chores/todo", "text": "Sweep" }));
    let task = seeded["output"]["board"]["seq"].as_u64().unwrap();
    let claimed = answers(&mut w, &["w2"]).await.remove("w2").unwrap();
    assert_eq!(claimed.error, None, "{claimed:?}");
    let claimed: Value = serde_json::from_str(&claimed.content).unwrap();
    assert_eq!(claimed["output"]["board"]["claim"]["seq"], task, "{claimed}");
    wait("nothing in flight", Duration::from_secs(5), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    w.node.close().await;
    w.hub.stop().await;
}

/// How many jobs, and asks for one, the record holds whose command is
/// `command`: a `job_start` from a thread makes one or the other.
async fn jobs_for(w: &World, command: &str) -> usize {
    let command = command.to_owned();
    w.hub
        .record
        .read(move |store| {
            let names = |row: Value| row.to_string().contains(&command);
            let jobs = store.all::<pill_proto::Job>()?.into_iter().filter(|job| names(serde_json::to_value(job).unwrap())).count();
            let asks = store.all::<pill_proto::Ask>()?.into_iter().filter(|ask| names(serde_json::to_value(ask).unwrap())).count();
            Ok(jobs + asks)
        })
        .await
        .unwrap()
}

/// A thread's blind retry of a `job_start` under another call id, asked to
/// wait for the job's end (`wait_ms`), is the job it started, and says so
/// once the wait is over: still running, its `note` is the retry's with the
/// wait's after it; ended within the wait, the retry's alone, beside how it
/// ended. One job, whatever the wait said.
///
/// A sandbox's job, which the thread starts as itself: a command on its own
/// machine in the member's turn is the member's, never matched to a retry.
/// Unix only: the stand-in provider is a `/bin/sh` script.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_job_start_that_waits_keeps_saying_it_is_a_retry() {
    use pill_proto::command::{Command, JobStateSet};
    use pill_proto::{Actor, Envelope, JobId, JobState};
    use std::os::unix::fs::PermissionsExt;
    const COMMAND: &str = "echo retried-and-waited-on";
    const WAITED: &str = "Still running in background.";
    let mut w = start("retry-dedup-job-wait").await;
    let plugin = w.scratch.dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, "#!/bin/sh\ncase \"$1\" in\ndescribe) echo '{\"api\":1,\"name\":\"Mock\",\"fields\":{}}' ;;\n*) echo '{\"error\":{\"code\":\"unsupported\"}}'; exit 3 ;;\nesac\n").unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    w.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let thread = at_home(&mut w, "Starts and retries", "/srv/guide").await;
    // It sends its thread's folder, which the stand-in node never packs: it
    // is active until it is ended here.
    let job = |wait_ms: u64| json!({ "thread": thread, "command": COMMAND, "sandbox": {}, "wait_ms": wait_ms });

    // Started now, its wait run out: what the wait said, and no retry.
    let first = call_ok(&mut w, "j1", &thread, "job_start", job(5_000)).await;
    assert_eq!((&first["output"]["kind"], &first["status"]), (&json!("created"), &json!("still_running")), "{first}");
    assert!(first.get("replayed").is_none() && first["note"].as_str().is_some_and(|note| note.starts_with(WAITED)), "{first}");
    let id = first["op"].as_str().unwrap_or_else(|| panic!("no op in {first}")).to_owned();
    let retry = format!("Matched your identical job {id} started moments ago and still active, instead of starting a new one.");

    // Its retry, waited on as long: the same job, both said.
    let again = call_ok(&mut w, "j2", &thread, "job_start", job(5_000)).await;
    assert_eq!((&again["output"], &again["op"], &again["status"]), (&first["output"], &json!(id), &json!("still_running")), "{again}");
    assert!(said_again(&again, &retry), "{again}");
    assert_eq!(again["note"], json!(format!("{retry} {}", first["note"].as_str().unwrap())), "{again}");

    // Retried once more, the job ending while it waits.
    w.node.send(&frame("j3", &thread, "job_start", job(60_000))).await;
    wait("the retry, waiting for the job's end", Duration::from_secs(10), || (w.hub.tools.started_for_tests(&thread, "j3") == Some(true)).then_some(()));
    for (state, exit_code) in [(JobState::Running, None), (JobState::Done, Some(0))] {
        let set = JobStateSet { job: JobId::parse(&id).unwrap(), state, exit_code, reason: None, placement: None, output_bytes: 0, output_tail: None, sandbox_id: None, sandbox_destroyed: false };
        w.hub.record.apply(Envelope::new(format!("the-job-{state:?}"), Actor::Hub, Command::HubJobState(set))).await.unwrap();
    }
    let ended = answers(&mut w, &["j3"]).await.remove("j3").unwrap();
    assert_eq!(ended.error, None, "{ended:?}");
    let ended: Value = serde_json::from_str(&ended.content).unwrap();
    assert_eq!((&ended["op"], &ended["status"], &ended["exit_code"]), (&json!(id), &json!("done"), &json!(0)), "{ended}");
    assert_eq!((&ended["replayed"], &ended["note"]), (&json!(true), &json!(retry)), "{ended}");
    assert_eq!(jobs_for(&w, COMMAND).await, 1, "one job, however often it was asked for");
    w.node.close().await;
    w.hub.stop().await;
}

/// The zombie job (itm_01MA6NB17KAP2V31W3AJHSYRT9): commands that passed
/// their checks and wait in the record writer's queue (`store_write_wait`)
/// when their node gives up on them are stopped there and never done once
/// the writer comes to them: no answer, no job (nor an ask for one), nothing
/// on the board. Each cancel is logged with where it stood. The same job
/// asked for again is made once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_given_up_while_it_waits_for_the_writer_is_never_done() {
    const COMMAND: &str = "echo made-at-most-once";
    let mut w = start("busy-cancel-queued").await;
    let thread = worker(&mut w, "Zombies").await;
    w.member.done("board.create_channel", json!({ "project": w.project, "path": "chores/todo" }));
    let cancel = |call: &str, thread: &ThreadId| NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: call.into(), thread: thread.clone() });

    // The writer held, its readers free: both commands are checked and
    // wait in the writer's queue, not begun.
    let held = hold_writer(&w).await;
    w.node.send(&frame("j1", &thread, "job_start", json!({ "thread": thread, "command": COMMAND }))).await;
    w.node.send(&frame("w1", &thread, "board_post", json!({ "channel": "chores/todo", "body": "zombie-post" }))).await;
    for call in ["j1", "w1"] {
        wait("the command, waiting for the writer", Duration::from_secs(10), || {
            w.hub.tools.in_flight_times_for_tests(&thread, call).filter(|times| times.phase == pill_hub::record::CallPhase::StoreWriteWait).map(|_| ())
        });
        assert_eq!(w.hub.tools.started_for_tests(&thread, call), Some(false), "{call}: waiting for the writer, it has not begun");
    }
    assert!(w.hub.record.write_queue_depth() >= 2, "{}", w.hub.record.write_queue_depth());
    assert_eq!(w.hub.tools.in_flight_for_tests(), 2);

    // Given up by the node: stopped where they stand, and logged so.
    w.node.send(&cancel("j1", &thread)).await;
    w.node.send(&cancel("w1", &thread)).await;
    wait("both stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    for (call, tool) in [("j1", "job_start"), ("w1", "board_post")] {
        let said = format!("call {call} is no longer waited for by its node: not started yet, it is stopped and never done (tool={tool} phase=store_write_wait");
        assert!(log.iter().any(|line| line.contains(&said)), "{said}: {log:?}");
    }

    // The writer let go: it comes to both and skips them.
    held.release().await;
    w.hub.record.maintain(|_| Ok(())).await.expect("every command before it is done");
    let quiet_until = Instant::now() + Duration::from_secs(1);
    loop {
        let left = quiet_until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match w.node.next(left).await {
            Ok(HubFrame::ToolResult(result)) if result.call == "j1" || result.call == "w1" => panic!("a command given up in the writer's queue was answered: {result:?}"),
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert_eq!(jobs_for(&w, COMMAND).await, 0, "no job was made, nor asked for");
    let board = call(&mut w, "r1", &thread, "board_read", json!({ "channel": "chores/todo", "view": "full" })).await.unwrap().to_string();
    assert!(!board.contains("zombie-post"), "a command given up in the writer's queue was done: {board}");

    // Asked for again: made once.
    let retried = call(&mut w, "j2", &thread, "job_start", json!({ "thread": thread, "command": COMMAND })).await.unwrap_or_else(|why| panic!("{why}"));
    assert!(retried["output"]["kind"] == "created" || retried["output"]["kind"] == "raised", "{retried}");
    assert_eq!(jobs_for(&w, COMMAND).await, 1, "the retry made exactly one: {retried}");
    w.node.close().await;
    w.hub.stop().await;
}

/// The ids the hub keeps files under (`uploads/.index`).
fn kept_ids(w: &World) -> Vec<String> {
    let index = w.hub.config.data.join("uploads").join(".index");
    let mut ids: Vec<String> = std::fs::read_dir(index).map(|dir| dir.flatten().filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".json").map(str::to_owned)).collect()).unwrap_or_default();
    ids.sort();
    ids
}

/// The smallest PNG there is: one transparent pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89,
];

/// An ask as a thread raises it, its blocks given.
fn an_ask(title: &str, blocks: Value) -> Value {
    json!({
        "title": title,
        "context": "The landing page needs its hero picked before Friday's launch; each answer ships that one.",
        "blocks": blocks,
        "parts": [{ "kind": "choice", "question": "Which hero?", "options": [{ "id": "bold", "label": "Bold", "consequence": "Ships Friday." }, { "id": "calm", "label": "Calm", "consequence": "Ships Monday." }] }],
    })
}

/// The other half of the zombie fix (itm_01MA6NB17KAP2V31W3AJHSYRT9): a
/// command whose way in does work outside the record before it (a page's
/// content kept, an ask's file read and kept) is begun before that work,
/// so once it waits for the writer a cancel from its node lets it finish,
/// and the writer applies it with what was kept named by it: nothing kept
/// is left that no row names. A plain ask, with no file, beside them is
/// not begun there, and is stopped and never done.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_command_with_work_outside_the_record_is_let_finish_with_what_it_kept() {
    let mut w = start("busy-cancel-begun").await;
    let thread = worker_in(&mut w, "Keepers", Some("/work/brand")).await;
    let cancel = |call: &str, thread: &ThreadId| NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: call.into(), thread: thread.clone() });
    let before = kept_ids(&w);

    // The writer held, its readers free.
    let held = hold_writer(&w).await;
    w.node.send(&frame("p1", &thread, "page_create", json!({ "title": "kept-page.md", "kind": "markdown", "content": "# Kept while queued" }))).await;
    w.node.send(&frame("a1", &thread, "ask_raise", an_ask("Ask with its file", json!([{ "kind": "media", "src": "shots/hero.png", "caption": "The bold one" }])))).await;
    // The ask's file, read on the thread's machine.
    let order = w
        .node
        .until("the ask's file, read on the machine", |frame| match frame {
            HubFrame::ReadFile(order) => Some(order.clone()),
            _ => None,
        })
        .await;
    assert!(order.path.ends_with("/work/brand/shots/hero.png"), "{}", order.path);
    let piece = pill_proto::wire::FilePiece {
        id: order.id.clone(),
        path: order.path.clone(),
        size: PIXEL.len() as u64,
        base64: Some(pill_hub::pictures::base64_encode(PIXEL)),
        length: PIXEL.len() as u64,
        ..Default::default()
    };
    w.node.send(&NodeFrame::FilePiece(piece)).await;
    w.node.send(&frame("a2", &thread, "ask_raise", an_ask("Plain ask", json!([])))).await;
    for call in ["p1", "a1", "a2"] {
        wait("the command, waiting for the writer", Duration::from_secs(10), || {
            w.hub.tools.in_flight_times_for_tests(&thread, call).filter(|times| times.phase == pill_hub::record::CallPhase::StoreWriteWait).map(|_| ())
        });
    }
    // Its work outside the record done: begun. The plain ask: not.
    assert_eq!(w.hub.tools.started_for_tests(&thread, "p1"), Some(true), "a page's content kept: begun");
    assert_eq!(w.hub.tools.started_for_tests(&thread, "a1"), Some(true), "an ask's file kept: begun");
    assert_eq!(w.hub.tools.started_for_tests(&thread, "a2"), Some(false), "a plain ask, waiting for the writer, has not begun");
    let kept_now: Vec<String> = kept_ids(&w).into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(kept_now.len(), 1, "the ask's file kept before the writer took it: {kept_now:?}");

    // Given up by the node: the begun ones let finish, the plain ask stopped.
    for call in ["p1", "a1", "a2"] {
        w.node.send(&cancel(call, &thread)).await;
    }
    wait("the plain ask stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 2).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    for call in ["p1", "a1"] {
        let said = format!("call {call} is no longer waited for by its node: a command, it is let finish");
        assert!(log.iter().any(|line| line.contains(&said)), "{said}: {log:?}");
    }
    let stopped = "call a2 is no longer waited for by its node: not started yet, it is stopped and never done (tool=ask_raise phase=store_write_wait";
    assert!(log.iter().any(|line| line.contains(stopped)), "{stopped}: {log:?}");

    // The writer let go: the begun two applied and answered; the plain ask
    // never.
    held.release().await;
    let got = answers(&mut w, &["p1", "a1"]).await;
    for call in ["p1", "a1"] {
        assert!(got[call].error.is_none(), "{call}: {:?}", got[call]);
    }
    w.hub.record.maintain(|_| Ok(())).await.expect("every command before it is done");
    let quiet_until = Instant::now() + Duration::from_secs(1);
    loop {
        let left = quiet_until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        match w.node.next(left).await {
            Ok(HubFrame::ToolResult(result)) if result.call == "a2" => panic!("a plain ask given up in the writer's queue was answered: {result:?}"),
            Ok(_) => {}
            Err(_) => break,
        }
    }

    // The page names its content, kept.
    let page = w
        .hub
        .record
        .read(|store| Ok(store.all::<pill_proto::Page>()?.into_iter().find(|page| page.title == "kept-page.md")))
        .await
        .unwrap()
        .expect("the page, made");
    let read = w.member.ask(json!({ "do": "read", "name": "page.read", "args": { "page": page.id } }));
    assert_eq!(read["ok"], true, "{read}");
    assert!(read["result"].to_string().contains("Kept while queued"), "the page reads its kept content: {read}");
    // The ask names the file kept for it, and no file is kept that it
    // does not name. The plain ask was never raised.
    let asks = w.hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
    let ask = asks.iter().find(|ask| ask.title == "Ask with its file").expect("the ask with its file, raised");
    let pill_proto::ReviewBlock::Media(media) = &ask.blocks[0] else { panic!("{:?}", ask.blocks[0]) };
    let named = media.src.strip_prefix("pill-att://").unwrap_or_else(|| panic!("kept as an attachment: {}", media.src)).to_owned();
    let kept_after: Vec<String> = kept_ids(&w).into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(kept_after, vec![named], "the one file kept is the one the ask names: no orphan");
    assert!(!asks.iter().any(|ask| ask.title == "Plain ask"), "a plain ask given up in the writer's queue was raised");
    w.node.close().await;
    w.hub.stop().await;
}

/// A message naming a file its thread keeps, and an ask naming a wiki's
/// picture, are begun before either is kept: waiting for the writer, a
/// cancel from their node lets them finish, what they kept named by them. A
/// message of words alone beside them is stopped and never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_or_an_ask_that_keeps_a_file_is_let_finish_with_it() {
    let mut w = start("busy-cancel-kept").await;
    let to = worker(&mut w, "Receiver").await;
    let thread = worker_in(&mut w, "Sender", Some("/work/brand")).await;
    let cancel = |call: &str, thread: &ThreadId| NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: call.into(), thread: thread.clone() });
    let made = call(&mut w, "u1", &thread, "wiki_asset_upload", json!({ "data_base64": pill_hub::pictures::base64_encode(PIXEL), "filename": "pixel.png" })).await.unwrap_or_else(|why| panic!("{why}")).to_string();
    let at = made.find("was_").unwrap_or_else(|| panic!("the picture's id: {made}"));
    let picture = format!("pill-wiki-asset://{}", &made[at..at + 30]);
    let before = kept_ids(&w);

    // The writer held, its readers free.
    let held = hold_writer(&w).await;
    w.node.send(&frame("s1", &thread, "thread_send", json!({ "thread": to, "text": "Here [[pill:file::/work/brand/shots/hero.png]] it is" }))).await;
    let order = w
        .node
        .until("the message's file, read on the machine", |frame| match frame {
            HubFrame::ReadFile(order) => Some(order.clone()),
            _ => None,
        })
        .await;
    let piece = pill_proto::wire::FilePiece {
        id: order.id.clone(),
        path: order.path.clone(),
        size: PIXEL.len() as u64,
        base64: Some(pill_hub::pictures::base64_encode(PIXEL)),
        length: PIXEL.len() as u64,
        ..Default::default()
    };
    w.node.send(&NodeFrame::FilePiece(piece)).await;
    w.node.send(&frame("a1", &thread, "ask_raise", an_ask("Ask with a wiki picture", json!([{ "kind": "media", "src": picture }])))).await;
    w.node.send(&frame("s2", &thread, "thread_send", json!({ "thread": to, "text": "words alone" }))).await;
    for call in ["s1", "a1", "s2"] {
        wait("the command, waiting for the writer", Duration::from_secs(10), || {
            w.hub.tools.in_flight_times_for_tests(&thread, call).filter(|times| times.phase == pill_hub::record::CallPhase::StoreWriteWait).map(|_| ())
        });
    }
    assert_eq!(w.hub.tools.started_for_tests(&thread, "s1"), Some(true), "a message's file kept: begun");
    assert_eq!(w.hub.tools.started_for_tests(&thread, "a1"), Some(true), "an ask's wiki picture kept: begun");
    assert_eq!(w.hub.tools.started_for_tests(&thread, "s2"), Some(false), "words alone, waiting for the writer: not begun");
    let kept_now: Vec<String> = kept_ids(&w).into_iter().filter(|id| !before.contains(id)).collect();
    assert_eq!(kept_now.len(), 2, "each kept before the writer took it: {kept_now:?}");

    for call in ["s1", "a1", "s2"] {
        w.node.send(&cancel(call, &thread)).await;
    }
    wait("the words alone stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 2).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    for call in ["s1", "a1"] {
        let said = format!("call {call} is no longer waited for by its node: a command, it is let finish");
        assert!(log.iter().any(|line| line.contains(&said)), "{said}: {log:?}");
    }
    let stopped = "call s2 is no longer waited for by its node: not started yet, it is stopped and never done (tool=thread_send phase=store_write_wait";
    assert!(log.iter().any(|line| line.contains(stopped)), "{stopped}: {log:?}");

    held.release().await;
    let got = answers(&mut w, &["s1", "a1"]).await;
    for call in ["s1", "a1"] {
        assert!(got[call].error.is_none(), "{call}: {:?}", got[call]);
    }
    w.hub.record.maintain(|_| Ok(())).await.expect("every command before it is done");
    let mut kept_after: Vec<String> = kept_ids(&w).into_iter().filter(|id| !before.contains(id)).collect();
    let mut kept_now = kept_now;
    kept_after.sort();
    kept_now.sort();
    assert_eq!(kept_after, kept_now, "what each kept stays kept, once");
    let asks = w.hub.record.read(|store| store.all::<pill_proto::Ask>()).await.unwrap();
    let ask = asks.iter().find(|ask| ask.title == "Ask with a wiki picture").expect("the ask, raised");
    let row = serde_json::to_string(ask).unwrap();
    let (of_ask, of_message): (Vec<String>, Vec<String>) = kept_now.iter().cloned().partition(|id| row.contains(id.as_str()));
    assert_eq!(of_ask.len(), 1, "the ask names the picture kept for it: {row}");
    // And the message, once, carries the other: the file kept for it.
    let told = told_to(&w, &to).await;
    let carrying: Vec<&Vec<String>> = told.iter().filter(|(text, _)| text.contains("it is")).map(|(_, files)| files).collect();
    assert_eq!(carrying, vec![&of_message], "the message carries the file kept for it: {told:?}");
    assert!(!told.iter().any(|(text, _)| text.contains("words alone")), "a message given up in the writer's queue was sent: {told:?}");
    w.node.close().await;
    w.hub.stop().await;
}

/// What `thread` was told since its turn began, by a message that waits for
/// it or a steer into its turn: the words, and the kept files each carries.
async fn told_to(w: &World, thread: &ThreadId) -> Vec<(String, Vec<String>)> {
    let id = thread.clone();
    let (queued, steered) = w
        .hub
        .record
        .read(move |store| {
            let queued = store.find::<pill_proto::Thread>(id.as_str())?.map(|row| row.queued).unwrap_or_default();
            let row = pill_proto::RowRef::new(pill_proto::RowKind::Thread, id.to_string());
            Ok((queued, store.events_of_kinds(&row, &[pill_proto::EventKind::ThreadSteered])?))
        })
        .await
        .unwrap();
    let waiting = queued.into_iter().map(|message| (message.text, message.attachments.iter().map(|file| file.id.to_string()).collect()));
    let into_turn = steered.into_iter().map(|event| {
        let files = event.detail["attachments"].as_array().map(|files| files.iter().filter_map(|file| file["id"].as_str().map(str::to_owned)).collect()).unwrap_or_default();
        (event.detail["text"].as_str().unwrap_or_default().to_owned(), files)
    });
    waiting.chain(into_turn).collect()
}

/// Waits until `thread`'s `call` stands in the record writer's queue, and
/// says whether it has begun there.
fn begun_in_the_writers_queue(w: &World, thread: &ThreadId, call: &str) -> bool {
    wait("the command, waiting for the writer", Duration::from_secs(10), || {
        w.hub.tools.in_flight_times_for_tests(thread, call).filter(|times| times.phase == pill_hub::record::CallPhase::StoreWriteWait).map(|_| ())
    });
    w.hub.tools.started_for_tests(thread, call).expect("in flight")
}

/// The node gives up on `calls` (each with its tool), all waiting for the
/// writer and not begun: each is stopped there, and logged so.
async fn given_up(w: &mut World, thread: &ThreadId, calls: &[(&str, &str)]) {
    for (call, _) in calls {
        w.node.send(&NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: (*call).into(), thread: thread.clone() })).await;
    }
    wait("each stopped and let go", Duration::from_secs(10), || (w.hub.tools.in_flight_for_tests() == 0 && w.hub.tools.active_calls() == 0).then_some(()));
    let log = w.hub.tools.call_log_for_tests();
    for (call, tool) in calls {
        let said = format!("call {call} is no longer waited for by its node: not started yet, it is stopped and never done (tool={tool} phase=store_write_wait");
        assert!(log.iter().any(|line| line.contains(&said)), "{said}: {log:?}");
    }
}

/// Once the writer came past them, `calls` were never done: none is in the
/// record, none is answered, and no file is read for one.
async fn never_done(w: &mut World, thread: &ThreadId, calls: &[(&str, &str)]) {
    w.hub.record.maintain(|_| Ok(())).await.expect("every command before it is done");
    for (call, tool) in calls {
        let id = pill_hub::tools::command_id(thread, call, tool, None);
        assert!(!w.hub.record.read(move |store| store.recorded(&id)).await.unwrap(), "{call}: given up in the writer's queue, the record took it");
    }
    let quiet_until = Instant::now() + Duration::from_secs(1);
    loop {
        let left = quiet_until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return;
        }
        match w.node.next(left).await {
            Ok(HubFrame::ToolResult(result)) if calls.iter().any(|(call, _)| result.call == *call) => panic!("a command given up in the writer's queue was answered: {result:?}"),
            Ok(HubFrame::ReadFile(order)) => panic!("a file was read for a command given up: {order:?}"),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

/// Answers the next file the hub reads on the node with the picture.
async fn gives_the_picture(w: &mut World) {
    let order = w
        .node
        .until("a message's file, read on the machine", |frame| match frame {
            HubFrame::ReadFile(order) => Some(order.clone()),
            _ => None,
        })
        .await;
    let piece = pill_proto::wire::FilePiece {
        id: order.id.clone(),
        path: order.path.clone(),
        size: PIXEL.len() as u64,
        base64: Some(pill_hub::pictures::base64_encode(PIXEL)),
        length: PIXEL.len() as u64,
        ..Default::default()
    };
    w.node.send(&NodeFrame::FilePiece(piece)).await;
}

/// A steer, and a message with files (`thread_send_attached`, or a
/// `thread_send` or `thread_steer` made one by a file its words name), given
/// up in the writer's queue are never sent, whether or not they name a file
/// the hub keeps already: looking one up is no work of its own, so nothing
/// is kept or let go for them. Asked for again, each is sent once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_or_an_attached_message_given_up_in_the_writers_queue_is_never_sent() {
    let mut w = start("busy-cancel-steer").await;
    let to = worker(&mut w, "Receiver").await;
    let thread = at_home(&mut w, "Sender", "/work/brand").await;
    // A file the hub keeps: carried by a message before.
    w.node.send(&frame("f0", &thread, "thread_send_attached", json!({ "thread": to, "text": "the hero", "files": [{ "path": "/work/brand/shots/hero.png" }] }))).await;
    gives_the_picture(&mut w).await;
    let first = answers(&mut w, &["f0"]).await.remove("f0").unwrap();
    assert_eq!(first.error, None, "{first:?}");
    let kept = kept_ids(&w);
    let [file] = kept.as_slice() else { panic!("one file kept: {kept:?}") };
    let told_before = told_to(&w, &to).await;

    let sends = |round: &str| {
        let named = format!("[[pill:att:{file}:hero.png]]");
        [
            (format!("{round}-steer"), "thread_steer", json!({ "thread": to, "text": "steered words" }), "steered words", false),
            (format!("{round}-words"), "thread_send_attached", json!({ "thread": to, "text": "attached words" }), "attached words", false),
            (format!("{round}-listed"), "thread_send_attached", json!({ "thread": to, "text": "a listed file", "attachments": [file] }), "a listed file", true),
            (format!("{round}-into"), "thread_send_attached", json!({ "thread": to, "text": "a file into the turn", "attachments": [file], "steer": true }), "a file into the turn", true),
            (format!("{round}-sent"), "thread_send", json!({ "thread": to, "text": format!("sent naming {named}") }), "sent naming", true),
            (format!("{round}-steered"), "thread_steer", json!({ "thread": to, "text": format!("steered naming {named}") }), "steered naming", true),
        ]
    };

    // The writer held, its readers free: each is checked, its file looked
    // up, and waits in the writer's queue, not begun.
    let held = hold_writer(&w).await;
    let round = sends("g");
    let calls: Vec<(&str, &str)> = round.iter().map(|(call, tool, ..)| (call.as_str(), *tool)).collect();
    for (call, tool, arguments, ..) in &round {
        w.node.send(&frame(call, &thread, tool, arguments.clone())).await;
    }
    for (call, _) in &calls {
        assert!(!begun_in_the_writers_queue(&w, &thread, call), "{call}: waiting for the writer, it has not begun");
    }
    given_up(&mut w, &thread, &calls).await;
    held.release().await;
    never_done(&mut w, &thread, &calls).await;
    assert_eq!(told_to(&w, &to).await, told_before, "nothing given up was sent");
    assert_eq!(kept_ids(&w), kept, "nothing kept, and nothing let go");

    // Asked for again: each sent once, with its file.
    for (call, tool, arguments, ..) in sends("a") {
        call_ok(&mut w, &call, &thread, tool, arguments).await;
    }
    let told = told_to(&w, &to).await;
    assert_eq!(told.len(), told_before.len() + round.len(), "{told:?}");
    for (call, _, _, words, carries) in &round {
        let files: Vec<&Vec<String>> = told.iter().filter(|(text, _)| text.contains(words)).map(|(_, files)| files).collect();
        let expected = if *carries { vec![file.clone()] } else { Vec::new() };
        assert_eq!(files, vec![&expected], "{call}: sent once: {told:?}");
    }
    assert_eq!(kept_ids(&w), kept, "the file kept already is the one each carries");
    w.node.close().await;
    w.hub.stop().await;
}

/// [`call`], which must be done.
async fn call_ok(w: &mut World, id: &str, thread: &ThreadId, tool: &str, arguments: Value) -> Value {
    call(w, id, thread, tool, arguments).await.unwrap_or_else(|why| panic!("{id}: {why}"))
}

/// A steer and a `thread_send_attached` naming a file by its path are begun
/// before the hub keeps it: waiting for the writer, a cancel from their node
/// lets them finish, and each message carries the file kept for it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_or_an_attached_message_that_keeps_a_file_is_let_finish_with_it() {
    let mut w = start("busy-cancel-steer-kept").await;
    let to = worker(&mut w, "Receiver").await;
    let thread = at_home(&mut w, "Sender", "/work/brand").await;
    assert_eq!(kept_ids(&w), Vec::<String>::new());

    let held = hold_writer(&w).await;
    let calls = [
        ("k1", "thread_send_attached", json!({ "thread": to, "text": "attached by its path", "files": [{ "path": "/work/brand/shots/hero.png" }] }), "attached by its path"),
        ("k2", "thread_steer", json!({ "thread": to, "text": "steered by its path [[pill:file::/work/brand/shots/hero.png]]" }), "steered by its path"),
    ];
    for (id, tool, arguments, _) in &calls {
        w.node.send(&frame(id, &thread, tool, arguments.clone())).await;
        gives_the_picture(&mut w).await;
        assert!(begun_in_the_writers_queue(&w, &thread, id), "{id}: its file kept: begun");
    }
    let kept = kept_ids(&w);
    assert_eq!(kept.len(), 2, "each kept before the writer took it: {kept:?}");
    for (id, ..) in &calls {
        w.node.send(&NodeFrame::CancelToolCall(pill_proto::wire::CancelToolCall { call: (*id).into(), thread: thread.clone() })).await;
    }
    wait("each let finish", Duration::from_secs(10), || {
        let log = w.hub.tools.call_log_for_tests();
        calls.iter().all(|(id, ..)| log.iter().any(|line| line.contains(&format!("call {id} is no longer waited for by its node: a command, it is let finish")))).then_some(())
    });
    held.release().await;
    let got = answers(&mut w, &["k1", "k2"]).await;
    for (id, ..) in &calls {
        assert_eq!(got[*id].error, None, "{id}");
    }

    let told = told_to(&w, &to).await;
    let mut carried: Vec<String> = Vec::new();
    for (id, _, _, words) in &calls {
        let files: Vec<&Vec<String>> = told.iter().filter(|(text, _)| text.contains(words)).map(|(_, files)| files).collect();
        let [files] = files.as_slice() else { panic!("{id}: sent once: {told:?}") };
        assert_eq!(files.len(), 1, "{id}: carries its file: {told:?}");
        carried.extend(files.iter().cloned());
    }
    carried.sort();
    assert_eq!((&carried, &kept_ids(&w)), (&kept, &kept), "every file kept is one a message carries: no orphan");
    w.node.close().await;
    w.hub.stop().await;
}

const LINE: &str = "Line";

/// A hub that runs [`a_line`], the assistant's turns in the node's harness.
async fn start_for_a_line(name: &str) -> World {
    start_with(name, |config| {
        config.hooks = Some("127.0.0.1:0".into());
        config.hooks_url = Some("https://hub.example".into());
        config.harness = Some("a-harness".into());
    })
    .await
}

/// The member's assistant line on the hub, running: the webhook fixture
/// (`crates/plugin/tests/fixtures/webhook-channel`), copied, its manifest
/// declaring reactions, edits, deletes and location requests 1:1 too, each
/// thing it is asked to do written down in `sent.jsonl` in its data folder
/// (what is no send as a part of its own kind: [`asked_of_the_line`]), and
/// refused while [`the_line_refuses`]. It needs `node`, as the plugin
/// crate's tests do.
fn a_line(w: &mut World) {
    let from = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let dir = w.scratch.dir.join("example-channel");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(from.join("icon.svg"), dir.join("icon.svg")).unwrap();
    let mut main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let handlers = concat!(
        "const wrote = (to, parts) => {\n",
        "  appendFileSync(`${config.data_dir}/sent.jsonl`, JSON.stringify({ to, parts }) + \"\\n\");\n",
        "  if (existsSync(`${config.data_dir}/refuses`)) throw new Failure(1004, \"the provider refused it\");\n",
        "};\n",
        "const handlers = {\n",
        "  async edit({ to, id, text }) { wrote(to, [{ kind: \"edit\", id, text }]); return {}; },\n",
        "  async delete({ to, id }) { wrote(to, [{ kind: \"delete\", id }]); return {}; },\n",
        "  async request_location({ to }) { wrote(to, [{ kind: \"location_request\" }]); return { requested: true, id: \"loc-1\" }; },\n",
    );
    // Before the fixture knows a message it sent by its key: one the hub asks
    // for again is written down too.
    let known = "    if (idempotency_key && sent[idempotency_key]) return";
    let unknown = "      } else {\n        throw new Failure(-32601, `this channel does not send ${part.kind}`);";
    for (found, patched) in [
        ("import { createWriteStream,", "import { appendFileSync, createWriteStream, existsSync,".to_owned()),
        ("const handlers = {\n", handlers.to_owned()),
        (known, format!("    wrote(to, parts);\n{known}")),
        (unknown, format!("      }} else if (part.kind === \"reaction\") {{\n        // Written down above.\n{unknown}")),
    ] {
        assert!(main.contains(found), "the fixture has: {found}");
        main = main.replacen(found, &patched, 1);
    }
    std::fs::write(dir.join("main.mjs"), main).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    let does = &mut manifest["capabilities"];
    does["send"].as_array_mut().unwrap().push(json!("reaction"));
    does["features"]["direct"].as_array_mut().unwrap().extend(["reaction", "edit", "delete", "location_request"].map(|feature| json!(feature)));
    std::fs::write(dir.join("pill-plugin.json"), manifest.to_string()).unwrap();
    let package = pill_plugin::manifest::Package::open(&dir).unwrap();
    let install = pill_hub::channels::install_of(&package, pill_proto::PluginSource::File { path: dir.display().to_string() }).unwrap();
    w.member.get("secret", json!({ "name": "example/token", "value": "a-token" }));
    w.member.get("secret", json!({ "name": "example/webhook", "value": WEBHOOK_SECRET }));
    w.member.done("plugin.install", serde_json::to_value(&install).unwrap());
    w.member.done(
        "channel.add",
        json!({
            "name": LINE,
            "plugin": install.id,
            "assistant": true,
            "member_address": { "kind": "username", "address": "@owner" },
            "secrets": [{ "name": "token", "secret_ref": "example/token" }, { "name": "webhook", "secret_ref": "example/webhook" }]
        }),
    );
    the_line_runs(w);
}

/// Waits until [`a_line`] runs: the hub's webhook address turns away a post
/// without its secret.
fn the_line_runs(w: &World) {
    wait("the line, running", SOON, || posted(w, "not-it", &json!({})).filter(|code| *code == 401).map(|_| ()));
}

const WEBHOOK_SECRET: &str = "a-webhook-secret";

/// What the hub's webhook address answers `body`, posted to [`a_line`] with
/// `secret`: none while nothing listens there.
fn posted(w: &World, secret: &str, body: &Value) -> Option<u16> {
    use std::io::{Read, Write};
    let hooks = std::fs::read_to_string(w.hub.config.data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok()?;
    let mut stream = std::net::TcpStream::connect(&hooks).ok()?;
    let body = body.to_string();
    let request = format!("POST /hooks/{LINE} HTTP/1.1\r\nHost: {hooks}\r\nx-secret: {secret}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    answer.split_whitespace().nth(1)?.parse().ok()
}

/// What [`a_line`] was asked to do, in order: each part but a typing
/// signal, and to whom.
fn asked_of_the_line(w: &World) -> Vec<(String, Value)> {
    let folders = std::fs::read_dir(w.hub.config.data.join("channels")).into_iter().flatten().flatten();
    let mut out = Vec::new();
    for lines in folders.filter_map(|folder| std::fs::read_to_string(folder.path().join("sent.jsonl")).ok()) {
        for sent in lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()) {
            for part in sent["parts"].as_array().unwrap().iter().filter(|part| part["kind"] != "typing") {
                out.push((sent["to"]["address"].as_str().unwrap().to_owned(), part.clone()));
            }
        }
    }
    out
}

/// Has [`a_line`], asked for something once already, refuse all it is asked
/// from now on, as its provider's no, or take it again.
fn the_line_refuses(w: &World, refuses: bool) {
    let mut folders = std::fs::read_dir(w.hub.config.data.join("channels")).unwrap().flatten().map(|folder| folder.path());
    let folder = folders.find(|folder| folder.join("sent.jsonl").exists()).expect("the line's data folder");
    if refuses {
        std::fs::write(folder.join("refuses"), "").unwrap();
    } else {
        std::fs::remove_file(folder.join("refuses")).unwrap();
    }
}

/// The words that went out on [`a_line`], in order, and to whom.
fn went_out(w: &World) -> Vec<(String, String)> {
    asked_of_the_line(w).into_iter().filter(|(_, part)| part["kind"] == "text").map(|(to, part)| (to, part["text"].as_str().unwrap().to_owned())).collect()
}

/// The owner's assistant thread, its turn on their message (`m1`) on
/// [`a_line`] under way, and a stranger's message there held as a request.
async fn the_assistant_and_a_waiting_sender(w: &mut World) -> (ThreadId, String) {
    // Held without a word, so nothing goes out but what the test sends.
    w.member.done("assistant.policy.set_unknown", json!({ "policy": { "mode": "hold_silent" } }));
    for (from, text, id) in [("@owner", "On for 6?", "m1"), ("@stranger", "Are you open?", "s1")] {
        let message = json!({ "type": "message", "from": from, "text": text, "id": id, "at": 1_900_000_000_000_i64 });
        assert_eq!(posted(w, WEBHOOK_SECRET, &message), Some(200), "{from}");
    }
    // The line holds what comes in a moment, by the hub's clock.
    let request = wait("the stranger, held", SOON, || {
        w.clock.advance(1_000);
        let rows = w.member.get("rows", json!({ "kind": "assistant_request" }));
        rows.as_array().into_iter().flatten().find(|row| row["row"]["from"]["address"] == "@stranger").and_then(|row| row["row"]["id"].as_str()).map(str::to_owned)
    });
    let (thread, turn) = w
        .node
        .until("the owner's message as a turn", |frame| match frame {
            HubFrame::StartTurn(turn) => Some((turn.thread.clone(), turn.id.clone())),
            _ => None,
        })
        .await;
    w.node.applied(&turn).await;
    (thread, request)
}

/// A message on a channel given up in the writer's queue never goes out,
/// nor is a file it names read or kept: it goes only once the record took
/// it. Asked for again, it goes out once, whatever is given up or told again
/// after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_channel_message_given_up_in_the_writers_queue_never_goes_out() {
    let mut w = start_for_a_line("busy-cancel-channel").await;
    a_line(&mut w);
    let thread = at_home(&mut w, "Messages", "/work/brand").await;
    let before = kept_ids(&w);
    let words = json!({ "channel": LINE, "to": "member", "messages": ["The banners are up"] });

    let held = hold_writer(&w).await;
    let calls = [("c1", "channel_send"), ("c2", "channel_send")];
    w.node.send(&frame("c1", &thread, "channel_send", words.clone())).await;
    w.node.send(&frame("c2", &thread, "channel_send", json!({ "channel": LINE, "to": "member", "messages": ["The hero"], "attachments": ["/work/brand/shots/hero.png"] }))).await;
    for (call, _) in &calls {
        assert!(!begun_in_the_writers_queue(&w, &thread, call), "{call}: waiting for the writer, it has not begun");
    }
    given_up(&mut w, &thread, &calls).await;
    held.release().await;
    never_done(&mut w, &thread, &calls).await;
    assert!(went_out(&w).is_empty(), "given up, and it went out: {:?}", went_out(&w));
    assert_eq!(kept_ids(&w), before, "no file kept for one given up");

    // Asked for again: it goes out once, the same call told again too.
    let sent = call_ok(&mut w, "c3", &thread, "channel_send", words.clone()).await;
    assert_eq!(sent["output"]["kind"], "channel_sent", "{sent}");
    let again = call_ok(&mut w, "c3", &thread, "channel_send", words).await;
    assert_eq!(again, sent);
    assert_eq!(went_out(&w), [("@owner".to_owned(), "The banners are up".to_owned())], "it went out once");
    w.node.close().await;
    w.hub.stop().await;
}

/// The events a change on a line leaves, and what became of each there.
const LEFT_BY_A_CHANGE: &[&str] = &["channel.edited", "channel.unsent", "channel.reacted", "channel.location_requested", "assistant.replied_once", "channel.delivered", "channel.send_failed"];

/// How many events of each kind a change on a line leaves the record has.
fn left_by_a_change(w: &mut World) -> Vec<(&'static str, usize)> {
    let events = w.member.events();
    LEFT_BY_A_CHANGE.iter().map(|kind| (*kind, events.iter().filter(|event| event["kind"] == *kind).count())).collect()
}

/// A reaction, an edit, a message taken back, a request for a location and
/// the assistant's one reply to a waiting sender, each given up in the
/// writer's queue: none is begun there, none reaches the record, and the
/// line is asked for none, as each goes out only once the record took it.
/// Asked for again, each is done once, the same call told again too.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_on_a_line_given_up_in_the_writers_queue_is_never_made() {
    let mut w = start_for_a_line("busy-cancel-line").await;
    a_line(&mut w);
    let (thread, request) = the_assistant_and_a_waiting_sender(&mut w).await;
    let sent = call_ok(&mut w, "s1", &thread, "channel_send", json!({ "to": "member", "messages": ["See you at six"] })).await;
    let message = sent["output"]["message_ids"][0].as_str().unwrap_or_else(|| panic!("its id, given back: {sent}")).to_owned();
    // Each with its answer's kind, and what the line is asked and of whom.
    let changes = [
        ("channel_react", json!({ "emoji": "like" }), "channel_reacted", "@owner", json!({ "kind": "reaction", "to": "m1", "emoji": "like" })),
        ("channel_location_request", json!({ "to": "member" }), "channel_location_requested", "@owner", json!({ "kind": "location_request" })),
        ("assistant_request_reply_once", json!({ "request": request, "text": "We open at nine" }), "channel_sent", "@stranger", json!({ "kind": "text", "text": "We open at nine" })),
        ("channel_edit", json!({ "message_id": message, "text": "See you at seven" }), "channel_edited", "@owner", json!({ "kind": "edit", "id": message, "text": "See you at seven" })),
        ("channel_unsend", json!({ "message_id": message }), "channel_unsent", "@owner", json!({ "kind": "delete", "id": message })),
    ];
    let replied = |w: &mut World| {
        let rows = w.member.get("rows", json!({ "kind": "assistant_request" }));
        let row = rows.as_array().unwrap().iter().find(|row| row["row"]["id"] == request.as_str()).expect("the request")["row"].clone();
        assert_eq!(row["state"], "waiting", "{row}");
        row["replied_once"].as_array().map_or(0, Vec::len)
    };
    let (asked_before, left_before, kept_before) = (asked_of_the_line(&w), left_by_a_change(&mut w), kept_ids(&w));
    assert_eq!(asked_before.len(), 1, "the message alone: {asked_before:?}");

    let held = hold_writer(&w).await;
    let ids: Vec<String> = changes.iter().map(|(tool, ..)| format!("given-up-{tool}")).collect();
    let calls: Vec<(&str, &str)> = ids.iter().zip(&changes).map(|(id, (tool, ..))| (id.as_str(), *tool)).collect();
    for ((id, tool), (_, arguments, ..)) in calls.iter().zip(&changes) {
        w.node.send(&frame(id, &thread, tool, arguments.clone())).await;
        assert!(!begun_in_the_writers_queue(&w, &thread, id), "{tool}: waiting for the writer, it has not begun");
    }
    given_up(&mut w, &thread, &calls).await;
    held.release().await;
    never_done(&mut w, &thread, &calls).await;
    assert_eq!(asked_of_the_line(&w), asked_before, "given up, and the line was asked for it");
    assert_eq!(left_by_a_change(&mut w), left_before, "given up, and the record has it");
    assert_eq!((replied(&mut w), kept_ids(&w)), (0, kept_before.clone()), "nothing left of any given up");

    // Asked for again: the line is asked for each once, in turn.
    let mut asked = asked_before;
    for (tool, arguments, kind, to, part) in &changes {
        let id = format!("again-{tool}");
        let done = call_ok(&mut w, &id, &thread, tool, arguments.clone()).await;
        assert_eq!(done["output"]["kind"], *kind, "{tool}: {done}");
        assert_eq!(call_ok(&mut w, &id, &thread, tool, arguments.clone()).await, done, "{tool}: told again");
        asked.push(((*to).to_owned(), part.clone()));
        assert_eq!(asked_of_the_line(&w), asked, "{tool}: once");
    }
    let left: Vec<(&str, usize)> = left_before.iter().map(|(kind, before)| (*kind, before + match *kind { "channel.delivered" => changes.len(), "channel.send_failed" => 0, _ => 1 })).collect();
    assert_eq!(left_by_a_change(&mut w), left, "each in the record once, and that it went out");
    assert_eq!((replied(&mut w), kept_ids(&w)), (1, kept_before));
    w.node.close().await;
    w.hub.stop().await;
}

/// An edit, a message taken back and the assistant's one reply to a waiting
/// sender, each told again after the hub restarted, with no answer kept in
/// memory: answered by what the record says became of it, and the line asked
/// for none a second time. One that went out has its first answer; one the
/// provider refused is said not to have gone, though the line would take it
/// now, and never that the record took it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_on_a_line_told_again_after_a_restart_is_answered_as_it_went_and_not_made_again() {
    let mut w = start_for_a_line("restart-replay-line").await;
    a_line(&mut w);
    let (thread, request) = the_assistant_and_a_waiting_sender(&mut w).await;
    let sent = call_ok(&mut w, "s1", &thread, "channel_send", json!({ "to": "member", "messages": ["See you at six"] })).await;
    let message = sent["output"]["message_ids"][0].as_str().unwrap_or_else(|| panic!("its id, given back: {sent}")).to_owned();
    // Each with its answer's kind, and what the line is asked and of whom.
    let changes = [
        ("channel_edit", json!({ "message_id": message, "text": "See you at seven" }), "channel_edited", "@owner", json!({ "kind": "edit", "id": message, "text": "See you at seven" })),
        ("channel_unsend", json!({ "message_id": message }), "channel_unsent", "@owner", json!({ "kind": "delete", "id": message })),
        ("assistant_request_reply_once", json!({ "request": request, "text": "We open at nine" }), "channel_sent", "@stranger", json!({ "kind": "text", "text": "We open at nine" })),
    ];
    let (mut asked, left_before) = (asked_of_the_line(&w), left_by_a_change(&mut w));
    assert_eq!(asked.len(), 1, "the message alone: {asked:?}");

    // Each refused by the provider, then each done: the line is asked twice.
    the_line_refuses(&w, true);
    for (tool, arguments, _, to, part) in &changes {
        let why = call(&mut w, &format!("refused-{tool}"), &thread, tool, arguments.clone()).await.expect_err(tool);
        assert!(why.contains("the provider refused it"), "{tool}: {why}");
        asked.push(((*to).to_owned(), part.clone()));
        assert_eq!(asked_of_the_line(&w), asked, "{tool}: once");
    }
    the_line_refuses(&w, false);
    let mut first = Vec::new();
    for (tool, arguments, kind, to, part) in &changes {
        let done = call_ok(&mut w, &format!("done-{tool}"), &thread, tool, arguments.clone()).await;
        assert_eq!(done["output"]["kind"], *kind, "{tool}: {done}");
        asked.push(((*to).to_owned(), part.clone()));
        assert_eq!(asked_of_the_line(&w), asked, "{tool}: once");
        first.push(done["output"].clone());
    }
    // The record takes the reply before it has an id: the id it went out as
    // is in the answer told again only when read from its delivery.
    assert!(first[2]["message_ids"][0].as_str().is_some_and(|id| !id.is_empty()), "the reply's id: {}", first[2]);
    let left = left_by_a_change(&mut w);
    let of_each: Vec<(&str, usize)> = left_before
        .iter()
        .map(|(kind, before)| {
            let more = match *kind {
                "channel.edited" | "channel.unsent" | "assistant.replied_once" => 2,
                "channel.delivered" | "channel.send_failed" => changes.len(),
                _ => 0,
            };
            (*kind, before + more)
        })
        .collect();
    assert_eq!(left, of_each, "each in the record twice, and what became of it");

    let mut w = restarted(w).await;
    the_line_runs(&w);
    for ((tool, arguments, ..), first) in changes.iter().zip(&first) {
        let again = call_ok(&mut w, &format!("done-{tool}"), &thread, tool, arguments.clone()).await;
        assert_eq!(again["replayed"], true, "{tool}: by the record, not an answer kept in memory: {again}");
        assert_eq!(again["output"], *first, "{tool}: answered as the first time");
        let why = call(&mut w, &format!("refused-{tool}"), &thread, tool, arguments.clone()).await.expect_err(tool);
        assert!(why.contains(&format!("nothing went out on {LINE}: ")) && why.contains("the provider refused it"), "{tool}: it did not go, and is not said to have: {why}");
        assert_eq!(asked_of_the_line(&w), asked, "{tool}: the line is not asked again");
    }
    assert_eq!(left_by_a_change(&mut w), left, "told again, and the record has no more of any");

    // The line does go out after the restart: the next thing it is asked is
    // new, so none of those told again is on its way.
    call_ok(&mut w, "s2", &thread, "channel_send", json!({ "to": "member", "messages": ["On my way"] })).await;
    asked.push(("@owner".to_owned(), json!({ "kind": "text", "text": "On my way" })));
    assert_eq!(asked_of_the_line(&w), asked, "the new message alone");
    w.node.close().await;
    w.hub.stop().await;
}
