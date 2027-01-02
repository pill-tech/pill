//! A thread's context compacted by a turn of the hub's own (Token Efficiency
//! Fix 3): at a cold boundary, its prompt cache gone, before a turn that
//! would otherwise re-read the whole of it; or when asked
//! (`thread.compact`, its `handoff` kept), before its next turn.
//!
//! The compaction is a turn on its node that runs the harness's own
//! `/compact` ([`wire::StartTurn::compact`]) inside the record's turn: the
//! record is never told it began or ended, its message is never taken from
//! the queue, and once it ends (however it ends, a member's stop aside) the
//! message waiting runs on the compacted session. A thread is compacted so
//! at most once in a turn of the record ([`Runner::compacted_in`]), so a
//! compaction that leaves its context over the mark, or fails, never runs
//! again before the message.

use super::*;

/// Idle past this, a thread's prompt cache is cold: only then is it
/// compacted unasked. At exactly this or under, never.
pub(crate) const COLD_BOUNDARY_MS: Millis = 5 * 60 * 1000;

/// The start of the id of a compaction turn's message: in no queue, and
/// never shown.
pub(crate) const COMPACT_MESSAGE: &str = "compact-";

/// Lets go of a compaction of the hub's own noted as handed for `thread` to
/// a server it has left, where one is. Its end, written and not handled yet
/// as the hub stopped, is the compaction's: accounted for first, as for any
/// ([`Runner::compaction_mark`]), or a reconcile would end the turn that runs
/// now with it.
pub(super) fn forget_compaction_sent(transcripts: &Transcripts, thread: &ThreadId) {
    let Some(view) = transcripts.view(thread).filter(|view| sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE)) else { return };
    if view.ended_seq > view.told_seq {
        transcripts.set(thread, Meta::Told(view.ended_seq));
    }
    transcripts.set(thread, Meta::Sent(String::new()));
}

/// How long a compaction turn runs before its node is told to stop it: its
/// end, however it comes, lets the waiting message run.
pub(crate) const COMPACT_DEADLINE: Duration = Duration::from_secs(15 * 60);

/// How often a compaction lost with its node is closed at most, while what
/// its node wrote of it is still being written ([`Runner::compaction_lost`]):
/// each waits for all that was handed in before it, so one more is enough
/// but for pieces that go on coming.
const LOST_CLOSES_MOST: usize = 16;

/// What a compaction keeps, said after `/compact`: the phase-boundary
/// checklist.
pub(crate) const CHECKPOINT: &str = "Keep a concise checkpoint: the decisions made and why; current state and files or artifacts changed; open jobs or checks with their ids and status; and the next step.";

/// What a wiki review's discussion keeps when it is compacted warm, between
/// reviews ([`Runner::wiki_compact_after_turn`]).
pub(crate) const WIKI_CHECKPOINT: &str = "Keep a concise wiki-review checkpoint: the pages rewritten or verified, by slug, and what changed in each; the slugs still flagged and why; the asks still open, with their ids; and conventions this wiki follows. Drop page bodies and tool output: the next review reads what it needs again.";

/// A compaction turn handed to a node and not yet ended.
#[derive(Clone, Debug)]
pub struct Compacting {
    /// Its message's id ([`COMPACT_MESSAGE`]).
    pub message: String,
    pub node: NodeId,
    /// The node's connection it was sent on: on another, it is lost.
    pub connection: u64,
    /// The record's turn it runs in. None: standalone, in no turn of the
    /// record's ([`Runner::send_standalone_compaction`]), its thread idle;
    /// a turn the record starts meanwhile is attached to it
    /// ([`Runner::attach_standalone_compaction`]).
    pub turn: Option<pill_proto::TurnId>,
    /// The last piece of the thread when it was sent: its marks come after.
    pub after_seq: u64,
    /// The message it holds back, first in the thread's queue: taken from
    /// it, unanswered, when a member stops the thread meanwhile.
    pub waiting: String,
    /// The member's `thread.compact` it is told to keep the handoff of
    /// ([`Runner::compact_asked`] as it was sent): met once it completes,
    /// that very ask and no other. None where it carries none.
    pub carried_ask: Option<String>,
    /// Sent ahead of its thread's prompt cache's expiry
    /// ([`Runner::on_pre_expiry_due`]): one a passing fault fails is run
    /// once more ([`Runner::pre_expiry_again`]). Not one held again after a
    /// restart or a lost connection.
    pub pre_expiry: bool,
}

/// The compaction turns handed and not yet ended, by thread. A standalone
/// one runs in no turn of the record's, so its thread's token is served for
/// it from here ([`Tokens::set_hub_compacts`]): from when it is held, before
/// its node hears of it, until it is let go of, however that comes.
pub struct Compactings {
    held: HashMap<ThreadId, Compacting>,
    /// The compaction of each thread that ran past its deadline
    /// ([`Runner::on_compact_due`]), by its message's id, and its node's
    /// connection as it was last told to stop it (None: it had none): held
    /// again once that connection was lost and is back, it is served no more.
    /// Kept as it is let go of, until another is held for the thread or the
    /// thread is forgotten. In memory only: a hub restarted meanwhile serves
    /// one for one more deadline.
    overran: HashMap<ThreadId, (String, Option<u64>)>,
    tokens: Arc<Tokens>,
    gateway: Option<Arc<crate::gateway::Kept>>,
}

impl Compactings {
    pub(crate) fn new(tokens: Arc<Tokens>, gateway: Option<Arc<crate::gateway::Kept>>) -> Compactings {
        Compactings { held: HashMap::new(), overran: HashMap::new(), tokens, gateway }
    }

    pub(super) fn contains_key(&self, thread: &ThreadId) -> bool {
        self.held.contains_key(thread)
    }

