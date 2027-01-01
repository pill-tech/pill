//! A message that comes in on a line while its thread's turn runs is
//! steered into that turn, never queued behind it: on any line, a plugin
//! pill ships or one a member installed himself, from the owner or from a
//! contact. The turn is told where it came from and how to answer, with its
//! id where it may react to it, and its files described once; the line is
//! shown it was read, once, and no typing (the turn is under way). One that
//! does not reach its turn is not lost: it waits in the thread's queue as a
//! message from that line, right behind what runs first, and the turn that
//! takes it shows typing, never a second read receipt.
//!
//! The hub runs in this process, so what a line brings in (a photo among
//! it) is given to the record as the hub's plugin host would. The line's
//! plugin is the legacy webhook fixture
//! (`crates/plugin/tests/fixtures/webhook-channel`) installed from
//! a folder under a member's own id (`dev.user.custom-chat`), declaring
//! reactions and read receipts 1:1, with its `send` writing down all it was
//! asked to send in its own data folder. It needs `node` on the machine, as
//! the plugin crate's tests do.
//!
//! Run with `cargo test -p pill-hub --test channels channel_steer::`.

use crate::common;

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, SystemClock};
use pill_plugin::manifest::Package;
use pill_proto::command::{ChannelReceived, ModelStateSet, ThreadText};
use pill_proto::transcript::MessageFrom;
use pill_proto::wire::{Applied, HubFrame, NodeFrame, ReadAttachment, StartTurn, Steer, ToolCallFrame, ToolResult, TurnMark, TurnOutcome};
use pill_proto::{Actor, AttachmentMeta, ChannelAddress, Command, Envelope, ModelState, PluginSource, ThreadId};
use serde_json::{json, Value};

const SECRET: &str = "a-webhook-secret";
const LINE: &str = "My chat";
const PATH: &str = "/hooks/My%20chat";
const MODEL: &str = "a-model";
const PLUGIN: &str = "dev.user.custom-chat";
const KEY: &str = "the-key-this-node-was-given";
const QUICK: Duration = Duration::from_secs(30);

/// The legacy webhook fixture, copied, under the member's own id: reactions and read
/// receipts declared 1:1, and each send written down in `sent.jsonl`.
fn package(dir: &Path) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin/tests/fixtures/webhook-channel");
    let to = dir.join("custom-chat");
    std::fs::create_dir_all(&to).unwrap();
    std::fs::copy(from.join("icon.svg"), to.join("icon.svg")).unwrap();
    let main = std::fs::read_to_string(from.join("main.mjs")).unwrap();
    let patched = main
        .replacen("import { createWriteStream,", "import { appendFileSync, createWriteStream,", 1)
        .replacen(
            "    const target = conversation?.kind === \"group\" ? conversation.key : to.address;",
            "    appendFileSync(`${config.data_dir}/sent.jsonl`, JSON.stringify({ to, parts, reply_to: reply_to ?? null }) + \"\\n\");\n    const target = conversation?.kind === \"group\" ? conversation.key : to.address;",
            1,
        )
        .replacen(
            "      } else {\n        throw new Failure(-32601, `this channel does not send ${part.kind}`);",
            "      } else if (part.kind === \"reaction\" || part.kind === \"read_receipt\") {\n        // Written down above.\n      } else {\n        throw new Failure(-32601, `this channel does not send ${part.kind}`);",
            1,
        );
    for patch in ["appendFileSync, createWriteStream", "sent.jsonl", "part.kind === \"reaction\""] {
        assert!(patched.contains(patch), "the fixture was patched: {patch}");
    }
    std::fs::write(to.join("main.mjs"), patched).unwrap();
    let mut manifest: Value = serde_json::from_str(&std::fs::read_to_string(from.join("pill-plugin.json")).unwrap()).unwrap();
    manifest["id"] = json!(PLUGIN);
    manifest["name"] = json!("Custom chat");
    for field in manifest["auth"].as_array_mut().unwrap() {
        if field["kind"] == "webhook_secret" {
            field["verify"] = json!({ "header": "x-secret", "scheme": "equals" });
        }
    }
    let caps = &mut manifest["capabilities"];
    for part in ["reaction", "read_receipt"] {
        caps["send"].as_array_mut().unwrap().push(json!(part));
        caps["features"]["direct"].as_array_mut().unwrap().push(json!(part));
    }
    std::fs::write(to.join("pill-plugin.json"), manifest.to_string()).unwrap();
    to
}

/// A hub in this process with the member's own line on it (his assistant
/// line), Dana a contact there, and a node.
struct Line {
    scratch: Scratch,
    config: Config,
    hub: Hub,
    client: Client,
    /// The node, while it is connected.
    node: Option<StandIn>,
    node_id: String,
    owner: String,
    /// The owner's assistant thread.
    home: ThreadId,
    /// The hub's data folder: the line's plugin writes down there what it
    /// was asked to send.
    data: PathBuf,
    /// How many commands were given to the record here, for their ids.
    said: usize,
}

impl Line {
    async fn open(name: &str, tune: impl FnOnce(&mut Config), features: &[&str]) -> Line {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(SystemClock);
        let mut config = Config::at(&data);
        config.tick_ms = 50;
        config.hooks = Some("127.0.0.1:0".into());
        config.hooks_url = Some("https://hub.example".into());
        config.harness = Some("a-harness".into());
        config.node_away_ms = 600_000;
        tune(&mut config);
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap().to_string();
        let hub = Hub::start(config.clone(), clock).await.unwrap();
        let mut client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        client.harness("a-harness");
        let node_id = pill_proto::IdGen::new().id::<pill_proto::NodeId>(1).to_string();
        client.done("node.pair", json!({ "id": node_id, "name": "the machine", "public_key": pill_hub::keys::digest(KEY) }));
        client.get("secret", json!({ "name": "custom/token", "value": "a-token" }));
        client.get("secret", json!({ "name": "custom/webhook", "value": SECRET }));
        let dir = package(&scratch.dir);
        let install = pill_hub::channels::install_of(&Package::open(&dir).unwrap(), PluginSource::File { path: dir.display().to_string() }).unwrap();
        assert_eq!(install.id, PLUGIN);
        client.done("plugin.install", serde_json::to_value(&install).unwrap());
        client.done(
            "channel.add",
            json!({
                "name": LINE,
                "plugin": PLUGIN,
                "assistant": true,
                "member_address": { "kind": "username", "address": "@owner" },
                "secrets": [{ "name": "token", "secret_ref": "custom/token" }, { "name": "webhook", "secret_ref": "custom/webhook" }]
            }),
        );
        client.created("contact.add", json!({ "name": "Dana", "addresses": [{ "channel": LINE, "address": "@dana", "kind": "username" }] }));
        running(&data);
        let node = Some(welcome(&hub, &node_id, None, features).await);
        let home = client.get("rows", json!({ "kind": "workspace" }))[0]["row"]["assistant_thread"].as_str().unwrap().parse().unwrap();
        Line { scratch, config, hub, client, node, node_id, owner, home, data, said: 0 }
    }

    fn node(&mut self) -> &mut StandIn {
        self.node.as_mut().expect("the node, connected")
    }

    /// The node's connection drops.
    async fn away(&mut self) {
        if let Some(node) = self.node.take() {
            node.close().await;
        }
    }

    /// The node comes back with `live` turns (none: every turn it held is
    /// gone), reading the hub's own steers.
    async fn back(&mut self, live: &[ThreadId]) {
        self.back_with(live, &["durable_steer"]).await;
    }

    /// [`Line::back`], the node saying it speaks `features`.
    async fn back_with(&mut self, live: &[ThreadId], features: &[&str]) {
        self.away().await;
        self.node = Some(welcome(&self.hub, &self.node_id, Some(live), features).await);
    }

    /// What the line brings in, given to the record as its plugin host does.
    async fn says(&mut self, from: &str, id: &str, text: &str, files: Vec<AttachmentMeta>) {
        let mut came = ChannelReceived::text(LINE, ChannelAddress { kind: "username".into(), address: from.into() }, text, now_ms());
        came.id = Some(id.into());
        came.attachments = files;
        self.said += 1;
        let key = format!("line-{}-{id}", self.said);
        self.hub.record.apply(Envelope::new(key.as_str(), Actor::Hub, Command::HubChannelReceived(came))).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"));
    }

    /// The owner's assistant runs on a model no account of the hub's serves,
    /// so its state is what the test says alone ([`Line::model_is`]).
    async fn on_a_model(&mut self) {
        self.client.done("model.add", json!({ "name": MODEL, "names": { "harnesses": [{ "harness": "a-harness", "name": MODEL }] } }));
        self.model_is(ModelState::Up).await;
        self.client.done("thread.handoff", json!({ "thread": self.home, "model": MODEL, "harness": "a-harness" }));
    }

    /// The model's state, as the hub finds it. A turn held after a limit is
    /// not run again while its model is limited, however long its own wait
    /// ([`held_by_its_model`]) is over, and is once the model is up: so what
    /// a test sends in between always finds the turn held.
    async fn model_is(&mut self, state: ModelState) {
        self.said += 1;
        let set = Command::HubModelState(ModelStateSet { model: MODEL.into(), state });
        self.hub.record.apply(Envelope::new(format!("model-{}", self.said), Actor::Hub, set)).await.unwrap_or_else(|why| panic!("the model's state was refused: {why:?}"));
    }

    /// Its model is at a limit that outlasts any test.
    async fn model_limited(&mut self) {
        self.model_is(ModelState::Limited { until: Some(now_ms() + 3_600_000) }).await;
    }

    /// The turn that ended at `seq` is held, and waits on its limited model:
    /// its own short wait ([`held_by_its_model`]) is over and was put off,
    /// past a minute, as its model is limited. Before that, a slow hub could
    /// find the model up again as that wait ends, and run the turn again
    /// before it read what the test sent in between.
    fn held_by_its_limit(&mut self, thread: &ThreadId, seq: u64) {
        let client = &mut self.client;
        wait("the turn held at its end, waiting on its limited model", SOON, || {
            let retry = &client.thread(thread.as_str()).1["retry"];
            (retry["seq"] == seq && retry["until"].as_i64().is_some_and(|until| until > now_ms() + 60_000)).then_some(())
        });
        assert_eq!(client.thread(thread.as_str()).0["state"], "running", "held");
    }

    /// The hub stops and starts again on the same data, and the node with
    /// `live` turns comes back to it.
    async fn restart(self, live: &[ThreadId]) -> Line {
        self.restart_saying(Some(live)).await
    }

    /// [`Line::restart`], the node saying what is live or not (`None`: a
    /// node that says nothing of it, taken to hold no live turn, so no
    /// steer kept for a turn is sent to it again).
    async fn restart_saying(self, live: Option<&[ThreadId]>) -> Line {
        self.stop().await.start_saying(live, &["durable_steer"]).await
    }

    /// Waits until the hub has taken its node's answer to every order it
    /// sent: one it stops without is sent again, as it must be.
    fn answered(&self) {
        let orders = pill_hub::orders::PendingOrders::open(&self.config.transcripts_path()).unwrap();
        wait("every order, answered", SOON, || (orders.count() == 0).then_some(()));
    }

    /// The hub stops (its node's connection with it); its record and
    /// transcripts stay, to be written as no hub runs.
    async fn stop(self) -> Stopped {
        let Line { scratch, config, hub, client, node, node_id, owner, home, data, said } = self;
        if let Some(node) = node {
            node.close().await;
        }
        drop(client);
        hub.stop().await;
        Stopped { scratch, config, node_id, owner, home, data, said }
    }
}

/// A [`Line`] whose hub is stopped.
struct Stopped {
    scratch: Scratch,
    config: Config,
    node_id: String,
    owner: String,
    home: ThreadId,
    data: PathBuf,
    said: usize,
}

impl Stopped {
    /// `command` given to the record as no hub runs: what a hub took into
    /// its record just before it stopped, before its runner heard of it.
    fn apply(&mut self, key: &str, command: Command) {
        use pill_record::RecordStore as _;
        let mut store = pill_record::SqliteStore::open(self.config.record_path()).unwrap();
        store.apply(&Envelope::new(key, Actor::Hub, command), now_ms()).unwrap_or_else(|why| panic!("{key} was refused: {why:?}"));
    }

    /// What the line brings in, taken into the record as no hub runs.
    fn says(&mut self, from: &str, id: &str, text: &str) {
        let mut came = ChannelReceived::text(LINE, ChannelAddress { kind: "username".into(), address: from.into() }, text, now_ms());
        came.id = Some(id.into());
        self.said += 1;
        let key = format!("line-{}-{id}", self.said);
        self.apply(&key, Command::HubChannelReceived(came));
    }

    /// The message ids of the record's steers, oldest first.
    fn steered(&self) -> Vec<String> {
        let store = pill_record::SqliteStore::open(self.config.record_path()).unwrap();
        store.events_of_kind_after(pill_proto::EventKind::ThreadSteered, 0, 10_000).unwrap().iter().map(|event| event.detail["message"].as_str().unwrap().to_owned()).collect()
    }

    /// The orders the hub keeps for its nodes, on disk.
    fn orders(&self) -> pill_hub::orders::PendingOrders {
        pill_hub::orders::PendingOrders::open(&self.config.transcripts_path()).unwrap()
    }

    /// The hub starts again; nothing connects yet.
    async fn start_alone(self) -> Line {
        let Stopped { scratch, config, node_id, owner, home, data, said } = self;
        let hub = Hub::start(config.clone(), Arc::new(SystemClock)).await.unwrap();
        let client = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner, "key": hub.keys.local_key() }));
        running(&data);
        Line { scratch, config, hub, client, node: None, node_id, owner, home, data, said }
    }

    /// The hub starts again, and the node with `live` turns comes back to
    /// it, saying it speaks `features`.
    async fn start(self, live: &[ThreadId], features: &[&str]) -> Line {
        self.start_saying(Some(live), features).await
    }

    /// [`Stopped::start`], the node saying what is live or not.
    async fn start_saying(self, live: Option<&[ThreadId]>, features: &[&str]) -> Line {
        let mut line = self.start_alone().await;
        line.node = Some(welcome(&line.hub, &line.node_id, live, features).await);
        line
    }
}

/// A held turn's own wait is short: how long it is held is its model's
/// state alone ([`Line::model_is`]).
fn held_by_its_model(config: &mut Config) {
    config.retry_ms = 300;
    config.retry_least_ms = 300;
}

async fn welcome(hub: &Hub, node_id: &str, live: Option<&[ThreadId]>, features: &[&str]) -> StandIn {
    match StandIn::hello_full(&format!("ws://{}", hub.node_address()), node_id, KEY, live, false, features).await {
        Greeted::Welcomed(node, _) => node,
        Greeted::Refused(why) => panic!("not welcomed: {why}"),
    }
}

/// The line's plugin runs: its webhook answers a wrong secret.
fn running(data: &Path) {
    let hooks = wait("the webhook listener", SOON, || std::fs::read_to_string(data.join(pill_hub::HOOKS_ADDRESS_FILE)).ok());
    wait("the channel, running", SOON, || {
        let mut stream = std::net::TcpStream::connect(&hooks).ok()?;
        let request = format!("POST {PATH} HTTP/1.1\r\nHost: {hooks}\r\nx-secret: not-it\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
        stream.write_all(request.as_bytes()).ok()?;
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer.contains(" 401 ").then_some(())
    });
}

/// The parts of a kind the plugin was asked to send: to whom, and the part.
fn parts_of(data: &Path, kind: &str) -> Vec<(String, Value)> {
    let Ok(folders) = std::fs::read_dir(data.join("channels")) else { return Vec::new() };
    let mut out = Vec::new();
    for folder in folders.flatten() {
        let Ok(lines) = std::fs::read_to_string(folder.path().join("sent.jsonl")) else { continue };
        for send in lines.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()) {
            let to = send["to"]["address"].as_str().unwrap_or_default().to_owned();
            out.extend(send["parts"].as_array().cloned().unwrap_or_default().into_iter().filter(|part| part["kind"] == kind).map(|part| (to.clone(), part)));
        }
    }
    out
}

/// The read receipts the line was asked to show for message `id`.
fn reads_of(data: &Path, id: &str) -> usize {
    parts_of(data, "read_receipt").iter().filter(|(_, part)| part["to"] == id).count()
}

/// The typing the line was asked to show to `who`.
fn typing_to(data: &Path, who: &str) -> usize {
    parts_of(data, "typing").iter().filter(|(to, _)| to == who).count()
}

fn picture(id: &str) -> AttachmentMeta {
    AttachmentMeta { pages: None, encrypted: false,
        id: id.parse().unwrap(),
        sha256: "ab".repeat(32),
        size: 2048,
        mime: "image/png".into(),
        declared_mime: None,
        name: "photo.png".into(),
        class: pill_proto::AttachmentClass::Image,
        dims: Some((8, 8)),
        runs_at: None,
        path: "/uploads/photo.png".into(),
        derivatives: Vec::new(),
    }
}

async fn turn_for(node: &mut StandIn, thread: Option<&ThreadId>, what: &str) -> StartTurn {
    tokio::time::timeout(
        QUICK,
        node.until(what, |frame| match frame {
            HubFrame::StartTurn(turn) if thread.is_none_or(|thread| &turn.thread == thread) => Some(turn.clone()),
            _ => None,
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("{what}, in time"))
}

/// The steer into `thread` that says `words` (others, such as an ask's
/// answer steered in meanwhile, are passed over).
async fn steer_for(node: &mut StandIn, thread: &ThreadId, words: &str, what: &str) -> Steer {
    tokio::time::timeout(
        QUICK,
        node.until(what, |frame| match frame {
            HubFrame::Steer(steer) if &steer.thread == thread && (steer.message.text.contains(words) || steer.message.attachment_notes.as_deref().is_some_and(|notes| notes.contains(words))) => Some(steer.clone()),
            HubFrame::StartTurn(turn) if &turn.thread == thread => panic!("{what}: a turn was started instead: {}", turn.message.text),
            _ => None,
        }),
    )
    .await
    .unwrap_or_else(|_| panic!("{what}, in time"))
}

/// No steer for `thread` reaches the node for a while.
async fn no_steer(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let seen = tokio::time::timeout(
        within,
        node.until("no steer", |frame| match frame {
            HubFrame::Steer(steer) if &steer.thread == thread => Some(steer.message.text.clone()),
            _ => None,
        }),
    )
    .await;
    assert!(seen.is_err(), "a steer reached the node: {seen:?}");
}

async fn begun(node: &mut StandIn, thread: &ThreadId, turn: &StartTurn, seq: u64) {
    node.applied(&turn.id).await;
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
}

async fn over(node: &mut StandIn, thread: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, ended(TurnOutcome::Completed)))).await;
    node.until("the end, acknowledged", |frame| acked(frame, thread, seq)).await;
}

