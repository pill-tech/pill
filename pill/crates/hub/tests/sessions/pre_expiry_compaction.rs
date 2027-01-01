//! Pre-expiry idle compaction (`workspace.set_idle_compact`), through the
//! runner: with the workspace asking, an idle thread not settled is sent a
//! standalone compaction turn (`StartTurn::compact`, no turn of the
//! record's) shortly before its prompt cache would expire, its context
//! over the floor. Off by default; `waiting` only for threads waiting on
//! background work, `idle` for every idle one. Never a settled thread, one
//! under the floor, or one compacted already after its last turn; never
//! its `last_at` moved. A message that arrives meanwhile waits for the
//! compaction and runs on the compacted session; a settle stops it; a
//! refusal never wedges it, and one its node comes back without is no end of
//! any turn of the thread's.
//!
//! And the opt-in 1-hour prompt cache (`prompt_cache_ttl`, a role's or a
//! thread's own): Claude Code's turns carry `promptCacheTtl`, and a thread
//! on it is compacted ahead of its hour, never at five minutes.
//!
//! A debug hub's tests shorten the cache lifetimes and the lead
//! (`PILL_HUB_COLD_BOUNDARY_MS`, `PILL_HUB_LONG_CACHE_TTL_MS`,
//! `PILL_HUB_PRE_EXPIRY_LEAD_MS`).
//!
//! Run with `cargo test -p pill-hub --test sessions pre_expiry_compaction::`.

use crate::common;

use std::time::{Duration, Instant};

use common::*;
use pill_proto::transcript::{EntryBody, Progress};
use pill_proto::wire::{Applied, ContextFrame, EntryFrame, HubFrame, LiveState, NodeFrame, StartTurn, StateFrame, ThreadOrder, TurnMark, TurnOutcome, HUB_COMPACT_FEATURE};
use pill_proto::ThreadId;
use serde_json::{json, Value};

const QUICK: Duration = Duration::from_secs(30);
/// The five-minute cache these hubs run with.
const COLD_MS: u64 = 2_000;
/// The one-hour cache these hubs run with.
const LONG_MS: u64 = 6_000;
/// How long before expiry they compact.
const LEAD_MS: u64 = 600;
const MODEL: &str = "test-model-x";
const FEATURES: &[&str] = &["durable_steer", "system_message", HUB_COMPACT_FEATURE];

async fn turn_of(node: &mut StandIn, thread: &ThreadId) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until("a turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a turn in time")
}

async fn answer(node: &mut StandIn, id: &str, ok: bool) {
    let error = (!ok).then(|| "the harness is not on this node".to_owned());
    node.send(&NodeFrame::Applied(Applied { id: id.to_owned(), ok, error, stopped: false, rotated: false })).await;
}

async fn stop_of(node: &mut StandIn, thread: &ThreadId) -> ThreadOrder {
    tokio::time::timeout(
        QUICK,
        node.until("a stop", |frame| match frame {
            HubFrame::Interrupt(order) if &order.thread == thread => Some(order.clone()),
            _ => None,
        }),
    )
    .await
    .expect("a stop in time")
}

/// No turn of `thread` is handed within `within`.
async fn no_turn_of(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let end = tokio::time::Instant::now() + within;
    loop {
        let left = end.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            return;
        }
        match node.next(left).await {
            Ok(HubFrame::StartTurn(turn)) if &turn.thread == thread => panic!("a turn was handed: {:?} {}", turn.compact, turn.message.text),
            Ok(_) => {}
            Err(_) => return,
        }
    }
}

async fn begun(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64) {
    answer(node, &turn.id, true).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
}

async fn ended_at(node: &mut StandIn, thread: &ThreadId, seq: u64, outcome: TurnOutcome) {
    let mark = TurnMark::Ended { outcome, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, mark))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq)).await;
}

/// What Codex says of a compaction whose request the hub's gateway dropped.
const DROPPED: &str = "Error running remote compact task: unexpected status 502 Bad Gateway: the gateway did not answer: client error (SendRequest): error writing a body to connection: Broken pipe (os error 32), url: http://127.0.0.1:41234/v1/responses";
/// Longer than a compaction that failed so waits to be run again.
const PAST_AGAIN: Duration = Duration::from_millis(4_500);

/// The idle thread's compaction `compact`, begun at `seq` and failed with
/// `error`: the next piece's number.
async fn fails(w: &mut World, compact: &StartTurn, seq: u64, error: &str) -> u64 {
    let thread = w.thread.clone();
    assert!(compact.compact.is_some(), "a compaction: {}", compact.message.text);
    begun(&mut w.node, &thread, compact, seq).await;
    let mark = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(error.to_owned()), how: None, grant: None, prompt_persisted: false, turn_id: None };
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, seq + 1, mark))).await;
    w.node.until("the failed end, acknowledged", |frame| acked(frame, &thread, seq + 1)).await;
    seq + 2
}

/// A compaction's last pieces (from `seq`), sent as its node came back
/// without it, and the turn handed about then: whichever of the end's
/// acknowledgement and the turn comes first, neither is passed over.
async fn turn_of_past_a_late_end(node: &mut StandIn, thread: &ThreadId, seq: u64) -> StartTurn {
    node.send(&NodeFrame::Entry(piece(thread, seq, compaction(900_000, 40_000)))).await;
    let mark = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
    node.send(&NodeFrame::Entry(mark_piece(thread, seq + 1, mark))).await;
    let (mut held, mut turn) = (false, None);
    let both = node.until("the late end acknowledged, and a turn", |frame| {
        held |= acked(frame, thread, seq + 1).is_some();
        if let HubFrame::StartTurn(start) = frame {
            if &start.thread == thread {
                assert!(turn.is_none(), "one turn handed: {}", start.message.text);
                turn = Some(start.clone());
            }
        }
        if held { turn.clone() } else { None }
    });
    tokio::time::timeout(QUICK, both).await.expect("both in time")
}

fn piece(thread: &ThreadId, seq: u64, entry: EntryBody) -> EntryFrame {
    EntryFrame { thread: thread.clone(), seq, at: now_ms(), block: seq, open: false, entry: Some(entry), detail: None, turn: None, ask: None, retract: false }
}

fn compaction(before: u64, after: u64) -> EntryBody {
    EntryBody::Compaction { before, after, state: Progress::Done, summary: "The export is half done.".into(), trigger: Some("manual".into()) }
}

fn used(row: &Value) -> Option<u64> {
    row["context"]["used"].as_u64()
}

struct World {
    _scratch: Scratch,
    /// Its hub, a process of its own; none where it runs in this one.
    hub: Option<HubProcess>,
    address: String,
    client: Client,
    node: StandIn,
    node_id: String,
    node_key: String,
    thread: ThreadId,
}

/// A hub with short cache lifetimes, a stand-in node, and a project thread
/// in a Hive role on Claude Code whose fields are `role`; the workspace's
/// idle compaction set to `mode` (none: left off).
async fn world(name: &str, mode: Option<&str>, role: Value) -> World {
    world_with(name, mode, role, &[]).await
}

/// [`world`], its hub run with `env` too.
async fn world_with(name: &str, mode: Option<&str>, role: Value, env: &[(&str, &str)]) -> World {
    let scratch = Scratch::new(name);
    let (cold, long, lead) = (COLD_MS.to_string(), LONG_MS.to_string(), LEAD_MS.to_string());
    let mut all = vec![("PILL_HUB_COLD_BOUNDARY_MS", cold.as_str()), ("PILL_HUB_LONG_CACHE_TTL_MS", long.as_str()), ("PILL_HUB_PRE_EXPIRY_LEAD_MS", lead.as_str()), ("PILL_HUB_PROGRESS_MS", "20")];
    all.extend_from_slice(env);
    let hub = HubProcess::start(&scratch.dir, &all);
    let (client, paired, address) = (hub.client(), hub.pair("the laptop"), hub.address());
    world_on(scratch, Some(hub), client, address, paired, mode, role).await
}

/// The project, its thread and its stand-in node, on a hub already up.
async fn world_on(scratch: Scratch, hub: Option<HubProcess>, mut client: Client, address: String, (node_id, node_key): (String, String), mode: Option<&str>, role: Value) -> World {
    client.harness("claude-code");
    client.done("account.add", json!({ "name": "Plain", "kind": "key", "provider": "custom", "format": "chat", "address": "https://models.example/v1", "credential": "plain-key", "models": {} }));
    client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "claude-code", "name": MODEL }] }, "accounts": ["Plain"] }));
    let mut fields = json!({ "harness": "claude-code", "model": MODEL });
    for (key, value) in role.as_object().cloned().unwrap_or_default() {
        fields[key] = value;
    }
    let (project, _) = client.project_with("Exports", fields);
    if let Some(mode) = mode {
        client.done("workspace.set_idle_compact", json!({ "mode": mode }));
    }
    let node = match StandIn::hello_full(&address, &node_id, &node_key, None, false, FEATURES).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    };
    let thread: ThreadId = client.created("thread.create", json!({ "title": "The export", "project": project })).parse().unwrap();
    World { _scratch: scratch, hub, address, client, node, node_id, node_key, thread }
}

impl World {
    /// Its first turn, run to its end, its context at `context` tokens as
    /// the record holds it: the first turn's frame, the next piece's
    /// number, and when it ended.
    async fn ran(&mut self, context: u64) -> (StartTurn, u64, Instant) {
        let thread = self.thread.clone();
        self.client.done("thread.send", json!({ "thread": thread, "text": "Start the invoice export" }));
        let first = turn_of(&mut self.node, &thread).await;
        assert!(first.compact.is_none(), "a first turn is never a compaction");
        begun(&mut self.node, &thread, &first, 1).await;
        self.node.send(&NodeFrame::Context(ContextFrame { thread: thread.clone(), used: Some(context), limit: Some(1_000_000), at: now_ms() })).await;
        self.node.send(&NodeFrame::Entry(piece(&thread, 2, EntryBody::Text { text: "The export is half done.".into() }))).await;
        self.node.until("the reply, acknowledged", |frame| acked(frame, &thread, 2)).await;
        let client = &mut self.client;
        wait("its context, in the record", SOON, || (used(&client.thread(thread.as_str()).0) == Some(context)).then_some(()));
        ended_at(&mut self.node, &thread, 3, TurnOutcome::Completed).await;
        let at = Instant::now();
        self.client.at_rest(thread.as_str(), 2, SOON);
        (first, 4, at)
    }

    fn row(&mut self) -> Value {
        self.client.thread(self.thread.as_str()).0
    }

    fn send(&mut self, text: &str) {
        self.client.done("thread.send", json!({ "thread": self.thread, "text": text }));
    }

    /// The stand-in node back, saying `live` runs there: after its hub
    /// restarted (`restart`), or after only its own connection was lost.
    async fn back(&mut self, restart: bool, live: &[ThreadId]) {
        if restart {
            let hub = self.hub.as_mut().expect("a hub of its own to restart");
            hub.stop();
            hub.start_again();
            (self.client, self.address) = (hub.client(), hub.address());
        }
        let fresh = self.greeted(live).await;
        let gone = std::mem::replace(&mut self.node, fresh);
        if !restart {
            gone.close().await;
        }
    }

