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

impl Runner {
    /// A node asks whether a run one thread's agent started in another may
    /// go ahead. The record decides; the node is told, with the thread's
    /// own token when it may.
    pub(super) async fn on_helper(&mut self, node: NodeId, frame: HelperFrame) {
        let ask = HelperAsk::from_frame(&node, &frame);
        let elsewhere = self.transcripts.view(&frame.thread).and_then(|view| view.runner()).is_some_and(|holder| holder != node);
        let refused = if elsewhere {
            Some("that thread lives on another machine".to_owned())
        } else if self.outbox.is_sandbox_link(&node) {
            self.link_may_start(&node, &frame).await.err()
        } else {
            None
        };
        let mut answer = if let Some(reason) = refused {
            HelperAnswer::Refused { asked: frame.thread.clone(), reason }
        } else {
            let quiet = self.quiet_under(&frame.parent).await;
            let decides = ByRecord { record: &self.record };
            helper::answer(&ask, &decides, &self.tokens, self.clock.now(), quiet).await
        };
        // Leave given only where the record takes where it runs: a helper
        // the record will not place on this sandbox's link is refused, its
        // turn ended failed, and never told it may go (`#19755` P2-1).
        if let HelperAnswer::Granted { thread, .. } = &answer {
            let thread = thread.clone();
            if let Err(reason) = self.given_leave(&node, &thread).await {
                self.end_turn(&thread, format!("turn-ended:{thread}:refused-leave:{}", ask.at), HowEnded::Failed, Some(reason.clone())).await;
                answer = HelperAnswer::Refused { asked: frame.thread.clone(), reason };
            }
        }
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

    /// Whether a cloud sandbox's link may start `frame.thread`: only a
    /// helper of a thread the link runs, made under it and run nowhere yet
    /// (or by this link already). Never another thread of the workspace.
    pub(super) async fn link_may_start(&self, link: &NodeId, frame: &HelperFrame) -> Result<(), String> {
        let runs_parent = self.transcripts.view(&frame.parent).is_some_and(|view| view.link.as_ref() == Some(link));
        if !runs_parent {
            return Err("a sandbox starts runs only from the thread it runs".into());
        }
        if frame.thread == frame.parent {
            return Err("a thread is not its own helper".into());
        }
        // One the record has: only a helper made under that thread. One it
        // has not yet is a fresh helper the record makes now, under it.
        if let Some(row) = self.thread(&frame.thread).await {
            if row.parent.as_ref().map(|p| &p.thread) != Some(&frame.parent) {
                return Err("that thread was not started from the thread this sandbox runs".into());
            }
        }
        let view = self.transcripts.view(&frame.thread).unwrap_or_default();
        if view.node.is_some() || view.link.as_ref().is_some_and(|l| l != link) {
            return Err("that thread lives on another machine".into());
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

    /// A node has leave to run a thread: the gateway and the transcripts
    /// know whose it is and where it lives. On a cloud sandbox's link the
    /// record is told where its run is placed too; refused there, why, and
    /// the caller refuses the leave ([`Self::note_begun_on_link`]). So is one
    /// on a provider's pool sandbox that may not run its work now
    /// (`SqliteStore::pool_helper_refused`).
    pub(super) async fn given_leave(&mut self, node: &NodeId, thread: &ThreadId) -> Result<(), String> {
        // An Agent-Managed server that does not take its work is given
        // neither its token nor the thread: one that waited in the queue may
        // have left the server's project, or the thread over it, since. Noted
        // there from an earlier run (a move frees only a thread whose row
        // names the server, which a run its harness starts may not), it is
        // let go of now.
        if server_refuses(&self.record, thread, node).await {
            self.leave_refusing_server(thread).await;
            return Err("it no longer runs on the machine that asked to start it".into());
        }
        if !self.outbox.is_sandbox_link(node) {
            pool_leave(&self.record, node, thread, self.clock.now()).await?;
        }
        // The gateway may be asked about its token before the record's
        // events reach this task.
        self.tokens.clear_refused_running(thread);
        self.reseat(thread).await;
        // A helper a cloud sandbox started runs over its link, never as if
        // the link were a node of the workspace.
        if self.outbox.is_sandbox_link(node) {
            self.transcripts.set(thread, Meta::Link(Some(node.clone())));
            if let Some(links) = &self.sandbox_links {
                links.bind_helper(thread, node);
            }
            self.tools.peer_entries().thread_placed(thread);
        } else if self.transcripts.view(thread).is_none_or(|view| view.node.is_none()) {
            self.transcripts.set(thread, Meta::Node(node.clone()));
            self.tools.peer_entries().thread_placed(thread);
        }
        self.transcripts.set(thread, Meta::Created(true));
        // A helper's run over a sandbox's link is begun by its parent's
        // agent, never sent by the hub: the record is told where it runs,
        // with the provider of the sandbox it runs in, as for a turn the
        // hub sends (`#19755` P2-1).
        if self.outbox.is_sandbox_link(node) {
            return self.note_begun_on_link(thread).await;
        }
        Ok(())
    }

    /// The record has started a run that waited in the queue: the node that
    /// holds it is given leave. A node that has gone, or has stopped
    /// waiting, runs nothing, and the room is given back: at once when it
    /// is not connected, and when it says so otherwise.
    pub(super) async fn let_go(&mut self, thread: &ThreadId, ask: HelperAsk) {
        let granted = if self.outbox.connection(&ask.node).is_some() {
            let model = self.thread(thread).await.and_then(|row| row.model).or_else(|| ask.model.clone());
            let quiet = self.quiet_under(&ask.parent).await;
            helper::leave(&ask, thread, model, &self.tokens, self.clock.now(), quiet).ok()
        } else {
            None
        };
        match granted.as_ref().and_then(|answer| answer.frame(ask.at)) {
            Some(frame) => match self.given_leave(&ask.node, thread).await {
                Ok(()) => {
                    let frame = self.said_reads_only(frame).await;
                    self.transcripts.send_after(&ask.node, &frame);
                    self.offer_tools(&ask.node, thread).await;
                }
                // The record will not place it on that sandbox's link: never
                // told it may go, its node is told it may not, and the turn
                // the record started ends failed with why.
                Err(reason) => {
                    let refused = HelperAnswer::Refused { asked: ask.thread.clone(), reason: reason.clone() };
                    if let Some(frame) = refused.frame(ask.at) {
                        self.transcripts.send_after(&ask.node, &frame);
                    }
                    self.end_turn(thread, format!("turn-ended:{thread}:refused-leave:{}", ask.at), HowEnded::Failed, Some(reason)).await;
                }
            },
            None => {
                let why = "its node could not be given leave to run it".to_owned();
                self.end_turn(thread, format!("turn-ended:{thread}:ungranted:{}", ask.at), HowEnded::Failed, Some(why)).await;
            }
        }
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
        let order = Order::Steer { id: question.to_owned(), thread, by: Actor::Thread { thread: from }, text, mentions: Vec::new(), context, ephemeral: true, channel: ChannelSteer { attached: Some(false), ..ChannelSteer::default() }, signal: None };
        self.on_order(turn, order).await;
    }

    /// What came back for a question `thread` asked (`ThreadPeerAnswered`,
    /// `ThreadPeerUnanswered`). A call still waiting on it takes it, and
    /// only it: the call's answer carries it into the turn; a wait no call
    /// takes any more goes on as the rest do. One that comes between two
    /// calls of one wait (the record still waits on it, no call is parked)
    /// settles the asker's entry in place all the same, and goes into the
    /// turn as a steer. One the record queued (the asking turn is over)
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
        use crate::peer_waits::PeerOutcome;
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
        // Taken by the blocking call that waits on it, when one still does.
        // Only while the record still waited on it: once its wait ended
        // (`ThreadPeerWaited`), the call was told so, and an outcome after
        // it is never that call's.
        let blocking = waited && self.tools.peer_waits().settle(&thread, &question, outcome.clone());
        // What the runner would steer, were nobody to take it: an `op_wait`
        // watching the question takes it instead.
        let steers = !queued && !blocking && !self_cancelled;
        // What came back, as steered here or handed back by a dropped
        // `op_wait` ([`Runner::peer_fallback`]): the same steer either way.
        let came = peer_back(&thread, answered, seq, detail);
        let fallback = steers.then(|| came.clone());
        // One the record queued for the asker (its asking turn is over) is
        // kept marked so: the `op_wait` that takes it lets that message go.
        let op = match queued && !blocking {
            true => {
                self.tools.peer_waits().settle_op_queued(&thread, &question, outcome);
                false
            }
            false => self.tools.peer_waits().settle_op(&thread, &question, outcome, fallback),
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
    /// of its steer, and was dropped before answering: steered into the
    /// asking turn as [`Runner::peer_came_back`] would have, durable, so it
    /// reaches the thread's next message if that turn is over.
    pub(super) async fn peer_fallback(&mut self, fallback: crate::peer_waits::PeerFallback) {
        let Some((turn, order)) = peer_steer(fallback) else { return };
        self.on_order(turn, order).await;
    }
}

/// What came back for a peer question `thread` asked, as the record's event
/// (`seq`, `detail`) says it: what the runner steers into the asking turn,
/// or hands an `op_wait` to take in its place. An answer given on a
/// routine's run's doing keeps that run's mark (invariant 9), however it
/// is steered.
fn peer_back(thread: &ThreadId, answered: bool, seq: u64, detail: &serde_json::Value) -> crate::peer_waits::PeerFallback {
    crate::peer_waits::PeerFallback {
        asker: thread.clone(),
        question: detail["question"].as_str().unwrap_or_default().to_owned(),
        by: detail["by"].as_str().unwrap_or_default().to_owned(),
        answered,
        text: detail["text"].as_str().unwrap_or_default().to_owned(),
        seq,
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
    let crate::peer_waits::PeerFallback { asker, question, by, answered, text, seq, turn, routine } = back;
    let from = ThreadId::parse(&by).ok()?;
    let text = peer_answer_text(&question, &by, answered, &text);
    // The hub's framing of a peer's answer: never written by `thread.send_attached`.
    let channel = ChannelSteer { routine, attached: Some(false), ..ChannelSteer::default() };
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
        let start = TurnMark::Started { harness: Some("claude".into()), model: None, member: false, grant: None };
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
        piece(&mut scene, Some(TurnMark::Ended { outcome: wire::TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false }), None).await;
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
        let start = TurnMark::Started { harness: Some("claude".into()), model: None, member: false, grant: None };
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
            let came = peer_back(&asker, true, 9, &detail);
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
                let folded = channel.message(&id, &text, &by, NOW, Vec::new());
                assert_eq!(folded.from_routine, mark, "{path}: folded back, still the run's (or none's)");
            }
        }
        // Answered by no thread: nothing to steer, either way.
        let nobody = peer_back(&asker, false, 3, &serde_json::json!({ "question": "q2", "by": "", "text": "gone" }));
        assert!(peer_steer(nobody).is_none());
    }
}
