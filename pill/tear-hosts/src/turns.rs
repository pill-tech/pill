//! `turn-fencing`: the hub and one node run three threads' turns at a place
//! that runs one at once, against the real record, while the frames between
//! them arrive in any order and some arrive twice (a node that reconnects
//! says again what it last said).
//!
//! The hub asks for turns (`hub.turn_wanted`) and hands the ones the record
//! starts to the node. The node runs them, finishes them (`hub.turn_end`
//! naming the turn), crashes in them (`hub.turn_cut`), and begins turns by
//! itself (`hub.turn_begun`), which the record lets in over the place's room.
//! Frames in flight are delivered one at a time, in an order the test picks,
//! and the last one the node sent may be delivered again. None is ever lost:
//! the test stops making node frames while [`WIRE_MOST`] wait, and the hub's
//! `run` frames, one per turn the record starts, always go on the line.
//!
//! What the record promises (`pill/crates/record/src/reduce/run.rs`):
//!
//! - an end or a cut for a turn that is not the thread's turn now changes
//!   nothing: a late report never ends a newer turn (`turn-end-fenced`);
//! - a turn its node began, asked again while it runs, starts nothing new
//!   (`turn-begun-once`);
//! - only a turn its node began is let in over room, and every running turn
//!   counts against the place, over-room ones too: a turn the queue admits
//!   never takes the place over its `at_once`, and an over-room start is
//!   always that thread's own `turn_begun` (`turn-room-kept`);
//! - a running thread has its turn (`turn-running-has-turn`).
//!
//! The hub sends what a node said as it does in `pill-hub`'s runner: a
//! `turn_begun` under the id `turn-begun:{thread}:{seq}` and a cut under
//! `turn-cut:{thread}:{seq}`, `seq` being the node's frame's, with the paired
//! node that runs the turn. A frame said again (the node reconnected) is
//! the same command under the same id: the record answers as it did the
//! first time (`replayed`) and the hub takes nothing new from that answer.
//!
//! Planted bug `turn-end-unfenced`: the hub forwards a node's end without
//! the turn it names, so the record ends whatever runs now. A late or
//! repeated end then ends a newer turn, and `turn-end-fenced` catches it.

use pill_proto::command::*;
use pill_proto::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use crate::world::{Names, Rec, MINUTE};

pub const BUG: &str = "turn-end-unfenced";
const HOST: &str = "record";
const THREADS: usize = 3;
/// The place's room: one turn at once.
const AT_ONCE: usize = 1;
/// The most frames in flight before the node makes no new ones (the hub's
/// `run` frames still go on the line: they are never dropped).
const WIRE_MOST: usize = 5;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TurnAct {
    /// The hub wants a turn for thread `t` (a message came for it).
    Want { t: usize },
    /// The node begins a turn of `t` by itself (its harness woke).
    Wake { t: usize },
    /// The node finishes the turn of `t` it runs.
    Finish { t: usize },
    /// The node crashes in the turn of `t` it runs.
    Crash { t: usize },
    /// Frame `i` of those in flight arrives.
    Deliver { i: usize },
    /// The last frame the node sent arrives again (it reconnected).
    Again,
    /// A minute passes and the hub sweeps.
    Pass,
}

/// A frame on the line between the hub and the node.
#[derive(Clone, Debug, PartialEq)]
enum Frame {
    /// Hub to node: run this turn.
    Run { t: usize, turn: TurnId },
    /// Node to hub: I began a turn of `t` (the node's frame `seq`).
    Begun { t: usize, seq: u64 },
    /// Node to hub: the turn ended.
    End { t: usize, turn: TurnId },
    /// Node to hub: the turn was cut short by a crash (the node's frame
    /// `seq`).
    Cut { t: usize, turn: TurnId, seq: u64 },
}

/// What the node runs for a thread.
#[derive(Clone, Debug, PartialEq)]
enum NodeRun {
    Idle,
    /// It began a turn by itself; the hub has not yet said which.
    Began,
    Runs(TurnId),
}

