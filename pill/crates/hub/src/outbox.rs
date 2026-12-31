//! Where a frame for a node goes: the one connection the node has now.
//!
//! A node has one connection at a time. A second connection from the same
//! node takes the place of the first, and from then on every frame for that
//! node, an acknowledgement of a piece the first connection brought
//! included, goes out on the second.
//!
//! Connections are numbered in the order they were dialled, as each is
//! accepted (a sandbox's link, as it is dialled) and before anything is read
//! of it, and a node only ever goes on to a higher one: an older connection
//! held up on its way here never takes a newer one's place, nor that of one
//! that came and went meanwhile ([`Put::Superseded`]).
//!
//! Each connection's queue is bounded ([`DEFAULT_BOUND`] frames). A node that
//! reads so slowly that its queue fills is cut off rather than let the hub
//! grow without end: the connection is dropped from here and told to close,
//! and the node catches up from what is durable (its spool, the hub's
//! welcome, the orders kept on disk) when it dials again.
//!
//! Acknowledgements of pieces do not take room in that queue: each
//! connection keeps the latest piece acknowledged per thread aside
//! ([`Acks`]), and its writer sends what has gathered whenever it wakes. A
//! node streaming on more threads than the queue holds is acknowledged as
//! fast as it is written, without being cut for it.
//!
//! A link is a paired node's ([`LinkKind::Node`]) or a cloud thread
//! sandbox's the hub dialled ([`LinkKind::Sandbox`]). Both take frames the
//! same way, by their id; only a node's are ever listed ([`Outbox::nodes`]),
//! so nothing meant for the workspace's machines (settings, updates, health,
//! a fallback place to run) ever reaches a sandbox.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use pill_proto::wire::{self, Ack, HubFrame};
use pill_proto::{NodeId, SandboxProviderId, ThreadId};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::mpsc::{self, Receiver, Sender};
use tokio::sync::Notify;

/// How many frames may wait for one node's connection.
///
/// Large enough to absorb the burst a reconnect replays (settings, harness
/// catalogs, every running thread's `NodeUp` work and a fleet's orders)
/// while the writer drains it, yet still bounded so a node that truly stops
/// reading is cut ([`TOO_FAR_BEHIND`]).
pub const DEFAULT_BOUND: usize = 4096;

/// Why a connection was cut for falling behind.
pub const TOO_FAR_BEHIND: &str = "the node fell too far behind reading; dial again to catch up";

/// What a connection's writer is handed.
#[derive(Debug)]
pub enum Out {
    /// A frame, already as text.
    Frame(String),
    /// Send what is waiting, the answer to a ping among it.
    Flush,
    /// Close the connection, saying why.
    Close(String),
}

/// How a graceful close ([`Outbox::close_graceful`]) went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The node had no connection: nothing was closed.
    Absent,
    /// The connection ended within the time given.
    Ended,
    /// It did not, or its queue had no room for the close: it was cut.
    Cut,
}

/// The acknowledgements waiting for one connection: the latest piece per
/// thread, outside its bounded queue, and the signal that wakes its writer.
#[derive(Clone, Default)]
pub struct Acks {
    pending: Arc<Mutex<HashMap<ThreadId, u64>>>,
    wake: Arc<Notify>,
}

impl Acks {
    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<ThreadId, u64>> {
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Notes that the thread's pieces up to `seq` are written. A later one
    /// for the same thread takes its place; an earlier one changes nothing.
    pub fn put(&self, thread: ThreadId, seq: u64) {
        let mut pending = self.pending();
        let have = pending.entry(thread).or_insert(seq);
        *have = (*have).max(seq);
        drop(pending);
        // A permit is stored when the writer is busy, so it is not missed.
        self.wake.notify_one();
    }

    /// Everything gathered so far, taken out.
    pub fn take(&self) -> Vec<Ack> {
        self.pending().drain().map(|(thread, seq)| Ack { thread, seq }).collect()
    }

    /// Resolves when an acknowledgement has been put since the last wake.
    pub async fn woken(&self) {
        self.wake.notified().await;
    }
}

/// What the other end of a connection reads and does, as its hello said:
/// what a frame written to that connection may hold. Kept with the
/// connection itself ([`Line::speaks`]), so whatever finds it there
/// ([`Outbox::connected`]) reads this of the same one, never of the one
/// before it nor as nothing until the runner takes its `NodeUp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Speaks {
    /// It runs Isolated VMs: one that does not is never sent an isolated
    /// turn.
    pub microvm: bool,
    /// It gives its VMs the network as told: one that does not is never
    /// sent a turn whose VM must be kept narrower than the default.
    pub microvm_network: bool,
    /// It reads a steer's `ephemeral`: one that does not is never sent a
    /// durable steer of the hub's own, which it would drop.
    pub durable_steer: bool,
    /// It reads a steer's `only_running`: one that does not is never sent a
    /// member's or an agent's durable steer again after a reconnect.
    pub steer_only_running: bool,
    /// It takes a turn's file descriptors apart from its words: one that
    /// does not is sent them folded into the words.
    pub attachment_notes: bool,
    /// Its engine sends a turn's PDFs natively (MM-2): on any other a turn's
    /// input takes no PDF, so none is dropped there unsaid.
    pub native_pdf: bool,
    /// It copies only a file's preview where the hub keeps the file itself by
    /// its path ([`pill_proto::wire::StagedAttachment::original_by_path`],
    /// MM-3): one that does not is handed such a file by its path alone.
    pub staged_by_path: bool,
    /// It speaks computer use: one that does not is never sent the member's
    /// stops and restarts.
    pub computer_use: bool,
    /// It says whether a thread holds background work of any kind.
    pub holds_background: bool,
    /// It reads a message of the hub's own as one
    /// ([`pill_proto::transcript::MessageFrom::System`]): one that does not is
    /// told it as from the thread itself.
    pub system_message: bool,
    /// It numbers a thread it makes after the base it is given
    /// ([`pill_proto::wire::CreateThread::base`]): a fork is never made on
    /// one that does not.
    pub create_base: bool,
    /// It takes a handoff the hub compiled, and the entries said of it: a
    /// turn moved to another harness there is sent its history and its
    /// slot, and its engine replays nothing of its own.
    pub cross_harness: bool,
    /// It rotates a thread's harness session in place: only it is sent
    /// `fresh_session` and a continuity brief.
    pub session_rotation: bool,
    /// It keeps a handoff's slot draining, its turns on slot leases (NH-3).
    pub draining_slots: bool,
    /// It reads a project tag in a message's `mentions`: one that does not
    /// would refuse a frame that holds one.
    pub project_mentions: bool,
    /// It runs a compaction turn of the hub's own.
    pub hub_compact: bool,
    /// It fills a vaulted card's field into a page.
    pub fills_cards: bool,
    /// It fills a vaulted login's field into a page.
    pub fills_logins: bool,
    /// It fills one wherever its owner allows it: into any secure page, and
    /// through computer use. One that does not takes no order that names no
    /// site of the login's, or that is for computer use.
    pub fills_logins_anywhere: bool,
    /// It reads which frame of the page a fill is for: one that does not
    /// would fill another ([`pill_proto::wire::VaultCardFill::frame_host`]).
    pub fill_frame_host: bool,
    /// It says whether the thread that asks for a run is in one of its
    /// Isolated VMs ([`pill_proto::wire::HelperFrame::in_vm`]): the word of
    /// one that does not is none.
    pub helper_in_vm: bool,
    /// It ends what a thread left on the machine apart from the thread's
    /// Isolated VM, and by itself as a turn takes the thread into that VM
    /// ([`pill_proto::wire::HOST_END_FEATURE`]): one that does not ends the
    /// thread there whole.
    pub host_end: bool,
}