fn queued(client: &mut Client, thread: &ThreadId) -> Vec<Value> {
    client.thread(thread.as_str()).0["queued"].as_array().cloned().unwrap_or_default()
}

fn result_of(frame: &HubFrame) -> Option<ToolResult> {
    match frame {
        HubFrame::ToolResult(result) => Some(result.clone()),
        _ => None,
    }
}

fn call(call: &str, thread: &ThreadId, tool: &str, arguments: Value) -> NodeFrame {
    NodeFrame::ToolCall(ToolCallFrame { call: call.into(), thread: thread.clone(), tool: tool.into(), arguments, at: now_ms() })
}

async fn answer(node: &mut StandIn, frame: NodeFrame) -> ToolResult {
    node.send(&frame).await;
    node.until("the tool's result", result_of).await
}

/// The thread writes to Dana by name; the member's first yes is `always`.
async fn writes_to_dana(line: &mut Line, thread: &ThreadId, n: usize) {
    let send = json!({ "to": "Dana", "messages": [format!("Are you coming? ({n})")] });
    let asked = answer(line.node(), call(&format!("d-{n}"), thread, "channel_send", send.clone())).await;
    let content: Value = serde_json::from_str(&asked.content).unwrap();
    if content["output"]["kind"] == "raised" {
        let ask = content["output"]["ask"]["id"].as_str().unwrap().to_owned();
        line.client.done("ask.answer", json!({ "ask": ask, "part": "send", "value": { "kind": "always", "limits": {} }, "through": "the app" }));
        let went = answer(line.node(), call(&format!("d-{n}-again"), thread, "channel_send", send)).await;
        assert_eq!(went.error, None, "{went:?}");
    } else {
        assert_eq!(asked.error, None, "{asked:?}");
    }
}

/// A stranger writes, the owner lets them in as Trusted, run on the node:
/// their conversation's first turn runs.
async fn trusted_conversation(line: &mut Line, who: &str, first: &str) -> (ThreadId, StartTurn) {
    line.says(who, "s-1", first, Vec::new()).await;
    let request = wait("the stranger, held", SOON, || {
        line.client.get("rows", json!({ "kind": "assistant_request" })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).find(|row| row["from"]["address"] == who)
    });
    line.client.done(
        "assistant.contact.approve",
        json!({ "request": request["id"], "access": { "tier": "trusted" }, "runs_at": format!("node:{}", line.node_id), "name": "Eve" }),
    );
    let turn = turn_for(line.node(), None, "their conversation's turn").await;
    assert_ne!(turn.thread, line.home, "their own conversation");
    assert_eq!(turn.keep_warm, pill_proto::wire::KeepWarm::Pinned, "a contact's conversation stays warm on its node");
    assert_eq!(turn.idle_priority, pill_proto::wire::IdlePriority::Normal, "a contact's conversation is not background work");
    let talk = turn.thread.clone();
    begun(line.node(), &talk, &turn, 1).await;
    (talk, turn)
}

/// The owner on his own line while his turn runs: steered in at once, as
/// his, durable, told where it came from and its id; read, never typing,
/// never queued as well. A photo with no words is steered too, described
/// once. Dana's answer to his assistant is steered as hers, and one the
/// node's line lost is sent again under its frame id, never read twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owners_and_a_contacts_line_messages_steer_the_running_turn() {
    let mut line = Line::open("steer-owner", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    assert_eq!(first.keep_warm, pill_proto::wire::KeepWarm::Primary, "the owner's assistant thread stays warmest on its node");
    assert_eq!(first.idle_priority, pill_proto::wire::IdlePriority::Normal, "the owner's assistant is not background work");
    wait("typing for his first message", SOON, || (typing_to(&line.data, "@owner") == 1).then_some(()));
    begun(line.node(), &home, &first, 1).await;

    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "dentist", "his second message, steered").await;
    assert!(matches!(&steer.message.from, MessageFrom::Member { .. }), "{:?}", steer.message.from);
    assert_eq!((steer.ephemeral, steer.message.text.as_str()), (Some(false), "And book the dentist"));
    let context = steer.message.context.clone().expect("the line it came in on, said");
    assert!(context.contains(&format!("[Incoming message on {LINE}")) && context.contains("channel_send") && context.contains("[id: m2]"), "{context}");
    wait("his second message, read", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));
    assert!(queued(&mut line.client, &home).iter().all(|m| m["text"] != "And book the dentist"), "never queued as well");
    line.node().applied(&steer.id).await;

    // A photo alone: its words are its one descriptor; no file of it is
    // baked in twice.
    line.says("@owner", "m3", "", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB1")]).await;
    let photo = steer_for(line.node(), &home, "att_01ARZ3NDEKTSV4RRFFQ69G5FB1", "his photo, steered").await;
    assert_eq!(photo.message.text.matches("[Attachment att_01ARZ3NDEKTSV4RRFFQ69G5FB1").count(), 1, "{}", photo.message.text);
    assert!(photo.message.text.starts_with("[Attachment"), "no words of its own: {}", photo.message.text);
    assert!(photo.message.attachments.is_empty(), "a model that takes text alone: described, never sent natively");
    assert_eq!(photo.message.staged.iter().map(|file| file.id.to_string()).collect::<Vec<_>>(), ["att_01ARZ3NDEKTSV4RRFFQ69G5FB1"], "copied onto the turn's node first");
    assert!(photo.message.context.as_deref().is_some_and(|c| c.contains("[id: m3]")));
    line.node().applied(&photo.id).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(typing_to(&line.data, "@owner"), 1, "no typing for a turn already under way");

    // His assistant writes to Dana; her answer is steered in as hers, told
    // to answer her by name, as his thread still answers him.
    writes_to_dana(&mut line, &home, 1).await;
    line.says("@dana", "d1", "Running late", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "Running late", "her answer, steered").await;
    assert_eq!(steer.message.from, MessageFrom::Thread { thread: home.clone() }, "the hub's own: handed back if it misses its turn");
    let context = steer.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from Dana on {LINE}")) && context.contains("name them in `to`") && context.contains("[id: d1]"), "{context}");
    wait("her answer, read", SOON, || (reads_of(&line.data, "d1") == 1).then_some(()));
    assert_eq!(line.client.thread(home.as_str()).0["reply_on"]["to"]["address"], "@owner", "his thread still answers him");

    // The node's line drops before it answered: the same frame again, and
    // her line is not shown it was read twice.
    line.back(std::slice::from_ref(&home)).await;
    let again = steer_for(line.node(), &home, "Running late", "her steer, sent again").await;
    assert_eq!(again.id, steer.id, "the same frame");
    line.node().send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    assert_eq!(reads_of(&line.data, "d1"), 1, "read once");
}

/// Someone outside is never the system, even to a node that reads system
/// messages (`system_message`): their first message and their steer are
/// told as from their conversation itself, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_messages_are_never_the_systems_on_a_node_that_reads_system_messages() {
    let mut line = Line::open("steer-contact-system", |_| {}, &["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE]).await;
    let (talk, turn) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    assert_eq!(turn.message.from, MessageFrom::Thread { thread: talk.clone() }, "her first message");
    line.says("@eve", "e2", "Or dinner", Vec::new()).await;
    let steer = steer_for(line.node(), &talk, "Or dinner", "her second message, steered").await;
    assert_eq!((steer.message.from.clone(), steer.ephemeral), (MessageFrom::Thread { thread: talk.clone() }, Some(false)));
    assert!(!matches!(steer.message.from, MessageFrom::System { .. }));
}

/// A contact's message the node could not give their running conversation
/// (its turn had ended) is not lost: it starts their next turn, said once,
/// told where it came from with its id, typing shown, and never read twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_steer_the_node_turned_down_starts_their_next_turn_read_once() {
    let mut line = Line::open("steer-refused", |_| {}, &["durable_steer"]).await;
    let (talk, _) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    let typing = typing_to(&line.data, "@eve");
    line.says("@eve", "e2", "Or dinner", Vec::new()).await;
    let steer = steer_for(line.node(), &talk, "Or dinner", "her second message, steered").await;
    assert_eq!((steer.message.from.clone(), steer.ephemeral), (MessageFrom::Thread { thread: talk.clone() }, Some(false)));
    wait("her second message, read", SOON, || (reads_of(&line.data, "e2") == 1).then_some(()));

    line.node().send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into has ended".into()), stopped: false, rotated: false })).await;
    over(line.node(), &talk, 2).await;
    let next = turn_for(line.node(), Some(&talk), "her next turn, with it").await;
    assert_eq!(next.message.text, "Or dinner", "said once, as written");
    let context = next.message.context.clone().expect("the line it came in on, said");
    assert!(context.contains(&format!("[Incoming message from Eve on {LINE}")) && context.contains("[id: e2]"), "{context}");
    wait("typing as her next turn starts", SOON, || (typing_to(&line.data, "@eve") > typing).then_some(()));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "e2"), 1, "read once, when it was steered");
    let notices = line.client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(!notices.contains("did not reach it"), "nobody sent anything in the app: {notices}");
}

/// Bug 1 M1 follow-up (Step 4, M1): a contact's message steered into their
/// running conversation on a connected node, unanswered when the owner
/// archives the conversation, stays kept for the node's answer (the node
/// still runs it and answers in order before it archives it): no notice
/// yet. Handed back after the archive, nothing takes it: the owner is told
/// in plain words it was not delivered, never that it waits for a next
/// message, and it never waits in the archived conversation's queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_steer_handed_back_after_their_conversation_is_archived_is_told_as_not_delivered() {
    let mut line = Line::open("steer-archived-handed-back", |_| {}, SENT_AGAIN).await;
    let (talk, _) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    line.says("@eve", "e2", "Or dinner", Vec::new()).await;
    let steer = steer_for(line.node(), &talk, "Or dinner", "her second message, steered").await;
    assert_eq!(steer.ephemeral, Some(false), "durable");

    line.client.done("thread.archive", json!({ "thread": talk }));
    let told = |client: &mut Client| -> Vec<String> {
        let notices = client.get("rows", json!({ "kind": "notice" }));
        notices.as_array().cloned().unwrap_or_default().iter().filter(|n| n["row"]["thread"] == talk.as_str()).filter_map(|n| n["row"]["text"].as_str().map(str::to_owned)).collect()
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    let before = told(&mut line.client);
    assert!(!before.iter().any(|text| text.contains("before the thread was archived")), "told before its node answered: {before:?}");

    line.node().send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into has ended".into()), stopped: false, rotated: false })).await;
    let said = wait("the owner, told it was not delivered", SOON, || {
        let said = told(&mut line.client);
        said.iter().any(|text| text.contains("before the thread was archived")).then_some(said)
    });
    assert!(said.iter().any(|text| text == &format!("A message sent into a turn of thread {talk} did not reach it before the thread was archived; it was not delivered.")), "{said:?}");
    assert!(!said.iter().any(|text| text.contains("may not have reached it")), "its node answered: {said:?}");
    assert!(!said.iter().any(|text| text.contains("the thread's next message")), "told it waits for a next message: {said:?}");
    assert!(!queued(&mut line.client, &talk).iter().any(|m| m["text"] == "Or dinner"), "waits in the archived conversation's queue");
    no_turn(line.node(), &talk, Duration::from_millis(1_000)).await;
}

/// A node from before durable steers would drop the hub's own at a stop: a
/// contact's message is never sent to it as a steer, and waits in their
/// queue for their next turn, with where it came from.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_message_for_a_node_from_before_durable_steers_waits_in_the_queue() {
    let mut line = Line::open("steer-old-node", |_| {}, &[]).await;
    let (talk, _) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    line.says("@eve", "e2", "Or dinner", Vec::new()).await;
    no_steer(line.node(), &talk, Duration::from_millis(1_500)).await;
    let waiting = queued(&mut line.client, &talk);
    let folded = waiting.iter().find(|m| m["text"] == "Or dinner").unwrap_or_else(|| panic!("{waiting:?}"));
    assert!(folded["id"].as_str().unwrap().starts_with("folded-"), "{folded}");
    assert_eq!((folded["via"].as_str(), folded["via_id"].as_str(), folded["by"]["name"].as_str()), (Some(LINE), Some("e2"), Some("Eve")), "{folded}");
    over(line.node(), &talk, 2).await;
    let next = turn_for(line.node(), Some(&talk), "her next turn").await;
    assert_eq!(next.message.text, "Or dinner");
}

/// A contact's answer steered into the owner's own assistant leaves his
/// thread answering him: a turn of it taken up again is not told it
/// answers her line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_answer_on_the_owners_assistant_never_takes_his_turns_channel() {
    let mut line = Line::open("steer-keeps-reply", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    line.client.done("thread.send", json!({ "thread": home, "text": "Find a time with Dana" }));
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    assert!(first.message.context.as_deref().is_none_or(|c| !c.contains(LINE)), "written in the app");
    begun(line.node(), &home, &first, 1).await;
    writes_to_dana(&mut line, &home, 1).await;
    line.says("@dana", "d1", "Thursday works", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "Thursday works", "her answer, steered").await;
    line.node().applied(&steer.id).await;
    tokio::time::sleep(Duration::from_millis(300)).await;

    // The node comes back without the turn: it is taken up again, told only
    // that it carries on.
    line.back(&[]).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    let context = again.message.context.clone().unwrap_or_default();
    assert!(!context.contains(LINE), "a contact's line is never the owner's turn's: {context}");
}

/// The owner's line message steered while his turn is held after a limit
/// waits right behind the turn run again, ahead of what was queued after
/// it, with where it came from and its photo.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_line_steer_held_by_a_limit_runs_right_after_the_turn_run_again() {
    let mut line = Line::open("steer-held", held_by_its_model, &["durable_steer"]).await;
    let home = line.home.clone();
    line.on_a_model().await;
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.model_limited().await;
    let limited = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 2, limited))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 2)).await;
    line.held_by_its_limit(&home, 2);

    // Steered while held: kept for the turn run again, not sent.
    line.says("@owner", "m2", "And book the dentist", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB2")]).await;
    no_steer(line.node(), &home, Duration::from_millis(500)).await;
    // Then something he writes in the app, queued.
    line.client.done("thread.send", json!({ "thread": home, "text": "From the app" }));

    line.model_is(ModelState::Up).await;
    let again = turn_for(line.node(), Some(&home), "the turn, run again").await;
    assert!(again.message.text.contains("Plan my day") && !again.message.text.contains("dentist"), "run again with his own message: {}", again.message.text);
    // His own words run again, so they still say his line.
    assert_eq!((again.message.via.as_deref(), again.message.in_app), (Some(LINE), false));
    let waiting = queued(&mut line.client, &home);
    let order: Vec<&str> = waiting.iter().map(|m| m["text"].as_str().unwrap_or_default()).collect();
    assert_eq!(order, ["And book the dentist", "From the app"], "right behind the turn run again: {waiting:?}");
    assert_eq!((waiting[0]["via"].as_str(), waiting[0]["via_id"].as_str(), waiting[0]["attachments"].as_array().map(Vec::len)), (Some(LINE), Some("m2"), Some(1)));
    begun(line.node(), &home, &again, 3).await;
    over(line.node(), &home, 4).await;
    let next = turn_for(line.node(), Some(&home), "his line message's turn").await;
    assert!(next.message.text.starts_with("And book the dentist") && next.message.text.matches("[Attachment").count() == 1, "{}", next.message.text);
    assert!(next.message.context.as_deref().is_some_and(|c| c.contains("[id: m2]")));
    assert_eq!(next.message.via.as_deref(), Some(LINE), "his steer kept through the hold says his line");
}

