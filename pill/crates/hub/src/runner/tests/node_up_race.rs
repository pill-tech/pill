//! A node's line takes frames from the moment it is put, before the runner
//! has taken its `NodeUp` (itm_01MAH0XH4TWRMW4A7EC0TF79AX): a turn handed in
//! between is made for what that very line's hello said, never for nothing
//! or for what the connection before it read; it goes out once; and one the
//! connection before never took is made again for the newer.

use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use pill_proto::transcript::EntryBody;
use pill_proto::vm::{Isolation, VmDriverKind, VmNetwork, VmReport, VmSettings};
use pill_proto::wire::{
    Applied, EntryFrame, NodeFrame, PreviewMade, PreviewsMade, Steer, TurnMark, TurnOutcome, ATTACHMENT_NOTES_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, HUB_COMPACT_FEATURE, NATIVE_PDF_FEATURE, PREVIEWS_MADE_FEATURE, STAGED_BY_PATH_FEATURE, PROJECT_MENTIONS_FEATURE, DRAINING_SLOTS_FEATURE, HOLDS_BACKGROUND_FEATURE, SESSION_ROTATION_FEATURE, STEER_ONLY_RUNNING_FEATURE, THREAD_ENTRY_FEATURE, WIRE_VERSION,
};
use pill_proto::{Envelope, Output, TurnMention};
use serde_json::json;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use super::*;

const KEY: &str = "the-key-this-node-was-given";
/// Reads a project tag, and takes the hub's handoffs (so is told its slot).
const READS: &[&str] = &["durable_steer", PROJECT_MENTIONS_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, THREAD_ENTRY_FEATURE];
/// From before both.
const OLDER: &[&str] = &["durable_steer"];
const SOON: Duration = Duration::from_secs(20);
/// How long a line is listened to for what must not come.
const A_WHILE: Duration = Duration::from_millis(500);

/// A hub with a paired node and a thread, whose first message waits to be
/// sent ([`World::send`]).
struct World {
    hub: crate::Hub,
    /// The hub's clock, which stands still unless it is moved on.
    clock: Arc<crate::ManualClock>,
    owner: Actor,
    dir: std::path::PathBuf,
    node: NodeId,
    thread: ThreadId,
    project: pill_proto::ProjectId,
}

impl World {
    async fn start(name: &str) -> World {
        World::start_on(name, "a-harness").await
    }

    /// [`World::start`], its thread on `harness`.
    async fn start_on(name: &str, harness: &str) -> World {
        World::start_with(name, harness, None).await
    }

    /// [`World::start_on`], its thread on `model` where one is named.
    async fn start_with(name: &str, harness: &str, model: Option<&str>) -> World {
        World::start_as(name, harness, model, |_| {}).await
    }