    async fn greeted(&self, live: &[ThreadId]) -> StandIn {
        match StandIn::hello_full(&self.address, &self.node_id, &self.node_key, Some(live), false, FEATURES).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed again: {why}"),
        }
    }

    /// Its node gone, as the hub knows, for `away`; `words` sent to the
    /// thread meanwhile; then back, with nothing of the thread's running.
    async fn away(mut self, words: Option<&str>, away: Duration) -> World {
        self.gone().await;
        if let Some(words) = words {
            self.client.done("thread.send", json!({ "thread": self.thread, "text": words }));
        }
        tokio::time::sleep(away).await;
        self.returns().await;
        self
    }

    /// Its node's link dropped, as the hub knows.
    async fn gone(&mut self) {
        self.node.hang_up().await;
        let client = &mut self.client;
        wait("the node, gone", SOON, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
    }

    /// Its node back, with nothing of the thread's running there.
    async fn returns(&mut self) {
        self.node = match StandIn::hello_full(&self.address, &self.node_id, &self.node_key, Some(&[]), false, FEATURES).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed again: {why}"),
        };
    }

    /// Its node's place takes one turn at a time, and another thread, in no
    /// project, has it: a turn wanted now waits in line for it. That thread.
    async fn room_taken(&mut self) -> ThreadId {
        let places = self.client.get("rows", json!({ "kind": "place" }));
        let of_node = |rows: &Vec<Value>| rows.iter().find(|row| row["row"]["node"] == self.node_id.as_str()).map(|row| row["row"]["id"].clone());
        let place = places.as_array().and_then(of_node).unwrap_or_else(|| panic!("no place for its node: {places}"));
        let holder: ThreadId = self.client.created("thread.create", json!({ "title": "Hold the room", "harness": "claude-code", "model": MODEL })).parse().unwrap();
        self.client.done("thread.send", json!({ "thread": holder, "text": "Hold the room" }));
        let turn = turn_of(&mut self.node, &holder).await;
        begun(&mut self.node, &holder, &turn, 1).await;
        self.client.done("place.update", json!({ "place": place, "at_once": 1 }));
        holder
    }

    /// `holder`'s turn ends, and the thread is handed the one it waited in
    /// line for ([`World::room_taken`]): about then, so neither is passed over.
    async fn room_freed(&mut self, holder: &ThreadId) -> StartTurn {
        let mark = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
        self.node.send(&NodeFrame::Entry(mark_piece(holder, 2, mark))).await;
        turn_of(&mut self.node, &self.thread).await
    }

    /// Parked no longer and waiting in line for room, its node having said
    /// nothing since it was told to end it: no model request with its token is
    /// served, now or in the moment its seat may take to follow its row.
    async fn closed_in_line(&mut self, what: &str) {
        let client = &mut self.client;
        let thread = self.thread.clone();
        wait(&format!("in line for room, {what}"), SOON, || (client.thread(thread.as_str()).0["state"] == "queued").then_some(()));
        let until = Instant::now() + Duration::from_secs(1);
        while Instant::now() < until {
            assert!(!self.served(), "{what}: served while it waits in line, no turn of it running");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert_eq!(self.row()["state"], "queued", "{what}: the premise, still in line");
    }

    /// What the hub holds of the thread beside its row.
    fn view(&mut self) -> Value {
        self.client.thread(self.thread.as_str()).1
    }

    /// A turn of the record's handed (`turn`), run to its end from `seq`:
    /// the next piece's number.
    async fn runs(&mut self, turn: &StartTurn, seq: u64) -> u64 {
        let thread = self.thread.clone();
        begun(&mut self.node, &thread, turn, seq).await;
        ended_at(&mut self.node, &thread, seq + 1, TurnOutcome::Completed).await;
        self.client.at_rest(thread.as_str(), seq, SOON);
        seq + 2
    }

    /// Its Claude Code requests as its node reads them: each written at
    /// `at`, `short` tokens for five minutes and `long` for an hour.
    async fn uses(&mut self, upto: u64, writes: &[(i64, u64, u64)]) {
        use pill_proto::usage::{ImportedUsage, Tokens};
        let events = writes
            .iter()
            .enumerate()
            .map(|(n, (at, short, long))| ImportedUsage {
                key: format!("msg:anthropic:{upto}-{n}"),
                at: *at,
                harness: "claude-code".into(),
                thread: Some(self.thread.to_string()),
                tokens: Tokens { input: 10, output: 5, cache_write_short: *short, cache_write_long: *long, ..Tokens::default() },
                ..ImportedUsage::default()
            })
            .collect();
        self.node.send(&NodeFrame::Usage(pill_proto::wire::UsageFrame { epoch: "e1".into(), upto, events, progress: vec![] })).await;
        self.node.until("the usage, held", |frame| matches!(frame, HubFrame::UsageAck(ack) if ack.upto >= upto).then_some(())).await;
    }

    /// Whether a model request with the thread's token is served now.
    fn served(&mut self) -> bool {
        self.client.get("thread", json!({ "thread": self.thread }))["token_good"].as_bool().expect("whether its token is good")
    }

    /// No model request with the thread's token is served any more, `once`.
    fn closed(&mut self, once: &str) {
        wait(&format!("its token, closed {once}"), SOON, || (!self.served()).then_some(()));
    }

    /// The thread asks its member something it waits on: it may start no
    /// new work until that is answered.
    fn asks(&mut self) {
        self.client.done(
            "ask.raise",
            json!({
                "thread": self.thread, "title": "Authorize the payment", "blocking": true,
                "context": "The export needs a paid plan, and the bank waits for the member to authorize the payment before it goes through.",
                "parts": [{ "id": "p1", "kind": "text", "question": "Is the payment authorized?" }]
            }),
        );
    }

    /// Its node says what the thread is doing there.
    async fn says(&mut self, state: LiveState, last_seq: u64) {
        self.node.send(&NodeFrame::State(StateFrame { thread: self.thread.clone(), state, at: now_ms(), last_seq, holds_work: false, holds_background: false })).await;
    }

    /// The thread's queued messages' words.
    fn queued(&mut self) -> Vec<String> {
        self.row()["queued"].as_array().cloned().unwrap_or_default().iter().filter_map(|m| m["text"].as_str().map(str::to_owned)).collect()
    }
}

/// How many turns of the thread the record has started (`thread.turn_started`).
fn turns_started(w: &mut World) -> usize {
    let thread = w.thread.to_string();
    w.client.events().into_iter().filter(|event| event["kind"] == "thread.turn_started" && event["row"]["id"] == thread.as_str()).count()
}

/// No record turn of the thread ran since `before` (its row then, and its
/// turns started then): idle throughout, its last turn the same, nothing
/// its node began asked of the record (`hub.turn_begun`) as a turn.
fn no_record_turn(w: &mut World, before: &Value, started: usize) {
    let row = w.row();
    assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "idle: {row}");
    assert!(row["turn"].is_null(), "no turn of the record's: {row}");
    assert_eq!(row["last_turn"], before["last_turn"], "no turn ended: {row}");
    assert_eq!(turns_started(w), started, "no phantom turn started");
}

/// The idle thread's standalone compaction, run to its end on its node.
async fn compacts(w: &mut World, compact: &StartTurn, seq: u64) {
    let thread = w.thread.clone();
    begun(&mut w.node, &thread, compact, seq).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(900_000, 40_000)))).await;
    ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
    let client = &mut w.client;
    wait("the after, as its context", SOON, || (used(&client.thread(thread.as_str()).0) == Some(40_000)).then_some(()));
}

/// Off (the default): an idle thread past its whole cache lifetime is
/// never compacted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_by_default_an_idle_thread_is_never_compacted() {
    let mut w = world("pre-expiry-off", None, json!({})).await;
    let thread = w.thread.clone();
    w.ran(900_000).await;
    assert!(w.row()["prompt_cache_ttl"].is_null(), "no lifetime of its own");
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
}

/// `idle`: compacted standalone inside its warm window (lead before
/// expiry, never earlier), the thread idle throughout (no turn of the
/// record's, nothing queued, its `last_at` and auto-settle window as they
/// were); once, never again for that turn; and a message after runs as
/// itself, never compacted again at its cold boundary.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn idle_mode_compacts_an_idle_thread_before_its_cache_expires_once() {
    let mut w = world("pre-expiry-idle", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (first, seq, ended) = w.ran(900_000).await;
    assert!(first.model_options.get("promptCacheTtl").is_none(), "no lifetime asked: the CLI's own");
    let before = w.row();
    let compact = turn_of(&mut w.node, &thread).await;
    let waited = ended.elapsed();
    assert!(waited >= Duration::from_millis(COLD_MS - LEAD_MS - 200), "never before its window: {waited:?}");
    assert!(waited < Duration::from_millis(COLD_MS + 1_500), "inside its window: {waited:?}");
    let asked = compact.compact.clone().expect("a compaction turn");
    assert!(asked.instructions.unwrap_or_default().contains("checkpoint"));
    assert!(compact.message.id.starts_with("compact-"), "{}", compact.message.id);
    assert_eq!(compact.message.text, "/compact");
    let row = w.row();
    assert_eq!(row["state"], "warm", "the thread stays idle: {row}");
    assert!(row["turn"].is_null() && row["queued"].as_array().is_none_or(Vec::is_empty), "no turn of the record's: {row}");

    compacts(&mut w, &compact, seq).await;
    let after = w.row();
    assert_eq!(after["state"], "warm");
    assert!(before["last_at"].is_number(), "it ran a turn: {before}");
    assert_eq!(after["last_at"], before["last_at"], "what a client orders its lists by never moves, though the transcript holds three pieces more");
    assert_eq!(after["settle_after_at"], before["settle_after_at"], "its auto-settle window never moves");
    assert_eq!(after["last_turn"], before["last_turn"], "no turn ended");

    // Never again for the same turn, its cache long gone.
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
    // Coming back: the message runs as itself on the compacted session.
    w.send("Where were we?");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none(), "the message itself, never compacted again cold");
    assert!(next.message.text.contains("Where were we?"), "{}", next.message.text);
}

/// Set to run on its machine, or in that machine's Isolated VM, since its
/// last turn ran in the other: its session is there still, and a compaction
/// would launch its harness where the thread is set to run now with no turn
/// of the record's saying so. So it is not compacted. Left where it ran, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_thread_moved_into_or_out_of_its_machines_vm_is_not_compacted() {
    use pill_proto::vm::{VmDriverKind, VmReport, VmSettings};
    for (in_vm, moves) in [(true, true), (false, true), (true, false)] {
        let mut w = world(&format!("pre-expiry-vm-{in_vm}-{moves}"), Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let features: Vec<&str> = FEATURES.iter().copied().chain(["microvm"]).collect();
        w.node.close().await;
        w.node = match StandIn::hello_full(&w.address, &w.node_id, &w.node_key, Some(&[]), false, &features).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed: {why}"),
        };
        w.node.send(&NodeFrame::Vm(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() })).await;
        w.node.flush().await;
        let (client, id) = (&mut w.client, w.node_id.clone());
        wait("its VM in places", SOON, || {
            let places = client.get("read", json!({ "name": "places.list" }));
            places["machines"].as_array().is_some_and(|machines| machines.iter().any(|machine| machine["id"] == id.as_str() && machine["microvm"]["available"] == true)).then_some(())
        });
        let target = |vm: bool| json!({ "thread": thread, "target": format!("{}:{id}", if vm { "vm" } else { "node" }) });
        w.client.done("thread.set_target", target(in_vm));
        let (first, _, _) = w.ran(900_000).await;
        assert_eq!(first.isolated.is_some(), in_vm, "the premise: where it ran");
        if moves {
            w.client.done("thread.set_target", target(!in_vm));
            no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
        } else {
            let compact = turn_of(&mut w.node, &thread).await;
            assert!(compact.compact.is_some() && compact.isolated.is_some(), "compacted where it ran");
        }
    }
}

