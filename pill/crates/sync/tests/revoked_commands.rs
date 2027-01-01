//! Nothing a revoked device sent is begun once its line is cut, and its
//! client is told why the line ends, whatever its commands are doing.
//!
//! The line goes on for up to a second after it takes the cut up, for its
//! goodbye to leave: a command still waiting its turn then, on a lane or for
//! a setup step's place, is as little applied as one waiting before. And a
//! lane that sees the cut first ends under a command being queued on it: the
//! line ends by that, with the same goodbye.
//!
//! Run with `cargo test -p pill-sync --test revoked_commands`.

mod common;

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{ByeWhy, ClientFrame, CommandFrame, Failed, FeedFrame, Ping};
use pill_proto::{Applied, Envelope, Expect, MemberId, Rejected};
use pill_sync::{Commands, Config, Devices, Feed, Fut, Needs, Who};
use tokio::net::TcpSocket;
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinHandle;

const REASON: &str = "the device was signed out";
/// How many setup steps of a line go at once (`feed::SETUP_AT_ONCE`).
const AT_ONCE: usize = 8;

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

struct Bench {
    owner: MemberId,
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
        let needs = Needs { rows: Arc::new(record.clone()), pieces: Arc::new(Store::default()), devices: door.clone(), commands: steps.clone() };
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
        Bench { owner: record.owner.clone(), door, steps, feed, addr, serving }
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

/// A lane with no room, the line waiting to put one more command on it: the
/// lane sees the cut first and ends, and the line ends by that. Its client is
/// told why as ever. One thread, so the lane is gone before the line looks.
#[tokio::test]
async fn a_lane_that_ends_under_a_command_being_queued_still_says_goodbye() {
    let mut bench = Bench::start(Config { commands_waiting: 1, ..quick() }).await;
    let (mut phone, serving) = bench.dial().await;
    for id in ["going", "waiting", "queued"] {
        send(&mut phone, id, "thread.rename", rename()).await;
    }
    soon("the line waits for room", || bench.door.read.load(Ordering::SeqCst) == 3).await;
    assert_eq!(bench.steps.begun(), ["going"]);
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
    bench.steps.turns.add_permits(8);
    assert_told_why(&mut phone).await;
    serving.await.unwrap();
    assert_eq!(bench.steps.begun(), ["going"], "begun for a revoked device");
    assert_eq!(bench.feed.stats().connected, 0);
    bench.feed.stop();
}
