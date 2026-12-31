//! A node's frames whose taking waits on the record (a job's state read and
//! written, the threads its usage names) never hold up the frames behind
//! them on its connection: while every reader of the record is held, they
//! wait in their connection's lanes, and the frames behind them (a piece of
//! a transcript, a folder pack's start and end) are taken at once. Once the
//! record reads again, each lane takes its frames in the order they came,
//! also after the connection closed, and while the hub drains before it
//! stops.
//!
//! Before, the connection's one reader took each frame in turn and waited
//! on the job's record read: everything behind it (a folder pack's
//! `Started`, a file's piece, a tool call) waited too, long enough for a
//! pack's 20 seconds to start to run out ("Its machine did not start it").
//!
//! Run with `cargo test -p pill-hub --test nodes node_lanes::`.

use crate::common;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::nodes::LANES_BEFORE_HELLO;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::wire::{HubFrame, JobOut, JobOutKind, NodeFrame, StartTurn, UsageFrame};
use pill_proto::{IdGen, JobId, NodeId, ThreadId};
use serde_json::{json, Value};

const NODE_KEY: &str = "the-key-this-node-was-given";

/// What the node's importer sends for its fixture transcript: two usage
/// events (`crates/node/tests/usage.rs` checks it makes exactly this).
const USAGE_FRAME: &str = include_str!("../../../node/tests/fixtures/usage_frame.json");

/// A sandbox provider's plugin that keeps each sandbox as a folder of its
/// own beside itself (as in `sandbox_jobs.rs`).
#[cfg(unix)]
const MOCK: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock","fields":{}}' ;;
create) n="sb-$$"; mkdir "$root/$n"; echo "$n" >> "$here/made"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; if [ -d "$root/$1" ]; then echo "{\"id\":\"$1\",\"state\":\"running\"}"; else echo '{"error":{"code":"not_found"}}'; exit 1; fi ;;
exec) shift; id="$1"; shift; cd "$root/$id" || exit 1; exec "$@" ;;
destroy) shift; rm -rf "$root/$1"; echo "$1" >> "$here/destroyed"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

/// A hub, its owner, a node paired and welcomed, and a thread of a project
/// that runs on that node.
struct Setup {
    scratch: Scratch,
    config: Config,
    clock: Arc<ManualClock>,
    owner: String,
    hub: Hub,
    member: Client,
    node: StandIn,
    node_id: NodeId,
    me: ThreadId,
}

async fn setup(name: &str) -> Setup {
    let scratch = Scratch::new(name);
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let clock = Arc::new(ManualClock::at(now_ms()));
    let config = Config::at(&data);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config.clone(), clock.clone()).await.unwrap();
    let node_id: NodeId = IdGen::new().id(1);
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(NODE_KEY) }));
    member.harness("a-harness");
    let (project, _) = member.project_with("Builds", json!({ "harness": "a-harness" }));
    let (mut node, _) = StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY).await;
    let me = worker(&mut member, &mut node, &project).await;
    Setup { scratch, config, clock, owner, hub, member, node, node_id, me }
}

/// A thread of the project, started on the node, so its jobs run there.
async fn worker(client: &mut Client, node: &mut StandIn, project: &str) -> ThreadId {
    let thread = client.created("thread.create", json!({ "title": "Builder", "project": project, "harness": "a-harness" }));
    let tid = thread_id(&thread);
    client.done("thread.send", json!({ "thread": thread, "text": "Build it" }));
    let turn: StartTurn = node
        .until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if turn.thread == tid => Some(turn.clone()),
            _ => None,
        })
        .await;
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(&tid, 1, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, &tid, 1)).await;
    tid
}

