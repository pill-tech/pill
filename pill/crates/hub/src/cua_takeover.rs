//! A person's Take over of the desktop a thread drives, and their Hand back
//! (`thread.cua_takeover`), what they do on it meanwhile
//! ([`Wanted::CuaInput`]), and the hand back of a desktop whose person left.
//!
//! The workspace's owner alone, of a thread they see, from a screen of their
//! own: never an agent, which would let itself back in. Only for a machine
//! the hub knows the thread drives: its own, or one the hub passed its calls
//! to ([`super::remote_cua`]); what a machine says of its own lease alone
//! never counts.
//!
//! Input is taken from the lines that took the desktop over alone, each in
//! the order it sent it, and passed on with nothing of it kept, logged or
//! answered with. Who a line belongs to is weighed as it takes over and again
//! every second while it holds on.
//!
//! The machine keeps who drives ([`CuaLeaseSummary::controller`]); the hub
//! keeps which lines do. When the last of them is gone, or the hub came back
//! and knows of none, the desktop is handed back after [`TAKEOVER_GRACE_MS`],
//! unless a line takes it over again meanwhile.
//!
//! A child of `nodes` (declared there), as `remote_cua` is.
//!
//! [`Wanted::CuaInput`]: pill_proto::client::Wanted::CuaInput

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use pill_proto::cua::{CuaControl, CuaController, CuaHumanInput, CuaInputOrder, CuaLeaseSummary, ThreadCuaTakeover, CUA_TAKEOVER_COMMAND, CUA_TAKEOVER_FEATURE, TAKEOVER_GRACE_MS};
use pill_proto::wire::{CuaOrder, HubFrame};
use pill_proto::{Actor, Applied, Member, MemberId, MemberRole, NodeId, Output, Rejected, Thread, ThreadId};
use serde_json::Value;

use super::Inner;
use crate::way_in::WayIn;

/// How often what is held is weighed.
const TICK: Duration = Duration::from_secs(1);
const GRACE: Duration = Duration::from_millis(TAKEOVER_GRACE_MS);
/// How long a machine has to say it was taken over before the hub no longer
/// takes it to be.
const CONFIRM_WITHIN: Duration = Duration::from_secs(10);

/// Why another member is refused.
pub const OWNER_ONLY: &str = "a thread's computer use is the workspace owner's alone to take over";
/// Why input is refused from a line that did not take the desktop over.
pub const NOT_DRIVING: &str = "Take over this screen first";
/// Why input is refused once, or before, the machine says a person drives.
pub const NOT_IN_CONTROL: &str = "This screen is not in your hands now";
const AWAY: &str = "The machine is offline";
const TOO_OLD: &str = "this machine runs a version of pill whose computer use can't be taken over: update it there";
const NOT_USING: &str = "this thread isn't using a computer now";
const NO_SCREEN: &str = "a desktop is taken over from the app, on a screen that stays connected";

tokio::task_local! {
    /// The line of the screen whose command is being carried out.
    static LINE: u64;
}

/// Carries `command` out as one of `line`'s: a desktop it takes over is that
/// line's to drive, and handed back once it is gone.
pub(crate) async fn on_line<F: std::future::Future>(line: u64, command: F) -> F::Output {
    LINE.scope(line, command).await
}

type Desktop = (NodeId, ThreadId);

/// A line that took a desktop over.
#[derive(Debug)]
struct Hand {
    member: MemberId,
    /// The number of its last input.
    seq: u64,
}

/// A desktop a person took over.
#[derive(Debug)]
struct Held {
    hands: BTreeMap<u64, Hand>,
    /// Since when no line holds it.
    left: Option<Instant>,
    /// Its people may drive it no more: handed back at once, with no while to
    /// come back in.
    barred: bool,
    asked: Instant,
    /// The machine said a person drives it, since it was last asked to let
    /// one.
    confirmed: bool,
}

/// Which lines drive which desktops.
#[derive(Default)]
struct Desktops(BTreeMap<Desktop, Held>);

impl Desktops {
    fn take(&mut self, at: Desktop, line: u64, member: MemberId, now: Instant) {
        let held = self.0.entry(at).or_insert_with(|| Held { hands: BTreeMap::new(), left: None, barred: false, asked: now, confirmed: false });
        held.left = None;
        held.barred = false;
        held.asked = now;
        // What the machine said of the takeover before says nothing of this
        // one: it has its while to hear of it.
        held.confirmed = false;
        held.hands.entry(line).or_insert(Hand { member, seq: 0 });
    }