    /// [`World::start_with`], its hub set up as `set` leaves it.
    async fn start_as(name: &str, harness: &str, model: Option<&str>, set: impl FnOnce(&mut crate::Config)) -> World {
        let dir = std::env::temp_dir().join(format!("pill-hub-node-up-race-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let clock = Arc::new(crate::ManualClock::at(1_900_000_000_000));
        let mut config = crate::Config::at(&dir);
        set(&mut config);
        let member = crate::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = crate::Hub::start(config, clock.clone()).await.unwrap();
        let owner = Actor::Member { member };
        let made = |id: &'static str, command: Command| {
            let (record, owner) = (hub.record.clone(), owner.clone());
            async move {
                match record.apply(Envelope::new(id, owner, command)).await.unwrap().output {
                    Output::Created { row } => row.id,
                    _ => String::new(),
                }
            }
        };
        let node = made("node", Command::NodePair(serde_json::from_value(json!({ "name": "Studio", "public_key": crate::keys::digest(KEY) })).unwrap())).await;
        made("harness", Command::HarnessAdd(serde_json::from_value(json!({ "name": harness, "version": "1" })).unwrap())).await;
        let project = made("project", Command::ProjectCreate(serde_json::from_value(json!({ "name": "Website" })).unwrap())).await;
        if let Some(model) = model {
            made("model", Command::ModelAdd(serde_json::from_value(json!({ "name": model, "names": { "harnesses": [{ "harness": harness, "name": model }] } })).unwrap())).await;
        }
        let thread = made("thread", Command::ThreadCreate(serde_json::from_value(json!({ "title": "Errands", "harness": harness, "model": model })).unwrap())).await;
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        hub.settle().await;
        World { node: node.parse().unwrap(), thread: thread.parse().unwrap(), project: project.parse().unwrap(), hub, clock, owner, dir }
    }

    /// The owner's message, which tags the project.
    async fn send(&self) {
        self.command("send", "thread.send", self.tagged("Ask @Website")).await;
    }

    /// What says `text`, tagging the project.
    fn tagged(&self, text: &str) -> serde_json::Value {
        json!({ "thread": self.thread, "text": text, "mentions": [{ "kind": "project", "project": self.project }] })
    }

    /// The owner's command `name`, under `id`.
    async fn command(&self, id: &str, name: &str, args: serde_json::Value) {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        self.hub.record.apply(Envelope::new(id, self.owner.clone(), command)).await.unwrap_or_else(|err| panic!("{name}: {err:?}"));
    }

    async fn row(&self) -> Thread {
        let id = self.thread.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the thread")
    }

    /// Waits until `is` holds of the thread's row.
    async fn row_is(&self, what: &str, is: impl Fn(&Thread) -> bool) {
        let until = tokio::time::Instant::now() + SOON;
        loop {
            let row = self.row().await;
            if is(&row) {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "{what}: {row:?}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// The runner stops at `point` once `ask` has it come there: the signal
    /// that lets it go on.
    async fn stopped_at(&self, point: &'static str, ask: impl std::future::Future<Output = ()>) -> Arc<tokio::sync::Notify> {
        let (reached, go) = self.hub.nodes.outbox().pause_at(point);
        ask.await;
        tokio::time::timeout(SOON, reached.notified()).await.unwrap_or_else(|_| panic!("the runner never came to {point}"));
        go
    }

    /// The thread's first turn, begun on `line` and still running there.
    async fn running(&self, line: &mut Dialled) -> StartTurn {
        self.send().await;
        let turn = line.made_and_handed().await;
        line.begin(&turn, 1).await;
        self.shows_open(true).await;
        self.hub.settle().await;
        turn
    }

    /// Waits until the thread's node shows a turn open, or none (`open`).
    async fn shows_open(&self, open: bool) {
        let until = tokio::time::Instant::now() + SOON;
        while self.hub.transcripts.view(&self.thread).is_some_and(|view| view.turn_open) != open {
            assert!(tokio::time::Instant::now() < until, "its turn is open: {open}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// Tells the hub's runner `msg`, and waits until it is done with it and
    /// what it left to the record's writer, waiting for none of it
    /// ([`crate::record::Record::hub_detached`]), is written.
    async fn tell(&self, msg: Msg) {
        self.hub.runner.send(msg).unwrap_or_else(|_| panic!("the runner takes messages"));
        self.hub.settle().await;
        self.hub.record.barrier().await;
    }

    /// The thread's first turn, run to its end on `line`.
    async fn ran(&self, line: &mut Dialled) {
        self.running(line).await;
        line.piece(2, Some(EntryBody::Text { text: "Asked them.".into() }), None).await;
        line.piece(3, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        self.row_is("its first turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
        self.hub.settle().await;
    }

    /// The node dials, its hello saying it reads `features` and that the
    /// turns of `live` still run there.
    async fn dial_running(&self, features: &[&str], live: &[ThreadId]) -> Dialled {
        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}", self.hub.node_address())).await.unwrap();
        let mut hello = json!({ "frame": "hello", "wire": WIRE_VERSION, "node": self.node, "key": KEY, "engine": "stand-in", "version": crate::config::VERSION, "features": features, "live": live });
        if features.contains(&"microvm") {
            hello["microvm"] = json!(VmReport { available: true, reason: None, driver: VmDriverKind::VirtualizationFramework, settings: VmSettings::default(), active: Vec::new() });
        }
        socket.send(Message::Text(hello.to_string())).await.unwrap();
        Dialled { socket, thread: self.thread.clone() }
    }

    /// The node dials and stops in the window: its line put and taking
    /// frames, its `NodeUp` not yet said to the runner until the second
    /// signal is given.
    async fn dial_into_the_window(&self, features: &[&str]) -> (Dialled, Arc<tokio::sync::Notify>) {
        self.dial_running_into_the_window(features, &[]).await
    }

    /// [`World::dial_into_the_window`], saying the turns of `live` still run
    /// there.
    async fn dial_running_into_the_window(&self, features: &[&str], live: &[ThreadId]) -> (Dialled, Arc<tokio::sync::Notify>) {
        let before = self.hub.nodes.outbox().connection(&self.node);
        let (reached, go) = self.hub.nodes.pause_before_still_in();
        let line = self.dial_running(features, live).await;
        tokio::time::timeout(SOON, reached.notified()).await.expect("its line is put");
        let now = self.hub.nodes.outbox().connection(&self.node);
        assert!(now.is_some() && now != before, "the new line is the node's: {before:?}, {now:?}");
        (line, go)
    }

    /// Its `NodeUp` is taken, and all it asked for done.
    async fn up(&self, go: &tokio::sync::Notify) {
        go.notify_one();
        tokio::time::timeout(SOON, async {
            while !self.hub.nodes.online().contains(&self.node) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("shown connected");
        // Said to the runner a few awaits after it is shown: behind every
        // frame of its link-up, which the hub answers in order.
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.hub.settle().await;
    }

    /// The hub stops, and starts again on what it kept.
    async fn restarted(self) -> World {
        self.hub.stop().await;
        let hub = crate::Hub::start(crate::Config::at(&self.dir), self.clock.clone()).await.unwrap();
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        hub.settle().await;
        World { hub, ..self }
    }

    /// The hub stops and starts again (`restarts`), or the node's line `old`
    /// drops: either way the node is away after.
    async fn parted(self, restarts: bool, old: Dialled) -> World {
        if restarts {
            return self.restarted().await;
        }
        drop(old);
        let until = tokio::time::Instant::now() + SOON;
        while self.hub.nodes.online().contains(&self.node) {
            assert!(tokio::time::Instant::now() < until, "its line dropped");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.hub.settle().await;
        self
    }

    /// The thread, its first turn over, handed a compaction ahead of the
    /// message `And now?` on a line that reads `features`: taken by the node,
    /// its start not said.
    async fn compacting(name: &str, features: &[&str]) -> (World, Dialled) {
        let world = World::start_on(name, "claude-code").await;
        let (mut line, go) = world.dial_into_the_window(features).await;
        world.up(&go).await;
        world.ran(&mut line).await;
        world.command("compact", "thread.compact", json!({ "thread": world.thread, "handoff": "Keep the list." })).await;
        world.command("next", "thread.send", world.tagged("And now?")).await;
        let compaction = line.turn().await;
        assert!(compaction.compact.is_some(), "compacted first: {compaction:?}");
        line.applied(&compaction.id).await;
        world.hub.settle().await;
        (world, line)
    }

    /// The notices posted that a message steered missed its turn.
    async fn told_late(&self) -> Vec<String> {
        let posted = self.hub.record.read(|store| store.all::<pill_proto::Notice>()).await.unwrap();
        posted.into_iter().filter(|notice| notice.key.as_deref().is_some_and(|key| key.starts_with("steer-late:"))).map(|notice| notice.text).collect()
    }

    async fn end(self) {
        self.hub.stop().await;
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The node's end of a line.
struct Dialled {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    thread: ThreadId,
}

impl Dialled {
    /// The next frame of the thread's, whatever it orders, if one comes
    /// `within`. The card of a question it was asked is none: it is shown at
    /// once, whatever waits.
    async fn any(&mut self, within: Duration) -> Option<HubFrame> {
        tokio::time::timeout(within, async {
            while let Some(Ok(message)) = self.socket.next().await {
                let Message::Text(text) = message else { continue };
                let Ok(frame) = serde_json::from_str::<HubFrame>(&text) else { continue };
                let of = match &frame {
                    HubFrame::ThreadEntry(card) if matches!(card.entry, EntryBody::PeerAsk { .. }) => continue,
                    HubFrame::CreateThread(create) => &create.thread,
                    HubFrame::Tools(tools) => &tools.thread,
                    HubFrame::ThreadEntry(entry) => &entry.thread,
                    HubFrame::StartTurn(turn) => &turn.thread,
                    HubFrame::Steer(steer) => &steer.thread,
                    HubFrame::Interrupt(order) => &order.thread,
                    _ => continue,
                };
                if *of == self.thread {
                    return Some(frame);
                }
            }
            None
        })
        .await
        .ok()
        .flatten()
    }

    /// The next frame of the thread's that starts or stops a turn, if one
    /// comes `within`.
    async fn next(&mut self, within: Duration) -> Option<HubFrame> {
        let until = tokio::time::Instant::now() + within;
        while let Some(frame) = self.any(until.saturating_duration_since(tokio::time::Instant::now())).await {
            if matches!(frame, HubFrame::StartTurn(_) | HubFrame::Interrupt(_)) {
                return Some(frame);
            }
        }
        None
    }

    /// Every frame of the thread's up to its next turn's start, that start
    /// last.
    async fn until_its_turn(&mut self) -> Vec<HubFrame> {
        let mut heard = Vec::new();
        while let Some(frame) = self.any(SOON).await {
            let last = matches!(frame, HubFrame::StartTurn(_));
            heard.push(frame);
            if last {
                return heard;
            }
        }
        panic!("no turn came: {heard:?}");
    }

    /// The thread's next turn, all before it answered as a node does: made
    /// there, and given its tools. A thread its node never said it made is
    /// one it lost.
    async fn made_and_handed(&mut self) -> StartTurn {
        let heard = self.until_its_turn().await;
        for frame in &heard {
            match frame {
                HubFrame::CreateThread(create) => self.applied(&create.id).await,
                HubFrame::Tools(tools) => self.applied(&tools.id).await,
                _ => {}
            }
        }
        turn_in(&heard).clone()
    }

    /// Nothing at all of the thread's comes on this line for a while.
    async fn hears_nothing(&mut self, why: &str) {
        let heard = self.any(A_WHILE).await;
        assert!(heard.is_none(), "{why}: {heard:?}");
    }

    async fn steer(&mut self) -> Steer {
        match self.any(SOON).await {
            Some(HubFrame::Steer(steer)) => steer,
            other => panic!("not the steer: {other:?}"),
        }
    }

    async fn say(&mut self, frame: NodeFrame) {
        self.socket.send(Message::Text(serde_json::to_string(&frame).unwrap())).await.unwrap();
    }

    async fn applied(&mut self, id: &str) {
        self.say(NodeFrame::Applied(Applied { id: id.to_owned(), ok: true, error: None, stopped: false, rotated: false })).await;
    }

    async fn piece(&mut self, seq: u64, entry: Option<EntryBody>, turn: Option<TurnMark>) {
        let thread = self.thread.clone();
        self.say(NodeFrame::Entry(EntryFrame { thread, seq, at: 1_900_000_000_000, block: seq, open: false, entry, detail: None, turn, ask: None, retract: false })).await;
    }

    /// Takes `turn` and begins it, its start at piece `seq`.
    async fn begin(&mut self, turn: &StartTurn, seq: u64) {
        self.applied(&turn.id).await;
        self.piece(seq, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
    }

    async fn turn(&mut self) -> StartTurn {
        match self.next(SOON).await {
            Some(HubFrame::StartTurn(turn)) => turn,
            other => panic!("not the thread's turn: {other:?}"),
        }
    }

    /// Nothing more of the turn is sent on this line: neither it again nor
    /// a stop of it.
    async fn hears_no_more(&mut self) {
        let more = self.next(A_WHILE).await;
        assert!(more.is_none(), "sent once, and never stopped: {more:?}");
    }
}

/// `turn` is what a node that reads project tags and takes handoffs is sent
/// (`reads`), or what one from before both is.
fn made_for(turn: &StartTurn, reads: bool, project: &pill_proto::ProjectId) {
    let tag = TurnMention::Project { project: project.clone(), name: "Website".into() };
    assert_eq!(turn.message.mentions, if reads { vec![tag] } else { Vec::new() }, "its project tag, as its line reads one");
    assert_eq!(turn.slot_id.is_some(), reads, "its slot, as its line takes handoffs: {:?}", turn.slot_id);
    assert!(turn.message.context.as_deref().unwrap_or_default().contains("@Website"), "told of the project either way");
}

/// A node's first line: a turn handed on it before its `NodeUp` is taken
/// holds all that line reads, and that `NodeUp` neither sends it again nor
/// stops it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_handed_before_the_node_up_holds_what_its_line_reads() {
    let world = World::start("first").await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.send().await;
    let turn = line.turn().await;
    made_for(&turn, true, &world.project);
    world.up(&go).await;
    line.hears_no_more().await;
    world.end().await;
}

/// A node back as another build, its new line in place of the old and its
/// `NodeUp` not yet taken: a turn handed then is made for the new line,
/// neither for what the old one read (an older build would refuse the
/// frame) nor for less than the new one does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_handed_as_a_node_is_back_is_made_for_its_new_line() {
    for (name, was, is) in [("updated", OLDER, READS), ("put-back", READS, OLDER)] {
        let world = World::start(name).await;
        let _old = {
            let (line, go) = world.dial_into_the_window(was).await;
            world.up(&go).await;
            line
        };
        let (mut line, go) = world.dial_into_the_window(is).await;
        world.send().await;
        let turn = line.turn().await;
        made_for(&turn, is == READS, &world.project);
        world.up(&go).await;
        line.hears_no_more().await;
        world.end().await;
    }
}

/// A turn the connection before never took is handed again on the newer
/// one, once, under the same frame id, made again for what that one reads.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_an_ended_line_never_took_is_made_again_for_the_newer() {
    let world = World::start("again").await;
    let (mut old, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.send().await;
    let first = old.turn().await;
    made_for(&first, true, &world.project);
    let (mut line, go) = world.dial_into_the_window(OLDER).await;
    world.up(&go).await;
    let again = line.turn().await;
    assert_eq!(again.id, first.id, "the same frame, which a node does once");
    made_for(&again, false, &world.project);
    line.hears_no_more().await;
    world.end().await;
}

/// A frame made for one connection waits its turn behind what is being
/// written, and is not sent on one that took its place meanwhile.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_frame_made_for_a_replaced_line_is_not_sent_on_the_newer() {
    let world = World::start("pinned").await;
    let (_old, go) = world.dial_into_the_window(READS).await;
    let before = world.hub.nodes.outbox().connection(&world.node).unwrap();
    world.up(&go).await;
    let (mut line, go) = world.dial_into_the_window(OLDER).await;
    let now = world.hub.nodes.outbox().connection(&world.node).unwrap();
    for (id, conn) in [("for-the-old", before), ("for-the-new", now)] {
        let order = HubFrame::Interrupt(ThreadOrder { id: id.into(), thread: world.thread.clone() });
        world.hub.transcripts.send_after_on(&world.node, conn, &order);
    }
    match line.next(SOON).await {
        Some(HubFrame::Interrupt(order)) => assert_eq!(order.id, "for-the-new"),
        other => panic!("not the order for this line: {other:?}"),
    }
    world.up(&go).await;
    world.end().await;
}

/// What `frames` order, in order.
fn kinds(frames: &[HubFrame]) -> Vec<&'static str> {
    frames
        .iter()
        .map(|frame| match frame {
            HubFrame::CreateThread(_) => "create",
            HubFrame::Tools(_) => "tools",
            HubFrame::ThreadEntry(_) => "entry",
            HubFrame::StartTurn(_) => "turn",
            HubFrame::Steer(_) => "steer",
            HubFrame::Interrupt(_) => "stop",
            _ => "other",
        })
        .collect()
}

fn turn_in(frames: &[HubFrame]) -> &StartTurn {
    match frames.last() {
        Some(HubFrame::StartTurn(turn)) => turn,
        other => panic!("not a turn: {other:?}"),
    }
}

/// The node's line replaced while a turn is being handed on it: all that
/// was made for the old line is dropped, nothing of it reaches the new one
/// ahead of its `NodeUp`, and that has each made again for the new line,
/// once and in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_line_is_replaced_as_it_is_handed_is_made_again_whole() {
    for (name, was, is) in [("mid-updated", OLDER, READS), ("mid-put-back", READS, OLDER)] {
        let world = World::start(name).await;
        let (_old, go) = world.dial_into_the_window(was).await;
        world.up(&go).await;
        let on = world.stopped_at("dispatch:linked", world.send()).await;
        let (mut line, go) = world.dial_into_the_window(is).await;
        on.notify_one();
        line.hears_nothing("made for the line before, and its own `NodeUp` still to come").await;
        world.up(&go).await;
        let heard = line.until_its_turn().await;
        assert_eq!(kinds(&heard), ["create", "tools", "turn"], "{name}: each once, in order");
        made_for(turn_in(&heard), is == READS, &world.project);
        line.hears_nothing("handed once").await;
        world.end().await;
    }
}

/// The same for a turn that moves the thread to another harness: the entry
/// that says so goes with the turn, never ahead of it to a line it was not
/// made for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_handoffs_entry_goes_only_with_its_turn() {
    let world = World::start("handoff").await;
    world.command("other-harness", "harness.add", json!({ "name": "b-harness", "version": "1" })).await;
    let (mut old, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.ran(&mut old).await;
    world.command("move", "thread.handoff", json!({ "thread": world.thread, "model": "m-1", "harness": "b-harness" })).await;
    let on = world.stopped_at("dispatch:linked", world.command("next", "thread.send", world.tagged("And now?"))).await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    on.notify_one();
    line.hears_nothing("its entry was made for the line before").await;
    world.up(&go).await;
    let heard = line.until_its_turn().await;
    let turn = turn_in(&heard);
    let generation = turn.handoff.as_ref().expect("moved, its history with it").generation;
    let opened = heard.iter().rev().find_map(|frame| match frame {
        HubFrame::ThreadEntry(entry) => Some(entry),
        _ => None,
    });
    let opened = opened.expect("its entry, ahead of the turn");
    assert_eq!((opened.key.clone(), opened.open), (format!("handoff:{generation}"), true), "said running last: {heard:?}");
    assert_eq!(kinds(&heard).iter().filter(|kind| **kind == "turn").count(), 1);
    world.end().await;
}

/// A turn placed in its node's Isolated VM, the node back as a build from
/// before them ere the turn is handed: never sent there, where it would run
/// on the machine itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_isolated_turn_is_never_handed_to_a_line_that_runs_no_vm() {
    let world = World::start("isolated").await;
    let vm: Vec<&str> = READS.iter().copied().chain(["microvm", "microvm_network"]).collect();
    let (_old, go) = world.dial_into_the_window(&vm).await;
    world.up(&go).await;
    let node = world.node.clone();
    let until = tokio::time::Instant::now() + SOON;
    loop {
        let id = node.clone();
        let row = world.hub.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().unwrap();
        if row.microvm.is_some_and(|vm| vm.available) {
            break;
        }
        assert!(tokio::time::Instant::now() < until, "its VM is in the record");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    world.command("target", "thread.set_target", json!({ "thread": world.thread, "target": format!("vm:{node}") })).await;
    let on = world.stopped_at("dispatch:placed", world.send()).await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    on.notify_one();
    line.hears_nothing("placed in a VM this line does not run").await;
    world.up(&go).await;
    line.hears_nothing("nor once it is taken up").await;
    world.end().await;
}

/// [`isolated_on`]: held to the connection the turn is handed on.
#[test]
fn an_isolated_turn_is_held_to_what_its_line_runs() {
    let none = Speaks::default();
    let vm = Speaks { microvm: true, ..none };
    let told = Speaks { microvm_network: true, ..vm };
    let name = || "Studio".to_owned();
    let on = |network: Option<VmNetwork>| Some(Isolation { key: "thr".into(), compartment: None, label: String::new(), network });
    let off = Some(VmNetwork::OFF);
    let open = Some(VmNetwork::default());
    assert_eq!(isolated_on(None, &none, name), Ok(None), "on the machine itself: nothing to hold it to");
    assert_eq!(isolated_on(on(open), &none, name), Err("Studio runs a version of pill that cannot run an Isolated VM: update it there".to_owned()));
    assert_eq!(isolated_on(on(off), &vm, name), Err("Studio cannot keep this thread's VM off the network: update it".to_owned()));
    assert_eq!(isolated_on(on(open), &vm, name), Ok(on(None)), "no narrower than the default: run, with none named");
    assert_eq!(isolated_on(on(off), &told, name), Ok(on(off)));
}

/// A steer into a running turn as its node's line goes or is replaced,
/// just before it is sent or just after: never sent on the new line ahead
/// of its `NodeUp`, then sent once, made for that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_whose_line_goes_is_sent_once_on_the_next_and_made_for_it() {
    let reads: Vec<&str> = READS.iter().copied().chain([STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, point, gone, is) in [
        ("steer-gone", "steer:ready", true, reads.as_slice()),
        ("steer-gone-older", "steer:ready", true, OLDER),
        ("steer-before", "steer:ready", false, OLDER),
        ("steer-after", "steer:linked", false, OLDER),
        ("steer-after-same", "steer:linked", false, reads.as_slice()),
    ] {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(&reads).await;
        world.up(&go).await;
        world.running(&mut old).await;
        let on = world.stopped_at(point, world.command("steer", "thread.steer", world.tagged("And ask @Website twice"))).await;
        if gone {
            world.hub.nodes.outbox().drop_node(&world.node, "gone, for the test");
            on.notify_one();
            world.hub.settle().await;
        }
        let (mut line, go) = world.dial_running_into_the_window(is, std::slice::from_ref(&world.thread)).await;
        on.notify_one();
        line.hears_nothing("not made for this line, whose `NodeUp` is still to come").await;
        world.up(&go).await;
        let steer = line.steer().await;
        assert_eq!(steer.message.text, "And ask @Website twice", "{name}");
        assert_eq!(steer.message.mentions.len(), usize::from(is != OLDER), "{name}: its project tag, as this line reads one");
        line.hears_nothing("sent once").await;
        world.end().await;
    }
}

/// A steer and a stop the record takes once its node's new line is put, its
/// `NodeUp` still to come, that node back without the turn: neither is sent
/// for the turn that is gone. The stop is that turn's end, and the steer the
/// thread's next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_taken_before_the_node_up_never_reaches_a_turn_that_is_gone() {
    for (name, stopped) in [("steer-for-gone", false), ("steer-and-stop-for-gone", true)] {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(READS).await;
        world.up(&go).await;
        world.running(&mut old).await;
        let (mut line, go) = world.dial_into_the_window(READS).await;
        world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
        if stopped {
            world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
        }
        world.hub.settle().await;
        line.hears_nothing("what this line has live is not known yet").await;
        world.up(&go).await;
        let heard = line.until_its_turn().await;
        assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: never steered into a turn that is gone: {heard:?}");
        let text = &turn_in(&heard).message.text;
        assert!(text.contains("Leave out the hidden ones"), "{name}: in the next message, never lost: {text}");
        if stopped {
            assert_eq!(text, "Leave out the hidden ones", "{name}: the steer alone, never a carry-on");
        }
        world.end().await;
    }
}

/// The same, its node back with the turn still live: each is sent once that
/// `NodeUp` is taken, once and in the order it came.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_taken_before_the_node_up_goes_after_it_to_a_live_turn() {
    let world = World::start("steer-for-live").await;
    let (mut old, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.running(&mut old).await;
    let (mut line, go) = world.dial_running_into_the_window(READS, std::slice::from_ref(&world.thread)).await;
    world.command("steer", "thread.steer", world.tagged("Also the folders")).await;
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    world.hub.settle().await;
    line.hears_nothing("what this line has live is not known yet").await;
    world.up(&go).await;
    assert_eq!(line.steer().await.message.text, "Also the folders");
    assert!(matches!(line.any(SOON).await, Some(HubFrame::Interrupt(_))), "then the stop");
    line.hears_nothing("each sent once").await;
    world.end().await;
}

/// A turn handed on the new line itself before its `NodeUp` is taken: a
/// steer and a stop for it go to it at once, behind it. Its hello could not
/// name that turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_handed_before_the_node_up_is_steered_and_stopped_at_once() {
    let world = World::start("steer-for-handed").await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.send().await;
    line.turn().await;
    world.command("steer", "thread.steer", world.tagged("Also the folders")).await;
    assert_eq!(line.steer().await.message.text, "Also the folders");
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    assert!(matches!(line.any(SOON).await, Some(HubFrame::Interrupt(_))), "stopped there");
    world.up(&go).await;
    world.end().await;
}

/// A turn handed again on the new line before its `NodeUp` is taken, a steer
/// kept from before it was, and a stop kept behind that steer; the node
/// begins the turn before the runner takes the `NodeUp`, whose hello could
/// not name it. Both go to it then, in order: the stop is never dropped with
/// the turn left running.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_for_a_turn_begun_as_its_node_up_waits_is_never_dropped() {
    let world = World::start("stop-for-begun").await;
    let (mut old, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.send().await;
    let first = old.turn().await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.command("steer", "thread.steer", world.tagged("Also the folders")).await;
    world.hub.settle().await;
    line.hears_nothing("handed on the line before: kept").await;
    // Anything that has the thread's turn looked at.
    world.tell(Msg::SandboxReady { thread: world.thread.clone() }).await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.id, first.id, "handed again, never answered");
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    world.hub.settle().await;
    line.hears_nothing("behind the steer kept before it").await;
    // Its frames are read once its `NodeUp` is said to the runner, which
    // takes it only after the turn shows open.
    let held = world.hub.pause_runner().await;
    go.notify_one();
    line.begin(&turn, 1).await;
    world.shows_open(true).await;
    drop(held);
    assert_eq!(line.steer().await.message.text, "Also the folders");
    assert!(matches!(line.any(SOON).await, Some(HubFrame::Interrupt(_))), "then the stop");
    line.hears_nothing("each sent once").await;
    world.end().await;
}

/// How a turn that ended, stopped or not, is said to have.
fn ended_as(outcome: TurnOutcome) -> Option<TurnMark> {
    Some(TurnMark::Ended { outcome, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })
}

impl World {
    /// The thread's turn handed again on a new line that reads `features`,
    /// its `NodeUp` still to come (the signal), with a steer of the member's
    /// kept, unsent, from before it was; and another thread's question, only
    /// for that turn, kept behind it. The node has not begun the turn.
    async fn handed_with_kept(name: &str, features: &[&str]) -> (World, Dialled, StartTurn, Arc<tokio::sync::Notify>) {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(features).await;
        world.up(&go).await;
        world.send().await;
        let first = old.turn().await;
        let (mut line, go) = world.dial_into_the_window(features).await;
        world.command("steer", "thread.steer", world.tagged("Also the folders")).await;
        let asker: ThreadId = world.made("asker", world.owner.clone(), "thread.create", json!({ "title": "Asks", "harness": "a-harness" })).await.parse().unwrap();
        world.made("asked", Actor::Thread { thread: asker }, "thread.ask_peer", json!({ "thread": world.thread, "text": "Which folder is yours?" })).await;
        world.hub.settle().await;
        line.hears_nothing("handed on the line before: kept").await;
        // Anything that has the thread's turn looked at.
        world.tell(Msg::SandboxReady { thread: world.thread.clone() }).await;
        let turn = line.made_and_handed().await;
        assert_eq!(turn.id, first.id, "handed again, never answered");
        line.hears_nothing("what was kept waits for the `NodeUp`").await;
        (world, line, turn, go)
    }

    /// What was kept for the turn handed on `line` goes to it, in order: the
    /// member's steer, then the question.
    async fn kept_goes(&self, line: &mut Dialled) -> [Steer; 2] {
        let steers = [line.steer().await, line.steer().await];
        assert_eq!(steers[0].message.text, "Also the folders");
        assert!(steers[1].message.text.contains("Which folder is yours?"), "then the question: {:?}", steers[1]);
        steers
    }
}

/// A turn handed on the new line before its `NodeUp` is taken, which comes
/// before the node says it began it: what was kept for the turn goes to it
/// then, behind its start, once and in order. None of it is dropped (one
/// only for the turn), nor put into the thread's next message as if it had
/// missed the turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn steers_kept_for_a_turn_handed_and_not_begun_go_to_it_with_the_node_up() {
    let marked: Vec<&str> = READS.iter().copied().chain([STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, reads) in [("kept-unbegun", READS), ("kept-unbegun-marked", marked.as_slice())] {
        let (world, mut line, turn, go) = World::handed_with_kept(name, reads).await;
        world.up(&go).await;
        assert!(!world.hub.transcripts.view(&world.thread).unwrap().turn_open, "{name}: the premise: not begun");
        let steers = world.kept_goes(&mut line).await;
        line.hears_nothing("each sent once").await;
        assert_eq!(world.told_late().await, Vec::<String>::new(), "{name}: it missed nothing");
        assert!(world.row().await.queued.iter().all(|message| message.text != "Also the folders"), "{name}: never queued as well");
        line.begin(&turn, 1).await;
        for steer in &steers {
            line.applied(&steer.id).await;
        }
        world.shows_open(true).await;
        line.piece(2, None, ended_as(TurnOutcome::Completed)).await;
        world.row_is("its turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
        line.hears_no_more().await;
        world.end().await;
    }
}

/// The same, stopped as well before the `NodeUp` is taken: the stop goes to
/// the turn behind what was kept before it, and ends it. Nothing kept is
/// left to begin a turn after that stop.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_for_a_turn_handed_and_not_begun_ends_it_and_starts_none() {
    let (world, mut line, turn, go) = World::handed_with_kept("stop-unbegun", READS).await;
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    world.hub.settle().await;
    line.hears_nothing("behind what was kept before it").await;
    world.up(&go).await;
    let steers = world.kept_goes(&mut line).await;
    let Some(HubFrame::Interrupt(stop)) = line.any(SOON).await else { panic!("then the stop") };
    line.hears_nothing("each sent once").await;
    assert!(world.row().await.turn.is_some(), "its node ends it, not the hub");
    line.begin(&turn, 1).await;
    for id in steers.iter().map(|steer| &steer.id).chain([&stop.id]) {
        line.applied(id).await;
    }
    line.piece(2, None, ended_as(TurnOutcome::Interrupted)).await;
    world.row_is("its turn over", |row| row.turn.is_none() && row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Interrupted)).await;
    line.hears_no_more().await;
    assert!(world.row().await.queued.is_empty(), "nothing left to run after the stop");
    world.end().await;
}

impl World {
    /// A hub that starts again with steers of the member's on disk, each
    /// saying one of `texts`, in order: the first went out to a node the
    /// thread has since left, never answered; none of the rest ever did.
    async fn with_one_sent_elsewhere(name: &str, texts: &[&str]) -> World {
        let world = World::start(name).await;
        world.hub.stop().await;
        let config = crate::Config::at(&world.dir);
        {
            let orders = crate::orders::PendingOrders::open(&config.transcripts_path()).unwrap();
            let left: NodeId = pill_proto::IdGen::new().id(1);
            for (at, text) in texts.iter().enumerate() {
                let order = Order::Steer { id: format!("m-{at}"), by: world.owner.clone(), text: (*text).into(), thread: world.thread.clone(), mentions: Vec::new(), context: None, ephemeral: false, channel: Default::default(), signal: None };
                orders.keep(None, &order);
                if at == 0 {
                    orders.sent(&crate::orders::frame_id(&order), &left);
                }
            }
        }
        let hub = crate::Hub::start(config, world.clock.clone()).await.unwrap();
        crate::mirror(&hub.record, &hub.keys).await.unwrap();
        hub.settle().await;
        World { hub, ..world }
    }

    /// The node takes `turn` and each of `steers`, and runs it to its end:
    /// nothing more goes to it, and none of them was queued as well.
    async fn all_taken(self, mut line: Dialled, turn: &StartTurn, steers: &[Steer]) {
        line.begin(turn, 1).await;
        for steer in steers {
            line.applied(&steer.id).await;
        }
        self.shows_open(true).await;
        line.piece(2, None, ended_as(TurnOutcome::Completed)).await;
        self.row_is("its turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
        line.hears_no_more().await;
        assert!(self.row().await.queued.is_empty(), "never queued as well");
        self.end().await;
    }
}

/// A hub that starts again with a steer that went out to a node its thread
/// has since left, never answered, and one kept unsent behind it: no answer
/// is to come, so neither waits for the turn's end. Both go behind the start
/// of the thread's turn on its own node, once and in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_sent_to_a_node_the_thread_left_holds_back_none_kept_behind_it() {
    let world = World::with_one_sent_elsewhere("sent-elsewhere", &["Use March", "Use April"]).await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.send().await;
    let turn = line.made_and_handed().await;
    let steers = [line.steer().await, line.steer().await];
    assert_eq!(steers.each_ref().map(|steer| steer.message.text.as_str()), ["Use March", "Use April"], "in the order they came");
    line.hears_nothing("each sent once").await;
    world.all_taken(line, &turn, &steers).await;
}

/// The same with nothing kept behind it: it goes right behind the start all
/// the same, so a steer that comes after that follows it, and never
/// overtakes it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_sent_to_a_node_the_thread_left_goes_alone_behind_the_start() {
    let world = World::with_one_sent_elsewhere("sent-elsewhere-alone", &["Use March"]).await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.send().await;
    let turn = line.made_and_handed().await;
    let first = line.steer().await;
    assert_eq!(first.message.text, "Use March", "with none to come behind it");
    world.command("steer", "thread.steer", world.tagged("Use April")).await;
    let second = line.steer().await;
    assert_eq!(second.message.text, "Use April");
    line.hears_nothing("each sent once").await;
    world.all_taken(line, &turn, &[first, second]).await;
}

/// The same, its turn handed on a line whose `NodeUp` is still to come, and
/// a steer come before that is taken: it waits behind the one that went to
/// the node the thread left, and both go to the turn with that `NodeUp`, in
/// order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_before_the_node_up_never_overtakes_one_sent_to_a_node_the_thread_left() {
    let world = World::with_one_sent_elsewhere("sent-elsewhere-window", &["Use March"]).await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.send().await;
    let turn = line.made_and_handed().await;
    world.command("steer", "thread.steer", world.tagged("Use April")).await;
    world.hub.settle().await;
    line.hears_nothing("it waits behind the one before it").await;
    world.up(&go).await;
    let steers = [line.steer().await, line.steer().await];
    assert_eq!(steers.each_ref().map(|steer| steer.message.text.as_str()), ["Use March", "Use April"], "in the order they came");
    line.hears_nothing("each sent once").await;
    world.all_taken(line, &turn, &steers).await;
}

/// A compaction handed on the new line before its `NodeUp` is taken, a steer
/// kept from before it was, and a stop kept behind that steer: with that
/// `NodeUp`, the compaction's start not said yet, the stop goes to it, never
/// dropped with the compaction left running. The steer never does: it waits
/// in the queue.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_for_a_compaction_handed_and_not_begun_reaches_it() {
    let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE, STEER_ONLY_RUNNING_FEATURE]).collect();
    let world = World::start_on("stop-unbegun-compaction", "claude-code").await;
    let (mut old, go) = world.dial_into_the_window(&compacts).await;
    world.up(&go).await;
    world.ran(&mut old).await;
    let world = world.parted(false, old).await;
    world.command("compact", "thread.compact", json!({ "thread": world.thread, "handoff": "Keep the list." })).await;
    world.command("next", "thread.send", world.tagged("And now?")).await;
    world.row_is("its turn waits for its node", |row| row.turn.is_some()).await;
    world.hub.settle().await;
    world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
    world.hub.settle().await;
    let (mut line, go) = world.dial_into_the_window(&compacts).await;
    world.tell(Msg::SandboxReady { thread: world.thread.clone() }).await;
    let compaction = line.turn().await;
    assert!(compaction.compact.is_some(), "the premise: compacted first: {compaction:?}");
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    world.hub.settle().await;
    line.hears_nothing("the premise: kept behind the steer").await;
    world.up(&go).await;
    assert!(!world.hub.transcripts.view(&world.thread).unwrap().turn_open, "the premise: not begun");
    let heard = line.any(SOON).await;
    assert!(matches!(heard, Some(HubFrame::Interrupt(_))), "the stop, and never the steer: {heard:?}");
    line.hears_nothing("sent once").await;
    world.row_is("the steer waits in the queue", |row| row.queued.iter().any(|message| message.text == "Leave out the hidden ones")).await;
    world.end().await;
}

/// The same turn, begun and over before the `NodeUp` is taken, its end not
/// told to the record yet: a steer kept for it goes only so that the node
/// never begins a turn with it, and to a node that does not read that, not
/// at all. Either way it is the thread's next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_for_a_turn_handed_and_over_by_the_node_up_never_begins_one() {
    let marked: Vec<&str> = READS.iter().copied().chain([STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, reads) in [("kept-over-marked", marked.as_slice()), ("kept-over", READS)] {
        let (world, mut line, turn, go) = World::handed_with_kept(name, reads).await;
        let held = world.hub.pause_runner().await;
        go.notify_one();
        line.begin(&turn, 1).await;
        line.piece(2, None, ended_as(TurnOutcome::Completed)).await;
        // Written, and said to the runner, by now.
        tokio::time::sleep(A_WHILE).await;
        let view = world.hub.transcripts.view(&world.thread).unwrap();
        assert!(!view.turn_open && view.ended_seq > view.told_seq, "{name}: the premise: over, and not told");
        drop(held);
        let mut next = None;
        while next.is_none() {
            match line.any(SOON).await {
                Some(HubFrame::Steer(steer)) => {
                    assert!(steer.only_running || steer.ephemeral == Some(true), "{name}: could begin a turn: {steer:?}");
                    assert!(steer.ephemeral == Some(true) || reads != READS, "{name}: sent to a node that does not read it: {steer:?}");
                    line.say(NodeFrame::Applied(Applied { id: steer.id, ok: false, error: Some("the turn it was sent into has ended".into()), stopped: false, rotated: false })).await;
                }
                Some(HubFrame::StartTurn(turn)) => next = Some(turn),
                Some(_) => {}
                None => panic!("{name}: the steer was lost"),
            }
        }
        assert_eq!(next.unwrap().message.text, "Also the folders", "{name}: the next message, never lost");
        world.end().await;
    }
}

