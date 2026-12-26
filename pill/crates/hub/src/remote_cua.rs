//! Remote computer use through the hub (`pill_proto::remote_cua`): a thread
//! at one place (a cloud sandbox's link, or a paired machine) drives the
//! desktop of another machine that allows it, over the links both hold to
//! the hub already. No port is opened, nothing calls in.
//!
//! The hub is the gate, and it fails closed. A call is taken only from the
//! link that runs its thread (a sandbox's link may name only its own:
//! `link_scope`), only for a live thread that may write (never one whose
//! role only reads, or whose role cannot be read), never for a thread in an
//! Isolated VM or a contact's conversation, only during its open turn (the
//! hub's own turn mark is put on the call, whatever the caller said), never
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

use pill_proto::cua::{ComputerUseStatus, CuaActionStatus, CuaLeaseState};
use pill_proto::remote_cua::{CuaEntryFrame, CuaRemoteTurnEnded, CuaRpcCancel, CuaRpcOp, CuaRpcReply, CuaRpcReq, CuaTargetInfo, CuaTargets, REMOTE_CUA_FEATURE};
use pill_proto::targets::{node_reach, Places};
use pill_proto::transcript::EntryBody;
use pill_proto::wire::HubFrame;
use pill_proto::{Node, NodeId, Place, Reaching, Thread, ThreadId, ThreadState, Tier};

use super::Inner;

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
    /// The turn its calls are of, while it is open.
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
    /// Threads whose computer use the member stopped, by the turn: kept
    /// only while that turn is open.
    stopped: HashMap<ThreadId, i64>,
    /// What each link was last told it may drive.
    sent: HashMap<NodeId, CuaTargets>,
    /// Machines' names, for the entries said in a calling thread's list.
    names: HashMap<NodeId, String>,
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

    fn inner(&self) -> Option<Arc<Inner>> {
        self.me.get().and_then(Weak::upgrade)
    }

    /// Held, only the outbox's own lock is taken ([`crate::outbox::Outbox`]).
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Tests only: the connection `link` is kept under among those told what
    /// they may drive, if it is.
    #[cfg(test)]
    pub(super) fn kept_on(&self, link: &NodeId) -> Option<u64> {
        self.state().links.get(link).map(|kept| kept.conn)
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
}

/// Why a thread may drive no machine's desktop, if it may not: archived; a
/// contact's conversation; one that only reads (or whose role cannot be
/// read: `reads_only` is `None`); one that runs in an Isolated VM.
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
fn thread_refusal(store: &pill_record::SqliteStore, row: &Thread) -> Result<Option<String>, pill_record::StoreError> {
    let contact = row.assistant.as_ref().is_some_and(|tag| tag.contact_tier != Tier::Owner);
    let reads_only = crate::runner::reads_only_of(store, row).ok();
    let isolated = crate::targets::placing(store, row)?.is_some_and(|p| p.target.isolated());
    Ok(refusal_of(row.state, contact, reads_only, isolated))
}

fn thread_facts(store: &pill_record::SqliteStore, thread: &ThreadId) -> Result<ThreadFacts, pill_record::StoreError> {
    let Some(row) = store.find::<Thread>(thread.as_str())? else {
        return Ok(ThreadFacts { refused: Some("this thread is gone".into()), reaching: None });
    };
    let refused = thread_refusal(store, &row)?;
    let reaching = crate::reach::reaching(store, &row)?;
    Ok(ThreadFacts { refused, reaching: Some(reaching) })
}

/// A machine as a target is shown.
fn info_of(n: &Node, places: &[Place]) -> CuaTargetInfo {
    CuaTargetInfo { node: n.id.clone(), name: n.name.clone(), os: n.os.clone(), places: places.iter().filter(|p| p.node.as_ref() == Some(&n.id)).map(|p| p.id.clone()).collect() }
}

