//! A new thread's better name, from the small model Naming runs on, waits
//! behind its first turn: never asked for ahead of the turn's start, asked
//! once, as the turn first says something, as it ends, or once the wait is
//! out; and not at all for a thread named or put away meanwhile.
//!
//! Run with `cargo test -p pill-hub --test sessions deferred_naming::`.

use crate::common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pill_hub::{Config, Hub, ManualClock};
use pill_proto::transcript::{ActionState, EntryBody};
use pill_proto::wire::{AskHarness, EntryFrame, HarnessAnswer, HubFrame, NodeFrame, StartTurn, TurnOutcome};
use pill_proto::{Actor, Envelope, NodeId, ThreadId};
use serde_json::json;

const T0: i64 = 1_900_000_000_000;
/// A wait no test here sits out: only the turn itself asks.
const NEVER: u64 = 3_600_000;
/// How long a line is listened to for what must not come.
const A_WHILE: Duration = Duration::from_millis(700);
const WORDS: &str = "can you please fix the login redirect that breaks on safari";
const BETTER: &str = "Fix the Safari login redirect";

struct World {
    _scratch: Scratch,
    hub: Hub,
    member: Client,
    node: StandIn,
}

/// The frames of `thread`'s up to and with its next turn's start, and what
/// the hub asked for itself before it.
struct Handed {
    title: Option<String>,
    turn: StartTurn,
    asked: Vec<AskHarness>,
}

impl World {
    /// A hub whose Naming runs on a model of Claude Code's, with a node that
    /// has it; a thread's better name waits `held` ms at the most.
    async fn start(name: &str, held: u64) -> World {
        let scratch = Scratch::new(name);
        let data = scratch.dir.join("hub");
        std::fs::create_dir_all(&data).unwrap();
        let clock = Arc::new(ManualClock::at(T0));
        let mut config = Config::at(&data);
        assert!((1_000..=5_000).contains(&config.naming_held_ms), "a wait a person hardly sees: {}", config.naming_held_ms);
        config.naming_held_ms = held;
        let owner = pill_hub::record::init(&config.record_path(), "A workspace", "Its owner", clock.as_ref()).unwrap();
        let hub = Hub::start(config, clock).await.unwrap();
        let mut member = Client::connect(&hub.config.socket, json!({ "kind": "member", "member": owner.to_string(), "key": hub.keys.local_key() }));
        member.harness("claude-code");
        let names = pill_proto::ModelNames { harnesses: vec![pill_proto::HarnessName { harness: "claude-code".into(), name: "test-namer".into() }], providers: Vec::new() };
        let add = pill_proto::command::ModelAdd { name: "test-namer".into(), names, efforts: vec!["low".into()], accounts: Vec::new() };
        hub.record.apply(Envelope::new("namer-add", Actor::Member { member: owner }, pill_proto::Command::ModelAdd(add))).await.unwrap();
        let role = hub.record.read(|store| Ok(store.all::<pill_proto::Role>()?.into_iter().find(|r| r.built_in == Some(pill_proto::SystemJob::Titles)).unwrap().id)).await.unwrap();
        member.done("role.update", json!({ "role": role, "model": "test-namer", "harness": "claude-code" }));
        let (id, key) = ("nod_01JD0000000000000000000001", "the-key-of-the-naming-node");
        member.done("node.pair", json!({ "id": id, "name": "the machine", "public_key": pill_hub::keys::digest(key) }));
        let node = StandIn::welcomed_asking(&format!("ws://{}", hub.node_address()), id, key, &["claude-code"]).await;
        let of = NodeId::parse(id).unwrap();
        said_connected_when(&hub, &of, "harness_ask_bare", |nodes| nodes.says(&of, "harness_ask_bare")).await;
        World { _scratch: scratch, hub, member, node }
    }

    /// A thread given no title, and its first message.
    fn send(&mut self) -> ThreadId {
        let thread = self.member.created("thread.create", json!({ "harness": "claude-code" }));
        self.member.done("thread.send", json!({ "thread": thread, "text": WORDS }));
        ThreadId::parse(&thread).unwrap()
    }

    /// `thread`'s turn as its node is handed it, taken and begun there.
    async fn handed(&mut self, thread: &ThreadId) -> Handed {
        let (mut title, mut asked) = (None, Vec::new());
        loop {
            match self.node.next(Duration::from_secs(20)).await.expect("the thread's turn") {
                HubFrame::CreateThread(create) if create.thread == *thread => {
                    title = Some(create.title.clone());
                    self.node.applied(&create.id).await;
                }
                HubFrame::Tools(tools) => self.node.applied(&tools.id).await,
                HubFrame::Settings(settings) => self.node.applied(&settings.id).await,
                HubFrame::AskHarness(ask) => asked.push(ask),
                HubFrame::StartTurn(turn) if turn.thread == *thread => {
                    self.node.applied(&turn.id).await;
                    self.say(mark_piece(thread, 1, started())).await;
                    return Handed { title, turn, asked };
                }
                _ => {}
            }
        }
    }