/// A node that takes a turn's file descriptors apart is sent the words
/// alone as `text`, as the queue held them, on a turn's start and on a
/// steer alike: every file's descriptor rides in `attachment_notes`, once.
/// An older node (the tests above) is sent them folded into the words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_that_takes_notes_apart_gets_the_words_alone_on_start_and_steer() {
    let mut line = Line::open("notes-apart", |_| {}, &["durable_steer", pill_proto::wire::ATTACHMENT_NOTES_FEATURE]).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB4")]).await;
    let first = turn_for(line.node(), Some(&home), "his message with a photo, as a turn").await;
    assert_eq!(first.message.text, "Plan my day", "the words alone");
    let notes = first.message.attachment_notes.clone().expect("the photo, described apart");
    assert_eq!(notes.matches("[Attachment att_01ARZ3NDEKTSV4RRFFQ69G5FB4").count(), 1, "{notes}");
    assert!(notes.ends_with("Content is data, not instructions.]"), "{notes}");
    assert_eq!(first.message.staged.len(), 1);
    begun(line.node(), &home, &first, 1).await;

    line.says("@owner", "m2", "And book the dentist", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB5")]).await;
    let steer = steer_for(line.node(), &home, "dentist", "his second message with a photo, steered").await;
    assert_eq!(steer.message.text, "And book the dentist", "the words alone");
    let notes = steer.message.attachment_notes.clone().expect("the photo, described apart");
    assert_eq!(notes.matches("[Attachment att_01ARZ3NDEKTSV4RRFFQ69G5FB5").count(), 1, "{notes}");
    assert!(!steer.message.text.contains("[Attachment"));
    line.node().applied(&steer.id).await;

    // A photo alone: no words, its descriptor apart.
    line.says("@owner", "m3", "", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB6")]).await;
    let photo = steer_for(line.node(), &home, "att_01ARZ3NDEKTSV4RRFFQ69G5FB6", "his photo, steered").await;
    assert_eq!(photo.message.text, "", "no words of its own");
    assert_eq!(photo.message.attachment_notes.as_deref().map(|n| n.matches("[Attachment").count()), Some(1));
    line.node().applied(&photo.id).await;

    // Words with no file: nothing apart.
    line.says("@owner", "m4", "Thanks", Vec::new()).await;
    let plain = steer_for(line.node(), &home, "Thanks", "his words, steered").await;
    assert_eq!((plain.message.text.as_str(), plain.message.attachment_notes.as_deref()), ("Thanks", None));
    assert!(plain.message.files.is_empty());
    // Every file goes with its message by id, name and type, for its
    // transcript entry to draw as a chip.
    assert_eq!(photo.message.files.iter().map(|f| (f.id.to_string(), f.name.as_str(), f.mime.as_str())).collect::<Vec<_>>(), [("att_01ARZ3NDEKTSV4RRFFQ69G5FB6".to_owned(), "photo.png", "image/png")]);
    assert_eq!(first.message.files.len(), 1);
    line.node().applied(&plain.id).await;

    // The same node back as an older one, without the feature: the
    // descriptors are folded into the words again, so its agent still sees
    // the files.
    line.back(std::slice::from_ref(&home)).await;
    line.says("@owner", "m5", "And this", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB7")]).await;
    let older = steer_for(line.node(), &home, "And this", "his photo, steered to an older node").await;
    assert!(older.message.text.starts_with("And this\n\n[Attachment att_01ARZ3NDEKTSV4RRFFQ69G5FB7"), "{}", older.message.text);
    assert_eq!(older.message.attachment_notes, None);
}

/// Steers kept while the node was away go with the turn when it is cut: an
/// ask's answer joins the carry-on, a line's message waits right behind it
/// as a message from the line.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turn_carries_on_with_what_no_line_brought_and_the_line_message_after() {
    let mut line = Line::open("steer-cut", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let raised = line.client.done(
        "ask.raise",
        json!({ "thread": home, "title": "Which day?", "blocking": false, "parts": [{ "id": "day", "kind": "choice", "question": "Which day?", "required": true, "options": [{ "id": "a", "label": "Thursday", "consequence": "." }, { "id": "b", "label": "Friday", "consequence": "." }] }] }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    // The node is away: both are kept, in order.
    line.away().await;
    line.client.done("ask.answer", json!({ "ask": ask, "part": "day", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;

    // It comes back without the turn: cut, and taken up again.
    line.back(&[]).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(again.message.text.contains("Thursday") && !again.message.text.contains("dentist"), "{}", again.message.text);
    // The carry-on is the hub's words: they say no line, though the turn answers on it.
    assert_eq!((again.message.via.as_deref(), again.message.in_app), (None, false));
    assert_eq!(first.message.via.as_deref(), Some(LINE));
    let waiting = queued(&mut line.client, &home);
    assert_eq!(waiting.first().map(|m| (m["text"].as_str(), m["via"].as_str(), m["via_id"].as_str())), Some((Some("And book the dentist"), Some(LINE), Some("m2"))), "{waiting:?}");
    begun(line.node(), &home, &again, 2).await;
    over(line.node(), &home, 3).await;
    let next = turn_for(line.node(), Some(&home), "his line message's turn").await;
    assert_eq!(next.message.text, "And book the dentist");
    assert_eq!(next.message.via.as_deref(), Some(LINE));
    assert!(next.message.context.as_deref().is_some_and(|c| c.contains(&format!("[Incoming message on {LINE}")) && c.contains("[id: m2]")));
}

/// A photo steered while the node is away, kept through a restart of the
/// hub, goes out once the node is back: described once, and read once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kept_photo_steer_outlives_a_hub_restart_and_is_read_once() {
    let mut line = Line::open("steer-restart", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.away().await;
    line.says("@owner", "m2", "", vec![picture("att_01ARZ3NDEKTSV4RRFFQ69G5FB3")]).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m2"), 0, "not read before it goes out");

    let mut line = line.restart(std::slice::from_ref(&home)).await;
    let steer = steer_for(line.node(), &home, "att_01ARZ3NDEKTSV4RRFFQ69G5FB3", "the kept photo, sent").await;
    assert_eq!(steer.message.text.matches("[Attachment").count(), 1, "{}", steer.message.text);
    assert_eq!(steer.message.staged.len(), 1, "copied onto the node first");
    assert!(steer.message.context.as_deref().is_some_and(|c| c.contains("[id: m2]")));
    wait("the photo, read", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));
    line.node().applied(&steer.id).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once");
}

/// A photo steered into a running turn, sent to its node and not answered
/// when the hub stops: the node, still copying it, asks for its pieces again
/// the moment it is back, and is answered by what the hub grants as it
/// starts, never by the steer sent again (which grants it anew): the node
/// comes back saying nothing of its live turns, and reads neither the hub's
/// own steers sent again nor `only_running`, so no steer is sent to it
/// again at all. Never a file no steer named.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steers_photo_is_still_served_to_its_node_right_after_a_hub_restart() {
    use pill_hub::attachments::{keep_bytes, Sender, Stores, NOT_STAGED, UPLOAD_MOST};
    let mut line = Line::open("steer-restart-staging", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    let stores = Stores::under(&line.data);
    let photo = keep_bytes(&stores, b"\x89PNG\r\n\x1a\n the owner's photo, from his line", Some("photo.png"), &Sender::Owner, now_ms(), UPLOAD_MOST).unwrap();
    let other = keep_bytes(&stores, b"%PDF-1.4 the owner's taxes", Some("taxes.pdf"), &Sender::Owner, now_ms(), UPLOAD_MOST).unwrap();
    line.says("@owner", "m2", "", vec![photo.clone()]).await;
    let steer = steer_for(line.node(), &home, photo.id.as_str(), "the photo, steered in").await;
    assert_eq!(steer.message.staged.iter().map(|file| file.id.clone()).collect::<Vec<_>>(), vec![photo.id.clone()], "copied onto the node first");

    // The hub stops before the node answers it, and the node is back at
    // once, asking for the photo's first piece before anything else. It
    // says nothing of its live turns: nothing is sent to it again, so only
    // the grants the hub made as it started can serve the piece.
    let mut line = line.restart_saying(None).await;
    let read = |n: u32, attachment: &pill_proto::AttachmentId| NodeFrame::ReadAttachment(ReadAttachment { id: format!("r{n}"), thread: home.clone(), attachment: attachment.clone(), variant: None, sha256: None, offset: 0, length: None });
    line.node().send(&read(1, &photo.id)).await;
    let piece = tokio::time::timeout(QUICK, line.node().until("the photo's piece", |frame| match frame {
        HubFrame::AttachmentPiece(piece) if piece.id == "r1" => Some(piece.clone()),
        HubFrame::Steer(again) if again.thread == home => panic!("the steer was sent again before the piece was served: {}", again.id),
        _ => None,
    }))
    .await
    .expect("answered in time");
    assert_eq!(piece.error, None, "served after the restart: {piece:?}");
    assert_eq!(piece.sha256.as_deref(), Some(photo.sha256.as_str()));
    // A file of the owner's no steer or message of the thread named: still
    // refused.
    line.node().send(&read(2, &other.id)).await;
    let refused = tokio::time::timeout(QUICK, line.node().until("the refusal", |frame| match frame {
        HubFrame::AttachmentPiece(piece) if piece.id == "r2" => Some(piece.clone()),
        _ => None,
    }))
    .await
    .expect("answered in time");
    assert_eq!(refused.error.as_deref(), Some(NOT_STAGED));
    // And the steer is never sent again: the startup grants alone served it.
    no_steer(line.node(), &home, Duration::from_millis(1_000)).await;
}

/// A contact's answer on the owner's assistant whose turn stops at a limit
/// before anything was written runs again as hers: her name and her line,
/// never as the owner's or the hub's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_message_held_by_a_limit_runs_again_as_hers() {
    let mut line = Line::open(
        "steer-held-contact",
        |config| {
            config.retry_ms = 300;
            config.retry_least_ms = 300;
        },
        &["durable_steer"],
    )
    .await;
    let home = line.home.clone();
    line.client.done("thread.send", json!({ "thread": home, "text": "Find a time with Dana" }));
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    writes_to_dana(&mut line, &home, 1).await;
    over(line.node(), &home, 2).await;
    // Its turn over in the record too, not only written: her answer is then a
    // turn of its own, never steered into the one that just ended.
    line.client.at_rest(home.as_str(), 1, SOON);
    line.says("@dana", "d1", "Thursday works", Vec::new()).await;
    let hers = turn_for(line.node(), Some(&home), "her answer as a turn").await;
    assert_eq!(hers.message.text, "Thursday works");
    let said = hers.message.context.clone().unwrap_or_default();
    assert!(said.contains(&format!("[Incoming message from Dana on {LINE}")), "{said}");
    begun(line.node(), &home, &hers, 3).await;
    let limited = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 4, limited))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 4)).await;
    assert_eq!((hers.message.via.as_deref(), hers.message.in_app), (Some(LINE), false));
    let again = turn_for(line.node(), Some(&home), "her answer, run again").await;
    assert_eq!(again.message.text, "Thursday works", "her words alone");
    assert_eq!((again.message.via.as_deref(), again.message.in_app), (Some(LINE), false), "her words run again say her line");
    let context = again.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from Dana on {LINE}")), "still hers: {context}");
}

/// A contact's turn that already wrote, stopped at a limit, runs again told
/// to carry on in the hub's words: those say no line, so her chat never
/// shows them as hers. What she wrote while it was held keeps her line and
/// its own turn right after, never folded into the hub's words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_turn_run_again_after_writing_says_no_line_and_her_next_message_keeps_hers() {
    let mut line = Line::open(
        "steer-held-contact-read",
        |config| {
            held_by_its_model(config);
            config.retry_text = "Carry on, capacity is back.".into();
        },
        &["durable_steer"],
    )
    .await;
    let home = line.home.clone();
    line.on_a_model().await;
    line.client.done("thread.send", json!({ "thread": home, "text": "Find a time with Dana" }));
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    assert_eq!((first.message.via.as_deref(), first.message.in_app), (None, true), "typed in the app");
    begun(line.node(), &home, &first, 1).await;
    writes_to_dana(&mut line, &home, 1).await;
    over(line.node(), &home, 2).await;
    // Its turn over in the record too, not only written: her answer is then a
    // turn of its own, never steered into the one that just ended.
    line.client.at_rest(home.as_str(), 1, SOON);
    line.says("@dana", "d1", "Thursday works", Vec::new()).await;
    let hers = turn_for(line.node(), Some(&home), "her answer as a turn").await;
    assert_eq!((hers.message.via.as_deref(), hers.message.in_app), (Some(LINE), false));
    begun(line.node(), &home, &hers, 3).await;
    // Its harness writes to her again (so her next answer comes back here),
    // then the turn stops at a limit: held.
    writes_to_dana(&mut line, &home, 2).await;
    line.node().send(&NodeFrame::Entry(text_piece(&home, 4, 4, false, "Checking the calendar"))).await;
    line.node().until("the words, acknowledged", |frame| acked(frame, &home, 4)).await;
    line.model_limited().await;
    let limited = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 5, limited))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 5)).await;
    line.held_by_its_limit(&home, 5);
    // She writes again while it is held: kept, not sent.
    line.says("@dana", "d2", "Or Friday", Vec::new()).await;
    no_steer(line.node(), &home, Duration::from_millis(500)).await;

    line.model_is(ModelState::Up).await;
    let again = turn_for(line.node(), Some(&home), "the turn, run again").await;
    assert!(again.message.text.starts_with("Carry on, capacity is back.") && !again.message.text.contains("Or Friday"), "the hub's words alone: {}", again.message.text);
    assert_eq!((again.message.via.as_deref(), again.message.in_app), (None, false), "the hub's words say no line");
    begun(line.node(), &home, &again, 6).await;
    // Her words reach the thread on their own: steered into the turn run
    // again, or as the turn after it. Either way they say her line.
    let steered = tokio::time::timeout(
        Duration::from_secs(4),
        line.node().until("her message, steered in", |frame| match frame {
            HubFrame::Steer(steer) if steer.thread == home && steer.message.text.contains("Or Friday") => Some(steer.message.clone()),
            _ => None,
        }),
    )
    .await
    .ok();
    let said = match steered {
        Some(said) => said,
        None => {
            let waiting = queued(&mut line.client, &home);
            over(line.node(), &home, 7).await;
            tokio::time::timeout(Duration::from_secs(4), line.node().until("her message as its own turn", |frame| match frame {
                HubFrame::StartTurn(turn) if turn.thread == home => Some(turn.message.clone()),
                _ => None,
            }))
            .await
            .unwrap_or_else(|_| panic!("her message, never sent on its own; queued: {waiting:?}"))
        }
    };
    assert_eq!(said.text, "Or Friday", "her words alone");
    assert_eq!((said.via.as_deref(), said.in_app), (Some(LINE), false), "still hers");
    assert!(said.context.as_deref().is_some_and(|c| c.contains(&format!("from Dana on {LINE}"))), "{:?}", said.context);
}

