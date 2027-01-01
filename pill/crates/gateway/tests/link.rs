//! The link between the gateway and the hub: both ends as they are, with
//! the hub's part held in memory behind the hub's end.
//!
//! Each thing the link must do is one test here, named for it. Where a test
//! needs to see what crosses the link, or to stop it crossing, a tap stands
//! between the two ends.

// These drive the hub's Unix socket by hand (and the spool, with its mode
// and `flock`): Unix only. The Windows pipe is tested in link_windows.rs.
#![cfg(unix)]

mod common;

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::SocketAddr;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use pill_gateway::hub::{
    AccountView, Binding, Credential, CredentialError, Credentials, Fut, Hub, RequestRecord,
    Secret, Threads, Usage, Whose, Why, WAKE_WAIT,
};
use pill_gateway::link::{GatewayLink, HubLink, HubLinkView, LinkSettings, LinkView};
use pill_gateway::memory::{MemoryHub, MemoryThreads, MemoryUsage};
use pill_gateway::{Config, Gateway};
use pill_proto::AccountState;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};

const GATEWAY: &str = env!("CARGO_BIN_EXE_pill-gateway");

/// A directory of this test's own, empty. Its name is short: a socket's
/// path may not be long.
fn room(name: &str) -> PathBuf {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("ln-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The names of what is in a directory, in order.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn count(text: &str, of: &str) -> usize {
    text.matches(of).count()
}

// ---------------------------------------------------------------------- tap

/// Stands between the two ends of the link. It passes every byte on, keeps
/// a copy of each way, and can be told to stop passing while keeping both
/// connections open: a link that has gone silent. It can also be told to
/// lose what the hub says, while still passing on what the gateway says: a
/// hub that takes what it is given and whose word never gets back.
struct Tap {
    to_hub: Arc<Mutex<Vec<u8>>>,
    to_gateway: Arc<Mutex<Vec<u8>>>,
    frozen: Arc<AtomicBool>,
    unheard: Arc<AtomicBool>,
    _runtime: tokio::runtime::Runtime,
}

impl Tap {
    fn start(at: &Path, hub: &Path) -> Tap {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let to_hub = Arc::new(Mutex::new(Vec::new()));
        let to_gateway = Arc::new(Mutex::new(Vec::new()));
        let frozen = Arc::new(AtomicBool::new(false));
        let unheard = Arc::new(AtomicBool::new(false));
        let listener = {
            let _in = runtime.enter();
            UnixListener::bind(at).unwrap()
        };
        let (hub, up, down, stop, lose) = (
            hub.to_path_buf(),
            to_hub.clone(),
            to_gateway.clone(),
            frozen.clone(),
            unheard.clone(),
        );
        runtime.spawn(async move {
            loop {
                let Ok((gateway, _)) = listener.accept().await else {
                    return;
                };
                let Ok(hub) = UnixStream::connect(&hub).await else {
                    continue;
                };
                let (from_gateway, into_gateway) = gateway.into_split();
                let (from_hub, into_hub) = hub.into_split();
                let (up, down, stop) = (up.clone(), down.clone(), stop.clone());
                let (heard, lose) = (Arc::new(AtomicBool::new(false)), lose.clone());
                tokio::spawn(async move {
                    // When either way ends, both connections are closed.
                    tokio::select! {
                        _ = pass(from_gateway, into_hub, up, stop.clone(), heard) => {}
                        _ = pass(from_hub, into_gateway, down, stop, lose) => {}
                    }
                });
            }
        });
        Tap {
            to_hub,
            to_gateway,
            frozen,
            unheard,
            _runtime: runtime,
        }
    }

    fn freeze(&self, frozen: bool) {
        self.frozen.store(frozen, Ordering::SeqCst);
    }

    /// While set, what the hub says is read and thrown away.
    fn lose_what_the_hub_says(&self, lose: bool) {
        self.unheard.store(lose, Ordering::SeqCst);
    }

    /// Everything the gateway sent, and everything the hub sent.
    fn copies(&self) -> (String, String) {
        let to_hub = String::from_utf8_lossy(&self.to_hub.lock().unwrap()).into_owned();
        let to_gateway = String::from_utf8_lossy(&self.to_gateway.lock().unwrap()).into_owned();
        (to_hub, to_gateway)
    }
}

async fn pass(
    mut from: OwnedReadHalf,
    mut to: OwnedWriteHalf,
    copy: Arc<Mutex<Vec<u8>>>,
    frozen: Arc<AtomicBool>,
    lose: Arc<AtomicBool>,
) {
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        while frozen.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => n,
        };
        if lose.load(Ordering::SeqCst) {
            continue;
        }
        while frozen.load(Ordering::SeqCst) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        copy.lock().unwrap().extend_from_slice(&buf[..n]);
        if to.write_all(&buf[..n]).await.is_err() {
            return;
        }
    }
}

// -------------------------------------------------------------------- world

/// A gateway and a hub with the link between them. The hub's part is held
/// in memory, behind the hub's end of the link.
struct Linked {
    hub: MemoryHub,
    /// What the hub's end serves: the memory hub, or parts of it wrapped.
    wired: Hub,
    served: Option<HubLink>,
    gateway: Gateway,
    addr: SocketAddr,
    path: PathBuf,
    dir: PathBuf,
    tap: Option<Tap>,
}

/// The link's waits, short enough for a test to wait them out.
fn quick(path: &Path) -> LinkSettings {
    LinkSettings {
        path: path.to_path_buf(),
        ask_ms: 500,
        ping_ms: 100,
        silent_ms: 400,
        start_ms: 5_000,
        ..LinkSettings::default()
    }
}

impl Linked {
    fn start(
        name: &str,
        accounts: Vec<AccountView>,
        tweak: impl FnOnce(&mut Config, &mut LinkSettings),
    ) -> Linked {
        Self::build(name, accounts, tweak, |hub| hub.hub(), false)
    }

    fn build(
        name: &str,
        accounts: Vec<AccountView>,
        tweak: impl FnOnce(&mut Config, &mut LinkSettings),
        wire: impl FnOnce(&MemoryHub) -> Hub,
        tapped: bool,
    ) -> Linked {
        let dir = room(name);
        let path = dir.join("hub.sock");
        let hub = MemoryHub::default();
        for account in accounts {
            hub.secrets.put(&account.credential, &key_of(&account.name));
            hub.accounts.put(account);
        }
        hub.secrets.put("live", LIVE_TOKEN);
        let wired = wire(&hub);
        let served = HubLink::serve(&path, wired.clone()).unwrap();
        let tap = tapped.then(|| Tap::start(&dir.join("tap.sock"), &path));
        let mut config = Config {
            listen: vec!["127.0.0.1:0".parse().unwrap()],
            live: Some("127.0.0.1:0".parse().unwrap()),
            live_token: "live".into(),
            workers: 1,
            batch_every_ms: 20,
            ..Config::default()
        };
        let mut settings = quick(&match tapped {
            true => dir.join("tap.sock"),
            false => path.clone(),
        });
        tweak(&mut config, &mut settings);
        let link = match GatewayLink::connect(settings) {
            Ok(link) => link,
            Err(why) => panic!("{why}"),
        };
        let gateway = Gateway::start_linked(config, link).unwrap();
        Linked {
            addr: gateway.addrs()[0],
            hub,
            wired,
            served: Some(served),
            gateway,
            path,
            dir,
            tap,
        }
    }

    /// Starts a thread at the hub, and gives its token.
    fn thread(&self, n: u32) -> String {
        let token = format!("token-of-thread-{n}");
        self.hub.threads.start(&token, thread_id(n), None, None);
        token
    }

    /// The hub's end of the link, while the hub is there.
    fn served(&self) -> &HubLink {
        self.served.as_ref().expect("the hub is there")
    }

    fn hub_goes_away(&mut self) {
        self.served.take().expect("the hub is there").stop();
    }

    /// The hub comes back, with all it held.
    fn hub_comes_back(&mut self) {
        self.served = Some(HubLink::serve(&self.path, self.wired.clone()).unwrap());
    }

    /// What the gateway's end says about itself.
    fn link(&self) -> LinkView {
        self.gateway.link().expect("the gateway has a link")
    }

    fn hub_view(&self) -> HubLinkView {
        self.served().view()
    }