    pub(super) fn get(&self, thread: &ThreadId) -> Option<&Compacting> {
        self.held.get(thread)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (&ThreadId, &Compacting)> {
        self.held.iter()
    }

    pub(super) fn insert(&mut self, thread: ThreadId, compacting: Compacting) {
        let overran = self.has_overrun(&thread, &compacting.message);
        if !overran {
            self.overran.remove(&thread);
        }
        self.serve(&thread, compacting.turn.is_none() && !overran);
        self.held.insert(thread, compacting);
    }

    /// The compaction held for `thread` ran past its deadline, its node
    /// told to stop it on its connection `on`.
    fn overrun(&mut self, thread: &ThreadId, on: Option<u64>) {
        if let Some(compacting) = self.held.get(thread) {
            self.overran.insert(thread.clone(), (compacting.message.clone(), on));
        }
    }

    /// Whether the compaction held for `thread` ran past its deadline and its
    /// node was told to stop it on another connection than `now`.
    fn stopped_before(&self, thread: &ThreadId, now: u64) -> bool {
        self.held.get(thread).is_some_and(|compacting| self.overran.get(thread).is_some_and(|(overran, on)| *overran == compacting.message && *on != Some(now)))
    }

    /// Whether `thread`'s compaction `message` ran past its deadline before.
    fn has_overrun(&self, thread: &ThreadId, message: &str) -> bool {
        self.overran.get(thread).is_some_and(|(overran, _)| overran == message)
    }

    /// Lets go of all that is kept of `thread`'s.
    fn forget(&mut self, thread: &ThreadId) {
        self.remove(thread);
        self.overran.remove(thread);
    }

    pub(super) fn remove(&mut self, thread: &ThreadId) -> Option<Compacting> {
        let gone = self.held.remove(thread)?;
        self.serve(thread, false);
        Some(gone)
    }

    /// `thread`'s standalone compaction is `turn`'s from now on, a turn of
    /// the record's, and `waiting` waits behind it: its message's id. None,
    /// and nothing changed, for one already of a turn, or none held. The
    /// token is still served for it until it is let go of: the record's turn
    /// is seated on its own, which may come a little later.
    pub(super) fn attach(&mut self, thread: &ThreadId, turn: &pill_proto::TurnId, waiting: &str) -> Option<String> {
        let compacting = self.held.get_mut(thread).filter(|compacting| compacting.turn.is_none())?;
        compacting.turn = Some(turn.clone());
        compacting.waiting = waiting.to_owned();
        Some(compacting.message.clone())
    }

    /// `thread`'s compaction was sent ahead of its prompt cache's expiry
    /// ([`Compacting::pre_expiry`]).
    pub(super) fn sent_ahead_of_expiry(&mut self, thread: &ThreadId) {
        if let Some(compacting) = self.held.get_mut(thread) {
            compacting.pre_expiry = true;
        }
    }

    /// Serves the thread's token for its compaction, or no longer: a gateway
    /// that holds the old answer asks again.
    fn serve(&self, thread: &ThreadId, compacts: bool) {
        if self.tokens.set_hub_compacts(thread, compacts) {
            if let Some(gateway) = &self.gateway {
                gateway.ask_again(thread);
            }
        }
    }
}

/// Whether `mark` is of a compaction handed for `turn`: one handed for a turn
/// of the record's is told as that turn's marks are ([`mark_matches_turn`]);
/// one handed for none (standalone) names none.
fn mark_of_compaction(mark: &TurnMark, turn: Option<&pill_proto::TurnId>) -> bool {
    match turn {
        Some(turn) => mark_matches_turn(mark_turn(mark), Some(turn)),
        None => mark_turn(mark).is_none(),
    }
}

/// Whether `harness` compacts a session natively on `/compact`. OpenCode
/// joins once it compacts natively: today its node sends `/compact` to the
/// model as a plain prompt.
pub(crate) fn harness_compacts(harness: &str) -> bool {
    matches!(pill_proto::api::harness_id(harness).as_str(), "claude-code" | "codex")
}

/// What a compaction turn tells `harness`'s `/compact` to keep: the
/// instructions where it takes words after `/compact` (Claude Code), none
/// where it refuses any (Codex's `thread/compact/start`).
pub(crate) fn compact_turn_for(harness: &str, instructions: String) -> pill_proto::wire::CompactTurn {
    let takes_words = pill_proto::api::harness_id(harness) != "codex";
    pill_proto::wire::CompactTurn { instructions: takes_words.then_some(instructions) }
}

/// What a compaction is told to keep: the checklist, and the handoff it was
/// asked with.
pub(crate) fn compact_instructions(handoff: Option<&str>) -> String {
    match handoff.map(str::trim).filter(|handoff| !handoff.is_empty()) {
        Some(handoff) => format!("{CHECKPOINT} Handoff to keep: {handoff}"),
        None => CHECKPOINT.to_owned(),
    }
}

/// What a cold-boundary compaction is judged on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ColdCheck {
    pub compact: pill_proto::Compact,
    /// Its role's `auto_compact_cold_over`.
    pub cold_over: Option<u64>,
    /// Context tokens in use, as the record holds them.
    pub used: Option<u64>,
    /// It has run a turn.
    pub has_run: bool,
    /// When it last did anything: its last piece or its last turn's end,
    /// the later.
    pub last_active: Option<Millis>,
    pub now: Millis,
    /// Idle past this, cold ([`COLD_BOUNDARY_MS`]).
    pub boundary: Millis,
}

/// Whether a thread is compacted before its turn unasked: it compacts
/// `auto`, its role names a mark and its context is at it or over, it has
/// run, and it has been idle strictly longer than [`COLD_BOUNDARY_MS`].
pub(crate) fn cold_compact_due(check: &ColdCheck) -> bool {
    let Some(mark) = check.cold_over else { return false };
    let Some(at) = check.last_active else { return false };
    check.compact == pill_proto::Compact::Auto && check.used.is_some_and(|used| used >= mark) && check.has_run && check.now.saturating_sub(at) > check.boundary
}

/// The compaction message a node's transcript says was handed (`sent`)
/// for the record's running turn of `row`: none for another turn, or with
/// none running.
pub(super) fn compaction_sent(sent: &str, row: &Thread) -> Option<String> {
    let (sent_turn, message) = sent_parts(sent);
    let running = row.turn.as_ref().map(ToString::to_string).filter(|_| row.state == ThreadState::Running)?;
    (message.starts_with(COMPACT_MESSAGE) && sent_turn == Some(running.as_str())).then(|| message.to_owned())
}

/// The standalone compaction message (`compact-*`, handed for no turn of
/// the record's, [`Runner::send_standalone_compaction`]) a node's
/// transcript says was handed (`sent`): none for anything else.
pub(crate) fn standalone_message(sent: &str) -> Option<&str> {
    let (sent_turn, message) = sent_parts(sent);
    (message.starts_with(COMPACT_MESSAGE) && sent_turn.is_none()).then_some(message)
}

/// [`standalone_message`] for `row`, whatever turn of the record's started
/// since: none for a thread settled.
pub(super) fn standalone_compaction_sent(sent: &str, row: &Thread) -> Option<String> {
    standalone_message(sent).filter(|_| row.state != ThreadState::Archived).map(str::to_owned)
}

/// What a compaction lost with its node was ([`Runner::compaction_lost`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LostCompaction {
    /// None of the hub's own was there, or one of a turn over or not begun
    /// there: nothing was done.
    Not,
    /// Let go of, with no turn left waiting behind it.
    Alone,
    /// Let go of, and the record's turn that waited behind it, its message
    /// never run, is still to be dispatched.
    AheadOfTurn,
}

/// What a turn's mark is to a compaction lost with its node
/// ([`Runner::lost_compactions`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LostMark {
    /// None is known, or the mark is from before it began: another turn's.
    Not,
    /// Its own start, told again.
    ItsStart,
    /// Its end, come late: it ends nothing else.
    ItsEnd,
    /// A newer turn's start: the lost one is over, and every end after this
    /// is that turn's.
    NewerTurn,
}

/// What `mark`, at `seq`, is to a compaction lost with its node that began
/// at `began`. Marks come in the order of their pieces, so the first end
/// after it is its own, whichever turn runs by then, unless a newer turn's
/// start came first.
pub(super) fn lost_mark(began: Option<u64>, seq: u64, mark: &TurnMark) -> LostMark {
    let Some(began) = began.filter(|began| seq >= *began) else { return LostMark::Not };
    match mark {
        TurnMark::Started { .. } if seq == began => LostMark::ItsStart,
        TurnMark::Started { .. } => LostMark::NewerTurn,
        TurnMark::Ended { .. } => LostMark::ItsEnd,
    }
}

/// Whether a completed compaction meets the member's `thread.compact` that
/// waits (`pending`): only the very one it carried. One asked since, or one
/// it was never told, waits on for the next turn.
pub(super) fn compact_ask_met(pending: Option<&String>, carried: Option<&String>) -> bool {
    carried.is_some() && pending == carried
}

/// When a thread last did anything: its last piece, or its last turn's
/// end, the later.
pub(super) fn last_active(row: &Thread) -> Option<Millis> {
    later(row.last_at, row.last_turn.as_ref().map(|last| last.at))
}

/// The later of two times, either unknown.
fn later(a: Option<Millis>, b: Option<Millis>) -> Option<Millis> {
    a.max(b)
}

impl Runner {
    /// Whether the thread is compacted before the turn about to be handed,
    /// and what it is told to keep: asked (`thread.compact`), or due at a
    /// cold boundary ([`cold_compact_due`]). Never on a node that cannot
    /// run it (`can_compact`: [`crate::outbox::Speaks::hub_compact`]), in a harness without `/compact`, for a
    /// session that starts afresh anyway (`fresh`: a fork, a carry-over, a
    /// move, a rotation, a thread not made there), over background work its
    /// harness holds, or twice in the record's turn (an ask still waiting
    /// then, new since or not met by the one that ran, waits for the turn
    /// after). An ask that cannot be met so is let go.
    pub(super) fn compaction_due(&mut self, thread: &ThreadId, row: &Thread, can_compact: bool, harness: &str, fresh: bool, policy: ContextPolicy) -> Option<String> {
        let done = self.compacted_in.get(thread).is_some_and(|turn| *turn == row.turn);
        if done {
            return None;
        }
        let can = !fresh && !row.holds_work && can_compact && harness_compacts(harness);
        if let Some(asked) = self.compact_asked.get(thread).cloned() {
            if can {
                return Some(asked);
            }
            self.compact_asked.remove(thread);
            if !fresh {
                eprintln!("pill-hub: thread {thread} was asked to compact, but {harness} on its node cannot be compacted by the hub; its turn runs as it is");
            }
            return None;
        }
        // Compacted standalone in this idle spell already (before its cache
        // expired): never again at its cold boundary.
        if self.standalone_compacted.get(thread) == Some(&row.last_turn.as_ref().map(|last| last.at)) {
            return None;
        }
        let check = ColdCheck { compact: policy.compact, cold_over: policy.cold_over, used: row.context.as_ref().map(|context| context.used), has_run: row.last_turn.is_some(), last_active: last_active(row), now: self.clock.now(), boundary: self.config.cold_boundary_ms };
        (can && cold_compact_due(&check)).then(|| compact_instructions(None))
    }