/// Rewound before its window comes: its next turn starts a session afresh,
/// so the one set aside is never compacted. That turn runs as itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rewound_thread_never_has_the_session_it_set_aside_compacted() {
    let mut w = world_with("pre-expiry-rewound", Some("idle"), json!({}), &[("PILL_HUB_COLD_BOUNDARY_MS", "4000")]).await;
    let thread = w.thread.clone();
    w.send("Start the invoice export");
    let first = turn_of(&mut w.node, &thread).await;
    let said = EntryBody::Message { from: first.message.from.clone(), text: first.message.text.clone(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
    w.node.send(&NodeFrame::Applied(Applied { id: first.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, 1, said))).await;
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, 2, started()))).await;
    w.node.send(&NodeFrame::Context(ContextFrame { thread: thread.clone(), used: Some(900_000), limit: Some(1_000_000), at: now_ms() })).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, 3, EntryBody::Text { text: "The export is half done.".into() }))).await;
    w.node.until("the reply, acknowledged", |frame| acked(frame, &thread, 3)).await;
    let client = &mut w.client;
    wait("its context, in the record", SOON, || (used(&client.thread(thread.as_str()).0) == Some(900_000)).then_some(()));
    ended_at(&mut w.node, &thread, 4, TurnOutcome::Completed).await;
    w.client.at_rest(thread.as_str(), 3, SOON);

    let (mut asker, id) = (w.hub.as_ref().unwrap().client(), thread.to_string());
    let asking = tokio::task::spawn_blocking(move || asker.cmd("thread.rewind", json!({ "thread": id, "message_seq": 1 })));
    let order = w.node.until("the rewind", |frame| if let HubFrame::Rewind(order) = frame { Some(order.clone()) } else { None }).await;
    w.node.send(&NodeFrame::Rewind(pill_proto::wire::RewindFrame::to(order.id, thread.clone()))).await;
    asking.await.unwrap().unwrap_or_else(|refused| panic!("{refused}"));
    let row = w.row();
    assert!(row["turn"].is_null() && row["context"]["used"].as_u64() == Some(900_000), "idle, its old session as it was: {row}");

    no_turn_of(&mut w.node, &thread, Duration::from_millis(6_000)).await;
    w.send("Start with the totals");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("Start with the totals"), "{}", next.message.text);
}

/// Every idle thread looked at again (the setting turned on): one whose last
/// turn failed is passed over, as after that turn itself. What its node was
/// handed last is how the hub carries on a turn stopped at a limit.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_whose_last_turn_failed_is_never_compacted() {
    let mut w = world_with("pre-expiry-failed", None, json!({}), &[("PILL_HUB_COLD_BOUNDARY_MS", "4000")]).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    w.send("Go on with it");
    let turn = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &turn, seq).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, EntryBody::Text { text: "The totals next.".into() }))).await;
    ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Failed).await;
    let client = &mut w.client;
    wait("its failed end", SOON, || (client.thread(thread.as_str()).0["last_turn"]["how"] == "failed").then_some(()));
    let row = w.row();
    assert!(row["turn"].is_null() && row["queued"].as_array().is_none_or(Vec::is_empty), "idle, nothing waiting: {row}");
    assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "idle: {row}");
    w.client.done("workspace.set_idle_compact", json!({ "mode": "idle" }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(6_000)).await;
}

/// Under the floor (30,000 tokens by default), or settled: never.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_or_settled_thread_is_never_compacted() {
    let mut w = world("pre-expiry-small", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    w.ran(29_999).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;

    let mut w = world("pre-expiry-settled", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    w.ran(900_000).await;
    w.client.done("thread.archive", json!({ "thread": thread }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
}

/// A role that does not compact `auto`: never.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_role_that_asks_or_never_compacts_is_never_compacted() {
    let mut w = world("pre-expiry-never", Some("idle"), json!({ "compact": "never" })).await;
    let thread = w.thread.clone();
    w.ran(900_000).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
}

/// `waiting`: a plain idle thread never; one waiting on background work
/// (here an indefinite wait on its helpers) is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waiting_mode_compacts_only_threads_waiting_on_background_work() {
    let mut w = world("pre-expiry-waiting-plain", Some("waiting"), json!({})).await;
    let thread = w.thread.clone();
    w.ran(900_000).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;

    let mut w = world("pre-expiry-waiting", Some("waiting"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    w.client.done("thread.wait_helpers", json!({ "thread": thread, "indefinite": true }));
    assert_eq!(w.row()["helper_wait_indefinite"], true);
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(compact.compact.is_some(), "a waiting thread is compacted");
    compacts(&mut w, &compact, seq).await;
}

/// The one-hour cache: a role's `1h` reaches Claude Code's turns (and a
/// thread's own over it), and its thread is compacted ahead of its hour,
/// never at five minutes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_one_hour_cache_is_told_to_claude_code_and_compacted_ahead_of_its_hour() {
    let mut w = world("pre-expiry-hour", Some("idle"), json!({ "prompt_cache_ttl": "1h" })).await;
    let thread = w.thread.clone();
    let (first, seq, ended) = w.ran(900_000).await;
    assert_eq!(first.model_options.get("promptCacheTtl"), Some(&json!("1h")), "{:?}", first.model_options);
    // Not at the short cache's window.
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
    let compact = turn_of(&mut w.node, &thread).await;
    let waited = ended.elapsed();
    assert!(waited >= Duration::from_millis(LONG_MS - LEAD_MS - 200), "inside the hour's window, never before: {waited:?}");
    assert!(compact.compact.is_some());
    assert_eq!(compact.model_options.get("promptCacheTtl"), Some(&json!("1h")), "the compaction keeps its lifetime");
    compacts(&mut w, &compact, seq).await;

    // A thread's own lifetime over its role's.
    w.client.done("thread.set_prompt_cache_ttl", json!({ "thread": thread, "prompt_cache_ttl": "5m" }));
    assert_eq!(w.row()["prompt_cache_ttl"], "5m");
    w.send("And the next part?");
    let next = turn_of(&mut w.node, &thread).await;
    assert_eq!(next.model_options.get("promptCacheTtl"), Some(&json!("5m")));
    // Null: back to its role's.
    assert!(w.client.cmd("thread.set_prompt_cache_ttl", json!({ "thread": thread })).is_err(), "left out is refused, never read as null");
    w.client.done("thread.set_prompt_cache_ttl", json!({ "thread": thread, "prompt_cache_ttl": null }));
    assert!(w.row()["prompt_cache_ttl"].is_null());
}

/// A message that arrives while the idle compaction is handed: never handed
/// beside it; once the compaction ends, it runs on the compacted session,
/// never compacted again. The thread's token is served for both, and no
/// longer once its turn is over.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_during_an_idle_compaction_waits_for_it_and_runs_after() {
    let mut w = world("pre-expiry-race-message", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(compact.compact.is_some());
    w.send("Where were we?");
    let client = &mut w.client;
    wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(500)).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    assert!(w.served(), "as it runs, the message's turn its own");
    w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(900_000, 40_000)))).await;
    ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none(), "the message itself");
    assert!(next.message.text.contains("Where were we?"), "{}", next.message.text);
    assert!(w.served(), "as the message's turn runs");
    w.runs(&next, seq + 3).await;
    w.closed("with the message's turn");
}

/// Settled while its idle compaction runs: its node is told to stop it, and
/// its token is served for it no longer, nor once the thread is back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_settled_during_its_idle_compaction_stops_it() {
    let mut w = world("pre-expiry-race-settle", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.says(LiveState::Running, seq).await;
    assert!(w.served(), "as it runs");
    w.client.done("thread.archive", json!({ "thread": thread }));
    let stop = stop_of(&mut w.node, &thread).await;
    assert!(stop.id.contains("standalone"), "{}", stop.id);
    assert_eq!(w.row()["state"], "archived");
    w.closed("once archived");
    w.client.done("thread.unarchive", json!({ "thread": thread }));
    assert_ne!(w.row()["state"], "archived");
    assert!(!w.served(), "nor is it open again as the thread is back");
}

/// Refused by its node: the thread is left idle, its token closed, never
/// tried again for that turn, and a message after runs as itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_idle_compaction_never_wedges_or_loops() {
    let mut w = world("pre-expiry-refused", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(w.served(), "as it is handed");
    answer(&mut w.node, &compact.id, false).await;
    w.closed("once refused");
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
    assert_eq!(w.row()["state"], "warm");
    w.send("Where were we?");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.message.text.contains("Where were we?"), "{}", next.message.text);
}

/// The setting itself: off by default, its bounds checked, said in Settings'
/// words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_setting_is_checked_and_kept() {
    let w = world("pre-expiry-setting", None, json!({})).await;
    let mut client = w.client;
    assert!(client.cmd("workspace.set_idle_compact", json!({ "mode": "idle", "lead_ms": 5_000 })).is_err(), "a lead under 10 s");
    assert!(client.cmd("workspace.set_idle_compact", json!({ "mode": "idle", "lead_ms": 200_000 })).is_err(), "a lead over 3 min");
    assert!(client.cmd("workspace.set_idle_compact", json!({ "mode": "idle", "min_tokens": 9_999 })).is_err(), "a floor under 10,000");
    assert!(client.cmd("workspace.set_idle_compact", json!({})).is_err(), "a mode is required");
    client.done("workspace.set_idle_compact", json!({ "mode": "waiting", "lead_ms": 45_000, "min_tokens": 50_000 }));
    let told = client.events().into_iter().rev().find(|event| event["kind"] == "workspace.idle_compact_set").expect("workspace.idle_compact_set");
    assert_eq!(told["detail"], json!({ "mode": "waiting", "lead_ms": 45_000, "min_tokens": 50_000 }));
}

/// P2-2: a standalone compaction running when its hub restarts, or when
/// its node's connection is lost and back, is held again standalone: its
/// start is never asked of the record as a turn its node began (no
/// phantom turn), its end settles it with the thread idle throughout, it
/// is never tried again for that turn, and a message after runs as itself.
/// Held again, its thread's token is served for it until that end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_standalone_compaction_across_a_restart_or_a_reconnect_starts_no_phantom_turn() {
    for (name, restart) in [("pre-expiry-restart", true), ("pre-expiry-reconnect", false)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        assert!(compact.compact.is_some(), "{name}: a compaction turn");
        begun(&mut w.node, &thread, &compact, seq).await;
        let (before, started) = (w.row(), turns_started(&mut w));
        w.back(restart, std::slice::from_ref(&thread)).await;
        // Its reconcile done, still no turn of the record's.
        tokio::time::sleep(Duration::from_millis(500)).await;
        no_record_turn(&mut w, &before, started);
        wait("its token, served as it is held again", SOON, || w.served().then_some(()));
        w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(900_000, 40_000)))).await;
        ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
        w.closed("with the compaction");
        let client = &mut w.client;
        wait("the after, as its context", SOON, || (used(&client.thread(thread.as_str()).0) == Some(40_000)).then_some(()));
        no_record_turn(&mut w, &before, started);
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
        w.send("Where were we?");
        let next = turn_of(&mut w.node, &thread).await;
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {:?} {}", next.compact, next.message.text);
    }
}