impl Speaks {
    /// What `features`, those a hello and this hub both know, say.
    pub fn of(features: &[impl AsRef<str>]) -> Speaks {
        let says = |feature: &str| features.iter().any(|f| f.as_ref() == feature);
        let microvm = says("microvm");
        let cross_harness = says(wire::CROSS_HARNESS_HANDOFF_FEATURE) && says(wire::THREAD_ENTRY_FEATURE);
        Speaks {
            microvm,
            microvm_network: microvm && says("microvm_network"),
            durable_steer: says("durable_steer"),
            steer_only_running: says(wire::STEER_ONLY_RUNNING_FEATURE),
            attachment_notes: says(wire::ATTACHMENT_NOTES_FEATURE),
            native_pdf: says(wire::NATIVE_PDF_FEATURE),
            staged_by_path: says(wire::STAGED_BY_PATH_FEATURE),
            computer_use: says(pill_proto::cua::CUA_FEATURE),
            holds_background: says(wire::HOLDS_BACKGROUND_FEATURE),
            system_message: says(wire::SYSTEM_MESSAGE_FEATURE),
            create_base: says(wire::CREATE_BASE_FEATURE),
            cross_harness,
            session_rotation: says(wire::SESSION_ROTATION_FEATURE),
            draining_slots: cross_harness && says(wire::DRAINING_SLOTS_FEATURE),
            project_mentions: says(wire::PROJECT_MENTIONS_FEATURE),
            hub_compact: says(wire::HUB_COMPACT_FEATURE),
            fills_cards: says(pill_proto::vault::VAULT_CARD_FILL_FEATURE),
            fills_logins: says(pill_proto::vault::VAULT_LOGIN_FILL_FEATURE),
            fills_logins_anywhere: says(pill_proto::vault::VAULT_LOGIN_FILL_FEATURE) && says(pill_proto::vault::VAULT_LOGIN_ANYWHERE_FEATURE),
            fill_frame_host: says(pill_proto::vault::VAULT_FILL_FRAME_HOST_FEATURE),
            helper_in_vm: says(wire::HELPER_IN_VM_FEATURE),
            host_end: says(wire::HOST_END_FEATURE),
        }
    }

    /// The same, of a cloud thread sandbox's link: it runs no Isolated VM,
    /// drives no one's desktop and fills no card or login, whatever its
    /// build could.
    pub fn in_sandbox(self) -> Speaks {
        Speaks { microvm: false, microvm_network: false, computer_use: false, fills_cards: false, fills_logins: false, fills_logins_anywhere: false, fill_frame_host: false, helper_in_vm: false, host_end: false, ..self }
    }
}

/// A node's present connection, by its number, and what it reads: of one
/// and the same connection ([`Outbox::link`]).
pub type Link = (u64, Speaks);

/// One connection's way out: its queue, its acknowledgements, and the
/// signal that cuts it when the queue is full and a close could not wait
/// in it.
#[derive(Clone)]
pub struct Line {
    pub tx: Sender<Out>,
    pub acks: Acks,
    /// What its other end said it reads ([`Line::speaking`]).
    pub speaks: Speaks,
    cut: Arc<Notify>,
    reason: Arc<Mutex<Option<String>>>,
}

impl Line {
    /// The line to an end that reads what `speaks` says: said before it is
    /// put ([`Outbox::put`]), so it is never routable without.
    pub fn speaking(self, speaks: Speaks) -> Line {
        Line { speaks, ..self }
    }

    /// Resolves when the connection is to be closed from outside its queue,
    /// with why.
    pub async fn cut(&self) -> String {
        self.cut.notified().await;
        self.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone().unwrap_or_else(|| TOO_FAR_BEHIND.to_owned())
    }

    /// Tells the connection to close: in its queue when there is room,
    /// else by its cut signal.
    pub fn close(&self, why: &str) {
        if let Err(TrySendError::Full(_)) = self.tx.try_send(Out::Close(why.to_owned())) {
            self.cut_now(why);
        }
    }

    fn cut_now(&self, why: &str) {
        *self.reason.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(why.to_owned());
        // A permit is stored when no one waits yet, so it is not missed.
        self.cut.notify_one();
    }
}

/// What is at the other end of a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// A paired node, which dialled the hub.
    Node,
    /// The sandbox server of one thread's cloud sandbox, which the hub
    /// dialled. Never a node: no row, no key, never listed.
    Sandbox { provider: SandboxProviderId, sandbox_id: String, thread: ThreadId },
}

/// Where a thread's turns are sent: a node, or a cloud sandbox's link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerLink {
    Node(NodeId),
    Sandbox { link: NodeId, provider: SandboxProviderId, sandbox_id: String },
}

impl RunnerLink {
    /// The id frames for it are sent under.
    pub fn id(&self) -> &NodeId {
        match self {
            RunnerLink::Node(node) => node,
            RunnerLink::Sandbox { link, .. } => link,
        }
    }
}