    /// The records the hub holds, once it holds at least `count`.
    fn records(&self, count: usize) -> Vec<RequestRecord> {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            self.gateway.flush();
            let records = self.hub.usage.records();
            if records.len() >= count || Instant::now() > until {
                return records;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Asks for a model no account lists: the token is looked up, and the
/// thread is put on no account.
async fn ask_for_no_model(addr: SocketAddr, token: &str) -> Reply {
    let body = messages_body("a-model-nobody-serves", true);
    let bearer = format!("Bearer {token}");
    let headers = [
        ("authorization", bearer.as_str()),
        ("content-type", "application/json"),
    ];
    ask(addr, "POST", "/v1/messages", &headers, body.as_bytes()).await
}

/// Asks until the answer has this status, for at most `ms`. Gives the last
/// answer.
async fn until_status(addr: SocketAddr, token: &str, status: u16, ms: u64) -> Reply {
    let until = Instant::now() + Duration::from_millis(ms);
    loop {
        let reply = ask_messages(addr, token, true).await;
        if reply.status == status || Instant::now() > until {
            return reply;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The hub's threads, counting how often they are asked about, and able to
/// stop answering: a hub that is stuck.
struct Asked {
    inner: Arc<MemoryThreads>,
    count: AtomicUsize,
    stuck: AtomicBool,
}

impl Asked {
    fn over(hub: &MemoryHub) -> Arc<Asked> {
        Arc::new(Asked {
            inner: hub.threads.clone(),
            count: AtomicUsize::new(0),
            stuck: AtomicBool::new(false),
        })
    }

    fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }
}

impl Threads for Asked {
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose> {
        self.count.fetch_add(1, Ordering::SeqCst);
        if self.stuck.load(Ordering::SeqCst) {
            return Box::pin(std::future::pending());
        }
        self.inner.whose(token)
    }
}

/// The hub's threads, with turns: a token is its thread's only while its
/// thread is not between turns. Able, too, to be slow in saying an answer
/// it has worked out.
struct Turns {
    inner: Arc<MemoryThreads>,
    between: Mutex<HashSet<String>>,
    slow: AtomicBool,
    asked: AtomicUsize,
    /// Between turns, the hub says the thread is closed rather than that
    /// it knows no such token.
    closed: AtomicBool,
    /// Asked of a thread that may be waking ([`Threads::woken`]), the hub
    /// waits for its turn to begin.
    wakes: AtomicBool,
}

impl Turns {
    fn end_turn(&self, token: &str) {
        self.between.lock().unwrap().insert(token.to_owned());
    }

    fn begin_turn(&self, token: &str) {
        self.between.lock().unwrap().remove(token);
    }

    fn asked(&self) -> usize {
        self.asked.load(Ordering::SeqCst)
    }
}

impl Threads for Turns {
    fn whose<'a>(&'a self, token: &'a str) -> Fut<'a, Whose> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let between = self.between.lock().unwrap().contains(token);
            let said = match (between, self.closed.load(Ordering::SeqCst)) {
                (true, true) => match self.inner.whose(token).await {
                    Whose::Thread(seat) => Whose::Closed(seat.thread),
                    other => other,
                },
                (true, false) => Whose::Unknown,
                (false, _) => self.inner.whose(token).await,
            };
            // Worked out, and not yet said.
            while self.slow.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            said
        })
    }

    fn woken<'a>(&'a self, token: &'a str, said: Whose) -> Fut<'a, Whose> {
        Box::pin(async move {
            if !self.wakes.load(Ordering::SeqCst) {
                return said;
            }
            let until = tokio::time::Instant::now() + WAKE_WAIT;
            while self.between.lock().unwrap().contains(token) && tokio::time::Instant::now() < until {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            self.whose(token).await
        })
    }
}

/// A world whose hub has turns.
fn with_turns(name: &str, provider: SocketAddr) -> (Linked, Arc<Turns>) {
    // A hub that is slow with an answer is waited for.
    with_turns_asked(name, provider, 5_000)
}

/// [`with_turns`], a plain question given `ask_ms`.
fn with_turns_asked(name: &str, provider: SocketAddr, ask_ms: u64) -> (Linked, Arc<Turns>) {
    let turns: Arc<Mutex<Option<Arc<Turns>>>> = Arc::default();
    let its = turns.clone();
    let world = Linked::build(
        name,
        vec![account("a", "messages", provider)],
        |config, link| {
            config.batch = 1;
            // A token the hub does not know is not asked about again for
            // half a minute: longer than any wait here.
            link.unknown_ms = 30_000;
            link.ask_ms = ask_ms;
        },
        move |hub| {
            let threads = Arc::new(Turns {
                inner: hub.threads.clone(),
                between: Mutex::default(),
                slow: AtomicBool::new(false),
                asked: AtomicUsize::new(0),
                closed: AtomicBool::new(false),
                wakes: AtomicBool::new(false),
            });
            *its.lock().unwrap() = Some(threads.clone());
            let mut wired = hub.hub();
            wired.threads = threads;
            wired
        },
        false,
    );
    let turns = turns.lock().unwrap().clone().unwrap();
    (world, turns)
}

/// The hub's records, able to stop taking them: a disk that is stuck.
struct Stalling {
    inner: Arc<MemoryUsage>,
    stuck: AtomicBool,
}

impl Usage for Stalling {
    fn write(&self, batch: &[RequestRecord]) {
        while self.stuck.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.inner.write(batch);
    }

    fn lost(&self, count: u64) {
        self.inner.lost(count);
    }
}

/// The two parts of a hub that a test can stop.
type Stuck = (Arc<Asked>, Arc<Stalling>);

/// The hub's records, taking only as many batches as it is let: a hub
/// that is behind.
struct Paced {
    inner: Arc<MemoryUsage>,
    let_through: AtomicUsize,
    taken: AtomicUsize,
}

impl Usage for Paced {
    fn write(&self, batch: &[RequestRecord]) {
        while self.taken.load(Ordering::SeqCst) >= self.let_through.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.taken.fetch_add(1, Ordering::SeqCst);
        self.inner.write(batch);
    }

    fn lost(&self, count: u64) {
        self.inner.lost(count);
    }
}

/// Lets everything through when the test ends, however it ends.
struct LetGo(Arc<Paced>);

impl Drop for LetGo {
    fn drop(&mut self) {
        self.0.let_through.store(usize::MAX, Ordering::SeqCst);
    }
}

/// Each step of an answer, with a wait before it.
fn slowly(steps: Vec<Step>, gap_ms: u64) -> Vec<Step> {
    steps
        .into_iter()
        .flat_map(|step| [Step::Sleep(gap_ms), step])
        .collect()
}

/// The hub away: the gateway's own `502` (never the provider's `503`/`529`),
/// never typed `overloaded_error`, tried again after a second.
fn hub_away(reply: &Reply) {
    assert_eq!(reply.status, 502, "{}", reply.text());
    assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
    assert_eq!(reply.json()["error"]["code"], "hub_away");
    assert_eq!(reply.json()["error"]["origin"], "gateway");
    assert_eq!(reply.json()["error"]["type"], "api_error");
    assert_eq!(reply.header("retry-after"), Some("1"));
    assert!(reply.text().contains("try again"), "{}", reply.text());
}

// ------------------------------------------------- what the gateway is told

#[test]
fn a_request_never_waits_on_the_hub_for_what_the_gateway_has_been_told() {
    let a = Standin::start(|_, _| messages_stream());
    let asked: Arc<Mutex<Option<Arc<Asked>>>> = Arc::default();
    let its = asked.clone();
    let world = Linked::build(
        "told",
        vec![account("a", "messages", a.addr)],
        |_, _| {},
        move |hub| {
            let threads = Asked::over(hub);
            *its.lock().unwrap() = Some(threads.clone());
            let mut wired = hub.hub();
            wired.threads = threads;
            wired
        },
        false,
    );
    let asked = asked.lock().unwrap().clone().unwrap();
    let (one, two) = (world.thread(1), world.thread(2));
    // To start, the gateway asked for one thing: the secret its liveness
    // address needs, by name. The accounts came with the welcome.
    let start = world.link();
    assert!(start.up);
    assert_eq!((start.welcomed, start.asked), (1, 1));

    run(async {
        // The first sight of a token costs one round trip: whose it is, and
        // with it the account its thread is on. The account's credential,
        // the first time it is used, costs one more.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(world.link().asked, start.asked + 2);
        assert_eq!(asked.count(), 1);

        // A later request asks the hub nothing.
        for _ in 0..5 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
        assert_eq!(world.link().asked, start.asked + 2);
        assert_eq!(asked.count(), 1);

        // Another thread's first, on an account already used: one, no more.
        assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        assert_eq!(world.link().asked, start.asked + 3);
        assert_eq!(asked.count(), 2);

        // The hub stops answering questions altogether. The threads the
        // gateway has been told about are served as before: nothing they
        // need is asked.
        asked.stuck.store(true, Ordering::SeqCst);
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
            assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        }
        assert_eq!(world.link().asked, start.asked + 3);
        assert_eq!(asked.count(), 2);
    });
    assert_eq!(a.seen().len(), 13);

    // What the gateway did reached the hub all the same: both bindings, and
    // a record of every request.
    let records = world.records(13);
    assert_eq!(records.len(), 13);
    assert!(records.iter().all(|record| record.status == 200));
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 2, "{bindings:?}");
    assert!(bindings
        .iter()
        .all(|b| b.account == "a" && b.from.is_none()));
    let view = world.link();
    assert_eq!((view.held, view.dropped, view.tokens), (0, 0, 2));
    // The hub's end counted the same questions.
    assert_eq!(world.hub_view().asked, 4);
}

#[test]
fn what_the_hub_pushes_keeps_the_gateway_fresh() {
    let a = Standin::start(|_, _| messages_stream());
    let b = Standin::start(|_, _| messages_stream());
    let world = Linked::start("pushed", vec![account("a", "messages", a.addr)], |_, _| {});
    let (one, two) = (world.thread(1), world.thread(2));
    run(async {
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        let asked = world.link().asked;

        // A thread ended. The hub says so, and its token stops working at
        // the gateway, which did not have to ask.
        world.hub.threads.end(&thread_id(1));
        world.served().thread_ended(&thread_id(1));
        let reply = until_status(world.addr, &one, 401, 3_000).await;
        assert_eq!(reply.status, 401, "{}", reply.text());
        assert_eq!(reply.json()["error"]["code"], "thread_ended");
        assert_eq!(world.link().asked, asked);

        // The accounts changed: there is another, and the first is limited
        // with no end known. The hub sends them as they are, and the
        // thread's next request goes to the other.
        world.hub.secrets.put("credential-of-b", &key_of("b"));
        world.hub.accounts.put(account("b", "messages", b.addr));
        world.hub.accounts.change("a", |row| {
            row.state = AccountState::Limited;
            row.until = None;
            row.cause = Some("the hub was told so".into());
        });
        world.served().accounts_changed();
        let until = Instant::now() + Duration::from_secs(3);
        while b.seen().is_empty() && Instant::now() < until {
            assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        }
        assert_eq!(b.seen().len(), 1, "the thread did not move to the other");
        // The one question that cost was for the other's credential.
        assert_eq!(world.link().asked, asked + 1);
    });
    // The gateway told the hub of the move, and why. On a busy machine the
    // hub may take longer to have it than the flush waits.
    world.gateway.flush();
    run(within(10_000, || world.hub.accounts.bindings().len() >= 3));
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 3, "{bindings:?}");
    let moved = &bindings[2];
    assert_eq!(
        (moved.thread.clone(), moved.account.as_str()),
        (thread_id(2), "b")
    );
    assert_eq!(
        (moved.from.as_deref(), &moved.why),
        (Some("a"), &Why::Limited)
    );

    // A binding the hub makes itself: the first account is good again, and
    // the hub puts the thread back on it. The gateway is told, and follows
    // without making a binding of its own.
    let to_a = a.seen().len();
    run(async {
        world.hub.accounts.change("a", |row| {
            row.state = AccountState::Ok;
            row.cause = None;
        });
        world.served().accounts_changed();
        let back = Binding {
            thread: thread_id(2),
            account: "a".into(),
            from: Some("b".into()),
            why: Why::Bound,
            at: now_ms(),
        };
        world.wired.accounts.bind(back).await.unwrap();
        world.served().bound(&thread_id(2), "a");
        let until = Instant::now() + Duration::from_secs(3);
        while a.seen().len() == to_a && Instant::now() < until {
            assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        }
        assert_eq!(a.seen().len(), to_a + 1, "the thread did not follow");
        let to_b = b.seen().len();
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
        }
        assert_eq!((a.seen().len(), b.seen().len()), (to_a + 4, to_b));
    });
    world.gateway.flush();
    run(within(10_000, || world.hub.accounts.bindings().len() >= 4));
    // Four bindings in all: the gateway's three, and the hub's own.
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 4, "{bindings:?}");
    assert_eq!(world.link().welcomed, 1);
}

// ------------------------------------------------- the hub away, and back

#[test]
fn the_hub_can_go_away_and_come_back_without_cutting_an_answer() {
    let slow = Arc::new(AtomicBool::new(false));
    let is_slow = slow.clone();
    let a = Standin::start(move |_, _| match is_slow.load(Ordering::SeqCst) {
        // Six steps 300 ms apart: an answer that takes 1.8 s.
        true => slowly(messages_stream(), 300),
        false => messages_stream(),
    });
    let mut world = Linked::start(
        "away",
        vec![account("a", "messages", a.addr)],
        |config, _| config.batch = 1,
    );
    let (one, two, three) = (world.thread(1), world.thread(2), world.thread(3));
    run(async {
        // Thread one is known and on an account. Thread two's token is
        // known, and it is on no account yet. Thread three has never asked.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(ask_for_no_model(world.addr, &two).await.status, 404);
        assert_eq!(world.records(2).len(), 2);

        // An answer is under way when the hub goes away.
        slow.store(true, Ordering::SeqCst);
        let (addr, token) = (world.addr, one.clone());
        let under_way = tokio::spawn(async move { ask_messages(addr, &token, true).await });
        tokio::time::sleep(Duration::from_millis(700)).await;
        world.hub_goes_away();
        assert!(within(3_000, || !world.link().up).await);

        // It goes on to its end, whole.
        let reply = under_way.await.unwrap();
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!reply.broken);
        assert!(reply.text().contains("event: message_stop\n"));
        assert!(reply.ended_after >= Duration::from_millis(1_500));
        assert!(!world.link().up, "the hub was to be away while it ended");
        slow.store(false, Ordering::SeqCst);

        // With the hub away, a thread the gateway knows is served.
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
        // A token it has never seen is told to try again: never that the
        // token is wrong.
        hub_away(&ask_messages(world.addr, &three, true).await);
        // A thread that needs an account is told the same: no binding is
        // made that the hub cannot be told about.
        let reply = ask_messages(world.addr, &two, true).await;
        hub_away(&reply);
        assert!(reply.text().contains("cannot be told"), "{}", reply.text());
        // Neither reached a provider.
        assert_eq!(a.seen().len(), 5);

        // The records wait in the gateway: the slow answer's, three more,
        // and the two refusals. None is dropped.
        assert!(within(3_000, || world.link().held == 6).await);
        assert_eq!(world.link().dropped, 0);
        assert_eq!(world.hub.usage.records().len(), 2);
        assert_eq!(world.hub.accounts.bindings().len(), 1);

        // Meanwhile, at the hub, thread one ends.
        world.hub.threads.end(&thread_id(1));

        // The hub comes back. The gateway says what it holds, sends what
        // it queued, and takes the hub's word on every token.
        world.hub_comes_back();
        assert!(within(5_000, || world.link().up).await);
        assert_eq!(world.link().welcomed, 2);
        let records = world.records(8);
        assert_eq!(records.len(), 8);
        let view = world.link();
        assert_eq!((view.held, view.dropped), (0, 0));
        assert_eq!(*world.hub.usage.lost.lock().unwrap(), 0);

        // The thread that ended meanwhile is refused from then on, and the
        // gateway did not have to ask: the hub's word came with its welcome.
        let asked = world.link().asked;
        let reply = ask_messages(world.addr, &one, true).await;
        assert_eq!(reply.status, 401, "{}", reply.text());
        assert_eq!(reply.json()["error"]["code"], "thread_ended");
        assert_eq!(world.link().asked, asked);

        // And what could not be done while the hub was away is done now.
        assert_eq!(ask_messages(world.addr, &three, true).await.status, 200);
        assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
    });
    world.gateway.flush();
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 3, "{bindings:?}");
    // Six of the eight records were made while the hub was away. Each is
    // there once.
    let records = world.records(11);
    assert_eq!(records.len(), 11);
    // The two refusals while the hub was away: `502`, the gateway's own.
    assert_eq!(records.iter().filter(|r| r.status == 502).count(), 2);
    assert_eq!(records.iter().filter(|r| r.status == 200).count(), 7);
}

#[test]
fn the_queue_for_the_hub_is_bounded_and_what_is_dropped_is_counted_and_told() {
    let a = Standin::start(|_, _| messages_whole());
    // Room for four records while the hub is not taking them.
    let mut world = Linked::start(
        "queue",
        vec![account("a", "messages", a.addr)],
        |config, link| {
            config.batch = 1;
            link.queue = 4;
        },
    );
    let one = world.thread(1);
    run(async {
        assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        assert_eq!(world.records(1).len(), 1);
        world.hub_goes_away();
        assert!(within(3_000, || !world.link().up).await);

        // Ten requests with the hub away, all served.
        for _ in 0..10 {
            assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        }
        assert!(
            within(3_000, || {
                let view = world.link();
                view.held as u64 + view.dropped == 10
            })
            .await
        );
        // Four records are held. Six were dropped, and counted.
        let view = world.link();
        assert_eq!((view.held, view.dropped), (4, 6));

        world.hub_comes_back();
        assert!(within(5_000, || world.link().up).await);
        // The hub gets the four, and is told that six are not coming, so a
        // sum made from the records says it is short.
        assert_eq!(world.records(5).len(), 5);
        assert!(within(3_000, || *world.hub.usage.lost.lock().unwrap() == 6).await);
        assert!(within(3_000, || world.link().held == 0).await);
        assert_eq!(world.hub.usage.records().len(), 5);
        assert_eq!(world.link().dropped, 6);
    });
}

// -------------------------------------------------- the gateway, restarted

struct Running {
    child: Child,
    addr: SocketAddr,
}

impl Running {
    /// Starts the program with no secret in its environment, and waits for
    /// the line that says where it listens.
    fn start(setup: &Path) -> Running {
        let mut child = Command::new(GATEWAY)
            .arg(setup)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        out.read_line(&mut line).unwrap();
        let said: serde_json::Value = match serde_json::from_str(&line) {
            Ok(said) => said,
            Err(_) => {
                let mut why = String::new();
                let _ = child.stderr.take().unwrap().read_to_string(&mut why);
                panic!("the program did not say where it listens: {why}");
            }
        };
        assert_eq!(said["link"], true);
        Running {
            child,
            addr: said["listen"][0].as_str().unwrap().parse().unwrap(),
        }
    }

    fn signal(&self, name: &str) {
        let done = Command::new("kill")
            .arg(format!("-{name}"))
            .arg(self.child.id().to_string())
            .status()
            .unwrap();
        assert!(done.success());
    }