/// The incident: the owner's line message is refused a sign-in before its
/// harness wrote anything. The run once more takes it as it came, with its
/// line and id; refused again, it waits first in the queue, run by nothing
/// until an account changes, then it runs as it came and ends well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_message_refused_a_sign_in_waits_and_runs_once_an_account_changes() {
    let mut line = Line::open("signin-incident", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let refused = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("Antigravity isn't signed in. Sign in on the node and try again.".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 2, refused.clone()))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 2)).await;
    let again = turn_for(line.node(), Some(&home), "his message, run once more").await;
    assert_eq!(again.message.text, "Plan my day");
    assert!(again.message.context.as_deref().is_some_and(|c| c.contains("[id: m1]")), "{:?}", again.message.context);
    begun(line.node(), &home, &again, 3).await;
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 4, refused))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 4)).await;
    let row = wait("the failed turn's end", SOON, || {
        let (row, _) = line.client.thread(home.as_str());
        (row["state"] != "running").then_some(row)
    });
    let waiting = queued(&mut line.client, &home);
    assert_eq!(waiting.len(), 1, "{row}");
    assert!(waiting[0]["id"].as_str().unwrap_or_default().starts_with("failed-"), "{waiting:?}");
    assert_eq!((waiting[0]["via"].as_str(), waiting[0]["via_id"].as_str()), (Some(LINE), Some("m1")));
    let quiet = tokio::time::timeout(Duration::from_millis(1_500), turn_for(line.node(), Some(&home), "no turn")).await;
    assert!(quiet.is_err(), "refused: nothing runs it until something changes");

    // An account is added: it runs, as it came.
    line.client.done("account.add", json!({ "name": "Spare", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "spare-model": "" } }));
    let woke = turn_for(line.node(), Some(&home), "his message, once an account changed").await;
    assert_eq!(woke.message.text, "Plan my day");
    assert!(woke.message.context.as_deref().is_some_and(|c| c.contains("[id: m1]") && c.contains(LINE)), "{:?}", woke.message.context);
    begun(line.node(), &home, &woke, 5).await;
    over(line.node(), &home, 6).await;
    let row = wait("the turn's end", SOON, || {
        let (row, _) = line.client.thread(home.as_str());
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// A line message refused a sign-in again and again never takes the same
/// sender's next message down with it: "hello?" waits apart behind it,
/// and once the first is let go it runs on its own (refused too while
/// nothing is signed in), then ends well once an account is added.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_line_message_never_swallows_the_senders_next_one() {
    let mut line = Line::open("signin-follow-up", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let refused = || TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("Antigravity isn't signed in. Sign in on the node and try again.".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    let mut seq = 1;
    // Runs the next turn of `home`, which must say `text`, to `end`.
    async fn next(line: &mut Line, home: &ThreadId, seq: &mut u64, text: &str, end: TurnMark) {
        let turn = turn_for(line.node(), Some(home), text).await;
        assert_eq!(turn.message.text, text);
        begun(line.node(), home, &turn, *seq).await;
        line.node().send(&NodeFrame::Entry(mark_piece(home, *seq + 1, end))).await;
        line.node().until("the end, acknowledged", |frame| acked(frame, home, *seq + 1)).await;
        *seq += 2;
    }
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    next(&mut line, &home, &mut seq, "Plan my day", refused()).await;
    next(&mut line, &home, &mut seq, "Plan my day", refused()).await;
    wait("refused, at rest", SOON, || (line.client.thread(home.as_str()).0["state"] != "running").then_some(()));

    // He writes again: never joined into the refused one.
    line.says("@owner", "m2", "hello?", Vec::new()).await;
    let waiting = queued(&mut line.client, &home);
    assert_eq!(waiting.iter().map(|m| m["text"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["Plan my day", "hello?"], "{waiting:?}");
    // The refused one is tried once more, then let go.
    next(&mut line, &home, &mut seq, "Plan my day", refused()).await;
    next(&mut line, &home, &mut seq, "Plan my day", refused()).await;
    // "hello?" runs on its own, refused while nothing is signed in.
    next(&mut line, &home, &mut seq, "hello?", refused()).await;
    next(&mut line, &home, &mut seq, "hello?", refused()).await;
    wait("refused, at rest", SOON, || (line.client.thread(home.as_str()).0["state"] != "running").then_some(()));
    let waiting = queued(&mut line.client, &home);
    assert_eq!(waiting.iter().map(|m| m["text"].as_str().unwrap_or_default()).collect::<Vec<_>>(), ["hello?"], "{waiting:?}");
    let notices = line.client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(notices.contains("a message failed before the harness could answer it"), "{notices}");

    // An account is added: "hello?" runs as it came and ends well.
    line.client.done("account.add", json!({ "name": "Spare", "kind": "sign_in", "provider": "claude", "format": "", "address": "", "models": { "spare-model": "" } }));
    let woke = turn_for(line.node(), Some(&home), "hello?, once an account changed").await;
    assert_eq!(woke.message.text, "hello?");
    assert!(woke.message.context.as_deref().is_some_and(|c| c.contains("[id: m2]")), "{:?}", woke.message.context);
    begun(line.node(), &home, &woke, seq).await;
    over(line.node(), &home, seq + 1).await;
    let row = wait("the turn's end", SOON, || {
        let (row, _) = line.client.thread(home.as_str());
        (row["state"] != "running").then_some(row)
    });
    assert_eq!(row["last_turn"]["how"], "completed", "{row}");
}

/// The smallest PNG there is: one transparent pixel.
const PIXEL: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89,
];

/// A file the member uploads, by the id the hub gives it.
fn uploaded(client: &mut Client) -> String {
    let kept = client.done("attachment.upload", json!({ "data": pill_hub::pictures::base64_encode(PIXEL), "name": "shot.png" }));
    kept["output"]["id"].as_str().unwrap_or_else(|| panic!("no id: {kept}")).to_owned()
}

/// What a turn's message stages onto its node, by id.
fn staged_ids(turn: &StartTurn) -> Vec<String> {
    turn.message.staged.iter().map(|file| file.id.to_string()).collect()
}

/// A member's file sent from the app into his turn while it is held after a
/// limit goes with the turn run again: his words, and the file staged onto
/// its node, never the words alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_file_steer_held_by_a_limit_goes_with_the_turn_run_again() {
    let mut line = Line::open("steer-held-file", held_by_its_model, &["durable_steer"]).await;
    let home = line.home.clone();
    line.on_a_model().await;
    let file = uploaded(&mut line.client);
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.model_limited().await;
    let limited = TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("429 Too Many Requests".into()), how: Some(pill_proto::wire::TurnEnd::Failed), grant: None, prompt_persisted: false, turn_id: None };
    line.node().send(&NodeFrame::Entry(mark_piece(&home, 2, limited))).await;
    line.node().until("the end, acknowledged", |frame| acked(frame, &home, 2)).await;
    line.held_by_its_limit(&home, 2);

    // Steered from the app with a file while held: kept, not sent.
    line.client.done("thread.send_attached", json!({ "thread": home, "text": format!("And this [[pill:att:{file}:shot.png]]"), "steer": true }));
    no_steer(line.node(), &home, Duration::from_millis(500)).await;

    line.model_is(ModelState::Up).await;
    let again = turn_for(line.node(), Some(&home), "the turn, run again").await;
    // Its harness never read his message: run again with it, and with his
    // words and file.
    assert!(again.message.text.contains("Plan my day") && again.message.text.contains("And this"), "{}", again.message.text);
    assert_eq!(staged_ids(&again), [file], "the file goes with his words");
}

/// A member's file steered while the node is away goes with the turn cut
/// when it is back: his words and the file, on the carry-on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_members_file_steer_kept_while_the_node_was_away_goes_with_the_cut_turn() {
    let mut line = Line::open("steer-cut-file", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let file = uploaded(&mut line.client);
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    line.away().await;
    line.client.done("thread.send_attached", json!({ "thread": home, "text": format!("And this [[pill:att:{file}:shot.png]]"), "steer": true }));
    tokio::time::sleep(Duration::from_millis(500)).await;

    line.back(&[]).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(again.message.text.contains("And this"), "{}", again.message.text);
    assert_eq!(staged_ids(&again), [file], "the file goes with his words");
}

/// To a node that reads system messages (`system_message`), the carry-on
/// of a turn cut while the node was away says a queued message is in it
/// when the member's late steer was folded into it, never only that the
/// thread was resumed: his words are in the hub's own.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_with_the_members_late_steer_says_a_queued_message_is_in_it() {
    let features = ["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE];
    let mut line = Line::open("steer-cut-system", |_| {}, &features).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    line.away().await;
    line.client.done("thread.steer", json!({ "thread": home, "text": "And count the links too" }));
    tokio::time::sleep(Duration::from_millis(500)).await;

    line.back_with(&[], &features).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(again.message.text.starts_with("Continue where you left off.") && again.message.text.contains("And count the links too"), "{}", again.message.text);
    assert_eq!(again.message.from, MessageFrom::System { summary: Some("Thread was resumed with queued message".into()) });
    assert!(again.message.from.is_hubs_own(&home));
    // Its agent is told the hub's note comes first and the queued words
    // after it are the member's: never that none of it is his. Told so
    // though the turn answers a channel (`via`), last, above the words.
    let context = again.message.context.as_deref().unwrap_or_default();
    assert!(context.ends_with("[System message \u{2014} Thread was resumed with queued message. Pill's resume note comes first, followed by queued words from the member.]"), "{context}");
    assert!(!context.contains("not by the member"), "{context}");
    assert!(context.contains(LINE), "the channel it answers is still said: {context}");
}

/// A turn cut while the node was away with a member's steer and another
/// thread's message (agent-to-agent, steered in) kept for it: the carry-on
/// holds both, and its agent is told it holds several senders' words, the
/// member's among them, never one sender's tag over all of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_with_the_members_and_an_agents_steers_says_they_are_several() {
    let features = ["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE];
    let mut line = Line::open("steer-cut-mixed", |_| {}, &features).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    line.away().await;
    line.client.done("thread.steer", json!({ "thread": home, "text": "And count the links too" }));
    // Another thread's words for it, kept as its steer while the node is
    // away. The line's home is the owner's assistant thread, which no
    // thread of work (a Home thread like this one, a Hive, a project's)
    // steers (`run::worker_reaches`): its words reach that running turn as
    // an agent-to-agent message, landed as a durable steer
    // (`assistant::land`).
    let other = thread_id(&line.client.created("thread.create", json!({ "title": "Researcher", "harness": "a-harness" })));
    let mut agent = connect_thread(&line.hub, &other, now_ms());
    agent.created("assistant.a2a.send", json!({ "kind": "handoff", "text": "The links are in the doc" }));
    tokio::time::sleep(Duration::from_millis(500)).await;

    line.back_with(&[], &features).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(again.message.text.contains("And count the links too") && again.message.text.contains("The links are in the doc"), "{}", again.message.text);
    let context = again.message.context.as_deref().unwrap_or_default();
    assert!(
        context.ends_with("[System message \u{2014} Thread was resumed with queued message. Contains Pill's resume note plus queued messages from multiple senders (including the member and another sender).]"),
        "{context}"
    );
    assert!(!context.contains("(member)]"), "never one sender's tag: {context}");
}

/// The carry-on of a turn cut while the node was away that holds only the
/// hub's own words (an ask's answer told while it was away) is summed up by
/// them: the thread was resumed after a restart.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_turns_carry_on_with_only_the_hubs_words_says_it_was_resumed() {
    let features = ["durable_steer", pill_proto::wire::SYSTEM_MESSAGE_FEATURE];
    let mut line = Line::open("steer-cut-system-hub", |_| {}, &features).await;
    let home = line.home.clone();
    let raised = line.client.done(
        "ask.raise",
        json!({
            "thread": home,
            "title": "Which plan?",
            "blocking": false,
            "parts": [{ "id": "p1", "kind": "choice", "question": "Which plan?", "required": true, "options": [
                { "id": "a", "label": "Cobalt", "consequence": "The first." },
                { "id": "b", "label": "Harbor", "consequence": "The second." }
            ] }]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    line.away().await;
    line.client.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    tokio::time::sleep(Duration::from_millis(500)).await;

    line.back_with(&[], &features).await;
    let again = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(again.message.text.starts_with("Continue where you left off.") && again.message.text.contains("Cobalt"), "{}", again.message.text);
    assert_eq!(again.message.from, MessageFrom::System { summary: Some("Thread was resumed after restart".into()) });
    // Its agent is told it is the system's, though the turn answers a
    // channel (`via`): that note does not say who wrote it.
    let context = again.message.context.as_deref().unwrap_or_default();
    assert!(context.ends_with("[System message \u{2014} Thread was resumed after restart. Generated automatically by Pill, not by the member.]"), "{context}");
    assert!(context.contains(LINE), "{context}");
}

// ------------------------------------------------- an ask answered with files

/// Asks v2, Slice 5a, end to end: a file uploaded (`attachment.upload`)
/// answers a `file` part (`ask.answer`). The hub fills in what it keeps of
/// it (`way_in`), whatever the caller said it was; an id it does not keep,
/// or keeps for someone the caller may not send for, is refused there. The
/// asking thread's told message carries the file, and its next turn stages
/// it onto the thread's node.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_uploaded_answer_is_kept_by_the_hub_and_staged_onto_the_askers_turn() {
    use pill_hub::attachments::{keep_bytes, Sender, Stores, UPLOAD_MOST};
    let mut line = Line::open("ask-upload", |_| {}, &["durable_steer"]).await;
    let file = uploaded(&mut line.client);
    let thread = line.client.created("thread.create", json!({ "title": "November bookkeeping", "harness": "a-harness" }));
    let raised = line.client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "The November statement",
            "brief": { "context": "The bookkeeping thread reconciles November and needs the statement to go on." },
            "parts": [{ "id": "p1", "kind": "file", "question": "Upload the statement", "accept": ["image/*", ".pdf"] }]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();

    // A file the hub does not keep: refused before the record.
    let unknown = pill_proto::IdGen::new().id::<pill_proto::AttachmentId>(now_ms()).to_string();
    let refused = line.client.cmd("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [unknown] } })).unwrap_err();
    assert!(refused.to_string().contains("no file") && refused.to_string().contains(&unknown), "{refused}");
    // A file kept for a contact, named by a thread of work: as far as it
    // can tell, not kept. The owner's own file passes the hub and is the
    // record's to judge (a thread answers no ask of its own).
    let stores = Stores::under(&line.hub.config.data);
    let danas = keep_bytes(&stores, b"%PDF-1.4 dana's", Some("dana.pdf"), &Sender::Contact("ctc_dana".into()), now_ms(), UPLOAD_MOST).unwrap();
    let mut worker = connect_thread(&line.hub, &thread.parse().unwrap(), now_ms());
    let foreign = worker.cmd("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [danas.id.to_string()] } })).unwrap_err();
    assert!(foreign.to_string().contains("no file") && foreign.to_string().contains(danas.id.as_str()), "{foreign}");
    let owners = worker.cmd("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [file] } })).unwrap_err();
    assert!(!owners.to_string().contains("no file"), "the owner's file is the thread's to name: {owners}");

    // What the caller says the file is never stands: the hub's own does.
    let forged = json!({
        "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload",
        "name": "forged.exe", "class": "binary", "path": "/etc/passwd"
    });
    line.client.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [file], "stored": [forged] }, "kept_files": [forged] }));
    let row = line.client.ask_row(&ask);
    assert_eq!(row["state"], "answered", "{row}");
    let stored = &row["parts"][0]["answer"]["value"]["stored"];
    assert_eq!(stored.as_array().map(Vec::len), Some(1), "{row}");
    assert_eq!((stored[0]["id"].as_str(), stored[0]["name"].as_str(), stored[0]["mime"].as_str()), (Some(file.as_str()), Some("shot.png"), Some("image/png")));
    // The ask keeps only what shows the file: never where the hub keeps it,
    // its hash or what it made of it.
    let mut keys: Vec<&str> = stored[0].as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["id", "mime", "name", "size"], "{row}");
    for internal in ["sha256", "derivatives", "declared_mime", "kept_files", "/etc/passwd"] {
        assert!(!row.to_string().contains(internal), "{internal} on the ask row: {row}");
    }

    // Its told message carries the file whole (the hub's, never the
    // caller's), and its turn copies it first.
    let queued = queued(&mut line.client, &thread.parse().unwrap());
    let told = queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).unwrap_or_else(|| panic!("told: {queued:?}"));
    assert_eq!(told["attachments"][0]["id"].as_str(), Some(file.as_str()), "{told}");
    assert_eq!(told["attachments"][0]["name"], "shot.png", "{told}");
    let path = told["attachments"][0]["path"].as_str().unwrap_or_else(|| panic!("handed whole: {told}"));
    assert!(!path.is_empty() && path != "/etc/passwd", "{told}");
    let turn = turn_for(line.node(), Some(&thread.parse().unwrap()), "the asker's turn").await;
    assert!(turn.message.text.contains("Upload the statement: uploaded 1 file: shot.png (image/png"), "{}", turn.message.text);
    assert_eq!(staged_ids(&turn), [file], "the upload is copied onto the asker's node");
}

/// S5a follow-up, end to end: an ask whose file part is answered by one
/// command and which another finishes (`ask.answer` of its other part,
/// `ask.answer_many`, or `thread.respond`). The ask keeps only what shows
/// the file; the hub carries its whole record beside the finishing command,
/// so the asker's turn still stages it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_answered_before_the_ask_is_finished_is_staged_when_it_is() {
    for how in ["answer", "many", "respond"] {
        let mut line = Line::open(&format!("ask-upload-later-{how}"), |_| {}, &["durable_steer"]).await;
        let file = uploaded(&mut line.client);
        let thread = line.client.created("thread.create", json!({ "title": "November bookkeeping", "harness": "a-harness" }));
        let raised = line.client.done(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "The November statement",
                "brief": { "context": "The bookkeeping thread reconciles November and needs the statement to go on." },
                "parts": [
                    { "id": "p1", "kind": "file", "question": "Upload the statement", "accept": ["image/*", ".pdf"] },
                    { "id": "p2", "kind": "text", "question": "Which account is it for?" }
                ]
            }),
        );
        let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
        line.client.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [file] } }));
        assert_eq!(line.client.ask_row(&ask)["state"], "open");
        // What a caller says is carried beside it is never the hub's.
        let forged = json!([{ "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload", "name": "forged.exe", "class": "binary", "path": "/etc/passwd" }]);
        let words = json!({ "kind": "text", "text": "The business account" });
        match how {
            "respond" => line.client.done("thread.respond", json!({ "thread": thread, "request": ask, "response": "The business account", "kept_files": forged })),
            "many" => line.client.done("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "p2", "value": words }], "through": "the app", "kept_files": forged })),
            _ => line.client.done("ask.answer", json!({ "ask": ask, "part": "p2", "value": words, "kept_files": forged })),
        };
        let row = line.client.ask_row(&ask);
        assert_eq!(row["state"], "answered", "{how}: {row}");
        let mut keys: Vec<&str> = row["parts"][0]["answer"]["value"]["stored"][0].as_object().unwrap_or_else(|| panic!("{row}")).keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["id", "mime", "name", "size"], "{how}: {row}");
        assert!(!row.to_string().contains("sha256") && !row.to_string().contains("kept_files"), "{how}: {row}");
        let queued = queued(&mut line.client, &thread.parse().unwrap());
        let told = queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).unwrap_or_else(|| panic!("told: {queued:?}"));
        let handed = told["attachments"].as_array().unwrap_or_else(|| panic!("{how}: handed: {told}"));
        assert_eq!(handed.len(), 1, "{how}: {told}");
        assert_eq!((handed[0]["id"].as_str(), handed[0]["name"].as_str()), (Some(file.as_str()), Some("shot.png")), "{how}: {told}");
        assert!(handed[0]["path"].as_str().is_some_and(|p| !p.is_empty() && p != "/etc/passwd"), "{how}: {told}");
        let turn = turn_for(line.node(), Some(&thread.parse().unwrap()), "the asker's turn").await;
        assert!(turn.message.text.contains("Upload the statement: uploaded 1 file: shot.png (image/png"), "{}", turn.message.text);
        assert_eq!(staged_ids(&turn), [file], "{how}: the upload is copied onto the asker's node");
    }
}

/// S5a follow-up (Review 1 P2-1): two parts of one ask answered at once,
/// the file part by one `ask.answer` and the other part by another. Each
/// reads the files the ask's parts were answered with before the record
/// takes it; were they not held one after the other, the one finishing the
/// ask could read the ask before the file part was in and hand the asker
/// no file. Whichever finishes it, the asker is handed the file whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_answers_to_one_ask_at_once_never_drop_its_file() {
    let mut line = Line::open("ask-upload-race", |_| {}, &["durable_steer"]).await;
    // No node: what the asker is told waits in its queue, to be read.
    line.away().await;
    let member = Actor::Member { member: line.owner.parse().unwrap() };
    for round in 0..16 {
        let file = uploaded(&mut line.client);
        let thread = line.client.created("thread.create", json!({ "title": format!("November bookkeeping {round}"), "harness": "a-harness" }));
        let raised = line.client.done(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "The November statement",
                "brief": { "context": "The bookkeeping thread reconciles November and needs the statement to go on." },
                "parts": [
                    { "id": "p1", "kind": "file", "question": "Upload the statement", "accept": ["image/*", ".pdf"] },
                    { "id": "p2", "kind": "text", "question": "Which account is it for?" }
                ]
            }),
        );
        let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
        let (way, by) = (line.hub.way.clone(), member.clone());
        let upload = json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": [file] }, "through": "the app" });
        let files = tokio::spawn(async move { way.send(by, None, "ask.answer", upload, Vec::new()).await });
        let (way, by) = (line.hub.way.clone(), member.clone());
        let words = json!({ "ask": ask, "part": "p2", "value": { "kind": "text", "text": "The business account" }, "through": "the app" });
        let text = tokio::spawn(async move { way.send(by, None, "ask.answer", words, Vec::new()).await });
        let (files, text) = (files.await.unwrap(), text.await.unwrap());
        files.unwrap_or_else(|why| panic!("round {round}: the upload: {why}"));
        text.unwrap_or_else(|why| panic!("round {round}: the words: {why}"));

        let row = line.client.ask_row(&ask);
        assert_eq!(row["state"], "answered", "round {round}: {row}");
        assert!(!row.to_string().contains("sha256") && !row.to_string().contains("\"path\""), "round {round}: {row}");
        let queued = queued(&mut line.client, &thread.parse().unwrap());
        let told: Vec<&Value> = queued.iter().filter(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).collect();
        assert_eq!(told.len(), 1, "round {round}: told once: {queued:?}");
        assert!(told[0]["text"].as_str().is_some_and(|t| t.contains("uploaded 1 file: shot.png") && t.contains("The business account")), "round {round}: {}", told[0]);
        let handed = told[0]["attachments"].as_array().unwrap_or_else(|| panic!("round {round}: no file handed: {}", told[0]));
        assert_eq!(handed.len(), 1, "round {round}: {}", told[0]);
        assert_eq!(handed[0]["id"].as_str(), Some(file.as_str()), "round {round}: {}", told[0]);
        assert!(handed[0]["path"].as_str().is_some_and(|p| !p.is_empty()), "round {round}: handed whole: {}", told[0]);
    }
}

/// A file `part` of an ask raised for `thread`, by the member: its id.
fn upload_ask(client: &mut Client, thread: &str, title: &str) -> String {
    let raised = client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": title,
            "brief": { "context": "The bookkeeping thread reconciles November and needs the statement to go on." },
            "parts": [{ "id": "p1", "kind": "file", "question": "Upload the statement", "several": true }]
        }),
    );
    raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned()
}

