//! Nothing a revoked device sent is begun once its line is cut, and its
//! client is told why the line ends, whatever its commands and its reads are
//! doing.
//!
//! The line goes on for up to a second after it takes the cut up, for its
//! goodbye to leave: a command still waiting its turn then, on a lane or for
//! a setup step's place, is as little applied as one waiting before, and a
//! read waiting its turn as little begun. A line that waits for room on a full
//! lane takes the cut up all the same, however long the command under way
//! takes. And a lane that sees the cut first ends under a command being queued
//! on it: the line ends by that, with the same goodbye.
//!
//! No read holds the line up either, a page or an action's detail as little as
//! any other: each waits its turn off the line, so many at most. And a hub that
//! stops or updates is heard by a line that waits for room on a full lane.
//!
//! Run with `cargo test -p pill-sync --test revoked_commands`.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{ByeWhy, ClientFrame, CommandFrame, DetailRequest, Failed, FeedFrame, GetRequest, PageRequest, Ping, Wanted};
use pill_proto::wire::{ActionDetail, EntryFrame};
use pill_proto::{Applied, Envelope, Expect, MemberId, ProjectId, Rejected, Revision, SyncCollection, ThreadId};
use pill_sync::{Commands, Config, Devices, Feed, Fut, Listening, Needs, Pieces, Rows, Since, Who, Whole};
use tokio::net::TcpSocket;
use tokio::sync::{mpsc, watch, Semaphore};
use tokio::task::JoinHandle;

const REASON: &str = "the device was signed out";
/// How many setup steps of a line go at once (`feed::SETUP_AT_ONCE`).
const AT_ONCE: usize = 8;
/// How many reads of a line may go or wait at once (`feed::READS_QUEUED_MOST`).
const READS_MOST: u64 = 256;

/// The hub's devices: one can be revoked as a frame of its line is read,
/// before the frame is acted on.
#[derive(Default)]
struct Door {
    tokens: Tokens,
    feed: OnceLock<Feed>,
    revoke_in_seen: Mutex<Option<String>>,
    /// Frames read, of every line.
    read: AtomicU64,
}

impl Devices for Door {
    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>> {
        self.tokens.who(token)
    }
    fn seen(&self, _: &str) {
        self.read.fetch_add(1, Ordering::SeqCst);
        if let Some(device) = self.revoke_in_seen.lock().unwrap().take() {
            assert_eq!(self.feed.get().expect("the feed started").revoke(&device, REASON), 1);
        }
    }
}

/// Commands that each wait for a permit before they end, noted as they begin.
struct Steps {
    begun: Mutex<Vec<String>>,
    ended: AtomicU64,
    turns: Semaphore,
}

impl Steps {
    async fn step(&self, id: String) -> Rejected {
        self.begun.lock().unwrap().push(id);
        self.turns.acquire().await.expect("never closed").forget();
        self.ended.fetch_add(1, Ordering::SeqCst);
        Rejected::invalid("nothing is applied here")
    }
    fn begun(&self) -> Vec<String> {
        self.begun.lock().unwrap().clone()
    }
}

impl Commands for Steps {
    fn apply(&self, command: Envelope) -> Fut<'_, Result<Applied, Rejected>> {
        Box::pin(async move { Err(self.step(command.id.to_string()).await) })
    }
    fn send_unrecorded(&self, _: MemberId, id: String, _: String, _: serde_json::Value, _: Vec<Expect>) -> Fut<'_, Option<Result<Applied, Rejected>>> {
        Box::pin(async move { Some(Err(self.step(id).await)) })
    }
}

/// The record's rows, and reads (of rows, pages and details) that each wait for
/// a permit before they end, noted as they begin.
struct Reads {
    record: Record,
    store: Store,
    begun: Mutex<Vec<u64>>,
    ended: AtomicU64,
    turns: Semaphore,
}

impl Reads {
    async fn read<T>(&self, n: u64) -> Result<T, String> {
        self.begun.lock().unwrap().push(n);
        self.turns.acquire().await.expect("never closed").forget();
        self.ended.fetch_add(1, Ordering::SeqCst);
        Err("nothing is read here".into())
    }
    fn begun(&self) -> Vec<u64> {
        self.begun.lock().unwrap().clone()
    }
}

