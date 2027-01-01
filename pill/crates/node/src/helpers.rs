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
//! A run in a thread that holds its token already (it is at work, or was a
//! moment ago) needs no leave, but the thread that asks may have moved to
//! another machine since: what it left here asks for nothing in its name. So
//! the hub is asked that alone ([`AskerCheck`]), and nothing starts without
//! its word: with no line to the hub the run waits for one, as above. Only a
//! hub whose last welcome did not say it answers this
//! ([`crate::link::Link::hub_checks_askers`]) is not asked, and for a run the
//! token is enough.
//!
//! What a thread's agent does to another's turn without starting one, an
//! answer to what it asks or a stop ([`Act`]), waits for that same word and no
//! more. With a hub that does not give it, it is refused: no token says who may
//! answer or stop another. It is for a thread there is already, and never makes
//! or takes away one. A stop is asked about whether or not the thread holds its
//! token. An answer to one that holds none is refused: no turn of it waits, and
//! the engine would begin one with the answer to a question left open, with no
//! leave.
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
use pill_proto::wire::{AskerCheck, AskerChecked, HelperFrame, HelperGrant, HelperQueued, HelperRefusal, HelperWithdrawn, NodeFrame};
use tokio::sync::oneshot;

use crate::engine::{Act, NotStarted, StartAsk};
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
    /// Whether the chat the run was for is taken away as it is refused: only
    /// where it was made for the run, no thread's when it was asked for, nor
    /// wanted now ([`unwanted`]). Asked once this question is taken out of
    /// those that wait, or it would keep its own chat.
    fn leaves_nothing(&self, node: &Arc<Node>, made: Option<&ThreadId>) -> bool {
        !self.known && unwanted(node, &self.ask.chat, made)
    }

    /// Tell the run that waits that it may not start, and the list of the
    /// thread that asked what its call is told. Its chat goes as
    /// [`Waiting::leaves_nothing`] says.
    fn not_started(self, node: &Arc<Node>, reason: String, made: Option<&ThreadId>) {
        threads::note(node, &self.frame.parent, Note::NotStarted { text: crate::engine::not_started_text(&reason) });
        let leave_nothing = self.leaves_nothing(node, made);
        let _ = self.reply.send(Err(NotStarted { reason, leave_nothing }));
    }
}

/// A run in a thread that holds its token, or an answer to or stop of one,
/// held until the hub says whether the thread that asked still runs here.
struct Checking {
    frame: AskerCheck,
    ask: StartAsk,
    reply: oneshot::Sender<Result<(), NotStarted>>,
}

impl Checking {
    /// Tell the run that waits that it may not start, and the list of the
    /// thread that asked what its call is told. The thread it was for is one
    /// there is already, and stays. Of an answer or a stop the list is told
    /// nothing: it would show it on a call that starts a thread.
    fn not_started(self, node: &Arc<Node>, reason: String) {
        if self.ask.act == Act::Run {
            threads::note(node, &self.frame.parent, Note::NotStarted { text: crate::engine::not_started_text(&reason) });
        }
        let _ = self.reply.send(Err(NotStarted { reason, leave_nothing: false }));
    }
}

/// Whether nothing here wants `chat`: no other run asked for in it waits for
/// the hub's leave or is being let start ([`Helpers::is_open_for`]), and it is
/// no thread's, but for the row a leave that was not taken added (`made`).
/// One that cannot be told is wanted.
fn unwanted(node: &Arc<Node>, chat: &str, made: Option<&ThreadId>) -> bool {
    // The leave first: its row is there before it is no longer being taken.
    !node.helpers.is_open_for(chat)
        && match node.store().thread_id_of_chat(chat) {
            Ok(None) => true,
            Ok(Some(thread)) => made == Some(&thread),
            Err(_) => false,
        }
}

/// The questions the node holds, and the leaves it is taking: under one lock,
/// so a question granted goes from one to the other with nothing between.
#[derive(Default)]
struct Open {
    /// By the id the hub was asked under.
    waiting: HashMap<ThreadId, Waiting>,
    /// By the question's id: several may stand for one thread, as a message
    /// into a running turn waits behind no other.
    checking: HashMap<String, Checking>,
    /// How many of the hub's leaves are being taken for each chat ([`admit`]).
    admitting: HashMap<String, usize>,
}

/// A leave being taken for a run in `chat`, until dropped: the chat may be no
/// thread's yet, and is about to be one's.
struct Admitting<'a> {
    helpers: &'a Helpers,
    chat: String,
}

impl Drop for Admitting<'_> {
    fn drop(&mut self) {
        let mut open = self.helpers.open();
        if let Some(count) = open.admitting.get_mut(&self.chat) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                open.admitting.remove(&self.chat);
            }
        }
    }
}

pub struct Helpers {
    open: Mutex<Open>,
    asked: AtomicU64,
}

impl Helpers {
    pub fn new() -> Self {
        Self { open: Mutex::default(), asked: AtomicU64::new(0) }
    }

    fn open(&self) -> std::sync::MutexGuard<'_, Open> {
        self.open.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The questions still open, to be asked again after a reconnect.
    pub fn waiting(&self) -> Vec<HelperFrame> {
        let mut frames: Vec<HelperFrame> = self.open().waiting.values().map(|waiting| waiting.frame.clone()).collect();
        frames.sort_by_key(|frame| frame.at);
        frames
    }

    /// Every question still open, as it is asked again after a reconnect.
    pub fn ask_again(&self) -> Vec<NodeFrame> {
        let mut checks: Vec<AskerCheck> = self.open().checking.values().map(|checking| checking.frame.clone()).collect();
        checks.sort_by_key(|frame| frame.at);
        self.waiting().into_iter().map(NodeFrame::Helper).chain(checks.into_iter().map(NodeFrame::AskerCheck)).collect()
    }

    /// Take a question out. With `n`, only that very question: the time
    /// limit's own take.
    fn take(&self, helper: &ThreadId, n: Option<u64>) -> Option<Waiting> {
        let waiting = &mut self.open().waiting;
        if n.is_some_and(|n| waiting.get(helper).is_none_or(|open| open.n != n)) {
            return None;
        }
        waiting.remove(helper)
    }

    /// Take a question out as the hub grants it, its chat counted as one a
    /// leave is being taken for from that same moment.
    fn take_for_grant(&self, helper: &ThreadId) -> Option<(Waiting, Admitting<'_>)> {
        let mut open = self.open();
        let waiting = open.waiting.remove(helper)?;
        let chat = waiting.ask.chat.clone();
        *open.admitting.entry(chat.clone()).or_default() += 1;
        Some((waiting, Admitting { helpers: self, chat }))
    }