/// P2-3: a standalone compaction refused by its node, or ending failed, is
/// never tried again for that turn (no loop), and never stands in for a
/// role's cold compaction: the next turn, cold and over its mark, is
/// compacted first all the same.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_or_failed_idle_compaction_never_loops_and_leaves_cold_compaction_be() {
    for (name, refused) in [("pre-expiry-refused-cold", true), ("pre-expiry-failed-cold", false)] {
        let mut w = world(name, Some("idle"), json!({ "auto_compact_cold_over": 50_000 })).await;
        let thread = w.thread.clone();
        let (_, mut seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        assert!(compact.compact.is_some(), "{name}: a compaction turn");
        if refused {
            answer(&mut w.node, &compact.id, false).await;
        } else {
            begun(&mut w.node, &thread, &compact, seq).await;
            ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Failed).await;
            seq += 2;
        }
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
        assert_eq!(w.row()["state"], "warm", "{name}");
        // Cold now and over its mark: compacted first, then the message.
        w.send("Where were we?");
        let cold = turn_of(&mut w.node, &thread).await;
        assert!(cold.compact.is_some(), "{name}: the role's cold compaction still runs: {}", cold.message.text);
        begun(&mut w.node, &thread, &cold, seq).await;
        w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(900_000, 40_000)))).await;
        ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
        let next = turn_of(&mut w.node, &thread).await;
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {}", next.message.text);
    }
}

/// Failed by a passing fault, an idle compaction is run once more, though
/// its cache's window closed meanwhile; failed again, never a third time for
/// that turn. No turn of the record's runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_a_passing_fault_failed_is_run_once_more_and_never_a_third_time() {
    let mut w = world("pre-expiry-again", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let (before, started) = (w.row(), turns_started(&mut w));
    let first = turn_of(&mut w.node, &thread).await;
    let seq = fails(&mut w, &first, seq, DROPPED).await;
    let failed = Instant::now();
    let again = turn_of(&mut w.node, &thread).await;
    assert!(failed.elapsed() >= Duration::from_secs(2), "a little after: {:?}", failed.elapsed());
    assert_ne!(again.message.id, first.message.id);
    fails(&mut w, &again, seq, DROPPED).await;
    no_turn_of(&mut w.node, &thread, PAST_AGAIN).await;
    // Nor as every idle thread is looked at again.
    w.client.done("workspace.set_idle_compact", json!({ "mode": "off" }));
    w.client.done("workspace.set_idle_compact", json!({ "mode": "idle" }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS)).await;
    no_record_turn(&mut w, &before, started);
}

/// Run once more, it compacts the thread as the first would have.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_run_once_more_compacts_the_thread() {
    let mut w = world("pre-expiry-again-done", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let first = turn_of(&mut w.node, &thread).await;
    let seq = fails(&mut w, &first, seq, DROPPED).await;
    let again = turn_of(&mut w.node, &thread).await;
    assert!(again.compact.is_some());
    compacts(&mut w, &again, seq).await;
    w.send("Where were we?");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{}", next.message.text);
}

/// Never run again: one that failed for good, and one whose thread was
/// settled, was sent a message or had the setting turned off before its time
/// came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_idle_compaction_is_not_run_again_for_good_reason_or_once_its_thread_moved_on() {
    for (name, error) in [
        ("pre-expiry-again-refused", "Error running remote compact task: unexpected status 401 Unauthorized: invalid api key"),
        ("pre-expiry-again-settled", DROPPED),
        ("pre-expiry-again-message", DROPPED),
        ("pre-expiry-again-off", DROPPED),
    ] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let first = turn_of(&mut w.node, &thread).await;
        let seq = fails(&mut w, &first, seq, error).await;
        match name {
            "pre-expiry-again-settled" => {
                w.client.done("thread.archive", json!({ "thread": thread }));
            }
            "pre-expiry-again-off" => {
                w.client.done("workspace.set_idle_compact", json!({ "mode": "off" }));
            }
            "pre-expiry-again-message" => {
                w.send("Where were we?");
                let next = turn_of(&mut w.node, &thread).await;
                assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{}", next.message.text);
                begun(&mut w.node, &thread, &next, seq).await;
            }
            _ => {}
        }
        no_turn_of(&mut w.node, &thread, PAST_AGAIN).await;
    }
}

/// A sign-in refused is run again only where it passes: a thread that signs
/// in through Pill's gateway, which may have been away for a moment, and not
/// for a token the gateway refused for good; never one on its harness's own
/// sign-in, whatever gateway the hub keeps. Once, as any.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_refused_a_sign_in_is_run_once_more_through_the_gateway_alone() {
    const REFUSED: &str = "Error running remote compact task: unexpected status 401 Unauthorized: invalid api key";
    const UNKNOWN: &str = "Error running remote compact task: unexpected status 401 Unauthorized: pill.dev gateway: the token belongs to no thread (unknown_token)";
    for (name, routed, error, runs_again) in [
        ("pre-expiry-auth-gateway", true, REFUSED, true),
        ("pre-expiry-auth-for-good", true, UNKNOWN, false),
        ("pre-expiry-auth-own", false, REFUSED, false),
    ] {
        let programs = Scratch::new(&format!("{name}-program"));
        let gateway = stand_in_gateway(&programs);
        let mut w = world_with(name, Some("idle"), json!({}), &[("PILL_HUB_GATEWAY", gateway.as_str())]).await;
        let hub = w.hub.as_ref().expect("a hub of its own");
        let _gateway = gateway_back(hub).await;
        if routed {
            let put = hub.cli_with(&["secret", "the-account-key"], "sk-not-a-real-key");
            assert_eq!(put["ok"], json!(true), "{put}");
            w.client.done(
                "account.add",
                json!({ "name": "Routed", "provider": "a-provider", "kind": "key", "format": "messages", "address": "http://127.0.0.1:9", "credential": "the-account-key", "models": { MODEL: MODEL } }),
            );
            w.client.done("harness.set_auth", json!({ "harness": "claude-code", "mode": "api", "provider": "Routed" }));
        }
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let first = turn_of(&mut w.node, &thread).await;
        let seq = fails(&mut w, &first, seq, error).await;
        if runs_again {
            let again = turn_of(&mut w.node, &thread).await;
            assert_ne!(again.message.id, first.message.id, "{name}");
            fails(&mut w, &again, seq, error).await;
        }
        no_turn_of(&mut w.node, &thread, PAST_AGAIN).await;
    }
}

/// A thread idle on a blocking ask of its own may start no new work, yet
/// the hub's compaction of it is served: its token is good from before its
/// node says it runs anything until the compaction ends, completed or
/// failed, and closed again then, the ask still open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_waiting_on_its_blocking_ask_is_served_while_it_is_compacted() {
    for outcome in [TurnOutcome::Completed, TurnOutcome::Failed] {
        let name = format!("pre-expiry-asking-{outcome:?}").to_lowercase();
        let mut w = world(&name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        w.asks();
        assert!(!w.served(), "{name}: between turns");

        let compact = turn_of(&mut w.node, &thread).await;
        assert!(compact.compact.is_some(), "{name}: a compaction");
        assert!(w.served(), "{name}: before its node says it runs");
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        assert!(w.served(), "{name}: as it runs");
        ended_at(&mut w.node, &thread, seq + 1, outcome).await;
        w.says(LiveState::Warm, seq + 1).await;
        w.closed("with the compaction");
        let row = w.row();
        assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "{name}: idle: {row}");
    }
}

/// While its project or the hub is paused nothing is begun for an idle
/// thread, its compaction included.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_thread_is_never_compacted_while_its_project_or_the_hub_is_paused() {
    for project in [true, false] {
        let name = if project { "pre-expiry-project-paused" } else { "pre-expiry-hub-paused" };
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        w.ran(900_000).await;
        if project {
            let id = w.row()["project"].clone();
            w.client.done("project.pause", json!({ "project": id, "reason": "Holiday" }));
        } else {
            w.client.done("workspace.pause_hub", json!({}));
        }
        let row = w.row();
        assert!(matches!(row["state"].as_str(), Some("warm" | "asleep")), "{name}: idle, not parked: {row}");
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
        assert!(!w.served(), "{name}: nor is its token good");
    }
}

/// A message whose turn the runner has not yet taken up as the compaction
/// fails: that turn is sent on its way with the compaction's end, and no
/// compaction is asked for again beside it. The runner is held as it is
/// about to ask for the turn (`PILL_HUB_TEST_PAUSE_WANT`), so the end is
/// waiting for it before the turn's start is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_idle_compaction_is_not_asked_for_again_beside_the_turn_its_end_lets_go() {
    let held = Scratch::new("pre-expiry-again-beside-pause");
    let pause = held.dir.join("pause-want");
    let pause_env = pause.display().to_string();
    let mut w = world_with("pre-expiry-again-beside", Some("idle"), json!({}), &[("PILL_HUB_TEST_PAUSE_WANT", pause_env.as_str())]).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let first = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &first, seq).await;
    std::fs::write(&pause, b"").unwrap();
    w.send("Where were we?");
    // The runner has read of the message by then, and waits.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mark = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some(DROPPED.to_owned()), how: None, grant: None, prompt_persisted: false, turn_id: None };
    w.node.send(&NodeFrame::Entry(mark_piece(&thread, seq + 1, mark))).await;
    w.node.until("the failed end, acknowledged", |frame| acked(frame, &thread, seq + 1)).await;
    std::fs::remove_file(&pause).unwrap();
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{}", next.message.text);
    begun(&mut w.node, &thread, &next, seq + 2).await;
    no_turn_of(&mut w.node, &thread, PAST_AGAIN).await;
    let log = w.hub.as_ref().expect("a hub of its own").log_text();
    assert!(log.contains("compaction ended Failed"), "ended while no turn was attached to it: {log}");
    assert!(!log.contains("compaction is run once more"), "asked for beside the turn: {log}");
}

/// P2-4: a member's `thread.compact` waiting for the next turn: the idle
/// compaction keeps its handoff. Refused, the ask still waits, and the next
/// turn is compacted first with it; completed, the ask is met and the next
/// turn runs as itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pending_thread_compact_handoff_is_kept_by_the_idle_compaction() {
    const HANDOFF: &str = "Branch wip/export; job_9 green; next: the CSV.";
    for (name, completes) in [("pre-expiry-handoff-done", true), ("pre-expiry-handoff-refused", false)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        w.client.done("thread.compact", json!({ "thread": thread, "handoff": HANDOFF }));
        let compact = turn_of(&mut w.node, &thread).await;
        let instructions = compact.compact.clone().expect("a compaction turn").instructions.unwrap_or_default();
        assert!(instructions.contains(HANDOFF), "{name}: {instructions}");
        if completes {
            compacts(&mut w, &compact, seq).await;
            w.send("Phase two");
            let next = turn_of(&mut w.node, &thread).await;
            assert!(next.compact.is_none() && next.message.text.contains("Phase two"), "{name}: the ask was met: {:?}", next.compact);
        } else {
            answer(&mut w.node, &compact.id, false).await;
            no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS)).await;
            w.send("Phase two");
            let next = turn_of(&mut w.node, &thread).await;
            let instructions = next.compact.clone().expect("still asked: compacted first").instructions.unwrap_or_default();
            assert!(instructions.contains(HANDOFF), "{name}: {instructions}");
        }
    }
}

/// A message attaches its record turn to the running idle compaction; a
/// member's stop then ends that turn interrupted, its message gone from
/// the queue unanswered and never run after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_after_a_message_attached_to_the_idle_compaction_lets_it_go() {
    let mut w = world("pre-expiry-stop-attached", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.send("Where were we?");
    let client = &mut w.client;
    wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
    w.client.done("thread.interrupt", json!({ "thread": thread }));
    let stop = stop_of(&mut w.node, &thread).await;
    answer(&mut w.node, &stop.id, true).await;
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Interrupted).await;
    let client = &mut w.client;
    let row = wait("the turn, ended", SOON, || {
        let row = client.thread(thread.as_str()).0;
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "interrupted", "{row}");
    assert!(w.queued().is_empty(), "the message left the queue");
    w.closed("with the turn stopped");
    no_turn_of(&mut w.node, &thread, Duration::from_secs(3)).await;
}