impl Rows for Reads {
    fn whole(&self, collections: Vec<SyncCollection>) -> Fut<'_, Result<Whole, String>> {
        self.record.whole(collections)
    }
    fn since(&self, collections: Vec<SyncCollection>, rev: Revision) -> Fut<'_, Result<Since, String>> {
        self.record.since(collections, rev)
    }
    fn follow(&self) -> watch::Receiver<Revision> {
        self.record.follow()
    }
    fn closed_items(&self, project: ProjectId, since: Revision) -> Fut<'_, Result<Whole, String>> {
        self.record.closed_items(project, since)
    }
    fn ask(&self, _: MemberId, req: u64, _: Wanted) -> Fut<'_, Result<FeedFrame, String>> {
        Box::pin(self.read(req))
    }
}

/// A page or a detail is known by the piece it is asked from ([`read`]).
impl Pieces for Reads {
    fn after(&self, _: ThreadId, after: u64, _: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(self.read(after))
    }
    fn before(&self, _: ThreadId, before: u64, _: usize) -> Fut<'_, Result<Vec<EntryFrame>, String>> {
        Box::pin(self.read(before))
    }
    fn detail(&self, _: ThreadId, seq: u64) -> Fut<'_, Result<Option<ActionDetail>, String>> {
        Box::pin(self.read(seq))
    }
    fn live(&self, thread: &ThreadId) -> Listening {
        self.store.live(thread)
    }
}

struct Bench {
    record: Record,
    owner: MemberId,
    reads: Arc<Reads>,
    door: Arc<Door>,
    steps: Arc<Steps>,
    feed: Feed,
    addr: SocketAddr,
    serving: mpsc::UnboundedReceiver<JoinHandle<()>>,
}

impl Bench {
    async fn start(config: Config) -> Bench {
        let (record, door) = (Record::in_memory(), Arc::new(Door::default()));
        door.tokens.pair("phone", &record.owner);
        let steps = Arc::new(Steps { begun: Mutex::default(), ended: AtomicU64::new(0), turns: Semaphore::new(0) });
        let reads = Arc::new(Reads { record: record.clone(), store: Store::default(), begun: Mutex::default(), ended: AtomicU64::new(0), turns: Semaphore::new(0) });
        let needs = Needs { rows: reads.clone(), pieces: reads.clone(), devices: door.clone(), commands: steps.clone() };
        // Every frame read is said to the door.
        let feed = Feed::start(Config { seen_every: Duration::ZERO, ..config }, needs).await.expect("the feed starts");
        assert!(door.feed.set(feed.clone()).is_ok());
        // What is sent to a client that does not read soon has nowhere to go.
        let socket = TcpSocket::new_v4().unwrap();
        socket.set_send_buffer_size(16 << 10).unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let listener = socket.listen(64).unwrap();
        let addr = listener.local_addr().unwrap();
        let (tasks, serving) = mpsc::unbounded_channel();
        let lines = feed.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let feed = lines.clone();
                let _ = tasks.send(tokio::spawn(async move { feed.serve(stream).await }));
            }
        });
        Bench { owner: record.owner.clone(), record, reads, door, steps, feed, addr, serving }
    }

    async fn dial(&mut self) -> (Client, JoinHandle<()>) {
        let mut client = Client::dial_with(self.addr, hello("phone"), Some(16 << 10)).await;
        let serving = self.serving.recv().await.expect("the line is served");
        client.catch_up().await;
        (client, serving)
    }
}