/// A thread as the record holds it, in the trial's names.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThreadView {
    pub state: String,
    pub turn: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TurnReply {
    /// The frame that arrived (`run`, `begun`, `end`, `cut`), if one did.
    pub frame: Option<String>,
    pub t: Option<usize>,
    /// The turn the frame names.
    pub named: Option<String>,
    /// The thread the frame is about, before and after the record took it.
    pub before: Option<ThreadView>,
    pub after: Option<ThreadView>,
    /// What the record answered, by kind (`started`, `queued`, `skipped`, …).
    pub output: Option<String>,
    /// The record answered as it did the first time: the same frame, under
    /// the same id, said again.
    #[serde(default)]
    pub replayed: bool,
    /// Turns the record started on this command, `[thread, turn, over_room]`.
    pub started: Vec<(String, String, bool)>,
    /// After the command: every running turn at the place, over-room ones
    /// included, and the threads waiting in its queue.
    pub running: usize,
    pub queued: usize,
    /// After the command, threads wait in the queue while only turns let in
    /// over room hold the place: room the over-room turns take is counted.
    pub behind_over_room: bool,
}

pub struct TurnApp {
    rec: Rec,
    threads: Vec<ThreadId>,
    place: PlaceId,
    /// The machine the node runs on, paired with the hub.
    paired: NodeId,
    /// The node's frames so far: each one's `seq`.
    seq: u64,
    node: Vec<NodeRun>,
    wire: Vec<Frame>,
    last_from_node: Option<Frame>,
    turns: Names<TurnId>,
    /// Each turn the record started, and whether it was let in over room.
    admitted: Vec<(TurnId, bool)>,
    bug: bool,
}

fn output_kind(output: &Output) -> String {
    kind_of(output)
}

/// An answer's or a refusal's kind, as it is said on the wire.
fn kind_of<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| match v {
            Value::String(s) => Some(s),
            Value::Object(o) => o.get("kind").or_else(|| o.get("why")).and_then(Value::as_str).map(str::to_owned),
            _ => None,
        })
        .unwrap_or_else(|| "?".to_owned())
}

impl TurnApp {
    fn label(&self, thread: &ThreadId) -> Option<usize> {
        self.threads.iter().position(|t| t == thread)
    }

    fn row(&self, t: usize) -> Option<Thread> {
        self.rec.thread(&self.threads[t])
    }

    fn view(&mut self, t: usize) -> Option<ThreadView> {
        let row = self.row(t)?;
        let turn = row.turn.as_ref().map(|turn| self.turns.name(turn));
        Some(ThreadView { state: row.state.as_str().to_owned(), turn })
    }

    /// Takes in what a command did: every turn the record started is noted
    /// with how it was let in, and handed to the node unless the node began
    /// it (`begun`: the thread whose own `turn_begun` this was).
    fn took(&mut self, events: &[Event], begun: Option<usize>) -> Vec<(String, String, bool)> {
        let mut started = Vec::new();
        for event in events.iter().filter(|e| e.kind == EventKind::TurnStarted) {
            let Some(t) = event.row.id.parse::<ThreadId>().ok().and_then(|id| self.label(&id)) else { continue };
            let Some(turn) = self.row(t).and_then(|row| row.turn) else { continue };
            let over_room = event.detail.get("over_room").and_then(Value::as_bool).unwrap_or(false);
            self.admitted.push((turn.clone(), over_room));
            started.push((format!("t{}", t + 1), self.turns.name(&turn), over_room));
            if begun == Some(t) && self.node[t] == NodeRun::Began {
                self.node[t] = NodeRun::Runs(turn);
            } else {
                self.wire.push(Frame::Run { t, turn });
            }
        }
        started
    }

    fn hub(&mut self, command: Command) -> Result<Applied, Rejected> {
        self.rec.hub(command)
    }