    /// A compaction turn handed and not yet ended holds the thread's turn
    /// (`turn`, the record's now) back. One sent on a connection its node
    /// no longer has is lost: let go, the record's turn counted as
    /// compacted, so its message runs. One of an earlier turn of the
    /// record's is over with that turn: let go, holding nothing.
    pub(super) fn compaction_holds(&mut self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>) -> bool {
        let Some(compacting) = self.compacting.get(thread) else { return false };
        // A standalone one holds whatever turn comes behind it (attached
        // first, [`Runner::attach_standalone_compaction`]).
        if compacting.turn.is_some() && compacting.turn.as_ref() != turn {
            self.compacting.remove(thread);
            return false;
        }
        if self.outbox.connection(&compacting.node) == Some(compacting.connection) {
            return true;
        }
        let lost = self.compacting.remove(thread).expect("held");
        self.compacted_in.insert(thread.clone(), lost.turn);
        self.handed.remove(thread);
        false
    }

    /// A turn of the record's started (`row`, running) while a standalone
    /// compaction of it is handed or runs: that turn is the compaction's
    /// now, as if it had been compacted first for it. Its message
    /// (`waiting`, the head) waits behind it and runs on the compacted
    /// session once it ends; a member's stop meanwhile ends the turn as
    /// for any compaction ([`Runner::compaction_stopped`]). Nothing for a
    /// compaction already of a turn, or none.
    pub(super) fn attach_standalone_compaction(&mut self, thread: &ThreadId, row: &Thread, waiting: &str) {
        let Some(turn) = row.turn.as_ref().filter(|_| row.state == ThreadState::Running) else { return };
        let Some(message) = self.compacting.attach(thread, turn, waiting) else { return };
        if let Some(handed) = self.handed.get_mut(thread).filter(|handed| handed.2 == message) {
            handed.3 = Some(turn.to_string());
        }
        // What its node holds is this turn's now: a restart holds it again
        // as this turn's compaction ([`Runner::adopt_compaction`]).
        self.transcripts.set(thread, Meta::Sent(sent_value(Some(turn), &message)));
        eprintln!("pill-hub: thread {thread}'s message waits for its idle compaction to end, then runs on the compacted session");
    }

    /// A standalone compaction over (`compacting`, its turn none): the
    /// thread is let go of, nothing of the record's told, and anything that
    /// started meanwhile runs ([`Runner::dispatch`] does nothing for a
    /// thread still idle).
    pub(super) async fn standalone_compaction_over(&mut self, thread: &ThreadId, compacting: &Compacting, seq: Option<u64>) {
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.handed_over.remove(thread);
        // Its end accounted for first, as for any compaction's
        // ([`Runner::compaction_mark`]).
        if seq.is_some() {
            self.account_ends_upto(thread, seq);
        }
        self.clear_compaction_sent(thread, &compacting.message);
        // A rewind holds the thread: what waits is asked for as it lets go.
        // Asked here, a sending would be put off for a thread with no turn,
        // and be found by a stop of a later one.
        if crate::rewinds::holds(thread) {
            return;
        }
        Box::pin(self.dispatch(thread, None, false)).await;
    }

    /// Whether anything of a turn of `thread`'s own is handed: a standalone
    /// compaction is of none.
    pub(super) fn turn_handed(&self, thread: &ThreadId) -> bool {
        self.handed.contains_key(thread) && !self.compacting.get(thread).is_some_and(|compacting| compacting.turn.is_none())
    }