    /// Waits for the program to end. Gives how it ended, and all it wrote
    /// to standard error.
    fn ended(mut self) -> (std::process::ExitStatus, String) {
        let mut said = String::new();
        let _ = self.child.stderr.take().unwrap().read_to_string(&mut said);
        (self.child.wait().unwrap(), said)
    }
}

/// Which of the stand-ins a request reached, by how many each had seen.
fn reached(before: &[usize], standins: &[&Standin]) -> usize {
    let grew: Vec<usize> = (0..standins.len())
        .filter(|&i| standins[i].seen().len() > before[i])
        .collect();
    assert_eq!(grew.len(), 1, "one request reached {grew:?}");
    grew[0]
}

#[test]
fn the_gateway_can_be_killed_and_started_again_with_no_state_file_of_its_own() {
    let dir = room("killed");
    let a = Standin::start(|_, _| messages_stream());
    let b = Standin::start(|_, _| messages_stream());
    let standins = [&a, &b];
    let hub = MemoryHub::default();
    for (name, at) in [("a", a.addr), ("b", b.addr)] {
        hub.secrets
            .put(&format!("credential-of-{name}"), &key_of(name));
        hub.accounts.put(account(name, "messages", at));
    }
    hub.secrets.put("live", LIVE_TOKEN);
    let tokens: Vec<String> = (1..=6u32)
        .map(|n| {
            let token = format!("token-of-thread-{n}");
            hub.threads.start(&token, thread_id(n), None, None);
            token
        })
        .collect();
    let path = dir.join("hub.sock");
    let served = HubLink::serve(&path, hub.hub()).unwrap();

    // The file the hub starts the program with: where to listen, and where
    // the hub is. No account, no thread, no secret, and no file to keep.
    let setup = dir.join("setup.json");
    let file = serde_json::json!({
        "gateway": {
            "listen": ["127.0.0.1:0"],
            "live": "127.0.0.1:0",
            "live_token": "live",
            "workers": 1,
            "batch_every_ms": 20,
        },
        "link": { "path": path, "ask_ms": 1_000 },
    });
    std::fs::write(&setup, serde_json::to_vec_pretty(&file).unwrap()).unwrap();

    // Each thread asks twice, and is put on an account.
    let first = Running::start(&setup);
    let mut was_on = Vec::new();
    run(async {
        for token in &tokens {
            let before = [a.seen().len(), b.seen().len()];
            assert_eq!(ask_messages(first.addr, token, true).await.status, 200);
            was_on.push(reached(&before, &standins));
            assert_eq!(ask_messages(first.addr, token, true).await.status, 200);
        }
        assert!(within(5_000, || hub.usage.records().len() == 12).await);
    });
    assert_eq!(hub.accounts.bindings().len(), 6);
    // Both accounts are in use: there is something to get wrong.
    assert!(was_on.contains(&0) && was_on.contains(&1), "{was_on:?}");

    // Killed, with no chance to write anything. It kept nothing anyway:
    // the directory holds the socket and the file it was started with.
    first.signal("KILL");
    let (status, said) = first.ended();
    assert!(!status.success());
    assert_eq!(names_in(&dir), ["hub.sock", "setup.json"]);

    // Started again, it gets all it needs from the hub over the link: every
    // thread goes to the account it was on, and none is bound again.
    let second = Running::start(&setup);
    run(async {
        for (token, was_on) in tokens.iter().zip(&was_on) {
            let before = [a.seen().len(), b.seen().len()];
            assert_eq!(ask_messages(second.addr, token, true).await.status, 200);
            assert_eq!(reached(&before, &standins), *was_on);
        }
    });
    assert_eq!(served.view().connections, 2);

    // Told to stop, it gives the hub what it recorded, and ends.
    second.signal("TERM");
    let (status, said_again) = second.ended();
    assert!(status.success(), "{said_again}");
    assert_eq!(hub.usage.records().len(), 18);
    assert_eq!(hub.accounts.bindings().len(), 6);
    assert_eq!(names_in(&dir), ["hub.sock", "setup.json"]);

    // Neither run printed a secret it was given over the link.
    for said in [said, said_again] {
        assert!(!said.contains(LIVE_TOKEN), "{said}");
        assert!(!said.contains(&key_of("a")) && !said.contains(&key_of("b")));
        assert!(tokens.iter().all(|token| !said.contains(token.as_str())));
    }
    served.stop();
}

/// Told to drain, the program goes on serving: the answer under way ends
/// whole, a new request is answered, and then it ends cleanly, with what
/// it recorded given to the hub. Its hello said it drains, so a hub knows
/// it may be told to.
#[test]
fn told_to_drain_it_ends_once_no_answer_is_under_way() {
    let dir = room("drain");
    let slow = Arc::new(AtomicBool::new(true));
    let is_slow = slow.clone();
    let a = Standin::start(move |_, _| match is_slow.load(Ordering::SeqCst) {
        // Six steps 300 ms apart: an answer that takes 1.8 s.
        true => slowly(messages_stream(), 300),
        false => messages_stream(),
    });
    let hub = MemoryHub::default();
    hub.secrets.put("credential-of-a", &key_of("a"));
    hub.accounts.put(account("a", "messages", a.addr));
    hub.secrets.put("live", LIVE_TOKEN);
    let token = "token-of-thread-1".to_owned();
    hub.threads.start(&token, thread_id(1), None, None);
    let path = dir.join("hub.sock");
    let served = HubLink::serve(&path, hub.hub()).unwrap();
    let setup = dir.join("setup.json");
    let file = serde_json::json!({
        "gateway": { "listen": ["127.0.0.1:0"], "workers": 1, "batch_every_ms": 20 },
        "link": { "path": path, "ask_ms": 1_000 },
    });
    std::fs::write(&setup, serde_json::to_vec_pretty(&file).unwrap()).unwrap();

    let mut gateway = Running::start(&setup);
    run(async {
        assert!(within(5_000, || served.view().connected).await);
        assert!(served.view().drains, "{:?}", served.view());

        let (addr, slow_token) = (gateway.addr, token.clone());
        let under_way = tokio::spawn(async move { ask_messages(addr, &slow_token, true).await });
        tokio::time::sleep(Duration::from_millis(600)).await;
        gateway.signal("USR2");
        // Still serving while it drains.
        tokio::time::sleep(Duration::from_millis(200)).await;
        slow.store(false, Ordering::SeqCst);
        assert_eq!(ask_messages(gateway.addr, &token, true).await.status, 200);

        let reply = under_way.await.unwrap();
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!reply.broken, "the answer under way was cut");
        assert!(reply.text().contains("event: message_stop\n"));
        assert!(reply.ended_after >= Duration::from_millis(1_500));
    });
    // It ends by itself, soon after.
    let until = Instant::now() + Duration::from_secs(10);
    while gateway.child.try_wait().unwrap().is_none() {
        assert!(Instant::now() < until, "a drained gateway did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (status, said) = gateway.ended();
    assert!(status.success(), "{said}");
    assert!(said.contains("drained"), "{said}");
    assert_eq!(
        hub.usage.records().len(),
        2,
        "what it recorded was not given to the hub"
    );
    served.stop();
}

/// A hub with one account served by `a`, a thread on it, and the file the
/// program is started with: a world for the drain's tests.
fn drain_world(name: &str, a: &Standin) -> (MemoryHub, HubLink, PathBuf, PathBuf, String) {
    let dir = room(name);
    let hub = MemoryHub::default();
    hub.secrets.put("credential-of-a", &key_of("a"));
    hub.accounts.put(account("a", "messages", a.addr));
    hub.secrets.put("live", LIVE_TOKEN);
    let token = "token-of-thread-1".to_owned();
    hub.threads.start(&token, thread_id(1), None, None);
    let path = dir.join("hub.sock");
    let served = HubLink::serve(&path, hub.hub()).unwrap();
    let setup = dir.join("setup.json");
    let file = serde_json::json!({
        "gateway": { "listen": ["127.0.0.1:0"], "workers": 1, "batch_every_ms": 20 },
        "link": { "path": path, "ask_ms": 1_000 },
    });
    std::fs::write(&setup, serde_json::to_vec_pretty(&file).unwrap()).unwrap();
    (hub, served, path, setup, token)
}

/// Waits at most `within` for the program to end on its own.
fn ends_within(gateway: &mut Running, within: Duration) -> bool {
    let until = Instant::now() + within;
    while gateway.child.try_wait().unwrap().is_none() {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    true
}

/// Asks for a streamed answer on a connection of its own, with a small
/// receive buffer, read by a caller that takes its time: nothing at all for
/// `pause` once the head has come, then `chunk` bytes every `gap`. Gives
/// the body as the caller got it, its chunks put together again.
fn ask_slowly(addr: SocketAddr, token: &str, pause: Duration, chunk: usize, gap: Duration) -> Vec<u8> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, None).unwrap();
    socket.set_recv_buffer_size(8 * 1024).unwrap();
    socket.connect(&addr.into()).unwrap();
    let mut stream: std::net::TcpStream = socket.into();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let body = messages_body(MODEL, true);
    let request = format!(
        "POST /v1/messages HTTP/1.1\r\nhost: gateway\r\nauthorization: Bearer {token}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut got = Vec::new();
    let mut buf = vec![0u8; chunk];
    // The head first.
    while !got.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf[..1]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
        }
    }
    std::thread::sleep(pause);
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => got.extend_from_slice(&buf[..n]),
        }
        std::thread::sleep(gap);
    }
    let at = got.windows(4).position(|w| w == b"\r\n\r\n").map_or(got.len(), |at| at + 4);
    let (head, body) = got.split_at(at);
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    if !head.contains("transfer-encoding: chunked") {
        return body.to_vec();
    }
    // Chunked: each piece is its length in hex, a line, the piece, a line.
    let mut whole = Vec::new();
    let mut rest = body;
    while let Some(end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..end]).trim(), 16).unwrap_or(0);
        rest = &rest[end + 2..];
        if size == 0 || rest.len() < size {
            whole.extend_from_slice(&rest[..size.min(rest.len())]);
            break;
        }
        whole.extend_from_slice(&rest[..size]);
        rest = &rest[(size + 2).min(rest.len())..];
    }
    whole
}

