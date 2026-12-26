//! Threads an agent wants to start, waiting for the hub's leave.
//!
//! A helper is a thread like any other, so the hub decides whether it may
//! start and gives it a token of its own. The engine's door holds the run
//! ([`crate::engine::StartGate`]); here the node asks the hub, keeps the
//! question until it is answered, and asks it again after every reconnect.
//!
//! The same goes for any run one thread's agent starts in another thread
//! that holds no token: a helper given a second task after its first turn
//! was done, or a thread the hub made that another thread now writes to.
//!
//! The hub answers at once with one of three. It may start, it may not, or
//! the hub has the question and the thread must wait for room. Hearing
//! nothing in the time the settings give counts as a refusal.
//!
//! The node never waits for room. The thread that asked is running a turn,
//! so it holds room of its own the whole time its call is held: a full
//! place whose turns each wait for a thread that needs room there never
//! frees any. The hub refuses a new helper with no room outright. A run in
//! a thread there is already may still be queued: then it is not started,
//! the hub is told the question is withdrawn, which gives up its place in
//! the queue, and the call that asked fails at once with the hub's reason.
//!
//! If the turn that asked ends while the hub has not answered, the question
//! is dropped the same way and the hub is told it is withdrawn.
//!
//! A question waits in memory only. If the node stops while one is open,
//! the agent that asked is gone with it, and a late answer from the hub is
//! told that nothing waits for it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pill_proto::ThreadId;
use pill_proto::transcript::Progress;
use pill_proto::wire::{HelperFrame, HelperGrant, HelperQueued, HelperRefusal, HelperWithdrawn, NodeFrame};
use tokio::sync::oneshot;

use crate::engine::{NotStarted, StartAsk};
use crate::grants::RunAuth;
use crate::node::{Node, now_ms};
use crate::store::ThreadRow;
use crate::threads::{self, Note};

/// How long the hub has to answer when the settings do not say.
const DEFAULT_WAIT_MS: u64 = 30_000;

/// A run held at the engine's door, and where its answer goes.
pub struct Question {
    pub ask: StartAsk,
    pub reply: oneshot::Sender<Result<(), NotStarted>>,
}

struct Waiting {
    /// Which question this is, so a time limit ends only its own.
    n: u64,
    frame: HelperFrame,
    ask: StartAsk,
    /// The node had a row for the thread before this question.
    known: bool,
    reply: oneshot::Sender<Result<(), NotStarted>>,
}

impl Waiting {
    /// Tell the run that waits that it may not start, and the list of the
    /// thread that asked what its call is told.
    fn not_started(self, node: &Arc<Node>, reason: String) {
        threads::note(node, &self.frame.parent, Note::NotStarted { text: crate::engine::not_started_text(&reason) });
        let _ = self.reply.send(Err(NotStarted { reason, leave_nothing: !self.known }));
    }
}

pub struct Helpers {
    /// By the id the hub was asked under.
    waiting: Mutex<HashMap<ThreadId, Waiting>>,
    asked: AtomicU64,
}

impl Helpers {
    pub fn new() -> Self {
        Self { waiting: Mutex::new(HashMap::new()), asked: AtomicU64::new(0) }
    }

    /// The questions still open, to be asked again after a reconnect.
    pub fn waiting(&self) -> Vec<HelperFrame> {
        let waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut frames: Vec<HelperFrame> = waiting.values().map(|waiting| waiting.frame.clone()).collect();
        frames.sort_by_key(|frame| frame.at);
        frames
    }

    /// Take a question out. With `n`, only that very question: the time
    /// limit's own take.
    fn take(&self, helper: &ThreadId, n: Option<u64>) -> Option<Waiting> {
        let mut waiting = self.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if n.is_some_and(|n| waiting.get(helper).is_none_or(|open| open.n != n)) {
            return None;
        }
        waiting.remove(helper)
    }
}

impl Default for Helpers {
    fn default() -> Self {
        Self::new()
    }
}

/// Take the questions of the engine's door for as long as the node runs.
pub fn run(node: &Arc<Node>) {
    let taken = node.shared.starts_taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
    let Some(mut questions) = taken else {
        return;
    };
    let node = node.clone();
    tokio::spawn(async move {
        while let Some(question) = questions.recv().await {
            asked(&node, question);
        }
    });
}