/// Taken by its node and never begun, past its deadline: let go, the
/// thread idle, its token closed, never tried again for that turn; a message after runs as
/// itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_never_begun_is_let_go_at_its_deadline() {
    let mut w = world_with("pre-expiry-deadline", Some("idle"), json!({}), &[("PILL_HUB_COMPACT_DEADLINE_MS", "1500")]).await;
    let thread = w.thread.clone();
    let before = {
        w.ran(900_000).await;
        w.row()
    };
    let started = turns_started(&mut w);
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(w.served(), "as it is handed");
    answer(&mut w.node, &compact.id, true).await;
    let stop = stop_of(&mut w.node, &thread).await;
    assert!(stop.id.contains("over"), "{}", stop.id);
    w.closed("at its deadline");
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
    no_record_turn(&mut w, &before, started);
    w.send("Where were we?");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{}", next.message.text);
}

/// Begun and past its deadline, its node told to stop it and never saying
/// it did: the thread's token is served for it no longer, whether the thread
/// waits on an ask of its own or not, and though its node still says it
/// runs. Its end, heard after all, is still the compaction's: no turn of the
/// record's ran, and a message after runs as itself, served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_that_never_stops_is_served_no_longer_past_its_deadline() {
    for asking in [true, false] {
        let name = if asking { "pre-expiry-overrun-asking" } else { "pre-expiry-overrun" };
        let mut w = world_with(name, Some("idle"), json!({}), &[("PILL_HUB_COMPACT_DEADLINE_MS", "3000")]).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        if asking {
            w.asks();
        }
        let (before, started) = (w.row(), turns_started(&mut w));
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        assert!(w.served(), "{name}: as it runs");
        let stop = stop_of(&mut w.node, &thread).await;
        assert!(stop.id.contains(":over:"), "{name}: {}", stop.id);
        assert!(!w.served(), "{name}: closed before its node is told");
        answer(&mut w.node, &stop.id, true).await;
        // It goes on regardless, and says so.
        w.says(LiveState::Running, seq).await;
        w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, EntryBody::Text { text: "Still at it.".into() }))).await;
        w.node.until("what it goes on with, acknowledged", |frame| acked(frame, &thread, seq + 1)).await;
        assert!(!w.served(), "{name}: nor opened by what its node says after");
        no_record_turn(&mut w, &before, started);

        ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Interrupted).await;
        w.says(LiveState::Warm, seq + 2).await;
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS)).await;
        no_record_turn(&mut w, &before, started);
        assert!(!w.served(), "{name}: over");
        if !asking {
            w.send("Where were we?");
            let next = turn_of(&mut w.node, &thread).await;
            assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {}", next.message.text);
            assert!(w.served(), "{name}: the turn after is served");
            w.runs(&next, seq + 3).await;
            w.closed("with the turn after");
        }
    }
}

/// Past its deadline and still running as its node comes back on a new
/// connection, the one before replaced by it, then lost first: its thread's
/// token is never served for it again, and its node is told to stop it at
/// once, each time by an order it has not done already. Its end is still the
/// compaction's, and a message after runs as itself, served.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_past_its_deadline_is_not_served_again_as_its_node_comes_back() {
    let deadline = Duration::from_secs(6);
    let mut w = world_with("pre-expiry-overrun-back", Some("idle"), json!({}), &[("PILL_HUB_COMPACT_DEADLINE_MS", "6000")]).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let (before, started) = (w.row(), turns_started(&mut w));
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.says(LiveState::Running, seq).await;
    assert!(w.served(), "as it runs");
    let mut stops = vec![stop_of(&mut w.node, &thread).await.id];
    assert!(!w.served(), "past its deadline");
    for back in ["replaced", "lost", "lost again"] {
        if back == "replaced" {
            w.back(false, std::slice::from_ref(&thread)).await;
        } else {
            w.gone().await;
            w.node = w.greeted(std::slice::from_ref(&thread)).await;
        }
        let since = Instant::now();
        w.says(LiveState::Running, seq).await;
        let stop = stop_of(&mut w.node, &thread).await;
        assert!(since.elapsed() < deadline / 2, "{back}: at once, not a deadline later: {:?}", since.elapsed());
        assert!(stop.id.contains(&format!(":over:{}", compact.message.id)), "{back}: {}", stop.id);
        assert!(!stops.contains(&stop.id), "{back}: one its node has not done: {} of {stops:?}", stop.id);
        stops.push(stop.id);
        assert!(!w.served(), "{back}: not served again");
    }
    no_record_turn(&mut w, &before, started);

    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Interrupted).await;
    w.says(LiveState::Warm, seq + 1).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS)).await;
    no_record_turn(&mut w, &before, started);
    assert!(!w.served(), "over");
    w.send("Where were we?");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{}", next.message.text);
    assert!(w.served(), "the turn after is served");
}

/// Its start read, and its node's word that it runs not come by its deadline:
/// what the node said last, warm as of the turn before, is no word of it. The
/// thread's token is closed, and the late word opens nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_refused_before_its_node_says_it_runs_stays_closed() {
    let mut w = world_with("pre-expiry-overrun-unsaid", Some("idle"), json!({}), &[("PILL_HUB_COMPACT_DEADLINE_MS", "3000")]).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    w.says(LiveState::Warm, seq - 1).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    let stop = stop_of(&mut w.node, &thread).await;
    assert!(stop.id.contains(":over:"), "{}", stop.id);
    assert!(!w.served(), "past its deadline");
    w.says(LiveState::Running, seq).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, EntryBody::Text { text: "Still at it.".into() }))).await;
    w.node.until("what it goes on with, acknowledged", |frame| acked(frame, &thread, seq + 1)).await;
    assert!(!w.served(), "its word, come late, opens nothing");
}

/// Its project or the hub paused while an idle compaction runs: a pause
/// stops nothing that runs, so the compaction goes on and its thread's token
/// is served for it until it ends, and no longer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_a_pause_finds_running_is_served_until_it_ends() {
    for project in [true, false] {
        let name = if project { "pre-expiry-pause-project-running" } else { "pre-expiry-pause-hub-running" };
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        let (before, started) = (w.row(), turns_started(&mut w));
        if project {
            let id = before["project"].clone();
            w.client.done("project.pause", json!({ "project": id, "reason": "Holiday" }));
        } else {
            w.client.done("workspace.pause_hub", json!({}));
        }
        // Long enough for the pause to be seated, and for a stop to come.
        let stopped = tokio::time::timeout(
            Duration::from_secs(1),
            w.node.until("a stop", |frame| match frame {
                HubFrame::Interrupt(order) if order.thread == thread => Some(order.id.clone()),
                _ => None,
            }),
        )
        .await;
        assert!(stopped.is_err(), "{name}: it is not stopped: {stopped:?}");
        assert!(w.served(), "{name}: as it still runs");
        ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
        w.says(LiveState::Warm, seq + 1).await;
        w.closed("with the compaction");
        no_record_turn(&mut w, &before, started);
    }
}

/// Parked while its idle compaction runs (its project stopped): its node is
/// told to stop it, and it is never tried again. Its token is served for it
/// no longer: not parked, nor once it is taken up again and waits in line for
/// room, whatever its node last said it ran; and then for its own turn alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_parked_during_its_idle_compaction_stops_it() {
    let mut w = world("pre-expiry-race-park", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.says(LiveState::Running, seq).await;
    assert!(w.served(), "as it runs");
    let project = w.row()["project"].as_str().expect("its project").to_owned();
    w.client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    let stop = tokio::time::timeout(
        QUICK,
        w.node.until("the compaction's stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == thread && order.id.contains("standalone") => Some(order.clone()),
            _ => None,
        }),
    )
    .await
    .expect("its stop in time");
    assert!(stop.id.contains("standalone"), "{}", stop.id);
    let client = &mut w.client;
    wait("parked", SOON, || (client.thread(thread.as_str()).0["state"] == "parked").then_some(()));
    w.closed("once parked");
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
    let holder = w.room_taken().await;
    w.client.done("project.start", json!({ "project": project }));
    w.send("Where were we?");
    w.closed_in_line("its node's last word that it runs").await;
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Interrupted).await;
    w.says(LiveState::Warm, seq + 1).await;
    let next = w.room_freed(&holder).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{:?} {}", next.compact, next.message.text);
    assert!(w.served(), "for its own turn");
    w.runs(&next, seq + 2).await;
    w.closed("with the message's turn");
}

/// Parked with a message attached to its idle compaction: no end of that
/// message's turn is told, and the compaction is let go of all the same. Its
/// token is closed, and stays so once the thread is taken up again and waits
/// in line for room; the message is kept, and runs as itself, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_parked_with_a_message_attached_to_its_idle_compaction_lets_it_go() {
    let mut w = world("pre-expiry-race-park-attached", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.says(LiveState::Running, seq).await;
    let project = w.row()["project"].as_str().expect("its project").to_owned();
    w.send("Where were we?");
    let client = &mut w.client;
    wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(300)).await;
    assert!(w.served(), "as it runs");

    w.client.done("project.stop", json!({ "project": project, "reason": "for the night" }));
    let stop = stop_of(&mut w.node, &thread).await;
    assert!(stop.id.contains(":parked:"), "stopped as its turn is: {}", stop.id);
    let client = &mut w.client;
    wait("parked", SOON, || (client.thread(thread.as_str()).0["state"] == "parked").then_some(()));
    w.closed("once parked");
    assert_eq!(w.queued(), ["Where were we?"], "kept, never run");

    // Nothing asks for it as its project is started: the next message does.
    let holder = w.room_taken().await;
    w.client.done("project.start", json!({ "project": project }));
    w.send("And the totals?");
    w.closed_in_line("the compaction it was parked with").await;

    // The compaction's late end is no end of the turn that waits.
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Interrupted).await;
    w.says(LiveState::Warm, seq + 1).await;
    let next = w.room_freed(&holder).await;
    assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{:?} {}", next.compact, next.message.text);
    assert!(w.served(), "for its own turn");
    let (mut ran, mut at) = (next.message.text.clone(), seq + 2);
    begun(&mut w.node, &thread, &next, at).await;
    ended_at(&mut w.node, &thread, at + 1, TurnOutcome::Completed).await;
    at += 2;
    if !ran.contains("And the totals?") {
        let after = turn_of(&mut w.node, &thread).await;
        ran = format!("{ran}\n\n{}", after.message.text);
        begun(&mut w.node, &thread, &after, at).await;
        ended_at(&mut w.node, &thread, at + 1, TurnOutcome::Completed).await;
        at += 2;
    }
    w.client.at_rest(thread.as_str(), at - 2, SOON);
    for words in ["Where were we?", "And the totals?"] {
        assert_eq!(ran.matches(words).count(), 1, "run once: {ran:?}");
    }
    w.closed("with its last turn");
}

/// What its harness was seen writing (one-hour cache tokens, off its node's
/// usage) times its compaction ahead of the hour, though nothing asked for
/// one and a subagent of it wrote five minutes after: never at five minutes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cache_seen_written_for_an_hour_is_compacted_ahead_of_its_hour() {
    let mut w = world("pre-expiry-seen-hour", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, ended) = w.ran(900_000).await;
    // Its own request, then a subagent's: the same session's usage, written
    // for five minutes, and the newest.
    let at = now_ms();
    w.uses(2, &[(at, 0, 4_000), (at + 1, 900, 0)]).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
    let compact = turn_of(&mut w.node, &thread).await;
    let waited = ended.elapsed();
    assert!(waited >= Duration::from_millis(LONG_MS - LEAD_MS - 200), "inside the hour's window, never before: {waited:?}");
    assert!(compact.compact.is_some());
    compacts(&mut w, &compact, seq).await;
}