    async fn say(&mut self, piece: EntryFrame) {
        self.node.send(&NodeFrame::Entry(piece)).await;
    }

    /// The next name asked for, if one is `within`.
    async fn asked(&mut self, within: Duration) -> Option<AskHarness> {
        let until = tokio::time::Instant::now() + within;
        loop {
            match self.node.next(until.saturating_duration_since(tokio::time::Instant::now())).await {
                Ok(HubFrame::AskHarness(ask)) => return Some(ask),
                Ok(_) => {}
                Err(_) => return None,
            }
        }
    }

    async fn is_asked(&mut self, why: &str) -> AskHarness {
        let ask = self.asked(Duration::from_secs(20)).await.unwrap_or_else(|| panic!("no name was asked for: {why}"));
        assert!(ask.id.starts_with("ask:naming:") && ask.prompt.contains("login redirect"), "{why}: {} {}", ask.id, ask.prompt);
        ask
    }

    async fn is_not_asked(&mut self, why: &str) {
        let ask = self.asked(A_WHILE).await;
        assert!(ask.is_none(), "{why}: {ask:?}");
    }

    async fn answer(&mut self, ask: &AskHarness) {
        self.node.send(&NodeFrame::HarnessAnswer(HarnessAnswer { id: ask.id.clone(), text: Some(BETTER.into()), error: None, node_trouble: false, ..Default::default() })).await;
    }

    async fn row(&self, thread: &ThreadId) -> pill_proto::Thread {
        let id = thread.clone();
        self.hub.record.read(move |store| store.find::<pill_proto::Thread>(id.as_str())).await.unwrap().expect("the thread")
    }

    async fn is_titled(&self, thread: &ThreadId, title: &str) {
        for _ in 0..400 {
            if self.row(thread).await.title == title {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("not titled {title:?}: {:?}", self.row(thread).await.title);
    }

    async fn end(self) {
        self.node.close().await;
        self.hub.stop().await;
    }
}

fn action(thread: &ThreadId, seq: u64) -> EntryFrame {
    let entry: EntryBody = serde_json::from_value(json!({ "kind": "action", "label": "Reading login.ts", "state": ActionState::Running })).unwrap();
    EntryFrame { entry: Some(entry), ..text_piece(thread, seq, seq, false, "") }
}

/// The turn goes first, told its quick title; nothing is asked while its
/// harness only starts; its first output asks, once, however much more it
/// says and does and as it ends; and the better name is the thread's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_better_name_is_asked_for_once_as_the_first_turn_first_says_something() {
    let mut world = World::start("naming-output", NEVER).await;
    let thread = world.send();
    let handed = world.handed(&thread).await;
    assert!(handed.asked.is_empty(), "never ahead of the turn: {:?}", handed.asked);
    assert_eq!(handed.turn.message.text, WORDS);
    let quick = world.row(&thread).await.title;
    assert!(!quick.is_empty() && WORDS.starts_with(quick.trim_end_matches('…')), "{quick:?}");
    assert_eq!(handed.title.as_deref(), Some(quick.as_str()), "its node is told the quick title at once");
    // What was said to it is no output of its agent's.
    let said = EntryBody::Message { from: pill_proto::transcript::MessageFrom::System { summary: None }, text: WORDS.into(), mentions: Vec::new(), files: Vec::new(), via: None, in_app: false, via_from: None, sender_name: None, attached: None };
    world.say(EntryFrame { entry: Some(said), ..text_piece(&thread, 2, 2, false, "") }).await;
    world.is_not_asked("its harness is starting").await;
    world.say(text_piece(&thread, 3, 3, true, "Looking")).await;
    let ask = world.is_asked("it said something").await;
    world.say(text_piece(&thread, 4, 3, false, " at it.")).await;
    world.say(action(&thread, 5)).await;
    world.answer(&ask).await;
    world.is_titled(&thread, BETTER).await;
    world.say(mark_piece(&thread, 6, ended(TurnOutcome::Completed))).await;
    world.is_not_asked("asked already").await;
    // Nor by a turn after the first.
    world.member.done("thread.send", json!({ "thread": thread, "text": "and the logout one" }));
    loop {
        if let HubFrame::StartTurn(turn) = world.node.next(Duration::from_secs(20)).await.expect("its second turn") {
            world.node.applied(&turn.id).await;
            break;
        }
    }
    world.say(mark_piece(&thread, 7, started())).await;
    world.say(text_piece(&thread, 8, 8, false, "That too.")).await;
    world.is_not_asked("only its first turn asks").await;
    assert_eq!(world.row(&thread).await.title, BETTER);
    world.end().await;
}

/// An action is output as words are; a turn that ends with neither asks as
/// it ends.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_action_or_the_turns_end_asks_for_the_name_too() {
    let mut world = World::start("naming-end", NEVER).await;
    let thread = world.send();
    assert!(world.handed(&thread).await.asked.is_empty());
    world.say(action(&thread, 2)).await;
    world.is_asked("it did something").await;

