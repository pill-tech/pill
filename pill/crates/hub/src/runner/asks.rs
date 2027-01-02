//! Helpers, asks and leave, and peers' questions.

use super::*;
use crate::asks;

/// Whether `thread`'s run may go ahead on the paired node `node`: on a
/// provider's pool sandbox, not one it may not run its work on now
/// (`SqliteStore::pool_helper_refused`), nor one that could not be read.
/// Short reads alone ([`Record::read_fast`]), as the runner waits on them:
/// any other node is told by its own row, nothing more read.
pub(super) async fn pool_leave(record: &Record, node: &NodeId, thread: &ThreadId, now: Millis) -> Result<(), String> {
    let (id, on) = (thread.clone(), node.clone());
    let refused = record
        .read_fast(move |store| {
            let pooled = store.find::<pill_proto::Node>(on.as_str())?.is_some_and(|row| row.sandbox.is_some() && row.agent_managed.is_none());
            if !pooled {
                return Ok(None);
            }
            match store.find::<Thread>(id.as_str())? {
                Some(row) => store.pool_helper_refused(&row, &on, now),
                None => Ok(None),
            }
        })
        .await
        .map_err(|err| format!("whether it may run there could not be read: {err}"))?;
    refused.map_or(Ok(()), Err)
}

/// Whether `helper`, given leave to run a task of `parent`'s, runs it on the
/// bare machine as the record has both now: a helper of that very thread, and
/// neither it nor a thread it helps in an Isolated VM, on a server or in a
/// cloud sandbox, set to run in one, or left in one by its last turn
/// (`SqliteStore::thread_kept_with_helped`; `run::helper_again` lets go of the
/// last as the task is asked for from a bare machine). False where that cannot
/// be read. Short reads alone ([`Record::read_fast`]), as [`pool_leave`]'s.
pub(super) async fn runs_bare(record: &Record, helper: &ThreadId, parent: &ThreadId) -> bool {
    let (id, under) = (helper.clone(), parent.clone());
    let bare = record
        .read_fast(move |store| {
            let Some(row) = store.find::<Thread>(id.as_str())? else { return Ok(false) };
            Ok(helper::is_helper_of(&row, &under) && store.thread_kept_with_helped(&row)?.is_none())
        })
        .await;
    bare.unwrap_or_else(|err| {
        eprintln!("pill-hub: whether {helper} runs on the bare machine could not be read, so it is held as in the Isolated VM it last ran in: {err}");
        false
    })
}

/// Whether `thread` may be given leave to run what `ask` asks for, by whether
/// the thread that asked is in an Isolated VM, `from_vm` being the hub's own
/// word that it is: any helper of that one's may, and any other thread only
/// where the record, as it is now, has it in none, by its own row and by whom
/// it helps (`SqliteStore::asks_from_vm`), as `ByRecord::decide` weighs it where
/// asked. Refused where that cannot be read. Short reads alone
/// ([`Record::read_fast`]), as [`pool_leave`]'s.
pub(super) async fn vm_leave(record: &Record, thread: &ThreadId, ask: &HelperAsk, from_vm: bool) -> Result<(), String> {
    let (id, parent, node) = (thread.clone(), ask.parent.clone(), ask.caller_node.clone());
    let in_vm = if from_vm { Some(true) } else { ask.caller_in_vm };
    let refused = record
        .read_fast(move |store| {
            if store.find::<Thread>(id.as_str())?.is_some_and(|row| helper::is_helper_of(&row, &parent)) {
                return Ok(false);
            }
            store.asks_from_vm(&parent, in_vm, node.as_ref())
        })
        .await
        .map_err(|err| format!("whether the thread that asked runs in an Isolated VM could not be read: {err}"))?;
    if refused { Err(helper::VM_STARTS_ITS_OWN.into()) } else { Ok(()) }
}

/// Why a machine is refused a run in a thread another holds.
const LIVES_ELSEWHERE: &str = "that thread lives on another machine";
/// Why a machine is refused a run asked for in the name of a thread it does
/// not run.
const NOT_HERE: &str = "the thread that asked does not run on this machine now";
/// Why an Agent-Managed server is refused a run in a thread whose work it does
/// not take.
const NOT_TAKEN_THERE: &str = "it no longer runs on the machine that asked to start it";
/// Why a machine that says it holds a thread's token is refused a run in it,
/// where the record has no such thread.
const NOT_KNOWN: &str = "that thread is not one the hub knows";
/// Why a sandbox's link that says it holds a thread's token is refused a run
/// in it, where the thread is not noted on that link.
const NOT_IN_SANDBOX: &str = "that thread does not run in this sandbox";
/// Why a run asked for over a cloud sandbox's link is refused once that link is
/// let go of, or runs the thread that asked no more.
const LINK_GONE: &str = "the sandbox that asked to start it no longer runs the thread that asked";

/// What [`Runner::may_leave`] found of a run that may have leave, as
/// [`Runner::commit_leave`] notes it: never asked again there, as its token is
/// made in between.
#[derive(Clone, Copy)]
struct MayLeave {
    /// Asked for over a cloud sandbox's link, whose id is no machine's.
    on_link: bool,
    /// Asked for from its machine's Isolated VM.
    from_vm: bool,
}

/// A run the record started that is given no leave: why, and what its turn's
/// end is named for.
struct NoLeave {
    reason: String,
    ended: &'static str,
}

impl NoLeave {
    /// It may not have leave.
    fn refused(reason: String) -> NoLeave {
        NoLeave { reason, ended: "refused-leave" }
    }

    /// It could not be given leave: its node gone, or its token not made.
    fn ungranted(reason: String) -> NoLeave {
        NoLeave { reason, ended: "ungranted" }
    }
}

impl Runner {
    /// A node asks whether a run one thread's agent started in another may
    /// go ahead. The record decides; the node is told, with the thread's
    /// own token when it may.
    ///
    /// `of_link`: it was asked on a cloud sandbox's link, whose id is no
    /// machine's, though the hub let go of that link since: then nothing is
    /// asked of the record, or made.
    pub(super) async fn on_helper(&mut self, node: NodeId, of_link: bool, frame: HelperFrame) {
        let (caller_node, caller_in_vm) = self.caller_of(&node, of_link, &frame.parent, frame.in_vm);
        let ask = HelperAsk { caller_node, caller_in_vm, ..HelperAsk::from_frame(&node, &frame) };
        let refused = if of_link && !self.outbox.is_sandbox_link(&node) {
            Some(LINK_GONE.to_owned())
        } else if self.held_elsewhere(&node, &frame.thread) {
            Some(LIVES_ELSEWHERE.to_owned())
        } else if let Some(why) = self.helper_exposed(&frame.parent, of_link).await {
            Some(why)
        } else if of_link {
            let row = self.thread(&frame.thread).await;
            self.link_may_start(&node, &frame.parent, &frame.thread, row.as_ref()).await.err()
        } else {
            // Before the record is asked: nothing is made, or queued, for one
            // that may not ask.
            match self.asked_from(&node, &frame.parent).await {
                Ok(()) => self.asked_for(&node, &frame.thread).await.err(),
                Err(reason) => Some(reason),
            }
        };
        let started = match refused {
            Some(reason) => Err(HelperAnswer::Refused { asked: frame.thread.clone(), reason }),
            None => helper::started(&ask, &ByRecord { record: &self.record }).await,
        };
        // Leave given only where the record takes where it runs: a helper
        // the record will not place on this sandbox's link is refused, its
        // turn ended failed, and never told it may go (`#19755` P2-1).
        let answer = match started {
            Ok(decided) => match self.grant(&decided.thread, &ask, decided.model).await {
                Ok(granted) => granted,
                Err(no) => {
                    let reason = no.reason.clone();
                    self.end_ungiven(&decided.thread, &ask, no).await;
                    HelperAnswer::Refused { asked: frame.thread.clone(), reason }
                }
            },
            Err(answer) => answer,
        };
        match &answer {
            HelperAnswer::Granted { .. } => {}
            HelperAnswer::Refused { reason, .. } => {
                eprintln!("pill-hub: {} asked to start {}, and may not: {reason}", frame.parent, frame.thread);
            }
            // Its node is told it waits, and hears again if the record
            // starts it before the node withdraws it.
            HelperAnswer::Waits { thread, .. } => {
                self.held.insert(thread.clone(), ask.clone());
            }
        }
        if let Some(frame) = answer.frame(ask.at) {
            let frame = self.said_reads_only(frame).await;
            self.transcripts.send_after(&node, &frame);
        }
        // A thread that may run is offered the hub's tools, like any other.
        if let HelperAnswer::Granted { thread, .. } = &answer {
            self.offer_tools(&node, thread).await;
        }
    }

    /// A node that holds the token of the thread a run is asked for in asks
    /// whether the one that asks still runs there. Weighed as leave is: by
    /// [`Self::may_leave`], once the thread is one its token may be held of
    /// there ([`Self::may_hold`], with [`Self::link_may_start`] on a sandbox's
    /// link). No more than that: the run goes on in the turn the thread has, or
    /// in one its node begins by itself, so no room is taken for it, nothing is
    /// queued, and no run of it is written. The node asks the same, in the same
    /// words, before the one answers what the other asks or stops its turn: a
    /// stop, whether or not its token is held. As with leave, an Agent-Managed
    /// server that refuses the work of either thread is let go of, and that
    /// thread's token with it ([`Self::leave_refusing_server`]).
    pub(super) async fn on_asker_check(&mut self, node: NodeId, frame: wire::AskerCheck) {
        let (caller_node, caller_in_vm) = self.caller_of(&node, self.outbox.is_sandbox_link(&node), &frame.parent, frame.in_vm);
        let ask = HelperAsk {
            node: node.clone(),
            thread: frame.thread.clone(),
            parent: frame.parent.clone(),
            title: String::new(),
            harness: String::new(),
            model: None,
            role: None,
            at: frame.at,
            caller_in_vm,
            caller_node,
        };
        let refused = match self.helper_exposed(&frame.parent, self.outbox.is_sandbox_link(&node)).await {
            Some(why) => Some(why),
            None => match self.may_hold(&node, &frame.parent, &frame.thread).await {
                Ok(()) => self.may_leave(&frame.thread, &ask).await.err(),
                Err(reason) => Some(reason),
            },
        };
        if let Some(reason) = &refused {
            eprintln!("pill-hub: {} asked for a run in {}, or to answer or stop it, with no leave, and may not: {reason}", frame.parent, frame.thread);
        }
        let answer = wire::AskerChecked { id: frame.id, ok: refused.is_none(), reason: refused.unwrap_or_default() };
        self.transcripts.send_after(&node, &HubFrame::AskerChecked(answer));
    }