/// A turn its node took on the line before, and ran while it was away: its
/// hello names none live, and the turn's start, said right behind it, is
/// written before the runner takes the `NodeUp`. That hello says nothing of
/// it: it is never cut, stopped nor handed again, and ends as it did. One
/// that was open as the node came back without it is cut as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_run_while_its_node_was_away_is_not_cut_for_a_hello_from_before_its_start() {
    for (name, open_before) in [("ran-away", false), ("lost-away", true)] {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(READS).await;
        world.up(&go).await;
        world.send().await;
        let turn = old.made_and_handed().await;
        old.applied(&turn.id).await;
        if open_before {
            old.begin(&turn, 1).await;
            world.shows_open(true).await;
        }
        world.hub.settle().await;
        let (mut line, go) = world.dial_into_the_window(READS).await;
        // Its frames are read once its `NodeUp` is said to the runner, which
        // takes it only after the turn shows open.
        let held = world.hub.pause_runner().await;
        go.notify_one();
        if !open_before {
            line.piece(1, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
            world.shows_open(true).await;
        }
        // Said to the runner by now, whichever it is.
        tokio::time::sleep(A_WHILE).await;
        drop(held);
        if open_before {
            assert!(matches!(line.next(SOON).await, Some(HubFrame::Interrupt(_))), "{name}: stopped there");
            assert_ne!(world.hub.transcripts.view(&world.thread).unwrap().cut_seq, 0, "{name}");
        } else {
            line.hears_no_more().await;
            assert_eq!(world.hub.transcripts.view(&world.thread).unwrap().cut_seq, 0, "{name}");
            line.piece(2, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
            world.row_is("its turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
            let last = world.row().await.last_turn.unwrap();
            assert_eq!(last.how, HowEnded::Completed, "{name}: {last:?}");
            line.hears_no_more().await;
        }
        world.end().await;
    }
}

/// The same turn, stopped by the member while its node was away: what that
/// hello did not name runs there all the same, so the stop kept for it goes
/// to it, whether or not its node had answered its start yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_kept_while_a_node_was_away_reaches_a_turn_begun_since_its_hello() {
    for answered in [false, true] {
        let world = World::start(&format!("stop-away-{answered}")).await;
        let (mut old, go) = world.dial_into_the_window(READS).await;
        world.up(&go).await;
        world.send().await;
        let turn = old.made_and_handed().await;
        if answered {
            old.applied(&turn.id).await;
        }
        world.hub.settle().await;
        let (mut line, go) = world.dial_into_the_window(READS).await;
        world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
        world.hub.settle().await;
        line.hears_nothing("the premise: kept until its `NodeUp` is taken").await;
        let held = world.hub.pause_runner().await;
        go.notify_one();
        if answered {
            line.piece(1, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
        } else {
            line.begin(&turn, 1).await;
        }
        world.shows_open(true).await;
        // Said to the runner by now.
        tokio::time::sleep(A_WHILE).await;
        drop(held);
        let heard = line.next(SOON).await;
        assert!(matches!(heard, Some(HubFrame::Interrupt(_))), "answered {answered}: the stop goes to the turn that runs: {heard:?}");
        world.end().await;
    }
}

/// The same turn, its machine turned off while it was away and the turn over
/// there by now: its message was run, so it leaves the queue as the kept stop
/// settles it, and is never run again once the machine takes work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_run_while_its_node_was_away_and_turned_off_is_never_run_again() {
    let world = World::start("off-ran-away").await;
    let (mut old, go) = world.dial_into_the_window(READS).await;
    world.up(&go).await;
    world.send().await;
    old.made_and_handed().await;
    world.hub.settle().await;
    let (mut line, go) = world.dial_into_the_window(READS).await;
    world.command("off", "node.turn_off", json!({ "node": world.node })).await;
    world.hub.settle().await;
    line.hears_nothing("the premise: its stop is kept until its `NodeUp` is taken").await;
    let row = world.row().await;
    assert!(row.turn.is_some() && row.queued.len() == 1, "the premise: never answered, so still queued: {row:?}");
    let held = world.hub.pause_runner().await;
    go.notify_one();
    line.piece(1, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
    world.shows_open(true).await;
    line.piece(2, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
    world.shows_open(false).await;
    // Said to the runner by now.
    tokio::time::sleep(A_WHILE).await;
    drop(held);
    world.row_is("its turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
    world.hub.settle().await;
    let row = world.row().await;
    assert!(row.queued.is_empty(), "its message was run: {:?}", row.queued);

    world.command("on", "node.resume", json!({ "node": world.node })).await;
    world.hub.settle().await;
    while let Some(frame) = line.next(A_WHILE).await {
        assert!(!matches!(frame, HubFrame::StartTurn(_)), "run once: {frame:?}");
    }
    world.end().await;
}

/// The same turn, steered while its node was away: it may be over there by
/// now, its end on its way, and the node could begin a turn with any other
/// steer. So it goes only for a turn that runs, to a node that reads that,
/// and handed back it is the thread's next message, as it is at once where
/// the node does not. One only for the turn goes as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_while_a_node_was_away_never_begins_a_turn_begun_since_its_hello() {
    let marked: Vec<&str> = READS.iter().copied().chain([STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, reads) in [("steer-away-marked", marked.as_slice()), ("steer-away-folded", READS)] {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(reads).await;
        world.up(&go).await;
        world.send().await;
        let turn = old.made_and_handed().await;
        old.applied(&turn.id).await;
        world.hub.settle().await;
        let (mut line, go) = world.dial_into_the_window(reads).await;
        world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
        world.hub.settle().await;
        line.hears_nothing("the premise: kept until its `NodeUp` is taken").await;
        let held = world.hub.pause_runner().await;
        go.notify_one();
        line.piece(1, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
        world.shows_open(true).await;
        // Said to the runner by now.
        tokio::time::sleep(A_WHILE).await;
        drop(held);
        if reads == READS {
            line.hears_nothing("never sent to a node that could begin a turn with it").await;
        } else {
            let steer = line.steer().await;
            assert!(steer.only_running, "only for a turn that runs there: {steer:?}");
            line.say(NodeFrame::Applied(Applied { id: steer.id, ok: false, error: Some("the turn it was sent into has ended".into()), stopped: false, rotated: false })).await;
        }
        line.piece(2, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        let heard = line.until_its_turn().await;
        assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: {heard:?}");
        assert_eq!(turn_in(&heard).message.text, "Leave out the hidden ones", "{name}: the next message, never lost");
        world.end().await;
    }
}

/// How a steer goes to the turn a node runs, by what its line reads and
/// whether that turn may be over there.
#[test]
fn a_steer_for_a_turn_that_may_be_over_never_begins_one() {
    let none = Speaks::default();
    let durable = Speaks { durable_steer: true, ..none };
    let marked = Speaks { steer_only_running: true, ..durable };
    let steer = |by: Actor, ephemeral: bool| Order::Steer { id: "m-1".into(), by, text: "And the folders".into(), thread: "thr_01JD0000000000000000000001".parse().unwrap(), mentions: Vec::new(), context: None, ephemeral, channel: Default::default(), signal: None };
    let member = || Actor::Member { member: "mem_01JD0000000000000000000001".parse().unwrap() };
    let stop = Order::Interrupt { id: "stop".into(), thread: "thr_01JD0000000000000000000001".parse().unwrap() };
    let modes = |order: &Order, may_be_over: bool| [none, durable, marked].map(|speaks| crate::runner::steer::steer_mode(&speaks, order, may_be_over));
    for may_be_over in [false, true] {
        assert_eq!(modes(&stop, may_be_over), [Some(false); 3], "a stop goes to it either way");
    }
    assert_eq!(modes(&steer(member(), false), false), [Some(false); 3]);
    assert_eq!(modes(&steer(member(), false), true), [None, None, Some(true)]);
    assert_eq!(modes(&steer(Actor::Hub, false), false), [None, Some(false), Some(false)]);
    assert_eq!(modes(&steer(Actor::Hub, false), true), [None, None, Some(true)]);
    assert_eq!(modes(&steer(member(), true), false), [Some(false); 3]);
    assert_eq!(modes(&steer(member(), true), true), [None, Some(false), Some(false)], "only for its turn, as the node reads");
}

/// A steer kept for a node that runs a compaction of the hub's own, the hub
/// restarted since it was handed: never sent into it, whether the node's
/// hello named it or its start came since. It waits behind the message the
/// compaction went ahead of.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_over_a_restart_never_goes_into_a_compaction() {
    let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE, STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, live) in [("steer-compaction-since", false), ("steer-compaction-live", true)] {
        let mut world = World::start_on(name, "claude-code").await;
        let (mut old, go) = world.dial_into_the_window(&compacts).await;
        world.up(&go).await;
        world.ran(&mut old).await;
        world.command("compact", "thread.compact", json!({ "thread": world.thread, "handoff": "Keep the list." })).await;
        world.command("next", "thread.send", world.tagged("And now?")).await;
        let compaction = old.turn().await;
        assert!(compaction.compact.is_some(), "compacted first: {compaction:?}");
        old.applied(&compaction.id).await;
        let started = || Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None });
        if live {
            old.piece(4, None, started()).await;
            world.shows_open(true).await;
        }
        world.hub.settle().await;
        world = world.restarted().await;
        world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
        world.hub.settle().await;
        let named = if live { vec![world.thread.clone()] } else { Vec::new() };
        let (mut line, go) = world.dial_running_into_the_window(&compacts, &named).await;
        let held = world.hub.pause_runner().await;
        go.notify_one();
        if !live {
            line.piece(4, None, started()).await;
            world.shows_open(true).await;
        }
        tokio::time::sleep(A_WHILE).await;
        drop(held);
        line.hears_nothing("neither steered nor stopped").await;
        line.piece(5, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        let heard = line.until_its_turn().await;
        assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: {heard:?}");
        let turn = turn_in(&heard).clone();
        assert!(turn.compact.is_none() && turn.message.text == "And now?", "{name}: the message it went ahead of, first: {turn:?}");
        world.row_is("the steer waits behind it", |row| row.queued.iter().any(|message| message.text == "Leave out the hidden ones")).await;
        world.end().await;
    }
}

/// The same, of a compaction the node's hello names whose start the hub has
/// not heard: after a restart, or after its line alone dropped, that start
/// comes later, or with its end before the `NodeUp` is taken. The steer never
/// goes into it, and its end has the message behind it run.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_never_goes_into_a_compaction_whose_start_is_not_heard() {
    let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE, STEER_ONLY_RUNNING_FEATURE]).collect();
    let started = || Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None });
    let ended = || Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None });
    for (name, restarts, over) in [("steer-unheard-restart", true, false), ("steer-unheard-dropped", false, false), ("steer-unheard-over", true, true)] {
        let (world, old) = World::compacting(name, &compacts).await;
        let world = world.parted(restarts, old).await;
        assert!(!world.hub.transcripts.view(&world.thread).unwrap().turn_open, "{name}: the premise: its start is not heard");
        world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
        world.hub.settle().await;
        let (mut line, go) = world.dial_running_into_the_window(&compacts, std::slice::from_ref(&world.thread)).await;
        if over {
            let held = world.hub.pause_runner().await;
            go.notify_one();
            line.piece(4, None, started()).await;
            line.piece(5, None, ended()).await;
            // Written, and said to the runner, by now.
            tokio::time::sleep(A_WHILE).await;
            drop(held);
        } else {
            world.up(&go).await;
            line.hears_nothing("neither steered, stopped, nor handed the message behind it").await;
            line.piece(4, None, started()).await;
            world.shows_open(true).await;
            line.hears_nothing("nor as its start is heard").await;
            line.piece(5, None, ended()).await;
        }
        let heard = line.until_its_turn().await;
        assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: {heard:?}");
        let turn = turn_in(&heard).clone();
        assert!(turn.compact.is_none() && turn.message.text == "And now?", "{name}: the message it went ahead of, first: {turn:?}");
        world.row_is("the steer waits behind it", |row| row.queued.iter().any(|message| message.text == "Leave out the hidden ones")).await;
        assert_eq!(world.told_late().await, Vec::<String>::new(), "{name}: it missed nothing");
        world.end().await;
    }
}

/// A compaction its node comes back without, its start never heard: a steer
/// kept meanwhile goes behind the message the compaction went ahead of, which
/// has not run, never ahead of it, and nobody is told it missed a turn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_kept_goes_behind_the_message_a_lost_compaction_went_ahead_of() {
    let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE, STEER_ONLY_RUNNING_FEATURE]).collect();
    for (name, restarts) in [("steer-lost-restart", true), ("steer-lost-dropped", false)] {
        let (world, old) = World::compacting(name, &compacts).await;
        let world = world.parted(restarts, old).await;
        world.command("steer", "thread.steer", world.tagged("Leave out the hidden ones")).await;
        world.hub.settle().await;
        let (mut line, go) = world.dial_into_the_window(&compacts).await;
        go.notify_one();
        let heard = line.until_its_turn().await;
        assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: {heard:?}");
        let turn = turn_in(&heard).clone();
        assert!(turn.compact.is_none() && turn.message.text == "And now?", "{name}: its own message first: {turn:?}");
        world.row_is("the steer waits behind it", |row| row.queued.last().is_some_and(|message| message.text == "Leave out the hidden ones")).await;
        assert_eq!(world.told_late().await, Vec::<String>::new(), "{name}: it missed nothing");
        world.end().await;
    }
}

/// A compaction its node took on the line before, begun while it was away:
/// its start is written before the runner takes the `NodeUp` of a hello that
/// names nothing live. It is not lost: never cut nor stopped, and the message
/// behind it runs once it ends. One open before that hello is lost as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compaction_begun_since_its_nodes_hello_is_not_lost() {
    for open_before in [false, true] {
        let world = World::start_on(&format!("compaction-away-{open_before}"), "claude-code").await;
        let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE]).collect();
        let (mut old, go) = world.dial_into_the_window(&compacts).await;
        world.up(&go).await;
        world.ran(&mut old).await;
        world.command("compact", "thread.compact", json!({ "thread": world.thread, "handoff": "Keep the list." })).await;
        world.command("next", "thread.send", world.tagged("And now?")).await;
        let compaction = old.turn().await;
        assert!(compaction.compact.is_some(), "compacted first: {compaction:?}");
        old.applied(&compaction.id).await;
        if open_before {
            old.piece(4, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
            world.shows_open(true).await;
        }
        world.hub.settle().await;
        let (mut line, go) = world.dial_into_the_window(&compacts).await;
        let held = world.hub.pause_runner().await;
        go.notify_one();
        if !open_before {
            line.piece(4, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
            world.shows_open(true).await;
        }
        tokio::time::sleep(A_WHILE).await;
        drop(held);
        if open_before {
            assert!(matches!(line.next(SOON).await, Some(HubFrame::Interrupt(_))), "stopped there");
        } else {
            line.hears_no_more().await;
            assert_eq!(world.hub.transcripts.view(&world.thread).unwrap().cut_seq, 0);
            line.piece(5, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        }
        // The stop of the one lost may be said again ahead of it.
        let heard = line.until_its_turn().await;
        assert!(open_before || !heard.iter().any(|frame| matches!(frame, HubFrame::Interrupt(_))), "never stopped: {heard:?}");
        let turn = turn_in(&heard);
        assert!(turn.compact.is_none() && turn.message.text == "And now?", "its message runs: {turn:?}");
        world.end().await;
    }
}

/// A steer answered on the line before once the new one is put, its `NodeUp`
/// still to come, and another kept behind it: that answer never lets the
/// second out on the new line ahead of its `NodeUp`. The turn live there, it
/// goes to it then, once; gone, into the thread's next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_late_answer_lets_nothing_out_ahead_of_the_node_up() {
    for (name, live) in [("late-answer-live", true), ("late-answer-gone", false)] {
        let world = World::start(name).await;
        let (mut old, go) = world.dial_into_the_window(READS).await;
        world.up(&go).await;
        world.running(&mut old).await;
        world.command("steer", "thread.steer", world.tagged("Also the folders")).await;
        let given = old.steer().await;
        let still: &[ThreadId] = if live { std::slice::from_ref(&world.thread) } else { &[] };
        let (mut line, go) = world.dial_running_into_the_window(READS, still).await;
        world.command("steer-more", "thread.steer", world.tagged("Not the hidden ones")).await;
        world.hub.settle().await;
        world.tell(Msg::Applied { node: world.node.clone(), applied: Applied { id: given.id, ok: true, error: None, stopped: false, rotated: false } }).await;
        line.hears_nothing("what this line has live is not known yet").await;
        world.up(&go).await;
        if live {
            assert_eq!(line.steer().await.message.text, "Not the hidden ones", "{name}");
            line.hears_nothing("sent once").await;
        } else {
            let heard = line.until_its_turn().await;
            assert!(!heard.iter().any(|frame| matches!(frame, HubFrame::Steer(_))), "{name}: never steered into a turn that is gone: {heard:?}");
            let text = &turn_in(&heard).message.text;
            assert!(text.contains("Not the hidden ones"), "{name}: in the next message, never lost: {text}");
        }
        world.end().await;
    }
}

/// A turn's end its node wrote, the runner still to be told of it, and the
/// thread looked at meanwhile: the message that waits is never handed for
/// the turn that is over, but for the one that end asks for. So for a turn
/// the hub handed and for one its node began by itself, and whether the
/// end's mark comes late or never, the stale sweep finding that end.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_waiting_is_never_handed_for_a_turn_whose_end_is_untold() {
    for (name, by_itself, told) in [
        ("end-untold", false, true),
        ("end-untold-begun", true, true),
        ("end-lost", false, false),
        ("end-lost-begun", true, false),
    ] {
        let world = World::start(name).await;
        let (mut line, go) = world.dial_into_the_window(READS).await;
        world.up(&go).await;
        // Its last piece so far.
        let begun = if by_itself {
            world.ran(&mut line).await;
            line.piece(4, None, Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None })).await;
            world.row_is("the turn its node began is let in", |row| row.state == ThreadState::Running && row.turn.is_some()).await;
            world.hub.settle().await;
            4
        } else {
            world.running(&mut line).await;
            1
        };
        let over = world.row().await.turn.expect("its turn runs").to_string();
        world.command("next", "thread.send", world.tagged("And now?")).await;
        world.hub.nodes.outbox().drop_ends_of(&world.thread, true);
        let ended = TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None };
        line.piece(begun + 1, None, Some(ended.clone())).await;
        world.shows_open(false).await;
        world.hub.settle().await;
        // Anything that has the thread's turn looked at.
        world.tell(Msg::SandboxReady { thread: world.thread.clone() }).await;
        line.hears_no_more().await;
        assert_eq!(world.row().await.turn.map(|turn| turn.to_string()).as_deref(), Some(over.as_str()), "{name}: the record is still to be told");
        world.hub.nodes.outbox().drop_ends_of(&world.thread, false);
        if told {
            world.tell(Msg::Mark { thread: world.thread.clone(), seq: begun + 1, mark: ended }).await;
        } else {
            // Seen by one sweep, settled by the next.
            world.tell(Msg::StaleSweep).await;
            world.tell(Msg::StaleSweep).await;
        }
        let next = line.turn().await;
        assert!(!next.id.contains(&over), "{name}: for a turn of its own, not {over}: {}", next.id);
        assert_eq!(next.message.text, "And now?", "{name}");
        line.begin(&next, begun + 2).await;
        world.command("steer", "thread.steer", world.tagged("Twice")).await;
        assert_eq!(line.steer().await.message.text, "Twice", "{name}: steered as any turn");
        world.end().await;
    }
}

/// A compaction handed on a line that was replaced, every thread looked at
/// before the new line's `NodeUp`: never held again on that line, where
/// nothing would end it but its deadline; the message it held back runs as
/// that `NodeUp` is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compaction_lost_with_its_line_is_not_held_on_the_next() {
    let world = World::start_on("compaction", "claude-code").await;
    let compacts: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE]).collect();
    let (mut old, go) = world.dial_into_the_window(&compacts).await;
    world.up(&go).await;
    world.ran(&mut old).await;
    world.command("compact", "thread.compact", json!({ "thread": world.thread, "handoff": "Keep the list." })).await;
    world.command("next", "thread.send", world.tagged("And now?")).await;
    let compaction = old.turn().await;
    assert!(compaction.compact.is_some(), "compacted first: {compaction:?}");
    let (mut line, go) = world.dial_into_the_window(&compacts).await;
    world.hub.runner.send(Msg::Reconcile { node: None, conn: None }).unwrap_or_else(|_| panic!("the runner takes messages"));
    world.hub.settle().await;
    line.hears_nothing("its `NodeUp` decides").await;
    world.up(&go).await;
    let turn = line.turn().await;
    assert!(turn.compact.is_none() && turn.message.text == "And now?", "its message runs: {turn:?}");
    world.end().await;
}

/// Takes a turn's files, and a steer again after a reconnect.
const TAKES_FILES: &[&str] = &["durable_steer", STEER_ONLY_RUNNING_FEATURE, ATTACHMENT_NOTES_FEATURE, NATIVE_PDF_FEATURE, PREVIEWS_MADE_FEATURE];

fn pdf(name: &str, pages: u32, size: u64) -> pill_proto::AttachmentMeta {
    pill_proto::AttachmentMeta { class: pill_proto::AttachmentClass::Pdf, pages: Some(pages), ..kept(name, "application/pdf", size, None) }
}