/// A job of the thread, sent to the node.
async fn node_job(s: &mut Setup, command: &str) -> JobId {
    let job = JobId::parse(&s.member.created("job.start", json!({ "thread": s.me, "command": command }))).unwrap();
    s.node.until("the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    job
}

/// `job.output` as the member reads it.
fn output(member: &mut Client, job: &JobId) -> Value {
    let answer = member.ask(json!({ "do": "read", "name": "job.output", "args": { "job": job, "after": 0 } }));
    assert_eq!(answer["ok"], true, "{answer}");
    answer["result"].clone()
}

/// Every reader of the record held, as by long reads (more reads than
/// there are readers: the rest wait in line behind them).
struct Held {
    held: Arc<AtomicBool>,
    reads: Vec<tokio::task::JoinHandle<Result<(), pill_hub::record::RecordError>>>,
}

impl Held {
    async fn every_reader(hub: &Hub) -> Held {
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicUsize::new(0));
        let reads = (0..16)
            .map(|_| {
                let (record, held, inside) = (hub.record.clone(), held.clone(), inside.clone());
                tokio::spawn(async move {
                    record
                        .read(move |_| {
                            inside.fetch_add(1, Ordering::SeqCst);
                            while held.load(Ordering::SeqCst) {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Ok(())
                        })
                        .await
                })
            })
            .collect();
        wait("the record's readers, all held", SOON, || (inside.load(Ordering::SeqCst) >= hub.record.readers()).then_some(()));
        tokio::time::sleep(Duration::from_millis(200)).await;
        Held { held, reads }
    }

    async fn release(self) {
        self.held.store(false, Ordering::SeqCst);
        for read in self.reads {
            read.await.unwrap().unwrap();
        }
    }
}

/// The record's writer held, as by one long write: every command waits in
/// line behind it, while the record's readers go on reading.
struct HeldWriter {
    held: Arc<AtomicBool>,
    write: tokio::task::JoinHandle<Result<(), pill_hub::record::RecordError>>,
}

impl HeldWriter {
    async fn on(hub: &Hub) -> HeldWriter {
        let held = Arc::new(AtomicBool::new(true));
        let inside = Arc::new(AtomicBool::new(false));
        let write = {
            let (record, held, inside) = (hub.record.clone(), held.clone(), inside.clone());
            tokio::spawn(async move {
                record
                    .maintain(move |_| {
                        inside.store(true, Ordering::SeqCst);
                        while held.load(Ordering::SeqCst) {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(())
                    })
                    .await
            })
        };
        wait("the record's writer, held", SOON, || inside.load(Ordering::SeqCst).then_some(()));
        HeldWriter { held, write }
    }

    async fn release(self) {
        self.held.store(false, Ordering::SeqCst);
        self.write.await.unwrap().unwrap();
    }
}

/// Reads frames until `wanted` picks one, counting on the way every stop
/// of `job` the hub sent the node.
async fn until_counting_stops<T>(node: &mut StandIn, what: &str, job: &JobId, stops: &mut usize, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
    node.until(what, |frame| {
        if matches!(frame, HubFrame::StopJob(stop) if stop.job == *job) {
            *stops += 1;
        }
        wanted(frame)
    })
    .await
}

/// The frames the hub sent the node until it is quiet for a moment,
/// counting every stop of `job`.
async fn stops_until_quiet(node: &mut StandIn, job: &JobId) -> usize {
    let mut stops = 0;
    while let Ok(frame) = node.next(Duration::from_millis(500)).await {
        if matches!(&frame, HubFrame::StopJob(stop) if stop.job == *job) {
            stops += 1;
        }
    }
    stops
}

/// The fixture's usage, one event per frame, each naming the thread (so
/// its taking reads the record), numbered 1 and 2 in the node's queue.
fn usage_frames(thread: &ThreadId) -> (UsageFrame, UsageFrame) {
    let whole: UsageFrame = serde_json::from_str(USAGE_FRAME).expect("the node's fixture frame reads");
    let one = |at: usize| {
        let mut frame = whole.clone();
        frame.upto = at as u64 + 1;
        frame.events = vec![whole.events[at].clone()];
        frame.events[0].thread = Some(thread.to_string());
        frame
    };
    (one(0), one(1))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_frame_waiting_on_the_record_holds_up_nothing_behind_it() {
    let mut s = setup("node-lanes").await;
    let job = node_job(&mut s, "cargo build").await;
    let me = s.me.clone();
    let held = Held::every_reader(&s.hub).await;
    let mut stops = 0;

    // The job's start, whose taking reads the record, and a piece of the
    // thread's transcript right behind it on the same connection.
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 2, 1, false, "still here"))).await;
    tokio::time::timeout(Duration::from_secs(5), until_counting_stops(&mut s.node, "the piece behind the job's start, acknowledged", &job, &mut stops, |frame| acked(frame, &me, 2)))
        .await
        .expect("a frame behind one that waits on the record is taken at once");
    // Its end, after its start, while the record is still held.
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 3, 2, false, "and here"))).await;
    tokio::time::timeout(Duration::from_secs(5), until_counting_stops(&mut s.node, "the piece behind the job's end, acknowledged", &job, &mut stops, |frame| acked(frame, &me, 3)))
        .await
        .expect("a frame behind one that waits on the record is taken at once");

    // The record reads again: the job's frames are taken, in their order.
    held.release().await;
    let read = wait("the job's end", SOON, || {
        let read = output(&mut s.member, &job);
        (read["state"] == "done").then_some(read)
    });
    assert_eq!(read["exit_code"], 0, "{read}");
    // Taken out of order (its end before its start), the start would find
    // the job ended and have the node stop it: the state would read done
    // all the same.
    stops += stops_until_quiet(&mut s.node, &job).await;
    assert_eq!(stops, 0, "the job its node started and ended is never stopped there");

    let Setup { hub, member, node, .. } = s;
    node.close().await;
    drop(member);
    hub.stop().await;
}