    /// Whether a run in `chat` waits for the hub's leave, or its leave is
    /// being taken, now: looked at under one lock, so one going from the first
    /// to the second is never missed.
    fn is_open_for(&self, chat: &str) -> bool {
        let open = self.open();
        open.admitting.contains_key(chat) || open.waiting.values().any(|waiting| waiting.ask.chat == chat)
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

/// Why a run is refused where who asks for it is no thread the node knows.
pub(crate) const ASKER_UNKNOWN: &str = "the thread that asked is not one the hub knows";

/// Why an answer is refused where the thread it is for holds no token.
const NOT_WAITING: &str = "no turn of that thread runs now, so none waits for an answer: send it a message instead";
/// Why an answer or a stop is refused where its chat is no thread's here.
const NO_THREAD: &str = "it is not a thread of this machine's node";
/// Why an answer or a stop is refused where the hub is one from before
/// [`AskerCheck`].
const HUB_FROM_BEFORE: &str = "this machine's hub is too old to say whether the thread that asked still runs here: it can be done once the hub is updated";

/// Why `act`, no run, is refused where its thread has nothing for it: no turn
/// that waits for an answer, or for a stop no row.
fn nothing_there(act: Act) -> &'static str {
    if act == Act::Stop { NO_THREAD } else { NOT_WAITING }
}

/// Ask the hub whether a run may start, or what else one thread's agent does
/// in another may go ahead.
fn asked(node: &Arc<Node>, question: Question) {
    let Question { ask, reply } = question;
    let known = match node.store().thread_id_of_chat(&ask.chat) {
        Ok(known) => known,
        // It may well be a thread's: refused, and never taken away for it.
        Err(err) => {
            tracing::warn!(chat = %ask.chat, error = %format!("{err:#}"), "a run one thread starts in another is refused: whether that one is a thread here could not be read");
            let _ = reply.send(Err(NotStarted { reason: format!("this machine's node could not read whether it has the thread asked for ({err:#})"), leave_nothing: false }));
            return;
        }
    };
    // Looks at the questions held: never called with them locked.
    let act = ask.act;
    let refuse = |reason: &str| NotStarted { reason: reason.to_owned(), leave_nothing: act == Act::Run && known.is_none() && unwanted(node, &ask.chat, None) };
    let Ok(Some(parent)) = node.store().thread_id_of_chat(&ask.asking) else {
        let _ = reply.send(Err(refuse(ASKER_UNKNOWN)));
        return;
    };
    // Never asked of the hub: no leave of its would let it run here.
    let isolated = node.shared.isolated_or_under_isolated(&parent);
    if let Some(why) = node.shared.start_refusal_as(&isolated, known.as_ref()) {
        tracing::info!(asked_by = %parent, reason = %why, "a run one thread starts in another is refused before the hub is asked");
        let _ = reply.send(Err(refuse(&why)));
        return;
    }
    if let Some(thread) = &known {
        match node.store().thread(thread) {
            Ok(Some(row)) if row.token.is_some() || act == Act::Stop => return check(node, ask, thread.clone(), parent, isolated.ok(), reply),
            Ok(_) if act == Act::Run => {}
            Ok(_) => {
                let _ = reply.send(Err(refuse(nothing_there(act))));
                return;
            }
            Err(err) => {
                tracing::warn!(%thread, error = %format!("{err:#}"), "a run one thread starts in another is refused: whether that one holds its token could not be read");
                let _ = reply.send(Err(refuse(&format!("this machine's node could not read the thread asked for ({err:#})"))));
                return;
            }
        }
    } else if act != Act::Run {
        let _ = reply.send(Err(refuse(NO_THREAD)));
        return;
    }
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
        // A cloud sandbox runs none, and is no machine the hub could place one
        // on. The line leaves it out to a hub that does not read it
        // ([`crate::link::Link::hub_reads_helper_in_vm`]).
        in_vm: isolated.ok().filter(|_| !node.shared.in_sandbox()),
    };
    let n = node.helpers.asked.fetch_add(1, Ordering::AcqRel) + 1;
    {
        let mut open = node.helpers.open();
        if open.waiting.contains_key(&proposed) {
            drop(open);
            let _ = reply.send(Err(refuse("another run of this thread is already waiting for the hub's leave")));
            return;
        }
        open.waiting.insert(proposed.clone(), Waiting { n, frame: frame.clone(), ask, known: known.is_some(), reply });
    }
    node.link.send(NodeFrame::Helper(frame));

    let wait = Duration::from_millis(node.shared.settings().helper_wait_ms.unwrap_or(DEFAULT_WAIT_MS));
    let node = node.clone();
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        if let Some(waiting) = node.helpers.take(&proposed, Some(n)) {
            tracing::warn!(thread = %proposed, "the hub did not say in time whether a thread may start");
            waiting.not_started(&node, format!("the hub did not say within {} seconds whether it may start", wait.as_secs().max(1)), None);
        }
    });
}

/// Ask the hub whether `parent` still runs here, before the run it asks for in
/// `thread`, which holds its token, or its answer to or stop of it. Not asked
/// of a hub that does not answer it ([`hub_welcomed`]).
fn check(node: &Arc<Node>, ask: StartAsk, thread: ThreadId, parent: ThreadId, isolated: Option<bool>, reply: oneshot::Sender<Result<(), NotStarted>>) {
    let at = now_ms();
    let id = format!("asker:{at}:{}", node.helpers.asked.fetch_add(1, Ordering::AcqRel) + 1);
    let frame = AskerCheck { id, thread, parent, at, in_vm: isolated.filter(|_| !node.shared.in_sandbox()) };
    hold(node, Checking { frame, ask, reply }, || node.link.hub_checks_askers());
}

/// Hold what is asked for until the hub's word of who asks, and ask for that
/// word. `answers` looks at whether the hub gives any
/// ([`crate::link::Link::hub_checks_askers`]).
fn hold(node: &Arc<Node>, checking: Checking, answers: impl FnOnce() -> Option<bool>) {
    let frame = checking.frame.clone();
    node.helpers.open().checking.insert(frame.id.clone(), checking);
    // Its time runs from here, whatever comes of it below: none is ever held
    // with no end.
    no_word_in_time(node, frame.id.clone());
    // Looked at once it is held: a welcome that says otherwise from here on
    // finds it among those it lets go ([`hub_welcomed`]). One still held after
    // that is asked: a hub that answers welcomed the node between the two looks.
    if answers() == Some(false) {
        hub_welcomed(node);
        if !node.helpers.open().checking.contains_key(&frame.id) {
            return;
        }
    }
    node.link.send(NodeFrame::AskerCheck(frame));
}

/// Refuse the run held under `id` if the hub has not said in time whether the
/// thread that asked still runs here.
fn no_word_in_time(node: &Arc<Node>, id: String) {
    let wait = Duration::from_millis(node.shared.settings().helper_wait_ms.unwrap_or(DEFAULT_WAIT_MS));
    let node = node.clone();
    tokio::spawn(async move {
        tokio::time::sleep(wait).await;
        let late = node.helpers.open().checking.remove(&id);
        if let Some(checking) = late {
            tracing::warn!(thread = %checking.frame.thread, asked_by = %checking.frame.parent, "the hub did not say in time whether the thread that asked still runs here");
            let may = if checking.ask.act == Act::Run { "it may start" } else { "the thread that asked still runs on this machine" };
            checking.not_started(&node, format!("the hub did not say within {} seconds whether {may}", wait.as_secs().max(1)));
        }
    });
}