/// Ask the hub whether a run may start.
fn asked(node: &Arc<Node>, question: Question) {
    let Question { ask, reply } = question;
    let known = node.store().thread_id_of_chat(&ask.chat).ok().flatten();
    let refuse = |reason: &str| NotStarted { reason: reason.to_owned(), leave_nothing: known.is_none() };
    let Ok(Some(parent)) = node.store().thread_id_of_chat(&ask.asking) else {
        let _ = reply.send(Err(refuse("the thread that asked is not one the hub knows")));
        return;
    };
    let proposed: ThreadId = known.clone().unwrap_or_else(|| node.new_id());
    let frame = HelperFrame {
        thread: proposed.clone(),
        parent,
        title: ask.title.clone(),
        harness: ask.harness.clone(),
        model: ask.model.clone(),
        at: now_ms(),
        // The engine's tool for starting a thread has no word for a role.
        role: None,
    };
    let n = node.helpers.asked.fetch_add(1, Ordering::AcqRel) + 1;
    {
        let mut waiting = node.helpers.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if waiting.contains_key(&proposed) {
            let _ = reply.send(Err(refuse("another run of this thread is already waiting for the hub's leave")));
            return;
        }
        waiting.insert(proposed.clone(), Waiting { n, frame: frame.clone(), ask, known: known.is_some(), reply });
    }
    node.link.send(NodeFrame::Helper(frame));

    let wait = Duration::from_millis(node.shared.settings().helper_wait_ms.unwrap_or(DEFAULT_WAIT_MS));
    let node = node.clone();
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        if let Some(waiting) = node.helpers.take(&proposed, Some(n)) {
            tracing::warn!(thread = %proposed, "the hub did not say in time whether a thread may start");
            waiting.not_started(&node, format!("the hub did not say within {} seconds whether it may start", wait.as_secs().max(1)));
        }
    });
}

/// The hub allows the run: make the thread's row, or give the one it has
/// its token, and let the run go on.
pub async fn granted(node: &Arc<Node>, grant: HelperGrant) -> anyhow::Result<()> {
    let Some(waiting) = node.helpers.take(&grant.helper, None) else {
        anyhow::bail!("nothing waits for leave under {}: it was answered before, or not in time", grant.helper);
    };
    match admit(node, &waiting, &grant).await {
        Ok(()) => {
            let _ = waiting.reply.send(Ok(()));
            Ok(())
        }
        Err(err) => {
            waiting.not_started(node, format!("this machine could not take the hub's leave: {err:#}"));
            Err(err)
        }
    }
}

async fn admit(node: &Arc<Node>, waiting: &Waiting, grant: &HelperGrant) -> anyhow::Result<()> {
    anyhow::ensure!(!grant.token.trim().is_empty(), "the hub's leave holds no token");
    let (ask, parent) = (&waiting.ask, &waiting.frame.parent);
    if let Some(table) = &grant.harness {
        // The hub's own, never the address runs are given in its place.
        let mut settings = node.shared.raw_settings();
        settings.harnesses.retain(|known| known.harness != table.harness);
        settings.harnesses.push(table.clone());
        crate::drive::keep_settings_off_runtime(&node.shared, settings).await?;
    }
    // The row first, with no token: the token is the last thing written,
    // once nothing can refuse the run any more ([`give_leave`]).
    let (thread, helps_the_asker) = if waiting.known {
        // It keeps the id it has: the hub was asked under that one.
        let thread = waiting.frame.thread.clone();
        // Its process parked from before was started in the mode it ran in
        // then: one of the other mode is ended now (idle), so the task the
        // hub allows starts a process in its parent's mode (B126 Review 2b
        // m1). A busy one is kept, and looked at again next time.
        if let Some(mode) = follow_parents_mode(node.store(), parent, &thread)?
            && let Some(row) = node.store().thread(&thread)?
        {
            let busy = || node.engine.holds_work(&row.chat) || node.engine.turn_running(&row.chat);
            let end = || node.engine.end_processes(&row.chat);
            let looked = end_if_switched(&node.shared.config.paths(), &node.shared.settings(), &row.chat, &row.harness, mode, busy, end).await?;
            if let crate::grants::Stale::Busy(_) = looked {
                tracing::info!(%thread, harness = %row.harness, "a helper's parked process runs in another mode than its parent's now but holds live work: kept, and looked at again when it is next let start");
            }
        }
        // The folders it may use are its parent's line as the node holds
        // it now, kept again before it is let run: a parent whose line
        // changed since (a turn that said it anew) leaves none of the old.
        // Only where it is the asker's own helper: one it is not keeps its
        // own line, never the asker's ([`keep_known_line`]).
        let helps_the_asker = keep_known_line(node.store(), &thread, parent)?;
        (thread, helps_the_asker)
    } else {
        anyhow::ensure!(!node.store().thread_exists(&grant.thread)?, "the hub's id for the thread, {}, is another thread's here", grant.thread);
        let row = new_helper_row(ask, parent, grant, parents_mode(node.store(), parent, &ask.harness)?);
        // It works where its parent works: the folders it may use under
        // this node's `threads/` are its own and its parent's line, never
        // any other thread's ([`crate::drive::folder_refused_for`]). Kept
        // before its row, so no look at its folder ever finds the row
        // without them.
        keep_helpers_line(node.store(), &row.thread, parent)?;
        node.store().add_thread(&row)?;
        // A reader's helper only reads too.
        if node.store().reads_only(parent)? {
            node.store().set_reads_only(&row.thread, true)?;
        }
        node.threads.note_created(&ask.chat);
        // Read back, not assumed: the row is added only where none was.
        let helps_the_asker = node.store().thread_parent(&row.thread)?.as_ref() == Some(parent);
        (row.thread, helps_the_asker)
    };
    // The hub says it only reads now (its own role came to, or a thread it
    // helps), or the node holds it so: its chat goes under read-only before
    // the run is let go, as the engine runs a task its parent's agent gives
    // it as its chat is set. A leave only ever makes it read-only: it
    // shares its folder, so only a turn the hub starts in it clears it,
    // where it works in a folder of its own (`drive::reconcile_reads_only`).
    let read_only = grant.reads_only == Some(true) || node.store().reads_only(&thread)?;
    give_leave(node.store(), &thread, grant, read_only.then(|| read_only_before_run(node, &thread))).await?;
    if grant.quiet_after_ms.is_some() {
        node.threads.set_quiet_after(&thread, grant.quiet_after_ms);
    }
    if helps_the_asker {
        threads::note(node, parent, Note::Helper { helper: thread.clone(), state: Progress::Running });
    }
    // Followed before it runs, so its first event is seen as it happens.
    threads::note(node, &thread, Note::Look);
    tracing::info!(%thread, asked_by = %parent, "the hub allowed a thread to start");
    Ok(())
}

