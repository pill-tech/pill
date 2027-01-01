//! What a question between two threads (`thread_ask_peer`) shows in each
//! thread's transcript: one [`EntryBody::PeerAsk`] on the asker
//! ([`PeerDirection::Outgoing`]) and one on the thread asked
//! ([`PeerDirection::Incoming`]), each said again in place under
//! `peer_ask:<question>` as it is answered, stops being waited for, or
//! comes back unanswered; and, on the asker, one [`EntryBody::PeerAnswer`]
//! under `peer_answer:<question>` for an answer that came when nobody was
//! waiting for it in the turn that asked (late, sent without waiting, or
//! waking the asker).
//!
//! The record's events drive it, read by the runner in their order:
//! `ThreadPeerAsked` begins both entries (the asked thread's only where it
//! may answer: a contact's conversation is never told), `ThreadPeerWaited`
//! and the asking turn's end or park stop the wait, the asker archived or
//! removed settles both ends ([`PeerEntries::asker_gone`]: the record tells
//! nobody what comes back then), and `ThreadPeerAnswered` /
//! `ThreadPeerUnanswered` settle it. The tools add
//! what only they see: how a blocking call's wait ended, and an answer the
//! asked thread gave ([`PeerEntries::answered_by`]), which the asker may
//! never hear of (it is gone). Every change is guarded by the state it
//! leaves, so the tools and the runner may tell it in either order and the
//! entry only ever moves on.
//!
//! An entry is said only to a node connected that says
//! [`THREAD_ENTRY_FEATURE`], behind everything handed to that node before it
//! ([`Transcripts::send_after`]), so never ahead of the `CreateThread` that
//! makes its thread there. One for a thread whose node is away (or that has
//! none yet) is kept, the last of each key in the place it was first kept,
//! at most [`PENDING_MOST`] in all, and said when its node is back
//! ([`PeerEntries::node_up`]) or once the thread is made on its first node
//! ([`PeerEntries::thread_placed`]); one for a node connected that does not
//! take entries, or for a cloud sandbox's link, is let go, never kept.
//!
//! What is open is held here, in memory, at most [`OPEN_MOST`]: after a
//! hub restart an answer to a question asked before it still shows on the
//! asker as a [`EntryBody::PeerAnswer`], read from the record's event, as
//! `Late` or `Woke`, unless the asker still waits on it: it then settles
//! the asker's own entry ([`PeerEntries::came_back`]). What a hub before this
//! one left open is settled a little after each node is first back
//! ([`PeerEntries::node_up`], [`PeerEntries::settle_orphans`]), read from
//! the node's transcripts ([`Transcripts::peers_of`]) and the record. The
//! asker's entry, where it waits and the record still waits on it (its turn
//! runs, its `waiting_on` names the question: the node sent the call again,
//! and this hub's tools wait on with it), is taken up again
//! (`Inner::adopted_out`) and settles in place as the wait ends, a wait
//! longer than one call as an open one does (answered between two calls of
//! it, in place); one whose wait already ended on this hub, before it was
//! looked for, closes as it ended (`Inner::resolved_out`), and an answer
//! that ended it so with no entry found to show it shows as one of its own,
//! `Late` (`Inner::unplaced`); any other no longer waits (`TimedOut`, when
//! its asker stopped if this hub saw it, else now), and one sent without
//! waiting stays `Sent`; each closes. One the turn asks again
//! ([`PeerEntries::waits_again`]) waits again: its entry taken up for as
//! long again, one this run closed as no longer waited for taken up again
//! (`Inner::closed_out`), and a wait kept as ended before it was looked for
//! no longer holds. The asked thread's, where its question is still out and
//! its asker still there, is taken up again (`Inner::adopted`) and settles
//! in place as it is answered or given back; otherwise it closes as
//! answered or given back where this hub saw it (`Inner::resolved`), as no
//! longer waited for where its asker is gone (as
//! [`PeerEntries::asker_gone`] says it), and as ended where its question is
//! no longer out.
//!
//! The hub says entries of its own into a thread the same way
//! ([`PeerEntries::say`]): a message stopped before its turn began, shown
//! as it was sent. Each is kept for a node away, and said when it is back,
//! as a question's is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use pill_proto::transcript::{EntryBody, PeerArrival, PeerAskState, PeerDirection};
use pill_proto::wire::{HubFrame, ThreadEntryOrder, THREAD_ENTRY_FEATURE};
use pill_proto::{Actor, Millis, NodeId, ThreadId, ThreadState};
use serde_json::Value;

use crate::clock::Clock;
use crate::consult::{node_says, ORPHAN_GRACE};
use crate::nodes::Nodes;
use crate::peer_waits::{PeerOutcome, WaitOver};
use crate::record::Record;
use crate::transcripts::Transcripts;

/// The most entries kept for nodes away, all threads together.
pub const PENDING_MOST: usize = 1_024;
/// The most questions held open at once; past it the oldest goes.
pub const OPEN_MOST: usize = 4_096;
/// The most of a question or an answer an entry keeps, in characters; the
/// call and the message that carry it have it whole.
pub const ENTRY_TEXT_MOST: usize = 32_000;
/// The most questions this hub's run remembers it began, so what it said
/// of them is never taken for what a hub before it left open.
pub const OURS_MOST: usize = 4_096;
/// The most answers and give-backs remembered of questions this hub's run
/// does not hold, for the orphans they settle.
pub const RESOLVED_MOST: usize = 1_024;
/// A thread's name when it has no title and no role.
pub const UNNAMED: &str = "Thread";

/// The transcript's key of question `id`'s [`EntryBody::PeerAsk`], on
/// either thread.
pub fn ask_key(id: &str) -> String {
    format!("peer_ask:{id}")
}

/// The transcript's key of question `id`'s [`EntryBody::PeerAnswer`].
pub fn answer_key(id: &str) -> String {
    format!("peer_answer:{id}")
}

/// How a thread is named to the other end: its title, else its role's
/// name, else [`UNNAMED`]; never its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub label: String,
    pub role: Option<String>,
}

impl Named {
    fn of(title: &str, role: Option<String>) -> Named {
        let role = role.map(|role| role.trim().to_owned()).filter(|role| !role.is_empty());
        let title = title.trim();
        let label = match (title.is_empty(), &role) {
            (false, _) => title.to_owned(),
            (true, Some(role)) => role.clone(),
            (true, None) => UNNAMED.to_owned(),
        };
        Named { label, role }
    }

    fn unnamed() -> Named {
        Named { label: UNNAMED.to_owned(), role: None }
    }
}

/// One end's entry as it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Leg {
    state: PeerAskState,
    answer: Option<String>,
    answered_at: Option<Millis>,
}

impl Leg {
    fn new(state: PeerAskState) -> Leg {
        Leg { state, answer: None, answered_at: None }
    }

    /// No longer waited for, since `at`: when it stopped, for how long it
    /// was waited for.
    fn stop(&mut self, at: Millis) {
        self.state = PeerAskState::TimedOut;
        self.answer = None;
        self.answered_at = Some(at);
    }

    fn settle(&mut self, state: PeerAskState, answer: &str, at: Millis) {
        self.state = state;
        self.answer = Some(clip(answer));
        self.answered_at = Some(at);
    }
}

/// One question between two threads, open.
#[derive(Clone, Debug)]
struct Open {
    asker: ThreadId,
    asked: ThreadId,
    /// How the asker is named to the thread asked, and the other way.
    asker_named: Named,
    asked_named: Named,
    question: String,
    blocking: bool,
    wait_ms: Option<u64>,
    /// The thread asked was at rest, and the question woke it.
    woke: bool,
    asked_at: Millis,
    outgoing: Leg,
    /// None where the thread asked may not answer (it is never told).
    incoming: Option<Leg>,
    /// What came back reached the asker: its entry changes no more.
    back: bool,
}

impl Open {
    fn entry(&self, direction: PeerDirection) -> EntryBody {
        let (leg, peer_thread, named, wait_ms) = match direction {
            PeerDirection::Outgoing => (&self.outgoing, &self.asked, &self.asked_named, self.wait_ms),
            PeerDirection::Incoming => (self.incoming.as_ref().unwrap_or(&self.outgoing), &self.asker, &self.asker_named, None),
        };
        EntryBody::PeerAsk {
            ask_id: String::new(),
            direction,
            peer_thread: peer_thread.clone(),
            peer_label: named.label.clone(),
            peer_role: named.role.clone(),
            question: self.question.clone(),
            blocking: self.blocking,
            asked_at: Some(self.asked_at),
            wait_ms,
            woke: self.woke,
            state: leg.state,
            answer: leg.answer.clone(),
            answered_at: leg.answered_at,
        }
    }

    /// The asker's entry, said under its key: open while the question is
    /// out.
    fn outgoing_said(&self, id: &str) -> Said {
        let open = !self.back && !matches!(self.outgoing.state, PeerAskState::Answered | PeerAskState::Ended);
        Said { thread: self.asker.clone(), key: ask_key(id), open, entry: with_id(self.entry(PeerDirection::Outgoing), id) }
    }

    /// The asked thread's entry, said under its key, if it is told: open
    /// until it answers or gives the question back.
    fn incoming_said(&self, id: &str) -> Option<Said> {
        let leg = self.incoming.as_ref()?;
        let open = leg.state == PeerAskState::Waiting;
        Some(Said { thread: self.asked.clone(), key: ask_key(id), open, entry: with_id(self.entry(PeerDirection::Incoming), id) })
    }

    fn done(&self) -> bool {
        self.back && self.incoming.as_ref().is_none_or(|leg| leg.state != PeerAskState::Waiting)
    }
}

fn with_id(mut entry: EntryBody, id: &str) -> EntryBody {
    if let EntryBody::PeerAsk { ask_id, .. } = &mut entry {
        *ask_id = id.to_owned();
    }
    entry
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(ENTRY_TEXT_MOST) {
        Some((at, _)) => text[..at].to_owned(),
        None => text.to_owned(),
    }
}

/// Why a question came back unanswered, without who (the entry names the
/// thread): the record's `No answer from <thread>: <why>` read as `<why>`.
pub fn unanswered_why(by: &str, text: &str) -> String {
    let text = text.trim();
    let why = text.strip_prefix(&format!("No answer from {by}:")).map(str::trim).unwrap_or(text);
    match why.is_empty() {
        true => "No answer".to_owned(),
        false => why.to_owned(),
    }
}

/// One entry to say.
#[derive(Clone, Debug)]
struct Said {
    thread: ThreadId,
    key: String,
    open: bool,
    entry: EntryBody,
}

struct Wired {
    nodes: Nodes,
    record: Record,
    transcripts: Transcripts,
    clock: Arc<dyn Clock>,
}

#[derive(Default)]
struct Inner {
    open: HashMap<String, Open>,
    /// Every question this hub's run began ([`PeerEntries::asked`]), at
    /// most [`OURS_MOST`], oldest first in `ours_order`: never an orphan,
    /// whatever its node's transcript still says.
    ours: HashSet<String>,
    ours_order: VecDeque<String>,
    /// The nodes looked over for orphans in this hub's run: each once.
    scanned: HashSet<NodeId>,
    /// Those of them looked over to the end: no entry a hub before this one
    /// left is found there any more.
    looked: HashSet<NodeId>,
    /// The asked thread's entries a hub before this one left waiting,
    /// whose question is still out: settled in place as it is answered or
    /// given back, or its asker goes.
    adopted: HashMap<String, Adopted>,
    /// What came of questions this hub's run does not hold, by question:
    /// for an orphan found after it. At most [`RESOLVED_MOST`].
    resolved: HashMap<String, Resolved>,
    resolved_order: VecDeque<String>,
    /// The asker's entries a hub before this one left waiting, whose wait
    /// the record still holds (the node sent the call again): settled in
    /// place as the wait ends, or its asker stops or goes. Apart from
    /// `adopted`, so the asked side of the same question is still looked
    /// for on its own. At most [`OPEN_MOST`].
    adopted_out: HashMap<String, AdoptedOut>,
    /// How the asker's wait on a question this run does not hold ended,
    /// by question: for an orphan found after it. At most
    /// [`RESOLVED_MOST`].
    resolved_out: HashMap<String, Leg>,
    resolved_out_order: VecDeque<String>,
    /// The answers in `resolved_out` no call took, by question, each as an
    /// answer of its own: said once its asker's node was looked over and no
    /// entry there shows it ([`Inner::looked_over`]). Only of questions
    /// `resolved_out` keeps.
    unplaced: HashMap<String, Said>,
    /// The asker's entries this run closed of questions it does not hold
    /// (taken up and settled, or a hub before this one's settled when
    /// looked for), as last said, by question: one its turn asks again
    /// ([`PeerEntries::waits_again`]) is taken up again. Only one still
    /// waiting or timed out is kept, the only ones that can be
    /// (`asked_again_out`). At most [`RESOLVED_MOST`].
    closed_out: HashMap<String, AdoptedOut>,
    closed_out_order: VecDeque<String>,
    /// When each asker stopped waiting (its turn ended or was parked, or
    /// it went), as this run saw it: an orphan of its found after says
    /// so. At most [`RESOLVED_MOST`].
    stopped: HashMap<ThreadId, Millis>,
    stopped_order: VecDeque<ThreadId>,
    /// The last entry of each key that could not be said (its thread's
    /// node away), by thread and key, numbered in the order it was first
    /// kept: said, in that order, when the node is back.
    pending: HashMap<(ThreadId, String), Kept>,
    next: u64,
    /// Every entry said, in order: tests alone.
    #[cfg(test)]
    said: Vec<Said>,
}

/// An asked thread's entry a hub before this one left waiting, taken up.
#[derive(Clone, Debug)]
struct Adopted {
    asked: ThreadId,
    asker: ThreadId,
    entry: EntryBody,
}

/// An asker's entry a hub before this one left waiting, taken up while
/// the record still waits on it.
#[derive(Clone, Debug)]
struct AdoptedOut {
    asker: ThreadId,
    entry: EntryBody,
}

/// What came of a question: answered (its answer), or given back (why).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Resolved {
    answered: bool,
    text: String,
    at: Millis,
}

/// What becomes of an entry a hub before this one left open.
#[derive(Clone, Debug, PartialEq)]
enum Orphan {
    /// Said again as it now stands, closed.
    Close(Box<EntryBody>),
    /// Kept waiting, and taken up: its question is still out.
    Adopt,
}