/// What a connection offered as a node's ([`Outbox::put`]) came to. Never
/// passed over outside this crate's own unit tests, most of which put a
/// node's first connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(test), must_use = "a superseded connection was told to close: nothing may be kept or said of it")]
pub enum Put {
    /// It is the node's connection, which had none.
    Put,
    /// It is the node's connection, in place of the one it had.
    Replaced,
    /// The node had a newer connection already, here still or gone since:
    /// this one was told to close, and nothing changed for it.
    Superseded,
}

impl Put {
    /// Whether the connection is the node's now.
    pub fn installed(self) -> bool {
        self != Put::Superseded
    }
}

/// What a connection is told as a newer one of its node's is in its place.
pub const NEWER_CONNECTION: &str = "a newer connection from this node took its place";

/// The connections of every node and link, under the one lock.
#[derive(Default)]
struct Conns {
    /// The one each has now.
    active: HashMap<NodeId, (u64, Line)>,
    /// The highest number each ever had: kept once that connection is gone,
    /// so an older one never comes in after it. A sandbox link's goes as the
    /// link is let go ([`Outbox::forget_sandbox`]).
    highest: HashMap<NodeId, u64>,
}

#[derive(Clone)]
pub struct Outbox {
    /// Taken last: no other lock is ever taken while it is held.
    conns: Arc<Mutex<Conns>>,
    /// The ids that are sandbox links, kept while the hub knows the
    /// sandbox (connected or not). Every other id is a node's.
    sandboxes: Arc<Mutex<HashMap<NodeId, LinkKind>>>,
    bound: usize,
    /// Connections cut because their queue was full.
    overflows: Arc<AtomicU64>,
    /// Woken each time a connection is forgotten or replaced here
    /// ([`Outbox::take`], [`Outbox::drop_node`], [`Outbox::put`], a cut for
    /// falling behind): what [`Outbox::close_graceful`] and
    /// [`Outbox::wait_moved`] wait on.
    ended: Arc<Notify>,
    /// Woken each time a connection is made a node's ([`Outbox::put`]):
    /// what [`Outbox::wait_connected`] waits on.
    arrived: Arc<Notify>,
    /// Tests only: where the runner stops next, by name
    /// ([`Outbox::pause_at`]).
    #[cfg(test)]
    pauses: Arc<Mutex<HashMap<&'static str, Pause>>>,
    /// Tests only: the threads whose turns' ends never reach the runner
    /// ([`Outbox::drop_ends_of`]).
    #[cfg(test)]
    ends_dropped: Arc<Mutex<std::collections::HashSet<ThreadId>>>,
}

/// Tests only: signalled as a pause is reached, and what it waits for.
#[cfg(test)]
type Pause = (Arc<Notify>, Arc<Notify>);

impl Default for Outbox {
    fn default() -> Outbox {
        Outbox::with_bound(DEFAULT_BOUND)
    }
}

