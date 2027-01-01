//! A store that is held (a slow commit, a checkpoint of its log), and what
//! waits for it meanwhile: for the tests that it holds up nothing else on the
//! runtime. Each of those runs on a runtime of one worker, and looks on from
//! its own thread: were a wait for the store on that worker, no timer would
//! fire until the store is let go.

use std::backtrace::Backtrace;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, TryLockError};
use std::time::{Duration, Instant};

use crate::node::Node;

/// Who waits for a store's `db` now.
#[derive(Default)]
pub(crate) struct Waiting {
    waiters: Mutex<Vec<(std::thread::ThreadId, Arc<Backtrace>)>>,
    /// The look waited for by [`next_at`].
    next: Mutex<Option<(&'static str, mpsc::Sender<Ask>)>>,
}

impl Waiting {
    fn waiters(&self) -> std::sync::MutexGuard<'_, Vec<(std::thread::ThreadId, Arc<Backtrace>)>> {
        self.waiters.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `db` is about to be locked on this thread: a step of [`steps`] or the
    /// look [`next_at`] waits for, where it is one, and told of for as long
    /// as what this returns is kept, where another holds `db`.
    pub(crate) fn asked<T>(&self, db: &Mutex<T>) -> Option<Waits<'_>> {
        let _ = ASKS.try_with(Ask::made);
        let next = {
            let mut next = self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            next.take_if(|(at, _)| named(&Backtrace::force_capture()).starts_with(*at))
        };
        if let Some((_, asks)) = next {
            Ask::made(&asks);
        }
        if !matches!(db.try_lock(), Err(TryLockError::WouldBlock)) {
            return None;
        }
        let thread = std::thread::current().id();
        self.waiters().push((thread, Arc::new(Backtrace::force_capture())));
        Some(Waits { waiting: self, thread })
    }

    fn has(&self, thread: std::thread::ThreadId) -> bool {
        self.waiters().iter().any(|(waits, _)| *waits == thread)
    }

    /// Where each that waits asked from ([`named`]).
    pub(crate) fn from(&self) -> Vec<String> {
        // Named with none held up: reading the names takes a while.
        let traces: Vec<Arc<Backtrace>> = self.waiters().iter().map(|(_, from)| from.clone()).collect();
        traces.iter().map(|from| named(from)).collect()
    }
}

/// One wait for `db`, over as this is dropped.
pub(crate) struct Waits<'a> {
    waiting: &'a Waiting,
    thread: std::thread::ThreadId,
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.waiting.waiters().retain(|(waits, _)| *waits != self.thread);
    }
}

/// The node's functions a look at the store came through, the store's own
/// that was asked first: `store::Store::thread < drive::watch_run < …`.
fn named(from: &Backtrace) -> String {
    let text = from.to_string();
    let mut names: Vec<String> = Vec::new();
    for line in text.lines() {
        let Some(name) = own_function(line) else { continue };
        // How a wait is kept off the runtime is no part of where it came from.
        let passed = name.starts_with("held_store::") || name == "vm::driver::aside" || name == "store::Store::db";
        if !passed && names.last() != Some(&name) {
            names.push(name);
        }
    }
    let inner = names.iter().take_while(|name| name.starts_with("store::")).count().saturating_sub(1);
    names[inner..].join(" < ")
}

/// The node's function a line of a backtrace names, its closures counted as
/// itself: `store::Store::thread` of `12: <pill_node::store::Store>::thread`,
/// or of `12: pill_node::store::Store::thread`, as older compilers name it.
/// None for another crate's, whatever of the node's it is generic over.
fn own_function(line: &str) -> Option<String> {
    let (number, name) = line.trim_start().split_once(": ")?;
    number.parse::<usize>().ok()?;
    let name = match name.trim_start().strip_prefix('<') {
        // `<pill_node::store::Store>::thread`, or `<… as Trait>::thread`.
        Some(of) => {
            let (of, rest) = of.strip_prefix("pill_node::")?.split_once('>')?;
            format!("{}{rest}", of.split(" as ").next().unwrap_or(of))
        }
        None => name.trim_start().strip_prefix("pill_node::")?.to_owned(),
    };
    let end = ["::{closure", "::{{closure", "::<"].iter().filter_map(|from| name.find(from)).min().unwrap_or(name.len());
    Some(name[..end].trim_end().to_owned())
}