    /// Why `parent`'s harness may start nothing beside itself, if it may not
    /// ([`helper::exposed`]): asked for on a cloud sandbox's link (`of_link`)
    /// or by a machine. Unread, it may not.
    async fn helper_exposed(&self, parent: &ThreadId, of_link: bool) -> Option<String> {
        let id = parent.clone();
        let read = self
            .record
            .read_fast(move |store| match store.find::<Thread>(id.as_str())? {
                Some(parent) => helper::exposed(store, &parent, of_link),
                None => Ok(None),
            })
            .await;
        read.unwrap_or_else(|err| Some(format!("where the thread that asked runs could not be read: {err}")))
    }

    /// Whether `thread`, whose token `node` says it holds, is one it may be
    /// asked to run for `parent` with no leave: one the record has, as none is
    /// made for this. On a sandbox's link, only what a leave there could have
    /// been for ([`Self::link_may_start`]), and run on that link already: a
    /// token held in a sandbox reaches no further than leave does. So neither a
    /// helper beside the one that asks nor the thread over it is given a run.
    /// Fails closed where the thread cannot be read.
    async fn may_hold(&self, node: &NodeId, parent: &ThreadId, thread: &ThreadId) -> Result<(), String> {
        let row = self.read_thread(thread).await.map_err(|err| format!("the thread asked for could not be read: {err}"))?;
        let Some(row) = row else { return Err(NOT_KNOWN.into()) };
        if !self.outbox.is_sandbox_link(node) {
            return Ok(());
        }
        self.link_may_start(node, parent, thread, Some(&row)).await?;
        let on_link = self.transcripts.view(thread).is_some_and(|view| view.link.as_ref() == Some(node));
        if on_link { Ok(()) } else { Err(NOT_IN_SANDBOX.into()) }
    }

    /// Which paired machine asks, and whether the thread it asks for is in an
    /// Isolated VM there. The hub's own word first, of where it last sent that
    /// thread: a machine that says otherwise, or nothing, takes it out of no VM.
    /// Its word that the thread is in one is always taken; that it is in none,
    /// only from one that says it reads the question
    /// ([`wire::HELPER_IN_VM_FEATURE`]): taken off as it is read on any other's
    /// line (`nodes::Lanes::helper_in_vm`), which may be gone by now. Neither of a
    /// cloud sandbox's link (`of_link`), whose id is no machine's.
    fn caller_of(&self, node: &NodeId, of_link: bool, parent: &ThreadId, said: Option<bool>) -> (Option<NodeId>, Option<bool>) {
        if of_link {
            return (None, None);
        }
        let in_vm = if said == Some(true) || self.sent_to_vm_of(parent, node) { Some(true) } else { said };
        (Some(node.clone()), in_vm)
    }

    /// Whether another than `node` holds `thread`. For a machine, a sandbox's
    /// link noted beside it does too: the thread is being placed in that
    /// sandbox, and is the machine's again only once placed there. A sandbox
    /// only reached again notes none beside a machine
    /// ([`Transcripts::link_unless_moved_off`]).
    fn held_elsewhere(&self, node: &NodeId, thread: &ThreadId) -> bool {
        let Some(view) = self.transcripts.view(thread) else { return false };
        view.runner().is_some_and(|holder| &holder != node) || view.link.is_some_and(|link| &link != node)
    }

    /// [`Self::runs_asker`], for a machine that may also be an Agent-Managed
    /// server: one that does not take `parent`'s work asks for none in its
    /// name, though still noted as running it (its project's servers changed,
    /// or `parent` left the project, since), and is let go of now where the
    /// record says `parent` left it. Fails closed where that cannot be read.
    async fn asked_from(&mut self, node: &NodeId, parent: &ThreadId) -> Result<(), String> {
        if server_refuses(&self.record, parent, node).await {
            self.leave_refusing_server(parent).await;
            return Err(NOT_HERE.into());
        }
        self.runs_asker(node, parent).await
    }

    /// Whether `node` may ask for a run in `thread`, one the record has: an
    /// Agent-Managed server that does not take its work may not, whoever it
    /// asks for, and is let go of as in [`Self::may_leave`]. Asked before the
    /// record is, which would queue a turn of the thread's, or have one that
    /// runs ended as refused. One the record has not is a helper it is to make
    /// under the thread that asks, and is weighed as it does. Nor may a
    /// provider's pool sandbox, where the thread's work may not run on it
    /// ([`pool_leave`]). Fails closed where that cannot be read.
    async fn asked_for(&mut self, node: &NodeId, thread: &ThreadId) -> Result<(), String> {
        let (of, on) = (thread.clone(), node.clone());
        let refuses = self.record.read_fast(move |store| Ok(store.find::<Thread>(of.as_str())?.is_some() && server_refuses_in(store, &of, &on)?)).await;
        if refuses.unwrap_or(true) {
            self.leave_refusing_server(thread).await;
            return Err(NOT_TAKEN_THERE.into());
        }
        pool_leave(&self.record, node, thread, self.clock.now()).await
    }

    /// Whether `node` runs `parent`, so may ask for runs in its name. Work
    /// left on a machine its thread has moved off asks for none: the record
    /// would take the run for one started where the thread is now.
    ///
    /// A sandbox's link runs only the threads noted on it, and on no machine
    /// (one on its way in is its machine's until placed there). A machine runs
    /// those that live on it ([`ThreadView::runner`]). A thread noted nowhere
    /// that has run has moved off every machine (into a sandbox let go of
    /// since, or off a server that refuses its work): none runs it until it is
    /// placed again. One the hub has nothing of that ran (never placed, or its
    /// transcripts put back to an earlier copy) is asked for by the machine
    /// its row names, or by any where that names nowhere, as such a thread's
    /// first piece makes its sender its machine
    /// ([`Transcripts::take_claiming`]). One the record has not is run by
    /// none, whoever is noted for it: a task for a thread that is no helper of
    /// its is weighed by the record without a look at it. Refused where its
    /// row cannot be read, and to a sandbox's link the hub has let go of, still
    /// noted on `parent`: it is no machine.
    pub(super) async fn runs_asker(&self, node: &NodeId, parent: &ThreadId) -> Result<(), String> {
        let view = self.transcripts.view(parent).unwrap_or_default();
        if self.outbox.is_sandbox_link(node) {
            return if view.runner().as_ref() == Some(node) { Ok(()) } else { Err("a sandbox starts runs only from the thread it runs".into()) };
        }
        let holder = view.runner();
        let ran = view.last_host.is_some() || view.last_seq > 0;
        if view.link.as_ref() == Some(node) || holder.as_ref().map_or(ran, |holder| holder != node) {
            return Err(NOT_HERE.into());
        }
        let id = parent.clone();
        let row = self.record.read_fast(move |store| store.find::<Thread>(id.as_str())).await.map_err(|err| format!("where the thread that asked runs could not be read: {err}"))?;
        // Noted here, that stands: its row takes its machine only as its
        // turn starts there.
        if row.is_none_or(|row| holder.is_none() && crate::nodes::lives_elsewhere(&row, node)) { Err(NOT_HERE.into()) } else { Ok(()) }
    }

    /// Whether a cloud sandbox's link may start `thread`, whose row is `row`,
    /// for `parent`: only a helper of a thread the link runs, made under it and
    /// run nowhere yet (or by this link already). Never another thread of the
    /// workspace.
    pub(super) async fn link_may_start(&self, link: &NodeId, parent: &ThreadId, thread: &ThreadId, row: Option<&Thread>) -> Result<(), String> {
        self.runs_asker(link, parent).await?;
        if thread == parent {
            return Err("a thread is not its own helper".into());
        }
        // One the record has: only a helper made under that thread. One it
        // has not yet is a fresh helper the record makes now, under it.
        if row.is_some_and(|row| row.parent.as_ref().map(|p| &p.thread) != Some(parent)) {
            return Err("that thread was not started from the thread this sandbox runs".into());
        }
        let view = self.transcripts.view(thread).unwrap_or_default();
        if view.node.is_some() || view.link.as_ref().is_some_and(|l| l != link) {
            return Err(LIVES_ELSEWHERE.into());
        }
        Ok(())
    }

    pub(super) async fn offer_tools(&self, node: &NodeId, thread: &ThreadId) {
        let (tools, order) = self.tools.order_for(thread).await;
        if self.transcripts.view(thread).is_none_or(|view| view.tools != tools) {
            self.transcripts.send_after(node, &order);
        }
    }

    /// A node no longer waits to hear about a run it asked for: the hub
    /// queued it, and the node does not wait for room, or the turn that
    /// asked has ended. The run is taken out of the queue, so nothing
    /// starts that nobody is there to run, unless the thread waits there
    /// for its own messages too: those keep its place.
    pub(super) async fn on_helper_withdrawn(&mut self, node: NodeId, frame: wire::HelperWithdrawn) {
        let waited: Vec<ThreadId> = self
            .held
            .iter()
            .filter(|(_, ask)| ask.node == node && ask.thread == frame.helper && ask.parent == frame.parent)
            .map(|(thread, _)| thread.clone())
            .collect();
        for thread in waited {
            self.held.remove(&thread);
            let Some(row) = self.thread(&thread).await else { continue };
            self.leave_queue_if_idle(&thread, &row, &format!("helper-withdrawn:{}", frame.at), false).await;
        }
    }

    /// How long a run started from `parent` may show nothing new: what its
    /// project says, or else what the hub was told.
    pub(super) async fn quiet_under(&self, parent: &ThreadId) -> Option<u64> {
        let quiet = match self.thread(parent).await.and_then(|parent| parent.project) {
            Some(project) => {
                let row = self.record.read_fast(move |store| store.find::<Project>(project.as_str())).await.ok().flatten();
                pill_proto::stuck_if_silent(row.as_ref(), None).map(|minutes| minutes as u64 * 60_000)
            }
            None => None,
        };
        quiet.or(self.config.quiet_after_ms)
    }

    /// A helper's leave, saying whether it only reads as the record has it
    /// now (`reads_only_of`: its own role, or a thread it helps up the
    /// chain). Its runs are started by its parent's agent, never by a
    /// `StartTurn`, so this is how a role switched to read-only reaches
    /// them. Any other frame, or a thread the record cannot read: as given.
    pub(super) async fn said_reads_only(&self, mut frame: HubFrame) -> HubFrame {
        if let HubFrame::HelperGranted(grant) = &mut frame {
            let id = grant.thread.clone();
            let said = self
                .record
                .read(move |store| match store.find::<Thread>(id.as_str())? {
                    Some(row) => reads_only_of(store, &row).map(Some),
                    None => Ok(None),
                })
                .await;
            grant.reads_only = match said {
                Ok(said) => said,
                Err(err) => {
                    eprintln!("pill-hub: whether {} only reads could not be read for its leave: {err}", grant.thread);
                    None
                }
            };
        }
        frame
    }

