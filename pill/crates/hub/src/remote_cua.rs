//! Remote computer use through the hub (`pill_proto::remote_cua`): a thread
//! at one place (a cloud sandbox's link, or a paired machine) drives the
//! desktop of another machine that allows it, over the links both hold to
//! the hub already. No port is opened, nothing calls in.
//!
//! The hub is the gate, and it fails closed. A call is taken only from the
//! link that runs its thread (a sandbox's link may name only its own:
//! `link_scope`), only for a live thread that may write (never one whose
//! role only reads, or whose role cannot be read), never for a thread in an
//! Isolated VM or a contact's conversation, never from an Agent-Managed
//! server (it is told of no machine, and one that names one all the same is
//! refused), only during its turn (open in
//! its transcript, or sent to that link while its start is still on the way:
//! a node sends calls ahead of the pieces of its list; until its start is
//! written, only while the record has it run ([`Ahead`]); the hub's own turn
//! mark is put on the call, whatever the caller said, and stays the same to
//! that turn's end), never
//! in a turn whose computer use the member stopped, and only to a machine
//! whose place reaches the thread (R4), that is online, has computer use on,
//! allows calls from other places and has its driver.
//!
//! The machine runs the call as its own threads' calls (one lease, one
//! queue, the same permissions and stop), says what it did in the calling
//! thread's own list (only computer use's entries are passed on, and only
//! from a machine the thread drives) and sends live frames, which reach
//! only the screens that have the calling thread open. When the turn ends,
//! or the calling place goes away, every call under way is cancelled and
//! each machine it drove is told to let go.
//!
//! A child of `nodes` (declared there): it reads the hub's links and
//! threads as they stand.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use pill_proto::cua::{ask_guidance, ComputerUseStatus, CuaActionStatus, CuaLeaseState, CuaLeaseSummary};
use pill_proto::remote_cua::{CuaEntryFrame, CuaRemoteTurnEnded, CuaRpcCancel, CuaRpcOp, CuaRpcReply, CuaRpcReq, CuaTargetInfo, CuaTargets, REMOTE_CUA_FEATURE};
use pill_proto::targets::{node_reach, Places};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::HubFrame;
use pill_proto::{Millis, Node, NodeId, Place, Reaching, Thread, ThreadId, ThreadState, Tier};

use super::Inner;
use crate::mcp_proxy::{Ahead, HeldTurn};
use crate::transcripts::ThreadView;

/// How long a call of a driver's tool may take on the machine, and a little
/// more for the way there and back.
const CALL_WAIT: Duration = Duration::from_secs(610);
/// How long a list of the driver's tools may take.
const LIST_WAIT: Duration = Duration::from_secs(35);
/// How often calls are looked at for their time and their turn, and the
/// machines each link may drive are worked out again even with no news.
const TICK: Duration = Duration::from_secs(1);
const RECOMPUTE_EVERY: Duration = Duration::from_secs(5);
/// How long after a thread's turn ended the machines it drove may still say
/// they let go (`CuaLease` released or stopped, and a step under way closed:
/// a `CuaAction` no longer `Running`): nothing else of the thread's is taken
/// from them then, and after it nothing.
const DRAIN: Duration = Duration::from_secs(10);
/// The most remote calls one thread may have under way at once.
const MOST_IN_FLIGHT: usize = 8;

/// What a caller is told when the member stopped its computer use.
pub(crate) const STOPPED: &str = "The person stopped this thread's computer use for this turn: don't try again until they ask.";
/// What a caller is told of a turn that ended.
pub(crate) const TURN_ENDED: &str = "this thread's turn has ended: it can call nothing until its next turn";
/// The lowest mark a turn whose start is not taken is given ([`State::keep`]):
/// one above what a node marks a person's own fill with, which is no turn's.
const FIRST_AHEAD: i64 = i64::MIN + 1;
/// What an Agent-Managed server is told of any call to another machine: the
/// same whatever it names, so it learns of no machine by asking.
const NOT_FROM_A_SERVER: &str = "this thread runs on an Agent-Managed server: no other machine's desktop is driven from there";
/// What a place is told of a thread it does not run.
const NOT_HERE: &str = "this thread does not run at this place";

/// One call under way, by the hub's own id.
#[derive(Clone, Debug)]
struct Pending {
    caller: NodeId,
    caller_req: String,
    thread: ThreadId,
    target: NodeId,
    deadline: Instant,
}

/// A thread whose computer use runs on other machines.
#[derive(Clone, Debug, Default)]
struct Hosted {
    /// The link that runs it, as of its last call.
    caller: Option<NodeId>,
    /// The turn its calls are of ([`KeptTurn::mark`]), until it is over.
    mark: Option<i64>,
    /// The machines it drove this turn: only these say entries of its, or
    /// send live frames of it, and each is told when its turn ends. The
    /// hub fills it itself, before it passes a call on; never from what a
    /// machine says of its own lease.
    targets: BTreeSet<NodeId>,
    /// When its turn ended: the machines may say they let go until
    /// [`DRAIN`] after, and then it is forgotten.
    ended_at: Option<Instant>,
}

/// A thread's turn that drove a desktop, or was stopped from it.
#[derive(Clone, Debug)]
struct KeptTurn {
    held: HeldTurn,
    /// What the hub calls the turn from its first call to its end: the piece
    /// that started it, or, first met before that was taken, a number of
    /// the hub's own below zero. The machine driven tells turns apart by it,
    /// so it never changes as the start is taken.
    mark: i64,
}

/// A link that speaks remote computer use.
#[derive(Clone, Debug)]
struct Link {
    /// A cloud sandbox's link, and the thread it was dialled for.
    sandbox: Option<ThreadId>,
    /// The connection that said it speaks it: what it may drive is told on
    /// that one alone.
    conn: u64,
}

#[derive(Default)]
struct State {
    links: HashMap<NodeId, Link>,
    /// What each machine last said of its computer use: fresher than its
    /// row, which is written behind it.
    reported: HashMap<NodeId, ComputerUseStatus>,
    pending: HashMap<String, Pending>,
    hosted: HashMap<ThreadId, Hosted>,
    /// The turns `hosted` and `stopped` name by their marks, until each is
    /// over.
    turns: HashMap<ThreadId, KeptTurn>,
    /// The last mark given to a turn whose start was not taken.
    last_ahead: i64,
    /// Threads whose computer use the member stopped, by the turn: kept
    /// only until that turn is over.
    stopped: HashMap<ThreadId, i64>,
    /// What each link was last told it may drive.
    sent: HashMap<NodeId, CuaTargets>,
    /// Machines' names, for the entries said in a calling thread's list.
    names: HashMap<NodeId, String>,
}

impl State {
    /// `held`, `thread`'s turn by `view`, under the mark it has already or a
    /// new one ([`State::next_ahead`] while its start is not taken).
    fn keep(&mut self, thread: &ThreadId, held: HeldTurn, view: &ThreadView, now: Millis) -> KeptTurn {
        if let Some(kept) = self.turns.get_mut(thread) {
            if kept.held.stands(Some(view)) && kept.held.is(&held) {
                return kept.clone();
            }
        }
        let mark = held.started().unwrap_or_else(|| self.next_ahead(now));
        let kept = KeptTurn { held, mark };
        self.turns.insert(thread.clone(), kept.clone());
        kept
    }

    /// A mark for a turn whose start is not taken: below zero, and never one
    /// given before, by a hub run earlier included (`now`). Never below
    /// [`FIRST_AHEAD`], whatever the clock says: there alone, which no real
    /// clock reaches, would one be given twice.
    fn next_ahead(&mut self, now: Millis) -> i64 {
        self.last_ahead = self.last_ahead.saturating_sub(1).min(now.saturating_neg()).max(FIRST_AHEAD);
        self.last_ahead
    }
}

/// The hub's router of remote computer use, kept in `Inner`.
#[derive(Default)]
pub(super) struct Router {
    me: OnceLock<Weak<Inner>>,
    state: Mutex<State>,
    next: AtomicU64,
    kick: tokio::sync::Notify,
    running: OnceLock<()>,
}

impl Router {
    /// The hub's links, held weakly: set once, as they are made.
    pub(super) fn set_inner(&self, inner: &Arc<Inner>) {
        let _ = self.me.set(Arc::downgrade(inner));
    }

    pub(super) fn inner(&self) -> Option<Arc<Inner>> {
        self.me.get().and_then(Weak::upgrade)
    }

    /// Held, only locks that are never held while this one is waited for are
    /// taken: the outbox's ([`crate::outbox::Outbox`]), the transcripts' and
    /// the MCP servers' ([`crate::mcp_proxy::McpHub::turn_held`]).
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Tests only: the connection `link` is kept under among those told what
    /// they may drive, if it is.
    #[cfg(test)]
    pub(super) fn kept_on(&self, link: &NodeId) -> Option<u64> {
        self.state().links.get(link).map(|kept| kept.conn)
    }

