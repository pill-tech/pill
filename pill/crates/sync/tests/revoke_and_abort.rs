//! A device revoked while its line is being let in never gets in, and a line
//! whose task is aborted leaves nothing behind.
//!
//! The hub finds out who a device is, and only then is its line among those
//! a revoke cuts: a revoke in between must still refuse it, with the same
//! goodbye. And the hub aborts the task of a revoked line that does not end
//! in time: wherever it was waiting, all that was kept for the line goes,
//! each thing once, as when it ends by itself.
//!
//! Run with `cargo test -p pill-sync --test revoke_and_abort`.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use common::*;
use pill_proto::client::{ByeWhy, ClientFrame, Failed, FeedFrame, Hello, Ping};
use pill_proto::command::ThreadRename;
use pill_proto::notifications::{Focus, NOTIFICATIONS_FEATURE};
use pill_proto::{Applied, Command, Envelope, MemberId, ProjectId, Rejected, Revision, SyncCollection, ThreadId};
use pill_sync::{Commands, Config, DeviceNotice, Devices, Feed, Fut, Needs, Rows, Since, Who, Whole};
use tokio::net::TcpSocket;
use tokio::sync::{mpsc, watch, Semaphore};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

const REASON: &str = "the device was signed out";
/// What the hub greets every line with here: seen by a client, it was let in.
const GREETING: u64 = 4242;

/// The hub's devices, with a hand on the door: a token's look-up can be held
/// up, and a device revoked at the worst moments.
#[derive(Default)]
struct Door {
    tokens: Tokens,
    feed: OnceLock<Feed>,
    /// The look-ups held up, by token, each until it is given a permit.
    held: Mutex<HashMap<String, Arc<Semaphore>>>,
    /// How many look-ups have begun.
    asked: AtomicU64,
    /// The device revoked as its look-up returns, and as it is greeted.
    revoke_in_who: Mutex<Option<String>>,
    revoke_in_greet: Mutex<Option<String>>,
    greeted: AtomicU64,
    /// The next unfocus is taken and never finished with.
    unfocus_hangs: AtomicBool,
}

impl Door {
    fn hold(&self, token: &str) -> Arc<Semaphore> {
        let turn = Arc::new(Semaphore::new(0));
        self.held.lock().unwrap().insert(token.into(), turn.clone());
        turn
    }

    fn revoke_now(&self, device: Option<String>) {
        if let Some(device) = device {
            self.feed.get().expect("the feed started").revoke(&device, REASON);
        }
    }

    /// How often a line said it is in use no more, and which lines did.
    fn unfocused(&self) -> Vec<u64> {
        let gone = DeviceNotice::Focus(Focus { focused: false, surface: None });
        self.tokens.notices().into_iter().filter(|(_, _, _, notice)| *notice == gone).map(|(_, _, line, _)| line).collect()
    }
}

impl Devices for Door {
    fn who(&self, token: String) -> Fut<'_, Result<Option<Who>, String>> {
        Box::pin(async move {
            // Known by the time it is held up: its answer is the one from
            // before the revoke.
            let who = self.tokens.who(token.clone()).await;
            self.asked.fetch_add(1, Ordering::SeqCst);
            let turn = self.held.lock().unwrap().get(&token).cloned();
            if let Some(turn) = turn {
                turn.acquire().await.expect("never closed").forget();
            }
            let device = self.revoke_in_who.lock().unwrap().take();
            self.revoke_now(device);
            who
        })
    }

    fn greet(&self, _: &MemberId, push: &mut dyn FnMut(&FeedFrame)) {
        self.greeted.fetch_add(1, Ordering::SeqCst);
        push(&FeedFrame::Pong(Ping { n: GREETING }));
        let device = self.revoke_in_greet.lock().unwrap().take();
        self.revoke_now(device);
    }

    fn notifications(&self, member: MemberId, device: Option<String>, line: u64, frame: DeviceNotice) -> Fut<'_, ()> {
        let unfocus = matches!(&frame, DeviceNotice::Focus(focus) if !focus.focused);
        let told = self.tokens.notifications(member, device, line, frame);
        if unfocus && self.unfocus_hangs.swap(false, Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        told
    }
}

/// The record's rows, noting each line said to have closed.
struct Noted {
    record: Record,
    door: Arc<Door>,
    closed: Mutex<Vec<u64>>,
}

impl Rows for Noted {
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
    fn line_closed(&self, line: u64) {
        // Whoever keeps something for a line after this finds it gone.
        assert!(!self.door.feed.get().expect("the feed started").line_open(line), "still open as it is said to have closed");
        self.closed.lock().unwrap().push(line);
    }
}