/// The hub has said whether the thread that asked still runs here.
pub fn checked(node: &Arc<Node>, said: AskerChecked) {
    let Some(checking) = node.helpers.open().checking.remove(&said.id) else {
        tracing::debug!(id = %said.id, "nothing waits for the hub's word of who asked: it was given before, or not in time");
        return;
    };
    if said.ok {
        return go_on(node, checking);
    }
    let reason = said.reason.trim();
    tracing::info!(thread = %checking.frame.thread, asked_by = %checking.frame.parent, %reason, act = ?checking.ask.act, "the hub does not allow what one thread asks for in another");
    checking.not_started(node, if reason.is_empty() { "the hub did not allow it".to_owned() } else { reason.to_owned() });
}

/// A hub has welcomed the node. One that does not answer who may ask is asked
/// nothing: a run that waited for its word goes on by the token its thread
/// holds, as with any hub from before. An answer or a stop is refused: nothing
/// else says that the thread that asks has not moved.
pub fn hub_welcomed(node: &Arc<Node>) {
    if node.link.hub_checks_askers() != Some(false) {
        return;
    }
    let held: Vec<Checking> = node.helpers.open().checking.drain().map(|(_, checking)| checking).collect();
    for checking in held {
        if checking.ask.act == Act::Run {
            go_on(node, checking);
        } else {
            tracing::info!(thread = %checking.frame.thread, asked_by = %checking.frame.parent, act = ?checking.ask.act, "refused: the hub does not say who may ask for it");
            checking.not_started(node, HUB_FROM_BEFORE.to_owned());
        }
    }
}

/// Let a run go on in a thread that held its token when it was asked for, as
/// things are now: that thread, or the one that asks, may be kept off this
/// machine by an Isolated VM since, and the token may be gone, its turn over
/// while the hub was asked. Then the run needs leave like any other, and an
/// answer comes too late. A stop needs no token.
fn go_on(node: &Arc<Node>, checking: Checking) {
    let (thread, parent) = (checking.frame.thread.clone(), checking.frame.parent.clone());
    // First: a run refused here keeps the token no longer than it was.
    if let Some(why) = node.shared.start_refusal(&parent, Some(&thread)) {
        return checking.not_started(node, why);
    }
    // Before the token is looked at: from here it is kept a while, so the run
    // finds it, or the turn an answer begins. A stop begins none.
    let act = checking.ask.act;
    let _kept = (act != Act::Stop).then(|| node.threads.giving(&thread));
    match node.store().thread(&thread) {
        Ok(Some(row)) if (row.token.is_some() || act == Act::Stop) && row.chat == checking.ask.chat => {
            let _ = checking.reply.send(Ok(()));
        }
        Ok(_) if act != Act::Run => checking.not_started(node, nothing_there(act).to_owned()),
        Ok(_) => asked(node, Question { ask: checking.ask, reply: checking.reply }),
        Err(err) => checking.not_started(node, format!("this machine's node could not read the thread asked for ({err:#})")),
    }
}

/// The hub allows the run: make the thread's row, or give the one it has
/// its token, and let the run go on.
pub async fn granted(node: &Arc<Node>, grant: HelperGrant) -> anyhow::Result<()> {
    let Some((waiting, admitting)) = node.helpers.take_for_grant(&grant.helper) else {
        anyhow::bail!("nothing waits for leave under {}: it was answered before, or not in time", grant.helper);
    };
    let admitted = admit(node, &waiting, &grant).await;
    // Taken, its row is kept by now. Not taken, its own chat goes below,
    // unless another leave is being taken for it.
    drop(admitting);
    match admitted {
        Ok(()) => {
            let _ = waiting.reply.send(Ok(()));
            Ok(())
        }
        Err(err) => {
            waiting.not_started(node, format!("this machine could not take the hub's leave: {err:#}"), Some(&grant.thread));
            Err(err)
        }
    }
}

async fn admit(node: &Arc<Node>, waiting: &Waiting, grant: &HelperGrant) -> anyhow::Result<()> {
    anyhow::ensure!(!grant.token.trim().is_empty(), "the hub's leave holds no token");
    let (ask, parent) = (&waiting.ask, &waiting.frame.parent);
    // Asked again, before anything is written: a thread may have come to run
    // in an Isolated VM while the hub was asked, and the chat to be another
    // thread's, or one that does not read.
    let now = node.store().thread_id_of_chat(&ask.chat)?;
    anyhow::ensure!(now.as_ref() == waiting.known.then_some(&waiting.frame.thread), "the thread asked for is not the one the hub was asked about any more");
    if let Some(why) = node.shared.start_refusal(parent, waiting.known.then_some(&waiting.frame.thread)) {
        anyhow::bail!(why);
    }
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
        // (What is above it is still asked as it runs: [`crate::node::Shared::before_run`].)
        node.shared.vm.made(row.thread.as_str());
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
/// no token on the row: for a thread that holds one the hub is asked only
/// whether the asker still runs here ([`check`]), so a token left behind
/// would let the agent's next try run with no leave, perhaps still writable.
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
    waiting.not_started(node, if reason.is_empty() { "the hub did not allow it".to_owned() } else { reason.to_owned() }, None);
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
    open.not_started(node, format!("{why}; it was not queued"), None);
    Ok(())
}

/// What the hub is told when a queued thread is withdrawn.
const QUEUED_WITHDRAWN: &str = "the turn that asked holds room of its own and does not wait for room";

/// Why what a turn asked for and has no answer to is asked no longer.
const ASKER_ENDED: &str = "the turn that asked for it ended first";

