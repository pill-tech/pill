//! A store that is held (a slow commit, a checkpoint of its log), and what
//! waits for it meanwhile: for the tests that it holds up nothing else on the
//! runtime. Each of those runs on a runtime of one worker, and looks on from
//! its own thread: were a wait for the store on that worker, no timer would
//! fire until the store is let go.

use std::backtrace::Backtrace;
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, TryLockError};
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
    let mut names = own_functions(from);
    // How a wait is kept off the runtime is no part of where it came from.
    names.retain(|name| !(name.starts_with("held_store::") || name == ASIDE || name == "store::Store::db"));
    names.dedup();
    let inner = names.iter().take_while(|name| name.starts_with("store::")).count().saturating_sub(1);
    names[inner..].join(" < ")
}

/// [`crate::vm::driver::aside`], as [`own_functions`] names it.
const ASIDE: &str = "vm::driver::aside";

/// The node's functions a backtrace came through, the innermost first.
fn own_functions(from: &Backtrace) -> Vec<String> {
    let text = from.to_string();
    let mut names = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        let at = lines.next_if(|next| next.trim_start().starts_with("at "));
        names.extend(own_function(line).or_else(|| own_bare_function(line, at?)));
    }
    names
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

/// As [`own_function`], of a line that names a function without its path, by
/// where it is in the source (`at`, the line after it). With line tables alone
/// for debug info, a function anything was inlined into is named so, and its
/// closures and async blocks as `{closure#0}`; the others by their symbols.
///
/// The path is the file's module and the items the line is in, so a method of
/// an `impl` outside its type's own module is named by where the `impl` is:
/// `vm::reaper::VmManager::x` of one in `vm/reaper.rs`, where its symbol would
/// say `vm::VmManager::x`. A test that names such a look goes by the former
/// for a bare frame.
fn own_bare_function(line: &str, at: &str) -> Option<String> {
    let line = line.trim_start();
    // One that another was inlined into has no number of its own.
    let name = line.split_once(": ").filter(|(number, _)| number.parse::<usize>().is_ok()).map_or(line, |(_, name)| name);
    if name.starts_with('<') || name.split('<').next()?.contains("::") {
        return None;
    }
    let mut at = at.trim_start().strip_prefix("at ")?.rsplitn(3, ':');
    let (_column, number, file) = (at.next()?, at.next()?.parse().ok()?, at.next()?);
    // Told from the package's folder, where its tests run.
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let file = package.join(file);
    let module = file.strip_prefix(package).ok()?.strip_prefix("src").ok()?.with_extension("");
    let mut path: Vec<String> = module.iter().map(|part| part.to_string_lossy().into_owned()).collect();
    path.pop_if(|last| matches!(last.as_str(), "mod" | "lib"));
    path.extend(items_around(&code_lines_of(&file)?, number)?);
    Some(path.join("::"))
}

/// The [`code_lines`] of a source file, read once however many looks come
/// through it.
fn code_lines_of(file: &Path) -> Option<Arc<Vec<String>>> {
    static READ: OnceLock<Mutex<HashMap<PathBuf, Arc<Vec<String>>>>> = OnceLock::new();
    let mut read = READ.get_or_init(Mutex::default).lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(lines) = read.get(file) {
        return Some(lines.clone());
    }
    let lines = Arc::new(code_lines(&std::fs::read_to_string(file).ok()?));
    read.insert(file.to_owned(), lines.clone());
    Some(lines)
}

/// The lines of `source`, those that begin within a string or a comment left
/// empty: a `}` or a `mod` there is no code.
fn code_lines(source: &str) -> Vec<String> {
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();
    let (mut at, mut line) = (0, 0);
    while let Some(code) = source[at..].find(['"', '\'', '/', 'r']) {
        line += source[at..at + code].matches('\n').count();
        at += code;
        let literal = &source[at..at + literal_len(&source[at..])];
        for _ in literal.matches('\n') {
            line += 1;
            if let Some(within) = lines.get_mut(line) {
                within.clear();
            }
        }
        at += literal.len();
    }
    lines
}