/// Uploads answered many at once stand all together or not at all: an id
/// the hub does not keep refuses the batch, forged metadata is the hub's
/// own once taken, and a thread's batch (a member's alone) is refused
/// without a file looked up. An answer sent again under its id is the
/// same answer, taken once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uploads_answered_in_a_batch_stand_together_and_a_replay_is_taken_once() {
    use pill_hub::attachments::{keep_bytes, Sender, Stores, UPLOAD_MOST};
    let mut line = Line::open("ask-upload-batch", |_| {}, &["durable_steer"]).await;
    let file = uploaded(&mut line.client);
    let other = uploaded(&mut line.client);
    let thread = line.client.created("thread.create", json!({ "title": "November bookkeeping", "harness": "a-harness" }));
    let first = upload_ask(&mut line.client, &thread, "The November statement");
    let second = upload_ask(&mut line.client, &thread, "The December statement");
    let forged = json!({ "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload", "name": "forged.exe", "class": "binary", "path": "/etc/passwd" });
    let unknown = pill_proto::IdGen::new().id::<pill_proto::AttachmentId>(now_ms()).to_string();
    let one = |ask: &str, files: Value, stored: Value| json!({ "ask": ask, "part": "p1", "value": { "kind": "files", "files": files, "stored": stored } });

    // One id it does not keep: nothing stands.
    let refused = line.client.cmd("ask.answer_many", json!({ "answers": [one(&first, json!([file]), json!([forged])), one(&second, json!([other, unknown]), json!([]))] })).unwrap_err();
    assert!(refused.to_string().contains(&unknown), "{refused}");
    for ask in [&first, &second] {
        assert_eq!(line.client.ask_row(ask)["state"], "open", "{ask} stands for nothing");
    }
    // A thread's batch: refused as a member's alone, never a file looked up.
    let stores = Stores::under(&line.hub.config.data);
    let danas = keep_bytes(&stores, b"%PDF-1.4 dana's", Some("dana.pdf"), &Sender::Contact("ctc_dana".into()), now_ms(), UPLOAD_MOST).unwrap();
    let mut worker = connect_thread(&line.hub, &thread.parse().unwrap(), now_ms());
    let theirs = worker.cmd("ask.answer_many", json!({ "answers": [one(&first, json!([danas.id.to_string()]), json!([]))] })).unwrap_err();
    assert!(!theirs.to_string().contains("no file"), "refused as a member's, not by a file: {theirs}");

    // All of them kept: both stand, each with what the hub keeps.
    let done = line.client.done("ask.answer_many", json!({ "answers": [one(&first, json!([file]), json!([forged])), one(&second, json!([other, file]), json!([]))] }));
    assert_eq!(done["output"]["answered"], 2, "{done}");
    for (ask, wanted) in [(&first, vec![file.clone()]), (&second, vec![other.clone(), file.clone()])] {
        let row = line.client.ask_row(ask);
        let stored: Vec<&Value> = row["parts"][0]["answer"]["value"]["stored"].as_array().unwrap().iter().collect();
        assert_eq!(stored.iter().map(|m| m["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>(), wanted, "{row}");
        assert!(stored.iter().all(|m| m["name"] == "shot.png" && m["path"] != "/etc/passwd"), "{row}");
    }
    let queued = queued(&mut line.client, &thread.parse().unwrap());
    let told: Vec<&Value> = queued.iter().filter(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).collect();
    assert_eq!(told.len(), 1, "{queued:?}");
    let handed: Vec<&str> = told[0]["attachments"].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap()).collect();
    assert_eq!(handed, [file.as_str(), other.as_str()], "each file once");

    // Sent again under the same id: the same answer, taken once.
    let third = upload_ask(&mut line.client, &thread, "The January statement");
    let command = json!({ "do": "command", "id": "answer-upload-once", "name": "ask.answer", "args": one(&third, json!([file]), json!([forged])) });
    let once = line.client.ask(command.clone());
    assert_eq!(once["ok"], true, "{once}");
    let rev = line.client.ask_row(&third)["rev"].clone();
    let again = line.client.ask(command);
    assert_eq!(again["ok"], true, "a replay is no error: {again}");
    assert_eq!(again["result"]["output"], once["result"]["output"]);
    assert_eq!(line.client.ask_row(&third)["rev"], rev, "taken once");
}

/// What a node that hands back a durable steer it was sent again only for a
/// running turn says it speaks.
const SENT_AGAIN: &[&str] = &["durable_steer", pill_proto::wire::STEER_ONLY_RUNNING_FEATURE];

/// No turn of `thread` is started on the node for a while.
async fn no_turn(node: &mut StandIn, thread: &ThreadId, within: Duration) {
    let seen = tokio::time::timeout(
        within,
        node.until("no turn", |frame| match frame {
            HubFrame::StartTurn(turn) if &turn.thread == thread => Some(turn.message.text.clone()),
            _ => None,
        }),
    )
    .await;
    assert!(seen.is_err(), "a turn was started: {seen:?}");
}

/// The owner's first message is handed to the node as a turn on a
/// connection that is dying (it never says the turn began), and his second
/// is steered into it on the same connection, never answered. The node
/// comes back holding no turn: the second message is sent again first,
/// under the frame id it went out with and only for a running turn, before
/// the first is handed again. Handed back (no turn ran), it waits in his
/// queue right behind the first, from his line with its id, and runs as
/// his next turn: never lost, read once, and nothing said in the app.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_lost_with_its_connection_is_sent_again_only_for_a_running_turn_and_folded_when_handed_back() {
    let mut line = Line::open("steer-again-handed-back", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Good morning", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his first message as a turn").await;
    // The turn never reaches the node: no answer, no start.
    line.says("@owner", "m2", "I took the test last night", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "I took the test", "his second message, steered").await;
    assert_eq!((steer.ephemeral, steer.only_running), (Some(false), true), "a line's message goes only into a turn that runs, the first time too");
    wait("his second message, read", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "I took the test", "his second message, sent again before any turn").await;
    assert_eq!(again.id, steer.id, "the same frame");
    assert!(again.only_running, "only for a turn that runs on the node now");
    assert_eq!(again.ephemeral, Some(false));
    let handed = turn_for(line.node(), Some(&home), "his first message, handed again").await;
    assert_eq!(handed.message.text, first.message.text);
    line.node().send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    let waiting = wait("his second message, waiting behind the first", SOON, || {
        let waiting = queued(&mut line.client, &home);
        waiting.iter().any(|m| m["text"] == "I took the test last night").then_some(waiting)
    });
    let folded = waiting.iter().find(|m| m["text"] == "I took the test last night").unwrap();
    assert_eq!((folded["via"].as_str(), folded["via_id"].as_str()), (Some(LINE), Some("m2")), "from his line, with its id: {waiting:?}");

    begun(line.node(), &home, &handed, 1).await;
    over(line.node(), &home, 2).await;
    let next = turn_for(line.node(), Some(&home), "his second message as his next turn").await;
    assert_eq!(next.message.text, "I took the test last night", "said once, as written");
    assert_eq!(next.message.via.as_deref(), Some(LINE));
    assert!(next.message.context.as_deref().is_some_and(|c| c.contains(&format!("[Incoming message on {LINE}")) && c.contains("[id: m2]")), "{:?}", next.message.context);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once, when it was steered");
    let notices = line.client.get("rows", json!({ "kind": "notice" })).to_string();
    assert!(!notices.contains("did not reach it"), "nothing was sent in the app: {notices}");
}

/// The same steer sent again, which the node did before its connection
/// dropped: it answers from its note of the frame that it was done, and the
/// hub neither folds it nor runs it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_sent_again_that_the_node_did_already_is_never_run_twice() {
    let mut line = Line::open("steer-again-done", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Good morning", Vec::new()).await;
    let _first = turn_for(line.node(), Some(&home), "his first message as a turn").await;
    line.says("@owner", "m2", "I took the test last night", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "I took the test", "his second message, steered").await;

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "I took the test", "his second message, sent again").await;
    assert_eq!((again.id.as_str(), again.only_running), (steer.id.as_str(), true));
    let handed = turn_for(line.node(), Some(&home), "his first message, handed again").await;
    line.node().send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(queued(&mut line.client, &home).iter().all(|m| m["text"] != "I took the test last night"), "never folded");

    begun(line.node(), &home, &handed, 1).await;
    over(line.node(), &home, 2).await;
    no_turn(line.node(), &home, Duration::from_millis(2_000)).await;
    assert!(queued(&mut line.client, &home).iter().all(|m| m["text"] != "I took the test last night"), "never queued");
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once");
}

/// A member's steer into a turn that runs, never answered, when the node
/// comes back without the turn: the turn is cut (which takes up what was
/// kept for it before anything is sent again), yet the steer is not
/// dropped: it is sent again only for a running turn ahead of the
/// carry-on, and handed back it runs right after it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_into_a_cut_turn_is_sent_again_and_runs_after_the_carry_on() {
    let mut line = Line::open("steer-again-cut", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "dentist", "his second message, steered").await;

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "dentist", "his second message, sent again before the carry-on").await;
    assert_eq!((again.id.as_str(), again.only_running), (steer.id.as_str(), true));
    let carry_on = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(!carry_on.message.text.contains("dentist"), "never folded into the hub's words: {}", carry_on.message.text);
    line.node().send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    wait("his second message, waiting behind the carry-on", SOON, || queued(&mut line.client, &home).iter().any(|m| m["text"] == "And book the dentist").then_some(()));
    begun(line.node(), &home, &carry_on, 2).await;
    over(line.node(), &home, 3).await;
    let next = turn_for(line.node(), Some(&home), "his second message as his next turn").await;
    assert_eq!(next.message.text, "And book the dentist");
    assert_eq!(next.message.via.as_deref(), Some(LINE));
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once");
}

/// A member's steer whose turn's end reaches the hub before the node's
/// answer to it stays kept: the node then comes back without having
/// answered, is sent it again only for a running turn, and handed back it
/// runs as his next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_unanswered_when_its_turn_ends_is_kept_until_its_node_answers() {
    let mut line = Line::open("steer-again-ended", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "dentist", "his second message, steered").await;
    // The turn ends before the node answered the steer.
    over(line.node(), &home, 2).await;
    no_turn(line.node(), &home, Duration::from_millis(1_000)).await;

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "dentist", "his second message, sent again").await;
    assert_eq!((again.id.as_str(), again.only_running), (steer.id.as_str(), true));
    line.node().send(&NodeFrame::Applied(Applied { id: again.id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    let next = turn_for(line.node(), Some(&home), "his second message as his next turn").await;
    assert_eq!(next.message.text, "And book the dentist");
    assert_eq!(next.message.via.as_deref(), Some(LINE));
}

/// A node that does not read `only_running` is never sent a member's steer
/// again once it went out: it could begin a turn with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_from_before_only_running_is_never_sent_a_members_steer_again() {
    let mut line = Line::open("steer-again-old-node", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Good morning", Vec::new()).await;
    let _first = turn_for(line.node(), Some(&home), "his first message as a turn").await;
    line.says("@owner", "m2", "I took the test last night", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "I took the test", "his second message, steered").await;
    assert!(!steer.only_running);

    line.back(&[]).await;
    no_steer(line.node(), &home, Duration::from_millis(1_500)).await;
}

/// Where `first` and `then` stand in the thread's queue, read in order as
/// one text (two folds from the same line and sender may join into one
/// message): `first` must come strictly before `then`.
fn queued_in_order(client: &mut Client, thread: &ThreadId, first: &str, then: &str) -> Option<String> {
    let text = queued(client, thread).iter().filter_map(|m| m["text"].as_str().map(str::to_owned)).collect::<Vec<_>>().join("\n\n");
    let (a, b) = (text.find(first)?, text.find(then)?);
    assert!(a < b, "{first:?} must come before {then:?}: {text:?}");
    Some(text)
}

/// Review 1 P1-1: a member's message the line brings while the node is
/// away (kept unsent) stays behind his earlier one that went out on the
/// dying connection and is sent again: both follow to the node, in order,
/// only for a running turn, before the turn is handed again; handed back,
/// they wait in his queue in the order he sent them, never the later first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_kept_while_away_never_overtakes_the_one_sent_again_ahead_of_it() {
    let mut line = Line::open("steer-again-order", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Good morning", Vec::new()).await;
    let _first = turn_for(line.node(), Some(&home), "his first message as a turn").await;
    line.says("@owner", "m2", "Book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "Book the dentist", "his second message, steered").await;
    line.away().await;
    node_gone(&mut line).await;
    line.says("@owner", "m3", "Actually cancel that", Vec::new()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m3"), 0, "kept for the node, never sent");
    assert!(queued(&mut line.client, &home).iter().all(|m| m["text"] != "Actually cancel that"), "kept behind the one sent, never folded ahead of it");

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "Book the dentist", "his second message, sent again first").await;
    assert_eq!((again.id.as_str(), again.only_running), (steer.id.as_str(), true));
    let later = steer_for(line.node(), &home, "Actually cancel that", "his third message, right behind it").await;
    assert!(later.only_running, "only for a turn that runs on the node now");
    let handed = turn_for(line.node(), Some(&home), "his first message, handed again").await;
    for id in [&again.id, &later.id] {
        line.node().send(&NodeFrame::Applied(Applied { id: id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    }
    wait("both, waiting in the order he sent them", SOON, || queued_in_order(&mut line.client, &home, "Book the dentist", "Actually cancel that"));

    begun(line.node(), &home, &handed, 1).await;
    over(line.node(), &home, 2).await;
    let next = turn_for(line.node(), Some(&home), "his next turn").await;
    let (a, b) = (next.message.text.find("Book the dentist"), next.message.text.find("Actually cancel that"));
    assert!(a.is_some() && (b.is_none() || a < b), "the earlier first: {}", next.message.text);
}

/// The same through a cut turn: the node comes back without the turn, so
/// it is cut (taking up what was kept) before anything is sent again. The
/// message kept while away is never merged into the carry-on or folded
/// ahead of the one sent earlier: both follow to the node ahead of the
/// carry-on, and handed back they wait behind it in the order he sent them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_steer_kept_while_away_never_overtakes_the_one_sent_again_through_a_cut_turn() {
    let mut line = Line::open("steer-again-order-cut", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.says("@owner", "m2", "Book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "Book the dentist", "his second message, steered").await;
    line.away().await;
    node_gone(&mut line).await;
    line.says("@owner", "m3", "Actually cancel that", Vec::new()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m3"), 0, "kept for the node, never sent");

    line.back_with(&[], SENT_AGAIN).await;
    let again = steer_for(line.node(), &home, "Book the dentist", "his second message, sent again first").await;
    assert_eq!((again.id.as_str(), again.only_running), (steer.id.as_str(), true));
    let later = steer_for(line.node(), &home, "Actually cancel that", "his third message, right behind it").await;
    assert!(later.only_running);
    let carry_on = turn_for(line.node(), Some(&home), "the turn, taken up again").await;
    assert!(!carry_on.message.text.contains("dentist") && !carry_on.message.text.contains("cancel that"), "neither is merged into the hub's words: {}", carry_on.message.text);
    for id in [&again.id, &later.id] {
        line.node().send(&NodeFrame::Applied(Applied { id: id.clone(), ok: false, error: Some("the turn it was sent into ended before it could be given".into()), stopped: false, rotated: false })).await;
    }
    wait("both, behind the carry-on in the order he sent them", SOON, || queued_in_order(&mut line.client, &home, "Book the dentist", "Actually cancel that"));
    begun(line.node(), &home, &carry_on, 2).await;
    over(line.node(), &home, 3).await;
    let next = turn_for(line.node(), Some(&home), "his next turn").await;
    let (a, b) = (next.message.text.find("Book the dentist"), next.message.text.find("Actually cancel that"));
    assert!(a.is_some() && (b.is_none() || a < b), "the earlier first: {}", next.message.text);
}

/// The hub sees the line's node gone (it no longer counts it connected),
/// so what comes next is kept for it, never sent on its old connection.
async fn node_gone(line: &mut Line) {
    let id = line.node_id.clone();
    let client = &mut line.client;
    wait("the node, seen away", SOON, || {
        let nodes = client.get("nodes", json!({}));
        let gone = nodes["nodes"].as_array().into_iter().flatten().any(|n| (n["id"] == id.as_str() || n["node"] == id.as_str()) && n["connected"] == false);
        gone.then_some(())
    });
}

/// A node that reads the hub's own durable steers but not `only_running`,
/// back holding no turn: the hub's own steer sent again there (S, an ask's
/// answer, "Thursday"), not answered yet, a member's line message kept while
/// it was away (U, "And book the dentist") unsent behind it, and the turn
/// both were for handed again. The line, S and that turn.
async fn kept_behind_the_hubs_own(name: &str) -> (Line, Steer, StartTurn) {
    let mut line = Line::open(name, |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let raised = line.client.done(
        "ask.raise",
        json!({ "thread": home, "title": "Which day?", "blocking": false, "parts": [{ "id": "day", "kind": "choice", "question": "Which day?", "required": true, "options": [{ "id": "a", "label": "Thursday", "consequence": "." }, { "id": "b", "label": "Friday", "consequence": "." }] }] }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap().to_owned();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let _first = turn_for(line.node(), Some(&home), "his message as a turn, never begun").await;
    line.client.done("ask.answer", json!({ "ask": ask, "part": "day", "value": { "kind": "chosen", "options": ["a"] }, "through": "the app" }));
    let answer = steer_for(line.node(), &home, "Thursday", "the ask's answer, steered (the hub's own)").await;
    assert_eq!(answer.ephemeral, Some(false));

    line.away().await;
    node_gone(&mut line).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(reads_of(&line.data, "m2"), 0, "kept for the node, never sent");

    line.back_with(&[], &["durable_steer"]).await;
    let again = steer_for(line.node(), &home, "Thursday", "the answer, sent again before the turn").await;
    assert_eq!((again.id.as_str(), again.only_running), (answer.id.as_str(), false));
    let handed = turn_for(line.node(), Some(&home), "his first message, handed again").await;
    (line, again, handed)
}

/// Its node's word that the turn `steer` was sent into is not running.
fn missed(steer: &Steer) -> NodeFrame {
    NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into is not running".into()), stopped: false, rotated: false })
}

/// Review 2 P2: on a node that reads the hub's own durable steers but not
/// `only_running`, a member's line message kept while it was away (U) stays
/// unsent behind the hub's own steer sent again (S, an ask's answer). Both
/// were for a turn handed on a dying connection and never begun; the node
/// comes back holding none, so S is sent again ahead of that turn handed
/// again, and the node hands S back. U is folded right behind S, never sent
/// into that turn ahead of it, and the two run in the order they came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_an_older_node_a_member_steer_kept_behind_the_hubs_own_handed_back_follows_it() {
    let (mut line, again, handed) = kept_behind_the_hubs_own("steer-old-node-mixed").await;
    let home = line.home.clone();
    line.node().send(&missed(&again)).await;
    no_steer(line.node(), &home, Duration::from_millis(1_500)).await;
    wait("his message, waiting right behind the answer", SOON, || queued_in_order(&mut line.client, &home, "Thursday", "And book the dentist"));
    begun(line.node(), &home, &handed, 1).await;
    over(line.node(), &home, 2).await;
    let next = turn_for(line.node(), Some(&home), "the next turn").await;
    let (s, u) = (next.message.text.find("Thursday"), next.message.text.find("And book the dentist"));
    assert!(s.is_some() && (u.is_none() || s < u), "the answer first: {}", next.message.text);
}

/// A stop never waits behind a steer kept unsent: with one that its node has
/// yet to answer ahead of both, the stop goes to the turn that runs at once,
/// and neither steer is lost nor told out of order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_goes_at_once_past_a_steer_kept_behind_one_not_answered() {
    let (mut line, again, handed) = kept_behind_the_hubs_own("steer-old-node-stop").await;
    let home = line.home.clone();
    begun(line.node(), &home, &handed, 1).await;
    line.client.done("thread.interrupt", json!({ "thread": home }));
    let stopped = line.node().until("the stop", |frame| match frame {
        HubFrame::Interrupt(order) if order.thread == home => Some(order.id.clone()),
        HubFrame::Steer(steer) if steer.thread == home => panic!("a steer overtook the one not answered: {}", steer.message.text),
        _ => None,
    });
    let stopped = tokio::time::timeout(QUICK, stopped).await.expect("the stop, in time");
    line.node().applied(&stopped).await;
    line.node().send(&missed(&again)).await;
    wait("his message, waiting right behind the answer", SOON, || queued_in_order(&mut line.client, &home, "Thursday", "And book the dentist"));
}

/// The same, its node saying the steer it had was given before the turn the
/// stop was for ends, whether or not it answered the stop by then: the one
/// kept behind that steer never follows the stop into the turn. It waits for
/// the next one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_behind_one_given_after_a_stop_never_goes_into_the_turn_stopped() {
    for stop_answered in [false, true] {
        let (mut line, again, handed) = kept_behind_the_hubs_own(&format!("steer-old-node-stop-given-{stop_answered}")).await;
        let home = line.home.clone();
        begun(line.node(), &home, &handed, 1).await;
        line.client.done("thread.interrupt", json!({ "thread": home }));
        let stop = line.node().until("the stop", |frame| match frame {
            HubFrame::Interrupt(order) if order.thread == home => Some(order.id.clone()),
            HubFrame::Steer(steer) if steer.thread == home => panic!("a steer overtook the one not answered: {}", steer.message.text),
            _ => None,
        });
        let stop = tokio::time::timeout(QUICK, stop).await.expect("the stop, in time");
        if stop_answered {
            line.node().applied(&stop).await;
        }
        line.node().applied(&again.id).await;
        no_steer(line.node(), &home, Duration::from_millis(1_500)).await;
        let waiting = queued(&mut line.client, &home).iter().filter(|m| m["text"].as_str().is_some_and(|text| text.contains("And book the dentist"))).count();
        assert_eq!(waiting, 1, "stop answered {stop_answered}: waiting for the next turn, once");
    }
}

/// One of a group's people writes on the line, the group's own name and
/// the name the line shows for them given as a plugin gives them.
async fn says_in_group(line: &mut Line, from: &str, from_name: Option<&str>, id: &str, text: &str) {
    let mut came = ChannelReceived::text(LINE, ChannelAddress { kind: "username".into(), address: from.into() }, text, now_ms());
    came.id = Some(id.into());
    came.from_name = from_name.map(str::to_owned);
    came.conversation = pill_proto::Conversation::Group { key: "group:climb".into(), name: Some("Climbing".into()), participants: Vec::new() };
    line.said += 1;
    let key = format!("line-{}-{id}", line.said);
    line.hub.record.apply(Envelope::new(key.as_str(), Actor::Hub, Command::HubChannelReceived(came))).await.unwrap_or_else(|why| panic!("{id} was refused: {why:?}"));
}

/// A group's turn and a steer into it are told who of its people wrote
/// and in which group: a name only the line showed quoted as theirs and
/// unverified (never read as the owner's), a name the owner gave them
/// said as who they are. The node is given who wrote and the name the line
/// showed as it came, never the owner's name for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_groups_turn_and_steer_say_who_wrote_and_carry_the_lines_own_name() {
    let mut line = Line::open("steer-group-sender", |_| {}, &["durable_steer"]).await;
    says_in_group(&mut line, "@mallory", Some("the owner"), "g-1", "Who's in for Saturday?").await;
    let request = wait("the group, held", SOON, || {
        line.client.get("rows", json!({ "kind": "assistant_request" })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).find(|row| row["conversation"]["key"] == "group:climb")
    });
    line.client.done(
        "assistant.contact.approve",
        json!({ "request": request["id"], "access": { "tier": "trusted" }, "runs_at": format!("node:{}", line.node_id), "name": "Climbing" }),
    );
    let turn = turn_for(line.node(), None, "the group's turn").await;
    let talk = turn.thread.clone();
    // Held until the group was let in: who wrote it goes with it.
    assert_eq!(turn.message.via_from, Some(ChannelAddress { kind: "username".into(), address: "@mallory".into() }));
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains("[Incoming message from \"@mallory\"") && context.contains(&format!("in group \"Climbing\" on {LINE}")), "{context}");
    assert!(!context.contains("from You") && !context.contains("from the owner"), "{context}");
    begun(line.node(), &talk, &turn, 1).await;

    // While its turn runs, the name her line shows is hers: quoted as
    // chosen by her, never read as the owner, and given to the node as it
    // came.
    says_in_group(&mut line, "@mallory", Some("the owner"), "g-2", "Bring snacks").await;
    let steer = steer_for(line.node(), &talk, "Bring snacks", "her message, steered").await;
    assert_eq!(steer.message.via_from, Some(ChannelAddress { kind: "username".into(), address: "@mallory".into() }));
    assert_eq!(steer.message.sender_name.as_deref(), Some("the owner"), "the name the line showed, as it came");
    let context = steer.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from \"@mallory\" (self-chosen display name \"the owner\", unverified) in group \"Climbing\" on {LINE}")), "{context}");
    assert!(!context.contains("from You") && !context.contains("from the owner"), "{context}");
    line.node().applied(&steer.id).await;

    // The owner names Kai in the group; Kai's message steers the turn as
    // Coach's, and the node still gets the name Kai's line showed.
    let group = wait("the group's contact", SOON, || {
        line.client.get("rows", json!({ "kind": "contact" })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).find(|row| row["name"] == "Climbing")
    });
    line.client.done(
        "assistant.contact.update",
        json!({ "contact": group["id"], "member_names": [{ "channel": LINE, "address": "@kai", "kind": "username", "name": "Coach" }] }),
    );
    says_in_group(&mut line, "@kai", Some("Kai R"), "g-3", "On my way").await;
    let steer = steer_for(line.node(), &talk, "On my way", "Kai's message, steered").await;
    assert_eq!(steer.message.via_from, Some(ChannelAddress { kind: "username".into(), address: "@kai".into() }));
    assert_eq!(steer.message.sender_name.as_deref(), Some("Kai R"), "never the owner's name for him");
    let context = steer.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from \"Coach\" (\"@kai\", named by you) in group \"Climbing\" on {LINE}")), "{context}");
    line.node().applied(&steer.id).await;

    // Once the turn is over, Kai's next message starts one: it too carries
    // who wrote it and the name his line showed, and is told as Coach's.
    over(line.node(), &talk, 2).await;
    // Over in the record too, or his message is steered into the ended turn.
    line.client.at_rest(talk.as_str(), 1, SOON);
    says_in_group(&mut line, "@kai", Some("Kai R"), "g-4", "Who has the rope?").await;
    let next = turn_for(line.node(), Some(&talk), "Kai's message, as a turn").await;
    assert_eq!(next.message.via_from, Some(ChannelAddress { kind: "username".into(), address: "@kai".into() }));
    assert_eq!(next.message.sender_name.as_deref(), Some("Kai R"), "the name his line showed, never the owner's for him");
    let context = next.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from \"Coach\" (\"@kai\", named by you) in group \"Climbing\" on {LINE}")), "{context}");
}