/// A change of the lifetime a thread runs with (its own, its role's) while
/// it is idle, or of how some other harness is signed in, says nothing of the
/// cache it has: that one was written for an hour, and is compacted ahead of
/// it. The change is its next turn's: after that one, ahead of five minutes,
/// though the hour's usage is told again after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_change_of_lifetime_while_idle_is_its_next_turns() {
    for (name, role) in [("thread", json!({})), ("role", json!({ "prompt_cache_ttl": "1h" })), ("routing", json!({ "prompt_cache_ttl": "5m" }))] {
        let mut w = world(&format!("pre-expiry-change-{name}"), Some("idle"), role).await;
        let thread = w.thread.clone();
        let (_, seq, ended) = w.ran(900_000).await;
        let at = now_ms();
        w.uses(1, &[(at, 0, 4_000)]).await;
        match name {
            "thread" => w.client.done("thread.set_prompt_cache_ttl", json!({ "thread": thread, "prompt_cache_ttl": "5m" })),
            "role" => {
                let role = w.row()["role"].clone();
                w.client.done("role.update", json!({ "role": role, "prompt_cache_ttl": "5m" }))
            }
            // Another harness's, so this one's turns are signed in as before.
            _ => w.client.done("harness.set_auth", json!({ "harness": "codex", "mode": "account" })),
        };
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
        let compact = turn_of(&mut w.node, &thread).await;
        let waited = ended.elapsed();
        assert!(compact.compact.is_some(), "{name}");
        assert!(waited >= Duration::from_millis(LONG_MS - LEAD_MS - 200), "{name}: ahead of the hour its cache has: {waited:?}");
        compacts(&mut w, &compact, seq).await;
        if name == "routing" {
            continue;
        }

        w.send("Go on");
        let next = turn_of(&mut w.node, &thread).await;
        assert!(next.compact.is_none(), "{name}: {}", next.message.text);
        let seq = w.runs(&next, seq + 3).await;
        let ended = Instant::now();
        w.uses(2, &[(at, 0, 4_000)]).await;
        let compact = turn_of(&mut w.node, &thread).await;
        let waited = ended.elapsed();
        assert!(compact.compact.is_some(), "{name}: after its next turn");
        assert!(waited < Duration::from_millis(COLD_MS + 1_500), "{name}: ahead of five minutes, never the hour: {waited:?}");
        compacts(&mut w, &compact, seq).await;
    }
}

/// The other way round: an hour asked for while it is idle does not make a
/// cache of five minutes live longer, so it is compacted ahead of those.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_hour_asked_for_while_idle_never_holds_back_a_five_minute_cache() {
    let mut w = world("pre-expiry-change-longer", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, ended) = w.ran(900_000).await;
    w.client.done("thread.set_prompt_cache_ttl", json!({ "thread": thread, "prompt_cache_ttl": "1h" }));
    let compact = turn_of(&mut w.node, &thread).await;
    let waited = ended.elapsed();
    assert!(compact.compact.is_some());
    assert!(waited < Duration::from_millis(COLD_MS + 1_500), "ahead of five minutes: {waited:?}");
    compacts(&mut w, &compact, seq).await;
}

/// Its own harness signed in some other way while it is idle (its node's own
/// sign-in, then one the hub keeps): its cache cannot be read any more, so it
/// is not compacted, which would re-read its whole context. After its next
/// turn, signed in as it is now, it is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_signed_in_another_way_since_is_never_compacted_cold() {
    let mut w = world("pre-expiry-change-sign-in", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    w.client.done("harness.set_auth", json!({ "harness": "claude-code", "mode": "account" }));
    let (_, seq, _) = w.ran(900_000).await;
    w.client.done("account.add", json!({ "name": "Claude Max", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": {} }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(LONG_MS + 600)).await;
    w.send("Go on");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none(), "{}", next.message.text);
    let seq = w.runs(&next, seq).await;
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(compact.compact.is_some(), "after a turn signed in as it is now");
    compacts(&mut w, &compact, seq).await;
}

/// Handed to another model, or to another harness, while it is idle: a
/// compaction would run there, where its cache cannot be read, so it is not
/// compacted. Handed back in time, it is, as nothing of its cache changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_handed_to_another_model_or_harness_since_is_never_compacted_cold() {
    const OTHER: &str = "test-model-y";
    for (name, harness, back) in [("model", "claude-code", false), ("harness", "codex", false), ("back", "claude-code", true)] {
        let mut w = world(&format!("pre-expiry-handed-{name}"), Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        w.client.harness("codex");
        w.client.done("model.add", json!({ "name": OTHER, "names": { "harnesses": [{ "harness": "claude-code", "name": OTHER }, { "harness": "codex", "name": OTHER }] }, "accounts": ["Plain"] }));
        let (_, seq, _) = w.ran(900_000).await;
        w.client.done("thread.handoff", json!({ "thread": thread, "model": OTHER, "harness": harness }));
        let row = w.row();
        assert_eq!((&row["model"], &row["harness"]), (&json!(OTHER), &json!(harness)), "{name}: the premise: {row}");
        if back {
            w.client.done("thread.handoff", json!({ "thread": thread, "model": MODEL, "harness": "claude-code" }));
            let compact = turn_of(&mut w.node, &thread).await;
            assert!(compact.compact.is_some(), "{name}");
            compacts(&mut w, &compact, seq).await;
        } else {
            no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;
        }
    }
}

/// The setting widened (`waiting` to `idle`, or a lower floor) looks again
/// at the idle threads it passed over before, still in their window.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wider_setting_looks_again_at_the_threads_it_passed_over() {
    // Looked at two seconds in, its cache cold only at eight.
    let env = [("PILL_HUB_COLD_BOUNDARY_MS", "8000"), ("PILL_HUB_LONG_CACHE_TTL_MS", "16000"), ("PILL_HUB_PRE_EXPIRY_LEAD_MS", "6000")];
    for (name, mode, context, wider) in [
        ("mode", "waiting", 900_000, json!({ "mode": "idle" })),
        ("floor", "idle", 20_000, json!({ "mode": "idle", "min_tokens": 10_000 })),
    ] {
        let mut w = world_with(&format!("pre-expiry-wider-{name}"), Some(mode), json!({}), &env).await;
        let thread = w.thread.clone();
        w.ran(context).await;
        no_turn_of(&mut w.node, &thread, Duration::from_millis(3_000)).await;
        w.client.done("workspace.set_idle_compact", wider);
        let compact = tokio::time::timeout(Duration::from_secs(4), turn_of(&mut w.node, &thread)).await.unwrap_or_else(|_| panic!("{name}: looked at again"));
        assert!(compact.compact.is_some(), "{name}");
    }
}

/// An idle compaction its node comes back without (still open as the hub
/// last heard) is stopped there and says nothing of the thread: its last
/// turn ended as it did, no turn of the record's runs, and a message after
/// runs as itself. Its end coming late, as one that ended while its node was
/// away, changes nothing of that. Its node said it runs, so its token is kept
/// served while the node may be back in a moment: it is closed once the node
/// is back without it, before the node is told to stop it, or once it has
/// stayed away too long; and stays so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_its_node_comes_back_without_leaves_the_thread_as_it_was() {
    for (name, late_end, long) in [("pre-expiry-lost", false, false), ("pre-expiry-lost-late-end", true, false), ("pre-expiry-lost-long", false, true)] {
        let env: &[(&str, &str)] = if long { &[("PILL_HUB_NODE_AWAY_MS", "1500")] } else { &[] };
        let mut w = world_with(name, Some("idle"), json!({}), env).await;
        let thread = w.thread.clone();
        let (_, mut seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        seq += 1;
        let (before, started) = (w.row(), turns_started(&mut w));
        assert!(w.served(), "{name}: as it runs");
        w.gone().await;
        if long {
            w.closed("with its node away too long");
        } else {
            assert!(w.served(), "{name}: its node may be back in a moment");
        }
        w.returns().await;
        let stop = stop_of(&mut w.node, &thread).await;
        assert!(stop.id.contains(":away:"), "{name}: {}", stop.id);
        assert!(!w.served(), "{name}: its node back without it");
        if late_end {
            w.node.send(&NodeFrame::Entry(piece(&thread, seq, compaction(900_000, 40_000)))).await;
            ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
            seq += 2;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        no_record_turn(&mut w, &before, started);
        let view = w.view();
        assert_eq!((&view["outcome"], &view["error"], &view["turn_open"]), (&json!("completed"), &json!(null), &json!(false)), "{name}: its last turn ended as it did: {view}");
        w.send("Where were we?");
        let next = turn_of(&mut w.node, &thread).await;
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {:?} {}", next.compact, next.message.text);
        w.runs(&next, seq).await;
        assert_eq!(w.row()["last_turn"]["how"], "completed", "{name}");
    }
}

/// The same of a thread that waits on a blocking ask of its own: it may start
/// no work, so what its node said it runs keeps it served no longer than the
/// compaction is held, and its token is closed as the link drops.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_threads_idle_compaction_is_served_no_longer_once_its_link_drops() {
    let mut w = world("pre-expiry-lost-held", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    w.asks();
    let compact = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &compact, seq).await;
    w.says(LiveState::Running, seq).await;
    assert!(w.served(), "as it runs");
    w.gone().await;
    w.closed("with its node's link");
    w.returns().await;
    let stop = stop_of(&mut w.node, &thread).await;
    assert!(stop.id.contains(":away:"), "{}", stop.id);
    assert!(!w.served(), "its node back without it");
}

/// A message sent while the node of an idle compaction is away, the node
/// then back without it: the message's own turn runs, as itself, never cut,
/// told to pick up or ended for that compaction; nor by its end coming
/// late; nor once its node was away past the wait a turn of its is given.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_while_a_lost_idle_compactions_node_is_away_runs_as_itself() {
    for (name, late_end, long) in [("pre-expiry-lost-message", false, false), ("pre-expiry-lost-message-late-end", true, false), ("pre-expiry-lost-message-long", false, true)] {
        let env: &[(&str, &str)] = if long { &[("PILL_HUB_NODE_AWAY_MS", "1500")] } else { &[] };
        let mut w = world_with(name, Some("idle"), json!({}), env).await;
        let thread = w.thread.clone();
        let (_, mut seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        seq += 1;
        let (before, started) = (w.row(), turns_started(&mut w));
        let mut w = w.away(Some("Where were we?"), Duration::from_millis(if long { 3_000 } else { 300 })).await;
        assert_eq!(w.row()["last_turn"], before["last_turn"], "{name}: nothing ended while it was away");
        let next = if late_end {
            seq += 2;
            turn_of_past_a_late_end(&mut w.node, &thread, seq - 2).await
        } else {
            turn_of(&mut w.node, &thread).await
        };
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {:?} {}", next.compact, next.message.text);
        assert!(!next.message.id.starts_with("again-"), "{name}: never a carry-on: {}", next.message.id);
        assert!(w.served(), "{name}: for the turn its message runs in");
        w.runs(&next, seq).await;
        let row = w.row();
        assert_eq!(row["last_turn"]["how"], "completed", "{name}: {row}");
        assert_eq!(turns_started(&mut w), started + 1, "{name}: one turn, the message's");
        no_turn_of(&mut w.node, &thread, Duration::from_millis(800)).await;
        assert!(w.queued().is_empty(), "{name}");
    }
}

/// An idle compaction whose start never came before its node went, and the
/// node back without it. Run whole meanwhile, its start and end coming
/// late: still the compaction's, no turn of the record's. Never begun: let
/// go a little after, so a turn the node begins by itself later is a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_idle_compaction_never_seen_begun_is_let_go_once_its_node_is_back() {
    for (name, ran_away) in [("pre-expiry-unbegun-ran", true), ("pre-expiry-unbegun", false)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        assert!(compact.compact.is_some());
        let (before, started) = (w.row(), turns_started(&mut w));
        w.gone().await;
        w.closed("with its node's link");
        w.returns().await;
        if ran_away {
            w.node.send(&NodeFrame::Entry(mark_piece(&thread, seq, pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }))).await;
            w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(900_000, 40_000)))).await;
            ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
            tokio::time::sleep(Duration::from_millis(500)).await;
            no_record_turn(&mut w, &before, started);
            continue;
        }
        let client = &mut w.client;
        wait("the compaction, let go", Duration::from_secs(15), || (client.thread(thread.as_str()).1["sent"].as_str().unwrap_or_default().is_empty()).then_some(()));
        no_record_turn(&mut w, &before, started);
        // Its harness wakes by itself: a turn of the record's.
        w.node.send(&NodeFrame::Entry(mark_piece(&thread, seq, pill_proto::wire::TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None }))).await;
        let client = &mut w.client;
        wait("a turn its node began", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
    }
}