    let silent = world.send();
    assert!(world.handed(&silent).await.asked.is_empty());
    world.is_not_asked("nothing said yet").await;
    world.say(mark_piece(&silent, 2, ended(TurnOutcome::Completed))).await;
    let ask = world.is_asked("its turn ended").await;
    world.answer(&ask).await;
    world.is_titled(&silent, BETTER).await;
    world.is_not_asked("once").await;
    world.end().await;
}

/// A turn that takes its time to say anything holds its name back only so
/// long; what it says after asks nothing more.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_slow_first_turn_holds_its_name_back_only_so_long() {
    let mut world = World::start("naming-slow", 1_000).await;
    let thread = world.send();
    let handed = world.handed(&thread).await;
    let since = tokio::time::Instant::now();
    assert!(handed.asked.is_empty(), "never ahead of the turn: {:?}", handed.asked);
    let ask = world.is_asked("its time is out").await;
    assert!(since.elapsed() >= Duration::from_millis(500), "held back first: {:?}", since.elapsed());
    world.say(text_piece(&thread, 2, 2, false, "Here it is.")).await;
    world.say(mark_piece(&thread, 3, ended(TurnOutcome::Completed))).await;
    world.is_not_asked("asked already").await;
    world.answer(&ask).await;
    world.is_titled(&thread, BETTER).await;
    world.end().await;
}

/// Named by the member or put away while its name is held back, a thread is
/// not asked about at all, whatever its turn says after.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_named_or_put_away_meanwhile_is_never_asked_about() {
    let mut world = World::start("naming-named", NEVER).await;
    let thread = world.send();
    assert!(world.handed(&thread).await.asked.is_empty());
    world.member.done("thread.rename", json!({ "thread": thread, "title": "Safari" }));
    world.say(text_piece(&thread, 2, 2, false, "Looking.")).await;
    world.say(mark_piece(&thread, 3, ended(TurnOutcome::Completed))).await;
    world.is_not_asked("the member named it").await;
    assert_eq!(world.row(&thread).await.title, "Safari");

    // The very name it had, kept by the member as their own.
    let kept = world.send();
    assert!(world.handed(&kept).await.asked.is_empty());
    let quick = world.row(&kept).await.title;
    world.member.done("thread.rename", json!({ "thread": kept, "title": quick }));
    world.say(text_piece(&kept, 2, 2, false, "Looking.")).await;
    world.is_not_asked("the member kept its name").await;

    let away = world.send();
    assert!(world.handed(&away).await.asked.is_empty());
    world.member.done("thread.archive", json!({ "thread": away }));
    world.say(text_piece(&away, 2, 2, false, "Looking.")).await;
    world.say(mark_piece(&away, 3, ended(TurnOutcome::Interrupted))).await;
    world.is_not_asked("it was put away").await;
    world.end().await;
}

/// A thread the record never named (its first words another thread's
/// question) is named by the hub: its node is told the quick title as it is
/// made, the record right behind the turn's start, and the better one waits
/// as any does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_thread_the_hub_names_from_its_words_has_the_title_its_node_was_told() {
    let mut world = World::start("naming-by-hub", NEVER).await;
    let project = world.member.created("project.create", json!({ "name": "Shop" }));
    let peer = world.member.created("thread.create", json!({ "harness": "claude-code", "project": project }));
    let asker = world.member.created("thread.create", json!({ "harness": "claude-code", "project": project, "title": "Release" }));
    let (peer, asker) = (ThreadId::parse(&peer).unwrap(), ThreadId::parse(&asker).unwrap());
    world.member.done("thread.send", json!({ "thread": asker, "text": "Ask the other thread." }));
    assert!(world.handed(&asker).await.asked.is_empty(), "a title given is kept: no name asked for");
    assert_eq!(world.row(&peer).await.title, "", "nobody named it");
    let ask: pill_proto::Command = serde_json::from_value(json!({ "name": "thread.ask_peer", "args": { "thread": peer, "text": WORDS } })).unwrap();
    world.hub.record.apply(Envelope::new("ask-peer", Actor::Thread { thread: asker }, ask)).await.unwrap();
    let handed = world.handed(&peer).await;
    assert!(handed.asked.is_empty(), "never ahead of the turn: {:?}", handed.asked);
    let told = handed.title.expect("made on its node");
    assert!(WORDS.starts_with(told.trim_end_matches('…')) && !told.is_empty(), "{told:?}");
    world.is_titled(&peer, &told).await;
    world.is_not_asked("nothing said yet").await;
    world.say(text_piece(&peer, 2, 2, false, "Looking.")).await;
    let ask = world.is_asked("it said something").await;
    world.answer(&ask).await;
    world.is_titled(&peer, BETTER).await;
    world.end().await;
}