/// The mode a helper on `harness` that `parent` asked for runs in (B126
/// P1-1): its parent's, where the parent runs on the same harness (on its
/// own account, the helper reads the same grant). None otherwise: through
/// the gateway.
fn parents_mode(store: &crate::store::Store, parent: &ThreadId, harness: &str) -> anyhow::Result<Option<RunAuth>> {
    let Some(row) = store.thread(parent)? else { return Ok(None) };
    Ok(row.run_auth.filter(|_| pill_proto::api::harness_id(&row.harness) == pill_proto::api::harness_id(harness)))
}

/// A helper the node knows already (`thread`) follows its parent's mode
/// each time it is let start again, as a new one starts in it
/// ([`parents_mode`]), whatever mode it had (B126 P2-A). A helper never
/// takes a turn of its own, so nothing else moves it when its parent's
/// mode moves (the owner moving the harness to or from its account): kept,
/// it would run every later time in a mode its parent left. The same mode
/// again writes nothing (`set_run_auth`). On another harness than its
/// parent's, its own is kept. Gives the mode it follows, where it does.
fn follow_parents_mode(store: &crate::store::Store, parent: &ThreadId, thread: &ThreadId) -> anyhow::Result<Option<RunAuth>> {
    let Some(row) = store.thread(thread)? else { return Ok(None) };
    let mode = parents_mode(store, parent, &row.harness)?;
    if let Some(mode) = mode {
        store.set_run_auth(thread, mode)?;
    }
    Ok(mode)
}

/// A known helper's parked process (`chat`, on `harness`), as it is let
/// start again in `mode` (its parent's, [`follow_parents_mode`]): looked at
/// as before a thread's turn ([`crate::grants::stale_process`]). One to be
/// ended (started in the other mode, or on a sign-in no longer held) is,
/// with `end`, and what it was started on forgotten, so the run the hub
/// allows starts one that reads this mode's variables and settings. A busy
/// one (`busy`) is kept: ending it would cut what it runs. Gives what the
/// look came to.
async fn end_if_switched<F>(
    paths: &crate::harness_tools::Paths,
    settings: &pill_proto::wire::Settings,
    chat: &str,
    harness: &str,
    mode: RunAuth,
    busy: impl FnOnce() -> bool,
    end: impl FnOnce() -> F,
) -> anyhow::Result<crate::grants::Stale>
where
    F: std::future::Future<Output = anyhow::Result<bool>>,
{
    let looked = crate::grants::stale_process(paths, settings, chat, harness, mode, busy);
    if let crate::grants::Stale::End(_) = &looked {
        let ended = end().await?;
        tracing::info!(chat, harness, mode = mode.as_str(), ended, "a helper's parked process was started in another mode or on another sign-in: ended, so its next run starts in its parent's mode");
        crate::grants::forget_started(chat);
    }
    Ok(looked)
}

/// Keep, as the folders `helper` may use under the node's `threads/`, its
/// own, `parent`'s and those `parent` may now ([`helper_allowed_threads`]),
/// replacing what was kept: a helper new or known alike.
fn keep_helpers_line(store: &crate::store::Store, helper: &ThreadId, parent: &ThreadId) -> anyhow::Result<()> {
    store.set_allowed_threads(helper, &helper_allowed_threads(helper, parent, &store.allowed_threads(parent)?)).map(|_| ())
}