    /// A thread settled, parked or removed (`thread.archived`,
    /// `thread.parked`) while a compaction of it is handed or runs: it is let
    /// go of, and its token served for it no longer. A standalone one's node
    /// is told to stop it; one of a turn of the record's is stopped there as
    /// that turn is, by what its caller sends next, and no end of that turn
    /// is told here to let go of it. An Agent-Managed server that does not
    /// take its work is told nothing.
    pub(super) async fn stop_compaction(&mut self, thread: &ThreadId) {
        let Some(compacting) = self.compacting.remove(thread) else { return };
        if compacting.turn.is_none() && !server_refuses(&self.record, thread, &compacting.node).await {
            let id = format!("interrupt:{thread}:standalone:{}", compacting.message);
            self.transcripts.send_after(&compacting.node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.handed_over.remove(thread);
        self.clear_compaction_sent(thread, &compacting.message);
        eprintln!("pill-hub: thread {thread} was settled while its compaction ran; it is stopped");
    }

    /// A compaction turn the hub handed for the record's running turn
    /// (`row`), as its node's transcript keeps it (`compact-*` handed for
    /// that very turn, on disk), held again when it is not in memory: a
    /// hub restarted meanwhile, or its node's connection lost and back
    /// while it still ran. Its end is then still the compaction's, never
    /// the record's turn's with its message unanswered. Only once its node
    /// is connected and its `NodeUp` taken ([`Runner::up_on`]; false
    /// otherwise, and for anything else): before it, one lost with the
    /// connection before would be held on the new one, where nothing ends it
    /// but its deadline. That `NodeUp`'s own look decides.
    ///
    /// A standalone one (handed for no turn of the record's,
    /// [`standalone_compaction_sent`]) is held again standalone, its thread
    /// held busy on its node while it runs, never tried again after the
    /// same turn ([`Runner::pre_expiry_tried_at`]); a turn of the record's
    /// started meanwhile is attached to it at once
    /// ([`Runner::attach_standalone_compaction`]). Its start is then never
    /// asked of the record as a turn its node began (`hub.turn_begun`).
    ///
    /// One that ran past its deadline already is given no other: served for
    /// no longer ([`Compactings::insert`]), and its node is told to stop it
    /// again at once, as the stop before may have gone with the connection.
    /// So is one still held, its node's connection replaced by a newer one
    /// before it was seen lost: once for each connection.
    pub(super) fn adopt_compaction(&mut self, thread: &ThreadId, row: &Thread) -> bool {
        if let Some(held) = self.compacting.get(thread) {
            let now = self.outbox.connection(&held.node).filter(|now| self.up_on.get(&held.node) == Some(now));
            if let Some(now) = now.filter(|now| self.compacting.stopped_before(thread, *now)) {
                let message = held.message.clone();
                self.compacting.overrun(thread, Some(now));
                self.later(Duration::ZERO, Msg::CompactDue { thread: thread.clone(), message });
            }
            return true;
        }
        let Some(view) = self.transcripts.view(thread) else { return false };
        let (message, turn) = match (compaction_sent(&view.sent, row), standalone_compaction_sent(&view.sent, row)) {
            (Some(message), _) => (message, row.turn.clone()),
            (None, Some(message)) => (message, None),
            (None, None) => return false,
        };
        let Some(node) = view.runner() else { return false };
        let Some(connection) = self.outbox.connection(&node).filter(|now| self.up_on.get(&node) == Some(now)) else { return false };
        let standalone = turn.is_none();
        let waiting = if standalone { String::new() } else { row.queued.first().map(|message| message.id.clone()).unwrap_or_default() };
        eprintln!("pill-hub: thread {thread}'s compaction {message} is held again: its end lets its message run");
        let turn_key = turn.as_ref().map(ToString::to_string);
        // The ask it carried as its node went, where this hub sent it.
        let carried_ask = self.carried_away.remove(thread).filter(|(carrier, _)| *carrier == message).map(|(_, asked)| asked);
        self.handed.insert(thread.clone(), (node.clone(), connection, message.clone(), turn_key));
        // Marks after the last end accounted for are the compaction's: the
        // record's turn ran nothing else before it.
        self.compacting.insert(thread.clone(), Compacting { message: message.clone(), node: node.clone(), connection, turn, after_seq: view.told_seq, waiting, carried_ask, pre_expiry: false });
        let mut due = Duration::from_millis(self.config.compact_deadline_ms);
        if self.compacting.has_overrun(thread, &message) {
            self.compacting.overrun(thread, Some(connection));
            due = Duration::ZERO;
        }
        self.later(due, Msg::CompactDue { thread: thread.clone(), message });
        if standalone {
            if view.turn_open {
                self.busy.insert(thread.clone(), node);
            }
            if let Some(last) = row.last_turn.as_ref() {
                self.pre_expiry_tried_at.insert(thread.clone(), last.at);
            }
            if let Some(head) = row.queued.first().map(|message| message.id.clone()) {
                self.attach_standalone_compaction(thread, row, &head);
            }
        }
        true
    }

    /// A reconcile's look at a running turn (`row`, its node's transcript
    /// `view`) a compaction of the hub's own was handed for: true when it
    /// is the compaction's to settle, and nothing else is done for it.
    /// - Held, on the connection it was sent on: it runs, or is still to
    ///   begin; its end or its deadline settles it.
    /// - Forgotten (a restart, a connection lost), its node connected: held
    ///   again. Ended meanwhile, its end is the compaction's (its message
    ///   runs); its node's own look shows it neither open nor ended, it is
    ///   lost there, and its message runs now.
    /// - Its node not connected, or not yet taken up: nothing is ended; its
    ///   node's look decides.
    ///
    /// Never the record's turn ended with its message unanswered.
    pub(super) async fn reconcile_compaction(&mut self, row: &Thread, view: &ThreadView, own_look: bool) -> bool {
        let thread = &row.id;
        if self.compacting.contains_key(thread) && self.compaction_holds(thread, row.turn.as_ref()) {
            return true;
        }
        let standalone = standalone_compaction_sent(&view.sent, row).is_some();
        let on_disk = compaction_sent(&view.sent, row).is_some() || standalone;
        if !on_disk {
            return false;
        }
        // A standalone one its node's own look shows neither open nor
        // ended past what was accounted: lost there (its node restarted).
        // Forgotten, and the record's turn runs as any.
        if standalone && !self.compacting.contains_key(thread) && own_look && !view.turn_open && view.ended_seq <= view.told_seq {
            eprintln!("pill-hub: thread {thread}'s idle compaction is not on its node any more; its turn runs as it is");
            self.transcripts.set(thread, Meta::Sent(String::new()));
            self.carried_away.remove(thread);
            return false;
        }
        if !self.adopt_compaction(thread, row) {
            return true;
        }
        let after = self.compacting.get(thread).map_or(0, |compacting| compacting.after_seq);
        if !view.turn_open && view.ended_seq > view.told_seq && view.ended_seq > after {
            let mark = TurnMark::Ended { outcome: view.outcome.unwrap_or(TurnOutcome::Completed), error: view.error.clone(), how: None, grant: None, prompt_persisted: false, turn_id: view.ended_turn_id.clone() };
            if Box::pin(self.compaction_mark(thread, view.ended_seq, &mark)).await {
                return true;
            }
            // The end of an earlier turn, sent again: accounted for, it says
            // nothing of the compaction, which is held on.
            self.transcripts.set(thread, Meta::Told(view.ended_seq));
        }
        if !view.turn_open && own_look {
            eprintln!("pill-hub: thread {thread}'s compaction is not on its node any more; its turn runs as it is");
            self.let_compaction_go(thread);
            self.handed.remove(thread);
            self.busy.remove(thread);
            Box::pin(self.dispatch(thread, None, false)).await;
        }
        true
    }

    /// The compaction `message` of `thread` is over for good: forgotten as
    /// what its node was handed last, before the message it held back is
    /// dispatched. That turn is prepared off the loop, and a reconcile that
    /// came meanwhile would hold the compaction again ([`Runner::adopt_compaction`])
    /// with no end left to come. Anything handed since is left as it is.
    ///
    /// Never for one only lost with its node's connection
    /// ([`Runner::compactions_lost_on`], [`Runner::compaction_holds`]): it may
    /// still run there, and this is what holds it again.
    fn clear_compaction_sent(&self, thread: &ThreadId, message: &str) {
        if self.transcripts.view(thread).is_some_and(|view| sent_parts(&view.sent).1 == message) {
            self.transcripts.set(thread, Meta::Sent(String::new()));
        }
    }

    /// The compaction held for `thread` is taken for dead (lost on its node,
    /// or never begun by its deadline) and let go, so its message runs: no
    /// reconcile holds it again ([`Runner::clear_compaction_sent`]). That is
    /// a guess, unlike an end or a refusal: until the message is handed, a
    /// mark of it that comes after all is still its own
    /// ([`Runner::adopt_compaction_for_mark`]).
    fn let_compaction_go(&mut self, thread: &ThreadId) {
        let Some(gone) = self.compacting.remove(thread) else { return };
        self.clear_compaction_sent(thread, &gone.message);
        self.compacted_in.insert(thread.clone(), gone.turn.clone());
        self.compacting_let_go.insert(thread.clone(), gone);
    }

    /// [`Runner::adopt_compaction`] for the mark at piece `seq` of `thread`:
    /// the row read only when its node's transcript names a compaction
    /// handed, or one was let go before that piece
    /// ([`Runner::compacting_let_go`]) and the mark is its
    /// ([`mark_of_compaction`]).
    pub(super) async fn adopt_compaction_for_mark(&mut self, thread: &ThreadId, seq: u64, mark: &TurnMark) {
        if self.compacting.contains_key(thread) {
            return;
        }
        let let_go = self.compacting_let_go.get(thread).is_some_and(|gone| seq > gone.after_seq && mark_of_compaction(mark, gone.turn.as_ref()));
        let names_one = self.transcripts.view(thread).is_some_and(|view| sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE));
        if !names_one && !let_go {
            return;
        }
        // Never held again on a server its thread left: no end would come.
        if self.leave_refusing_server(thread).await {
            return;
        }
        let Some(row) = self.thread(thread).await else { return };
        if let_go {
            self.hold_let_go_again(thread, &row);
        } else {
            self.adopt_compaction(thread, &row);
        }
    }

    /// The compaction let go for `thread` runs, or ran, after all: held
    /// again in the record's turn it was sent for (`row`'s still), and kept
    /// as handed again, so a hub restarted or a connection lost while it
    /// runs finds it as any other. Its end forgets it for good.
    fn hold_let_go_again(&mut self, thread: &ThreadId, row: &Thread) {
        let Some(gone) = self.compacting_let_go.remove(thread) else { return };
        if row.state != ThreadState::Running || row.turn != gone.turn {
            return;
        }
        self.transcripts.set(thread, Meta::Sent(sent_value(row.turn.as_ref(), &gone.message)));
        // With the member's ask an idle one carried, which its end meets.
        if let Some(asked) = gone.carried_ask.clone() {
            self.carried_away.insert(thread.clone(), (gone.message.clone(), asked));
        }
        if !self.adopt_compaction(thread, row) {
            self.carried_away.remove(thread);
            // Its node's connection is not one to hold it on now: this mark
            // is the compaction's all the same, and the node's next look
            // settles the rest.
            self.compacting.insert(thread.clone(), gone);
        }
    }

    /// A member's stop of the record's turn a compaction runs in (or was
    /// handed for): the message it held back leaves the queue unanswered,
    /// as a stopped turn's does, and the turn ends Interrupted, at `seq`
    /// when its node's end says so. Never run again by itself.
    pub(super) async fn compaction_stopped(&mut self, thread: &ThreadId, compacting: &Compacting, seq: Option<u64>) {
        self.busy.remove(thread);
        self.handed_over.remove(thread);
        self.handed.remove(thread);
        self.transcripts.set(thread, Meta::Sent(String::new()));
        let turn = compacting.turn.as_ref().map(ToString::to_string);
        // A carry-on of the hub's (never queued) is let go with it.
        if compacting.waiting.starts_with(AGAIN) {
            self.again.remove(thread);
        } else if let Some(row) = self.thread(thread).await {
            // The turn's own, never an edit it was stopped for, which heads
            // the queue by now.
            if let Some(message) = self.waiting_take(&row) {
                Box::pin(self.drop_stopped_take(&row, turn.as_deref(), &message, false)).await;
            }
        }
        let why = "it was stopped";
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        let id = match seq {
            Some(seq) => format!("turn-ended:{thread}:{seq}"),
            None => format!("turn-ended:{thread}:stopped:{}:{}", compacting.message, turn.as_deref().unwrap_or_default()),
        };
        eprintln!("pill-hub: thread {thread} was stopped while its context was compacted; its message is let go");
        self.end_turn_of_upto(thread, compacting.turn.clone(), id, HowEnded::Interrupted, Some(why.into()), seq).await;
    }

    /// A mark of a compaction turn: handled here, never as the record's
    /// turn. Its end lets the waiting message run, on the compacted
    /// session, whether it compacted or not; a member's stop is the
    /// record's turn's end, as any (false: not handled here, as is a mark of
    /// another turn than the compaction's, sent again).
    pub(super) async fn compaction_mark(&mut self, thread: &ThreadId, seq: u64, mark: &TurnMark) -> bool {
        let Some(compacting) = self.compacting.get(thread) else { return false };
        if seq <= compacting.after_seq || !mark_of_compaction(mark, compacting.turn.as_ref()) {
            return false;
        }
        match mark {
            TurnMark::Started { .. } => {
                // Held still, whatever the hub ended before this start was
                // written.
                self.transcripts.let_in(thread, seq);
                self.handed_over.remove(thread);
                if let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()) {
                    self.busy.insert(thread.clone(), node);
                }
                true
            }
            TurnMark::Ended { outcome, error, .. } => {
                let compacting = self.compacting.remove(thread).expect("held");
                self.tokens.lift_refusal(thread, seq);
                // Completed, the member's `thread.compact` it carried is met,
                // whether a turn was attached to it meanwhile or not: never
                // another asked since, nor one it was never told. Refused,
                // failed, stopped or lost, the ask still waits.
                if *outcome == TurnOutcome::Completed && compact_ask_met(self.compact_asked.get(thread), compacting.carried_ask.as_ref()) {
                    self.compact_asked.remove(thread);
                }
                // Standalone, no turn of the record's attached: the thread
                // stays idle, its session compacted.
                if compacting.turn.is_none() {
                    match (outcome, error) {
                        (TurnOutcome::Completed, _) => {
                            eprintln!("pill-hub: idle thread {thread}'s context was compacted before its prompt cache expired");
                            // Compacted for this idle spell: never again at
                            // its cold boundary. Only a completed one:
                            // refused, failed, stopped or lost, a role's cold
                            // compaction still runs.
                            let last = self.thread(thread).await.and_then(|row| row.last_turn.map(|last| last.at));
                            self.standalone_compacted.insert(thread.clone(), last);
                        }
                        (_, error) => eprintln!("pill-hub: idle thread {thread}'s compaction ended {outcome:?} ({}); it is left as it is", error.as_deref().unwrap_or("no reason given")),
                    }
                    Box::pin(self.standalone_compaction_over(thread, &compacting, Some(seq))).await;
                    if compacting.pre_expiry && *outcome == TurnOutcome::Failed {
                        Box::pin(self.pre_expiry_again(thread, error.as_deref().unwrap_or_default())).await;
                    }
                    return true;
                }
                self.compacted_in.insert(thread.clone(), compacting.turn.clone());
                // A member's stop: the record's turn ends with it, its
                // message taken from the queue unanswered, never run after.
                if self.is_user_stopped(thread, compacting.turn.as_ref()) {
                    Box::pin(self.compaction_stopped(thread, &compacting, Some(seq))).await;
                    return true;
                }
                match (outcome, error) {
                    (TurnOutcome::Completed, _) => eprintln!("pill-hub: thread {thread}'s context was compacted before its turn"),
                    (_, error) => eprintln!("pill-hub: thread {thread}'s compaction ended {outcome:?} ({}); its turn runs as it is", error.as_deref().unwrap_or("no reason given")),
                }
                self.busy.remove(thread);
                self.handed_over.remove(thread);
                self.handed.remove(thread);
                // Its end is the hub's own: no reconcile ends the record's
                // turn with it.
                self.account_ends_upto(thread, Some(seq));
                // Only after its end is accounted for: written in this
                // order, a hub killed between the two never starts again
                // with an end untold and no compaction to say whose it is.
                self.clear_compaction_sent(thread, &compacting.message);
                self.dispatch(thread, None, false).await;
                true
            }
        }
    }