/// A drain waits for the caller too: an answer whose provider is done, but
/// which still waits in the gateway for a caller slow to take it, is
/// handed over whole before the program ends.
#[test]
fn a_draining_gateway_hands_a_slow_caller_the_whole_answer_before_it_ends() {
    const PIECES: usize = 200;
    let text = "x".repeat(16 * 1024);
    let delta = event(
        "content_block_delta",
        &format!(r#"{{"type":"content_block_delta","delta":{{"type":"text_delta","text":"{text}"}}}}"#),
    );
    let a = Standin::start(move |_, _| {
        vec![
            Step::Head(200, event_stream()),
            Step::Piece(event(
                "message_start",
                r#"{"type":"message_start","message":{"id":"m1","usage":{"input_tokens":12,"output_tokens":1}}}"#,
            )),
            Step::Burst(delta.clone(), PIECES),
            Step::Piece(event(
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#,
            )),
            Step::Piece(event("message_stop", r#"{"type":"message_stop"}"#)),
            Step::End,
        ]
    });
    let (hub, served, _path, setup, token) = drain_world("drain-slow", &a);
    let mut gateway = Running::start(&setup);
    run(async { assert!(within(5_000, || served.view().connected && served.view().drains).await) });

    // About 3 MB, taken 16 KiB every 5 ms after a pause in which the drain
    // is asked for: the provider is done long before the caller is.
    let addr = gateway.addr;
    let caller = std::thread::spawn(move || {
        ask_slowly(addr, &token, Duration::from_millis(800), 16 * 1024, Duration::from_millis(5))
    });
    std::thread::sleep(Duration::from_millis(300));
    gateway.signal("USR2");
    let body = caller.join().unwrap();
    let body = String::from_utf8_lossy(&body);
    assert_eq!(body.matches("event: content_block_delta\n").count(), PIECES, "pieces of the answer were lost");
    assert!(body.contains("event: message_stop\n"), "the answer's end was lost");

    assert!(ends_within(&mut gateway, Duration::from_secs(10)), "a drained gateway did not end");
    let (status, said) = gateway.ended();
    assert!(status.success(), "{said}");
    assert!(said.contains("drained"), "{said}");
    assert_eq!(hub.usage.records().len(), 1);
    served.stop();
}

/// Told to drain with no hub to start the gateway that takes over, it goes
/// on serving what it knows; once a hub is back, it ends.
#[test]
fn a_draining_gateway_waits_for_a_hub_before_it_ends() {
    let a = Standin::start(|_, _| messages_stream());
    let (hub, served, path, setup, token) = drain_world("drain-alone", &a);
    let mut gateway = Running::start(&setup);
    run(async {
        assert!(within(5_000, || served.view().connected && served.view().drains).await);
        // A thread it knows, so it can be served with the hub away.
        assert_eq!(ask_messages(gateway.addr, &token, true).await.status, 200);
    });
    served.stop();
    std::thread::sleep(Duration::from_millis(300));
    gateway.signal("USR2");
    // Idle, and told to drain: it stays, and serves.
    assert!(!ends_within(&mut gateway, Duration::from_millis(1_500)), "it ended with no hub to start another");
    run(async { assert_eq!(ask_messages(gateway.addr, &token, true).await.status, 200) });

    // A hub is back: it drains and ends.
    let served = HubLink::serve(&path, hub.hub()).unwrap();
    assert!(ends_within(&mut gateway, Duration::from_secs(10)), "it did not end once a hub was back");
    let (status, said) = gateway.ended();
    assert!(status.success(), "{said}");
    assert!(said.contains("drained"), "{said}");
    served.stop();
}

// ------------------------------------------------------------------- turns

#[test]
fn a_thread_is_served_in_its_turns_and_refused_between_them() {
    let slow = Arc::new(AtomicBool::new(false));
    let is_slow = slow.clone();
    let a = Standin::start(move |_, _| match is_slow.load(Ordering::SeqCst) {
        // Six steps 200 ms apart: an answer that takes 1.2 s.
        true => slowly(messages_stream(), 200),
        false => messages_stream(),
    });
    let (world, turns) = with_turns("turns", a.addr);
    let one = world.thread(1);
    run(async {
        // In its turn the thread is served, and put on an account.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        let asked = turns.asked();
        assert_eq!(asked, 1);

        // Its turn is over, and the gateway has not been told: it goes on
        // with what it was told, and asks nothing.
        turns.end_turn(&one);
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(turns.asked(), asked);

        // Told, it lets go of what it held, asks, and refuses.
        world.served().ask_again(&thread_id(1));
        assert_eq!(until_status(world.addr, &one, 401, 3_000).await.status, 401);
        assert_eq!(world.link().tokens, 0);
        // While the hub does not know the token, it is asked once.
        let asked = turns.asked();
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 401);
        assert_eq!(turns.asked(), asked);

        // The next turn begins. Told, the gateway asks again at once, and
        // does not wait out the time it keeps a token nobody knew.
        turns.begin_turn(&one);
        world.served().ask_again(&thread_id(1));
        let began = Instant::now();
        assert_eq!(until_status(world.addr, &one, 200, 3_000).await.status, 200);
        assert!(began.elapsed() < Duration::from_secs(3));
        // The thread is where it was: put on an account once.
        assert_eq!(world.hub.accounts.bindings().len(), 1);

        // An answer under way when the turn ends is not cut.
        slow.store(true, Ordering::SeqCst);
        let (addr, token) = (world.addr, one.clone());
        let under_way = tokio::spawn(async move { ask_messages(addr, &token, true).await });
        tokio::time::sleep(Duration::from_millis(400)).await;
        turns.end_turn(&one);
        world.served().ask_again(&thread_id(1));
        assert!(within(3_000, || world.link().tokens == 0).await);
        let reply = under_way.await.unwrap();
        assert_eq!(reply.status, 200, "{}", reply.text());
        assert!(!reply.broken);
        assert!(reply.text().contains("event: message_stop\n"));
        slow.store(false, Ordering::SeqCst);
        // And the next request is refused.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 401);
    });
}

/// A thread between turns is refused as closed: the record names its
/// thread, and the refusal is not held (a token nobody knows is, here for
/// half a minute), so the request sent as its next turn opens is served
/// even before the hub tells the gateway to ask again.
#[test]
fn a_thread_between_turns_is_refused_as_closed_and_served_as_its_turn_opens() {
    let a = Standin::start(|_, _| messages_stream());
    let (world, turns) = with_turns("closed", a.addr);
    turns.closed.store(true, Ordering::SeqCst);
    let one = world.thread(1);
    run(async {
        turns.end_turn(&one);
        let reply = ask_messages(world.addr, &one, true).await;
        assert_eq!(reply.status, 401, "{}", reply.text());
        assert_eq!(reply.header("x-pill-origin"), Some("gateway"));
        assert_eq!(reply.json()["error"]["code"], "turn_closed");
        assert_eq!(reply.json()["error"]["type"], "authentication_error");
        assert!(reply.text().contains("no open turn"), "{}", reply.text());
        assert_eq!(world.link().tokens, 0, "nothing held of it");

        // Asked about again each time, never answered from memory.
        let asked = turns.asked();
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 401);
        assert!(turns.asked() > asked);

        // Its turn opens a moment later, the gateway not told yet: the
        // very next request is served.
        turns.begin_turn(&one);
        let reply = ask_messages(world.addr, &one, true).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    });
    let records = world.records(3);
    let refused: Vec<&RequestRecord> = records.iter().filter(|record| record.status == 401).collect();
    assert_eq!(refused.len(), 2, "{records:?}");
    assert!(refused.iter().all(|record| record.thread == Some(thread_id(1))), "{refused:?}");
}

/// A thread that wakes by itself asks the model before the hub hears of it:
/// over the link too the hub waits for its wake, past the time the gateway
/// gives a plain question, and the request is served as its turn begins.
/// Where none begins it is refused once that one wait is over, however
/// often something else changes at the hub meanwhile.
#[test]
fn a_waking_threads_request_is_waited_for_over_the_link_once() {
    let a = Standin::start(|_, _| messages_stream());
    let (world, turns) = with_turns_asked("wakes", a.addr, 500);
    turns.closed.store(true, Ordering::SeqCst);
    turns.wakes.store(true, Ordering::SeqCst);
    let one = world.thread(1);
    run(async {
        turns.end_turn(&one);
        let (reply, ()) = tokio::join!(ask_messages(world.addr, &one, true), async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            turns.begin_turn(&one);
        });
        assert_eq!(reply.status, 200, "{}", reply.text());

        turns.end_turn(&one);
        world.served().ask_again(&thread_id(1));
        // Told over the link: a request sent before the gateway let go of
        // what it held would still be the open turn's, and served.
        assert!(within(3_000, || world.link().tokens == 0).await);
        let began = Instant::now();
        let mut asking = std::pin::pin!(ask_messages(world.addr, &one, true));
        let reply = loop {
            tokio::select! {
                reply = &mut asking => break reply,
                _ = tokio::time::sleep(Duration::from_millis(20)) => world.served().ask_again(&thread_id(2)),
            }
        };
        assert_eq!(reply.status, 401, "{}", reply.text());
        assert_eq!(reply.json()["error"]["code"], "turn_closed");
        let took = began.elapsed();
        assert!(took >= WAKE_WAIT && took < WAKE_WAIT * 2, "{took:?}");
    });
}

#[test]
fn an_answer_worked_out_before_a_turn_ended_is_not_given_after_it() {
    let a = Standin::start(|_, _| messages_whole());
    let (world, turns) = with_turns("stale", a.addr);
    let one = world.thread(1);
    run(async {
        // The gateway sees the token for the first time, and asks. The hub
        // works out that it is the thread's, and is slow to say so.
        turns.slow.store(true, Ordering::SeqCst);
        let (addr, token) = (world.addr, one.clone());
        let asking = tokio::spawn(async move { ask_messages(addr, &token, false).await });
        assert!(within(3_000, || turns.asked() == 1).await);

        // Meanwhile the turn ends, and the hub says so.
        turns.end_turn(&one);
        world.served().ask_again(&thread_id(1));
        tokio::time::sleep(Duration::from_millis(50)).await;

        // The answer worked out before that is not what the gateway gets:
        // the hub works it out again, and the request is refused.
        turns.slow.store(false, Ordering::SeqCst);
        assert_eq!(asking.await.unwrap().status, 401);
        assert_eq!(turns.asked(), 2);
        assert_eq!(world.link().tokens, 0);
        assert_eq!(ask_messages(world.addr, &one, false).await.status, 401);
    });
}

// ------------------------------------------------------ a record given twice

/// What is in a file of lines, or nothing if it is not there.
fn lines_of(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .map(|all| all.lines().map(str::to_owned).collect())
        .unwrap_or_default()
}

/// Every record has an id of its own, made as the record's other ids are.
fn ids_of(records: &[RequestRecord]) -> HashSet<String> {
    for record in records {
        let ulid = record.id.strip_prefix("req_").expect("an id");
        let made_so = |c: char| c.is_ascii_digit() || c.is_ascii_uppercase();
        assert!(
            ulid.len() == 26 && ulid.chars().all(made_so),
            "{}",
            record.id
        );
    }
    records.iter().map(|record| record.id.clone()).collect()
}

#[test]
fn a_hub_killed_after_taking_records_and_before_saying_so_counts_each_once() {
    let a = Standin::start(|_, _| messages_whole());
    let mut world = Linked::build(
        "twice",
        vec![account("a", "messages", a.addr)],
        |config, link| {
            config.batch = 1;
            // The gateway is not to give up on a hub it cannot hear: this
            // is about a hub that dies, not one that goes quiet.
            link.silent_ms = 30_000;
        },
        |hub| hub.hub(),
        true,
    );
    let one = world.thread(1);
    run(async {
        assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        assert_eq!(world.records(1).len(), 1);
        assert!(within(3_000, || world.link().held == 0).await);

        // From here the hub takes what it is sent, and nothing it says
        // gets back to the gateway.
        let tap = world.tap.as_ref().unwrap();
        tap.lose_what_the_hub_says(true);
        for _ in 0..5 {
            assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        }
        // The hub has the five. The gateway has not heard so, and holds
        // them still.
        assert!(within(5_000, || world.hub.usage.records().len() == 6).await);
        assert_eq!(world.link().held, 5);

        // The hub is killed. What it took, it kept. That it took it, it
        // never said, and it no longer knows what it was sent.
        world.hub_goes_away();
        assert!(within(3_000, || !world.link().up).await);
        world.tap.as_ref().unwrap().lose_what_the_hub_says(false);
        world.hub_comes_back();
        assert!(within(5_000, || world.link().up).await);

        // It is given the same five again, and counts each once.
        assert!(within(5_000, || world.link().held == 0).await);
        assert_eq!(*world.hub.usage.given_twice.lock().unwrap(), 5);
        let records = world.hub.usage.records();
        assert_eq!(records.len(), 6);
        assert_eq!(ids_of(&records).len(), 6);
        assert_eq!(*world.hub.usage.lost.lock().unwrap(), 0);
        assert_eq!(world.link().dropped, 0);

        // And the next one is one more.
        assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        assert_eq!(world.records(7).len(), 7);
        assert_eq!(*world.hub.usage.given_twice.lock().unwrap(), 5);
    });
}