/// A member's `thread.compact` an idle compaction carries is met once,
/// though a message attached to it meanwhile: neither that message's turn
/// nor the one after is compacted for it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_carried_ask_is_met_once_though_a_message_attached_meanwhile() {
    let mut w = world("pre-expiry-carried-attached", Some("idle"), json!({})).await;
    let thread = w.thread.clone();
    let (_, seq, _) = w.ran(900_000).await;
    w.client.done("thread.compact", json!({ "thread": thread, "handoff": "Branch wip/export; next: the CSV." }));
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(compact.compact.clone().expect("a compaction").instructions.unwrap_or_default().contains("wip/export"));
    w.client.done("workspace.set_idle_compact", json!({ "mode": "off" }));
    begun(&mut w.node, &thread, &compact, seq).await;
    w.send("Phase two");
    let client = &mut w.client;
    wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
    let two = turn_of(&mut w.node, &thread).await;
    assert!(two.compact.is_none() && two.message.text.contains("Phase two"), "{:?} {}", two.compact, two.message.text);
    w.runs(&two, seq + 2).await;
    w.send("Phase three");
    let three = turn_of(&mut w.node, &thread).await;
    assert!(three.compact.is_none() && three.message.text.contains("Phase three"), "never compacted for it again: {:?} {}", three.compact, three.message.text);
}

/// A `thread.compact` asked while an idle compaction runs is kept, as that
/// one was never told it: the next turn is compacted first with its handoff;
/// with a message attached to the running one, the turn after that one's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_compact_asked_during_an_idle_compaction_is_kept() {
    for (name, attached) in [("pre-expiry-asked-during", false), ("pre-expiry-asked-during-attached", true)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, mut seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        w.client.done("workspace.set_idle_compact", json!({ "mode": "off" }));
        begun(&mut w.node, &thread, &compact, seq).await;
        w.client.done("thread.compact", json!({ "thread": thread, "handoff": "Branch wip/export; next: the CSV." }));
        if attached {
            w.send("Phase two");
            let client = &mut w.client;
            wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
        }
        ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
        seq += 2;
        if attached {
            let two = turn_of(&mut w.node, &thread).await;
            assert!(two.compact.is_none() && two.message.text.contains("Phase two"), "{name}: never twice in one turn: {:?}", two.compact);
            seq = w.runs(&two, seq).await;
        }
        w.send("Phase three");
        let asked = turn_of(&mut w.node, &thread).await;
        let instructions = asked.compact.clone().unwrap_or_else(|| panic!("{name}: compacted first, as asked: {}", asked.message.text)).instructions.unwrap_or_default();
        assert!(instructions.contains("wip/export"), "{name}: {instructions}");
        begun(&mut w.node, &thread, &asked, seq).await;
        ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
        let three = turn_of(&mut w.node, &thread).await;
        assert!(three.compact.is_none() && three.message.text.contains("Phase three"), "{name}: {}", three.message.text);
    }
}

/// A standalone compaction a caller of its own asks for (as a wiki thread's
/// will be), the workspace's setting off: told that caller's instructions; a
/// member's `thread.compact` it was not told waits on; two in a row, nothing
/// written between, are two messages; and no pre-expiry one follows it for
/// the same turn once the setting is on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_standalone_compaction_asked_by_a_caller_leaves_the_members_ask_and_no_second_one() {
    let scratch = Scratch::new("pre-expiry-caller");
    let data = scratch.dir.join("hub");
    std::fs::create_dir_all(&data).unwrap();
    let mut config = pill_hub::Config::at(&data);
    (config.cold_boundary_ms, config.long_cache_ttl_ms, config.pre_expiry_lead_ms, config.progress_ms) = (COLD_MS as i64, LONG_MS as i64, Some(LEAD_MS as i64), 20);
    let clock = std::sync::Arc::new(pill_hub::SystemClock);
    let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
    let hub = pill_hub::Hub::start(config, clock).await.unwrap();
    let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
    let (node_id, key): (pill_proto::NodeId, _) = (pill_proto::IdGen::new().id(1), "the-key-this-node-was-given");
    client.done("node.pair", json!({ "id": node_id, "name": "the laptop", "public_key": pill_hub::keys::digest(key) }));
    let address = format!("ws://{}", hub.node_address());
    let mut w = world_on(scratch, None, client, address, (node_id.to_string(), key.to_owned()), None, json!({})).await;
    let thread = w.thread.clone();
    let (_, mut seq, _) = w.ran(900_000).await;
    w.client.done("thread.compact", json!({ "thread": thread, "handoff": "Branch wip/export; next: the CSV." }));
    let last = w.row()["last_turn"]["at"].as_i64().expect("its last turn's end");

    let mut sent = Vec::new();
    for told in ["Keep the page's plan.", "Keep the page's sources."] {
        hub.compact_standalone(&thread, last, Some(told.to_owned()));
        let compact = turn_of(&mut w.node, &thread).await;
        assert_eq!(compact.compact.clone().expect("a compaction").instructions.as_deref(), Some(told));
        begun(&mut w.node, &thread, &compact, seq).await;
        ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
        seq += 2;
        let client = &mut w.client;
        wait("it, over", SOON, || (client.thread(thread.as_str()).1["sent"].as_str().unwrap_or_default().is_empty()).then_some(()));
        sent.push(compact.message.id);
    }
    assert_ne!(sent[0], sent[1], "never one id for two");
    // One of an earlier turn does nothing.
    hub.compact_standalone(&thread, last - 1, None);
    w.client.done("workspace.set_idle_compact", json!({ "mode": "idle" }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS + 600)).await;

    w.send("Phase two");
    let asked = turn_of(&mut w.node, &thread).await;
    let instructions = asked.compact.clone().expect("the member's ask still waits").instructions.unwrap_or_default();
    assert!(instructions.contains("wip/export"), "{instructions}");

    // After a turn that failed none is sent, whoever asks: that turn is
    // carried on from what its node was handed last.
    w.client.done("workspace.set_idle_compact", json!({ "mode": "off" }));
    begun(&mut w.node, &thread, &asked, seq).await;
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
    let two = turn_of(&mut w.node, &thread).await;
    begun(&mut w.node, &thread, &two, seq + 2).await;
    ended_at(&mut w.node, &thread, seq + 3, TurnOutcome::Failed).await;
    let client = &mut w.client;
    let failed = wait("the failed end, in the record", SOON, || client.thread(thread.as_str()).0["last_turn"].as_object().filter(|last| last["how"] == "failed").and_then(|last| last["at"].as_i64()));
    hub.compact_standalone(&thread, failed, Some("Keep the page's plan.".into()));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS)).await;
    hub.stop().await;
}

/// How long after a wiki review's turn these hubs compact it.
const WIKI_AFTER_MS: u64 = 1_200;

/// A wiki review started by hand in `w`'s project: its thread, now `w`'s,
/// and its turn.
async fn wiki_review(w: &mut World) -> StartTurn {
    let project = w.row()["project"].clone();
    w.client.done("wiki.review_start", json!({ "project": project }));
    let turn = tokio::time::timeout(QUICK, w.node.until("the review's turn", |frame| if let HubFrame::StartTurn(turn) = frame { Some(turn.clone()) } else { None })).await.expect("in time");
    w.thread = turn.thread.clone();
    turn
}

/// `turn` of `w`'s thread run to its end (`how`), its context at `context`.
async fn runs_at(w: &mut World, turn: &StartTurn, seq: u64, context: u64, how: TurnOutcome) -> u64 {
    let thread = w.thread.clone();
    begun(&mut w.node, &thread, turn, seq).await;
    w.node.send(&NodeFrame::Context(ContextFrame { thread: thread.clone(), used: Some(context), limit: Some(1_000_000), at: now_ms() })).await;
    w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, EntryBody::Text { text: "Two pages rewritten.".into() }))).await;
    w.node.until("the reply, acknowledged", |frame| acked(frame, &thread, seq + 1)).await;
    let client = &mut w.client;
    wait("its context, in the record", SOON, || (used(&client.thread(thread.as_str()).0) == Some(context)).then_some(()));
    ended_at(&mut w.node, &thread, seq + 2, how).await;
    seq + 3
}

/// A wiki review's discussion, the workspace's idle compaction off: shortly
/// after its turn it is compacted standalone, told to keep a review's
/// checkpoint; once for that turn, no pre-expiry one following it with the
/// setting on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_reviews_discussion_is_compacted_once_while_warm() {
    let after = WIKI_AFTER_MS.to_string();
    for (name, mode) in [("wiki-warm-compact", None), ("wiki-warm-compact-idle", Some("idle"))] {
        let mut w = world_with(name, mode, json!({}), &[("PILL_HUB_WIKI_COMPACT_AFTER_MS", &after)]).await;
        let turn = wiki_review(&mut w).await;
        let seq = runs_at(&mut w, &turn, 1, 60_000, TurnOutcome::Completed).await;
        let ended = Instant::now();
        let thread = w.thread.clone();
        let compact = turn_of(&mut w.node, &thread).await;
        assert!(ended.elapsed() >= Duration::from_millis(WIKI_AFTER_MS - 300), "{name}: a message right after comes first: {:?}", ended.elapsed());
        let instructions = compact.compact.clone().unwrap_or_else(|| panic!("{name}: a compaction")).instructions.unwrap_or_default();
        assert!(instructions.contains("wiki-review checkpoint") && instructions.contains("still flagged"), "{name}: {instructions}");
        begun(&mut w.node, &thread, &compact, seq).await;
        w.node.send(&NodeFrame::Entry(piece(&thread, seq + 1, compaction(60_000, 8_000)))).await;
        ended_at(&mut w.node, &thread, seq + 2, TurnOutcome::Completed).await;
        no_turn_of(&mut w.node, &thread, Duration::from_millis(COLD_MS * 2)).await;
        assert_eq!(turns_started(&mut w), 1, "{name}: no turn of the record's");
    }
}

