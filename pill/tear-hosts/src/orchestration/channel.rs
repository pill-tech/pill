//! `channel-outbox`: what the assistant sends on its line and what the line
//! hears, against the real record (`reduce/channel.rs`: `channel_send`,
//! `delivered`, `received`, `deliver`, `steers_now`), with the hub as it is
//! (`pill-hub` `tools::command_id`, `channels.rs`, and `way_in.rs`:
//! `beside`, `said_how_it_went`, `sent_before`).
//!
//! **Outbox.** The assistant's tool call `k` sends a message: `channel.send`
//! under the call's own id (`tool:{thread}:{call}`; a retry says the same
//! id). The record takes it; the hub then sends it to the provider and, in
//! the same request, marks it delivered (`hub.channel_delivered` under
//! `channel-delivered:{send}`). The hub may crash between the provider's
//! send and that mark ([`CrashInjector`]): nothing re-marks it, so the send
//! stays unmarked for good. A retry is replayed by the record and answered
//! by the hub from what the record says became of it (`sent_before`): the
//! first answer when it was marked, else "not known", and never sent again.
//! [`ObligationLedger`] holds each send to resolving once (marked, or left
//! unmarked by a crash), and the host to: the provider sends each call at
//! most once however often it is retried (`outbox-send-once`), each send is
//! said delivered at most once (`outbox-mark-once`), and a crash between
//! send and mark leaves it unmarked while a clean one is always marked
//! (`outbox-crash-leaves-unmarked`).
//!
//! **Inbound.** The member's messages reach his assistant (the provider may
//! deliver one again, under the hub's `channel:{line}:{provider id}`), while
//! the hub starts and ends its turns. A message said again never makes a
//! second message (`inbound-dedup`); one that comes while a turn runs is
//! steered into that turn, the running one and no other, and one that comes
//! after a turn ended waits for the next (`inbound-right-turn`); and none
//! is ever lost: each was steered, is waiting, or was taken by a turn
//! (`inbound-never-lost`). A month may pass and the hub prune what the
//! record keeps (`Retention::default`); retries and redeliveries come within
//! the record's 30-day id window (`COMMANDS_KEPT`), as they do in the hub.
//! Not driven: a steer folded back at a turn's end (`hub.steer_folded`,
//! `hub.steer_queued_channels`).
//!
//! Planted bug `resend-on-replay`: told a retry the record has no mark for,
//! the hub sends it again (and marks it), so a call the provider already
//! sent goes out twice. `outbox-send-once` catches it.

use std::collections::{BTreeMap, BTreeSet};

use pill_proto::command::*;
use pill_proto::*;
use pill_record::{RecordStore, Retention};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tear_host::{Choice, CoverRequirement, Failure, Host, HostCtx, Hosts, Sent, Test, TestInfo, World};

use super::{apply_as, breaks, command, of_kind, scene, scrub, Broken};
use crate::sim::{CrashInjector, ObligationLedger, Resolution, Violation};
use crate::world::{Rec, MINUTE, START};