async fn soon(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

async fn send(client: &mut Client, id: &str, name: &str, args: serde_json::Value) {
    client.send(ClientFrame::Cmd(CommandFrame { id: id.into(), name: name.into(), args, expect: Vec::new(), raw: None })).await;
}

/// What a client reads that waits its turn among its line's reads.
const READS: [&str; 3] = ["get", "page", "detail"];

/// The read `n` of `kind`, begun as `n`.
fn read(kind: &str, n: u64) -> ClientFrame {
    let thread: ThreadId = "thr_01JD0000000000000000000011".parse().unwrap();
    match kind {
        "get" => ClientFrame::Get(GetRequest { req: n, what: Wanted::Read { name: "memory.ask".into(), args: serde_json::json!({}) } }),
        "page" => ClientFrame::Page(PageRequest { req: n, thread, before: Some(n), after: None, around: None, limit: None }),
        "detail" => ClientFrame::Detail(DetailRequest { req: n, thread, seq: n }),
        other => panic!("no read: {other}"),
    }
}

fn rename() -> serde_json::Value {
    serde_json::json!({ "thread": "thr_01JD0000000000000000000011", "title": "Never" })
}

async fn assert_told_why(client: &mut Client) {
    client.until(Duration::from_secs(10), |client| client.closed).await;
    let bye = client.bye.clone().expect("a goodbye");
    assert_eq!((bye.why, bye.reason.as_str()), (ByeWhy::Token, REASON));
    assert_eq!(client.close, Some((4001, REASON.to_owned())));
}

/// Queues far more than the line's socket holds, for a client that reads no
/// more: its writer is held up, and so is a goodbye, for its whole second.
async fn hold_up(bench: &Bench) {
    let much = FeedFrame::Failed(Failed { req: 9, thread: None, reason: noise(7, 8 << 20) });
    assert_eq!(bench.feed.to_member(&bench.owner, &much), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
}

/// A command put on an idle lane as its device is revoked: the line takes the
/// cut up before the lane gets to look at the command (one thread, so they
/// run in just that order), and is still open as the lane does, its goodbye
/// held up. A goodbye that left at once would close the line first, and the
/// lane stop for that.
#[tokio::test]
async fn a_command_its_lane_takes_up_after_the_line_took_the_cut_is_not_applied() {
    // One of each lane, the ordered and the held.
    for (name, args) in [("thread.rename", rename()), ("integration.extension_pair", serde_json::Value::Null)] {
        let mut bench = Bench::start(quick()).await;
        bench.steps.turns.add_permits(8);
        let (mut phone, serving) = bench.dial().await;
        send(&mut phone, "before", name, args.clone()).await;
        assert!(phone.until(Duration::from_secs(10), |client| client.answers.len() == 1).await, "{name}: not answered");
        assert_eq!(bench.steps.begun(), ["before"], "{name}: the premise: it is applied here");

        hold_up(&bench).await;
        *bench.door.revoke_in_seen.lock().unwrap() = Some(Tokens::device("phone"));
        send(&mut phone, "after", name, args).await;
        soon("revoked as the command is read", || bench.door.revoke_in_seen.lock().unwrap().is_none()).await;
        assert_eq!(bench.door.read.load(Ordering::SeqCst), 2, "{name}: the premise: as that command was read");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(bench.feed.stats().connected, 1, "{name}: the premise: its goodbye still waits");
        serving.await.unwrap();
        assert_eq!(bench.steps.begun(), ["before"], "{name}: begun for a revoked device");
        drop(phone);
        bench.feed.stop();
    }
}

/// Setup steps and a sign-in's finish waiting for a place as their device is
/// revoked. Its client reads nothing, so the goodbye takes its whole second,
/// and every place comes free in it: none of those waiting takes one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_setup_step_whose_turn_comes_as_the_goodbye_leaves_is_not_begun() {
    let mut bench = Bench::start(quick()).await;
    let (mut phone, serving) = bench.dial().await;
    let going: Vec<String> = (0..AT_ONCE).map(|n| format!("going-{n}")).collect();
    for id in &going {
        send(&mut phone, id, "integration.install", serde_json::Value::Null).await;
    }
    soon("each place is taken", || bench.steps.begun().len() == AT_ONCE).await;
    for n in 0..3 {
        send(&mut phone, &format!("step-{n}"), "integration.install", serde_json::Value::Null).await;
        send(&mut phone, &format!("finish-{n}"), "account.finish_sign_in", serde_json::json!({ "account": "acc_01JD0000000000000000000011", "pasted": "a code" })).await;
    }
    // Read after them, so they are waiting by then.
    phone.send(ClientFrame::Ping(Ping { n: 1 })).await;
    soon("all of it is read", || bench.door.read.load(Ordering::SeqCst) == AT_ONCE as u64 + 7).await;

    hold_up(&bench).await;
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    // Room for every one of them, those going and those waiting.
    bench.steps.turns.add_permits(64);
    soon("the steps going end", || bench.steps.ended.load(Ordering::SeqCst) >= AT_ONCE as u64).await;
    assert_eq!(bench.feed.stats().connected, 1, "the premise: its goodbye still waits");
    serving.await.unwrap();
    let mut begun = bench.steps.begun();
    begun.sort();
    assert_eq!(begun, going, "begun for a revoked device");
    drop(phone);
    bench.feed.stop();
}

/// Reads waiting for a place as their device is revoked, and places coming
/// free as the goodbye leaves: none of those waiting is begun.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_whose_turn_comes_as_the_goodbye_leaves_is_not_begun() {
    for kind in READS {
        let mut bench = Bench::start(Config { reads_at_once: 2, ..quick() }).await;
        let (mut phone, serving) = bench.dial().await;
        for n in 1..=6 {
            phone.send(read(kind, n)).await;
        }
        soon("each place is taken", || bench.reads.begun().len() == 2).await;
        // Read after them, so they are waiting by then.
        phone.send(ClientFrame::Ping(Ping { n: 1 })).await;
        soon("all of it is read", || bench.door.read.load(Ordering::SeqCst) == 7).await;
        let going = bench.reads.begun();

        hold_up(&bench).await;
        assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        // Room for every one of them, those going and those waiting.
        bench.reads.turns.add_permits(64);
        soon("the reads going end", || bench.reads.ended.load(Ordering::SeqCst) >= 2).await;
        assert_eq!(bench.feed.stats().connected, 1, "{kind}: the premise: its goodbye still waits");
        serving.await.unwrap();
        assert_eq!(bench.reads.begun(), going, "{kind}: begun for a revoked device");
        drop(phone);
        bench.feed.stop();
    }
}