impl World {
    /// A world whose thread runs in Claude Code, on a model that takes all
    /// Claude Code sends: images, and 100 pages and 22 MiB of PDFs in all.
    /// Up, though no account serves it: Claude Code runs it on its own sign-in.
    async fn with_files(name: &str) -> World {
        World::with_files_on(name, "claude-code").await
    }

    /// [`World::with_files`], in `harness`, on a model that takes all that
    /// one sends.
    async fn with_files_on(name: &str, harness: &str) -> World {
        World::with_files_as(name, harness, |_| {}).await
    }

    /// [`World::with_files_on`], its hub set up as `set` leaves it.
    async fn with_files_as(name: &str, harness: &str, set: impl FnOnce(&mut crate::Config)) -> World {
        let world = World::start_as(name, harness, Some("m-files"), set).await;
        let input = serde_json::to_string(&crate::attachments::harness_input(harness)).unwrap();
        let record = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
        record.busy_timeout(SOON).unwrap();
        let changed = record.execute("UPDATE r_model SET body = json_set(body, '$.input', json(?1), '$.state', json('{\"state\":\"up\"}')) WHERE json_extract(body, '$.name') = 'm-files'", [&input]).unwrap();
        assert_eq!(changed, 1, "the model says what it takes");
        world
    }

    /// The owner's message `text` with `file`, into the running turn
    /// (`steer`) or as the next.
    async fn send_file(&self, id: &str, text: &str, file: &pill_proto::AttachmentMeta, steer: bool) {
        self.command(id, "thread.send_attached", json!({ "thread": self.thread, "text": text, "attachments": [file.id], "stored": [file], "steer": steer })).await;
    }
}

/// How many of a message's files go natively, and what is said of them.
fn native(message: &pill_proto::wire::TurnMessage) -> (usize, String) {
    (message.attachments.len(), message.attachment_notes.clone().unwrap_or_default())
}

/// A turn made again as its line is replaced before its node took it
/// carries its PDF natively again, by its pages and by its bytes: what the
/// dropped frame held is not held twice. Taken, it counts once: what is
/// left is exactly the rest.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_made_again_for_a_new_line_counts_its_files_once() {
    for (name, file, rest) in [("files-pages", pdf("deck.pdf", 60, 1 << 20), pdf("rest.pdf", 40, 1 << 20)), ("files-bytes", pdf("scan.pdf", 3, 12 << 20), pdf("rest.pdf", 3, 10 << 20))] {
        let world = World::with_files(name).await;
        let (mut old, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.ran(&mut old).await;
        world.send_file("deck", "Read this", &file, false).await;
        let first = old.turn().await;
        assert_eq!(native(&first.message).0, 1, "{name}: {:?}", first.message);
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        let again = line.turn().await;
        assert_eq!(again.id, first.id, "{name}: the same frame");
        assert_eq!(native(&again.message).0, 1, "{name}: natively again: {:?}", again.message);
        line.begin(&again, 4).await;
        world.shows_open(true).await;
        world.hub.settle().await;
        world.send_file("rest", "And this", &rest, true).await;
        let steer = line.steer().await;
        assert_eq!(native(&steer.message).0, 1, "{name}: just what is left: {:?}", steer.message);
        line.applied(&steer.id).await;
        world.hub.settle().await;
        world.send_file("more", "And one more", &pdf("more.pdf", 1, 1 << 10), true).await;
        let (count, notes) = native(&line.steer().await.message);
        assert!(count == 0 && notes.contains("together"), "{name}: nothing is left: {notes}");
        world.end().await;
    }
}

/// The same of a steer sent again on its node's next line; and of one its
/// node hands back, whose file goes natively with the next message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_steer_made_again_or_handed_back_counts_its_files_once() {
    for (name, file, rest) in [("steer-pages", pdf("deck.pdf", 60, 1 << 20), pdf("rest.pdf", 40, 1 << 20)), ("steer-bytes", pdf("scan.pdf", 3, 12 << 20), pdf("rest.pdf", 3, 10 << 20))] {
        let world = World::with_files(name).await;
        let (mut old, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.running(&mut old).await;
        world.send_file("deck", "Read this", &file, true).await;
        let first = old.steer().await;
        assert_eq!(native(&first.message).0, 1, "{name}: {:?}", first.message);
        let (mut line, go) = world.dial_running_into_the_window(TAKES_FILES, std::slice::from_ref(&world.thread)).await;
        world.up(&go).await;
        let again = line.steer().await;
        assert_eq!(again.id, first.id, "{name}: the same frame");
        assert_eq!(native(&again.message).0, 1, "{name}: natively again: {:?}", again.message);
        // It missed its turn: nothing of it was held, so it is all there
        // for the message it goes in next.
        line.say(NodeFrame::Applied(Applied { id: again.id, ok: false, error: Some("no turn runs".into()), stopped: false, rotated: false })).await;
        world.hub.settle().await;
        line.piece(2, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        let next = line.turn().await;
        assert_eq!(native(&next.message).0, 1, "{name}: natively in the next message: {:?}", next.message);
        line.begin(&next, 3).await;
        world.shows_open(true).await;
        world.hub.settle().await;
        world.send_file("rest", "And this", &rest, true).await;
        let steer = line.steer().await;
        assert_eq!(native(&steer.message).0, 1, "{name}: counted once: {:?}", steer.message);
        world.end().await;
    }
}

/// A photo its node may make a preview of keeps the most that may take of
/// what the session holds, until its node says what it made: a PDF that
/// fits only beside what was made goes natively then, and not before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_node_made_of_a_file_is_all_it_counts() {
    // What the photo's preview took, where its node says; whether 19 MiB
    // more fit within 22.
    for (name, made, fits) in [("made-untold", None, false), ("made-none", Some(0), true), ("made-small", Some(1 << 20), true), ("made-large", Some(3_900_000), false)] {
        let world = World::with_files(name).await;
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.ran(&mut line).await;
        let photo = kept("IMG_0454.heic", "image/heic", 2 << 20, Some((4032, 3024)));
        world.send_file("photo", "Look", &photo, false).await;
        let turn = line.turn().await;
        assert_eq!(turn.message.staged.iter().map(|file| file.native_preview_max_bytes).collect::<Vec<_>>(), [Some(crate::attachments::CLAUDE_IMAGE_RAW_MOST)], "{name}");
        if let Some(size) = made {
            line.say(NodeFrame::PreviewsMade(PreviewsMade { id: turn.id.clone(), thread: world.thread.clone(), made: vec![PreviewMade { attachment: photo.id.clone(), size }] })).await;
        }
        line.begin(&turn, 4).await;
        world.shows_open(true).await;
        world.hub.settle().await;
        world.send_file("scan", "And this", &pdf("scan.pdf", 3, 19 << 20), true).await;
        let steer = line.steer().await;
        assert_eq!(native(&steer.message).0 == 1, fits, "{name}: {:?}", steer.message);
        world.end().await;
    }
}

/// A steer's file stays counted when a machine that does not run the thread
/// (the one it left, say) refuses that steer late: the same frame is the
/// thread's own machine's to answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refusal_from_a_machine_the_thread_left_takes_nothing_off_its_count() {
    for own in [false, true] {
        let world = World::with_files(&format!("refused-by-own-{own}")).await;
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.running(&mut line).await;
        world.send_file("deck", "Read this", &pdf("deck.pdf", 60, 1 << 20), true).await;
        let steer = line.steer().await;
        assert_eq!(native(&steer.message).0, 1, "{:?}", steer.message);
        let node = if own { world.node.clone() } else { pill_proto::IdGen::new().id(7) };
        world.tell(Msg::Applied { node, applied: Applied { id: steer.id, ok: false, error: Some("no turn runs".into()), stopped: false, rotated: false } }).await;
        world.send_file("rest", "And this", &pdf("rest.pdf", 50, 1 << 20), true).await;
        let next = line.steer().await;
        let (count, notes) = native(&next.message);
        assert_eq!(count == 1, own, "its own machine alone gives the pages back (own {own}): {notes}");
        world.end().await;
    }
}

/// The start of a turn over long since, come again as a new turn's frame is
/// on its way, says nothing of that frame: its file, still to come into the
/// session, stays counted through a compaction before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_start_already_over_takes_no_frame_on_its_way() {
    let world = World::with_files("start-over").await;
    let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
    world.up(&go).await;
    world.ran(&mut line).await;
    world.send_file("deck", "Read this", &pdf("deck.pdf", 60, 1 << 20), false).await;
    let turn = line.turn().await;
    assert_eq!(native(&turn.message).0, 1, "{:?}", turn.message);
    world.tell(Msg::Mark { thread: world.thread.clone(), seq: 1, mark: TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None } }).await;
    world.tell(Msg::Compacted { thread: world.thread.clone(), seq: 3, before_tokens: None, after_tokens: None, trigger: None, at: 1_900_000_000_000 }).await;
    line.begin(&turn, 4).await;
    world.shows_open(true).await;
    world.hub.settle().await;
    world.send_file("rest", "And this", &pdf("rest.pdf", 50, 1 << 20), true).await;
    let (count, notes) = native(&line.steer().await.message);
    assert!(count == 0 && notes.contains("together"), "the 60 pages are held: {notes}");
    world.end().await;
}

/// A turn stopped before its node said a word of it, which had taken it all
/// the same: once it says so, the turn after it by then, its file counts.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_ended_unheard_counts_its_file_once_its_node_says_it_took_it() {
    for took in [true, false] {
        let world = World::with_files(&format!("unheard-{took}")).await;
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.ran(&mut line).await;
        world.send_file("deck", "Read this", &pdf("deck.pdf", 60, 1 << 20), false).await;
        let unheard = line.turn().await;
        assert_eq!(native(&unheard.message).0, 1, "{:?}", unheard.message);
        world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
        let Some(HubFrame::Interrupt(stop)) = line.next(SOON).await else { panic!("not stopped") };
        line.applied(&stop.id).await;
        world.row_is("its turn ended, unheard", |row| row.turn.is_none()).await;
        world.hub.settle().await;
        world.command("next", "thread.send", json!({ "thread": world.thread, "text": "Something else" })).await;
        let next = line.turn().await;
        assert_ne!(next.id, unheard.id);
        assert_eq!(native(&next.message).0, 0, "the premise: its file goes with it no more: {:?}", next.message);
        if took {
            line.applied(&unheard.id).await;
        }
        line.begin(&next, 4).await;
        world.shows_open(true).await;
        world.hub.settle().await;
        world.send_file("rest", "And this", &pdf("rest.pdf", 50, 1 << 20), true).await;
        let (count, notes) = native(&line.steer().await.message);
        assert_eq!(count == 0, took, "took {took}: {notes}");
        world.end().await;
    }
}

impl World {
    /// The thread's next turn handed on `line` with a PDF of 60 pages of the
    /// 100 its session may hold, its node saying nothing of it; the turn.
    async fn hands_a_deck(&self, line: &mut Dialled) -> (StartTurn, pill_proto::TurnId) {
        self.send_file("deck", "Read this", &pdf("deck.pdf", 60, 1 << 20), false).await;
        let turn = line.turn().await;
        assert_eq!(native(&turn.message).0, 1, "{:?}", turn.message);
        let named = self.row().await.turn.expect("it runs, for the record");
        assert!(turn.id.contains(named.as_str()), "the premise: its frame names it: {}", turn.id);
        (turn, named)
    }

    /// Whether the session holds the 60 pages of [`World::hands_a_deck`], by
    /// what a steer of 50 into the turn that runs is handed as.
    async fn holds_the_deck(&self, line: &mut Dialled) -> bool {
        self.shows_open(true).await;
        self.hub.settle().await;
        self.send_file("rest", "And this", &pdf("rest.pdf", 50, 1 << 20), true).await;
        let (count, notes) = native(&line.steer().await.message);
        assert!(count == 1 || notes.contains("together"), "{notes}");
        count == 0
    }
}

fn start_of(turn: Option<&pill_proto::TurnId>) -> TurnMark {
    TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: turn.cloned() }
}

fn end_of(turn: Option<&pill_proto::TurnId>) -> TurnMark {
    TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: turn.cloned() }
}

/// A turn handed with a PDF of 60 pages ([`World::hands_a_deck`]), its line
/// lost with no word of it, and a compaction handed ahead of it on the next:
/// taken by the node, its start not said; that turn.
async fn compacted_ahead_of_the_deck(name: &str) -> (World, Dialled, pill_proto::TurnId) {
    let compacts: Vec<&str> = TAKES_FILES.iter().copied().chain([HUB_COMPACT_FEATURE]).collect();
    let world = World::with_files_as(name, "claude-code", |config| config.cold_boundary_ms = 1_000).await;
    let (mut old, go) = world.dial_into_the_window(&compacts).await;
    world.up(&go).await;
    world.ran(&mut old).await;
    let (_, deck) = world.hands_a_deck(&mut old).await;
    // Its line gone with no word of it, and the thread idle past its
    // cache's lifetime by when its node is back: it is compacted ahead
    // of that turn, made again.
    let world = world.parted(false, old).await;
    let role = world.made("role", world.owner.clone(), "role.create", json!({ "scope": { "kind": "project", "project": world.project }, "name": "Worker", "harness": "claude-code", "model": "m-files", "auto_compact_cold_over": 50_000 })).await;
    {
        let record = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
        record.busy_timeout(SOON).unwrap();
        let with = json!({ "role": role, "context": { "used": 60_000, "limit": 1_000_000 } }).to_string();
        assert_eq!(record.execute("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", [with.as_str(), world.thread.as_str()]).unwrap(), 1);
    }
    world.clock.advance(2_000);
    let (mut line, go) = world.dial_into_the_window(&compacts).await;
    world.up(&go).await;
    let compaction = line.turn().await;
    assert!(compaction.compact.is_some(), "the premise: compacted first: {compaction:?}");
    assert_eq!(world.row().await.turn.as_ref(), Some(&deck), "ahead of that very turn");
    line.applied(&compaction.id).await;
    world.hub.settle().await;
    (world, line, deck)
}

/// The start of a compaction the hub hands ahead of a turn whose frame was
/// sent before, and never taken, says nothing of that frame's files, whether
/// it names no turn or that very one: the turn stopped behind it, they are
/// not the session's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compactions_start_takes_no_files_of_the_turn_it_goes_ahead_of() {
    for names in [false, true] {
        let (world, mut line, deck) = compacted_ahead_of_the_deck(&format!("compaction-start-{names}")).await;
        line.piece(4, None, Some(start_of(names.then_some(&deck)))).await;
        world.shows_open(true).await;
        world.hub.settle().await;

        // The turn is stopped, its frame never sent again.
        world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
        let Some(HubFrame::Interrupt(stop)) = line.next(SOON).await else { panic!("not stopped") };
        line.applied(&stop.id).await;
        line.piece(5, None, Some(end_of(names.then_some(&deck)))).await;
        world.row_is("its turn ended", |row| row.turn.is_none()).await;
        world.hub.settle().await;
        world.command("next", "thread.send", json!({ "thread": world.thread, "text": "Something else" })).await;
        let next = line.turn().await;
        assert!(next.compact.is_none() && native(&next.message).0 == 0, "{next:?}");
        line.begin(&next, 6).await;
        assert!(!world.holds_the_deck(&mut line).await, "names it: {names}");
        world.end().await;
    }
}

/// The same compaction, its turn stopped before it began, so the hub lets go
/// of both and hands the next turn: its start comes only then, by the name of
/// the turn it went ahead of. The files sent for that turn are still not the
/// session's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compactions_start_come_after_the_next_turn_was_handed_takes_no_files() {
    let (world, mut line, deck) = compacted_ahead_of_the_deck("compaction-late").await;
    let sent = || world.hub.transcripts.view(&world.thread).unwrap().sent;
    assert!(sent().starts_with(&format!("{deck}:{COMPACT_MESSAGE}")), "the premise: handed ahead of it: {}", sent());
    world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
    let Some(HubFrame::Interrupt(stop)) = line.next(SOON).await else { panic!("not stopped") };
    line.applied(&stop.id).await;
    world.row_is("its turn ended, the compaction not begun", |row| row.turn.is_none()).await;
    world.hub.settle().await;
    assert_eq!(sent(), "", "the premise: let go of");
    world.command("next", "thread.send", json!({ "thread": world.thread, "text": "Something else" })).await;
    let next = line.turn().await;
    assert!(next.compact.is_none() && native(&next.message).0 == 0, "{next:?}");
    let named = world.row().await.turn.expect("the next turn runs");
    assert!(named != deck && sent().starts_with(named.as_str()), "the premise: handed last: {}", sent());

    // Only now does its node say that the compaction began, and ended.
    line.piece(4, None, Some(start_of(Some(&deck)))).await;
    world.shows_open(true).await;
    world.hub.settle().await;
    line.piece(5, None, Some(end_of(Some(&deck)))).await;
    world.shows_open(false).await;
    world.hub.settle().await;
    line.begin(&next, 6).await;
    assert!(!world.holds_the_deck(&mut line).await);
    world.end().await;
}

/// A turn given up unheard, the turn after it running: its start come late,
/// by its name, says its node took it after all, so its files count. One that
/// names no turn, one that cannot be read against the record, and another
/// turn's say nothing of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_given_up_turns_late_start_counts_its_files_by_its_name_alone() {
    use super::super::lifecycle::stands_for_test;
    for (what, counts) in [("named", true), ("unnamed", false), ("unread", false), ("another", false)] {
        let world = World::with_files(&format!("late-start-{what}")).await;
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.ran(&mut line).await;
        let (_, deck) = world.hands_a_deck(&mut line).await;
        world.command("stop", "thread.interrupt", json!({ "thread": world.thread })).await;
        let Some(HubFrame::Interrupt(stop)) = line.next(SOON).await else { panic!("not stopped") };
        line.applied(&stop.id).await;
        world.row_is("its turn ended, unheard", |row| row.turn.is_none()).await;
        world.hub.settle().await;
        world.command("next", "thread.send", json!({ "thread": world.thread, "text": "Something else" })).await;
        let next = line.turn().await;
        line.begin(&next, 4).await;
        world.shows_open(true).await;
        world.hub.settle().await;

        let late = |mark: TurnMark| world.tell(Msg::Mark { thread: world.thread.clone(), seq: 5, mark });
        match what {
            "named" => late(start_of(Some(&deck))).await,
            "unnamed" => late(start_of(None)).await,
            "unread" => {
                stands_for_test::unread(&world.thread);
                late(start_of(Some(&deck))).await;
            }
            _ => late(start_of(Some(&pill_proto::IdGen::new().id(7)))).await,
        }
        assert_eq!(world.holds_the_deck(&mut line).await, counts, "{what}");
        world.end().await;
    }
}

/// A HEIC queued before its preview was made (in the background, the hub's
/// FFmpeg still being installed) goes natively as that preview once its turn
/// is made, where the hub keeps one for that very file by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heics_preview_made_since_it_was_queued_goes_with_its_turn() {
    for (what, goes) in [("made", true), ("of-other-bytes", false)] {
        let world = World::with_files(&format!("heic-since-{what}")).await;
        let (mut line, go) = world.dial_into_the_window(TAKES_FILES).await;
        world.up(&go).await;
        world.running(&mut line).await;
        let photo = kept("IMG_0454.heic", "image/heic", 2 << 20, Some((4032, 3024)));
        world.send_file("photo", "Look", &photo, false).await;
        world.row_is("it waits", |row| row.queued.iter().any(|message| message.attachments.iter().any(|att| att.id == photo.id && att.derivatives.is_empty()))).await;

        let preview = pill_proto::Derivative { purpose: "preview".into(), mime: "image/jpeg".into(), sha256: "cd".repeat(32), path: "/var/lib/pill-hub/uploads/cd/cdcd/IMG_0454-preview.jpg".into(), size: 900 << 10 };
        let mut now = pill_proto::AttachmentMeta { derivatives: vec![preview.clone()], ..photo.clone() };
        if !goes {
            now.sha256 = "ef".repeat(32);
        }
        let index = crate::attachments::Stores::under(&world.hub.config.data).uploads.join(".index");
        std::fs::create_dir_all(&index).unwrap();
        std::fs::write(index.join(format!("{}.json", photo.id)), serde_json::to_vec(&now).unwrap()).unwrap();

        line.piece(2, None, Some(end_of(None))).await;
        let message = line.turn().await.message;
        let sent: Vec<_> = message.attachments.iter().map(|file| (file.path.as_str(), file.mime.as_str())).collect();
        assert_eq!(sent, if goes { vec![(preview.path.as_str(), "image/jpeg")] } else { Vec::new() }, "{what}: {message:?}");
        assert_eq!(message.staged.len(), 1, "{what}");
        let staged = &message.staged[0];
        assert_eq!((staged.native_is_preview, staged.preview_sha256.as_ref()), (goes, goes.then_some(&preview.sha256)), "{what}");
        assert_eq!(staged.native_preview_max_bytes.is_none(), goes, "{what}: its node makes one only where the hub has none");
        world.end().await;
    }
}

