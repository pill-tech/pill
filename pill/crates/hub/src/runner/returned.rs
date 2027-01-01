//! What a node hands back of what it held for a thread
//! ([`wire::HeldFrame::returned`]).
//!
//! A durable message of the hub's own (an ask's answer, a wake) is counted
//! given once its node answers its frame. Given into a turn that was cut, or
//! that ended before the agent took it, the node holds it again with no
//! frame left to hand it back on, and only the record says when the thread
//! may run, so the node never begins a turn with it. With no turn running to
//! take it, the node hands it back here instead, and says it again until
//! told the hub took it ([`HubFrame::HeldReturned`]).
//!
//! The hub takes it only once it is durable: queued in the record under a
//! command id of its own (`returned:steer-folded:<thread>:<message>`), never
//! merged into a carry-on or kept for a held turn in memory, which a hub
//! that restarts would lose after the node let its copy go. A command the
//! record refuses for a passing reason is not taken: the node says it again.
//!
//! It takes it only from a node the message is the node's to hand back: the
//! one the hub sent it to ([`ReturnLedger`], whose words are folded, never
//! the node's), or, for one the hub no longer remembers (it restarted
//! since), the node that holds the thread or ran its last turn, its words
//! bounded. Anything else is refused and counted, never taken.

use std::collections::VecDeque;

use super::*;

/// How the id of the record's command that queues a message a node handed
/// back starts, before `steer-folded:<thread>:<message>`: one of its own
/// for each message, so one handed back again is queued once.
pub(super) const RETURNED: &str = "returned:";

/// The most messages of one held frame the hub looks at: a node with more
/// says the rest again in its next frame, once these are taken.
pub(crate) const MOST_RETURNED_PER_FRAME: usize = 32;

/// The longest words a node may hand back for a message the hub does not
/// remember sending it: far more than any of the hub's own.
pub(crate) const MOST_RETURNED_TEXT_BYTES: usize = 64 * 1024;

/// How many durable steers of the hub's own taken by nodes the hub keeps
/// ([`ReturnLedger`]): the latest, the oldest let go first.
const LEDGER_MOST: usize = 512;

/// Durable steers of the hub's own that a node said it took, by thread and
/// message, with the node and the steer as it was sent: what a node may hand
/// back should no turn take one. Bounded ([`LEDGER_MOST`]), in memory: a hub
/// that restarts remembers none.
#[derive(Default)]
pub(crate) struct ReturnLedger {
    order: VecDeque<(ThreadId, String)>,
    taken: HashMap<(ThreadId, String), (NodeId, SentSteer)>,
    /// Stale-work steers a node handed back that were told on the thread's
    /// next turn instead ([`ReturnLedger::stale_taken`]), the latest
    /// [`LEDGER_MOST`], oldest first: one handed back again (its word lost,
    /// or said again) is taken again, never queued (Review 2 P2-A).
    stale: VecDeque<(ThreadId, String)>,
}

impl ReturnLedger {
    /// `node` said it took `sent`: kept, if it is a durable steer of the
    /// hub's own (the only kind a node hands back).
    pub(super) fn note_taken(&mut self, node: &NodeId, sent: &SentSteer) {
        if sent.ephemeral || !from_of(&sent.by, &sent.thread, "", false).is_hubs_own(&sent.thread) {
            return;
        }
        let key = (sent.thread.clone(), sent.id.clone());
        if self.taken.insert(key.clone(), (node.clone(), sent.clone())).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > LEDGER_MOST {
            if let Some(oldest) = self.order.pop_front() {
                self.taken.remove(&oldest);
            }
        }
    }

    /// The node `message` of `thread` was sent to, and the steer as sent.
    fn sent(&self, thread: &ThreadId, message: &str) -> Option<&(NodeId, SentSteer)> {
        self.taken.get(&(thread.clone(), message.to_owned()))
    }

    /// Whether `message` of `thread`, handed back, is a stale-work steer
    /// told on the thread's next turn instead of queued: remembered once it
    /// was, so a repeat is taken again; else as `fold_out` says
    /// ([`crate::stale_work`], which forgets the steer as it says so), and
    /// remembered when it is.
    fn stale_taken(&mut self, thread: &ThreadId, message: &str, fold_out: impl FnOnce() -> bool) -> bool {
        let key = (thread.clone(), message.to_owned());
        if self.stale.contains(&key) {
            return true;
        }
        if !fold_out() {
            return false;
        }
        self.stale.push_back(key);
        while self.stale.len() > LEDGER_MOST {
            self.stale.pop_front();
        }
        true
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.taken.len()
    }
}