pub const BUG: &str = "resend-on-replay";
const HOST: &str = "record";
const LINE: &str = "iMessage";
const SENDBLUE: &str = "dev.pill.sendblue";
const MEMBER_PHONE: &str = "+1 555 0100";
const SENDS: usize = 3;
const MESSAGES: usize = 4;
/// Where the hub may crash: the provider sent it, the record is not told.
const BEFORE_MARK: &str = "send:before-mark";
const DAY: Millis = 24 * 60 * MINUTE;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ChanAct {
    /// The assistant's tool call `k` sends a message (again: a retry);
    /// with `crash`, the hub crashes after the provider sent it and before
    /// it is marked delivered.
    Send {
        k: usize,
        #[serde(default)]
        crash: bool,
    },
    /// The provider delivers the member's message `m` (again: a
    /// redelivery).
    Inbound { m: usize },
    /// A turn of the assistant starts and takes the head of its queue.
    Begin,
    /// The assistant's running turn ends.
    End,
    /// A month passes and the hub prunes what the record keeps.
    Age,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ChanReply {
    pub ok: bool,
    pub broken: Broken,
    pub reached: Vec<String>,
}

pub struct ChanApp {
    rec: Rec,
    assistant: ThreadId,
    /// Sends the record took (`channel.sent`), by tool call.
    sent: BTreeSet<usize>,
    /// What the provider sent, by tool call: kept by the provider.
    went_out: BTreeMap<usize, usize>,
    /// `channel.delivered` events said, by send.
    marks: BTreeMap<usize, usize>,
    /// Sends a crash left unmarked between the provider and the record.
    unmarked: BTreeSet<usize>,
    crashes: CrashInjector,
    ledger: ObligationLedger<String>,
    /// The member's messages the record took, by provider id.
    received: BTreeSet<usize>,
    /// Messages steered into a turn, and the turn's name.
    steered: BTreeMap<usize, String>,
    /// Messages a turn took from the queue, and the turn's name.
    taken: BTreeMap<usize, String>,
    /// The turns seen, in order, so a turn is named `turn1`, `turn2`, …
    turns: Vec<TurnId>,
    /// The record's commands were pruned since the message came.
    aged: BTreeSet<usize>,
    /// Sends made before the record's commands were pruned.
    aged_sends: BTreeSet<usize>,
    bug: bool,
}

fn text_of(m: usize) -> String {
    format!("msg-m{m} please")
}

fn token(m: usize) -> String {
    format!("msg-m{m} ")
}

impl ChanApp {
    fn thread(&self) -> Option<Thread> {
        self.rec.thread(&self.assistant)
    }

    fn turn_name(&mut self, turn: &TurnId) -> String {
        let at = match self.turns.iter().position(|t| t == turn) {
            Some(at) => at,
            None => {
                self.turns.push(turn.clone());
                self.turns.len() - 1
            }
        };
        format!("turn{}", at + 1)
    }

    fn known_turn(&self, turn: &TurnId) -> Option<String> {
        self.turns.iter().position(|t| t == turn).map(|at| format!("turn{}", at + 1))
    }

    /// The running turn, if the assistant runs one.
    fn running(&self) -> Option<TurnId> {
        self.thread().filter(|t| t.state == ThreadState::Running).and_then(|t| t.turn)
    }

    /// The tool call's own id, as `tools::command_id` makes it.
    fn call_id(&self, k: usize) -> String {
        format!("tool:{}:call{k}", self.assistant)
    }

    /// The provider sends call `k`'s message.
    fn goes_out(&mut self, k: usize, broken: &mut Broken) {
        let went = self.went_out.entry(k).or_insert(0);
        *went += 1;
        if *went > 1 {
            breaks(broken, "outbox-send-once", format!("tool call {k} went out to the provider {went} times"));
        }
    }

    /// `said_how_it_went`: the hub marks call `k` delivered, under
    /// `channel-delivered:{send}`.
    fn mark(&mut self, k: usize, broken: &mut Broken) -> Result<(), Failure> {
        let send = self.call_id(k);
        let mark = scene(command("hub.channel_delivered", json!({ "channel": LINE, "thread": self.assistant, "send": send, "sent": 1, "ids": [format!("pv-{k}")] })))?;
        match apply_as(&mut self.rec, format!("channel-delivered:{send}"), Actor::Hub, mark) {
            Ok(applied) if applied.replayed => {}
            Ok(applied) => {
                let said = of_kind(&applied.events, EventKind::ChannelDelivered).count();
                if said > 0 {
                    let marks = self.marks.entry(k).or_insert(0);
                    *marks += said;
                    if *marks > 1 {
                        breaks(broken, "outbox-mark-once", format!("send {k} was said delivered {marks} times"));
                    } else if let Err(v) = self.ledger.resolve(format!("s{k}"), Resolution::Completed) {
                        breaks(broken, v.assertion(), v.to_string());
                    }
                }
            }
            Err(rejected) => breaks(broken, "outbox-marked", format!("the hub's mark of send {k} was refused: {rejected}")),
        }
        Ok(())
    }

    /// `sent_before`: whether the record says the send `k` was delivered,
    /// read from its events since the send's own revision.
    fn said_delivered(&self, k: usize, revision: Revision) -> Result<bool, Failure> {
        let send = self.call_id(k);
        let since = Revision(revision.0.saturating_sub(1));
        let events = self.rec.store.events_since(since).map_err(|e| Failure::assert("record-read", scrub(&e.to_string())))?;
        Ok(events.iter().any(|e| e.kind == EventKind::ChannelDelivered && e.detail["send"] == json!(send)))
    }

    fn apply(&mut self, action: ChanAct) -> Result<ChanReply, Failure> {
        let mut broken = None;
        let mut reached = Vec::new();
        let ok = match action {
            ChanAct::Send { k, crash } => {
                let send = scene(command("channel.send", json!({ "channel": LINE, "to": "member", "messages": [format!("Reply {k}")] })))?;
                let again = self.sent.contains(&k);
                let id = self.call_id(k);
                match apply_as(&mut self.rec, id, Rec::agent(&self.assistant), send) {
                    Ok(applied) if !applied.replayed => {
                        if of_kind(&applied.events, EventKind::ChannelSent).count() == 0 {
                            false
                        } else if again {
                            breaks(&mut broken, "outbox-send-once", format!("tool call {k}, retried, was taken as a new send"));
                            true
                        } else {
                            // `beside`: a send the record took goes out now,
                            // once, and is marked in the same request.
                            self.sent.insert(k);
                            if let Err(v) = self.ledger.open(format!("s{k}"), "outbox") {
                                breaks(&mut broken, v.assertion(), v.to_string());
                            }
                            self.goes_out(k, &mut broken);
                            if crash {
                                self.crashes.arm(BEFORE_MARK);
                            }
                            if self.crashes.check(BEFORE_MARK) {
                                // Nothing re-marks it: unmarked for good.
                                self.unmarked.insert(k);
                                if let Err(v) = self.ledger.resolve(format!("s{k}"), Resolution::Voided) {
                                    breaks(&mut broken, v.assertion(), v.to_string());
                                }
                                reached.push("crash-left-unmarked".to_owned());
                            } else {
                                self.mark(k, &mut broken)?;
                            }
                            true
                        }
                    }
                    Ok(applied) => {
                        // `sent_before`: a retry is answered from the record.
                        // Only a call the record took (`channel.sent`) went
                        // out at all: one it took without a send has nothing
                        // to be marked, so no mark is no miss.
                        let delivered = self.said_delivered(k, applied.revision)?;
                        if self.sent.contains(&k) && self.unmarked.contains(&k) == delivered {
                            let how = if delivered { "a crash left it unmarked, yet the record says it was delivered" } else { "it went out cleanly, yet the record has no mark" };
                            breaks(&mut broken, "outbox-crash-leaves-unmarked", format!("tool call {k}, retried: {how}"));
                        }
                        if delivered {
                            reached.push("send-retry-replayed".to_owned());
                        } else if self.bug {
                            // The planted bug: not known, so sent again.
                            self.goes_out(k, &mut broken);
                            self.mark(k, &mut broken)?;
                        } else if self.unmarked.contains(&k) {
                            // Only a send a crash left unmarked is the retry
                            // after a crash: one never taken is not.
                            reached.push("retry-after-crash-refused".to_owned());
                        }
                        delivered
                    }
                    Err(_) => false,
                }
            }
            ChanAct::Inbound { m } => {
                let again = self.received.contains(&m);
                let before = self.running();
                let mut came = ChannelReceived::text(LINE, ChannelAddress { kind: "phone".into(), address: MEMBER_PHONE.into() }, text_of(m), START + m as Millis);
                came.id = Some(format!("pm{m}"));
                match apply_as(&mut self.rec, format!("channel:{LINE}:pm{m}"), Actor::Hub, Command::HubChannelReceived(came)) {
                    Ok(applied) => {
                        let fresh = !applied.replayed && of_kind(&applied.events, EventKind::ChannelReceived).count() > 0;
                        if again {
                            if fresh {
                                let late = if self.aged.contains(&m) { ", after the record pruned its id" } else { "" };
                                breaks(&mut broken, "inbound-dedup", format!("the provider's redelivery of m{m} made a second message{late}"));
                            } else {
                                reached.push(if self.aged.contains(&m) { "late-redelivery-deduped" } else { "redelivery-deduped" }.to_owned());
                            }
                        } else if fresh {
                            self.received.insert(m);
                            let steers: Vec<&Event> = of_kind(&applied.events, EventKind::ThreadSteered).collect();
                            match (steers.first(), &before) {
                                (Some(steer), Some(running)) => {
                                    let turn: Option<TurnId> = serde_json::from_value(steer.detail["turn"].clone()).ok();
                                    if turn.as_ref() != Some(running) {
                                        breaks(&mut broken, "inbound-right-turn", format!("m{m} was steered into another turn than the running one"));
                                    } else {
                                        let name = self.turn_name(running);
                                        self.steered.insert(m, name);
                                        reached.push("steered-into-running".to_owned());
                                    }
                                }
                                (Some(_), None) => {
                                    breaks(&mut broken, "inbound-right-turn", format!("m{m} was steered into a turn while none ran"));
                                }
                                (None, running) => {
                                    reached.push(if running.is_some() { "queued-behind-running" } else { "queued-while-idle" }.to_owned());
                                }
                            }
                        }
                        true
                    }
                    Err(rejected) => {
                        breaks(&mut broken, "inbound-taken", format!("the hub's delivery of m{m} was refused: {rejected}"));
                        false
                    }
                }
            }
            ChanAct::Begin => {
                if self.running().is_some() {
                    false
                } else {
                    let wanted = Command::HubTurnWanted(TurnWanted { thread: self.assistant.clone(), person_waiting: true, move_up_only_if_queued: false });
                    let _ = self.rec.hub(wanted);
                    match self.running() {
                        Some(turn) => {
                            let name = self.turn_name(&turn);
                            if let Some(head) = self.thread().and_then(|t| t.queued.first().cloned()) {
                                let start = Command::HubTurnStarted(TurnStart {
                                    thread: self.assistant.clone(),
                                    turn: turn.clone(),
                                    node: None,
                                    harness: None,
                                    model: None,
                                    after: None,
                                    place: None,
                                    message: Some(head.id.clone()),
                                    sandbox_provider: None,
                                    sandbox_workspace: None,
                                    in_vm: false,
                                });
                                if self.rec.hub(start).is_ok() {
                                    for m in 0..MESSAGES {
                                        if self.received.contains(&m) && head.text.contains(&token(m)) {
                                            self.taken.entry(m).or_insert_with(|| name.clone());
                                        }
                                    }
                                    reached.push("turn-took-queued".to_owned());
                                }
                            }
                            true
                        }
                        None => false,
                    }
                }
            }
            ChanAct::End => match self.running() {
                Some(turn) => {
                    let end = scene(command("hub.turn_ended", json!({ "thread": self.assistant, "turn": turn })))?;
                    self.rec.hub(end).is_ok()
                }
                None => false,
            },
            ChanAct::Age => {
                self.rec.pass(31 * DAY);
                self.rec.store.prune(&Retention::default(), self.rec.now).map_err(|e| Failure::assert("hub-prune", scrub(&e.to_string())))?;
                self.aged.extend(self.received.iter().copied());
                self.aged_sends.extend(self.sent.iter().copied());
                true
            }
        };
        // None of the member's messages is ever lost: steered into a turn,
        // taken by one, or still waiting in the queue.
        let queue: Vec<String> = self.thread().map(|t| t.queued.into_iter().map(|q| q.text).collect()).unwrap_or_default();
        for m in &self.received {
            if self.steered.contains_key(m) || self.taken.contains_key(m) {
                continue;
            }
            if !queue.iter().any(|text| text.contains(&token(*m))) {
                breaks(&mut broken, "inbound-never-lost", format!("m{m} was received, yet never steered into a turn nor taken by one, and is not in the queue"));
            }
        }
        reached.sort();
        reached.dedup();
        Ok(ChanReply { ok, broken, reached })
    }
}

impl ChanApp {
    /// The scene: the built-in iMessage line, the member's assistant on it.
    fn new(bug: bool) -> Result<ChanApp, String> {
        let mut rec = Rec::new()?;
        // The built-in iMessage line, as the hub installs it and the
        // record's own tests set it up (`tests/channels.rs`).
        let plugin = PluginInstall {
            id: SENDBLUE.into(),
            name: LINE.into(),
            version: "1.0.0".into(),
            kind: "channel".into(),
            manifest_hash: format!("sha256:{}", SENDBLUE.len()),
            source: PluginSource::BuiltIn,
            package: format!("/hub/plugins/{SENDBLUE}"),
            permissions: PluginPermissions { network: vec!["api.imessage.example".into()], public_webhook: true, files: Vec::new() },
            offers: PluginOffers { audience: Audience::Contacts, addresses: vec!["phone".into(), "email".into()], voices: false, ..PluginOffers::default() },
        };
        rec.hub(Command::HubPluginBuiltIn(plugin)).map_err(|r| format!("`hub.plugin_built_in` was refused: {r}"))?;
        let mut line = ChannelAdd { name: LINE.into(), plugin: Some(SENDBLUE.into()), ..ChannelAdd::default() };
        line.assistant = true;
        line.member_address = Some(ChannelAddress { kind: "phone".into(), address: MEMBER_PHONE.into() });
        line.secrets = vec![
            SecretName { name: "api_key_id".into(), secret_ref: "sendblue/key-id".into(), value: None },
            SecretName { name: "api_secret".into(), secret_ref: "sendblue/secret".into(), value: None },
        ];
        rec.ok(rec.member(), Command::ChannelAdd(line))?;
        let assistant = rec
            .store
            .find::<Workspace>(WORKSPACE_KEY)
            .map_err(|e| format!("the workspace: {e}"))?
            .and_then(|w| w.assistant_thread)
            .ok_or_else(|| "an assistant line gives the workspace its assistant thread".to_owned())?;
        Ok(ChanApp {
            rec,
            assistant,
            sent: BTreeSet::new(),
            went_out: BTreeMap::new(),
            marks: BTreeMap::new(),
            unmarked: BTreeSet::new(),
            crashes: CrashInjector::new(),
            ledger: ObligationLedger::new(),
            received: BTreeSet::new(),
            steered: BTreeMap::new(),
            taken: BTreeMap::new(),
            turns: Vec::new(),
            aged: BTreeSet::new(),
            aged_sends: BTreeSet::new(),
            bug,
        })
    }
}

pub struct ChanHost;

impl Host for ChanHost {
    type App = ChanApp;
    type Action = ChanAct;
    type Reply = ChanReply;
    type Snap = Value;

    fn open(&self, ctx: &HostCtx) -> Result<ChanApp, Failure> {
        ChanApp::new(ctx.bug.as_deref() == Some(BUG)).map_err(|e| Failure::assert("scene", scrub(&e)))
    }

    fn act(&self, app: &mut ChanApp, action: ChanAct, _ctx: &HostCtx) -> Result<ChanReply, Failure> {
        app.apply(action)
    }

    fn observe(&self, app: &ChanApp, _ctx: &HostCtx) -> Option<Value> {
        let thread = app.thread();
        let running = app.running().and_then(|t| app.known_turn(&t));
        let queue: Vec<String> = thread.map(|t| t.queued.into_iter().map(|q| q.text).collect()).unwrap_or_default();
        Some(json!({
            "now_ms": app.rec.now - START,
            "running": running,
            "queue": queue,
            "sent": app.sent,
            "went_out": app.went_out.iter().map(|(k, n)| json!([k, n])).collect::<Vec<_>>(),
            "marks": app.marks.iter().map(|(k, n)| json!([k, n])).collect::<Vec<_>>(),
            "unmarked": app.unmarked,
            "ledger": app.ledger,
            "crashes": app.crashes,
            "received": app.received,
            "steered": app.steered.iter().map(|(m, t)| json!([m, t])).collect::<Vec<_>>(),
            "taken": app.taken.iter().map(|(m, t)| json!([m, t])).collect::<Vec<_>>(),
            "aged": app.aged,
        }))
    }
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ChanState {
    reached: Vec<(usize, String)>,
}

/// The paths a campaign should reach, each with its `cover:` floor (the
/// share of trials, in percent; 0: at least one), sized by
/// `tear-cover-calibrate.mjs` over seeds 1..12 and held on 13..24.
const REACHED: [(&str, f64); 7] = [
    ("send-retry-replayed", 77.0),
    ("crash-left-unmarked", 43.0),
    ("retry-after-crash-refused", 32.0),
    ("redelivery-deduped", 77.0),
    ("steered-into-running", 49.0),
    ("queued-while-idle", 77.0),
    ("turn-took-queued", 64.0),
];

pub struct ChanTest;

impl Test for ChanTest {
    type State = ChanState;
    type Action = ChanAct;

    fn info(&self) -> TestInfo {
        TestInfo {
            id: "channel-outbox".to_owned(),
            description: Some("The assistant's sends go out once and are marked once, retried or not; a crash between send and mark leaves them unmarked and a retry never resends; the member's messages, said again, steered or queued as turns start and end, are never doubled, misplaced or lost".to_owned()),
            max_steps: Some(20),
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
        Hosts::new().host(HOST, ChanHost)
    }

    fn state(&self) -> ChanState {
        ChanState::default()
    }

    fn choices(&self, w: &World<'_, ChanState>) -> Vec<Choice<ChanAct>> {
        let app = w.app::<ChanApp>(HOST);
        let mut choices = Vec::new();
        for k in 0..SENDS {
            // A tool call is retried within its turn, never a month on
            // (`COMMANDS_KEPT`: the record forgets its id after 30 days).
            if !app.aged_sends.contains(&k) {
                choices.push(Choice::exact(ChanAct::Send { k, crash: false }).weight(3));
                choices.push(Choice::exact(ChanAct::Send { k, crash: true }));
            }
        }
        for m in 0..MESSAGES {
            // A provider redelivers within hours, never a month on
            // (`COMMANDS_KEPT`: the record forgets its id after 30 days).
            if !app.aged.contains(&m) {
                choices.push(Choice::exact(ChanAct::Inbound { m }).weight(2));
            }
        }
        choices.push(Choice::exact(ChanAct::Begin).weight(3));
        choices.push(Choice::exact(ChanAct::End).weight(3));
        choices.push(Choice::exact(ChanAct::Age));
        choices
    }

    fn act(&self, w: &mut World<'_, ChanState>, action: ChanAct) -> Result<(), Failure> {
        w.send(HOST, action);
        Ok(())
    }

    fn reply(&self, w: &mut World<'_, ChanState>, _sent: &Sent, reply: Value) -> Result<(), Failure> {
        let r: ChanReply = serde_json::from_value(reply).map_err(|e| Failure::assert("decode", format!("the reply: {e}")))?;
        let step = w.step;
        w.state.reached.retain(|(at, _)| *at == step);
        w.state.reached.extend(r.reached.into_iter().map(|label| (step, label)));
        match r.broken {
            Some((name, message)) => Err(Failure::assert(name.as_str(), message)),
            None => Ok(()),
        }
    }

    fn check(&self, w: &World<'_, ChanState>) -> Result<(), Failure> {
        for (_, label) in w.state.reached.iter().filter(|(step, _)| *step == w.step) {
            if let Some((label, _)) = REACHED.iter().find(|(known, _)| *known == label.as_str()) {
                w.collect(*label);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The record facts `channel-outbox` relies on: a tool call said again
    /// under its own id is answered as the first time (no second send), and
    /// the hub's mark said again under `channel-delivered:{send}` is too.
    #[test]
    fn a_retried_send_and_its_mark_are_replayed() {
        let app = ChanApp::new(false).unwrap_or_else(|e| panic!("{e}"));
        let ChanApp { mut rec, assistant, .. } = app;
        let send = || command("channel.send", json!({ "channel": LINE, "to": "member", "messages": ["Reply 0"] })).unwrap();
        let first = apply_as(&mut rec, "tool:0".into(), Rec::agent(&assistant), send()).unwrap_or_else(|r| panic!("the send was refused: {r}"));
        assert_eq!(of_kind(&first.events, EventKind::ChannelSent).count(), 1);
        let again = apply_as(&mut rec, "tool:0".into(), Rec::agent(&assistant), send()).unwrap();
        assert!(again.replayed, "a retry under the call's own id is replayed");
        let mark = || command("hub.channel_delivered", json!({ "channel": LINE, "thread": assistant, "send": "tool:0", "sent": 1, "ids": ["pv-0"] })).unwrap();
        let marked = apply_as(&mut rec, "channel-delivered:tool:0".into(), Actor::Hub, mark()).unwrap_or_else(|r| panic!("the mark was refused: {r}"));
        let said: Vec<&Event> = of_kind(&marked.events, EventKind::ChannelDelivered).collect();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].detail["send"], json!("tool:0"), "`sent_before` finds a send's mark by its id");
        assert!(apply_as(&mut rec, "channel-delivered:tool:0".into(), Actor::Hub, mark()).unwrap().replayed);
    }
}