#[test]
fn a_look_is_named_by_the_nodes_own_functions() {
    for (line, name) in [
        ("  12: <pill_node::store::Store>::thread", Some("store::Store::thread")),
        ("  12: pill_node::store::Store::thread", Some("store::Store::thread")),
        ("   3: pill_node::drive::reopen_in::{closure#0}", Some("drive::reopen_in")),
        ("   3: pill_node::drive::reopen_in::{{closure}}", Some("drive::reopen_in")),
        ("   3: pill_node::vm::driver::aside::<(), pill_node::drive::turn_of::{closure#0}>", Some("vm::driver::aside")),
        ("   4: <pill_node::drive::Start as core::ops::drop::Drop>::drop", Some("drive::Start::drop")),
        ("   5: <tokio::task::Task<pill_node::drive::reopen_in::{closure#0}>>::poll", None),
        ("             at /workspace/pill/crates/node/src/store.rs:12:5", None),
    ] {
        assert_eq!(own_function(line).as_deref(), name, "{line}");
    }
}

tokio::task_local! {
    static ASKS: mpsc::Sender<Ask>;
}

/// One lock of `db`, told of before it is taken and made once `go` is told.
struct Ask {
    thread: std::thread::ThreadId,
    from: Backtrace,
    go: mpsc::Sender<()>,
}

impl Ask {
    /// Told to `asks` from the thread that asks, which waits for its go.
    fn made(asks: &mpsc::Sender<Self>) {
        let (go, wait) = mpsc::channel();
        if asks.send(Self { thread: std::thread::current().id(), from: Backtrace::force_capture(), go }).is_ok() {
            let _ = wait.recv();
        }
    }

    /// The store held, and this look waiting for it.
    fn held(&self, node: &Arc<Node>) -> mpsc::Sender<()> {
        let held = hold_store(node);
        self.go.send(()).unwrap();
        until("it waits for the store", || node.store().waiting.has(self.thread));
        held
    }
}

/// The next look at the store that comes from `at`, as [`named`] begins it,
/// whoever takes it: [`NextLook::held`] then holds the store as it comes.
pub(crate) fn next_at(node: &Arc<Node>, at: &'static str) -> NextLook {
    let (asks, asked) = mpsc::channel();
    *node.store().waiting.next.lock().unwrap() = Some((at, asks));
    NextLook { at, asked }
}

pub(crate) struct NextLook {
    at: &'static str,
    asked: mpsc::Receiver<Ask>,
}

impl NextLook {
    /// Waits for the look, and has it wait for the store until what is
    /// returned is let go.
    pub(crate) fn held(self, node: &Arc<Node>) -> HeldLook {
        let ask = self.asked.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("the store was never asked at {}", self.at));
        HeldLook { _held: ask.held(node), node: node.clone(), thread: ask.thread }
    }
}

/// A look that waits for the store, held for as long as this is kept.
pub(crate) struct HeldLook {
    _held: mpsc::Sender<()>,
    node: Arc<Node>,
    thread: std::thread::ThreadId,
}

impl HeldLook {
    /// Whether the look waits for the store still.
    pub(crate) fn waits(&self) -> bool {
        self.node.store().waiting.has(self.thread)
    }
}

/// Holds the store on a thread of its own, until what is returned is
/// dropped (by a test that fails, too).
pub(crate) fn hold_store(node: &Arc<Node>) -> mpsc::Sender<()> {
    let (held_tx, held_rx) = mpsc::channel();
    let (let_go, wait) = mpsc::channel::<()>();
    let node = node.clone();
    std::thread::spawn(move || {
        let _db = node.store().hold_db_for_test();
        held_tx.send(()).unwrap();
        let _ = wait.recv();
    });
    held_rx.recv().unwrap();
    let_go
}