/// More of a job's frames than its connection's jobs lane holds (1024) while
/// its start waits on the record: the reader itself is held up on the first
/// with no room, those behind it read ahead.
#[cfg(unix)]
fn past_a_full_lane(job: &JobId) -> impl Iterator<Item = NodeFrame> + '_ {
    (0..1024 + 8).map(|n| NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Printed { stream: pill_proto::wire::JobStream::Stdout, text: format!("{n}\n") } }))
}

/// A folder pack's frames are only handed to the pack that waits for them,
/// as the connection's reader reads them: never behind the jobs lane, nor
/// behind a frame the reader is held up on. With a job's start held there by
/// the record and the lane full behind it, a pack's start and end still get
/// through at once: the pack ends, and the hub has the node clean it up
/// right away.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_packs_frames_are_taken_at_once_while_the_jobs_lane_waits() {
    let mut s = setup("node-lanes-pack").await;
    let job = node_job(&mut s, "cargo build").await;

    // A provider for sandbox jobs, and one with a folder: the hub has the
    // thread's machine pack it first, as a command of its own.
    let plugin_dir = s.scratch.dir.join("plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let plugin = plugin_dir.join("pill-sandbox-mock");
    std::fs::write(&plugin, MOCK).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    s.member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock", "fields": {}, "use_for_heavy_jobs": true }));
    let sandboxed = JobId::parse(&s.member.created("job.start", json!({ "thread": s.me, "command": "true", "sandbox": { "folder": "/work/builds" } }))).unwrap();
    let pack = s
        .node
        .until("the folder's pack, sent", |frame| match frame {
            HubFrame::RunJob(run) if run.job != job && run.job != sandboxed => Some(run.job.clone()),
            _ => None,
        })
        .await;

    let held = Held::every_reader(&s.hub).await;
    let mut stops = 0;
    // The job's start waits in the jobs lane on the record, which fills...
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    for frame in past_a_full_lane(&job) {
        s.node.send(&frame).await;
    }
    // ...and the pack, right behind it, starts and fails.
    s.node.send(&NodeFrame::JobOut(JobOut { job: pack.clone(), out: JobOutKind::Started })).await;
    s.node.send(&NodeFrame::JobOut(JobOut { job: pack.clone(), out: JobOutKind::Ended { exit_code: Some(1), stopped: false } })).await;
    let known = [job.clone(), sandboxed.clone(), pack.clone()];
    tokio::time::timeout(
        Duration::from_secs(3),
        until_counting_stops(&mut s.node, "the pack's clean-up, sent", &job, &mut stops, |frame| match frame {
            HubFrame::RunJob(run) if !known.contains(&run.job) => Some(()),
            _ => None,
        }),
    )
    .await
    .expect("a pack's start and end are taken at once, while the full jobs lane holds the reader up");

    // The record reads again: the job's start, then its end, are taken.
    held.release().await;
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    let read = wait("the job's end", SOON, || {
        let read = output(&mut s.member, &job);
        (read["state"] == "done").then_some(read)
    });
    assert_eq!(read["exit_code"], 0, "{read}");
    stops += stops_until_quiet(&mut s.node, &job).await;
    assert_eq!(stops, 0, "the job its node started is never stopped there");

    let Setup { hub, member, node, .. } = s;
    node.close().await;
    drop(member);
    hub.stop().await;
}