/// Commands that never end: how many were begun, and how many dropped.
#[derive(Default)]
struct Endless {
    begun: AtomicU64,
    dropped: Arc<AtomicU64>,
}

impl Commands for Endless {
    fn apply(&self, _: Envelope) -> Fut<'_, Result<Applied, Rejected>> {
        struct Dropped(Arc<AtomicU64>);
        impl Drop for Dropped {
            fn drop(&mut self) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        Box::pin(async move {
            let _dropped = Dropped(self.dropped.clone());
            self.begun.fetch_add(1, Ordering::SeqCst);
            std::future::pending().await
        })
    }
}

/// A feed whose lines' tasks the test holds, as the hub does.
struct Bench {
    record: Record,
    store: Store,
    door: Arc<Door>,
    rows: Arc<Noted>,
    commands: Arc<Endless>,
    feed: Feed,
    addr: SocketAddr,
    serving: mpsc::UnboundedReceiver<JoinHandle<()>>,
}

impl Bench {
    async fn start(config: Config) -> Bench {
        let (record, store, door) = (Record::in_memory(), Store::default(), Arc::new(Door::default()));
        for token in ["phone", "desk"] {
            door.tokens.pair(token, &record.owner);
        }
        let rows = Arc::new(Noted { record: record.clone(), door: door.clone(), closed: Mutex::default() });
        let commands = Arc::new(Endless::default());
        let needs = Needs { rows: rows.clone(), pieces: Arc::new(store.clone()), devices: door.clone(), commands: commands.clone() };
        let feed = Feed::start(config, needs).await.expect("the feed starts");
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
        Bench { record, store, door, rows, commands, feed, addr, serving }
    }

    /// Dials with notifications negotiated: the client, and the task that
    /// serves its line.
    async fn dial(&mut self, token: &str) -> (Client, JoinHandle<()>) {
        let hello = Hello { token: token.into(), features: vec![NOTIFICATIONS_FEATURE.into()], ..Hello::default() };
        let client = Client::dial_with(self.addr, hello, Some(16 << 10)).await;
        (client, self.serving.recv().await.expect("the line is served"))
    }

    fn closed(&self) -> Vec<u64> {
        self.rows.closed.lock().unwrap().clone()
    }

    /// A line with all a line can hold: it fell behind once, its device is
    /// in use, a thread is on its screen, and a command of it is under way.
    async fn busy_line(&mut self) -> (Client, JoinHandle<()>, ThreadId) {
        let thread = self.record.thread(None, "On screen");
        self.store.say(&thread, 1, false, "a piece");
        let (mut client, serving) = self.dial("phone").await;
        client.catch_up().await;
        // The record cannot tell what changed: every line falls behind.
        self.record.keep_only(Some(0));
        self.record.rename(&thread, "Still on screen");
        assert!(client.until(Duration::from_secs(10), |client| client.behind > 0 || client.caught_up > 1).await, "the line did not fall behind");
        self.record.keep_only(None);
        client.send(ClientFrame::Focus(Focus { focused: true, surface: None })).await;
        client.open(&thread, 0).await;
        client.reach_piece(&thread, 1).await;
        client.command("c-1", &Command::ThreadRename(ThreadRename { thread: thread.clone(), title: "Never".into() })).await;
        soon("the command is under way", || self.commands.begun.load(Ordering::SeqCst) == 1).await;
        let stats = self.feed.stats();
        assert_eq!((stats.connected, stats.lagged), (1, 1));
        assert!(stats.tails > stats.tails_idle, "the premise: a tail is held");
        assert_eq!(self.door.tokens.notices().len(), 1, "the premise: in use");
        assert!(self.feed.line_open(self.door.tokens.notices()[0].2));
        (client, serving, thread)
    }

    /// Nothing is left of the one line there was, each thing let go once:
    /// `unfocused`, how often the hub was told its device is in use no more.
    async fn assert_nothing_left(&self, unfocused: usize) {
        let line = self.door.tokens.notices()[0].2;
        assert_eq!(self.feed.stats().connected, 0);
        assert_eq!(self.feed.revoke(&Tokens::device("phone"), REASON), 0, "no longer among the open lines");
        // A tail let go of is kept idle a while for whoever comes back: none is held any more.
        let left = self.feed.stats();
        assert_eq!(left.tails, left.tails_idle, "its tails are let go");
        assert_eq!(self.closed(), vec![line]);
        assert_eq!(self.feed.stats().lagged, 1, "counted once, as when it was open");
        soon("the hub is told the device is in use no more", || self.door.unfocused().len() == unfocused).await;
        soon("its command is dropped", || self.commands.dropped.load(Ordering::SeqCst) == 1).await;
        // Nothing of it comes a second time.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(self.door.unfocused(), vec![line; unfocused]);
        assert_eq!(self.closed(), vec![line]);
        assert_eq!((self.feed.stats().connected, self.feed.stats().lagged), (0, 1));
    }
}