impl Outbox {
    /// An outbox whose connections each hold at most `bound` frames.
    pub fn with_bound(bound: usize) -> Outbox {
        Outbox { conns: Arc::default(), sandboxes: Arc::default(), bound: bound.max(1), overflows: Arc::default(), ended: Arc::default(), arrived: Arc::default(), #[cfg(test)] pauses: Arc::default(), #[cfg(test)] ends_dropped: Arc::default() }
    }

    /// Tests only: the runner stops the next time it comes to `point`
    /// ([`Outbox::paused`]), once: the first is signalled there, and it
    /// waits for the second. A connection can be replaced or dropped
    /// exactly there meanwhile.
    #[cfg(test)]
    pub(crate) fn pause_at(&self, point: &'static str) -> Pause {
        let pause = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        self.pauses.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(point, pause.clone());
        pause
    }

    /// Tests only: stops here when asked to ([`Outbox::pause_at`]).
    #[cfg(test)]
    pub(crate) async fn paused(&self, point: &'static str) {
        let pause = self.pauses.lock().unwrap_or_else(std::sync::PoisonError::into_inner).remove(point);
        if let Some((reached, go)) = pause {
            reached.notify_one();
            go.notified().await;
        }
    }

    /// Tests only: from now on (`drop`), or no longer, this hub's runner
    /// never hears of an end of `thread`'s turns by its mark: of this hub
    /// alone, where `PILL_HUB_TEST_DROP_END_MARKS` is its whole process's.
    #[cfg(test)]
    pub(crate) fn drop_ends_of(&self, thread: &ThreadId, drop: bool) {
        let mut dropped = self.ends_dropped.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match drop {
            true => dropped.insert(thread.clone()),
            false => dropped.remove(thread),
        };
    }

    /// Tests only: whether `thread`'s ends are dropped ([`Outbox::drop_ends_of`]).
    #[cfg(test)]
    pub(crate) fn drops_ends_of(&self, thread: &ThreadId) -> bool {
        self.ends_dropped.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(thread)
    }

    fn sandboxes(&self) -> std::sync::MutexGuard<'_, HashMap<NodeId, LinkKind>> {
        self.sandboxes.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Marks `link` as a thread sandbox's: from now on it is never listed
    /// among the nodes, connected or not.
    pub fn register_sandbox(&self, link: &NodeId, provider: SandboxProviderId, sandbox_id: String, thread: ThreadId) {
        self.sandboxes().insert(link.clone(), LinkKind::Sandbox { provider, sandbox_id, thread });
    }

    /// Waits, at most `within`, for the node to have a connection. `true`
    /// at once when it has one now; `false` when none came in time.
    pub async fn wait_connected(&self, node: &NodeId, within: std::time::Duration) -> bool {
        let came = async {
            loop {
                let notified = self.arrived.notified();
                tokio::pin!(notified);
                // Enabled before the check, so a put between the two is not missed.
                notified.as_mut().enable();
                if self.connected(node) {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(within, came).await.is_ok()
    }

    /// Waits, at most `within`, until `conn` is no longer the node's
    /// connection: gone, or another in its place. `true` at once when it is
    /// not now; `false` when it still is once the wait is over.
    pub async fn wait_moved(&self, node: &NodeId, conn: u64, within: std::time::Duration) -> bool {
        let moved = async {
            loop {
                let notified = self.ended.notified();
                tokio::pin!(notified);
                // Enabled before the check, so an end between the two is not missed.
                notified.as_mut().enable();
                if self.connection(node) != Some(conn) {
                    return;
                }
                notified.await;
            }
        };
        tokio::time::timeout(within, moved).await.is_ok()
    }

    /// Forgets a sandbox link once its sandbox is gone, dropping its
    /// connection if it has one, and the numbers of those it had. Whoever
    /// puts lines for links keeps one still on its way from coming in after
    /// this: nothing here tells it from a new link's first.
    pub fn forget_sandbox(&self, link: &NodeId, why: &str) {
        let removed = {
            let mut conns = self.conns();
            conns.highest.remove(link);
            conns.active.remove(link)
        };
        if let Some((_, line)) = removed {
            line.close(why);
            self.ended.notify_waiters();
        }
        self.sandboxes().remove(link);
    }

    /// Whether `id` is a cloud thread sandbox's link.
    pub fn is_sandbox_link(&self, id: &NodeId) -> bool {
        self.sandboxes().contains_key(id)
    }

    /// What `id` is: a sandbox link, a node connected now, or unknown.
    pub fn link_kind(&self, id: &NodeId) -> Option<LinkKind> {
        if let Some(kind) = self.sandboxes().get(id) {
            return Some(kind.clone());
        }
        self.conns().active.contains_key(id).then_some(LinkKind::Node)
    }

    fn conns(&self) -> std::sync::MutexGuard<'_, Conns> {
        self.conns.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A connection's queue, at this outbox's bound.
    pub fn line(&self) -> (Line, Receiver<Out>) {
        let (tx, rx) = mpsc::channel(self.bound);
        (Line { tx, acks: Acks::default(), speaks: Speaks::default(), cut: Arc::new(Notify::new()), reason: Arc::default() }, rx)
    }

    /// How many connections were cut for falling behind.
    pub fn overflows(&self) -> u64 {
        self.overflows.load(Ordering::Relaxed)
    }

    /// Whether `conn` is newer than every connection the node has had: one
    /// [`Outbox::put`] would take.
    pub fn accepts(&self, node: &NodeId, conn: u64) -> bool {
        self.conns().highest.get(node).is_none_or(|high| conn > *high)
    }

    /// Makes `conn` the node's connection, and tells the one it had, if any,
    /// to close: only one newer than every connection the node has had
    /// ([`Outbox::accepts`]). Any other is told to close itself, and changes
    /// nothing.
    pub fn put(&self, node: &NodeId, conn: u64, line: Line) -> Put {
        let mut conns = self.conns();
        if conns.highest.get(node).is_some_and(|high| conn <= *high) {
            drop(conns);
            line.close(NEWER_CONNECTION);
            return Put::Superseded;
        }
        conns.highest.insert(node.clone(), conn);
        let before = conns.active.insert(node.clone(), (conn, line));
        drop(conns);
        self.arrived.notify_waiters();
        match before {
            Some((_, old)) => {
                old.close(NEWER_CONNECTION);
                self.ended.notify_waiters();
                Put::Replaced
            }
            None => Put::Put,
        }
    }

    /// Tests only: a number for the node's next connection, above every one
    /// it has had.
    #[cfg(test)]
    pub(crate) fn next_conn(&self, node: &NodeId) -> u64 {
        self.conns().highest.get(node).map_or(1, |high| high + 1)
    }

    /// Forgets the node's connection, if `conn` is still the one it has.
    /// `true` when the node is now away.
    pub fn take(&self, node: &NodeId, conn: u64) -> bool {
        let mut conns = self.conns();
        match conns.active.get(node) {
            Some((current, _)) if *current == conn => {
                conns.active.remove(node);
                drop(conns);
                self.ended.notify_waiters();
                true
            }
            _ => false,
        }
    }

    /// Drops the node's connection, whichever it is.
    pub fn drop_node(&self, node: &NodeId, why: &str) {
        let removed = self.conns().active.remove(node);
        if let Some((_, line)) = removed {
            line.close(why);
            self.ended.notify_waiters();
        }
    }

    /// Closes the node's connection in its turn: after every frame queued
    /// for it before is written, with a close frame, and waits, at most
    /// `within`, for the connection to end (its server forgets it with
    /// [`Outbox::take`] once the other end closed too, or it is replaced or
    /// dropped meanwhile). Past `within` with the same connection still
    /// here, or with no room in its queue for the close, it is cut, as a
    /// node too far behind is. That the connection ended says nothing of
    /// what the node did with the frames: ask it to answer an order sent
    /// after them for that.
    pub async fn close_graceful(&self, node: &NodeId, why: &str, within: std::time::Duration) -> Closed {
        let Some((conn, line)) = self.conns().active.get(node).cloned() else { return Closed::Absent };
        let holds = || self.conns().active.get(node).is_some_and(|(current, _)| *current == conn);
        match line.tx.try_send(Out::Close(why.to_owned())) {
            // No room to close in its turn: cut now.
            Err(TrySendError::Full(_)) => {
                self.cut_if(node, conn, why);
                return Closed::Cut;
            }
            // Its writer is done already: the connection is ending.
            Err(TrySendError::Closed(_)) | Ok(()) => {}
        }
        let ended = async {
            loop {
                let notified = self.ended.notified();
                tokio::pin!(notified);
                notified.as_mut().enable();
                if !holds() {
                    return;
                }
                notified.await;
            }
        };
        if tokio::time::timeout(within, ended).await.is_ok() {
            return Closed::Ended;
        }
        self.cut_if(node, conn, why);
        Closed::Cut
    }

    /// Forgets the node's connection and cuts it at once, if `conn` is
    /// still the one it has.
    fn cut_if(&self, node: &NodeId, conn: u64, why: &str) {
        let removed = {
            let mut conns = self.conns();
            match conns.active.get(node) {
                Some((current, _)) if *current == conn => conns.active.remove(node),
                _ => None,
            }
        };
        if let Some((_, line)) = removed {
            line.cut_now(why);
            self.ended.notify_waiters();
        }
    }

    /// Tells every node's connection to close, saying why: the hub is
    /// stopping or restarting. Returns how many there were.
    pub fn close_all(&self, why: &str) -> usize {
        let lines: Vec<Line> = self.conns().active.drain().map(|(_, (_, line))| line).collect();
        for line in &lines {
            line.close(why);
        }
        self.ended.notify_waiters();
        lines.len()
    }

    /// Which of the node's connections is the present one. Each has its
    /// own number.
    pub fn connection(&self, node: &NodeId) -> Option<u64> {
        self.conns().active.get(node).filter(|(_, line)| !line.tx.is_closed()).map(|(conn, _)| *conn)
    }

    /// The node's present connection and what it reads, of one and the same
    /// connection; None when it has none. What is made of several reads of
    /// it is made of one of these, and sent on that connection alone
    /// ([`Outbox::send_text_on`]).
    pub fn link(&self, node: &NodeId) -> Option<Link> {
        self.conns().active.get(node).filter(|(_, line)| !line.tx.is_closed()).map(|(conn, line)| (*conn, line.speaks))
    }

    /// What the node's present connection reads: nothing when it has none.
    pub fn speaks(&self, node: &NodeId) -> Speaks {
        self.link(node).map(|(_, speaks)| speaks).unwrap_or_default()
    }

    /// Whether a line is kept for the node now, open or closing: one put
    /// ([`Outbox::put`]) and not yet forgotten.
    pub fn holds_line(&self, node: &NodeId) -> bool {
        self.conns().active.contains_key(node)
    }

    pub fn connected(&self, node: &NodeId) -> bool {
        self.conns().active.get(node).is_some_and(|(_, line)| !line.tx.is_closed())
    }

    /// The nodes connected now: never a sandbox link.
    pub fn nodes(&self) -> Vec<NodeId> {
        let ids: Vec<NodeId> = self.conns().active.keys().cloned().collect();
        let sandboxes = self.sandboxes();
        let mut nodes: Vec<NodeId> = ids.into_iter().filter(|id| !sandboxes.contains_key(id)).collect();
        nodes.sort();
        nodes
    }

    /// Sends a frame to the node's connection. `false` when it has none.
    pub fn send(&self, node: &NodeId, frame: &HubFrame) -> bool {
        match serde_json::to_string(frame) {
            Ok(text) => self.send_text(node, text),
            Err(_) => false,
        }
    }

    /// [`Outbox::send`], on connection `conn` alone
    /// ([`Outbox::send_text_on`]).
    pub fn send_on(&self, node: &NodeId, conn: u64, frame: &HubFrame) -> bool {
        serde_json::to_string(frame).is_ok_and(|text| self.send_text_on(node, conn, text))
    }

    /// Acknowledges the thread's pieces up to `seq` to the node's present
    /// connection, outside its queue: it never fills the queue, and never
    /// cuts the node. `false` when the node has no connection (its next
    /// welcome says what the hub holds).
    pub fn ack(&self, node: &NodeId, thread: ThreadId, seq: u64) -> bool {
        let conns = self.conns();
        let Some((_, line)) = conns.active.get(node) else { return false };
        if line.tx.is_closed() {
            return false;
        }
        line.acks.put(thread, seq);
        true
    }

    /// Puts a frame in the node's queue without waiting. A queue that is
    /// full means the node is not keeping up: its connection is dropped
    /// from here and cut, and the frame is not sent (`false`).
    pub fn send_text(&self, node: &NodeId, text: String) -> bool {
        self.queue(node, None, text)
    }

    /// [`Outbox::send_text`], on connection `conn` alone: a frame made for
    /// what that one reads is not sent (`false`) on one that took its place.
    pub fn send_text_on(&self, node: &NodeId, conn: u64, text: String) -> bool {
        self.queue(node, Some(conn), text)
    }

    fn queue(&self, node: &NodeId, only: Option<u64>, text: String) -> bool {
        let mut conns = self.conns();
        let Some((_, line)) = conns.active.get(node).filter(|(conn, _)| only.is_none_or(|only| only == *conn)) else { return false };
        match line.tx.try_send(Out::Frame(text)) {
            Ok(()) => true,
            Err(TrySendError::Closed(_)) => false,
            Err(TrySendError::Full(_)) => {
                let removed = conns.active.remove(node);
                drop(conns);
                if let Some((conn, line)) = removed {
                    self.overflows.fetch_add(1, Ordering::Relaxed);
                    eprintln!("pill-hub: node {node} (connection {conn}) is cut: {} frames waited for it unread", self.bound);
                    line.cut_now(TOO_FAR_BEHIND);
                    self.ended.notify_waiters();
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pill_proto::IdGen;

    #[tokio::test]
    async fn a_node_that_stops_reading_is_cut_and_its_queue_stays_bounded() {
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::with_bound(4);
        let (line, mut rx) = outbox.line();
        assert_eq!(outbox.put(&node, 7, line.clone()), Put::Put);
        // Nobody reads: four frames fit, the fifth cuts the connection.
        for n in 0..4 {
            assert!(outbox.send_text(&node, format!("frame {n}")), "frame {n} fits");
        }
        assert!(!outbox.send_text(&node, "one too many".into()));
        assert_eq!(outbox.overflows(), 1);
        assert!(!outbox.connected(&node), "the node is taken to be away");
        assert_eq!(outbox.connection(&node), None);
        // Nothing more is queued for it: the queue never grows past its bound.
        for _ in 0..1_000 {
            assert!(!outbox.send_text(&node, "later".into()));
        }
        // The connection's own task hears the cut at once, without a frame
        // having to get through its full queue.
        let why = tokio::time::timeout(std::time::Duration::from_secs(1), line.cut()).await.expect("the cut is heard");
        assert_eq!(why, TOO_FAR_BEHIND);
        let mut queued = 0;
        while rx.try_recv().is_ok() {
            queued += 1;
        }
        assert_eq!(queued, 4);
        // The node dials again: a new connection takes frames as before.
        let (again, mut rx) = outbox.line();
        outbox.put(&node, 8, again);
        assert!(outbox.send_text(&node, "caught up".into()));
        assert!(matches!(rx.try_recv(), Ok(Out::Frame(text)) if text == "caught up"));
    }

    /// What a connection reads is its line's own from the moment it is
    /// put, and goes with it; and a frame made for one connection is sent
    /// on no other.
    #[test]
    fn what_a_connection_reads_comes_and_goes_with_its_line() {
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::default();
        assert_eq!((outbox.link(&node), outbox.speaks(&node)), (None, Speaks::default()));
        let (older, newer) = (Speaks::of(&["durable_steer"]), Speaks::of(&["durable_steer", wire::PROJECT_MENTIONS_FEATURE]));
        assert!(older != newer && newer.project_mentions && !older.project_mentions);
        let (line, mut old) = outbox.line();
        outbox.put(&node, 1, line.speaking(newer));
        assert_eq!(outbox.link(&node), Some((1, newer)));
        assert!(outbox.send_text_on(&node, 1, "for the first".into()));
        // Put back to an older build: its line's word at once.
        let (line, mut rx) = outbox.line();
        outbox.put(&node, 2, line.speaking(older));
        assert_eq!(outbox.link(&node), Some((2, older)));
        assert!(!outbox.send_text_on(&node, 1, "late, for the first".into()));
        assert!(outbox.send_text_on(&node, 2, "for the second".into()));
        assert!(outbox.send_text(&node, "for whichever".into()));
        assert!(!outbox.send_on(&node, 1, &HubFrame::Unknown), "a frame too");
        let texts = |rx: &mut Receiver<Out>| std::iter::from_fn(|| rx.try_recv().ok()).filter_map(|out| if let Out::Frame(text) = out { Some(text) } else { None }).collect::<Vec<_>>();
        assert_eq!(texts(&mut old), ["for the first"]);
        assert_eq!(texts(&mut rx), ["for the second", "for whichever"]);
        // Its reader gone, the line kept still: nothing more is read there.
        drop(rx);
        assert!(outbox.holds_line(&node));
        assert_eq!((outbox.link(&node), outbox.speaks(&node)), (None, Speaks::default()));
    }

    /// What needs another feature is said only with it, and a sandbox's
    /// link is never taken to run an Isolated VM or drive a desktop.
    #[test]
    fn a_hello_says_what_its_line_reads() {
        assert_eq!(Speaks::of(&["microvm_network", wire::DRAINING_SLOTS_FEATURE, wire::CROSS_HARNESS_HANDOFF_FEATURE]), Speaks::default(), "each alone says nothing");
        // Each of the two of a turn's files by its own name.
        assert_eq!(Speaks::of(&[wire::STAGED_BY_PATH_FEATURE]), Speaks { staged_by_path: true, ..Speaks::default() });
        assert_eq!(Speaks::of(&[wire::NATIVE_PDF_FEATURE]), Speaks { native_pdf: true, ..Speaks::default() });
        let all = Speaks::of(&wire::known_features());
        let every = Speaks {
            microvm: true, microvm_network: true, durable_steer: true, steer_only_running: true, attachment_notes: true, native_pdf: true, staged_by_path: true, computer_use: true, holds_background: true,
            system_message: true, create_base: true, cross_harness: true, session_rotation: true, draining_slots: true, project_mentions: true, hub_compact: true, fills_cards: true, fills_logins: true, fills_logins_anywhere: true, fill_frame_host: true, helper_in_vm: true, host_end: true,
        };
        assert_eq!(all, every, "a node of this build reads all of it");
        assert_eq!(all.in_sandbox(), Speaks { microvm: false, microvm_network: false, computer_use: false, fills_cards: false, fills_logins: false, fills_logins_anywhere: false, fill_frame_host: false, helper_in_vm: false, host_end: false, ..every });
    }

    #[tokio::test]
    async fn acknowledgements_for_many_threads_never_fill_the_queue() {
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let outbox = Outbox::with_bound(4);
        let (line, mut rx) = outbox.line();
        outbox.put(&node, 1, line.clone());
        // Far more threads than the queue holds, each acknowledged several
        // times in one burst, with nobody reading.
        let threads: Vec<ThreadId> = (0..40).map(|_| ids.id(1)).collect();
        for seq in 1..=5u64 {
            for thread in &threads {
                assert!(outbox.ack(&node, thread.clone(), seq));
            }
        }
        // An earlier acknowledgement after a later one changes nothing.
        assert!(outbox.ack(&node, threads[0].clone(), 2));
        assert_eq!(outbox.overflows(), 0);
        assert!(outbox.connected(&node), "the node is not cut");
        assert!(rx.try_recv().is_err(), "nothing took room in the queue");
        // The writer is woken, and finds the latest of each thread, once.
        tokio::time::timeout(std::time::Duration::from_secs(1), line.acks.woken()).await.expect("the writer is woken");
        let mut acks = line.acks.take();
        acks.sort_by(|a, b| a.thread.cmp(&b.thread));
        assert_eq!(acks.len(), threads.len());
        assert!(acks.iter().all(|ack| ack.seq == 5), "{acks:?}");
        assert!(line.acks.take().is_empty());
        // Frames still go through the bounded queue.
        for n in 0..4 {
            assert!(outbox.send_text(&node, format!("frame {n}")));
        }
        assert!(outbox.connected(&node));
    }

    #[tokio::test]
    async fn a_sandbox_link_takes_frames_as_a_node_does_and_is_never_listed_among_the_nodes() {
        let mut ids = IdGen::new();
        let (node, link): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let thread: ThreadId = ids.id(1);
        let provider: SandboxProviderId = ids.id(1);
        let outbox = Outbox::with_bound(8);
        let (line, mut node_rx) = outbox.line();
        outbox.put(&node, 1, line);
        outbox.register_sandbox(&link, provider.clone(), "sb-1".into(), thread.clone());
        let (sandbox_line, mut link_rx) = outbox.line();
        outbox.put(&link, 2, sandbox_line);
        // Both take frames, acknowledgements and say they are connected.
        assert!(outbox.send_text(&node, "to the node".into()) && outbox.send_text(&link, "to the sandbox".into()));
        assert!(outbox.ack(&link, thread.clone(), 3));
        assert!(outbox.connected(&link) && outbox.connection(&link) == Some(2));
        assert!(matches!(node_rx.try_recv(), Ok(Out::Frame(t)) if t == "to the node"));
        assert!(matches!(link_rx.try_recv(), Ok(Out::Frame(t)) if t == "to the sandbox"));
        // Only the node is listed.
        assert_eq!(outbox.nodes(), vec![node.clone()]);
        assert!(outbox.is_sandbox_link(&link) && !outbox.is_sandbox_link(&node));
        assert_eq!(outbox.link_kind(&link), Some(LinkKind::Sandbox { provider, sandbox_id: "sb-1".into(), thread }));
        assert_eq!(outbox.link_kind(&node), Some(LinkKind::Node));
        // Away, it is still a sandbox link, never taken for a node.
        assert!(outbox.take(&link, 2));
        assert!(outbox.is_sandbox_link(&link) && !outbox.connected(&link));
        outbox.forget_sandbox(&link, "destroyed");
        assert_eq!(outbox.link_kind(&link), None);
        assert_eq!(RunnerLink::Node(node.clone()).id(), &node);
    }

    #[tokio::test]
    async fn a_close_that_finds_the_queue_full_still_reaches_the_connection() {
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::with_bound(1);
        let (line, _rx) = outbox.line();
        outbox.put(&node, 1, line.clone());
        assert!(outbox.send_text(&node, "fills it".into()));
        let (newer, _rx2) = outbox.line();
        assert_eq!(outbox.put(&node, 2, newer), Put::Replaced, "a newer connection takes its place");
        let why = tokio::time::timeout(std::time::Duration::from_secs(1), line.cut()).await.expect("the old one is told");
        assert!(why.contains("newer connection"), "{why}");
        assert_eq!(outbox.close_all("the hub is restarting"), 1);
    }

    /// A graceful close goes after every frame queued before it, and waits
    /// for the connection to be forgotten by its server; one whose other
    /// end never answers is cut once the wait is over. One with no
    /// connection has nothing to wait for.
    #[tokio::test]
    async fn a_graceful_close_follows_the_frames_before_it_and_waits_for_the_link_to_end() {
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let outbox = Outbox::with_bound(8);
        assert_eq!(outbox.close_graceful(&node, "nothing there", std::time::Duration::from_millis(10)).await, Closed::Absent);

        let (line, mut rx) = outbox.line();
        outbox.put(&node, 1, line.clone());
        assert!(outbox.send_text(&node, "taken back".into()));
        // The connection's server: reads its queue, and once it has written
        // the close (and the other end closed too) forgets the connection.
        let server = {
            let outbox = outbox.clone();
            let node = node.clone();
            tokio::spawn(async move {
                let mut seen = Vec::new();
                while let Some(out) = rx.recv().await {
                    match out {
                        Out::Frame(text) => seen.push(text),
                        Out::Flush => {}
                        Out::Close(why) => {
                            seen.push(format!("close: {why}"));
                            break;
                        }
                    }
                }
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                assert!(outbox.take(&node, 1));
                seen
            })
        };
        assert_eq!(outbox.close_graceful(&node, "asleep", std::time::Duration::from_secs(5)).await, Closed::Ended, "it ended in time");
        assert_eq!(server.await.unwrap(), vec!["taken back".to_owned(), "close: asleep".to_owned()]);
        assert!(!outbox.connected(&node));

        // Nobody answers: cut once the wait is over, and forgotten.
        let (line, _rx) = outbox.line();
        outbox.put(&node, 2, line.clone());
        assert_eq!(outbox.close_graceful(&node, "asleep", std::time::Duration::from_millis(50)).await, Closed::Cut);
        let why = tokio::time::timeout(std::time::Duration::from_secs(1), line.cut()).await.expect("the cut is heard");
        assert_eq!(why, "asleep");
        assert_eq!(outbox.connection(&node), None);
    }

    /// Waiting for a node to connect: at once when it is, woken by the
    /// connection that comes, and `false` when none comes in time.
    #[tokio::test]
    async fn waiting_for_a_node_to_connect_wakes_on_its_connection_or_gives_up_in_time() {
        let mut ids = IdGen::new();
        let node: NodeId = ids.id(1);
        let outbox = Outbox::with_bound(8);
        // Never connected: gives up once the wait is over.
        let started = std::time::Instant::now();
        assert!(!outbox.wait_connected(&node, std::time::Duration::from_millis(50)).await);
        assert!(started.elapsed() >= std::time::Duration::from_millis(50));
        // Connected later: woken by it, well before the wait is over.
        let waiting = {
            let outbox = outbox.clone();
            let node = node.clone();
            tokio::spawn(async move {
                let started = std::time::Instant::now();
                (outbox.wait_connected(&node, std::time::Duration::from_secs(30)).await, started.elapsed())
            })
        };
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        // Another node's connection does not end the wait.
        let other: NodeId = ids.id(1);
        let (other_line, _other_rx) = outbox.line();
        outbox.put(&other, 1, other_line);
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(!waiting.is_finished(), "another node's connection is not this one's");
        let (line, _rx) = outbox.line();
        outbox.put(&node, 2, line);
        let (came, took) = tokio::time::timeout(std::time::Duration::from_secs(2), waiting).await.expect("woken at once").unwrap();
        assert!(came);
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        // Already connected: at once.
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), outbox.wait_connected(&node, std::time::Duration::from_secs(30))).await.expect("at once"));
        // Gone again: waits once more.
        assert!(outbox.take(&node, 2));
        assert!(!outbox.wait_connected(&node, std::time::Duration::from_millis(20)).await);
    }

    /// Waiting for a node's connection to go: at once when it is gone or
    /// another is in its place, woken by either, and `false` when it is
    /// still there once the wait is over.
    #[tokio::test]
    async fn waiting_for_a_connection_to_go_wakes_on_its_end_or_gives_up_in_time() {
        use std::time::Duration;
        let mut ids = IdGen::new();
        let (node, other): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let outbox = Outbox::with_bound(8);
        let long = Duration::from_secs(30);
        let soon = Duration::from_secs(5);
        assert!(tokio::time::timeout(soon, outbox.wait_moved(&node, 1, long)).await.expect("at once"), "never connected");
        let (line, _rx) = outbox.line();
        outbox.put(&node, 1, line);
        let (other_line, _other_rx) = outbox.line();
        outbox.put(&other, 1, other_line);
        // Still there; another node's end is not this one's.
        assert!(!outbox.wait_moved(&node, 1, Duration::from_millis(30)).await);
        let waiting = |conn: u64| {
            let (outbox, node) = (outbox.clone(), node.clone());
            tokio::spawn(async move { outbox.wait_moved(&node, conn, long).await })
        };
        let gone = waiting(1);
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(outbox.take(&other, 1));
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(!gone.is_finished(), "another node's end is not this one's");
        assert!(outbox.take(&node, 1));
        assert!(tokio::time::timeout(soon, gone).await.expect("woken at once").unwrap());
        // Replaced: gone too.
        let (line, _rx) = outbox.line();
        outbox.put(&node, 2, line);
        let replaced = waiting(2);
        tokio::time::sleep(Duration::from_millis(30)).await;
        let (line, _rx) = outbox.line();
        outbox.put(&node, 3, line);
        assert!(tokio::time::timeout(soon, replaced).await.expect("woken at once").unwrap());
        assert!(tokio::time::timeout(soon, outbox.wait_moved(&node, 2, long)).await.expect("at once"), "another in its place");
    }

    #[test]
    fn the_default_bound_absorbs_a_reconnect_burst() {
        const { assert!(DEFAULT_BOUND >= 4096) };
        let outbox = Outbox::default();
        let node: NodeId = IdGen::new().id(1);
        let (line, _rx) = outbox.line();
        outbox.put(&node, 1, line);
        for n in 0..DEFAULT_BOUND {
            assert!(outbox.send_text(&node, format!("frame {n}")), "frame {n} fits");
        }
        assert_eq!(outbox.overflows(), 0);
    }

    /// A newer connection that takes the place of the one being closed ends
    /// the wait at once, and is never cut for it.
    #[tokio::test]
    async fn a_graceful_close_ends_when_a_newer_connection_takes_its_place_and_never_cuts_it() {
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::with_bound(8);
        let (old, _old_rx) = outbox.line();
        outbox.put(&node, 1, old);
        let closing = {
            let outbox = outbox.clone();
            let node = node.clone();
            tokio::spawn(async move { outbox.close_graceful(&node, "asleep", std::time::Duration::from_secs(30)).await })
        };
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let (newer, mut newer_rx) = outbox.line();
        assert_eq!(outbox.put(&node, 3, newer.clone()), Put::Replaced, "it took the old one's place");
        let ended = tokio::time::timeout(std::time::Duration::from_secs(2), closing).await.expect("woken at once, not after 30 s").unwrap();
        assert_eq!(ended, Closed::Ended);
        assert_eq!(outbox.connection(&node), Some(3), "the newer connection stays");
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), newer.cut()).await.is_err(), "the newer connection is never cut");
        assert!(outbox.send_text(&node, "still here".into()));
        assert!(matches!(newer_rx.try_recv(), Ok(Out::Frame(text)) if text == "still here"));
    }

    /// What closed `rx`'s line, if it was told to.
    fn told_to_close(rx: &mut Receiver<Out>) -> Option<String> {
        std::iter::from_fn(|| rx.try_recv().ok()).find_map(|out| if let Out::Close(why) = out { Some(why) } else { None })
    }

    /// A connection no newer than one its node has had never takes its
    /// place: not while that one is here, nor once it was taken, dropped or
    /// cut for falling behind. It is told to close, and wakes no one.
    #[tokio::test]
    async fn an_older_connection_never_takes_a_newer_ones_place_nor_comes_in_after_it() {
        let node: NodeId = IdGen::new().id(1);
        let outbox = Outbox::with_bound(2);
        assert!(outbox.accepts(&node, 1), "it has had none");
        let (line, mut live) = outbox.line();
        assert_eq!(outbox.put(&node, 5, line), Put::Put);
        assert!(!outbox.accepts(&node, 4) && !outbox.accepts(&node, 5) && outbox.accepts(&node, 6));
        for stale in [4, 5] {
            let (line, mut rx) = outbox.line();
            assert_eq!(outbox.put(&node, stale, line), Put::Superseded);
            assert_eq!(told_to_close(&mut rx).as_deref(), Some(NEWER_CONNECTION));
            assert_eq!(outbox.connection(&node), Some(5), "the newer one stays");
            assert_eq!(told_to_close(&mut live), None, "and is told nothing");
        }

        // However the newer one goes, no older one comes in after it.
        type Goes = fn(&Outbox, &NodeId);
        let gone: [(u64, Goes); 3] = [
            (5, |outbox, node| assert!(outbox.take(node, 5))),
            (6, |outbox, node| outbox.drop_node(node, "revoked")),
            (7, |outbox, node| while outbox.send_text(node, "unread".into()) {}),
        ];
        for (conn, goes) in gone {
            let (line, _rx) = outbox.line();
            if outbox.connection(&node) != Some(conn) {
                assert_eq!(outbox.put(&node, conn, line), Put::Put);
            }
            goes(&outbox, &node);
            assert!(!outbox.holds_line(&node));
            let (line, mut rx) = outbox.line();
            assert_eq!(outbox.put(&node, conn - 1, line), Put::Superseded, "after {conn} went");
            assert_eq!(told_to_close(&mut rx).as_deref(), Some(NEWER_CONNECTION));
            assert!(!outbox.holds_line(&node), "the node stays away");
            assert!(!outbox.wait_connected(&node, std::time::Duration::from_millis(5)).await, "no one is told it came");
        }
        let (line, _rx) = outbox.line();
        assert_eq!(outbox.put(&node, 8, line), Put::Put, "a newer one does");
    }

    /// A sandbox let go leaves no number behind, so links that come and go
    /// never add up here; another's stays.
    #[test]
    fn a_sandbox_let_go_leaves_no_connection_number_behind() {
        let mut ids = IdGen::new();
        let (gone, kept): (NodeId, NodeId) = (ids.id(1), ids.id(1));
        let outbox = Outbox::default();
        let mut held = Vec::new();
        for link in [&gone, &kept] {
            outbox.register_sandbox(link, ids.id(1), "sb".into(), ids.id(1));
            let (line, rx) = outbox.line();
            assert_eq!(outbox.put(link, 9, line), Put::Put);
            held.push(rx);
        }
        outbox.forget_sandbox(&gone, "destroyed");
        assert_eq!(told_to_close(&mut held[0]).as_deref(), Some("destroyed"));
        assert!(!outbox.holds_line(&gone) && !outbox.is_sandbox_link(&gone));
        assert!(outbox.accepts(&gone, 1), "nothing is kept of it");
        assert_eq!(outbox.conns().highest.len(), 1);
        assert!(outbox.connected(&kept) && !outbox.accepts(&kept, 9));
    }
}