/// A thread the node knows already (`thread`), let start again as `parent`
/// asked: whether it is `parent`'s own helper (its row's parent), and, only
/// where it is, its line kept anew from `parent`'s ([`keep_helpers_line`]).
/// One that is not (the hub lets a thread run for an asker it does not
/// help, as any turn: `its_helper` false) keeps the line it has, which its
/// own parent, or the hub with each of its turns, said: the asker's line is
/// never its own.
fn keep_known_line(store: &crate::store::Store, thread: &ThreadId, parent: &ThreadId) -> anyhow::Result<bool> {
    let helps_the_asker = store.thread_parent(thread)?.as_ref() == Some(parent);
    if helps_the_asker {
        keep_helpers_line(store, thread, parent)?;
    }
    Ok(helps_the_asker)
}

/// The threads whose folders under the node's `threads/` a helper the
/// engine starts may work in: its own, its parent's, and those its parent
/// may (`parents`), each once.
fn helper_allowed_threads(helper: &ThreadId, parent: &ThreadId, parents: &[ThreadId]) -> Vec<ThreadId> {
    let mut allowed = vec![helper.clone()];
    for id in std::iter::once(parent).chain(parents) {
        if !allowed.contains(id) {
            allowed.push(id.clone());
        }
    }
    allowed
}

/// A new helper's row, as the hub allows it: with no token yet
/// ([`give_leave`] writes it last), in `run_auth` ([`parents_mode`]).
fn new_helper_row(ask: &StartAsk, parent: &ThreadId, grant: &HelperGrant, run_auth: Option<RunAuth>) -> ThreadRow {
    ThreadRow {
        thread: grant.thread.clone(),
        chat: ask.chat.clone(),
        title: ask.title.clone(),
        harness: ask.harness.clone(),
        model: grant.model.clone().or_else(|| ask.model.clone()),
        folder: ask.folder.clone(),
        parent: Some(parent.clone()),
        token: None,
        merge: "{}".into(),
        quiet_after_ms: grant.quiet_after_ms,
        created_at: now_ms(),
        ask_before: ask.ask_before,
        effort: None,
        run_auth,
    }
}

/// Put the helper under read-only first when it must be (`read_only`),
/// and only then give it the hub's token. A run refused on the way leaves
/// no token on the row: the engine's door asks the hub only for a thread
/// that holds none, so a token left behind would let the agent's next try
/// run unasked, perhaps still writable.
async fn give_leave(store: &crate::store::Store, thread: &ThreadId, grant: &HelperGrant, read_only: Option<impl std::future::Future<Output = anyhow::Result<()>>>) -> anyhow::Result<()> {
    if let Some(step) = read_only {
        step.await?;
    }
    store.set_grant(thread, &grant.token, grant.model.as_deref(), grant.quiet_after_ms)
}

/// A helper that only reads, about to run: it (and, when it newly does,
/// every helper under it) only reads from here on. A row the node holds
/// read-only already still has its chat put under read-only, should the
/// engine hold another (a chat its parent's agent made before the parent
/// came to only read). Failing for the helper itself (its chat not held
/// read-only), the run is not let go; a helper under it that fails is
/// logged, as the sweep on a turn does, since this one already only reads.
async fn read_only_before_run(node: &Arc<Node>, thread: &ThreadId) -> anyhow::Result<()> {
    let Some(row) = node.store().thread(thread)? else {
        anyhow::bail!("the thread {thread} the hub gave leave to is not here");
    };
    if crate::drive::helper_read_only(node, &row).await? {
        tracing::info!(%thread, "the hub's leave says the thread only reads now: it runs read-only");
        match crate::drive::helpers_read_only(node, thread).await {
            Ok((_, 0)) => {}
            Ok((_, failed)) => tracing::warn!(%thread, failed, "some helpers of a thread that came to only read were not made read-only"),
            Err(err) => tracing::warn!(%thread, error = %err, "the helpers of a thread that came to only read were not found"),
        }
    }
    Ok(())
}

/// The hub does not allow the run.
pub fn refused(node: &Arc<Node>, refusal: HelperRefusal) -> anyhow::Result<()> {
    let Some(waiting) = node.helpers.take(&refusal.helper, None) else {
        anyhow::bail!("nothing waits for leave under {}: it was answered before, or not in time", refusal.helper);
    };
    let reason = refusal.reason.trim();
    waiting.not_started(node, if reason.is_empty() { "the hub did not allow it".to_owned() } else { reason.to_owned() });
    Ok(())
}