/// A sandbox provider's plugin whose sandboxes run threads: each a folder,
/// reached at the port kept in `port` beside it.
#[cfg(unix)]
const CLOUD: &str = r#"#!/bin/sh
here=$(dirname "$0"); root="$here/boxes"; mkdir -p "$root"
c="$1"; shift
case "$c" in
describe) echo '{"api":1,"name":"Mock Cloud","create":["project","ttl","inbound"],"fields":{"live_sandboxes":true,"stop_action":true},"capabilities":{"endpoint":true,"resume":true}}' ;;
create) n="sb-$$"; mkdir "$root/$n"; echo "{\"id\":\"$n\",\"state\":\"starting\"}" ;;
status) shift; echo "{\"id\":\"$1\",\"state\":\"running\"}" ;;
endpoint) shift; echo "{\"url\":\"http://127.0.0.1:$(cat "$here/port")/?_token=tok-$1\",\"port\":41932,\"public\":false}" ;;
exec) cat > /dev/null ;;
list) echo '{"sandboxes":[],"next":null}' ;;
stop) shift; echo "{\"id\":\"$1\",\"state\":\"stopped\"}" ;;
destroy) shift; rm -rf "$root/$1"; echo "{\"id\":\"$1\",\"state\":\"destroyed\"}" ;;
*) echo '{"error":{"code":"unsupported"}}'; exit 3 ;;
esac
"#;

#[cfg(unix)]
type Link = tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>;

/// The hub's connection to a sandbox's server, taken from `listener`, its
/// hello said and welcomed.
#[cfg(unix)]
async fn linked(listener: &tokio::net::TcpListener) -> Link {
    use futures_util::SinkExt;
    use pill_proto::wire::{THREAD_BASES_FEATURE, WIRE_VERSION};
    let (stream, _) = listener.accept().await.unwrap();
    let mut link = tokio_tungstenite::accept_async(stream).await.unwrap();
    let node: NodeId = IdGen::new().id(1);
    let hello = json!({
        "frame": "hello", "wire": WIRE_VERSION, "node": node, "key": "a-sandbox-servers-own-key", "engine": "stand-in",
        "version": pill_hub::config::VERSION, "features": ["gateway_tunnel", THREAD_BASES_FEATURE],
    });
    link.send(tokio_tungstenite::tungstenite::Message::Text(hello.to_string())).await.unwrap();
    link_until(&mut link, "the welcome", |frame| matches!(frame, HubFrame::Welcome(_)).then_some(())).await;
    link
}

#[cfg(unix)]
async fn link_send(link: &mut Link, frame: &NodeFrame) {
    use futures_util::SinkExt;
    link.send(tokio_tungstenite::tungstenite::Message::Text(serde_json::to_string(frame).unwrap())).await.unwrap();
}

/// Reads the hub's frames off a sandbox's link until `wanted` picks one.
#[cfg(unix)]
async fn link_until<T>(link: &mut Link, what: &str, mut wanted: impl FnMut(&HubFrame) -> Option<T>) -> T {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;
    let found = tokio::time::timeout(SOON, async {
        loop {
            match link.next().await {
                Some(Ok(Message::Text(text))) => {
                    if let Some(found) = serde_json::from_str::<HubFrame>(&text).ok().as_ref().and_then(&mut wanted) {
                        return found;
                    }
                }
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => panic!("the link ended, waiting for {what}"),
                Some(Ok(_)) => {}
            }
        }
    })
    .await;
    found.unwrap_or_else(|_| panic!("no {what} in time"))
}