    /// A compaction turn its node did not begin because the thread was
    /// stopped (or parked, or archived) meanwhile ([`wire::Applied::stopped`]),
    /// as [`Runner::stopped_before_it_began`] takes a turn's: parked, its
    /// message stays queued; stopped, it leaves the queue and the record's
    /// turn ends Interrupted, never run again by itself. False when nobody
    /// stopped it: a refusal, for [`Runner::compaction_refused`].
    pub(super) async fn compaction_stopped_before_it_began(&mut self, thread: &ThreadId, frame_turn: Option<&str>, message: &str) -> bool {
        let Some(waiting) = self.compacting.get(thread).filter(|compacting| compacting.message == message).map(|compacting| compacting.waiting.clone()) else { return false };
        if waiting.is_empty() {
            return false;
        }
        let row = self.thread(thread).await;
        let state = row.as_ref().map(|row| row.state);
        let current = row.as_ref().and_then(|row| row.turn.as_ref()).map(ToString::to_string);
        if state == Some(ThreadState::Running) && frame_turn.is_some() && frame_turn != current.as_deref() {
            return true;
        }
        // A stop asked before the hub restarted is known from disk alone.
        let asked = self.stopped_start_asked(thread, row.as_ref(), frame_turn);
        if state == Some(ThreadState::Running) && !asked {
            return false;
        }
        // Held again after a restart, a compaction is taken to hold back what
        // heads the queue: an edit the turn was stopped for is the next one's.
        let own = row.as_ref().filter(|row| row.state == ThreadState::Running && waits_as_edit(row, &waiting)).map(|row| self.waiting_take(row));
        let waiting = match own {
            Some(own) => own.unwrap_or_else(|| format!("{AGAIN}stopped")),
            None => waiting,
        };
        // `view.sent` holds the compaction's own message id (`compact-...`),
        // not the waiting message's: clear it before settling so
        // `settle_stopped_start` does not mistake it for a later hand-off.
        self.clear_compaction_sent(thread, message);
        Box::pin(self.settle_stopped_start(thread, row.as_ref(), frame_turn, &waiting, waiting.starts_with(AGAIN), asked)).await;
        if let Some(stopped) = self.compacting.remove(thread) {
            self.compacted_in.insert(thread.clone(), stopped.turn);
        }
        true
    }

    /// A compaction turn its node refused: the waiting message runs.
    pub(super) async fn compaction_refused(&mut self, thread: &ThreadId, message: &str, why: Option<&str>) {
        // One let go already never runs now: no mark of it is to come.
        if self.compacting_let_go.get(thread).is_some_and(|gone| gone.message == message) {
            self.compacting_let_go.remove(thread);
        }
        if !self.compacting.get(thread).is_some_and(|compacting| compacting.message == message) {
            return;
        }
        let refused = self.compacting.remove(thread).expect("held");
        if refused.turn.is_none() {
            eprintln!("pill-hub: thread {thread}'s node refused its idle compaction ({}); it is left as it is", why.unwrap_or("no reason given"));
            Box::pin(self.standalone_compaction_over(thread, &refused, None)).await;
            return;
        }
        eprintln!("pill-hub: thread {thread}'s node refused its compaction ({}); its turn runs as it is", why.unwrap_or("no reason given"));
        self.compacted_in.insert(thread.clone(), refused.turn);
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.clear_compaction_sent(thread, &refused.message);
        self.dispatch(thread, None, false).await;
    }