/// A clip too large to copy whose smaller copy the model takes, in a turn
/// and in a steer: a line that copies that copy alone is sent it, the clip
/// by its path, and the copy's bytes count once however often the frame is
/// made; one that does not is told the path alone, and nothing counts, also
/// where the frame was made for the other kind of line first.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clip_kept_by_its_path_is_made_for_its_line_and_its_copy_counted_once() {
    let copies: Vec<&str> = TAKES_FILES.iter().copied().chain([STAGED_BY_PATH_FEATURE]).collect();
    for (steers, still_copies) in [(false, true), (false, false), (true, true), (true, false)] {
        let name = format!("by-path-{steers}-{still_copies}");
        let world = World::with_files_on(&name, crate::attachments::HEARS_AND_WATCHES).await;
        let (mut old, go) = world.dial_into_the_window(&copies).await;
        world.up(&go).await;
        if steers {
            world.running(&mut old).await;
        } else {
            world.ran(&mut old).await;
        }
        let copy = pill_proto::Derivative { purpose: "preview".into(), mime: "video/mp4".into(), sha256: "cd".repeat(32), path: "/var/lib/pill-hub/uploads/cd/cdcd/IMG_2001-preview.mp4".into(), size: 8 << 20 };
        let clip = pill_proto::AttachmentMeta { class: pill_proto::AttachmentClass::Video, derivatives: vec![copy.clone()], ..kept("IMG_2001.MOV", "video/quicktime", 140 << 20, None) };
        world.send_file("clip", "Watch this", &clip, steers).await;
        let by_copy = |message: &pill_proto::wire::TurnMessage| {
            let (count, notes) = native(message);
            assert_eq!((count, message.attachments[0].path.as_str()), (1, copy.path.as_str()), "{name}: {message:?}");
            assert!(message.staged.len() == 1 && message.staged[0].original_by_path && message.staged[0].native_is_preview, "{name}: {:?}", message.staged);
            assert_eq!(message.staged[0].preview_sha256.as_deref(), Some(copy.sha256.as_str()), "{name}");
            assert!(notes.contains(&clip.path), "{name}: the clip by its path: {notes}");
        };
        let handed = |heard: HubFrame| match heard {
            HubFrame::StartTurn(turn) => (turn.id, turn.message),
            HubFrame::Steer(steer) => (steer.id, steer.message),
            other => panic!("neither a turn nor a steer: {other:?}"),
        };
        let first = if steers { HubFrame::Steer(old.steer().await) } else { HubFrame::StartTurn(old.turn().await) };
        let (id, message) = handed(first);
        by_copy(&message);

        // The line replaced before its node answered: the frame made again.
        let live: &[ThreadId] = if steers { std::slice::from_ref(&world.thread) } else { &[] };
        let (mut line, go) = world.dial_running_into_the_window(if still_copies { &copies } else { TAKES_FILES }, live).await;
        world.up(&go).await;
        let again = if steers { HubFrame::Steer(line.steer().await) } else { HubFrame::StartTurn(line.turn().await) };
        if let HubFrame::StartTurn(turn) = &again {
            line.begin(turn, 4).await;
        } else {
            line.applied(&id).await;
        }
        let (again, message) = handed(again);
        assert_eq!(again, id, "{name}: the same frame");
        if still_copies {
            by_copy(&message);
        } else {
            let (count, notes) = native(&message);
            assert!(count == 0 && message.staged.is_empty() && notes.contains("shared by path") && notes.contains(&clip.path), "{name}: its path alone: {message:?}");
        }
        world.shows_open(true).await;
        world.hub.settle().await;

        // 22 MiB in all: all of it left where only the path was told, and
        // exactly 14 beside the 8 of the copy.
        world.send_file("whole", "And this", &pdf("whole.pdf", 3, 22 << 20), true).await;
        let steer = line.steer().await;
        assert_eq!(native(&steer.message).0 == 1, !still_copies, "{name}: {:?}", steer.message);
        line.applied(&steer.id).await;
        world.hub.settle().await;
        if still_copies {
            world.send_file("rest", "And this", &pdf("rest.pdf", 3, 14 << 20), true).await;
            let steer = line.steer().await;
            assert_eq!(native(&steer.message).0, 1, "{name}: the copy counted once: {:?}", steer.message);
        }
        world.end().await;
    }
}

/// A folder of past sessions on the world's node.
const FOLDER: &str = "~/.a-harness/sessions";

/// What the runner is told when the node says, on `conn`, how [`FOLDER`]
/// stands.
fn says(world: &World, conn: u64, state: &str, sessions: u64, version: u64, at: Millis) -> Msg {
    let frame = json!({ "source": FOLDER, "state": state, "reason": (state == "failed").then_some("not readable"), "found": sessions, "sessions": sessions, "version": version, "at": at });
    Msg::SourceState { node: world.node.clone(), conn, frame: serde_json::from_value(frame).unwrap() }
}

impl World {
    /// The world with [`FOLDER`] in its record.
    async fn with_folder(name: &str) -> World {
        let world = World::start(name).await;
        world.command("source", "source.add", json!({ "node": world.node, "path": FOLDER, "format": { "kind": "harness", "harness": "a-harness" } })).await;
        world
    }

    async fn folder(&self) -> SessionSource {
        let key = format!("{}:{FOLDER}", self.node);
        self.hub.record.read(move |store| store.find::<SessionSource>(&key)).await.unwrap().expect("the folder")
    }

    /// The node dials and is taken up: its line, and the connection it is.
    async fn dialled_up(&self) -> (Dialled, u64) {
        let (line, go) = self.dial_into_the_window(READS).await;
        self.up(&go).await;
        (line, self.hub.nodes.outbox().connection(&self.node).expect("connected"))
    }
}

/// What a connection said of a folder and its lane took only once it had
/// ended changes nothing: not the folder's being offline while the node is
/// away, nor what the node says on its next connection, though its index
/// and clock began anew there.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn how_a_folder_stood_on_a_connection_that_ended_is_passed_over() {
    let world = World::with_folder("source-late").await;
    let (line, first) = world.dialled_up().await;
    world.tell(says(&world, first, "ready", 4, 4, 20)).await;
    let ready = world.folder().await;
    assert_eq!((&ready.state, ready.sessions), (&SourceState::Ready, 4));

    // Said on it already, or never taken before.
    let late = [("ready", 4, 4, 20), ("indexing", 5, 5, 30), ("ready", 5, 5, 31)];
    drop(line);
    let until = tokio::time::Instant::now() + SOON;
    while world.folder().await.state != SourceState::Offline {
        assert!(tokio::time::Instant::now() < until, "never offline");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    world.hub.settle().await;
    let away = world.folder().await;
    for (state, sessions, version, at) in late {
        world.tell(says(&world, first, state, sessions, version, at)).await;
        assert_eq!(world.folder().await, away, "{state} at {at}, the node away");
    }

    let (_line, second) = world.dialled_up().await;
    assert_ne!(first, second);
    world.tell(says(&world, first, "ready", 5, 5, 31)).await;
    assert_eq!(world.folder().await, away, "back, and nothing said yet on its new connection");
    world.tell(says(&world, second, "ready", 1, 1, 5)).await;
    let back = world.folder().await;
    assert_eq!((&back.state, back.sessions), (&SourceState::Ready, 1), "its index and clock anew");
    for (state, sessions, version, at) in late {
        world.tell(says(&world, first, state, sessions, version, at)).await;
        assert_eq!(world.folder().await, back, "{state} at {at}, after the new connection's word");
    }
    world.end().await;
}

/// A folder whose index could not be read (version 0) stays failed when an
/// older word comes after it, also when it failed in the millisecond it was
/// last ready; a later word is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_that_failed_without_a_version_stays_failed_until_a_later_word() {
    let world = World::with_folder("source-failed").await;
    let (_line, conn) = world.dialled_up().await;
    let failed = SourceState::Failed { reason: "not readable".into() };
    world.tell(says(&world, conn, "ready", 3, 3, 20)).await;
    world.tell(says(&world, conn, "failed", 0, 0, 20)).await;
    assert_eq!(world.folder().await.state, failed, "in the millisecond it was ready");
    world.tell(says(&world, conn, "failed", 0, 0, 21)).await;
    for (state, version, at) in [("ready", 3, 20), ("indexing", 3, 20), ("ready", 2, 19)] {
        world.tell(says(&world, conn, state, 3, version, at)).await;
        assert_eq!(world.folder().await.state, failed, "{state} at {at} was said before it failed");
    }
    world.tell(says(&world, conn, "ready", 3, 3, 22)).await;
    assert_eq!(world.folder().await.state, SourceState::Ready);
    world.end().await;
}

/// A turn that takes up a slot still draining starts no session, so its frame
/// sent again is told nothing of the rotation pending, which waits. Where that
/// frame is known never to have left the hub, its line gone as it was handed,
/// what is sent on the next one starts its harness afresh (the slot is not
/// taken up any more): it is told the rotation's note, and ends it. Where the
/// line before had it, its node may have taken it: nothing is told, and the
/// rotation is owed still.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_to_take_up_a_draining_slot_starts_afresh_only_where_its_frame_never_left() {
    let rotates: Vec<&str> = READS.iter().copied().chain([SESSION_ROTATION_FEATURE, DRAINING_SLOTS_FEATURE]).collect();
    for left in [false, true] {
        let world = World::start_on(&format!("take-up-left-{left}"), "mock").await;
        world.command("other-harness", "harness.add", json!({ "name": "b-harness", "version": "1" })).await;
        let (mut old, go) = world.dial_into_the_window(&rotates).await;
        world.up(&go).await;
        world.ran(&mut old).await;
        world.command("away", "thread.handoff", json!({ "thread": world.thread, "model": "m-1", "harness": "b-harness" })).await;
        world.command("go-on", "thread.send", json!({ "thread": world.thread, "text": "Go on in b" })).await;
        let away = old.made_and_handed().await;
        assert!(away.handoff.as_ref().is_some_and(|handoff| handoff.drains), "the premise: its slot drains: {:?}", away.handoff);
        old.begin(&away, 4).await;
        old.piece(5, Some(EntryBody::Text { text: "Done in b.".into() }), None).await;
        old.piece(6, None, Some(TurnMark::Ended { outcome: TurnOutcome::Completed, error: None, how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
        world.row_is("its turn in b over", |row| row.turn.is_none() && row.rotation.session_generation == 1).await;
        world.hub.settle().await;
        world.command("rotate", "thread.rotate", json!({ "thread": world.thread, "handoff": "Export half done." })).await;
        world.command("back", "thread.handoff", json!({ "thread": world.thread, "model": "m-1", "harness": "mock" })).await;
        world.hub.settle().await;

        let send = world.command("back-to-it", "thread.send", json!({ "thread": world.thread, "text": "Back to it" }));
        let (mut line, go) = if left {
            send.await;
            let first = old.turn().await;
            assert!(first.handoff.as_ref().is_some_and(|handoff| handoff.delta.is_some()), "the premise: taken up again: {:?}", first.handoff);
            assert!(!first.message.context.as_deref().unwrap_or_default().contains("Export half done."), "told no note");
            world.dial_into_the_window(&rotates).await
        } else {
            let on = world.stopped_at("dispatch:linked", send).await;
            let (mut line, go) = world.dial_into_the_window(&rotates).await;
            on.notify_one();
            line.hears_nothing("made for the line before").await;
            // Known never to have left only once the writer came to it.
            world.hub.transcripts.flush().await;
            (line, go)
        };
        world.up(&go).await;
        let back = line.made_and_handed().await;
        assert_eq!(back.message.text, "Back to it");
        assert!(back.handoff.as_ref().is_some_and(|handoff| handoff.delta.is_none()), "its slot is taken up no more: {:?}", back.handoff);
        let told = back.message.context.as_deref().unwrap_or_default().contains("Export half done.");
        assert_eq!(told, !left, "left {left}: {:?}", back.message.context);
        line.begin(&back, 7).await;
        world.shows_open(true).await;
        world.hub.settle().await;
        let row = world.row().await;
        assert_eq!((row.rotation.session_generation, row.rotation.is_pending()), if left { (1, true) } else { (2, false) }, "left {left}: {:?}", row.rotation);
        world.end().await;
    }
}

/// A compaction the hub sends into a thread's Isolated VM says it is there, as
/// any turn sent there does, where nothing did before (a store from before it
/// was kept).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_compaction_sent_to_a_vm_is_noted_as_sent_there() {
    let world = World::start_on("compact-in-vm", "claude-code").await;
    let vm: Vec<&str> = READS.iter().copied().chain([HUB_COMPACT_FEATURE, "microvm", "microvm_network"]).collect();
    let (mut line, go) = world.dial_into_the_window(&vm).await;
    world.up(&go).await;
    let node = world.node.clone();
    let until = tokio::time::Instant::now() + SOON;
    loop {
        let id = node.clone();
        let row = world.hub.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().unwrap();
        if row.microvm.is_some_and(|vm| vm.available) {
            break;
        }
        assert!(tokio::time::Instant::now() < until, "its VM is in the record");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let sent_to_vm = || world.hub.transcripts.view(&world.thread).and_then(|view| view.sent_to_vm).map(|node| *node);
    world.command("target", "thread.set_target", json!({ "thread": world.thread, "target": format!("vm:{node}") })).await;
    world.ran(&mut line).await;
    assert_eq!(sent_to_vm(), Some(node.clone()), "the premise: its turn was sent there");
    world.hub.transcripts.set(&world.thread, Meta::SentToVm(None));
    world.command("compact", "thread.compact", json!({ "thread": world.thread })).await;
    world.command("next", "thread.send", json!({ "thread": world.thread, "text": "Where were we?" })).await;
    let compact = line.turn().await;
    assert!(compact.compact.is_some() && compact.isolated.is_some(), "a compaction first, in the VM: {:?}", compact.message);
    assert_eq!(sent_to_vm(), Some(node));
    world.end().await;
}

/// What a thread of Codex Security, or of no harness at all, is refused or
/// held for, and what lets it run (itm_01MAWT3N8D0H9R571Z8JWJR3H1).
impl World {
    /// Applies `command` as `by`; the row it made, if one.
    async fn made(&self, id: &str, by: Actor, name: &str, args: serde_json::Value) -> String {
        let command: Command = serde_json::from_value(json!({ "name": name, "args": args })).unwrap_or_else(|err| panic!("{name}: {err}"));
        match self.hub.record.apply(Envelope::new(id, by, command)).await.unwrap_or_else(|err| panic!("{name}: {err:?}")).output {
            Output::Created { row } => row.id,
            _ => String::new(),
        }
    }

    /// A new thread, in the place of the one the world began with.
    async fn on_thread(&mut self, args: serde_json::Value) {
        self.thread = self.made("own-thread", self.owner.clone(), "thread.create", args).await.parse().unwrap();
    }

    /// The node dials and is up.
    async fn dialled(&self) -> Dialled {
        let (line, go) = self.dial_into_the_window(READS).await;
        self.up(&go).await;
        line
    }

    async fn ask(&self, thread: &ThreadId, text: &str) {
        self.command(&format!("ask-{thread}-{text}"), "thread.send", json!({ "thread": thread, "text": text })).await;
        self.hub.settle().await;
    }

    /// Why each turn of `thread` that failed did, oldest first.
    async fn failures(&self, thread: &ThreadId) -> Vec<String> {
        use pill_record::RecordStore as _;
        let row = pill_proto::RowRef::new(RowKind::Thread, thread.as_str());
        let ended = self.hub.record.read(move |store| store.events_of(&row, EventKind::TurnEnded)).await.unwrap();
        ended.iter().filter(|event| event.detail["how"] == "failed").map(|event| event.detail["reason"].as_str().unwrap_or_default().to_owned()).collect()
    }

    /// Waits until `count` turns of `thread` failed, and no more do.
    async fn failed(&self, thread: &ThreadId, count: usize, what: &str) -> Vec<String> {
        let until = tokio::time::Instant::now() + SOON;
        while self.failures(thread).await.len() < count {
            assert!(tokio::time::Instant::now() < until, "{what}: {:?}, {:?}", self.failures(thread).await, self.row().await);
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(A_WHILE).await;
        self.hub.settle().await;
        let failures = self.failures(thread).await;
        assert_eq!(failures.len(), count, "{what}: {failures:?}");
        failures
    }

    /// The hub's look at pill-router found that it answers, saying what it
    /// serves or not (`capabilities`), with `models`.
    async fn found(&self, id: &str, capabilities: bool, models: serde_json::Value) {
        self.made(id, Actor::Hub, "hub.pill_router_synced", json!({ "status": { "ok": true, "checked_at": 0, "capabilities_endpoint": capabilities }, "models": models })).await;
        self.hub.settle().await;
    }

    /// The hub found `model` in `state`.
    async fn stands(&self, id: &str, model: &str, state: pill_proto::ModelState) {
        self.hub.record.hub(id.to_owned(), Command::HubModelState(pill_proto::command::ModelStateSet { model: model.into(), state })).await.unwrap();
        self.hub.settle().await;
    }

    /// Codex Security on a connected pill-router. Nothing listens there: what
    /// the hub's look finds is said by [`World::found`] or
    /// [`World::looked`].
    async fn on_pill_router(name: &str) -> World {
        let world = World::start_on(name, "codex-security").await;
        world.command("router", "pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false })).await;
        world.command("auth", "harness.set_auth", json!({ "harness": "codex-security", "mode": "pill_router" })).await;
        world
    }

    /// The notices posted of `thread`'s wait for its provider: their text.
    async fn waits_told(&self, thread: &ThreadId) -> Vec<String> {
        let prefix = format!("provider-wait:{thread}:");
        let posted = self.hub.record.read(move |store| store.all::<pill_proto::Notice>()).await.unwrap();
        posted.into_iter().filter(|notice| notice.key.as_deref().is_some_and(|key| key.starts_with(&prefix))).map(|notice| notice.text).collect()
    }

    /// The message at the head of the thread's queue.
    async fn head(&self) -> String {
        self.row().await.queued[0].id.clone()
    }

    /// What the hub's look at pill-router found: it answers, serving
    /// `gpt-6-sol` to Codex Security, or gives no answer.
    async fn looked(&self, id: &str, answers: bool) {
        let args = match answers {
            true => json!({ "status": { "ok": true, "checked_at": 0, "capabilities_endpoint": true }, "models": [{ "id": "gpt-6-sol", "wires": ["openai_responses"], "harnesses": ["codex-security"] }] }),
            false => json!({ "status": { "ok": false, "checked_at": 0, "cause": "it did not answer" } }),
        };
        self.made(id, Actor::Hub, "hub.pill_router_synced", args).await;
        self.hub.settle().await;
    }

    /// Waits until the turn of `thread` is held rather than started.
    async fn held(&self, thread: &ThreadId) {
        let until = tokio::time::Instant::now() + SOON;
        loop {
            let (answer, held) = tokio::sync::oneshot::channel();
            self.tell(Msg::HeldProbe { thread: thread.clone(), answer }).await;
            if held.await.expect("the runner answers") > 0 {
                return;
            }
            assert!(tokio::time::Instant::now() < until, "never held: {:?}", self.row().await);
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    /// Codex Security on an API provider at `address`, and a thread of it.
    /// What the provider is to have said ([`remember_probe`]) is kept before
    /// a node dials: from then on any thread's turn asks one not asked yet,
    /// and its answer, coming late, would take the place of the test's.
    ///
    /// [`remember_probe`]: crate::codex_security::remember_probe
    async fn on_provider(name: &str, address: &str, set: impl FnOnce(&mut crate::Config)) -> World {
        let mut world = World::start_as(name, "codex-security", None, set).await;
        let provider = json!({ "name": "Custom", "preset": "custom", "label": "Custom", "base_url": address, "wire": "openai_compatible", "models": { "gpt-6-sol": "" }, "harnesses": ["codex-security"], "credential": "api:Custom", "verify": false });
        world.command("provider", "api_provider.add", provider).await;
        world.command("auth", "harness.set_auth", json!({ "harness": "codex-security", "mode": "api", "provider": "Custom" })).await;
        world.on_thread(json!({ "title": "Scan the site", "harness": "codex-security", "model": "gpt-6-sol" })).await;
        world.hub.settle().await;
        world
    }
}

/// Step 2 P1-1: a turn of Codex Security refused while pill-router does not
/// answer fails once, whatever nodes come up meanwhile and wherever new runs
/// are set to start, and runs once pill-router answers again. A turn refused
/// for naming no harness is no nearer one for that, and stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_through_a_pill_router_outage_runs_once_it_answers_again() {
    let mut world = World::start_on("router-outage", "codex-security").await;
    // Nothing listens there: what the hub's look finds is said below.
    world.command("router", "pill_router.connect", json!({ "url": "http://127.0.0.1:9", "verify": false })).await;
    world.command("auth", "harness.set_auth", json!({ "harness": "codex-security", "mode": "pill_router" })).await;
    world.looked("answers", true).await;
    world.on_thread(json!({ "title": "Scan the site", "harness": "codex-security", "model": "gpt-6-sol" })).await;
    // On a model no harness is known to run, so with none named for it.
    let nameless: ThreadId = world.made("nameless", world.owner.clone(), "thread.create", json!({ "title": "On a model nobody runs", "model": "unheard-of" })).await.parse().unwrap();
    let first = world.dialled().await;
    world.looked("silent", false).await;

    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    world.ask(&nameless, "Plan it").await;
    let why = world.failed(&thread, 1, "refused through the outage").await;
    assert!(why[0].contains(crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED), "{why:?}");
    let why = world.failed(&nameless, 1, "refused for no harness").await;
    assert!(why[0].contains("no harness is named for this thread"), "{why:?}");

    let second = world.dialled().await;
    let mut line = world.dialled().await;
    drop((first, second));
    world.failed(&thread, 1, "a node coming up says nothing of pill-router").await;
    // Where every new run starts says nothing of what this one runs on;
    // where this very thread runs is its own change, and tries it again.
    world.command("everywhere", "workspace.set_target", json!({ "target": format!("node:{}", world.node) })).await;
    world.failed(&thread, 1, "a change for every thread").await;
    world.command("its own", "thread.set_target", json!({ "thread": thread, "target": format!("node:{}", world.node) })).await;
    world.failed(&thread, 2, "a change of its own").await;
    line.hears_no_more().await;

    world.looked("back", true).await;
    let turn = line.made_and_handed().await;
    assert_eq!((turn.thread.clone(), turn.message.text.as_str()), (thread.clone(), "Scan it"));
    world.failed(&thread, 2, "it runs, once").await;
    world.failed(&nameless, 1, "pill-router names it no harness").await;
    world.end().await;
}

/// Step 2 P2-1: a turn of Codex Security whose provider gives no answer is
/// held, neither failed nor tried again by a node coming up, and runs once
/// the provider answers.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_provider_gives_no_answer_waits_and_runs_once_it_does() {
    use crate::codex_security::{remember_probe, RouterProbe};
    let address = "http://127.0.0.1:19/v1";
    let world = World::on_provider("provider-silent", address, |_| {}).await;
    remember_probe(address, None, RouterProbe::Unverified);
    let mut line = world.dialled().await;
    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    line.hears_no_more().await;
    world.failed(&thread, 0, "held, not refused").await;
    remember_probe(address, None, RouterProbe::Unverified);
    line = world.dialled().await;
    line.hears_no_more().await;
    world.failed(&thread, 0, "a node coming up does not try it").await;
    let row = world.row().await;
    assert!(row.turn.is_some(), "its turn waits: {row:?}");

    // It answers, and the wait is over.
    remember_probe(address, None, RouterProbe::NotPillRouter);
    let message = world.hub.record.read({ let id = thread.clone(); move |store| store.find::<Thread>(id.as_str()) }).await.unwrap().unwrap().queued[0].id.clone();
    world.tell(Msg::SigninRetry { thread: thread.clone(), message }).await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.message.text, "Scan it");
    world.failed(&thread, 0, "never failed").await;
    world.end().await;
}

/// The wait's own timer has the provider asked again, with nothing else to
/// wake it: the turn runs once that finds an answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_whose_provider_gave_no_answer_is_tried_again_by_its_own_timer() {
    use crate::codex_security::{remember_probe, RouterProbe};
    let address = "http://127.0.0.1:39/v1";
    let world = World::on_provider("provider-timer", address, |_| {}).await;
    remember_probe(address, None, RouterProbe::Unverified);
    let mut line = world.dialled().await;
    let thread = world.thread.clone();
    let asked = tokio::time::Instant::now();
    world.ask(&thread, "Scan it").await;
    world.held(&thread).await;
    line.hears_no_more().await;
    world.failed(&thread, 0, "held, not refused").await;
    // It answers from here on, and nobody tells the runner.
    remember_probe(address, None, RouterProbe::NotPillRouter);
    line.hears_no_more().await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.message.text, "Scan it");
    assert!(asked.elapsed() >= crate::codex_security::PROBE_UNVERIFIED_KEPT, "not before its wait was over: {:?}", asked.elapsed());
    world.failed(&thread, 0, "never failed").await;
    assert!(world.waits_told(&thread).await.is_empty(), "a short wait is told to nobody");
    world.end().await;
}

/// A turn that has waited long for its provider is told of in one notice,
/// under its thread, and never again however often it is tried after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_long_wait_for_a_provider_is_told_of_once() {
    use crate::codex_security::{remember_probe, RouterProbe};
    let address = "http://127.0.0.1:49/v1";
    let world = World::on_provider("provider-told", address, |config| config.provider_notice_after_ms = 120_000).await;
    remember_probe(address, None, RouterProbe::Unverified);
    let mut line = world.dialled().await;
    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    // Its wait is counted from when it is first held, which may be after the
    // hub settled: the clock is moved only from there.
    world.held(&thread).await;
    let message = world.head().await;
    let again = || async {
        remember_probe(address, None, RouterProbe::Unverified);
        world.tell(Msg::SigninRetry { thread: thread.clone(), message: message.clone() }).await;
        world.waits_told(&thread).await
    };
    world.clock.advance(119_999);
    assert!(again().await.is_empty(), "not long enough yet");
    world.clock.advance(1);
    let told = again().await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("\"Scan the site\" has waited 2m to start"), "{told:?}");
    assert!(!told[0].contains("127.0.0.1"), "no address: {told:?}");
    for _ in 0..3 {
        world.clock.advance(120_000);
        assert_eq!(again().await, told, "told once");
    }
    line.hears_no_more().await;
    world.failed(&thread, 0, "held all along").await;

    // It answers, and the turn runs.
    remember_probe(address, None, RouterProbe::NotPillRouter);
    world.tell(Msg::SigninRetry { thread: thread.clone(), message: message.clone() }).await;
    assert_eq!(line.made_and_handed().await.message.text, "Scan it");
    assert_eq!(world.waits_told(&thread).await, told);
    world.end().await;
}