/// A thread's turn has ended. Whatever it asked to start and has no answer
/// for is asked no longer: nothing is left to take the answer. The hub is
/// told, so it does not keep a place for a thread that will not come.
pub fn turn_ended(node: &Arc<Node>, parent: &ThreadId) {
    let (gone, unchecked) = {
        let mut open = node.helpers.open();
        let asked: Vec<ThreadId> = open.waiting.iter().filter(|(_, open)| &open.frame.parent == parent).map(|(helper, _)| helper.clone()).collect();
        let gone: Vec<Waiting> = asked.iter().filter_map(|helper| open.waiting.remove(helper)).collect();
        let asked: Vec<String> = open.checking.iter().filter(|(_, open)| &open.frame.parent == parent).map(|(id, _)| id.clone()).collect();
        let unchecked: Vec<Checking> = asked.iter().filter_map(|id| open.checking.remove(id)).collect();
        (gone, unchecked)
    };
    // The hub keeps nothing of these: it is told nothing.
    for open in unchecked {
        let _ = open.reply.send(Err(NotStarted { reason: ASKER_ENDED.to_owned(), leave_nothing: false }));
    }
    for open in gone {
        let reason = ASKER_ENDED.to_owned();
        tracing::info!(thread = %open.frame.thread, asked_by = %parent, "a thread that waited for the hub's leave is asked for no longer");
        node.link.send(NodeFrame::HelperWithdrawn(HelperWithdrawn {
            helper: open.frame.thread.clone(),
            parent: parent.clone(),
            reason: reason.clone(),
            at: now_ms(),
        }));
        let leave_nothing = open.leaves_nothing(node, None);
        let _ = open.reply.send(Err(NotStarted { reason, leave_nothing }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::wire::AskBefore;

    fn ask() -> StartAsk {
        StartAsk {
            act: Act::Run,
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

    /// What the hub is asked says where the thread that asks is, as the node
    /// found it when it let the question by: on the machine. Nothing is said in
    /// a cloud sandbox, and one in a VM, under one, or whose line does not read
    /// is refused here, the hub asked nothing.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_question_says_its_asker_is_on_the_machine_and_none_is_asked_from_a_vm() {
        let place = crate::node::test_node::Place::new("helper-in-vm");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let under = place.thread(node.store(), "under", Some(&asker));
        let put = |chat: &str, asking: &str| {
            let (reply, answer) = oneshot::channel();
            asked(&node, Question { ask: StartAsk { chat: chat.into(), asking: asking.into(), ..ask() }, reply });
            answer
        };
        let _bare = put("bare", &asker.chat);
        assert_eq!(node.helpers.waiting().iter().map(|frame| (&frame.parent, frame.in_vm)).collect::<Vec<_>>(), [(&asker.thread, Some(false))]);

        node.shared.vm.keep_in(asker.thread.as_str()).unwrap();
        for row in [&asker, &under] {
            let refused = put("from-a-vm", &row.chat).await.unwrap().unwrap_err();
            assert!(refused.reason.contains("Isolated VM"), "{}: {}", row.title, refused.reason);
        }
        node.shared.vm.let_out(asker.thread.as_str()).unwrap();
        assert_eq!(node.store().hold_db_for_test().execute("UPDATE threads SET parent = thread WHERE thread = ?1", [under.thread.as_str()]).unwrap(), 1);
        put("not-told", &under.chat).await.unwrap().unwrap_err();
        assert_eq!(node.helpers.waiting().len(), 1, "the hub is asked nothing of those");

        node.shared.set_gateway_override(Some("http://127.0.0.1:9".into()));
        let _sandboxed = put("sandboxed", &asker.chat);
        let mut said: Vec<_> = node.helpers.waiting().into_iter().map(|frame| frame.in_vm).collect();
        said.sort();
        assert_eq!(said, [None, Some(false)], "nothing is said in a cloud sandbox");
        node.engine.shutdown().await;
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

    /// A question of the engine's door for `chat`, asked by `asking`, given
    /// to the node; and where its answer comes.
    fn put(node: &Arc<Node>, asking: &str, chat: &str) -> oneshot::Receiver<Result<(), NotStarted>> {
        put_act(node, Act::Run, asking, chat)
    }

    /// The same, of whatever `act` is.
    fn put_act(node: &Arc<Node>, act: Act, asking: &str, chat: &str) -> oneshot::Receiver<Result<(), NotStarted>> {
        let (reply, answer) = oneshot::channel();
        asked(node, Question { ask: StartAsk { act, chat: chat.into(), asking: asking.into(), ..ask() }, reply });
        answer
    }

    /// The questions held of who asks.
    fn checks(node: &Arc<Node>) -> Vec<AskerCheck> {
        node.helpers.ask_again().into_iter().filter_map(|frame| if let NodeFrame::AskerCheck(asked) = frame { Some(asked) } else { None }).collect()
    }

    fn said(id: &str, ok: bool, reason: &str) -> AskerChecked {
        AskerChecked { id: id.into(), ok, reason: reason.into() }
    }

    /// A run in a thread that holds its token waits for the hub's word that the
    /// one that asks still runs here, whether or not the hub was ever heard
    /// from: each by itself, and with no yes it does not start.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_token_held_starts_no_run_until_the_hub_says_its_asker_runs_here() {
        let place = crate::node::test_node::Place::new("asker-check");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let token = || node.store().thread(&helper.thread).unwrap().unwrap().token;
        for heard in [None, Some(true)] {
            if let Some(on) = heard {
                node.link.set_hub_checks_askers(on);
            }
            // Two at once, as two messages into one running turn.
            let (mut first, second) = (put(&node, &asker.chat, &helper.chat), put(&node, &asker.chat, &helper.chat));
            let asked = checks(&node);
            assert_eq!(asked.iter().map(|asked| (&asked.thread, &asked.parent, asked.in_vm)).collect::<Vec<_>>(), [(&helper.thread, &asker.thread, Some(false)); 2], "{heard:?}");
            assert!(node.helpers.waiting().is_empty(), "no leave is asked for");
            assert!(first.try_recv().is_err(), "{heard:?}: it started unasked");

            let order: Vec<String> = asked.into_iter().map(|asked| asked.id).collect();
            checked(&node, said("of-no-question", true, ""));
            assert_eq!(checks(&node).len(), 2, "an answer to another question");
            checked(&node, said(&order[0], false, " it moved "));
            checked(&node, said(&order[0], true, ""));
            checked(&node, said(&order[1], true, ""));
            // Both may be asked in one moment, so either may be the first held.
            let mut told = [first.await.unwrap(), second.await.unwrap()];
            told.sort_by_key(|told| told.is_ok());
            let [Err(refused), Ok(())] = told else { panic!("{heard:?}: one refused and one let go: {told:?}") };
            assert_eq!((refused.reason.as_str(), refused.leave_nothing), ("it moved", false));
            assert_eq!(token().as_deref(), Some("a-token"), "its token stays");

            // No word in time is a no.
            node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: Some(20), ..node.shared.raw_settings() });
            let late = tokio::time::timeout(Duration::from_secs(20), put(&node, &asker.chat, &helper.chat)).await.expect("it was never told");
            assert!(late.unwrap().expect_err("nothing was said").reason.contains("did not say within"));
            node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: None, ..node.shared.raw_settings() });
        }

        // An answer that says nothing is a no.
        let bare = put(&node, &asker.chat, &helper.chat);
        let [asked] = checks(&node).try_into().expect("one question");
        checked(&node, serde_json::from_value(serde_json::json!({ "id": asked.id })).unwrap());
        bare.await.unwrap().expect_err("no yes was said");
        // So is the end of the turn that asked: another's question stands.
        let beside = place.thread(node.store(), "beside", None);
        let (ended, stands) = (put(&node, &asker.chat, &helper.chat), put(&node, &beside.chat, &helper.chat));
        turn_ended(&node, &asker.thread);
        assert_eq!(ended.await.unwrap().expect_err("its turn ended").reason, ASKER_ENDED);
        let [asked] = checks(&node).try_into().expect("the other's");
        checked(&node, said(&asked.id, true, ""));
        stands.await.unwrap().expect("asked by a thread whose turn goes on");
        node.engine.shutdown().await;
    }

    /// An answer to what another thread asks, and a stop of its turn, wait for
    /// the same word as a run in one that holds its token, and nothing else of
    /// a run's: no leave is asked for, no thread made or taken away, and the
    /// list of the thread that asked shows no thread that was not started.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_and_a_stop_wait_for_the_hubs_word_on_who_asks() {
        let place = crate::node::test_node::Place::new("asker-check-acts");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let rested = place.thread(node.store(), "rested", Some(&asker));
        node.store().clear_token(&rested.thread).unwrap();
        let clears = || node.threads.clear_token_unless_giving(&helper.thread, || Ok(())).unwrap();
        node.link.set_hub_checks_askers(true);
        for act in [Act::Stop, Act::Answer] {
            let (mut no, mut yes) = (put_act(&node, act, &asker.chat, &helper.chat), put_act(&node, act, &asker.chat, &helper.chat));
            let asked = checks(&node);
            assert_eq!(asked.iter().map(|asked| (&asked.thread, &asked.parent, asked.in_vm)).collect::<Vec<_>>(), [(&helper.thread, &asker.thread, Some(false)); 2], "{act:?}");
            let order: Vec<String> = asked.into_iter().map(|asked| asked.id).collect();
            assert!(no.try_recv().is_err() && yes.try_recv().is_err(), "{act:?}: it went ahead unasked");
            checked(&node, said(&order[0], false, "it moved"));
            checked(&node, said(&order[1], true, ""));
            // Both may be asked in one moment, so either may be the first held.
            let mut told = [no.await.unwrap(), yes.await.unwrap()];
            told.sort_by_key(|told| told.is_ok());
            let [Err(refused), Ok(())] = told else { panic!("{act:?}: one refused and one let go: {told:?}") };
            assert_eq!((refused.reason.as_str(), refused.leave_nothing), ("it moved", false), "{act:?}");

            // Of an answer let go, the turn it may begin finds the token; a
            // stop keeps none.
            assert_eq!(clears(), act == Act::Stop, "{act:?}");
            assert_eq!(node.store().hold_db_for_test().execute("UPDATE threads SET token = 'a-token' WHERE thread = ?1", [helper.thread.as_str()]).unwrap(), 1);

            // No word in time is a no, and says of what.
            node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: Some(20), ..node.shared.raw_settings() });
            let late = tokio::time::timeout(Duration::from_secs(20), put_act(&node, act, &asker.chat, &helper.chat)).await.expect("it was never told");
            let why = late.unwrap().expect_err("nothing was said").reason;
            assert!(why.contains("did not say within") && why.contains("still runs on this machine"), "{act:?}: {why}");
            node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: None, ..node.shared.raw_settings() });

            // The end of the turn that asked is a no.
            let ended = put_act(&node, act, &asker.chat, &helper.chat);
            turn_ended(&node, &asker.thread);
            assert_eq!(ended.await.unwrap().expect_err("its turn ended").reason, ASKER_ENDED, "{act:?}");

            // From an Isolated VM, for no thread there is, or from none the
            // node knows, it is refused with nothing asked.
            node.shared.vm.keep_in(asker.thread.as_str()).unwrap();
            let refused = put_act(&node, act, &asker.chat, &helper.chat).await.unwrap().expect_err("it asks from a VM");
            assert!(refused.reason.contains("Isolated VM") && !refused.leave_nothing, "{act:?}: {refused:?}");
            assert!(!refused.reason.contains("run on this machine"), "{act:?}: it asked for no run: {}", refused.reason);
            node.shared.vm.let_out(asker.thread.as_str()).unwrap();
            for (asking, chat, why) in [(asker.chat.as_str(), "chat-of-no-thread", NO_THREAD), ("chat-of-no-thread", helper.chat.as_str(), ASKER_UNKNOWN)] {
                let refused = put_act(&node, act, asking, chat).await.unwrap().expect_err("one of the two is no thread");
                assert_eq!((refused.reason.as_str(), refused.leave_nothing), (why, false), "{act:?}");
            }
            assert!(checks(&node).is_empty(), "{act:?}");
        }

        // A thread that holds no token has no turn that waits for an answer,
        // and one would begin it a turn with no leave. Stopping it is asked
        // about all the same: messages may wait in it.
        let refused = put_act(&node, Act::Answer, &asker.chat, &rested.chat).await.unwrap().expect_err("nothing waits");
        assert_eq!((refused.reason.as_str(), refused.leave_nothing), (NOT_WAITING, false));
        assert!(checks(&node).is_empty(), "the hub was asked");
        let stop = put_act(&node, Act::Stop, &asker.chat, &rested.chat);
        let [asked] = checks(&node).try_into().expect("one question");
        checked(&node, said(&asked.id, true, ""));
        stop.await.unwrap().expect("the hub said yes");

        // So too where the token went while the hub was asked.
        let (late, stop) = (put_act(&node, Act::Answer, &asker.chat, &helper.chat), put_act(&node, Act::Stop, &asker.chat, &helper.chat));
        node.store().clear_token(&helper.thread).unwrap();
        for asked in checks(&node) {
            checked(&node, said(&asked.id, true, ""));
        }
        assert_eq!(late.await.unwrap().expect_err("its turn is over").reason, NOT_WAITING);
        stop.await.unwrap().expect("a stop needs no token");
        assert!(node.helpers.waiting().is_empty(), "no leave is asked for, for any of them");
        node.engine.shutdown().await;
    }

    /// With a hub that does not say who may ask, an answer and a stop are
    /// refused, asked for with it there or its line down (what it last said
    /// stands), and so is one held as such a hub takes over from one that
    /// answers. Nothing is asked of it. A run goes on by its thread's token.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_and_a_stop_are_refused_with_a_hub_that_does_not_say_who_asks() {
        let place = crate::node::test_node::Place::new("asker-check-before");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let told = |answer: oneshot::Receiver<Result<(), NotStarted>>| async move { tokio::time::timeout(Duration::from_secs(20), answer).await.expect("it was never told").unwrap() };
        let refused = |act: Act, told: Result<(), NotStarted>| {
            let refused = told.expect_err("it went ahead with no word of who asks");
            assert_eq!((refused.reason.as_str(), refused.leave_nothing), (HUB_FROM_BEFORE, false), "{act:?}");
        };
        // Held before any hub was heard from, and from one that answers.
        for before in [None, Some(true)] {
            if let Some(on) = before {
                node.link.set_hub_checks_askers(on);
            }
            let held = [Act::Answer, Act::Stop, Act::Run].map(|act| (act, put_act(&node, act, &asker.chat, &helper.chat)));
            assert_eq!(checks(&node).len(), 3, "{before:?}");
            node.link.set_hub_checks_askers(false);
            hub_welcomed(&node);
            for (act, answer) in held {
                match act {
                    Act::Run => told(answer).await.expect("the token is enough for a run"),
                    _ => refused(act, told(answer).await),
                }
            }
            assert!(checks(&node).is_empty(), "{before:?}");
        }
        while node.link.next_loose(&node.shared.tools).is_some() {}
        for act in [Act::Answer, Act::Stop] {
            refused(act, told(put_act(&node, act, &asker.chat, &helper.chat)).await);
        }
        told(put(&node, &asker.chat, &helper.chat)).await.expect("the token is enough for a run");
        assert!(checks(&node).is_empty() && node.link.next_loose(&node.shared.tools).is_none(), "the hub was asked");
        assert_eq!(node.store().thread(&helper.thread).unwrap().unwrap().token.as_deref(), Some("a-token"), "its token stays");
        node.engine.shutdown().await;
    }

    /// A stop of a thread whose row is gone is told so, not that no turn of it
    /// waits for an answer; both where it is asked and where it is let go.
    #[test]
    fn a_stop_is_never_told_that_nothing_waits_for_an_answer() {
        assert_eq!((nothing_there(Act::Stop), nothing_there(Act::Answer)), (NO_THREAD, NOT_WAITING));
    }

    /// What the hub said yes to is looked at again as it is let go: a thread
    /// that lost its token meanwhile needs leave, and none starts where an
    /// Isolated VM keeps it out by now.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_the_hub_said_yes_to_starts_only_as_things_are_by_then() {
        let place = crate::node::test_node::Place::new("asker-check-late");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));

        let isolated = put(&node, &asker.chat, &helper.chat);
        let [asked] = checks(&node).try_into().expect("one question");
        node.shared.vm.keep_in(asker.thread.as_str()).unwrap();
        checked(&node, said(&asked.id, true, ""));
        assert!(isolated.await.unwrap().expect_err("its asker is in a VM").reason.contains("Isolated VM"));
        assert!(node.threads.clear_token_unless_giving(&helper.thread, || Ok(())).unwrap(), "a run refused keeps the token no longer");
        node.shared.vm.let_out(asker.thread.as_str()).unwrap();

        let goes = put(&node, &asker.chat, &helper.chat);
        let [asked] = checks(&node).try_into().expect("one question");
        checked(&node, said(&asked.id, true, ""));
        goes.await.unwrap().expect("nothing keeps it out");
        assert!(!node.threads.clear_token_unless_giving(&helper.thread, || Ok(())).unwrap(), "one let go finds the token still there");

        let mut over = put(&node, &asker.chat, &helper.chat);
        let [asked] = checks(&node).try_into().expect("one question");
        node.store().clear_token(&helper.thread).unwrap();
        checked(&node, said(&asked.id, true, ""));
        assert!(over.try_recv().is_err(), "it started with no token");
        let [leave] = node.helpers.waiting().try_into().expect("its leave is asked for");
        assert_eq!((&leave.thread, &leave.parent), (&helper.thread, &asker.thread));
        assert!(checks(&node).is_empty());
        node.engine.shutdown().await;
    }

    /// A hub that answers welcomes the node in the moment between the look that
    /// finds the last one did not and the letting go of what waits: the run is
    /// asked of the new hub, and refused with no word in time, never held on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_held_as_a_hub_that_answers_takes_over_is_asked_and_has_an_end() {
        let place = crate::node::test_node::Place::new("asker-check-flip");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let helper = place.thread(node.store(), "helper", Some(&asker));
        let held = |id: &str, wait: Option<u64>| {
            node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: wait, ..node.shared.raw_settings() });
            node.link.set_hub_checks_askers(false);
            let (reply, answer) = oneshot::channel();
            let frame = AskerCheck { id: id.into(), thread: helper.thread.clone(), parent: asker.thread.clone(), at: now_ms(), in_vm: None };
            let ask = StartAsk { chat: helper.chat.clone(), asking: asker.chat.clone(), ..ask() };
            hold(&node, Checking { frame, ask, reply }, || {
                let looked = node.link.hub_checks_askers();
                node.link.set_hub_checks_askers(true);
                hub_welcomed(&node);
                looked
            });
            answer
        };
        let sent = || match node.link.next_loose(&node.shared.tools) {
            Some(NodeFrame::AskerCheck(asked)) => Some(asked.id),
            other => panic!("not the question: {other:?}"),
        };

        let answered = held("answered", None);
        assert_eq!(sent().as_deref(), Some("answered"));
        checked(&node, said("answered", true, ""));
        answered.await.unwrap().expect("the new hub said yes");

        let late = tokio::time::timeout(Duration::from_secs(20), held("late", Some(20))).await.expect("it was held with no end");
        assert!(late.unwrap().expect_err("nothing was said").reason.contains("did not say within"));
        assert_eq!(sent().as_deref(), Some("late"));
        assert!(checks(&node).is_empty());

        // With no such welcome it goes on by its token, and nothing is asked.
        node.link.set_hub_checks_askers(false);
        put(&node, &asker.chat, &helper.chat).await.unwrap().expect("a hub from before");
        assert!(node.link.next_loose(&node.shared.tools).is_none(), "it was asked");
        node.engine.shutdown().await;
    }

    /// A run asked for from an Isolated VM, or from any depth under one, or
    /// for a bare helper under one, is refused with nothing asked of the hub.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_asked_for_from_an_isolated_vm_is_never_asked_of_the_hub() {
        let place = crate::node::test_node::Place::new("asked");
        let node = place.node().await;
        let parent = place.thread(node.store(), "parent", None);
        let helper = place.thread(node.store(), "helper", Some(&parent));
        let deeper = place.thread(node.store(), "deeper", Some(&helper));
        let other = place.thread(node.store(), "other", None);
        node.shared.vm.keep_in(parent.thread.as_str()).unwrap();
        // Who asks, for which chat, and whether that chat is a thread already.
        for (asking, chat, known) in [
            (&parent, "chat-new", false),
            (&helper, "chat-new", false),
            (&deeper, "chat-new", false),
            (&parent, other.chat.as_str(), true),
            (&deeper, other.chat.as_str(), true),
            (&other, helper.chat.as_str(), true),
            (&other, deeper.chat.as_str(), true),
        ] {
            let refused = put(&node, &asking.chat, chat).await.unwrap().expect_err("it was let start");
            assert!(refused.reason.contains("Isolated VM"), "{} for {chat}: {}", asking.title, refused.reason);
            assert_eq!(refused.leave_nothing, !known, "{} for {chat}", asking.title);
        }
        // What cannot be told is refused as well.
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = 'no thread' WHERE thread = ?1", [other.thread.as_str()]).unwrap();
        let refused = put(&node, &other.chat, "chat-new").await.unwrap().expect_err("it was let start");
        assert!(refused.leave_nothing && refused.reason.contains("could not read"), "{}", refused.reason);
        node.store().hold_db_for_test().execute("UPDATE threads SET parent = NULL WHERE thread = ?1", [other.thread.as_str()]).unwrap();
        assert_eq!(node.helpers.asked.load(Ordering::Acquire), 0, "the hub was asked");
        assert!(node.helpers.waiting().is_empty());

        // Outside any, and for a helper in a VM of its own, the hub is asked.
        node.shared.vm.keep_in(helper.thread.as_str()).unwrap();
        let _new = put(&node, &other.chat, "chat-new");
        let _own_vm = put(&node, &other.chat, &helper.chat);
        assert_eq!(node.helpers.asked.load(Ordering::Acquire), 2);
        // The one that holds its token, only of who asks.
        assert!(matches!(node.helpers.ask_again().as_slice(), [NodeFrame::Helper(_), NodeFrame::AskerCheck(asked)] if asked.thread == helper.thread));
        node.engine.shutdown().await;
    }

    /// The thread that asked came to run in an Isolated VM while the hub was
    /// asked: its leave is not taken. Nothing is written, new helper or known,
    /// and the run that waits is told.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_leave_that_comes_once_its_asker_is_isolated_is_not_taken() {
        let place = crate::node::test_node::Place::new("late-leave");
        let node = place.node().await;
        let parent = place.thread(node.store(), "parent", None);
        let outside = place.thread(node.store(), "outside", None);
        let known = ThreadRow { thread: node.new_id(), chat: "chat-known".into(), parent: Some(parent.thread.clone()), token: None, ..parent.clone() };
        node.store().add_thread(&known).unwrap();
        let table: pill_proto::wire::HarnessSettings = serde_json::from_str(include_str!("../../../harnesses/codex.json")).unwrap();
        // Asked for a new thread and a known one by the parent, and for the
        // known one by a thread that stays outside.
        for (asking, chat) in [(&parent, "chat-new"), (&parent, "chat-known"), (&outside, "chat-known")] {
            let answer = put(&node, &asking.chat, chat);
            let [frame] = node.helpers.waiting().try_into().expect("one question");
            node.shared.vm.keep_in(parent.thread.as_str()).unwrap();
            let leave = HelperGrant { harness: Some(table.clone()), reads_only: Some(false), ..grant(&frame.thread) };
            let what = format!("{} for {chat}", asking.title);
            assert!(granted(&node, leave).await.expect_err(&what).to_string().contains("Isolated VM"), "{what}");
            let told = answer.await.unwrap().expect_err(&what);
            assert!(told.reason.contains("Isolated VM"), "{what}: {}", told.reason);
            assert_eq!(told.leave_nothing, chat == "chat-new", "{what}");
            assert!(node.shared.raw_settings().harnesses.is_empty(), "{what}: the leave's settings were kept");
            assert!(node.store().allowed_threads(&frame.thread).unwrap().is_empty(), "{what}: a line was kept");
            if chat == "chat-new" {
                assert!(!node.store().thread_exists(&frame.thread).unwrap(), "{what}: a row was left");
            } else {
                assert_eq!(node.store().thread(&frame.thread).unwrap().unwrap().token, None, "{what}: a token was left");
            }
            assert!(node.helpers.waiting().is_empty());
            node.shared.vm.let_out(parent.thread.as_str()).unwrap();
        }
        node.engine.shutdown().await;
    }

    /// A helper let start while the disk the VMs are kept on is away runs, for it was made
    /// just now, and never kept in: its leave says so to the VMs.
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_helper_made_while_the_vms_disk_is_away_runs() {
        let place = crate::node::test_node::Place::new("made-away");
        std::os::unix::fs::symlink(place.work().join("no-disk"), place.data().join("vm")).unwrap();
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        node.shared.vm.let_out(asker.thread.as_str()).unwrap();
        let answer = put(&node, &asker.chat, "chat-new");
        let [frame] = node.helpers.waiting().try_into().expect("one question");
        granted(&node, HelperGrant { reads_only: Some(false), ..grant(&frame.thread) }).await.unwrap();
        answer.await.unwrap().expect("it starts");
        assert!(!node.shared.vm.is_kept_in(frame.thread.as_str()));
        node.engine.shutdown().await;
    }

    /// The chat asked for came to be a thread's, or one that does not read,
    /// while the hub was asked: the leave is not taken, and however the
    /// question ends the chat is not taken away for it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chat_that_came_to_be_a_threads_meanwhile_is_neither_started_nor_taken_away() {
        let place = crate::node::test_node::Place::new("late-chat");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let rename = |from: &str, to: &str| assert_eq!(node.store().hold_db_for_test().execute("UPDATE threads SET thread = ?2 WHERE thread = ?1", [from, to]).unwrap(), 1);
        for (known, unread) in [(false, false), (false, true), (true, true)] {
            for end in ["leave", "refusal", "turn ended"] {
                let what = format!("known: {known}, unread: {unread}, end: {end}");
                let row = ThreadRow { thread: node.new_id(), chat: format!("chat-{}", uuid::Uuid::new_v4()), token: None, ..asker.clone() };
                if known {
                    node.store().add_thread(&row).unwrap();
                }
                let answer = put(&node, &asker.chat, &row.chat);
                let [frame] = node.helpers.waiting().try_into().expect("one question");
                if !known {
                    node.store().add_thread(&row).unwrap();
                }
                if unread {
                    rename(row.thread.as_str(), "no thread");
                }
                match end {
                    "leave" => {
                        let leave = HelperGrant { harness: None, reads_only: Some(false), ..grant(&frame.thread) };
                        granted(&node, leave).await.expect_err(&what);
                    }
                    "refusal" => node.helpers.take(&frame.thread, None).unwrap().not_started(&node, "no".into(), None),
                    _ => turn_ended(&node, &asker.thread),
                }
                let told = answer.await.unwrap().expect_err(&what);
                assert!(!told.leave_nothing, "{what}: the chat is taken away");
                if unread {
                    rename("no thread", row.thread.as_str());
                }
                assert_eq!(node.store().thread(&row.thread).unwrap().unwrap().token, None, "{what}: a token was left");
                if !known {
                    assert!(!node.store().thread_exists(&frame.thread).unwrap(), "{what}: a second row was made");
                    assert!(node.store().allowed_threads(&frame.thread).unwrap().is_empty(), "{what}: a line was kept");
                }
            }
        }
        // One that is still no thread's goes with the turn that asked.
        let answer = put(&node, &asker.chat, "chat-no-threads");
        turn_ended(&node, &asker.thread);
        assert!(answer.await.unwrap().expect_err("the turn ended").leave_nothing);
        node.engine.shutdown().await;
    }

    /// Two runs asked for in one new chat, and the turn that asked ends while
    /// the hub's leave of the first is being taken, its row not yet added: the
    /// chat is not taken away for the second, and the first starts in it.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chat_whose_leave_is_being_taken_is_not_taken_away_for_another_run() {
        let place = crate::node::test_node::Place::new("two-asks");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let first = put(&node, &asker.chat, "chat-new");
        let [frame] = node.helpers.waiting().try_into().expect("one question");
        let mut second = put(&node, &asker.chat, "chat-new");
        assert_eq!(node.helpers.waiting().len(), 2, "each under an id of its own");
        let leave = HelperGrant { reads_only: Some(false), ..grant(&frame.thread) };
        let until = std::time::Instant::now() + Duration::from_secs(20);
        // The store held, the leave is taken no further than its first look.
        let (granting, told) = {
            let _db = node.store().hold_db_for_test();
            let granting = tokio::spawn({
                let node = node.clone();
                async move { granted(&node, leave).await }
            });
            while node.helpers.waiting().len() == 2 {
                assert!(std::time::Instant::now() < until, "the leave was never taken up");
                std::thread::sleep(Duration::from_millis(5));
            }
            let (ending, parent) = (node.clone(), asker.thread.clone());
            tokio::task::spawn_blocking(move || turn_ended(&ending, &parent));
            let told = loop {
                match second.try_recv() {
                    Ok(told) => break told,
                    Err(_) => assert!(std::time::Instant::now() < until, "the second run was never told"),
                }
                std::thread::sleep(Duration::from_millis(5));
            };
            (granting, told)
        };
        assert!(!told.expect_err("the turn that asked ended").leave_nothing, "the chat is taken away under the first run");
        granting.await.unwrap().unwrap();
        first.await.unwrap().expect("the first run starts");
        assert_eq!(node.store().thread_id_of_chat("chat-new").unwrap(), Some(frame.thread));
        assert!(!node.helpers.is_open_for("chat-new"), "a leave taken is counted still");
        node.engine.shutdown().await;
    }

    /// A leave that could not be taken takes its new chat away, as before,
    /// unless another leave is being taken for the same chat.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_leave_not_taken_takes_its_chat_away_unless_another_is_being_taken() {
        let place = crate::node::test_node::Place::new("two-leaves");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let bad = |thread: &ThreadId| HelperGrant { token: " ".into(), ..grant(thread) };

        let first = put(&node, &asker.chat, "chat-new");
        let [one] = node.helpers.waiting().try_into().expect("one question");
        let second = put(&node, &asker.chat, "chat-new");
        let two = node.helpers.waiting().into_iter().find(|frame| frame.thread != one.thread).expect("another question");
        // The second's leave is being taken as the first's fails.
        let (waiting, admitting) = node.helpers.take_for_grant(&two.thread).unwrap();
        granted(&node, bad(&one.thread)).await.expect_err("it holds no token");
        assert!(!first.await.unwrap().expect_err("not taken").leave_nothing, "the chat is taken away under the second run");
        assert!(node.helpers.is_open_for("chat-new"), "the second's is still being taken");
        // It fails too, the last of them: nothing is left.
        drop(admitting);
        waiting.not_started(&node, "no".into(), Some(&two.thread));
        assert!(second.await.unwrap().expect_err("not taken").leave_nothing);

        // And alone.
        let alone = put(&node, &asker.chat, "chat-alone");
        let [frame] = node.helpers.waiting().try_into().expect("one question");
        granted(&node, bad(&frame.thread)).await.expect_err("it holds no token");
        assert!(alone.await.unwrap().expect_err("not taken").leave_nothing, "its own leave kept its chat");
        assert!(!node.helpers.is_open_for("chat-alone"));
        node.engine.shutdown().await;
    }

    /// Two runs asked for in one new chat, both waiting for the hub's leave:
    /// however the second ends, the chat is not taken away under the first,
    /// which then starts in it. Refused with none beside it, a run's chat goes.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_chat_another_run_waits_to_start_in_is_not_taken_away() {
        let place = crate::node::test_node::Place::new("two-wait");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let beside = place.thread(node.store(), "beside", None);
        for end in ["refused", "queued", "leave not taken", "turn ended", "timed out"] {
            // The second, ended as `end` says, once `first` (if any) waits.
            let second = async |chat: &str| {
                let held: Vec<ThreadId> = node.helpers.waiting().into_iter().map(|frame| frame.thread).collect();
                let wait = (end == "timed out").then_some(20);
                node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: wait, ..node.shared.raw_settings() });
                let answer = put(&node, &beside.chat, chat);
                let helper = node.helpers.waiting().into_iter().map(|frame| frame.thread).find(|thread| !held.contains(thread));
                let helper = || helper.clone().expect("a question of its own");
                match end {
                    "refused" => refused(&node, HelperRefusal { id: "no-1".into(), helper: helper(), reason: "no".into() }).unwrap(),
                    "queued" => queued(&node, HelperQueued { id: "later-1".into(), helper: helper(), reason: "no room".into() }).unwrap(),
                    "leave not taken" => {
                        granted(&node, HelperGrant { token: " ".into(), ..grant(&helper()) }).await.expect_err("it holds no token");
                    }
                    "turn ended" => turn_ended(&node, &beside.thread),
                    _ => {}
                }
                let told = tokio::time::timeout(Duration::from_secs(20), answer).await.expect("it was never told");
                node.shared.set_settings(pill_proto::wire::Settings { helper_wait_ms: None, ..node.shared.raw_settings() });
                told.unwrap().expect_err(end).leave_nothing
            };
            let chat = format!("chat {end}");
            let first = put(&node, &asker.chat, &chat);
            let [frame] = node.helpers.waiting().try_into().expect("one question");
            assert!(!second(&chat).await, "{end}: the chat is taken away under the first run");
            assert_eq!(node.helpers.waiting(), vec![frame.clone()], "{end}: the first waits still");
            granted(&node, HelperGrant { reads_only: Some(false), ..grant(&frame.thread) }).await.expect(end);
            first.await.unwrap().expect("the first run starts");
            assert_eq!(node.store().thread_id_of_chat(&chat).unwrap(), Some(frame.thread), "{end}");

            let alone = format!("alone {end}");
            assert!(second(&alone).await, "{end}: a chat made for the refused run alone was left");
            assert!(!node.helpers.is_open_for(&alone), "{end}");
        }
        node.engine.shutdown().await;
    }

    /// A run refused before the hub is asked (its asker unknown, or in an
    /// Isolated VM) does not take away a new chat another run waits to start
    /// in, or is being let start in. With no other run there, it does.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_run_refused_at_once_takes_no_chat_away_under_another() {
        let place = crate::node::test_node::Place::new("early-refusal");
        let node = place.node().await;
        let asker = place.thread(node.store(), "asker", None);
        let isolated = place.thread(node.store(), "isolated", None);
        node.shared.vm.keep_in(isolated.thread.as_str()).unwrap();
        let refusals = async |what: &str, taken_away: bool| {
            for (asking, why) in [("chat-of-no-thread", ASKER_UNKNOWN), (isolated.chat.as_str(), "Isolated VM")] {
                let told = put(&node, asking, "chat-new").await.unwrap().expect_err(what);
                assert!(told.reason.contains(why), "{what}: {}", told.reason);
                assert_eq!(told.leave_nothing, taken_away, "{what}: {why}");
            }
        };
        refusals("no other run", true).await;

        let first = put(&node, &asker.chat, "chat-new");
        let [frame] = node.helpers.waiting().try_into().expect("one question");
        refusals("another waits", false).await;

        let (waiting, admitting) = node.helpers.take_for_grant(&frame.thread).unwrap();
        assert!(node.helpers.waiting().is_empty());
        refusals("another is being let start", false).await;

        // It is not let start after all: the chat is its own to take away.
        drop(admitting);
        waiting.not_started(&node, "no".into(), None);
        assert!(first.await.unwrap().expect_err("not taken").leave_nothing);
        refusals("the other is gone", true).await;
        node.engine.shutdown().await;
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