    /// Tests only: whether a turn of `thread`'s is kept.
    #[cfg(test)]
    pub(super) fn keeps_turn(&self, thread: &ThreadId) -> bool {
        self.state().turns.contains_key(thread)
    }

    /// The machines a link may drive are worked out again soon.
    pub(super) fn kick(&self) {
        self.kick.notify_one();
    }

    /// The router's own task, started with the first link that speaks it.
    fn run(&self) {
        let Some(inner) = self.inner() else { return };
        if self.running.set(()).is_err() {
            return;
        }
        let weak = Arc::downgrade(&inner);
        drop(inner);
        tokio::spawn(async move {
            let mut last: Option<Instant> = None;
            loop {
                let kicked = {
                    let Some(inner) = weak.upgrade() else { break };
                    let wait = tokio::time::sleep(TICK);
                    tokio::select! {
                        _ = inner.remote_cua.kick.notified() => true,
                        _ = wait => false,
                    }
                };
                let Some(inner) = weak.upgrade() else { break };
                inner.remote_cua_sweep();
                inner.remote_cua_settle_ahead().await;
                if kicked || last.is_none_or(|at| at.elapsed() >= RECOMPUTE_EVERY) {
                    last = Some(Instant::now());
                    inner.remote_cua_recompute(None).await;
                }
            }
        });
    }
}

/// What the record says of a calling thread.
struct ThreadFacts {
    refused: Option<String>,
    reaching: Option<Reaching>,
    /// The record has the turn asked of run now ([`Ahead::runs`]). True of
    /// one whose start is written, which is the transcript's to say.
    lets: bool,
}

/// Why a thread may drive no machine's desktop, if it may not: archived; a
/// contact's conversation; one that only reads (or whose role cannot be
/// read: `reads_only` is `None`); one held to an Isolated VM
/// ([`crate::file_write::runs_in_vm`]).
fn refusal_of(state: ThreadState, contact: bool, reads_only: Option<bool>, isolated: bool) -> Option<String> {
    if state == ThreadState::Archived {
        return Some("this thread is archived: it drives no desktop".into());
    }
    if contact {
        return Some("A contact's conversation drives no one's desktop: computer use isn't offered here.".into());
    }
    if reads_only.unwrap_or(true) {
        return Some("This thread only reads: computer use could change files and apps, so it isn't offered.".into());
    }
    if isolated {
        return Some("This thread runs in an Isolated VM: computer use acts on a machine outside it, so it isn't offered.".into());
    }
    None
}

/// Why a thread may not drive any machine's desktop, as the record has it.
pub(crate) fn thread_refusal(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<String>, pill_record::StoreError> {
    let contact = row.assistant.as_ref().is_some_and(|tag| tag.contact_tier != Tier::Owner);
    let reads_only = crate::runner::reads_only_of(store, row).ok();
    let isolated = crate::file_write::runs_in_vm(store, row)?;
    Ok(refusal_of(row.state, contact, reads_only, isolated))
}

/// `ahead`: what is asked of the turn a call is of, its start not written.
fn thread_facts(store: &pill_record::SqliteStore, thread: &ThreadId, ahead: Option<&Ahead>) -> Result<ThreadFacts, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else {
        return Ok(ThreadFacts { refused: Some("this thread is gone".into()), reaching: None, lets: false });
    };
    let refused = thread_refusal(store, &row)?;
    let reaching = crate::reach::reaching(store, &row)?;
    let lets = ahead.map_or(Ok(true), |ahead| ahead.runs(store, &row))?;
    Ok(ThreadFacts { refused, reaching: Some(reaching), lets })
}

/// A machine as a target is shown.
fn info_of(n: &Node, places: &[Place]) -> CuaTargetInfo {
    CuaTargetInfo { node: n.id.clone(), name: n.name.clone(), os: n.os.clone(), places: places.iter().filter(|p| p.node.as_ref() == Some(&n.id)).map(|p| p.id.clone()).collect() }
}

/// Why `n` takes no remote call now, in a person's words, if it does not.
/// Where a `computer_use` ask would set it up (it is off, or cannot use its
/// desktop), the agent is told to raise one about `n`, in the words the
/// node uses (`pill_proto::cua::ask_guidance`).
fn target_refusal(n: &Node, online: bool, speaks: bool) -> Option<String> {
    if n.revoked {
        return Some(format!("{} was removed", n.name));
    }
    if n.sandbox.is_some() {
        return Some(format!("{} is a sandbox: it has no desktop to drive", n.name));
    }
    if !online {
        return Some(format!("{} is offline", n.name));
    }
    if !speaks {
        return Some(format!("{} runs a version of pill without remote computer use: update it there", n.name));
    }
    if !n.cua.enabled && !n.cua.remote_enabled {
        // An ask would turn it on, never on for other places too.
        return Some(format!(
            "Computer use is off on {}, and it doesn't take computer use from other places: turn on computer use and \u{201c}Allow from other places\u{201d} in Places \u{2192} Computer use",
            n.name
        ));
    }
    if !n.cua.enabled {
        return Some(format!("Computer use is turned off on {}. {}", n.name, ask_guidance(&[], Some(&n.id), false)));
    }
    if !n.cua.remote_enabled {
        return Some(format!("{} doesn't take computer use from other places: turn on \u{201c}Allow from other places\u{201d} in Places \u{2192} Computer use", n.name));
    }
    match &n.computer_use {
        Some(status) if status.available => None,
        Some(status) => Some(cannot_use(n, status)),
        None => Some(format!("{} has not said it runs computer use", n.name)),
    }
}

/// `n` cannot use its desktop: what it said, the permissions it reports
/// lacking, and the ask that sets it up.
fn cannot_use(n: &Node, status: &ComputerUseStatus) -> String {
    // What it said, without its closing stop; nothing said (or blanks): no driver.
    let why = status.last_error.as_deref().map(|said| said.trim().trim_end_matches('.').trim_end()).filter(|said| !said.is_empty()).unwrap_or("its machine has no computer-use driver");
    let lacking = status.permissions.lacking();
    let missing = if lacking.is_empty() { String::new() } else { format!(" Computer use on {} is missing {}.", n.name, lacking.join(", ")) };
    format!("{} cannot use its desktop: {why}.{missing} {}", n.name, ask_guidance(&lacking, Some(&n.id), false))
}

/// Whether a `computer_use` ask about `n` would let threads at other
/// places drive it: it is there and takes calls from them, and its
/// computer use is off or cannot use its desktop ([`target_refusal`] then
/// says to raise one).
fn askable(n: &Node, online: bool, speaks: bool) -> bool {
    n.is_machine() && online && speaks && n.cua.remote_enabled && (!n.cua.enabled || n.computer_use.as_ref().is_some_and(|status| !status.available))
}

/// Whether the thread's own machine `n` is off or cannot use its desktop:
/// a `computer_use` ask about its own, naming none, sets it up.
fn own_unable(n: &Node) -> bool {
    !n.cua.enabled || n.computer_use.as_ref().is_some_and(|status| !status.available)
}

/// Why a thread is not sent to its own machine `n` through the hub, with
/// the ask about its own where one would set it up ([`own_unable`]).
fn own_machine(n: &Node) -> String {
    let guidance = if own_unable(n) {
        let lacking = n.computer_use.as_ref().map(|status| status.permissions.lacking()).unwrap_or_default();
        format!(" {}", ask_guidance(&lacking, None, false))
    } else {
        String::new()
    };
    format!("{} is this thread's own machine, and its computer use is off here.{guidance}", n.name)
}

/// Whether an entry's key is of the kind its body is: a machine never
/// writes one kind of entry over another's place in a thread's list.
fn key_fits(key: &str, entry: &EntryBody) -> bool {
    match entry {
        EntryBody::CuaAction { .. } => key.starts_with("cua_action:"),
        EntryBody::CuaLease { .. } => key.starts_with("cua_lease:"),
        _ => false,
    }
}