/// A task that ticks on the runtime, as the node's heartbeat does.
pub(crate) fn ticking() -> Arc<AtomicU64> {
    let ticks = Arc::new(AtomicU64::new(0));
    let ticked = ticks.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(5)).await;
            ticked.fetch_add(1, Ordering::Relaxed);
        }
    });
    ticks
}

/// Waits on the test's own thread, never on the runtime's timers: they
/// stop with its worker.
pub(crate) fn until(what: &str, so: impl Fn() -> bool) {
    let by = Instant::now() + Duration::from_secs(20);
    while !so() {
        assert!(Instant::now() < by, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

pub(crate) fn goes_on(ticks: &AtomicU64) {
    let from = ticks.load(Ordering::Relaxed);
    until("the runtime goes on while the store is held", || ticks.load(Ordering::Relaxed) >= from + 40);
}

/// Whether the runtime stands still: what [`goes_on`] fails on, told, so
/// one run names everything that stalls it.
pub(crate) fn stalls(ticks: &AtomicU64) -> bool {
    let (from, by) = (ticks.load(Ordering::Relaxed), Instant::now() + Duration::from_secs(10));
    while ticks.load(Ordering::Relaxed) < from + 40 {
        if Instant::now() >= by {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Runs `work` on the runtime with the store held, in turn, for each look it
/// takes at it, and says where each came from and whether the runtime stood
/// still for it. What `work` gives a task or a thread of its own is not
/// looked at.
pub(crate) async fn steps<T: Send + 'static>(node: &Arc<Node>, ticks: &AtomicU64, work: impl Future<Output = T> + Send + 'static) -> (T, Vec<(String, bool)>) {
    let (asks, asked) = mpsc::channel();
    let work = tokio::spawn(ASKS.scope(asks, work));
    let mut steps = Vec::new();
    loop {
        let ask = match asked.recv_timeout(Duration::from_secs(60)) {
            Ok(ask) => ask,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("neither over nor at the store; before it: {steps:?}"),
        };
        let held = ask.held(node);
        let stalled = stalls(ticks);
        let waiting = node.store().waiting.from();
        drop(held);
        let from = named(&ask.from);
        // Another's wait may be what it stood still for: told too.
        let others: Vec<String> = waiting.into_iter().filter(|waits| stalled && *waits != from).collect();
        steps.push((if others.is_empty() { from } else { format!("{from} (beside {others:?})") }, stalled));
    }
    (work.await.unwrap(), steps)
}

/// The looks among `steps` the runtime stood still for.
pub(crate) fn stalled(steps: &[(String, bool)]) -> Vec<&str> {
    steps.iter().filter(|(_, stalled)| *stalled).map(|(from, _)| from.as_str()).collect()
}

/// What `beside` comes to on the runtime while `holder`, on a thread of its
/// own, waits for the held store: whether it was over by then, and whether
/// the runtime stood still. Both are over as this returns.
pub(crate) async fn beside(node: &Arc<Node>, ticks: &AtomicU64, holder: impl FnOnce() + Send + 'static, beside: impl FnOnce() + Send + 'static) -> Beside {
    let held = hold_store(node);
    let runtime = tokio::runtime::Handle::current();
    let holder = std::thread::spawn(move || {
        let _in = runtime.enter();
        holder();
    });
    until("the holder waits for the store", || node.store().waiting.has(holder.thread().id()));
    let beside = tokio::spawn(async move { beside() });
    let stalled = stalls(ticks);
    let over = beside.is_finished();
    drop(held);
    holder.join().unwrap();
    beside.await.unwrap();
    Beside { over, stalled }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Beside {
    pub(crate) over: bool,
    pub(crate) stalled: bool,
}

impl Beside {
    /// Neither waited for the store nor held the runtime up.
    pub(crate) const FREE: Self = Self { over: true, stalled: false };
}