    /// Leave for a run the record has started, at once or let go of the queue:
    /// what its node is told, where it may have it ([`Self::may_leave`]), with
    /// all that goes with it noted ([`Self::commit_leave`]); else why not, its
    /// turn the caller's to end ([`Self::end_ungiven`]).
    ///
    /// Its token is made, where it has none, only once it may have leave, and
    /// before anything is noted of it: a run refused leaves none behind in
    /// `keys.db`, and one whose token could not be made is as it was.
    async fn grant(&mut self, thread: &ThreadId, ask: &HelperAsk, model: Option<String>) -> Result<HelperAnswer, NoLeave> {
        let may = self.may_leave(thread, ask).await.map_err(NoLeave::refused)?;
        let quiet = self.quiet_under(&ask.parent).await;
        let had_token = self.tokens.has(thread);
        let granted = helper::leave(ask, thread, model, &self.tokens, self.clock.now(), quiet).map_err(NoLeave::ungranted)?;
        #[cfg(test)]
        self.outbox.paused("leave:token").await;
        // The record will not place it on that sandbox's link, or the link is
        // gone: the token made for it alone goes too. One `keys.db` will not
        // drop now is owed there ([`crate::tokens::Tokens::forget`]).
        if let Err(reason) = self.commit_leave(thread, ask, may).await {
            if !had_token {
                let _ = self.tokens.forget(thread);
            }
            return Err(NoLeave::refused(reason));
        }
        Ok(granted)
    }

    /// Whether a node may have leave to run a thread, nothing noted of it yet:
    /// what [`Self::commit_leave`] is told of it, or why it may not. Refused
    /// where asked for over a sandbox's link let go of since, on a
    /// provider's pool sandbox that may not run its work now
    /// (`SqliteStore::pool_helper_refused`), and where asked for in the name of
    /// a thread `node` no longer runs ([`Self::runs_asker`]), or for one held
    /// elsewhere by now: a task that waited in the queue may be let go after
    /// `parent`, or `thread` itself, moved.
    ///
    /// Asked for from that VM, or `parent` sent there since it asked, this run
    /// having waited in the queue, only a helper of `parent`'s may: nothing would
    /// hold another thread in that VM, so its leave is refused ([`vm_leave`]), as
    /// it is where asked for from there (`ByRecord::decide`): so too where a
    /// thread `parent` helps was sent there since, or where whose helper it is
    /// cannot be read. And refused where `parent`'s harness may start nothing
    /// beside itself by now ([`Self::helper_exposed`]).
    async fn may_leave(&mut self, thread: &ThreadId, ask: &HelperAsk) -> Result<MayLeave, String> {
        let (node, parent) = (&ask.node, &ask.parent);
        // Asked for over a link, it names no machine ([`Self::caller_of`]): that
        // link gone, its id is never taken for one's.
        let on_link = self.outbox.is_sandbox_link(node);
        if !on_link && ask.caller_node.is_none() {
            return Err(LINK_GONE.into());
        }
        // An Agent-Managed server that does not take its work is given
        // neither its token nor the thread: one that waited in the queue may
        // have left the server's project, or the thread over it, since. Noted
        // there from an earlier run (a move frees only a thread whose row
        // names the server, which a run its harness starts may not), it is
        // let go of now.
        if server_refuses(&self.record, thread, node).await {
            self.leave_refusing_server(thread).await;
            return Err(NOT_TAKEN_THERE.into());
        }
        self.asked_from(node, parent).await?;
        if !on_link {
            pool_leave(&self.record, node, thread, self.clock.now()).await?;
        }
        if self.held_elsewhere(node, thread) {
            return Err(LIVES_ELSEWHERE.into());
        }
        let from_vm = ask.caller_in_vm == Some(true) || self.sent_to_vm_of(parent, node);
        vm_leave(&self.record, thread, ask, from_vm).await?;
        // Looked at as it asked too: its contact may have been restricted, or
        // moved, while this run waited in the queue or was being let in.
        if let Some(why) = self.helper_exposed(parent, on_link).await {
            return Err(why);
        }
        Ok(MayLeave { on_link, from_vm })
    }

    /// Whether the sandbox's `link` still runs `parent`: neither let go of, nor
    /// `parent` taken off it, as its sandbox is torn down before its link goes.
    fn link_runs(&self, link: &NodeId, parent: &ThreadId) -> Result<(), String> {
        let runs = self.outbox.is_sandbox_link(link) && self.transcripts.view(parent).and_then(|view| view.runner()).as_ref() == Some(link);
        if runs { Ok(()) } else { Err(LINK_GONE.into()) }
    }

    /// Notes a node's leave to run a thread, once it may have it
    /// ([`Self::may_leave`], whose word `may` is): the gateway and the
    /// transcripts know whose it is and where it lives. On a cloud sandbox's link
    /// the record is told where its run is placed first; refused there, or that
    /// link let go of since, why, with nothing noted, and the caller refuses it
    /// ([`Self::placed_over_link`]). On a machine it is never refused.
    ///
    /// Its last turn sent to that machine's Isolated VM, and this run, a task
    /// of `parent`'s, outside it: it is noted as sent to none, as the hub sends
    /// no turn of a helper's run that would say so
    /// ([`ThreadView::sent_to_vm`]). Else the run would be taken for one in the
    /// VM as its node begins it, and all it calls with it. Never while `parent`
    /// was itself sent there, nor unless the record says the helper runs on the
    /// bare machine ([`runs_bare`]).
    ///
    /// Asked for from that machine's VM (`HelperAsk::caller_in_vm`), it runs
    /// there: noted as sent to it, so that what its node begins of it by itself
    /// is said to be in the VM too, until a turn is sent elsewhere or a later
    /// task runs it on the bare machine. So too where `parent` was sent there
    /// since it asked.
    async fn commit_leave(&mut self, thread: &ThreadId, ask: &HelperAsk, may: MayLeave) -> Result<(), String> {
        let (node, parent) = (&ask.node, &ask.parent);
        let MayLeave { on_link, from_vm } = may;
        // A helper a cloud sandbox started runs over its link, never as if
        // the link were a node of the workspace.
        if on_link {
            self.placed_over_link(thread, node, parent).await?;
        }
        // The gateway may be asked about its token before the record's
        // events reach this task.
        self.tokens.clear_refused_running(thread);
        self.reseat(thread).await;
        if on_link {
            self.tools.consults().thread_placed(thread);
            self.tools.peer_entries().thread_placed(thread);
        } else if self.transcripts.view(thread).is_none_or(|view| view.node.is_none()) {
            self.transcripts.set(thread, Meta::Node(node.clone()));
            if let Some(links) = &self.sandbox_links {
                links.unbind_helper(thread);
            }
            self.tools.consults().thread_placed(thread);
            self.tools.peer_entries().thread_placed(thread);
        }
        self.transcripts.set(thread, Meta::Created(true));
        if on_link {
            return Ok(());
        }
        if from_vm {
            self.note_sent_to_vm(thread, Some(node));
        } else if self.sent_to_vm_of(thread, node) && runs_bare(&self.record, thread, parent).await {
            self.note_sent_to_vm(thread, None);
        }
        Ok(())
    }

    /// A helper's run over a sandbox's link is begun by its parent's agent,
    /// never sent by the hub: the record is told where it runs, with the
    /// provider of the sandbox it runs in, as for a turn the hub sends
    /// (`#19755` P2-1). That is read by what the thread runs over
    /// ([`Self::note_begun_on`]), so the link is noted first, and put back as it
    /// was where the record refuses the placing, or `parent` runs over that link
    /// no more by then ([`Self::link_runs`]): why.
    ///
    /// The hub lets go of a link before it lists the helpers bound to it
    /// (`SandboxLinks::forget_helpers`), and a helper is bound before that last
    /// look: one that passes it is on that list, and its turn is ended there. One
    /// that does not is taken off the link here, maybe before it is listed. Where
    /// it ran over that link already, what it left open there is settled from here
    /// ([`Self::gone_with_link`]): nothing else might.
    async fn placed_over_link(&self, thread: &ThreadId, link: &NodeId, parent: &ThreadId) -> Result<(), String> {
        self.link_runs(link, parent)?;
        let was = self.transcripts.view(thread).and_then(|view| view.link);
        let bound = self.sandbox_links.as_ref().and_then(|links| links.helper_link(thread));
        let ran_there = was.as_ref() == Some(link) || bound.as_ref() == Some(link);
        self.transcripts.set(thread, Meta::Link(Some(link.clone())));
        if let Some(links) = &self.sandbox_links {
            links.bind_helper(thread, link);
        }
        let placed = self.note_begun_on(thread, link, true, None).await;
        #[cfg(test)]
        self.outbox.paused("leave:placed").await;
        let runs = self.link_runs(link, parent);
        // Never put back on a link that is gone.
        let (was, bound) = match &runs {
            Ok(()) => (was, bound),
            Err(_) => (was.filter(|was| was != link), bound.filter(|bound| bound != link)),
        };
        let gone = runs.is_err();
        let placed = placed.and_then(|told| runs.map(|()| told));
        // Where it last ran, only once its leave stands: one refused never ran
        // there.
        if placed == Ok(true) {
            self.note_ran_over(thread, link);
        }
        if placed.is_err() {
            if was.as_ref() != Some(link) {
                self.transcripts.set(thread, Meta::Link(was));
            }
            if let Some(links) = self.sandbox_links.as_ref().filter(|_| bound.as_ref() != Some(link)) {
                links.rebind_helper(thread, bound.as_ref());
            }
        }
        if gone && ran_there {
            self.gone_with_link(thread, link).await;
        }
        placed.map(|_| ())
    }

    /// `thread`, a helper that ran over the sandbox's `link` before the run now
    /// refused there, went with it: told as `SandboxLinks::forget_helpers` tells
    /// it, so that a turn open there never stays open. Said again there, it
    /// changes nothing. Taken once the refused run is over, it ends no turn but
    /// that one's.
    async fn gone_with_link(&self, thread: &ThreadId, link: &NodeId) {
        let turn = self.thread(thread).await.and_then(|row| row.turn);
        let _ = self.tx.send(Msg::SandboxGone { thread: thread.clone(), turn, link: link.clone(), why: LINK_GONE.to_owned() });
        let _ = self.tx.send(Msg::LinkGone { thread: thread.clone() });
    }

    /// The record has started a run that waited in the queue: the node that
    /// holds it is given leave. A node that has gone, or has stopped
    /// waiting, runs nothing, and the room is given back: at once when it
    /// is not connected, and when it says so otherwise. One that may not go
    /// ahead ([`Self::grant`]) is never told it may: its node is told why not.
    pub(super) async fn let_go(&mut self, thread: &ThreadId, ask: HelperAsk) {
        if self.outbox.connection(&ask.node).is_none() {
            return self.end_ungiven(thread, &ask, NoLeave::ungranted("its node could not be given leave to run it".into())).await;
        }
        let model = self.thread(thread).await.and_then(|row| row.model).or_else(|| ask.model.clone());
        let granted = match self.grant(thread, &ask, model).await {
            Ok(granted) => granted,
            Err(no) => {
                self.tell_refused(&ask, &no.reason);
                return self.end_ungiven(thread, &ask, no).await;
            }
        };
        if let Some(frame) = granted.frame(ask.at) {
            let frame = self.said_reads_only(frame).await;
            self.transcripts.send_after(&ask.node, &frame);
        }
        self.offer_tools(&ask.node, thread).await;
    }