    fn leave(&mut self, now: Instant, gone: impl Fn(&Desktop, u64, &Hand) -> bool) {
        for (at, held) in &mut self.0 {
            held.hands.retain(|line, hand| !gone(at, *line, hand));
            if held.hands.is_empty() {
                held.left.get_or_insert(now);
            }
        }
    }

    /// The people `not` names may drive their desktops no more: one that is
    /// left with nobody is handed back at once.
    fn bar(&mut self, now: Instant, not: impl Fn(&MemberId, &ThreadId) -> bool) {
        for ((_, thread), held) in &mut self.0 {
            let had = held.hands.len();
            held.hands.retain(|_, hand| !not(&hand.member, thread));
            if held.hands.is_empty() && had > 0 {
                held.left.get_or_insert(now);
                held.barred = true;
            }
        }
    }

    /// Input `seq` of `line`'s for the desktop of `thread` it drives, passed
    /// on by `pass`. Its number is taken only once it was: one that was
    /// refused may be sent again.
    fn next_input(&mut self, line: u64, thread: &ThreadId, node: Option<&NodeId>, seq: u64, pass: impl FnOnce(&NodeId) -> Result<(), &'static str>) -> Result<(), &'static str> {
        let mut theirs = self.0.iter_mut().filter(|((on, of), held)| of == thread && node.is_none_or(|node| node == on) && held.hands.contains_key(&line));
        let ((on, _), held) = theirs.next().ok_or(NOT_DRIVING)?;
        let hand = held.hands.get_mut(&line).ok_or(NOT_DRIVING)?;
        // Sent again (its line dropped as it was answered): done once.
        if seq <= hand.seq {
            return Err("that input was taken already");
        }
        pass(on)?;
        hand.seq = seq;
        Ok(())
    }

    /// Weighs what is held against what the machines say (`leases`): the
    /// desktops to hand back, whose people are gone.
    fn weigh(&mut self, leases: &[(NodeId, CuaLeaseSummary)], now: Instant) -> Vec<Desktop> {
        let human = |lease: &CuaLeaseSummary| lease.holder.clone().filter(|_| lease.controller == CuaController::Human);
        // Taken over before this hub started, or by a line it lost count of.
        for (node, lease) in leases {
            if let Some(thread) = human(lease) {
                let held = self.0.entry((node.clone(), thread)).or_insert_with(|| Held { hands: BTreeMap::new(), left: Some(now), barred: false, asked: now, confirmed: true });
                held.confirmed = true;
            }
        }
        let mut back = Vec::new();
        self.0.retain(|(node, thread), held| {
            let lease = leases.iter().find(|(of, _)| of == node).map(|(_, lease)| lease);
            let theirs = lease.is_some_and(|lease| human(lease).as_ref() == Some(thread));
            if !theirs && lease.is_some() && (held.confirmed || now.duration_since(held.asked) >= CONFIRM_WITHIN) {
                return false;
            }
            if !held.barred && held.left.is_none_or(|at| now.duration_since(at) < GRACE) {
                return true;
            }
            if lease.is_some() {
                back.push((node.clone(), thread.clone()));
            }
            false
        });
        back
    }
}

/// Kept in `Inner`.
#[derive(Default)]
pub(super) struct Takeovers {
    desktops: Mutex<Desktops>,
    next: AtomicU64,
    watching: OnceLock<()>,
}

impl Takeovers {
    fn desktops(&self) -> std::sync::MutexGuard<'_, Desktops> {
        self.desktops.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `line` takes the desktop `at` over. Its task may be aborted, and the
    /// line said to have closed, while this is carried out on another thread:
    /// a hand put on the desktop after that would never be let go of. So
    /// whether the line is `open` is asked once its hand is there: no longer
    /// open, it has left again, and still open, it closes after this.
    fn take(&self, at: Desktop, line: u64, member: MemberId, now: Instant, open: impl FnOnce() -> bool) {
        self.desktops().take(at, line, member, now);
        if !open() {
            self.line_closed(line, now);
        }
    }