/// What becomes of `entry`, an open question a hub before this one left
/// on a transcript (none for anything else). The asker's stops waiting
/// (a blocking one taken up or as its wait ended: [`outgoing_settled`]):
/// a blocking one `TimedOut`, now; one sent without waiting is `Sent`; any
/// other stays as it stands; each closes.
/// The asked thread's, still waiting: as this hub saw it answered or given
/// back (`resolved`); else no longer waited for where its asker is gone
/// (`asker_alive`), as [`PeerEntries::asker_gone`] says it, never its own
/// session ending; else taken up where its question is still out
/// (`pending`); else ended, now.
fn orphan_settled(entry: &EntryBody, asker_alive: bool, pending: bool, resolved: Option<&Resolved>, now: Millis) -> Option<Orphan> {
    let EntryBody::PeerAsk { direction, blocking, state, answer, answered_at, .. } = entry else { return None };
    let mut leg = Leg { state: *state, answer: answer.clone(), answered_at: *answered_at };
    match (*direction, *state) {
        (PeerDirection::Outgoing, PeerAskState::Waiting) if *blocking => leg.stop(now),
        (PeerDirection::Outgoing, PeerAskState::Waiting) => leg = Leg::new(PeerAskState::Sent),
        (PeerDirection::Incoming, PeerAskState::Waiting) => match resolved {
            Some(Resolved { answered: true, text, at }) => leg.settle(PeerAskState::Answered, text, *at),
            Some(Resolved { answered: false, text, at }) => leg.settle(PeerAskState::Ended, text, *at),
            None if !asker_alive => leg.stop(now),
            None if pending => return Some(Orphan::Adopt),
            None => {
                leg = Leg::new(PeerAskState::Ended);
                leg.answered_at = Some(now);
            }
        },
        _ => {}
    }
    Some(Orphan::Close(Box::new(with_leg(entry, &leg))))
}

/// What becomes of an asker's blocking entry a hub before this one left
/// waiting (any other: as [`orphan_settled`] says). As its wait ended on
/// this hub before it was looked for (`resolved_out`); else taken up while
/// the record still waits on it (`still_waits`); else no longer waited
/// for, since its asker stopped (`stopped_at`) or now. One that hub left
/// timed out while the record still waited on it is answered too where its
/// answer came in place here: that answer shows nowhere else
/// ([`PeerEntries::came_back`]).
fn outgoing_settled(entry: &EntryBody, still_waits: bool, resolved_out: Option<&Leg>, stopped_at: Option<Millis>, now: Millis) -> Option<Orphan> {
    let EntryBody::PeerAsk { direction: PeerDirection::Outgoing, blocking: true, state: state @ (PeerAskState::Waiting | PeerAskState::TimedOut), .. } = entry else {
        return orphan_settled(entry, true, false, None, now);
    };
    let waiting = *state == PeerAskState::Waiting;
    if let Some(leg) = resolved_out.filter(|leg| waiting || leg.state == PeerAskState::Answered) {
        return Some(Orphan::Close(Box::new(with_leg(entry, leg))));
    }
    if !waiting {
        return orphan_settled(entry, true, false, None, now);
    }
    if still_waits {
        return Some(Orphan::Adopt);
    }
    let mut leg = Leg::new(PeerAskState::Waiting);
    leg.stop(stopped_at.unwrap_or(now));
    Some(Orphan::Close(Box::new(with_leg(entry, &leg))))
}

/// How a blocking call's wait ended, as a [`Leg`] that was waiting; `None`
/// while the turn still waits in the record past the call
/// ([`WaitOver::StillWaits`]), whose entry stays waiting.
fn leg_over(over: &WaitOver, now: Millis) -> Option<Leg> {
    let mut leg = Leg::new(PeerAskState::Waiting);
    match over {
        WaitOver::Settled(PeerOutcome::Answered { text, .. }) => leg.settle(PeerAskState::Answered, text, now),
        WaitOver::Settled(PeerOutcome::Unanswered { by, text }) => leg.settle(PeerAskState::Ended, &unanswered_why(by, text), now),
        WaitOver::Settled(PeerOutcome::Waited { .. }) | WaitOver::TurnEnded | WaitOver::GivenUp | WaitOver::TimedOut => leg.stop(now),
        WaitOver::StillWaits { .. } => return None,
    }
    Some(leg)
}

/// `entry` as `leg` says it stands.
fn with_leg(entry: &EntryBody, leg: &Leg) -> EntryBody {
    let mut entry = entry.clone();
    if let EntryBody::PeerAsk { state, answer, answered_at, .. } = &mut entry {
        *state = leg.state;
        *answer = leg.answer.clone();
        *answered_at = leg.answered_at;
    }
    entry
}

/// An asker's `entry` waiting again, for `wait` more from `now` (`None`: no
/// end of its own), counted from when it was asked as an open one is
/// ([`PeerEntries::waits_again`]).
fn waiting_again(entry: &EntryBody, wait: Option<u64>, now: Millis) -> EntryBody {
    let mut entry = with_leg(entry, &Leg::new(PeerAskState::Waiting));
    if let EntryBody::PeerAsk { blocking, asked_at, wait_ms, .. } = &mut entry {
        *blocking = true;
        let since = u64::try_from(now.saturating_sub(asked_at.unwrap_or(now)).max(0)).unwrap_or(0);
        *wait_ms = wait.map(|ms| since.saturating_add(ms));
    }
    entry
}

/// Whether an asker's closed `entry` is one its turn asking again takes up
/// again ([`Inner::waits_out_again`]): an outgoing one still waiting or timed
/// out. One answered, ended or sent stays as it is.
fn asked_again_out(entry: &EntryBody) -> bool {
    matches!(entry, EntryBody::PeerAsk { direction: PeerDirection::Outgoing, state: PeerAskState::Waiting | PeerAskState::TimedOut, .. })
}

#[derive(Clone, Debug)]
struct Kept {
    n: u64,
    open: bool,
    entry: EntryBody,
}

impl Inner {
    /// Whether `entry` (on a transcript, open) is one a hub before this one
    /// left: never a question this run holds or began, nor an asked
    /// thread's entry it took up already.
    fn orphan(&self, entry: &EntryBody) -> bool {
        let EntryBody::PeerAsk { ask_id, direction, .. } = entry else { return false };
        let taken = match direction {
            PeerDirection::Incoming => self.adopted.contains_key(ask_id),
            PeerDirection::Outgoing => self.adopted_out.contains_key(ask_id),
        };
        !self.open.contains_key(ask_id) && !self.ours.contains(ask_id) && !taken
    }

    /// How the asker's wait on `id`, a question this run does not hold,
    /// ended. One that ended answered or given back is never undone by a
    /// stop after it.
    fn resolve_out(&mut self, id: &str, leg: Leg) {
        let ended = |leg: &Leg| matches!(leg.state, PeerAskState::Answered | PeerAskState::Ended);
        match self.resolved_out.get(id) {
            Some(was) if ended(was) && !ended(&leg) => return,
            Some(_) => {}
            None => self.resolved_out_order.push_back(id.to_owned()),
        }
        self.resolved_out.insert(id.to_owned(), leg);
        while self.resolved_out_order.len() > RESOLVED_MOST {
            if let Some(oldest) = self.resolved_out_order.pop_front() {
                self.resolved_out.remove(&oldest);
                self.unplaced.remove(&oldest);
            }
        }
    }

    /// `asker` stopped waiting at `at`.
    fn stop_asker(&mut self, asker: &ThreadId, at: Millis) {
        if self.stopped.insert(asker.clone(), at).is_none() {
            self.stopped_order.push_back(asker.clone());
        }
        while self.stopped_order.len() > RESOLVED_MOST {
            if let Some(oldest) = self.stopped_order.pop_front() {
                self.stopped.remove(&oldest);
            }
        }
    }

    /// The asker's entry taken up for `id`, settled as `leg` says, closed,
    /// and let go. None where none was taken up for that asker.
    fn settle_out(&mut self, id: &str, asker: Option<&ThreadId>, leg: &Leg) -> Option<Said> {
        if asker.is_some_and(|asker| self.adopted_out.get(id).is_none_or(|adopted| &adopted.asker != asker)) {
            return None;
        }
        let adopted = self.adopted_out.remove(id)?;
        let entry = with_leg(&adopted.entry, leg);
        self.close_out(id, AdoptedOut { asker: adopted.asker.clone(), entry: entry.clone() });
        Some(Said { thread: adopted.asker, key: ask_key(id), open: false, entry })
    }

    /// The asker's entry for `id`, a question this run does not hold, was
    /// closed as `closed` says: kept, should its turn ask it again, where
    /// it can be ([`asked_again_out`]: still waiting or timed out). One
    /// answered, ended or sent is never taken up again, so it is not kept,
    /// and holds no place a question that can be asked again needs; what was
    /// kept for `id` before it no longer holds.
    fn close_out(&mut self, id: &str, closed: AdoptedOut) {
        if !asked_again_out(&closed.entry) {
            if self.closed_out.remove(id).is_some() {
                self.closed_out_order.retain(|kept| kept != id);
            }
            return;
        }
        if self.closed_out.insert(id.to_owned(), closed).is_none() {
            self.closed_out_order.push_back(id.to_owned());
        }
        while self.closed_out_order.len() > RESOLVED_MOST {
            if let Some(oldest) = self.closed_out_order.pop_front() {
                self.closed_out.remove(&oldest);
            }
        }
    }

    /// `asker`'s turn waits on `id`, a question this run does not hold,
    /// again (it asked it again), for `wait_ms` more. How its wait ended
    /// before it was looked for no longer holds, unless it was answered or
    /// given back, so it is taken up when it is; its entry taken up waits
    /// on, for as long again; one this run closed as no longer waited for
    /// is taken up again. One answered or given back stays as it is. The
    /// entry to say, if any.
    fn waits_out_again(&mut self, asker: &ThreadId, id: &str, wait_ms: Option<u64>, now: Millis) -> Option<Said> {
        let ended = |state: PeerAskState| matches!(state, PeerAskState::Answered | PeerAskState::Ended);
        if self.resolved_out.get(id).is_some_and(|leg| !ended(leg.state)) {
            self.resolved_out.remove(id);
            self.resolved_out_order.retain(|kept| kept != id);
        }
        let entry = match self.adopted_out.get(id) {
            Some(adopted) if &adopted.asker == asker => adopted.entry.clone(),
            Some(_) => return None,
            None => {
                let again = |closed: &&AdoptedOut| &closed.asker == asker && asked_again_out(&closed.entry);
                let entry = self.closed_out.get(id).filter(again)?.entry.clone();
                if self.adopted_out.len() >= OPEN_MOST {
                    return None;
                }
                self.closed_out.remove(id);
                self.closed_out_order.retain(|kept| kept != id);
                entry
            }
        };
        let entry = waiting_again(&entry, wait_ms, now);
        self.adopted_out.insert(id.to_owned(), AdoptedOut { asker: asker.clone(), entry: entry.clone() });
        Some(Said { thread: asker.clone(), key: ask_key(id), open: true, entry })
    }

    /// The asker's wait on `id`, a question this run does not hold, ended
    /// as `leg` says: its entry taken up settles in place; else it is kept
    /// for when it is looked for.
    fn out_ended(&mut self, id: &str, asker: Option<&ThreadId>, leg: Leg) -> Option<Said> {
        match self.settle_out(id, asker, &leg) {
            Some(said) => Some(said),
            None => {
                self.resolve_out(id, leg);
                None
            }
        }
    }

    /// `node` was looked over to the end, holding the threads `on` says: the
    /// answers kept for an entry of theirs that was not found (it never
    /// reached the transcript), to say now, each as an answer of its own.
    fn looked_over(&mut self, node: &NodeId, on: impl Fn(&ThreadId) -> bool) -> Vec<Said> {
        self.looked.insert(node.clone());
        let ids: Vec<String> = self.resolved_out_order.iter().filter(|id| self.unplaced.get(*id).is_some_and(|said| on(&said.thread))).cloned().collect();
        ids.iter().filter_map(|id| self.unplaced.remove(id)).collect()
    }

    /// This run began `id`.
    fn began(&mut self, id: &str) {
        if self.ours.insert(id.to_owned()) {
            self.ours_order.push_back(id.to_owned());
        }
        while self.ours_order.len() > OURS_MOST {
            if let Some(oldest) = self.ours_order.pop_front() {
                self.ours.remove(&oldest);
            }
        }
    }

    /// What came of a question this run does not hold.
    fn resolve(&mut self, id: &str, resolved: Resolved) {
        if self.resolved.insert(id.to_owned(), resolved).is_none() {
            self.resolved_order.push_back(id.to_owned());
        }
        while self.resolved_order.len() > RESOLVED_MOST {
            if let Some(oldest) = self.resolved_order.pop_front() {
                self.resolved.remove(&oldest);
            }
        }
    }

    /// The asked thread's entry taken up for `id`, settled as `leg` says,
    /// closed, and let go. None where none was taken up there (`asked`).
    fn settle_adopted(&mut self, id: &str, asked: Option<&str>, leg: &Leg) -> Option<Said> {
        if asked.is_some_and(|asked| self.adopted.get(id).is_none_or(|adopted| adopted.asked.as_str() != asked)) {
            return None;
        }
        let adopted = self.adopted.remove(id)?;
        Some(Said { thread: adopted.asked, key: ask_key(id), open: false, entry: with_leg(&adopted.entry, leg) })
    }

    /// Keeps `entry` to say when its node is back. A key kept already
    /// keeps its place (its first number), so its card lands where it
    /// would have; a new one is kept while there is room. False when there
    /// was none, and it is let go.
    fn keep(&mut self, at: (ThreadId, String), open: bool, entry: EntryBody) -> bool {
        if let Some(kept) = self.pending.get_mut(&at) {
            kept.open = open;
            kept.entry = entry;
            return true;
        }
        if self.pending.len() >= PENDING_MOST {
            return false;
        }
        self.next += 1;
        let n = self.next;
        self.pending.insert(at, Kept { n, open, entry });
        true
    }
}

/// How saying one entry went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sent {
    /// Handed to the thread's node.
    Said,
    /// Its node is away, or it has none yet, or that is an Agent-Managed
    /// server that refuses it: kept for when it is there.
    Away,
    /// Never said there: a node connected that does not take entries, or
    /// a cloud sandbox's link (which holds no node of the workspace).
    Never,
}

/// A thread-entry frame's number in this run of the hub: each one sent is
/// new to the node.
static ENTRY_NEXT: AtomicU64 = AtomicU64::new(1);