/// A turn refused on what its role fell back on runs once the model its role
/// puts first is up: not as the model it was refused on comes back up, and
/// never on a thread put on that model by someone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_on_a_fallback_runs_once_its_roles_own_model_is_up() {
    use pill_proto::ModelState;
    let mut world = World::on_pill_router("fallback-refused").await;
    world.command("second harness", "harness.add", json!({ "name": "a-harness", "version": "1" })).await;
    world.command("first", "model.add", json!({ "name": "first", "names": { "harnesses": [{ "harness": "a-harness", "name": "first" }] } })).await;
    world.looked("answers", true).await;
    let role = json!({ "scope": { "kind": "project", "project": world.project }, "name": "Scanner", "harness": "a-harness", "model": "first", "fallbacks": [{ "model": "gpt-6-sol", "harness": "codex-security" }] });
    let role = world.made("role", world.owner.clone(), "role.create", role).await;
    // Started by the hub: a member names no role for a thread.
    let origin = json!({ "kind": "hub", "why": "a test" });
    world.thread = world.made("own-thread", Actor::Hub, "thread.create", json!({ "title": "Scan the site", "project": world.project, "role": role, "origin": origin })).await.parse().unwrap();
    let chosen: ThreadId = world.made("chosen", Actor::Hub, "thread.create", json!({ "title": "On a model of its own", "project": world.project, "role": role, "origin": origin, "harness": "codex-security", "model": "gpt-6-sol" })).await.parse().unwrap();
    let mut line = world.dialled().await;
    world.stands("first down", "first", ModelState::Down { since: 1 }).await;
    world.looked("silent", false).await;

    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    world.ask(&chosen, "Scan that").await;
    for thread in [&thread, &chosen] {
        let why = world.failed(thread, 1, "refused on the fallback").await;
        assert!(why[0].contains(crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED), "{why:?}");
    }
    let row = world.row().await;
    assert_eq!((row.chosen, row.model.as_deref()), (false, Some("gpt-6-sol")), "the premise: it fell back");

    // The very model it was refused on, limited and up again.
    world.stands("fallback limited", "gpt-6-sol", ModelState::Limited { until: None }).await;
    world.stands("fallback up", "gpt-6-sol", ModelState::Up).await;
    world.failed(&thread, 1, "the model it was refused on").await;
    world.failed(&chosen, 1, "the model it was refused on").await;

    world.stands("first up", "first", ModelState::Up).await;
    let turn = line.made_and_handed().await;
    assert_eq!((turn.thread.clone(), turn.message.text.as_str()), (thread.clone(), "Scan it"));
    world.failed(&thread, 1, "it runs").await;
    world.failed(&chosen, 1, "on a model of its own, it takes nothing from its role").await;
    world.end().await;
}

/// A turn refused on a model turned off at pill-router runs once it is
/// turned on there, though its thread has it by the id it went by before,
/// an alias now: the event names it by its id. One turned off lifts nothing,
/// nor does any name a harness.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_on_an_alias_runs_once_its_model_is_turned_on_at_pill_router() {
    let mut world = World::on_pill_router("alias-refused").await;
    let served = |id: &str, aliases: &[&str]| json!({ "id": id, "aliases": aliases, "wires": ["openai_responses"], "harnesses": ["codex-security"] });
    world.found("answers", true, json!([served("gpt-6-sol", &[]), served("gpt-6-luna", &[])])).await;
    // A thread is made on a model's id alone: it has an alias once
    // pill-router serves that model by another id.
    world.on_thread(json!({ "title": "Scan the site", "harness": "codex-security", "model": "gpt-6-sol" })).await;
    world.found("renamed", true, json!([served("gpt-6.1-sol", &["gpt-6-sol"]), served("gpt-6-luna", &[])])).await;
    world.command("sol off", "pill_router.set_model", json!({ "model": "gpt-6.1-sol", "enabled": false })).await;
    let nameless: ThreadId = world.made("nameless", world.owner.clone(), "thread.create", json!({ "title": "On a model nobody runs", "model": "unheard-of" })).await.parse().unwrap();
    let mut line = world.dialled().await;
    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    world.ask(&nameless, "Plan it").await;
    let why = world.failed(&thread, 1, "refused while it is off").await;
    assert!(why[0].contains(crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED), "{why:?}");
    world.failed(&nameless, 1, "refused for no harness").await;
    assert_eq!(world.row().await.model.as_deref(), Some("gpt-6-sol"), "the premise: it has it by its alias");

    world.command("luna off", "pill_router.set_model", json!({ "model": "gpt-6-luna", "enabled": false })).await;
    world.failed(&thread, 1, "one turned off").await;
    world.command("sol on", "pill_router.set_model", json!({ "model": "gpt-6.1-sol", "enabled": true })).await;
    let turn = line.made_and_handed().await;
    assert_eq!((turn.thread.clone(), turn.message.text.as_str()), (thread.clone(), "Scan it"));
    world.failed(&thread, 1, "it runs").await;
    world.failed(&nameless, 1, "another model turned on names it no harness").await;
    world.end().await;
}

/// A turn refused for what pill-router did not say, or whom it routed its
/// model to, runs once a look finds that changed: never by a look like the
/// last. One no harness was named for is tried again by the second alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_for_what_pill_router_said_runs_once_a_look_finds_it_changed() {
    let for_harnesses = |harnesses: &[&str]| json!([{ "id": "gpt-6-sol", "wires": ["openai_responses", "openai_chat"], "harnesses": harnesses }]);
    let both = for_harnesses(&["codex", "codex-security"]);
    // (its name, what it answered, what it answers then, how often the
    // thread with no harness is tried in all)
    for (name, before, after, nameless_tries) in [("capabilities", (false, both.clone()), (true, both.clone()), 1), ("rerouted", (true, for_harnesses(&["codex"])), (true, both.clone()), 2)] {
        let mut world = World::on_pill_router(name).await;
        // Made while pill-router serves its model to its harness: it could
        // not be otherwise.
        world.found("served", true, both.clone()).await;
        world.on_thread(json!({ "title": "Scan the site", "harness": "codex-security", "model": "gpt-6-sol" })).await;
        world.found("first", before.0, before.1.clone()).await;
        let nameless: ThreadId = world.made("nameless", world.owner.clone(), "thread.create", json!({ "title": "On a model nobody runs", "model": "unheard-of" })).await.parse().unwrap();
        let mut line = world.dialled().await;
        let thread = world.thread.clone();
        world.ask(&thread, "Scan it").await;
        world.ask(&nameless, "Plan it").await;
        let why = world.failed(&thread, 1, name).await;
        assert!(why[0].contains(crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED), "{name}: {why:?}");
        let why = world.failed(&nameless, 1, name).await;
        assert!(why[0].contains("no harness is named for this thread"), "{name}: {why:?}");

        world.found("same", before.0, before.1).await;
        world.failed(&thread, 1, "a look like the last").await;
        world.failed(&nameless, 1, "a look like the last").await;

        world.found("changed", after.0, after.1.clone()).await;
        let turn = line.made_and_handed().await;
        assert_eq!((turn.thread.clone(), turn.message.text.as_str()), (thread.clone(), "Scan it"), "{name}");
        world.failed(&nameless, nameless_tries, name).await;
        world.found("same again", after.0, after.1).await;
        world.failed(&thread, 1, name).await;
        world.failed(&nameless, nameless_tries, name).await;
        world.end().await;
    }
}

/// Step 2 Minor 1: a turn run again after an overload, and refused then for
/// what it runs on, has its message put back in the queue under a `failed-`
/// id: that is the one marked, so a node coming up never tries it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_refused_as_it_runs_again_is_held_by_the_id_its_message_is_put_back_under() {
    use crate::codex_security::{remember_probe, RouterProbe};
    let address = "http://127.0.0.1:29/v1";
    let world = World::on_provider("refused-again", address, |config| (config.retry_ms, config.retry_least_ms) = (1_500, 1_000)).await;
    remember_probe(address, None, RouterProbe::NotPillRouter);
    let mut line = world.dialled().await;
    let thread = world.thread.clone();
    world.ask(&thread, "Scan it").await;
    let turn = line.made_and_handed().await;
    line.begin(&turn, 1).await;
    world.shows_open(true).await;
    // Found to be a pill-router that is not the connected one meanwhile.
    remember_probe(address, None, RouterProbe::PillRouter);
    line.piece(2, None, Some(TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("503 Service Unavailable".into()), how: None, grant: None, prompt_persisted: false, turn_id: None })).await;
    let why = world.failed(&thread, 1, "refused as it ran again").await;
    assert!(why[0].contains(crate::codex_security::ANTIGRAVITY_MODEL_BLOCKED), "{why:?}");
    let row = world.row().await;
    assert!(row.queued.len() == 1 && row.queued[0].id.starts_with("failed-") && row.queued[0].text == "Scan it", "{:?}", row.queued);
    let second = world.dialled().await;
    let mut third = world.dialled().await;
    drop((line, second));
    world.failed(&thread, 1, "a node coming up does not try it again").await;
    third.hears_no_more().await;
    world.end().await;
}

/// B129, and lasting: a turn on a model Antigravity does not have fails
/// once, whatever nodes come up, and runs once its thread is handed to
/// another harness.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_on_a_model_antigravity_cannot_run_fails_once_until_it_is_handed_on() {
    let mut world = World::start_on("antigravity-model", "a-harness").await;
    world.command("antigravity", "harness.add", json!({ "name": "antigravity", "version": "1" })).await;
    world.on_thread(json!({ "title": "Sketch it", "harness": "antigravity", "model": "default" })).await;
    let first = world.dialled().await;
    let thread = world.thread.clone();
    world.ask(&thread, "Draw it").await;
    let why = world.failed(&thread, 1, "refused").await;
    assert!(why[0].contains("Antigravity has no model called"), "{why:?}");
    let second = world.dialled().await;
    let mut line = world.dialled().await;
    drop((first, second));
    world.failed(&thread, 1, "a node coming up gives Antigravity no such model").await;
    world.command("handed", "thread.handoff", json!({ "thread": thread, "harness": "a-harness" })).await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.message.text, "Draw it");
    world.failed(&thread, 1, "it runs").await;
    world.end().await;
}

/// A thread whose last handoff the hub holds only the entry of, its node
/// having said it wrote more (as just after a reconnect), and noted as
/// running where that handoff took it: as one an earlier run of the hub left.
impl World {
    async fn behind_a_handoff(name: &str) -> (World, Dialled) {
        let world = World::start_on(name, "b-harness").await;
        // A node that says what its harness holds in the background: of one
        // that cannot, a thread at rest may hold some, and never moves.
        let (mut line, go) = world.dial_into_the_window(&[READS, &[HOLDS_BACKGROUND_FEATURE]].concat()).await;
        world.up(&go).await;
        let handoff = EntryBody::Handoff {
            from: crate::handoff::end(Some("m-1"), Some("a-harness"), None),
            to: crate::handoff::end(Some("m-2"), Some("b-harness"), None),
            state: pill_proto::transcript::Progress::Running,
            carried: Vec::new(),
            left_out: Vec::new(),
            mode: None,
            carried_tokens: None,
            target_window: None,
            generation: Some(7),
            from_slot: None,
            to_slot: None,
        };
        line.piece(1, Some(EntryBody::Text { text: "Said before it moved.".into() }), None).await;
        line.piece(2, Some(handoff), None).await;
        let until = tokio::time::Instant::now() + SOON;
        while world.hub.transcripts.view(&world.thread).is_none_or(|view| view.last_seq < 2) {
            assert!(tokio::time::Instant::now() < until, "its pieces are kept");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Made there, so its turns go on in its session unless handed over.
        world.hub.transcripts.set(&world.thread, Meta::Created(true));
        world.hub.transcripts.runs_on(&world.thread, Some("b-harness".into()), Some("m-2".into()));
        let frame = pill_proto::wire::StateFrame { thread: world.thread.clone(), state: pill_proto::wire::LiveState::Warm, at: 1, last_seq: 3, holds_work: false, holds_background: false };
        let conn = world.hub.nodes.outbox().connection(&world.node).expect("its line is up");
        world.tell(Msg::State { node: world.node.clone(), conn: Some(conn), frame }).await;
        (world, line)
    }
}

/// A message sent before its node has sent again all it wrote waits for the
/// rest, which says the last handoff got somewhere: its turn goes on in that
/// harness's session, never given the conversation again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_just_after_a_reconnect_never_hands_a_finished_handoff_over_again() {
    let (world, mut line) = World::behind_a_handoff("handoff-behind").await;
    let thread = world.thread.clone();
    world.ask(&thread, "Go on").await;
    line.hears_no_more().await;
    line.piece(3, Some(EntryBody::Text { text: "Said after it moved.".into() }), None).await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.message.text, "Go on");
    assert!(turn.handoff.is_none() && turn.fork.is_none(), "its session there has the conversation: {:?}, {:?}", turn.handoff, turn.fork);
    assert_eq!(world.hub.transcripts.runs_on_harness(&thread).as_deref(), Some("b-harness"));
    world.failed(&thread, 0, "held, never failed").await;
    world.end().await;
}

/// The rest never comes: the message waits only so long, and its turn is a
/// handoff again, so its harness is never left without the conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_waits_only_so_long_for_what_its_node_never_sends() {
    let (world, mut line) = World::behind_a_handoff("handoff-never").await;
    let thread = world.thread.clone();
    world.ask(&thread, "Go on").await;
    let turn = line.made_and_handed().await;
    assert_eq!(turn.message.text, "Go on");
    assert!(turn.fork.is_none(), "{:?}", turn.fork);
    let carried = turn.handoff.expect("handed over again");
    assert_eq!(carried.from_harness.as_deref(), Some("a-harness"), "from where it last ran");
    assert!(carried.earlier.contains("Said before it moved."), "{}", carried.earlier);
    world.failed(&thread, 0, "held, never failed").await;
    world.end().await;
}

/// Reads the question whether a thread that asks for a run is in its VM, and runs
/// one.
const READS_IN_VM: &[&str] = &["durable_steer", PROJECT_MENTIONS_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, THREAD_ENTRY_FEATURE, "microvm", "microvm_network", pill_proto::wire::HELPER_IN_VM_FEATURE];
/// The same, from before that question.
const RUNS_VMS: &[&str] = &["durable_steer", PROJECT_MENTIONS_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, THREAD_ENTRY_FEATURE, "microvm", "microvm_network"];

impl World {
    /// The row of `helper`.
    async fn helper_row(&self, helper: &ThreadId) -> Thread {
        let id = helper.clone();
        self.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap().expect("the helper")
    }