    fn deliver(&mut self, frame: Frame) -> Result<TurnReply, Failure> {
        let (name, t, turn) = match &frame {
            Frame::Run { t, turn } => ("run", *t, Some(turn.clone())),
            Frame::Begun { t, .. } => ("begun", *t, None),
            Frame::End { t, turn } => ("end", *t, Some(turn.clone())),
            Frame::Cut { t, turn, .. } => ("cut", *t, Some(turn.clone())),
        };
        let named = turn.as_ref().map(|turn| self.turns.name(turn));
        let before = self.view(t);
        let mut reply = TurnReply { frame: Some(name.to_owned()), t: Some(t), named, before, ..TurnReply::default() };
        let thread = self.threads[t].clone();
        let applied = match frame.clone() {
            Frame::Run { t, turn } => {
                // The node runs a turn it is handed when it runs none of
                // that thread's; else it keeps what it runs.
                if self.node[t] == NodeRun::Idle {
                    self.node[t] = NodeRun::Runs(turn);
                }
                reply.after = self.view(t);
                return Ok(reply);
            }
            Frame::Begun { seq, .. } => {
                let id = format!("turn-begun:{thread}:{seq}");
                self.rec.hub_as(id, Command::HubTurnBegun(TurnBegun { thread, person_waiting: false, node: Some(self.paired.clone()), sandbox_provider: None, sandbox_workspace: None, in_vm: false }))
            }
            Frame::End { turn, .. } => {
                // Each delivery a fresh id (`c{n}`), not the hub's `turn-ended:{thread}:{seq}`: a repeated end reaches
                // the record's turn fence (`running_turn`) instead of a replay, so `turn-end-unfenced` stays meaningful.
                let turn = if self.bug { None } else { Some(turn) };
                self.hub(Command::HubTurnEnd(TurnEnd { thread, turn, how: HowEnded::Completed, reason: None }))
            }
            Frame::Cut { turn, seq, .. } => {
                let id = format!("turn-cut:{thread}:{seq}");
                self.rec.hub_as(id, Command::HubTurnCut(TurnCut { thread, turn, reason: "the node crashed".into() }))
            }
        };
        match applied {
            // Answered as the first time: its events are that time's, taken
            // in then; the hub takes nothing new from them (`pill-hub`'s
            // runner reads where the thread stands instead).
            Ok(applied) if applied.replayed => {
                reply.output = Some(output_kind(&applied.output));
                reply.replayed = true;
            }
            Ok(applied) => {
                reply.output = Some(output_kind(&applied.output));
                let begun = matches!(frame, Frame::Begun { .. }).then_some(t);
                reply.started = self.took(&applied.events, begun);
            }
            Err(rejected) => reply.output = Some(format!("refused: {}", kind_of(&rejected))),
        }
        // A turn the node began and the record did not let in is stopped
        // by the hub: the node runs nothing of that thread.
        if matches!(frame, Frame::Begun { .. }) && self.node[t] == NodeRun::Began {
            self.node[t] = NodeRun::Idle;
        }
        reply.after = self.view(t);
        Ok(reply)
    }

    /// Performs one action, and says what the place holds after it.
    fn apply(&mut self, action: TurnAct) -> Result<TurnReply, Failure> {
        let mut reply = self.perform(action)?;
        reply.running = (0..THREADS).filter(|&t| self.row(t).is_some_and(|row| row.state == ThreadState::Running && row.place.as_ref() == Some(&self.place))).count();
        reply.queued = (0..THREADS).filter(|&t| self.row(t).is_some_and(|row| row.state == ThreadState::Queued)).count();
        reply.behind_over_room = reply.queued > 0 && reply.running >= AT_ONCE && self.admitted_in_room().is_empty();
        Ok(reply)
    }