/// Says `entry` into `thread`'s transcript under `key`, on the node that
/// holds the thread, only where that node is connected and says
/// [`THREAD_ENTRY_FEATURE`]. It goes behind everything handed to that node
/// before it ([`Transcripts::send_after`]), so it never reaches the node
/// ahead of the thread's `CreateThread`, which the node needs to write it.
fn send(wired: &Wired, thread: &ThreadId, key: &str, open: bool, entry: EntryBody) -> Sent {
    let Some(view) = wired.transcripts.view(thread) else { return Sent::Away };
    if view.link.is_some() {
        return Sent::Never;
    }
    let Some(node) = view.node else { return Sent::Away };
    if !node_says(&wired.nodes, &node, THREAD_ENTRY_FEATURE) {
        let connected = wired.nodes.connected_now().iter().any(|(id, _)| id == &node);
        return if connected { Sent::Never } else { Sent::Away };
    }
    // An Agent-Managed server its thread may run on no more (it left that
    // project) is never told what two threads say: kept as for a node away,
    // for wherever the thread is placed next.
    if crate::runner::server_refuses_now(&wired.nodes, &wired.record, thread, &node) {
        return Sent::Away;
    }
    let id = format!("thread-entry:{thread}:{key}:{}.{}", wired.clock.now(), ENTRY_NEXT.fetch_add(1, Ordering::Relaxed));
    wired.transcripts.send_after(&node, &HubFrame::ThreadEntry(ThreadEntryOrder { id, thread: thread.clone(), key: key.to_owned(), open, entry }));
    Sent::Said
}

/// The entries of the questions between threads: begun and moved on by the
/// runner from the record's events and by the tools from their calls, and
/// said on the threads' nodes.
#[derive(Default)]
pub struct PeerEntries {
    wired: OnceLock<Wired>,
    inner: Mutex<Inner>,
}

/// What came back to an asker (`ThreadPeerAnswered`,
/// `ThreadPeerUnanswered`), as the runner read it.
#[derive(Clone, Debug)]
pub struct CameBack<'a> {
    pub asker: &'a ThreadId,
    pub question: &'a str,
    /// The thread asked, by id.
    pub by: &'a str,
    pub answered: bool,
    pub text: &'a str,
    /// It went to the asker as a message (no turn of the asker's that
    /// asked was running), which wakes it.
    pub queued: bool,
    /// A call waiting on it took it.
    pub delivered: bool,
    /// The record still held the asker as waiting on it when it came back
    /// (the event's `waited`: it had not dropped the asker's `waiting_on`),
    /// though no call may be parked on it right now. Between the calls of a
    /// wait longer than one (the call that held its most came back
    /// `waiting`, the next not yet made), an answer is `waited` but not
    /// `delivered`: it is still the answer the asker waits on, and settles
    /// its entry in place. The record may still say `waited` for a wait the
    /// hub has stopped on its side (a call its node gave up): an entry this
    /// hub holds is `TimedOut` already then, so of those only one still
    /// `Waiting` settles in place. One a hub before this one left, not
    /// looked for yet, settles in place whether that hub left it `Waiting`
    /// or `TimedOut` ([`outgoing_settled`]).
    pub waited: bool,
    /// When the record took it (the event's time).
    pub at: Millis,
}

impl PeerEntries {
    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Gives the entries what they are said with. Once; later calls change
    /// nothing.
    pub fn wire(&self, nodes: Nodes, record: Record, transcripts: Transcripts, clock: Arc<dyn Clock>) {
        let _ = self.wired.set(Wired { nodes, record, transcripts, clock });
    }

    fn now(&self) -> Millis {
        self.wired.get().map(|wired| wired.clock.now()).unwrap_or_default()
    }

    /// How many entries wait for their node to be back.
    pub fn pending(&self) -> usize {
        self.inner().pending.len()
    }

    /// How many questions are held open.
    pub fn open(&self) -> usize {
        self.inner().open.len()
    }

    /// Says each entry, in order, under the lock: what two callers say of
    /// one question goes out in the order its state moved. One for a node
    /// away is kept; one that is never to be said there is let go.
    fn say_all(&self, inner: &mut Inner, said: Vec<Said>) {
        #[cfg(test)]
        inner.said.extend(said.iter().cloned());
        let Some(wired) = self.wired.get() else { return };
        for Said { thread, key, open, entry } in said {
            let at = (thread.clone(), key.clone());
            match send(wired, &thread, &key, open, entry.clone()) {
                Sent::Said | Sent::Never => {
                    inner.pending.remove(&at);
                }
                Sent::Away => {
                    if !inner.keep(at, open, entry) {
                        eprintln!("pill-hub: {PENDING_MOST} peer-question entries already wait for their nodes: {key} of thread {thread} is let go");
                    }
                }
            }
        }
    }

    /// How two threads are named to each other, read from the record.
    async fn names(&self, asker: &ThreadId, asked: &ThreadId) -> (Named, Named) {
        let Some(wired) = self.wired.get() else { return (Named::unnamed(), Named::unnamed()) };
        let (asker, asked) = (asker.clone(), asked.clone());
        wired
            .record
            .read(move |store| {
                let named = |id: &ThreadId| -> Result<Named, pill_record::StoreError> {
                    let Some(row) = store.find::<pill_proto::Thread>(id.as_str())? else { return Ok(Named::unnamed()) };
                    let role = match &row.role {
                        Some(role) => store.find::<pill_proto::Role>(role.as_str())?.map(|role| role.name),
                        None => None,
                    };
                    Ok(Named::of(&store.title_for(&Actor::Hub, &row)?, role))
                };
                Ok((named(&asker)?, named(&asked)?))
            })
            .await
            .unwrap_or_else(|_| (Named::unnamed(), Named::unnamed()))
    }

    /// A question was asked of `asked` (`ThreadPeerAsked`, at `at`): both
    /// entries begin. The asked thread's only where it may `answers`; and
    /// it woke only where it was at rest and is woken to answer.
    pub async fn asked(&self, asked: &ThreadId, detail: &Value, at: Millis, answers: bool) {
        let (Some(id), Some(asker)) = (detail["question"].as_str(), detail["from"].as_str().and_then(|from| ThreadId::parse(from).ok())) else { return };
        let (asker_named, asked_named) = self.names(&asker, asked).await;
        let blocking = detail["blocking"].as_bool().unwrap_or(false);
        let wait_ms = detail["until"].as_i64().filter(|_| blocking).map(|until| u64::try_from(until.saturating_sub(at)).unwrap_or(0));
        let open = Open {
            asker,
            asked: asked.clone(),
            asker_named,
            asked_named,
            question: clip(detail["text"].as_str().unwrap_or_default()),
            blocking,
            wait_ms,
            woke: answers && detail["queued"].as_bool().unwrap_or(false),
            asked_at: at,
            outgoing: Leg::new(if blocking { PeerAskState::Waiting } else { PeerAskState::Sent }),
            incoming: answers.then(|| Leg::new(PeerAskState::Waiting)),
            back: false,
        };
        let mut inner = self.inner();
        if inner.open.contains_key(id) {
            return;
        }
        inner.began(id);
        let said = [Some(open.outgoing_said(id)), open.incoming_said(id)].into_iter().flatten().collect();
        inner.open.insert(id.to_owned(), open);
        while inner.open.len() > OPEN_MOST {
            let Some(oldest) = inner.open.iter().min_by_key(|(_, open)| open.asked_at).map(|(id, _)| id.clone()) else { break };
            inner.open.remove(&oldest);
        }
        self.say_all(&mut inner, said);
    }

    /// A blocking call's wait on `question` is over, as the tools saw it:
    /// answered or given back, in place; anything else (its time out, its
    /// turn over, the call given up), no longer waited for since now. Only
    /// an entry still waiting moves; one whose turn still waits in the
    /// record past the call ([`WaitOver::StillWaits`]) stays waiting.
    pub fn wait_over(&self, question: &str, over: &WaitOver) {
        let now = self.now();
        let mut inner = self.inner();
        let Some(open) = inner.open.get_mut(question) else {
            // One a hub before this one asked, whose call the node sent
            // again: its entry taken up settles in place, else how the wait
            // ended is kept for when it is looked for.
            let Some(leg) = leg_over(over, now) else { return };
            let said: Vec<Said> = inner.out_ended(question, None, leg).into_iter().collect();
            self.say_all(&mut inner, said);
            return;
        };
        if open.outgoing.state != PeerAskState::Waiting {
            return;
        }
        let Some(leg) = leg_over(over, now) else { return };
        open.outgoing = leg;
        let said = vec![open.outgoing_said(question)];
        self.say_all(&mut inner, said);
    }

    /// The asking turn waits on `question` again (it asked the same again,
    /// `thread_ask_peer`), for `wait_ms` more (`None`: no end of its own): an
    /// entry no longer waited for waits again. One answered or given back
    /// stays as it is. One a hub before this one asked, which this run does
    /// not hold, is taken up again (`Inner::waits_out_again`): its entry
    /// already taken up waits on, for as long again, and one this run closed
    /// still waiting or timed out (`Inner::closed_out`) is taken up again and
    /// waits; a wait kept as ended before it was looked for no longer holds,
    /// unless it was answered or given back. Only its own asker moves it.
    pub fn waits_again(&self, asker: &ThreadId, question: &str, wait_ms: Option<u64>) {
        self.waits_again_at(asker, question, wait_ms, self.now());
    }

    /// [`Self::waits_again`] at `now`: the entry's `wait_ms` counts from
    /// when it was asked, so a later time out shows the whole wait, not
    /// its last call's.
    fn waits_again_at(&self, asker: &ThreadId, question: &str, wait_ms: Option<u64>, now: Millis) {
        let mut inner = self.inner();
        if !inner.open.contains_key(question) {
            let said: Vec<Said> = inner.waits_out_again(asker, question, wait_ms, now).into_iter().collect();
            self.say_all(&mut inner, said);
            return;
        }
        let Some(open) = inner.open.get_mut(question).filter(|open| &open.asker == asker && !open.back) else { return };
        if !matches!(open.outgoing.state, PeerAskState::Waiting | PeerAskState::TimedOut) {
            return;
        }
        open.blocking = true;
        open.wait_ms = wait_ms.map(|ms| u64::try_from(now.saturating_sub(open.asked_at).max(0)).unwrap_or(0).saturating_add(ms));
        open.outgoing = Leg::new(PeerAskState::Waiting);
        let said = vec![open.outgoing_said(question)];
        self.say_all(&mut inner, said);
    }

    /// The record's time for `question`'s wait ran out (`ThreadPeerWaited`,
    /// at `at`).
    pub fn waited(&self, asker: &ThreadId, question: &str, at: Millis) {
        let mut inner = self.inner();
        if !inner.open.contains_key(question) {
            let mut leg = Leg::new(PeerAskState::Waiting);
            leg.stop(at);
            let said: Vec<Said> = inner.out_ended(question, Some(asker), leg).into_iter().collect();
            self.say_all(&mut inner, said);
            return;
        }
        let Some(open) = inner.open.get_mut(question).filter(|open| &open.asker == asker && open.outgoing.state == PeerAskState::Waiting) else { return };
        open.outgoing.stop(at);
        let said = vec![open.outgoing_said(question)];
        self.say_all(&mut inner, said);
    }

    /// `asker` stopped waiting on whatever it waited on, at `at`: its turn
    /// ended, or it was parked. What it asked stays open: an answer still
    /// reaches it.
    pub fn asker_stopped(&self, asker: &ThreadId, at: Millis) {
        let mut inner = self.inner();
        let mut said = Vec::new();
        for (id, open) in inner.open.iter_mut().filter(|(_, open)| &open.asker == asker && open.outgoing.state == PeerAskState::Waiting) {
            open.outgoing.stop(at);
            said.push(open.outgoing_said(id));
        }
        said.extend(Self::stop_adopted_out(&mut inner, asker, at));
        self.say_all(&mut inner, said);
    }

    /// `asker` stopped waiting at `at`: each of its entries a hub before
    /// this one left, taken up, no longer waits, closed; and one not looked
    /// for yet says so when it is.
    fn stop_adopted_out(inner: &mut Inner, asker: &ThreadId, at: Millis) -> Vec<Said> {
        inner.stop_asker(asker, at);
        let ids: Vec<String> = inner.adopted_out.iter().filter(|(_, adopted)| &adopted.asker == asker).map(|(id, _)| id.clone()).collect();
        let mut leg = Leg::new(PeerAskState::Waiting);
        leg.stop(at);
        ids.iter().filter_map(|id| inner.settle_out(id, Some(asker), &leg)).collect()
    }

    /// `asker` was archived or removed, at `at`: nothing it asked will
    /// come back to it (the record tells nobody), so each question it asked
    /// is settled now and let go. Its own entry stops waiting; the asked
    /// thread's, still waiting, reads as no longer waited for (`TimedOut`:
    /// the asker went on without it), never as its own session ending.
    pub fn asker_gone(&self, asker: &ThreadId, at: Millis) {
        let mut inner = self.inner();
        let ids: Vec<String> = inner.open.iter().filter(|(_, open)| &open.asker == asker).map(|(id, _)| id.clone()).collect();
        let mut said = Vec::new();
        for id in ids {
            let Some(mut open) = inner.open.remove(&id) else { continue };
            if open.outgoing.state == PeerAskState::Waiting {
                open.outgoing.stop(at);
            }
            open.back = true;
            said.push(open.outgoing_said(&id));
            if let Some(leg) = open.incoming.as_mut().filter(|leg| leg.state == PeerAskState::Waiting) {
                leg.stop(at);
                said.extend(open.incoming_said(&id));
            }
        }
        // And what a hub before this one left waiting on the threads it
        // asked, taken up: no longer waited for.
        let taken: Vec<String> = inner.adopted.iter().filter(|(_, adopted)| &adopted.asker == asker).map(|(id, _)| id.clone()).collect();
        for id in taken {
            let mut leg = Leg::new(PeerAskState::Waiting);
            leg.stop(at);
            said.extend(inner.settle_adopted(&id, None, &leg));
        }
        // And its own entries a hub before this one left waiting, taken up.
        said.extend(Self::stop_adopted_out(&mut inner, asker, at));
        self.say_all(&mut inner, said);
    }

    /// `thread` was removed: nothing is kept to say into its transcript.
    pub fn thread_removed(&self, thread: &ThreadId) {
        let mut inner = self.inner();
        inner.pending.retain(|(of, _), _| of != thread);
        inner.adopted.retain(|_, adopted| &adopted.asked != thread);
        inner.adopted_out.retain(|_, adopted| &adopted.asker != thread);
        inner.unplaced.retain(|_, said| &said.thread != thread);
        inner.closed_out.retain(|_, closed| &closed.asker != thread);
        let kept: HashSet<String> = inner.closed_out.keys().cloned().collect();
        inner.closed_out_order.retain(|id| kept.contains(id));
    }

    /// The thread asked answered `question` (its `thread_answer_peer` was
    /// taken): its own entry says so, whether or not the asker hears it.
    pub fn answered_by(&self, asked: &ThreadId, question: &str, text: &str) {
        let now = self.now();
        let mut inner = self.inner();
        let Some(open) = inner.open.get_mut(question).filter(|open| &open.asked == asked) else {
            // One this run does not hold: a hub before it left it, taken up
            // (settled now), or not yet looked for (kept for when it is).
            if inner.open.contains_key(question) {
                return;
            }
            let mut leg = Leg::new(PeerAskState::Waiting);
            leg.settle(PeerAskState::Answered, text, now);
            match inner.settle_adopted(question, Some(asked.as_str()), &leg) {
                Some(said) => self.say_all(&mut inner, vec![said]),
                None => inner.resolve(question, Resolved { answered: true, text: clip(text), at: now }),
            }
            return;
        };
        let Some(leg) = open.incoming.as_mut().filter(|leg| leg.state == PeerAskState::Waiting) else { return };
        leg.settle(PeerAskState::Answered, text, now);
        let said = open.incoming_said(question).into_iter().collect();
        if open.done() {
            inner.open.remove(question);
        }
        self.say_all(&mut inner, said);
    }