/// Every place among its reads taken by one that does not end, and one more
/// waiting: the line goes on, and its device revoked, its client is told why at
/// once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_whose_reads_wait_their_turn_is_told_goodbye_at_once() {
    for kind in READS {
        let mut bench = Bench::start(Config { reads_at_once: 2, ..quick() }).await;
        let (mut phone, serving) = bench.dial().await;
        for n in 1..=3 {
            phone.send(read(kind, n)).await;
        }
        soon("each place is taken", || bench.reads.begun().len() == 2).await;
        soon("all of it is read", || bench.door.read.load(Ordering::SeqCst) == 3).await;
        let going = bench.reads.begun();
        assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
        assert_told_why(&mut phone).await;
        tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the line ends").unwrap();
        assert_eq!(bench.reads.ended.load(Ordering::SeqCst), 0, "{kind}: the premise: the reads going never ended");
        assert_eq!(bench.reads.begun(), going, "{kind}: begun for a revoked device");
        bench.feed.stop();
    }
}

/// Reads wait off the line, so many at most whatever they read: one more is
/// refused at once under its own number, and asked again once there is room it
/// is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn more_reads_than_may_wait_are_refused_at_once() {
    for kind in READS {
        let mut bench = Bench::start(Config { reads_at_once: 2, ..quick() }).await;
        let (mut phone, _serving) = bench.dial().await;
        // Of every kind: they wait in the one line.
        for n in 1..=READS_MOST {
            phone.send(read(READS[n as usize % READS.len()], n)).await;
        }
        let more = READS_MOST + 1;
        phone.send(read(kind, more)).await;
        assert!(phone.until(Duration::from_secs(10), |client| !client.failed.is_empty()).await, "{kind}: not answered");
        assert_eq!(phone.failed.len(), 1);
        assert_eq!(phone.failed[0].req, more);
        assert!(phone.failed[0].reason.contains("try again"), "{kind}: {}", phone.failed[0].reason);
        soon("each place is taken", || bench.reads.begun().len() == 2).await;

        bench.reads.turns.add_permits(READS_MOST as usize);
        assert!(phone.until(Duration::from_secs(10), |client| client.failed.len() as u64 == READS_MOST + 1).await, "{kind}: {} answers", phone.failed.len());
        assert!(!bench.reads.begun().contains(&more), "{kind}: the one refused was begun");
        bench.reads.turns.add_permits(1);
        phone.send(read(kind, more)).await;
        soon("it is taken", || bench.reads.begun().contains(&more)).await;
        bench.feed.stop();
    }
}

/// Fills the ordered or the held lane behind a command that does not end, the
/// line waiting to put one more on it.
async fn fill_a_lane(bench: &Bench, phone: &mut Client, name: &str, args: &serde_json::Value) {
    for id in ["going", "waiting", "queued"] {
        send(phone, id, name, args.clone()).await;
    }
    soon("the line waits for room", || bench.door.read.load(Ordering::SeqCst) == 3).await;
    soon("the first is under way", || !bench.steps.begun().is_empty()).await;
    assert_eq!(bench.steps.begun(), ["going"], "{name}");
}

/// A full lane behind a command that never ends, and the line waiting for room
/// on it: its device revoked, its client is told why at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_that_waits_for_room_on_a_lane_is_told_goodbye_at_once() {
    for (name, args) in [("thread.rename", rename()), ("integration.extension_pair", serde_json::Value::Null)] {
        let mut bench = Bench::start(Config { commands_waiting: 1, ..quick() }).await;
        let (mut phone, serving) = bench.dial().await;
        fill_a_lane(&bench, &mut phone, name, &args).await;
        assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
        assert_told_why(&mut phone).await;
        tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the line ends").unwrap();
        assert_eq!(bench.steps.ended.load(Ordering::SeqCst), 0, "{name}: the premise: the command under way never ended");
        assert_eq!(bench.steps.begun(), ["going"], "{name}: begun for a revoked device");
        assert_eq!(bench.feed.stats().connected, 0);
        bench.feed.stop();
    }
}