async fn soon(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// The client was told its access is gone, then the WebSocket's close, and
/// was sent nothing else.
async fn assert_refused(client: &mut Client) {
    client.until(Duration::from_secs(10), |client| client.closed).await;
    let bye = client.bye.clone().expect("a goodbye");
    assert_eq!((bye.why, bye.reason.as_str()), (ByeWhy::Token, REASON));
    assert_eq!(client.close, Some((4001, REASON.to_owned())));
    assert_eq!(client.by_kind.keys().copied().collect::<Vec<_>>(), vec!["bye"], "nothing but the goodbye");
    assert!(client.welcomed.is_none() && client.pongs.is_empty());
}

/// Revoked while it is looked up, and as the look-up returns: the look-up
/// says it is a paired device either way, and it is not let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_revoked_while_it_is_looked_up_is_refused() {
    for as_it_returns in [false, true] {
        let mut bench = Bench::start(quick()).await;
        let device = Tokens::device("phone");
        let turn = bench.door.hold("phone");
        let (mut phone, serving) = bench.dial("phone").await;
        soon("it is looked up", || bench.door.asked.load(Ordering::SeqCst) == 1).await;
        if as_it_returns {
            *bench.door.revoke_in_who.lock().unwrap() = Some(device.clone());
        } else {
            assert_eq!(bench.feed.revoke(&device, REASON), 0, "no line of it is open yet");
        }
        turn.add_permits(1);
        assert_refused(&mut phone).await;
        serving.await.unwrap();

        let stats = bench.feed.stats();
        assert_eq!((stats.connected, stats.clients, stats.refused), (0, 0, 1));
        assert_eq!(bench.feed.revoke(&device, REASON), 0);
        assert_eq!(bench.door.greeted.load(Ordering::SeqCst), 0);
        assert!(bench.closed().is_empty(), "never let in, so never closed");
        assert!(bench.door.tokens.notices().is_empty());

        // The revoke is not held against a hello after it: the look-up's
        // word is.
        turn.add_permits(1);
        let (mut again, _serving) = bench.dial("phone").await;
        again.catch_up().await;
        assert_eq!(bench.feed.stats().connected, 1);
        bench.feed.stop();
    }
}

/// Revoked once its line is open, with nothing written to it yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_revoked_as_it_is_greeted_is_refused_before_its_welcome() {
    let mut bench = Bench::start(quick()).await;
    let device = Tokens::device("phone");
    *bench.door.revoke_in_greet.lock().unwrap() = Some(device.clone());
    let (mut phone, serving) = bench.dial("phone").await;
    assert_refused(&mut phone).await;
    serving.await.unwrap();
    assert_eq!(bench.door.greeted.load(Ordering::SeqCst), 1, "the premise: it was open");
    assert_eq!(bench.feed.stats().connected, 0);
    assert_eq!(bench.feed.revoke(&device, REASON), 0);
    assert_eq!(bench.closed().len(), 1);
    bench.feed.stop();
}

/// A hello whose task is aborted as its device is looked up is over: a
/// revoke noted for it is held against no later one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hello_aborted_while_its_device_is_looked_up_leaves_nothing() {
    let mut bench = Bench::start(quick()).await;
    let turn = bench.door.hold("phone");
    let (mut phone, serving) = bench.dial("phone").await;
    soon("it is looked up", || bench.door.asked.load(Ordering::SeqCst) == 1).await;
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 0);
    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    assert!(!phone.until(Duration::from_secs(10), |client| client.frames > 0).await, "it was told something");
    let stats = bench.feed.stats();
    assert_eq!((stats.connected, stats.clients), (0, 0));
    assert!(bench.closed().is_empty());

    turn.add_permits(1);
    let (mut again, _serving) = bench.dial("phone").await;
    again.catch_up().await;
    bench.feed.stop();
}

/// A revoke is held against the revoked device alone, and only against the
/// hellos it came during.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_revoke_refuses_no_other_device_and_no_later_hello() {
    let mut bench = Bench::start(quick()).await;
    let (phones, desks) = (bench.door.hold("phone"), bench.door.hold("desk"));
    let (mut desk, _desk) = bench.dial("desk").await;
    let (mut phone, _phone) = bench.dial("phone").await;
    soon("both are looked up", || bench.door.asked.load(Ordering::SeqCst) == 2).await;
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 0);
    phones.add_permits(1);
    assert_refused(&mut phone).await;

    // The desk's hello, from before the revoke, is still under way, so the
    // revoke is still noted: a phone paired again since is let in.
    phones.add_permits(1);
    let (mut again, _again) = bench.dial("phone").await;
    again.catch_up().await;
    desks.add_permits(1);
    desk.catch_up().await;
    assert!(desk.bye.is_none() && again.bye.is_none());
    assert_eq!(bench.feed.stats().connected, 2);
    bench.feed.stop();
}