    /// Tells the node that asked that the run may not go ahead, and why.
    fn tell_refused(&self, ask: &HelperAsk, reason: &str) {
        let refused = HelperAnswer::Refused { asked: ask.thread.clone(), reason: reason.to_owned() };
        if let Some(frame) = refused.frame(ask.at) {
            self.transcripts.send_after(&ask.node, &frame);
        }
    }

    /// Ends, failed with why, the turn the record started of a run given no
    /// leave. A helper made for it stays, never run, until a member or an agent
    /// settles it.
    async fn end_ungiven(&mut self, thread: &ThreadId, ask: &HelperAsk, no: NoLeave) {
        self.end_turn(thread, format!("turn-ended:{thread}:{}:{}", no.ended, ask.at), HowEnded::Failed, Some(no.reason)).await;
    }

    // ------------------------------------------------------------------- asks

    pub(super) async fn ask_row(&self, ask: &AskId) -> Option<Ask> {
        let id = ask.clone();
        self.record.read_fast(move |store| store.find::<Ask>(id.as_str())).await.ok().flatten()
    }

    /// Sends a thread's node the answer to what its harness asked. With no
    /// answers the harness's question is closed unanswered: leave is then
    /// refused, and a question is dismissed. The frame is named for the
    /// ask, so a node does it once however often it is sent; and it is sent
    /// once on a connection. A node that is away hears it when it is back.
    pub(super) fn tell(&mut self, thread: &ThreadId, ask: &AskId, answers: Vec<wire::AskAnswer>) {
        let Some(node) = self.transcripts.view(thread).and_then(|view| view.runner()) else { return };
        let Some(connection) = self.outbox.connection(&node) else { return };
        if self.told.get(ask).is_some_and(|(_, on)| *on == connection) {
            return;
        }
        self.told.insert(ask.clone(), (thread.clone(), connection));
        let id = format!("answer:{thread}:{ask}");
        self.transcripts.send_after(&node, &HubFrame::Answer(AnswerOrder { id, thread: thread.clone(), ask: ask.clone(), answers }));
    }