    /// The thread, its turn running on `line`'s machine itself and set to run in its
    /// VM next, and a helper of its at rest: whether the machine's word that the
    /// thread is in no VM was taken shows on the helper's row as it is given a task.
    async fn with_helper(&self, line: &mut Dialled) -> ThreadId {
        self.running(line).await;
        let until = tokio::time::Instant::now() + SOON;
        loop {
            let id = self.node.clone();
            let row = self.hub.record.read(move |store| store.find::<pill_proto::Node>(id.as_str())).await.unwrap().unwrap();
            if row.microvm.is_some_and(|vm| vm.available) {
                break;
            }
            assert!(tokio::time::Instant::now() < until, "its VM is in the record");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let helper: ThreadId = pill_proto::IdGen::new().id(1);
        line.asks(&self.thread, &helper, 1, None).await;
        assert_eq!(line.leave(&helper).await, Ok(()), "a new one");
        self.hub.record.hub("helper-over", Command::HubTurnEnded(OnThread { thread: helper.clone() })).await.unwrap();
        self.command("target", "thread.set_target", json!({ "thread": self.thread, "target": format!("vm:{}", self.node) })).await;
        self.hub.settle().await;
        assert!(self.helper_row(&helper).await.state != ThreadState::Running, "the premise: at rest");
        helper
    }
}

impl Dialled {
    /// The node asks, at `at`, whether `parent` may give `helper` a task, saying
    /// whether `parent` is in its VM.
    async fn asks(&mut self, parent: &ThreadId, helper: &ThreadId, at: Millis, in_vm: Option<bool>) {
        self.say(NodeFrame::Helper(HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Helps".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm })).await;
    }

    /// The answer about `helper`: its leave, or why not.
    async fn leave(&mut self, helper: &ThreadId) -> Result<(), String> {
        tokio::time::timeout(SOON, async {
            while let Some(Ok(message)) = self.socket.next().await {
                let Message::Text(text) = message else { continue };
                match serde_json::from_str::<HubFrame>(&text) {
                    Ok(HubFrame::HelperGranted(given)) if given.helper == *helper => return Ok(()),
                    Ok(HubFrame::HelperRefused(no)) if no.helper == *helper => return Err(no.reason),
                    _ => {}
                }
            }
            panic!("the line ended");
        })
        .await
        .expect("an answer")
    }
}

/// A task asked for on a line that is gone by the time the runner takes the
/// question is weighed by what that line said it reads: the machine's word that the
/// thread that asks is in no VM is taken. Asked again on the next line, as a node
/// does, it is the same question: leave is given, of the turn started at first.
/// So too where the next line is of a node put back to before the question.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_task_whose_line_ended_unanswered_is_given_leave_asked_again() {
    for (name, is, says) in [("again", READS_IN_VM, Some(false)), ("put-back", RUNS_VMS, None)] {
        let world = World::start(&format!("helper-asked-{name}")).await;
        let (mut line, go) = world.dial_into_the_window(READS_IN_VM).await;
        world.up(&go).await;
        let helper = world.with_helper(&mut line).await;
        let other = world.hub.record.apply(Envelope::new("other", world.owner.clone(), serde_json::from_value(json!({ "name": "thread.create", "args": { "title": "Another", "harness": "a-harness" } })).unwrap())).await.unwrap();
        let Output::Created { row: other } = other.output else { panic!("{other:?}") };

        // The runner is at another's turn as the question comes and its line ends.
        let on = world.stopped_at("dispatch:linked", world.command("keeps-it", "thread.send", json!({ "thread": other.id, "text": "Go" }))).await;
        line.asks(&world.thread, &helper, 7, Some(false)).await;
        line.socket.close(None).await.unwrap();
        drop(line);
        let until = tokio::time::Instant::now() + SOON;
        while world.hub.nodes.outbox().connection(&world.node).is_some() {
            assert!(tokio::time::Instant::now() < until, "its line is gone");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        on.notify_one();
        let until = tokio::time::Instant::now() + SOON;
        while world.helper_row(&helper).await.state != ThreadState::Running {
            assert!(tokio::time::Instant::now() < until, "{name}: the premise: its task is started, its leave heard by no one");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        world.hub.settle().await;
        let first = world.helper_row(&helper).await;
        assert!(first.turn_placed_in_vm.is_none(), "{name}: that its parent is in no VM is taken: {first:?}");

        let (mut line, go) = world.dial_running_into_the_window(is, std::slice::from_ref(&world.thread)).await;
        world.up(&go).await;
        line.asks(&world.thread, &helper, 7, says).await;
        assert_eq!(line.leave(&helper).await, Ok(()), "{name}: asked again");
        world.hub.settle().await;
        let again = world.helper_row(&helper).await;
        assert_eq!((again.state, &again.turn), (ThreadState::Running, &first.turn), "{name}: the one turn");
        world.end().await;
    }
}

/// A task a hub from before the question took, its leave lost as the hub was
/// upgraded: asked again, of a node that says nothing of a VM or that its thread is
/// in none, leave is given of that same turn. Said to be asked from the VM, it is
/// refused: what was started was weighed as outside one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helpers_task_an_older_hub_took_is_given_leave_asked_again_but_from_a_vm() {
    for (name, reads, says) in [("older", RUNS_VMS, None), ("silent", READS_IN_VM, None), ("in-none", READS_IN_VM, Some(false)), ("in-the-vm", READS_IN_VM, Some(true))] {
        let world = World::start(&format!("helper-upgraded-{name}")).await;
        let (mut line, go) = world.dial_into_the_window(reads).await;
        world.up(&go).await;
        let helper = world.with_helper(&mut line).await;
        let wanted = json!({ "id": helper, "parent": world.thread, "title": "Helps" });
        let took = world.hub.record.hub(format!("helper:{helper}:7"), Command::HubHelperWanted(serde_json::from_value(wanted).unwrap())).await.unwrap();
        assert_eq!(took.output, Output::Started, "{name}: the premise");
        let first = world.helper_row(&helper).await;

        line.asks(&world.thread, &helper, 7, says).await;
        let answer = line.leave(&helper).await;
        world.hub.settle().await;
        let again = world.helper_row(&helper).await;
        if says == Some(true) {
            assert!(matches!(&answer, Err(why) if why.contains("already used")), "{name}: {answer:?}");
        } else {
            assert_eq!(answer, Ok(()), "{name}");
        }
        assert_eq!((again.state, &again.turn), (ThreadState::Running, &first.turn), "{name}: nothing started twice");
        world.end().await;
    }
}

/// What is noted of a helper: made, its machine, its sandbox's link as noted and
/// as kept, and whether it has a token.
fn helper_noted(world: &World, helper: &ThreadId) -> (bool, Option<NodeId>, Option<NodeId>, Option<NodeId>, bool) {
    let view = world.hub.transcripts.view(helper).unwrap_or_default();
    (view.created, view.node, view.link, world.hub.sandbox_links.helper_link(helper), world.hub.tokens.has(helper))
}

impl World {
    /// The thread, running over a cloud sandbox's link, and that link's line. It is
    /// set to run in one, as a thread there is: the record starts a helper of its
    /// beside it, at no place, and would refuse one of a thread that runs nowhere.
    async fn over_a_link(&self) -> (NodeId, tokio::sync::mpsc::Receiver<crate::outbox::Out>) {
        self.command("provider", "sandbox_provider.add", json!({ "kind": "integrated", "plugin": "boat.dev", "credential": "sandbox:boat.dev" })).await;
        self.command("in-a-sandbox", "thread.set_target", json!({ "thread": self.thread, "target": "sandbox:auto" })).await;
        self.hub.settle().await;
        let mut ids = pill_proto::IdGen::new();
        let link: NodeId = ids.id(1);
        let outbox = self.hub.nodes.outbox();
        outbox.register_sandbox(&link, ids.id(1), "sb".into(), self.thread.clone());
        let (line, heard) = outbox.line();
        outbox.put(&link, 1, line);
        self.hub.transcripts.set(&self.thread, Meta::Link(Some(link.clone())));
        let turn: pill_proto::TurnId = ids.id(1);
        let raw = rusqlite::Connection::open(crate::Config::at(&self.dir).record_path()).unwrap();
        raw.busy_timeout(SOON).unwrap();
        let running = "UPDATE r_thread SET state = 'running', body = json_set(body, '$.state', 'running', '$.turn', ?1) WHERE id = ?2";
        assert_eq!(raw.execute(running, [turn.as_str(), self.thread.as_str()]).unwrap(), 1);
        (link, heard)
    }

    /// The link's harness asks to run `helper` for the thread.
    fn asks_over(&self, link: &NodeId, helper: &ThreadId) {
        self.asks_over_for(link, &self.thread, helper, 7);
    }

    /// The link's harness asks, at `at`, to run `helper` for `parent`.
    fn asks_over_for(&self, link: &NodeId, parent: &ThreadId, helper: &ThreadId, at: Millis) {
        let frame = HelperFrame { thread: helper.clone(), parent: parent.clone(), title: "Helps".into(), harness: "a-harness".into(), model: None, at, role: None, in_vm: None };
        self.hub.runner.send(Msg::Helper { node: link.clone(), of_link: true, frame }).unwrap_or_else(|_| panic!("the runner takes messages"));
    }

    /// `thread`'s row as the record keeps it, `change` made of its body.
    fn row_as(&self, thread: &ThreadId, change: &str) {
        let raw = rusqlite::Connection::open(crate::Config::at(&self.dir).record_path()).unwrap();
        raw.busy_timeout(SOON).unwrap();
        assert_eq!(raw.execute(&format!("UPDATE r_thread SET body = {change} WHERE id = ?1"), [thread.as_str()]).unwrap(), 1);
    }

    /// `thread`'s turn is begun over `link`, its start at piece 1, written: the
    /// runner is told of it.
    async fn begun_over(&self, link: &NodeId, thread: &ThreadId) {
        let turn = Some(TurnMark::Started { harness: None, model: None, member: false, grant: None, turn_id: None });
        let piece = EntryFrame { thread: thread.clone(), seq: 1, at: 1_900_000_000_000, block: 1, open: false, entry: None, detail: None, turn, ask: None, retract: false };
        assert_eq!(self.hub.transcripts.take_from(link, &piece, true), crate::transcripts::Taken::Next, "the premise: its first piece");
        self.hub.transcripts.write(link, piece).await;
        self.hub.transcripts.flush().await;
        assert!(self.hub.transcripts.view(thread).is_some_and(|view| view.turn_open), "the premise: its turn is open");
    }

    /// Everything the runner was sent is dealt with, and what it sent itself
    /// meanwhile.
    async fn all_settled(&self) {
        for _ in 0..3 {
            self.hub.settle().await;
        }
    }
}

/// Whether a run asked for over a sandbox's link is the link's is settled as it
/// is found it may have leave: the link let go of since, as its token is made or
/// as the record is told where it runs, or its thread taken off that link, it is
/// refused, its turn over and its token gone, and it is never noted as living on a
/// machine by that link's id, nor as run over it, then or last. Noted on another link meanwhile,
/// it is that one's again. The link standing, it is given leave as ever.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_whose_sandbox_link_goes_as_it_is_given_leave_is_refused_and_noted_on_no_machine() {
    for (point, goes, elsewhere) in [
        ("leave:token", Some("forgotten"), false),
        ("leave:token", Some("taken-off"), false),
        ("leave:placed", Some("forgotten"), false),
        ("leave:placed", Some("taken-off"), false),
        ("leave:placed", Some("forgotten"), true),
        ("leave:placed", None, false),
    ] {
        let name = format!("{}-{}-{elsewhere}", point.replace(':', "-"), goes.unwrap_or("stands"));
        let world = World::start(&format!("link-goes-{name}")).await;
        let (link, _heard) = world.over_a_link().await;
        let mut ids = pill_proto::IdGen::new();
        let (helper, other): (ThreadId, NodeId) = (ids.id(2), ids.id(3));
        let (reached, go) = world.hub.nodes.outbox().pause_at(point);
        let early = elsewhere.then(|| world.hub.nodes.outbox().pause_at("leave:token"));
        world.asks_over(&link, &helper);
        if let Some((reached, go)) = early {
            tokio::time::timeout(SOON, reached.notified()).await.expect("its token is made");
            world.hub.transcripts.set(&helper, Meta::Link(Some(other.clone())));
            world.hub.sandbox_links.bind_helper(&helper, &other);
            go.notify_one();
        }
        tokio::time::timeout(SOON, reached.notified()).await.unwrap_or_else(|_| panic!("{name}: the runner never came there"));
        assert!(world.hub.tokens.has(&helper), "{name}: the premise: its token is made");
        assert_eq!(world.helper_row(&helper).await.state, ThreadState::Running, "{name}: the premise: its turn is started");
        match goes {
            Some("forgotten") => world.hub.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed"),
            Some(_) => world.hub.transcripts.set(&world.thread, Meta::Link(None)),
            None => {}
        }
        go.notify_one();
        world.hub.settle().await;
        let row = world.helper_row(&helper).await;
        let last = world.hub.transcripts.view(&helper).and_then(|view| view.last_host);
        assert_eq!(last, goes.is_none().then(|| crate::transcripts::Host::Sandbox(link.clone())), "{name}: where it last ran");
        if goes.is_some() {
            assert_ne!(row.state, ThreadState::Running, "{name}: its turn is over");
            let back = elsewhere.then_some(other);
            assert_eq!(helper_noted(&world, &helper), (false, None, back.clone(), back, false), "{name}");
        } else {
            assert_eq!(row.state, ThreadState::Running, "{name}: as ever");
            assert_eq!(helper_noted(&world, &helper), (true, None, Some(link.clone()), Some(link), true), "{name}: as ever");
        }
        assert_eq!(row.node, None, "{name}: on no machine");
        world.end().await;
    }
}

/// A run asked for over a sandbox's link the hub let go of before it takes the
/// question is refused: that link's id is taken for no machine's, and nothing is
/// made. So where its thread is noted there still, and where it was taken off that
/// link too and nothing says any more that it ran in a sandbox.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_asked_for_over_a_sandbox_link_already_gone_makes_nothing() {
    for unlinked in [false, true] {
        let world = World::start(&format!("link-gone-before-{unlinked}")).await;
        let (link, _heard) = world.over_a_link().await;
        let helper: ThreadId = pill_proto::IdGen::new().id(2);
        if unlinked {
            world.hub.transcripts.set(&world.thread, Meta::Link(None));
            world.row_as(&world.thread, "json_remove(body, '$.sandbox_provider', '$.turn_off_machines')");
            let view = world.hub.transcripts.view(&world.thread).unwrap_or_default();
            assert!(view.runner().is_none() && view.last_host.is_none() && view.last_seq == 0, "the premise: nothing says where it ran: {view:?}");
            let row = world.row().await;
            assert!(!crate::nodes::lives_elsewhere(&row, &link), "the premise: nor does its row: {row:?}");
        }
        world.hub.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed");
        world.asks_over(&link, &helper);
        world.all_settled().await;
        let id = helper.clone();
        let row = world.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap();
        assert!(row.is_none(), "unlinked: {unlinked}: nothing is made: {row:?}");
        assert_eq!(helper_noted(&world, &helper), (false, None, None, None, false), "unlinked: {unlinked}");
        world.end().await;
    }
}

/// A thread whose last turn the hub placed on no machine lives on none, whatever
/// its row names: a machine may neither ask in its name nor claim it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_last_placed_on_no_machine_lives_on_none() {
    let world = World::start("placed-on-none").await;
    let turn: pill_proto::TurnId = pill_proto::IdGen::new().id(1);
    let here = Thread { node: Some(world.node.clone()), sandbox_provider: None, turn_off_machines: None, ..world.row().await };
    let nowhere = Thread { node: None, ..here.clone() };
    for (row, elsewhere) in [
        (here.clone(), false),
        (nowhere.clone(), false),
        (Thread { turn_off_machines: Some(turn.clone()), ..here }, true),
        (Thread { turn_off_machines: Some(turn), ..nowhere }, true),
    ] {
        assert_eq!(crate::nodes::lives_elsewhere(&row, &world.node), elsewhere, "{:?}, {:?}", row.node, row.turn_off_machines);
    }
    world.end().await;
}

/// A turn begun over a sandbox's link the hub let go of before the record was told
/// where it runs, its thread noted there still, is never told as run on a machine
/// by that link's id.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_begun_over_a_sandbox_link_gone_since_is_told_on_no_machine() {
    let world = World::start("begun-link-gone").await;
    let (link, _heard) = world.over_a_link().await;
    world.row_as(&world.thread, "json_set(body, '$.running_since', 1900000000000, '$.turn_unsaid', json('true'), '$.turn_in_sandbox', json('true'))");
    let row = world.row().await;
    assert!(row.running_since.is_some() && row.turn_unsaid && row.turn_in_sandbox && row.node.is_none(), "the premise: where it runs is still to be told: {row:?}");
    let turn = row.turn.clone();
    world.hub.nodes.forget_sandbox(&link, "the thread's sandbox is let go");
    assert_eq!(world.hub.transcripts.view(&world.thread).unwrap().link, Some(link.clone()), "the premise: noted there still");
    world.begun_over(&link, &world.thread).await;
    world.all_settled().await;
    let row = world.row().await;
    assert!(!row.turn_unsaid, "the record was told: {row:?}");
    assert_eq!((row.state, row.node), (ThreadState::Running, None), "it runs on, on no machine");
    assert!(turn.is_some() && row.turn_off_machines == turn, "and is said to be on none: {:?}", row.turn_off_machines);
    world.end().await;
}

/// A helper whose turn is open over a sandbox's link, given another task there as
/// that link goes, before the helpers bound to it are looked at: the task is
/// refused, the helper is noted there no more, and the turn it had open is over
/// too, though it is on no list of that link's by then. The token it had stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_running_over_a_sandbox_link_that_goes_as_it_is_given_a_task_leaves_no_turn_open() {
    for goes in ["forgotten", "taken-off"] {
        let world = World::start(&format!("link-goes-running-{goes}")).await;
        let (link, _heard) = world.over_a_link().await;
        let helper: ThreadId = pill_proto::IdGen::new().id(2);
        world.asks_over(&link, &helper);
        world.all_settled().await;
        assert_eq!(helper_noted(&world, &helper), (true, None, Some(link.clone()), Some(link.clone()), true), "{goes}: the premise: it runs there");
        world.begun_over(&link, &helper).await;

        let (reached, go) = world.hub.nodes.outbox().pause_at("leave:placed");
        world.asks_over_for(&link, &world.thread, &helper, 8);
        tokio::time::timeout(SOON, reached.notified()).await.unwrap_or_else(|_| panic!("{goes}: the runner never came there"));
        match goes {
            "forgotten" => world.hub.nodes.forget_sandbox(&link, "the thread's sandbox was destroyed"),
            _ => world.hub.transcripts.set(&world.thread, Meta::Link(None)),
        }
        go.notify_one();
        world.all_settled().await;
        assert_eq!(helper_noted(&world, &helper), (true, None, None, None, true), "{goes}: on that link no more");
        assert!(!world.hub.transcripts.view(&helper).unwrap().turn_open, "{goes}: no turn is left open");
        let row = world.helper_row(&helper).await;
        assert!(row.state != ThreadState::Running && row.node.is_none(), "{goes}: over, and on no machine: {row:?}");
        world.end().await;
    }
}

/// A run asked for in the name of a helper over a sandbox's link, while the hub
/// lets that link go and reads the helpers bound to it, is refused, however the
/// sandbox goes: none is started there that nothing would end. The link standing,
/// it is given leave.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_helper_asked_for_as_its_sandboxs_helpers_are_let_go_is_never_started() {
    for way in [None, Some("torn-down"), Some("expired"), Some("gone"), Some("left")] {
        let name = way.unwrap_or("stands");
        let world = World::start(&format!("link-swept-{name}")).await;
        let (link, _heard) = world.over_a_link().await;
        let mut ids = pill_proto::IdGen::new();
        let (helper, its_own): (ThreadId, ThreadId) = (ids.id(2), ids.id(3));
        world.asks_over(&link, &helper);
        world.all_settled().await;
        assert_eq!(helper_noted(&world, &helper), (true, None, Some(link.clone()), Some(link.clone()), true), "{name}: the premise: it runs there");
        world.begun_over(&link, &helper).await;

        let binding = crate::sandbox_links::Binding {
            thread: world.thread.clone(),
            provider: ids.id(4),
            sandbox_id: String::new(),
            link: link.clone(),
            state: crate::sandbox_links::BindingState::Running,
            isolated: false,
            closed: false,
            fresh: false,
            workspace: String::new(),
            inbound: String::new(),
            last_active_at: 1,
            created_at: 1,
            secret_key: "sandbox-link:test".into(),
        };
        let going = way.map(|way| {
            world.hub.sandbox_links.put_binding_for_tests(&binding).unwrap();
            let pause = world.hub.nodes.outbox().pause_at("helpers:read");
            let (links, binding) = (world.hub.sandbox_links.clone(), binding.clone());
            (pause, tokio::spawn(async move { links.let_go_for_tests(&binding, way).await }))
        });
        if let Some(((reached, _), _)) = &going {
            tokio::time::timeout(SOON, reached.notified()).await.unwrap_or_else(|_| panic!("{name}: its helpers are never read"));
            assert_eq!(world.hub.transcripts.view(&helper).unwrap().link, Some(link.clone()), "{name}: the premise: noted there still");
        }
        world.asks_over_for(&link, &helper, &its_own, 9);
        world.all_settled().await;
        if let Some(((_, go), going)) = going {
            go.notify_one();
            tokio::time::timeout(SOON, going).await.expect("it is let go").unwrap();
            world.all_settled().await;
            let id = its_own.clone();
            let row = world.hub.record.read(move |store| store.find::<Thread>(id.as_str())).await.unwrap();
            assert!(row.is_none(), "{name}: nothing is made: {row:?}");
            assert_eq!(helper_noted(&world, &its_own), (false, None, None, None, false), "{name}");
            assert_eq!(helper_noted(&world, &helper), (true, None, None, None, true), "{name}: on that link no more");
            assert!(!world.hub.transcripts.view(&helper).unwrap().turn_open, "{name}: no turn is left open");
            assert_ne!(world.helper_row(&helper).await.state, ThreadState::Running, "{name}: its turn is over");
        } else {
            assert_eq!(world.helper_row(&its_own).await.state, ThreadState::Running, "{name}: as ever");
            assert_eq!(helper_noted(&world, &its_own), (true, None, Some(link.clone()), Some(link), true), "{name}: as ever");
        }
        world.end().await;
    }
}

/// The size its role marks a thread's rotation due at (`auto_rotate_over`).
const OVER: u64 = 150_000;
const ROTATES: &[&str] = &["durable_steer", PROJECT_MENTIONS_FEATURE, CROSS_HARNESS_HANDOFF_FEATURE, THREAD_ENTRY_FEATURE, SESSION_ROTATION_FEATURE];
const FIVE_MINUTES: Millis = 5 * 60 * 1000;