/// How much of `rest` the string, character or comment it begins with takes,
/// or 1 where it begins with none: a lifetime, a division, a name.
fn literal_len(rest: &str) -> usize {
    let closed_by = |quote: char| {
        let mut escaped = false;
        let mut within = rest.char_indices().skip(1);
        let end = within.find(|(_, c)| {
            let ends = !escaped && *c == quote;
            escaped = !escaped && *c == '\\';
            ends
        });
        end.map_or(rest.len(), |(at, _)| at + 1)
    };
    if rest.starts_with("//") {
        return rest.find('\n').unwrap_or(rest.len());
    }
    if rest.starts_with("/*") {
        // One may be within another.
        let (mut at, mut depth) = (2, 1);
        while depth > 0 {
            let Some(next) = rest[at..].find(['/', '*']) else { return rest.len() };
            at += next;
            let step = match rest.get(at..at + 2) {
                Some("/*") => 1,
                Some("*/") => -1,
                _ => 0,
            };
            depth += step;
            at += if step == 0 { 1 } else { 2 };
        }
        return at;
    }
    if let Some(raw) = rest.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let Some(within) = raw[hashes..].strip_prefix('"') else { return 1 };
        let end = format!("\"{}", "#".repeat(hashes));
        return within.find(&end).map_or(rest.len(), |at| rest.len() - within.len() + at + end.len());
    }
    let mut chars = rest.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some('"'), ..) => closed_by('"'),
        (Some('\''), Some('\\'), _) | (Some('\''), _, Some('\'')) => closed_by('\''),
        _ => 1,
    }
}

/// The items line `number` of a source's [`code_lines`] is in, down to its
/// function, told by how rustfmt lays them out: an item ends at a `}` as far
/// in as it begins. An `impl` adds its type's name alone, wherever the type is
/// from ([`own_bare_function`]).
fn items_around(lines: &[String], number: usize) -> Option<Vec<String>> {
    let mut around: Vec<(usize, Option<String>)> = Vec::new();
    for (line, text) in (1..=number).zip(lines) {
        let item = text.trim_start();
        let indent = text.len() - item.len();
        if let Some(name) = item_named(item) {
            around.retain(|(outer, _)| *outer < indent);
            around.push((indent, name));
        }
        let ends = item == "}" || (item_named(item).is_some() && item.ends_with(['}', ';']));
        if ends && line < number {
            around.pop_if(|(begun, _)| *begun == indent);
        }
    }
    around.into_iter().map(|(_, name)| name).collect()
}

/// What an item that begins with `line` adds to the paths of those in it:
/// `Store` for `impl Store {` and `impl Drop for Store {`. None where none
/// begins, and none within where what begins is not told.
fn item_named(line: &str) -> Option<Option<String>> {
    let mut line = line;
    if let Some(seen) = line.strip_prefix("pub") {
        line = seen.strip_prefix('(').and_then(|within| within.split_once(')')).map_or(seen, |(_, rest)| rest).trim_start();
    }
    while let Some(rest) = ["const ", "async ", "unsafe ", "extern \"C\" "].iter().find_map(|word| line.strip_prefix(word)) {
        line = rest;
    }
    let of = if let Some(rest) = ["fn ", "mod ", "trait "].iter().find_map(|word| line.strip_prefix(word)) {
        rest
    } else {
        let of = line.strip_prefix("impl").filter(|rest| rest.starts_with([' ', '<']))?;
        let of = of.split(" where ").next().unwrap_or(of);
        let of = of.rsplit_once(" for ").map_or(of, |(_, of)| of);
        // `impl<T> Of<T>`: what it is generic over first.
        let of = if of.starts_with('<') { of.split_once("> ").map_or("", |(_, of)| of) } else { of };
        let of = of.trim_start().split(['<', ' ']).next().unwrap_or("");
        of.rsplit("::").next().unwrap_or(of)
    };
    let name = of.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("");
    Some((!name.is_empty()).then(|| name.to_owned()))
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

#[test]
fn a_look_through_a_function_named_bare_is_named_by_its_source() {
    let here = |line: u32| format!("             at ./src/held_store.rs:{line}:5");
    let of = "held_store::a_look_through_a_function_named_bare_is_named_by_its_source";
    for line in ["   3: a_look_through", "   3: {closure#0}", "   3: {async_block#0}<(), pill_node::drive::turn_of::{closure_env#0}>", "      a_look_through"] {
        assert_eq!(own_bare_function(line, &here(line!())).as_deref(), Some(of), "{line}");
    }
    // Another crate's, whether its name or where it is says so.
    assert_eq!(own_bare_function("   3: <tokio::task::Task<()>>::poll", &here(line!())), None);
    assert_eq!(own_bare_function("   3: core::ops::function::FnOnce::call_once", &here(line!())), None);
    for at in ["/rustc/4fe83d837d4f/library/core/src/future/future.rs:133:9", "/root/.cargo/registry/src/tokio-1.53.1/src/runtime/park.rs:284:71"] {
        assert_eq!(own_bare_function("   4: poll<()>", &format!("             at {at}")), None, "{at}");
    }

    let source = r#"impl Drop for Start<'_> {
    fn drop(&mut self) { let _ = 1; }

    pub(crate) async fn reopen(
        &self,
    ) -> bool {
        fn within() {
            let _ = 1;
        }
        if true {
            let _ = "
}
";
            aside(|| 2);
        }
    }
}