/// A full lane behind a command that never ends, and the line waiting for room
/// on it: the hub stops, or updates, and its client is told which at once, as
/// any other is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_that_waits_for_room_on_a_lane_hears_the_hub_stop_at_once() {
    let version = "9.9.9";
    for (name, args) in [("thread.rename", rename()), ("integration.extension_pair", serde_json::Value::Null)] {
        for updating in [false, true] {
            let mut bench = Bench::start(Config { commands_waiting: 1, ..quick() }).await;
            let (mut phone, serving) = bench.dial().await;
            fill_a_lane(&bench, &mut phone, name, &args).await;
            let (why, reason, code, to) = if updating {
                bench.feed.stop_for_update(version);
                (ByeWhy::Updating, format!("the hub is updating to {version}"), 1012, Some(version.to_owned()))
            } else {
                bench.feed.stop();
                (ByeWhy::Stopping, "the hub is stopping".to_owned(), 1001, None)
            };
            phone.until(Duration::from_secs(10), |client| client.closed).await;
            let bye = phone.bye.clone().unwrap_or_else(|| panic!("{name}, {why:?}: no goodbye"));
            assert_eq!((bye.why, &bye.reason, bye.to), (why, &reason, to), "{name}");
            assert_eq!(phone.close, Some((code, reason)), "{name}");
            tokio::time::timeout(Duration::from_secs(10), serving).await.expect("the line ends").unwrap();
            assert_eq!(bench.steps.ended.load(Ordering::SeqCst), 0, "{name}: the premise: the command under way never ended");
            assert_eq!(bench.steps.begun(), ["going"], "{name}: begun as the hub stops");
            assert_eq!(bench.feed.stats().connected, 0);
        }
    }
}

/// A line that falls behind as it waits for room on a lane: it waits on, its
/// client is caught up as soon as there is room, whatever is under way then,
/// and every command is applied in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_nudged_as_it_waits_for_room_on_a_lane_catches_up_after() {
    let mut bench = Bench::start(Config { commands_waiting: 1, ..quick() }).await;
    let thread = bench.record.thread(None, "Before");
    let (mut phone, _serving) = bench.dial().await;
    fill_a_lane(&bench, &mut phone, "thread.rename", &rename()).await;
    let caught_up = phone.caught_up;
    // The record cannot tell what changed: every line falls behind.
    bench.record.keep_only(Some(0));
    bench.record.rename(&thread, "After");
    soon("the line falls behind", || bench.feed.stats().lagged == 1).await;
    bench.record.keep_only(None);
    assert!(!phone.until(Duration::from_millis(200), |client| client.behind > 0).await, "the premise: the line still waits");
    assert!(!phone.closed);
    // The first ends, which makes room; the second does not.
    bench.steps.turns.add_permits(1);
    assert!(phone.until(Duration::from_secs(10), |client| client.behind == 1 && client.caught_up > caught_up).await, "not caught up");
    soon("the second is under way", || bench.steps.begun().len() == 2).await;
    assert_eq!(bench.steps.ended.load(Ordering::SeqCst), 1, "the premise: and never ended");
    bench.steps.turns.add_permits(8);
    assert!(phone.until(Duration::from_secs(10), |client| client.answers.len() == 3).await, "{} answers", phone.answers.len());
    assert_eq!(bench.steps.begun(), ["going", "waiting", "queued"]);
    bench.feed.stop();
}

/// A lane with no room, the line waiting to put one more command on it: the
/// lane sees the cut first and ends, and the line ends by that. Its client is
/// told why as ever. One thread, and the lane woken first, so it is gone
/// before the line looks.
#[tokio::test]
async fn a_lane_that_ends_under_a_command_being_queued_still_says_goodbye() {
    let mut bench = Bench::start(Config { commands_waiting: 1, ..quick() }).await;
    let (mut phone, serving) = bench.dial().await;
    for id in ["going", "waiting", "queued"] {
        send(&mut phone, id, "thread.rename", rename()).await;
    }
    soon("the line waits for room", || bench.door.read.load(Ordering::SeqCst) == 3).await;
    assert_eq!(bench.steps.begun(), ["going"]);
    bench.steps.turns.add_permits(8);
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
    assert_told_why(&mut phone).await;
    serving.await.unwrap();
    assert_eq!(bench.steps.begun(), ["going"], "begun for a revoked device");
    assert_eq!(bench.feed.stats().connected, 0);
    bench.feed.stop();
}
