//! `pending-replies`: a harness's own requests (approvals, and questions
//! that want words) answered from two devices at once, against the real
//! record (`pill/crates/record/src/reduce/ask.rs`, `run.rs`,
//! `rotation.rs`), with the hub's asks as `pill-hub`'s runner keeps them
//! (`runner/asks.rs`).
//!
//! The node's harness asks within the turn it runs; each request is named
//! by that turn (its epoch: the order the thread's turns started) and a
//! nonce. The hub raises it in the record as the runner does (`ask.raise`
//! by the hub, naming the thread: the record binds it to the running turn)
//! unless the turn it was asked in is over by then, when it closes it
//! unanswered. The member answers from the app and from the phone at once
//! (`ask.answer`). Each answer the record takes, the hub tells the node
//! once (`told`, in memory), naming the request; the node hands it to its
//! harness while it still waits on that request. A turn that finishes
//! stops its harness waiting: the node says so (the hub withdraws,
//! `ask-withdrawn:{ask}:closed`), and at the turn's end the hub withdraws
//! everything it still holds for the thread (`asks_of_ended_turn`,
//! `…:turn-ended`); a turn cut short withdraws what was asked in it
//! (`hub.turn_cut`). The member asks for a fresh session between turns,
//! which the next turn takes. The hub restarts: what it held in memory
//! (its asks, `told`, and its frames on their way to the node) is gone; it
//! withdraws the open asks of a turn that is over or that no harness waits
//! on any more (`asks_at_start`), then raises what a harness waits on and
//! the record lacks, and tells again what the record settled
//! (`asks_waiting`, `ask_settled`). Frames go each way in order, and the
//! node's link may say its last frame again.
//!
//! - each request is resolved once: answered, or voided with its turn
//!   (`obligation-resolved-once`), the kit's [`ObligationLedger`] keyed by
//!   `(epoch, nonce)`;
//! - an answer reaches only the request it answers, in the turn that asked
//!   it, with the record's own answer (`reply-bound-to-turn`); the record
//!   binds a request to the turn it was asked in (`ask-bound-to-turn`);
//! - two devices answering at once have one winner: the record takes one
//!   answer per request and keeps it (`one-winner`);
//! - a request still waited on is never withdrawn under its harness
//!   (`obligations-conserved`); a restarted hub holds again every request a
//!   harness still waits on that the record holds open
//!   (`pending-survives-restart`), and an answer the record holds for one
//!   still waited on is on its way to the node (`reply-not-lost`);
//! - a turn cut short withdraws the requests asked in it
//!   (`ask-voided-on-cut`).
//!
//! Planted bug `answer-bound-by-thread`: the hub's answer names the thread
//! alone, and the node hands it to the oldest request its running turn
//! waits on: an answer lands on another request, or on a newer turn's,
//! and `reply-bound-to-turn` catches it.
//!
//! TEAR-W10-FU2 (RB-2a): the runner reads what the transcript wrote and
//! what the record took in its own turn ([`ReplyAct::HubStep`]: a close's
//! `on_asked`, an answer's `ask_settled`), so the member's answer can land
//! as the harness stops waiting, in either order: the runner's withdrawal
//! refused with no harness waiting, or the answer read after the close.
//! Either way it reached no harness, and the member is told, once, under
//! `notice:ask-answered-unused:{ask}` (`unused-answer-noticed`), and only
//! for such an answer: never one told to the node, a delivered No included
//! (`notice-only-when-unheard`), at most once (`one-notice`).
//!
//! A second planted bug, `late-answer-silent` (`--plant-bug` with
//! `PILL_TEAR_PLANTED_BUG=late-answer-silent`): the runner before RB-2a,
//! saying nothing; `unused-answer-noticed` catches it, as a unit test pins
//! with no environment at all (R2-M6).
//!
//! A turn's end or cut, written, closes every ask its transcript held open
//! (R2-M1): an answer read after it reached no harness, through either
//! notice site.
//!
//! TEAR-W10-FU3 (M3): an approval answered as the hub stopped, its harness
//! no longer waiting, is read at start from what its harness last said of
//! it (`runner::asks::lost_at_start`): never handed, its member is told
//! (`lost-noticed-at-start`).
//!
//! Counted, not asserted:
//! - `answered-as-closed`, the record holding the member's answer as the
//!   runner reads the close;
//! - `answer-lost-in-restart` (RB-2a's restart gap, words only): an answer
//!   in words the runner had yet to read when the hub restarted, after the
//!   harness's close was written. Never "used" whether delivered or not, it
//!   is left unsaid rather than risk saying a delivered one went nowhere.
//!
//! A hosted MCP server's elicitation, and its answer that lands as the
//! server stops waiting (RB-2b), is `mcp-elicitation`'s, below.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use pill_proto::command::*;
use pill_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use super::{answer, ask_row, failure, harness_ask, kind_of, scene, skipped, withdraw};
use crate::sim::{ObligationLedger, Resolution, Violation};
use crate::world::{Names, Rec};

pub const BUG: &str = "answer-bound-by-thread";
/// The second planted bug, chosen by `PILL_TEAR_PLANTED_BUG`: the runner
/// before RB-2a, saying nothing of an answer gone unused.
pub const SILENT_BUG: &str = "late-answer-silent";
const HOST: &str = "record";
const WIRE_MOST: usize = 6;
/// The most requests a trial makes.
const MOST: usize = 5;
const DEVICES: [&str; 2] = ["app", "phone"];

/// A request: the turn it was asked in (by the order turns started) and its
/// nonce in the trial.
type Req = (u64, u64);

type Broke = (String, String);

fn broke(name: &str, message: impl Into<String>) -> Broke {
    (name.to_owned(), message.into())
}

fn of<V: Violation>(violation: V) -> Broke {
    (violation.assertion().to_owned(), violation.to_string())
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ReplyAct {
    /// The hub wants a turn for the thread.
    Want,
    /// The node's harness asks: for leave (`approve`), or for words.
    Request { approve: bool },
    /// The member answers request `r` (in the order the hub raised them)
    /// on `device`: yes, no, or words.
    Answer { r: usize, device: usize, yes: bool },
    /// The node finishes its turn.
    Finish,
    /// The node crashes in its turn.
    Crash,
    /// The member asks for a fresh session.
    Rotate,
    /// The hub restarts.
    Restart,
    /// The hub's next frame reaches the node.
    ToNode,
    /// The node's next frame reaches the hub.
    ToHub,
    /// The node's link says its last frame again.
    Again,
    /// The runner reads the next thing waiting for it (TEAR-W10-FU2).
    HubStep,
}

/// Hub to node.
#[derive(Clone, Debug, PartialEq)]
enum ToNode {
    /// Run this turn, in a fresh session if one is asked for.
    Run { turn: TurnId, fresh: Option<u64> },
    /// The answer to `req` (none: closed unanswered).
    Answer { req: Req, value: Option<Value> },
}

/// Node to hub.
#[derive(Clone, Debug, PartialEq)]
enum ToHub {
    /// Its harness asks (request `req`, in `turn`).
    Asked { req: Req, turn: TurnId, approve: bool },
    /// Its harness waits on `req` no longer.
    Closed { req: Req },
    End { turn: TurnId },
    Cut { turn: TurnId },
}

impl ToNode {
    fn word(&self) -> &'static str {
        match self {
            ToNode::Run { .. } => "run",
            ToNode::Answer { value: Some(_), .. } => "answer",
            ToNode::Answer { value: None, .. } => "closed-unanswered",
        }
    }
}

impl ToHub {
    fn word(&self) -> &'static str {
        match self {
            ToHub::Asked { .. } => "asked",
            ToHub::Closed { .. } => "closed",
            ToHub::End { .. } => "end",
            ToHub::Cut { .. } => "cut",
        }
    }
}

