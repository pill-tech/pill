//! Steers and orders: sending, keeping, folding and carrying them.

use super::*;

// A steer carries its words, channel and files; a stop only its ids. A
// thread keeps a handful at most, so the stop's spare room costs nothing
// worth a box on every steer.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum Order {
    /// A message into the turn that is running.
    Steer {
        id: String,
        thread: ThreadId,
        by: Actor,
        text: String,
        /// The roles, models or projects it tags, as the record checked them.
        mentions: Vec<pill_proto::TurnMention>,
        /// What the agent is told of them, read when the record took it.
        context: Option<String>,
        /// Only for the turn it was sent into (the registry's reminder, a
        /// lapsed lease, a claim taken from a thread with nothing in flight
        /// but that turn): a steer whose turn has ended is dropped, never
        /// folded into the thread's next message. Every other steer (a
        /// member's, an ask's answer, a wake) is durable, and is folded.
        ephemeral: bool,
        /// The channel it came in on, when a line brought it, and its files.
        channel: ChannelSteer,
        /// What its channel is shown once its turn has it (a read receipt):
        /// sent with its first frame, never again, and never for a steer
        /// folded before it went out.
        signal: Option<crate::channels::TurnSignal>,
    },
    /// Stop the running turn in place.
    Interrupt { id: String, thread: ThreadId },
}

/// A steer that went out to a node and is not answered yet.
#[derive(Clone, Debug)]
pub struct SentSteer {
    /// The message's id, as the record named it.
    pub id: String,
    pub thread: ThreadId,
    pub text: String,
    pub mentions: Vec<pill_proto::TurnMention>,
    pub by: Actor,
    pub ephemeral: bool,
    /// Its channel and its files as they came, never as sent: a steer the
    /// node hands back is folded with its own words and files, so the turn
    /// that takes it describes each file once.
    pub channel: ChannelSteer,
}

/// What a steer that came in on a line carries of it: the channel, the
/// provider's id, who sent it there and in which group, what it was, and
/// the files it came with, as the record stored them. Empty for every
/// other steer. The same for every line, built in or a member's own.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ChannelSteer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from: Option<pill_proto::ChannelAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_group: Option<String>,
    #[serde(default, skip_serializing_if = "pill_proto::InboundEvent::is_message")]
    pub via_event: pill_proto::InboundEvent,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<pill_proto::AttachmentMeta>,
    /// It is a contact's, on the owner's own assistant thread, which still
    /// answers him, or only tells that a file of a member's was opened
    /// (`opened_file`): the turn's channel (`turn_via`) stays as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_reply: bool,
    /// The message it answers there, and a preview of what that said
    /// ([`QueuedMessage::via_reply_to`]), for a single message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_reply_to_text: Option<String>,
    /// Each of several messages it joins, apart ([`QueuedMessage::via_parts`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub via_parts: Vec<pill_proto::ChannelMessagePart>,
    /// The name the line showed for its sender, as the provider gave it
    /// ([`QueuedMessage::via_from_name`]): never one the record resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via_from_name: Option<String>,
    /// Nothing proves who sent it ([`QueuedMessage::via_unproven`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub via_unproven: bool,
    /// The routine whose run it is (invariant 9), as its event said
    /// (`routine`): a steer the record marked keeps that mark when it misses
    /// its turn and is folded back or carried on, whoever sent it and
    /// whatever turn the thread runs by then ([`SteerFolded::from_routine`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routine: Option<pill_proto::RoutineId>,
    /// The workspace routine that held the thread that sent it off every
    /// channel as it did, as its event said (`sender_hold`,
    /// [`QueuedMessage::sender_hold`]): kept when it misses its turn, so the
    /// turn that takes it is held, whoever else's words it is folded with
    /// and whatever a member let go of meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sender_hold: Option<pill_proto::RoutineId>,
    /// It was sent with the hub's local key alone while a device was paired,
    /// as its event said (`local_key`, [`QueuedMessage::local_key`]): kept
    /// when it misses its turn, so folded back it is no more than it was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub local_key: bool,
    /// Whether `thread.send_attached` wrote it, as its event said
    /// (`attached`, [`QueuedMessage::attached`]): None from an older record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attached: Option<bool>,
    /// It only tells that a released message's file was opened, as its
    /// event said (`opened_file`, [`QueuedMessage::opened_file`]): kept when
    /// it misses its turn, or it would come back as its sender's own words.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub opened_file: bool,
    /// When it was sent: its event's time, so one that reaches its turn late
    /// (its node away), or misses it and waits in the queue, is still told
    /// as sent then ([`SteerFolded::sent_at`]). None from an older hub.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<Millis>,
}

impl ChannelSteer {
    /// As a steer's event says it: each field read on its own, so one the
    /// hub cannot read loses only itself.
    pub fn of_detail(detail: &serde_json::Value) -> ChannelSteer {
        let field = |name: &str| detail.get(name).cloned().unwrap_or(serde_json::Value::Null);
        ChannelSteer {
            via: field("via").as_str().map(str::trim).filter(|via| !via.is_empty()).map(str::to_owned),
            via_id: field("via_id").as_str().map(str::to_owned),
            via_from: serde_json::from_value(field("via_from")).ok(),
            via_group: field("via_group").as_str().map(str::to_owned),
            via_event: serde_json::from_value(field("via_event")).unwrap_or_default(),
            attachments: serde_json::from_value(field("attachments")).unwrap_or_default(),
            keeps_reply: false,
            via_reply_to: field("via_reply_to").as_str().map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned),
            via_reply_to_text: field("via_reply_to_text").as_str().and_then(pill_proto::preview_of),
            via_parts: pill_proto::cleaned_parts(serde_json::from_value(field("via_parts")).unwrap_or_default()),
            // Made safe as the record keeps it: a stranger's own words.
            via_unproven: detail.get("via_unproven").and_then(serde_json::Value::as_bool).unwrap_or(false),
            via_from_name: field("via_from_name").as_str().map(|name| pill_proto::untrusted(name, pill_proto::GROUP_MEMBER_NAME_MOST)).filter(|name| !name.is_empty()),
            routine: Self::routine_of(detail),
            sender_hold: serde_json::from_value(field("sender_hold")).ok(),
            local_key: detail.get("local_key").and_then(serde_json::Value::as_bool).unwrap_or(false),
            attached: detail.get("attached").and_then(serde_json::Value::as_bool),
            opened_file: detail.get("opened_file").and_then(serde_json::Value::as_bool).unwrap_or(false),
            sent_at: detail.get("sent_at").and_then(serde_json::Value::as_i64).filter(|at| *at > 0),
        }
    }

    /// The routine an event's detail says its steer is the run of
    /// (`routine`), if it names one.
    pub fn routine_of(detail: &serde_json::Value) -> Option<pill_proto::RoutineId> {
        detail.get("routine").and_then(serde_json::Value::as_str).and_then(|routine| pill_proto::RoutineId::parse(routine).ok())
    }

    /// A steer that no line brought: what the hub, a routine, another
    /// thread or the member in the app sent, with its files or none (a
    /// member's `thread.send_attached` steer carries files the hub keeps,
    /// and is the member's own all the same).
    pub fn is_plain(&self) -> bool {
        self.via.is_none()
    }

    /// The steer as a message of the thread's, for what is worked out from
    /// one: its channel's note, its signal, its files' routing.
    pub fn message(&self, id: &str, text: &str, by: &Actor, at: Millis, mentions: Vec<pill_proto::TurnMention>) -> QueuedMessage {
        QueuedMessage {
            id: id.to_owned(),
            text: text.to_owned(),
            by: by.clone(),
            at,
            via: self.via.clone(),
            via_id: self.via_id.clone(),
            via_from: self.via_from.clone(),
            via_group: self.via_group.clone(),
            via_event: self.via_event,
            attachments: self.attachments.clone(),
            mentions,
            via_reply_to: self.via_reply_to.clone(),
            via_reply_to_text: self.via_reply_to_text.clone(),
            via_parts: self.via_parts.clone(),
            from_routine: self.routine.clone(),
            via_unproven: self.via_unproven,
            via_from_name: self.via_from_name.clone(),
            job_ended: Vec::new(),
            execution_target: None,
            directed_by: None,
            local_key: self.local_key,
            attached: self.attached,
            opened_file: self.opened_file,
            coalesced_ids: Vec::new(),
            coalesced_from: Vec::new(),
            sender_hold: self.sender_hold.clone(),
            in_transcript: false,
        }
    }
}

/// A carry-on (`again`) a routine's folded steer joins is that run's
/// (invariant 9), and one sent with the hub's local key alone stays so
/// ([`QueuedMessage::local_key`]), as one a held thread sent stays that
/// ([`QueuedMessage::sender_hold`]), as the record keeps a joined message's
/// marks (`keep_routine_mark`), so the record is told so if it is put back
/// ([`Runner::keep_carry_on`]).
pub(super) fn keep_routine(message: &mut QueuedMessage, channel: &ChannelSteer) {
    if message.from_routine.is_none() {
        message.from_routine = channel.routine.clone();
    }
    if message.sender_hold.is_none() {
        message.sender_hold = channel.sender_hold.clone();
    }
    message.local_key |= channel.local_key;
}

/// A durable steer whose turn was gone before it reached it: its words,
/// its tags, who sent it, its message's id, and its channel and files.
#[derive(Clone, Debug)]
pub(crate) struct Late {
    pub text: String,
    pub mentions: Vec<pill_proto::TurnMention>,
    pub by: Actor,
    pub id: String,
    pub channel: ChannelSteer,
}

impl Late {
    /// A steer that is to go into the thread's next message if it misses
    /// its turn: any but one only for its turn. None for a stop.
    pub fn of(order: Order) -> Option<Late> {
        match order {
            Order::Steer { text, mentions, by, ephemeral: false, id, channel, .. } => Some(Late { text, mentions, by, id, channel }),
            _ => None,
        }
    }

    /// A steer the node could not take, as it was sent.
    pub fn of_sent(sent: SentSteer) -> Option<Late> {
        (!sent.ephemeral).then_some(Late { text: sent.text, mentions: sent.mentions, by: sent.by, id: sent.id, channel: sent.channel })
    }

    /// Whose words it holds ([`Folded`]): its sender's, or the hub's where
    /// it only tells that a member's file was opened, as
    /// [`QueuedMessage::word`] says of a queued one.
    pub(super) fn word(&self) -> &Actor {
        match &self.by {
            Actor::Member { .. } if self.channel.opened_file => &Actor::Hub,
            by => by,
        }
    }

    /// What goes with others of it into one folded message: who sent it
    /// and where, when a line brought it or someone outside sent it. None
    /// for the rest, which fold together as before.
    pub(super) fn provenance(&self) -> Option<Provenance> {
        if self.channel.is_plain() && !matches!(self.by, Actor::Outside { .. }) {
            return None;
        }
        Some((self.by.clone(), self.channel.via.clone(), self.channel.via_from.clone(), self.channel.via_group.clone(), self.channel.via_unproven))
    }
}

/// Who sent a steer, and on which line, from whom there, in which group and
/// whether nothing proves it: steers alike in all of it fold into one message.
pub(super) type Provenance = (Actor, Option<String>, Option<pill_proto::ChannelAddress>, Option<String>, bool);

/// Steers folded into one message: consecutive ones of the same provenance.
#[derive(Clone, Debug)]
pub(super) struct FoldRun {
    pub(super) ids: Vec<String>,
    pub(super) text: String,
    pub(super) by: Actor,
    pub(super) mentions: Vec<pill_proto::TurnMention>,
    pub(super) channel: ChannelSteer,
    /// Steers of a member's own in the app among them: he is told they
    /// did not reach their turn.
    pub(super) members: usize,
    /// No line brought them and nobody outside sent them.
    pub(super) plain: bool,
    /// One of them is the word of someone other than the hub
    /// ([`Late::word`]): folded into the hub's own words, its summary says a
    /// queued message is in it ([`Runner::again_steered`]).
    pub(super) others: bool,
    /// Whose words they are: a stretch told as one sender's ([`plain_by`])
    /// may hold several's, and its agent is told so.
    pub(super) folded: Folded,
    /// Each steer's words apart, with whose they are and when they were
    /// sent: what is joined onto several threads' messages taken together
    /// says so of each ([`Runner::joined_words`]).
    pub(super) said: Vec<(Actor, Option<Millis>, String)>,
    /// Each message a line brought among them, apart, oldest first: kept
    /// on the folded message once there are two or more.
    pub(super) parts: Vec<pill_proto::ChannelMessagePart>,
}

/// A stretch of steers that did not reach their turn as the record is
/// asked to queue it (`hub.steer_folded`), behind `after`, in order
/// ([`Runner::fold`], or [`Runner::queue_returned`] for one its node handed
/// back): its words, its sender and tags, and what its channel line said,
/// as it came: the channel and sender there, what it answers and each
/// message it joins, its files, whose run it was, when it was sent and
/// whether `thread.send_attached` wrote it.
pub(super) fn late_folded(thread: &ThreadId, run: &FoldRun, after: Option<String>) -> SteerFolded {
    // Every field of the line named: one a steer gains is decided here,
    // never dropped unseen. Whether its words keep a reply is the runner's
    // alone, as before.
    let ChannelSteer { via, via_id, via_from, via_group, via_event, attachments, keeps_reply: _, via_reply_to, via_reply_to_text, via_parts, via_from_name, via_unproven, routine, sender_hold, local_key, attached, opened_file, sent_at } = run.channel.clone();
    SteerFolded {
        thread: thread.clone(),
        text: run.text.clone(),
        by: run.by.clone(),
        mentions: run.mentions.clone(),
        after,
        via,
        via_id,
        via_from,
        via_group,
        via_event,
        attachments,
        front: false,
        failed: false,
        via_reply_to,
        via_reply_to_text,
        via_parts,
        via_unproven,
        via_from_name,
        from_routine: routine,
        local_key,
        attached,
        opened_file,
        coalesced_ids: Vec::new(),
        coalesced_from: Vec::new(),
        sent_at,
        sender_hold,
        in_transcript: false,
    }
}

/// [`Runner::awaits_resend`] of a durable steer that went out, from the
/// node that runs its thread now (`runner`), the node and connection it
/// went out on this run of the hub (`sent_on`), the node it last went out
/// to as kept on disk (`kept_node`), and each node's present connection.
pub(super) fn awaits_resend_on(runner: Option<&NodeId>, sent_on: Option<&(NodeId, u64)>, kept_node: Option<&NodeId>, connection: impl Fn(&NodeId) -> Option<u64>) -> bool {
    match (sent_on, kept_node) {
        (Some((sent_node, sent_conn)), _) => runner == Some(sent_node) && connection(sent_node) != Some(*sent_conn),
        // Sent before the hub started: sent again when its node is back,
        // if the thread still runs there.
        (None, Some(sent_node)) => runner == Some(sent_node),
        // Written down by a hub from before it kept the node: as before,
        // sent again when the thread's node is back.
        (None, None) => true,
    }
}

/// The node an order kept in `kept` last went out to, as far as the hub
/// knows: the one it went out on this run of the hub (`sent_on`), else the
/// one kept on disk (`kept_node`). None for one never sent, or one a hub
/// from before wrote down without its node.
pub(super) fn sent_node_of<'a>(sent_on: Option<&'a (NodeId, u64)>, kept_node: Option<&'a NodeId>) -> Option<&'a NodeId> {
    sent_on.map(|(node, _)| node).or(kept_node)
}

/// Whether an order that went out went to a known node other than `target`
/// (the node that runs its thread now, or the one it would be sent to).
/// That node never hands it back to the thread's node now, and the
/// thread's node never saw it: it is never sent there again as one sent,
/// nor does it hold back what came after it. One with no known node (from
/// a hub before the node was kept) is not: it goes as it always did.
pub(super) fn sent_elsewhere(sent_on: Option<&(NodeId, u64)>, kept_node: Option<&NodeId>, target: Option<&NodeId>) -> bool {
    sent_node_of(sent_on, kept_node).is_some_and(|sent| target != Some(sent))
}

/// Whether a durable steer that went out, unanswered when its thread is
/// archived, stays kept for its node's answer: only when that node (`sent`)
/// is known, still runs the thread, is connected now, and the thread has no
/// cloud sandbox about to be torn down with it (`sandbox_bound`). Then the
/// node answers it, in order, before it archives the thread; any other
/// would wait for an answer that never comes.
pub(super) fn answered_after_archive(sent: Option<&NodeId>, runner: Option<&NodeId>, connected: impl Fn(&NodeId) -> bool, sandbox_bound: bool) -> bool {
    !sandbox_bound && sent.is_some_and(|sent| runner == Some(sent) && connected(sent))
}

/// The ids of the steers of `steers` the member is told of when nothing
/// takes them in an archived thread: all but the hub's own word
/// ([`Late::word`]), whoever else sent them (a member, a line, an agent, a
/// routine).
pub(super) fn told_ids(steers: &[Late]) -> Vec<&str> {
    steers.iter().filter(|late| !late.word().is_hub()).map(|late| late.id.as_str()).collect()
}

/// What was archived of a thread let go of, as a notice names it: the
/// thread, or its project while the thread itself (`state`; None: it is
/// gone) is not archived.
pub(super) fn archived_what(state: Option<ThreadState>) -> &'static str {
    match state {
        Some(state) if state != ThreadState::Archived => "its project",
        _ => "the thread",
    }
}

/// What the member is told of `count` messages that missed their turn in
/// `thread` after `what` ([`archived_what`]) was archived
/// ([`Runner::fold_archived`]).
pub(super) fn archived_notice(thread: &ThreadId, count: usize, what: &str) -> String {
    format!(
        "{} sent into a turn of thread {thread} did not reach it before {what} was archived; {} not delivered.",
        if count == 1 { "A message" } else { "Messages" },
        if count == 1 { "it was" } else { "they were" },
    )
}

/// What the member is told of `count` messages sent into a turn of
/// `thread` that never answered for them before `what` was archived
/// ([`Runner::discard_kept_archived`]): they may or may not have reached it.
pub(super) fn archived_unanswered_notice(thread: &ThreadId, count: usize, what: &str) -> String {
    format!(
        "{} into a turn of thread {thread} may not have reached it before {what} was archived.",
        if count == 1 { "A message sent" } else { "Messages sent" },
    )
}