/// The feed stopped while a device is looked up: it is told so, and was
/// never let in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_device_looked_up_as_the_feed_stops_is_told_so() {
    let mut bench = Bench::start(quick()).await;
    let turn = bench.door.hold("phone");
    let (mut phone, serving) = bench.dial("phone").await;
    soon("it is looked up", || bench.door.asked.load(Ordering::SeqCst) == 1).await;
    bench.feed.stop();
    turn.add_permits(1);
    assert!(phone.until(Duration::from_secs(10), |client| client.bye.is_some()).await);
    assert_eq!(phone.bye.as_ref().unwrap().why, ByeWhy::Stopping);
    assert!(phone.welcomed.is_none());
    serving.await.unwrap();
    assert_eq!((bench.feed.stats().connected, bench.feed.stats().clients), (0, 0));
}

/// A line refused after its look-up took a line's number: the snapshots a
/// line before it left behind are let go all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_line_keeps_no_snapshots_from_being_let_go() {
    let idle = Duration::from_millis(500);
    let mut bench = Bench::start(Config { snapshots_idle: idle, ..quick() }).await;
    bench.record.thread(None, "A row");
    let (mut desk, serving) = bench.dial("desk").await;
    desk.catch_up().await;
    assert!(bench.feed.stats().snapshot_bytes > 0, "the premise: snapshots are kept");
    let turn = bench.door.hold("phone");
    let (mut phone, refused) = bench.dial("phone").await;
    soon("it is looked up", || bench.door.asked.load(Ordering::SeqCst) == 2).await;
    bench.feed.revoke(&Tokens::device("phone"), REASON);
    desk.send_raw(Message::Close(None)).await;
    serving.await.unwrap();
    turn.add_permits(1);
    assert_refused(&mut phone).await;
    refused.await.unwrap();
    soon("the snapshots are let go", || bench.feed.stats().snapshot_bytes == 0).await;
    bench.feed.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_aborted_while_it_is_open_leaves_nothing() {
    let mut bench = Bench::start(quick()).await;
    let (mut phone, serving, _) = bench.busy_line().await;
    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    bench.assert_nothing_left(1).await;
    // Its writer is gone too, with its half of the socket: no goodbye.
    phone.until(Duration::from_secs(10), |client| client.closed).await;
    assert!(phone.closed && phone.bye.is_none());
    bench.feed.stop();
}

/// As the hub does with a revoked line whose client reads nothing: the
/// goodbye cannot leave, and the task is aborted as it waits for it to.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_aborted_while_its_goodbye_waits_leaves_nothing() {
    let mut bench = Bench::start(quick()).await;
    let (phone, serving, _) = bench.busy_line().await;
    // Far more than the socket holds, and the client reads no more.
    let much = FeedFrame::Failed(Failed { req: 9, thread: None, reason: noise(7, 8 << 20) });
    assert_eq!(bench.feed.to_member(&bench.record.owner, &much), 1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(bench.feed.revoke(&Tokens::device("phone"), REASON), 1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(bench.feed.stats().connected, 1, "the premise: its goodbye still waits");
    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    bench.assert_nothing_left(1).await;
    drop(phone);
    bench.feed.stop();
}

/// Aborted part way through letting go: only what was left is done, and the
/// unfocus that never ended is said again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_aborted_as_it_lets_go_is_let_go_once() {
    let mut bench = Bench::start(quick()).await;
    let (mut phone, serving, _) = bench.busy_line().await;
    bench.door.unfocus_hangs.store(true, Ordering::SeqCst);
    phone.send_raw(Message::Close(None)).await;
    soon("the hub is being told", || bench.door.unfocused().len() == 1).await;
    assert!(bench.closed().is_empty() && bench.feed.stats().connected == 1, "the premise: part way");
    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    bench.assert_nothing_left(2).await;
    bench.feed.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_that_ends_by_itself_lets_go_of_each_thing_once() {
    let mut bench = Bench::start(quick()).await;
    let (mut phone, serving, _) = bench.busy_line().await;
    phone.send_raw(Message::Close(None)).await;
    serving.await.unwrap();
    assert_eq!(bench.door.unfocused().len(), 1, "told before the line is let go");
    bench.assert_nothing_left(1).await;
    bench.feed.stop();
}