    /// A compaction turn past [`COMPACT_DEADLINE`]: its node is told to
    /// stop it (one turn of the hub's own, `over`: never what its slots
    /// drain), and its end lets the message run. One its node took and
    /// never began holds nothing on: let go now, the record's turn counted
    /// as compacted, and its message runs. A standalone one that began is
    /// held until its end is heard, but its thread's token is served for it
    /// no longer: a harness that never stops would keep it open for good.
    /// Its node back on a new connection, one that began is stopped again at
    /// once ([`Runner::adopt_compaction`]). Each stop has an id of its own,
    /// over a restart too: a node answers an order it did already, never
    /// does it again.
    pub(super) async fn on_compact_due(&mut self, thread: &ThreadId, message: &str) {
        let Some(node) = self.compacting.get(thread).filter(|compacting| compacting.message == message).map(|compacting| compacting.node.clone()) else { return };
        // An Agent-Managed server that does not take its thread's work is
        // told nothing, and its end is not heard: let go of now. Where the
        // record cannot say, it is looked at again a little later.
        let (of, on) = (thread.clone(), node.clone());
        let refuses = self.record.read_fast(move |store| server_refuses_in(store, &of, &on)).await;
        // Still the one that is due, whatever came while the record was read.
        let Some(compacting) = self.compacting.get(thread).filter(|compacting| compacting.message == message && compacting.node == node) else { return };
        let (after, standalone) = (compacting.after_seq, compacting.turn.is_none());
        match refuses {
            Ok(false) => {}
            Ok(true) => {
                self.leave_refusing_server(thread).await;
                self.compaction_left(thread, &node);
                return Box::pin(self.dispatch(thread, None, false)).await;
            }
            Err(_) => return self.later(WORD_SETTLE, Msg::CompactDue { thread: thread.clone(), message: message.to_owned() }),
        }
        eprintln!("pill-hub: thread {thread}'s compaction ran past {} seconds; it is stopped", self.config.compact_deadline_ms / 1000);
        // Begun only once its node shows the turn open: `busy` is set as
        // the compaction is handed, so it says nothing of that. One begun
        // and ended already has its end's mark on its way here.
        let begun = self.transcripts.view(thread).is_some_and(|view| view.turn_open || (view.started_seq > after && view.ended_seq > view.started_seq));
        // Closed before the node is told, as every refusal is. One of a turn
        // of the record's is served as that turn is.
        let mut never_begun = None;
        if begun {
            self.compacting.overrun(thread, self.outbox.connection(&node));
        }
        if standalone {
            if begun {
                self.refuse_node_turn(thread, None);
            } else {
                never_begun = self.compacting.remove(thread);
            }
        }
        let id = format!("interrupt:{thread}:over:{message}:{}", self.next_compact_seq);
        self.next_compact_seq += 1;
        self.transcripts.send_after(&node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        if begun {
            return;
        }
        // A standalone one holds no message back: the thread is left idle.
        if let Some(never_begun) = never_begun {
            Box::pin(self.standalone_compaction_over(thread, &never_begun, None)).await;
            return;
        }
        self.let_compaction_go(thread);
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.handed_over.remove(thread);
        Box::pin(self.dispatch(thread, None, false)).await;
    }

    /// A node gone: the compactions it ran are lost, and their threads'
    /// messages run as they are once it is back.
    pub(super) fn compactions_lost_on(&mut self, node: &NodeId) {
        let lost: Vec<ThreadId> = self.compacting.iter().filter(|(_, compacting)| compacting.node == *node).map(|(thread, _)| thread.clone()).collect();
        for thread in lost {
            if let Some(compacting) = self.compacting.remove(&thread) {
                if compacting.turn.is_none() {
                    // Standalone: what its node is said to hold is kept
                    // (`Meta::Sent`), so its node's return holds it again
                    // standalone ([`Runner::adopt_compaction`]), never a
                    // turn its node began. Never tried again for this turn.
                    // The ask it carried is kept with it.
                    self.busy.remove(&thread);
                    self.handed_over.remove(&thread);
                    if let Some(asked) = compacting.carried_ask {
                        self.carried_away.insert(thread.clone(), (compacting.message, asked));
                    }
                } else {
                    self.compacted_in.insert(thread.clone(), compacting.turn);
                }
                self.handed.remove(&thread);
            }
        }
    }

    /// As the hub starts: each machine not connected that ran a compaction of
    /// the hub's own as the hub last heard is given its away wait from now,
    /// as if it had just gone ([`Runner::on_away`]). No connection of it ends
    /// under this hub, so nothing else would let go of that compaction before
    /// the machine is back, and a message to its thread would wait behind it
    /// unsaid. Back sooner, the check finds nothing to settle. A cloud
    /// sandbox's link is told gone as it is taken up again.
    pub(super) fn compactions_away_at_start(&mut self) {
        let mut nodes = std::collections::BTreeSet::new();
        for thread in self.transcripts.open_turns() {
            let Some(view) = self.transcripts.view(&thread) else { continue };
            if view.turn_open && sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) {
                nodes.extend(view.node);
            }
        }
        let since = self.clock.now();
        for node in nodes {
            if self.outbox.connected(&node) || self.away.contains_key(&node) {
                continue;
            }
            self.away.insert(node.clone(), since);
            self.later(Duration::from_millis(self.config.node_away_ms), Msg::AwayCheck { node, since });
        }
    }

    /// `thread` left `node`, an Agent-Managed server
    /// ([`Runner::lives_on_no_machine`]): a compaction of the hub's own held
    /// there, or that it is said to hold, is let go of. No end of it is heard
    /// from there any more, so the thread's next turn would wait behind it
    /// until its deadline; and the server is told nothing, not even to stop.
    /// Whether a turn of the record's waited behind it, still to be sent.
    pub(super) fn compaction_left(&mut self, thread: &ThreadId, node: &NodeId) -> bool {
        self.compacting_let_go.remove(thread);
        self.carried_away.remove(thread);
        forget_compaction_sent(&self.transcripts, thread);
        if !self.compacting.get(thread).is_some_and(|compacting| compacting.node == *node) {
            return false;
        }
        let left = self.compacting.remove(thread).expect("held");
        self.busy.remove(thread);
        self.handed.remove(thread);
        self.handed_over.remove(thread);
        left.turn.is_some()
    }