/// Splits steers into runs that fold into one message each, in order: one
/// for each stretch from the same sender on the same line and conversation,
/// and one for each stretch no line brought (the member's own in the app,
/// the hub's, a routine's, a thread's), as all of those were folded before.
/// The word that a file was opened is always a message of its own: never
/// told as part of what its sender wrote, nor the other way round.
pub(super) fn fold_runs(steers: Vec<Late>, at: Millis) -> Vec<FoldRun> {
    let mut runs: Vec<(Option<Provenance>, FoldRun)> = Vec::new();
    for late in steers {
        let key = late.provenance();
        let same = runs.last().is_some_and(|(last, run)| *last == key && !run.channel.opened_file) && !late.channel.opened_file;
        if !same {
            // A plain stretch starts as its first sender's ([`plain_by`]).
            let by = key.as_ref().map(|key| key.0.clone()).unwrap_or_else(|| late.by.clone());
            let run = FoldRun {
                ids: Vec::new(),
                text: String::new(),
                by,
                mentions: Vec::new(),
                channel: ChannelSteer { via: late.channel.via.clone(), via_from: late.channel.via_from.clone(), via_group: late.channel.via_group.clone(), via_from_name: late.channel.via_from_name.clone(), via_unproven: late.channel.via_unproven, opened_file: late.channel.opened_file, ..ChannelSteer::default() },
                members: 0,
                plain: key.is_none(),
                others: false,
                folded: Folded::default(),
                said: Vec::new(),
                parts: Vec::new(),
            };
            runs.push((key, run));
        }
        let Some((_, run)) = runs.last_mut() else { continue };
        // Each message a line brought kept apart: with its own id and what
        // it answers, or the parts it was already.
        if run.channel.via.is_some() {
            let own = match late.channel.via_parts.is_empty() {
                true => vec![pill_proto::ChannelMessagePart::of(&late.text, late.channel.via_id.as_deref(), late.channel.via_reply_to.as_deref(), late.channel.via_reply_to_text.as_deref(), late.channel.via_event, at)],
                false => late.channel.via_parts.clone(),
            };
            run.parts = pill_proto::joined_parts(std::mem::take(&mut run.parts), own);
        }
        run.folded.join(late.word());
        run.others |= !late.word().is_hub();
        if !late.text.trim().is_empty() {
            if !run.text.is_empty() {
                run.text.push_str("\n\n");
            }
            run.text.push_str(&late.text);
            run.said.push((late.word().clone(), late.channel.sent_at, late.text.clone()));
        }
        run.ids.push(late.id);
        merge_tags(&mut run.mentions, &late.mentions);
        if run.plain {
            if matches!(late.by, Actor::Member { .. }) {
                run.members += 1;
            }
            run.by = plain_by(&run.by, &late.by);
        }
        // The newest message's id stands for them; a message among them
        // makes them one, else they are what the last one was.
        if late.channel.via_id.is_some() {
            run.channel.via_id = late.channel.via_id.clone();
        }
        // The name the line showed last for their sender stands for them,
        // as the record's queue keeps it (`coalesce_after`).
        if late.channel.via_from_name.is_some() {
            run.channel.via_from_name = late.channel.via_from_name.clone();
        }
        if run.ids.len() == 1 || !run.channel.via_event.is_message() {
            run.channel.via_event = late.channel.via_event;
        }
        run.channel.attachments.extend(late.channel.attachments);
        // A routine's steer among them makes them that run's (invariant 9),
        // as the record's queue keeps a joined message's mark
        // (`keep_routine_mark`): a member's or another sender's words beside
        // it never take the mark away.
        if run.channel.routine.is_none() {
            run.channel.routine = late.channel.routine;
        }
        // Nor the hold the thread that sent one was under, whoever they are
        // all said to be from ([`plain_by`]).
        if run.channel.sender_hold.is_none() {
            run.channel.sender_hold = late.channel.sender_hold;
        }
        // Nor does it take away that one was sent with the local key alone.
        run.channel.local_key |= late.channel.local_key;
        // Several are told as sent when the first of them was: what they
        // say is at least that old.
        run.channel.sent_at = match (run.channel.sent_at, late.channel.sent_at) {
            (Some(first), Some(then)) => Some(first.min(then)),
            (first, then) => first.or(then),
        };
        // Whether `thread.send_attached` wrote it: one steer alone keeps
        // what it was; several joined are so only when each was, else their
        // words are read as typed (fail closed).
        run.channel.attached = match run.ids.len() {
            1 => late.channel.attached,
            _ => pill_proto::joined_attached(run.channel.attached, late.channel.attached),
        };
    }
    // One message alone keeps what it answers on itself; several keep it
    // on each part, as the record's queue does.
    for (_, run) in &mut runs {
        let mut parts = std::mem::take(&mut run.parts);
        if parts.len() >= 2 {
            run.channel.via_parts = parts;
        } else if let Some(one) = parts.pop() {
            run.channel.via_reply_to = one.reply_to;
            run.channel.via_reply_to_text = one.reply_to_text;
        }
    }
    runs.into_iter().map(|(_, run)| run).collect()
}

/// Who a plain stretch of folded steers is from, once `next` joins it: its
/// one sender while they all have the same one, so a member's, a routine's
/// or another thread's late steer keeps who sent it and is never told as
/// the system's; a member's once a member sent any of them (its turn then
/// waits for a person, as before); else, senders mixed, the hub's.
pub(super) fn plain_by(was: &Actor, next: &Actor) -> Actor {
    match (was, next) {
        _ if was == next => was.clone(),
        (Actor::Member { .. }, _) => was.clone(),
        (_, Actor::Member { .. }) => next.clone(),
        _ => Actor::Hub,
    }
}

/// Steers kept for a turn taken up again: those no line brought that come
/// first, which go into its carry-on as before, and every one from the
/// first a line brought (or someone outside sent) on, in order, which keep
/// their provenance and files in a message of their own.
pub(super) fn split_plain(steers: Vec<Late>) -> (Vec<Late>, Vec<Late>) {
    let at = steers.iter().position(|late| late.provenance().is_some()).unwrap_or(steers.len());
    let mut plain = steers;
    let rest = plain.split_off(at);
    (plain, rest)
}

/// How many `thread.steered` events the hub reads at a time as it starts.
const STEERS_AT_START_BATCH: usize = 256;

/// Events taken with no steer among them, past what was written down of
/// how far steers were taken, before that is written again: a hub that
/// starts again then reads only a short tail of the history.
const STEER_CURSOR_EVERY: u64 = 512;

/// Tries a read of the record at start gets before it is given up on.
const STEERS_AT_START_TRIES: u32 = 3;

/// How far the runner took the record's `thread.steered` events, and what
/// is written down of it ([`crate::orders::PendingOrders::steers_through`]).
#[derive(Debug, Default)]
pub(crate) struct SteerCursor {
    /// Whether it is written down as steers are taken: only once the start
    /// took what the hub before never got to, so it never moves past one
    /// not taken yet. Never, for a run whose start could not read them.
    pub writes: bool,
    /// The last event the start took again: one heard as it happens at or
    /// below it was taken there, and is not taken twice.
    pub replayed: u64,
    /// The last event's number written down.
    pub written: u64,
    /// While the start takes them again: no node has been welcomed by the
    /// runner yet (what it reads is unknown), so nothing is sent; a steer
    /// for a turn that runs is kept for its node's return.
    pub replaying: bool,
}

/// Tests only (builds with debug assertions): while `path` exists, wait,
/// at most 20 seconds, so a test can have a node welcomed while the hub
/// starts. Nothing there, it returns at once.
#[cfg(debug_assertions)]
async fn paused_while_exists(path: &std::path::Path) {
    let until = tokio::time::Instant::now() + Duration::from_secs(20);
    while path.exists() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// In a hub's data folder, tests only: while it is there, the hub's start
/// waits before it takes the steers the hub before never got to.
pub const STEERS_AT_START_PAUSE: &str = "test-pause-steers-at-start";

/// Whether a steer the record accepted is only for its turn. A record from
/// before it said so marks only the registry's reminder that way.
pub(super) fn ephemeral_of(detail: &serde_json::Value) -> bool {
    detail["ephemeral"].as_bool().unwrap_or_else(|| detail["kind"].as_str() == Some("registry_nudge"))
}

/// The summary of what a Sidebar Page sends a thread.
pub(super) const PAGE_SENT: &str = "Sent via a view";

/// The summary of what a routine sends a thread.
pub(super) const ROUTINE_RAN: &str = "Routine ran";

pub(super) use pill_proto::transcript::SELF_SENT;

/// The summary of a carry-on of the hub's that holds someone else's words
/// folded into it ([`Runner::again_steered`]).
pub(super) const RESUMED_WITH_QUEUED: &str = "Thread was resumed with queued message";

/// The summary of a message of the hub's that the record queued for a
/// thread with someone else's words folded into it, no carry-on: what a
/// turn under way was not told in time ([`Runner::again_steered`]).
pub(super) const QUEUED_MIXED: &str = "System update with queued message";

/// Whose words a queued message holds, each sender once, in the order
/// they came: the hub's own (a carry-on's note) among them. Noted for a
/// message folded from more than one sender's words, or from someone
/// else's into the hub's ([`Runner::again_steered`]), so its agent is told
/// who wrote what is in it ([`sender_message_context`]), never one
/// sender's name over another's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folded {
    pub(super) senders: Vec<Actor>,
}

impl Folded {
    /// The words of these senders.
    pub(crate) fn of<'a>(senders: impl IntoIterator<Item = &'a Actor>) -> Folded {
        let mut folded = Folded::default();
        for by in senders {
            folded.join(by);
        }
        folded
    }

    /// `by`'s words join them.
    pub(super) fn join(&mut self, by: &Actor) {
        if !self.senders.contains(by) {
            self.senders.push(by.clone());
        }
    }

    /// The words of another folded message join them.
    pub(super) fn join_all(&mut self, other: &Folded) {
        for by in &other.senders {
            self.join(by);
        }
    }

    /// More than one sender's words.
    pub(super) fn mixed(&self) -> bool {
        self.senders.len() > 1
    }

    /// A member's words among them.
    pub(super) fn has_member(&self) -> bool {
        self.senders.iter().any(|by| matches!(by, Actor::Member { .. }))
    }

    /// The hub's own words among them.
    pub(super) fn has_hub(&self) -> bool {
        self.senders.iter().any(Actor::is_hub)
    }

    /// Words of someone neither a member nor the hub among them: another
    /// agent's, a routine's, a view's, someone outside's.
    pub(super) fn has_other(&self) -> bool {
        self.senders.iter().any(|by| !matches!(by, Actor::Member { .. } | Actor::Hub))
    }
}

/// Words of others (`words`) join a message posted `by` a member that only
/// told a file of his was opened (`opened_file`): his own among them make it
/// his message, as any other of his; anyone else's leave it the hub's word,
/// so it never comes to carry his.
pub(super) fn words_join(opened_file: &mut bool, by: &mut Actor, words: &Folded) {
    if !*opened_file || !matches!(by, Actor::Member { .. }) {
        return;
    }
    if let Some(member) = words.senders.iter().find(|by| matches!(by, Actor::Member { .. })) {
        *by = member.clone();
        *opened_file = false;
    }
}

/// Whose a carry-on is once `run` goes into it ([`Runner::carry`]): a
/// member's where one of his is among what no line brought it, as before,
/// never for the word that a file of his was opened, which is the hub's.
pub(super) fn carried_by(message: &mut QueuedMessage, run: &FoldRun) {
    words_join(&mut message.opened_file, &mut message.by, &run.folded);
    if matches!(run.by, Actor::Member { .. }) && !run.channel.opened_file && !matches!(message.by, Actor::Member { .. }) && message.via.is_none() {
        message.by = run.by.clone();
    }
}

/// A run again the transcript shows already
/// ([`QueuedMessage::in_transcript`]) is shown anew once `run`'s words or
/// files go into it: they are shown nowhere else.
pub(super) fn joined_anew(message: &mut QueuedMessage, run: &FoldRun) {
    message.in_transcript &= run.text.is_empty() && run.channel.attachments.is_empty();
}

/// What is noted for a queued message ([`Runner::again_steered`]): the
/// summary a message of the hub's with someone else's words folded into it
/// is shown under ([`steered_from`]), and whose words it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Steered {
    pub summary: Option<&'static str>,
    pub folded: Folded,
    /// What it says of claims taken that was told only for its turn
    /// ([`is_turns_revocation`]), each as it was told: the same words told
    /// durably read no differently. Kept on disk with a message its harness
    /// never read; what is not noted here reads as told durably.
    pub turn_words: Vec<String>,
}

/// What [`Runner::again_steered`] holds: by thread, by message id, what is
/// noted for a message with someone else's words folded into it.
pub(crate) type SteeredIds = HashMap<ThreadId, HashMap<String, Steered>>;

/// The summary noted for the message `id` of `thread`'s.
pub(super) fn steered_of(steered: &SteeredIds, thread: &ThreadId, id: &str) -> Option<&'static str> {
    steered.get(thread).and_then(|ids| ids.get(id)).and_then(|noted| noted.summary)
}

/// [`Runner::holds_others`], of what is noted in `steered`.
pub(super) fn others_held(steered: &SteeredIds, thread: &ThreadId, message: &QueuedMessage) -> bool {
    !message.word().is_hub() || steered_of(steered, thread, &message.id).is_some()
}

/// All that is noted for the message `id` of `thread`'s.
pub(super) fn steered_noted<'a>(steered: &'a SteeredIds, thread: &ThreadId, id: &str) -> Option<&'a Steered> {
    steered.get(thread).and_then(|ids| ids.get(id))
}

/// Notes `summary` for the message `id` of `thread`'s, and only for it;
/// whose words it holds stays as noted. The runner notes all of it at once
/// ([`steered_put`]); the tests note a summary alone.
#[cfg(test)]
pub(super) fn steered_set(steered: &mut SteeredIds, thread: &ThreadId, id: &str, summary: &'static str) {
    steered.entry(thread.clone()).or_default().entry(id.to_owned()).or_default().summary = Some(summary);
}

/// Notes all of `noted` for the message `id` of `thread`'s, in place of
/// what was; nothing worth noting forgets it.
pub(super) fn steered_put(steered: &mut SteeredIds, thread: &ThreadId, id: &str, noted: Steered) {
    if noted.summary.is_none() && !noted.folded.mixed() && noted.turn_words.is_empty() {
        steered_clear(steered, thread, id);
        return;
    }
    steered.entry(thread.clone()).or_default().insert(id.to_owned(), noted);
}

/// Forgets what was noted for the message `id` of `thread`'s, and returns
/// it; the thread's entry goes with its last. Another message of the
/// thread's keeps what was noted for it.
pub(super) fn steered_clear(steered: &mut SteeredIds, thread: &ThreadId, id: &str) -> Option<Steered> {
    let ids = steered.get_mut(thread)?;
    let was = ids.remove(id);
    if ids.is_empty() {
        steered.remove(thread);
    }
    was
}

/// What was noted for the message `from` goes with it to the id it waits
/// under now, `to`.
pub(super) fn steered_move(steered: &mut SteeredIds, thread: &ThreadId, from: &str, to: &str) {
    if from == to {
        return;
    }
    if let Some(noted) = steered_clear(steered, thread, from) {
        steered.entry(thread.clone()).or_default().insert(to.to_owned(), noted);
    }
}

/// Keeps what was noted for the messages of `thread`'s that may still be
/// run (`live`), and forgets the rest.
pub(super) fn steered_keep(steered: &mut SteeredIds, thread: &ThreadId, live: impl Fn(&str) -> bool) {
    let Some(ids) = steered.get_mut(thread) else { return };
    ids.retain(|id, _| live(id));
    if ids.is_empty() {
        steered.remove(thread);
    }
}

/// The message what is folded into a running turn goes behind
/// ([`SteerFolded::after`]): the one its node was handed for this very
/// turn (`sent`, named for `turn`), whether the turn is open there or not
/// (a held turn's stop ends it with nothing open and nothing handed, its
/// message long gone from the queue); else, while the turn waits to be
/// handed, the head of its queue (`head`), which it is to take. A turn
/// open on its node whose message was kept before turns were kept with it
/// goes behind that message too. A compaction of the hub's own handed ahead
/// of the turn's message is in no queue, and that message has not gone out:
/// it is the head still, whether the compaction is open there or not.
pub(super) fn fold_after(sent: &str, turn: Option<&str>, open: bool, head: Option<&str>) -> Option<String> {
    let (sent_turn, message) = sent_parts(sent);
    let this_turn = sent_turn.is_some() && sent_turn == turn;
    if message.starts_with(COMPACT_MESSAGE) {
        return head.map(str::to_owned);
    }
    if (open || this_turn) && !message.is_empty() {
        return Some(message.to_owned());
    }
    if open {
        return None;
    }
    head.map(str::to_owned)
}

/// Whether a running turn whose thread no node holds now was handed to one
/// already: open there (`open`), handed on this run of the hub (`handed`),
/// or its message written down as handed for this very turn (`sent`, named
/// for `running`); one written down before turns were named with it counts
/// while it is no longer first in the queue (`head`). Its message left the
/// queue when it was handed: what is first there now is a later message.
/// None of these, it was never handed, and the head is its own message.
pub(super) fn already_handed(sent: &str, running: Option<&str>, open: bool, handed: bool, head: Option<&str>) -> bool {
    let (sent_turn, message) = sent_parts(sent);
    open || handed || (sent_turn.is_some() && sent_turn == running) || (sent_turn.is_none() && !message.is_empty() && head != Some(message))
}

/// What a stop found the turn it was asked for was to run, read as the stop
/// is told, before anything the hub held for the turn is let go
/// ([`Runner::note_stopped_take`]): the head of the queue then may be a later
/// message's by the time the stop is settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StoppedTake {
    pub turn: String,
    /// Its message, still in the thread's queue ([`queued_for_turn`]). None
    /// where its node has it already, or it was the hub's own run again.
    pub message: Option<String>,
    /// The stop is of the turn where it runs, not of its message: its machine
    /// was turned off, its project moved. The message stays, to run elsewhere,
    /// unless someone then stops the turn itself.
    pub turn_alone: bool,
}