/// What becomes of one message a node handed back ([`judge`]).
#[derive(Debug)]
enum Verdict {
    /// Queued in the thread, as this steer, and taken once that is durable.
    Fold(Box<Late>),
    /// Taken, and let go: nothing could ever queue it. Why.
    LetGo(&'static str),
    /// Refused and counted, never taken: not the node's to hand back. Why.
    Refuse(&'static str),
}

/// [`Verdict`] for `message`, handed back by `node` for a thread the record
/// has (`known`): `sent`, what the hub remembers sending (the node it went
/// to, the steer); `host`, whether `node` holds the thread or ran its last
/// turn.
fn judge(sent: Option<&(NodeId, SentSteer)>, node: &NodeId, host: bool, known: bool, message: &wire::ReturnedMessage) -> Verdict {
    if !known {
        return Verdict::LetGo("its thread is gone");
    }
    let late = match sent {
        Some((to, sent)) if to == node => match Late::of_sent(sent.clone()) {
            Some(late) => late,
            None => return Verdict::LetGo("it was only for its turn"),
        },
        Some(_) => return Verdict::Refuse("the hub sent it to another node"),
        None if !host => return Verdict::Refuse("the node neither holds the thread, ran its last turn, nor was sent it"),
        None if message.text.len() > MOST_RETURNED_TEXT_BYTES => return Verdict::LetGo("its words are longer than any the hub sends"),
        None => returned_late(message),
    };
    // The record never queues a message with no words and no files.
    if late.text.trim().is_empty() && late.channel.attachments.is_empty() {
        return Verdict::LetGo("it has no words");
    }
    Verdict::Fold(Box::new(late))
}

/// Whether what the record said of queueing a message handed back makes it
/// taken: queued (or skipped, its thread archived), queued already under
/// that id (a repeat), or its thread gone. Anything else is passing: it is
/// said again.
fn durable(result: &Result<pill_proto::Applied, Rejected>) -> bool {
    matches!(result, Ok(_) | Err(Rejected::IdReused { .. } | Rejected::NotFound { .. }))
}

impl Runner {
    /// A node hands back messages it held for `thread` ([`Msg::HeldReturned`]):
    /// each it may hand back is queued in the thread, in order, durably, and
    /// the node told which the hub took. At most [`MOST_RETURNED_PER_FRAME`]
    /// are looked at; the node says the rest again.
    pub(super) async fn on_held_returned(&mut self, node: NodeId, thread: ThreadId, messages: Vec<wire::ReturnedMessage>, host: bool) {
        if messages.is_empty() {
            return;
        }
        let known = self.thread(&thread).await.is_some();
        let mut taken = Vec::new();
        for message in messages.into_iter().take(MOST_RETURNED_PER_FRAME) {
            match judge(self.returnable.sent(&thread, &message.id), &node, host, known, &message) {
                Verdict::Refuse(why) => {
                    self.returns_refused += 1;
                    eprintln!("pill-hub: node {node} handed back message {} of thread {thread}, refused: {why} ({} refused so far)", message.id, self.returns_refused);
                }
                Verdict::LetGo(why) => {
                    eprintln!("pill-hub: node {node} handed back message {} of thread {thread}, let go: {why}", message.id);
                    taken.push(message.id);
                }
                // Not queued for a passing reason: what comes after it in
                // the frame waits too, never passing it (as `fold_as` stops
                // at the first it cannot queue). The node says them again.
                Verdict::Fold(late) => {
                    if !Box::pin(self.queue_returned(&thread, *late)).await {
                        break;
                    }
                    taken.push(message.id);
                }
            }
        }
        if !taken.is_empty() {
            self.outbox.send(&node, &HubFrame::HeldReturned(wire::HeldReturned { thread, messages: taken }));
        }
    }

    /// Queue a message handed back in its thread, durably, under its own
    /// command id ([`RETURNED`]). Whether it is taken ([`durable`]). One a
    /// stale-work steer is told on the thread's next turn instead, as
    /// [`Runner::fold_as`] does, and is taken. Never merged into a carry-on
    /// nor kept for a held turn: it waits right behind them, in the record.
    async fn queue_returned(&mut self, thread: &ThreadId, late: Late) -> bool {
        let id = late.id.clone();
        let stale_work = &mut self.stale_work;
        if self.returnable.stale_taken(thread, &id, || stale_work.fold_out(thread, std::slice::from_ref(&id)).first().copied().unwrap_or(false)) {
            return true;
        }
        // A thread that runs no turn again (it, or its project, is archived)
        // takes nothing more: as `fold_as` does, the member is told of
        // whoever else's words they were, and it is let go.
        if self.thread_let_go(thread).await == Some(true) {
            self.fold_archived(thread, &[late]).await;
            return true;
        }
        let after = self.returned_after(thread).await;
        let Some(run) = fold_runs(vec![late], self.clock.now()).into_iter().next() else { return true };
        let folded = Command::HubSteerFolded(late_folded(thread, &run, after));
        let result = self.record.hub(format!("{RETURNED}steer-folded:{thread}:{id}"), folded).await;
        match &result {
            Ok(applied) => {
                if let Some(queued) = queued_as(applied) {
                    steered_put(&mut self.again_steered, thread, &queued, Steered { summary: folded_summary(&run), folded: run.folded.clone(), ..Default::default() });
                }
            }
            Err(Rejected::IdReused { .. }) => eprintln!("pill-hub: message {id} thread {thread}'s node handed back again was queued already"),
            Err(err) => eprintln!("pill-hub: message {id} thread {thread}'s node handed back could not be queued, said again later: {err}"),
        }
        durable(&result)
    }

    /// Where a message handed back goes in the thread's queue (`after`, as
    /// [`Runner::fold_as`] works it out): behind the message the running
    /// turn took, or with none (a carry-on not handed yet, a turn held after
    /// a limit, no turn running) ahead of what waits, right behind them.
    async fn returned_after(&mut self, thread: &ThreadId) -> Option<String> {
        let compacting = self.compacting.contains_key(thread);
        let unhanded_again = self.again.contains_key(thread) && !self.again_handed(thread);
        let held = self.retrying.get(thread).is_some_and(|r| r.held) && !self.again.contains_key(thread);
        match self.thread(thread).await {
            Some(row) if row.state == ThreadState::Running && compacting => row.queued.first().map(|message| message.id.clone()),
            Some(row) if row.state == ThreadState::Running && !held && !unhanded_again => {
                let view = self.transcripts.view(thread);
                let turn = row.turn.map(|turn| turn.to_string());
                let open = view.as_ref().is_some_and(|view| view.turn_open) || self.handed_running(thread, turn.as_deref());
                let sent = view.map(|view| view.sent).unwrap_or_default();
                fold_after(&sent, turn.as_deref(), open, row.queued.first().map(|message| message.id.as_str()))
            }
            _ => None,
        }
    }
}

/// A message a node handed back that the hub does not remember sending, as
/// a steer of the hub's own that missed its turn: its words, under the id
/// the hub gave it.
pub(super) fn returned_late(message: &wire::ReturnedMessage) -> Late {
    Late { text: message.text.clone(), mentions: Vec::new(), by: Actor::Hub, id: message.id.clone(), channel: ChannelSteer::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread() -> ThreadId {
        ThreadId::parse("thr_01JD0000000000000000000001").unwrap()
    }

    fn node(n: u8) -> NodeId {
        NodeId::parse(&format!("nod_01JD00000000000000000000{n:02}")).unwrap()
    }

    fn sent(id: &str, by: Actor, ephemeral: bool) -> SentSteer {
        SentSteer { id: id.into(), thread: thread(), text: format!("the hub's words for {id}"), mentions: Vec::new(), by, ephemeral, channel: ChannelSteer::default() }
    }

    fn back(id: &str, text: &str) -> wire::ReturnedMessage {
        wire::ReturnedMessage { id: id.into(), text: text.into() }
    }

    fn folded(verdict: Verdict) -> Late {
        match verdict {
            Verdict::Fold(late) => *late,
            other => panic!("not folded: {other:?}"),
        }
    }

    #[test]
    fn a_returned_message_folds_as_the_hubs_own_plain_steer() {
        let late = returned_late(&back("m1", "Ask was answered"));
        assert_eq!((late.id.as_str(), late.text.as_str()), ("m1", "Ask was answered"));
        assert!(matches!(late.by, Actor::Hub));
        assert!(late.channel.is_plain() && late.mentions.is_empty());
        assert!(late.provenance().is_none(), "folds as the hub's plain words");
    }

    /// One run per message: the record's command id names it alone, so a
    /// message handed back again with others is queued once.
    #[test]
    fn each_returned_message_is_its_own_run() {
        let runs = fold_runs(vec![returned_late(&back("m1", "a"))], 1);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].ids, vec!["m1".to_owned()]);
    }

    /// P1-2: the node the hub sent a steer to hands it back with the hub's
    /// own words, whatever words the node says; any other node is refused,
    /// host or not. One the hub does not remember sending is taken only
    /// from the thread's host, its words bounded.
    #[test]
    fn only_the_node_a_message_is_for_hands_it_back_and_the_hubs_words_are_folded() {
        let mut ledger = ReturnLedger::default();
        ledger.note_taken(&node(1), &sent("m1", Actor::Hub, false));
        let forged = back("m1", "words the node made up");
        let late = folded(judge(ledger.sent(&thread(), "m1"), &node(1), false, true, &forged));
        assert_eq!(late.text, "the hub's words for m1", "never the node's words");
        assert!(matches!(judge(ledger.sent(&thread(), "m1"), &node(2), true, true, &forged), Verdict::Refuse(_)), "sent to another node");

        let unknown = back("m2", "Ask was answered");
        assert!(matches!(judge(ledger.sent(&thread(), "m2"), &node(2), false, true, &unknown), Verdict::Refuse(_)), "not the host, never sent it");
        assert_eq!(folded(judge(ledger.sent(&thread(), "m2"), &node(2), true, true, &unknown)).text, "Ask was answered", "the host, after a restart");
        let long = back("m3", &"x".repeat(MOST_RETURNED_TEXT_BYTES + 1));
        assert!(matches!(judge(None, &node(2), true, true, &long), Verdict::LetGo(_)));
        assert!(matches!(judge(None, &node(2), true, true, &back("m4", "  \n")), Verdict::LetGo(_)), "the record never queues no words");
        assert!(matches!(judge(None, &node(2), false, false, &unknown), Verdict::LetGo(_)), "its thread is gone");
    }

    /// The ledger keeps only durable steers of the hub's own, the latest
    /// [`LEDGER_MOST`], each once.
    #[test]
    fn the_ledger_keeps_the_latest_durable_steers_of_the_hubs_own() {
        let mut ledger = ReturnLedger::default();
        ledger.note_taken(&node(1), &sent("nudge", Actor::Hub, true));
        ledger.note_taken(&node(1), &sent("members", Actor::Member { member: pill_proto::MemberId::parse("mem_01M90DMF1XHGBMYFXVJ7MR53FB").unwrap() }, false));
        assert_eq!(ledger.len(), 0, "only the hub's durable own");
        for n in 0..LEDGER_MOST + 10 {
            ledger.note_taken(&node(1), &sent(&format!("m{n}"), Actor::Hub, false));
        }
        ledger.note_taken(&node(1), &sent("m20", Actor::Hub, false));
        assert_eq!(ledger.len(), LEDGER_MOST);
        assert!(ledger.sent(&thread(), "m0").is_none(), "the oldest let go first");
        assert!(ledger.sent(&thread(), &format!("m{}", LEDGER_MOST + 9)).is_some());
    }

    /// Review 2 P2-A: a stale-work steer handed back twice is told on the
    /// thread's next turn once (one advisory, `fold_out` asked once) and
    /// taken both times, never queued (`stale_taken` true, so
    /// `queue_returned` returns before any `HubSteerFolded`). One that is
    /// not stale is asked each time, and never remembered.
    #[test]
    fn a_stale_work_steer_handed_back_twice_is_told_once_and_never_queued() {
        let mut ledger = ReturnLedger::default();
        let mut asked = 0;
        for _ in 0..2 {
            assert!(ledger.stale_taken(&thread(), "stale-1", || {
                asked += 1;
                true
            }));
        }
        assert_eq!(asked, 1, "one advisory: fold_out forgets it as it says so");
        let mut asked = 0;
        for _ in 0..2 {
            assert!(!ledger.stale_taken(&thread(), "m1", || {
                asked += 1;
                false
            }));
        }
        assert_eq!(asked, 2);
        for n in 0..LEDGER_MOST + 1 {
            ledger.stale_taken(&thread(), &format!("s{n}"), || true);
        }
        assert_eq!(ledger.stale.len(), LEDGER_MOST, "bounded");
        assert!(!ledger.stale.contains(&(thread(), "stale-1".to_owned())), "the oldest let go first");
    }

    /// P1-1: only what the record made durable is taken; anything passing
    /// is said again by the node.
    #[test]
    fn only_a_durable_outcome_is_taken() {
        let applied = pill_proto::Applied { revision: pill_proto::Revision(1), events: Vec::new(), output: Output::Done, replayed: false };
        assert!(durable(&Ok(applied)));
        assert!(durable(&Err(Rejected::IdReused { id: "returned:x".into() })));
        assert!(!durable(&Err(Rejected::Failed { error: "the disk is full".into() })), "passing: said again");
    }
}