    /// What came back to the asker. Taken by the call waiting on it, or
    /// answered while the asker still waits on it between two calls of one
    /// wait (`waited`, not `queued`, its entry still waiting): the asker's
    /// entry is answered or ended in place, and no answer of its own is
    /// shown (the runner still steers it into the asking turn when no call
    /// took it). Otherwise (late, after a wait stopped or given up, sent
    /// without waiting, waking the asker, or after a restart): an answer
    /// shows as a [`EntryBody::PeerAnswer`] of its own, and a question
    /// given back ends the asker's entry. The asked thread's entry is
    /// settled either way. Every time it stamps is the record's (`at`).
    ///
    /// After a hub restart nothing is held of a question asked before it:
    /// an answer no call took still shows, but how it was asked is not
    /// known, so it reads as `Woke` when it woke the asker and `Late`
    /// otherwise, even for one asked without waiting that came into the
    /// running turn (`Async`); but where the asker's entry a hub before this
    /// one left is taken up, an answer a call took, or one that came between
    /// two calls of its wait, settles it in place as an open one does, with
    /// no answer of its own. So does one that came before that entry was
    /// looked for ([`ORPHAN_GRACE`]) while the record still waited on it
    /// (`waited`, not `queued`), with no call parked yet: the node has not
    /// sent the call again, or its wait is between two calls. It is kept as
    /// how the wait ended, for the entry to settle by when it is found; where
    /// none is found to show it, it is late, said then
    /// (`Inner::unplaced`). Not where this hub saw that wait stop, closed
    /// the entry already, or looked the asker's node over and took up none:
    /// the answer is late at once then. A question given back then shows nothing
    /// new on the asker, whose entry a hub before this one left is settled
    /// apart ([`PeerEntries::settle_orphans`]); the asked thread's, taken
    /// up, settles in place, and one not looked for yet is settled so when
    /// it is.
    pub async fn came_back(&self, back: CameBack<'_>) {
        let at = back.at;
        let known = self.inner().open.contains_key(back.question);
        // After a restart nothing is held of it: its answer is still shown,
        // named from the record.
        let unknown_named = match (known, back.answered, ThreadId::parse(back.by)) {
            (false, true, Ok(by)) if !back.delivered => Some(self.names(back.asker, &by).await.1),
            _ => None,
        };
        let on = self.wired.get().and_then(|wired| wired.transcripts.view(back.asker)).and_then(|view| view.runner());
        let mut inner = self.inner();
        let Some(open) = inner.open.get_mut(back.question) else {
            // The asker's entry a hub before this one left, taken up: in
            // place where a call took it, or where the record still waited
            // on it with no call parked (between two calls of one wait), as
            // an open one is; one that woke the asker is waited on in no turn.
            let taken_up = inner.adopted_out.get(back.question).is_some_and(|adopted| &adopted.asker == back.asker);
            // Or not looked for yet, its wait not seen to stop here: the
            // same, settled when it is found (`Inner::resolved_out`). Once
            // its node was looked over, none is found any more.
            let pending_orphan = !on.is_some_and(|node| inner.looked.contains(&node))
                && !inner.ours.contains(back.question)
                && !inner.closed_out.contains_key(back.question)
                && !inner.adopted_out.contains_key(back.question)
                && inner.resolved_out.get(back.question).is_none_or(|leg| leg.state != PeerAskState::TimedOut);
            let in_place = back.delivered || ((taken_up || pending_orphan) && back.waited && !back.queued);
            let mut said = Vec::new();
            // Of its own, unless in place. In an entry not looked for yet:
            // kept, should none be found.
            let mut unplaced = None;
            if let Some(named) = unknown_named {
                let arrival = if back.queued { PeerArrival::Woke } else { PeerArrival::Late };
                let answer = peer_answer(back.asker, back.question, back.by, &named, arrival, back.text);
                match (in_place, taken_up) {
                    (false, _) => said.push(answer),
                    (true, false) => unplaced = Some(answer),
                    (true, true) => {}
                }
            }
            // The asked thread's own entry, where a hub before this one
            // left it waiting: settled in place if it was taken up, else
            // kept for when it is looked for.
            let resolved = match back.answered {
                true => Resolved { answered: true, text: clip(back.text), at },
                false => Resolved { answered: false, text: unanswered_why(back.by, back.text), at },
            };
            let mut leg = Leg::new(PeerAskState::Waiting);
            leg.settle(if resolved.answered { PeerAskState::Answered } else { PeerAskState::Ended }, &resolved.text, at);
            match inner.settle_adopted(back.question, Some(back.by), &leg) {
                Some(settled) => said.push(settled),
                None => inner.resolve(back.question, resolved.clone()),
            }
            // The asker's own entry, where a hub before this one left it
            // waiting: answered or ended in place where it came back in
            // place (a call took it, or it came between two calls of a wait
            // taken up); else an answer ends the wait, and shows as an
            // answer of its own (above).
            let mut out = Leg::new(PeerAskState::Waiting);
            match (back.answered, in_place) {
                (true, true) => out.settle(PeerAskState::Answered, &resolved.text, at),
                (false, _) => out.settle(PeerAskState::Ended, &resolved.text, at),
                (true, false) => out.stop(at),
            }
            said.extend(inner.out_ended(back.question, Some(back.asker), out));
            if let Some(answer) = unplaced {
                inner.unplaced.insert(back.question.to_owned(), answer);
            }
            self.say_all(&mut inner, said);
            return;
        };
        if &open.asker != back.asker || open.back {
            return;
        }
        let mut said = Vec::new();
        let why = unanswered_why(back.by, back.text);
        // The asked thread's own entry.
        if let Some(leg) = open.incoming.as_mut().filter(|leg| leg.state == PeerAskState::Waiting) {
            match back.answered {
                true => leg.settle(PeerAskState::Answered, back.text, at),
                false => leg.settle(PeerAskState::Ended, &why, at),
            }
            said.extend(open.incoming_said(back.question));
        }
        open.back = true;
        // In place: a call took it, or the record still waited on it with
        // no call parked (between two calls of one wait). A wait stopped or
        // given up shows `TimedOut` already, and one that wakes the asker
        // (`queued`) is no longer waited on in any turn: neither is.
        let in_place = (back.delivered || (back.waited && !back.queued)) && open.outgoing.state == PeerAskState::Waiting;
        match (back.answered, in_place) {
            (true, true) => open.outgoing.settle(PeerAskState::Answered, back.text, at),
            (false, _) => {
                if !matches!(open.outgoing.state, PeerAskState::Answered | PeerAskState::Ended) {
                    open.outgoing.settle(PeerAskState::Ended, &why, at);
                }
            }
            (true, false) => match open.outgoing.state {
                // Answered in place already (the call told it first).
                PeerAskState::Answered | PeerAskState::Ended => {}
                state => {
                    // Nobody waits on it any longer: a wait still shown
                    // stops first.
                    if state == PeerAskState::Waiting {
                        open.outgoing.stop(at);
                    }
                    let arrival = match (back.queued, open.blocking) {
                        (true, _) => PeerArrival::Woke,
                        (false, true) => PeerArrival::Late,
                        (false, false) => PeerArrival::Async,
                    };
                    said.push(open.outgoing_said(back.question));
                    said.push(peer_answer(back.asker, back.question, back.by, &open.asked_named, arrival, back.text));
                }
            },
        }
        if !said.iter().any(|s| &s.thread == back.asker && s.key == ask_key(back.question)) {
            said.push(open.outgoing_said(back.question));
        }
        if open.done() {
            inner.open.remove(back.question);
        }
        self.say_all(&mut inner, said);
    }

    /// Says one finished entry of the hub's own (not a question's) into
    /// `thread`'s transcript under `key`, on the same terms as a question's
    /// ([`send`]): behind everything handed to its node before it. A node
    /// away keeps it for when it is back ([`PeerEntries::node_up`]); one
    /// that does not take entries never shows it, and nothing of it stays
    /// kept. False when it was not said now.
    pub fn say(&self, thread: &ThreadId, key: &str, entry: EntryBody) -> bool {
        let Some(wired) = self.wired.get() else { return false };
        let mut inner = self.inner();
        let at = (thread.clone(), key.to_owned());
        match send(wired, thread, key, false, entry.clone()) {
            Sent::Said => {
                inner.pending.remove(&at);
                true
            }
            Sent::Never => {
                inner.pending.remove(&at);
                false
            }
            Sent::Away => {
                if !inner.keep(at, false, entry) {
                    eprintln!("pill-hub: {PENDING_MOST} entries already wait for their nodes: {key} of thread {thread} is let go");
                }
                false
            }
        }
    }

    /// `node` is back (`NodeUp`): every entry kept for a thread it holds is
    /// said now, in the order it was first kept. The first time it is back
    /// in this hub's run, a little after ([`ORPHAN_GRACE`], time for its
    /// transcripts to come in), what a hub before this one left open on
    /// its threads is settled ([`PeerEntries::settle_orphans`]). Any later
    /// one was left by this hub, which settles what it holds.
    pub fn node_up(self: &Arc<Self>, node: &NodeId) {
        let Some(wired) = self.wired.get() else { return };
        self.flush(|thread| wired.transcripts.view(thread).and_then(|view| view.node).as_ref() == Some(node));
        if !self.inner().scanned.insert(node.clone()) {
            return;
        }
        let (entries, node) = (self.clone(), node.clone());
        tokio::spawn(async move {
            tokio::time::sleep(ORPHAN_GRACE).await;
            entries.settle_orphans(&node).await;
        });
    }

    /// Settles what a hub before this one left open on `node`'s threads:
    /// each question its transcripts still say is open that this run does
    /// not hold, began or took up already (`Inner::orphan`), as
    /// [`orphan_settled`] says, from what the record says of its asker and
    /// whether its question is still out. Then each answer kept for an entry
    /// that none of them shows is said as one of its own
    /// ([`Inner::looked_over`]). Said as any entry is (kept for a node away).
    /// How many it closed.
    pub async fn settle_orphans(&self, node: &NodeId) -> usize {
        let Some(wired) = self.wired.get() else { return 0 };
        let (transcripts, on) = (wired.transcripts.clone(), node.clone());
        let read = tokio::task::spawn_blocking(move || {
            let mut found = Vec::new();
            for (thread, _) in transcripts.threads_on(&on) {
                let peers = transcripts.peers_of(&thread).map_err(|why| format!("the questions of thread {thread}: {why}"))?;
                found.extend(peers.into_iter().filter(|(open, _)| *open).map(|(_, entry)| (thread.clone(), entry)));
            }
            Ok::<_, String>(found)
        })
        .await
        .map_err(|why| format!("the read stopped: {why}"))
        .and_then(|read| read);
        let found = match read {
            Ok(found) => found,
            Err(why) => {
                // Not known: left as they are, looked for again the next
                // time the node is back.
                eprintln!("pill-hub: what a hub before this one left open could not be read: {why}");
                self.inner().scanned.remove(node);
                return 0;
            }
        };
        let orphans: Vec<(ThreadId, EntryBody)> = {
            let inner = self.inner();
            found.into_iter().filter(|(_, entry)| inner.orphan(entry)).collect()
        };
        // What the record says of each asked thread's question (whether its
        // asker is still there, and whether the question is still out), and
        // of each asker's blocking wait (whether its turn runs and still
        // waits on it: the node sent the call again).
        let asks: Vec<(ThreadId, ThreadId, String)> = orphans
            .iter()
            .filter_map(|(thread, entry)| match entry {
                EntryBody::PeerAsk { ask_id, direction: PeerDirection::Incoming, peer_thread, state: PeerAskState::Waiting, .. } => Some((thread.clone(), peer_thread.clone(), ask_id.clone())),
                _ => None,
            })
            .collect();
        let waits: Vec<(ThreadId, String)> = orphans
            .iter()
            .filter_map(|(thread, entry)| match entry {
                EntryBody::PeerAsk { ask_id, direction: PeerDirection::Outgoing, blocking: true, state: PeerAskState::Waiting, .. } => Some((thread.clone(), ask_id.clone())),
                _ => None,
            })
            .collect();
        let (seen, waiting): (HashMap<String, (bool, bool)>, HashSet<String>) = match asks.is_empty() && waits.is_empty() {
            true => (HashMap::new(), HashSet::new()),
            false => {
                let read = wired
                    .record
                    .read(move |store| {
                        let mut seen = HashMap::new();
                        for (asked, asker, id) in asks {
                            let alive = store.find::<pill_proto::Thread>(asker.as_str())?.is_some_and(|row| row.state != ThreadState::Archived);
                            let pending = store.find::<pill_proto::Thread>(asked.as_str())?.is_some_and(|row| row.peer_questions.iter().any(|question| question.id == id));
                            seen.insert(id, (alive, pending));
                        }
                        let mut waiting = HashSet::new();
                        for (asker, id) in waits {
                            let waits = store.find::<pill_proto::Thread>(asker.as_str())?.is_some_and(|row| row.state == ThreadState::Running && row.waiting_on.as_ref().is_some_and(|wait| wait.question == id));
                            if waits {
                                waiting.insert(id);
                            }
                        }
                        Ok((seen, waiting))
                    })
                    .await;
                match read {
                    Ok(found) => found,
                    Err(why) => {
                        // Not known: left as they are, to settle once it is.
                        eprintln!("pill-hub: the record could not be read to settle the questions a hub before this one left open: {why}");
                        self.inner().scanned.remove(node);
                        return 0;
                    }
                }
            }
        };
        let now = wired.clock.now();
        let mut inner = self.inner();
        let mut said = Vec::new();
        for (thread, entry) in orphans {
            // Taken up or settled meanwhile: left as it is.
            if !inner.orphan(&entry) {
                continue;
            }
            let EntryBody::PeerAsk { ask_id, peer_thread, direction, .. } = &entry else { continue };
            let (ask_id, peer_thread, direction) = (ask_id.clone(), peer_thread.clone(), *direction);
            let settled = match direction {
                PeerDirection::Incoming => {
                    let (alive, pending) = seen.get(&ask_id).copied().unwrap_or((true, false));
                    orphan_settled(&entry, alive, pending, inner.resolved.get(&ask_id), now)
                }
                PeerDirection::Outgoing => outgoing_settled(&entry, waiting.contains(&ask_id), inner.resolved_out.get(&ask_id), inner.stopped.get(&thread).copied(), now),
            };
            match (settled, direction) {
                (Some(Orphan::Close(closed)), _) => {
                    eprintln!("pill-hub: question {ask_id} on thread {thread} was left open by a hub before this one: settled");
                    if direction == PeerDirection::Outgoing {
                        if matches!(&*closed, EntryBody::PeerAsk { state: PeerAskState::Answered, .. }) {
                            inner.unplaced.remove(&ask_id);
                        }
                        inner.close_out(&ask_id, AdoptedOut { asker: thread.clone(), entry: (*closed).clone() });
                    }
                    said.push(Said { thread, key: ask_key(&ask_id), open: false, entry: *closed });
                }
                (Some(Orphan::Adopt), PeerDirection::Incoming) if inner.adopted.len() < OPEN_MOST => {
                    inner.adopted.insert(ask_id, Adopted { asked: thread, asker: peer_thread, entry });
                }
                (Some(Orphan::Adopt), PeerDirection::Outgoing) if inner.adopted_out.len() < OPEN_MOST => {
                    inner.adopted_out.insert(ask_id, AdoptedOut { asker: thread, entry });
                }
                _ => {}
            }
        }
        let settled = said.len();
        said.extend(inner.looked_over(node, |thread| wired.transcripts.view(thread).is_some_and(|view| view.held_by(node))));
        self.say_all(&mut inner, said);
        settled
    }