/// As [`a_packs_frames_are_taken_at_once_while_the_jobs_lane_waits`], of a
/// thread in a cloud sandbox, over the link the hub dialled: with its usage
/// and a job's start held in the link's lanes by the record, the jobs lane
/// full, the start and end of its folder's pack still get through at once. Before, the link's
/// one reader waited on the record, and the pack was given up ("The folder
/// could not be sent: Its machine did not start it").
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_packs_frames_are_taken_at_once_over_a_sandboxs_link_while_its_lanes_wait() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("link-lanes-pack");
    let (data, here) = (scratch.dir.join("hub"), scratch.dir.join("plugin"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&here).unwrap();
    let plugin = here.join("pill-sandbox-mock");
    std::fs::write(&plugin, CLOUD).unwrap();
    std::fs::set_permissions(&plugin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    std::fs::write(here.join("port"), listener.local_addr().unwrap().port().to_string()).unwrap();

    let clock = Arc::new(ManualClock::at(now_ms()));
    let mut config = Config::at(&data);
    // Never dialled here: a sandbox's link is made only with a gateway.
    config.models_address = Some("http://127.0.0.1:1".into());
    config.sandbox_loopback_endpoints = true;
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    member.harness("a-harness");
    member.done("sandbox_provider.add", json!({ "kind": "custom", "plugin": plugin, "name": "Mock Cloud", "use_for_heavy_jobs": true }));
    let providers = hub.record.read(|store| store.find::<pill_proto::Workspace>(pill_proto::WORKSPACE_KEY)).await.unwrap().unwrap().sandbox_providers;
    let thread = member.created("thread.create", json!({ "title": "Builder", "harness": "a-harness" }));
    member.done("thread.set_target", json!({ "thread": thread, "target": format!("sandbox:{}", providers[0].id) }));
    let me = thread_id(&thread);
    let (made, mut link) = tokio::join!(hub.sandbox_links.ensure_ready(&me, &providers, Default::default()), linked(&listener));
    made.expect("the thread's sandbox is reached");

    let job = JobId::parse(&member.created("job.start", json!({ "thread": thread, "command": "cargo build" }))).unwrap();
    link_until(&mut link, "the job, sent", |frame| matches!(frame, HubFrame::RunJob(run) if run.job == job).then_some(())).await;
    let sandboxed = JobId::parse(&member.created("job.start", json!({ "thread": thread, "command": "true", "sandbox": { "folder": "/work/builds" } }))).unwrap();
    let pack = link_until(&mut link, "the folder's pack, sent", |frame| match frame {
        HubFrame::RunJob(run) if run.job != job && run.job != sandboxed => Some(run.job.clone()),
        _ => None,
    })
    .await;

    let held = Held::every_reader(&hub).await;
    let (first, _) = usage_frames(&me);
    link_send(&mut link, &NodeFrame::Usage(first.clone())).await;
    link_send(&mut link, &NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    for frame in past_a_full_lane(&job) {
        link_send(&mut link, &frame).await;
    }
    link_send(&mut link, &NodeFrame::JobOut(JobOut { job: pack.clone(), out: JobOutKind::Started })).await;
    link_send(&mut link, &NodeFrame::JobOut(JobOut { job: pack.clone(), out: JobOutKind::Ended { exit_code: Some(1), stopped: false } })).await;
    let known = [job.clone(), sandboxed, pack];
    tokio::time::timeout(
        Duration::from_secs(5),
        link_until(&mut link, "the pack's clean-up, sent", |frame| {
            assert!(!matches!(frame, HubFrame::UsageAck(_)), "no usage is taken while the record is held");
            matches!(frame, HubFrame::RunJob(run) if !known.contains(&run.job)).then_some(())
        }),
    )
    .await
    .expect("a pack's start and end are taken at once, while the link's full lane holds its reader up");

    // The record reads again: what waited in the lanes is taken.
    held.release().await;
    link_until(&mut link, "the usage, acknowledged", |frame| matches!(frame, HubFrame::UsageAck(ack) if ack.upto == first.upto).then_some(())).await;
    link_send(&mut link, &NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    let read = wait("the job's end", SOON, || {
        let read = output(&mut member, &job);
        (read["state"] == "done").then_some(read)
    });
    assert_eq!(read["exit_code"], 0, "{read}");

    drop((link, member));
    hub.stop().await;
}

/// A node's usage waits in the connection's stores lane while the record
/// is held: a piece of a transcript behind it is taken at once, and once
/// the record reads again the usage is taken and acknowledged in the
/// order it came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_stores_lane_takes_its_frames_in_order_and_holds_up_nothing() {
    let mut s = setup("node-lanes-stores").await;
    let me = s.me.clone();
    let (first, second) = usage_frames(&me);
    let held = Held::every_reader(&s.hub).await;

    s.node.send(&NodeFrame::Usage(first.clone())).await;
    s.node.send(&NodeFrame::Usage(second.clone())).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 2, 1, false, "still here"))).await;
    let mut early = Vec::new();
    tokio::time::timeout(
        Duration::from_secs(5),
        s.node.until("the piece behind the usage, acknowledged", |frame| {
            if let HubFrame::UsageAck(ack) = frame {
                early.push(ack.upto);
            }
            acked(frame, &me, 2)
        }),
    )
    .await
    .expect("a frame behind usage that waits on the record is taken at once");
    assert!(early.is_empty(), "no usage is taken while the record is held: {early:?}");

    held.release().await;
    let mut acks = Vec::new();
    while acks.len() < 2 {
        let ack = s
            .node
            .until("the usage, acknowledged", |frame| match frame {
                HubFrame::UsageAck(ack) => Some(ack.clone()),
                _ => None,
            })
            .await;
        assert_eq!(ack.epoch, first.epoch);
        acks.push(ack.upto);
    }
    assert_eq!(acks, vec![first.upto, second.upto], "taken and acknowledged in the order they came");
    assert_eq!(s.hub.usage.import_held(s.node_id.as_str()), (second.upto, first.epoch.clone()));

    let Setup { hub, member, node, .. } = s;
    node.close().await;
    drop(member);
    hub.stop().await;
}