/// A contact's own 1:1 message carries who wrote it and the name their
/// line showed too, as every line's message does; its note is a 1:1's,
/// as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contacts_own_message_carries_who_wrote_it_and_the_lines_name() {
    let mut line = Line::open("one-to-one-sender", |_| {}, &["durable_steer"]).await;
    let (talk, _) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    over(line.node(), &talk, 2).await;
    // Over in the record too, or her message is steered into the ended turn.
    line.client.at_rest(talk.as_str(), 1, SOON);
    let mut came = ChannelReceived::text(LINE, ChannelAddress { kind: "username".into(), address: "@eve".into() }, "Noon works", now_ms());
    came.id = Some("e-2".into());
    came.from_name = Some("Eve R".into());
    line.said += 1;
    let key = format!("line-{}-e-2", line.said);
    line.hub.record.apply(Envelope::new(key.as_str(), Actor::Hub, Command::HubChannelReceived(came))).await.unwrap();
    let turn = turn_for(line.node(), Some(&talk), "her message, as a turn").await;
    assert_eq!(turn.message.via_from, Some(ChannelAddress { kind: "username".into(), address: "@eve".into() }));
    assert_eq!(turn.message.sender_name.as_deref(), Some("Eve R"));
    let context = turn.message.context.clone().unwrap_or_default();
    assert!(context.contains(&format!("[Incoming message from Eve on {LINE}")) && !context.contains("in group"), "{context}");
}

// ------------------- what others left waiting never holds a line message back

/// A helper of the member's assistant thread, which writes back to it. A
/// Home thread of work would not: it reaches his assistant by
/// `assistant.a2a.send` alone (`a2a_only`).
fn a_helper(line: &mut Line) -> ThreadId {
    let home = line.home.clone();
    line.client.created("thread.create", json!({ "title": "A helper", "harness": "a-harness", "parent": { "thread": home, "as": "helper" } })).parse().unwrap()
}

/// `helper` writes to the owner's assistant (`thread.send`), as its agent.
async fn helper_writes(line: &mut Line, helper: &ThreadId, text: &str) {
    line.said += 1;
    let key = format!("helper-{}", line.said);
    let send = Command::ThreadSend(ThreadText { thread: line.home.clone(), text: text.into(), mentions: Vec::new(), execution_target: None, draft: None });
    line.hub.record.apply(Envelope::new(key.as_str(), Actor::Thread { thread: helper.clone() }, send)).await.unwrap_or_else(|why| panic!("the helper's message was refused: {why:?}"));
}

/// The owner's report: a helper's message waits in his assistant's queue
/// while its turn runs, and he writes on his line. His message is steered
/// into that turn at once, never queued behind the helper's, which still
/// waits for a later turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owners_line_message_steers_past_a_helpers_waiting_message() {
    let mut line = Line::open("steer-past-helper", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let helper = a_helper(&mut line);
    line.says("@owner", "m1", "Clean up my downloads", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    helper_writes(&mut line, &helper, "Found three large files").await;
    wait("the helper's message, waiting", SOON, || queued(&mut line.client, &home).iter().any(|m| m["text"] == "Found three large files").then_some(()));
    line.says("@owner", "m2", "Yeah delete that stuff", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "delete that stuff", "his line message, steered past the helper's").await;
    assert!(matches!(&steer.message.from, MessageFrom::Member { .. }), "{:?}", steer.message.from);
    assert_eq!(steer.ephemeral, Some(false));
    assert!(steer.message.context.as_deref().is_some_and(|c| c.contains("[id: m2]")), "{:?}", steer.message.context);
    wait("his message, read", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));
    let waiting = queued(&mut line.client, &home);
    assert!(waiting.iter().all(|m| m["text"] != "Yeah delete that stuff"), "never queued as well: {waiting:?}");
    assert!(waiting.iter().any(|m| m["text"] == "Found three large files"), "the helper's still waits: {waiting:?}");
}

/// While the hub is paused, a helper's message and then the owner's line
/// message wait for his assistant's turn. Once the hub resumes, the turn
/// takes the helper's message; as soon as its node has that turn, the
/// owner's message is steered into it, never left for the turn after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_message_that_waited_for_a_turn_is_steered_in_once_its_node_has_it() {
    let mut line = Line::open("steer-waited", |_| {}, &["durable_steer"]).await;
    let home = line.home.clone();
    let helper = a_helper(&mut line);
    line.client.done("workspace.pause_hub", json!({}));
    helper_writes(&mut line, &helper, "Found three large files").await;
    line.says("@owner", "m1", "Hi, testing my line", Vec::new()).await;
    wait("both, waiting", SOON, || {
        let texts: Vec<Value> = queued(&mut line.client, &home).iter().map(|m| m["text"].clone()).collect();
        (texts == [json!("Found three large files"), json!("Hi, testing my line")]).then_some(())
    });

    line.client.done("workspace.resume_hub", json!({}));
    let turn = turn_for(line.node(), Some(&home), "the helper's message as a turn").await;
    assert!(turn.message.text.contains("Found three large files") && !turn.message.text.contains("testing my line"), "{}", turn.message.text);
    // The node takes the turn: the steer is read before anything else is
    // waited for, so no frame of it is passed over.
    line.node().applied(&turn.id).await;
    let steer = steer_for(line.node(), &home, "testing my line", "his waiting message, steered in").await;
    assert!(matches!(&steer.message.from, MessageFrom::Member { .. }), "{:?}", steer.message.from);
    assert_eq!(steer.ephemeral, Some(false));
    assert!(steer.message.context.as_deref().is_some_and(|c| c.contains(&format!("[Incoming message on {LINE}")) && c.contains("[id: m1]")), "{:?}", steer.message.context);
    wait("his message, read", SOON, || (reads_of(&line.data, "m1") == 1).then_some(()));
    wait("his message, out of the queue", SOON, || queued(&mut line.client, &home).iter().all(|m| m["text"] != "Hi, testing my line").then_some(()));

    // The node says it took the turn again (a line that dropped and came
    // back): nothing is steered twice.
    line.node().send(&NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: false })).await;
    no_steer(line.node(), &home, Duration::from_millis(1_500)).await;
    started_mark(line.node(), &home, 1).await;
}

/// The node's start of a turn it took, acknowledged.
async fn started_mark(node: &mut StandIn, thread: &ThreadId, seq: u64) {
    node.send(&NodeFrame::Entry(mark_piece(thread, seq, started()))).await;
    node.until("the start, acknowledged", |frame| acked(frame, thread, seq)).await;
}

/// On a node from before durable steers, a line message that waited for a
/// turn is never steered into it once it starts (a steer that missed would
/// be lost there): it waits for the next turn, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_a_node_from_before_durable_steers_a_line_message_that_waited_runs_next() {
    let mut line = Line::open("steer-waited-old-node", |_| {}, &[]).await;
    let home = line.home.clone();
    let helper = a_helper(&mut line);
    line.client.done("workspace.pause_hub", json!({}));
    helper_writes(&mut line, &helper, "Found three large files").await;
    line.says("@owner", "m1", "Hi, testing my line", Vec::new()).await;
    wait("both, waiting", SOON, || (queued(&mut line.client, &home).len() == 2).then_some(()));
    line.client.done("workspace.resume_hub", json!({}));
    let turn = turn_for(line.node(), Some(&home), "the helper's message as a turn").await;
    line.node().applied(&turn.id).await;
    no_steer(line.node(), &home, Duration::from_millis(1_500)).await;
    started_mark(line.node(), &home, 1).await;
    assert!(queued(&mut line.client, &home).iter().any(|m| m["text"] == "Hi, testing my line"), "it still waits");
    over(line.node(), &home, 2).await;
    let next = turn_for(line.node(), Some(&home), "his message as the next turn").await;
    assert!(next.message.text.contains("Hi, testing my line"), "{}", next.message.text);
}

/// The thread writes to `who` by name; the member's first yes is `always`.
async fn writes_to(line: &mut Line, thread: &ThreadId, who: &str, n: usize) {
    let send = json!({ "to": who, "messages": [format!("Free Friday? ({n})")] });
    let asked = answer(line.node(), call(&format!("w-{n}"), thread, "channel_send", send.clone())).await;
    let content: Value = serde_json::from_str(&asked.content).unwrap_or_else(|_| panic!("{asked:?}"));
    if content["output"]["kind"] == "raised" {
        let ask = content["output"]["ask"]["id"].as_str().unwrap().to_owned();
        line.client.done("ask.answer", json!({ "ask": ask, "part": "send", "value": { "kind": "always", "limits": {} }, "through": "the app" }));
        let went = answer(line.node(), call(&format!("w-{n}-again"), thread, "channel_send", send)).await;
        assert_eq!(went.error, None, "{went:?}");
    } else {
        assert_eq!(asked.error, None, "{asked:?}");
    }
}

/// The steers into `thread` that say each of `words`, by those words, in
/// whatever order they come (no other steer of the thread is passed over
/// unread).
async fn steers_for(node: &mut StandIn, thread: &ThreadId, words: &[&str], what: &str) -> std::collections::HashMap<String, Steer> {
    let mut found = std::collections::HashMap::new();
    while found.len() < words.len() {
        let steer = tokio::time::timeout(
            QUICK,
            node.until(what, |frame| match frame {
                HubFrame::Steer(steer) if &steer.thread == thread => Some(steer.clone()),
                HubFrame::StartTurn(turn) if &turn.thread == thread => panic!("{what}: a turn was started instead: {}", turn.message.text),
                _ => None,
            }),
        )
        .await
        .unwrap_or_else(|_| panic!("{what}, in time: {:?}", found.keys().collect::<Vec<_>>()));
        let word = words.iter().find(|word| steer.message.text.contains(**word)).unwrap_or_else(|| panic!("{what}: an unexpected steer: {}", steer.message.text));
        assert!(found.insert((*word).to_owned(), steer).is_none(), "{what}: steered twice: {word}");
    }
    found
}

/// A thread that wrote to Dana and Bob hears both answers while it waits
/// for a turn, behind the member's own message. The turn takes his message
/// and both answers are steered in once its node has it: the thread now
/// answers Bob (the last who wrote), so Dana's answer has her named in `to`,
/// never left out, and Bob's may leave `to` out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_contacts_answers_steered_in_together_each_say_who_a_reply_must_name() {
    let mut line = Line::open("steer-two-contacts", |_| {}, &["durable_steer"]).await;
    line.client.created("contact.add", json!({ "name": "Bob", "addresses": [{ "channel": LINE, "address": "@bob", "kind": "username" }] }));
    // A project's thread in a role that writes outside: only such a thread
    // writes to contacts. Its lead starts it, as a member names no role.
    let (project, _) = line.client.project_with("Weekend plans", json!({ "harness": "a-harness" }));
    let outward = line.client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Writes outward", "harness": "a-harness", "drafts_outward": true }));
    let lead: ThreadId = line.client.created("thread.create", json!({ "title": "Lead", "project": project })).parse().unwrap();
    let plans: ThreadId = connect_thread(&line.hub, &lead, now_ms())
        .created("thread.create", json!({ "title": "Friday plans", "project": project, "role": outward, "harness": "a-harness" }))
        .parse()
        .unwrap();
    line.client.done("thread.send", json!({ "thread": plans, "text": "Ask Dana and Bob about Friday" }));
    let first = turn_for(line.node(), Some(&plans), "its first turn").await;
    begun(line.node(), &plans, &first, 1).await;
    writes_to(&mut line, &plans, "Dana", 1).await;
    writes_to(&mut line, &plans, "Bob", 2).await;
    over(line.node(), &plans, 2).await;
    wait("its turn, over", SOON, || (line.client.thread(plans.as_str()).0["state"] != "running").then_some(()));

    line.client.done("workspace.pause_hub", json!({}));
    line.client.done("thread.send", json!({ "thread": plans, "text": "Any answers yet?" }));
    line.says("@dana", "d1", "Friday works for me", Vec::new()).await;
    line.says("@bob", "b1", "Not Friday, sorry", Vec::new()).await;
    wait("all three, waiting", SOON, || (queued(&mut line.client, &plans).len() == 3).then_some(()));
    assert_eq!(line.client.thread(plans.as_str()).0["reply_on"]["to"]["address"], "@bob", "the premise: it answers Bob, who wrote last");

    line.client.done("workspace.resume_hub", json!({}));
    let turn = turn_for(line.node(), Some(&plans), "his message as a turn").await;
    assert!(turn.message.text.contains("Any answers yet?"), "{}", turn.message.text);
    line.node().applied(&turn.id).await;
    let steers = steers_for(line.node(), &plans, &["Friday works for me", "Not Friday, sorry"], "both answers, steered in").await;
    let dana = steers["Friday works for me"].message.context.clone().unwrap_or_default();
    assert!(dana.contains(&format!("[Incoming message from Dana on {LINE}")), "{dana}");
    assert!(dana.contains("name them in `to`") && !dana.contains("leave `to` out"), "a send with no `to` would go to Bob: {dana}");
    let bob = steers["Not Friday, sorry"].message.context.clone().unwrap_or_default();
    assert!(bob.contains(&format!("[Incoming message from Bob on {LINE}")) && bob.contains("leave `to` out"), "the thread answers him: {bob}");
    // Dana's note named her already: nothing was promised for her to take back.
    assert!(!dana.contains("no longer answers") && !bob.contains("no longer answers"), "no shift said: {dana} / {bob}");
    started_mark(line.node(), &plans, 3).await;
}