    /// `thread` was given its node, and what makes it there (its
    /// `CreateThread`, its tools) is handed to that node already: what was
    /// kept for it while it had none is said now, behind those.
    pub fn thread_placed(&self, thread: &ThreadId) {
        self.flush(|of| of == thread);
    }

    fn flush(&self, pick: impl Fn(&ThreadId) -> bool) {
        let Some(wired) = self.wired.get() else { return };
        let mut inner = self.inner();
        let mut kept: Vec<((ThreadId, String), Kept)> = inner.pending.iter().filter(|((thread, _), _)| pick(thread)).map(|(at, kept)| (at.clone(), kept.clone())).collect();
        kept.sort_by_key(|(_, kept)| kept.n);
        for ((thread, key), Kept { open, entry, .. }) in kept {
            if send(wired, &thread, &key, open, entry) != Sent::Away {
                inner.pending.remove(&(thread, key));
            }
        }
    }
}

fn peer_answer(asker: &ThreadId, question: &str, by: &str, named: &Named, arrival: PeerArrival, text: &str) -> Said {
    let peer_thread = ThreadId::parse(by).unwrap_or_else(|_| asker.clone());
    Said {
        thread: asker.clone(),
        key: answer_key(question),
        open: false,
        entry: EntryBody::PeerAnswer { ask_id: question.to_owned(), peer_thread, peer_label: named.label.clone(), arrival, answer: clip(text) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_is_named_by_its_title_then_its_role_never_its_id() {
        assert_eq!(Named::of("Gateway work", Some("workhorse".into())), Named { label: "Gateway work".into(), role: Some("workhorse".into()) });
        assert_eq!(Named::of("  ", Some("reviewer".into())), Named { label: "reviewer".into(), role: Some("reviewer".into()) });
        assert_eq!(Named::of("", Some(" ".into())), Named { label: UNNAMED.into(), role: None });
        assert_eq!(Named::of("", None), Named::unnamed());
    }

    #[test]
    fn why_a_question_came_back_leaves_the_thread_id_out() {
        let by = "thr_01JD0000000000000000000001";
        assert_eq!(unanswered_why(by, &format!("No answer from {by}: its turn ended")), "its turn ended");
        assert_eq!(unanswered_why(by, "it was archived"), "it was archived");
        assert_eq!(unanswered_why(by, &format!("No answer from {by}:")), "No answer");
    }

    #[test]
    fn a_long_text_is_clipped_on_a_character() {
        let long = "é".repeat(ENTRY_TEXT_MOST + 5);
        assert_eq!(clip(&long).chars().count(), ENTRY_TEXT_MOST);
        assert_eq!(clip("short"), "short");
    }

    fn thread(n: u8) -> ThreadId {
        format!("thr_01JD00000000000000000000{n:02}").parse().unwrap()
    }

    fn open(blocking: bool, answers: bool) -> Open {
        Open {
            asker: thread(1),
            asked: thread(2),
            asker_named: Named::of("Asker", None),
            asked_named: Named::of("", Some("workhorse".into())),
            question: "Which port?".into(),
            blocking,
            wait_ms: blocking.then_some(60_000),
            woke: false,
            asked_at: 10,
            outgoing: Leg::new(if blocking { PeerAskState::Waiting } else { PeerAskState::Sent }),
            incoming: answers.then(|| Leg::new(PeerAskState::Waiting)),
            back: false,
        }
    }

    #[test]
    fn a_thread_that_may_not_answer_is_never_told() {
        let asked = open(true, false);
        assert!(asked.incoming_said("q1").is_none(), "a contact's conversation is never sent an entry");
        let said = asked.outgoing_said("q1");
        assert_eq!(said.thread, thread(1), "the asker's own entry still shows");
        let mut asked = asked;
        assert!(!asked.done(), "still out");
        asked.back = true;
        assert!(asked.done(), "nothing on the thread asked holds it open");
    }

    #[test]
    fn each_end_names_the_other_and_stays_open_while_the_question_is_out() {
        let mut asked = open(true, true);
        let out = asked.outgoing_said("q1");
        let inc = asked.incoming_said("q1").expect("told");
        assert!(out.open && inc.open);
        assert_eq!((out.thread.clone(), inc.thread.clone()), (thread(1), thread(2)));
        let EntryBody::PeerAsk { ask_id, direction, peer_thread, peer_label, peer_role, wait_ms, state, .. } = out.entry else { panic!("a question") };
        assert_eq!((ask_id.as_str(), direction, peer_thread, peer_label.as_str(), peer_role.as_deref(), wait_ms, state), ("q1", PeerDirection::Outgoing, thread(2), "workhorse", Some("workhorse"), Some(60_000), PeerAskState::Waiting));
        let EntryBody::PeerAsk { direction, peer_thread, peer_label, wait_ms, .. } = inc.entry else { panic!("a question") };
        assert_eq!((direction, peer_thread, peer_label.as_str(), wait_ms), (PeerDirection::Incoming, thread(1), "Asker", None));
        // Timed out, it is still open until what comes back reaches it.
        asked.outgoing.state = PeerAskState::TimedOut;
        assert!(asked.outgoing_said("q1").open);
        asked.back = true;
        assert!(!asked.outgoing_said("q1").open);
        assert!(!asked.done(), "the thread asked has not answered");
        asked.incoming.as_mut().unwrap().settle(PeerAskState::Answered, "8443", 20);
        assert!(asked.done());
        assert!(!asked.incoming_said("q1").unwrap().open);
    }

    #[test]
    fn keys_are_the_wires() {
        assert_eq!(ask_key("q1"), "peer_ask:q1");
        assert_eq!(answer_key("q1"), "peer_answer:q1");
    }

    // ----------------------------------------------------- the state machine
    //
    // Unwired, the entries still move: every entry said is kept in
    // `Inner::said` for these tests, and nothing is sent or kept pending.

    const ASKER: u8 = 1;
    const PEER: u8 = 2;

    async fn asked(entries: &PeerEntries, q: &str, blocking: bool, queued: bool, answers: bool) {
        let detail = serde_json::json!({ "question": q, "from": thread(ASKER), "text": "Which port?", "blocking": blocking, "queued": queued, "until": blocking.then_some(60_010) });
        entries.asked(&thread(PEER), &detail, 10, answers).await;
    }

    /// What came back; `waited` as `delivered` (a call took it, so the
    /// record waited on it, or neither).
    fn back<'a>(q: &'a str, by: &'a str, answered: bool, text: &'a str, queued: bool, delivered: bool, at: Millis) -> CameBack<'a> {
        back_waited(q, by, answered, text, queued, delivered, delivered, at)
    }

    #[allow(clippy::too_many_arguments)]
    fn back_waited<'a>(q: &'a str, by: &'a str, answered: bool, text: &'a str, queued: bool, delivered: bool, waited: bool, at: Millis) -> CameBack<'a> {
        static ASKER_ID: std::sync::OnceLock<ThreadId> = std::sync::OnceLock::new();
        CameBack { asker: ASKER_ID.get_or_init(|| thread(ASKER)), question: q, by, answered, text, queued, delivered, waited, at }
    }

    /// Every entry said, as (thread, key, open, entry).
    fn said(entries: &PeerEntries) -> Vec<(ThreadId, String, bool, EntryBody)> {
        entries.inner().said.iter().map(|s| (s.thread.clone(), s.key.clone(), s.open, s.entry.clone())).collect()
    }

    /// The last question entry said on `on`: its state, answer, when it
    /// was answered or stopped, and whether it is open.
    fn last_ask(entries: &PeerEntries, on: u8) -> (PeerAskState, Option<String>, Option<Millis>, bool) {
        said(entries)
            .into_iter()
            .rev()
            .find_map(|(of, key, open, entry)| match entry {
                EntryBody::PeerAsk { state, answer, answered_at, .. } if of == thread(on) && key.starts_with("peer_ask:") => Some((state, answer, answered_at, open)),
                _ => None,
            })
            .expect("a question entry")
    }

    fn answers_said(entries: &PeerEntries) -> Vec<(PeerArrival, String)> {
        said(entries)
            .into_iter()
            .filter_map(|(_, _, _, entry)| match entry {
                EntryBody::PeerAnswer { arrival, answer, .. } => Some((arrival, answer)),
                _ => None,
            })
            .collect()
    }

    fn count_of(entries: &PeerEntries, on: u8, state: PeerAskState) -> usize {
        said(entries).into_iter().filter(|(of, _, _, entry)| of == &thread(on) && matches!(entry, EntryBody::PeerAsk { state: s, .. } if *s == state)).count()
    }

    fn answered(text: &str) -> WaitOver {
        WaitOver::Settled(PeerOutcome::Answered { by: thread(PEER).to_string(), text: text.into() })
    }

    #[tokio::test]
    async fn a_question_is_held_open_until_both_ends_settle_and_nothing_is_kept_unwired() {
        let entries = PeerEntries::default();
        assert_eq!((entries.open(), entries.pending()), (0, 0));
        asked(&entries, "q1", true, false, true).await;
        assert_eq!((entries.open(), entries.pending()), (1, 0), "held open; nothing kept with no node to keep it for");
        assert_eq!(said(&entries).len(), 2, "both ends said");
        let peer = thread(PEER).to_string();
        entries.came_back(back("q1", &peer, true, "8443", false, true, 20)).await;
        assert_eq!(entries.open(), 0, "both ends settled: let go");
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("8443".into()), Some(20), false), "stamped with the record's time");
        assert_eq!(last_ask(&entries, PEER), (PeerAskState::Answered, Some("8443".into()), Some(20), false));
    }

    #[tokio::test]
    async fn the_call_and_the_runner_answer_in_place_in_either_order() {
        let peer = thread(PEER).to_string();
        // The call tells it first.
        let first = PeerEntries::default();
        asked(&first, "q1", true, false, true).await;
        first.wait_over("q1", &answered("8443"));
        first.came_back(back("q1", &peer, true, "8443", false, true, 20)).await;
        // The runner tells it first.
        let second = PeerEntries::default();
        asked(&second, "q1", true, false, true).await;
        second.came_back(back("q1", &peer, true, "8443", false, true, 20)).await;
        second.wait_over("q1", &answered("8443"));
        for entries in [&first, &second] {
            assert_eq!(last_ask(entries, ASKER).0, PeerAskState::Answered);
            assert_eq!(count_of(entries, ASKER, PeerAskState::Answered), 1 + usize::from(std::ptr::eq(entries, &first)), "said once, then once more closed when it came back");
            assert!(!last_ask(entries, ASKER).3, "closed");
            assert!(answers_said(entries).is_empty(), "taken by the call: no answer of its own");
            assert_eq!(entries.open(), 0);
        }
    }

    #[tokio::test]
    async fn the_asked_threads_answer_and_what_came_back_settle_it_once_in_either_order() {
        let peer = thread(PEER).to_string();
        let first = PeerEntries::default();
        asked(&first, "q1", false, false, true).await;
        first.answered_by(&thread(PEER), "q1", "8443");
        first.came_back(back("q1", &peer, true, "8443", false, false, 20)).await;
        let second = PeerEntries::default();
        asked(&second, "q1", false, false, true).await;
        second.came_back(back("q1", &peer, true, "8443", false, false, 20)).await;
        second.answered_by(&thread(PEER), "q1", "8443");
        for entries in [&first, &second] {
            assert_eq!(count_of(entries, PEER, PeerAskState::Answered), 1, "the peer's entry answered once");
            assert_eq!(last_ask(entries, PEER).0, PeerAskState::Answered);
            assert_eq!(answers_said(entries), vec![(PeerArrival::Async, "8443".to_owned())]);
            assert_eq!(last_ask(entries, ASKER).0, PeerAskState::Sent, "the asker's stays as it was sent");
            assert_eq!(entries.open(), 0);
        }
        // Only the thread asked answers its own entry.
        let third = PeerEntries::default();
        asked(&third, "q1", false, false, true).await;
        third.answered_by(&thread(3), "q1", "not mine");
        assert_eq!(count_of(&third, PEER, PeerAskState::Answered), 0);
    }

    #[tokio::test]
    async fn the_records_tick_and_the_calls_end_time_out_once_in_either_order() {
        let first = PeerEntries::default();
        asked(&first, "q1", true, false, true).await;
        first.waited(&thread(ASKER), "q1", 30);
        first.wait_over("q1", &WaitOver::Settled(PeerOutcome::Waited { why: "no answer yet".into() }));
        let second = PeerEntries::default();
        asked(&second, "q1", true, false, true).await;
        second.wait_over("q1", &WaitOver::TimedOut);
        second.waited(&thread(ASKER), "q1", 30);
        for entries in [&first, &second] {
            assert_eq!(count_of(entries, ASKER, PeerAskState::TimedOut), 1, "timed out once");
            let (state, answer, stopped, open) = last_ask(entries, ASKER);
            assert_eq!((state, answer, open), (PeerAskState::TimedOut, None, true), "an answer may still come");
            assert!(stopped.is_some(), "when it stopped is stamped");
        }
        assert_eq!(last_ask(&first, ASKER).2, Some(30), "the record's time");
        // Another asker's tick moves nothing.
        let third = PeerEntries::default();
        asked(&third, "q1", true, false, true).await;
        third.waited(&thread(3), "q1", 30);
        assert_eq!(count_of(&third, ASKER, PeerAskState::TimedOut), 0);
    }

    /// The asker's last question entry's `wait_ms`.
    fn last_wait_ms(entries: &PeerEntries) -> Option<u64> {
        said(entries)
            .into_iter()
            .rev()
            .find_map(|(of, key, _, entry)| match entry {
                EntryBody::PeerAsk { wait_ms, .. } if of == thread(ASKER) && key.starts_with("peer_ask:") => Some(wait_ms),
                _ => None,
            })
            .expect("a question entry")
    }

    #[tokio::test]
    async fn a_call_that_held_its_most_while_the_turn_still_waits_leaves_the_entry_waiting() {
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        let before = said(&entries).len();
        entries.wait_over("q1", &WaitOver::StillWaits { until: Some(60_010), left_ms: Some(30_000), peer: Some("running".into()) });
        assert_eq!(said(&entries).len(), before, "nothing said");
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true), "still waiting");
        entries.wait_over("q1", &WaitOver::StillWaits { until: None, left_ms: None, peer: None });
        assert_eq!(last_ask(&entries, ASKER).0, PeerAskState::Waiting);
    }

    #[tokio::test]
    async fn a_question_timed_out_waits_again_when_asked_again_counting_the_whole_wait() {
        for stopped in [WaitOver::GivenUp, WaitOver::TimedOut] {
            let entries = PeerEntries::default();
            asked(&entries, "q1", true, false, true).await;
            assert_eq!(last_wait_ms(&entries), Some(60_000));
            entries.wait_over("q1", &stopped);
            assert_eq!(last_ask(&entries, ASKER).0, PeerAskState::TimedOut);
            // Asked again at 1_200_010 for 30 s more: 20 minutes waited
            // already, and 30 s.
            entries.waits_again_at(&thread(ASKER), "q1", Some(30_000), 1_200_010);
            assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true), "waits again, in place");
            assert_eq!(last_wait_ms(&entries), Some(1_230_000), "the whole wait");
        }
        // The record's tick, then asked again with no end of its own.
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.waited(&thread(ASKER), "q1", 60_010);
        assert_eq!(last_ask(&entries, ASKER).0, PeerAskState::TimedOut);
        entries.waits_again_at(&thread(ASKER), "q1", None, 70_000);
        assert_eq!((last_ask(&entries, ASKER).0, last_wait_ms(&entries)), (PeerAskState::Waiting, None));
        // Still waiting: asked again, it keeps waiting with the new time.
        entries.waits_again_at(&thread(ASKER), "q1", Some(5_000), 80_010);
        assert_eq!((last_ask(&entries, ASKER).0, last_wait_ms(&entries)), (PeerAskState::Waiting, Some(85_000)));
        // A clock behind the question counts nothing before it.
        entries.waits_again_at(&thread(ASKER), "q1", Some(5_000), 0);
        assert_eq!(last_wait_ms(&entries), Some(5_000));
    }

    #[tokio::test]
    async fn waiting_again_leaves_settled_given_back_and_others_entries_alone() {
        let peer = thread(PEER).to_string();
        // Answered by the call.
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &answered("8443"));
        let before = said(&entries).len();
        entries.waits_again_at(&thread(ASKER), "q1", Some(5_000), 100);
        assert_eq!((said(&entries).len(), last_ask(&entries, ASKER).0), (before, PeerAskState::Answered));
        // Given back (ended) by the call.
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::Settled(PeerOutcome::Unanswered { by: peer.clone(), text: "its turn ended".into() }));
        let before = said(&entries).len();
        entries.waits_again_at(&thread(ASKER), "q1", Some(5_000), 100);
        assert_eq!((said(&entries).len(), last_ask(&entries, ASKER).0), (before, PeerAskState::Ended));
        // What came back reached the asker already (`back`).
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::TimedOut);
        entries.came_back(back("q1", &peer, true, "8443", false, true, 40)).await;
        let before = said(&entries).len();
        entries.waits_again_at(&thread(ASKER), "q1", Some(5_000), 100);
        assert_eq!((said(&entries).len(), last_ask(&entries, ASKER).0), (before, PeerAskState::TimedOut));
        // Another asker moves nothing.
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::TimedOut);
        let before = said(&entries).len();
        entries.waits_again_at(&thread(3), "q1", Some(5_000), 100);
        assert_eq!((said(&entries).len(), last_ask(&entries, ASKER).0), (before, PeerAskState::TimedOut));
        // Nor does a question it never had.
        entries.waits_again_at(&thread(ASKER), "q2", Some(5_000), 100);
        assert_eq!(said(&entries).len(), before);
    }

    #[tokio::test]
    async fn a_call_given_up_times_out_and_the_answer_after_arrives_late() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::GivenUp);
        let (state, _, stopped, open) = last_ask(&entries, ASKER);
        assert_eq!((state, open), (PeerAskState::TimedOut, true));
        assert!(stopped.is_some());
        entries.came_back(back("q1", &peer, true, "8443", false, false, 40)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "8443".to_owned())]);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, stopped, false), "said again closed, as it was");
        assert_eq!(last_ask(&entries, PEER), (PeerAskState::Answered, Some("8443".into()), Some(40), false));
        assert_eq!(entries.open(), 0);
    }

    /// Between two calls of one wait: the call that held its most came
    /// back `waiting`, the next is not made yet, and the answer comes. The
    /// record still waited on it (`waited`), no call took it (`delivered`
    /// false) and the asking turn runs (`queued` false): the asker's entry
    /// settles answered in place, never timed out, and no answer of its own
    /// is shown.
    #[tokio::test]
    async fn an_answer_between_the_calls_of_one_wait_settles_the_entry_in_place() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::StillWaits { until: None, left_ms: None, peer: Some("running".into()) });
        assert_eq!(last_ask(&entries, ASKER).0, PeerAskState::Waiting, "still waiting between the calls");
        entries.came_back(back_waited("q1", &peer, true, "8443", false, false, true, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("8443".into()), Some(40), false), "answered in place, closed");
        assert_eq!(last_ask(&entries, PEER), (PeerAskState::Answered, Some("8443".into()), Some(40), false));
        assert_eq!(count_of(&entries, ASKER, PeerAskState::TimedOut), 0, "never timed out");
        assert_eq!(count_of(&entries, ASKER, PeerAskState::Answered), 1, "answered once");
        assert!(answers_said(&entries).is_empty(), "no answer of its own");
        assert_eq!(entries.open(), 0, "let go");
    }

    /// A wait given up shows timed out already: an answer after it, though
    /// the record says it still waited, arrives late as before.
    #[tokio::test]
    async fn an_answer_the_record_waited_on_after_the_wait_was_given_up_still_arrives_late() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.wait_over("q1", &WaitOver::GivenUp);
        entries.came_back(back_waited("q1", &peer, true, "8443", false, false, true, 40)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "8443".to_owned())]);
        let (state, answer, _, open) = last_ask(&entries, ASKER);
        assert_eq!((state, answer, open), (PeerAskState::TimedOut, None, false), "stays timed out");
        assert_eq!(count_of(&entries, ASKER, PeerAskState::Answered), 0);
    }

    /// One that wakes the asker (`queued`) is waited on in no turn: its wait
    /// stops and it arrives woke, whatever `waited` says.
    #[tokio::test]
    async fn an_answer_that_wakes_the_asker_never_settles_in_place_though_waited() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        entries.came_back(back_waited("q1", &peer, true, "8443", true, false, true, 40)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Woke, "8443".to_owned())]);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(40), false));
    }

    /// After a restart nothing is held of the question: an answer the
    /// record still waited on, taken by no call (the node has not sent it
    /// again yet), is no answer of its own. It is kept as how the wait
    /// ended, and the asker's entry settles answered by it when it is
    /// looked for: one still waiting, and one the hub before had timed out
    /// while the record waited on, so the answer is never lost.
    #[tokio::test]
    async fn an_answer_the_record_waited_on_before_its_orphan_is_looked_for_settles_it_in_place() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        entries.came_back(back_waited("q1", &peer, true, "8443", false, false, true, 40)).await;
        assert!(answers_said(&entries).is_empty(), "no answer of its own");
        assert!(said(&entries).is_empty(), "nothing is said until it is looked for");
        assert_eq!(entries.open(), 0);
        let leg = entries.inner().resolved_out.get("q1").cloned().expect("kept");
        assert_eq!((leg.state, leg.answer.as_deref(), leg.answered_at), (PeerAskState::Answered, Some("8443"), Some(40)));
        for state in [PeerAskState::Waiting, PeerAskState::TimedOut] {
            for still_waits in [true, false] {
                let entry = left("q1", PeerDirection::Outgoing, true, state);
                assert_eq!(closed(outgoing_settled(&entry, still_waits, Some(&leg), None, 90)), (PeerAskState::Answered, Some("8443".into()), Some(40)), "{state:?}");
            }
        }
        // The call the node sends again is told the same: nothing more.
        entries.wait_over("q1", &answered("8443"));
        assert!(said(&entries).is_empty());
        assert_eq!(entries.inner().resolved_out.get("q1").map(|leg| leg.state), Some(PeerAskState::Answered));
    }

    /// This hub saw the wait stop before the answer came (its call given
    /// up, or the record's time out): the answer is late, and the wait
    /// stays timed out for its orphan.
    #[tokio::test]
    async fn an_answer_after_an_orphans_wait_stopped_here_still_arrives_late() {
        let peer = thread(PEER).to_string();
        for by_record in [false, true] {
            let entries = PeerEntries::default();
            match by_record {
                true => entries.waited(&thread(ASKER), "q1", 30),
                false => entries.wait_over("q1", &WaitOver::GivenUp),
            }
            assert_eq!(entries.inner().resolved_out.get("q1").map(|leg| leg.state), Some(PeerAskState::TimedOut));
            entries.came_back(back_waited("q1", &peer, true, "8443", false, false, true, 40)).await;
            assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "8443".to_owned())], "by_record: {by_record}");
            let leg = entries.inner().resolved_out.get("q1").cloned().expect("kept");
            assert_eq!((leg.state, leg.answer.as_deref()), (PeerAskState::TimedOut, None), "stays timed out");
            assert_eq!(closed(outgoing_settled(&left("q1", PeerDirection::Outgoing, true, PeerAskState::Waiting), true, Some(&leg), None, 90)).0, PeerAskState::TimedOut);
        }
    }

    /// The asker's entry was looked for and closed as no longer waited for,
    /// and its turn did not ask again: the answer is late.
    #[tokio::test]
    async fn an_answer_to_an_orphan_closed_already_arrives_late() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        entries.inner().close_out("q1", AdoptedOut { asker: thread(ASKER), entry: left("q1", PeerDirection::Outgoing, true, PeerAskState::TimedOut) });
        entries.came_back(back_waited("q1", &peer, true, "8443", false, false, true, 40)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "8443".to_owned())]);
        assert_eq!(count_of(&entries, ASKER, PeerAskState::Answered), 0);
    }

    /// The asker's entry never reached its transcript before the hub that
    /// said it was gone: an answer the record waited on is late, not lost.
    /// One that came before the asker's node was looked over is said once it
    /// was and no entry shows it; one after, at once. Where an entry is found,
    /// it alone shows the answer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_answer_whose_orphan_is_not_found_arrives_late() {
        let dir = std::env::temp_dir().join(format!("pill-hub-peer-unplaced-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let config = crate::Config::at(&dir);
        crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let (node, other) = (NodeId::parse("nod_01JD0000000000000000000051").unwrap(), NodeId::parse("nod_01JD0000000000000000000052").unwrap());
        let peer = thread(PEER).to_string();
        // The asker's transcript, on its node, with one entry left waiting.
        let piece = pill_proto::wire::EntryFrame {
            thread: thread(ASKER),
            seq: 1,
            at: 10,
            block: 70,
            open: true,
            entry: Some(left("found", PeerDirection::Outgoing, true, PeerAskState::Waiting)),
            detail: None,
            turn: None,
            ask: None,
            retract: false,
        };
        assert_eq!(hub.transcripts.take(&node, &piece), crate::transcripts::Taken::Next);
        hub.transcripts.write(&node, piece).await;
        hub.transcripts.flush().await;
        assert!(hub.transcripts.view(&thread(ASKER)).is_some_and(|view| view.held_by(&node)));
        assert_eq!(hub.transcripts.peers_of(&thread(ASKER)).unwrap().len(), 1, "the entry left is written");
        let entries = PeerEntries::default();
        entries.wire(hub.nodes.clone(), hub.record.clone(), hub.transcripts.clone(), clock);

        for q in ["found", "unwritten"] {
            entries.came_back(back_waited(q, &peer, true, q, false, false, true, 40)).await;
        }
        entries.settle_orphans(&other).await;
        assert!(answers_said(&entries).is_empty(), "its own node is not looked over yet");

        assert_eq!(entries.settle_orphans(&node).await, 1);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("found".into()), Some(40), false), "in place");
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "unwritten".to_owned())]);
        assert!(entries.inner().unplaced.is_empty());

        entries.came_back(back_waited("after", &peer, true, "after", false, false, true, 50)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Late, "unwritten".to_owned()), (PeerArrival::Late, "after".to_owned())]);
        assert!(entries.inner().unplaced.is_empty());
        hub.stop().await;
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An answer kept for an entry not looked for yet goes with what was
    /// kept of its question, and with its asker.
    #[tokio::test]
    async fn an_answer_kept_for_its_orphan_is_let_go_with_its_question_or_asker() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        entries.came_back(back_waited("q0", &peer, true, "8443", false, false, true, 40)).await;
        assert!(entries.inner().unplaced.contains_key("q0"));
        for n in 1..=RESOLVED_MOST {
            entries.inner().resolve_out(&format!("q{n}"), Leg::new(PeerAskState::TimedOut));
        }
        assert!(entries.inner().unplaced.is_empty(), "no more kept than the waits that ended");
        entries.came_back(back_waited("last", &peer, true, "8443", false, false, true, 40)).await;
        assert!(entries.inner().unplaced.contains_key("last"));
        entries.thread_removed(&thread(ASKER));
        assert!(entries.inner().unplaced.is_empty());
    }

    /// Before its orphan is looked for, an answer the record no longer
    /// waited on arrives late, and one that wakes the asker arrives woke.
    #[tokio::test]
    async fn an_answer_not_waited_on_or_waking_after_a_restart_shows_on_its_own() {
        let peer = thread(PEER).to_string();
        for (queued, waited, arrival) in [(false, false, PeerArrival::Late), (true, false, PeerArrival::Woke), (true, true, PeerArrival::Woke)] {
            let entries = PeerEntries::default();
            entries.came_back(back_waited("q1", &peer, true, "8443", queued, false, waited, 40)).await;
            assert_eq!(answers_said(&entries), vec![(arrival, "8443".to_owned())], "queued: {queued}, waited: {waited}");
            assert_eq!(entries.inner().resolved_out.get("q1").map(|leg| leg.state), Some(PeerAskState::TimedOut));
        }
    }

    #[tokio::test]
    async fn an_answer_that_wakes_the_asker_arrives_woke_and_a_wait_still_shown_stops_first() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        // No call takes it, and the asking turn is over: it wakes the asker.
        entries.came_back(back("q1", &peer, true, "8443", true, false, 40)).await;
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Woke, "8443".to_owned())]);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(40), false));
    }

    #[tokio::test]
    async fn woke_only_where_the_thread_asked_is_woken_to_answer() {
        let entries = PeerEntries::default();
        asked(&entries, "q1", false, true, false).await;
        let woke = said(&entries).into_iter().find_map(|(_, _, _, entry)| match entry {
            EntryBody::PeerAsk { woke, .. } => Some(woke),
            _ => None,
        });
        assert_eq!(woke, Some(false), "queued for a thread that may not answer: not woken");
        assert_eq!(said(&entries).len(), 1, "and it is never told");
        let entries = PeerEntries::default();
        asked(&entries, "q1", false, true, true).await;
        assert!(said(&entries).iter().all(|(_, _, _, entry)| matches!(entry, EntryBody::PeerAsk { woke: true, .. })));
    }

    #[tokio::test]
    async fn an_asker_archived_or_removed_settles_both_ends_and_lets_the_question_go() {
        let entries = PeerEntries::default();
        asked(&entries, "q1", true, false, true).await;
        asked(&entries, "q2", false, false, true).await;
        entries.answered_by(&thread(PEER), "q2", "done already");
        entries.asker_gone(&thread(ASKER), 70);
        assert_eq!(entries.open(), 0, "nothing of it is held");
        let peer_entries: Vec<_> = said(&entries)
            .into_iter()
            .filter(|(of, _, _, _)| of == &thread(PEER))
            .map(|(_, key, open, entry)| match entry {
                EntryBody::PeerAsk { state, answered_at, answer, .. } => (key, open, state, answered_at, answer),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            peer_entries.last(),
            Some(&("peer_ask:q1".to_owned(), false, PeerAskState::TimedOut, Some(70), None)),
            "the peer's waiting card closes as no longer waited for, never as its own session ending"
        );
        assert_eq!(peer_entries.iter().filter(|(key, ..)| key == "peer_ask:q2").count(), 2, "one answered already is not said again");
        let asker_last = |q: &str| {
            said(&entries).into_iter().rev().find_map(|(of, key, open, entry)| match entry {
                EntryBody::PeerAsk { state, answered_at, .. } if of == thread(ASKER) && key == ask_key(q) => Some((state, answered_at, open)),
                _ => None,
            })
        };
        assert_eq!(asker_last("q1"), Some((PeerAskState::TimedOut, Some(70), false)), "its own wait stops, closed");
        assert_eq!(asker_last("q2"), Some((PeerAskState::Sent, None, false)), "one sent stays sent, closed");
        // What comes after for a question let go changes nothing.
        let before = said(&entries).len();
        entries.answered_by(&thread(PEER), "q1", "too late");
        entries.wait_over("q1", &answered("too late"));
        assert_eq!(said(&entries).len(), before);
    }

    // ------------------------------------------- after a hub restart (P2-3)

    /// A question's entry as a hub before this one left it on a transcript.
    fn left(id: &str, direction: PeerDirection, blocking: bool, state: PeerAskState) -> EntryBody {
        // The other thread: the one asked, or the one asking.
        let peer = match direction {
            PeerDirection::Outgoing => PEER,
            PeerDirection::Incoming => ASKER,
        };
        EntryBody::PeerAsk {
            ask_id: id.into(),
            direction,
            peer_thread: thread(peer),
            peer_label: "Peer".into(),
            peer_role: None,
            question: "Which port?".into(),
            blocking,
            asked_at: Some(10),
            wait_ms: blocking.then_some(60_000),
            woke: false,
            state,
            answer: None,
            answered_at: (state == PeerAskState::TimedOut).then_some(30),
        }
    }

    /// The state, answer and stamp an entry says.
    fn stands(entry: &EntryBody) -> (PeerAskState, Option<String>, Option<Millis>) {
        match entry {
            EntryBody::PeerAsk { state, answer, answered_at, .. } => (*state, answer.clone(), *answered_at),
            other => panic!("not a question: {other:?}"),
        }
    }

    fn closed(orphan: Option<Orphan>) -> (PeerAskState, Option<String>, Option<Millis>) {
        match orphan {
            Some(Orphan::Close(entry)) => stands(&entry),
            other => panic!("not closed: {other:?}"),
        }
    }

    #[test]
    fn the_askers_orphan_stops_waiting_and_closes() {
        use PeerAskState::*;
        let out = PeerDirection::Outgoing;
        // A blocking wait did not outlive the hub that held it: no longer
        // waited for, since now. Whatever the record says of the asker.
        for (alive, pending) in [(true, true), (false, false)] {
            assert_eq!(closed(orphan_settled(&left("q1", out, true, Waiting), alive, pending, None, 90)), (TimedOut, None, Some(90)));
        }
        // Sent without waiting: it stays sent.
        assert_eq!(closed(orphan_settled(&left("q1", out, false, Waiting), true, true, None, 90)), (Sent, None, None));
        assert_eq!(closed(orphan_settled(&left("q1", out, false, Sent), true, true, None, 90)), (Sent, None, None));
        // No longer waited for already: as it stood, its stamp kept.
        assert_eq!(closed(orphan_settled(&left("q1", out, true, TimedOut), true, true, None, 90)), (TimedOut, None, Some(30)));
        // Only the asked thread's entry reads what came of it here.
        let answered = Resolved { answered: true, text: "8443".into(), at: 50 };
        assert_eq!(closed(orphan_settled(&left("q1", out, false, Sent), true, false, Some(&answered), 90)), (Sent, None, None));
        // Anything but a question is no orphan.
        assert_eq!(orphan_settled(&EntryBody::Note { text: "n".into(), divider: None }, true, true, None, 90), None);
    }

    #[test]
    fn the_asked_threads_orphan_settles_as_the_record_says_or_is_taken_up() {
        use PeerAskState::*;
        let inc = PeerDirection::Incoming;
        let waiting = left("q1", inc, true, Waiting);
        // Its question still out and its asker there: kept waiting, taken up.
        assert_eq!(orphan_settled(&waiting, true, true, None, 90), Some(Orphan::Adopt));
        // Its asker archived or removed: no longer waited for, never its own
        // session ending (as `asker_gone` says it).
        assert_eq!(closed(orphan_settled(&waiting, false, true, None, 90)), (TimedOut, None, Some(90)));
        assert_eq!(closed(orphan_settled(&waiting, false, false, None, 90)), (TimedOut, None, Some(90)));
        // Answered or given back where this hub saw it: so, at its time.
        let answered = Resolved { answered: true, text: "8443".into(), at: 50 };
        assert_eq!(closed(orphan_settled(&waiting, true, false, Some(&answered), 90)), (Answered, Some("8443".into()), Some(50)));
        assert_eq!(closed(orphan_settled(&waiting, false, false, Some(&answered), 90)), (Answered, Some("8443".into()), Some(50)), "a real answer wins");
        let back = Resolved { answered: false, text: "its turn ended".into(), at: 60 };
        assert_eq!(closed(orphan_settled(&waiting, true, false, Some(&back), 90)), (Ended, Some("its turn ended".into()), Some(60)));
        // No longer out, and nothing seen of it: ended, now.
        assert_eq!(closed(orphan_settled(&waiting, true, false, None, 90)), (Ended, None, Some(90)));
        // Not waiting (left open all the same): closed as it stood.
        assert_eq!(closed(orphan_settled(&left("q1", inc, true, TimedOut), true, true, None, 90)), (TimedOut, None, Some(30)));
    }

    #[tokio::test]
    async fn only_what_a_hub_before_this_one_left_is_an_orphan() {
        let entries = PeerEntries::default();
        asked(&entries, "ours", true, false, true).await;
        let peer = thread(PEER).to_string();
        // Settled and let go by this run: its transcript may lag, but it is
        // this run's, never an orphan.
        entries.came_back(back("ours", &peer, true, "8443", false, true, 20)).await;
        assert_eq!(entries.open(), 0);
        asked(&entries, "held", true, false, true).await;
        let inner = entries.inner();
        for id in ["ours", "held"] {
            for direction in [PeerDirection::Outgoing, PeerDirection::Incoming] {
                assert!(!inner.orphan(&left(id, direction, true, PeerAskState::Waiting)), "{id} {direction:?}");
            }
        }
        assert!(inner.orphan(&left("before", PeerDirection::Outgoing, true, PeerAskState::Waiting)));
        assert!(inner.orphan(&left("before", PeerDirection::Incoming, true, PeerAskState::Waiting)));
        assert!(!inner.orphan(&EntryBody::Note { text: "n".into(), divider: None }));
        drop(inner);
        // Taken up: the asked thread's entry is no orphan again; the
        // asker's of the same question still is.
        entries.inner().adopted.insert("before".into(), Adopted { asked: thread(PEER), asker: thread(ASKER), entry: left("before", PeerDirection::Incoming, true, PeerAskState::Waiting) });
        let inner = entries.inner();
        assert!(!inner.orphan(&left("before", PeerDirection::Incoming, true, PeerAskState::Waiting)));
        assert!(inner.orphan(&left("before", PeerDirection::Outgoing, true, PeerAskState::Waiting)));
    }

    fn adopt(entries: &PeerEntries, id: &str) {
        entries.inner().adopted.insert(id.into(), Adopted { asked: thread(PEER), asker: thread(ASKER), entry: left(id, PeerDirection::Incoming, true, PeerAskState::Waiting) });
    }

    #[tokio::test]
    async fn an_asked_threads_entry_taken_up_settles_in_place_once() {
        let peer = thread(PEER).to_string();
        // Answered by the thread asked.
        let entries = PeerEntries::default();
        adopt(&entries, "q1");
        entries.answered_by(&thread(3), "q1", "not mine");
        assert!(said(&entries).is_empty(), "only the thread asked answers it");
        entries.answered_by(&thread(PEER), "q1", "8443");
        let (state, answer, at, open) = last_ask(&entries, PEER);
        assert_eq!((state, answer.as_deref(), open), (PeerAskState::Answered, Some("8443"), false));
        assert!(at.is_some());
        assert_eq!(said(&entries)[0].1, "peer_ask:q1", "under its own key");
        assert!(entries.inner().adopted.is_empty(), "let go");
        entries.answered_by(&thread(PEER), "q1", "again");
        entries.came_back(back("q1", &peer, true, "8443", false, false, 40)).await;
        assert_eq!(count_of(&entries, PEER, PeerAskState::Answered), 1, "said once");
        // Given back to the asker: ended on the asked thread, with why.
        let entries = PeerEntries::default();
        adopt(&entries, "q2");
        entries.came_back(back("q2", &peer, false, &format!("No answer from {peer}: its turn ended"), false, false, 40)).await;
        assert_eq!(last_ask(&entries, PEER), (PeerAskState::Ended, Some("its turn ended".into()), Some(40), false));
        assert!(answers_said(&entries).is_empty());
        // Its asker archived: no longer waited for.
        let entries = PeerEntries::default();
        adopt(&entries, "q3");
        entries.asker_gone(&thread(ASKER), 70);
        assert_eq!(last_ask(&entries, PEER), (PeerAskState::TimedOut, None, Some(70), false));
        assert!(entries.inner().adopted.is_empty());
        // The thread asked removed: nothing kept to say into it.
        let entries = PeerEntries::default();
        adopt(&entries, "q4");
        entries.thread_removed(&thread(PEER));
        assert!(entries.inner().adopted.is_empty());
    }

    #[tokio::test]
    async fn what_came_of_a_question_not_held_is_kept_for_its_orphan() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        entries.answered_by(&thread(PEER), "q1", "8443");
        entries.came_back(back("q2", &peer, false, &format!("No answer from {peer}: it was archived"), false, false, 40)).await;
        assert!(said(&entries).is_empty(), "nothing is said for a question not held");
        let inner = entries.inner();
        let answered = inner.resolved.get("q1").cloned().expect("kept");
        assert!(answered.answered && answered.text == "8443");
        assert_eq!(inner.resolved.get("q2"), Some(&Resolved { answered: false, text: "it was archived".into(), at: 40 }));
        drop(inner);
        assert_eq!(closed(orphan_settled(&left("q1", PeerDirection::Incoming, true, PeerAskState::Waiting), true, false, Some(&answered), 90)).0, PeerAskState::Answered);
        // Kept at most RESOLVED_MOST, the oldest let go first.
        let mut inner = Inner::default();
        for n in 0..=RESOLVED_MOST {
            inner.resolve(&format!("r{n}"), Resolved { answered: true, text: "a".into(), at: 1 });
        }
        assert_eq!(inner.resolved.len(), RESOLVED_MOST);
        assert!(!inner.resolved.contains_key("r0") && inner.resolved.contains_key(&format!("r{RESOLVED_MOST}")));
        // And what this run began, at most OURS_MOST.
        for n in 0..=OURS_MOST {
            inner.began(&format!("o{n}"));
        }
        inner.began("o5");
        assert_eq!((inner.ours.len(), inner.ours_order.len()), (OURS_MOST, OURS_MOST));
        assert!(!inner.ours.contains("o0") && inner.ours.contains("o5"));
    }

    // ------------------- the asker's wait, sent again after a restart (P2-1)

    #[test]
    fn the_askers_blocking_orphan_is_taken_up_while_the_record_waits_else_closes_as_its_wait_ended() {
        use PeerAskState::*;
        let waiting = left("q1", PeerDirection::Outgoing, true, Waiting);
        // The record's turn runs and still waits on it: taken up.
        assert_eq!(outgoing_settled(&waiting, true, None, None, 90), Some(Orphan::Adopt));
        // Its wait ended on this hub before it was looked for: as it ended,
        // even where the record still waits (the call ends after).
        let mut answered = Leg::new(Waiting);
        answered.settle(Answered, "8443", 50);
        assert_eq!(closed(outgoing_settled(&waiting, true, Some(&answered), None, 90)), (Answered, Some("8443".into()), Some(50)));
        assert_eq!(closed(outgoing_settled(&waiting, false, Some(&answered), None, 90)), (Answered, Some("8443".into()), Some(50)));
        // No longer waited on: since its asker stopped, where this hub saw
        // it, else now.
        assert_eq!(closed(outgoing_settled(&waiting, false, None, Some(70), 90)), (TimedOut, None, Some(70)));
        assert_eq!(closed(outgoing_settled(&waiting, false, None, None, 90)), (TimedOut, None, Some(90)));
        // Anything else as before: one sent without waiting stays sent; the
        // asked side's is never read here.
        assert_eq!(closed(outgoing_settled(&left("q1", PeerDirection::Outgoing, false, Waiting), true, None, None, 90)), (Sent, None, None));
        assert_eq!(closed(outgoing_settled(&left("q1", PeerDirection::Outgoing, true, TimedOut), true, None, None, 90)), (TimedOut, None, Some(30)));
    }

    fn adopt_out(entries: &PeerEntries, id: &str) {
        entries.inner().adopted_out.insert(id.into(), AdoptedOut { asker: thread(ASKER), entry: left(id, PeerDirection::Outgoing, true, PeerAskState::Waiting) });
    }

    #[tokio::test]
    async fn the_askers_entry_taken_up_settles_in_place_once_as_its_wait_ends() {
        let peer = thread(PEER).to_string();
        let still = WaitOver::StillWaits { until: None, left_ms: None, peer: Some("running".into()) };
        // The call the node sent again held its most, and the record still
        // waits on it (a wait longer than one call): nothing is said, and it
        // stays taken up.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q0");
        entries.wait_over("q0", &still);
        assert!(said(&entries).is_empty(), "still waiting");
        assert!(entries.inner().adopted_out.contains_key("q0"), "still taken up");
        assert!(entries.inner().resolved_out.is_empty());
        // Answered between two calls of that wait (the record waited, no call
        // took it): in place, closed, as an open one is, with no answer of
        // its own.
        entries.came_back(back_waited("q0", &peer, true, "8443", false, false, true, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("8443".into()), Some(40), false));
        assert!(answers_said(&entries).is_empty(), "the turn waiting on it has it");
        assert!(entries.inner().adopted_out.is_empty(), "let go");
        // One that woke the asker is waited on in no turn: the wait is over,
        // and the answer shows on its own.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q0");
        entries.came_back(back_waited("q0", &peer, true, "late", true, false, true, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(40), false));
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Woke, "late".to_owned())]);
        // Taken by the call the node sent again: answered in place, closed,
        // and no answer of its own.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q1");
        entries.came_back(back("q1", &peer, true, "8443", false, true, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("8443".into()), Some(40), false));
        assert_eq!(said(&entries).iter().filter(|(_, key, _, _)| key == "peer_ask:q1").count(), 1, "under its own key, once");
        assert!(answers_said(&entries).is_empty(), "the call took it");
        assert!(entries.inner().adopted_out.is_empty(), "let go");
        // The call's own end after it moves nothing.
        entries.wait_over("q1", &answered("8443"));
        assert_eq!(count_of(&entries, ASKER, PeerAskState::Answered), 1);
        // The call tells it first.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q2");
        entries.wait_over("q2", &answered("80"));
        assert_eq!(last_ask(&entries, ASKER).0, PeerAskState::Answered);
        // Given back: ended, with why.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q3");
        entries.came_back(back("q3", &peer, false, &format!("No answer from {peer}: its turn ended"), false, true, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Ended, Some("its turn ended".into()), Some(40), false));
        // An answer no call took: the wait is over, and the answer shows on
        // its own.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q4");
        entries.came_back(back("q4", &peer, true, "late", true, false, 40)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(40), false));
        assert_eq!(answers_said(&entries), vec![(PeerArrival::Woke, "late".to_owned())]);
        // The record's time ran out, another asker's tick moves nothing.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q5");
        entries.waited(&thread(3), "q5", 60);
        assert!(said(&entries).is_empty());
        entries.waited(&thread(ASKER), "q5", 60);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(60), false));
        // Its asker stopped, or went: no longer waited for.
        for gone in [false, true] {
            let entries = PeerEntries::default();
            adopt_out(&entries, "q6");
            match gone {
                false => entries.asker_stopped(&thread(ASKER), 70),
                true => entries.asker_gone(&thread(ASKER), 70),
            }
            assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(70), false));
            assert!(entries.inner().adopted_out.is_empty());
        }
        // Its asker removed: nothing kept to say into it.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q7");
        entries.thread_removed(&thread(ASKER));
        assert!(entries.inner().adopted_out.is_empty());
        assert!(said(&entries).is_empty());
    }

    #[tokio::test]
    async fn a_wait_that_ends_before_it_is_looked_for_is_kept_for_its_orphan() {
        let peer = thread(PEER).to_string();
        let entries = PeerEntries::default();
        // The call sent again ends answered before the scan; a stop after it
        // never undoes it.
        entries.wait_over("q1", &answered("8443"));
        entries.came_back(back("q1", &peer, true, "8443", false, true, 40)).await;
        entries.asker_stopped(&thread(ASKER), 80);
        assert!(said(&entries).is_empty(), "nothing is said for a question not held");
        let inner = entries.inner();
        let leg = inner.resolved_out.get("q1").cloned().expect("kept");
        assert_eq!((leg.state, leg.answer.as_deref()), (PeerAskState::Answered, Some("8443")));
        assert_eq!(inner.stopped.get(&thread(ASKER)), Some(&80));
        drop(inner);
        let waiting = left("q1", PeerDirection::Outgoing, true, PeerAskState::Waiting);
        assert_eq!(closed(outgoing_settled(&waiting, false, Some(&leg), Some(80), 90)).0, PeerAskState::Answered);
        // One that only stopped closes as no longer waited for, at its time.
        let entries = PeerEntries::default();
        entries.waited(&thread(ASKER), "q2", 60);
        let leg = entries.inner().resolved_out.get("q2").cloned().expect("kept");
        assert_eq!((leg.state, leg.answered_at), (PeerAskState::TimedOut, Some(60)));
        // A call that held its most while the record still waits keeps
        // nothing: the entry is taken up when it is looked for.
        let entries = PeerEntries::default();
        entries.wait_over("q3", &WaitOver::StillWaits { until: Some(60_010), left_ms: Some(30_000), peer: None });
        assert!(said(&entries).is_empty());
        assert!(!entries.inner().resolved_out.contains_key("q3"), "no wait kept as ended");
        // Kept at most RESOLVED_MOST each, the oldest let go first.
        let mut inner = Inner::default();
        for n in 0..=RESOLVED_MOST {
            inner.resolve_out(&format!("r{n}"), Leg::new(PeerAskState::TimedOut));
            inner.stop_asker(&format!("thr_01JD0000000000{n:012}").parse().unwrap(), 1);
        }
        assert_eq!((inner.resolved_out.len(), inner.stopped.len()), (RESOLVED_MOST, RESOLVED_MOST));
        assert!(!inner.resolved_out.contains_key("r0"));
    }

    #[tokio::test]
    async fn the_askers_entry_a_hub_before_left_waits_again_when_its_turn_asks_again() {
        let peer = thread(PEER).to_string();
        // Taken up: it waits on, for as long again, counted from when it was
        // asked (at 10). Another asker's moves nothing.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q1");
        entries.waits_again_at(&thread(3), "q1", Some(60_000), 1_010);
        assert!(said(&entries).is_empty());
        entries.waits_again_at(&thread(ASKER), "q1", Some(60_000), 1_010);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true));
        assert_eq!(last_wait_ms(&entries), Some(61_000), "the whole wait");
        assert!(entries.inner().adopted_out.contains_key("q1"));

        // Timed out by the record, its call's own end after it, then asked
        // again: taken up again, the wait kept as ended let go, and the
        // answer settles it in place.
        let entries = PeerEntries::default();
        adopt_out(&entries, "q2");
        entries.waited(&thread(ASKER), "q2", 60);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::TimedOut, None, Some(60), false));
        entries.wait_over("q2", &WaitOver::TimedOut);
        assert!(entries.inner().resolved_out.contains_key("q2"), "the call's end, kept");
        entries.waits_again_at(&thread(ASKER), "q2", None, 100);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true));
        assert_eq!(last_wait_ms(&entries), None, "no end of its own");
        assert!(!entries.inner().resolved_out.contains_key("q2"));
        assert!(entries.inner().adopted_out.contains_key("q2"));
        entries.came_back(back("q2", &peer, true, "8443", false, true, 120)).await;
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Answered, Some("8443".into()), Some(120), false));
        assert!(answers_said(&entries).is_empty());
        // Answered, it stays as it is.
        let n = said(&entries).len();
        entries.waits_again_at(&thread(ASKER), "q2", Some(1_000), 130);
        assert_eq!(said(&entries).len(), n);

        // Not looked for yet: a wait kept as no longer waited for holds no
        // more (it is taken up when it is); one answered still does.
        let entries = PeerEntries::default();
        entries.waited(&thread(ASKER), "q3", 60);
        entries.waits_again_at(&thread(ASKER), "q3", None, 70);
        assert!(!entries.inner().resolved_out.contains_key("q3"));
        entries.wait_over("q4", &answered("80"));
        entries.waits_again_at(&thread(ASKER), "q4", None, 70);
        assert_eq!(entries.inner().resolved_out.get("q4").map(|leg| leg.state), Some(PeerAskState::Answered));
        assert!(said(&entries).is_empty(), "nothing is said for a question not held");

        // Closed when it was looked for, as no longer waited for: taken up
        // again by its own asker alone; one sent without waiting never is.
        let entries = PeerEntries::default();
        entries.inner().close_out("q5", AdoptedOut { asker: thread(ASKER), entry: left("q5", PeerDirection::Outgoing, true, PeerAskState::TimedOut) });
        entries.inner().close_out("q6", AdoptedOut { asker: thread(ASKER), entry: left("q6", PeerDirection::Outgoing, false, PeerAskState::Sent) });
        entries.waits_again_at(&thread(3), "q5", None, 70);
        entries.waits_again_at(&thread(ASKER), "q6", None, 70);
        assert!(said(&entries).is_empty());
        entries.waits_again_at(&thread(ASKER), "q5", Some(5_000), 70);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true));
        assert_eq!(last_wait_ms(&entries), Some(5_060));
        // Its asker removed: nothing kept for it.
        entries.thread_removed(&thread(ASKER));
        let inner = entries.inner();
        assert!(inner.adopted_out.is_empty() && inner.closed_out.is_empty() && inner.closed_out_order.is_empty());
    }

    #[tokio::test]
    async fn only_an_askers_entry_that_can_be_asked_again_is_kept_closed() {
        let entry = |id: &str, blocking: bool, state: PeerAskState| AdoptedOut { asker: thread(ASKER), entry: left(id, PeerDirection::Outgoing, blocking, state) };
        // Answered, ended or sent: never taken up again, so never kept.
        let entries = PeerEntries::default();
        {
            let mut inner = entries.inner();
            inner.close_out("a", entry("a", true, PeerAskState::Answered));
            inner.close_out("e", entry("e", true, PeerAskState::Ended));
            inner.close_out("s", entry("s", false, PeerAskState::Sent));
            assert!(inner.closed_out.is_empty() && inner.closed_out_order.is_empty(), "no place held");
            // Waiting or timed out: kept.
            inner.close_out("w", entry("w", true, PeerAskState::Waiting));
            inner.close_out("t", entry("t", true, PeerAskState::TimedOut));
            assert_eq!(inner.closed_out_order.iter().map(String::as_str).collect::<Vec<_>>(), ["w", "t"]);
            // Closed again as answered: what was kept for it no longer holds.
            inner.close_out("w", entry("w", true, PeerAskState::Answered));
            assert!(!inner.closed_out.contains_key("w"));
            assert_eq!(inner.closed_out_order.iter().map(String::as_str).collect::<Vec<_>>(), ["t"]);
        }
        // Asked again: the timed-out one is taken up and waits; the
        // answered one stays as it is.
        entries.waits_again_at(&thread(ASKER), "w", None, 70);
        assert!(said(&entries).is_empty());
        entries.waits_again_at(&thread(ASKER), "t", Some(5_000), 70);
        assert_eq!(last_ask(&entries, ASKER), (PeerAskState::Waiting, None, None, true));
        assert!(entries.inner().adopted_out.contains_key("t") && entries.inner().closed_out.is_empty());

        // Resolved ones closed past RESOLVED_MOST never let go of one that
        // can still be asked again.
        let mut inner = Inner::default();
        inner.close_out("keep", entry("keep", true, PeerAskState::TimedOut));
        for n in 0..=RESOLVED_MOST {
            let id = format!("r{n}");
            let state = [PeerAskState::Answered, PeerAskState::Ended, PeerAskState::Sent][n % 3];
            inner.close_out(&id, entry(&id, state != PeerAskState::Sent, state));
        }
        assert_eq!((inner.closed_out.len(), inner.closed_out_order.len()), (1, 1));
        assert!(inner.closed_out.contains_key("keep"));
        // Only ones that can be asked again count toward RESOLVED_MOST.
        for n in 0..RESOLVED_MOST {
            let id = format!("w{n}");
            inner.close_out(&id, entry(&id, true, PeerAskState::Waiting));
        }
        assert_eq!(inner.closed_out.len(), RESOLVED_MOST);
        assert!(!inner.closed_out.contains_key("keep"), "the oldest let go first");
    }

    #[test]
    fn the_askers_entry_taken_up_leaves_the_asked_side_to_be_looked_for_on_its_own() {
        let mut inner = Inner::default();
        inner.adopted_out.insert("q1".into(), AdoptedOut { asker: thread(ASKER), entry: left("q1", PeerDirection::Outgoing, true, PeerAskState::Waiting) });
        assert!(!inner.orphan(&left("q1", PeerDirection::Outgoing, true, PeerAskState::Waiting)));
        assert!(inner.orphan(&left("q1", PeerDirection::Incoming, true, PeerAskState::Waiting)), "the asked thread's is still its own");
    }

    #[tokio::test]
    async fn unwired_nothing_is_settled() {
        let entries = Arc::new(PeerEntries::default());
        let node = NodeId::parse("nod_01JD0000000000000000000051").unwrap();
        assert_eq!(entries.settle_orphans(&node).await, 0);
        entries.node_up(&node);
        assert!(entries.inner().scanned.is_empty(), "nothing to look over unwired");
    }

    #[test]
    fn what_is_kept_keeps_its_first_place_and_stops_at_the_cap() {
        let mut inner = Inner::default();
        let entry = |n: u64| EntryBody::Note { text: format!("{n}"), divider: None };
        let at = |n: usize| (thread(1), format!("peer_ask:q{n}"));
        assert!(inner.keep(at(0), true, entry(0)));
        assert!(inner.keep(at(1), true, entry(1)));
        // q0 changes while kept: it keeps its place ahead of q1.
        assert!(inner.keep(at(0), false, entry(2)));
        let kept = &inner.pending[&at(0)];
        assert_eq!((kept.n, kept.open, &kept.entry), (1, false, &entry(2)));
        assert_eq!(inner.pending[&at(1)].n, 2);
        for n in 2..PENDING_MOST {
            assert!(inner.keep(at(n), true, entry(0)));
        }
        assert_eq!(inner.pending.len(), PENDING_MOST);
        assert!(!inner.keep(at(PENDING_MOST), true, entry(0)), "no room: let go");
        assert_eq!(inner.pending.len(), PENDING_MOST);
        assert!(inner.keep(at(5), false, entry(9)), "one kept already still changes at the cap");
    }
}