/// Under its mark, turned off, or its turn failed: never compacted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_reviews_discussion_not_worth_it_is_left_as_it_is() {
    let after = WIKI_AFTER_MS.to_string();
    for (name, set, context, how) in [
        ("wiki-warm-small", json!({}), 39_999, TurnOutcome::Completed),
        ("wiki-warm-off", json!({ "warm_compact": false }), 90_000, TurnOutcome::Completed),
        ("wiki-warm-over", json!({ "warm_compact_over": 100_000 }), 90_000, TurnOutcome::Completed),
        ("wiki-warm-failed", json!({}), 90_000, TurnOutcome::Failed),
    ] {
        let mut w = world_with(name, None, json!({}), &[("PILL_HUB_WIKI_COMPACT_AFTER_MS", &after)]).await;
        if set != json!({}) {
            let mut set = set;
            set["project"] = w.row()["project"].clone();
            w.client.done("wiki.review_schedule_set", set);
        }
        let turn = wiki_review(&mut w).await;
        runs_at(&mut w, &turn, 1, context, how).await;
        let thread = w.thread.clone();
        no_turn_of(&mut w.node, &thread, Duration::from_millis(WIKI_AFTER_MS * 2)).await;
    }
}

/// Turned off, its mark raised, or its role set to compact never while the
/// compaction it was asked for waits: never sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wiki_reviews_compaction_goes_by_its_settings_as_it_is_due() {
    // Long enough for a change to come first on a slow machine.
    const AFTER_MS: u64 = 4_000;
    let after = AFTER_MS.to_string();
    for (name, set, role) in [
        ("wiki-due-off", json!({ "warm_compact": false }), json!({})),
        ("wiki-due-over", json!({ "warm_compact_over": 100_000 }), json!({})),
        ("wiki-due-never", json!({}), json!({ "compact": "never" })),
    ] {
        let mut w = world_with(name, None, json!({}), &[("PILL_HUB_WIKI_COMPACT_AFTER_MS", &after)]).await;
        let turn = wiki_review(&mut w).await;
        runs_at(&mut w, &turn, 1, 60_000, TurnOutcome::Completed).await;
        let ended = Instant::now();
        let row = w.row();
        for (command, mut args, key) in [("wiki.review_schedule_set", set, "project"), ("role.update", role, "role")] {
            if args != json!({}) {
                args[key] = row[key].clone();
                w.client.done(command, args);
            }
        }
        assert!(ended.elapsed() < Duration::from_millis(AFTER_MS - 1_000), "{name}: the premise: changed before it is due");
        let thread = w.thread.clone();
        no_turn_of(&mut w.node, &thread, Duration::from_millis(AFTER_MS + 1_500)).await;
    }
}

/// A message to a wiki review's discussion before its compaction is due
/// runs first, as itself: the compaction asked for the turn before does
/// nothing, then or while it runs; the one after its own end does. Settled
/// before its time, it is never compacted.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_comes_to_a_wiki_review_first_goes_before_its_compaction() {
    let after = WIKI_AFTER_MS.to_string();
    let mut w = world_with("wiki-warm-race", None, json!({}), &[("PILL_HUB_WIKI_COMPACT_AFTER_MS", &after)]).await;
    let turn = wiki_review(&mut w).await;
    let seq = runs_at(&mut w, &turn, 1, 60_000, TurnOutcome::Completed).await;
    let thread = w.thread.clone();
    w.send("Look at the shipping page too");
    let next = turn_of(&mut w.node, &thread).await;
    assert!(next.compact.is_none() && next.message.text.contains("shipping page"), "{:?} {}", next.compact, next.message.text);
    begun(&mut w.node, &thread, &next, seq).await;
    no_turn_of(&mut w.node, &thread, Duration::from_millis(WIKI_AFTER_MS * 2)).await;
    ended_at(&mut w.node, &thread, seq + 1, TurnOutcome::Completed).await;
    let compact = turn_of(&mut w.node, &thread).await;
    assert!(compact.compact.is_some(), "after its own end: {}", compact.message.text);

    let mut w = world_with("wiki-warm-settled", None, json!({}), &[("PILL_HUB_WIKI_COMPACT_AFTER_MS", &after)]).await;
    let turn = wiki_review(&mut w).await;
    runs_at(&mut w, &turn, 1, 60_000, TurnOutcome::Completed).await;
    let thread = w.thread.clone();
    w.client.done("thread.archive", json!({ "thread": thread }));
    no_turn_of(&mut w.node, &thread, Duration::from_millis(WIKI_AFTER_MS * 2)).await;
}

/// The node of an idle compaction gone and staying away: the thread shows no
/// turn open for it, so a message to it, sent before the away wait is over,
/// after it, or attached to the compaction before its node even went, is
/// tried as any with no node is: its turn ends saying none was there, never
/// cut, its message still queued; and it runs, as itself, once the node is
/// back. So too where the hub was started again while the node was away: it
/// never sees that node go, and gives it its away wait from its own start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_to_a_thread_whose_compactions_node_stays_away_is_never_wedged() {
    let env = [("PILL_HUB_NODE_AWAY_MS", "1500"), ("PILL_HUB_NO_NODE_MS", "1000")];
    for (name, sent, restart) in [("attached", "attached", false), ("before", "before", false), ("after", "after", false), ("restart-attached", "attached", true), ("restart-before", "before", true), ("restart-after", "after", true)] {
        let mut w = world_with(&format!("pre-expiry-stays-away-{name}"), Some("idle"), json!({}), &env).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        let before = w.row();
        let message = json!({ "thread": thread, "text": "Where were we?" });
        if sent == "attached" {
            w.client.done("thread.send", message.clone());
            let client = &mut w.client;
            wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
            no_turn_of(&mut w.node, &thread, Duration::from_millis(300)).await;
        }
        let World { _scratch, mut hub, mut address, mut client, node, node_id, node_key, .. } = w;
        node.close().await;
        wait("the node, gone", SOON, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
        if restart {
            let hub = hub.as_mut().expect("a hub of its own to restart");
            hub.stop();
            hub.start_again();
            (client, address) = (hub.client(), hub.address());
            let view = client.thread(thread.as_str()).1;
            assert_eq!(view["turn_open"], true, "{name}: the premise, open as the hub last heard: {view}");
        }
        if sent == "after" {
            tokio::time::sleep(Duration::from_millis(2_500)).await;
            let (row, view) = client.thread(thread.as_str());
            assert_eq!(row["last_turn"], before["last_turn"], "{name}: nothing of the thread's ended: {row}");
            assert_eq!((&view["turn_open"], &view["outcome"]), (&json!(false), &json!("completed")), "{name}: no turn left open: {view}");
        }
        if sent != "attached" {
            client.done("thread.send", message);
        }
        let row = wait(&format!("{name}: its turn, ended with no node"), Duration::from_secs(20), || {
            let row = client.thread(thread.as_str()).0;
            (row["state"] != "running" && row["last_turn"] != before["last_turn"]).then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "failed", "{name}: {row}");
        assert!(!row["last_turn"]["reason"].as_str().unwrap_or_default().contains("could not be reached"), "{name}: never cut with its node: {row}");
        assert_eq!(row["queued"][0]["text"], "Where were we?", "{name}: still to be run: {row}");

        let mut node = match StandIn::hello_full(&address, &node_id, &node_key, Some(&[]), false, FEATURES).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed again: {why}"),
        };
        let next = turn_of(&mut node, &thread).await;
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {:?} {}", next.compact, next.message.text);
        assert!(!next.message.id.starts_with("again-"), "{name}: never a carry-on: {}", next.message.id);
    }
}

/// A message attached to an idle compaction before its node went, the node
/// then back without it: its turn never ran there, so it runs its message as
/// itself, in the same turn, never cut, charged a crash or told to pick up;
/// nor is it ended by the compaction's end coming late.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_attached_to_a_compaction_lost_with_its_node_runs_as_itself() {
    // The late end is written on either side of the mark of its cut: several
    // times over, so both are met.
    for (name, late_end) in [("pre-expiry-attached-lost", false), ("pre-expiry-attached-lost-late-1", true), ("pre-expiry-attached-lost-late-2", true), ("pre-expiry-attached-lost-late-3", true), ("pre-expiry-attached-lost-late-4", true)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, mut seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        w.says(LiveState::Running, seq).await;
        seq += 1;
        let started = turns_started(&mut w);
        w.send("Where were we?");
        let client = &mut w.client;
        let turn = wait("the record's turn, started", SOON, || client.thread(thread.as_str()).0["turn"].as_str().map(str::to_owned));
        no_turn_of(&mut w.node, &thread, Duration::from_millis(300)).await;
        let mut w = w.away(None, Duration::from_millis(300)).await;
        let next = if late_end {
            seq += 2;
            turn_of_past_a_late_end(&mut w.node, &thread, seq - 2).await
        } else {
            turn_of(&mut w.node, &thread).await
        };
        assert!(next.compact.is_none() && next.message.text.contains("Where were we?"), "{name}: {:?} {}", next.compact, next.message.text);
        assert!(!next.message.id.starts_with("again-"), "{name}: never a carry-on: {}", next.message.id);
        assert!(w.served(), "{name}: for the turn its message runs in");
        assert_eq!(w.view()["outcome"], "completed", "{name}: nothing interrupted");
        w.runs(&next, seq).await;
        let row = w.row();
        assert_eq!((row["last_turn"]["turn"].as_str(), row["last_turn"]["how"].as_str()), (Some(turn.as_str()), Some("completed")), "{name}: the same turn: {row}");
        assert_eq!(turns_started(&mut w), started + 1, "{name}: one turn, the message's");
        no_turn_of(&mut w.node, &thread, Duration::from_millis(800)).await;
    }
}

/// A turn a member stopped while it waited behind an idle compaction, that
/// compaction then lost with its node: it ends stopped, its message let go,
/// and never runs, stopped before its node went or while it was away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_stopped_behind_a_compaction_lost_with_its_node_never_runs() {
    for (name, stopped_away) in [("pre-expiry-lost-stopped", false), ("pre-expiry-lost-stopped-away", true)] {
        let mut w = world(name, Some("idle"), json!({})).await;
        let thread = w.thread.clone();
        let (_, seq, _) = w.ran(900_000).await;
        let compact = turn_of(&mut w.node, &thread).await;
        begun(&mut w.node, &thread, &compact, seq).await;
        if !stopped_away {
            w.send("Where were we?");
            let client = &mut w.client;
            wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
            w.client.done("thread.interrupt", json!({ "thread": thread }));
            stop_of(&mut w.node, &thread).await;
        }
        w.node.close().await;
        let client = &mut w.client;
        wait("the node, gone", SOON, || (client.get("nodes", json!({}))["nodes"][0]["connected"] == false).then_some(()));
        if stopped_away {
            client.done("thread.send", json!({ "thread": thread, "text": "Where were we?" }));
            wait("the record's turn, started", SOON, || (client.thread(thread.as_str()).0["state"] == "running").then_some(()));
            client.done("thread.interrupt", json!({ "thread": thread }));
        }
        w.node = match StandIn::hello_full(&w.address, &w.node_id, &w.node_key, Some(&[]), false, FEATURES).await {
            Greeted::Welcomed(node, _) => node,
            Greeted::Refused(why) => panic!("not welcomed again: {why}"),
        };
        let client = &mut w.client;
        let row = wait("the turn, ended", SOON, || {
            let row = client.thread(thread.as_str()).0;
            (row["state"] != "running").then_some(row)
        });
        assert_eq!(row["last_turn"]["how"], "interrupted", "{name}: {row}");
        assert!(w.queued().is_empty(), "{name}: its message is let go");
        no_turn_of(&mut w.node, &thread, Duration::from_millis(1_500)).await;
    }
}