/// The hub has the question and the thread must wait for room. The turn
/// that asked holds room of its own while its call is held, so the node
/// does not wait: the question is withdrawn and the call fails at once
/// with the hub's reason. The hub then takes the run out of its queue,
/// unless the thread waits there for its own messages too: those keep
/// its place.
pub fn queued(node: &Arc<Node>, order: HelperQueued) -> anyhow::Result<()> {
    let Some(open) = node.helpers.take(&order.helper, None) else {
        anyhow::bail!("nothing waits for leave under {}: it was answered before, or not in time", order.helper);
    };
    let parent = open.frame.parent.clone();
    let why = order.reason.trim();
    let why = if why.is_empty() { "there is no room for it now" } else { why };
    tracing::info!(thread = %order.helper, asked_by = %parent, reason = %why, "the hub has queued a thread: not waiting for room while the turn that asked holds its own");
    node.link.send(NodeFrame::HelperWithdrawn(HelperWithdrawn {
        helper: order.helper.clone(),
        parent,
        reason: QUEUED_WITHDRAWN.to_owned(),
        at: now_ms(),
    }));
    open.not_started(node, format!("{why}; it was not queued"));
    Ok(())
}

/// What the hub is told when a queued thread is withdrawn.
const QUEUED_WITHDRAWN: &str = "the turn that asked holds room of its own and does not wait for room";