pub struct ReplyApp {
    rec: Rec,
    thread: ThreadId,
    /// The thread's turns, by the order they started.
    started: Vec<TurnId>,
    turns: Names<TurnId>,
    /// The node: the turn it runs (its epoch) and the requests its harness
    /// waits on, oldest first.
    runs: Option<(TurnId, u64)>,
    pending: Vec<Req>,
    /// Sessions the node made (its newest).
    session: u64,
    // The hub, in memory (lost on a restart): the requests it holds, the
    // answers it told the node, and its frames on their way there.
    raised: BTreeMap<Req, AskId>,
    told: BTreeSet<Req>,
    to_node: VecDeque<ToNode>,
    to_hub: VecDeque<ToHub>,
    last_from_node: Option<ToHub>,
    /// Every request the hub ever raised, in order (the trial's names).
    order: Vec<(Req, AskId)>,
    nonce: u64,
    ledger: ObligationLedger<Req>,
    /// The answers the record took, per request.
    takes: BTreeMap<Req, usize>,
    /// What the node handed its harness: the request and the value.
    handed: Vec<(Req, Value)>,
    /// Answers a restarted hub told again.
    retold: BTreeSet<Req>,
    restarts: usize,
    reached: Vec<&'static str>,
    bug: bool,
    // TEAR-W10-FU2 RB-2a: what the runner reads, beside what it holds.
    /// The requests the thread's transcript holds open (`open_ask`): from
    /// the hub raising one to the node's close of it being written. Kept
    /// on disk, so across a restart.
    open_heard: BTreeSet<Req>,
    /// What the runner has yet to read, in order (lost on a restart): a
    /// close the transcript wrote (`Msg::Asked`, [`ReplyAct::HubStep`] runs
    /// `on_asked`) and an answer the record took (its `ask.answered` event,
    /// `ask_settled`).
    inbox: VecDeque<RunnerMsg>,
    /// Every request whose answer the hub ever sent the node: it went
    /// somewhere, and is never said unused.
    ever_told: BTreeSet<Req>,
    /// Answers in words a restart left unread with no harness waiting: the
    /// start finds them answered (not open) and closed, and nothing says so
    /// (RB-2a's restart gap, counted as `answer-lost-in-restart`; an
    /// approval's is said, M3).
    lost: BTreeSet<Req>,
    /// Planted `late-answer-silent`: the runner's code before RB-2a, which
    /// says nothing of an answer gone unused.
    silent: bool,
}

/// What waits for the runner to read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunnerMsg {
    Closed(Req),
    Answered(Req),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReplyReply {
    pub frame: Option<String>,
    pub output: Option<String>,
    pub reached: Vec<String>,
    pub violation: Option<(String, String)>,
}

/// The title a request is raised under: how a hub that restarted finds it.
fn title((epoch, nonce): Req) -> String {
    format!("Request {epoch}.{nonce}")
}

fn req_of(title: &str) -> Option<Req> {
    let (epoch, nonce) = title.strip_prefix("Request ")?.split_once('.')?;
    Some((epoch.parse().ok()?, nonce.parse().ok()?))
}

fn ok<T>(result: Result<T, crate::sim::LedgerViolation<Req>>) -> Result<T, Broke> {
    result.map_err(of)
}

/// The answer the record holds for `ask`, as the hub tells it.
fn answer_of(ask: &Ask) -> Option<Value> {
    ask.parts.first().and_then(|p| p.answer.as_ref()).map(|a| serde_json::to_value(&a.value).unwrap_or(Value::Null))
}

impl ReplyApp {
    fn row(&self) -> Option<Thread> {
        self.rec.thread(&self.thread)
    }

    fn epoch(&self, turn: &TurnId) -> u64 {
        self.started.iter().position(|t| t == turn).map(|at| at as u64 + 1).unwrap_or(0)
    }

    fn ask_of(&self, req: Req) -> Option<AskId> {
        self.order.iter().find(|(r, _)| *r == req).map(|(_, ask)| ask.clone())
    }

    fn req_of_ask(&self, ask: &str) -> Option<Req> {
        self.order.iter().find(|(_, a)| a.as_str() == ask).map(|(req, _)| *req)
    }