/// A thread of a role that rotates it over a mark, with neither the sweep
/// (once a minute) nor the runner's own look at how far turns came in it:
/// each is asked for where a test wants it.
impl World {
    /// Its thread, of the project, has a role that sets `auto_rotate_over` to
    /// [`OVER`], and `role` besides; its node is up and reads `features`.
    async fn over_a_mark(name: &str, features: &[&str], role: serde_json::Value) -> (World, Dialled) {
        let world = World::start_as(name, "claude-code", Some("m-1"), |config| {
            config.progress_ms = 3_600_000;
            (config.retry_ms, config.retry_least_ms) = (1_500, 1_000);
        })
        .await;
        // Off while no account serves it: its turns would wait for it.
        world.in_record("UPDATE r_model SET body = json_patch(body, ?1) WHERE json_extract(body, '$.name') = ?2", json!({ "state": { "state": "up" } }), "m-1");
        let mut args = json!({ "scope": { "kind": "project", "project": world.project }, "name": "Worker", "harness": "claude-code", "model": "m-1", "auto_rotate_over": OVER });
        args.as_object_mut().unwrap().extend(role.as_object().unwrap().clone());
        let role = world.made("role", world.owner.clone(), "role.create", args).await;
        world.patched(json!({ "role": role, "project": world.project }));
        let (line, go) = world.dial_into_the_window(features).await;
        world.up(&go).await;
        (world, line)
    }

    /// The thread's row in the record, with `with` put over it.
    fn patched(&self, with: serde_json::Value) {
        self.in_record("UPDATE r_thread SET body = json_patch(body, ?1) WHERE id = ?2", with, self.thread.as_str());
    }

    /// Puts `with` over the one row `of` names, as `sql` does.
    fn in_record(&self, sql: &str, with: serde_json::Value, of: &str) {
        let record = rusqlite::Connection::open(self.hub.config.record_path()).unwrap();
        record.busy_timeout(SOON).unwrap();
        assert_eq!(record.execute(sql, [with.to_string().as_str(), of]).unwrap(), 1, "{of}");
    }

    /// Its node says `used` of its context is in use, and the hub holds it.
    async fn in_use(&self, line: &mut Dialled, used: u64) {
        line.say(NodeFrame::Context(pill_proto::wire::ContextFrame { thread: self.thread.clone(), used: Some(used), limit: Some(1_000_000), at: 1 })).await;
        let until = tokio::time::Instant::now() + SOON;
        while self.hub.transcripts.view(&self.thread).and_then(|view| view.context_used) != Some(used) {
            assert!(tokio::time::Instant::now() < until, "its context is held: {used}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.hub.settle().await;
    }

    /// The hub holds its pieces up to `seq`.
    async fn holds_up_to(&self, seq: u64) {
        let until = tokio::time::Instant::now() + SOON;
        while self.hub.transcripts.view(&self.thread).is_none_or(|view| view.last_seq < seq) {
            assert!(tokio::time::Instant::now() < until, "its piece {seq} is held");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        self.hub.settle().await;
    }

    /// Its first turn, run to its end at piece 3 with `used` of its context
    /// in use, said before its end.
    async fn ran_with(&self, line: &mut Dialled, used: u64) {
        self.running(line).await;
        self.in_use(line, used).await;
        line.piece(2, Some(EntryBody::Text { text: "Asked them.".into() }), None).await;
        line.piece(3, None, Some(end_of(None))).await;
        self.row_is("its first turn over", |row| row.last_turn.is_some() && row.turn.is_none()).await;
        self.hub.settle().await;
    }

    /// Its next turn, as its node is handed it.
    async fn next_turn(&self, line: &mut Dialled) -> StartTurn {
        self.command("next", "thread.send", self.tagged("And now?")).await;
        line.made_and_handed().await
    }

    /// The context in use on its row, as the record keeps it.
    async fn recorded(&self) -> Option<u64> {
        self.row().await.context.map(|context| context.used)
    }

    /// The threads the sweep would look at for their size.
    async fn over_their_mark(&self) -> Vec<ThreadId> {
        self.hub.record.read(|store| store.threads_over_rotation_mark()).await.unwrap().into_iter().map(|(row, _)| row.id).collect()
    }

    /// How many times the record was told how far its turns came.
    async fn times_progressed(&self) -> usize {
        self.times(EventKind::ThreadProgress).await
    }

    /// How many events of `kind` the record has about it.
    async fn times(&self, kind: EventKind) -> usize {
        use pill_record::RecordStore as _;
        let row = pill_proto::RowRef::new(RowKind::Thread, self.thread.as_str());
        self.hub.record.read(move |store| store.events_of(&row, kind)).await.unwrap().len()
    }
}

/// The node's word that `turn` started afresh.
async fn rotated(line: &mut Dialled, turn: &StartTurn) {
    line.say(NodeFrame::Applied(Applied { id: turn.id.clone(), ok: true, error: None, stopped: false, rotated: true })).await;
}

/// A thread over its role's mark, woken before the sweep looks at it again,
/// starts that very turn afresh, its rotation marked as the turn is handed:
/// quiet for five minutes, or far enough over that it need not be.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_woken_over_its_mark_starts_that_turn_afresh() {
    for (name, used, idle) in [("over-quiet", OVER, FIVE_MINUTES + 5_000), ("over-bloated", OVER + OVER / 2, 1_000)] {
        let (world, mut line) = World::over_a_mark(name, ROTATES, json!({})).await;
        world.ran_with(&mut line, used).await;
        assert!(!world.row().await.rotation.is_pending(), "{name}: the premise: no sweep marked it");
        world.clock.advance(idle);
        let turn = world.next_turn(&mut line).await;
        assert!(turn.fresh_session && turn.rotation_brief.is_some(), "{name}: {turn:?}");
        let pending = world.row().await.rotation.rotation_pending.expect("marked in the record");
        assert_eq!(pending.by, pill_proto::RotationBy::Policy, "{name}");

        rotated(&mut line, &turn).await;
        world.row_is("its fresh session noted", |row| row.rotation.session_generation == 1 && !row.rotation.is_pending()).await;
        assert_eq!(world.recorded().await, None, "{name}: the old session's context is gone with it");
        world.end().await;
    }
}

/// Woken under its mark, over it but not yet quiet, or while its harness
/// still holds work, it goes on in its session.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_woken_with_its_session_still_wanted_goes_on_in_it() {
    for (name, used, idle, holds_work) in [("over-under", OVER - 1, FIVE_MINUTES + 5_000, false), ("over-not-quiet", OVER, 1_000, false), ("over-holds-work", 2 * OVER, FIVE_MINUTES + 5_000, true)] {
        let (world, mut line) = World::over_a_mark(name, ROTATES, json!({})).await;
        world.ran_with(&mut line, used).await;
        world.patched(json!({ "holds_work": holds_work }));
        world.clock.advance(idle);
        let turn = world.next_turn(&mut line).await;
        assert!(!turn.fresh_session && turn.rotation_brief.is_none(), "{name}: {turn:?}");
        let row = world.row().await;
        assert_eq!((row.holds_work, row.rotation.is_pending()), (holds_work, false), "{name}");
        world.end().await;
    }
}

/// A turn handed before, and handed again once its node is back, is the same
/// frame: never made a fresh session's since, though its thread would be due
/// by now.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turn_handed_again_is_not_made_afresh_over_its_mark() {
    let (world, mut old) = World::over_a_mark("over-again", ROTATES, json!({})).await;
    world.ran_with(&mut old, OVER).await;
    world.clock.advance(1_000);
    let first = world.next_turn(&mut old).await;
    assert!(!first.fresh_session, "the premise: not quiet yet");
    let (mut line, go) = world.dial_into_the_window(ROTATES).await;
    world.clock.advance(FIVE_MINUTES + 5_000);
    world.up(&go).await;
    let again = line.made_and_handed().await;
    assert_eq!(again.id, first.id, "the same frame");
    assert!(!again.fresh_session && !world.row().await.rotation.is_pending(), "{again:?}");
    world.end().await;
}

/// Over both its role's marks, its cache cold, it starts afresh and is not
/// compacted first: that would be paid for a session about to be left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_rotated_as_it_is_woken_is_not_compacted_first() {
    let features: Vec<&str> = ROTATES.iter().copied().chain([HUB_COMPACT_FEATURE]).collect();
    for (name, used, afresh) in [("over-cold-under", OVER - 1, false), ("over-cold", OVER, true)] {
        let (world, mut line) = World::over_a_mark(name, &features, json!({ "auto_compact_cold_over": 50_000 })).await;
        world.ran_with(&mut line, used).await;
        world.clock.advance(FIVE_MINUTES + 5_000);
        let turn = world.next_turn(&mut line).await;
        assert_eq!((turn.fresh_session, turn.compact.is_some()), (afresh, !afresh), "{name}: {turn:?}");
        world.end().await;
    }
}

/// What a turn's context came to is on its row once it is over, though
/// nothing looked while it ran: the sweep finds it by its size.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_turns_last_context_is_recorded_as_it_ends() {
    let (world, mut line) = World::over_a_mark("end-context", ROTATES, json!({})).await;
    world.ran_with(&mut line, OVER + 1).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context.map(|context| context.used)), (3, Some(OVER + 1)));
    assert_eq!(world.over_their_mark().await, vec![world.thread.clone()]);
    world.end().await;
}

/// The same for a turn that ends with no piece since its row was last
/// brought up to date, only its context moved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_context_said_with_no_new_piece_is_recorded_as_its_turn_ends() {
    let (world, mut line) = World::over_a_mark("end-context-alone", ROTATES, json!({})).await;
    world.ran_with(&mut line, OVER - 1).await;
    assert!(world.over_their_mark().await.is_empty(), "the premise: under its mark");
    let turn = world.next_turn(&mut line).await;
    let before = world.row().await.last_seq;
    world.in_use(&mut line, OVER + 1).await;
    assert_eq!(world.recorded().await, Some(OVER - 1), "the premise: not told yet");
    line.say(NodeFrame::Applied(Applied { id: turn.id, ok: false, error: Some("its harness would not start".into()), stopped: false, rotated: false })).await;
    world.row_is("its turn refused", |row| row.last_turn.as_ref().is_some_and(|last| last.how == HowEnded::Failed)).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context.map(|context| context.used)), (before, Some(OVER + 1)));
    world.end().await;
}

/// A turn sent to start afresh, over with its node never saying that it did:
/// how far it came is recorded, and its context, which may be the old
/// session's, is not. Once one is confirmed, that session's own is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_context_that_may_be_the_old_sessions_is_not_recorded_as_its_turn_ends() {
    let (world, mut line) = World::over_a_mark("end-context-fresh", ROTATES, json!({})).await;
    world.ran_with(&mut line, 2 * OVER).await;
    world.clock.advance(1_000);
    let turn = world.next_turn(&mut line).await;
    assert!(turn.fresh_session, "the premise: sent to start afresh");
    line.piece(4, None, Some(start_of(None))).await;
    world.in_use(&mut line, 2 * OVER + 1).await;
    line.piece(5, None, Some(end_of(None))).await;
    world.row_is("its turn over", |row| row.turn.is_none() && row.last_seq == 5).await;
    assert_eq!(world.recorded().await, Some(2 * OVER), "left as it was");
    assert!(world.row().await.rotation.is_pending(), "never confirmed: still owed");

    world.command("last", "thread.send", world.tagged("And then?")).await;
    let turn = line.made_and_handed().await;
    assert!(turn.fresh_session, "sent to start afresh again");
    rotated(&mut line, &turn).await;
    world.row_is("its fresh session noted", |row| row.rotation.session_generation == 1).await;
    line.piece(6, None, Some(start_of(None))).await;
    world.in_use(&mut line, 12_000).await;
    line.piece(7, None, Some(end_of(None))).await;
    world.row_is("its turn over", |row| row.turn.is_none() && row.last_seq == 7).await;
    assert_eq!(world.recorded().await, Some(12_000));
    assert!(world.over_their_mark().await.is_empty());
    world.end().await;
}

/// A running turn's context that moved with no new piece is recorded, each
/// time it does, and only then.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_turns_context_is_recorded_with_no_new_piece() {
    let (world, mut line) = World::over_a_mark("progress-context", ROTATES, json!({})).await;
    world.running(&mut line).await;
    line.piece(2, Some(EntryBody::Text { text: "Asking them.".into() }), None).await;
    world.holds_up_to(2).await;
    world.tell(Msg::Progress).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context), (2, None), "the premise: its piece told, with no context yet");
    let before = world.times_progressed().await;
    for (times, used) in [(1, 100_000), (2, 120_000)] {
        world.in_use(&mut line, used).await;
        // Looked at twice, told once.
        world.tell(Msg::Progress).await;
        world.tell(Msg::Progress).await;
        let row = world.row().await;
        assert_eq!((row.last_seq, row.context.map(|context| context.used)), (2, Some(used)));
        assert_eq!(world.times_progressed().await, before + times, "{used}");
    }
    world.end().await;
}

/// A context left out while a fresh session is not confirmed is not taken as
/// told: the same one, said by the session that then started, is recorded,
/// with no new piece.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_context_left_out_is_recorded_once_its_fresh_session_is_confirmed() {
    let (world, mut line) = World::over_a_mark("progress-context-fresh", ROTATES, json!({})).await;
    world.ran_with(&mut line, 2 * OVER).await;
    world.clock.advance(1_000);
    let turn = world.next_turn(&mut line).await;
    assert!(turn.fresh_session, "the premise: sent to start afresh");
    line.piece(4, None, Some(start_of(None))).await;
    world.shows_open(true).await;
    world.in_use(&mut line, 20_000).await;
    world.tell(Msg::Progress).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context.map(|context| context.used)), (4, Some(2 * OVER)), "its piece told, its context left out");

    rotated(&mut line, &turn).await;
    world.row_is("its fresh session noted", |row| row.rotation.session_generation == 1).await;
    world.hub.settle().await;
    world.in_use(&mut line, 20_000).await;
    world.tell(Msg::Progress).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context.map(|context| context.used)), (4, Some(20_000)));
    world.end().await;
}

/// A turn held for its provider and run again is the same turn, its work half
/// done: it goes on in its session however far over the mark it came, though
/// its row still has the turn before's end. The thread's next turn is the one
/// that starts afresh.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_turn_is_run_again_in_its_own_session() {
    for (name, used, afresh) in [("held-under", OVER - 1, false), ("held-over", OVER + OVER / 2, true)] {
        let (world, mut line) = World::over_a_mark(name, ROTATES, json!({})).await;
        world.ran_with(&mut line, 20_000).await;
        let turn = world.next_turn(&mut line).await;
        assert!(!turn.fresh_session, "{name}: the premise: under its mark as it is woken");
        line.begin(&turn, 4).await;
        line.piece(5, Some(EntryBody::Text { text: "Half of it is done.".into() }), None).await;
        world.holds_up_to(5).await;
        world.in_use(&mut line, used).await;
        let held = world.row().await.turn.expect("its turn runs");
        line.piece(6, None, Some(TurnMark::Ended { outcome: TurnOutcome::Failed, error: Some("503 Service Unavailable".into()), how: None, grant: None, prompt_persisted: false, turn_id: None })).await;

        let again = line.made_and_handed().await;
        assert!(again.message.id.starts_with("again-retry-"), "{name}: {:?}", again.message.id);
        assert!(!again.fresh_session && again.rotation_brief.is_none() && again.rotation_kind.is_none(), "{name}: {again:?}");
        let row = world.row().await;
        assert_eq!(row.turn, Some(held), "{name}: the same turn");
        assert_eq!(row.last_turn.as_ref().map(|last| last.how), Some(HowEnded::Completed), "{name}: the premise: the turn before's end");
        assert!(!row.rotation.is_pending(), "{name}: {:?}", row.rotation);

        line.begin(&again, 7).await;
        line.piece(8, None, Some(end_of(None))).await;
        world.row_is("its turn over", |row| row.turn.is_none() && row.last_seq == 8).await;
        assert_eq!(world.recorded().await, Some(used), "{name}");
        world.command("last", "thread.send", world.tagged("And then?")).await;
        assert_eq!(line.made_and_handed().await.fresh_session, afresh, "{name}: between two turns");
        world.end().await;
    }
}

/// A turn that only replied to its nudge, then ended, is quiet no more: its
/// last piece and its context are recorded as it ends, though its row was
/// left as it was while it ran.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_nudged_turns_reply_is_recorded_as_it_ends() {
    let (world, mut line) = World::over_a_mark("end-nudged", ROTATES, json!({})).await;
    world.running(&mut line).await;
    line.piece(2, Some(EntryBody::Text { text: "Asking them.".into() }), None).await;
    world.holds_up_to(2).await;
    world.tell(Msg::Progress).await;
    let started = world.hub.transcripts.view(&world.thread).unwrap().started_seq;
    world.hub.transcripts.set(&world.thread, Meta::Nudged(started));
    line.piece(3, Some(EntryBody::Text { text: "Still at it, and done.".into() }), None).await;
    world.holds_up_to(3).await;
    world.in_use(&mut line, OVER + 1).await;
    world.tell(Msg::Progress).await;
    let view = world.hub.transcripts.view(&world.thread).unwrap();
    assert!(crate::runner::lifecycle::still_quiet(&view), "the premise: it only replied to its nudge");
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context), (2, None), "left as it was while it runs");

    line.piece(4, None, Some(end_of(None))).await;
    world.row_is("its turn over", |row| row.turn.is_none() && row.last_turn.is_some()).await;
    let row = world.row().await;
    assert_eq!((row.last_seq, row.context.map(|context| context.used)), (4, Some(OVER + 1)));
    assert_eq!(world.over_their_mark().await, vec![world.thread.clone()]);
    world.end().await;
}

/// A thread whose session owes a purge leaves it anyway: over its mark too,
/// its fresh session is the purge's alone, and no rotation is marked besides.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_that_owes_a_purge_is_not_marked_over_its_mark_too() {
    let (world, mut line) = World::over_a_mark("over-purge", ROTATES, json!({})).await;
    world.ran_with(&mut line, 2 * OVER).await;
    world.hub.transcripts.owe_session_purge(std::slice::from_ref(&world.thread), world.clock.now());
    assert!(world.hub.transcripts.session_purge_owed(&world.thread), "the premise");
    world.clock.advance(FIVE_MINUTES + 5_000);
    let turn = world.next_turn(&mut line).await;
    assert!(turn.fresh_session && turn.rotation_brief.is_none(), "{turn:?}");
    assert_eq!(turn.rotation_kind, Some(pill_proto::RotationKind::Cleared));
    assert!(!world.row().await.rotation.is_pending(), "no rotation is marked");
    assert_eq!(world.times(EventKind::ThreadSessionRotation).await, 0, "nor was one");
    world.end().await;
}

/// A context that moves and moves back, with no new piece, is told each time,
/// and written in the order it was told, the turn's end after them all: the
/// record's writer is kept busy meanwhile, so they all wait for it at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_context_that_moves_back_is_recorded_last() {
    let (world, mut line) = World::over_a_mark("progress-back", ROTATES, json!({})).await;
    world.running(&mut line).await;
    line.piece(2, Some(EntryBody::Text { text: "Asking them.".into() }), None).await;
    world.holds_up_to(2).await;
    world.tell(Msg::Progress).await;
    let turn = world.row().await.turn.expect("its turn runs");

    let (busy, is_busy) = tokio::sync::oneshot::channel();
    let (free, freed) = std::sync::mpsc::channel::<()>();
    let record = world.hub.record.clone();
    let writer = tokio::spawn(async move {
        record
            .maintain(move |_| {
                let _ = busy.send(());
                let _ = freed.recv_timeout(SOON);
                Ok(())
            })
            .await
    });
    is_busy.await.unwrap();
    for used in [100_000, 120_000, 100_000] {
        line.say(NodeFrame::Context(pill_proto::wire::ContextFrame { thread: world.thread.clone(), used: Some(used), limit: Some(1_000_000), at: 1 })).await;
        let until = tokio::time::Instant::now() + SOON;
        while world.hub.transcripts.view(&world.thread).and_then(|view| view.context_used) != Some(used) {
            assert!(tokio::time::Instant::now() < until, "its context is held: {used}");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        world.hub.runner.send(Msg::Progress).unwrap_or_else(|_| panic!("the runner takes messages"));
        // Dealt with, its writes still waiting: nothing here waits for them.
        drop(world.hub.pause_runner().await);
    }
    line.piece(3, None, Some(end_of(None))).await;
    free.send(()).unwrap();
    writer.await.unwrap().unwrap();

    world.row_is("its turn over", |row| row.turn.is_none() && row.last_seq == 3).await;
    assert_eq!(world.recorded().await, Some(100_000), "what it came to last");
    let told = {
        let record = rusqlite::Connection::open(world.hub.config.record_path()).unwrap();
        record.busy_timeout(SOON).unwrap();
        let mut ids = record.prepare("SELECT id FROM commands WHERE id LIKE ?1 ORDER BY rev").unwrap();
        let ids = ids.query_map([format!("progress:{}:{turn}:%", world.thread)], |row| row.get::<_, String>(0)).unwrap();
        ids.map(|id| id.unwrap().split(':').skip(3).take(3).collect::<Vec<_>>().join(":")).collect::<Vec<_>>()
    };
    assert_eq!(told, ["2", "2:100000:1000000", "2:120000:1000000", "2:100000:1000000", "end:3:100000"]);
    world.end().await;
}