    fn perform(&mut self, action: TurnAct) -> Result<TurnReply, Failure> {
        let mut reply = TurnReply::default();
        match action {
            TurnAct::Want { t } => {
                let thread = self.threads[t].clone();
                match self.hub(Command::HubTurnWanted(TurnWanted { thread, person_waiting: false, move_up_only_if_queued: false })) {
                    Ok(applied) => {
                        reply.output = Some(output_kind(&applied.output));
                        reply.started = self.took(&applied.events, None);
                    }
                    Err(rejected) => reply.output = Some(format!("refused: {}", kind_of(&rejected))),
                }
            }
            TurnAct::Wake { t } => {
                if self.node[t] == NodeRun::Idle {
                    self.node[t] = NodeRun::Began;
                    let seq = self.next_seq();
                    self.send_from_node(Frame::Begun { t, seq });
                }
            }
            TurnAct::Finish { t } | TurnAct::Crash { t } => {
                if let NodeRun::Runs(turn) = self.node[t].clone() {
                    self.node[t] = NodeRun::Idle;
                    let frame = if matches!(action, TurnAct::Finish { .. }) { Frame::End { t, turn } } else { Frame::Cut { t, turn, seq: self.next_seq() } };
                    self.send_from_node(frame);
                }
            }
            TurnAct::Deliver { i } => {
                if i < self.wire.len() {
                    let frame = self.wire.remove(i);
                    if !matches!(frame, Frame::Run { .. }) {
                        self.last_from_node = Some(frame.clone());
                    }
                    return self.deliver(frame);
                }
            }
            TurnAct::Again => {
                if let Some(frame) = self.last_from_node.clone() {
                    return self.deliver(frame);
                }
            }
            TurnAct::Pass => {
                self.rec.pass(MINUTE);
                let events = self.rec.tick().map_err(|e| Failure::assert("hub-tick", e))?;
                reply.started = self.took(&events, None);
            }
        }
        Ok(reply)
    }

    fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    fn send_from_node(&mut self, frame: Frame) {
        self.wire.push(frame);
    }

    /// Running threads whose turn the queue admitted (not let in over room).
    fn admitted_in_room(&self) -> Vec<usize> {
        (0..THREADS)
            .filter(|&t| {
                self.row(t).is_some_and(|row| {
                    row.state == ThreadState::Running
                        && row.place.as_ref() == Some(&self.place)
                        && row.turn.as_ref().is_some_and(|turn| !self.admitted.iter().any(|(started, over)| started == turn && *over))
                })
            })
            .collect()
    }
}

pub struct TurnHost;

impl Host for TurnHost {
    type App = TurnApp;
    type Action = TurnAct;
    type Reply = TurnReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<TurnApp, Failure> {
        let scene = || -> Result<TurnApp, String> {
            let mut rec = Rec::new()?;
            let (paired, place) = rec.local_node("The office machine", AT_ONCE as u32)?;
            rec.model("quick")?;
            let quick = rec.role("quick work", Some("quick"))?;
            let project = rec.project("Spring launch")?;
            rec.only_place(&project, &place)?;
            let hive = rec.hive(&project)?;
            let mut threads = Vec::new();
            for n in 1..=THREADS {
                threads.push(rec.thread_in(&project, &hive, &quick, &format!("Thread {n}"))?);
            }
            Ok(TurnApp {
                rec,
                threads,
                place,
                paired,
                seq: 0,
                node: vec![NodeRun::Idle; THREADS],
                wire: Vec::new(),
                last_from_node: None,
                turns: Names::new("turn"),
                admitted: Vec::new(),
                bug: ctx.bug.as_deref() == Some(BUG),
            })
        };
        scene().map_err(|e| Failure::assert("scene", e))
    }

    fn act(&self, app: &mut TurnApp, action: TurnAct, _ctx: &HostCtx) -> Result<TurnReply, Failure> {
        app.apply(action)
    }