impl<T: Into<String>> node::Shared<T> {
    const fn one() -> u8 {
        1
    }
}

mod tests {
    fn two() {
        2
    }
}
"#;
    for (line, items) in [(2, "Start::drop"), (8, "Start::reopen::within"), (14, "Start::reopen"), (20, "Shared::one"), (26, "tests::two")] {
        assert_eq!(items_around(&code_lines(source), line).unwrap().join("::"), items, "line {line}");
    }
    // Below what `source` holds of items and their ends, it is in this still.
    assert_eq!(own_bare_function("   3: a_look_through", &here(line!())).as_deref(), Some(of));
}

#[test]
fn what_a_string_or_a_comment_holds_ends_no_item_and_begins_none() {
    let source = r###"mod tests {
    const SCRIPT: &str = "#!/bin/sh
frame() {
  echo \"$1\"
}
mod within {
";
    const RAW: &str = r#"
say "}"
}
fn within() {
"#;
    /* One /* within another */
}
    */
    // It's "one quote, and an apostrophe.
    fn quotes<'a>(of: &'a str) -> [char; 3] {
        ['"', '\'', '\\']
    }

    fn last() -> usize {
        4 / 2
    }
}

fn after() {
    let _ = 1;
}
"###;
    let lines = code_lines(source);
    for (line, items) in [(8, "tests"), (16, "tests"), (18, "tests::quotes"), (22, "tests::last"), (27, "after")] {
        assert_eq!(items_around(&lines, line).unwrap().join("::"), items, "line {line}");
    }
    let empty: Vec<usize> = (1..).zip(&lines).filter(|(_, line)| line.is_empty()).map(|(line, _)| line).collect();
    assert_eq!(empty, [3, 4, 5, 6, 7, 9, 10, 11, 12, 14, 15, 20, 25]);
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

/// Runs `work` on the runtime, the store held by none, and says of each look
/// it takes at it where it came from and whether that was within an
/// [`crate::vm::driver::aside`]. Once one look of a poll was, the runtime's
/// other tasks are off its thread until the poll is over, and [`steps`] sees
/// no later look of that poll stall them, kept aside or not: this does.
pub(crate) async fn asides<T: Send + 'static>(work: impl Future<Output = T> + Send + 'static) -> (T, Vec<(String, bool)>) {
    let (asks, asked) = mpsc::channel();
    let work = tokio::spawn(ASKS.scope(asks, work));
    let mut looks = Vec::new();
    loop {
        match asked.recv_timeout(Duration::from_secs(60)) {
            Ok(ask) => {
                looks.push((named(&ask.from), own_functions(&ask.from).iter().any(|name| name == ASIDE)));
                ask.go.send(()).unwrap();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => panic!("neither over nor at the store; before it: {looks:?}"),
        }
    }
    (work.await.unwrap(), looks)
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