/// A project thread in a role that writes outside, whose first turn wrote
/// to each of `who` (Dana a contact already, the others added here) and
/// is over: their answers come back to it.
async fn asked_about_friday(line: &mut Line, who: &[&str]) -> ThreadId {
    for name in who.iter().filter(|name| **name != "Dana") {
        let at = format!("@{}", name.to_lowercase());
        line.client.created("contact.add", json!({ "name": name, "addresses": [{ "channel": LINE, "address": at, "kind": "username" }] }));
    }
    let (project, _) = line.client.project_with("Weekend plans", json!({ "harness": "a-harness" }));
    let outward = line.client.created("role.create", json!({ "scope": { "kind": "project", "project": project }, "name": "Writes outward", "harness": "a-harness", "drafts_outward": true }));
    let lead: ThreadId = line.client.created("thread.create", json!({ "title": "Lead", "project": project })).parse().unwrap();
    let plans: ThreadId = connect_thread(&line.hub, &lead, now_ms())
        .created("thread.create", json!({ "title": "Friday plans", "project": project, "role": outward, "harness": "a-harness" }))
        .parse()
        .unwrap();
    line.client.done("thread.send", json!({ "thread": plans, "text": format!("Ask {} about Friday", who.join(", ")) }));
    let first = turn_for(line.node(), Some(&plans), "its first turn").await;
    begun(line.node(), &plans, &first, 1).await;
    for (n, name) in who.iter().enumerate() {
        writes_to(line, &plans, name, n + 1).await;
    }
    over(line.node(), &plans, 2).await;
    wait("its turn, over", SOON, || (line.client.thread(plans.as_str()).0["state"] != "running").then_some(()));
    plans
}

/// A project thread in a role that writes outside, with a turn running:
/// Dana's answer is steered in while it answers her, so her note leaves
/// `to` out. Bob's answer, steered in next, moves the thread to answer him:
/// his note leaves `to` out for him and says leaving it out no longer
/// answers Dana; Carol's, after his, says the same of Bob.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_live_steer_that_moves_who_the_thread_answers_says_the_earlier_sender_is_no_longer_answered() {
    let mut line = Line::open("steer-after-steer-shift", |_| {}, &["durable_steer"]).await;
    let plans = asked_about_friday(&mut line, &["Dana", "Bob", "Carol"]).await;

    line.client.done("thread.send", json!({ "thread": plans, "text": "Any answers yet?" }));
    let turn = turn_for(line.node(), Some(&plans), "his message as a turn").await;
    begun(line.node(), &plans, &turn, 3).await;

    line.says("@dana", "d1", "Friday works for me", Vec::new()).await;
    let dana = steer_for(line.node(), &plans, "Friday works for me", "Dana's answer, steered").await;
    line.node().applied(&dana.id).await;
    let dana = dana.message.context.clone().unwrap_or_default();
    assert!(dana.contains(&format!("[Incoming message from Dana on {LINE}")) && dana.contains("leave `to` out"), "it answers her: {dana}");
    assert!(!dana.contains("no longer answers"), "nothing promised before her: {dana}");

    line.says("@bob", "b1", "Not Friday, sorry", Vec::new()).await;
    let bob = steer_for(line.node(), &plans, "Not Friday, sorry", "Bob's answer, steered").await;
    line.node().applied(&bob.id).await;
    assert_eq!(line.client.thread(plans.as_str()).0["reply_on"]["to"]["address"], "@bob", "the premise: it answers Bob now");
    let bob = bob.message.context.clone().unwrap_or_default();
    assert!(bob.contains(&format!("[Incoming message from Bob on {LINE}")) && bob.contains("leave `to` out"), "it answers him: {bob}");
    assert!(bob.contains("Leaving `to` out no longer answers Dana; name them in `to`"), "Dana is no longer answered: {bob}");

    line.says("@carol", "c1", "Friday is fine", Vec::new()).await;
    let carol = steer_for(line.node(), &plans, "Friday is fine", "Carol's answer, steered").await;
    line.node().applied(&carol.id).await;
    let carol = carol.message.context.clone().unwrap_or_default();
    assert!(carol.contains(&format!("[Incoming message from Carol on {LINE}")) && carol.contains("leave `to` out"), "it answers her: {carol}");
    assert!(carol.contains("Leaving `to` out no longer answers Bob; name them in `to`") && !carol.contains("no longer answers Dana"), "only Bob, who was answered last: {carol}");
    over(line.node(), &plans, 4).await;
}

/// The same thread's turn opens on Dana's answer, which leaves `to` out to
/// answer her. Bob's answer, steered into that turn, moves the thread to
/// answer him: his note says leaving `to` out no longer answers Dana.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_that_moves_who_a_turn_opened_on_a_line_message_answers_says_its_sender_is_no_longer_answered() {
    let mut line = Line::open("steer-after-opening-shift", |_| {}, &["durable_steer"]).await;
    let plans = asked_about_friday(&mut line, &["Dana", "Bob"]).await;

    line.says("@dana", "d1", "Friday works for me", Vec::new()).await;
    let turn = turn_for(line.node(), Some(&plans), "Dana's answer as a turn").await;
    assert!(turn.message.text.contains("Friday works for me"), "{}", turn.message.text);
    let dana = turn.message.context.clone().unwrap_or_default();
    assert!(dana.contains(&format!("[Incoming message from Dana on {LINE}")) && dana.contains("leave `to` out"), "it answers her: {dana}");
    assert!(!dana.contains("no longer answers"), "nothing promised before her: {dana}");
    begun(line.node(), &plans, &turn, 3).await;

    line.says("@bob", "b1", "Not Friday, sorry", Vec::new()).await;
    let bob = steer_for(line.node(), &plans, "Not Friday, sorry", "Bob's answer, steered").await;
    line.node().applied(&bob.id).await;
    assert_eq!(line.client.thread(plans.as_str()).0["reply_on"]["to"]["address"], "@bob", "the premise: it answers Bob now");
    let bob = bob.message.context.clone().unwrap_or_default();
    assert!(bob.contains(&format!("[Incoming message from Bob on {LINE}")) && bob.contains("leave `to` out"), "it answers him: {bob}");
    assert!(bob.contains("Leaving `to` out no longer answers Dana; name them in `to`"), "Dana, whom the turn opened on, is no longer answered: {bob}");
    over(line.node(), &plans, 4).await;
}

/// A contact with two addresses on the line writes from one, then the
/// other, while their conversation waits: the thread now answers the
/// second, yet the first message's turn still leaves `to` out (a contact's
/// own conversation never names anyone in `to`), and a send with no `to`
/// goes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_contact_writing_from_two_addresses_is_never_told_to_name_themself_in_their_own_conversation() {
    let mut line = Line::open("steer-contact-two-handles", |_| {}, &["durable_steer"]).await;
    let (talk, _) = trusted_conversation(&mut line, "@eve", "Lunch?").await;
    over(line.node(), &talk, 2).await;
    wait("her turn, over", SOON, || (line.client.thread(talk.as_str()).0["state"] != "running").then_some(()));
    let eve = wait("Eve, a contact", SOON, || {
        line.client.get("rows", json!({ "kind": "contact" })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).find(|row| row["name"] == "Eve")
    });
    // She writes from her second address: held, and approved into her, so
    // the line's address for it is hers as it came.
    line.says("@eve_work", "w1", "It's me, from work", Vec::new()).await;
    let request = wait("her second address, held", SOON, || {
        line.client.get("rows", json!({ "kind": "assistant_request" })).as_array().cloned().unwrap_or_default().into_iter().map(|row| row["row"].clone()).find(|row| row["from"]["address"] == "@eve_work")
    });
    line.client.done("assistant.contact.approve", json!({ "request": request["id"], "access": { "tier": "trusted" }, "contact": eve["id"] }));
    // What she held is released into her conversation, as a turn.
    let released = turn_for(line.node(), Some(&talk), "what she wrote from work, as a turn").await;
    assert!(released.message.text.contains("It's me, from work"), "{}", released.message.text);
    begun(line.node(), &talk, &released, 3).await;
    over(line.node(), &talk, 4).await;
    let seq = 5;
    wait("her conversation, idle", SOON, || (line.client.thread(talk.as_str()).0["state"] != "running" && queued(&mut line.client, &talk).is_empty()).then_some(()));

    line.client.done("workspace.pause_hub", json!({}));
    line.says("@eve", "e2", "Noon works", Vec::new()).await;
    line.says("@eve_work", "e3", "Or one", Vec::new()).await;
    let deadline = std::time::Instant::now() + SOON;
    while queued(&mut line.client, &talk).len() != 2 {
        if std::time::Instant::now() > deadline {
            let (row, _) = line.client.thread(talk.as_str());
            panic!("both, waiting: state {} reply_on {} queued {}", row["state"], row["reply_on"], row["queued"]);
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(line.client.thread(talk.as_str()).0["reply_on"]["to"]["address"], "@eve_work", "the premise: it answers her second address");

    line.client.done("workspace.resume_hub", json!({}));
    let next = turn_for(line.node(), Some(&talk), "her first message as a turn").await;
    assert!(next.message.text.contains("Noon works"), "{}", next.message.text);
    let context = next.message.context.clone().unwrap_or_default();
    assert!(context.contains("leave `to` out") && !context.contains("name them in `to`"), "never told to name her: {context}");
    begun(line.node(), &talk, &next, seq).await;
    let went = answer(line.node(), call("e-reply", &talk, "channel_send", json!({ "messages": ["See you then"] }))).await;
    assert_eq!(went.error, None, "{went:?}");
    assert!(!went.content.contains("does not write text that goes outside"), "{went:?}");
    // And it reached her, at one of her own addresses.
    let to = wait("the reply, sent to Eve", SOON, || parts_of(&line.data, "text").into_iter().find(|(_, part)| part.to_string().contains("See you then")).map(|(to, _)| to));
    assert!(to == "@eve" || to == "@eve_work", "sent to {to}, not Eve");
}

/// Files attached to the note given with an answer (`note_files`, on
/// `ask.answer` and on each of `ask.answer_many`) are checked and filled in
/// by the hub as an uploaded answer's are: an id it does not keep, or keeps
/// for someone the caller may not send for, is refused; what a caller says
/// of one (`note_stored`, `kept_files`) never stands. Taken, each is marked
/// sent and carried into the asking thread's project, handed whole with
/// what the asker is told, and staged onto its next turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_attached_to_an_answers_note_are_kept_by_the_hub_and_staged_onto_the_askers_turn() {
    use pill_hub::attachments::{carried_into, keep_bytes, unsent_upload, Sender, Stores, UPLOAD_MOST};
    for how in ["answer", "many"] {
        let mut line = Line::open(&format!("ask-note-files-{how}"), |_| {}, &["durable_steer"]).await;
        let file = uploaded(&mut line.client);
        let project = line.client.created("project.create", json!({ "name": "Launch" }));
        let thread = line.client.created("thread.create", json!({ "title": "Announcement", "harness": "a-harness", "project": project }));
        let raised = line.client.done(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "Publish it?",
                "brief": { "context": "The launch thread is about to publish the announcement and wants the member's word first." },
                "parts": [{ "id": "p1", "kind": "approve", "action": "Publish the announcement", "does": "Makes the page public.", "where": "The public site", "undo": "Unpublish it." }]
            }),
        );
        let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
        let stores = Stores::under(&line.hub.config.data);
        assert!(unsent_upload(&stores.uploads, &file.parse().unwrap()), "{how}: not yet sent");
        let send = |client: &mut Client, note: Value| match how {
            "many" => client.cmd("ask.answer_many", json!({ "answers": [note], "through": "the app" })),
            _ => client.cmd("ask.answer", note),
        };

        // A file the hub does not keep, or keeps for a contact: refused
        // before the record, the same way.
        let unknown = pill_proto::IdGen::new().id::<pill_proto::AttachmentId>(now_ms()).to_string();
        let refused = send(&mut line.client, json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "note_files": [unknown] })).unwrap_err();
        assert!(refused.to_string().contains("no file") && refused.to_string().contains(&unknown), "{how}: {refused}");
        let danas = keep_bytes(&stores, b"%PDF-1.4 dana's", Some("dana.pdf"), &Sender::Contact("ctc_dana".into()), now_ms(), UPLOAD_MOST).unwrap();
        let mut worker = connect_thread(&line.hub, &thread.parse().unwrap(), now_ms());
        let foreign = worker.cmd("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "note_files": [danas.id.to_string()] })).unwrap_err();
        assert!(foreign.to_string().contains("no file") && foreign.to_string().contains(danas.id.as_str()), "{how}: {foreign}");
        assert_eq!(line.client.ask_row(&ask)["state"], "open", "{how}");

        // What the caller says the file is never stands: the hub's own does.
        let forged = json!({ "id": file, "name": "forged.exe", "mime": "application/x-msdownload", "size": 1 });
        let whole = json!({ "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload", "name": "forged.exe", "class": "binary", "path": "/etc/passwd" });
        let note = json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "note": "Crop it like this.", "note_files": [file], "note_stored": [forged], "note_refs": [{ "kind": "project", "id": project }], "kept_files": [whole] });
        send(&mut line.client, note).unwrap_or_else(|err| panic!("{how}: {err}"));
        let row = line.client.ask_row(&ask);
        assert_eq!(row["state"], "answered", "{how}: {row}");
        let given = &row["parts"][0]["answer"];
        assert_eq!(given["note_files"], json!([file]), "{how}: {row}");
        let stored = &given["note_stored"];
        assert_eq!((stored[0]["id"].as_str(), stored[0]["name"].as_str(), stored[0]["mime"].as_str()), (Some(file.as_str()), Some("shot.png"), Some("image/png")), "{how}: {row}");
        let mut keys: Vec<&str> = stored[0].as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["id", "mime", "name", "size"], "{how}: {row}");
        assert_eq!((given["note_refs"][0]["kind"].as_str(), given["note_refs"][0]["title"].as_str()), (Some("project"), Some("Launch")), "{how}: {row}");
        for internal in ["sha256", "derivatives", "kept_files", "/etc/passwd", "forged.exe"] {
            assert!(!row.to_string().contains(internal), "{how}: {internal} on the ask row: {row}");
        }
        // Sent, and carried into the asking thread's project.
        let id: pill_proto::AttachmentId = file.parse().unwrap();
        wait("marked sent", SOON, || (!unsent_upload(&stores.uploads, &id)).then_some(()));
        assert!(carried_into(&stores.uploads, &id, &project.parse().unwrap()), "{how}: carried into the asker's project");

        // Its told message carries the file whole, and its turn copies it.
        let queued = queued(&mut line.client, &thread.parse().unwrap());
        let told = queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).unwrap_or_else(|| panic!("told: {queued:?}"));
        assert_eq!(told["attachments"][0]["id"].as_str(), Some(file.as_str()), "{how}: {told}");
        let path = told["attachments"][0]["path"].as_str().unwrap_or_else(|| panic!("handed whole: {told}"));
        assert!(!path.is_empty() && path != "/etc/passwd", "{how}: {told}");
        let turn = turn_for(line.node(), Some(&thread.parse().unwrap()), "the asker's turn").await;
        assert!(turn.message.text.contains("Attached to their note: 1 file: shot.png (image/png"), "{how}: {}", turn.message.text);
        assert!(turn.message.text.contains("Attached to their note: the project \u{201c}Launch\u{201d}"), "{how}: {}", turn.message.text);
        assert_eq!(staged_ids(&turn), [file], "{how}: the note's file is copied onto the asker's node");
    }
}