/// Why `n` takes no remote call now, in a person's words, if it does not.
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
    if !n.cua.enabled {
        return Some(format!("Computer use is off on {}", n.name));
    }
    if !n.cua.remote_enabled {
        return Some(format!("{} doesn't take computer use from other places: turn on \u{201c}Allow from other places\u{201d} in Places \u{2192} Computer use", n.name));
    }
    match &n.computer_use {
        Some(status) if status.available => None,
        Some(status) => Some(format!("{} cannot use its desktop: {}", n.name, status.last_error.clone().unwrap_or_else(|| "its machine has no computer-use driver".into()))),
        None => Some(format!("{} has not said it runs computer use", n.name)),
    }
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
/// counted as sharing a name. Why not, in a person's words.
fn pick(
    caller: &NodeId,
    asked: Option<&str>,
    listing: bool,
    machines: &[&Node],
    refusal: impl Fn(&Node) -> Option<String>,
    places: &[Place],
) -> Result<NodeId, String> {
    let able: Vec<&Node> = machines.iter().copied().filter(|n| &n.id != caller && refusal(n).is_none()).collect();
    let listed = |of: &[&Node]| of.iter().map(|n| format!("{} ({})", n.name, n.id)).collect::<Vec<_>>().join(", ");
    match asked.map(str::trim).filter(|a| !a.is_empty()) {
        None => match able.as_slice() {
            [] => Err("No machine takes computer use from this place now: turn on \u{201c}Allow from other places\u{201d} for an online machine in Places \u{2192} Computer use.".into()),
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
                return Err(format!("{} is this thread's own machine, and its computer use is off here", n.name));
            }
            match refusal(n) {
                Some(why) => Err(why),
                None => Ok(n.id.clone()),
            }
        }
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

    /// The member stopped `thread`'s computer use: for the rest of its open
    /// turn no call of it is passed on, and each under way is cancelled now.
    /// A thread with no open turn has nothing to stop here.
    pub(super) fn remote_cua_stop_thread(&self, thread: &ThreadId) {
        let mark = self.transcripts.view(thread).filter(|v| v.turn_open).map(|v| v.started_seq as i64);
        let (to_caller, to_target) = {
            let mut state = self.remote_cua.state();
            if let Some(mark) = mark {
                state.stopped.insert(thread.clone(), mark);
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

    /// Whether `caller` runs `thread` in the turn `mark` (a call), or runs it
    /// at all (a list of tools): why not, if it does not.
    fn remote_cua_turn_check(&self, caller: &NodeId, thread: &ThreadId, call: bool, mark: Option<i64>) -> Result<(), String> {
        let Some(view) = self.transcripts.view(thread).filter(|v| v.held_by(caller)) else {
            return Err("this thread does not run at this place".into());
        };
        let now = view.turn_open.then_some(view.started_seq as i64);
        if call && (now.is_none() || now != mark) {
            return Err(TURN_ENDED.into());
        }
        Ok(())
    }

    async fn remote_cua_forward(&self, caller: &NodeId, mut req: CuaRpcReq) -> Result<(), String> {
        // Only the place that runs the thread calls for it.
        let Some(view) = self.transcripts.view(&req.thread).filter(|v| v.held_by(caller)) else {
            return Err("this thread does not run at this place".into());
        };
        let call = matches!(req.op, CuaRpcOp::Call { .. });
        let mark = view.turn_open.then_some(view.started_seq as i64);
        if call && mark.is_none() {
            return Err(TURN_ENDED.into());
        }
        if call && mark.is_some_and(|m| self.remote_cua.state().stopped.get(&req.thread) == Some(&m)) {
            return Err(STOPPED.into());
        }
        let Some(record) = self.record.get().cloned() else { return Err("the hub is not ready".into()) };
        let thread = req.thread.clone();
        let (facts, nodes, places) = record
            .read(move |store| Ok((thread_facts(store, &thread)?, store.all::<Node>()?, store.all::<Place>()?)))
            .await
            .map_err(|err| format!("the hub could not check this thread just now: {err}"))?;
        if let Some(why) = facts.refused {
            return Err(why);
        }
        let Some(reaching) = facts.reaching else { return Err("this thread is gone".into()) };
        let nodes = self.remote_cua_fresh(nodes);
        // Only machines whose place reaches the thread are ever looked at.
        let machines: Vec<&Node> = nodes.iter().filter(|n| n.is_machine() && reaching.covers(&node_reach(&places, &n.id))).collect();
        let refusal = |n: &Node| target_refusal(n, self.remote_cua_online(&n.id), self.remote_cua_speaks(&n.id));
        let target = pick(caller, req.target.as_deref(), !call, &machines, refusal, &places)?;
        let name = nodes.iter().find(|n| n.id == target).map(|n| n.name.clone()).unwrap_or_default();
        let hub_id = format!("rcua-{}", self.remote_cua.next.fetch_add(1, Ordering::Relaxed) + 1);
        {
            let mut state = self.remote_cua.state();
            // Its turn as it stands now, after the record was read: one that
            // ended or moved on meanwhile is never passed on.
            self.remote_cua_turn_check(caller, &req.thread, call, mark)?;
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

    /// A turn whose piece said it ended: the machines it drove let go now.
    pub(super) fn remote_cua_turn_closed(&self, thread: &ThreadId) {
        let known = {
            let state = self.remote_cua.state();
            state.hosted.contains_key(thread) || state.stopped.contains_key(thread)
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
            let late: Vec<String> = state.pending.iter().filter(|(_, p)| p.deadline <= now).map(|(id, _)| id.clone()).collect();
            for id in late {
                let Some(p) = state.pending.remove(&id) else { continue };
                to_caller.push((p.caller.clone(), CuaRpcReply::failed(p.caller_req.clone(), "the machine took too long to answer")));
                to_target.push((p.target.clone(), CuaRpcCancel { req_id: id, thread: p.thread.clone() }));
            }
            let open = |thread: &ThreadId, mark: i64| self.transcripts.view(thread).is_some_and(|v| v.turn_open && v.started_seq as i64 == mark);
            let mut over = Vec::new();
            for (thread, hosted) in state.hosted.iter_mut() {
                let Some(mark) = hosted.mark else { continue };
                if !open(thread, mark) {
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
            state.stopped.retain(|thread, mark| open(thread, *mark));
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
                        let facts = thread_facts(store, &thread)?;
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
                // An Agent-Managed server is told of no machine to drive.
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
            agent_managed: None,
            threads_dir: None,
            rev: pill_proto::Revision(1),
            created_rev: pill_proto::Revision(1),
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
        n.cua.enabled = false;
        assert!(target_refusal(&n, true, true).unwrap().contains("Computer use is off on Mac"));
        n.cua.enabled = true;
        n.cua.remote_enabled = true;
        n.computer_use = Some(ComputerUseStatus { available: false, last_error: Some("no cua-driver".into()), ..Default::default() });
        assert!(target_refusal(&n, true, true).unwrap().contains("no cua-driver"));
        n.computer_use = None;
        assert!(target_refusal(&n, true, true).is_some());
        let mut gone = node("nod_01JD0000000000000000000002", "Old");
        gone.revoked = true;
        assert!(target_refusal(&gone, true, true).is_some());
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
        let all = [&mac, &mini, &twin];
        assert_eq!(pick(&caller, Some("MAC"), false, &all, ok, &places), Ok(mac.id.clone()));
        assert_eq!(pick(&caller, Some(mini.id.as_str()), false, &all, ok, &places), Ok(mini.id.clone()), "by its id");
        assert!(pick(&caller, Some("mini"), false, &all, ok, &places).unwrap_err().contains("Several machines are named"));
        assert!(pick(&caller, None, false, &all, ok, &places).unwrap_err().contains("pass `machine`"));
        assert_eq!(pick(&caller, None, true, &all, ok, &places), Ok(mac.id.clone()), "any one lists the tools");
        // A machine out of reach is never among those looked at: its name is
        // never confirmed, and never collides.
        let reachable = [&mac, &mini];
        assert_eq!(pick(&caller, Some("mini"), false, &reachable, ok, &places), Ok(mini.id.clone()));
        let refused = pick(&caller, Some("Hidden"), false, &reachable, ok, &places).unwrap_err();
        assert!(refused.contains("No machine is named") && !refused.contains("Hidden ("), "{refused}");
        // The caller's own machine is never picked.
        let own = [&mac];
        assert!(pick(&mac.id, None, false, &own, ok, &places).is_err());
        assert!(pick(&mac.id, Some("mac"), false, &own, ok, &places).unwrap_err().contains("own machine"));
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