    fn observe(&self, app: &TurnApp, _ctx: &HostCtx) -> Option<Value> {
        let threads: Vec<Value> = (0..THREADS)
            .map(|t| {
                let row = app.row(t);
                serde_json::json!({
                    "state": row.as_ref().map(|r| r.state.as_str()),
                    "turn": row.as_ref().and_then(|r| r.turn.as_ref()).map(|turn| app.turns.known(turn).unwrap_or_else(|| "unseen".to_owned())),
                    "node": match &app.node[t] {
                        NodeRun::Idle => "idle".to_owned(),
                        NodeRun::Began => "began".to_owned(),
                        NodeRun::Runs(turn) => app.turns.known(turn).unwrap_or_else(|| "unseen".to_owned()),
                    },
                })
            })
            .collect();
        let wire: Vec<String> = app
            .wire
            .iter()
            .map(|f| match f {
                Frame::Run { t, .. } => format!("run t{}", t + 1),
                Frame::Begun { t, .. } => format!("begun t{}", t + 1),
                Frame::End { t, .. } => format!("end t{}", t + 1),
                Frame::Cut { t, .. } => format!("cut t{}", t + 1),
            })
            .collect();
        Some(serde_json::json!({ "threads": threads, "wire": wire }))
    }
}

pub struct TurnTest;