/// The message a turn was last prepared to be sent with
/// ([`Runner::prepare_dispatch`]), kept while the turn runs: what the turn
/// takes, wherever it waits (for a lease, its sign-in, a node, a sandbox) and
/// whatever is moved or put ahead of that message meanwhile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedTake {
    pub turn: String,
    pub message: String,
}

/// The message of `row`'s running turn that still waits in its queue: the
/// one its node was handed for this very turn (`sent`) and has not answered
/// for, else the one the hub prepared the turn with (`prepared`), else the
/// one the record was told it took, else, while the record was told nothing
/// (`turn_unsaid`), the queue's head. None once its node has it, or it was
/// taken off the queue, whatever heads the queue then: that is a later
/// message, for a later turn. None too for a turn the hub runs again
/// (`carried`): its carry-on is in no queue, and the head waits behind it.
pub(super) fn queued_for_turn(row: &Thread, sent: &str, prepared: Option<&str>, carried: bool) -> Option<String> {
    let turn = row.turn.as_ref().filter(|_| row.state == ThreadState::Running)?;
    let message = match (message_sent_for(sent, turn), prepared) {
        (Some(message), _) | (None, Some(message)) => message,
        (None, None) if carried && row.turn_message.is_none() => return None,
        (None, None) => row.may_take()?,
    };
    row.queued.iter().any(|queued| queued.id == message).then(|| message.to_owned())
}

/// The message kept as handed (`sent`) for the turn `turn`. A compaction of
/// the hub's own goes ahead of the turn's message, and stays kept as handed
/// once over, until that message is: it is not the message.
pub(super) fn message_sent_for<'a>(sent: &'a str, turn: &pill_proto::TurnId) -> Option<&'a str> {
    let (sent_turn, message) = sent_parts(sent);
    (sent_turn == Some(turn.as_str()) && !message.is_empty() && !message.starts_with(COMPACT_MESSAGE)).then_some(message)
}

/// Whether `message` is an edited one of `row`'s that waits for its first
/// turn: put at the head of the queue as the turn running then was stopped
/// for it (`thread.edit`), it is the next turn's.
pub(super) fn waits_as_edit(row: &Thread, message: &str) -> bool {
    row.versions.iter().any(|version| version.from.is_none() && version.message.as_deref() == Some(message))
}

/// Whether what heads the queue of `row` may be another turn's than the one
/// running, by the row alone, the record told no message for that one. It may
/// be the run again of a turn cut just before it, which the record starts as
/// it ends the cut one; or the head may be an edit it was stopped for.
pub(super) fn head_may_be_anothers(row: &Thread) -> bool {
    let cut_run = || row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Interrupted && Some(last.at) == row.running_since);
    let edit = || row.queued.first().is_some_and(|head| waits_as_edit(row, &head.id));
    row.turn_message.is_none() && row.turn_unsaid && (cut_run() || edit())
}

/// Whether the thread's node began the turn `turn` on `message`, handed to it,
/// by what it showed (`view`): a turn it runs, or whose start is past every
/// end the record was told of. The start of a turn cut as its node went away
/// is that turn's, and one of a compaction handed ahead of the message is no
/// start of it.
pub(super) fn began_handed_turn(view: &ThreadView, turn: Option<&str>, message: &str) -> bool {
    let turn = turn.and_then(|turn| pill_proto::TurnId::parse(turn).ok());
    let handed = sent_for_turn(&view.sent, turn.as_ref()) && sent_parts(&view.sent).1 == message;
    handed && (view.turn_open || (view.started_seq > view.told_seq && view.started_seq != view.cut_seq))
}

/// The summary of the message the record queues for a stretch of folded
/// steers: the hub's words with someone else's among them say a queued
/// message is in them ([`QUEUED_MIXED`]); a stretch of one sender's is
/// told as theirs.
pub(super) fn folded_summary(run: &FoldRun) -> Option<&'static str> {
    (matches!(run.by, Actor::Hub) && run.others).then_some(QUEUED_MIXED)
}

/// Who a message is from, as a node is told it ([`from_of`]), with what
/// was noted for it (`steered`): a message of the hub's with someone
/// else's words folded into it says so, never only what the hub said.
pub(super) fn steered_from(steered: Option<&'static str>, by: &Actor, thread: &ThreadId, text: &str, supports_system: bool) -> MessageFrom {
    match steered {
        Some(summary) if supports_system && matches!(by, Actor::Hub) => MessageFrom::System { summary: Some(summary.into()) },
        _ => from_of(by, thread, text, supports_system),
    }
}

/// The id a message was queued under in the record (`hub.steer_folded`):
/// its own, or the one it joined.
pub(super) fn queued_as(applied: &pill_proto::Applied) -> Option<String> {
    applied.events.iter().find(|event| event.kind == EventKind::ThreadMessageQueued).and_then(|event| event.detail["message"].as_str()).map(str::to_owned)
}

/// Whether `order` is a durable steer of the hub's own: one a node is told
/// comes from the hub itself ([`from_of`]: a system message, or from the
/// thread itself), from the hub, a routine or an outside caller. Only such
/// a steer is handed back by its node when the turn it was sent into is
/// gone, so only such a steer is kept, and sent again, after it went out; a
/// member's or an agent's went to that turn alone.
pub(super) fn is_hub_durable_steer(order: &Order) -> bool {
    // By what the node is told, so the two never disagree: the same on a
    // node that reads system messages as on one from before.
    matches!(order, Order::Steer { by, thread, ephemeral: false, .. } if from_of(by, thread, "", false).is_hubs_own(thread))
}

/// Whether `order` is a durable steer a line brought in (its `via`),
/// whoever sent it.
pub(crate) fn is_line_steer(order: &Order) -> bool {
    matches!(order, Order::Steer { ephemeral: false, channel, .. } if channel.via.is_some())
}

/// Whether `order` is a durable steer, whoever sent it: the hub, a routine,
/// an outside caller, a member or an agent. Such a steer, sent and never
/// answered, is kept until its node answers it, and is sent again to a
/// node that is back and reads `only_running` (`steer_only_running`), only
/// for a turn that still runs there: one that missed is handed back and
/// folded into the thread's next message, never lost.
pub(super) fn is_durable_steer(order: &Order) -> bool {
    matches!(order, Order::Steer { ephemeral: false, .. })
}

/// Whether `order` tells a turn, and only that turn, that a claim of its
/// thread's was taken ([`pill_record::tells_claim_revoked`]). Kept while the
/// turn is held after a limit or its node is away, for its run again alone
/// ([`Runner::kept_revocations`]), or added to that where it is made already
/// ([`Runner::tell_run_again`]); never folded into the thread's queue.
pub(super) fn is_turns_revocation(order: &Order) -> bool {
    matches!(order, Order::Steer { by: Actor::Hub, text, ephemeral: true, .. } if pill_record::tells_claim_revoked(text))
}

/// Whether a node whose connection reads `speaks` may be sent `order`:
/// anything but a durable steer of the hub's own, which only a node that
/// reads `ephemeral` keeps (`durable_steer`); one from before would drop it
/// at a stop.
///
/// The hub's own is anything a node is told comes from the thread itself
/// ([`from_of`]): the hub's, a routine's, an outside caller's.
pub(super) fn takes_steer(speaks: &Speaks, order: &Order) -> bool {
    !is_hub_durable_steer(order) || speaks.durable_steer
}

/// How `order` goes to the turn a node whose connection reads `speaks` runs
/// (`only_running`); None where it may not be sent. `may_be_over`: that turn
/// may have ended there, its end on its way. A steer then goes only so that
/// the node never begins a turn with it: a durable one marked `only_running`,
/// one only for its turn to a node that reads that it is (`durable_steer`).
pub(super) fn steer_mode(speaks: &Speaks, order: &Order, may_be_over: bool) -> Option<bool> {
    let marked = may_be_over && is_durable_steer(order);
    let reads = match order {
        Order::Interrupt { .. } => true,
        Order::Steer { .. } if marked => speaks.steer_only_running,
        Order::Steer { .. } => !may_be_over || speaks.durable_steer,
    };
    (reads && takes_steer(speaks, order)).then_some(marked)
}

/// Whether `message` holds what only some nodes read, so was made for what
/// one connection of its node's does: a project tag, a message of the hub's
/// own said as one, its files' descriptors apart, a PDF sent natively, a
/// file of which only the preview is copied.
pub(super) fn made_for_its_line(message: &TurnMessage) -> bool {
    message.attachment_notes.is_some()
        || matches!(message.from, MessageFrom::System { .. })
        || message.mentions.iter().any(|tag| matches!(tag, pill_proto::TurnMention::Project { .. }))
        || message.attachments.iter().any(|file| file.mime == "application/pdf")
        || message.staged.iter().any(|file| file.original_by_path)
}