    /// `line` drives nothing more: a desktop left with nobody has its while
    /// from now.
    fn line_closed(&self, line: u64, now: Instant) {
        self.desktops().leave(now, |_, of, _| of == line);
    }
}

/// Whether `member` may drive the desktop of `thread`: the workspace's owner,
/// their access not taken away, of a thread they see. None: no such thread to
/// them.
fn drives(store: &pill_record::SqliteStore, member: &MemberId, thread: &ThreadId) -> Result<Option<bool>, pill_record::StoreError> {
    if store.find::<Member>(member.as_str())?.is_none_or(|row| row.revoked || row.role != MemberRole::Owner) {
        return Ok(Some(false));
    }
    if store.find::<Thread>(thread.as_str())?.is_none() {
        return Ok(None);
    }
    let seen = store.sees_thread_ids(&Actor::Member { member: member.clone() }, std::slice::from_ref(thread)).is_ok_and(|seen| seen.contains(thread));
    Ok(seen.then_some(true))
}

/// `thread.cua_takeover`: the owner's Take over, or Hand back.
pub(crate) async fn command(way: &WayIn, actor: &Actor, args: &Value) -> Result<Applied, Rejected> {
    let Actor::Member { member } = actor else { return Err(Rejected::MembersOnly { command: CUA_TAKEOVER_COMMAND.to_owned() }) };
    let asked: ThreadCuaTakeover = crate::tool_args::from_args(args.clone()).map_err(|err| Rejected::invalid(format!("`{CUA_TAKEOVER_COMMAND}`: {err}")))?;
    let (of, thread) = (member.clone(), asked.thread.clone());
    match way.record.read(move |store| drives(store, &of, &thread)).await {
        Ok(Some(true)) => {}
        Ok(Some(false)) => return Err(Rejected::not_allowed(OWNER_ONLY)),
        Ok(None) => return Err(Rejected::NotFound { row: pill_proto::RowRef::new(pill_proto::RowKind::Thread, asked.thread.as_str()) }),
        Err(err) => return Err(Rejected::Failed { error: err.to_string() }),
    }
    let nodes = way.places.nodes.get().ok_or_else(|| Rejected::Failed { error: "the hub is still starting: retry".into() })?;
    let line = LINE.try_with(|line| *line).ok();
    nodes.inner.cua_takeover(member, line, &asked).map_err(Rejected::conflict)?;
    Ok(Applied { revision: way.record.revision(), events: Vec::new(), output: Output::Done, replayed: false })
}

impl super::Nodes {
    /// Input from `line` for the desktop of `thread` it took over: passed on
    /// at once, in the order it came. Why not, in words that say nothing of
    /// it.
    pub(crate) fn cua_input(&self, line: u64, thread: &ThreadId, node: Option<&NodeId>, seq: u64, event: &CuaHumanInput) -> Result<(), String> {
        event.check()?;
        let inner = &self.inner;
        let pass = |node: &NodeId| {
            if !inner.takes_over(node) {
                return Err(AWAY);
            }
            let theirs = inner.remote_cua_lease(node).is_some_and(|lease| lease.holder.as_ref() == Some(thread) && lease.controller == CuaController::Human);
            if !theirs || !inner.cua_drives(node, thread) {
                return Err(NOT_IN_CONTROL);
            }
            let order = CuaInputOrder { thread: thread.clone(), seq, event: event.clone() };
            if inner.outbox.send(node, &HubFrame::CuaInput(order)) { Ok(()) } else { Err(AWAY) }
        };
        inner.cua_takeovers.desktops().next_input(line, thread, node, seq, pass).map_err(Into::into)
    }

    /// A screen's line closed: what it drove is handed back after a while.
    pub(crate) fn cua_line_closed(&self, line: u64) {
        self.inner.cua_takeovers.line_closed(line, Instant::now());
    }
}

impl Inner {
    /// Whether `node` is connected on a line that takes a takeover.
    fn takes_over(&self, node: &NodeId) -> bool {
        self.now.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(node).is_some_and(|now| now.connected && now.features.iter().any(|f| f == CUA_TAKEOVER_FEATURE))
    }

    /// Whether the hub itself knows `thread` to drive `node`'s desktop: it
    /// runs there, or the hub passed its calls on to it.
    fn cua_drives(&self, node: &NodeId, thread: &ThreadId) -> bool {
        self.transcripts.view(thread).is_some_and(|view| view.node.as_ref() == Some(node)) || self.remote_cua_holds(node, thread)
    }

    fn cua_hand(&self, node: &NodeId, thread: &ThreadId, controller: CuaController) -> bool {
        let n = self.cua_takeovers.next.fetch_add(1, Ordering::Relaxed);
        let id = format!("cua-take:{node}:{}:{n}", crate::files::process_nonce());
        self.outbox.send(node, &HubFrame::Cua(CuaOrder { id, control: CuaControl::Takeover { thread: thread.clone(), controller } }))
    }