    pub(super) async fn withdraw(&mut self, ask: &AskId, note: &str, why: &str) {
        self.asks.remove(ask);
        let withdraw = Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: note.to_owned() });
        // Already withdrawn is no failure: there is nothing to do. Already
        // answered, with no harness waiting on it any more (it closed the
        // ask, or a restarted hub finds it gone), is the member's answer
        // landing just as it stopped waiting: it reached nobody, and the
        // member is told so (RB-2a). One a harness still waits on (its turn
        // ended with the ask open) is told it as any answer is
        // ([`Runner::ask_settled`]).
        if self.record.hub(format!("ask-withdrawn:{ask}:{why}"), withdraw).await.is_err() && self.transcripts.open_ask(ask).is_none() {
            asks::notice_answered_unused(&self.record, ask).await;
        }
    }

    /// A harness's ask, or the piece that closes it, is safely written.
    pub(super) async fn on_asked(&mut self, thread: ThreadId, ask: AskId, detail: AskDetail) {
        if detail.state == wire::AskState::Open {
            // Its transcript holds no turn it was asked in (a node asks only
            // within one): no answer could reach it, so it is put to nobody
            // and closed unanswered.
            if self.transcripts.open_ask(&ask).is_none() {
                self.tell(&thread, &ask, Vec::new());
                return;
            }
            self.raise(thread, ask, detail).await;
            return;
        }
        // The harness waits on it no longer. If nobody had answered, the
        // person is not left with an ask that goes nowhere.
        self.told.remove(&ask);
        let was_held = self.asks.remove(&ask).is_some();
        let open = match self.ask_row(&ask).await {
            Some(row) => row.state == AskState::Open && matches!(row.raised.by, Actor::Hub),
            None => false,
        };
        if open || was_held {
            let note = match detail.state {
                wire::AskState::Answered => "its harness was given an answer before a person answered this",
                _ => "its harness stopped waiting for an answer",
            };
            self.withdraw(&ask, note, "closed").await;
        }
    }

    /// A harness's ask. Leave to act is first judged, away from this task,
    /// by the decision model: in a project from its fixed Rules page (its
    /// Ask before section), outside projects from what Memory holds of
    /// earlier work like it. Only a confident "the owner is not needed"
    /// gives leave without a person, and says so in a notice; anything
    /// else, a question, or no model to judge, goes to a person.
    pub(super) async fn raise(&mut self, thread: ThreadId, ask: AskId, detail: AskDetail) {
        if detail.kind != wire::AskKind::Approve || !self.decider.can_judge().await {
            return self.raise_to_person(thread, ask, detail).await;
        }
        if !self.judging.insert(ask.clone()) {
            return;
        }
        // Work its node holds in the background is as live as a turn the
        // record runs: what it asks is put to someone. Anything else is closed unanswered.
        let Some(row) = self.live_for_ask(&thread).await else {
            self.judging.remove(&ask);
            self.tell(&thread, &ask, Vec::new());
            return;
        };
        // A role that asks first for everything is asked first, judged by nobody.
        let role = row.role.clone();
        let everything = self
            .record
            .read(move |store| {
                let workspace = store.find::<Workspace>(WORKSPACE_KEY)?;
                let role = match role {
                    Some(role) => store.find::<Role>(role.as_str())?,
                    None => None,
                };
                Ok(asks_first_of(workspace.as_ref(), role.as_ref()) == AsksFirst::Everything)
            })
            .await
            .unwrap_or(true);
        if everything {
            self.judging.remove(&ask);
            return self.raise_to_person(thread, ask, detail).await;
        }
        // A contact's conversation is never given leave by the hub: what it
        // may do is the contact's tier's to say, and a person's.
        if row.assistant.as_ref().is_some_and(|session| session.contact_tier != pill_proto::Tier::Owner) {
            self.judging.remove(&ask);
            return self.raise_to_person(thread, ask, detail).await;
        }
        // Judged whole or not at all: one question, short enough to be
        // shown in full; and never what is too risky for any model's say.
        let (action, does) = match crate::decisions::action_to_judge(&detail.questions) {
            Ok(words) => words,
            Err(_) => {
                self.judging.remove(&ask);
                return self.raise_to_person(thread, ask, detail).await;
            }
        };
        if crate::decisions::high_risk(&action, &does).is_some() {
            self.judging.remove(&ask);
            return self.raise_to_person(thread, ask, detail).await;
        }
        let project = row.project.clone();
        let rules = match &project {
            Some(project) => {
                let project = project.clone();
                self.record.read(move |store| crate::decisions::rules_of(store, &project)).await.ok().flatten()
            }
            None => None,
        };
        // A project with no Rules page, or an empty one, has said nothing
        // that allows anything: a person is asked.
        if project.is_some() && rules.as_deref().is_none_or(|rules| rules.trim().is_empty()) {
            self.judging.remove(&ask);
            return self.raise_to_person(thread, ask, detail).await;
        }
        let past = self.past.clone();
        let record = self.record.clone();
        let decider = self.decider.clone();
        let tx = self.tx.clone();
        let now = self.clock.now();
        let mut context = crate::decisions::ActionContext {
            thread: thread.to_string(),
            title: row.title.clone(),
            project: project.map(|p| p.to_string()),
            rules,
            memory: Vec::new(),
        };
        tokio::spawn(async move {
            if context.project.is_none() {
                context.memory = home_memory(&record, &past, now, &thread, &action, &does).await;
                // Memory says nothing of work like it: the owner is asked.
                if context.memory.is_empty() {
                    let _ = tx.send(Msg::ActionJudged { thread, ask, detail, judged: None });
                    return;
                }
            }
            let judged = match decider.judge_action(&context, &action, &does).await {
                Ok(judged) => judged,
                Err(why) => {
                    eprintln!("pill-hub: whether {thread}'s action needs the owner was not judged: {why}");
                    None
                }
            };
            let _ = tx.send(Msg::ActionJudged { thread, ask, detail, judged });
        });
    }

    /// The judgement of an ask for leave. A harness that no longer waits
    /// on it is left be; leave the owner is not needed for is given at
    /// once, with a notice of it; anything else is put to a person.
    pub(super) async fn on_action_judged(&mut self, thread: ThreadId, ask: AskId, detail: AskDetail, judged: Option<(f64, String)>) {
        self.judging.remove(&ask);
        if self.transcripts.open_ask(&ask).is_none() {
            return;
        }
        match judged {
            Some((p, by)) if p.is_finite() && (0.0..=crate::decisions::LEAVE_WITHOUT_OWNER_MOST).contains(&p) && detail.questions.len() == 1 => {
                let Some(row) = self.live_for_ask(&thread).await else {
                    self.tell(&thread, &ask, Vec::new());
                    return;
                };
                let yes: Vec<wire::AskAnswer> = detail
                    .questions
                    .iter()
                    .filter(|question| !question.options.is_empty())
                    .map(|question| wire::AskAnswer { question: question.id.clone(), labels: vec!["#1".into()] })
                    .collect();
                if yes.is_empty() {
                    return self.raise_to_person(thread, ask, detail).await;
                }
                self.tell(&thread, &ask, yes);
                let (action, does) = action_words(&detail);
                let grounds = if row.project.is_some() { "the project's Rules page" } else { "what Memory holds of earlier work like it" };
                let text = format!(
                    "{} went ahead without asking you: {action} ({does}). {by} judged from {grounds} that it does not need you (chance it did: {:.0}%).",
                    row.title,
                    p * 100.0
                );
                self.notice(text, format!("judged-leave:{ask}"), Some(&thread)).await;
            }
            _ => self.raise_to_person(thread, ask, detail).await,
        }
    }

    /// Puts what a harness asked to a person. Nothing here says yes: the
    /// harness waits until a member answers or the ask is withdrawn, and an
    /// ask that cannot be put to anybody is closed unanswered.
    pub(super) async fn raise_to_person(&mut self, thread: ThreadId, ask: AskId, detail: AskDetail) {
        if self.live_for_ask(&thread).await.is_none() {
            // Nothing of it is live (no turn open, no work held in the
            // background): nobody is asked.
            self.tell(&thread, &ask, Vec::new());
            return;
        }
        let node = self.transcripts.view(&thread).and_then(|view| view.runner()).and_then(|node| self.keys.node(&node));
        let place = match node {
            Some(node) => format!("Where thread {thread} runs, on {}", node.name),
            None => format!("Where thread {thread} runs"),
        };
        let mut raise = asks::raise_of(&thread, &ask, &detail, &place);
        // What the harness asks may quote what the thread took in from a
        // retention-bound integration: tagged as its own writes are.
        raise.retention_sources = self.transcripts.retention_sources(&thread);
        match self.record.hub(format!("ask:{ask}"), Command::AskRaise(raise)).await {
            // A fresh raise is always held: the member may answer it in the
            // moment before anything here reads it, and its close must still
            // be read as an answer gone unused, not dropped (R2-M3). A raise
            // said again (`ask:{ask}` replayed) answers with the first
            // raise's open ask, not as it stands: held only while the record
            // still holds it open, so one settled long ago is never held
            // again (its close would then be read as an answer gone unused).
            Ok(applied) => {
                if !applied.replayed || self.ask_row(&ask).await.is_some_and(|row| row.state == AskState::Open) {
                    self.asks.insert(ask, thread);
                }
            }
            // A contact's conversation gives no leave to act: its harness is
            // told no, and nobody else is told (nothing of it is the owner's).
            Err(err) if err.to_string().contains(pill_proto::CONTACT_LEAVE_REFUSED) => {
                self.tell(&thread, &ask, Vec::new());
            }
            Err(err) => {
                eprintln!("pill-hub: what thread {thread} asked could not be put to a person: {err}");
                self.tell(&thread, &ask, Vec::new());
                let text = format!(
                    "What the harness in thread {thread} asked could not be put to a person ({err}). It was told no, and went on without leave."
                );
                self.notice(text, format!("ask-not-raised:{ask}"), Some(&thread)).await;
            }
        }
    }

    /// The record's ask was answered or withdrawn. If a harness waits on
    /// it, it is told. One the runner still held for a person whose harness
    /// stopped waiting on it first (its close was written, and is yet to be
    /// heard: [`Runner::on_asked`]) was answered as it stopped: the answer
    /// reached nobody, and the member is told so (RB-2a). Asks the runner
    /// never held (a hosted MCP server's, an integration's) are not its.
    pub(super) async fn ask_settled(&mut self, ask: &AskId) {
        let Some(open) = self.transcripts.open_ask(ask) else {
            if self.asks.remove(ask).is_some() {
                asks::notice_answered_unused(&self.record, ask).await;
            }
            return;
        };
        let Some(row) = self.ask_row(ask).await else { return };
        if !matches!(row.raised.by, Actor::Hub) {
            return;
        }
        match row.state {
            // Taken back, or asked again: still a person's to answer.
            AskState::Open => {}
            AskState::Withdrawn => {
                self.asks.remove(ask);
                self.tell(&open.thread, ask, Vec::new());
            }
            AskState::Answered => {
                // A yes is recorded as acted on before the harness hears
                // it, so it can no longer be taken back. One the record
                // will not let be used is a no.
                let mut refused = Vec::new();
                for part in asks::leave_given(&row, &open.detail) {
                    let used = Command::HubAnswerUsed(AnswerUse {
                        ask: ask.clone(),
                        part: part.clone(),
                        draft: None,
                        spend: None,
                        last_message: None,
                        unapplied: None,
                    });
                    match self.record.hub(format!("answer-used:{ask}:{part}"), used).await {
                        Ok(applied) => match applied.output {
                            Output::AnswerUsed => {}
                            // It went back to the person: the harness waits on.
                            Output::AnswerNotUsed { asked_again: true, .. } => return,
                            _ => refused.push(part),
                        },
                        Err(_) => refused.push(part),
                    }
                }
                self.asks.remove(ask);
                self.tell(&open.thread, ask, asks::answers_of(&row, &open.detail, &refused));
            }
        }
    }

    /// A turn ended: what its harness asked and nobody answered is
    /// withdrawn. An answer that comes later is refused by the record.
    pub(super) async fn asks_of_ended_turn(&mut self, thread: &ThreadId) {
        self.told.retain(|_, (asker, _)| asker != thread);
        let left: Vec<AskId> = self.asks.iter().filter(|(_, asker)| *asker == thread).map(|(ask, _)| ask.clone()).collect();
        for ask in left {
            self.withdraw(&ask, "its turn ended before it was answered", "turn-ended").await;
        }
    }

    /// At start: what harnesses asked is put right against the record. An
    /// ask the record holds open for a turn that is over is withdrawn; one
    /// a harness still waits on stays for a person; one whose piece was
    /// written and never raised is raised; one answered while the hub was
    /// down is passed on. The hub's own asks about which integration a
    /// thread uses are not a harness's: the start withdraws those itself,
    /// as retired ([`crate::tools::Tools::settle_integration_asks`]). Nor is
    /// its ask for a payment provider's request (`Ask::provider_spend`):
    /// that waits on the member's approval at the provider, across a restart.
    pub(super) async fn asks_at_start(&mut self) {
        // One read of the asks: those the record holds open, and the
        // approvals that may have been lost as the hub stopped (M3).
        let since = self.clock.now().saturating_sub(LOST_AT_START_WITHIN);
        let (held, lost) = self
            .record
            .read(move |store| {
                let asks = store.all::<Ask>()?;
                let held = asks
                    .iter()
                    .filter(|ask| ask.state == AskState::Open && matches!(ask.raised.by, Actor::Hub) && !crate::scope::hub_integration_ask(ask) && !ask.provider_spend())
                    .filter_map(|ask| ask.thread.clone().map(|thread| (ask.id.clone(), thread)))
                    .collect::<Vec<_>>();
                Ok((held, lost_of(&asks, since)))
            })
            .await
            .unwrap_or_default();
        for (ask, thread) in held {
            let running = self.thread(&thread).await.is_some_and(|row| row.state == ThreadState::Running);
            if running && self.transcripts.open_ask(&ask).is_some() {
                self.asks.insert(ask, thread);
            } else {
                self.withdraw(&ask, "its turn ended before it was answered", "turn-ended").await;
            }
        }
        self.asks_waiting(None).await;
        // Off the start's path: it reads transcripts and only says notices,
        // so the hub never waits on it to begin (m2).
        if !lost.is_empty() {
            let (record, transcripts) = (self.record.clone(), self.transcripts.clone());
            tokio::spawn(async move {
                said_lost(&record, &transcripts, lost).await;
            });
        }
    }

    /// Looks again at every ask a harness waits on, on one node or on all.
    pub(super) async fn asks_waiting(&mut self, node: Option<&NodeId>) {
        for (ask, open) in self.transcripts.open_asks() {
            if let Some(node) = node {
                if self.transcripts.view(&open.thread).and_then(|view| view.runner()).as_ref() != Some(node) {
                    continue;
                }
            }
            match self.ask_row(&ask).await {
                None => self.raise(open.thread, ask, open.detail).await,
                Some(row) if row.state != AskState::Open => self.ask_settled(&ask).await,
                Some(_) => {}
            }
        }
    }

    // ----------------------------------------------------------------- orders

    /// A question another thread asked `thread` (`ThreadPeerAsked`). One
    /// the record queued (the thread was at rest) wakes it, as any message
    /// does, and its turn is told the question's id
    /// ([`peer_questions_note`]). One for a running turn goes into it as a
    /// steer from the asker, only for that turn: if the turn ends first,
    /// the record gives the question back unanswered.
    pub(super) async fn peer_asked(&mut self, thread: ThreadId, at: Millis, detail: &serde_json::Value) {
        // A thread that cannot answer (a contact's conversation, which the
        // record refuses to ask anyway) is neither woken nor told: its turn
        // gives the question back unanswered.
        let offered = offered_by(&self.tools, &thread);
        let id = thread.clone();
        let answers = self.record.read(move |store| Ok(Exposed::held(&offered, &crate::tools::caller_in(store, &id)?).reaches("thread_answer_peer"))).await.unwrap_or(true);
        // Both transcripts show it: the asker's always, the asked thread's
        // only where it may answer.
        self.tools.peer_entries().asked(&thread, detail, at, answers).await;
        if !answers {
            return;
        }
        if detail["queued"].as_bool().unwrap_or(true) {
            self.unrefuse(&thread);
            // Something new for it, as any message queued is: no longer at
            // rest on purpose, and the sweep may ask for it again.
            self.sweep_rested.remove(&thread);
            self.swept_idle.remove(&thread);
            self.want(&thread).await;
            return;
        }
        let (Some(question), Some(from)) = (detail["question"].as_str(), detail["from"].as_str().and_then(|from| ThreadId::parse(from).ok())) else { return };
        let text = detail["text"].as_str().unwrap_or_default().to_owned();
        let turn = detail["turn"].as_str().map(str::to_owned);
        let asked = pill_proto::PeerQuestion { id: question.to_owned(), from: from.clone(), turn: None, text: String::new(), at: 0, blocking: detail["blocking"].as_bool().unwrap_or(false), asker_directed_by: None };
        // A contact's conversation's question is queued, never steered
        // (the record holds it so): one steered here is never a contact's.
        let context = peer_questions_note(std::slice::from_ref(&asked), Some(question), &[]);
        let order = Order::Steer { id: question.to_owned(), thread, by: Actor::Thread { thread: from }, text, mentions: Vec::new(), context, ephemeral: true, channel: ChannelSteer { attached: Some(false), sent_at: Some(at).filter(|at| *at > 0), ..ChannelSteer::default() }, signal: None };
        self.on_order(turn, order).await;
    }

    /// What came back for a question `thread` asked (`ThreadPeerAnswered`,
    /// `ThreadPeerUnanswered`). A call still waiting on it takes it, and
    /// only it: the call's answer carries it into the turn; a wait no call
    /// takes any more goes on as the rest do. One that comes between two
    /// calls of one wait (the record still waits on it, no call is parked)
    /// settles the asker's entry in place all the same, and goes into the
    /// turn as a steer. One the record queued (the asking turn is over, or
    /// runs on of another routine's run than the answer: `asking_turn`)
    /// wakes the thread, so it is never left at rest with it; an `op_wait`
    /// or `op_cancel` of the thread that answers it first lets that queued
    /// `peer-answer:` message go (`hub.peer_observed`), so it is told once
    /// ([`crate::peer_waits::PeerWaits::settle_op_queued`]). Any other goes
    /// into the asking turn, still running, as a steer from the thread
    /// asked: a question that did not block, or an answer after the wait ran
    /// out. Durable: if that turn ends first, it goes into the thread's next
    /// message.
    ///
    /// Every outcome is settled for `op_wait` too (`pa_<id>`), however the
    /// question was asked: one an `op_wait` still watches takes it in place
    /// of the steer (handed back here, [`Runner::peer_fallback`], if that
    /// wait is dropped before it answers). One the asker withdrew itself
    /// (`op_cancel`, `self_cancelled`) settles in place and is told to
    /// nobody.
    pub(super) async fn peer_came_back(&mut self, thread: ThreadId, answered: bool, seq: u64, at: Millis, detail: &serde_json::Value) {
        use crate::peer_waits::{PeerOutcome, SettledFor};
        let question = detail["question"].as_str().unwrap_or_default().to_owned();
        let by = detail["by"].as_str().unwrap_or_default().to_owned();
        let text = detail["text"].as_str().unwrap_or_default().to_owned();
        let queued = detail["queued"].as_bool().unwrap_or(true);
        let waited = detail["waited"].as_bool().unwrap_or(false);
        let self_cancelled = detail["self_cancelled"].as_bool().unwrap_or(false);
        let outcome = match answered {
            true => PeerOutcome::Answered { by: by.clone(), text: text.clone() },
            false => PeerOutcome::Unanswered { by: by.clone(), text: text.clone() },
        };
        // What came back, as steered here or handed back by a dropped
        // `op_wait`, or by a blocking call it was held for and that waits
        // on another question ([`Runner::peer_fallback`]): the same steer
        // either way.
        let came = peer_back(&thread, answered, seq, at, detail);
        // Taken by the blocking call that waits on it, when one still does,
        // or held for one whose question the record has yet to name (a call
        // sent again after a hub restart). Only while the record still
        // waited on it: once its wait ended (`ThreadPeerWaited`), the call
        // was told so, and an outcome after it is never that call's. One
        // that is never steered (queued, or withdrawn by its asker) is not
        // held: nothing of it is handed back.
        let takes = match (waited, queued || self_cancelled) {
            (false, _) => SettledFor::Nobody,
            (true, false) => self.tools.peer_waits().settle_or_hold(&thread, &question, outcome.clone(), came.clone()),
            (true, true) => match self.tools.peer_waits().settle(&thread, &question, outcome.clone()) {
                true => SettledFor::Call,
                false => SettledFor::Nobody,
            },
        };
        let blocking = takes != SettledFor::Nobody;
        // What the runner would steer, were nobody to take it: an `op_wait`
        // watching the question takes it instead.
        let steers = !queued && !blocking && !self_cancelled;
        let fallback = steers.then(|| came.clone());
        // One the record queued for the asker is kept marked so: the
        // `op_wait` that takes it lets that message go. With the turn that
        // asked where that still runs, to which it is news. One held is
        // settled for `op_wait` once it is known whose it is, by the call
        // that claims it or lets it go: maybe by now, on another task.
        let op = match takes {
            SettledFor::Held => false,
            SettledFor::Nobody if queued => {
                self.tools.peer_waits().settle_op_queued(&thread, &question, outcome, detail["asking_turn"].as_str());
                false
            }
            SettledFor::Call | SettledFor::Nobody => self.tools.peer_waits().settle_op(&thread, &question, outcome, fallback),
        };
        let delivered = blocking || op;
        // Both transcripts show what came back: in place where the call
        // took it or the asker still waited on it between two calls (or
        // withdrew it), else as an answer of its own on the asker.
        let back = crate::peer_entries::CameBack { asker: &thread, question: &question, by: &by, answered, text: &text, queued, delivered: delivered || self_cancelled, waited, at };
        self.tools.peer_entries().came_back(back).await;
        if queued {
            // No answer came: nobody wrote to it, so a failed message its
            // fence left queued stays held.
            if answered || !self.fence_holds(&thread) {
                self.unrefuse(&thread);
            }
            // Something new for it, as a question queued is (`peer_asked`).
            self.sweep_rested.remove(&thread);
            self.swept_idle.remove(&thread);
            self.want(&thread).await;
            return;
        }
        // A wait that no call takes any more (its node gave it up, its
        // margin ran out, the hub restarted): the record kept no copy, so
        // it goes into the turn as any other would.
        if delivered || self_cancelled {
            return;
        }
        let Some((turn, order)) = peer_steer(came) else { return };
        self.on_order(turn, order).await;
    }

    /// What came back for a peer question that an `op_wait` took in place
    /// of its steer, and was dropped before answering, or that was held for
    /// a blocking call that never waited on it: steered into the
    /// asking turn as [`Runner::peer_came_back`] would have, durable, so it
    /// reaches the thread's next message if that turn is over.
    pub(super) async fn peer_fallback(&mut self, fallback: crate::peer_waits::PeerFallback) {
        let Some((turn, order)) = peer_steer(fallback) else { return };
        self.on_order(turn, order).await;
    }
}