/// The machine a call goes to: the one named (by node id, place id or name,
/// in any case), or with none named the one machine this thread may drive
/// from here; for a list of tools (`listing`), any one it may. Only machines
/// whose place reaches the thread are ever named back, confirmed, or
/// counted as sharing a name. Why not, in a person's words, with the
/// `computer_use` ask to raise where one would set a machine up
/// (`askable`).
fn pick(
    caller: &NodeId,
    asked: Option<&str>,
    listing: bool,
    machines: &[&Node],
    refusal: impl Fn(&Node) -> Option<String>,
    askable: impl Fn(&Node) -> bool,
    places: &[Place],
) -> Result<NodeId, String> {
    let able: Vec<&Node> = machines.iter().copied().filter(|n| &n.id != caller && refusal(n).is_none()).collect();
    let listed = |of: &[&Node]| of.iter().map(|n| format!("{} ({})", n.name, n.id)).collect::<Vec<_>>().join(", ");
    match asked.map(str::trim).filter(|a| !a.is_empty()) {
        None => match able.as_slice() {
            [] => {
                const NONE: &str = "No machine takes computer use from this place now";
                let settable: Vec<&Node> = machines.iter().copied().filter(|n| &n.id != caller && askable(n)).collect();
                // None to set up elsewhere, and its own off or unable
                // there: the ask about its own, which names none.
                let own = machines.iter().copied().find(|n| &n.id == caller).filter(|n| own_unable(n));
                match (settable.as_slice(), own) {
                    ([], Some(own)) => Err(format!("{NONE}. {}", own_machine(own))),
                    ([], None) => Err(format!("{NONE}: turn on \u{201c}Allow from other places\u{201d} for an online machine in Places \u{2192} Computer use.")),
                    ([one], _) => Err(format!("{NONE}. {}", refusal(one).unwrap_or_default())),
                    (many, _) => Err(format!("{NONE}: computer use isn't ready on {}. {}", listed(many), ask_guidance(&[], None, true))),
                }
            }
            [one, ..] if listing => Ok(one.id.clone()),
            [one] => Ok(one.id.clone()),
            many => Err(format!("Several machines take computer use from here: pass `machine` with one of {}", listed(many))),
        },
        Some(asked) => {
            let named: Vec<&Node> = machines.iter().copied().filter(|n| info_of(n, places).named_by(asked)).collect();
            let n = match named.as_slice() {
                [one] => *one,
                [] => {
                    let others = if able.is_empty() { "none takes computer use from here now".to_owned() } else { format!("those that do: {}", listed(&able)) };
                    return Err(format!("No machine is named `{asked}`: {others}"));
                }
                many => return Err(format!("Several machines are named `{asked}`: pass its id, one of {}", listed(many))),
            };
            if &n.id == caller {
                return Err(own_machine(n));
            }
            match refusal(n) {
                Some(why) => Err(why),
                None => Ok(n.id.clone()),
            }
        }
    }
}

impl super::Nodes {
    /// [`Inner::remote_cua_types`], for the vault.
    pub(crate) async fn may_type_on(&self, thread: &ThreadId, target: &NodeId) -> Result<(), String> {
        self.inner.remote_cua_types(thread, target).await
    }
}