/// What the last step reached, for the labels `check` collects: only the
/// record's answers tell it, so `reply` notes them.
#[derive(Clone, Debug, Default, Serialize)]
pub struct TurnState {
    reached: Vec<(usize, &'static str)>,
}

/// The races a run should reach, each at least once over a campaign. A
/// stale cut is only ever one said again (a node cuts a turn once), so
/// the record answers it as before; a repeated `turn_begun` is either one
/// said again (`begun-replayed`) or a new one while the thread runs.
const REACHED: [&str; 7] = ["stale-end-skipped", "stale-cut-skipped", "repeat-begun-skipped", "begun-replayed", "cut-replayed", "over-room-admit", "queued-behind-over-room"];

fn fail(name: &str, message: String) -> Result<(), Failure> {
    Err(Failure::assert(name, message))
}

impl Test for TurnTest {
    type State = TurnState;
    type Action = TurnAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "turn-fencing".to_owned(),
            description: Some(
                "Hub and node run three threads' turns at a one-at-once place while frames arrive reordered and repeated: late ends never end newer turns, room is kept"
                    .to_owned(),
            ),
            max_steps: Some(20),
            bug: Some(BUG.to_owned()),
            services: None,
            hosts: vec![HOST.to_owned()],
            concurrency: None,
            allow_pending: None,
            processes: None,
            cover: Some(REACHED.iter().map(|label| CoverRequirement { label: (*label).to_owned(), min_percent: 0.0 }).collect()),
        }
    }

    fn hosts(&self) -> Hosts {
        Hosts::new().host(HOST, TurnHost)
    }

    fn state(&self) -> TurnState {
        TurnState::default()
    }

    fn choices(&self, w: &World<'_, TurnState>) -> Vec<Choice<TurnAct>> {
        let app = w.app::<TurnApp>(HOST);
        let mut choices = Vec::new();
        let room = app.wire.len() < WIRE_MOST;
        // The node's last end or cut, once delivered, is the stale frame a
        // reconnect says again: the thread it ended is wanted again soon,
        // and once that thread runs a newer turn, the frame is said again
        // often, so a late end meets a newer turn.
        let (last_t, last_turn) = match &app.last_from_node {
            Some(Frame::End { t, turn } | Frame::Cut { t, turn, .. }) => (Some(*t), Some(turn.clone())),
            _ => (None, None),
        };
        let newer = last_t.zip(last_turn.as_ref()).is_some_and(|(t, turn)| app.row(t).is_some_and(|row| row.turn.as_ref().is_some_and(|now| now != turn)));
        for (t, run) in app.node.iter().enumerate() {
            choices.push(Choice::exact(TurnAct::Want { t }).weight(if last_t == Some(t) && !newer { 4 } else { 2 }));
            if !room {
                continue;
            }
            match run {
                NodeRun::Idle => choices.push(Choice::exact(TurnAct::Wake { t })),
                NodeRun::Runs(_) => {
                    choices.push(Choice::exact(TurnAct::Finish { t }).weight(2));
                    choices.push(Choice::exact(TurnAct::Crash { t }));
                }
                NodeRun::Began => {}
            }
        }
        for i in 0..app.wire.len() {
            choices.push(Choice::exact(TurnAct::Deliver { i }).weight(3));
        }
        if app.last_from_node.is_some() {
            choices.push(Choice::exact(TurnAct::Again).weight(if newer { 8 } else { 3 }));
        }
        choices.push(Choice::exact(TurnAct::Pass));
        choices
    }

    fn act(&self, w: &mut World<'_, TurnState>, action: TurnAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, TurnState>, _sent: &Sent, reply: Value) -> Result<(), Failure> {
        let r: TurnReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        w.state.reached.retain(|(at, _)| *at == step);
        for (of, turn, over_room) in &r.started {
            if *over_room {
                // Only a thread's own turn_begun is let in over room.
                let own = r.frame.as_deref() == Some("begun") && r.t.map(|t| format!("t{}", t + 1)).as_deref() == Some(of.as_str());
                if !own {
                    return fail("turn-room-kept", format!("{of}'s {turn} was let in over room, not on its own turn_begun (frame {:?} for {:?})", r.frame, r.t.map(|t| t + 1)));
                }
                w.state.reached.push((w.step, "over-room-admit"));
            } else if r.running > AT_ONCE {
                // Over-room turns take room too: one the queue admits never
                // takes the place past its at_once.
                return fail("turn-room-kept", format!("{of}'s {turn} was admitted in room, leaving {} running at a place of {AT_ONCE}", r.running));
            }
        }
        if r.behind_over_room {
            w.state.reached.push((w.step, "queued-behind-over-room"));
        }
        if r.replayed {
            match r.frame.as_deref() {
                Some("begun") => w.state.reached.push((w.step, "begun-replayed")),
                Some("cut") => w.state.reached.push((w.step, "cut-replayed")),
                _ => {}
            }
        }
        let (Some(frame), Some(t), Some(before), Some(after)) = (r.frame.as_deref(), r.t, r.before.as_ref(), r.after.as_ref()) else {
            return Ok(());
        };
        let thread = format!("t{}", t + 1);
        match frame {
            "end" | "cut" => {
                let newer = before.state == "running" && before.turn.is_some() && before.turn != r.named;
                if newer && after == before {
                    w.state.reached.push((w.step, if frame == "end" { "stale-end-skipped" } else { "stale-cut-skipped" }));
                }
                if newer && after != before {
                    return fail(
                        "turn-end-fenced",
                        format!("a {frame} naming {:?} changed {thread}'s newer turn: {before:?} became {after:?}", r.named),
                    );
                }
            }
            "begun" if before.state == "running" => {
                if r.started.iter().any(|(of, _, _)| *of == thread) || after.turn != before.turn {
                    return fail("turn-begun-once", format!("a repeated turn_begun for running {thread} started anew: {before:?} became {after:?} ({:?})", r.started));
                }
                w.state.reached.push((w.step, "repeat-begun-skipped"));
            }
            _ => {}
        }
        Ok(())
    }

    fn check(&self, w: &World<'_, TurnState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            w.collect(*label);
        }
        let app = w.app::<TurnApp>(HOST);
        let in_room = app.admitted_in_room();
        if in_room.len() > AT_ONCE {
            let names: Vec<String> = in_room.iter().map(|t| format!("t{}", t + 1)).collect();
            return fail("turn-room-kept", format!("{} turns the queue admitted run at a place of {AT_ONCE}: {names:?}", in_room.len()));
        }
        for t in 0..THREADS {
            if let Some(row) = app.row(t) {
                if row.state == ThreadState::Running && row.turn.is_none() {
                    return fail("turn-running-has-turn", format!("t{} runs with no turn", t + 1));
                }
            }
        }
        Ok(())
    }
}