    /// Takes in what a command did, event by event, as the runner reads
    /// them.
    fn took(&mut self, applied: &Applied) -> Result<(), Broke> {
        let thread = self.thread.to_string();
        for event in &applied.events {
            match event.kind {
                EventKind::AskAnswered => {
                    let Some(req) = self.req_of_ask(&event.row.id) else { continue };
                    let takes = self.takes.entry(req).or_default();
                    *takes += 1;
                    if *takes > 1 {
                        return Err(broke("one-winner", format!("the record took a second answer to {}", title(req))));
                    }
                    // Read by the runner in its turn, after what came before.
                    self.inbox.push_back(RunnerMsg::Answered(req));
                }
                EventKind::AskWithdrawn => {
                    if let Some(req) = self.req_of_ask(&event.row.id) {
                        self.raised.remove(&req);
                    }
                }
                EventKind::TurnEnded if event.row.id == thread => self.turn_ended()?,
                EventKind::TurnStarted if event.row.id == thread => {
                    let Some(row) = self.row() else { continue };
                    let Some(turn) = row.turn.clone() else { continue };
                    if self.started.contains(&turn) {
                        continue;
                    }
                    self.turns.name(&turn);
                    self.started.push(turn.clone());
                    let fresh = row.rotation.rotation_pending.as_ref().filter(|_| !row.holds_work).map(|_| row.rotation.session_generation);
                    self.to_node.push_back(ToNode::Run { turn, fresh });
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// `ask_settled` / `tell`: the record settled a request; the node is
    /// told its answer once on this connection, naming the request.
    fn settled(&mut self, req: Req) {
        if !self.told.insert(req) {
            return;
        }
        let value = self.ask_of(req).and_then(|ask| ask_row(&self.rec, &ask)).filter(|row| row.state == AskState::Answered).and_then(|row| answer_of(&row));
        if value.is_some() {
            // Told: the runner holds it no longer, and it went somewhere.
            self.raised.remove(&req);
            self.ever_told.insert(req);
        }
        self.to_node.push_back(ToNode::Answer { req, value });
    }

    /// `asks::notice_answered_unused`, as the runner calls it: the
    /// member is told, once, under `notice:ask-answered-unused:{ask}`, that
    /// their answer to `req` reached nobody. Nothing for one not answered.
    fn notice_unused(&mut self, req: Req) {
        if self.silent {
            return;
        }
        let Some(row) = self.ask_of(req).and_then(|ask| ask_row(&self.rec, &ask)) else { return };
        if !answered_unused(&row) {
            return;
        }
        if notice_of(&mut self.rec, &row) == Some(true) {
            self.reached.push("late-answer-noticed");
        }
    }

    /// The runner reads what it has next (`on_asked` for a close,
    /// `ask_settled` for an answer).
    fn hub_step(&mut self, reply: &mut ReplyReply) -> Result<(), Broke> {
        let Some(msg) = self.inbox.pop_front() else { return Ok(()) };
        match msg {
            // `on_asked`, closed: what it held, or what the record holds
            // open, is withdrawn; refused because the member's answer came
            // first, with no harness waiting, the member is told (RB-2a).
            RunnerMsg::Closed(req) => {
                reply.frame = Some("on-asked-closed".to_owned());
                let Some(ask) = self.ask_of(req) else { return Ok(()) };
                let was_held = self.raised.remove(&req).is_some();
                let state = ask_row(&self.rec, &ask).map(|row| row.state);
                if state == Some(AskState::Answered) {
                    // The member's answer came as the harness stopped waiting.
                    self.reached.push("answered-as-closed");
                }
                if was_held || state == Some(AskState::Open) {
                    let applied = withdraw(&mut self.rec, &ask, "closed");
                    let refused = applied.is_err();
                    self.answered(applied, reply)?;
                    if refused && !self.open_heard.contains(&req) {
                        self.notice_unused(req);
                    }
                }
            }
            // `ask_settled`: a harness still waiting is told; one the runner
            // held whose close was written first is the answer gone unused
            // (RB-2a); any other is not the runner's.
            RunnerMsg::Answered(req) => {
                reply.frame = Some("ask-settled".to_owned());
                if self.open_heard.contains(&req) {
                    self.settled(req);
                } else if self.raised.remove(&req).is_some() {
                    self.reached.push("answered-after-close");
                    self.notice_unused(req);
                }
            }
        }
        Ok(())
    }

    /// `asks_of_ended_turn`: what the harness asked and nobody answered is
    /// withdrawn; what was told of the thread is forgotten.
    fn turn_ended(&mut self) -> Result<(), Broke> {
        self.told.clear();
        for (req, ask) in std::mem::take(&mut self.raised) {
            let applied = withdraw(&mut self.rec, &ask, "turn-ended");
            let refused = applied.is_err();
            if self.answered(applied, &mut ReplyReply::default())?.is_some_and(|a| !a.replayed && !skipped(&a)) {
                self.reached.push("withdrawn-at-turn-end");
            }
            if refused && !self.open_heard.contains(&req) {
                self.notice_unused(req);
            }
        }
        Ok(())
    }

    fn answered(&mut self, applied: Result<Applied, Rejected>, reply: &mut ReplyReply) -> Result<Option<Applied>, Broke> {
        match applied {
            Ok(applied) => {
                reply.output = Some(if applied.replayed { "replayed".to_owned() } else { kind_of(&applied.output) });
                if !applied.replayed {
                    self.took(&applied)?;
                }
                Ok(Some(applied))
            }
            Err(rejected) => {
                reply.output = Some(format!("refused: {}", kind_of(&rejected)));
                Ok(None)
            }
        }
    }

    fn hub(&mut self, command: Command, reply: &mut ReplyReply) -> Result<Option<Applied>, Broke> {
        let applied = self.rec.hub(command);
        self.answered(applied, reply)
    }

    fn hub_as(&mut self, id: String, command: Command, reply: &mut ReplyReply) -> Result<Option<Applied>, Broke> {
        let applied = self.rec.hub_as(id, command);
        self.answered(applied, reply)
    }

    /// The node's harness stops waiting on every request of its turn.
    fn void_pending(&mut self) -> Result<Vec<Req>, Broke> {
        let pending = std::mem::take(&mut self.pending);
        for req in &pending {
            ok(self.ledger.resolve(*req, Resolution::Voided))?;
        }
        Ok(pending)
    }

    /// The hub raises what a harness asked in `turn`, while that turn still
    /// runs; else it closes it unanswered.
    fn raise(&mut self, req: Req, turn: &TurnId, approve: bool, reply: &mut ReplyReply) -> Result<(), Broke> {
        let running = self.row().filter(|row| row.state == ThreadState::Running).and_then(|row| row.turn);
        if running.as_ref() != Some(turn) {
            // Its turn is over: no answer could reach it.
            self.reached.push("asked-after-its-turn");
            self.to_node.push_back(ToNode::Answer { req, value: None });
            return Ok(());
        }
        let ask = harness_ask(&mut self.rec, &self.thread, &title(req), approve).map_err(|e| broke("ask-raised", e))?;
        let bound = ask_row(&self.rec, &ask).and_then(|row| row.turn);
        if bound.as_ref() != Some(turn) {
            let name = |t: Option<&TurnId>| t.and_then(|t| self.turns.known(t)).unwrap_or_else(|| "no turn".to_owned());
            return Err(broke("ask-bound-to-turn", format!("{} was asked in {} and bound to {}", title(req), name(Some(turn)), name(bound.as_ref()))));
        }
        self.raised.insert(req, ask.clone());
        self.open_heard.insert(req);
        self.order.push((req, ask));
        reply.output = Some("raised".to_owned());
        Ok(())
    }

    fn perform(&mut self, action: ReplyAct, reply: &mut ReplyReply) -> Result<(), Broke> {
        match action {
            ReplyAct::Want => {
                let wanted = TurnWanted { thread: self.thread.clone(), person_waiting: false, move_up_only_if_queued: false };
                self.hub(Command::HubTurnWanted(wanted), reply)?;
            }
            ReplyAct::Request { approve } => {
                if let Some((turn, epoch)) = self.runs.clone() {
                    self.nonce += 1;
                    let req = (epoch, self.nonce);
                    ok(self.ledger.open(req, if approve { "approval" } else { "words" }))?;
                    self.pending.push(req);
                    self.to_hub.push_back(ToHub::Asked { req, turn, approve });
                }
            }
            ReplyAct::Answer { r, device, yes } => {
                let Some((req, ask)) = self.order.get(r).cloned() else { return Ok(()) };
                let approve = ask_row(&self.rec, &ask).and_then(|row| row.parts.first().map(|p| matches!(p.spec, PartSpec::Approve { .. }))).unwrap_or(true);
                let value = match (approve, yes) {
                    (true, true) => json!({ "kind": "yes" }),
                    (true, false) => json!({ "kind": "no" }),
                    (false, _) => json!({ "kind": "text", "text": format!("Words from the {}", DEVICES[device]) }),
                };
                let before = self.takes.get(&req).copied().unwrap_or(0);
                let applied = answer(&mut self.rec, &ask, value, DEVICES[device]);
                let took = applied.is_ok();
                self.answered(applied, reply)?;
                if before > 0 && !took {
                    self.reached.push("second-device-refused");
                }
                if !approve && took {
                    self.reached.push("words-answered");
                }
            }
            ReplyAct::Finish => {
                if let Some((turn, _)) = self.runs.take() {
                    for req in self.void_pending()? {
                        self.to_hub.push_back(ToHub::Closed { req });
                    }
                    self.to_hub.push_back(ToHub::End { turn });
                }
            }
            ReplyAct::Crash => {
                if let Some((turn, _)) = self.runs.take() {
                    self.void_pending()?;
                    self.to_hub.push_back(ToHub::Cut { turn });
                }
            }
            ReplyAct::Rotate => {
                let rotate = ThreadRotate { thread: Some(self.thread.clone()), handoff: None, include_recent: None };
                let actor = self.rec.member();
                let sent = self.rec.send(actor, Command::ThreadRotate(rotate));
                self.answered(sent, reply)?;
            }
            ReplyAct::Restart => self.restart(reply)?,
            ReplyAct::ToNode => {
                if let Some(frame) = self.to_node.pop_front() {
                    return self.reach_node(frame, reply);
                }
            }
            ReplyAct::ToHub => {
                if let Some(frame) = self.to_hub.pop_front() {
                    self.last_from_node = Some(frame.clone());
                    return self.reach_hub(frame, reply);
                }
            }
            ReplyAct::Again => {
                if let Some(frame) = self.last_from_node.clone() {
                    return self.reach_hub(frame, reply);
                }
            }
            ReplyAct::HubStep => self.hub_step(reply)?,
        }
        Ok(())
    }

    /// The hub restarts (`asks_at_start`, then `asks_waiting`).
    fn restart(&mut self, reply: &mut ReplyReply) -> Result<(), Broke> {
        self.restarts += 1;
        // RB-2a's restart gap: an answer the runner had yet to read, with no
        // harness waiting on it any more, is answered and closed when the
        // start looks. An approval's is read from what its harness last said
        // of it (`runner::asks::lost_at_start`, M3): never handed to it, its
        // member is told; a delivered one (here, any ever told) is not. An
        // answer in words is never "used" either way, so nothing tells a
        // delivered one from one never sent: it stays counted.
        for (req, ask) in self.order.clone() {
            let Some(row) = ask_row(&self.rec, &ask) else { continue };
            let unread = answered_unused(&row) && notices_of(&self.rec, &row.id) == 0;
            if !unread || self.ever_told.contains(&req) || self.open_heard.contains(&req) {
                continue;
            }
            if row.parts.iter().all(|p| matches!(p.spec, PartSpec::Approve { .. })) {
                self.reached.push("lost-noticed-at-start");
                self.notice_unused(req);
            } else if self.lost.insert(req) {
                self.reached.push("answer-lost-in-restart");
            }
        }
        self.inbox.clear();
        self.raised.clear();
        self.told.clear();
        if !self.to_node.is_empty() {
            self.reached.push("restart-lost-frames");
        }
        self.to_node.clear();
        let running = self.row().is_some_and(|row| row.state == ThreadState::Running);
        // An open ask is held again only while its thread runs and a harness
        // still waits on it; any other is withdrawn as over.
        let open: Vec<(Req, AskId)> = self
            .rec
            .store
            .all::<Ask>()
            .unwrap_or_default()
            .into_iter()
            .filter(|ask| ask.state == AskState::Open && ask.from == AskFrom::Harness && ask.thread.as_ref() == Some(&self.thread))
            .filter_map(|ask| req_of(&ask.title).map(|req| (req, ask.id)))
            .collect();
        for (req, ask) in open {
            if running && self.open_heard.contains(&req) {
                self.raised.insert(req, ask);
            } else {
                let applied = withdraw(&mut self.rec, &ask, "turn-ended");
                if self.answered(applied, reply)?.is_some_and(|a| !a.replayed && !skipped(&a)) {
                    self.reached.push("restart-withdrew-ended");
                }
            }
        }
        // What a harness still waits on, as its transcript says
        // (`asks_waiting`): told again if the record settled it.
        for req in self.open_heard.iter().copied().collect::<Vec<_>>() {
            match self.ask_of(req).and_then(|ask| ask_row(&self.rec, &ask)) {
                None => {
                    // Its `asked` is still on the link: raised when it comes.
                }
                Some(row) if row.state == AskState::Open => {}
                Some(_) => {
                    self.settled(req);
                    self.retold.insert(req);
                }
            }
        }
        // Every request a harness waits on that the record holds open, the
        // hub holds again.
        for req in &self.pending {
            let open = self.ask_of(*req).and_then(|ask| ask_row(&self.rec, &ask)).is_some_and(|row| row.state == AskState::Open);
            if open && !self.raised.contains_key(req) {
                return Err(broke("pending-survives-restart", format!("{} is open in the record and its harness waits on it, and the restarted hub does not hold it", title(*req))));
            }
        }
        Ok(())
    }

    fn reach_node(&mut self, frame: ToNode, reply: &mut ReplyReply) -> Result<(), Broke> {
        reply.frame = Some(frame.word().to_owned());
        match frame {
            ToNode::Run { turn, fresh } => {
                if self.runs.is_some() {
                    return Ok(());
                }
                if let Some(generation) = fresh {
                    // The node starts the fresh session; the hub notes it.
                    self.session = self.session.max(generation + 1);
                    let id = format!("rotation:{}:{generation}:started", self.thread);
                    let step = SessionRotationStep { thread: self.thread.clone(), step: RotationStep::Started { generation, stamp: None, frame: None } };
                    self.hub_as(id, Command::HubSessionRotation(step), reply)?;
                }
                let epoch = self.epoch(&turn);
                self.runs = Some((turn, epoch));
            }
            ToNode::Answer { req, value } => {
                let target = if self.bug && value.is_some() { self.pending.first().copied() } else { self.pending.iter().copied().find(|r| *r == req) };
                let Some(target) = target else {
                    if value.is_some() {
                        self.reached.push("late-answer-dropped");
                    }
                    return Ok(());
                };
                self.pending.retain(|r| *r != target);
                let Some(value) = value else {
                    ok(self.ledger.resolve(target, Resolution::Voided))?;
                    return Ok(());
                };
                ok(self.ledger.resolve(target, Resolution::Completed))?;
                self.handed.push((target, value.clone()));
                // Only the record's own answer to that very request, asked in
                // the turn the node runs.
                let ask = self.ask_of(target).and_then(|ask| ask_row(&self.rec, &ask));
                let running = self.runs.as_ref().map(|(_, epoch)| *epoch);
                let theirs = ask.as_ref().and_then(answer_of);
                let bound = ask.as_ref().and_then(|a| a.turn.clone()).map(|t| self.epoch(&t));
                if target != req || theirs.as_ref() != Some(&value) || running != Some(target.0) || bound != Some(target.0) {
                    return Err(broke(
                        "reply-bound-to-turn",
                        format!("the answer {value} to {} was handed to {} (bound to turn {bound:?}, answered {theirs:?}) while the node runs turn {running:?}", title(req), title(target)),
                    ));
                }
                if self.retold.contains(&target) {
                    self.reached.push("answered-across-restart");
                }
                if self.session > 0 {
                    self.reached.push("answered-after-rotation");
                }
            }
        }
        Ok(())
    }

    /// The transcript closes what `turn` asked as its end or cut is written
    /// (`AskOp::CloseAll`): nothing of it is read as waited on again.
    fn forget_open_heard(&mut self, turn: &TurnId) {
        let epoch = self.epoch(turn);
        self.open_heard.retain(|req| req.0 != epoch);
    }

    fn reach_hub(&mut self, frame: ToHub, reply: &mut ReplyReply) -> Result<(), Broke> {
        reply.frame = Some(frame.word().to_owned());
        let thread = self.thread.clone();
        match frame {
            ToHub::Asked { req, turn, approve } => {
                if self.ask_of(req).is_none() && !self.handed.iter().any(|(r, _)| *r == req) {
                    self.raise(req, &turn, approve, reply)?;
                }
            }
            ToHub::Closed { req } => {
                // The close is written: the transcript holds it open no
                // longer, and the runner reads it in its turn.
                if self.ask_of(req).is_some() {
                    self.open_heard.remove(&req);
                    self.inbox.push_back(RunnerMsg::Closed(req));
                }
            }
            ToHub::End { turn } => {
                // A turn's end, written, closes every ask its transcript
                // held open, with no close of its own (R2-M1): no harness
                // waits on them any more.
                self.forget_open_heard(&turn);
                let end = TurnEnd { thread, turn: Some(turn), how: HowEnded::Completed, reason: None };
                self.hub(Command::HubTurnEnd(end), reply)?;
            }
            ToHub::Cut { turn } => {
                // A cut, as an end: what it asked is held open no longer.
                self.forget_open_heard(&turn);
                let id = format!("turn-cut:{thread}:{}", self.epoch(&turn));
                let cut = TurnCut { thread, turn: turn.clone(), reason: "the node crashed".into() };
                if let Some(applied) = self.hub_as(id, Command::HubTurnCut(cut), reply)? {
                    if !applied.replayed && !skipped(&applied) {
                        let open: Vec<String> = self
                            .order
                            .iter()
                            .filter(|(_, ask)| ask_row(&self.rec, ask).is_some_and(|row| row.turn.as_ref() == Some(&turn) && row.state == AskState::Open))
                            .map(|(req, _)| title(*req))
                            .collect();
                        if !open.is_empty() {
                            return Err(broke("ask-voided-on-cut", format!("{} was cut and left {open:?} open", self.turns.known(&turn).unwrap_or_default())));
                        }
                        if self.order.iter().any(|(_, ask)| ask_row(&self.rec, ask).is_some_and(|row| row.turn.as_ref() == Some(&turn) && row.state == AskState::Withdrawn)) {
                            self.reached.push("voided-by-cut");
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, action: ReplyAct) -> ReplyReply {
        let mut reply = ReplyReply::default();
        self.reached.clear();
        if let Err(broke) = self.perform(action, &mut reply) {
            reply.violation = Some(broke);
        }
        reply.reached = self.reached.iter().map(|s| (*s).to_owned()).collect();
        reply
    }
}

impl ReplyApp {
    /// A trial's world over `scene`: `bug` plants `answer-bound-by-thread`,
    /// `silent` plants `late-answer-silent` (the runner before RB-2a).
    fn new(scene: super::Scene, bug: bool, silent: bool) -> ReplyApp {
        ReplyApp {
            rec: scene.rec,
            thread: scene.thread,
            started: Vec::new(),
            turns: Names::new("turn"),
            runs: None,
            pending: Vec::new(),
            session: 0,
            raised: BTreeMap::new(),
            told: BTreeSet::new(),
            to_node: VecDeque::new(),
            to_hub: VecDeque::new(),
            last_from_node: None,
            order: Vec::new(),
            nonce: 0,
            ledger: ObligationLedger::new(),
            takes: BTreeMap::new(),
            handed: Vec::new(),
            retold: BTreeSet::new(),
            restarts: 0,
            reached: Vec::new(),
            bug,
            open_heard: BTreeSet::new(),
            inbox: VecDeque::new(),
            ever_told: BTreeSet::new(),
            lost: BTreeSet::new(),
            silent,
        }
    }
}

pub struct ReplyHost;

impl Host for ReplyHost {
    type App = ReplyApp;
    type Action = ReplyAct;
    type Reply = ReplyReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<ReplyApp, Failure> {
        let scene = scene().map_err(|e| failure("scene", e))?;
        // `--plant-bug` plants `answer-bound-by-thread` (the registry's
        // assertion), or `late-answer-silent` where PILL_TEAR_PLANTED_BUG
        // names it (read as a trial opens: its token replays only under the
        // same value). The latter is also pinned with no environment at all
        // (`tests::late_answer_silent_is_caught_on_unused_answer_noticed`).
        let planted = ctx.bug.as_deref() == Some(BUG);
        let silent = planted && std::env::var("PILL_TEAR_PLANTED_BUG").is_ok_and(|v| v.trim() == SILENT_BUG);
        Ok(ReplyApp::new(scene, planted && !silent, silent))
    }

    fn act(&self, app: &mut ReplyApp, action: ReplyAct, _ctx: &HostCtx) -> Result<ReplyReply, Failure> {
        Ok(app.apply(action))
    }

    fn observe(&self, app: &ReplyApp, _ctx: &HostCtx) -> Option<Value> {
        let row = app.row();
        let asks: Vec<Value> = app
            .order
            .iter()
            .map(|(req, ask)| {
                let row = ask_row(&app.rec, ask);
                json!({ "req": req, "state": row.as_ref().map(|r| r.state.as_str()), "turn": row.as_ref().and_then(|r| r.turn.as_ref()).map(|t| app.turns.known(t)) })
            })
            .collect();
        let to_node: Vec<&str> = app.to_node.iter().map(ToNode::word).collect();
        let to_hub: Vec<&str> = app.to_hub.iter().map(ToHub::word).collect();
        Some(json!({
            "state": row.as_ref().map(|r| r.state.as_str()),
            "turn": row.as_ref().and_then(|r| r.turn.as_ref()).map(|t| app.turns.known(t).unwrap_or_else(|| "unseen".to_owned())),
            "generation": row.as_ref().map(|r| r.rotation.session_generation),
            "runs": app.runs.as_ref().map(|(_, epoch)| *epoch),
            "pending": app.pending,
            "raised": app.raised.keys().collect::<Vec<_>>(),
            "asks": asks,
            "handed": app.handed.iter().map(|(req, _)| *req).collect::<Vec<_>>(),
            "to_node": to_node,
            "to_hub": to_hub,
            "restarts": app.restarts,
        }))
    }
}

pub struct ReplyTest;

#[derive(Clone, Debug, Default, Serialize)]
pub struct ReplyState {
    reached: Vec<(usize, String)>,
}

/// The races a run should reach, with each one's `cover:` floor: the share
/// of 200 trials, sized over seeds 1..12 (`tear-cover-calibrate.mjs`: the
/// lowest share less three binomial SDs) and held on seeds 13..24
/// (TEAR-W10-FU3, with a turn's end or cut closing what it asked, R2-M1:
/// fewer answers told to a harness gone, more said unused). Rarer ones
/// (`answered-as-closed`, `answered-after-close`, `voided-by-cut`,
/// `answered-after-rotation`, `restart-withdrew-ended`,
/// `answered-across-restart`, `withdrawn-at-turn-end`,
/// `answer-lost-in-restart`, `lost-noticed-at-start`: 0-6% on some seed)
/// cannot hold a floor and are collected only; their assertions run on
/// every step, and `late-answer-noticed` (every notice site) holds one.
const REACHED: [(&str, f64); 5] = [
    ("second-device-refused", 33.0),
    ("words-answered", 22.0),
    ("restart-lost-frames", 14.0),
    ("late-answer-dropped", 9.0),
    ("late-answer-noticed", 7.0),
];

impl Test for ReplyTest {
    type State = ReplyState;
    type Action = ReplyAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "pending-replies".to_owned(),
            description: Some(
                "A harness's approvals and questions are answered from two devices at once across turn ends, cuts, rotations and hub restarts: one winner each, bound to the turn that asked, resolved once, never lost"
                    .to_owned(),
            ),
            max_steps: Some(24),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, ReplyHost)
    }

    fn state(&self) -> ReplyState {
        ReplyState::default()
    }

    fn choices(&self, w: &World<'_, ReplyState>) -> Vec<Choice<ReplyAct>> {
        let app = w.app::<ReplyApp>(HOST);
        let room = app.to_hub.len() < WIRE_MOST;
        let mut choices = vec![Choice::exact(ReplyAct::Want).weight(if app.runs.is_none() { 3 } else { 1 })];
        if app.runs.is_some() && room {
            if (app.nonce as usize) < MOST {
                choices.push(Choice::exact(ReplyAct::Request { approve: true }).weight(3));
                choices.push(Choice::exact(ReplyAct::Request { approve: false }).weight(2));
            }
            choices.push(Choice::exact(ReplyAct::Finish).weight(2));
            choices.push(Choice::exact(ReplyAct::Crash));
        }
        for (r, (_, ask)) in app.order.iter().enumerate() {
            // Requests still open are answered often; answered ones again,
            // from the other device, now and then.
            let open = ask_row(&app.rec, ask).is_some_and(|row| row.state == AskState::Open);
            for device in 0..DEVICES.len() {
                choices.push(Choice::exact(ReplyAct::Answer { r, device, yes: true }).weight(if open { 3 } else { 1 }));
            }
            if open {
                choices.push(Choice::exact(ReplyAct::Answer { r, device: 1, yes: false }));
            }
        }
        choices.push(Choice::exact(ReplyAct::Rotate));
        choices.push(Choice::exact(ReplyAct::Restart));
        if !app.to_node.is_empty() {
            choices.push(Choice::exact(ReplyAct::ToNode).weight(5));
        }
        if !app.to_hub.is_empty() {
            choices.push(Choice::exact(ReplyAct::ToHub).weight(5));
        }
        if app.last_from_node.is_some() {
            choices.push(Choice::exact(ReplyAct::Again));
        }
        if !app.inbox.is_empty() {
            // Read now and then, not at once: the member's answer lands
            // between a close being written and the runner reading it.
            choices.push(Choice::exact(ReplyAct::HubStep).weight(2));
        }
        choices
    }

    fn act(&self, w: &mut World<'_, ReplyState>, action: ReplyAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, ReplyState>, _sent: &Sent, reply: Value) -> Result<(), Failure> {
        let r: ReplyReply = serde_json::from_value(reply).map_err(|e| failure("decode", format!("the reply: {e}")))?;
        let step = w.step;
        w.state.reached.retain(|(at, _)| *at == step);
        for label in r.reached {
            w.state.reached.push((step, label));
        }
        if let Some((name, message)) = r.violation {
            return Err(Failure::assert(&name, message));
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, ReplyState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(label);
        }
        let app = w.app::<ReplyApp>(HOST);
        let mut owed: BTreeSet<Req> = app.ledger.open_keys().into_iter().collect();
        for req in &app.pending {
            if !owed.remove(req) {
                return Err(failure("obligations-conserved", format!("{} is waited on and owed by nobody", title(*req))));
            }
        }
        if let Some(req) = owed.first() {
            return Err(failure("obligations-conserved", format!("{} is owed, and no harness waits on it", title(*req))));
        }
        for req in &app.pending {
            let Some(ask) = app.ask_of(*req).and_then(|ask| ask_row(&app.rec, &ask)) else { continue };
            match ask.state {
                AskState::Withdrawn => return Err(failure("obligations-conserved", format!("{} was withdrawn while its harness still waits on it", title(*req)))),
                AskState::Answered => {
                    let told = app.to_node.iter().any(|f| matches!(f, ToNode::Answer { req: r, value: Some(_) } if r == req)) || app.inbox.contains(&RunnerMsg::Answered(*req));
                    if !told {
                        return Err(failure("reply-not-lost", format!("{} is answered in the record and no answer is on its way to the harness that waits on it", title(*req))));
                    }
                }
                AskState::Open => {}
            }
        }
        app.unused_answers_said().map_err(|(name, message)| failure(&name, message))
    }
}

impl ReplyApp {
    /// RB-2a: an answer no harness got is said to its member, once, and
    /// only such an answer (never one told: a delivered No included).
    fn unused_answers_said(&self) -> Result<(), Broke> {
        for (req, ask) in &self.order {
            let Some(row) = ask_row(&self.rec, ask) else { continue };
            let noticed = notices_of(&self.rec, ask);
            if noticed > 1 {
                return Err(broke("one-notice", format!("{} was said unused {noticed} times", title(*req))));
            }
            if noticed > 0 && (self.ever_told.contains(req) || !answered_unused(&row)) {
                return Err(broke("notice-only-when-unheard", format!("{} was said unused, and it was {} (told: {})", title(*req), row.state.as_str(), self.ever_told.contains(req))));
            }
            let read_later = self.open_heard.contains(req) || self.raised.contains_key(req) || self.inbox.iter().any(|m| matches!(m, RunnerMsg::Closed(r) | RunnerMsg::Answered(r) if r == req));
            if answered_unused(&row) && noticed == 0 && !read_later && !self.ever_told.contains(req) && !self.lost.contains(req) {
                return Err(broke("unused-answer-noticed", format!("{} was answered as its harness stopped waiting, no harness ever got it, and its member was never told", title(*req))));
            }
        }
        Ok(())
    }
}

// ------------------------------------------------------- mcp-elicitation

/// `mcp-elicitation` (TEAR-W10-FU2): a hosted MCP server's elicitation, as
/// `pill-hub`'s `mcp_proxy` answers it (`McpHub::elicit`, `OpenElicit`):
/// the hub raises it in Inbox (`ask.raise` by the hub, naming the thread,
/// `to` the member, one `approve` part) and waits; the member answers from
/// the app and the phone; the wait ends woken by the answer or past its
/// time, and the hub reads the ask: open, the server is told `cancel`;
/// answered yes, the yes is recorded as used (`answer-used:{ask}:approve`)
/// before the server hears `accept`, else `decline`. The call may stop
/// first (its future dropped). However the wait ends unsettled, the hub
/// withdraws the ask off the call's path (`ask-withdrawn:{ask}:mcp-elicit`),
/// and the member's answer may land between the wait's end and that
/// withdrawal: the record keeps it answered, the server never hears it.
/// The hub restarts: every wait and every withdrawal on its way is lost,
/// and the start withdraws each open ask the hub raised
/// (`asks_at_start`, `ask-withdrawn:{ask}:turn-ended`), racing the member
/// too. The hub here is the thinnest stand-in saying to the record what
/// `mcp_proxy` and the runner say, under the ids they say it with.
///
/// - an answer the server never heard, kept answered with nothing used
///   once nothing waits on it any more, is said to the member: one notice
///   under `ask-answered-unused:{ask}` (`unused-answer-noticed`), and only
///   then, never for an answer the server heard, a withdrawn or an open
///   ask (`notice-only-when-unheard`), at most once (`one-notice`);
/// - the server hears `accept` only for a yes the record holds as used
///   (`accept-only-if-used`);
/// - an ask nothing waits on any more is never left open (`never-left-open`);
/// - every elicitation is a fresh ask, never an earlier one replayed, across
///   restarts too (`fresh-ask-per-elicit`): the hub raises it under a random
///   id (`mcp_proxy::elicit_command_id`), here the boot and its own count;
/// - the notice names the server, never the harness, even when the start's
///   sweep (the runner's withdrawal) is what finds it (`notice-names-the-server`).
///
/// Planted bug `late-answer-silent`, the code before RB-2b: the refused
/// withdrawal is ignored, as `OpenElicit::drop` and the start's withdrawal
/// did, and `unused-answer-noticed` catches it.
///
/// Counted, not asserted: `answer-lost-in-restart`, an answer the record
/// took while the hub still waited, before it restarted and before its wait
/// read it: the start finds it answered, not open, and nothing that waited
/// on it is left to say so.
pub const ELICIT_BUG: &str = "late-answer-silent";
const ELICIT_HOST: &str = "hub";
/// The most elicitations a trial makes.
const CALLS_MOST: usize = 4;
/// The part an elicitation's yes or no is (`remote_mcp_elicit::APPROVE`).
const APPROVE: &str = "approve";

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ElicitAct {
    /// The hosted server's call asks (`elicitation/create`).
    Ask,
    /// The member answers elicitation `e` on `device`: yes or no.
    Answer { e: usize, device: usize, yes: bool },
    /// The hub's wait on `e` ends (woken, or past its time) and it replies.
    Wake { e: usize },
    /// The call of `e` stops before its wait ends.
    Stop { e: usize },
    /// The oldest withdrawal a wait's end sent off runs.
    Withdraw,
    /// The hub restarts.
    Restart,
    /// The restarted hub withdraws the next open ask it raised.
    Sweep,
}

/// What became of an elicitation's wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Fate {
    Waiting,
    /// The server was told this, and nothing more is done of it.
    Heard(Said),
    /// The wait ended unsettled (told `cancel`, a yes not usable, or its
    /// call stopped): its withdrawal is on its way.
    Dropping,
    /// That withdrawal ran.
    Dropped,
    /// The hub restarted while it waited or its withdrawal was on its way.
    Lost,
    /// The restarted hub's start withdrew it (or found it answered).
    Swept,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Said {
    Accept,
    Decline,
    /// Its ask withdrawn by the time the wait read it (`reply_of`).
    Cancel,
}

struct Elicitation {
    ask: AskId,
    fate: Fate,
}

pub struct ElicitApp {
    rec: Rec,
    thread: ThreadId,
    calls: Vec<Elicitation>,
    /// Withdrawals sent off by waits that ended unsettled, oldest first.
    drops: VecDeque<usize>,
    /// What the restarted hub's start still withdraws.
    sweep: VecDeque<usize>,
    restarts: usize,
    /// Raises this boot: the hub's own counter, nought again at each start.
    raised_this_boot: usize,
    reached: Vec<&'static str>,
    bug: bool,
}

/// The notice key `pill-hub` says an unused answer under
/// (`asks::answered_unused_key`).
fn unused_key(ask: &AskId) -> String {
    format!("ask-answered-unused:{ask}")
}

/// `asks::answered_unused`: answered by the member, raised by the hub, and
/// no answer of it used.
fn answered_unused(row: &Ask) -> bool {
    row.state == AskState::Answered && matches!(row.raised.by, Actor::Hub) && row.parts.iter().all(|p| p.answer.as_ref().is_none_or(|a| a.used.is_none()))
}

/// How many notices the record keeps under `ask`'s unused-answer key.
fn notices_of(rec: &Rec, ask: &AskId) -> usize {
    let key = unused_key(ask);
    rec.store.all::<Notice>().unwrap_or_default().iter().filter(|n| n.key.as_deref() == Some(key.as_str())).count()
}

/// `asks::notice_answered_unused`'s words, around the ask's title and who
/// stopped waiting (`asks::asker_of`): this crate never links `pill-hub`,
/// so they are kept here once, and `tests::the_notice_is_said_in_the_hubs_own_words`
/// holds them to the hub's source, so the model never drifts from what a
/// member reads (R2-M5).
const NOTICE_WORDS: [&str; 3] = ["Your answer to \u{201c}", "\u{201d} arrived after ", " stopped waiting, so it wasn't sent."];
/// Who stopped waiting, as `asks::asker_of` says it: a harness, or a hosted
/// server whose place says nothing but its host.
const HARNESS_ASKER: &str = "the thread's harness";
const SERVER_ASKER: &str = "the MCP server";
/// What parts an elicitation's place (`name · server · host`).
const PLACE_PARTS: &str = " \u{00b7} ";

/// The notice an unused answer to `title` is said in, `asker` having
/// stopped waiting.
fn notice_text(title: &str, asker: &str) -> String {
    format!("{}{}{}{}{}", NOTICE_WORDS[0], title.trim(), NOTICE_WORDS[1], asker, NOTICE_WORDS[2])
}

/// `asks::asker_of`: an elicitation (one `approve` part, never blocking)
/// names where it acts, its host left off; any other ask is a harness's.
fn asker_of(row: &Ask) -> String {
    let place = (!row.blocking).then(|| row.parts.iter().find(|p| p.id == APPROVE)).flatten().and_then(|p| match &p.spec {
        PartSpec::Approve { place, .. } => Some(place.as_str()),
        _ => None,
    });
    match place {
        Some(place) => {
            let shown = place.rsplit_once(PLACE_PARTS).map_or(place, |(server, _host)| server).trim();
            if shown.is_empty() { SERVER_ASKER.to_owned() } else { shown.to_owned() }
        }
        None => HARNESS_ASKER.to_owned(),
    }
}

/// `asks::notice_answered_unused`'s post, as the hub says it
/// (`notice:{key}`): Some(fresh) when the record took it, None refused.
fn notice_of(rec: &mut Rec, row: &Ask) -> Option<bool> {
    let key = unused_key(&row.id);
    let post = NoticePost {
        id: None,
        text: notice_text(&row.title, &asker_of(row)),
        links: Vec::new(),
        key: Some(key.clone()),
        project: None,
        thread: row.thread.clone(),
        supersedes: Vec::new(),
        deliverables: Vec::new(),
    };
    rec.hub_as(format!("notice:{key}"), Command::NoticePost(post)).ok().map(|applied| !applied.replayed)
}

fn used(row: &Ask) -> bool {
    row.parts.iter().any(|p| p.id == APPROVE && p.answer.as_ref().is_some_and(|a| a.used.is_some()))
}

fn approved(row: &Ask) -> bool {
    row.parts.iter().any(|p| p.id == APPROVE && p.answer.as_ref().is_some_and(|a| matches!(a.value, AnswerValue::Yes | AnswerValue::Always { .. })))
}

impl ElicitApp {
    fn row(&self, e: usize) -> Option<Ask> {
        self.calls.get(e).and_then(|c| ask_row(&self.rec, &c.ask))
    }

    fn notices(&self, e: usize) -> usize {
        self.calls.get(e).map_or(0, |call| notices_of(&self.rec, &call.ask))
    }

    /// `asks::notice_answered_unused`, said by the hub under
    /// `notice:{key}`: nothing for an ask not answered and unused.
    fn notice_unused(&mut self, e: usize, reply: &mut ElicitReply) {
        let Some(row) = self.row(e) else { return };
        if !answered_unused(&row) {
            return;
        }
        match notice_of(&mut self.rec, &row) {
            Some(true) => self.reached.push("late-answer-noticed"),
            Some(false) => {}
            None => reply.output = Some("notice refused".to_owned()),
        }
        // The start's sweep goes through the runner's withdrawal, and names
        // the server all the same (Step 3 M1): what is said is read back.
        if let Some(said) = self.rec.store.all::<Notice>().unwrap_or_default().into_iter().find(|n| n.key.as_deref() == Some(unused_key(&row.id).as_str())) {
            // What the member reads, whole: the place the server was
            // raised with, its host left off, never the harness.
            if said.text != notice_text(&row.title, "Google Workspace \u{00b7} Gmail") {
                reply.violation = Some(broke("notice-names-the-server", format!("an elicitation's unused answer was said as: {}", said.text)));
            }
        }
    }

    /// A withdrawal the hub sends for `e` as nothing waits on it any more,
    /// `why` its id's last word: refused because the member's answer
    /// landed first, the member is told (unless the planted bug drops it).
    fn withdraw(&mut self, e: usize, why: &str, reply: &mut ElicitReply) {
        let ask = self.calls[e].ask.clone();
        let note = if why == "mcp-elicit" { "The server stopped waiting for an answer." } else { "its turn ended before it was answered" };
        match self.rec.hub_as(format!("ask-withdrawn:{ask}:{why}"), Command::AskWithdraw(AskWithdraw { note_files: Vec::new(), note_stored: Vec::new(), note_refs: Vec::new(), kept_files: Vec::new(), ask, note: note.into(), retention_sources: Vec::new() })) {
            Ok(applied) => {
                reply.output = Some(if applied.replayed { "replayed".to_owned() } else { kind_of(&applied.output) });
                self.reached.push(if why == "mcp-elicit" { "unanswered-withdrawn" } else { "restart-swept" });
            }
            Err(rejected) => {
                reply.output = Some(format!("refused: {}", kind_of(&rejected)));
                if !self.bug {
                    self.notice_unused(e, reply);
                }
            }
        }
    }

    fn perform(&mut self, action: ElicitAct, reply: &mut ElicitReply) -> Result<(), Broke> {
        match action {
            ElicitAct::Ask => {
                let n = self.calls.len() + 1;
                self.raised_this_boot += 1;
                let raise = json!({
                    "thread": self.thread,
                    "to": self.rec.owner,
                    "title": format!("Send email {n}?"),
                    "context": "A hosted MCP server asks before it goes on: a test fixture.",
                    "parts": [{ "id": APPROVE, "kind": "approve", "action": format!("Send email {n}?"), "does": format!("Send email {n} to lee@example.com?"), "where": "Google Workspace \u{00b7} Gmail \u{00b7} gmailmcp.googleapis.com", "undo": "Not from Pill once approved: answer No to stop it" }],
                });
                let raise: AskRaise = serde_json::from_value(raise).map_err(|e| broke("ask-raised", format!("an elicitation: {e}")))?;
                // Fresh per elicitation, as `mcp_proxy::elicit_command_id`'s
                // random id is: the boot and this boot's own count (which
                // starts again at each restart, as the hub's counter does).
                let id = format!("mcp-elicit:{}:{}", self.restarts, self.raised_this_boot);
                let applied = self.rec.hub_as(id, Command::AskRaise(raise)).map_err(|r| broke("ask-raised", format!("`ask.raise` was refused: {}", kind_of(&r))))?;
                let Output::Raised { ask } = &applied.output else { return Err(broke("ask-raised", format!("`ask.raise` answered {}", kind_of(&applied.output)))) };
                if applied.replayed || self.calls.iter().any(|c| c.ask == ask.id) {
                    return Err(broke("fresh-ask-per-elicit", format!("elicitation {n} was answered with an earlier elicitation's ask")));
                }
                self.calls.push(Elicitation { ask: ask.id.clone(), fate: Fate::Waiting });
                reply.output = Some("raised".to_owned());
            }
            ElicitAct::Answer { e, device, yes } => {
                let Some(call) = self.calls.get(e) else { return Ok(()) };
                let before = self.row(e).map(|r| r.state);
                let value = if yes { json!({ "kind": "yes" }) } else { json!({ "kind": "no" }) };
                let answer = json!({ "ask": call.ask, "part": APPROVE, "value": value, "through": DEVICES[device] });
                let answer: pill_proto::command::AskAnswer = serde_json::from_value(answer).map_err(|e| broke("answer", format!("an answer: {e}")))?;
                let actor = self.rec.member();
                match self.rec.send(actor, Command::AskAnswer(answer)) {
                    Ok(applied) => reply.output = Some(kind_of(&applied.output)),
                    Err(rejected) => {
                        reply.output = Some(format!("refused: {}", kind_of(&rejected)));
                        if before == Some(AskState::Answered) {
                            self.reached.push("second-device-refused");
                        }
                    }
                }
            }
            ElicitAct::Wake { e } => {
                if self.calls.get(e).map(|c| c.fate) != Some(Fate::Waiting) {
                    return Ok(());
                }
                let Some(row) = self.row(e) else { return Ok(()) };
                let fate = match row.state {
                    // Past its time with nobody's answer: `cancel`, and withdrawn.
                    AskState::Open => {
                        self.reached.push("timed-out");
                        Fate::Dropping
                    }
                    AskState::Withdrawn => Fate::Heard(Said::Cancel),
                    AskState::Answered if approved(&row) => {
                        let ask = row.id.clone();
                        let using = Command::HubAnswerUsed(AnswerUse { ask: ask.clone(), part: APPROVE.to_owned(), draft: None, spend: None, last_message: None, unapplied: None });
                        match self.rec.hub_as(format!("answer-used:{ask}:{APPROVE}"), using) {
                            Ok(applied) if matches!(applied.output, Output::AnswerUsed) => {
                                self.reached.push("accepted-and-used");
                                Fate::Heard(Said::Accept)
                            }
                            // A yes the record will not let be used: `decline`,
                            // and nothing waits on the ask any more. Defensive:
                            // one approve part, no `together`, no `on`, so the
                            // record never refuses it here (Step 3 M5c).
                            _ => Fate::Dropping,
                        }
                    }
                    AskState::Answered => {
                        self.reached.push("declined-heard");
                        Fate::Heard(Said::Decline)
                    }
                };
                if fate == Fate::Dropping {
                    self.drops.push_back(e);
                }
                self.calls[e].fate = fate;
                reply.output = Some(match fate {
                    Fate::Heard(Said::Accept) => "accept",
                    Fate::Heard(Said::Decline) => "decline",
                    // Told `cancel`: past its time, or its ask withdrawn.
                    _ => "cancel",
                }.to_owned());
            }
            ElicitAct::Stop { e } => {
                if self.calls.get(e).map(|c| c.fate) == Some(Fate::Waiting) {
                    self.calls[e].fate = Fate::Dropping;
                    self.drops.push_back(e);
                    reply.output = Some("stopped".to_owned());
                }
            }
            ElicitAct::Withdraw => {
                if let Some(e) = self.drops.pop_front() {
                    self.calls[e].fate = Fate::Dropped;
                    self.withdraw(e, "mcp-elicit", reply);
                }
            }
            ElicitAct::Restart => {
                self.restarts += 1;
                self.raised_this_boot = 0;
                self.drops.clear();
                self.sweep.clear();
                for e in 0..self.calls.len() {
                    if !matches!(self.calls[e].fate, Fate::Waiting | Fate::Dropping | Fate::Lost) {
                        continue;
                    }
                    let row = self.row(e);
                    if row.as_ref().is_some_and(answered_unused) && matches!(self.calls[e].fate, Fate::Waiting | Fate::Dropping) {
                        self.reached.push("answer-lost-in-restart");
                    }
                    self.calls[e].fate = Fate::Lost;
                    // `asks_at_start`: what the hub raised and the record
                    // holds open, it withdraws as over.
                    if row.is_some_and(|r| r.state == AskState::Open && matches!(r.raised.by, Actor::Hub)) {
                        self.sweep.push_back(e);
                    }
                }
            }
            ElicitAct::Sweep => {
                if let Some(e) = self.sweep.pop_front() {
                    self.calls[e].fate = Fate::Swept;
                    self.withdraw(e, "turn-ended", reply);
                }
            }
        }
        Ok(())
    }

    fn apply(&mut self, action: ElicitAct) -> ElicitReply {
        let mut reply = ElicitReply::default();
        self.reached.clear();
        if let Err(broke) = self.perform(action, &mut reply) {
            reply.violation = Some(broke);
        }
        reply.reached = self.reached.iter().map(|s| (*s).to_owned()).collect();
        reply
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ElicitReply {
    pub output: Option<String>,
    pub reached: Vec<String>,
    pub violation: Option<(String, String)>,
}

pub struct ElicitHost;

impl Host for ElicitHost {
    type App = ElicitApp;
    type Action = ElicitAct;
    type Reply = ElicitReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<ElicitApp, Failure> {
        let scene = scene().map_err(|e| failure("scene", e))?;
        Ok(ElicitApp {
            rec: scene.rec,
            thread: scene.thread,
            calls: Vec::new(),
            drops: VecDeque::new(),
            sweep: VecDeque::new(),
            restarts: 0,
            raised_this_boot: 0,
            reached: Vec::new(),
            bug: ctx.bug.as_deref() == Some(ELICIT_BUG),
        })
    }

    fn act(&self, app: &mut ElicitApp, action: ElicitAct, _ctx: &HostCtx) -> Result<ElicitReply, Failure> {
        Ok(app.apply(action))
    }

    fn observe(&self, app: &ElicitApp, _ctx: &HostCtx) -> Option<Value> {
        let calls: Vec<Value> = (0..app.calls.len())
            .map(|e| {
                let row = app.row(e);
                json!({ "fate": app.calls[e].fate, "state": row.as_ref().map(|r| r.state.as_str()), "used": row.as_ref().is_some_and(used), "noticed": app.notices(e) })
            })
            .collect();
        Some(json!({ "calls": calls, "drops": app.drops, "sweep": app.sweep, "restarts": app.restarts }))
    }
}

pub struct ElicitTest;

#[derive(Clone, Debug, Default, Serialize)]
pub struct ElicitState {
    reached: Vec<(usize, String)>,
}

/// The races a run should reach, with each one's `cover:` floor: the share
/// of 200 trials, sized over seeds 1..12 (`tear-cover-calibrate.mjs`: the
/// lowest share less three binomial SDs) and held on seeds 13..24. Every
/// label holds a floor; `answer-lost-in-restart` is the counted residual
/// (its assertion is none), floored so the restart race stays exercised.
const ELICIT_REACHED: [(&str, f64); 8] = [
    ("second-device-refused", 93.0),
    ("late-answer-noticed", 63.0),
    ("timed-out", 57.0),
    ("answer-lost-in-restart", 35.0),
    ("accepted-and-used", 28.0),
    ("unanswered-withdrawn", 25.0),
    ("declined-heard", 13.0),
    ("restart-swept", 7.0),
];

impl Test for ElicitTest {
    type State = ElicitState;
    type Action = ElicitAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "mcp-elicitation".to_owned(),
            description: Some(
                "A hosted MCP server's elicitations are answered from two devices while their waits end, their calls stop and the hub restarts: an answer the server never heard is said to the member once, and only then"
                    .to_owned(),
            ),
            max_steps: Some(20),
            bug: Some(ELICIT_BUG.to_owned()),
            services: None,
            hosts: vec![ELICIT_HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(ELICIT_REACHED.iter().map(|(label, floor)| CoverRequirement { label: (*label).to_owned(), min_percent: *floor }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(ELICIT_HOST, ElicitHost)
    }

    fn state(&self) -> ElicitState {
        ElicitState::default()
    }

    fn choices(&self, w: &World<'_, ElicitState>) -> Vec<Choice<ElicitAct>> {
        let app = w.app::<ElicitApp>(ELICIT_HOST);
        let mut choices = Vec::new();
        if app.calls.len() < CALLS_MOST {
            choices.push(Choice::exact(ElicitAct::Ask).weight(if app.calls.iter().any(|c| c.fate == Fate::Waiting) { 2 } else { 4 }));
        }
        for (e, call) in app.calls.iter().enumerate() {
            let open = ask_row(&app.rec, &call.ask).is_some_and(|row| row.state == AskState::Open);
            if open {
                choices.push(Choice::exact(ElicitAct::Answer { e, device: 0, yes: true }).weight(3));
                choices.push(Choice::exact(ElicitAct::Answer { e, device: 1, yes: false }).weight(2));
            } else {
                choices.push(Choice::exact(ElicitAct::Answer { e, device: 1, yes: true }));
            }
            if call.fate == Fate::Waiting {
                choices.push(Choice::exact(ElicitAct::Wake { e }).weight(3));
                choices.push(Choice::exact(ElicitAct::Stop { e }).weight(2));
            }
        }
        if !app.drops.is_empty() {
            choices.push(Choice::exact(ElicitAct::Withdraw).weight(3));
        }
        if !app.sweep.is_empty() {
            choices.push(Choice::exact(ElicitAct::Sweep).weight(3));
        }
        choices.push(Choice::exact(ElicitAct::Restart));
        choices
    }

    fn act(&self, w: &mut World<'_, ElicitState>, action: ElicitAct) -> Result<(), Failure> {
        w.send(ELICIT_HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, ElicitState>, _sent: &Sent, reply: Value) -> Result<(), Failure> {
        let r: ElicitReply = serde_json::from_value(reply).map_err(|e| failure("decode", format!("the reply: {e}")))?;
        let step = w.step;
        w.state.reached.retain(|(at, _)| *at == step);
        for label in r.reached {
            w.state.reached.push((step, label));
        }
        if let Some((name, message)) = r.violation {
            return Err(Failure::assert(&name, message));
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, ElicitState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(label);
        }
        let app = w.app::<ElicitApp>(ELICIT_HOST);
        for (e, call) in app.calls.iter().enumerate() {
            let name = format!("elicitation {}", e + 1);
            let Some(row) = ask_row(&app.rec, &call.ask) else { continue };
            let noticed = app.notices(e);
            if noticed > 1 {
                return Err(failure("one-notice", format!("{name} was said unused {noticed} times")));
            }
            // Nothing waits on it any more, and nothing more will be done of it.
            let done = matches!(call.fate, Fate::Dropped | Fate::Swept);
            if done && row.state == AskState::Open {
                return Err(failure("never-left-open", format!("{name} is open in the record and nothing waits on it ({:?})", call.fate)));
            }
            if done && answered_unused(&row) && noticed == 0 {
                return Err(failure("unused-answer-noticed", format!("{name} was answered as its wait ended, the server never heard it ({:?}), and its member was never told", call.fate)));
            }
            if noticed > 0 && (!matches!(call.fate, Fate::Dropped | Fate::Swept | Fate::Lost) || !answered_unused(&row)) {
                return Err(failure("notice-only-when-unheard", format!("{name} was said unused while {:?}, {} in the record (used: {})", call.fate, row.state.as_str(), used(&row))));
            }
            if call.fate == Fate::Heard(Said::Accept) && !used(&row) {
                return Err(failure("accept-only-if-used", format!("{name}: the server heard accept for a yes the record does not hold as used")));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pill-hub`'s source of the words its notice is said in
    /// (`asks::notice_answered_unused`, `asks::asker_of`).
    const HUB_ASKS: &str = include_str!("../../../crates/hub/src/asks.rs");

    /// `text` as a Rust string literal writes it: every character past
    /// ASCII as `\u{…}`, as the hub's source does.
    fn written(text: &str) -> String {
        text.chars().map(|c| if c.is_ascii() { c.to_string() } else { format!("\\u{{{:04x}}}", c as u32) }).collect()
    }

    /// R2-M5: the notice `notice-names-the-server` reads back is the one
    /// the hub says, word for word: the model's words are found in the
    /// hub's own source, so a change there turns this red rather than
    /// leaving the model checking its own copy.
    #[test]
    fn the_notice_is_said_in_the_hubs_own_words() {
        let template = format!("\"{}{{}}{}{{}}{}\"", written(NOTICE_WORDS[0]), written(NOTICE_WORDS[1]), written(NOTICE_WORDS[2]));
        assert!(HUB_ASKS.contains(&template), "the hub's notice is not {template}");
        for word in [HARNESS_ASKER, SERVER_ASKER, PLACE_PARTS] {
            let literal = format!("\"{}\"", written(word));
            assert!(HUB_ASKS.contains(&literal), "the hub's asker_of does not say {literal}");
        }
        assert!(HUB_ASKS.contains("format!(\"ask-answered-unused:{ask}\")"), "the notice's key");
        assert_eq!(unused_key(&"ask_01ARZ3NDEKTSV4RRFFQ69G5FB2".parse().unwrap()), "ask-answered-unused:ask_01ARZ3NDEKTSV4RRFFQ69G5FB2");
        assert_eq!(notice_text(" Send email 1? ", "Google Workspace \u{00b7} Gmail"), "Your answer to \u{201c}Send email 1?\u{201d} arrived after Google Workspace \u{00b7} Gmail stopped waiting, so it wasn't sent.");
    }

    /// The runner, or the runner before RB-2a (`silent`), through one
    /// script of steps, every reply free of any violation.
    fn run(silent: bool, steps: &[ReplyAct]) -> ReplyApp {
        let mut app = ReplyApp::new(scene().expect("the scene"), false, silent);
        for (at, step) in steps.iter().enumerate() {
            let reply = app.apply(*step);
            assert!(reply.violation.is_none(), "step {at} ({step:?}): {:?}", reply.violation);
        }
        app
    }

    /// A turn runs, its harness asks leave, and the hub raises it.
    const ASKED: [ReplyAct; 4] = [ReplyAct::Want, ReplyAct::ToNode, ReplyAct::Request { approve: true }, ReplyAct::ToHub];

    /// R2-M6: `late-answer-silent` (the runner before RB-2a) is caught on
    /// `unused-answer-noticed`, chosen with no `PILL_TEAR_PLANTED_BUG` at
    /// all: the turn finishes, its close is written, the member's yes lands
    /// before the runner reads the close, and the runner's refused
    /// withdrawal says nothing. The runner as it is tells the member once.
    #[test]
    fn late_answer_silent_is_caught_on_unused_answer_noticed() {
        let late = [ReplyAct::Finish, ReplyAct::ToHub, ReplyAct::Answer { r: 0, device: 0, yes: true }, ReplyAct::HubStep, ReplyAct::HubStep];
        let steps: Vec<ReplyAct> = ASKED.iter().chain(late.iter()).copied().collect();
        let silent = run(true, &steps);
        let (name, message) = silent.unused_answers_said().expect_err("the silent runner is caught");
        assert_eq!(name, "unused-answer-noticed", "{message}");
        assert_eq!(notices_of(&silent.rec, &silent.order[0].1), 0);

        let fixed = run(false, &steps);
        assert_eq!(fixed.unused_answers_said(), Ok(()));
        assert_eq!(notices_of(&fixed.rec, &fixed.order[0].1), 1, "its member is told, once");
    }

    /// R2-M1: a node that crashes mid-turn writes no close for what its
    /// harness asked, but its cut closes it all the same: an answer the
    /// record took meanwhile reached no harness, and once the cut is in,
    /// the runner says so rather than telling a harness that is gone.
    #[test]
    fn a_cut_closes_what_its_turn_asked_and_an_answer_after_it_is_said_unused() {
        let crash = [ReplyAct::Crash, ReplyAct::Answer { r: 0, device: 1, yes: false }, ReplyAct::ToHub, ReplyAct::HubStep];
        let steps: Vec<ReplyAct> = ASKED.iter().chain(crash.iter()).copied().collect();
        let fixed = run(false, &steps);
        assert!(fixed.open_heard.is_empty(), "the cut closed what its turn asked");
        assert!(fixed.ever_told.is_empty(), "no answer told to a harness that is gone");
        assert_eq!(fixed.unused_answers_said(), Ok(()));
        assert_eq!(notices_of(&fixed.rec, &fixed.order[0].1), 1, "its member is told, once");

        let silent = run(true, &steps);
        assert_eq!(silent.unused_answers_said().map_err(|(name, _)| name), Err("unused-answer-noticed".to_owned()));
    }
}