impl Runner {
    /// What a steer a line brought in is told of its channel (as a turn's
    /// message from there is, [`message_context`], with its id
    /// where the thread may react to it), and what its channel is shown:
    /// a read receipt, never typing, as the turn is already under way; and
    /// whether the thread is the owner's own assistant. Read from the
    /// record as it is now.
    ///
    /// Where an earlier line message of the same running turn was told
    /// that a send with no `to` answers its sender (`turn_default_reply`),
    /// and this steer moved the thread's `reply_on` to someone else, its
    /// note also says leaving `to` out no longer answers them
    /// ([`with_shifted_reply`]); and this steer's own promise, if it makes
    /// one, is kept for the next: only while the row still runs the turn
    /// the steer was for (`turn`), so one folded or sent to a turn that
    /// already ended promises nothing.
    pub(super) async fn steer_note(&mut self, thread: &ThreadId, turn: Option<&str>, message: &QueuedMessage) -> (Option<String>, Option<crate::channels::TurnSignal>, bool) {
        let offered = offered_by(&self.tools, thread);
        let (id, said, turn) = (thread.clone(), message.clone(), turn.map(str::to_owned));
        let prev = self.turn_default_reply.get(thread).cloned();
        let (note, signal, on_assistant, kept) = self
            .record
            .read(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok((None, None, false, None)) };
                let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
                let on_assistant = owners_assistant(workspace.as_ref(), &row);
                let caller = crate::tools::caller_in(store, &id)?;
                let tools = exposed_for(store, &offered, &id, &caller)?;
                // Whether a contact's own conversation still answers them,
                // whether this message is theirs, and whether it may name
                // others: read only for one.
                let facts = ConversationFacts::read(store, &row, &said).unwrap_or_default();
                let later_via = another_sender_queued(&row.queued, &said) || reply_on_elsewhere(&row, &said, facts.contacts_own());
                let sends = tools.offers("channel_send");
                let on_channel = turn_channel(store, &row, &said, sends, false)?;
                // A group's sender read on its own: a read that fails loses
                // only who wrote it, never the note, signal or receipt.
                let group = group_note(store, &said).ok().flatten();
                let tracks = tracks_reply_default(&row, on_assistant, sends, facts.may_name);
                let next = TurnReplyDefault::from_note(&row, &said, group.as_ref(), later_via, tracks);
                let shifted = shifted_reply(&row, &said, group.as_ref(), prev.as_ref(), next.as_ref(), tracks);
                // Kept only for the turn the steer was for, while it runs:
                // what this steer says now, else nothing once the earlier
                // promise was taken back.
                let runs = row.state == ThreadState::Running && turn.is_some_and(|turn| row.turn.as_ref().is_some_and(|at| at.to_string() == turn));
                let kept = match (runs, next, &shifted) {
                    (true, Some(next), _) => Some(Some(next)),
                    (true, None, Some(_)) => Some(None),
                    _ => None,
                };
                let note = with_shifted_reply(message_context(said.via.as_deref(), &said.by, group.as_ref(), on_assistant, later_via, &tools), shifted.as_ref());
                let (note, signal) = with_turn_channel(note, on_channel, false);
                Ok((note, signal, on_assistant, kept))
            })
            .await
            .unwrap_or_default();
        match kept {
            Some(Some(next)) => {
                self.turn_default_reply.insert(thread.clone(), next);
            }
            Some(None) => {
                self.turn_default_reply.remove(thread);
            }
            None => {}
        }
        (note, signal, on_assistant)
    }

    /// What the thread's running turn's model takes beside text, kept for
    /// its steers' files: when the hub did not start the turn (it restarted
    /// since), read from the thread's model now; text only if the record
    /// does not say.
    pub(super) async fn ensure_turn_input(&mut self, thread: &ThreadId) {
        if self.turn_input.contains_key(thread) {
            return;
        }
        let id = thread.clone();
        let default_harness = self.config.harness.clone();
        let input = self
            .record
            .read(move |store| {
                let row = store.find::<Thread>(id.as_str())?;
                let harness = row.as_ref().and_then(|row| row.harness.clone()).or(default_harness);
                // As the turn's start worked it out ([`turn_input_of`]).
                let input = turn_input_of(
                    store,
                    row.as_ref().and_then(|row| row.model.as_deref()),
                    row.as_ref().and_then(|row| row.account.as_ref()).map(|a| a.name.as_str()),
                    harness.as_deref(),
                )?;
                let share = path_share(&crate::tools::caller_in(store, &id)?);
                Ok((input, share))
            })
            .await
            // Not read: text only, and every file copied, as a contact's.
            .unwrap_or((pill_proto::ModelInput::default(), PathShare::Never));
        self.turn_input.insert(thread.clone(), input);
    }

    /// The steers through the event numbered `seq` were taken: written
    /// down, once the start took what the hub before never got to.
    pub(super) fn steer_taken(&mut self, seq: u64) {
        if !self.steer_cursor.writes || seq <= self.steer_cursor.written {
            return;
        }
        self.orders.steered_through(seq);
        self.steer_cursor.written = seq;
    }

    /// Every event through `last` was taken: written down too, now and
    /// then, though none was a steer, so a hub that starts again reads
    /// only a short tail of the history.
    pub(super) fn events_taken(&mut self, last: Option<u64>) {
        let Some(last) = last else { return };
        if last >= self.steer_cursor.written.saturating_add(STEER_CURSOR_EVERY) {
            self.steer_taken(last);
        }
    }

    /// A read of the record at start, tried again a few times: one passing
    /// fault never loses what was to be taken.
    async fn read_at_start<T: Send + 'static>(&self, what: &str, read: impl Fn(&pill_record::SqliteStore) -> Result<T, pill_record::StoreError> + Clone + Send + 'static) -> Option<T> {
        for attempt in 1..=STEERS_AT_START_TRIES {
            match self.record.read(read.clone()).await {
                Ok(value) => return Some(value),
                Err(err) => {
                    eprintln!("pill-hub: {what} could not be read as the hub started (try {attempt} of {STEERS_AT_START_TRIES}): {err}");
                    if attempt < STEERS_AT_START_TRIES {
                        tokio::time::sleep(Duration::from_millis(250 * u64::from(attempt))).await;
                    }
                }
            }
        }
        None
    }

    /// The steers the record accepted that the hub before never got to:
    /// it stopped between the record taking one and the runner keeping it
    /// (`thread.steered` reaches the runner in memory). Each is taken now,
    /// in order, as it would have been then ([`Runner::told_running`]), from
    /// after the last one written down as taken: kept for its node, or
    /// folded into the thread's next message if its turn is over, or
    /// dropped if it was only for that turn. Never sent from here: no
    /// node's welcome has been read yet, so a node's return sends it, in
    /// order, as it reads steers ([`Runner::send_kept`]). One kept on disk
    /// already (the hub stopped after keeping it, before writing it down
    /// as taken) is not taken twice.
    ///
    /// A hub from before kept none: as it opens its record it writes down
    /// the record's last event as taken (`lib.rs`), so it takes nothing of
    /// the history, and every steer after it is taken again if need be. A
    /// record whose history ends before what was written down (put back from
    /// before, or made new) is taken from its end. If what was written down,
    /// or the history, cannot be read, what is taken is never written down
    /// while this hub runs, so the next start takes it.
    pub(super) async fn steers_at_start(&mut self) {
        #[cfg(debug_assertions)]
        paused_while_exists(&self.config.data.join(STEERS_AT_START_PAUSE)).await;
        let from = match self.orders.steers_through() {
            Ok(from) => from,
            Err(err) => {
                eprintln!("pill-hub: how far steers were taken could not be read ({err}): none is taken again, and how far is not written while this hub runs");
                return;
            }
        };
        let Some(last) = self.read_at_start("the record's last event", |store| store.last_seq()).await else {
            eprintln!("pill-hub: steers the hub before never took are not taken again, and how far steers were taken is not written while this hub runs");
            return;
        };
        let Some(mut from) = from else {
            // None written down even as the hub opened its record (its
            // last event could not be read then): nothing of the history is
            // taken again. Written down now, before any steer is taken: a hub
            // that stops before it takes one would else leave none again,
            // and the next would take its steers as taken.
            self.orders.reset_steers_through(last);
            self.steer_cursor.written = last;
            self.steer_cursor.writes = true;
            return;
        };
        if from > last {
            eprintln!("pill-hub: steers were written down as taken through event {from}, past the record's last ({last}): the record was put back or made new; taken from its end");
            self.orders.reset_steers_through(last);
            self.steer_cursor.written = last;
            from = last;
        }
        // Kept on disk, or sent and not answered, already.
        let known: std::collections::HashSet<String> = self.kept.values().flatten().map(|kept| crate::orders::frame_id(&kept.order)).chain(self.steers.keys().cloned()).collect();
        self.steer_cursor.replaying = true;
        let (mut after, mut taken, mut known_already) = (from, 0_usize, 0_usize);
        let mut whole = true;
        loop {
            let since = after;
            let read = move |store: &pill_record::SqliteStore| store.events_of_kind_after(EventKind::ThreadSteered, since, STEERS_AT_START_BATCH);
            let Some(batch) = self.read_at_start("the steers the hub before never took", read).await else {
                whole = false;
                break;
            };
            let full = batch.len() == STEERS_AT_START_BATCH;
            for event in batch {
                after = event.seq;
                let Some(thread) = (event.row.kind == RowKind::Thread).then(|| ThreadId::parse(&event.row.id).ok()).flatten() else { continue };
                let message = event.detail["message"].as_str().unwrap_or_default();
                if known.contains(&format!("steer:{thread}:{message}")) {
                    known_already += 1;
                    continue;
                }
                Box::pin(self.told_running(&thread, &event)).await;
                taken += 1;
            }
            if !full {
                break;
            }
        }
        self.steer_cursor.replaying = false;
        // Heard again as it happens, each of these is passed over.
        self.steer_cursor.replayed = after;
        if taken > 0 || known_already > 0 {
            eprintln!("pill-hub: {taken} steer(s) the record accepted after event {from} and no hub took were taken as it started ({known_already} kept already)");
        }
        if whole {
            self.steer_cursor.writes = true;
            self.steer_taken(after);
        } else {
            eprintln!("pill-hub: steers after event {after} could not be read as the hub started: how far steers were taken is not written while this hub runs, so the next start takes them");
        }
    }

    /// Tells a running turn's node what the record accepted: a message into
    /// the turn, or a stop. A turn that has ended, or whose node is away,
    /// is not told: the record has it.
    pub(super) async fn on_order(&mut self, turn: Option<String>, order: Order) {
        let thread = match &order {
            Order::Steer { thread, .. } | Order::Interrupt { thread, .. } => thread.clone(),
        };
        // A turn held after a limit runs nowhere: a steer only for it is
        // dropped, and any other is kept, unsent (and on disk), for the
        // message the turn is run again with ([`Runner::on_retry`]). So is
        // the word that a claim of its was taken: run again on the claims it
        // has left, it must not take the one it lost up again.
        if let Order::Steer { ephemeral, .. } = &order {
            if self.retrying.get(&thread).is_some_and(|r| r.held) {
                if !*ephemeral || is_turns_revocation(&order) {
                    self.orders.keep(turn.as_deref(), &order);
                    self.kept.entry(thread).or_default().push(crate::orders::KeptOrder { turn, order, sent: false, node: None });
                }
                return;
            }
        }
        // Its run again is made and no node has it yet: the word that a claim
        // was taken goes into that, whichever turn it was told (the one cut,
        // or the one the record runs since). Kept, it would hold back what
        // comes after it, a stop too; dropped, the run would take the item
        // up again.
        if !self.again_handed(&thread) && Box::pin(self.tell_run_again(&thread, &order)).await {
            return;
        }
        // A compaction of the hub's own runs ahead of the turn's message
        // ([`compaction`]): a steer never goes into its `/compact`. It waits
        // in the queue right behind that message, which runs first once the
        // compaction ends (a steer only for the turn is dropped).
        if matches!(order, Order::Steer { .. }) && self.compacting.contains_key(&thread) {
            if let Some(late) = Late::of(order) {
                self.fold(&thread, vec![late]).await;
            }
            return;
        }
        let assigned = self.transcripts.view(&thread).and_then(|view| view.runner());
        // No node holds the thread (none was handed its turn yet, or the
        // one it was handed to was let go since), or the node that ran its
        // last turn was never sent this one (it waits for a lease, a
        // sign-in, a sandbox): nothing runs to be stopped there, and a node
        // asked to would only say it did, the turn's message left in the
        // queue. So the stop ends the turn here.
        if let Order::Interrupt { id, .. } = &order {
            if assigned.is_none() || Box::pin(self.stop_finds_unsent(&thread, turn.as_deref())).await {
                let id = id.clone();
                Box::pin(self.stop_unhanded(&thread, turn.as_deref(), &id)).await;
                return;
            }
        }
        // No node holds the thread yet (its first turn waits for a lease or
        // a node): none will come back to be sent what is kept, so a steer
        // only for the turn is dropped and any other goes into the
        // thread's next message.
        if assigned.is_none() && matches!(order, Order::Steer { .. }) {
            if let Some(late) = Late::of(order) {
                self.fold(&thread, vec![late]).await;
            }
            return;
        }
        // Its node with the connection it has now, and what that one reads:
        // what is decided below is decided, and sent, for that one alone.
        // One whose `NodeUp` is still to come counts as away; so does any as
        // the hub starts and takes again what the one before never got to
        // ([`Runner::steers_at_start`]): no node's welcome is read yet.
        let starting = self.steer_cursor.replaying;
        // What was kept unsent for a node that is here goes first: nothing
        // else may come to send it. One whose `NodeUp` is still to come is
        // sent it then, in order ([`Runner::send_kept`]).
        let up = assigned.as_ref().is_some_and(|node| self.node_up_taken(node));
        if !starting && up && self.keeps_unsent(&thread) {
            Box::pin(self.release_kept(&thread, true)).await;
        }
        let node = assigned.filter(|_| !starting).and_then(|node| self.taken_link(&thread, &node).map(|link| (node, link)));
        // Kept in order when the node is away, or when something kept
        // before and not sent yet is still to go first (it waits behind a
        // steer its node has not answered, or for its node's `NodeUp`).
        // Never a stop, once that `NodeUp` is taken: it goes at once, and
        // what waited goes into the thread's next message as the turn ends.
        let waiting = (matches!(order, Order::Steer { .. }) || !up) && self.keeps_unsent(&thread);
        if (node.is_none() && !starting) || waiting {
            self.orders.keep(turn.as_deref(), &order);
            self.kept.entry(thread).or_default().push(crate::orders::KeptOrder { turn, order, sent: false, node: None });
            return;
        }
        // The turn it was for may have been settled by now (its node came
        // back without it): a stop for it is dropped, and so is a steer
        // only for that turn; any other steer is not lost.
        let running = self.thread(&thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn).map(|turn| turn.to_string());
        if running.is_none() || (turn.is_some() && turn != running) {
            if let Some(late) = Late::of(order) {
                self.fold(&thread, vec![late]).await;
            }
            return;
        }
        // Its turn still runs, as the hub starts: kept, and sent in order
        // when its node is welcomed, as that node reads steers
        // ([`Runner::send_kept`]).
        if starting {
            self.orders.keep(turn.as_deref(), &order);
            self.kept.entry(thread).or_default().push(crate::orders::KeptOrder { turn, order, sent: false, node: None });
            return;
        }
        if let (Some((_, (_, speaks))), Order::Steer { .. }) = (&node, &order) {
            // Nothing runs on the node yet (the turn waits for a lease, or
            // for its node), or the node would drop a durable steer of the
            // hub's own (from before `durable_steer`): a steer only for the
            // turn is dropped, any other goes into the thread's next message.
            // A hand-over for another turn than the one running (a cut
            // turn's, whose carry-on is not handed yet) holds no turn open.
            let open = self.transcripts.view(&thread).is_some_and(|view| view.turn_open) || self.handed_running(&thread, running.as_deref());
            if !open || !takes_steer(speaks, &order) {
                if let Some(late) = Late::of(order) {
                    self.fold(&thread, vec![late]).await;
                }
                return;
            }
        }
        if let Some((node, link)) = node {
            self.orders.keep(turn.as_deref(), &order);
            self.kept.entry(thread).or_default().push(crate::orders::KeptOrder { turn, order: order.clone(), sent: false, node: None });
            self.send_order(&node, link, order, false).await;
        }
    }

    /// Whether an order kept for `thread` is still to go to the node that
    /// runs it now ([`Runner::still_to_go`]).
    fn keeps_unsent(&self, thread: &ThreadId) -> bool {
        let Some(kept) = self.kept.get(thread) else { return false };
        let runner = self.transcripts.view(thread).and_then(|view| view.runner());
        kept.iter().any(|kept| self.still_to_go(kept, runner.as_ref()))
    }

    /// Whether `kept` is still to go to `runner`, the node that runs its
    /// thread now: it was never sent, or it is a durable steer sent to a
    /// node the thread has since left ([`Runner::went_elsewhere`]), which
    /// goes as one never sent.
    fn still_to_go(&self, kept: &crate::orders::KeptOrder, runner: Option<&NodeId>) -> bool {
        !kept.sent || (is_durable_steer(&kept.order) && self.went_elsewhere(kept, runner))
    }

    /// Whether the `NodeUp` of `node`'s present connection is taken
    /// ([`Runner::up_on`]): until it is, it is what sends, in order, all that
    /// is kept for the node's threads ([`Runner::send_kept`]).
    fn node_up_taken(&self, node: &NodeId) -> bool {
        self.outbox.link(node).is_some_and(|(conn, _)| self.up_on.get(node) == Some(&conn))
    }

    /// `thread`'s turn was handed to its node, if it was: what was kept for
    /// it before, and never sent, goes right behind it, in order
    /// ([`Runner::release_kept`]). A hub that starts again has steers on disk
    /// for a turn no node had yet: that node's `NodeUp` came before the
    /// thread was its own, so it sent none of them ([`Runner::send_kept`]).
    /// One whose `NodeUp` is still to come is sent them by it.
    pub(super) async fn send_kept_behind_start(&mut self, thread: &ThreadId) {
        if !self.keeps_unsent(thread) || !self.transcripts.view(thread).and_then(|view| view.runner()).is_some_and(|node| self.node_up_taken(&node)) {
            return;
        }
        let Some(turn) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn) else { return };
        if self.handed_running(thread, Some(turn.as_str())) {
            Box::pin(self.release_kept(thread, true)).await;
        }
    }

    /// `node`'s present connection, once an order for `thread`'s running turn
    /// may go out on it: its `NodeUp` is taken ([`Runner::up_on`]), or the
    /// thread was handed its turn on that very connection. A line takes
    /// frames from the moment it is put, before the runner has heard which
    /// turns its node came back with: an order sent then could be for a turn
    /// the node no longer has. None until then, so the order is kept, and
    /// that `NodeUp` settles the turn first and sends or folds it after
    /// ([`Runner::send_kept`]). A turn handed on the connection since is not
    /// among what its hello said ([`cut_on_settle`]): what is for it goes at
    /// once, as a stop kept for that `NodeUp` could be dropped there.
    fn taken_link(&self, thread: &ThreadId, node: &NodeId) -> Option<Link> {
        let link = self.outbox.link(node)?;
        let taken = self.up_on.get(node) == Some(&link.0);
        let handed_here = self.handed.get(thread).is_some_and(|(to, on, _, _)| to == node && *on == link.0);
        (taken || handed_here).then_some(link)
    }

    /// A stop of `thread`'s turn is told (`detail`): what that turn was to
    /// run is noted ([`StoppedTake`]), before the stop drops the pickup the
    /// hub held for it ([`Runner::stop_drops_pickup`]), after which a later
    /// message may head the queue. Nothing for a turn that is over; asked to
    /// stop again, what the first stop found stands, but a stop of the turn
    /// where it runs ([`StoppedTake::turn_alone`]) gives way to one of the
    /// turn itself: someone's Stop holds for the message, whatever was
    /// turned off before it.
    ///
    /// Stopped for an edit (`why`), the edited message heads the queue
    /// already, and the turn may even have been prepared with it, started as
    /// the edit came: it is the next turn's, never this one's.
    pub(super) async fn note_stopped_take(&mut self, thread: &ThreadId, detail: &serde_json::Value) {
        let Some(turn) = detail["turn"].as_str() else { return };
        let why = detail["why"].as_str();
        let edited = why == Some("edited");
        let turn_alone = why.is_some() && !edited;
        let noted = self.stopped_take(thread, turn).cloned();
        if noted.as_ref().is_some_and(|take| turn_alone || !take.turn_alone) {
            return;
        }
        let Some(row) = self.thread(thread).await.filter(|row| row.turn.as_ref().is_some_and(|now| now.as_str() == turn)) else { return };
        let message = match noted {
            Some(take) => take.message,
            None => self.take_of(&row),
        };
        let message = message.filter(|message| !(edited && waits_as_edit(&row, message)));
        self.stopped_takes.insert(thread.clone(), StoppedTake { turn: turn.to_owned(), message, turn_alone });
    }

    /// What `row`'s running turn was last prepared to be sent with.
    fn prepared_for(&self, row: &Thread) -> Option<&str> {
        let turn = row.turn.as_ref().filter(|_| row.state == ThreadState::Running)?;
        self.prepared_takes.get(&row.id).filter(|take| take.turn == turn.as_str()).map(|take| take.message.as_str())
    }

    /// [`queued_for_turn`] of `row`, by what the hub holds of it now. Never a
    /// carry-on the hub queued: [`Runner::forget_pickup`] unwraps that.
    fn take_of(&self, row: &Thread) -> Option<String> {
        let view = self.transcripts.view(&row.id).unwrap_or_default();
        let held = view.pending_recovery.as_deref().is_some_and(|pending| pending.held && row.turn.as_ref().is_some_and(|turn| turn.as_str() == pending.turn));
        // Words held until someone acts are never a turn's to let go.
        let kept = view.pending_recovery.as_deref().is_some_and(|pending| pending.kept);
        let message = queued_for_turn(row, &view.sent, self.prepared_for(row), self.again.contains_key(&row.id) || held || kept)?;
        let prompts = self.carry_ons();
        let ours = row.queued.iter().any(|queued| queued.id == message && is_hub_carry_on(queued, &prompts));
        (!ours).then_some(message)
    }

    /// The message of `row`'s running turn that still waits in its queue, as
    /// a stop asked of the turn found it, else as it is now: what a stop of
    /// the turn takes out with it. One message, whoever asks and how often:
    /// once it left the queue, none. Never a message for a later turn: with
    /// nothing noted (a hub that restarted since the stop), one that may be
    /// is left where it waits ([`head_may_be_anothers`]).
    pub(super) fn waiting_take(&self, row: &Thread) -> Option<String> {
        let turn = row.turn.as_ref().filter(|_| row.state == ThreadState::Running)?;
        match self.stopped_take(&row.id, turn.as_str()) {
            Some(take) => take.message.clone().filter(|_| !take.turn_alone).filter(|message| row.queued.iter().any(|queued| queued.id == *message)),
            None if head_may_be_anothers(row) => None,
            None => self.take_of(row),
        }
    }

    /// What was noted of the stop of `thread`'s turn `turn`.
    pub(super) fn stopped_take(&self, thread: &ThreadId, turn: &str) -> Option<&StoppedTake> {
        self.stopped_takes.get(thread).filter(|take| take.turn == turn)
    }

    /// Whether `row`'s running turn was prepared with a message of the queue
    /// and nothing of it was sent to any node: it waits (for a lease, its
    /// sign-in, a node, a sandbox). Sent a compaction first, only once that is
    /// over: a node away since may be running it still, and is asked to stop
    /// once it is back, its `NodeUp` taken ([`Runner::taken_link`]).
    fn waits_unsent(&self, row: &Thread) -> bool {
        let Some(turn) = row.turn.as_ref().filter(|_| row.state == ThreadState::Running) else { return false };
        let on_node = self.transcripts.view(&row.id).is_some_and(|view| {
            let compacted = sent_parts(&view.sent).1.starts_with(COMPACT_MESSAGE) && view.runner().is_some_and(|node| self.taken_link(&row.id, &node).is_some());
            view.turn_open || (sent_for_turn(&view.sent, Some(turn)) && !compacted)
        });
        let ours = self.prepared_for(row).is_some_and(|message| !message.starts_with(AGAIN)) || self.waiting_take(row).is_some();
        ours && !on_node && !self.compacting.contains_key(&row.id) && !self.handed_running(&row.id, Some(turn.as_str()))
    }

    /// Whether a stop of `thread`'s turn `turn` finds it running in the
    /// record with nothing of it sent to any node ([`Runner::waits_unsent`]).
    async fn stop_finds_unsent(&self, thread: &ThreadId, turn: Option<&str>) -> bool {
        let Some(row) = self.thread(thread).await else { return false };
        (turn.is_none() || turn == row.turn.as_ref().map(|turn| turn.as_str())) && self.waits_unsent(&row)
    }

    /// Settles the stop asked of `row`'s running turn where its node never
    /// began it: its message, still queued, leaves the queue and is said in
    /// the thread, a carry-on handed and not begun is let go, and the turn
    /// ends Interrupted ([`Runner::settle_stopped_start`]). False where the
    /// turn left neither: its message is its node's, and what waits in the
    /// queue is for a later turn.
    pub(super) async fn settle_stop_unbegun(&mut self, row: &Thread) -> bool {
        let thread = &row.id;
        let Some(turn) = row.turn.as_ref().filter(|_| row.state == ThreadState::Running) else { return false };
        let view = self.transcripts.view(thread).unwrap_or_default();
        let again = message_sent_for(&view.sent, turn).filter(|sent| self.again.get(thread).is_some_and(|again| again.id == *sent)).map(str::to_owned);
        let Some(message) = self.waiting_take(row).or(again) else { return false };
        self.unsend_other(thread, Some(turn), &message);
        self.lease_held.remove(thread);
        self.no_longer_waits(thread);
        let carry_on = message.starts_with(AGAIN);
        Box::pin(self.settle_stopped_start(thread, Some(row), Some(turn.as_str()), &message, carry_on, true)).await;
        true
    }

    /// [`Runner::settle_stop_unbegun`] where the node `row`'s thread is on is
    /// not gone for good: a standalone compaction it was handed before the
    /// turn is still that node's, as in [`Runner::stop_unsent`], and stays
    /// known for one, or its start would be taken for a turn of the thread's.
    pub(super) async fn settle_stop_beside_idle(&mut self, row: &Thread) -> bool {
        let sent = self.transcripts.view(&row.id).map(|view| view.sent).unwrap_or_default();
        if !Box::pin(self.settle_stop_unbegun(row)).await {
            return false;
        }
        if compaction::standalone_message(&sent).is_some() {
            self.transcripts.set(&row.id, Meta::Sent(sent));
        }
        true
    }

    /// Forgets what `thread`'s node is kept as handed unless it is `message`,
    /// for `turn`: an earlier turn's message, or a compaction that went ahead
    /// of this one, is no hand-off of the message being stopped.
    pub(super) fn unsend_other(&self, thread: &ThreadId, turn: Option<&pill_proto::TurnId>, message: &str) {
        let other = self.transcripts.view(thread).is_some_and(|view| !view.sent.is_empty() && !(sent_for_turn(&view.sent, turn) && sent_parts(&view.sent).1 == message));
        if other {
            self.transcripts.set(thread, Meta::Sent(String::new()));
        }
    }

    /// Takes the message `id` a stopped turn of `row` was to run out of its
    /// queue for good, with what was noted for it; said in its thread as it
    /// was sent unless its node wrote it there (`began`). A notice of the
    /// hub's own is never lost to a stop, as where its turn waited for room
    /// ([`pill_record::stop_keeps`]): it stays, held until someone acts
    /// ([`Runner::stop_keeps_notice`]). Where someone's message waits behind
    /// it already, they have: that message goes first, and the notice after.
    pub(super) async fn drop_stopped_take(&mut self, row: &Thread, turn: Option<&str>, id: &str, began: bool) {
        let thread = &row.id;
        self.openings.remove(id);
        self.project_pulses_pending.remove(id);
        if let Some(queued) = row.queued.iter().find(|queued| queued.id == id).filter(|_| row.state != ThreadState::Archived && !began) {
            if pill_record::stop_keeps(queued) {
                if !Box::pin(self.put_ahead_of_notice(row, turn, id)).await {
                    Box::pin(self.stop_keeps_notice(thread, turn, id)).await;
                }
                return;
            }
            self.say_stopped_message(thread, queued);
        }
        Box::pin(self.dequeue_put_back(thread, id.to_owned(), turn.map(str::to_owned))).await;
    }

    /// Puts the first message of someone's that waits behind the hub's notice
    /// `notice`, at the head of `row`'s queue as its turn is stopped, ahead of
    /// it: a hold on the notice would hold that message back too, though
    /// nobody stopped it. The notice, and any other before that message, runs
    /// once it has. False with none to put there (all that waits is the
    /// hub's), with words held already, or where the record refused.
    async fn put_ahead_of_notice(&mut self, row: &Thread, turn: Option<&str>, notice: &str) -> bool {
        let thread = &row.id;
        let held = self.transcripts.view(thread).and_then(|view| view.pending_recovery).is_some_and(|pending| pending.kept);
        // As it is now: what was kept for the turn may be folded in since.
        let Some(row) = Box::pin(self.thread(thread)).await.filter(|row| !held && row.queued.first().is_some_and(|head| head.id == notice)) else { return false };
        let Some(first) = row.queued.iter().find(|queued| !matches!(queued.by, Actor::Hub)).map(|queued| queued.id.clone()) else { return false };
        let ahead = Command::ThreadQueuedMove(pill_proto::command::QueuedMove { thread: thread.clone(), message: first.clone(), to: 0 });
        match self.record.hub(format!("ahead-of-notice:{thread}:{}:{first}", turn.unwrap_or_default()), ahead).await {
            Ok(_) => true,
            Err(err) => {
                eprintln!("pill-hub: thread {thread}'s message {first} could not go ahead of a notice its stop kept: {err}");
                false
            }
        }
    }

    /// Ends a running turn that a stop (`id`) was asked for while no node
    /// holds its thread, or the one that does was never sent it
    /// ([`Runner::stop_finds_unsent`]): nothing runs to be stopped and
    /// nothing would send a kept stop. While its message is still queued
    /// ([`Runner::waiting_take`]) it ends as a stop before a turn began does
    /// ([`Runner::stopped_before_it_began`]): that message leaves the queue
    /// for good, and is said in the thread. One that waits with nothing of
    /// its own left there (its message edited, or cancelled) just ends.
    /// Otherwise its node took the
    /// message (its machine let go since, [`already_handed`]), or it was to
    /// run a carry-on of the hub's, which goes: what waits in the queue is a
    /// later message, and stays. Either way what was kept for it goes into
    /// the thread's next message, and the turn ends Interrupted. A stop for
    /// another turn, or with none running, has nothing to stop.
    pub(super) async fn stop_unhanded(&mut self, thread: &ThreadId, turn: Option<&str>, id: &str) {
        let Some(row) = self.thread(thread).await.filter(|row| row.state == ThreadState::Running) else { return };
        let running = row.turn.as_ref().map(ToString::to_string);
        if turn.is_some() && turn != running.as_deref() {
            return;
        }
        let head = row.queued.first().map(|message| message.id.clone());
        let view = self.transcripts.view(thread);
        let open = view.as_ref().is_some_and(|view| view.turn_open);
        let sent = view.map(|view| view.sent).unwrap_or_default();
        let handed = already_handed(&sent, running.as_deref(), open, self.handed.contains_key(thread), head.as_deref());
        let take = self.waiting_take(&row);
        let unsent = self.waits_unsent(&row);
        // A carry-on of the hub's it would have run goes first: nothing
        // kept is folded into what is let go.
        let carried = self.again.remove(thread);
        if let Some(gone) = &carried {
            self.clear_steered(thread, &gone.id);
        }
        // Folded behind the turn's own message while it is still the head
        // ([`fold_after`]), so what was kept for the turn comes before
        // whatever was queued after it once that message leaves.
        self.drain_kept(thread).await;
        self.unrefuse(thread);
        self.in_flight.remove(thread);
        // Nothing waits for its lease, or for room, any more.
        self.lease_held.remove(thread);
        self.no_longer_waits(thread);
        self.sandbox_said.remove(thread);
        if !(self.retrying.get(thread).is_some_and(|r| r.held) || self.signin_held.contains_key(thread)) {
            self.limit_watch.release_held(thread);
        }
        if carried.is_none() && (take.is_some() || unsent) {
            if let Some(running) = &running {
                self.stop_asked.insert(thread.clone(), running.clone());
            }
            Box::pin(self.stop_unsent(thread, running.as_deref(), take.as_deref())).await;
            return;
        }
        let why = if handed { "it was stopped while its machine was no longer attached" } else { "it was stopped before its turn reached a machine" };
        self.transcripts.set(thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
        self.end_turn(thread, format!("turn-ended:{thread}:unhanded-stop:{id}"), HowEnded::Interrupted, Some(why.into())).await;
    }

    /// Sends an order written down in `orders` and kept in `kept` on `node`'s
    /// connection `link`, what it was decided for; it stays in both, marked
    /// sent, until the node answers it or its turn ends. `only_running`
    /// marks a steer so: one sent again after a reconnect, that only a turn
    /// running on the node now may take; one that misses is handed back to
    /// be folded.
    ///
    /// False, with nothing sent, marked or counted, where that connection is
    /// the node's no longer: it stays kept as it is for the `NodeUp` still
    /// to come ([`Runner::send_kept`]), and so must whatever goes after it.
    pub(super) async fn send_order(&mut self, node: &NodeId, link: Link, order: Order, only_running: bool) -> bool {
        // A durable steer a line brought, whoever sent it, goes only into a
        // turn that runs on a node that reads `only_running`: one whose
        // turn ended as it landed is handed back and folded into the
        // thread's next turn, which shows typing on its line and answers
        // there (`turn_via`), never begun by the node by itself with
        // neither.
        let only_running = only_running || (is_line_steer(&order) && link.1.steer_only_running);
        // A steer's files are routed by what the turn's model takes: worked
        // out as the turn started, or now, for a turn this hub did not
        // start (it restarted since, and sends what it kept).
        if let Order::Steer { thread, channel, .. } = &order {
            if !channel.attachments.is_empty() {
                let thread = thread.clone();
                self.ensure_turn_input(&thread).await;
            }
        }
        // Who wrote a steer, last in what it is told, right above its words:
        // worked out for this frame alone, so one sent again is never tagged
        // twice. None where its channel's note says. Read before the rest,
        // which waits on nothing from here on.
        let sender = match &order {
            Order::Steer { by, text, thread, channel, .. } => self.steer_sender_tag(by, thread, text, channel.via.as_deref(), channel.sent_at).await,
            Order::Interrupt { .. } => None,
        };
        // What waits unread in its queue, which this overtakes: said with a
        // message sent into the turn (another thread's question too, though
        // it is for this turn alone), never with a line's own or the hub's
        // passing reminders.
        let pending = match &order {
            Order::Steer { by, thread, ephemeral, channel, .. } if channel.is_plain() && (!ephemeral || matches!(by, Actor::Thread { thread: from } if from != thread)) => Box::pin(self.pending_queue_note(thread)).await,
            _ => None,
        };
        #[cfg(test)]
        self.outbox.paused("steer:ready").await;
        if self.outbox.link(node) != Some(link) {
            return false;
        }
        let (connection, speaks) = link;
        #[cfg(test)]
        self.outbox.paused("steer:linked").await;
        // Sent again to the node that is back, should this connection go
        // before the node answers it.
        let resent = is_hub_durable_steer(&order) || (is_durable_steer(&order) && speaks.steer_only_running);
        let frame_id = crate::orders::frame_id(&order);
        let thread = match &order {
            Order::Steer { thread, .. } | Order::Interrupt { thread, .. } => thread.clone(),
        };
        if let Some(kept) = self.kept.get_mut(&thread).and_then(|kept| kept.iter_mut().find(|kept| crate::orders::frame_id(&kept.order) == frame_id)) {
            kept.sent = true;
            kept.node = Some(node.clone());
            // Its channel is shown it was read with this frame alone: sent
            // again (a reconnect), it shows nothing more.
            if let Order::Steer { signal, .. } = &mut kept.order {
                *signal = None;
            }
        }
        let mut shown = None;
        let frame = match order {
            Order::Steer { id, by, text, thread, mentions, context, ephemeral, channel, signal } => {
                // Its words and files as they came: one the node hands back is
                // folded with them, never with the files' descriptors baked in.
                let sent = SentSteer { id: id.clone(), thread: thread.clone(), text: text.clone(), mentions: mentions.clone(), by: by.clone(), ephemeral, channel: channel.clone() };
                self.steers.insert(frame_id.clone(), sent);
                if !mentions.is_empty() {
                    merge_tags(self.turn_tags.entry(thread.clone()).or_default(), &mentions);
                }
                // The turn now answers on the channel it came in on, as a
                // turn taken up again is told.
                if let (Some(via), false) = (&channel.via, channel.keeps_reply) {
                    self.turn_via.insert(thread.clone(), via.clone());
                }
                // Each file routed by what the turn's model takes, as a
                // turn's message is: natively, or as a descriptor.
                // Every file the hub keeps of it is copied onto the turn's
                // node first, as a turn's message's is, granted to that node.
                let (notes, attachments, staged) = match channel.attachments.is_empty() {
                    true => (None, Vec::new(), Vec::new()),
                    false => {
                        let (input, share) = self.turn_input.get(&thread).cloned().unwrap_or((pill_proto::ModelInput::default(), PathShare::Never));
                        // No PDF natively to a node whose engine sends none,
                        // and the session's bytes and pages counted (MM-2).
                        let input = if speaks.native_pdf { input } else { input.without_pdf() };
                        // Counted by this frame: one sent again (its line
                        // replaced) takes the place of what it counted before.
                        let beside = inline::beside(&self.inline_spent, &thread, &frame_id);
                        let mut spent = beside;
                        let uploads = crate::attachments::Stores::under(&self.config.data).uploads;
                        let parts = with_attachments_now(&channel.message(&id, &text, &by, self.clock.now(), Vec::new()), &uploads, &input, &share, speaks.staged_by_path, &mut spent);
                        inline::sent(&mut self.inline_spent, &thread, &frame_id, beside, spent, &parts.2);
                        parts
                    }
                };
                // Its words as they came: the transcript's.
                let (text, attachment_notes) = notes_for(text, notes, speaks.attachment_notes);
                if !staged.is_empty() {
                    self.staged_grants.grant(node, &thread, staged.iter().map(|file| file.id.clone()));
                }
                shown = signal.map(|signal| (thread.clone(), id.clone(), signal));
                let files = message_files(&channel.attachments);
                let in_app = in_app(&by, channel.via.as_deref());
                let from = from_of(&by, &thread, &text, speaks.system_message);
                let context = join_context(join_context(context.as_deref(), pending).as_deref(), sender);
                // Who of a group wrote it, and the name its line showed for
                // them as it came: the transcript's ([`turn_sender`]).
                let (via_from, sender_name) = turn_sender(channel.via_from.as_ref(), channel.via_from_name.as_deref(), channel.via_unproven);
                // A project tag only to a node that reads one.
                let mentions = crate::mentions::for_node(&mentions, speaks.project_mentions);
                let message = TurnMessage { id, from, text, attachment_notes, files, attachments, mentions, context, staged, via: entry_via(&by, channel.via.as_deref()), in_app, via_from, sender_name, attached: channel.attached, silent: false };
                HubFrame::Steer(Steer { id: frame_id.clone(), thread, message, ephemeral: Some(ephemeral), only_running })
            }
            Order::Interrupt { thread, .. } => {
                // The member's Stop stops what its earlier harnesses still
                // drain too (NH-3, spec A.2, Review 1 P2-8c): their leases
                // go now, and the node ends their work.
                if !self.tokens.revoke_draining(&thread).is_empty() {
                    self.ask_again(&thread);
                }
                // Nor is a message refused for the drain cap tried again
                // as they end (Review 2 P2-9).
                self.drain_cap_refused.remove(&thread);
                HubFrame::Interrupt(ThreadOrder { id: frame_id.clone(), thread })
            }
        };
        // On this connection alone where one that takes its place would be
        // sent it again, or might not read it as it is made: an older node
        // drops a frame it cannot read, saying nothing. Any other goes to
        // whichever the node has, as nothing would send it again.
        let pinned = match &frame {
            HubFrame::Steer(steer) => {
                self.sent_on.insert(frame_id.clone(), (node.clone(), connection));
                resent || made_for_its_line(&steer.message)
            }
            _ => false,
        };
        match pinned {
            true => self.transcripts.send_after_on(node, connection, &frame),
            false => self.transcripts.send_after(node, &frame),
        }
        self.orders.sent(&frame_id, node);
        // The message is read: told on its channel once, never holding it.
        if let Some((thread, id, signal)) = shown {
            let signal = read_once(&mut self.signalled_read, &thread, Some(signal));
            signal_once(&mut self.signalled, self.signals.as_ref(), &thread, &id, signal);
        }
        true
    }

    /// A node is back: what was kept for each of its threads goes to it in
    /// order, while the turn it was for still runs: those never sent, and
    /// those sent that it never answered (a frame the connection lost; the
    /// node does a frame id once). For a turn that ended or was cut
    /// meanwhile, a stop is dropped, and a steer that never went out goes
    /// into the thread's next message. One that went out is never folded
    /// here: the node may have carried it out before its turn ended. A
    /// durable one that went out is sent again under its frame id, so the
    /// node answers what it came to: of the hub's own to a node that reads
    /// `ephemeral`, and a member's or an agent's to one that reads
    /// `only_running`, marked so (it is sent before any turn is sent again,
    /// so it can only reach a turn the node still has).
    ///
    /// Of its connection `conn` alone, whose word `live` is (a turn handed
    /// on it since runs there too, its start heard yet or not): once that is
    /// the node's no longer, what is left stays kept as it is for the
    /// `NodeUp` of the one after it.
    ///
    /// A turn handed before that and begun since it said `live` (`open`: what
    /// was open there then) may be over there by now, its end on its way: a
    /// stop goes to it all the same, but a durable steer only marked
    /// `only_running`, as the node may begin a turn with any other. To a node
    /// that does not read that, it is not sent: one that never went out is
    /// folded; one that did and was never answered is dropped, as for a turn
    /// that ended, since the node may have carried it out.
    pub(super) async fn send_kept(&mut self, node: &NodeId, conn: u64, live: &[ThreadId], open: &HashMap<ThreadId, u64>) {
        let threads: Vec<ThreadId> = self
            .kept
            .keys()
            .filter(|thread| self.transcripts.view(thread).and_then(|view| view.runner()).as_ref() == Some(node))
            .cloned()
            .collect();
        for thread in threads {
            // One look for all that is decided and sent of the thread.
            let Some(link) = self.outbox.link(node).filter(|(now, _)| *now == conn) else { return };
            let speaks = link.1;
            let Some(kept) = self.kept.remove(&thread) else { continue };
            let row = self.thread(&thread).await;
            let running = row.as_ref().filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn.as_ref()).map(ToString::to_string);
            // The running turn's message was handed to the node and never
            // answered, and the node is back showing no turn of it: it may
            // still be copying the message's files (the same process,
            // back on a new line), or it may never start it (a node
            // restarted). A stop for that turn is carried out here and now
            // rather than waiting on either: it is sent once more, so a
            // start still copying ends, and the turn is settled as stopped
            // ([`Runner::settle_stopped_start`]), so the start is never
            // sent again and a late answer to it changes nothing. Never one
            // handed on this very connection, which its hello could not name:
            // its start is ahead on the line, and a stop goes right behind
            // it, as any does.
            let handed_here = self.handed.get(&thread).is_some_and(|(to, on, _, turn)| to == node && *on == conn && handed_for(turn.as_deref(), running.as_deref()));
            let unanswered = match (&row, &running) {
                (Some(row), Some(turn)) if !handed_here && !live.contains(&thread) => self.handed_unanswered(row, turn),
                _ => None,
            };
            // Nor could `live` name a turn handed on this very connection
            // since, its start heard or not, nor one handed before it whose
            // start came since ([`cut_on_settle`], which cuts neither): it
            // runs there all the same, or is about to, and what was kept for
            // it goes to it, a stop above all. Looked at after `unanswered`,
            // so one begun between the two is never neither.
            let view = self.transcripts.view(&thread);
            let shown = view.as_ref().is_some_and(|view| view.turn_open);
            let begun_here = unanswered.is_none() && view.as_ref().is_some_and(|view| view.turn_open && (handed_here || (view.cut_seq == 0 && !was_open(view, open.get(&thread).copied()))));
            let named = live.contains(&thread);
            // One handed here may be over as well, begun and ended before
            // this was taken: an end written that is not accounted for yet.
            let end_untold = !shown && view.as_ref().is_some_and(|view| view.ended_seq > view.told_seq);
            let may_be_over = !named && (!handed_here || end_untold);
            // Held after a limit, by what the hub holds of it: what is on disk
            // stays there while the turn runs again, until it ends. Only a hub
            // that restarted, and has yet to take the hold up, goes by the
            // disk: the turn it was kept for still running, on no node, and
            // nothing newer shown than the end it was held from.
            let held = match self.retrying.get(&thread) {
                Some(retrying) => retrying.held,
                None => {
                    !named
                        && !begun_here
                        && running.is_some()
                        && view.as_ref().is_some_and(|view| {
                            !view.turn_open
                                && view.ended_seq > view.told_seq
                                && view.retry.as_ref().is_some_and(|kept| Some(kept.turn.as_str()) == running.as_deref() && view.ended_seq == kept.seq)
                        })
                }
            };
            // A compaction this hub does not hold (it restarted since it was
            // handed, or the line it went out on dropped) is held again before
            // anything is sent or folded, its start heard yet or not: what a
            // hello names runs there, and that start may be on its way.
            if let Some(row) = row.as_ref().filter(|_| named || begun_here) {
                self.adopt_compaction(&thread, row);
            }
            let mut stopped_here = false;
            let mut late = Vec::new();
            // What stays kept, in the order it came: `Some(only_running)`
            // is sent now, `None` stays unsent behind what is.
            let mut again: Vec<(crate::orders::KeptOrder, Option<bool>)> = Vec::new();
            // A durable steer is being sent again ahead: a durable one kept
            // unsent behind it goes after it, never folded ahead of it (the
            // one sent again is folded only when its node hands it back).
            let mut behind_resent = false;
            for mut kept in kept {
                // A durable steer that went out to a node the thread has
                // since left (a cloud sandbox on a link let go): this node
                // never saw it, so it is never sent here again as one sent,
                // which this node would hand back to be folded behind what
                // came after it. It goes as one never sent, in its place: to
                // the turn that runs here, or behind one sent again ahead of
                // it, else folded. So nothing kept behind it overtakes it.
                if kept.sent && is_durable_steer(&kept.order) && self.went_elsewhere(&kept, Some(node)) {
                    self.unsend(&mut kept);
                }
                if unanswered.is_some() && matches!(kept.order, Order::Interrupt { .. }) && (kept.turn.is_none() || kept.turn == running) {
                    let done = crate::orders::frame_id(&kept.order);
                    // As any stop sent: what earlier harnesses drain ends
                    // too, and no message refused for the drain cap is
                    // tried again as they end.
                    if !self.tokens.revoke_draining(&thread).is_empty() {
                        self.ask_again(&thread);
                    }
                    self.drain_cap_refused.remove(&thread);
                    // Never kept: its answer arms no look at the turn
                    // ([`Msg::StopCheck`]), which is settled below.
                    self.transcripts.send_after(node, &HubFrame::Interrupt(ThreadOrder { id: done.clone(), thread: thread.clone() }));
                    self.sent_on.remove(&done);
                    self.orders.done(&done);
                    stopped_here = true;
                    continue;
                }
                // A compaction there takes a stop, never a steer.
                let takes = matches!(kept.order, Order::Interrupt { .. }) || !self.compacting.contains_key(&thread);
                let live = takes && (named || begun_here || handed_here) && running.is_some() && (kept.turn.is_none() || kept.turn == running);
                // One that went out before goes to a turn handed again, and
                // not heard of yet, only if it runs: the node may have run
                // that turn, with the steer, while it was away.
                let may_be_over = may_be_over || (kept.sent && !named && !shown);
                if let Some(only_running) = steer_mode(&speaks, &kept.order, may_be_over).filter(|_| live) {
                    behind_resent |= is_durable_steer(&kept.order);
                    again.push((kept, Some(only_running)));
                    continue;
                }
                // A durable steer of the hub's own sent and never answered
                // (its turn may have ended while the hub or the line was
                // down): sent again under its frame id to a node that hands
                // such a steer back, which answers what it came to (it does
                // a frame once), so a steer that missed its turn comes back
                // and is folded, and one given is not given twice.
                if kept.sent && is_hub_durable_steer(&kept.order) && speaks.durable_steer {
                    behind_resent = true;
                    again.push((kept, Some(false)));
                    continue;
                }
                // A member's or an agent's durable steer sent and never
                // answered (the connection it went out on was dying): sent
                // again under its frame id, only for a turn that runs on
                // the node now. One the node did already is answered from
                // its note of that frame; one that missed is handed back
                // and folded behind the thread's message, never lost. A
                // node that does not read `only_running` could start a
                // turn with it, so it is never sent one again.
                if kept.sent && is_durable_steer(&kept.order) && speaks.steer_only_running {
                    behind_resent = true;
                    again.push((kept, Some(true)));
                    continue;
                }
                // A durable steer that never went out, behind one sent
                // again: it follows that one to the node, in order, only
                // for a turn that runs there, so the node hands both back
                // in the order they were sent and they are folded so. A
                // node that reads neither keeps it unsent behind the one
                // sent again, until that one is answered
                // ([`Runner::release_kept`]).
                if behind_resent && !kept.sent && is_durable_steer(&kept.order) {
                    let mode = if is_hub_durable_steer(&kept.order) && speaks.durable_steer {
                        Some(false)
                    } else if speaks.steer_only_running {
                        Some(true)
                    } else {
                        None
                    };
                    again.push((kept, mode));
                    continue;
                }
                // Its turn is held after a limit, on no node: the word that
                // a claim was taken stays kept for its run again
                // ([`Runner::kept_revocations`]).
                if held && !kept.sent && is_turns_revocation(&kept.order) && (kept.turn.is_none() || kept.turn == running) {
                    again.push((kept, None));
                    continue;
                }
                // Its run again was handed and never begun there: sent again,
                // it says so. A node that has it still does it once, as it was.
                if !kept.sent && (kept.turn.is_none() || kept.turn == running) && Box::pin(self.tell_run_again(&thread, &kept.order)).await {
                    self.orders.done(&crate::orders::frame_id(&kept.order));
                    continue;
                }
                // Folded into the next message, or a stop with nothing left
                // to stop, or a steer only for its turn, or sent already:
                // done with either way.
                let done = crate::orders::frame_id(&kept.order);
                self.sent_on.remove(&done);
                self.orders.done(&done);
                if let (false, Some(steer)) = (kept.sent, Late::of(kept.order)) {
                    late.push(steer);
                }
            }
            if !again.is_empty() {
                let orders: Vec<(Order, bool)> = again.iter().filter_map(|(kept, mode)| mode.map(|only_running| (kept.order.clone(), only_running))).collect();
                self.kept.insert(thread.clone(), again.into_iter().map(|(kept, _)| kept).collect());
                for (order, only_running) in orders {
                    if !self.send_order(node, link, order, only_running).await {
                        break;
                    }
                }
            }
            // Settled before anything is folded, so what was steered for
            // the stopped turn never joins its message on the way out.
            if let (true, Some(message), Some(turn)) = (stopped_here, unanswered.as_deref(), running.as_deref()) {
                let carry_on = message.starts_with(AGAIN);
                self.settle_stopped_start(&thread, row.as_ref(), Some(turn), message, carry_on, true).await;
            }
            if !late.is_empty() {
                self.fold(&thread, late).await;
            }
        }
    }

    /// Whether a steer that went out is to be sent again before it is
    /// answered: its node, which still runs the thread, is away, or it went
    /// out on a connection of that node's that is not the present one (one
    /// that dropped), or before the hub started, either of which may have
    /// lost it. One on the present connection is answered there, in order,
    /// and is never sent again; nor is one sent to a node the thread has
    /// since left for another ([`Runner::send_kept`] sends only to the
    /// thread's node), so neither holds anything behind it. Which node it
    /// went to outlives the hub (`KeptOrder::node`): one sent before the hub
    /// started to a node the thread has since left holds nothing back
    /// either, so a thread that moved on (a cloud sandbox on a new link)
    /// never waits for its old node to come back.
    pub(super) fn awaits_resend(&self, thread: &ThreadId, kept: &crate::orders::KeptOrder) -> bool {
        let runner = self.transcripts.view(thread).and_then(|view| view.runner());
        let sent_on = self.sent_on.get(&crate::orders::frame_id(&kept.order));
        awaits_resend_on(runner.as_ref(), sent_on, kept.node.as_ref(), |node| self.outbox.connection(node))
    }

    /// [`sent_elsewhere`] of a kept order: it went out to a known node
    /// other than `target`.
    pub(super) fn went_elsewhere(&self, kept: &crate::orders::KeptOrder, target: Option<&NodeId>) -> bool {
        sent_elsewhere(self.sent_on.get(&crate::orders::frame_id(&kept.order)), kept.node.as_ref(), target)
    }

    /// A kept order that went out to a node its thread has since left, kept
    /// again as one never sent, on disk too: it goes in its place behind
    /// what waits ahead of it, and a late answer from the node it left
    /// folds nothing twice.
    pub(super) fn unsend(&mut self, kept: &mut crate::orders::KeptOrder) {
        let done = crate::orders::frame_id(&kept.order);
        self.sent_on.remove(&done);
        self.steers.remove(&done);
        self.orders.unsent(&done);
        kept.sent = false;
        kept.node = None;
    }

    /// Whatever was kept for a thread and never sent, now that nothing will
    /// send it (a hold over, a turn ended): its durable steers go into the
    /// thread's next message, the rest is dropped.
    pub(super) async fn drain_kept(&mut self, thread: &ThreadId) {
        let late = self.kept_steers(thread);
        if !late.is_empty() {
            self.fold(thread, late).await;
        }
    }

    /// [`Runner::drain_kept`] for a pickup let go for good
    /// ([`Runner::fence_pickup`]): what is not folded into its carry-on is
    /// queued as the hub puts a message back ([`REQUEUE_FAILED`]), so its
    /// being queued is no one acting on the thread and asks for no turn: it
    /// waits, held with the rest, until someone acts.
    pub(super) async fn drain_kept_held(&mut self, thread: &ThreadId) {
        let late = self.kept_steers(thread);
        if !late.is_empty() {
            Box::pin(self.fold_as(thread, late, REQUEUE_FAILED)).await;
        }
    }

    /// The steers kept for a thread that never went out, taken out; its
    /// kept stops and steers only for their turn are dropped. A durable
    /// steer sent already, whoever sent it, stays kept until its node
    /// answers: it may have carried it out, or will hand it back to be
    /// folded (or is sent it again when it is back, [`Runner::send_kept`]).
    /// A node's return settles its cut turns before what was kept is sent
    /// again, so this never loses one in between. A durable steer that
    /// never went out, behind one such, stays kept behind it too: folded
    /// now, it would come before the one sent earlier, which is folded
    /// only when its node hands it back. One sent to a node the thread has
    /// since left is no such: nothing hands it back, so it is folded in its
    /// place, ahead of what came after it.
    pub(super) fn kept_steers(&mut self, thread: &ThreadId) -> Vec<Late> {
        let Some(kept) = self.kept.remove(thread) else { return Vec::new() };
        let mut late = Vec::new();
        let mut unanswered = Vec::new();
        // A durable steer is kept ahead that may come back when it is sent
        // again: what never went out waits behind it.
        let mut behind = false;
        let runner = self.transcripts.view(thread).and_then(|view| view.runner());
        for mut kept in kept {
            let durable = is_durable_steer(&kept.order);
            // One that went out to a node the thread has since left: that
            // node never answers it here, and [`Runner::send_kept`] never
            // sends it to the thread's node as one sent. Folded now, in its
            // place, ahead of what came after it; behind one that waits to
            // be sent again, it waits as one never sent, behind that one.
            if durable && kept.sent && self.went_elsewhere(&kept, runner.as_ref()) {
                if !behind {
                    let done = crate::orders::frame_id(&kept.order);
                    self.sent_on.remove(&done);
                    self.steers.remove(&done);
                    self.orders.done(&done);
                    if let Some(steer) = Late::of(kept.order) {
                        late.push(steer);
                    }
                    continue;
                }
                self.unsend(&mut kept);
            }
            if durable && kept.sent {
                behind |= self.awaits_resend(thread, &kept);
                unanswered.push(kept);
                continue;
            }
            if durable && behind {
                unanswered.push(kept);
                continue;
            }
            let done = crate::orders::frame_id(&kept.order);
            self.sent_on.remove(&done);
            self.orders.done(&done);
            if let (false, Some(steer)) = (kept.sent, Late::of(kept.order)) {
                late.push(steer);
            }
        }
        if !unanswered.is_empty() {
            self.kept.insert(thread.clone(), unanswered);
        }
        late
    }

    /// What `thread`'s turn `turn` was told of claims taken from it while it
    /// was held or its node was away ([`is_turns_revocation`]), taken out for
    /// its run again ([`Runner::on_retry`], [`Runner::cut_as`]). Whatever else
    /// lets go of what is kept (the turn fenced, stopped or given up) drops
    /// them, as any steer only for its turn. One kept for an earlier turn is
    /// dropped too.
    pub(super) fn kept_revocations(&mut self, thread: &ThreadId, turn: Option<&str>) -> Vec<Late> {
        let Some(kept) = self.kept.remove(thread) else { return Vec::new() };
        let (told, rest): (Vec<_>, Vec<_>) = kept.into_iter().partition(|kept| !kept.sent && is_turns_revocation(&kept.order));
        if !rest.is_empty() {
            self.kept.insert(thread.clone(), rest);
        }
        let mut late = Vec::new();
        for kept in told {
            self.orders.done(&crate::orders::frame_id(&kept.order));
            if kept.turn.is_some() && kept.turn.as_deref() != turn {
                continue;
            }
            if let Order::Steer { text, mentions, by, id, channel, .. } = kept.order {
                late.push(Late { text, mentions, by, id, channel });
            }
        }
        late
    }

    /// Adds `order`, the word that a claim of `thread`'s was taken
    /// ([`is_turns_revocation`]), to the run again the hub holds for it
    /// ([`Runner::again`]: a held turn's, a cut one's), which runs whatever it
    /// says: nothing is queued, and nothing more is run for it. True once it
    /// is there. False for any other order, with no run again held, while a
    /// turn is open on its node (that one is told), and for someone outside's
    /// message, which the hub's words never go into.
    async fn tell_run_again(&mut self, thread: &ThreadId, order: &Order) -> bool {
        let Order::Steer { text, by, channel, .. } = order else { return false };
        if !is_turns_revocation(order) || !self.again.get(thread).is_some_and(|again| !matches!(again.by, Actor::Outside { .. })) {
            return false;
        }
        // A compaction open there runs ahead of it, and is told nothing.
        if !self.compacting.contains_key(thread) && self.transcripts.view(thread).is_some_and(|view| view.turn_open) {
            return false;
        }
        // Onto several threads' messages taken together, it says whose it is
        // ([`Runner::on_retry`]).
        let words = match self.joins_several(thread) {
            true => self.joined_words(thread, vec![(by.clone(), channel.sent_at, text.clone())]).await,
            false => text.clone(),
        };
        let Some(again) = self.again.get_mut(thread) else { return false };
        again.text = format!("{}\n\n{words}", again.text);
        again.attached = pill_proto::joined_attached(again.attached, channel.attached);
        again.in_transcript = false;
        if !again.via_parts.is_empty() {
            again.forget_channel_parts();
        }
        let again = again.clone();
        let mut folded = self.folded_in(thread, &again);
        folded.join(by);
        let summary = self.steered_summary(thread, &again.id);
        let mut turn_words = self.turn_words(thread, &again.id);
        turn_words.push(text.clone());
        steered_put(&mut self.again_steered, thread, &again.id, Steered { summary, folded, turn_words });
        // Handed before and never begun, with words in it already: the
        // message kept in case its harness never reads it says so too.
        if let Some(flight) = self.in_flight.get_mut(thread).filter(|flight| !flight.held && flight.message.id == again.id) {
            flight.message.text = again.text.clone();
            flight.message.in_transcript = false;
            self.keep_in_flight(thread);
        }
        self.keep_again_words(thread).await;
        true
    }

    /// `thread`'s carry-on as it reads now, more words told in it, where a
    /// cut's is kept on disk until its node begins it
    /// ([`Runner::hold_pickup`]): a hub restarted first loses none of them.
    /// Its words and whose they are alone change there, never the claims it
    /// is fenced by (`hold_pickup` would read those it has left). One kept as
    /// a person's stays theirs, whoever's words join it.
    async fn keep_again_words(&mut self, thread: &ThreadId) {
        let Some(again) = self.again.get(thread).cloned() else { return };
        let on_disk = self.transcripts.view(thread).and_then(|view| view.pending_recovery).filter(|pending| pending.held && again.id == format!("{AGAIN}{}", pending.seq));
        let Some(mut pending) = on_disk else { return };
        if let Some(by) = sender_of(&self.folded_in(thread, &again)).filter(|by| is_person(by) || !pending.by.as_ref().is_some_and(is_person)) {
            pending.by = Some(by);
        }
        pending.turn_words = self.turn_words(thread, &again.id);
        pending.text = Some(again.text);
        self.transcripts.set_durable(thread, Meta::PendingRecovery(Some(pending))).await;
    }

    /// What was kept unsent behind a durable steer that went out, once that
    /// one is answered ([`Runner::kept_steers`], [`Runner::send_kept`]), or
    /// for a turn its node was only now handed
    /// ([`Runner::send_kept_behind_start`]): the orders at the front of the
    /// thread's kept, up to the next durable steer still waiting for its
    /// answer, go now, in order. One sent to a node the thread has since
    /// left waits for none ([`Runner::went_elsewhere`]): it goes as one never
    /// sent, in its place, so nothing behind it overtakes it. Each goes to
    /// the node where [`Runner::on_order`] would send it: the one ahead was
    /// given (`answered_ok`), and the turn it was for still runs there,
    /// handed, and takes it (a compaction there takes a stop, never a
    /// steer). One whose node is away while its turn runs waits for it. Else a
    /// durable steer goes into the thread's next message, right after the one
    /// just answered (folded first when it was handed back, so never overtaken
    /// by what came after it), and the rest is dropped. So it is with every
    /// steer once a stop of that turn went past them ([`Runner::on_order`]):
    /// none follows it into the turn it ends. One its node has answered
    /// already is kept no longer: `answered_ok` is false then too
    /// ([`Runner::stop_answered`]). A turn held after a limit keeps them all,
    /// unsent, for the message it is run again with, as `on_order` keeps a
    /// steer then. Never left behind with nothing to send it.
    pub(super) async fn release_kept(&mut self, thread: &ThreadId, answered_ok: bool) {
        if self.retrying.get(thread).is_some_and(|r| r.held) {
            return;
        }
        let Some(kept) = self.kept.get(thread) else { return };
        let runner = self.transcripts.view(thread).and_then(|view| view.runner());
        let ahead = kept.iter().position(|kept| kept.sent && is_durable_steer(&kept.order) && !self.went_elsewhere(kept, runner.as_ref())).unwrap_or(kept.len());
        if !kept[..ahead].iter().any(|kept| self.still_to_go(kept, runner.as_ref())) {
            return;
        }
        let running = self.thread(thread).await.filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn).map(|turn| turn.to_string());
        let Some(mut kept) = self.kept.remove(thread) else { return };
        // A stop still to go keeps its place, behind what came before it.
        let stopping = kept.iter().any(|kept| kept.sent && matches!(kept.order, Order::Interrupt { .. }) && (kept.turn.is_none() || kept.turn == running));
        let rest = kept.split_off(ahead);
        let node = runner.and_then(|node| self.taken_link(thread, &node).map(|link| (node, link)));
        let open = self.transcripts.view(thread).is_some_and(|view| view.turn_open) || self.handed_running(thread, running.as_deref());
        let compacting = self.compacting.contains_key(thread);
        let mut keep = Vec::new();
        let mut send = Vec::new();
        let mut late = Vec::new();
        for mut kept in kept {
            // Sent, and ahead of any that waits for its answer: to a node the
            // thread has since left.
            if kept.sent && is_durable_steer(&kept.order) {
                self.unsend(&mut kept);
            }
            if kept.sent {
                keep.push(kept);
                continue;
            }
            let stopped = stopping && matches!(kept.order, Order::Steer { .. });
            let runs = answered_ok && !stopped && running.is_some() && (kept.turn.is_none() || kept.turn == running);
            match &node {
                Some((_, (_, speaks))) if runs && open && takes_steer(speaks, &kept.order) && (!compacting || matches!(kept.order, Order::Interrupt { .. })) => {
                    send.push(kept.order.clone());
                    keep.push(kept);
                }
                // Its node is away while its turn runs: sent when it is back.
                None if runs => keep.push(kept),
                _ => {
                    let done = crate::orders::frame_id(&kept.order);
                    self.sent_on.remove(&done);
                    self.orders.done(&done);
                    if let Some(steer) = Late::of(kept.order) {
                        late.push(steer);
                    }
                }
            }
        }
        keep.extend(rest);
        if !keep.is_empty() {
            self.kept.insert(thread.clone(), keep);
        }
        if let Some((node, link)) = node {
            for order in send {
                if !self.send_order(&node, link, order, false).await {
                    break;
                }
            }
        }
        if !late.is_empty() {
            self.fold(thread, late).await;
        }
    }

    /// Whether the node answered a stop of `thread`'s running turn, which
    /// runs on until it says that turn ended: one was asked for
    /// ([`Runner::stop_asked`]), and none is kept or held still to go.
    pub(super) async fn stop_answered(&self, thread: &ThreadId) -> bool {
        let Some(asked) = self.stop_asked.get(thread) else { return false };
        let waits = self.kept.get(thread).is_some_and(|kept| kept.iter().any(|kept| matches!(kept.order, Order::Interrupt { .. }))) || self.chunked.preps.holds_stop(thread);
        !waits && self.thread(thread).await.is_some_and(|row| row.turn.as_ref().is_some_and(|turn| turn.as_str() == asked))
    }

    /// Whether `message`, taken up again for `thread`, holds the words of
    /// someone other than the hub: theirs alone ([`QueuedMessage::word`]),
    /// or folded into the hub's ([`Runner::again_steered`]).
    pub(super) fn holds_others(&self, thread: &ThreadId, message: &QueuedMessage) -> bool {
        others_held(&self.again_steered, thread, message)
    }

    /// Whether `message`, a run again of `thread`'s (an `AGAIN` id), holds
    /// more than the hub's own prompts: someone else's words
    /// ([`Runner::holds_others`]), files, or any words that are none of those
    /// prompts. What is noted of whose words it holds is gone after a restart;
    /// what it says is not. What it says of claims taken is among them, told
    /// durably or only for its turn: a run again that fails unread is told it
    /// again. Only one that fails for good lets go of what was told for its
    /// turn alone ([`Runner::tells_turn_alone`]).
    pub(super) fn carries_words(&self, thread: &ThreadId, message: &QueuedMessage) -> bool {
        self.holds_others(thread, message) || !message.attachments.is_empty() || hub_prompt_rest_for(&message.text, &self.run_again_prompts(), true).is_none_or(|rest| !rest.is_empty())
    }

    /// Whether `message`, a run again of `thread`'s its harness never read,
    /// says nothing but the hub's own prompts and that claims were taken,
    /// each told only for the turn ([`Steered::turn_words`]). Once that turn
    /// failed for good, with no watch to resume it, nobody is left to tell:
    /// put back in its queue it would start the thread again. What was told
    /// durably of a claim, or is not known to be only for the turn, is never
    /// let go.
    pub(super) fn tells_turn_alone(&self, thread: &ThreadId, message: &QueuedMessage) -> bool {
        let words = self.turn_words(thread, &message.id);
        !words.is_empty()
            && !self.holds_others(thread, message)
            && message.attachments.is_empty()
            && hub_prompt_rest_for(&message.text, &self.run_again_prompts(), true).is_some_and(|rest| without_turn_words(&rest, &words).is_empty())
    }

    /// What is noted of the message `id` of `thread`'s as told only for its
    /// turn ([`Steered::turn_words`]).
    pub(super) fn turn_words(&self, thread: &ThreadId, id: &str) -> Vec<String> {
        self.noted(thread, id).map(|noted| noted.turn_words.clone()).unwrap_or_default()
    }

    /// Notes `words` of the message `id` of `thread`'s as told only for its
    /// turn, beside all that is noted for it.
    pub(super) fn note_turn_words(&mut self, thread: &ThreadId, id: &str, words: Vec<String>) {
        if words.is_empty() {
            return;
        }
        let mut noted = self.noted(thread, id).cloned().unwrap_or_default();
        noted.turn_words.extend(words);
        steered_put(&mut self.again_steered, thread, id, noted);
    }

    /// The summary noted for the message `id` of `thread`'s that holds
    /// someone else's words folded into the hub's ([`Runner::again_steered`]).
    pub(super) fn steered_summary(&self, thread: &ThreadId, id: &str) -> Option<&'static str> {
        steered_of(&self.again_steered, thread, id)
    }

    /// Notes, for the carry-on `id` made for `thread`, whether it holds
    /// someone else's words folded into the hub's (`steered`: its summary
    /// says so) and whose words it holds (`folded`), and nothing else
    /// ([`Runner::note_turn_words`] goes after it). Only that id: another
    /// message of the thread's keeps what was noted for it.
    pub(super) fn mark_steered(&mut self, thread: &ThreadId, id: &str, steered: bool, folded: Folded) {
        let summary = steered.then_some(RESUMED_WITH_QUEUED);
        steered_put(&mut self.again_steered, thread, id, Steered { summary, folded, turn_words: Vec::new() });
    }

    /// All that is noted for the message `id` of `thread`'s.
    pub(super) fn noted(&self, thread: &ThreadId, id: &str) -> Option<&Steered> {
        steered_noted(&self.again_steered, thread, id)
    }

    /// Whose words `message` of `thread`'s holds: as noted for it when it
    /// was folded from several's, else everyone's whose messages a turn took
    /// together as it (`QueuedMessage::coalesced_from`), else its sender's
    /// alone.
    pub(super) fn folded_in(&self, thread: &ThreadId, message: &QueuedMessage) -> Folded {
        match self.noted(thread, &message.id) {
            Some(noted) if !noted.folded.senders.is_empty() => noted.folded.clone(),
            _ if message.coalesced_from.len() > 1 => Folded::of(&message.coalesced_from),
            _ => Folded::of([message.word()]),
        }
    }

    /// Whether what joins `thread`'s next run goes onto several threads'
    /// messages its turn took together: the last part is one sender's, so
    /// words with no line of their own would read as that sender's.
    pub(super) fn joins_several(&self, thread: &ThreadId) -> bool {
        let several = |message: &QueuedMessage| message.coalesced_from.len() > 1;
        self.again.get(thread).is_some_and(several) || self.in_flight.get(thread).is_some_and(|flight| several(&flight.message))
    }

    /// Steers' words (`said`: whose, when sent, the words) as they join
    /// several threads' messages taken together: each under its own line
    /// that names its sender ([`pill_record::joined_since`]).
    pub(super) async fn joined_words(&self, thread: &ThreadId, said: Vec<(Actor, Option<Millis>, String)>) -> String {
        let (who, at) = (said.iter().map(|(by, ..)| by.clone()).collect::<Vec<_>>(), thread.clone());
        // One whose names can not be read is still told apart, by its id.
        let read = move |store: &SqliteStore| -> Result<Vec<SenderNames>, StoreError> {
            let names = once_each(|by| sender_names(store, by, &at).unwrap_or_default());
            Ok(who.iter().map(names).collect())
        };
        let names = self.record.read_fast(read).await.unwrap_or_default();
        let named = |n: usize, by: &Actor| joined_by(by, thread, names.get(n).unwrap_or(&SenderNames::default()));
        said.iter().enumerate().map(|(n, (by, at, text))| pill_record::joined_since(&named(n, by), *at, text)).collect::<Vec<_>>().join("\n\n")
    }

    pub(super) fn clear_steered(&mut self, thread: &ThreadId, id: &str) -> Option<Steered> {
        steered_clear(&mut self.again_steered, thread, id)
    }

    pub(super) fn move_steered(&mut self, thread: &ThreadId, from: &str, to: &str) {
        steered_move(&mut self.again_steered, thread, from, to);
    }

    /// Forgets what was noted for the messages of `thread`'s no longer
    /// anywhere to be run: not its carry-on, not in its queue (`row`), not
    /// the message its turn was handed.
    pub(super) fn prune_steered(&mut self, thread: &ThreadId, row: Option<&Thread>) {
        let again = self.again.get(thread).map(|message| message.id.as_str());
        let flight = self.in_flight.get(thread).map(|flight| flight.message.id.as_str());
        let live = |id: &str| Some(id) == again || Some(id) == flight || row.is_some_and(|row| row.queued.iter().any(|queued| queued.id == id));
        steered_keep(&mut self.again_steered, thread, live);
    }

    /// Who `message` is from, as a node that reads the hub's own messages as
    /// such (`system`) or not is told it ([`from_of`]): a
    /// message of the hub's with someone else's words folded into it says
    /// a queued message is in it, never only what the hub said.
    pub(super) fn sender_for(&self, system: bool, thread: &ThreadId, message: &QueuedMessage) -> MessageFrom {
        steered_from(self.steered_summary(thread, &message.id), &message.by, thread, &message.text, system)
    }

    /// Who wrote a steer for `thread`, as its agent is told right above
    /// its words ([`sender_message_context`]): the record is read for the
    /// sender's names only where the tag names them, on the point-lookup
    /// readers ([`Record::read_fast`]), never behind a long read.
    pub(super) async fn steer_sender_tag(&self, by: &Actor, thread: &ThreadId, text: &str, via: Option<&str>, sent_at: Option<Millis>) -> Option<String> {
        let names = match needs_sender_names(by, thread, text, via) {
            true => {
                let (who, at) = (by.clone(), thread.clone());
                self.record.read_fast(move |store| sender_names(store, &who, &at)).await.unwrap_or_default()
            }
            false => SenderNames::default(),
        };
        sender_message_context(by, thread, text, via, None, &names, SentWhen::steered(sent_at, self.clock.now()))
    }

    /// What waits in the queue of `row`, a thread whose turn takes the
    /// message `taking` ([`pending_queue_note`]).
    pub(super) async fn pending_behind(&self, row: &Thread, taking: &str, reader: QueueReader) -> Option<String> {
        if row.contact_conversation() {
            return None;
        }
        let (at, taking) = (row.clone(), taking.to_owned());
        self.record.read_fast(move |store| Ok(pending_queue_note_of(store, &at, Some(&taking), reader))).await.ok().flatten()
    }

    /// What waits unread in `thread`'s queue beside the message its running
    /// turn takes ([`pending_queue_note`]), read on the point-lookup readers
    /// ([`Record::read_fast`]). None when nothing does, which reads its row
    /// alone.
    pub(super) async fn pending_queue_note(&self, thread: &ThreadId) -> Option<String> {
        let offered = offered_by(&self.tools, thread);
        let id = thread.clone();
        self.record
            .read_fast(move |store| {
                let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(None) };
                let taking = row.may_take().map(str::to_owned);
                if row.contact_conversation() || !row.queued.iter().any(|m| taking.as_deref() != Some(m.id.as_str())) {
                    return Ok(None);
                }
                let caller = crate::tools::caller_in(store, &id)?;
                let reader = QueueReader::of(&exposed_for(store, &offered, &id, &caller)?);
                Ok(pending_queue_note_of(store, &row, taking.as_deref(), reader))
            })
            .await
            .ok()
            .flatten()
    }

    /// A thread's turn ended: what was sent for it has nothing left to
    /// reach, and goes; what was never sent stays, to be folded into the
    /// next message when the node is back. Most turns have nothing kept,
    /// and touch no disk.
    ///
    /// A durable steer sent and not answered stays, whoever sent it, until
    /// its node answers (or is sent it again when it is back): it may hand
    /// it back, and the turn's end may reach the hub before its answer.
    pub(super) fn orders_turn_ended(&mut self, thread: &ThreadId) {
        let Some(kept) = self.kept.get_mut(thread) else { return };
        if !kept.iter().any(|kept| kept.sent) {
            return;
        }
        let orders = self.orders.clone();
        let sent_on = &mut self.sent_on;
        kept.retain(|kept| {
            if kept.sent && !is_durable_steer(&kept.order) {
                let done = crate::orders::frame_id(&kept.order);
                sent_on.remove(&done);
                orders.done(&done);
                return false;
            }
            true
        });
        if kept.is_empty() {
            self.kept.remove(thread);
        }
    }

    /// The turns a node held that it says are no longer live, when it is
    /// back: each was cut, and is taken up again like any cut turn, unless
    /// someone stopped it meanwhile: that one ends stopped (B47 Review 2
    /// R5). Its end, if the node still sends one, changes nothing.
    ///
    /// `conn` is the connection the node said `live` on: a turn handed on
    /// that same connection was handed after it said so, and is never cut
    /// for not being among it ([`cut_on_settle`]). Nor is one whose start
    /// came on it since (`open`: what was open there as it was welcomed): a
    /// turn the node ran while it was away, its end on its way behind its
    /// start. Each turn cut is stopped
    /// on the node at once (`interrupt:{thread}:away:{started}`, the same
    /// id a later hand-off sends), never left running there unowned until
    /// the thread is next handed something.
    ///
    /// A compaction of the hub's own it comes back without is no turn of the
    /// record's, standalone or with one waiting behind it: let go of on its
    /// own, first ([`Runner::compaction_lost_or_unread`]), never cut as one. The turn
    /// waiting runs its message with the reconcile that follows.
    pub(super) async fn settle(&mut self, node: &NodeId, conn: u64, live: &[ThreadId], open: &HashMap<ThreadId, u64>) {
        for (thread, view) in self.transcripts.threads_on(node) {
            let handed_here = self.handed.get(&thread).is_some_and(|(to, on, _, _)| to == node && *on == conn);
            // Nor one whose start came since it said so: its end is on its
            // way behind it, as a turn's ([`cut_on_settle`]).
            let begun_since = view.turn_open && !was_open(&view, open.get(&thread).copied());
            if !live.contains(&thread) && !handed_here && !begun_since {
                Box::pin(self.compaction_lost_or_unread(node, &thread, &view)).await;
            }
        }
        // Taken up again in Ranked Outcomes order, spread apart, so a node
        // or host that came back never starts every harness at once (HC-R2).
        let gone: Vec<(ThreadId, ThreadView)> = self.transcripts.threads_on(node).into_iter().filter(|(thread, view)| cut_on_settle(view, thread, live, open.get(thread).copied(), self.handed.get(thread), node, conn)).collect();
        let order = self.in_recovery_order(gone.iter().map(|(thread, _)| thread.clone()).collect()).await;
        let mut taken_up = 0;
        for thread in order {
            let Some((_, view)) = gone.iter().find(|(id, _)| *id == thread).cloned() else { continue };
            let why = "its node came back without it";
            self.transcripts.set(&thread, Meta::Cut(view.started_seq));
            // Stopped there now, if it is still going: never left to run on
            // as a turn the hub no longer holds open (its MCP calls refused
            // as ended), whether it is taken up again, ends stopped or ends
            // spent below.
            let id = format!("interrupt:{thread}:away:{}", view.started_seq);
            self.transcripts.send_after(node, &HubFrame::Interrupt(ThreadOrder { id, thread: thread.clone() }));
            self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
            let turn = self.thread(&thread).await.and_then(|row| row.turn);
            let stopped = turn.is_some() && self.is_user_stopped(&thread, turn.as_ref());
            // A node that comes back without the turn again and again with
            // no progress between (a boot loop) stops taking it up.
            let spent = if stopped || turn.is_none() {
                false
            } else {
                let progress = self.progress_since(&thread, view.started_seq, view.last_seq + 1, None).await;
                match self.count_crash(&thread, view.last_seq + 1, progress, false).await {
                    CrashStep::Spent(spent) => {
                        self.tell_crash_spent(&thread, view.last_seq + 1, why, spent).await;
                        true
                    }
                    CrashStep::Resume(_) => false,
                }
            };
            // Spread before it is cut: the record's start of the turn
            // taken up hands it no sooner than its place says.
            if !stopped && !spent {
                self.stagger(&thread, taken_up);
            }
            if !stopped && !spent && self.cut(&thread, view.last_seq + 1, Some(why.into())).await {
                taken_up += 1;
                continue;
            }
            if !stopped && !spent {
                self.clear_resume_wait(&thread);
            }
            if stopped {
                // Stopped while its node was away: the stop is its end,
                // never a run again (B47 Review 2 R5).
                let why = "it was stopped while its node was away";
                self.transcripts.set(&thread, Meta::Outcome { outcome: TurnOutcome::Interrupted, error: Some(why.into()) });
                self.end_turn(&thread, format!("turn-ended:{thread}:stopped-away:{}", view.started_seq), HowEnded::Interrupted, Some(why.into())).await;
            } else if spent {
                self.end_turn(&thread, format!("turn-ended:{thread}:boot-loop:{}", view.started_seq), HowEnded::Failed, Some(why.into())).await;
            }
        }
        // And the turns the hub ended while it was away past its time.
        self.recover_pending(node, taken_up).await;
    }

    /// Steers whose turn was gone before they reached it, or that the node
    /// turned down: none is lost. They go into the thread's next message,
    /// after the carry-on one if its turn was cut, or as a message of their
    /// own. The member is told of those he sent in the app; what the hub or
    /// an agent sent (an ask's answer, a wake, another thread's
    /// `thread_steer`), and what came in on a line (his own messages there
    /// too), just goes on into the next turn, with no notice.
    ///
    /// Those from one sender on one line fold into one message that keeps
    /// where they came from, who sent them and their files, as they came
    /// ([`fold_runs`]); a stretch of others folds into one as before. Each
    /// is its own message, in the order they were sent.
    ///
    /// A message of their own is kept in the record, in the thread's queue
    /// (`hub.steer_folded`), so a hub that restarts, or a thread that waits
    /// long (blocked by an ask, its project paused, no room), loses none of
    /// it. It is a member's when a member sent one of them: its turn then
    /// waits for a person. Only a cut or held turn's carry-on (`again`)
    /// takes them itself, as that message is run next anyway: kept on disk
    /// with it where it is ([`Runner::keep_again_words`]).
    pub(super) async fn fold(&mut self, thread: &ThreadId, steers: Vec<Late>) {
        Box::pin(self.fold_as(thread, steers, "")).await;
    }

    /// Whether what the node of `thread` was handed last, by its transcript,
    /// is a compaction of the hub's own ahead of the running turn's message.
    async fn handed_compaction_first(&self, thread: &ThreadId) -> bool {
        let Some(sent) = self.transcripts.view(thread).map(|view| view.sent).filter(|sent| sent_parts(sent).1.starts_with(COMPACT_MESSAGE)) else { return false };
        let running = self.thread(thread).await.filter(|row| row.state == ThreadState::Running);
        running.is_some_and(|row| compaction::compaction_sent(&sent, &row).is_some() || compaction::standalone_message(&sent).is_some())
    }

    /// [`Runner::fold`], each message of its own queued under a command id
    /// that starts with `prefix` ([`REQUEUE_FAILED`]: put back by the hub,
    /// no reason to run it).
    async fn fold_as(&mut self, thread: &ThreadId, steers: Vec<Late>, prefix: &str) {
        // A stale-work steer that missed its turn wakes nothing: it is told
        // on the thread's next turn instead (HM-9b).
        let ids: Vec<String> = steers.iter().map(|late| late.id.clone()).collect();
        let stale = self.stale_work.fold_out(thread, &ids);
        let any_stale = stale.iter().any(|stale| *stale);
        let steers: Vec<Late> = steers.into_iter().zip(stale).filter(|(_, stale)| !stale).map(|(late, _)| late).collect();
        if any_stale && steers.is_empty() {
            return;
        }
        // An archived thread takes nothing more: the record keeps none of
        // it (`hub.steer_folded` skips it). Whoever's words they were, the
        // member is told they were not kept, never that they wait for a
        // next message that will not come; the hub's own go with no notice.
        // So with one whose project is archived: it has no next message.
        if self.thread_let_go(thread).await == Some(true) {
            self.fold_archived(thread, &steers).await;
            return;
        }
        let at = self.clock.now();
        let runs = fold_runs(steers, at);
        // The member is told of what he sent in the app; what came in on a
        // line goes on into the thread's next message as it would have
        // waited in its queue, with no notice.
        // Behind a compaction, they wait for the turn's own message, which
        // has not run yet either: nothing missed, nothing to tell. So behind
        // one this hub does not hold, by what its node was last handed.
        let compacting = self.compacting.contains_key(thread);
        let members: usize = if compacting || self.handed_compaction_first(thread).await { 0 } else { runs.iter().map(|run| run.members).sum() };
        // Named by the steers folded, never by the time: two folds in one
        // millisecond are two commands.
        let named = runs.iter().flat_map(|run| run.ids.iter().cloned()).collect::<Vec<_>>().join("+");
        if members > 0 {
            let text = format!(
                "{} sent into a turn of thread {thread} did not reach it; {} the thread's next message.",
                if members == 1 { "A message" } else { "Messages" },
                if members == 1 { "it is" } else { "they are" },
            );
            self.notice(text, format!("steer-late:{thread}:{named}"), Some(thread)).await;
        }
        let mut runs = runs.into_iter().peekable();
        // A carry-on its node has not been handed yet takes those no line
        // brought, up to the first that one did: that one and all after it
        // keep where they came from, who sent them and their files, and wait
        // right behind the carry-on, in order. One it was handed has gone,
        // and what is added to it now would be lost. Handed on this run of
        // the hub, or written down as handed before it went out (a hub
        // restarted since, or one whose hand-over was let go by the end of
        // an earlier turn).
        let unhanded_again = self.again.contains_key(thread) && !self.again_handed(thread);
        // Never into someone else's words, though: they wait behind it.
        let theirs = self.again.get(thread).is_some_and(|message| matches!(message.by, Actor::Outside { .. }));
        if unhanded_again && !theirs {
            let several = self.joins_several(thread);
            let mut joined = false;
            while let Some(mut run) = runs.next_if(|run| run.plain) {
                joined = true;
                if several {
                    run.text = self.joined_words(thread, std::mem::take(&mut run.said)).await;
                }
                // Someone else's words in the hub's own: its summary says
                // so, and whose words it holds now is noted.
                if let Some(again) = self.again.get(thread) {
                    let id = again.id.clone();
                    let mut senders = self.folded_in(thread, again);
                    senders.join_all(&run.folded);
                    let summary = if run.others { Some(RESUMED_WITH_QUEUED) } else { self.steered_summary(thread, &id) };
                    let turn_words = self.turn_words(thread, &id);
                    steered_put(&mut self.again_steered, thread, &id, Steered { summary, folded: senders, turn_words });
                }
                if let Some(message) = self.again.get_mut(thread) {
                    words_join(&mut message.opened_file, &mut message.by, &run.folded);
                    joined_anew(message, &run);
                    if !run.text.is_empty() {
                        message.text = if message.text.is_empty() { run.text } else { format!("{}\n\n{}", message.text, run.text) };
                        // Its parts, if it joins several, no longer tell
                        // its words.
                        if !message.via_parts.is_empty() {
                            message.forget_channel_parts();
                        }
                        // Words joined from several sends are the hub's own
                        // block only when each was ([`fold_runs`]).
                        message.attached = pill_proto::joined_attached(message.attached, run.channel.attached);
                    }
                    merge_tags(&mut message.mentions, &run.mentions);
                    keep_routine(message, &run.channel);
                    // A member's files sent from the app go with his words.
                    message.attachments.extend(run.channel.attachments);
                }
            }
            if joined {
                Box::pin(self.keep_again_words(thread)).await;
            }
        }
        // A turn held after a limit is run again with `again`: what no line
        // brought, up to the first that one did, goes with it.
        let held = self.retrying.get(thread).is_some_and(|r| r.held) && !self.again.contains_key(thread);
        if held {
            let plain: Vec<FoldRun> = std::iter::from_fn(|| runs.next_if(|run| run.plain)).collect();
            if !plain.is_empty() {
                self.carry(thread, plain, at).await;
            }
        }
        let rest: Vec<FoldRun> = runs.collect();
        if rest.is_empty() {
            return;
        }
        // Behind the message the running turn took: the one its node was
        // handed, or, while the turn waits to be handed (a lease, its
        // node), the head of its queue, which it is to take. A held turn
        // took its message already, and a carry-on not handed yet runs
        // first, ahead of the queue: these go right behind it, ahead of
        // whatever waits there.
        let after = match self.thread(thread).await {
            // Behind a compaction: the turn's own message, first in its
            // queue, never the compaction's.
            Some(row) if row.state == ThreadState::Running && compacting => row.queued.first().map(|message| message.id.clone()),
            Some(row) if row.state == ThreadState::Running && !held && !unhanded_again => {
                let view = self.transcripts.view(thread);
                let turn = row.turn.map(|turn| turn.to_string());
                let open = view.as_ref().is_some_and(|view| view.turn_open) || self.handed_running(thread, turn.as_deref());
                let sent = view.map(|view| view.sent).unwrap_or_default();
                fold_after(&sent, turn.as_deref(), open, row.queued.first().map(|message| message.id.as_str()))
            }
            _ => None,
        };
        // Each kept in the record, in the thread's queue, in order: a hub
        // that restarts, or a thread that waits long, loses none of it.
        let mut unqueued = Vec::new();
        let mut rest = rest.into_iter();
        for run in rest.by_ref() {
            let folded = Command::HubSteerFolded(late_folded(thread, &run, after.clone()));
            // Queued (its event asks for the thread's turn), or the thread
            // is archived and takes nothing more.
            match self.record.hub(format!("{prefix}steer-folded:{thread}:{}", run.ids.join("+")), folded).await {
                // The hub's words with someone else's among them: its
                // summary says a queued message is in it.
                // Several senders' words in it: whose they are is noted.
                Ok(applied) => {
                    if let Some(queued) = queued_as(&applied) {
                        steered_put(&mut self.again_steered, thread, &queued, Steered { summary: folded_summary(&run), folded: run.folded.clone(), ..Default::default() });
                    }
                }
                // Folded already under this very id (named by the steers
                // it holds): the hub stopped after the record took the fold
                // and before it was written down as taken, and takes it
                // again as it starts. Those steers are in the queue: never
                // carried as well.
                Err(Rejected::IdReused { .. }) => {
                    eprintln!("pill-hub: messages that did not reach thread {thread}'s turn were queued already ({}); not again", run.ids.join("+"));
                }
                Err(err) => {
                    eprintln!("pill-hub: messages that did not reach thread {thread}'s turn could not be queued, kept for its next turn: {err}");
                    unqueued.push(run);
                    break;
                }
            }
        }
        // What the record could not take is kept for the thread's next turn
        // here, and what came after it, so none overtakes another.
        unqueued.extend(rest);
        if !unqueued.is_empty() {
            self.carry(thread, unqueued, at).await;
        }
    }

    /// Steers that missed their turn in a thread archived since, or whose
    /// project was: nothing takes them now. The member is told of each that was not the hub's
    /// own (theirs, a line's, an agent's, a routine's), in one notice, so
    /// none goes without a word ([`told_ids`]).
    pub(super) async fn fold_archived(&mut self, thread: &ThreadId, steers: &[Late]) {
        let what = archived_what(self.thread(thread).await.map(|row| row.state));
        for late in steers {
            eprintln!("pill-hub: steer {} for thread {thread} missed its turn after {what} was archived; it is not delivered", late.id);
        }
        let ids = told_ids(steers);
        if ids.is_empty() {
            return;
        }
        let text = archived_notice(thread, ids.len(), what);
        self.notice(text, format!("steer-archived:{thread}:{}", ids.join("+")), Some(thread)).await;
    }

    /// A thread was archived: what was kept for it and never sent has no
    /// turn to reach. Its stops and steers only for their turn are dropped;
    /// its durable steers too, with an archived notice ([`Runner::fold`]),
    /// never left on disk until some node comes back. A durable steer that
    /// went out stays until its node answers only when that node still runs
    /// the thread, is connected, and is no cloud sandbox about to be torn
    /// down ([`answered_after_archive`]): the node is told to archive the
    /// thread after it, in order, and handed back, it is told the same. Any
    /// other would wait for an answer that never comes: it is dropped now,
    /// and the member told it may not have reached the thread.
    pub(super) async fn discard_kept_archived(&mut self, thread: &ThreadId) {
        let Some(kept) = self.kept.remove(thread) else { return };
        let runner = self.transcripts.view(thread).and_then(|view| view.runner());
        let sandbox_bound = self.sandbox_links.as_ref().is_some_and(|links| links.binding(thread).is_some());
        let mut late = Vec::new();
        let mut unanswered = Vec::new();
        let mut dropped = Vec::new();
        for kept in kept {
            let done = crate::orders::frame_id(&kept.order);
            if kept.sent && is_durable_steer(&kept.order) {
                let sent = sent_node_of(self.sent_on.get(&done), kept.node.as_ref());
                if answered_after_archive(sent, runner.as_ref(), |node| self.outbox.connected(node), sandbox_bound) {
                    unanswered.push(kept);
                    continue;
                }
                self.sent_on.remove(&done);
                self.steers.remove(&done);
                self.orders.done(&done);
                if let Some(steer) = Late::of(kept.order) {
                    dropped.push(steer);
                }
                continue;
            }
            self.sent_on.remove(&done);
            self.orders.done(&done);
            if let (false, Some(steer)) = (kept.sent, Late::of(kept.order)) {
                late.push(steer);
            }
        }
        if !unanswered.is_empty() {
            self.kept.insert(thread.clone(), unanswered);
        }
        // Those that went out first, as they came: they may have reached
        // the thread, or not.
        let what = archived_what(self.thread(thread).await.map(|row| row.state));
        for steer in &dropped {
            eprintln!("pill-hub: steer {} for thread {thread} was never answered before {what} was archived; it is let go", steer.id);
        }
        let ids = told_ids(&dropped);
        if !ids.is_empty() {
            let text = archived_unanswered_notice(thread, ids.len(), what);
            self.notice(text, format!("steer-archived-unanswered:{thread}:{}", ids.join("+")), Some(thread)).await;
        }
        if !late.is_empty() {
            self.fold(thread, late).await;
        }
    }

    /// Folded steers the record does not keep: run next in the thread's
    /// carry-on (`again`), made for them where there is none, with the
    /// channel, the sender and the files of the first that has them.
    pub(super) async fn carry(&mut self, thread: &ThreadId, mut runs: Vec<FoldRun>, at: Millis) {
        // A carry-on its node was handed already has gone: what is added to
        // it would go with it when the node's answer takes it away. A fresh
        // one takes these.
        if self.again_handed(thread) {
            self.again.remove(thread);
        }
        // Onto several threads' messages, those in hand of a held turn too
        // (its run again takes these): each says whose it is. What a line
        // brought says so by itself, but not once it joins theirs.
        if self.joins_several(thread) {
            let onto = self.again.contains_key(thread);
            for run in runs.iter_mut().filter(|run| run.plain || onto) {
                run.text = self.joined_words(thread, std::mem::take(&mut run.said)).await;
            }
        }
        // Whose words it holds once these join it: those it held already,
        // and each run's.
        let mut senders = self.again.get(thread).map(|message| self.folded_in(thread, message)).unwrap_or_default();
        for run in &runs {
            senders.join_all(&run.folded);
        }
        let made = !self.again.contains_key(thread);
        let message = self.again.entry(thread.clone()).or_insert_with(|| {
            let first = runs.first();
            let by = first.map(|run| run.by.clone()).unwrap_or(Actor::Hub);
            let channel = first.map(|run| run.channel.clone()).unwrap_or_default();
            let mut message = channel.message(&format!("{AGAIN}steer-{at}"), "", &by, at, Vec::new());
            message.attachments.clear();
            message
        });
        // Someone else's words in the hub's own: its summary says so, and
        // whose words it holds is noted.
        let id = message.id.clone();
        let summary = if runs.iter().any(|run| run.others) { Some(RESUMED_WITH_QUEUED) } else { steered_of(&self.again_steered, thread, &id) };
        let turn_words = steered_noted(&self.again_steered, thread, &id).map(|noted| noted.turn_words.clone()).unwrap_or_default();
        steered_put(&mut self.again_steered, thread, &id, Steered { summary, folded: senders, turn_words });
        // Made from the first run, it keeps that run's parts while its
        // words are that run's alone; anything else's words make them no
        // longer tell it.
        for (n, run) in runs.into_iter().enumerate() {
            carried_by(message, &run);
            joined_anew(message, &run);
            if !run.text.is_empty() {
                message.text = if message.text.is_empty() { run.text } else { format!("{}\n\n{}", message.text, run.text) };
                if (n > 0 || !made) && !message.via_parts.is_empty() {
                    message.forget_channel_parts();
                }
            }
            // Made from the first run, it is what that run was; anything
            // joined after keeps it the hub's own block only when it was too.
            if n > 0 || !made {
                message.attached = pill_proto::joined_attached(message.attached, run.channel.attached);
            }
            merge_tags(&mut message.mentions, &run.mentions);
            keep_routine(message, &run.channel);
            message.attachments.extend(run.channel.attachments);
        }
        if made {
            self.want(thread).await;
        }
    }

    /// Whether the thread's carry-on (`again`) was handed to its node
    /// already: on this run of the hub, or written down as handed before
    /// it went out (a hub restarted since, or one whose hand-over was let
    /// go by the end of an earlier turn). False with none.
    pub(super) fn again_handed(&self, thread: &ThreadId) -> bool {
        let Some(again) = self.again.get(thread) else { return false };
        let sent = self.transcripts.view(thread).map(|view| sent_parts(&view.sent).1.to_owned()).unwrap_or_default();
        sent == again.id || self.handed.get(thread).is_some_and(|(_, _, sent, _)| *sent == again.id)
    }
}

/// Whether the turn `view` has open was open as its node said what is live
/// (`taken`: the last piece the hub had of the thread then, none where no turn
/// was open there): one begun since is one that hello said nothing of.
fn was_open(view: &ThreadView, taken: Option<u64>) -> bool {
    taken.is_some_and(|taken| view.started_seq <= taken)
}

/// [`Runner::settle`]'s rule for one turn on the node that came back on
/// connection `conn` saying `live`: cut when it is open there, not cut
/// already, not among `live`, was open as the node said so (`taken`: the last
/// piece the hub had of the thread then, none where none was open), and not
/// handed on that same connection (`handed`, [`Runner::handed`]): a turn
/// begun, or handed, after the node said what is live is never cut for not
/// being among it. One handed on an earlier connection, or whose hand-off was
/// let go, is cut.
pub(super) fn cut_on_settle(view: &ThreadView, thread: &ThreadId, live: &[ThreadId], taken: Option<u64>, handed: Option<&(NodeId, u64, String, Option<String>)>, node: &NodeId, conn: u64) -> bool {
    view.turn_open && was_open(view, taken) && view.cut_seq == 0 && !live.contains(thread) && !handed.is_some_and(|(to, on, _, _)| to == node && *on == conn)
}