/// A thread's turn has ended. Whatever it asked to start and has no answer
/// for is asked no longer: nothing is left to take the answer. The hub is
/// told, so it does not keep a place for a thread that will not come.
pub fn turn_ended(node: &Arc<Node>, parent: &ThreadId) {
    let gone: Vec<Waiting> = {
        let mut waiting = node.helpers.waiting.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let asked: Vec<ThreadId> = waiting.iter().filter(|(_, open)| &open.frame.parent == parent).map(|(helper, _)| helper.clone()).collect();
        asked.iter().filter_map(|helper| waiting.remove(helper)).collect()
    };
    for open in gone {
        let reason = "the turn that asked for it ended first".to_owned();
        tracing::info!(thread = %open.frame.thread, asked_by = %parent, "a thread that waited for the hub's leave is asked for no longer");
        node.link.send(NodeFrame::HelperWithdrawn(HelperWithdrawn {
            helper: open.frame.thread.clone(),
            parent: parent.clone(),
            reason: reason.clone(),
            at: now_ms(),
        }));
        let _ = open.reply.send(Err(NotStarted { reason, leave_nothing: !open.known }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::AskBefore;

    fn ask() -> StartAsk {
        StartAsk {
            chat: "helper-chat".into(),
            asking: "parent-chat".into(),
            title: "Helps".into(),
            harness: "claude-code".into(),
            model: None,
            folder: "/tmp/somewhere".into(),
            ask_before: AskBefore::Nothing,
        }
    }

    fn grant(thread: &ThreadId) -> HelperGrant {
        HelperGrant { id: "leave-1".into(), helper: thread.clone(), thread: thread.clone(), token: "a-token-of-its-own".into(), model: None, harness: None, quiet_after_ms: None, reads_only: Some(true) }
    }

    /// A helper the engine starts works in its parent's folder: it may use
    /// its own, its parent's and its parent's line's, each once, and no
    /// other thread's.
    #[test]
    fn a_helper_may_use_its_parents_line_and_no_other() {
        let id = |n: u8| ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap();
        let (helper, parent, starter) = (id(50), id(51), id(52));
        assert_eq!(helper_allowed_threads(&helper, &parent, &[]), vec![helper.clone(), parent.clone()]);
        assert_eq!(helper_allowed_threads(&helper, &parent, &[parent.clone(), starter.clone()]), vec![helper.clone(), parent.clone(), starter.clone()]);
        assert_eq!(helper_allowed_threads(&helper, &parent, std::slice::from_ref(&helper)), vec![helper.clone(), parent.clone()], "each once");
    }

    /// m3 (Step 3 audit): a helper the node knows already, let start
    /// again, has the folders it may use kept anew from its parent's line
    /// as it is now: what its parent's line lost, it loses; what it
    /// gained, it gains; nothing kept from before survives.
    #[test]
    fn a_known_helpers_folders_follow_its_parents_line_as_it_is_now() {
        let dir = std::env::temp_dir().join(format!("pill-node-helper-line-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let id = |n: u8| ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap();
        let (helper, parent, starter, sealed) = (id(60), id(61), id(62), id(63));
        let sorted = |mut ids: Vec<ThreadId>| {
            ids.sort();
            ids
        };
        // New: its parent's line as it stood.
        store.set_allowed_threads(&parent, &[parent.clone(), sealed.clone()]).unwrap();
        keep_helpers_line(&store, &helper, &parent).unwrap();
        assert_eq!(store.allowed_threads(&helper).unwrap(), sorted(vec![helper.clone(), parent.clone(), sealed.clone()]));
        // The parent's line changed (a starter now, the sealed one gone):
        // the known helper, let start again, follows it whole.
        store.set_allowed_threads(&parent, &[parent.clone(), starter.clone()]).unwrap();
        keep_helpers_line(&store, &helper, &parent).unwrap();
        assert_eq!(store.allowed_threads(&helper).unwrap(), sorted(vec![helper.clone(), parent.clone(), starter.clone()]));
        // A parent with none kept (made by a hub from before): its own and
        // its parent's alone.
        let orphan = id(64);
        keep_helpers_line(&store, &helper, &orphan).unwrap();
        assert_eq!(store.allowed_threads(&helper).unwrap(), sorted(vec![helper.clone(), orphan.clone()]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// m-C (#31803 Review 2): a thread the node knows, let start again by
    /// an asker it does not help (another parent's helper, or a thread of
    /// no parent), keeps the line it has: the asker's never becomes its
    /// own. The asker's own helper still follows the asker's line.
    #[test]
    fn a_known_thread_that_is_not_the_askers_helper_keeps_its_own_line() {
        let dir = std::env::temp_dir().join(format!("pill-node-known-line-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let id = |n: u8| ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap();
        let (own_parent, asker, known, lone, sealed, askers_starter) = (id(70), id(71), id(72), id(73), id(74), id(75));
        let sorted = |mut ids: Vec<ThreadId>| {
            ids.sort();
            ids
        };
        // `known` is `own_parent`'s helper; `lone` is a thread of no parent.
        store.add_thread(&new_helper_row(&StartAsk { chat: "known-chat".into(), ..ask() }, &own_parent, &grant(&known), None)).unwrap();
        store.add_thread(&ThreadRow { parent: None, ..new_helper_row(&StartAsk { chat: "lone-chat".into(), ..ask() }, &asker, &grant(&lone), None) }).unwrap();
        let knowns_line = sorted(vec![known.clone(), own_parent.clone(), sealed.clone()]);
        store.set_allowed_threads(&known, &knowns_line).unwrap();
        store.set_allowed_threads(&lone, std::slice::from_ref(&lone)).unwrap();
        store.set_allowed_threads(&asker, &[asker.clone(), askers_starter.clone()]).unwrap();
        // Let start by an asker it does not help: not its helper, its line
        // as it was.
        assert!(!keep_known_line(&store, &known, &asker).unwrap(), "another parent's helper does not help the asker");
        assert_eq!(store.allowed_threads(&known).unwrap(), knowns_line, "the asker's line leaked into another parent's helper");
        assert!(!keep_known_line(&store, &lone, &asker).unwrap(), "a thread of no parent helps no asker");
        assert_eq!(store.allowed_threads(&lone).unwrap(), vec![lone.clone()], "the asker's line leaked into a thread of no parent");
        // Let start by its own parent: it follows that parent's line now.
        store.set_allowed_threads(&own_parent, std::slice::from_ref(&own_parent)).unwrap();
        assert!(keep_known_line(&store, &known, &own_parent).unwrap());
        assert_eq!(store.allowed_threads(&known).unwrap(), sorted(vec![known.clone(), own_parent.clone()]), "its own parent's line, whole");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A run refused while the helper is put under read-only leaves no token
    /// on its row, new or known, so the agent's next try goes to the hub
    /// again; once nothing refuses it, the token is written.
    #[tokio::test]
    async fn a_run_refused_on_its_way_leaves_no_token_behind() {
        let dir = std::env::temp_dir().join(format!("pill-node-leave-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let store = crate::store::Store::open(&dir.join("node.sqlite3")).unwrap();
        let parent = ThreadId::parse("thr_01JD0000000000000000000040").unwrap();
        let thread = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let leave = grant(&thread);
        // A new helper's row is made with no token.
        let row = new_helper_row(&ask(), &parent, &leave, None);
        assert_eq!(row.token, None);
        store.add_thread(&row).unwrap();
        let token = |store: &crate::store::Store| store.thread(&thread).unwrap().unwrap().token;
        // Its chat could not be put under read-only: refused, no token.
        let refused = give_leave(&store, &thread, &leave, Some(async { Err::<(), _>(anyhow::anyhow!("the engine does not hold the helper's chat read-only")) })).await;
        assert!(refused.is_err());
        assert_eq!(token(&store), None, "a refused run left a token behind");
        // Known now (the agent tries again): refused again, still none.
        assert!(give_leave(&store, &thread, &leave, Some(async { Err::<(), _>(anyhow::anyhow!("still not read-only")) })).await.is_err());
        assert_eq!(token(&store), None);
        // Put under read-only: the token is written.
        give_leave(&store, &thread, &leave, Some(async { anyhow::Ok(()) })).await.unwrap();
        assert_eq!(token(&store).as_deref(), Some("a-token-of-its-own"));
        // A helper that need not only read gets it at once.
        let other = ThreadId::parse("thr_01JD0000000000000000000042").unwrap();
        let free = HelperGrant { reads_only: Some(false), ..grant(&other) };
        let its_own = StartAsk { chat: "another-helper-chat".into(), ..ask() };
        store.add_thread(&new_helper_row(&its_own, &parent, &free, None)).unwrap();
        assert_eq!(store.thread(&other).unwrap().expect("the second helper's row").token, None);
        give_leave(&store, &other, &free, None::<std::future::Ready<anyhow::Result<()>>>).await.unwrap();
        assert_eq!(store.thread(&other).unwrap().unwrap().token.as_deref(), Some("a-token-of-its-own"));
    }

    /// B126 Review 2b m1: a known helper let start again after its parent
    /// moved mode has its parked process ended where it is idle (so the
    /// task starts one in its parent's mode, and what the old one started on
    /// is forgotten), and kept where it is busy, to be looked at again the
    /// next time it is let start. The same mode ends nothing.
    #[tokio::test]
    async fn a_known_helpers_parked_process_of_the_other_mode_is_ended_unless_busy() {
        let dir = std::env::temp_dir().join(format!("pill-node-helper-switch-{}", uuid::Uuid::new_v4()));
        let paths = crate::harness_tools::Paths::with_home(&dir.join("node"), dir.join("realhome"));
        let text = std::fs::read_to_string(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/codex.json")).unwrap();
        let mut table: pill_proto::wire::HarnessSettings = serde_json::from_str(&text).unwrap();
        table.models.insert("default".into(), "gpt-6-sol".into());
        assert!(table.account.is_some(), "Codex runs in either mode");
        let settings = pill_proto::wire::Settings { id: "s".into(), address: Some("http://127.0.0.1:7422".into()), harnesses: vec![table], ..Default::default() };
        let ended = std::sync::atomic::AtomicUsize::new(0);
        let count = &ended;
        let end = move || async move {
            count.fetch_add(1, Ordering::SeqCst);
            anyhow::Ok(true)
        };
        let chat = format!("helper-switch-{}", uuid::Uuid::new_v4());

        // Started on its parent's account; the parent is through the
        // gateway now. Idle: ended, and forgotten.
        crate::grants::started_mode(&chat, RunAuth::Account);
        let looked = end_if_switched(&paths, &settings, &chat, "codex", RunAuth::Api, || false, end).await.unwrap();
        assert!(matches!(looked, crate::grants::Stale::End(_)), "{looked:?}");
        assert_eq!(ended.load(Ordering::SeqCst), 1);
        assert_eq!(crate::grants::started_mode_of(&chat), None, "what it started on is forgotten");

        // Busy: kept, nothing ended, still noted in its old mode, so the
        // next time it is let start it is looked at again.
        crate::grants::started_mode(&chat, RunAuth::Account);
        let looked = end_if_switched(&paths, &settings, &chat, "codex", RunAuth::Api, || true, end).await.unwrap();
        assert!(matches!(looked, crate::grants::Stale::Busy(_)), "{looked:?}");
        assert_eq!(ended.load(Ordering::SeqCst), 1, "a busy one is never ended");
        assert_eq!(crate::grants::started_mode_of(&chat), Some(RunAuth::Account));
        // Idle by the next time: ended.
        let looked = end_if_switched(&paths, &settings, &chat, "codex", RunAuth::Api, || false, end).await.unwrap();
        assert!(matches!(looked, crate::grants::Stale::End(_)));
        assert_eq!(ended.load(Ordering::SeqCst), 2);

        // The same mode as it started in: kept, busy never asked.
        crate::grants::started_mode(&chat, RunAuth::Api);
        let looked = end_if_switched(&paths, &settings, &chat, "codex", RunAuth::Api, || panic!("nothing to end"), end).await.unwrap();
        assert_eq!(looked, crate::grants::Stale::Kept);
        assert_eq!(ended.load(Ordering::SeqCst), 2);
        crate::grants::forget_started(&chat);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// B126 P1-1: a helper on its parent's harness runs in its parent's
    /// mode (on the parent's own account, its account's variables and its
    /// mode's home), new or known with no mode of its own; one on another
    /// harness, or a known one with a mode, is left as it is.
    #[test]
    fn a_helper_on_its_parents_harness_runs_in_its_parents_mode() {
        use crate::engine::RunHook;
        let dir = std::env::temp_dir().join(format!("pill-node-helper-mode-{}", uuid::Uuid::new_v4()));
        let data = dir.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let text = std::fs::read_to_string(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../harnesses/antigravity.json")).unwrap();
        let mut table: pill_proto::wire::HarnessSettings = serde_json::from_str(&text).unwrap();
        table.models.insert("default".into(), "gemini-4-neon".into());
        let order = pill_proto::wire::Settings { id: "s".into(), address: Some("http://127.0.0.1:7422".into()), harnesses: vec![table], ..Default::default() };
        let config = crate::node::Config {
            data: data.clone(),
            hub: "hub".into(),
            key: "a-key".into(),
            node: None,
            engine_port: Some(9),
            engine_feed: "http://127.0.0.1:9".into(),
            heartbeat_ms: 15_000,
            key_file: None,
            stop_grace: Duration::from_secs(1),
            run_taken: Duration::from_secs(5),
            join: None,
        };
        let store = crate::store::Store::open(&data.join("node.sqlite3")).unwrap();
        let shared = crate::node::Shared::open(config, store, order).unwrap();
        let store = &shared.store;
        let paths = shared.config.paths();
        let id = |n: u32| ThreadId::parse(&format!("thr_01JD00000000000000000000{n:02}")).unwrap();
        let parent = id(50);
        let own_folder = |thread: &ThreadId| {
            let folder = crate::harness_tools::thread_own(&paths, thread.as_str());
            std::fs::create_dir_all(&folder).unwrap();
            folder.to_string_lossy().into_owned()
        };
        let agy = |chat: &str| StartAsk { chat: chat.into(), harness: "antigravity".into(), ..ask() };
        let leave = |thread: &ThreadId| HelperGrant { reads_only: Some(false), ..grant(thread) };
        let mut parent_row = new_helper_row(&agy("parent-chat"), &id(49), &leave(&parent), Some(RunAuth::Account));
        parent_row.parent = None;
        parent_row.folder = own_folder(&parent);
        store.add_thread(&parent_row).unwrap();
        let mode_of = |thread: &ThreadId| store.thread(thread).unwrap().unwrap().run_auth;
        let env_of = |chat: &str| shared.before_run("antigravity", Some(chat)).unwrap().env;
        let account_home = crate::settings::mode_home(&paths, "antigravity", RunAuth::Account).unwrap().join(".gemini");

        // New, on the parent's harness: its parent's account.
        let new = id(51);
        let mut row = new_helper_row(&agy("new-chat"), &parent, &leave(&new), parents_mode(store, &parent, "antigravity").unwrap());
        row.folder = own_folder(&new);
        store.add_thread(&row).unwrap();
        store.set_grant(&new, "a-token-of-its-own", None, None).unwrap();
        assert_eq!(mode_of(&new), Some(RunAuth::Account));
        // Known, with no mode of its own yet: takes its parent's.
        let known = id(52);
        let mut row = new_helper_row(&agy("known-chat"), &parent, &leave(&known), None);
        row.folder = own_folder(&known);
        store.add_thread(&row).unwrap();
        store.set_grant(&known, "a-token-of-its-own", None, None).unwrap();
        follow_parents_mode(store, &parent, &known).unwrap();
        assert_eq!(mode_of(&known), Some(RunAuth::Account));
        for chat in ["new-chat", "known-chat"] {
            let env = env_of(chat);
            assert_eq!(std::path::PathBuf::from(&env["GEMINI_HOME"]), account_home, "{chat}: its parent's mode's home");
            assert!(!env.keys().any(|name| name.starts_with("AGY_LLM_GATEWAY_") || name == "AGY_ACP_ENABLE_GATEWAY_AUTH"), "{chat}: on its account, never the gateway: {env:?}");
        }
        // On another harness: no mode of its parent's (the gateway).
        assert_eq!(parents_mode(store, &parent, "claude-code").unwrap(), None);
        let other = id(53);
        store.add_thread(&new_helper_row(&ask(), &parent, &leave(&other), parents_mode(store, &parent, &ask().harness).unwrap())).unwrap();
        follow_parents_mode(store, &parent, &other).unwrap();
        assert_eq!(mode_of(&other), None);
        // Known with a mode of its own (the other one, from before its
        // parent moved): follows its parent.
        let follows = id(54);
        store.add_thread(&new_helper_row(&agy("follows-chat"), &parent, &leave(&follows), Some(RunAuth::Api))).unwrap();
        follow_parents_mode(store, &parent, &follows).unwrap();
        assert_eq!(mode_of(&follows), Some(RunAuth::Account), "follows its parent");
        // A parent through the gateway: its helpers too, the next time each
        // is let start again; one on another harness keeps its own.
        store.set_run_auth(&parent, RunAuth::Api).unwrap();
        assert_eq!(parents_mode(store, &parent, "antigravity").unwrap(), Some(RunAuth::Api));
        for helper in [&known, &follows] {
            follow_parents_mode(store, &parent, helper).unwrap();
            assert_eq!(mode_of(helper), Some(RunAuth::Api), "follows its parent through the gateway");
        }
        store.set_run_auth(&other, RunAuth::Account).unwrap();
        follow_parents_mode(store, &parent, &other).unwrap();
        assert_eq!(mode_of(&other), Some(RunAuth::Account), "another harness's helper keeps its own");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