    /// `node` came back without a compaction of the hub's own it was handed
    /// for `thread` before (`view`, as the thread stands), or is gone for
    /// good: over as a compaction ([`Runner::close_lost_compaction`]), never
    /// as a turn. Either a standalone one, or one the record's turn running
    /// now was handed behind and began there: that turn never ran, its
    /// message still waits, so it is charged no crash, cut nor told to pick
    /// up, and is never compacted again. One a member stopped meanwhile ends
    /// as any stopped while it was compacted ([`Runner::compaction_stopped`]).
    /// The turn that waits, where one does, is the caller's to dispatch.
    ///
    /// An error where the record does not say whether one waits: nothing was
    /// done, and the caller looks at it again.
    pub(super) async fn compaction_lost(&mut self, node: &NodeId, thread: &ThreadId, view: &ThreadView) -> Result<LostCompaction, crate::record::RecordError> {
        if !sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) {
            return Ok(LostCompaction::Not);
        }
        let row = self.read_thread(thread).await?;
        Ok(self.compaction_lost_of(node, thread, view, row).await)
    }

    /// [`Runner::compaction_lost`] for a caller with no later look of its
    /// own: a thread that cannot be read is taken for one that runs no turn.
    /// Asked of every thread of a node as it comes back: one last handed no
    /// compaction is never read.
    pub(super) async fn compaction_lost_or_unread(&mut self, node: &NodeId, thread: &ThreadId, view: &ThreadView) -> LostCompaction {
        if !sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) {
            return LostCompaction::Not;
        }
        #[cfg(test)]
        self.outbox.paused("lost:read").await;
        let row = self.thread(thread).await;
        self.compaction_lost_of(node, thread, view, row).await
    }

    /// [`Runner::compaction_lost`], `row` the thread's as the record has it.
    async fn compaction_lost_of(&mut self, node: &NodeId, thread: &ThreadId, view: &ThreadView, row: Option<Thread>) -> LostCompaction {
        let (sent_turn, message) = sent_parts(&view.sent);
        if !message.starts_with(COMPACT_MESSAGE) {
            return LostCompaction::Not;
        }
        let row = row.filter(|row| row.state == ThreadState::Running);
        if sent_turn.is_some() && !(view.turn_open && row.as_ref().is_some_and(|row| compaction_sent(&view.sent, row).is_some())) {
            return LostCompaction::Not;
        }
        self.close_lost_compaction(node, thread, view, message).await;
        let Some(row) = row.filter(|_| view.turn_open) else { return LostCompaction::Alone };
        if sent_turn.is_some() {
            self.compacted_in.insert(thread.clone(), row.turn.clone());
        }
        if self.is_user_stopped(thread, row.turn.as_ref()) {
            let waiting = self.again.get(thread).or_else(|| row.queued.first()).map(|message| message.id.clone()).unwrap_or_default();
            let stopped = Compacting { message: message.to_owned(), node: node.clone(), connection: 0, turn: row.turn.clone(), after_seq: view.started_seq, waiting, carried_ask: None, pre_expiry: false };
            Box::pin(self.compaction_stopped(thread, &stopped, None)).await;
            return LostCompaction::Alone;
        }
        LostCompaction::AheadOfTurn
    }

    /// Lets go of a compaction lost with its node ([`Runner::compaction_lost`]):
    /// nothing of it is held any more, and nothing of the thread's own is
    /// said of it. Its last turn ended as it ended, and the record's turn
    /// waiting behind it is no turn of that compaction's: neither is stamped
    /// interrupted for it.
    ///
    /// - Still open as the hub last heard: stopped there, should it run on,
    ///   and closed here under how the thread's last turn did end (its start
    ///   never changed that). The mark of a cut stays on it (`Meta::Cut`):
    ///   the compaction may have ended while its node was away and its end
    ///   come after this, and it is then taken as that compaction's, never as
    ///   the end of the turn that runs by then.
    /// - Not open: its start never came. Its node may have run the whole of
    ///   it meanwhile, with its start and end still to come, so it is let go
    ///   a little after ([`Runner::on_standalone_lost_due`]).
    async fn close_lost_compaction(&mut self, node: &NodeId, thread: &ThreadId, view: &ThreadView, message: &str) {
        let held = self.compacting.get(thread).is_some_and(|compacting| compacting.message == message);
        if held {
            self.compacting.remove(thread);
        }
        // Open there, what is held for the thread is that compaction's.
        if held || view.turn_open {
            self.busy.remove(thread);
            self.handed.remove(thread);
            self.handed_over.remove(thread);
        }
        if !view.turn_open {
            self.standalone_lost_later(node, thread, message);
            return;
        }
        eprintln!("pill-hub: thread {thread}'s compaction is lost with its node; the thread is left as it was before it");
        self.carried_away.remove(thread);
        self.lost_compactions.insert(thread.clone(), view.started_seq);
        self.transcripts.set(thread, Meta::Cut(view.started_seq));
        self.transcripts.set(thread, Meta::Sent(String::new()));
        // Closed before its node is told, as every refusal is: what its node
        // said it runs there is this compaction. A turn waiting behind it is
        // served as the record's own, and lets go of this as it is handed.
        self.refuse_node_turn(thread, Some(view.started_seq));
        if !server_refuses(&self.record, thread, node).await {
            let id = format!("interrupt:{thread}:away:{}", view.started_seq);
            self.transcripts.send_after(node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
        }
        // Pieces its node wrote before are told as it comes back, and one
        // being written as this is set shows the turn open once more: closed
        // again until none does, or the turn waiting behind it would be
        // passed over as it is dispatched, with nothing to try it again.
        for _ in 0..LOST_CLOSES_MOST {
            self.transcripts.set(thread, Meta::Outcome { outcome: view.outcome.unwrap_or(TurnOutcome::Completed), error: view.error.clone() });
            self.transcripts.flush().await;
            if !self.transcripts.view(thread).is_some_and(|now| now.turn_open && now.started_seq == view.started_seq) {
                break;
            }
        }
    }

    /// A mark of a compaction lost with its node, told after it was let go
    /// ([`Runner::close_lost_compaction`]): written as its node came back, just
    /// ahead of the mark of its cut, it is told as any turn's is. Its end is
    /// accounted for and ends nothing, never the turn that waited behind it,
    /// nor lets go of that turn's refusal; a newer turn's start says it is
    /// over. True when it was that one's.
    pub(super) async fn lost_compaction_mark(&mut self, thread: &ThreadId, seq: u64, mark: &TurnMark) -> bool {
        match lost_mark(self.lost_compactions.get(thread).copied(), seq, mark) {
            LostMark::Not => false,
            LostMark::ItsStart => true,
            LostMark::NewerTurn => {
                self.lost_compactions.remove(thread);
                false
            }
            LostMark::ItsEnd => {
                self.lost_compactions.remove(thread);
                self.transcripts.set(thread, Meta::Told(seq));
                Box::pin(self.lift_late_ends_refusal(thread, seq, mark_turn(mark), true)).await;
                true
            }
        }
    }

    /// `view` of `thread` for a reconcile, the end of a compaction lost with
    /// its node accounted for where it is written and not told yet
    /// ([`Runner::lost_compaction_mark`]): it is no untold end of the turn
    /// that runs now.
    pub(super) fn past_lost_compaction(&self, thread: &ThreadId, view: ThreadView) -> ThreadView {
        let its_end = self.lost_compactions.get(thread) == Some(&view.started_seq) && !view.turn_open && view.ended_seq > view.started_seq.max(view.told_seq);
        if !its_end {
            return view;
        }
        self.transcripts.set(thread, Meta::Told(view.ended_seq));
        ThreadView { told_seq: view.ended_seq, ..view }
    }

    fn standalone_lost_later(&self, node: &NodeId, thread: &ThreadId, message: &str) {
        let wait = WORD_SETTLE.min(Duration::from_millis(self.config.node_away_ms));
        self.later(wait, Msg::StandaloneLostDue { node: node.clone(), thread: thread.clone(), message: message.to_owned() });
    }

    /// A standalone compaction its node came back without, never seen begun
    /// ([`Runner::compaction_lost`]), a little after: with nothing
    /// come of it, what its node is said to hold is let go, so a turn the
    /// node begins later is never taken for it. Nothing where it came after
    /// all or something else was handed since; its node gone again, its next
    /// return looks at it; pieces of the thread still on their way, looked at
    /// again once they are in.
    pub(super) fn on_standalone_lost_due(&mut self, node: &NodeId, thread: &ThreadId, message: &str) {
        let Some(view) = self.transcripts.view(thread) else { return };
        if standalone_message(&view.sent) != Some(message) || view.turn_open || self.compacting.contains_key(thread) || !self.outbox.connected(node) {
            return;
        }
        if !self.holds_all(thread, &view) {
            self.standalone_lost_later(node, thread, message);
            return;
        }
        eprintln!("pill-hub: thread {thread}'s idle compaction never began on its node; it is let go");
        self.transcripts.set(thread, Meta::Sent(String::new()));
        self.carried_away.remove(thread);
    }

    /// `thread.compact` was asked (`thread.compact_asked`): its next turn
    /// is compacted first, keeping its `handoff`. Asked while a turn of it
    /// runs or is handed, it is let go: the record refuses one then, so the
    /// turn started meanwhile. A standalone compaction is no turn of the
    /// record's, which takes the ask: kept, for the turn after it.
    pub(super) fn on_compact_asked(&mut self, thread: ThreadId, detail: &serde_json::Value) {
        let view = self.transcripts.view(&thread);
        let standalone = match self.compacting.get(&thread) {
            Some(compacting) => compacting.turn.is_none(),
            None => view.as_ref().is_some_and(|view| view.turn_open && standalone_message(&view.sent).is_some()),
        };
        let busy = self.busy.contains_key(&thread) || self.compacting.contains_key(&thread) || view.is_some_and(|view| view.turn_open);
        if busy && !standalone {
            eprintln!("pill-hub: thread {thread} was asked to compact while a turn of it started; the ask is let go");
            return;
        }
        let handoff = detail.get("handoff").and_then(serde_json::Value::as_str);
        self.compact_asked.insert(thread.clone(), compact_instructions(handoff));
        // A turn already wanted takes it now.
        self.compacted_in.remove(&thread);
    }

    /// The record is told the thread's context was compacted where it runs
    /// (`hub.thread_compacted`), once for the piece that says so.
    pub(super) async fn on_compacted(&mut self, thread: ThreadId, seq: u64, before_tokens: Option<u64>, after_tokens: Option<u64>, trigger: Option<String>, at: Millis) {
        // Its compacted session holds none of the files sent natively
        // before: their bytes and pages count no more (MM-2 P2-4).
        if let Some(held) = self.inline_spent.get_mut(&thread) {
            held.compacted();
        }
        // What the hub holds of its context in use is the after too, so
        // the turn's progress never tells the record the before again
        // until its node says otherwise.
        if let Some(after) = after_tokens {
            let limit = self.transcripts.view(&thread).and_then(|view| view.context_limit);
            self.transcripts.set(&thread, Meta::Context { used: Some(after), limit });
        }
        let id = format!("compacted:{thread}:{seq}");
        let command = Command::HubThreadCompacted(pill_proto::command::HubThreadCompacted { thread, seq, before_tokens, after_tokens, trigger, at });
        if let Err(err) = self.record.hub(id, command).await {
            eprintln!("pill-hub: a compaction could not be told to the record: {err:?}");
        }
    }

    /// Forgets what is kept of a thread's compactions.
    pub(super) fn forget_compactions(&mut self, thread: &ThreadId) {
        self.compacting.forget(thread);
        self.compacting_let_go.remove(thread);
        self.compact_asked.remove(thread);
        self.compacted_in.remove(thread);
        self.pre_expiry_tried_at.remove(thread);
        self.pre_expiry_again_at.remove(thread);
        self.wiki_compact_asked.remove(thread);
        self.pre_expiry_due.remove(thread);
        self.standalone_compacted.remove(thread);
        self.observed_cache_ttl.remove(thread);
        self.cache_ran.remove(thread);
        self.carried_away.remove(thread);
        self.lost_compactions.remove(thread);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cold(compact: pill_proto::Compact, cold_over: Option<u64>, used: Option<u64>, has_run: bool, idle: Option<Millis>) -> bool {
        let now: Millis = 10_000_000;
        cold_compact_due(&ColdCheck { compact, cold_over, used, has_run, last_active: idle.map(|idle| now - idle), now, boundary: COLD_BOUNDARY_MS })
    }

    #[test]
    fn a_cold_thread_over_its_mark_is_compacted_and_a_hot_one_never() {
        use pill_proto::Compact::*;
        assert!(cold(Auto, Some(50_000), Some(50_000), true, Some(COLD_BOUNDARY_MS + 1)), "at the mark, idle past the boundary");
        assert!(cold(Auto, Some(50_000), Some(90_000), true, Some(3_600_000)), "over the mark, idle an hour");
        assert!(!cold(Auto, Some(50_000), Some(90_000), true, Some(COLD_BOUNDARY_MS)), "idle exactly five minutes is hot");
        assert!(!cold(Auto, Some(50_000), Some(90_000), true, Some(COLD_BOUNDARY_MS - 1)), "under five minutes is hot");
        assert!(!cold(Auto, Some(50_000), Some(90_000), true, Some(0)), "just ran");
        assert!(!cold(Auto, Some(50_000), Some(49_999), true, Some(3_600_000)), "under the mark");
        assert!(!cold(Auto, None, Some(900_000), true, Some(3_600_000)), "no mark: never");
        assert!(!cold(Auto, Some(50_000), None, true, Some(3_600_000)), "no context known");
        assert!(!cold(Auto, Some(50_000), Some(90_000), false, Some(3_600_000)), "never ran");
        assert!(!cold(Auto, Some(50_000), Some(90_000), true, None), "never active");
        assert!(!cold(Ask, Some(50_000), Some(90_000), true, Some(3_600_000)), "a role that asks first");
        assert!(!cold(Never, Some(50_000), Some(90_000), true, Some(3_600_000)), "a role that never compacts");
    }

    /// The end of a compaction lost with its node is taken as that one's and
    /// no other's, by the order marks come in: the first end after it began,
    /// unless a newer turn's start came first, whose end is never swallowed.
    #[test]
    fn a_lost_compactions_late_end_is_told_from_every_other_mark() {
        let started = TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None };
        let ended = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
        let lost = Some(5);
        assert_eq!(lost_mark(None, 6, &ended), LostMark::Not, "none lost: a turn's own end");
        assert_eq!(lost_mark(None, 6, &started), LostMark::Not);
        assert_eq!(lost_mark(lost, 4, &ended), LostMark::Not, "the turn before it");
        assert_eq!(lost_mark(lost, 3, &started), LostMark::Not, "the turn before it");
        assert_eq!(lost_mark(lost, 5, &started), LostMark::ItsStart, "told again");
        assert_eq!(lost_mark(lost, 6, &ended), LostMark::ItsEnd, "come late");
        assert_eq!(lost_mark(lost, 9, &ended), LostMark::ItsEnd, "with pieces between");
        assert_eq!(lost_mark(lost, 7, &started), LostMark::NewerTurn, "that turn's end is its own");
    }

    #[test]
    fn only_harnesses_with_compact_are_compacted() {
        for harness in ["claude-code", "Claude Code", "claude", "codex"] {
            assert!(harness_compacts(harness), "{harness}");
        }
        for harness in ["opencode", "antigravity", "muse", "codex-security", "pi", ""] {
            assert!(!harness_compacts(harness), "{harness}");
        }
    }

    /// The prompt each admitted harness is sent (`/compact`, then what a
    /// turn order says to keep, as its node writes it) is one its own
    /// `/compact` takes: Codex's refuses any words after it, so it is told
    /// none; Claude Code's keeps them.
    #[test]
    fn each_harness_is_told_a_compact_its_own_command_takes() {
        let prompt = |turn: &pill_proto::wire::CompactTurn| match turn.instructions.as_deref() {
            Some(keep) => format!("/compact {keep}"),
            None => "/compact".to_owned(),
        };
        for harness in ["claude-code", "codex", "Claude Code", "codex-cli"] {
            assert!(harness_compacts(harness), "{harness}");
            let turn = compact_turn_for(harness, compact_instructions(Some("job_9 green")));
            let said = prompt(&turn);
            match pill_proto::api::harness_id(harness).as_str() {
                "codex" => assert_eq!(said, "/compact", "{harness}: Codex takes no words"),
                "claude-code" => assert_eq!(said, format!("/compact {CHECKPOINT} Handoff to keep: job_9 green"), "{harness}"),
                other => panic!("{other} admitted without a contract here"),
            }
        }
    }

    #[test]
    fn a_compaction_keeps_the_checklist_and_its_handoff() {
        assert_eq!(compact_instructions(None), CHECKPOINT);
        assert_eq!(compact_instructions(Some("  ")), CHECKPOINT);
        let said = compact_instructions(Some(" base 1a2b..3c4d, job_1 green "));
        assert!(said.starts_with(CHECKPOINT) && said.ends_with("Handoff to keep: base 1a2b..3c4d, job_1 green"), "{said}");
    }

    #[test]
    fn a_role_capped_at_200k_asks_its_harness_for_it_and_no_other_model() {
        assert_eq!(model_options_of(Some(pill_proto::ContextWindow::Cap200k)).get("contextWindow"), Some(&serde_json::json!("200k")));
        assert!(model_options_of(Some(pill_proto::ContextWindow::Default)).is_empty());
        assert!(model_options_of(None).is_empty());
    }

    #[test]
    fn last_active_is_the_later_of_its_last_piece_and_its_last_turns_end() {
        assert_eq!(later(None, None), None);
        assert_eq!(later(Some(100), None), Some(100));
        assert_eq!(later(None, Some(250)), Some(250));
        assert_eq!(later(Some(100), Some(250)), Some(250));
        assert_eq!(later(Some(300), Some(250)), Some(300));
    }
}