impl Inner {
    /// Whether `node` speaks computer use and remote calls on its present
    /// connection.
    fn remote_cua_speaks(&self, node: &NodeId) -> bool {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| {
            now.connected && now.features.iter().any(|f| f == pill_proto::cua::CUA_FEATURE) && now.features.iter().any(|f| f == REMOTE_CUA_FEATURE)
        })
    }

    fn remote_cua_online(&self, node: &NodeId) -> bool {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.connected)
    }

    /// The rows of machines, with what each said of its computer use last
    /// put in place of what its row holds.
    fn remote_cua_fresh(&self, mut nodes: Vec<Node>) -> Vec<Node> {
        let state = self.remote_cua.state();
        for n in &mut nodes {
            if let Some(status) = state.reported.get(&n.id) {
                n.computer_use = Some(status.clone());
            }
        }
        nodes
    }

    /// A link welcomed on `conn`: one that speaks remote computer use is told
    /// the machines it may drive now, before anything else is sent it that
    /// could start a turn (`sandbox`: the thread a cloud sandbox's link was
    /// dialled for), so a harness started by its first turn is given
    /// `pill_cua` already. Nothing once a newer connection took its place, or
    /// it ended.
    pub(super) async fn remote_cua_link_up(&self, link: &NodeId, conn: u64, features: &[String], sandbox: Option<&ThreadId>) {
        if !features.iter().any(|f| f == REMOTE_CUA_FEATURE) {
            return;
        }
        {
            let mut state = self.remote_cua.state();
            if self.outbox.connection(link) != Some(conn) || state.links.get(link).is_some_and(|had| conn < had.conn) {
                return;
            }
            state.links.insert(link.clone(), Link { sandbox: sandbox.cloned(), conn });
            // A new connection is told again.
            state.sent.remove(link);
        }
        self.remote_cua_recompute(Some(link)).await;
        self.remote_cua.run();
        self.remote_cua.kick();
    }

    /// A link went away: calls it made are cancelled on their machines and
    /// each machine its threads drove lets go; calls it ran fail.
    pub(super) fn remote_cua_link_down(&self, link: &NodeId) {
        let (to_caller, to_target, ended) = {
            let mut state = self.remote_cua.state();
            state.links.remove(link);
            state.sent.remove(link);
            state.reported.remove(link);
            let mut to_caller = Vec::new();
            let mut to_target = Vec::new();
            let ids: Vec<String> = state.pending.iter().filter(|(_, p)| &p.caller == link || &p.target == link).map(|(id, _)| id.clone()).collect();
            for id in ids {
                let Some(p) = state.pending.remove(&id) else { continue };
                if &p.target == link {
                    to_caller.push((p.caller.clone(), CuaRpcReply::failed(p.caller_req.clone(), "the machine went away before it answered")));
                } else {
                    to_target.push((p.target.clone(), CuaRpcCancel { req_id: id, thread: p.thread.clone() }));
                }
            }
            let mut ended = Vec::new();
            state.hosted.retain(|thread, hosted| {
                hosted.targets.remove(link);
                if hosted.caller.as_ref() == Some(link) {
                    for target in &hosted.targets {
                        ended.push((target.clone(), thread.clone()));
                    }
                    return false;
                }
                true
            });
            (to_caller, to_target, ended)
        };
        for (caller, reply) in to_caller {
            self.outbox.send(&caller, &HubFrame::CuaRpcReply(reply));
        }
        for (target, cancel) in to_target {
            self.outbox.send(&target, &HubFrame::CuaRpcCancel(cancel));
        }
        for (target, thread) in ended {
            self.outbox.send(&target, &HubFrame::CuaRemoteTurnEnded(CuaRemoteTurnEnded { thread }));
        }
        self.remote_cua.kick();
    }

    /// What a machine said of its computer use: the links are told again
    /// what they may drive when that changes it.
    pub(super) fn remote_cua_reported(&self, node: &NodeId, status: &ComputerUseStatus) {
        let changed = {
            let mut state = self.remote_cua.state();
            let had = state.reported.insert(node.clone(), status.clone());
            had.is_none_or(|had| had.available != status.available || had.settings != status.settings)
        };
        if changed {
            self.remote_cua.kick();
        }
    }

    /// Who holds each machine's desktop, as the machines connected now last
    /// said.
    pub(super) fn remote_cua_leases(&self) -> Vec<(NodeId, CuaLeaseSummary)> {
        self.remote_cua.state().reported.iter().map(|(node, status)| (node.clone(), status.lease.clone())).collect()
    }

    /// Who holds `node`'s desktop, as it last said.
    pub(super) fn remote_cua_lease(&self, node: &NodeId) -> Option<CuaLeaseSummary> {
        self.remote_cua.state().reported.get(node).map(|status| status.lease.clone())
    }

    /// Whether the hub passed a call of `thread`'s open turn to `node`: only
    /// then are its live frames of the thread taken. What a machine says of
    /// its own lease never counts.
    pub(super) fn remote_cua_holds(&self, node: &NodeId, thread: &ThreadId) -> bool {
        self.remote_cua.state().hosted.get(thread).is_some_and(|h| h.mark.is_some() && h.targets.contains(node))
    }

    /// Whether `node` is connected now and speaks remote computer use.
    pub(super) fn remote_cua_target_speaks(&self, node: &NodeId) -> bool {
        self.remote_cua_speaks(node)
    }

    /// The machines the hub passed `thread`'s calls to in its open turn, and
    /// those it is passing one to now: where a stop that names no machine
    /// goes first.
    pub(super) fn remote_cua_driven(&self, thread: &ThreadId) -> Vec<NodeId> {
        let state = self.remote_cua.state();
        let mut out: Vec<NodeId> = state.hosted.get(thread).filter(|h| h.mark.is_some()).map(|h| h.targets.iter().cloned().collect()).unwrap_or_default();
        for p in state.pending.values().filter(|p| &p.thread == thread) {
            if !out.contains(&p.target) {
                out.push(p.target.clone());
            }
        }
        out
    }

    /// `thread`'s turn at `caller` now, kept under its mark
    /// ([`State::keep`]): the one its transcript shows open there, or the one
    /// sent there whose start is not taken yet
    /// ([`crate::mcp_proxy::McpHub::turn_held`]). Until its start is written
    /// the record is still to be asked of it ([`ThreadFacts::lets`]). None
    /// between turns.
    fn remote_cua_turn(&self, state: &mut State, caller: &NodeId, thread: &ThreadId) -> Option<KeptTurn> {
        let view = self.transcripts.turn_view(thread)?;
        let held = match self.mcp.get() {
            Some(mcp) => mcp.turn_held(&view, caller, thread),
            None => HeldTurn::open(&view, caller),
        }?;
        Some(state.keep(thread, held, &view, self.clock.now()))
    }

    /// The member stopped `thread`'s computer use: for the rest of its turn
    /// no call of it is passed on, and each under way is cancelled now. A
    /// thread between turns has nothing to stop here.
    pub(super) fn remote_cua_stop_thread(&self, thread: &ThreadId) {
        // Nor is a picture of its desktop held back for anyone, whenever the
        // machine lets go of it.
        if let Some(lines) = self.lines.get() {
            lines.cua_ended(thread);
        }
        let runner = self.transcripts.view(thread).and_then(|v| v.runner());
        let (to_caller, to_target) = {
            let mut state = self.remote_cua.state();
            if let Some(turn) = runner.and_then(|runner| self.remote_cua_turn(&mut state, &runner, thread)) {
                state.stopped.insert(thread.clone(), turn.mark);
            }
            let ids: Vec<String> = state.pending.iter().filter(|(_, p)| &p.thread == thread).map(|(id, _)| id.clone()).collect();
            let mut to_caller = Vec::new();
            let mut to_target = Vec::new();
            for id in ids {
                let Some(p) = state.pending.remove(&id) else { continue };
                to_caller.push((p.caller.clone(), CuaRpcReply::failed(p.caller_req.clone(), "The person stopped this thread's computer use.")));
                to_target.push((p.target.clone(), CuaRpcCancel { req_id: id, thread: thread.clone() }));
            }
            (to_caller, to_target)
        };
        for (caller, reply) in to_caller {
            self.outbox.send(&caller, &HubFrame::CuaRpcReply(reply));
        }
        for (target, cancel) in to_target {
            self.outbox.send(&target, &HubFrame::CuaRpcCancel(cancel));
        }
    }

    /// A remote call from `caller`: checked, and passed on to its machine,
    /// or answered at once with why not. Never waits on the reader.
    pub(super) fn remote_cua_take_req(&self, caller: &NodeId, req: CuaRpcReq) {
        let Some(inner) = self.remote_cua.inner() else { return };
        let caller = caller.clone();
        tokio::spawn(async move {
            let caller_req = req.req_id.clone();
            if let Err(why) = inner.remote_cua_forward(&caller, req).await {
                inner.outbox.send(&caller, &HubFrame::CuaRpcReply(CuaRpcReply::failed(caller_req, why)));
            }
        });
    }

    /// The turn a call of `thread` from `caller` is taken in; why not, when
    /// it has none or the member stopped its computer use in it. The
    /// machines an earlier turn drove are let go of first, where its end was
    /// not seen yet.
    fn remote_cua_taken(&self, caller: &NodeId, thread: &ThreadId) -> Result<KeptTurn, String> {
        let (turn, stopped, another) = {
            let mut state = self.remote_cua.state();
            let turn = self.remote_cua_turn(&mut state, caller, thread).ok_or(TURN_ENDED)?;
            let another = state.hosted.get(thread).and_then(|h| h.mark).is_some_and(|mark| mark != turn.mark);
            let stopped = state.stopped.get(thread) == Some(&turn.mark);
            (turn, stopped, another)
        };
        if stopped {
            return Err(STOPPED.into());
        }
        if another {
            self.remote_cua_sweep();
        }
        Ok(turn)
    }

    /// Whether `place` is an Agent-Managed server, whose threads drive no
    /// other machine's desktop: as its row in `nodes` says, or with no row
    /// there (a sandbox's link has none either) as the hub noted it before
    /// its line was routable ([`super::welcome_mark`]).
    fn remote_cua_is_server(&self, place: &NodeId, nodes: &[Node]) -> bool {
        match nodes.iter().find(|n| &n.id == place) {
            Some(row) => row.agent_managed.is_some(),
            None => self.managed.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains_key(place),
        }
    }

    async fn remote_cua_forward(&self, caller: &NodeId, mut req: CuaRpcReq) -> Result<(), String> {
        // Only the place that runs the thread calls for it.
        let runs_here = || self.transcripts.view(&req.thread).is_some_and(|v| v.held_by(caller));
        if !runs_here() {
            return Err(NOT_HERE.into());
        }
        // The turn a call is of. A list of tools is of none.
        let call = matches!(req.op, CuaRpcOp::Call { .. });
        let turn = if call { Some(self.remote_cua_taken(caller, &req.thread)?) } else { None };
        let mark = turn.as_ref().map(|turn| turn.mark);
        let Some(record) = self.record.get().cloned() else { return Err("the hub is not ready".into()) };
        let thread = req.thread.clone();
        let ahead = turn.as_ref().and_then(|turn| turn.held.ahead());
        let asked = ahead.clone();
        let (facts, nodes, places) = record
            .read(move |store| Ok((thread_facts(store, &thread, asked.as_ref())?, store.all::<Node>()?, store.all::<Place>()?)))
            .await
            .map_err(|err| format!("the hub could not check this thread just now: {err}"))?;
        if !facts.lets {
            // Never kept past this refusal: no piece may ever say it is over.
            self.remote_cua_not_run(ahead.map(|turn| (req.thread.clone(), turn)).into_iter().collect());
        }
        if let Some(why) = facts.refused {
            return Err(why);
        }
        if !facts.lets {
            return Err(TURN_ENDED.into());
        }
        // An Agent-Managed server is told of no machine to drive: one that
        // names one all the same is passed on to none, whatever its project's
        // thread reaches.
        if self.remote_cua_is_server(caller, &nodes) {
            return Err(NOT_FROM_A_SERVER.into());
        }
        let Some(reaching) = facts.reaching else { return Err("this thread is gone".into()) };
        let nodes = self.remote_cua_fresh(nodes);
        // Only machines whose place reaches the thread are ever looked at.
        let machines: Vec<&Node> = nodes.iter().filter(|n| n.is_machine() && reaching.covers(&node_reach(&places, &n.id))).collect();
        let refusal = |n: &Node| target_refusal(n, self.remote_cua_online(&n.id), self.remote_cua_speaks(&n.id));
        let settable = |n: &Node| askable(n, self.remote_cua_online(&n.id), self.remote_cua_speaks(&n.id));
        let target = pick(caller, req.target.as_deref(), !call, &machines, refusal, settable, &places)?;
        let name = nodes.iter().find(|n| n.id == target).map(|n| n.name.clone()).unwrap_or_default();
        let hub_id = format!("rcua-{}", self.remote_cua.next.fetch_add(1, Ordering::Relaxed) + 1);
        {
            let mut state = self.remote_cua.state();
            // Its turn as it stands now, after the record was read: one that
            // ended or moved on meanwhile is never passed on.
            if !runs_here() {
                return Err(NOT_HERE.into());
            }
            if call && self.remote_cua_turn(&mut state, caller, &req.thread).map(|turn| turn.mark) != mark {
                return Err(TURN_ENDED.into());
            }
            // Stopped meanwhile: never passed on.
            if call && mark.is_some_and(|m| state.stopped.get(&req.thread) == Some(&m)) {
                return Err(STOPPED.into());
            }
            if state.pending.values().filter(|p| p.thread == req.thread).count() >= MOST_IN_FLIGHT {
                return Err(format!("this thread has {MOST_IN_FLIGHT} computer-use calls under way already: wait for one to end"));
            }
            state.names.insert(target.clone(), name.clone());
            if call {
                let hosted = state.hosted.entry(req.thread.clone()).or_default();
                // A new turn's machines are its own.
                if hosted.mark != mark {
                    hosted.targets.clear();
                }
                hosted.caller = Some(caller.clone());
                hosted.mark = mark;
                hosted.ended_at = None;
                hosted.targets.insert(target.clone());
            }
            let wait = if call { CALL_WAIT } else { LIST_WAIT };
            state.pending.insert(hub_id.clone(), Pending { caller: caller.clone(), caller_req: req.req_id.clone(), thread: req.thread.clone(), target: target.clone(), deadline: Instant::now() + wait });
        }
        req.req_id = hub_id.clone();
        req.target = None;
        // The hub's turn, whatever the caller said.
        req.turn_mark = mark;
        if !self.outbox.send(&target, &HubFrame::CuaRpcReq(req)) {
            self.remote_cua.state().pending.remove(&hub_id);
            return Err(format!("{name} is away: nothing was sent"));
        }
        Ok(())
    }

    /// Whether `thread` may have something typed on `target`'s desktop now (a
    /// vaulted login's field, `secret.login_fill`), as a `pill_cua` call of
    /// its to that machine would be let through: why not, else. On the
    /// machine that runs it, what may drive no desktop is refused, the rest
    /// that machine's own to weigh; on another, only one whose place reaches
    /// it and that takes computer use from other places, and never for a
    /// thread an Agent-Managed server runs. That machine is then
    /// one its turn drives: what it says of the step is taken, and it is told
    /// as the turn ends. Only in the thread's turn, as its calls are, and
    /// never in one the person stopped.
    async fn remote_cua_types(&self, thread: &ThreadId, target: &NodeId) -> Result<(), String> {
        let runner = self.transcripts.view(thread).and_then(|view| view.runner()).ok_or(TURN_ENDED)?;
        let turn = self.remote_cua_taken(&runner, thread)?;
        let mark = turn.mark;
        let Some(record) = self.record.get().cloned() else { return Err("the hub is not ready".into()) };
        let ahead = turn.held.ahead();
        let (of, asked) = (thread.clone(), ahead.clone());
        let (facts, nodes, places) = record
            .read(move |store| Ok((thread_facts(store, &of, asked.as_ref())?, store.all::<Node>()?, store.all::<Place>()?)))
            .await
            .map_err(|err| format!("the hub could not check this thread just now: {err}"))?;
        if !facts.lets {
            // Never kept past this refusal: no piece may ever say it is over.
            self.remote_cua_not_run(ahead.map(|turn| (thread.clone(), turn)).into_iter().collect());
        }
        if let Some(why) = facts.refused {
            return Err(why);
        }
        if !facts.lets {
            return Err(TURN_ENDED.into());
        }
        // Its turn as it stands now, after the record was read: one that ended
        // or moved on meanwhile, or was stopped, drives nothing.
        let still = |state: &mut State| {
            if self.remote_cua_turn(state, &runner, thread).map(|turn| turn.mark) != Some(mark) {
                return Err(TURN_ENDED);
            }
            if state.stopped.get(thread) == Some(&mark) { Err(STOPPED) } else { Ok(()) }
        };
        if self.transcripts.view(thread).is_some_and(|view| view.held_by(target)) {
            return still(&mut self.remote_cua.state()).map_err(Into::into);
        }
        if self.remote_cua_is_server(&runner, &nodes) {
            return Err(NOT_FROM_A_SERVER.into());
        }
        let Some(reaching) = facts.reaching else { return Err("this thread is gone".into()) };
        let nodes = self.remote_cua_fresh(nodes);
        let machine = nodes.iter().find(|n| n.id == *target && n.is_machine() && reaching.covers(&node_reach(&places, &n.id)));
        let Some(machine) = machine else { return Err("computer use on that machine isn't offered to this thread: name one its work reaches".into()) };
        if let Some(why) = target_refusal(machine, self.remote_cua_online(target), self.remote_cua_speaks(target)) {
            return Err(why);
        }
        let mut state = self.remote_cua.state();
        still(&mut state)?;
        state.names.insert(target.clone(), machine.name.clone());
        let hosted = state.hosted.entry(thread.clone()).or_default();
        if hosted.mark != Some(mark) {
            hosted.targets.clear();
        }
        hosted.caller = Some(runner);
        hosted.mark = Some(mark);
        hosted.ended_at = None;
        hosted.targets.insert(target.clone());
        Ok(())
    }

    /// A caller no longer waits for its call: the machine stops it.
    pub(super) fn remote_cua_cancel(&self, caller: &NodeId, cancel: &CuaRpcCancel) {
        let found = {
            let mut state = self.remote_cua.state();
            let id = state.pending.iter().find(|(_, p)| &p.caller == caller && p.caller_req == cancel.req_id && p.thread == cancel.thread).map(|(id, _)| id.clone());
            id.and_then(|id| state.pending.remove(&id).map(|p| (id, p)))
        };
        if let Some((id, p)) = found {
            self.outbox.send(&p.target, &HubFrame::CuaRpcCancel(CuaRpcCancel { req_id: id, thread: p.thread }));
        }
    }

    /// A machine's answer: to the caller that waits for it, under its own
    /// id. Only from the machine it was sent to.
    pub(super) fn remote_cua_reply(&self, target: &NodeId, reply: CuaRpcReply) {
        let found = {
            let mut state = self.remote_cua.state();
            match state.pending.get(&reply.req_id) {
                Some(p) if &p.target == target => state.pending.remove(&reply.req_id),
                _ => None,
            }
        };
        if let Some(p) = found {
            self.outbox.send(&p.caller, &HubFrame::CuaRpcReply(CuaRpcReply { req_id: p.caller_req, ..reply }.bounded()));
        }
    }

    /// An entry a machine says of a thread that drives it from elsewhere:
    /// only computer use's own, under a key of its own kind, only from a
    /// machine the hub passed a call of the thread's open turn to (once the
    /// turn ended, only its letting go, for [`DRAIN`]), always named as the
    /// machine that said it, to the place that runs the thread.
    pub(super) fn remote_cua_entry(&self, target: &NodeId, mut frame: CuaEntryFrame) {
        let refused = || {
            self.foreign_link_frames.fetch_add(1, Ordering::Relaxed);
        };
        if !frame.is_cua() || !key_fits(&frame.key, &frame.entry) {
            refused();
            return;
        }
        // What a machine says as it lets go of a thread whose turn ended: its
        // hold released or stopped, and a step under way said to have ended
        // (a call cut by the end of the turn closes its `Running` step).
        let letting_go = match &frame.entry {
            EntryBody::CuaLease { lease } => matches!(lease.state, CuaLeaseState::Released | CuaLeaseState::StoppedByUser),
            EntryBody::CuaAction { action } => !frame.open && action.status != CuaActionStatus::Running,
            _ => false,
        };
        let taken: Option<Option<String>> = {
            let state = self.remote_cua.state();
            let allowed = state.hosted.get(&frame.thread).is_some_and(|h| {
                let draining = h.mark.is_none() && h.ended_at.is_some_and(|at| at.elapsed() < DRAIN);
                h.targets.contains(target) && (h.mark.is_some() || (draining && letting_go))
            });
            allowed.then(|| state.names.get(target).cloned())
        };
        let Some(name) = taken else {
            refused();
            return;
        };
        match &mut frame.entry {
            EntryBody::CuaAction { action } if action.thread_id == frame.thread => {
                action.node = Some(target.clone());
                action.machine = name;
            }
            EntryBody::CuaLease { lease } if lease.thread_id == frame.thread => {
                lease.node = Some(target.clone());
                lease.machine = name;
            }
            _ => {
                refused();
                return;
            }
        }
        let Some(runner) = self.transcripts.view(&frame.thread).and_then(|v| v.runner()) else { return };
        // A machine never writes into its own threads this way.
        if &runner == target {
            return;
        }
        self.outbox.send(&runner, &HubFrame::CuaEntry(frame));
    }

    /// A piece said `thread`'s turn ended, or another began: the machines the
    /// one over drove let go now. Each is looked at as it is taken, so a turn
    /// sent and not begun sees another's start before its own
    /// ([`HeldTurn::stands`]).
    pub(super) fn remote_cua_turn_marked(&self, thread: &ThreadId) {
        let known = {
            let state = self.remote_cua.state();
            state.turns.contains_key(thread) || state.hosted.contains_key(thread)
        };
        if known {
            self.remote_cua_sweep();
        }
    }

    /// Calls past their time fail; a turn that ended (or a new one) lets go
    /// of the machines it drove, its calls under way are cancelled and its
    /// stop is forgotten; a thread drained past [`DRAIN`] is forgotten.
    fn remote_cua_sweep(&self) {
        let now = Instant::now();
        let mut to_caller = Vec::new();
        let mut to_target = Vec::new();
        let mut ended = Vec::new();
        {
            let mut state = self.remote_cua.state();
            let state = &mut *state;
            let late: Vec<String> = state.pending.iter().filter(|(_, p)| p.deadline <= now).map(|(id, _)| id.clone()).collect();
            for id in late {
                let Some(p) = state.pending.remove(&id) else { continue };
                to_caller.push((p.caller.clone(), CuaRpcReply::failed(p.caller_req.clone(), "the machine took too long to answer")));
                to_target.push((p.target.clone(), CuaRpcCancel { req_id: id, thread: p.thread.clone() }));
            }
            state.turns.retain(|thread, turn| turn.held.stands(self.transcripts.turn_view(thread).as_ref()));
            let turns = &state.turns;
            let runs = |thread: &ThreadId, mark: i64| turns.get(thread).is_some_and(|turn| turn.mark == mark);
            let mut over = Vec::new();
            for (thread, hosted) in state.hosted.iter_mut() {
                let Some(mark) = hosted.mark else { continue };
                if !runs(thread, mark) {
                    hosted.mark = None;
                    hosted.ended_at = Some(now);
                    over.push((thread.clone(), hosted.targets.iter().cloned().collect::<Vec<_>>()));
                }
            }
            for (thread, targets) in over {
                for target in targets {
                    ended.push((target, thread.clone()));
                }
                let ids: Vec<String> = state.pending.iter().filter(|(_, p)| p.thread == thread).map(|(id, _)| id.clone()).collect();
                for id in ids {
                    let Some(p) = state.pending.remove(&id) else { continue };
                    to_caller.push((p.caller.clone(), CuaRpcReply::failed(p.caller_req.clone(), TURN_ENDED)));
                    to_target.push((p.target.clone(), CuaRpcCancel { req_id: id, thread: p.thread.clone() }));
                }
            }
            // Kept as well while the turn it was for still shows open, though
            // let go of above: held before its start was written, it may go
            // on under the same mark once its thread is held no more.
            let open = |thread: &ThreadId, mark: i64| self.transcripts.turn_view(thread).is_some_and(|view| view.turn_open && view.started_seq as i64 == mark);
            state.stopped.retain(|thread, mark| runs(thread, *mark) || open(thread, *mark));
            state.hosted.retain(|_, hosted| hosted.mark.is_some() || hosted.ended_at.is_none_or(|at| at.elapsed() < DRAIN));
        }
        for (caller, reply) in to_caller {
            self.outbox.send(&caller, &HubFrame::CuaRpcReply(reply));
        }
        for (target, cancel) in to_target {
            self.outbox.send(&target, &HubFrame::CuaRpcCancel(cancel));
        }
        for (target, thread) in ended {
            self.outbox.send(&target, &HubFrame::CuaRemoteTurnEnded(CuaRemoteTurnEnded { thread }));
        }
    }

    /// Turns whose starts are not written that the record does not run
    /// (ended, stopped or given up before they began, or held from beginning
    /// by themselves) are over: no piece may ever say so, or none for as long
    /// as the store is held up. One the record cannot be read for is left to
    /// the next look.
    async fn remote_cua_settle_ahead(&self) {
        let ahead: Vec<(ThreadId, Ahead)> = self.remote_cua.state().turns.iter().filter_map(|(thread, turn)| Some((thread.clone(), turn.held.ahead()?))).collect();
        if ahead.is_empty() {
            return;
        }
        let Some(record) = self.record.get().cloned() else { return };
        let read = record
            .read(move |store| {
                let mut over = Vec::new();
                for (thread, turn) in ahead {
                    let runs = match store.find::<Thread>(thread.as_str())? {
                        Some(row) => turn.runs(store, &row)?,
                        None => false,
                    };
                    if !runs {
                        over.push((thread, turn));
                    }
                }
                Ok(over)
            })
            .await;
        let Ok(over) = read else { return };
        if over.is_empty() {
            return;
        }
        self.remote_cua_not_run(over);
    }

    /// Lets go of turns the record was just found not to run, where they are
    /// still what it was asked of: a start written meanwhile, or another turn
    /// kept in its place, is not.
    fn remote_cua_not_run(&self, over: Vec<(ThreadId, Ahead)>) {
        {
            let mut state = self.remote_cua.state();
            for (thread, turn) in over {
                if state.turns.get(&thread).is_some_and(|kept| kept.held.ahead().as_ref() == Some(&turn)) {
                    state.turns.remove(&thread);
                }
            }
        }
        self.remote_cua_sweep();
    }

    /// Works out again the machines each link (or `only` that one) may
    /// drive, and tells each link whose list changed. A sandbox's link sees
    /// only the machines that reach a thread it runs which may drive a
    /// desktop at all; a paired machine sees every other, and is told which
    /// it is.
    async fn remote_cua_recompute(&self, only: Option<&NodeId>) {
        let links: Vec<(NodeId, Link)> = self.remote_cua.state().links.iter().filter(|(l, _)| only.is_none_or(|o| o == *l)).map(|(l, k)| (l.clone(), k.clone())).collect();
        if links.is_empty() {
            return;
        }
        let Some(record) = self.record.get().cloned() else { return };
        let threads: Vec<(NodeId, Vec<ThreadId>)> = links
            .iter()
            .filter_map(|(link, kind)| {
                let first = kind.sandbox.clone()?;
                let mut threads: Vec<ThreadId> = self.transcripts.threads_on(link).into_iter().map(|(thread, _)| thread).collect();
                if !threads.contains(&first) {
                    threads.push(first);
                }
                Some((link.clone(), threads))
            })
            .collect();
        let read = record
            .read(move |store| {
                let mut of_links: Vec<(NodeId, Vec<Reaching>)> = Vec::new();
                for (link, threads) in threads {
                    let mut reaching = Vec::new();
                    for thread in threads {
                        let facts = thread_facts(store, &thread, None)?;
                        if facts.refused.is_none() {
                            reaching.extend(facts.reaching);
                        }
                    }
                    of_links.push((link, reaching));
                }
                Ok((store.all::<Node>()?, store.all::<Place>()?, of_links))
            })
            .await;
        #[cfg(test)]
        self.outbox.paused(super::CUA_TARGETS_READ).await;
        let Ok((nodes, places, of_links)) = read else { return };
        let nodes = self.remote_cua_fresh(nodes);
        let online = |id: &NodeId| self.remote_cua_speaks(id);
        let view = Places { providers: &[], nodes: &nodes, places: &places, local: None, hub_running: true, online: &online };
        let able: Vec<&Node> = nodes.iter().filter(|n| view.remote_computer_use(n)).collect();
        {
            let mut state = self.remote_cua.state();
            for n in &nodes {
                state.names.insert(n.id.clone(), n.name.clone());
            }
        }
        let of_links: HashMap<NodeId, Vec<Reaching>> = of_links.into_iter().collect();
        for (link, kind) in links {
            let told = if kind.sandbox.is_some() {
                let reaching = of_links.get(&link).cloned().unwrap_or_default();
                let targets = able.iter().filter(|n| reaching.iter().any(|r| r.covers(&node_reach(&places, &n.id)))).map(|n| info_of(n, &places)).collect();
                CuaTargets { targets, this: None }
            } else if nodes.iter().any(|n| n.id == link && n.agent_managed.is_some()) {
                // An Agent-Managed server is told of no machine to drive, and
                // no call of its is passed on (`remote_cua_forward`).
                CuaTargets { targets: Vec::new(), this: None }
            } else {
                let targets = able.iter().filter(|n| n.id != link).map(|n| info_of(n, &places)).collect();
                CuaTargets { targets, this: nodes.iter().find(|n| n.id == link).map(|n| info_of(n, &places)) }
            };
            // Worked out for the connection it had as this began: one that
            // took its place since is told by its own link-up, and may take
            // none of it.
            let kept = |state: &State| state.links.get(&link).is_some_and(|now| now.conn == kind.conn);
            {
                let state = self.remote_cua.state();
                if !kept(&state) || state.sent.get(&link) == Some(&told) {
                    continue;
                }
            }
            if self.outbox.send_on(&link, kind.conn, &HubFrame::CuaTargets(told.clone())) {
                let mut state = self.remote_cua.state();
                if kept(&state) && self.outbox.connection(&link) == Some(kind.conn) {
                    state.sent.insert(link.clone(), told);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, name: &str) -> Node {
        Node {
            vm_reach: None,
            id: NodeId::parse(id).unwrap(),
            name: name.into(),
            public_key: String::new(),
            last_seen: None,
            revoked: false,
            carries: Default::default(),
            skills: vec![],
            mcp_servers: vec![],
            state: pill_proto::NodeState::Running,
            os: "macos".into(),
            capacity: None,
            vm: Default::default(),
            microvm: None,
            cua: Default::default(),
            computer_use: Some(ComputerUseStatus { available: true, ..Default::default() }),
            sandbox: None,
            placed: false,
            paired_by: None,
            remote_commands: false,
            remote_commands_sent: false,
            folder_access: None,
            retention: Default::default(),
            storage: None,
            spotlight: Default::default(),
            spotlight_status: None,
            agent_managed: None,
            threads_dir: None,
            home: None,
            rev: pill_proto::Revision(1),
            created_rev: pill_proto::Revision(1),
        }
    }

    /// Whatever the clock says, a turn ahead of its start is marked below
    /// zero, and never as a person's own fill is.
    #[test]
    fn a_mark_ahead_of_a_start_never_wraps_nor_reaches_a_persons_own() {
        let mut state = State::default();
        let now = 1_900_000_000_000;
        assert_eq!([state.next_ahead(now), state.next_ahead(now), state.next_ahead(now - 5), state.next_ahead(now + 9)], [-now, -now - 1, -now - 2, -now - 9], "each its own, the clock set back or not");
        for clock in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX - 1, i64::MAX] {
            for last in [0, -1, FIRST_AHEAD + 1, FIRST_AHEAD] {
                let mut state = State { last_ahead: last, ..Default::default() };
                let (first, second) = (state.next_ahead(clock), state.next_ahead(clock));
                assert!(second <= first && first < 0 && second > i64::MIN, "{clock} after {last}: {first}, then {second}");
                assert!(second < first || first == FIRST_AHEAD, "{clock} after {last}: {first} given twice");
            }
        }
    }

    #[test]
    fn a_machine_refuses_with_its_own_reason() {
        let mut n = node("nod_01JD0000000000000000000001", "Mac");
        assert_eq!(target_refusal(&n, true, true), None);
        assert!(target_refusal(&n, false, true).unwrap().contains("offline"));
        assert!(target_refusal(&n, true, false).unwrap().contains("update it"));
        n.cua.remote_enabled = false;
        assert!(target_refusal(&n, true, true).unwrap().contains("Allow from other places"));
        assert!(!askable(&n, true, true));
        n.cua.enabled = false;
        let off_here_only = target_refusal(&n, true, true).unwrap();
        assert!(off_here_only.contains("Computer use is off on Mac") && off_here_only.contains("Allow from other places"), "{off_here_only}");
        assert!(!off_here_only.contains("ask_raise") && !askable(&n, true, true), "an ask would not let other places drive it: {off_here_only}");
        n.cua.remote_enabled = true;
        assert!(askable(&n, true, true) && !askable(&n, false, true) && !askable(&n, true, false));
        n.cua.enabled = true;
        n.computer_use = Some(ComputerUseStatus { available: false, last_error: Some("no cua-driver".into()), ..Default::default() });
        assert!(target_refusal(&n, true, true).unwrap().contains("no cua-driver"));
        assert!(askable(&n, true, true));
        n.computer_use = None;
        assert!(!askable(&n, true, true), "nothing said yet: no ask");
        assert!(target_refusal(&n, true, true).is_some());
        let mut gone = node("nod_01JD0000000000000000000002", "Old");
        gone.revoked = true;
        assert!(target_refusal(&gone, true, true).is_some());
    }

    /// The `computer_use` part a refusal tells the agent to raise, as it
    /// says it: one `ask_raise` takes as it is, in the node's own words.
    fn asked_part(said: &str) -> serde_json::Value {
        const LEAD: &str = "call ask_raise with a part ";
        let from = said.find(LEAD).unwrap_or_else(|| panic!("no ask_raise guidance in {said:?}")) + LEAD.len();
        let to = from + said[from..].find(" so they get a one-click setup card").unwrap_or_else(|| panic!("no card said in {said:?}"));
        let part: serde_json::Value = serde_json::from_str(&said[from..to]).unwrap_or_else(|err| panic!("{err}: {said:?}"));
        let raised: pill_proto::ask::NewPart = serde_json::from_value(part.clone()).unwrap();
        assert!(pill_proto::ask::check_parts(&[raised]).is_empty(), "ask_raise takes it as it is: {part}");
        assert!(said.contains("Don't give up or tell the person how to fix it") && said.contains("wait for that, then try again"), "{said:?}");
        assert!(!said.contains("..") && !said.contains(": Don't") && !said.contains(", Don't"), "sentences join cleanly: {said:?}");
        part
    }

    /// Off, or unable to use its desktop: the hub's refusal tells the agent
    /// to raise a `computer_use` ask naming that machine by its id, with
    /// the permissions it reports lacking, as the node would.
    #[test]
    fn a_machine_that_can_be_set_up_is_refused_with_the_ask_to_raise() {
        use pill_proto::cua::{permission, CuaPermission, CuaPermissionState, CuaPermissions};
        let mut n = node("nod_01JD0000000000000000000001", "Mac");
        n.cua.enabled = false;
        let off = target_refusal(&n, true, true).unwrap();
        assert!(off.starts_with("Computer use is turned off on Mac. "), "{off}");
        assert_eq!(asked_part(&off), serde_json::json!({ "kind": "computer_use", "what": pill_proto::cua::ASK_WHAT, "node": n.id.as_str() }));
        assert_eq!(off, format!("Computer use is turned off on Mac. {}", ask_guidance(&[], Some(&n.id), false)), "the node's words");

        n.cua.enabled = true;
        let required = |name: &str, state| CuaPermission { required: true, ..CuaPermission::new(name, state) };
        let permissions = CuaPermissions {
            items: vec![required(permission::ACCESSIBILITY, CuaPermissionState::Granted), required(permission::SCREEN_RECORDING, CuaPermissionState::Denied)],
            checked_at: Some(1),
            ..CuaPermissions::default()
        };
        n.computer_use = Some(ComputerUseStatus { available: false, last_error: Some("the driver can't see the screen.".into()), permissions, ..Default::default() });
        let unable = target_refusal(&n, true, true).unwrap();
        assert!(unable.starts_with("Mac cannot use its desktop: the driver can't see the screen. Computer use on Mac is missing screen_recording. "), "{unable}");
        let part = asked_part(&unable);
        assert_eq!((part["node"].as_str(), &part["permissions"]), (Some(n.id.as_str()), &serde_json::json!(["screen_recording"])));
        n.computer_use = Some(ComputerUseStatus { available: false, ..Default::default() });
        let no_driver = target_refusal(&n, true, true).unwrap();
        assert!(no_driver.starts_with("Mac cannot use its desktop: its machine has no computer-use driver. Don't"), "{no_driver}");
        assert!(asked_part(&no_driver).get("permissions").is_none());
        // Nothing said, or only blanks: said as if it had said nothing.
        for blank in ["", "  ", " . "] {
            n.computer_use = Some(ComputerUseStatus { available: false, last_error: Some(blank.into()), ..Default::default() });
            let said = target_refusal(&n, true, true).unwrap();
            assert!(said.starts_with("Mac cannot use its desktop: its machine has no computer-use driver. Don't") && !said.contains(": ."), "{blank:?}: {said}");
        }
    }

    /// With no machine named and none able, the hub points the agent at the
    /// ask for the one machine an ask would set up, or for each of several;
    /// naming its own machine, off there, at an ask about its own.
    #[test]
    fn no_machine_able_points_at_the_ask_that_sets_one_up() {
        let caller = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        let mut mac = node("nod_01JD0000000000000000000001", "Mac");
        let mut mini = node("nod_01JD0000000000000000000002", "Mini");
        mac.cua.enabled = false;
        let places: Vec<Place> = Vec::new();
        let refusal = |n: &Node| target_refusal(n, true, true);
        let settable = |n: &Node| askable(n, true, true);
        let one = pick(&caller, None, false, &[&mac], refusal, settable, &places).unwrap_err();
        assert!(one.starts_with("No machine takes computer use from this place now. Computer use is turned off on Mac. "), "{one}");
        assert_eq!(asked_part(&one)["node"], mac.id.as_str());
        mini.computer_use = Some(ComputerUseStatus { available: false, ..Default::default() });
        let both = pick(&caller, None, false, &[&mac, &mini], refusal, settable, &places).unwrap_err();
        assert!(both.contains(&format!("Mac ({})", mac.id)) && both.contains(&format!("Mini ({})", mini.id)), "{both}");
        assert!(both.contains("Add `node`: that machine's node id."), "{both}");
        assert!(asked_part(&both).get("node").is_none());
        // None an ask would set up: the member's switch, as before.
        mac.cua.remote_enabled = false;
        mini.cua.remote_enabled = false;
        let none = pick(&caller, None, false, &[&mac, &mini], refusal, settable, &places).unwrap_err();
        assert!(none.contains("Allow from other places") && !none.contains("ask_raise"), "{none}");
        // Its own machine, off there: an ask about its own, naming none.
        let own = pick(&mac.id, Some("mac"), false, &[&mac], refusal, settable, &places).unwrap_err();
        assert!(own.starts_with("Mac is this thread's own machine, and its computer use is off here. "), "{own}");
        assert!(asked_part(&own).get("node").is_none());
        // None named, none to set up elsewhere, its own off there (its
        // tools given through another machine out of reach now): the ask
        // about its own, naming none.
        let own = pick(&mac.id, None, false, &[&mac, &mini], refusal, settable, &places).unwrap_err();
        assert!(own.starts_with("No machine takes computer use from this place now. Mac is this thread's own machine, and its computer use is off here. "), "{own}");
        assert!(asked_part(&own).get("node").is_none());
        mac.cua.enabled = true;
        mac.computer_use = Some(ComputerUseStatus { available: false, ..Default::default() });
        let own = pick(&mac.id, None, false, &[&mac, &mini], refusal, settable, &places).unwrap_err();
        assert!(own.contains("Mac is this thread's own machine") && asked_part(&own).get("node").is_none(), "unable there too: {own}");
        mac.computer_use = None;
        let own = pick(&mac.id, Some("mac"), false, &[&mac], refusal, settable, &places).unwrap_err();
        assert!(!own.contains("ask_raise"), "on and able there: no ask would help: {own}");
        let own = pick(&mac.id, None, false, &[&mac, &mini], refusal, settable, &places).unwrap_err();
        assert!(own.contains("Allow from other places") && !own.contains("ask_raise"), "on there: the member's switch: {own}");
    }

    #[test]
    fn a_thread_that_may_not_drive_a_desktop_is_refused_with_its_reason() {
        assert_eq!(refusal_of(ThreadState::Running, false, Some(false), false), None);
        assert!(refusal_of(ThreadState::Archived, false, Some(false), false).unwrap().contains("archived"));
        assert!(refusal_of(ThreadState::Running, true, Some(false), false).unwrap().contains("contact"));
        assert!(refusal_of(ThreadState::Running, false, Some(true), false).unwrap().contains("only reads"));
        assert!(refusal_of(ThreadState::Running, false, None, false).unwrap().contains("only reads"), "a role that cannot be read only reads");
        assert!(refusal_of(ThreadState::Asleep, false, Some(false), true).unwrap().contains("Isolated VM"));
    }

    /// A thread held to an Isolated VM drives no desktop, however it is held:
    /// set to run in one, its turn in one, left in one by its last, or a
    /// helper of a thread in one, or of one not known. One on the machine may.
    #[test]
    fn a_thread_held_to_a_vm_drives_no_desktop_however_it_is_held() {
        use pill_proto::command::Command;
        use pill_proto::targets::ExecTarget;
        use pill_record::RecordStore;
        let mut store = pill_record::SqliteStore::in_memory().unwrap();
        let now = 1_800_000_000_000;
        let member = store.init("A workspace", "The owner", now).unwrap();
        let mac: NodeId = {
            let pair: Command = serde_json::from_value(serde_json::json!({ "name": "node.pair", "args": { "name": "Mac", "public_key": format!("sha256:{}", "01".repeat(32)) } })).unwrap();
            let made = store.apply(&pill_proto::Envelope::new("pairs".to_owned(), pill_proto::Actor::Member { member: member.clone() }, pair), now).unwrap();
            let pill_proto::Output::Created { row } = made.output else { panic!("{made:?}") };
            row.id.parse().unwrap()
        };
        let report = pill_proto::vm::VmReport { available: true, reason: None, driver: pill_proto::vm::VmDriverKind::VirtualizationFramework, settings: pill_proto::vm::VmSettings::default(), active: Vec::new() };
        let said = Command::HubNodeVmReported(pill_proto::command::NodeVmReported { node: mac.clone(), report });
        store.apply(&pill_proto::Envelope::new("vm-said".to_owned(), pill_proto::Actor::Hub, said), now).unwrap();
        let mut n = 0;
        let mut thread = |title: &str| -> Thread {
            n += 1;
            let create: Command = serde_json::from_value(serde_json::json!({ "name": "thread.create", "args": { "title": title } })).unwrap();
            let made = store.apply(&pill_proto::Envelope::new(format!("c{n}"), pill_proto::Actor::Member { member: member.clone() }, create), now).unwrap();
            let pill_proto::Output::Created { row } = made.output else { panic!("{made:?}") };
            store.find::<Thread>(&row.id).unwrap().unwrap()
        };
        let (own, up, in_vm) = (thread("Drives"), thread("Leads"), thread("Leads from a VM"));
        let set: Command = serde_json::from_value(serde_json::json!({ "name": "thread.set_target", "args": { "thread": in_vm.id, "target": ExecTarget::Vm { node: mac.clone() } } })).unwrap();
        store.apply(&pill_proto::Envelope::new("in-a-vm".to_owned(), pill_proto::Actor::Member { member: member.clone() }, set), now).unwrap();
        let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(7);
        let bare = Thread { node: Some(mac.clone()), target: Some(ExecTarget::Node { node: mac.clone() }), ..own };
        let helps = |parent: &ThreadId| Some(pill_proto::ThreadParent { thread: parent.clone(), parent_as: pill_proto::ParentAs::Helper });
        let gone: ThreadId = "thr_01JD0000000000000000000009".parse().unwrap();
        for (what, row, held) in [
            ("on the machine", bare.clone(), false),
            ("beside one on the machine", Thread { parent: helps(&up.id), ..bare.clone() }, false),
            ("set to a VM", Thread { target: Some(ExecTarget::Vm { node: mac.clone() }), ..bare.clone() }, true),
            ("its turn in a VM", Thread { turn_in_vm: true, ..bare.clone() }, true),
            ("left in a VM", Thread { turn_placed_in_vm: Some(turn), ..bare.clone() }, true),
            ("beside one in a VM", Thread { parent: helps(&in_vm.id), ..bare.clone() }, true),
            ("whom it helps is not there", Thread { parent: helps(&gone), ..bare.clone() }, true),
        ] {
            let refused = thread_refusal(&store, &row).unwrap();
            match held {
                true => assert!(refused.as_deref().is_some_and(|why| why.contains("Isolated VM")), "{what}: {refused:?}"),
                false => assert_eq!(refused, None, "{what}"),
            }
        }
    }

    #[test]
    fn an_entry_keeps_to_the_key_of_its_kind() {
        let thread: ThreadId = "thr_01JD0000000000000000000009".parse().unwrap();
        let lease = EntryBody::CuaLease { lease: pill_proto::cua::CuaLeaseEvent { thread_id: thread.clone(), state: CuaLeaseState::Active, at: 1, node: None, machine: None } };
        assert!(key_fits("cua_lease:r1", &lease));
        assert!(!key_fits("cua_action:x", &lease), "never over an action's place");
        assert!(!key_fits("consult:abc", &lease), "never over another block");
        assert!(!key_fits("cua_lease:x", &EntryBody::Text { text: "no".into() }));
    }

    #[test]
    fn a_machine_is_picked_by_name_or_id_and_never_a_sharer_of_its_name_by_guess() {
        let caller = NodeId::parse("nod_01JD0000000000000000000009").unwrap();
        let mac = node("nod_01JD0000000000000000000001", "Mac");
        let mini = node("nod_01JD0000000000000000000002", "Mini");
        let twin = node("nod_01JD0000000000000000000003", "Mini");
        // A place's id names its machine too (`CuaTargetInfo::named_by`).
        let places: Vec<Place> = Vec::new();
        let ok = |_: &Node| None;
        let none = |_: &Node| false;
        let all = [&mac, &mini, &twin];
        assert_eq!(pick(&caller, Some("MAC"), false, &all, ok, none, &places), Ok(mac.id.clone()));
        assert_eq!(pick(&caller, Some(mini.id.as_str()), false, &all, ok, none, &places), Ok(mini.id.clone()), "by its id");
        assert!(pick(&caller, Some("mini"), false, &all, ok, none, &places).unwrap_err().contains("Several machines are named"));
        assert!(pick(&caller, None, false, &all, ok, none, &places).unwrap_err().contains("pass `machine`"));
        assert_eq!(pick(&caller, None, true, &all, ok, none, &places), Ok(mac.id.clone()), "any one lists the tools");
        // A machine out of reach is never among those looked at: its name is
        // never confirmed, and never collides.
        let reachable = [&mac, &mini];
        assert_eq!(pick(&caller, Some("mini"), false, &reachable, ok, none, &places), Ok(mini.id.clone()));
        let refused = pick(&caller, Some("Hidden"), false, &reachable, ok, none, &places).unwrap_err();
        assert!(refused.contains("No machine is named") && !refused.contains("Hidden ("), "{refused}");
        // The caller's own machine is never picked.
        let own = [&mac];
        assert!(pick(&mac.id, None, false, &own, ok, none, &places).is_err());
        assert!(pick(&mac.id, Some("mac"), false, &own, ok, none, &places).unwrap_err().contains("own machine"));
    }

    #[test]
    fn a_target_is_shown_with_its_places() {
        let n = node("nod_01JD0000000000000000000001", "Mac");
        let info = info_of(&n, &[]);
        assert_eq!(info.name, "Mac");
        assert!(info.places.is_empty());
        assert!(info.named_by("mac"));
    }
}