/// What came back for a peer question `thread` asked, as the record's event
/// (`seq`, `at`, `detail`) says it: what the runner steers into the asking turn,
/// or hands an `op_wait` to take in its place. An answer given on a
/// routine's run's doing keeps that run's mark (invariant 9), however it
/// is steered.
fn peer_back(thread: &ThreadId, answered: bool, seq: u64, at: Millis, detail: &serde_json::Value) -> crate::peer_waits::PeerFallback {
    crate::peer_waits::PeerFallback {
        asker: thread.clone(),
        question: detail["question"].as_str().unwrap_or_default().to_owned(),
        by: detail["by"].as_str().unwrap_or_default().to_owned(),
        answered,
        text: detail["text"].as_str().unwrap_or_default().to_owned(),
        seq,
        at,
        turn: detail["turn"].as_str().map(str::to_owned),
        routine: ChannelSteer::routine_of(detail),
    }
}

/// The steer of what came back for a peer question, and the turn it goes
/// into: one for [`Runner::peer_came_back`] and [`Runner::peer_fallback`]
/// alike, so a routine's run's answer keeps its mark (`channel.routine`)
/// either way, and so does the message it is folded back as should it
/// miss the turn. None when who answered is no thread.
fn peer_steer(back: crate::peer_waits::PeerFallback) -> Option<(Option<String>, Order)> {
    let crate::peer_waits::PeerFallback { asker, question, by, answered, text, seq, at, turn, routine } = back;
    let from = ThreadId::parse(&by).ok()?;
    let text = peer_answer_text(&question, &by, answered, &text);
    // The hub's framing of a peer's answer: never written by `thread.send_attached`.
    let channel = ChannelSteer { routine, attached: Some(false), sent_at: Some(at).filter(|at| *at > 0), ..ChannelSteer::default() };
    let order = Order::Steer { id: format!("peer:{question}:{seq}"), thread: asker, by: Actor::Thread { thread: from }, text, mentions: Vec::new(), context: None, ephemeral: false, channel, signal: None };
    Some((turn, order))
}

/// How long before a start an answer is looked at for having been lost as
/// the hub stopped ([`lost_at_start`]): the hub that stopped took it just
/// before it went, so a day covers any stop, and older ones are never read
/// again at every start.
const LOST_AT_START_WITHIN: Millis = 24 * 60 * 60 * 1000;
/// How many of a thread's last pieces are looked through for the last its
/// harness said of an ask ([`last_said_of`]), a page at a time.
const SAID_LOOKBACK: usize = 4096;
const SAID_PAGE: usize = 256;

/// At start, RB-2a's restart gap (M3): a harness's approval the member
/// answered just before the hub stopped, that the hub that stopped had yet
/// to pass on. Its harness no longer waits on it (its close, or its turn's
/// end, was written), so the start sees it answered, never open, and
/// [`Runner::asks_at_start`] passes it by. Whether it reached the harness is
/// read from what the node last wrote of it ([`heard_of`]), and only its
/// positive word that it did not is told the member, once
/// ([`asks::notice_answered_unused`]): never a delivered No said to have
/// gone nowhere. The asks noticed (or noticed before) are returned. The
/// start reads its candidates in its own read of the asks and runs
/// [`said_lost`] off its path; this whole pass is for tests.
#[cfg(test)]
pub(super) async fn lost_at_start(record: &Record, transcripts: &Transcripts, now: Millis) -> Vec<AskId> {
    let since = now.saturating_sub(LOST_AT_START_WITHIN);
    let lost = record.read(move |store| Ok(lost_of(&store.all::<Ask>()?, since))).await.unwrap_or_default();
    said_lost(record, transcripts, lost).await
}

/// The asks of `asks` that may have been lost as the hub stopped
/// ([`lost_in_restart`]), with their threads.
fn lost_of(asks: &[Ask], since: Millis) -> Vec<(AskId, ThreadId)> {
    asks.iter().filter(|ask| lost_in_restart(ask, since)).filter_map(|ask| ask.thread.clone().map(|thread| (ask.id.clone(), thread))).collect()
}

/// Tells the member of each of `lost` whose node says its harness never had
/// the answer ([`Heard::Never`]); the rest are left. The asks noticed (or
/// noticed before).
pub(super) async fn said_lost(record: &Record, transcripts: &Transcripts, lost: Vec<(AskId, ThreadId)>) -> Vec<AskId> {
    let mut noticed = Vec::new();
    for (ask, thread) in lost {
        // One a harness still waits on is told as any answer is
        // ([`Runner::asks_waiting`]).
        if transcripts.open_ask(&ask).is_some() {
            continue;
        }
        // A cut the hub made that its node's word has yet to settle: what
        // the node wrote of it may still be on its way.
        let cut = transcripts.view(&thread).is_some_and(|view| view.cut_seq != 0);
        let (reader, id) = (transcripts.clone(), ask.clone());
        let said = match tokio::task::spawn_blocking(move || last_said_of(&reader, &thread, &id)).await {
            Ok(Ok(said)) => said,
            Ok(Err(err)) => {
                eprintln!("pill-hub: whether the answer to {ask} reached its harness could not be read: {err}");
                continue;
            }
            Err(_) => continue,
        };
        let heard = said.map_or(Heard::Unknown, |(detail, ended_after)| heard_of(&detail, ended_after, cut));
        if heard == Heard::Never && asks::notice_answered_unused(record, &ask).await {
            noticed.push(ask);
        }
    }
    noticed
}

/// Whether `row` is a harness's approval (every part leave to act, named
/// `q1`, `q2`…, never blocking: [`asks::raise_of`]), the hub's, answered
/// since `since` with nothing used: a yes is recorded used before the
/// harness hears it, so an unused one never reached it; a No may have.
/// Never a hosted MCP server's elicitation (its own `approve` part), the
/// hub's ask of which integration a thread uses, or a provider's spend.
fn lost_in_restart(row: &Ask, since: Millis) -> bool {
    let approval = !row.blocking && !row.parts.is_empty() && row.parts.iter().all(|part| part.id.starts_with('q') && matches!(part.spec, pill_proto::PartSpec::Approve { .. }));
    approval
        && asks::answered_unused(row)
        && !crate::scope::hub_integration_ask(row)
        && !row.provider_spend()
        && row.parts.iter().filter_map(|part| part.answer.as_ref()).any(|answer| answer.at >= since)
}