/// The connection closes while its lanes still wait on the record: what
/// they were given is taken all the same once it reads again, a job's end
/// and the node's usage are not lost with the connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_lanes_hold_when_the_connection_closes_is_still_taken() {
    let mut s = setup("node-lanes-closed").await;
    let job = node_job(&mut s, "cargo build").await;
    let me = s.me.clone();
    let (first, _) = usage_frames(&me);
    let held = Held::every_reader(&s.hub).await;

    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    s.node.send(&NodeFrame::Usage(first.clone())).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 2, 1, false, "last words"))).await;
    tokio::time::timeout(Duration::from_secs(5), s.node.until("the last piece, acknowledged", |frame| acked(frame, &me, 2)))
        .await
        .expect("a frame behind the lanes is taken at once");
    let Setup { hub, mut member, node, node_id, .. } = s;
    node.close().await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    held.release().await;
    let read = wait("the job's end, taken after its connection closed", SOON, || {
        let read = output(&mut member, &job);
        (read["state"] != "queued" && read["state"] != "running").then_some(read)
    });
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64()), (Some("done"), Some(0)), "{read}");
    wait("the usage, taken after its connection closed", SOON, || (hub.usage.import_held(node_id.as_str()).0 == first.upto).then_some(()));

    drop(member);
    hub.stop().await;
}

/// A job's end the node said just before its connection went, still
/// waiting in that connection's jobs lane, is taken before the node's next
/// hello puts its jobs right: the job ends done, as the node said, never
/// failed as lost meanwhile. Through the hub as it runs: the node's
/// connection, its lanes, its next hello and welcome.
///
/// The old jobs lane is held up behind another job's end, which waits on
/// the record's writer; the record still reads, so the node is welcomed
/// again at once and putting its jobs right could read the record at once.
/// Were that done without waiting for the old lane, it would find the job
/// running and named by no hello, and fail it as lost: a failure written
/// before the end the lane still holds, and the record keeps the first end.
///
/// A third job, started and never ended, is lost all the same: once the
/// old lane let go it is failed at once, well inside how long a hello waits
/// for its earlier lanes. Were the lanes open snapshotted after the new
/// connection opened its own, the hello would wait on that one too (open
/// as long as the connection is) and fail it only once that wait ran out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_jobs_end_left_in_the_last_connections_lane_is_taken_before_the_next_hello_puts_its_jobs_right() {
    let mut s = setup("node-lanes-reconnect").await;
    let ahead = node_job(&mut s, "cargo build").await;
    let job = node_job(&mut s, "cargo test").await;
    let lost = node_job(&mut s, "cargo bench").await;
    let me = s.me.clone();
    for started in [&ahead, &job, &lost] {
        s.node.send(&NodeFrame::JobOut(JobOut { job: started.clone(), out: JobOutKind::Started })).await;
        wait("the job, running", SOON, || (output(&mut s.member, started)["state"] == "running").then_some(()));
    }
    let writer = HeldWriter::on(&s.hub).await;

    // The first job's end waits in the jobs lane on the writer; the job's
    // end waits behind it, not yet taken; a piece of the transcript behind
    // both is taken at once, so the reader has handed both to the lane.
    s.node.send(&NodeFrame::JobOut(JobOut { job: ahead.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 2, 1, false, "last words"))).await;
    tokio::time::timeout(Duration::from_secs(5), s.node.until("the last piece, acknowledged", |frame| acked(frame, &me, 2)))
        .await
        .expect("a frame behind the jobs lane is taken at once");

    // The connection goes (no drain) and the node dials again, running
    // nothing: welcomed while the writer is still held.
    let Setup { hub, mut member, node, node_id, .. } = s;
    node.close().await;
    let (node, _) = tokio::time::timeout(Duration::from_secs(5), StandIn::welcomed(&format!("ws://{}", hub.node_address()), node_id.as_str(), NODE_KEY))
        .await
        .expect("welcomed again while the record's writer is held");
    let welcomed = std::time::Instant::now();
    // Long enough for a hello that did not wait for the old lane to read
    // the record and fail the job (its failure then queued for the writer,
    // ahead of the end the lane holds); well inside how long a hello waits
    // for an earlier connection's jobs lane.
    tokio::time::sleep(Duration::from_millis(500)).await;

    // The writer goes on: the old lane takes both ends, then lets go.
    writer.release().await;
    // The job no hello named and no end came for: failed as lost once the
    // old lane let go, not once the hello's wait for its lanes ran out.
    let read = wait("the lost job, failed", SOON, || {
        let read = output(&mut member, &lost);
        (read["state"] != "queued" && read["state"] != "running").then_some(read)
    });
    let failed_after = welcomed.elapsed();
    assert_eq!(read["state"], "failed", "named by no hello, and no end came: lost: {read}");
    assert!(
        failed_after < LANES_BEFORE_HELLO - Duration::from_millis(1500),
        "failed {failed_after:?} after the welcome: put right once the old lane let go, well inside the {LANES_BEFORE_HELLO:?} a hello waits for its earlier lanes (never for its own)"
    );
    let read = wait("the job's end", SOON, || {
        let read = output(&mut member, &job);
        (read["state"] != "queued" && read["state"] != "running").then_some(read)
    });
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64()), (Some("done"), Some(0)), "ended as the node said, never failed as lost: {read}");
    let read = wait("the first job's end", SOON, || {
        let read = output(&mut member, &ahead);
        (read["state"] != "queued" && read["state"] != "running").then_some(read)
    });
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64()), (Some("done"), Some(0)), "{read}");

    node.close().await;
    drop(member);
    hub.stop().await;
}