    fn cua_takeover(&self, member: &MemberId, line: Option<u64>, asked: &ThreadCuaTakeover) -> Result<(), &'static str> {
        let (thread, named) = (&asked.thread, asked.node.as_ref());
        // The desktops it holds, one it drives from elsewhere first.
        let mut held: Vec<NodeId> = self
            .remote_cua_leases()
            .into_iter()
            .filter(|(node, lease)| lease.holder.as_ref() == Some(thread) && named.is_none_or(|named| named == node) && self.cua_drives(node, thread))
            .map(|(node, _)| node)
            .collect();
        held.sort_by_key(|node| !self.remote_cua_holds(node, thread));
        match asked.mode {
            CuaController::Human => {
                let line = line.ok_or(NO_SCREEN)?;
                let node = held.into_iter().next().ok_or(NOT_USING)?;
                if !self.takes_over(&node) {
                    return Err(TOO_OLD);
                }
                // Held once it was told: one that is away is in nobody's hands.
                if !self.cua_hand(&node, thread, CuaController::Human) {
                    return Err(AWAY);
                }
                self.cua_takeover_watch();
                let open = || self.lines.get().is_some_and(|lines| lines.line_open(line));
                self.cua_takeovers.take((node, thread.clone()), line, member.clone(), Instant::now(), open);
                Ok(())
            }
            // Handed back already, or let go: there is nothing left to do.
            CuaController::Agent => {
                self.cua_takeovers.desktops().0.retain(|(node, of), _| of != thread || named.is_some_and(|named| named != node));
                for node in held.iter().filter(|node| self.takes_over(node)) {
                    if !self.cua_hand(node, thread, CuaController::Agent) {
                        return Err(AWAY);
                    }
                }
                Ok(())
            }
        }
    }