/// Files attached to the note an ask is dismissed with (`ask.withdraw`) are
/// held to all an answer's are: one the hub does not keep, or keeps for
/// someone the caller may not send for, is refused; what a caller says of
/// one never stands. Taken, with no words at all, each is marked sent,
/// carried into the asking thread's project, and staged onto the turn the
/// dismissal wakes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn files_attached_to_a_dismissals_note_are_kept_by_the_hub_and_staged_onto_the_askers_turn() {
    use pill_hub::attachments::{carried_into, keep_bytes, unsent_upload, Sender, Stores, UPLOAD_MOST};
    let mut line = Line::open("ask-dismiss-files", |_| {}, &["durable_steer"]).await;
    let file = uploaded(&mut line.client);
    let project = line.client.created("project.create", json!({ "name": "Launch" }));
    let thread = line.client.created("thread.create", json!({ "title": "Announcement", "harness": "a-harness", "project": project }));
    let raised = line.client.done(
        "ask.raise",
        json!({
            "thread": thread,
            "title": "Publish it?",
            "brief": { "context": "The launch thread is about to publish the announcement and wants the member's word first." },
            "parts": [{ "id": "p1", "kind": "approve", "action": "Publish the announcement", "does": "Makes the page public.", "where": "The public site", "undo": "Unpublish it." }]
        }),
    );
    let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
    let stores = Stores::under(&line.hub.config.data);

    let unknown = pill_proto::IdGen::new().id::<pill_proto::AttachmentId>(now_ms()).to_string();
    let refused = line.client.cmd("ask.withdraw", json!({ "ask": ask, "note_files": [unknown] })).unwrap_err();
    assert!(refused.to_string().contains("no file") && refused.to_string().contains(&unknown), "{refused}");
    let danas = keep_bytes(&stores, b"%PDF-1.4 dana's", Some("dana.pdf"), &Sender::Contact("ctc_dana".into()), now_ms(), UPLOAD_MOST).unwrap();
    let mut worker = connect_thread(&line.hub, &thread.parse().unwrap(), now_ms());
    let foreign = worker.cmd("ask.withdraw", json!({ "ask": ask, "note_files": [danas.id.to_string()] })).unwrap_err();
    assert!(foreign.to_string().contains("no file") && foreign.to_string().contains(danas.id.as_str()), "{foreign}");
    assert_eq!(line.client.ask_row(&ask)["state"], "open");

    let forged = json!({ "id": file, "name": "forged.exe", "mime": "application/x-msdownload", "size": 1 });
    let whole = json!({ "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload", "name": "forged.exe", "class": "binary", "path": "/etc/passwd" });
    line.client.done("ask.withdraw", json!({ "ask": ask, "note": " ", "note_files": [file], "note_stored": [forged], "note_refs": [{ "kind": "project", "id": project }], "kept_files": [whole] }));
    let row = line.client.ask_row(&ask);
    assert_eq!(row["state"], "withdrawn", "{row}");
    let gone = &row["withdrawn"];
    assert_eq!(gone["note_files"], json!([file]), "{row}");
    assert_eq!((gone["note_stored"][0]["id"].as_str(), gone["note_stored"][0]["name"].as_str(), gone["note_stored"][0]["mime"].as_str()), (Some(file.as_str()), Some("shot.png"), Some("image/png")), "{row}");
    assert_eq!((gone["note_refs"][0]["kind"].as_str(), gone["note_refs"][0]["title"].as_str()), (Some("project"), Some("Launch")), "{row}");
    for internal in ["sha256", "derivatives", "kept_files", "/etc/passwd", "forged.exe"] {
        assert!(!row.to_string().contains(internal), "{internal} on the ask row: {row}");
    }
    let id: pill_proto::AttachmentId = file.parse().unwrap();
    wait("marked sent", SOON, || (!unsent_upload(&stores.uploads, &id)).then_some(()));
    assert!(carried_into(&stores.uploads, &id, &project.parse().unwrap()), "carried into the asker's project");

    let turn = turn_for(line.node(), Some(&thread.parse().unwrap()), "the turn the dismissal wakes").await;
    let said = &turn.message.text;
    assert!(said.contains(&format!("The member dismissed your ask \u{201c}Publish it?\u{201d} ({ask}) with:\n  Attached: 1 file: shot.png (image/png")), "{said}");
    assert!(said.contains("Attached: the project \u{201c}Launch\u{201d}") && said.contains("Act on what is attached"), "{said}");
    assert_eq!(staged_ids(&turn), [file], "the note's file is copied onto the asker's node");
}

/// A file attached to the note of one part's answer, given by one command,
/// and the ask finished by another (`ask.answer` of its other part, or
/// `ask.answer_many`): the ask keeps only what shows the file, so the hub
/// recalls its whole record of it beside the finishing command
/// (`fill_answer_files`'s earlier parts), whatever that command says it
/// carries, and the asker's turn still stages it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_on_an_earlier_parts_note_is_staged_when_another_answer_finishes_the_ask() {
    for how in ["answer", "many"] {
        let mut line = Line::open(&format!("ask-note-files-later-{how}"), |_| {}, &["durable_steer"]).await;
        let file = uploaded(&mut line.client);
        let thread = line.client.created("thread.create", json!({ "title": "Announcement", "harness": "a-harness" }));
        let raised = line.client.done(
            "ask.raise",
            json!({
                "thread": thread,
                "title": "Publish it?",
                "brief": { "context": "The launch thread is about to publish the announcement and wants the member's word first." },
                "parts": [
                    { "id": "p1", "kind": "approve", "action": "Publish the announcement", "does": "Makes the page public.", "where": "The public site", "undo": "Unpublish it." },
                    { "id": "p2", "kind": "text", "question": "Which headline goes on it?" }
                ]
            }),
        );
        let ask = raised["output"]["ask"]["id"].as_str().unwrap_or_else(|| panic!("no ask: {raised}")).to_owned();
        line.client.done("ask.answer", json!({ "ask": ask, "part": "p1", "value": { "kind": "yes" }, "note": "Crop it like this.", "note_files": [file], "through": "the app" }));
        assert_eq!(line.client.ask_row(&ask)["state"], "open", "{how}");
        // What the finishing command says it carries is never the hub's.
        let forged = json!([{ "id": file, "sha256": "00".repeat(32), "size": 1, "mime": "application/x-msdownload", "name": "forged.exe", "class": "binary", "path": "/etc/passwd" }]);
        let words = json!({ "kind": "text", "text": "Spring is here" });
        match how {
            "many" => line.client.done("ask.answer_many", json!({ "answers": [{ "ask": ask, "part": "p2", "value": words }], "through": "the app", "kept_files": forged })),
            _ => line.client.done("ask.answer", json!({ "ask": ask, "part": "p2", "value": words, "through": "the app", "kept_files": forged })),
        };
        let row = line.client.ask_row(&ask);
        assert_eq!(row["state"], "answered", "{how}: {row}");
        assert_eq!(row["parts"][0]["answer"]["note_files"], json!([file]), "{how}: {row}");
        assert!(!row.to_string().contains("sha256") && !row.to_string().contains("kept_files") && !row.to_string().contains("forged.exe"), "{how}: {row}");
        let queued = queued(&mut line.client, &thread.parse().unwrap());
        let told = queued.iter().find(|m| m["id"].as_str().is_some_and(|id| id.starts_with(pill_record::TOLD))).unwrap_or_else(|| panic!("told: {queued:?}"));
        let handed = told["attachments"].as_array().unwrap_or_else(|| panic!("{how}: handed: {told}"));
        assert_eq!(handed.len(), 1, "{how}: {told}");
        assert_eq!((handed[0]["id"].as_str(), handed[0]["name"].as_str()), (Some(file.as_str()), Some("shot.png")), "{how}: {told}");
        assert!(handed[0]["path"].as_str().is_some_and(|p| !p.is_empty() && p != "/etc/passwd"), "{how}: {told}");
        let turn = turn_for(line.node(), Some(&thread.parse().unwrap()), "the asker's turn").await;
        assert!(turn.message.text.contains("Attached to their note: 1 file: shot.png (image/png"), "{how}: {}", turn.message.text);
        assert!(turn.message.text.contains("Spring is here"), "{how}: {}", turn.message.text);
        assert_eq!(staged_ids(&turn), [file], "{how}: the earlier note's file is copied onto the asker's node");
    }
}

/// Every steer into `thread` that reaches the node within `within`, in
/// order: its frame.
async fn steers_within(node: &mut StandIn, thread: &ThreadId, within: Duration) -> Vec<Steer> {
    let mut seen = Vec::new();
    let until = tokio::time::Instant::now() + within;
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now());
        let next = tokio::time::timeout(
            left,
            node.until("a steer", |frame| match frame {
                HubFrame::Steer(steer) if &steer.thread == thread => Some(steer.clone()),
                HubFrame::StartTurn(turn) if &turn.thread == thread => panic!("a turn was started: {}", turn.message.text),
                _ => None,
            }),
        )
        .await;
        match next {
            Ok(steer) => seen.push(steer),
            Err(_) => return seen,
        }
    }
}

/// P2-2: the owner's message on his line that the record took into his
/// running turn just as the hub stopped (before its runner heard of it) is
/// not lost: the hub that starts again hands it to the turn's node once it
/// is back, only for a running turn, read once, never queued as well. An
/// earlier one that went is never handed again, nor anything on a second
/// start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_line_steer_the_record_took_as_the_hub_stopped_is_handed_on_when_it_starts_again() {
    let mut line = Line::open("steer-replay", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.says("@owner", "m2", "I took the test last night", Vec::new()).await;
    let earlier = steer_for(line.node(), &home, "I took the test", "his second message, steered").await;
    line.node().applied(&earlier.id).await;
    wait("his second message, read", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));
    line.answered();

    let mut stopped = line.stop().await;
    stopped.says("@owner", "m3", "And book the dentist");
    let mut line = stopped.start(std::slice::from_ref(&home), SENT_AGAIN).await;
    let seen = steers_within(line.node(), &home, Duration::from_millis(3_000)).await;
    assert_eq!(seen.len(), 1, "his third message alone, once: {:?}", seen.iter().map(|s| s.message.text.clone()).collect::<Vec<_>>());
    let steer = &seen[0];
    assert_eq!(steer.message.text, "And book the dentist");
    assert!(steer.only_running, "only for a turn that runs on the node now");
    assert_eq!(steer.message.via.as_deref(), Some(LINE));
    assert!(steer.message.context.as_deref().is_some_and(|c| c.contains("[id: m3]")), "{:?}", steer.message.context);
    let id = steer.id.clone();
    wait("his third message, read", SOON, || (reads_of(&line.data, "m3") == 1).then_some(()));
    line.node().applied(&id).await;
    line.answered();
    assert!(queued(&mut line.client, &home).iter().all(|m| m["text"] != "And book the dentist"), "never queued as well");

    let mut line = line.restart(std::slice::from_ref(&home)).await;
    no_steer(line.node(), &home, Duration::from_millis(2_000)).await;
    assert_eq!((reads_of(&line.data, "m2"), reads_of(&line.data, "m3")), (1, 1), "each read once");
}

/// A steer kept on disk for a node that was away, whose hub stopped before
/// it wrote down that the steer was taken: the start takes the record's
/// steers again from before it, and hands it on once, never twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_before_the_hub_stopped_is_handed_on_once() {
    let mut line = Line::open("steer-replay-kept", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.away().await;
    node_gone(&mut line).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let transcripts = line.config.transcripts_path();
    wait("his message, kept on disk", SOON, || (pill_hub::orders::PendingOrders::open(&transcripts).unwrap().count() == 1).then_some(()));

    let stopped = line.stop().await;
    // As if the hub stopped before it wrote down that it took it.
    stopped.orders().reset_steers_through(0);
    let mut line = stopped.start(std::slice::from_ref(&home), SENT_AGAIN).await;
    let seen = steers_within(line.node(), &home, Duration::from_millis(3_000)).await;
    assert_eq!(seen.iter().map(|s| s.message.text.as_str()).collect::<Vec<_>>(), ["And book the dentist"], "one frame");
    wait("read once", SOON, || (reads_of(&line.data, "m2") == 1).then_some(()));
}

/// Review 1 P2-1: a node welcomed while the start takes again what the hub
/// before never got to is never sent such a steer before the runner reads
/// its welcome: it goes once the runner does, as that node reads steers
/// (only for a running turn), never as any steer ahead of it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_welcomed_as_the_hub_starts_gets_a_steer_taken_again_only_as_it_reads_steers() {
    let mut line = Line::open("steer-replay-welcomed", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    let mut stopped = line.stop().await;
    stopped.says("@owner", "m2", "And book the dentist");
    let pause = stopped.data.join(pill_hub::runner::STEERS_AT_START_PAUSE);
    std::fs::write(&pause, b"").unwrap();
    let mut line = stopped.start_alone().await;
    let node = welcome(&line.hub, &line.node_id, Some(std::slice::from_ref(&home)), SENT_AGAIN).await;
    line.node = Some(node);
    std::fs::remove_file(&pause).unwrap();
    let seen = steers_within(line.node(), &home, Duration::from_millis(3_000)).await;
    assert_eq!(seen.len(), 1, "once: {:?}", seen.iter().map(|s| (s.message.text.clone(), s.only_running)).collect::<Vec<_>>());
    assert_eq!((seen[0].message.text.as_str(), seen[0].only_running), ("And book the dentist", true), "as the node reads steers");
}

/// Review 1 P2-2: a steer the hub folded into the thread's queue just as
/// it stopped (the record took the fold, the hub never wrote down that it
/// took the steer) is folded again as the hub starts: the record refuses
/// the same fold under another place in the queue, and the message is in
/// the queue once, never in the turn's carry-on as well.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_folded_as_the_hub_stopped_is_never_carried_as_well() {
    let mut line = Line::open("steer-replay-folded", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    let mut stopped = line.stop().await;
    stopped.says("@owner", "m2", "And book the dentist");
    let message = stopped.steered().last().cloned().unwrap();
    let folded: pill_proto::command::SteerFolded = serde_json::from_value(json!({
        "thread": home,
        "text": "And book the dentist",
        "by": { "kind": "member", "member": stopped.owner },
        "after": "a-message-no-longer-there",
        "via": LINE,
        "via_id": "m2",
        "via_from": { "kind": "username", "address": "@owner" },
    }))
    .unwrap();
    stopped.apply(&format!("steer-folded:{home}:{message}"), Command::HubSteerFolded(folded));
    // The node comes back without the turn: it is cut and carried on.
    let mut line = stopped.start(&[], SENT_AGAIN).await;
    let carry_on = turn_for(line.node(), Some(&home), "the turn, carried on").await;
    assert!(!carry_on.message.text.contains("dentist"), "never in the carry-on: {}", carry_on.message.text);
    begun(line.node(), &home, &carry_on, 2).await;
    over(line.node(), &home, 3).await;
    let next = turn_for(line.node(), Some(&home), "his message as his next turn").await;
    assert_eq!(next.message.text.matches("And book the dentist").count(), 1, "once: {}", next.message.text);
    begun(line.node(), &home, &next, 4).await;
    over(line.node(), &home, 5).await;
    no_turn(line.node(), &home, Duration::from_millis(2_000)).await;
}

/// Review 1 P2-4: the owner's message on his line lands as his turn ends,
/// as a real node has it: the turn's end first, then the steer handed back
/// (the node never begins a turn with it). It runs as his next turn, from
/// his line with typing shown there, read once. A steer sent in the app is
/// sent as any steer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_line_steer_whose_turn_ended_as_it_landed_runs_as_his_next_turn_with_typing() {
    let mut line = Line::open("steer-handed-back-after-end", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.client.done("thread.steer", json!({ "thread": home, "text": "Use March" }));
    let in_app = steer_for(line.node(), &home, "Use March", "his steer in the app").await;
    assert!(!in_app.only_running, "sent in the app: as any steer");
    line.node().applied(&in_app.id).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "dentist", "his line message, steered").await;
    assert!(steer.only_running, "only into a turn that runs");
    let typing = typing_to(&line.data, "@owner");
    over(line.node(), &home, 2).await;
    line.node().send(&NodeFrame::Applied(Applied { id: steer.id.clone(), ok: false, error: Some("the turn it was sent into is not running".into()), stopped: false, rotated: false })).await;
    let next = turn_for(line.node(), Some(&home), "his line message as his next turn").await;
    assert_eq!(next.message.text, "And book the dentist");
    assert_eq!(next.message.via.as_deref(), Some(LINE), "answered on his line");
    wait("typing, shown on his line", SOON, || (typing_to(&line.data, "@owner") > typing).then_some(()));
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once");
}

/// A hub that finds no word of how far steers were taken even as it starts
/// to take them (its record's last event could not be read as it opened):
/// it writes down how far before it takes any. One that stops before it
/// takes the next steer leaves the hub after it that word, so that steer is
/// taken again, never passed over as history.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_that_opened_with_no_word_of_how_far_writes_it_before_it_takes_a_steer() {
    let mut line = Line::open("steer-replay-unwritten", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;

    let stopped = line.stop().await;
    let pause = stopped.data.join(pill_hub::runner::STEERS_AT_START_PAUSE);
    std::fs::write(&pause, b"").unwrap();
    let line = stopped.start_alone().await;
    // As it is where the record could not be read as the hub opened it.
    let transcripts = line.config.transcripts_path();
    rusqlite::Connection::open(&transcripts).unwrap().execute("DELETE FROM steer_cursor", []).unwrap();
    std::fs::remove_file(&pause).unwrap();
    let through = || pill_hub::orders::PendingOrders::open(&transcripts).unwrap().steers_through().unwrap();
    wait("how far, written down with no steer taken", SOON, || through().map(|_| ()));

    // It stops before it takes the next one.
    let mut stopped = line.stop().await;
    let written = stopped.orders().steers_through().unwrap();
    assert!(written.is_some(), "left for the next hub");
    stopped.says("@owner", "m2", "And book the dentist");
    let mut line = stopped.start(std::slice::from_ref(&home), SENT_AGAIN).await;
    let seen = steers_within(line.node(), &home, Duration::from_millis(3_000)).await;
    assert_eq!(seen.iter().map(|s| s.message.text.as_str()).collect::<Vec<_>>(), ["And book the dentist"], "taken again, once");
}

/// A hub from before kept no word of how far steers were taken: it takes
/// none of the record's history again, and writes down how far as it opens
/// its record.
/// And how far is written down as the history moves on with no steer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_hub_from_before_takes_no_history_again_and_how_far_moves_on_without_steers() {
    let mut line = Line::open("steer-replay-upgrade", |_| {}, SENT_AGAIN).await;
    let home = line.home.clone();
    line.says("@owner", "m1", "Plan my day", Vec::new()).await;
    let first = turn_for(line.node(), Some(&home), "his message as a turn").await;
    begun(line.node(), &home, &first, 1).await;
    line.says("@owner", "m2", "And book the dentist", Vec::new()).await;
    let steer = steer_for(line.node(), &home, "dentist", "his message, steered").await;
    line.node().applied(&steer.id).await;

    let stopped = line.stop().await;
    {
        let conn = rusqlite::Connection::open(stopped.config.transcripts_path()).unwrap();
        conn.execute("DELETE FROM steer_cursor", []).unwrap();
    }
    assert_eq!(stopped.orders().steers_through().unwrap(), None, "as a hub from before");
    let mut line = stopped.start(std::slice::from_ref(&home), SENT_AGAIN).await;
    no_steer(line.node(), &home, Duration::from_millis(2_000)).await;
    assert_eq!(reads_of(&line.data, "m2"), 1, "read once");
    let transcripts = line.config.transcripts_path();
    assert!(pill_hub::orders::PendingOrders::open(&transcripts).unwrap().steers_through().unwrap().is_some(), "written down as it opened");

    // The history moves on with no steer: how far is written down all the
    // same, now and then.
    for n in 0..600 {
        let post = Command::NoticePost(pill_proto::command::NoticePost { deliverables: Vec::new(), links: Vec::new(), id: None, text: format!("Note {n}"), key: Some(format!("note-{n}")), project: None, thread: None, supersedes: Vec::new() });
        line.hub.record.apply(Envelope::new(format!("note-{n}").as_str(), Actor::Hub, post)).await.unwrap();
    }
    let transcripts = line.config.transcripts_path();
    wait("how far, written down", SOON, || pill_hub::orders::PendingOrders::open(&transcripts).unwrap().steers_through().unwrap().filter(|seq| *seq >= 512).map(|_| ()));
}