#[test]
fn a_gateway_killed_with_records_queued_sends_each_once_and_says_how_many_it_lost() {
    let dir = room("spool");
    let a = Standin::start(|_, _| messages_whole());
    let hub = MemoryHub::default();
    hub.secrets.put("credential-of-a", &key_of("a"));
    hub.accounts.put(account("a", "messages", a.addr));
    hub.secrets.put("live", LIVE_TOKEN);
    let token = "token-of-thread-1".to_string();
    hub.threads.start(&token, thread_id(1), None, None);
    let path = dir.join("hub.sock");
    let spool = dir.join("spool");
    let served = HubLink::serve(&path, hub.hub()).unwrap();

    // The gateway as a hub starts it, with a file to keep what the hub has
    // not taken, and room for four records while it is not taking them.
    let setup = dir.join("setup.json");
    let file = serde_json::json!({
        "gateway": {
            "listen": ["127.0.0.1:0"],
            "live": "127.0.0.1:0",
            "live_token": "live",
            "workers": 1,
            "batch": 1,
            "batch_every_ms": 20,
        },
        "link": {
            "path": path, "ask_ms": 1_000, "ping_ms": 100, "silent_ms": 400,
            "queue": 4, "spool": spool,
        },
    });
    std::fs::write(&setup, serde_json::to_vec_pretty(&file).unwrap()).unwrap();

    let first = Running::start(&setup);
    run(async {
        // With the hub there, a record goes to it, and nothing is left in
        // the file.
        assert_eq!(ask_messages(first.addr, &token, false).await.status, 200);
        assert!(within(5_000, || hub.usage.records().len() == 1).await);
        assert!(
            within(5_000, || std::fs::read(&spool)
                .is_ok_and(|kept| kept.is_empty()))
            .await
        );
    });

    // A spool is one gateway's: a second is not started on it.
    let second_on_it = GatewayLink::connect(LinkSettings {
        spool: Some(spool.clone()),
        ..quick(&path)
    });
    match second_on_it {
        Err(why) => assert!(why.contains("in use by another gateway"), "{why}"),
        Ok(_) => panic!("two gateways on one spool"),
    }

    // The hub goes away, and ten requests are served without it.
    served.stop();
    run(async {
        for _ in 0..10 {
            assert_eq!(ask_messages(first.addr, &token, false).await.status, 200);
        }
        assert!(within(5_000, || lines_of(&spool).len() == 10).await);
    });
    // Four records are kept, each as it will be sent. Six had no room,
    // and are kept as a count.
    let kept = std::fs::read_to_string(&spool).unwrap();
    assert_eq!(count(&kept, r#"{"note":"usage","records":[{"id":"req_"#), 4);
    assert_eq!(count(&kept, r#"{"note":"lost","count":1}"#), 6);
    // A record has no text of a request or an answer in it, and no secret.
    assert!(!kept.contains("nobody's business") && !kept.contains(&token));
    assert!(!kept.contains(&key_of("a")) && !kept.contains(LIVE_TOKEN));
    let mode = std::fs::metadata(&spool).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    // Killed, with the four queued and the hub away. And killed in the
    // middle of writing a fifth: a part of a line is left at the end.
    first.signal("KILL");
    let (status, _) = first.ended();
    assert!(!status.success());
    assert_eq!(hub.usage.records().len(), 1);
    let mut torn = std::fs::OpenOptions::new()
        .append(true)
        .open(&spool)
        .unwrap();
    torn.write_all(br#"{"note":"usage","records":[{"id":"req_01"#)
        .unwrap();
    drop(torn);

    // The hub is back, and the gateway is started again. The hub is given
    // each of the four once, and is told that six are not coming.
    let served = HubLink::serve(&path, hub.hub()).unwrap();
    let second = Running::start(&setup);
    run(async {
        assert!(within(5_000, || hub.usage.records().len() == 5).await);
        assert!(within(5_000, || *hub.usage.lost.lock().unwrap() == 6).await);
        // The hub has everything, so the file is empty.
        assert!(
            within(5_000, || std::fs::read(&spool)
                .is_ok_and(|kept| kept.is_empty()))
            .await
        );
        // What the gateway records from here goes the same way.
        assert_eq!(ask_messages(second.addr, &token, false).await.status, 200);
        assert!(within(5_000, || hub.usage.records().len() == 6).await);
        assert!(
            within(5_000, || std::fs::read(&spool)
                .is_ok_and(|kept| kept.is_empty()))
            .await
        );
    });
    second.signal("TERM");
    let (status, said) = second.ended();
    assert!(status.success(), "{said}");
    let records = hub.usage.records();
    assert_eq!(records.len(), 6);
    assert_eq!(ids_of(&records).len(), 6);
    assert_eq!(*hub.usage.given_twice.lock().unwrap(), 0);
    assert_eq!(*hub.usage.lost.lock().unwrap(), 6);
    assert_eq!(std::fs::read(&spool).unwrap(), b"");
    assert_eq!(names_in(&dir), ["hub.sock", "setup.json", "spool"]);
    served.stop();
}

#[test]
fn records_the_hub_took_from_a_gateway_that_never_heard_so_are_sent_again_and_count_once() {
    let a = Standin::start(|_, _| messages_whole());
    let world = Linked::start(
        "heard",
        vec![account("a", "messages", a.addr)],
        |config, _| config.batch = 1,
    );
    let one = world.thread(1);
    run(async {
        for n in 1..=3 {
            assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
            assert_eq!(world.records(n).len(), n);
        }
    });
    // A gateway killed after the hub took its records, and before it
    // heard so, leaves them in its file: here, three the hub has.
    let spool = world.dir.join("spool");
    let left: String = world
        .hub
        .usage
        .records()
        .iter()
        .map(|record| {
            serde_json::json!({ "note": "usage", "records": [record] }).to_string() + "\n"
        })
        .collect();
    std::fs::write(&spool, left).unwrap();

    // The gateway started after it sends them again. The hub has each
    // already, and keeps the first.
    let link = GatewayLink::connect(LinkSettings {
        spool: Some(spool.clone()),
        ..quick(&world.path)
    })
    .unwrap_or_else(|why| panic!("{why}"));
    run(async {
        assert!(within(5_000, || *world.hub.usage.given_twice.lock().unwrap() == 3).await);
        assert!(
            within(5_000, || std::fs::read(&spool)
                .is_ok_and(|kept| kept.is_empty()))
            .await
        );
    });
    assert_eq!(world.hub.usage.records().len(), 3);
    assert_eq!(link.view().held, 0);
    link.stop();
}

#[test]
fn the_spool_does_not_grow_without_end_under_a_hub_that_stays_behind() {
    const ASKED: usize = 200;
    let a = Standin::start(|_, _| messages_whole());
    let paced: Arc<Mutex<Option<Arc<Paced>>>> = Arc::default();
    let its = paced.clone();
    let spool = room("behind").join("spool");
    let kept = spool.clone();
    let world = Linked::build(
        "behind-hub",
        vec![account("a", "messages", a.addr)],
        move |config, link| {
            config.batch = 1;
            link.spool = Some(kept);
            // Small, so that a test reaches it.
            link.spool_tidy_bytes = 2_000;
        },
        move |hub| {
            let usage = Arc::new(Paced {
                inner: hub.usage.clone(),
                let_through: AtomicUsize::new(0),
                taken: AtomicUsize::new(0),
            });
            *its.lock().unwrap() = Some(usage.clone());
            let mut wired = hub.hub();
            wired.usage = usage;
            wired
        },
        false,
    );
    let paced = paced.lock().unwrap().clone().unwrap();
    let _let_go = LetGo(paced.clone());
    let one = world.thread(1);
    let ids_in = |lines: &[String]| -> HashSet<String> {
        let mut ids = HashSet::new();
        for line in lines {
            let note: serde_json::Value = serde_json::from_str(line).unwrap();
            assert_eq!(note["note"], "usage", "{line}");
            for record in note["records"].as_array().unwrap() {
                ids.insert(record["id"].as_str().unwrap().to_owned());
            }
        }
        ids
    };
    run(async {
        // The hub takes nothing yet. Every record is held, and is in the
        // file.
        for _ in 0..ASKED {
            assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        }
        assert!(within(5_000, || lines_of(&spool).len() == ASKED).await);
        let all = ids_in(&lines_of(&spool));
        assert_eq!(all.len(), ASKED);

        // It takes 128 and stops again: behind, and not away. The hub
        // never has everything, so the file is never emptied. It is
        // written again without what the hub has said it has.
        paced.let_through.store(128, Ordering::SeqCst);
        assert!(within(5_000, || world.hub.usage.records().len() == 128).await);
        assert!(within(5_000, || lines_of(&spool).len() < ASKED).await);
        assert!(within(5_000, || lines_of(&spool).len() == world.link().held).await);
        let still = lines_of(&spool);
        assert!(
            still.len() >= ASKED - 128 && still.len() < ASKED / 2 + 16,
            "{}",
            still.len()
        );
        // What is in the file is what a gateway started after this one
        // would have to send: every record the hub does not have is there.
        let at_the_hub = ids_of(&world.hub.usage.records());
        let in_the_file = ids_in(&still);
        assert!(all
            .difference(&at_the_hub)
            .all(|id| in_the_file.contains(id)));
        assert!(in_the_file.is_subset(&all));
        // No file is left beside it.
        assert_eq!(names_in(spool.parent().unwrap()), ["spool"]);

        // The hub takes the rest. It has each once, and the file is empty.
        paced.let_through.store(usize::MAX, Ordering::SeqCst);
        assert_eq!(world.records(ASKED).len(), ASKED);
        assert!(within(5_000, || world.link().held == 0).await);
        assert!(
            within(5_000, || std::fs::read(&spool)
                .is_ok_and(|kept| kept.is_empty()))
            .await
        );
        assert_eq!(ids_of(&world.hub.usage.records()), all);
        assert_eq!(*world.hub.usage.given_twice.lock().unwrap(), 0);
    });
}

// ------------------------------------------------------------------ secrets

#[test]
fn a_secret_crosses_the_link_only_when_asked_for_by_name() {
    let a = Standin::start(|_, _| messages_stream());
    // Account "b" serves another model: nothing here ever uses it.
    let mut b = account("b", "messages", a.addr);
    b.models = [("another-model".to_string(), "another".to_string())].into();
    let world = Linked::build(
        "secret",
        vec![account("a", "messages", a.addr), b],
        |_, _| {},
        |hub| {
            hub.secrets
                .put("kept-to-itself", "a-secret-nobody-asked-for");
            hub.hub()
        },
        true,
    );
    let one = world.thread(1);
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
    });
    assert_eq!(world.records(3).len(), 3);
    let (to_hub, to_gateway) = world.tap.as_ref().unwrap().copies();

    // The secret the gateway's liveness address needs was asked for by its
    // name, and crossed once, in the answer.
    assert_eq!(count(&to_hub, r#""t":"secret""#), 1, "{to_hub}");
    assert!(to_hub.contains(r#""name":"live""#));
    assert_eq!(count(&to_gateway, LIVE_TOKEN), 1);
    // The account's key was asked for by the account's name, the first time
    // the account was used, and crossed once.
    assert_eq!(count(&to_hub, r#""t":"credential""#), 1);
    assert!(to_hub.contains(r#""account":"a""#));
    assert_eq!(count(&to_gateway, &key_of("a")), 1);
    // What nobody asked for never crossed: a secret the hub holds, and the
    // key of an account nothing used.
    assert!(!to_gateway.contains("a-secret-nobody-asked-for"));
    assert!(!to_gateway.contains(&key_of("b")));
    // The accounts as the hub sends them name their credential and hold
    // none.
    assert!(to_gateway.contains("credential-of-a") && to_gateway.contains("credential-of-b"));
    // The gateway sends back nothing it was given.
    assert!(!to_hub.contains(LIVE_TOKEN) && !to_hub.contains(&key_of("a")));
    // The thread's token crossed once, as the question whose it is. The
    // records that followed do not hold it, nor a word of what was asked
    // or answered.
    assert_eq!(count(&to_hub, &one), 1);
    assert!(to_hub.contains(r#""note":"usage""#));
    assert!(!to_hub.contains("nobody's business") && !to_gateway.contains("nobody's business"));
    // Neither end wrote anything: there is nothing here but the sockets.
    assert_eq!(names_in(&world.dir), ["hub.sock", "tap.sock"]);
    // And what each end says about itself is counters.
    let said = format!("{:?} {:?}", world.link(), world.hub_view());
    assert!(!said.contains(&one) && !said.contains(&key_of("a")));
}

/// A source of credentials at the hub that hands out one sign-in, and a
/// newer one when that is refused.
struct Renewed {
    stale: Mutex<Vec<Credential>>,
}

const OLD: &str = "the-sign-in-that-lapsed";
const NEW: &str = "the-sign-in-that-works";

impl Credentials for Renewed {
    fn current<'a>(&'a self, _: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async {
            Ok(Credential {
                secret: Secret::new(OLD),
                version: 1,
                expires_at: None,
                account_id: None,
                project: None,
            })
        })
    }

    fn refresh<'a>(
        &'a self,
        _: &'a AccountView,
        stale: &'a Credential,
    ) -> Fut<'a, Result<Credential, CredentialError>> {
        self.stale.lock().unwrap().push(stale.clone());
        let version = stale.version + 1;
        Box::pin(async move {
            Ok(Credential {
                secret: Secret::new(NEW),
                version,
                expires_at: None,
                account_id: None,
                project: None,
            })
        })
    }
}

#[test]
fn a_credential_is_renewed_over_the_link_by_its_version_and_never_sent_back() {
    // The provider refuses the old sign-in and takes the new one.
    let provider = Standin::start(|seen, _| match seen.header("x-api-key") {
        Some(NEW) => messages_stream(),
        _ => vec![Step::Whole(
            401,
            json(),
            br#"{"error":"it lapsed"}"#.to_vec(),
        )],
    });
    let source = Arc::new(Renewed {
        stale: Mutex::default(),
    });
    let credentials = source.clone();
    let signed_in = account("a", "messages", provider.addr);
    let world = Linked::build(
        "renewed",
        vec![signed_in],
        |_, _| {},
        move |hub| {
            let mut wired = hub.hub();
            wired.credentials = credentials;
            wired
        },
        true,
    );
    let one = world.thread(1);
    let asked = world.link().asked;
    run(async {
        for _ in 0..3 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
    });
    // One renewal, and it was of the credential the hub had handed out: the
    // gateway said which version was refused, and the hub knew the rest.
    let stale = source.stale.lock().unwrap().clone();
    assert_eq!(stale.len(), 1);
    assert_eq!((stale[0].secret.expose(), stale[0].version), (OLD, 1));
    // Three questions: whose the token is, the credential, the newer one.
    assert_eq!(world.link().asked, asked + 3);
    let (to_hub, to_gateway) = world.tap.as_ref().unwrap().copies();
    assert_eq!(count(&to_hub, r#""t":"credential""#), 2, "{to_hub}");
    assert_eq!(count(&to_hub, r#""stale":1"#), 1);
    // Each crossed once, towards the gateway, and neither came back.
    assert_eq!((count(&to_gateway, OLD), count(&to_gateway, NEW)), (1, 1));
    assert!(!to_hub.contains(OLD) && !to_hub.contains(NEW));
    assert!(world.hub.accounts.learnings().is_empty());
}

// ------------------------------------------- an account moved, and its key

const MOVED_KEY: &str = "the-key-of-the-new-address";

/// A provider that answers whatever key it is sent.
fn answers() -> Standin {
    Standin::start(|_, _| messages_stream())
}

/// The keys a provider was sent, in order.
fn keys_at(standin: &Standin) -> Vec<String> {
    let seen = standin.seen();
    seen.iter().map(|seen| seen.header("x-api-key").unwrap_or("none").to_owned()).collect()
}

/// Account `a` is at another address from now on, with a key of its own.
/// The gateway is not told.
fn move_a(hub: &MemoryHub, to: SocketAddr) {
    hub.secrets.put("credential-of-a", MOVED_KEY);
    hub.accounts.change("a", |row| row.address = account("a", "messages", to).address);
}

/// The gateway held the old address's key. Told of the move, it asks for
/// the new one's before anything is sent there.
#[test]
fn a_key_held_for_an_address_is_not_sent_to_the_one_its_account_moved_to() {
    let (old, new) = (answers(), answers());
    let world = Linked::start("moved", vec![account("a", "messages", old.addr)], |_, _| {});
    let one = world.thread(1);
    run(async {
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        move_a(&world.hub, new.addr);
        world.served().accounts_changed();
        let until = Instant::now() + Duration::from_secs(3);
        while new.seen().is_empty() && Instant::now() < until {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
    });
    assert_eq!(keys_at(&new), [MOVED_KEY, MOVED_KEY]);
    assert!(keys_at(&old).iter().all(|key| *key == key_of("a")), "{:?}", keys_at(&old));
}

/// A request is on its way by the accounts as they were: it asks for the
/// key after the move, and before the gateway has heard of it. The new key
/// is not sent to the old address, and the request is served at the new.
#[test]
fn a_request_under_way_as_its_account_moves_never_takes_the_new_key_to_the_old_address() {
    let (old, new) = (answers(), answers());
    let world = Linked::start("movedasking", vec![account("a", "messages", old.addr)], |_, _| {});
    let one = world.thread(1);
    move_a(&world.hub, new.addr);
    run(async {
        let reply = ask_messages(world.addr, &one, true).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    });
    assert_eq!(keys_at(&old), [""; 0]);
    assert_eq!(keys_at(&new), [MOVED_KEY]);
    assert!(world.hub.accounts.learnings().is_empty());
}

/// The old address refuses the old key as the account moves. Nothing is
/// held against the account where it is now, and the request goes there
/// with the key of that address.
#[test]
fn a_refusal_from_the_address_an_account_left_is_not_held_against_it() {
    let hub: Arc<Mutex<Option<MemoryHub>>> = Arc::default();
    let new = answers();
    let (at_old, to) = (hub.clone(), new.addr);
    let old = Standin::start(move |_, _| {
        if let Some(hub) = at_old.lock().unwrap().as_ref() {
            move_a(hub, to);
        }
        vec![Step::Whole(401, json(), br#"{"error":"no longer"}"#.to_vec())]
    });
    let world = Linked::start("movedrefused", vec![account("a", "messages", old.addr)], |_, _| {});
    *hub.lock().unwrap() = Some(world.hub.clone());
    let one = world.thread(1);
    run(async {
        let reply = ask_messages(world.addr, &one, true).await;
        assert_eq!(reply.status, 200, "{}", reply.text());
    });
    assert_eq!(keys_at(&old), [key_of("a")]);
    assert_eq!(keys_at(&new), [MOVED_KEY]);
    world.gateway.flush();
    assert!(world.hub.accounts.learnings().is_empty(), "{:?}", world.hub.accounts.learnings());
}

/// An account that went and came back at the same address, looking just as
/// it did, with a key kept anew: no request was made while it was gone, and
/// the key held from before goes all the same.
#[test]
fn what_is_held_for_an_account_that_went_goes_with_no_request_to_see_it_gone() {
    let a = answers();
    let world = Linked::start("wentandback", vec![account("a", "messages", a.addr)], |_, _| {});
    let (one, two) = (world.thread(1), world.thread(2));
    let models = |token: &str| {
        let bearer = format!("Bearer {token}");
        let addr = world.addr;
        async move { ask(addr, "GET", "/v1/models", &[("authorization", bearer.as_str())], b"").await.status }
    };
    run(async {
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(models(&two).await, 200);
        let row = world.hub.accounts.get("a").unwrap();
        world.hub.accounts.remove("a");
        world.served().accounts_changed();
        world.hub.secrets.put("credential-of-a", MOVED_KEY);
        world.hub.accounts.put(row);
        world.served().accounts_changed();
        // Told of after both: once this token is refused, both were taken.
        // It asks for the list of models, which looks at no account's key.
        world.hub.threads.end(&thread_id(2));
        world.served().thread_ended(&thread_id(2));
        let until = Instant::now() + Duration::from_secs(3);
        while models(&two).await != 401 && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
    });
    assert_eq!(keys_at(&a), [key_of("a").as_str(), MOVED_KEY]);
}

/// A hub's store whose one key is at whatever version it is set to.
struct Versioned(Mutex<u64>);

impl Versioned {
    fn now(&self) -> Result<Credential, CredentialError> {
        let version = *self.0.lock().unwrap();
        Ok(Credential {
            secret: Secret::new(format!("key-{version}")),
            version,
            expires_at: None,
            account_id: None,
            project: None,
        })
    }
}

impl Credentials for Versioned {
    fn current<'a>(&'a self, _: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async { self.now() })
    }

    fn refresh<'a>(&'a self, _: &'a AccountView, _: &'a Credential) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async { self.now() })
    }
}

/// The hub's end, asked by hand: what it handed out before is not given
/// again without asking what is kept now, and a question that names an
/// address the account is not at is refused, after the accounts as they are.
#[test]
fn the_hub_gives_a_credential_as_it_is_now_and_for_the_address_asked_about_alone() {
    let dir = room("byaddress");
    let path = dir.join("hub.sock");
    let hub = MemoryHub::default();
    let here = account("a", "messages", "127.0.0.1:1".parse().unwrap());
    hub.accounts.put(here.clone());
    let kept = Arc::new(Versioned(Mutex::new(5)));
    let mut wired = hub.hub();
    wired.credentials = kept.clone();
    let _served = HubLink::serve(&path, wired).unwrap();
    let hello = serde_json::json!({"t": "hello", "v": 1, "instance": "by-hand", "tokens": [], "bindings": []});
    let (mut lines, mut stream) = gateway_by_hand(&path, hello);
    let mut ask = |question: serde_json::Value| say(&mut stream, &question.to_string());

    // A gateway from before addresses were said is answered as it was.
    ask(serde_json::json!({"t": "credential", "id": 1, "account": "a", "stale": null}));
    let first = next_frame(&mut lines);
    assert_eq!(first["credential"]["secret"], "key-5", "{first}");
    // Version 5 was handed out, and 6 is kept since. Asked for one newer
    // than 3, the hub gives what is kept.
    *kept.0.lock().unwrap() = 6;
    ask(serde_json::json!({"t": "credential", "id": 2, "account": "a", "stale": 3, "address": here.address}));
    let newer = next_frame(&mut lines);
    assert_eq!(newer["credential"]["secret"], "key-6", "{newer}");

    hub.accounts.change("a", |row| row.address = "http://127.0.0.1:2".into());
    for (id, stale) in [(3, None), (4, Some(6))] {
        ask(serde_json::json!({"t": "credential", "id": id, "account": "a", "stale": stale, "address": here.address}));
        let accounts = next_frame(&mut lines);
        assert_eq!(accounts["t"], "accounts", "{accounts}");
        assert_eq!(accounts["accounts"][0]["address"], "http://127.0.0.1:2");
        let refused = next_frame(&mut lines);
        assert_eq!((refused["t"].as_str(), refused["id"].as_i64()), (Some("credential"), Some(id)));
        assert!(refused["credential"].is_null(), "{refused}");
        assert_eq!(refused["error"]["sign_in"], false);
        assert!(!refused.to_string().contains("127.0.0.1"), "{refused}");
    }
    // At the address it is at, it is given.
    ask(serde_json::json!({"t": "credential", "id": 5, "account": "a", "stale": null, "address": "http://127.0.0.1:2"}));
    assert_eq!(next_frame(&mut lines)["credential"]["secret"], "key-6");
}

/// A hub's store that finds account `a` moved as it gives its key: the key
/// it gives may be for either address.
struct MovesAsAsked {
    hub: MemoryHub,
    to: Mutex<Option<String>>,
}

impl MovesAsAsked {
    fn give(&self) -> Result<Credential, CredentialError> {
        if let Some(to) = self.to.lock().unwrap().take() {
            self.hub.accounts.change("a", |row| row.address = to);
        }
        Versioned(Mutex::new(7)).now()
    }
}

impl Credentials for MovesAsAsked {
    fn current<'a>(&'a self, _: &'a AccountView) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async { self.give() })
    }

    fn refresh<'a>(&'a self, _: &'a AccountView, _: &'a Credential) -> Fut<'a, Result<Credential, CredentialError>> {
        Box::pin(async { self.give() })
    }
}

/// The account was where the gateway said when it asked, and moved while
/// its key was had: no key is given, whether or not the gateway names the
/// address, and the accounts as they are go first. Asked again, it is.
#[test]
fn the_hub_gives_no_credential_for_an_account_that_moved_while_it_was_had() {
    let dir = room("movedashad");
    let path = dir.join("hub.sock");
    let hub = MemoryHub::default();
    hub.accounts.put(account("a", "messages", "127.0.0.1:1".parse().unwrap()));
    let source = Arc::new(MovesAsAsked { hub: hub.clone(), to: Mutex::default() });
    let mut wired = hub.hub();
    wired.credentials = source.clone();
    let _served = HubLink::serve(&path, wired).unwrap();
    let hello = serde_json::json!({"t": "hello", "v": 1, "instance": "by-hand", "tokens": [], "bindings": []});
    let (mut lines, mut stream) = gateway_by_hand(&path, hello);
    let cases = [(None, true), (None, false), (Some(6), true), (Some(7), true)];
    for (n, (stale, says_where)) in cases.into_iter().enumerate() {
        let id = 2 * n as i64 + 1;
        let here = hub.accounts.get("a").unwrap().address;
        let there = format!("http://127.0.0.1:{}", n + 2);
        *source.to.lock().unwrap() = Some(there.clone());
        let mut question = serde_json::json!({"t": "credential", "id": id, "account": "a", "stale": stale});
        if says_where {
            question["address"] = here.into();
        }
        say(&mut stream, &question.to_string());
        let accounts = next_frame(&mut lines);
        assert_eq!(accounts["t"], "accounts", "{question}: {accounts}");
        assert_eq!(accounts["accounts"][0]["address"], there.as_str(), "{question}");
        let refused = next_frame(&mut lines);
        assert_eq!((refused["t"].as_str(), refused["id"].as_i64()), (Some("credential"), Some(id)), "{question}");
        assert!(refused["credential"].is_null(), "{question}: {refused}");
        assert_eq!(refused["error"]["sign_in"], false, "{question}");

        say(&mut stream, &serde_json::json!({"t": "credential", "id": id + 1, "account": "a", "stale": null, "address": there}).to_string());
        let given = next_frame(&mut lines);
        assert_eq!(given["credential"]["secret"], "key-7", "{question}: {given}");
    }
}

// ------------------------------------------------------------------- frames

/// The next frame on a connection played by hand, within two seconds.
fn next_frame(lines: &mut impl BufRead) -> serde_json::Value {
    let mut line = String::new();
    lines.read_line(&mut line).expect("a frame in time");
    serde_json::from_str(&line).unwrap_or_else(|_| panic!("not a frame: {line:?}"))
}

/// Frames until one of this kind, passing over the others.
fn frame_of(lines: &mut impl BufRead, kind: &str) -> serde_json::Value {
    for _ in 0..200 {
        let frame = next_frame(lines);
        if frame["t"] == kind {
            return frame;
        }
    }
    panic!("no `{kind}` frame came");
}

fn by_hand(
    path: &Path,
) -> (
    BufReader<std::os::unix::net::UnixStream>,
    std::os::unix::net::UnixStream,
) {
    let stream = std::os::unix::net::UnixStream::connect(path).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    (BufReader::new(stream.try_clone().unwrap()), stream)
}

fn say(stream: &mut impl Write, frame: &str) {
    stream.write_all(frame.as_bytes()).unwrap();
    stream.write_all(b"\n").unwrap();
}

#[test]
fn a_hub_that_meets_a_frame_it_does_not_know_says_so_and_carries_on() {
    let dir = room("laterg");
    let path = dir.join("hub.sock");
    let hub = MemoryHub::default();
    hub.threads.start("a-token", thread_id(1), None, None);
    let served = HubLink::serve(&path, hub.hub()).unwrap();

    // A gateway of a later version, played by hand: it still speaks this
    // hub's version, and says so. Its frames have fields this hub has never
    // heard of, and some are of kinds it has not.
    let (mut lines, mut stream) = by_hand(&path);
    say(
        &mut stream,
        r#"{"t":"hello","v":9,"min_version":1,"max_version":9,"instance":"later","tokens":[],"bindings":[],"added_later":{"x":[1]}}"#,
    );
    let welcome = next_frame(&mut lines);
    assert_eq!(welcome["t"], "welcome");
    assert_eq!(welcome["v"], 1, "the highest version both speak");
    assert_eq!(welcome["acked"], 0);

    say(
        &mut stream,
        r#"{"t":"of_a_later_kind","id":7,"what":"ever"}"#,
    );
    let said = next_frame(&mut lines);
    assert_eq!(said["t"], "not_known");
    assert_eq!(said["kind"], "of_a_later_kind");
    assert_eq!(said["id"], 7);

    // It carries on: a question with a field added later is answered.
    say(
        &mut stream,
        r#"{"t":"whose","id":8,"token":"a-token","hint":"added later"}"#,
    );
    let told = next_frame(&mut lines);
    assert_eq!(told["t"], "told");
    assert_eq!(told["id"], 8);
    assert_eq!(told["told"]["whose"]["is"], "thread");

    // A note of a kind it does not know: said so, and taken as read, so
    // that the notes after it are not held up.
    say(
        &mut stream,
        r#"{"t":"note","seq":1,"note":{"note":"of_a_later_kind","n":1}}"#,
    );
    say(
        &mut stream,
        r#"{"t":"note","seq":2,"note":{"note":"lost","count":3,"more":true}}"#,
    );
    let mut not_known = None;
    for _ in 0..10 {
        let frame = next_frame(&mut lines);
        if frame["t"] == "not_known" {
            not_known = Some(frame);
        } else if frame["t"] == "ack" && frame["seq"] == 2 {
            break;
        }
    }
    let not_known = not_known.expect("it said the note was of a kind not known");
    assert_eq!(not_known["kind"], "note");
    assert_eq!(not_known["id"], 1);
    assert_eq!(*hub.usage.lost.lock().unwrap(), 3);

    // Something that is no frame at all: the same, and nothing of it is
    // said back.
    say(&mut stream, "this is not a frame, and holds a-secret-value");
    let said = next_frame(&mut lines);
    assert_eq!(said["t"], "not_known");
    assert!(!said.to_string().contains("a-secret-value"));
    say(&mut stream, r#"{"t":"ping","id":4}"#);
    assert_eq!(frame_of(&mut lines, "pong")["id"], 4);

    let view = served.view();
    assert!(view.connected);
    assert_eq!((view.not_known, view.notes), (3, 2));
}

#[test]
fn a_gateway_that_meets_a_frame_it_does_not_know_says_so_and_carries_on() {
    let dir = room("laterh");
    let path = dir.join("hub.sock");
    // A hub of a later version, played by hand.
    let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
    let mut row =
        serde_json::to_value(account("a", "messages", "127.0.0.1:9".parse().unwrap())).unwrap();
    row["added_later"] = serde_json::json!({ "anything": [1, 2] });
    let hub = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap());
        let mut stream = stream;
        let hello = next_frame(&mut lines);
        assert_eq!(hello["t"], "hello");
        assert_eq!((hello["min_version"].as_u64(), hello["max_version"].as_u64()), (Some(1), Some(1)), "{hello}");
        say(
            &mut stream,
            // A later hub picks from the gateway's range: its own version.
            r#"{"t":"welcome","v":1,"features":["arriving","later"],"accounts":[],"tokens":[],"acked":0,"added_later":true}"#,
        );
        say(&mut stream, r#"{"t":"of_a_later_kind","id":3,"x":1}"#);
        let said = frame_of(&mut lines, "not_known");
        // It carries on, and takes what comes after: the accounts, whose
        // rows have a field it does not know.
        let accounts = serde_json::json!({ "t": "accounts", "accounts": [row], "more": 1 });
        say(&mut stream, &accounts.to_string());
        say(&mut stream, r#"{"t":"ping","id":11,"extra":"field"}"#);
        assert_eq!(frame_of(&mut lines, "pong")["id"], 11);
        // The connection is kept open for whoever started this.
        (said, stream)
    });
    let link = match GatewayLink::connect(LinkSettings {
        path,
        ..LinkSettings::default()
    }) {
        Ok(link) => link,
        Err(why) => panic!("{why}"),
    };
    let (said, _kept) = hub.join().unwrap();
    assert_eq!(said["kind"], "of_a_later_kind");
    assert_eq!(said["id"], 3);
    let view = link.view();
    assert!(view.up);
    assert_eq!(view.not_known, 1);
    let accounts = run(async { link.hub().accounts.copy().await });
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].name, "a");
}

// ------------------------------------------------------------ slow or stuck

#[test]
fn a_hub_that_has_stopped_answering_does_not_stop_the_gateway() {
    let a = Standin::start(|_, _| messages_stream());
    let parts: Arc<Mutex<Option<Stuck>>> = Arc::default();
    let its = parts.clone();
    let world = Linked::build(
        "stuck",
        vec![account("a", "messages", a.addr)],
        |config, link| {
            config.batch = 1;
            link.ask_ms = 300;
        },
        move |hub| {
            let threads = Asked::over(hub);
            let usage = Arc::new(Stalling {
                inner: hub.usage.clone(),
                stuck: AtomicBool::new(false),
            });
            *its.lock().unwrap() = Some((threads.clone(), usage.clone()));
            let mut wired = hub.hub();
            wired.threads = threads;
            wired.usage = usage;
            wired
        },
        false,
    );
    let (asked, usage) = parts.lock().unwrap().clone().unwrap();
    let (one, two) = (world.thread(1), world.thread(2));
    run(async {
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        assert_eq!(world.records(1).len(), 1);

        // The hub is stuck: it answers no question and takes no record.
        // Its connection stays open.
        asked.stuck.store(true, Ordering::SeqCst);
        usage.stuck.store(true, Ordering::SeqCst);

        // A thread the gateway knows is served as before.
        for _ in 0..5 {
            assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        }
        // A token it has never seen waits for the hub, and the wait has an
        // end: 300 ms here, and then "try again".
        let began = Instant::now();
        hub_away(&ask_messages(world.addr, &two, true).await);
        let took = began.elapsed();
        assert!(
            took >= Duration::from_millis(280) && took < Duration::from_millis(1_500),
            "{took:?}"
        );
        // Nothing was held up behind it.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);

        // The records wait in the gateway: the hub has taken none since.
        // (One is in the hub's hands, stuck there with it.)
        assert!(within(3_000, || world.link().held == 7).await);
        assert_eq!(world.link().dropped, 0);
        assert_eq!(world.hub.usage.records().len(), 1);

        // The hub moves again. It takes what waited, each once, and
        // answers what it is asked.
        asked.stuck.store(false, Ordering::SeqCst);
        usage.stuck.store(false, Ordering::SeqCst);
        assert_eq!(world.records(8).len(), 8);
        assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
    });
    assert_eq!(world.records(9).len(), 9);
    let view = world.link();
    assert_eq!((view.held, view.dropped), (0, 0));
    // The link itself was never lost: a stuck answer is not a lost hub.
    assert_eq!(view.welcomed, 1);
}

#[test]
fn a_link_that_goes_silent_is_given_up_on_and_made_again() {
    let a = Standin::start(|_, _| messages_stream());
    let world = Linked::build(
        "silent",
        vec![account("a", "messages", a.addr)],
        |_, link| link.ask_ms = 300,
        |hub| hub.hub(),
        true,
    );
    let (one, two) = (world.thread(1), world.thread(2));
    let tap = world.tap.as_ref().unwrap();
    run(async {
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);

        // The link goes silent: both connections stay open, and nothing
        // passes. The gateway asks whether the hub is there, hears
        // nothing for 400 ms, and takes the link to be down.
        tap.freeze(true);
        let began = Instant::now();
        assert!(within(3_000, || !world.link().up).await);
        assert!(
            began.elapsed() >= Duration::from_millis(300),
            "{:?}",
            began.elapsed()
        );

        // Meanwhile it serves what it knows, and says "try again" at once
        // for what it does not.
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);
        let began = Instant::now();
        hub_away(&ask_messages(world.addr, &two, true).await);
        assert!(
            began.elapsed() < Duration::from_millis(250),
            "{:?}",
            began.elapsed()
        );
        // It goes on trying to make the link, and each try has an end.
        tokio::time::sleep(Duration::from_millis(900)).await;
        assert!(!world.link().up);
        assert_eq!(ask_messages(world.addr, &one, true).await.status, 200);

        // The link passes again, and is made again.
        tap.freeze(false);
        assert!(within(8_000, || world.link().up).await);
        assert!(world.link().welcomed >= 2);
        assert_eq!(ask_messages(world.addr, &two, true).await.status, 200);
    });
    assert_eq!(world.records(5).len(), 5);
    assert_eq!(world.link().dropped, 0);
}

#[test]
fn a_gateway_that_has_stopped_reading_does_not_hold_up_the_hub() {
    let dir = room("deaf");
    let path = dir.join("hub.sock");
    let hub = MemoryHub::default();
    for n in 0..8 {
        let name = format!("account-{n}");
        hub.accounts
            .put(account(&name, "messages", "127.0.0.1:9".parse().unwrap()));
    }
    let served = HubLink::serve(&path, hub.hub()).unwrap();

    // A gateway that says hello, takes its welcome, and reads no more.
    let (mut lines, mut stream) = by_hand(&path);
    say(&mut stream, r#"{"t":"hello","v":1,"instance":"deaf"}"#);
    assert_eq!(next_frame(&mut lines)["t"], "welcome");
    assert!(served.view().connected);

    // The hub tells it things, far more than it will ever read. Telling
    // never waits: each call comes back at once.
    let began = Instant::now();
    let mut longest = Duration::ZERO;
    for _ in 0..4_000 {
        let call = Instant::now();
        served.accounts_changed();
        served.thread_ended(&thread_id(1));
        longest = longest.max(call.elapsed());
    }
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "{:?}",
        began.elapsed()
    );
    assert!(longest < Duration::from_millis(250), "{longest:?}");
    // When more waited for it than the hub will hold, it was cut off.
    let view = served.view();
    assert_eq!(view.cut, 1);
    assert!(!view.connected);

    // And the hub goes on: the next gateway is welcomed.
    let (mut lines, mut stream) = by_hand(&path);
    say(&mut stream, r#"{"t":"hello","v":1,"instance":"another"}"#);
    let welcome = next_frame(&mut lines);
    assert_eq!(welcome["t"], "welcome");
    assert_eq!(welcome["accounts"].as_array().unwrap().len(), 8);
    assert!(served.view().connected);
    assert_eq!(served.view().connections, 2);
}

#[test]
fn the_gateway_does_not_start_without_the_hubs_welcome_and_the_wait_has_an_end() {
    let dir = room("start");
    let settings = |path: PathBuf| LinkSettings {
        path,
        ask_ms: 200,
        start_ms: 400,
        ..LinkSettings::default()
    };
    let refused = |settings: LinkSettings| {
        let began = Instant::now();
        let why = match GatewayLink::connect(settings) {
            Ok(_) => panic!("it started"),
            Err(why) => why,
        };
        (why, began.elapsed())
    };

    // Nothing listens there.
    let (why, took) = refused(settings(dir.join("nobody.sock")));
    assert!(why.contains("did not welcome the gateway"), "{why}");
    assert!(
        why.contains("nobody.sock") && why.contains("400 ms"),
        "{why}"
    );
    assert!(
        took >= Duration::from_millis(380) && took < Duration::from_millis(2_000),
        "{took:?}"
    );

    // Something listens, takes the connection, and says nothing.
    let mute = dir.join("mute.sock");
    let listener = std::os::unix::net::UnixListener::bind(&mute).unwrap();
    let (why, took) = refused(settings(mute));
    assert!(why.contains("did not welcome the gateway"), "{why}");
    assert!(took < Duration::from_millis(2_000), "{took:?}");
    drop(listener);

    // No path at all, and waits out of order.
    let (why, _) = refused(LinkSettings::default());
    assert!(why.contains("no path"), "{why}");
    let (why, _) = refused(LinkSettings {
        silent_ms: 100,
        ping_ms: 100,
        ..settings(dir.join("nobody.sock"))
    });
    assert!(why.contains("out of order"), "{why}");
}

// ----------------------------------------------------------------- the file

#[test]
fn the_file_names_a_link_or_accounts_and_threads_and_never_both() {
    use pill_gateway::standalone::Setup;
    let dir = room("file");
    let read = |file: serde_json::Value| {
        let path = dir.join("setup.json");
        std::fs::write(&path, file.to_string()).unwrap();
        Setup::read(&path)
    };
    let gateway = serde_json::json!({ "listen": ["127.0.0.1:0"] });

    // Started by a hub: a link, and nothing of its own.
    let linked = read(serde_json::json!({
        "gateway": gateway,
        "link": { "path": "/somewhere/hub.sock", "queue": 100 },
    }))
    .unwrap();
    let link = linked.link.expect("it has a link");
    assert_eq!(link.path, Path::new("/somewhere/hub.sock"));
    assert_eq!((link.queue, link.ask_ms), (100, 2_000));
    assert!(linked.accounts.is_empty() && linked.threads.is_empty());
    assert!(linked.state.is_none() && linked.usage.is_none());

    // With a link, the file may not also say where accounts, threads,
    // bindings or records come from: there would be two answers.
    for (name, value) in [
        ("accounts", serde_json::json!([])),
        ("threads", serde_json::json!([])),
        ("state", serde_json::json!("state.json")),
        ("usage", serde_json::json!("usage.ndjson")),
    ] {
        let mut file = serde_json::json!({ "gateway": gateway, "link": { "path": "x" } });
        file[name] = value;
        let why = read(file).unwrap_err();
        assert!(why.contains("with a link, the hub supplies"), "{why}");
    }
    // A setting of the link that is not one is refused, as everywhere.
    let why = read(serde_json::json!({
        "gateway": gateway,
        "link": { "path": "x", "no_such_setting": 1 },
    }))
    .unwrap_err();
    assert!(why.contains("no_such_setting"), "{why}");

    // Alone, it is as it was: accounts and threads must be there.
    let alone = read(serde_json::json!({ "gateway": gateway, "accounts": [], "threads": [] }));
    assert!(alone.unwrap().link.is_none());
    let why = read(serde_json::json!({ "gateway": gateway, "threads": [] })).unwrap_err();
    assert!(why.contains("missing field `accounts`"), "{why}");
    let why = read(serde_json::json!({ "gateway": gateway, "accounts": [] })).unwrap_err();
    assert!(why.contains("missing field `threads`"), "{why}");
}

// --------------------------------------------------------------- the socket

#[test]
fn the_socket_is_its_owners_alone_and_a_hub_takes_away_only_its_own() {
    let dir = room("socket");
    let path = dir.join("hub.sock");
    // A file left there by a run that was killed is no obstacle.
    std::fs::write(&path, b"left behind").unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = HubLink::serve(&path, MemoryHub::default().hub()).unwrap();
    let made = std::fs::metadata(&path).unwrap();
    assert!(made.file_type().is_socket());
    assert_eq!(made.permissions().mode() & 0o777, 0o600);
    // Nor may anyone else enter its folder.
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    // It was never there under its name with any other mode: it is made
    // under another name, and nothing of that is left.
    assert_eq!(names_in(&dir), ["hub.sock"]);

    // A hub started again while the old one is still ending takes the
    // name. The old one, ending, leaves the new one's socket alone.
    let second = HubLink::serve(&path, MemoryHub::default().hub()).unwrap();
    first.stop();
    assert!(path.exists());
    let link = match GatewayLink::connect(quick(&path)) {
        Ok(link) => link,
        Err(why) => panic!("{why}"),
    };
    assert!(link.view().up);
    assert_eq!(second.view().connections, 1);
    link.stop();
    second.stop();
    assert!(!path.exists());
}

// -------------------------------------------------- one thread, two halves

#[test]
fn many_threads_first_requests_at_once_cost_one_question_each() {
    let a = Standin::start(|_, _| messages_stream());
    let b = Standin::start(|_, _| messages_stream());
    let world = Linked::start(
        "many",
        vec![
            account("a", "messages", a.addr),
            account("b", "messages", b.addr),
        ],
        |config, _| config.workers = 2,
    );
    let tokens: Vec<String> = (1..=40).map(|n| world.thread(n)).collect();
    let asked = world.link().asked;
    let addr = world.addr;
    let statuses = run(async {
        let asks: Vec<_> = tokens
            .iter()
            .map(|token| {
                let token = token.clone();
                tokio::spawn(async move {
                    let first = ask_messages(addr, &token, true).await.status;
                    let second = ask_messages(addr, &token, true).await.status;
                    (first, second)
                })
            })
            .collect();
        let mut statuses = Vec::new();
        for ask in asks {
            statuses.push(ask.await.unwrap());
        }
        statuses
    });
    assert_eq!(statuses, vec![(200, 200); 40]);
    // Forty tokens, forty questions; and one for each account's credential.
    assert_eq!(world.link().asked, asked + 42);
    assert_eq!(world.records(80).len(), 80);
    // Every thread was bound once, and stayed: the hub and the gateway
    // hold the same.
    let bindings = world.hub.accounts.bindings();
    assert_eq!(bindings.len(), 40, "{bindings:?}");
    let held: HashMap<_, _> = world.hub.accounts.bound_now();
    assert_eq!(held.len(), 40);
    assert_eq!(a.seen().len() + b.seen().len(), 80);
    // Both accounts took threads: the count the gateway keeps as it binds
    // was not behind.
    let on_a = held.values().filter(|account| *account == "a").count();
    assert!(
        (1..=39).contains(&on_a),
        "{on_a} of 40 threads on one account"
    );
}

// ----------------------------------------------------------- where it listens

/// A loopback address another program holds, and what holds it.
fn held_loopback() -> (SocketAddr, std::net::TcpListener) {
    let holder = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    (holder.local_addr().unwrap(), holder)
}

/// Waits for the hub's end to have heard where the gateway listens (not
/// only that it will say).
fn heard(served: &HubLink) -> pill_gateway::link::BoundListeners {
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        if let Some(bound) = served.listeners().filter(|bound| !bound.addrs.is_empty()) {
            return bound;
        }
        assert!(Instant::now() < until, "the hub never heard where the gateway listens");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_gateway_tells_the_hub_where_it_listens_and_tells_a_hub_that_came_back_again() {
    let (taken, _holder) = held_loopback();
    let mut world = Linked::start("listening", Vec::new(), |config, _| {
        config.listen_optional = vec![taken];
    });
    let bound = heard(world.served());
    assert_eq!(bound.addrs, vec![world.addr]);
    assert_eq!(bound.failed_optional.len(), 1, "{bound:?}");
    assert_eq!(bound.failed_optional[0].addr, taken);
    assert_eq!(world.gateway.failed_optional(), bound.failed_optional.as_slice());
    let view = world.hub_view();
    assert_eq!(view.listeners.as_ref(), Some(&bound));
    assert_eq!(view.not_known, 0, "the hub knows the frame");
    // Whoever is told later is told at once what was heard.
    let told: Arc<Mutex<Vec<pill_gateway::link::BoundListeners>>> = Arc::default();
    let into = told.clone();
    world
        .served()
        .on_listeners(move |bound| into.lock().unwrap().push(bound));
    assert_eq!(*told.lock().unwrap(), vec![bound.clone()]);

    // A hub that started again knows nothing of it, and is told once the
    // gateway is back on the link: an adopted gateway that could not have
    // its loopback listener is never taken to have it.
    world.hub_goes_away();
    world.hub_comes_back();
    let told_again: Arc<Mutex<Vec<pill_gateway::link::BoundListeners>>> = Arc::default();
    let into = told_again.clone();
    world
        .served()
        .on_listeners(move |bound| into.lock().unwrap().push(bound));
    assert_eq!(heard(world.served()), bound);
    let until = Instant::now() + Duration::from_secs(8);
    while !told_again.lock().unwrap().contains(&bound) {
        assert!(Instant::now() < until, "the hub that came back was never told: {:?}", told_again.lock().unwrap());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(world.hub_view().not_known, 0);
}

/// A hub played by hand that welcomes the gateway with `features` and
/// gives every frame it hears for `listen_for`, answering pings.
fn hub_by_hand(
    path: &Path,
    features: &'static str,
    listen_for: Duration,
) -> std::thread::JoinHandle<(serde_json::Value, Vec<serde_json::Value>)> {
    let listener = std::os::unix::net::UnixListener::bind(path).unwrap();
    listener.set_nonblocking(true).unwrap();
    std::thread::spawn(move || {
        // A gateway that never comes fails the test, never holds it.
        let by = Instant::now() + Duration::from_secs(10);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < by, "no gateway connected");
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(err) => panic!("{err}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap());
        let mut stream = stream;
        let mut line = String::new();
        let until = Instant::now() + Duration::from_secs(3);
        while line.is_empty() {
            assert!(Instant::now() < until, "no hello");
            let _ = lines.read_line(&mut line);
        }
        let hello: serde_json::Value = serde_json::from_str(&line).unwrap();
        say(
            &mut stream,
            &format!(r#"{{"t":"welcome","v":1,"features":{features},"accounts":[],"tokens":[],"acked":0}}"#),
        );
        let mut frames = Vec::new();
        let until = Instant::now() + listen_for;
        let mut line = String::new();
        while Instant::now() < until {
            match lines.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) if line.ends_with('\n') => {
                    let frame: serde_json::Value = serde_json::from_str(&line).unwrap();
                    if frame["t"] == "ping" {
                        say(&mut stream, &format!(r#"{{"t":"pong","id":{}}}"#, frame["id"]));
                    }
                    frames.push(frame);
                    line.clear();
                }
                _ => {}
            }
        }
        (hello, frames)
    })
}

#[test]
fn where_the_gateway_listens_is_sent_only_to_a_hub_that_says_it_knows_the_frame() {
    let (taken, _holder) = held_loopback();
    for (features, knows) in [
        (r#"["arriving","closed","drain"]"#, false),
        (r#"["arriving","closed","drain","listening"]"#, true),
    ] {
        let dir = room(if knows { "lsnnew" } else { "lsnold" });
        let path = dir.join("hub.sock");
        let hub = hub_by_hand(&path, features, Duration::from_millis(1_500));
        let link = match GatewayLink::connect(quick(&path)) {
            Ok(link) => link,
            Err(why) => panic!("{why}"),
        };
        let gateway = Gateway::start_linked(
            Config {
                listen: vec!["127.0.0.1:0".parse().unwrap()],
                listen_optional: vec![taken],
                workers: 1,
                ..Config::default()
            },
            link,
        )
        .unwrap();
        let (hello, frames) = hub.join().unwrap();
        assert!(
            hello["features"].as_array().unwrap().iter().any(|f| f == "listening"),
            "{hello}"
        );
        let said: Vec<&serde_json::Value> =
            frames.iter().filter(|f| f["t"] == "listening").collect();
        if knows {
            assert!(!said.is_empty(), "{frames:?}");
            let own = gateway.addrs()[0].to_string();
            assert_eq!(said[0]["addrs"], serde_json::json!([own]), "{}", said[0]);
            assert_eq!(said[0]["failed_optional"][0]["addr"], taken.to_string(), "{}", said[0]);
        } else {
            assert!(said.is_empty(), "a hub from before was sent {said:?}");
            assert!(frames.iter().all(|f| f["t"] != "not_known"), "{frames:?}");
        }
        drop(gateway);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Its connection ends (here: the link falls silent, and the gateway gives
/// it up and dials again): the hub takes the gateway to listen nowhere, so
/// nothing is sent to a port it may no longer hold, until the gateway, back
/// on the link, says where it listens again.
#[test]
fn a_gateway_that_tells_is_taken_to_listen_nowhere_while_its_link_is_down_and_heard_again_once_back() {
    let world = Linked::build("lsndown", Vec::new(), |_, link| link.ask_ms = 300, |hub| hub.hub(), true);
    let bound = heard(world.served());
    assert_eq!(bound.addrs, vec![world.addr]);
    let told: Arc<Mutex<Vec<pill_gateway::link::BoundListeners>>> = Arc::default();
    let into = told.clone();
    world.served().on_listeners(move |bound| into.lock().unwrap().push(bound));
    assert_eq!(*told.lock().unwrap(), vec![bound.clone()]);

    let tap = world.tap.as_ref().unwrap();
    run(async {
        tap.freeze(true);
        // The gateway gives the silent link up and dials again; the hub
        // takes the new connection in the old one's place.
        assert!(within(5_000, || world.hub_view().connections >= 2).await);
        assert!(
            within(5_000, || world.served().listeners() == Some(Default::default())).await,
            "{:?}",
            world.served().listeners()
        );
        assert_eq!(told.lock().unwrap().last(), Some(&Default::default()), "told it listens nowhere");
        // Back on the link: the same gateway says it again at once.
        tap.freeze(false);
        assert!(within(8_000, || world.served().listeners().as_ref() == Some(&bound)).await);
    });
    assert_eq!(told.lock().unwrap().last(), Some(&bound));
}

/// As it stops, the gateway says it listens nowhere, and lets go of its
/// port only once the hub has heard: at no moment could another program
/// take the port while the hub still sends requests there. So it is though
/// the hub is behind with its records, which the gateway waits for longer.
#[test]
fn a_gateway_that_stops_keeps_its_port_until_the_hub_has_heard_it_listens_nowhere() {
    let a = Standin::start(|_, _| messages_whole());
    let stalling: Arc<Mutex<Option<Arc<Stalling>>>> = Arc::default();
    let its = stalling.clone();
    let world = Linked::build(
        "lsnstop",
        vec![account("a", "messages", a.addr)],
        |config, _| config.batch = 1,
        move |hub| {
            let usage = Arc::new(Stalling { inner: hub.usage.clone(), stuck: AtomicBool::new(true) });
            *its.lock().unwrap() = Some(usage.clone());
            let mut wired = hub.hub();
            wired.usage = usage;
            wired
        },
        false,
    );
    let stalling = stalling.lock().unwrap().clone().unwrap();
    assert_eq!(heard(world.served()).addrs, vec![world.addr]);
    // A record the hub does not take.
    let one = world.thread(1);
    run(async {
        assert_eq!(ask_messages(world.addr, &one, false).await.status, 200);
        assert!(within(5_000, || world.link().held > 0).await);
    });

    let addr = world.addr;
    // For each time the hub hears that the gateway listens nowhere: whether
    // its port is still its own at that moment.
    let nowhere: Arc<Mutex<Vec<bool>>> = Arc::default();
    let into = nowhere.clone();
    world.served().on_listeners(move |bound| {
        if bound.addrs.is_empty() {
            into.lock().unwrap().push(std::net::TcpListener::bind(addr).is_err());
        }
    });
    let Linked { gateway, served, .. } = world;
    let stopping = std::thread::spawn(move || gateway.stop());
    let until = Instant::now() + Duration::from_secs(3);
    while nowhere.lock().unwrap().is_empty() {
        assert!(Instant::now() < until, "the hub never heard it");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!stopping.is_finished(), "it waits for the hub to take its records");
    assert_eq!(*nowhere.lock().unwrap(), [true], "its port was free before the hub heard");
    stalling.stuck.store(false, Ordering::SeqCst);
    stopping.join().unwrap();
    assert!(!nowhere.lock().unwrap().is_empty() && nowhere.lock().unwrap()[0]);
    served.expect("the hub is there").stop();
}

/// A hub that answers nothing holds a stop up for a moment only.
#[test]
fn a_gateway_whose_hub_says_nothing_stops_all_the_same() {
    let world = Linked::build("lsnmute", Vec::new(), |_, _| {}, |hub| hub.hub(), true);
    heard(world.served());
    world.tap.as_ref().unwrap().freeze(true);
    let Linked { gateway, served, tap, .. } = world;
    let began = Instant::now();
    gateway.stop();
    assert!(began.elapsed() < Duration::from_secs(5), "{:?}", began.elapsed());
    drop(tap);
    served.expect("the hub is there").stop();
}

/// A gateway played by hand on the hub's socket: what the hub says, and a
/// way to say things to it.
fn gateway_by_hand(path: &Path, hello: serde_json::Value) -> (BufReader<std::os::unix::net::UnixStream>, std::os::unix::net::UnixStream) {
    let (mut lines, mut stream) = by_hand(path);
    say(&mut stream, &hello.to_string());
    frame_of(&mut lines, "welcome");
    (lines, stream)
}

/// Only the connection that is the gateway's now speaks for where it
/// listens: one another connection has taken the place of is not heard.
#[test]
fn where_a_connection_that_was_replaced_says_it_listens_is_not_heard() {
    let dir = room("lsnold2");
    let path = dir.join("hub.sock");
    let served = HubLink::serve(&path, MemoryHub::default().hub()).unwrap();
    let hello = serde_json::json!({ "t": "hello", "v": 1, "features": ["listening"], "instance": "g-1" });
    let (_old_lines, mut old) = gateway_by_hand(&path, hello.clone());
    assert_eq!(served.listeners(), Some(Default::default()), "said hello, not yet where it listens");
    let (_new_lines, mut new) = gateway_by_hand(&path, hello);
    // The replaced connection says it listens somewhere: not heard.
    let _ = old.write_all(b"{\"t\":\"listening\",\"addrs\":[\"127.0.0.1:1\"],\"failed_optional\":[]}\n");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(served.listeners(), Some(Default::default()), "{:?}", served.listeners());
    // The connection that is the gateway's now is.
    say(&mut new, r#"{"t":"listening","addrs":["127.0.0.1:2"],"failed_optional":[]}"#);
    let until = Instant::now() + Duration::from_secs(5);
    while served.listeners().is_none_or(|bound| bound.addrs.is_empty()) {
        assert!(Instant::now() < until, "never heard");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(served.listeners().unwrap().addrs, vec!["127.0.0.1:2".parse::<SocketAddr>().unwrap()]);
    served.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A gateway from before it said where it listens (its hello does not say
/// `listening`) is left as it was: nothing is known or told of where it
/// listens, when it connects or when it goes.
#[test]
fn a_gateway_that_does_not_tell_where_it_listens_is_left_alone_when_it_comes_and_goes() {
    let dir = room("lsnlegacy");
    let path = dir.join("hub.sock");
    let served = HubLink::serve(&path, MemoryHub::default().hub()).unwrap();
    let told = Arc::new(AtomicUsize::new(0));
    let count = told.clone();
    served.on_listeners(move |_| {
        count.fetch_add(1, Ordering::SeqCst);
    });
    let (lines, stream) = gateway_by_hand(&path, serde_json::json!({ "t": "hello", "v": 1, "features": ["arriving", "closed", "drain"], "instance": "old-1" }));
    assert!(served.view().connected);
    assert_eq!(served.listeners(), None);
    drop((lines, stream));
    let until = Instant::now() + Duration::from_secs(5);
    while served.view().connected {
        assert!(Instant::now() < until, "the hub never saw it go");
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(served.listeners(), None);
    assert_eq!(told.load(Ordering::SeqCst), 0, "told of a gateway that never tells");
    served.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