/// The hub drains while a connection's lanes wait on the record: the
/// connection ends, and the drain waits for its lanes, so a job's end and
/// the node's usage they hold are written before the hub stops. The hub
/// started again finds the job done (its sweep fails jobs left open).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drain_waits_for_what_a_closed_connections_lanes_hold() {
    let mut s = setup("node-lanes-drain").await;
    let job = node_job(&mut s, "cargo build").await;
    let me = s.me.clone();
    let (first, _) = usage_frames(&me);
    let held = Held::every_reader(&s.hub).await;

    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Started })).await;
    s.node.send(&NodeFrame::JobOut(JobOut { job: job.clone(), out: JobOutKind::Ended { exit_code: Some(0), stopped: false } })).await;
    s.node.send(&NodeFrame::Usage(first.clone())).await;
    s.node.send(&NodeFrame::Entry(text_piece(&me, 2, 1, false, "last words"))).await;
    tokio::time::timeout(Duration::from_secs(5), s.node.until("the last piece, acknowledged", |frame| acked(frame, &me, 2)))
        .await
        .expect("a frame behind the lanes is taken at once");

    let Setup { scratch, config, clock, owner, hub, member, mut node, node_id, .. } = s;
    drop(member);
    let drained = AtomicBool::new(false);
    let draining = async {
        let flushed = hub.drain(Duration::from_secs(10)).await;
        drained.store(true, Ordering::SeqCst);
        flushed
    };
    let node_side = async {
        // Told the hub restarts, the node goes; its lanes still wait.
        let told = loop {
            match node.next(Duration::from_secs(5)).await {
                Ok(_) => continue,
                Err(why) => break why,
            }
        };
        assert!(told.starts_with("closed"), "{told}");
        node.close().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!drained.load(Ordering::SeqCst), "the drain waits for the closed connection's lanes");
        held.release().await;
    };
    let (flushed, ()) = tokio::time::timeout(Duration::from_secs(20), async { tokio::join!(draining, node_side) }).await.expect("the drain ended");
    assert!(flushed, "everything taken in was written within the drain");

    let hub = Hub::start(config, clock).await.unwrap();
    let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let read = output(&mut member, &job);
    assert_eq!((read["state"].as_str(), read["exit_code"].as_i64()), (Some("done"), Some(0)), "{read}");
    assert_eq!(hub.usage.import_held(node_id.as_str()).0, first.upto, "the usage was kept before the hub stopped");
    drop(member);
    hub.stop().await;
    drop(scratch);
}