    /// Weighs what is held every second from now on: begun with the first
    /// machine that takes a takeover, whether or not it speaks remote computer
    /// use.
    pub(super) fn cua_takeover_watch(&self) {
        let Some(inner) = self.remote_cua.inner() else { return };
        if self.cua_takeovers.watching.set(()).is_err() {
            return;
        }
        let weak = Arc::downgrade(&inner);
        drop(inner);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(TICK).await;
                let Some(inner) = weak.upgrade() else { break };
                inner.cua_takeover_sweep().await;
            }
        });
    }

    /// Hands back the desktops whose people are gone, or may drive them no
    /// more.
    async fn cua_takeover_sweep(&self) {
        let of: HashSet<(MemberId, ThreadId)> = {
            let desktops = self.cua_takeovers.desktops();
            desktops.0.iter().flat_map(|((_, thread), held)| held.hands.values().map(|hand| (hand.member.clone(), thread.clone()))).collect()
        };
        if let (false, Some(record)) = (of.is_empty(), self.record.get()) {
            let read = record.read(move |store| of.into_iter().map(|(member, thread)| Ok((drives(store, &member, &thread)? == Some(true), (member, thread)))).collect::<Result<Vec<_>, pill_record::StoreError>>());
            if let Ok(weighed) = read.await {
                let not: HashSet<(MemberId, ThreadId)> = weighed.into_iter().filter(|(may, _)| !may).map(|(_, who)| who).collect();
                if !not.is_empty() {
                    self.cua_takeovers.desktops().bar(Instant::now(), |member, thread| not.contains(&(member.clone(), thread.clone())));
                }
            }
        }
        let back = self.cua_takeovers.desktops().weigh(&self.remote_cua_leases(), Instant::now());
        for (node, thread) in back.into_iter().filter(|(node, _)| self.takes_over(node)) {
            eprintln!("pill-hub: nobody is left at the desktop {thread} drives on {node}: it is handed back to its agent");
            self.cua_hand(&node, &thread, CuaController::Agent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: u8) -> Desktop {
        (NodeId::parse("nod_01JD0000000000000000000001").unwrap(), ThreadId::parse(&format!("thr_01JD000000000000000000000{n}")).unwrap())
    }

    fn owner() -> MemberId {
        MemberId::parse("mem_01JD0000000000000000000001").unwrap()
    }

    fn says(of: &Desktop, controller: CuaController) -> Vec<(NodeId, CuaLeaseSummary)> {
        vec![(of.0.clone(), CuaLeaseSummary { holder: Some(of.1.clone()), controller, ..Default::default() })]
    }

    const SEC: Duration = Duration::from_secs(1);

    #[test]
    fn input_is_a_hands_alone_and_each_once() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        let given = |desktops: &mut Desktops, line, thread: &ThreadId, node: Option<&NodeId>, seq| {
            let mut to = None;
            desktops.next_input(line, thread, node, seq, |on| {
                to = Some(on.clone());
                Ok(())
            })?;
            Ok(to.unwrap())
        };
        assert_eq!(given(&mut desktops, 1, &one.1, None, 1), Err(NOT_DRIVING));
        desktops.take(one.clone(), 1, owner(), now);
        assert_eq!(given(&mut desktops, 1, &one.1, None, 1), Ok(one.0.clone()));
        assert!(given(&mut desktops, 1, &one.1, None, 1).is_err(), "sent again");
        assert_eq!(given(&mut desktops, 1, &one.1, Some(&one.0), 5), Ok(one.0.clone()));
        assert_eq!(given(&mut desktops, 2, &one.1, None, 6), Err(NOT_DRIVING), "another line of the same person's");
        assert_eq!(given(&mut desktops, 1, &at(2).1, None, 6), Err(NOT_DRIVING), "another thread's");
        let elsewhere = NodeId::parse("nod_01JD0000000000000000000002").unwrap();
        assert_eq!(given(&mut desktops, 1, &one.1, Some(&elsewhere), 6), Err(NOT_DRIVING));
        // One the machine was not given: its number is free still.
        assert_eq!(desktops.next_input(1, &one.1, None, 6, |_| Err(AWAY)), Err(AWAY));
        assert_eq!(given(&mut desktops, 1, &one.1, None, 6), Ok(one.0.clone()));
        // Taken over again by a line that drives it: its count goes on.
        desktops.take(one.clone(), 1, owner(), now);
        assert!(given(&mut desktops, 1, &one.1, None, 5).is_err());
        // The same thread's on two machines, and none named: always the same.
        desktops.take((elsewhere, one.1.clone()), 1, owner(), now);
        assert_eq!(given(&mut desktops, 1, &one.1, None, 7), Ok(one.0));
    }

    #[test]
    fn a_desktop_is_handed_back_a_while_after_its_last_line_closed() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        let human = says(&one, CuaController::Human);
        desktops.take(one.clone(), 1, owner(), now);
        desktops.take(one.clone(), 2, owner(), now);
        assert!(desktops.weigh(&human, now + 60 * SEC).is_empty(), "held for as long as they stay");
        desktops.leave(now, |_, line, _| line == 1);
        assert!(desktops.weigh(&human, now + 60 * SEC).is_empty(), "another line holds it");
        desktops.leave(now, |_, line, _| line == 2);
        assert!(desktops.weigh(&human, now + 14 * SEC).is_empty());
        // Back in time, on a line of its own.
        desktops.take(one.clone(), 3, owner(), now + 14 * SEC);
        assert!(desktops.weigh(&human, now + 60 * SEC).is_empty());
        desktops.leave(now + 60 * SEC, |_, line, _| line == 3);
        assert_eq!(desktops.weigh(&human, now + 75 * SEC), std::slice::from_ref(&one));
        // The order lost on its way: asked again, a while later.
        assert!(desktops.weigh(&human, now + 76 * SEC).is_empty());
        assert_eq!(desktops.weigh(&human, now + 91 * SEC), [one]);
    }

    /// Whoever may drive it no more is out at once, however young the clock
    /// this runs on; someone else's hands keep it.
    #[test]
    fn a_desktop_whose_people_may_drive_it_no_more_is_handed_back_at_once() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        let human = says(&one, CuaController::Human);
        let other = MemberId::parse("mem_01JD0000000000000000000002").unwrap();
        desktops.take(one.clone(), 1, owner(), now);
        desktops.take(one.clone(), 2, other.clone(), now);
        desktops.bar(now, |member, thread| *member == other && *thread == one.1);
        assert!(desktops.weigh(&human, now).is_empty(), "another's hands are on it");
        desktops.bar(now, |_, thread| *thread == at(2).1);
        assert!(desktops.weigh(&human, now).is_empty(), "another thread's");
        desktops.bar(now, |member, _| *member == owner());
        assert_eq!(desktops.next_input(1, &one.1, None, 1, |_| Ok(())), Err(NOT_DRIVING));
        assert_eq!(desktops.weigh(&human, now), std::slice::from_ref(&one));
        // One whose line is gone has a while still, and who takes it over
        // after one that was barred has theirs.
        desktops.take(one.clone(), 3, owner(), now);
        desktops.bar(now, |_, _| true);
        desktops.take(one.clone(), 4, owner(), now);
        desktops.leave(now, |_, _, _| true);
        desktops.bar(now, |_, _| true);
        assert!(desktops.weigh(&human, now).is_empty());
    }

    /// The machine has not heard of a second takeover yet, and still says the
    /// agent drives: what it said of the first does not end the second.
    #[test]
    fn a_desktop_taken_over_again_has_a_while_to_say_so() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        let (agent, human) = (says(&one, CuaController::Agent), says(&one, CuaController::Human));
        desktops.take(one.clone(), 1, owner(), now);
        desktops.weigh(&human, now + SEC);
        // Handed back at the machine, and taken over before a look at it.
        desktops.take(one.clone(), 1, owner(), now + 2 * SEC);
        assert!(desktops.weigh(&agent, now + 3 * SEC).is_empty());
        assert_eq!(desktops.next_input(1, &one.1, None, 1, |_| Ok(())), Ok(()), "still theirs");
        desktops.weigh(&human, now + 4 * SEC);
        desktops.weigh(&agent, now + 5 * SEC);
        assert!(desktops.0.is_empty(), "and over once it said so");
    }

    /// A line aborted as its takeover is carried out on another thread, at
    /// each point it can be said to have closed: before its hand is on the
    /// desktop, and just after. Either way the desktop is handed back after
    /// the while any line that left has, and not before.
    #[test]
    fn a_line_that_closes_while_it_takes_a_desktop_over_keeps_no_hand_on_it() {
        for after in [false, true] {
            let (one, now) = (at(1), Instant::now());
            let human = says(&one, CuaController::Human);
            let takeovers = Takeovers::default();
            if !after {
                takeovers.line_closed(1, now);
            }
            takeovers.take(one.clone(), 1, owner(), now, || {
                if after {
                    takeovers.line_closed(1, now);
                }
                false
            });
            let mut desktops = takeovers.desktops();
            assert_eq!(desktops.next_input(1, &one.1, None, 1, |_| Ok(())), Err(NOT_DRIVING), "after: {after}");
            assert!(desktops.weigh(&human, now + GRACE - SEC).is_empty(), "after: {after}: it has its while");
            assert_eq!(desktops.weigh(&human, now + GRACE), std::slice::from_ref(&one), "after: {after}");
        }
        // One still open drives on, and leaves as it closes; another's hand
        // on the same desktop is never let go of for it.
        let (one, now) = (at(1), Instant::now());
        let human = says(&one, CuaController::Human);
        let takeovers = Takeovers::default();
        takeovers.take(one.clone(), 1, owner(), now, || true);
        takeovers.take(one.clone(), 2, owner(), now, || false);
        assert!(takeovers.desktops().weigh(&human, now + GRACE).is_empty());
        assert_eq!(takeovers.desktops().next_input(1, &one.1, None, 1, |_| Ok(())), Ok(()));
        takeovers.line_closed(1, now + GRACE);
        assert_eq!(takeovers.desktops().weigh(&human, now + 2 * GRACE), [one]);
    }

    /// The same on a hub with a real screen's line, and its own list of those
    /// open ([`crate::clients::Lines::line_open`]): the line is stuck in a
    /// frame of its client's as its device is revoked, so the hub aborts its
    /// task, and a takeover of its carried out after that leaves no hand on
    /// the desktop, which the machine is told to hand back.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_line_the_hub_aborts_keeps_no_hand_on_a_desktop_it_takes_over_late() {
        use base64::engine::{general_purpose::URL_SAFE_NO_PAD, Engine};
        use futures_util::{SinkExt, StreamExt};
        use pill_proto::client::{ClientFrame, CommandFrame, FeedFrame};
        use pill_proto::command::{DevicePair, NodePair};
        use pill_proto::cua::{ComputerUseStatus, CUA_FEATURE};
        use pill_proto::notifications::{PushProvider, PushSecret, RegisterPush, NOTIFICATIONS_FEATURE};
        use pill_proto::wire::{EntryFrame, NodeFrame, TurnMark, WIRE_MIN_VERSION, WIRE_VERSION};
        use pill_proto::{Command, Envelope};
        use serde_json::json;
        use tokio_tungstenite::tungstenite::Message;
        const LONG: Duration = Duration::from_secs(30);

        let dir = std::env::temp_dir().join(format!("pill-hub-cua-aborted-{}-{}", std::process::id(), crate::now_ms()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        config.clients = Some("127.0.0.1:0".into());
        let owner = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock).await.unwrap();
        let me = Actor::Member { member: owner.clone() };
        let pair = async |name: &str, command: Command| match hub.record.apply(Envelope::new(format!("pair-{name}"), me.clone(), command)).await.unwrap().output {
            Output::Created { row } => row.id,
            other => panic!("{name}: {other:?}"),
        };
        let node = pair("studio", Command::NodePair(NodePair { id: None, name: "Studio".into(), public_key: crate::keys::digest("the-studios-key") })).await;
        let node = NodeId::parse(&node).unwrap();
        // Another device too: the last that stands for a workspace is never revoked.
        let device = |name: &str| Command::DevicePair(DevicePair { id: None, name: name.into(), public_key: crate::keys::digest(name), node: None });
        pair("desk", device("the-desks-token")).await;
        let phone = pair("phone", device("the-phones-token")).await;
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        hub.way.send(me.clone(), None, "harness.add", json!({ "name": "a-harness", "version": "1" }), Vec::new()).await.unwrap();
        let Output::Created { row } = hub.way.send(me.clone(), None, "thread.create", json!({ "title": "Drives a desktop", "harness": "a-harness" }), Vec::new()).await.unwrap().output else { panic!("a thread") };
        let thread = ThreadId::parse(&row.id).unwrap();
        // It runs on the machine, which begins it.
        let begins = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
        let piece = EntryFrame { thread: thread.clone(), seq: 1, at: 1_900_000_000_000, block: 0, open: false, entry: None, detail: None, turn: Some(begins), ask: None, retract: false };
        assert!(matches!(hub.transcripts.take(&node, &piece), crate::transcripts::Taken::Next));

        // The machine, and whom it is told drives.
        let (mut machine, _) = tokio_tungstenite::connect_async(format!("ws://{}/", hub.node_address())).await.unwrap();
        let hello = json!({
            "frame": "hello", "wire": WIRE_VERSION, "min_version": WIRE_MIN_VERSION, "max_version": WIRE_VERSION,
            "node": node, "key": "the-studios-key", "engine": "stand-in", "version": crate::config::VERSION,
            "features": [CUA_FEATURE, CUA_TAKEOVER_FEATURE],
        });
        machine.send(Message::Text(hello.to_string())).await.unwrap();
        let (mut says, mut hears) = machine.split();
        let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
        let (up, welcomed) = tokio::sync::oneshot::channel();
        let of = thread.clone();
        let hearing = tokio::spawn(async move {
            let mut up = Some(up);
            while let Some(Ok(message)) = hears.next().await {
                let Message::Text(text) = message else { continue };
                match serde_json::from_str(&text) {
                    Ok(HubFrame::Welcome(_)) => {
                        let _ = up.take().map(|up| up.send(()));
                    }
                    Ok(HubFrame::Cua(CuaOrder { control: CuaControl::Takeover { thread, controller }, .. })) if thread == of => {
                        let _ = tell.send(controller);
                    }
                    _ => {}
                }
            }
        });
        tokio::time::timeout(LONG, welcomed).await.expect("in time").expect("the machine is welcomed");
        let drives = |controller: CuaController| {
            let lease = CuaLeaseSummary { holder: Some(thread.clone()), since: Some(1), controller, ..Default::default() };
            let status = ComputerUseStatus { available: true, running: true, generation: 1, takeover_supported: true, lease, ..Default::default() };
            Message::Text(serde_json::to_string(&NodeFrame::Cua(status)).unwrap())
        };
        says.send(drives(CuaController::Agent)).await.unwrap();
        let until = Instant::now() + LONG;
        while hub.nodes.inner.remote_cua_lease(&node).is_none_or(|lease| lease.holder.as_ref() != Some(&thread)) {
            assert!(Instant::now() < until, "the hub hears who holds the desktop");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        // The phone takes the desktop over, and drives it.
        let (mut screen, _) = tokio_tungstenite::connect_async(format!("ws://{}", hub.clients.as_ref().unwrap().address())).await.unwrap();
        let message = |frame: &ClientFrame| Message::Binary(pill_sync::codec::encode(frame, pill_sync::Packing::default()).to_vec());
        let hello = pill_proto::client::Hello { token: "the-phones-token".into(), features: vec![NOTIFICATIONS_FEATURE.into()], ..Default::default() };
        screen.send(message(&ClientFrame::Hello(hello))).await.unwrap();
        let args = json!({ "thread": thread, "mode": "human" });
        let take = CommandFrame { id: "take".into(), name: CUA_TAKEOVER_COMMAND.into(), args: args.clone(), expect: Vec::new(), raw: None };
        screen.send(message(&ClientFrame::Cmd(take))).await.unwrap();
        let answered = async {
            loop {
                let Some(Ok(frame)) = screen.next().await else { panic!("the phone's line closed") };
                let Message::Binary(bytes) = frame else { continue };
                match pill_sync::codec::decode::<FeedFrame>(&bytes, 64 << 20).unwrap() {
                    FeedFrame::Done(done) if done.id == "take" => return,
                    FeedFrame::Refused(refused) if refused.id == "take" => panic!("{}", refused.reason),
                    _ => {}
                }
            }
        };
        tokio::time::timeout(LONG, answered).await.expect("taken over in time");
        assert_eq!(tokio::time::timeout(LONG, told.recv()).await.unwrap(), Some(CuaController::Human));
        says.send(drives(CuaController::Human)).await.unwrap();
        let line = *hub.nodes.inner.cua_takeovers.desktops().0[&(node.clone(), thread.clone())].hands.keys().next().expect("the phone's line");
        let (mut seq, until) = (0, Instant::now() + LONG);
        let mut input = || {
            seq += 1;
            hub.nodes.cua_input(line, &thread, None, seq, &CuaHumanInput::FocusTarget)
        };
        while let Err(why) = input() {
            assert_eq!(why, NOT_IN_CONTROL);
            assert!(Instant::now() < until, "the hub hears that a person drives");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(hub.way.lines.line_open(line));

        // Its line waits on a push registration that does not end, which sees
        // no cut, as the phone is revoked: dropped unfinished, its task was
        // aborted.
        let (stuck, mut go_on) = hub.way.lines.notifications().expect("started").pause_next_register();
        let register = RegisterPush { provider: PushProvider::Apns, environment: None, device_token: PushSecret("ab".repeat(32)), push_public_key: PushSecret(URL_SAFE_NO_PAD.encode([3u8; 32])), topic: None };
        screen.send(message(&ClientFrame::RegisterPush(register))).await.unwrap();
        tokio::time::timeout(LONG, stuck).await.expect("in time").expect("the registration is under way");
        hub.way.send(me, None, "device.revoke", json!({ "device": phone }), Vec::new()).await.unwrap();
        tokio::time::timeout(LONG, go_on.closed()).await.expect("the hub aborts the line");
        let until = Instant::now() + LONG;
        while input() != Err(NOT_DRIVING.into()) {
            assert!(Instant::now() < until, "the line is said to have closed");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(!hub.way.lines.line_open(line));

        // A takeover of the line's, carried out only now: the machine hears of
        // it, and nobody will ever say again that the line closed.
        let late = Instant::now();
        let taken = hub.needs().commands.send_unrecorded_on(line, owner, "late".into(), CUA_TAKEOVER_COMMAND.into(), args, Vec::new()).await;
        taken.expect("the hub's own").expect("carried out");
        assert_eq!(input(), Err(NOT_DRIVING.into()), "no hand is left on the desktop");
        assert_eq!(tokio::time::timeout(LONG, told.recv()).await.unwrap(), Some(CuaController::Human));
        assert_eq!(tokio::time::timeout(LONG, told.recv()).await.expect("handed back in time"), Some(CuaController::Agent));
        assert!(late.elapsed() >= GRACE, "after the while any line that left has: {:?}", late.elapsed());

        hearing.abort();
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Taken over before the hub started: nobody it knows holds it.
    #[test]
    fn a_desktop_no_line_is_known_to_hold_is_handed_back_too() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        assert!(desktops.weigh(&says(&one, CuaController::Agent), now).is_empty() && desktops.0.is_empty());
        assert!(desktops.weigh(&says(&one, CuaController::Human), now).is_empty());
        assert_eq!(desktops.weigh(&says(&one, CuaController::Human), now + GRACE), [one]);
    }

    #[test]
    fn what_the_machine_says_is_over_is_forgotten() {
        let mut desktops = Desktops::default();
        let (one, now) = (at(1), Instant::now());
        let (agent, human) = (says(&one, CuaController::Agent), says(&one, CuaController::Human));
        desktops.take(one.clone(), 1, owner(), now);
        desktops.weigh(&agent, now + 9 * SEC);
        assert_eq!(desktops.0.len(), 1, "it has a while to say so");
        desktops.weigh(&[], now + 60 * SEC);
        assert_eq!(desktops.0.len(), 1, "a machine away for a moment");
        desktops.weigh(&human, now + 61 * SEC);
        desktops.weigh(&agent, now + 62 * SEC);
        assert!(desktops.0.is_empty(), "handed back there");
        desktops.take(one.clone(), 1, owner(), now);
        desktops.weigh(&agent, now + CONFIRM_WITHIN);
        assert!(desktops.0.is_empty(), "it never said so");
        assert_eq!(desktops.next_input(1, &one.1, None, 1, |_| Ok(())), Err(NOT_DRIVING));
        // Its last line gone, and the machine too.
        desktops.take(one.clone(), 1, owner(), now);
        desktops.leave(now, |_, _, _| true);
        assert!(desktops.weigh(&[], now + GRACE).is_empty() && desktops.0.is_empty());
    }
}