/// What a node's pieces say of whether its harness had an ask's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// It was given one: a close the node wrote answered.
    Given,
    /// It never was: the node said it withdrew the ask, or its turn ended
    /// (the node's own end, after the ask) with the ask never closed.
    Never,
    /// Nothing says: an ask left open with no end of the node's after it,
    /// or the hub's cut its node has yet to settle.
    Unknown,
}

/// What the node last wrote of its ask (`said`), whether the node wrote its
/// turn's end after it (`ended_after`), and whether the hub's cut of the
/// thread is still unsettled by its node (`cut`) say ([`Heard`]): only the
/// node's positive word is ever read as never heard (m1). A close written
/// answered is given, its answers or none (an older engine closes a
/// delivered answer with none recorded); a close written withdrawn never
/// was; an ask never closed was never given only once the node's own end of
/// its turn follows it, with no cut of the hub's pending (its node's close
/// may be on its way still).
fn heard_of(said: &AskDetail, ended_after: bool, cut: bool) -> Heard {
    match said.state {
        wire::AskState::Answered => Heard::Given,
        wire::AskState::Withdrawn => Heard::Never,
        wire::AskState::Open if ended_after && !cut => Heard::Never,
        wire::AskState::Open => Heard::Unknown,
    }
}

/// What `thread`'s harness last said of `ask`, from the newest of its
/// pieces that name it, within the thread's last [`SAID_LOOKBACK`] pieces:
/// its close, else (its turn ended first) the piece that asked it; and
/// whether a piece after that one is its turn's end. `None` when none of
/// them names it, or what was kept beside it is gone. This reads the disk:
/// call it off the async threads.
fn last_said_of(transcripts: &Transcripts, thread: &ThreadId, ask: &AskId) -> Result<Option<(AskDetail, bool)>, String> {
    let mut before = u64::MAX;
    let mut looked = 0;
    let mut ended_after = false;
    while looked < SAID_LOOKBACK {
        let page = transcripts.read_before(thread, before, SAID_PAGE)?;
        let Some(first) = page.first() else { return Ok(None) };
        looked += page.len();
        for piece in page.iter().rev() {
            if matches!(&piece.entry, Some(pill_proto::transcript::EntryBody::Ask { ask: named }) if named == ask) {
                let kept = transcripts.read(thread, piece.seq.saturating_sub(1), 1, true)?;
                return Ok(kept.into_iter().find(|kept| kept.seq == piece.seq).and_then(|kept| kept.ask).map(|said| (said, ended_after)));
            }
            ended_after |= matches!(piece.turn, Some(TurnMark::Ended { .. }));
        }
        before = first.seq;
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    //! TEAR-W10-FU2 RB-2a: what the runner does with a harness's ask once
    //! no harness waits on it, against the real record: one answered with
    //! nothing used (the member's answer landed as its harness stopped
    //! waiting, before or after the runner withdrew it) is said to the
    //! member once, on the thread; one used, withdrawn or still open never.
    //! The runner reaches it from both orders of that race: its withdrawal
    //! refused ([`Runner::withdraw`]), and the answer heard after the close
    //! ([`Runner::ask_settled`]).
    use super::*;
    use crate::asks::{answered_unused, answered_unused_key, asker_of, notice_answered_unused};
    use pill_proto::{Envelope, IdGen};

    const NOW: Millis = 1_800_000_000_000;

    struct Scene {
        dir: std::path::PathBuf,
        record: Record,
        owner: Actor,
        thread: ThreadId,
        ids: IdGen,
        node: NodeId,
        transcripts: Transcripts,
        /// The thread's last piece written.
        seq: u64,
    }

    async fn scene(name: &str) -> Scene {
        let dir = crate::nodes::door_tests::scratch(name);
        let (record, owner, node, transcripts) = crate::nodes::door_tests::with_a_node(&dir).await;
        let owner = Actor::Member { member: owner };
        let create = Command::ThreadCreate(serde_json::from_value(serde_json::json!({ "title": "The release notes" })).unwrap());
        let thread = match record.apply(Envelope::new("t-1", owner.clone(), create)).await.unwrap().output {
            Output::Created { row } => ThreadId::parse(&row.id).unwrap(),
            other => panic!("{other:?}"),
        };
        Scene { dir, record, owner, thread, ids: IdGen::new(), node, transcripts, seq: 0 }
    }

    /// The thread's harness asks leave to run `command`, raised by the hub
    /// as the runner raises it ([`crate::asks::raise_of`], `ask:{ask}`).
    async fn harness_asks(scene: &mut Scene, command: &str) -> AskId {
        let ask: AskId = scene.ids.id(NOW);
        let question = wire::AskQuestion { id: "engine-1".into(), header: "Approve command".into(), text: format!("It wants to run `{command}`. Allow it?"), options: vec!["Yes".into(), "No".into()], ..wire::AskQuestion::default() };
        let detail = AskDetail { kind: wire::AskKind::Approve, state: wire::AskState::Open, questions: vec![question], answers: Vec::new() };
        let raise = asks::raise_of(&scene.thread, &ask, &detail, "Where thread runs");
        scene.record.hub(format!("ask:{ask}"), Command::AskRaise(raise)).await.unwrap();
        ask
    }

    async fn answers(scene: &Scene, ask: &AskId, kind: &str) {
        let answer = serde_json::from_value(serde_json::json!({ "ask": ask, "part": "q1", "value": { "kind": kind } })).unwrap();
        scene.record.apply(Envelope::new(format!("answer:{ask}"), scene.owner.clone(), Command::AskAnswer(answer))).await.unwrap();
    }

    async fn row(scene: &Scene, ask: &AskId) -> Ask {
        let id = ask.clone();
        scene.record.read(move |store| store.find::<Ask>(id.as_str())).await.unwrap().unwrap()
    }

    async fn said(scene: &Scene, ask: &AskId) -> Vec<pill_proto::Notice> {
        let key = answered_unused_key(ask);
        scene.record.read(move |store| Ok(store.all::<pill_proto::Notice>()?.into_iter().filter(|notice| notice.key.as_deref() == Some(key.as_str())).collect::<Vec<_>>())).await.unwrap()
    }

    #[tokio::test]
    async fn rb2a_an_answer_that_lands_as_its_harness_stops_waiting_is_said_once_to_have_gone_nowhere() {
        let mut scene = scene("rb2a-late").await;
        // A yes, and a no: either landed as the harness stopped waiting
        // (the record refused the runner's withdrawal, or the answer was
        // heard after the close), so the harness never had it.
        for kind in ["yes", "no"] {
            let ask = harness_asks(&mut scene, &format!("make deploy-{kind}")).await;
            answers(&scene, &ask, kind).await;
            let withdraw = Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: ask.clone(), note: "its harness stopped waiting for an answer".into() });
            assert!(scene.record.hub(format!("ask-withdrawn:{ask}:closed"), withdraw).await.is_err(), "already answered: the withdrawal is refused");
            assert!(answered_unused(&row(&scene, &ask).await));
            assert!(notice_answered_unused(&scene.record, &ask).await);
            let notices = said(&scene, &ask).await;
            assert_eq!(notices.len(), 1, "{kind}: the member is told");
            assert_eq!(notices[0].thread.as_ref(), Some(&scene.thread), "on the thread that asked");
            assert_eq!(notices[0].text, "Your answer to \u{201c}Approve command\u{201d} arrived after the thread's harness stopped waiting, so it wasn't sent.");
            // Both orders of the race, a replay, a restart: still once.
            assert!(notice_answered_unused(&scene.record, &ask).await);
            assert_eq!(said(&scene, &ask).await.len(), 1, "{kind}: once per ask");
        }
        let _ = std::fs::remove_dir_all(&scene.dir);
    }

    #[tokio::test]
    async fn rb2a_an_answer_used_withdrawn_or_still_open_is_never_said_to_have_gone_nowhere() {
        let mut scene = scene("rb2a-quiet").await;
        // Answered in time: told to its harness, the yes recorded as used.
        let used = harness_asks(&mut scene, "make test").await;
        answers(&scene, &used, "yes").await;
        let using = Command::HubAnswerUsed(AnswerUse { ask: used.clone(), part: "q1".into(), draft: None, spend: None, last_message: None, unapplied: None });
        assert!(matches!(scene.record.hub(format!("answer-used:{used}:q1"), using).await.unwrap().output, Output::AnswerUsed));
        // Withdrawn before anybody answered: nothing to tell.
        let withdrawn = harness_asks(&mut scene, "make lint").await;
        let withdraw = Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), retention_sources: Default::default(), ask: withdrawn.clone(), note: "its turn ended before it was answered".into() });
        scene.record.hub(format!("ask-withdrawn:{withdrawn}:turn-ended"), withdraw).await.unwrap();
        // Still open: still a person's to answer.
        let open = harness_asks(&mut scene, "make fmt").await;
        for ask in [&used, &withdrawn, &open] {
            assert!(!answered_unused(&row(&scene, ask).await), "{ask}");
            assert!(!notice_answered_unused(&scene.record, ask).await, "{ask}");
            assert!(said(&scene, ask).await.is_empty(), "nothing said of {ask}");
        }
        // Answered, unused, but raised by somebody other than the hub: no
        // harness's, nor the runner's to say.
        let late = harness_asks(&mut scene, "make bench").await;
        answers(&scene, &late, "yes").await;
        let mut theirs = row(&scene, &late).await;
        assert!(answered_unused(&theirs));
        assert_eq!(asker_of(&theirs), "the thread's harness", "a harness's ask names its harness");
        theirs.raised.by = scene.owner.clone();
        assert!(!answered_unused(&theirs));
        let _ = std::fs::remove_dir_all(&scene.dir);
    }

    /// The thread's harness writes a piece: a turn's start or end, or what
    /// it said of `ask` (`said`), as a node's pieces are taken and written.
    async fn piece(scene: &mut Scene, turn: Option<TurnMark>, said: Option<(&AskId, AskDetail)>) {
        scene.seq += 1;
        let (entry, ask) = match said {
            Some((ask, detail)) => (Some(pill_proto::transcript::EntryBody::Ask { ask: ask.clone() }), Some(detail)),
            None => (None, None),
        };
        let piece = wire::EntryFrame { thread: scene.thread.clone(), seq: scene.seq, at: NOW + scene.seq as i64, block: scene.seq, open: false, entry, detail: None, turn, ask, retract: false };
        assert!(matches!(scene.transcripts.take(&scene.node, &piece), crate::transcripts::Taken::Next));
        scene.transcripts.write(&scene.node, piece).await;
        scene.transcripts.flush().await;
    }

    fn approval(state: wire::AskState, answers: &[&str]) -> AskDetail {
        let question = wire::AskQuestion { id: "engine-1".into(), header: "Approve command".into(), text: "Allow it?".into(), options: vec!["Yes".into(), "No".into()], ..wire::AskQuestion::default() };
        let answers = if answers.is_empty() { Vec::new() } else { vec![wire::AskAnswer { question: "engine-1".into(), labels: answers.iter().map(|label| (*label).to_owned()).collect() }] };
        AskDetail { kind: wire::AskKind::Approve, state, questions: vec![question], answers }
    }

    /// M3, RB-2a's restart gap: after a restart, a harness's approval the
    /// member answered just before the hub stopped, whose harness no longer
    /// waits on it, is told to the member as gone nowhere only where the
    /// transcript says the harness never had it: its close carried no
    /// answer (withdrawn), or there was none (its turn ended first), or a
    /// yes the record never saw used. A No its harness was given (its close
    /// carries option #2) is never said gone; nor is an old answer, one
    /// still waited on, one whose pieces are not in the transcript, or a
    /// question that wanted words; and a second start says nothing again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn m3_an_approval_answered_as_the_hub_stopped_is_said_gone_only_where_its_harness_never_had_it() {
        let mut scene = scene("m3-lost-at-start").await;
        let start = TurnMark::Started { harness: Some("claude".into()), model: None, member: false, grant: None, turn_id: None };
        piece(&mut scene, Some(start.clone()), None).await;
        // A No given to the harness: its close says option #2.
        let heard = harness_asks(&mut scene, "make deploy-heard").await;
        piece(&mut scene, None, Some((&heard, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &heard, "no").await;
        piece(&mut scene, None, Some((&heard, approval(wire::AskState::Answered, &["#2"])))).await;
        // A No that landed as the harness stopped waiting: closed with none.
        let dropped = harness_asks(&mut scene, "make deploy-dropped").await;
        piece(&mut scene, None, Some((&dropped, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &dropped, "no").await;
        piece(&mut scene, None, Some((&dropped, approval(wire::AskState::Withdrawn, &[])))).await;
        // A yes never used: whatever its close says, its harness never had it.
        let unused_yes = harness_asks(&mut scene, "make deploy-yes").await;
        piece(&mut scene, None, Some((&unused_yes, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &unused_yes, "yes").await;
        // A No answered as its turn ended: never closed on its own.
        let ended = harness_asks(&mut scene, "make deploy-ended").await;
        piece(&mut scene, None, Some((&ended, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &ended, "no").await;
        piece(&mut scene, Some(TurnMark::Ended { outcome: wire::TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None }), None).await;
        // Never in this transcript: nothing says where it went.
        let unseen = harness_asks(&mut scene, "make deploy-unseen").await;
        answers(&scene, &unseen, "no").await;
        // A question that wanted words: its answer is never "used".
        let ask: AskId = scene.ids.id(NOW);
        let words = wire::AskQuestion { id: "engine-2".into(), header: "Name".into(), text: "What should the branch be called?".into(), ..wire::AskQuestion::default() };
        let detail = AskDetail { kind: wire::AskKind::Input, state: wire::AskState::Open, questions: vec![words], answers: Vec::new() };
        scene.record.hub(format!("ask:{ask}"), Command::AskRaise(asks::raise_of(&scene.thread, &ask, &detail, "Where thread runs"))).await.unwrap();
        let text = serde_json::from_value(serde_json::json!({ "ask": ask, "part": "q1", "value": { "kind": "text", "text": "release-notes" } })).unwrap();
        scene.record.apply(Envelope::new(format!("answer:{ask}"), scene.owner.clone(), Command::AskAnswer(text))).await.unwrap();

        let mut noticed = lost_at_start(&scene.record, &scene.transcripts, NOW + 60_000).await;
        noticed.sort();
        let mut gone = vec![dropped.clone(), unused_yes.clone(), ended.clone()];
        gone.sort();
        assert_eq!(noticed, gone, "only the approvals whose harness never had the answer");
        for ask in &gone {
            let notices = said(&scene, ask).await;
            assert_eq!(notices.len(), 1, "{ask}: the member is told, once");
            assert_eq!(notices[0].text, "Your answer to \u{201c}Approve command\u{201d} arrived after the thread's harness stopped waiting, so it wasn't sent.");
        }
        for ask in [&heard, &unseen, &ask] {
            assert!(said(&scene, ask).await.is_empty(), "{ask}: nothing said");
        }
        // A second start: the same asks, said once.
        let again = lost_at_start(&scene.record, &scene.transcripts, NOW + 120_000).await;
        assert_eq!(again.len(), 3);
        for ask in &gone {
            assert_eq!(said(&scene, ask).await.len(), 1, "{ask}: still once");
        }
        // A day on, none of them is looked at again.
        assert!(lost_at_start(&scene.record, &scene.transcripts, NOW + 2 * LOST_AT_START_WITHIN).await.is_empty());
        let _ = std::fs::remove_dir_all(&scene.dir);
    }

    /// m1 (Review 1): only the node's positive word that its harness never
    /// had the answer is told the member. A No whose close an older engine
    /// wrote answered with no answers recorded was delivered; and an ask the
    /// hub's own cut closed (its node's link gone, the node's close and end
    /// possibly still on their way) has no word of the node's after it at
    /// all: neither is said to have gone nowhere, whatever a start reads.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn m1_only_the_nodes_own_word_says_an_answer_never_reached_its_harness() {
        let mut scene = scene("m1-lost-at-start").await;
        let start = TurnMark::Started { harness: Some("claude".into()), model: None, member: false, grant: None, turn_id: None };
        piece(&mut scene, Some(start), None).await;
        // (b) An older engine's close of a delivered No: answered, no answers.
        let older = harness_asks(&mut scene, "make deploy-older").await;
        piece(&mut scene, None, Some((&older, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &older, "no").await;
        piece(&mut scene, None, Some((&older, approval(wire::AskState::Answered, &[])))).await;
        // (a) Asked and answered No, then the hub cut the turn itself (its
        // node's link dropped): no close, no end of the node's after it.
        let cut = harness_asks(&mut scene, "make deploy-cut").await;
        piece(&mut scene, None, Some((&cut, approval(wire::AskState::Open, &[])))).await;
        answers(&scene, &cut, "no").await;
        assert!(scene.transcripts.open_ask(&cut).is_some(), "its harness waits on it while the turn runs");
        scene.transcripts.set_durable(&scene.thread, crate::transcripts::Meta::Cut(scene.seq)).await;
        scene.transcripts.set_durable(&scene.thread, crate::transcripts::Meta::Outcome { outcome: wire::TurnOutcome::Interrupted, error: Some("its node went away".into()) }).await;
        scene.transcripts.flush().await;
        assert!(scene.transcripts.open_ask(&cut).is_none(), "the hub's end closed it");

        assert!(lost_at_start(&scene.record, &scene.transcripts, NOW + 60_000).await.is_empty(), "neither is said gone");
        for ask in [&older, &cut] {
            assert!(said(&scene, ask).await.is_empty(), "{ask}: nothing said");
        }
        // The decision itself, case by case.
        let open = approval(wire::AskState::Open, &[]);
        assert_eq!(heard_of(&approval(wire::AskState::Answered, &[]), false, false), Heard::Given, "an older engine's answered close");
        assert_eq!(heard_of(&approval(wire::AskState::Answered, &["#2"]), true, true), Heard::Given);
        assert_eq!(heard_of(&approval(wire::AskState::Withdrawn, &[]), false, true), Heard::Never);
        assert_eq!(heard_of(&open, true, false), Heard::Never, "the node's end after it, no cut pending");
        assert_eq!(heard_of(&open, false, false), Heard::Unknown, "no end of the node's after it");
        assert_eq!(heard_of(&open, true, true), Heard::Unknown, "the hub's cut still unsettled");
        let _ = std::fs::remove_dir_all(&scene.dir);
    }

    /// HM-9 R2 M-a: a routine's run's peer answer is steered with that
    /// run's mark (`channel.routine`) whether the runner steers it
    /// ([`Runner::peer_came_back`]) or an `op_wait` that took it is dropped
    /// and hands it back ([`Runner::peer_fallback`]): the same steer, so the
    /// message it is folded back as, should it miss the turn, is the run's
    /// too. An unmarked answer stays unmarked either way.
    #[test]
    fn m_a_a_routines_peer_answer_keeps_its_mark_steered_or_handed_back() {
        use crate::peer_waits::{PeerOutcome, PeerWaits};
        use std::sync::{Arc, Mutex};
        let asker = ThreadId::parse("thr_01JD0000000000000000000041").unwrap();
        let peer = "thr_01JD0000000000000000000042";
        let routine = pill_proto::RoutineId::parse("rtn_01JD0000000000000000000051").unwrap();
        for mark in [Some(routine.clone()), None] {
            let mut detail = serde_json::json!({ "question": "q1", "by": peer, "text": "yes", "turn": "turn-1", "queued": false });
            if let Some(routine) = &mark {
                detail["routine"] = serde_json::json!(routine.to_string());
            }
            let came = peer_back(&asker, true, 9, NOW, &detail);
            assert_eq!(came.routine, mark, "read off the event");
            // Taken by an `op_wait`, dropped before it answered: handed back.
            let waits = Arc::new(PeerWaits::default());
            let handed = Arc::new(Mutex::new(Vec::new()));
            let into = handed.clone();
            waits.set_fallback(move |fallback| into.lock().unwrap().push(fallback));
            let watch = waits.watch_op(&asker, "q1");
            assert!(waits.settle_op(&asker, "q1", PeerOutcome::Answered { by: peer.into(), text: "yes".into() }, Some(came.clone())));
            drop(watch);
            let back = handed.lock().unwrap().pop().expect("handed back as the wait let go");
            assert_eq!(back.routine, mark, "the fallback keeps the mark");
            let steered = peer_steer(came).expect("a thread answered");
            let fell_back = peer_steer(back).expect("a thread answered");
            for (path, (turn, order)) in [("steered", steered), ("fell back", fell_back)] {
                let Order::Steer { id, thread, by, text, channel, ephemeral, .. } = order else { panic!("{path}: a steer") };
                assert_eq!((id.as_str(), &thread, turn.as_deref(), ephemeral), ("peer:q1:9", &asker, Some("turn-1"), false), "{path}");
                assert_eq!(by, Actor::Thread { thread: ThreadId::parse(peer).unwrap() }, "{path}");
                assert_eq!(channel.routine, mark, "{path}: steered as the routine's run's (or none's)");
                assert_eq!(channel.sent_at, Some(NOW), "{path}: told as sent when it was answered");
                let folded = channel.message(&id, &text, &by, NOW, Vec::new());
                assert_eq!(folded.from_routine, mark, "{path}: folded back, still the run's (or none's)");
            }
        }
        // Answered by no thread: nothing to steer, either way.
        let nobody = peer_back(&asker, false, 3, NOW, &serde_json::json!({ "question": "q2", "by": "", "text": "gone" }));
        assert!(peer_steer(nobody).is_none());
    }
}
